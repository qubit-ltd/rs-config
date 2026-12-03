#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Tests for the per-source coverage evidence checker."""

from __future__ import annotations

import importlib.util
import hashlib
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path


SCRIPT = Path(__file__).with_name("check-coverage-files.py")


def load_checker():
    spec = importlib.util.spec_from_file_location("check_coverage_files", SCRIPT)
    if spec is None or spec.loader is None:
        raise RuntimeError(f"cannot load {SCRIPT}")
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


def summary(functions: float, lines: float, regions: float) -> dict[str, dict[str, float | int]]:
    def counter(percent: float) -> dict[str, float | int]:
        return {"count": 10_000, "covered": round(percent * 100), "percent": percent}

    return {name: counter(value) for name, value in {
        "functions": functions,
        "lines": lines,
        "regions": regions,
    }.items()}


class CoverageFileCheckerTests(unittest.TestCase):
    def setUp(self) -> None:
        self.checker = load_checker()
        self.temporary_directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary_directory.cleanup)
        self.root = Path(self.temporary_directory.name)
        (self.root / "src").mkdir()
        (self.root / ".infra/coverage").mkdir(parents=True)
        (self.root / "src/checked.rs").write_text("fn checked() {}\n", encoding="utf-8")
        (self.root / "src/low.rs").write_text("fn low() {}\n", encoding="utf-8")
        (self.root / "src/lib.rs").write_text("mod checked;\nmod low;\n", encoding="utf-8")

    def write_inputs(
        self,
        files: list[tuple[str, dict[str, dict[str, float | int]]]],
        exemptions: list[str] | None = None,
        overrides: dict[str, dict] | None = None,
    ) -> tuple[Path, Path, Path]:
        coverage_path = self.root / "coverage.json"
        config_path = self.root / ".infra/coverage/coverage.json"
        non_executable_path = self.root / ".infra/coverage/non-executable-files.json"
        coverage_path.write_text(
            json.dumps({"data": [{"files": [
                {"filename": str(self.root / path), "summary": file_summary}
                for path, file_summary in files
            ]}]}),
            encoding="utf-8",
        )
        config_path.write_text(json.dumps({
            "scope": "package",
            "source_dirs": {"qubit-config": ["src"]},
            "thresholds": {"functions": 95, "lines": 90, "regions": 85},
            "threshold_exempt_files": {"qubit-config": exemptions or []},
        }), encoding="utf-8")
        non_executable_path.write_text(json.dumps({"qubit-config": [{
                "path": "src/lib.rs",
                "reason": "module declarations only",
            }]}), encoding="utf-8")
        override_path = self.root / "scripts/overrides.json"
        override_path.parent.mkdir(parents=True, exist_ok=True)
        override_path.write_text(json.dumps({"version": 1, "files": overrides or {}}), encoding="utf-8")
        return coverage_path, config_path, override_path

    def check(self, paths: tuple[Path, Path, Path]):
        coverage_path, config_path, override_path = paths
        return self.checker.check_coverage_files(
            self.root, coverage_path, config_path, metric_overrides_path=override_path
        )

    def run_cli(self, config: dict, report: dict, overrides: dict | None = None):
        config_path = self.root / "cli-policy.json"
        report_path = self.root / "cli-report.json"
        overrides_path = self.root / "cli-overrides.json"
        config_path.write_text(json.dumps(config), encoding="utf-8")
        report_path.write_text(json.dumps(report), encoding="utf-8")
        overrides_path.write_text(json.dumps(overrides or {"version": 1, "files": {}}), encoding="utf-8")
        return subprocess.run(
            [sys.executable, "-B", str(SCRIPT), str(report_path), "--config", str(config_path),
             "--metric-overrides", str(overrides_path)],
            capture_output=True, text=True, check=False,
        )

    def run_cli_documents(self, config: str, report: str, overrides: str):
        config_path = self.root / "cli-policy.json"
        report_path = self.root / "cli-report.json"
        overrides_path = self.root / "cli-overrides.json"
        config_path.write_text(config, encoding="utf-8")
        report_path.write_text(report, encoding="utf-8")
        overrides_path.write_text(overrides, encoding="utf-8")
        return subprocess.run(
            [sys.executable, "-B", str(SCRIPT), str(report_path), "--config", str(config_path),
             "--metric-overrides", str(overrides_path)],
            capture_output=True, text=True, check=False,
        )

    def cli_policy(self, thresholds: dict | None = None, exemptions: list[str] | None = None) -> dict:
        return {
            "scope": "package", "source_dirs": {"qubit-config": ["src"]},
            "thresholds": thresholds or {"functions": 95, "lines": 90, "regions": 85},
            "threshold_exempt_files": {"qubit-config": exemptions or []},
        }

    def cli_report(self, percent: int | float, target: str = "src/config.rs") -> dict:
        root = SCRIPT.parent.parent
        sources = self.checker.selected_sources(root, {"qubit-config": ["src"]})
        files = []
        for source in sorted(sources):
            file_summary = {name: {"covered": 100, "count": 100, "percent": 100}
                            for name in ("functions", "lines", "regions")}
            if source == target:
                file_summary["functions"]["percent"] = percent
            files.append({"filename": str(root / source), "summary": file_summary})
        return {"data": [{"files": files}]}

    def assert_cli_input_error(self, completed, context: str) -> None:
        self.assertNotEqual(completed.returncode, 0)
        self.assertIn(context, completed.stderr)
        self.assertNotIn("Traceback", completed.stderr)

    def test_cli_invalid_threshold_is_a_contextual_input_error(self) -> None:
        completed = self.run_cli(self.cli_policy({"functions": 95, "lines": "invalid", "regions": 85}),
                                 self.cli_report(100))
        self.assert_cli_input_error(completed, "lines' threshold")

    def test_cli_oversized_report_percent_is_a_contextual_input_error(self) -> None:
        completed = self.run_cli(self.cli_policy(), self.cli_report(10**310))
        self.assert_cli_input_error(completed, "src/config.rs: invalid functions coverage summary")

    def test_cli_oversized_sidecar_percent_is_a_contextual_input_error(self) -> None:
        source = "src/config.rs"
        source_hash = hashlib.sha256((SCRIPT.parent.parent / source).read_bytes()).hexdigest()
        entry = {
            "minimums": {}, "reason": "fixture",
            "evidence": {"generated_at": "fixture", "cargo_llvm_cov": "fixture",
                         "rust_llvm": "fixture", "command": "fixture", "source_baseline": "fixture",
                         "source_sha256": source_hash,
                         "metrics": {name: {"covered": 100, "count": 100, "percent": 100}
                                     for name in ("functions", "lines", "regions")}},
        }
        entry["evidence"]["metrics"]["functions"]["percent"] = 10**310
        overrides = {"version": 1, "files": {source: entry}}
        completed = self.run_cli(self.cli_policy(exemptions=[source]), self.cli_report(100, source), overrides)
        self.assert_cli_input_error(completed, "src/config.rs: invalid functions evidence")

    def test_cli_extreme_exponent_tokens_are_contextual_input_errors(self) -> None:
        token = "1e999999999999999999999999999999"
        policy_json = json.dumps(self.cli_policy({"functions": 95, "lines": "EXTREME", "regions": 85}))
        report_json = json.dumps(self.cli_report(100))
        overrides_json = json.dumps({"version": 1, "files": {}})
        cases = (
            ("policy", policy_json.replace('"EXTREME"', token), report_json, overrides_json,
             "invalid JSON in coverage policy", "cli-policy.json"),
            ("report", json.dumps(self.cli_policy()),
             json.dumps(self.cli_report("EXTREME")).replace('"EXTREME"', token), overrides_json,
             "invalid JSON in coverage report", "cli-report.json"),
        )
        source = "src/config.rs"
        source_hash = hashlib.sha256((SCRIPT.parent.parent / source).read_bytes()).hexdigest()
        entry = {
            "minimums": {}, "reason": "fixture",
            "evidence": {"generated_at": "fixture", "cargo_llvm_cov": "fixture",
                         "rust_llvm": "fixture", "command": "fixture", "source_baseline": "fixture",
                         "source_sha256": source_hash,
                         "metrics": {name: {"covered": 100, "count": 100, "percent": 100}
                                     for name in ("functions", "lines", "regions")}},
        }
        entry["minimums"] = {"functions": "EXTREME"}
        sidecar_json = json.dumps({"version": 1, "files": {source: entry}}).replace('"EXTREME"', token)
        cases += (("sidecar", json.dumps(self.cli_policy(exemptions=[source])),
                   json.dumps(self.cli_report(100, source)), sidecar_json,
                   "invalid JSON in metric override policy", "cli-overrides.json"),)
        for name, config, report, overrides, category, path in cases:
            with self.subTest(input=name):
                completed = self.run_cli_documents(config, report, overrides)
                self.assertEqual(completed.returncode, 1, completed.stderr)
                self.assert_cli_input_error(completed, category)
                self.assertIn(path, completed.stderr)

    def override(self, minimums: dict[str, float]) -> dict:
        return {
            "minimums": minimums,
            "reason": "LLVM attribution is incomplete for the covered defensive branches.",
            "evidence": {
                "generated_at": "2026-10-30T00:00:00Z",
                "cargo_llvm_cov": "cargo-llvm-cov test fixture",
                "rust_llvm": "rustc fixture / LLVM fixture",
                "command": "fixture only",
                "source_baseline": "fixture source",
                "source_sha256": hashlib.sha256((self.root / "src/low.rs").read_bytes()).hexdigest(),
                "metrics": {
                    name: {"covered": 78, "count": 100, "percent": 78.0}
                    for name in ("functions", "lines", "regions")
                },
            },
        }

    def test_accepts_thresholds_and_explicit_aggregation_classification(self) -> None:
        paths = self.write_inputs([
            ("src/checked.rs", summary(95.0, 91.0, 86.0)),
            ("src/low.rs", summary(100.0, 100.0, 100.0)),
        ])
        result = self.check(paths)
        self.assertEqual(result, self.checker.CheckResult(2, 0, ()))

    def test_low_file_fails_even_when_another_file_is_fully_covered(self) -> None:
        paths = self.write_inputs([
            ("src/checked.rs", summary(100.0, 100.0, 100.0)),
            ("src/low.rs", summary(20.0, 20.0, 20.0)),
        ])
        result = self.check(paths)
        self.assertEqual(len(result.errors), 1)
        self.assertTrue(result.errors[0].startswith("src/low.rs:"))
        self.assertIn("functions=20.00%", result.errors[0])

    def test_missing_production_file_fails_even_when_report_has_a_high_summary(self) -> None:
        paths = self.write_inputs([
            ("src/checked.rs", summary(100.0, 100.0, 100.0)),
        ])
        result = self.check(paths)
        self.assertEqual(
            result.errors,
            ("src/low.rs: production source file is missing from the coverage report",),
        )

    def test_rejects_an_exemption_missing_from_the_report(self) -> None:
        paths = self.write_inputs(
            [("src/checked.rs", summary(100.0, 100.0, 100.0))],
            ["src/low.rs"],
            {"src/low.rs": self.override({})},
        )
        result = self.check(paths)
        self.assertEqual(
            result.errors,
            ("src/low.rs: configured exemption is absent from the coverage report",),
        )

    def test_conflicting_classifications_fail_before_report_validation(self) -> None:
        for low_summary in (summary(100, 100, 100), summary(20, 20, 20), None,
                            {"functions": summary(100, 100, 100)["functions"]}):
            with self.subTest(summary=low_summary):
                paths = self.write_inputs([
                    ("src/checked.rs", summary(100, 100, 100)),
                    ("src/low.rs", low_summary),
                ], ["src/low.rs"], {"src/low.rs": self.override({"functions": 78})})
                classification_path = self.root / ".infra/coverage/non-executable-files.json"
                classification = json.loads(classification_path.read_text(encoding="utf-8"))
                classification["qubit-config"].append({
                    "path": "src/low.rs", "reason": "mistakenly classified as non-executable",
                })
                classification_path.write_text(json.dumps(classification), encoding="utf-8")
                with self.assertRaises(self.checker.CheckerInputError) as raised:
                    self.check(paths)
                message = str(raised.exception)
                self.assertIn("src/low.rs", message)
                self.assertIn("threshold_exempt_files", message)
                self.assertIn("non-executable-files.json", message)

    def test_classification_separation_keeps_override_and_non_executable_files_valid(self) -> None:
        paths = self.write_inputs([
            ("src/checked.rs", summary(100, 100, 100)),
            ("src/low.rs", summary(78, 91, 86)),
        ], ["src/low.rs"], {"src/low.rs": self.override({"functions": 78})})
        self.assertEqual(self.check(paths), self.checker.CheckResult(2, 1, ()))

    def test_rejects_malformed_metric_counters(self) -> None:
        malformed = summary(100.0, 100.0, 100.0)
        malformed["lines"]["covered"] = malformed["lines"]["count"] + 1
        paths = self.write_inputs([
            ("src/checked.rs", malformed),
            ("src/low.rs", summary(100.0, 100.0, 100.0)),
        ])
        with self.assertRaisesRegex(self.checker.CheckerInputError, "invalid lines coverage summary"):
            self.check(paths)

    def test_report_metrics_require_percentages_consistent_with_counters(self) -> None:
        for name in ("functions", "lines", "regions"):
            with self.subTest(metric=name):
                inconsistent = summary(100, 100, 100)
                inconsistent[name] = {"covered": 0, "count": 82, "percent": 100.0}
                paths = self.write_inputs([
                    ("src/checked.rs", inconsistent),
                    ("src/low.rs", summary(100, 100, 100)),
                ])
                with self.assertRaisesRegex(self.checker.CheckerInputError, f"inconsistent {name}"):
                    self.check(paths)

    def test_report_metrics_accept_zero_denominator_and_float_rounding(self) -> None:
        valid = summary(100, 100, 100)
        valid["functions"] = {"covered": 0, "count": 82, "percent": 0.0}
        valid["lines"] = {"covered": 1, "count": 3, "percent": 100 / 3 + 1e-11}
        valid["regions"] = {"covered": 0, "count": 0, "percent": 0.0}
        for name in ("functions", "lines", "regions"):
            self.checker.metric({name: valid[name]}, name, "fixture")

        valid["lines"]["percent"] = 100 / 3 + 2e-10
        with self.assertRaisesRegex(self.checker.CheckerInputError, "inconsistent lines"):
            self.checker.metric({"lines": valid["lines"]}, "lines", "fixture")

    def test_report_metrics_reject_nonzero_percent_with_zero_denominator(self) -> None:
        invalid = summary(100, 100, 100)
        invalid["regions"] = {"covered": 0, "count": 0, "percent": 5e-11}
        with self.assertRaisesRegex(self.checker.CheckerInputError, "inconsistent regions"):
            self.checker.metric({"regions": invalid["regions"]}, "regions", "fixture")

    def test_configured_test_only_module_is_not_a_production_coverage_file(self) -> None:
        (self.root / "src/internal_tests.rs").write_text("#[test] fn example() {}\n", encoding="utf-8")
        paths = self.write_inputs([
            ("src/checked.rs", summary(100.0, 100.0, 100.0)),
            ("src/low.rs", summary(100.0, 100.0, 100.0)),
        ])
        classification_path = self.root / ".infra/coverage/non-executable-files.json"
        classification = json.loads(classification_path.read_text(encoding="utf-8"))
        classification["qubit-config"].append({
            "path": "src/internal_tests.rs", "reason": "test-only module has no production code",
        })
        classification_path.write_text(json.dumps(classification), encoding="utf-8")
        result = self.check(paths)
        self.assertEqual(result, self.checker.CheckResult(2, 0, ()))

    def test_override_is_per_metric_and_uses_inclusive_minimum(self) -> None:
        entry = self.override({"functions": 78.0})
        paths = self.write_inputs([
            ("src/checked.rs", summary(100, 100, 100)),
            ("src/low.rs", summary(78, 91, 86)),
        ], ["src/low.rs"], {"src/low.rs": entry})
        self.assertEqual(self.check(paths), self.checker.CheckResult(2, 1, ()))
        paths = self.write_inputs([
            ("src/checked.rs", summary(100, 100, 100)),
            ("src/low.rs", summary(78, 20, 86)),
        ], ["src/low.rs"], {"src/low.rs": entry})
        result = self.check(paths)
        self.assertEqual(len(result.errors), 1)
        self.assertIn("lines=20.00%", result.errors[0])

    def test_changed_source_requires_refreshed_evidence(self) -> None:
        entry = self.override({"functions": 78.0})
        paths = self.write_inputs([
            ("src/checked.rs", summary(100, 100, 100)),
            ("src/low.rs", summary(78, 91, 86)),
        ], ["src/low.rs"], {"src/low.rs": entry})
        source = self.root / "src/low.rs"
        source.write_text("fn changed_low() {}\n", encoding="utf-8")
        with self.assertRaisesRegex(self.checker.CheckerInputError, "source evidence is stale"):
            self.check(paths)
        entry["evidence"]["source_sha256"] = hashlib.sha256(source.read_bytes()).hexdigest()
        paths[2].write_text(json.dumps({
            "version": 1, "files": {"src/low.rs": entry},
        }), encoding="utf-8")
        self.assertEqual(self.check(paths).errors, ())

    def test_override_source_hash_is_required_and_well_formed(self) -> None:
        for invalid_hash in (None, 7, "a" * 63, "g" * 64):
            with self.subTest(invalid_hash=invalid_hash):
                entry = self.override({})
                entry["evidence"]["source_sha256"] = invalid_hash
                paths = self.write_inputs([
                    ("src/checked.rs", summary(100, 100, 100)),
                    ("src/low.rs", summary(100, 100, 100)),
                ], ["src/low.rs"], {"src/low.rs": entry})
                with self.assertRaisesRegex(self.checker.CheckerInputError, "valid source_sha256"):
                    self.check(paths)

    def test_override_source_rejects_noncanonical_and_symlink_escape(self) -> None:
        evidence = {"source_sha256": "0" * 64}
        for source in ("src/./low.rs", "src/../src/low.rs", "../outside.rs"):
            with self.subTest(source=source):
                with self.assertRaisesRegex(self.checker.CheckerInputError, "outside configured exceptions"):
                    self.checker.validate_override_source(self.root, source, evidence, {"src/low.rs"})
        outside_directory = tempfile.TemporaryDirectory()
        self.addCleanup(outside_directory.cleanup)
        outside = Path(outside_directory.name) / "outside-coverage-source.rs"
        outside.write_text("fn outside() {}\n", encoding="utf-8")
        (self.root / "src/escape.rs").symlink_to(outside)
        escaped_hash = hashlib.sha256(outside.read_bytes()).hexdigest()
        with self.assertRaisesRegex(self.checker.CheckerInputError, "cannot validate override source"):
            self.checker.validate_override_source(
                self.root, "src/escape.rs", {"source_sha256": escaped_hash}, {"src/escape.rs"}
            )

    def test_line_override_applies_at_normal_threshold(self) -> None:
        paths = self.write_inputs([
            ("src/checked.rs", summary(100, 100, 100)),
            ("src/low.rs", summary(100, 90, 100)),
        ], ["src/low.rs"], {"src/low.rs": self.override({"lines": 89.11})})
        result = self.check(paths)
        self.assertEqual(result.errors, ())
        self.assertEqual(result.exempt_files, 1)

    def test_override_boundaries_match_normal_thresholds(self) -> None:
        cases = [
            ("lines", 89.11, [
                (89.10, False, 1), (89.11, True, 1), (89.99, True, 1),
                (90.0, True, 1), (90.01, True, 0),
            ]),
            ("regions", 83.37, [
                (83.36, False, 1), (83.37, True, 1), (84.99, True, 1),
                (85.0, True, 1), (85.01, True, 0),
            ]),
            ("functions", 77.50, [
                (77.49, False, 1), (77.50, True, 1), (94.99, True, 1),
                (95.0, True, 0), (95.01, True, 0),
            ]),
        ]
        metric_indexes = {"functions": 0, "lines": 1, "regions": 2}
        for name, minimum, observations in cases:
            for observed, should_pass, expected_exempt_files in observations:
                with self.subTest(metric=name, observed=observed):
                    values = [100.0, 100.0, 100.0]
                    values[metric_indexes[name]] = observed
                    paths = self.write_inputs([
                        ("src/checked.rs", summary(100, 100, 100)),
                        ("src/low.rs", summary(*values)),
                    ], ["src/low.rs"], {
                        "src/low.rs": self.override({name: minimum}),
                    })
                    result = self.check(paths)
                    self.assertEqual(result.exempt_files, expected_exempt_files)
                    if should_pass:
                        self.assertEqual(result.errors, ())
                    else:
                        self.assertEqual(len(result.errors), 1)
                        self.assertIn(f"{name}={observed:.2f}%", result.errors[0])

    def test_strict_threshold_equalities_still_fail_without_matching_override(self) -> None:
        for values, overrides, failed_metric in [
            ((100, 90, 100), {}, "lines"),
            ((100, 100, 85), {}, "regions"),
            ((100, 90, 100), {"functions": 77.5}, "lines"),
        ]:
            with self.subTest(values=values, overrides=overrides):
                paths = self.write_inputs([
                    ("src/checked.rs", summary(100, 100, 100)),
                    ("src/low.rs", summary(*values)),
                ], ["src/low.rs"], {
                    "src/low.rs": self.override(overrides),
                })
                result = self.check(paths)
                self.assertEqual(result.exempt_files, 0)
                self.assertEqual(len(result.errors), 1)
                self.assertIn(f"{failed_metric}=", result.errors[0])

    def test_count_derived_percent_controls_rounding_boundaries_and_diagnostics(self) -> None:
        def measured(name: str, covered: int, count: int, percent: float):
            result = summary(100, 100, 100)
            result[name] = {"covered": covered, "count": count, "percent": percent}
            return result

        for name, covered, count, threshold in (
            ("functions", 95, 100, 95.0),
            ("lines", 90, 100, 90.0),
            ("regions", 85, 100, 85.0),
        ):
            for delta in (0.0, -5e-11, 5e-11):
                with self.subTest(metric=name, delta=delta):
                    values = measured(name, covered, count, threshold + delta)
                    paths = self.write_inputs([
                        ("src/checked.rs", summary(100, 100, 100)),
                        ("src/low.rs", values),
                    ])
                    result = self.check(paths)
                    if name == "functions":
                        self.assertEqual(result.errors, ())
                    else:
                        self.assertEqual(len(result.errors), 1)
                        self.assertIn(f"{name}={threshold:.2f}% ({covered}/{count};", result.errors[0])

                    paths = self.write_inputs([
                        ("src/checked.rs", summary(100, 100, 100)),
                        ("src/low.rs", values),
                    ], ["src/low.rs"], {"src/low.rs": self.override({name: threshold})})
                    result = self.check(paths)
                    self.assertEqual(result.errors, ())
                    self.assertEqual(result.exempt_files, 0 if name == "functions" else 1)

        paths = self.write_inputs([
            ("src/checked.rs", summary(100, 100, 100)),
            ("src/low.rs", measured("functions", 8911, 10000, 89.11 - 5e-11)),
        ], ["src/low.rs"], {"src/low.rs": self.override({"functions": 89.11})})
        result = self.check(paths)
        self.assertEqual(result.exempt_files, 1)
        self.assertEqual(result.errors, ())

        paths = self.write_inputs([
            ("src/checked.rs", summary(100, 100, 100)),
            ("src/low.rs", measured("functions", 94, 100, 94.0 - 5e-11)),
        ], ["src/low.rs"], {"src/low.rs": self.override({"functions": 95.0})})
        self.assertIn("functions=94.00% (94/100; requires >=95.00%)", self.check(paths).errors[0])

        paths = self.write_inputs([
            ("src/checked.rs", summary(100, 100, 100)),
            ("src/low.rs", measured("lines", 90, 100, 90.0 + 5e-11)),
        ], ["src/low.rs"], {"src/low.rs": self.override({"lines": 89.0})})
        self.assertEqual(self.check(paths).exempt_files, 1)

    def test_decimal_threshold_equalities_use_exact_count_fractions(self) -> None:
        def exact_metric(name: str, covered: int, count: int, percent: str):
            values = summary(100, 100, 100)
            values[name] = {"covered": covered, "count": count, "percent": float(percent)}
            return values

        # The old float calculation rounded 901 / 1000 * 100 above 90.1,
        # incorrectly passing the strict lines threshold.
        self.assertGreater(901 / 1000 * 100, 90.1)
        paths = self.write_inputs([
            ("src/checked.rs", summary(100, 100, 100)),
            ("src/low.rs", exact_metric("lines", 901, 1000, "90.1")),
        ])
        config = json.loads(paths[1].read_text(encoding="utf-8"))
        config["thresholds"]["lines"] = 90.1
        paths[1].write_text(json.dumps(config), encoding="utf-8")
        self.assertIn("lines=90.10% (901/1000; requires >90.10%)", self.check(paths).errors[0])

        # Inclusive function thresholds accept exact equality (and the float
        # implementation previously rounded this count-derived value below).
        self.assertLess(407 / 500 * 100, 81.4)
        paths = self.write_inputs([
            ("src/checked.rs", summary(100, 100, 100)),
            ("src/low.rs", exact_metric("functions", 407, 500, "81.4")),
        ])
        config_path = paths[1]
        config = json.loads(config_path.read_text(encoding="utf-8"))
        config["thresholds"]["functions"] = 81.4
        config_path.write_text(json.dumps(config), encoding="utf-8")
        self.assertEqual(self.check(paths).errors, ())

        # Nearby integer counts still fall on the correct side of the strict
        # threshold, and normal threshold passes do not consume an exception.
        for covered, should_pass, expected_exempt_files in (
            (899, False, 1), (900, True, 1), (901, True, 0),
        ):
            with self.subTest(covered=covered):
                paths = self.write_inputs([
                    ("src/checked.rs", summary(100, 100, 100)),
                    ("src/low.rs", exact_metric("lines", covered, 1000, str(covered / 10))),
                ], ["src/low.rs"], {"src/low.rs": self.override({"lines": 90.0})})
                result = self.check(paths)
                self.assertEqual(result.errors == (), should_pass)
                self.assertEqual(result.exempt_files, expected_exempt_files)

    def test_override_below_minimum_and_zero_coverage_fail(self) -> None:
        entry = self.override({"functions": 78.0})
        paths = self.write_inputs([
            ("src/checked.rs", summary(100, 100, 100)),
            ("src/low.rs", summary(77.99, 91, 86)),
        ], ["src/low.rs"], {"src/low.rs": entry})
        self.assertIn("functions=77.99%", self.check(paths).errors[0])
        entry = self.override({"functions": 78.0, "lines": 70.0, "regions": 60.0})
        paths = self.write_inputs([
            ("src/checked.rs", summary(100, 100, 100)),
            ("src/low.rs", summary(0, 0, 0)),
        ], ["src/low.rs"], {"src/low.rs": entry})
        self.assertEqual(len(self.check(paths).errors), 1)

    def test_exception_summary_is_always_validated(self) -> None:
        invalid_summaries = [None, {"functions": summary(100, 100, 100)["functions"]}]
        invalid_summaries.append(summary(100, 100, 100))
        invalid_summaries[-1]["lines"]["covered"] = 101
        invalid_summaries.append(summary(100, 100, 100))
        invalid_summaries[-1]["regions"]["percent"] = float("nan")
        for invalid in invalid_summaries:
            with self.subTest(invalid=invalid):
                paths = self.write_inputs([
                    ("src/checked.rs", summary(100, 100, 100)),
                    ("src/low.rs", invalid),
                ], ["src/low.rs"], {"src/low.rs": self.override({})})
                with self.assertRaises(self.checker.CheckerInputError):
                    self.check(paths)

    def test_override_policy_fails_closed(self) -> None:
        for sidecar in [
            None,
            {"version": 2, "files": {}},
            {"version": 1, "files": {"src/low.rs": {**self.override({}), "minimums": {"branches": 1}}}},
            {"version": 1, "files": {"src/low.rs": {**self.override({}), "reason": " "}}},
            {"version": 1, "files": {"src/low.rs": {"minimums": {}, "reason": "missing evidence"}}},
            {"version": 1, "files": {"src/low.rs": self.override({"functions": float("inf")})}},
            {"version": 1, "files": {"src/low.rs": self.override({"functions": 101})}},
            {"version": 1, "files": {"../outside.rs": self.override({})}},
        ]:
            paths = self.write_inputs([
                ("src/checked.rs", summary(100, 100, 100)),
                ("src/low.rs", summary(100, 100, 100)),
            ], ["src/low.rs"])
            sidecar_path = paths[2]
            if sidecar is None:
                sidecar_path.unlink()
            else:
                sidecar_path.write_text(json.dumps(sidecar), encoding="utf-8")
            with self.assertRaises(self.checker.CheckerInputError):
                self.check(paths)

    def test_sidecar_metrics_require_consistent_percentages_and_valid_types(self) -> None:
        for name in ("functions", "lines", "regions"):
            with self.subTest(metric=name):
                entry = self.override({})
                entry["evidence"]["metrics"][name] = {
                    "covered": 0, "count": 82, "percent": 100.0,
                }
                paths = self.write_inputs([
                    ("src/checked.rs", summary(100, 100, 100)),
                    ("src/low.rs", summary(100, 100, 100)),
                ], ["src/low.rs"], {"src/low.rs": entry})
                with self.assertRaisesRegex(self.checker.CheckerInputError, f"inconsistent {name} evidence"):
                    self.check(paths)

        for percent in ("78.0", True):
            with self.subTest(percent=percent):
                entry = self.override({})
                entry["evidence"]["metrics"]["functions"]["percent"] = percent
                paths = self.write_inputs([
                    ("src/checked.rs", summary(100, 100, 100)),
                    ("src/low.rs", summary(100, 100, 100)),
                ], ["src/low.rs"], {"src/low.rs": entry})
                with self.assertRaisesRegex(self.checker.CheckerInputError, "invalid functions evidence"):
                    self.check(paths)

    def test_sidecar_metrics_accept_zero_denominator_and_float_rounding(self) -> None:
        entry = self.override({})
        entry["evidence"]["metrics"] = {
            "functions": {"covered": 0, "count": 82, "percent": 0.0},
            "lines": {"covered": 1, "count": 3, "percent": 100 / 3 + 1e-11},
            "regions": {"covered": 0, "count": 0, "percent": 0.0},
        }
        paths = self.write_inputs([
            ("src/checked.rs", summary(100, 100, 100)),
            ("src/low.rs", summary(100, 100, 100)),
        ], ["src/low.rs"], {"src/low.rs": entry})
        self.assertEqual(self.check(paths).errors, ())

    def test_sidecar_metrics_reject_nonzero_percent_with_zero_denominator(self) -> None:
        entry = self.override({})
        entry["evidence"]["metrics"]["regions"] = {
            "covered": 0, "count": 0, "percent": 5e-11,
        }
        paths = self.write_inputs([
            ("src/checked.rs", summary(100, 100, 100)),
            ("src/low.rs", summary(100, 100, 100)),
        ], ["src/low.rs"], {"src/low.rs": entry})
        with self.assertRaisesRegex(self.checker.CheckerInputError, "inconsistent regions evidence"):
            self.check(paths)

    def test_exception_must_be_reported(self) -> None:
        paths = self.write_inputs([("src/checked.rs", summary(100, 100, 100))], ["src/low.rs"], {
            "src/low.rs": self.override({}),
        })
        self.assertIn("configured exemption is absent", self.check(paths).errors[0])


class CoveragePolicyDocumentationTests(unittest.TestCase):
    def test_bilingual_policy_matches_sidecar_evidence(self) -> None:
        root = Path(__file__).resolve().parent.parent
        files = json.loads(
            (root / "scripts/coverage-metric-overrides.json").read_text(encoding="utf-8")
        )["files"]
        metrics = ("functions", "lines", "regions")
        expected_rows = []
        for path, item in sorted(files.items()):
            evidence = item["evidence"]
            cells = [f"`{path}`"]
            for name in metrics:
                metric = evidence["metrics"][name]
                cells.append(
                    f"{metric['percent']:.2f}% ({metric['covered']}/{metric['count']})"
                )
            cells.append("; ".join(
                f"{name} >= {item['minimums'][name]}"
                for name in metrics if name in item["minimums"]
            ))
            expected_rows.append("| " + " | ".join(cells) + " |")
        for name in ("coverage_policy.md", "coverage_policy.zh_CN.md"):
            with self.subTest(document=name):
                text = (root / "doc" / name).read_text(encoding="utf-8")
                actual_rows = [
                    line for line in text.splitlines() if line.startswith("| `src/")
                ]
                self.assertCountEqual(actual_rows, expected_rows)
                for item in files.values():
                    for field in ("generated_at", "source_baseline", "source_sha256"):
                        self.assertIn(item["evidence"][field], text)
if __name__ == "__main__":
    unittest.main()

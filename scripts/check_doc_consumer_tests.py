#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Regression tests for the documentation consumer checker."""

from __future__ import annotations

import importlib.machinery
import importlib.util
from pathlib import Path
import sys
import tempfile
import tomllib
import unittest
from unittest.mock import patch

SCRIPT = Path(__file__).with_name("check-doc-consumer.py")
LOADER = importlib.machinery.SourceFileLoader("check_doc_consumer", str(SCRIPT))
SPEC = importlib.util.spec_from_loader(LOADER.name, LOADER)
assert SPEC is not None
CHECKER = importlib.util.module_from_spec(SPEC)
sys.modules[LOADER.name] = CHECKER
LOADER.exec_module(CHECKER)
FIXTURE_MANIFEST = Path("tests/fixtures/doc_consumer/Cargo.toml")

VALID_TOML = '''<!-- consumer-dependencies: diagnostics -->
```toml
[dependencies]
qubit-config = { version = "0.16", path = "../rs-config" }
qubit-datatype = { version = "^0.16", default-features = false, features = ["converter"] }
```
'''
VALID_RUST = '''use qubit_config::{Config, ConfigError, ConfigErrorKind};
use qubit_datatype::DataType;
fn main() {}
'''
VALID_MIGRATION_TOML = '''<!-- consumer-dependencies: time_migration -->
```toml
[dependencies]
qubit-config = { version = "^0.16", features = ["time"] }
serde = { version = "^1.0", features = ["derive"] }
time = { version = "^0.3", features = ["serde", "parsing", "formatting", "macros"] }
```
'''
VALID_MIGRATION_RUST = "fn main() {}\n"
VALID_DOC = VALID_TOML + '''
<!-- example: config_error_diagnostics -->
```rust
'''+ VALID_RUST + '''```
''' + VALID_MIGRATION_TOML + '''
<!-- example: config_time_migration -->
```rust
''' + VALID_MIGRATION_RUST + '''```
'''


class DependencyBlockTests(unittest.TestCase):
    def test_valid_bilingual_blocks_are_accepted(self) -> None:
        docs = {"doc/user_guide.md": VALID_DOC, "doc/user_guide.zh_CN.md": VALID_DOC}
        self.assertEqual(CHECKER.validate_documents(docs), [])

    def test_time_migration_dependencies_require_direct_serde_and_time(self) -> None:
        incomplete = VALID_DOC.replace('serde = { version = "^1.0", features = ["derive"] }\n', "")
        errors = CHECKER.validate_documents(
            {"doc/user_guide.md": incomplete, "doc/user_guide.zh_CN.md": VALID_DOC}
        )
        self.assertTrue(any("time migration dependencies expected" in error for error in errors))

    def test_time_migration_language_dependency_mismatch_fails(self) -> None:
        changed = VALID_DOC.replace('features = ["time"]', 'features = ["full"]')
        errors = CHECKER.validate_documents(
            {"doc/user_guide.md": VALID_DOC, "doc/user_guide.zh_CN.md": changed}
        )
        self.assertTrue(any("time migration dependencies expected" in error for error in errors))

    def test_time_migration_dependency_block_rejects_extra_tables(self) -> None:
        changed = VALID_DOC.replace(
            "[dependencies]\nqubit-config = { version = \"^0.16\", features = [\"time\"] }",
            "[dependencies]\nqubit-config = { version = \"^0.16\", features = [\"time\"] }\n\n[patch.crates-io]",
        )
        errors = CHECKER.validate_documents(
            {"doc/user_guide.md": changed, "doc/user_guide.zh_CN.md": VALID_DOC}
        )
        self.assertTrue(any("unexpected TOML tables" in error for error in errors))

    def test_missing_and_duplicate_markers_fail(self) -> None:
        self.assertTrue(
            CHECKER.validate_documents(
                {"doc/user_guide.md": "", "doc/user_guide.zh_CN.md": VALID_TOML}
            )
        )
        duplicate = VALID_TOML + "\n<!-- consumer-dependencies: diagnostics -->\n```toml\n[dependencies]\nqubit-config = \"0.15\"\n```\n"
        self.assertTrue(CHECKER.validate_documents({"doc/user_guide.md": duplicate, "doc/user_guide.zh_CN.md": VALID_TOML}))

    def test_invalid_toml_and_missing_datatype_fail(self) -> None:
        malformed = "<!-- consumer-dependencies: diagnostics -->\n```toml\n[dependencies\n```\n"
        self.assertTrue(
            CHECKER.validate_documents(
                {"doc/user_guide.md": malformed, "doc/user_guide.zh_CN.md": VALID_TOML}
            )
        )
        missing = VALID_TOML.replace('qubit-datatype = { version = "^0.16", default-features = false, features = ["converter"] }\n', '')
        self.assertTrue(
            CHECKER.validate_documents(
                {"doc/user_guide.md": missing, "doc/user_guide.zh_CN.md": missing}
            )
        )

    def test_extra_direct_dependency_fails_even_when_bilingual_blocks_match(self) -> None:
        unexpected = VALID_TOML.replace(
            'qubit-config = { version = "0.16", path = "../rs-config" }\n',
            'qubit-config = { version = "0.16", path = "../rs-config" }\nserde = "1"\n',
        )
        errors = CHECKER.validate_documents(
            {"doc/user_guide.md": unexpected, "doc/user_guide.zh_CN.md": unexpected}
        )
        self.assertTrue(any("unexpected direct dependencies" in error for error in errors))

    def test_documented_dependency_versions_must_match_expected_values(self) -> None:
        for name, changed in (
            ("qubit-config", VALID_TOML.replace('version = "0.16"', 'version = "0.14"', 1)),
            (
                "qubit-datatype",
                VALID_TOML.replace('qubit-datatype = { version = "^0.16"', 'qubit-datatype = { version = "^0.14"'),
            ),
        ):
            with self.subTest(dependency=name):
                errors = CHECKER.validate_documents(
                    {"doc/user_guide.md": changed, "doc/user_guide.zh_CN.md": changed}
                )
                self.assertTrue(any(f"{name}" in error and "expected" in error for error in errors))

    def test_bilingual_dependency_mismatch_fails(self) -> None:
        changed = VALID_TOML.replace('version = "0.16"', 'version = "0.14"', 1)
        self.assertTrue(CHECKER.validate_documents({"doc/user_guide.md": VALID_TOML, "doc/user_guide.zh_CN.md": changed}))

    def test_datatype_sibling_path_is_rejected(self) -> None:
        invalid = VALID_TOML.replace(
            'qubit-datatype = { version = "^0.16",',
            'qubit-datatype = { version = "^0.16", path = "../rs-datatype",',
        )
        errors = CHECKER.validate_documents(
            {"doc/user_guide.md": invalid, "doc/user_guide.zh_CN.md": invalid}
        )
        self.assertTrue(any("qubit-datatype" in error and "expected" in error for error in errors))

    def test_expected_versions_follow_manifest(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "Cargo.toml").write_text(
                '[package]\nname = "qubit-config"\nversion = "0.16.3"\n'
                '[dependencies]\nqubit-datatype = { version = "^0.16", features = ["converter"] }\n',
                encoding="utf-8",
            )
            self.assertEqual(
                CHECKER.expected_dependencies(root),
                {
                    "qubit-config": {"version": "0.16", "path": "../rs-config"},
                    "qubit-datatype": {
                        "version": "^0.16",
                        "default-features": False,
                        "features": ["converter"],
                    },
                },
            )


class TemporaryConsumerTests(unittest.TestCase):
    def _root_with_fixture(self, directory: str) -> Path:
        root = Path(directory)
        (root / "examples").mkdir()
        (root / "examples/config_error_diagnostics.rs").write_text(VALID_RUST, encoding="utf-8")
        (root / "examples/config_time_migration.rs").write_text(
            VALID_MIGRATION_RUST, encoding="utf-8"
        )
        fixture = root / FIXTURE_MANIFEST
        fixture.parent.mkdir(parents=True)
        (root / "Cargo.toml").write_text(
            '[package]\nname = "qubit-config"\nversion = "0.16.2"\n'
            '[dependencies]\nqubit-datatype = { version = "^0.16", features = ["converter"] }\n',
            encoding="utf-8",
        )
        fixture.write_text(CHECKER._manifest(CHECKER.expected_dependencies(root), root), encoding="utf-8")
        (fixture.parent / "src").mkdir()
        (fixture.parent / "src/main.rs").write_text("fn main() {}\n", encoding="utf-8")
        return root

    def test_generated_manifest_keeps_datatype_on_the_registry(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory) / "rs-config"
            root.mkdir()
            manifest = tomllib.loads(CHECKER._manifest(CHECKER.expected_dependencies(), root))
            self.assertEqual(
                manifest["dependencies"]["qubit-datatype"],
                {"version": "^0.16", "default-features": False, "features": ["converter"]},
            )

    def test_consumers_resolve_the_local_crate_in_temporary_projects(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = self._root_with_fixture(directory)
            docs = {"doc/user_guide.md": VALID_DOC, "doc/user_guide.zh_CN.md": VALID_DOC}
            projects = []

            def success(command, *, cwd, env, **kwargs):
                self.assertEqual(cwd, root)
                self.assertEqual(command[:3], ["cargo", "run", "--manifest-path"])
                manifest_path = Path(command[3])
                self.assertTrue(manifest_path.is_absolute())
                self.assertFalse((manifest_path.parent / "Cargo.lock").exists())
                manifest = tomllib.loads(manifest_path.read_text(encoding="utf-8"))
                self.assertEqual(manifest["workspace"], {})
                self.assertNotIn("dev-dependencies", manifest)
                dependencies = manifest["dependencies"]
                self.assertEqual(dependencies["qubit-config"]["path"], str(root.resolve()))
                if "qubit-datatype" in dependencies:
                    self.assertEqual(
                        dependencies,
                        {
                            "qubit-config": {"version": "0.16", "path": str(root.resolve())},
                            "qubit-datatype": {
                                "version": "^0.16",
                                "default-features": False,
                                "features": ["converter"],
                            },
                        },
                    )
                else:
                    self.assertEqual(set(dependencies), {"qubit-config", "serde", "time"})
                    self.assertIn(dependencies["qubit-config"]["features"], (["time"], ["full"]))
                    self.assertEqual((manifest_path.parent / "src/main.rs").read_text(), VALID_MIGRATION_RUST)
                (manifest_path.parent / "Cargo.lock").write_text("generated lockfile", encoding="utf-8")
                projects.append(manifest_path.parent)
                return type("Result", (), {"returncode": 0, "stdout": "", "stderr": ""})()

            with patch.object(CHECKER, "ROOT", root), patch.object(
                CHECKER.subprocess, "run", side_effect=success
            ):
                self.assertEqual(CHECKER.compile_document_consumers(docs), [])
            self.assertEqual(len(set(projects)), 6)
            self.assertTrue(all(not project.exists() for project in projects))

    def test_fixture_dependency_mismatch_fails_before_cargo(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = self._root_with_fixture(directory)
            manifest = root / FIXTURE_MANIFEST
            manifest.write_text(manifest.read_text().replace('version = "0.16", path', 'version = "0.14", path', 1), encoding="utf-8")
            with patch.object(CHECKER, "ROOT", root), patch.object(CHECKER.subprocess, "run") as run:
                errors = CHECKER.compile_document_consumers({"doc/user_guide.md": VALID_DOC, "doc/user_guide.zh_CN.md": VALID_DOC})
            self.assertTrue(any("fixture" in error.lower() and "qubit-config" in error for error in errors))
            run.assert_not_called()

    def test_fixture_rejects_datatype_sibling_path_before_cargo(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = self._root_with_fixture(directory)
            manifest = root / FIXTURE_MANIFEST
            manifest.write_text(
                manifest.read_text().replace(
                    'version = "^0.16", default-features',
                    'version = "^0.16", path = "../../../../rs-datatype", default-features',
                ),
                encoding="utf-8",
            )
            with patch.object(CHECKER, "ROOT", root), patch.object(CHECKER.subprocess, "run") as run:
                errors = CHECKER.compile_document_consumers(
                    {"doc/user_guide.md": VALID_DOC, "doc/user_guide.zh_CN.md": VALID_DOC}
                )
            self.assertTrue(any("qubit-datatype" in error and "fixture" in error for error in errors))
            run.assert_not_called()

    def test_doc_consumer_inherits_cargo_target_dir(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = self._root_with_fixture(directory)
            inherited_target = str(root / "shared-target")

            def success(*_args, cwd, env, **_kwargs):
                self.assertEqual(cwd, root)
                self.assertEqual(env["CARGO_TARGET_DIR"], inherited_target)
                return type("Result", (), {"returncode": 0, "stdout": "", "stderr": ""})()

            with patch.object(CHECKER, "ROOT", root), patch.dict(
                CHECKER.os.environ, {"CARGO_TARGET_DIR": inherited_target}
            ), patch.object(CHECKER.subprocess, "run", side_effect=success):
                self.assertEqual(
                    CHECKER.compile_document_consumers(
                        {"doc/user_guide.md": VALID_DOC, "doc/user_guide.zh_CN.md": VALID_DOC}
                    ),
                    [],
                )

    def test_doc_consumer_uses_fallback_target_dir_when_unset(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = self._root_with_fixture(directory)
            fallback_target = str(root / "target" / "doc-consumer")

            def success(*_args, cwd, env, **_kwargs):
                self.assertEqual(cwd, root)
                self.assertEqual(env["CARGO_TARGET_DIR"], fallback_target)
                return type("Result", (), {"returncode": 0, "stdout": "", "stderr": ""})()

            with patch.object(CHECKER, "ROOT", root), patch.dict(
                CHECKER.os.environ, {}, clear=True
            ), patch.object(CHECKER.subprocess, "run", side_effect=success):
                self.assertEqual(
                    CHECKER.compile_document_consumers(
                        {"doc/user_guide.md": VALID_DOC, "doc/user_guide.zh_CN.md": VALID_DOC}
                    ),
                    [],
                )

    def test_doc_consumer_preserves_explicit_rustup_toolchain(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = self._root_with_fixture(directory)
            selected = "1.88.0"

            def success(*_args, cwd, env, **_kwargs):
                self.assertEqual(cwd, root)
                self.assertEqual(env["RUSTUP_TOOLCHAIN"], selected)
                return type("Result", (), {"returncode": 0, "stdout": "", "stderr": ""})()

            with patch.object(CHECKER, "ROOT", root), patch.dict(
                CHECKER.os.environ, {"RUSTUP_TOOLCHAIN": selected}
            ), patch.object(CHECKER.subprocess, "run", side_effect=success):
                self.assertEqual(
                    CHECKER.compile_document_consumers(
                        {"doc/user_guide.md": VALID_DOC, "doc/user_guide.zh_CN.md": VALID_DOC}
                    ),
                    [],
                )

    def test_cargo_run_failure_is_reported(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = self._root_with_fixture(directory)
            with patch.object(CHECKER, "ROOT", root), patch.object(
                CHECKER.subprocess,
                "run",
                return_value=type(
                    "Result",
                    (),
                    {"returncode": 101, "stdout": "", "stderr": "cargo failed"},
                )(),
            ):
                errors = CHECKER.compile_document_consumers({"doc/user_guide.md": VALID_DOC, "doc/user_guide.zh_CN.md": VALID_DOC})
            self.assertTrue(any("cargo failed" in error for error in errors))

    def test_missing_rust_example_marker_fails_before_cargo(self) -> None:
        malformed = VALID_TOML + "\n```rust\n" + VALID_RUST + "```\n"
        documents = {
            "doc/user_guide.md": malformed,
            "doc/user_guide.zh_CN.md": malformed,
        }
        for document in documents.values():
            block, error = CHECKER._marked_block(
                document, CHECKER.EXAMPLE_MARKER, "rust"
            )
            self.assertIsNone(block)
            self.assertIn("found 0", error or "")
        with patch.object(CHECKER.subprocess, "run") as run:
            errors = CHECKER.compile_document_consumers(documents)
        self.assertTrue(any("found 0" in error for error in errors))
        run.assert_not_called()

    def test_duplicate_rust_example_marker_fails_before_cargo(self) -> None:
        duplicate = "\n<!-- example: config_error_diagnostics -->\n```rust\nfn main() {}\n```\n"
        malformed = VALID_DOC + duplicate
        documents = {
            "doc/user_guide.md": malformed,
            "doc/user_guide.zh_CN.md": malformed,
        }
        for document in documents.values():
            block, error = CHECKER._marked_block(
                document, CHECKER.EXAMPLE_MARKER, "rust"
            )
            self.assertIsNone(block)
            self.assertIn("found 2", error or "")
        with patch.object(CHECKER.subprocess, "run") as run:
            errors = CHECKER.compile_document_consumers(documents)
        self.assertTrue(any("found 2" in error for error in errors))
        run.assert_not_called()

    def test_missing_source_fails(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = self._root_with_fixture(directory)
            (root / "examples/config_error_diagnostics.rs").unlink()
            with patch.object(CHECKER, "ROOT", root):
                errors = CHECKER.compile_document_consumers({"doc/user_guide.md": VALID_DOC, "doc/user_guide.zh_CN.md": VALID_DOC})
            self.assertTrue(any("source" in error.lower() for error in errors))

    def test_displayed_migration_source_must_match_the_canonical_example(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = self._root_with_fixture(directory)
            changed = VALID_DOC.replace("fn main() {}", "fn main() { println!(\"changed\"); }")
            documents = {"doc/user_guide.md": changed, "doc/user_guide.zh_CN.md": changed}
            with patch.object(CHECKER, "ROOT", root), patch.object(CHECKER.subprocess, "run") as run:
                errors = CHECKER.compile_document_consumers(documents)
            self.assertTrue(any("displayed time migration source differs" in error for error in errors))
            self.assertEqual(run.call_count, 2, "only the existing diagnostics consumers should run")


if __name__ == "__main__":
    unittest.main()

#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Integration tests for the project coverage gate wrapper."""

from __future__ import annotations

import json
import hashlib
import os
import signal
import shutil
import subprocess
import tempfile
import textwrap
import unittest
from unittest.mock import patch
from pathlib import Path


ROOT = Path(__file__).resolve().parent.parent


def real_tools_helper(relative_path: str) -> Path:
    """Resolve one shared helper from bootstrap's declared tools checkout."""
    declared_root = os.environ.get("RS_INFRA_SHARED_ROOT", "")
    actual_root = Path(declared_root).expanduser() if declared_root else None
    helper = actual_root / relative_path if actual_root is not None else None
    if helper is None or not helper.is_file():
        actual = str(actual_root.resolve() if actual_root is not None else "<unset>")
        missing = str(helper if helper is not None else Path("$RS_INFRA_SHARED_ROOT") / relative_path)
        raise RuntimeError(
            f"invalid RS_INFRA_SHARED_ROOT: actual path {actual}; missing helper {missing}. "
            "For direct execution, set RS_INFRA_SHARED_ROOT to the rs-infra-tools root, e.g. "
            "RS_INFRA_SHARED_ROOT=<that root> python3 -B scripts/coverage_pipeline_tests.py"
        )
    return helper.resolve()


class CoveragePipelineTests(unittest.TestCase):
    def setUp(self) -> None:
        self.temporary_directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary_directory.cleanup)
        self.temporary_root = Path(self.temporary_directory.name)
        self.root = self.temporary_root / "project"
        self.root.mkdir()
        self.git_environment = self.isolated_git_environment(self.temporary_root)
        (self.root / ".infra/bin").mkdir(parents=True)
        (self.root / ".infra/lib").mkdir(parents=True)
        (self.root / ".infra/coverage").mkdir(parents=True)
        (self.root / "scripts").mkdir()
        (self.root / "src").mkdir()
        (self.root / ".infra/ci").mkdir(parents=True)
        (self.root / "src/app.rs").write_text("fn app() {}\n", encoding="utf-8")
        (self.root / "src/lib.rs").write_text("mod app;\n", encoding="utf-8")
        (self.root / "scripts/coverage-metric-overrides.json").write_text(
            json.dumps({"version": 1, "files": {
                "src/app.rs": {
                    "minimums": {"functions": 78.0},
                    "reason": "A generated fixture models a measured attribution gap.",
                    "evidence": {
                        "generated_at": "fixture timestamp",
                        "cargo_llvm_cov": "fixture tool",
                        "rust_llvm": "fixture toolchain",
                        "command": "fixture command",
                        "source_baseline": "fixture source",
                        "source_sha256": hashlib.sha256(
                            (self.root / "src/app.rs").read_bytes()
                        ).hexdigest(),
                        "metrics": {
                            name: {"covered": 78, "count": 100, "percent": 78.0}
                            for name in ("functions", "lines", "regions")
                        },
                    },
                },
            }}), encoding="utf-8"
        )
        shutil.copy(ROOT / "scripts/check-project-coverage.sh", self.root / "scripts/check-project-coverage.sh")
        shutil.copy(ROOT / "scripts/check-coverage-files.py", self.root / "scripts/check-coverage-files.py")
        shutil.copy(ROOT / ".infra/bootstrap.sh", self.root / ".infra/bootstrap.sh")
        shutil.copy(ROOT / ".infra/bin/coverage.sh", self.root / ".infra/bin/coverage.sh")
        shutil.copy(ROOT / ".infra/project-coverage-check.local.sh", self.root / ".infra/project-coverage-check.local.sh")
        self.shared_root = self.root / "shared"
        (self.shared_root / ".infra/lib").mkdir(parents=True)
        (self.shared_root / ".infra/lib/coverage-report.sh").write_text("#!/usr/bin/env bash\nexit 0\n", encoding="utf-8")
        (self.shared_root / ".infra/lib/coverage-report.sh").chmod(0o755)
        (self.shared_root / ".infra/lib/cleanup-build-artifacts.sh").write_text("cleanup_build_artifacts() { :; }\n", encoding="utf-8")
        shutil.copy(ROOT / ".infra/bin/ci-check.sh", self.root / ".infra/bin/ci-check.sh")
        (self.root / "scripts/check-project-coverage.sh").chmod(0o755)
        (self.root / ".infra/bootstrap.sh").chmod(0o755)
        (self.root / ".infra/bin/coverage.sh").chmod(0o755)
        (self.root / ".infra/project-coverage-check.local.sh").chmod(0o755)
        self.log = self.root / "pipeline.log"
        self.write_config()
        dependency = self.temporary_root / "locked-dependency"
        dependency.mkdir()
        subprocess.run([shutil.which("git") or "git", "init", "-b", "main", str(dependency)], env=self.git_environment, check=True, capture_output=True)
        subprocess.run([shutil.which("git") or "git", "-C", str(dependency), "config", "user.name", "Coverage Fixture"], env=self.git_environment, check=True)
        subprocess.run([shutil.which("git") or "git", "-C", str(dependency), "config", "user.email", "coverage@example.invalid"], env=self.git_environment, check=True)
        (dependency / "fixture.txt").write_text("locked dependency\n", encoding="utf-8")
        subprocess.run([shutil.which("git") or "git", "-C", str(dependency), "add", "."], env=self.git_environment, check=True)
        subprocess.run([shutil.which("git") or "git", "-C", str(dependency), "commit", "-m", "fixture"], env=self.git_environment, check=True, capture_output=True)
        dependency_revision = subprocess.check_output([shutil.which("git") or "git", "-C", str(dependency), "rev-parse", "HEAD"], env=self.git_environment, text=True).strip()
        subprocess.run([shutil.which("git") or "git", "-C", str(dependency), "remote", "add", "origin", "https://github.com/qubit-ltd/coverage-fixture.git"], env=self.git_environment, check=True)
        subprocess.run([shutil.which("git") or "git", "-C", str(dependency), "update-ref", "refs/remotes/origin/main", dependency_revision], env=self.git_environment, check=True)
        subprocess.run([shutil.which("git") or "git", "-C", str(dependency), "symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/main"], env=self.git_environment, check=True)
        (self.root / ".infra/ci/local-path-dependencies.tsv").write_text(
            f"../{dependency.name}\thttps://github.com/qubit-ltd/coverage-fixture.git\t{dependency_revision}\n", encoding="utf-8"
        )
        shutil.copy(ROOT / ".gitignore", self.root / ".gitignore")
        real_git = shutil.which("git")
        assert real_git is not None
        self.real_git = real_git
        subprocess.run([real_git, "init", "-b", "main", str(self.root)], env=self.git_environment, check=True, capture_output=True)
        subprocess.run([real_git, "config", "user.name", "Coverage Fixture"], cwd=self.root, env=self.git_environment, check=True)
        subprocess.run([real_git, "config", "user.email", "coverage@example.invalid"], cwd=self.root, env=self.git_environment, check=True)
        remote = self.temporary_root / "origin.git"
        subprocess.run([real_git, "init", "--bare", str(remote)], env=self.git_environment, check=True, capture_output=True)
        subprocess.run([real_git, "add", "-A"], cwd=self.root, env=self.git_environment, check=True)
        subprocess.run([real_git, "commit", "-m", "fixture"], cwd=self.root, env=self.git_environment, check=True, capture_output=True)
        subprocess.run([real_git, "remote", "add", "origin", str(remote)], cwd=self.root, env=self.git_environment, check=True)
        subprocess.run([real_git, "push", "-u", "origin", "main"], cwd=self.root, env=self.git_environment, check=True, capture_output=True)
        subprocess.run([real_git, "remote", "set-head", "origin", "main"], cwd=self.root, env=self.git_environment, check=True, capture_output=True)
        self.write_script("manager", """
            #!/usr/bin/env bash
            set -euo pipefail
            [[ "$1" == latest ]]
            shift
            while [[ $# -gt 0 && "$1" != collect && "$1" != check ]]; do shift; done
            if [[ "$1" == check ]]; then
                if [[ "${TEST_NESTED_COVERAGE:-0}" == 1 ]]; then
                    TEST_NESTED_COVERAGE=0 bash "$TEST_NESTED_WRAPPER" --check-project-files
                fi
                exit 0
            fi
            [[ "$1" == collect ]]
            shift
            if [[ -n "${TEST_ARGS:-}" ]]; then printf '%s\\n' "$@" > "$TEST_ARGS"; fi
            printf '%s\\n' "$TEST_COVERAGE_MODE" >> "$TEST_LOG"
            if [[ "${TEST_REQUIRE_INCREMENTAL:-0}" == 1 ]]; then
                [[ "${CARGO_INCREMENTAL:-}" == 1 ]]
            fi
            case "$TEST_COVERAGE_MODE" in
                failure) exit 23 ;;
                missing) exit 0 ;;
                malformed) printf '{malformed' > "$TEST_REPORT" ;;
                low) python3 "$TEST_REPORT_WRITER" low "$TEST_REPORT" "$TEST_SOURCE" ;;
                low-block)
                    python3 "$TEST_REPORT_WRITER" low "$TEST_REPORT" "$TEST_SOURCE"
                    : > "$TEST_READY"
                    while [[ ! -e "$TEST_RELEASE" ]]; do sleep 0.01; done
                    ;;
                below-minimum) python3 "$TEST_REPORT_WRITER" below-minimum "$TEST_REPORT" "$TEST_SOURCE" ;;
                invalid-summary) python3 "$TEST_REPORT_WRITER" invalid-summary "$TEST_REPORT" "$TEST_SOURCE" ;;
                success) python3 "$TEST_REPORT_WRITER" success "$TEST_REPORT" "$TEST_SOURCE" ;;
                stale) python3 "$TEST_REPORT_WRITER" success "$TEST_REPORT" "$TEST_SOURCE"; printf '%s\n' '// changed' >> "$TEST_SOURCE" ;;
                *) exit 24 ;;
            esac
        """)
        self.write_script("write_report.py", """
            import json
            import sys
            mode, report_path, source_path = sys.argv[1:]
            value = 100 if mode == "success" else 20
            def metric(percent):
                return {"count": 100, "covered": percent, "percent": percent}
            summary = {name: metric(value) for name in ("functions", "lines", "regions")}
            if mode == "below-minimum":
                summary = {
                    "functions": metric(77),
                    "lines": metric(91),
                    "regions": metric(86),
                }
            if mode == "invalid-summary":
                summary["lines"] = None
            with open(report_path, "w", encoding="utf-8") as report:
                json.dump({"data": [{"files": [
                    {"filename": source_path, "summary": summary},
                ]}]}, report)
        """)
        subprocess.run([real_git, "add", "-A"], cwd=self.root, env=self.git_environment, check=True)
        subprocess.run([real_git, "commit", "-m", "coverage fixtures"], cwd=self.root, env=self.git_environment, check=True, capture_output=True)
        subprocess.run([real_git, "push", "origin", "main"], cwd=self.root, env=self.git_environment, check=True, capture_output=True)
        subprocess.run([real_git, "remote", "set-head", "origin", "main"], cwd=self.root, env=self.git_environment, check=True, capture_output=True)

    def write_config(self) -> None:
        (self.root / ".infra/coverage/coverage.json").write_text(json.dumps({
            "scope": "package",
            "source_dirs": {"qubit-config": ["src"]},
            "thresholds": {"functions": 95, "lines": 90, "regions": 85},
            "threshold_exempt_files": {"qubit-config": ["src/app.rs"]},
        }), encoding="utf-8")
        (self.root / ".infra/coverage/non-executable-files.json").write_text(json.dumps({"qubit-config": [{
                "path": "src/lib.rs", "reason": "module declarations only",
            }]}), encoding="utf-8")

    def write_script(self, relative_path: str, body: str) -> None:
        path = self.root / relative_path
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(textwrap.dedent(body).lstrip(), encoding="utf-8")
        path.chmod(0o755)

    def fixture_environment(self) -> dict[str, str]:
        environment = self.git_environment.copy()
        # CI invokes this suite from bootstrap, which exports the real project
        # root. Keep subprocesses bound to this test's isolated fixture instead.
        environment["RS_INFRA_PROJECT_ROOT"] = str(self.root)
        return environment

    def test_real_helper_source_uses_bootstrap_root_and_reports_invalid_declaration(self) -> None:
        with tempfile.TemporaryDirectory(prefix="coverage-helper-source-") as directory:
            selected_root = Path(directory) / "declared-tools"
            helper = selected_root / ".infra/lib/prepare-local-path-dependencies.sh"
            helper.parent.mkdir(parents=True)
            helper.write_text("#!/usr/bin/env bash\n", encoding="utf-8")
            with patch.dict(os.environ, {"RS_INFRA_SHARED_ROOT": str(selected_root)}, clear=False):
                self.assertEqual(real_tools_helper(".infra/lib/prepare-local-path-dependencies.sh"), helper.resolve())

            invalid_root = Path(directory) / "invalid-tools"
            with patch.dict(os.environ, {"RS_INFRA_SHARED_ROOT": str(invalid_root)}, clear=False):
                with self.assertRaisesRegex(RuntimeError, "invalid RS_INFRA_SHARED_ROOT") as error:
                    real_tools_helper(".infra/lib/prepare-local-path-dependencies.sh")
            diagnostic = str(error.exception)
            self.assertIn(str(invalid_root), diagnostic)
            self.assertIn(str(invalid_root / ".infra/lib/prepare-local-path-dependencies.sh"), diagnostic)
            self.assertIn("RS_INFRA_SHARED_ROOT=<that root> python3 -B scripts/coverage_pipeline_tests.py", diagnostic)

    @staticmethod
    def isolated_git_environment(root: Path) -> dict[str, str]:
        # Git exports repository-local variables to hooks and child processes.
        # These point at the caller's checkout and can silently redirect every
        # fixture command away from its own repository.
        environment = os.environ.copy()
        probe_environment = environment.copy()
        for name in tuple(probe_environment):
            if name.startswith("GIT_"):
                probe_environment.pop(name)
        local_variables = subprocess.check_output(
            [shutil.which("git") or "git", "rev-parse", "--local-env-vars"],
            env=probe_environment,
            text=True,
        ).splitlines()
        for name in local_variables:
            environment.pop(name, None)
        for name in tuple(environment):
            if name.startswith("GIT_CONFIG_"):
                environment.pop(name)

        home = root / "home"
        hooks = root / "empty-test-hooks"
        template = root / "empty-git-template"
        home.mkdir(parents=True, exist_ok=True)
        hooks.mkdir(parents=True, exist_ok=True)
        template.mkdir(parents=True, exist_ok=True)
        global_config = home / ".gitconfig"
        global_config.write_text("", encoding="utf-8")

        environment.update({
            "HOME": str(home),
            "GIT_CONFIG_GLOBAL": str(global_config),
            "GIT_CONFIG_NOSYSTEM": "1",
            "GIT_DEFAULT_HASH": "sha1",
            "GIT_TEMPLATE_DIR": str(template),
            "GIT_CONFIG_COUNT": "4",
            "GIT_CONFIG_KEY_0": "core.hooksPath",
            "GIT_CONFIG_VALUE_0": str(hooks),
            "GIT_CONFIG_KEY_1": "commit.gpgsign",
            "GIT_CONFIG_VALUE_1": "false",
            "GIT_CONFIG_KEY_2": "tag.gpgsign",
            "GIT_CONFIG_VALUE_2": "false",
            "GIT_CONFIG_KEY_3": "push.gpgsign",
            "GIT_CONFIG_VALUE_3": "false",
            # These fixtures use temporary local origins; keep the outer
            # process policy untouched and permit file only in this copy.
            "GIT_ALLOW_PROTOCOL": "file:https:ssh",
        })
        return environment

    def make_prepare_fixture(self, root: Path) -> tuple[dict[str, str], dict[str, str]]:
        """Build local Git remotes and exercise the pinned production prepare path."""
        real_git = shutil.which("git")
        assert real_git is not None
        remotes = root / "remotes"
        remotes.mkdir()
        project = root / "project"
        (project / ".infra/bin").mkdir(parents=True)
        (project / ".infra/ci").mkdir(parents=True)
        shutil.copy(ROOT / ".infra/bootstrap.sh", project / ".infra/bootstrap.sh")
        shutil.copy(ROOT / ".infra/bin/prepare-local-path-dependencies.sh", project / ".infra/bin/prepare-local-path-dependencies.sh")
        (project / ".infra/bootstrap.sh").chmod(0o755)
        (project / ".infra/bin/prepare-local-path-dependencies.sh").chmod(0o755)

        bin_dir = root / "bin"
        bin_dir.mkdir()
        git_wrapper = bin_dir / "git"
        git_wrapper.write_text(
            "#!/usr/bin/env bash\n"
            'for arg in "$@"; do if [[ "$arg" == get-url ]]; then exec env -u GIT_CONFIG_COUNT -u GIT_CONFIG_KEY_0 -u GIT_CONFIG_VALUE_0 "$REAL_GIT" "$@"; fi; done\n'
            'exec "$REAL_GIT" "$@"\n', encoding="utf-8"
        )
        git_wrapper.chmod(0o755)
        rustc = bin_dir / "rustc"
        rustc.write_text(
            '#!/usr/bin/env bash\n'
            'if [[ "${1:-}" == -vV ]]; then echo "host: coverage-fixture-host"; else echo "rustc 1.94.0 (coverage-fixture)"; fi\n',
            encoding="utf-8",
        )
        rustc.chmod(0o755)
        env = self.isolated_git_environment(root)
        env.update({
            "PATH": f"{bin_dir}{os.pathsep}{os.environ['PATH']}",
            "REAL_GIT": real_git,
            "GIT_CONFIG_COUNT": "5",
            "GIT_CONFIG_KEY_4": f"url.file://{remotes}/.insteadOf",
            "GIT_CONFIG_VALUE_4": "https://github.com/qubit-ltd/",
            "GIT_AUTHOR_NAME": "Coverage Fixture",
            "GIT_AUTHOR_EMAIL": "coverage@example.invalid",
            "GIT_COMMITTER_NAME": "Coverage Fixture",
            "GIT_COMMITTER_EMAIL": "coverage@example.invalid",
            "RS_INFRA_CACHE_DIR": str(root / "cache"),
            "RS_INFRA_PROJECT_ROOT": str(project),
            "RS_INFRA_NETWORK_MAX_ATTEMPTS": "1",
            "RS_INFRA_BOOTSTRAP_LOCK_TIMEOUT_SECONDS": "3",
        })
        # The parent reads the real helper, while this child must cold-resolve
        # its own synthetic helper source and prepare its pinned dependency.
        env.pop("RS_INFRA_SHARED_ROOT", None)
        env.pop("RS_INFRA_TOOLS_BIN", None)

        def git(*args: str, cwd: Path | None = None) -> str:
            result = subprocess.run([real_git, *args], cwd=cwd, env=env, capture_output=True, text=True, check=True)
            return result.stdout.strip()

        revisions: dict[str, str] = {}
        names = ("rs-infra-tools", "rs-infra-ci", "rs-infra-coverage", "rs-infra-style", "rs-operation")
        for name in names:
            remote = remotes / f"{name}.git"
            work = root / f"{name}-work"
            git("init", "--bare", str(remote))
            git("init", str(work))
            if name == "rs-infra-tools":
                (work / ".infra/lib").mkdir(parents=True)
                for helper in ("cleanup-build-artifacts.sh", "network-retry.sh", "prepare-local-path-dependencies.sh"):
                    shutil.copy(real_tools_helper(f".infra/lib/{helper}"), work / ".infra/lib" / helper)
                (work / "Cargo.toml").write_text("[workspace]\nmembers = []\n", encoding="utf-8")
            else:
                (work / "fixture.txt").write_text(name, encoding="utf-8")
            git("-C", str(work), "add", ".")
            git("-C", str(work), "commit", "-m", name)
            revision = git("-C", str(work), "rev-parse", "HEAD")
            git("-C", str(work), "remote", "add", "origin", f"https://github.com/qubit-ltd/{name}.git")
            git("-C", str(work), "push", "origin", "HEAD:refs/heads/main")
            git("--git-dir", str(remote), "symbolic-ref", "HEAD", "refs/heads/main")
            revisions[name] = revision
        manager_bin = (
            root / "cache/rs-infra/tools/rs-infra-tools" / revisions["rs-infra-tools"]
            / "coverage-fixture-host/rustc_1.94.0_(coverage-fixture)/bin/rs-infra-tools"
        )
        manager_bin.parent.mkdir(parents=True)
        manager_bin.write_text("#!/usr/bin/env bash\nexit 0\n", encoding="utf-8")
        manager_bin.chmod(0o755)
        (project / ".infra/ci/local-path-dependencies.tsv").write_text("".join(
            f"../deps/{name}\thttps://github.com/qubit-ltd/{name}.git\t{revisions[name]}\n"
            for name in names
        ), encoding="utf-8")
        return env, revisions

    def test_isolated_git_environment_drops_outer_repository_variables(self) -> None:
        outer = self.temporary_root / "outer"
        outer.mkdir()
        git = shutil.which("git") or "git"
        clean = self.git_environment
        subprocess.run([git, "init", "-b", "main", str(outer)], env=clean, check=True, capture_output=True)
        subprocess.run([git, "-C", str(outer), "config", "user.name", "Outer Fixture"], env=clean, check=True)
        subprocess.run([git, "-C", str(outer), "config", "user.email", "outer@example.invalid"], env=clean, check=True)
        (outer / "tracked.txt").write_text("tracked\n", encoding="utf-8")
        subprocess.run([git, "-C", str(outer), "add", "tracked.txt"], env=clean, check=True)
        subprocess.run([git, "-C", str(outer), "commit", "-m", "outer fixture"], env=clean, check=True, capture_output=True)
        (outer / "untracked-sentinel").write_text("untouched\n", encoding="utf-8")
        external_index = self.temporary_root / "outer.index"
        external_objects = self.temporary_root / "outer-objects"
        shutil.copytree(outer / ".git/objects", external_objects)
        outer_vars = {
            "GIT_DIR": str(outer / ".git"),
            "GIT_WORK_TREE": str(outer),
            "GIT_INDEX_FILE": str(external_index),
            "GIT_OBJECT_DIRECTORY": str(external_objects),
            "GIT_COMMON_DIR": str(outer / ".git"),
            "GIT_ALTERNATE_OBJECT_DIRECTORIES": str(outer / ".git/objects"),
            "GIT_CONFIG_COUNT": "1",
            "GIT_CONFIG_KEY_0": "commit.gpgsign",
            "GIT_CONFIG_VALUE_0": "true",
            "GIT_ALLOW_PROTOCOL": "https:ssh",
        }
        subprocess.run([git, "-C", str(outer), "read-tree", "HEAD"], env={**clean, "GIT_INDEX_FILE": str(external_index)}, check=True)

        def tree_snapshot(path: Path) -> tuple[tuple[str, str], ...]:
            return tuple(sorted(
                (str(item.relative_to(path)), hashlib.sha256(item.read_bytes()).hexdigest())
                for item in path.rglob("*") if item.is_file()
            ))

        def outer_snapshot() -> tuple[object, ...]:
            return (
                subprocess.check_output([git, "-C", str(outer), "show-ref"], env=clean, text=True),
                external_index.read_bytes(),
                tree_snapshot(external_objects),
                tree_snapshot(outer),
            )

        before = outer_snapshot()
        with patch.dict(os.environ, outer_vars, clear=False):
            fixture_root = self.temporary_root / "env-fixture"
            environment = self.isolated_git_environment(fixture_root)
            self.assertTrue(all(name not in environment for name in (
                "GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_OBJECT_DIRECTORY",
                "GIT_COMMON_DIR", "GIT_ALTERNATE_OBJECT_DIRECTORIES",
            )))
            self.assertEqual(environment["GIT_CONFIG_COUNT"], "4")
            self.assertEqual(os.environ["GIT_ALLOW_PROTOCOL"], "https:ssh")
            self.assertEqual(environment["GIT_ALLOW_PROTOCOL"], "file:https:ssh")
            # Exercise the ordinary wrapper and prepare production entry point
            # while the parent process has the outer repository configured.
            nested_case = CoveragePipelineTests("test_isolated_git_environment_drops_outer_repository_variables")
            nested_case.setUp()
            try:
                ordinary = nested_case.run_wrapper("success")
                self.assertEqual(ordinary.returncode, 0, ordinary.stdout + ordinary.stderr)
                prepare_root = self.temporary_root / "prepare"
                prepare_root.mkdir()
                prepare_env, revisions = self.make_prepare_fixture(prepare_root)
                self.assertNotIn("RS_INFRA_SHARED_ROOT", prepare_env)
                self.assertNotIn("RS_INFRA_TOOLS_BIN", prepare_env)
                prepare = Path(prepare_env["RS_INFRA_PROJECT_ROOT"]) / ".infra/bin/prepare-local-path-dependencies.sh"
                result = subprocess.run(["bash", str(prepare)], cwd=Path(prepare_env["RS_INFRA_PROJECT_ROOT"]), env=prepare_env, capture_output=True, text=True, timeout=60)
                self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
                cached_source = prepare_root / "cache/rs-infra/sources/rs-infra-tools" / revisions["rs-infra-tools"]
                self.assertTrue(cached_source.is_dir(), "bootstrap must cold-fetch its manager source")
                self.assertEqual(
                    subprocess.check_output([git, "-C", str(cached_source), "rev-parse", "HEAD"], env=prepare_env, text=True).strip(),
                    revisions["rs-infra-tools"],
                )
                prepared_dependency = prepare_root / "deps/rs-operation"
                self.assertEqual(
                    subprocess.check_output([git, "-C", str(prepared_dependency), "rev-parse", "HEAD"], env=prepare_env, text=True).strip(),
                    revisions["rs-operation"],
                    "cold helper must prepare the pinned local dependency",
                )
            finally:
                nested_case.doCleanups()
        self.assertEqual(outer_snapshot(), before)

    def test_git_fixtures_ignore_external_hash_default_and_template(self) -> None:
        git = shutil.which("git") or "git"
        external_template = self.temporary_root / "external-template"
        (external_template / "info").mkdir(parents=True)
        (external_template / "info/exclude").write_text("src/app.rs\n", encoding="utf-8")
        (external_template / "config").write_text("[core]\nworktree = /outside/template\n", encoding="utf-8")
        external = {
            "GIT_DEFAULT_HASH": "sha256",
            "GIT_TEMPLATE_DIR": str(external_template),
            "GIT_ALLOW_PROTOCOL": "https:ssh",
        }

        with patch.dict(os.environ, external, clear=False):
            ordinary_case = CoveragePipelineTests("test_git_fixtures_ignore_external_hash_default_and_template")
            ordinary_case.setUp()
            try:
                environment = ordinary_case.git_environment
                self.assertEqual(environment["GIT_ALLOW_PROTOCOL"], "file:https:ssh")
                result = ordinary_case.run_wrapper("success")
                self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
                head = subprocess.check_output([git, "-C", str(ordinary_case.root), "rev-parse", "HEAD"], env=environment, text=True).strip()
                self.assertEqual(len(head), 40)
                committed = subprocess.check_output([git, "-C", str(ordinary_case.root), "ls-tree", "-r", "--name-only", "HEAD"], env=environment, text=True).splitlines()
                self.assertIn("src/app.rs", committed)
                self.assertFalse((ordinary_case.root / ".git/info/exclude").exists())
                self.assertEqual(subprocess.run([git, "-C", str(ordinary_case.root), "config", "--local", "--get", "core.worktree"], env=environment, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL).returncode, 1)
            finally:
                ordinary_case.doCleanups()

            prepare_root = self.temporary_root / "prepare-external-git-settings"
            prepare_root.mkdir()
            prepare_env, revisions = self.make_prepare_fixture(prepare_root)
            self.assertNotIn("RS_INFRA_SHARED_ROOT", prepare_env)
            self.assertNotIn("RS_INFRA_TOOLS_BIN", prepare_env)
            self.assertEqual(prepare_env["GIT_ALLOW_PROTOCOL"], "file:https:ssh")
            self.assertEqual(os.environ["GIT_ALLOW_PROTOCOL"], "https:ssh")
            project = Path(prepare_env["RS_INFRA_PROJECT_ROOT"])
            prepare = project / ".infra/bin/prepare-local-path-dependencies.sh"
            result = subprocess.run(["bash", str(prepare)], cwd=project, env=prepare_env, capture_output=True, text=True, timeout=60)
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            cached_source = prepare_root / "cache/rs-infra/sources/rs-infra-tools" / revisions["rs-infra-tools"]
            self.assertTrue(cached_source.is_dir(), "bootstrap must cold-fetch its manager source")
            self.assertEqual(
                subprocess.check_output([git, "-C", str(cached_source), "rev-parse", "HEAD"], env=prepare_env, text=True).strip(),
                revisions["rs-infra-tools"],
            )
            prepared_dependency = prepare_root / "deps/rs-operation"
            self.assertEqual(
                subprocess.check_output([git, "-C", str(prepared_dependency), "rev-parse", "HEAD"], env=prepare_env, text=True).strip(),
                revisions["rs-operation"],
                "cold helper must prepare the pinned local dependency",
            )
            for name in revisions:
                checkout = prepare_root / "deps" / name
                if name.startswith("rs-infra-"):
                    self.assertFalse(checkout.exists(), f"legacy infrastructure pin unexpectedly prepared {name}")
                    continue
                head = subprocess.check_output([git, "-C", str(checkout), "rev-parse", "HEAD"], env=prepare_env, text=True).strip()
                self.assertEqual(len(head), 40)
                committed = subprocess.check_output([git, "-C", str(checkout), "ls-tree", "-r", "--name-only", "HEAD"], env=prepare_env, text=True).splitlines()
                self.assertIn("fixture.txt", committed)
                self.assertFalse((checkout / ".git/info/exclude").exists())
                self.assertEqual(subprocess.run([git, "-C", str(checkout), "config", "--local", "--get", "core.worktree"], env=prepare_env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL).returncode, 1)
            prepared = prepare_root / "deps/rs-operation"
            self.assertTrue(prepared.is_dir(), "ordinary path dependency must be prepared from its local Git origin")

    def test_setup_failure_cleans_project_dependency_and_origin_repositories(self) -> None:
        fixture_paths: list[Path] = []

        def fail_after_repositories(test_case: CoveragePipelineTests, relative_path: str, body: str) -> None:
            fixture_paths.extend((
                test_case.temporary_root,
                test_case.root,
                test_case.temporary_root / "locked-dependency",
                test_case.temporary_root / "origin.git",
            ))
            raise RuntimeError("injected fixture setup failure")

        failed_case = CoveragePipelineTests("test_setup_failure_cleans_project_dependency_and_origin_repositories")
        result = unittest.TestResult()
        with patch.object(CoveragePipelineTests, "write_script", new=fail_after_repositories):
            failed_case.run(result)

        self.assertEqual(len(result.errors), 1)
        self.assertIn("injected fixture setup failure", result.errors[0][1])
        self.assertEqual(len(fixture_paths), 4)
        self.assertTrue(all(not path.exists() for path in fixture_paths))

    def test_real_prepare_wrapper_cold_warm_origins_and_hidden_untracked_rejection(self) -> None:
        temporary_directory = tempfile.TemporaryDirectory(prefix="coverage-prepare-fixture-")
        self.addCleanup(temporary_directory.cleanup)
        root = Path(temporary_directory.name)
        env, revisions = self.make_prepare_fixture(root)
        project = Path(env["RS_INFRA_PROJECT_ROOT"])
        prepare = project / ".infra/bin/prepare-local-path-dependencies.sh"
        legacy = root / "legacy-manager"
        (legacy / ".infra/lib").mkdir(parents=True)
        for helper_name in ("cleanup-build-artifacts.sh", "network-retry.sh"):
            shutil.copy(real_tools_helper(f".infra/lib/{helper_name}"), legacy / ".infra/lib" / helper_name)
        real_prepare_helper = real_tools_helper(".infra/lib/prepare-local-path-dependencies.sh")
        helper_copy = legacy / ".infra/lib/prepare-local-path-dependencies.sh"
        helper_copy.write_text(
            '#!/usr/bin/env bash\nprintf "used\\n" >> "$OLD_HELPER_LOG"\n'
            + real_prepare_helper.read_text(encoding="utf-8"), encoding="utf-8"
        )
        helper_copy.chmod(0o755)
        old_tools = root / "legacy-tools"
        old_tools.write_text("#!/usr/bin/env bash\nexit 0\n", encoding="utf-8")
        old_tools.chmod(0o755)
        env.update(RS_INFRA_SHARED_ROOT=str(legacy), RS_INFRA_TOOLS_BIN=str(old_tools), OLD_HELPER_LOG=str(root / "old-helper.log"))
        cold = subprocess.run(["bash", str(prepare)], cwd=project, env=env, capture_output=True, text=True, timeout=60)
        self.assertEqual(cold.returncode, 0, cold.stdout + cold.stderr)
        self.assertEqual((root / "old-helper.log").read_text(encoding="utf-8").splitlines(), ["used"])
        warm = subprocess.run(["bash", str(prepare)], cwd=project, env=env, capture_output=True, text=True, timeout=60)
        self.assertEqual(warm.returncode, 0, warm.stdout + warm.stderr)
        self.assertEqual((root / "old-helper.log").read_text(encoding="utf-8").splitlines(), ["used", "used"])
        for name, revision in revisions.items():
            checkout = root / "deps" / name
            if name.startswith("rs-infra-"):
                self.assertFalse(checkout.exists(), f"legacy infrastructure pin unexpectedly prepared {name}")
                continue
            self.assertEqual(subprocess.check_output(["git", "-C", str(checkout), "rev-parse", "HEAD"], env=env, text=True).strip(), revision)
            self.assertEqual(subprocess.check_output(["git", "-C", str(checkout), "status", "--porcelain", "--untracked-files=all"], env=env, text=True), "")

        origins = (
            "https://github.com/qubit-ltd/{name}.git",
            "git@github.com:qubit-ltd/{name}.git",
            "ssh://git@github.com/qubit-ltd/{name}.git",
        )
        prepared_names = [name for name in revisions if not name.startswith("rs-infra-")]
        for index, name in enumerate(prepared_names):
            subprocess.run(["git", "-C", str(root / "deps" / name), "remote", "set-url", "origin", origins[index % len(origins)].format(name=name)], env=env, check=True)
        origins_check = subprocess.run(["bash", str(prepare), "--check-locked"], cwd=project, env=env, capture_output=True, text=True, timeout=60)
        self.assertEqual(origins_check.returncode, 0, origins_check.stdout + origins_check.stderr)

        shutil.rmtree(root / "deps/rs-operation")
        missing_locked = subprocess.run(["bash", str(prepare), "--check-locked"], cwd=project, env=env, capture_output=True, text=True, timeout=60)
        self.assertNotEqual(missing_locked.returncode, 0)
        self.assertIn("locked dependency '../deps/rs-operation' is missing", missing_locked.stderr)
        ordinary_repair = subprocess.run(["bash", str(prepare)], cwd=project, env=env, capture_output=True, text=True, timeout=60)
        self.assertEqual(ordinary_repair.returncode, 0, ordinary_repair.stdout + ordinary_repair.stderr)
        legacy_pin_check = subprocess.run(["bash", str(prepare), "--check-locked"], cwd=project, env=env, capture_output=True, text=True, timeout=60)
        self.assertEqual(legacy_pin_check.returncode, 0, legacy_pin_check.stdout + legacy_pin_check.stderr)
        self.assertFalse((root / "deps/rs-infra-tools").exists())

        dirty = root / "deps/rs-operation/.hidden-untracked-fixture"
        dirty.write_text("untracked\n", encoding="utf-8")
        first = subprocess.run(["bash", str(prepare)], cwd=project, env=env, capture_output=True, text=True, timeout=60)
        self.assertNotEqual(first.returncode, 0)
        self.assertIn("dirty", first.stderr)
        second = subprocess.run(["bash", str(prepare)], cwd=project, env=env, capture_output=True, text=True, timeout=60)
        self.assertNotEqual(second.returncode, 0)
        self.assertIn("dirty", second.stderr)
        self.assertEqual(dirty.read_text(encoding="utf-8"), "untracked\n")

    def run_wrapper(self, mode: str, *coverage_args: str) -> subprocess.CompletedProcess[str]:
        environment = self.fixture_environment()
        environment.update({
            "TEST_COVERAGE_MODE": mode,
            "TEST_LOG": str(self.log),
            "TEST_REPORT": str(self.root / "coverage.json"),
            "TEST_REPORT_WRITER": str(self.root / "write_report.py"),
            "TEST_SOURCE": str(self.root / "src/app.rs"),
            "RS_INFRA_SHARED_ROOT": str(self.shared_root),
            "RS_INFRA_TOOLS_BIN": str(self.root / "manager"),
            "TEST_READY": str(self.root / "target/infra/collector.ready"),
            "TEST_RELEASE": str(self.root / "target/infra/collector.release"),
            "TEST_ARGS": str(self.root / "collector.args"),
        })
        return subprocess.run(
            ["bash", str(self.root / "scripts/check-project-coverage.sh"), *coverage_args],
            cwd=self.root,
            env=environment,
            capture_output=True,
            text=True,
            check=False,
        )

    def run_ci_check(self, *, mode: str = "success", nested_coverage: bool = False) -> subprocess.CompletedProcess[str]:
        environment = self.fixture_environment()
        environment.update({
            "TEST_COVERAGE_MODE": mode,
            "TEST_LOG": str(self.log),
            "TEST_REPORT": str(self.root / "coverage.json"),
            "TEST_REPORT_WRITER": str(self.root / "write_report.py"),
            "TEST_SOURCE": str(self.root / "src/app.rs"),
            "RS_INFRA_SHARED_ROOT": str(self.shared_root),
            "RS_INFRA_TOOLS_BIN": str(self.root / "manager"),
            "TEST_NESTED_COVERAGE": "1" if nested_coverage else "0",
            "TEST_NESTED_WRAPPER": str(self.root / ".infra/bin/coverage.sh"),
        })
        return subprocess.run(["bash", str(self.root / ".infra/bin/ci-check.sh")], cwd=self.root, env=environment, capture_output=True, text=True, check=False)

    def test_direct_coverage_entrypoint_uses_shared_bootstrap(self) -> None:
        environment = self.fixture_environment()
        environment.update({
            "TEST_COVERAGE_MODE": "success",
            "TEST_LOG": str(self.log),
            "TEST_REPORT": str(self.root / "coverage.json"),
            "TEST_REPORT_WRITER": str(self.root / "write_report.py"),
            "TEST_SOURCE": str(self.root / "src/app.rs"),
            "RS_INFRA_SHARED_ROOT": str(self.shared_root),
            "RS_INFRA_TOOLS_BIN": str(self.root / "manager"),
        })
        result = subprocess.run(["bash", str(self.root / ".infra/bin/coverage.sh")], cwd=self.root, env=environment, capture_output=True, text=True, check=False)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertTrue((self.root / "coverage.json").is_file())

    def test_interruption_preserves_transaction_lock(self) -> None:
        (self.root / "coverage.json").write_bytes(b"report before interruption\x00\n")
        environment = self.fixture_environment()
        environment.update({
            "TEST_COVERAGE_MODE": "low-block",
            "TEST_LOG": str(self.log),
            "TEST_REPORT": str(self.root / "coverage.json"),
            "TEST_REPORT_WRITER": str(self.root / "write_report.py"),
            "TEST_SOURCE": str(self.root / "src/app.rs"),
            "TEST_READY": str(self.root / "target/infra/collector.ready"),
            "TEST_RELEASE": str(self.root / "target/infra/collector.release"),
            "RS_INFRA_SHARED_ROOT": str(self.shared_root),
            "RS_INFRA_TOOLS_BIN": str(self.root / "manager"),
        })
        process = subprocess.Popen(
            ["bash", str(self.root / "scripts/check-project-coverage.sh")],
            cwd=self.root, env=environment, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
            text=True, start_new_session=True,
        )
        try:
            for _ in range(500):
                if (self.root / "target/infra/collector.ready").exists():
                    break
                if process.poll() is not None:
                    self.fail(f"coverage process exited before barrier: {process.communicate()}")
                import time
                time.sleep(0.01)
            self.assertTrue((self.root / "target/infra/collector.ready").exists(), "collector did not reach its barrier")
            os.killpg(process.pid, signal.SIGTERM)
            _, stderr = process.communicate(timeout=10)
            self.assertNotEqual(process.returncode, 0)
            self.assertIn("preserving coverage lock", stderr)
            self.assertTrue((self.root / "target/infra/coverage-run.lock").is_dir())
            backup_path = Path((self.root / "target/infra/coverage-run.lock/backup-path").read_text(encoding="utf-8").strip())
            self.assertEqual(backup_path.read_bytes(), b"report before interruption\x00\n")
        finally:
            (self.root / "target/infra/collector.release").touch()
            if process.poll() is None:
                os.killpg(process.pid, signal.SIGKILL)
                process.communicate(timeout=10)

    def test_competing_coverage_preserves_report_then_retry_uses_fresh_report(self) -> None:
        (self.root / "coverage.json").write_text("stale report", encoding="utf-8")
        environment = self.fixture_environment()
        environment.update({
            "TEST_COVERAGE_MODE": "low-block",
            "TEST_LOG": str(self.log),
            "TEST_REPORT": str(self.root / "coverage.json"),
            "TEST_REPORT_WRITER": str(self.root / "write_report.py"),
            "TEST_SOURCE": str(self.root / "src/app.rs"),
            "TEST_READY": str(self.root / "target/infra/collector.ready"),
            "TEST_RELEASE": str(self.root / "target/infra/collector.release"),
            "RS_INFRA_SHARED_ROOT": str(self.shared_root),
            "RS_INFRA_TOOLS_BIN": str(self.root / "manager"),
        })
        first = subprocess.Popen(
            ["bash", str(self.root / "scripts/check-project-coverage.sh")],
            cwd=self.root, env=environment, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True,
        )
        try:
            for _ in range(500):
                if (self.root / "target/infra/collector.ready").exists():
                    break
                if first.poll() is not None:
                    self.fail(f"first coverage process exited early: {first.communicate()}")
                import time
                time.sleep(0.01)
            self.assertTrue((self.root / "target/infra/collector.ready").exists(), "collector did not reach its barrier")
            backups = list(self.root.glob(".coverage-run.??????"))
            self.assertEqual(len(backups), 1, "active run must keep one same-filesystem report backup")
            backup = backups[0] / "coverage.json.before"
            self.assertEqual(backup.read_text(encoding="utf-8"), "stale report")
            ignored = subprocess.run([self.real_git, "check-ignore", "-q", str(backups[0])], cwd=self.root, env=self.fixture_environment())
            self.assertEqual(ignored.returncode, 0, "coverage backup directory must be ignored")
            status = subprocess.run([self.real_git, "status", "--porcelain", "--untracked-files=all"], cwd=self.root, env=self.fixture_environment(), capture_output=True, text=True, check=True)
            self.assertEqual(status.stdout, "", "backup must keep the real checkout clean")
            helper = real_tools_helper(".infra/lib/prepare-local-path-dependencies.sh")
            helper_environment = {**self.fixture_environment(), "RS_INFRA_SHARED_ROOT": str(helper.parents[2])}
            helper_result = subprocess.run(["bash", str(helper), "--check-locked"], cwd=self.root, env=helper_environment, capture_output=True, text=True)
            self.assertEqual(helper_result.returncode, 0, helper_result.stdout + helper_result.stderr)
            dependency = self.temporary_root / "locked-dependency"
            (dependency / "ordinary-untracked.txt").write_text("must be rejected", encoding="utf-8")
            dirty_helper = subprocess.run(["bash", str(helper), "--check-locked"], cwd=self.root, env=helper_environment, capture_output=True, text=True)
            self.assertNotEqual(dirty_helper.returncode, 0)
            self.assertIn("dirty", dirty_helper.stderr)
            self.assertIn("ordinary-untracked.txt", dirty_helper.stderr)
            (dependency / "ordinary-untracked.txt").unlink()
            ordinary = self.root / "ordinary-untracked.txt"
            ordinary.write_text("must remain visible", encoding="utf-8")
            dirty = subprocess.run([self.real_git, "status", "--porcelain", "--untracked-files=all"], cwd=self.root, env=self.fixture_environment(), capture_output=True, text=True, check=True)
            self.assertIn("ordinary-untracked.txt", dirty.stdout)
            ordinary.unlink()
            report_before = (self.root / "coverage.json").read_bytes()
            competing = self.run_wrapper("success")
            self.assertNotEqual(competing.returncode, 0)
            self.assertIn("coverage is already running", competing.stderr)
            self.assertEqual((self.root / "coverage.json").read_bytes(), report_before)
            self.assertNotEqual(self.run_ci_check().returncode, 0)
            (self.root / "target/infra/collector.release").touch()
            first_stdout, first_stderr = first.communicate(timeout=10)
            self.assertNotEqual(first.returncode, 0, first_stdout)
            self.assertIn("functions=20.00%", first_stderr)
            retry = self.run_wrapper("success")
            self.assertEqual(retry.returncode, 0, retry.stderr)
            summary = json.loads((self.root / "coverage.json").read_text(encoding="utf-8"))
            self.assertEqual(summary["data"][0]["files"][0]["summary"]["functions"]["percent"], 100)
        finally:
            (self.root / "target/infra/collector.release").touch()
            if first.poll() is None:
                first.communicate(timeout=10)

    def test_success_checks_the_fresh_report_after_collection(self) -> None:
        (self.root / "coverage.json").write_text("stale report", encoding="utf-8")
        result = self.run_wrapper("success", "--fixture-option", "kept")
        self.assertEqual(result.returncode, 0, result.stderr)
        report = json.loads((self.root / "coverage.json").read_text(encoding="utf-8"))
        self.assertEqual(report["data"][0]["files"][0]["summary"]["functions"]["percent"], 100)
        self.assertEqual(list(self.root.glob(".coverage-run.??????")), [])
        self.assertEqual(self.log.read_text(encoding="utf-8").splitlines(), ["success"])
        self.assertEqual((self.root / "collector.args").read_text(encoding="utf-8").splitlines(), ["--fixture-option", "kept"])
        self.assertIn("checked 1 production coverage files", result.stdout)

    def test_collection_uses_ci_incremental_setting(self) -> None:
        environment = self.fixture_environment()
        environment.update({
            "TEST_COVERAGE_MODE": "success",
            "TEST_LOG": str(self.log),
            "TEST_REPORT": str(self.root / "coverage.json"),
            "TEST_REPORT_WRITER": str(self.root / "write_report.py"),
            "TEST_SOURCE": str(self.root / "src/app.rs"),
            "TEST_REQUIRE_INCREMENTAL": "1",
            "RS_INFRA_SHARED_ROOT": str(self.shared_root),
            "RS_INFRA_TOOLS_BIN": str(self.root / "manager"),
        })
        result = subprocess.run(["bash", str(self.root / "scripts/check-project-coverage.sh")], cwd=self.root, env=environment, capture_output=True, text=True, check=False)
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_collection_failure_does_not_pass_from_stale_report(self) -> None:
        stale = json.dumps({"stale": True})
        (self.root / "coverage.json").write_text(stale, encoding="utf-8")
        result = self.run_wrapper("failure")
        self.assertEqual(result.returncode, 23, result.stderr)
        self.assertEqual((self.root / "coverage.json").read_text(encoding="utf-8"), stale)
        self.assertEqual(self.log.read_text(encoding="utf-8").splitlines(), ["failure"])

    def test_parent_ci_nested_missing_report_restores_old_report_and_fails(self) -> None:
        original = b"old report for nested transaction\x00\n"
        (self.root / "coverage.json").write_bytes(original)
        result = self.run_ci_check(mode="missing", nested_coverage=True)
        self.assertNotEqual(result.returncode, 0, self.log.read_text() + result.stdout + result.stderr)
        self.assertIn("coverage report was not generated", result.stderr)
        self.assertEqual((self.root / "coverage.json").read_bytes(), original)
        self.assertEqual(list(self.root.glob(".coverage-run.??????")), [])
        self.assertFalse((self.root / "target/infra/coverage-run.lock").exists())

    def test_parent_transaction_initialization_failure_preserves_report_and_retries(self) -> None:
        original = b"report before transaction initialization\x00\n"
        (self.root / "coverage.json").write_bytes(original)
        fake_bin = self.root / "fake-bin"
        fake_bin.mkdir()
        marker = self.root / "transaction-mktemp-failed.once"
        real_mktemp = shutil.which("mktemp")
        assert real_mktemp is not None
        self.write_script("fake-bin/mktemp", f"""
            #!/usr/bin/env bash
            set -euo pipefail
            if [[ "$*" == *'/coverage-run.lock/transaction.XXXXXX' && ! -e '{marker}' ]]; then
                : > '{marker}'
                exit 1
            fi
            exec '{real_mktemp}' "$@"
        """)
        environment = self.fixture_environment()
        environment.update({
            "PATH": f"{fake_bin}{os.pathsep}{environment['PATH']}",
            "TEST_COVERAGE_MODE": "success",
            "TEST_LOG": str(self.log),
            "TEST_REPORT": str(self.root / "coverage.json"),
            "TEST_REPORT_WRITER": str(self.root / "write_report.py"),
            "TEST_SOURCE": str(self.root / "src/app.rs"),
            "RS_INFRA_SHARED_ROOT": str(self.shared_root),
            "RS_INFRA_TOOLS_BIN": str(self.root / "manager"),
        })

        failed = subprocess.run(
            ["bash", str(self.root / "scripts/check-project-coverage.sh")],
            cwd=self.root, env=environment, capture_output=True, text=True, check=False,
        )
        self.assertNotEqual(failed.returncode, 0, failed.stdout)
        self.assertIn("unable to create coverage transaction directory", failed.stderr)
        self.assertEqual((self.root / "coverage.json").read_bytes(), original)
        self.assertFalse((self.root / "target/infra/coverage-run.lock").exists())

        retried = subprocess.run(
            ["bash", str(self.root / "scripts/check-project-coverage.sh")],
            cwd=self.root, env=environment, capture_output=True, text=True, check=False,
        )
        self.assertEqual(retried.returncode, 0, retried.stdout + retried.stderr)
        report = json.loads((self.root / "coverage.json").read_text(encoding="utf-8"))
        self.assertEqual(report["data"][0]["files"][0]["summary"]["functions"]["percent"], 100)
        self.assertFalse((self.root / "target/infra/coverage-run.lock").exists())

    def test_empty_parent_pid_write_failure_rolls_back_lock_and_preserves_report(self) -> None:
        original = b"report before empty pid write\x00\n"
        (self.root / "coverage.json").write_bytes(original)
        pid_path = self.root / "target/infra/coverage-run.lock/pid"
        failure_marker = self.root / "pid-write-failed.once"
        observed_empty_pid = self.root / "empty-pid-observed"
        self.write_script("pid-write-hook.bash", r"""
            printf() {
                local expected=${TEST_PID_FILE:-}
                if [[ -n "$expected" && $# -eq 2 && "$1" == '%s\n' && "$2" == "$$" &&
                    ! -e "${TEST_PID_FAILURE_MARKER:-}" &&
                    -f "$expected" && ! -L "$expected" && ! -s "$expected" ]]; then
                    builtin printf '%s\n' "$expected" > "$TEST_PID_HOOK_OBSERVED"
                    : > "$TEST_PID_FAILURE_MARKER"
                    return 1
                fi
                builtin printf "$@"
            }
        """)
        environment = self.fixture_environment()
        environment.update({
            "BASH_ENV": str(self.root / "pid-write-hook.bash"),
            "TEST_PID_FILE": str(pid_path),
            "TEST_PID_FAILURE_MARKER": str(failure_marker),
            "TEST_PID_HOOK_OBSERVED": str(observed_empty_pid),
            "TEST_COVERAGE_MODE": "success",
            "TEST_LOG": str(self.log),
            "TEST_REPORT": str(self.root / "coverage.json"),
            "TEST_REPORT_WRITER": str(self.root / "write_report.py"),
            "TEST_SOURCE": str(self.root / "src/app.rs"),
            "RS_INFRA_SHARED_ROOT": str(self.shared_root),
            "RS_INFRA_TOOLS_BIN": str(self.root / "manager"),
        })

        failed = subprocess.run(
            ["bash", str(self.root / "scripts/check-project-coverage.sh")],
            cwd=self.root, env=environment, capture_output=True, text=True, check=False,
        )
        self.assertNotEqual(failed.returncode, 0)
        self.assertIn("unable to write coverage lock owner", failed.stderr)
        self.assertTrue(failure_marker.is_file())
        self.assertEqual(observed_empty_pid.read_text(encoding="utf-8").strip(), str(pid_path))
        self.assertEqual((self.root / "coverage.json").read_bytes(), original)
        self.assertFalse((self.root / "target/infra/coverage-run.lock").exists())

        retried = subprocess.run(
            ["bash", str(self.root / "scripts/check-project-coverage.sh")],
            cwd=self.root, env=environment, capture_output=True, text=True, check=False,
        )
        self.assertEqual(retried.returncode, 0, retried.stdout + retried.stderr)
        report = json.loads((self.root / "coverage.json").read_text(encoding="utf-8"))
        self.assertEqual(report["data"][0]["files"][0]["summary"]["functions"]["percent"], 100)
        self.assertFalse((self.root / "target/infra/coverage-run.lock").exists())

    def test_term_before_parent_publication_rolls_back_and_retries(self) -> None:
        original = b"report before unpublished transaction\x00\n"
        (self.root / "coverage.json").write_bytes(original)
        fake_bin = self.root / "fake-bin"
        fake_bin.mkdir()
        marker = self.root / "mkdir-barrier-used.once"
        ready = self.root / "mkdir.ready"
        release = self.root / "mkdir.release"
        real_mkdir = shutil.which("mkdir")
        assert real_mkdir is not None
        self.write_script("fake-bin/mkdir", f"""
            #!/usr/bin/env bash
            set -euo pipefail
            target=${{!#}}
            '{real_mkdir}' "$@"
            if [[ "$target" == *'/target/infra/coverage-run.lock' && ! -e '{marker}' ]]; then
                : > '{marker}'
                : > '{ready}'
                trap '' TERM
                while [[ ! -e '{release}' ]]; do :; done
            fi
        """)
        environment = self.fixture_environment()
        environment.update({
            "PATH": f"{fake_bin}{os.pathsep}{environment['PATH']}",
            "TEST_COVERAGE_MODE": "success",
            "TEST_LOG": str(self.log),
            "TEST_REPORT": str(self.root / "coverage.json"),
            "TEST_REPORT_WRITER": str(self.root / "write_report.py"),
            "TEST_SOURCE": str(self.root / "src/app.rs"),
            "RS_INFRA_SHARED_ROOT": str(self.shared_root),
            "RS_INFRA_TOOLS_BIN": str(self.root / "manager"),
        })
        first = subprocess.Popen(
            ["bash", str(self.root / ".infra/bin/coverage.sh"), "--check-project-files"],
            cwd=self.root, env=environment, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
            text=True, start_new_session=True,
        )
        try:
            for _ in range(500):
                if ready.exists():
                    break
                if first.poll() is not None:
                    self.fail(f"wrapper exited before pre-publication barrier: {first.communicate()}")
                import time
                time.sleep(0.01)
            self.assertTrue(ready.exists(), "wrapper did not reach pre-publication barrier")
            os.kill(first.pid, signal.SIGTERM)
            release.touch()
            stdout, stderr = first.communicate(timeout=10)
            self.assertEqual(first.returncode, 143, stdout + stderr)
            self.assertEqual((self.root / "coverage.json").read_bytes(), original)
            self.assertFalse((self.root / "target/infra/coverage-run.lock").exists())
        finally:
            release.touch()
            if first.poll() is None:
                os.killpg(first.pid, signal.SIGKILL)
                first.communicate(timeout=10)

        retried = subprocess.run(
            ["bash", str(self.root / "scripts/check-project-coverage.sh")],
            cwd=self.root, env=environment, capture_output=True, text=True, check=False,
        )
        self.assertEqual(retried.returncode, 0, retried.stdout + retried.stderr)
        report = json.loads((self.root / "coverage.json").read_text(encoding="utf-8"))
        self.assertEqual(report["data"][0]["files"][0]["summary"]["functions"]["percent"], 100)
        self.assertFalse((self.root / "target/infra/coverage-run.lock").exists())

    def test_collection_failure_restores_relative_report_symlink_without_new_report(self) -> None:
        target = self.root / "coverage-target.json"
        target_bytes = b"report behind relative symlink\x00\n"
        target.write_bytes(target_bytes)
        report = self.root / "coverage.json"
        link_text = "coverage-target.json"
        report.symlink_to(link_text)

        result = self.run_wrapper("failure")

        self.assertEqual(result.returncode, 23, result.stdout + result.stderr)
        self.assertTrue(report.is_symlink())
        self.assertEqual(os.readlink(report), link_text)
        self.assertEqual(target.read_bytes(), target_bytes)
        self.assertEqual(list(self.root.glob(".coverage-run.??????")), [])
        self.assertFalse((self.root / "target/infra/coverage-run.lock").exists())

    def test_parent_ci_nested_siblings_reject_and_retry_without_moving_report(self) -> None:
        original = b"parent report before nested siblings\x00\n"
        (self.root / "coverage.json").write_bytes(original)
        collector_manager = self.root / "collector-manager"
        self.assertTrue((self.root / "manager").replace(collector_manager))
        self.write_script("manager", """
            #!/usr/bin/env bash
            set -euo pipefail
            if [[ " $* " == *" check "* ]]; then
                if [[ "${TEST_NESTED_SIBLINGS:-0}" == 1 ]]; then
                    child_env=(env TEST_NESTED_SIBLINGS=0 TEST_COVERAGE_MODE=low-block)
                    "${child_env[@]}" bash "$TEST_NESTED_WRAPPER" --check-project-files >"$TEST_A_STDOUT" 2>"$TEST_A_STDERR" &
                    a_pid=$!
                    for _ in $(seq 1 1000); do
                        [[ -e "$TEST_READY" ]] && break
                        kill -0 "$a_pid"
                        sleep 0.01
                    done
                    [[ -e "$TEST_READY" ]]
                    cp "$TEST_REPORT" "$TEST_A_REPORT"
                    set +e
                    env TEST_NESTED_SIBLINGS=0 TEST_COVERAGE_MODE=success bash "$TEST_NESTED_WRAPPER" --check-project-files >"$TEST_B_STDOUT" 2>"$TEST_B_STDERR"
                    b_status=$?
                    set -e
                    [[ $b_status -ne 0 ]]
                    grep -q 'coverage is already running' "$TEST_B_STDERR"
                    grep -q 'child-run.lock' "$TEST_B_STDERR"
                    compgen -G "$TEST_PARENT_LOCK/transaction.*/child-run.lock" >/dev/null
                    cmp -s "$TEST_REPORT" "$TEST_A_REPORT"
                    [[ "$(cat "$TEST_LOG")" == low-block ]]
                    : > "$TEST_RELEASE"
                    set +e
                    wait "$a_pid"
                    a_status=$?
                    set -e
                    [[ $a_status -ne 0 ]]
                    grep -q 'functions=20.00%' "$TEST_A_STDERR"
                    env TEST_NESTED_SIBLINGS=0 TEST_COVERAGE_MODE=success bash "$TEST_NESTED_WRAPPER" --check-project-files
                    exit 0
                fi
                exit 0
            fi
            exec "$TEST_COLLECTOR_MANAGER" "$@"
        """)
        environment = self.fixture_environment()
        environment.update({
            "TEST_NESTED_SIBLINGS": "1",
            "TEST_NESTED_WRAPPER": str(self.root / ".infra/bin/coverage.sh"),
            "TEST_COLLECTOR_MANAGER": str(collector_manager),
            "TEST_COVERAGE_MODE": "success",
            "TEST_LOG": str(self.log),
            "TEST_REPORT": str(self.root / "coverage.json"),
            "TEST_REPORT_WRITER": str(self.root / "write_report.py"),
            "TEST_SOURCE": str(self.root / "src/app.rs"),
            "TEST_READY": str(self.root / "target/infra/collector.ready"),
            "TEST_RELEASE": str(self.root / "target/infra/collector.release"),
            "TEST_A_REPORT": str(self.root / "first-child-report.json"),
            "TEST_PARENT_LOCK": str(self.root / "target/infra/coverage-run.lock"),
            "TEST_A_STDOUT": str(self.root / "first-child.stdout"),
            "TEST_A_STDERR": str(self.root / "first-child.stderr"),
            "TEST_B_STDOUT": str(self.root / "second-child.stdout"),
            "TEST_B_STDERR": str(self.root / "second-child.stderr"),
            "RS_INFRA_SHARED_ROOT": str(self.shared_root),
            "RS_INFRA_TOOLS_BIN": str(self.root / "manager"),
        })
        result = subprocess.run(["bash", str(self.root / ".infra/bin/ci-check.sh")], cwd=self.root, env=environment, capture_output=True, text=True, timeout=30)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual(self.log.read_text(encoding="utf-8").splitlines(), ["low-block", "success"])
        first_report = json.loads((self.root / "first-child-report.json").read_text(encoding="utf-8"))
        self.assertEqual(first_report["data"][0]["files"][0]["summary"]["functions"]["percent"], 20)
        report = json.loads((self.root / "coverage.json").read_text(encoding="utf-8"))
        self.assertEqual(report["data"][0]["files"][0]["summary"]["functions"]["percent"], 100)
        self.assertEqual(list(self.root.glob(".coverage-run.??????")), [])
        self.assertFalse((self.root / "target/infra/coverage-run.lock").exists())

    def test_nested_child_signal_diagnostic_names_child_backup_and_parent_marker(self) -> None:
        lock = self.root / "target/infra/coverage-run.lock"
        transaction = lock / "transaction.fixture"
        transaction.mkdir(parents=True)
        (lock / "pid").write_text("4242\n", encoding="utf-8")
        (transaction / "parent-pid").write_text("4242\n", encoding="utf-8")
        parent_backup = self.root / "parent-report-backup/coverage.json.before"
        parent_backup.parent.mkdir()
        parent_backup.write_bytes(b"parent backup\n")
        (lock / "backup-path").write_text(f"{parent_backup}\n", encoding="utf-8")
        (self.root / "coverage.json").write_bytes(b"child input report\n")
        environment = self.fixture_environment()
        environment.update({
            "TEST_COVERAGE_MODE": "low-block",
            "TEST_LOG": str(self.log),
            "TEST_REPORT": str(self.root / "coverage.json"),
            "TEST_REPORT_WRITER": str(self.root / "write_report.py"),
            "TEST_SOURCE": str(self.root / "src/app.rs"),
            "TEST_READY": str(self.root / "target/infra/collector.ready"),
            "TEST_RELEASE": str(self.root / "target/infra/collector.release"),
            "RS_INFRA_SHARED_ROOT": str(self.shared_root),
            "RS_INFRA_TOOLS_BIN": str(self.root / "manager"),
            "RS_INFRA_COVERAGE_LOCK_OWNER_PID": "4242",
            "RS_INFRA_COVERAGE_TRANSACTION_ID": "transaction.fixture",
        })
        process = subprocess.Popen(
            ["bash", str(self.root / ".infra/bin/coverage.sh"), "--check-project-files"],
            cwd=self.root, env=environment, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
            text=True, start_new_session=True,
        )
        try:
            for _ in range(500):
                if (self.root / "target/infra/collector.ready").exists():
                    break
                if process.poll() is not None:
                    self.fail(f"nested collector exited before barrier: {process.communicate()}")
                import time
                time.sleep(0.01)
            self.assertTrue((self.root / "target/infra/collector.ready").exists())
            os.killpg(process.pid, signal.SIGTERM)
            _, stderr = process.communicate(timeout=10)
            self.assertNotEqual(process.returncode, 0)
            child_lock = transaction / "child-run.lock"
            child_backup = Path((child_lock / "backup-path").read_text(encoding="utf-8").strip())
            self.assertIn(f"child report backup at {child_backup}", stderr)
            self.assertIn(f"parent report backup marker at {lock / 'backup-path'}", stderr)
            self.assertTrue(child_backup.is_file())
            self.assertTrue(parent_backup.is_file())
        finally:
            (self.root / "target/infra/collector.release").touch()
            if process.poll() is None:
                os.killpg(process.pid, signal.SIGKILL)
                process.communicate(timeout=10)

    def test_missing_report_fails_even_when_old_report_is_restored(self) -> None:
        (self.root / "coverage.json").write_text("stale report", encoding="utf-8")
        result = self.run_wrapper("missing")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("was not generated", result.stderr)
        self.assertEqual((self.root / "coverage.json").read_text(encoding="utf-8"), "stale report")

    def test_malformed_report_fails(self) -> None:
        result = self.run_wrapper("malformed")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("invalid JSON", result.stderr)

    def test_low_file_coverage_fails(self) -> None:
        result = self.run_wrapper("low")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("src/app.rs", result.stderr)
        self.assertIn("functions=20.00%", result.stderr)

    def test_changed_source_evidence_fails_after_report_generation(self) -> None:
        result = self.run_wrapper("stale")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("source evidence is stale", result.stderr)

    def test_metric_override_minimum_still_rejects_a_lower_report(self) -> None:
        result = self.run_wrapper("below-minimum")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("functions=77.00%", result.stderr)
        self.assertIn("requires >=78.00%", result.stderr)

    def test_invalid_summary_fails_after_generation(self) -> None:
        result = self.run_wrapper("invalid-summary")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("missing or invalid lines coverage summary", result.stderr)

    def test_missing_configuration_fails(self) -> None:
        (self.root / ".infra/coverage/coverage.json").unlink()
        result = self.run_wrapper("success")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("cannot read coverage policy", result.stderr)

    def test_project_ci_hook_does_not_consume_a_coverage_report(self) -> None:
        hook = (ROOT / ".infra/project-ci-check.local.sh").read_text(encoding="utf-8")
        self.assertNotIn("check-coverage-files.py", hook)
        self.assertIn("check_coverage_files_tests.py", hook)
        self.assertIn("coverage_pipeline_tests.py", hook)
        self.assertIn("check-doc-examples.py", hook)

    def test_json_fixture_tests_require_locked_dependency_resolution(self) -> None:
        hook = (ROOT / ".infra/project-ci-check.local.sh").read_text(encoding="utf-8")
        self.assertIn(
            "cargo test --locked --manifest-path tests/fixtures/arbitrary_precision/Cargo.toml",
            hook,
        )
        self.assertIn(
            "cargo test --locked --manifest-path tests/fixtures/standard_json/Cargo.toml",
            hook,
        )


if __name__ == "__main__":
    unittest.main()

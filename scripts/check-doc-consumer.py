#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Compile marked bilingual examples in temporary consumers of the local crate."""

from __future__ import annotations

import json
import os
import subprocess
import sys
import tempfile
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DOCUMENTS = ("doc/user_guide.md", "doc/user_guide.zh_CN.md")
DEPENDENCY_MARKER = "<!-- consumer-dependencies: diagnostics -->"
EXAMPLE_MARKER = "<!-- example: config_error_diagnostics -->"
MIGRATION_DEPENDENCY_MARKER = "<!-- consumer-dependencies: time_migration -->"
MIGRATION_EXAMPLE_MARKER = "<!-- example: config_time_migration -->"

def _marked_block(text: str, marker: str, language: str) -> tuple[str | None, str | None]:
    lines = text.splitlines()
    indexes = [index for index, line in enumerate(lines) if line == marker]
    if len(indexes) != 1:
        return None, f"expected exactly one marker {marker!r}, found {len(indexes)}"
    index = indexes[0] + 1
    if index >= len(lines) or lines[index] != f"```{language}":
        return None, f"marker {marker!r} is not followed by a {language} fence"
    end = index + 1
    while end < len(lines) and lines[end] != "```":
        end += 1
    if end == len(lines):
        return None, f"marker {marker!r} has an unclosed {language} fence"
    return "\n".join(lines[index + 1 : end]) + "\n", None


def expected_dependencies(root: Path = ROOT) -> dict[str, object]:
    """Read the documented compatibility ranges from this package manifest."""
    try:
        manifest = tomllib.loads((root / "Cargo.toml").read_text(encoding="utf-8"))
    except (OSError, tomllib.TOMLDecodeError) as exc:
        raise ValueError(f"cannot read package manifest: {exc}") from exc
    package_version = manifest.get("package", {}).get("version")
    dependencies = manifest.get("dependencies", {})
    datatype = dependencies.get("qubit-datatype")
    datatype_version = datatype.get("version") if isinstance(datatype, dict) else datatype
    if not isinstance(package_version, str) or not isinstance(datatype_version, str):
        raise ValueError("Cargo.toml must define package.version and qubit-datatype.version")

    def major_minor(version: str) -> str:
        components = version.removeprefix("^").split(".")
        if len(components) < 2 or not all(component.isdigit() for component in components[:2]):
            raise ValueError(f"unsupported documented dependency version: {version!r}")
        return ".".join(components[:2])

    return {
        "qubit-config": {"version": major_minor(package_version), "path": "../rs-config"},
        "qubit-datatype": {
            "version": major_minor(datatype_version),
            "path": "../rs-datatype",
            "default-features": False,
            "features": ["converter"],
        },
    }


def expected_migration_dependencies() -> dict[str, object]:
    """Return direct dependencies used by the documented time migration."""
    return {
        "qubit-config": {"version": "^0.16", "features": ["time"]},
        "serde": {"version": "^1.0", "features": ["derive"]},
        "time": {
            "version": "^0.3",
            "features": ["serde", "parsing", "formatting", "macros"],
        },
    }


FIXTURE_MANIFEST = Path("tests/fixtures/doc_consumer/Cargo.toml")


def validate_documents(documents: dict[str, str]) -> list[str]:
    errors: list[str] = []
    try:
        expected = expected_dependencies()
    except ValueError as exc:
        return [str(exc)]
    parsed: dict[str, dict] = {}
    for path, text in documents.items():
        block, error = _marked_block(text, DEPENDENCY_MARKER, "toml")
        if error:
            errors.append(f"{path}: {error}")
            continue
        assert block is not None
        try:
            data = tomllib.loads(block)
        except tomllib.TOMLDecodeError as exc:
            errors.append(f"{path}: invalid dependency TOML: {exc}")
            continue
        dependencies = data.get("dependencies")
        if not isinstance(dependencies, dict):
            errors.append(f"{path}: dependency block must define [dependencies]")
            continue
        if set(data) != {"dependencies"}:
            extra_tables = ", ".join(sorted(set(data) - {"dependencies"}))
            errors.append(f"{path}: unexpected TOML tables outside [dependencies]: {extra_tables}")
        actual_names = set(dependencies)
        expected_names = set(expected)
        missing = expected_names - actual_names
        extra = actual_names - expected_names
        if missing:
            errors.append(f"{path}: missing direct dependencies: {', '.join(sorted(missing))}")
        if extra:
            errors.append(f"{path}: unexpected direct dependencies: {', '.join(sorted(extra))}")
        for name in sorted(expected_names & actual_names):
            expected_value = expected[name]
            actual = dependencies[name]
            if actual != expected_value:
                errors.append(f"{path}: {name} declaration expected {expected_value!r}, found {actual!r}")
        parsed[path] = dependencies
    if len(parsed) == len(documents) and len(set(map(repr, parsed.values()))) != 1:
        errors.append("bilingual diagnostic dependency declarations differ")
    migration_dependencies: dict[str, dict] = {}
    for path, text in documents.items():
        block, error = _marked_block(text, MIGRATION_DEPENDENCY_MARKER, "toml")
        if error:
            errors.append(f"{path}: {error}")
            continue
        assert block is not None
        try:
            data = tomllib.loads(block)
        except tomllib.TOMLDecodeError as exc:
            errors.append(f"{path}: invalid time migration dependency TOML: {exc}")
            continue
        dependencies = data.get("dependencies")
        if set(data) != {"dependencies"}:
            extra_tables = ", ".join(sorted(set(data) - {"dependencies"}))
            errors.append(f"{path}: unexpected TOML tables in time migration dependencies: {extra_tables}")
        expected_migration = expected_migration_dependencies()
        if dependencies != expected_migration:
            errors.append(
                f"{path}: time migration dependencies expected "
                f"{expected_migration!r}, found {dependencies!r}"
            )
        migration_dependencies[path] = dependencies if isinstance(dependencies, dict) else {}
    if len(migration_dependencies) == len(documents) and len(
        set(map(repr, migration_dependencies.values()))
    ) != 1:
        errors.append("bilingual time migration dependency declarations differ")
    return errors


def _toml_value(value: object) -> str:
    if isinstance(value, str):
        return json.dumps(value)
    if isinstance(value, bool):
        return "true" if value else "false"
    if isinstance(value, list):
        return "[" + ", ".join(_toml_value(item) for item in value) + "]"
    if isinstance(value, dict):
        return "{ " + ", ".join(f"{key} = {_toml_value(item)}" for key, item in value.items()) + " }"
    if isinstance(value, (int, float)):
        return str(value)
    raise TypeError(f"unsupported TOML value: {value!r}")


def _manifest(dependencies: dict, root: Path) -> str:
    project_root = root.resolve()
    lines = [
        "[package]",
        'name = "doc-consumer"',
        'edition = "2024"',
        "",
        "[workspace]",
        "",
        "[dependencies]",
    ]
    local_dependencies = {}
    for name, value in dependencies.items():
        if isinstance(value, dict) and value.get("path") == "../rs-config":
            local_dependencies[name] = {**value, "path": str(project_root)}
        elif isinstance(value, dict) and value.get("path") == "../rs-datatype":
            local_dependencies[name] = {**value, "path": str(project_root.parent / "rs-datatype")}
        else:
            local_dependencies[name] = value
    lines.extend(f"{name} = {_toml_value(value)}" for name, value in local_dependencies.items())
    return "\n".join(lines) + "\n"


def _validate_fixture(root: Path) -> list[str]:
    manifest_path = root / FIXTURE_MANIFEST
    errors: list[str] = []
    try:
        expected = expected_dependencies(root)
    except ValueError as exc:
        return [str(exc)]
    try:
        manifest = tomllib.loads(manifest_path.read_text(encoding="utf-8"))
    except (OSError, tomllib.TOMLDecodeError) as exc:
        return [f"consumer fixture manifest is missing or invalid: {exc}"]
    dependencies = manifest.get("dependencies")
    if not isinstance(dependencies, dict):
        errors.append("consumer fixture must define [dependencies]")
        dependencies = {}
    for name in sorted(set(dependencies) | set(expected)):
        expected_value = expected.get(name)
        actual = dependencies.get(name)
        if name not in expected or not _fixture_dependency_matches(
            name, actual, expected_value, manifest_path.parent, root
        ):
            errors.append(
                f"consumer fixture {name} declaration expected "
                f"{expected_value!r}, found {actual!r}"
            )
    return errors


def _fixture_dependency_matches(
    name: str, actual: object, expected: object, fixture_dir: Path, root: Path
) -> bool:
    """Compare fixture declarations while allowing Cargo's equivalent `^` form."""
    if isinstance(expected, str):
        if isinstance(actual, str):
            return actual in {expected, f"^{expected}"}
        if not isinstance(actual, dict) or set(actual) - {"version", "path"}:
            return False
        if actual.get("version") not in {expected, f"^{expected}"}:
            return False
        if name == "qubit-config" and "path" in actual:
            path = actual["path"]
            return isinstance(path, str) and (fixture_dir / path).resolve() == root.resolve()
        return "path" not in actual
    if not isinstance(expected, dict) or not isinstance(actual, dict):
        return False
    if set(actual) != set(expected):
        return False
    for key, expected_value in expected.items():
        actual_value = actual[key]
        if key == "version" and isinstance(expected_value, str):
            if actual_value not in {expected_value, f"^{expected_value}"}:
                return False
        elif key == "path" and name in {"qubit-config", "qubit-datatype"}:
            target = root if name == "qubit-config" else root.parent / "rs-datatype"
            if not isinstance(actual_value, str) or (fixture_dir / actual_value).resolve() != target.resolve():
                return False
        elif actual_value != expected_value:
            return False
    return True


def _run_cargo(project: Path, environment: dict[str, str]) -> subprocess.CompletedProcess[str]:
    """Run one isolated consumer while resolving rustup from the repository root."""
    manifest = (project / "Cargo.toml").resolve()
    command = ["cargo", "run", "--manifest-path", str(manifest)]
    return subprocess.run(
        command,
        cwd=ROOT,
        env=environment,
        text=True,
        capture_output=True,
    )


def compile_document_consumers(documents: dict[str, str]) -> list[str]:
    errors: list[str] = []
    # Validate document structure before consulting the checked-in fixture so
    # malformed documentation gets its actionable marker/fence diagnostic.
    marked_blocks: dict[str, tuple[str, str, str, str]] = {}
    for path in DOCUMENTS:
        text = documents.get(path, "")
        blocks: list[str | None] = []
        for marker, language in (
            (DEPENDENCY_MARKER, "toml"),
            (EXAMPLE_MARKER, "rust"),
            (MIGRATION_DEPENDENCY_MARKER, "toml"),
            (MIGRATION_EXAMPLE_MARKER, "rust"),
        ):
            block, error = _marked_block(text, marker, language)
            if error:
                errors.append(f"{path}: {error}")
            blocks.append(block)
        if any(block is None for block in blocks):
            continue
        else:
            diagnostic_dependencies, diagnostic_code, migration_dependencies, migration_code = blocks
            assert diagnostic_dependencies and diagnostic_code and migration_dependencies and migration_code
            marked_blocks[path] = (
                diagnostic_dependencies,
                diagnostic_code,
                migration_dependencies,
                migration_code,
            )
    if errors:
        return errors

    errors.extend(_validate_fixture(ROOT))
    if errors:
        return errors
    expected = expected_dependencies()
    for path in DOCUMENTS:
        block, code, migration_dependencies_block, migration_code = marked_blocks[path]
        try:
            dependencies = tomllib.loads(block).get("dependencies", {})
        except tomllib.TOMLDecodeError as exc:
            errors.append(f"{path}: invalid dependency TOML: {exc}")
            continue
        if dependencies != expected:
            errors.append(f"{path}: dependencies do not match the checked-in consumer fixture")
            continue
        source = ROOT / "examples" / "config_error_diagnostics.rs"
        if not source.is_file():
            errors.append(f"{path}: consumer source is missing: {source}")
            continue
        with tempfile.TemporaryDirectory(prefix="qubit-config-doc-consumer-") as temporary:
            project = Path(temporary)
            (project / "src").mkdir()
            (project / "Cargo.toml").write_text(_manifest(dependencies, ROOT), encoding="utf-8")
            (project / "src/main.rs").write_text(code, encoding="utf-8")
            environment = os.environ.copy()
            environment.setdefault("CARGO_TARGET_DIR", str(ROOT / "target" / "doc-consumer"))
            command = ["cargo", "run", "--manifest-path", str((project / "Cargo.toml").resolve())]
            print(f"{path}: source={source}")
            print(f"{path}: command={' '.join(command)}")
            result = _run_cargo(project, environment)
            if result.returncode:
                detail = (result.stdout + result.stderr).strip()
                errors.append(f"{path}: {' '.join(command)} failed ({result.returncode}): {detail}")
        try:
            migration_dependencies = tomllib.loads(migration_dependencies_block).get("dependencies", {})
        except tomllib.TOMLDecodeError as exc:
            errors.append(f"{path}: invalid time migration dependency TOML: {exc}")
            continue
        migration_source = ROOT / "examples" / "config_time_migration.rs"
        if not migration_source.is_file():
            errors.append(f"{path}: consumer source is missing: {migration_source}")
            continue
        canonical_code = migration_source.read_text(encoding="utf-8").removeprefix(
            "// =============================================================================\n"
            "//    Copyright (c) 2025 - 2026 Haixing Hu.\n"
            "//\n"
            "//    SPDX-License-Identifier: Apache-2.0\n"
            "//\n"
            "//    Licensed under the Apache License, Version 2.0.\n"
            "// =============================================================================\n\n"
        )
        if migration_code != canonical_code:
            errors.append(f"{path}: displayed time migration source differs from {migration_source.relative_to(ROOT)}")
            continue
        for feature_set in ("time", "full"):
            dependencies = dict(migration_dependencies)
            dependencies["qubit-config"] = dict(dependencies["qubit-config"])
            dependencies["qubit-config"]["features"] = [feature_set]
            dependencies["qubit-config"]["path"] = "../rs-config"
            with tempfile.TemporaryDirectory(prefix="qubit-config-time-doc-consumer-") as temporary:
                project = Path(temporary)
                (project / "src").mkdir()
                (project / "Cargo.toml").write_text(_manifest(dependencies, ROOT), encoding="utf-8")
                (project / "src/main.rs").write_text(migration_code, encoding="utf-8")
                environment = os.environ.copy()
                environment.setdefault("CARGO_TARGET_DIR", str(ROOT / "target" / "doc-consumer"))
                command = ["cargo", "run", "--manifest-path", str((project / "Cargo.toml").resolve())]
                print(f"{path}: source={migration_source}, qubit-config feature={feature_set}")
                print(f"{path}: command={' '.join(command)}")
                result = _run_cargo(project, environment)
                if result.returncode:
                    detail = (result.stdout + result.stderr).strip()
                    errors.append(
                        f"{path}: {' '.join(command)} with {feature_set} failed "
                        f"({result.returncode}): {detail}"
                    )
    return errors


def main() -> int:
    documents = {path: (ROOT / path).read_text(encoding="utf-8") for path in DOCUMENTS}
    errors = validate_documents(documents)
    if not errors:
        errors.extend(compile_document_consumers(documents))
    if errors:
        for error in errors:
            print(f"error: {error}", file=sys.stderr)
        return 1
    print(f"checked isolated consumers for {DOCUMENTS[0]} and {DOCUMENTS[1]}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

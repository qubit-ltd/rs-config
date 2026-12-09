# qubit-config Coverage Policy

[Simplified Chinese](coverage_policy.zh_CN.md) | English

This policy describes the package-scoped, per-file coverage gate for `qubit-config`.
The project uses the shared coverage generator for instrumentation and report
production, then applies its own file-level policy to `src/`.

## Enforcement

The generated `.infra/bootstrap.sh`, `.infra/bin/prepare-local-path-dependencies.sh`,
`update-infra.sh`, and `.infra/bootstrap-source.json` come from the `assets/project-bootstrap`
package in `rs-infra-tools`. The snapshot records the installed revision,
package and shared-configuration digests, managed-file digests, and executable
bits. Cargo metadata declares the `../rs-value` repository and `dev-starfish`
branch in `[workspace.metadata.rs-infra.path-dependencies."../rs-value"]`.
The generated `.infra/bin/prepare-local-path-dependencies.sh` wrapper delegates
through `.infra/bootstrap.sh` to the shared
`.infra/lib/prepare-local-path-dependencies.sh` helper in the selected
`rs-infra-tools` source. That helper scans Cargo manifests and prepares or
validates the sibling checkout from workspace metadata.
Normal infrastructure commands resolve the current upstream `main` revision
and use its cached manager. The manager also resolves each infrastructure
tool repository's current `main`; complete fixed validation records and pins
the actual tool and helper source revisions. Fixed runs inject the matching
source root and executable together:

```text
RS_INFRA_SHARED_ROOT=/path/to/rs-infra-tools
RS_INFRA_TOOLS_BIN=/path/to/rs-infra-tools/target/release/rs-infra-tools
```

Pass both variables to `./.infra/bin/prepare-local-path-dependencies.sh`,
`./.infra/bin/ci-check.sh`, or
`./scripts/check-project-coverage.sh`. To run the T2 coverage-pipeline tests
directly, select their helper source with:

```text
RS_INFRA_SHARED_ROOT=/path/to/rs-infra-tools python3 -B scripts/coverage_pipeline_tests.py
```

The historical T1 acceptance record used a manager built from `rs-infra-tools` revision
`d0eb06071356d921e7ceca1148779ab25467221e` and the shared helper from that same
checkout. It describes that earlier run only and does not establish the current
candidate's result. Rebuild and verify managers from the registered worktree for the
source revision under review. Executables with unknown or stale origins, or
ones previously affected by a substitute compiler or wrapper, are not
validation evidence.

Before using local coverage infrastructure, prepare the `../rs-value` sibling
from the rs-config root as described in the README's
[recovery steps for an existing local checkout](../README.md#recovering-from-an-existing-local-checkout).
That candidate's `Cargo.toml` defines the expected repository and
`dev-starfish` branch. The helper clones the branch when the sibling is missing
and validates an existing checkout against the configured origin and remote
branch. Record the actual commit used; this branch configuration does not pin
a fixed SHA. Infrastructure tooling is resolved by bootstrap. Normal commands resolve upstream `main`; fixed runs use the explicit
source and binary variables documented above. Run the normal coverage
entrypoint below from that same rs-config root.

Run the complete local coverage flow with:

```text
./scripts/check-project-coverage.sh
```

The script runs `.infra/bin/coverage.sh` with incremental compilation enabled,
matching CI, to generate `coverage.json` at the repository root, then invokes:

```text
python3 -B scripts/check-coverage-files.py coverage.json --config .infra/coverage/coverage.json
```

The checker also reads `scripts/coverage-metric-overrides.json` by default. Pass
`--metric-overrides PATH` to select another project sidecar. Unit and pipeline
fixtures provide their own sidecar explicitly through the checker default path.

Coverage runs for the same project root share the parent lock at
`target/infra/coverage-run.lock`. Nested collection from the same CI run uses a
child slot under that parent's `transaction.*` directory; sibling nested runs
are rejected until the active child finishes, then may be retried. Before
collection, the parent and child logic back up an existing root `coverage.json`
regular file or symbolic link to the same filesystem; an ordinary directory is
not backed up. The `backup-path` marker names the planned backup location, not
proof that the move completed: the marker is written first, then the report
directory entry is moved. An interruption between those steps can leave a marker
and root report but no backup entry. The parent records its owner in
`coverage-run.lock/pid`, its active transaction in `transaction.*/parent-pid`,
and the planned report backup location in `coverage-run.lock/backup-path`. A
nested collector has its own `transaction.*/child-run.lock/pid` and, when a
regular file or symbolic link is present, `transaction.*/child-run.lock/backup-path`.
Diagnostics name the applicable
parent or child lock, transaction/child slot, and backup path. A nested child
interruption also identifies its own backup and the parent lock's `backup-path`
marker. During ordinary automatic cleanup, the root `coverage.json` directory
entry decides what happens to the backup: if the root entry is absent, the
backup is restored; if any root entry exists, the backup is discarded. This
also applies to an ordinary failed collection that left diagnostic output at
the root, even when that output fails the coverage gate. If a run was
interrupted, retain the marked parent and child locks and stop the parent and
every child process that could write a report before recovery. Save diagnostic
output, the contents of every applicable `backup-path` marker, and the root
directory entry that may need to be moved before changing anything. The parent
marker identifies the report from before the parent run; a child marker
identifies the input immediately before nested collection. Choose the marker
matching the rollback scope, and inspect the actual backup directory entry,
including whether it is a regular file or symbolic link. The bootstrap backs
up only a regular file or a symbolic link at the root report path; an ordinary
directory there is not backed up and may therefore leave no marker or backup.
A relative or dangling symlink may not resolve from its backup location;
preserve and restore the symlink directory entry itself, keeping its link text.

If the interrupted run left a new root report, check whether it is syntactically
and structurally valid before restoring anything. Keep a valid report,
including one whose coverage is below threshold. If it is truncated or invalid,
first save its diagnostic output elsewhere, then move the root `coverage.json`
directory entry itself to a currently unused retention location. Select a
location independent of the root report and every lock, transaction, child
slot, and backup tree that may be cleaned. Resolve and inspect the actual parent
directory path; reject a location whose parent reaches any cleanup area through
a symbolic link. Check that the new destination does not exist (`! -e
DESTINATION` and `! -L DESTINATION`, including dangling symlinks), and do not
move the entry inside an existing directory. Preserve the entry as-is: rename
a regular file or directory, and move a symlink itself rather than its target,
keeping its link text. If no safe destination is available, stop and preserve
the locks, markers, root entry, and other evidence without restoring backups.
After moving the entry, confirm that the root path is absent (`! -e coverage.json`
and `! -L coverage.json`) before restoring the selected marked backup, so
restoration cannot collide with the invalid entry. Treat each marker as a planned
location and inspect both that backup directory entry and the root report entry.
If the backup is absent but the root still has the original file or link, and the
saved pre-run state confirms it is the original report, the move did not happen;
keep that report in place. If the original root entry was an ordinary directory,
no backup or marker was expected. If neither the backup nor an original root
entry exists, or the root entry does not match the saved report state, preserve
the report, marker, locks, and other evidence without guessing or substituting a
different backup. Preserve all required evidence outside the cleanup area,
confirm that every report writer has stopped, then remove only the corresponding
stale lock and rerun collection to produce a fresh report.

Parseability and report structure are separate from passing the project's
coverage thresholds.

The CI `coverage-files` job downloads the `coverage-reports` artifact produced
by the `rust-ci` job and checks `artifacts/coverage/coverage.json` against the
same `.infra/coverage/coverage.json` policy. The shared coverage summary and
badge remain useful aggregate views; they do not replace the per-file gate.

The policy scope is package `qubit-config`, with source directory `src/` and
these thresholds for each non-exempt source file:

- functions: at least 95%;
- lines: greater than 90%;
- regions: greater than 85%.

Every selected production file must be present in the report with valid
functions, lines, and regions counters, including files with metric overrides.
A file cannot be listed in both `threshold_exempt_files` and
`non-executable-files.json`; this conflicting policy is rejected before report
summaries are inspected. Each percentage must agree with
`covered / count * 100` within `1e-10` percentage points; a zero denominator
requires zero covered items and zero percent. After this consistency check,
`covered / count * 100` (or exactly zero for a zero denominator) is the value
used for every threshold decision, override minimum, statistic, and diagnostic.
The reported percentage only validates the input and never decides coverage.
The same consistency check applies to historical sidecar evidence, whose
percentages also validate input rather than decide coverage.
Without an override, functions must be at least 95%, lines greater than 90%,
and regions greater than 85%. A sidecar minimum applies only to its named
metric and is inclusive (`>=`); every other metric keeps its normal threshold.
An override is used only while that metric is below its normal threshold, so a
metric that meets the normal rule does not count as an exception. The checker
fails closed when a sidecar, version, required file entry, reason, evidence, or
valid summary is missing. `checked_files` includes all executable production
files; `exempt_files` reports files where at least one lower bound is active.
At the exact normal threshold, lines and regions still need an override because
their normal rules are strict (`>`); functions at exactly 95% meet their normal
rule (`>=`) and do not count as an active exception.

The sidecar stores per-file evidence. Both files were measured at
`2026-11-12T06:42:57Z` with `cargo-llvm-cov 0.9.1`, Rust 1.94.0, and LLVM
21.1.8, using `./scripts/check-project-coverage.sh`. The evidence baseline is
`task/rs-config-rsc-20261112 based on 1f46f99 with RSC-20261112-01 and authorized repository alignment; measured after the implementation changes.`. The TOML source SHA-256 is
`908e2cd28849e9630bd26239bf8ceaabe3b17e66cf43008fbc75baa0944cbf25`; the
YAML source SHA-256 is
`2b1345c77ee67a37660b0876eef10fb3c1628385c34a1654dab77a9453e4aacd`.
The TOML regression exercises scalar, datetime, empty-array, typed-array, and
string/datetime-array writes against final properties, checking that errors
retain the property key and leave the prior value unchanged. TOML and YAML
retain function-only lower bounds; their lines and regions meet the normal
thresholds.

| File | Functions | Lines | Regions | Active minimums |
| --- | ---: | ---: | ---: | --- |
| `src/source/toml_config_source.rs` | 93.33% (42/45) | 96.65% (317/328) | 94.44% (611/647) | functions >= 93.33333333333333 |
| `src/source/yaml_config_source.rs` | 82.35% (42/51) | 94.28% (313/332) | 90.77% (600/661) | functions >= 82.35294117647058 |

The sidecar records full-precision measured percentages and covered/count
counters for all three metrics per overridden file. Only displayed percentages
are rounded to two decimal places; enforcement uses the JSON minimum and an
inclusive `>=` comparison. Metrics meeting the normal threshold have no
override. The six earlier exceptions remain removed:
`src/config/access.rs`, `src/key/config_key.rs`, `src/key/config_path.rs`,
`src/property/property.rs`, `src/property/property_mut.rs`, and
`src/reader/config_section.rs`.
The shared `.infra/coverage/coverage.json` follows the strict schema consumed by
`.infra/bin/coverage.sh`. The project checker explicitly classifies files with
only declarations and test-only modules in `.infra/coverage/non-executable-files.json`;
it does not silently ignore a file because it is absent from the report.

## Maintaining the Policy

Do not add a business branch as an exception. A proposed minimum needs a fresh
coverage report, the exact attribution gap or unreachable defensive branch, and
focused tests for observable behavior. Keep `minimums` limited to the metrics
that remain below normal thresholds; never use a file-wide bypass. Update the
machine-readable sidecar and both language versions of this document together.
Remove a minimum when a Rust/LLVM or `cargo-llvm-cov` update fixes the
attribution issue.

The checker can be run independently against an existing report:

```text
python3 -B scripts/check-coverage-files.py coverage.json --config .infra/coverage/coverage.json
```

To select a non-default evidence file, add `--metric-overrides PATH`.

#!/usr/bin/env bash
set -euo pipefail

project_root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)
cd "$project_root"

report_dir=$(mktemp -d)
trap 'rm -f -- "$report_dir/coverage.json"; rmdir -- "$report_dir"' EXIT
report="$report_dir/coverage.json"

CARGO_INCREMENTAL=1 SCCACHE_ALLOW_INCREMENTAL="${SCCACHE_ALLOW_INCREMENTAL:-1}" \
    "$project_root/.infra/bin/coverage.sh" "$@" --output "$report"
python3 -B scripts/check-coverage-files.py "$report" --config .infra/coverage/coverage.json

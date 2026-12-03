#!/usr/bin/env bash
set -euo pipefail

project_root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)
cd "$project_root"

CARGO_INCREMENTAL=1 SCCACHE_ALLOW_INCREMENTAL="${SCCACHE_ALLOW_INCREMENTAL:-1}" \
    "$project_root/.infra/bin/coverage.sh" --check-project-files "$@"

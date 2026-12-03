#!/usr/bin/env bash
set -euo pipefail

project_root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)
[[ $# -eq 1 && "$1" = /* ]] || {
    echo "usage: project-coverage-check.local.sh <absolute coverage report path>" >&2
    exit 2
}
exec python3 -B "$project_root/scripts/check-coverage-files.py" "$1" \
    --config "$project_root/.infra/coverage/coverage.json"

#!/usr/bin/env bash
# Adapted from Siderust/DevOps (BSD-3-Clause, see LICENSE-Siderust-DevOps).
set -euo pipefail
root=$(git rev-parse --show-toplevel)
hooks=$(cd "$(dirname "${BASH_SOURCE[0]}")/hooks" && pwd)
if [[ "$hooks" != "$root/"* ]]; then
    echo "Use the shared hooks within this repository." >&2
    exit 1
fi
relative=${hooks#"$root/"}
existing=$(git config --get core.hooksPath || :)
if [[ -n "$existing" && "$existing" != "$relative" ]]; then
    echo "An existing hooks path is configured at $existing. Keep it or explicitly combine the hooks." >&2
    exit 1
fi
git config --local core.hooksPath "$relative"
printf 'Installed hooks at %s. Ensure the pinned Commitizen is on PATH.\n' "$relative"

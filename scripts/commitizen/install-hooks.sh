#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-only
# Copyright (C) 2026 Vallés Puig, Ramon
# Point this clone's Git hooks at scripts/commitizen/hooks.
set -euo pipefail

top=$(git rev-parse --show-toplevel)
want=scripts/commitizen/hooks
current=$(git config --get core.hooksPath || true)
if [[ -n "$current" && "$current" != "$want" ]]; then
    echo "error: core.hooksPath is already $current; merge the hooks by hand" >&2
    exit 1
fi
test -x "$top/$want/commit-msg"
git config --local core.hooksPath "$want"
echo "Git hooks now run from $want (Commitizen must be on PATH)."

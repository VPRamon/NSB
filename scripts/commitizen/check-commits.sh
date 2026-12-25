#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-only
# Copyright (C) 2026 Vallés Puig, Ramon
# Check Conventional Commit messages against the repository policy (.cz.toml).
#   check-commits.sh --message-file FILE   one commit message (commit-msg hook)
#   check-commits.sh --range BASE..HEAD    every commit in a revision range
#   check-commits.sh --title TITLE         a single-line pull request title
set -euo pipefail

config="$(cd "$(dirname "$0")/../.." && pwd)/.cz.toml"
mode=${1:-}
value=${2:-}
if [[ $# -ne 2 || -z "$value" ]]; then
    echo "usage: $0 --message-file FILE | --range BASE..HEAD | --title TITLE" >&2
    exit 2
fi

case "$mode" in
    --message-file) exec cz --config "$config" check --commit-msg-file "$value" ;;
    --range) exec cz --config "$config" check --rev-range "$value" ;;
    --title)
        if [[ "$value" =~ [[:cntrl:]] ]]; then
            echo "error: the pull request title must be one line" >&2
            exit 1
        fi
        exec cz --config "$config" check --message "$value"
        ;;
    *)
        echo "error: unknown option $mode" >&2
        exit 2
        ;;
esac

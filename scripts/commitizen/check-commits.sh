#!/usr/bin/env bash
# Validate a commit message, a revision range or a pull request title against
# the repository Commitizen policy (.cz.toml).
# Adapted from Siderust/DevOps (BSD-3-Clause, see LICENSE-Siderust-DevOps).
set -euo pipefail

policy=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)/.cz.toml
if (( $# != 2 )); then
    echo "Usage: $0 --message-file FILE | --range BASE..HEAD | --title TITLE" >&2
    exit 2
fi
case "$1" in
    --message-file) cz --config "$policy" check --commit-msg-file "$2" ;;
    --range) cz --config "$policy" check --rev-range "$2" ;;
    --title)
        if [[ "$2" == *$'\n'* || "$2" == *$'\r'* ]]; then
            echo "The PR title must be a single line." >&2
            exit 1
        fi
        cz --config "$policy" check --message "$2"
        ;;
    *) exit 2 ;;
esac

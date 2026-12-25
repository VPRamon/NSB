#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-only
# Copyright (C) 2026 Vallés Puig, Ramon
# Check Conventional Commit messages against the repository policy (.cz.toml).
#   check-commits.sh --message-file FILE   one commit message (commit-msg hook)
#   check-commits.sh --range BASE..HEAD    every commit in a revision range
#   check-commits.sh --main-range BASE..HEAD   audit a push to main
#   check-commits.sh --title TITLE         a single-line pull request title
set -euo pipefail

config="$(cd "$(dirname "$0")/../.." && pwd)/.cz.toml"
mode=${1:-}
value=${2:-}
if [[ $# -ne 2 || -z "$value" ]]; then
    echo "usage: $0 --message-file FILE | --range BASE..HEAD | --main-range BASE..HEAD | --title TITLE" >&2
    exit 2
fi

case "$mode" in
    --message-file) exec cz --config "$config" check --commit-msg-file "$value" ;;
    --range) exec cz --config "$config" check --rev-range "$value" ;;
    --main-range)
        # GitHub puts the PR title in the body of its default merge message.
        # Only unwrap two-parent merges on main's first-parent history. Check
        # every introduced branch commit (including nested merges) verbatim.
        merges=$(git rev-list --first-parent --min-parents=2 --max-parents=2 "$value")
        commits=$(git rev-list "$value")
        github_merge='^Merge pull request #[0-9]+ from [^[:space:]]+/[^[:space:]]+$'
        for commit in $commits; do
            message=$(git log -1 --format=%B "$commit")
            if [[ "$message" == *$'\n\n'* && "${message%%$'\n'*}" =~ $github_merge ]] &&
                grep -Fxq "$commit" <<< "$merges"; then
                message=${message#*$'\n\n'}
            fi
            echo "Checking $commit"
            [[ -n "$message" ]] || { echo "Empty commit message" >&2; exit 1; }
            cz --config "$config" check --message "$message"
        done
        ;;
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

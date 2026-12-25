#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-only
# Copyright (C) 2026 Vallés Puig, Ramon
# Create a virtual environment with the hash-pinned Commitizen stack from
# requirements.txt and print its bin directory, e.g.
#   export PATH="$(bash scripts/commitizen/install-commitizen.sh ~/.cache/nsb/commitizen-venv):$PATH"
set -euo pipefail

if [[ $# -ne 1 || -z "$1" ]]; then
    echo "usage: $0 VENV_DIR" >&2
    exit 2
fi
python=${PYTHON:-python3}
if ! "$python" -c 'import sys; sys.exit(sys.version_info[:2] != (3, 12))'; then
    echo "error: requirements.txt pins CPython 3.12 wheels; set PYTHON to a 3.12 interpreter" >&2
    exit 1
fi

venv=$1
stamp=.nsb-commitizen
if [[ -d "$venv" && ! -e "$venv/$stamp" && -n "$(ls -A "$venv")" ]]; then
    echo "error: $venv is not empty and was not created by this script" >&2
    exit 1
fi

requirements="$(cd "$(dirname "$0")" && pwd)/requirements.txt"
"$python" -I -m venv --clear "$venv"
touch "$venv/$stamp"
PIP_CONFIG_FILE=/dev/null "$venv/bin/python" -I -m pip install --quiet \
    --disable-pip-version-check --isolated --require-virtualenv \
    --index-url https://pypi.org/simple --only-binary=:all: --require-hashes \
    -r "$requirements" >&2
"$venv/bin/python" -I -m pip check >&2
cd "$venv/bin" && pwd

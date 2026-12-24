#!/usr/bin/env bash
# Install Commitizen into a dedicated virtual environment and print its bin path.
# Adapted from Siderust/DevOps (BSD-3-Clause, see LICENSE-Siderust-DevOps).
set -euo pipefail

if (( $# != 1 )) || [[ -z "$1" ]]; then
    echo "Usage: $0 VENV" >&2
    exit 2
fi
if [[ "$(python3 --version)" != "Python 3.12."* ]]; then
    echo "Select Python 3.12 on PATH before installing Commitizen." >&2
    exit 1
fi

venv=$1
mkdir -p -- "$venv"
venv=$(cd -- "$venv" && pwd -P)
marker="$venv/.siderust-commitizen"
if [[ ! -f "$marker" ]] && [[ -n "$(find "$venv" -mindepth 1 -maxdepth 1 -print -quit)" ]]; then
    echo "Choose an empty directory for the Commitizen environment: $venv" >&2
    exit 1
fi

# Clear only this installer-managed environment, including stale packages.
python3 -I -m venv --clear "$venv"
touch -- "$marker"
requirements="$(dirname "${BASH_SOURCE[0]}")/requirements.txt"
export PIP_CONFIG_FILE=/dev/null
"$venv/bin/python" -I -m pip --isolated --require-virtualenv --disable-pip-version-check install \
    --index-url https://pypi.org/simple --require-hashes --only-binary=:all: -r "$requirements" >&2
"$venv/bin/python" -I -m pip --isolated --require-virtualenv check >&2
printf '%s\n' "$venv/bin"

#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only
# Copyright (C) 2026 Vallés Puig, Ramon
"""Count the instructions of typical calls and compare them with the reviewed counts.

The calls are in `crates/nsb/benches/instructions.rs`, and Valgrind counts. A change
that moves a count by more than 10 % needs a review: `--update` writes the new counts.
The reviewed counts use the baseline C library. The amd64v3 library changes them.
"""
import json
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
REVIEWED = ROOT / "crates/nsb/benches/instructions.json"
TOLERANCE = 0.10
# Other versions of the compiler give other counts, up to 30 % lower.
RUST = "1.89.0"


def outdated(reviewed: dict[str, int], counts: dict[str, int]) -> list[str]:
    """Names of the calls whose count is not within the tolerance of the reviewed one."""
    names = sorted(reviewed.keys() | counts.keys())
    return [name for name in names if name not in reviewed or name not in counts
            or abs(counts[name] / reviewed[name] - 1) > TOLERANCE]


def build() -> str:
    command = ["cargo", f"+{RUST}", "bench", "--locked", "-p", "nsb", "--bench",
               "instructions", "--no-run", "--message-format=json-render-diagnostics"]
    messages = map(json.loads, subprocess.check_output(command, cwd=ROOT, text=True).splitlines())
    [program] = [message["executable"] for message in messages
                 if message.get("target", {}).get("name") == "instructions"]
    return program


def count(program: str, name: str) -> int:
    command = ["valgrind", "--tool=callgrind", "--callgrind-out-file=/dev/null",
               "--collect-atstart=no", "--toggle-collect=*counted*", program, name]
    run = subprocess.run(command, check=True, stderr=subprocess.PIPE, text=True)
    [line] = [line for line in run.stderr.splitlines() if "Collected :" in line]
    return int(line.split()[-1])


def main() -> int:
    program = build()
    names = subprocess.check_output([program], text=True).split()
    with ThreadPoolExecutor() as pool:
        counts = dict(zip(names, pool.map(lambda name: count(program, name), names)))
    if "--update" in sys.argv[1:]:
        REVIEWED.write_text(json.dumps(counts, indent=2) + "\n")
        return 0
    reviewed = json.loads(REVIEWED.read_text())
    for name, instructions in counts.items():
        before = reviewed.get(name)
        change = f"{instructions / before - 1:+.1%}" if before else "new"
        print(f"{name:18}{instructions:15,}{change:>9}")
    if names := outdated(reviewed, counts):
        print(f"More than {TOLERANCE:.0%} from the reviewed count: {', '.join(names)}.\n"
              "If the change is right, run scripts/count-instructions.py --update.")
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())

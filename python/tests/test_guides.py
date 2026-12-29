# SPDX-License-Identifier: AGPL-3.0-only
# Copyright (C) 2026 Vallés Puig, Ramon
"""The programs of the Python guides run as they are printed."""

from pathlib import Path
import re

import pytest

REPOSITORY = Path(__file__).parents[2]


@pytest.mark.parametrize("name", ["docs/python.md", "README_PYPI.md"])
def test_the_programs_of_a_guide_run(name):
    guide = REPOSITORY / name
    if not guide.is_file():
        pytest.skip("the tests were copied without the repository")
    text = guide.read_text(encoding="utf-8")
    names = {}
    for program in re.finditer(r"^```python\n(.*?)^```", text, re.M | re.S):
        # Keep the line numbers of the guide in an error.
        lines_above = "\n" * text.count("\n", 0, program.start(1))
        exec(compile(lines_above + program.group(1), str(guide), "exec"), names)
    assert names

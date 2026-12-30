#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only
# Copyright (C) 2026 Vallés Puig, Ramon
import importlib.util
from pathlib import Path
import unittest

ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location(
    "count_instructions", ROOT / "scripts/count-instructions.py"
)
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)


class CountTests(unittest.TestCase):
    def test_a_count_may_move_by_a_tenth_in_both_directions(self):
        reviewed = {"map": 1000, "search": 1000}
        self.assertEqual(module.outdated(reviewed, {"map": 1099, "search": 901}), [])
        self.assertEqual(module.outdated(reviewed, {"map": 1101, "search": 1000}), ["map"])
        self.assertEqual(module.outdated(reviewed, {"map": 1000, "search": 899}), ["search"])

    def test_a_new_call_and_a_missing_one_need_a_review(self):
        self.assertEqual(module.outdated({"map": 1}, {"search": 1}), ["map", "search"])


if __name__ == "__main__":
    unittest.main()

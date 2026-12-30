"""The tables of the engine's own maths are what their tool works out."""
# SPDX-License-Identifier: GPL-3.0-or-later
from pathlib import Path
import subprocess
import sys
import unittest

ROOT = Path(__file__).resolve().parents[2]


class ExactTables(unittest.TestCase):
    def test_the_tables_are_what_the_tool_writes(self):
        out = subprocess.run([sys.executable, str(ROOT/'tools/exact_tables.py')], check=True, capture_output=True).stdout
        self.assertEqual(out.decode(), (ROOT/'desktop/src/audio/exact/tables.rs').read_text(encoding='utf-8'))


if __name__ == '__main__':
    unittest.main()

"""No Rust file switches off the warnings about unused code, or a test, without
a reason.

Such a switch hides code that nobody uses any more. So each stands on one item,
with the reason beside it on the same line, and none covers a whole file. A test
that is ignored says why in the words that the test program prints. The Skia
suite of the merge gate runs those tests as well.

Run from the repository root:
    python3 -m unittest discover -s tools/tests -v
"""
# SPDX-License-Identifier: GPL-3.0-or-later
from pathlib import Path
import re
import sys
import unittest

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT/'tools'))
from sources import sources  # noqa: E402

HIDDEN = r'dead_code|unused\w*|warnings'
SWITCH = re.compile(r'(?P<inner>#!)?(?:#\s*)?\[(?:cfg_attr\([^\]]*?)?(?:allow|expect)\s*\([^)]*\b(?:'
                    + HIDDEN + r')\b[^)]*\)+\s*\](?P<rest>[^\n]*)')
# These are the only ones that cover many items: the engine, the session and the
# languages in the root of the editor that shows a part of them.
WHOLE = {('desktop/src/main.rs', 'mod audio;'), ('desktop/src/main.rs', 'mod session;'),
         ('desktop/src/main.rs', 'mod lang;')}


def switches(text):
    """Line, whether it covers all around it, the reason and the item, of each."""
    for found in SWITCH.finditer(text):
        after = text[found.end():].lstrip()
        while after.startswith(('//', '#[')):
            after = after.partition('\n')[2].lstrip()
        reason = re.match(r'\s*//\s*(.*)', found['rest'])
        yield (text.count('\n', 0, found.start()) + 1, bool(found['inner']),
               reason[1].strip() if reason else '', after.partition('\n')[0])


class Switches(unittest.TestCase):
    def test_every_switch_has_its_reason_and_stands_on_one_item(self):
        seen, wrong = 0, []
        for name in sources(ROOT):
            if not name.endswith('.rs'):
                continue
            for line, inner, reason, item in switches((ROOT/name).read_text(encoding='utf-8')):
                seen += 1
                if len(reason.split()) < 3:
                    wrong.append(f'{name}:{line}: no reason beside it')
                if inner:
                    wrong.append(f'{name}:{line}: covers all of the file')
                if re.match(r'(pub(\([^)]*\))? )?mod \w+', item) and (name, item) not in WHOLE:
                    wrong.append(f'{name}:{line}: covers a whole module')
        self.assertGreater(seen, 10, 'the search finds the switches that there are')
        self.assertEqual(wrong, [])

    def test_every_ignored_test_says_why(self):
        seen, wrong = 0, []
        for name in sources(ROOT):
            if not name.endswith('.rs'):
                continue
            text = (ROOT/name).read_text(encoding='utf-8')
            # The words in a sample of source are no switch.
            for found in re.finditer(r'(?m)^[ \t]*#\[(?:cfg_attr\([^\]\n]*?)?\bignore\b(.*)', text):
                if name.endswith('exact/calls.rs'):
                    continue
                seen += 1
                reason = re.match(r'\s*=\s*"([^"]+)"', found[1])
                if not reason or len(reason[1].split()) < 3:
                    wrong.append(f'{name}:{text.count(chr(10), 0, found.start()) + 1}: no reason')
        self.assertGreater(seen, 10, 'the search finds the tests that there are')
        self.assertEqual(wrong, [])

    def test_the_search_finds_every_form(self):
        found = list(switches('\n'.join([
            '#![allow(dead_code)]',
            '#[allow(unused_imports)] // Only one of them asks.',
            '/// Words.',
            'pub mod a;',
            '#[cfg_attr(not(test), allow(dead_code))]',
            '#[inline]',
            'fn b() {}',
            '#[allow(clippy::all)]',
            '#[allow(clippy::x, unused)]',
            'fn c() {}',
            '#[expect(',
            '    dead_code',
            ')]',
            'fn d() {}',
        ])))
        self.assertEqual(found, [
            (1, True, '', 'pub mod a;'),
            (2, False, 'Only one of them asks.', 'pub mod a;'),
            (5, False, '', 'fn b() {}'),
            (9, False, '', 'fn c() {}'),
            (11, False, '', 'fn d() {}'),
        ])


if __name__ == '__main__':
    unittest.main()

"""No names of other makers' products, of their formats or of distributions.

The names stand in `other_names.json` beside this file and nowhere else. What
has to stay, mostly since another program or an older file says it that way, is
in the list `left` there: the file, the exact text, and the reason.
"""
# SPDX-License-Identifier: GPL-3.0-or-later
import json
from pathlib import Path
import re
import subprocess
import unittest

ROOT = Path(__file__).resolve().parents[2]
LIST = Path(__file__).with_name('other_names.json')
# The licence is not ours to word, locks are written by the build tool, and
# docs/ lags behind the program.
SKIPPED = ('docs/', 'LICENSE')
LOCKS = 'Cargo.lock'


def pattern(names):
    """Finds each name as a word. Names of four letters or fewer, which also turn
    up in numbers and packed data, only as they are written."""
    def word(name):
        name = re.escape(name)
        return name if len(name) < 5 else f'(?i:{name})'
    # Underscores and digits end a word: `a_name_in_code`, `name2.json`.
    longest = sorted(names, key=len, reverse=True)
    return re.compile('(?<![A-Za-z])(?:' + '|'.join(map(word, longest)) + ')(?![A-Za-z])')


def found(find, text, allowed):
    """The names in a text, with what may stay taken out of it first."""
    for a in allowed:
        text = text.replace(a, '\n')
    for number, line in enumerate(text.split('\n'), 1):
        for m in find.finditer(line):
            yield number, m.group(), line[max(0, m.start() - 40):m.end() + 40].strip()


class Names(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.list = json.loads(LIST.read_text('utf-8'))
        names = [n for group in cls.list['names'].values() for n in group]
        cls.find = pattern(names)
        # Looking for these first is many times as fast as the pattern alone.
        cls.small = [n.lower() for n in names]
        listed = subprocess.run(['git', 'ls-files', '-z', '--cached', '--others', '--exclude-standard'],
                                cwd=ROOT, stdout=subprocess.PIPE, check=True).stdout
        cls.files = [f for f in listed.decode().split('\0') if f and (ROOT / f).is_file()
                     and not f.startswith(SKIPPED) and not f.endswith(LOCKS)
                     and ROOT / f != LIST]

    def test_every_feature_has_a_name_of_our_own(self):
        bad = []
        for file in self.files:
            allowed = [x['text'] for x in self.list['left'] if x['file'] == file]
            for _, name, _ in found(self.find, file, allowed):
                bad.append(f'{file}: {name} in the name of the file')
            data = (ROOT / file).read_bytes()
            if b'\0' in data:
                continue
            text = data.decode('utf-8', 'replace')
            small = text.lower()
            if not any(n in small for n in self.small):
                continue
            for line, name, near in found(self.find, text, allowed):
                bad.append(f'{file}:{line}: {name} in "{near}"')
        self.assertFalse(bad, 'say it in your own words, or list it with its reason in '
                         f'{LIST.name}:\n' + '\n'.join(bad))

    def test_what_is_left_is_still_there_and_has_a_reason(self):
        for x in self.list['left']:
            with self.subTest(x['text']):
                self.assertGreater(len(x['why']), 20)
                self.assertTrue(self.find.search(x['text']), 'holds no name')
                self.assertIn(x['file'], self.files)
                self.assertIn(x['text'], (ROOT / x['file']).read_text('utf-8'), 'take it off the list')

    def test_names_are_found_however_they_are_written(self):
        one = self.list['names']['makers'][0]
        for text in (one, one.upper(), f'a_{one.lower()}_thing', f'{one}2.json', f'({one})'):
            self.assertEqual(len(list(found(self.find, text, []))), 1, text)
            self.assertEqual(list(found(self.find, text, [text])), [], text)
        self.assertEqual(list(found(self.find, f'x{one}', [])), [])


if __name__ == '__main__':
    unittest.main()

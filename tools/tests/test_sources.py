"""The source archive holds every file that a build or a test reads.

Run from the repository root:
    python3 -m unittest discover -s tools/tests -v
"""
# SPDX-License-Identifier: GPL-3.0-or-later
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import unittest
import zipfile

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT/'tools'))
from sources import LEFT_OUT, sources  # noqa: E402

INCLUDE = re.compile(r'\binclude(?:_str|_bytes)?!\s*\(\s*(concat!\s*\((?P<parts>[^)]*)\)|"(?P<name>[^"]*)")')


def included(names, read):
    """Pairs of a Rust file and the pattern of what it compiles in."""
    for name in names:
        if name.endswith('.rs'):
            for found in INCLUDE.finditer(read(name)):
                if found['parts'] is None:
                    wanted = found['name']
                else:
                    # A macro puts a name together: any name may stand there.
                    parts = [part.strip() for part in found['parts'].split(',') if part.strip()]
                    wanted = ''.join(part[1:-1] if part[0] == '"' else '*' for part in parts)
                yield name, os.path.normpath(os.path.join(os.path.dirname(name), wanted))


def missing(names, have, read):
    """What the Rust files among names compile in that is not in have."""
    lost = []
    for name, wanted in included(names, read):
        pattern = re.compile('[^/]*'.join(map(re.escape, wanted.split('*'))))
        matches = [file for file in names if pattern.fullmatch(file)]
        if not matches or not set(matches) <= set(have):
            lost.append((name, wanted))
    return lost


class Sources(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.names = sources(ROOT)

    @staticmethod
    def read(name):
        return (ROOT/name).read_text(encoding='utf-8')

    def test_all_that_is_compiled_in_is_packaged(self):
        found = list(included(self.names, self.read))
        self.assertGreater(len(found), 100, 'the search finds what the program compiles in')
        self.assertEqual(missing(self.names, self.names, self.read), [])
        # The search itself notices a kind of file that is left out.
        for ending in ('.txt', '.script', '.tcpreset', '.json'):
            fewer = [name for name in self.names if not name.endswith(ending)]
            self.assertTrue(missing(self.names, fewer, self.read), ending)

    def test_nothing_tracked_is_left_out_but_what_is_named(self):
        if not (ROOT/'.git').exists():
            self.skipTest('no repository')
        tracked = subprocess.check_output(['git', 'ls-files', '-z'], cwd=ROOT).decode().split('\0')
        self.assertEqual(set(filter(None, tracked)) - set(self.names), set(LEFT_OUT))

    def test_the_packager_puts_every_source_into_both_archives(self):
        with tempfile.TemporaryDirectory() as tmp:
            tree = Path(tmp)/'TrackCraft'
            for name in self.names:
                (tree/name).parent.mkdir(parents=True, exist_ok=True)
                shutil.copy(ROOT/name, tree/name)
            # What a build leaves behind, and stand-ins for the two programs.
            made = tree/'skia-studio/target/release'
            for file in (made/'trackcraft-skia', made/'trackcraft-native',
                         made/'build/skia-bindings-0/out/skia/LICENSE_SKIA', tree/'take.wav'):
                file.parent.mkdir(parents=True, exist_ok=True)
                file.write_bytes(b'made')
                file.chmod(0o755)
            env = dict(os.environ, TRACKCRAFT_NATIVE=str(made/'trackcraft-native'))
            env.pop('TRACKCRAFT_SKIA', None)
            subprocess.run([sys.executable, 'package.py'], cwd=tree, env=env, check=True, capture_output=True)
            want = {'TrackCraft/'+name for name in self.names}
            added = {'LICENSE_SKIA', 'TrackCraft.html', 'trackcraft-native', 'trackcraft-skia'}
            for archive, more in [('source', set()), ('x86_64', added)]:
                with zipfile.ZipFile(tree/f'dist/TrackCraft-linux-{archive}.zip') as packed:
                    self.assertEqual(set(packed.namelist()), want | {'TrackCraft/'+name for name in more})
                    for name in self.names:
                        self.assertEqual(packed.read('TrackCraft/'+name), (ROOT/name).read_bytes(), name)


if __name__ == '__main__':
    unittest.main()

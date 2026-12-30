"""Which files belong in the source archive.

Everything that git tracks is a source, whatever its name ends in, apart from
what LEFT_OUT names. A list of endings would forget the next new one: a build
from the archive then fails on a text or a preset that nobody thought of.
"""
# SPDX-License-Identifier: GPL-3.0-or-later
import os
from pathlib import Path
import subprocess

# Tracked files that are not for the archive, by path, each with its reason.
# There are none.
LEFT_OUT = {}

# An unpacked archive has no git to ask. There, everything counts that is not
# made by a build, a run or this packager: the same as .gitignore says.
MADE_FOLDERS = {'.git', '.work', 'dist', 'target', '__pycache__'}
MADE_ENDINGS = ('.trackcraft', '.tcs', '.wav', '.log', '.pyc')
MADE_FILES = {'reference.html', 'trackcraft-clock.json', 'bridge/trackcraft-link',
              'tools/trackcraft-clap',
              # What the runnable bundle adds to the sources.
              'TrackCraft.html', 'LICENSE_SKIA', 'trackcraft-native', 'trackcraft-skia'}


def _git(root, *args):
    done = subprocess.run(['git', 'ls-files', '-z', *args], cwd=root, check=True, capture_output=True)
    return [name for name in os.fsdecode(done.stdout).split('\0') if name]


def _walked(root):
    for folder, inner, files in os.walk(root):
        inner[:] = [name for name in inner if name not in MADE_FOLDERS]
        for file in files:
            path = Path(folder, file)
            name = path.relative_to(root).as_posix()
            if not path.is_symlink() and not name.endswith(MADE_ENDINGS) and name not in MADE_FILES:
                yield name


def sources(root):
    """Paths of all sources below root, sorted, with / between folders."""
    root = Path(root)
    # Only a repository of its own: the archive may be unpacked inside another.
    names = _git(root) if (root/'.git').exists() else _walked(root)
    return sorted(set(names) - set(LEFT_OUT))


def forgotten(root):
    """New files that git neither tracks nor ignores, so the archive lacks them."""
    root = Path(root)
    return _git(root, '--others', '--exclude-standard') if (root/'.git').exists() else []

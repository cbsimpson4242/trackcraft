#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Fail if a commit has an author or committer address other than the project's.

    python3 tools/ci/commit_identity.py BASE HEAD

Checks every commit that HEAD has and BASE has not. A wrong address is not
printed, since the log of a check is public; the commit's hash is.
"""
import subprocess
import sys

ADDRESS = 'trackcraft@users.noreply.github.com'


def check(base, head, folder=None):
    """How many commits there are, and what is wrong with them."""
    log = subprocess.run(['git', 'log', '--no-mailmap', '--format=%H%x00%ae%x00%ce', f'{base}..{head}', '--'],
                         check=True, capture_output=True, text=True, cwd=folder).stdout
    commits = [line.split('\0') for line in log.splitlines()]
    return len(commits), [f'{commit} has another {who} address' for commit, author, committer in commits
                          for who, address in [('author', author), ('committer', committer)] if address != ADDRESS]


def main(argv):
    if len(argv) != 2:
        sys.exit(__doc__)
    count, wrong = check(*argv)
    print(f'{count} commits checked')
    for line in wrong:
        print('WRONG', line)
    if wrong:
        print(f'Every commit needs {ADDRESS} as author and committer (see CLAUDE.md)')
    return 1 if wrong else 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))

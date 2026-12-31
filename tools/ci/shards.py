#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Split a suite into shards by test-name filters. SUITE is classic or skia.

    TEST_PROGRAM --list | python3 tools/ci/shards.py SUITE check
    python3 tools/ci/shards.py SUITE names
    python3 tools/ci/shards.py SUITE arguments NAME
    TEST_PROGRAM --list | python3 tools/ci/shards.py SUITE total REPORT.json ...

The shards stand in classic_shards.json and skia_shards.json next to this file.
The last one has no filters: it takes what no other shard takes, so a new test
always runs. `check` applies the filters as the test program does and fails
unless every test falls into exactly one shard. `total` takes the reports that
retry_alone.py wrote, one for each shard, and fails unless they add up to the
unsplit suite. The gate runs the ignored tests of the Skia suite as well, so
there a shard that left one out has failed.
"""
import json
from pathlib import Path
import sys

FOLDER = Path(__file__).parent
# The suites, and whether their ignored tests have to run too.
SUITES = {'classic': False, 'skia': True}


def load(path):
    """Name, filters and exceptions of every shard."""
    shards, taken = [], []
    given = json.loads(Path(path).read_text())
    for n, shard in enumerate(given):
        filters, skip = shard.get('filters', []), list(shard.get('skip', []))
        if (n == len(given) - 1) != (not filters):
            raise ValueError('The last shard, and no other, has no filters')
        if not filters:
            skip += [f for f in taken if f not in skip]
        taken += filters
        shards.append((shard['name'], filters, skip))
    if len({s[0] for s in shards}) != len(shards):
        raise ValueError('Two shards have the same name')
    return shards


def arguments(shard):
    """What the test program is given to run this shard."""
    _, filters, skip = shard
    return filters + [a for s in skip for a in ('--skip', s)]


def takes(shard, test):
    """Whether the test program runs this test, given these arguments."""
    _, filters, skip = shard
    return (not filters or any(f in test for f in filters)) and not any(s in test for s in skip)


def listed(text):
    """Test names in the output of `--list`, which must agree with its count."""
    tests = [line[:-len(': test')] for line in text.splitlines() if line.endswith(': test')]
    count = [line for line in text.splitlines() if line.endswith(' benchmarks') and ' test' in line]
    if not tests or len(count) != 1 or int(count[0].split()[0]) != len(tests):
        raise ValueError('This is not the output of --list')
    if len(set(tests)) != len(tests):
        raise ValueError('Two tests have the same name')
    return tests


def check(shards, tests):
    """Count of each shard, and what is wrong with the split."""
    counts, wrong = {s[0]: 0 for s in shards}, []
    for test in tests:
        found = [s[0] for s in shards if takes(s, test)]
        for name in found:
            counts[name] += 1
        if len(found) != 1:
            wrong.append(f'{test} is in {" and ".join(found) or "no shard"}')
    wrong += [f'{name} has no tests' for name, n in counts.items() if not n]
    return counts, wrong


def total(shards, tests, reports, every=False):
    """Compare what the shards ran with the unsplit suite. With `every` no test
    may have been ignored."""
    counts, wrong = check(shards, tests)
    ran = {}
    for report in reports:
        if report['name'] in ran:
            wrong.append(f'{report["name"]} reported twice')
        c = report['counts'] or {}
        if every and c.get('ignored'):
            wrong.append(f'{report["name"]} left out {c["ignored"]} ignored tests')
        ran[report['name']] = sum(c.get(k, 0) for k in ('passed', 'failed', 'ignored', 'measured'))
    for name, n in counts.items():
        if ran.get(name) != n:
            wrong.append(f'{name} should run {n} tests and ran {ran.get(name, "nothing")}')
    wrong += [f'{name} is not a shard' for name in ran if name not in counts]
    if sum(ran.values()) != len(tests):
        wrong.append(f'The shards ran {sum(ran.values())} tests of {len(tests)}')
    return ran, wrong


def show(counts, wrong, whole):
    for name, n in counts.items():
        print(f'{n:6} {name}')
    print(f'{sum(counts.values()):6} in all shards, {whole} in the unsplit suite')
    for line in wrong[:50]:
        print('WRONG', line)
    return 1 if wrong else 0


def main(argv):
    if not argv or argv[0] not in SUITES:
        sys.exit(__doc__)
    suite, argv = argv[0], argv[1:]
    shards = load(FOLDER / f'{suite}_shards.json')
    if argv == ['names']:
        print(json.dumps([s[0] for s in shards]))
        return 0
    if argv == ['check']:
        tests = listed(sys.stdin.read())
        return show(*check(shards, tests), len(tests))
    if argv[:1] == ['total']:
        tests = listed(sys.stdin.read())
        reports = [json.loads(Path(p).read_text()) for p in argv[1:]]
        return show(*total(shards, tests, reports, SUITES[suite]), len(tests))
    if argv[:1] == ['arguments'] and len(argv) == 2:
        for shard in shards:
            if shard[0] == argv[1]:
                print('\n'.join(arguments(shard)))
                return 0
    sys.exit(__doc__)


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))

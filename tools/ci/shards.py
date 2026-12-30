#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Split the tests of one crate into parts that together run each test once.

  shards.py names                        the parts, as a JSON list
  shards.py args PART                    test options that choose one part
  shards.py check [--write PLAN] -- cargo test ...
                                         ask the test program itself what each
                                         part would run, and fail unless every
                                         test is in exactly one part
  shards.py count PLAN PART REPORT       fail unless a part ran what it lists
  shards.py total PLAN REPORT...         fail unless the parts add up to all

A part takes the tests whose names contain one of its words, less those that an
earlier part has taken. The last part takes everything that is left, so a new
test is always in one of them; `check` proves it on the built program. REPORT is
what tools/ci/retry_alone.py writes, named after its part (PART.json).
"""
import argparse
from collections import Counter
import json
from pathlib import Path
import subprocess
import sys

# In this order. Chosen so that the parts take about the same time.
PARTS = {
    'plugins': ['audio::plugins::'],
    'devices': ['audio::sound::', 'audio::instruments::', 'audio::modular::'],
    'engine': ['audio::'],
    'rest': [],
}


def options(part, parts=PARTS):
    """Filters and skips that choose one part in the test program."""
    names = list(parts)
    if parts[names[-1]] or not all(parts[n] for n in names[:-1]):
        raise ValueError('Only the last part takes what is left')
    out = list(parts[part])
    for earlier in names[:names.index(part)]:
        for word in parts[earlier]:
            out += ['--skip', word]
    return out


def listed(command, extra=()):
    """The tests that the program lists, ignored ones included."""
    if '--' in command:
        raise ValueError('Give the cargo test command without test options')
    text = subprocess.run([*command, '--', '--list', '--format', 'terse', *extra],
                          stdout=subprocess.PIPE, check=True, text=True).stdout
    return [line[:-len(': test')] for line in text.splitlines() if line.endswith(': test')]


def compare(whole, split):
    """What is wrong with a split: tests in no part, in several, or empty parts."""
    problems = []
    if not whole:
        problems.append('the test program lists no tests')
    want, got = Counter(whole), Counter()
    for part, tests in split.items():
        got.update(tests)
        if not tests:
            problems.append(f'part {part} is empty')
    for name in sorted((want - got).keys()):
        problems.append(f'in no part: {name}')
    for name in sorted((got - want).keys()):
        problems.append(f'in more than one part, or unknown: {name}')
    return problems


def total(plan, reports):
    """What is wrong with the counts of all parts together."""
    problems = [f'no report of part {part}' for part in plan['parts'] if part not in reports]
    problems += [f'unknown part {part}' for part in reports if part not in plan['parts']]
    ran = 0
    for part, report in reports.items():
        count = report['passed'] + report['failed'] + report['ignored']
        ran += count
        if part in plan['parts'] and count != plan['parts'][part]:
            problems.append(f'part {part} counted {count} tests, but lists {plan["parts"][part]}')
    if ran != plan['all']:
        problems.append(f'the parts counted {ran} tests, but the whole suite has {plan["all"]}')
    return problems


def finish(problems, good):
    for problem in problems:
        print('PROBLEM: ' + problem)
    print('FAIL' if problems else 'PASS: ' + good)
    return 1 if problems else 0


def main(argv=None):
    argv = list(sys.argv[1:] if argv is None else argv)
    command = []
    if '--' in argv:
        at = argv.index('--')
        argv, command = argv[:at], argv[at + 1:]
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    sub = parser.add_subparsers(dest='action', required=True)
    sub.add_parser('names')
    sub.add_parser('args').add_argument('part', choices=PARTS)
    sub.add_parser('check').add_argument('--write', type=Path)
    count = sub.add_parser('count')
    count.add_argument('plan', type=Path)
    count.add_argument('part', choices=PARTS)
    count.add_argument('report', type=Path)
    every = sub.add_parser('total')
    every.add_argument('plan', type=Path)
    every.add_argument('reports', type=Path, nargs='*')
    args = parser.parse_args(argv)
    if args.action == 'names':
        print(json.dumps(list(PARTS)))
        return 0
    if args.action == 'args':
        print(' '.join(options(args.part)))
        return 0
    if args.action == 'check':
        if not command:
            parser.error('give the cargo test command after --')
        whole = listed(command)
        split = {part: listed(command, options(part)) for part in PARTS}
        plan = dict(all=len(whole), parts={part: len(tests) for part, tests in split.items()})
        for part, tests in split.items():
            print(f'{part}: {len(tests)} tests')
        print(f'sum: {sum(plan["parts"].values())}, whole suite: {plan["all"]}')
        if args.write:
            args.write.write_text(json.dumps(plan) + '\n')
        return finish(compare(whole, split), 'every test is in exactly one part')
    plan = json.loads(args.plan.read_text())
    if args.action == 'count':
        only = dict(all=plan['parts'][args.part], parts={args.part: plan['parts'][args.part]})
        return finish(total(only, {args.part: json.loads(args.report.read_text())}),
                      f'part {args.part} counted the {only["all"]} tests it lists')
    reports = {path.stem: json.loads(path.read_text()) for path in args.reports}
    for part, report in reports.items():
        print(f'{part}: {report["passed"]} passed, {report["failed"]} failed at first, '
              f'{report["ignored"]} ignored')
    return finish(total(plan, reports), f'the parts counted all {plan["all"]} tests')


if __name__ == '__main__':
    sys.exit(main())

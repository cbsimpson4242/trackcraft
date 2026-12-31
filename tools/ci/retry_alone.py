#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Run a Rust test suite, then run every test that failed alone, three times.

    python3 tools/ci/retry_alone.py [options] -- PROGRAM ... -- TEST ARGUMENTS ...

PROGRAM is either `cargo test ...` or a test program that cargo has built, for
example:

    python3 tools/ci/retry_alone.py -- cargo test --locked -- --test-threads=2
    python3 tools/ci/retry_alone.py -- path/to/test-program -- --test-threads=2

A few tests measure wall-clock time and fail now and then on a busy machine.
The run passes if everything passed, or if each failed test then passes all
three times when nothing else runs. It prints which tests needed that.

Everything else is a failure: a build error, a test program that stops before
its last line, a list of failures that does not agree with the counts, a run
from which tests are missing, or more failures than a busy machine explains.
No test is skipped and no limit is changed.

A test that cannot do its work here, since a tool is missing, says so in a line
with `SKIPPED:` or `NOT RUN:` and passes. The end of the run names those lines.
At the end it says how much memory the suite took at most. A suite that takes
nearly all of the machine is ended and has failed.
"""
import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import sys

import memory

RUNS = 3
START = re.compile(r'running (\d+) tests?$')
RESULT = re.compile(r'test result: (ok|FAILED)\. (\d+) passed; (\d+) failed; '
                    r'(\d+) ignored; (\d+) measured; (\d+) filtered out')
# cargo names each test program before it starts it.
PROGRAM = re.compile(r'\s+(?:Running (?:unittests )?\S.*\(.+\)|Doc-tests \S+)$')
# What a test says that has not tested anything, or not all.
IDLE = re.compile(r'\b(?:SKIPPED|Skipped|NOT RUN): .*')
COUNTS = ('passed', 'failed', 'ignored', 'measured', 'filtered')


class Broken(Exception):
    """The output does not say reliably what passed and what failed."""


def sections(lines):
    """The output of each test program of a run."""
    parts = [('', [])]
    for line in lines:
        if PROGRAM.match(line):
            parts.append((line.strip(), []))
        else:
            parts[-1][1].append(line)
    named = parts[1:]
    return named if named else parts


def read_section(name, lines):
    """Counts and failed tests of one test program.

    Tests start programs of their own that print lines like these, so the first
    start line and the last result are the ones that count, and they must agree.
    """
    name = name or 'the test program'
    starts = [int(m[1]) for m in map(START.match, lines) if m]
    ends = [(n, m) for n, m in enumerate(map(RESULT.match, lines)) if m]
    if not starts or not ends:
        raise Broken(f'{name} ended without a result')
    at, last = ends[-1]
    counts = dict(zip(COUNTS, map(int, last.groups()[1:])))
    seen = sum(counts[k] for k in COUNTS[:4])
    if seen != starts[0]:
        raise Broken(f'{name} started {starts[0]} tests and has results for {seen}')
    failed = []
    if counts['failed']:
        heads = [n for n in range(at) if lines[n] == 'failures:']
        if heads:
            for line in lines[heads[-1] + 1:at]:
                if line.startswith('    ') and line.strip():
                    failed.append(line.strip())
    if len(failed) != counts['failed'] or (last[1] == 'ok') != (not failed):
        raise Broken(f'{name} counts {counts["failed"]} failures and names {len(failed)}')
    return counts, failed


def read_output(text):
    """Counts and failed tests of a whole run, or Broken."""
    total, failed = dict.fromkeys(COUNTS, 0), []
    for name, lines in sections(text.splitlines()):
        counts, names = read_section(name, lines)
        for key in COUNTS:
            total[key] += counts[key]
        failed += [n for n in names if n not in failed]
    return total, failed


def idle(text):
    """What tests say that they left out, each once and in order."""
    return list(dict.fromkeys(m[0].strip() for m in IDLE.finditer(text)))


def is_cargo(program):
    return Path(program[0]).name == 'cargo'


def command(program, arguments):
    """The command of a run. Every test program runs even if an earlier one fails."""
    if not is_cargo(program):
        return program + arguments
    extra = [] if '--no-fail-fast' in program else ['--no-fail-fast']
    return program + extra + ['--'] + arguments


def alone(arguments, test):
    """The test arguments that run one test by itself, as the first run ran it."""
    kept = [a for a in arguments if a in ('--include-ignored', '--ignored', '--nocapture')]
    return kept + ['--test-threads=1', '--exact', test]


def run(line, seen=None):
    """Run a command, show what it prints as it comes, and keep it.

    What it took goes into the list `seen`.
    """
    print('+', ' '.join(line), flush=True)
    child = subprocess.Popen(line, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    kept = []
    with memory.Watch(child.pid) as watch:
        for part in child.stdout:
            sys.stdout.buffer.write(part)
            sys.stdout.buffer.flush()
            kept.append(part)
        code = child.wait()
    if watch.ended:
        print(watch, flush=True)
    if seen is not None:
        seen.append(watch)
    return code, b''.join(kept).decode(errors='replace')


def passes_alone(program, arguments, test, runner=run):
    """How many of the runs of this test alone passed."""
    good = 0
    for _ in range(RUNS):
        code, text = runner(command(program, alone(arguments, test)))
        try:
            counts, failed = read_output(text)
        except Broken as why:
            print('BROKEN', why, flush=True)
            continue
        good += code == 0 and not failed and counts['passed'] == 1 and not counts['ignored']
    return good


def check(program, arguments, whole=False, most=25, runner=run):
    """Run a suite. Returns whether it passes and a report of what happened."""
    report = dict(passed=False, counts=None, alone={}, why='', idle=[])
    code, text = runner(command(program, arguments))
    report['idle'] = idle(text)
    try:
        counts, failed = read_output(text)
    except Broken as why:
        report['why'] = str(why)
        return report
    report['counts'] = counts
    if whole and counts['filtered']:
        report['why'] = f'{counts["filtered"]} tests were left out of a run of the whole suite'
    elif not counts['passed']:
        report['why'] = 'no test passed'
    elif (code == 0) != (not failed):
        report['why'] = f'exit status {code} with {len(failed)} failed tests'
    elif len(failed) > most:
        report['why'] = f'{len(failed)} tests failed, more than the {most} that are run again'
    else:
        for test in failed:
            report['alone'][test] = passes_alone(program, arguments, test, runner)
        bad = [t for t, good in report['alone'].items() if good < RUNS]
        report['passed'] = not bad
        if bad:
            report['why'] = f'{len(bad)} tests also fail alone'
    return report


def tell(report, name, file=sys.stdout):
    """Say in a few lines what happened."""
    counts = report['counts']
    print(f'### {name}: {"passed" if report["passed"] else "FAILED"}\n', file=file)
    if counts:
        print(', '.join(f'{counts[k]} {k}' for k in COUNTS if counts[k] or k in COUNTS[:3]) + '\n', file=file)
    if report['why']:
        print(report['why'] + '\n', file=file)
    if report.get('memory'):
        print(report['memory'] + '\n', file=file)
    for said in report['idle']:
        print(f'- {said}', file=file)
    for test, good in report['alone'].items():
        print(f'- `{test}` failed in the suite and passed {good} of {RUNS} runs alone', file=file)


def main(argv):
    if argv.count('--') < 2:
        sys.exit(__doc__)
    first = argv.index('--')
    second = argv.index('--', first + 1)
    program, arguments = argv[first + 1:second], argv[second + 1:]
    options = argparse.ArgumentParser(description='Run failed tests again, alone.')
    options.add_argument('--name', default='Test suite', help='what to call the run')
    options.add_argument('--report', help='write counts and reruns to this JSON file')
    options.add_argument('--whole', action='store_true', help='fail if any test is filtered out')
    options.add_argument('--most', type=int, default=25, help='run at most this many tests again')
    given = options.parse_args(argv[:first])
    if not program:
        sys.exit(__doc__)
    seen = []
    report = check(program, arguments, given.whole, given.most, lambda line: run(line, seen))
    # Tests that run alone take less than all of them did.
    report['memory'] = str(max(seen, key=lambda w: (w.ended, w.most)))
    print()
    tell(report, given.name)
    if os.environ.get('GITHUB_STEP_SUMMARY'):
        with open(os.environ['GITHUB_STEP_SUMMARY'], 'a') as summary:
            tell(report, given.name, summary)
    if os.environ.get('GITHUB_ACTIONS'):
        for test, good in report['alone'].items():
            kind = 'warning' if good == RUNS else 'error'
            print(f'::{kind} title={given.name}::{test} passed {good} of {RUNS} runs alone')
        if report['why']:
            print(f'::error title={given.name}::{report["why"]}')
    if given.report:
        Path(given.report).write_text(json.dumps(dict(report, name=given.name), indent=1) + '\n')
    return 0 if report['passed'] else 1


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))

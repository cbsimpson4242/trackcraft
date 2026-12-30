#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Run a cargo test command and try each failed test again by itself.

Usage: retry_alone.py [options] -- cargo test ... -- [test options and filters]

A few tests measure wall-clock time and fail now and then on a busy machine. When
the command fails, every test it names as failed is run alone, three times in a
row. The script succeeds only if each of them passes every time. Whatever else
goes wrong (a build error, a crash, a run without results, a failure that
cannot be tied to a named test) is a failure that is not tried again. No test
is ever skipped, and a test that needed another try is always printed.
"""
import argparse
from dataclasses import dataclass, field
import json
import os
from pathlib import Path
import re
import shlex
import signal
import subprocess
import sys
import threading

RESULT = re.compile(
    r'^test result: (ok|FAILED)\. (\d+) passed; (\d+) failed; (\d+) ignored; '
    r'(\d+) measured; (\d+) filtered out')
PROGRAM = re.compile(r'^\s+(?:Running \S.* \(.+\)|Doc-tests \S+)$')
COLOUR = re.compile(r'\x1b\[[0-9;]*m')
# Options of the test program that say how a test runs, not which ones do.
KEPT = {'--include-ignored', '--ignored', '--nocapture', '--no-capture', '--show-output'}
WITH_VALUE = {'--test-threads', '--skip', '--color', '--format', '--logfile', '--shuffle-seed'}


@dataclass
class Outcome:
    """What the printed output of one cargo test run says."""
    passed: int = 0
    failed: int = 0
    ignored: int = 0
    filtered: int = 0
    failures: list = field(default_factory=list)
    problems: list = field(default_factory=list)

    @property
    def ran(self):
        return self.passed + self.failed


def named_before(lines, end):
    """The test names listed under the last `failures:` before line `end`."""
    names = []
    n = end - 1
    while n >= 0 and not lines[n].strip():
        n -= 1
    while n >= 0 and lines[n].startswith('    ') and lines[n].strip():
        names.append(lines[n].strip())
        n -= 1
    if n < 0 or lines[n].strip() != 'failures:':
        return []
    return names[::-1]


def read(text, code):
    """Read a run's output and its exit code. Anything unexplained is a problem."""
    out = Outcome()
    lines = COLOUR.sub('', text).splitlines()
    programs = []
    for n, line in enumerate(lines):
        if PROGRAM.match(line):
            programs.append([line.strip(), None])
        elif 'process didn\'t exit successfully' in line:
            out.problems.append(line.strip())
        elif programs and RESULT.match(line):
            # Some tests start the test program again as a helper, which prints a
            # result of its own. The program's own result is the last one.
            programs[-1][1] = n
    for program, n in programs:
        if n is None:
            out.problems.append('no result from: ' + program)
            continue
        match = RESULT.match(lines[n])
        passed, failed, ignored, _, filtered = map(int, match.groups()[1:])
        out.passed += passed
        out.failed += failed
        out.ignored += ignored
        out.filtered += filtered
        if match[1] == 'FAILED':
            names = named_before(lines, n)
            if not failed or len(names) != failed:
                out.problems.append(f'{failed} tests failed, but the list names {len(names)}')
            out.failures += [name for name in names if name not in out.failures]
        elif failed:
            out.problems.append('a result says ok and counts failures')
    if not programs:
        out.problems.append('no test program was started')
    if code and not out.failures:
        out.problems.append(f'the command ended with code {code} and named no failed test')
    if not code and out.failures:
        out.problems.append('tests failed, but the command reported success')
    return out


def split(command):
    """The part of the command before the second `--`, and the test options."""
    if '--' in command:
        at = command.index('--')
        cargo, options = command[:at], command[at + 1:]
    else:
        cargo, options = list(command), []
    if 'test' not in cargo:
        raise ValueError('Give a cargo test command')
    # Without this, cargo stops at the first test program that has a failure,
    # and the tests of the later ones would never run.
    if '--no-fail-fast' not in cargo:
        cargo.append('--no-fail-fast')
    return cargo, options


def alone(command, name):
    """The command that runs one test and nothing else."""
    cargo, options = split(command)
    kept, skip = [], False
    for option in options:
        if skip:
            skip = False
        elif option in WITH_VALUE:
            skip = True
        elif option in KEPT:
            kept.append(option)
    return cargo + ['--', name, '--exact', '--test-threads=1'] + kept


def execute(command, limit=None):
    """Run a command, print its output as it comes and also return it."""
    print('+ ' + shlex.join(command), flush=True)
    child = subprocess.Popen(command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                             start_new_session=True)
    late = []
    if limit:
        def stop():
            late.append(True)
            try:
                os.killpg(child.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
        timer = threading.Timer(limit, stop)
        timer.start()
    parts = []
    with child.stdout:
        for line in child.stdout:
            parts.append(line)
            sys.stdout.buffer.write(line)
            sys.stdout.buffer.flush()
    code = child.wait()
    if limit:
        timer.cancel()
    if late:
        parts.append(f'\nstopped after {limit} seconds\n'.encode())
        code = code or 1
    return code, b''.join(parts).decode('utf-8', 'replace')


def passes_alone(code, text):
    """Whether a run of one test ran that test, and only passes came out."""
    out = read(text, code)
    return code == 0 and not out.problems and not out.failed and out.passed > 0


def check(command, times=3, limit=1800, run=execute):
    """Run the command and the reruns. Returns success and a report."""
    cargo, options = split(command)
    code, text = run(cargo + ['--'] + options)
    out = read(text, code)
    report = dict(passed=out.passed, failed=out.failed, ignored=out.ignored,
                  filtered=out.filtered, problems=out.problems, retried={})
    for name in out.failures:
        tries = []
        for n in range(times):
            print(f'\nAlone, {n + 1} of {times}: {name}', flush=True)
            tries.append(passes_alone(*run(alone(command, name), limit)))
            if not tries[-1]:
                break
        report['retried'][name] = tries
    report['ok'] = not out.problems and all(
        len(tries) == times and all(tries) for tries in report['retried'].values())
    return report['ok'], report


def summary(report, times):
    lines = ['{passed} passed, {failed} failed, {ignored} ignored, {filtered} filtered out'
             .format(**report)]
    for problem in report['problems']:
        lines.append('PROBLEM (not tried again): ' + problem)
    for name, tries in report['retried'].items():
        if len(tries) == times and all(tries):
            lines.append(f'NEEDED ANOTHER TRY, then passed alone {times} times: {name}')
        else:
            lines.append(f'FAILED ALONE at try {len(tries)} of {times}: {name}')
    if not report['retried'] and not report['problems']:
        lines.append('No test needed another try')
    lines.append('PASS' if report['ok'] else 'FAIL')
    return lines


def main(argv=None):
    argv = list(sys.argv[1:] if argv is None else argv)
    if '--' not in argv:
        raise SystemExit('Give the command after --')
    at = argv.index('--')
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument('--times', type=int, default=3, help='passes a failed test needs')
    parser.add_argument('--limit', type=int, default=1800, help='seconds for one rerun')
    parser.add_argument('--report', type=Path, help='write the counts to this file as JSON')
    parser.add_argument('--title', default='Tests', help='heading in the run summary')
    args = parser.parse_args(argv[:at])
    if args.times < 1 or not argv[at + 1:]:
        parser.error('give a command and at least one try')
    ok, report = check(argv[at + 1:], args.times, args.limit)
    lines = summary(report, args.times)
    print('\n' + '\n'.join(lines), flush=True)
    if args.report:
        args.report.write_text(json.dumps(report, indent=1) + '\n')
    page = os.environ.get('GITHUB_STEP_SUMMARY')
    if page:
        with open(page, 'a') as f:
            f.write(f'### {args.title}\n\n' + ''.join(f'- {line}\n' for line in lines) + '\n')
    return 0 if ok else 1


if __name__ == '__main__':
    sys.exit(main())

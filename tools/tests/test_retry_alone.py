# SPDX-License-Identifier: GPL-3.0-or-later
"""Tests for tools/ci/retry_alone.py, with a small stand-in for cargo."""
import contextlib
import io
import json
import os
from pathlib import Path
import sys
import tempfile
import textwrap
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'ci'))
import retry_alone  # noqa: E402

# Prints what cargo and the test program print. PLAN gives, for every test, the
# results of its first, second, ... run; the last one is used from then on.
STAND_IN = '''
import json, os, sys
from pathlib import Path
args = sys.argv[1:]
state = Path(os.environ['STATE'])
seen = json.loads(state.read_text()) if state.exists() else {'runs': [], 'count': {}}
seen['runs'].append(args)
at = args.index('--')
wanted = args[at + 2:] if args[at + 1] == '--none' else args[at + 1:]
exact = '--exact' in wanted
plan = json.loads(os.environ['PLAN'])
bad = False
if plan.get('build'):
    print('error: could not compile `thing` (bin "thing" test) due to 1 previous error')
    sys.exit(101)
for program, tests in plan['programs'].items():
    print(f'     Running unittests src/{program}.rs (target/debug/deps/{program}-0123)')
    chosen = [n for n in tests if not exact or n == wanted[0]]
    print(f'\\nrunning {len(chosen)} tests')
    failures = []
    for name in chosen:
        n = seen['count'].get(name, 0)
        seen['count'][name] = n + 1
        result = tests[name][min(n, len(tests[name]) - 1)]
        if result == 'crash':
            state.write_text(json.dumps(seen))
            print(f"error: test failed, to rerun pass `--bin {program}`\\n\\nCaused by:\\n"
                  "  process didn't exit successfully: `x` (signal: 11, SIGSEGV)")
            sys.exit(101)
        print(f'test {name} ... {result}')
        if result == 'FAILED':
            failures.append(name)
    if failures:
        bad = True
        print('\\nfailures:\\n')
        for name in failures:
            print(f"---- {name} stdout ----\\nthread '{name}' panicked at x.rs:1:1:\\n    too slow\\n")
        print('\\nfailures:')
        for name in failures[plan.get('hide', 0):]:
            print('    ' + name)
    print(f"\\ntest result: {'FAILED' if failures else 'ok'}. {len(chosen) - len(failures)} passed; "
          f"{len(failures)} failed; 0 ignored; 0 measured; {len(tests) - len(chosen)} filtered out; "
          "finished in 0.01s\\n")
state.write_text(json.dumps(seen))
if bad:
    print('error: 1 target failed:\\n    `--bin thing`')
sys.exit(101 if bad else 0)
'''


class RetryAloneTest(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        (self.root / 'cargo.py').write_text(textwrap.dedent(STAND_IN))

    def run_plan(self, plan, options=('--test-threads=2',)):
        """Run the script on a plan. Returns its exit code, output, report and the commands."""
        state, report = self.root / 'state.json', self.root / 'report.json'
        for file in (state, report):
            file.unlink(missing_ok=True)
        os.environ.update(PLAN=json.dumps(plan), STATE=str(state))
        self.addCleanup(os.environ.pop, 'PLAN', None)
        self.addCleanup(os.environ.pop, 'STATE', None)
        page = os.environ.pop('GITHUB_STEP_SUMMARY', None)
        if page:
            self.addCleanup(os.environ.__setitem__, 'GITHUB_STEP_SUMMARY', page)
        real = open(self.root / 'out.txt', 'w+')
        self.addCleanup(real.close)
        with contextlib.redirect_stdout(io.TextIOWrapper(real.buffer, write_through=True)) as out:
            code = retry_alone.main(['--report', str(report), '--', sys.executable,
                                     str(self.root / 'cargo.py'), 'test', '--', *options])
            out.flush()
            out.detach()
        runs = json.loads(state.read_text())['runs'] if state.exists() else []
        return code, (self.root / 'out.txt').read_text(), json.loads(report.read_text()), runs

    def test_a_clean_run_passes_without_reruns(self):
        code, text, report, runs = self.run_plan({'programs': {'a': {'one': ['ok'], 'two': ['ok']}}})
        self.assertEqual(code, 0)
        self.assertEqual((report['passed'], report['failed'], report['retried']), (2, 0, {}))
        self.assertEqual(len(runs), 1)
        self.assertIn('No test needed another try', text)

    def test_a_test_that_passes_alone_three_times_is_accepted_and_named(self):
        code, text, report, runs = self.run_plan(
            {'programs': {'a': {'x::slow': ['FAILED', 'ok'], 'x::slow_too': ['ok']}}},
            ['x::', '--skip', 'y::', '--test-threads=2', '--include-ignored', '--nocapture'])
        self.assertEqual(code, 0)
        self.assertEqual(report['retried'], {'x::slow': [True] * 3})
        self.assertIn('NEEDED ANOTHER TRY, then passed alone 3 times: x::slow\n', text)
        self.assertEqual(len(runs), 4)
        for run in runs[1:]:
            self.assertEqual(run[run.index('--') + 1:],
                             ['x::slow', '--exact', '--test-threads=1', '--include-ignored', '--nocapture'])

    def test_a_test_that_fails_once_alone_fails_the_run(self):
        for results in (['FAILED'], ['FAILED', 'ok', 'FAILED'], ['FAILED', 'ok', 'ok', 'FAILED']):
            code, text, report, _ = self.run_plan(
                {'programs': {'a': {'bad': results, 'late': ['FAILED', 'ok']}}})
            self.assertEqual(code, 1, results)
            self.assertFalse(report['ok'])
            self.assertIn(f'FAILED ALONE at try {max(1, len(results) - 1)} of 3: bad', text)
            self.assertIn('NEEDED ANOTHER TRY, then passed alone 3 times: late', text)

    def test_failures_in_every_test_program_are_tried_again(self):
        code, _, report, runs = self.run_plan(
            {'programs': {'a': {'one': ['FAILED', 'ok']}, 'b': {'two': ['FAILED', 'ok']}}})
        self.assertEqual(code, 0)
        self.assertEqual(set(report['retried']), {'one', 'two'})
        self.assertTrue(all('--no-fail-fast' in run for run in runs))

    def test_a_build_error_is_not_tried_again(self):
        code, text, report, runs = self.run_plan({'build': True, 'programs': {}})
        self.assertEqual(code, 1)
        self.assertIn('no test program was started', text)
        self.assertEqual(report['retried'], {})

    def test_a_crash_fails_even_when_other_failures_pass_alone(self):
        code, text, _, _ = self.run_plan(
            {'programs': {'a': {'one': ['FAILED', 'ok']}, 'b': {'two': ['crash']}}})
        self.assertEqual(code, 1)
        self.assertIn('no result from: Running unittests src/b.rs', text)

    def test_a_crash_while_a_test_runs_alone_fails(self):
        code, _, report, _ = self.run_plan({'programs': {'a': {'one': ['FAILED', 'ok', 'crash']}}})
        self.assertEqual(code, 1)
        self.assertEqual(report['retried'], {'one': [True, False]})

    def test_failures_that_are_not_all_named_fail(self):
        code, text, _, _ = self.run_plan(
            {'hide': 1, 'programs': {'a': {'one': ['FAILED', 'ok'], 'two': ['FAILED', 'ok']}}})
        self.assertEqual(code, 1)
        self.assertIn('2 tests failed, but the list names 1', text)

    def test_a_rerun_that_finds_no_test_is_no_pass(self):
        text = ('     Running unittests src/a.rs (target/debug/deps/a-0)\n\nrunning 0 tests\n\n'
                'test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 9 filtered out; finished in 0.00s\n')
        self.assertFalse(retry_alone.passes_alone(0, text))
        self.assertTrue(retry_alone.passes_alone(0, text.replace('0 passed', '1 passed')))
        self.assertFalse(retry_alone.passes_alone(101, text.replace('0 passed', '1 passed')))

    def test_the_result_of_a_helper_process_is_not_counted(self):
        text = ('     Running unittests src/a.rs (target/debug/deps/a-0)\n\nrunning 3 tests\n'
                'test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 2 filtered out; finished in 1.00s\n'
                '\nfailures:\n    slow\n\n'
                'test result: FAILED. 2 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.00s\n')
        out = retry_alone.read(text, 101)
        self.assertEqual((out.passed, out.failed, out.filtered), (2, 1, 0))
        self.assertEqual((out.failures, out.problems), (['slow'], []))

    def test_a_rerun_that_hangs_is_stopped_and_fails(self):
        with contextlib.redirect_stdout(io.TextIOWrapper(io.BytesIO(), write_through=True)):
            code, text = retry_alone.execute([sys.executable, '-c', 'import time; time.sleep(60)'], .5)
        self.assertNotEqual(code, 0)
        self.assertIn('stopped after', text)


if __name__ == '__main__':
    unittest.main()

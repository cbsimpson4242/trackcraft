# SPDX-License-Identifier: GPL-3.0-or-later
"""Tests for the scripts of the merge gate."""
import io
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import unittest
from contextlib import redirect_stdout

CI = Path(__file__).resolve().parents[1] / 'ci'
sys.path.insert(0, str(CI))
import commit_identity  # noqa: E402
import memory  # noqa: E402
import retry_alone  # noqa: E402
import shards  # noqa: E402


def output(passed=0, failed=(), ignored=0, filtered=0, before=''):
    """What a test program prints."""
    n = passed + len(failed) + ignored
    lines = [f'running {n} test' + 's' * (n != 1), before]
    if failed:
        lines += ['', 'failures:', '', '---- a stdout ----', 'text', '', 'failures:']
        lines += ['    ' + f for f in failed] + ['']
    lines += ['', f'test result: {"FAILED" if failed else "ok"}. {passed} passed; {len(failed)} failed; '
              f'{ignored} ignored; 0 measured; {filtered} filtered out; finished in 0.01s', '']
    return '\n'.join(lines)


class Suite:
    """Stands for a suite: the first run fails some tests, later ones run one."""
    def __init__(self, first, code, alone=lambda test, n: True):
        self.first, self.code, self.alone, self.lines, self.seen = first, code, alone, [], {}

    def __call__(self, line):
        self.lines.append(line)
        if len(self.lines) == 1:
            return self.code, self.first
        test = line[-1]
        self.seen[test] = self.seen.get(test, 0) + 1
        if self.alone(test, self.seen[test]):
            return 0, output(1, filtered=9)
        return 101, output(0, [test], filtered=9)


def check(suite, program=('cargo', 'test'), arguments=('--test-threads=2',), **options):
    with redirect_stdout(io.StringIO()):
        return retry_alone.check(list(program), list(arguments), runner=suite, **options)


class RetryAlone(unittest.TestCase):
    def test_a_clean_run_is_not_repeated(self):
        suite = Suite(output(3, ignored=1), 0)
        report = check(suite)
        self.assertTrue(report['passed'])
        self.assertEqual(report['counts'], dict(passed=3, failed=0, ignored=1, measured=0, filtered=0))
        self.assertEqual(suite.lines, [['cargo', 'test', '--no-fail-fast', '--', '--test-threads=2']])

    def test_each_failed_test_runs_alone_three_times(self):
        suite = Suite(output(3, ['a::b', 'c']), 101)
        report = check(suite, arguments=['--include-ignored', '--nocapture', '--test-threads=2', 'a', '--skip', 'd'])
        self.assertTrue(report['passed'])
        self.assertEqual(report['alone'], {'a::b': 3, 'c': 3})
        self.assertEqual(len(suite.lines), 7)
        self.assertEqual(suite.lines[1], ['cargo', 'test', '--no-fail-fast', '--', '--include-ignored',
                                          '--nocapture', '--test-threads=1', '--exact', 'a::b'])

    def test_what_tests_left_out_is_named_once(self):
        said = ('test a::b ... SKIPPED: no encoder\nok\nNOT RUN: the real-time part of c.\n'
                'test a::d ... SKIPPED: no encoder\nok\nNothing was SKIPPED here')
        report = check(Suite(output(3, before=said), 0))
        self.assertTrue(report['passed'])
        self.assertEqual(report['idle'], ['SKIPPED: no encoder', 'NOT RUN: the real-time part of c.'])
        lines = io.StringIO()
        retry_alone.tell(report, 'Suite', lines)
        self.assertIn('- SKIPPED: no encoder', lines.getvalue())

    def test_one_failure_alone_is_enough_to_fail(self):
        report = check(Suite(output(3, ['a', 'b']), 101, lambda test, n: test == 'a' or n != 2))
        self.assertFalse(report['passed'])
        self.assertEqual(report['alone'], {'a': 3, 'b': 2})

    def test_a_test_that_does_not_run_alone_has_not_passed(self):
        class Nothing(Suite):
            def __call__(self, line):
                super().__call__(line)
                return (101, self.first) if len(self.lines) == 1 else (0, output(0, filtered=9))
        self.assertFalse(check(Nothing(output(3, ['a']), 101))['passed'])

    def test_a_run_without_a_reliable_result_fails(self):
        good = output(3)
        inner = output(1)
        for name, code, text in [
            ('build error', 101, 'error: could not compile'),
            ('stopped early', 134, 'running 9 tests\ntest a ... ok\n'),
            ('stopped after a test program of its own', 134, 'running 9 tests\n' + inner),
            ('exit status without failures', 101, good),
            ('failures without exit status', 0, output(3, ['a'])),
            ('names missing', 101, output(3, ['a']).replace('    a\n', '')),
            ('nothing ran', 0, output(0, filtered=4)),
            ('second program stopped', 101, '     Running unittests src/lib.rs (target/a)\n' + output(3, ['a'])
             + '     Running tests/cli.rs (target/b)\nrunning 2 tests\n'),
        ]:
            with self.subTest(name):
                suite = Suite(text, code)
                report = check(suite)
                self.assertFalse(report['passed'])
                self.assertTrue(report['why'])
                self.assertEqual(len(suite.lines), 1)

    def test_output_of_programs_that_tests_start_does_not_count(self):
        inner = output(0, ['inner']) + output(1)
        counts, failed = retry_alone.read_output(output(3, ['outer'], before=inner))
        self.assertEqual((counts['passed'], failed), (3, ['outer']))

    def test_several_test_programs_add_up(self):
        text = ('   Compiling a\n     Running unittests src/lib.rs (target/a)\n' + output(3, ['a'])
                + '     Running tests/cli.rs (target/b)\n' + output(4, ['b'], 1) + '   Doc-tests name\n' + output())
        counts, failed = retry_alone.read_output(text)
        self.assertEqual((counts['passed'], counts['failed'], counts['ignored'], failed), (7, 2, 1, ['a', 'b']))

    def test_limits(self):
        many = [f't{n}' for n in range(6)]
        self.assertFalse(check(Suite(output(3, many), 101), most=5)['passed'])
        self.assertTrue(check(Suite(output(3, many), 101), most=6)['passed'])
        self.assertFalse(check(Suite(output(3, filtered=1), 0), whole=True)['passed'])

    def test_with_a_program(self):
        """A program that fails one test until it runs alone, through the command line."""
        with tempfile.TemporaryDirectory() as folder:
            program = Path(folder) / 'suite'
            program.write_text(f'#!{sys.executable}\nimport sys\n'
                               f'one, both = {output(1, filtered=1)!r}, {output(1, ["slow"])!r}\n'
                               'print(one if "--exact" in sys.argv else both)\n'
                               'sys.exit(0 if "--exact" in sys.argv else 101)\n')
            program.chmod(0o755)
            report, summary = Path(folder) / 'report.json', Path(folder) / 'summary'
            run = subprocess.run([sys.executable, CI / 'retry_alone.py', '--name', 'Some', '--report', report,
                                  '--', program, '--', '--test-threads=2'], capture_output=True, text=True,
                                 env=dict(os.environ, GITHUB_STEP_SUMMARY=str(summary), GITHUB_ACTIONS='true'))
            self.assertEqual(run.returncode, 0, run.stdout + run.stderr)
            self.assertIn('::warning title=Some::slow passed 3 of 3 runs alone', run.stdout)
            self.assertIn('`slow`', summary.read_text())
            for text in run.stdout, summary.read_text():
                self.assertRegex(text, r'Highest memory use: \d+ MiB after \d+ s, with at least \d+ MiB left')
            told = json.loads(report.read_text())
            self.assertEqual((told['name'], told['alone'], told['counts']['failed']), ('Some', {'slow': 3}, 1))


class Memory(unittest.TestCase):
    # A shell with a child that holds 200 MiB for a while, and says when.
    HOLDS = ['sh', '-c', f'"{sys.executable}" -c "import time; x = bytearray(200 << 20); '
             'x[::4096] = bytes([1]) * len(x[::4096]); print(1, flush=True); time.sleep(60)"; echo end']

    def test_children_count_and_the_end_comes_before_the_machine_is_full(self):
        # As much is left as the machine says, until there is less than wanted.
        free = [memory.SPARE << 21]
        child = subprocess.Popen(self.HOLDS, stdout=subprocess.PIPE, text=True)
        with memory.Watch(child.pid, every=0.02, free=lambda: free[0]) as watch:
            self.assertEqual(child.stdout.readline(), '1\n')
            limit = time.monotonic() + 30
            while watch.most < 200 << 20 and time.monotonic() < limit:
                time.sleep(0.02)
            self.assertIsNone(child.poll())
            self.assertFalse(watch.ended)
            free[0] = (memory.SPARE << 20) - 1
            # The child has gone as well, or the pipe would stay open.
            self.assertEqual(child.stdout.read(), '')
            self.assertNotEqual(child.wait(), 0)
            child.stdout.close()
        self.assertTrue(watch.ended)
        self.assertGreaterEqual(watch.most, 200 << 20)
        self.assertIn(f'at least {memory.SPARE - 1} MiB left', str(watch))
        self.assertIn('ended before', str(watch))

    def test_the_machine_says_what_is_left(self):
        self.assertGreater(memory.left(), 0)
        self.assertIn(os.getpid(), memory.family(os.getppid(), memory.processes()))
        self.assertEqual(memory.family(-5, memory.processes()), [])


class Shards(unittest.TestCase):
    def split(self, given):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / 'shards.json'
            path.write_text(json.dumps(given))
            return shards.load(path)

    def test_the_split_of_each_suite_can_be_read(self):
        for suite in shards.SUITES:
            split = shards.load(shards.FOLDER / f'{suite}_shards.json')
            self.assertGreater(len(split), 1)
            self.assertEqual(split[-1][1], [])

    def test_a_suite_is_named(self):
        for given in ([], ['names'], ['other', 'names'], ['skia'], ['skia', 'arguments', 'nothing']):
            with self.assertRaises(SystemExit):
                shards.main(given)
        with redirect_stdout(io.StringIO()) as out:
            self.assertEqual(shards.main(['skia', 'names']), 0)
        names = [s[0] for s in shards.load(shards.FOLDER / 'skia_shards.json')]
        self.assertEqual(json.loads(out.getvalue()), names)

    def test_the_last_shard_takes_the_rest(self):
        split = self.split([dict(name='a', filters=['audio::'], skip=['audio::plugins']),
                            dict(name='b', filters=['audio::plugins']), dict(name='c')])
        self.assertEqual(shards.arguments(split[0]), ['audio::', '--skip', 'audio::plugins'])
        self.assertEqual(shards.arguments(split[2]), ['--skip', 'audio::', '--skip', 'audio::plugins'])
        counts, wrong = shards.check(split, ['audio::x', 'audio::plugins::y', 'new::z'])
        self.assertEqual((counts, wrong), (dict(a=1, b=1, c=1), []))

    def test_a_test_in_two_shards_or_in_none_is_found(self):
        split = self.split([dict(name='a', filters=['audio::'], skip=['audio::old']),
                            dict(name='b', filters=['mixer']), dict(name='c')])
        wrong = shards.check(split, ['audio::mixer', 'audio::old::x', 'mixer', 'z'])[1]
        self.assertEqual(wrong, ['audio::mixer is in a and b', 'audio::old::x is in no shard'])
        for given in ([dict(name='a', filters=['x'])], [dict(name='a'), dict(name='b')],
                      [dict(name='a', filters=['x']), dict(name='a')]):
            with self.assertRaises(ValueError):
                self.split(given)

    def test_reports_must_add_up(self):
        split = self.split([dict(name='a', filters=['x']), dict(name='b')])
        tests = ['x1', 'x2', 'y']
        def report(name, passed, ignored=0):
            return dict(name=name, counts=dict(passed=passed, failed=0, ignored=ignored, measured=0, filtered=7))
        self.assertEqual(shards.total(split, tests, [report('a', 1, 1), report('b', 1)])[1], [])
        # Where the ignored tests have to run, nobody may leave one out.
        self.assertTrue(shards.total(split, tests, [report('a', 1, 1), report('b', 1)], True)[1])
        self.assertEqual(shards.total(split, tests, [report('a', 2), report('b', 1)], True)[1], [])
        for reports in ([report('a', 2)], [report('a', 1), report('b', 1)], [report('a', 1), report('b', 2)],
                        [report('a', 2), report('b', 1), report('b', 1)],
                        [report('a', 2), dict(name='b', counts=None)]):
            self.assertTrue(shards.total(split, tests, reports)[1])

    def test_a_cut_off_list_is_refused(self):
        self.assertEqual(shards.listed('a: test\nb: test\n\n2 tests, 0 benchmarks\n'), ['a', 'b'])
        for text in ('', 'a: test\n', 'a: test\n\n2 tests, 0 benchmarks\n', 'a: test\na: test\n\n2 tests, 0 benchmarks\n'):
            with self.assertRaises(ValueError):
                shards.listed(text)


class CommitIdentity(unittest.TestCase):
    def test_wrong_addresses_are_found_and_not_shown(self):
        good, bad = commit_identity.ADDRESS, 'somebody@example.com'
        with tempfile.TemporaryDirectory() as folder:
            def commit(author, committer):
                names = dict(GIT_AUTHOR_NAME='A', GIT_AUTHOR_EMAIL=author, GIT_COMMITTER_NAME='C',
                             GIT_COMMITTER_EMAIL=committer, GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_SYSTEM=os.devnull)
                subprocess.run(['git', 'commit', '-q', '--allow-empty', '-m', 'x'], cwd=folder, check=True,
                               env=dict(os.environ, **names))
            subprocess.run(['git', 'init', '-q'], cwd=folder, check=True)
            commit(bad, bad)
            commit(good, good)
            self.assertEqual(commit_identity.check('HEAD~1', 'HEAD', folder), (1, []))
            commit(bad, good)
            commit(good, bad)
            count, wrong = commit_identity.check('HEAD~3', 'HEAD', folder)
            self.assertEqual((count, len(wrong)), (3, 2))
            self.assertIn('committer', wrong[0])
            self.assertIn('author', wrong[1])
            self.assertNotIn(bad, ''.join(wrong))
            with self.assertRaises(subprocess.CalledProcessError):
                commit_identity.check('missing', 'HEAD', folder)


if __name__ == '__main__':
    unittest.main()

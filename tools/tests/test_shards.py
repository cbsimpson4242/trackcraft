# SPDX-License-Identifier: GPL-3.0-or-later
"""Tests for tools/ci/shards.py."""
from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'ci'))
import shards  # noqa: E402

NAMES = ['audio::plugins::tests::a', 'audio::sound::b', 'audio::tests::c', 'session::d',
         'session::audio::e', 'new_module::tests::f', 'main_test']


def choose(names, options):
    """What the test program would run with these filters and skips."""
    words, skips, rest = [], [], list(options)
    while rest:
        word = rest.pop(0)
        (skips if word == '--skip' else words).append(rest.pop(0) if word == '--skip' else word)
    return [n for n in names if (not words or any(w in n for w in words))
            and not any(s in n for s in skips)]


class ShardsTest(unittest.TestCase):
    def test_every_name_is_in_one_part_whatever_it_is_called(self):
        split = {part: choose(NAMES, shards.options(part)) for part in shards.PARTS}
        self.assertEqual(sorted(sum(split.values(), [])), sorted(NAMES))
        self.assertIn('new_module::tests::f', split[list(shards.PARTS)[-1]])

    def test_only_the_last_part_may_take_the_rest(self):
        for parts in ({'a': ['x'], 'b': ['y']}, {'a': [], 'b': []}):
            with self.assertRaises(ValueError):
                shards.options('a', parts)

    def test_a_test_that_falls_through_or_runs_twice_is_found(self):
        self.assertEqual(shards.compare(['a', 'b'], {'x': ['a'], 'y': ['b']}), [])
        self.assertEqual(shards.compare(['a', 'b', 'c'], {'x': ['a'], 'y': ['b']}), ['in no part: c'])
        self.assertEqual(len(shards.compare(['a', 'b'], {'x': ['a', 'b'], 'y': ['b']})), 1)
        self.assertEqual(shards.compare(['a'], {'x': ['a'], 'y': []}), ['part y is empty'])
        self.assertTrue(shards.compare([], {}))

    def test_the_counts_of_the_parts_must_add_up(self):
        plan = dict(all=5, parts=dict(x=3, y=2))
        x, y = dict(passed=2, failed=0, ignored=1), dict(passed=1, failed=1, ignored=0)
        self.assertEqual(shards.total(plan, dict(x=x, y=y)), [])
        self.assertTrue(shards.total(plan, dict(x=x)))
        self.assertTrue(shards.total(plan, dict(x=x, y=dict(y, passed=0))))
        self.assertTrue(shards.total(plan, dict(x=dict(x, passed=1), y=dict(y, passed=2))))


if __name__ == '__main__':
    unittest.main()

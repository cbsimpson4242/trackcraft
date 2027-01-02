"""The languages of the interface agree with the program.

Every text of the program is in `skia-studio/src/help/en/interface.lang`, and
every shipped language has words for it or marks it with a question mark. A new
text in the code without either fails here. `tools/languages/check.py` tells
more and brings the lists up to date.

Run from the repository root:
    python3 -m unittest discover -s tools/tests -v
"""
# SPDX-License-Identifier: GPL-3.0-or-later
from contextlib import redirect_stdout
import io
from pathlib import Path
import shutil
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT/'tools/languages'))
import check  # noqa: E402
import lang  # noqa: E402
import rust  # noqa: E402

HEAD = 'language: Deutsch\nenglish: German\ncode: de\nplural one: n = 1\nplural other:\n'
ENGLISH = '''
# a.clip
< The clip is gone

# a.moved
< {name} moved to {place}

# a.clips
<one One clip
<other {n} clips
'''
GERMAN = HEAD + '''
# a.clip
< The clip is gone
> Der Clip ist weg

# a.moved
< {name} moved to {place}
> Nach {place} verschoben: {name}

# a.clips
<one One clip
<other {n} clips
>one Ein Clip
>other {n} Clips
'''


def told(german, glossary=None, english=ENGLISH):
    glossary = lang.Glossary(glossary) if glossary else None
    return check.look(lang.File(english), lang.File(german), glossary)


class Shipped(unittest.TestCase):
    def test_every_text_of_the_program_has_words_or_waits(self):
        """Fails where a text was added or changed in the code. Run
        `python3 tools/languages/check.py update`, then write the words of the
        new texts in every language, or leave them marked as waiting."""
        out = io.StringIO()
        with redirect_stdout(out):
            failed = check.main([])
        print()
        print('\n'.join(line for line in out.getvalue().splitlines() if ' wait' in line))
        self.assertFalse(failed, out.getvalue())

    def test_the_languages_that_ship_are_there(self):
        self.assertEqual(check.languages(ROOT), ['de', 'es'])
        for code in 'de', 'es':
            folder = ROOT/check.HELP/code
            terms = lang.Glossary.read(folder/'glossary.txt').terms
            self.assertGreaterEqual(len(terms), 150, code)
            for file in 'interface.lang', 'glossary.txt', 'start.txt', 'tour.txt':
                self.assertIn('native speaker', (folder/file).read_text(encoding='utf-8')[:900], f'{code}/{file}')

    def test_nobody_elses_product_is_named(self):
        """The rule for the program goes for every language of it: what is in
        capitals in the middle of a word there is in English as well."""
        english = (ROOT/check.LIST).read_text(encoding='utf-8')
        for code in check.languages(ROOT):
            own = lang.File.read(ROOT/check.HELP/code/'interface.lang')
            odd = {w for e in own.entries for t in e.own.values() for w in t.split()
                   if w.isascii() and w.isalpha() and not w.isupper() and any(c.isupper() for c in w[1:]) and w.rstrip('s') not in english}
            self.assertEqual(odd, set())


class Checks(unittest.TestCase):
    def test_a_language_that_is_right(self):
        self.assertEqual(told(GERMAN), ([], 0))
        self.assertEqual(told(GERMAN, 'clip = Clip\n'), ([], 0))

    def wrong(self, german, words, glossary=None):
        found, _ = told(german, glossary)
        self.assertEqual(len(found), 1, found)
        self.assertIn(words, found[0])

    def test_what_is_wrong_is_told(self):
        clip = '\n# a.clip\n< The clip is gone\n> Der Clip ist weg\n'
        self.wrong(GERMAN.replace(clip, ''), 'has no words')
        self.wrong(GERMAN.replace('clip is gone', 'clip is away'), 'the English is')
        self.wrong(GERMAN + '\n# a.new\n< New\n> Neu\n', 'the program has no such text')
        self.wrong(GERMAN.replace('Nach {place} verschoben: {name}', 'Nach {ort} verschoben: {name}'), 'its places')
        self.wrong(GERMAN.replace('>one Ein Clip\n', ''), 'it needs one and other')
        self.wrong(GERMAN.replace('> Der Clip ist weg', '> '), 'is empty')
        self.wrong(GERMAN.replace('> Der Clip ist weg', '> ' + 'weg ' * 40 + 'weg'), 'far too long')
        self.wrong(GERMAN.replace('Der Clip ist', 'Der \u202eClip ist'), 'no text')
        self.wrong(GERMAN.replace('> Der Clip', '> Die Phrase'), '“clip” is Clip', 'clip = Clip\n')
        self.wrong(GERMAN + clip, 'there twice')

    def test_a_shorter_wording_is_shorter_and_stays(self):
        text = GERMAN.replace('> Der Clip ist weg', '> Der Clip ist weg\n~ Weg')
        self.assertEqual(told(text), ([], 0))
        self.assertIn('> Der Clip ist weg\n~ Weg\n', lang.File(text).write())
        self.wrong(text.replace('~ Weg', '~ Der Clip ist jetzt weg'), 'is not shorter')
        self.wrong(text.replace('~ Weg', '~ Weg\n~ Fort'), 'two shorter')
        self.wrong(GERMAN.replace('verschoben: {name}', 'verschoben: {name}\n~ Weg'), 'has other places')
        self.assertEqual(told(GERMAN.replace('verschoben: {name}', 'verschoben: {name}\n~ {name}: {place}')), ([], 0))

    def test_a_term_may_mean_something_else(self):
        text = GERMAN.replace('< The clip is gone\n> Der Clip', '< The clip is gone\n; not clip\n> Die Klammer')
        self.assertEqual(told(text, 'clip = Clip\n'), ([], 0))

    def test_waiting_texts_are_counted_and_do_not_fail(self):
        self.assertEqual(told(GERMAN.replace('> Der Clip ist weg', '?')), ([], 1))

    def test_every_number_has_a_form(self):
        found, _ = told(GERMAN.replace('plural other:', 'plural other: n = 2'))
        self.assertEqual(len(found), 4, found)

    def test_help_keeps_its_links_keys_and_numbers(self):
        english = {'a': ('en/a.txt:1', ['See [b|the other], press <go.b> 3 times', '! go.*'])}
        good = {'a': ('de/a.txt:1', ['Drück <go.b> 3-mal, siehe [b|das andere]', '! go.*'])}
        self.assertEqual(check.look_help(english, good), [])
        for a, b, words in (('<go.b>', '<go.c>', 'keys'), ('[b|', '[c|', 'links'), ('3', '4', 'numbers'),
                            ('! go.*', '! go.b', 'commands')):
            bad = {'a': ('de/a.txt:1', [line.replace(a, b) for line in good['a'][1]])}
            found = check.look_help(english, bad)
            self.assertEqual(len(found), 1, found)
            self.assertIn(words, found[0])


class Update(unittest.TestCase):
    def test_a_new_text_waits_and_a_changed_one_is_told(self):
        """In a small program of its own, from the first text to a second and
        a third version of the code."""
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            code = root/'skia-studio/src/studio/one.rs'
            words = root/check.HELP/'de/interface.lang'
            for path in code, words, root/check.LIST:
                path.parent.mkdir(parents=True, exist_ok=True)
            (root/'desktop/src').mkdir(parents=True)
            (root/check.LIST).write_text('', encoding='utf-8')
            words.write_text(HEAD, encoding='utf-8')

            def run(*arguments):
                with redirect_stdout(io.StringIO()):
                    return check.main(list(arguments), root)

            def program(text):
                code.write_text(f'fn a() {{ say("{text}"); told!("{{n}} is gone", n); }}\n', encoding='utf-8')

            def german():
                return lang.File.read(words)

            program('Open the first project')
            run('update')
            self.assertEqual([e.waits for e in german().entries], [True, True])
            text = words.read_text(encoding='utf-8')
            words.write_text(text.replace('?', '> Das erste Projekt öffnen', 1).replace('?', '> {n} ist weg'),
                             encoding='utf-8')
            found, waits = check.look(lang.File.read(root/check.LIST), german(), None)
            self.assertEqual((found, waits), ([], 0))
            # A little change keeps the name and the words, and is told.
            program('Open the first projects')
            found = [w for w in check.differences(root) if 'one.rs' in w]
            self.assertEqual(len(found), 1, found)
            run('update')
            found, waits = check.look(lang.File.read(root/check.LIST), german(), None)
            self.assertEqual((len(found), waits), (1, 0), found)
            self.assertIn('the English is', found[0])
            # Another text begins anew.
            program('Close')
            run('update')
            found, waits = check.look(lang.File.read(root/check.LIST), german(), None)
            self.assertEqual((found, waits), ([], 1))
            shutil.rmtree(root/'desktop')

    def test_texts_are_found_in_the_code(self):
        """What the tests of the program and its notes say is no text of it."""
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            code = root/'skia-studio/src/a.rs'
            code.parent.mkdir(parents=True)
            code.write_text('// say("In a remark")\nfn a() { say("Shown to the user") }\n'
                            '#[cfg(test)]\nmod tests { fn b() { say("Only in a test") } }\n', encoding='utf-8')
            found = [t.english for t in rust.found(root)]
            self.assertEqual(found, ['Shown to the user'])

    def test_a_place_that_nobody_fills_is_told(self):
        """The compiler finds one only when it builds the program itself."""
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            code = root/'skia-studio/src/a.rs'
            code.parent.mkdir(parents=True)
            code.write_text('fn a() {\n  told!("{a} to {b}", a = f(1, c), b);\n  counted!(n, "{n} cut", "{n} cuts");\n'
                            '  anyhow::bail!("{a} is for nobody");\n  ensure!(x > 1, "{a} to {b}", a);\n'
                            '  bail!("{a} is gone");\n}\n', encoding='utf-8')
            self.assertEqual(rust.unfilled(root), ['skia-studio/src/a.rs:5: say what stands in {b}',
                                                   'skia-studio/src/a.rs:6: say what stands in {a}'])

    def test_what_is_said_about_sounds_is_found_and_their_names_are_not(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            texts = root/rust.SOUNDS
            texts.mkdir(parents=True)
            (texts/'basses.txt').write_text('# A remark\n== Basses\nDeep well | dark warm | A low tone. | Bass\n'
                                            '* Cutoff: 20\n= Saw 1\n', encoding='utf-8')
            # Headings in here are the names of devices.
            (texts/'effects.txt').write_text('== Delay\nLong hall | echoes | It comes back. | Delay\n', encoding='utf-8')
            tables = root/rust.TABLES
            tables.parent.mkdir(parents=True)
            tables.write_text('const FAMILIES: [&str; 1] = ["Voices"];\n    1 "Tall vowel" ["bright"]\n',
                              encoding='utf-8')
            found = [(t.english, t.place) for t in rust.sounds(root)]
            self.assertEqual(found, [('Basses', ''), ('dark', 'tag'), ('warm', 'tag'), ('A low tone.', ''),
                                     ('echoes', 'tag'), ('It comes back.', ''), ('Voices', ''), ('bright', 'tag')])

    def test_no_text_of_the_program_is_passed_off_as_a_name(self):
        """What is given to `own` is a name, and nobody asks for its words."""
        names = []
        for path, all_ in rust.files(ROOT).items():
            source = (ROOT/path).read_text(encoding='utf-8')
            for i, t in enumerate(all_):
                if t.kind == 'str' and rust.around(all_, i)[0] == 'own' and ' ' in rust.value(t.text).strip():
                    names.append(f'{path}:{source.count(chr(10), 0, t.at) + 1}: {t.text}')
        self.assertEqual(names, [])


if __name__ == '__main__':
    unittest.main()

#!/usr/bin/env python3
"""Compare the languages of the interface with the program.

    python3 tools/languages/check.py            what is missing, unused or wrong
    python3 tools/languages/check.py update     bring the lists up to date
    python3 tools/languages/check.py waiting    the texts that wait for words

`skia-studio/src/help/en/interface.lang` lists every English text of the
program. After a text was added or changed in the code, `update` writes that
list again. In every shipped language the new text gets a question mark, which
means that it waits for its words; write them there, or leave the mark for the
translators. A text that changed only a little keeps its name, and its old words
are reported until somebody has looked at them and has put the new English above
them.

The check fails if the list does not agree with the code, if a shipped language
lacks a text that is not marked, if a text changed since, and if places in
braces, forms for plurals or terms of the glossary are wrong. Texts that wait
are counted and do not fail.
"""
# SPDX-License-Identifier: GPL-3.0-or-later
import difflib
from pathlib import Path
import re
import sys

sys.path.insert(0, str(Path(__file__).parent))
import lang  # noqa: E402
import rust  # noqa: E402

HELP = Path('skia-studio/src/help')
LIST = HELP/'en/interface.lang'
NUMBERS = (0, 1, 2, 5, 21, 1_000_000)


def area(path):
    path = re.sub(r'^.*?/src/|\.rs$', '', path)
    return re.sub(r'^studio/', '', path).replace('/', '.').replace('_', '-')


def slug(text):
    words = re.findall(r'[a-z0-9]+', re.sub(r'\{\w+\}', ' ', text.lower().replace("'", '')))
    out = ''
    for word in words[:7]:
        if len(out) + len(word) > 44:
            break
        out += ('-' if out else '') + word
    return out or 'text'


def listed(found, old):
    """The entries for these texts, with the names that they have already."""
    names = {e.key(): e.name for e in old.entries}
    wanted, order = {}, []
    for t in found:
        key = (t.place, t.one, t.english)
        if key not in wanted:
            wanted[key] = t
            order.append(key)
    taken = {names[k] for k in order if k in names}
    # What is not in the code any more may have become one of the new ones.
    gone = [e for e in old.entries if e.name not in taken]
    changed, out = [], []
    for key in order:
        t = wanted[key]
        name = names.get(key)
        if not name:
            begin = area(t.path) + '.'
            near = [e for e in gone if e.name.startswith(begin) and e.key()[0] == t.place
                    and (e.key()[1] is None) == (t.one is None)]
            best = max(near, default=None, key=lambda e: _alike(e.key()[2], t.english))
            if best and _alike(best.key()[2], t.english) >= 0.75:
                name = best.name
                gone.remove(best)
                changed.append(name)
            else:
                name = first = begin + slug(t.english) + (f'@{t.place}' if t.place else '')
                n = 1
                while name in taken:
                    n += 1
                    head, at, place = first.partition('@')
                    name = f'{head}-{n}{at}{place}'
        taken.add(name)
        e = lang.Entry(name, 0)
        e.english = {'': t.english} if t.one is None else {'one': t.one, 'other': t.english}
        out.append(e)
    return out, changed


def _alike(a, b):
    return difflib.SequenceMatcher(None, a, b).ratio()


def languages(root):
    """The shipped languages: every folder of the help with a file of words."""
    return sorted(p.parent.name for p in (root/HELP).glob('*/interface.lang') if p.parent.name != 'en')


def differences(root):
    """What of the list does not agree with the code."""
    not_texts = rust.NotTexts()
    found = rust.found(root, not_texts)
    old = lang.File.read(root/LIST)
    have = {e.key() for e in old.entries}
    wrong, seen = not_texts.wrong + not_texts.unused() + old.wrong, set()
    for t in found:
        key = (t.place, t.one, t.english)
        if key not in have and key not in seen:
            wrong.append(f'{t.path}:{t.line}: “{t.english}” is not in the list. Run this with “update”')
        seen.add(key)
    wrong += [f'en/interface.lang:{e.line}: “{e.key()[2]}” is not in the code any more. Run this with “update”'
              for e in old.entries if e.key() not in seen]
    return wrong


def look(english, own, glossary):
    """What is wrong with a language, and how many texts wait."""
    name = own.head.get('code', '?')
    wrong, waits = list(own.wrong) + (glossary.wrong if glossary else []), 0
    for word in ('language', 'english', 'code', 'plural'):
        if word not in own.head and not (word == 'plural' and own.forms):
            wrong.append(f'{name}: its head does not say “{word}”')
    for n in NUMBERS:
        if not any(lang.holds(rule, n) for rule in own.forms.values()):
            wrong.append(f'{name}: no form is for {n}')
    for e in own.entries:
        at = f'{name}/interface.lang:{e.line}: {e.name}'
        text = english.by_name.get(e.name)
        if not text:
            wrong.append(f'{at}: the program has no such text')
            continue
        if e.waits:
            waits += 1
            continue
        if e.english != text.english:
            wrong.append(f'{at}: the English is “{text.key()[2]}” now. Look at the words, then put it above them')
            continue
        forms = list(own.forms) if 'one' in text.english else ['']
        if list(e.own) != forms:
            wrong.append(f'{at}: it needs {" and ".join(f or "one text" for f in forms)}')
            continue
        whole = text.key()[2]
        if e.short is not None and (forms != [''] or lang.places(e.short) != lang.places(whole) or '\n' in e.short
                                    or not 0 < len(e.short) < len(e.own[''])):
            wrong.append(f'{at}: its shorter wording is not shorter, or has other places, or the text has forms: {e.short}')
        for form, words in e.own.items():
            # A form for exactly one may say "a clip" and leave the number out.
            if lang.places(words) != lang.places(whole) and \
                    lang.places(words) != lang.places(text.english.get('one', whole)):
                wrong.append(f'{at}: its places are not those of the English: {words}')
            if not words.strip():
                wrong.append(f'{at}: it is empty')
            elif words[:1].isspace() != whole[:1].isspace() or words[-1:].isspace() != whole[-1:].isspace():
                wrong.append(f'{at}: it begins or ends with a space, or the English does')
            if len(words) > len(whole) * 4 + 60:
                wrong.append(f'{at}: it is far too long')
            # What people ask for is in their words, and not in those of the program.
            if glossary and not e.name.startswith('asked.'):
                wrong += [f'{at}: “{term}” is {" or ".join(glossary.terms[term])}, not as in: {words}'
                          for term in glossary.missed(whole, words) if term not in e.other]
    have = {e.name for e in own.entries}
    wrong += [f'{name}: “{e.key()[2]}” ({e.name}) has no words. Add them, or mark it with a question mark'
              for e in english.entries if e.name not in have]
    return wrong, waits


def topics(folder):
    """The topics of the help in a folder, by name, with their lines."""
    out = {}
    for path in sorted(folder.glob('*.txt')):
        if path.name == 'glossary.txt':
            continue
        lines = None
        for n, line in enumerate(path.read_text(encoding='utf-8').splitlines(), 1):
            if line.startswith('# '):
                lines = out.setdefault(line[2:].strip(), (f'{folder.name}/{path.name}:{n}', []))[1]
            elif lines is not None and line.strip():
                lines.append(line.strip())
    return out


def look_help(english, own):
    """What a translated topic has besides its words is that of the English
    one: links, keys, commands, headings, and every number."""
    wrong = []
    for name, (at, lines) in own.items():
        if name not in english:
            wrong.append(f'{at}: {name}: the help has no such topic')
            continue
        for what, take in PARTS.items():
            there, here = (sorted(take(text)) for text in ('\n'.join(english[name][1]), '\n'.join(lines)))
            if there != here:
                odd = [x for x in there if x not in here] or [x for x in here if x not in there] or there
                wrong.append(f'{at}: {name}: its {what} are not those of the English, look at {odd[0]}')
    return wrong


PARTS = {
    'keys': lambda t: re.findall(r'<([\w.*-]+)>', t),
    'links': lambda t: re.findall(r'\[([\w.#-]+)\|', t),
    'commands and other topics': lambda t: re.findall(r'^(?:!|see:).*', t, re.M),
    'settings': lambda t: re.findall(r'^= ([^:\n]+)', t, re.M),
    'headings and items': lambda t: re.findall(r'^(?:##|-) ', t, re.M),
    'numbers': lambda t: re.findall(r'\d+', t),
    'places in braces': lambda t: re.findall(r'\{\d\}', t),
}


def update(root):
    old = lang.File.read(root/LIST)
    entries, changed = listed(rust.found(root), old)
    english = lang.File(old.write())
    english.entries = entries
    (root/LIST).write_text(english.write(), encoding='utf-8')
    print(f'{len(entries)} texts, {len(changed)} of them changed')
    for code in languages(root):
        path = root/HELP/code/'interface.lang'
        own = lang.File.read(path)
        out, new = [], 0
        for e in entries:
            have = own.by_name.get(e.name)
            if not have:
                have = lang.Entry(e.name, 0)
                have.waits = True
                new += 1
            if have.waits:
                have.english = e.english
            out.append(have)
        gone = len(own.entries) - (len(out) - new)
        own.entries = out
        path.write_text(own.write(), encoding='utf-8')
        print(f'{code}: {new} new texts wait, {gone} are gone')


def main(arguments, root=rust.ROOT):
    if arguments == ['update']:
        update(root)
        return 0
    if arguments not in ([], ['waiting']):
        print(__doc__)
        return 2
    english = lang.File.read(root/LIST)
    wrong = differences(root) if not arguments else []
    for code in languages(root):
        own = lang.File.read(root/HELP/code/'interface.lang')
        path = root/HELP/code/'glossary.txt'
        mine, waits = look(english, own, lang.Glossary.read(path) if path.exists() else None)
        told, help_ = topics(root/HELP/'en'), topics(root/HELP/code)
        mine += look_help(told, help_)
        if arguments:
            for e in own.entries:
                if e.waits:
                    print(f'{code}: {e.name}: {e.key()[2]}')
        print(f'{own.head.get("english", code)}: {len(own.entries) - waits} of {len(english.entries)} texts, '
              f'{waits} wait. Help: {len(help_)} of {len(told)} topics')
        wrong += mine
    for line in wrong if not arguments else []:
        print(line)
    if wrong and not arguments:
        print(f'{len(wrong)} things to put right')
    return 1 if wrong and not arguments else 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))

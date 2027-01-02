"""Language files and glossaries, as `desktop/src/lang/file.rs` describes them."""
# SPDX-License-Identifier: GPL-3.0-or-later
from pathlib import Path
import re

PLACE = re.compile(r'\{\{|\}\}|\{([A-Za-z_]\w*)\}')
TURNS = re.compile('[\u202a-\u202e\u2066-\u2069\u200e\u200f\u061c]')
LONGEST = 4000


class Entry:
    def __init__(self, name, line):
        self.name, self.line = name, line
        self.english, self.own = {}, {}
        self.waits = False
        # A shorter wording for where the other has no room.
        self.short = None
        # Terms of the glossary that mean something else here.
        self.other = set()

    @property
    def place(self):
        return self.name.partition('@')[2]

    def key(self):
        return self.place, self.english.get('one'), self.english.get('other', self.english.get(''))


def shown(text):
    """A text as it stands in a file."""
    text = text.replace('\n', '\\n')
    if text.startswith(' '):
        text = '\\s' + text[1:]
    if text.endswith(' '):
        text = text[:-1] + '\\s'
    return text


def meant(text):
    return text.replace('\\n', '\n').replace('\\s', ' ')


class File:
    def __init__(self, text, name='file'):
        self.head, self.forms, self.entries, self.wrong = {}, {}, [], []
        # The lines before the first entry, to write them again.
        self.top = []
        names = set()
        for n, line in enumerate(text.splitlines(), 1):
            line = line.strip()
            if not self.entries and not line.startswith('# '):
                self.top.append(line)
            if line.startswith('; not '):
                if self.entries:
                    self.entries[-1].other.add(line[6:].strip())
                continue
            if not line or line.startswith(';'):
                continue
            if line.startswith('# '):
                key = line[2:].strip()
                if key in names:
                    self.wrong.append(f'{name}:{n}: {key} is there twice')
                names.add(key)
                self.entries.append(Entry(key, n))
            elif not self.entries:
                key, colon, value = line.partition(':')
                if not colon:
                    self.wrong.append(f'{name}:{n}: no text has begun yet')
                elif key.startswith('plural '):
                    self.forms[key[7:].strip()] = value.strip()
                else:
                    self.head[key.strip()] = value.strip()
            elif line == '?':
                self.entries[-1].waits = True
            elif line.startswith('~ '):
                if self.entries[-1].short is not None:
                    self.wrong.append(f'{name}:{n}: there are two shorter wordings')
                self.entries[-1].short = meant(line[2:].strip())
            elif line[0] in '<>':
                form, _, value = line[1:].partition(' ')
                side = self.entries[-1].english if line[0] == '<' else self.entries[-1].own
                value = meant(value)
                if form in side:
                    self.wrong.append(f'{name}:{n}: this form is there twice')
                if len(value) > LONGEST or TURNS.search(value) or \
                        any(ord(c) < 32 and c != '\n' or 127 <= ord(c) < 160 for c in value):
                    self.wrong.append(f'{name}:{n}: this is too long, or has characters that are no text')
                side[form] = value
            else:
                self.wrong.append(f'{name}:{n}: it begins with no mark')
        self.by_name = {e.name: e for e in self.entries}

    @classmethod
    def read(cls, path):
        path = Path(path)
        return cls(path.read_text(encoding='utf-8'), f'{path.parent.name}/{path.name}')

    def write(self):
        out = list(self.top)
        while out and not out[-1]:
            out.pop()
        for e in self.entries:
            out += ['', f'# {e.name}']
            out += [f'<{form} {shown(text)}' for form, text in e.english.items()]
            out += [f'; not {term}' for term in sorted(e.other)]
            out += ['?'] if e.waits else [f'>{form} {shown(text)}' for form, text in e.own.items()]
            out += [f'~ {shown(e.short)}'] if e.short and not e.waits else []
        return '\n'.join(out) + '\n'


def places(text):
    return {m[1] for m in PLACE.finditer(text) if m[1]}


def holds(rule, n):
    """Whether a rule for a plural is for this number."""
    def test(words):
        words = words.split()
        by = None
        if words[1] == '%':
            by, words = int(words[2]), words[:1] + words[3:]
        low, _, high = words[2].partition('..')
        inside = int(low) <= (n % by if by else n) <= int(high or low)
        return inside == (words[1] == '=')
    return not rule or any(all(test(t) for t in way.split(' and ')) for way in rule.split(' or '))


class Glossary:
    """`term = word | another form of it`, a line for each."""

    def __init__(self, text, name='glossary'):
        self.terms, self.wrong = {}, []
        for n, line in enumerate(text.splitlines(), 1):
            line = line.strip()
            if not line or line.startswith(';'):
                continue
            term, sign, words = line.partition(' = ')
            words = [w.strip() for w in words.split('|')]
            if not sign or not all(words):
                self.wrong.append(f'{name}:{n}: a term is written as “term = word | another form”')
            elif term in self.terms:
                self.wrong.append(f'{name}:{n}: {term} is there twice')
            else:
                self.terms[term] = words
        self._found = {t: re.compile(rf'(?<![\w-]){re.escape(t)}(?:s|es)?(?![\w-])', re.I) for t in self.terms}

    @classmethod
    def read(cls, path):
        path = Path(path)
        return cls(path.read_text(encoding='utf-8'), f'{path.parent.name}/{path.name}')

    def missed(self, english, own):
        """Terms of the English that the other text has another word for."""
        # “track volume” is a term of its own, and no “track” then.
        rest, out = PLACE.sub('\0', english), []
        own = PLACE.sub('\0', own).lower()
        for term in sorted(self.terms, key=len, reverse=True):
            rest, n = self._found[term].subn('\0', rest)
            if n and not any(w.lower() in own for w in self.terms[term]):
                out.append(term)
        return out

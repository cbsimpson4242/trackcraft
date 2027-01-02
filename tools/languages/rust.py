"""The English texts that stand in the code of the program.

Every piece of text in the code that reads like words is one for the user until
something here says why it is not: the macro or function that it is given to,
the way it is written, or a line of `not_texts.txt` beside this file. So a new
text is never forgotten, at the price of a line in that list now and then.
"""
# SPDX-License-Identifier: GPL-3.0-or-later
import bisect
from collections import namedtuple
import os
from pathlib import Path
import re

ROOT = Path(__file__).resolve().parents[2]
ROOTS = ('skia-studio/src', 'desktop/src')
# The interface of the older editor, which stays English, other programs and tests.
OLD = re.compile(r'desktop/src/(main|editor|ui|app)\b|/bin/|(^|/)(\w*_)?tests(/|\.rs$)')

TOKEN = re.compile(r'''(?P<lc>//[^\n]*)|(?P<bc>/\*)|(?P<raw>[bc]?r(?P<h>\#*)"(?:.*?)"(?P=h))'''
                   r'''|(?P<str>[bc]?"(?:\\.|[^"\\])*")'''
                   r'''|(?P<ch>b?'(?:\\(?:x[0-9a-fA-F]{2}|u\{[^}]*\}|.)|[^\\'])')'''
                   r'''|(?P<id>[A-Za-z_][A-Za-z0-9_]*!?)|(?P<o>\S)|(?P<ws>\s+)''', re.S)
Token = namedtuple('Token', 'kind text at')
Text = namedtuple('Text', 'english one path line place')


def tokens(source):
    out, at = [], 0
    while at < len(source):
        found = TOKEN.match(source, at)
        if found['bc']:
            depth, end = 1, found.end()
            while depth and end < len(source):
                if source.startswith('/*', end):
                    depth, end = depth + 1, end + 2
                elif source.startswith('*/', end):
                    depth, end = depth - 1, end + 2
                else:
                    end += 1
            at = end
            continue
        kind = 'str' if found['raw'] or found['str'] else 'ch' if found['ch'] else 'id' if found['id'] else 'o'
        if not found['lc'] and not found['ws']:
            out.append(Token(kind, found[0], at))
        at = found.end()
    return out


def _item(all_, i):
    """The end of the item that begins here."""
    depth = 0
    while i < len(all_):
        sign = all_[i].text if all_[i].kind == 'o' else ''
        if sign and sign in '([{':
            depth += 1
        elif sign and sign in ')]}':
            depth -= 1
        i += 1
        if depth < 0 or depth == 0 and sign in (';', '}', ','):
            break
    return i


def _attribute(all_, i):
    depth = 0
    while True:
        i += 1
        depth += (all_[i].text == '[') - (all_[i].text == ']')
        if depth == 0:
            return i + 1


def without_tests(all_):
    """Leaves out attributes and whatever is there for tests only."""
    out, i, tests = [], 0, []
    while i < len(all_):
        if all_[i].text == '#' and i + 1 < len(all_) and all_[i + 1].text in '[!':
            begin = i
            hidden, path = False, None
            while all_[i].text == '#' and all_[i + 1].text in '[!':
                end = _attribute(all_, i + (all_[i + 1].text == '!'))
                words = [t.text for t in all_[i:end]]
                if words[1:] and words[2:3] == ['cfg'] and 'test' in words and 'not' not in words:
                    hidden = True
                if words[2:3] == ['test']:
                    hidden = True
                if words[2:3] == ['path']:
                    path = value(all_[end - 2].text)
                i = end
                if words[1] == '!':
                    break
            if hidden and i > begin:
                end = _item(all_, i)
                words = [t.text for t in all_[i:end]]
                if 'mod' in words[:5] and words[-1] == ';':
                    tests.append((words[-2], path))
                i = end
            continue
        out.append(all_[i])
        i += 1
    return out, tests


def value(literal):
    """What a piece of text in the code means."""
    begin = literal.index('"')
    body = literal[begin + 1:literal.rindex('"')]
    if 'r' in literal[:begin]:
        return body
    body = re.sub(r'\\\n\s*', '', body)
    signs = {'n': '\n', 't': '\t', 'r': '\r', '0': '\0'}

    def one(found):
        text = found[1]
        if text[0] == 'x':
            return chr(int(text[1:], 16))
        if text[0] == 'u':
            return chr(int(text[2:-1].replace('_', ''), 16))
        return signs.get(text, text)
    return re.sub(r'\\(x[0-9a-fA-F]{2}|u\{[^}]*\}|.)', one, body, flags=re.S)


def files(root=ROOT):
    """The code of the program that is no test, taken apart."""
    all_, tests = {}, set()
    for top in ROOTS:
        for folder, _, names in os.walk(root/top):
            for name in names:
                path = (Path(folder)/name).relative_to(root).as_posix()
                if name.endswith('.rs') and not OLD.search(path):
                    all_[path] = without_tests(tokens((root/path).read_text(encoding='utf-8')))
    for path, (_, mods) in all_.items():
        base = Path(path).parent
        own = base if Path(path).name in ('mod.rs', 'main.rs', 'workstation.rs') else base/Path(path).stem
        for name, at in mods:
            if at:
                tests.add((base/at).as_posix())
            tests.update({(own/f'{name}.rs').as_posix(), (base/f'{name}.rs').as_posix(),
                          (own/name/'mod.rs').as_posix()})
    folders = tuple(path[:-3] + '/' for path in tests if path in all_)
    return {path: found for path, (found, _) in sorted(all_.items())
            if path not in tests and not path.startswith(folders)}


# English words that stand for two things, each behind the place it belongs to.
TWICE = 'desktop/src/lang/twice.rs'
# What takes texts of the program and nothing else.
TELLS = {'told!', 'said!', 'say', 'known', 'anyhow!', 'bail!', 'context', 'with_context', 'texts!', 'lower'}
# The word for one of what is counted.
COUNTS = {'count', 'plural', 'counted', 'some'}
# Where the tree for screen readers gets the names by which it knows its own
# parts. They stay the same in every language.
NODES = {'room': 0, 'node': 0, 'entry': 1, 'caret': 1, 'label': 1, 'tell_spot_of': 1, 'tell_article': 1}
# What takes names of files, fields, signs and the like, or what only a log or
# another program reads.
NEVER = {'format!', 'write!', 'writeln!', 'eprintln!', 'println!', 'print!', 'eprint!', 'panic!', 'assert!',
         'assert_eq!', 'debug_assert!', 'debug_assert_eq!', 'unreachable!', 'todo!', 'expect', 'json!', 'env!',
         'option_env!', 'include_str!', 'include_bytes!', 'include!', 'concat!', 'cfg!', 'var', 'var_os', 'get',
         'attr', 'starts_with', 'ends_with', 'contains', 'split', 'splitn', 'rsplit', 'split_once', 'rsplit_once',
         'strip_prefix', 'strip_suffix', 'trim_start_matches', 'trim_end_matches', 'trim_matches', 'find', 'rfind',
         'replace', 'replacen', 'matches', 'matches!', 'match_indices', 'index', 'which', 'arg', 'args',
         'extension', 'with_extension', 'with_file_name', 'eq_ignore_ascii_case', 'remove', 'contains_key', 'own',
         'invalid_value', 'unknown_field', 'missing_field', 'child'}


def around(all_, i):
    """What the piece of text is given to, and as which part of it."""
    depth, part, j = 0, 0, i - 1
    while j >= 0:
        t = all_[j]
        if t.kind == 'o':
            if t.text in ')]}':
                depth += 1
            elif t.text in '([{':
                if depth == 0:
                    before = all_[j - 1] if j else None
                    call = before and before.kind == 'id' and (t.text == '(' or before.text.endswith('!'))
                    return (before.text if call else ''), part
                depth -= 1
            elif t.text == ';' and depth == 0:
                return '', part
            elif t.text == ',' and depth == 0:
                part += 1
        j -= 1
    return '', part


WORDS = re.compile(r'[^\W\d_]{2}')
KEYS = re.compile(r'(?!.* [a-z]{2})((Ctrl|Alt|Shift|Keypad|Space)(\+| (?![a-z]{2})))+.{1,12}|Keypad')
# One or several names of commands or of topics of the help.
IDS = re.compile(r'[a-z]+\.[A-Za-z][\w-]*( [a-z]+\.[A-Za-z][\w-]*)*')
PLACE = re.compile(r'(\{\{|\}\})|\{([A-Za-z_]\w*)(?::[^}]*)?\}')


def plain(text):
    """Without the widths and precisions of its places."""
    return PLACE.sub(lambda m: m[1] or '{' + m[2] + '}', text)


# They are the same in every language. A number before one needs no words.
UNITS = re.compile(r'(?<![^\W_])(dB|dBFS|dBTP|LUFS|LU|Hz|kHz|ms|BPM|ct|st|kB|MB|GB|MiB|GiB|CC|NRPN)(?![^\W_])')


def wordy(text):
    bare = PLACE.sub('', text)
    return bool(WORDS.search(UNITS.sub('', bare) if bare != text else text))


class NotTexts:
    """The list of what reads like words and is none for the user."""

    def __init__(self, path=Path(__file__).with_name('not_texts.txt')):
        self.files, self.texts, self.used, self.wrong = {}, set(), set(), []
        reason = ''
        for n, line in enumerate(path.read_text(encoding='utf-8').splitlines(), 1):
            what, _, rest = line.partition(' ')
            if not line.strip():
                reason = ''
            elif what == ';':
                reason = rest
            elif not reason:
                self.wrong.append(f'{path.name}:{n}: a reason stands above it, behind a semicolon')
            elif what == 'file':
                self.files[rest] = n
            elif what == 'text':
                self.texts.add(rest.replace('\\n', '\n').replace('\\s', ' '))
            else:
                self.wrong.append(f'{path.name}:{n}: it begins with file, text or a semicolon')

    def file(self, path):
        for name in self.files:
            if path == name or name.endswith('/') and path.startswith(name):
                self.used.add(name)
                return True
        return False

    def unused(self):
        return [f'not_texts.txt: there is no {name} any more' for name in self.files if name not in self.used] + \
               [f'not_texts.txt: “{text}” is not in the code any more' for text in self.texts if text not in self.used]


def _is_text(all_, i, text, to, part):
    after = [t.text for t in all_[i + 1:i + 3]]
    before = [t.text for t in all_[max(0, i - 2):i]]
    if to in NEVER or before in (['=', '='], ['!', '=']) or after in (['=', '='], ['!', '=']):
        return False
    # A pattern of a match.
    if after == ['=', '>'] or after[:1] == ['|'] or before[1:] == ['|'] and after[:1] not in ([','], [')']):
        return False
    if after[:1] == ['.'] and after[1] in ('len', 'bytes', 'as_bytes', 'parse', 'contains', 'chars'):
        return False
    bare = text.strip()
    if KEYS.fullmatch(bare) or IDS.fullmatch(bare):
        return False
    if not re.search(r'\s', bare) and not re.match(r'[^\W\d_a-z]|“', bare):
        # A name for the program itself, unless it is what a branch comes to.
        return before[1:] == ['{'] and after[:1] == ['}'] and re.fullmatch(r'[a-z]+', bare) is not None
    return not re.fullmatch(r'[A-Z0-9]+_[A-Z0-9_]+', bare)


# The sounds that come with the program. Their names are names and stay as they
# are; what is said about them is translated. A tag has a place of its own, as
# "light" or "still" are other words elsewhere.
SOUNDS = 'desktop/src/session/library/supplied/text'
TABLES = 'desktop/src/audio/wavetable/supply.rs'
TAG = 'tag'
# In these a heading is the name of a device, or no sound is described at all.
NO_CATEGORIES = ('effects', 'modulators', 'older')
NO_SOUNDS = ('first-patches', 'older-misses')


def sounds(root=ROOT):
    """The categories, tags and lines of the supplied sounds."""
    out = []
    for path in sorted((root/SOUNDS).glob('*.txt')):
        if path.stem in NO_SOUNDS:
            continue
        # Entries are named after the file.
        at = path.relative_to(root).as_posix().replace('/text/', '/')[:-4] + '.rs'
        for n, line in enumerate(path.read_text(encoding='utf-8').splitlines(), 1):
            if line.startswith('== ') and path.stem not in NO_CATEGORIES:
                out.append(Text(line[3:].strip(), None, at, n, ''))
            elif line and line[0] not in '#=* ':
                _, tags, about, *_ = (part.strip() for part in line.split('|'))
                out += [Text(tag, None, at, n, TAG) for tag in tags.split()]
                out.append(Text(about, None, at, n, ''))
    path = root/TABLES
    if path.exists():
        source = path.read_text(encoding='utf-8')
        line = lambda m: source.count('\n', 0, m.start()) + 1  # noqa: E731
        for m in re.finditer(r'^const FAMILIES:[^=]*=\s*(.*?);', source, re.M | re.S):
            out += [Text(text, None, TABLES, line(m), '') for text in re.findall(r'"([^"]+)"', m[1])]
        for m in re.finditer(r'^    \d+ "[^"]+" \[([^\]]*)\]', source, re.M):
            out += [Text(tag, None, TABLES, line(m), TAG) for tag in re.findall(r'"([^"]+)"', m[1])]
    return out


def found(root=ROOT, not_texts=None):
    """Every text for the user, in the order of the files. Names that differ by
    their numbers alone come as one."""
    not_texts = not_texts or NotTexts()
    out = []
    for path, all_ in files(root).items():
        source = (root/path).read_text(encoding='utf-8')
        starts = [m.end() for m in re.finditer('\n', source)]
        whole = not_texts.file(path)
        for i, t in enumerate(all_):
            if t.kind != 'str' or t.text[0] in 'bc':
                continue
            text = value(t.text)
            if not wordy(text):
                continue
            to, part = around(all_, i)
            line = bisect.bisect_right(starts, t.at) + 1
            if NODES.get(to) == part and path.startswith('skia-studio/src/studio/access/') \
                    and all_[max(i - 1, 0)].text in ('(', ','):
                continue
            if to in COUNTS and part and re.fullmatch(r'[a-z][a-z -]*', text):
                out.append(Text(f'{{n}} {text}s', f'{{n}} {text}', path, line, ''))
            elif to == 'counted!' and part in (1, 2):
                if part == 1:
                    many = next(x for x in all_[i + 1:] if x.kind == 'str')
                    out.append(Text(plain(value(many.text)), plain(text), path, line, ''))
            elif path == TWICE:
                if all_[i - 1].kind == 'str':
                    out.append(Text(text, None, path, line, value(all_[i - 1].text)))
            elif to in ('say_as', 'As'):
                if part == 1:
                    place = value(all_[i - 2].text)
                    out.append(Text(text, None, path, line, place))
            elif to in TELLS or to in ('ensure!', 'anyhow!') and part or \
                    not whole and _is_text(all_, i, text, to, part):
                if to != 'texts!' and plain(text) in not_texts.texts:
                    not_texts.used.add(plain(text))
                else:
                    out.append(Text(plain(text), None, path, line, ''))
    return _numbered(out) + sounds(root)


# What puts a text with places together, and as which part the text comes.
FILLS = {'told!': 0, 'said!': 0, 'bail!': 0, 'anyhow!': 0, 'ensure!': 1, 'counted!': 2}


def unfilled(root=ROOT):
    """Texts with places that the macro is not told. The compiler finds these only
    when it builds the program itself, and neither in a check nor for the tests."""
    wrong = []
    for path, all_ in files(root).items():
        source = None
        for i, t in enumerate(all_):
            if t.kind != 'str' or '{' not in t.text:
                continue
            to, part = around(all_, i)
            if FILLS.get(to) != part:
                continue
            begin = next(j for j in range(i, -1, -1) if all_[j].text == to)
            if [x.text for x in all_[max(0, begin - 3):begin]] == ['anyhow', ':', ':']:
                continue
            given, depth, j = set(), 0, i + 1
            while j < len(all_) and depth >= 0:
                sign = all_[j].text if all_[j].kind == 'o' else ''
                if sign == ',' and depth == 0 and all_[j + 1].kind == 'id':
                    given.add(all_[j + 1].text)
                depth += (sign in ('(', '[', '{')) - (sign in (')', ']', '}'))
                j += 1
            needs = {m[2] for m in PLACE.finditer(value(t.text)) if m[2]} - ({'n'} if to == 'counted!' else set())
            if needs - given:
                source = source or (root/path).read_text(encoding='utf-8')
                line = source.count('\n', 0, t.at) + 1
                wrong.append(f'{path}:{line}: say what stands in {{{"}, {".join(sorted(needs - given))}}}')
    return wrong


NUMBER = re.compile(r'\d+(?:\.\d+)?')
NUMBERS = ('n', 'm', 'k')


def numbered(text):
    """“3 Point 1” is “{n} Point {m}”."""
    names = iter(NUMBERS)
    return NUMBER.sub(lambda m: '{' + next(names) + '}', text, count=3)


def _numbered(texts):
    kinds = {}
    for t in texts:
        if t.one is None and '{' not in t.english and NUMBER.search(t.english):
            kinds.setdefault(numbered(t.english), set()).add(t.english)
    out = []
    for t in texts:
        form = numbered(t.english) if t.one is None and '{' not in t.english else ''
        out.append(t._replace(english=form) if len(kinds.get(form, ())) >= 3 else t)
    return out

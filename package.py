"""Package the offline editor and its corresponding sources."""
# SPDX-License-Identifier: GPL-3.0-or-later
import base64
import json
from pathlib import Path
import xml.etree.ElementTree as ET
from zipfile import ZIP_DEFLATED, ZipFile

root = Path(__file__).resolve().parent
out = root / 'dist'
out.mkdir(exist_ok=True)
icon = json.loads((root/'t3.json').read_text())['iconPath']
svg = (root/icon).read_bytes()
tree = ET.fromstring(svg)
assert tree.tag.endswith('}svg')
assert not any(el.tag.endswith('script') for el in tree.iter())
html = (root/'index.html').read_text()
assert icon in html
html = html.replace(icon, 'data:image/svg+xml;base64,' + base64.b64encode(svg).decode())
for name, marker, tag in [
    ('style.css', '<link rel="stylesheet" href="style.css">', 'style'),
    ('engine.js', '<script src="engine.js"></script>', 'script'),
    ('ui.js', '<script src="ui.js"></script>', 'script')
]:
    source = (root/name).read_text()
    if html.count(marker) != 1 or f'</{tag}>' in source.lower():
        raise ValueError(f'Check inline packaging of {name}')
    html = html.replace(marker, f'<{tag}>\n{source}\n</{tag}>')
html = html.replace('<html lang="en">', '<html lang="en">\n<!-- TrackCraft contributors, GPL-3.0-or-later. License included below. -->')
html += '\n<!--\n' + (root/'LICENSE').read_text().replace('-->', '-- >') + '\n-->\n'
(out/'TrackCraft.html').write_text(html)
include = ['index.html','style.css','engine.js','ui.js','LICENSE','README.md','package.py',
           'trackcraft','install-linux','.gitignore','t3.json',icon,'CONTRIBUTING.md']
for folder in ['docs','tests','tools','bridge','native','desktop','skia-studio','.github']:
    for path in (root/folder).rglob('*'):
        if not path.is_file() or path.is_symlink() or {'target','__pycache__'}.intersection(path.parts):
            continue
        if path.suffix in ('.md','.c','.h','.cpp','.rs','.mjs','.js','.sh','.py','.toml','.lock','.yaml','.yml','.ttl','.json','.nml') or path.name in ('build-link','deck-engine','.gitignore'):
            include.append(str(path.relative_to(root)))
with ZipFile(out/'TrackCraft-linux-source.zip','w',compression=ZIP_DEFLATED) as release:
    for name in sorted(set(include)):
        release.write(root/name,'TrackCraft/'+name)
print('Packaged offline HTML and', len(include), 'source files')

# A runnable Linux bundle also contains all corresponding application source.
# Leave optional SDK-dependent helpers and plugins out of distributed binaries.
import os
native_binary = os.environ.get("TRACKCRAFT_NATIVE")
if native_binary:
    editor = Path(os.environ.get('TRACKCRAFT_SKIA',root/'skia-studio/target/release/trackcraft-skia')).resolve(strict=True)
    if editor.name != 'trackcraft-skia' or not os.access(editor, os.X_OK):
        raise ValueError('Build the native editor or set TRACKCRAFT_SKIA')
    licenses = list((editor.parent/'build').glob('skia-bindings-*/out/skia/LICENSE_SKIA'))
    if not licenses:
        raise ValueError('Skia license missing from release build')
    binary = Path(native_binary).resolve(strict=True)
    if binary.name != 'trackcraft-native' or not os.access(binary, os.X_OK):
        raise ValueError("Set TRACKCRAFT_NATIVE to the executable cargo release build")
    with ZipFile(out/'TrackCraft-linux-x86_64.zip','w',compression=ZIP_DEFLATED) as bundle:
        for name in sorted(set(include)):
            bundle.write(root/name,'TrackCraft/'+name)
        bundle.write(binary,'TrackCraft/trackcraft-native')
        bundle.write(licenses[0],'TrackCraft/LICENSE_SKIA')
        bundle.write(editor,'TrackCraft/trackcraft-skia')
        bundle.write(out/'TrackCraft.html','TrackCraft/TrackCraft.html')
    print('Packaged Linux release with source and native executable')

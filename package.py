"""Create the portable HTML and an editable source release, without a server."""
# SPDX-License-Identifier: GPL-3.0-or-later
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile

root = Path(__file__).resolve().parent
out = root / 'dist'
out.mkdir(exist_ok=True)
html = (root/'index.html').read_text()
for name, marker, tag in [
    ('style.css', '<link rel="stylesheet" href="style.css">', 'style'),
    ('engine.js', '<script src="engine.js"></script>', 'script'),
    ('ui.js', '<script src="ui.js"></script>', 'script')
]:
    source = (root/name).read_text()
    if html.count(marker) != 1 or f'</{tag}>' in source.lower():
        raise ValueError(f'Check inline packaging of {name}')
    html = html.replace(marker, f'<{tag}>\n{source}\n</{tag}>')
html = html.replace('<html lang="en">', '<html lang="en">\n<!-- TrackCraft contributors, GPL-3.0-or-later. Full license included below. -->')
html += '\n<!--\n' + (root/'LICENSE').read_text().replace('-->', '-- >') + '\n-->\n'
(out/'TrackCraft.html').write_text(html)
with ZipFile(out/'TrackCraft-linux-source.zip','w',compression=ZIP_DEFLATED) as release:
    for name in ('index.html','style.css','engine.js','ui.js','LICENSE','README.md','package.py',
                 'tests/check.mjs','trackcraft','.gitignore'):
        release.write(root/name,'TrackCraft/'+name)
print('Created portable HTML and Linux source archive')

"""Check archives, the SVG and installed application in a disposable XDG tree."""
# SPDX-License-Identifier: GPL-3.0-or-later
import json
import os
from pathlib import Path
import subprocess
import tempfile
import zipfile

base=Path(__file__).resolve().parents[1]
def test_package():
    dist=base/'dist'
    with zipfile.ZipFile(dist/'TrackCraft-linux-source.zip') as src, zipfile.ZipFile(dist/'TrackCraft-linux-x86_64.zip') as release:
        assert src.testzip() is None and release.testzip() is None
        assert set(release.namelist())-set(src.namelist())=={'TrackCraft/LICENSE_SKIA','TrackCraft/TrackCraft.html','TrackCraft/trackcraft-native','TrackCraft/trackcraft-skia'}
        tracked=subprocess.check_output(['git','ls-files','-z'],cwd=base).decode().split(chr(0))
        for file in filter(None,tracked):
            assert src.read('TrackCraft/'+file)==(base/file).read_bytes(),file
        for name in src.namelist():
            assert name.startswith('TrackCraft/') and not {'..','.work','.git','target','dist','__pycache__'}.intersection(Path(name).parts)
            assert src.read(name)==release.read(name)
        for item in release.infolist():
            assert os.fsencode(Path.home()) not in release.read(item),item.filename
        for file in ['trackcraft','trackcraft-native','trackcraft-skia','install-linux','bridge/deck-engine','bridge/build-link']:
            assert release.getinfo('TrackCraft/'+file).external_attr >> 16 & 0o111,file
        with tempfile.TemporaryDirectory() as tmp:
            release.extractall(tmp)
            root=Path(tmp)/'TrackCraft'
            cli=root/'trackcraft-native'
            cli.chmod(0o700)
            assert subprocess.run([cli,'--help'],capture_output=True).returncode==0
            data=Path(tmp)/'Application Data'
            env=dict(os.environ,XDG_DATA_HOME=str(data))
            for _ in range(2):
                subprocess.run(['sh',root/'install-linux'],check=True,env=env)
            icon=Path(json.loads((root/'t3.json').read_text())['iconPath'])
            assert icon==Path('assets/trackcraft.svg')
            assert (root/icon).read_bytes()==(data/'icons/hicolor/scalable/apps/trackcraft.svg').read_bytes()
            assert os.access(data/'trackcraft/trackcraft',os.X_OK)
            assert not (data/'trackcraft/index.html').exists()
            installed=data/'trackcraft/trackcraft-skia'
            assert os.access(installed,os.X_OK) and installed.read_bytes()==(root/'trackcraft-skia').read_bytes()
            assert f'Exec="{installed}" %f' in (data/'applications/trackcraft.desktop').read_text()
            assert (data/'trackcraft/LICENSE_SKIA').read_bytes()==(root/'LICENSE_SKIA').read_bytes()
            classic=data/'trackcraft/trackcraft-desktop'
            classic.write_bytes(b'previous editor')
            classic.chmod(0o755)
            subprocess.run(['sh',root/'install-linux'],check=True,env=env)
            assert classic.read_bytes()==b'previous editor'
            assert f'Exec="{classic}" %f' in (data/'applications/trackcraft-classic.desktop').read_text()
            assert f'Exec="{installed}" %f' in (data/'applications/trackcraft.desktop').read_text()
            assert (root/'TrackCraft.html').read_bytes()==(dist/'TrackCraft.html').read_bytes()
    print('PASS archives, corresponding source, private path check, launcher, CLI, XDG install and SVG')
if __name__=='__main__':
    test_package()

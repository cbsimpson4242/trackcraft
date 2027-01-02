"""Manual integration check with effects that are installed in both formats.

  python3 tests/plugins.py FOLDER NAME=ID [NAME=ID ...]

FOLDER has clap/NAME.clap and vst3/NAME.vst3 in it, and ID is the one of the CLAP
plugin. The first effect has to sound alike in both formats, and to change a
sine.
"""
# SPDX-License-Identifier: GPL-3.0-or-later
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

def pcm(path):
    return subprocess.check_output(['ffmpeg','-v','error','-i',path,'-f','f32le','-ar','48000','-ac','2','-'])

if len(sys.argv)<3 or not all('=' in a for a in sys.argv[2:]):
    sys.exit(__doc__)
root=Path(sys.argv[1]).resolve()
effects=[a.split('=',1) for a in sys.argv[2:]]
with TemporaryDirectory() as folder:
    source=Path(folder)/'input.wav'
    subprocess.run(['ffmpeg','-v','error','-f','lavfi','-i','sine=440:duration=2.119','-af','volume=6',
                    '-ar','48000','-ac','2',source],check=True)
    original=pcm(source)
    outputs={}
    for name,ident in effects:
        for kind in ['clap','vst3']:
            target=Path(folder)/f'{name}-{kind}.wav'
            plugin=root/kind/f'{name}.{kind}'
            cmd=[sys.executable,'tools/print_fx.py',plugin,source,target]
            if kind=='clap':
                cmd+=['--id',ident]
            subprocess.run(cmd,check=True)
            signal=pcm(target)
            assert len(signal)==len(original) and any(signal)
            outputs[kind]=signal
            print(name, kind, len(signal)//8, 'frames')
            assert subprocess.run(cmd,capture_output=True).returncode!=0
            assert signal==pcm(target)
        if name==effects[0][0]:
            assert outputs['clap']==outputs['vst3'] and outputs['clap']!=original
            print('PASS matching processed samples across plugin formats')

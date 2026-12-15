"""Manual integration check with the separately installed Zam plugins 4.2."""
# SPDX-License-Identifier: GPL-3.0-or-later
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

def pcm(path):
    return subprocess.check_output(['ffmpeg','-v','error','-i',path,'-f','f32le','-ar','48000','-ac','2','-'])

root=Path(sys.argv[1]).resolve()
with TemporaryDirectory() as folder:
    source=Path(folder)/'input.wav'
    subprocess.run(['ffmpeg','-v','error','-f','lavfi','-i','sine=440:duration=2.119','-af','volume=6',
                    '-ar','48000','-ac','2',source],check=True)
    original=pcm(source)
    outputs={}
    for name in ['ZaMultiCompX2','ZaMaximX2']:
        for kind in ['clap','vst3']:
            target=Path(folder)/f'{name}-{kind}.wav'
            plugin=root/kind/f'{name}.{kind}'
            cmd=[sys.executable,'tools/print_fx.py',plugin,source,target]
            if kind=='clap':
                cmd+=['--id','com.zamaudio.'+name]
            subprocess.run(cmd,check=True)
            signal=pcm(target)
            assert len(signal)==len(original) and any(signal)
            outputs[kind]=signal
            print(name, kind, len(signal)//8, 'frames')
            assert subprocess.run(cmd,capture_output=True).returncode!=0
            assert signal==pcm(target)
        if name=='ZaMultiCompX2':
            assert outputs['clap']==outputs['vst3'] and outputs['clap']!=original
            print('PASS matching processed samples across plugin formats')

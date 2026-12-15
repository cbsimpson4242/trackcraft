# SPDX-License-Identifier: GPL-3.0-or-later
"""Compare the native and Web Audio room send on the same file."""
import array
import math
from pathlib import Path
import subprocess
import sys

def pcm(path):
    data=subprocess.check_output(['ffmpeg','-v','error','-i',path,'-f','f32le','-'])
    return array.array('f',data)

folder=Path(sys.argv[2])
wav=folder/'native-room.wav'
subprocess.run([sys.argv[1],'render',folder/'Room.trackcraft','--quiet','--bits','32f',
                '-o',wav,'--overwrite'],check=True,stdout=subprocess.DEVNULL)
a,b=pcm(wav),pcm(folder/'Room.wav')
assert len(a)==len(b)
err=math.sqrt(sum((l-r)**2 for l,r in zip(a,b))/sum(r*r for r in b))
print('Room send relative RMS error',err)
assert err<0.005

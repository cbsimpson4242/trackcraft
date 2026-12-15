# SPDX-License-Identifier: GPL-3.0-or-later
"""Exercise the streaming path with a full hour of overlapping synthetic music."""
import json
import os
from pathlib import Path
import subprocess
import tempfile
import sys

def run(*cmd):
    return subprocess.check_output(cmd,text=True,timeout=380)
binary=Path(sys.argv[1]).resolve()
demo=Path(sys.argv[2]).resolve()
with tempfile.TemporaryDirectory() as folder:
    os.chdir(folder)
    for i,speed in enumerate([1,1.05,.95]):
        run('ffmpeg','-nostdin','-loglevel','error','-stream_loop','-1','-i',demo,
            '-t','311','-af',f'asetrate={int(48000*speed)},aresample=44100','-c:a','flac',f'part{i}.flac')
    items=[{'file':f'part{i%3}.flac','duration':310 if i<11 else 300} for i in range(12)]
    Path('show.json').write_text(json.dumps(dict(sequence=items,crossfade=10)))
    run(binary,'render','show.json','--quiet','--bits','16','--rate','48000','--report','report.json','-o','show.wav')
    report=json.loads(Path('report.json').read_text())
    assert report['frames']==3600*48000,report
    assert report['peakConcurrentDecoders']>=2 and report['loudness']['clippedSamples']==0,report
    assert float(run('ffprobe','-v','error','-show_entries','format=duration','-of','csv=p=0','show.wav'))==3600
    result=subprocess.run(['ffmpeg','-nostdin','-hide_banner','-i','show.wav','-af','silencedetect=noise=-65dB:d=1','-f','null','-'],
                          text=True,stderr=subprocess.PIPE,check=True,timeout=120)
    assert 'silence_start' not in result.stderr,result.stderr[-500:]
    print(json.dumps(report,indent=2))

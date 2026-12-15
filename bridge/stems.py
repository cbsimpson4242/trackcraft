#!/usr/bin/env python3
"""Convert a DeckCraft stems folder to one four-track session."""
# SPDX-License-Identifier: GPL-3.0-or-later
import argparse
from pathlib import Path
import subprocess
import sys
import tempfile
sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'tools'))
import trackcraft_io as tc

def convert(folder,dest,bpm,start=0,duration=601,rate=44100):
    if not 0<=start<=86400 or not .025<=duration<=601:
        raise ValueError('Invalid start or duration in seconds')
    if not 40<=bpm<=240:
        raise ValueError('Choose 40–240 BPM')
    tracks=[]
    sources=[]
    with tempfile.TemporaryDirectory() as tmp:
        for i,part in enumerate(('vocals','melody','bass','drums')):
            src=next((folder/(part+ext) for ext in ('.mp3','.wav','.flac') if (folder/(part+ext)).is_file()),None)
            if not src:
                raise ValueError('Missing '+part)
            tmpwav=Path(tmp)/(part+'.wav')
            subprocess.run(['ffmpeg','-nostdin','-loglevel','error','-protocol_whitelist','file','-ss',str(start),'-i',str(src.absolute()),
                            '-vn','-t',str(duration),'-ar',str(rate),'-ac','2','-c:a','pcm_s16le',str(tmpwav)],check=True,timeout=180)
            audio=tc.read_wav(tmpwav.read_bytes())
            sources.append(audio)
            length=audio.seconds*bpm/60
            clip=dict(source=i,name=part.title(),start=0,length=length,repeats=1)
            tracks.append(dict(**clip,color=tc.COLORS[i],volume=.75,pan=0,mute=False,solo=False,devices=[],
                clips=[dict(**clip,duration=length,offset=0,fadeIn=0,fadeOut=0,reverse=False,stretch=False,gain=1,pitch=0)]))
    tc.write_project(dest,dict(name='DJ stems',bpm=bpm,loop=False,master=.8,tracks=tracks,markers=[]),sources)
if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('folder',type=Path)
    parser.add_argument('output',type=Path)
    parser.add_argument('--bpm',required=True,type=float)
    parser.add_argument('--start',type=float,default=0)
    parser.add_argument('--duration',type=float,default=601)
    parser.add_argument('--rate',type=int,choices=[22050,32000,44100,48000],default=44100)
    args=parser.parse_args()
    convert(args.folder,args.output,args.bpm,args.start,args.duration,args.rate)

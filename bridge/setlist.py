#!/usr/bin/env python3
"""Prepare an ordered playlist of a DJ library (NML) for the disk-streaming Linux mixer."""
# SPDX-License-Identifier: GPL-3.0-or-later
import argparse
import json
import math
import os
from pathlib import Path
import subprocess
import sys
sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'tools'))
import dj
from trackcraft_io import atomic_write, check, finite

def ordered(root, crate):
    matches=[keys for name,keys in dj.crates(root) if name==crate]
    check(len(matches)==1 and matches[0],'Choose one nonempty playlist by its full path')
    library={t['key'].casefold():t for t in dj.collection(root)}
    for key in matches[0]:
        item=library.get(key.casefold())
        check(item and item['file'], 'Missing track reference in collection')
        yield item

def prepare(nml, crate, folder, out, bpm, overlap, allow_zero):
    finite(bpm,40,240,'Target BPM')
    finite(overlap,0,64,'Overlap in bars')
    check(folder.is_dir(),'Choose a local music folder')
    items=list(ordered(dj.load_nml(nml),crate))
    names={item['file'].casefold():[] for item in items}
    root=folder.resolve()
    for audio in root.rglob('*'):
        key=audio.name.casefold()
        if key in names and audio.is_file() and not audio.is_symlink() and audio.resolve().is_relative_to(root):
            names[key].append(audio)
    seq=[]
    for t in items:
        source=names[t['file'].casefold()]
        check(len(source)==1, f"Need one local copy of {t['file']}, found {len(source)}")
        tempo=finite(t['bpm'],40,240,'Source BPM')
        grid=next((c['start_seconds'] for c in t['cues'] if c['type']=='grid' and c['start_seconds']>=0),None)
        check(grid is not None or allow_zero,f"{t['file']} has no grid. Check the downbeat before using --allow-zero")
        cue=grid or 0
        seconds=float(subprocess.check_output(['ffprobe','-v','error','-protocol_whitelist','file',
            '-show_entries','format=duration','-of','csv=p=0',source[0]],timeout=12,text=True))
        bars=math.floor((seconds-cue)*tempo/240+1e-7)
        check(bars>=max(1,2*overlap),f"{t['file']} too short for that overlap")
        seq.append(dict(file=os.path.relpath(source[0],out.parent),cue=cue,sourceBpm=tempo,duration=4*bars))
    mix=dict(format='trackcraft-playlist',version=1,name='Practice set',bpm=bpm,units='beats',
             crossfade=overlap*4,stretch=True,master=.7,sequence=seq)
    atomic_write(out,[json.dumps(mix,allow_nan=False,indent=2).encode()])
    print(len(seq),'tracks,',sum(c['duration'] for c in seq)//4-(len(seq)-1)*overlap,'bars')

if __name__=='__main__':
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('collection',type=Path)
    p.add_argument('playlist')
    p.add_argument('folder',type=Path)
    p.add_argument('out',type=Path)
    p.add_argument('--bpm',type=float,required=True)
    p.add_argument('--overlap',type=int,default=8)
    p.add_argument('--allow-zero',action='store_true')
    a=p.parse_args()
    try:
        prepare(a.collection,a.playlist,a.folder,a.out,a.bpm,a.overlap,a.allow_zero)
    except (OSError,ValueError,subprocess.SubprocessError) as exc:
        p.error(str(exc))

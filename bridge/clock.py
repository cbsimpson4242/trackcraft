#!/usr/bin/env python3
"""Optional one-way clock bridge from DeckCraft or from the shared beat of a local network. Linux only."""
# SPDX-License-Identifier: GPL-3.0-or-later
import argparse
import json
import math
import os
from pathlib import Path
import subprocess
import sys
import time

class DeckClock:
    def __init__(self):
        self.analysis = {}

    def feed(self, obj):
        if obj.get('event') in ('loaded','unloaded'):
            self.analysis.pop(obj['deck'],None)
        if obj.get('event')=='analysis':
            self.analysis[obj['deck']]=(obj.get('bpm'),obj.get('firstBeat'),obj.get('path'))
        if obj.get('event')!='state':
            return
        decks=list(enumerate(obj['decks']))
        decks.sort(key=lambda pair: not pair[1].get('leader'))
        for index,deck in decks:
            if not deck.get('playing') or not deck.get('bpm'):
                continue
            original,first,path=self.analysis.get(index,(None,None,None))
            if original is None or first is None or path!=deck.get('path'):
                continue
            phase=((deck['position']-first)*original/60)%1
            return dict(at=round(time.time()*1000),bpm=deck['bpm'],phase=phase,source='DeckCraft',quantum=1)

def write_clock(out, event):
    if not event or not (40 <= event['bpm'] <= 240 and math.isfinite(event['phase'])):
        return
    msg={name:event[name] for name in ('at','bpm','phase','source','quantum')}
    out.seek(0)
    out.write(json.dumps(msg,allow_nan=False).encode().ljust(256))
    out.flush()

def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('mode',choices=['deck','link','events'])
    parser.add_argument('args',nargs=argparse.REMAINDER)
    args=parser.parse_args()
    # No media paths, controller IDs, library metadata or network endpoints
    # are written. Exclusive creation prevents overwriting an unrelated file.
    os.umask(0o077)
    clock=Path(os.environ.get('TRACKCRAFT_CLOCK','trackcraft-clock.json')).absolute()
    reader=DeckClock()
    child=None
    if args.mode=='deck':
        command=[os.environ['TRACKCRAFT_ENGINE'],*args.args]
        if os.path.samefile(command[0],__file__):
            raise SystemExit('Select the original engine, not this bridge')
    elif args.mode=='link':
        command=[str(Path(__file__).with_name('trackcraft-link')),'--listen']
    try:
        with clock.open('xb') as out:
            print('Read-only tempo file:',clock,file=sys.stderr)
            if args.mode=='events':
                stream=sys.stdin.buffer
            else:
                child=subprocess.Popen(command,stdout=subprocess.PIPE)
                stream=child.stdout
            try:
                for line in stream:
                    if args.mode=='deck':
                        sys.stdout.buffer.write(line)
                        sys.stdout.buffer.flush()
                    if len(line)>16777216:
                        continue
                    try:
                        obj=json.loads(line)
                        write_clock(out,obj if args.mode=='link' else reader.feed(obj))
                    except (ValueError,KeyError,TypeError,AttributeError,ArithmeticError):
                        continue
                    except OSError:
                        if args.mode!='deck':
                            raise
            finally:
                if child and child.poll() is None:
                    try:
                        child.wait(timeout=.5)
                    except subprocess.TimeoutExpired:
                        child.terminate()
                        try:
                            child.wait(timeout=2)
                        except subprocess.TimeoutExpired:
                            child.kill()
                            child.wait()
            return child.returncode if child else 0
    except FileExistsError:
        raise SystemExit('Clock file exists. Choose a fresh TRACKCRAFT_CLOCK path.')

if __name__=='__main__':
    sys.exit(main())

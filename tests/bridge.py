# SPDX-License-Identifier: GPL-3.0-or-later
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from zipfile import ZipFile

ROOT=Path(__file__).resolve().parents[1]
sys.path.insert(0,str(ROOT/'tools'))
import trackcraft_io as tc

class BridgeTest(unittest.TestCase):
    def setUp(self):
        tmp=tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root=Path(tmp.name)
    def test_wrapper(self):
        out=self.root/'clock.json'
        env={**os.environ,'TRACKCRAFT_ENGINE':sys.executable,'TRACKCRAFT_CLOCK':str(out)}
        events=[dict(event='analysis',deck=0,path='x',bpm=120,firstBeat=.125),
                dict(event='state',decks=[dict(playing=True,bpm=124,path='x',position=4.25)])]
        data=''.join(json.dumps(e)+'\n' for e in events)
        result=subprocess.run([ROOT/'bridge/deck-engine','-c','import sys;print(sys.stdin.read(),end="")'],
                              input=data,env=env,text=True,check=True,capture_output=True,timeout=4)
        self.assertEqual(result.stdout,data)
        stamp=json.loads(out.read_bytes())
        self.assertEqual(stamp['phase'],.25)
        self.assertEqual(stamp['bpm'],124)
        self.assertNotIn('path',stamp)
        self.assertEqual(out.stat().st_mode & 0o077,0)
    def test_stems(self):
        for stem in ['drums','melody','bass','vocals']:
            subprocess.run(['ffmpeg','-nostdin','-loglevel','error','-f','lavfi','-i','sine=duration=0.35',self.root/(stem+'.mp3')],check=True)
        project=self.root/'DJ.trackcraft'
        subprocess.run([sys.executable,ROOT/'bridge/stems.py',self.root,project,'--bpm','125'],check=True)
        m,sources=tc.read_project(project)
        self.assertEqual(len(sources),4)
        self.assertEqual(m['tracks'][0]['name'],'Vocals')
    def test_ordered_set(self):
        xml=(ROOT/'tools/tests/fixtures/sample.nml').read_text()
        entry='<ENTRY><PRIMARYKEY TYPE="TRACK" KEY="disk/:music/:tone-two.wav"></PRIMARYKEY></ENTRY>'
        xml=xml.replace('</PLAYLIST>',entry+'</PLAYLIST>').replace('ENTRIES="1"','ENTRIES="2"')
        nml=self.root/'set.nml'
        nml.write_text(xml)
        for name in ['one','two']:
            subprocess.run(['ffmpeg','-v','error','-f','lavfi','-i','sine=duration=10',
                            self.root/('tone-'+name+'.wav')],check=True)
        out=self.root/'practice.json'
        cmd=[sys.executable,ROOT/'bridge/setlist.py',nml,'Sets/Warmup',self.root,out,'--bpm','120','--overlap','1']
        self.assertNotEqual(subprocess.run(cmd,capture_output=True).returncode,0)
        self.assertFalse(out.exists())
        subprocess.run(cmd+['--allow-zero'],check=True)
        obj=json.loads(out.read_text())
        self.assertEqual([s['duration'] for s in obj['sequence']],[16,20])
        self.assertEqual([s['cue'] for s in obj['sequence']],[.5,0])
        self.assertEqual(obj['crossfade'],4)
        if os.environ.get('TRACKCRAFT_NATIVE'):
            report=json.loads(subprocess.check_output([os.environ['TRACKCRAFT_NATIVE'],'render',out,'-o',self.root/'practice.wav','--quiet']))
            self.assertEqual(report['frames'],16*48000)
            self.assertEqual(report['clips'],2)

    def test_browser_exchange(self):
        path=os.environ.get('ARTIFACTS')
        if not path:self.skipTest('Set ARTIFACTS after the Chromium test')
        a=Path(path)/'Test.trackcraft'
        m,sources=tc.read_project(a)
        self.assertTrue(m['tracks'][0]['instrument']['notes'])
        with ZipFile(Path(path)/'Test.zip') as z:
            self.assertIsNone(z.testzip())
            self.assertEqual(len(z.namelist()),3)
        for op,src,dst in [('export',a,self.root/'test.dawproject'),('import',self.root/'test.dawproject',self.root/'test.trackcraft')]:
            subprocess.run([sys.executable,ROOT/'tools/dawproject.py',op,src,dst],check=True)
        out,s=tc.read_project(self.root/'test.trackcraft')
        self.assertEqual(len(out['tracks']),3)
        self.assertEqual(out['bpm'],m['bpm'])

if __name__=='__main__':unittest.main()

"""Tests for the TrackCraft command-line tools. Python 3 standard library only.

Run from the repository root:
    python3 -m unittest discover -s tools/tests -v

Plugin tests compile small fixtures with cc and skip if no C compiler is
available; FFmpeg tests skip if ffmpeg/ffprobe are missing. Everything is
written to temporary folders that are removed afterwards.
"""
# SPDX-License-Identifier: GPL-3.0-or-later
import array
import io
import json
import math
import os
import shutil
import subprocess
import sys
import tempfile
import unittest
import zipfile
from contextlib import redirect_stderr, redirect_stdout

HERE = os.path.dirname(os.path.abspath(__file__))
TOOLS = os.path.dirname(HERE)
FIX = os.path.join(HERE, 'fixtures')
sys.path.insert(0, TOOLS)
import trackcraft_io as tc  # noqa: E402
import dawproject  # noqa: E402
import plugins  # noqa: E402
import dj  # noqa: E402

CC = shutil.which('cc') or shutil.which('gcc')
FFMPEG = shutil.which('ffmpeg') and shutil.which('ffprobe')


def tone(freq, rate, seconds, amp=.5, phase=0.0):
    n = int(rate * seconds)
    return array.array('f', (amp * math.sin(2 * math.pi * freq * i / rate + phase) for i in range(n)))


def sample_project(path):
    rate = 22050
    mono = tc.Source(rate, [tone(220, rate, 1.0)])
    stereo = tc.Source(rate, [tone(330, rate, 2.0), tone(440, rate, 2.0, .25)])
    bpm = 120.0
    manifest = {
        'name': 'Round trip', 'bpm': bpm, 'loop': True, 'master': .9,
        'markers': [{'beat': 0.0, 'name': 'Intro'}, {'beat': 8.0, 'name': 'Drop'}],
        'tracks': [
            {'name': 'Bass', 'color': '#ff8a3d', 'volume': .8, 'pan': -.5, 'mute': False, 'solo': False,
             'devices': [{'type': 'filter', 'enabled': True, 'params': {'cutoff': 800}}],
             'source': 0, 'start': 0.0, 'length': 2.0, 'repeats': 4,
             'clips': [
                 {'source': 0, 'start': 0.0, 'length': 2.0, 'offset': 0.0, 'duration': 2.0, 'repeats': 4,
                  'fadeIn': 0.0, 'fadeOut': .25, 'gain': 1.0, 'pitch': 0.0, 'reverse': False,
                  'stretch': False, 'name': 'Bass A'},
                 {'source': 0, 'start': 12.0, 'length': 2.0, 'offset': .5, 'duration': 1.0, 'repeats': 2,
                  'fadeIn': .125, 'fadeOut': 0.0, 'gain': .5, 'pitch': 2.0, 'reverse': True,
                  'stretch': True, 'name': 'Bass B'}],
             'automation': [{'beat': 0.0, 'value': .2}, {'beat': 4.0, 'value': 1.0}]},
            {'name': 'Pad', 'color': '#41d6c3', 'volume': .6, 'pan': .25, 'mute': True, 'solo': False,
             'devices': [], 'source': 1, 'start': 4.0, 'length': 4.0, 'repeats': 1},
        ]}
    tc.write_project(path, manifest, [mono, stereo])
    return manifest, [mono, stereo]


def quiet(fn, *args, **kw):
    out, err = io.StringIO(), io.StringIO()
    with redirect_stdout(out), redirect_stderr(err):
        code = fn(*args, **kw)
    return code, out.getvalue(), err.getvalue()


class Base(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory(prefix='tc-tools-test-')
        self.tmp = self._tmp.name

    def tearDown(self):
        self._tmp.cleanup()

    def p(self, name):
        return os.path.join(self.tmp, name)


class TrackcraftFormat(Base):
    def test_project_round_trip_bytes(self):
        manifest, sources = sample_project(self.p('a.trackcraft'))
        m2, s2 = tc.read_project(self.p('a.trackcraft'))
        self.assertEqual(m2['tracks'][0]['clips'][1]['name'], 'Bass B')
        self.assertEqual(s2[1].channels[1], sources[1].channels[1])
        with open(self.p('a.trackcraft'), 'rb') as fh:
            self.assertEqual(fh.read(8), b'TRKCRF01')

    def test_rejects_bad_files(self):
        with open(self.p('bad.trackcraft'), 'wb') as fh:
            fh.write(b'NOTMAGIC' + b'\0' * 8)
        with self.assertRaises(tc.FormatError):
            tc.read_project(self.p('bad.trackcraft'))
        sample_project(self.p('a.trackcraft'))
        with open(self.p('a.trackcraft'), 'ab') as fh:
            fh.write(b'junk')
        with self.assertRaises(tc.FormatError):
            tc.read_project(self.p('a.trackcraft'))

    def test_refuses_overwrite(self):
        sample_project(self.p('a.trackcraft'))
        with self.assertRaises(FileExistsError):
            sample_project(self.p('a.trackcraft'))

    def test_wav_round_trip(self):
        src = tc.Source(44100, [tone(100, 44100, .1), tone(200, 44100, .1)])
        back = tc.read_wav(tc.wav_bytes(src))
        self.assertEqual(back.rate, 44100)
        self.assertEqual(back.channels, src.channels)


class DawProject(Base):
    def test_round_trip(self):
        manifest, sources = sample_project(self.p('a.trackcraft'))
        warn = dawproject.Warnings(quiet=True)
        dawproject.export(self.p('a.trackcraft'), self.p('a.dawproject'), warn)
        self.assertTrue(any('device' in w for w in warn.items), warn.items)
        self.assertTrue(any('reverse' in w for w in warn.items), warn.items)
        with zipfile.ZipFile(self.p('a.dawproject')) as zf:
            names = set(zf.namelist())
            self.assertIn('project.xml', names)
            self.assertIn('metadata.xml', names)
            root = tc.safe_xml(zf.read('project.xml'), 'project.xml')
        self.assertEqual(root.find('Transport/Tempo').get('value'), '120.0')
        self.assertEqual(len(list(root.iter('Clip'))), 3)

        warn2 = dawproject.Warnings(quiet=True)
        dawproject.import_(self.p('a.dawproject'), self.p('b.trackcraft'), warn2)
        m2, s2 = tc.read_project(self.p('b.trackcraft'))
        self.assertEqual(m2['name'], 'Round trip')
        self.assertEqual(m2['bpm'], 120.0)
        self.assertTrue(m2['loop'])
        self.assertAlmostEqual(m2['master'], .9)
        self.assertEqual(m2['markers'], manifest['markers'])
        self.assertEqual(len(s2), 2)
        for a, b in zip(sources, s2):
            self.assertEqual(a.rate, b.rate)
            self.assertEqual(a.channels, b.channels)
        t0, t1 = m2['tracks']
        self.assertEqual(t0['name'], 'Bass')
        self.assertAlmostEqual(t0['volume'], .8)
        self.assertAlmostEqual(t0['pan'], -.5)
        self.assertEqual(t0['devices'], manifest['tracks'][0]['devices'])
        self.assertEqual(t0['automation'], manifest['tracks'][0]['automation'])
        for want, got in zip(manifest['tracks'][0]['clips'], t0['clips']):
            for key in tc.CLIP_KEYS:
                if isinstance(want[key], float):
                    self.assertAlmostEqual(got[key], want[key], msg=key)
                else:
                    self.assertEqual(got[key], want[key], msg=key)
        self.assertTrue(t1['mute'])
        self.assertAlmostEqual(t1['pan'], .25)
        self.assertEqual(t1['clips'][0]['start'], 4.0)
        self.assertEqual(t1['clips'][0]['repeats'], 1)

    def test_strict_mode_writes_nothing_on_loss(self):
        sample_project(self.p('a.trackcraft'))
        code, _, err = quiet(dawproject.main, ['export', '--strict', self.p('a.trackcraft'), self.p('x.dawproject')])
        self.assertEqual(code, 3)
        self.assertFalse(os.path.exists(self.p('x.dawproject')))
        self.assertIn('WARNING', err)

    def _zip(self, name, members, project=None):
        with zipfile.ZipFile(self.p(name), 'w') as zf:
            if project is not None:
                zf.writestr('project.xml', project)
            for k, v in members.items():
                zf.writestr(k, v)
        return self.p(name)

    def test_rejects_path_traversal(self):
        bad = self._zip('t.dawproject', {'../evil.wav': b'x'}, '<Project/>')
        code, _, err = quiet(dawproject.main, ['import', bad, self.p('o.trackcraft')])
        self.assertEqual(code, 2)
        self.assertIn('unsafe archive path', err)

    def test_rejects_absolute_reference(self):
        xml = ('<Project version="1.0"><Structure><Track id="t" name="A"><Channel id="c" role="regular"/></Track>'
               '</Structure><Arrangement><Lanes timeUnit="beats"><Lanes track="t"><Clips><Clip time="0" '
               'duration="4"><Audio channels="1" sampleRate="8000" duration="1"><File path="/etc/passwd"/>'
               '</Audio></Clip></Clips></Lanes></Lanes></Arrangement></Project>')
        bad = self._zip('abs.dawproject', {}, xml)
        code, _, err = quiet(dawproject.main, ['import', bad, self.p('o.trackcraft')])
        self.assertEqual(code, 2, err)
        self.assertIn('unsafe archive path', err)

    def test_rejects_entities(self):
        xml = '<?xml version="1.0"?><!DOCTYPE x [<!ENTITY a "aaaa">]><Project>&a;</Project>'
        bad = self._zip('e.dawproject', {}, xml)
        code, _, err = quiet(dawproject.main, ['import', bad, self.p('o.trackcraft')])
        self.assertEqual(code, 2)
        self.assertIn('DTD', err)

    def test_rejects_compression_bomb(self):
        with zipfile.ZipFile(self.p('bomb.dawproject'), 'w', compression=zipfile.ZIP_DEFLATED) as zf:
            zf.writestr('project.xml', '<Project/>')
            zf.writestr('audio/zero.wav', b'\0' * (8 << 20))
        code, _, err = quiet(dawproject.main, ['import', self.p('bomb.dawproject'), self.p('o.trackcraft')])
        self.assertEqual(code, 2)
        self.assertIn('compression ratio', err)

    def test_rejects_symlink_member(self):
        info = zipfile.ZipInfo('audio/link.wav')
        info.external_attr = (0o120777 << 16)
        with zipfile.ZipFile(self.p('l.dawproject'), 'w') as zf:
            zf.writestr('project.xml', '<Project/>')
            zf.writestr(info, '/etc/passwd')
        code, _, err = quiet(dawproject.main, ['import', self.p('l.dawproject'), self.p('o.trackcraft')])
        self.assertEqual(code, 2)
        self.assertIn('symbolic link', err)

    def test_foreign_project_warnings(self):
        wav = tc.wav_bytes(tc.Source(8000, [tone(100, 8000, 1.0)]))
        xml = ('<Project version="1.0"><Transport><Tempo unit="bpm" value="60"/>'
               '<TimeSignature numerator="3" denominator="4"/></Transport><Structure>'
               '<Track id="t" name="Keys" contentType="notes"><Channel id="c" role="regular"/></Track>'
               '<Track id="u" name="Loop" contentType="audio"><Channel id="d" role="regular">'
               '<Volume id="v" unit="linear" value="3"/></Channel></Track></Structure>'
               '<Arrangement><Lanes timeUnit="seconds"><Lanes track="t"><Clips><Clip time="0" duration="1">'
               '<Notes/></Clip></Clips></Lanes><Lanes track="u"><Clips><Clip time="2" duration="1">'
               '<Audio channels="1" sampleRate="8000" duration="1"><File path="a.wav"/></Audio></Clip></Clips>'
               '</Lanes></Lanes></Arrangement></Project>')
        src = self._zip('f.dawproject', {'a.wav': wav}, xml)
        warn = dawproject.Warnings(quiet=True)
        m = dawproject.import_(src, self.p('f.trackcraft'), warn)
        text = '\n'.join(warn.items)
        self.assertIn('time signature', text)
        self.assertIn('not plain audio', text)
        self.assertIn('clamped', text)
        self.assertEqual(len(m['tracks']), 1)
        clip = m['tracks'][0]['clips'][0]
        self.assertAlmostEqual(clip['start'], 2.0)   # 2 s at 60 BPM
        self.assertAlmostEqual(clip['length'], 1.0)
        self.assertEqual(m['tracks'][0]['volume'], 1.5)

    @unittest.skipUnless(FFMPEG, 'ffmpeg/ffprobe not installed')
    def test_flac_member_decoded_with_ffmpeg(self):
        wav = tc.wav_bytes(tc.Source(8000, [tone(100, 8000, 1.0)]))
        with open(self.p('in.wav'), 'wb') as fh:
            fh.write(wav)
        subprocess.run(['ffmpeg', '-nostdin', '-v', 'error', '-i', self.p('in.wav'), self.p('in.flac')],
                       check=True, timeout=60)
        with open(self.p('in.flac'), 'rb') as fh:
            flac = fh.read()
        xml = ('<Project version="1.0"><Transport><Tempo unit="bpm" value="120"/></Transport><Structure>'
               '<Track id="u" name="Loop"><Channel id="d" role="regular"/></Track></Structure>'
               '<Arrangement><Lanes timeUnit="beats"><Lanes track="u"><Clips><Clip time="0" duration="2">'
               '<Audio channels="1" sampleRate="8000" duration="1"><File path="a.flac"/></Audio></Clip>'
               '</Clips></Lanes></Lanes></Arrangement></Project>')
        src = self._zip('flac.dawproject', {'a.flac': flac}, xml)
        dawproject.import_(src, self.p('flac.trackcraft'), dawproject.Warnings(quiet=True))
        _, s = tc.read_project(self.p('flac.trackcraft'))
        self.assertEqual(s[0].frames, 8000)


@unittest.skipUnless(CC, 'no C compiler to build plugin fixtures')
class Plugins(Base):
    def setUp(self):
        super().setUp()
        for d in ('ladspa', 'clap', 'broken'):
            os.makedirs(self.p(d))
        self.cc('ladspa_gain.c', self.p('ladspa/tc_gain.so'))
        self.cc('clap_info.c', self.p('clap/tc-info.clap'))
        self.cc('crash_ladspa.c', self.p('broken/crash.so'))
        src = tc.Source(8000, [tone(200, 8000, .5)])
        self.src = src
        with open(self.p('in.wav'), 'wb') as fh:
            fh.write(tc.wav_bytes(src))

    def cc(self, source, out):
        subprocess.run([CC, '-shared', '-fPIC', '-O1', '-o', out, os.path.join(FIX, source)],
                       check=True, timeout=60)

    def test_scan_all_formats(self):
        code, out, _ = quiet(plugins.main, ['scan', '--json', '--ladspa-path', self.p('ladspa'),
                                            '--clap-path', self.p('clap'), '--lv2-path', FIX])
        self.assertEqual(code, 0)
        res = json.loads(out)
        lad = [r for r in res if r['format'] == 'ladspa'][0]
        self.assertEqual(lad['label'], 'tc_gain')
        gain = lad['ports'][0]
        self.assertEqual((gain['name'], gain['min'], gain['max'], gain['default']), ('Gain', 0.0, 4.0, 1.0))
        clap = [r for r in res if r['format'] == 'clap'][0]
        self.assertEqual(clap['id'], 'org.trackcraft.test-gain')
        self.assertEqual(clap['features'], ['audio-effect', 'utility'])
        lv2 = [r for r in res if r['format'] == 'lv2'][0]
        self.assertEqual(lv2['uri'], 'urn:trackcraft:test-gain')
        self.assertEqual(lv2['name'], 'TrackCraft Test Gain')
        self.assertEqual(lv2['controls'][0]['symbol'], 'gain')

    def test_crash_is_isolated(self):
        code, out, _ = quiet(plugins.main, ['scan', '--json', '--ladspa-path', self.p('broken'),
                                            '--ladspa-path', self.p('ladspa'), '--clap-path', self.tmp + '/none',
                                            '--lv2-path', self.tmp + '/none', '--timeout', '10'])
        self.assertEqual(code, 0)
        res = json.loads(out)
        self.assertIn('error', res[0])
        self.assertEqual(res[1]['label'], 'tc_gain')

    def check_half(self, path, rel=1e-5):
        with open(path, 'rb') as fh:
            out = tc.read_wav(fh.read())
        self.assertEqual(out.frames, self.src.frames)
        for a, b in zip(self.src.channels[0], out.channels[0]):
            self.assertAlmostEqual(b, a * .5, delta=rel)

    def test_render_ctypes(self):
        code, _, err = quiet(plugins.main, ['render', self.p('in.wav'), self.p('out.wav'), '--engine', 'ctypes',
                                            '--ladspa', self.p('ladspa/tc_gain.so'), '--param', 'Gain=0.5'])
        self.assertEqual(code, 0, err)
        self.check_half(self.p('out.wav'))

    @unittest.skipUnless(FFMPEG, 'ffmpeg not installed')
    def test_render_ffmpeg(self):
        r = subprocess.run(['ffmpeg', '-hide_banner', '-filters'], capture_output=True, timeout=30)
        if b' ladspa ' not in r.stdout:
            self.skipTest('ffmpeg built without ladspa filter')
        code, _, err = quiet(plugins.main, ['render', self.p('in.wav'), self.p('out.wav'),
                                            '--ladspa', self.p('ladspa/tc_gain.so'), '--label', 'tc_gain',
                                            '--param', 'Gain=0.5'])
        self.assertEqual(code, 0, err)
        self.check_half(self.p('out.wav'))

    def test_render_rejects_unknown_param(self):
        code, _, err = quiet(plugins.main, ['render', self.p('in.wav'), self.p('out.wav'), '--engine', 'ctypes',
                                            '--ladspa', self.p('ladspa/tc_gain.so'), '--param', 'Nope=1'])
        self.assertEqual(code, 2)
        self.assertIn('unknown control', err)

    def test_ffmpeg_escape(self):
        self.assertEqual(plugins._ff_escape('http://x/y'), 'http\\\\://x/y')


class DJ(Base):
    NML = os.path.join(FIX, 'sample.nml')

    def test_crates(self):
        code, out, _ = quiet(dj.main, ['nml-crates', self.NML])
        self.assertEqual(code, 0)
        self.assertIn('Sets/Warmup\t1 track(s)', out)

    def test_cues_by_crate(self):
        code, out, _ = quiet(dj.main, ['nml-cues', self.NML, '--crate', 'Warmup'])
        self.assertEqual(code, 0)
        tracks = json.loads(out)
        self.assertEqual([t['title'] for t in tracks], ['Test Tone One'])
        self.assertEqual([c['type'] for c in tracks[0]['cues']], ['grid', 'loop', 'cue'])
        self.assertAlmostEqual(tracks[0]['cues'][1]['length_seconds'], 2.0)

    def test_cues_csv(self):
        code, out, _ = quiet(dj.main, ['nml-cues', self.NML, '--match', 'one', '--csv'])
        self.assertEqual(code, 0)
        self.assertEqual(len(out.strip().splitlines()), 4)

    def test_markers_into_project(self):
        sample_project(self.p('a.trackcraft'))
        code, _, err = quiet(dj.main, ['nml-markers', self.NML, '--match', 'Tone One', '--from-grid',
                                       '--project', self.p('a.trackcraft'), '--out', self.p('b.trackcraft')])
        self.assertEqual(code, 0, err)
        m, _ = tc.read_project(self.p('b.trackcraft'))
        names = {(mk['name'], mk['beat']) for mk in m['markers']}
        self.assertIn(('Drop', 8.0), names)      # (4.5 s - 0.5 s grid) at 120 BPM
        self.assertIn(('Loop A', 4.0), names)
        self.assertNotIn('AutoGrid', {n for n, _ in names})

    def test_rejects_ambiguous_match(self):
        sample_project(self.p('a.trackcraft'))
        code, _, err = quiet(dj.main, ['nml-markers', self.NML, '--match', 'Fixture',
                                       '--project', self.p('a.trackcraft'), '--out', self.p('b.trackcraft')])
        self.assertEqual(code, 2)
        self.assertIn('2 tracks', err)

    @unittest.skipUnless(FFMPEG, 'ffmpeg not installed')
    def test_stem_extract(self):
        inputs, maps = [], []
        for i, f in enumerate((110, 220, 330, 440, 550)):
            inputs += ['-f', 'lavfi', '-i', f'sine=frequency={f}:duration=1:sample_rate=44100']
            maps += ['-map', f'{i}:a']
        subprocess.run(['ffmpeg', '-nostdin', '-v', 'error'] + inputs + maps +
                       ['-c:a', 'aac', '-b:a', '64k', self.p('t.stem.mp4')], check=True, timeout=120)
        code, out, _ = quiet(dj.main, ['stem-info', self.p('t.stem.mp4')])
        self.assertEqual(code, 0)
        self.assertEqual(len(json.loads(out)['streams']), 5)
        code, out, err = quiet(dj.main, ['stem-extract', self.p('t.stem.mp4'), self.p('stems'),
                                         '--trackcraft', self.p('stems.trackcraft'), '--bpm', '120'])
        self.assertEqual(code, 0, err)
        self.assertEqual(len(os.listdir(self.p('stems'))), 4)
        m, s = tc.read_project(self.p('stems.trackcraft'))
        self.assertEqual([t['name'] for t in m['tracks']], ['Stem 1', 'Stem 2', 'Stem 3', 'Stem 4'])


if __name__ == '__main__':
    unittest.main()

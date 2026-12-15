#!/usr/bin/env python3
"""Convert between TrackCraft .trackcraft projects and DAWproject (.dawproject) ZIPs.

Standard library only. FFmpeg is used only when importing DAWproject audio that
is not WAV (for example FLAC); WAV is decoded in Python.

  python3 tools/dawproject.py export song.trackcraft song.dawproject
  python3 tools/dawproject.py import song.dawproject song.trackcraft
  python3 tools/dawproject.py inspect song.dawproject

Interoperability is partial by design. Anything that cannot be represented is
reported as a WARNING on stderr; pass --strict to turn warnings into failure.
"""
# SPDX-License-Identifier: GPL-3.0-or-later
import argparse
import json
import math
import os
import posixpath
import re
import shutil
import stat
import subprocess
import sys
import tempfile
import xml.etree.ElementTree as ET
import zipfile

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import trackcraft_io as tc  # noqa: E402

EXT = 'trackcraft:'
APP_VERSION = '0.1'
# Archive safety limits
MAX_MEMBERS = 2048
MAX_MEMBER_BYTES = 512 << 20
MAX_TOTAL_BYTES = 1 << 30
MAX_RATIO = 200
FFMPEG_TIMEOUT = 120


def fmt(x):
    x = float(x)
    return repr(int(x)) + '.0' if x.is_integer() and abs(x) < 1e15 else repr(x)


class Warnings:
    def __init__(self, quiet=False):
        self.items, self.quiet = [], quiet

    def __call__(self, msg):
        if msg not in self.items:
            self.items.append(msg)
            if not self.quiet:
                print('WARNING: ' + msg, file=sys.stderr)


# ------------------------------------------------------------------ export

def export(src, dst, warn, force=False):
    manifest, sources = tc.read_project(src)
    if len(manifest.get('versions',[]))>1:
        warn('Only the selected arrangement is exported')
    for channel in manifest['tracks']:
        if channel.get('instrument'):
            warn('Instrument patterns are shared as rendered audio without editable MIDI')
        if any(channel.get(k) for k in ('send','mono','phase')):
            warn('Shared room send, mono and polarity settings are not exported')
    bpm = float(manifest['bpm'])
    ids = iter(range(1, 1 << 30))

    def nid():
        return f'id{next(ids)}'

    project = ET.Element('Project', version='1.0')
    ET.SubElement(project, 'Application', name='TrackCraft tools', version=APP_VERSION)
    transport = ET.SubElement(project, 'Transport')
    ET.SubElement(transport, 'Tempo', id=nid(), unit='bpm', value=fmt(bpm), min='20.0', max='999.0')
    ET.SubElement(transport, 'TimeSignature', id=nid(), numerator='4', denominator='4')
    structure = ET.SubElement(project, 'Structure')
    arrangement = ET.Element('Arrangement', id=nid())
    lanes = ET.SubElement(arrangement, 'Lanes', id=nid(), timeUnit='beats')

    master_track = ET.Element('Track', id=nid(), contentType='audio', loaded='true', name='Master')
    master = ET.SubElement(master_track, 'Channel', id=nid(), role='master', audioChannels='2', solo='false')
    ET.SubElement(master, 'Volume', id=nid(), unit='linear', min='0.0', max='2.0', value=fmt(manifest['master']))

    files = []
    for i, s in enumerate(sources):
        files.append(f'audio/source-{i + 1:02d}.wav')

    for ti, t in enumerate(manifest['tracks']):
        name = t.get('name') or f'Track {ti + 1}'
        track = ET.SubElement(structure, 'Track', id=nid(), contentType='audio', loaded='true',
                              name=name, color=t.get('color', '#808080'))
        ext = {}
        if t.get('devices'):
            ext['devices'] = t['devices']
            warn(f'track "{name}": {len(t["devices"])} TrackCraft device(s) kept only as a TrackCraft '
                 'extension comment; other DAWs will play the track dry')
        if ext:
            track.set('comment', EXT + json.dumps(ext, separators=(',', ':')))
        nch = max(len(sources[c['source']].channels) for c in tc.track_clips(t))
        channel = ET.SubElement(track, 'Channel', id=nid(), role='regular', audioChannels=str(max(nch, 1)),
                                destination=master.get('id'), solo='true' if t.get('solo') else 'false')
        ET.SubElement(channel, 'Mute', id=nid(), value='true' if t.get('mute') else 'false')
        ET.SubElement(channel, 'Pan', id=nid(), unit='normalized', min='0.0', max='1.0',
                      value=fmt((float(t.get('pan', 0)) + 1) / 2))
        volume = ET.SubElement(channel, 'Volume', id=nid(), unit='linear', min='0.0', max='2.0',
                               value=fmt(t.get('volume', .75)))
        tlanes = ET.SubElement(lanes, 'Lanes', id=nid(), track=track.get('id'))
        clips_el = ET.SubElement(tlanes, 'Clips', id=nid())
        for c in tc.track_clips(t):
            src_obj = sources[c['source']]
            reps, dur, off = int(c.get('repeats', 1)), float(c['duration']), float(c.get('offset', 0))
            clip = ET.SubElement(clips_el, 'Clip', time=fmt(c['start']), duration=fmt(dur * reps),
                                 contentTimeUnit='beats', playStart=fmt(off),
                                 fadeTimeUnit='beats', fadeInTime=fmt(c.get('fadeIn', 0)),
                                 fadeOutTime=fmt(c.get('fadeOut', 0)))
            if c.get('name'):
                clip.set('name', str(c['name']))
            if reps > 1:
                clip.set('loopStart', fmt(off))
                clip.set('loopEnd', fmt(off + dur))
            cext = {}
            for key, default in (('gain', 1.0), ('pitch', 0.0), ('reverse', False)):
                if c.get(key, default) != default:
                    cext[key] = c[key]
                    warn(f'track "{name}": clip {key}={c[key]!r} has no DAWproject 1.0 equivalent; '
                         'kept only as a TrackCraft extension comment')
            if 'stretch' in c:
                cext['stretch'] = c['stretch']
            if cext:
                clip.set('comment', EXT + json.dumps(cext, separators=(',', ':')))
            warps = ET.SubElement(clip, 'Warps', id=nid(), timeUnit='beats', contentTimeUnit='seconds')
            audio = ET.SubElement(warps, 'Audio', id=nid(), channels=str(len(src_obj.channels)),
                                  sampleRate=str(src_obj.rate), duration=fmt(src_obj.seconds),
                                  algorithm='stretch' if c.get('stretch') else 'repitch')
            ET.SubElement(audio, 'File', path=files[c['source']])
            ET.SubElement(warps, 'Warp', time='0.0', contentTime='0.0')
            ET.SubElement(warps, 'Warp', time=fmt(c['length']), contentTime=fmt(src_obj.seconds))
        if t.get('automation'):
            points = ET.SubElement(tlanes, 'Points', id=nid(), unit='linear')
            ET.SubElement(points, 'Target', parameter=volume.get('id'))
            for p in t['automation']:
                ET.SubElement(points, 'RealPoint', time=fmt(p['beat']), value=fmt(p['value']),
                              interpolation='linear')
            warn(f'track "{name}": gain automation exported as track Volume automation; '
                 'receiving DAWs may scale it differently')
    structure.append(master_track)
    if manifest.get('markers'):
        markers = ET.SubElement(arrangement, 'Markers', id=nid())
        for mk in manifest['markers']:
            ET.SubElement(markers, 'Marker', time=fmt(mk['beat']), name=str(mk.get('name', '')))
    project.append(arrangement)
    if manifest.get('loop'):
        warn('project loop switch is not represented in DAWproject 1.0; stored in metadata comment only')

    meta = ET.Element('MetaData')
    ET.SubElement(meta, 'Title').text = manifest.get('name', '')
    ET.SubElement(meta, 'Comment').text = EXT + json.dumps({'loop': bool(manifest.get('loop'))})
    for el in (project, meta):
        ET.indent(el)
    body = {'project.xml': ET.tostring(project, encoding='utf-8', xml_declaration=True),
            'metadata.xml': ET.tostring(meta, encoding='utf-8', xml_declaration=True)}

    dst = os.path.abspath(dst)
    if os.path.lexists(dst) and not force:
        raise FileExistsError(f'{dst} exists; pass --force to replace it')
    fd, tmp = tempfile.mkstemp(prefix='.tc-', dir=os.path.dirname(dst))
    os.close(fd)
    try:
        with zipfile.ZipFile(tmp, 'w', compression=zipfile.ZIP_DEFLATED) as zf:
            for k, v in body.items():
                zf.writestr(k, v)
            for i, s in enumerate(sources):
                if not any(c["source"] == i for t in manifest["tracks"] for c in tc.track_clips(t)):
                    continue
                zf.writestr(files[i], tc.wav_bytes(s))
        os.replace(tmp, dst)
    finally:
        if os.path.exists(tmp):
            os.unlink(tmp)


# ------------------------------------------------------------------ import

def safe_member(name):
    """Normalise an archive member path, refusing escapes."""
    tc.check(isinstance(name, str) and name and '\\' not in name and '\0' not in name,
             f'unsafe archive path {name!r}')
    norm = posixpath.normpath(name)
    tc.check(not norm.startswith('/') and norm != '..' and not norm.startswith('../')
             and not re.match(r'^[A-Za-z]:', norm), f'unsafe archive path {name!r}')
    return norm


class SafeZip:
    def __init__(self, path):
        self.zf = zipfile.ZipFile(path)
        infos = self.zf.infolist()
        tc.check(len(infos) <= MAX_MEMBERS, 'archive has too many members')
        total, self.members = 0, {}
        for info in infos:
            name = safe_member(info.filename)
            mode = info.external_attr >> 16
            tc.check(not stat.S_ISLNK(mode), f'archive member {name} is a symbolic link')
            tc.check(info.file_size <= MAX_MEMBER_BYTES, f'archive member {name} is too large')
            tc.check(info.compress_type in (zipfile.ZIP_STORED, zipfile.ZIP_DEFLATED),
                     f'archive member {name} uses an unsupported compression method')
            tc.check(not info.flag_bits & 1, f'archive member {name} is encrypted')
            if info.file_size > (1 << 20):
                tc.check(info.file_size <= max(info.compress_size, 1) * MAX_RATIO,
                         f'archive member {name} has a suspicious compression ratio')
            total += info.file_size
            tc.check(name not in self.members, f'duplicate archive member {name}')
            self.members[name] = info
        tc.check(total <= MAX_TOTAL_BYTES, 'archive expands beyond 1 GiB')

    def read(self, name, limit=MAX_MEMBER_BYTES):
        info = self.members.get(safe_member(name))
        tc.check(info is not None, f'archive member {name} not found')
        with self.zf.open(info) as fh:
            data = fh.read(limit + 1)
        tc.check(len(data) <= limit and len(data) == info.file_size, f'archive member {name} size mismatch')
        return data

    def close(self):
        self.zf.close()


def decode_audio(raw, name, warn, timeout=FFMPEG_TIMEOUT):
    if raw[:4] == b'RIFF':
        src = tc.read_wav(raw, name)
    else:
        ffmpeg, ffprobe = shutil.which('ffmpeg'), shutil.which('ffprobe')
        tc.check(ffmpeg and ffprobe, f'{name}: non-WAV audio needs ffmpeg and ffprobe on PATH')
        with tempfile.TemporaryDirectory(prefix='tc-dawproject-') as tmp:
            path = os.path.join(tmp, 'input.bin')
            with open(path, 'wb') as fh:
                fh.write(raw)
            probe = subprocess.run([ffprobe, '-v', 'error', '-select_streams', 'a:0', '-show_entries',
                                    'stream=channels,sample_rate', '-of', 'json', path],
                                   capture_output=True, timeout=timeout, check=False)
            tc.check(probe.returncode == 0, f'{name}: ffprobe could not read audio')
            info = json.loads(probe.stdout)['streams'][0]
            ch, rate = min(int(info['channels']), 2), int(info['sample_rate'])
            out = subprocess.run([ffmpeg, '-nostdin', '-v', 'error', '-i', path, '-map', '0:a:0',
                                  '-f', 'f32le', '-ac', str(ch), '-ar', str(rate), 'pipe:1'],
                                 capture_output=True, timeout=timeout, check=False)
            tc.check(out.returncode == 0, f'{name}: ffmpeg decode failed')
            if int(info['channels']) > 2:
                warn(f'{name}: {info["channels"]} channels downmixed to stereo by ffmpeg')
            flat = tc._floats(out.stdout[:len(out.stdout) // (4 * ch) * 4 * ch])
            return tc.Source(rate, [flat[c::ch] for c in range(ch)])
    if len(src.channels) > 2:
        warn(f'{name}: {len(src.channels)} channels; only the first two were kept')
        src.channels = src.channels[:2]
    if not 8000 <= src.rate <= 192000:
        raise tc.FormatError(f'{name}: sample rate {src.rate} unsupported by TrackCraft')
    for i, chan in enumerate(src.channels):
        if chan and math.isfinite(sum(chan)) and max(chan) <= 128 and min(chan) >= -128:
            continue
        for j, v in enumerate(chan):
            if not math.isfinite(v) or abs(v) > 128:
                chan[j] = 0.0 if not math.isfinite(v) else math.copysign(128, v)
                warn(f'{name}: non-finite or extreme samples were replaced')
    return src


def fnum(el, attr, default=None):
    v = el.get(attr)
    if v is None:
        return default
    try:
        x = float(v)
    except ValueError:
        raise tc.FormatError(f'<{el.tag} {attr}="{v}"> is not a number') from None
    tc.check(math.isfinite(x), f'<{el.tag} {attr}> must be finite')
    return x


def read_ext(el):
    c = el.get('comment') or ''
    if c.startswith(EXT):
        try:
            v = json.loads(c[len(EXT):])
            return v if isinstance(v, dict) else {}
        except json.JSONDecodeError:
            return {}
    return {}


def clamp(v, lo, hi, what, warn):
    if v < lo or v > hi:
        warn(f'{what} {v:g} clamped to {lo:g}..{hi:g}')
    return min(max(v, lo), hi)


def import_(src, dst, warn, force=False):
    z = SafeZip(src)
    try:
        project = tc.safe_xml(z.read('project.xml', 16 << 20), 'project.xml')
        tc.check(project.tag == 'Project', 'project.xml root must be <Project>')
        name = 'Imported'
        if 'metadata.xml' in z.members:
            meta = tc.safe_xml(z.read('metadata.xml', 1 << 20), 'metadata.xml')
            title = meta.findtext('Title')
            if title:
                name = title.strip()[:100]
            loop_ext = (meta.findtext('Comment') or '')
        else:
            loop_ext = ''
        tempo = project.find('Transport/Tempo')
        bpm = fnum(tempo, 'value', 120.0) if tempo is not None else 120.0
        if tempo is None:
            warn('no tempo found; assuming 120 BPM')
        bpm = clamp(bpm, 40, 240, 'tempo', warn)
        sig = project.find('Transport/TimeSignature')
        if sig is not None and (sig.get('numerator'), sig.get('denominator')) != ('4', '4'):
            warn('time signature other than 4/4 is not represented in TrackCraft')
        spb = 60.0 / bpm

        arrangement = project.find('Arrangement')
        if arrangement is not None and arrangement.find('TempoAutomation') is not None:
            warn('tempo automation ignored; TrackCraft uses one tempo')

        tracks, master_vol, param_owner = [], .84, {}

        def volume_of(ch):
            v = ch.find('Volume')
            if v is None:
                return 1.0, None
            val = fnum(v, 'value', 1.0)
            if v.get('unit') == 'decibel':
                val = 10 ** (val / 20)
            return val, v.get('id')

        def walk(parent, depth=0):
            for t in parent.findall('Track'):
                ch = t.find('Channel')
                if ch is not None and ch.get('role') == 'master':
                    master_vol_box[0] = volume_of(ch)[0]
                elif ch is not None:
                    tracks.append(t)
                    if depth:
                        warn(f'track "{t.get("name")}": group nesting flattened')
                walk(t, depth + 1)

        master_vol_box = [master_vol]
        structure = project.find('Structure')
        if structure is not None:
            walk(structure)
            for ch in structure.findall('Channel'):
                if ch.get('role') == 'master':
                    master_vol_box[0] = volume_of(ch)[0]
        master_vol = clamp(master_vol_box[0], 0, 1.5, 'master volume', warn)

        by_id = {t.get('id'): t for t in tracks}
        clips_by_track = {tid: [] for tid in by_id}
        points_by_track = {tid: [] for tid in by_id}
        markers = []
        sources, source_index = [], {}

        def to_beats(v, unit):
            return v / spb if unit == 'seconds' else v

        def source_for(path, el_audio):
            key = safe_member(path)
            if key not in source_index:
                tc.check(len(sources) < tc.MAX_SOURCES, 'too many distinct audio files')
                raw = z.read(key)
                sources.append(decode_audio(raw, key, warn))
                source_index[key] = len(sources) - 1
            return source_index[key]

        def take_clip(clip, tid, unit):
            cname = clip.get('name') or ''
            if clip.get('enable') == 'false':
                warn(f'disabled clip "{cname}" skipped')
                return
            if clip.get('reference'):
                warn(f'clip "{cname}" references shared content; skipped')
                return
            warps, audio = clip.find('Warps'), clip.find('Audio')
            if warps is not None:
                audio = warps.find('Audio')
            if audio is None:
                kinds = ','.join(sorted({c.tag for c in clip})) or 'empty'
                warn(f'clip "{cname}" ({kinds}) is not plain audio; skipped (MIDI/notes and nested clips '
                     'are not supported)')
                return
            f = audio.find('File')
            if f is None or f.get('external') == 'true':
                warn(f'clip "{cname}" uses audio outside the archive; skipped for safety')
                return
            idx = source_for(f.get('path', ''), audio)
            secs = clips_sec = sources[idx].seconds  # noqa: F841
            content_unit = clip.get('contentTimeUnit')
            if warps is not None:
                wl = [(fnum(w, 'time', 0), fnum(w, 'contentTime', 0)) for w in warps.findall('Warp')]
                wt = warps.get('timeUnit', 'beats')
                if warps.get('contentTimeUnit', 'seconds') != 'seconds':
                    warn(f'clip "{cname}": warp content in beats; assuming project tempo')
                    wl = [(t, c * spb) for t, c in wl]
                if len(wl) >= 2 and wl[-1][1] != wl[0][1]:
                    if len(wl) > 2:
                        warn(f'clip "{cname}": {len(wl)} warp markers reduced to one linear stretch')
                    ratio = (to_beats(wl[-1][0], wt) - to_beats(wl[0][0], wt)) / (wl[-1][1] - wl[0][1])
                    length = clips_sec * ratio
                else:
                    length = clips_sec / spb
                content_unit = content_unit or wt
                stretch = audio.get('algorithm') == 'stretch'
            else:
                length = secs / spb
                content_unit = content_unit or 'seconds'
                stretch = False
            start = to_beats(fnum(clip, 'time', 0), unit)
            total = to_beats(fnum(clip, 'duration', length), unit)
            offset = to_beats(fnum(clip, 'playStart', 0), content_unit)
            ls, le = fnum(clip, 'loopStart'), fnum(clip, 'loopEnd')
            repeats, duration = 1, total
            if ls is not None and le is not None and le > ls:
                ls, le = to_beats(ls, content_unit), to_beats(le, content_unit)
                if abs(ls - offset) > 1e-6:
                    warn(f'clip "{cname}": loop start differs from play start; loop restarts at play start')
                duration = le - ls
                exact = total / duration
                repeats = max(1, min(64, round(exact)))
                if abs(exact - repeats) > 1e-6:
                    warn(f'clip "{cname}": partial loop pass ({exact:.3f} repeats) rounded to {repeats}')
            fu = clip.get('fadeTimeUnit', 'beats')
            item = {'source': idx, 'start': start, 'length': length, 'offset': offset, 'duration': duration,
                    'repeats': repeats, 'fadeIn': to_beats(fnum(clip, 'fadeInTime', 0), fu),
                    'fadeOut': to_beats(fnum(clip, 'fadeOutTime', 0), fu), 'gain': 1.0, 'pitch': 0.0,
                    'reverse': False, 'stretch': stretch, 'name': cname[:100]}
            ext = read_ext(clip)
            for key in ('gain', 'pitch', 'reverse', 'stretch'):
                if key in ext:
                    item[key] = ext[key]
            if item['start'] < 0:
                warn(f'clip "{cname}" starts before beat 0; moved to 0')
                item['start'] = 0.0
            clips_by_track[tid].append(item)

        def walk_lanes(lanes, unit, tid=None):
            unit = lanes.get('timeUnit', unit)
            tid = lanes.get('track', tid)
            for child in lanes:
                if child.tag == 'Lanes':
                    walk_lanes(child, unit, tid)
                elif child.tag == 'Clips':
                    if tid not in by_id:
                        warn('clips on a lane without a known track skipped')
                        continue
                    for clip in child.findall('Clip'):
                        take_clip(clip, tid, child.get('timeUnit', unit))
                elif child.tag == 'Points':
                    if tid not in by_id:
                        warn('automation on a lane without a known track skipped')
                        continue
                    points_by_track[tid].append((child, child.get('timeUnit', unit)))
                elif child.tag in ('Notes', 'Video', 'Markers'):
                    warn(f'{child.tag} lanes are not supported; skipped')

        if arrangement is not None:
            top = arrangement.find('Lanes')
            if top is not None:
                walk_lanes(top, 'beats')
            mk = arrangement.find('Markers')
            if mk is not None:
                unit = mk.get('timeUnit', top.get('timeUnit', 'beats') if top is not None else 'beats')
                for m in mk.findall('Marker'):
                    markers.append({'beat': max(0.0, to_beats(fnum(m, 'time', 0), unit)),
                                    'name': (m.get('name') or '')[:100]})
        else:
            warn('no Arrangement found; only mixer settings are available')
        if project.find('Scenes') is not None:
            warn('clip launcher scenes are not imported')

        out_tracks = []
        for ti, t in enumerate(tracks):
            tid, tname = t.get('id'), (t.get('name') or f'Track {ti + 1}')[:100]
            clips = sorted(clips_by_track.get(tid, []), key=lambda c: c['start'])
            if not clips:
                warn(f'track "{tname}" has no importable audio clips; skipped')
                continue
            if len(out_tracks) >= tc.MAX_TRACKS:
                warn(f'more than {tc.MAX_TRACKS} tracks; "{tname}" and later skipped')
                break
            ch = t.find('Channel')
            vol, vol_id = volume_of(ch)
            pan_el = ch.find('Pan')
            pan = 0.0
            if pan_el is not None:
                lo, hi = fnum(pan_el, 'min', 0.0), fnum(pan_el, 'max', 1.0)
                v = fnum(pan_el, 'value', (lo + hi) / 2)
                pan = (v - lo) / (hi - lo) * 2 - 1 if pan_el.get('unit', 'normalized') == 'normalized' and hi > lo else 0.0
            mute_el = ch.find('Mute')
            if ch.find('Devices') is not None and len(ch.find('Devices')):
                warn(f'track "{tname}": {len(ch.find("Devices"))} plugin device(s) not imported')
            if ch.find('Sends') is not None:
                warn(f'track "{tname}": sends not imported')
            if ch.get('destination') and ch.get('destination') not in ('',) and len(tracks) and \
                    any(x.find('Channel') is not None and x.find('Channel').get('id') == ch.get('destination')
                        and x.find('Channel').get('role') != 'master' for x in tracks):
                warn(f'track "{tname}": routing to a bus flattened to master')
            color = t.get('color', '')
            if not re.fullmatch(r'#[0-9a-fA-F]{6}', color or ''):
                color = tc.COLORS[len(out_tracks) % len(tc.COLORS)]
            ext = read_ext(t)
            devices = ext.get('devices') if isinstance(ext.get('devices'), list) else []
            first = clips[0]
            item = {'name': tname, 'color': color.lower(),
                    'volume': clamp(vol, 0, 1.5, f'track "{tname}" volume', warn),
                    'pan': clamp(pan, -1, 1, f'track "{tname}" pan', warn),
                    'mute': mute_el is not None and mute_el.get('value') == 'true',
                    'solo': ch.get('solo') == 'true', 'devices': devices[:tc.MAX_DEVICES],
                    'source': first['source'], 'start': first['start'], 'length': first['length'],
                    'repeats': first['repeats'], 'clips': clips}
            if len(clips) > 1:
                warn(f'track "{tname}": {len(clips)} clips; TrackCraft builds without multi-clip support '
                     'play only the first clip')
            if any(abs(c['offset']) > 1e-9 or abs(c['duration'] - c['length']) > 1e-6 for c in clips):
                warn(f'track "{tname}": trimmed clips need TrackCraft multi-clip support to play as trimmed')
            auto = []
            for points, unit in points_by_track.get(tid, []):
                target = points.find('Target')
                if target is None or target.get('parameter') != vol_id or vol_id is None:
                    warn(f'track "{tname}": automation for a non-volume parameter skipped')
                    continue
                for p in points.findall('RealPoint'):
                    val = fnum(p, 'value', 0)
                    if points.get('unit') == 'decibel':
                        val = 10 ** (val / 20)
                    auto.append({'beat': max(0.0, to_beats(fnum(p, 'time', 0), unit)),
                                 'value': clamp(val, 0, 4, f'track "{tname}" automation', warn)})
            if auto:
                item['automation'] = sorted(auto, key=lambda p: p['beat'])
            out_tracks.append(item)

        loop = True
        if loop_ext.startswith(EXT):
            try:
                loop = bool(json.loads(loop_ext[len(EXT):]).get('loop', True))
            except (json.JSONDecodeError, AttributeError):
                pass
        used = sorted({c['source'] for t in out_tracks for c in t['clips']})
        remap = {old: new for new, old in enumerate(used)}
        for t in out_tracks:
            t['source'] = remap[t['source']]
            for c in t['clips']:
                c['source'] = remap[c['source']]
        manifest = {'name': name, 'bpm': bpm, 'loop': loop, 'master': master_vol,
                    'tracks': out_tracks, 'markers': markers}
        tc.write_project(dst, manifest, [sources[i] for i in used], force)
        return manifest
    finally:
        z.close()


def inspect(path):
    z = SafeZip(path)
    try:
        project = tc.safe_xml(z.read('project.xml', 16 << 20), 'project.xml')
        tempo = project.find('Transport/Tempo')
        out = {'tempo': tempo.get('value') if tempo is not None else None,
               'tracks': [t.get('name') for t in project.iter('Track')],
               'clips': sum(1 for _ in project.iter('Clip')),
               'markers': [m.get('name') for m in project.iter('Marker')],
               'members': sorted(z.members)}
        print(json.dumps(out, indent=2))
    finally:
        z.close()


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split('\n\n')[0])
    sub = ap.add_subparsers(dest='cmd', required=True)
    for cmd, help_ in (('export', '.trackcraft -> .dawproject'), ('import', '.dawproject -> .trackcraft')):
        p = sub.add_parser(cmd, help=help_)
        p.add_argument('input')
        p.add_argument('output')
        p.add_argument('--force', action='store_true', help='replace an existing output file')
        p.add_argument('--strict', action='store_true', help='fail (exit 3) if anything would be lost')
        p.add_argument('--quiet', action='store_true', help='do not print warnings')
    p = sub.add_parser('inspect', help='summarise a .dawproject without converting')
    p.add_argument('input')
    args = ap.parse_args(argv)
    try:
        if args.cmd == 'inspect':
            inspect(args.input)
            return 0
        if os.path.abspath(args.input) == os.path.abspath(args.output):
            raise tc.FormatError('input and output must differ')
        warn = Warnings(args.quiet)
        if args.strict:
            with tempfile.TemporaryDirectory(prefix='tc-strict-') as tmp:
                out = os.path.join(tmp, 'out')
                (export if args.cmd == 'export' else import_)(args.input, out, warn)
                if warn.items:
                    print(f'ERROR: --strict and {len(warn.items)} warning(s); nothing written', file=sys.stderr)
                    return 3
                if os.path.lexists(args.output) and not args.force:
                    raise FileExistsError(f'{args.output} exists; pass --force to replace it')
                shutil.move(out, args.output)
        else:
            (export if args.cmd == 'export' else import_)(args.input, args.output, warn, args.force)
        print(f'Wrote {args.output} ({len(warn.items)} warning(s))')
        return 0
    except (tc.FormatError, zipfile.BadZipFile, FileExistsError, OSError, subprocess.TimeoutExpired) as exc:
        print(f'ERROR: {exc}', file=sys.stderr)
        return 2


if __name__ == '__main__':
    sys.exit(main())

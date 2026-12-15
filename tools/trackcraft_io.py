"""Read and write TrackCraft .trackcraft projects and float/PCM WAV files.

Python 3 standard library only. Shared by the command-line tools in this
directory. A .trackcraft file is the 8 byte magic ``TRKCRF01``, a little
endian uint32 manifest length, a UTF-8 JSON manifest, then planar Float32LE
audio for each source in manifest order.
"""
# SPDX-License-Identifier: GPL-3.0-or-later
import array
import json
import math
import os
import re
import struct
import sys
import tempfile

MAGIC = b'TRKCRF01'
MAX_MANIFEST = 8 << 20
MAX_AUDIO = 256 * 1024 * 1024
MAX_SECONDS = 600
MAX_SOURCES = 512
MAX_TRACKS = 48
MAX_DEVICES = 12
COLORS = ['#ff8a3d', '#41d6c3', '#b78cff', '#ffd166', '#ef476f', '#6ec1ff', '#9be564', '#f78fb3']
CLIP_KEYS = ('source', 'start', 'length', 'offset', 'duration', 'repeats', 'fadeIn', 'fadeOut',
             'gain', 'pitch', 'reverse', 'stretch', 'name')
CLIP_DEFAULTS = {'offset': 0.0, 'repeats': 1, 'fadeIn': 0.0, 'fadeOut': 0.0, 'gain': 1.0,
                 'pitch': 0.0, 'reverse': False}


class FormatError(ValueError):
    """The input is not a valid or supported file."""


def check(cond, message):
    if not cond:
        raise FormatError(message)


def finite(value, lo, hi, what):
    check(isinstance(value, (int, float)) and not isinstance(value, bool)
          and math.isfinite(value) and lo <= value <= hi, f'{what} must be a number in {lo}..{hi}')
    return float(value)


def _floats(raw):
    data = array.array('f')
    data.frombytes(raw)
    if sys.byteorder != 'little':
        data.byteswap()
    return data


def _le_bytes(data):
    if sys.byteorder != 'little':
        data = array.array('f', data)
        data.byteswap()
    return data.tobytes()


def check_samples(data, what='audio'):
    if not data:
        return
    check(math.isfinite(sum(data)) and max(data) <= 128 and min(data) >= -128,
          f'{what} contains non-finite or out of range samples')


class Source:
    """One audio source: sample rate and a float32 array per channel."""

    def __init__(self, rate, channels):
        self.rate = int(rate)
        self.channels = [c if isinstance(c, array.array) and c.typecode == 'f'
                         else array.array('f', c) for c in channels]

    @property
    def frames(self):
        return len(self.channels[0]) if self.channels else 0

    @property
    def seconds(self):
        return self.frames / self.rate

    def validate(self, what='source'):
        check(1 <= len(self.channels) <= 2, f'{what}: TrackCraft supports mono or stereo only')
        check(8000 <= self.rate <= 192000, f'{what}: sample rate must be 8000..192000 Hz')
        check(1 <= self.frames <= self.rate * MAX_SECONDS, f'{what}: length must be 1 frame..10 minutes')
        check(all(len(c) == self.frames for c in self.channels), f'{what}: channel lengths differ')


def read_project(path):
    """Return (manifest dict, [Source]) after validation like the browser engine."""
    size = os.path.getsize(path)
    check(12 <= size <= MAX_AUDIO + MAX_MANIFEST + 12, 'Not a TrackCraft project (size)')
    with open(path, 'rb') as fh:
        check(fh.read(8) == MAGIC, 'Not a TrackCraft project (magic)')
        (length,) = struct.unpack('<I', fh.read(4))
        check(1 <= length <= MAX_MANIFEST, 'Manifest length out of range')
        try:
            manifest = json.loads(fh.read(length).decode('utf-8'))
        except (UnicodeDecodeError, json.JSONDecodeError) as exc:
            raise FormatError(f'Manifest is not valid JSON: {exc}') from None
        check(isinstance(manifest, dict), 'Manifest must be an object')
        srcs = manifest.get('sources')
        check(isinstance(srcs, list) and len(srcs) <= MAX_SOURCES, 'Invalid sources list')
        sources, offset = [], 12 + length
        for i, s in enumerate(srcs):
            check(isinstance(s, dict), f'source {i} must be an object')
            rate = finite(s.get('rate'), 8000, 192000, 'source rate')
            ch = s.get('channels')
            check(ch in (1, 2), f'source {i}: channels must be 1 or 2')
            frames = s.get('frames')
            check(isinstance(frames, int) and 1 <= frames <= rate * MAX_SECONDS, f'source {i}: bad frames')
            check(offset + frames * 4 * ch <= size, f'source {i}: audio truncated')
            chans = []
            for c in range(ch):
                data = _floats(fh.read(frames * 4))
                check_samples(data, f'source {i} channel {c}')
                chans.append(data)
                offset += frames * 4
            check(rate == int(rate), f'source {i}: non-integer sample rate')
            sources.append(Source(int(rate), chans))
        check(offset == size, 'Trailing or missing audio data')
    validate_manifest(manifest, sources)
    return manifest, sources


def _check_clip(clip, nsrc, what):
    check(isinstance(clip, dict), f'{what} must be an object')
    s = clip.get('source')
    check(isinstance(s, int) and not isinstance(s, bool) and 0 <= s < nsrc, f'{what}: bad source index')
    finite(clip.get('start'), 0, 16384, f'{what} start')
    finite(clip.get('length'), 0.0001, 4096, f'{what} length')
    finite(clip.get('duration', clip.get('length')), 0.0001, 4096, f'{what} duration')
    finite(clip.get('offset', 0), 0, 16384, f'{what} offset')
    r = clip.get('repeats', 1)
    check(isinstance(r, int) and not isinstance(r, bool) and 1 <= r <= 64, f'{what}: repeats must be 1..64')
    finite(clip.get('fadeIn', 0), 0, 16384, f'{what} fadeIn')
    finite(clip.get('fadeOut', 0), 0, 16384, f'{what} fadeOut')
    finite(clip.get('gain', 1), 0, 4, f'{what} gain')
    finite(clip.get('pitch', 0), -48, 48, f'{what} pitch')


def validate_manifest(m, sources, warn=None):
    """Mirror engine.js unpack() limits. Returns nothing; raises FormatError."""
    check(isinstance(m.get('name'), str) and len(m['name']) <= 100, 'name must be text up to 100 characters')
    finite(m.get('bpm'), 40, 240, 'bpm')
    finite(m.get('master'), 0, 1.5, 'master')
    check(len(sources) <= MAX_SOURCES, 'Too many sources')
    check(sum(4 * s.frames * len(s.channels) for s in sources) <= MAX_AUDIO, 'Audio exceeds 256 MiB')
    for i, s in enumerate(sources):
        s.validate(f'source {i}')
    tracks = m.get('tracks')
    check(isinstance(tracks, list) and len(tracks) <= MAX_TRACKS, 'tracks must be a list of up to 48')
    for i, t in enumerate(tracks):
        what = f'track {i}'
        check(isinstance(t, dict), f'{what} must be an object')
        check(isinstance(t.get('name'), str) and len(t['name']) <= 100, f'{what}: bad name')
        check(isinstance(t.get('color'), str) and re.fullmatch(r'#[0-9a-fA-F]{6}', t['color']), f'{what}: bad color')
        devices = t.get('devices')
        check(isinstance(devices, list) and len(devices) <= MAX_DEVICES, f'{what}: devices must be a list up to 12')
        for d in devices:
            check(isinstance(d, dict) and isinstance(d.get('type'), str) and isinstance(d.get('params'), dict),
                  f'{what}: bad device')
        src = t.get('source')
        check(isinstance(src, int) and not isinstance(src, bool) and 0 <= src < len(sources), f'{what}: bad source')
        length = finite(t.get('length'), 0.01, 2400, f'{what} length')
        dur = sources[src].seconds
        # engine.js compares beats against source seconds; keep the same rule.
        check(dur * .5 <= length <= dur * 5, f'{what}: length {length:g} beats is outside the range the '
              f'TrackCraft engine accepts for a {dur:.3f}s source')
        finite(t.get('volume'), 0, 1.5, f'{what} volume')
        finite(t.get('pan'), -1, 1, f'{what} pan')
        finite(t.get('start'), 0, 16384, f'{what} start')
        r = t.get('repeats')
        check(isinstance(r, int) and not isinstance(r, bool) and 1 <= r <= 64, f'{what}: repeats must be 1..64')
        for j, c in enumerate(t.get('clips') or []):
            _check_clip(c, len(sources), f'{what} clip {j}')
        auto = t.get('automation', [])
        check(isinstance(auto, list), f'{what}: automation must be a list')
        for p in auto:
            check(isinstance(p, dict), f'{what}: bad automation point')
            finite(p.get('beat'), 0, 1e6, f'{what} automation beat')
            finite(p.get('value'), 0, 4, f'{what} automation value')
    markers = m.get('markers', [])
    check(isinstance(markers, list), 'markers must be a list')
    for mk in markers:
        check(isinstance(mk, dict) and isinstance(mk.get('name', ''), str), 'bad marker')
        finite(mk.get('beat'), 0, 1e6, 'marker beat')


def track_clips(t):
    """Clips of a track; legacy tracks without clips become one clip."""
    clips = t.get('clips')
    if clips:
        return [{**CLIP_DEFAULTS, 'duration': c.get('length'), **c} for c in clips]
    return [dict(CLIP_DEFAULTS, source=t['source'], start=t.get('start', 0), length=t['length'],
                 duration=t['length'], repeats=t.get('repeats', 1), name=t.get('name', ''))]


def atomic_write(path, chunks, force=False):
    """Write bytes chunks to path via a temporary file in the same folder."""
    path = os.path.abspath(path)
    if os.path.lexists(path) and not force:
        raise FileExistsError(f'{path} exists; pass --force to replace it')
    fd, tmp = tempfile.mkstemp(prefix='.tc-', dir=os.path.dirname(path))
    try:
        with os.fdopen(fd, 'wb') as fh:
            for chunk in chunks:
                fh.write(chunk)
        os.replace(tmp, path)
    except BaseException:
        if os.path.exists(tmp):
            os.unlink(tmp)
        raise


def write_project(path, manifest, sources, force=False):
    m = dict(manifest)
    m['sources'] = [{'channels': len(s.channels), 'rate': s.rate, 'frames': s.frames} for s in sources]
    validate_manifest(m, sources)
    raw = json.dumps(m, separators=(',', ':'), allow_nan=False).encode('utf-8')
    check(len(raw) <= MAX_MANIFEST, 'Manifest exceeds 1 MiB')
    chunks = [MAGIC, struct.pack('<I', len(raw)), raw]
    for s in sources:
        chunks.extend(_le_bytes(c) for c in s.channels)
    atomic_write(path, chunks, force)


# ---------------------------------------------------------------- WAV files

def read_wav(raw, what='WAV'):
    """Decode RIFF/WAVE PCM 8/16/24/32-bit or IEEE float 32/64. Returns Source."""
    check(len(raw) >= 12 and raw[:4] == b'RIFF' and raw[8:12] == b'WAVE', f'{what}: not a RIFF/WAVE file')
    pos, fmt, data = 12, None, None
    while pos + 8 <= len(raw):
        cid, size = raw[pos:pos + 4], struct.unpack('<I', raw[pos + 4:pos + 8])[0]
        body = raw[pos + 8:pos + 8 + size]
        if cid == b'fmt ':
            check(size >= 16, f'{what}: short fmt chunk')
            fmt = struct.unpack('<HHIIHH', body[:16])
            if fmt[0] == 0xFFFE and size >= 26:
                fmt = (struct.unpack('<H', body[24:26])[0],) + fmt[1:]
        elif cid == b'data':
            data = body
        pos += 8 + size + (size & 1)
    check(fmt and data is not None, f'{what}: missing fmt or data chunk')
    tag, nch, rate, _, align, bits = fmt
    check(1 <= nch <= 64 and align == nch * bits // 8 and align > 0, f'{what}: unsupported layout')
    frames = len(data) // align
    data = data[:frames * align]
    if tag == 3 and bits == 32:
        flat = _floats(data)
    elif tag == 3 and bits == 64:
        flat = array.array('d')
        flat.frombytes(data)
        if sys.byteorder != 'little':
            flat.byteswap()
        flat = array.array('f', flat)
    elif tag == 1 and bits in (8, 16, 24, 32):
        if bits == 8:
            flat = array.array('f', ((b - 128) / 128 for b in data))
        elif bits == 16:
            ints = array.array('h')
            ints.frombytes(data)
            if sys.byteorder != 'little':
                ints.byteswap()
            flat = array.array('f', (v / 32768 for v in ints))
        elif bits == 32:
            ints = array.array('i')
            ints.frombytes(data)
            if sys.byteorder != 'little':
                ints.byteswap()
            flat = array.array('f', (v / 2147483648 for v in ints))
        else:
            flat = array.array('f', (int.from_bytes(data[i:i + 3], 'little', signed=True) / 8388608
                                     for i in range(0, len(data), 3)))
    else:
        raise FormatError(f'{what}: unsupported WAV encoding (format {tag}, {bits} bit)')
    return Source(rate, [flat[c::nch] for c in range(nch)])


def wav_bytes(source):
    """Encode a Source as 32-bit IEEE float WAV (lossless for TrackCraft audio)."""
    nch, frames = len(source.channels), source.frames
    inter = array.array('f', bytes(4 * nch * frames))
    for c, chan in enumerate(source.channels):
        inter[c::nch] = chan
    body = _le_bytes(inter)
    fmt = struct.pack('<HHIIHH', 3, nch, source.rate, source.rate * nch * 4, nch * 4, 32)
    fact = struct.pack('<I', frames)
    return (b'RIFF' + struct.pack('<I', 4 + 8 + len(fmt) + 8 + len(fact) + 8 + len(body)) + b'WAVE'
            + b'fmt ' + struct.pack('<I', len(fmt)) + fmt + b'fact' + struct.pack('<I', 4) + fact
            + b'data' + struct.pack('<I', len(body)) + body)


def safe_xml(raw, what, limit=16 << 20):
    """Parse XML bytes after refusing DTDs/entities and oversized input."""
    import xml.etree.ElementTree as ET
    if isinstance(raw, str):
        raw = raw.encode('utf-8')
    check(len(raw) <= limit, f'{what}: XML larger than {limit >> 20} MiB')
    lowered = raw.lower()
    check(b'<!doctype' not in lowered and b'<!entity' not in lowered,
          f'{what}: DTDs and entities are not accepted')
    try:
        return ET.fromstring(raw)
    except ET.ParseError as exc:
        raise FormatError(f'{what}: XML parse error: {exc}') from None

#!/usr/bin/env python3
"""Read-only DJ library helpers: crates and cues of NML files, and files that hold stems.

Standard library only; stem extraction needs FFmpeg/ffprobe. Nothing here
writes to a DJ library or talks to a running application: NML files are only
read, and results go to stdout or to new files you name.

  python3 tools/dj.py nml-crates collection.nml
  python3 tools/dj.py nml-cues collection.nml [--crate NAME] [--match TEXT] [--csv]
  python3 tools/dj.py nml-markers collection.nml --match TEXT --project in.trackcraft --out out.trackcraft
  python3 tools/dj.py stem-info track.stem.mp4
  python3 tools/dj.py stem-extract track.stem.mp4 OUTDIR [--trackcraft out.trackcraft --bpm 124]
"""
# SPDX-License-Identifier: GPL-3.0-or-later
import argparse
import csv
import json
import os
import shutil
import struct
import subprocess
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import trackcraft_io as tc  # noqa: E402

MAX_NML = 256 << 20
CUE_TYPES = {0: 'cue', 1: 'fade-in', 2: 'fade-out', 3: 'load', 4: 'grid', 5: 'loop'}
FF_TIMEOUT = 300


# ---------------------------------------------------------------------- NML

def load_nml(path):
    tc.check(os.path.getsize(path) <= MAX_NML, 'NML file is larger than 256 MiB')
    with open(path, 'rb') as fh:
        root = tc.safe_xml(fh.read(), os.path.basename(path), MAX_NML)
    tc.check(root.tag == 'NML', 'not an NML collection (root is not <NML>)')
    return root


def track_key(entry):
    loc = entry.find('LOCATION')
    if loc is None:
        return ''
    return (loc.get('VOLUME', '') + loc.get('DIR', '') + loc.get('FILE', ''))


def collection(root):
    out = []
    for e in root.findall('COLLECTION/ENTRY'):
        tempo = e.find('TEMPO')
        bpm = None
        if tempo is not None:
            try:
                bpm = float(tempo.get('BPM'))
            except (TypeError, ValueError):
                bpm = None
        cues = []
        for c in e.findall('CUE_V2'):
            try:
                start = float(c.get('START', 0)) / 1000
                length = float(c.get('LEN', 0)) / 1000
                ctype = int(c.get('TYPE', 0))
                hot = int(c.get('HOTCUE', -1))
            except ValueError:
                continue
            cues.append({'name': c.get('NAME', ''), 'type': CUE_TYPES.get(ctype, f'type-{ctype}'),
                         'start_seconds': start, 'length_seconds': length, 'hotcue': hot})
        cues.sort(key=lambda c: c['start_seconds'])
        loc = e.find('LOCATION')
        out.append({'key': track_key(e), 'title': e.get('TITLE', ''), 'artist': e.get('ARTIST', ''),
                    'file': loc.get('FILE', '') if loc is not None else '', 'bpm': bpm, 'cues': cues})
    return out


def crates(root):
    """Return [(path, [track keys])] for every playlist node."""
    res = []

    def walk(node, path):
        name = node.get('NAME', '')
        here = path + [name] if name and name != '$ROOT' else path
        if node.get('TYPE') == 'PLAYLIST':
            pl = node.find('PLAYLIST')
            keys = [pk.get('KEY', '') for pk in (pl.findall('ENTRY/PRIMARYKEY') if pl is not None else [])]
            res.append(('/'.join(here), keys))
        for sub in node.findall('SUBNODES/NODE'):
            walk(sub, here)
    for node in root.findall('PLAYLISTS/NODE'):
        walk(node, [])
    return res


def _norm_key(k):
    return k.replace('/:', '/').lower()


def select(root, crate=None, match=None):
    tracks = collection(root)
    if crate:
        found = [keys for path, keys in crates(root) if path == crate or path.split('/')[-1] == crate]
        tc.check(found, f'crate {crate!r} not found')
        wanted = {_norm_key(k) for k in found[0]}
        tracks = [t for t in tracks if _norm_key(t['key']) in wanted]
    if match:
        m = match.lower()
        tracks = [t for t in tracks if m in f'{t["artist"]} {t["title"]} {t["file"]}'.lower()]
    return tracks


def cmd_crates(args):
    root = load_nml(args.nml)
    print(f'collection\t{len(root.findall("COLLECTION/ENTRY"))} track(s)')
    for path, keys in crates(root):
        print(f'{path}\t{len(keys)} track(s)')
    return 0


def cmd_cues(args):
    tracks = select(load_nml(args.nml), args.crate, args.match)
    if args.csv:
        w = csv.writer(sys.stdout)
        w.writerow(['artist', 'title', 'file', 'bpm', 'cue', 'type', 'start_seconds', 'length_seconds', 'hotcue'])
        for t in tracks:
            for c in t['cues']:
                w.writerow([t['artist'], t['title'], t['file'], t['bpm'], c['name'], c['type'],
                            f'{c["start_seconds"]:.6f}', f'{c["length_seconds"]:.6f}', c['hotcue']])
    else:
        print(json.dumps(tracks, indent=2))
    return 0


def cmd_markers(args):
    tracks = select(load_nml(args.nml), args.crate, args.match)
    tc.check(len(tracks) == 1, f'--match/--crate selected {len(tracks)} tracks; narrow it to exactly one')
    t = tracks[0]
    manifest, sources = tc.read_project(args.project)
    bpm = float(manifest['bpm'])
    if t['bpm'] and abs(t['bpm'] - bpm) > .01:
        print(f'WARNING: track is {t["bpm"]:g} BPM, project is {bpm:g} BPM; markers use project tempo',
              file=sys.stderr)
    types = set(args.types.split(','))
    cues = [c for c in t['cues'] if c['type'] in types]
    anchor = 0.0
    if args.from_grid:
        grid = [c for c in t['cues'] if c['type'] == 'grid']
        anchor = grid[0]['start_seconds'] if grid else 0.0
    markers = list(manifest.get('markers', []))
    have = {(round(m['beat'], 6), m.get('name', '')) for m in markers}
    added = 0
    for c in cues:
        beat = (c['start_seconds'] - anchor) * bpm / 60 + args.offset
        if beat < 0:
            print(f'WARNING: cue "{c["name"]}" falls before beat 0; skipped', file=sys.stderr)
            continue
        name = (c['name'] or c['type'])[:100]
        if (round(beat, 6), name) not in have:
            markers.append({'beat': beat, 'name': name})
            have.add((round(beat, 6), name))
            added += 1
    manifest['markers'] = sorted(markers, key=lambda m: m['beat'])
    tc.check(os.path.abspath(args.out) != os.path.abspath(args.project), '--out must differ from --project')
    tc.write_project(args.out, manifest, sources, args.force)
    print(f'Added {added} marker(s) to {args.out}')
    return 0


# ------------------------------------------------------------------ files of stems

def _boxes(fh, start, end, depth=0):
    pos = start
    while pos + 8 <= end and depth < 8:
        fh.seek(pos)
        size, kind = struct.unpack('>I4s', fh.read(8))
        hdr = 8
        if size == 1:
            size = struct.unpack('>Q', fh.read(8))[0]
            hdr = 16
        elif size == 0:
            size = end - pos
        if size < hdr or pos + size > end:
            return
        yield kind, pos + hdr, pos + size
        pos += size


def stem_metadata(path):
    """Read the JSON in moov/udta/stem, if present (files with the ending .stem.mp4)."""
    end = os.path.getsize(path)
    with open(path, 'rb') as fh:
        for kind, s, e in _boxes(fh, 0, end):
            if kind != b'moov':
                continue
            for k2, s2, e2 in _boxes(fh, s, e, 1):
                if k2 != b'udta':
                    continue
                for k3, s3, e3 in _boxes(fh, s2, e2, 2):
                    if k3 == b'stem' and e3 - s3 <= 1 << 20:
                        fh.seek(s3)
                        try:
                            return json.loads(fh.read(e3 - s3).decode('utf-8'))
                        except (UnicodeDecodeError, json.JSONDecodeError):
                            return None
    return None


def probe_streams(path):
    ffprobe = shutil.which('ffprobe')
    tc.check(ffprobe, 'ffprobe not found on PATH')
    r = subprocess.run([ffprobe, '-v', 'error', '-show_entries', 'stream=index,codec_type,channels,sample_rate',
                        '-of', 'json', path], capture_output=True, timeout=60, check=False, stdin=subprocess.DEVNULL)
    tc.check(r.returncode == 0, 'ffprobe could not read the file')
    return [s for s in json.loads(r.stdout).get('streams', []) if s.get('codec_type') == 'audio']


def stem_layout(path):
    streams = probe_streams(path)
    meta = stem_metadata(path) or {}
    names = [s.get('name', '') for s in meta.get('stems', []) if isinstance(s, dict)]
    out = []
    for i, s in enumerate(streams):
        if i == 0:
            label = 'Mix'
        else:
            label = names[i - 1] if i - 1 < len(names) and names[i - 1] else f'Stem {i}'
        out.append({'audio_stream': i, 'name': label, 'channels': s.get('channels'),
                    'sample_rate': s.get('sample_rate')})
    return out, meta


def cmd_stem_info(args):
    layout, meta = stem_layout(args.file)
    if len(layout) != 5:
        print(f'WARNING: {len(layout)} audio stream(s); files of stems normally have 5 (mix + 4 stems)',
              file=sys.stderr)
    print(json.dumps({'streams': layout, 'has_stem_metadata': bool(meta)}, indent=2))
    return 0


def safe_file_name(text):
    keep = ''.join(ch if ch.isalnum() or ch in ' _.-' else '_' for ch in text).strip(' .')
    return keep[:60] or 'stem'


def cmd_stem_extract(args):
    ffmpeg = shutil.which('ffmpeg')
    tc.check(ffmpeg, 'ffmpeg not found on PATH')
    layout, _ = stem_layout(args.file)
    tc.check(layout, 'no audio streams found')
    os.makedirs(args.outdir, exist_ok=True)
    picked = layout if args.include_mix or len(layout) == 1 else layout[1:]
    sources, names = [], []
    for s in picked:
        out = os.path.join(args.outdir, f'{s["audio_stream"]:02d}-{safe_file_name(s["name"])}.wav')
        if os.path.lexists(out) and not args.force:
            raise FileExistsError(f'{out} exists; pass --force')
        r = subprocess.run([ffmpeg, '-nostdin', '-v', 'error', '-y', '-i', args.file, '-map',
                            f'0:a:{s["audio_stream"]}', '-ac', '2', '-c:a', 'pcm_f32le', out],
                           capture_output=True, timeout=args.timeout, check=False, stdin=subprocess.DEVNULL)
        tc.check(r.returncode == 0, f'ffmpeg failed on stream {s["audio_stream"]}: '
                 + r.stderr.decode('utf-8', 'replace')[-400:])
        print(out)
        if args.trackcraft:
            with open(out, 'rb') as fh:
                sources.append(tc.read_wav(fh.read(), out))
            names.append(s['name'])
    if args.trackcraft:
        bpm = args.bpm
        tracks = []
        for i, (src, name) in enumerate(zip(sources, names)):
            beats = src.seconds * bpm / 60
            tracks.append({'name': name[:100], 'color': tc.COLORS[i % len(tc.COLORS)], 'volume': .75, 'pan': 0.0,
                           'mute': False, 'solo': False, 'devices': [], 'source': i, 'start': 0.0,
                           'length': beats, 'repeats': 1,
                           'clips': [{'source': i, 'start': 0.0, 'length': beats, 'offset': 0.0,
                                      'duration': beats, 'repeats': 1, 'fadeIn': 0.0, 'fadeOut': 0.0,
                                      'gain': 1.0, 'pitch': 0.0, 'reverse': False, 'stretch': False,
                                      'name': name[:100]}]})
        title = os.path.basename(args.file).split('.')[0][:100]
        tc.write_project(args.trackcraft, {'name': title, 'bpm': bpm, 'loop': False, 'master': .84,
                                           'tracks': tracks, 'markers': []}, sources, args.force)
        print(args.trackcraft)
    return 0


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split('\n\n')[0])
    sub = ap.add_subparsers(dest='cmd', required=True)
    p = sub.add_parser('nml-crates', help='list playlists/crates')
    p.add_argument('nml')
    p.set_defaults(fn=cmd_crates)
    for name, fn in (('nml-cues', cmd_cues), ('nml-markers', cmd_markers)):
        p = sub.add_parser(name)
        p.add_argument('nml')
        p.add_argument('--crate', help='playlist name or slash path')
        p.add_argument('--match', help='case-insensitive text in artist, title or file name')
        p.set_defaults(fn=fn)
        if name == 'nml-cues':
            p.add_argument('--csv', action='store_true')
        else:
            p.add_argument('--project', required=True, help='existing .trackcraft to read')
            p.add_argument('--out', required=True, help='new .trackcraft to write')
            p.add_argument('--types', default='cue,loop,fade-in,fade-out,load',
                           help='comma list of cue types (cue,fade-in,fade-out,load,grid,loop)')
            p.add_argument('--offset', type=float, default=0.0, help='beats added to every marker')
            p.add_argument('--from-grid', action='store_true', help='measure from the first beatgrid marker')
            p.add_argument('--force', action='store_true')
    p = sub.add_parser('stem-info', help='describe an NI .stem.mp4 file')
    p.add_argument('file')
    p.set_defaults(fn=cmd_stem_info)
    p = sub.add_parser('stem-extract', help='extract stems to WAV (and optionally a .trackcraft)')
    p.add_argument('file')
    p.add_argument('outdir')
    p.add_argument('--include-mix', action='store_true')
    p.add_argument('--trackcraft', help='also write a .trackcraft with one track per stem')
    p.add_argument('--bpm', type=float, default=124.0)
    p.add_argument('--timeout', type=float, default=FF_TIMEOUT)
    p.add_argument('--force', action='store_true')
    p.set_defaults(fn=cmd_stem_extract)
    args = ap.parse_args(argv)
    try:
        return args.fn(args)
    except (tc.FormatError, FileExistsError, OSError, subprocess.TimeoutExpired) as exc:
        print(f'ERROR: {exc}', file=sys.stderr)
        return 2


if __name__ == '__main__':
    sys.exit(main())

#!/usr/bin/env python3
"""Scan Linux LADSPA, LV2 and CLAP plugins and render audio offline through them.

Standard library only (ctypes). Every plugin binary is loaded in a separate
child Python process with a timeout, so a plugin that crashes or hangs cannot
take down the scan. This is crash/hang isolation, NOT a security sandbox:
loading a plugin runs its code, so only scan and render plugins you trust.

  python3 tools/plugins.py scan [--ladspa-path DIR] [--lv2-path DIR] [--clap-path DIR] [--json]
  python3 tools/plugins.py info --ladspa FILE.so
  python3 tools/plugins.py render IN.wav OUT.wav --ladspa FILE.so --label LABEL --param Gain=0.5
  python3 tools/plugins.py render IN.wav OUT.wav --lv2 URI --lv2-path DIR --param gain=0.5

LADSPA rendering uses FFmpeg's ladspa filter by default (--engine ffmpeg) or a
built-in ctypes host (--engine ctypes, WAV in/out only). LV2 rendering uses
FFmpeg's lv2 filter. CLAP is scan-only.
"""
# SPDX-License-Identifier: GPL-3.0-or-later
import argparse
import array
import ctypes
import json
import math
import os
import re
import shutil
import subprocess
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import trackcraft_io as tc  # noqa: E402

DEFAULT_TIMEOUT = 20
SYSTEM_LADSPA = ['/usr/lib/ladspa', '/usr/local/lib/ladspa', '/usr/lib/x86_64-linux-gnu/ladspa',
                 '/usr/lib/aarch64-linux-gnu/ladspa', '/usr/lib64/ladspa']
SYSTEM_LV2 = ['/usr/lib/lv2', '/usr/local/lib/lv2', '/usr/lib/x86_64-linux-gnu/lv2',
              '/usr/lib/aarch64-linux-gnu/lv2', '/usr/lib64/lv2']
SYSTEM_CLAP = ['/usr/lib/clap', '/usr/local/lib/clap', '/usr/lib/x86_64-linux-gnu/clap', '/usr/lib64/clap']
SAFE_NAME = re.compile(r'^[A-Za-z0-9_.+-]+$')

# ------------------------------------------------------------------ LADSPA ABI

LADSPA_Handle = ctypes.c_void_p


class LADSPA_PortRangeHint(ctypes.Structure):
    _fields_ = [('HintDescriptor', ctypes.c_int), ('LowerBound', ctypes.c_float),
                ('UpperBound', ctypes.c_float)]


class LADSPA_Descriptor(ctypes.Structure):
    pass


_DescPtr = ctypes.POINTER(LADSPA_Descriptor)
LADSPA_Descriptor._fields_ = [
    ('UniqueID', ctypes.c_ulong), ('Label', ctypes.c_char_p), ('Properties', ctypes.c_int),
    ('Name', ctypes.c_char_p), ('Maker', ctypes.c_char_p), ('Copyright', ctypes.c_char_p),
    ('PortCount', ctypes.c_ulong), ('PortDescriptors', ctypes.POINTER(ctypes.c_int)),
    ('PortNames', ctypes.POINTER(ctypes.c_char_p)),
    ('PortRangeHints', ctypes.POINTER(LADSPA_PortRangeHint)), ('ImplementationData', ctypes.c_void_p),
    ('instantiate', ctypes.CFUNCTYPE(LADSPA_Handle, _DescPtr, ctypes.c_ulong)),
    ('connect_port', ctypes.CFUNCTYPE(None, LADSPA_Handle, ctypes.c_ulong, ctypes.POINTER(ctypes.c_float))),
    ('activate', ctypes.CFUNCTYPE(None, LADSPA_Handle)),
    ('run', ctypes.CFUNCTYPE(None, LADSPA_Handle, ctypes.c_ulong)),
    ('run_adding', ctypes.CFUNCTYPE(None, LADSPA_Handle, ctypes.c_ulong)),
    ('set_run_adding_gain', ctypes.CFUNCTYPE(None, LADSPA_Handle, ctypes.c_float)),
    ('deactivate', ctypes.CFUNCTYPE(None, LADSPA_Handle)),
    ('cleanup', ctypes.CFUNCTYPE(None, LADSPA_Handle)),
]
P_INPUT, P_OUTPUT, P_CONTROL, P_AUDIO = 1, 2, 4, 8
H_BELOW, H_ABOVE, H_TOGGLED, H_SR, H_LOG, H_INT, H_DEFAULT = 1, 2, 4, 8, 0x10, 0x20, 0x3C0


def _s(b):
    return b.decode('utf-8', 'replace') if b else ''


def ladspa_default(hint, lo, hi, rate=48000):
    d = hint & H_DEFAULT
    if hint & H_SR:
        lo, hi = lo * rate, hi * rate

    def mix(a):
        if hint & H_LOG and lo > 0 and hi > 0:
            return math.exp(math.log(lo) * (1 - a) + math.log(hi) * a)
        return lo * (1 - a) + hi * a
    table = {0x40: lambda: lo, 0x80: lambda: mix(.25), 0xC0: lambda: mix(.5), 0x100: lambda: mix(.75),
             0x140: lambda: hi, 0x200: lambda: 0.0, 0x240: lambda: 1.0, 0x280: lambda: 100.0,
             0x2C0: lambda: 440.0}
    if d in table:
        v = table[d]()
    elif hint & H_BELOW:
        v = lo
    elif hint & H_ABOVE:
        v = min(hi, 0.0)
    else:
        v = 0.0
    return round(v) if hint & H_INT else v


def ladspa_describe(path):
    lib = ctypes.CDLL(os.path.abspath(path))
    fn = lib.ladspa_descriptor
    fn.restype, fn.argtypes = _DescPtr, [ctypes.c_ulong]
    out = []
    for i in range(4096):
        p = fn(i)
        if not p:
            break
        d = p.contents
        ports = []
        cin = 0
        for k in range(d.PortCount):
            pd, h = d.PortDescriptors[k], d.PortRangeHints[k]
            port = {'index': k, 'name': _s(d.PortNames[k]),
                    'direction': 'input' if pd & P_INPUT else 'output',
                    'type': 'control' if pd & P_CONTROL else 'audio'}
            if pd & P_CONTROL:
                hint = h.HintDescriptor
                if hint & H_BELOW:
                    port['min'] = h.LowerBound
                if hint & H_ABOVE:
                    port['max'] = h.UpperBound
                port['default'] = ladspa_default(hint, h.LowerBound, h.UpperBound)
                port['toggled'] = bool(hint & H_TOGGLED)
                port['integer'] = bool(hint & H_INT)
                port['logarithmic'] = bool(hint & H_LOG)
                port['sample_rate_relative'] = bool(hint & H_SR)
                if pd & P_INPUT:
                    port['ffmpeg_control'] = f'c{cin}'
                    cin += 1
            ports.append(port)
        out.append({'format': 'ladspa', 'file': os.path.abspath(path), 'index': i, 'id': d.UniqueID,
                    'label': _s(d.Label), 'name': _s(d.Name), 'maker': _s(d.Maker),
                    'copyright': _s(d.Copyright), 'ports': ports})
    return out


# ------------------------------------------------------------------ CLAP ABI

class clap_version(ctypes.Structure):
    _fields_ = [('major', ctypes.c_uint32), ('minor', ctypes.c_uint32), ('revision', ctypes.c_uint32)]


class clap_plugin_descriptor(ctypes.Structure):
    _fields_ = [('clap_version', clap_version)] + [(n, ctypes.c_char_p) for n in (
        'id', 'name', 'vendor', 'url', 'manual_url', 'support_url', 'version', 'description')] + [
        ('features', ctypes.POINTER(ctypes.c_char_p))]


class clap_plugin_factory(ctypes.Structure):
    pass


_FactPtr = ctypes.POINTER(clap_plugin_factory)
clap_plugin_factory._fields_ = [
    ('get_plugin_count', ctypes.CFUNCTYPE(ctypes.c_uint32, _FactPtr)),
    ('get_plugin_descriptor', ctypes.CFUNCTYPE(ctypes.POINTER(clap_plugin_descriptor), _FactPtr, ctypes.c_uint32)),
    ('create_plugin', ctypes.c_void_p),
]


class clap_plugin_entry(ctypes.Structure):
    _fields_ = [('clap_version', clap_version), ('init', ctypes.CFUNCTYPE(ctypes.c_bool, ctypes.c_char_p)),
                ('deinit', ctypes.CFUNCTYPE(None)), ('get_factory', ctypes.CFUNCTYPE(ctypes.c_void_p, ctypes.c_char_p))]


def clap_describe(path):
    path = os.path.abspath(path)
    lib = ctypes.CDLL(path)
    entry = clap_plugin_entry.in_dll(lib, 'clap_entry')
    v = entry.clap_version
    if v.major < 1:
        raise RuntimeError(f'unsupported CLAP version {v.major}.{v.minor}')
    if not entry.init or not entry.init(path.encode()):
        raise RuntimeError('clap_entry.init failed')
    try:
        raw = entry.get_factory(b'clap.plugin-factory')
        if not raw:
            return []
        fac = ctypes.cast(raw, _FactPtr)
        out = []
        for i in range(min(fac.contents.get_plugin_count(fac), 1024)):
            dp = fac.contents.get_plugin_descriptor(fac, i)
            if not dp:
                continue
            d = dp.contents
            feats = []
            if d.features:
                for k in range(256):
                    if not d.features[k]:
                        break
                    feats.append(_s(d.features[k]))
            out.append({'format': 'clap', 'file': path, 'index': i, 'id': _s(d.id), 'name': _s(d.name),
                        'vendor': _s(d.vendor), 'version': _s(d.version), 'description': _s(d.description),
                        'features': feats, 'clap_version': f'{v.major}.{v.minor}.{v.revision}'})
        return out
    finally:
        entry.deinit()


# ------------------------------------------------------------------ LV2 (text only, never loaded)

def _ttl_blocks(text):
    return re.findall(r'\[([^\[\]]*)\]', text)


def lv2_describe(bundle):
    """Best-effort Turtle text scan of an LV2 bundle. Does not load binaries."""
    out = []
    manifest = os.path.join(bundle, 'manifest.ttl')
    if not os.path.isfile(manifest) or os.path.getsize(manifest) > 4 << 20:
        return out
    with open(manifest, encoding='utf-8', errors='replace') as fh:
        text = fh.read()
    prefixes = dict(re.findall(r'@prefix\s+(\w*):\s*<([^>]*)>', text))

    def expand(term):
        if term.startswith('<'):
            return term[1:-1]
        p, _, local = term.partition(':')
        return prefixes.get(p, p + ':') + local
    for subj, body in re.findall(r'(<[^>]+>|\w*:\w+)\s+(a\s+lv2:Plugin\b.*?)\s\.\s', text + ' \n', re.S):
        uri = expand(subj)
        files = re.findall(r'rdfs:seeAlso\s+<([^>]+)>', body)
        binary = re.findall(r'lv2:binary\s+<([^>]+)>', body)
        item = {'format': 'lv2', 'bundle': os.path.abspath(bundle), 'uri': uri, 'name': '',
                'binary': binary[0] if binary else '', 'controls': []}
        for f in files:
            fp = os.path.normpath(os.path.join(bundle, f))
            if not fp.startswith(os.path.abspath(bundle)) or not os.path.isfile(fp) or os.path.getsize(fp) > 4 << 20:
                continue
            with open(fp, encoding='utf-8', errors='replace') as fh:
                body2 = fh.read()
            m = re.search(r'doap:name\s+"([^"]*)"', body2)
            if m and not item['name']:
                item['name'] = m.group(1)
            for blk in _ttl_blocks(body2):
                if 'ControlPort' in blk and 'InputPort' in blk:
                    port = {}
                    for key in ('symbol', 'name'):
                        mm = re.search(rf'lv2:{key}\s+"([^"]*)"', blk)
                        if mm:
                            port[key] = mm.group(1)
                    for key in ('default', 'minimum', 'maximum'):
                        mm = re.search(rf'lv2:{key}\s+(-?[0-9.eE+-]+)', blk)
                        if mm:
                            try:
                                port[key] = float(mm.group(1))
                            except ValueError:
                                pass
                    if port.get('symbol'):
                        item['controls'].append(port)
        out.append(item)
    return out


# ------------------------------------------------------------------ child process isolation

def _child(args, timeout):
    """Run this script in isolated mode in a child process; return parsed JSON."""
    cmd = [sys.executable, '-I', os.path.abspath(__file__)] + args
    try:
        r = subprocess.run(cmd, capture_output=True, timeout=timeout, check=False, stdin=subprocess.DEVNULL)
    except subprocess.TimeoutExpired:
        return {'error': f'timed out after {timeout}s'}
    if r.returncode != 0:
        tail = r.stderr.decode('utf-8', 'replace').strip().splitlines()[-1:] or [f'exit {r.returncode}']
        return {'error': f'child failed ({r.returncode}): {tail[0]}'}
    try:
        return json.loads(r.stdout)
    except json.JSONDecodeError:
        return {'error': 'child produced unreadable output'}


def probe(kind, path, timeout):
    res = _child(['_probe', kind, path], timeout)
    if isinstance(res, dict) and 'error' in res:
        return [{'format': kind, 'file': os.path.abspath(path), 'error': res['error']}]
    return res


def _dirs(given, env, system):
    if given:
        return given
    if os.environ.get(env):
        return [d for d in os.environ[env].split(':') if d]
    return system


def scan(args):
    results = []
    for d in _dirs(args.ladspa_path, 'LADSPA_PATH', SYSTEM_LADSPA):
        if os.path.isdir(d):
            for f in sorted(os.listdir(d)):
                fp = os.path.join(d, f)
                if f.endswith('.so') and os.path.isfile(fp):
                    results += probe('ladspa', fp, args.timeout)
    for d in _dirs(args.lv2_path, 'LV2_PATH', SYSTEM_LV2):
        if os.path.isdir(d):
            for f in sorted(os.listdir(d)):
                if f.endswith('.lv2') and os.path.isdir(os.path.join(d, f)):
                    results += lv2_describe(os.path.join(d, f))
    for d in _dirs(args.clap_path, 'CLAP_PATH', SYSTEM_CLAP):
        if os.path.isdir(d):
            for root, dirs, files in os.walk(d):
                dirs[:] = [x for x in dirs if not x.endswith('.clap')]
                for f in sorted(files):
                    if f.endswith('.clap'):
                        results += probe('clap', os.path.join(root, f), args.timeout)
    if args.json:
        print(json.dumps(results, indent=2))
    else:
        for r in results:
            if 'error' in r:
                print(f'[{r["format"]}] {r.get("file")}: ERROR {r["error"]}')
            elif r['format'] == 'ladspa':
                ctl = ', '.join(f'{p["name"]}={p["default"]:g}' for p in r['ports']
                                if p['type'] == 'control' and p['direction'] == 'input')
                print(f'[ladspa] {r["label"]} ({r["name"]}) {r["file"]}  {ctl}')
            elif r['format'] == 'lv2':
                ctl = ', '.join(p['symbol'] for p in r['controls'])
                print(f'[lv2] {r["uri"]} {r["name"]}  {ctl}')
            else:
                print(f'[clap] {r["id"]} ({r["name"]}, {r["vendor"]}) {r["file"]}  {",".join(r["features"])}')
        print(f'{len(results)} plugin(s)', file=sys.stderr)
    return 0


# ------------------------------------------------------------------ rendering

def parse_params(items):
    out = {}
    for item in items or []:
        k, sep, v = item.partition('=')
        if not sep:
            raise tc.FormatError(f'--param {item!r} must be NAME=VALUE')
        try:
            out[k.strip()] = float(v)
        except ValueError:
            raise tc.FormatError(f'--param {item!r}: value must be a number') from None
        if not math.isfinite(out[k.strip()]):
            raise tc.FormatError(f'--param {item!r}: value must be finite')
    return out


def pick_ladspa(desc, label):
    if 'error' in desc[0]:
        raise tc.FormatError(desc[0]['error'])
    for d in desc:
        if label is None or d['label'] == label:
            return d
    raise tc.FormatError(f'label {label!r} not found; available: {", ".join(d["label"] for d in desc)}')


def resolve_controls(plugin, params):
    """Map NAME/index/cN keys to input control ports. Returns {port index: value}."""
    controls = [p for p in plugin['ports'] if p['type'] == 'control' and p['direction'] == 'input']
    values = {}
    for key, val in params.items():
        match = [p for p in controls if key in (p['name'], str(p['index']), p.get('ffmpeg_control'))]
        if not match:
            raise tc.FormatError(f'unknown control {key!r}; controls: {", ".join(p["name"] for p in controls)}')
        p = match[0]
        if 'min' in p and val < p['min'] or 'max' in p and val > p['max']:
            print(f'WARNING: {p["name"]}={val:g} is outside {p.get("min")}..{p.get("max")}', file=sys.stderr)
        values[p['index']] = val
    return values


def _ff_escape(value):
    lvl1 = value.replace('\\', '\\\\').replace("'", "\\'").replace(':', '\\:')
    return re.sub(r"([\\'\[\],;])", r'\\\1', lvl1)


def render_ffmpeg(args, filt, env):
    ffmpeg = shutil.which('ffmpeg')
    if not ffmpeg:
        raise tc.FormatError('ffmpeg not found on PATH')
    cmd = [ffmpeg, '-nostdin', '-hide_banner', '-v', 'error', '-y' if args.force else '-n', '-i', args.input,
           '-af', filt]
    if args.output.lower().endswith('.wav'):
        cmd += ['-c:a', 'pcm_f32le']
    cmd.append(args.output)
    r = subprocess.run(cmd, capture_output=True, timeout=args.timeout, env=env, stdin=subprocess.DEVNULL,
                       check=False)
    if r.returncode != 0:
        raise tc.FormatError('ffmpeg failed: ' + r.stderr.decode('utf-8', 'replace').strip()[-800:])


def render(args):
    params = parse_params(args.param)
    if os.path.lexists(args.output) and not args.force:
        raise FileExistsError(f'{args.output} exists; pass --force to replace it')
    if args.ladspa:
        plugin = pick_ladspa(probe('ladspa', args.ladspa, args.timeout), args.label)
        values = resolve_controls(plugin, params)
        if args.engine == 'ctypes':
            req = {'file': plugin['file'], 'index': plugin['index'], 'controls': values,
                   'input': os.path.abspath(args.input), 'output': os.path.abspath(args.output),
                   'force': args.force}
            res = _child(['_render', json.dumps(req)], args.timeout)
            if 'error' in res:
                raise tc.FormatError(res['error'])
            return 0
        folder, base = os.path.split(plugin['file'])
        if not SAFE_NAME.match(base) or not SAFE_NAME.match(plugin['label']):
            raise tc.FormatError('plugin file name or label has characters FFmpeg cannot take; '
                                 'use --engine ctypes')
        ctl = {p['index']: p['ffmpeg_control'] for p in plugin['ports'] if 'ffmpeg_control' in p}
        filt = f'ladspa=f={base[:-3] if base.endswith(".so") else base}:p={plugin["label"]}'
        if values:
            filt += ':c=' + '|'.join(f'{ctl[i]}={v!r}' for i, v in values.items())
        env = dict(os.environ, LADSPA_PATH=folder)
        render_ffmpeg(args, filt, env)
        return 0
    if args.lv2:
        env = dict(os.environ)
        if args.lv2_path:
            env['LV2_PATH'] = ':'.join(os.path.abspath(p) for p in args.lv2_path)
        for k in params:
            if not re.fullmatch(r'[A-Za-z_][A-Za-z0-9_]*', k):
                raise tc.FormatError(f'LV2 control symbol {k!r} is not valid')
        filt = 'lv2=p=' + _ff_escape(args.lv2)
        if params:
            filt += ':c=' + '|'.join(f'{k}={v!r}' for k, v in params.items())
        render_ffmpeg(args, filt, env)
        return 0
    raise tc.FormatError('choose --ladspa FILE or --lv2 URI')


def _render_child(req):
    """In the child: run a LADSPA plugin over a WAV with ctypes."""
    req = json.loads(req)
    with open(req['input'], 'rb') as fh:
        src = tc.read_wav(fh.read(), 'input')
    lib = ctypes.CDLL(req['file'])
    fn = lib.ladspa_descriptor
    fn.restype, fn.argtypes = _DescPtr, [ctypes.c_ulong]
    dp = fn(req['index'])
    d = dp.contents
    pds = [d.PortDescriptors[k] for k in range(d.PortCount)]
    ains = [k for k, p in enumerate(pds) if p & P_AUDIO and p & P_INPUT]
    aouts = [k for k, p in enumerate(pds) if p & P_AUDIO and p & P_OUTPUT]
    nch = len(src.channels)
    if len(ains) == len(aouts) == nch:
        groups = [list(range(nch))]
    elif len(ains) == len(aouts) == 1:
        groups = [[c] for c in range(nch)]
    else:
        raise RuntimeError(f'plugin has {len(ains)} in/{len(aouts)} out audio ports for {nch} channel input')
    block = 1024
    controls = {int(k): v for k, v in req['controls'].items()}
    ctl_bufs = {}
    for k, p in enumerate(pds):
        if p & P_CONTROL:
            h = d.PortRangeHints[k]
            val = controls.get(k, ladspa_default(h.HintDescriptor, h.LowerBound, h.UpperBound, src.rate))
            ctl_bufs[k] = (ctypes.c_float * 1)(val)
    out = [None] * nch
    for chans in groups:
        handle = d.instantiate(dp, src.rate)
        if not handle:
            raise RuntimeError('instantiate failed')
        ibufs = [(ctypes.c_float * block)() for _ in chans]
        obufs = [(ctypes.c_float * block)() for _ in chans]
        for k, buf in ctl_bufs.items():
            d.connect_port(handle, k, ctypes.cast(buf, ctypes.POINTER(ctypes.c_float)))
        for k, buf in zip(ains, ibufs):
            d.connect_port(handle, k, ctypes.cast(buf, ctypes.POINTER(ctypes.c_float)))
        for k, buf in zip(aouts, obufs):
            d.connect_port(handle, k, ctypes.cast(buf, ctypes.POINTER(ctypes.c_float)))
        if d.activate:
            d.activate(handle)
        results = [array.array('f') for _ in chans]
        for pos in range(0, src.frames, block):
            n = min(block, src.frames - pos)
            for buf, c in zip(ibufs, chans):
                buf[:n] = src.channels[c][pos:pos + n]
            d.run(handle, n)
            for res, buf in zip(results, obufs):
                res.extend(buf[:n])
        if d.deactivate:
            d.deactivate(handle)
        if d.cleanup:
            d.cleanup(handle)
        for c, res in zip(chans, results):
            out[c] = res
    tc.atomic_write(req['output'], [tc.wav_bytes(tc.Source(src.rate, out))], req.get('force'))
    return {'ok': True}


def main(argv=None):
    argv = sys.argv[1:] if argv is None else argv
    if argv[:1] == ['_probe']:
        kind, path = argv[1], argv[2]
        print(json.dumps(ladspa_describe(path) if kind == 'ladspa' else clap_describe(path)))
        return 0
    if argv[:1] == ['_render']:
        print(json.dumps(_render_child(argv[1])))
        return 0
    ap = argparse.ArgumentParser(description=__doc__.split('\n\n')[0])
    sub = ap.add_subparsers(dest='cmd', required=True)
    p = sub.add_parser('scan', help='list plugins (each binary probed in a child process)')
    p.add_argument('--ladspa-path', action='append', help='LADSPA folder (repeatable; default LADSPA_PATH or system)')
    p.add_argument('--lv2-path', action='append', help='LV2 folder (repeatable; default LV2_PATH or system)')
    p.add_argument('--clap-path', action='append', help='CLAP folder (repeatable; default CLAP_PATH or system)')
    p.add_argument('--timeout', type=float, default=DEFAULT_TIMEOUT, help='seconds per plugin binary')
    p.add_argument('--json', action='store_true')
    p = sub.add_parser('info', help='describe one plugin binary')
    g = p.add_mutually_exclusive_group(required=True)
    g.add_argument('--ladspa')
    g.add_argument('--clap')
    g.add_argument('--lv2-bundle')
    p.add_argument('--timeout', type=float, default=DEFAULT_TIMEOUT)
    p = sub.add_parser('render', help='process an audio file offline')
    p.add_argument('input')
    p.add_argument('output')
    g = p.add_mutually_exclusive_group(required=True)
    g.add_argument('--ladspa', help='LADSPA .so file')
    g.add_argument('--lv2', help='LV2 plugin URI (rendered by FFmpeg)')
    p.add_argument('--label', help='LADSPA plugin label inside the file (default: first)')
    p.add_argument('--lv2-path', action='append', help='folder holding the .lv2 bundle')
    p.add_argument('--param', action='append', metavar='NAME=VALUE', help='control value (repeatable)')
    p.add_argument('--engine', choices=('ffmpeg', 'ctypes'), default='ffmpeg', help='LADSPA host to use')
    p.add_argument('--timeout', type=float, default=300, help='overall render time limit in seconds')
    p.add_argument('--force', action='store_true', help='replace an existing output file')
    args = ap.parse_args(argv)
    try:
        if args.cmd == 'scan':
            return scan(args)
        if args.cmd == 'info':
            if args.lv2_bundle:
                res = lv2_describe(args.lv2_bundle)
            else:
                res = probe('ladspa' if args.ladspa else 'clap', args.ladspa or args.clap, args.timeout)
            print(json.dumps(res, indent=2))
            return 1 if res and 'error' in res[0] else 0
        return render(args)
    except (tc.FormatError, FileExistsError, OSError, subprocess.TimeoutExpired) as exc:
        print(f'ERROR: {exc}', file=sys.stderr)
        return 2


if __name__ == '__main__':
    sys.exit(main())

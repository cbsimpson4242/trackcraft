"""Render a trusted effect to a new stereo WAV in a separate process."""
# SPDX-License-Identifier: GPL-3.0-or-later
import argparse
import os
from pathlib import Path
import subprocess
import sys
import tempfile

def run(*args):
    subprocess.run(args, check=True, timeout=180, stdin=subprocess.DEVNULL)

def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("plugin", type=Path)
    p.add_argument("source", type=Path)
    p.add_argument("output", type=Path)
    p.add_argument("--id", help="CLAP identifier or VST3 plugin name")
    args = p.parse_args()
    if args.output.suffix.lower() != ".wav" or os.path.lexists(args.output):
        p.error("Choose a new WAV filename")
    plugin = args.plugin.resolve(strict=True)
    ext = plugin.suffix.lower()
    if ext not in (".clap", ".vst3") or (ext == ".clap" and not args.id):
        p.error("Choose a .vst3 or specify a .clap with --id")
    ff = ["ffmpeg", "-nostdin", "-v", "error", "-n"]
    raw = ["-f", "f32le", "-ac", "2", "-ar", "48000"]
    with tempfile.TemporaryDirectory(dir=args.output.parent) as tmp:
        src, dst, wav = (Path(tmp)/name for name in ("in.pcm", "out.pcm", "result.wav"))
        run(*ff, "-i", args.source.resolve(strict=True), "-t", "601", *raw, src)
        if not 0 < src.stat().st_size <= 600*48000*8:
            p.error("Use a stem up to ten minutes long")
        if ext == ".clap":
            helper = os.environ.get("TRACKCRAFT_CLAP", Path(__file__).with_name("trackcraft-clap"))
            run(helper, plugin, args.id, src, dst)
        else:
            run(sys.executable, Path(__file__).resolve(), "_vst", plugin, args.id or "", src, dst)
        if not dst.is_file() or src.stat().st_size != dst.stat().st_size:
            p.error("Plugin returned an incomplete render")
        run(*ff, *raw, "-i", dst, "-c:a", "pcm_f32le", wav)
        os.link(wav, args.output)

def vst(path, name, src, dst):
    import numpy as np
    from pedalboard import load_plugin
    fx = load_plugin(path, **({"plugin_name":name} if name else {}))
    if not fx.is_effect:
        sys.exit("Choose a stereo VST3 effect")
    a = np.fromfile(src, dtype="<f4").reshape((-1, 2))
    if len(a) < 3:
        sys.exit("Empty or invalid audio")
    y = fx(a.T.copy(), sample_rate=48000)
    if y.shape != a.T.shape or not np.isfinite(y).all():
        sys.exit("Plugin returned invalid audio")
    y.T.astype("<f4").tofile(dst)

if __name__ == "__main__":
    try:
        if len(sys.argv)==6 and sys.argv[1]=="_vst":
            vst(*sys.argv[2:])
        else:
            main()
    except (OSError, subprocess.SubprocessError) as exc:
        sys.exit(str(exc))

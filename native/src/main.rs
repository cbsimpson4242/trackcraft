// SPDX-License-Identifier: GPL-3.0-or-later
//! trackcraft-native: offline/realtime audio engine for TrackCraft projects.

mod audio_io;
mod dsp;
mod jack;
mod media;
mod project;
mod render;
mod room;
mod sinks;
mod util;
#[cfg(test)]
mod tests;

use media::FrameSource;
use project::{Project, SourceKind};
use render::{render, RenderOptions, Stem, Workspace};
use serde_json::{json, Value};
use sinks::{open_output, NullSink, OutputSpec, SampleFormat, Sink};
use std::path::{Path, PathBuf};
use util::{db_to_gain, err, fmt_time, gain_to_db, jnum, parse_time, Args, Error, Result, TempDir, TimeSpec};

const HELP: &str = "trackcraft-native - command line audio engine for TrackCraft

USAGE
  trackcraft-native <command> [options]

COMMANDS
  render  <project> -o <out>     Mix a .trackcraft file, JSON playlist or audio file
  play    <project>              Stream the mix to PipeWire, PulseAudio, ALSA or JACK
  capture -o <out>               Record from an input device
  analyze <audio>                Loudness (LUFS/LRA), sample and true peak
  inspect <project>              Show the resolved timeline and problems
  probe   <audio>                Show sample rate, channels and duration
  devices                        List playback and capture devices
  unpack  <file.trackcraft> <dir>  Extract embedded audio and a JSON playlist
  doctor                         Report available tools and codecs
  help | version

RENDER OPTIONS
  -o, --output FILE      .wav .flac .mp3 .ogg .opus .m4a .aiff, or - for raw f32le stdout
  --rate HZ              output sample rate (default: playlist, source or 48000)
  --channels 1|2         output channels (default 2)
  --bits 16|24|32f       PCM depth for WAV/FLAC/AIFF (default 24; 16 adds TPDF dither)
  --buffer FRAMES        processing block size (default 4096)
  --from T  --to T       render range: seconds, h:mm:ss or NNb (beats)
  --tail SECONDS         extra time after the last clip (default 0)
  --project-range        render the export range saved in a .trackcraft file
  --gain-db DB           fixed master trim
  --normalize-lufs L     two-pass loudness normalisation to L LUFS integrated
  --normalize-peak DB    two-pass sample-peak normalisation
  --ceiling DB           peak ceiling for normalisation gain (default -1.0)
  --true-peak            measure 4x oversampled true peak (dBTP); ceiling uses it
  --stems DIR            also write one file per audible track (post-fader)
  --stem-format EXT      stem file type (default wav)
  --mp3-bitrate KBPS     MP3/OGG/Opus/AAC bitrate (default 320 for MP3)
  --quality Q            encoder quality (-q:a for MP3, compression level for FLAC)
  --report FILE          write the JSON report to FILE as well
  --analyze-only         render and measure without writing audio
  --overwrite            replace existing outputs
  --bypass-unsupported   render without unknown effects instead of failing
  --temp-dir DIR         where private temporary files go (default $TMPDIR)
  --max-streams N        concurrent decoder limit (default 128)
  --quiet                no progress on stderr

PLAY / CAPTURE OPTIONS
  --backend auto|pipewire|pulse|alsa|jack   (capture also: lavfi for test signals)
  --device NAME          sink/source/port name (JACK: regular expression)
  --rate HZ --channels N --buffer FRAMES
  --duration T           capture length (default: until Ctrl-C)

Times in playlists are seconds unless \"units\": \"beats\". See native/README.md.
";

fn main() {
    util::install_signal_handlers();
    let mut argv: Vec<String> = std::env::args().skip(1).collect();
    if argv.is_empty() {
        eprint!("{HELP}");
        std::process::exit(2);
    }
    let cmd = argv.remove(0);
    let result = match cmd.as_str() {
        "render" => cmd_render(argv),
        "play" => cmd_play(argv),
        "capture" | "record" => cmd_capture(argv),
        "analyze" | "analyse" => cmd_analyze(argv),
        "inspect" => cmd_inspect(argv),
        "probe" => cmd_probe(argv),
        "devices" => cmd_devices(argv),
        "unpack" => cmd_unpack(argv),
        "doctor" => cmd_doctor(),
        "help" | "--help" | "-h" => {
            print!("{HELP}");
            Ok(())
        }
        "version" | "--version" | "-V" => {
            println!("trackcraft-native {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        other => Err(Error(format!("unknown command '{other}' (try: trackcraft-native help)"))),
    };
    if let Err(e) = result {
        if util::stop_requested() {
            // Children share our terminal's Ctrl-C, so their exit errors are expected.
            eprintln!("stopped");
            std::process::exit(130);
        }
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

const RENDER_VALUES: &[&str] = &[
    "-o", "--output", "--rate", "--channels", "--bits", "--buffer", "--from", "--to", "--tail", "--gain-db", "--normalize-lufs", "--normalize-peak", "--ceiling",
    "--stems", "--stem-format", "--mp3-bitrate", "--quality", "--report", "--temp-dir", "--max-streams", "--backend", "--device", "--duration",
];

fn seconds(spec: TimeSpec, p: Option<&Project>) -> Result<f64> {
    match spec {
        TimeSpec::Seconds(s) => Ok(s),
        TimeSpec::Beats(b) => match p {
            Some(p) => Ok(b * p.spb()),
            None => err("beat times need a project with a tempo"),
        },
    }
}

fn one_path(a: &mut Args, what: &str) -> Result<PathBuf> {
    let mut pos = a.positionals();
    if pos.len() != 1 {
        return err(format!("expected exactly one {what}"));
    }
    Ok(PathBuf::from(pos.remove(0)))
}

fn validate_rate(rate: u32) -> Result<u32> {
    if !(8000..=384000).contains(&rate) {
        return err(format!("sample rate {rate} is outside 8000..384000"));
    }
    Ok(rate)
}

struct Common {
    rate: Option<u32>,
    channels: Option<usize>,
    block: usize,
    from: Option<TimeSpec>,
    to: Option<TimeSpec>,
}

fn common(a: &mut Args) -> Result<Common> {
    Ok(Common {
        rate: a.num::<u32>(&["--rate"])?.map(validate_rate).transpose()?,
        channels: a.num::<usize>(&["--channels"])?,
        block: a.num::<usize>(&["--buffer"])?.unwrap_or(4096).clamp(64, 65536),
        from: a.value(&["--from"]).map(|s| parse_time(&s)).transpose()?,
        to: a.value(&["--to"]).map(|s| parse_time(&s)).transpose()?,
    })
}

fn render_options(p: &Project, c: &Common, _temp: &Path, rate: u32, channels: usize) -> Result<RenderOptions> {
    let from = c.from.map(|t| seconds(t, Some(p))).transpose()?.unwrap_or(0.0);
    let to = c.to.map(|t| seconds(t, Some(p))).transpose()?;
    Ok(RenderOptions {
        rate,
        channels,
        block: c.block,
        from,
        to,
        tail: 0.0,
        true_peak: false,
        gain: 1.0,
        max_streams: 128,
        lookahead: 2.0,
        progress: false,
    })
}

fn loudness_json(l: &dsp::Loudness) -> Value {
    json!({
        "integratedLufs": jnum(l.integrated),
        "loudnessRangeLu": jnum(l.range),
        "momentaryMaxLufs": jnum(l.momentary_max),
        "shortTermMaxLufs": jnum(l.short_term_max),
        "samplePeakDbfs": jnum(l.peak_db),
        "truePeakDbtp": l.true_peak_db.map(jnum).unwrap_or(Value::Null),
        "clippedSamples": l.clipped,
    })
}

fn load_checked(path: &Path, bypass: bool) -> Result<Project> {
    let mut p = project::load(path)?;
    project::check_devices(&mut p, bypass)?;
    Ok(p)
}

fn sanitize(name: &str) -> String {
    let s: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    let s = s.trim_matches('_').chars().take(60).collect::<String>();
    if s.is_empty() {
        "track".into()
    } else {
        s
    }
}

fn cmd_render(argv: Vec<String>) -> Result<()> {
    let mut a = Args::parse(argv, RENDER_VALUES)?;
    let c = common(&mut a)?;
    let output = a.value(&["-o", "--output"]).map(PathBuf::from);
    let analyze_only = a.flag(&["--analyze-only"]);
    let overwrite = a.flag(&["--overwrite", "-y"]);
    let bypass = a.flag(&["--bypass-unsupported"]);
    let true_peak = a.flag(&["--true-peak"]);
    let quiet = a.flag(&["--quiet", "-q"]);
    let use_range = a.flag(&["--project-range"]);
    let fmt = SampleFormat::parse(&a.value(&["--bits"]).unwrap_or_else(|| "24".into()))?;
    let tail = a.num::<f64>(&["--tail"])?.unwrap_or(0.0);
    let gain_db = a.num::<f64>(&["--gain-db"])?.unwrap_or(0.0);
    let norm_lufs = a.num::<f64>(&["--normalize-lufs"])?;
    let norm_peak = a.num::<f64>(&["--normalize-peak"])?;
    let ceiling_arg = a.num::<f64>(&["--ceiling"])?;
    let stems_dir = a.value(&["--stems"]).map(PathBuf::from);
    let stem_ext = a.value(&["--stem-format"]).unwrap_or_else(|| "wav".into());
    let mp3_bitrate = a.num::<u32>(&["--mp3-bitrate"])?;
    let quality = a.value(&["--quality"]);
    let report_path = a.value(&["--report"]).map(PathBuf::from);
    let temp_base = a.value(&["--temp-dir"]).map(PathBuf::from);
    let max_streams = a.num::<usize>(&["--max-streams"])?.unwrap_or(128).max(1);
    let input = one_path(&mut a, "project, playlist or audio file")?;
    a.finish()?;
    if output.is_none() && !analyze_only {
        return err("render needs -o FILE (or --analyze-only)");
    }
    if !(0.0..=3600.0).contains(&tail) || !gain_db.is_finite() || gain_db.abs() > 60.0 {
        return err("--tail must be 0..3600 seconds and --gain-db within ±60");
    }
    if norm_lufs.is_some() && norm_peak.is_some() {
        return err("use either --normalize-lufs or --normalize-peak");
    }
    let started = std::time::Instant::now();
    let p = load_checked(&input, bypass)?;
    let rate = validate_rate(c.rate.or(p.sample_rate).unwrap_or(48000))?;
    let channels = c.channels.or(p.channels).unwrap_or(2);
    if !(1..=2).contains(&channels) {
        return err("--channels must be 1 or 2 for mixes");
    }
    let norm_lufs = norm_lufs.or(p.normalize_lufs);
    let ceiling = ceiling_arg.or(p.ceiling_db).unwrap_or(-1.0);
    if let Some(l) = norm_lufs {
        if !(-70.0..=0.0).contains(&l) {
            return err("--normalize-lufs must be between -70 and 0");
        }
    }
    let temp = TempDir::new(temp_base.as_deref())?;
    let mut ws = Workspace::new(&temp.path);
    let mut o = render_options(&p, &c, &temp.path, rate, channels)?;
    if use_range {
        let Some((a, b)) = p.range else { return err("--project-range: the project has no saved range") };
        o.from = a;
        o.to = Some(b);
    }
    o.tail = tail;
    o.true_peak = true_peak;
    o.max_streams = max_streams;
    o.progress = !quiet;
    let mut warnings = p.warnings.clone();
    let mut gain = db_to_gain(gain_db);
    let mut normalization = Value::Null;
    if norm_lufs.is_some() || norm_peak.is_some() {
        if !quiet {
            eprintln!("pass 1/2: measuring {} ({})", p.name, fmt_time(render::timeline_end(&p, &o) - o.from));
        }
        o.gain = gain;
        let m = render(&p, &o, &mut ws, &mut NullSink, &mut [])?;
        let l = &m.loudness;
        let peak = l.true_peak_db.unwrap_or(l.peak_db);
        let mut change = match (norm_lufs, norm_peak) {
            (Some(t), _) => {
                if !l.integrated.is_finite() {
                    return err("cannot loudness-normalise: the mix is silent (below the -70 LUFS gate)");
                }
                t - l.integrated
            }
            (_, Some(t)) => {
                if !peak.is_finite() {
                    return err("cannot peak-normalise a silent mix");
                }
                t - peak
            }
            _ => 0.0,
        };
        let mut limited = false;
        if norm_lufs.is_some() && peak.is_finite() && peak + change > ceiling {
            limited = true;
            let wanted = change;
            change = ceiling - peak;
            warnings.push(format!(
                "loudness target not reached: {:+.2} dB would put the {} peak at {:.2} dB, above the {:.1} dB ceiling; applied {:+.2} dB instead (no limiter is used)",
                wanted,
                if l.true_peak_db.is_some() { "true" } else { "sample" },
                peak + wanted,
                ceiling,
                change
            ));
        }
        gain *= db_to_gain(change);
        normalization = json!({"mode": if norm_lufs.is_some() {"lufs"} else {"peak"}, "target": norm_lufs.or(norm_peak), "measured": loudness_json(l), "gainDb": jnum(change), "limitedByCeiling": limited, "ceilingDb": ceiling});
        if !quiet {
            eprintln!("pass 2/2: applying {:+.2} dB", change);
        }
    }
    o.gain = gain;
    let spec = OutputSpec { fmt, encode: media::EncodeOptions { bits: 24, mp3_bitrate, quality }, overwrite, log_dir: Some(temp.path.clone()) };
    let mut sink: Box<dyn Sink> = match (&output, analyze_only) {
        (Some(path), false) => open_output(path, rate, channels, &spec)?,
        _ => Box::new(NullSink),
    };
    let mut stems: Vec<Stem> = Vec::new();
    let mut stem_files = Vec::new();
    if let Some(dir) = &stems_dir {
        std::fs::create_dir_all(dir)?;
        let audible = render::audible_tracks(&p);
        for (ti, t) in p.tracks.iter().enumerate() {
            if !audible[ti] || t.clips.is_empty() {
                continue;
            }
            let path = dir.join(format!("{:02}-{}.{}", ti + 1, sanitize(&t.name), stem_ext));
            stems.push(Stem { track: ti, sink: open_output(&path, rate, channels, &spec)? });
            stem_files.push(json!({"track": t.name, "file": path}));
        }
    }
    if !quiet {
        eprintln!("rendering {} -> {}", p.name, output.as_ref().map(|o| o.display().to_string()).unwrap_or_else(|| "(analysis only)".into()));
    }
    let r = render(&p, &o, &mut ws, sink.as_mut(), &mut stems)?;
    sink.finish()?;
    for s in stems {
        s.sink.finish()?;
    }
    warnings.extend(r.approximations.iter().cloned());
    if r.loudness.clipped > 0 {
        warnings.push(format!("{} samples exceed full scale; integer outputs are clipped (lower --gain-db or normalise)", r.loudness.clipped));
    }
    let elapsed = started.elapsed().as_secs_f64();
    let report = json!({
        "project": p.name,
        "input": input,
        "output": output,
        "sampleRate": rate,
        "channels": channels,
        "bits": format!("{fmt:?}"),
        "from": jnum(o.from),
        "durationSeconds": jnum(r.seconds),
        "duration": fmt_time(r.seconds),
        "frames": r.frames,
        "tracks": p.tracks.len(),
        "clips": p.clip_count(),
        "sources": p.sources.len(),
        "masterGainDb": jnum(gain_to_db(p.master * gain)),
        "normalization": normalization,
        "loudness": loudness_json(&r.loudness),
        "stems": stem_files,
        "peakConcurrentDecoders": r.peak_streams,
        "cachedSegments": r.cached_segments,
        "elapsedSeconds": jnum(elapsed),
        "realtimeFactor": jnum(r.seconds / elapsed.max(1e-9)),
        "warnings": warnings,
    });
    emit_report(&report, report_path.as_deref(), output.as_deref().map(|p| p.as_os_str() == "-").unwrap_or(false))
}

fn emit_report(report: &Value, path: Option<&Path>, stdout_busy: bool) -> Result<()> {
    let text = serde_json::to_string_pretty(report)?;
    if let Some(p) = path {
        std::fs::write(p, format!("{text}\n"))?;
    }
    if stdout_busy {
        eprintln!("{text}");
    } else {
        println!("{text}");
    }
    Ok(())
}

fn stream_params(a: &mut Args, c: &Common, default_rate: u32, default_ch: usize) -> Result<audio_io::StreamParams> {
    Ok(audio_io::StreamParams {
        rate: c.rate.unwrap_or(default_rate),
        channels: c.channels.unwrap_or(default_ch).clamp(1, 32),
        buffer: c.block,
        device: a.value(&["--device"]),
    })
}

fn cmd_play(argv: Vec<String>) -> Result<()> {
    let mut a = Args::parse(argv, RENDER_VALUES)?;
    let c = common(&mut a)?;
    let backend = a.value(&["--backend"]).unwrap_or_else(|| "auto".into());
    let bypass = a.flag(&["--bypass-unsupported"]);
    let gain_db = a.num::<f64>(&["--gain-db"])?.unwrap_or(0.0);
    let temp_base = a.value(&["--temp-dir"]).map(PathBuf::from);
    let sp_dev = a.value(&["--device"]);
    let input = one_path(&mut a, "project, playlist or audio file")?;
    a.finish()?;
    let p = load_checked(&input, bypass)?;
    let backend = audio_io::choose(&backend, true)?;
    let channels = c.channels.or(p.channels).unwrap_or(2);
    if !(1..=2).contains(&channels) {
        return err("--channels must be 1 or 2 for playback of a mix");
    }
    let params = audio_io::StreamParams { rate: c.rate.or(p.sample_rate).unwrap_or(48000), channels, buffer: c.block, device: sp_dev };
    let temp = TempDir::new(temp_base.as_deref())?;
    let (player, rate) = audio_io::Player::open(backend, &params, Some(temp.path.join("player.log")))?;
    let mut ws = Workspace::new(&temp.path);
    let mut o = render_options(&p, &c, &temp.path, rate, channels)?;
    o.gain = db_to_gain(gain_db);
    eprintln!("playing {} via {} at {} Hz, {} ch (Ctrl-C stops)", p.name, backend.name(), rate, channels);
    let mut player: Box<audio_io::Player> = Box::new(player);
    let r = render(&p, &o, &mut ws, player.as_mut(), &mut []);
    let xruns = player.xruns();
    match r {
        Ok(r) => {
            player.finish()?;
            println!("{}", serde_json::to_string_pretty(&json!({"backend": backend.name(), "sampleRate": rate, "played": fmt_time(r.seconds), "xruns": xruns, "loudness": loudness_json(&r.loudness)}))?);
            Ok(())
        }
        Err(e) => Err(e),
    }
}

fn cmd_capture(argv: Vec<String>) -> Result<()> {
    let mut a = Args::parse(argv, RENDER_VALUES)?;
    let c = common(&mut a)?;
    let output = a.value(&["-o", "--output"]).map(PathBuf::from).ok_or_else(|| Error("capture needs -o FILE".into()))?;
    let backend = audio_io::choose(&a.value(&["--backend"]).unwrap_or_else(|| "auto".into()), false)?;
    let duration = a.value(&["--duration"]).map(|s| parse_time(&s)).transpose()?.map(|t| seconds(t, None)).transpose()?;
    let fmt = SampleFormat::parse(&a.value(&["--bits"]).unwrap_or_else(|| "24".into()))?;
    let overwrite = a.flag(&["--overwrite", "-y"]);
    let true_peak = a.flag(&["--true-peak"]);
    let temp_base = a.value(&["--temp-dir"]).map(PathBuf::from);
    let report_path = a.value(&["--report"]).map(PathBuf::from);
    let params = stream_params(&mut a, &c, 48000, 2)?;
    a.finish()?;
    validate_rate(params.rate)?;
    let temp = TempDir::new(temp_base.as_deref())?;
    let (mut rec, rate) = audio_io::Recorder::open(backend, &params, Some(temp.path.join("capture.log")))?;
    let ch = params.channels;
    let spec = OutputSpec { fmt, encode: media::EncodeOptions { bits: 24, mp3_bitrate: None, quality: None }, overwrite, log_dir: Some(temp.path.clone()) };
    let mut sink = open_output(&output, rate, ch, &spec)?;
    let mut meter = dsp::Meter::new(rate, ch, true_peak);
    let total = duration.map(|d| (d * rate as f64).round() as u64);
    eprintln!("capturing via {} at {} Hz, {} ch{} (Ctrl-C stops)", backend.name(), rate, ch, duration.map(|d| format!(" for {}", fmt_time(d))).unwrap_or_default());
    let mut buf = vec![0f32; params.buffer.max(256) * ch];
    let mut got: u64 = 0;
    loop {
        if util::stop_requested() || total.map(|t| got >= t).unwrap_or(false) {
            break;
        }
        let want = total.map(|t| ((t - got) as usize).min(buf.len() / ch)).unwrap_or(buf.len() / ch);
        let n = match rec.read(&mut buf[..want * ch]) {
            Ok(n) => n,
            Err(e) if util::stop_requested() && e.0 == "interrupted" => 0,
            Err(e) => return Err(e),
        };
        if n == 0 {
            break;
        }
        meter.push(&buf[..n * ch]);
        sink.write(&buf[..n * ch])?;
        got += n as u64;
    }
    let xruns = rec.xruns();
    drop(rec);
    sink.finish()?;
    let report = json!({"backend": backend.name(), "output": output, "sampleRate": rate, "channels": ch, "frames": got, "duration": fmt_time(got as f64 / rate as f64), "durationSeconds": jnum(got as f64 / rate as f64), "xruns": xruns, "loudness": loudness_json(&meter.result())});
    if total.map(|t| got < t).unwrap_or(false) && !util::stop_requested() {
        eprintln!("warning: input ended after {}", fmt_time(got as f64 / rate as f64));
    }
    emit_report(&report, report_path.as_deref(), false)
}

fn cmd_analyze(argv: Vec<String>) -> Result<()> {
    let mut a = Args::parse(argv, &["--temp-dir", "--report"])?;
    let true_peak = a.flag(&["--true-peak"]);
    let temp_base = a.value(&["--temp-dir"]).map(PathBuf::from);
    let report_path = a.value(&["--report"]).map(PathBuf::from);
    let input = one_path(&mut a, "audio file")?;
    a.finish()?;
    let temp = TempDir::new(temp_base.as_deref())?;
    let (l, secs, rate, ch) = render::analyze_file(&input, true_peak, &temp.path)?;
    let report = json!({"input": input, "sampleRate": rate, "channels": ch, "durationSeconds": jnum(secs), "duration": fmt_time(secs), "loudness": loudness_json(&l)});
    emit_report(&report, report_path.as_deref(), false)
}

fn cmd_probe(argv: Vec<String>) -> Result<()> {
    let mut a = Args::parse(argv, &[])?;
    let input = one_path(&mut a, "audio file")?;
    a.finish()?;
    let i = media::probe(&input)?;
    println!("{}", serde_json::to_string_pretty(&json!({"input": input, "codec": i.codec, "sampleRate": i.rate, "channels": i.channels, "durationSeconds": jnum(i.duration), "duration": fmt_time(i.duration)}))?);
    Ok(())
}

fn project_json(p: &Project) -> Value {
    let sources: Vec<Value> = p
        .sources
        .iter()
        .map(|s| {
            json!({"label": s.label, "kind": match &s.kind { SourceKind::File(f) => json!({"file": f}), SourceKind::Embedded{offset, ..} => json!({"embeddedOffset": offset}) },
            "sampleRate": s.rate, "channels": s.channels, "durationSeconds": jnum(s.duration)})
        })
        .collect();
    let tracks: Vec<Value> = p
        .tracks
        .iter()
        .map(|t| {
            json!({"name": t.name, "volume": jnum(t.volume), "pan": jnum(t.pan), "mute": t.mute, "solo": t.solo,
            "devices": t.devices.iter().map(|d| json!({"type": d.kind, "enabled": d.enabled, "params": d.params, "supported": project::EFFECTS.contains(&d.kind.as_str())})).collect::<Vec<_>>(),
            "clips": t.clips.iter().map(|c| json!({"source": c.source, "start": jnum(c.start), "end": jnum(c.end()), "cue": jnum(c.src_offset),
                "sourceSeconds": jnum(c.src_len), "speed": c.speed, "repeats": c.repeats, "gain": jnum(c.gain), "fadeIn": jnum(c.fade_in), "fadeOut": jnum(c.fade_out),
                "pitch": c.pitch, "reverse": c.reverse, "stretch": c.stretch})).collect::<Vec<_>>()})
        })
        .collect();
    json!({"name": p.name, "bpm": p.bpm, "master": p.master, "endSeconds": jnum(p.end()), "end": fmt_time(p.end()), "sources": sources, "tracks": tracks})
}

fn cmd_inspect(argv: Vec<String>) -> Result<()> {
    let mut a = Args::parse(argv, &[])?;
    let input = one_path(&mut a, "project")?;
    a.finish()?;
    let mut p = project::load(&input)?;
    let mut v = project_json(&p);
    let problems = match project::check_devices(&mut p, false) {
        Ok(()) => Vec::new(),
        Err(e) => vec![e.0],
    };
    v["warnings"] = json!(p.warnings);
    v["errors"] = json!(problems);
    println!("{}", serde_json::to_string_pretty(&v)?);
    if !problems.is_empty() {
        return err("project has unsupported content (see errors)");
    }
    Ok(())
}

fn cmd_devices(argv: Vec<String>) -> Result<()> {
    let mut a = Args::parse(argv, &["--backend"])?;
    let backend = a.value(&["--backend"]).unwrap_or_else(|| "all".into());
    a.finish()?;
    println!("{}", serde_json::to_string_pretty(&audio_io::list(&backend)?)?);
    Ok(())
}

/// Write embedded sources to WAV and the arrangement as a JSON playlist in
/// seconds, so it can be edited or rendered without the browser.
fn cmd_unpack(argv: Vec<String>) -> Result<()> {
    let mut a = Args::parse(argv, &[])?;
    let pos = a.positionals();
    a.finish()?;
    if pos.len() != 2 {
        return err("usage: unpack <file.trackcraft> <directory>");
    }
    let p = project::load_trackcraft(Path::new(&pos[0]))?;
    let dir = PathBuf::from(&pos[1]);
    std::fs::create_dir_all(&dir)?;
    let playlist = dir.join("project.json");
    if playlist.exists() {
        return err(format!("{} already exists", playlist.display()));
    }
    let files = render::extract_sources(&p, &dir)?;
    let tracks: Vec<Value> = p
        .tracks
        .iter()
        .map(|t| {
            json!({"name": t.name, "volume": t.volume, "pan": t.pan, "mute": t.mute, "solo": t.solo,
            "phase": t.phase, "mono": t.mono, "send": t.send,
            "automation": t.automation.iter().map(|(time, value)| json!({"time": time, "value": value})).collect::<Vec<_>>(),
            "devices": t.devices.iter().map(|d| json!({"type": d.kind, "enabled": d.enabled, "params": d.params})).collect::<Vec<_>>(),
            "clips": t.clips.iter().map(|c| json!({"file": files[c.source].file_name().unwrap().to_string_lossy(), "start": c.start, "cue": c.src_offset,
                "duration": c.rep_len(), "speed": c.speed, "repeats": c.repeats, "gain": c.gain, "fadeIn": c.fade_in, "fadeOut": c.fade_out,
                "pitch": c.pitch, "reverse": c.reverse, "stretch": c.stretch})).collect::<Vec<_>>()})
        })
        .collect();
    let v = json!({"format": "trackcraft-playlist", "version": 1, "name": p.name, "bpm": p.bpm, "units": "seconds", "master": p.master, "sampleRate": 48000, "tracks": tracks});
    std::fs::write(&playlist, serde_json::to_string_pretty(&v)? + "\n")?;
    println!("{}", serde_json::to_string_pretty(&json!({"playlist": playlist, "sources": files}))?);
    Ok(())
}

fn cmd_doctor() -> Result<()> {
    let tools = ["ffmpeg", "ffprobe", "pw-cat", "pw-dump", "pacat", "pactl", "aplay", "arecord"];
    let found: serde_json::Map<String, Value> = tools.iter().map(|t| (t.to_string(), json!(util::which(t)))).collect();
    let jack = match jack::list_ports() {
        Ok((_, _, rate, buf)) => json!({"library": true, "server": true, "sampleRate": rate, "bufferSize": buf}),
        Err(e) => json!({"library": !e.0.contains("not installed"), "server": false, "note": e.0}),
    };
    let v = json!({
        "version": env!("CARGO_PKG_VERSION"),
        "tools": found,
        "ffmpeg": {"rubberband": media::has_filter("rubberband"), "flac": media::has_encoder("flac"), "libmp3lame": media::has_encoder("libmp3lame"),
                    "libvorbis": media::has_encoder("libvorbis"), "libopus": media::has_encoder("libopus"), "aac": media::has_encoder("aac")},
        "jack": jack,
        "alsaCards": std::path::Path::new("/proc/asound/pcm").exists(),
    });
    println!("{}", serde_json::to_string_pretty(&v)?);
    Ok(())
}

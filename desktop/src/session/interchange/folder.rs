// SPDX-License-Identifier: GPL-3.0-or-later
//! A project as a folder: `project.json` with everything a `.tcs` file says,
//! the audio as WAV files with readable names, and a description to read.
//! The audio can be changed in other programs as long as its length stays.
use crate::lang::{own, say};
use super::{super::*, frames, zip::inside, Report};
use crate::audio::exact::Exact;
use serde_json::Value;
use std::{collections::HashMap, fs};
use stretch::Progress;

pub const PROJECT: &str = "project.json";
const FORMAT: &str = "TrackCraft project folder";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Folder {
    format: String,
    version: u32,
    title: String,
    /// Files of the tracks and of the samples, in the order of the project.
    audio: Vec<String>,
    samples: Vec<String>,
    /// Clips of audio on tracks that have notes as well.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    tapes: Vec<String>,
    /// Files with the longer states of plug-ins.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    states: Vec<String>,
    /// Files with the frames that audio of another rate was made of, as 32-bit
    /// floats in stereo, and what the WAV file beside each of them holds.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    originals: Vec<(String, String)>,
    project: Value,
}
/// Tells whether a file was edited: the frames in it, boiled down.
struct Sum(u64);
impl Sum {
    fn add(&mut self, bytes: &[u8]) {
        for b in bytes.as_chunks::<4>().0 {
            let x = self.0 ^ u64::from(u32::from_le_bytes(*b));
            self.0 = (x.wrapping_mul(0x9E37_79B9_7F4A_7C15)).rotate_left(29);
        }
    }
    fn of(m: &Media) -> Result<String> {
        let mut sum = Self(m.frames);
        frames(m, 0, m.frames, &Progress::default(), &mut |b| {
            sum.add(b);
            Ok(())
        })?;
        Ok(format!("{:016x}", sum.0))
    }
}

fn file_name(name: &str) -> String {
    let name: String = name
        .chars()
        .map(|c| match c {
            c if c.is_alphanumeric() || " -_".contains(c) => c,
            _ => '_',
        })
        .take(48)
        .collect();
    name.trim().into()
}
/// The name of the audio beside the notes of a track, whose own is `name`.
fn second(name: &str) -> String {
    let stem = name.strip_suffix(".wav").unwrap_or(name);
    format!("{stem} (audio clips).wav")
}
/// Write a new folder. Nothing that exists is changed.
pub fn write(s: &Session, title: &str, path: &Path, progress: &Progress) -> Result<()> {
    ensure!(!s.tracks.is_empty(), "Add a track before exporting");
    ensure!(!path.try_exists()?, "Choose a new folder");
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty());
    let parent = parent.unwrap_or(Path::new("."));
    let stage = tempfile::tempdir_in(parent)?;
    // What a project file would say, up to the audio.
    let (project, banked, long) = s.manifest();
    let project = serde_json::to_value(&project)?;
    let digits = if s.tracks.len() > 99 { 3 } else { 2 };
    let audio: Vec<String> = s
        .tracks
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let name = file_name(&t.lane.name);
            format!("audio/{number:0digits$} {name}.wav", number = i + 1).replace(" .wav", ".wav")
        })
        .collect();
    let samples: Vec<String> = (1..=banked.len())
        .map(|i| format!("samples/{i:04}.wav"))
        .collect();
    let tapes: Vec<(usize, &Arc<Media>)> = mixed::tapes(&s.tracks).collect();
    let beside: Vec<String> = tapes.iter().map(|t| second(&audio[t.0])).collect();
    let media = s.tracks.iter().map(|t| &t.media).chain(&banked);
    let media = media.chain(tapes.iter().map(|t| t.1));
    progress.begin(media.clone().map(|m| m.frames * 8).sum());
    fs::create_dir(stage.path().join("audio"))?;
    if !samples.is_empty() {
        fs::create_dir(stage.path().join("samples"))?;
    }
    for (m, name) in media.zip(audio.iter().chain(&samples).chain(&beside)) {
        let mut out = BufWriter::with_capacity(1 << 18, File::create(stage.path().join(name))?);
        out.write_all(&media::header(m.frames)?)?;
        frames(m, 0, m.frames, progress, &mut |b| Ok(out.write_all(b)?))?;
        out.into_inner().map_err(|e| e.into_error())?.sync_all()?;
    }
    let states: Vec<String> = (1..=long.sizes().len())
        .map(|i| format!("plug-ins/{i:04}.state"))
        .collect();
    if !states.is_empty() {
        fs::create_dir(stage.path().join("plug-ins"))?;
    }
    for (bytes, name) in long.all().zip(&states) {
        let mut out = File::create(stage.path().join(name))?;
        out.write_all(bytes)?;
        out.sync_all()?;
    }
    let mut originals = vec![];
    for (i, (l, parts)) in s.originals().into_iter().enumerate() {
        if i == 0 {
            fs::create_dir(stage.path().join("originals"))?;
        }
        let name = format!("originals/{:04}.frames", i + 1);
        let mut out = BufWriter::with_capacity(1 << 18, File::create(stage.path().join(&name))?);
        media::fine::store(&parts, &mut out)?;
        out.into_inner().map_err(|e| e.into_error())?.sync_all()?;
        let tape = || tapes.iter().find(|t| t.0 == l.track).map(|t| t.1);
        let beside = if l.tape { tape() } else { s.tracks.get(l.track).map(|t| &t.media) };
        originals.push((name, Sum::of(beside.context("Missing audio")?)?));
    }
    let text = describe(s, title, &audio);
    fs::write(stage.path().join("About this project.txt"), text)?;
    let folder = Folder {
        format: FORMAT.into(),
        version: 1,
        title: title.into(),
        audio,
        samples,
        tapes: beside,
        states,
        originals,
        project,
    };
    let mut out = File::create(stage.path().join(PROJECT))?;
    out.write_all(&serde_json::to_vec_pretty(&folder)?)?;
    out.sync_all()?;
    // Take the name first, then put the finished folder in its place.
    fs::create_dir(path)?;
    if let Err(e) = fs::rename(stage.path(), path) {
        let _ = fs::remove_dir(path);
        return Err(e.into());
    }
    let _ = stage.keep();
    File::open(parent)?.sync_all()?;
    Ok(())
}

fn describe(s: &Session, title: &str, audio: &[String]) -> String {
    use std::fmt::Write;
    let time = |f: u64| {
        let t = f * 1000 / RATE as u64;
        format!("{}:{:02}.{:03}", t / 60_000, t / 1000 % 60, t % 1000)
    };
    let mut out = String::new();
    out += &told!(
        "{title}\n\nA TrackCraft project as a folder. Open project.json, or drop the folder on\n\
         TrackCraft, to go on with it. All WAV files are 48 kHz, stereo, 32-bit float.\n",
        title = own(title)
    );
    if s.chosen != Rate::FILE {
        out += &told!("The project itself works at {own}.\n", own = own(&s.chosen.name()));
    }
    out += &told!(
        "Files can be edited elsewhere if they keep their length.\n\nTempo and meter\n"
    );
    for x in s.sections() {
        let _ = writeln!(out, "  {}  {}", time(x.frame), x.words());
    }
    if !s.tonal.is_default() {
        let _ = writeln!(out, "\n{}", say(crate::lang::twice::arm::TONALITY));
        let start = key::Mark {
            frame: 0,
            key: s.tonal.key,
        };
        for m in [start].iter().chain(&s.tonal.marks) {
            let label = m.key.map_or(say("No key").into(), |k| k.told());
            let _ = writeln!(out, "  {}  {label}", time(m.frame));
        }
    }
    if !s.cues.is_empty() {
        let _ = writeln!(out, "\n{}", say("Markers"));
        for f in &s.cues {
            let _ = writeln!(out, "  {}  {}", time(f.frame), f.name);
        }
    }
    for (what, text) in [("By", &s.info.author), ("Notes", &s.info.comments)] {
        if !text.is_empty() {
            let _ = writeln!(out, "\n{}: {text}", say(what));
        }
    }
    let _ = writeln!(out, "\n{}", say("Tracks"));
    for line in s.outline(true) {
        let deep = "  ".repeat(line.depth.into());
        let i = match line.row {
            folders::Row::Track(i) => i,
            folders::Row::Folder(k) => {
                let _ = writeln!(out, "{deep}  {}", told!("{name} (folder)", name = s.folders[k].name));
                continue;
            }
        };
        let (t, file) = (&s.tracks[i], &audio[i]);
        let l = &t.lane;
        let db = if l.volume > 0. {
            20. * l.volume.xlog10()
        } else {
            f64::NEG_INFINITY
        };
        let kind = if t.sequence().is_ok() {
            "notes, rendered"
        } else {
            "audio"
        };
        let _ = writeln!(out, "{deep}  {} ({}: {file})", l.name, say(kind));
        let _ = writeln!(
            out,
            "{deep}    {}{}{}",
            told!("{db:.1} dB, pan {pan:.0}", db, pan = l.pan * 100.),
            if l.mute { say(", muted") } else { "" },
            if l.solo { say(", solo") } else { "" }
        );
        for c in l.clips.iter().filter(|c| !c.is_blank()) {
            let name = match c.cue().name.as_str() {
                "" => String::new(),
                n => format!(" \"{n}\""),
            };
            let from = match c.events() {
                Some(e) => told!("{what} events", what = e.len()),
                None => told!("from {time} in the file", time = time(c.offset)),
            };
            let _ = writeln!(
                out,
                "{deep}    {}{name}, {from}{}",
                told!("{start} to {end}", start = time(c.start), end = time(c.end())),
                if c.silent { say(", silent") } else { "" }
            );
        }
    }
    if !s.routing.buses.is_empty() {
        let _ = writeln!(out, "\n{}", say("Buses"));
        for b in &s.routing.buses {
            let _ = writeln!(out, "  {}", b.name);
        }
    }
    out
}

/// Read a folder, or its `project.json`.
pub fn read(path: &Path, progress: &Progress, report: &mut Report) -> Result<(Session, String)> {
    let dir = if path.is_dir() {
        path
    } else {
        path.parent().context("Missing folder")?
    };
    let dir = fs::canonicalize(if dir.as_os_str().is_empty() {
        Path::new(".")
    } else {
        dir
    })?;
    let list = dir.join(PROJECT);
    ensure!(list.is_file(), "This folder holds no TrackCraft project");
    ensure!(
        list.metadata()?.len() <= crate::session::head::MAX_HEADER * 4,
        "The project description is too large"
    );
    let folder: Folder = serde_json::from_slice(&fs::read(&list)?).context("project.json")?;
    ensure!(
        folder.format == FORMAT,
        "This folder holds no TrackCraft project"
    );
    ensure!(
        folder.version == 1,
        "This project folder is from a later version"
    );
    let mut m: Manifest = serde_json::from_value(folder.project).context("project.json")?;
    let old = m.samples.sizes().to_vec();
    ensure!(
        folder.audio.len() == m.tracks.len()
            && folder.samples.len() == old.len()
            && folder.tapes.len() == m.tapes.len()
            && folder.states.len() == m.states.len()
            && folder.originals.len() == m.originals.len(),
        "The project description does not fit its files"
    );
    // Any file is read as audio, whatever program wrote it last.
    let mut known: HashMap<&String, Arc<Media>> = HashMap::new();
    for (name, bytes) in folder
        .audio
        .iter()
        .zip(m.tracks.iter().map(|t| t.1))
        .chain(folder.samples.iter().zip(old))
        .chain(folder.tapes.iter().zip(m.tapes.iter().map(|t| t.1)))
    {
        let file = fs::canonicalize(dir.join(inside(name)?))
            .with_context(|| told!("{name} is missing", name))?;
        ensure!(file.starts_with(&dir), "{name} leads out of the folder", name);
        let made = decode::decode(&file, Default::default(), progress).context(name.clone())?;
        let media = made.parts[0].media.clone();
        // A plain file of ours has eight bytes for each frame and a head.
        let frames = wave::frames_in(bytes)?;
        ensure!(
            media.frames == frames,
            "{name} has {frames2} frames instead of {frames}. Its length must stay",
            name,
            frames2 = media.frames,
            frames
        );
        if made.info.bits < 32 || made.info.rate != RATE {
            report.rough(told!(
                "{name} came back with another format and was converted",
                name));
        }
        known.insert(name, media);
    }
    let mut states = vec![];
    for (name, size) in folder.states.iter().zip(&m.states) {
        let file = fs::canonicalize(dir.join(inside(name)?))
            .with_context(|| told!("{name} is missing", name))?;
        ensure!(file.starts_with(&dir), "{name} leads out of the folder", name);
        ensure!(
            file.is_file() && file.metadata()?.len() == *size,
            "{name} is not the state that was exported",
            name);
        states.push(file);
    }
    let find = |name: &String| known.get(name).context("Missing audio");
    // The frames that audio was made of are of no use once that was edited.
    let mut originals = vec![];
    let mut listed = vec![];
    for (l, (name, sum)) in std::mem::take(&mut m.originals).into_iter().zip(&folder.originals) {
        let file = fs::canonicalize(dir.join(inside(name)?))
            .with_context(|| told!("{name} is missing", name))?;
        ensure!(file.starts_with(&dir), "{name} leads out of the folder", name);
        ensure!(
            file.is_file() && Some(file.metadata()?.len()) == l.frames.checked_mul(8),
            "{name} is not what was exported",
            name);
        let beside = match l.tape {
            true => m.tapes.iter().position(|t| t.0 == l.track).and_then(|i| folder.tapes.get(i)),
            false => folder.audio.get(l.track),
        };
        let beside = beside.context("Missing audio")?;
        if Sum::of(find(beside)?)? == *sum {
            originals.push(file);
            listed.push(l);
        } else {
            report.rough(told!(
                "{beside} was edited, so its frames at {rate} were left out",
                beside,
                rate = l.rate.name()
            ));
        }
    }
    m.originals = listed;
    for (t, name) in m.tracks.iter_mut().zip(&folder.audio) {
        t.1 = find(name)?.bytes;
    }
    for (t, name) in m.tapes.iter_mut().zip(&folder.tapes) {
        t.1 = find(name)?.bytes;
    }
    let sizes = folder.samples.iter().map(|n| Ok(find(n)?.bytes));
    m.samples.resize(sizes.collect::<Result<_>>()?);
    // From here on it is a project file like any other, with all its checks.
    let temp = NamedTempFile::new()?;
    let head = serde_json::to_vec(&m)?;
    let mut out = temp.reopen()?;
    let phrased = m.tracks.iter().any(|t| t.0.phrased());
    out.write_all(if phrased { PHRASED } else { MAGIC })?;
    out.write_all(&(head.len() as u64).to_le_bytes())?;
    out.write_all(&head)?;
    for name in folder.audio.iter().chain(&folder.tapes).chain(&folder.samples) {
        find(name)?.store(&mut out)?;
        progress.step(0)?;
    }
    for file in states.into_iter().chain(originals) {
        std::io::copy(&mut File::open(file)?, &mut out)?;
        progress.step(0)?;
    }
    drop(out);
    Ok((Session::open(temp.path())?, folder.title))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_becomes_a_folder_and_returns() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("Song folder");
        let s = super::super::dawproject::rich()?;
        let quiet = Progress::default();
        write(&s, "My song", &path, &quiet)?;
        assert!(write(&s, "My song", &path, &quiet).is_err());
        let about = fs::read_to_string(path.join("About this project.txt"))?;
        assert!(about.contains("My song") && about.contains("97 BPM, 3/4"));
        assert!(path.join("audio/01 Kick _ _Snare_ _1_.wav").is_file());
        for from in [path.clone(), path.join(PROJECT)] {
            let got = super::super::open(&from, &quiet)?;
            assert_eq!(got.title, "My song");
            assert_eq!(got.session.tracks.len(), s.tracks.len());
            for (a, b) in s.tracks.iter().zip(&got.session.tracks) {
                assert_eq!(a.lane, b.lane);
                assert_eq!(a.media.frames, b.media.frames);
            }
            assert_eq!(got.session.routing, s.routing);
        }
        // Audio that was changed elsewhere is heard, if its length is the same.
        let file = path.join("audio/01 Kick _ _Snare_ _1_.wav");
        let frames = s.tracks[0].media.frames;
        let spec = |bits| WavSpec {
            channels: 1,
            sample_rate: RATE,
            bits_per_sample: bits,
            sample_format: SampleFormat::Int,
        };
        let mut wav = WavWriter::create(&file, spec(16))?;
        (0..frames).try_for_each(|_| wav.write_sample(8_192i16))?;
        wav.finalize()?;
        let got = super::super::open(&path, &quiet)?;
        assert_eq!(got.session.tracks[0].media.samples(77, 1)?, [0.25, 0.25]);
        assert!(got.report.to_string().contains("converted"));
        let mut wav = WavWriter::create(&file, spec(16))?;
        (0..frames - 1).try_for_each(|_| wav.write_sample(0i16))?;
        wav.finalize()?;
        assert!(super::super::open(&path, &quiet).is_err());
        Ok(())
    }
    /// A project at another rate takes the frames along that its audio was made
    /// of, and says at which rate it works.
    #[test]
    fn a_folder_keeps_the_rate_and_the_frames_behind_it() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let wav = dir.path().join("Tone.wav");
        let own = Rate::ALL[3];
        let spec = WavSpec {
            channels: 1,
            sample_rate: own.hz(),
            bits_per_sample: 32,
            sample_format: SampleFormat::Float,
        };
        let mut file = WavWriter::create(&wav, spec)?;
        let tone = |i: u32| (i * i % 1_009) as f32 / 2_018.;
        (0..30_000).try_for_each(|i| file.write_sample(tone(i)))?;
        file.finalize()?;
        let (tracks, _) = decode::tracks(&wav, Default::default(), own, &Default::default())?;
        let mut s = Session {
            tracks,
            ..Session::default()
        };
        s.run_at(own);
        let quiet = Progress::default();
        let path = dir.path().join("folder");
        write(&s, "Song", &path, &quiet)?;
        let back = super::super::open(&path, &quiet)?.session;
        assert_eq!(back.chosen, own);
        let mut got = vec![0.; 60_000];
        back.tracks[0].media.reader_at(own)?.read(0, &mut got)?;
        for (i, x) in got.iter().enumerate() {
            assert_eq!(*x, tone(i as u32 / 2), "{i}");
        }
        // One of which something is missing is found out.
        let originals = path.join("originals");
        let one = fs::read_dir(&originals)?.next().context("nothing there")??.path();
        let bytes = fs::read(&one)?;
        fs::write(&one, &bytes[8..])?;
        assert!(super::super::open(&path, &quiet).is_err());
        fs::write(&one, bytes)?;
        assert!(super::super::open(&path, &quiet).is_ok());
        Ok(())
    }
    #[test]
    fn folders_cannot_reach_outside() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("p");
        let quiet = Progress::default();
        let mut s = Session::demo()?;
        s.tracks.truncate(1);
        write(&s, "x", &path, &quiet)?;
        let secret = dir.path().join("secret.wav");
        fs::rename(path.join("audio/01 Kick.wav"), &secret)?;
        let text = fs::read_to_string(path.join(PROJECT))?;
        for bad in [
            "../secret.wav",
            secret.to_str().unwrap(),
            "audio/../../secret.wav",
        ] {
            fs::write(path.join(PROJECT), text.replace("audio/01 Kick.wav", bad))?;
            let e = super::super::open(&path, &quiet).err().context("opened")?;
            assert!(format!("{e:#}").contains("Unsafe"), "{e:#}");
        }
        // Not through a link either.
        std::os::unix::fs::symlink(&secret, path.join("audio/01 Kick.wav"))?;
        fs::write(path.join(PROJECT), &text)?;
        let e = super::super::open(&path, &quiet).err().context("opened")?;
        assert!(format!("{e:#}").contains("leads out"), "{e:#}");
        for cut in (0..text.len()).step_by(211) {
            fs::write(path.join(PROJECT), &text[..cut])?;
            assert!(super::super::open(&path, &quiet).is_err());
        }
        Ok(())
    }
}

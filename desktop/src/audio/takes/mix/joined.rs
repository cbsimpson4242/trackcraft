// SPDX-License-Identifier: GPL-3.0-or-later
//! One file from several runs of the transport.
//!
//! Each run is recorded by itself, so that a crash costs none of those before
//! it. In the end they are put behind each other, with as much silence between
//! two of them as there was, or with none. What was before the first run and
//! after the last one is nobody's recording and never in the file.
use super::*;
use crate::audio::mastering::names::{plan, Clash, Facts, Scheme};
use std::io::{Read, Seek, SeekFrom};

/// What the file is called.
#[derive(Clone, Debug)]
pub enum Name {
    /// This and the first number that is free.
    Title(String),
    /// By the names that were chosen for exports. Where they do not tell one
    /// take from the next, a number does.
    Export(Scheme, Box<Facts>),
}
impl Name {
    /// The same for a track.
    pub fn of(&self, track: &str) -> Self {
        match self {
            Self::Title(title) => Self::Title(format!("{} {track}", title.trim_end())),
            Self::Export(scheme, facts) => {
                let mut facts = facts.clone();
                facts.track = track.into();
                Self::Export(scheme.clone(), facts)
            }
        }
    }
    /// The file of this name that is free in a folder.
    pub fn path(&self, dir: &Path, spec: &Spec) -> Result<PathBuf> {
        let ending = spec.format.extension();
        let (scheme, facts) = match self {
            Self::Title(title) => return unused(dir, title, ending),
            Self::Export(scheme, facts) => (scheme, facts),
        };
        let facts = std::slice::from_ref(&**facts);
        let all = plan(scheme, facts, spec, ending, dir);
        let first = all.first().context("Type a name, or some of the fields")?;
        let path = dir.join(&first.file);
        if first.clash != Some(Clash::There) {
            return Ok(path);
        }
        let stem = first.file.strip_suffix(ending).unwrap_or(&first.file);
        let stem = stem.trim_end_matches('.');
        for n in 2..10_000 {
            let path = dir.join(format!("{stem} {n}.{ending}"));
            if path.symlink_metadata().is_err() {
                return Ok(path);
            }
        }
        bail!("Choose another folder for recordings")
    }
}

/// A run of the transport that was recorded.
pub struct Run {
    pub mix: Mix,
    /// The performance frame where the transport stopped: what was rendered
    /// ahead of that was never heard.
    pub end: u64,
    /// Frames of silence between the run before and this one.
    pub wait: u64,
}
/// The part of a run that was heard.
struct Heard {
    mix: Mix,
    #[cfg(test)]
    start: u64,
    frames: u64,
    wait: u64,
    /// The rate of its file. All else counts as the project does.
    own: Rate,
}
impl Heard {
    fn new(mut run: Run) -> Result<Self> {
        let kept = run.mix.path().to_owned();
        let stopped = run.mix.reel.stop();
        stopped.with_context(|| format!("Check {}", kept.display()))?;
        let reel = &run.mix.reel;
        let start = reel.began().unwrap_or(run.end);
        Ok(Self {
            #[cfg(test)]
            start,
            frames: run.end.saturating_sub(start).min(reel.received()),
            wait: run.wait,
            own: run.mix.own(),
            mix: run.mix,
        })
    }
    /// Its frames at a rate, which is its own or that of the project's places,
    /// in pieces and to the end.
    fn pieces(&self, rate: Rate, mut out: impl FnMut(&[f32]) -> Result<bool>) -> Result<()> {
        let mut left = rate.long(self.frames) as usize * 2;
        let (mut pcm, mut bytes) = (vec![], vec![0; 32_768]);
        let mut wav = None;
        let mut tape = None;
        match rate == self.own {
            true => wav = session::decode::open(self.mix.path())?,
            false => tape = Some(self.mix.reel.files[0].tape.file()?),
        }
        if let Some(file) = &mut tape {
            file.seek(SeekFrom::Start(0))?;
        }
        while left > 0 {
            pcm.clear();
            match (&mut wav, &mut tape) {
                (Some(file), _) => {
                    ensure!(file.read(&mut pcm)? > 0, "The recording ends too early");
                }
                (_, Some(file)) => {
                    let n = bytes.len().min(left * 4);
                    let read = file.read_exact(&mut bytes[..n]);
                    read.context("The recording ends too early")?;
                    let all = bytes[..n].chunks_exact(4);
                    pcm.extend(all.map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])));
                }
                _ => bail!("The recording is unreadable"),
            }
            let n = pcm.len().min(left);
            if !out(&pcm[..n])? {
                break;
            }
            left -= n;
        }
        Ok(())
    }
}
/// The rate of the file that these make: their own, or that of the project's
/// places if the project went on at another one between two of them.
fn common(all: &[Heard]) -> Rate {
    let first = all[0].own;
    match all.iter().all(|x| x.own == first) {
        true => first,
        false => Rate::FILE,
    }
}

/// Frames of the files ahead of the first sound, or all of them.
fn silence(all: &[Heard], rate: Rate) -> Result<u64> {
    let mut ahead = 0;
    for x in all {
        ahead += rate.long(x.wait);
        let (mut at, mut found) = (0, false);
        x.pieces(rate, |pcm| {
            let loud = |f: &[f32]| f.iter().any(|x| x.abs() > FAINT);
            let first = pcm.chunks(2).position(loud);
            found = first.is_some();
            at += first.unwrap_or(pcm.len() / 2) as u64;
            Ok(!found)
        })?;
        ahead += at;
        if found {
            return Ok(ahead);
        }
    }
    Ok(ahead)
}
/// Everything behind each other, a piece at a time.
fn play(all: &[Heard], rate: Rate, mut out: impl FnMut(&[f32]) -> Result<()>) -> Result<()> {
    let quiet = [0.; 4096];
    for x in all {
        let mut left = rate.long(x.wait) as usize * 2;
        while left > 0 {
            let n = left.min(quiet.len());
            out(&quiet[..n])?;
            left -= n;
        }
        x.pieces(rate, |pcm| out(pcm).map(|_| true))?;
    }
    Ok(())
}
/// The same for the project: the scratch space of the one run that there is, or
/// a new one with all of them.
fn tape(all: &[Heard], rate: Rate) -> Result<session::takes::Tape> {
    let own = |x: &Heard| x.mix.reel.files[0].tape.clone();
    if let [one] = all {
        return Ok(own(one));
    }
    let whole = session::takes::Tape::at_rate(&all[0].mix.scratch, rate)?;
    let write = |mut to: File, rate: Rate, from: &dyn Fn(&Heard) -> Result<Option<File>>| {
        let mut at = 0;
        for x in all {
            // A hole in the file reads as silence.
            at += rate.long(x.wait) * 8;
            to.seek(SeekFrom::Start(at))?;
            let mut from = from(x)?.context("The recording ends too early")?;
            from.seek(SeekFrom::Start(0))?;
            let bytes = rate.long(x.frames) * 8;
            let n = std::io::copy(&mut from.take(bytes), &mut to)?;
            ensure!(n == bytes, "The recording ends too early");
            at += n;
        }
        Ok(())
    };
    write(whole.file()?, Rate::FILE, &|x| own(x).file().map(Some))?;
    if let Some(to) = whole.original()? {
        write(to, whole.rate(), &|x| own(x).original())?;
    }
    Ok(whole)
}

/// Make one file of these runs, in the folder of the first. None if nothing was
/// heard, or only silence where the file is to begin with a sound. The files as
/// they were recorded stay there if this fails or is cancelled.
pub fn join(
    runs: Vec<Run>,
    name: &Name,
    from_sound: bool,
    spec: Spec,
    progress: &Progress,
) -> Result<Option<Done>> {
    let (mut all, mut idle, mut wait) = (vec![], vec![], 0);
    for run in runs {
        let mut x = Heard::new(run)?;
        // One in which nothing was heard is a part of the silence around it.
        x.wait += std::mem::take(&mut wait);
        if x.frames == 0 {
            wait = x.wait;
            idle.push(x);
            continue;
        }
        if all.is_empty() {
            x.wait = 0;
        }
        all.push(x);
    }
    let forget = |all: &[Heard]| -> Result<()> {
        let mut paths = all.iter().map(|x| x.mix.path());
        Ok(paths.try_for_each(fs::remove_file)?)
    };
    forget(&idle)?;
    let frames: u64 = all.iter().map(|x| x.wait + x.frames).sum();
    if all.is_empty() {
        return Ok(None);
    }
    // The same in the file.
    let own = common(&all);
    let long = |x: &Heard| own.long(x.wait) + own.long(x.frames);
    let length: u64 = all.iter().map(long).sum();
    let skipped = match from_sound {
        true => silence(&all, own)?,
        false => 0,
    };
    if length == skipped {
        forget(&all)?;
        return Ok(None);
    }
    let kept = all[0].mix.path().to_owned();
    let path = name.path(kept.parent().unwrap_or(Path::new(".")), &spec)?;
    mastering::write(&path, spec, (length - skipped, own), progress, |out| {
        let mut skip = skipped as usize * 2;
        play(&all, own, |pcm| {
            let from = skip.min(pcm.len());
            skip -= from;
            match from < pcm.len() {
                true => out(&pcm[from..]),
                false => Ok(()),
            }
        })
    })
    .with_context(|| format!("The recording is in {}", kept.display()))?;
    let tape = tape(&all, own)?;
    let (mut at, mut holes) = (0, vec![]);
    for x in &all {
        at += x.wait;
        let own = x.mix.reel.holes().into_iter();
        let own = own.map(|(a, n)| (x.own.back(a), x.own.back(n)));
        let own = own.filter(|h| h.0 < x.frames);
        holes.extend(own.map(|(a, n)| (at + a, n.min(x.frames - a))));
        at += x.frames;
    }
    forget(&all)?;
    Ok(Some(Done {
        path,
        #[cfg(test)]
        start: all[0].start,
        frames,
        skipped: own.back(skipped),
        runs: all.len(),
        tape,
        holes,
    }))
}

#[cfg(test)]
#[path = "joined_tests.rs"]
mod tests;

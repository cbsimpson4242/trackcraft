// SPDX-License-Identifier: GPL-3.0-or-later
//! One file from several runs of the transport.
//!
//! Each run is recorded by itself, so that a crash costs none of those before
//! it. In the end they are put behind each other, with as much silence between
//! two of them as there was, or with none. What was before the first run and
//! after the last one is nobody's recording and never in the file.
use super::*;
use crate::audio::mastering::names::{plan, Clash, Facts, Scheme};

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
    fn path(&self, dir: &Path, spec: &Spec) -> Result<PathBuf> {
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
}
impl Heard {
    fn new(mut run: Run) -> Result<Self> {
        let kept = run.mix.path().to_owned();
        let stopped = run.mix.reel.stop();
        stopped.with_context(|| told!("Check {kept}", kept = kept.display()))?;
        let reel = &run.mix.reel;
        let start = reel.began().unwrap_or(run.end);
        Ok(Self {
            #[cfg(test)]
            start,
            frames: run.end.saturating_sub(start).min(reel.received()),
            wait: run.wait,
            mix: run.mix,
        })
    }
    fn wav(&self) -> Result<Box<dyn session::decode::Source>> {
        session::decode::open(self.mix.path())?.context("The recording is unreadable")
    }
}

/// Frames ahead of the first sound, or all of them.
fn silence(all: &[Heard]) -> Result<u64> {
    let mut ahead = 0;
    for x in all {
        ahead += x.wait;
        let (mut file, mut at, mut pcm) = (x.wav()?, 0, vec![]);
        while at < x.frames {
            pcm.clear();
            ensure!(file.read(&mut pcm)? > 0, "The recording ends too early");
            let loud = |f: &[f32]| f.iter().any(|x| x.abs() > FAINT);
            if let Some(n) = pcm.chunks(2).position(loud) {
                return Ok(ahead + x.frames.min(at + n as u64));
            }
            at += pcm.len() as u64 / 2;
        }
        ahead += x.frames;
    }
    Ok(ahead)
}
/// Everything behind each other, a piece at a time.
fn play(all: &[Heard], mut out: impl FnMut(&[f32]) -> Result<()>) -> Result<()> {
    let quiet = [0.; 4096];
    for x in all {
        let mut left = x.wait as usize * 2;
        while left > 0 {
            let n = left.min(quiet.len());
            out(&quiet[..n])?;
            left -= n;
        }
        let (mut file, mut left, mut pcm) = (x.wav()?, x.frames as usize * 2, vec![]);
        while left > 0 {
            pcm.clear();
            ensure!(file.read(&mut pcm)? > 0, "The recording ends too early");
            let n = pcm.len().min(left);
            out(&pcm[..n])?;
            left -= n;
        }
    }
    Ok(())
}
/// The same for the project: the scratch space of the one run that there is, or
/// a new one with all of them.
fn tape(all: &[Heard]) -> Result<session::takes::Tape> {
    use std::io::{Read, Seek, SeekFrom};
    let own = |x: &Heard| x.mix.reel.files[0].tape.clone();
    if let [one] = all {
        return Ok(own(one));
    }
    let whole = session::takes::Tape::new(&all[0].mix.scratch)?;
    let mut to = whole.file()?;
    let mut at = 0;
    for x in all {
        // A hole in the file reads as silence.
        at += x.wait * 8;
        to.seek(SeekFrom::Start(at))?;
        let mut from = own(x).file()?;
        from.seek(SeekFrom::Start(0))?;
        let n = std::io::copy(&mut from.take(x.frames * 8), &mut to)?;
        ensure!(n == x.frames * 8, "The recording ends too early");
        at += n;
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
    let skipped = match from_sound {
        true => silence(&all)?,
        false => 0,
    };
    if frames == skipped {
        forget(&all)?;
        return Ok(None);
    }
    let kept = all[0].mix.path().to_owned();
    let path = name.path(kept.parent().unwrap_or(Path::new(".")), &spec)?;
    let own = all[0].mix.reel.own;
    mastering::write(&path, spec, (frames - skipped, own), progress, |out| {
        let mut skip = skipped as usize * 2;
        play(&all, |pcm| {
            let from = skip.min(pcm.len());
            skip -= from;
            match from < pcm.len() {
                true => out(&pcm[from..]),
                false => Ok(()),
            }
        })
    })
    .with_context(|| told!("The recording is in {kept}", kept = kept.display()))?;
    let tape = tape(&all)?;
    let (mut at, mut holes) = (0, vec![]);
    for x in &all {
        at += x.wait;
        let own = x.mix.reel.holes().into_iter().filter(|h| h.0 < x.frames);
        holes.extend(own.map(|(a, n)| (at + a, n.min(x.frames - a))));
        at += x.frames;
    }
    forget(&all)?;
    Ok(Some(Done {
        path,
        #[cfg(test)]
        start: all[0].start,
        frames,
        skipped,
        runs: all.len(),
        tape,
        holes,
    }))
}

#[cfg(test)]
#[path = "joined_tests.rs"]
mod tests;

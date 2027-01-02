// SPDX-License-Identifier: GPL-3.0-or-later
//! Several stretches of a song as files of their own, from one run of the
//! engine. What lies next to each other in the song does so in the files, down
//! to the frame, and random sources are the same on both sides of a cut. Every
//! file is what an export of its stretch alone gives.
use super::{
    names::{Facts, Scheme},
    tags::Tags,
    *,
};
use std::collections::HashSet;

/// One file: where it goes and which frames of the song are in it.
#[derive(Clone, Debug)]
pub struct Part {
    pub path: PathBuf,
    pub from: u64,
    pub to: u64,
    /// Seconds behind the end of the song.
    pub tail: u32,
    pub tags: Tags,
}
/// What stems are called and what they say about themselves. Without a scheme
/// they have their number and the name of the track.
#[derive(Clone, Debug, Default)]
pub struct Labels {
    pub scheme: Option<Scheme>,
    pub facts: Facts,
    pub tags: Tags,
}

enum State {
    Waits,
    Open(Box<Delivery>),
    Done(Report),
}
/// Write new files. They appear under their names once all of them are
/// complete, and never replace others.
pub fn render_parts(
    s: &Session,
    parts: &[Part],
    opts: Options,
    progress: &Progress,
) -> Result<Vec<Report>> {
    opts.check(&Codecs::needed(opts.spec.format))?;
    ensure!(!parts.is_empty(), "There is nothing to export");
    let mut once = HashSet::new();
    for p in parts {
        new_file(&p.path, opts.spec)?;
        let name = p.path.file_name().unwrap_or_default().to_string_lossy();
        ensure!(
            once.insert(&p.path),
            "Two files would be called {name}. Choose other names",
            name = crate::lang::own(&name));
    }
    let kernel = converter(s.chosen, opts.spec.rate)?;
    let plan = |p: &Part| {
        let opts = Options {
            range: Some((p.from, p.to)),
            tail: p.tail,
            ..opts
        };
        Plan::with(s, &opts, kernel.clone())
    };
    let plans = parts.iter().map(plan).collect::<Result<Vec<_>>>()?;
    let from = plans.iter().map(|p| p.from).min().unwrap_or(0);
    let to = plans.iter().map(|p| p.to).max().unwrap_or(0);
    let whole = Plan {
        own: s.chosen,
        from,
        to,
        kernel,
    };
    let dir = |p: &Part| parent(&p.path).to_owned();
    // Closed until they are written to, as there may be hundreds.
    let temps = parts
        .iter()
        .map(|p| Ok(NamedTempFile::new_in(dir(p))?.into_temp_path()))
        .collect::<Result<Vec<_>>>()?;
    let mut states: Vec<State> = parts.iter().map(|_| State::Waits).collect();
    let mut at = whole.first();
    whole.play(s, progress, |_, mix, block| {
        let end = at + block.len() as u64;
        for (k, plan) in plans.iter().enumerate() {
            let (from, to) = (plan.first().max(at), plan.last().min(end));
            if from >= to {
                continue;
            }
            if let State::Waits = states[k] {
                let (temp, dir) = (Some(&*temps[k]), dir(&parts[k]));
                let file = Delivery::new(plan, temp, &dir, &opts, &parts[k].tags)?;
                states[k] = State::Open(Box::new(file));
            }
            if let State::Open(file) = &mut states[k] {
                let (a, b) = ((from - at) as usize, (to - at) as usize);
                let pcm = &mix[block.start + a..block.start + b];
                file.push(pcm.as_flattened())?;
            }
            if to == plan.last() {
                // It is given its form at once, so that few are open together.
                if let State::Open(file) = std::mem::replace(&mut states[k], State::Waits) {
                    let done = file.finish(&opts, progress);
                    let name = parts[k].path.file_name().unwrap_or_default();
                    let done = done.with_context(|| name.to_string_lossy().into_owned())?;
                    states[k] = State::Done(done);
                }
            }
        }
        at = end;
        Ok(())
    })?;
    let done = states.into_iter().map(|s| match s {
        State::Done(r) => Ok(r),
        _ => bail!("The song ended before a file was complete"),
    });
    let done = done.collect::<Result<Vec<_>>>()?;
    progress.step(Stage::Check, 1, 1)?;
    let mut made: Vec<&Path> = vec![];
    for (p, temp) in parts.iter().zip(temps) {
        if let Err(e) = temp.persist_noclobber(&p.path) {
            // All of them or none. These were made just now.
            for path in made {
                let _ = std::fs::remove_file(path);
            }
            return Err(e.error).with_context(|| told!("Could not create {path}", path = p.path.display()));
        }
        made.push(&p.path);
    }
    let dirs: HashSet<PathBuf> = parts.iter().map(dir).collect();
    for d in dirs {
        File::open(d)?.sync_all()?;
    }
    Ok(done)
}

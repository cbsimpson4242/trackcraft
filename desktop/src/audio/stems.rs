// SPDX-License-Identifier: GPL-3.0-or-later
//! One shared pass so ducking and effect history match the master render.
//!
//! The files at the top of the folder always add up to the master. With
//! flexible routing those are the tracks and buses that feed the master
//! directly. Tracks and buses inside a group follow in `Grouped`, as they
//! reach their output, so nothing at the top is counted twice.
//!
//! Range, tail, rate and format are those of a master export, so every file
//! has the master's exact length. Normalization is left out: its gain is only
//! known once the whole mix is measured, and stems keep the mix balance.
use super::{
    mastering::{parts::Labels, Codecs, Options, Plan, Printer, Progress, Stage},
    *,
};
use std::fs;

#[path = "stems/called.rs"]
mod called;
pub use called::names;

/// What a folder of stems holds.
#[derive(Clone, Debug)]
pub struct Summary {
    pub files: usize,
    /// In every file, at the delivered rate.
    pub frames: u64,
    pub rate: u32,
    /// Highest true peak of any stem, and the name of that stem.
    pub peak: f64,
    pub loudest: String,
    pub clipped: u64,
}

/// The mix as the engine makes it: float at its rate up to the last clip.
#[allow(dead_code)] // Only Classic exports without a choice of format.
pub(super) fn write(session: &Session, path: &Path) -> Result<()> {
    let mut opts = Options::default();
    opts.spec.rate = session.chosen.hz();
    render(session, path, opts, &Progress::default()).map(drop)
}
#[allow(dead_code)] // Only Classic exports without a choice of format.
pub fn render(
    session: &Session,
    path: &Path,
    opts: Options,
    progress: &Progress,
) -> Result<Summary> {
    render_as(session, path, opts, &Labels::default(), progress)
}
/// The same with names and tags of the user's.
pub fn render_as(
    session: &Session,
    path: &Path,
    opts: Options,
    labels: &Labels,
    progress: &Progress,
) -> Result<Summary> {
    opts.check(&Codecs::needed(opts.spec.format))?;
    let parent = path
        .parent()
        .filter(|x| !x.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    ensure!(!path.try_exists()?, "Choose a new stems folder");
    let plan = Plan::new(session, &opts)?;
    let stems = called::all(session, &opts.spec, labels)?;
    // Every stem keeps its file open beside the source it plays from.
    allow_open_files();
    let stage = tempfile::tempdir_in(parent)?;
    let mut files = Vec::with_capacity(stems.len());
    for stem in stems {
        let mut dir = stage.path().to_owned();
        if let Some(folder) = stem.folder {
            dir.push(folder);
            fs::create_dir_all(&dir)?;
        }
        let file = dir.join(&stem.file);
        let tags = labels.tags.titled(&stem.of);
        let printer = Printer::tagged(Some(&file), opts.spec, stem.channel as u64 + 1, &tags)?;
        files.push((stem.channel, stem.name, plan.feed(), printer));
    }
    let mut pcm = [0f32; BLOCK * 2];
    plan.play(session, progress, |graph, _, part| {
        for (i, _, feed, printer) in &mut files {
            let i = *i;
            let out = &mut pcm[..part.len() * 2];
            if let Some(router) = &graph.router {
                let stem = &router.stem(i)[part.start * 2..part.end * 2];
                for (x, v) in out.iter_mut().zip(stem) {
                    *x = v * graph.master;
                }
            } else {
                let source = &graph.sources[i];
                let stem = graph.mixer.stem(i).context("Missing channel output")?;
                let stem = &stem[part.start * 2..part.end * 2];
                for (n, x) in out.iter_mut().enumerate() {
                    *x = stem[n] * source.post[part.start + n / 2] * graph.master;
                }
            }
            printer.write(feed.push(out)?)?;
        }
        Ok(())
    })?;
    let mut all = Summary {
        files: files.len(),
        frames: 0,
        rate: opts.spec.rate,
        peak: f64::NEG_INFINITY,
        loudest: String::new(),
        clipped: 0,
    };
    let count = files.len();
    for (i, (_, name, mut feed, mut printer)) in files.into_iter().enumerate() {
        progress.step(Stage::Write, i as u64, count as u64)?;
        printer.write(feed.finish())?;
        let level = printer.finish(progress)?;
        ensure!(
            i == 0 || level.frames == all.frames,
            "Stems differ in length"
        );
        all.frames = level.frames;
        all.clipped += level.clipped;
        if level.peak > all.peak {
            all.peak = level.peak;
            all.loudest = name;
        }
    }
    // Reserve a fresh name before publishing the complete directory on Linux.
    fs::create_dir(path)?;
    if let Err(e) = fs::rename(stage.path(), path) {
        let _ = fs::remove_dir(path);
        return Err(e.into());
    }
    let _ = stage.keep();
    File::open(parent)?.sync_all()?;
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::mastering::{self, Dither, Format, Spec};
    use std::collections::BTreeMap;

    /// A bus, a sidechain, ducking and effects that ring past the last clip.
    fn song() -> Result<Session> {
        let mut s = Session::demo()?;
        s.master = 0.7;
        for t in &mut s.tracks {
            for c in &mut t.lane.clips {
                c.len = 20_161;
            }
        }
        s.tracks[0].lane.name = "../Kick: loud".into();
        s.tracks[0].lane.bus = true;
        s.tracks[1].lane.duck = true;
        s.tracks[2].lane.chain.push(session::Device::new(Fx::Delay));
        Ok(s)
    }
    fn read(dir: &Path) -> Result<BTreeMap<String, Vec<f64>>> {
        let mut all = BTreeMap::new();
        for entry in fs::read_dir(dir)? {
            let path = entry?.path();
            if !path.is_file() {
                continue;
            }
            let mut wav = WavReader::open(&path)?;
            let pcm = if wav.spec().bits_per_sample == 32 {
                wav.samples::<f32>()
                    .map(|v| Ok(f64::from(v?)))
                    .collect::<Result<_>>()?
            } else {
                let scale = f64::from(1u32 << (wav.spec().bits_per_sample - 1));
                wav.samples::<i32>()
                    .map(|v| Ok(f64::from(v?) / scale))
                    .collect::<Result<_>>()?
            };
            all.insert(path.file_name().unwrap().to_string_lossy().into(), pcm);
        }
        Ok(all)
    }

    #[test]
    fn stems_sum_to_the_master_with_the_same_range_tail_and_rate() -> Result<()> {
        let plain = song()?;
        let mut routed = song()?;
        let bus = routed.routing.add("Drums")?;
        routed.tracks[0].lane.routing.output = routing::Output::Bus(bus);
        routed.tracks[3].lane.routing.output = routing::Output::Bus(bus);
        for (s, top) in [(plain, 4), (routed, 3)] {
            for (rate, bits, range, tail) in [
                (44_100, 32, None, 1),
                (96_000, 24, Some((6_007, 15_011)), 0),
                (88_200, 16, Some((9_000, s.end())), 1),
            ] {
                let dir = tempfile::tempdir()?;
                let opts = Options {
                    spec: Spec {
                        rate,
                        bits,
                        ..Spec::default()
                    },
                    range,
                    tail,
                    ..Options::default()
                };
                let progress = Progress::default();
                let mix = dir.path().join("mix.wav");
                let report = mastering::render(&s, &mix, opts, &progress)?;
                let folder = dir.path().join("mix.stems");
                let sum = render(&s, &folder, opts, &progress)?;
                assert_eq!((sum.frames, sum.rate), (report.frames, rate));
                assert!(render(&s, &folder, opts, &progress).is_err());
                fs::create_dir(dir.path().join("master"))?;
                fs::rename(&mix, dir.path().join("master/mix.wav"))?;
                let master = read(&dir.path().join("master"))?.remove("mix.wav").unwrap();
                assert!(master.iter().any(|v| v.abs() > 0.05));
                let stems = read(&folder)?;
                assert_eq!(stems.len(), top);
                assert!(stems.values().all(|v| v.len() == master.len()));
                assert_eq!(master.len() as u64, report.frames * 2);
                // Each file rounds by half a step. Conversion adds nothing.
                let step = if bits == 32 {
                    0.
                } else {
                    0.5f64.powi(i32::from(bits) - 1)
                };
                let limit = 2e-6 + step * 0.5 * (top + 1) as f64;
                for (i, v) in master.iter().enumerate() {
                    let sum: f64 = stems.values().map(|x| x[i]).sum();
                    assert!((v - sum).abs() < limit, "{rate} {i}: {v} {sum}");
                }
                if top == 3 {
                    let inside = read(&folder.join("Grouped"))?;
                    assert_eq!(inside.len(), 2);
                    assert!(inside.values().all(|v| v.len() == master.len()));
                }
            }
        }
        Ok(())
    }

    #[test]
    fn formats_dither_and_cancel_apply_to_every_stem() -> Result<()> {
        let s = song()?;
        let dir = tempfile::tempdir()?;
        let progress = Progress::default();
        for format in [Format::Flac, Format::Mp3, Format::Opus] {
            if format.lossy() && !mastering::tests::codecs(format) {
                continue;
            }
            let quality = format.qualities().first().copied();
            let spec = Spec {
                format,
                bits: 16,
                dither: Dither::Tpdf,
                quality: quality.unwrap_or(Spec::default().quality),
                ..Spec::default()
            };
            let opts = Options {
                spec,
                ..Options::default()
            };
            let folder = dir.path().join(format!("{}.stems", format.name()));
            let sum = render(&s, &folder, opts, &progress)?;
            assert_eq!((sum.files, sum.frames), (4, s.end()));
            assert!(sum.peak.is_finite() && !sum.loudest.is_empty());
            let end = format!(".{}", format.extension());
            let names: Vec<_> = fs::read_dir(&folder)?
                .map(|e| e.unwrap().file_name().into_string().unwrap())
                .collect();
            assert!(names.len() == 4 && names.iter().all(|n| n.ends_with(&end)));
            assert!(names.contains(&format!("01 ___Kick_ loud{end}")));
        }
        let before = fs::read_dir(dir.path())?.count();
        progress.cancel();
        let folder = dir.path().join("stopped.stems");
        assert!(render(&s, &folder, Options::default(), &progress).is_err());
        assert_eq!(fs::read_dir(dir.path())?.count(), before);
        Ok(())
    }
}

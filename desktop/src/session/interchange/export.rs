// SPDX-License-Identifier: GPL-3.0-or-later
//! Audio and MIDI files beyond the mixdown.
use super::{super::*, smf, song::clean, Fate, Report};
use crate::audio::{
    automation::Param,
    mastering::{self, parts::Labels, render_stems_as, Options, Progress, Spec},
    routing::Output,
};
use std::fs;

/// The number and name of a file, without anything a system could refuse.
fn file_name(i: usize, name: &str) -> String {
    let name: String = clean(name)
        .chars()
        .take(60)
        .map(|c| match c {
            c if c.is_alphanumeric() || " -_".contains(c) => c,
            _ => '_',
        })
        .collect();
    format!("{i:02} {}", name.trim())
}

/// A project that plays one clip as it sounds ahead of its track's effects:
/// with its own level, fades and curves, and its instrument.
fn alone(s: &Session, track: usize, clip: usize) -> Result<Session> {
    let t = s.tracks.get(track).context("Select a clip")?;
    let c = s.turned(&t.lane.clips).get(clip).context("Select a clip")?.clone();
    only(s, track, c)
}
/// The same with any clip of the track.
pub(super) fn only(s: &Session, track: usize, mut c: Clip) -> Result<Session> {
    let t = s.tracks.get(track).context("Select a clip")?;
    // Without the other kind of clips, and without whatever plays only those.
    let mut t = match t.keys(&c) {
        true => t.clone(),
        false => t.heard_alone(s.pace())?,
    };
    t.tape = None;
    (c.silent, c.audio) = (false, false);
    let mut one = Session {
        bpm: s.bpm,
        meter: s.meter,
        markers: s.markers.clone(),
        tempo: s.tempo.clone(),
        play: s.play,
        chosen: s.chosen,
        master: 1.,
        // A modulator of the instrument may follow how far the song is.
        counted: Some(s.course()),
        ..Session::default()
    };
    let l = &mut t.lane;
    l.clips = vec![c];
    l.slots = Some(vec![]);
    l.sweeps.clear();
    (l.volume, l.pan, l.mute, l.solo) = (1., 0., false, false);
    (l.send, l.depth, l.pan_depth) = (0., 0., 0.);
    (l.bus, l.duck, l.group) = (false, false, 0);
    l.routing = Default::default();
    l.feed = None;
    l.routing.output = Output::Master;
    l.sound = Default::default();
    (l.fx, l.chain) = (Fx::Dry, vec![]);
    l.automation.clear();
    l.pan_curve.clear();
    l.curves.retain(|c| c.param.played());
    let keep = |p: &Param| p.played() || matches!(p.base(), Param::Gain | Param::Pan);
    l.clips[0].curves.retain(|c| keep(&c.param));
    // What a sound strikes is an effect of the track.
    l.rig = l.rig.take().filter(|r| r.kind != rig::Kind::Replacer);
    if l.plugin.as_ref().is_some_and(|p| !p.instrument()) {
        l.plugin = None;
    }
    if l.sequence.is_none() && l.notes.is_empty() {
        l.modular = Default::default();
    }
    one.tracks.push(t);
    Ok(one)
}

/// Write clips, given as track and clip, as files in a new folder. `step`
/// hears of every finished file.
pub fn write_clips(
    s: &Session,
    picks: &[(usize, usize)],
    dir: &Path,
    spec: Spec,
    progress: &Progress,
    mut step: impl FnMut(usize),
) -> Result<Report> {
    ensure!(!picks.is_empty(), "Select a clip first");
    let parent = dir.parent().context("Missing folder")?;
    ensure!(!dir.try_exists()?, "Choose a new folder");
    let stage = tempfile::tempdir_in(parent)?;
    let mut report = Report::default();
    let mut made = 0;
    for (i, &(track, clip)) in picks.iter().enumerate() {
        step(i);
        let one = alone(s, track, clip)?;
        let l = &one.tracks[0].lane;
        let c = &l.clips[0];
        let name = match c.cue().name.as_str() {
            "" => l.name.clone(),
            n => format!("{} - {n}", l.name),
        };
        let file = format!("{}.{}", file_name(i + 1, &name), spec.format.extension());
        let options = Options {
            spec,
            // Held notes may go on for longer than the clip.
            range: Some((c.start, c.end() + one.tracks[0].overhang())),
            ..Options::default()
        };
        match mastering::render(&one, &stage.path().join(&file), options, progress) {
            Ok(_) => made += 1,
            Err(e) if progress.cancelled() => return Err(e),
            Err(e) => report.lost(format!("{file}: {e:#}")),
        }
    }
    let why = report.0.first().map(|l| l.1.clone()).unwrap_or_default();
    ensure!(made > 0, "No clip could be written. {why}", why);
    report.kept(told!("{made} clips as audio files", made));
    report.sort();
    place(stage, dir)?;
    Ok(report)
}
fn place(stage: tempfile::TempDir, dir: &Path) -> Result<()> {
    fs::create_dir(dir)?;
    if let Err(e) = fs::rename(stage.path(), dir) {
        let _ = fs::remove_dir(dir);
        return Err(e.into());
    }
    let _ = stage.keep();
    Ok(())
}

/// Write what one track plays in the arrangement as one MIDI file: every clip
/// with its repeats, where the song has it.
pub fn write_track_midi(
    s: &Session,
    track: usize,
    path: &Path,
    effects: bool,
    report: &mut Report,
) -> Result<()> {
    let t = s.tracks.get(track).context("Choose a track")?;
    let own = |c: &&Clip| t.keys(c);
    let first = t.lane.clips.iter().position(|c| t.keys(c));
    let first = first.context("There are no notes on this track")?;
    let mut one = alone(s, track, first)?;
    one.tracks[0].lane.clips = t.lane.clips.iter().filter(own).cloned().collect();
    smf::write(&one, &t.lane.name, path, effects, report)?;
    Ok(())
}
/// Write clips of notes as MIDI files in a new folder, each with its notes from
/// the start of the file on, at the tempo and in the meter that it has in the
/// song.
pub fn write_note_clips(
    s: &Session,
    picks: &[(usize, usize)],
    dir: &Path,
    effects: bool,
) -> Result<Report> {
    ensure!(!picks.is_empty(), "Select a clip first");
    let parent = dir.parent().context("Missing folder")?;
    ensure!(!dir.try_exists()?, "Choose a new folder");
    let stage = tempfile::tempdir_in(parent)?;
    let mut report = Report::default();
    let mut made = 0;
    for (i, &(track, clip)) in picks.iter().enumerate() {
        let mut one = alone(s, track, clip)?;
        let l = &one.tracks[0].lane;
        let name = match l.clips[0].name() {
            "" => l.name.clone(),
            n => format!("{} - {n}", l.name),
        };
        let file = format!("{}.mid", file_name(i + 1, &name));
        let start = l.clips[0].start;
        if one.tracks[0].sequence().is_err() {
            report.lost(told!("{name}, which is audio", name));
            continue;
        }
        if start > 0 {
            one.unruled();
            one.delete_range((0, start), None)?;
            one.conform()?;
        }
        let mut quiet = Report::default();
        match smf::write(&one, &name, &stage.path().join(&file), effects, &mut quiet) {
            Ok(_) => made += 1,
            Err(e) => report.lost(format!("{file}: {e:#}")),
        }
        quiet.0.into_iter().for_each(|(fate, what)| match fate {
            Fate::Dropped => report.lost(what),
            Fate::Approximated => report.rough(what),
            _ => {}
        });
    }
    let why = report.0.first().map(|l| l.1.clone()).unwrap_or_default();
    ensure!(made > 0, "No clip could be written. {why}", why);
    report.kept(told!("{made} clips as MIDI files", made));
    report.sort();
    place(stage, dir)?;
    Ok(report)
}

/// Every track as audio and every track of notes as MIDI, in one new folder.
pub fn write_parts(
    s: &Session,
    title: &str,
    dir: &Path,
    (options, labels): (Options, &Labels),
    effects: bool,
    progress: &Progress,
) -> Result<Report> {
    let mut report = Report::default();
    let stems = render_stems_as(s, dir, options, labels, progress)?;
    report.kept(told!("{files} stems as they sound in the mix", files = stems.files));
    let name = format!("{}.mid", file_name(0, title));
    if s.tracks.iter().any(|t| t.sequence().is_ok()) {
        smf::write(s, title, &dir.join(name), effects, &mut report)?;
    } else {
        report.rough("There are no notes in this project, so there is no MIDI file");
    }
    report.sort();
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::mastering::Format;

    fn read(path: &Path) -> Result<Vec<f32>> {
        let mut wav = WavReader::open(path)?;
        Ok(wav
            .samples::<f32>()
            .collect::<std::result::Result<_, _>>()?)
    }
    fn spec() -> Spec {
        Spec {
            format: Format::Wav,
            bits: 32,
            ..Options::default().spec
        }
    }

    #[test]
    fn clips_are_written_with_their_own_settings_only() -> Result<()> {
        let mut s = Session::demo()?;
        s.master = 0.3;
        let l = &mut s.tracks[1].lane;
        l.chain = vec![Device::new(Fx::Drive)];
        (l.volume, l.pan, l.mute) = (0.2, 0.9, true);
        let c = &mut l.clips[0];
        (c.start, c.offset, c.len) = (48_000, 24_000, 30_011);
        c.fade_in = Some((24_000, 26_000));
        c.level.gain = 0.5;
        c.set_cue(|c| c.name = "Riff/1".into());
        let dir = tempfile::tempdir()?;
        let out = dir.path().join("Clips");
        let quiet = Progress::default();
        let report = write_clips(&s, &[(1, 0), (2, 0)], &out, spec(), &quiet, |_| {})?;
        assert!(report.to_string().contains("2 clips"));
        let got = read(&out.join("01 Bass - Riff_1.wav"))?;
        let t = &s.tracks[1];
        let c = &t.lane.clips[0];
        let mut want = vec![0f32; c.len as usize * 2];
        let mut room = want.clone();
        c.mix(&mut t.media.reader()?, c.offset, &mut want, &mut room)?;
        assert_eq!(got.len(), want.len());
        let far = got
            .iter()
            .zip(&want)
            .map(|(a, b)| (a - b).abs())
            .fold(0., f32::max);
        assert!(far < 1e-6, "{far}");
        assert!(out.join("02 Chords.wav").is_file());
        // Nothing is replaced, and a stopped export leaves nothing.
        assert!(write_clips(&s, &[(1, 0)], &out, spec(), &quiet, |_| {}).is_err());
        let stop = Progress::default();
        stop.cancel();
        let new = dir.path().join("New");
        assert!(write_clips(&s, &[(1, 0)], &new, spec(), &stop, |_| {}).is_err());
        assert!(!new.exists());
        Ok(())
    }
    #[test]
    fn stems_and_midi_share_a_folder() -> Result<()> {
        let mut s = Session::demo()?;
        s.tracks.truncate(1);
        s.tracks[0].lane.clips[0].len = 48_000;
        s.tracks.push(synth(120, vec![(0, 60, 99)], Voice::Saw, 0)?);
        let dir = tempfile::tempdir()?;
        let out = dir.path().join("Parts");
        let options = Options {
            spec: spec(),
            ..Options::default()
        };
        let options = (options, &Labels::default());
        write_parts(&s, "Song", &out, options, true, &Progress::default())?;
        let mut names: Vec<_> = fs::read_dir(&out)?
            .map(|e| Ok(e?.file_name().to_string_lossy().into_owned()))
            .collect::<Result<_>>()?;
        names.sort();
        assert_eq!(names.len(), 3);
        assert_eq!(names[0], "00 Song.mid");
        assert!(names[1].ends_with(".wav"));
        Ok(())
    }
}

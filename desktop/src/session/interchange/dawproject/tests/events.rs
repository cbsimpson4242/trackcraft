// SPDX-License-Identifier: GPL-3.0-or-later
//! Clips with events, there and back.
use super::*;
use crate::session::{
    events::{sample::busy, Op},
    takes::Place,
};

fn power(x: &[f32]) -> f64 {
    x.iter().map(|x| f64::from(x * x)).sum::<f64>() / x.len().max(1) as f64
}
#[test]
fn events_return_exactly_and_the_format_alone_has_them() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let s = busy()?;
    let back = round(&s, dir.path(), |_| {})?;
    same(&s, &back.session);
    let mut report = Report::default();
    let path = dir.path().join("said.dawproject");
    write(&s, "A", &path, &Progress::default(), &mut report)?;
    let text = report.to_string();
    for word in ["lie on each other", "formants", "Linked clips", "takes"] {
        assert!(text.contains(word), "{word} in {text}");
    }
    let whole = heard(&s, dir.path(), "a.wav")?;
    assert!(heard(&back.session, dir.path(), "b.wav")? == whole);
    // As another program would write it.
    let back = round(&s, dir.path(), |files| files.retain(|f| f.0 != EXTRA))?;
    let b = &back.session;
    let (x, y) = (&s.tracks[0].lane, &b.tracks[0].lane);
    assert_eq!(x.clips.len(), y.clips.len());
    let near = |a: u64, b: u64| a.abs_diff(b) <= 2;
    let pairs = x.clips.iter().zip(&y.clips);
    let slots = |l: &Lane| l.slots.iter().flatten().flatten().cloned().collect::<Vec<_>>();
    let (sx, sy) = (slots(x), slots(y));
    assert_eq!(sx.len(), sy.len());
    for (c, d) in pairs.chain(sx.iter().zip(&sy)) {
        // Clips in slots start nowhere.
        assert!((d.start == 0 || near(c.start, d.start)) && near(c.len, d.len));
        let (e, f) = (c.events().context("none")?, d.events().context("none")?);
        assert_eq!(e.len(), f.len());
        for (e, f) in e.iter().zip(f) {
            assert!(near(e.len, f.len) && e.silent == f.silent);
            let at = |c: &Clip, e: &Clip| e.start as i64 - c.offset as i64;
            assert!((at(c, e) - at(d, f)).abs() <= 2);
            assert!((e.level.gain - f.level.gain).abs() < 1e-5 || !e.curves.is_empty());
        }
        let turn = |c: &Clip| c.reel.as_ref().unwrap().repeat.map(|t| t.frames());
        match (turn(c), turn(d)) {
            (Some(a), Some(b)) => assert!((a - b).abs() < 0.1),
            (a, b) => assert_eq!(a, b),
        }
    }
    // It sounds alike, but for the formants and the shapes of fades.
    let mut s = s;
    let op = Op::Warp(vec![Edit::Formant(0)]);
    s.edit_events(0, Place::Clip(0), &[6], &op, &Progress::default())?;
    for t in &mut s.tracks {
        t.lane.all_clips_mut().for_each(|c| c.level.shape = Default::default());
        t.lane.each_piece(|c| c.level.shape = Default::default());
    }
    let whole = heard(&s, dir.path(), "d.wav")?;
    let other = heard(b, dir.path(), "c.wav")?;
    for (i, (x, y)) in whole.chunks(48_000).zip(other.chunks(48_000)).enumerate() {
        let (x, y) = (power(x), power(y));
        assert!((x - y).abs() < 0.1 * x + 1e-5, "{i}: {x} {y}");
    }
    Ok(())
}

/// The format has no place for them, which its report says.
#[test]
fn curves_of_stretch_settings_return_and_are_reported() -> Result<()> {
    use crate::{
        audio::automation::{Point, Shape},
        session::stretch::Curved,
    };
    let dir = tempfile::tempdir()?;
    let mut s = busy()?;
    let said = |s: &Session, name: &str| -> Result<bool> {
        let mut report = Report::default();
        let path = dir.path().join(name);
        write(s, "A", &path, &Progress::default(), &mut report)?;
        Ok(report.to_string().contains("Settings of the stretching that move"))
    };
    assert!(!said(&s, "before.dawproject")?);
    let line = vec![
        Point::new(0, 0.2, Shape::Linear),
        Point::new(20_000, 0.9, Shape::Linear),
    ];
    let op = Op::Warp(vec![Edit::Curve(Curved::Sense, line)]);
    s.edit_events(0, Place::Clip(0), &[6], &op, &Progress::default())?;
    assert!(said(&s, "after.dawproject")?);
    same(&s, &round(&s, dir.path(), |_| {})?.session);
    Ok(())
}

#[test]
fn clips_inside_clips_that_others_wrote_are_events() -> Result<()> {
    let tone = Session::demo()?;
    let clip = |at: f64, len: f64, from: f64| {
        format!(
            r#"<Clip time="{at}" duration="{len}" contentTimeUnit="seconds" playStart="{from}" fadeTimeUnit="beats" fadeInTime="0.1" fadeOutTime="0.2"><Audio sampleRate="48000" channels="2" duration="4"><File path="audio/a.wav"/></Audio></Clip>"#
        )
    };
    let all = [clip(0., 1., 0.), clip(0.9, 1.1, 1.), clip(3., 1., 0.5)].concat();
    let xml = format!(
        r#"<Project version="1.0"><Application name="Other" version="1"/>
      <Transport><Tempo unit="bpm" value="120" id="t"/></Transport>
      <Structure><Track id="a" name="Bits" contentType="audio"><Channel id="c" role="regular"/></Track></Structure>
      <Arrangement><Lanes timeUnit="beats"><Lanes track="a"><Clips>
        <Clip time="4" duration="8" playStart="1" loopStart="0" loopEnd="4" fadeInTime="0.5"><Clips>{all}</Clips></Clip>
        <Clip time="16" duration="1" playStart="0"><Clips>{}</Clips></Clip>
      </Clips></Lanes></Lanes></Arrangement>
      <Scenes><Scene><ClipSlot track="a" hasStop="true"><Clip time="0" duration="4" playStart="0" playStop="4" loopStart="0" loopEnd="4"><Clips>{all}</Clips></Clip></ClipSlot></Scene></Scenes></Project>"#,
        clip(0., 1., 0.)
    );
    let (_dir, path) = file(&xml, &[("audio/a.wav", &tone)])?;
    let s = super::super::super::open(&path, &Progress::default())?.session;
    let t = &s.tracks[0];
    let c = &t.lane.clips;
    assert_eq!((c.len(), c[0].start, c[0].len), (2, 96_000, 192_000));
    let r = c[0].reel.as_ref().context("no events")?;
    let turn = r.repeat.context("no loop")?;
    assert_eq!((turn.len, c[0].offset - turn.from), (96_000, 24_000));
    let at: Vec<_> = r.list().iter().map(|e| e.start - turn.from).collect();
    assert_eq!(at, [0, 21_600, 72_000]);
    let from: Vec<_> = r.list().iter().map(|e| e.offset).collect();
    assert_eq!(from, [0, 48_000, 24_000]);
    assert_eq!(c[0].fade_in.map(|f| f.1 - f.0), Some(12_000));
    assert!(r.list().iter().all(|e| e.fade_in.is_some_and(|f| f.1 - f.0 == 2_400)));
    // A lone one that fills its clip is that clip.
    assert!(c[1].reel.is_none() && c[1].len == 24_000);
    let slot = t.lane.slot(0).context("no slot")?;
    assert_eq!((slot.len, slot.cue().looped), (96_000, true));
    assert_eq!(slot.events().map(<[Clip]>::len), Some(3));
    assert!(s.takes(0, Place::Clip(0)).is_err());
    Ok(())
}

/// The loop of a slot is another one than that of the clip in it, so a file has
/// each round of the inner one.
#[test]
fn a_clip_that_repeats_plays_every_round_in_a_slot_elsewhere() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let files = crate::audio::stage_tests::files()?;
    let (_, file) = files.into_iter().find(|f| f.0 == "events").context("none")?;
    let path = dir.path().join("a.tcs");
    std::fs::write(&path, file)?;
    let s = Session::open(&path)?;
    let back = round(&s, dir.path(), |files| files.retain(|f| f.0 != EXTRA))?;
    let slot = |s: &Session| -> Result<(usize, Vec<f32>)> {
        let t = s.tracks.iter().find(|t| t.lane.name == "Plain").context("none")?;
        let c = t.lane.slots.iter().flatten().flatten().next().context("no slot")?;
        let mut out = vec![0.; c.len as usize * 2];
        let mut scratch = out.clone();
        c.mix(&mut t.media.reader()?, c.offset, &mut out, &mut scratch)?;
        Ok((c.events().map_or(0, <[_]>::len), out))
    };
    let ((few, x), (all, y)) = (slot(&s)?, slot(&back.session)?);
    // Two of them in two rounds. A third is over before its first one.
    assert_eq!((few, all), (2, 4));
    assert!(power(&x[x.len() / 2..]) > 1e-6);
    assert_eq!(x.len(), y.len());
    assert!(x.iter().zip(&y).all(|(a, b)| (a - b).abs() < 1e-5));
    Ok(())
}

/// What notes and events carry for settings of their track is kept beside what
/// other programs read, and said.
#[test]
fn curves_of_notes_and_events_come_back() -> Result<()> {
    use crate::{
        audio::automation::{Param, Point, Shape},
        session::carried::{Carry, Change, Trace},
    };
    let dir = tempfile::tempdir()?;
    let mut s = busy()?;
    let up = Trace {
        points: vec![Point::new(0, 0.5, Shape::Linear), Point::new(400, 1., Shape::Hold)],
        ..Trace::new(Param::Volume, String::new())
    };
    let own = Carry::new(vec![up], true)?;
    let op = Op::Carry(Change::All(own));
    s.edit_events(0, Place::Clip(0), &[1], &op, &Progress::default())?;
    let mut q = crate::session::Sequence::new(120, 1);
    q.notes.clear();
    q.notes.push(crate::session::Note {
        tick: 240,
        key: 60,
        len: 480,
        velocity: 90,
        expression: crate::session::sequence::Expression { carry: own, ..Default::default() },
        ops: Default::default(),
    });
    let voice = crate::session::Voice::Saw;
    s.tracks.push(crate::session::sequence_track("Keys".into(), q, voice, 0, &[])?);
    let back = round(&s, dir.path(), |_| {})?;
    let events = back.session.tracks[0].lane.clips[0].events().context("none")?;
    assert_eq!(events[1].carry(), own);
    let notes = back.session.tracks.last().unwrap().sequence()?.notes;
    assert_eq!(notes[0].expression.carry, own);
    let mut report = Report::default();
    write(&s, "A", &dir.path().join("said.dawproject"), &Progress::default(), &mut report)?;
    assert!(report.to_string().contains("Event curves"));
    Ok(())
}

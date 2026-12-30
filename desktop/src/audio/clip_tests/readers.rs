// SPDX-License-Identifier: GPL-3.0-or-later
//! Everybody who reads notes, over a ramp, a jump and a change of meter. The
//! measure is the same music written out by hand into the one sequence of an
//! older track: whatever is made of the clips has to be what is made of that.
use super::*;
use crate::audio::bounce::{Point as Spot, Printed};
use session::{
    bounce::{Order, Tail, What},
    interchange::{self, Report, Split},
    join::Pieces,
};

/// A second line on top of the first one.
const TOP: [(u32, u8); 2] = [(0, 70), (480, 71)];
/// Bars that everything here takes.
const BARS: u64 = 7;

fn tune() -> Vec<Note> {
    (0..8).map(|k| note(k * PPQ, 48 + k as u8, 200)).collect()
}
fn line(live: bool, notes: Vec<Note>, bars: u32) -> Result<Track> {
    let mut seq = Sequence::new(BPM, bars);
    seq.notes = notes;
    if live {
        let kind = session::notefx::Kind::Echo;
        seq.fx = session::notefx::Chain(vec![session::notefx::Device::new(kind)]);
        seq.play_with(instruments::factory(instruments::Kind::ALL[0]).swap_remove(0));
        return session::sequence::instrument_track("Keys".into(), seq, 0, vec![]);
    }
    session::sequence_track("Keys".into(), seq, Voice::Saw, 0, &[])
}
pub(super) fn alone(t: Track) -> Session {
    Session {
        tracks: vec![t],
        bpm: BPM.into(),
        master: 1.,
        ..Session::default()
    }
}
/// The first bar over and over for three bars, with something on top from the
/// middle of the third on; and the same linked, a beat further on in its
/// content. A muted copy lies between them.
pub(in crate::audio) fn clips(live: bool) -> Result<Session> {
    let mut s = alone(line(live, tune(), 2)?);
    s.use_phrases(0)?;
    s.tracks[0].lane.clips[0].len = FULL;
    s.loop_out(&[(0, 0)], FULL as i64 * 2)?;
    let far = s.copy_clips(&[(0, 0)], FULL as i64 * 4, Some, true)?;
    s.slip_clips(&far, i64::from(PPQ))?;
    let quiet = s.copy_clips(&[(0, 0)], FULL as i64, Some, true)?;
    s.each_clip(&quiet, |c| c.silent = true)?;
    let top = TOP.map(|(tick, key)| note(tick, key, 200));
    s.lay_notes(0, BEAT * 10, BEAT * 12, top.to_vec())?;
    s.tidy_phrases()?;
    Ok(s)
}
/// The beats and keys of that.
fn beats() -> Vec<(u32, u8)> {
    let first = (0..10).map(|k| (k, 48 + k as u8 % 4));
    let top = TOP.map(|(tick, key)| (10 + tick / PPQ, key));
    let last = (0..12).map(|k| (16 + k, 48 + (k as u8 + 1) % 4));
    first.chain(top).chain(last).collect()
}
pub(in crate::audio) fn plain(live: bool) -> Result<Session> {
    let notes = beats().into_iter().map(|(b, key)| note(b * PPQ, key, 200));
    Ok(alone(line(live, notes.collect(), BARS as u32)?))
}
/// Both on the curve.
fn both(live: bool) -> Result<[Session; 2]> {
    let (mut a, mut b) = (clips(live)?, plain(live)?);
    let flat = |s: &Session| -> Vec<Heard> { told(&s.tracks[0]) };
    assert_eq!(flat(&a), flat(&b));
    winding(&mut a)?;
    winding(&mut b)?;
    Ok([a, b])
}
#[track_caller]
pub(super) fn near(a: &[f32], b: &[f32], most: f32, what: &str) {
    let len = a.len().min(b.len());
    let rest = a[len..].iter().chain(&b[len..]);
    let far = a.iter().zip(b).map(|(a, b)| (a - b).abs());
    let worst = far.chain(rest.map(|x| x.abs())).fold(0f32, f32::max);
    assert!(worst <= most, "{what}: {worst} apart");
    assert!(a.iter().any(|x| x.abs() > 1e-2), "{what} is silent");
}
fn same_notes(a: &Track, b: &Track, what: &str) {
    let (a, b) = (told(a), told(b));
    assert_eq!(a.len(), b.len(), "{what}");
    for (a, b) in a.iter().zip(&b) {
        let close = |a: u64, b: u64| a.abs_diff(b) <= 2;
        let near = close(a.0, b.0) && close(a.1, b.1) && a.2 == b.2;
        assert!(near, "{what}: {a:?} {b:?}");
    }
}

#[test]
fn clips_are_on_their_beats_along_a_curve() -> Result<()> {
    for live in [false, true] {
        let [a, b] = both(live)?;
        same_notes(&a.tracks[0], &b.tracks[0], "notes");
        let map = a.sections();
        let mut starts = told(&a.tracks[0]).into_iter();
        for (beat, key) in beats() {
            let x = starts.next().context("too few")?;
            assert_eq!(x.2, key);
            assert!(x.0.abs_diff(session::tempo::frame(&map, beat as f64)) <= 2);
        }
        near(&tests::render(&a)?, &tests::render(&b)?, 2e-2, "sound");
    }
    Ok(())
}
#[test]
fn bounces_and_joins_hear_clips_along_a_curve() -> Result<()> {
    let quiet = Progress::default();
    for live in [false, true] {
        let [a, _] = both(live)?;
        let was = tests::render(&a)?;
        assert!(was.iter().any(|x| x.abs() > 1e-2));
        for point in [Spot::Raw, Spot::Strip] {
            let dir = tempfile::tempdir()?;
            let order = Order {
                what: What::Spots(vec![crate::audio::bounce::Spot::Track(0)], None),
                point,
                tail: Tail::Silent,
                returns: false,
            };
            let mut new = a.clone();
            new.in_place(&a.print(&order, true, dir.path(), &mastering::Progress::default())?)?;
            new.tidy_phrases()?;
            new.check_whole()?;
            assert!(!new.tracks[0].takes_notes() && !new.tracks[0].lane.phrased());
            // Echoes go on behind the end of the song, where nobody listens.
            let mut is = tests::render(&new)?;
            assert!(is.len() >= was.len());
            is.truncate(was.len());
            near(
                &is,
                &was,
                1e-5,
                &format!("{point:?} in place, live: {live}"),
            );
            // What a sampler gets of it is that sound.
            let sound = new.tracks[0].sample(0)?;
            assert_eq!(sound.frames, new.tracks[0].lane.clips[0].len);
        }
        // Only the clip that is chosen becomes sound. The others stay as loud.
        let dir = tempfile::tempdir()?;
        let top = a.tracks[0]
            .lane
            .clips
            .iter()
            .position(|c| c.start < FULL * 3 && c.start > FULL * 2);
        let far = a.tracks[0].lane.clips.len() - 1;
        let top = top.unwrap_or(far);
        let order = Order {
            what: What::Clips(vec![(0, top)]),
            point: Spot::Raw,
            tail: Tail::None,
            returns: false,
        };
        let one: Vec<Printed> = a
            .print(&order, false, dir.path(), &mastering::Progress::default())?
            .into_iter()
            .map(|t| t.printed)
            .collect();
        let c = &a.tracks[0].lane.clips[top];
        assert_eq!(one.len(), 1);
        assert_eq!(
            (one[0].prints[0].from, one[0].prints[0].len()),
            (c.start, c.len)
        );

        let mut new = a.clone();
        new.place_joined(a.join(0, &Pieces::Range(0, a.end()), &quiet)?)?;
        new.tidy_phrases()?;
        new.check_whole()?;
        let heard = |s: &Session| s.tracks[0].lane.clips.iter().filter(|c| c.heard()).count();
        assert_eq!(heard(&new), 1);
        same_notes(&new.tracks[0], &a.tracks[0], "joined");
        near(&tests::render(&new)?, &was, 2e-2, "joined");
    }
    Ok(())
}
#[test]
fn files_have_the_notes_of_clips_along_a_curve() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let quiet = Progress::default();
    let [a, b] = both(false)?;
    let read = |path: &Path| -> Result<Vec<(u32, u8, u32)>> {
        let all = interchange::read_midi(path, &a, false, Split::Channels, &quiet)?;
        let q = all.tracks[0].sequence()?;
        Ok(q.notes.iter().map(|n| (n.tick, n.key, n.len)).collect())
    };
    let mut files = vec![];
    for (name, s) in [("a", &a), ("b", &b)] {
        let path = dir.path().join(format!("{name}.mid"));
        interchange::write_track_midi(s, 0, &path, false, &mut Report::default())?;
        files.push(read(&path)?);
    }
    let want: Vec<_> = beats().iter().map(|(b, key)| (b * PPQ, *key)).collect();
    for all in &files {
        let starts: Vec<_> = all.iter().map(|n| (n.0, n.1)).collect();
        assert_eq!(starts, want);
        assert!(all.iter().all(|n| n.2.abs_diff(200) <= 1));
    }
    // One file for each clip, from its own start on, as it plays alone.
    let clips = &a.tracks[0].lane.clips;
    let far = clips.iter().position(|c| c.start > FULL * 3 && c.heard());
    let picks = [(0, 0), (0, far.context("no copy")?)];
    let folder = dir.path().join("clips");
    interchange::write_note_clips(&a, &picks, &folder, false)?;
    let mut all: Vec<_> = std::fs::read_dir(&folder)?
        .map(|e| Ok(e?.path()))
        .collect::<Result<_>>()?;
    all.sort();
    assert_eq!(all.len(), 2);
    for (path, by) in all.iter().zip([0, 1]) {
        let starts: Vec<_> = read(path)?.iter().map(|n| (n.0, n.1)).collect();
        let want: Vec<_> = (0..12u32)
            .map(|k| (k * PPQ, 48 + ((k + by) % 4) as u8))
            .collect();
        assert_eq!(starts, want);
    }
    // The exchange format has the clips themselves.
    let path = dir.path().join("a.dawproject");
    interchange::write_dawproject(&a, "T", &path, &quiet, &mut Report::default())?;
    let back = interchange::open(&path, &quiet)?.session;
    same_notes(&back.tracks[0], &a.tracks[0], "exchanged");
    assert!(back.tracks[0]
        .lane
        .clips
        .iter()
        .any(|c| c.repeat().is_some()));
    assert_eq!(
        back.tracks[0]
            .lane
            .clips
            .iter()
            .filter(|c| c.linked())
            .count(),
        a.tracks[0].lane.clips.iter().filter(|c| c.linked()).count()
    );
    Ok(())
}
/// A slot loops its content and follows on after as many plays, whatever the
/// tempo does, and what is captured of it is clips again.
#[test]
fn slots_follow_and_are_captured_along_a_curve() -> Result<()> {
    let quiet = Progress::default();
    let mut s = clips(false)?;
    s.slot_clip((0, 0), 0, 0)?;
    s.slot_clip((0, s.tracks[0].lane.clips.len() - 1), 0, 1)?;
    let slots = s.tracks[0].lane.slots.as_mut().context("no slots")?;
    slots[0].as_mut().context("empty")?.set_cue(|q| {
        (q.next, q.plays) = (Some(After::Next), 2);
    });
    s.tidy_phrases()?;
    winding(&mut s)?;
    let was = s.clone();
    let slot = s.tracks[0].lane.slot(0).context("empty")?;
    // The loop of the clip is the loop of the slot.
    let (from, to) = slot.loop_range();
    assert_eq!((from, slot.repeat()), (0, None));
    assert!(to.abs_diff(FULL) < 3 || to < slot.len, "{to} {}", slot.len);
    assert!(assert_same(&s, 5, if SLOW { 9_000 } else { 90_000 }, 1)?);
    // Back in the arrangement it is as it was there.
    let end = s.arrange_scene(0, was.end())?;
    assert!(end > was.end());
    s.tidy_phrases()?;
    s.check_whole()?;
    let c = s.tracks[0].lane.clips.iter().max_by_key(|c| c.start);
    let c = c.context("no clip")?;
    assert_eq!((c.cue().next, c.cue().plays), (Some(After::Next), 2));
    assert!(c.repeat().is_some());
    let at = s.scene_from((c.start, c.end()), None, &quiet)?;
    let slot = s.tracks[0].lane.slot(at).context("empty")?;
    assert_eq!((slot.cue().next, slot.cue().plays), (Some(After::Next), 2));
    assert!(s.tracks[0].takes_notes() && slot.notes.is_some());
    assert!(s.content(0, Place::Slot(at))?.notes == s.content(0, Place::Slot(0))?.notes);
    Ok(())
}

// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::audio::{
    automation::{Curve, Param, Point, Shape},
    tests::render as sound,
};
use crate::session::launcher::Quantum;

fn render(s: &Session) -> Vec<f32> {
    sound(s).unwrap()
}
const BEAT: u64 = 24_000;
const FULL: u64 = BEAT * 4;

fn note(tick: u32, key: u8) -> Note {
    Note {
        tick,
        key,
        len: 200,
        velocity: 100,
        expression: Default::default(),
        ops: Default::default(),
    }
}
/// An empty track of notes at 120.
fn track(name: &str) -> Result<Track> {
    let mut t = sequence_track(name.into(), Sequence::new(120, 1), Voice::Saw, 0, &[])?;
    t.lane.clips = vec![Clip::blank()];
    Ok(t)
}
fn song(tracks: usize) -> Result<Session> {
    let names = ["Bass", "Keys", "Lead"];
    let tracks = names[..tracks].iter().map(|n| track(n));
    Ok(Session {
        tracks: tracks.collect::<Result<_>>()?,
        bpm: 120.into(),
        master: 1.,
        ..Session::default()
    })
}
/// Lay a clip whose notes are on the beats, with these keys.
fn lay(s: &mut Session, track: usize, bar: u64, bars: u64, keys: &[u8]) -> Result<Spot> {
    let notes = keys.iter().enumerate();
    let notes = notes.map(|(k, key)| note(k as u32 * PPQ, *key)).collect();
    let (from, to) = (bar * FULL, (bar + bars) * FULL);
    Ok((track, Place::Clip(s.lay_notes(track, from, to, notes)?)))
}
fn clip(s: &Session, x: Spot) -> &Clip {
    s.at_spot(x).unwrap()
}
fn heard(s: &Session, x: Spot) -> Vec<(f64, u8)> {
    let c = clip(s, x);
    let all = s.tracks[x.0].notes_of(c, c.end());
    all.iter().map(|n| (n.at / PPQ as f64, n.note.key)).collect()
}
fn reopened(s: &Session) -> Result<Session> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("x.tcs");
    s.save(&path, false)?;
    let back = Session::open(&path)?;
    let again = dir.path().join("y.tcs");
    back.save(&again, false)?;
    assert!(std::fs::read(&path)? == std::fs::read(&again)?);
    Ok(back)
}

#[test]
fn each_pattern_is_listed_once() -> Result<()> {
    let mut s = song(2)?;
    let a = lay(&mut s, 0, 0, 1, &[40, 41])?;
    let b = lay(&mut s, 0, 1, 1, &[50])?;
    lay(&mut s, 1, 0, 2, &[60, 61, 62])?;
    s.duplicate_clips(&[(0, 0)], true)?;
    let all = s.patterns()?;
    let told: Vec<_> = all.iter().map(|p| (p.at.0, p.clips, p.parts, p.len / FULL)).collect();
    // A copy that differs in nothing is the same pattern, linked or not.
    assert_eq!(told, [(0, 2, 2, 1), (0, 1, 1, 1), (1, 1, 3, 2)]);
    assert!(!s.same_pattern(a, b));
    // The two halves of a cut clip play two.
    let mut cut = song(1)?;
    lay(&mut cut, 0, 0, 2, &[40, 41, 42, 43, 44, 45, 46, 47])?;
    cut.split_clips(&[(0, 0)], FULL)?;
    assert_eq!(cut.patterns()?.len(), 2);
    // Looking changes nothing, and an older project is looked at as well.
    let mut old = song(1)?;
    let mut seq = Sequence::new(120, 1);
    seq.notes = vec![note(0, 40)];
    old.tracks[0] = sequence_track("Bass".into(), seq, Voice::Saw, 0, &[])?;
    let before = old.clone();
    assert_eq!(old.patterns()?.len(), 1);
    assert!(old.tracks[0].lane == before.tracks[0].lane);
    assert!(!old.tracks[0].lane.phrased());
    Ok(())
}

#[test]
fn another_pattern_goes_into_a_clip_and_the_rest_of_the_clip_stays() -> Result<()> {
    let mut s = song(1)?;
    let from = lay(&mut s, 0, 0, 1, &[40, 41])?;
    let to = lay(&mut s, 0, 2, 3, &[60, 61, 62, 63, 64])?;
    s.name_new(&[from]);
    let edit = |c: &mut Clip| {
        c.level.gain = 0.5;
        c.comment = "Mine".into();
        c.fade_in = Some((c.offset, c.offset + BEAT));
        c.set_cue(|x| x.quantum = Some(Quantum::Bar));
        c.curves = vec![Curve {
            param: Param::Volume,
            label: String::new(),
            points: vec![Point::new(c.offset + BEAT, 0.4, Shape::Linear)],
        }];
    };
    s.each_clip(&[(0, 1)], edit)?;
    let old = clip(&s, to).clone();
    assert!(s.put_pattern(from, to)?);
    let new = clip(&s, to).clone();
    // The shorter one goes round until the clip is over.
    let round = |k: u64| [((k * 4) as f64, 40), ((k * 4 + 1) as f64, 41)];
    assert_eq!(heard(&s, to), (0..3).flat_map(round).collect::<Vec<_>>());
    assert_eq!((new.start, new.len), (old.start, old.len));
    assert_eq!((new.level.gain, new.comment.as_str()), (0.5, "Mine"));
    assert_eq!(new.cue().quantum, Some(Quantum::Bar));
    assert_eq!(new.name(), "Bass notes 1");
    let off = |c: &Clip, x: u64| x - c.offset;
    assert_eq!(off(&new, new.fade_in.unwrap().1), BEAT);
    assert_eq!(off(&new, new.curves[0].points[0].at), BEAT);
    // It is linked: an edit in one is an edit in both.
    assert!(s.plays_pattern(from, to) && clip(&s, from).linked());
    assert_eq!(s.pattern_refusal(from, to), Some("This clip plays it already"));
    s.edit_notes_of(&[(0, 0)], |q, _| {
        q.notes.iter_mut().for_each(|n| n.key += 1);
        Ok(())
    })?;
    assert_eq!(heard(&s, to)[..2], [(0., 41), (1., 42)]);
    s.tidy_phrases()?;
    let all = s.patterns()?;
    assert_eq!((all.len(), all[0].clips, all[0].len), (1, 2, FULL), "once and in rounds");
    assert!(reopened(&s)?.tracks[0].lane == s.tracks[0].lane);
    assert_eq!(render(&reopened(&s)?), render(&s));
    Ok(())
}

#[test]
fn patterns_go_between_slots_and_the_arrangement() -> Result<()> {
    let mut s = song(1)?;
    let from = lay(&mut s, 0, 0, 1, &[40, 41])?;
    lay(&mut s, 0, 1, 2, &[50, 51, 52, 53, 54])?;
    s.slot_clip((0, 1), 0, 2)?;
    let slot = (0, Place::Slot(2));
    s.edit_slot(0, 2, |c| {
        c.set_cue(|x| {
            x.quantum = Some(Quantum::Half);
            x.plays = 3;
        })
    })?;
    // Into a slot it comes with its own length and loop.
    assert!(s.put_pattern(from, slot)?);
    let c = clip(&s, slot);
    assert_eq!((c.len, c.loop_range()), (FULL, (0, FULL)));
    assert_eq!((c.cue().quantum, c.cue().plays), (Some(Quantum::Half), 3));
    assert_eq!(heard(&s, slot), [(0., 40), (1., 41)]);
    assert!(clip(&s, from).linked_to(c));
    // An empty slot gets a clip that plays it, with settings of its own.
    let empty = (0, Place::Slot(5));
    assert_eq!(s.pattern_refusal(slot, empty), None);
    assert!(s.put_pattern(slot, empty)?);
    let c = clip(&s, empty);
    assert_eq!((c.cue().quantum, c.cue().plays), (None, 1));
    assert_eq!(heard(&s, empty), [(0., 40), (1., 41)]);
    // Back in the arrangement it fills the clip.
    let to = lay(&mut s, 0, 4, 2, &[70])?;
    assert!(s.put_pattern(empty, to)?);
    assert_eq!(heard(&s, to), [(0., 40), (1., 41), (4., 40), (5., 41)]);
    assert_eq!(clip(&s, from).link(), clip(&s, to).link());
    s.tidy_phrases()?;
    let again = reopened(&s)?;
    assert!(again.tracks[0].lane == s.tracks[0].lane);
    // The slots of a track that has none of its own yet are its clips.
    let mut s = song(1)?;
    let from = lay(&mut s, 0, 0, 1, &[40])?;
    lay(&mut s, 0, 1, 1, &[50])?;
    assert!(s.put_pattern(from, (0, Place::Slot(1)))?);
    assert_eq!(heard(&s, (0, Place::Slot(1))), [(0., 40)]);
    assert_eq!(heard(&s, (0, Place::Clip(1))), [(0., 50)]);
    Ok(())
}

#[test]
fn another_track_gets_a_copy_once() -> Result<()> {
    let mut s = song(2)?;
    let from = lay(&mut s, 0, 0, 1, &[40, 41])?;
    let a = lay(&mut s, 1, 0, 1, &[60])?;
    let b = lay(&mut s, 1, 1, 1, &[61])?;
    // Links do not reach across tracks.
    assert!(!s.put_pattern(from, a)?);
    assert!(!clip(&s, a).linked());
    // What the track has already is not brought again.
    assert!(s.put_pattern(from, b)?);
    assert!(clip(&s, a).linked_to(clip(&s, b)));
    s.tidy_phrases()?;
    assert_eq!(s.tracks[1].lane.sequence.as_ref().unwrap().phrases.len(), 1);
    assert_eq!(heard(&s, a), heard(&s, from));
    assert!(!clip(&s, from).linked());
    // Swing and tempo of the other track are its own.
    s.tracks[1].lane.swing = 30;
    let c = lay(&mut s, 1, 3, 1, &[62])?;
    s.put_pattern(from, c)?;
    assert_eq!(heard(&s, c), heard(&s, from));
    Ok(())
}

#[test]
fn clips_that_are_equal_become_one_linked_clip() -> Result<()> {
    let mut s = song(1)?;
    let keys: [&[u8]; 6] = [&[40, 41], &[40, 42], &[40, 41], &[40, 41], &[], &[]];
    for (k, keys) in keys.iter().enumerate() {
        lay(&mut s, 0, k as u64, 1, keys)?;
    }
    let before = render(&s);
    let at = |k| (0, Place::Clip(k));
    // One clip finds its equals, and clips without notes are nobody's.
    assert_eq!(s.clone().link_equal(&[at(1)])?, 0);
    assert_eq!(s.clone().link_equal(&[at(4)])?, 0);
    let mut one = s.clone();
    assert_eq!(one.link_equal(&[at(2)])?, 3);
    // Of several, only those are compared.
    let mut some = s.clone();
    assert_eq!(some.link_equal(&[at(0), at(1), at(3)])?, 2);
    assert!(!clip(&some, at(2)).linked());
    s.link_equal(&[at(0), at(1), at(2), at(3), at(4), at(5)])?;
    for k in [2, 3] {
        assert!(clip(&s, at(0)).linked_to(clip(&s, at(k))));
    }
    assert!([1, 4, 5].iter().all(|k| !clip(&s, at(*k)).linked()));
    assert_eq!(render(&s), before);
    assert_eq!(s.link_equal(&[at(0), at(2), at(3)])?, 0);
    s.tidy_phrases()?;
    assert_eq!(s.tracks[0].lane.sequence.as_ref().unwrap().phrases.len(), 4);
    Ok(())
}

#[test]
fn a_loop_equals_a_clip_of_one_round_but_not_a_longer_one() -> Result<()> {
    let mut s = song(1)?;
    let once = lay(&mut s, 0, 0, 1, &[40, 41])?;
    let round = lay(&mut s, 0, 1, 1, &[40, 41])?;
    s.loop_out(&[(0, 1)], 2 * FULL as i64)?;
    let long = lay(&mut s, 0, 5, 2, &[40, 41])?;
    let written = lay(&mut s, 0, 8, 3, &[])?;
    let bars = |k: u32| [note(k * BAR, 40), note(k * BAR + PPQ, 41)];
    let place = (0, written.1);
    s.edit_content(0, place.1, |q| {
        q.notes = (0..3).flat_map(bars).collect();
        Ok(())
    })?;
    let before = render(&s);
    let mut own = s.clone();
    assert_eq!(own.link_equal(&[round, once])?, 2);
    assert!(clip(&own, round).loops() && !clip(&own, once).loops());
    // What rests for a bar more is another pattern.
    assert_eq!(own.link_equal(&[once, long])?, 0);
    // Written out it plays the same as the loop, and takes that over.
    assert_eq!(own.link_equal(&[round, written])?, 1);
    assert_eq!(clip(&own, written).len, 3 * FULL);
    assert_eq!(render(&own), before);
    Ok(())
}

#[test]
fn those_that_are_linked_already_come_along() -> Result<()> {
    let mut s = song(1)?;
    lay(&mut s, 0, 0, 1, &[40, 41])?;
    lay(&mut s, 0, 1, 1, &[40, 41])?;
    s.duplicate_clips(&[(0, 1)], true)?;
    s.duplicate_clips(&[(0, 1), (0, 2)], true)?;
    let before = render(&s);
    // Three more follow the one that was named.
    s.link_equal(&[(0, Place::Clip(0)), (0, Place::Clip(1))])?;
    let lane = &s.tracks[0].lane;
    assert_eq!(lane.links(Place::Clip(0)), lane.clips.len() - 1);
    assert_eq!(render(&s), before);
    Ok(())
}

#[test]
fn audio_is_chosen_and_compared_by_its_events() -> Result<()> {
    let mut s = song(2)?;
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("sound.wav");
    let from = {
        let mut dry = song(1)?;
        lay(&mut dry, 0, 0, 2, &[40, 41, 42, 43, 44, 45, 46, 47])?;
        crate::audio::export(&dry, &file)?;
        s.tracks.push(crate::session::import(&file)?);
        (2, Place::Clip(0))
    };
    s.split_clips(&[(2, 0)], FULL)?;
    s.copy_clips(&[(2, 0)], 8 * FULL as i64, Some, false)?;
    let at = |k| (2, Place::Clip(k));
    // Any track can play it, but no clip changes its kind.
    assert_eq!(s.pattern_refusal(from, (0, Place::Slot(0))), None);
    // The note is heard where neither of them is.
    let keys = lay(&mut s, 0, 4, 1, &[40])?;
    assert_eq!(s.pattern_refusal(from, keys), Some("This clip plays notes"));
    assert_eq!(s.pattern_refusal(keys, from), Some("This clip plays audio"));
    let before = render(&s);
    assert_eq!(s.link_equal(&[at(0)])?, 2);
    assert!(clip(&s, at(0)).linked() && !clip(&s, at(1)).linked());
    assert_eq!(render(&s), before);
    // The second bar plays what the first one does.
    assert!(s.put_pattern(at(0), at(1))?);
    let sound = render(&s);
    let bar = 2 * FULL as usize;
    let far = |k: usize| (sound[k] - sound[k + bar]).abs();
    assert!((2000..bar - 4000).all(|k| far(k) < 1e-6));
    assert_eq!(clip(&s, at(1)).start, FULL);
    assert_eq!(render(&reopened(&s)?), sound);
    Ok(())
}

#[test]
fn what_cannot_take_a_pattern_says_so() -> Result<()> {
    let mut s = song(1)?;
    let from = lay(&mut s, 0, 0, 1, &[40])?;
    s.put_sweep(Rail::Track(0), 3, Some(Sweep::new(4)))?;
    let to = (0, Place::Slot(3));
    assert_eq!(s.pattern_refusal(from, to), Some("This slot holds automation"));
    assert!(s.put_pattern(from, to).is_err());
    assert_eq!(s.pattern_refusal(from, (0, Place::Clip(9))), Some("Select a clip first"));
    assert_eq!(s.pattern_refusal(from, (7, Place::Clip(0))), Some("Choose a track"));
    Ok(())
}

#[test]
fn links_come_along_to_another_project_and_to_other_tracks() -> Result<()> {
    let mut s = song(1)?;
    let from = lay(&mut s, 0, 0, 1, &[40, 41])?;
    let to = lay(&mut s, 0, 1, 1, &[50])?;
    s.put_pattern(from, to)?;
    let mut other = song(2)?;
    let mut carry = Carry::default();
    for j in 0..2 {
        let c = s.tracks[0].lane.clips[j].clone();
        let new = other.graft_with(1, &s.tracks[0], &c, &mut carry)?;
        other.tracks[1].lane.clips.push(new);
    }
    other.tracks[1].lane.clips.retain(|c| !c.is_blank());
    let at = |j| (1, Place::Clip(j));
    assert!(clip(&other, at(0)).linked_to(clip(&other, at(1))));
    assert_eq!(heard(&other, at(1)), [(0., 40), (1., 41)]);
    assert_eq!(other.patterns()?.len(), 1);
    Ok(())
}

#[test]
fn the_exchange_formats_have_the_names_and_what_every_clip_plays() -> Result<()> {
    use crate::session::{interchange, stretch::Progress};
    let mut s = song(1)?;
    let from = lay(&mut s, 0, 0, 1, &[40, 41])?;
    let to = lay(&mut s, 0, 1, 2, &[50])?;
    s.name_new(&[from, to]);
    s.put_pattern(from, to)?;
    s.put_pattern(from, (0, Place::Slot(1)))?;
    s.tidy_phrases()?;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("folder");
    interchange::write_folder(&s, "A song", &path, &Progress::default())?;
    let back = interchange::open(&path, &Progress::default())?.session;
    for x in [from, to, (0, Place::Slot(1))] {
        assert_eq!(heard(&back, x), heard(&s, x));
        assert_eq!(clip(&back, x).name(), "Bass notes 1");
    }
    assert_eq!(back.patterns()?.len(), s.patterns()?.len());
    Ok(())
}

#[test]
fn new_clips_are_called_after_their_track_and_kind() -> Result<()> {
    let mut s = song(3)?;
    let a = lay(&mut s, 0, 0, 1, &[40])?;
    let b = lay(&mut s, 0, 1, 1, &[41])?;
    let c = lay(&mut s, 1, 0, 1, &[42])?;
    s.name_new(&[a, b, c]);
    let name = |s: &Session, x| clip(s, x).name().to_string();
    assert_eq!(name(&s, a), "Bass notes 1");
    assert_eq!(name(&s, b), "Bass notes 2");
    assert_eq!(name(&s, c), "Keys notes 1");
    // One that has a name keeps it, and a count is never used twice.
    s.each_clip(&[(0, 0)], |c| c.set_cue(|x| x.name = "Hook".into()))?;
    s.name_new(&[a]);
    assert_eq!(name(&s, a), "Hook");
    let d = lay(&mut s, 0, 2, 1, &[43])?;
    s.name_new(&[d]);
    assert_eq!(name(&s, d), "Bass notes 3");
    // Words that only look alike do not count.
    s.each_clip(&[(0, 2)], |c| c.set_cue(|x| x.name = "Bass notes +9".into()))?;
    let e = lay(&mut s, 0, 3, 1, &[44])?;
    s.name_new(&[e, (0, Place::Clip(77)), (9, Place::Clip(0))]);
    assert_eq!(name(&s, e), "Bass notes 3");
    // Automation counts by itself, and a long name leaves room for the rest.
    let mut x = Sweep::new(4);
    s.name_sweep(Rail::Track(0), &mut x);
    assert_eq!(x.cue().name, "Bass automation 1");
    s.put_sweep(Rail::Track(0), 5, Some(x))?;
    let mut x = Sweep::new(4);
    s.name_sweep(Rail::Track(0), &mut x);
    assert_eq!(x.cue().name, "Bass automation 2");
    s.tracks[2].lane.name = "é".repeat(80);
    let f = lay(&mut s, 2, 0, 1, &[45])?;
    s.name_new(&[f]);
    assert!(clip(&s, f).valid_launch() && name(&s, f).ends_with(" notes 1"));
    s.tracks[2].lane.name = String::new();
    let g = lay(&mut s, 2, 1, 1, &[45])?;
    s.name_new(&[g]);
    assert_eq!(name(&s, g), "Notes 1");
    assert!(reopened(&s)?.tracks[0].lane == s.tracks[0].lane);
    Ok(())
}

#[test]
fn a_clip_under_a_tempo_curve_takes_a_pattern_on_the_beat() -> Result<()> {
    use crate::session::tempo::QUARTER;
    let mut s = song(1)?;
    let from = lay(&mut s, 0, 0, 1, &[40, 41])?;
    let to = lay(&mut s, 0, 2, 2, &[60])?;
    let point = |at, bpm: u32, ramp| tempo::Point {
        at: at * QUARTER,
        bpm: bpm.into(),
        ramp,
    };
    let meters = s.meters();
    s.retime(&[point(0, 120, true), point(16, 60, false)], &meters)?;
    let old = clip(&s, to).clone();
    assert!(old.flow.is_some());
    s.put_pattern(from, to)?;
    let c = clip(&s, to);
    assert_eq!((c.start, c.len), (old.start, old.len));
    let map = s.sections();
    let beats: Vec<f64> = s.tracks[0].notes_of(c, c.end()).iter()
        .map(|n| tempo::beat(&map, n.start as f64)).collect();
    let want = [8., 9., 12., 13.];
    assert_eq!(beats.len(), want.len());
    let near = beats.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-3);
    assert!(near, "{beats:?}");
    // They are equal there, though their frames are not.
    s.unlink_clips(&[(0, 0), (0, 1)])?;
    s.loop_clips(&[(0, 1)], Looping::Off)?;
    s.resize_clips(&[(0, 1)], false, tempo::frame(&map, 12.) as i64 - old.end() as i64)?;
    assert_eq!(s.link_equal(&[from])?, 2);
    Ok(())
}

#[test]
fn both_kinds_on_one_track_have_patterns_of_their_own() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("sound.wav");
    let mut s = song(1)?;
    let mut dry = song(1)?;
    lay(&mut dry, 0, 0, 1, &[60, 61, 62, 63])?;
    crate::audio::export(&dry, &file)?;
    s.tracks.push(crate::session::import(&file)?);
    s.tracks[1].lane.clips[0].len = FULL;
    lay(&mut s, 0, 0, 1, &[40, 41])?;
    lay(&mut s, 0, 1, 1, &[40, 41])?;
    // Twice the same sound among them, at the same time as the notes. What comes
    // from another track brings its own recording along, so one is a copy.
    s.copy_clips(&[(1, 0)], 0, |_| Some(0), false)?;
    let sound = |s: &Session| {
        let t = &s.tracks[0];
        t.lane.clips.iter().position(|c| t.kind(c) == Kind::Audio)
    };
    let first = sound(&s).unwrap();
    s.copy_clips(&[(0, first)], FULL as i64, Some, false)?;
    s.tracks.pop();
    let of = |s: &Session, kind: Kind| -> Vec<Spot> {
        let t = &s.tracks[0];
        let all = t.places().into_iter().map(|p| (0, p));
        all.filter(|x| t.kind(clip(s, *x)) == kind).collect()
    };
    let (keys, sounds) = (of(&s, Kind::Notes), of(&s, Kind::Audio));
    assert_eq!((keys.len(), sounds.len()), (2, 2));
    s.name_new(&[keys[0], sounds[0]]);
    assert_eq!(clip(&s, keys[0]).name(), "Bass notes 1");
    assert_eq!(clip(&s, sounds[0]).name(), "Bass audio 1");
    // Each kind is compared with its own.
    let before = render(&s);
    let all: Vec<Spot> = keys.iter().chain(&sounds).copied().collect();
    assert_eq!(s.link_equal(&all)?, 4);
    assert!(clip(&s, keys[0]).linked_to(clip(&s, keys[1])));
    assert!(clip(&s, sounds[0]).linked_to(clip(&s, sounds[1])));
    assert!(!clip(&s, keys[0]).linked_to(clip(&s, sounds[0])));
    assert_eq!(render(&s), before);
    let told: Vec<_> = s.patterns()?.iter().map(|p| (p.clips, p.parts)).collect();
    assert!(told.contains(&(2, 2)) && told.contains(&(2, 1)), "{told:?}");
    // A clip keeps its kind, and an empty slot takes either.
    assert_eq!(s.pattern_refusal(keys[0], sounds[0]), Some("This clip plays audio"));
    assert_eq!(s.pattern_refusal(sounds[0], keys[0]), Some("This clip plays notes"));
    for (k, from) in [keys[0], sounds[0]].into_iter().enumerate() {
        let to = (0, Place::Slot(6 + k));
        assert!(s.put_pattern(from, to)?, "linked");
        let t = &s.tracks[0];
        assert_eq!(t.kind(clip(&s, to)), t.kind(clip(&s, from)));
        assert_eq!(t.lane.keys_at(to.1), k == 0);
    }
    assert_eq!(render(&s), before);
    s.tidy_phrases()?;
    let back = reopened(&s)?;
    assert!(back.tracks[0].lane == s.tracks[0].lane);
    assert_eq!(render(&back), before);
    Ok(())
}

/// A pattern keeps its kind, and a clip takes one of its own kind alone.
#[test]
fn a_track_has_patterns_of_both_kinds() -> Result<()> {
    let mut s = song(2)?;
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("sound.wav");
    let mut dry = song(1)?;
    lay(&mut dry, 0, 0, 2, &[40, 41, 42, 43, 44, 45, 46, 47])?;
    crate::audio::export(&dry, &file)?;
    s.tracks.push(crate::session::import(&file)?);
    s.tracks[2].lane.name = "Vox".into();
    let notes = lay(&mut s, 0, 0, 1, &[40, 41])?;
    let sound = (2, Place::Clip(0));
    // Audio goes into a slot of a track that has notes, and the reverse.
    let slot = |i, j| (i, Place::Slot(j));
    assert_eq!(s.pattern_refusal(sound, notes), Some("This clip plays notes"));
    assert!(s.put_pattern(sound, notes).is_err());
    assert!(!s.put_pattern(sound, slot(0, 5))?);
    assert!(!s.put_pattern(notes, slot(2, 5))?);
    let kind = |s: &Session, x: Spot| s.tracks[x.0].kind(clip(s, x));
    assert_eq!(kind(&s, slot(0, 5)), Kind::Audio);
    assert_eq!(kind(&s, slot(2, 5)), Kind::Notes);
    assert_eq!(heard(&s, slot(2, 5)), heard(&s, notes));
    assert_eq!(s.pattern_refusal(notes, slot(0, 5)), Some("This clip plays audio"));
    // Again on the same track they are linked, each with its own kind.
    assert!(s.put_pattern(slot(0, 5), slot(0, 6))?);
    // Audio is not compared with what the tape has, so it comes again.
    assert!(!s.put_pattern(sound, slot(0, 7))?);
    assert!(s.put_pattern(notes, slot(0, 8))?);
    let told = |s: &Session| -> Result<Vec<_>> {
        let all = s.patterns()?.into_iter().filter(|p| p.at.0 == 0);
        Ok(all.map(|p| (s.tracks[0].lane.keys_at(p.at.1), p.clips, p.parts)).collect())
    };
    // The clip of the arrangement stands in the first slot as well.
    assert_eq!(told(&s)?, [(true, 3, 2), (false, 2, 1), (false, 1, 1)]);
    let back = reopened(&s)?;
    assert_eq!(told(&back)?, told(&s)?);
    // Names go by the clip and not by the track.
    for x in [notes, slot(0, 5), slot(2, 5)] {
        s.tracks[x.0].lane.at_place_mut(x.1).unwrap().set_cue(|c| c.name.clear());
    }
    s.name_new(&[notes, slot(0, 5), slot(2, 5)]);
    let name = |x| clip(&s, x).name().to_string();
    assert_eq!(name(notes), "Bass notes 1");
    assert_eq!(name(slot(0, 5)), "Bass audio 1");
    assert_eq!(name(slot(2, 5)), "Vox notes 1");
    Ok(())
}

/// Clips that are equal are found among those of their kind, on a track that
/// has both. Audio that skips the devices is not equal to audio that does not.
#[test]
fn equal_clips_are_linked_on_a_track_with_both_kinds() -> Result<()> {
    let mut s = crate::session::mixed::tests::mixed()?;
    let find = |s: &Session, kind| {
        let l = &s.tracks[0].lane;
        l.clips.iter().position(|c| l.kind(c) == kind).unwrap()
    };
    let all = Kind::ALL.map(|k| (0, find(&s, k)));
    s.copy_clips(&all, 16 * FULL as i64, Some, false)?;
    let places = |s: &Session, kind| -> Vec<Spot> {
        let l = &s.tracks[0].lane;
        let own = (0..l.clips.len()).filter(|j| l.kind(&l.clips[*j]) == kind);
        own.map(|j| (0, Place::Clip(j))).collect()
    };
    let before = render(&s);
    for kind in Kind::ALL {
        let own = places(&s, kind);
        let far = *own.iter().max_by_key(|x| clip(&s, **x).start).unwrap();
        let mut other = s.clone();
        assert_eq!(s.link_equal(&[far])?, 2, "{kind:?}");
        let near = own.iter().filter(|x| clip(&s, **x).linked_to(clip(&s, far)));
        assert_eq!(near.count(), 2);
        assert_eq!(render(&s), before);
        if kind == Kind::Audio {
            other.each_clip(&[(0, match far.1 {
                Place::Clip(j) => j,
                Place::Slot(_) => unreachable!(),
            })], |c| c.past = true)?;
            assert_eq!(other.link_equal(&[far])?, 0);
        }
    }
    Ok(())
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! Clips that repeat with curves of their own, and curves of tracks that go
//! along with clips whatever is done to these.
use super::*;
use crate::{
    audio::{
        automation::{value, Point, Shape},
        tests::render,
    },
    session::{
        clips::Looping,
        events::Op,
        join::Pieces,
        stretch::Progress,
        takes::Place,
        tempo::{parts, Point as Beat},
    },
};

const BEAT: u64 = 24_000;
const FULL: u64 = BEAT * 4;
const FIRST: Owner = Owner::Track(0);
const SECOND: Owner = Owner::Track(1);
const LINE: Shape = Shape::Linear;

fn note(tick: u32, key: u8, len: u32) -> Note {
    Note {
        tick,
        key,
        len,
        velocity: 100,
        expression: Default::default(),
        ops: Default::default(),
    }
}
/// Two tracks with a note on every beat, in one clip of so many bars each.
fn keys(bars: u32) -> Result<Session> {
    let mut s = Session {
        bpm: 120.into(),
        master: 1.,
        ..Session::default()
    };
    for _ in 0..2 {
        let mut seq = Sequence::new(120, bars);
        seq.notes = (0..bars * 4)
            .map(|k| note(k * PPQ, 48 + (k * 5 % 24) as u8, PPQ - 30))
            .collect();
        s.tracks
            .push(sequence_track("Keys".into(), seq, Voice::Saw, 0, &[])?);
    }
    s.use_phrases(0)?;
    s.use_phrases(1)?;
    s.strands.follow = true;
    Ok(s)
}
/// One track of audio with a clip of two seconds in the middle of it.
fn sound() -> Result<Session> {
    let t = create("Sound".into(), |w| {
        for i in 0..240_000u64 {
            let x = ((i * 7919 + 13) % 65_536) as f32 / 65_536. - 0.5;
            w.write_sample(x)?;
            w.write_sample(x * 0.5 - 0.1)?;
        }
        Ok(())
    })?;
    let mut s = Session {
        tracks: vec![t],
        master: 1.,
        ..Session::default()
    };
    let l = &mut s.tracks[0].lane;
    l.volume = 1.;
    (l.clips[0].start, l.clips[0].offset, l.clips[0].len) = (48_000, 24_000, 48_000);
    s.strands.follow = true;
    Ok(s)
}
fn clip(s: &mut Session, i: usize, j: usize) -> &mut Clip {
    &mut s.tracks[i].lane.clips[j]
}
fn pts(all: &[(u64, f32, Shape)]) -> Vec<Point> {
    all.iter().map(|p| Point::new(p.0, p.1, p.2)).collect()
}
fn curve(s: &Session, o: Owner, p: &Param) -> Vec<Point> {
    auto::points(s, o, p).unwrap_or_default()
}
fn at(points: &[Point], f: u64) -> f32 {
    value(points, f).unwrap_or(f32::NAN)
}
/// Every kind of way, with a point every so often from `from` on.
fn wild(from: u64, step: u64, count: u64) -> Vec<Point> {
    let ways = [
        LINE,
        Shape::Curve(0.6),
        Shape::Smooth(0.5, 0., 1.),
        Shape::Hold,
        Shape::Curve(-0.4),
    ];
    let one = |k: u64| {
        let v = ((k * 37 + 11) % 100) as f32 / 125. + 0.1;
        Point::new(from + k * step, v, ways[k as usize % 5])
    };
    (0..count).map(one).collect()
}
#[track_caller]
fn same(a: &[Point], b: &[Point], places: impl Iterator<Item = (u64, u64)>, what: &str) {
    for (x, y) in places {
        let (p, q) = (at(a, x), at(b, y));
        assert!((p - q).abs() < 2e-4, "{what}: {p} at {x}, {q} at {y}");
    }
}
/// Frames in a stretch, not on the edges of what may be a step.
fn some(from: u64, to: u64) -> impl Iterator<Item = u64> + Clone {
    (from + 3..to.saturating_sub(3)).step_by(487)
}
#[track_caller]
fn near(a: &[f32], b: &[f32], most: f32, what: &str) {
    assert_eq!(a.len(), b.len(), "{what}");
    let far = a.iter().zip(b).map(|(x, y)| (x - y).abs());
    let (i, worst) = far
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap_or_default();
    assert!(worst <= most, "{what}: {worst} apart in frame {}", i / 2);
    assert!(a.iter().any(|x| x.abs() > 1e-2), "{what} is silent");
}
fn file(s: &Session) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("x.tcs");
    s.save(&path, false).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let back = Session::open(&path).unwrap();
    let again = dir.path().join("y.tcs");
    back.save(&again, false).unwrap();
    assert!(std::fs::read(again).unwrap() == bytes, "saved again it differs");
    bytes
}
/// A clip that begins a beat into the bar it repeats, for four rounds and a bit.
fn looped() -> Result<Session> {
    let mut s = keys(2)?;
    s.tracks.truncate(1);
    s.loop_clips(&[(0, 0)], Looping::Ticks(0, BAR))?;
    let c = clip(&mut s, 0, 0);
    (c.start, c.offset, c.len) = (FULL, BEAT, FULL * 4);
    Ok(s)
}

// ------------------------------------------------------ curves inside of clips

/// What it is played like has to be what a plain reading says: the frame of the
/// bar that is heard has the value that the curve has there.
#[test]
fn the_curves_of_a_clip_repeat_with_its_notes_and_its_events() -> Result<()> {
    let own = [
        (0, 0.45, LINE),
        (BEAT, 0.15, Shape::Smooth(0.5, 0., 1.)),
        (BEAT * 2, 0.5, Shape::Hold),
        (BEAT * 3, 0.25, Shape::Curve(0.5)),
        (FULL - 1, 0.45, LINE),
    ];
    let mut s = looped()?;
    let dry = render(&s)?;
    let round = |f: u64| (BEAT + f - FULL) % FULL;
    clip(&mut s, 0, 0).curves = vec![Curve {
        param: Param::Gain,
        label: "Gain".into(),
        points: pts(&own),
    }];
    s.check_whole()?;
    let wet = render(&s)?;
    let gain = |f: u64| at(&pts(&own), f) * 2.;
    let mut checked = 0;
    for f in FULL..FULL * 5 {
        // Steps are crossed softly, and lines have their ends within a round.
        let step = |x: u64| round(f).abs_diff(x) < 700;
        if step(0) || step(FULL) || step(BEAT * 3) || f < FULL + 700 {
            continue;
        }
        let i = f as usize * 2;
        let want = dry[i] * gain(round(f));
        assert!((wet[i] - want).abs() < 2e-3, "{f}: {} for {want}", wet[i]);
        checked += usize::from(want.abs() > 0.01);
    }
    assert!(checked > 10_000);
    near(&render(&reopened(&s)?)?, &wet, 0., "opened again");

    // Audio with events: from half a second into its loop of one second.
    let mut s = sound()?;
    let done = Progress::default();
    s.edit_events(0, Place::Clip(0), &[], &Op::Open, &done)?;
    s.loop_clips(&[(0, 0)], Looping::Shown)?;
    s.resize_clips(&[(0, 0)], false, 150_000)?;
    let dry = render(&s)?;
    let c = clip(&mut s, 0, 0);
    let first = c.offset;
    c.curves = vec![Curve {
        param: Param::Gain,
        label: "Gain".into(),
        points: pts(&[(first, 0.1, LINE), (first + 47_999, 0.5, LINE)]),
    }];
    let wet = render(&s)?;
    for f in some(48_000, 240_000) {
        let x = (f - 48_000) % 48_000;
        if !(700..47_300).contains(&x) {
            continue;
        }
        let want = dry[f as usize * 2] * (0.1 + 0.4 * x as f32 / 47_999.) * 2.;
        let got = wet[f as usize * 2];
        assert!((got - want).abs() < 1e-3, "{f}: {got} for {want}");
    }
    near(&render(&reopened(&s)?)?, &wet, 0., "opened again");
    Ok(())
}
fn reopened(s: &Session) -> Result<Session> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("x.tcs");
    std::fs::write(&path, file(s))?;
    Session::open(&path)
}

/// Swing, a curve of tempo and a start in the middle of a round.
#[test]
fn every_repeat_shows_the_values_of_the_first_round() -> Result<()> {
    let mut s = looped()?;
    s.tracks[0].lane.swing = 57;
    clip(&mut s, 0, 0).curves = vec![Curve {
        param: Param::Pan,
        label: "Pan".into(),
        points: wild(0, 7_000, 14),
    }];
    let mut winding = s.clone();
    let point = |beat: f64, bpm: f64, ramp| Beat {
        at: parts(beat),
        bpm: bpm.into(),
        ramp,
    };
    let map = [point(0., 90., true), point(9., 171.5, true), point(15., 110., false)];
    let meters = winding.meters();
    winding.retime(&map, &meters)?;
    for (s, most) in [(&s, 1e-3), (&winding, 0.05)] {
        let l = &s.tracks[0].lane;
        let c = &l.clips[0];
        let cycle = l.cycle(c);
        let all = auto::heard(l, c, &Param::Pan, (0, MAX_FRAMES), 100).unwrap();
        let points = all.points.unwrap();
        assert_eq!(all.turns.len(), 4);
        // Rounds follow each other without a gap or an overlap.
        let rounds = cycle.rounds(c);
        assert_eq!((rounds[0].at, rounds.last().unwrap().to), (c.offset, c.offset + c.len));
        assert!(rounds.windows(2).all(|w| w[0].to == w[1].at));
        for f in some(c.start, c.end()) {
            let x = c.offset + f - c.start;
            if rounds.iter().any(|r| x.abs_diff(r.at) < 9 || x.abs_diff(r.to) < 9) {
                continue;
            }
            let (got, want) = (at(&points, f), at(&c.curves[0].points, cycle.fold(x)));
            // A held step may be a frame off where rounds are rounded.
            let near = [cycle.fold(x - 1), cycle.fold(x + 1)].map(|x| at(&c.curves[0].points, x));
            // Between two points a tempo that changes bends the time.
            let close = [want, near[0], near[1]].iter().any(|w| (got - w).abs() < most);
            assert!(close, "{f}: {got} for {want}");
        }
        // The points themselves are on their beats in every round.
        let mut met = 0;
        for x in c.offset + 3..c.offset + c.len - 3 {
            let place = cycle.fold(x);
            let Some(p) = c.curves[0].points.iter().find(|p| p.at == place) else {
                continue;
            };
            if rounds.iter().any(|r| x.abs_diff(r.at) < 9 || x.abs_diff(r.to) < 9) {
                continue;
            }
            let all = [x - 1, x, x + 1].map(|x| at(&points, c.start + x - c.offset));
            let close = all.iter().any(|v| (v - p.value).abs() < 1e-3);
            assert!(close, "{x}: {all:?} for {}", p.value);
            met += 1;
        }
        assert!(met > 40, "only {met} points");
    }
    Ok(())
}

#[test]
fn points_of_a_clip_that_repeats_are_edited_in_its_first_round() -> Result<()> {
    let mut s = looped()?;
    let o = Owner::Clip(0, 0);
    let p = Param::Gain;
    // Something behind the loop that nobody sees.
    let hidden = Point::new(FULL + BEAT, 0.9, LINE);
    clip(&mut s, 0, 0).curves = vec![Curve {
        param: p.clone(),
        label: "Gain".into(),
        points: vec![Point::new(BEAT * 2, 0.25, LINE), hidden],
    }];
    // The clip begins at the second beat of its bar. The first one is heard
    // for the first time after the end of it.
    assert_eq!(auto::bounds(&s, o), Some((FULL, FULL * 2 - 1)));
    let shown = curve(&s, o, &p);
    assert_eq!(shown[0].at, FULL);
    let mut new = pts(&[(FULL * 4 + BEAT * 2, 0.75, LINE)]);
    new.extend(shown.iter().filter(|p| p.at == FULL + BEAT));
    new.sort_by_key(|p| p.at);
    auto::store(&mut s, o, &p, new)?;
    let stored = &s.tracks[0].lane.clips[0].curves[0].points;
    let want = pts(&[(BEAT * 2, 0.25, LINE), (BEAT * 3, 0.75, LINE), (FULL + BEAT, 0.9, LINE)]);
    assert_eq!(*stored, want);
    // Every frame of the timeline has its place in what is shown first.
    for f in some(FULL, FULL * 5) {
        assert_eq!(auto::home(&s, o, f), FULL + (f - FULL) % FULL);
    }
    assert_eq!(auto::home(&s, o, 5), 5);
    // Off the loop, what lies behind it comes back.
    s.loop_clips(&[(0, 0)], Looping::Off)?;
    assert!(s.tracks[0].lane.clips[0].curves[0].points.contains(&hidden));
    assert_eq!(auto::bounds(&s, o), None);
    Ok(())
}

/// Edits that change nothing that is heard leave the curves of a clip that
/// repeats as they were heard, too.
#[test]
fn clips_with_curves_that_repeat_are_cut_joined_and_moved_as_they_sound() -> Result<()> {
    let own = |s: &mut Session, from: u64| {
        clip(s, 0, 0).curves = vec![Curve {
            param: Param::Gain,
            label: "Gain".into(),
            points: pts(&[
                (from, 0.1, LINE),
                (from + 20_000, 0.5, Shape::Curve(0.4)),
                (from + 47_000, 0.2, LINE),
                (from + 95_000, 0.1, LINE),
            ]),
        }];
    };
    let mut notes = looped()?;
    own(&mut notes, 0);
    let mut audio = sound()?;
    let done = Progress::default();
    audio.edit_events(0, Place::Clip(0), &[], &Op::Open, &done)?;
    audio.loop_clips(&[(0, 0)], Looping::Shown)?;
    audio.resize_clips(&[(0, 0)], false, 150_000)?;
    let from = audio.tracks[0].lane.clips[0].offset;
    own(&mut audio, from);
    for (name, s) in [("notes", notes), ("audio", audio)] {
        // Notes that are written out begin their waves elsewhere. The curve has
        // to do the same to what is there.
        let without = |s: &Session| {
            let mut s = s.clone();
            s.tracks[0].lane.clips.iter_mut().for_each(|c| c.curves.clear());
            render(&s)
        };
        let (before, dry) = (render(&s)?, without(&s)?);
        let mid = s.tracks[0].lane.clips[0].start + 71_100;
        type Edit = fn(&mut Session, u64) -> Result<()>;
        let all: [(&str, Edit); 5] = [
            ("split", |s, at| s.split_clips(&[(0, 0)], at).map(|_| ())),
            ("split and join", |s, at| {
                s.split_clips(&[(0, 0)], at)?;
                let what = Pieces::Clips(vec![0, 1]);
                let joined = s.join(0, &what, &Progress::default())?;
                s.place_joined(joined).map(|_| ())
            }),
            ("trim and back", |s, _| {
                s.resize_clips(&[(0, 0)], true, 60_000)?;
                s.resize_clips(&[(0, 0)], true, -60_000)
            }),
            ("there and back", |s, _| {
                s.move_clips(&[(0, 0)], 96_000, Some, false)?;
                s.move_clips(&[(0, 0)], -96_000, Some, false).map(|_| ())
            }),
            ("a copy instead", |s, _| {
                s.copy_clips(&[(0, 0)], 960_000, Some, false)?;
                s.delete_clips(&[(0, 0)])?;
                s.move_clips(&[(0, 0)], -960_000, Some, false).map(|_| ())
            }),
        ];
        for (what, edit) in all {
            let mut s = s.clone();
            edit(&mut s, mid)?;
            s.check_whole()?;
            let mut after = render(&s)?;
            after.truncate(before.len());
            if (name, what) == ("notes", "split and join") {
                let bare = without(&s)?;
                let cross = |a: &[f32], b: &[f32]| -> Vec<f32> {
                    a.iter().zip(b).map(|(a, b)| a * b).collect()
                };
                near(&cross(&after, &dry), &cross(&before, &bare), 1e-3, what);
                continue;
            }
            near(&after, &before, 2e-3, &format!("{name}: {what}"));
        }
    }
    Ok(())
}

#[test]
fn a_loop_of_audio_goes_backwards_in_every_round() -> Result<()> {
    let mut s = sound()?;
    let done = Progress::default();
    s.edit_events(0, Place::Clip(0), &[], &Op::Open, &done)?;
    let first = s.tracks[0].lane.clips[0].offset;
    s.edit_events(0, Place::Clip(0), &[0], &Op::Split(vec![first + 11_000], None), &done)?;
    s.edit_events(0, Place::Clip(0), &[1], &Op::Gain(0.5), &done)?;
    s.loop_clips(&[(0, 0)], Looping::Shown)?;
    s.resize_clips(&[(0, 0)], false, 48_000 * 2 + 10_000)?;
    clip(&mut s, 0, 0).curves = vec![Curve {
        param: Param::Gain,
        label: "Gain".into(),
        points: pts(&[(first, 0.1, LINE), (first + 47_999, 0.5, LINE)]),
    }];
    let forth = render(&s)?;
    s.elastic(0, 0, elastic::Edit::Reverse)?;
    s.check_whole()?;
    let back = render(&s)?;
    assert_eq!(back.len(), forth.len());
    let mut loud = 0;
    for round in 0..4u64 {
        let from = 48_000 + round * 48_000;
        for x in some(500, if round == 3 { 9_500 } else { 47_500 }) {
            // Not where a step between two events or rounds is crossed.
            if x.abs_diff(11_000) < 700 || x.abs_diff(37_000) < 700 {
                continue;
            }
            let (a, b) = (back[(from + x) as usize * 2], forth[(48_000 + 47_999 - x) as usize * 2]);
            assert!((a - b).abs() < 2e-3, "round {round}, {x}: {a} for {b}");
            loud += usize::from(b.abs() > 0.01);
        }
    }
    assert!(loud > 100);
    Ok(())
}

// ------------------------------------------------- curves of tracks with clips

/// A curve over eight bars of both tracks, whose clips have the first two.
fn drawn() -> Result<Session> {
    let mut s = keys(2)?;
    auto::store(&mut s, FIRST, &Param::Pan, wild(0, 13_000, 60))?;
    auto::store(&mut s, FIRST, &Param::Volume, wild(500, 17_000, 45))?;
    Ok(s)
}
const BOTH: [Param; 2] = [Param::Pan, Param::Volume];

#[test]
fn copies_and_new_rounds_bring_the_curves_above_them() -> Result<()> {
    let two = FULL * 2;
    let old = drawn()?;
    type Edit = fn(&mut Session) -> Result<()>;
    let all: [(&str, Edit, u64); 6] = [
        ("copied", |s| s.copy_clips_along(&[(0, 0)], 2 * FULL as i64, Some, false).map(|_| ()), 1),
        ("linked", |s| s.copy_clips_along(&[(0, 0)], 2 * FULL as i64, Some, true).map(|_| ()), 1),
        ("duplicated", |s| s.duplicate_clips_along(&[(0, 0)], false).map(|_| ()), 1),
        ("repeated", |s| s.repeat_clips_along(&[(0, 0)], FULL * 6, true).map(|_| ()), 2),
        ("rounds", |s| s.loop_out_along(&[(0, 0)], 4 * FULL as i64), 2),
        ("fill", |s| s.repeat_clips_along(&[(0, 0)], FULL * 5, false).map(|_| ()), 1),
    ];
    for (what, edit, copies) in all {
        let mut s = old.clone();
        edit(&mut s)?;
        for p in &BOTH {
            let (was, now) = (curve(&old, FIRST, p), curve(&s, FIRST, p));
            for k in 0..=copies {
                let places = some(0, two).map(|f| (f + k * two, f));
                same(&now, &was, places, &format!("{what} {p:?} {k}"));
            }
            let end = (copies + 1) * two + if what == "fill" { FULL } else { 0 };
            same(&now, &was, some(end, FULL * 8).map(|f| (f, f)), &format!("after {what}"));
        }
        // Without the switch no curve moves.
        let mut s = old.clone();
        s.strands.follow = false;
        edit(&mut s)?;
        assert!(BOTH.iter().all(|p| curve(&s, FIRST, p) == curve(&old, FIRST, p)), "{what}");
    }
    Ok(())
}

#[test]
fn what_turns_or_stretches_a_clip_does_the_same_to_the_curves_above() -> Result<()> {
    let two = FULL * 2;
    let old = drawn()?;
    let check = |what: &str, s: &Session, inner: &dyn Fn(u64) -> u64, end: u64| {
        for p in &BOTH {
            let (was, now) = (curve(&old, FIRST, p), curve(s, FIRST, p));
            let places = some(0, end).map(|f| (f, inner(f)));
            // Steps of held values may be a frame away.
            for (x, y) in places {
                let got = at(&now, x);
                let near = [y.saturating_sub(2), y, y + 2].map(|y| at(&was, y));
                let ok = near.iter().any(|w| (w - got).abs() < 1e-3);
                assert!(ok, "{what} {p:?}: {got} at {x}, {near:?} at {y}");
            }
            let rest = end.max(two);
            same(&now, &was, some(rest, FULL * 8).map(|f| (f, f)), what);
        }
    };
    let mut s = old.clone();
    s.reverse_clips_along(&[(0, 0)])?;
    check("reversed", &s, &|f| two - 1 - f, two);
    s.reverse_clips_along(&[(0, 0)])?;
    check("and back", &s, &|f| f, two);
    let mut s = old.clone();
    s.scale_clips_along(&[(0, 0)], 1, 2)?;
    check("faster", &s, &|f| f * 2, FULL);
    let mut s = old.clone();
    s.scale_clips_along(&[(0, 0)], 2, 1)?;
    check("slower", &s, &|f| f / 2, two * 2);
    // Everything in the clip slides a beat to the left.
    let mut s = old.clone();
    s.slip_clips_along(&[(0, 0)], i64::from(PPQ))?;
    check("slid", &s, &|f| f + BEAT, two - BEAT);
    // A loop is turned around round by round.
    let mut s = old.clone();
    s.loop_clips(&[(0, 0)], Looping::Ticks(0, BAR))?;
    s.reverse_clips_along(&[(0, 0)])?;
    check("each round", &s, &|f| f / FULL * FULL + FULL - 1 - f % FULL, two);
    // Edges only let more or less be heard, and a cut only adds a point.
    let mut s = old.clone();
    s.resize_clips(&[(0, 0)], true, BEAT as i64)?;
    s.resize_clips(&[(0, 0)], false, -(BEAT as i64))?;
    check("trimmed", &s, &|f| f, two);
    s.split_clips_along(&[(0, 0)], FULL + 77)?;
    check("split", &s, &|f| f, two);
    let points = curve(&s, FIRST, &Param::Pan);
    assert!(points.iter().any(|p| p.at == FULL + 77));
    Ok(())
}

#[test]
fn what_is_cut_away_takes_the_curves_above_it_away() -> Result<()> {
    let old = drawn()?;
    let two = FULL * 2;
    let check = |what: &str, s: &Session, gone: &[(u64, u64)]| {
        for p in &BOTH {
            let (was, now) = (curve(&old, FIRST, p), curve(s, FIRST, p));
            for f in some(0, FULL * 8) {
                let hole = gone.iter().find(|g| (g.0..g.1).contains(&f));
                // With nothing before it, it has the value that comes after.
                let want = hole.map_or(f, |g| g.0.checked_sub(1).unwrap_or(g.1));
                let edge = gone.iter().any(|g| f.abs_diff(g.0) < 4 || f.abs_diff(g.1) < 4);
                let ok = edge || (at(&now, f) - at(&was, want)).abs() < 1e-3;
                assert!(ok, "{what} {p:?} {f}: {} for {}", at(&now, f), at(&was, want));
            }
        }
    };
    let mut s = old.clone();
    s.clear_range_along((FULL, FULL * 3), None)?;
    check("cleared", &s, &[(FULL, two)]);
    let mut s = old.clone();
    s.crop_clips_along(&[(0, 0)], Some((FULL, FULL + BEAT)))?;
    check("cropped", &s, &[(0, FULL), (FULL + BEAT, two)]);
    let mut s = old.clone();
    s.copy_clips(&[(0, 0)], two as i64, Some, false)?;
    s.delete_clips_along(&[(0, 1)])?;
    check("deleted", &s, &[(two, two * 2)]);
    Ok(())
}

/// A clip is heard until another one begins on it, and no longer does it take
/// curves along.
#[test]
fn a_clip_that_is_covered_takes_only_what_is_above_its_audible_part() -> Result<()> {
    let mut s = drawn()?;
    s.copy_clips(&[(0, 0)], FULL as i64, Some, false)?;
    let old = s.clone();
    assert_eq!(s.heard_time((0, 0)), Some((0, 0, FULL)));
    s.copy_clips_along(&[(0, 0)], FULL as i64 * 4, Some, false)?;
    for p in &BOTH {
        let (was, now) = (curve(&old, FIRST, p), curve(&s, FIRST, p));
        same(&now, &was, some(0, FULL).map(|f| (f + 4 * FULL, f)), "copied");
    }
    Ok(())
}

#[test]
fn slots_take_the_curves_along_as_their_own_and_give_them_back() -> Result<()> {
    let old = drawn()?;
    let was = curve(&old, FIRST, &Param::Pan);
    let mut s = old.clone();
    s.slot_clip((0, 0), 0, 0)?;
    let slot = s.tracks[0].lane.slot(0).context("no slot")?.clone();
    let own = slot.curves.iter().find(|c| c.param == Param::Pan);
    let own = own.context("no curve in the slot")?;
    same(&own.points, &was, some(0, FULL * 2).map(|f| (slot.offset + f, f)), "slot");
    // The fader belongs to the track, and that is said.
    assert!(slot.curves.iter().all(|c| c.param != Param::Volume));
    assert_eq!(s.strands.left.len(), 1, "{:?}", s.strands.left);
    // Back in the arrangement the clip plays its own over those of the track.
    let end = FULL * 5;
    s.arrange_scene(0, end)?;
    let j = s.tracks[0].lane.clips.iter().position(|c| c.start == end).context("no clip")?;
    let l = &s.tracks[0].lane;
    let c = &l.clips[j];
    let all = auto::heard(l, c, &Param::Pan, (0, MAX_FRAMES), 100);
    let all = all.with_context(|| format!("arranged without a curve: {:?}", c.curves))?;
    let first = some(0, FULL * 2).map(|f| (end + f, f));
    same(&all.points.context("too many")?, &was, first, "arranged");
    // Without the switch a slot gets what the clip has, which is nothing.
    let mut s = old.clone();
    s.strands.follow = false;
    s.slot_clip((0, 0), 0, 0)?;
    assert!(s.tracks[0].lane.slot(0).context("no slot")?.curves.is_empty());
    // Marked time as a scene.
    let mut s = old.clone();
    let scene = s.scene_from((BEAT, FULL + BEAT), None, &Progress::default())?;
    let c = s.tracks[0].lane.slot(scene).context("no slot")?;
    let own = c.curves.iter().find(|c| c.param == Param::Pan).context("no curve in marked time")?;
    let places = some(BEAT, FULL + BEAT).map(|f| (c.offset + f - BEAT, f));
    same(&own.points, &was, places, "marked time");
    Ok(())
}

/// Notes and audio, tracks with other devices: nothing goes missing quietly.
#[test]
fn a_setting_that_another_track_does_not_have_is_named_and_stays() -> Result<()> {
    use crate::audio::sound::{Kind, Module};
    let mut s = drawn()?;
    let patch = &mut s.tracks[0].lane.sound;
    patch.enabled = true;
    patch.insert(None, Module::new(Kind::Eq))?;
    let list = auto::list(&s, FIRST);
    let eq = list.into_iter().find(|p| matches!(p, Param::Module { .. }));
    let eq = eq.context("no module")?;
    auto::store(&mut s, FIRST, &eq, wild(0, 9_000, 20))?;
    let was = s.clone();
    s.move_clips_along(&[(0, 0)], 0, |i| Some(i + 1), false)?;
    let name = auto::info(&was, FIRST, &eq).context("no name")?.label();
    assert_eq!(s.strands.left, [name]);
    assert_eq!(curve(&s, FIRST, &eq), curve(&was, FIRST, &eq));
    let (new, old) = (curve(&s, SECOND, &Param::Pan), curve(&was, FIRST, &Param::Pan));
    same(&new, &old, some(0, FULL * 2).map(|f| (f, f)), "moved");
    Ok(())
}

/// The first bytes of a file say what a build must know to read it. Lanes are
/// fields that builds before them refuse, so they need no mark of their own.
#[test]
fn a_file_is_marked_by_what_is_in_it() -> Result<()> {
    let mark = |s: &Session| {
        let bytes = file(s);
        let size = u64::from_le_bytes(bytes[8..16].try_into().unwrap()) as usize;
        let head = String::from_utf8(bytes[16..16 + size].to_vec()).unwrap();
        let has = |x: &str| head.contains(x);
        let more = (has("\"strands\""), has("\"rounds\":true"));
        (String::from_utf8(bytes[..8].to_vec()).unwrap(), more)
    };
    let done = Progress::default();
    let bare = |mut s: Session| {
        s.strands.follow = false;
        s
    };
    let lanes = |mut s: Session| -> Result<Session> {
        s.with_shelf(FIRST, |f| f.open(&Param::Pan));
        auto::store(&mut s, FIRST, &Param::Pan, wild(0, 4_000, 9))?;
        Ok(s)
    };
    let mut events = bare(sound()?);
    assert_eq!(mark(&events), ("TCSTUD01".into(), (false, false)));
    assert_eq!(mark(&lanes(events.clone())?), ("TCSTUD01".into(), (true, false)));
    let notes = bare(keys(1)?);
    assert_eq!(mark(&notes), ("TCSTUD02".into(), (false, false)));
    assert_eq!(mark(&lanes(notes.clone())?), ("TCSTUD02".into(), (true, false)));
    events.edit_events(0, Place::Clip(0), &[], &Op::Open, &done)?;
    assert_eq!(mark(&events), ("TCSTUD03".into(), (false, false)));
    assert_eq!(mark(&lanes(events.clone())?), ("TCSTUD03".into(), (true, false)));
    let mut all = lanes(notes.clone())?;
    all.tracks.push(events.tracks[0].clone());
    assert_eq!(mark(&all), ("TCSTUD03".into(), (true, false)));
    // Curves that repeat with their clip are news to builds that know clips
    // but no lanes. The field for lanes keeps those out.
    let mut turning = bare(looped()?);
    assert_eq!(mark(&turning), ("TCSTUD02".into(), (false, false)));
    clip(&mut turning, 0, 0).curves = vec![Curve {
        param: Param::Pan,
        label: "Pan".into(),
        points: wild(0, 4_000, 9),
    }];
    assert_eq!(mark(&turning), ("TCSTUD02".into(), (true, true)));
    assert_eq!(reopened(&turning)?.strands, turning.strands);
    Ok(())
}

/// Notes are as many beats long at every tempo. The curves above them are what
/// they were at every beat of them.
#[test]
fn curves_above_notes_keep_their_beats_where_the_tempo_is_another() -> Result<()> {
    let mut old = drawn()?;
    let long = old.tracks[0].lane.clips[0].len;
    old.tracks[0].lane.clips[0].len = long / 2;
    let point = |beat: f64, bpm: f64, ramp| Beat {
        at: parts(beat),
        bpm: bpm.into(),
        ramp,
    };
    let map = [point(0., 120., false), point(16., 150., true), point(28., 80., false)];
    let meters = old.meters();
    old.retime(&map, &meters)?;
    let beats = |s: &Session, c: (usize, usize)| {
        let map = s.sections();
        let (_, a, b) = s.heard_time(c).unwrap();
        (tempo::beat(&map, a as f64), tempo::beat(&map, b as f64))
    };
    let (zero, end) = beats(&old, (0, 0));
    assert_eq!(zero, 0.);
    type Edit = fn(&mut Session, i64) -> Result<Vec<(usize, usize)>>;
    let all: [(&str, Edit); 4] = [
        ("moved", |s, dt| s.move_clips_along(&[(0, 0)], dt, Some, false)),
        ("copied", |s, dt| s.copy_clips_along(&[(0, 0)], dt, Some, false)),
        ("linked", |s, dt| s.copy_clips_along(&[(0, 0)], dt, Some, true)),
        ("pasted", |s, dt| {
            let clips = s.lift_clips(&[(0, 0)])?;
            s.drop_clips(&clips, dt as u64, 0)
        }),
    ];
    // Into the ramp, across its end, and to the slow part.
    for to in [17., 25., 40.] {
        for (what, edit) in &all {
            let mut s = old.clone();
            let place = tempo::frame(&s.sections(), to);
            let out = edit(&mut s, place as i64)?;
            let (from, last) = beats(&s, out[0]);
            assert!((from - to).abs() < 1e-3, "{what}: {from} for {to}");
            assert!((last - from - end).abs() < 1e-3, "{what}: {} for {end}", last - from);
            // A second end of the edit has nothing left to do.
            let once = file(&s);
            s.conform()?;
            assert_eq!(once, file(&s), "{what}");
            let map = s.sections();
            for p in &BOTH {
                let (was, now) = (curve(&old, FIRST, p), curve(&s, FIRST, p));
                let ours = |p: &&Point| tempo::beat(&map, p.at as f64) < end - 0.01;
                let points: Vec<_> = was.iter().filter(ours).collect();
                assert!(points.len() > 4, "{what}");
                for a in points {
                    let b = tempo::frame(&map, to + tempo::beat(&map, a.at as f64));
                    let hit = now.iter().any(|x| x.at.abs_diff(b) <= 2 && x.value == a.value);
                    assert!(hit || a.at == 0, "{what} {p:?}: {} at {b}", a.value);
                }
            }
        }
    }
    Ok(())
}

/// Audio plays its frames at any tempo, and so do the curves above it.
#[test]
fn curves_above_audio_keep_their_frames_where_the_tempo_is_another() -> Result<()> {
    let mut old = sound()?;
    auto::store(&mut old, FIRST, &Param::Pan, wild(0, 3_000, 60))?;
    let map = [120., 60.].iter().enumerate().map(|(i, bpm)| Beat {
        at: parts(16. * i as f64),
        bpm: (*bpm).into(),
        ramp: false,
    });
    let (map, meters) = (map.collect::<Vec<_>>(), old.meters());
    old.retime(&map, &meters)?;
    let (_, from, end) = old.heard_time((0, 0)).unwrap();
    let to = tempo::frame(&old.sections(), 20.);
    let mut s = old.clone();
    let out = s.copy_clips_along(&[(0, 0)], (to - from) as i64, Some, false)?;
    assert_eq!(s.heard_time(out[0]), Some((0, to, to + end - from)));
    let (was, now) = (curve(&old, FIRST, &Param::Pan), curve(&s, FIRST, &Param::Pan));
    same(&now, &was, some(from, end).map(|f| (f + to - from, f)), "audio");
    Ok(())
}

#[path = "range_tests.rs"]
mod ranges;

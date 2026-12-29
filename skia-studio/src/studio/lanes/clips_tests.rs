// SPDX-License-Identifier: GPL-3.0-or-later
//! Lanes and clips of the arrangement side by side: whose keys are whose, what
//! the pointer finds where both are, and what happens to curves when clips are
//! moved from the window.
use super::super::shell_tests::*;
use super::*;
use crate::{
    audio::automation::{self as auto, Shape},
    session::{clips::Looping, Session},
};
use commands::Context;
use anyhow::Context as _;
use keymap::Chord;

const FULL: u64 = 96_000;
const FIRST: Owner = Owner::Track(0);

/// Two tracks of notes with a clip of two bars each, and lanes on the first.
fn app() -> Result<Studio> {
    let mut s = Session {
        bpm: 120.into(),
        ..Session::default()
    };
    for n in 0..2 {
        let mut seq = session::Sequence::new(120, 2);
        let note = |k: u32| session::Note {
            tick: k * session::PPQ,
            key: 60 + k as u8,
            len: 400,
            velocity: 100,
            expression: Default::default(),
            ops: Default::default(),
        };
        seq.notes = (0..8).map(note).collect();
        let voice = session::Voice::Saw;
        let name = format!("Keys {n}");
        s.tracks
            .push(session::sequence_track(name, seq, voice, 0, &[])?);
        s.use_phrases(n)?;
        s.tracks[n].lane.slots = Some(vec![]);
    }
    s.strands.follow = true;
    let line = |at, v| Point::new(at, v, Shape::Linear);
    for p in [Param::Pan, Param::Volume] {
        let all = vec![line(0, 0.2), line(FULL, 0.8), line(FULL * 2, 0.3)];
        auto::store(&mut s, FIRST, &p, all)?;
    }
    let mut a = Studio::from_session(s, "Both".into());
    a.rebuild()?;
    (a.start, a.span) = (0, FULL * 8);
    a.strand_show(FIRST, Param::Volume)?;
    a.strand_show(FIRST, Param::Pan)?;
    a.undo.clear();
    see(&mut a);
    Ok(a)
}
/// The clips have the keys, and one of them is selected.
fn on_clips(a: &mut Studio) {
    a.arrange.focus = true;
    a.arrange.strands.focus = false;
    a.pick_clips(vec![(0, 0)]);
    see(a);
}
fn value(a: &Studio, p: &Param, at: u64) -> f32 {
    let all = auto::points(&a.now.session, FIRST, p).unwrap_or_default();
    auto::value(&all, at).unwrap_or(f32::NAN)
}

/// The row of digits with Alt is for lanes, and every letter is for clips.
const LANES: [(&str, &str); 9] = [
    ("Alt+1", "lanes.open"),
    ("Alt+2", "lanes.choose"),
    ("Alt+3", "lanes.every"),
    ("Alt+4", "lanes.cover"),
    ("Alt+5", "lanes.carry"),
    ("Alt+6", "lanes.read"),
    ("Alt+7", "lanes.write"),
    ("Alt+8", "lanes.back-track"),
    ("Alt+9", "lanes.back-all"),
];
fn chord(k: &str) -> Chord {
    Chord::parse(k).expect("a key")
}
#[test]
fn keys_of_lanes_and_of_clips_have_one_meaning_each() -> Result<()> {
    let list = &commands::registry().list;
    for (k, id) in LANES {
        let mine: Vec<_> = list
            .iter()
            .filter(|c| c.defaults.iter().any(|d| *d == chord(k)))
            .map(|c| c.id.as_ref())
            .collect();
        assert_eq!(mine, [id], "{k}");
    }
    // What the lanes had before belongs to clips, whatever is open.
    let old = ["W", "E", "O", "Shift+O", "Y", "Shift+W"];
    for k in old {
        let of = |x: Context| {
            let mut all = list.iter().filter(move |c| c.context == x);
            all.any(|c| c.defaults.iter().any(|d| *d == chord(k)))
        };
        assert!(of(Context::Arrange), "{k}");
    }
    for c in list.iter().filter(|c| c.id.starts_with("lanes.")) {
        let wide = matches!(c.context, Context::Arrange | Context::Global);
        let alt = c.defaults.iter().all(|d| d.to_string().contains("Alt+"));
        assert!(!wide || alt, "{}", c.id);
    }

    let mut a = app()?;
    on_clips(&mut a);
    // O is the loop of a clip, and Alt+4 the curve over it.
    key(&mut a, "O")?;
    assert!(a.now.session.tracks[0].lane.clips[0].loops(), "{}", a.status);
    assert!(a.now.session.shelf(FIRST).cover.is_none());
    key(&mut a, "Alt+4")?;
    assert!(a.now.session.shelf(FIRST).cover.is_some());
    key(&mut a, "Alt+4")?;
    on_clips(&mut a);
    // Y takes a clip to a slot and leaves the switch for curves alone.
    key(&mut a, "Y")?;
    assert!(a.now.session.strands.follow);
    let slots = |a: &Studio| {
        let all = a.now.session.tracks[0].lane.slots.iter().flatten();
        all.flatten().count()
    };
    assert_eq!(slots(&a), 1, "{}", a.status);
    on_clips(&mut a);
    key(&mut a, "Alt+5")?;
    assert!(!a.now.session.strands.follow);
    assert_eq!(slots(&a), 1);
    // The rows of lanes only change with their own key.
    let rows = a.now.session.shelf(FIRST).rows.len();
    let shut = |a: &Studio| a.now.session.shelf(FIRST).shut;
    key(&mut a, "W")?;
    assert!(!shut(&a) && a.now.session.shelf(FIRST).rows.len() == rows);
    on_clips(&mut a);
    // Its first press gives them the keys, the second one hides them.
    key(&mut a, "Alt+1")?;
    assert!(a.arrange.strands.focus && !shut(&a), "{}", a.status);
    key(&mut a, "Alt+1")?;
    assert!(shut(&a), "{}", a.status);
    Ok(())
}

#[test]
fn clips_moved_in_the_window_take_their_curves_and_say_what_stays() -> Result<()> {
    let mut a = app()?;
    on_clips(&mut a);
    let was = a.now.session.clone();
    // A copy behind it, and undo takes both back in one step.
    key(&mut a, "Ctrl+D")?;
    assert_eq!(a.now.session.tracks[0].lane.clips.len(), 2, "{}", a.status);
    for p in [Param::Pan, Param::Volume] {
        for f in [1_000, FULL, FULL + 40_000] {
            assert!((value(&a, &p, FULL * 2 + f) - value(&a, &p, f)).abs() < 1e-3, "{p:?} {f}");
        }
    }
    assert_eq!(steps(&a), 1);
    a.action(Undo)?;
    assert!(a.now.session.tracks[0].lane == was.tracks[0].lane);
    // A pointer drag does the same.
    see(&mut a);
    let from = at(&a, FULL / 2, 0);
    let title = find(&a, Clip(0, 0)).y + 6.;
    let to = at(&a, FULL / 2 + FULL * 3, 0);
    drag(&mut a, (from.0, title), (to.0, title))?;
    assert_eq!(a.now.session.tracks[0].lane.clips[0].start, FULL * 3, "{}", a.status);
    let old = auto::points(&was, FIRST, &Param::Pan).unwrap();
    for f in [1_000, FULL, FULL + 40_000] {
        let want = auto::value(&old, f).unwrap();
        assert!((value(&a, &Param::Pan, FULL * 3 + f) - want).abs() < 1e-3);
    }
    assert_eq!(steps(&a), 1);
    a.action(Undo)?;
    // In a slot there is no fader, so its curve stays in the lane.
    on_clips(&mut a);
    key(&mut a, "Y")?;
    assert!(a.status.contains("Stayed in its lane"), "{}", a.status);
    assert!(a.status.contains("Volume"), "{}", a.status);
    let slot = a.now.session.tracks[0].lane.slots.iter().flatten().flatten().next();
    let own: Vec<_> = slot.unwrap().curves.iter().map(|c| c.param.clone()).collect();
    assert_eq!(own, [Param::Pan]);
    // It is said once.
    key(&mut a, "Alt+5")?;
    assert!(!a.status.contains("Stayed"), "{}", a.status);
    Ok(())
}

/// Dragged to where the tempo moves, a clip that repeats plays every one of its
/// notes on the beat, and its curve goes round with them.
#[test]
fn clips_dragged_to_another_tempo_keep_their_beats() -> Result<()> {
    use session::tempo::{beat, parts, Point as Beat};
    let mut a = app()?;
    let s = &mut a.now.session;
    let point = |at: f64, bpm: f64, ramp| Beat {
        at: parts(at),
        bpm: bpm.into(),
        ramp,
    };
    let meters = s.meters();
    s.retime(&[point(0., 120., false), point(12., 120., true), point(28., 80., false)], &meters)?;
    a.arrange_refresh();
    on_clips(&mut a);
    let heard = |s: &Session| -> Vec<(u8, f64)> {
        let map = s.sections();
        let t = &s.tracks[0];
        let start = beat(&map, t.lane.clips[0].start as f64);
        let all = t.notes_between((0, u64::MAX / 4)).into_iter();
        all.map(|(_, x)| (x.note.key, beat(&map, x.start as f64) - start)).collect()
    };
    let was = heard(&a.now.session);
    see(&mut a);
    let from = at(&a, FULL / 2, 0);
    let title = find(&a, Clip(0, 0)).y + 6.;
    let to = at(&a, FULL / 2 + FULL * 3, 0);
    drag(&mut a, (from.0, title), (to.0, title))?;
    let now = heard(&a.now.session);
    assert!(was.len() > 4 && was.len() == now.len(), "{was:?} {now:?}");
    for (x, y) in was.iter().zip(&now) {
        assert!(x.0 == y.0 && (x.1 - y.1).abs() < 1e-3, "{was:?} {now:?}");
    }
    assert_eq!(steps(&a), 1);
    Ok(())
}

/// Everything at once on one row, at both sizes.
#[test]
fn a_row_with_loops_links_lanes_and_a_curve_over_it_is_drawn() -> Result<()> {
    let mut a = app()?;
    on_clips(&mut a);
    a.now.session.loop_clips(&[(0, 0)], Looping::Ticks(0, session::BAR))?;
    a.now.session.resize_clips(&[(0, 0)], false, 2 * FULL as i64)?;
    a.now.session.copy_clips(&[(0, 0)], 4 * FULL as i64, Some, true)?;
    let line = |at, v| Point::new(at, v, Shape::smooth(0.4));
    for j in 0..2 {
        let from = a.now.session.tracks[0].lane.clips[j].start;
        let all = vec![line(from, 0.9), line(from + FULL / 2, 0.1)];
        let owner = Owner::Clip(0, j);
        auto::store(&mut a.now.session, owner, &Param::Pan, all)?;
    }
    a.rebuild()?;
    a.strand_show(FIRST, Param::Pan)?;
    a.strand_cover()?;
    let mut low = 0;
    // From high rows to those that show nothing but titles.
    for (step, size) in (0..7).flat_map(|n| SIZES.map(|s| (n, s))) {
        if step > 0 && size == SIZES[0] {
            a.arrange.focus = true;
            key(&mut a, "Ctrl+[")?;
        }
        look(&mut a, size);
        let n = a.arrange.strands.seen.iter().position(|s| s.place.cover);
        let n = n.context("no curve over the clips")?;
        // The curve has what is below the title, and the title is the clip's.
        let h = find(&a, Action::Arrange(arrange::Part::Strand(Part::Graph(n as u16))));
        let mut parts = a.hits.iter().filter(|h| h.action == Clip(0, 0)).copied();
        let mut c = parts.next().context("no clip")?;
        for p in parts {
            let end = (c.y + c.h).max(p.y + p.h);
            c.y = c.y.min(p.y);
            c.h = end - c.y;
        }
        if crate::workspace::title_of(c.h).is_none() {
            // All title, and all of it under the curve.
            assert!(h.y <= c.y && h.h >= c.h - 1., "{h:?} {c:?} {size:?}");
            low += 1;
            continue;
        }
        assert!(h.y > c.y + 8. && h.h > 10. && h.y + h.h <= c.y + c.h + 6., "{h:?} {c:?} {size:?}");
        assert_eq!(a.hit(c.x + 40., c.y + 5.).unwrap().action, Clip(0, 0));
        let edge = a.hit(c.x + 1., c.y + 5.).unwrap().action;
        assert_eq!(edge, Left(0, 0));
        // A point at the very edge of a clip is found before the edge.
        let edge = a.hit(c.x + 1., c.y + c.h - 12.).unwrap().action;
        assert_eq!(edge, h.action);
    }
    assert!((1..12).contains(&low), "{low} low rows");
    // Each round of the clip has the curve that is heard there.
    let l = &a.now.session.tracks[0].lane;
    let all = auto::heard(l, &l.clips[1], &Param::Pan, (0, FULL * 9), 100);
    let all = all.context("no curve")?;
    let points = all.points.context("too many rounds")?;
    for round in 4..8 {
        let v = auto::value(&points, round * FULL + FULL / 2).unwrap();
        assert!((v - 0.1).abs() < 0.01, "{v}");
    }
    Ok(())
}

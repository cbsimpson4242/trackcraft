// SPDX-License-Identifier: GPL-3.0-or-later
//! Pitch drawn on the notes: by pointer and by keys, beside the lane that has
//! the same points, live and exported.
use super::*;
use crate::{
    audio::{self, Playback},
    session::sequence::Expression,
    studio::{
        commands,
        shell_tests::{click, find, hold, look, see, steps, SIZES},
        tools::tests::{bytes, in_roll},
        Action, Studio,
    },
};

const GRID: Area = Area {
    x: 100.,
    y: 0.,
    w: 960.,
    h: 400.,
};
/// A bar of notes on C, E and G, of which the first is chosen.
fn notes(tool: Tool) -> Roll {
    let note = |tick, key, len| Note {
        tick,
        key,
        len,
        velocity: 100,
        expression: Expression::default(),
        ops: Default::default(),
    };
    let mut r = Roll::default();
    let all = vec![note(0, 60, 960), note(960, 64, 480), note(960, 67, 480)];
    r.load((1, 0), all, BAR);
    (r.start, r.span) = (0., BAR as f64);
    r.picked[0] = true;
    r.tools.tool = tool;
    r
}
fn place(r: &Roll, tick: f64, pitch: f32) -> (f32, f32) {
    let f = r.frame(GRID);
    (f.x(tick), f.pitch_y(pitch))
}
fn drag(r: &mut Roll, way: &[(f64, f32)]) -> bool {
    let (x, y) = place(r, way[0].0, way[0].1);
    r.press(Part::Grid, GRID, GRID, x, y);
    for p in &way[1..] {
        let (x, y) = place(r, p.0, p.1);
        r.motion(GRID, GRID, x, y);
    }
    let edit = r.release();
    let done = edit.is_some();
    if let Some(e) = edit {
        assert!(e.label.contains("drawn"), "{}", e.label);
        r.accept((2, 0), e);
    }
    done
}
fn points(r: &Roll, i: usize) -> Vec<Point> {
    r.notes[i].expression.points(Lane::Pitch)
}
fn use_key(r: &mut Roll, act: Act, d: i8) -> String {
    let e = r.key(Key::Desk(act, d), GRID).unwrap().expect("an edit");
    let label = e.label.clone();
    r.accept((2, 0), e);
    label
}

#[test]
fn heights_and_pitches_belong_together_on_folded_rows_too() {
    let mut r = notes(Tool::Pitch);
    for folded in [false, true] {
        if folded {
            r.tools.fold = super::super::super::fold::Fold::Used;
            r.refold();
        }
        let f = r.frame(GRID);
        for key in [60, 64, 67] {
            let y = f.y(key) + f.row / 2.;
            assert!((f.pitch_y(key as f32) - y).abs() < 1e-3);
            assert!((f.pitch_at(y) - key as f32).abs() < 0.01, "{key}");
        }
        let mut last = f32::MAX;
        for k in 0..500 {
            let y = f.pitch_y(50. + k as f32 * 0.05);
            assert!(y <= last);
            last = y;
        }
    }
}

#[test]
fn points_on_a_note_have_random_ranges_as_in_the_lane() {
    let mut r = notes(Tool::Pitch);
    r.tools.pen.grain = Grain::Cent;
    assert!(drag(&mut r, &[(480., 60.), (480., 62.)]));
    let t = r.feel.chosen[0].1;
    let wide = |r: &Roll| {
        let line = r.notes[0].expression.curves.line(Lane::Pitch).unwrap();
        line.spread(line.points().iter().position(|p| p.0 == t).unwrap())
    };
    // No lane is open, and the keys change the point on the note.
    assert!(r.feel.lane.is_none() && r.feel_refusal(Way::Range(1)).is_none());
    let turn = |r: &mut Roll, way| {
        let e = r.feel_key(way).unwrap().expect("an edit");
        r.accept((2, 0), e);
    };
    turn(&mut r, Way::Range(5));
    assert_eq!((wide(&r), r.feel_wide(0, t)), (50, 50));
    // The ends of the range are dragged on the note.
    let ends = [((480., 62.5), (480., 63.)), ((480., 61.), (480., 61.8))];
    for ((from, to), now) in ends.into_iter().zip([100, 20]) {
        let (p, q) = (place(&r, from.0, from.1), place(&r, to.0, to.1));
        r.press(Part::Grid, GRID, GRID, p.0, p.1);
        r.motion(GRID, GRID, q.0, q.1);
        let e = r.release().expect("an edit");
        assert_eq!(e.label, "Random range");
        r.accept((3, 0), e);
        assert_eq!(wide(&r), now);
    }
    assert_eq!(points(&r, 0), [(t, 200)], "the point stays");
    let old = r.notes[0].expression.curves.dice(Lane::Pitch);
    turn(&mut r, Way::Dice);
    assert_ne!(r.notes[0].expression.curves.dice(Lane::Pitch), old);
    // Another lane below keeps to its own ranges.
    r.feel.lane = Some(Lane::Pan);
    assert_eq!((r.wide_in(Lane::Pan, 0, t), r.feel_wide(0, t)), (0, 20));
    turn(&mut r, Way::Range(0));
    assert!(!r.notes[0].expression.curves.random());
}

#[test]
fn points_on_a_note_are_added_moved_and_removed() {
    let mut r = notes(Tool::Pitch);
    // A click on another note takes it to hand and adds nothing.
    assert!(!drag(&mut r, &[(1_200., 64.)]));
    assert_eq!(r.picked, [false, true, false]);
    r.only(0);
    assert!(drag(&mut r, &[(240., 60.), (240., 62.1)]));
    let t = LIFE / 4 + 1;
    assert_eq!(points(&r, 0), [(t, 200)], "semitones");
    // The line now lies two rows up, and is found there.
    r.tools.pen.grain = Grain::Tenth;
    assert!(drag(&mut r, &[(720., 62.), (720., 61.27)]));
    assert_eq!(points(&r, 0).len(), 2);
    assert_eq!(points(&r, 0)[1].1, 130);
    // A point moves in both directions, and stays behind its neighbour.
    r.tools.pen.grain = Grain::Cent;
    assert!(drag(&mut r, &[(720., 61.3), (100., 59.5)]));
    assert_eq!(points(&r, 0)[1], (t + 1, -50));
    // Shift leaves the steps.
    r.tools.pen.grain = Grain::Semitone;
    let (x, y) = place(&r, 240., 62.);
    r.press(Part::Grid, GRID, GRID, x, y);
    r.mods.shift = true;
    let to = place(&r, 240., 62.4);
    r.motion(GRID, GRID, to.0, to.1);
    let e = r.release().unwrap();
    r.mods.shift = false;
    r.accept((3, 0), e);
    assert!((points(&r, 0)[0].1 - 240).abs() <= 2, "{:?}", points(&r, 0));
    // Esc puts a drag back, and a right click takes a point away.
    let before = points(&r, 0);
    let (x, y) = place(&r, 240., 62.4);
    r.press(Part::Grid, GRID, GRID, x, y);
    r.motion(GRID, GRID, x, y - 60.);
    assert!(r.holding() && r.feel_pitch(0) != before);
    assert!(r.cancel());
    assert_eq!(r.feel_pitch(0), before);
    let e = r.over_erase(GRID, x, y).unwrap();
    r.accept((4, 0), e);
    assert_eq!(points(&r, 0).len(), 1);
    assert!(r.over_erase(GRID, x, y - 90.).is_none());
    // A frame from an empty place chooses points.
    assert!(!drag(&mut r, &[(1_700., 55.), (0., 65.)]));
    assert_eq!(r.feel.chosen.len(), 1);
}

#[test]
fn drawn_pitch_goes_to_the_key() {
    let mut r = notes(Tool::Pitch);
    r.tools.pen.grain = Grain::Key;
    let snapped = |r: &Roll, v: f32| r.pitch_fit(0, 0, v);
    assert_eq!(snapped(&r, 120.), 100, "semitones without a key");
    r.tools.keys = vec![(0, Some(ProjectKey::new(0, 0)))];
    let of = |v: f32| r.pitch_fit(0, 0, v);
    assert_eq!([of(90.), of(110.), of(-90.), of(560.)], [0, 200, -100, 500]);
    // With the keys: from C to D, E, F, and back down below.
    r.key(Key::Feel(Way::Add), GRID).unwrap();
    let step = |r: &mut Roll, d: i8, count: usize| {
        for _ in 0..count {
            r.key(Key::Feel(Way::Raise(d)), GRID).unwrap();
        }
        let e = r.release().unwrap();
        r.accept((9, 0), e);
        points(r, 0)[0].1
    };
    let e = r.key(Key::Feel(Way::Add), GRID).unwrap().unwrap();
    r.accept((2, 0), e);
    assert_eq!(step(&mut r, 1, 3), 500);
    assert_eq!(step(&mut r, -1, 4), -100);
    // Another key begins where the second half of the note lies.
    let a_major = ProjectKey::new(9, 0);
    r.tools.keys.push((480, Some(a_major)));
    assert_eq!(r.pitch_fit(0, 50_000, 90.), 100);
}

#[test]
fn a_glide_ends_on_the_next_note() {
    let mut r = notes(Tool::Pitch);
    r.mods.alt = true;
    assert!(!drag(&mut r, &[(480., 60.), (900., 62.)]), "no note there");
    assert!(drag(&mut r, &[(480., 60.), (1_100., 67.)]));
    assert_eq!(points(&r, 0), [(LIFE / 2 + 1, 0), (LIFE, 700)]);
    // With a key it is the nearest note of the chord that follows.
    let mut r = notes(Tool::Plain);
    assert!(use_key(&mut r, Act::Glide, 1).contains("Glide"));
    let from = (0.75 * f32::from(LIFE)).round() as u16;
    assert_eq!(points(&r, 0), [(from, 0), (LIFE, 400)]);
    r.only(2);
    assert_eq!(
        r.desk_refusal(Act::Glide, 1),
        Some("No note begins after this one")
    );
    assert!(r.key(Key::Desk(Act::Glide, 1), GRID).is_err());
}

#[test]
fn a_vibrato_has_its_rate_and_depth_and_goes_away_again() {
    let mut r = notes(Tool::Vibrato);
    (r.tools.pen.rate, r.tools.pen.depth) = (40, 50);
    // At 120 BPM the note lasts a second, and half of it has two waves.
    assert!(drag(&mut r, &[(480., 60.), (700., 60.), (960., 60.)]));
    let p = points(&r, 0);
    let top = p.iter().filter(|p| p.1 == 50).count();
    let low = p.iter().filter(|p| p.1 == -50).count();
    assert_eq!((top, low), (2, 2), "{p:?}");
    assert!(p[0].0 >= LIFE / 2 && p[0].1 == 0);
    r.mods.alt = true;
    assert!(drag(&mut r, &[(400., 60.), (960., 60.)]));
    assert!(points(&r, 0).iter().all(|p| p.1 == 0));
    r.mods.alt = false;
    // With a key, all along, and again straight.
    assert!(use_key(&mut r, Act::Vibrato, 1).contains("Vibrato"));
    let count = points(&r, 0).iter().filter(|p| p.1 == 50).count();
    assert_eq!(count, 4);
    use_key(&mut r, Act::Vibrato, -1);
    assert!(points(&r, 0).iter().all(|p| p.1 == 0));
    // A long note is not cut without a word.
    r.notes[0].len = 960 * 60;
    let said = use_key(&mut r, Act::Vibrato, 1);
    assert!(said.contains("512 points"), "{said}");
    assert!(points(&r, 0).len() <= MAX_POINTS);
}

/// On the notes and in the lane, the same points are the same project, and it
/// sounds the same live and exported on any number of threads.
#[test]
fn points_on_notes_are_those_of_the_lane_live_and_exported() -> Result<()> {
    let run = |a: &mut Studio, id: &str| a.perform(commands::index(id));
    let mut a = in_roll()?;
    let mut b = in_roll()?;
    let whole = bytes(&a.now.session)?;
    for s in [&mut a, &mut b] {
        s.midi.roll.only(0);
        s.midi.roll.cursor = (120, 60);
    }
    run(&mut a, "tools.pitch-tool")?;
    run(&mut b, "notes.lane-next")?;
    assert_eq!(b.midi.roll.feel.lane, Some(Lane::Pitch));
    see(&mut b);
    // By pointer. The place across is the same, only the heights differ.
    // The lane shows two semitones each way.
    let way = [(120., 0.), (300., 200.)];
    for (s, lane) in [(&mut a, false), (&mut b, true)] {
        let count = steps(s);
        for (tick, cents) in way {
            let f = s.midi.roll.frame(s.roll_grid());
            let h = find(s, Action::Roll(if lane { Part::Feel } else { Part::Grid }));
            let (x, y, w, h) = (h.x, h.y, h.w, h.h);
            let y = match lane {
                true => s.midi.roll.feel_y(&Area { x, y, w, h }, cents as i16),
                false => f.pitch_y(60. + cents / 100.),
            };
            s.press(f.x(tick), y)?;
            s.release()?;
        }
        // And by keys, point by point.
        for id in ["notes.point-previous", "notes.point-raise"] {
            run(s, id)?;
            hold(s, "");
        }
        assert_eq!(steps(s), count + 3, "each is one step");
    }
    let of = |s: &Studio| points(&s.midi.roll, 0);
    assert_eq!(of(&a), of(&b), "on the note and in the lane");
    let ours = bytes(&a.now.session)?;
    assert!(ours != whole && ours == bytes(&b.now.session)?);
    let out = audio::tests::render(&a.now.session)?;
    for threads in [1, 2, 3, 4, 8] {
        audio::pool::FORCED.set(threads);
        let same = audio::tests::render(&a.now.session)? == out;
        let (mut p, mut live) = Playback::simulated_mix(&a.now.session, 0, false)?;
        let mut heard = vec![];
        while heard.len() < 48_000 {
            live.waits(500);
            heard.extend(live.frames(500));
        }
        p.stop()?;
        audio::pool::FORCED.set(0);
        assert!(same, "{threads} threads");
        assert!(
            heard.as_flattened()[..] == out[..heard.len() * 2],
            "{threads}"
        );
    }
    for _ in 0..3 {
        a.action(Action::Undo)?;
    }
    assert!(bytes(&a.now.session)? == whole);
    Ok(())
}

#[test]
fn pens_are_on_the_page_and_their_points_on_the_notes() -> Result<()> {
    let mut a = in_roll()?;
    a.midi.roll.only(0);
    for id in ["tools.pitch-tool", "tools.vibrato-tool"] {
        a.perform(commands::index(id))?;
        assert!(a.midi.roll.pen_in_hand());
        a.perform(commands::index(id))?;
        assert!(!a.midi.roll.pen_in_hand());
    }
    (a.midi.roll.tools.open, a.midi.roll.tools.page) = (true, 6);
    look(&mut a, SIZES[0]);
    click(
        &mut a,
        Action::Roll(Part::Do(Key::Desk(Act::Pick(Tool::Pitch), 1))),
    )?;
    assert_eq!(a.midi.roll.tools.tool, Tool::Pitch);
    let plain = look(&mut a, SIZES[0]);
    a.perform(commands::index("notes.point-add"))?;
    let map = look(&mut a, SIZES[0]);
    let f = a.midi.roll.frame(a.roll_grid());
    let spot = a.midi.roll.feel.chosen[0];
    let (x, y) = a.midi.roll.pitch_spot(&f, spot.0, (spot.1, 0));
    let other = |k: i32| {
        let at = (x as i32 + k % 9 - 4, y as i32 + k / 9 - 4);
        map.get_color(at) != plain.get_color(at)
    };
    let count = (0..81).filter(|k| other(*k)).count();
    assert!(count > 20, "a point is drawn: {count}");
    Ok(())
}

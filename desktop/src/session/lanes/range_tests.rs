// SPDX-License-Identifier: GPL-3.0-or-later
//! What the tools and marked time do to clips that repeat, that are linked and
//! that hold events, each with curves of its own and curves of its track above.
use super::*;
use crate::session::ranges::{
    Step,
    curves::{Time, timed},
};

const GAIN: [(u64, f32, Shape); 4] = [
    (0, 0.1, LINE),
    (20_000, 0.5, Shape::Curve(0.4)),
    (47_000, 0.2, LINE),
    (95_000, 0.1, LINE),
];
fn give(s: &mut Session, j: usize) {
    let c = clip(s, 0, j);
    let from = if c.events().is_some() { c.offset } else { 0 };
    let all = GAIN.map(|p| (p.0 + from, p.1, p.2));
    c.curves = vec![Curve {
        param: Param::Gain,
        label: "Gain".into(),
        points: pts(&all),
    }];
}
/// One kind of clip after the other, each on one track with a curve on it.
fn kinds() -> Result<Vec<(&'static str, Session)>> {
    let mut out = vec![];
    let mut s = looped()?;
    give(&mut s, 0);
    out.push(("a loop of notes", s));

    let mut s = keys(1)?;
    s.tracks.truncate(1);
    clip(&mut s, 0, 0).start = FULL;
    give(&mut s, 0);
    s.copy_clips(&[(0, 0)], 2 * FULL as i64, Some, true)?;
    out.push(("linked notes", s));

    let mut s = sound()?;
    let done = Progress::default();
    s.edit_events(0, Place::Clip(0), &[], &Op::Open, &done)?;
    let first = s.tracks[0].lane.clips[0].offset;
    let cut = Op::Split(vec![first + 11_000, first + 30_000], None);
    s.edit_events(0, Place::Clip(0), &[0], &cut, &done)?;
    s.edit_events(0, Place::Clip(0), &[1], &Op::Gain(0.5), &done)?;
    s.loop_clips(&[(0, 0)], Looping::Shown)?;
    s.resize_clips(&[(0, 0)], false, 4 * FULL as i64 - 48_000 * 2)?;
    clip(&mut s, 0, 0).start = FULL;
    give(&mut s, 0);
    out.push(("a loop of events", s));
    for (_, s) in &mut out {
        s.strands.follow = true;
        auto::store(s, FIRST, &Param::Pan, wild(0, 13_000, 60))?;
        s.check_whole()?;
    }
    Ok(out)
}
/// What the curves of the clips and the panning do in every frame: the sound
/// with them against the sound without.
fn factor(s: &Session) -> Result<Vec<Option<f32>>> {
    let mut dry = s.clone();
    dry.tracks[0]
        .lane
        .clips
        .iter_mut()
        .for_each(|c| c.curves.clear());
    let (wet, dry) = (render(s)?, render(&dry)?);
    let one = |(w, d): (&f32, &f32)| (d.abs() > 0.02).then_some(w / d);
    Ok(wet.iter().zip(&dry).map(one).step_by(2).collect())
}
/// Notes and their places, or nothing on a track of audio.
fn played(s: &Session, from: u64, to: u64) -> Vec<(u64, u64, u8)> {
    let all = s.tracks[0].notes_between((from, to));
    let mut all: Vec<_> = all
        .iter()
        .map(|(_, n)| (n.start, n.end, n.note.key))
        .collect();
    all.sort_unstable();
    all
}
#[track_caller]
fn agree(
    a: &[Option<f32>],
    b: &[Option<f32>],
    places: impl Iterator<Item = (u64, u64)>,
    what: &str,
) {
    let mut seen = 0;
    for (x, y) in places {
        let get = |v: &[Option<f32>], at: u64| v.get(at as usize).copied().flatten();
        if let (Some(p), Some(q)) = (get(a, x), get(b, y)) {
            assert!((p - q).abs() < 4e-3, "{what}: {p} at {x}, {q} at {y}");
            seen += 1;
        }
    }
    assert!(seen > 20, "{what}: only {seen} places are heard");
}
/// Frames far enough from what a cut or the end of a round softens.
fn calm(from: u64, to: u64, edges: &[u64]) -> Vec<u64> {
    let far = |f: &u64| edges.iter().all(|e| f.abs_diff(*e) > 800);
    some(from, to).filter(far).collect()
}

#[test]
fn the_knife_leaves_every_kind_of_clip_as_it_sounds() -> Result<()> {
    for (name, s) in kinds()? {
        let before = render(&s)?;
        let notes = played(&s, 0, FULL * 6);
        let mut cut = s.clone();
        let lines = cut.step_lines((FULL, FULL * 3), Step::Beats(1.));
        let (_, n) = cut.cut_tracks(&[0], &lines)?;
        assert!(n >= 3, "{name}: {n} cuts");
        cut.check_whole()?;
        near(&render(&cut)?, &before, 2e-3, name);
        assert_eq!(played(&cut, 0, FULL * 6), notes, "{name}");
        let (was, now) = (
            curve(&s, FIRST, &Param::Pan),
            curve(&cut, FIRST, &Param::Pan),
        );
        same(&now, &was, some(0, FULL * 6).map(|f| (f, f)), name);
        file(&cut);
    }
    Ok(())
}

#[test]
fn a_part_that_is_erased_leaves_the_rest_of_every_kind_of_clip() -> Result<()> {
    let (a, b) = (FULL + BEAT * 2, FULL * 2 + BEAT);
    for (name, s) in kinds()? {
        let (whole, was) = (render(&s)?, factor(&s)?);
        let mut now = s.clone();
        assert!(now.clear_range_along((a, b), None)?);
        now.check_whole()?;
        let sound = render(&now)?;
        for f in some(a + 800, b - 800) {
            assert!(sound[f as usize * 2].abs() < 1e-4, "{name} at {f}");
        }
        // What is left has the same curve in the same round as before.
        let after = factor(&now)?;
        let left = calm(FULL, a, &[a, FULL]);
        let right = calm(b, FULL * 5, &[b]);
        let places = left.iter().chain(&right);
        agree(&after, &was, places.clone().map(|f| (*f, *f)), name);
        for f in left {
            let (x, y) = (sound[f as usize * 2], whole[f as usize * 2]);
            assert!((x - y).abs() < 2e-3, "{name} at {f}");
        }
        file(&now);
    }
    Ok(())
}

#[test]
fn time_that_repeats_brings_the_curves_of_clips_and_tracks() -> Result<()> {
    // From the middle of one round to the middle of another.
    let (a, b) = (FULL + BEAT * 2, FULL * 2 + BEAT * 2);
    let len = b - a;
    for (name, s) in kinds()? {
        let (was, notes) = (factor(&s)?, played(&s, a, b));
        let line = curve(&s, FIRST, &Param::Pan);
        for scope in [None, Some(&[0][..])] {
            let mut now = s.clone();
            now.repeat_range((a, b), 3, scope)?;
            now.check_whole()?;
            let after = factor(&now)?;
            let new = curve(&now, FIRST, &Param::Pan);
            let edges = [a, b, FULL * 2, FULL + BEAT * 3, FULL * 2 + BEAT * 3];
            for k in 0..4 {
                let what = format!("{name}, round {k}");
                let here = calm(a, b, &edges).into_iter().map(|f| (f + k * len, f));
                agree(&after, &was, here, &what);
                same(&new, &line, some(a, b).map(|f| (f + k * len, f)), &what);
                let moved = notes.iter().map(|n| (n.0 + k * len, n.1 + k * len, n.2));
                let moved: Vec<_> = moved.collect();
                assert_eq!(played(&now, a + k * len, b + k * len), moved, "{what}");
            }
            let rest = some(b, FULL * 6).map(|f| (f + 3 * len, f));
            same(&new, &line, rest, "what follows");
            file(&now);
        }
    }
    Ok(())
}

#[test]
fn time_that_turns_around_turns_the_curves_of_clips_and_tracks() -> Result<()> {
    let (a, b) = (FULL, FULL * 2);
    for (name, s) in kinds()? {
        let was = factor(&s)?;
        let line = curve(&s, FIRST, &Param::Pan);
        let done = s.turned_range((a, b), Some(&[0]), &Progress::default())?;
        let mut now = s.clone();
        now.place_turned(done)?;
        now.check_whole()?;
        let after = factor(&now)?;
        // The steps between rounds and events lie on the other side as well.
        let edges = [
            0,
            BEAT,
            BEAT * 3,
            FULL,
            11_000,
            30_000,
            48_000,
            59_000,
            78_000,
        ];
        let edges: Vec<u64> = edges.iter().flat_map(|e| [a + e, b - e]).collect();
        let turned = calm(a, b, &edges).into_iter().map(|f| (f, a + b - 1 - f));
        agree(&after, &was, turned, name);
        let new = curve(&now, FIRST, &Param::Pan);
        same(&new, &line, some(a, b).map(|f| (f, a + b - 1 - f)), name);
        // What lies outside of it, also a linked copy, is as it was.
        let rest = calm(b, FULL * 5, &[b, FULL * 3, FULL * 4]);
        agree(&after, &was, rest.iter().map(|f| (*f, *f)), name);
        assert_eq!(played(&now, b, FULL * 6), played(&s, b, FULL * 6), "{name}");
        same(&new, &line, some(b, FULL * 6).map(|f| (f, f)), name);
        file(&now);
        // Without the switch the curve above stays, and the clip's own turns.
        let mut still = s.clone();
        still.strands.follow = false;
        let done = still.turned_range((a, b), Some(&[0]), &Progress::default())?;
        still.place_turned(done)?;
        assert_eq!(curve(&still, FIRST, &Param::Pan), line, "{name}");
        // Notes come back to where they were.
        let done = now.turned_range((a, b), Some(&[0]), &Progress::default())?;
        now.place_turned(done)?;
        assert_eq!(played(&now, 0, FULL * 6), played(&s, 0, FULL * 6), "{name}");
        same(
            &curve(&now, FIRST, &Param::Pan),
            &line,
            some(0, FULL * 6).map(|f| (f, f)),
            name,
        );
    }
    Ok(())
}

#[test]
fn a_curve_alone_goes_through_every_edit_of_time() -> Result<()> {
    let (a, b) = (BEAT * 3 + 7, BEAT * 9 + 1);
    let len = b - a;
    let line = wild(500, 17_000, 30);
    let far = FULL * 6;
    let on = |from: u64, to: u64| some(from, to);
    let clear = timed(&line, (a, b), Time::Clear);
    assert!(
        clear.iter().all(|p| p.at <= a + 1 || p.at + 1 >= b),
        "{clear:?}"
    );
    same(
        &clear,
        &line,
        on(0, a).chain(on(b, far)).map(|f| (f, f)),
        "around it",
    );
    let again = timed(&clear, (a, b), Time::Clear);
    assert_eq!(again.len(), clear.len(), "nothing is left to clear");
    same(&again, &clear, on(0, far).map(|f| (f, f)), "cleared twice");
    let gone = timed(&line, (a, b), Time::Delete);
    same(&gone, &line, on(0, a).map(|f| (f, f)), "before");
    same(&gone, &line, on(b, far).map(|f| (f - len, f)), "moves up");
    let wide = timed(&line, (a, b), Time::Insert);
    same(&wide, &line, on(a, far).map(|f| (f + len, f)), "moves back");
    let thrice = timed(&line, (a, b), Time::Again(3));
    for k in 0..4 {
        same(
            &thrice,
            &line,
            on(a, b).map(|f| (f + k * len, f)),
            "a round",
        );
    }
    same(
        &thrice,
        &line,
        on(b, far).map(|f| (f + 3 * len, f)),
        "after them",
    );
    let back = timed(&line, (a, b), Time::Reverse);
    same(
        &back,
        &line,
        on(a, b).map(|f| (f, a + b - 1 - f)),
        "backwards",
    );
    same(
        &back,
        &line,
        on(0, a).chain(on(b, far)).map(|f| (f, f)),
        "around it",
    );
    let twice = timed(&back, (a, b), Time::Reverse);
    same(&twice, &line, on(0, far).map(|f| (f, f)), "twice");
    let cut = timed(&line, (a, b), Time::Cut);
    assert!(
        [a, b]
            .iter()
            .all(|x| cut.iter().any(|p| p.at.abs_diff(*x) <= 1))
    );
    same(&cut, &line, on(0, far).map(|f| (f, f)), "a cut");
    // Nothing comes of nothing, and what is marked twice is done once.
    assert!(timed(&[], (a, b), Time::Reverse).is_empty());
    assert_eq!(timed(&line, (b, a), Time::Delete), line);
    let mut s = drawn()?;
    let pan = [(FIRST, Param::Pan)];
    let was = curve(&s, SECOND, &Param::Pan);
    assert!(s.time_curves((a, b), Time::Delete, &pan)?);
    assert!(!s.time_curves((a, b), Time::Delete, &[(SECOND, Param::Pan)])?);
    assert_eq!(curve(&s, SECOND, &Param::Pan), was);
    // The tempo keeps out of it, as it moves everything.
    let ends = s.points();
    assert!(!s.time_curves((a, b), Time::Reverse, &[(Owner::PROJECT, Param::Tempo)])?);
    assert_eq!(s.points(), ends);
    file(&s);
    Ok(())
}

/// Time that was repeated or turned around leaves steps: two points with one
/// frame between them. At a faster tempo both may round to the same frame.
#[test]
fn steps_stay_steps_when_the_tempo_changes() -> Result<()> {
    use crate::session::tempo::Point as Speed;
    let mut s = keys(6)?;
    let teeth: Vec<Point> = (0..6)
        .flat_map(|k| {
            let from = k * BEAT * 2;
            let up = Point::new(from, 0.2, LINE);
            [up, Point::new(from + BEAT * 2 - 1, 0.8, LINE)]
        })
        .collect();
    for p in [Param::Volume, Param::Pan] {
        auto::store(&mut s, FIRST, &p, teeth.clone())?;
    }
    clip(&mut s, 0, 0).curves = vec![Curve {
        param: Param::Gain,
        label: "Gain".into(),
        points: teeth,
    }];
    let speed = |at: u64, bpm: f64, ramp| Speed {
        at,
        bpm: bpm.into(),
        ramp,
    };
    let quarter = crate::session::tempo::QUARTER;
    for points in [
        vec![speed(0, 133.7, false)],
        vec![speed(0, 250., false)],
        vec![speed(0, 120., true), speed(quarter * 9, 187., false)],
        vec![speed(0, 97., true), speed(quarter * 5, 180., false)],
    ] {
        let mut now = s.clone();
        let moved = now.retime(&points, &s.meters())?;
        let own = |s: &Session| s.tracks[0].lane.clips[0].curves[0].points.clone();
        let lines = [
            (
                curve(&s, FIRST, &Param::Volume),
                curve(&now, FIRST, &Param::Volume),
            ),
            (
                curve(&s, FIRST, &Param::Pan),
                curve(&now, FIRST, &Param::Pan),
            ),
            (own(&s), own(&now)),
        ];
        for (n, (old, new)) in lines.iter().enumerate() {
            assert!(new.windows(2).all(|p| p[0].at < p[1].at), "{n}");
            for k in 0..6 {
                // On the way up, at the top and at the start of the next.
                for part in [0., 0.25, 0.5, 0.75, 0.98] {
                    let at = ((k as f64 + part) * 2. * BEAT as f64) as u64;
                    let to = moved.to(at);
                    let (was, is) = (auto::value(old, at), auto::value(new, to));
                    let apart = (was.unwrap() - is.unwrap()).abs();
                    // A ramp of the tempo bends the time between two points.
                    assert!(apart < 0.06, "{n} {k} {part}: {was:?} {is:?}");
                }
            }
        }
        now.check_whole()?;
    }
    Ok(())
}

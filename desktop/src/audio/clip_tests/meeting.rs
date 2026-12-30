// SPDX-License-Identifier: GPL-3.0-or-later
//! Relative curves, automation clips and event curves on a setting that comes
//! round, on a track and inside a container, and repeats of the later drums.
use super::{super::readers::near, *};
use crate::audio::automation::Layer;
use session::carried::{Change, Trace};

fn steps(all: &[(u64, f32)]) -> Vec<At> {
    let all = all.iter().map(|&(at, v)| At::new(at, v, Shape::Hold));
    all.collect()
}
/// Every kind of automation that a lane can have, one over the other: where it
/// leaves a setting that stands at `v`.
fn lay(v: f32, scale: f32, add: f32) -> f32 {
    (v * scale + 2. * add - 1.).clamp(0., 1.)
}

/// Automation stops at the ends, whatever it is made of, and so do the curves
/// that notes carry. Only a route leads past them. It starts from where all of
/// the others leave the setting.
#[test]
fn only_a_route_comes_round_whatever_automation_says() -> Result<()> {
    let half = FULL * 3 / 2;
    // The values of an automation clip in the first half of its time and in the
    // other, what scales them and what is added.
    let (low, high) = (0.25, 0.9);
    let (scale, add) = (0.8, 0.7);
    assert_eq!(lay(high, scale, add), 1., "it would go past the end");
    for inside in [false, true] {
        for carried in [0., 0.3, -0.7] {
            for (by, round) in [(0., false), (0.5, false), (0.5, true), (-0.75, true)] {
                let what = format!("inside: {inside}, carried: {carried}, {by} {round}");
                let (mut s, to) = phase(inside)?;
                auto::store(&mut s, TRACK, &to, steps(&[(0, low), (half, high)]))?;
                s.make_block(TRACK, &to, (0, FULL * 3))?;
                assert_eq!(s.blocks(TRACK, &to).len(), 1);
                let kind = |l| to.kind(Some(l));
                auto::store(&mut s, TRACK, &kind(Layer::Scale), steps(&[(0, scale)]))?;
                auto::store(&mut s, TRACK, &kind(Layer::Add), steps(&[(0, add)]))?;
                if by != 0. {
                    push(&mut s, &to, by, round)?;
                }
                if carried != 0. {
                    let t = Trace {
                        amount: carried,
                        points: steps(&[(0, 1.)]),
                        ..Trace::new(to.clone(), String::new())
                    };
                    let q = s.tracks[0].lane.sequence.as_mut().context("no notes")?;
                    for n in &mut q.notes {
                        n.expression.carry = Change::Put(t.clone()).on(Default::default())?;
                    }
                    s.tidy_phrases()?;
                }
                s.check_whole()?;
                let y = heard(&s)?;
                let mut met = [0; 2];
                // While a note sounds, and is not on its way in or out.
                for (from, end, _) in told(&s.tracks[0]) {
                    for f in (from + 2 * SOFT..end - 2 * SOFT).step_by(97) {
                        if f.abs_diff(half) < 2 * SOFT || f >= FULL * 3 {
                            continue;
                        }
                        let late = f > half;
                        let stands = lay(if late { high } else { low }, scale, add);
                        // Whatever stops at the ends is added up first.
                        let want = match round {
                            true => ((stands + carried).clamp(0., 1.) + by).rem_euclid(1.),
                            false => (stands + carried + by).clamp(0., 1.),
                        };
                        let turned = f as f32 / 48_000. + want;
                        let y = y[f as usize];
                        assert!(off(y, turned) < 2e-3, "{what}, {f}: {y} for {}", turned.fract());
                        met[usize::from(late)] += 1;
                    }
                }
                assert!(met.iter().all(|n| *n > 100), "{what}: {met:?}");
                assert!(assert_same(&s, 3, if SLOW { 9_000 } else { 60_000 }, 1)?, "{what}");
            }
        }
    }
    Ok(())
}

/// A container takes every kind of curve along with the instrument that goes
/// into it, under names of its own, and gives them back when it is opened.
#[test]
fn a_container_takes_every_kind_of_curve_and_gives_it_back() -> Result<()> {
    let mut s = clips(true)?;
    let mut all = auto::list(&s, TRACK).into_iter();
    let to = all.find(|p| matches!(p, Param::Patch { id, .. } if id == "filter.cutoff"));
    let to = to.context("no cutoff")?;
    auto::store(&mut s, TRACK, &to, steps(&[(0, 0.5), (FULL, 0.7)]))?;
    s.make_block(TRACK, &to, (FULL / 2, FULL * 2))?;
    let more = to.kind(Some(Layer::Add));
    auto::store(&mut s, TRACK, &more, steps(&[(FULL / 3, 0.6)]))?;
    let scale = to.kind(Some(Layer::Scale));
    s.with_shelf(TRACK, |f| f.open(&scale));
    let t = Trace {
        amount: 0.2,
        points: steps(&[(0, 0.8)]),
        ..Trace::new(to.clone(), String::new())
    };
    let q = s.tracks[0].lane.sequence.as_mut().context("no notes")?;
    q.notes[1].expression.carry = Change::Put(t).on(Default::default())?;
    s.tidy_phrases()?;
    let before = tests::render(&s)?;
    let mut inside = s.clone();
    inside.tracks[0].enclose(Rig::Layers)?;
    inside.check_whole()?;
    let cell = inside.tracks[0].lane.rig.as_ref().context("no chain")?.cells[0].id;
    let there = Param::Within {
        cell,
        param: Box::new(to.clone()),
    };
    assert_eq!(inside.blocks(TRACK, &there).len(), 1);
    assert_eq!(inside.blocks(TRACK, &to).len(), 0);
    let more = there.kind(Some(Layer::Add));
    assert!(matches!(more, Param::Over(..)), "what lays it over is outside");
    assert_eq!(auto::points(&inside, TRACK, &more).map(|p| p.len()), Some(1));
    let rows = &inside.shelf(TRACK).rows;
    assert!(rows.iter().any(|r| r.param == there.kind(Some(Layer::Scale))));
    let q = inside.tracks[0].sequence()?;
    assert_eq!(q.notes[1].expression.carry.traces()[0].to, there);
    near(&tests::render(&inside)?, &before, 1e-5, "in a container");
    // Saved, opened and taken out again it is what it was.
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("a.tcs");
    inside.save(&path, false)?;
    let mut out = Session::open(&path)?;
    assert_eq!(out.tracks[0].disclose()?, 0, "nothing was left behind");
    out.check_whole()?;
    for p in [&to, &to.kind(Some(Layer::Add))] {
        assert_eq!(auto::points(&out, TRACK, p), auto::points(&s, TRACK, p));
    }
    assert_eq!(out.blocks(TRACK, &to), s.blocks(TRACK, &to));
    let q = out.tracks[0].sequence()?;
    assert_eq!(q.notes[1].expression.carry.traces()[0].to, to);
    near(&tests::render(&out)?, &before, 1e-5, "out of it again");
    Ok(())
}

/// A repeat of a drum note is a stroke of its own: as loud, with other noise.
/// The same project always plays the same noise, from any place and on any
/// number of threads, also where chance leaves strokes out.
#[test]
fn repeats_of_later_drums_have_noise_of_their_own() -> Result<()> {
    let mut noisy = 0;
    let kits = factory(Sort::Drum).into_iter().filter(|p| p.alone() >= percussion::EARLY);
    for (n, p) in kits.enumerate() {
        let name = p.name.clone();
        let mut s = plain(true)?;
        let q = s.tracks[0].lane.sequence.as_mut().context("no notes")?;
        q.fx = Default::default();
        q.play_with(p);
        q.notes.truncate(1);
        q.notes[0].key = 60;
        q.notes[0].len = 4 * PPQ;
        q.notes[0].ops.repeats = 4;
        s.check_whole()?;
        let out = tests::render(&s)?;
        assert!(out == tests::render(&s)?, "{name}");
        let from = told(&s.tracks[0])[0].0 as usize * 2;
        let long = BEAT as usize * 2;
        let part = |k: usize| &out[from + k * long..][..long / 2];
        let loud = |x: &[f32]| x.iter().map(|x| x * x).sum::<f32>().sqrt();
        let (a, b) = (part(1), part(2));
        assert!(loud(a) > 0.01, "{name} is silent");
        let ratio = loud(a) / loud(b);
        assert!((0.5..2.).contains(&ratio), "{name}: {ratio}");
        let apart: Vec<f32> = a.iter().zip(b).map(|(a, b)| a - b).collect();
        noisy += usize::from(loud(&apart) > 0.05 * loud(a));
        // With chance and a condition, on any number of threads.
        let q = s.tracks[0].lane.sequence.as_mut().context("no notes")?;
        (q.notes[0].ops.chance, q.notes[0].ops.ramp) = (60, -40);
        if n % 3 == 0 {
            assert_same(&s, n as u64, if SLOW { 9_000 } else { 60_000 }, 1)?;
        }
    }
    assert!(noisy > 3, "{noisy}");
    Ok(())
}

/// Automation goes along with a clip that is moved or copied, whatever it is
/// made of and also for a setting inside a container: the curve, what adds to
/// it, and the automation clips of a newer setting.
#[test]
fn every_kind_of_automation_moves_with_the_clip_below_it() -> Result<()> {
    let (mut s, to) = phase(true)?;
    let add = to.kind(Some(Layer::Add));
    auto::store(&mut s, TRACK, &to, steps(&[(0, 0.2), (FULL, 0.7)]))?;
    s.make_block(TRACK, &to, (FULL / 2, FULL * 3 / 2))?;
    auto::store(&mut s, TRACK, &add, steps(&[(0, 0.5), (FULL / 2, 0.6), (FULL, 0.5)]))?;
    s.make_block(TRACK, &add, (FULL / 2, FULL))?;
    let v = |s: &Session, p: &Param, at: u64| {
        let all = auto::points(s, TRACK, p).unwrap_or_default();
        auto::value(&all, at).unwrap_or(-1.)
    };
    let (from, len, to_there) = (FULL / 2, FULL, FULL * 4);
    // The rule of a lane counts wherever curves are carried.
    s.strands.follow = true;
    let was = s.clone();
    s.carry_curves(&[session::lanes::Went {
        owner: Owner::Track(0),
        from,
        to: from + len,
        now: Some((Owner::Track(0), to_there)),
        copy: true,
    }])?;
    s.check_whole()?;
    for p in [&to, &add] {
        assert_eq!(s.blocks(TRACK, p).len(), 2, "{p:?}");
        for k in 0..16 {
            let at = k * len / 16 + 40;
            let (a, b) = (v(&s, p, to_there + at), v(&was, p, from + at));
            assert!((a - b).abs() < 1e-4, "{p:?} at {k}: {a} {b}");
            assert_eq!(v(&s, p, from + at), b, "it stays below what was copied");
        }
    }
    Ok(())
}

/// The modules of the newest patches play under notes that repeat, that are
/// only likely, and that wait for a pass of their loop. Each repeat is a note of
/// its own to them, and all of it is the same on any number of threads.
#[test]
fn newer_modules_play_notes_with_operators() -> Result<()> {
    let kinds = Module::ALL.iter().filter(|k| {
        matches!(
            k,
            Module::Tuner
                | Module::ScaleSteps
                | Module::RootKey
                | Module::ToggleIn
                | Module::ToggleOut
                | Module::SharedPhase
                | Module::Sixteen
        )
    });
    let mut done = 0;
    for (n, kind) in kinds.enumerate() {
        let mut s = plain(true)?;
        let q = s.tracks[0].lane.sequence.as_mut().context("no notes")?;
        q.notes.truncate(3);
        for (k, note) in q.notes.iter_mut().enumerate() {
            note.len = 2 * PPQ;
            note.ops.repeats = 2 + k as u8;
            note.ops.chance = [100, 70, 100][k];
            note.ops.occurrence = [session::notefx::Occurrence::Always, session::notefx::Occurrence::Always, session::notefx::Occurrence::First][k];
        }
        let mut p = Patch { enabled: true, ..Patch::default() };
        for k in [kind, &Module::Sine, &Module::Adsr, &Module::Vca, &Module::Output] {
            p.add(Node::new(*k))?;
        }
        let wire = |from, to, input, amount| Cable { from, output: 0, to, input, amount };
        // What the module gives bends the sound, and the notes open it.
        for c in [wire(0, 1, 0, 0.1), wire(1, 3, 0, 1.), wire(2, 3, 1, 1.), wire(3, 4, 0, 1.)] {
            p.connect(c)?;
        }
        s.tracks[0].lane.modular = p;
        s.check_whole()?;
        let out = tests::render(&s)?;
        assert!(out.iter().all(|x| x.is_finite() && x.abs() < 8.), "{kind:?}");
        assert!(out.iter().any(|x| x.abs() > 1e-3), "{kind:?} is silent");
        let mut once = s.clone();
        let q = once.tracks[0].lane.sequence.as_mut().context("no notes")?;
        q.notes.iter_mut().for_each(|n| n.ops = Default::default());
        once.tidy_phrases()?;
        assert!(tests::render(&once)? != out, "{kind:?} does not hear the repeats");
        assert_same(&s, n as u64, if SLOW { 9_000 } else { 60_000 }, 1)?;
        done += 1;
    }
    assert_eq!(done, 7);
    Ok(())
}

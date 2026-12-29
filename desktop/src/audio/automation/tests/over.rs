// SPDX-License-Identifier: GPL-3.0-or-later
//! Curves that move or scale the value of another one, on every frame.
use super::*;
use crate::audio::automation::relative::{takes, Mix, Sum};
use crate::{
    audio::{
        device_tests::allocations,
        modulation::{self, assign, Kind, Modulator},
        performance::Command,
        pool::Pool,
    },
    session::{launcher::Quantum, Clip},
};
use std::sync::mpsc;

fn add(p: Param) -> Param {
    p.kind(Some(Layer::Add))
}
fn scale(p: Param) -> Param {
    p.kind(Some(Layer::Scale))
}
/// The rule, written down a second time.
fn lay(v: f32, scale: f32, add: f32) -> f32 {
    (v * scale + 2. * add - 1.).clamp(0., 1.)
}
/// The value of the first track's gain or fader is what is heard.
fn heard(s: &Session) -> Result<Vec<f32>> {
    Ok(left(&render(s)?))
}
#[track_caller]
fn check(out: &[f32], want: impl Fn(u64) -> f32) {
    for (i, y) in out.iter().enumerate() {
        let want = want(i as u64);
        assert!((y - want).abs() < 1e-5, "frame {i}: {y} for {want}");
    }
}
fn base() -> Vec<Point> {
    pts(&[
        (0, 0.2, LINE),
        (4_000, 0.6, Shape::Curve(0.4)),
        (5_000, 0.3, LINE),
    ])
}
fn up() -> Vec<Point> {
    pts(&[(0, 0.5, LINE), (1_500, 0.65, LINE), (4_500, 0.3, LINE)])
}
fn down() -> Vec<Point> {
    pts(&[
        (300, 1., LINE),
        (2_500, 0.25, Shape::Curve(-0.6)),
        (5_900, 0.9, LINE),
    ])
}

#[test]
fn every_mix_of_curves_has_its_value_on_every_frame() -> Result<()> {
    for of in [Param::Volume, Param::Gain] {
        let at = |p: &[Point], f| value(p, f).unwrap();
        for which in 0..8 {
            let [own, more, less] = [1, 2, 4].map(|bit| which & bit != 0);
            let mut s = steady(LEN)?;
            // Without a curve the knob counts. The envelope's is at unity.
            let knob = if of == Param::Volume { 0.35 } else { 0.5 };
            s.tracks[0].lane.volume = if of == Param::Volume { 0.7 } else { 1. };
            if own {
                store(&mut s, TRACK, &of, base())?;
            }
            if more {
                store(&mut s, TRACK, &add(of.clone()), up())?;
            }
            if less {
                store(&mut s, TRACK, &scale(of.clone()), down())?;
            }
            let want = |f| {
                let v = if own { at(&base(), f) } else { knob };
                let by = if less { at(&down(), f) } else { 1. };
                lay(v, by, if more { at(&up(), f) } else { 0.5 })
            };
            check(&heard(&s)?, want);
            // Modulation comes after all of it.
            let mut moved = s.clone();
            let m = Modulator::new(Kind::Macro, modulation::Home::Track).with(&[("Value", 1.)]);
            let id = modulation::all_mut(&mut moved, TRACK).unwrap().add(m)?;
            assign(&mut moved, TRACK, id, 0, &of, 0.2)?;
            check(&heard(&moved)?, |f| (want(f) + 0.2).clamp(0., 1.));
        }
    }
    Ok(())
}
/// The middle of a range that goes both ways is what scaling leads to.
#[test]
fn scaling_leads_to_the_zero_of_a_setting() -> Result<()> {
    let s = rich()?;
    let zero = |p: &Param| relative::mix(&s, TRACK, p).unwrap().zero();
    assert_eq!([&Param::Pan, &Param::Balance].map(zero), [0.5; 2]);
    assert_eq!(
        [&Param::Gain, &Param::Volume, &Param::Room].map(zero),
        [0.; 3]
    );
    let mut s = steady(LEN)?;
    store(&mut s, TRACK, &Param::Pan, pts(&[(0, 1., LINE)]))?;
    store(&mut s, TRACK, &scale(Param::Pan), pts(&[(0, 0.25, LINE)]))?;
    check(&heard(&s)?, |_| 0.5 * 0.75);
    Ok(())
}
#[test]
fn settings_with_few_steps_move_by_whole_ones() -> Result<()> {
    let mut s = steady(LEN)?;
    let mute = Param::Mute;
    assert!(relative::refusal(&s, TRACK, Layer::Scale, &mute).is_some());
    assert_eq!(relative::refusal(&s, TRACK, Layer::Add, &mute), None);
    let over = info(&s, TRACK, &add(mute.clone())).unwrap();
    assert_eq!(over.scale.steps(), 2);
    let said = [0., 0.5, 1.].map(|v| over.scale.show(v));
    assert_eq!(said, ["-1 step", "No change", "+1 step"]);
    store(
        &mut s,
        TRACK,
        &add(mute.clone()),
        pts(&[(0, 0.5, HOLD), (1_000, 1., HOLD), (3_000, 0.5, HOLD)]),
    )?;
    let out = heard(&s)?;
    assert!(out[900] == 0.5 && out[2_500] == 0. && out[5_000] == 0.5);
    // One down from muted is heard again.
    store(&mut s, TRACK, &mute, pts(&[(0, 1., HOLD)]))?;
    store(
        &mut s,
        TRACK,
        &add(mute),
        pts(&[(0, 0.5, HOLD), (2_000, 0., HOLD)]),
    )?;
    let out = heard(&s)?;
    assert!(out[1_000] == 0. && out[4_000] == 0.5);
    // Steps add up in whole numbers.
    let mix = Mix::of(&Scale::Own(Range {
        min: 0.,
        max: 8.,
        taper: Taper::Lin,
        unit: Unit::Whole,
        steps: 8,
    }));
    let mut sum = Sum::NONE;
    mix.join(&mut sum, Layer::Add, 0.5 + 2.4 / 16.);
    mix.join(&mut sum, Layer::Add, 0.5 + 1.4 / 16.);
    mix.join(&mut sum, Layer::Scale, 0.1);
    assert_eq!(mix.lay(0.26, sum), 5. / 8.);
    // Many steps are as good as none.
    let mix = Mix::of(&CONTROL);
    assert!(!mix.stepped());
    Ok(())
}
#[test]
fn the_tempo_and_single_voices_have_one_curve_only() -> Result<()> {
    let mut s = rich()?;
    for layer in Layer::ALL {
        for (owner, p) in [
            (Owner::PROJECT, Param::Tempo),
            (Owner::Track(1), Param::Voice(Place::Tune)),
            (TRACK, add(Param::Volume)),
        ] {
            let over = Param::Over(layer, Box::new(p.clone()));
            assert!(info(&s, owner, &over).is_none(), "{over:?}");
            assert!(relative::refusal(&s, owner, layer, &p).is_some());
            assert!(store(&mut s, owner, &over, up()).is_err());
        }
    }
    // Nor does a file get by with them.
    let odd = Param::Over(Layer::Add, Box::new(add(Param::Volume)));
    for param in [odd, Param::Over(Layer::Add, Box::new(Param::Tempo))] {
        assert!(!valid(&[Curve {
            param,
            label: String::new(),
            points: vec![]
        }]));
    }
    // Modulators stay with the setting itself.
    assert!(modulation::refusal(&s, TRACK, &add(Param::Volume)).is_some());
    Ok(())
}

/// Curves of all kinds on nearly everything.
fn over(mut s: Session) -> Result<Session> {
    for (n, owner) in owners(&s).into_iter().enumerate() {
        for (i, param) in list(&s, owner).into_iter().enumerate() {
            if param == Param::Mute || param == Param::Tempo {
                continue;
            }
            for (k, layer) in Layer::ALL.into_iter().enumerate() {
                if (i + n + k) % 4 != 0 || !takes(&s, owner, layer, &param) {
                    continue;
                }
                let points = (0..6).map(|j| {
                    let v = ((i + 3 * j as usize + n) % 7) as f32 / 6.;
                    let v = match layer {
                        Layer::Add => 0.35 + 0.3 * v,
                        Layer::Scale => 0.5 + 0.5 * v,
                    };
                    let shape = [LINE, HOLD, Shape::Curve(0.3)][(i + j as usize) % 3];
                    Point::new(i as u64 * 7 + j * 911, v, shape)
                });
                let points = points.collect();
                store(&mut s, owner, &param.kind(Some(layer)), points)?;
            }
        }
    }
    Ok(s)
}

#[test]
fn relative_curves_play_live_as_they_are_exported_on_any_number_of_threads() -> Result<()> {
    let plain = busy()?;
    let s = over(plain.clone())?;
    let dir = tempdir()?;
    let path = dir.path().join("over.tcs");
    s.save(&path, false)?;
    assert_eq!(&std::fs::read(&path)?[..8], b"TCSTUD04");
    let open = Session::open(&path)?;
    for owner in owners(&s) {
        assert!(curves(&s, owner).iter().eq(curves(&open, owner).iter()));
    }
    let again = dir.path().join("again.tcs");
    open.save(&again, false)?;
    assert!(std::fs::read(&path)? == std::fs::read(&again)?);
    let mix = render(&open)?;
    assert!(mix.iter().all(|x| x.is_finite()));
    assert!(apart(&mix, &render(&plain)?) > 0.02);
    for threads in [1, 2, 3, 4, 8] {
        let mut g = Graph::new(&s, 0, false)?;
        g.pool = Pool::offline(threads);
        let mut out = [[0.; 2]; BLOCK];
        let mut all = vec![];
        while all.len() < mix.len() {
            let n = g.block(&mut out)?;
            all.extend_from_slice(out[..n].as_flattened());
        }
        assert!(all == mix, "{threads} threads");
    }
    let (mut p, mut speaker) = Playback::prepare(&s, 0, false, RATE, 0)?;
    let live = listen(&p, &mut speaker, usize::MAX);
    p.stop()?;
    let limited: Vec<_> = mix.iter().map(|x| x.clamp(-1., 1.)).collect();
    same(live.as_flattened(), &limited);
    let file = dir.path().join("mix.wav");
    export(&s, &file)?;
    same(&wav(&file)?, &mix);
    // Switched off, they are not there.
    let mut off = s.clone();
    for owner in owners(&s) {
        let all: Vec<_> = curves(&s, owner).iter().map(|c| c.param.clone()).collect();
        let all = all.into_iter().filter(|p| p.layer().is_some()).collect();
        off.with_shelf(owner, |l| l.off = all);
    }
    // Settings that were not moved at all before still have a line.
    let d = apart(&render(&off)?, &render(&plain)?);
    assert!(d < 2e-3, "{d}");
    Ok(())
}
#[test]
fn curves_that_change_nothing_change_no_sample() -> Result<()> {
    let plain = busy()?;
    let mut s = plain.clone();
    for owner in owners(&s) {
        for param in list(&s, owner) {
            for layer in Layer::ALL {
                if takes(&s, owner, layer, &param) {
                    let flat = pts(&[(700, layer.neutral(), LINE)]);
                    store(&mut s, owner, &param.kind(Some(layer)), flat)?;
                }
            }
        }
    }
    // The settings of an instrument that only have such a curve are played,
    // not rendered ahead, and so is that of notes.
    let (a, b) = (render(&s)?, render(&plain)?);
    assert!(apart(&a, &b) < 2e-3, "{}", apart(&a, &b));
    // For a plain track there is no difference at all.
    let mut plain = steady(LEN)?;
    store(&mut plain, TRACK, &Param::Volume, base())?;
    let mut s = plain.clone();
    for p in [Param::Volume, Param::Balance, Param::Gain, Param::Pan] {
        store(&mut s, TRACK, &add(p.clone()), pts(&[(9, 0.5, LINE)]))?;
        store(&mut s, TRACK, &scale(p), pts(&[(9, 1., LINE)]))?;
    }
    assert!(render(&s)? == render(&plain)?);
    Ok(())
}
#[test]
fn a_clips_curve_of_each_kind_works_with_those_of_the_track() -> Result<()> {
    let mut s = steady(LEN)?;
    let part = |start, offset, len| Clip {
        start,
        offset,
        len,
        ..Default::default()
    };
    s.tracks[0].lane.clips = vec![
        part(0, 0, 2_000),
        part(2_000, 0, 2_000),
        part(4_000, 0, 2_000),
    ];
    let of = Param::Gain;
    store(
        &mut s,
        TRACK,
        &of,
        pts(&[(0, 0.6, LINE), (6_000, 0.3, LINE)]),
    )?;
    store(&mut s, TRACK, &add(of.clone()), pts(&[(0, 0.55, LINE)]))?;
    store(&mut s, TRACK, &scale(of.clone()), pts(&[(0, 0.8, LINE)]))?;
    let track = |f: u64| 0.6 - 0.3 * f as f32 / 6_000.;
    let at = Owner::Clip(0, 1);
    // Away from the crossing at either end.
    let test = |s: &Session, want: &dyn Fn(u64) -> f32| -> Result<()> {
        let out = heard(s)?;
        for f in (0..2_000).chain(2_064..4_000).chain(4_064..6_000) {
            let inside = (2_000..4_000).contains(&f);
            let want = if inside {
                want(f)
            } else {
                lay(track(f), 0.8, 0.55)
            };
            let x = out[f as usize];
            assert!((x - want).abs() < 1e-5, "frame {f}: {x} for {want}");
        }
        assert!(step(&out) < 0.8 / SOFT as f32);
        Ok(())
    };
    let ramp = |a: f32, b: f32| pts(&[(2_000, a, LINE), (3_999, b, LINE)]);
    let on = |a: f32, b: f32, f: u64| a + (b - a) * (f - 2_000) as f32 / 1_999.;
    let mut one = s.clone();
    store(&mut one, at, &of, ramp(0.1, 0.4))?;
    test(&one, &|f| lay(on(0.1, 0.4, f), 0.8, 0.55))?;
    let mut two = s.clone();
    store(&mut two, at, &add(of.clone()), ramp(0.6, 0.45))?;
    test(&two, &|f| {
        (track(f) * 0.8 + 0.1 + 2. * on(0.6, 0.45, f) - 1.).clamp(0., 1.)
    })?;
    let mut three = s.clone();
    store(&mut three, at, &scale(of.clone()), ramp(0.9, 0.2))?;
    test(&three, &|f| lay(track(f), 0.8 * on(0.9, 0.2, f), 0.55))?;
    // All of them at once, and through a file.
    let mut all = one;
    store(&mut all, at, &add(of.clone()), ramp(0.6, 0.45))?;
    store(&mut all, at, &scale(of.clone()), ramp(0.9, 0.2))?;
    let want = |f| {
        let v = on(0.1, 0.4, f) * 0.8 * on(0.9, 0.2, f);
        (v + 0.1 + 2. * on(0.6, 0.45, f) - 1.).clamp(0., 1.)
    };
    test(&all, &want)?;
    let dir = tempdir()?;
    let path = dir.path().join("clips.tcs");
    all.save(&path, false)?;
    assert!(render(&Session::open(&path)?)? == render(&all)?);
    // Where two clips lie over each other, the later one has the word, for each
    // kind of curve apart. So does the next one on the lane.
    let c = &mut all.tracks[0].lane.clips;
    c[2].start = 3_000;
    let flat = |v| {
        vec![Curve {
            param: add(Param::Gain),
            label: String::new(),
            points: pts(&[(0, v, LINE)]),
        }]
    };
    c[2].curves = flat(0.45);
    let p = laid(&all, 0, &add(of.clone())).unwrap();
    assert!((value(&p, 2_900).unwrap() - on(0.6, 0.45, 2_900)).abs() < 1e-6);
    assert_eq!(value(&p, 3_100), Some(0.45));
    let p = laid(&all, 0, &scale(of)).unwrap();
    assert!((value(&p, 3_500).unwrap() - on(0.9, 0.2, 3_500)).abs() < 1e-6);
    assert_eq!(value(&p, 4_500), Some(1.));
    Ok(())
}
#[test]
fn a_launched_clip_with_a_relative_curve_gives_the_value_back_when_it_stops() -> Result<()> {
    let mut s = steady(200_000)?;
    let of = Param::Gain;
    store(
        &mut s,
        TRACK,
        &of,
        pts(&[(0, 0.4, LINE), (200_000, 0.6, LINE)]),
    )?;
    let track = |f: u64| 0.4 + 0.2 * f as f32 / 200_000.;
    let mut c = s.tracks[0].lane.clips[0].clone();
    c.curves = vec![
        Curve {
            param: add(of.clone()),
            label: String::new(),
            points: pts(&[(0, 0.6, LINE)]),
        },
        Curve {
            param: scale(of),
            label: String::new(),
            points: pts(&[(0, 0.5, LINE)]),
        },
    ];
    s.tracks[0].lane.slots = Some(vec![Some(c)]);
    s.set_launch_quantum(Quantum::Off);
    let (tx, _rx) = mpsc::channel();
    let mut g = Graph::new(&s, 0, false)?;
    g.open_with(None, &tx);
    let mut at = 0;
    let mut run = |g: &mut Graph, want: &dyn Fn(u64) -> f32| -> Result<()> {
        let mut out = [[0.; 2]; BLOCK];
        for block in 0..12 {
            let n = g.block(&mut out)?;
            for (i, f) in out[..n].iter().enumerate() {
                let want = want(at + i as u64);
                // The clip itself needs a moment to come and go.
                let near = (f[0] - want).abs() < 1e-5;
                assert!(near || block < 2, "{at} + {i}: {} for {want}", f[0]);
            }
            at += n as u64;
        }
        Ok(())
    };
    run(&mut g, &track)?;
    g.command(Command::Launch(Some(0), Some(0)), &tx);
    run(&mut g, &|f| track(f) * 0.5 + 0.2)?;
    g.command(Command::Return(Some(0)), &tx);
    run(&mut g, &track)?;
    Ok(())
}
#[test]
fn hands_new_points_and_new_graphs_reach_a_relative_curve() -> Result<()> {
    let mut s = steady(400_000)?;
    let of = Param::Volume;
    let over = add(of.clone());
    store(&mut s, TRACK, &of, pts(&[(0, 0.4, LINE)]))?;
    store(&mut s, TRACK, &over, vec![])?;
    let (mut p, mut speaker) = Playback::prepare(&s, 0, false, RATE, 0)?;
    let mut all = vec![];
    let mut hear = |p: &Playback, want: f32| {
        let got = listen(p, &mut speaker, 20_000);
        let end = got[19_999][0];
        assert!((end - want).abs() < 1e-5, "{end} for {want}");
        all.extend(got.iter().map(|f| f[0]));
    };
    hear(&p, 0.4);
    p.touch(TRACK, &over, Some(0.6));
    hear(&p, 0.6);
    store(&mut s, TRACK, &over, pts(&[(0, 0.45, LINE)]))?;
    p.curve(&s, TRACK, &over);
    p.touch(TRACK, &over, None);
    hear(&p, 0.3);
    // The hand on the setting moves what the other curves go around.
    p.touch(TRACK, &of, Some(0.7));
    hear(&p, 0.6);
    p.touch(TRACK, &of, None);
    hear(&p, 0.3);
    // What comes or goes with a new graph does so without a click.
    store(&mut s, TRACK, &scale(of.clone()), pts(&[(0, 0.5, LINE)]))?;
    assert!(p.replace_graph(&s, false)?);
    hear(&p, 0.1);
    remove(&mut s, TRACK, &over);
    assert!(p.replace_graph(&s, false)?);
    hear(&p, 0.2);
    remove(&mut s, TRACK, &scale(of));
    assert!(p.replace_graph(&s, false)?);
    hear(&p, 0.4);
    // One that is not listened to is not there.
    drop(speaker);
    p.stop()?;
    let worst = step(&all);
    assert!(worst < 1. / 300., "{worst}");
    Ok(())
}
#[test]
fn relative_curves_never_allocate() -> Result<()> {
    let s = over(busy()?)?;
    let mut g = Graph::new(&s, 0, true)?;
    let mut out = [[0.; 2]; BLOCK];
    for _ in 0..30 {
        g.block(&mut out)?;
    }
    for _ in 0..60 {
        let mut result = Ok(0);
        let count = allocations(|| result = g.block(&mut out));
        assert_eq!(result?, BLOCK);
        assert_eq!(count, 0);
    }
    Ok(())
}
/// One curve in the place of many is heard the same, and says little where
/// little moves.
#[test]
fn flattened_curves_sound_as_before() -> Result<()> {
    let steps = pts(&[(0, 0.9, HOLD), (2_200, 0.4, HOLD), (4_100, 0.7, HOLD)]);
    let swing = pts(&[(0, 0.8, Shape::smooth(0.5)), (5_000, 0.35, LINE)]);
    let mut most = 0f32;
    for own in [vec![], base(), steps.clone(), swing.clone()] {
        for more in [vec![], up(), steps.clone()] {
            for less in [vec![], down(), steps.clone(), swing.clone()] {
                for clip in [false, true] {
                    let mut s = steady(LEN)?;
                    s.tracks[0].lane.pan = 0.;
                    let c = &mut s.tracks[0].lane.clips;
                    let mut late = c[0].slice(2_000, 5_500).unwrap();
                    late.start = 2_000;
                    c[0].len = 2_000;
                    c.push(late);
                    for (p, points) in [
                        (None, &own),
                        (Some(Layer::Add), &more),
                        (Some(Layer::Scale), &less),
                    ] {
                        store(&mut s, TRACK, &Param::Gain.kind(p), points.clone())?;
                        if clip && !points.is_empty() {
                            let mut inner = points.clone();
                            inner.iter_mut().for_each(|p| p.value = 1. - p.value);
                            store(&mut s, Owner::Clip(0, 1), &Param::Gain.kind(p), inner)?;
                        }
                    }
                    let before = heard(&s)?;
                    let had = s.clone();
                    let any = !(more.is_empty() && less.is_empty());
                    assert_eq!(s.flatten(TRACK, &Param::Gain)?, any);
                    let after = heard(&s)?;
                    for (i, (a, b)) in before.iter().zip(&after).enumerate() {
                        if (a - b).abs() > most.max(1e-5) {
                            println!("{i}: {a} {b} {own:?} {more:?} {less:?} {clip}");
                        }
                        most = most.max((a - b).abs());
                    }
                    assert!(!s.layered_for_tests());
                    // For other programs the whole project is like that.
                    if any {
                        assert_eq!(heard(&had.flattened().unwrap())?, after);
                    }
                }
            }
        }
    }
    assert!(most < 1e-5, "{most}");
    // A bent way that is only moved up stays one bent way.
    let mut s = steady(LEN)?;
    store(&mut s, TRACK, &Param::Volume, base())?;
    let up = pts(&[(0, 0.6, LINE)]);
    store(&mut s, TRACK, &add(Param::Volume), up)?;
    s.flatten(TRACK, &Param::Volume)?;
    let now = points(&s, TRACK, &Param::Volume).unwrap();
    let shapes: Vec<_> = now.iter().map(|p| (p.at, p.shape)).collect();
    let old: Vec<_> = base().iter().map(|p| (p.at, p.shape)).collect();
    assert_eq!(shapes, old);
    assert!((now[1].value - 0.8).abs() < 1e-6);
    // What is off is not lost by it.
    store(&mut s, TRACK, &add(Param::Volume), base())?;
    s.tracks[0].lane.strands.off.push(add(Param::Volume));
    assert!(s.flatten(TRACK, &Param::Volume).is_err());
    Ok(())
}
/// Steps come where they came.
#[test]
fn flattened_steps_are_the_same_steps() -> Result<()> {
    let mut s = steady(LEN)?;
    store(
        &mut s,
        TRACK,
        &Param::Mute,
        pts(&[(0, 0., HOLD), (3_000, 1., HOLD)]),
    )?;
    let more = pts(&[(0, 0.5, LINE), (2_000, 1., LINE), (5_000, 0., LINE)]);
    store(&mut s, TRACK, &add(Param::Mute), more)?;
    let before = heard(&s)?;
    assert!(before.contains(&0.) && before.contains(&0.5));
    s.flatten(TRACK, &Param::Mute)?;
    assert_eq!(heard(&s)?, before);
    let steps = points(&s, TRACK, &Param::Mute).unwrap();
    assert!(steps.len() < 16, "{steps:?}");
    Ok(())
}
/// A curve that is split into a flat one and an offset is heard the same.
#[test]
fn curves_made_relative_sound_as_before() -> Result<()> {
    let steps = pts(&[(0, 0.9, HOLD), (2_200, 0.4, HOLD), (4_100, 0.7, HOLD)]);
    for of in [Param::Volume, Param::Gain, Param::Pan] {
        for own in [base(), steps.clone()] {
            let mut s = steady(LEN)?;
            store(&mut s, TRACK, &of, own)?;
            let before = heard(&s)?;
            s.make_relative(TRACK, &of)?;
            assert_eq!(points(&s, TRACK, &of).unwrap().len(), 1);
            let most = heard(&s)?
                .iter()
                .zip(&before)
                .fold(0f32, |m, (a, b)| m.max((a - b).abs()));
            assert!(most < 1e-6, "{of:?}: {most}");
            // It is refused where it would change something.
            assert!(s.make_relative(TRACK, &of).is_err());
        }
    }
    let mut s = steady(LEN)?;
    let mute = pts(&[(0, 0., HOLD), (3_000, 1., HOLD)]);
    store(&mut s, TRACK, &Param::Mute, mute)?;
    let before = heard(&s)?;
    s.make_relative(TRACK, &Param::Mute)?;
    assert_eq!(heard(&s)?, before);
    let mut s = steady(LEN)?;
    store(&mut s, TRACK, &Param::Gain, base())?;
    store(&mut s, Owner::Clip(0, 0), &Param::Gain, base())?;
    assert!(s.make_relative(TRACK, &Param::Gain).is_err());
    Ok(())
}

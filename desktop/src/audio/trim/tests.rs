// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::{
    audio::{
        automation::{Curve, Layer, Point, Shape},
        cue_tests::{hear, listen},
        device_tests::allocations,
        graph_tests::assert_same,
        pool::Pool,
        routing::{Output, Send},
        sound::{Kind, Module},
        tests::render,
        Graph,
    },
    session::{self, bounce, folders::Row, Session},
};
use anyhow::Result;

#[path = "inside_tests.rs"]
mod inside_tests;

/// The same value in every frame, on the right half of it upside down.
fn track(frames: u64, x: f32) -> Result<session::Track> {
    let mut t = session::create("Source".into(), |w| {
        for _ in 0..frames {
            w.write_sample(x)?;
            w.write_sample(-x / 2.)?;
        }
        Ok(())
    })?;
    (t.lane.volume, t.lane.pan) = (1., 0.);
    Ok(t)
}
/// Two drums, a bass, and one without a type.
fn song(frames: u64) -> Result<Session> {
    let mut s = Session {
        master: 1.,
        ..Session::default()
    };
    for x in [0.5, 0.25, 0.125, 0.0625] {
        s.tracks.push(track(frames, x)?);
    }
    s.set_type(Row::Track(0), Some(Type::Drums));
    s.set_type(Row::Track(1), Some(Type::Drums));
    s.set_type(Row::Track(2), Some(Type::Bass));
    Ok(s)
}
fn trim(s: &mut Session, of: Type, gain: f32) {
    *s.routing.master.trims.gain_mut(&of) = gain;
}
fn curve(param: Param, points: &[(u64, f32, Shape)]) -> Curve {
    Curve {
        param,
        label: String::new(),
        points: points.iter().map(|p| Point::new(p.0, p.1, p.2)).collect(),
    }
}
fn left(all: &[f32]) -> Vec<f32> {
    all.iter().step_by(2).copied().collect()
}
#[track_caller]
fn near(a: &[f32], want: impl Fn(usize) -> f32, most: f32) {
    for (n, x) in a.iter().enumerate() {
        assert!(
            (x - want(n)).abs() <= most,
            "frame {n}: {x} for {}",
            want(n)
        );
    }
}

#[test]
fn a_type_alone_changes_nothing_and_a_trim_turns_down_its_members_once() -> Result<()> {
    let mut s = song(4_000)?;
    let mut bare = s.clone();
    for i in 0..4 {
        bare.set_type(Row::Track(i), None);
    }
    assert!(!bare.typed() && s.typed());
    assert_eq!(render(&s)?, render(&bare)?);
    trim(&mut s, Type::Drums, 0.5);
    let want = 0.75 * 0.5 + 0.125 + 0.0625;
    near(&left(&render(&s)?), |_| want, 1e-7);
    // A bus of the type that the drums play into is not turned down again, and
    // one that only others play into is.
    let bus = s.routing.add("Kit")?;
    s.set_bus_type(bus, Some(Type::Drums))?;
    s.tracks[0].lane.routing.output = Output::Bus(bus);
    near(&left(&render(&s)?), |_| want, 1e-7);
    s.tracks[0].lane.routing.output = Output::Master;
    s.tracks[2].lane.routing.output = Output::Bus(bus);
    near(&left(&render(&s)?), |_| want - 0.0625, 1e-7);
    // Behind the fader: such a send has the trim, and an early one has not.
    let room = s.routing.add("Room")?;
    for (pre, more) in [(false, 0.25), (true, 0.5)] {
        s.tracks[0].lane.routing.sends = vec![Send {
            bus: room,
            level: 1.,
            pre,
        }];
        near(&left(&render(&s)?), |_| want - 0.0625 + more, 1e-7);
    }
    Ok(())
}
#[test]
fn a_trim_and_the_curve_of_a_member_multiply_at_every_frame() -> Result<()> {
    let frames = 40_000;
    let mut s = song(frames)?;
    s.tracks[0].lane.curves = vec![curve(
        Param::Volume,
        &[
            (0, 0.5, Shape::Linear),
            (10_000, 0.25, Shape::Linear),
            (30_000, 0.5, Shape::Hold),
        ],
    )];
    let own = left(&render(&s)?);
    let alone = |i: usize| -> Result<Vec<f32>> {
        let mut one = s.clone();
        for (k, t) in one.tracks.iter_mut().enumerate() {
            t.lane.mute = k != i;
        }
        Ok(left(&render(&one)?))
    };
    let (kick, hat) = (alone(0)?, alone(1)?);
    assert!((kick[10_000] - 0.25).abs() < 1e-3);
    // From 0 dB down to a quarter and back in one step.
    let plain = s.clone();
    s.routing.master.curves = vec![curve(
        Param::Trim(Type::Drums),
        &[
            (5_000, 0.5, Shape::Linear),
            (15_000, 0.125, Shape::Hold),
            (20_000, 0.5, Shape::Hold),
        ],
    )];
    let gain = |n: usize| match n {
        5_000..15_000 => 1. - 0.75 * (n - 5_000) as f32 / 10_000.,
        15_000..20_000 => 0.25,
        _ => 1.,
    };
    let now = left(&render(&s)?);
    // Jumps take a moment, as those of all curves do.
    let still = |n: usize| !(20_000..20_600).contains(&n);
    for n in (0..frames as usize).filter(|n| still(*n)) {
        let want = own[n] + (kick[n] + hat[n]) * (gain(n) - 1.);
        assert!(
            (now[n] - want).abs() < 2e-5,
            "frame {n}: {} for {want}",
            now[n]
        );
    }
    assert_eq!(now[..5_000], own[..5_000]);
    // Neither writes to the other.
    let volumes = |s: &Session| -> Vec<_> {
        let lanes = s.tracks.iter().map(|t| &t.lane);
        lanes.map(|l| (l.volume, l.curves.clone())).collect()
    };
    assert!(volumes(&s) == volumes(&plain));
    assert_eq!(s.routing.master.trims, plain.routing.master.trims);
    Ok(())
}
/// A curve that takes a trim towards zero does so for all members, with a curve
/// of the trim itself below it and without one.
#[test]
fn a_curve_that_scales_a_trim_does_so_for_all_members() -> Result<()> {
    let frames = 30_000;
    let mut s = song(frames)?;
    let scale = Param::Trim(Type::Drums).kind(Some(Layer::Scale));
    let line = [(5_000, 1., Shape::Linear), (15_000, 0.5, Shape::Linear)];
    let plain = left(&render(&s)?);
    for own in [None, Some(0.25)] {
        s.routing.master.curves = vec![curve(scale.clone(), &line)];
        let mut flat = s.clone();
        flat.routing.master.curves.clear();
        if let Some(v) = own {
            let own = curve(Param::Trim(Type::Drums), &[(0, v, Shape::Hold)]);
            s.routing.master.curves.push(own.clone());
            flat.routing.master.curves.push(own);
        }
        let (now, before) = (left(&render(&s)?), left(&render(&flat)?));
        // What is no drum stays, and the drums go down with the curve.
        let mut without = s.clone();
        (without.tracks[0].lane.mute, without.tracks[1].lane.mute) = (true, true);
        let others = left(&render(&without)?);
        let gain = |n: usize| match n {
            0..5_000 => 1.,
            5_000..15_000 => 1. - 0.5 * (n - 5_000) as f32 / 10_000.,
            _ => 0.5,
        };
        let want = |n: usize| others[n] + (before[n] - others[n]) * gain(n);
        near(&now, want, 3e-5);
        assert_eq!(before == plain, own.is_none());
    }
    Ok(())
}
/// A member that is late by the window of a device has the trim that belongs to
/// its own sound.
#[test]
fn late_members_meet_the_trim_where_it_was_for_them() -> Result<()> {
    let mut s = song(30_000)?;
    s.tracks.truncate(2);
    s.tracks[0].lane.sound.enabled = true;
    s.tracks[0].lane.sound.insert(None, {
        let mut m = Module::new(Kind::PitchPlus);
        let at = m.kind.specs().iter().position(|s| s.name == "Pitch");
        m.params[at.unwrap()] = 0.;
        m
    })?;
    let own = left(&render(&s)?);
    s.routing.master.curves = vec![curve(
        Param::Trim(Type::Drums),
        &[(0, 0.5, Shape::Linear), (29_000, 0., Shape::Linear)],
    )];
    assert!(Graph::new(&s, 0, false)?.delay() > 0);
    let now = left(&render(&s)?);
    for n in 0..29_000 {
        let want = own[n] * (1. - n as f32 / 29_000.);
        assert!((now[n] - want).abs() < 5e-5, "{n}: {} for {want}", now[n]);
    }
    assert!(assert_same(&s, 1, 30_000, 1)?);
    Ok(())
}
#[test]
fn it_is_the_same_on_any_number_of_threads_and_live() -> Result<()> {
    let mut s = song(60_000)?;
    let (kit, _) = s.fold_tracks(&[0, 1], "Kit")?;
    let room = s.routing.add("Room")?;
    s.set_bus_type(room, Some(Type::Effects))?;
    s.tracks[1].lane.routing.sends = vec![Send {
        bus: room,
        level: 0.3,
        pre: false,
    }];
    trim(&mut s, Type::Bass, 1.4);
    trim(&mut s, Type::Effects, 0.7);
    s.routing.master.curves = vec![curve(
        Param::Trim(Type::Drums),
        &[(9_000, 0.5, Shape::Linear), (50_000, 0.1, Shape::Linear)],
    )];
    assert!(s.folder(kit).is_some());
    for seed in 1..4 {
        assert!(assert_same(&s, seed, 60_000, 1)?);
    }
    // The device would cut off what is above full scale.
    s.master = 0.5;
    let export = render(&s)?;
    let (_p, mut out) = listen(&s, false)?;
    let live = hear(&mut out, 2, 100);
    for (n, (x, y)) in live[0].iter().zip(left(&export)).enumerate() {
        assert_eq!(x.to_bits(), y.to_bits(), "frame {n}");
    }
    Ok(())
}
#[test]
fn a_hand_on_a_trim_and_a_new_type_do_not_click() -> Result<()> {
    let mut s = song(800_000)?;
    let (p, mut out) = listen(&s, false)?;
    let mut all = hear(&mut out, 2, 4).remove(0);
    let mut go = |p: &crate::audio::Playback, all: &mut Vec<f32>| {
        all.extend(hear(&mut out, 2, 24).remove(0));
        let _ = p;
        *all.last().unwrap()
    };
    let rest = 0.125 + 0.0625;
    for gain in [0.5, 0., 1.] {
        trim(&mut s, Type::Drums, gain);
        p.update(&s);
        let last = go(&p, &mut all);
        assert!((last - 0.75 * gain - rest).abs() < 1e-5, "{gain}: {last}");
    }
    // Another graph, in which a track has another type.
    trim(&mut s, Type::Drums, 0.5);
    p.update(&s);
    go(&p, &mut all);
    s.set_type(Row::Track(0), Some(Type::Bass));
    assert!(p.replace_graph(&s, false)?);
    let last = go(&p, &mut all);
    assert!((last - 0.5 - 0.125 - rest).abs() < 1e-5, "{last}");
    s.set_type(Row::Track(1), None);
    s.set_type(Row::Track(0), None);
    assert!(p.replace_graph(&s, false)?);
    let last = go(&p, &mut all);
    assert!((last - 0.75 - rest).abs() < 1e-5, "{last}");
    let step = all
        .windows(2)
        .map(|x| (x[1] - x[0]).abs())
        .fold(0., f32::max);
    assert!(step < 0.005, "a step of {step}");
    Ok(())
}
#[test]
fn meters_have_the_sum_of_the_members_in_step() -> Result<()> {
    let mut s = song(300_000)?;
    // The two drums are the same but upside down, and one of them is late.
    s.tracks.truncate(2);
    s.tracks[0] = track(300_000, 0.25)?;
    s.tracks[1] = track(300_000, -0.25)?;
    s.set_type(Row::Track(0), Some(Type::Drums));
    s.set_type(Row::Track(1), Some(Type::Drums));
    s.tracks.push(track(300_000, 0.5)?);
    s.set_type(Row::Track(2), Some(Type::Voice));
    trim(&mut s, Type::Voice, 0.5);
    let (p, mut out) = listen(&s, false)?;
    hear(&mut out, 2, 300);
    let m = &p.levels().types;
    assert!(
        m.peak(0) < 0.01 && m.rms(0) < 0.01,
        "{} {}",
        m.peak(0),
        m.rms(0)
    );
    assert!((m.peak(1) - 0.25).abs() < 1e-4 && (m.rms(1) - 0.25).abs() < 2e-3);
    assert_eq!(m.peak(2), 0.);
    Ok(())
}
#[test]
fn blocks_with_trims_do_not_allocate() -> Result<()> {
    let mut s = song(300_000)?;
    trim(&mut s, Type::Bass, 0.5);
    s.routing.master.curves = vec![curve(
        Param::Trim(Type::Drums),
        &[(0, 0.5, Shape::Linear), (250_000, 0.1, Shape::Linear)],
    )];
    let meters = Meters::default();
    let rests = [
        vec![(Type::Bass, 0.2), (Type::Drums, 0.5)],
        vec![(Type::Bass, 0.4), (Type::Drums, 0.5)],
    ];
    for threads in [1, 4] {
        let mut g = Graph::new(&s, 0, false)?;
        g.pool = Pool::offline(threads);
        let mut out = [[0.; 2]; BLOCK];
        let mut some = 0;
        for block in 0..500 {
            let count = allocations(|| {
                g.desk.trims.rest(&rests[block / 50 % 2]);
                g.block(&mut out).unwrap();
                g.desk.trims.hear(g.router.as_ref(), &meters);
            });
            some += (count > 0 && block > 2) as usize;
        }
        assert!(some < 20, "{some} of 500 blocks");
    }
    Ok(())
}
#[test]
fn trims_are_kept_and_left_out_at_rest() -> Result<()> {
    let mut s = song(1_000)?;
    let plain = serde_json::to_string(&s.routing)?;
    assert!(!plain.contains("trims"));
    trim(&mut s, Type::Drums, 0.25);
    trim(&mut s, Type::Named("Top".into()), 2.);
    let kept = serde_json::to_string(&s.routing)?;
    let back: crate::audio::routing::Routing = serde_json::from_str(&kept)?;
    assert!(back == s.routing && back.valid());
    assert_eq!(back.master.trims.gain(&Type::Drums), 0.25);
    trim(&mut s, Type::Drums, 1.);
    trim(&mut s, Type::Named("Top".into()), 1.);
    assert_eq!(serde_json::to_string(&s.routing)?, plain);
    // Nobody else's idea of a trim gets in.
    for bad in ["-1", "2.5"] {
        let text = kept.replace("0.25", bad);
        let read = serde_json::from_str::<crate::audio::routing::Routing>(&text);
        assert!(read.is_err() || !read?.valid(), "{bad}");
    }
    trim(&mut s, Type::Drums, f32::NAN);
    assert!(!s.routing.valid());
    // A lane stays although nothing is of its type at the moment.
    trim(&mut s, Type::Drums, 1.);
    s.routing.master.curves = vec![curve(Param::Trim(Type::Voice), &[(9, 0.2, Shape::Hold)])];
    assert_eq!(types(&s), [Type::Drums, Type::Bass, Type::Voice]);
    let near = |a: f32, b: f32| (a - b).abs() < 1e-7;
    assert!(near(left(&render(&s)?)[500], 0.9375));
    Ok(())
}
/// A new track is of the type of its source, so it has that trim ahead of it.
/// Those of other types are in the sound.
#[test]
fn a_bounce_does_not_turn_anything_down_twice() -> Result<()> {
    let mut s = song(20_000)?;
    trim(&mut s, Type::Drums, 0.5);
    trim(&mut s, Type::Bass, 0.25);
    let both = s.fold_tracks(&[1, 2], "Both")?.0;
    let was = render(&s)?;
    use bounce::{Order, Point as At, Source, Spot, Tail, What};
    for spots in [
        vec![Spot::Track(0)],
        vec![Spot::Folder(both)],
        vec![Spot::Track(0), Spot::Track(2), Spot::Track(3)],
    ] {
        for point in [At::Devices, At::Strip] {
            let o = Order {
                what: What::Spots(spots.clone(), None),
                point,
                tail: Tail::Silent,
                returns: false,
            };
            let dir = tempfile::tempdir()?;
            let progress = crate::audio::mastering::Progress::default();
            let takes = s.print(&o, false, dir.path(), &progress)?;
            assert_eq!(takes.len(), spots.len());
            let mut new = s.clone();
            new.onto_tracks(&takes, Source::Mute)?;
            let now = render(&new)?;
            for (n, (x, y)) in now.iter().zip(&was).enumerate() {
                assert!((x - y).abs() < 1e-5, "{spots:?} {point:?} {n}: {x} for {y}");
            }
        }
    }
    Ok(())
}
/// What is printed goes without its trim, which the new track has ahead of it.
/// What its sidechain listens to has the same trim, and is heard with it.
#[test]
fn a_bounce_hears_others_of_its_type_as_the_song_does() -> Result<()> {
    use bounce::{Order, Point as At, Source, Spot, Tail, What};
    let mut s = song(20_000)?;
    trim(&mut s, Type::Drums, 0.5);
    let key = super::super::routing::track_key(&mut s, 1)?;
    s.tracks[0].lane.routing.dynamics = super::super::routing::Dynamics {
        key,
        threshold_db: -30.,
        ..Default::default()
    };
    let was = render(&s)?;
    let mut loud = s.clone();
    loud.tracks[1].lane.volume = 2.;
    let far = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| (a - b).abs()).fold(0., f32::max);
    assert!(far(&render(&loud)?, &was) > 0.05);
    for spots in [
        vec![Spot::Track(0)],
        vec![Spot::Track(0), Spot::Track(1)],
        vec![Spot::Track(1), Spot::Track(3), Spot::Track(0)],
    ] {
        let o = Order {
            what: What::Spots(spots.clone(), None),
            point: At::Strip,
            tail: Tail::Silent,
            returns: false,
        };
        let dir = tempfile::tempdir()?;
        let progress = crate::audio::mastering::Progress::default();
        let takes = s.print(&o, false, dir.path(), &progress)?;
        assert_eq!(takes.len(), spots.len());
        let mut new = s.clone();
        new.onto_tracks(&takes, Source::Mute)?;
        let off = far(&render(&new)?, &was);
        assert!(off < 1e-5, "{spots:?}: {off}");
    }
    Ok(())
}

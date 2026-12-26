// SPDX-License-Identifier: GPL-3.0-or-later
//! Everything the sampler and the drums can hold, through every format, and
//! what earlier builds have written.
use super::super::{open, rack, write_dawproject, write_folder};
use super::*;
use crate::{
    audio::{
        automation::{self, Owner, Param, Place, Point, Shape},
        instruments::{self, factory, Way},
        modulation::{self, assign, Home, Modulator},
        tests::excerpt,
    },
    session::{bank::keep, sequence::instrument_track},
};

const TRACK: Owner = Owner::Track(0);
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
fn alone(patch: Patch, bank: Bank, keys: &[u8]) -> Result<Session> {
    let mut seq = Sequence::new(120, 2);
    seq.notes = keys
        .iter()
        .enumerate()
        .map(|(i, k)| note(i as u32 * 480, *k, 700))
        .collect();
    seq.play_with(patch);
    let mut t = instrument_track("Keys".into(), seq, 0, bank)?;
    t.lane.volume = 1.;
    Ok(Session {
        master: 1.,
        tracks: vec![t],
        ..Default::default()
    })
}
/// A zone for every way to play, with everything a zone can have.
fn sampler() -> Result<Session> {
    let tone: Vec<f32> = (0..96_000)
        .map(|i| ((i / 2) as f32 * 0.03).sin() * 0.4 * (1. - ((i / 2) % 9_600) as f32 / 9_600.))
        .collect();
    let mut p = Patch::new(Kind::Sampler).with(&[
        ("motion.speed", 60.),
        ("motion.tempo", 1.),
        ("grains.size", 60.),
        ("spray.pitch", 0.2),
        ("fragments.tail", 1.),
        ("spectral.formant", 3.),
        ("pitch_env.depth", 5.),
        ("more.hold", 40.),
        ("more.layers", 6.),
        ("amp_env.release", 300.),
    ]);
    for (i, way) in Way::ALL.into_iter().enumerate() {
        let mut z = Zone::new(way.name().into(), 0, 48_000, 52);
        (z.low, z.high) = (40 + i as u8 * 5, 44 + i as u8 * 5);
        z.way = way;
        z.marks = (1..5).map(|k| k * 9_600).collect();
        z.beats = 2.;
        z.fades = [1, 0, 5, 0];
        (z.turned, z.bounce) = (i == 0, i == 2);
        z.repeat = (i % 2 == 0).then_some((9_600, 38_400));
        z.leave = i == 0;
        (z.choke, z.choked_by) = (i as u8, 33 * u8::from(i == 3));
        z.chance = (i == 4).then_some((0., 0.9999));
        z.own = (i == 1).then(|| Own {
            attack: 30.,
            hold: 20.,
            cutoff: Some(3_000.),
            ..Own::default()
        });
        p.zones.push(z);
    }
    let mut late = Zone::new("Late".into(), 0, 9_000, 52);
    (late.late, late.low) = (true, 41);
    p.zones.push(late);
    let mut s = alone(p, vec![keep(&tone)?], &[42, 47, 52, 57, 62])?;
    let of = |id: &str| Param::Patch {
        kind: Kind::Sampler,
        id: id.into(),
    };
    let line = |a: f32, b: f32| {
        vec![
            Point::new(0, a, Shape::Linear),
            Point::new(80_000, b, Shape::Linear),
        ]
    };
    automation::store(&mut s, TRACK, &of("motion.position"), line(0., 0.4))?;
    automation::store(&mut s, TRACK, &of("play.fine"), line(0.5, 0.6))?;
    let zone = automation::zone_param(&s.tracks[0].lane, 2, Place::Gain).context("no zone")?;
    automation::store(&mut s, TRACK, &zone, line(0.7, 0.6))?;
    let lfo = Modulator::new(modulation::Kind::Lfo, Home::Instrument);
    let id = modulation::all_mut(&mut s, TRACK)
        .context("none")?
        .add(lfo)?;
    for (to, by) in [
        ("motion.speed", 0.1),
        ("grains.density", 0.2),
        ("spectral.formant", 0.1),
    ] {
        assign(&mut s, TRACK, id, 0, &of(to), by)?;
    }
    Ok(s)
}
fn drums() -> Result<Session> {
    let mut p = factory(Kind::Drums).swap_remove(3);
    for (id, v) in [("pad02.mute", 1.), ("pad03.accent", 80.), ("pad01.f", 60.)] {
        assert!(p.set(id, v));
    }
    let mut s = alone(p, vec![], &[36, 37, 38, 41, 43])?;
    let to = Param::Patch {
        kind: Kind::Drums,
        id: "pad03.e".into(),
    };
    let points = vec![
        Point::new(0, 0.1, Shape::Linear),
        Point::new(80_000, 0.9, Shape::Linear),
    ];
    automation::store(&mut s, TRACK, &to, points)?;
    Ok(s)
}
fn heard(s: &Session) -> Result<Vec<f32>> {
    excerpt(s, 0, usize::MAX)
}

#[test]
fn samplers_and_drums_return_from_every_format() -> Result<()> {
    let one = factory(Kind::Drum).swap_remove(6);
    let all = [
        ("sampler", sampler()?),
        ("drums", drums()?),
        ("drum", alone(one, vec![], &[50, 57, 60])?),
    ];
    for (name, s) in all {
        let dir = tempfile::tempdir()?;
        let sound = heard(&s)?;
        assert!(sound.iter().any(|x| x.abs() > 0.05), "{name}");
        let own = dir.path().join("a.tcs");
        s.save(&own, false)?;
        let daw = dir.path().join("a.dawproject");
        let mut report = Report::default();
        write_dawproject(&s, "A", &daw, &Progress::default(), &mut report)?;
        let folder = dir.path().join("a");
        write_folder(&s, "A", &folder, &Progress::default())?;
        for (how, back) in [
            ("project", Session::open(&own)?),
            ("DAWproject", open(&daw, &Progress::default())?.session),
            ("folder", open(&folder, &Progress::default())?.session),
        ] {
            let (a, b) = (&s.tracks[0].lane, &back.tracks[0].lane);
            assert_eq!(a.sequence, b.sequence, "{name} as {how}");
            assert_eq!(a.modulation, b.modulation, "{name} as {how}");
            let curves = |l: &Lane| -> Vec<_> {
                let all = l.curves.iter();
                all.map(|c| (c.param.clone(), c.points.clone())).collect()
            };
            assert_eq!(curves(a), curves(b), "{name} as {how}");
            assert!(heard(&back)? == sound, "{name} sounds different as {how}");
        }
        // Saving what was opened writes the same file again.
        let again = dir.path().join("b.tcs");
        Session::open(&own)?.save(&again, false)?;
        assert!(std::fs::read(&own)? == std::fs::read(&again)?, "{name}");
    }
    Ok(())
}

#[test]
fn settings_that_came_later_are_counted_last() -> Result<()> {
    // Files of other programs name settings by their place in this list.
    for (s, first) in [(sampler()?, "play.tune"), (drums()?, "kit.base")] {
        let all = rack::params(&s, TRACK, rack::Unit::Instrument);
        let later = |p: &Param| matches!(p, Param::Patch { kind, id } if kind.added(id));
        let from = all.iter().position(later).context("none are new")?;
        assert!(all[from..].iter().all(later) && !all[..from].iter().any(later));
        assert!(matches!(&all[0], Param::Patch { id, .. } if id == first));
        // The earlier ones are in the order they always had.
        let kind = s.tracks[0].sequence()?.patch.context("no patch")?.kind;
        let at = |p: &Param| match p {
            Param::Patch { id, .. } => kind.layout().find(id),
            _ => Some(usize::MAX),
        };
        assert!(all[..from].windows(2).all(|w| at(&w[0]) <= at(&w[1])));
    }
    let count = |kind: Kind| {
        let l = kind.layout();
        (0..l.len()).filter(|i| !kind.added(&l.id(*i))).count()
    };
    assert_eq!(
        (count(Kind::Sampler), count(Kind::Drums)),
        (36, 3 + 64 * 13)
    );
    Ok(())
}

/// As a build before these settings has written them.
const SAMPLER: &str = r#"{"kind":"Sampler","name":"Soft keys","values":{"amp_env.release":350.0,"filter.cutoff":3000.0,"filter.envelope":1.0,"filter_env.decay":900.0,"play.fine":4.0},"zones":[{"name":"a C3","sample":0,"low":0,"high":60,"soft":1,"loud":90,"turn":1,"root":48,"cents":-7,"start":120,"end":30000,"repeat":[9000,21000],"fade":2000,"gain":-3.0,"pan":0.25,"once":false},{"name":"a C5","id":4,"sample":1,"low":61,"high":127,"soft":1,"loud":127,"turn":0,"root":72,"cents":0,"start":0,"end":9000,"repeat":null,"fade":0,"gain":0.0,"pan":0.0,"once":true}]}"#;
const DRUMS: &str = r#"{"kind":"Drums","name":"Mine","values":{"kit.level":-3.0,"pad01.engine":2.0,"pad01.tune":-3.0,"pad03.a":70.0,"pad03.choke":2.0,"pad03.engine":4.0,"pad04.decay":10000.0,"pad04.engine":1.0},"pads":[{"name":"Kick"},{},{},{"name":"Tick","sample":0}]}"#;
#[test]
fn what_earlier_builds_wrote_stays_as_it_is() -> Result<()> {
    for text in [SAMPLER, DRUMS] {
        let p: Patch = serde_json::from_str(text)?;
        assert_eq!(serde_json::to_string(&p)?, text);
        // Whatever is new stands where it changes nothing.
        let l = p.kind.layout();
        for i in (0..l.len()).filter(|i| p.kind.added(&l.id(*i))) {
            assert_eq!(p.at(i), l.param(i).default, "{}", l.id(i));
        }
        assert!(p.zones.iter().all(|z| z.way == instruments::Way::Repitch));
        assert!((0..64).all(|i| p.kind != Kind::Drums || p.pad_model(i) == 0));
        // Curves are stored as shares of a range, so ranges have to stay.
        for (id, min, max) in [
            ("pad01.engine", 0., 10.),
            ("pad01.decay", 0., 10_000.),
            ("pad01.choke", 0., 16.),
            ("kit.base", 0., 64.),
            ("play.tune", -48., 48.),
            ("filter.mode", 0., 4.),
            ("voice.count", 1., 64.),
            ("amp_env.release", 0., 20_000.),
        ] {
            if let Some(i) = l.find(id) {
                assert_eq!((l.param(i).min, l.param(i).max), (min, max), "{id}");
            }
        }
    }
    Ok(())
}

/// One zone that plays in one way, and three notes on it.
fn moving(way: Way, keys: &[(u32, u8, u8)]) -> Result<Session> {
    let tone: Vec<f32> = (0..96_000)
        .map(|i| {
            let i = i / 2;
            let beat = 1. - (i % 9_600) as f32 / 9_600.;
            ((i as f32 * 0.03).sin() + (i as f32 * 0.171).sin() * 0.5) * 0.3 * beat
        })
        .collect();
    let mut p = Patch::new(Kind::Sampler).with(&[
        ("motion.speed", 60.),
        ("fragments.tail", 1.),
        ("fragments.hold", 80.),
        ("amp_env.velocity", 0.),
        ("spray.pitch", 0.3),
        // Room for every note, so that none ends another.
        ("voice.count", 64.),
    ]);
    let mut z = Zone::new("x".into(), 0, 48_000, 52);
    z.way = way;
    z.marks = (1..5).map(|k| k * 9_600).collect();
    z.beats = 3.;
    p.zones = vec![z];
    let mut s = alone(p, vec![keep(&tone)?], &[52])?;
    let mut seq = s.tracks[0].sequence()?;
    seq.resize(1);
    seq.notes = keys
        .iter()
        .map(|&(tick, key, velocity)| Note {
            velocity,
            ..note(tick, key, 900)
        })
        .collect();
    s.resequence(0, seq, crate::session::Voice::Sine, 0)?;
    Ok(s)
}
fn moved_by(s: &mut Session, m: Modulator, id: &str, by: f32) -> Result<()> {
    let at = modulation::all_mut(s, TRACK).context("none")?.add(m)?;
    let kind = Kind::Sampler;
    let to = Param::Patch {
        kind,
        id: id.into(),
    };
    assign(s, TRACK, at, 0, &to, by)?;
    Ok(())
}
#[test]
fn every_setting_of_a_playhead_moves_for_each_note_by_itself() -> Result<()> {
    let notes = [(0, 52, 127), (400, 57, 127), (900, 64, 127)];
    let velocity = || Modulator::new(modulation::Kind::Velocity, Home::Instrument);
    for (way, groups) in [
        (Way::Cycle, &["motion", "cycle"][..]),
        (Way::Texture, &["motion", "grains", "spray"]),
        (Way::Fragments, &["motion", "fragments"]),
        (Way::Spectral, &["motion", "spectral"]),
    ] {
        let layout = Kind::Sampler.layout();
        let plain = heard(&moving(way, &notes)?)?;
        let values = moving(way, &notes)?.tracks[0].sequence()?.patch;
        let values = values.context("no patch")?;
        for i in 0..layout.len() {
            let id = layout.id(i);
            if !groups.contains(&id.split('.').next().unwrap_or_default()) {
                continue;
            }
            let now = layout.param(i).norm(values.at(i));
            let far = if layout.param(i).max == 1. { 0.6 } else { 0.4 };
            let by = if now > 0.5 { -far } else { far };
            // Velocity is worked out by each voice, a macro by the track.
            let mut own = moving(way, &notes)?;
            moved_by(&mut own, velocity(), &id, by)?;
            let mut all = moving(way, &notes)?;
            let knob = Modulator::new(modulation::Kind::Macro, Home::Instrument);
            moved_by(&mut all, knob.with(&[("Value", 1.)]), &id, by)?;
            let (own, all) = (heard(&own)?, heard(&all)?);
            let apart = |a: &[f32], b: &[f32]| {
                let gaps = a.iter().zip(b).map(|(a, b)| (a - b).abs());
                gaps.fold(0f32, f32::max)
            };
            let d = apart(&own, &all);
            assert!(d < 3e-4, "{way:?} {id}: {d}");
            assert!(apart(&own, &plain) > 1e-3, "{way:?} {id} is not heard");
        }
        // Notes of different velocities go different ways: together they are
        // the sum of each alone.
        let mixed = [(0, 52, 30), (400, 57, 127), (900, 64, 80)];
        let build = |notes: &[(u32, u8, u8)]| -> Result<Vec<f32>> {
            let mut s = moving(way, notes)?;
            moved_by(&mut s, velocity(), "motion.speed", -0.2)?;
            moved_by(&mut s, velocity(), "motion.position", 0.3)?;
            heard(&s)
        };
        let whole = build(&mixed)?;
        // Chance is drawn from what a note is called, which its place decides.
        if way != Way::Texture {
            let mut sum = vec![0f32; whole.len()];
            for n in mixed {
                for (y, x) in sum.iter_mut().zip(build(&[n])?) {
                    *y += x;
                }
            }
            let gaps = whole.iter().zip(&sum).map(|(a, b)| (a - b).abs());
            assert!(gaps.fold(0f32, f32::max) < 1e-3, "{way:?}");
        }
    }
    Ok(())
}

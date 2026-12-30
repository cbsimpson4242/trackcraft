// SPDX-License-Identifier: GPL-3.0-or-later
//! What holds for every project with a new setting: it sounds the same on any
//! number of threads, live, in a file and after it was saved, and playing it
//! takes no memory.
use super::*;
use crate::{audio::device_tests::allocations, session::notefx};

pub(super) fn everywhere(s: &Session, what: &str) -> Result<Vec<f32>> {
    let mix = render(s)?;
    same(&render(s)?, &mix);
    let heard = mix.iter().any(|x| x.abs() > 0.01);
    assert!(heard && mix.iter().all(|x| x.is_finite()), "{what}");
    assert!(
        crate::audio::graph_tests::assert_same(s, 5, 20_000, 1)?,
        "{what}"
    );
    let dir = tempdir()?;
    let own = dir.path().join("a.tcs");
    s.save(&own, false)?;
    let back = Session::open(&own)?;
    // Nothing was edited, so its notes stay where they were.
    assert_eq!(s.tracks[0].lane, back.tracks[0].lane, "{what}");
    same(&render(&back)?, &mix);
    let mut g = Graph::new(s, 0, true)?;
    let mut buf = [[0.; 2]; BLOCK];
    for round in 0..150 {
        let count = allocations(|| {
            g.block(&mut buf).unwrap();
        });
        assert!(count == 0 || round < 3, "{what}: {count} in block {round}");
    }
    Ok(mix)
}

/// Notes whose balls meet, some of them on after their keys.
#[test]
fn balls_that_meet_are_the_same_everywhere() -> Result<()> {
    let mut seq = Sequence::new(120, 2);
    let keys = [(0, 48), (0, 55), (0, 60), (240, 64), (300, 67), (960, 52)];
    seq.notes = keys
        .into_iter()
        .map(|(tick, key)| Note {
            tick,
            key,
            len: 900,
            velocity: 100,
            expression: Default::default(),
            ops: Default::default(),
        })
        .collect();
    let ball = |meets| {
        notefx::Device::new(notefx::Kind::Reflect)
            .with(0, 24)
            .with(2, 6)
            .with(10, 7)
            .with(13, 1)
            .with(notefx::MEETS, meets)
            .with(notefx::MEETS + 1, 25)
    };
    let mut mix = vec![];
    for meets in [1, 0] {
        seq.fx = notefx::Chain(vec![ball(meets)]);
        let t = session::sequence_track("Keys".into(), seq.clone(), Voice::Saw, 0, &[])?;
        let s = Session {
            master: 1.,
            tracks: vec![t],
            ..Session::default()
        };
        mix.push(everywhere(&s, "balls")?);
    }
    assert!(super::apart(&mix[0], &mix[1]) > 1e-3);
    Ok(())
}

/// Eight chains with bands that move, hits that are held and seen early, and
/// the later bands of an equalizer, blurred echoes and a further space, with settings that go their own way.
#[test]
fn deeper_splits_are_the_same_everywhere() -> Result<()> {
    use sound::{eq, Kind as S, Module};
    let set = |kind: S, list: &[(&str, f32)]| {
        let mut m = Module::new(kind);
        for (name, v) in list {
            let n = kind.specs().iter().position(|s| s.name == *name);
            m.params[n.unwrap()] = *v;
        }
        m
    };
    let mut eight = set(
        S::FreqSplit,
        &[("Chains", 4.), ("Bands", 1.), ("Move", 1.5)],
    );
    for (i, db) in [(0, -6.), (4, 9.), (6, -20.), (7, 6.)] {
        eight.chains[i].push(set(S::Gain, &[("Gain", db)]));
    }
    let hits = &[("Look-ahead", 12.), ("Hold", 90.), ("High sense", 0.7)];
    let mut hits = set(S::TransientSplit, hits);
    hits.chains[0].push(set(S::Gain, &[("Gain", -12.)]));
    let mut bands = Module::new(S::EqPlus);
    for (n, v) in [1., 900., 9.].into_iter().enumerate() {
        bands.params[eq::place(12, n)] = v;
    }
    let haze = &[("Blur", 1.), ("Mix", 0.6), ("Feedback", 0.7)];
    let haze = set(S::DelayPlus, haze);
    let mut glimmer = set(S::FourTap, &[("Blur", 5.), ("Mix", 0.6)]);
    glimmer.params[2] = 0.6;
    let space = set(S::Convolver, &[("Space", 2.), ("Paths", 2.)]);
    for m in [eight, hits, bands, haze, glimmer, space] {
        let mut seq = Sequence::new(120, 2);
        seq.notes = [(0, 48), (240, 64), (480, 55), (900, 60)]
            .into_iter()
            .map(|(tick, key)| Note {
                tick,
                key,
                len: 200,
                velocity: 100,
                expression: Default::default(),
                ops: Default::default(),
            })
            .collect();
        let mut t = session::sequence_track("Keys".into(), seq, Voice::Saw, 0, &[])?;
        let name = m.kind.name();
        t.lane.sound.enabled = true;
        t.lane.sound.insert(None, m)?;
        let s = Session {
            master: 1.,
            tracks: vec![t],
            ..Session::default()
        };
        everywhere(&s, name)?;
    }
    Ok(())
}

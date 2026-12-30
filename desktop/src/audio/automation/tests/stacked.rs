// SPDX-License-Identifier: GPL-3.0-or-later
//! Voices of a stacked note that a modulator sets apart, in whole projects.
use super::*;
use crate::audio::{
    device_tests::allocations,
    instruments::{Kind as I, Patch},
    modulation::{self, assign, Home, Kind, Modulator},
};

type Part<'a> = &'a [(u32, u8, u32, u8)];
const PART: [(u32, u8, u32, u8); 3] = [(0, 48, 700, 120), (240, 55, 500, 60), (900, 64, 300, 90)];
fn keys(patch: &Patch, notes: Part) -> Result<Session> {
    let mut seq = Sequence::new(120, 1);
    seq.notes = notes
        .iter()
        .map(|&(tick, key, len, velocity)| Note {
            tick,
            key,
            len,
            velocity,
            expression: Default::default(),
            ops: Default::default(),
        })
        .collect();
    seq.play_with(patch.clone());
    let mut t = session::sequence::instrument_track("Keys".into(), seq, 0, vec![])?;
    t.lane.volume = 1.;
    Ok(Session {
        master: 1.,
        tracks: vec![t],
        ..Session::default()
    })
}
fn setting(kind: I, id: &str) -> Param {
    Param::Patch {
        kind,
        id: id.into(),
    }
}
/// A synth without chance, whose notes start so many voices.
fn synth(kind: I, stack: usize) -> Patch {
    let mut p = Patch::new(kind);
    // A pulse, where there is one, for its width.
    p.set("osc1.shape", 300.);
    p.with(&[
        ("unison.voices", 1.),
        ("voice.count", 64.),
        ("filter.cutoff", 1_200.),
        ("stack.voices", stack as f32),
    ])
}
/// The voices of the stack lie at these places, and `to` follows them.
fn apart_by(p: &Patch, notes: Part, places: &[f32], to: &[(Param, f32)]) -> Result<Session> {
    let mut m = Modulator::new(Kind::Stack, Home::Instrument).with(&[("Spread", 2.)]);
    let head = Kind::Stack.rows().context("no rows")?.head;
    m.params[head..][..places.len()].copy_from_slice(places);
    let mut s = keys(p, notes)?;
    let all = modulation::all_mut(&mut s, TRACK).context("no track")?;
    let id = all.add(m)?;
    for (p, by) in to {
        assign(&mut s, TRACK, id, 0, p, *by)?;
    }
    Ok(s)
}

/// Each voice of a stack is the voice of a single note whose settings are moved
/// as far.
#[test]
fn a_stack_is_so_many_single_voices_with_their_offsets() -> Result<()> {
    let places = [-1., 0.7, -0.35, 0.2, 1.];
    let voice = [
        (Param::Voice(Place::Tune), 0.01),
        (Param::Voice(Place::Pan), 0.4),
        (Param::Voice(Place::Gain), 0.2),
    ];
    for (kind, ids) in [
        (
            I::Polysynth,
            &[
                "filter.cutoff",
                "osc1.width",
                "amp_env.attack",
                "amp_env.release",
                "out.level",
            ][..],
        ),
        (
            I::Wavetable,
            &["osc1.position", "filter.cutoff", "amp_env.decay"],
        ),
    ] {
        let mut each: Vec<Vec<(Param, f32)>> = voice.iter().map(|x| vec![x.clone()]).collect();
        each.extend(ids.iter().map(|id| vec![(setting(kind, id), 0.15)]));
        let all: Vec<_> = each.iter().flatten().cloned().collect();
        each.push(all);
        for to in each {
            let name = format!("{kind:?} {:?}", to.iter().map(|x| &x.0).collect::<Vec<_>>());
            let whole = render(&apart_by(&synth(kind, 5), &PART, &places, &to)?)?;
            let mut sum = vec![0f32; whole.len()];
            for at in places {
                let one = render(&apart_by(&synth(kind, 1), &PART, &[at], &to)?)?;
                sum.iter_mut().zip(&one).for_each(|(y, x)| *y += x);
            }
            assert!(whole.iter().any(|x| x.abs() > 0.05), "{name} is silent");
            let d = super::apart(&whole, &sum);
            assert!(d < 2e-5, "{name}: {d}");
            // And they do lie apart.
            let level = render(&apart_by(&synth(kind, 5), &PART, &[0.; 5], &to)?)?;
            assert!(super::apart(&whole, &level) > 1e-3, "{name} stands still");
        }
    }
    Ok(())
}
/// The older instruments start one voice for a note, and a track as a whole has
/// no stack.
#[test]
fn nothing_is_moved_where_there_is_no_stack() -> Result<()> {
    let even = || Modulator::new(Kind::Stack, Home::Instrument);
    let to = setting(I::Polysynth, "filter.cutoff");
    let mut s = keys(&synth(I::Polysynth, 1), &PART)?;
    let still = render(&s)?;
    let id = modulation::all_mut(&mut s, TRACK)
        .context("no track")?
        .add(even())?;
    assign(&mut s, TRACK, id, 0, &to, 0.4)?;
    assign(&mut s, TRACK, id, 0, &Param::Voice(Place::Tune), 0.4)?;
    let far = super::apart(&render(&s)?, &still);
    // The cutoff goes to its share of the range and back, which rounds it.
    assert!(far < 1e-5, "{far}");
    let mut seq = s.tracks[0].sequence()?;
    (seq.instrument, seq.patch) = (Instrument::Synth, None);
    let mut t = session::sequence_track("Synth".into(), seq, Voice::Saw, 0, &[])?;
    t.lane.volume = 1.;
    s.tracks = vec![t];
    let still = render(&s)?;
    let id = modulation::all_mut(&mut s, TRACK)
        .context("no track")?
        .add(even())?;
    let to = Param::Instrument(crate::audio::automation::Tone::Interval);
    assign(&mut s, TRACK, id, 0, &to, 0.4)?;
    assert!(super::apart(&render(&s)?, &still) < 1e-6);
    Ok(())
}
/// With every modulator there is, on any number of threads, live, in a file and
/// after it was saved.
#[test]
fn stacks_with_every_modulator_are_the_same_everywhere() -> Result<()> {
    for (kind, id) in [(I::Polysynth, "filter.cutoff"), (I::Parts, "osc.level")] {
        let mut p = Patch::new(kind).with(&[("stack.voices", 6.), ("voice.count", 8.)]);
        p.set("unison.voices", 2.);
        let id = if kind.layout().find(id).is_some() {
            id
        } else {
            "out.level"
        };
        let mut s = later::everything_on(keys(&p, &PART)?, &setting(kind, id))?;
        let spread =
            Modulator::new(Kind::Stack, Home::Instrument).with(&[("Spread", 1.), ("Random", 1.)]);
        let m = modulation::all_mut(&mut s, TRACK)
            .context("no track")?
            .add(spread)?;
        assign(&mut s, TRACK, m, 0, &Param::Voice(Place::Tune), 0.02)?;
        assign(&mut s, TRACK, m, 0, &Param::Voice(Place::Pan), 0.8)?;
        let mix = render(&s)?;
        assert!(mix.iter().all(|x| x.is_finite()) && mix.iter().any(|x| x.abs() > 0.05));
        assert!(
            crate::audio::graph_tests::assert_same(&s, 5, 20_000, 1)?,
            "{kind:?}"
        );
        let dir = tempdir()?;
        let own = dir.path().join("a.tcs");
        s.save(&own, false)?;
        let back = Session::open(&own)?;
        assert_eq!(s.tracks[0].lane.sequence, back.tracks[0].lane.sequence);
        assert_eq!(s.tracks[0].lane.modulation, back.tracks[0].lane.modulation);
        same(&render(&back)?, &mix);
        let mut g = Graph::new(&s, 0, true)?;
        let mut buf = [[0.; 2]; BLOCK];
        for round in 0..150 {
            let count = allocations(|| {
                g.block(&mut buf).unwrap();
            });
            assert!(
                count == 0 || round < 3,
                "{kind:?}: {count} in block {round}"
            );
        }
    }
    Ok(())
}
/// All twelve spreads in one project, with every later setting moved while it
/// plays: the same on any number of threads, live, in a file and after it was
/// saved.
#[test]
fn every_spread_is_the_same_everywhere() -> Result<()> {
    use modulation::spreads;
    let to = [
        Param::Voice(Place::Tune),
        Param::Voice(Place::Pan),
        setting(I::Polysynth, "filter.cutoff"),
    ];
    let mut s = keys(&synth(I::Polysynth, 6), &PART)?;
    let mut last = render(&s)?;
    for i in 0..spreads::NAMES.len() {
        let mut m = Modulator::new(Kind::Stack, Home::Instrument);
        spreads::choose(&mut m.params, i);
        if i == spreads::CURVE {
            m.point_add(0.4, Some(0.9)).context("no point")?;
        }
        let id = modulation::all_mut(&mut s, TRACK)
            .context("no track")?
            .add(m)?;
        assign(&mut s, TRACK, id, 0, &to[i % 3], 0.05)?;
        let now = render(&s)?;
        assert!(super::apart(&now, &last) > 1e-4, "{}", spreads::NAMES[i]);
        last = now;
        // Something moves what this spread listens to.
        let name = [(5, "Exponent"), (6, "Each voice"), (7, "Phase"), (8, "Rounds")];
        let place = kinds_place(name.iter().find(|n| n.0 == i).map_or("Phase", |n| n.1));
        let knob = Param::Modulator {
            modulator: id,
            kind: Kind::Stack,
            param: place,
        };
        let mut lfo = Modulator::new(Kind::Lfo, Home::Track);
        let rate = Kind::Lfo.specs().iter().position(|s| s.name == "Rate");
        lfo.params[rate.context("no rate")?] = 3.;
        let lfo = modulation::all_mut(&mut s, TRACK)
            .context("no track")?
            .add(lfo)?;
        assign(&mut s, TRACK, lfo, 0, &knob, 0.3)?;
        let now = render(&s)?;
        let heard = super::apart(&now, &last) > 1e-6;
        assert_eq!(heard, (5..9).contains(&i), "{}", spreads::NAMES[i]);
        last = now;
    }
    assert!(crate::audio::graph_tests::assert_same(&s, 5, 20_000, 1)?);
    let dir = tempdir()?;
    let own = dir.path().join("a.tcs");
    s.save(&own, false)?;
    same(&render(&Session::open(&own)?)?, &last);
    let mut g = Graph::new(&s, 0, true)?;
    let mut buf = [[0.; 2]; BLOCK];
    for round in 0..150 {
        let count = allocations(|| {
            g.block(&mut buf).unwrap();
        });
        assert!(count == 0 || round < 3, "{count} in block {round}");
    }
    Ok(())
}
fn kinds_place(name: &str) -> u8 {
    let mut all = Kind::Stack.specs().iter();
    all.position(|s| s.name == name).unwrap() as u8
}

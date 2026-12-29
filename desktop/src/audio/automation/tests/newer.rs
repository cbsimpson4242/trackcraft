// SPDX-License-Identifier: GPL-3.0-or-later
//! Modulation that goes on around the ends of a setting, as it is heard.
use super::*;
use crate::audio::{
    graph_tests::assert_same,
    modular::{Cable, Kind as Module, Node, Patch as Modules},
    modulation::{self, assign, Home, Kind, Modulator},
};

fn add(s: &mut Session, owner: Owner, m: Modulator) -> Result<u16> {
    modulation::all_mut(s, owner).unwrap().add(m)
}
fn make(kind: Kind, set: &[(&str, f32)]) -> Modulator {
    Modulator::new(kind, Home::Track).with(set)
}
/// Let every route of a modulator go around the ends, or not.
fn around(s: &mut Session, owner: Owner, id: u16, on: bool) {
    let all = modulation::all_mut(s, owner).unwrap();
    let routes = &mut all.get_mut(id).unwrap().routes;
    routes.iter_mut().for_each(|r| r.around = on);
}
/// The shared phase, heard as it is, one turn in a second.
fn phase() -> Result<Session> {
    let mut s = steady(48_000)?;
    let mut n = Node::new(Module::SharedPhase);
    n.params[0] = 2.;
    let mut p = Modules {
        enabled: true,
        ..Modules::default()
    };
    p.add(n)?;
    p.add(Node::new(Module::Output))?;
    p.connect(Cable {
        from: 0,
        output: 0,
        to: 1,
        input: 0,
        amount: 1.,
    })?;
    s.tracks[0].lane.modular = p;
    Ok(s)
}
const OFFSET: Param = Param::Node {
    node: 0,
    kind: Module::SharedPhase,
    param: 2,
};

#[test]
fn a_phase_that_passes_its_end_goes_on_from_the_other() -> Result<()> {
    let set = |v: f32| -> Result<Session> {
        let mut s = phase()?;
        s.tracks[0].lane.modular.nodes[0].params[2] = v;
        Ok(s)
    };
    // A phase shows where it stands to the number.
    let plain = left(&render(&set(0.)?)?);
    let gain = plain[24_000] / 0.5;
    for (i, v) in plain.iter().enumerate().step_by(501) {
        assert!((v / gain - i as f32 / 48_000.).abs() < 1e-5, "{i}: {v}");
    }
    let moved = |from: f32, by: f32, round: bool| -> Result<Vec<f32>> {
        let mut s = set(from)?;
        let m = add(&mut s, TRACK, make(Kind::Macro, &[("Value", 1.)]))?;
        assign(&mut s, TRACK, m, 0, &OFFSET, by)?;
        around(&mut s, TRACK, m, round);
        render(&s)
    };
    for (from, by, inside, stops) in [
        (0.75, 0.5, 0.25, 1.),
        (0.25, -0.5, 0.75, 0.),
        (0.5, 0.25, 0.75, 0.75),
    ] {
        assert!(apart(&moved(from, by, true)?, &render(&set(inside)?)?) < 1e-6);
        assert!(apart(&moved(from, by, false)?, &render(&set(stops)?)?) < 1e-6);
    }
    // Two that go around and one that does not: that one stops first.
    let mut s = set(0.75)?;
    for (by, round) in [(0.5, false), (0.5, true), (0.75, true)] {
        let m = add(&mut s, TRACK, make(Kind::Macro, &[("Value", 1.)]))?;
        assign(&mut s, TRACK, m, 0, &OFFSET, by)?;
        around(&mut s, TRACK, m, round);
    }
    assert!(apart(&render(&s)?, &render(&set(0.25)?)?) < 1e-6);
    Ok(())
}
#[test]
fn a_steady_climb_through_the_end_has_no_step() -> Result<()> {
    // A ramp that turns the phase once more in the same second, so that it runs
    // at twice its speed.
    let mut s = phase()?;
    let set = [("Rate", 1.), ("Shape", 2.), ("Range", 1.)];
    let m = add(&mut s, TRACK, make(Kind::Lfo, &set))?;
    assign(&mut s, TRACK, m, 0, &OFFSET, 1.)?;
    around(&mut s, TRACK, m, true);
    let y = left(&render(&s)?);
    let gain = left(&render(&phase()?)?)[24_000] / 0.5;
    for (i, v) in y.iter().enumerate().take(47_000).skip(100) {
        let want = (2. * i as f32 / 48_000.).fract();
        let off = (v / gain - want).abs();
        assert!(off.min(1. - off) < 1e-3, "{i}: {} and {want}", v / gain);
    }
    Ok(())
}
#[test]
fn a_modulator_turns_the_phase_of_another_one_around() -> Result<()> {
    let song = |phase: f32, by: f32, round: bool| -> Result<Session> {
        let mut s = steady(48_000)?;
        let set = [("Rate", 3.), ("Phase", phase)];
        let lfo = add(&mut s, TRACK, make(Kind::Lfo, &set))?;
        assign(&mut s, TRACK, lfo, 0, &Param::Volume, 0.4)?;
        if by != 0. {
            let at = Kind::Lfo.specs().iter().position(|s| s.name == "Phase");
            let to = modulation::all(&s, TRACK).unwrap().get(lfo).unwrap();
            let to = to.address(at.unwrap());
            let m = add(&mut s, TRACK, make(Kind::Macro, &[("Value", 1.)]))?;
            assign(&mut s, TRACK, m, 0, &to, by)?;
            around(&mut s, TRACK, m, round);
        }
        Ok(s)
    };
    let want = render(&song(0.35, 0., false)?)?;
    assert!(apart(&render(&song(0.75, 0.6, true)?)?, &want) < 1e-5);
    let stopped = render(&song(0.75, 0.6, false)?)?;
    assert!(apart(&stopped, &render(&song(1., 0., false)?)?) < 1e-5);
    assert!(apart(&stopped, &want) > 0.01);
    Ok(())
}
#[test]
fn a_root_goes_on_from_b_to_c() -> Result<()> {
    let song = |root: i16, by: f32, round: bool| -> Result<Session> {
        let mut q = Sequence::new(120, 1);
        q.notes = [60u8, 61, 63, 66]
            .iter()
            .enumerate()
            .map(|(i, &key)| Note {
                tick: i as u32 * 240,
                key,
                len: 200,
                velocity: 100,
                expression: Default::default(),
                ops: Default::default(),
            })
            .collect();
        let mut fx = notefx::Device::new(notefx::Kind::Scale);
        let specs = notefx::Kind::Scale.specs();
        let at = specs.iter().position(|s| s.name == "Root").unwrap();
        fx.values[at] = root;
        q.fx = notefx::Chain(vec![fx]);
        let mut s = Session {
            master: 1.,
            tracks: vec![session::sequence_track(
                "Notes".into(),
                q,
                Voice::Sine,
                0,
                &[],
            )?],
            ..Session::default()
        };
        if by != 0. {
            let to = list(&s, TRACK)
                .into_iter()
                .find(|p| matches!(p, Param::Notes { param, .. } if *param as usize == at));
            let m = add(&mut s, TRACK, make(Kind::Macro, &[("Value", 1.)]))?;
            assign(&mut s, TRACK, m, 0, &to.unwrap(), by)?;
            around(&mut s, TRACK, m, round);
        }
        Ok(s)
    };
    // From A sharp five notes up is D sharp.
    let want = render(&song(3, 0., false)?)?;
    assert!(render(&song(10, 5. / 11., true)?)? == want);
    let stopped = render(&song(10, 5. / 11., false)?)?;
    assert!(stopped == render(&song(11, 0., false)?)?);
    assert!(stopped != want);
    Ok(())
}
#[test]
fn what_goes_around_is_the_same_on_every_number_of_threads() -> Result<()> {
    let mut s = super::later::everything()?;
    let other = phase()?.tracks.remove(0);
    s.tracks.push(other);
    let owner = Owner::Track(s.tracks.len() - 1);
    let fast = add(&mut s, owner, make(Kind::Lfo, &[("Rate", 5.)]))?;
    let slow = add(&mut s, owner, make(Kind::Random, &[("Rate", 9.)]))?;
    let phase = modulation::all(&s, owner).unwrap().get(fast).unwrap();
    let phase = phase.address(
        Kind::Lfo
            .specs()
            .iter()
            .position(|s| s.name == "Phase")
            .unwrap(),
    );
    assign(&mut s, owner, fast, 0, &OFFSET, 0.8)?;
    assign(&mut s, owner, slow, 0, &OFFSET, -0.7)?;
    assign(&mut s, owner, slow, 0, &phase, 0.9)?;
    around(&mut s, owner, fast, true);
    around(&mut s, owner, slow, true);
    assert!(render(&s)?.iter().all(|x| x.is_finite()));
    assert!(assert_same(&s, 5, 30_000, 1)?);
    Ok(())
}
#[test]
fn a_switch_without_effect_changes_nothing() -> Result<()> {
    // On settings whose ends do not meet it is not read.
    let mut s = super::later::everything()?;
    let plain = render(&s)?;
    for owner in [TRACK, Owner::Track(1)] {
        let all = modulation::all(&s, owner).unwrap();
        let ids: Vec<u16> = all.list.iter().map(|m| m.id).collect();
        ids.iter().for_each(|id| around(&mut s, owner, *id, true));
    }
    assert!(render(&s)? == plain);
    Ok(())
}

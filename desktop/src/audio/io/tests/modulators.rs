// SPDX-License-Identifier: GPL-3.0-or-later
//! A voltage that comes in as a source of modulation: through a drawn curve,
//! on routes that come round, from where a curve of a clip stands.
use super::{gear::note, modules::*, volts::*, *};
use crate::audio::{
    automation::{self as auto, Owner, Param, Point, Shape},
    clip_tests::readers,
    curves::{places, Drawing},
    modular::Kind as Unit,
    modulation::{self, assign, Home, Input, Kind as Mover, Modulator},
};

const TRACK: Owner = Owner::Track(0);
const FULL: u64 = 24_000;
/// How far two phases are from each other, whichever way is shorter.
fn off(a: f32, b: f32) -> f32 {
    let d = (a - b).rem_euclid(1.);
    d.min(1. - d)
}

/// A clip of one bar that goes round and round has a curve for a phase, and
/// what gear sends leads the phase on from there. Over its end it comes in at
/// the other one, or stops there. A drawn curve in between changes the voltage.
#[test]
fn a_voltage_leads_a_phase_around_from_where_a_curve_stands() -> Result<()> {
    // The voltage, whether it goes through a curve, and what that makes of it.
    for (volts, drawn, becomes) in [(0.5, false, 0.5), (-0.5, false, -0.5), (0.5, true, -0.75)] {
        for round in [false, true] {
            let what = format!("{volts} {drawn} {round}");
            let mut s = readers::clips(false)?;
            let turn = unit(Unit::SharedPhase, &[]);
            let place = Unit::SharedPhase.info().params;
            let offset = place.iter().position(|p| p.name == "Offset").context("none")?;
            let out = [("Output", to(4)), ("Range", 1.), ("Smooth", 0.05)];
            s.tracks[0].lane.modular = patch(
                vec![turn, unit(Unit::VoltsOut, &out)],
                &[(0, 0, 1, 0)],
            );
            // One turn a second.
            s.tracks[0].lane.modular.nodes[0].params[0] = 2.;
            let phase = Param::Node {
                node: s.tracks[0].lane.modular.nodes[0].id,
                kind: Unit::SharedPhase,
                param: offset as u8,
            };
            let line = vec![
                Point::new(0, 0.25, Shape::Hold),
                Point::new(FULL / 2, 0.75, Shape::Hold),
            ];
            auto::store(&mut s, Owner::Clip(0, 0), &phase, line)?;
            let m = Modulator::new(Mover::VoltIn, Home::Track)
                .with(&[("Input", to(1)), ("Smooth", 0.05)]);
            let all = modulation::all_mut(&mut s, TRACK).context("no place")?;
            let mut id = all.add(m)?;
            if drawn {
                let mut m = Modulator::new(Mover::Reshape, Home::Track);
                m.inputs[0] = Some(Input {
                    modulator: id,
                    output: 0,
                });
                // The curve window writes it. Three quarters of the way are an
                // eighth of the height.
                let at = |at, level| curves_dot(at, level);
                let shape = vec![at(0., 1.), at(0.75, 0.125), at(1., 0.)];
                places::to_modulator(&mut m, &Drawing::new(false, shape))?;
                id = all.add(m)?;
            }
            assign(&mut s, TRACK, id, 0, &phase, 1.)?;
            let all = modulation::all_mut(&mut s, TRACK).context("no place")?;
            let routes = &mut all.get_mut(id).context("none")?.routes;
            routes.iter_mut().for_each(|r| r.around = round);
            s.check_whole()?;
            assert_eq!(bay::needs(&s), [s.tracks[0].lane.name.clone()]);
            let d = taped(8, 2, 256);
            d.bench().air = Some(Box::new(move |_, c| if c == 1 { volts } else { 0. }));
            let end = s.tracks[0].clip_ends()[0] as usize;
            let from = heard(&d, &s, 0, false, end + 30_000)?;
            let y = wire(&d, 4);
            let mut met = 0;
            for n in (16_000..end - 200).step_by(37) {
                let at = n as u64 % FULL;
                if at < 200 || at.abs_diff(FULL / 2) < 200 {
                    continue;
                }
                let stands: f32 = if at < FULL / 2 { 0.25 } else { 0.75 };
                let want = match round {
                    true => (stands + becomes).rem_euclid(1.),
                    false => (stands + becomes).clamp(0., 1.),
                };
                let turned = n as f32 / 48_000. + want;
                // Close to its end the phase jumps.
                if off(turned, 0.) < 5e-3 {
                    continue;
                }
                let y = y[from + n];
                assert!(off(y, turned) < 2e-3, "{what}, {n}: {y} for {}", turned.fract());
                met += 1;
            }
            assert!(met > 500, "{what}");
        }
    }
    Ok(())
}
fn curves_dot(at: f64, level: f64) -> crate::audio::curves::Dot {
    crate::audio::curves::Dot::new(at, level, crate::audio::curves::Line::Straight)
}

/// No module for gear runs once for each voice, since a connector has only one
/// voltage. What voices send there is added up, and a pitch is the newest one.
#[test]
fn modules_for_gear_run_once_for_all_voices() -> Result<()> {
    for kind in Unit::ALL.iter().copied().filter(|k| k.gear()) {
        let mut nodes = vec![unit(Unit::Note, &[]), unit(kind, &[])];
        let mut cables = vec![];
        if !kind.info().ins.is_empty() {
            cables.push((0, 0, 1, 0));
        }
        // What it puts out is there once, too, and a voice can take it.
        if !kind.info().outs.is_empty() {
            nodes.push(unit(Unit::Slew, &[]));
            cables.push((1, 0, 2, 0));
        }
        let p = patch(nodes, &cables);
        assert_eq!(&p.voiced()[..2], [true, false], "{kind:?}");
        assert!(p.voiced()[2..].iter().all(|v| !v), "{kind:?}");
        // Nor without a cable: no pitch of a note stands in for one.
        assert_eq!(patch(vec![unit(kind, &[])], &[]).voiced(), [false], "{kind:?}");
    }
    // Two notes at once, and one of them goes on alone.
    let notes = vec![note(0, 960, 48, 127), note(240, 240, 55, 127)];
    let mut t = gear::melody(notes, vec![]);
    let volts = |c| [("Output", to(c)), ("Range", 0.25), ("Smooth", 0.05)];
    t.lane.modular = patch(
        vec![
            unit(Unit::Note, &[]),
            unit(Unit::VoltsOut, &volts(4)),
            unit(Unit::PitchVoltsOut, &[("Output", to(5)), ("Full scale", 5.)]),
            unit(Unit::PitchVoltsOut, &[("Output", to(6)), ("Full scale", 5.)]),
            unit(Unit::GearOut, &[("Output", to(7)), ("Gain", -20.)]),
        ],
        &[(0, 1, 1, 0), (0, 0, 2, 0), (0, 1, 4, 0)],
    );
    t.lane.modular.voices = 4;
    let s = song(vec![t]);
    let d = taped(8, 2, 256);
    let at = heard(&d, &s, 0, false, 80_000)?;
    let told = |c: usize, tick: usize| wire(&d, c)[at + tick * 50];
    let pitch = |key: f32| (key - 36.) / 12. / 5.;
    for (tick, sum, key) in [(200, 1., 48.), (400, 2., 55.), (900, 1., 48.)] {
        assert!((told(4, tick) - sum * 0.25).abs() < 1e-3, "{tick} {}", told(4, tick));
        assert!((told(5, tick) - pitch(key)).abs() < 1e-4, "{tick} {}", told(5, tick));
        // Without a cable it stays at the middle C.
        assert!((told(6, tick) - pitch(60.)).abs() < 1e-4, "{tick} {}", told(6, tick));
        assert!((told(7, tick) - sum * 0.1).abs() < 1e-3, "{tick} {}", told(7, tick));
    }
    Ok(())
}

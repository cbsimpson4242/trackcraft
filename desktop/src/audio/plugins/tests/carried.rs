// SPDX-License-Identifier: GPL-3.0-or-later
//! Curves that notes and events carry for a parameter of a hosted plug-in.
use super::*;
use crate::{
    audio::{
        automation::{self, Owner, Param, Point, Shape},
        tests::render,
    },
    session::{
        self,
        carried::{Carry, Change, Trace},
        events::{Op, LEAD},
        stretch::Progress,
        takes::Place,
        Session,
    },
};

#[test]
fn events_and_notes_reach_parameters_of_plugins() -> Result<()> {
    const LEN: u64 = 24_000;
    let track = Owner::Track(0);
    for (format, flags) in [
        ("clap", &[][..]),
        ("vst3", &[]),
        ("clap", &["-DSYNTH=0"]),
    ] {
        let dir = setup();
        let plugin = Plugin::approve(&build(dir.path(), format, flags))?;
        let mut s = Session {
            master: 1.,
            ..Session::default()
        };
        let synth = plugin.instrument();
        if synth {
            let mut q = session::Sequence::new(120, 1);
            q.notes = vec![session::Note {
                tick: 0,
                key: 64,
                len: session::BAR,
                velocity: 127,
                expression: Default::default(),
                ops: Default::default(),
            }];
            let v = session::Voice::Sine;
            s.tracks
                .push(session::sequence_track("Key".into(), q, v, 0, &[])?);
        } else {
            s.tracks.push(session::create("Level".into(), |w| {
                for _ in 0..LEN * 4 {
                    // Both sides of twice as long as the first event.
                    w.write_sample(0.5f32)?;
                }
                Ok(())
            })?);
        }
        let param = Param::Plugin {
            plugin: plugin.id().into(),
            id: 7,
        };
        let l = &mut s.tracks[0].lane;
        l.volume = 1.;
        l.plugin = Some(plugin);
        let rest = automation::read(&s, track, &param).context("no value")?;
        // Up by a fifth of its range over a quarter of a second, and it stays.
        let up = Trace {
            amount: 0.2,
            seconds: true,
            len: 12_000,
            points: vec![
                Point::new(0, 0.5, Shape::Linear),
                Point::new(12_000, 1., Shape::Linear),
            ],
            ..Trace::new(param.clone(), String::new())
        };
        let c = Carry::new(vec![up], false)?;
        let mut a = s.clone();
        if synth {
            let q = a.tracks[0].lane.sequence.as_mut().unwrap();
            q.notes[0].expression.carry = c;
        } else {
            let quiet = Progress::default();
            let cut = Op::Split(vec![LEAD + LEN], None);
            a.edit_events(0, Place::Clip(0), &[0], &cut, &quiet)?;
            a.edit_events(0, Place::Clip(0), &[0], &Op::Carry(Change::All(c)), &quiet)?;
        }
        let mut b = s.clone();
        let mut line = vec![
            Point::new(0, rest, Shape::Linear),
            Point::new(12_000, rest + 0.2, Shape::Hold),
        ];
        if !synth {
            line.push(Point::new(LEN, rest, Shape::Hold));
        }
        automation::store(&mut b, track, &param, line)?;
        let (x, y, z) = (render(&a)?, render(&b)?, render(&s)?);
        let far = |a: &[f32], b: &[f32], from: usize| {
            let all = a.iter().zip(b).skip(from * 2);
            all.map(|(a, b)| (a - b).abs()).fold(0., f32::max)
        };
        // It comes a tick of sixteen frames after the curve, and a step of
        // that one takes as long. In one of the formats a step is a line from
        // where the block begins, as with every modulator.
        let lead = if format == "vst3" { 256 } else { 64 };
        let edge = (LEN - lead) as usize * 2..(LEN + 64) as usize * 2;
        let (mut x, mut y) = (x, y);
        if !synth {
            x[edge.clone()].fill(0.);
            y[edge].fill(0.);
        }
        let worst = far(&x, &y, 0);
        assert!(worst < 5e-3, "{format} {flags:?}: {worst}");
        assert!(far(&x, &z, 0) > 0.05, "{format} {flags:?} is not moved");
        if !synth {
            assert!(far(&x, &z, LEN as usize + 64) < 1e-6);
        }
    }
    Ok(())
}

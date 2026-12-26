// SPDX-License-Identifier: GPL-3.0-or-later
//! Modulators on the parameters of hosted plug-ins.
use super::*;
use crate::{
    audio::{
        automation::{self, Owner, Param, Point, Shape},
        modulation::{all_mut, assign, Home, Kind, Modulator},
        tests::render,
    },
    session::{self, Session},
};

#[test]
fn modulators_reach_plugins_like_a_curve_does() -> Result<()> {
    const LEN: u64 = 5000;
    let track = Owner::Track(0);
    for (format, flags) in [
        ("clap", &[][..]),
        ("clap", &["-DACTUAL_DELAY"]),
        ("vst3", &[]),
        ("clap", &["-DSYNTH=0"]),
    ] {
        let dir = setup();
        let plugin = Plugin::approve(&build(dir.path(), format, flags))?;
        let mut s = Session {
            master: 1.,
            ..Session::default()
        };
        if plugin.instrument() {
            // One key held from the start: its velocity is the signal.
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
                for _ in 0..LEN * 2 {
                    w.write_sample(0.5f32)?;
                }
                Ok(())
            })?);
        }
        let l = &mut s.tracks[0].lane;
        l.volume = 1.;
        l.clips[0].len = LEN;
        let param = Param::Plugin {
            plugin: plugin.id().into(),
            id: 7,
        };
        l.plugin = Some(plugin);
        let rest = automation::read(&s, track, &param).context("no value")?;
        let macros = |s: &mut Session, value: f32| -> Result<u16> {
            let m = Modulator::new(Kind::Macro, Home::Plugin).with(&[("Value", value)]);
            all_mut(s, track).unwrap().add(m)
        };
        // Steady: the same as a flat curve in that place.
        let mut a = s.clone();
        let id = macros(&mut a, 1.)?;
        assign(&mut a, track, id, 0, &param, 0.2)?;
        let mut b = s.clone();
        let flat = vec![Point::new(0, rest + 0.2, Shape::Linear)];
        automation::store(&mut b, track, &param, flat)?;
        let (x, y) = (render(&a)?, render(&b)?);
        let worst = x.iter().zip(&y).map(|(a, b)| (a - b).abs());
        assert!(worst.fold(0., f32::max) < 1e-6, "{format} {flags:?}");
        assert!(x.iter().any(|x| x.abs() > 0.1));
        // Moving: the macro on a curve moves it as the curve itself would.
        let line = |from: f32, to: f32| {
            vec![
                Point::new(0, from, Shape::Linear),
                Point::new(4096, to, Shape::Linear),
            ]
        };
        let mut a = s.clone();
        let id = macros(&mut a, 0.)?;
        assign(&mut a, track, id, 0, &param, 0.2)?;
        let value = all_mut(&mut a, track).unwrap().list[0].address(0);
        automation::store(&mut a, track, &value, line(0., 1.))?;
        let mut b = s.clone();
        automation::store(&mut b, track, &param, line(rest, rest + 0.2))?;
        let (x, y) = (render(&a)?, render(&b)?);
        // It comes one tick of sixteen frames after the curve.
        let worst = x.iter().zip(&y).map(|(a, b)| (a - b).abs());
        let worst = worst.fold(0., f32::max);
        assert!(
            worst < 0.2 * 4. * 40. / 4096.,
            "{format} {flags:?}: {worst}"
        );
        assert!(s.tracks[0].lane.modulation.is_empty());
    }
    Ok(())
}

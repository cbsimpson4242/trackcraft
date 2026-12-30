// SPDX-License-Identifier: GPL-3.0-or-later
//! Curves over the parameters of hosted plug-ins.
use super::*;
use crate::{
    audio::{
        automation::{self, Layer, Owner, Param, Point, Shape},
        tests::render,
    },
    session::{self, Session},
};

/// A plug-in gets the value that comes out of all curves of a parameter, at the
/// same frames as if one curve had it.
#[test]
fn plugins_get_what_all_curves_of_a_parameter_come_to() -> Result<()> {
    const LEN: u64 = 5000;
    let track = Owner::Track(0);
    let line = |all: &[(u64, f32)]| -> Vec<Point> {
        let all = all.iter();
        all.map(|&(at, v)| Point::new(at, v, Shape::Linear))
            .collect()
    };
    for (format, flags) in [
        ("clap", &["-DACTUAL_DELAY"][..]),
        ("clap", &[]),
        ("vst3", &[]),
        ("vst3", &["-DSINGLE"]),
    ] {
        let dir = setup();
        let plugin = Plugin::approve(&build(dir.path(), format, flags))?;
        let mut s = Session {
            master: 1.,
            ..Session::default()
        };
        s.tracks.push(session::create("Level".into(), |w| {
            for _ in 0..LEN * 2 {
                w.write_sample(0.5f32)?;
            }
            Ok(())
        })?);
        let param = Param::Plugin {
            plugin: plugin.id().into(),
            id: 7,
        };
        let l = &mut s.tracks[0].lane;
        l.volume = 1.;
        l.plugin = Some(plugin);
        assert!(!automation::list(&s, track)
            .iter()
            .any(|p| p.layer().is_some()));
        let up = param.kind(Some(Layer::Add));
        let down = param.kind(Some(Layer::Scale));
        // Each frame with a corner in one of them has one in the sum as well.
        let mut one = s.clone();
        automation::store(
            &mut one,
            track,
            &param,
            line(&[(0, 0.1), (2_000, 0.5), (4_000, 0.3)]),
        )?;
        let mut two = one.clone();
        automation::store(&mut two, track, &up, line(&[(1_000, 0.5), (3_000, 0.7)]))?;
        automation::store(&mut two, track, &down, line(&[(0, 0.5)]))?;
        let sum = [
            (0, 0.05),
            (1_000, 0.15),
            (2_000, 0.45),
            (3_000, 0.6),
            (4_000, 0.55),
        ];
        automation::store(&mut one, track, &param, line(&sum))?;
        let (a, b) = (render(&one)?, render(&two)?);
        assert!(a.iter().any(|x| x.abs() > 0.5));
        for (i, (a, b)) in a.iter().zip(&b).enumerate() {
            assert!(
                (a - b).abs() < 1e-5,
                "{format} {flags:?} {}: {b} for {a}",
                i / 2
            );
        }
        // Over the knob alone.
        let knob = automation::read(&s, track, &param).context("no value")?;
        let mut flat = s.clone();
        automation::store(&mut flat, track, &param, line(&[(0, knob * 0.5 + 0.2)]))?;
        automation::store(&mut s, track, &up, line(&[(0, 0.6)]))?;
        automation::store(&mut s, track, &down, line(&[(0, 0.5)]))?;
        let (a, b) = (render(&flat)?, render(&s)?);
        for (i, (a, b)) in a.iter().zip(&b).enumerate() {
            assert!(
                (a - b).abs() < 1e-5,
                "{format} {flags:?} {}: {b} for {a}",
                i / 2
            );
        }
    }
    Ok(())
}

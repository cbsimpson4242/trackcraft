// SPDX-License-Identifier: GPL-3.0-or-later
//! Launched clips that play a modular patch, with curves of their own on its
//! nodes, and prints of such performances.
use super::{notes::*, *};
use crate::audio::{
    automation::{self, Owner, Param, Point, Shape},
    mastering,
    modular::{Kind, Patch},
    patching, stems,
};

fn node(s: &Session, track: usize, kind: Kind, name: &str) -> Param {
    let p = &s.tracks[track].lane.modular;
    let n = p.nodes.iter().find(|n| n.kind == kind).unwrap();
    let param = kind.info().params.iter().position(|s| s.name == name);
    Param::Node {
        node: n.id,
        kind,
        param: param.unwrap() as u8,
    }
}
/// A patch on two of the three tracks of the stage. Clips in every other slot
/// move the filter or the level, and one curve lies on the track itself.
fn dressed(any: &mut impl FnMut(u64) -> u64) -> Result<Session> {
    let mut s = full_stage()?;
    s.tracks[0].lane.modular = Patch::preset(0);
    s.tracks[1].lane.modular = Patch::preset(8);
    let first = [Kind::Filter, Kind::Ladder];
    for (i, kind) in first.into_iter().enumerate() {
        let param = node(&s, i, kind, "Cutoff");
        for (k, c) in s.tracks[i].lane.slots.iter_mut().flatten().enumerate() {
            let Some(c) = c.as_mut().filter(|_| k % 2 == i) else {
                continue;
            };
            let mut points = vec![];
            for n in 0..4 {
                let at = c.offset + c.len * n / 4;
                let shape = [Shape::Hold, Shape::Linear, Shape::Curve(0.5)][any(3) as usize];
                points.push(Point::new(at, 0.35 + any(50) as f32 / 100., shape));
            }
            c.curves.push(automation::Curve {
                param: param.clone(),
                label: String::new(),
                points,
            });
        }
        let own = vec![
            Point::new(0, 0.5, Shape::Linear),
            Point::new(200_000, 0.8, Shape::Linear),
            Point::new(500_000, 0.4, Shape::Linear),
        ];
        automation::store(&mut s, Owner::Track(i), &param, own)?;
    }
    Ok(s)
}

#[test]
fn any_performance_on_patches_prints_what_was_heard() -> Result<()> {
    for seed in 0..if cfg!(debug_assertions) { 3 } else { 10u64 } {
        let mut n = 0;
        let mut any = |most: u64| {
            n += 1;
            session::notefx::hash(seed + 90_000, n) % most
        };
        let mut s = dressed(&mut any)?;
        s.set_launch_quantum(Quantum::ALL[any(6) as usize]);
        let mut rig = Rig::new(&s, 0, false)?;
        let mut at = 0;
        for k in 0..12 {
            at += any(90_000);
            rig.run(at)?;
            let track = any(3) as usize;
            rig.send(match any(9) {
                0 => Command::Halt(Some(track)),
                1 => Command::Return(Some(track)),
                2 => Command::Launch(None, Some(any(5) as usize)),
                _ => Command::Press(track, any(5) as usize),
            });
            if k % 4 == 3 {
                // The patch is edited meanwhile, which nobody should hear.
                rig.graph
                    .patch(0, Way::default(), patching::Change::of(&s, 0)?);
            }
        }
        rig.run(at + 100_000)?;
        // Settings aim for the end of every 16 frames, which a print that ends
        // in between does not have.
        let end = (rig.heard.len() as u64 - any(2_000)) & !15;
        let loud = rig.heard.iter().fold(0f32, |m, x| m.max(x.abs()));
        assert!(loud > 0.05, "seed {seed} is silent");
        let what = format!("patches, seed {seed}");
        let printed = assert_prints_within(&s, &rig, end, false, &what, (BLEND, 3e-3))?;
        if seed == 0 {
            // Export and stems of the print are the same thing again, and a
            // track with a patch has to be bounced before it becomes audio.
            assert!(printed.written(0).is_err());
            let dir = tempdir()?;
            let path = dir.path().join("printed.stems");
            stems::render(&printed, &path, Default::default(), &Default::default())?;
            let mix = render(&printed)?;
            let mut sum = vec![0f32; mix.len()];
            for e in std::fs::read_dir(&path)? {
                let wav = hound::WavReader::open(e?.path())?;
                let x = wav
                    .into_samples::<f32>()
                    .collect::<hound::Result<Vec<_>>>()?;
                sum.iter_mut().zip(x).for_each(|(a, x)| *a += x);
            }
            assert!(sum.iter().zip(&mix).all(|(a, b)| (a - b).abs() < 1e-5));
            let bounced = mastering::bounce(&printed, 0)?;
            assert!(!bounced.lane.modular.active());
            let mut after = printed.clone();
            after.tracks[0] = bounced;
            assert!(after.written(0).is_ok());
            let again = render(&after)?;
            assert!(again.iter().zip(&mix).all(|(a, b)| (a - b).abs() < 1e-4));
        }
    }
    Ok(())
}

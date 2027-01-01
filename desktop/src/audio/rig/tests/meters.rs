// SPDX-License-Identifier: GPL-3.0-or-later
//! What the meters of layers and pads tell.
use super::*;
use crate::audio::within::{Within, INNER};
use session::rig::Way;

fn inner(path: &[u16], pad: Option<u8>) -> Inner {
    let way = Way::new(path);
    Inner { track: 0, way, pad }
}
/// What was heard, with the peak and the last average of each strip.
type Heard = (Vec<f32>, Vec<(f32, f32)>);
/// The mix while these are looked at, with the peak and the last average of
/// each of them.
fn watched(s: &Session, all: &[Inner], frames: usize) -> Result<Heard> {
    let mut g = Graph::new(s, 0, false)?;
    let told = Within::default();
    told.want(all);
    let (mut mix, mut out) = (vec![], [[0.; 2]; BLOCK]);
    let mut seen = vec![(0f32, 0f32); all.len()];
    // What came before anybody looked is not told.
    told.hear(&mut g.sources, 0, Rate::FILE, |_| true);
    while mix.len() < frames * 2 {
        let n = g.block(&mut out)?;
        told.hear(&mut g.sources, n, Rate::FILE, |_| true);
        for (to, who) in seen.iter_mut().zip(all) {
            let (peak, mean) = told.told(*who).context("nothing told")?;
            *to = (to.0.max(peak), mean);
        }
        mix.extend_from_slice(out[..n].as_flattened());
        if n < BLOCK {
            break;
        }
    }
    Ok((mix, seen))
}
fn near(a: f32, b: f32) {
    assert!((a - b).abs() <= 1e-5 * b.abs().max(1e-3), "{a} and not {b}");
}

#[test]
fn a_layer_tells_what_is_heard_of_it() -> Result<()> {
    let mut deep = Rig::new(Kind::Layers);
    deep.cells.clear();
    let mut soft = layer("Soft", Voice::Square);
    (soft.volume, soft.pan) = (0.4, 0.5);
    deep.add(soft);
    let mut group = layer("Group", Voice::Sine);
    group.rig = Some(Box::new(deep));
    let lanes = vec![layer("A", Voice::Saw), group];
    let s = of(vec![with(keys(SOME, Voice::Sine)?, Kind::Layers, lanes)]);
    let all = [inner(&[1], None), inner(&[2], None), inner(&[2, 1], None)];
    let (mix_, seen) = watched(&s, &all, 40_000)?;
    assert!(mix(&s, 40_000)? == mix_, "looking changes nothing");
    for (k, alone) in [(0, 1), (1, 0)] {
        let mut s = s.clone();
        rig(&mut s).cells[alone].lane.mute = true;
        near(seen[k].0, loud(&mix(&s, 40_000)?));
    }
    // There is nothing else in the group.
    near(seen[1].0, seen[2].0);
    assert!(seen.iter().all(|s| s.1 > 0.01 && s.1 < s.0), "{seen:?}");
    // One that is muted rests, and so does its average.
    let mut s = s.clone();
    rig(&mut s).cells[0].lane.mute = true;
    assert_eq!(watched(&s, &all, 10_000)?.1[0], (0., 0.));
    Ok(())
}
#[test]
fn a_pad_tells_what_is_heard_of_it() -> Result<()> {
    let mut t = keys(&[(36, 100), (38, 90), (36, 60), (42, 90)], Voice::Sine)?;
    let kit = instruments::factory(instruments::Kind::Drums).swap_remove(0);
    t.lane.sequence.as_mut().unwrap().play_with(kit);
    live(&mut t);
    let s = of(vec![t]);
    let pads = [0, 2, 6, 9].map(|p| inner(&[], Some(p)));
    let (mix_, seen) = watched(&s, &pads, 30_000)?;
    assert!(mix(&s, 30_000)? == mix_, "looking changes nothing");
    assert_eq!(seen[3], (0., 0.));
    for (k, key) in [36, 38, 42].into_iter().enumerate() {
        let mut s = s.clone();
        let q = s.tracks[0].lane.sequence.as_mut().unwrap();
        q.notes.retain(|n| n.key == key);
        let want = loud(&mix(&s, 30_000)?);
        assert!(want > 0.01);
        near(seen[k].0, want);
    }
    Ok(())
}
#[test]
fn only_those_in_view_are_told() {
    let w = Within::default();
    let many: Vec<_> = (0..2 * INNER as u16)
        .map(|i| inner(&[i + 1], None))
        .collect();
    w.want(&many);
    w.hear(&mut [], BLOCK, Rate::FILE, |_| true);
    let heard = |all: &[Inner]| all.iter().filter(|a| w.told(**a).is_some()).count();
    assert_eq!(heard(&many), INNER);
    // Whoever stays goes on, and the others begin.
    w.want(&many[INNER - 1..INNER + 1]);
    assert_eq!((heard(&many), heard(&many[INNER - 1..INNER])), (1, 1));
    w.hear(&mut [], BLOCK, Rate::FILE, |_| true);
    assert_eq!(heard(&many), 2);
    w.want(&[]);
    assert_eq!(heard(&many), 0);
}
#[test]
fn looking_allocates_nothing() -> Result<()> {
    let mut t = keys(&[(36, 100), (38, 90)], Voice::Sine)?;
    let kit = instruments::factory(instruments::Kind::Drums).swap_remove(0);
    t.lane.sequence.as_mut().unwrap().play_with(kit);
    live(&mut t);
    let mut g = Graph::new(&of(vec![t]), 0, true)?;
    let mut out = [[0.; 2]; BLOCK];
    let told = Within::default();
    g.block(&mut out)?;
    told.want(&[inner(&[], Some(0)), inner(&[1], None)]);
    for i in 0..40 {
        let taken = allocations(|| {
            g.block(&mut out).unwrap();
            told.hear(&mut g.sources, BLOCK, Rate::FILE, |_| true);
        });
        assert_eq!(taken, 0, "block {i}");
    }
    Ok(())
}

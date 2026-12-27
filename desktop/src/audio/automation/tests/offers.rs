// SPDX-License-Identifier: GPL-3.0-or-later
//! The value a patch gives out as a modulator like any other.
use super::*;
use crate::audio::{
    modular::{Cable, Kind as Module, Node, Patch},
    modulation::{self, assign, Home, Kind as Mover, Modulator},
    pool::Pool,
};

/// A saw that is heard, and a slow wave and a still value that are offered.
fn patch(still: f32) -> Result<(Patch, [u16; 2])> {
    let mut p = Patch {
        enabled: true,
        ..Patch::default()
    };
    let mut put = |kind, set: &[(usize, f32)]| -> Result<u16> {
        let mut n = Node::new(kind);
        for &(i, v) in set {
            n.params[i] = v;
        }
        let at = p.add(n)?;
        Ok(p.nodes[at].id)
    };
    let saw = put(Module::Saw, &[])?;
    let out = put(Module::Output, &[])?;
    let lfo = put(Module::Lfo, &[(0, 2.)])?;
    let waved = put(Module::ValueOut, &[])?;
    let flat = put(Module::Constant, &[(0, still)])?;
    let steady = put(Module::ValueOut, &[])?;
    for (from, to) in [(saw, out), (lfo, waved), (flat, steady)] {
        p.connect(Cable {
            from,
            output: 0,
            to,
            input: 0,
            amount: 1.,
        })?;
    }
    p.check()?;
    Ok((p, [waved, steady]))
}
fn song(p: Patch) -> Result<Session> {
    let mut q = Sequence::new(120, 1);
    for (tick, len) in [(0, 300), (480, 100), (700, 250)] {
        q.notes.push(Note {
            tick,
            key: 57,
            len,
            velocity: 100,
            expression: Default::default(),
            ops: Default::default(),
        });
    }
    let mut t = session::sequence_track("Patched".into(), q, Voice::Saw, 0, &[])?;
    t.lane.modular = p;
    Ok(Session {
        master: 1.,
        tracks: vec![t],
        ..Session::default()
    })
}
fn taken(node: u16) -> Modulator {
    let m = Modulator::new(Mover::Offered, Home::Track);
    m.with(&[
        ("Module", f32::from(node) + 1.),
        ("Smooth", modulation::LEAST),
    ])
}
fn moved(s: &Session, m: Modulator, to: &Param, by: f32) -> Result<Session> {
    let mut s = s.clone();
    let id = modulation::all_mut(&mut s, TRACK).unwrap().add(m)?;
    assign(&mut s, TRACK, id, 0, to, by)?;
    Ok(s)
}

#[test]
fn a_value_that_a_patch_offers_moves_what_a_macro_would() -> Result<()> {
    let (p, [waved, steady]) = patch(0.5)?;
    let s = song(p.clone())?;
    let macro_ = Modulator::new(Mover::Macro, Home::Track).with(&[("Value", 0.5)]);
    let mut heard = 0;
    for to in [
        Param::Volume,
        Param::Node {
            node: 0,
            kind: Module::Saw,
            param: 0,
        },
    ] {
        let a = render(&moved(&s, taken(steady), &to, -0.4)?)?;
        let b = render(&moved(&s, macro_.clone(), &to, -0.4)?)?;
        // It is heard two blocks late at most, and stands at nothing before.
        let late = BLOCK * 3 * 2;
        let dry = render(&s)?;
        assert!(apart(&dry[late..], &b[late..]) > 0.01, "{to:?}");
        if to == Param::Volume {
            assert!(apart(&a[late..], &b[late..]) < 1e-5, "{to:?}");
        }
        heard += usize::from(a != dry);
        // The wave goes both ways, and is another one.
        let c = render(&moved(&s, taken(waved), &to, -0.4)?)?;
        assert!(apart(&c, &a) > 0.01 && apart(&c, &dry) > 0.01, "{to:?}");
        // Without a module named, the oldest one speaks.
        let mut first = taken(0);
        first.params[0] = 0.;
        same(&render(&moved(&s, first, &to, -0.4)?)?, &c);
    }
    assert_eq!(heard, 2);
    // A module that is gone, one that is off and a patch that is off say
    // nothing.
    let quiet = render(&s)?;
    let to = Param::Volume;
    let gone = render(&moved(&s, taken(77), &to, -0.4)?)?;
    assert!(apart(&gone, &quiet) < 1e-6);
    let mut off = p.clone();
    let at = off.nodes.iter().position(|n| n.id == steady).unwrap();
    off.nodes[at].on = false;
    let off = render(&moved(&song(off)?, taken(steady), &to, -0.4)?)?;
    assert!(apart(&off, &quiet) < 1e-6);
    Ok(())
}

#[test]
fn what_a_patch_offers_is_kept_and_the_same_on_any_thread() -> Result<()> {
    let (p, [waved, steady]) = patch(0.7)?;
    let mut s = song(p)?;
    let effect = crate::audio::sound::Module::new(sound::Kind::Lowpass);
    s.tracks[0].lane.sound.enabled = true;
    s.tracks[0].lane.sound.insert(None, effect)?;
    let targets: Vec<Param> = list(&s, TRACK)
        .into_iter()
        .filter(|p| modulation::refusal(&s, TRACK, p).is_none())
        .collect();
    for (i, to) in targets.iter().enumerate().filter(|x| x.0 % 5 == 0) {
        let from = if i % 2 == 0 { waved } else { steady };
        s = moved(&s, taken(from), to, 0.2)?;
        if s.tracks[0].lane.modulation.list.len() > 8 {
            break;
        }
    }
    let want = render(&s)?;
    let dir = tempdir()?;
    let path = dir.path().join("a.tcs");
    s.save(&path, false)?;
    let again = Session::open(&path)?;
    assert_eq!(again.tracks[0].lane.modulation, s.tracks[0].lane.modulation);
    same(&render(&again)?, &want);
    // More of the same tracks, so that threads have something to share.
    let slow = cfg!(debug_assertions);
    for _ in 0..if slow { 2 } else { 5 } {
        let mut t = s.tracks[0].clone();
        t.lane.routing.id = 0;
        s.tracks.push(t);
    }
    let mut all: Vec<Vec<f32>> = vec![];
    let crews: &[usize] = if slow { &[1, 4] } else { &[1, 2, 3, 4, 8] };
    for &crew in crews {
        let mut g = Graph::new(&s, 0, false)?;
        g.pool = Pool::offline(crew);
        let mut buf = [[0.; 2]; BLOCK];
        let mut out = vec![];
        loop {
            let n = g.block(&mut buf)?;
            if n == 0 {
                break;
            }
            out.extend(buf[..n].iter().flatten());
        }
        all.push(out);
    }
    for (i, a) in all.iter().enumerate() {
        let same = a
            .iter()
            .zip(&all[0])
            .all(|(x, y)| x.to_bits() == y.to_bits());
        assert!(same && a.len() == all[0].len(), "{i}");
    }
    // Played live and exported it is the same, too.
    let (mut p, mut speaker) = Playback::prepare(&s, 0, false, RATE, 0)?;
    let heard = listen(&p, &mut speaker, usize::MAX);
    p.stop()?;
    let limited: Vec<_> = all[0].iter().map(|x| x.clamp(-1., 1.)).collect();
    same(heard.as_flattened(), &limited);
    Ok(())
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! Curves on the settings of every module of a patch, and on patches that are
//! changed while they play.
use super::*;
use crate::audio::{
    modular::{Cable, Kind, Node, Patch, Sample, Signal},
    patching,
};

/// A patch around one module: every input hears something of its own sort, and
/// every output is heard.
fn around(kind: Kind) -> Patch {
    let mut p = Patch {
        enabled: true,
        voices: 4,
        ..Patch::default()
    };
    let mut n = Node::new(kind);
    if kind == Kind::Sample {
        let pcm: Vec<f32> = (0..9000).map(|i| (i as f32 * 0.05).sin() * 0.5).collect();
        n.sample = Some(Sample::new(&pcm, RATE).unwrap());
    }
    // Node 0, so that it is found easily.
    p.add(n).unwrap();
    let sources = [
        (Signal::Audio, Kind::Saw, 0u8),
        (Signal::Control, Kind::Lfo, 0),
        (Signal::Gate, Kind::Note, 1),
        (Signal::Pitch, Kind::Note, 0),
        (Signal::Phase, Kind::Phasor, 0),
    ];
    let wire = |p: &mut Patch, from, output, to, input, amount| {
        p.connect(Cable {
            from,
            output,
            to,
            input,
            amount,
        })
        .unwrap();
    };
    let info = kind.info();
    for (i, port) in info.ins.iter().enumerate() {
        let (_, source, output) = sources.into_iter().find(|s| s.0 == port.signal).unwrap();
        let there = p.nodes[1..].iter().find(|n| n.kind == source).map(|n| n.id);
        let from = there.unwrap_or_else(|| {
            let at = p.add(Node::new(source)).unwrap();
            p.nodes[at].id
        });
        wire(&mut p, from, output, 0, i as u8, 0.7);
    }
    let end = p.add(Node::new(Kind::Output)).unwrap();
    let end = p.nodes[end].id;
    for i in 0..info.outs.len() {
        wire(&mut p, 0, i as u8, end, 0, 0.3);
    }
    if info.outs.is_empty() {
        // An end by itself. Something else has to be heard.
        let from = p.nodes[1].id;
        wire(&mut p, from, 0, end, 0, 0.3);
    }
    // The other half of a loop.
    let half = match kind {
        Kind::Send => Some(Kind::Return),
        Kind::Return => Some(Kind::Send),
        _ => None,
    };
    if let Some(half) = half {
        let at = p.add(Node::new(half)).unwrap();
        let id = p.nodes[at].id;
        if half == Kind::Return {
            wire(&mut p, id, 0, end, 0, 0.3);
        } else {
            let at = p.add(Node::new(Kind::Saw)).unwrap();
            let saw = p.nodes[at].id;
            wire(&mut p, saw, 0, id, 0, 0.3);
        }
    }
    p.check().unwrap();
    p
}
fn song(p: Patch) -> Result<Session> {
    let mut s = Session {
        master: 1.,
        ..Session::default()
    };
    let mut q = Sequence::new(300, 1);
    q.notes = [60, 67, 72]
        .into_iter()
        .enumerate()
        .map(|(i, key)| Note {
            tick: i as u32 * STEP,
            key,
            len: STEP,
            velocity: 110,
            expression: session::sequence::Expression {
                timbre: 40,
                touch: 60,
                slide: 200,
                ..Default::default()
            },
            ops: Default::default(),
        })
        .collect();
    let mut t = session::sequence_track("Notes".into(), q, Voice::Saw, 0, &[])?;
    t.lane.clips[0].len = LEN;
    t.lane.volume = 0.5;
    t.lane.modular = p;
    s.tracks.push(t);
    Ok(s)
}

#[test]
fn every_setting_of_every_module_follows_a_curve_or_says_why_not() -> Result<()> {
    let (mut moved, mut still, mut heard) = (0, 0, 0);
    let mut wrong = vec![];
    for &kind in Kind::ALL {
        let base = song(around(kind))?;
        let plain = render(&base)?;
        assert!(plain.iter().all(|x| x.is_finite()), "{kind:?}");
        for (n, spec) in kind.info().params.iter().enumerate() {
            let param = Param::Node {
                node: 0,
                kind,
                param: n as u8,
            };
            let what = format!("{kind:?} {}", spec.name);
            assert!(list(&base, TRACK).contains(&param), "{what}");
            let now = read(&base, TRACK, &param).context("no value")?;
            // Steps of a sequence are all alike.
            if n > kind_head(kind) + 1 || cfg!(debug_assertions) && n % 4 != 0 {
                continue;
            }
            if fixed(&base, TRACK, &param).is_some() {
                assert!(kind.settled(n));
                let mut kept = base.clone();
                store(&mut kept, TRACK, &param, pts(&[(0, 1. - now, LINE)]))?;
                assert!(render(&kept)? == plain, "{what}");
                still += 1;
                continue;
            }
            // Nothing is heard of points that the curve does not have.
            let spare = kind.drawn().is_some_and(|from| {
                let points = Node::new(kind).points() * modular::POINT;
                (from + 1 + points..from + 1 + modular::POINTS * modular::POINT).contains(&n)
            });
            moved += usize::from(!spare);
            let far = if info(&base, TRACK, &param).unwrap().scale.steps() > 0 {
                0.6
            } else {
                0.35
            };
            let mut set = base.clone();
            write(
                &mut set,
                TRACK,
                &param,
                if now > 0.5 { now - far } else { now + far },
            )?;
            let v = read(&set, TRACK, &param).unwrap();
            let mut moving = base.clone();
            store(&mut moving, TRACK, &param, pts(&[(0, v, LINE)]))?;
            let (a, b) = (render(&set)?, render(&moving)?);
            let error = apart(&a, &b);
            if error >= 2e-3 {
                wrong.push(format!("{what}: {error}"));
            }
            if apart(&a, &plain) > 1e-6 {
                assert!(!spare, "{what}");
                heard += 1;
            }
            let points = [(0, 0., LINE), (2000, 1., HOLD), (3500, 0.4, LINE)];
            store(&mut moving, TRACK, &param, pts(&points))?;
            assert!(render(&moving)?.iter().all(|x| x.is_finite()), "{what}");
        }
    }
    assert!(wrong.is_empty(), "{} of {moved}: {wrong:#?}", wrong.len());
    println!("{moved} settings, {heard} heard, {still} that stay");
    // An unoptimized build only looks at some of them.
    let least = if cfg!(debug_assertions) { 2 } else { 10 };
    assert!(
        still > least && heard * 2 > moved,
        "{moved} {heard} {still}"
    );
    Ok(())
}
/// Settings of a module ahead of its steps, if it has any.
fn kind_head(kind: Kind) -> usize {
    if kind.sequence() {
        modular::STEP_HEAD
    } else {
        usize::MAX - 1
    }
}

/// A patch with curves on a filter, a choice, a macro and an envelope.
fn moving() -> Result<Session> {
    let mut p = Patch::preset(8);
    let find = |p: &Patch, kind: Kind| p.nodes.iter().find(|n| n.kind == kind).map(|n| n.id);
    let filter = find(&p, Kind::Ladder).context("no filter")?;
    let at = p.add(Node::new(Kind::Macro))?;
    let knob = p.nodes[at].id;
    p.connect(Cable {
        from: knob,
        output: 0,
        to: filter,
        input: 1,
        amount: 2.,
    })?;
    let mut s = song(p)?;
    let kind = |s: &Session, node| s.tracks[0].lane.modular.node(node).unwrap().kind;
    let all = [
        (
            filter,
            0,
            vec![(0, 0.4, LINE), (2500, 0.8, HOLD), (4000, 0.3, LINE)],
        ),
        (
            knob,
            0,
            vec![(300, 0., HOLD), (1507, 0.6, LINE), (5000, 0.1, LINE)],
        ),
    ];
    for (node, param, points) in all {
        let kind = kind(&s, node);
        store(
            &mut s,
            TRACK,
            &Param::Node { node, kind, param },
            pts(&points),
        )?;
    }
    Ok(s)
}

#[test]
fn patches_with_curves_change_while_they_play() -> Result<()> {
    let s = moving()?;
    let whole = render(&s)?;
    let play = |edit: &dyn Fn(&mut Patch), at: usize| -> Result<Vec<f32>> {
        let mut graph = Graph::new(&s, 0, false)?;
        let mut out = vec![];
        let mut block = [[0.; 2]; BLOCK];
        loop {
            if out.len() == at * BLOCK * 2 {
                let mut next = s.clone();
                edit(&mut next.tracks[0].lane.modular);
                graph.patch(
                    0,
                    crate::session::rig::Way::default(),
                    patching::Change::of(&next, 0)?,
                );
            }
            let n = graph.block(&mut block)?;
            if n == 0 {
                return Ok(out);
            }
            out.extend_from_slice(block[..n].as_flattened());
        }
    };
    // Another version of the same patch has the same curves, at the same place.
    for at in [1, 7, 13] {
        let again = play(&|_| {}, at)?;
        assert!(
            apart(&again, &whole) < 2e-3,
            "{at}: {}",
            apart(&again, &whole)
        );
    }
    // An edit elsewhere in the patch leaves them alone, too.
    let more = play(
        &|p| {
            p.add(Node::new(Kind::Lfo)).unwrap();
        },
        9,
    )?;
    assert!(apart(&more, &whole) < 2e-3);
    // Without its curves the patch sounds different, so that means something.
    let mut plain = s.clone();
    plain.tracks[0].lane.curves.clear();
    assert!(apart(&render(&plain)?, &whole) > 0.02);
    // A node that is gone takes its curve along, and nothing breaks.
    let less = play(
        &|p| {
            let i = p.nodes.iter().position(|n| n.kind == Kind::Macro).unwrap();
            p.remove(i);
        },
        9,
    )?;
    assert!(less.iter().all(|x| x.is_finite()));
    assert!(apart(&less[..9 * BLOCK * 2], &whole[..9 * BLOCK * 2]) < 1e-6);
    Ok(())
}

#[test]
fn patches_follow_the_same_curve_from_anywhere_and_at_any_rate() -> Result<()> {
    let mut s = moving()?;
    for oversample in [1, 2, 4] {
        s.tracks[0].lane.modular.oversample = oversample;
        // Effects of the track's own sound have no notes that began before.
        let mut p = Patch::preset(6);
        p.oversample = oversample;
        let i = p.nodes.iter().position(|n| n.kind == Kind::Pan).unwrap();
        let param = Param::Node {
            node: p.nodes[i].id,
            kind: Kind::Pan,
            param: 0,
        };
        let mut e = steady(LEN)?;
        e.tracks[0].lane.modular = p;
        let points = [(0, 0.1, LINE), (2222, 0.9, HOLD), (4000, 0.5, LINE)];
        store(&mut e, TRACK, &param, pts(&points))?;
        let whole = render(&e)?;
        let l = left(&whole);
        // The filters of a higher rate fill up first.
        let far = (64..l.len()).max_by(|a, b| {
            let gap = |i: &usize| (l[*i] - l[*i - 1]).abs();
            gap(a).total_cmp(&gap(b))
        });
        let far = far.unwrap();
        assert!(
            (l[far] - l[far - 1]).abs() < 0.02,
            "{oversample} at {far}: {:?}",
            &l[far - 2..far + 2]
        );
        for from in [1usize, 1_000, 2_300] {
            let mut graph = Graph::new(&e, from as u64, false)?;
            let mut block = [[0.; 2]; BLOCK];
            let mut out = vec![];
            for _ in 0..6 {
                graph.block(&mut block)?;
                out.extend_from_slice(block.as_flattened());
            }
            // Rate conversion and the first tick have to settle.
            let skip = 200;
            let d = apart(&out[skip..], &whole[from * 2 + skip..][..out.len() - skip]);
            assert!(d < 2e-3, "{oversample} times, from {from}: {d}");
        }
    }
    Ok(())
}

/// Timbre and end pressure of a note reach a patch, however it is played.
#[test]
fn expression_of_every_sort_reaches_a_patch() -> Result<()> {
    let mut p = Patch {
        enabled: true,
        voices: 1,
        ..Patch::default()
    };
    p.add(Node::new(Kind::Expression))?;
    p.add(Node::new(Kind::Output))?;
    let outs = Kind::Expression.info().outs;
    let at = |name: &str| outs.iter().position(|o| o.name == name).unwrap() as u8;
    for (name, amount) in [("Timbre", 1.), ("Pressure", 0.5)] {
        p.connect(Cable {
            from: 0,
            output: at(name),
            to: 1,
            input: 0,
            amount,
        })?;
    }
    let mut s = song(p)?;
    s.tracks[0].lane.volume = 1.;
    for live in [false, true] {
        // Notes that repeat go another way into the patch.
        for n in &mut s.tracks[0].lane.sequence.as_mut().unwrap().notes {
            n.ops.chance = if live { 99 } else { 100 };
        }
        let out = left(&render(&s)?);
        let unit = out[24] / 0.403;
        assert!(unit > 0.1, "{live}: {}", out[100]);
        // Timbre from the start, and pressure on its way to 0.6.
        let len = (STEP as f64 * 60. / 300. / 480. * 48_000.) as usize;
        let near = |i: usize, want: f32| {
            let got = out[i] / unit;
            assert!((got - want).abs() < 0.02, "{live} {i}: {got} for {want}");
        };
        near(len / 2, 0.4 + 0.15);
        near(len - 40, 0.4 + 0.3);
    }
    Ok(())
}

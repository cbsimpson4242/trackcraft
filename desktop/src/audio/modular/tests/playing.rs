// SPDX-License-Identifier: GPL-3.0-or-later
//! Changes made while a patch sounds, large patches, and what the editor sees.
use super::*;
use std::sync::Arc;

/// Plays on through edits and keeps everything it played.
struct Stage {
    engine: Engine,
    out: Vec<f32>,
}
impl Stage {
    fn new(p: &Patch) -> Self {
        Self {
            engine: Engine::new(p, 120).unwrap(),
            out: vec![],
        }
    }
    fn go(&mut self, blocks: usize, events: &[(u16, u8, u8)]) {
        for b in 0..blocks {
            let at = self.out.len() / 2;
            let mut x = [0.; 512];
            let events = if b == 0 { events } else { &[] };
            self.engine.process(&mut x, events, at as u64);
            self.out.extend(x);
        }
    }
    fn swap(&mut self, p: &Patch) {
        self.engine.replace(Box::new(Engine::new(p, 120).unwrap()));
    }
}
/// Largest step between two samples of one side.
fn step(x: &[f32]) -> f32 {
    x.windows(3).map(|w| (w[2] - w[0]).abs()).fold(0., f32::max)
}

#[test]
fn edits_while_playing_make_no_click() {
    // Smooth sounds, so that any jump would show.
    let base = {
        let mut p = patch(
            &[
                (Kind::Sine, &[(2, 0.4)]),
                (Kind::Adsr, &[(0, 20.), (2, 0.8)]),
                (Kind::Vca, &[]),
                (Kind::Svf, &[(0, 900.)]),
                (Kind::LongDelay, &[(1, 90.), (6, 0.3)]),
                (Kind::Output, &[]),
            ],
            &[
                (0, 0, 2, 0, 1.),
                (1, 0, 2, 1, 1.),
                (2, 0, 3, 0, 1.),
                (3, 0, 4, 0, 1.),
                (4, 0, 5, 0, 1.),
            ],
        );
        p.voices = 4;
        p
    };
    type Edit = fn(&mut Patch);
    let edits: [(&str, Edit); 10] = [
        ("nothing", |_| {}),
        ("a setting", |p| p.nodes[3].params[0] = 300.),
        ("the pitch", |p| p.nodes[0].params[0] = 7.),
        ("a node less", |p| {
            p.remove(3);
            let c = Cable {
                from: 2,
                output: 0,
                to: 4,
                input: 0,
                amount: 1.,
            };
            p.connect(c).unwrap();
        }),
        ("a node more", |p| {
            let i = p.add(Node::new(Kind::Ladder)).unwrap();
            let id = p.nodes[i].id;
            p.cables[4].to = id;
            let c = Cable {
                from: id,
                output: 0,
                to: 5,
                input: 0,
                amount: 1.,
            };
            p.connect(c).unwrap();
        }),
        ("no cable", |p| p.cables.truncate(4)),
        ("more voices", |p| p.voices = 12),
        ("fewer voices", |p| p.voices = 1),
        ("oversampling", |p| p.oversample = 2),
        ("off", |p| p.enabled = false),
    ];
    for (what, edit) in edits {
        let mut s = Stage::new(&base);
        s.go(60, &[(0, 60, 100)]);
        let calm = step(&s.out[20000..]);
        let mut p = base.clone();
        edit(&mut p);
        s.swap(&p);
        s.go(60, &[]);
        let at = 60 * 512 - 4;
        // Around the change nothing jumps more than before it or long after.
        let calm = calm.max(step(&s.out[at + 8000..]));
        let moved = step(&s.out[at..at + 4000]);
        assert!(moved < calm * 1.3 + 0.002, "{what}: {moved} beside {calm}");
        if what == "nothing" {
            // The new version goes on exactly where the old one was.
            let mut plain = Stage::new(&base);
            plain.go(120, &[(0, 60, 100)]);
            for (a, b) in plain.out.iter().zip(&s.out) {
                near(*a, *b, 1e-6);
            }
        }
        if [
            "a setting",
            "the pitch",
            "a node less",
            "a node more",
            "more voices",
        ]
        .contains(&what)
        {
            assert!(peak(&s.out[at + 8000..]) > 0.05, "{what} goes silent");
            s.go(200, &[(0, 60, 0)]);
            assert!(!s.engine.sounding(), "{what} hangs");
        }
    }
}

#[test]
fn many_edits_in_a_row_free_nothing_while_playing() {
    let p = Patch::preset(8);
    let (tx, mut rx) = rtrb::RingBuffer::new(64);
    let mut s = Stage::new(&p);
    s.engine.discard_to(tx);
    s.go(20, &[(0, 48, 100)]);
    for _ in 0..30 {
        s.swap(&p);
        s.go(1, &[]);
    }
    s.go(4, &[]);
    // Every version but the last ended up in the bin.
    let mut old = 0;
    while rx.pop().is_ok() {
        old += 1;
    }
    assert_eq!(old, 30);
    assert!(peak(&s.out[s.out.len() - 1000..]) > 0.05);
    // A seek during the change leaves only the new version.
    s.swap(&p);
    s.engine.reset();
    assert!(rx.pop().is_ok());
}

#[test]
fn knobs_move_the_sound_at_once_and_smoothly() {
    let p = patch(
        &[(Kind::Input, &[]), (Kind::Gain, &[]), (Kind::Output, &[])],
        &[(0, 0, 1, 0, 1.), (1, 0, 2, 0, 1.)],
    );
    let mut e = Engine::new(&p, 120).unwrap();
    let mut x = vec![0.5; 512];
    e.process(&mut x, &[], 0);
    e.tweak(1, 0, -60.);
    // Out of range, not a number, or gone: ignored.
    e.tweak(1, 0, 99.);
    e.tweak(1, 0, f32::NAN);
    e.tweak(1, 7, 0.);
    e.tweak(9, 0, 0.);
    x.fill(0.5);
    e.process(&mut x, &[], 256);
    assert!(step(&x) < 0.0025 && x[0] > 0.49);
    near(x[511], 0.0005, 1e-6);
    // The end is the same as that of a new engine, for all kinds of settings.
    for (i, param, value) in [(2, 1, 900.), (8, 11, 0.), (0, 0, 3.), (27, 4, 0.2)] {
        let mut p = Patch::preset(i);
        let run_it = |p: &Patch, tweak: bool| {
            let mut e = Engine::new(p, 120).unwrap();
            let mut x = noise(4096);
            if tweak {
                e.tweak(p.nodes[3].id, param.min(p.nodes[3].params.len() - 1), value);
            }
            run(&mut e, &mut x, &[(1000, 60, 100)], 256);
            x[4000..].to_vec()
        };
        let param = param.min(p.nodes[3].params.len() - 1);
        let moved = run_it(&p, true);
        p.nodes[3].params[param] = value;
        if p.valid() {
            let fresh = run_it(&p, false);
            for (a, b) in moved.iter().zip(&fresh) {
                near(*a, *b, 0.02);
            }
        }
    }
}

#[test]
fn a_patch_grows_to_its_limits() {
    let mut p = Patch {
        enabled: true,
        voices: 32,
        ..Patch::default()
    };
    // 512 nodes in rows of eight, each hearing the four before it.
    p.add(Node::new(Kind::PitchIn)).unwrap();
    for i in 1..MAX_NODES {
        let kind = match i {
            511 => Kind::Output,
            _ => [Kind::Merge, Kind::Bias, Kind::Attenuverter, Kind::Slew][i % 4],
        };
        let at = p.add(Node::new(kind)).unwrap();
        assert_eq!(p.nodes[at].id, i as u16);
    }
    for i in 1..MAX_NODES as u16 {
        for k in 1..=4u16.min(i) {
            p.cables.push(Cable {
                from: i - k,
                output: 0,
                to: i,
                input: 0,
                amount: 0.2,
            });
        }
    }
    p.check().unwrap();
    assert!(p.cables.len() > 2000 && p.cables.len() <= MAX_CABLES);
    let now = crate::audio::pace::Watch::start();
    let mut e = Engine::new(&p, 120).unwrap();
    // Sorting and preparing happen once for each edit.
    let took = now.elapsed();
    assert!(took.as_millis() < 1500, "{took:?}");
    let mut x = [0.; 512];
    e.process(&mut x, &[(0, 72, 100), (0, 73, 100)], 0);
    assert!(peak(&x) > 0. && peak(&x) <= RAIL);
    let mut q = p.clone();
    assert!(q.add(Node::new(Kind::Add)).is_err());
    let spare = MAX_CABLES + 1 - q.cables.len();
    for k in 0..spare as u16 {
        q.cables.push(Cable {
            from: k,
            output: 0,
            to: 500,
            input: 1,
            amount: 1.,
        });
    }
    assert!(q.check().is_err());
    // All sizes of ports and settings fit.
    let most = |f: &dyn Fn(&Info) -> usize| Kind::ALL.iter().map(|k| f(k.info())).max().unwrap();
    assert_eq!(most(&|i| i.ins.len()), MAX_INS);
    assert_eq!(most(&|i| i.outs.len()), MAX_OUTS);
    assert_eq!(most(&|i| i.params.len()), MAX_PARAMS);
}

#[test]
fn nodes_run_after_what_they_hear() {
    // A chain entered backwards still passes a click within one frame.
    let n = 200u16;
    let mut p = Patch {
        enabled: true,
        ..Patch::default()
    };
    p.add(Node::new(Kind::Output)).unwrap();
    for _ in 0..n {
        p.add(Node::new(Kind::Gain)).unwrap();
    }
    p.add(Node::new(Kind::Input)).unwrap();
    for i in 0..=n {
        p.cables.push(Cable {
            from: i + 1,
            output: 0,
            to: i,
            input: 0,
            amount: 1.,
        });
    }
    p.check().unwrap();
    let order = p.plan().unwrap().order;
    assert_eq!(order[0], n as usize + 1);
    assert_eq!(order[n as usize + 1], 0);
    let mut x = vec![0.; 100];
    x[20] = 1.;
    assert_eq!(effect(&p, &x), x);
    // Closing it is refused, wherever the loop is closed.
    let mut q = p.clone();
    q.cables.push(Cable {
        from: 1,
        output: 0,
        to: 150,
        input: 0,
        amount: 1.,
    });
    assert!(q.check().unwrap_err().to_string().contains("loop"));
}

#[test]
fn pieces_move_between_patches() {
    let from = Patch::preset(8);
    let ids: Vec<u16> = from.nodes[..5].iter().map(|n| n.id).collect();
    let piece = from.piece(&ids);
    assert_eq!((piece.nodes.len(), piece.cables.len()), (5, 4));
    let mut to = Patch::preset(3);
    let before = to.clone();
    let new = to.insert(&piece, [3, -2]).unwrap();
    assert_eq!(new, [10, 11, 12, 13, 14]);
    assert_eq!(to.nodes.len(), 15);
    assert_eq!(to.cables.len(), before.cables.len() + 4);
    for (old, new) in piece.nodes.iter().zip(&new) {
        let n = to.node(*new).unwrap();
        assert_eq!(
            (n.kind, &n.params, &n.name),
            (old.kind, &old.params, &old.name)
        );
    }
    // Places move along, and stay on the canvas.
    let mut placed = piece.clone();
    placed.nodes[0].at = Some([10, 10]);
    placed.nodes[1].at = Some([MAX_PLACE, 0]);
    let new = to.insert(&placed, [3, -2]).unwrap();
    assert_eq!(to.node(new[0]).unwrap().at, Some([13, 8]));
    assert_eq!(to.node(new[1]).unwrap().at, Some([MAX_PLACE, -2]));
    // What does not fit changes nothing.
    let mut big = Patch::default();
    for _ in 0..MAX_NODES {
        big.add(Node::new(Kind::Add)).unwrap();
    }
    let kept = to.clone();
    assert!(to.insert(&big, [0, 0]).is_err());
    assert_eq!(to, kept);
}

#[test]
fn addresses_are_never_used_twice() {
    let mut p = Patch::default();
    let mut seen = std::collections::HashSet::new();
    for round in 0..40 {
        for _ in 0..3 {
            let i = p.add(Node::new(Kind::Add)).unwrap();
            assert!(seen.insert(p.nodes[i].id), "{} came back", p.nodes[i].id);
        }
        // The first, a middle one and the last, in turn.
        let i = [0, p.nodes.len() / 2, p.nodes.len() - 1][round % 3];
        p.remove(i).unwrap();
        // Also after a trip through a file.
        p = Patch::from_json(&p.to_json().unwrap()).unwrap();
    }
    p.add(Node::new(Kind::Output)).unwrap();
    p.tidy();
    let i = p.add(Node::new(Kind::Add)).unwrap();
    assert!(seen.insert(p.nodes[i].id));
}

#[test]
fn the_editor_sees_levels_and_traces() {
    let p = {
        let mut p = patch(
            &[
                (Kind::Sine, &[(2, 0.5)]),
                (Kind::Adsr, &[(0, 400.)]),
                (Kind::Vca, &[]),
                (Kind::Output, &[]),
            ],
            &[(0, 0, 2, 0, 1.), (1, 0, 2, 1, 1.), (2, 0, 3, 0, 1.)],
        );
        // Lanes follow positions, not addresses.
        p.nodes.swap(0, 3);
        p
    };
    let tap = Arc::new(Tap::default());
    let mut s = Stage::new(&p);
    s.engine.attach(tap.clone(), 2);
    s.go(40, &[(0, 69, 100)]);
    assert!(tap.read(0, 3).is_none(), "nobody watches yet");
    tap.watch(Some(2));
    s.go(40, &[]);
    let osc = tap.read(3, 0).unwrap();
    near(osc.peak, 0.5, 0.01);
    // A sine that starts with a rise through zero.
    assert!(osc.points[0].abs() < 0.04 && osc.points[20] > 0.4);
    let env = tap.read(1, 1).unwrap();
    assert!(env.points[TRACE - 1] > 0.9 && env.points[TRACE - 1] <= 1.);
    let rising = env.points.windows(2).filter(|w| w[1] > w[0]).count();
    assert!(rising > 5);
    // Levels fall back once they are read. Other nodes and tracks are none.
    assert!(tap.read(3, 0).unwrap().peak == 0.);
    assert!(tap.read(3, 1).is_none() && tap.read(9999, 1).is_none());
    // A new version goes on writing for the same reader.
    s.swap(&p);
    s.go(4, &[]);
    assert!(tap.read(3, 0).unwrap().peak > 0.4);
    tap.watch(Some(1));
    s.go(4, &[]);
    assert!(tap.read(3, 0).is_none());
}

/// What the curves of a held note do to a patch without an Expression node, and
/// that a patch which has one takes over what it is wired for.
#[test]
fn curves_of_notes_move_voices_smoothly_and_alike_in_any_block() {
    use crate::{audio::notes, session::expression::Lane};
    let wide = |p: &Patch| Engine::wide(p, 120, Rate::FILE, true).unwrap();
    // Movements by absolute frame, on key 69.
    let run = |p: &Patch, events: &[(usize, u8, u8)], moves: &[(usize, Lane, f32)], block| {
        let mut e = wide(p);
        let mut out = vec![0.; 48_000 * 2];
        for (i, b) in out.chunks_mut(block * 2).enumerate() {
            let at = i * block;
            let here = |f: usize| (at..at + b.len() / 2).contains(&f);
            let list: Vec<_> = events
                .iter()
                .filter(|v| here(v.0))
                .map(|v| ((v.0 - at) as u16, v.1, v.2))
                .collect();
            let moves: Vec<_> = moves
                .iter()
                .filter(|m| here(m.0))
                .map(|m| notes::Touch {
                    at: (m.0 - at) as u16,
                    key: 69,
                    lane: m.1,
                    value: m.2,
                })
                .collect();
            e.follow(&moves);
            e.process(b, &list, at as u64);
        }
        out
    };
    let on = [(100, 69, 100)];
    let moves = [
        (100, Lane::Pitch, 0.),
        (100, Lane::Gain, 1.),
        (100, Lane::Pan, 0.),
        (12_000, Lane::Pitch, 12.),
        (12_000, Lane::Gain, 0.5),
        (12_000, Lane::Pan, -1.),
        (24_000, Lane::Pressure, 1.),
        (36_000, Lane::Pan, 0.5),
    ];
    let p = sine();
    let x = run(&p, &on, &moves, 256);
    let still = run(&p, &on, &[], 256);
    assert_eq!(x[..12_000 * 2], still[..12_000 * 2], "lanes at rest");
    near(pitch(&x[13_000 * 2..23_000 * 2]), 880., 3.);
    let side = |from: usize, to: usize, ch: usize| {
        let part = x[from * 2..to * 2].iter().skip(ch).step_by(2);
        part.fold(0f32, |m, v| m.max(v.abs()))
    };
    near(side(13_000, 23_000, 0), 0.25, 0.005);
    assert_eq!(side(13_000, 23_000, 1), 0.);
    near(side(25_000, 35_000, 0), 0.5, 0.01);
    near(side(37_000, 47_000, 0), 0.25, 0.005);
    near(side(37_000, 47_000, 1), 0.5, 0.01);
    // No step where the level falls by half.
    let step = |x: &[f32]| x.windows(3).fold(0f32, |m, w| m.max((w[2] - w[0]).abs()));
    let worst = step(&x[11_990 * 2..12_100 * 2]);
    assert!(worst < step(&x[13_000 * 2..14_000 * 2]) * 2.5, "{worst}");
    for block in [1, 37, 512] {
        assert_eq!(run(&p, &on, &moves, block), x, "blocks of {block}");
    }

    // The patch puts pitch where it wants to, so the note stays in tune, and
    // pressure still sets the level.
    let mut own = p.clone();
    own.add(Node::new(Kind::Expression)).unwrap();
    let id = own.nodes.last().unwrap().id;
    own.connect(Cable {
        from: id,
        output: 0,
        to: 3,
        input: 0,
        amount: 0.1,
    })
    .unwrap();
    let up = [(100, Lane::Pitch, 12.), (100, Lane::Pressure, 1.)];
    let x = run(&own, &on, &up, 256);
    near(pitch(&x[24_000 * 2..]), 440., 60.);
    let part = &x[24_000 * 2..];
    let mean = part.iter().sum::<f32>() / part.len() as f32;
    near(mean, 0.2, 0.01);

    // One voice falls back to the key that is still down, and to its curve.
    let mut mono = p.clone();
    mono.voices = 1;
    let events = [(100, 69, 100), (10_000, 60, 100), (20_000, 60, 0)];
    let x = run(&mono, &events, &[(100, Lane::Gain, 0.25)], 256);
    let level = |a: usize, b: usize| peak(&x[a * 2..b * 2]);
    near(level(5_000, 9_000), 0.125, 0.005);
    near(level(12_000, 19_000), 0.5, 0.01);
    near(level(22_000, 40_000), 0.125, 0.005);

    // Nothing is allocated for any of it.
    let mut e = wide(&p);
    let mut out = [0.; 512];
    let many: Vec<_> = (0..256)
        .map(|at| notes::Touch {
            at,
            key: 69,
            lane: Lane::Pan,
            value: at as f32 / 256.,
        })
        .collect();
    let taken = crate::audio::device_tests::allocations(|| {
        for i in 0..40u64 {
            e.follow(&many);
            e.process(
                &mut out,
                if i == 0 { &[(0, 69, 100)] } else { &[] },
                i * 256,
            );
        }
    });
    assert_eq!(taken, 0);
}

/// Modules with a scale can take that of the project, which changes on its very
/// frame however the host cuts its blocks. A key is one for all of them.
#[test]
fn modules_follow_the_key_of_the_project_to_the_frame() {
    use crate::session::key::{Key, Tonal};
    let mut tonal = Tonal::default();
    tonal.set(0, Some(Key::new(0, 0)));
    tonal.change(1003, Some(Key::new(3, 1))).unwrap();
    tonal.change(2500, None).unwrap();
    let play = |kind: Kind, own: bool, sizes: &[usize]| -> Vec<f32> {
        let mut p = Patch {
            enabled: true,
            ..Patch::default()
        };
        for k in [Kind::Constant, kind, Kind::Output] {
            p.add(Node::new(k)).unwrap();
        }
        // Between E and F: E in C major, F in E flat minor.
        p.nodes[0].params[0] = 4.4 / 12.;
        p.nodes[1].tonal = !own;
        for (from, to, amount) in [(0, 1, 1.), (1, 2, 0.5)] {
            p.connect(Cable {
                from,
                output: 0,
                to,
                input: 0,
                amount,
            })
            .unwrap();
        }
        assert_eq!(Patch::from_json(&p.to_json().unwrap()).unwrap(), p);
        let mut e = Engine::new(&p, 120).unwrap();
        e.keyed(tonal.line());
        let (mut out, mut at) = (vec![], 0);
        let mut sizes = sizes.iter().cycle();
        while out.len() < 8000 {
            let mut x = vec![0.; sizes.next().unwrap() * 2];
            e.process(&mut x, &[], at);
            at += x.len() as u64 / 2;
            out.extend(x);
        }
        out.truncate(8000);
        out
    };
    let scale = |out: &[f32], frame: usize| out[frame * 2] / out[0];
    for kind in [Kind::Scale, Kind::NotePick] {
        let all = play(kind, false, &[256]);
        assert!(all[0] > 0.);
        // E, then F, and at last the nearest of all notes.
        assert_eq!(scale(&all, 1002), 1.);
        assert!((scale(&all, 1003) - 5. / 4.).abs() < 1e-4, "{kind:?}");
        assert!((scale(&all, 2600) - 1.).abs() < 1e-4);
        assert_eq!(play(kind, false, &[1, 77, 512, 33]), all);
        // Without the switch it has notes of its own.
        let own = play(kind, true, &[256]);
        assert!((scale(&own, 1003) - 1.).abs() < 1e-6);
    }
    // Pure ratios stand on the root of the key.
    let pure = play(Kind::RatioSnap, false, &[256]);
    let ratio = (3. / 12. + (9f32 / 8.).log2()) / (5f32 / 4.).log2();
    assert!(
        (scale(&pure, 1500) - ratio).abs() < 1e-4,
        "{}",
        scale(&pure, 1500)
    );
    // What has no scale cannot follow one, and nothing is said about it.
    let mut odd = Node::new(Kind::Saw);
    assert!(!serde_json::to_string(&odd).unwrap().contains("tonal"));
    odd.tonal = true;
    let p = Patch {
        nodes: vec![odd],
        ..Patch::default()
    };
    assert!(!p.valid());
}

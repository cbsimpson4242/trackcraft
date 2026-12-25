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
    let now = std::time::Instant::now();
    let mut e = Engine::new(&p, 120).unwrap();
    // Sorting and preparing happen once for each edit.
    assert!(now.elapsed().as_millis() < 1500, "{:?}", now.elapsed());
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

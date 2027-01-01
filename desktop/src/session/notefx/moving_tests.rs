// SPDX-License-Identifier: GPL-3.0-or-later
//! Settings of note effects that move while the notes play.
use super::*;
use crate::audio::{device_tests::allocations, modular::Patch};

fn note(tick: u32, len: u32, key: u8, velocity: u8) -> Note {
    Note {
        tick,
        key,
        len,
        velocity,
        expression: Default::default(),
        ops: Default::default(),
    }
}
/// Two bars of short, long and struck together notes, off the grid as well.
fn tune() -> Vec<Note> {
    let mut all = vec![note(0, 900, 60, 100), note(3, 400, 64, 80)];
    for i in 0..14u32 {
        let key = 48 + (i * 5 % 24) as u8;
        all.push(note(20 + i * 113, 60 + i * 23 % 300, key, 50 + i as u8 * 5));
    }
    all.sort_unstable_by_key(|n| (n.tick, n.key));
    all
}
fn plan(chain: Vec<Device>, moving: Vec<Dial>) -> Plan {
    let sections = Arc::new([Section::default()]);
    let mut q = Sequence::new(120, 1);
    q.notes = tune();
    q.fx = Chain(chain);
    assert!(q.fx.valid());
    let mut plan = Plan::new(&q, 0, Play::default(), sections);
    plan.moving = Moving(moving);
    plan.early = plan.look_ahead();
    plan
}
const END: u64 = 96_000;
const SPAN: Span = Span {
    start: 0,
    from: 0,
    to: END,
    cycle: 0,
    straight: false,
    song: Song {
        at: 0,
        lap: 0,
        from: 0,
    },
    pass: 0,
    spot: Spot {
        song: Song {
            at: 0,
            lap: 0,
            from: 0,
        },
        ahead: 0,
    },
    grid: Grid::new(Rate::FILE, 0),
};
/// All that is heard in steps of so many frames, told to stop at `close`.
fn heard(plan: &Plan, step: u64, close: Option<u64>, look: Option<Look>) -> Vec<Cue> {
    let mut pass = plan.pass(SPAN);
    let mut cues = vec![];
    let last = END + plan.tail() + 100_000;
    let mut now = 0;
    while now < last && !(pass.done() && now > END) {
        let to = now + step;
        if let Some(c) = close.filter(|c| (now..to).contains(c)) {
            pass.led(c, look, |c| cues.push(c), |_| {});
            pass.close_led(c, look);
        }
        pass.led(to, look, |c| cues.push(c), |_| {});
        now = to;
    }
    assert!(pass.done(), "never ends: {:?}", plan.fx.0);
    cues
}
/// The notes, which all have to end.
fn whole(cues: &[Cue]) -> Vec<(u64, u8, u8, u8, u64)> {
    let mut out: Vec<(u64, u8, u8, u8, u64)> = vec![];
    let mut open: Vec<(u64, usize)> = vec![];
    for c in cues {
        if c.on {
            open.push((c.id, out.len()));
            out.push((c.frame, c.key, c.velocity, c.channel, u64::MAX));
        } else if let Some(i) = open.iter().position(|o| o.0 == c.id) {
            out[open.remove(i).1].4 = c.frame;
        }
    }
    assert!(open.is_empty(), "{open:?} of {out:?} go on for ever");
    out.sort_unstable();
    out
}
/// A device whose settings do something, whichever kind it is.
fn device(kind: Kind) -> Device {
    let mut d = Device::new(kind);
    match kind {
        Kind::ChordFit => d.values[0] = 1,
        Kind::StepPlayer | Kind::Arpeggiator => {
            for (i, s) in d.pattern().iter_mut().enumerate() {
                (s.velocity, s.pitch) = (60 + (i * 37 % 100) as u8, (i * 5 % 13) as i8);
            }
        }
        _ => {}
    }
    d
}
fn dials(d: &Device, at: usize) -> Vec<Dial> {
    let own = d.settings().filter(|p| !d.settled(*p));
    own.map(|p| Dial {
        device: at,
        what: What::Setting(p),
    })
    .collect()
}

#[test]
fn addresses_reach_every_setting_and_step() {
    let mut count = 0;
    for kind in Kind::ALL {
        let mut d = Device::new(kind);
        let all: Vec<u16> = d.settings().collect();
        // Beside velocity, gate and pitch one has a chance, the other a skip.
        let steps = 4;
        // The steps of a generator have addresses behind all of these.
        let cells = (0..rows::ROWS).map(|r| d.row_steps(r) * rows::CELL.len());
        let cells = if kind == Kind::Rows { cells.sum() } else { 0 };
        let own = kind.specs().len() + kind.pattern() * steps;
        assert_eq!(all.len(), own + cells);
        for &p in &all {
            let (spec, _) = d.setting(p).unwrap();
            assert!(!d.setting_name(p).unwrap().is_empty());
            for v in [spec.min, spec.max, spec.default] {
                d.put(p, v);
                assert_eq!(d.at(p), Some(v), "{kind:?} {p}");
                assert_eq!(spec.land(spec.norm(v as f32)), v, "{kind:?} {p}");
                let back = d.at(p).unwrap() as f32;
                assert!((0. ..=1.).contains(&spec.norm(back)));
            }
            count += 1;
        }
        // Defaults again, so it is what it was, but for the room it takes.
        assert!(d.valid(), "{kind:?}");
        assert!(d.setting(PATTERN - 1).is_none() && d.at(u16::MAX).is_none());
        assert!(d.setting(kind.specs().len() as u16).is_none());
    }
    assert!(count > 300, "{count}");
}

#[test]
fn a_dial_that_stands_still_is_the_knob_it_stands_for() {
    let mut told = 0;
    for kind in Kind::ALL {
        let base = device(kind);
        let plain = heard(&plan(vec![base.clone()], vec![]), 1024, None, None);
        for dial in dials(&base, 0) {
            let What::Setting(p) = dial.what else {
                continue;
            };
            if p >= PATTERN + 8 {
                continue;
            }
            let (spec, _) = base.setting(p).unwrap();
            let mid = (spec.min as i32 + (spec.max as i32 - spec.min as i32) / 3) as i16;
            for v in [spec.min, mid, spec.max] {
                let mut set = base.clone();
                set.put(p, v);
                let want = heard(&plan(vec![set], vec![]), 1024, None, None);
                let look = |_: usize, _: u64| spec.norm(v as f32);
                let got = heard(
                    &plan(vec![base.clone()], vec![dial]),
                    1024,
                    None,
                    Some(&look),
                );
                let name = base.setting_name(p).unwrap();
                assert_eq!(whole(&got), whole(&want), "{kind:?} {name} at {v}");
                told += usize::from(whole(&want) != whole(&plain));
            }
        }
    }
    assert!(told > 100, "{told}");
}

/// Anything may move at once. What comes of it is the same in steps of any
/// size, all notes end, and nothing takes memory on the way.
#[test]
fn moving_settings_do_not_depend_on_blocks_and_let_every_note_end() {
    for (n, kind) in Kind::ALL.into_iter().enumerate() {
        for round in 0..6u64 {
            let near = Device::new(Kind::Quantize);
            let chain = match round % 3 {
                0 => vec![device(kind)],
                1 => vec![near, device(kind)],
                _ => vec![device(kind), Device::new(Kind::Echo).with(0, 1)],
            };
            let mut moving = vec![];
            for (at, d) in chain.iter().enumerate() {
                let all = dials(d, at).into_iter().enumerate();
                let some = all.filter(|(i, _)| {
                    round < 3 || hash(n as u64 * 31 + round, *i as u64).is_multiple_of(4)
                });
                moving.extend(some.map(|x| x.1).take(60));
            }
            // A new value every 40 ms, and lines in between for half of them.
            let look = |k: usize, frame: u64| {
                let at =
                    |i: u64| (hash(k as u64 + round * 1000, i) >> 40) as f32 / (1 << 24) as f32;
                let (i, x) = (frame / 1920, (frame % 1920) as f32 / 1920.);
                match k % 2 {
                    0 => at(i),
                    _ => at(i) + (at(i + 1) - at(i)) * x,
                }
            };
            let plan = plan(chain, moving);
            let want = heard(&plan, 256, None, Some(&look));
            whole(&want);
            for step in [97, 1920, 40_000] {
                let got = heard(&plan, step, None, Some(&look));
                assert_eq!(got.len(), want.len(), "{kind:?} {round} in steps of {step}");
                assert!(got == want, "{kind:?} {round} in steps of {step}");
            }
            // Told to stop early, it does so wherever blocks are.
            for close in [31_000, 63_333] {
                let want = whole(&heard(&plan, 64, Some(close), Some(&look)));
                let got = whole(&heard(&plan, 5_000, Some(close), Some(&look)));
                assert_eq!(got, want, "{kind:?} {round} closed at {close}");
            }
        }
    }
}

#[test]
fn turning_settings_takes_no_memory() {
    for kind in Kind::ALL.into_iter().filter(|k| *k != Kind::Patch) {
        let d = device(kind);
        let moving = Moving(dials(&d, 0));
        let chain = Chain(vec![d]);
        let mut engine = Engine::moving(&chain, 1, (120.into(), Rate::FILE), &moving, None);
        let mut input = vec![];
        for n in tune() {
            let (a, len) = (n.tick as Time * SUB, n.len as Time * SUB);
            let id = hash(n.tick as u64, n.key as u64);
            input.push(Event::on(a, id, n.key, n.velocity, len));
            input.push(Event::off(a + len, id));
        }
        input.sort_unstable();
        let turn = |k: usize, t: Time| (hash(k as u64, t as u64 / 6400) % 1000) as f32 / 999.;
        let taken = allocations(|| {
            let mut from = 0;
            for t in 1..600 {
                let until = t * 6 * SUB;
                let to = input.partition_point(|e| e.at < until);
                engine.run_with(&input[from..to], until, Some(&turn));
                from = to;
            }
        });
        assert_eq!(taken, 0, "{kind:?}");
    }
}

/// A module of a note patch follows its dial, and stands where that begins.
#[test]
fn modules_of_a_note_patch_move() {
    use crate::audio::modular::{Cable, Kind as Module, Node};
    let mut p = Patch::notes();
    let at = p.add(Node::new(Module::Constant)).unwrap() as u16;
    let add = p.add(Node::new(Module::Add)).unwrap() as u16;
    let pitch = *p.cables.iter().find(|c| c.input == 1).unwrap();
    p.cables.retain(|c| c.input != 1);
    let cable = |from, output, to, input| Cable {
        from,
        output,
        to,
        input,
        amount: 1.,
    };
    p.connect(cable(pitch.from, pitch.output, add, 0)).unwrap();
    p.connect(cable(at, 0, add, 1)).unwrap();
    p.connect(cable(add, 0, pitch.to, 1)).unwrap();
    let id = p.nodes[at as usize].id;
    let spec = &Module::Constant.info().params[0];
    let make = |p: &Patch| Device {
        patch: Some(Program::new(p.clone()).unwrap()),
        ..Device::new(Kind::Patch)
    };
    let dial = Dial {
        device: 0,
        what: What::Node(id, 0),
    };
    for v in [0., spec.max / 3.] {
        let mut set = p.clone();
        set.nodes[at as usize].params[0] = v;
        let want = whole(&heard(&plan(vec![make(&set)], vec![]), 1024, None, None));
        let look = |_: usize, _: u64| spec.norm(v);
        for step in [97, 1024, 9_999] {
            let plan = plan(vec![make(&p)], vec![dial]);
            assert_eq!(whole(&heard(&plan, step, None, Some(&look))), want, "{v}");
        }
    }
    let look = |_: usize, frame: u64| (frame as f32 / 10_000.).sin().abs();
    let plan = plan(vec![make(&p)], vec![dial]);
    let want = heard(&plan, 1024, None, Some(&look));
    for step in [97, 9_999] {
        assert!(heard(&plan, step, None, Some(&look)) == want, "{step}");
    }
}

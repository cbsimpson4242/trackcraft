// SPDX-License-Identifier: GPL-3.0-or-later
//! Effects, patches among them and the key of the project, all together.
use super::*;
use crate::{
    audio::modular::{Cable, Kind as Module, Node, Patch},
    session::{expression::Lane, key::Key},
};

fn sections() -> Arc<[Section]> {
    Arc::new([Section::default()])
}
fn notes(all: &[(u32, u32, u8)]) -> Vec<Note> {
    let note = |&(tick, len, key): &(u32, u32, u8)| Note {
        tick,
        key,
        len,
        velocity: 100,
        expression: Default::default(),
        ops: Default::default(),
    };
    all.iter().map(note).collect()
}
fn plan(chain: Vec<Device>, all: &[(u32, u32, u8)]) -> Plan {
    let mut q = Sequence::new(120, 2);
    q.notes = notes(all);
    q.fx = Chain(chain);
    Plan::new(&q, 0, Play::default(), sections())
}
/// In the key of C major, then of D Dorian from beat 3 on, then in none.
fn keyed(mut plan: Plan) -> Plan {
    let t = &mut plan.tonal;
    t.set(0, Some(Key::new(0, 0)));
    t.change(48_000, Some(Key::new(2, 4))).unwrap();
    t.change(96_000, None).unwrap();
    plan
}
fn patch(p: Patch) -> Device {
    Device {
        patch: Some(Program::new(p).unwrap()),
        ..Device::new(Kind::Patch)
    }
}
const SPAN: Span = Span {
    start: 0,
    from: 0,
    to: 192_000,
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
/// Everything that is heard in steps of so many frames, closed on the way.
fn heard(plan: &Plan, step: u64, close: &[u64]) -> (Vec<Cue>, Vec<Aside>) {
    let mut pass = plan.pass(SPAN);
    let (mut cues, mut asides) = (vec![], vec![]);
    let mut now = 0;
    while now < 600_000 {
        let to = now + step;
        for &c in close.iter().filter(|c| (now..to).contains(*c)) {
            pass.follow(c, |c| cues.push(c), |a| asides.push(a));
            pass.close(c);
        }
        pass.follow(to, |c| cues.push(c), |a| asides.push(a));
        now = to;
    }
    assert!(pass.done(), "never ends");
    (cues, asides)
}
/// Start, end and key of every note. All of them have to end.
fn whole(cues: &[Cue]) -> Vec<(u64, u64, u8)> {
    let mut out: Vec<(u64, u64, u8)> = vec![];
    let mut open: Vec<(u64, usize)> = vec![];
    for c in cues {
        if c.on {
            open.push((c.id, out.len()));
            out.push((c.frame, u64::MAX, c.key));
        } else if let Some(i) = open.iter().position(|o| o.0 == c.id) {
            out[open.remove(i).1].1 = c.frame;
        }
    }
    assert!(open.is_empty(), "{open:?} of {out:?} go on for ever");
    out.sort_unstable();
    out
}
const TUNE: [(u32, u32, u8); 6] = [
    (10, 100, 60),
    (130, 200, 62),
    (470, 300, 64),
    (955, 120, 65),
    (970, 200, 67),
    (1430, 300, 69),
];

#[test]
fn a_patch_between_effects_that_wait_keeps_the_places_of_all_notes() {
    let near = || Device::new(Kind::Quantize);
    let up = |by| Device::new(Kind::Transpose).with(0, by);
    let bare = plan(vec![near(), up(5), near()], &TUNE);
    let through = plan(vec![near(), patch(Patch::notes()), up(5), near()], &TUNE);
    let grid = 6_000;
    for step in [64, 1000, 24_000] {
        let want = whole(&heard(&bare, step, &[]).0);
        assert_eq!(want[0].0, 0);
        assert!(want.iter().all(|n| n.0 % grid == 0), "{want:?}");
        assert_eq!(
            whole(&heard(&through, step, &[]).0),
            want,
            "steps of {step}"
        );
    }
    // What a patch makes of the beat is not late behind an effect that waits.
    let mut p = Patch {
        enabled: true,
        ..Patch::default()
    };
    p.add(Node::new(Module::Clock)).unwrap();
    p.add(Node::new(Module::NoteOut)).unwrap();
    p.nodes[1].params[2] = 1.;
    p.connect(Cable {
        from: 0,
        output: 0,
        to: 1,
        input: 0,
        amount: 1.,
    })
    .unwrap();
    let alone = whole(&heard(&plan(vec![patch(p.clone())], &[]), 512, &[]).0);
    let late = whole(&heard(&plan(vec![near(), patch(p)], &[]), 512, &[]).0);
    assert!(alone.len() > 7);
    assert_eq!(late, alone);
}

#[test]
fn a_pass_that_is_closed_early_forgets_what_it_has_looked_at() {
    // Once and twice, in the middle of a note, right behind one that was moved
    // forward, and before anything has played.
    let ends: [&[u64]; 6] = [
        &[47_600],
        &[48_250],
        &[72_000, 48_250],
        &[72_000, 48_600],
        &[0],
        &[13_333],
    ];
    for with in [false, true] {
        for close in ends {
            let mut chain = vec![Device::new(Kind::Quantize)];
            if with {
                chain.push(patch(Patch::notes()));
            }
            chain.push(Device::new(Kind::Echo).with(0, 1));
            let plan = plan(chain, &TUNE);
            // An earlier end can only be asked for before it is reached.
            let ask = |step: u64| {
                let mut pass = plan.pass(SPAN);
                let mut cues = vec![];
                let mut close = close.to_vec();
                let first = close.iter().copied().min().unwrap();
                let mut now = 0;
                while now < 600_000 {
                    let to = now + step;
                    if (now..to).contains(&first) {
                        pass.advance(first, |c| cues.push(c));
                        close.drain(..).for_each(|c| pass.close(c));
                    }
                    pass.advance(to, |c| cues.push(c));
                    now = to;
                }
                assert!(pass.done());
                whole(&cues)
            };
            let want = ask(64);
            for step in [512, 7_001, 96_000] {
                assert_eq!(ask(step), want, "{with} {close:?} in steps of {step}");
            }
            let first = close.iter().copied().min().unwrap();
            let fresh = want.iter().filter(|n| n.0 < first).count();
            let given = TUNE.iter().filter(|n| u64::from(n.0) * 50 < first);
            assert!(fresh >= given.count(), "{close:?} {want:?}");
        }
    }
}

#[test]
fn bends_and_tunings_reach_a_patch_and_go_on_behind_it() {
    let at = |chain: Vec<Device>, ms: u64| -> f32 {
        let (cues, asides) = heard(&plan(chain, &[(0, 960, 60)]), 700, &[]);
        let on = cues.iter().find(|c| c.on).unwrap();
        let frame = ms * 48;
        let moved = asides
            .iter()
            .filter(|a| a.event.id == on.id && a.frame <= frame)
            .filter_map(|a| a.event.moved())
            .rfind(|m| m.0 == Lane::Pitch);
        let own = on
            .expression
            .at(Lane::Pitch, frame as f64 / on.glide as f64);
        on.key as f32 + moved.map_or(own, |m| m.1 as f32) / 100.
    };
    let bend = || Device::new(Kind::Bend).with(0, -5).with(3, 200);
    let third = || Device::new(Kind::Retune).with(0, 1).with(1, 8);
    let through = || patch(Patch::notes());
    for ms in [5, 50, 100, 150, 400, 900] {
        let plain = at(vec![bend()], ms);
        assert!((plain - (60. - 5. * (1. - ms as f32 / 200.).max(0.))).abs() < 0.02);
        for chain in [
            vec![bend(), through()],
            vec![bend(), through(), through()],
            vec![Device::new(Kind::Quantize), bend(), through()],
        ] {
            let y = at(chain, ms);
            assert!((y - plain).abs() < 0.05, "{ms} ms: {y} for {plain}");
        }
    }
    // However time is divided.
    let chain = vec![bend(), through(), through(), Device::new(Kind::Echo)];
    let plan = plan(chain, &TUNE);
    let all = heard(&plan, 64, &[]);
    for step in [333, 5_000, 100_000] {
        assert!(heard(&plan, step, &[]) == all, "in steps of {step}");
    }
    let pure = at(vec![third()], 100);
    assert!((pure - 60.).abs() > 0.1);
    for chain in [vec![third(), through()], vec![through(), third()]] {
        let y = at(chain, 100);
        assert!((y - pure).abs() < 0.02, "{y} for {pure}");
    }
}

#[test]
fn movements_of_a_patch_go_with_their_notes_through_other_effects() {
    // Its gain falls with the beat.
    let mut p = Patch::notes();
    p.add(Node::new(Module::BeatPhase)).unwrap();
    p.cables.retain(|c| c.input != 6);
    p.connect(Cable {
        from: 2,
        output: 0,
        to: 1,
        input: 6,
        amount: 1.,
    })
    .unwrap();
    let tune = [(0, 400, 60)];
    let moves = |after: Vec<Device>| {
        let chain = [vec![patch(p.clone())], after].concat();
        let (cues, asides) = heard(&plan(chain, &tune), 512, &[]);
        let notes: Vec<(u64, u64)> = cues
            .iter()
            .filter(|c| c.on)
            .map(|c| (c.frame, c.id))
            .collect();
        let of = |id: u64| {
            let mine = asides.iter().filter(|a| a.event.id == id);
            mine.map(|a| (a.frame, a.event.moved().unwrap().1))
                .collect::<Vec<_>>()
        };
        notes.iter().map(|n| (n.0, of(n.1))).collect::<Vec<_>>()
    };
    let plain = moves(vec![]);
    assert!(plain[0].1.len() > 200);
    // One beat is 24,000 frames.
    for (d, by) in [
        (Device::new(Kind::Delay).with(1, 11), 24_000),
        (Device::new(Kind::Quantize), 0),
        (Device::new(Kind::Quantize).with(3, 1), 0),
    ] {
        let late = moves(vec![d]);
        assert_eq!(late[0].0, by);
        let want: Vec<_> = plain[0].1.iter().map(|m| (m.0 + by, m.1)).collect();
        assert_eq!(late[0].1, want);
    }
}

#[test]
fn every_effect_that_knows_a_scale_follows_the_key_of_the_project() {
    // Every note of an octave, one after the other, in each of the three keys.
    let run: Vec<(u32, u32, u8)> = (0..36).map(|i| (i * 80, 40, 60 + (i % 12) as u8)).collect();
    let keys = |d: Device| -> Vec<Vec<u8>> {
        assert!(Chain(vec![d.clone()]).follows());
        let mut plan = plan(vec![d.clone()], &run);
        let t = &mut plan.tonal;
        t.set(0, Some(Key::new(0, 0)));
        t.change(48_000, Some(Key::new(2, 34))).unwrap();
        t.change(96_000, None).unwrap();
        let all = heard(&plan, 512, &[]).0;
        let on = all.iter().filter(|c| c.on);
        let mut out = vec![vec![]; 3];
        on.for_each(|c| out[(c.frame / 48_000) as usize].push(c.key));
        // Live keys hear the same.
        for (part, key) in [Some(Key::new(0, 0)), Some(Key::new(2, 34)), None]
            .into_iter()
            .enumerate()
        {
            let board = Arc::new(Board::default());
            board.tune(key);
            let mut e = Engine::new(&Chain(vec![d.clone()]), 0, 120);
            e.listen(board);
            let mut live = vec![];
            for k in 0..12i64 {
                let on = Event::on(k * 80 * SUB, k as u64, 60 + k as u8, 100, 0);
                let off = Event::off((k * 80 + 40) * SUB, k as u64);
                let all = e.run(&[on, off], (k + 1) * 80 * SUB);
                live.extend(all.iter().filter(|e| e.act == Act::On).map(|e| e.key));
            }
            // Its dice fall by the names of notes, which differ.
            if d.kind != Kind::Random {
                assert_eq!(live, out[part], "{:?}", d.kind);
            }
            assert!(live.iter().all(|k| key.is_none_or(|of| {
                of.has(*k as i32) || matches!(d.kind, Kind::NoteMap | Kind::StepPlayer)
            })));
        }
        out
    };
    let every: Vec<u8> = (60..72).collect();
    let major = [60, 60, 62, 62, 64, 65, 65, 67, 67, 69, 69, 71];
    // D Hirajoshi: D, E, F, A and A sharp.
    let five = [58, 62, 62, 62, 64, 65, 65, 65, 69, 69, 70, 70];
    for d in [
        Device::new(Kind::Scale).with(FOLLOW, 1),
        Device::new(Kind::ChordFit).with(0, chords::KEY),
        // Without a chord to be heard.
        Device::new(Kind::ChordFit).with(4, chords::STAY),
    ] {
        let kind = d.kind;
        let out = keys(d);
        assert_eq!(out[0], major, "{kind:?}");
        assert_eq!(out[1].len(), 12);
        assert_eq!(out[1][1..], five[1..], "{kind:?}");
    }
    let out = keys(Device::new(Kind::Scale).with(FOLLOW, 1));
    assert_eq!(out[2], every);
    // The triad of the key, D minor for the second.
    let out = keys(Device::new(Kind::ChordFit).with(0, chords::KEY).with(5, 1));
    assert_eq!(out[0], [60, 60, 60, 64, 64, 64, 67, 67, 67, 67, 72, 72]);
    assert!(out[1].iter().all(|k| [2, 5, 9].contains(&(k % 12))));
    assert_eq!(out[2], every);
    // A map from the root to the note above it.
    let out = keys(
        Device::new(Kind::NoteMap)
            .with(0, 1)
            .with(tuning::MAP_FOLLOW, 1),
    );
    assert_eq!((out[0][0], out[0][2]), (61, 62));
    assert_eq!((out[1][0], out[1][2]), (60, 63));
    assert_eq!(out[2][0], 61);
    // Pure thirds lie on the root of the key.
    let pure = Device::new(Kind::Retune).with(0, 1).with(tuning::FOLLOW, 1);
    let plan = keyed(plan(vec![pure.clone()], &[(480, 100, 64), (1440, 100, 66)]));
    for c in heard(&plan, 512, &[]).0.iter().filter(|c| c.on) {
        assert_eq!(c.expression.at(Lane::Pitch, 0.5), -14.);
    }
    assert_eq!(root_of(&pure, Some(Key::new(2, 4))), Some(2));
    // Steps count notes of the key, or semitones where there is none.
    let mut steps = Device::new(Kind::StepPlayer)
        .with(steps::LENGTH, 1)
        .with(steps::KEY, 1);
    steps.pattern()[0].pitch = 2;
    let plan = keyed(super::joint_tests::plan(
        vec![steps],
        &[(0, 60, 60), (960, 60, 64), (1920, 60, 60)],
    ));
    let on: Vec<u8> = heard(&plan, 512, &[])
        .0
        .iter()
        .filter(|c| c.on)
        .map(|c| c.key)
        .collect();
    assert_eq!(on, [64, 67, 62]);
    // Random pitches stay in the key.
    let out = keys(Device::new(Kind::Random).with(RANDOM_FOLLOW, 1));
    let has = |key: Key, all: &[u8]| all.iter().all(|k| key.has(*k as i32));
    assert!(has(Key::new(0, 0), &out[0]) && has(Key::new(2, 34), &out[1]));
    assert!(!has(Key::new(0, 0), &out[2]));
}

/// The modules of a note patch hear the same key as the effects beside it.
#[test]
fn modules_of_a_note_patch_follow_the_key_of_the_project() {
    for kind in [Module::Scale, Module::NotePick] {
        let mut p = Patch::notes();
        let at = p.add(Node::new(kind)).unwrap() as u16;
        p.nodes[at as usize].tonal = true;
        p.cables.retain(|c| c.input != 1);
        for (from, output, to, input) in [(0, 1, at, 0), (at, 0, 1, 1)] {
            p.connect(Cable {
                from,
                output,
                to,
                input,
                amount: 1.,
            })
            .unwrap();
        }
        let tune: Vec<_> = (0..30).map(|i| (i * 90, 40, 60 + (i % 12) as u8)).collect();
        let near = Device::new(Kind::Quantize).with(1, 1);
        let other = Device::new(Kind::Scale).with(FOLLOW, 1);
        assert!(Chain(vec![patch(p.clone())]).follows());
        let on = |chain: Vec<Device>| -> Vec<u8> {
            let plan = keyed(plan(chain, &tune));
            let mut all = plan.tonal.clone();
            all.set(0, None);
            let cues = heard(&plan, 333, &[]).0;
            cues.iter().filter(|c| c.on).map(|c| c.key).collect()
        };
        let want = on(vec![other.clone()]);
        assert_eq!(on(vec![patch(p.clone())]), want, "{kind:?}");
        // Behind an effect that holds its notes back as well.
        assert_eq!(on(vec![near, patch(p)]), want, "{kind:?}");
    }
}

/// What a note does by itself is not lost in a patch: off its key, sliding and
/// along curves of every lane.
#[test]
fn notes_with_an_expression_go_through_a_patch_as_they_are() {
    let mut x = Expression {
        cents: 40,
        slide: -300,
        timbre: 30,
        ..Expression::default()
    };
    let slides = x;
    x.draw(Lane::Pitch, vec![(0, 0), (30_000, 700), (u16::MAX, 100)]);
    x.draw(Lane::Pressure, vec![(0, 0), (u16::MAX, 900)]);
    x.draw(Lane::Timbre, vec![(0, -500), (u16::MAX, 500)]);
    x.draw(Lane::Gain, vec![(0, 1000), (u16::MAX, 200)]);
    x.draw(Lane::Pan, vec![(0, 0), (u16::MAX, -800)]);
    for x in [slides, x] {
        let mut plan = plan(vec![patch(Patch::notes())], &[(0, 960, 60)]);
        plan.notes[0].expression = x;
        let (cues, asides) = heard(&plan, 700, &[]);
        let on = cues.iter().find(|c| c.on).unwrap();
        for ms in [10, 200, 500, 800, 990] {
            for lane in Lane::ALL {
                let moved = asides
                    .iter()
                    .filter(|a| a.frame <= ms * 48)
                    .filter_map(|a| a.event.moved())
                    .rfind(|m| m.0 == lane);
                let own = on.expression.at(lane, 1.);
                let mut got = moved.map_or(own, |m| m.1 as f32);
                let want = x.at(lane, ms as f64 / 1000.);
                if lane == Lane::Pitch {
                    got += (on.key as f32 - 60.) * 100.;
                }
                assert!(
                    (got - want).abs() < 8.,
                    "{lane:?} at {ms}: {got} for {want}"
                );
            }
        }
    }
}
/// Live keys that are bent and tuned ahead of a patch cost no memory.
#[test]
fn live_keys_reach_a_patch_behind_a_bend_without_the_heap() {
    let chain = Chain(vec![
        Device::new(Kind::Bend).with(3, 300),
        Device::new(Kind::Retune).with(0, 1),
        patch(Patch::notes()),
        Device::new(Kind::Delay).with(1, 8),
    ]);
    let mut e = Engine::new(&chain, 1, 120);
    e.listen(Arc::new(Board::default()));
    let mut input: Vec<Event> = vec![];
    for k in 0..20i64 {
        input.push(Event::on(k * 100 * SUB, k as u64 + 1, 50 + k as u8, 90, 0));
        input.push(Event::off((k * 100 + 250) * SUB, k as u64 + 1));
    }
    input.sort_unstable();
    let (mut moved, mut on) = (0, 0);
    let taken = crate::audio::device_tests::allocations(|| {
        let mut next = 0;
        for t in 1..200 {
            let until = t * 16 * SUB;
            let to = input.partition_point(|e| e.at < until);
            for x in e.run(&input[next..to], until) {
                moved += usize::from(x.act == Act::Shape);
                on += usize::from(x.act == Act::On);
            }
            next = to;
        }
    });
    assert_eq!(taken, 0);
    assert!(on >= 20 && moved > 200, "{on} {moved}");
}

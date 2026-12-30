// SPDX-License-Identifier: GPL-3.0-or-later
//! Note effects in note effects.
use super::{
    nest::{layer, select, Mode, LAYER, LAYERS},
    *,
};
use Kind::*;

fn new(kind: Kind, set: &[(usize, i16)]) -> Device {
    let mut d = Device::new(kind);
    for &(i, v) in set {
        let s = &kind.specs()[i];
        assert!((s.min..=s.max).contains(&v), "{kind:?} {i} {v}");
        d.values[i] = v;
    }
    d
}
fn holds(kind: Kind, set: &[(usize, i16)], inside: Vec<Device>) -> Device {
    let mut d = new(kind, set);
    d.chains = vec![Chain(inside)];
    d
}
fn up(n: i16) -> Device {
    new(Transpose, &[(0, n)])
}
fn lay(set: &[(usize, i16)], inside: Vec<Device>) -> Device {
    holds(Layer, set, inside)
}
/// Some keys, a beat apart, each half a beat long.
fn keys(all: &[(u8, u8)]) -> Vec<Event> {
    let mut out = vec![];
    for (i, &(key, velocity)) in all.iter().enumerate() {
        let at = i as Time * PPQ_TIME;
        out.push(Event::on(at, i as u64 + 1, key, velocity, PPQ_TIME / 2));
        out.push(Event::off(at + PPQ_TIME / 2, i as u64 + 1));
    }
    out.push(Event::close(all.len() as Time * PPQ_TIME));
    out
}
/// All that comes out, asked for in steps.
fn run(chain: &Chain, input: &[Event], step: Time) -> Vec<Event> {
    assert!(chain.valid());
    let mut engine = Engine::new(chain, 7, 120);
    let end = input.last().unwrap().at + 64 * PPQ_TIME;
    let (mut out, mut at, mut now) = (vec![], 0, 0);
    while now < end {
        now += step;
        let n = input[at..].partition_point(|e| e.at < now);
        out.extend_from_slice(engine.run(&input[at..at + n], now));
        at += n;
    }
    assert!(out.windows(2).all(|w| w[0].at <= w[1].at));
    assert!(engine.idle());
    let on = out.iter().filter(|e| e.act == Act::On).count();
    let off = out.iter().filter(|e| e.act == Act::Off).count();
    assert_eq!(on, off);
    out
}
fn struck(out: &[Event]) -> Vec<(Time, u8, u8)> {
    let on = out.iter().filter(|e| e.act == Act::On);
    on.map(|e| (e.at, e.key, e.velocity)).collect()
}
fn pitches(out: &[Event]) -> Vec<u8> {
    struck(out).iter().map(|n| n.1).collect()
}

#[test]
fn layers_of_notes_sound_together() {
    let input = keys(&[(60, 100), (62, 80)]);
    let half = [(layer::VELOCITY, 50)];
    let all = vec![
        lay(&[], vec![up(12)]),
        lay(&half, vec![up(-12)]),
        lay(&[], vec![]),
    ];
    let both = Chain(vec![holds(Layers, &[], all.clone())]);
    let out = run(&both, &input, 1000);
    assert_eq!(
        struck(&out),
        [
            (0, 48, 50),
            (0, 60, 100),
            (0, 72, 100),
            (PPQ_TIME, 50, 40),
            (PPQ_TIME, 62, 80),
            (PPQ_TIME, 74, 80)
        ]
    );
    // Mute, solo, ranges, and a layer that is off.
    let with = |i: usize, set: &[(usize, i16)], on: bool| {
        let mut all = all.clone();
        all[i] = Device {
            on,
            ..lay(set, all[i].inside().to_vec())
        };
        pitches(&run(&Chain(vec![holds(Layers, &[], all)]), &input, 777))
    };
    assert_eq!(with(0, &[(layer::MUTE, 1)], true), [48, 60, 50, 62]);
    assert_eq!(with(0, &[(layer::SOLO, 1)], true), [72, 74]);
    assert_eq!(with(0, &[], false), [48, 60, 50, 62]);
    assert_eq!(with(0, &[(layer::LOW, 61)], true), [48, 60, 50, 62, 74]);
    assert_eq!(with(0, &[(layer::LOUD, 90)], true), [48, 60, 50, 62, 74]);
    // Without layers there are no notes, and a group is just its effects.
    assert!(run(&Chain(vec![new(Layers, &[])]), &input, 999)
        .iter()
        .all(|e| e.act == Act::Close));
    let group = Chain(vec![holds(Group, &[(0, 50)], vec![up(5), up(2)])]);
    let want = [(0, 67, 50), (PPQ_TIME, 69, 40)];
    assert_eq!(struck(&run(&group, &input, 999)), want);
}

#[test]
fn a_selector_gives_each_note_to_one_layer() {
    let input = keys(&[(60, 20), (64, 60), (67, 100), (72, 120), (36, 90), (62, 64)]);
    let ranges = [
        [
            (layer::LOW, 0),
            (layer::HIGH, 63),
            (layer::SOFT, 1),
            (layer::LOUD, 50),
        ],
        [
            (layer::LOW, 64),
            (layer::HIGH, 70),
            (layer::SOFT, 51),
            (layer::LOUD, 100),
        ],
        [
            (layer::LOW, 60),
            (layer::HIGH, 127),
            (layer::SOFT, 51),
            (layer::LOUD, 127),
        ],
    ];
    let which = |set: &[(usize, i16)], input: &[Event]| -> Vec<usize> {
        let layers = ranges.iter().enumerate();
        let layers = layers.map(|(i, r)| lay(r, vec![new(ChannelMap, &[(1, i as i16 + 1)])]));
        let chain = Chain(vec![holds(Selector, set, layers.collect())]);
        let out = run(&chain, input, 1234);
        assert_eq!(out, run(&chain, input, PPQ_TIME * 3 + 1));
        let on = out.iter().filter(|e| e.act == Act::On);
        on.map(|e| e.channel as usize).collect()
    };
    let mode = |m: Mode| (select::MODE, m as i16);
    for hand in 1..5 {
        let set = [mode(Mode::Hand), (select::LAYER, hand)];
        assert_eq!(which(&set, &input), [(hand as usize - 1).min(2); 6]);
    }
    assert_eq!(which(&[mode(Mode::Turn)], &input), [0, 1, 2, 0, 1, 2]);
    // The first that fits.
    assert_eq!(which(&[mode(Mode::Keys)], &input), [0, 1, 1, 2, 0, 0]);
    assert_eq!(which(&[mode(Mode::Velocity)], &input), [0, 1, 1, 2, 1, 1]);
    // A key that switches is not heard itself.
    let set = [mode(Mode::Switch), (select::SWITCH, 35)];
    assert_eq!(which(&set, &input), [0, 0, 0, 0, 1]);
    let mut turned = input.clone();
    turned.push(Event::control(PPQ_TIME + 5, 0, 1, 127));
    turned.push(Event::control(PPQ_TIME * 3 + 5, 0, 7, 0));
    turned.push(Event::control(PPQ_TIME * 4 + 5, 0, 1, 50));
    turned.sort_unstable();
    let set = [mode(Mode::Controller)];
    assert_eq!(which(&set, &turned), [0, 0, 2, 2, 2, 1]);
    // Chance is the same every time, and another one for another seed.
    let many = keys(&(0..200).map(|i| (40 + i % 50, 90)).collect::<Vec<_>>());
    let dice = |seed| which(&[mode(Mode::Random), (select::SEED, seed)], &many);
    let first = dice(0);
    assert_eq!(first, dice(0));
    assert_ne!(first, dice(1));
    for i in 0..3 {
        let share = first.iter().filter(|x| **x == i).count();
        assert!((40..95).contains(&share), "{share}");
    }
}

#[test]
fn held_notes_finish_or_stop() {
    let mut input = vec![
        Event::on(0, 1, 60, 100, 0),
        Event::on(PPQ_TIME, 2, 64, 100, 0),
        Event::off(PPQ_TIME * 4, 1),
        Event::off(PPQ_TIME * 5, 2),
        Event::close(PPQ_TIME * 6),
    ];
    input.sort_unstable();
    let ends = |held: i16| {
        let set = [(select::MODE, Mode::Turn as i16), (select::HELD, held)];
        let c = Chain(vec![holds(Selector, &set, vec![lay(&[], vec![]); 2])]);
        let out = run(&c, &input, 500);
        let off = out.iter().filter(|e| e.act == Act::Off);
        off.map(|e| e.at).collect::<Vec<_>>()
    };
    assert_eq!(ends(0), [PPQ_TIME * 4, PPQ_TIME * 5]);
    assert_eq!(ends(1), [PPQ_TIME, PPQ_TIME * 5]);
}

#[test]
fn a_layer_that_looks_ahead_holds_the_others_back() {
    let input = keys(&[(60, 100), (62, 100), (64, 100)]);
    let slow = new(Quantize, &[]);
    let all = vec![lay(&[], vec![slow.clone()]), lay(&[], vec![up(12)])];
    let c = Chain(vec![up(1), holds(Layers, &[], all)]);
    let wait = Chain(vec![slow]).wait();
    assert!(wait > 0);
    assert_eq!(c.wait(), wait);
    let out = run(&c, &input, 321);
    let high = struck(&out).into_iter().filter(|n| n.1 >= 73).map(|n| n.0);
    let want = (0..3).map(|i| i * PPQ_TIME + wait);
    assert!(high.eq(want));
    for step in [97, 5000, PPQ_TIME * 7] {
        assert_eq!(run(&c, &input, step), out);
    }
}

#[test]
fn effects_go_only_so_deep_and_are_counted_in_order() {
    let deep = |n: usize| (0..n).fold(up(1), |d, _| holds(Layers, &[], vec![lay(&[], vec![d])]));
    assert!(Chain(vec![deep(nest::DEEP)]).valid());
    assert!(!Chain(vec![deep(nest::DEEP + 1)]).valid());
    assert!(!Chain(vec![lay(&[], vec![])]).valid());
    assert!(!Chain(vec![holds(Layers, &[], vec![up(1)])]).valid());
    assert!(!Chain(vec![holds(Layers, &[], vec![lay(&[], vec![]); LAYERS + 1])]).valid());
    let mut c = Chain(vec![up(1), deep(2), up(3)]);
    let kinds: Vec<_> = c.all().iter().map(|d| d.kind).collect();
    let want = [
        Transpose, Layers, Layer, Layers, Layer, Transpose, Transpose,
    ];
    assert_eq!(kinds, want);
    for (i, kind) in want.into_iter().enumerate() {
        assert_eq!(c.get_mut(i).unwrap().kind, kind);
    }
    assert!(c.get_mut(want.len()).is_none());
    assert_eq!(LAYER.len(), 7);
    let text = String::from_utf8(c.to_json().unwrap()).unwrap();
    assert_eq!(Chain::from_json(text.as_bytes()).unwrap(), c);
    // What was there before says nothing new.
    let plain = String::from_utf8(Chain(vec![up(1)]).to_json().unwrap()).unwrap();
    assert!(!plain.contains("chains") && !plain.contains("name"));
}

/// Notes that overlap, and which layer each of them gets.
#[test]
fn a_selector_finds_a_layer_with_room() {
    let beat = |n: i64| n as Time * PPQ_TIME;
    // Key, beginning and end in beats.
    let notes = [
        (60, 0, 4),
        (62, 1, 9),
        (64, 2, 3),
        (65, 5, 9),
        (67, 6, 9),
        (69, 7, 9),
        (36, 8, 9),
    ];
    let mut input = vec![Event::close(beat(12))];
    for (i, (key, from, to)) in notes.into_iter().enumerate() {
        input.push(Event::on(beat(from), i as u64 + 1, key, 100, beat(to - from)));
        input.push(Event::off(beat(to), i as u64 + 1));
    }
    input.sort_unstable();
    let which = |set: &[(usize, i16)], own: [&[(usize, i16)]; 3]| -> Vec<usize> {
        let layers = own.iter().enumerate();
        let layers = layers.map(|(i, r)| lay(r, vec![new(ChannelMap, &[(1, i as i16 + 1)])]));
        let chain = Chain(vec![holds(Selector, set, layers.collect())]);
        let out = run(&chain, &input, 1234);
        assert_eq!(out, run(&chain, &input, PPQ_TIME * 3 + 1));
        // Whatever it chooses, each note ends when its key comes up.
        let off = out.iter().filter(|e| e.act == Act::Off).count();
        let on = out.iter().filter(|e| e.act == Act::On);
        let on: Vec<_> = on.map(|e| e.channel as usize).collect();
        assert_eq!(on.len(), off);
        on
    };
    let (first, next) = ((select::FREE, 1), (select::FREE, 2));
    let all: [&[(usize, i16)]; 3] = [&[]; 3];
    // 60 and 62 are held as 64 comes. 60 and 64 are gone when 65 does. From 69
    // on all are full, and the first of those with the fewest gets the note.
    assert_eq!(which(&[first], all), [0, 1, 2, 0, 2, 0, 1]);
    // Behind the one before each time, past 62 on the second layer.
    assert_eq!(which(&[next], all), [0, 1, 2, 0, 2, 0, 1]);
    // Two fit into each.
    let two = (select::ROOM, 2);
    assert_eq!(which(&[first, two], all), [0, 0, 1, 0, 1, 1, 2]);
    assert_eq!(which(&[next, two], all), [0, 1, 2, 0, 1, 2, 0]);
    // It goes before the older choice, and never stops what others play.
    let older = [first, (select::MODE, Mode::Random as i16), (select::HELD, 1)];
    assert_eq!(which(&older, all), which(&[first], all));
    // Layers that do not take the note are not asked.
    let high: &[(usize, i16)] = &[(layer::LOW, 62)];
    assert_eq!(which(&[first], [high, high, &[]]), [2, 0, 1, 1, 2, 0, 2]);
    assert!(which(&[first], [high; 3]).len() == 5);
    // Switched off is the same as not there.
    let mut c = Chain(vec![holds(Selector, &[first], vec![lay(&[], vec![up(12)]); 2])]);
    c.0[0].chains[0].0[0].on = false;
    c.0[0].chains[0].0[0].chains[0].0[0].put(0, 0);
    let keys_: Vec<u8> = struck(&run(&c, &keys(&[(60, 100)]), 999)).iter().map(|n| n.1).collect();
    assert_eq!(keys_, [72]);
}

/// One of every kind and as many more as a track is likely to need, however
/// many kinds there are, and what is said and written about it.
#[test]
fn a_chain_has_room_for_every_kind_and_more() {
    const { assert!(MAX_DEVICES >= Kind::ALL.len() + 16 && MAX_DEVICES >= 32) };
    let mut c = Chain(Kind::ALL.map(Device::new).to_vec());
    assert!(c.valid());
    c.0.resize(MAX_DEVICES, up(1));
    assert!(c.valid());
    let text = c.to_json().unwrap();
    assert_eq!(Chain::from_json(&text).unwrap(), c);
    // All of them play, one behind the other.
    let plain = Chain(vec![up(1); MAX_DEVICES]);
    let out = run(&plain, &keys(&[(40, 100)]), 999);
    assert_eq!(struck(&out)[0].1, 40 + MAX_DEVICES as u8);
    c.0.push(up(1));
    assert!(!c.valid() && c.to_json().is_err());
    assert!(Chain::full().contains(&format!(" {MAX_DEVICES} ")));
}

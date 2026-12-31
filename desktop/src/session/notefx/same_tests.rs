// SPDX-License-Identifier: GPL-3.0-or-later
//! Effects that have gained settings since, with those left alone, do to the
//! last bit what they did before. The numbers were written by the last build
//! without the new settings, from the settings that there were then.
use super::*;

/// How many settings each effect had, in the order of `Kind::ALL`.
const THEN: [usize; 24] = [
    7, 17, 5, 7, 2, 4, 4, 4, 3, 1, 2, 5, 7, 7, 11, 14, 6, 8, 6, 14, 17, 7, 16, 2,
];
struct Sum(u64);
impl Sum {
    fn add(&mut self, x: impl TryInto<i128>) {
        let x = x.try_into().unwrap_or_default();
        self.0 = hash(self.0, x as u64);
    }
    fn event(&mut self, e: &Event) {
        self.add(e.at);
        self.add(e.act as u8);
        self.add(e.id);
        self.add(e.len);
        for x in [e.key, e.velocity, e.channel] {
            self.add(x);
        }
        let s = &e.shade;
        for x in [s.cents, s.pan, s.from, s.curve.into()] {
            self.add(x);
        }
        self.add(s.wait);
        self.add(s.time);
    }
}
fn pick(seed: u64, n: u64, low: i16, high: i16) -> i16 {
    low + below(hash(seed, n), (high as i32 - low as i32 + 1) as u64) as i16
}
/// Notes one at a time, struck together and over each other, some without a
/// known length, as live keys have none.
fn input(seed: u64) -> Vec<Event> {
    let mut out = vec![];
    let mut at = 0;
    for i in 0..18u64 {
        at += [0, 0, 0, 40, 137, 260, 480][below(hash(seed, i), 7) as usize];
        let len = 20 + below(hash(seed, i + 100), 900) as Time;
        let key = 36 + below(hash(seed, i + 200), 50) as u8;
        let known = seed.is_multiple_of(2);
        let velocity = 1 + below(hash(seed, i + 300), 127) as u8;
        let id = hash(seed, i + 400);
        let len = len * SUB + 7;
        out.push(Event::on(
            at * SUB,
            id,
            key,
            velocity,
            if known { len } else { 0 },
        ));
        out.push(Event::off(at * SUB + len, id));
    }
    let end = out.iter().map(|e| e.at).max().unwrap_or(0);
    let close = if seed.is_multiple_of(3) { end / 2 } else { end };
    for e in &mut out {
        e.at = e.at.min(close);
    }
    out.retain(|e| e.act == Act::Off || e.at < close);
    out.push(Event::close(close));
    out.sort_unstable();
    out
}
fn device(kind: Kind, seed: u64) -> Device {
    let n = THEN[kind as usize];
    let mut d = Device::new(kind);
    d.values.truncate(n);
    // The defaults first, then a few settings and then all of them moved.
    for i in 0..n {
        let s = &kind.specs()[i];
        let turn = match seed % 8 {
            0 => false,
            1..=4 => pick(seed, i as u64 + 50, 0, 2) == 0,
            _ => true,
        };
        if turn && !(kind == Kind::Retune && i == 0) {
            d.values[i] = pick(seed, i as u64, s.min, s.max);
        }
    }
    if kind.pattern() > 0 && !seed.is_multiple_of(4) {
        for i in 0..kind.pattern() {
            let at = i as u64 * 10 + 1000;
            d.steps.push(Step {
                velocity: (pick(seed, at, -40, 200)).max(0) as u8,
                gate: pick(seed, at + 1, 5, 200) as u8,
                pitch: pick(seed, at + 2, -24, 24) as i8,
                ..Step::default()
            });
        }
    }
    d
}
/// What an engine says that is given notes in blocks, for one effect and with
/// an echo and a chord behind it, so that the names of its notes count.
fn told(kind: Kind) -> u64 {
    let mut sum = Sum(0);
    for seed in 0..64u64 {
        let mut chain = vec![device(kind, seed)];
        if seed % 5 == 4 {
            chain.push(device(Kind::Chord, 0));
            chain.push(device(Kind::Humanize, 0));
        }
        let chain = Chain(chain);
        assert!(chain.valid(), "{kind:?} {seed}");
        let bpm: Bpm = (60 + 7 * seed as u32).into();
        // Some of its settings move.
        let moved = (0..THEN[kind as usize] as u16)
            .filter(|p| seed % 4 == 3 && pick(seed, *p as u64 + 900, 0, 2) == 0)
            .map(|p| Dial {
                device: 0,
                what: What::Setting(p),
            });
        let moving = Moving(moved.collect());
        let turn = |k: usize, t: Time| {
            (hash(seed * 77 + k as u64, t.max(0) as u64 / 9000) % 1000) as f32 / 999.
        };
        let keys: Keys = match seed % 3 {
            0 => Arc::from([]),
            _ => Arc::from([
                (0, Some(key::Key::new(seed as u8, (seed % 40) as u8))),
                (900 * SUB, Some(key::Key::new(3, 1))),
                (1500 * SUB, None),
            ]),
        };
        let mut engine = Engine::moving(&chain, 1000 + seed, (bpm, Rate::FILE), &moving, None).keyed(keys);
        let live = seed % 7 == 6;
        if live {
            let board = Arc::new(Board::default());
            board.tune(Some(key::Key::new(2, 4)));
            board.hold(0b1001_0001);
            engine.listen(board);
        }
        let input = input(seed);
        let (mut next, mut now) = (0, 0);
        while next < input.len() || !engine.idle() {
            now += [311, 50_000, 7777][seed as usize % 3];
            let n = next + input[next..].partition_point(|e| e.at < now);
            for e in engine.run_with(&input[next..n], now, Some(&turn)) {
                sum.event(e);
            }
            next = n;
            assert!(now < 1 << 32, "{kind:?} {seed} never ends");
        }
        sum.add(chain.wait_with(&moving));
        sum.add(chain.tail_with(&moving, 1000 * SUB, unit(bpm)));
    }
    sum.0
}

const SAID: [u64; 24] = [
    0x4C953D516BA0BBAC,
    0x5B53F3C5FA0AA661,
    0x91BDCD69708690AF,
    0x1442949512797CEF,
    0xAA989422E2B0A248,
    0x689ED9D2BF909A84,
    0x39C9551C090C515D,
    0x891D778C2619020B,
    0x672DE85F608D0811,
    0x0ADD86326CE8B712,
    0x2A05E0B9D5758C34,
    0x1C8AA1EBD4EB146A,
    0xD880CE3DBB9FF33E,
    0x17D70A0D24185F74,
    0xB5F22C51E21DC31D,
    0x135A4A64CCF9B4A8,
    0x03E35AF239F937EB,
    0xA1A6FEE1EEFBFEE0,
    0xF013EF8D42B0FE94,
    0x4E0130C03896F22D,
    0x472EC45EC63B87C2,
    0x811BE88A0022A808,
    0x1BE3790725C394D1,
    0x34428D543F6FC45E,
];

#[test]
fn effects_without_their_new_settings_do_what_they_did() {
    let now = std::array::from_fn(|i| told(Kind::ALL[i]));
    for (kind, (now, then)) in Kind::ALL.iter().zip(now.iter().zip(SAID)) {
        println!("{kind:?} {now:#018X} {}", *now == then);
    }
    assert!(now == SAID, "{now:#018X?}");
}

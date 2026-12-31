// SPDX-License-Identifier: GPL-3.0-or-later
//! Several cards that are not there, each with a clock of its own that runs a
//! little too fast or too slow, callbacks that come late, and a way from the
//! callback to the cable. Time passes only when a test lets it, so ten minutes
//! take a few seconds.
use super::{super::loopback::Probe, *};
use crate::audio::exact::Exact;
use deck::{LIMIT, SETTLED};
use std::f64::consts::TAU;

/// Frames that are kept of what was played.
const KEPT: usize = 1 << 17;

/// A stream that is open.
struct Stream {
    work: Work,
    channels: usize,
    /// When it was started, and what it has done since.
    began: f64,
    turns: u64,
    broken: Box<dyn Fn() + Send>,
    /// The last frames that an output has played.
    played: Vec<f32>,
}
/// A sound card.
pub struct Fake {
    pub name: String,
    pub outs: usize,
    pub ins: usize,
    pub rates: Vec<u32>,
    pub block: usize,
    /// Parts in a million that its clock is too fast.
    pub ppm: f64,
    /// Frames between the callback and the cable that it tells of, each way.
    pub late: [f64; 2],
    /// Seconds of the way in that it does not tell of.
    pub hidden: f64,
    /// Seconds that a callback may come late.
    pub jitter: f64,
    pub gone: bool,
    /// Its callbacks do not come any more, without a word.
    pub stuck: bool,
    /// Hears the output of this card, channel by channel.
    pub cable: Option<usize>,
    pub opened: usize,
    streams: [Option<Stream>; 2],
}
impl Fake {
    pub fn new(name: &str, outs: usize, ins: usize) -> Self {
        Self {
            name: name.into(),
            outs,
            ins,
            rates: vec![RATE],
            block: 256,
            ppm: 0.,
            late: [300., 60.],
            hidden: 0.,
            jitter: 0.0008,
            gone: false,
            stuck: false,
            cable: None,
            opened: 0,
            streams: [None, None],
        }
    }
}
fn speed(rate: u32, ppm: f64) -> f64 {
    f64::from(rate) * (1. + ppm * 1e-6)
}

type Air = dyn Fn(usize, f64) -> f32 + Send;
pub struct World {
    pub time: f64,
    pub cards: Vec<Fake>,
    /// What all inputs hear, by channel and moment.
    pub air: Option<Box<Air>>,
    pub allocated: u64,
    dice: u32,
}
impl World {
    fn roll(&mut self) -> f64 {
        self.dice = self
            .dice
            .wrapping_mul(1_664_525)
            .wrapping_add(1_013_904_223);
        f64::from(self.dice >> 8) / f64::from(1 << 24)
    }
    /// What a card has on an output at a moment.
    fn heard(&self, card: usize, channel: usize, time: f64) -> f32 {
        let c = &self.cards[card];
        let Some(s) = &c.streams[0] else { return 0. };
        if channel >= s.channels {
            return 0.;
        }
        let rate = shape_rate(s);
        let at = (time - s.began) * speed(rate, c.ppm) - c.late[0];
        let made = s.turns as f64 * c.block as f64;
        if at < 0. || at + 1. >= made || at < made - KEPT as f64 {
            return 0.;
        }
        let frame = |n: usize| s.played[n % KEPT * s.channels + channel];
        let (whole, part) = (at as usize, at.fract() as f32);
        frame(whole) * (1. - part) + frame(whole + 1) * part
    }
    /// Let the next callback happen.
    fn turn(&mut self) {
        let next = |(n, c): (usize, &Fake)| {
            let side = |i: usize| {
                let s = c.streams[i].as_ref().filter(|_| !c.stuck)?;
                let done = (s.turns + i as u64) as f64 * c.block as f64;
                Some((s.began + done / speed(shape_rate(s), c.ppm), n, i))
            };
            [side(0), side(1)]
        };
        let all = self.cards.iter().enumerate().flat_map(next).flatten();
        let first = all.min_by(|a, b| a.0.total_cmp(&b.0));
        let Some((due, n, i)) = first else {
            self.time += 0.01;
            return;
        };
        let wait = self.roll() * self.cards[n].jitter;
        // The device counts in whole frames, and not all of them at once.
        let grain = (self.roll() - 0.5) * 6.;
        self.time = self.time.max(due);
        let now = due + wait;
        let (block, late) = (self.cards[n].block, self.cards[n].late[i]);
        let Some(mut s) = self.cards[n].streams[i].take() else {
            return;
        };
        let rate = shape_rate(&s);
        let own = speed(rate, self.cards[n].ppm);
        match &mut s.work {
            Work::Out(speaks) => {
                let mut out = vec![0f32; block * s.channels];
                let late = (late - wait * own + grain).round();
                self.allocated += device_tests::allocations(|| speaks.fill(&mut out, late, now));
                for (k, f) in out.chunks_exact(s.channels).enumerate() {
                    let at = (s.turns as usize * block + k) % KEPT * s.channels;
                    s.played[at..at + s.channels].copy_from_slice(f);
                }
            }
            Work::In(hears) => {
                let (hidden, cable) = (self.cards[n].hidden, self.cards[n].cable);
                let mut data = vec![0f32; block * s.channels];
                for (k, f) in data.chunks_exact_mut(s.channels).enumerate() {
                    let frame = (s.turns as usize * block + k) as f64 - late;
                    let time = s.began + frame / own - hidden;
                    for (c, x) in f.iter_mut().enumerate() {
                        *x = self.air.as_ref().map_or(0., |a| a(c, time));
                        *x += cable.map_or(0., |o| self.heard(o, c, time));
                    }
                }
                let late = (late + wait * own + grain).round().max(0.);
                self.allocated +=
                    device_tests::allocations(|| hears.take(&data, Some(late), now));
            }
        }
        s.turns += 1;
        self.cards[n].streams[i] = Some(s);
    }
}
fn shape_rate(s: &Stream) -> u32 {
    match &s.work {
        Work::Out(s) => s.rate(),
        Work::In(h) => h.rate(),
    }
}

/// The cards as a test holds them.
#[derive(Clone)]
pub struct Bench(Arc<Mutex<World>>);
struct Closes(Bench, usize, usize);
impl Drop for Closes {
    fn drop(&mut self) {
        let old = self.0.world().cards[self.1].streams[self.2].take();
        drop(old);
    }
}
impl Cards for Bench {
    fn open(&mut self, wish: Wish, make: Box<dyn FnOnce(Shape) -> Work + Send>) -> Result<Card> {
        let mut w = self.world();
        let n = w.cards.iter().position(|c| c.name == wish.device);
        let n = n.context("No such device")?;
        let (began, side) = (w.time + 0.02 + w.roll() * 0.01, wish.side as usize);
        let c = &mut w.cards[n];
        ensure!(!c.gone, "No such device");
        let there = [c.outs, c.ins][side];
        ensure!(there >= wish.channels, "The device has only {there}");
        let has = wish.rate == 0 || c.rates.contains(&wish.rate);
        ensure!(has, "The device does not run at {} Hz", wish.rate);
        let shape = Shape {
            // More than the set has asked for.
            channels: there,
            rate: if wish.rate == 0 { c.rates[0] } else { wish.rate },
            block: c.block as u32,
        };
        c.opened += 1;
        drop(w);
        let work = make(shape);
        self.world().cards[n].streams[side] = Some(Stream {
            work,
            channels: there,
            began,
            turns: 0,
            broken: wish.broken,
            played: vec![0.; KEPT * there * (1 - side)],
        });
        Ok(Card {
            shape,
            _hold: Box::new(Closes(self.clone(), n, side)),
        })
    }
    fn there(&self, device: &str) -> Option<bool> {
        let w = self.world();
        Some(w.cards.iter().any(|c| c.name == device && !c.gone))
    }
    fn now(&self) -> f64 {
        self.world().time
    }
}
impl Bench {
    pub fn new(cards: Vec<Fake>) -> Self {
        Self(Arc::new(Mutex::new(World {
            time: 100.,
            cards,
            air: None,
            allocated: 0,
            dice: 7,
        })))
    }
    pub fn world(&self) -> MutexGuard<'_, World> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// A set of all of them, the first with the clock.
    pub fn rig(&self) -> Rig {
        self.rig_of(self.parts())
    }
    pub fn parts(&self) -> Vec<Part> {
        let part = |(n, c): (usize, &Fake)| Part {
            device: c.name.clone(),
            outs: c.outs as u16,
            ins: c.ins as u16,
            clock: n == 0,
            extra: 0,
        };
        self.world().cards.iter().enumerate().map(part).collect()
    }
    pub fn rig_of(&self, parts: Vec<Part>) -> Rig {
        let config = AudioConfig {
            system: Kind::Joint,
            parts,
            ..Default::default()
        };
        Rig::new(Box::new(Joint::new(Box::new(self.clone()))), config)
    }
    /// Let so many seconds pass.
    pub fn pass(&self, seconds: f64) {
        let mut w = self.world();
        let until = w.time + seconds;
        while w.time < until {
            w.turn();
        }
    }
    /// The device is pulled out.
    pub fn pull(&self, n: usize) {
        let mut w = self.world();
        w.cards[n].gone = true;
        for s in w.cards[n].streams.iter().flatten() {
            (s.broken)();
        }
        w.cards[n].stuck = true;
    }
    pub fn plug(&self, n: usize) {
        let mut w = self.world();
        (w.cards[n].gone, w.cards[n].stuck) = (false, false);
    }
}

/// The engine's part: two strands of a slow turning, by which every frame is
/// known within a tenth of a second.
const TURN: f64 = 4_800.;
struct Engine {
    bench: Bench,
    rig: Rig,
    tx: Producer<Frame>,
    sent: u64,
    stats: Arc<Stats>,
    _plug: rig::Plug,
    news: Vec<News>,
}
impl Engine {
    fn new(bench: &Bench, rig: &Rig, feeds: Vec<Feed>) -> Result<Self> {
        let (tx, rx) = RingBuffer::new(1 << 15);
        let stats: Arc<Stats> = Default::default();
        let speaker = Speaker::new(rx, stats.clone(), feeds.len());
        let plug = rig.play(speaker, feeds, true, vec![])?;
        Ok(Self {
            bench: bench.clone(),
            rig: rig.clone(),
            tx,
            sent: 0,
            stats,
            _plug: plug,
            news: vec![],
        })
    }
    fn feed(&mut self, strands: usize) {
        while self.tx.slots() >= strands {
            let a = self.sent as f64 * TAU / TURN;
            let f = [a.xsin() as f32 * 0.5, a.xcos() as f32 * 0.5];
            for _ in 0..strands {
                let _ = self.tx.push(f);
            }
            self.sent += 1;
        }
    }
    /// Let time pass, with a look at the devices about as often as the window
    /// has one.
    fn run(&mut self, seconds: f64, strands: usize, mut look: impl FnMut(&World)) {
        let until = self.bench.world().time + seconds;
        loop {
            self.feed(strands);
            {
                let mut w = self.bench.world();
                let next = w.time + 0.05;
                while w.time < next {
                    w.turn();
                }
                look(&w);
                if w.time >= until {
                    return;
                }
            }
            self.news.extend(self.rig.tick());
        }
    }
}
fn phase(f: [f32; 2]) -> f64 {
    f64::from(f[0]).xatan2(f64::from(f[1])) / TAU * TURN
}
/// Frames that one turning is ahead of another.
fn apart(a: f64, b: f64) -> f64 {
    (a - b + TURN * 1.5).rem_euclid(TURN) - TURN / 2.
}
/// What a card plays on a pair of outputs at a moment that has just passed.
fn played(w: &World, card: usize, first: usize, ago: f64) -> [f32; 2] {
    [0, 1].map(|c| w.heard(card, first + c, w.time - ago))
}
fn loud(f: [f32; 2]) -> bool {
    f[0].xhypot(f[1]) > 0.3
}

/// Two cards of different makes.
fn two() -> Vec<Fake> {
    let mut b = Fake::new("Second", 2, 2);
    (b.ppm, b.block, b.late) = (-120., 480, [900., 200.]);
    b.jitter = 0.0011;
    let mut a = Fake::new("First", 2, 2);
    a.ppm = 80.;
    vec![a, b]
}
fn sends(n: u8) -> Vec<Feed> {
    (0..n).map(|n| Feed::Send(Jack::Pair(n * 2))).collect()
}

#[test]
fn a_set_makes_sense_or_is_made_to() {
    let p = |device: &str, outs, ins, clock| Part {
        device: device.into(),
        outs,
        ins,
        clock,
        extra: i64::MAX,
    };
    let mut all = vec![
        p("A", 0, 2, true),
        p("B", 4, 0, false),
        p("B", 2, 0, false),
        p("", 2, 0, false),
        p("C", 0, 0, false),
        p("D", 61, 0, false),
        p("E", 8, 8, true),
    ];
    sane(&mut all);
    let names: Vec<_> = all.iter().map(|p| (p.device.as_str(), p.clock)).collect();
    assert_eq!(names, [("A", false), ("B", false), ("E", true)]);
    assert!(all.iter().all(|p| p.extra == EXTRA));
    assert_eq!((count(&all, false), count(&all, true)), (12, 10));
    assert_eq!(find(&all, false, 3), Some((1, 3)));
    assert_eq!(find(&all, false, 4), Some((2, 0)));
    assert_eq!(find(&all, true, 1), Some((0, 1)));
    assert_eq!(find(&all, true, 2), Some((2, 0)));
    assert_eq!(find(&all, true, 10), None);
    // Written only as far as it says something.
    let text = serde_json::to_string(&p("A", 2, 0, false)).unwrap();
    assert!(!text.contains("clock"), "{text}");
    let back: Part = serde_json::from_str(&text).unwrap();
    assert_eq!(back.device, "A");
}

/// Ten minutes where the program is as fast as the user has it, and less in a
/// build that is not.
fn long() -> f64 {
    if cfg!(debug_assertions) {
        30.
    } else {
        600.
    }
}

#[test]
fn two_drifting_cards_stay_in_step() -> Result<()> {
    let bench = Bench::new(two());
    // Both inputs hear the same.
    bench.world().air = Some(Box::new(|c, t| {
        let a = t * 48_000. / TURN * TAU;
        (if c == 0 { a.xsin() } else { a.xcos() }) as f32 * 0.5
    }));
    let rig = bench.rig();
    let mut e = Engine::new(&bench, &rig, sends(2))?;
    let mut line = takes::Line::through(&rig, 4, Rate::FILE)?;
    e.run(SETTLED + 1., 2, |_| {});
    let mut drain = line.overhear(vec![0, 1, 2, 3], 1 << 16)?;
    let mut heard = vec![];
    let (mut worst, mut worst_in, mut looks) = (0f64, 0f64, 0);
    e.run(long(), 2, |w| {
        let (a, b) = (played(w, 0, 0, 0.03), played(w, 1, 0, 0.03));
        assert!(loud(a) && loud(b), "{a:?} {b:?}");
        worst = worst.max(apart(phase(a), phase(b)).abs());
        while drain.take(4_096, &mut heard) {
            for f in heard.chunks_exact(4).step_by(97) {
                let (a, b) = ([f[0], f[1]], [f[2], f[3]]);
                assert!(loud(a) && loud(b), "{f:?}");
                worst_in = worst_in.max(apart(phase(a), phase(b)).abs());
                looks += 1;
            }
        }
    });
    let us = |frames: f64| frames / 48e3 * 1e6;
    println!("outputs {:.1} µs, inputs {:.1} µs", us(worst), us(worst_in));
    assert!(looks > 1_000);
    let most = LIMIT * 48e3;
    assert!(worst < most && worst_in < most, "{worst} {worst_in} frames");
    assert_eq!(bench.world().allocated, 0);
    let report = rig.report();
    assert_eq!(report.dropouts, 0);
    let [a, b] = &report.parts[..] else {
        panic!("{:?}", report.parts)
    };
    assert!(a.leads && a.chosen && !b.leads && a.lost.is_none());
    let (out, inn) = (b.out.unwrap(), b.inn.unwrap());
    assert!((out.drift + 120.).abs() < 5. && (inn.drift + 120.).abs() < 5.);
    assert_eq!((out.dry, out.moved, inn.dry, inn.moved), (0, 0, 0, 0));
    assert!(out.worst * 1e-3 < LIMIT && inn.worst * 1e-3 < LIMIT);
    // Each tells its own latency, late callbacks aside.
    assert!((a.out.unwrap().late - 300. / 48.).abs() < 1.);
    assert!((out.late - 900. / 48.).abs() < 1.);
    assert!(e.news.is_empty(), "{:?}", e.news);
    assert!(!e.stats.failed.load(Relaxed));
    Ok(())
}

/// Whether everything on a pair of a card is there, with no more than a short
/// gap somewhere.
#[derive(Default)]
struct Gaps {
    since: Option<f64>,
    longest: f64,
}
impl Gaps {
    fn look(&mut self, w: &World, card: usize) {
        if loud(played(w, card, 0, 0.03)) {
            self.since = None;
            return;
        }
        let since = *self.since.get_or_insert(w.time);
        self.longest = self.longest.max(w.time - since);
    }
}
fn told(news: &mut Vec<News>, what: &str) {
    let all = std::mem::take(news);
    let [News::Part(text)] = &all[..] else {
        panic!("{all:?}")
    };
    assert!(text.contains(what), "{text}");
}

#[test]
fn a_card_that_goes_leaves_the_others_playing_and_comes_back() -> Result<()> {
    let bench = Bench::new(two());
    let rig = bench.rig();
    let mut e = Engine::new(&bench, &rig, sends(2))?;
    e.run(3., 2, |_| {});
    let in_step = |w: &World| apart(phase(played(w, 0, 0, 0.03)), phase(played(w, 1, 0, 0.03)));
    // First one that follows. Nothing of it is heard on the other.
    bench.pull(1);
    let mut gaps = Gaps::default();
    e.run(6., 2, |w| gaps.look(w, 0));
    assert_eq!(gaps.longest, 0.);
    told(&mut e.news, "Second is not there: No such device");
    let report = rig.report();
    assert!(report.parts[1].lost.is_some() && report.parts[1].out.is_none());
    assert!(report.lost.is_none() && report.parts[0].leads);
    bench.plug(1);
    let mut last = 0.;
    e.run(4. + SETTLED, 2, |w| last = in_step(w));
    told(&mut e.news, "Second is back");
    assert!(last.abs() < LIMIT * 48e3, "{last}");
    assert!(rig.report().parts[1].lost.is_none());
    // Then the one with the clock. The other one takes it.
    let made = e.sent;
    bench.pull(0);
    let mut gaps = Gaps::default();
    e.run(6., 2, |w| gaps.look(w, 1));
    assert!(gaps.longest < 0.4, "{} s of silence", gaps.longest);
    told(&mut e.news, "First is not there");
    assert!(rig.report().parts[1].leads);
    assert!(e.sent - made > 5 * 48_000, "the song went on");
    bench.plug(0);
    let mut gaps = Gaps::default();
    e.run(4. + SETTLED, 2, |w| {
        gaps.look(w, 1);
        last = in_step(w);
    });
    told(&mut e.news, "First is back");
    assert!(gaps.longest < 0.2, "{} s of silence", gaps.longest);
    assert!(last.abs() < LIMIT * 48e3, "{last}");
    let parts = rig.report().parts;
    assert!(parts[0].leads && !parts[1].leads);
    assert!(!e.stats.failed.load(Relaxed));
    assert_eq!(bench.world().allocated, 0);
    Ok(())
}

#[test]
fn a_card_that_stops_without_a_word_is_found_out() -> Result<()> {
    for stops in [0, 1] {
        let bench = Bench::new(two());
        let rig = bench.rig();
        let mut e = Engine::new(&bench, &rig, sends(2))?;
        e.run(2., 2, |_| {});
        bench.world().cards[stops].stuck = true;
        let mut gaps = Gaps::default();
        e.run(9., 2, |w| gaps.look(w, 1 - stops));
        // Said once, although it was opened several times by now.
        told(&mut e.news, "It does not run");
        assert!(gaps.longest < STUCK + 0.5, "{}", gaps.longest);
        assert!(bench.world().cards[stops].opened >= 4);
        bench.plug(stops);
        e.run(6., 2, |_| {});
        told(&mut e.news, "is back");
        assert!(rig.report().parts[0].leads);
    }
    // Nobody is left, and then all of them are back.
    let bench = Bench::new(two());
    let rig = bench.rig();
    let mut e = Engine::new(&bench, &rig, sends(2))?;
    e.run(2., 2, |_| {});
    bench.pull(0);
    bench.pull(1);
    e.run(1., 2, |_| {});
    assert!(e.stats.failed.load(Relaxed), "{:?}", e.news);
    assert!(rig.report().lost.is_some());
    Ok(())
}

#[test]
fn an_under_run_of_one_card_is_heard_there_alone() -> Result<()> {
    let bench = Bench::new(two());
    let rig = bench.rig();
    let mut e = Engine::new(&bench, &rig, sends(2))?;
    e.run(4., 2, |_| {});
    assert_eq!(rig.report().dropouts, 0);
    // The device stands still for a moment and goes on where it was.
    for s in bench.world().cards[1].streams.iter_mut().flatten() {
        s.began += 0.06;
    }
    let mut gaps = Gaps::default();
    let mut last = 0.;
    e.run(3., 2, |w| {
        gaps.look(w, 0);
        last = apart(phase(played(w, 0, 0, 0.03)), phase(played(w, 1, 0, 0.03)));
    });
    assert_eq!(gaps.longest, 0.);
    assert!(last.abs() < 48., "{last} frames");
    let report = rig.report();
    let out = report.parts[1].out.unwrap();
    assert!(out.moved >= 1 && report.dropouts >= 1, "{report:?}");
    assert_eq!(report.parts[0].out.unwrap().moved, 0);
    assert!(e.news.is_empty());
    Ok(())
}

#[test]
fn the_card_with_the_clock_plays_every_frame_as_it_is() -> Result<()> {
    let bench = Bench::new(two());
    let rig = bench.rig();
    let mut e = Engine::new(&bench, &rig, sends(2))?;
    e.run(2., 2, |_| {});
    let w = bench.world();
    let s = w.cards[0].streams[0].as_ref().unwrap();
    let made = s.turns as usize * w.cards[0].block;
    let frame = |n: usize| [0, 1].map(|c| s.played[n % KEPT * 2 + c]);
    let first = (0..made).find(|n| frame(*n) != [0.; 2]).unwrap();
    // The queue begins with a sine from zero on, whose first frame has a cosine.
    for n in 0..made - first {
        let a = n as f64 * TAU / TURN;
        assert_eq!(frame(first + n), [a.xsin() as f32 * 0.5, a.xcos() as f32 * 0.5]);
    }
    Ok(())
}

#[test]
fn cards_at_other_rates_take_part() -> Result<()> {
    for (first, second) in [(48_000, 44_100), (44_100, 48_000), (96_000, 48_000)] {
        let mut cards = two();
        cards[0].rates = vec![first];
        cards[1].rates = vec![second];
        let bench = Bench::new(cards);
        let rig = bench.rig();
        let mut e = Engine::new(&bench, &rig, sends(2))?;
        assert_eq!(rig.output()?.rate, first);
        e.run(2., 2, |_| {});
        let mut last = 0.;
        e.run(SETTLED, 2, |w| {
            let (a, b) = (played(w, 0, 0, 0.03), played(w, 1, 0, 0.03));
            assert!(loud(a) && loud(b), "{first} {second}: {a:?} {b:?}");
            last = apart(phase(a), phase(b));
        });
        assert!(last.abs() < LIMIT * first as f64, "{first} {second}: {last}");
        let report = rig.report();
        assert_eq!(report.dropouts, 0);
        assert_eq!(report.parts[1].out.unwrap().rate, second);
        assert_eq!(bench.world().allocated, 0);
    }
    Ok(())
}

#[test]
fn latency_is_made_up_for_and_measured_for_each_card() -> Result<()> {
    let mut cards = two();
    // A cable from the first card to the inputs of both.
    cards.iter_mut().for_each(|c| c.cable = Some(0));
    cards[1].hidden = 0.0025;
    let bench = Bench::new(cards);
    let measure = |rig: &Rig, input: u8| -> Result<loopback::Found> {
        let mut probe = Probe::start(rig, Jack::Pair(0), Jack::Mono(input))?;
        let until = Instant::now() + Duration::from_secs(19);
        loop {
            if let Some(found) = probe.poll() {
                return found;
            }
            ensure!(Instant::now() < until, "no end");
            let mut w = bench.world();
            let next = w.time + 0.05;
            while w.time < next {
                w.turn();
            }
            drop(w);
            rig.tick();
        }
    };
    let mut parts = bench.parts();
    let near = |found: &loopback::Found, offset: i64| (found.offset() - offset).abs() <= 6;
    {
        let rig = bench.rig_of(parts.clone());
        let (a, b) = (measure(&rig, 0)?, measure(&rig, 2)?);
        assert!(near(&a, 0), "{a:?}");
        // What the second one keeps to itself is found.
        assert!(near(&b, 120), "{b:?}");
        parts[1].extra = (b.offset() as f64 / 0.048).round() as i64;
    }
    // From then on both are where they were played.
    let rig = bench.rig_of(parts);
    let (a, b) = (measure(&rig, 0)?, measure(&rig, 2)?);
    assert!(near(&a, 0) && near(&b, 0), "{a:?} {b:?}");
    assert!((rig.report().parts[1].extra - 2.5).abs() < 0.15);
    Ok(())
}

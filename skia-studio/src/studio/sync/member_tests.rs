// SPDX-License-Identifier: GPL-3.0-or-later
//! Sessions of several members on a made-up network that loses, delays,
//! repeats and reorders packets, on clocks that each run at a rate of their
//! own. No time passes while this is worked out.
use super::super::wire::{tests::samples, LONGEST};
use super::*;

const PORTS: Range<u16> = 40_000..40_100;

#[derive(Clone, Copy)]
struct Weather {
    /// Of a hundred packets.
    lost: u64,
    twice: u64,
    /// The least time on the way, and what may be added.
    least: i64,
    more: i64,
}
const CALM: Weather = Weather {
    lost: 0,
    twice: 0,
    least: 100,
    more: 100,
};
const ROUGH: Weather = Weather {
    lost: 25,
    twice: 15,
    least: 300,
    more: 12_000,
};
struct Seat {
    m: Member,
    /// What its clock showed at the beginning, and how fast it runs.
    from: f64,
    rate: f64,
    here: bool,
    /// Seats of another number do not hear it.
    room: u8,
}
impl Seat {
    fn clock(&self, t: i64) -> i64 {
        (self.from + t as f64 * self.rate) as i64
    }
}
struct Net {
    t: i64,
    seats: Vec<Seat>,
    weather: Weather,
    way: Vec<(i64, usize, SocketAddr, Vec<u8>)>,
    dice: u64,
    /// Everything that was ever sent.
    tape: Vec<(usize, Vec<u8>)>,
}
fn address(k: usize) -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], PORTS.start + k as u16))
}
impl Net {
    fn new(weather: Weather) -> Self {
        Self {
            t: 0,
            seats: vec![],
            weather,
            way: vec![],
            dice: 7,
            tape: vec![],
        }
    }
    fn roll(&mut self, n: i64) -> i64 {
        self.dice ^= self.dice << 13;
        self.dice ^= self.dice >> 7;
        self.dice ^= self.dice << 17;
        (self.dice % n.max(1) as u64) as i64
    }
    fn join(&mut self, bpm: f64) -> usize {
        let k = self.seats.len();
        // Clocks that began at any time and are up to 60 ppm wrong.
        let from = (self.roll(1 << 40)) as f64;
        let rate = 1. + (self.roll(120) - 60) as f64 * 1e-6;
        let now = (from + self.t as f64 * rate) as i64;
        let first = Timeline {
            bpm: Bpm::near(bpm),
            at: now,
            ..Timeline::default()
        };
        let seed = self.roll(1 << 60) as u64;
        let m = Member::new(now, seed, address(k).port(), PORTS, first);
        self.seats.push(Seat {
            m,
            from,
            rate,
            here: true,
            room: 0,
        });
        k
    }
    fn post(&mut self, k: usize) {
        let out = std::mem::take(&mut self.seats[k].m.out);
        for (to, bytes) in out {
            self.tape.push((k, bytes.clone()));
            for j in 0..self.seats.len() {
                let meant = match to {
                    To::All => true,
                    To::One(a) => a == address(j),
                };
                if !meant || self.seats[j].room != self.seats[k].room {
                    continue;
                }
                let w = self.weather;
                let copies = 1 + (self.roll(100) < w.twice as i64) as usize;
                for _ in 0..copies {
                    if self.roll(100) >= w.lost as i64 {
                        // Each way has its own delay.
                        let at = self.t + w.least + self.roll(w.more);
                        self.way.push((at, j, address(k), bytes.clone()));
                    }
                }
            }
        }
    }
    fn run(&mut self, seconds: f64) {
        let end = self.t + (seconds * 1e6) as i64;
        while self.t < end {
            // A step of 0.1 ms. Members look every 10 ms.
            self.t += 100;
            let now = self.t;
            let mut due: Vec<_> = self.way.extract_if(.., |p| p.0 <= now).collect();
            due.sort_by_key(|p| p.0);
            for (_, j, from, bytes) in due {
                let s = &mut self.seats[j];
                if s.here {
                    let at = s.clock(now);
                    s.m.hear(at, at + 20, &bytes, from);
                    self.post(j);
                }
            }
            for k in 0..self.seats.len() {
                if self.seats[k].here && (now + k as i64 * 700) % 10_000 == 0 {
                    let at = self.seats[k].clock(now);
                    self.seats[k].m.tick(at);
                    self.post(k);
                }
            }
        }
    }
    fn view(&self, k: usize) -> View {
        let s = &self.seats[k];
        s.m.view(s.clock(self.t))
    }
    fn beat(&self, k: usize) -> f64 {
        self.view(k).beat(self.seats[k].clock(self.t) as f64)
    }
    fn act<T>(&mut self, k: usize, f: impl FnOnce(&mut Member, i64) -> T) -> T {
        let now = self.seats[k].clock(self.t);
        f(&mut self.seats[k].m, now)
    }
    fn here(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.seats.len()).filter(|&k| self.seats[k].here)
    }
    /// The widest distance between two members, in seconds.
    fn spread(&self) -> f64 {
        let beats: Vec<f64> = self.here().map(|k| self.beat(k)).collect();
        let most = beats.iter().fold(f64::MIN, |a, b| a.max(*b));
        let least = beats.iter().fold(f64::MAX, |a, b| a.min(*b));
        let first = self.here().next().unwrap();
        (most - least) * 60. / self.view(first).timeline.bpm.f64()
    }
    fn leave(&mut self, k: usize, bye: bool) {
        if bye {
            self.seats[k].m.leave();
            self.post(k);
        }
        self.seats[k].here = false;
    }
    fn agreed(&self) {
        let all: Vec<_> = self.here().map(|k| self.view(k)).collect();
        for v in &all {
            assert_eq!(v.members, all.len(), "{v:?}");
            assert_eq!(v.session, all[0].session);
            assert_eq!(v.timeline, all[0].timeline);
            assert_eq!(v.transport, all[0].transport);
            assert_eq!(v.lead, all[0].lead);
        }
    }
}

#[test]
fn members_agree_on_tempo_and_beat() {
    // The bounds are for the widest pair of six, at any moment of a minute.
    for (weather, bound) in [(CALM, 0.0005), (ROUGH, 0.003)] {
        let mut net = Net::new(weather);
        net.join(100.);
        net.run(4.);
        for bpm in [90., 80., 70., 150., 133.] {
            net.join(bpm);
        }
        net.run(6.);
        net.agreed();
        // Who comes later takes over what there is.
        assert_eq!(net.view(5).timeline.bpm, Bpm::whole(100));
        let mut worst: f64 = 0.;
        for _ in 0..600 {
            net.run(0.1);
            worst = worst.max(net.spread());
        }
        net.agreed();
        let v = net.view(3);
        println!(
            "six members: {:.3} ms apart at worst, one says {:.3} ± {:.3} ms",
            worst * 1e3,
            v.apart / 1e3,
            v.jitter / 1e3
        );
        assert!(worst < bound, "{:.3} ms", worst * 1e3);
        assert!((v.apart / 1e6).abs() < bound && v.jitter / 1e6 < bound);
    }
}

#[test]
fn a_new_tempo_spreads_within_a_beat_and_the_beat_goes_on() {
    let mut net = Net::new(ROUGH);
    for _ in 0..5 {
        net.join(120.);
    }
    net.run(8.);
    net.agreed();
    for (who, bpm) in [(1, 171.), (4, 60.), (0, 300.), (2, 128.25)] {
        let before = net.beat(3);
        assert!(net.act(who, |m, now| m.tempo(now, Bpm::near(bpm))));
        // Half a beat of the new tempo is enough, also with a quarter lost.
        net.run(30. / bpm);
        for k in net.here().collect::<Vec<_>>() {
            assert_eq!(net.view(k).timeline.bpm, Bpm::near(bpm), "{k} of {who}");
        }
        assert!(net.spread() < 0.003);
        let moved = net.beat(3) - before;
        assert!((moved - 0.5).abs() < 0.02, "{moved}");
        net.run(1.);
    }
    // Two at once: all end up with one of them.
    net.act(1, |m, now| m.tempo(now, Bpm::whole(90)));
    net.act(2, |m, now| m.tempo(now, Bpm::whole(95)));
    net.run(1.);
    net.agreed();
    let bpm = net.view(0).timeline.bpm.round();
    assert!([90, 95].contains(&bpm));
    // Bars change as well, and the beats stay.
    let beat = net.beat(0);
    net.act(0, |m, now| {
        let v = m.view(now);
        let new = Timeline {
            bar: 3_500_000,
            line: beat.round() as i64 * BEAT,
            at: now,
            beat: (v.beat(now as f64) * BEAT as f64).round() as i64,
            ..v.timeline
        };
        m.publish(now, new);
    });
    net.run(1.);
    net.agreed();
    let v = net.view(4);
    assert_eq!(v.timeline.bar(), 3.5);
    assert!(v.timeline.phase(beat.round() + 7.) < 1e-6);
    assert!((net.beat(4) - beat - bpm as f64 / 60.).abs() < 0.02);
}

#[test]
fn members_come_and_go_and_the_session_stays() {
    let mut net = Net::new(ROUGH);
    let first = net.join(97.);
    net.run(2.);
    let session = net.view(first).session;
    assert!(session != 0 && net.view(first).members == 1);
    let start = net.beat(first);
    let (a, b) = (net.join(200.), net.join(60.));
    net.run(5.);
    net.agreed();
    // The founder goes without a word, then another one politely.
    net.leave(first, false);
    net.run(4.);
    net.agreed();
    assert_eq!(net.view(a).members, 2);
    let c = net.join(180.);
    net.run(5.);
    net.agreed();
    net.leave(a, true);
    net.run(5.);
    let v = net.view(c);
    assert_eq!((v.session, v.members), (session, 2));
    assert_eq!(v.timeline.bpm, Bpm::whole(97));
    // Nineteen seconds later the beat is where it would have been.
    let moved = net.beat(b) - start;
    assert!((moved - 19. * 97. / 60.).abs() < 0.01, "{moved}");
    // The last one keeps it for itself.
    net.leave(c, true);
    net.run(5.);
    assert_eq!((net.view(b).session, net.view(b).members), (session, 1));
}

#[test]
fn two_sessions_that_meet_become_the_older_one() {
    let mut net = Net::new(CALM);
    let a = net.join(110.);
    net.run(10.);
    let (b, c) = (net.join(140.), net.join(140.));
    for k in [b, c] {
        net.seats[k].room = 1;
    }
    net.run(10.);
    let old = net.view(a).session;
    assert_ne!(net.view(b).session, old);
    assert_eq!(net.view(b).session, net.view(c).session);
    let beat = net.beat(a);
    for k in [b, c] {
        net.seats[k].room = 0;
    }
    net.run(4.);
    net.agreed();
    assert_eq!(net.view(b).session, old);
    assert_eq!(net.view(b).timeline.bpm, Bpm::whole(110));
    assert!((net.beat(a) - beat - 4. * 110. / 60.).abs() < 0.001);
    // Parted for ten minutes, one side changes the tempo. Together again they
    // take over the change, and their clocks find together without a jump.
    net.seats[a].room = 2;
    net.run(600.);
    assert_eq!(net.view(a).members, 1);
    net.act(b, |m, now| m.tempo(now, Bpm::whole(125)));
    net.seats[a].room = 0;
    net.run(1.);
    net.run(14.);
    net.agreed();
    assert_eq!(net.view(a).timeline.bpm, Bpm::whole(125));
    assert!(net.spread() < 0.0005, "{}", net.spread());
    // Those that begin at the same moment end up in one as well.
    let mut net = Net::new(ROUGH);
    for _ in 0..8 {
        net.join(120.);
    }
    net.run(10.);
    net.agreed();
}

#[test]
fn starting_stopping_and_leading_are_said_once_and_kept() {
    let mut net = Net::new(ROUGH);
    let all: Vec<_> = (0..4).map(|_| net.join(120.)).collect();
    net.run(6.);
    net.act(1, |m, now| m.transport(now, true, 32.));
    net.run(0.5);
    net.agreed();
    assert!(all
        .iter()
        .all(|&k| net.view(k).transport.beat == 32_000_000));
    net.act(3, |m, now| m.transport(now, false, 40.));
    net.run(0.5);
    net.agreed();
    assert!(!net.view(0).transport.playing);
    // While somebody leads, nobody else sets the tempo.
    net.act(2, |m, now| m.lead(now, true));
    net.run(0.5);
    net.agreed();
    assert!(net.view(2).leads() && net.view(0).led());
    assert!(!net.act(0, |m, now| m.tempo(now, Bpm::whole(80))));
    assert!(net.act(2, |m, now| m.tempo(now, Bpm::whole(80))));
    net.run(0.5);
    net.agreed();
    // The lead can be taken, and ends with who has it.
    net.act(0, |m, now| m.lead(now, true));
    net.run(0.5);
    net.agreed();
    assert!(net.view(2).led());
    net.leave(0, false);
    net.run(5.5);
    assert!(!net.view(1).led());
    assert!(net.act(1, |m, now| m.tempo(now, Bpm::whole(99))));
    net.run(0.5);
    net.agreed();
}

#[test]
fn garbage_and_recordings_are_counted_and_change_nothing() {
    let mut net = Net::new(CALM);
    let (a, b) = (net.join(120.), net.join(120.));
    net.run(6.);
    net.agreed();
    let before = net.view(a);
    let good = samples()[0].write();
    let mut lies = vec![
        vec![],
        b"TCsc".to_vec(),
        vec![0; 40],
        good[..good.len() - 1].to_vec(),
    ];
    let mut bent = good.clone();
    bent[53] ^= 1;
    lies.push(bent);
    let mut other = good.clone();
    other[4] = 2;
    lies.push(other);
    let mut long = good.clone();
    long.resize(LONGEST + 1, 7);
    lies.push(long);
    for x in &lies {
        net.act(a, |m, now| m.hear(now, now, x, address(9)));
    }
    // A port outside of the range is nobody's.
    net.act(a, |m, now| m.hear(now, now, &good, address(9)));
    let v = net.view(a);
    let i = v.ignored;
    assert_eq!((i.garbage, i.version, i.long), (6, 1, 1));
    assert_eq!((v.members, v.timeline), (2, before.timeline));
    // Everything that was ever said, once more. The other one has changed the
    // tempo since, and the old packets do not bring the old one back.
    net.act(b, |m, now| m.tempo(now, Bpm::whole(77)));
    net.run(1.);
    let tape = net.tape.clone();
    let was = net.view(a);
    for (_, x) in tape.iter().filter(|p| p.0 == b) {
        net.act(a, |m, now| m.hear(now, now, x, address(b)));
    }
    let v = net.view(a);
    let theirs = tape.iter().filter(|p| p.0 == b).count() as u64;
    // Hellos and what was meant for a. All of it was seen or is too old.
    let count = |i: Ignored| i.replayed + i.doubled;
    assert_eq!(count(v.ignored) - count(was.ignored), theirs);
    assert!(v.ignored.doubled - was.ignored.doubled <= 8);
    assert_eq!((v.timeline, v.members), (was.timeline, 2));
    // Recorded packets of a member that has left do not bring it back, nor do
    // those of one that was never here make a member.
    net.leave(b, true);
    net.run(0.1);
    for (_, x) in tape.iter().filter(|p| p.0 == b) {
        net.act(a, |m, now| m.hear(now, now, x, address(b)));
    }
    let mut stranger = samples()[0];
    stranger.port = address(7).port();
    if let Body::Hello(t, ..) = &mut stranger.body {
        t.stamp.count = 1 << 40;
    }
    stranger.session = net.view(a).session;
    for n in 1..50 {
        stranger.sequence = n;
        let x = stranger.write();
        net.act(a, |m, now| m.hear(now, now, &x, address(7)));
        net.run(0.1);
    }
    let v = net.view(a);
    assert_eq!((v.members, v.timeline), (1, was.timeline));
    // Answers to nothing are not taken.
    let mut lie = samples()[3];
    (lie.member, lie.port) = (stranger.member, stranger.port);
    lie.sequence = 60;
    let was = v.ignored.unasked;
    net.act(a, |m, now| m.hear(now, now, &lie.write(), address(7)));
    assert_eq!(net.view(a).ignored.unasked, was + 1);
}

#[test]
fn floods_are_held_back() {
    let mut net = Net::new(CALM);
    let a = net.join(120.);
    net.run(3.);
    net.seats[a].m.out.clear();
    // Thousands of questions in no time.
    let mut q = samples()[2];
    q.port = PORTS.start + 1;
    for n in 1..5_000 {
        q.sequence = n;
        let x = q.write();
        net.act(a, |m, now| m.hear(now, now, &x, address(1)));
    }
    let said = net.seats[a].m.out.len();
    assert!(said <= ANSWERS as usize + 1, "{said}");
    // Thousands of members.
    let mut h = samples()[0];
    h.port = PORTS.start + 1;
    for n in 1..5_000 {
        h.member = n;
        let x = h.write();
        net.act(a, |m, now| m.hear(now, now, &x, address(1)));
    }
    assert!(net.seats[a].m.peers.len() < MOST);
    net.seats[a].m.out.clear();
    net.run(4.);
    assert_eq!(net.view(a).members, 1);
    assert!(net.seats[a].m.peers.is_empty());
}

#[test]
fn a_member_that_lies_about_its_clock_is_outvoted() {
    let mut net = Net::new(CALM);
    for _ in 0..5 {
        net.join(120.);
    }
    net.run(6.);
    let beat = net.beat(1);
    // It adds half a second to its own clock, again and again.
    for _ in 0..20 {
        net.seats[0].m.offset += 500_000.;
        net.run(0.5);
    }
    let moved = net.beat(1) - beat - 20.;
    assert!(moved.abs() < 0.02, "{moved}");
}

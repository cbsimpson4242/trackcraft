// SPDX-License-Identifier: GPL-3.0-or-later
//! Several copies of the program in one session, each with a device of its own
//! that runs at a rate of its own. Time and network are made up, so nothing
//! here depends on how busy the machine is.
use super::super::member::{Member, To};
use super::*;
use std::net::SocketAddr;

const PORTS: std::ops::Range<u16> = 41_000..41_016;

/// A song of a few minutes with a quiet tone all through it.
fn song(bpm: f64, seconds: u64) -> Result<Session> {
    let mut s = Session {
        bpm: bpm.into(),
        ..Session::default()
    };
    s.tracks.push(session::create("Tone".into(), |w| {
        for n in 0..48_000 * seconds {
            let x = (n as f32 * 0.03).sin() * 0.25;
            w.write_sample(x)?;
            w.write_sample(x)?;
        }
        Ok(())
    })?);
    Ok(s)
}
struct Seat {
    app: Studio,
    /// How fast its device runs.
    rate: f64,
    /// Callbacks so far. They come every 10 ms.
    calls: u64,
    heard: Vec<f32>,
    /// The program is held up by something else until then.
    busy: f64,
    /// It plays through a sound server that asks in bursts and late, and that
    /// says nothing about its queue: since when, and frames given to it.
    rough: bool,
    server: Option<(f64, u64)>,
}
/// What fits into the queue of such a server, and what it takes out at once.
const ROOM: u64 = 2_048;
const PART: u64 = 512;
/// Everybody in the room, and packets on their way.
struct Room {
    base: Instant,
    t: f64,
    seats: Vec<Seat>,
    way: Vec<(f64, usize, SocketAddr, Vec<u8>)>,
    dice: u64,
}
fn address(k: usize) -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], PORTS.start + k as u16))
}
impl Room {
    fn new() -> Self {
        Self {
            base: Instant::now() + Duration::from_secs(1_000),
            t: 0.,
            seats: vec![],
            way: vec![],
            dice: 99,
        }
    }
    fn now(&self) -> Instant {
        self.base + Duration::from_secs_f64(self.t)
    }
    fn roll(&mut self) -> f64 {
        self.dice ^= self.dice << 13;
        self.dice ^= self.dice >> 7;
        self.dice ^= self.dice << 17;
        (self.dice % 1_000) as f64 / 1_000.
    }
    /// One more copy. Its device is `ppm` millionths fast.
    fn seat(&mut self, s: Session, ppm: f64) -> usize {
        let k = self.seats.len();
        let mut app = Studio::from_session(s, "Test".into());
        app.looping = false;
        app.live.desk = Some(vec![]);
        app.live.moment = Some(self.now());
        self.seats.push(Seat {
            app,
            rate: 1. + ppm * 1e-6,
            calls: 0,
            heard: vec![],
            busy: 0.,
            rough: false,
            server: None,
        });
        k
    }
    fn join(&mut self, k: usize) {
        // Its steady clock began at some time before.
        let back = self.roll() * 900.;
        let base = self.now() - Duration::from_secs_f64(back);
        let seed = (self.roll() * 1e6) as u64 + k as u64 * 1_000_003;
        let app = &mut self.seats[k].app;
        let now = (back * 1e6) as i64;
        let first = app.meet_first(now as f64);
        let member = Member::new(now, seed, address(k).port(), PORTS, first);
        app.meet_with(Link::loose(member, base));
    }
    fn app(&mut self, k: usize) -> &mut Studio {
        &mut self.seats[k].app
    }
    fn run(&mut self, seconds: f64) -> Result<()> {
        let end = self.t + seconds;
        while self.t < end - 1e-9 {
            self.t += 0.01;
            let now = self.now();
            for k in 0..self.seats.len() {
                let app = &mut self.seats[k].app;
                app.live.moment = Some(now);
                let out = match &app.sync.meet.link {
                    Some(l) => l.act(now, |m, now| {
                        m.tick(now);
                        std::mem::take(&mut m.out)
                    }),
                    None => vec![],
                };
                self.post(k, out);
            }
            // Packets arrive between two steps, at the time they do.
            let mut due: Vec<_> = self.way.extract_if(.., |p| p.0 <= self.t).collect();
            due.sort_by(|a, b| a.0.total_cmp(&b.0));
            for (at, k, from, bytes) in due {
                let then = self.base + Duration::from_secs_f64(at);
                let Some(l) = &self.seats[k].app.sync.meet.link else {
                    continue;
                };
                let out = l.act(then, |m, now| {
                    m.hear(now, now, &bytes, from);
                    std::mem::take(&mut m.out)
                });
                let after = std::mem::replace(&mut self.t, at);
                self.post(k, out);
                self.t = after;
            }
            for k in 0..self.seats.len() {
                let dice = [self.roll(), self.roll()];
                let (t, base) = (self.t, self.base);
                let s = &mut self.seats[k];
                if s.app.play.is_none() {
                    s.server = None;
                } else if s.rough {
                    let (since, given) = s.server.get_or_insert((t, 0));
                    let part = PART as f64 / (s.rate * 48_000.);
                    let taken = ((t - *since) / part) as u64;
                    // It is told late, but never so late that it runs out.
                    let low = ROOM + taken * PART - *given >= ROOM - PART;
                    let stale = dice[0] < 0.5 && taken > 0 && !low;
                    let seen = taken - u64::from(stale);
                    let free = (ROOM + seen * PART).saturating_sub(*given);
                    if (dice[1] > 0.4 || low) && free >= PART {
                        let out = s.app.live.desk.as_mut().unwrap().last_mut().unwrap();
                        let at = *since + taken as f64 * part;
                        let at = base + Duration::from_secs_f64(at + dice[1] * 0.0003);
                        s.heard.extend(out.play(free as usize, at));
                        *given += free;
                    }
                } else {
                    if let Some(out) = s.app.live.desk.as_mut().unwrap().last_mut() {
                        // A block of its own frames is a little shorter.
                        let n = ((self.t * s.rate * 48_000.) as u64)
                            .saturating_sub(((self.t - 0.01) * s.rate * 48_000.) as u64);
                        s.heard.extend(out.play(n as usize, now));
                        s.calls += 1;
                    }
                }
                if self.t >= s.busy {
                    s.app.tick()?;
                }
            }
        }
        Ok(())
    }
    fn post(&mut self, k: usize, out: Vec<(To, Vec<u8>)>) {
        for (to, bytes) in out {
            for j in 0..self.seats.len() {
                if to == To::All || to == To::One(address(j)) {
                    // One in ten is lost. The others take up to two
                    // milliseconds, each way for itself.
                    if self.roll() > 0.1 {
                        let at = self.t + 0.0002 + self.roll() * 0.002;
                        self.way.push((at, j, address(k), bytes.clone()));
                    }
                }
            }
        }
    }
    /// The beat of its song that is heard from a copy now.
    fn beat(&self, k: usize) -> f64 {
        self.beat_told(k).unwrap()
    }
    /// None until the device has told it, which it does with its next block.
    fn beat_told(&self, k: usize) -> Option<f64> {
        let p = self.seats[k].app.play.as_ref()?;
        let c = p.clock();
        if let Some((since, _)) = self.seats[k].server {
            // The server plays on whatever it says.
            let played = (self.t - since) * self.seats[k].rate * 48_000.;
            let h = c.heard()?;
            let count = h.frame + (played - h.device) * h.pace;
            return Some(unrolled(&c.sections, c.lap, c.start, count));
        }
        let count = c.count_at(self.now())? - p.latency();
        Some(unrolled(&c.sections, c.lap, c.start, count))
    }
    /// How far a copy is from the beats of the session, in milliseconds, with
    /// whole beats left out.
    fn off(&self, k: usize) -> f64 {
        self.off_told(k).unwrap()
    }
    fn off_told(&self, k: usize) -> Option<f64> {
        let app = &self.seats[k].app;
        let link = app.sync.meet.link.as_ref().unwrap();
        let view = link.view(self.now());
        let apart = self.beat_told(k)? - view.beat(link.clock(self.now()));
        Some((apart - apart.round()) * 60e3 / view.timeline.bpm.f64())
    }
    fn step(&self, k: usize) -> f32 {
        let h = &self.seats[k].heard;
        h.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0., f32::max)
    }
}
/// The tone changes by so much from frame to frame, when it plays as written.
const STEP: f32 = 0.0062;

#[test]
fn a_session_is_off_until_it_is_turned_on() -> Result<()> {
    let mut room = Room::new();
    let k = room.seat(song(120., 10)?, 0.);
    assert!(!room.app(k).sync.meet.on() && !room.app(k).sync.prefs.session);
    room.app(k).start_playing()?;
    room.run(3.)?;
    assert!(room.way.is_empty() && !room.app(k).sync.meet.on());
    // What is heard is what is written, to the last bit.
    let s = &room.app(k).now.session.clone();
    let (_p, mut out) = Playback::simulated(s, 0, false, RATE)?;
    let plain = out.play(480, room.now());
    assert_eq!(room.seats[k].heard[..480], plain);
    Ok(())
}

#[test]
fn a_member_begins_on_the_bar_line_and_stays_there() -> Result<()> {
    let mut room = Room::new();
    let a = room.seat(song(100., 120)?, 40.);
    let b = room.seat(song(137., 120)?, -60.);
    room.join(a);
    room.run(2.)?;
    // Alone, it begins at once and the session has its beat.
    room.app(a).start_playing()?;
    room.run(2.5)?;
    assert!(room.off(a).abs() < 1., "{}", room.off(a));
    room.join(b);
    room.run(3.)?;
    // One tempo for everybody: that of who was there.
    assert_eq!(room.app(b).now.session.bpm, 100);
    let session = room.app(b).sync.meet.view;
    assert_eq!(session.members, 2);
    room.app(b).start_playing()?;
    assert_eq!(room.app(b).cursor, 0);
    let mut first = None;
    for _ in 0..300 {
        room.run(0.01)?;
        if first.is_none() && room.app(b).play.as_ref().unwrap().performed() > 0 {
            first = Some(room.beat(a));
        }
    }
    // Its first bar began with one of the other.
    let line = first.unwrap() / 4.;
    assert!((line - line.round()).abs() < 0.01, "{line}");
    let apart = (room.beat(a) - room.beat(b)) / 4.;
    assert!((apart - apart.round()).abs() < 0.001, "{apart}");
    let mut worst: f64 = 0.;
    for _ in 0..400 {
        room.run(0.1)?;
        worst = worst.max(room.off(a).abs()).max(room.off(b).abs());
    }
    println!("two devices 100 ppm apart: {worst:.2} ms from the beat at worst");
    assert!(worst < 1.5, "{worst} ms");
    // Without a click anywhere, and on one device each.
    assert!(room.step(a) < STEP * 1.31 && room.step(b) < STEP * 1.31);
    for k in [a, b] {
        assert_eq!(room.app(k).live.desk.as_ref().unwrap().len(), 1);
    }
    // From the middle of a bar it begins in the middle of a bar.
    room.app(b).pause()?;
    room.app(b).cursor = 3 * 28_800;
    room.app(b).start_playing()?;
    room.run(3.)?;
    let apart = (room.beat(a) - room.beat(b)) / 4.;
    assert!((apart - apart.round()).abs() < 0.001, "{apart}");
    // Two bars at a time, and at once: then from where the others are in the
    // bar, so that bars stay bars.
    let quantum = |room: &mut Room, q: Quantum| {
        room.app(b).now.session.set_launch_quantum(q);
        room.app(b).cursor = 0;
    };
    let within = |room: &Room, bars: f64| {
        let apart = (room.beat(a) - room.beat(b)) / 4. / bars;
        assert!((apart - apart.round()).abs() < 0.002, "{apart}");
    };
    room.app(b).pause()?;
    quantum(&mut room, Quantum::Bars2);
    room.app(b).start_playing()?;
    room.run(5.5)?;
    within(&room, 2.);
    room.app(b).pause()?;
    quantum(&mut room, Quantum::Off);
    room.app(b).start_playing()?;
    assert!(room.app(b).cursor < 4 * 28_800);
    room.run(0.2)?;
    assert!(room.beat(b) > 0. && room.off(b).abs() < 1.5);
    within(&room, 1.);
    Ok(())
}

#[test]
fn anyone_sets_the_tempo_and_all_go_on_with_it_without_a_gap() -> Result<()> {
    let mut room = Room::new();
    let all: Vec<_> = [30., -20., 0.]
        .iter()
        .map(|ppm| Ok(room.seat(song(120., 120)?, *ppm)))
        .collect::<Result<_>>()?;
    for &k in &all {
        room.join(k);
        room.run(1.5)?;
    }
    for &k in &all {
        room.app(k).start_playing()?;
    }
    room.run(6.)?;
    for (who, bpm) in [(2, 90.), (0, 141.5), (1, 60.)] {
        room.app(who).tempo_typed(0, &format!("{bpm}"))?;
        // Within a beat everybody has it.
        room.run(60. / bpm)?;
        for &k in &all {
            assert_eq!(room.app(k).now.session.bpm, Bpm::near(bpm), "{k}");
        }
        room.run(3.)?;
        for &k in &all {
            assert!(room.off(k).abs() < 2., "{k}: {} ms", room.off(k));
            let apart = (room.beat(k) - room.beat(0)) / 4.;
            assert!((apart - apart.round()).abs() < 0.002, "{k}: {apart}");
        }
    }
    for &k in &all {
        // A tone that goes over into itself elsewhere stays below twice its
        // own step, where a cut would be up to half of full scale.
        assert!(room.step(k) < STEP * 2.6, "{k}: {}", room.step(k));
        let silent = room.seats[k].heard.windows(400);
        let after = silent.skip(200_000).any(|w| w.iter().all(|x| *x == 0.));
        assert!(!after, "{k} had a gap");
    }
    // One of another's changes can be taken back here, for everyone.
    room.app(0).action(Action::Undo)?;
    room.run(1.)?;
    assert_eq!(room.app(2).now.session.bpm, Bpm::near(141.5));
    Ok(())
}

#[test]
fn who_is_far_off_jumps_on_a_bar_line() -> Result<()> {
    let mut room = Room::new();
    let (a, b) = (
        room.seat(song(120., 60)?, 0.),
        room.seat(song(120., 60)?, 0.),
    );
    room.join(a);
    room.run(2.)?;
    room.join(b);
    room.run(2.)?;
    room.app(a).start_playing()?;
    room.app(b).start_playing()?;
    room.run(4.)?;
    // Near enough, it is made up for by speed, never more than there may be.
    let push = |room: &mut Room, by: f64| {
        let align = &mut room.app(b).sync.meet.align;
        *align = align.map(|x| x + by);
    };
    let before = room.app(b).live.desk.as_ref().unwrap().len();
    push(&mut room, 0.04);
    room.run(9.)?;
    assert_eq!(room.app(b).live.desk.as_ref().unwrap().len(), before);
    let off = room.app(b).sync.meet.off.unwrap();
    assert!(off.abs() < 0.001, "{off}");
    // Further away, it goes on from another place at the next bar.
    push(&mut room, 0.5);
    let mut at = None;
    for _ in 0..400 {
        room.run(0.01)?;
        // The one that follows is heard once it is past where it begins.
        let gone = room.app(b).live.desk.as_ref().unwrap().len() > before;
        let clock = room.app(b).play.as_ref().unwrap().clock();
        let count = clock.count_at(room.now()).unwrap_or(0.);
        if at.is_none() && gone && count >= (clock.start + audio::BLEND) as f64 {
            at = Some(room.beat(a));
        }
    }
    let line = at.unwrap() / 4.;
    assert!((line - line.round()).abs() < 0.02, "{line}");
    let off = room.app(b).sync.meet.off.unwrap();
    assert!(off.abs() < 0.002, "{off}");
    assert!(room.step(b) < STEP * 2.6, "{}", room.step(b));
    Ok(())
}

#[test]
fn starting_and_stopping_together_is_a_choice() -> Result<()> {
    let mut room = Room::new();
    let all: Vec<_> = (0..3)
        .map(|_| Ok(room.seat(song(120., 60)?, 0.)))
        .collect::<Result<_>>()?;
    for &k in &all {
        room.join(k);
        room.run(1.5)?;
    }
    for k in [0, 1] {
        room.app(k).sync.prefs.together = true;
    }
    room.run(0.5)?;
    room.app(0).start_playing()?;
    room.run(4.)?;
    assert!(room.app(1).play.is_some() && room.app(2).play.is_none());
    let apart = room.beat(0) - room.beat(1);
    assert!(apart.abs() < 0.003, "{apart}");
    room.app(1).pause()?;
    room.run(0.5)?;
    assert!(room.app(0).play.is_none());
    // Without the choice nobody is told, and nobody is started.
    room.app(2).start_playing()?;
    room.run(3.)?;
    assert!(room.app(0).play.is_none() && room.app(1).play.is_none());
    room.app(2).pause()?;
    // A song that is over does not stop the others.
    room.app(1).now.session = song(120., 5)?;
    room.app(0).start_playing()?;
    room.run(9.)?;
    assert!(room.app(0).play.is_some() && room.app(1).play.is_none());
    Ok(())
}

#[test]
fn a_rough_sound_server_does_not_push_anyone_around() -> Result<()> {
    let mut room = Room::new();
    for ppm in [0., 60., -40.] {
        let k = room.seat(song(120., 90)?, ppm);
        room.join(k);
        room.app(k).sync.prefs.together = true;
        room.run(1.5)?;
    }
    (room.seats[1].rough, room.seats[2].rough) = (true, true);
    room.app(0).start_playing()?;
    room.run(4.)?;
    let mut worst = [0f64; 3];
    for n in 0..300 {
        if n == 150 {
            room.app(1).tempo_typed(0, "126")?;
        }
        room.run(0.1)?;
        for (k, worst) in worst.iter_mut().enumerate() {
            // For a moment around the change the clocks of two playbacks meet.
            if !(150..165).contains(&n) {
                *worst = worst.max(room.off(k).abs());
            }
        }
    }
    println!("off by {worst:.2?} ms at worst");
    assert!(worst.iter().all(|w| *w < 1.), "{worst:?}");
    for k in 0..3 {
        assert!(room.step(k) < STEP * 1.5, "{k}: {}", room.step(k));
    }
    Ok(())
}

#[test]
fn who_starts_late_or_from_elsewhere_has_the_bars_of_the_others() -> Result<()> {
    const BEAT: u64 = 24_000;
    let mut room = Room::new();
    for _ in 0..4 {
        let k = room.seat(song(120., 60)?, 0.);
        room.join(k);
        room.app(k).sync.prefs.together = true;
        room.run(1.5)?;
    }
    // One is held up until well after the others have begun, one has its
    // playhead on another beat of the bar, and one is held up at the end of
    // its loop, where it cannot catch up.
    room.seats[1].busy = room.t + 1.4;
    room.app(2).cursor = 5 * BEAT;
    room.seats[3].busy = room.t + 1.4;
    room.app(3).arrange.cycle = Some((0, 8 * BEAT));
    room.app(3).looping = true;
    room.app(3).cursor = 7 * BEAT;
    room.app(0).start_playing()?;
    room.run(6.)?;
    let apart = room.beat(0) - room.beat(1);
    assert!(apart.abs() < 0.003, "late: {apart}");
    // Stopping takes it back to where it was, not to where it came in.
    assert_eq!(room.app(1).manners.origin, Some(0));
    for k in [2, 3] {
        let apart = room.beat(0) - room.beat(k);
        let bars = apart / 4.;
        assert!((bars - bars.round()).abs() < 0.001, "{k}: {apart}");
    }
    Ok(())
}

/// 120, from the third bar on slower and slower until 100 at the fifth, and
/// that from there.
fn curve(s: &mut Session) -> Result<()> {
    let (a, b) = (s.ahead(0, 8.), s.ahead(0, 16.));
    s.add_point(a)?;
    s.add_point(b)?;
    let mut points = s.points();
    points[1].ramp = true;
    points[2].bpm = 100.into();
    let meters = s.meters();
    s.retime(&points, &meters)?;
    Ok(())
}

#[test]
fn the_session_follows_the_only_tempo_map_that_plays() -> Result<()> {
    let mut room = Room::new();
    let mut mapped = song(120., 120)?;
    curve(&mut mapped)?;
    let a = room.seat(mapped.clone(), 25.);
    let b = room.seat(song(90., 120)?, -25.);
    room.join(b);
    room.run(2.)?;
    room.join(a);
    room.run(2.)?;
    // A map takes over nothing, and leads nobody while it does not play.
    assert_eq!(room.app(a).now.session.points(), mapped.points());
    assert_eq!(room.app(b).now.session.bpm, 90);
    assert!(!room.app(a).sync.meet.view.leads());
    room.app(b).start_playing()?;
    room.run(3.)?;
    room.app(a).start_playing()?;
    room.run(5.)?;
    assert!(room.app(a).sync.meet.view.leads() && room.app(b).sync.meet.view.led());
    // The other one goes along the curve, a beat behind it at most.
    let mut worst: f64 = 0.;
    for _ in 0..200 {
        room.run(0.05)?;
        worst = worst.max(room.off_told(b).unwrap_or(0.).abs());
    }
    assert_eq!(room.app(b).now.session.bpm, 100);
    println!("along a curve from 120 to 100: {worst:.1} ms from the beat at worst");
    assert!(worst < 12., "{worst} ms");
    room.run(3.)?;
    assert!(room.off(b).abs() < 1.5, "{} ms", room.off(b));
    assert!(room.off(a).abs() < 1., "{} ms", room.off(a));
    // While it leads nobody else sets the tempo.
    room.app(b).tempo_typed(0, "133")?;
    room.run(1.5)?;
    assert_eq!(room.app(b).now.session.bpm, 100);
    // With its end everybody can again.
    room.app(a).pause()?;
    room.run(0.5)?;
    assert!(!room.app(b).sync.meet.view.led());
    room.app(b).tempo_typed(0, "133")?;
    room.run(0.5)?;
    assert_eq!(room.app(a).sync.meet.view.timeline.bpm, 133);
    assert_eq!(room.app(a).now.session.points(), mapped.points());
    Ok(())
}

#[test]
fn of_two_tempo_maps_the_user_says_which_one_leads() -> Result<()> {
    let mut room = Room::new();
    let mut one = song(120., 120)?;
    curve(&mut one)?;
    let mut other = song(150., 120)?;
    let at = other.ahead(0, 200.);
    other.add_point(at)?;
    other.set_bpm(at, 80.into())?;
    let (a, b) = (room.seat(one, 0.), room.seat(other, 0.));
    room.join(a);
    room.run(2.)?;
    room.join(b);
    room.run(2.)?;
    room.app(a).start_playing()?;
    room.run(4.)?;
    room.app(b).start_playing()?;
    room.run(4.)?;
    // The first one goes on leading. The second one plays its own map, and
    // both are told that there is another.
    assert!(room.app(a).sync.meet.view.leads());
    assert!(room.app(b).sync.meet.apart && !room.app(a).sync.meet.apart);
    let view = |room: &mut Room, k: usize| room.app(k).sync.meet.view;
    assert_eq!(view(&mut room, a).others_mapped, 1);
    assert_eq!(view(&mut room, b).others_mapped, 1);
    // Someone decides.
    room.app(b).sync.prefs.leading = Leading::Here;
    room.app(b).meet_claim();
    room.run(1.)?;
    assert!(room.app(b).sync.meet.view.leads());
    assert!(room.app(a).sync.meet.apart && !room.app(b).sync.meet.apart);
    assert_eq!(view(&mut room, a).timeline.bpm, 150);
    // It stays so, and nobody fights over it.
    let stamp = view(&mut room, a).lead.stamp;
    room.run(3.)?;
    assert_eq!(view(&mut room, a).lead.stamp, stamp);
    room.app(a).sync.prefs.leading = Leading::Others;
    room.app(b).pause()?;
    room.run(1.)?;
    assert_eq!(view(&mut room, a).lead.member, 0);
    Ok(())
}

#[test]
fn a_loop_goes_round_on_the_beats_of_the_session() -> Result<()> {
    let mut room = Room::new();
    let (a, b) = (
        room.seat(song(120., 60)?, 50.),
        room.seat(song(120., 60)?, 0.),
    );
    room.join(a);
    room.run(2.)?;
    room.join(b);
    room.run(2.)?;
    // Two bars round and round.
    room.app(a).arrange.cycle = Some((96_000, 288_000));
    room.app(a).looping = true;
    room.app(a).cursor = 96_000;
    room.app(a).start_playing()?;
    room.app(b).start_playing()?;
    room.run(15.)?;
    assert!(room.off(a).abs() < 1.5 && room.off(b).abs() < 1.5);
    room.app(b).tempo_typed(0, "96")?;
    room.run(12.)?;
    assert_eq!(room.app(a).now.session.bpm, 96);
    assert!(room.off(a).abs() < 1.5, "{} ms", room.off(a));
    let place = room.app(a).play.as_ref().unwrap().position();
    let (from, to) = room.app(a).now.session.cycle_range();
    assert!((from..to).contains(&place));
    Ok(())
}

#[path = "meet_clip_tests.rs"]
mod clips;
#[path = "meet_hosted_tests.rs"]
mod hosted;
#[path = "meet_joint_tests.rs"]
mod joint;
#[path = "meet_lane_tests.rs"]
mod lanes;

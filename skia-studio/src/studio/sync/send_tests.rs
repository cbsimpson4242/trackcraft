// SPDX-License-Identifier: GPL-3.0-or-later
//! What ports are sent and when, on made-up time: a device, a sender that is
//! woken up now and then, and nothing that depends on this computer.
use super::{
    super::{code::Rate, follow::Follower},
    *,
};
use audio::{simulated::Output, takes::Roll, Begin};

type Log = Arc<Mutex<Vec<Sent>>>;
/// A song of a minute at 120 BPM.
fn song() -> Result<Session> {
    let mut s = Session {
        bpm: 120.into(),
        ..Session::default()
    };
    s.tracks.push(session::create("Tone".into(), |w| {
        for n in 0..48_000 * 60 {
            let x = (n as f32 * 0.03).sin() * 0.25;
            w.write_sample(x)?;
            w.write_sample(x)?;
        }
        Ok(())
    })?);
    Ok(s)
}
struct Bench {
    base: Instant,
    /// Seconds, and callbacks of 256 frames.
    t: f64,
    calls: u64,
    out: Option<Output>,
    sender: Sender,
    log: Log,
    /// By how much a wake-up is late, at most.
    lazy: f64,
    turn: u64,
}
const BLOCK: f64 = 256. / RATE as f64;
impl Bench {
    fn new(ways: &[Way], tape: Tape) -> Self {
        let port = |w: &Way| (Box::new(std::io::sink()) as Box<dyn Write + Send>, *w);
        let mut sender = Sender::new(ways.iter().map(port).collect(), tape);
        let log = Log::default();
        sender.log = Some(log.clone());
        Self {
            base: Instant::now() + Duration::from_secs(100),
            t: 0.,
            calls: 0,
            out: None,
            sender,
            log,
            lazy: 0.,
            turn: 0,
        }
    }
    fn at(&self, t: f64) -> Instant {
        // The first message can be meant for a part of a frame before zero.
        self.base - Duration::from_secs(1) + Duration::from_secs_f64(1. + t)
    }
    fn play(
        &mut self,
        s: &Session,
        start: u64,
        cycle: bool,
        roll: Roll,
        late: u32,
    ) -> Result<Playback> {
        let (p, out) = Playback::simulated_roll(s, start, cycle, RATE, None, roll)?;
        out.delay(late);
        self.out = Some(out);
        self.order(Order::Play(p.clock()))?;
        Ok(p)
    }
    fn order(&mut self, order: Order) -> Result<()> {
        self.sender.order(order, self.at(self.t))
    }
    /// The device calls on time, and the sender sleeps as long as it said.
    fn run(&mut self, until: f64) -> Result<()> {
        let mut wake = self.t;
        while self.t < until {
            let call = self.calls as f64 * BLOCK;
            self.t = call.min(wake);
            let now = self.at(self.t);
            if call <= wake {
                if let Some(out) = &mut self.out {
                    out.play(256, now);
                }
                self.calls += 1;
                continue;
            }
            let wait = self.sender.step(now)?;
            let wait = wait.map_or(0.002, |w| w.as_secs_f64()).max(1e-6);
            self.turn += 1;
            let nap = (self.turn * 7_919 % 101) as f64 / 101. * self.lazy;
            wake = self.t + wait + nap;
        }
        Ok(())
    }
    /// Seconds and bytes for one port.
    fn sent(&self, line: usize) -> Vec<(f64, Vec<u8>)> {
        let log = self.log.lock().unwrap();
        let mine = log.iter().filter(|m| m.line == line);
        mine.map(|m| (self.second(m.due), m.bytes.clone()))
            .collect()
    }
    fn second(&self, at: Instant) -> f64 {
        at.saturating_duration_since(self.base).as_secs_f64()
            - self.base.saturating_duration_since(at).as_secs_f64()
    }
}
fn ticks(sent: &[(f64, Vec<u8>)]) -> Vec<f64> {
    let tick = |m: &&(f64, Vec<u8>)| m.1.ends_with(&[0xf8]);
    sent.iter().filter(tick).map(|m| m.0).collect()
}
fn way(offset: f32) -> Way {
    Way {
        offset,
        ..Way::default()
    }
}
const FRAME: f64 = 1. / RATE as f64;

#[test]
fn every_port_has_the_beat_with_its_own_offset_to_the_sound() -> Result<()> {
    // The device takes 10 ms to the speakers. One port is ahead by more than
    // that, so the song itself waits for it.
    let offsets = [0., -20., 35.5, -3.25];
    let mut b = Bench::new(&offsets.map(way), Tape::default());
    b.calls = 4;
    let first = b.calls as f64 * BLOCK;
    let roll = Roll {
        begin: Some(Begin::After(Duration::from_millis(30))),
        ..Roll::default()
    };
    let p = b.play(&song()?, 0, false, roll, 480)?;
    b.run(8.)?;
    // The first frame is at the speakers 30 ms after the first callback.
    let sound = first + 0.03;
    let clock = p.clock();
    let heard = clock.heard().unwrap();
    assert!((b.second(heard.at) - sound - heard.frame * FRAME).abs() < FRAME);
    for (k, offset) in offsets.iter().enumerate() {
        let sent = b.sent(k);
        assert_eq!(sent[0].1, [0xfa, 0xf8]);
        let all = ticks(&sent);
        assert!(all.len() > 370);
        for (n, at) in all.iter().enumerate() {
            let want = sound + n as f64 / 48. + f64::from(*offset) / 1e3;
            assert!(
                (at - want).abs() < FRAME,
                "{offset} ms, tick {n}: {at} {want}"
            );
        }
    }
    // None of them had to wait for the program.
    for m in b.log.lock().unwrap().iter() {
        let late = m.went.saturating_duration_since(m.due).as_secs_f64();
        assert!(late < 0.0001, "{late}");
    }
    Ok(())
}

#[test]
fn a_late_wake_up_delays_one_message_and_none_after_it() -> Result<()> {
    let mut all = vec![];
    for lazy in [0., 0.015] {
        let mut b = Bench::new(&[Way::default()], Tape::default());
        b.lazy = lazy;
        let _p = b.play(&song()?, 0, false, Roll::default(), 0)?;
        b.run(10.)?;
        all.push(ticks(&b.sent(0)));
        let log = b.log.lock().unwrap();
        let late = log
            .iter()
            .map(|m| m.went.saturating_duration_since(m.due).as_secs_f64());
        assert!(late.fold(0., f64::max) <= lazy + 0.0001);
        assert!(log.iter().all(|m| m.went >= m.due));
    }
    // Nothing is lost and nothing moves.
    let n = all[1].len();
    assert!(n > 475 && all[0].len() - n < 3);
    for (a, b) in all[0].iter().zip(&all[1]) {
        assert!((a - b).abs() < 0.0002, "{a} {b}");
    }
    let ideal = 1. / 48.;
    let worst = all[1].windows(2).map(|w| (w[1] - w[0] - ideal).abs());
    assert!(worst.fold(0., f64::max) < 0.0002);
    Ok(())
}

#[test]
fn a_port_gets_what_is_chosen_for_it() -> Result<()> {
    let code = Way {
        clock: false,
        transport: false,
        code: true,
        ..Way::default()
    };
    let only = |clock, transport| Way {
        clock,
        transport,
        ..Way::default()
    };
    let ways = [only(true, false), only(false, true), code];
    let mut b = Bench::new(&ways, Tape::default());
    // Nothing plays, but the playhead moves: to the third bar and a quarter.
    b.order(Order::Locate(9., 216_000.))?;
    assert!(b.sent(0).is_empty());
    assert_eq!(b.sent(1)[0].1, [0xf2, 36, 0]);
    // 4.5 seconds are 112 frames of 25 a second.
    assert_eq!(
        b.sent(2)[0].1,
        [0xf0, 0x7f, 0x7f, 1, 1, 1 << 5, 0, 4, 13, 0xf7]
    );
    let _p = b.play(&song()?, 216_000, false, Roll::default(), 0)?;
    b.run(2.)?;
    b.order(Order::Stop)?;
    assert!(b.sent(0).iter().all(|m| m.1 == [0xf8]));
    let told: Vec<_> = b.sent(1).into_iter().skip(1).map(|m| m.1).collect();
    assert_eq!(told, [vec![0xf2, 36, 0, 0xfb], vec![0xfc]]);
    let code = b.sent(2);
    assert_eq!((code[1].1[0], code[1].1.len()), (0xf0, 12));
    assert!(code[2..].iter().all(|m| m.1.len() == 2 && m.1[0] == 0xf1));
    // A choice in the middle of it counts from the next sixteenth on.
    let _p = b.play(&song()?, 0, false, Roll::default(), 0)?;
    b.run(3.)?;
    let before = b.sent(0).len();
    b.order(Order::Ways(vec![Way::default(); 3], Tape::default()))?;
    b.run(4.)?;
    let sent = b.sent(0);
    let told: Vec<_> = sent[before..].iter().filter(|m| m.1.len() > 1).collect();
    assert_eq!(told.len(), 1);
    assert!(told[0].1.starts_with(&[0xf2]) && told[0].1.ends_with(&[0xfb, 0xf8]));
    Ok(())
}

#[test]
fn a_clock_can_go_on_while_nothing_plays() -> Result<()> {
    let keep = Way {
        keep: true,
        ..Way::default()
    };
    let mut b = Bench::new(&[keep, Way::default()], Tape::default());
    b.order(Order::Tempo(90.))?;
    b.run(4.)?;
    let idle = ticks(&b.sent(0));
    assert!(b.sent(1).is_empty() && (143..=146).contains(&idle.len()));
    for w in idle.windows(2) {
        assert!((w[1] - w[0] - 1. / 36.).abs() < 1e-6);
    }
    let _p = b.play(&song()?, 0, false, Roll::default(), 0)?;
    b.run(6.)?;
    b.order(Order::Stop)?;
    b.order(Order::Tempo(120.))?;
    b.run(8.)?;
    let sent = b.sent(0);
    let stop = sent.iter().position(|m| m.1 == [0xfc]).unwrap();
    let after = ticks(&sent[stop..]);
    assert!((93..=98).contains(&after.len()), "{}", after.len());
    assert_eq!(b.sent(1).last().unwrap().1, [0xfc]);
    // No two ticks come in a bunch, also where one follows the other.
    let all = ticks(&sent);
    assert!(all.windows(2).all(|w| w[1] - w[0] > 0.0005));
    Ok(())
}

/// Bytes as the input of another program sorts them.
fn heard(sent: &[(f64, Vec<u8>)]) -> Vec<(f64, Beat)> {
    let mut out = vec![];
    for (at, bytes) in sent {
        let mut rest = &bytes[..];
        while let Some(&b) = rest.first() {
            let (beat, len) = match b {
                0xf8 => (Beat::Tick, 1),
                0xfa => (Beat::Start, 1),
                0xfb => (Beat::Continue, 1),
                0xfc => (Beat::Stop, 1),
                0xf1 => (Beat::Quarter(rest[1]), 2),
                0xf2 => (Beat::Position(rest[1] as u16 | (rest[2] as u16) << 7), 3),
                0xf0 => (Beat::Code([rest[5], rest[6], rest[7], rest[8]]), 10),
                _ => unreachable!(),
            };
            out.push((*at, beat));
            rest = &rest[len..];
        }
    }
    out
}

#[test]
fn song_position_keeps_to_the_map_through_a_curve_and_another_meter() -> Result<()> {
    let mut s = song()?;
    // 120 to 80 over two bars, then 7/8.
    let (a, z) = (s.ahead(0, 8.), s.ahead(0, 16.));
    s.add_point(a)?;
    s.add_point(z)?;
    let mut points = s.points();
    points[1].ramp = true;
    points[2].bpm = 80.into();
    let meters = s.meters();
    s.retime(&points, &meters)?;
    s.add_meter(s.ahead(0, 16.), 7, 8)?;
    let map = s.sections();
    for start in [0., 5.1, 9.3, 11.75, 17.6] {
        let from = frame_of(&map, start).round();
        let mut b = Bench::new(&[Way::default()], Tape::default());
        let _p = b.play(&s, from as u64, false, Roll::default(), 0)?;
        b.run(6.)?;
        let sent = b.sent(0);
        // It names the next sixteenth, and that one's own tick comes with it.
        let step = (start * 4. - 1e-3).ceil();
        let first = match start == 0. {
            true => vec![0xfa, 0xf8],
            false => vec![0xf2, step as u8, 0, 0xfb, 0xf8],
        };
        assert_eq!(sent[0].1, first);
        for (k, at) in ticks(&sent).iter().enumerate() {
            let place = from + at * RATE as f64;
            let beat = step / 4. + k as f64 / 24.;
            assert!(
                (frame_of(&map, beat) - place).abs() < 2.,
                "{start}: tick {k}"
            );
        }
        // Another copy that follows it knows where it is all the time.
        let mut f = Follower::default();
        for (at, beat) in heard(&sent) {
            f.feed(b.at(at), beat);
            let here = f.beat(b.at(at));
            if let Some(here) = here.filter(|_| at > 1.) {
                let want = beats(&map, from + at * RATE as f64);
                // The curve is slower than its last beats say, by a little.
                assert!((here - want).abs() < 0.02, "{start}: {here} {want}");
            }
        }
    }
    Ok(())
}

#[test]
fn a_loop_and_time_code_start_over_together() -> Result<()> {
    let both = Way {
        code: true,
        ..Way::default()
    };
    let tape = Tape {
        rate: Rate::F25,
        start: 90_000,
    };
    let mut s = song()?;
    s.cycle = Some((48_000, 144_000));
    let mut b = Bench::new(&[both], tape);
    let _p = b.play(&s, 48_000, true, Roll::default(), 0)?;
    b.run(5.)?;
    let sent = b.sent(0);
    let whole: Vec<_> = sent.iter().filter(|m| m.1[0] == 0xf0).collect();
    // One hour and a second, at the start and after each round of two seconds.
    // An odd frame waits for the next even one.
    assert_eq!(whole.len(), 3);
    for (k, m) in whole.iter().enumerate() {
        assert_eq!(m.1[5..9], [1 | 1 << 5, 0, 1, 1]);
        assert!((m.0 - 2. * k as f64 - 0.04).abs() < 0.0001, "{}", m.0);
    }
    let again: Vec<_> = sent.iter().filter(|m| m.1[0] == 0xfc).collect();
    assert_eq!(again.len(), 2);
    assert_eq!(again[0].1, [0xfc, 0xf2, 8, 0, 0xfb, 0xf8]);
    Ok(())
}

#[test]
fn receivers_hear_nothing_of_a_playback_that_takes_over() -> Result<()> {
    let both = Way {
        code: true,
        ..Way::default()
    };
    let mut b = Bench::new(&[both], Tape::default());
    let s = song()?;
    let mut p = b.play(&s, 0, false, Roll::default(), 0)?;
    b.run(3.)?;
    // The same song goes on where it is, in place of itself.
    let count = 160_000.;
    let from = count as u64 - audio::BLEND;
    let next = p.hand_over(&s, from, false, None, Roll::default(), from as f64)?;
    let mut next = next.context("no device")?;
    b.out = b.out.as_mut().map(Output::take);
    b.order(Order::GoOn(next.clock()))?;
    b.run(5.)?;
    let sent = b.sent(0);
    let more = |m: &&(f64, Vec<u8>)| m.1.len() > 2 || matches!(m.1[0], 0xfa..=0xfc);
    assert_eq!(sent.iter().filter(more).count(), 2, "only the start");
    let all = ticks(&sent);
    for (k, at) in all.iter().enumerate() {
        assert!((at - k as f64 / 48.).abs() < 0.0002, "tick {k}: {at}");
    }
    let code: Vec<_> = sent.iter().filter(|m| m.1[0] == 0xf1).collect();
    for (k, w) in code.windows(2).enumerate() {
        assert_eq!(w[1].1[1] >> 4, ((w[0].1[1] >> 4) + 1) & 7, "piece {k}");
        assert!((w[1].0 - w[0].0 - 0.01).abs() < 0.0002);
    }
    // Elsewhere, the receiver is told.
    let from = 480_000;
    let place = (b.t * 48_000. + 9_600.).round();
    p = next
        .hand_over(&s, from, false, None, Roll::default(), place)?
        .context("no device")?;
    b.out = b.out.as_mut().map(Output::take);
    b.order(Order::GoOn(p.clock()))?;
    b.run(6.)?;
    let sent = b.sent(0);
    let jump = sent.iter().find(|m| m.1[0] == 0xfc).context("no jump")?;
    assert_eq!(jump.1, [0xfc, 0xf2, 80, 0, 0xfb, 0xf8]);
    assert!((jump.0 - place * FRAME).abs() < 0.0002);
    Ok(())
}

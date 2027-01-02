// SPDX-License-Identifier: GPL-3.0-or-later
//! Following time code, and choices of what is followed, on simulated time.
use super::{super::code::Rate, *};
use crate::{audio::simulated::Output, session::MidiInput};

/// Another device that plays, stops and jumps. `code` tells its frame at a
/// second, if it runs then.
struct Deck {
    app: Studio,
    base: Instant,
    t: f64,
    last: Option<i64>,
    /// Up to how much later than sent a message is read.
    noise: f64,
    /// How many of a hundred messages are lost.
    loss: u64,
    count: u64,
    heard: Vec<f32>,
    /// How far this program is ahead: second and milliseconds.
    off: Vec<(f64, f64)>,
    /// Loudspeakers are this many frames away.
    late: u32,
}
/// A song of a minute with a quiet tone all through it.
fn song(bpm: f64) -> Result<Session> {
    let mut s = Session {
        bpm: bpm.into(),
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
/// The tone changes by so much from frame to frame.
const STEP: f32 = 0.0076;
impl Deck {
    fn new(s: Session, prefs: impl FnOnce(&mut super::super::prefs::Prefs)) -> Result<Self> {
        let mut app = Studio::from_session(s, "Test".into());
        app.looping = false;
        app.live.desk = Some(vec![]);
        app.set_midi_input(MidiInput::start(std::io::empty())?);
        let id = app.control.ports.with_role(|r| r.notes)[0].clone();
        let ways = app.sync.prefs.ports.entry(id).or_default();
        ways.from.code = true;
        prefs(&mut app.sync.prefs);
        app.follow_toggle()?;
        let base = Instant::now() + Duration::from_secs(100);
        app.live.moment = Some(base);
        Ok(Self {
            app,
            base,
            t: 0.,
            last: None,
            noise: 0.0004,
            loss: 0,
            count: 0,
            heard: vec![],
            off: vec![],
            late: 0,
        })
    }
    fn at(&self, t: f64) -> Instant {
        self.base + Duration::from_secs_f64(t)
    }
    fn follower(&self) -> &Follower {
        self.app.sync.follower.as_ref().unwrap()
    }
    fn starts(&self) -> usize {
        self.app.live.desk.as_ref().unwrap().len()
    }
    /// Go on for some seconds. Messages come from `code`.
    fn run(&mut self, seconds: f64, code: impl Fn(f64) -> Option<f64>) -> Result<()> {
        let rate = self.follower().tape.rate;
        let end = self.t + seconds;
        while self.t < end - 1e-9 {
            let mut news = vec![];
            for k in 1..=40 {
                let t = self.t + k as f64 * 0.00025;
                let Some(now) = code(t) else {
                    self.last = None;
                    continue;
                };
                let q = (now * 4. + 1e-6).floor() as i64;
                let next = match self.last {
                    Some(l) if q == l => continue,
                    Some(l) => q == l + 1,
                    // It begins with the first of the eight.
                    None => q.rem_euclid(8) == 0,
                };
                if !next {
                    self.last = None;
                    continue;
                }
                self.last = Some(q);
                self.count += 1;
                let dice = self.count * 7_919 % 100;
                if dice < self.loss {
                    continue;
                }
                let stamp = Stamp::of(rate, q.div_euclid(8) * 2);
                let piece = stamp.piece(rate, q.rem_euclid(8) as u8)[1];
                let at = t + (self.count * 31 % 97) as f64 / 97. * self.noise;
                news.push((self.at(at), Beat::Quarter(piece)));
            }
            self.t += 0.01;
            self.step(news)?;
            if let (Some(code), Some(p)) = (code(self.t), &self.app.play) {
                let clock = p.clock();
                let count = self.app.sync.meet.count_at(self.at(self.t));
                let count = count.filter(|c| *c >= clock.start as f64);
                if let Some(count) = count {
                    let place = self.follower().tape.place(code);
                    self.off.push((self.t, (count - place) / 48.));
                }
            }
        }
        Ok(())
    }
    fn step(&mut self, news: Vec<(Instant, Beat)>) -> Result<()> {
        let now = self.at(self.t);
        self.app.live.moment = Some(now);
        self.app.follow_beats(news)?;
        if self.app.play.is_some() {
            if let Some(out) = self.app.live.desk.as_mut().and_then(|d| d.last_mut()) {
                out.delay(self.late);
                self.heard.extend(Output::play(out, 480, now));
            }
        }
        self.app.tick()
    }
    fn worst(&self, from: f64) -> f64 {
        let part = self.off.iter().filter(|o| o.0 >= from);
        part.map(|o| o.1.abs()).fold(0., f64::max)
    }
    /// The largest change between two frames in a row while it plays.
    fn click(&self) -> f32 {
        // Not the start itself, which can be anywhere in the tone.
        let from = self.heard.iter().position(|x| *x != 0.).unwrap_or(0);
        let h = &self.heard[from..];
        h.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0., f32::max)
    }
}
fn tape(p: &mut super::super::prefs::Prefs, rate: Rate, hour: u8) {
    (p.rate, p.start) = (rate, [hour, 0, 0, 0]);
}

#[test]
fn it_starts_in_the_middle_with_time_code_and_stays_with_it() -> Result<()> {
    for rate in Rate::ALL {
        let mut d = Deck::new(song(133.)?, |p| tape(p, rate, 1))?;
        d.late = 480;
        let start = d.follower().tape.start as f64;
        // The other device runs 100 millionths fast, and began 20 s into it.
        let code = |t: f64| Some(start + (20. + t * 1.0001) * rate.speed());
        assert_eq!(d.app.follow_text(), "Waiting");
        d.run(1., code)?;
        assert!(d.app.play.is_some() && d.starts() == 1, "{rate:?}");
        assert!(d.app.status.contains(rate.name()), "{}", d.app.status);
        d.run(19., code)?;
        assert_eq!(d.starts(), 1);
        println!("{rate:?}: {:.3} ms off at worst", d.worst(2.));
        assert!(d.worst(2.) < 1., "{} ms", d.worst(2.));
        // The tempo stays that of the song.
        assert_eq!(d.app.now.session.bpm, 133);
        assert!(d.app.tempo_typed(0, "120").is_ok());
        let f = d.app.followed().unwrap();
        assert!(f.code && f.locked && f.state == "Locked", "{f:?}");
        let mark = d.app.sync_mark().unwrap();
        assert!(mark.name == "Code" && mark.locked);
        let shown = d.app.follow_text();
        let frame = Stamp::parse(&shown).and_then(|s| s.frame(rate)).unwrap() as f64;
        assert!((frame - code(d.t).unwrap()).abs() < 2., "{shown}");
    }
    Ok(())
}

#[test]
fn a_dropout_is_bridged_and_a_longer_one_stops() -> Result<()> {
    let rate = Rate::F25;
    let mut d = Deck::new(song(120.)?, |p| {
        tape(p, rate, 0);
        p.dropout = 12;
    })?;
    let code = |t: f64| Some(t * 25.);
    d.run(5., code)?;
    // Ten frames are missing, and one message in ten is lost all the time.
    d.run(0.4, |_| None)?;
    assert!(d.app.play.is_some());
    assert_eq!(d.app.followed().unwrap().state, "Bridging a dropout");
    d.loss = 10;
    d.run(5., code)?;
    assert_eq!(d.starts(), 1);
    assert!(
        d.follower().chase.missed > 0 && d.worst(1.) < 2.,
        "{}",
        d.worst(1.)
    );
    d.loss = 0;
    // Fifteen are too many.
    d.run(0.46, |_| None)?;
    assert!(d.app.play.is_some());
    d.run(0.14, |_| None)?;
    assert!(d.app.play.is_none());
    assert_eq!(d.app.status, "Stopped without time code");
    // It comes back somewhere else.
    d.run(3., |t| Some((t + 20.) * 25.))?;
    assert!(d.app.play.is_some() && d.starts() == 2);
    assert!(d.off.last().unwrap().1.abs() < 1.);
    Ok(())
}

#[test]
fn it_waits_for_the_song_and_knows_when_that_is_over() -> Result<()> {
    let mut d = Deck::new(song(120.)?, |p| tape(p, Rate::F30, 1))?;
    let start = d.follower().tape.start as f64;
    let code = |t: f64| Some(start + (t - 4.) * 30.);
    d.run(2., code)?;
    assert!(d.app.play.is_none());
    let state = d.app.followed().unwrap().state;
    assert!(state.starts_with("The song begins in 2.0"), "{state}");
    // The very first frame of it is there on time.
    d.run(2.05, code)?;
    assert!(d.app.play.is_some());
    let loud = d.heard.iter().position(|x| x.abs() > 1e-4).unwrap();
    assert!(loud > 0);
    d.run(3., code)?;
    assert!(d.starts() == 1 && d.worst(4.) < 1., "{} ms", d.worst(4.));
    // From there to its end, and beyond.
    let near = |t: f64| Some(start + (t + 50.) * 30.);
    d.run(6., near)?;
    assert!(d.app.play.is_none(), "{}", d.app.status);
    assert_eq!(d.app.followed().unwrap().state, "Past the end of the song");
    // Before the song again: it stands at its beginning.
    d.run(1., |t| Some(start - 900. + t * 30.))?;
    assert!(d.app.play.is_none());
    Ok(())
}

#[test]
fn a_jump_is_followed_without_a_click() -> Result<()> {
    let mut d = Deck::new(song(120.)?, |p| tape(p, Rate::F24, 0))?;
    d.run(4., |t| Some(t * 24.))?;
    d.run(4., |t| Some((t + 15.5) * 24.))?;
    assert_eq!(d.starts(), 2);
    assert!(d.worst(7.) < 1., "{} ms", d.worst(7.));
    d.run(4., |t| Some((t - 5.) * 24.))?;
    assert!(d.worst(11.) < 1., "{} ms", d.worst(11.));
    // A tone that goes over into itself stays below twice its own step.
    assert!(d.click() < STEP * 2.1, "{}", d.click());
    // Standing still, a whole time code moves the playhead.
    d.run(1., |_| None)?;
    assert!(d.app.play.is_none());
    let there = Beat::Code([0, 0, 30, 12]);
    let now = d.at(d.t);
    d.step(vec![(now, there)])?;
    assert_eq!(d.app.cursor, 30 * 48_000 + 24_000);
    // From there it can be moved.
    d.app.cursor = 7;
    d.step(vec![])?;
    assert_eq!(d.app.cursor, 7);
    Ok(())
}

#[test]
fn whoever_stops_here_is_left_alone() -> Result<()> {
    let mut d = Deck::new(song(120.)?, |p| tape(p, Rate::F25, 0))?;
    let code = |t: f64| Some(t * 25.);
    d.run(3., code)?;
    d.app.pause()?;
    d.run(3., code)?;
    assert!(d.app.play.is_none());
    assert_eq!(d.app.followed().unwrap().state, "Stopped here");
    // Started again it finds its place by itself.
    d.app.start_playing()?;
    d.run(3., code)?;
    assert!(
        d.app.play.is_some() && d.worst(8.) < 1.,
        "{} ms",
        d.worst(8.)
    );
    Ok(())
}

#[test]
fn a_wobbly_device_is_followed_calmly_and_an_offset_is_kept() -> Result<()> {
    let mut d = Deck::new(song(120.)?, |p| {
        tape(p, Rate::F25, 0);
        for ways in p.ports.values_mut() {
            ways.from.offset = 15.;
        }
    })?;
    d.noise = 0.012;
    let code = |t: f64| Some((t + 5.) * 25.);
    d.run(25., code)?;
    // It is as late as was asked for, and by half of what messages are late.
    let part: Vec<_> = d.off.iter().filter(|o| o.0 > 10.).map(|o| o.1).collect();
    let mean = part.iter().sum::<f64>() / part.len() as f64;
    let far = part.iter().map(|x| (x - mean).abs()).fold(0., f64::max);
    println!("wobble of ±6 ms: {mean:.2} ms, ±{far:.2} ms");
    assert!((mean + 21.).abs() < 1.5 && far < 2., "{mean} {far}");
    assert_eq!(d.starts(), 1);
    // Speed is all that was used, and that is not heard.
    assert!(d.click() < STEP * 1.2, "{}", d.click());
    Ok(())
}

/// Clock with start at two seconds, and what comes of it.
fn clocked(what: Follow, bpm: f64) -> Result<Deck> {
    let mut d = Deck::new(song(120.)?, |p| p.follow = what)?;
    let period = 60. / bpm / 24.;
    let mut k = 0u64;
    while d.t < 12. {
        let mut news = vec![];
        d.t += 0.01;
        while k as f64 * period <= d.t {
            let at = k as f64 * period;
            if k == 96 {
                news.push((d.at(at - 0.001), Beat::Position(32)));
                news.push((d.at(at - 0.001), Beat::Continue));
            }
            news.push((d.at(at), Beat::Tick));
            k += 1;
        }
        d.step(news)?;
    }
    Ok(d)
}
#[test]
fn tempo_and_position_can_be_followed_each_for_itself() -> Result<()> {
    let both = clocked(Follow::Both, 126.)?;
    assert_eq!(both.app.now.session.bpm, 126);
    let beat = |d: &Deck| {
        let p = d.app.play.as_ref().unwrap();
        beats(&p.clock().sections, p.clock().frame_at(d.at(d.t)).unwrap())
    };
    let want = 8. + (both.t - 96. * 60. / 126. / 24.) * 126. / 60.;
    assert!((beat(&both) - want).abs() < 0.005, "{} {want}", beat(&both));
    // The tempo alone starts nothing.
    let mut tempo = clocked(Follow::Tempo, 126.)?;
    assert!(tempo.app.play.is_none());
    tempo.app.start_playing()?;
    for _ in 0..20 {
        tempo.t += 0.01;
        tempo.step(vec![])?;
    }
    assert!(tempo.app.play.is_some());
    // The position alone leaves the song its tempo, and says so if that does
    // not fit.
    let place = clocked(Follow::Position, 126.)?;
    assert_eq!(place.app.now.session.bpm, 120);
    assert!(place.app.play.is_some());
    assert!(place.app.status.contains("126"), "{}", place.app.status);
    let near = clocked(Follow::Position, 120.2)?;
    assert_eq!(near.app.now.session.bpm, 120);
    let want = 8. + (near.t - 96. * 60. / 120.2 / 24.) * 120.2 / 60.;
    assert!((beat(&near) - want).abs() < 0.005, "{} {want}", beat(&near));
    Ok(())
}

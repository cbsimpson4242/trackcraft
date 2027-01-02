// SPDX-License-Identifier: GPL-3.0-or-later
//! Keys from a port and from the screen, through the whole program to a device
//! that is not there.
use super::{control::tests::Rig, *};
use crate::{
    audio::{
        instruments::{Kind, Patch},
        simulated::Output as Device,
        tests::wait,
    },
    session::{sequence::instrument_track, Instrument, Sequence},
};

/// Callbacks of this length.
const N: usize = 128;

/// A track without notes that an instrument plays.
pub(super) fn keys(name: &str, kind: Kind) -> Result<session::Track> {
    let mut seq = Sequence::new(120, 2);
    seq.instrument = Instrument::Patch;
    seq.patch = Some(Patch::new(kind).into());
    instrument_track(name.into(), seq, 0, Default::default())
}
pub(super) struct Room {
    pub r: Rig,
    out: Device,
}
impl Room {
    /// These tracks stand, the first one is chosen, and a keyboard plays it.
    pub fn new(tracks: Vec<session::Track>) -> Result<Self> {
        let s = Session {
            tracks,
            master: 1.,
            ..Session::default()
        };
        let mut a = Studio::from_session(s, "Hands".into());
        a.looping = false;
        let mut r = Rig::new(a, &[("keys", "Keys")])?;
        r.control.ports.setup_mut("keys").roles.notes = true;
        r.tick()?;
        r.a.live.desk = Some(vec![]);
        r.a.midi.monitor = true;
        r.tick()?;
        let out = r.a.live.desk.as_mut().unwrap().pop();
        let out = out.context("nothing stands")?;
        Ok(Self { r, out })
    }
    /// What the device plays in so many callbacks, while the windows sleep.
    pub fn hear(&mut self, calls: usize) -> Vec<f32> {
        let mut all = vec![];
        for _ in 0..calls {
            all.extend(self.out.play(N, Instant::now()));
        }
        all
    }
    /// The same while the windows are awake.
    pub fn run(&mut self, calls: usize) -> Result<Vec<f32>> {
        let mut all = vec![];
        for _ in 0..calls {
            all.extend(self.hear(1));
            self.r.tick()?;
            let more = self.r.a.live.desk.as_ref().map_or(0, Vec::len);
            assert_eq!(more, 0, "another device is opened: {}", self.r.a.status);
            self.settle();
        }
        Ok(all)
    }
    /// This device asks far more often than a real one, so what stands gets
    /// the time to hear of the tracks that are played now.
    fn settle(&self) {
        let a = &self.r.a;
        let stands = a.sounding().filter(|_| a.play.is_none());
        let Some(p) = stands else { return };
        let all = p.played(&a.now.session);
        let all: Vec<u16> = all.into_iter().map(|i| audio::track_number(&a.now.session, i)).collect();
        wait("nobody hears of them", || self.out.told(&all));
    }
    /// Bytes from the keyboard, which nobody but its thread has seen yet.
    pub fn send(&mut self, bytes: &[u8]) {
        self.r.desk.send("keys", bytes);
        let desk = self.r.desk.clone();
        wait("nobody took the key", || desk.done("keys"));
    }
    pub fn on(&mut self, key: u8) {
        self.send(&[0x90, key, 100]);
    }
    pub fn off(&mut self, key: u8) {
        self.send(&[0x80, key, 0]);
    }
    /// Until nothing is heard any more.
    pub fn quiet(&mut self) -> Result<()> {
        for _ in 0..200 {
            if loud(&self.run(20)?) < 1e-4 {
                return Ok(());
            }
        }
        anyhow::bail!("a note hangs")
    }
}
pub(super) fn loud(all: &[f32]) -> f32 {
    all.iter().fold(0., |m, x| m.max(x.abs()))
}
/// The quietest stretch of so many frames.
fn least(all: &[f32], n: usize) -> f32 {
    all.chunks_exact(n).map(loud).fold(f32::MAX, f32::min)
}

#[test]
fn a_key_is_heard_before_the_windows_know_of_it() -> Result<()> {
    let mut m = Room::new(vec![keys("Keys", Kind::Polysynth)?])?;
    assert_eq!(loud(&m.hear(10)), 0.);
    m.on(60);
    assert!(loud(&m.hear(4)) > 0., "it waits for the windows");
    // They hear of it all the same, and do not strike again.
    let sound = m.run(100)?;
    assert!(loud(&sound) > 0.01);
    assert_eq!(m.r.a.handplay.down(), 1);
    m.off(60);
    m.hear(4);
    assert_eq!(m.r.a.handplay.down(), 0);
    m.quiet()
}

#[test]
fn what_is_held_sounds_on_while_the_song_starts_and_stops() -> Result<()> {
    let mut m = Room::new(vec![keys("Keys", Kind::Organ)?])?;
    m.on(60);
    m.run(60)?;
    let mut all = vec![];
    for _ in 0..3 {
        m.r.a.action(Action::Play)?;
        assert!(m.r.a.play.is_some());
        all.extend(m.run(40)?);
        m.r.a.action(Action::Play)?;
        assert!(m.r.a.play.is_none());
        all.extend(m.run(40)?);
    }
    assert!(least(&all, 480) > 0.02, "a gap: {}", least(&all, 480));
    m.off(60);
    m.quiet()
}

#[test]
fn a_key_comes_up_on_the_track_that_has_it() -> Result<()> {
    let tracks = vec![keys("One", Kind::Organ)?, keys("Two", Kind::Organ)?];
    let mut m = Room::new(tracks)?;
    for playing in [false, true] {
        if playing {
            m.r.a.action(Action::Play)?;
        }
        for to in [1, 0] {
            m.on(60);
            m.run(20)?;
            m.r.a.now.track = to;
            let sound = m.run(40)?;
            assert!(least(&sound, 512) > 0.01, "it ends with the choice");
            m.on(67);
            assert!(loud(&m.run(40)?) > 0.01);
            m.off(60);
            m.off(67);
            m.quiet().with_context(|| format!("playing {playing}, to {to}"))?;
        }
    }
    Ok(())
}

#[test]
fn all_notes_off_reaches_what_is_played_live() -> Result<()> {
    let mut m = Room::new(vec![keys("Keys", Kind::Organ)?])?;
    for playing in [false, true] {
        if playing {
            m.r.a.action(Action::Play)?;
        }
        m.send(&[0xb0, 64, 127]);
        m.on(60);
        m.off(60);
        m.on(64);
        assert!(loud(&m.run(40)?) > 0.01);
        m.r.a.panic()?;
        m.quiet()?;
        m.off(64);
        m.send(&[0xb0, 64, 0]);
        m.run(4)?;
    }
    Ok(())
}

#[test]
fn another_instrument_or_project_leaves_nothing_behind() -> Result<()> {
    let mut m = Room::new(vec![keys("Keys", Kind::Organ)?])?;
    m.on(60);
    assert!(loud(&m.run(40)?) > 0.01);
    let other = keys("Keys", Kind::Polysynth)?;
    let base = m.r.a.now.clone();
    m.r.a.now.session.tracks[0].lane.sequence = other.lane.sequence;
    m.r.a.commit(base);
    m.run(40)?;
    m.off(60);
    m.quiet()?;
    m.on(62);
    assert!(loud(&m.run(40)?) > 0.01, "the next instrument plays");
    // Without a port nobody plays any more.
    m.r.a.midi.monitor = false;
    m.r.a.midi_hush();
    m.quiet()
}

/// Whatever has something to play is heard with that, and never with the plain
/// tone of the cue, which a track that plays nothing still gets.
#[test]
fn patches_and_plugins_answer_with_their_own_sound() -> Result<()> {
    let _setup = audio::plugins::tests::setup();
    let mut patch = keys("Patch", Kind::Polysynth)?;
    patch.lane.modular = audio::modular::Patch::preset(2);
    let mut plugin = keys("Plug-in", Kind::Polysynth)?;
    plugin.lane.plugin = Some(audio::plugins::studio_tests::studio("multi"));
    for t in [patch, plugin] {
        let name = t.lane.name.clone();
        let mut m = Room::new(vec![t])?;
        for playing in [false, true] {
            if playing {
                m.r.a.action(Action::Play)?;
            }
            m.on(60);
            let first = m.hear(8);
            assert!(loud(&first) > 1e-3, "{name} {playing}");
            m.run(20)?;
            assert!(m.r.a.hand_lives() && m.r.a.midi.idle_cue.is_none(), "{name}");
            m.off(60);
            m.quiet().context(name.clone())?;
        }
    }
    Ok(())
}

#[test]
fn a_key_that_moves_a_control_is_no_note() -> Result<()> {
    let mut m = Room::new(vec![keys("Keys", Kind::Organ)?])?;
    let pan = audio::automation::Param::Pan;
    m.r.a.learn(audio::automation::Owner::Track(0), pan, 1)?;
    m.run(1)?;
    // While a control is learned, no key is a note.
    m.on(40);
    assert_eq!(loud(&m.run(10)?), 0., "it is heard while it is learned");
    m.off(40);
    m.run(4)?;
    assert_eq!(m.r.a.now.session.mappings.len(), 1);
    m.on(40);
    assert_eq!(loud(&m.run(10)?), 0., "it moves the pan, and plays");
    m.off(40);
    m.on(60);
    assert!(loud(&m.run(40)?) > 0.01);
    m.off(60);
    m.quiet()
}

#[test]
fn letters_and_a_keyboard_that_is_pulled_out() -> Result<()> {
    use super::piano::tests::{down, up};
    let mut m = Room::new(vec![keys("Keys", Kind::Organ)?])?;
    m.on(48);
    m.run(20)?;
    m.r.desk.unplug("keys");
    wait("it stays", || {
        m.r.tick().unwrap();
        m.r.a.status.contains("disconnected")
    });
    m.r.desk.plug("keys", "Keys");
    m.quiet()?;
    m.r.a.piano_toggle()?;
    down(&mut m.r.a, sdl2::keyboard::Scancode::A);
    assert!(loud(&m.run(20)?) > 0.01, "a letter");
    up(&mut m.r.a, sdl2::keyboard::Scancode::A);
    m.quiet()
}

/// A knob that turns under held keys does not cut them off, and neither does
/// another device.
#[test]
fn edits_are_heard_under_the_hands() -> Result<()> {
    use audio::sound::{Kind as Sound, Module};
    let mut t = keys("Keys", Kind::Organ)?;
    t.lane.sound.enabled = true;
    t.lane.sound.modules = vec![Module::new(Sound::Gain)];
    let mut m = Room::new(vec![t])?;
    m.on(60);
    m.run(40)?;
    let before = loud(&m.run(40)?);
    // What is heard from the change on until it is as loud as that, which is as
    // soon as the thread that prepares it gets to it.
    let change = |m: &mut Room, f: &dyn Fn(&mut Session), want: f32| -> Result<Vec<f32>> {
        let base = m.r.a.now.clone();
        f(&mut m.r.a.now.session);
        m.r.a.commit(base);
        let (mut all, mut last) = (vec![], 0.);
        for _ in 0..500 {
            let now = m.run(20)?;
            all.extend(&now);
            last = loud(&now) / before;
            if (last / want - 1.).abs() < 0.3 {
                return Ok(all);
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        anyhow::bail!("{last} instead of {want}, {}", m.r.a.status)
    };
    let down = change(&mut m, &|s| s.tracks[0].lane.sound.modules[0].params[0] = -12., 0.25)?;
    assert!(least(&down, 480) > 0.005, "a gap");
    let more = change(&mut m, &|s| {
        let mut more = Module::new(Sound::Gain);
        more.id = 1;
        more.params[0] = 12.;
        s.tracks[0].lane.sound.modules.push(more);
    }, 1.)?;
    assert!(least(&more, 480) > 0.005, "a gap");
    m.off(60);
    m.quiet()
}

/// Nobody plays: the song is one graph on the thread of the mix, as ever.
#[test]
fn a_song_that_nobody_plays_into_is_mixed_in_one() -> Result<()> {
    let mut m = Room::new(vec![keys("Keys", Kind::Organ)?])?;
    m.r.a.midi.monitor = false;
    m.run(4)?;
    assert!(m.r.a.sounding().is_none());
    m.r.a.action(Action::Play)?;
    let p = m.r.a.play.as_ref().context("it does not play")?;
    assert!(!p.lives());
    Ok(())
}

/// The meters of the buses behind a played track move while the song stands,
/// and a knob of a device on one of them is heard at once.
#[test]
fn buses_behind_what_is_played_are_shown_and_follow() -> Result<()> {
    use audio::{
        routing::Output as Way,
        sound::{Kind as Sound, Module},
    };
    let mut m = Room::new(vec![keys("Keys", Kind::Organ)?, keys("Other", Kind::Organ)?])?;
    let base = m.r.a.now.clone();
    let s = &mut m.r.a.now.session;
    let bus = s.routing.add("Group")?;
    s.routing.add("Empty")?;
    s.routing.buses[0].effects.enabled = true;
    s.routing.buses[0].effects.modules = vec![Module::new(Sound::Gain)];
    s.tracks[0].lane.routing.output = Way::Bus(bus);
    m.r.a.commit(base);
    m.run(20)?;
    m.on(60);
    // This device does not wait for the thread that prepares the new bus.
    wait("the bus is not shown", || {
        m.run(20).unwrap();
        let p = m.r.a.sounding().expect("nothing stands");
        p.routing().bus(0)[0] > 0.01 && p.levels().bus(0) > 0.001
    });
    let p = m.r.a.sounding().context("nothing stands")?;
    assert!(m.r.a.play.is_none());
    assert!(p.routing().bus(1)[0] < 1e-6 && p.track_peak(1) < 1e-6);
    assert!(p.load().read().now > 0. && p.load().bus(0) > 0.);
    let before = loud(&m.run(40)?);
    let base = m.r.a.now.clone();
    m.r.a.now.session.routing.buses[0].effects.modules[0].params[0] = -24.;
    m.r.a.commit(base);
    m.run(20)?;
    wait("the knob is not heard", || loud(&m.run(8).unwrap()) < before * 0.2);
    m.off(60);
    m.quiet()
}

/// The switch for effects that are late counts as soon as nothing is held.
#[test]
fn late_effects_can_be_left_out_under_the_hands() -> Result<()> {
    use audio::sound::{Kind as Sound, Module};
    let mut t = keys("Keys", Kind::Organ)?;
    t.lane.sound.enabled = true;
    t.lane.sound.modules = vec![Module::new(Sound::TruePeak)];
    let delay = t.lane.sound.latency_at(session::Rate::FILE);
    let mut m = Room::new(vec![t])?;
    let took = |m: &mut Room| -> Result<usize> {
        m.run(40)?;
        m.on(60);
        let all = m.hear(2 + delay.div_ceil(N) + 2);
        m.off(60);
        m.run(400)?;
        let at = all.chunks_exact(2).position(|f| f[0].abs() > 1e-6);
        at.context("nothing is heard")
    };
    let first = took(&mut m)?;
    let saved = m.r.a.now.id;
    m.r.a.late_step()?;
    m.r.tick()?;
    // That is another stand, on a device of its own.
    let out = m.r.a.live.desk.as_mut().unwrap().pop();
    m.out = out.context("it stands as before")?;
    let second = took(&mut m)?;
    assert!(first >= second + delay - N && first <= second + delay + N, "{first} {second} {delay}");
    assert_eq!(m.r.a.now.id, saved, "it is no edit");
    m.quiet()
}

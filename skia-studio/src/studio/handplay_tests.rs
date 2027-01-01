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
fn keys(name: &str, kind: Kind) -> Result<session::Track> {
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
        }
        Ok(all)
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
    let each: Vec<f32> = all.chunks_exact(480).map(loud).collect();
    println!("RESULT {each:?}");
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
            assert!(loud(&m.run(40)?) > 0.01, "it ends with the choice");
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

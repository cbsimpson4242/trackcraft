// SPDX-License-Identifier: GPL-3.0-or-later
//! Start and stop while keys are down.
use super::{split_tests::far, *};
use crate::{
    audio::{
        notes::curve_tests::{session, track},
        tests::wait,
        plugins::{guest_tests, studio_tests as hosted},
        takes::Roll,
        simulated::Output,
        Frame, Playback, BLOCK,
    },
    session::{LiveMidi, Note, STEP},
};
use std::time::{Duration, Instant};

/// One track with these notes.
fn song(name: &str, notes: Vec<Note>) -> Result<Session> {
    let mut s = session(track(name, Default::default())?);
    let mut seq = s.tracks[0].sequence()?;
    seq.notes = notes;
    let bank = s.tracks[0].bank.clone();
    s.reinstrument(0, seq, bank)?;
    Ok(s)
}
fn live(stand: bool) -> Roll {
    Roll {
        live: vec![0],
        stand,
        ..Roll::default()
    }
}
/// What somebody does, before a callback.
#[derive(Clone, Copy, Debug)]
pub(super) enum Act {
    On(u8),
    Off(u8),
    Start(u64),
    Stop,
    /// On another track than the first one.
    OnOther(usize, u8),
    OffOther(usize, u8),
    /// These tracks are live from here on.
    Join(&'static [usize]),
    /// So late that the device plays on before they are.
    Joined,
    /// The project is another one from here on.
    Edit(fn(&mut Session)),
}
pub(super) struct Player {
    s: Session,
    pub p: Playback,
    out: Output,
    began: Instant,
    block: usize,
    /// What the device has asked for.
    sat: usize,
    stands: bool,
    roll: fn(bool) -> Roll,
    pub heard: Vec<Frame>,
}
impl Player {
    /// The song stands at its beginning.
    pub fn new(s: &Session, block: usize) -> Result<Self> {
        Self::with(s, block, live)
    }
    /// The same, played in another way.
    pub fn with(s: &Session, block: usize, roll: fn(bool) -> Roll) -> Result<Self> {
        let hz = s.rate.hz();
        let (p, out) = Playback::simulated_roll(&s.still(0), 0, false, hz, None, roll(true))?;
        Ok(Self {
            s: s.clone(),
            p,
            out,
            began: Instant::now(),
            block,
            sat: 0,
            stands: true,
            roll,
            heard: vec![],
        })
    }
    fn strike(&self, track: usize, message: LiveMidi) {
        let id = super::board::number(&self.s, track);
        // In the middle of the block before.
        let at = (self.sat as f64 - self.block as f64 / 2.) / self.s.rate.f64();
        let at = self.began + Duration::from_secs_f64(at.max(0.));
        assert!(self.p.strike(id, message, at));
    }
    fn go(&mut self, start: u64, stand: bool) -> Result<()> {
        let s = if stand { self.s.still(start) } else { self.s.clone() };
        let next = self.p.change_over(&s, start, false, None, (self.roll)(stand))?;
        self.p = next.context("no other playback")?;
        self.stands = stand;
        Ok(())
    }
    fn act(&mut self, act: Act) -> Result<()> {
        let channel = 0;
        match act {
            Act::On(key) => self.act(Act::OnOther(0, key))?,
            Act::Off(key) => self.act(Act::OffOther(0, key))?,
            Act::OnOther(track, key) => self.strike(
                track,
                LiveMidi::On {
                    channel,
                    key,
                    velocity: 100,
                },
            ),
            Act::OffOther(track, key) => self.strike(track, LiveMidi::Off { channel, key }),
            Act::Join(tracks) => {
                let still = self.stands.then(|| self.s.still(0));
                let s = still.as_ref().unwrap_or(&self.s);
                let done = self.p.replace_live(s, false, tracks)?;
                anyhow::ensure!(done, "nothing joins");
            }
            Act::Edit(edit) => {
                edit(&mut self.s);
                self.act(Act::Join(&[0]))?;
            }
            Act::Joined => wait("nobody joins", || self.out.front().unwrap().joined(2)),
            Act::Start(at) => self.go(at, false)?,
            Act::Stop => {
                self.p.rest()?;
                self.go(0, true)?;
            }
        }
        Ok(())
    }
    /// So many callbacks, with what is done before some of them.
    pub fn play(mut self, calls: usize, acts: &[(usize, Act)]) -> Result<Self> {
        for k in 0..calls {
            for (_, act) in acts.iter().filter(|a| a.0 == k) {
                self.act(*act)?;
            }
            self.out.waits(self.block);
            let at = self.sat as f64 / self.s.rate.f64();
            let mut data = vec![0f32; self.block * 2];
            let asked = memory::asked();
            self.out.fill_at(&mut data, self.began + Duration::from_secs_f64(at));
            assert_eq!(memory::asked(), asked, "the callback asked for memory");
            self.heard.extend_from_slice(data.as_chunks::<2>().0);
            self.sat += self.block;
            self.p.faded();
        }
        assert_eq!(self.p.meter().1, 0, "the queue ran dry");
        Ok(self)
    }
}
fn apart(a: &[Frame], b: &[Frame]) -> Option<(usize, Frame, Frame)> {
    let bits = |f: &Frame| f.map(f32::to_bits);
    let i = (0..a.len().min(b.len())).find(|i| bits(&a[*i]) != bits(&b[*i]))?;
    Some((i, a[i], b[i]))
}
const NAMES: [&str; 3] = ["Polysynth", "Organ", "FM synth"];

#[test]
fn a_held_note_sounds_on_over_start_and_stop() -> Result<()> {
    for name in NAMES {
        let mut s = song(name, vec![])?;
        s.tracks[0].lane.send = 0.4;
        let hold = [(10, Act::On(60)), (30, Act::On(67)), (130, Act::Off(60)), (140, Act::Off(67))];
        let still = Player::new(&s, 256)?.play(180, &hold)?;
        assert!(still.heard.iter().any(|f| f[0].abs() > 0.01), "{name}");
        let moves = [(50, Act::Start(0)), (90, Act::Stop), (110, Act::Start(0))];
        let all: Vec<_> = hold.into_iter().chain(moves).collect();
        let moved = Player::new(&s, 256)?.play(180, &all)?;
        // Notes that end are counted from another frame then, which rounds.
        let most = far(&still.heard, &moved.heard);
        assert!(most < 1e-6, "{name}: {most}");
    }
    Ok(())
}
/// A plug-in has one instance for all of it, and that one never hears a stretch
/// of time twice, or its sound would be another one from there on.
#[test]
fn a_plugin_sounds_on_over_start_and_stop() -> Result<()> {
    let _setup = crate::audio::plugins::tests::setup();
    for (name, plugin) in [
        ("CLAP", hosted::studio("multi")),
        ("VST3", guest_tests::guest_vst3(1)),
    ] {
        let mut s = song("Synth", vec![])?;
        s.tracks[0].lane.plugin = Some(plugin);
        s.settle_plugins();
        let hold = [(10, Act::On(60)), (130, Act::Off(60))];
        let still = Player::new(&s, 256)?.play(160, &hold)?;
        assert!(still.heard.iter().any(|f| f[0].abs() > 0.01), "{name}");
        let moves = [(50, Act::Start(0)), (90, Act::Stop), (110, Act::Start(0))];
        let all: Vec<_> = hold.into_iter().chain(moves).collect();
        let moved = Player::new(&s, 256)?.play(160, &all)?;
        assert_eq!(apart(&still.heard, &moved.heard), None, "{name}");
    }
    Ok(())
}
#[test]
fn a_song_begins_as_ever_when_nothing_sounds() -> Result<()> {
    let note = Note {
        tick: 0,
        key: 60,
        len: STEP * 3,
        velocity: 100,
        expression: Default::default(),
        ops: Default::default(),
    };
    for name in NAMES {
        let s = song(name, vec![note, Note { tick: STEP * 5, key: 64, ..note }])?;
        let mut whole = Graph::new(&s, 0, false)?;
        let mut own = vec![];
        for _ in 0..100 {
            let mut buf = [[0.; 2]; BLOCK];
            let n = whole.block(&mut buf)?;
            own.extend_from_slice(&buf[..n]);
        }
        let p = Player::new(&s, 256)?.play(70, &[(20, Act::Start(0))])?;
        assert!(p.heard[..20 * 256].iter().all(|f| *f == [0.; 2]), "{name}");
        assert_eq!(apart(&p.heard[20 * 256..], &own), None, "{name}");
    }
    Ok(())
}
#[test]
fn keys_come_up_when_more_tracks_are_played_by_then() -> Result<()> {
    for name in NAMES {
        let mut s = song(name, vec![])?;
        let mut other = s.tracks[0].clone();
        other.lane.routing.id = 2;
        s.tracks[0].lane.routing.id = 1;
        s.tracks.push(other);
        let starts = [None, Some((2, Act::Start(0)))];
        for (start, late) in starts.into_iter().flat_map(|s| (0..if s.is_some() { 2 } else { 8 }).map(move |k| (s, k))) {
            // The second one is struck before it is there, as its first key is
            // what has it join, and a few more come until then.
            let keys = [
                (20, Act::On(60)),
                (40, Act::OnOther(1, 67)),
                (40, Act::Join(&[0, 1])),
                (40 + late, Act::Joined),
                (44, Act::OnOther(1, 72)),
                (45, Act::OffOther(1, 72)),
                (45, Act::OnOther(1, 74)),
                (45, Act::OffOther(1, 74)),
                (110, Act::Off(60)),
                (120, Act::OffOther(1, 67)),
            ];
            // While the song plays, the rest goes on only as the device does.
            let keys = keys.into_iter();
            let keys = keys.filter(|k| start.is_none() || !matches!(k.1, Act::Joined));
            let acts: Vec<_> = start.into_iter().chain(keys).collect();
            let p = Player::new(&s, 256)?.play(700, &acts)?;
            let loud = |lo: usize, hi: usize| {
                let all = p.heard[lo * 256..hi * 256].iter();
                all.fold(0f32, |m, f| m.max(f[0].abs()))
            };
            let when = format!("{name} {} {late}", start.is_some());
            let (one, two) = (loud(25, 40), loud(80, 110));
            assert!(one > 0.01, "{when}");
            assert!(two > one * 1.5, "{when}: the other one is not heard");
            let each: Vec<f32> = (0..70).map(|k| loud(k * 10, k * 10 + 10)).collect();
            assert!(loud(690, 700) < 1e-4, "{when} hangs: {each:?}");
        }
    }
    Ok(())
}
/// Some send both ends of a note at once.
#[test]
fn a_note_that_ends_where_it_begins_does_not_hang() -> Result<()> {
    for name in NAMES {
        let s = song(name, vec![])?;
        let acts = [
            (20, Act::On(60)),
            (20, Act::Off(60)),
            (40, Act::On(60)),
            (40, Act::Start(0)),
            (41, Act::Off(60)),
        ];
        let p = Player::new(&s, 256)?.play(500, &acts)?;
        let end = p.heard[490 * 256..].iter().fold(0f32, |m, f| m.max(f[0].abs()));
        assert!(end < 1e-4, "{name} hangs at {end}");
    }
    Ok(())
}

/// Whatever is changed under a held key, it goes on, and comes up.
#[test]
fn edits_leave_held_keys_alone() -> Result<()> {
    use crate::{
        audio::sound::{Kind, Module},
        session::notefx::{Chain, Device},
    };
    fn phrases(s: &mut Session) {
        s.use_phrases_everywhere().unwrap();
    }
    fn gain(s: &mut Session) {
        s.tracks[0].lane.sound.modules[0].params[0] = -12.;
    }
    fn device(s: &mut Session) {
        s.tracks[0].lane.sound.insert(None, Module::new(Kind::Gain)).unwrap();
    }
    fn octaves(s: &mut Session) {
        phrases(s);
        let chord = Device::new(crate::session::notefx::Kind::Chord);
        s.tracks[0].lane.sequence.as_mut().unwrap().fx = Chain(vec![chord]);
    }
    fn patch(s: &mut Session) {
        let seq = s.tracks[0].lane.sequence.as_mut().unwrap();
        let other = crate::audio::instruments::Kind::Wavetable;
        seq.patch = Some(crate::audio::instruments::Patch::new(other).into());
    }
    fn all(s: &mut Session) {
        phrases(s);
        gain(s);
        device(s);
    }
    fn fader(s: &mut Session) {
        s.tracks[0].lane.volume = 0.5;
    }
    for name in NAMES {
        let mut s = song(name, vec![])?;
        s.tracks[0].lane.sound.enabled = true;
        device(&mut s);
        for (edit, what) in [
            (phrases as fn(&mut Session), "phrases"),
            (gain, "gain"),
            (device, "device"),
            (all, "all"),
            (fader, "fader"),
            (octaves, "note effect"),
            (patch, "instrument"),
        ] {
            for start in [None, Some((4, Act::Start(0)))] {
                let acts = [(20, Act::On(60)), (40, Act::Edit(edit)), (150, Act::Off(60))];
                let acts: Vec<_> = start.into_iter().chain(acts).collect();
                let p = Player::new(&s, 256)?.play(700, &acts)?;
                let loud = |lo: usize, hi: usize| {
                    let all = p.heard[lo * 256..hi * 256].iter();
                    all.fold(0f32, |m, f| m.max(f[0].abs()))
                };
                let at = format!("{name} {what} {}", start.is_some());
                let (before, after) = (loud(34, 40), loud(140, 150));
                let calls = p.heard[30 * 256..150 * 256].chunks(512);
                let least = calls.map(|c| c.iter().fold(0f32, |m, f| m.max(f[0].abs())));
                let least = least.fold(f32::MAX, f32::min);
                assert!(before > 0.01, "{at}: {before}");
                assert!(after > before * 0.2 && least > before * 0.1, "{at}: {before} {least} {after}");
                assert!(loud(690, 700) < 1e-4, "{at}: it hangs");
            }
        }
    }
    Ok(())
}

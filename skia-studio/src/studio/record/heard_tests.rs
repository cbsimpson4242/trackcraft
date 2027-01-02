// SPDX-License-Identifier: GPL-3.0-or-later
//! What is recorded is what was heard: a player plays, the take is played back,
//! and what went to the speakers both times is laid side by side.
//!
//! What was played live is heard a fixed number of frames after the place at
//! which it is written down: a block of the device, and what the devices need
//! that it goes through. Where that number is a multiple of a block of the
//! engine, both are the same to the bit. Otherwise whatever goes by blocks or
//! by the time of the song (envelopes in steps of 16 frames, devices that move
//! by themselves) is that much out of phase, as it is for a clip that somebody
//! moves. A note lies on a tick, so one that came between two of them moves by
//! half a tick at most. Devices with dice draw again.
use super::*;
use audio::{
    instruments,
    routing::{Output as Way, Send},
    sound::{Kind as Fx, Module, Patch},
};

/// From the moment at which a frame is heard to the one at which what was
/// played then is heard: a block of the device, and together with the devices
/// and the way from the speakers to the ears another one. So everything that
/// goes by blocks stands the same in both.
const LATER: u64 = 2 * N;

fn chain(kinds: &[Fx]) -> Patch {
    let module = |(i, k): (usize, &Fx)| {
        let mut m = Module::new(*k);
        m.id = i as u16 + 1;
        m
    };
    Patch {
        enabled: true,
        modules: kinds.iter().enumerate().map(module).collect(),
        ..Default::default()
    }
}
/// Devices on the track, a bus that it goes through, one that it sends to, and
/// one for the mix.
fn dress(r: &mut Rig) -> Result<()> {
    let s = &mut r.now.session;
    let [folder, room, mix] = ["Folder", "Echoes", "Mix"].map(|n| s.routing.add(n));
    let (folder, room, mix) = (folder?, room?, mix?);
    let lane = &mut s.tracks[0].lane;
    lane.sound = chain(&[Fx::Saturator, Fx::EqPlus]);
    (lane.volume, lane.pan) = (0.7, -0.25);
    lane.routing.output = Way::Bus(folder);
    lane.routing.sends = vec![Send {
        bus: room,
        level: 0.5,
        pre: false,
    }];
    s.routing.buses[0].effects = chain(&[Fx::CompPlus]);
    s.routing.buses[1].effects = chain(&[Fx::DelayPlus]);
    s.routing.buses[2].effects = chain(&[Fx::EqPlus]);
    s.routing.main = mix;
    Ok(())
}
/// A song of silence, which lasts long enough.
fn long() -> Track {
    track("Long", 480_000, |_| 0.)
}
impl Rig {
    /// Play until that frame, with keys that go down and up when a frame is
    /// heard.
    fn perform(&mut self, keys: &[(u64, u8, u8)], until: u64) -> Result<()> {
        let mut left = keys.iter().peekable();
        while self.app.play.as_ref().is_some_and(|p| p.performed() < until) {
            let now = self.time(self.turns * N);
            while let Some((frame, key, velocity)) = left.next_if(|k| self.when(k.0) <= now) {
                let at = self.when(*frame);
                let (channel, key) = (0, *key);
                let m = match velocity {
                    0 => LiveMidi::Off { channel, key },
                    v => LiveMidi::On {
                        channel,
                        key,
                        velocity: *v,
                    },
                };
                assert!(self.app.hand_strike(m, at), "nobody hears the keys");
                self.app.tape_midi(at, m, 0);
            }
            self.turn()?;
        }
        Ok(())
    }
    /// One callback of a device that is open while the song stands.
    fn stand(&mut self) -> Result<()> {
        let at = self.time(self.turns * N);
        self.turn()?;
        let out = self.app.live.desk.as_mut().and_then(|d| d.last_mut());
        out.context("nothing stands")?.play(N as usize, at);
        Ok(())
    }
    /// What went out since the song began, and where that is in `heard`.
    fn run(&mut self, until: u64) -> Result<Vec<f32>> {
        self.app.cursor = 0;
        self.action(Play)?;
        let from = self.heard.len();
        self.until(until)?;
        self.action(Play)?;
        Ok(self.heard[from..].to_vec())
    }
}
/// How late the devices of `dress` are that a note goes through. One that is
/// played is heard so much later, and a clip begins so much sooner.
fn ahead(s: &Session) -> u64 {
    let bus = |i: usize| s.routing.buses[i].effects.latency();
    (s.tracks[0].lane.sound.latency() + bus(0).max(bus(1)) + bus(2)) as u64
}
fn loud(all: &[f32]) -> f32 {
    all.iter().fold(0., |m, x| m.max(x.abs()))
}
/// How much later the first one has what the second one has, if that is so to
/// the bit.
fn shift(live: &[f32], back: &[f32]) -> std::result::Result<usize, String> {
    let first = |all: &[f32]| all.iter().position(|x| x.abs() > 1e-7);
    let (a, b) = first(live).zip(first(back)).ok_or("one of them is silent")?;
    let by = a.checked_sub(b).ok_or(format!("heard at {a}, played back at {b}"))?;
    let all = live[by..].iter().zip(back);
    let apart = all.clone().position(|(x, y)| x.to_bits() != y.to_bits());
    let far = all.fold(0f32, |m, (x, y)| m.max((x - y).abs()));
    match apart {
        None => Ok(by),
        Some(i) => Err(format!("{by} later, frame {i} is another one, {far} at most")),
    }
}
const TICK: u64 = 50;
/// Chords, a key that is struck again, and one that is held for long.
const PLAYED: [(u64, u8, u8); 14] = [
    (BEAT, 48, 100),
    (BEAT + 3 * TICK, 55, 80),
    (BEAT + 7 * TICK, 60, 90),
    (BEAT + 200 * TICK, 55, 0),
    (BEAT + 201 * TICK, 60, 0),
    (BEAT + 260 * TICK, 60, 120),
    (BEAT + 300 * TICK, 60, 0),
    (BEAT + 300 * TICK, 64, 70),
    (BEAT + 420 * TICK, 64, 0),
    (BEAT + 500 * TICK, 48, 0),
    (BEAT + 620 * TICK, 41, 127),
    (BEAT + 633 * TICK, 41, 0),
    (BEAT + 640 * TICK, 65, 60),
    (BEAT + 700 * TICK, 65, 0),
];
const UNTIL: u64 = BEAT + 900 * TICK;

/// Play these keys while they are recorded, and the take after that.
fn both(t: Track, keys: &[(u64, u8, u8)]) -> Result<(Vec<f32>, Vec<f32>, Rig)> {
    let mut r = Rig::new(vec![t, long()])?;
    dress(&mut r)?;
    r.late.0 = LATER - N - ahead(&r.now.session);
    r.midi.monitor = true;
    r.arm(&[0])?;
    r.toggle_record()?;
    r.turn()?;
    let from = r.heard.len() - N as usize;
    r.perform(keys, UNTIL)?;
    let live = r.heard[from..].to_vec();
    r.finish()?;
    r.arm(&[0])?;
    r.midi.monitor = false;
    let back = r.run(UNTIL)?;
    Ok((live, back, r))
}

#[test]
fn a_take_of_notes_sounds_as_it_did_when_it_was_played() -> Result<()> {
    let mut all = vec![("Saw", keys())];
    for kind in [
        instruments::Kind::Organ,
        instruments::Kind::Fm,
        instruments::Kind::Polysynth,
    ] {
        let mut t = keys();
        let seq = t.lane.sequence.as_mut().context("no notes")?;
        seq.instrument = session::Instrument::Patch;
        let mut patch = instruments::Patch::new(kind);
        if kind == instruments::Kind::Organ {
            // Its clicks are noise, drawn for each note, and its speaker turns
            // by the time of the song.
            for id in ["percussion.click", "percussion.click_off", "speaker.depth"] {
                assert!(patch.set(id, 0.), "{id}");
            }
        }
        seq.patch = Some(patch.into());
        all.push((kind.name(), t));
    }
    let mut patch = keys();
    patch.lane.modular = audio::modular::Patch::preset(0);
    all.push(("patch", patch));
    for (name, t) in all {
        let (live, back, r) = both(t, &PLAYED)?;
        assert!(loud(&live) > 0.01 && loud(&back) > 0.01, "{name} is silent");
        // On the beat where it was played on the beat.
        let notes = r.notes(0);
        let struck = PLAYED.iter().filter(|k| k.2 > 0).map(|k| (k.0, k.1));
        assert_eq!(notes, struck.collect::<Vec<_>>(), "{name}");
        assert_eq!(shift(&live, &back), Ok(LATER as usize), "{name}");
    }
    Ok(())
}
/// A plug-in as the instrument, behind which everything else is the same.
#[test]
fn a_take_through_a_plugin_sounds_as_it_did_when_it_was_played() -> Result<()> {
    let _setup = audio::plugins::tests::setup();
    let mut t = keys();
    t.lane.plugin = Some(audio::plugins::studio_tests::studio("multi"));
    let (live, back, r) = both(t, &PLAYED)?;
    assert!(loud(&live) > 0.01 && loud(&back) > 0.01);
    let struck = PLAYED.iter().filter(|k| k.2 > 0).map(|k| (k.0, k.1));
    assert_eq!(r.notes(0), struck.collect::<Vec<_>>());
    assert_eq!(shift(&live, &back), Ok(LATER as usize));
    Ok(())
}
/// Between two ticks a note moves by half of one at most, and nothing else
/// about the sound is another.
#[test]
fn notes_between_ticks_move_by_half_a_tick() -> Result<()> {
    let keys_ = [(BEAT + 17, 48, 100), (BEAT + 5_033, 48, 0)];
    let (live, back, r) = both(keys(), &keys_)?;
    let (at, _) = r.notes(0)[0];
    assert_eq!(at, BEAT);
    let first = |all: &[f32]| all.iter().position(|x| x.abs() > 1e-7).unwrap() as u64;
    let by = first(&live) - first(&back);
    assert!(ahead(&r.now.session) > 0 && by.abs_diff(LATER + 17) <= 1, "{by}");
    Ok(())
}
/// An input through the same devices.
#[test]
fn a_take_of_an_input_sounds_as_it_did_when_it_was_sung() -> Result<()> {
    let mut r = Rig::new(vec![track("Voice", 2, |_| 0.), long()])?;
    r.now.session.tracks[0].lane.clips = vec![Clip::blank()];
    r.now.session.tracks[0].lane.record.input = Input::Mono(0);
    r.now.session.tracks[0].lane.record.monitor = Monitor::On;
    dress(&mut r)?;
    // What is sung before the song would be in the devices of the one and not
    // of the other, and the compressor remembers it for long.
    r.rest = BEAT as i64;
    r.late = (LATER - N - ahead(&r.now.session), 0);
    r.arm(&[0])?;
    r.listen_toggle();
    for _ in 0..40 {
        r.stand()?;
    }
    r.toggle_record()?;
    for _ in 0..20 {
        r.turn()?;
    }
    // The input was listened to already, so the song began a moment later.
    let next = r.time(r.turns * N);
    let frame = r.play.as_ref().and_then(|p| p.clock().count_at(next));
    let from = r.heard.len() - frame.context("nothing plays")?.round() as usize;
    r.until(UNTIL)?;
    let live = r.heard[from..].to_vec();
    r.finish()?;
    r.listen_toggle();
    r.arm(&[0])?;
    r.turn()?;
    let back = r.run(UNTIL)?;
    assert!(loud(&live) > 0.05 && loud(&back) > 0.05);
    assert_eq!(shift(&live, &back), Ok(LATER as usize));
    Ok(())
}

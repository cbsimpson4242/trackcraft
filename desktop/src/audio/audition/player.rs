// SPDX-License-Identifier: GPL-3.0-or-later
//! The selected track's own instrument, played by the audio callback. It is
//! made by the interface and handed over whole. Here it frees and allocates
//! nothing.
use super::*;
use crate::audio::instruments::{Act as Do, Curve, Event as Note, Host, Lane, Program, Wave};
use session::{sequence::read_frames, Instrument, Sequence, Track};

/// Timeline frames made at once.
const CHUNK: usize = 16;

struct Down {
    channel: u8,
    key: u8,
    id: u64,
    /// Up again, but held by the pedal.
    sustained: bool,
}
pub struct Player {
    host: Host,
    /// Set when the device runs at another rate than the instruments.
    convert: Option<resample::Resampler>,
    chunk: [Frame; CHUNK],
    at: usize,
    now: u64,
    serial: u64,
    keys: Vec<Down>,
    pub(super) pedal: [bool; CHANNELS],
    /// Follows the volume of the track. None before the first frame.
    level: Option<Frame>,
}
impl Player {
    fn new(program: Program, rate: u32) -> Self {
        Self {
            host: Host::new(program),
            convert: resample::Resampler::new(RATE, rate),
            chunk: [[0.; 2]; CHUNK],
            at: CHUNK,
            now: 0,
            serial: 0,
            keys: Vec::with_capacity(KEYS),
            pedal: [false; CHANNELS],
            level: None,
        }
    }
    #[cfg(test)]
    pub fn sounding(&self) -> usize {
        self.host.sounding()
    }
    /// Take over from `next`, which leaves with what is no longer needed.
    pub(super) fn change(&mut self, next: &mut Self) {
        if !self.host.swap(&mut next.host) {
            // Other instruments cannot go on with these voices.
            self.keys.clear();
        }
    }
    pub(super) fn reset(&mut self) {
        self.host.reset();
        self.keys.clear();
        self.pedal = [false; CHANNELS];
        self.chunk = [[0.; 2]; CHUNK];
    }
    fn tell(&mut self, channel: u8, id: u64, act: Do) {
        self.host.event(&Note {
            at: self.now,
            act,
            channel,
            tag: 0,
            id,
        });
    }
    fn lift(&mut self, done: impl Fn(&Down) -> bool) {
        let mut i = 0;
        while i < self.keys.len() {
            if done(&self.keys[i]) {
                let k = self.keys.remove(i);
                self.tell(k.channel, k.id, Do::Off);
            } else {
                i += 1;
            }
        }
    }
    pub(super) fn event(&mut self, msg: LiveMidi) {
        match msg {
            On {
                channel,
                key,
                velocity: 0,
            }
            | Off { channel, key } => {
                let mine = |k: &Down| (k.channel, k.key, k.sustained) == (channel, key, false);
                let Some(i) = self.keys.iter().position(mine) else {
                    return;
                };
                if self.pedal[channel as usize % CHANNELS] {
                    self.keys[i].sustained = true;
                } else {
                    let id = self.keys[i].id;
                    self.lift(|k| k.id == id);
                }
            }
            On {
                channel,
                key,
                velocity,
            } => {
                if self.keys.len() == KEYS {
                    let oldest = self.keys[0].id;
                    self.lift(|k| k.id == oldest);
                }
                self.serial += 1;
                let id = self.serial;
                self.keys.push(Down {
                    channel,
                    key,
                    id,
                    sustained: false,
                });
                let act = Do::On {
                    key,
                    velocity,
                    time: self.now,
                    curves: crate::audio::instruments::still(),
                };
                self.tell(channel, id, act);
            }
            Bend { channel, value } => {
                let act = Do::Channel(Lane::Pitch, value as f32 / 8192.);
                self.tell(channel, 0, act);
            }
            Pressure {
                channel,
                key: None,
                value,
            } => {
                let act = Do::Channel(Lane::Pressure, value as f32 / 127.);
                self.tell(channel, 0, act);
            }
            Pressure {
                channel,
                key: Some(key),
                value,
            } => {
                let curve = Curve {
                    from: 0.,
                    to: value as f32 / 127.,
                    frames: 240,
                    path: None,
                };
                for i in 0..self.keys.len() {
                    let k = &self.keys[i];
                    if (k.channel, k.key) == (channel, key) {
                        let id = k.id;
                        self.tell(channel, id, Do::Shape(Lane::Pressure, curve));
                    }
                }
            }
            Express {
                channel,
                key,
                lane,
                value,
            } => {
                let curve = Curve::flat(lane.plain(value as f32));
                for i in 0..self.keys.len() {
                    let k = &self.keys[i];
                    if (k.channel, k.key) == (channel, key) {
                        let id = k.id;
                        self.tell(channel, id, Do::Shape(lane, curve));
                    }
                }
            }
            Control {
                channel,
                control: 64,
                value,
            } => {
                self.pedal[channel as usize % CHANNELS] = value >= 64;
                if value < 64 {
                    self.lift(|k| k.sustained && k.channel == channel);
                }
            }
            // Brightness, as the keyboards with a third dimension send it.
            Control {
                channel,
                control: 74,
                value,
            } => {
                let act = Do::Channel(Lane::Timbre, (value as f32 - 64.) / 63.);
                self.tell(channel, 0, act);
            }
            Control {
                channel,
                control: 120 | 123,
                ..
            } => self.lift(|k| k.channel == channel),
            _ => {}
        }
    }
    fn timeline(&mut self) -> Frame {
        if self.at == CHUNK {
            self.chunk = [[0.; 2]; CHUNK];
            self.host.render(&mut self.chunk, None);
            self.host.program.finish(&mut self.chunk);
            (self.at, self.now) = (0, self.now + CHUNK as u64);
        }
        self.at += 1;
        self.chunk[self.at - 1]
    }
    /// The next device frame. `level` is where the volume should go.
    pub(super) fn frame(&mut self, level: Frame) -> Frame {
        let x = match &mut self.convert {
            None => self.timeline(),
            Some(_) => loop {
                if let Some(x) = self.convert.as_mut().and_then(|c| c.pull()) {
                    break x;
                }
                let x = self.timeline();
                if let Some(c) = &mut self.convert {
                    c.push(x);
                }
            },
        };
        let now = self.level.get_or_insert(level);
        for (now, to) in now.iter_mut().zip(level) {
            *now += (to - *now) * 0.002;
        }
        [x[0] * now[0], x[1] * now[1]]
    }
}

/// What a preview of a track depends on.
#[derive(Clone, PartialEq)]
pub(super) struct Voicing {
    /// Without notes and effects.
    seq: Sequence,
    voice: session::Voice,
    /// Where the samples are. Each file is only written once.
    files: Vec<PathBuf>,
}
impl Voicing {
    /// None if only the mixing engine can play this track: audio tracks have
    /// no instrument, and plug-ins and modular patches keep state there.
    pub fn of(t: &Track) -> Option<Self> {
        let lane = &t.lane;
        let hosted = lane
            .plugin
            .as_ref()
            .is_some_and(plugins::Plugin::instrument);
        if (hosted && !lane.bypass) || lane.modular.active() {
            return None;
        }
        let seq = match &lane.sequence {
            // Cloning thousands of notes many times a second would add up.
            Some(s) if !lane.has_appended_audio && lane.effect_print.is_none() => Sequence {
                osc_mix: s.osc_mix,
                osc_interval: s.osc_interval,
                fm: s.fm,
                instrument: s.instrument,
                attack: s.attack,
                release: s.release,
                sample: s.sample,
                seed: s.seed,
                patch: s.patch.clone(),
                ..Sequence::new(s.bpm, s.bars)
            },
            _ => {
                let mut s = t.sequence().ok()?;
                s.notes.clear();
                s
            }
        };
        let mut files: Vec<_> = t.bank.iter().map(|m| m.path.clone()).collect();
        if seq.instrument == Instrument::Sampler {
            files.push(t.media.path.clone());
        }
        Some(Self {
            seq,
            voice: lane.voice,
            files,
        })
    }
    pub fn player(&self, t: &Track, rate: u32) -> Result<Player> {
        let seq = &self.seq;
        let program = match seq.patch.as_deref() {
            Some(patch) => {
                let waves = t.bank.iter().map(|m| m.live()).collect::<Result<_>>()?;
                Program::new(patch, waves, seq.seed, seq.bpm)?
            }
            None => {
                let source = match seq.sample {
                    Some(s) if seq.instrument == Instrument::Sampler => {
                        read_frames(&t.media.path, seq.frames(), s.len)?
                    }
                    _ => vec![],
                };
                Program::classic(seq, self.voice, Wave::Memory(source.into()))
            }
        };
        Ok(Player::new(program, rate))
    }
}

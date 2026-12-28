// SPDX-License-Identifier: GPL-3.0-or-later
//! The selected track's own instrument, played by the audio callback. It is
//! made by the interface and handed over whole. Here it frees and allocates
//! nothing.
use super::*;
use crate::audio::{
    automation::Param,
    instruments::{Act as Do, Curve, Event as Note, Host, Lane, Program, Wave},
    modulation::{
        run::{Engine, Tap},
        voices::Guide,
        Kind as Mover, Modulators,
    },
    notes::Touch,
};
use session::{sequence::read_frames, Instrument, Sequence, Track};

/// The knobs of the project, 0 to 1, as bits.
pub(super) type Knobs = Arc<[AtomicU32; crate::audio::modulation::kinds::KNOBS]>;
/// Timeline frames made at once.
const CHUNK: usize = 16;

struct Down {
    channel: u8,
    key: u8,
    id: u64,
    /// Up again, but held by the pedal.
    sustained: bool,
}
/// The track's modulators, as far as they move its instrument. The song stands
/// still, so what follows it runs on from its beginning.
struct Movers {
    engine: Box<Engine>,
    section: session::Section,
    /// What it was made from, to tell whether another one goes on with it.
    source: Modulators,
    events: Vec<(u16, u8, u8)>,
    touches: Vec<Touch>,
    /// Those that listen to a keyboard: a controller, bend or pressure, its
    /// number, the channel or any, and the setting that follows.
    wheels: Vec<(u8, u8, u8, Param)>,
    knobs: Knobs,
}
impl Movers {
    /// Modulation is worked out this far ahead of the voices.
    const AHEAD: u64 = CHUNK as u64;
    const MOST: usize = 256;
    fn new(t: &Track, bpm: Bpm, program: &Program, knobs: Knobs) -> Option<(Self, Box<Guide>)> {
        let mut lane = t.lane.clone();
        // Neither notes nor clips have anything to do with it.
        if let Some(seq) = &mut lane.sequence {
            seq.notes.clear();
        }
        let source = lane.modulation.clone();
        let t = Track { lane, ..t.clone() };
        let s = Session {
            bpm,
            tracks: vec![t],
            ..Session::default()
        };
        let mut engine = Engine::alone(&s)?;
        let section = s.sections()[0];
        engine.run((0, Self::AHEAD), 0, &section, (&[], &[]), false);
        let guide = Guide::new(&engine.voices()?, program, -(Self::AHEAD as i64))?;
        let wheels = source.list.iter().filter(|m| m.kind == Mover::Midi);
        let wheels = wheels.map(|m| {
            let [from, number, channel] = [0, 1, 2].map(|i| m.param(i) as u8);
            (from, number, channel, m.address(3))
        });
        let movers = Self {
            knobs,
            wheels: wheels.collect(),
            engine,
            section,
            source,
            events: Vec::with_capacity(Self::MOST),
            touches: Vec::with_capacity(Self::MOST),
        };
        Some((movers, guide))
    }
    fn expect(&mut self, key: u8, speed: u8) {
        self.engine.lifting(key, speed);
    }
    /// A key goes down now, on the voices' clock.
    fn strike(&mut self, key: u8, velocity: u8, channel: u8, now: u64) {
        if velocity > 0 {
            self.engine.meet(key, channel, now + Self::AHEAD);
        }
        self.note(key, velocity);
    }
    fn note(&mut self, key: u8, velocity: u8) {
        if velocity == 0 {
            self.engine.part(key);
        }
        if self.events.len() < Self::MOST {
            self.events.push((0, key, velocity));
        }
    }
    fn touch(&mut self, key: u8, lane: Lane, value: f32) {
        if self.touches.len() < Self::MOST {
            let at = 0;
            self.touches.push(Touch {
                at,
                key,
                lane,
                value,
            });
        }
    }
    /// Something with a position was moved, 0 to 1.
    fn wheel(&mut self, from: u8, number: u8, channel: u8, value: f32) {
        for (f, n, c, param) in &self.wheels {
            if *f == from && (from != 0 || *n == number) && (*c == 0 || *c == channel + 1) {
                self.engine.tweak(param, value);
            }
        }
    }
    /// Go on at another tempo from `now` on.
    fn pace(&mut self, bpm: Bpm, now: u64) {
        let frame = now + Self::AHEAD;
        let beats = self.section.beat_at(frame as f64);
        self.section = session::Section {
            beats,
            lead: beats,
            frame,
            exact: frame as f64,
            bpm,
            to: bpm,
            ..self.section
        };
    }
    /// Work out the next frames, from `now` on the voices' clock.
    fn run(&mut self, now: u64) {
        let knobs = &self.knobs;
        self.engine.knobs(&mut |l| {
            if let Param::Global(k) = l.param {
                let v = knobs.get(k as usize).map_or(0, |x| x.load(Relaxed));
                l.move_rest(f32::from_bits(v));
            }
        });
        let from = now + Self::AHEAD;
        let notes = (&self.events[..], &self.touches[..]);
        let span = (from, from + CHUNK as u64);
        self.engine.run(span, 0, &self.section, notes, false);
        self.events.clear();
        self.touches.clear();
    }
}
pub struct Player {
    host: Host,
    movers: Option<Movers>,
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
    /// The tempo of the song where it is, and the one that this goes at.
    tempo: Tempo,
    bpm: Option<Bpm>,
    /// Knows the key of the project where the song is.
    board: Option<Arc<Board>>,
}
impl Player {
    fn new(program: Program, rate: u32) -> Self {
        Self {
            host: Host::new(program),
            movers: None,
            convert: resample::Resampler::new(RATE, rate),
            chunk: [[0.; 2]; CHUNK],
            at: CHUNK,
            now: 0,
            serial: 0,
            keys: Vec::with_capacity(KEYS),
            pedal: [false; CHANNELS],
            level: None,
            tempo: Default::default(),
            bpm: None,
            board: None,
        }
    }
    pub(super) fn listen(&mut self, board: Arc<Board>) {
        self.board = Some(board);
    }
    #[cfg(test)]
    pub fn sounding(&self) -> usize {
        self.host.sounding()
    }
    /// Take over from `next`, which leaves with what is no longer needed.
    pub(super) fn change(&mut self, next: &mut Self) {
        let moved = match (&self.movers, &next.movers) {
            (None, None) => false,
            (Some(a), Some(b)) => a.source != b.source,
            _ => true,
        };
        if moved {
            // Voices cannot be handed from one set of modulators to another.
            std::mem::swap(&mut self.host, &mut next.host);
            std::mem::swap(&mut self.movers, &mut next.movers);
            std::mem::swap(&mut self.bpm, &mut next.bpm);
            (self.now, self.at) = (0, CHUNK);
            self.keys.clear();
            return;
        }
        // The other program is at the tempo of its sequence.
        self.bpm = None;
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
        self.host.place(self.now);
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
                if let Some(m) = &mut self.movers {
                    m.note(k.key, 0);
                }
                self.tell(k.channel, k.id, Do::Off);
            } else {
                i += 1;
            }
        }
    }
    /// Let modulators know of wheels, and of fingers on keys that are down.
    fn moved(&mut self, msg: LiveMidi) {
        let Some(m) = &mut self.movers else { return };
        let mut each = |channel: u8, only: Option<u8>, lane: Lane, value: f32| {
            for k in &self.keys {
                if k.channel == channel && only.is_none_or(|key| key == k.key) {
                    m.touch(k.key, lane, value);
                }
            }
        };
        match msg {
            Pressure {
                channel,
                key,
                value,
            } => {
                let v = value.min(127) as f32 / 127.;
                each(channel, key, Lane::Pressure, v);
                if key.is_none() {
                    m.wheel(2, 0, channel, v);
                }
            }
            Express {
                channel,
                key,
                lane,
                value,
            } => each(channel, Some(key), lane, lane.plain(value as f32)),
            Control {
                channel,
                control,
                value,
            } => {
                if control == 74 {
                    let v = (value as f32 - 64.) / 63.;
                    each(channel, None, Lane::Timbre, v);
                }
                m.wheel(0, control, channel, value.min(127) as f32 / 127.);
            }
            Bend { channel, value } => {
                let v = value as f32 / 8192.;
                m.wheel(1, 0, channel, (v.clamp(-1., 1.) + 1.) / 2.);
            }
            _ => {}
        }
    }
    pub(super) fn event(&mut self, msg: LiveMidi) {
        self.moved(msg);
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
                if let Some(m) = &mut self.movers {
                    m.strike(key, velocity, channel, self.now);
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
            Lift {
                channel,
                key,
                velocity,
            } => {
                let mine = |k: &Down| (k.channel, k.key, k.sustained) == (channel, key, false);
                let Some(i) = self.keys.iter().position(mine) else {
                    return;
                };
                if let Some(m) = &mut self.movers {
                    m.expect(key, velocity);
                }
                let id = self.keys[i].id;
                self.tell(channel, id, Do::Expect(velocity as f32 / 127.));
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
            if let Some(bpm) = told(&self.tempo).filter(|b| self.bpm != Some(*b)) {
                self.bpm = Some(bpm);
                self.host.program.paced(bpm.f32());
                if let Some(m) = &mut self.movers {
                    m.pace(bpm, self.now);
                }
            }
            if let Some(m) = &mut self.movers {
                m.run(self.now);
                self.host.place(self.now);
            }
            if let Some(board) = &self.board {
                self.host.program.tune(board.key());
            }
            self.host.render(&mut self.chunk, None);
            self.host.program.finish(&mut self.chunk);
            if let Some(m) = &self.movers {
                m.engine.hear(Tap::Played, self.chunk.as_flattened());
            }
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
    modulation: Modulators,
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
            modulation: lane.modulation.clone(),
        })
    }
    pub fn player(&self, t: &Track, rate: u32, (knobs, tempo): (Knobs, Tempo)) -> Result<Player> {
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
        let movers = match self.modulation.list.is_empty() {
            true => None,
            false => Movers::new(t, seq.bpm, &program, knobs),
        };
        let mut player = Player::new(program, rate);
        player.tempo = tempo;
        if let Some((movers, guide)) = movers {
            player.host = player.host.guided(Some(guide));
            player.movers = Some(movers);
        }
        Ok(player)
    }
}

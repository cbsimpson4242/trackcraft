// SPDX-License-Identifier: GPL-3.0-or-later
//! Low latency MIDI monitor. This separate cue never enters a take or export.
//! It plays the selected track's built-in instrument. Tracks with a hosted
//! plug-in or a modular patch, and tracks without notes, get a plain tone,
//! because only the mixing engine can run those.
use super::*;
use crate::audio::exact::Exact;
use session::{
    notefx::{Act, Board, Chain, Engine, Event, Shade, Time, PPQ_TIME},
    LiveMidi::{self, *},
    CHANNELS,
};
mod player;
#[cfg(test)]
mod player_tests;
use player::{Player, Voicing};
#[derive(Default, Clone, Copy)]
struct Voice {
    ch: u8,
    key: u8,
    velocity: f32,
    pressure: f32,
    phase: f32,
    gain: f32,
    inc: f32,
    held: bool,
    released: bool,
}
impl Voice {
    fn tune(&mut self, bend: i16, rate: f32) {
        self.inc = 440. / rate * 2f32.xpowf((self.key as f32 - 69. + bend as f32 / 4096.) / 12.);
    }
}
/// Synthesized at the device's own rate, so a key is heard without the delay
/// that converting it would add.
struct Bank {
    rate: f32,
    /// Smoothing per device frame while a key rises and after its release.
    rise: f32,
    fall: f32,
    voices: [Voice; 32],
    count: usize,
    pedal: [bool; CHANNELS],
    bend: [i16; CHANNELS],
    player: Option<Box<Player>>,
}
impl Bank {
    fn new(rate: u32) -> Self {
        // Tuned for each frame at the rate of files. Keep the same time at any
        // rate that a device may have.
        const OWN: Rate = Rate::FILE;
        let pole = |x: f32| {
            if rate == OWN.hz() {
                x
            } else {
                -(f32::xln_1p(-x) * OWN.f32() / rate as f32).xexp_m1()
            }
        };
        Self {
            rate: rate as f32,
            rise: pole(0.012),
            fall: pole(0.004),
            voices: Default::default(),
            count: 0,
            pedal: [false; CHANNELS],
            bend: [0; CHANNELS],
            player: None,
        }
    }
    fn event(&mut self, msg: LiveMidi) {
        match msg {
            On {
                channel,
                key,
                velocity: 0,
            }
            | Off { channel, key } => {
                if let Some(v) = self.voices[..self.count]
                    .iter_mut()
                    .find(|v| v.ch == channel && v.key == key && v.held)
                {
                    v.held = false;
                    v.released = !self.pedal[channel as usize % CHANNELS];
                }
            }
            On {
                channel,
                key,
                velocity,
            } => {
                if self.count == self.voices.len() {
                    self.voices.rotate_left(1);
                    self.count -= 1;
                }
                let mut v = Voice {
                    ch: channel,
                    key,
                    velocity: velocity as f32 / 127.,
                    held: true,
                    ..Voice::default()
                };
                v.tune(self.bend[channel as usize % CHANNELS], self.rate);
                self.voices[self.count] = v;
                self.count += 1;
            }
            _ => {
                if let Bend { channel, value } = msg {
                    self.bend[channel as usize % CHANNELS] = value;
                }
                if let Control {
                    channel,
                    control: 64,
                    value,
                } = msg
                {
                    self.pedal[channel as usize % CHANNELS] = value >= 64;
                }
                for v in &mut self.voices[..self.count] {
                    match msg {
                        Bend { channel, value } if v.ch == channel => v.tune(value, self.rate),
                        Pressure {
                            channel,
                            key,
                            value,
                        } if v.ch == channel && key.is_none_or(|k| v.key == k) => {
                            v.pressure = value as f32 / 127.
                        }
                        Express {
                            channel,
                            key,
                            lane,
                            value,
                        } if v.ch == channel && v.key == key => match lane {
                            instruments::Lane::Pitch => {
                                let key = key as f32 - 69. + value as f32 / 100.;
                                v.inc = 440. / self.rate * 2f32.xpowf(key / 12.);
                            }
                            instruments::Lane::Pressure => v.pressure = value as f32 / 1000.,
                            _ => {}
                        },
                        Control {
                            channel,
                            control: 64,
                            value,
                        } if v.ch == channel && value < 64 && !v.held => v.released = true,
                        Control {
                            channel,
                            control: 120 | 123,
                            ..
                        } if v.ch == channel => {
                            v.released = true;
                            v.held = false;
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    fn sample(&mut self) -> f32 {
        let mut sum = 0.;
        let mut i = 0;
        while i < self.count {
            let v = &mut self.voices[i];
            let target = if v.released {
                0.
            } else {
                v.velocity * (1. + v.pressure)
            };
            v.gain += (target - v.gain) * if v.released { self.fall } else { self.rise };
            sum += (v.phase * std::f32::consts::TAU).xsin() * v.gain;
            v.phase = (v.phase + v.inc).fract();
            if v.released && v.gain < 1e-5 {
                self.count -= 1;
                self.voices[i..=self.count].rotate_left(1);
            } else {
                i += 1;
            }
        }
        (sum * 0.085).clamp(-0.5, 0.5)
    }
}
/// Device frames between two looks at the note effects.
const STRIDE: u32 = 16;
/// Keys that can be down at once.
const KEYS: usize = 256;
/// Notes the effects can keep sounding. The voices above hold fewer.
const SOUNDING: usize = 1024;

struct Key {
    channel: u8,
    key: u8,
    velocity: u8,
    id: u64,
    since: Time,
    /// Up again, but held by the pedal.
    sustained: bool,
}
/// A note that the effects have started.
struct Sounding {
    id: u64,
    channel: u8,
    key: u8,
    since: Time,
    shade: Shade,
    /// Cents that the effects ask for now, and those that a finger does.
    cents: i16,
    bent: i16,
}
/// Tempo of the song where it is, in millionths. Zero until it is told.
type Tempo = Arc<AtomicU32>;
fn told(tempo: &Tempo) -> Option<Bpm> {
    let micros = tempo.load(Relaxed);
    (micros > 0).then(|| Bpm::of_micros(micros))
}
/// The selected track's note effects, between the keys and the voices. Built
/// by the interface and run by the audio callback, where it frees and
/// allocates nothing.
struct Effects {
    chain: Chain,
    engine: Engine,
    /// Engine time in one device frame, for the frames since a place.
    pace: f64,
    from: f64,
    frames: u64,
    rate: u32,
    bpm: Bpm,
    /// The tempo of the song where it is.
    tempo: Tempo,
    now: Time,
    serial: u64,
    keys: Vec<Key>,
    pedal: [bool; CHANNELS],
    input: Vec<Event>,
    sounding: Vec<Sounding>,
}
impl Effects {
    fn new(chain: &Chain, seed: u64, tempo: Tempo, rate: u32, board: Arc<Board>) -> Self {
        let bpm = told(&tempo).unwrap_or(Bpm::whole(120));
        let mut engine = Engine::live(chain, seed, bpm, Rate::FILE);
        engine.listen(board);
        Self {
            chain: chain.clone(),
            engine,
            pace: Self::pace(bpm, rate),
            from: 0.,
            frames: 0,
            rate,
            bpm,
            tempo,
            now: 0,
            serial: 0,
            keys: Vec::with_capacity(KEYS),
            pedal: [false; CHANNELS],
            input: Vec::with_capacity(KEYS * 8),
            sounding: Vec::with_capacity(SOUNDING),
        }
    }
    fn pace(bpm: Bpm, rate: u32) -> f64 {
        bpm.f64() / 60. * PPQ_TIME as f64 / rate as f64
    }
    fn reset(&mut self) {
        self.keys.clear();
        self.input.clear();
        self.sounding.clear();
        self.pedal = [false; CHANNELS];
        self.engine.reset();
    }
    fn push(&mut self, e: Event) {
        if self.input.len() < self.input.capacity() {
            self.input.push(e);
        }
    }
    fn lift(&mut self, done: impl Fn(&Key) -> bool) {
        let mut i = 0;
        while i < self.keys.len() {
            if done(&self.keys[i]) {
                let k = self.keys.remove(i);
                // A tap shorter than one look still has to start first.
                self.push(Event::off(self.now.max(k.since + 1), k.id));
            } else {
                i += 1;
            }
        }
    }
    /// Take what belongs to notes. Anything else goes on to the voices.
    fn take(&mut self, msg: LiveMidi) -> Option<LiveMidi> {
        match msg {
            On {
                channel,
                key,
                velocity: 0,
            }
            | Off { channel, key } => {
                let mine = |k: &Key| (k.channel, k.key, k.sustained) == (channel, key, false);
                let Some(i) = self.keys.iter().position(mine) else {
                    return Some(msg);
                };
                if self.pedal[channel as usize % CHANNELS] {
                    self.keys[i].sustained = true;
                } else {
                    let id = self.keys[i].id;
                    self.lift(|k| k.id == id);
                }
                None
            }
            On {
                channel,
                key,
                velocity,
            } => {
                self.lift(|k| (k.channel, k.key) == (channel, key));
                if self.keys.len() < KEYS && self.input.len() + KEYS < self.input.capacity() {
                    self.serial += 1;
                    self.keys.push(Key {
                        channel,
                        key,
                        velocity,
                        id: self.serial,
                        since: self.now,
                        sustained: false,
                    });
                    self.push(Event {
                        channel,
                        ..Event::on(self.now, self.serial, key, velocity, 0)
                    });
                }
                None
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
                None
            }
            Control {
                control: 120 | 123, ..
            } => {
                self.keys.clear();
                self.input.clear();
                self.engine.reset();
                Some(msg)
            }
            // Where a finger bends a note that is tuned as well, both add up.
            Express {
                channel,
                key,
                lane: lane @ instruments::Lane::Pitch,
                value,
            } => {
                let mine = |s: &&mut Sounding| (s.channel, s.key) == (channel, key);
                let mut sum = value;
                for s in self.sounding.iter_mut().filter(mine) {
                    s.bent = value;
                    sum = value.saturating_add(s.cents);
                }
                Some(Express {
                    channel,
                    key,
                    lane,
                    value: sum,
                })
            }
            Control {
                channel,
                control,
                value,
            } => {
                // Patches among the effects may listen, too.
                if self.engine.hears() {
                    self.push(Event::control(self.now, channel, control, value));
                }
                Some(msg)
            }
            _ => Some(msg),
        }
    }
    /// Play the next `frames` device frames.
    fn run(&mut self, frames: u32, mut sink: impl FnMut(LiveMidi)) {
        if let Some(bpm) = told(&self.tempo).filter(|b| *b != self.bpm) {
            // What is under way goes on from here at the new tempo.
            self.from += self.frames as f64 * self.pace;
            (self.frames, self.bpm) = (0, bpm);
            self.pace = Self::pace(bpm, self.rate);
            self.engine.pace(bpm);
        }
        self.frames += u64::from(frames);
        let until = ((self.from + self.frames as f64 * self.pace) as Time).max(self.now + 1);
        self.input.sort_unstable();
        let n = self.input.partition_point(|e| e.at < until);
        for e in self.engine.run(&self.input[..n], until) {
            match e.act {
                Act::On if self.sounding.len() < SOUNDING => {
                    let (channel, key, shade) = (e.channel, e.key, e.shade);
                    let cents = shade.at(0.).round() as i16;
                    // A patch may start a note with an expression of its own.
                    let own = instruments::Lane::ALL.map(|l| l.fit(e.expression.at(l, 1.)));
                    self.sounding.push(Sounding {
                        id: e.id,
                        channel,
                        key,
                        since: e.at,
                        shade,
                        cents,
                        bent: own[0],
                    });
                    sink(On {
                        channel,
                        key,
                        velocity: e.velocity,
                    });
                    for (lane, value) in instruments::Lane::ALL.into_iter().zip(own) {
                        let value = shade.join((lane, value), 0);
                        if value != lane.rest() {
                            sink(Express {
                                channel,
                                key,
                                lane,
                                value,
                            });
                        }
                    }
                }
                Act::Off => {
                    if let Some(i) = self.sounding.iter().position(|s| s.id == e.id) {
                        let Sounding { channel, key, .. } = self.sounding.remove(i);
                        sink(Off { channel, key });
                    }
                }
                Act::Control => sink(Control {
                    channel: e.channel,
                    control: e.key,
                    value: e.velocity,
                }),
                Act::Shape => {
                    let mine = self.sounding.iter_mut().find(|s| s.id == e.id);
                    if let (Some(s), Some((lane, value))) = (mine, e.moved()) {
                        if lane == instruments::Lane::Pitch {
                            s.bent = value;
                        }
                        sink(Express {
                            channel: s.channel,
                            key: s.key,
                            lane,
                            value: s.shade.join((lane, value), e.at - s.since),
                        });
                    }
                }
                _ => {}
            }
        }
        for s in self.sounding.iter_mut().filter(|s| s.shade.from != 0) {
            let cents = s.shade.at((until - s.since) as f64).round() as i16;
            if cents != s.cents {
                s.cents = cents;
                sink(Express {
                    channel: s.channel,
                    key: s.key,
                    lane: instruments::Lane::Pitch,
                    value: cents.saturating_add(s.bent),
                });
            }
        }
        self.input.drain(..n);
        self.now = until;
    }
}

pub struct Cue {
    /// Messages, and whether they pass through the note effects.
    tx: Producer<(LiveMidi, bool)>,
    rate: u32,
    /// The rate that instruments are played at, that of the engine.
    own: Rate,
    chain: Producer<Option<Box<Effects>>>,
    /// Effects the callback no longer uses, freed here.
    used: Consumer<Option<Box<Effects>>>,
    current: (Chain, u64),
    tempo: Tempo,
    /// What the effects are told about the song.
    pub board: Arc<Board>,
    /// Instruments for the callback, and those it is done with.
    player: Producer<Option<Box<Player>>>,
    spent: Consumer<Option<Box<Player>>>,
    voicing: Option<Voicing>,
    level: Arc<[AtomicU32; 2]>,
    /// The knobs of the project, for modulators that read them.
    knobs: player::Knobs,
    reset: Arc<AtomicBool>,
    stream: Option<Stream>,
    /// Its place on a shared device, with what the callbacks tell.
    plug: Option<(io::rig::Plug, Arc<Stats>)>,
    failed: Arc<AtomicBool>,
}
pub(crate) struct Reader {
    players: Consumer<Option<Box<Player>>>,
    spent: Producer<Option<Box<Player>>>,
    level: Arc<[AtomicU32; 2]>,
    volume: Frame,
    rx: Consumer<(LiveMidi, bool)>,
    chain: Consumer<Option<Box<Effects>>>,
    used: Producer<Option<Box<Effects>>>,
    effects: Option<Box<Effects>>,
    wait: u32,
    reset: Arc<AtomicBool>,
    bank: Bank,
}
/// What sounds: the track's instrument, or the plain voices without one.
impl Bank {
    fn play(&mut self, msg: LiveMidi) {
        match &mut self.player {
            Some(p) => p.event(msg),
            None => self.event(msg),
        }
    }
    fn pedals(&self) -> [bool; CHANNELS] {
        self.player.as_ref().map_or(self.pedal, |p| p.pedal)
    }
}
impl Reader {
    /// Exchange the instrument. Sounding notes go on if it is only a setting
    /// that has changed.
    fn instrument(&mut self) {
        while self.spent.slots() > 0 {
            let Ok(mut next) = self.players.pop() else {
                return;
            };
            match (&mut self.bank.player, &mut next) {
                (Some(old), Some(new)) => old.change(new),
                (old, new) => {
                    let pedal = old.as_ref().map_or(self.bank.pedal, |p| p.pedal);
                    std::mem::swap(old, new);
                    match old {
                        Some(p) => p.pedal = pedal,
                        None => self.bank.pedal = pedal,
                    }
                    self.bank.count = 0;
                }
            }
            let _ = self.spent.push(next);
        }
    }
    /// Exchange the effects. Keys that are down go on under the new ones.
    fn change(&mut self) {
        while self.used.slots() > 0 {
            let Ok(mut next) = self.chain.pop() else {
                return;
            };
            let bank = &mut self.bank;
            let pedal = |channel, down: bool| Control {
                channel,
                control: 64,
                value: if down { 127 } else { 0 },
            };
            if let Some(old) = &mut self.effects {
                for Sounding { channel, key, .. } in old.sounding.drain(..) {
                    bank.play(Off { channel, key });
                }
                for (channel, down) in (0..).zip(old.pedal) {
                    match &mut next {
                        Some(next) => next.pedal[channel as usize] = down,
                        None => bank.play(pedal(channel, down)),
                    }
                }
                for k in &old.keys {
                    let (channel, key) = (k.channel, k.key);
                    let on = On {
                        channel,
                        key,
                        velocity: k.velocity,
                    };
                    let up = k.sustained.then_some(Off { channel, key });
                    for msg in [Some(on), up].into_iter().flatten() {
                        match &mut next {
                            Some(next) => drop(next.take(msg)),
                            None => bank.play(msg),
                        }
                    }
                }
            } else if let Some(next) = &mut next {
                // The effects hold sustained keys from here on.
                next.pedal = bank.pedals();
                for channel in 0..CHANNELS as u8 {
                    bank.play(pedal(channel, false));
                }
            }
            std::mem::swap(&mut self.effects, &mut next);
            let _ = self.used.push(next);
            self.wait = 0;
        }
    }
    pub(super) fn drain(&mut self) {
        self.instrument();
        self.change();
        self.volume = [0, 1].map(|i| f32::from_bits(self.level[i].load(Relaxed)));
        let n = self.rx.slots();
        if self.reset.swap(false, Relaxed) {
            for _ in 0..n {
                let _ = self.rx.pop();
            }
            let mut player = self.bank.player.take();
            if let Some(p) = &mut player {
                p.reset();
            }
            self.bank = Bank::new(self.bank.rate as u32);
            self.bank.player = player;
            if let Some(fx) = &mut self.effects {
                fx.reset();
            }
            return;
        }
        for _ in 0..n {
            if let Ok((msg, through)) = self.rx.pop() {
                let msg = match &mut self.effects {
                    Some(fx) if through => fx.take(msg),
                    _ => Some(msg),
                };
                if let Some(msg) = msg {
                    self.bank.play(msg);
                }
            }
        }
    }
    #[cfg(test)]
    pub(super) fn sample(&mut self) -> f32 {
        self.frame()[0]
    }
    pub(super) fn frame(&mut self) -> Frame {
        if let Some(fx) = &mut self.effects {
            if self.wait == 0 {
                fx.run(STRIDE, |msg| self.bank.play(msg));
                self.wait = STRIDE;
            }
            self.wait -= 1;
        }
        match &mut self.bank.player {
            Some(p) => p.frame(self.volume),
            None => [self.bank.sample(); 2],
        }
    }
}
impl Cue {
    /// `rate` is the output device's, and `own` that of the engine.
    pub(crate) fn pair(rate: u32, own: Rate) -> (Self, Reader) {
        let (tx, rx) = RingBuffer::new(512);
        let reset = Arc::new(AtomicBool::new(false));
        let (chain, chains) = RingBuffer::new(4);
        let (used, freed) = RingBuffer::new(8);
        let (player, players) = RingBuffer::new(4);
        let (spent, gone) = RingBuffer::new(8);
        let level = Arc::new([1f32, 1.].map(|x| AtomicU32::new(x.to_bits())));
        (
            Self {
                tx,
                rate,
                own,
                chain,
                used: freed,
                current: Default::default(),
                tempo: Default::default(),
                board: Default::default(),
                player,
                spent: gone,
                voicing: None,
                knobs: Default::default(),
                level: level.clone(),
                reset: reset.clone(),
                stream: None,
                plug: None,
                failed: Default::default(),
            },
            Reader {
                players,
                spent,
                level,
                volume: [1.; 2],
                rx,
                chain: chains,
                used,
                effects: None,
                wait: 0,
                reset,
                bank: Bank::new(rate),
            },
        )
    }
    /// Set the note effects that `play` goes through, if they have changed.
    /// Another tempo only makes everything go on faster or slower.
    #[allow(dead_code)] // Classic has no note effects.
    pub fn effects(&mut self, chain: &Chain, seed: u64, bpm: impl Into<Bpm>) {
        self.tempo.store(bpm.into().micros() as u32, Relaxed);
        while self.used.pop().is_ok() {}
        let same = (&self.current.0, self.current.1) == (chain, seed);
        let off = |c: &Chain| !c.active();
        if same || self.chain.is_full() || (off(chain) && off(&self.current.0)) {
            return;
        }
        let next = chain.active().then(|| {
            Box::new(Effects::new(
                chain,
                seed,
                self.tempo.clone(),
                self.rate,
                self.board.clone(),
            ))
        });
        if self.chain.push(next).is_ok() {
            self.current = (chain.clone(), seed);
        }
    }
    /// Play a track's own instrument from here on, at its place in the mix.
    /// Returns false if it has none that can, and the plain tone is heard.
    #[allow(dead_code)] // Classic only has the tone.
    pub fn voice(&mut self, t: Option<&session::Track>, master: f32) -> Result<bool> {
        while self.spent.pop().is_ok() {}
        if let Some(lane) = t.map(|t| &t.lane) {
            let (gain, pan) = (lane.volume as f32 * master, lane.pan as f32);
            let sides = [gain * (1. - pan.max(0.)), gain * (1. + pan.min(0.))];
            for (x, to) in self.level.iter().zip(sides) {
                x.store(to.to_bits(), Relaxed);
            }
        }
        let next = t.and_then(Voicing::of);
        if next != self.voicing && !self.player.is_full() {
            let player = match (&next, t) {
                (Some(v), Some(t)) => {
                    let shared = (self.knobs.clone(), self.tempo.clone());
                    Some(Box::new(v.player(t, (self.rate, self.own), shared, &self.board)?))
                }
                _ => None,
            };
            if self.player.push(player).is_ok() {
                self.voicing = next;
            }
        }
        Ok(self.voicing.is_some())
    }
    /// Where the knobs of the project are.
    #[allow(dead_code)]
    pub fn turn(&self, globals: &session::globals::Globals) {
        for (i, knob) in self.knobs.iter().enumerate() {
            knob.store(globals.value(i).to_bits(), Relaxed);
        }
    }
    /// Hear a message as the selected track's instrument would get it.
    #[allow(dead_code)]
    pub fn play(&mut self, event: LiveMidi) -> Result<()> {
        self.push(event, true)
    }
    pub fn send(&mut self, event: LiveMidi) -> Result<()> {
        self.push(event, false)
    }
    fn push(&mut self, event: LiveMidi, through: bool) -> Result<()> {
        if self.tx.push((event, through)).is_err() {
            self.silence();
            bail!("Monitor overloaded. Keys reset");
        }
        Ok(())
    }
    pub fn silence(&self) {
        self.reset.store(true, Relaxed);
    }
    pub fn failed(&self) -> bool {
        let lost = |p: &(io::rig::Plug, Arc<Stats>)| p.1.failed.load(Relaxed);
        self.failed.load(Relaxed) || self.plug.as_ref().is_some_and(lost)
    }
    /// Play on a shared device, where its cue is heard.
    #[allow(dead_code)] // Classic opens a stream of its own.
    pub fn through(rig: &io::Rig, own: Rate) -> Result<Self> {
        let (mut cue, keys) = Self::pair(rig.output()?.rate, own);
        // Nothing comes out of the queue, only the keys are heard.
        let (_, rx) = RingBuffer::new(1);
        let mut speaker = Speaker::new(rx, Default::default(), 1);
        speaker.keys = Some(keys);
        let stats = speaker.stats.clone();
        let plug = rig.play(speaker, vec![io::Feed::Cue], false, vec![])?;
        cue.plug = Some((plug, stats));
        Ok(cue)
    }
    #[allow(dead_code)] // The Studio shares one device.
    pub fn open(config: &AudioConfig, own: Rate) -> Result<Self> {
        let (d, c, fmt) = device(false, config)?;
        let (mut cue, keys) = Self::pair(c.sample_rate.0, own);
        fn build<T: SizedSample + FromSample<f32>>(
            d: &Device,
            c: &StreamConfig,
            mut keys: Reader,
            failed: Arc<AtomicBool>,
        ) -> Result<Stream> {
            let channels = c.channels as usize;
            Ok(d.build_output_stream(
                c,
                move |data: &mut [T], _| {
                    keys.drain();
                    for frame in data.chunks_exact_mut(channels) {
                        let sound = keys.frame();
                        frame.fill(T::from_sample(0f32));
                        for (y, x) in frame.iter_mut().zip(sound) {
                            *y = T::from_sample(x.clamp(-1., 1.));
                        }
                    }
                },
                move |_| failed.store(true, Relaxed),
                None,
            )?)
        }
        let fail = cue.failed.clone();
        let stream = match fmt {
            SampleFormat::F32 => build::<f32>(&d, &c, keys, fail),
            SampleFormat::I16 => build::<i16>(&d, &c, keys, fail),
            _ => build::<i32>(&d, &c, keys, fail),
        }?;
        stream.play()?;
        cue.stream = Some(stream);
        Ok(cue)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pedal_pitch_release_and_overflow() -> Result<()> {
        let (mut cue, mut r) = Cue::pair(RATE, Rate::FILE);
        let event = On {
            channel: 4,
            key: 69,
            velocity: 100,
        };
        cue.send(event)?;
        cue.send(Control {
            channel: 4,
            control: 64,
            value: 127,
        })?;
        cue.send(Off {
            channel: 4,
            key: 69,
        })?;
        cue.send(Bend {
            channel: 4,
            value: 4096,
        })?;
        r.drain();
        assert!(r.bank.voices[0].inc > 440. / RATE as f32);
        assert!((0..4000).any(|_| r.sample().abs() > 0.03));
        cue.send(Control {
            channel: 4,
            control: 64,
            value: 0,
        })?;
        r.drain();
        for _ in 0..4000 {
            r.sample();
        }
        assert_eq!(r.bank.count, 0);
        for _ in 0..512 {
            cue.send(event)?;
        }
        assert!(cue.send(event).is_err());
        r.drain();
        assert_eq!(r.sample(), 0.);
        Ok(())
    }

    use session::{
        notefx::{arp, Device as Fx, Kind, Pass, Plan, Play, Span},
        Note, Sequence,
    };
    fn on(key: u8) -> LiveMidi {
        On {
            channel: 0,
            key,
            velocity: 100,
        }
    }
    fn off(key: u8) -> LiveMidi {
        Off { channel: 0, key }
    }
    /// Every message the voices get, with its frame.
    fn heard(
        chain: &Chain,
        seed: u64,
        input: &[(u64, LiveMidi)],
        frames: u64,
    ) -> Vec<(u64, LiveMidi)> {
        let mut fx = Effects::new(chain, seed, Default::default(), RATE, Default::default());
        let mut out = vec![];
        let mut input = input.iter().peekable();
        for at in (0..frames).step_by(STRIDE as usize) {
            while let Some((_, msg)) = input.next_if(|x| x.0 <= at) {
                assert_eq!(fx.take(*msg), None);
            }
            fx.run(STRIDE, |msg| out.push((at, msg)));
        }
        out
    }

    #[test]
    fn live_keys_are_bent_and_tuned_as_they_sound() {
        let pitch = instruments::Lane::Pitch;
        let input = [(0, on(60)), (24_000, off(60))];
        let said = |chain: Vec<Fx>| -> Vec<(u64, i16)> {
            let all = heard(&Chain(chain), 0, &input, 30_000).into_iter();
            all.filter_map(|(at, msg)| match msg {
                Express {
                    key: 60,
                    lane,
                    value,
                    ..
                } if lane == pitch => Some((at, value)),
                _ => None,
            })
            .collect()
        };
        // From an octave below in 100 ms, a little nearer at every look.
        let bend = Fx::new(Kind::Bend).with(3, 100);
        let line = said(vec![bend.clone()]);
        assert_eq!(line[0].1, -1200);
        assert_eq!(line.last().unwrap().1, 0);
        assert!(line.last().unwrap().0.abs_diff(4800) <= 32 && line.len() > 100);
        for w in line.windows(2) {
            assert!(w[1].1 > w[0].1 && w[1].0 >= w[0].0);
        }
        let half = line.iter().find(|x| x.0 >= 2400).unwrap();
        assert!((half.1 + 600).abs() <= 5, "{half:?}");
        // A tuning is said once, with the attack, and joins a bend.
        let own = Fx::new(Kind::Retune).with(0, 1).with(1, 9);
        let tuned = said(vec![own.clone()]);
        assert_eq!(tuned.len(), 1);
        let third = tuned[0].1;
        assert!((third - 16).abs() <= 1, "{third}");
        assert_eq!(said(vec![own.clone(), bend]).last().unwrap().1, third);
        // A finger that bends the key adds to it.
        let mut fx = Effects::new(
            &Chain(vec![own]),
            0,
            Default::default(),
            RATE,
            Default::default(),
        );
        assert_eq!(fx.take(on(60)), None);
        fx.run(STRIDE, |_| {});
        let bent = Express {
            channel: 0,
            key: 60,
            lane: pitch,
            value: 50,
        };
        let sum = Express {
            channel: 0,
            key: 60,
            lane: pitch,
            value: 50 + third,
        };
        assert_eq!(fx.take(bent), Some(sum));
    }

    #[test]
    fn live_keys_get_the_notes_a_sequence_would() {
        // The same three keys, played and written down.
        let notes = [(0u32, 480u32, 60u8), (960, 1920, 64), (960, 1440, 67)];
        let mut seq = Sequence::new(120, 1);
        for (tick, end, key) in notes {
            seq.notes.push(Note {
                tick,
                key,
                len: end - tick,
                velocity: 100,
                expression: Default::default(),
                ops: Default::default(),
            });
        }
        let mut input = vec![];
        for (tick, end, key) in notes {
            input.push((tick as u64 * 50, on(key)));
            input.push((end as u64 * 50, off(key)));
        }
        input.sort_by_key(|x| (x.0, matches!(x.1, On { .. })));
        for fx in [
            Fx::new(Kind::Arpeggiator).with(arp::MODE, 2),
            Fx::new(Kind::Chord),
            Fx::new(Kind::Echo),
            Fx::new(Kind::Repeats).with(1, 3),
            Fx::new(Kind::Transpose).with(1, 1),
            Fx::new(Kind::Scale),
            Fx::new(Kind::Velocity).with(3, 40),
            Fx::new(Kind::Length),
            Fx::new(Kind::Strum),
            Fx::new(Kind::Filter).with(0, 62),
            Fx::new(Kind::Bend),
            Fx::new(Kind::Bounce),
            Fx::new(Kind::Reflect),
            Fx::new(Kind::Quantize).with(3, 1),
            Fx::new(Kind::StepPlayer),
            Fx::new(Kind::NoteMap).with(4, 3),
            Fx::new(Kind::Retune).with(0, 5),
            Fx::new(Kind::Delay).with(3, 2),
        ] {
            let kind = fx.kind;
            seq.fx = Chain(vec![fx]);
            let sections = Session::default().sections().into();
            let mut pass: Pass = Plan::new(&seq, 0, Play::default(), sections).pass(Span {
                start: 0,
                from: 0,
                to: 96_000,
                cycle: 0,
                straight: true,
                song: Default::default(),
                pass: 0,
                spot: Default::default(),
            });
            let mut written = vec![];
            pass.advance(150_000, |c| written.push(c));
            written.retain(|c| c.on);
            let mut live = heard(&seq.fx, 0, &input, 150_000);
            live.retain(|x| matches!(x.1, On { .. }));
            assert_eq!(written.len(), live.len(), "{kind:?}");
            for (w, (at, msg)) in written.iter().zip(live) {
                assert_eq!(
                    msg,
                    On {
                        channel: 0,
                        key: w.key,
                        velocity: w.velocity
                    }
                );
                // The callback looks every sixteen frames.
                assert!(w.frame.abs_diff(at) <= 32, "{kind:?} {} {at}", w.frame);
            }
        }
    }

    #[test]
    fn effects_change_under_held_keys_without_hanging_notes() -> Result<()> {
        let (mut cue, mut r) = Cue::pair(RATE, Rate::FILE);
        let arp = Chain(vec![Fx::new(Kind::Arpeggiator)]);
        let run = |r: &mut Reader, frames: usize| {
            for _ in 0..frames / 256 {
                r.drain();
                for _ in 0..256 {
                    r.sample();
                }
            }
        };
        let pedal = |value| Control {
            channel: 0,
            control: 64,
            value,
        };
        cue.effects(&arp, 0, 120);
        cue.play(on(60))?;
        cue.play(on(64))?;
        run(&mut r, 12_000);
        assert!(r.effects.is_some() && r.bank.count > 0);
        // A second chain takes the keys over. One key is only sustained.
        cue.play(pedal(127))?;
        cue.play(off(64))?;
        run(&mut r, 512);
        cue.effects(&Chain(vec![Fx::new(Kind::Chord)]), 0, 120);
        run(&mut r, 6_000);
        let held = |r: &Reader| {
            r.bank.voices[..r.bank.count]
                .iter()
                .filter(|v| v.held)
                .count()
        };
        assert_eq!(held(&r), 6);
        cue.play(pedal(0))?;
        run(&mut r, 512);
        assert_eq!(held(&r), 3);
        // Without effects the key goes straight to the voices.
        cue.effects(&Chain::default(), 0, 120);
        run(&mut r, 512);
        assert!(r.effects.is_none());
        assert_eq!(held(&r), 1);
        cue.play(off(60))?;
        run(&mut r, 24_000);
        assert_eq!(r.bank.count, 0);
        // A tap within one block still sounds, and a preview skips the arp.
        cue.effects(&arp, 1, 90);
        cue.play(on(70))?;
        cue.play(off(70))?;
        cue.send(on(50))?;
        r.drain();
        let loud = (0..2_000).fold(0f32, |x, _| x.max(r.sample().abs()));
        assert!(loud > 0.001);
        assert_eq!(held(&r), 1);
        cue.send(off(50))?;
        // Silence stops a held arpeggio at once.
        cue.play(on(60))?;
        run(&mut r, 4_096);
        cue.silence();
        r.drain();
        assert!((0..48_000).all(|_| r.sample() == 0.));
        Ok(())
    }
    /// Held keys go on under another tempo, without a new start. The notes of
    /// an arpeggio come as close as the tempo of the moment has them, and a
    /// delay in milliseconds stays as long as it was.
    #[test]
    fn effects_go_along_with_the_tempo_under_held_keys() {
        let tempo = Tempo::default();
        let set = |bpm: f64| tempo.store(Bpm::from(bpm).micros() as u32, Relaxed);
        set(120.);
        let chain = Chain(vec![Fx::new(Kind::Arpeggiator)]);
        let mut fx = Effects::new(&chain, 0, tempo.clone(), RATE, Default::default());
        for key in [60, 64, 67] {
            fx.take(on(key));
        }
        let mut starts = vec![];
        let mut keys = vec![];
        for block in 0..6_000u64 {
            // Faster and faster, from 120 to 240, as on a ramp.
            set(120. * (1. + block as f64 / 6_000.));
            fx.run(STRIDE, |m| {
                if let On {
                    key, velocity: 1.., ..
                } = m
                {
                    starts.push(block * STRIDE as u64);
                    keys.push(key);
                }
            });
        }
        // The order goes on: nothing starts over on the way.
        assert!(
            keys.len() > 8 && keys.windows(4).all(|k| k[0] == k[3]),
            "{keys:?}"
        );
        let step = PPQ_TIME as f64 / 4.;
        let beat = |frame: u64| {
            let (x, all) = (frame as f64, 6_000. * STRIDE as f64);
            2. / RATE as f64 * (x + x * x / (2. * all)) * PPQ_TIME as f64
        };
        for (i, at) in starts.iter().enumerate().skip(1) {
            let off = beat(*at) - i as f64 * step;
            let block = 4. / RATE as f64 * STRIDE as f64 * PPQ_TIME as f64;
            assert!(off.abs() < 2.5 * block, "{i}: {off} of {step}");
        }
        // Milliseconds stay milliseconds.
        let mut delay = Fx::new(Kind::Delay);
        for (i, spec) in Kind::Delay.specs().iter().enumerate() {
            match spec.name {
                "Timing" => delay.values[i] = 1,
                "Time" => delay.values[i] = 200,
                _ => {}
            }
        }
        set(120.);
        let mut fx = Effects::new(
            &Chain(vec![delay]),
            0,
            tempo.clone(),
            RATE,
            Default::default(),
        );
        fx.run(STRIDE, |_| {});
        set(60.);
        fx.run(STRIDE, |_| {});
        fx.take(on(60));
        let mut last = 0;
        for block in 0..2_000u64 {
            fx.run(STRIDE, |m| {
                if matches!(m, On { velocity: 1.., .. }) {
                    last = block * STRIDE as u64;
                }
            });
        }
        assert!(
            last.abs_diff(RATE as u64 / 5) <= 2 * STRIDE as u64,
            "{last}"
        );
    }
    /// A note patch in front of the voices takes the keys, and controllers as
    /// they come.
    #[test]
    fn patches_among_the_effects_hear_keys_and_controllers() -> Result<()> {
        use modular::{Cable, Kind as Module, Node, Patch};
        let mut p = Patch::notes();
        let wheel = p.add(Node::new(Module::ControlIn))?;
        let sum = p.add(Node::new(Module::Add))?;
        p.cables.retain(|c| c.input != 1);
        for (from, output, to, input) in [
            (0, 1, sum as u16, 0),
            (wheel as u16, 0, sum as u16, 1),
            (sum as u16, 0, 1, 1),
        ] {
            p.connect(Cable {
                from,
                output,
                to,
                input,
                amount: 1.,
            })?;
        }
        let chain = Chain(vec![Fx {
            patch: Some(session::notefx::Program::new(p)?),
            ..Fx::new(Kind::Patch)
        }]);
        let (mut cue, mut r) = Cue::pair(RATE, Rate::FILE);
        cue.effects(&chain, 0, 120);
        let on = |key| On {
            channel: 0,
            key,
            velocity: 100,
        };
        let run = |r: &mut Reader| {
            r.drain();
            for _ in 0..2000 {
                r.sample();
            }
        };
        cue.play(on(60))?;
        run(&mut r);
        assert_eq!(r.bank.voices[0].key, 60);
        // Up by an octave from here on.
        cue.play(Control {
            channel: 0,
            control: 1,
            value: 127,
        })?;
        run(&mut r);
        cue.play(on(64))?;
        run(&mut r);
        let keys: Vec<u8> = r.bank.voices[..r.bank.count]
            .iter()
            .map(|v| v.key)
            .collect();
        assert!(keys.contains(&76), "{keys:?}");
        let off = |key| Off { channel: 0, key };
        cue.play(off(60))?;
        cue.play(off(64))?;
        run(&mut r);
        assert!(r.bank.voices[..r.bank.count].iter().all(|v| !v.held));
        // Nothing is allocated for them.
        for key in 60..70 {
            cue.play(on(key))?;
        }
        let taken = device_tests::allocations(|| run(&mut r));
        assert_eq!(taken, 0);
        Ok(())
    }
}

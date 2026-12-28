// SPDX-License-Identifier: GPL-3.0-or-later
//! MIDI files and hardware input. Classic uses one 4/4 bar of sixteenth-note
//! triggers. Sequences keep full note timing. MIDI files stay separate from
//! project saves.
use super::{
    expression::{Lane, Trail},
    mpe::{Channels, Resolver, Spreader, Zone, Zones},
    *,
};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering::Relaxed},
        mpsc::{sync_channel, Receiver},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

use midly::{Format, Header, MetaMessage, MidiMessage, Smf, Timing, TrackEvent, TrackEventKind};

pub fn read_midi(path: &Path) -> Result<Vec<(u8, u8, u8)>> {
    ensure!(path.is_file(), "Select a regular MIDI file");
    let mut data = Vec::new();
    File::open(path)?.take(1_048_577).read_to_end(&mut data)?;
    ensure!(data.len() <= 1_048_576, "Choose a MIDI file up to 1 MiB");
    let file = Smf::parse(&data).map_err(|e| anyhow::anyhow!("Invalid MIDI: {e}"))?;
    ensure!(
        file.header.format != Format::Sequential,
        "Select type 0 or 1 MIDI"
    );
    let Timing::Metrical(ppq) = file.header.timing else {
        bail!("Choose beat-based MIDI")
    };
    let ticks = ppq.as_int() as u64;
    ensure!(ticks > 0, "Invalid MIDI resolution");
    let mut grid = std::collections::BTreeMap::new();
    for track in file.tracks {
        let mut time = 0u64;
        for event in track {
            time += event.delta.as_int() as u64;
            if time >= ticks * 4 {
                break;
            }
            if let TrackEventKind::Midi {
                message: MidiMessage::NoteOn { key, vel },
                ..
            } = event.kind
            {
                if vel.as_int() == 0 {
                    continue;
                }
                let step = ((time * 4 + ticks / 2) / ticks).min(15) as u8;
                let value = grid.entry((step, key.as_int())).or_insert(0u8);
                *value = (*value).max(vel.as_int());
            }
        }
    }
    ensure!(!grid.is_empty(), "No note attacks in the first four beats");
    Ok(grid.into_iter().map(|((s, k), v)| (s, k, v)).collect())
}

pub fn write_midi(path: &Path, bpm: impl Into<Bpm>, notes: &[(u8, u8, u8)]) -> Result<()> {
    ensure!(
        path.extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("mid") || s.eq_ignore_ascii_case("midi")),
        "Use .mid or .midi"
    );
    let bpm = bpm.into();
    ensure!(
        bpm.valid() && !notes.is_empty() && edits::valid_notes(notes),
        "Add notes before exporting MIDI"
    );
    let mut file = Smf::new(Header::new(
        Format::SingleTrack,
        Timing::Metrical(480.into()),
    ));
    let mut track = vec![TrackEvent {
        delta: 0.into(),
        kind: TrackEventKind::Meta(MetaMessage::Tempo(micros(bpm).into())),
    }];
    let mut last = 0;
    for step in 0..=16 {
        let now = step as u32 * 120;
        // Release the previous step first, including when a key retriggers.
        for on in [false, true] {
            for &(s, k, v) in notes {
                if s + u8::from(!on) != step {
                    continue;
                }
                let key = k.into();
                let message = if on {
                    MidiMessage::NoteOn { key, vel: v.into() }
                } else {
                    MidiMessage::NoteOff { key, vel: 0.into() }
                };
                track.push(TrackEvent {
                    delta: (now - last).into(),
                    kind: TrackEventKind::Midi {
                        channel: 0.into(),
                        message,
                    },
                });
                last = now;
            }
        }
    }
    track.push(TrackEvent {
        delta: (1920 - last).into(),
        kind: TrackEventKind::Meta(MetaMessage::EndOfTrack),
    });
    file.tracks.push(track);
    atomic_file(path, false, |out| {
        file.write_std(out)?;
        Ok(())
    })
}

/// Channel messages shared by files and hardware. Channels count from zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LiveMidi {
    Bend {
        channel: u8,
        value: i16,
    },
    Pressure {
        channel: u8,
        key: Option<u8>,
        value: u8,
    },
    On {
        channel: u8,
        key: u8,
        velocity: u8,
    },
    Off {
        channel: u8,
        key: u8,
    },
    /// How fast a key comes up. It stands right ahead of its `Off`, and only
    /// where the keyboard can tell.
    Lift {
        channel: u8,
        key: u8,
        velocity: u8,
    },
    Control {
        channel: u8,
        control: u8,
        value: u8,
    },
    /// One note's own pitch, pressure and so on, in the unit of the lane. No
    /// port sends this. It is what a note on a channel of its own does.
    Express {
        channel: u8,
        key: u8,
        lane: Lane,
        value: i16,
    },
}
impl LiveMidi {
    pub fn channel(&self) -> u8 {
        match *self {
            Self::Bend { channel, .. }
            | Self::Pressure { channel, .. }
            | Self::On { channel, .. }
            | Self::Off { channel, .. }
            | Self::Lift { channel, .. }
            | Self::Control { channel, .. }
            | Self::Express { channel, .. } => channel,
        }
    }
    pub fn on_channel(mut self, to: u8) -> Self {
        match &mut self {
            Self::Bend { channel, .. }
            | Self::Pressure { channel, .. }
            | Self::On { channel, .. }
            | Self::Off { channel, .. }
            | Self::Lift { channel, .. }
            | Self::Control { channel, .. }
            | Self::Express { channel, .. } => *channel = to,
        }
        self
    }
    /// What the velocity of a release says. Zero and the middle are what
    /// everybody sends who does not know.
    pub fn lift(channel: u8, key: u8, velocity: u8) -> Option<Self> {
        (!matches!(velocity, 0 | 64)).then_some(Self::Lift {
            channel,
            key,
            velocity: velocity & 127,
        })
    }
}
/// Channels that notes can come in on. Each port in use has sixteen.
pub const CHANNELS: usize = 128;

struct Held {
    channel: u8,
    note: Note,
    // Key is up but the sustain pedal keeps it sounding.
    sustained: bool,
    /// Pitch, pressure and timbre since the attack.
    trails: [Trail; 3],
}

const LANES: [Lane; 3] = [Lane::Pitch, Lane::Pressure, Lane::Timbre];
/// What an ordinary channel does to all of its notes.
#[derive(Clone, Copy)]
struct Wheels {
    bend: i16,
    /// Pitch, pressure and timbre in the units of their lanes.
    lanes: [i16; 3],
    /// Semitones for a full bend, if the channel has said so, and the
    /// parameter it is setting.
    range: Option<u8>,
    parameter: (u8, u8),
}
/// Pairs attacks with releases, including the sustain pedal, and keeps what
/// the notes do in between.
pub struct Recorder {
    held: Vec<Held>,
    pedal: u128,
    wheels: [Wheels; CHANNELS],
    notes: Vec<(u8, Note)>,
    /// Semitones for a full bend of a channel that has not set its own.
    range: f32,
}
impl Default for Recorder {
    fn default() -> Self {
        Self {
            held: vec![],
            pedal: 0,
            wheels: [Wheels {
                bend: 0,
                lanes: [0; 3],
                range: None,
                parameter: (127, 127),
            }; CHANNELS],
            notes: vec![],
            range: 2.,
        }
    }
}
impl Held {
    fn finish(self, tick: u32) -> (u8, Note) {
        let mut note = self.note;
        note.len = tick.saturating_sub(note.tick).max(1);
        for (lane, trail) in LANES.into_iter().zip(&self.trails) {
            let points = trail.curve(lane, note.len);
            note.expression.curves = note.expression.curves.with(lane, points);
        }
        (self.channel, note)
    }
}
impl Recorder {
    /// For an instrument that bends so many semitones for a full wheel.
    pub fn bending(range: f32) -> Self {
        Self {
            range,
            ..Self::default()
        }
    }
    /// A lane of every note on a channel, or of one key.
    fn lane(&mut self, tick: u32, channel: u8, key: Option<u8>, k: usize, value: i16) {
        for h in &mut self.held {
            if h.channel == channel && key.is_none_or(|key| key == h.note.key) {
                h.trails[k].push(tick.saturating_sub(h.note.tick), value);
            }
        }
    }
    fn close(&mut self, tick: u32, done: impl Fn(&Held) -> bool) {
        for h in std::mem::take(&mut self.held) {
            if done(&h) {
                self.notes.push(h.finish(tick));
            } else {
                self.held.push(h);
            }
        }
    }
    pub fn event(&mut self, tick: u32, message: LiveMidi) -> Result<()> {
        let message = message.on_channel(message.channel() % CHANNELS as u8);
        match message {
            LiveMidi::Bend { channel, value } => {
                let w = &mut self.wheels[channel as usize];
                let range = w.range.map_or(self.range, f32::from);
                let pitch = Lane::Pitch.fit(value as f32 / 8192. * range * 100.);
                (w.bend, w.lanes[0]) = (value, pitch);
                self.lane(tick, channel, None, 0, pitch);
                let cents = pitch.clamp(-200, 200);
                for h in self.held.iter_mut().filter(|h| h.channel == channel) {
                    h.note.expression.slide = cents - h.note.expression.cents;
                }
            }
            LiveMidi::Pressure {
                channel,
                key,
                value,
            } => {
                let share = (value.min(127) as i32 * 1000 / 127) as i16;
                if key.is_none() {
                    self.wheels[channel as usize].lanes[1] = share;
                }
                self.lane(tick, channel, key, 1, share);
                for h in self
                    .held
                    .iter_mut()
                    .filter(|h| h.channel == channel && key.is_none_or(|k| k == h.note.key))
                {
                    h.note.expression.pressure = (i16::from(value) * 100 / 127) as i8;
                }
            }
            LiveMidi::On {
                channel,
                key,
                velocity: 0,
            } => self.event(tick, LiveMidi::Off { channel, key })?,
            LiveMidi::On {
                channel,
                key,
                velocity,
            } => {
                self.close(tick, |h| {
                    h.sustained && h.channel == channel && h.note.key == key
                });
                ensure!(
                    self.held.len() + self.notes.len() < MAX_NOTES,
                    "Too many MIDI notes for one take"
                );
                let wheels = &self.wheels[channel as usize];
                let mut trails: [Trail; 3] = Default::default();
                for (trail, value) in trails.iter_mut().zip(wheels.lanes) {
                    if value != 0 {
                        trail.push(0, value);
                    }
                }
                self.held.push(Held {
                    channel,
                    trails,
                    note: Note {
                        expression: super::sequence::Expression {
                            cents: wheels.lanes[0].clamp(-200, 200),
                            ..Default::default()
                        },
                        ops: Default::default(),
                        tick,
                        key,
                        len: 1,
                        velocity,
                    },
                    sustained: false,
                });
            }
            LiveMidi::Lift {
                channel,
                key,
                velocity,
            } => {
                let mine =
                    |h: &&mut Held| !h.sustained && h.channel == channel && h.note.key == key;
                if let Some(h) = self.held.iter_mut().find(mine) {
                    h.note.expression.lift = Some(velocity.clamp(1, 127));
                }
            }
            LiveMidi::Off { channel, key } => {
                let Some(i) = self
                    .held
                    .iter()
                    .position(|h| !h.sustained && h.channel == channel && h.note.key == key)
                else {
                    return Ok(());
                };
                if self.pedal & 1 << channel != 0 {
                    self.held[i].sustained = true;
                } else {
                    let h = self.held.remove(i);
                    self.notes.push(h.finish(tick));
                }
            }
            LiveMidi::Control {
                channel,
                control: 64,
                value,
            } => {
                if value >= 64 {
                    self.pedal |= 1 << channel;
                } else {
                    self.pedal &= !(1 << channel);
                    self.close(tick, |h| h.sustained && h.channel == channel);
                }
            }
            LiveMidi::Control {
                channel,
                control: 120 | 123,
                ..
            } => self.close(tick, |h| h.channel == channel),
            LiveMidi::Control {
                channel,
                control: 74,
                value,
            } => {
                let side = (value.min(127) as f32 - 64.) / 63. * 1000.;
                let side = Lane::Timbre.fit(side);
                self.wheels[channel as usize].lanes[2] = side;
                self.lane(tick, channel, None, 2, side);
            }
            LiveMidi::Control {
                channel,
                control,
                value,
            } => {
                // Registered parameter 0 is the range of the bend.
                let w = &mut self.wheels[channel as usize];
                match control {
                    101 => w.parameter.0 = value,
                    100 => w.parameter.1 = value,
                    98 | 99 => w.parameter = (127, 127),
                    6 if w.parameter == (0, 0) => w.range = Some(value.min(96)),
                    _ => {}
                }
            }
            LiveMidi::Express {
                channel,
                key,
                lane,
                value,
            } => {
                if let Some(k) = LANES.iter().position(|l| *l == lane) {
                    self.lane(tick, channel, Some(key), k, value);
                }
            }
        }
        Ok(())
    }
    /// No key or pedal holds a note now.
    pub fn idle(&self) -> bool {
        self.held.is_empty()
    }
    pub fn is_empty(&self) -> bool {
        self.held.is_empty() && self.notes.is_empty()
    }
    /// End held notes and return (channel, note) in time order.
    pub fn finish(mut self, tick: u32) -> Vec<(u8, Note)> {
        self.close(tick, |_| true);
        self.notes.sort_unstable_by_key(|n| (n.1, n.0));
        self.notes
    }
}

/// Microseconds in a quarter note, as files have them.
pub(super) fn micros(bpm: Bpm) -> u32 {
    ((60e6 / bpm.f64()).round() as u32).min(0xFF_FFFF)
}
/// The tempo that such a number stands for: the roundest one that gives it.
pub(super) fn written(micros: u32) -> Bpm {
    let exact = 60e6 / micros.max(1) as f64;
    let near = [1., 100., 10_000.].map(|n: f64| Bpm::from((exact * n).round() / n));
    let same = near.into_iter().find(|b| self::micros(*b) == micros);
    same.unwrap_or(exact.into())
}

pub struct ImportedMidi {
    /// Melodic channels first, then percussion on channel 10.
    pub parts: Vec<Sequence>,
    /// Tempo written in the file. Notes always follow the requested tempo.
    pub bpm: Option<Bpm>,
    pub tempo_changes: bool,
}

/// Read all notes of a type 0 or 1 file as 4/4 bars at `bpm`. A file that says
/// it has MPE zones is read with them.
pub fn read_sequence(path: &Path, bpm: impl Into<Bpm>) -> Result<ImportedMidi> {
    read_sequence_as(path, bpm, None)
}
/// The same, with these zones in place of whatever the file says.
pub fn read_sequence_as(
    path: &Path,
    bpm: impl Into<Bpm>,
    zones: Option<Zones>,
) -> Result<ImportedMidi> {
    let bpm = bpm.into();
    const LIMIT: u64 = 4 << 20;
    ensure!(path.is_file(), "Select a regular MIDI file");
    ensure!(bpm.valid(), "Tempo outside range");
    let mut data = Vec::new();
    File::open(path)?.take(LIMIT + 1).read_to_end(&mut data)?;
    ensure!(data.len() as u64 <= LIMIT, "Choose a MIDI file up to 4 MiB");
    let file = Smf::parse(&data).map_err(|e| anyhow::anyhow!("Invalid MIDI: {e}"))?;
    ensure!(
        file.header.format != Format::Sequential,
        "Select type 0 or 1 MIDI"
    );
    let Timing::Metrical(ppq) = file.header.timing else {
        bail!("Choose beat-based MIDI")
    };
    let ppq = ppq.as_int() as u64;
    ensure!(ppq > 0, "Invalid MIDI resolution");
    let mut tempo: Vec<(u64, u32)> = vec![];
    let mut end = 1;
    let mut zoned = false;
    let mut notes = vec![];
    for track in file.tracks {
        let mut recorder = Recorder::default();
        let mut resolver = Resolver::new(zones.unwrap_or_default());
        let (mut raw, mut tick) = (0u64, 0u32);
        for event in track {
            raw += event.delta.as_int() as u64;
            let scaled = (raw * PPQ as u64 + ppq / 2) / ppq;
            ensure!(
                scaled <= (MAX_BARS * BAR) as u64,
                "MIDI file exceeds {MAX_BARS} bars"
            );
            tick = scaled as u32;
            match event.kind {
                TrackEventKind::Midi { channel, message } => {
                    let channel = channel.as_int();
                    if let MidiMessage::NoteOff { key, vel } = message {
                        if let Some(m) = LiveMidi::lift(channel, key.as_int(), vel.as_int()) {
                            recorder.event(tick, m)?;
                        }
                    }
                    let message = match message {
                        MidiMessage::NoteOn { key, vel } => LiveMidi::On {
                            channel,
                            key: key.as_int(),
                            velocity: vel.as_int(),
                        },
                        MidiMessage::NoteOff { key, .. } => LiveMidi::Off {
                            channel,
                            key: key.as_int(),
                        },
                        MidiMessage::PitchBend { bend } => LiveMidi::Bend {
                            channel,
                            value: bend.as_int(),
                        },
                        MidiMessage::Aftertouch { key, vel } => LiveMidi::Pressure {
                            channel,
                            key: Some(key.as_int()),
                            value: vel.as_int(),
                        },
                        MidiMessage::ChannelAftertouch { vel } => LiveMidi::Pressure {
                            channel,
                            key: None,
                            value: vel.as_int(),
                        },
                        MidiMessage::Controller { controller, value } => LiveMidi::Control {
                            channel,
                            control: controller.as_int(),
                            value: value.as_int(),
                        },
                        _ => continue,
                    };
                    let mut done = Ok(());
                    resolver.feed(message, |m| {
                        if done.is_ok() {
                            done = recorder.event(tick, m);
                        }
                    });
                    done?;
                    if let Some(zones) = zones {
                        resolver.zones = zones;
                    }
                    zoned |= !resolver.zones.plain();
                }
                TrackEventKind::Meta(MetaMessage::Tempo(t)) => tempo.push((raw, t.as_int())),
                _ => {}
            }
        }
        end = end.max(tick);
        notes.extend(recorder.finish(tick));
        ensure!(notes.len() <= MAX_NOTES, "Too many notes in this MIDI file");
    }
    ensure!(!notes.is_empty(), "No notes in this MIDI file");
    // A one-tick note may start on the final tick of the file.
    let end = notes
        .iter()
        .map(|(_, n)| n.tick + n.len)
        .fold(end, u32::max)
        .min(MAX_BARS * BAR);
    let mut parts = vec![];
    for drums in [false, true] {
        let mut s = Sequence::new(bpm, end.div_ceil(BAR));
        s.notes = notes
            .iter()
            // Channel 10 is one of many in a zone.
            .filter(|(channel, n)| (*channel == 9 && !zoned) == drums && n.tick < end)
            .map(|(_, n)| *n)
            .collect();
        if drums {
            s.instrument = Instrument::Drums;
        }
        s.tidy();
        if !s.notes.is_empty() {
            ensure!(s.valid(), "MIDI file is too long at this tempo");
            parts.push(s);
        }
    }
    tempo.sort_by_key(|t| t.0);
    Ok(ImportedMidi {
        parts,
        bpm: tempo.first().filter(|t| t.1 > 0).map(|t| written(t.1)),
        tempo_changes: tempo.windows(2).any(|w| w[0].1 != w[1].1),
    })
}

/// Write straight note times. Swing, groove, note effects and operators are
/// playback settings and stay out. So do muted notes.
pub fn write_sequence(path: &Path, seq: &Sequence) -> Result<()> {
    write_sequence_as(path, seq, None)
}
/// Ticks between two values of a curve in a file. A little finer than 5 ms at
/// 120 BPM.
const FINE: u32 = 4;
/// One step of what a note does in a file, in the order of one moment.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Step {
    /// A key and how fast it comes up.
    Off(u8, u8),
    Move(u8, Lane, i16),
    /// Its position in the sequence.
    On(usize),
}
/// The same with the expression of every note on a channel of its own.
pub fn write_sequence_as(path: &Path, seq: &Sequence, zone: Option<Zone>) -> Result<()> {
    write_sequence_in(path, seq, zone, None)
}
/// The same with the signature of a key.
pub fn write_sequence_in(
    path: &Path,
    seq: &Sequence,
    zone: Option<Zone>,
    key: Option<key::Key>,
) -> Result<()> {
    ensure!(
        path.extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("mid") || s.eq_ignore_ascii_case("midi")),
        "Use .mid or .midi"
    );
    ensure!(
        seq.valid() && !seq.notes.is_empty(),
        "Add notes before exporting MIDI"
    );
    let channel: u8 = if seq.percussive() { 9 } else { 0 };
    // Releases sort before attacks so a repeated key retriggers.
    let mut events: Vec<(u32, u8, u8, u8)> = vec![];
    let speed = |n: &Note| n.expression.lift.unwrap_or(0);
    for n in seq.notes.iter().filter(|n| !n.ops.mute) {
        events.push((n.tick, n.velocity, n.key, 0));
        events.push((n.tick + n.len, 0, n.key, speed(n)));
    }
    events.sort_unstable();
    let mut track = vec![
        TrackEvent {
            delta: 0.into(),
            kind: TrackEventKind::Meta(MetaMessage::Tempo(micros(seq.bpm).into())),
        },
        TrackEvent {
            delta: 0.into(),
            kind: TrackEventKind::Meta(MetaMessage::TimeSignature(4, 2, 24, 8)),
        },
    ];
    track.extend(key.map(|k| TrackEvent {
        delta: 0.into(),
        kind: TrackEventKind::Meta(MetaMessage::KeySignature(k.fifths(), k.minor())),
    }));
    let mut last = 0;
    if let Some(zone) = zone {
        let mut steps: Vec<(u32, Step)> = vec![];
        for (i, n) in seq.notes.iter().enumerate().filter(|(_, n)| !n.ops.mute) {
            steps.push((n.tick, Step::On(i)));
            steps.push((n.tick + n.len, Step::Off(n.key, speed(n))));
            for lane in LANES {
                let at = |t: u32| lane.fit(n.expression.at(lane, t as f64 / n.len as f64));
                let mut last = at(0);
                for t in (FINE..=n.len).step_by(FINE as usize) {
                    let value = at(t);
                    if value != last && t < n.len {
                        steps.push((n.tick + t, Step::Move(n.key, lane, value)));
                        last = value;
                    }
                }
            }
        }
        steps.sort_unstable();
        let mut spread = Spreader::new(Channels::Spread { upper: false, zone });
        let mut bytes = vec![];
        spread.setup(&mut bytes);
        let mut parser = Raw::default();
        let mut emit = |track: &mut Vec<TrackEvent>, tick: u32, bytes: &mut Vec<u8>| {
            for kind in bytes.drain(..).filter_map(|b| parser.feed(b)) {
                track.push(TrackEvent {
                    delta: (tick - last).into(),
                    kind,
                });
                last = tick;
            }
        };
        emit(&mut track, 0, &mut bytes);
        for (tick, step) in steps {
            match step {
                Step::Off(key, speed) => spread.lift(key, speed, &mut bytes),
                Step::Move(key, lane, value) => spread.express(key, lane, value, &mut bytes),
                Step::On(i) => {
                    let n = &seq.notes[i];
                    let start = LANES.map(|l| (l, l.fit(n.expression.at(l, 0.))));
                    spread.on(n.key, n.velocity, &start, &mut bytes);
                }
            }
            emit(&mut track, tick, &mut bytes);
        }
        events.clear();
    }
    for (tick, velocity, key, speed) in events {
        let key = key.into();
        let message = if velocity > 0 {
            MidiMessage::NoteOn {
                key,
                vel: velocity.into(),
            }
        } else {
            let vel = speed.into();
            MidiMessage::NoteOff { key, vel }
        };
        track.push(TrackEvent {
            delta: (tick - last).into(),
            kind: TrackEventKind::Midi {
                channel: channel.into(),
                message,
            },
        });
        last = tick;
    }
    track.push(TrackEvent {
        delta: (seq.ticks() - last).into(),
        kind: TrackEventKind::Meta(MetaMessage::EndOfTrack),
    });
    let mut file = Smf::new(Header::new(
        Format::SingleTrack,
        Timing::Metrical((PPQ as u16).into()),
    ));
    file.tracks.push(track);
    atomic_file(path, false, |out| {
        file.write_std(out)?;
        Ok(())
    })
}

/// A message of three bytes, as a plug-in sends it.
#[allow(dead_code)] // Classic records nothing from plug-ins.
pub fn midi_messages([status, a, b]: [u8; 3], mut f: impl FnMut(LiveMidi)) {
    let (channel, a, b) = (status & 15, a & 127, b & 127);
    let message = match status >> 4 {
        0x9 if b > 0 => LiveMidi::On {
            channel,
            key: a,
            velocity: b,
        },
        0x8 | 0x9 => {
            if let Some(lift) = LiveMidi::lift(channel, a, b).filter(|_| status >> 4 == 8) {
                f(lift);
            }
            LiveMidi::Off { channel, key: a }
        }
        0xa => LiveMidi::Pressure {
            channel,
            key: Some(a),
            value: b,
        },
        0xb => LiveMidi::Control {
            channel,
            control: a,
            value: b,
        },
        0xd => LiveMidi::Pressure {
            channel,
            key: None,
            value: a,
        },
        0xe => LiveMidi::Bend {
            channel,
            value: (i16::from(b) << 7 | i16::from(a)) - 8192,
        },
        _ => return,
    };
    f(message);
}
/// Channel messages as a file has them, from the bytes of a `Spreader`.
pub(super) fn messages(bytes: &[u8]) -> Vec<TrackEventKind<'static>> {
    let mut parser = Raw::default();
    bytes.iter().filter_map(|b| parser.feed(*b)).collect()
}
#[derive(Default)]
struct Raw(Vec<u8>);
impl Raw {
    /// Only messages with a status byte each, as `Spreader` writes them.
    fn feed(&mut self, byte: u8) -> Option<TrackEventKind<'static>> {
        if byte >= 0x80 {
            self.0.clear();
        }
        self.0.push(byte);
        let (&status, data) = self.0.split_first()?;
        let two = status >> 4 != 0xd;
        if data.len() < 1 + usize::from(two) {
            return None;
        }
        let (a, b) = (data[0], data.get(1).copied().unwrap_or(0));
        let message = match status >> 4 {
            0x8 => MidiMessage::NoteOff {
                key: a.into(),
                vel: b.into(),
            },
            0x9 => MidiMessage::NoteOn {
                key: a.into(),
                vel: b.into(),
            },
            0xa => MidiMessage::Aftertouch {
                key: a.into(),
                vel: b.into(),
            },
            0xb => MidiMessage::Controller {
                controller: a.into(),
                value: b.into(),
            },
            0xd => MidiMessage::ChannelAftertouch { vel: a.into() },
            _ => MidiMessage::PitchBend {
                bend: midly::PitchBend((u16::from(b) << 7 | u16::from(a)).into()),
            },
        };
        Some(TrackEventKind::Midi {
            channel: (status & 15).into(),
            message,
        })
    }
}

/// Transport of another device. A tick is a 24th of a beat, and positions
/// count sixteenth notes from the start of the song.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Beat {
    Tick,
    Start,
    Continue,
    Stop,
    Position(u16),
    /// One of the eight parts of a time code, as it came.
    Quarter(u8),
    /// A time code at once: hours with the rate, minutes, seconds and frames.
    Code([u8; 4]),
}
/// Picks the transport out of the same byte stream. Realtime bytes may stand
/// between any others.
#[derive(Default)]
struct Wire {
    /// Data bytes of a song position still to come, and the first of them.
    left: u8,
    low: u8,
    /// The next data byte is part of a time code.
    quarter: bool,
    /// The beginning of an exclusive message, and its length so far.
    long: [u8; 8],
    inside: Option<usize>,
}
impl Wire {
    fn feed(&mut self, byte: u8) -> Option<Beat> {
        match byte {
            0xF8 => return Some(Beat::Tick),
            0xFA => return Some(Beat::Start),
            0xFB => return Some(Beat::Continue),
            0xFC => return Some(Beat::Stop),
            0xF9.. => {}
            0x80.. => {
                let long = self.inside.take();
                (self.left, self.quarter) = (if byte == 0xF2 { 2 } else { 0 }, byte == 0xF1);
                if byte == 0xF0 {
                    self.inside = Some(0);
                }
                // "Universal, realtime, for any device: whole time code".
                if let (0xF7, Some(8), [0x7F, _, 1, 1, code @ ..]) = (byte, long, self.long) {
                    return Some(Beat::Code(code));
                }
            }
            _ if self.quarter => {
                self.quarter = false;
                return Some(Beat::Quarter(byte));
            }
            _ if self.inside.is_some() => {
                let n = self.inside.unwrap_or(0);
                if let Some(at) = self.long.get_mut(n) {
                    *at = byte;
                }
                self.inside = Some((n + 1).min(9));
            }
            _ if self.left == 2 => (self.low, self.left) = (byte, 1),
            _ if self.left == 1 => {
                self.left = 0;
                return Some(Beat::Position((byte as u16) << 7 | self.low as u16));
            }
            _ => {}
        }
        None
    }
}

/// Raw MIDI byte stream with running status and interleaved realtime bytes.
#[derive(Default)]
pub struct Parser {
    status: u8,
    data: [u8; 2],
    count: usize,
    lift: Option<LiveMidi>,
}
impl Parser {
    /// What belongs ahead of the message that `feed` has just given.
    pub fn ahead(&mut self) -> Option<LiveMidi> {
        self.lift.take()
    }
    pub fn feed(&mut self, byte: u8) -> Option<LiveMidi> {
        match byte {
            0xF8.. => return None,
            0xF0.. => {
                self.status = 0;
                return None;
            }
            0x80.. => {
                self.status = byte;
                self.count = 0;
                return None;
            }
            _ if self.status == 0 => return None,
            _ => {}
        }
        self.data[self.count] = byte;
        self.count += 1;
        let kind = self.status >> 4;
        let length = if matches!(kind, 0xC | 0xD) { 1 } else { 2 };
        if self.count < length {
            return None;
        }
        self.count = 0;
        let channel = self.status & 15;
        let [a, b] = self.data;
        match kind {
            0x8 => {
                self.lift = LiveMidi::lift(channel, a, b);
                Some(LiveMidi::Off { channel, key: a })
            }
            0x9 => Some(LiveMidi::On {
                channel,
                key: a,
                velocity: b,
            }),
            0xA => Some(LiveMidi::Pressure {
                channel,
                key: Some(a),
                value: b,
            }),
            0xD => Some(LiveMidi::Pressure {
                channel,
                key: None,
                value: a,
            }),
            0xE => Some(LiveMidi::Bend {
                channel,
                value: ((i16::from(b) << 7) | i16::from(a)) - 8192,
            }),
            0xB => Some(LiveMidi::Control {
                channel,
                control: a,
                value: b,
            }),
            _ => None,
        }
    }
}

/// Longest exclusive message that is passed on: a dump of the sounds of an
/// instrument, as plug-ins take them as well.
const EXCLUSIVE: usize = 1 << 16;

/// Raw ALSA MIDI ports, in a stable order.
pub fn midi_inputs() -> Vec<PathBuf> {
    let mut ports: Vec<PathBuf> = std::fs::read_dir("/dev/snd")
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("midiC"))
        .map(|e| e.path())
        .collect();
    ports.sort();
    ports
}

/// One open hardware port. A small worker timestamps messages so a slow
/// frame cannot shift recorded notes. Dropping this closes the port.
pub struct MidiInput {
    pub name: String,
    events: Receiver<(Instant, LiveMidi)>,
    beats: Receiver<(Instant, Beat)>,
    /// Whole exclusive messages, with their first and last byte.
    system: Receiver<Vec<u8>>,
    stop: Arc<AtomicBool>,
    lost: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}
impl MidiInput {
    #[cfg(target_os = "linux")]
    pub fn open(path: &Path) -> Result<Self> {
        use std::os::unix::fs::{FileTypeExt, OpenOptionsExt};
        // O_NONBLOCK in the generic Linux ABI (x86, Arm and RISC-V). A port
        // held by another program then fails at once instead of waiting.
        const O_NONBLOCK: i32 = 0o4000;
        ensure!(
            path.metadata()
                .is_ok_and(|m| m.file_type().is_char_device()),
            "MIDI input is no longer connected"
        );
        let port = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(O_NONBLOCK)
            .open(path)
            .context("MIDI input is busy or needs audio group access")?;
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        Self::start(name.trim_start_matches("midi").into(), port)
    }
    #[cfg(not(target_os = "linux"))]
    pub fn open(_: &Path) -> Result<Self> {
        bail!("Hardware MIDI input needs Linux")
    }
    /// `port` must never block. No data may read as WouldBlock or zero bytes.
    pub fn start(name: String, mut port: impl Read + Send + 'static) -> Result<Self> {
        let (tx, events) = sync_channel(4096);
        let (pulse, beats) = sync_channel(4096);
        let (long, system) = sync_channel(64);
        let stop = Arc::new(AtomicBool::new(false));
        let lost = Arc::new(AtomicBool::new(false));
        let (quit, full) = (stop.clone(), lost.clone());
        let worker = std::thread::Builder::new()
            .name("midi-input".into())
            .spawn(move || {
                let mut parser = Parser::default();
                let mut wire = Wire::default();
                let mut exclusive: Vec<u8> = vec![];
                let mut buf = [0; 256];
                while !quit.load(Relaxed) {
                    match port.read(&mut buf) {
                        Ok(0) => std::thread::sleep(Duration::from_millis(2)),
                        Ok(n) => {
                            let now = Instant::now();
                            for beat in buf[..n].iter().filter_map(|&b| wire.feed(b)) {
                                // Nobody may be following. Old ones do not matter.
                                let _ = pulse.try_send((now, beat));
                            }
                            for &b in &buf[..n] {
                                // Realtime bytes may stand inside.
                                match b {
                                    0xf8.. => {}
                                    0xf0 => exclusive = vec![b],
                                    0xf7 if !exclusive.is_empty() => {
                                        exclusive.push(b);
                                        let _ = long.try_send(std::mem::take(&mut exclusive));
                                    }
                                    0x80.. => exclusive.clear(),
                                    _ if (1..EXCLUSIVE).contains(&exclusive.len()) => {
                                        exclusive.push(b)
                                    }
                                    _ => exclusive.clear(),
                                }
                            }
                            for &b in &buf[..n] {
                                let Some(m) = parser.feed(b) else { continue };
                                for m in parser.ahead().into_iter().chain([m]) {
                                    if tx.try_send((now, m)).is_err() {
                                        full.store(true, Relaxed);
                                    }
                                }
                            }
                        }
                        Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(2))
                        }
                        Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                        Err(_) => break,
                    }
                }
            })?;
        Ok(Self {
            name,
            events,
            beats,
            system,
            stop,
            lost,
            worker: Some(worker),
        })
    }
    pub fn drain(&self) -> Vec<(Instant, LiveMidi)> {
        self.events.try_iter().take(4096).collect()
    }
    /// Transport messages of another device since the last call.
    pub fn beats(&self) -> Vec<(Instant, Beat)> {
        self.beats.try_iter().collect()
    }
    /// Exclusive messages since the last call.
    pub fn system(&self) -> Vec<Vec<u8>> {
        self.system.try_iter().collect()
    }
    pub fn connected(&self) -> bool {
        self.worker.as_ref().is_some_and(|w| !w.is_finished())
    }
    /// True once after messages were dropped.
    pub fn overflowed(&self) -> bool {
        self.lost.swap(false, Relaxed)
    }
}
impl Drop for MidiInput {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A keyboard that can tell how fast its keys come up is listened to, note
    /// by note, with the pedal and in a zone, too.
    #[test]
    fn speeds_of_keys_that_come_up_are_recorded() -> Result<()> {
        for zones in [Zones::default(), Zones::mpe()] {
            let (mut parser, mut resolver) = (Parser::default(), Resolver::new(zones));
            let mut recorder = Recorder::default();
            let bytes = [
                (0, [0x91, 60, 100]),
                (0, [0x92, 64, 100]),
                (0, [0x93, 67, 100]),
                (480, [0x81, 60, 90]),
                // Those who do not know say zero or the middle.
                (480, [0x82, 64, 64]),
                (960, [0x83, 67, 1]),
            ];
            for (tick, message) in bytes {
                for b in message {
                    let Some(m) = parser.feed(b) else { continue };
                    for m in parser.ahead().into_iter().chain([m]) {
                        resolver.feed(m, |m| recorder.event(tick, m).unwrap());
                    }
                }
            }
            let mut notes = recorder.finish(960);
            notes.sort_by_key(|n| n.1.key);
            let lifts: Vec<_> = notes.iter().map(|n| n.1.expression.lift).collect();
            assert_eq!(lifts, [Some(90), None, Some(1)]);
        }
        Ok(())
    }
    #[test]
    fn chord_retrigger_and_last_step_round_trip() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("bar.mid");
        let notes = vec![(0, 60, 11), (0, 67, 99), (1, 60, 80), (15, 71, 127)];
        write_midi(&path, 127, &notes)?;
        assert!(write_midi(&path, 129, &notes).is_err());
        assert_eq!(read_midi(&path)?, notes);
        std::fs::write(&path, b"invalid")?;
        assert!(read_midi(&path).is_err());
        Ok(())
    }

    #[test]
    fn full_length_file_round_trip() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("song.mid");
        let note = |tick, key, len, velocity| Note {
            expression: Default::default(),
            ops: Default::default(),
            tick,
            key,
            len,
            velocity,
        };
        let mut s = Sequence::new(97, 5);
        s.notes = vec![
            note(0, 48, BAR * 3 + 7, 31),
            note(0, 60, 1, 127),
            note(1, 60, 119, 1),
            note(BAR * 4 - 1, 72, 13, 64),
        ];
        write_sequence(&path, &s)?;
        assert!(write_sequence(&path, &s).is_err());
        let read = read_sequence(&path, 97)?;
        assert_eq!((read.bpm, read.tempo_changes), (Some(97.into()), false));
        assert_eq!(read.parts, [s.clone()]);
        s.instrument = Instrument::Drums;
        let drums = dir.path().join("drums.midi");
        write_sequence(&drums, &s)?;
        assert_eq!(read_sequence(&drums, 97)?.parts, [s]);
        std::fs::write(&path, b"invalid")?;
        assert!(read_sequence(&path, 97).is_err());
        Ok(())
    }

    #[test]
    fn transport_is_found_between_and_inside_other_messages() {
        let mut wire = Wire::default();
        let bytes = [
            0xfa, 0xf8, 0x90, 60, 0xf8, 100, 0xf2, 5, 0xf8, 2, 0xfb, 0xf2, 9, 0x80, 60, 0, 0xfc,
            0xfe, 7,
        ];
        let found: Vec<_> = bytes.iter().filter_map(|&b| wire.feed(b)).collect();
        use Beat::*;
        let want = [
            Start,
            Tick,
            Tick,
            Tick,
            Position(2 * 128 + 5),
            Continue,
            Stop,
        ];
        assert_eq!(found, want);
    }

    #[test]
    fn time_code_is_found_whole_and_in_pieces() {
        let mut wire = Wire::default();
        let mut read =
            |bytes: &[u8]| -> Vec<Beat> { bytes.iter().filter_map(|&b| wire.feed(b)).collect() };
        use Beat::*;
        // Realtime bytes may stand inside of both.
        assert_eq!(
            read(&[0xf1, 0x05, 0xf1, 0xf8, 0x72]),
            [Quarter(5), Tick, Quarter(0x72)]
        );
        let whole = [0xf0, 0x7f, 0x7f, 1, 0xf8, 1, 0x61, 37, 52, 16, 0xf7];
        assert_eq!(read(&whole), [Tick, Code([0x61, 37, 52, 16])]);
        // For one device only is meant for this one as well.
        assert_eq!(
            read(&[0xf0, 0x7f, 3, 1, 1, 0, 0, 0, 1, 0xf7]),
            [Code([0, 0, 0, 1])]
        );
        // Anything else that is exclusive, cut short or longer is not one.
        for not in [
            &[0xf0, 0x7e, 0x7f, 1, 1, 0, 0, 0, 1, 0xf7][..],
            &[0xf0, 0x7f, 0x7f, 1, 2, 0, 0, 0, 1, 0xf7],
            &[0xf0, 0x7f, 0x7f, 1, 1, 0, 0, 0, 0xf7],
            &[0xf0, 0x7f, 0x7f, 1, 1, 0, 0, 0, 1, 2, 0xf7],
            &[0xf0, 0x7f, 0x7f, 1, 1, 0, 0x90, 0, 1, 0xf7],
            &[0x7f, 0x7f, 1, 1, 0, 0, 0, 1, 0xf7],
        ] {
            assert_eq!(read(not), [], "{not:x?}");
        }
        assert_eq!(
            read(&[0xf2, 1, 0, 0xf1, 0x10]),
            [Position(1), Quarter(0x10)]
        );
    }

    #[test]
    fn bend_and_pressure_stay_on_their_midi_channel() -> Result<()> {
        let mut p = Parser::default();
        let mut r = Recorder::default();
        for byte in [
            0xe1, 0, 0, 0x91, 60, 80, 0x92, 60, 80, 0xd1, 64, 0xa1, 61, 127, 0xe1, 0, 96,
        ] {
            if let Some(event) = p.feed(byte) {
                r.event(0, event)?;
            }
        }
        let recorded = r.finish(60);
        let x = recorded.iter().find(|x| x.0 == 1).unwrap().1.expression;
        assert_eq!((x.cents, x.slide, x.pressure), (-200, 300, 50));
        assert_eq!(
            recorded.iter().find(|x| x.0 == 2).unwrap().1.expression,
            Default::default()
        );
        Ok(())
    }

    /// What a controller with zones sends for one gliding note under another.
    fn glide() -> Vec<(u32, Vec<u8>)> {
        let mut all = vec![
            (0, vec![0xe1, 0, 64, 0xd1, 0, 0xb1, 74, 64, 0x91, 60, 100]),
            (10, vec![0xe2, 0, 64, 0x92, 72, 90]),
        ];
        for i in 0..=100u32 {
            // Up a tone and back down, where a full bend is 48 semitones.
            let bend = 8192 + (50 - (50 - i as i32).abs()) * 341 / 50;
            let touch = (i * 127 / 100) as u8;
            let bytes = [0xe1, (bend & 127) as u8, (bend >> 7) as u8, 0xd1, touch];
            all.push((100 + i * 8, bytes.to_vec()));
        }
        all.push((920, vec![0xb1, 74, 127]));
        all.push((960, vec![0x81, 60, 0, 0x82, 72, 0]));
        all
    }
    fn record(zones: Zones, bytes: &[(u32, Vec<u8>)]) -> Result<Vec<Note>> {
        let (mut parser, mut resolver) = (Parser::default(), Resolver::new(zones));
        let mut recorder = Recorder::default();
        for (tick, bytes) in bytes {
            for m in bytes.iter().filter_map(|&b| parser.feed(b)) {
                resolver.feed(m, |m| recorder.event(*tick, m).unwrap());
            }
        }
        Ok(recorder.finish(2_000).into_iter().map(|n| n.1).collect())
    }

    #[test]
    fn a_zone_records_what_each_note_does_over_its_life() -> Result<()> {
        let notes = record(Zones::mpe(), &glide())?;
        assert_eq!(notes.len(), 2);
        // The other note stayed where it was.
        assert_eq!(notes[1].key, 72);
        assert_eq!(notes[1].expression, Default::default());
        let x = notes[0].expression;
        let points = x.curves.points(Lane::Pitch).unwrap();
        assert!(points.len() <= 8, "{} points", points.len());
        for (tick, cents, press) in [(50, 0., 0.), (300, 100., 250.), (500, 200., 500.)] {
            let t = tick as f64 / 960.;
            let pitch = x.at(Lane::Pitch, t);
            assert!((pitch - cents).abs() < 6., "{pitch} at {tick}");
            let touch = x.at(Lane::Pressure, t);
            assert!((touch - press).abs() < 12., "{touch} at {tick}");
        }
        assert_eq!(
            (x.at(Lane::Timbre, 0.9), x.at(Lane::Timbre, 0.99)),
            (0., 1000.)
        );
        // Another range, and channels without a zone around them.
        let each = Zones {
            each: 24,
            ..Zones::default()
        };
        let x = record(each, &glide())?[0].expression;
        assert!((x.at(Lane::Pitch, 500. / 960.) - 100.).abs() < 4.);
        // An ordinary channel bends by two semitones and moves all its notes.
        let bytes = [
            (0, vec![0x90, 60, 100, 0x90, 64, 100]),
            (100, vec![0xe0, 0, 96]),
            (200, vec![0xe0, 127, 127]),
            (400, vec![0x80, 60, 0, 0x80, 64, 0]),
        ];
        for n in record(Zones::default(), &bytes)? {
            let pitch = [0.2, 0.3, 0.6].map(|t| n.expression.at(Lane::Pitch, t).round());
            assert_eq!(pitch, [0., 100., 200.]);
        }
        Ok(())
    }

    #[test]
    fn files_carry_the_curves_of_every_note_when_asked() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut s = Sequence::new(120, 2);
        s.notes = record(Zones::mpe(), &glide())?;
        // Two notes on neighbouring keys that bend apart.
        for (key, to) in [(50, 1200), (51, -4800)] {
            let mut n = s.notes[1];
            (n.tick, n.key, n.expression) = (1000, key, Default::default());
            n.expression
                .draw(Lane::Pitch, vec![(0, -to / 4), (60_000, to)]);
            n.expression.draw(Lane::Timbre, vec![(0, -500)]);
            s.notes.push(n);
        }
        s.tidy();
        assert!(s.valid());
        let path = dir.path().join("mpe.mid");
        write_sequence_as(&path, &s, Some(Zone::default()))?;
        // The file says that it has a zone, so nothing has to be told.
        let read = read_sequence(&path, 120)?;
        assert_eq!(read.parts.len(), 1);
        let back = &read.parts[0].notes;
        let plain = |n: &Note| (n.tick, n.key, n.len, n.velocity);
        assert_eq!(
            back.iter().map(plain).collect::<Vec<_>>(),
            s.notes.iter().map(plain).collect::<Vec<_>>()
        );
        for (a, b) in s.notes.iter().zip(back) {
            for (lane, near) in [
                (Lane::Pitch, 25.),
                (Lane::Pressure, 20.),
                (Lane::Timbre, 20.),
            ] {
                for i in 1..40 {
                    let t = i as f64 / 40.;
                    let (x, y) = (a.expression.at(lane, t), b.expression.at(lane, t));
                    assert!(
                        (x - y).abs() <= near,
                        "key {} {lane:?} {x} {y} at {t}",
                        a.key
                    );
                }
            }
        }
        // Read as something else, every channel is a part of the same bend.
        let flat = read_sequence_as(
            &path,
            120,
            Some(Zones {
                each: 12,
                ..Zones::default()
            }),
        )?;
        let x = flat.parts[0].notes[0].expression;
        assert!((x.at(Lane::Pitch, 500. / 960.) - 50.).abs() < 4.);
        // Without being asked, nothing of it is written.
        let path = dir.path().join("plain.mid");
        write_sequence(&path, &s)?;
        let read = read_sequence(&path, 120)?;
        assert!(read.parts[0]
            .notes
            .iter()
            .all(|n| n.expression == Default::default()));
        Ok(())
    }

    #[test]
    fn raw_stream_handles_running_status_realtime_and_sysex() {
        let mut p = Parser::default();
        let bytes = [
            60, 0x91, 60, 0xF8, 100, 64, 90, 0xF0, 1, 2, 0xF7, 5, 6, 0xC0, 3, 0xB2, 74, 9, 0x81,
            60, 0,
        ];
        let got: Vec<_> = bytes.iter().filter_map(|&b| p.feed(b)).collect();
        assert_eq!(
            got,
            [
                LiveMidi::On {
                    channel: 1,
                    key: 60,
                    velocity: 100
                },
                LiveMidi::On {
                    channel: 1,
                    key: 64,
                    velocity: 90
                },
                LiveMidi::Control {
                    channel: 2,
                    control: 74,
                    value: 9
                },
                LiveMidi::Off {
                    channel: 1,
                    key: 60
                },
            ]
        );
    }

    #[test]
    fn recorder_sustains_retriggers_and_closes_held_notes() -> Result<()> {
        let mut r = Recorder::default();
        let on = |key| LiveMidi::On {
            channel: 0,
            key,
            velocity: 80,
        };
        let off = |key| LiveMidi::Off { channel: 0, key };
        let pedal = |value| LiveMidi::Control {
            channel: 0,
            control: 64,
            value,
        };
        r.event(0, pedal(127))?;
        r.event(0, on(60))?;
        r.event(10, off(60))?;
        r.event(50, on(60))?;
        r.event(60, off(60))?;
        r.event(90, pedal(0))?;
        r.event(100, on(64))?;
        r.event(105, off(99))?;
        let lengths: Vec<_> = r
            .finish(400)
            .iter()
            .map(|(_, n)| (n.tick, n.key, n.len))
            .collect();
        assert_eq!(lengths, [(0, 60, 50), (50, 60, 40), (100, 64, 300)]);
        Ok(())
    }

    #[test]
    fn input_worker_delivers_and_reports_disconnect() -> Result<()> {
        struct Port(Vec<io::Result<Vec<u8>>>);
        impl Read for Port {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                let data = self.0.remove(0)?;
                buf[..data.len()].copy_from_slice(&data);
                Ok(data.len())
            }
        }
        let input = MidiInput::start(
            "test".into(),
            Port(vec![
                Err(io::ErrorKind::WouldBlock.into()),
                Ok(vec![0x90, 60]),
                Ok(vec![]),
                Ok(vec![77]),
                Err(io::ErrorKind::NotFound.into()),
            ]),
        )?;
        let start = Instant::now();
        while input.connected() && start.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(!input.connected());
        let events = input.drain();
        assert_eq!(events.len(), 1);
        assert_eq!(
            events[0].1,
            LiveMidi::On {
                channel: 0,
                key: 60,
                velocity: 77
            }
        );
        Ok(())
    }
}

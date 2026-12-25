// SPDX-License-Identifier: GPL-3.0-or-later
//! MIDI files and hardware input. Classic uses one 4/4 bar of sixteenth-note
//! triggers. Sequences keep full note timing. MIDI files stay separate from
//! project saves.
use super::*;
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

pub fn write_midi(path: &Path, bpm: u32, notes: &[(u8, u8, u8)]) -> Result<()> {
    ensure!(
        path.extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("mid") || s.eq_ignore_ascii_case("midi")),
        "Use .mid or .midi"
    );
    ensure!(
        (30..=300).contains(&bpm) && !notes.is_empty() && edits::valid_notes(notes),
        "Add notes before exporting MIDI"
    );
    let mut file = Smf::new(Header::new(
        Format::SingleTrack,
        Timing::Metrical(480.into()),
    ));
    let mut track = vec![TrackEvent {
        delta: 0.into(),
        kind: TrackEventKind::Meta(MetaMessage::Tempo(((60_000_000 + bpm / 2) / bpm).into())),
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
    Control {
        channel: u8,
        control: u8,
        value: u8,
    },
}

struct Held {
    channel: u8,
    note: Note,
    // Key is up but the sustain pedal keeps it sounding.
    sustained: bool,
}

/// Pairs attacks with releases, including the sustain pedal.
#[derive(Default)]
pub struct Recorder {
    held: Vec<Held>,
    pedal: u16,
    bend: [i16; 16],
    notes: Vec<(u8, Note)>,
}
impl Recorder {
    fn close(&mut self, tick: u32, done: impl Fn(&Held) -> bool) {
        let notes = &mut self.notes;
        self.held.retain(|h| {
            let end = done(h);
            if end {
                let mut note = h.note;
                note.len = tick.saturating_sub(note.tick).max(1);
                notes.push((h.channel, note));
            }
            !end
        });
    }
    pub fn event(&mut self, tick: u32, message: LiveMidi) -> Result<()> {
        match message {
            LiveMidi::Bend { channel, value } => {
                let cents = (i32::from(value) * 200 / 8192).clamp(-200, 200) as i16;
                self.bend[channel as usize] = cents;
                for h in self.held.iter_mut().filter(|h| h.channel == channel) {
                    h.note.expression.slide = cents - h.note.expression.cents;
                }
            }
            LiveMidi::Pressure {
                channel,
                key,
                value,
            } => {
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
                self.held.push(Held {
                    channel,
                    note: Note {
                        expression: super::sequence::Expression {
                            cents: self.bend[channel as usize],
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
                    let mut h = self.held.remove(i);
                    h.note.len = tick.saturating_sub(h.note.tick).max(1);
                    self.notes.push((channel, h.note));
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
            LiveMidi::Control { .. } => {}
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

pub struct ImportedMidi {
    /// Melodic channels first, then percussion on channel 10.
    pub parts: Vec<Sequence>,
    /// Tempo written in the file. Notes always follow the requested tempo.
    pub bpm: Option<u32>,
    pub tempo_changes: bool,
}

/// Read all notes of a type 0 or 1 file as 4/4 bars at `bpm`.
pub fn read_sequence(path: &Path, bpm: u32) -> Result<ImportedMidi> {
    const LIMIT: u64 = 4 << 20;
    ensure!(path.is_file(), "Select a regular MIDI file");
    ensure!((30..=300).contains(&bpm), "Tempo outside range");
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
    let mut notes = vec![];
    for track in file.tracks {
        let mut recorder = Recorder::default();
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
                    recorder.event(tick, message)?;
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
            .filter(|(channel, n)| (*channel == 9) == drums && n.tick < end)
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
        bpm: tempo
            .first()
            .filter(|t| t.1 > 0)
            .map(|t| (60_000_000 + t.1 / 2) / t.1),
        tempo_changes: tempo.windows(2).any(|w| w[0].1 != w[1].1),
    })
}

/// Write straight note times. Swing, groove, note effects and operators are
/// playback settings and stay out. So do muted notes.
pub fn write_sequence(path: &Path, seq: &Sequence) -> Result<()> {
    ensure!(
        path.extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("mid") || s.eq_ignore_ascii_case("midi")),
        "Use .mid or .midi"
    );
    ensure!(
        seq.valid() && !seq.notes.is_empty(),
        "Add notes before exporting MIDI"
    );
    let channel: u8 = if seq.instrument == Instrument::Drums {
        9
    } else {
        0
    };
    // Releases sort before attacks so a repeated key retriggers.
    let mut events: Vec<(u32, u8, u8)> = vec![];
    for n in seq.notes.iter().filter(|n| !n.ops.mute) {
        events.push((n.tick, n.velocity, n.key));
        events.push((n.tick + n.len, 0, n.key));
    }
    events.sort_unstable();
    let mut track = vec![
        TrackEvent {
            delta: 0.into(),
            kind: TrackEventKind::Meta(MetaMessage::Tempo(
                ((60_000_000 + seq.bpm / 2) / seq.bpm).into(),
            )),
        },
        TrackEvent {
            delta: 0.into(),
            kind: TrackEventKind::Meta(MetaMessage::TimeSignature(4, 2, 24, 8)),
        },
    ];
    let mut last = 0;
    for (tick, velocity, key) in events {
        let key = key.into();
        let message = if velocity > 0 {
            MidiMessage::NoteOn {
                key,
                vel: velocity.into(),
            }
        } else {
            MidiMessage::NoteOff { key, vel: 0.into() }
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

/// Transport of another device. A tick is a 24th of a beat, and positions
/// count sixteenth notes from the start of the song.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Beat {
    Tick,
    Start,
    Continue,
    Stop,
    Position(u16),
}
/// Picks the transport out of the same byte stream. Realtime bytes may stand
/// between any others.
#[derive(Default)]
struct Wire {
    /// Data bytes of a song position still to come, and the first of them.
    left: u8,
    low: u8,
}
impl Wire {
    fn feed(&mut self, byte: u8) -> Option<Beat> {
        match byte {
            0xF8 => return Some(Beat::Tick),
            0xFA => return Some(Beat::Start),
            0xFB => return Some(Beat::Continue),
            0xFC => return Some(Beat::Stop),
            0xF9.. => {}
            0xF2 => self.left = 2,
            0x80.. => self.left = 0,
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
struct Parser {
    status: u8,
    data: [u8; 2],
    count: usize,
}
impl Parser {
    fn feed(&mut self, byte: u8) -> Option<LiveMidi> {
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
            0x8 => Some(LiveMidi::Off { channel, key: a }),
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
        let stop = Arc::new(AtomicBool::new(false));
        let lost = Arc::new(AtomicBool::new(false));
        let (quit, full) = (stop.clone(), lost.clone());
        let worker = std::thread::Builder::new()
            .name("midi-input".into())
            .spawn(move || {
                let mut parser = Parser::default();
                let mut wire = Wire::default();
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
                            for m in buf[..n].iter().filter_map(|&b| parser.feed(b)) {
                                if tx.try_send((now, m)).is_err() {
                                    full.store(true, Relaxed);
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
        assert_eq!((read.bpm, read.tempo_changes), (Some(97), false));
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

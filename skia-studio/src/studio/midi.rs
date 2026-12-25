// SPDX-License-Identifier: GPL-3.0-or-later
//! Note tools, MIDI files and hardware input for the selected track.
use super::*;
use crate::session::{
    midi_inputs, read_sequence, sequence_track, write_sequence, Instrument, LiveMidi, MidiInput,
    Recorder, Sample, Sequence, BAR, MAX_BARS, STEP,
};
use std::time::Duration;

const GRIDS: [(u32, &str); 6] = [
    (480, "1/4"),
    (240, "1/8"),
    (160, "1/8 T"),
    (120, "1/16"),
    (80, "1/16 T"),
    (60, "1/32"),
];
const LENGTHS: [(u32, &str); 8] = [
    (60, "1/32"),
    (120, "1/16"),
    (240, "1/8"),
    (480, "1/4"),
    (960, "1/2"),
    (BAR, "1 bar"),
    (BAR * 2, "2 bars"),
    (BAR * 4, "4 bars"),
];
const VOICES: [Voice; 4] = [Voice::Sine, Voice::Triangle, Voice::Saw, Voice::Square];
const TARGETS: [(Target, &str); 4] = [
    (Target::Volume, "Volume"),
    (Target::Pan, "Pan"),
    (Target::Cutoff, "Cutoff"),
    (Target::Master, "Master"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum Target {
    Volume,
    Pan,
    Cutoff,
    Master,
}

struct Take {
    recorder: Recorder,
    began: Instant,
    // Timeline position when recording began.
    anchor: u64,
    bpm: u32,
    // Playback started with the take. Its own stop also ends the take.
    synced: bool,
    aligned: bool,
    looping: bool,
}
impl Take {
    fn bar(&self) -> f64 {
        RATE as f64 * 240. / self.bpm as f64
    }
    // Start on a bar line so quantizing follows the timeline grid.
    fn origin(&self) -> (u64, u32) {
        let bar = ((self.anchor + 1) as f64 / self.bar()).floor();
        let frame = (bar * self.bar()).round() as u64;
        let rest = self.anchor.saturating_sub(frame) as f64;
        (frame, (rest / self.bar() * BAR as f64).round() as u32)
    }
    fn tick(&self, at: Instant) -> u32 {
        let elapsed = at.saturating_duration_since(self.began).as_secs_f64();
        let ticks = elapsed * RATE as f64 / self.bar() * BAR as f64;
        self.origin().1 + ticks.round().min((MAX_BARS * BAR) as f64) as u32
    }
    fn frame(&self, at: Instant) -> u64 {
        let elapsed = at.saturating_duration_since(self.began).as_secs_f64();
        self.anchor + (elapsed * RATE as f64) as u64
    }
}

pub(super) struct MidiState {
    monitor: bool,
    pub(super) idle_cue: Option<audio::audition::Cue>,
    expression: bool,
    selected: usize,
    page: u32,
    low: u8,
    velocity: u8,
    length: usize,
    grid: usize,
    // Last note added, as (tick, key). Velocity and length also adjust it.
    last: Option<(u32, u8)>,
    input: Option<MidiInput>,
    pub(super) port: Option<PathBuf>,
    take: Option<Take>,
    target: usize,
    learning: bool,
    pub(super) map: Vec<(u8, Target)>,
    // One undo step per continuous controller move.
    gesture: Option<(u64, Target)>,
    busy: bool,
    rebuild_at: Option<Instant>,
}
impl Default for MidiState {
    fn default() -> Self {
        Self {
            monitor: false,
            idle_cue: None,
            expression: false,
            selected: 0,
            page: 0,
            low: 60,
            velocity: 96,
            length: 1,
            grid: 3,
            last: None,
            input: None,
            port: None,
            take: None,
            target: 0,
            learning: false,
            map: vec![(7, Target::Volume), (10, Target::Pan), (74, Target::Cutoff)],
            gesture: None,
            busy: false,
            rebuild_at: None,
        }
    }
}

fn cycle(index: usize, count: usize, delta: i32) -> usize {
    (index as i64 + delta as i64).rem_euclid(count as i64) as usize
}
fn shift(value: u32, delta: i32, step: i32, low: i32, high: i32) -> u32 {
    (value as i32 + delta * step).clamp(low, high) as u32
}
fn key_name(key: u8) -> String {
    const NAMES: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    format!("{}{}", NAMES[key as usize % 12], key as i32 / 12 - 1)
}
fn short_name(name: &str) -> String {
    name.chars().take(80).collect()
}

impl Studio {
    /// First bar shown and lowest key shown in the note grid.
    pub fn midi_recording(&self) -> bool {
        self.midi.take.is_some()
    }
    pub(super) fn midi_window(&self) -> (u32, u8) {
        if self.now.session.tracks.is_empty() {
            return (0, 60);
        }
        let bars = self.now.session.tracks[self.now.track]
            .lane
            .sequence
            .as_ref()
            .map_or(1, |s| s.bars);
        (self.midi.page.min(bars - 1), self.midi.low)
    }
    /// Keep frames coming while hardware or a pending change needs attention.
    pub(super) fn midi_active(&self) -> bool {
        self.midi.input.is_some() || self.midi.rebuild_at.is_some()
    }

    pub(super) fn midi_tools(&self) -> Vec<crate::bridge::Tool> {
        if self.now.session.tracks.is_empty() {
            return vec![tool("Instrument", "New sequence", "Create", false)];
        }
        let m = &self.midi;
        let lane = &self.now.session.tracks[self.now.track].lane;
        if m.expression {
            return self.expression_tools();
        }
        let seq = lane.sequence.as_ref();
        let notes = seq.is_some() || !lane.notes.is_empty();
        let bars = seq.map_or(1, |s| s.bars);
        let (page, low) = self.midi_window();
        let shown = |s: String| if notes { s } else { "-".into() };
        let sampler = seq.filter(|s| s.instrument == Instrument::Sampler);
        let (voice, sound) = match (sampler.and_then(|s| s.sample), seq) {
            (Some(s), _) => ("Root key", key_name(s.root)),
            (None, Some(s)) if s.instrument == Instrument::Drums => ("Voice", "GM kit".into()),
            _ => ("Voice", shown(format!("{:?}", lane.voice))),
        };
        let ms = |value: Option<u16>| shown(value.map_or("Auto".into(), |v| format!("{v} ms")));
        let target = TARGETS[m.target];
        let mapped = m.map.iter().find(|x| x.1 == target.0);
        vec![
            tool("Sequence", "New sequence", "+ / Detail", false),
            tool("Sequence", "Bars", shown(bars.to_string()), bars > 1),
            tool(
                "Sequence",
                "View bar",
                shown(format!("{}/{bars}", page + 1)),
                page > 0,
            ),
            tool(
                "Sequence",
                "Octaves",
                format!("{}-{}", key_name(low), key_name(low + 11)),
                low != 60,
            ),
            tool("Notes", "Quantize", GRIDS[m.grid].1, false),
            tool(
                "Notes",
                "Swing",
                shown(format!("{}%", lane.swing)),
                notes && lane.swing > 0,
            ),
            tool("Notes", "Velocity", m.velocity, false),
            tool("Notes", "Note length", LENGTHS[m.length].1, false),
            tool(
                "Instrument",
                "Instrument",
                match seq {
                    Some(s) => format!("{:?}", s.instrument),
                    None if notes => "Synth".into(),
                    None => "Make sampler".into(),
                },
                seq.is_some_and(|s| s.instrument != Instrument::Synth),
            ),
            tool("Instrument", voice, sound, false),
            tool("Instrument", "Attack", ms(seq.map(|s| s.attack)), false),
            tool("Instrument", "Release", ms(seq.map(|s| s.release)), false),
            tool(
                "MIDI",
                "MIDI input",
                m.input.as_ref().map_or("Off".into(), |i| {
                    i.name.chars().take(12).collect::<String>()
                }),
                m.input.is_some(),
            ),
            tool(
                "MIDI",
                "Record / cue",
                if m.take.is_some() {
                    "Recording"
                } else if m.monitor {
                    "Cue on"
                } else {
                    "Ready"
                },
                m.take.is_some(),
            ),
            tool(
                "MIDI",
                "CC learn",
                match (m.learning, mapped) {
                    (true, _) => "Move a knob".to_string(),
                    (false, Some((cc, _))) => format!("{} {cc}", target.1),
                    _ => target.1.to_string(),
                },
                m.learning,
            ),
            tool("MIDI", "Export MIDI", ".mid", false),
        ]
    }

    // Commit one undoable change to the selected track.
    fn expression_tools(&self) -> Vec<crate::bridge::Tool> {
        let lane = &self.now.session.tracks[self.now.track].lane;
        let seq = lane.sequence.as_ref();
        let count = seq.map_or(lane.notes.len(), |s| s.notes.len());
        let k = self.midi.selected.min(count.saturating_sub(1));
        let n = seq.and_then(|s| s.notes.get(k).copied()).or_else(|| {
            lane.notes
                .get(k)
                .map(|&(step, key, velocity)| session::Note {
                    tick: step as u32 * STEP,
                    key,
                    velocity,
                    len: STEP,
                    expression: Default::default(),
                })
        });
        let value = |v: Option<i32>| v.map_or("—".into(), |v| v.to_string());
        vec![
            tool("Detail", "Back", "MIDI", false),
            tool(
                "Detail",
                "Event",
                format!("{}/{}", (k + 1).min(count), count),
                false,
            ),
            tool(
                "Detail",
                "Key",
                n.map_or("—".into(), |n| key_name(n.key)),
                false,
            ),
            tool(
                "Detail",
                "Velocity",
                value(n.map(|n| n.velocity as i32)),
                false,
            ),
            tool(
                "Timing",
                "Start • tick",
                value(n.map(|n| n.tick as i32)),
                false,
            ),
            tool(
                "Timing",
                "Length • tick",
                value(n.map(|n| n.len as i32)),
                false,
            ),
            tool("Timing", "Length • step", "±120", false),
            tool("Timing", "Offset offbeats", "±5 ticks", false),
            tool(
                "Expression",
                "Pan",
                value(n.map(|n| n.expression.pan as i32)),
                false,
            ),
            tool(
                "Expression",
                "Tune • cents",
                value(n.map(|n| n.expression.cents as i32)),
                false,
            ),
            tool(
                "Expression",
                "Slide • cents",
                value(n.map(|n| n.expression.slide as i32)),
                false,
            ),
            tool(
                "Expression",
                "End gain • %",
                value(n.map(|n| 100 + n.expression.pressure as i32)),
                false,
            ),
            tool(
                "Synth",
                "Second sine",
                format!("{}%", seq.map_or(0, |s| s.osc_mix)),
                false,
            ),
            tool(
                "Synth",
                "Interval",
                seq.map_or(0, |s| s.osc_interval),
                false,
            ),
            tool(
                "Synth",
                "Phase mod",
                format!("{}%", seq.map_or(0, |s| s.fm)),
                false,
            ),
            tool("Synth", "Reset note", "Expression", false),
        ]
    }
    fn expression_tool(&mut self, i: usize, d: i32) -> Result<()> {
        if i == 0 {
            self.midi.expression = false;
            return Ok(());
        }
        let seq = self.now.session.tracks[self.now.track].sequence()?;
        let mut k = self.midi.selected.min(seq.notes.len().saturating_sub(1));
        if i == 1 {
            k = cycle(k, seq.notes.len().max(1), d);
            self.midi.selected = k;
            if let Some(n) = seq.notes.get(k) {
                self.midi.page = n.tick / BAR;
                self.midi.low = (n.key / 12 * 12).min(116);
            }
            return Ok(());
        }
        self.midi.last = None;
        self.midi_edit("Note detail updated", |s| {
            let end = s.ticks();
            if i == 7 {
                for n in &mut s.notes {
                    if ((n.tick + STEP / 2) / STEP) % 2 == 1 {
                        n.tick = shift(n.tick, d, 5, 0, (end - n.len) as i32);
                    }
                }
                s.tidy();
                return Ok(());
            }
            if (12..=14).contains(&i) {
                ensure!(s.instrument == Instrument::Synth, "Select a synth track");
                match i {
                    12 => s.osc_mix = (s.osc_mix as i32 + 5 * d).clamp(0, 100) as u8,
                    13 => s.osc_interval = (s.osc_interval as i32 + d).clamp(-24, 24) as i8,
                    _ => s.fm = (s.fm as i32 + 5 * d).clamp(0, 100) as u8,
                }
                return Ok(());
            }
            let n = s.notes.get_mut(k).context("Add a note first")?;
            let x = &mut n.expression;
            match i {
                2 => n.key = (n.key as i32 + d).clamp(0, 127) as u8,
                3 => n.velocity = (n.velocity as i32 + d).clamp(1, 127) as u8,
                4 => n.tick = shift(n.tick, d, 1, 0, (end - n.len) as i32),
                5 | 6 => {
                    n.len = shift(
                        n.len,
                        d,
                        if i == 5 { 1 } else { STEP as i32 },
                        1,
                        (end - n.tick) as i32,
                    )
                }
                8 => x.pan = (x.pan as i32 + d * 5).clamp(-100, 100) as i8,
                9 => x.cents = (x.cents as i32 + d).clamp(-100, 100) as i16,
                10 => x.slide = (x.slide as i32 + d * 25).clamp(-1200, 1200) as i16,
                11 => x.pressure = (x.pressure as i32 + d * 5).clamp(-100, 100) as i8,
                15 => *x = Default::default(),
                _ => {}
            }
            let at = (n.tick, n.key);
            ensure!(
                !s.notes
                    .iter()
                    .enumerate()
                    .any(|(j, n)| j != k && (n.tick, n.key) == at),
                "This note already exists"
            );
            s.tidy();
            k = s
                .notes
                .iter()
                .position(|n| (n.tick, n.key) == at)
                .unwrap_or(0);
            Ok(())
        })?;
        self.midi.selected = k;
        Ok(())
    }
    fn midi_apply(
        &mut self,
        status: &str,
        change: impl FnOnce(&mut Session, usize) -> Result<()>,
    ) -> Result<()> {
        let base = self.now.clone();
        let end = self.now.session.end();
        if let Err(e) = change(&mut self.now.session, self.now.track) {
            self.now = base;
            return Err(e);
        }
        let clips = self.now.session.tracks[self.now.track].lane.clips.len();
        self.now.clip = self.now.clip.min(clips - 1);
        if self.span == end {
            self.span = self.now.session.end();
        }
        self.commit(base);
        self.rebuild()?;
        self.status = status.into();
        Ok(())
    }
    fn midi_edit(
        &mut self,
        status: &str,
        change: impl FnOnce(&mut Sequence) -> Result<()>,
    ) -> Result<()> {
        let track = &self.now.session.tracks[self.now.track];
        let before = track.sequence()?;
        let (voice, swing) = (track.lane.voice, track.lane.swing);
        let mut seq = before.clone();
        change(&mut seq)?;
        if seq == before {
            self.status = "Nothing to change".into();
            return Ok(());
        }
        self.midi_apply(status, |s, i| s.resequence(i, seq, voice, swing))
    }
    fn midi_sound(&mut self, voice: Voice, swing: u8) -> Result<()> {
        let lane = &self.now.session.tracks[self.now.track].lane;
        if (lane.voice, lane.swing) == (voice, swing) {
            return Ok(());
        }
        // Classic patterns stay classic until an edit needs more than one bar.
        let notes = lane.sequence.is_none().then(|| lane.notes.clone());
        self.midi_apply("Sound updated", |s, i| match notes {
            Some(notes) => s.revoice(i, notes, voice, swing),
            None => {
                let seq = s.tracks[i].sequence()?;
                s.resequence(i, seq, voice, swing)
            }
        })
    }
    // Change the note just added, if it is still on the selected track.
    fn midi_adjust(&mut self) -> Result<()> {
        let (velocity, length) = (self.midi.velocity, LENGTHS[self.midi.length].0);
        let Some((tick, key)) = self.midi.last else {
            return Ok(());
        };
        let found = self.now.session.tracks[self.now.track]
            .lane
            .sequence
            .as_ref()
            .and_then(|s| s.notes.iter().position(|n| (n.tick, n.key) == (tick, key)));
        let Some(k) = found else { return Ok(()) };
        self.midi_edit("Last note updated", |s| {
            let end = s.ticks();
            let n = &mut s.notes[k];
            n.velocity = velocity;
            n.len = length.min(end - n.tick);
            Ok(())
        })
    }

    pub(super) fn midi_tool(&mut self, index: usize, delta: i32) -> Result<()> {
        if delta == 0 {
            return Ok(());
        }
        self.release()?;
        ensure!(
            index == 13 || self.midi.take.is_none(),
            "Stop MIDI recording first"
        );
        let d = delta.signum();
        let i = self.now.track;
        if self.midi.expression && !self.now.session.tracks.is_empty() {
            return self.expression_tool(index, d);
        }
        if index == 0 && d < 0 && !self.now.session.tracks.is_empty() {
            self.midi.expression = true;
            self.midi.selected = 0;
            self.status = "Note detail • select by event number • one tick is 1/480 beat".into();
            return Ok(());
        }
        if index == 0 {
            let seq = Sequence::new(self.now.session.section(self.cursor).bpm, 1);
            self.add_track(sequence_track("Sequence".into(), seq, Voice::Saw, 0, &[])?)?;
            self.midi.page = 0;
            self.midi.last = None;
            self.tab = Tab::Notes;
            self.status = "Sequence added • click grid to write notes • F4 edits settings".into();
            return Ok(());
        }
        let lane = &self
            .now
            .session
            .tracks
            .get(i)
            .context("Select a track")?
            .lane;
        let (voice, swing) = (lane.voice, lane.swing);
        match index {
            1 => self.midi_edit("Sequence length changed", |s| {
                s.resize(shift(s.bars, d, 1, 1, MAX_BARS as i32));
                Ok(())
            })?,
            2 => {
                let bars = lane.sequence.as_ref().map_or(1, |s| s.bars);
                let page = self.midi_window().0;
                self.midi.page = shift(page, d, 1, 0, bars as i32 - 1);
            }
            3 => self.midi.low = shift(self.midi.low as u32, d, 12, 0, 116) as u8,
            4 if d < 0 => {
                self.midi.grid = cycle(self.midi.grid, GRIDS.len(), 1);
                self.status = format!("Quantize grid {}", GRIDS[self.midi.grid].1);
            }
            4 => {
                let (grid, name) = GRIDS[self.midi.grid];
                self.midi_edit(&format!("Notes quantized to {name}"), |s| {
                    s.quantize(grid);
                    Ok(())
                })?
            }
            5 => {
                let swing = shift(swing as u32, d, 5, 0, 60) as u8;
                self.midi_sound(voice, swing)?
            }
            6 => {
                self.midi.velocity = shift(self.midi.velocity as u32, d, 8, 1, 127) as u8;
                self.midi_adjust()?
            }
            7 => {
                self.midi.length =
                    shift(self.midi.length as u32, d, 1, 0, LENGTHS.len() as i32 - 1) as usize;
                self.midi_adjust()?
            }
            8 if lane.sequence.is_none() && lane.notes.is_empty() => self.midi_sampler()?,
            8 => self.midi_edit("Instrument changed", |s| {
                let kinds = [Instrument::Synth, Instrument::Drums, Instrument::Sampler];
                let count = if s.sample.is_some() { 3 } else { 2 };
                let now = kinds.iter().position(|k| *k == s.instrument).unwrap_or(0);
                s.instrument = kinds[cycle(now, count, d)];
                Ok(())
            })?,
            9 => match lane.sequence.as_ref().map(|s| s.instrument) {
                Some(Instrument::Sampler) => self.midi_edit("Root key changed", |s| {
                    if let Some(x) = &mut s.sample {
                        x.root = shift(x.root as u32, d, 1, 0, 127) as u8;
                    }
                    Ok(())
                })?,
                Some(Instrument::Drums) => {
                    self.status = "The drum kit follows General MIDI keys from C2".into()
                }
                _ => {
                    let now = VOICES.iter().position(|v| *v == voice).unwrap_or(0);
                    let voice = VOICES[cycle(now, VOICES.len(), d)];
                    self.midi_sound(voice, swing)?
                }
            },
            10 => self.midi_edit("Attack changed", |s| {
                let step = if s.attack as i32 + d > 50 { 25 } else { 4 };
                s.attack = shift(s.attack as u32, d, step, 0, 2000) as u16;
                Ok(())
            })?,
            11 => self.midi_edit("Release changed", |s| {
                let step = if s.release as i32 + d > 200 { 100 } else { 20 };
                s.release = shift(s.release as u32, d, step, 0, 5000) as u16;
                Ok(())
            })?,
            12 if d < 0 => {
                self.midi_silence();
                self.sync.disconnect();
                self.midi.input = None;
                self.midi.port = None;
                self.midi.learning = false;
                self.status = "MIDI input closed".into();
            }
            12 => self.midi_open()?,
            13 if d < 0 && self.midi.take.is_none() => {
                if self.midi.monitor {
                    self.midi_silence();
                    self.status = "MIDI cue off".into();
                } else {
                    if self.midi.input.is_none() {
                        self.midi_open()?;
                    }
                    if self.play.is_none() {
                        self.midi.idle_cue = Some(audio::audition::Cue::open(&self.panel.io)?);
                    }
                    self.midi.monitor = true;
                    self.status =
                        "MIDI cue on   •   Monitor tone only   •   Right-click to turn off".into();
                }
            }
            13 => {
                if self.midi.take.is_some() {
                    self.midi_finish()?
                } else {
                    self.midi_record()?
                }
            }
            14 if d < 0 => {
                self.midi.learning = false;
                self.midi.target = cycle(self.midi.target, TARGETS.len(), 1);
            }
            14 => {
                if !self.midi.learning && self.midi.input.is_none() {
                    self.midi_open()?
                }
                self.midi.learning = !self.midi.learning;
                self.status = if self.midi.learning {
                    format!("Move a controller for {}", TARGETS[self.midi.target].1)
                } else {
                    "Controller learning cancelled".into()
                };
            }
            15 => {
                let seq = self.now.session.tracks[i].sequence()?;
                ensure!(!seq.notes.is_empty(), "Add notes before exporting MIDI");
                let path = output_path("mid")?;
                write_sequence(&path, &seq)?;
                self.status = format!(
                    "MIDI exported   •   {}",
                    path.file_name().unwrap_or_default().to_string_lossy()
                );
            }
            _ => {}
        }
        Ok(())
    }

    // Turn the selected audio clip into a playable instrument on a new track.
    fn midi_sampler(&mut self) -> Result<()> {
        let track = &self.now.session.tracks[self.now.track];
        let source = track.excerpt(self.now.clip)?;
        let mut seq = Sequence::new(self.now.session.section(self.cursor).bpm, 1);
        seq.instrument = Instrument::Sampler;
        seq.sample = Some(Sample {
            len: source.len() as u64 / 2,
            root: 60,
        });
        let name = short_name(&format!("Sampler {}", track.lane.name));
        let t = sequence_track(name, seq, Voice::Sine, 0, &source)?;
        self.add_track(t)?;
        self.midi.page = 0;
        self.midi.last = None;
        self.status = "Sampler added. C4 plays the clip at its original pitch".into();
        Ok(())
    }

    pub(super) fn midi_note(&mut self, step: u8, pitch: u8) -> Result<()> {
        ensure!(self.midi.take.is_none(), "Stop MIDI recording first");
        ensure!(step < 16 && pitch < 128, "Choose a note on the grid");
        let (velocity, length) = (self.midi.velocity, LENGTHS[self.midi.length].0);
        let lane = &self.now.session.tracks[self.now.track].lane;
        // One-step edits keep a classic bar classic.
        if lane.sequence.is_none() && !lane.notes.is_empty() {
            let mut notes = lane.notes.clone();
            let (voice, swing) = (lane.voice, lane.swing);
            let found = notes.iter().position(|n| (n.0, n.1) == (step, pitch));
            if found.is_some() || length == STEP {
                if let Some(k) = found {
                    ensure!(notes.len() > 1, "Keep one note or mute this track");
                    notes.remove(k);
                } else {
                    notes.push((step, pitch, velocity));
                    notes.sort_unstable();
                }
                self.midi.last = found.is_none().then_some((step as u32 * STEP, pitch));
                return self.midi_apply("Pattern updated on every repeat", |s, i| {
                    s.revoice(i, notes, voice, swing)
                });
            }
        }
        let tick = self.midi_window().0 * BAR + step as u32 * STEP;
        let mut added = false;
        self.midi_edit("Sequence updated", |s| {
            added = s.toggle(tick, pitch, length, velocity)?;
            Ok(())
        })?;
        self.midi.last = added.then_some((tick, pitch));
        Ok(())
    }

    pub(super) fn midi_drop(&mut self, path: &Path) -> Result<()> {
        self.release()?;
        ensure!(self.midi.take.is_none(), "Stop MIDI recording first");
        let bpm = self.now.session.bpm;
        let file = read_sequence(path, bpm)?;
        ensure!(
            self.now.session.tracks.len() + file.parts.len() <= session::MAX_TRACKS,
            "Track limit reached"
        );
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        // Render every part before changing the session.
        let mut tracks = vec![];
        for seq in file.parts {
            let name = if seq.instrument == Instrument::Drums {
                format!("Drums {name}")
            } else {
                name.to_string()
            };
            tracks.push(sequence_track(short_name(&name), seq, Voice::Saw, 0, &[])?);
        }
        for t in tracks {
            self.add_track(t)?;
        }
        self.midi.page = 0;
        self.midi.last = None;
        self.status = match file.bpm {
            _ if file.tempo_changes => {
                format!("MIDI added at {bpm} BPM. Tempo changes in the file were not used")
            }
            Some(own) if own != bpm => format!("MIDI added at {bpm} BPM. The file says {own}"),
            _ => "MIDI added at the beginning of the timeline".into(),
        };
        Ok(())
    }

    // Open the first port, or the one after the current port.
    fn midi_silence(&mut self) {
        self.midi.monitor = false;
        self.midi.idle_cue = None;
        if let Some(play) = &self.play {
            play.cue.silence();
        }
    }
    fn midi_open(&mut self) -> Result<()> {
        let ports = midi_inputs();
        ensure!(!ports.is_empty(), "No MIDI input found in /dev/snd");
        let now = self
            .midi
            .port
            .as_ref()
            .and_then(|p| ports.iter().position(|x| x == p));
        let port = ports[now.map_or(0, |k| (k + 1) % ports.len())].clone();
        // Release the old port first. The same one may be opened again.
        self.midi_silence();
        self.sync.disconnect();
        self.midi.input = None;
        self.midi.port = Some(port.clone());
        let input = MidiInput::open(&port)?;
        self.status = format!("MIDI input {} is ready", input.name);
        self.midi.input = Some(input);
        Ok(())
    }

    fn midi_record(&mut self) -> Result<()> {
        ensure!(
            self.now.session.tracks.len() < session::MAX_TRACKS,
            "Track limit reached"
        );
        if self.midi.input.is_none() {
            self.midi_open()?
        }
        self.pause()?;
        // Notes past a loop point would land away from what was heard.
        let looping = std::mem::replace(&mut self.looping, false);
        let synced = self.start_playing().is_ok();
        if let Some(input) = &self.midi.input {
            input.drain();
            input.overflowed();
        }
        self.midi.learning = false;
        self.midi.take = Some(Take {
            recorder: Recorder::default(),
            began: Instant::now(),
            anchor: self.cursor,
            bpm: self.now.session.section(self.cursor).bpm,
            synced,
            aligned: false,
            looping,
        });
        self.status = if synced {
            "Recording MIDI   •   Record again or stop playback to finish"
        } else {
            "Recording MIDI without playback   •   Record again to finish"
        }
        .into();
        Ok(())
    }

    fn midi_finish(&mut self) -> Result<()> {
        let events = self
            .midi
            .input
            .as_ref()
            .map(MidiInput::drain)
            .unwrap_or_default();
        let Some(mut take) = self.midi.take.take() else {
            return Ok(());
        };
        self.looping |= take.looping;
        for (at, message) in events {
            let tick = take.tick(at);
            if take.recorder.event(tick, message).is_err() {
                break;
            }
        }
        let playback = self.pause();
        let (start, _) = take.origin();
        let now = take.tick(Instant::now());
        let notes = take.recorder.finish(now);
        if notes.is_empty() {
            self.status = "No MIDI notes received".into();
            return Ok(());
        }
        let limit = MAX_BARS * BAR;
        let end = notes.iter().map(|(_, n)| n.tick + n.len).max().unwrap_or(1);
        let mut seq = Sequence::new(take.bpm, end.min(limit).div_ceil(BAR));
        if notes.iter().all(|n| n.0 == 9) {
            seq.instrument = Instrument::Drums;
        }
        seq.notes = notes.into_iter().map(|n| n.1).collect();
        // Trims anything that crosses the length limit.
        seq.resize(seq.bars);
        seq.tidy();
        let count = seq.notes.len();
        let add = |a: &mut Self, seq: Sequence| -> Result<()> {
            let mut t = sequence_track("MIDI take".into(), seq, Voice::Saw, 0, &[])?;
            let clip = &mut t.lane.clips[0];
            ensure!(start + clip.len <= MAX_FRAMES, "Take exceeds the timeline");
            clip.start = start;
            a.add_track(t)
        };
        if let Err(e) = add(self, seq.clone()) {
            // Never lose a performance to a render or session limit.
            let path = output_path("mid")?;
            write_sequence(&path, &seq)?;
            return Err(e.context(format!("Take kept at {}", path.display())));
        }
        self.midi.page = 0;
        self.midi.last = None;
        playback.context("MIDI take retained despite playback error")?;
        self.status = format!("Recorded {count} MIDI notes on a new track");
        Ok(())
    }

    fn midi_control(&mut self, control: u8, value: u8) -> Result<()> {
        // Pedals and channel mode messages belong to notes, not to mixing.
        if self.now.session.tracks.is_empty() || control == 64 || control >= 120 {
            return Ok(());
        }
        if self.midi.learning {
            let (target, name) = TARGETS[self.midi.target];
            self.midi.map.retain(|m| m.0 != control && m.1 != target);
            self.midi.map.push((control, target));
            self.midi.learning = false;
            self.status = format!("Controller {control} now moves {name}");
            return Ok(());
        }
        let Some(&(_, target)) = self.midi.map.iter().find(|m| m.0 == control) else {
            return Ok(());
        };
        // The mouse owns the session until its drag ends.
        if self.drag.is_some() {
            return Ok(());
        }
        let x = value.min(127) as f64 / 127.;
        let fresh = self.midi.gesture != Some((self.now.id, target)) || self.saved == self.now.id;
        let base = fresh.then(|| self.now.clone());
        let s = &mut self.now.session;
        let lane = &mut s.tracks[self.now.track].lane;
        match target {
            Target::Volume => lane.volume = x,
            Target::Pan => lane.pan = ((value as f64 - 64.) / 63.).clamp(-1., 1.),
            Target::Master => s.master = x as f32,
            Target::Cutoff => {
                let Some(d) = lane.chain.iter_mut().find(|d| d.fx == Fx::Filter) else {
                    self.status = "Add a filter to use the cutoff controller".into();
                    return Ok(());
                };
                d.amount = (30. * (20000f64 / 30.).powf(x)).clamp(30., 20000.);
                // Playback restarts once, after the knob rests.
                self.midi.rebuild_at = Some(Instant::now() + Duration::from_millis(250));
            }
        }
        if let Some(base) = base {
            self.commit(base);
            self.midi.gesture = Some((self.now.id, target));
        }
        if target != Target::Cutoff {
            self.update_mix();
        }
        Ok(())
    }

    pub(super) fn midi_tick(&mut self) -> Result<()> {
        // A save that began since the last tick owns the current revision.
        let busy = self.busy();
        if busy && !self.midi.busy {
            self.midi.gesture = None;
        }
        self.midi.busy = busy;
        if let (Some(take), Some(play)) = (&mut self.midi.take, &self.play) {
            let position = play.position();
            if take.synced && !take.aligned && position > take.anchor {
                // Count from when audio really started moving.
                let heard = (position - take.anchor) as f64 / RATE as f64;
                let now = Instant::now();
                take.began = now
                    .checked_sub(Duration::from_secs_f64(heard))
                    .unwrap_or(now)
                    .max(take.began);
                take.aligned = true;
            }
        }
        let (events, connected, lost) = match &self.midi.input {
            Some(input) => {
                // Check first, so the final messages are still collected.
                let connected = input.connected();
                (input.drain(), connected, input.overflowed())
            }
            None => (vec![], true, false),
        };
        let mut full = None;
        if lost || !connected || self.midi.idle_cue.as_ref().is_some_and(|c| c.failed()) {
            self.midi_silence();
        }
        if self.midi.monitor && self.play.is_none() && self.midi.idle_cue.is_none() {
            match audio::audition::Cue::open(&self.panel.io) {
                Ok(c) => self.midi.idle_cue = Some(c),
                Err(e) => {
                    self.midi.monitor = false;
                    self.status = format!("MIDI cue stopped • {e}");
                }
            }
        }
        for (at, message) in events {
            if self.live.pads && !self.midi_recording() && !self.recording() && self.drag.is_none()
            {
                if let LiveMidi::On {
                    key: key @ 36..=51,
                    velocity: 1..,
                    ..
                } = message
                {
                    self.live.slot = (key - 36) as usize;
                    self.launch_tool(6, 1)?;
                }
            }
            if self.live.running {
                continue;
            }
            if self.midi.monitor {
                if let Some(cue) = self
                    .play
                    .as_mut()
                    .map(|p| &mut p.cue)
                    .or(self.midi.idle_cue.as_mut())
                {
                    if let Err(e) = cue.send(message) {
                        self.status = e.to_string();
                    }
                }
            }
            if let Some(take) = &mut self.midi.take {
                let tick = take.tick(at);
                if let Err(e) = take.recorder.event(tick, message) {
                    full.get_or_insert(e);
                }
            }
            if let LiveMidi::Control {
                channel,
                control,
                value,
            } = message
            {
                if self.sync.enabled() && channel == 15 && (16..32).contains(&control) {
                    continue;
                }
                self.midi_control(control, value)?;
            }
        }
        let now = Instant::now();
        // A new track must not appear under an active drag.
        if self.drag.is_none() {
            let ended = self.midi.take.as_ref().is_some_and(|t| {
                let frame = t.frame(now);
                let stopped = t.synced
                    && self.play.is_none()
                    && frame + RATE as u64 / 2 < self.now.session.end();
                stopped || frame + RATE as u64 * 20 > MAX_FRAMES || t.tick(now) >= MAX_BARS * BAR
            });
            if ended || full.is_some() || !connected {
                self.midi_finish()?;
            }
            if self.midi.rebuild_at.is_some_and(|at| now >= at) {
                self.midi.rebuild_at = None;
                if !self.live.running {
                    self.rebuild()?;
                }
            }
        }
        if !connected && self.midi.take.is_none() {
            self.midi_silence();
            self.sync.disconnect();
            self.midi.input = None;
            self.midi.learning = false;
            anyhow::bail!("MIDI input disconnected. Recorded notes are kept");
        }
        if let Some(e) = full {
            return Err(e);
        }
        ensure!(!lost, "MIDI input was too fast. Some messages were lost");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_detail_and_expression_survive_reopening() -> Result<()> {
        let mut app = Studio::new(None)?;
        app.midi_tool(0, -1)?;
        assert_eq!(app.midi_tools().len(), 16);
        for i in [5, 8, 9, 10, 11, 12, 13, 14] {
            app.midi_tool(i, 1)?;
        }
        let s = app.now.session.tracks[0].sequence()?;
        assert_eq!(s.notes[0].len, STEP + 1);
        assert_eq!(s.notes[0].expression.slide, 25);
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("expression.tcs");
        app.now.session.save(&path, false)?;
        assert_eq!(Session::open(&path)?.tracks[0].sequence()?, s);
        Ok(())
    }
    fn sequence(a: &Studio) -> &Sequence {
        a.now.session.tracks[a.now.track]
            .lane
            .sequence
            .as_ref()
            .unwrap()
    }

    #[test]
    fn tools_fit_the_panel_for_every_kind_of_track() -> Result<()> {
        let mut a = Studio::new(None)?;
        a.midi_tool(0, 1)?;
        for track in 0..a.now.session.tracks.len() {
            a.now.track = track;
            a.now.clip = 0;
            assert_eq!(a.midi_tools().len(), 16);
        }
        Ok(())
    }

    #[test]
    fn multi_bar_editing_and_undo() -> Result<()> {
        let mut a = Studio::new(None)?;
        let classic = a.now.session.tracks[0].lane.clone();
        // A one-step edit keeps the older format.
        a.midi_note(1, 61)?;
        assert!(a.now.session.tracks[0].lane.sequence.is_none());
        a.action(Undo)?;
        a.midi_tool(1, 1)?;
        assert_eq!(sequence(&a).bars, 2);
        assert_eq!(sequence(&a).notes.len(), classic.notes.len());
        a.midi_tool(2, 1)?;
        a.midi_tool(7, 1)?;
        a.midi_note(4, 72)?;
        let find = |a: &Studio| {
            sequence(a)
                .notes
                .iter()
                .find(|n| n.tick == BAR + STEP * 4 && n.key == 72)
                .copied()
        };
        assert_eq!(find(&a).unwrap().len, STEP * 2);
        a.midi_tool(6, 1)?;
        assert_eq!(find(&a).unwrap().velocity, 104);
        a.midi_note(5, 72)?;
        assert!(find(&a).is_none());
        for _ in 0..4 {
            a.action(Undo)?;
        }
        assert_eq!(a.now.session.tracks[0].lane, classic);
        Ok(())
    }

    #[test]
    fn sampler_from_clip_and_file_import() -> Result<()> {
        let mut a = Studio::new(None)?;
        a.now.track = 1;
        a.midi_tool(8, 1)?;
        assert_eq!(sequence(&a).instrument, Instrument::Sampler);
        a.midi_note(0, 60)?;
        a.midi_tool(9, 1)?;
        assert_eq!(sequence(&a).sample.unwrap().root, 61);
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("in.mid");
        let mut seq = Sequence::new(90, 3);
        seq.toggle(BAR * 2, 50, BAR, 70)?;
        write_sequence(&path, &seq)?;
        a.midi_drop(&path)?;
        assert_eq!(sequence(&a).notes, seq.notes);
        assert_eq!((sequence(&a).bars, sequence(&a).bpm), (3, 120));
        assert!(a.status.contains("90"));
        Ok(())
    }

    #[test]
    fn controller_moves_share_one_undo_step() -> Result<()> {
        let mut a = Studio::new(None)?;
        let volume = a.now.session.tracks[0].lane.volume;
        for v in [10, 60, 127] {
            a.midi_control(7, v)?;
        }
        assert_eq!(a.undo.len(), 1);
        assert_eq!(a.now.session.tracks[0].lane.volume, 1.);
        a.action(Undo)?;
        assert_eq!(a.now.session.tracks[0].lane.volume, volume);
        a.midi.learning = true;
        a.midi_control(20, 1)?;
        assert_eq!(a.now.session.tracks[0].lane.volume, volume);
        a.midi_control(20, 0)?;
        assert_eq!(a.now.session.tracks[0].lane.volume, 0.);
        a.midi_control(7, 127)?;
        assert_eq!(a.now.session.tracks[0].lane.volume, 0.);
        Ok(())
    }

    #[test]
    fn a_take_lands_on_its_bar() -> Result<()> {
        let mut a = Studio::new(None)?;
        let count = a.now.session.tracks.len();
        // Half a bar into bar two, held for one second, played two seconds ago.
        let began = Instant::now() - Duration::from_secs(2);
        let mut take = Take {
            recorder: Recorder::default(),
            began,
            anchor: 96000 + 48000,
            bpm: 120,
            synced: false,
            aligned: false,
            looping: true,
        };
        let on = LiveMidi::On {
            channel: 0,
            key: 64,
            velocity: 88,
        };
        let off = LiveMidi::Off {
            channel: 0,
            key: 64,
        };
        let tick = take.tick(began);
        take.recorder.event(tick, on)?;
        let tick = take.tick(began + Duration::from_secs(1));
        take.recorder.event(tick, off)?;
        a.looping = false;
        a.midi.take = Some(take);
        assert!(a.midi_tool(0, 1).is_err());
        a.midi_tool(13, 1)?;
        assert!(a.looping);
        assert_eq!(a.now.session.tracks.len(), count + 1);
        let n = sequence(&a).notes[0];
        assert_eq!((n.tick, n.len, n.velocity), (960, 960, 88));
        let clip = &a.now.session.tracks[a.now.track].lane.clips[0];
        assert_eq!((clip.start, clip.len), (96000, 96000));
        Ok(())
    }
}

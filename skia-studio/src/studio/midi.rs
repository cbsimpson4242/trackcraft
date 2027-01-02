// SPDX-License-Identifier: GPL-3.0-or-later
//! Note tools, MIDI files and hardware input for the selected track.
use super::roll::{Area, Edit, Key, Roll};
use super::*;
use crate::audio::automation::{self as auto, Owner, Param, Tone};
use crate::session::catalog::usual::Kind;
#[cfg(test)]
use crate::session::MidiInput;
use crate::session::{
    mpe::{Zone, Zones},
    sequence_track, write_sequence_as, Instrument, LiveMidi, Recorder, Sequence, BAR, MAX_BARS,
    MAX_NOTES, STEP,
};
use crate::{audio::instruments::Patch, bridge::Tool};
use std::time::Duration;

#[path = "behind.rs"]
pub mod behind;
#[path = "instrument.rs"]
pub mod instrument;
#[path = "notefx.rs"]
pub mod notefx;
#[path = "notetools.rs"]
pub mod notetools;
#[path = "clips/sheet.rs"]
pub mod sheet;
use notefx::Page;
use roll::tools::Act;

/// Keys of a MIDI device that launch clips, from the lowest pad of the drums.
pub(super) const PAD_KEYS: std::ops::RangeInclusive<u8> = 36..=51;
pub(super) const GRIDS: [(u32, &str); 6] = [
    (480, "1/4"),
    (240, "1/8"),
    (160, "1/8 T"),
    (120, "1/16"),
    (80, "1/16 T"),
    (60, "1/32"),
];
pub(super) const LENGTHS: [(u32, &str); 8] = [
    (60, "1/32"),
    (120, "1/16"),
    (240, "1/8"),
    (480, "1/4"),
    (960, "1/2"),
    (BAR, "1 bar"),
    (BAR * 2, "2 bars"),
    (BAR * 4, "4 bars"),
];
impl Target {
    fn of(owner: Owner, param: Param) -> Self {
        let bus = match owner {
            Owner::Bus(id) | Owner::Slot(session::launcher::sweeps::Rail::Bus(id), _) => Some(id),
            Owner::Track(_) | Owner::Clip(..) | Owner::Slot(..) => None,
        };
        Target::Param { bus, param }
    }
}
const VOICES: [Voice; 4] = [Voice::Sine, Voice::Triangle, Voice::Saw, Voice::Square];
/// How long a controller rests before heavier settings are applied.
const REST: Duration = Duration::from_millis(250);
const TARGETS: [(Target, &str); 4] = [
    (Target::Volume, "Volume"),
    (Target::Pan, "Pan"),
    (Target::Cutoff, "Cutoff"),
    (Target::Master, "Master"),
];

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum Target {
    Volume,
    Pan,
    Cutoff,
    Master,
    /// Any parameter of the selected track, or of one bus.
    Param {
        bus: Option<u16>,
        param: Param,
    },
}

struct Take {
    recorder: Recorder,
    began: Instant,
    // Timeline position when recording began.
    anchor: u64,
    map: Vec<session::Section>,
    // Playback started with the take. Its own stop also ends the take.
    synced: bool,
    aligned: bool,
    looping: bool,
}
impl Take {
    // Start on a bar line so quantizing follows the timeline grid.
    fn origin(&self) -> u64 {
        // Both may be off by a rounding.
        let bar = session::Section::measure;
        session::tempo::last_line(&self.map, self.anchor + 1, bar)
    }
    fn tick(&self, at: Instant) -> u32 {
        let elapsed = at.saturating_duration_since(self.began).as_secs_f64();
        let now = self.anchor as f64 + elapsed * RATE as f64;
        let beat = |frame: f64| session::tempo::beat(&self.map, frame);
        let ticks = (beat(now) - beat(self.origin() as f64)) * session::sequence::PPQ as f64;
        ticks.round().clamp(0., (MAX_BARS * BAR) as f64) as u32
    }
    fn frame(&self, at: Instant) -> u64 {
        let elapsed = at.saturating_duration_since(self.began).as_secs_f64();
        self.anchor + (elapsed * RATE as f64) as u64
    }
}

pub(super) struct MidiState {
    pub(super) monitor: bool,
    pub(super) idle_cue: Option<audio::audition::Cue>,
    pub(in crate::studio) expression: bool,
    selected: usize,
    /// Note effect, operator and groove pages.
    pub(in crate::studio) fx: notefx::Editor,
    /// Instrument pages.
    pub(super) inst: instrument::Editor,
    pub(super) roll: Roll,
    behind: behind::Room,
    desk: notetools::Desk,
    /// Which clip the roll shows.
    pub(super) sheet: sheet::Sheet,
    /// Key held by note preview, and when to let go of a brief one.
    voiced: Option<u8>,
    until: Option<Instant>,
    /// Last preview, so an idle output is closed again.
    pub(super) heard: Option<Instant>,
    /// Last pointer position over the panel.
    pointer: (f32, f32),
    /// Last tick of a drag that scrolls the roll.
    drifted: Option<Instant>,
    velocity: u8,
    length: usize,
    pub(super) grid: usize,
    /// Ticks of the grid that all editors share, if `GRIDS` has none of them.
    pub(super) step: Option<u32>,
    // Last note added, as (tick, key). Velocity and length also adjust it.
    pub(super) last: Option<(u32, u8)>,
    take: Option<Take>,
    target: usize,
    learning: bool,
    /// Learned in place of `target`.
    learn: Option<(Target, String)>,
    /// Instrument settings that still have to be rendered.
    setting: Vec<(usize, Param, f32)>,
    /// The parameter a control has moved last, for one undo step.
    pub(in crate::studio) moved: Option<(u64, Owner, Param)>,
    /// How files are read: as they say, always with a zone, or never.
    pub(super) reading: usize,
    pub(super) map: Vec<(u8, Target)>,
    // One undo step per continuous controller move.
    pub(super) gesture: Option<(u64, Target)>,
    busy: bool,
    rebuild_at: Option<Instant>,
}
impl MidiState {
    /// Keep what belongs to the program when another project is shown.
    pub(super) fn begin_with(&mut self, grid: u32, length: u32, velocity: u8) {
        let at = |all: &[(u32, &str)], n| all.iter().position(|g| g.0 == n);
        self.grid = at(&GRIDS, grid).unwrap_or(self.grid);
        self.length = at(&LENGTHS, length).unwrap_or(self.length);
        self.velocity = velocity;
    }
    /// The output opened for previews is still in use.
    pub(super) fn listened(&mut self) {
        self.heard = Some(Instant::now());
    }
    pub(super) fn take_over(&mut self, from: &mut Self) {
        self.monitor = from.monitor;
        self.reading = from.reading;
        self.map = from.map.clone();
        self.roll.take_copied(&mut from.roll);
        self.roll.tools.take_over(&from.roll.tools);
    }
}
impl Default for MidiState {
    fn default() -> Self {
        Self {
            monitor: false,
            idle_cue: None,
            expression: false,
            selected: 0,
            fx: Default::default(),
            inst: Default::default(),
            roll: Roll::default(),
            behind: Default::default(),
            desk: Default::default(),
            sheet: Default::default(),
            voiced: None,
            until: None,
            heard: None,
            pointer: (0., 0.),
            drifted: None,
            velocity: 96,
            length: 1,
            grid: 3,
            step: None,
            last: None,
            take: None,
            target: 0,
            learning: false,
            learn: None,
            setting: vec![],
            moved: None,
            reading: 0,
            map: vec![(7, Target::Volume), (10, Target::Pan), (74, Target::Cutoff)],
            gesture: None,
            busy: false,
            rebuild_at: None,
        }
    }
}

impl MidiState {
    /// The names of keys have to be fetched again.
    pub(super) fn pads_changed(&mut self) {
        self.desk.pads = None;
    }
    pub(super) fn learning_done(&mut self) {
        (self.learning, self.learn) = (false, None);
    }
    /// A setting that a control has given but nothing has rendered yet.
    pub(super) fn pending(&self, owner: Owner, param: &Param) -> Option<f32> {
        let mine = |s: &&(usize, Param, f32)| Owner::Track(s.0) == owner && s.1 == *param;
        self.setting.iter().find(mine).map(|s| s.2)
    }
    pub(super) fn close_fx(&mut self) {
        self.fx.page = None;
        self.inst.close();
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
    told!("{what}{with}", what = NAMES[key as usize % 12], with = key as i32 / 12 - 1)
}
fn area(h: Hit) -> Area {
    let Hit { x, y, w, h, .. } = h;
    Area { x, y, w, h }
}
/// Converts between frames of a source and ticks, including swing and groove.
struct Clock {
    scale: f64,
    swing: f64,
    ticks: f64,
    groove: Option<session::notefx::Lean>,
    flow: Option<session::flow::Flow>,
}
impl Clock {
    fn new(t: &session::Track, ticks: u32) -> Self {
        // Classic patterns have one bar, as long as their audio.
        let own = t.lane.sequence.as_ref().map(|s| (s.frames(), s.ticks()));
        let (frames, all) = own.unwrap_or((t.media.frames, BAR));
        Self {
            scale: frames.max(1) as f64 / all as f64,
            swing: t.lane.swing as f64 / 100.,
            ticks: ticks as f64,
            groove: None,
            flow: None,
        }
    }
    /// As one clip plays it.
    fn with(self, groove: Option<session::notefx::Lean>, c: &session::Clip) -> Self {
        Self {
            groove,
            flow: c.flow.clone(),
            ..self
        }
    }
    /// Frames in one tick at its tempo.
    fn rate(&self) -> f64 {
        self.scale
    }
    /// Each odd sixteenth is late by the swing, and time stretches between.
    fn frame(&self, tick: f64) -> u64 {
        let half = STEP as f64;
        let p = tick % (half * 2.);
        let late = half * (1. + self.swing);
        let warped = if p < half {
            p * (1. + self.swing)
        } else {
            late + (p - half) * (1. - self.swing)
        };
        let warped = tick - p + warped;
        let warped = self.groove.as_ref().map_or(warped, |g| g.shift(warped));
        match &self.flow {
            Some(f) => f.frame(warped),
            None => (warped * self.scale).round() as u64,
        }
    }
    fn tick(&self, frame: u64) -> f64 {
        let half = STEP as f64;
        let at = match &self.flow {
            Some(f) => f.tick(frame as f64),
            None => frame as f64 / self.scale,
        };
        let at = self.groove.as_ref().map_or(at, |g| g.unshift(at));
        let p = at % (half * 2.);
        let late = half * (1. + self.swing);
        let even = if p < late {
            p / (1. + self.swing)
        } else {
            half + (p - late) / (1. - self.swing)
        };
        (at - p + even).min(self.ticks)
    }
}
fn short_name(name: &str) -> String {
    name.chars().take(80).collect()
}

impl Studio {
    pub fn midi_recording(&self) -> bool {
        self.midi.take.is_some()
    }
    /// Keep frames coming while something from outside or a pending change is to
    /// be seen.
    pub(super) fn midi_active(&self) -> bool {
        self.stirred()
            || self.attends_on_show()
            || self.midi.take.is_some()
            || self.notice().is_some()
            || self.midi.rebuild_at.is_some()
            || self.tempo.turned.is_some()
            || self.midi.inst.loading()
            || self.more_moves()
    }

    pub(super) fn midi_tools(&self) -> Vec<Tool> {
        if let Some(tools) = self.control_tools() {
            return tools;
        }
        if self.now.session.tracks.is_empty() {
            return vec![tool("Instrument", "New sequence", "Create", false)];
        }
        let m = &self.midi;
        let lane = &self.now.session.tracks[self.now.track].lane;
        if let Some(page) = m.fx.page {
            return self.fx_tools(page);
        }
        if m.expression {
            return self.expression_tools();
        }
        if self.container_open() {
            return self.container_tools();
        }
        if let Some(s) = self.inst() {
            return self.inst_tools(s);
        }
        let seq = lane.sequence.as_ref();
        let notes = seq.is_some() || !lane.notes.is_empty();
        let bars = seq.map_or(1, |s| s.bars);
        let page = m.roll.bar();
        let low = m.roll.octave().min(116);
        let shown = |s: String| if notes { s } else { "-".into() };
        // A chain of a container has an instrument of its own.
        let own_lane = self.lane().unwrap_or(lane);
        let inst = own_lane.sequence.as_ref().filter(|_| notes);
        let sampler = inst.filter(|s| s.instrument == Instrument::Sampler);
        let (voice, sound) = match (sampler.and_then(|s| s.sample), inst) {
            (Some(s), _) => ("Root key", key_name(s.root)),
            (None, Some(s)) if s.instrument == Instrument::Drums => ("Voice", say("GM kit").into()),
            _ => ("Voice", shown(lang::choice(&own_lane.voice))),
        };
        let ms = |value: Option<u16>| shown(value.map_or(say("Auto").into(), |v| told!("{v} ms", v)));
        // Instruments of the collection have pages for their settings.
        let patch = inst.and_then(|s| s.patch.as_deref());
        let patched = |old: Tool, label: &'static str, value: &dyn Fn(&Patch) -> String| match patch {
            Some(p) => tool("Instrument", label, value(p), false),
            None => old,
        };
        let effects = inst.map_or(0, |s| s.fx.all().iter().filter(|d| d.on).count());
        let marked = seq.map_or(0, |s| {
            s.notes.iter().filter(|n| !n.ops.is_default()).count()
        });
        let groove = self.now.session.play.groove;
        let target = &TARGETS[m.target];
        let mapped = m.map.iter().find(|x| x.1 == target.0);
        let port = self.control.ports.listening();
        let bound = match self.aimed(&target.0, 0.) {
            Some((owner, param, _)) => self.mapped_text(owner, &param),
            None => None,
        };
        vec![
            tool("Sequence", "New sequence", "+ / Detail", false),
            tool("Sequence", "Bars", shown(bars.to_string()), bars > 1),
            tool(
                "Sequence",
                "View bar",
                shown(format!("{}/{}", page + 1, m.roll.bars())),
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
                shown(told!("{swing}%", swing = lane.swing)),
                notes && lane.swing > 0,
            ),
            tool("Notes", "Velocity", m.velocity, false),
            tool("Notes", "Note length", LENGTHS[m.length].1, false),
            tool(
                "Instrument",
                "Instrument",
                match inst {
                    Some(Sequence { patch: Some(p), .. }) => say(p.kind.name()).into(),
                    Some(s) => lang::choice(&s.instrument),
                    None if notes => say("Synth").into(),
                    None => say("Make sampler").into(),
                },
                inst.is_some_and(|s| s.instrument != Instrument::Synth),
            ),
            patched(
                tool("Instrument", voice, sound, false),
                "Edit sound",
                &|_| self.key_text("go.instrument"),
            ),
            patched(
                tool("Instrument", "Attack", ms(inst.map(|s| s.attack)), false),
                "Preset",
                &|p| p.name.chars().take(15).collect(),
            ),
            patched(
                tool("Instrument", "Release", ms(inst.map(|s| s.release)), false),
                "Listen",
                &|_| String::new(),
            ),
            tool(
                "MIDI",
                "MIDI input",
                port.as_ref()
                    .map_or(say("Off").into(), |n| n.chars().take(12).collect::<String>()),
                port.is_some(),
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
                match (m.learning, bound, mapped) {
                    (true, ..) => say("Move a knob").to_string(),
                    (_, Some(control), _) => told!("{target} {control}", target = target.1, control),
                    (_, _, Some((cc, _))) => told!("{target} {cc}", target = target.1, cc),
                    _ => target.1.to_string(),
                },
                m.learning,
            ),
            tool("MIDI", "Export MIDI", ".mid", false),
            tool(
                "Playing",
                "Note effects",
                if effects > 0 {
                    told!("{effects} on", effects)
                } else {
                    say("Open").into()
                },
                effects > 0,
            ),
            tool(
                "Playing",
                "Operators",
                if marked > 0 {
                    roll::plural(marked)
                } else {
                    say("Open").into()
                },
                marked > 0,
            ),
            tool(
                "Playing",
                "Groove",
                if groove.on { "On" } else { "Off" },
                groove.on,
            ),
            tool("Playing", "Effect library", "Open", false),
        ]
    }

    // Commit one undoable change to the selected track.
    fn expression_tools(&self) -> Vec<Tool> {
        let seq = self.sheet_own();
        let count = seq.as_ref().map_or(0, |s| s.notes.len());
        let k = self.midi.selected.min(count.saturating_sub(1));
        let seq = seq.as_ref();
        let n = seq.and_then(|s| s.notes.get(k).copied());
        let value = |v: Option<i32>| v.map_or("—".into(), |v| v.to_string());
        let own = self.lane().and_then(|l| l.sequence.as_ref());
        let mut all = vec![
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
                told!("{amount}%", amount = own.map_or(0, |s| s.osc_mix)),
                false,
            ),
            tool(
                "Synth",
                "Interval",
                own.map_or(0, |s| s.osc_interval),
                false,
            ),
            tool(
                "Synth",
                "Phase mod",
                told!("{amount}%", amount = own.map_or(0, |s| s.fm)),
                false,
            ),
            tool("Synth", "Reset note", "Expression", false),
        ];
        if own.is_some_and(|s| s.patch.is_some()) {
            // These instruments have settings of their own, and more to feel.
            let expression = n.map(|n| n.expression);
            let touch = value(expression.map(|x| x.touch as i32));
            let timbre = value(expression.map(|x| x.timbre as i32));
            all[12] = tool("Touch", "Timbre", timbre, false);
            all[13] = tool("Touch", "End pressure", touch, false);
            all[14] = tool("Touch", "Edit sound", self.key_text("go.instrument"), false);
            all[15].group = "Touch";
        }
        all
    }
    fn expression_tool(&mut self, i: usize, d: i32) -> Result<()> {
        if i == 0 {
            self.midi.expression = false;
            return Ok(());
        }
        let seq = self.sheet_notes()?;
        let mut k = self.midi.selected.min(seq.notes.len().saturating_sub(1));
        if i == 1 {
            k = cycle(k, seq.notes.len().max(1), d);
            self.midi.selected = k;
            self.midi.roll.choose(k);
            return Ok(());
        }
        self.midi.last = None;
        let own = self.lane().and_then(|l| l.sequence.as_ref());
        let patch = own.is_some_and(|q| q.patch.is_some());
        if patch && i == 14 {
            return self.open_instrument();
        }
        if !patch && (12..=14).contains(&i) {
            return self.tone_edit("Note detail updated", |s| {
                ensure!(s.instrument == Instrument::Synth, "Select a synth track");
                match i {
                    12 => s.osc_mix = (s.osc_mix as i32 + 5 * d).clamp(0, 100) as u8,
                    13 => s.osc_interval = (s.osc_interval as i32 + d).clamp(-24, 24) as i8,
                    _ => s.fm = (s.fm as i32 + 5 * d).clamp(0, 100) as u8,
                }
                Ok(())
            });
        }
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
                12 => x.timbre = (x.timbre as i32 + d * 10).clamp(-100, 100) as i8,
                13 => x.touch = (x.touch as i32 + d * 10).clamp(0, 100) as i8,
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
    pub(super) fn midi_apply(
        &mut self,
        status: &str,
        change: impl FnOnce(&mut Session, usize) -> Result<()>,
    ) -> Result<()> {
        let base = self.now.clone();
        let end = self.now.session.end();
        let track = self.now.track;
        let ready = self.now.session.use_phrases_everywhere();
        if let Err(e) = ready.and_then(|_| change(&mut self.now.session, track)) {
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
        self.status = known(status).show().into_owned().into();
        Ok(())
    }
    /// Change the plain synthesizer or sampler of the chain on show.
    fn tone_edit(
        &mut self,
        status: &str,
        change: impl FnOnce(&mut Sequence) -> Result<()>,
    ) -> Result<()> {
        match self.way().path() {
            [] => self.midi_edit(status, change),
            _ => self.own_edit(status, |s, _| change(s)).map(drop),
        }
    }
    fn midi_edit(
        &mut self,
        status: &str,
        change: impl FnOnce(&mut Sequence) -> Result<()>,
    ) -> Result<()> {
        // What it says about notes is about those of the open clip.
        let before = self.sheet_notes()?;
        let mut seq = before.clone();
        change(&mut seq)?;
        if seq == before {
            self.status = say("Nothing to change").into();
            return Ok(());
        }
        self.sheet_set(status, seq, &[]).map(|_| ())
    }
    /// Render the instrument settings that controllers have moved.
    pub(super) fn midi_settings(&mut self) -> Result<()> {
        let mut all = std::mem::take(&mut self.midi.setting);
        while let Some(track) = all.first().map(|s| s.0) {
            let mut draft = self.now.session.phrased()?;
            for (_, param, v) in all.extract_if(.., |s| s.0 == track) {
                // It may have gone in the meantime.
                let _ = auto::write(&mut draft, Owner::Track(track), &param, v);
                strips::unfold::neat(&mut draft, Owner::Track(track), &param);
            }
            let Some(t) = draft.tracks.get(track) else {
                continue;
            };
            // The settings of the track, and its notes as they are.
            let (seq, voice, swing) = (t.sequence()?, t.lane.voice, t.lane.swing);
            let old = &self.now.session.tracks[track];
            if (&seq, voice, swing) == (&old.sequence()?, old.lane.voice, old.lane.swing) {
                self.status = say("Nothing to change").into();
                continue;
            }
            // Edits go to the selected track.
            let selected = std::mem::replace(&mut self.now.track, track);
            let clip = std::mem::take(&mut self.now.clip);
            let done = self.midi_apply("Instrument updated", |s, i| {
                s.resequence(i, seq, voice, swing)
            });
            (self.now.track, self.now.clip) = (selected, clip);
            done?;
        }
        Ok(())
    }
    fn midi_sound(&mut self, voice: Voice, swing: u8) -> Result<()> {
        let lane = &self.now.session.tracks[self.now.track].lane;
        if (lane.voice, lane.swing) == (voice, swing) {
            return Ok(());
        }
        self.midi_apply("Sound updated", |s, i| {
            let seq = s.tracks[i].sequence()?;
            s.resequence(i, seq, voice, swing)
        })
    }
    // Change the note just added, if it is still on the selected track.
    fn midi_adjust(&mut self) -> Result<()> {
        let (velocity, length) = (self.midi.velocity, LENGTHS[self.midi.length].0);
        let Some((tick, key)) = self.midi.last else {
            return Ok(());
        };
        let own = self.sheet_notes()?.notes;
        let found = own.iter().position(|n| (n.tick, n.key) == (tick, key));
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
        if self.control_page().is_some() && self.midi.take.is_none() {
            return self.control_tool(index, delta);
        }
        self.roll_sync();
        let d = delta.signum();
        let i = self.now.track;
        let ready = self.midi.take.is_none() && !self.now.session.tracks.is_empty();
        if let Some(page) = self.midi.fx.page.filter(|_| ready) {
            return self.fx_tool(page, index, d);
        }
        if self.midi.expression && !self.now.session.tracks.is_empty() {
            return self.expression_tool(index, d);
        }
        if ready && self.container_open() {
            return self.container_tool(index, d);
        }
        if ready && self.inst().is_some() {
            return self.inst_page(index, d);
        }
        if index == 0 && d < 0 && !self.now.session.tracks.is_empty() {
            self.midi.expression = true;
            self.midi.selected = self.midi.roll.first().unwrap_or(0);
            self.status = say("Note detail • select by event number • one tick is 1/480 beat").into();
            return Ok(());
        }
        if index == 0 {
            let seq = Sequence::new(self.now.session.bpm_at(self.cursor), self.prefs.set.bars);
            match self.usual_piece(Kind::Instrument).ok().flatten() {
                Some(like) => self.add_usual(Kind::Instrument, &like, |t| {
                    *t = t.playing(seq)?;
                    Ok(())
                })?,
                None => {
                    self.add_track(sequence_track(say("Sequence").into(), seq, Voice::Saw, 0, &[])?)?
                }
            }
            self.midi.last = None;
            self.tab = Tab::Notes;
            self.status =
                say("Sequence added • drag in the grid to write notes • F4 edits settings").into();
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
        let (own, way) = (self.lane().context("Select a track")?, self.way());
        match index {
            1 => self.midi_edit("Sequence length changed", |s| {
                s.resize(shift(s.bars, d, 1, 1, MAX_BARS as i32));
                Ok(())
            })?,
            2 => {
                let bars = self.midi.roll.bars();
                let page = self.midi.roll.bar();
                self.midi
                    .roll
                    .show_bar(shift(page, d, 1, 0, bars as i32 - 1));
            }
            3 => {
                let low = self.midi.roll.octave() as u32;
                self.midi.roll.show_octave(shift(low, d, 12, 0, 116) as u8);
            }
            4 if d < 0 => {
                self.midi.grid = cycle(self.midi.grid, GRIDS.len(), 1);
                self.midi.step = None;
                self.snap_follow(GRIDS[self.midi.grid].0);
                self.status = said!("Quantize grid {what}", what = GRIDS[self.midi.grid].1);
            }
            4 => {
                let (grid, name) = GRIDS[self.midi.grid];
                let meters = self.midi.roll.meters.clone();
                self.midi_edit(&told!("Notes quantized to {name}", name), |s| {
                    s.quantize_to(grid, |tick| meters.near(tick.into(), grid) as u32);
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
            8 if lane.sequence.is_none() && lane.notes.is_empty() => self.inst_from_clip()?,
            8 => self.inst_next(d)?,
            9 if own.sequence.as_ref().is_some_and(|s| s.patch.is_some()) => {
                self.open_instrument()?
            }
            10 if own.sequence.as_ref().is_some_and(|s| s.patch.is_some()) => {
                self.inst_preset(d)?
            }
            11 if own.sequence.as_ref().is_some_and(|s| s.patch.is_some()) => {
                let drums = own.sequence.as_ref().is_some_and(|s| s.percussive());
                self.midi.until = Some(Instant::now() + Duration::from_millis(600));
                self.roll_voice(Some(if drums { 36 } else { 60 }), 100);
            }
            9 => match own.sequence.as_ref().map(|s| s.instrument) {
                Some(Instrument::Sampler) => self.tone_edit("Root key changed", |s| {
                    if let Some(x) = &mut s.sample {
                        x.root = shift(x.root as u32, d, 1, 0, 127) as u8;
                    }
                    Ok(())
                })?,
                Some(Instrument::Drums) => {
                    self.status = say("The drum kit follows General MIDI keys from C2").into()
                }
                _ => {
                    let voice = own.voice;
                    let now = VOICES.iter().position(|v| *v == voice).unwrap_or(0);
                    let voice = VOICES[cycle(now, VOICES.len(), d)];
                    if way.out().is_none() {
                        return self.midi_sound(voice, swing);
                    }
                    self.midi_apply("Sound updated", |s, i| {
                        let l = s.tracks[i].lane.within_mut(way.path());
                        l.context("This layer is gone")?.voice = voice;
                        Ok(())
                    })?
                }
            },
            10 => self.tone_edit("Attack changed", |s| {
                let step = if s.attack as i32 + d > 50 { 25 } else { 4 };
                s.attack = shift(s.attack as u32, d, step, 0, 2000) as u16;
                Ok(())
            })?,
            11 => self.tone_edit("Release changed", |s| {
                // A pattern that became a sequence fades inside its notes
                // until its release is set.
                s.inside = false;
                let step = if s.release as i32 + d > 200 { 100 } else { 20 };
                s.release = shift(s.release as u32, d, step, 0, 5000) as u16;
                Ok(())
            })?,
            12 if d < 0 => {
                self.midi_silence();
                for s in self.control.ports.setups.values_mut() {
                    if s.roles.notes {
                        s.roles = Default::default();
                    }
                }
                self.control_store();
                self.control_connect()?;
                self.midi.learning = false;
                self.control_cancel_learn();
                self.status = say("MIDI input closed").into();
            }
            12 => self.midi_open()?,
            13 if d < 0 && self.midi.take.is_none() => {
                if self.midi.monitor {
                    self.midi_silence();
                    self.status = say("MIDI cue off").into();
                } else {
                    self.midi_ready()?;
                    self.midi.monitor = true;
                    if !self.hand_answers() && self.cue().is_none() {
                        let cue = audio::audition::Cue::through(&self.rig(), self.now.session.chosen);
                        self.midi.monitor = cue.is_ok();
                        self.midi.idle_cue = Some(cue?);
                    }
                    let own = self.hand_lives() || self.midi_arm();
                    self.status = if own {
                        "MIDI cue on   •   Plays the selected track   •   Right-click to turn off"
                    } else {
                        "MIDI cue on   •   Plain tone, nothing on this track plays notes   •   Right-click to turn off"
                    }
                    .into();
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
                if !self.midi.learning {
                    self.midi_ready()?
                }
                self.midi.learning = !self.midi.learning;
                self.midi.learn = None;
                self.control_cancel_target();
                self.status = if self.midi.learning {
                    said!("Move a controller for {what}", what = TARGETS[self.midi.target].1)
                } else {
                    say("Controller learning cancelled").into()
                };
            }
            15 => {
                // The notes of the open clip. The arrangement writes whole tracks.
                let seq = self.sheet_notes()?;
                ensure!(!seq.notes.is_empty(), "Add notes before exporting MIDI");
                let path = output_path("mid")?;
                let zone = (d < 0).then(Zone::default);
                // The key at the start of the clip that is selected.
                let from = self.now.session.tracks[i].lane.clips.get(self.now.clip);
                let key = self.now.session.tonal.at(from.map_or(0, |c| c.start));
                session::write_sequence_in(&path, &seq, zone, key)?;
                let how = if d < 0 { "MPE" } else { "MIDI" };
                self.status = said!(
                    "{how} exported   •   {path}",
                    how,
                    path = path.file_name().unwrap_or_default().display()
                );
            }
            16 => self.open_notefx(Page::Devices)?,
            17 => self.open_notefx(Page::Operators)?,
            18 => self.open_notefx(Page::Groove)?,
            19 => self.open_notefx(Page::Library)?,
            _ => {}
        }
        Ok(())
    }

    // ------------------------------------------------------------ piano roll

    /// Whether the roll takes keys and wheel movement now.
    pub fn roll_ready(&self) -> bool {
        // An audio clip puts its own editor in the same place.
        self.tab == Tab::Notes && !self.wave_shown() && self.midi.roll.ready()
    }
    pub(super) fn roll_active(&self) -> bool {
        self.midi.drifted.is_some()
            || self.midi.until.is_some()
            || self.midi.desk.sounding()
            || self.behind_active()
    }
    fn roll_part(&self, part: Part) -> Option<Hit> {
        let found = |h: &&Hit| h.action == Roll(part);
        self.hits.iter().find(found).copied()
    }
    /// Rectangle of the note grid as last drawn.
    pub(super) fn roll_grid(&self) -> Area {
        self.roll_part(Part::Grid).map_or(
            Area {
                x: 0.,
                y: 0.,
                w: 960.,
                h: 156.,
            },
            area,
        )
    }
    /// Part of the roll the pointer is working on, with its rectangle.
    fn roll_drag(&self) -> Option<(Part, Area)> {
        match self.drag.as_ref()?.hit {
            Hit {
                action: Roll(p), ..
            } if p != Part::Keyboard => Some((p, area(self.drag.as_ref()?.hit))),
            _ => None,
        }
    }
    pub(super) fn roll_press(&mut self, part: Part, hit: Hit, x: f32, y: f32) -> Result<()> {
        if let Part::Do(k) = part {
            return self.roll_command(k);
        }
        if self.desk_press(part)? {
            return Ok(());
        }
        self.roll_sync();
        if !self.midi.roll.ready() {
            return Ok(());
        }
        self.midi.pointer = (x, y);
        let grid = self.roll_grid();
        if part != Part::Ruler {
            self.midi.until = None;
            self.midi.roll.press(part, area(hit), grid, x, y);
            self.layers_follow();
            if !self.midi.roll.holding() {
                return Ok(());
            }
        }
        self.drag = Some(Drag {
            hit,
            x,
            y,
            base: self.now.clone(),
            changed: false,
        });
        if part == Part::Ruler {
            self.roll_scrub(x);
        }
        let velocity = self.midi.velocity;
        self.roll_voice(self.midi.roll.sounding(), velocity);
        Ok(())
    }
    pub(super) fn roll_motion(&mut self, x: f32, y: f32) {
        let Some((part, rect)) = self.roll_drag() else {
            return;
        };
        self.midi.pointer = (x, y);
        if part == Part::Ruler {
            return self.roll_scrub(x);
        }
        let grid = self.roll_grid();
        self.midi.roll.motion(rect, grid, x, y);
        let velocity = self.midi.velocity;
        self.roll_voice(self.midi.roll.sounding(), velocity);
    }
    pub(super) fn roll_hover(&mut self, x: f32, y: f32) {
        self.midi.pointer = (x, y);
        let part = match self.hover {
            Some(Roll(part)) => part,
            _ => Part::Keyboard,
        };
        let grid = self.roll_grid();
        if matches!(part, Part::Grid | Part::Keys) {
            self.midi.roll.look(grid, x, y);
        } else {
            self.midi.roll.point = None;
        }
        if part != Part::Grid {
            self.midi.roll.hover = None;
        }
    }
    pub(super) fn roll_release(&mut self) -> Result<()> {
        self.midi.drifted = None;
        if self.midi.until.is_none() {
            self.roll_voice(None, 0);
        }
        if let Some((a, b)) = self.midi.roll.marked() {
            self.midi.roll.release();
            return self.notes_mark(a, b);
        }
        let result = match self.midi.roll.release() {
            Some(edit) => self.roll_apply(edit),
            None => Ok(()),
        };
        self.roll_hover(self.midi.pointer.0, self.midi.pointer.1);
        result
    }
    /// Right click: delete the note under the pointer, or step a button back.
    pub fn secondary(&mut self, x: f32, y: f32) -> Result<()> {
        if self.midi.roll.mods.alt && !self.typing() {
            let hit = self.hit(x, y).map(|h| h.action);
            if hit == Some(Action::Patch(patch::Part::Canvas)) {
                self.patch_point(x, y);
            }
            // With Alt a right click gives a value to the other layers.
            if let Some((owner, p)) = hit.and_then(|a| self.parameter(a)) {
                self.release()?;
                return self.value_across(owner, p);
            }
        }
        let part = match self.hit(x, y).map(|h| h.action) {
            Some(Roll(part)) => part,
            Some(Grid(part)) => {
                self.release()?;
                return self.grid_secondary(part);
            }
            Some(Device(part)) => {
                self.release()?;
                return self.device_secondary(part);
            }
            Some(Action::Patch(part)) => {
                self.release()?;
                return self.patch_secondary(part, x, y);
            }
            Some(Action::Nest(part)) => {
                self.release()?;
                return self.nest_secondary(part);
            }
            Some(Action::Sampler(part)) => {
                self.release()?;
                return self.more_secondary(part);
            }
            Some(Action::Curves(part)) => {
                self.release()?;
                return self.curves_secondary(part, x, y);
            }
            Some(Action::Tables(part)) => {
                self.release()?;
                return self.tables_secondary(part, x, y);
            }
            Some(Action::Rows(part)) => {
                self.release()?;
                return self.rows_secondary(part);
            }
            Some(Action::Help(_)) => return Ok(()),
            Some(Action::Carried(part)) => return self.carried_secondary(part, x, y),
            _ => return self.adjust_at(x, y, -1),
        };
        // The left button's gesture goes on.
        if self.roll_drag().is_some() {
            return Ok(());
        }
        self.release()?;
        match part {
            Part::Do(Key::Grid(d)) => self.roll_command(Key::Grid(-d)),
            Part::Do(Key::Desk(act, way)) => self.desk_secondary(act, way),
            Part::Do(Key::Feel(roll::Way::Lane(d))) => {
                self.roll_command(Key::Feel(roll::Way::Lane(-d)))
            }
            Part::Feel => {
                ensure!(
                    !self.live.running && !self.recording() && !self.midi_recording(),
                    "Finish recording or launching before editing"
                );
                self.roll_sync();
                let rect = self.roll_part(Part::Feel).map(area).unwrap_or_default();
                let grid = self.roll_grid();
                match self.midi.roll.feel_erase(rect, grid, x, y) {
                    Some(edit) => self.roll_apply(edit),
                    None => Ok(()),
                }
            }
            Part::Grid => {
                ensure!(
                    !self.live.running && !self.recording() && !self.midi_recording(),
                    "Finish recording or launching before editing"
                );
                self.roll_sync();
                let grid = self.roll_grid();
                if self.midi.roll.pen_in_hand() && !self.midi.roll.mods.ctrl {
                    let gone = self.midi.roll.over_erase(grid, x, y);
                    return gone.map_or(Ok(()), |edit| self.roll_apply(edit));
                }
                let frame = self.midi.roll.frame(grid);
                match self.midi.roll.touch(&frame, x, y) {
                    Some((i, _)) => self.roll_apply(self.midi.roll.erase(i)),
                    None => Ok(()),
                }
            }
            _ => Ok(()),
        }
    }
    /// Run a command from a button, as one complete gesture.
    pub(super) fn roll_command(&mut self, k: Key) -> Result<()> {
        self.roll_step(k)?;
        if self.roll_drag().is_none() {
            self.release()?;
        }
        Ok(())
    }
    /// A key went down in the Notes tab. Steps repeated while it is held form
    /// one gesture, which ends in `roll_key_up`.
    pub fn roll_key(&mut self, k: Key, repeat: bool) -> Result<()> {
        if repeat && !k.repeats() {
            return Ok(());
        }
        self.roll_step(k)
    }
    pub fn roll_key_up(&mut self) -> Result<()> {
        let held = |d: &Drag| d.hit.action == Roll(Part::Keyboard);
        if self.drag.as_ref().is_some_and(held) {
            self.release()?;
        }
        Ok(())
    }
    fn roll_step(&mut self, k: Key) -> Result<()> {
        if !k.views() {
            ensure!(!self.live.running, "Stop the performance before editing");
            ensure!(
                !self.recording() && !self.midi_recording(),
                "Stop recording first"
            );
        }
        self.roll_sync();
        ensure!(
            self.midi.roll.ready(),
            crate::studio::clips::NO_NOTES
        );
        if k == Key::Escape && self.midi.roll.cancel() {
            self.drag = None;
            self.midi.drifted = None;
            self.roll_voice(None, 0);
            self.roll_hover(self.midi.pointer.0, self.midi.pointer.1);
            self.status = say("Cancelled. Nothing changed").into();
            return Ok(());
        }
        // The pointer owns the notes until its drag ends.
        if self.roll_drag().is_some() {
            return Ok(());
        }
        if matches!(k, Key::Zoom(_) | Key::Fit) {
            self.view_keep(tools::Editor::Notes, k != Key::Fit);
        }
        let held = |d: &Drag| d.hit.action == Roll(Part::Keyboard);
        if !(k.held() && self.drag.as_ref().is_some_and(held)) {
            self.release()?;
            self.roll_sync();
        }
        match k {
            Key::Operators => return self.open_notefx(Page::Operators),
            Key::Effects => return self.open_notefx(Page::Devices),
            // The lane comes back in the place of the curves for settings.
            Key::Feel(roll::Way::Lane(_)) if std::mem::take(&mut self.carried.open) => {
                self.carried.focus = false;
                if let Some(says) = self.midi.roll.feel_says() {
                    self.status = says.into();
                    return Ok(());
                }
            }
            _ => {}
        }
        if let Key::Desk(act, d) = k {
            if let Some(done) = self.desk_do(act, d) {
                return done;
            }
        }
        let grid = self.roll_grid();
        let edit = self.midi.roll.key(k, grid)?;
        self.layers_follow();
        if let Some(edit) = edit {
            self.roll_apply(edit)?;
        }
        if self.midi.roll.holding() && self.drag.is_none() {
            self.drag = Some(Drag {
                hit: Hit {
                    action: Roll(Part::Keyboard),
                    x: 0.,
                    y: 0.,
                    w: 0.,
                    h: 0.,
                },
                x: 0.,
                y: 0.,
                base: self.now.clone(),
                changed: true,
            });
        }
        let count = self.midi.roll.count();
        match k {
            Key::Grid(d) => {
                self.midi.grid = cycle(self.midi.grid, GRIDS.len(), d as i32);
                self.midi.step = None;
                self.midi.roll.grid = GRIDS[self.midi.grid].0;
                self.snap_follow(GRIDS[self.midi.grid].0);
                self.status = said!("Grid {what}", what = GRIDS[self.midi.grid].1);
            }
            Key::Locate => {
                let tick = self.midi.roll.cursor.0;
                self.roll_locate(tick as f64)?;
                self.roll_resume()?;
                self.status = said!("Playhead at {place}", place = self.midi.roll.meters.place(tick));
            }
            Key::Audition => {
                self.midi.roll.audition ^= true;
                self.status = if self.midi.roll.audition {
                    "Note preview on   •   Plays the track's instrument"
                } else {
                    self.roll_voice(None, 0);
                    "Note preview off"
                }
                .into();
            }
            Key::Tool => {
                self.status = if self.midi.roll.select {
                    "Select tool   •   Drag on empty grid to select"
                } else {
                    "Draw tool   •   Drag on empty grid to draw, hold Ctrl to select"
                }
                .into();
            }
            Key::Copy => {
                self.status = said!("Copied {what}", what = roll::plural(self.midi.roll.clipboard()))
            }
            Key::All | Key::Escape => self.status = said!("{what} selected", what = roll::plural(count)),
            Key::Feel(_) => {
                let hidden = "Expression lane hidden   •   K shows it again";
                let says = self.midi.roll.feel_says();
                self.status = says.unwrap_or_else(|| hidden.into()).into();
            }
            Key::Cursor(..)
            | Key::Extend(..)
            | Key::Edge(_)
            | Key::Pick(_)
            | Key::Join(_)
            | Key::Toggle => self.status = self.roll_says().into(),
            Key::Desk(act, d) => self.desk_done(act, d),
            _ => {}
        }
        let heard = match k {
            Key::Listen | Key::Pick(_) | Key::Join(_) | Key::Insert => {
                Some(self.midi.roll.cursor.1)
            }
            Key::Transpose(_) | Key::Desk(Act::Degree, _) => {
                let roll = &self.midi.roll;
                roll.first().map(|i| roll.shown(i).key)
            }
            _ => None,
        };
        if let Some(key) = heard {
            self.midi.until = Some(Instant::now() + Duration::from_millis(220));
            let key = self.midi.roll.deck().real(key);
            self.roll_voice(Some(key), self.midi.velocity);
        }
        Ok(())
    }
    /// The note cursor in words, for the status line.
    fn roll_says(&self) -> String {
        let roll = &self.midi.roll;
        let (tick, key) = roll.cursor;
        let name = roll.row_name(key, tick);
        let mut out = told!("{name} at {place}", name, place = roll.meters.place(tick));
        let here = roll
            .notes()
            .binary_search_by(|n| (n.tick, n.key).cmp(&roll.cursor));
        if let Ok(i) = here {
            let n = roll.notes()[i];
            let steps = n.len as f64 / STEP as f64;
            out += &told!(
                "   •   Length {what}/16   •   Velocity {velocity}",
                what = (steps * 100.).round() / 100.,
                velocity = n.velocity
            );
            if !n.ops.is_default() {
                out += &told!("   •   {summary}", summary = n.ops.summary());
            }
        }
        out + &told!("   •   {count} selected", count = roll.count())
    }
    /// Move the playhead to a tick of the open clip, in its first round.
    fn roll_locate(&mut self, tick: f64) -> Result<()> {
        let at = self.roll_frame(tick)?;
        self.finish_write();
        self.cursor = at;
        self.midi.roll.playhead = Some(tick);
        Ok(())
    }
    /// Where a tick of the open clip is heard in the arrangement.
    pub(super) fn roll_frame(&self, tick: f64) -> Result<u64> {
        const ELSEWHERE: &str = "This clip does not play that position";
        let t = self.sheet_track().context("Select a track")?;
        let slot = matches!(
            self.sheet_look(),
            sheet::Look::Clip(session::takes::Place::Slot(_))
        );
        ensure!(
            !slot,
            "A clip in the launcher has no place in the arrangement"
        );
        let place = |c: &session::Clip| {
            let c = t.on_content(c).unwrap_or_else(|| c.clone());
            let time = Clock::new(t, u32::MAX).with(self.now.session.lean(t, &c), &c);
            let again = c.repeat().map_or(0., |r| r.len as f64);
            let rounds = [tick, tick + again].into_iter();
            rounds.map(|t| time.frame(t)).find_map(|frame| {
                let inside = (c.offset..c.offset + c.len).contains(&frame);
                inside.then(|| c.start + frame - c.offset)
            })
        };
        let own = self.midi.sheet.clip.as_ref();
        // Another one with the same notes may play what this one leaves out.
        let selected = t.lane.clips.get(self.now.clip);
        let mates = t.lane.clips.iter();
        let mates = mates.filter(|c| selected.is_some_and(|own| own.shares(c)));
        own.into_iter()
            .chain(mates)
            .find_map(place)
            .context(ELSEWHERE)
    }
    fn roll_scrub(&mut self, x: f32) {
        let grid = self.roll_grid();
        let last = self.midi.roll.ticks() as f64 - 1.;
        let tick = self.midi.roll.frame(grid).tick(x).clamp(0., last);
        let (step, snap) = (self.midi.roll.grid as f64, self.snap);
        let tick = if snap && !self.midi.roll.mods.alt {
            ((tick / step).round() * step).min((last / step).floor() * step)
        } else {
            tick.round()
        };
        self.midi.roll.cursor.0 = tick as u32;
        if let Err(e) = self.roll_locate(tick) {
            self.status = e.to_string().into();
        }
    }
    /// Continue playback from a playhead that was moved.
    fn roll_resume(&mut self) -> Result<()> {
        if self.play.is_some() {
            let target = self.cursor;
            self.pause()?;
            self.cursor = target;
            self.start_playing()?;
        }
        Ok(())
    }
    /// Modifier keys, read before each event.
    pub fn modifiers(&mut self, shift: bool, ctrl: bool, alt: bool) {
        let (shift, ctrl, alt) = self.touch_mods((shift, ctrl, alt));
        let mut mods = roll::Mods { shift, ctrl, alt };
        self.tool_mask(&mut mods);
        if self.midi.roll.mods == mods {
            return;
        }
        self.midi.roll.mods = mods;
        self.edge_hover();
        if let Some((_, rect)) = self.roll_drag() {
            let grid = self.roll_grid();
            self.midi.roll.again(rect, grid);
        }
    }
    /// Wheel movement: over the roll it scrolls or zooms the notes, elsewhere
    /// it zooms the arrangement.
    pub fn wheel(&mut self, x: f32, y: f32, across: f32, up: f32) -> Result<()> {
        if self.tempo_wheel(x, y, up)? || self.start_wheel(x, y, up) || self.stock_wheel(x, y, up) {
            return Ok(());
        }
        if let Some(Action::Pins(_)) = self.hit(x, y).map(|h| h.action) {
            self.pins_wheel(up);
            return Ok(());
        }
        if let Some(done) = self.device_wheel(x, y, across, up) {
            return done;
        }
        if self.more_wheel(x, y, across, up) || self.nest_wheel(x, y, up) {
            return Ok(());
        }
        if self.desk_wheel(x, y, up) {
            return Ok(());
        }
        let part = match self.hit(x, y).map(|h| h.action) {
            Some(Roll(p)) if !matches!(p, Part::Do(_)) => p,
            Some(Action::Carried(_)) => Part::Feel,
            Some(Grid(part)) => return self.grid_wheel(part, across, up),
            Some(a @ Action::Hand(tools::Part::Strip)) if up != 0. => {
                if let Some(hit) = self.hit(x, y).filter(|h| h.action == a) {
                    self.strip_wheel(hit, x, up);
                }
                return Ok(());
            }
            Some(Action::Patch(part)) => {
                self.patch_wheel(part, x, y, across, up);
                return Ok(());
            }
            _ if up == 0. => return Ok(()),
            _ if self.arrange_zoom(x, y, 1.5f64.powf(-up as f64)) => return Ok(()),
            _ => return self.action(if up > 0. { ZoomIn } else { ZoomOut }),
        };
        let grid = self.roll_grid();
        let m = self.midi.roll.mods;
        if (m.ctrl && !m.alt && !m.shift) || (part == Part::Ruler && !m.alt) {
            self.view_keep(tools::Editor::Notes, true);
        }
        let roll = &mut self.midi.roll;
        let lanes = matches!(part, Part::Velocity | Part::Release | Part::Feel);
        let time = lanes || part == Part::TimeBar || m.shift;
        let mut sideways = across;
        if m.alt || (m.ctrl && m.shift) {
            roll.stretch(grid, up * 2., y);
        } else if m.ctrl || part == Part::Ruler {
            roll.zoom(grid, 1.25f64.powf(-up as f64), x);
            roll.follow = false;
        } else if time {
            sideways -= up;
        } else {
            roll.scroll(grid, 0., up * 2.);
        }
        if sideways != 0. {
            roll.scroll(grid, roll.span() * sideways as f64 / 12., 0.);
            roll.follow = false;
        }
        if let Some((_, rect)) = self.roll_drag() {
            self.midi.roll.again(rect, grid);
        } else {
            self.roll_hover(x, y);
        }
        Ok(())
    }
    pub(super) fn roll_show_selection(&mut self) {
        self.view_keep(tools::Editor::Notes, false);
        let grid = self.roll_grid();
        self.midi.roll.show_picked(grid);
    }
    pub(super) fn roll_pinch(&mut self, factor: f64, x: f32) {
        self.view_keep(tools::Editor::Notes, true);
        let grid = self.roll_grid();
        self.midi.roll.zoom(grid, factor, x);
        self.midi.roll.follow = false;
    }
    /// Cursor shape while the pointer is over, or dragging, the roll.
    pub fn roll_pointer(&self) -> Option<roll::Pointer> {
        if let Some(p) = self.patch_pointer() {
            return Some(p);
        }
        let part = match (self.roll_drag(), self.hover) {
            (Some((p, _)), _) => p,
            (None, Some(Roll(p))) if self.drag.is_none() => p,
            _ => return None,
        };
        Some(self.midi.roll.pointer(part))
    }
    pub(super) fn roll_tick(&mut self) {
        self.roll_sync();
        if self.play.is_some() {
            self.midi.roll.chase(self.follows());
        }
        if self.midi.roll.seek > 0 {
            self.midi.roll.seek -= 1;
            let grid = self.roll_grid();
            self.midi.roll.bring(false, grid);
        }
        self.tools_tick();
        self.behind_tick();
        let now = Instant::now();
        if self.midi.until.is_some_and(|t| now >= t) {
            self.roll_voice(None, 0);
        }
        // Close an output that was only opened for previews.
        let quiet = |t: Instant| now.duration_since(t) > Duration::from_secs(10);
        if self.midi.voiced.is_none() && self.midi.heard.is_some_and(quiet) {
            self.midi.heard = None;
            if !self.midi.monitor {
                self.midi.idle_cue = None;
            }
        }
        if let Some((part, rect)) = self.roll_drag().filter(|d| d.0 != Part::Ruler) {
            let gap = self
                .midi
                .drifted
                .map_or(0.016, |t| now.duration_since(t).as_secs_f32().min(0.05));
            let grid = self.roll_grid();
            let moving = self.midi.roll.drift(rect, grid, gap);
            self.midi.drifted = moving.then_some(now);
            if moving && part == Part::Grid {
                self.roll_voice(self.midi.roll.sounding(), self.midi.velocity);
            }
        }
    }
    /// Give the MIDI monitor the instrument of the selected track. Returns
    /// false if it has none that can play there, and the plain tone is heard.
    pub(super) fn midi_arm(&mut self) -> bool {
        let s = &self.now.session;
        let track = s.tracks.get(self.now.track);
        let stand = self.handplay.stand_cue();
        let cue = self.play.as_mut().map(|p| &mut p.cue).or(stand);
        let Some(cue) = cue.or(self.midi.idle_cue.as_mut()) else {
            return false;
        };
        cue.turn(&s.globals);
        cue.voice(track, s.master).unwrap_or_else(|e| {
            self.status = said!("Plain tone   •   {e:#}", e);
            false
        })
    }
    /// Sound one key of the track's instrument through the MIDI monitor, or
    /// none. The monitor never reaches a take or an export.
    fn roll_voice(&mut self, key: Option<u8>, velocity: u8) {
        if key.is_none() {
            self.midi.until = None;
        }
        let key = key.filter(|_| self.midi.roll.audition);
        // A repeated command strikes again. A drag only sounds new keys.
        if key == self.midi.voiced && (key.is_none() || self.midi.until.is_none()) {
            return;
        }
        if key.is_some() {
            self.midi.listened();
        }
        let live = key.is_some() && self.hand_answers_here();
        if key.is_some() && !live && self.cue().is_none() {
            match audio::audition::Cue::through(&self.rig(), self.now.session.chosen) {
                Ok(cue) => self.midi.idle_cue = Some(cue),
                Err(e) => {
                    self.midi.roll.audition = false;
                    self.midi.until = None;
                    self.status = said!("Note preview off   •   {e}", e);
                    return;
                }
            }
        }
        let own = live || self.midi_arm();
        let track = self.now.session.tracks.get(self.now.track);
        let drums = track
            .and_then(|t| t.lane.sequence.as_ref())
            .is_some_and(|s| s.percussive());
        // A plain tone says nothing about a drum.
        let key = key.filter(|_| own || !drums);
        let old = std::mem::replace(&mut self.midi.voiced, key);
        self.midi.heard = Some(Instant::now());
        let channel = 15;
        let off = old.map(|key| LiveMidi::Off { channel, key });
        let on = key.map(|key| LiveMidi::On {
            channel,
            key,
            velocity,
        });
        for message in off.into_iter().chain(on) {
            if self.hand_sample(message) {
                continue;
            }
            let Some(cue) = self.cue() else { return };
            if let Err(e) = cue.send(message) {
                self.status = e.to_string().into();
            }
        }
    }

    /// What takes the place of what a file says about its channels.
    pub(super) fn midi_zones(&self) -> Option<Zones> {
        [None, Some(Zones::mpe()), Some(Zones::default())][self.midi.reading % 3]
    }
    pub(super) fn midi_drop(&mut self, path: &Path) -> Result<()> {
        self.release()?;
        ensure!(self.midi.take.is_none(), "Stop MIDI recording first");
        self.import_now(path)
    }

    /// Open a port unless one is open.
    pub(super) fn midi_ready(&mut self) -> Result<()> {
        if self.control.ports.listening().is_some() {
            return Ok(());
        }
        self.midi_open()
    }
    /// Something is there that notes can come from: a port, or the keys that
    /// this program has itself.
    pub(super) fn notes_ready(&mut self) -> Result<()> {
        let own = self.playing.on || self.playing.panel;
        if own && cfg!(test) {
            // Tests must not open ports.
            return Ok(());
        }
        let port = self.midi_ready();
        if own || port.is_ok() {
            return Ok(());
        }
        let key = self.key_text("keys.piano");
        port.with_context(|| told!("Nothing plays notes yet. {key} plays with the letters", key))
    }
    #[cfg(test)]
    pub(super) fn set_midi_input(&mut self, input: MidiInput) {
        self.control.ports.adopt(input);
    }
    /// Transport messages of another device since the last call.
    pub(super) fn midi_beats(&self) -> Vec<(Instant, session::Beat)> {
        self.control.ports.beats()
    }
    /// Let go of whatever the monitor holds, but go on listening.
    pub(super) fn midi_hush(&mut self) {
        self.hand_hush();
        if let Some(cue) = self.cue() {
            cue.silence();
        }
    }
    /// The master fader, moved by a control.
    pub(super) fn midi_master(&mut self, v: f32) -> Result<()> {
        let fresh = self.midi.gesture != Some((self.now.id, Target::Master)) && !self.touch_joins();
        let base = (fresh || self.saved == self.now.id).then(|| self.now.clone());
        self.now.session.master = v.clamp(0., 1.5);
        if let Some(base) = base {
            self.commit(base);
            self.midi.gesture = Some((self.now.id, Target::Master));
        }
        self.update_mix();
        self.status = said!("Master   •   {master:.0}%", master = self.now.session.master * 100.);
        Ok(())
    }
    // Open the first port, or the one after the current port.
    fn midi_silence(&mut self) {
        self.midi_hush();
        self.midi.monitor = false;
        self.hand_close();
    }
    fn midi_open(&mut self) -> Result<()> {
        let ports = &mut self.control.ports;
        ports.refresh();
        let all: Vec<_> = ports.known.iter().filter(|p| p.input).cloned().collect();
        ensure!(!all.is_empty(), "No MIDI input found in /dev/snd");
        let notes = |id: &str| ports.setups.get(id).is_some_and(|s| s.roles.notes);
        let used: Vec<_> = (0..all.len()).filter(|&i| notes(&all[i].id)).collect();
        if used.len() > 1 {
            // Nobody wants to lose what was set up there with one click.
            return self.open_control(super::control::pages::Kind::Ports);
        }
        let next = &all[used.first().map_or(0, |i| (i + 1) % all.len())];
        for s in ports.setups.values_mut().filter(|s| s.roles.notes) {
            s.roles = Default::default();
        }
        let roles = &mut ports.setup_mut(&next.id).roles;
        (roles.notes, roles.surface) = (true, true);
        self.midi_silence();
        self.control_store();
        self.control_connect()?;
        if let Some(why) = self.control.ports.trouble(&next.id) {
            bail!("{why}", why = known(why));
        }
        self.status = said!("MIDI input {name} is ready", name = next.name);
        Ok(())
    }

    /// A take without any device behind it.
    #[cfg(test)]
    pub(super) fn midi_take_for_tests(&mut self) {
        self.midi.take = Some(Take {
            recorder: Recorder::default(),
            began: Instant::now(),
            anchor: 0,
            map: Session::default().sections(),
            synced: false,
            aligned: false,
            looping: false,
        });
    }
    pub(super) fn midi_record(&mut self) -> Result<()> {
        ensure!(
            self.now.session.tracks.len() < session::MAX_TRACKS,
            "Track limit reached"
        );
        ensure!(!self.recording(), commands::TAKING);
        self.notes_ready()?;
        self.pause()?;
        // Notes past a loop point would land away from what was heard.
        let looping = std::mem::replace(&mut self.looping, false);
        let synced = self.start_playing().is_ok();
        self.control_messages();
        self.control.ports.overflowed();
        self.midi.learning = false;
        self.control_cancel_learn();
        self.midi.take = Some(Take {
            recorder: Recorder::bending(self.bend_range()),
            began: Instant::now(),
            anchor: self.cursor,
            map: self.now.session.sections(),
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

    pub(super) fn midi_finish(&mut self) -> Result<()> {
        let events = self.control_messages();
        let Some(mut take) = self.midi.take.take() else {
            return Ok(());
        };
        self.looping |= take.looping;
        for (at, message, slot, _) in events {
            if !self.hears(self.now.track, slot, message) {
                continue;
            }
            let tick = take.tick(at);
            let message = self.live_correct(take.frame(at), message);
            if take.recorder.event(tick, message).is_err() {
                break;
            }
        }
        let playback = self.pause();
        let start = take.origin();
        let now = take.tick(Instant::now());
        let notes = take.recorder.finish(now);
        if notes.is_empty() {
            self.status = say("No MIDI notes received").into();
            return Ok(());
        }
        let limit = MAX_BARS * BAR;
        let end = notes.iter().map(|(_, n)| n.tick + n.len).max().unwrap_or(1);
        let mut seq = Sequence::new(self.now.session.bpm_at(start), end.min(limit).div_ceil(BAR));
        if notes.iter().all(|n| n.0 % 16 == 9) {
            seq.instrument = Instrument::Drums;
        }
        seq.notes = notes.into_iter().map(|n| n.1).collect();
        // Trims anything that crosses the length limit.
        seq.resize(seq.bars);
        seq.tidy();
        let count = seq.notes.len();
        let add = |a: &mut Self, seq: Sequence| -> Result<()> {
            // A performance is kept even if the default cannot be used.
            if let Ok(Some(like)) = a.usual_piece(Kind::Instrument) {
                return a.add_usual(Kind::Instrument, &like, |t| {
                    *t = t.playing(seq)?;
                    t.lane.name = say("MIDI take").into();
                    let clip = &mut t.lane.clips[0];
                    ensure!(start + clip.len <= MAX_FRAMES, "Take exceeds the timeline");
                    clip.start = start;
                    Ok(())
                });
            }
            let mut t = sequence_track(say("MIDI take").into(), seq, Voice::Saw, 0, &[])?;
            let clip = &mut t.lane.clips[0];
            ensure!(start + clip.len <= MAX_FRAMES, "Take exceeds the timeline");
            clip.start = start;
            a.add_track(t)
        };
        if let Err(e) = add(self, seq.clone()) {
            // Never lose a performance to a render or session limit.
            let path = output_path("mid")?;
            write_sequence_as(&path, &seq, None)?;
            return Err(e.context(told!("Take kept at {path}", path = path.display())));
        }
        self.midi.last = None;
        playback.context("MIDI take retained despite playback error")?;
        self.status = said!("Recorded {count} MIDI notes on a new track", count);
        Ok(())
    }

    /// Whether a track listens to a message from an open port.
    pub(super) fn hears(&self, track: usize, slot: usize, m: LiveMidi) -> bool {
        let port = (slot != piano::SLOT).then(|| self.control.ports.id_of(slot));
        let t = self.now.session.tracks.get(track);
        t.is_none_or(|t| t.lane.midi.input.hears(port, m))
    }
    /// Semitones that a full wheel bends the instrument that is heard.
    pub(super) fn bend_range(&self) -> f32 {
        let t = self.now.session.tracks.get(self.now.track);
        let patch = t.and_then(|t| t.lane.sequence.as_ref()?.patch.as_ref());
        patch.and_then(|p| p.bend_range()).unwrap_or(2.)
    }

    /// Learn a controller for a parameter, or forget it again.
    pub(super) fn learn(&mut self, owner: Owner, param: Param, d: i32) -> Result<()> {
        let name = auto::info(&self.now.session, owner, &param)
            .context("This parameter no longer exists")?
            .label();
        let target = Target::of(owner, param);
        if d < 0 || self.midi.learning {
            let forget = !self.midi.learning;
            self.midi.learning = false;
            self.midi.learn = None;
            if forget {
                self.midi.map.retain(|m| m.1 != target);
                if let Target::Param { param, .. } = &target {
                    self.unmap(owner, param);
                }
                self.status = said!("No controller moves {name}", name);
            } else {
                self.control_cancel_learn();
                self.status = say("Controller learning cancelled").into();
            }
            return Ok(());
        }
        ensure!(
            self.control.ports.active(),
            "Choose a MIDI input on F4 first"
        );
        if let Target::Param { bus, param } = &target {
            // On whichever track is selected then, as it always was.
            let goal = match bus {
                Some(id) => session::control::Goal::Bus(*id, param.clone()),
                None => session::control::Goal::Selected(param.clone()),
            };
            self.control_learn_goal(goal, name.clone())?;
        }
        self.midi.learning = true;
        self.status = said!("Move a controller for {name}", name);
        self.midi.learn = Some((target, name));
        Ok(())
    }
    /// Any kind of control can be bound to the targets of this page, too.
    fn control_cancel_target(&mut self) {
        use session::control::Goal;
        let on = self.midi.learning;
        self.control_cancel_learn();
        self.midi.learning = on;
        let (target, name) = &TARGETS[self.midi.target];
        if !on {
            return;
        }
        let (goal, high) = match target {
            Target::Volume => (Goal::Selected(Param::Volume), 0.5),
            Target::Pan => (Goal::Selected(Param::Balance), 1.),
            Target::Master => (Goal::Master, 1. / 1.5),
            _ => match self.aimed(&Target::Cutoff, 0.) {
                Some((_, param, _)) => (Goal::Selected(param), 1.),
                None => return,
            },
        };
        self.control_learn_target(goal, name, high);
    }
    pub(super) fn midi_ready_to_learn(&self) -> bool {
        self.midi.learning || self.control.ports.active()
    }
    /// The controller of a parameter, and whether one is being learned.
    pub(super) fn learned(&self, owner: Owner, param: &Param) -> (String, bool) {
        let target = Target::of(owner, param.clone());
        let now = self.midi.learn.as_ref();
        if self.midi.learning && now.is_some_and(|l| l.0 == target) {
            return (say("Move a knob").into(), true);
        }
        let cc = self.midi.map.iter().find(|m| m.1 == target);
        let cc = cc.map(|m| told!("CC {what}", what = m.0));
        let text = self.mapped_text(owner, param).or(cc);
        (text.unwrap_or(say("Learn").into()), false)
    }
    #[cfg(test)]
    pub(super) fn midi_learned_for_test(&mut self, cc: u8, owner: Owner, param: Param) {
        self.midi.map.push((cc, Target::of(owner, param)));
    }
    /// The parameter behind a control of the F4 page.
    pub(super) fn midi_param(&self, i: usize) -> Option<Param> {
        if self.control_page().is_some() {
            // These may belong to other tracks, too. See `parameter`.
            return None;
        }
        // The pages for note effects put other controls in the same places.
        if let Some(page) = self.midi.fx.page {
            return self.fx_param(page, i);
        }
        if self.container_open() {
            return self.container_param(i);
        }
        if self.sheet() == Some(controls::Sheet::Instrument) {
            return self.inst_target(i);
        }
        let tools = self.midi_tools();
        let t = tools.get(i)?;
        Some(Param::Instrument(match (t.group, &*t.label) {
            ("Instrument", "Attack") => Tone::Attack,
            ("Instrument", "Release") => Tone::Release,
            ("Synth", "Second sine") => Tone::SecondSine,
            ("Synth", "Interval") => Tone::Interval,
            ("Synth", "Phase mod") => Tone::PhaseMod,
            _ => return None,
        }))
    }
    /// What a target means now, with the value of a controller position.
    fn aimed(&self, target: &Target, x: f32) -> Option<(Owner, Param, f32)> {
        let track = Owner::Track(self.now.track);
        let s = &self.now.session;
        let lane = &s.tracks.get(self.now.track)?.lane;
        Some(match target {
            // The fader's range ends at unity here, as it always has.
            Target::Volume => (track, Param::Volume, x / 2.),
            Target::Pan => (track, Param::Balance, x),
            Target::Master => return None,
            Target::Cutoff => {
                let at = lane.chain.iter().position(|d| d.fx == Fx::Filter)?;
                (track, auto::device_param(lane, at, auto::Knob::Amount)?, x)
            }
            Target::Param { bus, param } => (bus.map_or(track, Owner::Bus), param.clone(), x),
        })
        .filter(|(owner, param, _)| auto::info(s, *owner, param).is_some())
    }
    /// A learned controller sets a parameter outside of writing.
    fn midi_param_moved(&mut self, target: Target, x: f32) -> Result<()> {
        let Some((owner, param, v)) = self.aimed(&target, x) else {
            self.status = say("This controller's parameter is not on the selected track").into();
            return Ok(());
        };
        self.param_moved(owner, param, v)
    }
    /// A control outside of the screen sets a parameter. Moves of one control
    /// are one undo step.
    pub(super) fn param_moved(&mut self, owner: Owner, param: Param, v: f32) -> Result<()> {
        let (param, v) = self.now.session.of_today(owner, param, v);
        if self.tape_move(owner, &param, v) {
            return Ok(());
        }
        if param == Param::Tempo {
            return self.tempo_turned(v);
        }
        if let (Owner::Track(i), true) = (owner, param.played()) {
            let setting = &mut self.midi.setting;
            setting.retain(|s| (s.0, &s.1) != (i, &param));
            if let Some(info) = auto::info(&self.now.session, owner, &param) {
                self.status = said!("{info}   •   {show}", info = info.label(), show = info.scale.show(v));
            }
            setting.push((i, param, v));
            self.midi.rebuild_at = Some(Instant::now() + REST);
            return Ok(());
        }
        let gesture = Some((self.now.id, owner, param.clone()));
        let fresh = self.midi.moved != gesture && !self.touch_joins();
        let fresh = fresh || self.saved == self.now.id;
        // The first use of something from before is a step that replaces it.
        let old = crate::session::older::is_old(&param);
        let fresh = fresh || old && auto::read(&self.now.session, owner, &param) == Some(0.);
        if old && fresh && v == 0. {
            return Ok(());
        }
        let base = fresh.then(|| self.now.clone());
        auto::write(&mut self.now.session, owner, &param, v)?;
        strips::unfold::neat(&mut self.now.session, owner, &param);
        let (mut param, mut v) = (param, v);
        if let Some(base) = base {
            self.commit(base);
            (param, v) = self.now.session.of_today(owner, param, v);
            self.midi.moved = Some((self.now.id, owner, param.clone()));
        }
        if let Some(i) = auto::info(&self.now.session, owner, &param) {
            self.status = said!("{what}   •   {show}", what = i.label(), show = i.scale.show(v));
        }
        self.hosted_stand(owner, &param);
        let curved = auto::points(&self.now.session, owner, &param).is_some();
        if let (Owner::Track(i), Param::Control(control), false) = (owner, &param, curved) {
            // Nothing has to be prepared for it, so it is heard at once.
            match &self.play {
                Some(p) => p.touch(owner, &param, Some(v)),
                None => self.control.external.thru(
                    i,
                    LiveMidi::Control {
                        channel: 0,
                        control: *control,
                        value: (v * 127.).round() as u8,
                    },
                ),
            }
            return Ok(());
        }
        if !curved && auto::fixed(&self.now.session, owner, &param).is_none() {
            // What a device or patch can follow while it plays is heard now.
            // The rebuild below then finds nothing left to do.
            self.param_live(owner, &param)?;
        }
        let strip = matches!(param, Param::Volume | Param::Balance | Param::Mute);
        // Every note may lie elsewhere now.
        let groove = matches!(param, Param::Groove(_));
        if strip && matches!(owner, Owner::Track(_)) || owner == Owner::PROJECT && !groove {
            self.update_mix();
        } else {
            self.midi.rebuild_at = Some(Instant::now() + REST);
        }
        Ok(())
    }

    /// Prepare playback anew once nothing has moved for a moment.
    pub(super) fn rebuild_soon(&mut self) {
        self.midi.rebuild_at = Some(Instant::now() + REST);
    }
    /// Begin a step of its own with the next move, or be heard as soon as `soon`
    /// says instead of after the last one.
    pub(super) fn param_rest(&mut self, soon: Option<Instant>) {
        match soon {
            Some(_) if self.midi.rebuild_at.is_some() => self.midi.rebuild_at = soon,
            Some(_) => {}
            None => (self.midi.moved, self.midi.gesture) = (None, None),
        }
    }
    /// Hand the new value of a sound device or patch module to a running mix.
    pub(super) fn param_live(&self, owner: Owner, param: &Param) -> Result<()> {
        use audio::routing::Place;
        let Some(play) = self.play.as_ref().filter(|p| !p.done()) else {
            return Ok(());
        };
        let s = &self.now.session;
        // Which chain of the track it is in, and what it is called there.
        let mut way = session::rig::Way::default();
        let mut inner = param;
        while let Param::Within { cell, param } = inner {
            (way, inner) = (way.then(*cell), &**param);
        }
        let lane = |i: usize| s.tracks.get(i).and_then(|t| t.lane.within(way.path()));
        match (owner, inner) {
            (_, Param::Plugin { .. } | Param::Hosted { .. } | Param::Player { .. }) => {
                self.hosted_hear(owner, param);
            }
            (_, Param::Global(k)) => {
                play.tweak_modulator(owner, param, s.globals.value(*k as usize));
            }
            (Owner::Track(i), &Param::Node { node, param, .. }) => {
                let n = lane(i).and_then(|l| l.modular.node(node));
                if let Some(&v) = n.and_then(|n| n.params.get(param as usize)) {
                    play.tweak(i, way, node, param as usize, v)?;
                }
            }
            (_, &Param::Module { module, param, .. }) => {
                let bus = |id| s.routing.buses.iter().position(|b| b.id == id);
                let place = match owner {
                    Owner::Track(i) => Some(Place::Track(i)),
                    Owner::Bus(id) => bus(id).map(Place::Bus),
                    _ => None,
                };
                let patch = match place {
                    Some(Place::Track(i)) => lane(i).map(|l| &l.sound),
                    Some(Place::Bus(i)) => Some(&s.routing.buses[i].effects),
                    None => None,
                };
                let m = patch.and_then(|p| p.module(p.index_of(module)?));
                let v = m.and_then(|m| m.params.get(param as usize));
                if let (Some(place), Some(&v)) = (place, v) {
                    play.set_sound(place, way, vec![(module, param as usize, v)]);
                }
            }
            (Owner::Track(_), p)
                if way.out().is_some() || matches!(p, Param::Rig(_) | Param::Edge { .. }) =>
            {
                if let Some(v) = auto::read(s, owner, param) {
                    play.tweak_modulator(owner, param, v);
                }
            }
            _ => {}
        }
        Ok(())
    }

    pub(super) fn midi_control(&mut self, control: u8, value: u8, ago: Duration) -> Result<()> {
        // Pedals and channel mode messages belong to notes, not to mixing.
        if self.now.session.tracks.is_empty() || control == 64 || control >= 120 {
            return Ok(());
        }
        if self.midi.learning {
            let (target, name) = self.midi.learn.take().unwrap_or_else(|| {
                let (target, name) = &TARGETS[self.midi.target];
                (target.clone(), name.to_string())
            });
            self.midi.map.retain(|m| m.0 != control && m.1 != target);
            self.midi.map.push((control, target));
            self.midi.learning = false;
            self.status = said!("Controller {control} now moves {name}", control, name);
            return Ok(());
        }
        let found = self.midi.map.iter().find(|m| m.0 == control);
        let Some(target) = found.map(|m| m.1.clone()) else {
            return Ok(());
        };
        // The mouse owns the session until its drag ends.
        if self.drag.is_some() {
            return Ok(());
        }
        let x = value.min(127) as f64 / 127.;
        if self.armed() {
            let centred = ((value as f32 - 64.) / 63.).clamp(-1., 1.) / 2. + 0.5;
            let v = if target == Target::Pan {
                centred
            } else {
                x as f32
            };
            let aimed = self.aimed(&target, v);
            if let Some((owner, param, v)) = aimed.filter(|a| self.strand_writes(a.0)) {
                self.controller(owner, param, v, ago);
                return Ok(());
            }
        }
        if matches!(target, Target::Param { .. }) {
            return self.midi_param_moved(target, x as f32);
        }
        let gesture = Some((self.now.id, target.clone()));
        let fresh = self.midi.gesture != gesture || self.saved == self.now.id;
        let base = fresh.then(|| self.now.clone());
        let s = &mut self.now.session;
        let lane = &mut s.tracks[self.now.track].lane;
        match target {
            Target::Volume => lane.volume = x,
            Target::Pan => lane.pan = ((value as f64 - 64.) / 63.).clamp(-1., 1.),
            Target::Master => s.master = x as f32,
            Target::Cutoff => {
                let Some(d) = lane.chain.iter_mut().find(|d| d.fx == Fx::Filter) else {
                    self.status = say("Add a filter to use the cutoff controller").into();
                    return Ok(());
                };
                d.amount = (30. * (20000f64 / 30.).xpowf(x)).clamp(30., 20000.);
                // Playback restarts once, after the knob rests.
                self.midi.rebuild_at = Some(Instant::now() + REST);
            }
            Target::Param { .. } => {}
        }
        if let Some(base) = base {
            self.commit(base);
            self.midi.gesture = Some((self.now.id, target.clone()));
        }
        if target != Target::Cutoff {
            self.update_mix();
        }
        Ok(())
    }

    pub(super) fn midi_tick(&mut self) -> Result<()> {
        self.inst_tick()?;
        // A save that began since the last tick owns the current revision.
        let busy = self.busy();
        if busy && !self.midi.busy {
            self.midi.gesture = None;
            self.midi.moved = None;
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
        let events = self.control_messages();
        let connected = self.control.lost.take().is_none();
        let taking = self.midi.take.is_some();
        let lost = self.control.ports.overflowed();
        let mut full = None;
        if lost || !connected {
            self.playing.unheard();
        }
        let broken = self.midi.idle_cue.as_ref().is_some_and(|c| c.failed());
        if lost || broken || self.hand_broken() {
            self.midi_silence();
        }
        self.hand_tick()?;
        if self.midi.monitor && !self.hand_lives() && self.cue().is_none() {
            match audio::audition::Cue::through(&self.rig(), self.now.session.chosen) {
                Ok(c) => self.midi.idle_cue = Some(c),
                Err(e) => {
                    self.midi.monitor = false;
                    self.status = said!("MIDI cue stopped • {e}", e);
                }
            }
        }
        // A track that is heard live needs no voices beside it.
        let plain = !self.hand_lives();
        let own = !events.is_empty() || self.playing.holding();
        if plain && (self.midi.monitor || self.midi.voiced.is_some() || own) {
            self.midi_arm();
        }
        if plain && (self.midi.monitor || own) {
            let s = &self.now.session;
            let seq = s
                .tracks
                .get(self.now.track)
                .and_then(|t| t.lane.sequence.as_ref());
            let bpm = s.bpm_at(self.cursor);
            let none = session::notefx::Chain::default();
            let (chain, seed) = seq.map_or((&none, 0), |q| (&q.fx, q.seed));
            let seed = session::notefx::hash(s.play.seed as u64, seed as u64);
            let cue = self.play.as_mut().map(|p| &mut p.cue);
            if let Some(cue) = cue.or(self.midi.idle_cue.as_mut()) {
                cue.effects(chain, seed, bpm);
            }
            self.fx_board();
        }
        for (at, message, slot, struck) in events {
            self.playing.watch(message, slot);
            if self.live.pads && !self.midi_recording() && !self.recording() && self.drag.is_none()
            {
                let key = match message {
                    LiveMidi::On { key, velocity: 1.., .. } => Some(key),
                    _ => None,
                };
                if let Some(key) = key.filter(|k| PAD_KEYS.contains(k)) {
                    self.launch_pad((key - PAD_KEYS.start()) as usize)?;
                }
            }
            let mine = self.hears(self.now.track, slot, message);
            let take = self.midi.take.as_ref().map(|t| t.frame(at));
            let raw = message;
            self.handplay.struck(raw);
            // The board knows which key went down for this one.
            let port = (slot != piano::SLOT).then(|| self.control.ports.id_of(slot));
            let heard = self.midi.monitor || slot == piano::SLOT;
            let struck = struck || heard && self.hand_play(port, raw, at);
            let message = self.live_correct(take.unwrap_or(self.cursor), raw);
            if mine {
                if let Err(e) = self.live_note(message) {
                    self.status = said!("{e:#}", e);
                }
            }
            if self.live.running {
                self.live_midi(at, raw, slot);
            }
            // Whatever goes nowhere else may be wanted afterwards.
            // A step that is written down is no part of a phrase.
            let idle = self.live.take.is_none() && self.live.dub.is_none();
            let note = matches!(raw, LiveMidi::On { .. } | LiveMidi::Off { .. });
            let idle = idle && !(mine && note && self.stepping());
            if self.midi.take.is_none() && idle {
                self.tape_midi(at, raw, slot);
            }
            if heard {
                self.hand_thru(slot, raw);
            }
            // With others armed, or switched off, it is not the selected track
            // that is heard. What has gone down comes up in any case.
            let down = matches!(raw, LiveMidi::On { velocity: 1.., .. });
            let here = !down || self.hand_heard().contains(&self.now.track);
            if heard && mine && here {
                self.control.external.thru(self.now.track, message);
                if struck || down && !plain || self.hosted_play(message) {
                    // Heard through its track, or from the plug-in, along with
                    // the song.
                } else if let Some(cue) = self.cue() {
                    if let Err(e) = cue.play(message) {
                        self.status = e.to_string().into();
                    }
                }
            }
            if let (true, LiveMidi::Control { .. }) = (mine, message) {
                self.patch_control(message);
            }
            if self.live.running || self.recording() {
                continue;
            }
            if let Some(take) = self.midi.take.as_mut().filter(|_| mine) {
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
                if self.sync.enabled() && channel % 16 == 15 && (16..32).contains(&control) {
                    continue;
                }
                self.midi_control(control, value, at.elapsed())?;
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
            self.tempo_settled(now)?;
            if self.midi.rebuild_at.is_some_and(|at| now >= at) {
                self.midi.rebuild_at = None;
                if !self.live.running {
                    self.rebuild()?;
                    self.midi_settings()?;
                } else {
                    // Clips go on. Devices and patches have heard it already.
                    self.patch_sync()?;
                    self.sound_sync();
                }
            }
        }
        if !connected {
            self.live_drop();
            self.midi.learning = false;
            self.control_cancel_learn();
            ensure!(!taking, "MIDI input disconnected. Recorded notes are kept");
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

    /// Add or remove a note at a step of the bar in view, with the keyboard.
    fn step(a: &mut Studio, step: u32, key: u8) -> Result<()> {
        a.roll_command(Key::Escape)?;
        let at = a.midi.roll.bar() * BAR + step * STEP;
        a.midi.roll.cursor = (at, key);
        let on = |n: &session::Note| n.key == key && n.tick <= at && n.tick + n.len > at;
        let found = a.midi.roll.notes().iter().any(on);
        a.roll_command(if found { Key::Delete } else { Key::Insert })
    }

    #[test]
    fn tools_fit_the_panel_for_every_kind_of_track() -> Result<()> {
        let mut a = Studio::new(None)?;
        a.midi_tool(0, 1)?;
        for track in 0..a.now.session.tracks.len() {
            a.now.track = track;
            a.now.clip = 0;
            assert_eq!(a.midi_tools().len(), 20);
        }
        Ok(())
    }

    #[test]
    fn multi_bar_editing_and_undo() -> Result<()> {
        let mut a = Studio::new(None)?;
        let classic = a.now.session.tracks[0].lane.clone();
        // The first edit gives the notes to the clip.
        step(&mut a, 1, 61)?;
        assert!(a.now.session.tracks[0].lane.phrased());
        a.action(Undo)?;
        a.midi_tool(1, 1)?;
        assert_eq!(sequence(&a).bars, 2);
        assert_eq!(sequence(&a).notes.len(), classic.notes.len());
        a.midi_tool(2, 1)?;
        a.midi_tool(7, 1)?;
        step(&mut a, 4, 72)?;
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
        step(&mut a, 5, 72)?;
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
        assert_eq!(sequence(&a).instrument, Instrument::Patch);
        step(&mut a, 0, 60)?;
        assert_eq!(sequence(&a).patch.as_ref().unwrap().zones[0].root, 60);
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("in.mid");
        let mut seq = Sequence::new(90, 3);
        seq.toggle(BAR * 2, 50, BAR, 70)?;
        write_sequence_as(&path, &seq, None)?;
        a.midi_drop(&path)?;
        assert_eq!(sequence(&a).notes, seq.notes);
        assert_eq!((sequence(&a).bars, sequence(&a).bpm), (3, 120.into()));
        assert!(a.status.contains("90"));
        Ok(())
    }

    #[test]
    fn controller_moves_share_one_undo_step() -> Result<()> {
        let mut a = Studio::new(None)?;
        let volume = a.now.session.tracks[0].lane.volume;
        for v in [10, 60, 127] {
            a.midi_control(7, v, Duration::ZERO)?;
        }
        assert_eq!(a.undo.len(), 1);
        assert_eq!(a.now.session.tracks[0].lane.volume, 1.);
        a.action(Undo)?;
        assert_eq!(a.now.session.tracks[0].lane.volume, volume);
        a.midi.learning = true;
        a.midi_control(20, 1, Duration::ZERO)?;
        assert_eq!(a.now.session.tracks[0].lane.volume, volume);
        a.midi_control(20, 0, Duration::ZERO)?;
        assert_eq!(a.now.session.tracks[0].lane.volume, 0.);
        a.midi_control(7, 127, Duration::ZERO)?;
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
            map: Session::default().sections(),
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

    /// Hits as the notes panel registers them, over a one-bar pattern.
    fn roll_hits(a: &mut Studio) {
        let hit = |part, y, h| Hit {
            action: Roll(part),
            x: 64.,
            y,
            w: 980.,
            h,
        };
        a.tab = Tab::Notes;
        a.hits = vec![
            hit(Part::Grid, 100., 156.),
            hit(Part::Velocity, 260., 60.),
            hit(Part::Ruler, 80., 20.),
        ];
        a.roll_sync();
    }
    fn spot(a: &Studio, tick: f64, key: i32) -> (f32, f32) {
        let f = a.midi.roll.frame(a.roll_grid());
        (f.x(tick), f.y(key) + f.row / 2.)
    }
    fn drag(a: &mut Studio, from: (f64, i32), to: (f64, i32), finish: bool) -> Result<()> {
        let ((x, y), (p, q)) = (spot(a, from.0, from.1), spot(a, to.0, to.1));
        a.press(x, y)?;
        a.motion((x + p) / 2., (y + q) / 2.);
        a.motion(p, q);
        if finish {
            a.release()?;
        }
        Ok(())
    }
    fn notes(a: &Studio) -> Vec<session::Note> {
        a.now.session.tracks[a.now.track].sequence().unwrap().notes
    }

    #[test]
    fn every_roll_gesture_is_one_undo_step() -> Result<()> {
        let mut a = Studio::new(None)?;
        roll_hits(&mut a);
        let mut states = vec![notes(&a)];
        let shift = |a: &mut Studio, on| a.modifiers(on, false, false);
        // Draw, move, resize, set velocity, then keys and a right click.
        drag(&mut a, (130., 62), (460., 62), true)?;
        states.push(notes(&a));
        drag(&mut a, (300., 62), (430., 64), true)?;
        states.push(notes(&a));
        shift(&mut a, false);
        drag(&mut a, (596., 64), (830., 64), true)?;
        states.push(notes(&a));
        let x = spot(&a, 242., 64).0;
        a.press(x, 300.)?;
        a.motion(x, 265.);
        a.release()?;
        states.push(notes(&a));
        for _ in 0..4 {
            a.roll_key(Key::Nudge(1), true)?;
        }
        a.roll_key_up()?;
        states.push(notes(&a));
        for k in [Key::Duplicate, Key::Cut, Key::Paste, Key::Length(-1)] {
            a.roll_key(k, false)?;
            a.roll_key_up()?;
            states.push(notes(&a));
        }
        let (x, y) = spot(&a, 1000., 64);
        a.secondary(x, y)?;
        states.push(notes(&a));
        assert_eq!(a.undo.len(), states.len() - 1);
        for w in states.windows(2) {
            assert_ne!(w[0], w[1]);
        }
        for s in &states {
            let key = |n: &session::Note| (n.tick, n.key);
            assert!(s.windows(2).all(|w| key(&w[0]) < key(&w[1])));
        }
        for s in states.iter().rev().skip(1) {
            a.action(Undo)?;
            assert_eq!(&notes(&a), s);
        }
        assert!(!a.dirty());
        for s in states.iter().skip(1) {
            a.action(Redo)?;
            assert_eq!(&notes(&a), s);
        }
        Ok(())
    }

    #[test]
    fn cancelled_and_empty_gestures_leave_no_undo_step() -> Result<()> {
        let mut a = Studio::new(None)?;
        roll_hits(&mut a);
        let before = notes(&a);
        for (from, to) in [((130., 62), (460., 62)), ((40., 60), (400., 65))] {
            drag(&mut a, from, to, false)?;
            a.roll_key(Key::Escape, false)?;
            a.motion(500., 200.);
            a.release()?;
            assert_eq!(notes(&a), before);
        }
        a.roll_key(Key::All, false)?;
        a.roll_key(Key::Transpose(2), false)?;
        a.roll_key(Key::Escape, false)?;
        a.roll_key_up()?;
        // Selecting, copying, scrolling and a change that changes nothing.
        for k in [
            Key::Copy,
            Key::Quantize(true, true),
            Key::Pick(1),
            Key::Zoom(1),
            Key::Scroll(1, 1),
            Key::Grid(1),
            Key::Help,
            Key::Escape,
        ] {
            a.roll_key(k, false)?;
            a.roll_key_up()?;
        }
        a.secondary(70., 101.).ok();
        assert_eq!(notes(&a), before);
        assert!(a.undo.is_empty() && !a.dirty());
        Ok(())
    }

    #[test]
    fn notes_changed_in_the_roll_survive_reopening() -> Result<()> {
        let mut a = Studio::new(None)?;
        roll_hits(&mut a);
        // The first edit gives the notes to the clip.
        drag(&mut a, (40., 60), (160., 61), true)?;
        assert!(a.now.session.tracks[0].lane.phrased());
        a.roll_command(Key::Transpose(12))?;
        a.roll_command(Key::LengthFine(1))?;
        assert_eq!(sequence(&a).notes[0].len, STEP + 5);
        a.roll_command(Key::All)?;
        a.roll_command(Key::Duplicate)?;
        assert_eq!((sequence(&a).bars, sequence(&a).notes.len()), (2, 20));
        a.roll_command(Key::Velocity(-20))?;
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("roll.tcs");
        a.now.session.save(&path, false)?;
        let mut b = Studio::new(Some(&path))?;
        assert_eq!(sequence(&b), sequence(&a));
        // The reopened copy can be edited again.
        roll_hits(&mut b);
        b.roll_command(Key::All)?;
        b.roll_command(Key::Delete)?;
        assert!(sequence(&b).notes.is_empty());
        b.action(Undo)?;
        b.roll_sync();
        assert_eq!(sequence(&b), sequence(&a));
        assert_eq!(b.midi.roll.count(), 20);
        Ok(())
    }

    #[test]
    fn detail_edits_follow_their_note_past_its_neighbours() -> Result<()> {
        let mut a = Studio::new(None)?;
        a.midi_tool(0, 1)?;
        a.midi_edit("Notes", |s| {
            for (tick, key) in [(100, 60), (102, 50), (104, 70)] {
                s.toggle(tick, key, 60, 90)?;
            }
            Ok(())
        })?;
        // Detail opens on the note selected in the roll.
        a.roll_command(Key::Pick(1))?;
        a.roll_command(Key::Escape)?;
        a.roll_sync();
        a.midi.roll.choose(0);
        a.midi_tool(0, -1)?;
        for _ in 0..5 {
            a.midi_tool(4, 1)?;
        }
        a.midi_tool(11, -1)?;
        let s = sequence(&a);
        let order: Vec<_> = s.notes.iter().map(|n| (n.tick, n.key)).collect();
        assert_eq!(order, [(102, 50), (104, 70), (105, 60)]);
        assert_eq!(s.notes[2].expression.pressure, -5);
        assert!(s.notes[..2].iter().all(|n| n.expression.pressure == 0));
        // Moving on selects the next event in the roll too.
        a.midi_tool(1, -1)?;
        assert_eq!(a.midi.roll.first(), Some(1));
        // The roll keeps the order after the same kind of move.
        a.roll_command(Key::NudgeFine(-1))?;
        a.roll_command(Key::Velocity(1))?;
        let s = sequence(&a);
        assert_eq!((s.notes[0].tick, s.notes[0].velocity), (99, 91));
        Ok(())
    }

    #[test]
    fn playhead_and_clip_follow_swing_and_the_ruler_moves_playback() -> Result<()> {
        let mut a = Studio::new(None)?;
        roll_hits(&mut a);
        let t = &a.now.session.tracks[0];
        assert!(t.lane.swing > 0);
        let clock = Clock::new(t, BAR);
        for tick in (0..BAR).step_by(37) {
            let back = clock.tick(clock.frame(tick as f64));
            assert!((back - tick as f64).abs() < 0.05, "{tick} became {back}");
        }
        let window = a.midi.roll.window.unwrap();
        assert!(window.0 == 0. && (window.1 - BAR as f64).abs() < 0.1);
        // The second clip repeats the source, two seconds later.
        a.now.clip = 1;
        let x = spot(&a, 960., 60).0;
        a.press(x + 3., 90.)?;
        a.release()?;
        assert_eq!(a.cursor, 96000 + 48000);
        a.roll_tick();
        assert!((a.midi.roll.playhead.unwrap() - 960.).abs() < 0.1);
        a.midi.roll.cursor.0 = 480;
        a.roll_command(Key::Locate)?;
        assert_eq!(a.cursor, 96000 + 24000);
        assert!(a.undo.is_empty());
        // Outside every clip there is no playhead.
        a.cursor = 96000 * 6 + 10;
        a.roll_tick();
        assert_eq!(a.midi.roll.playhead, None);
        Ok(())
    }

    #[test]
    fn wheel_and_tracks_without_notes_keep_the_arrangement_controls() -> Result<()> {
        let mut a = Studio::new(None)?;
        roll_hits(&mut a);
        let (span, start) = (a.span, a.midi.roll.frame(a.roll_grid()));
        a.wheel(300., 150., 0., 1.)?;
        let f = a.midi.roll.frame(a.roll_grid());
        assert_eq!((f.top, a.span), (start.top + 2, span));
        a.modifiers(false, true, false);
        a.wheel(300., 150., 0., 1.)?;
        let f = a.midi.roll.frame(a.roll_grid());
        assert!(f.span < start.span && a.span == span);
        a.modifiers(false, false, false);
        a.wheel(300., 20., 0., 1.)?;
        assert!(a.span < span);
        assert!(a.roll_ready());
        // An audio track shows no roll, so its keys go to the arrangement.
        a.now.track = 1;
        a.roll_sync();
        assert!(!a.roll_ready());
        assert!(a.roll_command(Key::Insert).is_err());
        let (x, y) = (300., 150.);
        a.press(x, y)?;
        a.release()?;
        assert!(a.undo.is_empty());
        Ok(())
    }

    #[test]
    fn roll_edits_wait_for_recording_and_performance() -> Result<()> {
        let mut a = Studio::new(None)?;
        roll_hits(&mut a);
        a.live.running = true;
        assert!(a.roll_key(Key::Insert, false).is_err());
        assert!(a.press(300., 150.).is_err());
        assert!(a.secondary(300., 150.).is_err());
        a.roll_key(Key::Zoom(1), false)?;
        a.live.running = false;
        a.midi.take = Some(Take {
            recorder: Recorder::default(),
            began: Instant::now(),
            anchor: 0,
            map: Session::default().sections(),
            synced: false,
            aligned: false,
            looping: false,
        });
        assert!(a.roll_key(Key::Insert, false).is_err());
        assert!(a.press(300., 150.).is_err());
        assert!(a.secondary(300., 150.).is_err());
        assert!(a.undo.is_empty());
        Ok(())
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! How the values of several selected notes, events or clips lie together: a
//! small histogram for each value, with a centre, a spread and a chaos that can
//! be turned. The arithmetic is in `session/spread.rs`, the drawing in
//! `workspace/inspector/spread.rs`.
//!
//! A gesture keeps the values that it began with. Whatever is turned is worked
//! out from those again, so the way back ends where it began. The editor shows
//! the outcome all the while, and one undo step is made in the end: when the
//! pointer lets go, or when the keys go on to anything else.
use super::super::*;
use super::{number, Field};
use crate::audio::exact::Exact;
use crate::session::{
    elastic::{Edit as Stretched, MAX_CENTS, MAX_FORMANT},
    events::{Knob, Op},
    level::MAX_GAIN,
    spread::{centre, ends, histogram, spread, Range, Shape},
    Clip as Region,
};
use roll::spread::QUIET;

/// Bars in a histogram.
pub const BINS: usize = 32;
/// Decibels at which clips and events count as silent, as elsewhere.
const SILENT: f64 = -72.;
/// The widest spread.
const WIDEST: f64 = 8.;
/// Pixels of a drag that make one step.
const PULL: f32 = 3.;

/// What is selected.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Of {
    Notes,
    Events,
    Clips,
}
impl Of {
    pub fn section(self) -> &'static str {
        match self {
            Self::Notes => "Histograms of notes",
            Self::Events => "Histograms of events",
            Self::Clips => "Histograms of clips",
        }
    }
    fn count(self, n: usize) -> String {
        match self {
            Self::Notes => arrange::count(n, "note"),
            Self::Events => arrange::count(n, "event"),
            Self::Clips => arrange::count(n, "clip"),
        }
    }
    fn values(self) -> &'static [Value] {
        match self {
            Self::Notes => &Value::NOTES,
            Self::Events | Self::Clips => &Value::SOUND,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Value {
    Velocity,
    /// How fast the key comes up.
    Release,
    Gain,
    Pan,
    Timbre,
    Pressure,
    Chance,
    Length,
    /// How far a note begins from its grid line.
    Offset,
    Pitch,
    Formant,
    FadeIn,
    FadeOut,
}
impl Value {
    pub const NOTES: [Self; 9] = [
        Self::Velocity,
        Self::Release,
        Self::Gain,
        Self::Pan,
        Self::Timbre,
        Self::Pressure,
        Self::Chance,
        Self::Length,
        Self::Offset,
    ];
    pub const SOUND: [Self; 6] = [
        Self::Gain,
        Self::Pan,
        Self::Pitch,
        Self::Formant,
        Self::FadeIn,
        Self::FadeOut,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Velocity => "Velocity",
            Self::Release => "Release velocity",
            Self::Gain => "Gain",
            Self::Pan => "Pan",
            Self::Timbre => "Timbre",
            Self::Pressure => "Pressure",
            Self::Chance => "Chance",
            Self::Length => "Length",
            Self::Offset => "Off the grid",
            Self::Pitch => "Pitch",
            Self::Formant => "Formants",
            Self::FadeIn => "Fade in",
            Self::FadeOut => "Fade out",
        }
    }
    fn unit(self) -> &'static str {
        match self {
            Self::Velocity | Self::Release | Self::Pan => "",
            Self::Gain => " dB",
            Self::Timbre | Self::Pressure | Self::Chance => "%",
            Self::Length | Self::Offset => " ticks",
            Self::Pitch | Self::Formant => " st",
            Self::FadeIn | Self::FadeOut => " ms",
        }
    }
    /// What an arrow key moves a centre or a chaos by.
    fn step(self) -> f64 {
        match self {
            Self::Gain => 0.5,
            Self::Pitch | Self::Formant => 0.1,
            Self::Length => 5.,
            _ => 1.,
        }
    }
    /// A number of it without its unit.
    fn bare(self, x: f64) -> String {
        match self {
            Self::Gain => told!("{what:.1}", what = (x * 10.).round() / 10. + 0.),
            Self::Pitch | Self::Formant => told!("{what:.2}", what = (x * 100.).round() / 100. + 0.),
            _ => {
                let x = (x * 10.).round() / 10. + 0.;
                match x.fract() == 0. {
                    true => told!("{x:.0}", x),
                    false => told!("{x:.1}", x),
                }
            }
        }
    }
    pub fn text(self, x: f64) -> String {
        match self {
            Self::Pan => match x.round() as i32 {
                0 => "C".into(),
                n if n < 0 => told!("{what} L", what = -n),
                n => told!("{n} R", n),
            },
            Self::Gain if x <= QUIET => say("-inf dB").into(),
            _ => self.bare(x) + self.unit(),
        }
    }
    /// The stretch that its histogram shows. Values with no natural ends show
    /// where they are and some room beside.
    fn window(self, range: &Range, (low, high): (f64, f64)) -> (f64, f64) {
        let least = match self {
            Self::Gain => 12.,
            Self::Length => 240.,
            Self::Pitch | Self::Formant => 4.,
            Self::FadeIn | Self::FadeOut => 40.,
            _ => f64::INFINITY,
        };
        let (mut a, mut b) = (range.low, range.high);
        if least.is_finite() {
            let room = ((high - low) * 0.5).max(least / 2.);
            (a, b) = ((low - room).max(a), (high + room).min(b));
        }
        if range.whole {
            // As many whole values in every bar, or the bars look like a comb.
            let all = b.round() - a.round() + 1.;
            let wide = (all / BINS as f64).ceil() * BINS as f64;
            a = a.round() - ((wide - all) / 2.).floor() - 0.5;
            b = a + wide;
        }
        (a, b)
    }
}
/// The three controls.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Dial {
    #[default]
    Centre,
    Width,
    Chaos,
}
impl Dial {
    pub const ALL: [Self; 3] = [Self::Centre, Self::Width, Self::Chaos];
    pub fn name(self) -> &'static str {
        match self {
            Self::Centre => "Centre",
            Self::Width => "Spread",
            Self::Chaos => "Chaos",
        }
    }
}

/// One value of everything selected.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub of: Of,
    pub value: Value,
    pub count: usize,
    pub centre: f64,
    pub ends: (f64, f64),
    /// Values at the left and right edge of the histogram.
    pub window: (f64, f64),
    pub bins: Vec<u32>,
    range: Range,
}
impl Line {
    fn new(of: Of, value: Value, range: Range, all: &[f64]) -> Option<Self> {
        let (centre, ends) = (centre(all)?, ends(all)?);
        let window = value.window(&range, ends);
        Some(Self {
            of,
            value,
            count: all.len(),
            centre,
            ends,
            window,
            bins: histogram(all, window, BINS),
            range,
        })
    }
}
/// What a gesture stands on.
enum Base {
    /// The roll keeps its notes.
    Notes((u64, usize)),
    /// The project before it, and the same with notes in clips.
    Whole(Box<Revision>, Box<Session>),
}
struct Held {
    line: Line,
    old: Vec<f64>,
    base: Base,
    shape: Shape,
    new: Vec<f64>,
    bins: Vec<u32>,
    /// The control under the pointer, where it was taken, and what it was then.
    taken: Option<(Dial, (f32, f32), Shape)>,
}
#[derive(Default)]
pub struct Spreads {
    pub hidden: bool,
    seed: u32,
    lines: Vec<Line>,
    /// What the lines of the notes were made from.
    print: Option<u64>,
    held: Option<Held>,
}
impl Spreads {
    pub fn seed(&self) -> u32 {
        self.seed + 1
    }
    pub fn holding(&self) -> bool {
        self.held.is_some()
    }
    #[cfg(test)]
    pub fn lines(&self) -> &[Line] {
        &self.lines
    }
    pub fn line(&self, of: Of, value: Value) -> Option<&Line> {
        self.lines.iter().find(|l| (l.of, l.value) == (of, value))
    }
    fn held(&self, of: Of, value: Value) -> Option<&Held> {
        let own = |h: &&Held| (h.line.of, h.line.value) == (of, value);
        self.held.as_ref().filter(own)
    }
    /// The histogram as it is being made, while it is.
    pub fn trial(&self, of: Of, value: Value) -> Option<&[u32]> {
        let h = self.held(of, value).filter(|h| !h.shape.rests())?;
        Some(&h.bins)
    }
    fn shape(&self, of: Of, value: Value) -> Shape {
        let h = self.held(of, value);
        h.map_or(Shape::still(self.seed), |h| h.shape)
    }
    /// What a control says.
    pub fn says(&self, of: Of, value: Value, dial: Dial) -> String {
        let s = self.shape(of, value);
        match (dial, self.line(of, value)) {
            (Dial::Centre, Some(l)) => {
                value.text((l.centre + s.shift).clamp(l.range.low, l.range.high))
            }
            (Dial::Centre, None) => String::new(),
            (Dial::Width, _) => told!("{width:.0}%", width = s.width * 100.),
            (Dial::Chaos, _) => value.bare(s.chaos) + value.unit(),
        }
    }
    /// The lowest and the highest value.
    pub fn reach(&self, of: Of, value: Value) -> String {
        let now = self.held(of, value).and_then(|h| ends(&h.new));
        let Some((a, b)) = now.or_else(|| self.line(of, value).map(|l| l.ends)) else {
            return String::new();
        };
        match value.text(a) == value.text(b) {
            true => value.text(a),
            false => told!("{text} to {text2}", text = value.text(a), text2 = value.text(b)),
        }
    }
}

fn loud(gain: f32) -> f64 {
    (20. * f64::from(gain).max(1e-9).xlog10()).max(SILENT)
}
fn gain(db: f64) -> f64 {
    match db <= SILENT {
        true => 0.,
        false => 10f64.xpowf(db / 20.).min(MAX_GAIN.into()),
    }
}
fn ms(frames: u64) -> f64 {
    frames as f64 * 1000. / RATE as f64
}
fn frames(ms: f64) -> f64 {
    (ms.max(0.) * RATE as f64 / 1000.).round()
}
/// A value of a clip or an event.
fn heard(c: &Region, v: Value) -> f64 {
    let warp = c.elastic.as_ref();
    match v {
        Value::Gain => loud(c.level.gain),
        Value::Pan => f64::from(c.level.pan) * 100.,
        Value::Pitch => warp.map_or(0., |w| f64::from(w.cents()) / 100.),
        Value::Formant => warp.map_or(0., |w| f64::from(w.formant()) / 100.),
        Value::FadeIn => ms(edit::fade_len(c, true)),
        _ => ms(edit::fade_len(c, false)),
    }
}
/// The same for a clip of the arrangement. One with events of its own is
/// pitched with them, and its first one stands for all.
fn heard_whole(c: &Region, v: Value) -> f64 {
    let first = || c.events().and_then(|e| e.first());
    match (v, first()) {
        (Value::Pitch | Value::Formant, Some(e)) => heard(e, v),
        _ => heard(c, v),
    }
}
fn range_of(v: Value, all: &[&Region]) -> Range {
    let most = all.iter().map(|c| c.len).max().unwrap_or(0);
    let (low, high) = match v {
        Value::Gain => (SILENT, loud(MAX_GAIN)),
        Value::Pan => (-100., 100.),
        Value::Pitch => (-MAX_CENTS as f64 / 100., MAX_CENTS as f64 / 100.),
        Value::Formant => (-MAX_FORMANT as f64 / 100., MAX_FORMANT as f64 / 100.),
        _ => (0., ms(most)),
    };
    Range {
        low,
        high,
        whole: false,
    }
}
/// Whether new audio has to be made for it.
fn slow(v: Value) -> bool {
    matches!(v, Value::Pitch | Value::Formant)
}

impl Studio {
    /// Clips and events with several of their kind selected.
    fn spread_events(&self) -> Vec<&Region> {
        let shown = self.events_shown() || self.events_focused();
        let Some((track, place)) = self.events_host().filter(|_| shown) else {
            return vec![];
        };
        let c = self.now.session.tracks[track].lane.at_place(place);
        let all = c.and_then(|c| c.events()).unwrap_or_default();
        let picks = &self.event_desk().picks;
        picks.iter().filter_map(|k| all.get(*k)).collect()
    }
    /// Selected clips that have a value.
    fn spread_clips(&self, v: Value) -> Vec<(usize, usize)> {
        if self.arrange.folder.is_some() || self.arrange.on == arrange::On::Tracks {
            return vec![];
        }
        let mut all = self.picked();
        let sounds = |c: &(usize, usize)| self.now.session.tracks[c.0].sound_at(c.1);
        all.retain(|c| !slow(v) || sounds(c));
        all
    }
    fn spread_line(&self, of: Of, v: Value) -> Option<(Line, Vec<f64>)> {
        let (all, range) = match of {
            Of::Notes => {
                let roll = &self.midi.roll;
                (roll.spread_values(v), roll.spread_range(v))
            }
            Of::Events => {
                let all = self.spread_events();
                (all.iter().map(|e| heard(e, v)).collect(), range_of(v, &all))
            }
            Of::Clips => {
                let own = |&(i, j): &(usize, usize)| &self.now.session.tracks[i].lane.clips[j];
                let all: Vec<_> = self.spread_clips(v).iter().map(own).collect();
                let values = all.iter().map(|c| heard_whole(c, v)).collect();
                (values, range_of(v, &all))
            }
        };
        let line = (all.len() > 1).then(|| Line::new(of, v, range, &all))??;
        Some((line, all))
    }
    /// Bring the histograms up to date. Those of notes are only counted again
    /// when notes or the selection have changed.
    pub(super) fn spread_refresh(&mut self) {
        if self.inspector.spread.hidden || self.capturing() {
            self.inspector.spread.lines.clear();
            self.inspector.spread.print = None;
            return;
        }
        let notes = !self.picked_notes().is_empty();
        let print = notes.then(|| self.midi.roll.spread_print());
        let mut lines = std::mem::take(&mut self.inspector.spread.lines);
        if print.is_none() || print != self.inspector.spread.print {
            lines.clear();
            if notes && self.midi.roll.count() > 1 {
                let all = Of::Notes.values().iter();
                lines.extend(all.filter_map(|v| Some(self.spread_line(Of::Notes, *v)?.0)));
            }
        }
        lines.retain(|l| l.of == Of::Notes);
        for of in [Of::Events, Of::Clips] {
            let some = match of {
                Of::Events => self.event_desk().picks.len(),
                _ => self.arrange.clips.len(),
            };
            if some > 1 {
                // What is being turned stays as it was in its own row.
                let held = self.inspector.spread.held.as_ref().map(|h| &h.line);
                for v in of.values() {
                    let own = held.filter(|l| (l.of, l.value) == (of, *v)).cloned();
                    lines.extend(own.or_else(|| Some(self.spread_line(of, *v)?.0)));
                }
            }
        }
        self.inspector.spread.print = print;
        self.inspector.spread.lines = lines;
    }
    /// The rows of the inspector: what is selected, the field, its name and
    /// what it says. Those of clips come last.
    #[allow(clippy::type_complexity)]
    pub(super) fn spread_rows(&self) -> Vec<(Of, Field, &'static str, String)> {
        let s = &self.inspector.spread;
        let all = [
            (Of::Notes, self.picked_notes().len()),
            (Of::Events, self.spread_events().len()),
            (Of::Clips, self.spread_clips(Value::Gain).len()),
        ];
        let mut out = vec![];
        for (of, _) in all.into_iter().filter(|a| a.1 > 1) {
            if out.is_empty() {
                // What they all go by stands above the first of them.
                out.push((
                    of,
                    Field::Histograms,
                    "Histograms",
                    super::on_off(!s.hidden),
                ));
                if !s.hidden {
                    out.push((of, Field::Seed, "Seed", s.seed().to_string()));
                }
            }
            let own = s.lines.iter().filter(|l| l.of == of);
            out.extend(own.map(|l| {
                (
                    of,
                    Field::Spread(of, l.value),
                    l.value.name(),
                    s.reach(of, l.value),
                )
            }));
        }
        out
    }
    /// The row with the focus, if it is a histogram.
    pub(in crate::studio) fn spread_focus(&self) -> Option<(Of, Value)> {
        match self.inspector.rows.get(self.inspector.at)?.field {
            Field::Spread(of, v) => Some((of, v)),
            _ => None,
        }
    }
    /// A histogram has the keys.
    pub(in crate::studio) fn spread_ready(&self) -> bool {
        self.inspector.focus && self.spread_focus().is_some()
    }
    /// The row that a command is about: the one with the focus or being turned,
    /// or else the first.
    fn spread_aim(&self) -> Option<(Of, Value)> {
        let s = &self.inspector.spread;
        let held = s.held.as_ref().map(|h| (h.line.of, h.line.value));
        let first = || s.lines.first().map(|l| (l.of, l.value));
        held.or_else(|| self.spread_focus()).or_else(first)
    }
    pub(in crate::studio) fn spread_refusal(&self) -> Option<&'static str> {
        if self.live.running {
            return Some(commands::LIVE);
        }
        if self.capturing() {
            return Some(commands::TAKING);
        }
        if self.inspector.spread.hidden {
            return Some("Show the histograms in the inspector first");
        }
        let none = self.spread_aim().is_none();
        none.then_some("Select several notes, events or clips first")
    }

    // ------------------------------------------------------------- the gesture

    fn spread_begin(&mut self, of: Of, v: Value) -> Result<()> {
        if self.inspector.spread.held(of, v).is_some() {
            return Ok(());
        }
        self.spread_finish()?;
        self.editable()?;
        let line = self.spread_line(of, v);
        let (line, old) = line.context("Select several of them first")?;
        let base = match of {
            Of::Notes => Base::Notes(self.midi.roll.source().context("Select notes first")?),
            _ => {
                self.finish_write();
                let phrased = self.now.session.phrased()?;
                Base::Whole(Box::new(self.now.clone()), Box::new(phrased))
            }
        };
        let s = &mut self.inspector.spread;
        s.held = Some(Held {
            new: old.clone(),
            bins: line.bins.clone(),
            shape: Shape::still(s.seed),
            line,
            old,
            base,
            taken: None,
        });
        Ok(())
    }
    /// Work the values out again and show them.
    fn spread_shape(&mut self, change: impl FnOnce(&mut Shape)) -> Result<()> {
        let Some(mut h) = self.inspector.spread.held.take() else {
            return Ok(());
        };
        change(&mut h.shape);
        let (low, high) = (h.line.range.low, h.line.range.high);
        let s = &mut h.shape;
        s.shift = s.shift.clamp(low - h.line.centre, high - h.line.centre);
        s.width = s.width.clamp(0., WIDEST);
        s.chaos = s.chaos.clamp(0., high - low);
        h.new = spread(&h.old, s, &h.line.range);
        h.bins = histogram(&h.new, h.line.window, BINS);
        let shown = self.spread_show(&h);
        let (of, v) = (h.line.of, h.line.value);
        self.inspector.spread.held = Some(h);
        let s = &self.inspector.spread;
        let [centre, wide, chaos] = Dial::ALL.map(|d| s.says(of, v, d));
        let later = if slow(v) {
            "   •   Heard once it is applied"
        } else {
            ""
        };
        self.status = said!(
            "{what}   •   Centre {centre}   •   Spread {wide}   •   Chaos {chaos}{later}",
            what = v.name(),
            centre,
            wide,
            chaos,
            later
        );
        shown
    }
    fn spread_show(&mut self, h: &Held) -> Result<()> {
        let v = h.line.value;
        match &h.base {
            Base::Notes(source) => {
                ensure!(
                    self.midi.roll.source() == Some(*source),
                    "The notes changed"
                );
                match h.shape.rests() {
                    true => self.midi.roll.spread_drop(),
                    false => self.midi.roll.spread_show(v, &h.new),
                }
            }
            Base::Whole(base, phrased) => {
                self.now = (**base).clone();
                if !h.shape.rests() && !slow(v) {
                    let mut s = (**phrased).clone();
                    self.spread_put(&mut s, h)?;
                    self.now.session = s;
                }
                self.arrange_refresh();
            }
        }
        Ok(())
    }
    /// Give clips or events their new values, where that takes no time.
    fn spread_put(&self, s: &mut Session, h: &Held) -> Result<()> {
        if h.line.of == Of::Events {
            let (track, place) = self.events_host().context("Select an audio clip first")?;
            let picks = self.event_desk().picks.clone();
            let op = Op::Each(knob(h.line.value), plain(h));
            s.edit_events(track, place, &picks, &op, &Default::default())?;
            return Ok(());
        }
        let clips = self.spread_clips(h.line.value).into_iter();
        for ((i, j), to) in clips.zip(plain(h)).filter(|c| !c.1.is_nan()) {
            let c = s.tracks.get_mut(i).and_then(|t| t.lane.clips.get_mut(j));
            let c = c.context("The clip changed meanwhile")?;
            match h.line.value {
                Value::Gain => c.level.gain = to as f32,
                Value::Pan => c.level.pan = to as f32,
                v => edit::set_fade(c, v == Value::FadeIn, to as u64),
            }
        }
        Ok(())
    }
    /// Leave everything as it was.
    pub(in crate::studio) fn spread_cancel(&mut self) -> bool {
        let Some(h) = self.inspector.spread.held.take() else {
            return false;
        };
        self.spread_restore(h.base);
        self.status = say("Cancelled. Nothing changed").into();
        true
    }
    fn spread_restore(&mut self, base: Base) {
        match base {
            Base::Notes(_) => self.midi.roll.spread_drop(),
            Base::Whole(base, _) => {
                self.now = *base;
                self.arrange_refresh();
            }
        }
    }
    /// Keep what the gesture has made, as one undo step.
    pub(in crate::studio) fn spread_finish(&mut self) -> Result<()> {
        let Some(h) = self.inspector.spread.held.take() else {
            return Ok(());
        };
        let v = h.line.value;
        let label = told!("{what} of {count}", what = v.name(), count = h.line.of.count(h.old.len()));
        let same = h.shape.rests() || h.new == h.old;
        match &h.base {
            Base::Notes(source) => {
                self.midi.roll.spread_drop();
                if same || self.midi.roll.source() != Some(*source) {
                    return Ok(());
                }
                let edit = self.midi.roll.spread_edit(v, &h.new, &label);
                edit.map_or(Ok(()), |e| self.roll_apply(e))
            }
            Base::Whole(base, phrased) => {
                self.now = (**base).clone();
                if same {
                    self.arrange_refresh();
                    return Ok(());
                }
                if h.line.of == Of::Events {
                    let picks = self.event_desk().picks.clone();
                    let steps = vec![(picks, Op::Each(knob(v), plain(&h)))];
                    return self.events_run(steps, "Changing events", label);
                }
                if slow(v) {
                    return self.spread_tune(&h, label);
                }
                let mut next = (**phrased).clone();
                self.spread_put(&mut next, &h)?;
                self.arrange_change(&label, |s| {
                    *s = next;
                    Ok(())
                })
            }
        }
    }
    /// Pitch clips away from the window, one after the other, as one edit.
    fn spread_tune(&mut self, h: &Held, label: String) -> Result<()> {
        let v = h.line.value;
        let clips = self.spread_clips(v).into_iter();
        let to = h.old.iter().zip(&h.new).zip(plain(h));
        let jobs: Vec<_> = clips
            .zip(to)
            .filter(|(_, ((old, new), _))| old != new)
            .map(|(at, ((old, new), to))| (at, to, ((new - old) * 100.).round()))
            .collect();
        for (at, ..) in &jobs {
            // Said now, and not after half of the work.
            self.now.session.flat(at.0)?;
        }
        let ids = self.now.id;
        self.wave_submit(clip::Task {
            work: Box::new(move |s, progress| {
                let mut new = s.clone();
                for ((i, j), to, by) in jobs {
                    let c = new.tracks.get(i).and_then(|t| t.lane.clips.get(j));
                    let events = c.and_then(|c| c.events()).map(<[Region]>::to_vec);
                    match events {
                        Some(all) => {
                            // Its events keep their distances.
                            let own = |e: &Region| heard(e, v) * 100. + by;
                            let op = Op::Each(knob(v), all.iter().map(own).collect());
                            let picks: Vec<usize> = (0..all.len()).collect();
                            let place = session::takes::Place::Clip(j);
                            new.edit_events(i, place, &picks, &op, progress)?;
                        }
                        None => {
                            let edit = match v {
                                Value::Pitch => Stretched::Pitch(to as i32),
                                _ => Stretched::Formant(to as i32),
                            };
                            let done = new.warped(i, j, &[edit], progress)?;
                            new.adopt_along(done, (i, j), false)?;
                        }
                    }
                }
                new.check_whole()?;
                Ok(Box::new(move |r: &mut Revision| {
                    ensure!(r.id == ids, "The arrangement changed meanwhile. Try again");
                    r.session = new;
                    Ok(())
                }))
            }),
            doing: "Tuning clips",
            done: told!("{label}   •   Ctrl+Z to undo", label),
            shown: None,
            tempo: None,
        })
    }

    // ------------------------------------------------------------------ input

    /// Turn a control of a histogram by some steps.
    pub(super) fn spread_turn(
        &mut self,
        (of, v): (Of, Value),
        dial: Dial,
        d: i32,
        fine: bool,
    ) -> Result<()> {
        self.spread_begin(of, v)?;
        let whole = self
            .inspector
            .spread
            .line(of, v)
            .is_none_or(|l| l.range.whole);
        let by = f64::from(d) * if fine && !whole { 0.1 } else { 1. };
        self.spread_shape(|s| turned(s, *s, v, dial, by))
    }
    /// A key of the row with the focus.
    pub(in crate::studio) fn spread_step(&mut self, dial: Dial, d: i32) -> Result<()> {
        let row = self.spread_focus().context("Choose a histogram first")?;
        self.spread_turn(row, dial, d, false)
    }
    /// The same for a click with the right button, which is a whole edit.
    pub(in crate::studio) fn spread_click(&mut self, k: usize, dial: Dial, d: i32) -> Result<()> {
        self.inspector.at = k;
        let row = self.spread_focus().context("Choose a histogram first")?;
        self.spread_turn(row, dial, d, self.midi.roll.mods.shift)?;
        self.spread_finish()
    }
    pub(super) fn spread_press(&mut self, k: usize, dial: Dial, x: f32, y: f32) -> Result<()> {
        (self.inspector.at, self.inspector.focus) = (k, true);
        self.arrange.focus = false;
        if self.wave.twice() {
            return self.spread_ask(Some(dial));
        }
        let (of, v) = self.spread_focus().context("Choose a histogram first")?;
        self.spread_begin(of, v)?;
        self.spread_shape(|_| {})?;
        if let Some(h) = &mut self.inspector.spread.held {
            h.taken = Some((dial, (x, y), h.shape));
        }
        Ok(())
    }
    /// Whether the pointer turns a control.
    pub(super) fn spread_motion(&mut self, x: f32, y: f32) -> bool {
        let held = self.inspector.spread.held.as_ref();
        let Some((h, (dial, from, was))) = held.and_then(|h| Some((h, h.taken?))) else {
            return false;
        };
        let steps = ((x - from.0 + from.1 - y) / PULL).round();
        let fine = self.midi.roll.mods.shift;
        let by = f64::from(steps) * if fine { 0.1 } else { 1. };
        let mut to = was;
        turned(&mut to, was, h.line.value, dial, by);
        if to != h.shape {
            if let Err(e) = self.spread_shape(|s| *s = to) {
                self.status = said!("{e:#}", e);
            }
        }
        true
    }
    pub(in crate::studio) fn spread_escape(&mut self) -> Result<()> {
        match self.spread_cancel() {
            true => Ok(()),
            false => self.inspect_leave(),
        }
    }
    /// Another seed. A gesture that goes on takes it over.
    pub(in crate::studio) fn spread_reseed(&mut self, d: i32) -> Result<()> {
        let s = &mut self.inspector.spread;
        s.seed = (i64::from(s.seed) + i64::from(d)).rem_euclid(SEEDS) as u32;
        self.spread_seeded()
    }
    fn spread_seeded(&mut self) -> Result<()> {
        let seed = self.inspector.spread.seed;
        if self.inspector.spread.held.is_some() {
            self.spread_shape(|s| s.seed = seed)?;
        }
        self.status = said!("Chaos goes by seed {seed}", seed = seed + 1);
        Ok(())
    }
    pub(super) fn spread_seed_set(&mut self, text: &str) -> Result<()> {
        let n = number(text)?.0;
        ensure!(
            (1. ..=SEEDS as f64).contains(&n),
            "Seeds go from 1 to {SEEDS}",
            SEEDS);
        self.inspector.spread.seed = n as u32 - 1;
        self.spread_seeded()
    }
    pub(in crate::studio) fn spread_toggle(&mut self) -> Result<()> {
        self.spread_finish()?;
        let s = &mut self.inspector.spread;
        s.hidden ^= true;
        self.status = match s.hidden {
            true => "Histograms hidden",
            false => "Histograms shown for selections of two or more",
        }
        .into();
        Ok(())
    }
    /// Ask for the number of one control, or of all three.
    pub(in crate::studio) fn spread_ask(&mut self, dial: Option<Dial>) -> Result<()> {
        if let Some(why) = self.spread_refusal() {
            bail!(why);
        }
        let (of, v) = self.spread_aim().context("Choose a histogram first")?;
        let s = &self.inspector.spread;
        let l = s.line(of, v).context("Choose a histogram first")?;
        let shape = s.shape(of, v);
        let centre = v.bare(l.centre + shape.shift);
        let (wide, chaos) = (told!("{width:.0}%", width = shape.width * 100.), v.bare(shape.chaos));
        let (of_what, unit) = (of.count(l.count), v.unit().trim());
        let unit = match (v, unit) {
            (Value::Pan, _) => "-100 is left and 100 is right",
            (_, "") => "",
            (_, u) => u,
        };
        let name = v.name();
        let (title, text, note) = match dial {
            None => (
                told!("{name} of {of_what}", name, of_what),
                told!("{centre}, {wide}, {chaos}", centre, wide, chaos),
                say("Centre, spread and chaos, such as 80, 50%, 5").to_string(),
            ),
            Some(Dial::Centre) => (
                told!("Centre of {name}, {of_what}", name = lang::lower(name), of_what),
                centre,
                say("Where their average goes, such as 80. Another value can go first: pan 20").into(),
            ),
            Some(Dial::Width) => (
                told!("Spread of {name}, {of_what}", name = lang::lower(name), of_what),
                wide,
                say("Percent of what it is. 0 makes them equal, 200 doubles the distances").into(),
            ),
            Some(Dial::Chaos) => (
                told!("Chaos of {name}, {of_what}", name = lang::lower(name), of_what),
                chaos,
                say("The farthest that chance may move one of them, either way").into(),
            ),
        };
        let note = match unit {
            "" => note,
            u => told!("{note}   •   {u}", note, u),
        };
        self.enter(entry::What::Spread(of, v, dial), &title, text, &note);
        Ok(())
    }
    /// Use what was typed, as one whole edit.
    pub(in crate::studio) fn spread_typed(
        &mut self,
        (of, mut v): (Of, Value),
        dial: Option<Dial>,
        text: &str,
    ) -> Result<()> {
        // The name of another value may go before the numbers.
        let low = text.trim().to_lowercase();
        let named = |x: &&Value| low.starts_with(&x.name().to_lowercase());
        let longest = |x: &&Value| x.name().len();
        let found = of.values().iter().filter(named).max_by_key(longest);
        let rest = found.map_or(&low[..], |x| {
            v = *x;
            &low[x.name().len()..]
        });
        let parts: Vec<&str> = match dial {
            Some(_) => vec![rest],
            None => rest.split([',', ';']).collect(),
        };
        ensure!(
            parts.len() <= 3,
            "Type a centre, a spread and a chaos: 80, 50%, 5"
        );
        let l = self.inspector.spread.line(of, v);
        let (mid, high) = l
            .map(|l| (l.centre, l.range))
            .map_or((0., 0.), |l| (l.0, l.1.high));
        let mut to = self.inspector.spread.shape(of, v);
        for (dial, part) in dial
            .map_or(Dial::ALL.to_vec(), |d| vec![d])
            .into_iter()
            .zip(parts)
        {
            if part.trim().is_empty() {
                continue;
            }
            match dial {
                Dial::Centre => {
                    let n = place(v, part)?;
                    // The number that was on show stands for the exact average.
                    if v.bare(n) != v.bare(mid + to.shift) {
                        to.shift = n.min(high) - mid;
                    }
                }
                Dial::Width => {
                    let (n, unit) = number(part)?;
                    ensure!(
                        n >= 0. && matches!(&unit[..], "" | "%"),
                        "Type a percentage such as 50%"
                    );
                    to.width = n / 100.;
                }
                Dial::Chaos => {
                    let n = number(part)?.0;
                    ensure!(
                        n >= 0.,
                        "Chaos goes either way already. Type a number from 0 up"
                    );
                    to.chaos = n;
                }
            }
        }
        self.spread_begin(of, v)?;
        self.spread_shape(|s| *s = to)?;
        self.spread_finish()?;
        self.inspect_refresh();
        Ok(())
    }
}
/// Seeds that can be chosen.
const SEEDS: i64 = 100_000;

fn knob(v: Value) -> Knob {
    match v {
        Value::Gain => Knob::Gain,
        Value::Pan => Knob::Pan,
        Value::Pitch => Knob::Pitch,
        Value::Formant => Knob::Formant,
        Value::FadeIn => Knob::FadeIn,
        _ => Knob::FadeOut,
    }
}
/// The new values as clips and events keep them. Those that stay are no number,
/// so that nothing is lost on the way to decibels and back.
fn plain(h: &Held) -> Vec<f64> {
    let one = |(new, old): (&f64, &f64)| match h.line.value {
        _ if new == old => f64::NAN,
        Value::Gain => gain(*new),
        Value::Pan => new / 100.,
        Value::Pitch | Value::Formant => (new * 100.).round(),
        _ => frames(*new),
    };
    h.new.iter().zip(&h.old).map(one).collect()
}
/// A typed centre.
fn place(v: Value, text: &str) -> Result<f64> {
    match v {
        Value::Pan => Ok(super::pan(text)? * 100.),
        Value::Gain if matches!(text.trim(), "-inf" | "off" | "-inf db") => Ok(SILENT),
        _ => Ok(number(text)?.0),
    }
}
/// `was` with one control turned by some steps.
fn turned(s: &mut Shape, was: Shape, v: Value, dial: Dial, by: f64) {
    *s = was;
    match dial {
        Dial::Centre => s.shift += by * v.step(),
        Dial::Width => s.width = ((s.width + by * 0.05) * 1000.).round() / 1000.,
        Dial::Chaos => s.chaos += by * v.step(),
    }
}

#[cfg(test)]
#[path = "spread_tests.rs"]
mod tests;

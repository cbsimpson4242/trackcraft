// SPDX-License-Identifier: GPL-3.0-or-later
//! The page of a generator: rows as lanes of steps, one value of the steps at a
//! time, and the settings of the row that is chosen. A drag changes the steps
//! on the page alone and is stored, as one undo step, when it is over. The
//! pattern of a strum is one such row, whose steps are strokes.
use super::*;
use crate::session::{
    notefx::{
        hash,
        rows::{address, all, at, own, Cell, Heads, CELL, ROWS},
        strokes::{self, strum, Stroke, Way, PATTERNS, STROKE},
        Probe, Spec,
    },
    tempo,
};

/// What can be clicked beside the controls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// A step of a row.
    Cell(u8, u8),
    /// The head of a row, and the lamp in it.
    Row(u8),
    Mute(u8),
}
/// Where the settings are among the controls: one ahead of what can be done
/// with whole rows, and the others behind it.
fn places() -> impl Iterator<Item = usize> {
    (3..4).chain(6..)
}
/// Bars that can be written at once.
const BARS: [u32; 7] = [1, 2, 4, 8, 16, 32, 64];
/// Values of a step and of a stroke, in the order they are gone through.
const NAMES: [&str; CELL.len()] = ["On", "Velocity", "Chance", "Repeats", "Length", "Tie"];
const STROKES: [&str; STROKE.len()] = ["Stroke", "Velocity", "Speed", "Strings"];
/// Height of a drag that goes from one end of a value to the other.
const THROW: f32 = 120.;
/// How long to wait before the song is searched again for a clip.
const AGAIN: Duration = Duration::from_millis(120);

/// A drag over the steps, with the device as it was and as it is.
struct Held {
    home: (usize, usize),
    old: Device,
    new: Device,
    /// Where it began, and the step there.
    from: (f32, f32),
    cell: (usize, usize),
    /// What a click gives to it, and a stroke to all under it.
    gives: (usize, i16),
    moved: bool,
    across: bool,
}
/// Which song and which effect the picture of the heads is about.
type Home = (u64, usize, usize);
pub(in crate::studio) struct Rows {
    pub row: usize,
    pub step: usize,
    pub field: usize,
    bars: usize,
    /// The steps have the keys.
    pub focus: bool,
    held: Option<Held>,
    probe: Option<(Home, Probe)>,
    asked: Option<Instant>,
    heads: Option<Heads>,
    /// How often a row was shaken.
    rolls: u64,
}
impl Default for Rows {
    fn default() -> Self {
        Self {
            row: 0,
            step: 0,
            field: 1,
            bars: 2,
            focus: false,
            held: None,
            probe: None,
            asked: None,
            heads: None,
            rolls: 0,
        }
    }
}
/// What the picture needs to know besides the device.
#[derive(Clone, Copy)]
pub struct Sight {
    pub row: usize,
    pub step: usize,
    pub field: usize,
    /// The keys go to the steps.
    pub focus: bool,
    pub heads: Option<Heads>,
}
fn strums(d: &Device) -> bool {
    d.kind == Kind::Strum
}
/// The names of the values that a step has.
fn names(d: &Device) -> &'static [&'static str] {
    match strums(d) {
        true => &STROKES,
        false => &NAMES,
    }
}
pub fn field_name(d: &Device, field: usize) -> &'static str {
    names(d)[field % names(d).len()]
}
fn spec(d: &Device, field: usize) -> &'static Spec {
    match strums(d) {
        true => &STROKE[field % STROKE.len()],
        false => &CELL[field % CELL.len()],
    }
}
/// A value that is one of a few, and is chosen instead of drawn.
fn flat(d: &Device, field: usize) -> bool {
    spec(d, field).steps() < 4
}
fn lanes(d: &Device) -> usize {
    match strums(d) {
        true => 1,
        false => ROWS,
    }
}
pub fn steps(d: &Device, row: usize) -> usize {
    match strums(d) {
        true => d.stroke_count(),
        false => d.row_steps(row),
    }
}
pub fn value(d: &Device, (row, step): (usize, usize), field: usize) -> i16 {
    match strums(d) {
        true => d.stroke(step).get(field),
        false => d.cell(row, step).get(field),
    }
}
fn put(d: &mut Device, (row, step): (usize, usize), field: usize, v: i16) {
    match strums(d) {
        true => d.stroke_mut(step).set(field, v),
        false => d.cell_mut(row, step).set(field, v),
    }
}
/// It has a value now, so it is no longer silent.
fn wake(d: &mut Device, (row, step): (usize, usize)) {
    if !strums(d) {
        d.cell_mut(row, step).on = true;
    } else if d.stroke(step).way == Way::Rest {
        d.stroke_mut(step).way = Way::Down;
    }
}
/// As if it had never been touched, and silent.
fn wipe(d: &mut Device, (row, step): (usize, usize)) {
    match strums(d) {
        true => {
            *d.stroke_mut(step) = Stroke {
                way: Way::Rest,
                ..Stroke::default()
            }
        }
        false => *d.cell_mut(row, step) = Cell::default(),
    }
}
/// The value that a click changes while another one is on the page, and what it
/// becomes.
fn clicked(d: &Device, at: (usize, usize), field: usize) -> (usize, i16) {
    let field = if flat(d, field) { field } else { 0 };
    let next = value(d, at, field) + 1;
    (field, if next > spec(d, field).max { 0 } else { next })
}
/// What a step is, in words.
pub(in crate::studio) fn told(d: &Device, (row, step): (usize, usize)) -> String {
    if strums(d) {
        let s = d.stroke(step);
        let mut out = format!("Stroke {}   •   {}", step + 1, STROKE[0].show(s.get(0)));
        if s.way != Way::Rest {
            out += &format!(", {}%, speed {}%", s.velocity, s.speed);
            out += [", all strings", ", upper strings", ", lower strings"][s.get(3) as usize];
        }
        return out;
    }
    let c = d.cell(row, step);
    let mut out = format!("Row {}, step {}   •   ", row + 1, step + 1);
    if !c.on {
        out += "Off";
    } else {
        out += &format!("{}%", c.velocity);
        if c.chance < 100 {
            out += &format!(", chance {}%", c.chance);
        }
        if c.repeats > 1 {
            out += &format!(", {} times", c.repeats);
        }
        out += &format!(", length {}%", c.gate);
        if c.tie {
            out += ", tied";
        }
    }
    out
}

impl Studio {
    /// The generator or strum on the page, by its place in the chain.
    pub(in crate::studio) fn rows_at(&self) -> Option<usize> {
        if self.midi.fx.page != Some(Page::Pattern)
            || self.tab != Tab::Tools(3)
            || self.control_page().is_some()
        {
            return None;
        }
        let chain = &self.lane()?.sequence.as_ref()?.fx;
        let at = self.fx_arp(chain)?;
        matches!(chain.get(at)?.kind, Kind::Rows | Kind::Strum).then_some(at)
    }
    /// The same as it is shown, in the middle of a drag as well.
    pub(super) fn rows_shown(&self) -> Option<&Device> {
        let h = self.midi.fx.rows.held.as_ref()?;
        let same = self.rows_at() == Some(h.home.1) && self.now.track == h.home.0;
        same.then_some(&h.new)
    }
    pub(in crate::studio) fn rows_sight(&self) -> Sight {
        let r = &self.midi.fx.rows;
        Sight {
            row: r.row.min(ROWS - 1),
            step: r.step,
            field: r.field,
            focus: self.rows_ready(),
            heads: r.heads,
        }
    }
    /// Whether the steps have the keys.
    pub(in crate::studio) fn rows_ready(&self) -> bool {
        self.midi.fx.rows.focus
            && self.panel.focus.is_none()
            && !self.arrange.focus
            && !self.inspector.focus
            && self.rows_at().is_some()
    }
    /// Why the steps cannot be changed now.
    pub(in crate::studio) fn rows_refusal(&self) -> Option<&'static str> {
        if self.rows_at().is_none() {
            return Some("Open the Steps page of a Step rows or Strum effect first");
        }
        if self.capturing() {
            return Some(commands::TAKING);
        }
        self.live.running.then_some(commands::LIVE)
    }
    /// Why the steps cannot be opened.
    pub(in crate::studio) fn rows_shut(&self) -> Option<&'static str> {
        if self.midi_recording() {
            return Some(commands::TAKING);
        }
        let none = self.fx_chain().is_none();
        none.then_some(crate::studio::clips::NO_NOTES)
    }
    /// Why the pages of note effects have no such control now, for those that
    /// come and go with the effect that is shown.
    pub(in crate::studio) fn notefx_missing(
        &self,
        group: &str,
        label: &str,
    ) -> Option<&'static str> {
        let chain = self.fx_chain().unwrap_or_default();
        if (group, label) == ("More settings", "Timing shape") {
            let at = self.midi.fx.device.min(chain.all().len().max(1) - 1);
            let own = chain.get(at).is_some_and(|d| d.kind == Kind::Humanize);
            return (!own).then_some("Choose the note effect Humanize first");
        }
        let shown = self.fx_arp(&chain).and_then(|i| chain.get(i));
        let rows = shown.filter(|d| d.kind == Kind::Rows);
        let strum = shown.is_some_and(strums);
        match (group, label) {
            ("Steps 13-16", "Part") | ("Note effects", "Show" | "Steps" | "Reset steps") => {
                (rows.is_some() || strum).then_some("The effect that is shown has other steps")
            }
            ("Note effects", "Value" | "Randomize row" | "Shift row") => (rows.is_none() && !strum)
                .then_some("Choose the note effect Step rows or Strum first"),
            ("Pattern" | "Strings" | "Clip", _) | ("Note effects", "Pattern" | "Use pattern") => {
                (!strum).then_some("Choose the note effect Strum first")
            }
            ("This row" | "All rows", _) | ("Note effects", "Row" | "Mute row" | "Row channel") => {
                let Some(d) = rows else {
                    return Some("Choose the note effect Step rows first");
                };
                let row = self.midi.fx.rows.row.min(ROWS - 1);
                match (label, d.get(at(row, own::PLAYS)) == 0) {
                    ("Key", false) => Some("This row plays held keys, and none of its own"),
                    ("Moved by", true) => Some("This row plays a key of its own"),
                    _ => None,
                }
            }
            _ => None,
        }
    }
    /// Follow the song, once for every picture.
    pub(in crate::studio) fn rows_refresh(&mut self) {
        let at = self.rows_at();
        if at.is_none() {
            self.midi.fx.rows.held = None;
        }
        let plays = self.play.is_some() && !self.live.running && self.way().out().is_none();
        let Some(at) = at.filter(|_| plays) else {
            let r = &mut self.midi.fx.rows;
            (r.probe, r.heads, r.asked) = (None, None, None);
            return;
        };
        let home = (self.now.id, self.now.track, at);
        let frame = self.cursor;
        let r = &mut self.midi.fx.rows;
        r.heads = match &mut r.probe {
            Some((of, p)) if *of == home => p.heads(frame),
            _ => None,
        };
        if r.heads.is_none() && r.asked.is_none_or(|t| t.elapsed() > AGAIN) {
            r.asked = Some(Instant::now());
            r.probe = self
                .now
                .session
                .probe(self.now.track, at, frame)
                .map(|p| (home, p));
            r.heads = r.probe.as_mut().and_then(|p| p.1.heads(frame));
        }
    }
    /// The setting behind a control of the page.
    fn rows_setting(&self, d: &Device, i: usize) -> Option<usize> {
        if strums(d) {
            return Some(match i {
                3 => strum::PATTERN,
                6 => strum::COUNT,
                7 => strum::RATE,
                8 => strum::SWING,
                9 => strum::START,
                10 => strum::TIME,
                11 => strum::ORDER,
                _ => return None,
            });
        }
        let r = self.midi.fx.rows.row.min(ROWS - 1);
        Some(match i {
            3 => at(r, own::MUTE),
            6 => at(r, own::CHANNEL),
            7 => at(r, own::PLAYS),
            8 if d.get(at(r, own::PLAYS)) == 0 => at(r, own::KEY),
            8 => at(r, own::MOVED),
            9 => at(r, own::STEPS),
            10 => at(r, own::RATE),
            11 => at(r, own::WAY),
            12 => at(r, own::SWING),
            13 => at(r, own::SEED),
            14 => all::START,
            15 => all::PLAYS,
            16 => all::HOLD,
            17 => all::KEY,
            _ => return None,
        })
    }
    fn strum_tools(&self, turn: Tool, d: &Device) -> Vec<Tool> {
        let e = &self.midi.fx.rows;
        let known = d.strum_pattern().filter(|_| d.get(strum::PATTERN) != 0);
        let name = match (d.get(strum::PATTERN), known) {
            (0, _) => "None",
            (_, Some(i)) => PATTERNS[i].0,
            _ => "Your own",
        };
        let mut out = vec![
            turn,
            tool("Note effects", "Pattern", name, known.is_some()),
            tool("Note effects", "Value", field_name(d, e.field), false),
        ];
        let groups = [
            ("Note effects", "Use pattern"),
            ("Pattern", "Strokes"),
            ("Pattern", "Stroke rate"),
            ("Pattern", "Swing"),
            ("Pattern", "Start"),
            ("Strings", "Time per note"),
            ("Strings", "Without pattern"),
        ];
        for (i, (group, label)) in places().zip(groups) {
            let Some(k) = self.rows_setting(d, i) else {
                continue;
            };
            let (spec, v) = (&d.kind.specs()[k], d.get(k));
            out.push(tool(group, label, spec.show(v), v != spec.default));
            if i == 3 {
                out.extend(self.rows_changes());
            }
        }
        out.extend(self.rows_clip("Clip"));
        out
    }
    /// What can be done with a whole row.
    fn rows_changes(&self) -> [Tool; 2] {
        [
            tool("Note effects", "Randomize row", "", false),
            tool("Note effects", "Shift row", "Later / earlier", false),
        ]
    }
    fn rows_clip(&self, group: &'static str) -> [Tool; 2] {
        let bars = BARS[self.midi.fx.rows.bars];
        [
            tool(group, "Bars to write", bars.to_string(), false),
            tool(group, "Write to a clip", "", false),
        ]
    }
    pub(super) fn rows_tools(&self, turn: Tool, d: &Device) -> Vec<Tool> {
        if strums(d) {
            return self.strum_tools(turn, d);
        }
        let e = &self.midi.fx.rows;
        let r = e.row.min(ROWS - 1);
        let mut out = vec![
            turn,
            tool("Note effects", "Row", format!("{} of {ROWS}", r + 1), false),
            tool("Note effects", "Value", field_name(d, e.field), false),
        ];
        let groups = [
            ("Note effects", "Mute row"),
            ("Note effects", "Row channel"),
            ("This row", "Plays"),
            ("This row", "Key"),
            ("This row", "Steps"),
            ("This row", "Rate"),
            ("This row", "Direction"),
            ("This row", "Swing"),
            ("This row", "Row seed"),
            ("All rows", "Start"),
            ("All rows", "Rows play"),
            ("All rows", "Hold"),
            ("All rows", "Into the key"),
        ];
        for (i, (group, label)) in places().zip(groups) {
            let Some(k) = self.rows_setting(d, i) else {
                continue;
            };
            let (spec, v) = (&d.kind.specs()[k], d.get(k));
            let mut value = spec.show(v);
            let mut label = label;
            if k == at(r, own::MOVED) {
                label = "Moved by";
            } else if k == at(r, own::KEY) {
                if let Some(name) = self.rows_pad(v as u8) {
                    value = format!("{value} {name}").chars().take(15).collect();
                }
            }
            let on = match i {
                3 | 16 | 17 => v != 0,
                _ => v != spec.default,
            };
            out.push(tool(group, label, value, on));
            if i == 3 {
                out.extend(self.rows_changes());
            }
        }
        out.extend(self.rows_clip("All rows"));
        out
    }
    /// What a key plays on a drum machine or a plug-in.
    fn rows_pad(&self, key: u8) -> Option<String> {
        let t = self.now.session.tracks.get(self.now.track)?;
        crate::workspace::hit_name(t, key)
    }
    pub(super) fn rows_param(&self, d: &Device, i: usize) -> Option<usize> {
        self.rows_setting(d, i)
    }
    /// The parameter that a step has for the value on the page.
    pub(in crate::studio) fn rows_part_param(&self, part: Part) -> Option<(Owner, auto::Param)> {
        let n = self.rows_at()?;
        let field = self.midi.fx.rows.field;
        let strum = self
            .lane()?
            .sequence
            .as_ref()?
            .fx
            .get(n)
            .is_some_and(strums);
        let param = match part {
            Part::Cell(_, s) if strum => strokes::address(s.into(), field % STROKE.len()),
            Part::Row(_) | Part::Mute(_) if strum => strum::PATTERN as u16,
            Part::Cell(r, s) => address(r.into(), s.into(), field),
            Part::Mute(r) | Part::Row(r) => at(r.into(), own::MUTE) as u16,
        };
        let p = auto::note_param(self.lane()?, n, param)?;
        Some((Owner::Track(self.now.track), self.on_track(p)))
    }

    // ------------------------------------------------------------- changes

    fn rows_edit(&mut self, status: &str, change: impl FnOnce(&mut Device)) -> Result<()> {
        if let Some(why) = self.rows_refusal() {
            anyhow::bail!(why);
        }
        let at = self.rows_at().context("This effect is gone")?;
        let mut chain = self.fx_notes()?;
        let d = chain.get_mut(at).context("This effect is gone")?;
        fill(d);
        let was = d.strokes.clone();
        change(d);
        d.trim_rows();
        d.trim_strokes();
        if d.strokes != was {
            // Whoever changes strokes wants to hear them.
            d.values[strum::PATTERN] = 1;
        }
        self.fx_apply(status, chain)
    }
    /// The device on the page.
    pub(in crate::studio) fn rows_device(&self) -> Option<Device> {
        self.fx_chain()?.get(self.rows_at()?).cloned()
    }
    /// Keep the chosen step within its row.
    fn rows_tidy(&mut self) {
        let Some(d) = self.rows_device() else { return };
        let r = &mut self.midi.fx.rows;
        r.row = r.row.min(lanes(&d) - 1);
        r.step = r.step.min(steps(&d, r.row) - 1);
        r.field %= names(&d).len();
    }
    pub(super) fn rows_tool(&mut self, i: usize, d: i32) -> Result<()> {
        let device = self.rows_device().context("This effect is gone")?;
        let r = self.midi.fx.rows.row.min(ROWS - 1);
        // The strum has fewer controls ahead of what all of them end with.
        let i = if strums(&device) && i > 11 { i + 6 } else { i };
        match i {
            1 if strums(&device) => {
                let n = PATTERNS.len();
                let now = match (device.get(strum::PATTERN), device.strum_pattern()) {
                    (1, now) => now,
                    _ => None,
                };
                let step = || {
                    Ok(match now {
                        Some(now) => cycle(now, n, d),
                        _ if d > 0 => 0,
                        _ => n - 1,
                    })
                };
                let next = choices::choose(now, n, |i| PATTERNS[i].0, step)?;
                let status = format!("Pattern   •   {}", PATTERNS[next].0);
                self.rows_edit(&status, |d| *d = d.clone().strummed(next))?;
                self.rows_tidy();
                Ok(())
            }
            1 => {
                let name = |i: usize| (i + 1).to_string();
                self.midi.fx.rows.row = choices::pick(r, d, ROWS, name)?;
                self.rows_tidy();
                Ok(())
            }
            2 => self.rows_value(d),
            4 => self.rows_random(d),
            5 => self.rows_shift(d),
            18 => {
                let r = &mut self.midi.fx.rows;
                let name = |i: usize| BARS[i].to_string();
                r.bars = choices::pick_to(r.bars, d.signum(), BARS.len(), name)?;
                Ok(())
            }
            19 => self.rows_write(),
            _ => {
                let k = self.rows_setting(&device, i).context("Unknown control")?;
                let spec = &device.kind.specs()[k];
                let v = choices::settings::notes(spec, device.get(k), d)?;
                let status = format!("{}   •   {}", spec.name, spec.show(v));
                self.rows_edit(&status, |d| d.values[k] = v)?;
                self.rows_tidy();
                Ok(())
            }
        }
    }
    /// Another value of the steps on the page.
    pub(in crate::studio) fn rows_value(&mut self, d: i32) -> Result<()> {
        let device = self.rows_device().context("This effect is gone")?;
        let r = &mut self.midi.fx.rows;
        let n = names(&device).len();
        r.field = choices::pick(r.field % n, d, n, |i| names(&device)[i])?;
        self.status = format!("Steps show   •   {}", field_name(&device, r.field));
        Ok(())
    }
    /// Go to another step or another row.
    pub(in crate::studio) fn rows_move(&mut self, across: i32, down: i32) -> Result<()> {
        let device = self.rows_device().context("This effect is gone")?;
        let r = &mut self.midi.fx.rows;
        let all = lanes(&device);
        r.row = cycle(r.row.min(all - 1), all, down);
        let n = steps(&device, r.row) as i32;
        r.step = match across {
            i32::MIN => 0,
            i32::MAX => n - 1,
            0 => (r.step as i32).min(n - 1),
            by => ((r.step as i32).min(n - 1) + by).rem_euclid(n),
        } as usize;
        self.rows_tell(&device);
        Ok(())
    }
    /// Say what the chosen step is.
    fn rows_tell(&mut self, d: &Device) {
        let r = &self.midi.fx.rows;
        self.status = told(d, (r.row, r.step));
    }
    /// Change the chosen step.
    fn rows_change(&mut self, change: impl FnOnce(&mut Device, (usize, usize))) -> Result<()> {
        self.rows_tidy();
        let at = (self.midi.fx.rows.row, self.midi.fx.rows.step);
        self.rows_edit("", |d| change(d, at))?;
        if let Some(d) = self.rows_device() {
            self.rows_tell(&d);
        }
        Ok(())
    }
    /// On or off, or the next kind of stroke.
    pub(in crate::studio) fn rows_toggle(&mut self) -> Result<()> {
        self.rows_change(|d, at| {
            let (field, v) = clicked(d, at, 0);
            put(d, at, field, v);
        })
    }
    pub(in crate::studio) fn rows_tie(&mut self) -> Result<()> {
        if let Some(why) = self.rows_single() {
            anyhow::bail!(why);
        }
        self.rows_change(|d, (row, step)| {
            let c = d.cell_mut(row, step);
            c.tie = !c.tie;
        })
    }
    /// Raise or lower the value on the page. A step that is off comes on.
    pub(in crate::studio) fn rows_nudge(&mut self, by: i32, fine: bool) -> Result<()> {
        self.rows_tidy();
        let field = self.midi.fx.rows.field;
        self.rows_change(|d, at| {
            let s = spec(d, field);
            let now = value(d, at, field) as i32;
            let step = if fine { 1 } else { s.step as i32 };
            let v = match s.steps() {
                1 => i32::from(by > 0),
                n if flat(d, field) => (now + by).rem_euclid(n as i32 + 1),
                _ => (now + by * step).clamp(s.min.into(), s.max.into()),
            };
            put(d, at, field, v as i16);
            if field != 0 {
                wake(d, at);
            }
        })
    }
    /// What a row is called: a strum has one, and no number for it.
    fn rows_named(&self, row: usize) -> String {
        match self.rows_device().is_some_and(|d| strums(&d)) {
            true => "The pattern".into(),
            false => format!("Row {}", row + 1),
        }
    }
    /// Why this device has no ties and no other rows.
    pub(in crate::studio) fn rows_single(&self) -> Option<&'static str> {
        let one = self.rows_device().is_some_and(|d| strums(&d));
        let why = one.then_some("Only the rows of a Step rows effect have this");
        self.rows_refusal().or(why)
    }
    pub(in crate::studio) fn rows_mute(&mut self) -> Result<()> {
        if let Some(why) = self.rows_single() {
            anyhow::bail!(why);
        }
        let k = at(self.midi.fx.rows.row.min(ROWS - 1), own::MUTE);
        self.rows_turn(k)
    }
    fn rows_turn(&mut self, k: usize) -> Result<()> {
        let device = self.rows_device().context("This effect is gone")?;
        let spec = &device.kind.specs()[k];
        let v = spec.turn(device.get(k), 1);
        let status = format!("{}   •   {}", spec.name, spec.show(v));
        self.rows_edit(&status, |d| d.values[k] = v)
    }
    pub(in crate::studio) fn rows_shift(&mut self, by: i32) -> Result<()> {
        let row = self.midi.fx.rows.row.min(ROWS - 1);
        let to = if by > 0 { "later" } else { "earlier" };
        let status = format!("{} turned one step {to}", self.rows_named(row));
        self.rows_edit(&status, |d| match strums(d) {
            true => {
                let n = d.stroke_count();
                let old: Vec<Stroke> = (0..n).map(|i| d.stroke(i)).collect();
                for (i, s) in old.into_iter().enumerate() {
                    let to = (i as i32 + by.signum()).rem_euclid(n as i32) as usize;
                    *d.stroke_mut(to) = s;
                }
            }
            false => d.shift_row(row, by.signum()),
        })
    }
    /// Other steps for the row, or none at all.
    pub(in crate::studio) fn rows_random(&mut self, d: i32) -> Result<()> {
        let row = self.midi.fx.rows.row.min(ROWS - 1);
        if d < 0 {
            let status = format!("{} is empty", self.rows_named(row));
            return self.rows_edit(&status, |d| {
                let all = if strums(d) { strokes::MOST } else { LONG };
                (0..all).for_each(|i| wipe(d, (row, i)))
            });
        }
        self.midi.fx.rows.rolls += 1;
        let seed = hash(self.now.id, self.midi.fx.rows.rolls);
        let status = format!(
            "{} by chance   •   Ctrl+Z brings it back",
            self.rows_named(row)
        );
        self.rows_edit(&status, |d| match strums(d) {
            true => d.shake_strokes(seed),
            false => d.shake_row(row, seed),
        })
    }
    /// Why nothing can be written to a clip.
    pub(in crate::studio) fn rows_unwritten(&self) -> Option<&'static str> {
        let why = self.rows_refusal();
        let inside = self.way().out().is_some();
        why.or(inside.then_some("Rows inside of a container cannot be written to a clip"))
    }
    /// Keep what comes out as a clip, from the bar at the playhead on.
    pub(in crate::studio) fn rows_write(&mut self) -> Result<()> {
        if let Some(why) = self.rows_unwritten() {
            anyhow::bail!(why);
        }
        let at = self.rows_at().context("This effect is gone")?;
        let map = self.now.session.sections();
        let first = tempo::at(&map, self.cursor).count(self.cursor).0;
        let bars = BARS[self.midi.fx.rows.bars];
        let from = tempo::bar(&map, first);
        let to = tempo::bar(&map, first + u64::from(bars));
        let mut made = (0, 0);
        let named = self.names_clips();
        let many = if bars == 1 { "bar" } else { "bars" };
        let status = format!("{bars} {many} written to a clip");
        self.midi_apply(&status, |s, i| {
            made = s.write_made(i, at, (from, to))?;
            if named {
                s.name_new(&[(i, session::takes::Place::Clip(made.0))]);
            }
            Ok(())
        })?;
        self.now.clip = made.0;
        self.status = format!(
            "{status}, {}   •   The effect is off now, so that nothing plays twice",
            roll::plural(made.1)
        );
        Ok(())
    }
    /// Open the page of a generator, from anywhere.
    pub(in crate::studio) fn rows_open(&mut self) -> Result<()> {
        let chain = self.fx_notes()?;
        let all = chain.all();
        let is = |k: Kind| all.iter().position(|d| d.kind == k);
        // The one that is chosen, or else the first.
        let chosen = self.midi.fx.device;
        let own = all
            .get(chosen)
            .is_some_and(|d| matches!(d.kind, Kind::Rows | Kind::Strum));
        let found = own.then_some(chosen).or(is(Kind::Rows)).or(is(Kind::Strum));
        let Some(at) = found else {
            self.open_notefx(Page::Devices)?;
            self.status = "Add the note effect Step rows or Strum here first".into();
            return Ok(());
        };
        self.open_notefx(Page::Pattern)?;
        self.midi.fx.device = at;
        self.rows_grab();
        self.rows_tidy();
        self.status = "Arrows move, Space turns a step on, Alt+arrows change it".into();
        Ok(())
    }
    /// Go to one step, with the keys.
    pub(in crate::studio) fn rows_choose(&mut self, row: usize, step: usize) -> Result<()> {
        ensure!(self.rows_at().is_some(), "This effect is gone");
        self.rows_grab();
        (self.midi.fx.rows.row, self.midi.fx.rows.step) = (row, step);
        self.rows_tidy();
        Ok(())
    }
    /// Give the steps the keys.
    fn rows_grab(&mut self) {
        self.panel.focus = None;
        (self.arrange.focus, self.inspector.focus) = (false, false);
        self.midi.fx.rows.focus = true;
    }
    pub(in crate::studio) fn rows_leave(&mut self) -> Result<()> {
        self.midi.fx.rows.focus = false;
        self.panel.focus = Some(1);
        self.status = "Tab goes through the controls and back to the steps".into();
        Ok(())
    }
    /// The steps come after the last control and before the first. True if they
    /// have the keys now.
    pub(in crate::studio) fn rows_tab(&mut self, step: i32) -> bool {
        if self.rows_at().is_none() {
            return false;
        }
        let last = self.panel.tools.len().max(1) - 1;
        let edge = if step > 0 { last } else { 0 };
        if self.rows_ready() || self.panel.focus != Some(edge) {
            self.midi.fx.rows.focus = false;
            return false;
        }
        self.rows_grab();
        self.status = "Steps   •   Arrows move, Space turns a step on or off".into();
        true
    }

    // ------------------------------------------------------------- pointer

    pub(in crate::studio) fn rows_press(&mut self, part: Part, x: f32, y: f32) -> Result<()> {
        let home = self.rows_at().context("This effect is gone")?;
        self.rows_grab();
        match part {
            Part::Row(r) | Part::Mute(r) => {
                self.midi.fx.rows.row = r.into();
                self.rows_tidy();
                if let Part::Mute(_) = part {
                    return self.rows_mute();
                }
            }
            Part::Cell(r, s) => {
                let cell = (usize::from(r), usize::from(s));
                (self.midi.fx.rows.row, self.midi.fx.rows.step) = cell;
                let mut old = self.rows_device().context("This effect is gone")?;
                fill(&mut old);
                self.rows_tell(&old);
                if let Some(why) = self.rows_refusal() {
                    anyhow::bail!(why);
                }
                let field = self.midi.fx.rows.field;
                self.midi.fx.rows.held = Some(Held {
                    home: (self.now.track, home),
                    gives: clicked(&old, cell, field),
                    new: old.clone(),
                    old,
                    from: (x, y),
                    cell,
                    moved: false,
                    across: false,
                });
            }
        }
        Ok(())
    }
    /// The step under a place, in the row where a drag began.
    fn rows_under(&self, x: f32, row: usize) -> Option<usize> {
        self.hits.iter().find_map(|h| match h.action {
            Action::Rows(Part::Cell(r, s)) if usize::from(r) == row => {
                (x >= h.x && x < h.x + h.w).then_some(s.into())
            }
            _ => None,
        })
    }
    pub(in crate::studio) fn rows_motion(&mut self, x: f32, y: f32) -> bool {
        let field = self.midi.fx.rows.field;
        let Some(h) = &self.midi.fx.rows.held else {
            return false;
        };
        let (row, first) = h.cell;
        let under = self.rows_under(x, row);
        let fine = self.midi.roll.mods.shift;
        let Some(h) = &mut self.midi.fx.rows.held else {
            return false;
        };
        let up = h.from.1 - y;
        let flat = flat(&h.old, field);
        if !h.moved {
            let away = under.is_some_and(|s| s != first);
            if !away && (flat || up.abs() < 4.) {
                return true;
            }
            (h.moved, h.across) = (true, flat || away);
        }
        if h.across {
            if let Some(s) = under {
                // A fast hand leaves none out.
                let (a, b) = (first.min(s), first.max(s));
                h.new.clone_from(&h.old);
                (a..=b).for_each(|i| put(&mut h.new, (row, i), h.gives.0, h.gives.1));
                self.midi.fx.rows.step = s;
            }
            return true;
        }
        let (cell, spec) = (h.cell, spec(&h.old, field));
        let by = up / THROW * if fine { 0.2 } else { 1. };
        let v = value(&h.old, cell, field) as f32 + by * spec.steps() as f32;
        let v = v.round().clamp(spec.min.into(), spec.max.into()) as i16;
        h.new.clone_from(&h.old);
        if up.abs() >= 1. {
            wake(&mut h.new, cell);
        }
        put(&mut h.new, cell, field, v);
        let name = field_name(&h.new, field);
        self.status = format!("Step {}   •   {name} {}", first + 1, spec.show(v));
        true
    }
    pub(in crate::studio) fn rows_release(&mut self) -> Result<()> {
        let Some(mut h) = self.midi.fx.rows.held.take() else {
            return Ok(());
        };
        if self.rows_at() != Some(h.home.1) || self.now.track != h.home.0 {
            return Ok(());
        }
        if !h.moved {
            // A click turns the step on or off, or its tie.
            put(&mut h.new, h.cell, h.gives.0, h.gives.1);
        }
        let status = std::mem::take(&mut self.status);
        self.rows_edit(&status, |d| *d = h.new)?;
        if let Some(d) = self.rows_device() {
            self.rows_tell(&d);
        }
        Ok(())
    }
    /// A right click makes a step as if it had never been touched.
    pub(in crate::studio) fn rows_secondary(&mut self, part: Part) -> Result<()> {
        if let Some(why) = self.rows_refusal() {
            anyhow::bail!(why);
        }
        self.rows_grab();
        match part {
            Part::Cell(r, s) => {
                (self.midi.fx.rows.row, self.midi.fx.rows.step) = (r.into(), s.into());
                self.rows_change(wipe)
            }
            Part::Row(r) | Part::Mute(r) => {
                self.midi.fx.rows.row = r.into();
                self.rows_tidy();
                self.rows_mute()
            }
        }
    }
}
#[cfg(test)]
#[path = "rows_tests.rs"]
mod tests;

// SPDX-License-Identifier: GPL-3.0-or-later
//! Automation clips in slots. Such a clip holds nothing but automation curves,
//! for any setting of the track, folder or bus whose slot it lies in, and it
//! plays beside whatever else is launched there.
//!
//! Its places are parts of a quarter note, as in the automation clips of a
//! lane. What plays them counts frames, so they are laid out at the first tempo
//! of the project, like notes in slots.
//!
//! While such a clip plays, each of its curves takes the place of the lane of
//! the same kind for its setting, and of a curve that a clip with music has for
//! it. A hand on the setting comes first, and modulation is added on top. What
//! happens once it is over is a choice of the clip, see `Ending`.
use super::*;
use crate::audio::automation::{self as auto, Curve, Owner, Param, Point};
use crate::session::tempo::QUARTER;

/// Longest and shortest clip: 1,024 quarter notes, and a sixteenth note.
pub const LONGEST: u64 = 1024 * QUARTER;
pub const SHORTEST: u64 = QUARTER / 4;

/// A row of the launcher that can hold automation clips: a track by position,
/// or a bus by its number. That of a folder is its bus.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Rail {
    Track(usize),
    Bus(u16),
}
impl Rail {
    /// Whose settings its clips move.
    pub fn owner(self) -> Owner {
        match self {
            Self::Track(i) => Owner::Track(i),
            Self::Bus(id) => Owner::Bus(id),
        }
    }
    pub fn of(owner: Owner) -> Self {
        match owner.host() {
            Owner::Bus(id) => Self::Bus(id),
            Owner::Track(i) | Owner::Clip(i, _) => Self::Track(i),
            Owner::Slot(rail, _) => rail,
        }
    }
}

/// What a setting does once the clip that moved it is over or stopped, or is
/// replaced by one that does not move it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ending {
    /// It stays at the last value.
    Keep,
    /// It goes back to where it was before the clip.
    Back,
    /// It follows its lane again, or stands where its knob is.
    #[default]
    Lane,
}
impl Ending {
    pub const ALL: [Self; 3] = [Self::Lane, Self::Keep, Self::Back];
    pub fn name(self) -> &'static str {
        match self {
            Self::Keep => "Keep",
            Self::Back => "Go back",
            Self::Lane => "Lane",
        }
    }
    pub fn is_lane(&self) -> bool {
        *self == Self::Lane
    }
    pub fn step(self, d: i32) -> Self {
        let at = Self::ALL.iter().position(|e| *e == self).unwrap_or(0) as i32;
        Self::ALL[(at + d).rem_euclid(Self::ALL.len() as i32) as usize]
    }
}

/// An automation clip in a slot.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sweep {
    /// In parts of a quarter note, like all other places in it.
    pub len: u64,
    /// Launch settings. Their places are such parts as well.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cue: Option<Box<Cue>>,
    #[serde(default, skip_serializing_if = "Ending::is_lane")]
    pub end: Ending,
    #[serde(default, skip_serializing_if = "sequence::is_false")]
    pub off: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub comment: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub curves: Vec<Curve>,
}
/// A tempo, and the rate at which frames are counted.
type Pace = (Bpm, Rate);
/// The frame of a place at a tempo, and the place of a frame.
fn frames(at: u64, (bpm, rate): Pace) -> u64 {
    let below = u128::from(bpm.micros().max(1)) * u128::from(QUARTER);
    let all = u128::from(at) * u128::from(rate.hz()) * 60_000_000;
    ((all + below / 2) / below) as u64
}
fn place(frame: u64, (bpm, rate): Pace) -> u64 {
    let below = u128::from(rate.hz()) * 60_000_000;
    let all = u128::from(frame) * u128::from(bpm.micros()) * u128::from(QUARTER);
    ((all + below / 2) / below) as u64
}
impl Sweep {
    /// One without curves.
    pub fn new(quarters: u64) -> Self {
        Self {
            len: (quarters * QUARTER).clamp(SHORTEST, LONGEST),
            cue: None,
            end: Ending::default(),
            off: false,
            comment: String::new(),
            curves: vec![],
        }
    }
    pub fn cue(&self) -> &Cue {
        const PLAIN: &Cue = &Cue::PLAIN;
        self.cue.as_deref().unwrap_or(PLAIN)
    }
    pub fn set_cue(&mut self, change: impl FnOnce(&mut Cue)) {
        let mut cue = self.cue().clone();
        change(&mut cue);
        self.cue = (cue != Cue::PLAIN).then(|| Box::new(cue));
    }
    /// The loop, as `Clip::loop_range` has it.
    pub fn loop_range(&self) -> (u64, u64) {
        let cue = self.cue();
        let a = cue.loop_start.min(self.len.saturating_sub(1));
        let end = match cue.loop_len {
            0 => self.len,
            n => (a + n).min(self.len),
        };
        (a, end)
    }
    pub fn valid(&self) -> bool {
        let plain = Cue {
            loop_start: 0,
            loop_len: 0,
            entry: 0,
            ..self.cue().clone()
        };
        let cue = self.cue();
        (SHORTEST..=LONGEST).contains(&self.len)
            && plain.valid()
            && [cue.loop_start, cue.loop_len, cue.entry]
                .iter()
                .all(|x| *x <= LONGEST)
            && rest::fits(&self.comment)
            && auto::valid_to(LONGEST, &self.curves)
            && self.curves.iter().all(|c| !c.param.project())
    }
    /// It at a tempo, as a clip that has only curves and counts frames.
    pub fn clip(&self, pace: Pace) -> Clip {
        let at = |x: u64| frames(x, pace);
        let mut cue = self.cue().clone();
        let end = cue.loop_start + cue.loop_len;
        (cue.loop_start, cue.entry) = (at(cue.loop_start), at(cue.entry));
        cue.end = self.end;
        if cue.loop_len > 0 {
            cue.loop_len = (at(end) - cue.loop_start).max(1);
        }
        let curve = |c: &Curve| {
            let mut points = c.points.clone();
            points.iter_mut().for_each(|p| p.at = at(p.at));
            auto::unmet(&mut points);
            Curve {
                points,
                ..c.clone()
            }
        };
        Clip {
            len: at(self.len).max(1),
            launch: (cue != Cue::PLAIN).then(|| Box::new(cue)),
            curves: self.curves.iter().map(curve).collect(),
            ..Clip::default()
        }
    }
    /// Its length at a tempo, in frames.
    pub fn frames(&self, pace: Pace) -> u64 {
        frames(self.len, pace).max(1)
    }
    /// The points of a curve in frames of the clip.
    pub fn points(&self, param: &Param, pace: Pace) -> Option<Vec<Point>> {
        let c = self.curves.iter().find(|c| c.param == *param)?;
        let mut points = c.points.clone();
        points.iter_mut().for_each(|p| p.at = frames(p.at, pace));
        auto::unmet(&mut points);
        Some(points)
    }
    /// Points in frames of the clip as they are kept here. Those that nobody
    /// moved stay exactly where they are, and so do those behind the end.
    pub fn kept(&self, param: &Param, mut points: Vec<Point>, pace: Pace) -> Vec<Point> {
        let old = self.curves.iter().find(|c| c.param == *param);
        let old = old.map_or(&[][..], |c| &c.points);
        let last = frames(self.len, pace);
        points.retain(|p| p.at <= last);
        for p in &mut points {
            let i = old.partition_point(|o| frames(o.at, pace) < p.at);
            p.at = match old.get(i).filter(|o| frames(o.at, pace) == p.at) {
                Some(o) => o.at,
                None => place(p.at, pace).min(self.len),
            };
        }
        points.extend(old.iter().filter(|o| o.at > self.len));
        auto::unmet(&mut points);
        points
    }
    pub fn named(&self) -> impl Iterator<Item = &Param> {
        self.curves.iter().map(|c| &c.param)
    }
}

/// The filled ones of a row.
pub fn filled(all: &[Option<Sweep>]) -> impl Iterator<Item = &Sweep> {
    all.iter().flatten()
}
pub fn valid(all: &[Option<Sweep>]) -> bool {
    all.len() <= MAX_SCENES && filled(all).all(Sweep::valid)
}
/// They with only the curves for some settings. Those that had some and have
/// none left are gone.
pub fn only(all: &[Option<Sweep>], keep: impl Fn(&Param) -> bool) -> Vec<Option<Sweep>> {
    let mut out = all.to_vec();
    for slot in &mut out {
        let Some(s) = slot else { continue };
        let had = !s.curves.is_empty();
        s.curves.retain(|c| keep(&c.param));
        if had && s.curves.is_empty() {
            *slot = None;
        }
    }
    trim(&mut out);
    out
}
/// The curves of all of them.
pub fn curves(all: &[Option<Sweep>]) -> impl Iterator<Item = &Curve> {
    filled(all).flat_map(|s| &s.curves)
}
pub fn curves_mut(all: &mut [Option<Sweep>]) -> impl Iterator<Item = &mut Curve> {
    lists(all).flatten()
}
pub fn lists(all: &mut [Option<Sweep>]) -> impl Iterator<Item = &mut Vec<Curve>> {
    all.iter_mut().flatten().map(|s| &mut s.curves)
}
/// Leave out those that are deactivated.
pub fn wake(all: &mut Vec<Option<Sweep>>) {
    for slot in all.iter_mut() {
        slot.take_if(|s| s.off);
    }
    trim(all);
}
pub fn drowsy(all: &[Option<Sweep>]) -> bool {
    filled(all).any(|s| s.off)
}
/// Nothing is kept behind the last one that is filled.
fn trim(all: &mut Vec<Option<Sweep>>) {
    let keep = all.iter().rposition(Option::is_some).map_or(0, |i| i + 1);
    all.truncate(keep);
}

impl Session {
    pub fn sweeps(&self, rail: Rail) -> &[Option<Sweep>] {
        match rail {
            Rail::Track(i) => self.tracks.get(i).map_or(&[], |t| &t.lane.sweeps),
            Rail::Bus(id) => self.routing.bus(id).map_or(&[], |b| &b.sweeps),
        }
    }
    pub fn sweep(&self, rail: Rail, slot: usize) -> Option<&Sweep> {
        self.sweeps(rail).get(slot)?.as_ref()
    }
    pub(crate) fn sweeps_mut(&mut self, rail: Rail) -> Option<&mut Vec<Option<Sweep>>> {
        match rail {
            Rail::Track(i) => self.tracks.get_mut(i).map(|t| &mut t.lane.sweeps),
            Rail::Bus(id) => {
                let at = self.routing.index(id)?;
                Some(&mut self.routing.buses[at].sweeps)
            }
        }
    }
    pub(crate) fn sweep_mut(&mut self, rail: Rail, slot: usize) -> Option<&mut Sweep> {
        self.sweeps_mut(rail)?.get_mut(slot)?.as_mut()
    }
    /// Whether a slot of a track holds nothing, neither music nor automation.
    pub fn slot_free(&self, track: usize, slot: usize) -> bool {
        let lane = self.tracks.get(track).map(|t| &t.lane);
        lane.is_none_or(|l| l.slot(slot).is_none())
            && self.sweep(Rail::Track(track), slot).is_none()
    }
    /// Every row that there is, tracks first.
    pub fn rails(&self) -> impl Iterator<Item = Rail> + '_ {
        let buses = self.routing.buses.iter().map(|b| Rail::Bus(b.id));
        (0..self.tracks.len()).map(Rail::Track).chain(buses)
    }
    /// The rows with an automation clip in them.
    pub fn swept(&self) -> impl Iterator<Item = Rail> + '_ {
        self.rails().filter(|r| !self.sweeps(*r).is_empty())
    }
    /// Every list of them, for changes to whole scenes.
    fn all_sweeps(&mut self) -> impl Iterator<Item = &mut Vec<Option<Sweep>>> {
        let buses = self.routing.buses.iter_mut().map(|b| &mut b.sweeps);
        let tracks = self.tracks.iter_mut().map(|t| &mut t.lane.sweeps);
        tracks.chain(buses).filter(|all| !all.is_empty())
    }
    /// Put an automation clip into a slot, or take it out. A slot of a track
    /// holds one or the other, so it takes the place of a clip there.
    pub fn put_sweep(&mut self, rail: Rail, slot: usize, sweep: Option<Sweep>) -> Result<()> {
        let count = self.scene_count();
        ensure!(slot < count, "Choose a slot from 1 to {count}");
        ensure!(
            sweep.as_ref().is_none_or(Sweep::valid),
            "Invalid automation clip"
        );
        if let (Rail::Track(i), true) = (rail, sweep.is_some()) {
            // From now on its slots no longer follow the arrangement.
            self.bank(i)?[slot] = None;
        }
        let all = self.sweeps_mut(rail).context("Choose a track or bus")?;
        if all.len() <= slot {
            all.resize(slot + 1, None);
        }
        all[slot] = sweep;
        trim(all);
        Ok(())
    }
    /// Change one of them in place.
    pub fn edit_sweep(
        &mut self,
        rail: Rail,
        slot: usize,
        change: impl FnOnce(&mut Sweep),
    ) -> Result<()> {
        let sweep = self.sweep_mut(rail, slot).context("This slot is empty")?;
        let mut next = sweep.clone();
        change(&mut next);
        ensure!(next.valid(), "Invalid automation clip");
        *sweep = next;
        Ok(())
    }
    /// A copy of one that a row can take: with the curves for settings that it
    /// has. Fails where none is left of several.
    pub fn fit_sweep(&self, rail: Rail, sweep: &Sweep) -> Result<Sweep> {
        let mut out = sweep.clone();
        let owner = rail.owner();
        out.curves.retain(|c| self.can_sweep(owner, &c.param));
        ensure!(
            sweep.curves.is_empty() || !out.curves.is_empty(),
            "None of these settings are there"
        );
        Ok(out)
    }
    /// The next kind that a curve of an automation clip can be, as it has no
    /// other one like it.
    pub fn next_sweep_kind(
        &self,
        (rail, slot): (Rail, usize),
        param: &Param,
        d: i32,
    ) -> Result<Option<auto::Layer>> {
        let sweep = self.sweep(rail, slot).context("This slot is empty")?;
        let kinds = layers::KINDS;
        let now = kinds.iter().position(|k| *k == param.layer()).unwrap_or(0) as i32;
        let near = [1, 2].map(|n| kinds[(now + n * d.signum()).rem_euclid(3) as usize]);
        let fits = |k: &Option<auto::Layer>| {
            let p = param.kind(*k);
            self.can_sweep(rail.owner(), &p) && sweep.named().all(|x| *x != p)
        };
        let next = near.into_iter().find(fits);
        next.context("The clip has a curve of every kind that this setting takes")
    }
    /// Make a curve one of another kind. Its points stay where they are drawn.
    pub fn turn_sweep_kind(
        &mut self,
        (rail, slot): (Rail, usize),
        param: &Param,
        kind: Option<auto::Layer>,
    ) -> Result<Param> {
        let to = param.kind(kind);
        let label = auto::info(self, rail.owner(), &to).map(|i| i.label());
        let label = label.context("This parameter no longer exists")?;
        self.edit_sweep(rail, slot, |x| {
            if let Some(c) = x.curves.iter_mut().find(|c| c.param == *param) {
                c.param = to.clone();
                c.label = label.chars().take(200).collect();
            }
        })?;
        Ok(to)
    }
    /// Whether an automation clip in a slot can move this setting.
    pub fn can_sweep(&self, owner: Owner, param: &Param) -> bool {
        auto::info(self, owner, param).is_some()
            && auto::fixed(self, owner, param).is_none()
            && !param.project()
    }
    pub(super) fn sweeps_scene_added(&mut self, at: usize) {
        for all in self.all_sweeps().filter(|all| at < all.len()) {
            all.insert(at, None);
        }
    }
    pub(super) fn sweeps_scene_copied(&mut self, at: usize) {
        for all in self.all_sweeps() {
            if let Some(own) = all.get(at).cloned().flatten() {
                all.resize(all.len().max(at + 2), None);
                all[at + 1] = Some(own);
            }
        }
    }
    pub(super) fn sweeps_scene_gone(&mut self, at: usize) {
        for all in self.all_sweeps().filter(|all| at < all.len()) {
            all.remove(at);
            trim(all);
        }
    }
    pub(super) fn sweeps_scene_moved(&mut self, from: usize, to: usize) {
        for all in self.all_sweeps() {
            all.resize(all.len().max(from.max(to) + 1), None);
            let own = all.remove(from);
            all.insert(to, own);
            trim(all);
        }
    }
    /// Write one pass of an automation clip into the lanes of its row, over
    /// what is there. Each of its curves becomes an automation clip in its
    /// lane. Returns where it ends.
    pub fn arrange_sweep(&mut self, rail: Rail, slot: usize, at: u64) -> Result<u64> {
        let sweep = self.sweep(rail, slot).context("This slot is empty")?.clone();
        ensure!(!sweep.curves.is_empty(), "This automation clip is empty");
        let map = self.sections();
        let (a, b) = sweep.loop_range();
        let cue = sweep.cue();
        let looped = cue.looped;
        let entry = cue.entry.min(if looped { b } else { sweep.len }.saturating_sub(1));
        let to = if looped { b } else { sweep.len };
        // The way into the loop, and one round of it.
        let len = match looped && entry > a {
            true => b - a,
            false => to - entry,
        };
        let from = tempo::beat(&map, at as f64);
        let end = tempo::frame(&map, from + tempo::beat_of(len));
        ensure!(end > at && end <= MAX_FRAMES, "Timeline limit reached");
        let mut next = self.clone();
        for c in sweep.curves.iter().filter(|c| !c.points.is_empty()) {
            let block = autoclips::Block {
                at,
                len: end - at,
                name: cue.name.clone(),
                color: cue.color,
                muted: false,
                offset: entry,
                pace: autoclips::EVEN,
                cycle: (looped && entry > a).then_some((a, b)),
                link: 0,
                turn: 0,
                points: c.points.clone(),
            };
            let place = autoclips::Place {
                owner: rail.owner(),
                param: c.param.clone(),
                at,
            };
            next.lay_block(&place, block, false)?;
        }
        *self = next;
        Ok(end)
    }
}
impl Lane {
    /// The automation clips in its slots.
    pub fn swept(&self) -> impl Iterator<Item = &Sweep> {
        filled(&self.sweeps)
    }
}

#[cfg(test)]
#[path = "sweep_tests.rs"]
mod tests;

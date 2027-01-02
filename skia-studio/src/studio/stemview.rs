// SPDX-License-Identifier: GPL-3.0-or-later
//! The stems view of the mixer: a strip for each stem type in use, with the
//! strips of its members behind it once it is open. Which view a window shows
//! is part of its layout.
//!
//! The strips of tracks, folders and buses stay in `Mixer::strips` as they
//! always are, and those of the types come after them. What is drawn, and in
//! which order, is a list of positions in there.
//!
//! The fader of a type is its trim, see `audio::trim`: a gain behind the faders
//! of the members, which stay where they are. Mute and solo are those of the
//! members themselves.
use super::{
    mixer::{Key, Lane, Level, Strip},
    stemtypes::All,
    *,
};
use crate::audio::{
    automation::{Owner, Param},
    trim::MOST,
};
use session::stemtypes::{Members, Type};

/// Position of the strip for what has no type.
pub const REST: u16 = u16::MAX;
const PART: &str = "Open this stem type and use the strips in it";

/// One strip of the view.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Group {
    /// None for what has no type.
    pub of: Option<Type>,
    pub members: Members,
    /// Positions of the strips that are shown for it.
    pub strips: Vec<usize>,
    pub open: bool,
}
#[derive(Default)]
pub struct View {
    /// It is what the list of strips was put together for.
    pub on: bool,
    /// Strips from left to right, by position.
    pub order: Vec<usize>,
    pub groups: Vec<Group>,
    pub levels: Vec<Level>,
    /// Types that were opened. It is the same for all windows.
    open: Vec<Option<Type>>,
    /// The strip with the focus in the other view, once there was one.
    other: Option<usize>,
}
impl View {
    pub fn group(&self, k: u16) -> Option<&Group> {
        match k {
            REST => self.groups.iter().find(|g| g.of.is_none()),
            k => self.groups.get(k as usize).filter(|g| g.of.is_some()),
        }
    }
    pub fn level(&self, k: u16) -> Level {
        self.levels.get(k as usize).copied().unwrap_or_default()
    }
}

impl mixer::Mixer {
    /// How many strips there are to see, without the master.
    pub fn count(&self) -> usize {
        match self.stems.on {
            true => self.stems.order.len(),
            false => self.strips.len(),
        }
    }
    /// The strip at a place from the left. The master is one past the last.
    pub fn strip_at(&self, place: usize) -> usize {
        match self.stems.on {
            true => *self.stems.order.get(place).unwrap_or(&self.strips.len()),
            false => place.min(self.strips.len()),
        }
    }
    /// The place of a strip from the left, if it is on show.
    pub fn place(&self, n: usize) -> Option<usize> {
        match self.stems.on {
            _ if n >= self.strips.len() => Some(self.count()),
            true => self.stems.order.iter().position(|x| *x == n),
            false => Some(n),
        }
    }
    /// The type of a strip that stands for one, with all that belongs to it.
    pub fn group(&self, n: usize) -> Option<&Group> {
        match self.strips.get(n)?.lane {
            Lane::Stem(k) => self.stems.group(k),
            _ => None,
        }
    }
}

impl Studio {
    /// Put the strips of the types behind the others, for a window that shows
    /// them. Called with a new list of strips, before the focus is looked after.
    pub(super) fn stem_strips(&mut self, strips: &mut Vec<Strip>) {
        let on = self.layout.stems;
        let v = &mut self.mixer.stems;
        let turned = v.on != on;
        (v.on, v.groups, v.order) = (on, vec![], vec![]);
        if turned {
            // Each view keeps its own focus. The first time it is on the type
            // of the strip that had it, or on a strip of the type.
            let old = self.mixer.at;
            let last = self.mixer.strips.len();
            let other = self.mixer.stems.other.replace(old);
            self.mixer.at = other.unwrap_or(if old == last { usize::MAX } else { old });
        }
        if !on {
            return;
        }
        let s = &self.now.session;
        let types = s.types();
        let own = strips.len();
        let mut all: Vec<Option<Type>> = types.used().into_iter().map(Some).collect();
        all.push(None);
        for of in all {
            let mine = |x: &Strip| x.sounds() && x.stem.as_ref().map(|t| &t.0) == of.as_ref();
            // Layers and pads stay with their track.
            let head = |n: usize| (0..=n).rev().find(|n| !strips[*n].lane.inner());
            let shown = (0..own).filter(|n| head(*n).is_some_and(|n| mine(&strips[n])));
            let shown: Vec<usize> = shown.collect();
            if of.is_none() && shown.is_empty() {
                continue;
            }
            let v = &mut self.mixer.stems;
            let members = of
                .as_ref()
                .map_or(Members::default(), |t| s.members(&types, t));
            let open = v.open.contains(&of);
            let k = match of {
                Some(_) => v.groups.len() as u16,
                None => REST,
            };
            v.order.push(strips.len());
            if open {
                v.order.extend(&shown);
            }
            strips.push(self.stem_strip(k, &of, &members, open));
            self.mixer.stems.groups.push(Group {
                of,
                members,
                strips: shown,
                open,
            });
        }
    }
    fn stem_strip(&self, k: u16, of: &Option<Type>, members: &Members, open: bool) -> Strip {
        let gain = of
            .as_ref()
            .map_or(1., |t| self.now.session.routing.master.trims.gain(t).into());
        let s = &self.now.session;
        let mut cued = members
            .tracks
            .iter()
            .map(|i| s.tracks[*i].lane.routing.cue)
            .chain(
                members
                    .buses
                    .iter()
                    .filter_map(|id| Some(s.routing.bus(*id)?.cue)),
            );
        Strip {
            lane: Lane::Stem(k),
            name: of.as_ref().map_or(lang::Name::Word("Without a type"), |t| t.name()).into(),
            depth: 0,
            folded: Some(!open),
            gain,
            pan: 0.,
            mute: self.stem_state(members, false),
            solo: self.stem_state(members, true),
            safe: false,
            cue: !members.is_empty() && cued.all(|c| c),
            side: None,
            off: false,
            comment: String::new(),
            output: String::new(),
            group: String::new(),
            sends: vec![],
            inserts: vec![],
            stem: of.clone().map(|t| (t, true)),
        }
    }
    /// A strip that was closed away gives the focus to its type.
    pub(super) fn stem_focus(&mut self) {
        let m = &mut self.mixer;
        if !m.stems.on || m.place(m.at).is_some() {
            return;
        }
        let own = m.stems.groups.iter().position(|g| g.strips.contains(&m.at));
        let base = m.strips.len() - m.stems.groups.len();
        m.at = own.map_or(m.strip_at(0), |k| base + k);
    }
    pub(super) fn stem_tick(&mut self, fall: f32, now: Instant) {
        if !self.mixer.stems.on {
            return;
        }
        let play = self.handplay.sounding(&self.play);
        let count = self.mixer.stems.groups.len();
        self.mixer.stems.levels.resize(count, Level::default());
        for k in 0..count {
            let g = &self.mixer.stems.groups[k];
            if g.of.is_none() {
                continue;
            }
            let (peak, rms) = play.map_or((0., 0.), |p| {
                let types = &p.levels().types;
                (types.peak(k), types.rms(k))
            });
            let load = g.strips.iter().filter_map(|n| self.mixer.strips.get(*n));
            let load: f32 = load.map(|s| self.mixer.level(s.lane).load).sum();
            let l = &mut self.mixer.stems.levels[k];
            l.hear(peak, rms, fall, now);
            l.load = load;
        }
    }

    // ------------------------------------------------------------- commands

    /// Show the mixer of this window with a strip for each type, or with one
    /// for each track.
    pub fn stems_show(&mut self, on: bool) -> Result<()> {
        self.release()?;
        self.layout.stems = on;
        if !self.mixer_shown() {
            self.action(Action::Tab(Tab::Mixer))?;
        }
        self.mixer_refresh();
        self.status = match on {
            true if !self.now.session.typed() => {
                say("Stems view   •   Nothing has a stem type yet. Mark tracks first").into()
            }
            true => say("Stems view   •   One strip for each stem type").into(),
            false => say("Mixer   •   One strip for each track, folder and bus").into(),
        };
        Ok(())
    }
    pub fn stems_view(&mut self) -> Result<()> {
        let on = !(self.layout.stems && self.mixer_shown());
        self.stems_show(on)
    }
    /// The type that the focus of the mixer is on.
    pub(super) fn stem_strip_type(&self) -> Option<Option<Type>> {
        let group = self.mixer.group(self.mixer.at)?;
        self.mixer_ready().then(|| group.of.clone())
    }
    fn stem_param(&self) -> Result<Param> {
        let of = self.stem_here();
        let of = of.context("What is selected has no stem type yet")?;
        Ok(Param::Trim(of))
    }
    /// Move the trim of the type of what is selected by decibels.
    pub fn stem_trim(&mut self, d: i32) -> Result<()> {
        let param = self.stem_param()?;
        self.desk_turn(&param, d, false)
    }
    pub fn stem_trim_reset(&mut self) -> Result<()> {
        let param = self.stem_param()?;
        self.desk_reset(&param)
    }

    // ----------------------------------------------------- what a strip does

    /// What a key of the mixer does to the strip of a type. False leaves it to
    /// what the key does to any strip.
    pub(super) fn stem_strip_do(&mut self, k: Key) -> Result<bool> {
        let Some(group) = self.mixer.group(self.mixer.at).cloned() else {
            return Ok(false);
        };
        if let Some(no) = stem_refusal(&group, k) {
            bail!("{no}", no);
        }
        match (k, &group.of) {
            (Key::Fold, of) => {
                let open = &mut self.mixer.stems.open;
                match open.iter().position(|t| t == of) {
                    Some(at) => drop(open.remove(at)),
                    None => open.push(of.clone()),
                }
                self.mixer_refresh();
                let n = group.strips.len();
                let name = of.as_ref().map_or(lang::Name::Word("Without a type"), |t| t.name());
                self.status = match group.open {
                    true => said!("{name} closed", name),
                    false => said!("{name}   •   {what}", name, what = arrange::count(n, "strip")),
                };
            }
            // Solo buttons that cue go on as they do anywhere.
            (Key::Solo, _) if self.phones.solo => return Ok(false),
            (Key::Solo, Some(of)) if self.solo_ends() => self.stem_solo_only(of, &group.members)?,
            (Key::Mute, Some(of)) => self.stem_all_of(of, All::Mute)?,
            (Key::Solo, Some(of)) => self.stem_all_of(of, All::Solo)?,
            (Key::SoloOnly, Some(of)) => self.stem_solo_only(of, &group.members)?,
            _ => return Ok(false),
        }
        Ok(true)
    }
    pub(super) fn stem_solo_only(&mut self, of: &Type, members: &Members) -> Result<()> {
        ensure!(!members.is_empty(), "Nothing is of the type {of}", of = of.name());
        self.release()?;
        let s = &self.now.session;
        let mut others = s.tracks.iter().enumerate();
        let others = others.any(|(i, t)| t.lane.solo && !members.tracks.contains(&i))
            || s.routing
                .buses
                .iter()
                .any(|b| b.solo && !members.buses.contains(&b.id));
        let alone = !others && self.stem_state(members, true);
        self.levels("Solo", |s| {
            for (i, t) in s.tracks.iter_mut().enumerate() {
                t.lane.solo = !alone && members.tracks.contains(&i);
            }
            for b in &mut s.routing.buses {
                b.solo = !alone && members.buses.contains(&b.id);
            }
        })?;
        self.status = match alone {
            true => say("Nothing is soloed").into(),
            false => said!("{of} alone", of = of.name()),
        };
        Ok(())
    }
    pub(super) fn stem_strip_refusal(&self, k: Key) -> Option<&'static str> {
        stem_refusal(self.mixer.group(self.mixer.at)?, k)
    }
    /// What the fader of a type sets.
    pub(super) fn stem_fader(&self, k: u16) -> Option<(Owner, Param)> {
        let of = self.mixer.stems.group(k)?.of.clone()?;
        Some((Owner::PROJECT, Param::Trim(of)))
    }
}
fn stem_refusal(g: &Group, k: Key) -> Option<&'static str> {
    let ways = matches!(k, Key::Strip(_) | Key::Edge(_) | Key::Spot(_) | Key::Clear);
    match k {
        _ if ways || k == Key::Fold => None,
        _ if g.of.is_none() => {
            Some("These strips have no stem type, so nothing moves them together")
        }
        Key::Turn(_) | Key::Fine(_) | Key::Reset => None,
        Key::Mute | Key::Solo | Key::SoloOnly | Key::Cue | Key::Side(_) | Key::RestStrip => {
            let none = "Only folders and shared buses are of this type";
            g.members.is_empty().then_some(none)
        }
        _ => Some(PART),
    }
}
/// A trim in decibels, with its sign.
pub fn told(gain: f32) -> String {
    match gain {
        g if g < 1e-4 => say("-inf dB").into(),
        g => told!("{what:+.1} dB", what = 20. * g.min(MOST).log10() + 0.),
    }
}

#[cfg(test)]
#[path = "stemview/joint_tests.rs"]
mod joint_tests;
#[cfg(test)]
#[path = "stemview/tests.rs"]
mod tests;

// SPDX-License-Identifier: GPL-3.0-or-later
//! Marks that say what part of the music a track, folder or bus is, and what
//! can be done with everything of one type. What counts as which type is
//! decided in `session::stemtypes`.
use super::{arrange::count, mixer::Lane as StripLane, *};
use crate::audio::automation::Owner;
use session::{
    folders::{Row, HUES},
    launcher::MAX_COLOR,
    stemtypes::{Members, Type},
};

/// What a mark is put on.
#[derive(Clone, Debug, PartialEq)]
enum Target {
    Rows(Vec<Row>),
    Bus(u16),
}
/// What a command does with everything of a type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum All {
    Select,
    Solo,
    Mute,
    Disarm,
    Color,
}

impl Studio {
    /// The chosen tracks or folder, or the bus whose strip has the focus.
    fn stem_target(&self) -> Option<Target> {
        if self.stem_strip_type().is_some() {
            return None;
        }
        let strip = self.mixer.strips.get(self.mixer.at).map(|s| s.lane);
        if let Some(StripLane::Bus(id)) = strip.filter(|_| self.mixer_ready()) {
            return Some(Target::Bus(id));
        }
        let (tracks, folders) = self.chosen();
        let s = &self.now.session;
        let folders = folders
            .iter()
            .filter_map(|id| s.folders.iter().position(|f| f.id == *id));
        let rows: Vec<Row> = folders
            .map(Row::Folder)
            .chain(tracks.into_iter().map(Row::Track))
            .collect();
        (!rows.is_empty()).then_some(Target::Rows(rows))
    }
    pub(super) fn stem_mark_refusal(&self) -> Option<&'static str> {
        // The trim of a type goes with it, so this is an edit of the song.
        if self.live.running {
            return Some(commands::LIVE);
        }
        if self.capturing() {
            return Some(commands::TAKING);
        }
        self.stem_target()
            .is_none()
            .then_some("Select a track first")
    }
    /// The type of what is selected, its own or that of what it is in.
    pub fn stem_here(&self) -> Option<Type> {
        if let Some(of) = self.stem_strip_type() {
            return of;
        }
        let types = self.now.session.types();
        match self.stem_target()? {
            Target::Bus(id) => types.of(Owner::Bus(id), &self.now.session).cloned(),
            Target::Rows(rows) => match rows[0] {
                Row::Track(i) => types.tracks.get(i)?.clone(),
                Row::Folder(k) => types.folders.get(k)?.clone(),
            },
        }
    }
    /// Its own mark, which is what a name is typed for.
    fn stem_own(&self) -> Option<Type> {
        let s = &self.now.session;
        match self.stem_target()? {
            Target::Bus(id) => s.own_type(Owner::Bus(id)).cloned(),
            Target::Rows(rows) => match rows[0] {
                Row::Track(i) => s.tracks.get(i)?.lane.stem.clone(),
                Row::Folder(k) => s.folders.get(k)?.stem.clone(),
            },
        }
    }
    /// Mark what is selected, or take its mark away.
    pub fn stem_mark(&mut self, to: Option<Type>) -> Result<()> {
        let target = self.stem_target().context("Select a track first")?;
        let name = to.as_ref().map(|t| t.name().to_string());
        self.arrange_change("Stem type", |s| match target {
            Target::Bus(id) => s.set_bus_type(id, to),
            Target::Rows(rows) => {
                rows.into_iter().for_each(|r| s.set_type(r, to.clone()));
                Ok(())
            }
        })?;
        self.status = match (name, self.stem_here()) {
            (Some(name), _) => said!("Stem type is {name}   •   Ctrl+Z to undo", name),
            (None, None) => say("No stem type   •   Ctrl+Z to undo").into(),
            (None, Some(t)) => {
                said!("Its stem type is now that of what it is in: {what}", what = t.name())
            }
        };
        Ok(())
    }
    pub fn stem_name(&mut self) -> Result<()> {
        ensure!(self.stem_target().is_some(), "Select a track first");
        let now = self
            .stem_own()
            .map_or(String::new(), |t| t.name().to_string());
        self.enter(
            entry::What::StemType,
            "Stem type",
            now,
            "Drums, bass, voice, melody, harmony, effects, other, or a name of your own",
        );
        Ok(())
    }
    pub(super) fn stem_typed(&mut self, text: &str) -> Result<()> {
        self.stem_mark(Type::parse(text)?)
    }
    /// A mark as the inspector shows it.
    pub(super) fn stem_told(&self, own: &Option<Type>) -> String {
        match (own, self.stem_here().filter(|_| own.is_none())) {
            (Some(t), _) => t.name().to_string(),
            (None, Some(t)) => told!("As outside: {what}", what = t.name()),
            _ => say("None").into(),
        }
    }
    /// The next choice for a mark: none, the usual types, and the names that
    /// this project has.
    pub(super) fn stem_step(&self, s: &Session, now: &Option<Type>, d: i32) -> Option<Type> {
        let mut all: Vec<Option<Type>> = vec![None];
        all.extend(Type::ALL.map(Some));
        let named = s
            .types()
            .used()
            .into_iter()
            .filter(|t| matches!(t, Type::Named(_)));
        all.extend(named.map(Some));
        let at = all.iter().position(|t| t == now).unwrap_or(0) as i32;
        let next = (at + d).rem_euclid(all.len() as i32);
        all.swap_remove(next as usize)
    }

    // ------------------------------------------------- all of one type

    pub(super) fn stem_all_refusal(&self) -> Option<&'static str> {
        if self.capturing() {
            return Some(commands::TAKING);
        }
        self.stem_here()
            .is_none()
            .then_some("What is selected has no stem type yet")
    }
    /// Do something with everything of the type of what is selected.
    pub fn stem_all(&mut self, what: All) -> Result<()> {
        let of = self
            .stem_here()
            .context("What is selected has no stem type yet")?;
        self.stem_all_of(&of, what)
    }
    pub(super) fn stem_all_of(&mut self, of: &Type, what: All) -> Result<()> {
        let s = &self.now.session;
        let members = s.members(&s.types(), of);
        let name = of.name();
        match what {
            All::Select => {
                ensure!(!members.tracks.is_empty(), "No track is of the type {name}", name = name);
                let many = members.tracks.len();
                self.pick_tracks(members.tracks);
                self.status = said!("{name}   •   {count} selected", name, count = count(many, "track"));
                self.reveal_row(self.focus_row());
            }
            All::Disarm => {
                self.grid_tidy();
                let mut n = 0;
                for i in members.tracks {
                    if self.live.armed(i) {
                        self.arm(i)?;
                        n += 1;
                    }
                }
                self.status = match n {
                    0 => said!("{name}   •   No track was armed", name),
                    n => said!("{name}   •   {count} no longer armed", name, count = count(n, "track")),
                };
            }
            All::Color => {
                let color = match self.focus_row() {
                    Row::Folder(k) => s.folders[k].look.color,
                    Row::Track(i) => match s.tracks.get(i).map_or(0, |t| t.lane.look.color) {
                        // The one that it has by its place.
                        0 => MAX_COLOR + 1 + (i % HUES as usize) as u8,
                        c => c,
                    },
                };
                self.arrange_mark("Color of a stem type", |s| {
                    for i in members.tracks {
                        s.tracks[i].lane.look.color = color;
                    }
                    Ok(())
                })?;
                self.status = said!("{name}   •   All in this color   •   Ctrl+Z to undo", name);
            }
            All::Solo if self.solo_ends() => return self.stem_solo_only(of, &members),
            All::Solo | All::Mute => {
                let on = !self.stem_state(&members, what == All::Solo);
                let words = match (what, on) {
                    (All::Solo, true) => "Solo a stem type",
                    (All::Solo, false) => "End solo of a stem type",
                    (_, true) => "Mute a stem type",
                    _ => "Unmute a stem type",
                };
                ensure!(!members.is_empty(), "Nothing is of the type {name}", name);
                ensure!(!self.capturing(), commands::TAKING);
                self.release()?;
                self.levels(words, |s| {
                    let set = |mute: &mut bool, solo: &mut bool| match what {
                        All::Solo => *solo = on,
                        _ => *mute = on,
                    };
                    for &i in &members.tracks {
                        let l = &mut s.tracks[i].lane;
                        set(&mut l.mute, &mut l.solo);
                    }
                    let buses = s.routing.buses.iter_mut();
                    for b in buses.filter(|b| members.buses.contains(&b.id)) {
                        set(&mut b.mute, &mut b.solo);
                    }
                })?;
                self.status = said!("{name}   •   {words}   •   Ctrl+Z to undo", name, words);
            }
        }
        Ok(())
    }
    /// Whether all of them are soloed, or muted.
    pub(super) fn stem_state(&self, m: &Members, solo: bool) -> bool {
        let s = &self.now.session;
        let pick = |mute: bool, soloed: bool| if solo { soloed } else { mute };
        let mut tracks = m.tracks.iter().map(|i| &s.tracks[*i].lane);
        let mut buses = m.buses.iter().filter_map(|id| s.routing.bus(*id));
        !m.is_empty() && tracks.all(|l| pick(l.mute, l.solo)) && buses.all(|b| pick(b.mute, b.solo))
    }
}

#[cfg(test)]
#[path = "stemtypes/tests.rs"]
mod tests;

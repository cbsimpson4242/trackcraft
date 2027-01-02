// SPDX-License-Identifier: GPL-3.0-or-later
//! The list of settings that a note or event can move: everything about its
//! track that has an address, grouped by where it lives.
use super::*;

pub struct Finder {
    pub filter: String,
    pub at: usize,
}
/// A setting in the list.
pub struct Item {
    pub to: Param,
    pub group: String,
    pub name: String,
    /// Where it is now.
    pub value: String,
    /// The chosen ones have a curve for it.
    pub used: bool,
    /// Every note moves it in a voice of its own.
    pub alone: bool,
}

impl Studio {
    /// The list of settings takes the text.
    pub(in crate::studio) fn carried_choosing(&self) -> bool {
        self.carried.finder.is_some() && self.carried_shown()
    }
    pub(super) fn carried_choose(&mut self) -> Result<()> {
        self.carried.focus = true;
        self.carried.help = false;
        self.carried.finder = Some(Finder {
            filter: String::new(),
            at: 0,
        });
        if self.events_shown() {
            self.events.panel = events::Side::Curves;
            self.stretch_leave();
        } else {
            self.carried.open = true;
        }
        self.status = say("Type to find a setting   •   Up and Down choose   •   Enter gives it a curve").into();
        Ok(())
    }
    /// A press beside the list puts it away. True if that was all it did.
    pub(in crate::studio) fn carried_finder_shut(&mut self, hit: Action) -> bool {
        let own = |p: Part| matches!(p, Part::Pick(_) | Part::Turn(_) | Part::List);
        let inside = matches!(hit, Action::Carried(p) if own(p));
        let shut = self.carried_choosing() && !inside && self.carried.finder.take().is_some();
        if shut {
            self.status = say("No curve added").into();
        }
        shut
    }
    /// Every setting that fits the filter and that a curve can move.
    pub fn carried_found(&self) -> Vec<Item> {
        let Some(f) = &self.carried.finder else {
            return vec![];
        };
        let s = &self.now.session;
        let track = self.carried_track();
        let owner = Owner::Track(track);
        if s.tracks.get(track).is_none() {
            return vec![];
        }
        let used = self.carried().list;
        let notes = self.roll_ready();
        let all = auto::list(s, owner).into_iter();
        // What moves in every voice can only be moved there.
        let voices = auto::Place::ALL.map(Param::Voice).into_iter();
        let voices = voices.filter(|_| notes);
        let mut all: Vec<Param> = all.collect();
        all.extend(voices.filter(|p| auto::info(s, owner, p).is_some()));
        let mut seen: Vec<Param> = Vec::with_capacity(all.len());
        for p in all {
            if !seen.contains(&p) && engine::refusal(s, owner, &p).is_none() {
                seen.push(p);
            }
        }
        seen.into_iter()
            .filter_map(|to| Some((auto::info(s, owner, &to)?, to)))
            .filter(|(i, to)| {
                // By its name in the language of the program, or the English one.
                let own = told!("{group} {name}", group = i.group, name = i.name);
                envelope::matches(&f.filter, &own) || auto::other_name(s, owner, to).is_some_and(|n| envelope::matches(&f.filter, &n))
            })
            .map(|(i, to)| Item {
                value: auto::read(s, owner, &to).map_or(String::new(), |v| i.scale.show(v)),
                used: used.contains(&to),
                alone: notes && crate::audio::modulation::per_voice(&to),
                group: i.group,
                name: i.name,
                to,
            })
            .collect()
    }
    pub(in crate::studio) fn carried_find(&mut self, text: &str) {
        if let Some(f) = &mut self.carried.finder {
            f.filter.extend(text.chars().filter(|c| !c.is_control()));
            f.filter = f.filter.chars().take(60).collect();
            f.at = 0;
        }
    }
    /// The keys of the other lists of settings serve here too.
    pub(in crate::studio) fn carried_find_key(&mut self, k: envelope::Key) -> Result<()> {
        use envelope::Key as E;
        let list = self.carried_found();
        let Some(f) = &mut self.carried.finder else {
            return Ok(());
        };
        let last = list.len().saturating_sub(1);
        let at = f.at.min(last);
        f.at = at;
        match k {
            E::Escape => {
                self.carried.finder = None;
                self.status = say("No curve added").into();
            }
            E::Adjust(_) => {
                let to = list.into_iter().nth(at).context("Nothing fits the filter")?.to;
                self.carried.finder = None;
                let owner = Owner::Track(self.carried_track());
                return self.carried_new(owner, to);
            }
            E::Lane(d) => f.at = (at as i64 + i64::from(d)).clamp(0, last as i64) as usize,
            E::Focus(d) if !list.is_empty() => {
                // The first setting of the next or previous device.
                let starts = |i: &usize| *i == 0 || list[*i].group != list[*i - 1].group;
                let next = match d > 0 {
                    true => (at + 1..list.len()).find(starts).or(Some(0)),
                    false => (0..at).rev().find(starts).or((0..list.len()).rev().find(starts)),
                };
                f.at = next.unwrap_or(0);
            }
            E::Erase => {
                f.filter.pop();
                f.at = 0;
            }
            _ => {}
        }
        Ok(())
    }
}

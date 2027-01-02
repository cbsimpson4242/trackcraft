// SPDX-License-Identifier: GPL-3.0-or-later
//! The list of everything about a track, a bus or the project that can have a
//! lane, grouped by where it lives. What there is comes from the automation
//! addresses alone, so that a setting inside of anything is found as well.
use super::{envelope::Item, *};

pub struct Finder {
    pub owner: Owner,
    pub filter: String,
    pub at: usize,
    /// Only settings that have a curve.
    pub used: bool,
    /// The chosen curve goes over the clips.
    pub cover: bool,
    /// It lies over the strips, and chooses for the lanes below them.
    pub cell: bool,
}

impl Studio {
    /// The list of settings takes the text.
    pub(in crate::studio) fn strand_choosing(&self) -> bool {
        self.arrange.strands.finder.is_some()
    }
    pub(in crate::studio) fn strand_choose(&mut self, owner: Owner) -> Result<()> {
        self.release()?;
        self.arrange.focus = true;
        self.strand_seek(owner, false)
    }
    pub(in crate::studio) fn strand_seek(&mut self, owner: Owner, cell: bool) -> Result<()> {
        self.arrange.strands.finder = Some(Finder {
            owner,
            filter: String::new(),
            at: 0,
            used: false,
            cover: false,
            cell,
        });
        self.status =
            "Type to find a setting   •   Up and Down choose   •   Enter opens its lane".into();
        Ok(())
    }
    pub(in crate::studio) fn strand_choose_here(&mut self) -> Result<()> {
        let owner = self.strand_host().context("Select a track first")?;
        self.strand_choose(owner)
    }
    /// A press beside the list puts it away. True if that was all it did.
    pub(in crate::studio) fn strand_finder_shut(&mut self, hit: Action) -> bool {
        let own = |p: Part| {
            use Part::*;
            matches!(p, Pick(_) | Turn(_) | Used | Last | Every | List)
        };
        let inside = matches!(hit, Action::Arrange(Spot::Strand(p)) if own(p));
        let shut = !inside && self.arrange.strands.finder.take().is_some();
        if shut {
            self.status = "No lane added".into();
        }
        shut
    }
    /// Everything that fits, with what the list says about it.
    pub(super) fn strand_found(&self) -> Vec<(Param, auto::Info)> {
        let Some(f) = &self.arrange.strands.finder else {
            return vec![];
        };
        let s = &self.now.session;
        let drawn = if f.used { s.drawn(f.owner) } else { vec![] };
        // Curves laid over a setting are listed below it once they are there.
        let kinds = |p: Param| {
            let over = auto::Layer::ALL.map(|l| p.kind(Some(l)));
            let over = over.into_iter().filter(|p| f.used && drawn.contains(p));
            std::iter::once(p).chain(over.collect::<Vec<_>>())
        };
        auto::list(s, f.owner)
            .into_iter()
            .flat_map(kinds)
            .filter(|p| !f.used || drawn.contains(p))
            .filter_map(|p| Some((auto::info(s, f.owner, &p)?, p)))
            .filter(|(i, _)| envelope::matches(&f.filter, &format!("{} {}", i.group, i.name)))
            .map(|(i, p)| (p, i))
            .collect()
    }
    /// What the list shows, for a stretch of its rows.
    pub fn strand_items(&self, all: &[(Param, auto::Info)]) -> Vec<Item> {
        let Some(f) = &self.arrange.strands.finder else {
            return vec![];
        };
        let s = &self.now.session;
        let drawn = s.drawn(f.owner);
        all.iter()
            .map(|(p, i)| Item {
                group: i.group.clone(),
                name: i.name.clone(),
                fixed: auto::fixed(s, f.owner, p).is_some(),
                value: match auto::fixed(s, f.owner, p) {
                    Some(_) => "Cannot move".into(),
                    None => i.scale.show(self.strand_now(f.owner, p)),
                },
                used: drawn.contains(p),
            })
            .collect()
    }
    pub fn strand_list(&self) -> Vec<(Param, auto::Info)> {
        self.strand_found()
    }
    pub(in crate::studio) fn strand_find(&mut self, text: &str) {
        if let Some(f) = &mut self.arrange.strands.finder {
            f.filter.extend(text.chars().filter(|c| !c.is_control()));
            f.filter = f.filter.chars().take(60).collect();
            f.at = 0;
        }
    }
    /// The keys of the parameter list on the automation page serve here too.
    pub(in crate::studio) fn strand_find_key(&mut self, k: envelope::Key) -> Result<()> {
        use envelope::Key as E;
        let list = self.strand_found();
        let owners = self.now.session.owners();
        let Some(f) = &mut self.arrange.strands.finder else {
            return Ok(());
        };
        let at = f.at.min(list.len().saturating_sub(1));
        f.at = at;
        match k {
            E::Escape => {
                self.arrange.strands.finder = None;
                self.status = "No lane added".into();
            }
            E::Adjust(_) => {
                let (param, _) = list
                    .into_iter()
                    .nth(at)
                    .context("Nothing fits the filter")?;
                let (owner, cover) = (f.owner, f.cover);
                return self.strand_chose(owner, param, cover);
            }
            E::Lane(d) => {
                let last = list.len().max(1) as i64 - 1;
                f.at = (at as i64 + i64::from(d)).clamp(0, last) as usize;
            }
            E::Focus(d) if !list.is_empty() => {
                // The first setting of the next or previous device.
                let group = |i: usize| &list[i].1.group;
                let first = |i: usize| (0..=i).rev().take_while(|k| group(*k) == group(i)).last();
                f.at = match d > 0 {
                    true => (at..list.len())
                        .find(|i| group(*i) != group(at))
                        .unwrap_or(0),
                    false => {
                        let start = first(at).unwrap_or(0);
                        let before = start.checked_sub(1).unwrap_or(list.len() - 1);
                        first(before).unwrap_or(0)
                    }
                };
            }
            E::Owner(d) => {
                let now = f.owner;
                let row = |o: &Owner| {
                    let group = match o {
                        Owner::Track(_) => "Tracks",
                        Owner::Bus(_) if *o != Owner::PROJECT => "Buses",
                        _ => "",
                    };
                    choices::Row::new(self.strand_owner(*o)).within(group)
                };
                let next = choices::turn(&owners, &now, d, row)?;
                let f = self.arrange.strands.finder.as_mut().unwrap();
                f.owner = next;
                f.at = 0;
                let name = self.strand_owner(self.arrange.strands.finder.as_ref().unwrap().owner);
                self.status = format!("Settings of {name}");
            }
            E::Erase => {
                f.filter.pop();
                f.at = 0;
            }
            _ => {}
        }
        Ok(())
    }
    fn strand_chose(&mut self, owner: Owner, param: Param, cover: bool) -> Result<()> {
        if self.arrange.strands.finder.as_ref().is_some_and(|f| f.cell) {
            self.arrange.strands.finder = None;
            return self.row_show(owner, param);
        }
        if !cover {
            return self.strand_show(owner, param);
        }
        ensure!(owner != Owner::PROJECT, "The master has no clips");
        self.arrange.strands.finder = None;
        self.strand_shelf("Curve over the clips", owner, |f| {
            f.cover = Some(param.clone())
        })?;
        self.strand_select(owner);
        self.strand_give(Place {
            owner,
            param,
            cover: true,
            cell: false,
        });
        self.strand_reveal();
        self.strand_say();
        Ok(())
    }
    /// The switches above the list.
    pub(super) fn strand_find_part(&mut self, part: Part) -> Result<()> {
        let Some(f) = &mut self.arrange.strands.finder else {
            return Ok(());
        };
        match part {
            Part::Pick(i) => {
                f.at = usize::from(i);
                self.strand_find_key(envelope::Key::Adjust(1))
            }
            Part::Turn(n) => self.strand_find_key(envelope::Key::Lane(n.into())),
            Part::Used => {
                f.used ^= true;
                f.at = 0;
                Ok(())
            }
            Part::Last => {
                let last = self.arrange.strands.touched.clone();
                let (owner, param) = last.context("No setting was moved yet")?;
                self.strand_show(owner, param)
            }
            Part::Every => {
                let owner = f.owner;
                self.strand_every(owner)
            }
            _ => Ok(()),
        }
    }
}

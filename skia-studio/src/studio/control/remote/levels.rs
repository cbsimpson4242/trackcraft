// SPDX-License-Identifier: GPL-3.0-or-later
//! Which pages the eight knobs are on. There are four levels, always in this
//! order: the pages of the device in focus, those for every device of its kind,
//! those of the track, folder or bus, and those of the project. A device
//! without pages of its own shows the ones for its kind, so these are a level
//! by themselves only where it has some. Stepping through pages goes on from
//! one level to the next, and passes over those that have none.
use super::{super::pages::around, *};
use crate::session::control::{tags, Strip};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Level {
    #[default]
    Device,
    /// Every device of the kind of the one in focus.
    Kind,
    /// The track, folder or bus in focus.
    Strip,
    Project,
}
impl Level {
    pub const ALL: [Self; 4] = [Self::Device, Self::Kind, Self::Strip, Self::Project];
    pub fn name(self) -> &'static str {
        match self {
            Self::Device => "Device",
            Self::Kind => "Kind of device",
            Self::Strip => "Track",
            Self::Project => "Project",
        }
    }
    fn at(self) -> usize {
        self as usize
    }
}
const ALONE: &str = "Neither this track nor the project has pages of its own";

/// What the pages of a device are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// Its own, which it takes along.
    Own,
    /// Those that the user made for every device of its kind.
    Kind,
    /// The plug-in has arranged them.
    Declared,
    /// They follow from its settings.
    Made,
}
/// What the knobs are on now.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Focus {
    pub device: usize,
    /// The page of the device.
    pub page: usize,
    /// The place being edited.
    pub slot: usize,
    pub level: Level,
    /// The pages of the other levels, by `Level`.
    pub leaves: [usize; 4],
    /// A folder or bus that was chosen, and the track and folder that were
    /// selected then. It is let go of when these change.
    pub strip: Option<(Strip, usize, Option<u16>)>,
}
impl Focus {
    pub fn leaf(&self, level: Level) -> usize {
        match level {
            Level::Device => self.page,
            level => self.leaves[level.at()],
        }
    }
    pub fn turn(&mut self, level: Level, page: usize) {
        self.level = level;
        match level {
            Level::Device => self.page = page,
            level => self.leaves[level.at()] = page,
        }
    }
}
/// One page among all that can be reached from here.
#[derive(Clone, Debug, PartialEq)]
pub struct Leaf {
    pub level: Level,
    /// Its place among those of its level.
    pub at: usize,
    pub page: Page,
}

/// Whose setting a slot on a page of a device names.
pub fn owner_in(s: &Session, track: usize, place: Place, slot: &Slot) -> Option<Owner> {
    match place {
        Place::Project => s.slot_owner(Strip::Project, slot),
        _ => Some(owner_of(track, &slot.param)),
    }
}

/// Whose knobs are meant: those of the program, or of a controller that has a
/// track and device of its own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seat {
    pub focus: Focus,
    pub track: usize,
    folder: Option<u16>,
}
impl Seat {
    /// One of its own, which knows nothing of selected folders.
    pub fn own(track: usize, focus: Focus) -> Self {
        Self {
            focus,
            track,
            folder: None,
        }
    }
    fn on(self, level: Level, page: usize) -> Focus {
        let mut f = self.focus;
        f.turn(level, page);
        f
    }
}

impl Studio {
    pub(in crate::studio) fn seat(&self) -> Seat {
        Seat {
            focus: self.control.focus,
            track: self.now.track,
            folder: self.arrange.folder,
        }
    }
    /// The device in focus and its name.
    pub(in crate::studio) fn seat_place(&self, at: &Seat) -> Option<(Place, String)> {
        let t = self.now.session.tracks.get(at.track)?;
        let mut all = places(&t.lane);
        let i = at.focus.device.min(all.len().checked_sub(1)?);
        Some(all.swap_remove(i))
    }
    /// The track, folder or bus whose pages are on the third level.
    pub(in crate::studio) fn seat_strip(&self, at: &Seat) -> Strip {
        let s = &self.now.session;
        let here = (at.track, at.folder);
        let chosen = at.focus.strip.filter(|c| (c.1, c.2) == here);
        let chosen = chosen.map(|c| c.0).or(at.folder.map(Strip::Folder));
        chosen
            .filter(|c| s.strip_home(*c).is_some())
            .unwrap_or(Strip::Track(at.track))
    }
    pub(in crate::studio) fn remote_strip(&self) -> Strip {
        self.seat_strip(&self.seat())
    }
    pub(in crate::studio) fn remote_strip_choose(&mut self, strip: Strip) {
        let f = &mut self.control.focus;
        f.strip = Some((strip, self.now.track, self.arrange.folder));
        f.leaves[Level::Strip.at()] = 0;
    }
    /// The pages of a device of a track, and where they are from.
    pub(in crate::studio) fn device_pages(
        &self,
        track: usize,
        place: Place,
    ) -> (Vec<Page>, Source) {
        let s = &self.now.session;
        let own = own_pages(s, track, place);
        if !own.is_empty() {
            return (own, Source::Own);
        }
        let kind = self.kind_pages(track, place);
        if !kind.is_empty() {
            return (kind, Source::Kind);
        }
        let (all, declared) = given_pages(s, track, place);
        (
            all,
            if declared {
                Source::Declared
            } else {
                Source::Made
            },
        )
    }
    /// Whether anybody made pages for a level, so that knobs stop there.
    fn level_used(&self, at: &Seat, level: Level) -> bool {
        let s = &self.now.session;
        let place = || self.seat_place(at).map(|p| p.0);
        match level {
            Level::Device => place().is_some(),
            Level::Kind => place().is_some_and(|p| {
                self.kind_known(at.track, p) && !own_pages(s, at.track, p).is_empty()
            }),
            Level::Strip => !s.strip_pages(self.seat_strip(at)).is_empty(),
            // They are on the device already where that is the project.
            Level::Project => {
                !s.strip_pages(Strip::Project).is_empty() && place() != Some(Place::Project)
            }
        }
    }
    /// The level that the knobs are on: the chosen one, or the device where that
    /// has no pages.
    pub(in crate::studio) fn seat_level(&self, at: &Seat) -> Level {
        let level = at.focus.level;
        let any = match level {
            Level::Device | Level::Project => true,
            Level::Kind => {
                let place = self.seat_place(at).map(|p| p.0);
                place.is_some_and(|p| self.kind_known(at.track, p))
            }
            Level::Strip => self.level_used(at, level),
        };
        if any {
            level
        } else {
            Level::Device
        }
    }
    pub(in crate::studio) fn remote_level(&self) -> Level {
        self.seat_level(&self.seat())
    }
    pub(in crate::studio) fn seat_pages(&self, at: &Seat, level: Level) -> Vec<Page> {
        let (s, track) = (&self.now.session, at.track);
        let place = || self.seat_place(at).map(|p| p.0);
        match level {
            Level::Device => place().map_or(vec![], |p| self.device_pages(track, p).0),
            Level::Kind => place().map_or(vec![], |p| self.kind_pages(track, p)),
            Level::Strip => s.strip_pages(self.seat_strip(at)).to_vec(),
            Level::Project => match s.strip_pages(Strip::Project) {
                [] => given_pages(s, track, Place::Project).0,
                own => own.to_vec(),
            },
        }
    }
    pub(in crate::studio) fn level_pages(&self, level: Level) -> Vec<Page> {
        self.seat_pages(&self.seat(), level)
    }
    /// The page of the knobs, its place, and how many the level has.
    pub(in crate::studio) fn seat_page(&self, at: &Seat) -> Option<(Page, usize, usize)> {
        let level = self.seat_level(at);
        let mut all = self.seat_pages(at, level);
        let n = all.len();
        let i = at.focus.leaf(level).min(n.checked_sub(1)?);
        Some((all.swap_remove(i), i, n))
    }
    /// Whose setting a slot of a page is.
    pub(in crate::studio) fn seat_owner(
        &self,
        at: &Seat,
        level: Level,
        slot: &Slot,
    ) -> Option<Owner> {
        let s = &self.now.session;
        match level {
            Level::Device | Level::Kind => owner_in(s, at.track, self.seat_place(at)?.0, slot),
            Level::Strip => s.slot_owner(self.seat_strip(at), slot),
            Level::Project => s.slot_owner(Strip::Project, slot),
        }
    }
    pub(super) fn slot_owner(&self, level: Level, slot: &Slot) -> Option<Owner> {
        self.seat_owner(&self.seat(), level, slot)
    }
    /// What a level is about, in words.
    pub(in crate::studio) fn seat_title(&self, at: &Seat, level: Level) -> String {
        let s = &self.now.session;
        let place = self.seat_place(at);
        let device = || place.as_ref().map_or(String::new(), |p| p.1.clone());
        match level {
            Level::Device => device(),
            Level::Kind => {
                let kind = place.as_ref().and_then(|p| self.kind_of(at.track, p.0));
                kind.map_or_else(device, |k| format!("Every {}", k.name))
            }
            Level::Strip => s.strip_name(self.seat_strip(at)),
            Level::Project => "Project".into(),
        }
    }
    pub(in crate::studio) fn level_title(&self, level: Level) -> String {
        self.seat_title(&self.seat(), level)
    }
    /// The next or previous page. Behind the last one of a level come those of
    /// the next level that has some.
    pub(in crate::studio) fn seat_turn(&self, at: &Seat, d: i32) -> Result<Focus> {
        const NONE: &str = "This device has no remote controls";
        let level = self.seat_level(at);
        let n = self.seat_pages(at, level).len();
        if choices::listing() {
            let all = self.seat_leaves(at);
            ensure!(!all.is_empty(), NONE);
            let i = at.focus.leaf(level).min(n.saturating_sub(1));
            let now = all.iter().position(|l| (l.level, l.at) == (level, i));
            let row = |k: usize| {
                let l = &all[k];
                let row = choices::Row::new(&l.page.name).within(self.seat_title(at, l.level));
                row.id(k as u64)
            };
            let to = choices::choose(now, all.len(), row, || Ok(now.unwrap_or(0)))?;
            return Ok(at.on(all[to].level, all[to].at));
        }
        let to = at.focus.leaf(level).min(n.saturating_sub(1)) as i64 + i64::from(d);
        if (0..n as i64).contains(&to) {
            return Ok(at.on(level, to as usize));
        }
        let used = |l: &Level| *l == level && n > 0 || self.level_used(at, *l);
        let all: Vec<Level> = Level::ALL.into_iter().filter(used).collect();
        ensure!(!all.is_empty(), NONE);
        let here = all.iter().position(|l| *l == level);
        let next = here.map_or(all[0], |i| all[around(i, d.signum(), all.len())]);
        let count = self.seat_pages(at, next).len();
        ensure!(count > 0, NONE);
        Ok(at.on(next, if d < 0 { count - 1 } else { 0 }))
    }
    pub(in crate::studio) fn remote_turn(&mut self, d: i32) -> Result<()> {
        self.control.focus = self.seat_turn(&self.seat(), d)?;
        self.remote_says();
        Ok(())
    }
    /// On to the next level that has pages, or back.
    pub(in crate::studio) fn seat_step(&self, at: &Seat, d: i32) -> Result<Focus> {
        let used = |l: &Level| self.level_used(at, *l);
        let all: Vec<Level> = Level::ALL.into_iter().filter(used).collect();
        let level = self.seat_level(at);
        ensure!(all.iter().any(|l| *l != level), ALONE);
        let here = all.iter().position(|l| *l == level);
        let step = || Ok(here.map_or(0, |i| around(i, d.signum(), all.len())));
        let row = |i: usize| choices::Row::new(self.seat_title(at, all[i])).id(i as u64);
        let level = all[choices::choose(here, all.len(), row, step)?];
        Ok(Focus { level, ..at.focus })
    }
    /// Why there is no other level to go to.
    pub(in crate::studio) fn remote_alone(&self) -> Option<&'static str> {
        choices::by_steps(|| self.seat_step(&self.seat(), 1)).is_err().then_some(ALONE)
    }
    pub(in crate::studio) fn remote_level_step(&mut self, d: i32) -> Result<()> {
        self.control.focus = self.seat_step(&self.seat(), d)?;
        self.remote_says();
        Ok(())
    }
    pub(in crate::studio) fn remote_go(&mut self, level: Level, page: usize) {
        self.control.focus.turn(level, page);
        self.remote_says();
    }
    /// Every page that can be reached from here, in the order of the levels.
    pub(in crate::studio) fn seat_leaves(&self, seat: &Seat) -> Vec<Leaf> {
        let used = Level::ALL.into_iter().filter(|l| self.level_used(seat, *l));
        used.flat_map(|level| {
            let pages = self.seat_pages(seat, level).into_iter().enumerate();
            pages.map(move |(at, page)| Leaf { level, at, page })
        })
        .collect()
    }
    pub(in crate::studio) fn remote_leaves(&self) -> Vec<Leaf> {
        self.seat_leaves(&self.seat())
    }
    /// The next page that carries a word, counted from the one in focus. The
    /// one in focus is the last to be asked, so asking again goes on.
    pub(in crate::studio) fn seat_tagged(
        &self,
        at: &Seat,
        tag: &str,
        only: Option<Level>,
    ) -> Result<Focus> {
        let tag = tags::clean(tag).context("Say which word the page has")?;
        let all = self.seat_leaves(at);
        let level = self.seat_level(at);
        let i = self.seat_page(at).map_or(0, |p| p.1);
        let here = all.iter().position(|l| (l.level, l.at) == (level, i));
        let from = here.map_or(0, |i| i + 1);
        let turn = (0..all.len()).map(|i| &all[(from + i) % all.len()]);
        let mut turn = turn.filter(|l| only.is_none_or(|o| o == l.level));
        let found = turn.find(|l| l.page.tags.contains(&tag));
        let l = found.with_context(|| format!("No page here has the tag \"{tag}\""))?;
        Ok(at.on(l.level, l.at))
    }
    #[cfg(test)]
    pub(in crate::studio) fn remote_tagged(&mut self, tag: &str) -> Result<()> {
        self.control.focus = self.seat_tagged(&self.seat(), tag, None)?;
        self.remote_says();
        Ok(())
    }
    pub(super) fn remote_says(&mut self) {
        let level = self.remote_level();
        let whose = self.level_title(level);
        self.status = match self.remote_page() {
            Some((page, i, n)) => {
                format!(
                    "Remote controls   •   {whose}   •   {} {}/{n}",
                    page.name,
                    i + 1
                )
            }
            None => format!("Remote controls   •   {whose} has none"),
        };
    }
}

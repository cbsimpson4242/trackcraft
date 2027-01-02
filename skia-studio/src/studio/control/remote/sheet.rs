// SPDX-License-Identifier: GPL-3.0-or-later
//! The Remotes page: its controls, the lists it opens and the rows of the
//! inspector. What they do is in `edit.rs`.
use super::{super::pages::around, *};
use crate::session::control::Strip;
use crate::studio::{
    controls::Sheet,
    entry::What,
    lists::Scope as List,
    palette::{Entry, Pick},
};

/// Controls of the page, in their order behind the first one.
const LEVEL: usize = 1;
const DEVICE: usize = 2;
const STRIP: usize = 3;
const PAGE: usize = 4;
const FROM: usize = 5;
const LEARN: usize = 6;
/// The first knob.
pub(in crate::studio::control) const KNOBS: usize = 7;
const EDIT: usize = KNOBS + SLOTS;
const PAGES: usize = EDIT + 7;

/// The group of its commands.
pub(in crate::studio) const SHEET: &str = "Remotes page";
/// The section of the inspector.
pub(in crate::studio) const SECTION: &str = "Remote controls";

/// "Track: Bass, Volume" for a setting among those of many owners.
fn full(s: &Session, owner: Owner, name: &str) -> String {
    match owner.host() {
        Owner::Slot(..) => name.into(),
        Owner::Track(i) | Owner::Clip(i, _) => {
            let track = s.tracks.get(i).map_or(String::new(), |t| t.lane.name.clone());
            told!("{track}: {name}", track, name = known(name))
        }
        Owner::PROJECT => told!("Project: {name}", name = known(name)),
        Owner::Bus(id) => {
            let bus = s.routing.bus(id).map_or(String::new(), |b| b.name.clone());
            format!("{bus}: {}", known(name).show())
        }
    }
}

impl Studio {
    pub(in crate::studio::control) fn remote_tools(&self, all: &mut Vec<crate::bridge::Tool>) {
        let g = "Remote controls";
        let level = self.view_level();
        all.push(tool(g, "Pages of", level.name(), level != Level::Device));
        let device = self.remote_place().map_or(say("None").into(), |p| p.1);
        all.push(tool(g, "Device", device, false));
        let mut strip = self.now.session.strip_name(self.remote_strip());
        if let Strip::Track(i) = self.remote_strip() {
            // With the round of its clip in the launcher, or how long that waits.
            let told = self.live.column(i).and_then(|j| self.live.told(i, j));
            strip.extend(told.map(|[text, _]| told!(", {text}", text)));
        }
        all.push(tool(g, "Track", strip, false));
        let page = self.view_page();
        let name = page.as_ref().map_or(say("None").into(), |(p, i, n)| {
            told!("{name} {number}/{n}", name = p.name, number = i + 1, n)
        });
        all.push(tool(g, "Knobs", name, false));
        all.push(tool(g, "Made by", self.view_source(), false));
        let learning = self.control_learning().is_some();
        let text = if learning { "Move a knob" } else { "Start" };
        all.push(tool(g, "Learn knob", text, learning));
        let slot = self.control.focus.slot % SLOTS;
        let knob = |i: usize| {
            let p = &page.as_ref()?.0;
            let mut r = self.remote_on(level, p, i)?;
            // Two tracks may both have a volume here.
            let far = p.slots[i].as_ref().filter(|s| s.of.is_some());
            if far.is_some_and(|s| s.name.is_empty()) {
                r.name = told!("{owner_name} {name}", owner_name = self.owner_name(r.owner), name = r.name);
            }
            Some(r)
        };
        for i in 0..SLOTS {
            let (name, text) = match knob(i) {
                Some(r) => (r.name, r.text),
                None => match page.as_ref().map(|p| p.0.slots[i].is_some()) {
                    // What it was on may come back with undo.
                    Some(true) => (told!("Gone"), "-".into()),
                    _ => (told!("Empty"), "-".into()),
                },
            };
            let group = if i < 4 { "Knobs 1-4" } else { "Knobs 5-8" };
            all.push(tool(group, format!("{} {name}", i + 1), text, i == slot));
        }
        let e = "Edit knob";
        all.push(tool(e, "Knob", slot + 1, false));
        let shown = knob(slot);
        let name = shown.as_ref().map_or(say("None").into(), |r| r.name.clone());
        all.push(tool(e, "Parameter", name, false));
        all.push(tool(e, "Find", "List", false));
        let waits = self.remote_catching().is_some();
        let text = if waits { "Click a control" } else { "Start" };
        all.push(tool(e, "Touch", text, waits));
        all.push(tool(e, "Name", "Rename", false));
        all.push(tool(e, "Place", told!("{slot} of {SLOTS}", slot = slot + 1, SLOTS), false));
        all.push(tool(e, "Clear knob", "Remove", false));
        let p = "Pages";
        let tag = self.control.page.tag.clone();
        let every = tag.is_none();
        all.push(tool(p, "All pages", "List", false));
        all.push(tool(p, "Only tag", tag.unwrap_or(say("Any").into()), !every));
        all.push(tool(p, "Add page", "New", false));
        all.push(tool(p, "Copy page", "Duplicate", false));
        all.push(tool(p, "Page name", "Rename", false));
        let tags = page.as_ref().map_or(String::new(), |p| p.0.tags.join(", "));
        let any = !tags.is_empty();
        all.push(tool(p, "Tags", if any { tags } else { say("None").into() }, any));
        let order = page.map_or("-".into(), |(_, i, n)| told!("{number} of {n}", number = i + 1, n));
        all.push(tool(p, "Order", order, false));
        all.push(tool(p, "Remove page", "Remove", false));
        all.push(tool(p, "Reset pages", "Start over", false));
    }
    pub(in crate::studio::control) fn remote_tool(&mut self, k: usize, d: i32) -> Result<()> {
        const LAST_KNOB: usize = EDIT - 1;
        match k {
            LEVEL => self.view_step(d),
            DEVICE => {
                let level = self.control.focus.level;
                self.remote_device(d)?;
                // The pages for a kind stay on show for the next device.
                if level == Level::Kind {
                    self.view_show(level)
                        .or_else(|_| self.view_show(Level::Device))?;
                }
                Ok(())
            }
            STRIP => self.strip_step(d),
            PAGE => self.view_turn(d),
            FROM => {
                self.status = self.view_says().into();
                Ok(())
            }
            LEARN if self.control_learning().is_some() => {
                self.control_cancel_learn();
                self.status = say("Controller learning cancelled").into();
                Ok(())
            }
            LEARN => {
                let slot = self.control.focus.slot % SLOTS;
                let name = told!("Remote control {slot}", slot = slot + 1);
                self.control_learn_goal(session::control::Goal::Remote(slot as u8), name)
            }
            KNOBS..=LAST_KNOB => {
                self.control.focus.slot = k - KNOBS;
                let r = self
                    .view_knob(k - KNOBS)
                    .context("Choose a parameter for it first")?;
                let one = match r.steps {
                    0 => 0.02,
                    n => 1. / n as f32,
                };
                let fine = if self.midi.roll.mods.ctrl { 0.2 } else { 1. };
                let one = if r.steps == 0 { one * fine } else { one };
                let v = (r.value + d as f32 * one).clamp(0., 1.);
                self.control_set(Aim::Param(r.owner, r.param), v, Duration::ZERO);
                Ok(())
            }
            _ => match (k.saturating_sub(EDIT), k.saturating_sub(PAGES)) {
                (0, _) => {
                    self.control.focus.slot = around(self.control.focus.slot, d, SLOTS);
                    Ok(())
                }
                (1, _) => self.remote_choose(d),
                (2, _) => self.show_list(List::RemoteSettings),
                (3, _) => self.remote_catch(),
                (4, _) => self.remote_name_open(true),
                (5, _) => self.remote_swap(d),
                (6, _) => self.remote_clear(),
                (_, 0) => self.show_list(List::Remotes),
                (_, 1) => self.remote_filter(d),
                (_, 2) => self.remote_add(),
                (_, 3) => self.remote_double(),
                (_, 4) => self.remote_name_open(false),
                (_, 5) => self.remote_tag_open(),
                (_, 6) => self.remote_shift(d),
                (_, 7) => self.remote_remove(),
                (_, 8) => self.remote_reset(),
                _ => Ok(()),
            },
        }
    }
    /// The parameter behind a control of the page.
    pub(in crate::studio::control) fn remote_param(&self, k: usize) -> Option<(Owner, Param)> {
        let r = self.view_knob(k.checked_sub(KNOBS)?)?;
        Some((r.owner, r.param))
    }
    /// A knob of the page on show.
    pub(in crate::studio) fn view_knob(&self, i: usize) -> Option<Shown> {
        self.remote_on(self.view_level(), &self.view_page()?.0, i)
    }
    /// The next page of the level on show, in a circle.
    pub(in crate::studio) fn view_turn(&mut self, d: i32) -> Result<()> {
        let level = self.control.focus.level;
        let n = self.level_pages(self.view_level()).len();
        ensure!(
            n > 0,
            "There are no pages here yet. Add page makes the first"
        );
        let at = self.control.focus.leaf(level).min(n - 1);
        self.control.focus.turn(level, around(at, d, n));
        self.status = self.view_says().into();
        Ok(())
    }
    fn view_says(&self) -> String {
        let whose = self.level_title(self.view_level());
        let from = self.view_source();
        match self.view_page() {
            Some((p, i, n)) => {
                let tags = match p.tags.is_empty() {
                    true => String::new(),
                    false => told!("   •   {tags}", tags = p.tags.join(", ")),
                };
                told!("{whose}   •   {name} {number}/{n}   •   {from}{tags}", whose, name = p.name, number = i + 1, n, from, tags)
            }
            None => told!("{whose}   •   {from}", whose, from),
        }
    }
    pub(in crate::studio) fn remote_tag_open(&mut self) -> Result<()> {
        self.view_page().context("There are no pages here yet")?;
        let text = self.remote_tags();
        let note =
            "Words with commas between them, such as mix, perform   •   Empty takes them away";
        self.enter(What::RemoteTags, "Tags of this page", text, note);
        Ok(())
    }
    /// Every tag on a page that can be reached from here.
    pub(in crate::studio) fn remote_all_tags(&self) -> Vec<String> {
        let leaves = self.remote_leaves().into_iter();
        let mut all: Vec<String> = leaves.flat_map(|l| l.page.tags).collect();
        all.extend(self.view_page().map_or(vec![], |p| p.0.tags));
        all.sort();
        all.dedup();
        all
    }
    /// The list of pages shows only those with one tag, or all of them.
    fn remote_filter(&mut self, d: i32) -> Result<()> {
        let all = self.remote_all_tags();
        ensure!(
            !all.is_empty(),
            "No page here has a tag yet. Add one under Tags"
        );
        let now = self.control.page.tag.as_ref();
        let at = now.and_then(|t| all.iter().position(|x| x == t));
        let at = around(at.map_or(0, |i| i + 1), d, all.len() + 1);
        self.control.page.tag = at.checked_sub(1).map(|i| all[i].clone());
        self.status = match &self.control.page.tag {
            Some(t) => said!("The list of pages shows those with the tag \"{t}\"", t),
            None => say("The list of pages shows all").into(),
        };
        Ok(())
    }

    // --------------------------------------------------------------- lists

    pub(in crate::studio) fn remote_entries(&self, list: List) -> Vec<Entry> {
        let entry = |n: usize, name: String, category: String, about: String, why| Entry {
            name,
            category,
            about,
            keys: String::new(),
            why,
            pick: Pick::Listed(list, n),
        };
        if list == List::RemoteSettings {
            let taking = self.capturing().then_some(commands::TAKING);
            let why = taking.or(self.live.running.then_some(commands::LIVE));
            let s = &self.now.session;
            let far = matches!(self.view_level(), Level::Strip | Level::Project);
            let all = self.remote_choices().into_iter().enumerate();
            let line = |(n, (owner, p)): (usize, (Owner, Param))| {
                let info = auto::info(s, owner, &p)?;
                let name = if far {
                    full(s, owner, &info.name)
                } else {
                    info.name
                };
                let about = self
                    .param_now(owner, &p)
                    .map_or(String::new(), |v| info.scale.show(v));
                Some(entry(n, name, info.group, about, why))
            };
            return all.filter_map(line).collect();
        }
        let only = self.control.page.tag.as_ref();
        let all = self.remote_leaves().into_iter().enumerate();
        let all = all.filter(|(_, l)| only.is_none_or(|t| l.page.tags.contains(t)));
        let line = |(n, l): (usize, Leaf)| {
            let on = l.page.slots.iter().flatten().count();
            let mut about = arrange::count(on, "knob");
            if !l.page.tags.is_empty() {
                about += &told!("   •   {tags}", tags = l.page.tags.join(", "));
            }
            entry(n, l.page.name, self.level_title(l.level), about, None)
        };
        all.map(line).collect()
    }
    /// The row to begin on.
    pub(in crate::studio) fn remote_entry_start(&self, list: List) -> usize {
        if list == List::RemoteSettings {
            let now = self.view_choice();
            let mut all = self.remote_choices().into_iter();
            return now.and_then(|n| all.position(|p| p == n)).unwrap_or(0);
        }
        let level = self.remote_level();
        let at = self.remote_page().map_or(0, |p| p.1);
        let mut all = self.remote_leaves().into_iter();
        let at = all.position(|l| (l.level, l.at) == (level, at));
        at.filter(|_| self.control.page.tag.is_none()).unwrap_or(0)
    }
    pub(in crate::studio) fn remote_entry_run(&mut self, list: List, n: usize) -> Result<()> {
        if list == List::RemoteSettings {
            return self.remote_pick(n);
        }
        let all = self.remote_leaves();
        let l = all.get(n).context("This page is gone")?;
        let (level, at) = (l.level, l.at);
        self.remote_go(level, at);
        Ok(())
    }

    // ----------------------------------------------------------- inspector

    /// The pages of the selected track or folder: name, and what is on it.
    pub(in crate::studio) fn remote_rows(&self) -> Vec<(String, String)> {
        let line = |p: &Page| {
            let on = p.slots.iter().flatten().count();
            let text = match p.tags.is_empty() {
                true => arrange::count(on, "knob"),
                false => told!("{on}, {tags}", on, tags = p.tags.join(", ")),
            };
            (p.name.clone(), text)
        };
        let pages = self.now.session.strip_pages(self.inspected_strip());
        pages.iter().map(line).collect()
    }
    fn inspected_strip(&self) -> Strip {
        match self.arrange.folder {
            Some(id) => Strip::Folder(id),
            None => Strip::Track(self.now.track),
        }
    }
    /// Open the pages of the selected track or folder, at one of them.
    pub(in crate::studio) fn remote_show_strip(&mut self, page: usize) -> Result<()> {
        self.open_control(super::super::pages::Kind::Remote)?;
        self.control.focus.strip = None;
        self.view_show(Level::Strip)?;
        self.control.focus.turn(Level::Strip, page);
        Ok(())
    }
    /// Put the knobs on a page of the selected track or folder.
    pub(in crate::studio) fn remote_use_strip(&mut self, page: usize) -> Result<()> {
        self.control.focus.strip = None;
        let n = self.level_pages(Level::Strip).len();
        ensure!(n > 0, "No pages yet. Open this row to make the first");
        self.remote_go(Level::Strip, page % n);
        Ok(())
    }
    /// The page is there for its own keys.
    pub(in crate::studio) fn remote_ready(&self) -> bool {
        self.sheet() == Some(Sheet::Remotes)
    }
}

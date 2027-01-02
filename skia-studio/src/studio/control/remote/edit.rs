// SPDX-License-Identifier: GPL-3.0-or-later
//! Changing pages of remote controls. The Remotes page shows one level at a
//! time, also one that has no pages yet, and every change here is about that
//! one. Those of devices, tracks and the project are part of the project and
//! can be undone. Those for a kind of device are the user's and stay whatever
//! is undone.
use super::{super::pages::around, kinds::ALONE, *};
use crate::session::control::{tags, Strip};

/// A place that waits for a control to be touched.
#[derive(Clone, Debug, PartialEq)]
pub struct Catch {
    pub slot: usize,
    focus: Focus,
    /// Whose pages they are, as another track may be selected on the way.
    strip: Strip,
    /// The track by then, which has to be the same for its pages.
    track: (usize, String),
    /// The knob that was turned last in a plug-in's own window by then.
    touched: Option<(Owner, Param)>,
}
/// What the pages on show belong to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    Device(Place),
    Kind(Place),
    Strip(Strip),
}
pub const FAR: &str =
    "Pages of a device hold its own settings. Show the pages of the track or the project first";

/// Change the pages of a device. What it showed so far becomes its own.
fn change(
    s: &mut Session,
    track: usize,
    place: Place,
    mut mine: Vec<Page>,
    edit: impl FnOnce(&mut Vec<Page>) -> Result<()>,
) -> Result<()> {
    edit(&mut mine)?;
    ensure!(mine.len() <= MAX_PAGES, "This device has too many pages");
    // A device has to have its identity stored before anything names it.
    for slot in mine.iter().flat_map(|p| p.slots.iter().flatten()) {
        auto::settle(s, owner_of(track, &slot.param), &slot.param);
    }
    let way = place.split().0;
    for slot in mine.iter_mut().flat_map(|p| p.slots.iter_mut().flatten()) {
        if let Some(own) = slot.param.past(way).map(std::borrow::Cow::into_owned) {
            slot.param = own;
        }
    }
    let id = module_of(place);
    let l = &mut s.tracks.get_mut(track).context("This device is gone")?.lane;
    let book = book_mut(l, place).context("This device is gone")?;
    book.0.retain(|p| p.module != id);
    book.0.extend(mine);
    ensure!(book.valid(), "This device has too many pages");
    Ok(())
}
fn named(n: usize) -> Page {
    Page {
        name: format!("Page {n}"),
        ..Page::default()
    }
}

impl Studio {
    /// The level that the page is about, which may have no pages yet.
    pub(in crate::studio) fn view_level(&self) -> Level {
        match (self.control.focus.level, self.remote_place()) {
            // The project stands behind the devices of every track, too.
            (Level::Device, Some((Place::Project, _))) => Level::Project,
            (level, _) => level,
        }
    }
    pub(in crate::studio) fn view_page(&self) -> Option<(Page, usize, usize)> {
        let level = self.view_level();
        let mut all = self.level_pages(level);
        let n = all.len();
        let at = self.view_at().min(n.checked_sub(1)?);
        Some((all.swap_remove(at), at, n))
    }
    fn view_at(&self) -> usize {
        // Not `view_level`: the project in place of a device has its page there.
        self.control.focus.leaf(self.control.focus.level)
    }
    fn target(&self) -> Result<Target> {
        let place = || {
            let place = self.remote_place().map(|p| p.0);
            place.context("This track has no devices")
        };
        Ok(match self.view_level() {
            Level::Device => Target::Device(place()?),
            Level::Kind => Target::Kind(place()?),
            Level::Strip => Target::Strip(self.remote_strip()),
            Level::Project => Target::Strip(Strip::Project),
        })
    }
    /// Where the pages on show come from, in words.
    pub(in crate::studio) fn view_source(&self) -> String {
        let place = self.remote_place().map(|p| p.0);
        match (self.view_level(), place) {
            (Level::Device, Some(p)) => match self.device_pages(self.now.track, p).1 {
                Source::Own => "This device's own".into(),
                Source::Kind => {
                    let kind = self.kind_of(self.now.track, p);
                    kind.map_or("Its kind's".into(), |k| format!("For every {}", k.name))
                }
                Source::Declared => "The plug-in's".into(),
                Source::Made => "Automatic".into(),
            },
            (Level::Device, None) => "None".into(),
            (Level::Kind, Some(p)) => match self.kind_known(self.now.track, p) {
                true => "Your settings".into(),
                false => "None yet".into(),
            },
            (Level::Kind, None) => "None yet".into(),
            (level, _) => {
                let strip = match level {
                    Level::Project => Strip::Project,
                    _ => self.remote_strip(),
                };
                match self.now.session.strip_pages(strip) {
                    [] if strip == Strip::Project => "Automatic".into(),
                    [] => "None yet".into(),
                    _ => "This project".into(),
                }
            }
        }
    }
    /// Show another level on the page. The knobs follow if it has pages.
    pub(in crate::studio) fn view_step(&mut self, d: i32) -> Result<()> {
        let n = Level::ALL.len();
        let at = Level::ALL.iter().position(|l| *l == self.view_level());
        let place = self.remote_place().map(|p| p.0);
        let there = |at: usize| match Level::ALL[at] {
            Level::Device => place.is_some_and(|p| p != Place::Project),
            Level::Kind => place.is_some_and(|p| self.kind_of(self.now.track, p).is_some()),
            Level::Strip | Level::Project => true,
        };
        let row = |i: usize| {
            let why = (!there(i)).then_some("This track has no such device");
            choices::Row::new(Level::ALL[i].name()).refused(why)
        };
        let now = at.unwrap_or(0);
        let step = || Ok(choices::pass(now, d, n, there).unwrap_or(now));
        let to = choices::choose(at, n, row, step)?;
        self.view_show(Level::ALL[to])
    }
    pub(in crate::studio) fn view_show(&mut self, level: Level) -> Result<()> {
        if level == Level::Kind {
            let place = self.remote_place().context("This track has no devices")?.0;
            self.kind_of(self.now.track, place).context(ALONE)?;
        }
        self.control.focus.level = level;
        let title = self.level_title(level);
        self.status = match (self.level_pages(level).len(), level) {
            (0, Level::Kind) => {
                format!(
                    "{title}   •   No pages yet. The first change starts from those of this device"
                )
            }
            (0, _) => format!("{title}   •   No pages yet. Add page makes the first"),
            (_, Level::Kind) => {
                format!("{title}   •   Kept with your settings. Undo does not reach these pages")
            }
            (n, _) => format!("{title}   •   {}", arrange::count(n, "page")),
        };
        Ok(())
    }
    /// Another track, folder or bus for the third level.
    pub(in crate::studio) fn strip_step(&mut self, d: i32) -> Result<()> {
        let s = &self.now.session;
        ensure!(
            !s.tracks.is_empty() || !s.routing.buses.is_empty(),
            commands::NO_TRACKS
        );
        // The track, the folders around it from the inside out, and all buses.
        let mut all: Vec<Strip> = vec![];
        if let Some(t) = s.tracks.get(self.now.track) {
            all.push(Strip::Track(self.now.track));
            let around = s.folder_path(t.lane.folder);
            all.extend(around.into_iter().rev().map(Strip::Folder));
        }
        let folders = s.folders.iter().map(|f| Strip::Folder(f.id));
        let buses = s
            .routing
            .buses
            .iter()
            .filter_map(|b| s.strip_home(Strip::Bus(b.id)));
        for strip in folders.chain(buses) {
            if !all.contains(&strip) {
                all.push(strip);
            }
        }
        let now = s.strip_home(self.remote_strip());
        let row = |x: &Strip| {
            let group = match x {
                Strip::Track(_) => "",
                Strip::Folder(_) => "Folders",
                _ => "Buses",
            };
            choices::Row::new(s.strip_name(*x)).within(group)
        };
        let to = choices::turn(&all, &now.unwrap_or(all[0]), d.signum(), row)?;
        self.remote_strip_choose(to);
        self.view_show(Level::Strip)
    }

    /// Change the pages on show, as one undo step where they are part of the
    /// project.
    fn remote_edit(
        &mut self,
        status: &str,
        edit: impl FnOnce(&mut Session, &mut Vec<Page>, &mut Focus) -> Result<()>,
    ) -> Result<()> {
        ensure!(!self.live.running, commands::LIVE);
        ensure!(!self.capturing(), commands::TAKING);
        let target = self.target()?;
        let track = self.now.track;
        let level = self.control.focus.level;
        let mut focus = self.control.focus;
        // Whatever level it is, `page` is the page for the edit.
        focus.page = focus.leaf(level);
        let mut done = status.to_string();
        let mut base = Some(self.now.clone());
        let start = match target {
            Target::Kind(p) if !self.kind_known(track, p) => self.device_pages(track, p).0,
            _ => self.level_pages(self.view_level()),
        };
        let edit = |s: &mut Session, all: &mut Vec<Page>, f: &mut Focus| {
            f.page = f.page.min(all.len().saturating_sub(1));
            edit(s, all, f)
        };
        let result = match target {
            Target::Device(place) => {
                let mut s = self.now.session.clone();
                let result = change(&mut s, track, place, start, |all| {
                    edit(&mut self.now.session, all, &mut focus)
                });
                if result.is_ok() {
                    self.now.session = s;
                }
                result
            }
            Target::Strip(strip) => {
                let mut all = start;
                edit(&mut self.now.session, &mut all, &mut focus).and_then(|_| {
                    ensure!(all.len() <= MAX_PAGES, "There are too many pages here");
                    let kept = self.now.session.with_pages(strip, |pages| *pages = all);
                    kept.context("This is gone")
                })
            }
            Target::Kind(place) => {
                let mut all = start;
                let mut s = self.now.session.clone();
                base = None;
                edit(&mut s, &mut all, &mut focus)
                    .and_then(|_| self.kind_store(track, place, all))
                    .map(|lost| {
                        if lost > 0 {
                            let lost = arrange::count(lost, "place");
                            done += &format!(
                                "   •   {lost} left empty: only this device has the setting"
                            );
                        }
                    })
            }
        };
        if let Err(e) = result {
            if let Some(base) = base {
                self.now = base;
            }
            return Err(e);
        }
        let page = focus.page;
        focus.page = self.control.focus.page;
        focus.turn(level, page);
        self.control.focus = focus;
        if let Some(base) = base {
            self.commit(base);
        }
        self.status = done;
        Ok(())
    }
    /// Put a parameter on the chosen place.
    pub(in crate::studio) fn remote_put(&mut self, owner: Owner, param: Param) -> Result<()> {
        let target = self.target()?;
        let label = auto::info(&self.now.session, owner, &param)
            .context("This parameter no longer exists")?
            .label();
        let track = self.now.track;
        if let Target::Device(place) | Target::Kind(place) = target {
            let own = owner == owner_of(track, &param);
            let own = own && params(&self.now.session, track, place).contains(&param);
            ensure!(own, FAR);
        }
        self.remote_edit(&format!("Remote control set to {label}"), |s, all, f| {
            let slot = match target {
                Target::Strip(strip) => s.slot_for(strip, owner, &param)?,
                _ => Slot::new(param),
            };
            if all.is_empty() {
                all.push(named(1));
            }
            all[f.page].slots[f.slot % SLOTS] = Some(slot);
            Ok(())
        })
    }
    /// Every setting that the pages on show can hold.
    pub(in crate::studio) fn remote_choices(&self) -> Vec<(Owner, Param)> {
        let (s, track) = (&self.now.session, self.now.track);
        match self.target() {
            Err(_) => vec![],
            Ok(Target::Device(p) | Target::Kind(p)) => {
                let all = params(s, track, p).into_iter();
                all.map(|p| (owner_of(track, &p), p)).collect()
            }
            Ok(Target::Strip(strip)) => {
                let owners = s.strip_owners(strip).into_iter();
                owners
                    .flat_map(|o| auto::list(s, o).into_iter().map(move |p| (o, p)))
                    .collect()
            }
        }
    }
    /// What the place being edited is on.
    pub(in crate::studio) fn view_choice(&self) -> Option<(Owner, Param)> {
        let slot = self.view_page()?.0.slots[self.control.focus.slot % SLOTS].clone()?;
        Some((self.slot_owner(self.view_level(), &slot)?, slot.param))
    }
    /// Give the place being edited the next or previous parameter.
    pub(in crate::studio) fn remote_choose(&mut self, d: i32) -> Result<()> {
        let all = self.remote_choices();
        ensure!(!all.is_empty(), "This device has no parameters");
        let now = self.view_choice();
        let at = now.and_then(|n| all.iter().position(|p| *p == n));
        let step = || {
            Ok(match at {
                Some(i) => around(i, d, all.len()),
                None if d < 0 => all.len() - 1,
                None => 0,
            })
        };
        let row = |i: usize| {
            let (owner, param) = &all[i];
            let info = auto::info(&self.now.session, *owner, param);
            let row = info.map_or(choices::Row::new("No setting"), |i| {
                choices::Row::new(i.name).within(i.group)
            });
            row.id(i as u64)
        };
        let next = choices::choose(at, all.len(), row, step)?;
        let (owner, param) = all[next].clone();
        self.remote_put(owner, param)
    }
    /// The setting with this number among all that the page can hold.
    pub(in crate::studio) fn remote_pick(&mut self, n: usize) -> Result<()> {
        let all = self.remote_choices();
        let (owner, param) = all.get(n).context("This setting is gone")?.clone();
        self.remote_put(owner, param)
    }
    pub(in crate::studio) fn remote_clear(&mut self) -> Result<()> {
        self.remote_edit("Remote control removed", |_, all, f| {
            let page = all.get_mut(f.page).context(NO_PAGES)?;
            let slot = &mut page.slots[f.slot % SLOTS];
            ensure!(slot.is_some(), "This place is empty");
            *slot = None;
            Ok(())
        })
    }
    pub(in crate::studio) fn remote_add(&mut self) -> Result<()> {
        let module = match self.target()? {
            Target::Device(p) | Target::Kind(p) => module_of(p),
            Target::Strip(_) => 0,
        };
        self.remote_edit("Page added", |_, all, f| {
            f.page = (f.page + 1).min(all.len());
            let page = Page {
                module,
                ..named(all.len() + 1)
            };
            all.insert(f.page, page);
            Ok(())
        })
    }
    /// The same page once more, behind this one.
    pub(in crate::studio) fn remote_double(&mut self) -> Result<()> {
        self.remote_edit("Page duplicated", |_, all, f| {
            let mut page = all.get(f.page).context(NO_PAGES)?.clone();
            let taken = |n: &str| all.iter().any(|p| p.name == n);
            page.name = session::folders::copy_name(&page.name, taken);
            f.page += 1;
            all.insert(f.page, page);
            Ok(())
        })
    }
    pub(in crate::studio) fn remote_remove(&mut self) -> Result<()> {
        let last = matches!(self.target()?, Target::Device(_));
        self.remote_edit("Page removed", |_, all, f| {
            ensure!(!all.is_empty(), NO_PAGES);
            ensure!(all.len() > 1 || !last, "Keep at least one page");
            all.remove(f.page);
            f.page = f.page.min(all.len().saturating_sub(1));
            Ok(())
        })
    }
    /// Take the page to another place among those of its level.
    pub(in crate::studio) fn remote_shift(&mut self, d: i32) -> Result<()> {
        self.remote_edit("Page moved", |_, all, f| {
            ensure!(!all.is_empty(), NO_PAGES);
            let to = f.page as i64 + i64::from(d);
            ensure!(
                (0..all.len() as i64).contains(&to),
                "The page is at the end already"
            );
            let page = all.remove(f.page);
            f.page = to as usize;
            all.insert(f.page, page);
            Ok(())
        })
    }
    /// Take what is on a place to the one beside it, and the other way round.
    pub(in crate::studio) fn remote_swap(&mut self, d: i32) -> Result<()> {
        self.remote_edit("Remote control moved", |_, all, f| {
            let page = all.get_mut(f.page).context(NO_PAGES)?;
            let from = f.slot % SLOTS;
            let to = around(from, d, SLOTS);
            page.slots.swap(from, to);
            f.slot = to;
            Ok(())
        })
    }
    /// Back to the pages that are made for the device.
    pub(in crate::studio) fn remote_reset(&mut self) -> Result<()> {
        let (label, any) = match self.target()? {
            Target::Device(p) => {
                let own = own_pages(&self.now.session, self.now.track, p);
                ("Pages follow the device again", !own.is_empty())
            }
            Target::Kind(p) => (
                "The pages for this kind of device are gone",
                self.kind_known(self.now.track, p),
            ),
            Target::Strip(Strip::Project) => (
                "The pages of the project are automatic again",
                !self.now.session.strip_pages(Strip::Project).is_empty(),
            ),
            Target::Strip(strip) => (
                "All pages removed",
                !self.now.session.strip_pages(strip).is_empty(),
            ),
        };
        ensure!(any, "There are no pages of its own to remove");
        self.remote_edit(label, |_, all, f| {
            all.clear();
            f.page = 0;
            Ok(())
        })
    }
    /// The name of the page, or of the place being edited.
    pub(in crate::studio) fn remote_label(&self, slot: bool) -> String {
        let Some((page, ..)) = self.view_page() else {
            return String::new();
        };
        if !slot {
            return page.name;
        }
        let shown = self.remote_on(self.view_level(), &page, self.control.focus.slot % SLOTS);
        shown.map_or(String::new(), |s| s.name)
    }
    pub(in crate::studio) fn remote_rename(&mut self, slot: bool, name: &str) -> Result<()> {
        let name: String = name.trim().chars().take(80).collect();
        self.remote_edit("Renamed", |_, all, f| {
            let page = all.get_mut(f.page).context(NO_PAGES)?;
            if slot {
                let slot = page.slots[f.slot % SLOTS].as_mut();
                slot.context("Choose a parameter first")?.name = name;
            } else {
                page.name = name;
            }
            Ok(())
        })
    }
    /// The words that the page is found by, with commas between them.
    pub(in crate::studio) fn remote_tags(&self) -> String {
        self.view_page()
            .map_or(String::new(), |p| p.0.tags.join(", "))
    }
    pub(in crate::studio) fn remote_tag(&mut self, text: &str) -> Result<()> {
        let tags = tags::parse(text);
        let done = match tags.is_empty() {
            true => "The page has no tags now".to_string(),
            false => format!("Tags of the page: {}", tags.join(", ")),
        };
        self.remote_edit(&done, |_, all, f| {
            all.get_mut(f.page).context(NO_PAGES)?.tags = tags;
            Ok(())
        })
    }

    // ------------------------------------------------------------- by touch

    /// The place that waits for a control.
    pub(in crate::studio) fn remote_catching(&self) -> Option<&Catch> {
        self.control.catch.as_ref()
    }
    /// Let the next control that is clicked, or taken with the keys, go to the
    /// chosen place. The same again calls it off.
    pub(in crate::studio) fn remote_catch(&mut self) -> Result<()> {
        if self.control.catch.take().is_some() {
            self.status = "Nothing waits for a control now".into();
            return Ok(());
        }
        ensure!(!self.live.running, commands::LIVE);
        ensure!(!self.capturing(), commands::TAKING);
        self.target()?;
        let slot = self.control.focus.slot % SLOTS;
        self.control.catch = Some(Catch {
            slot,
            focus: self.control.focus,
            strip: self.remote_strip(),
            track: self.track_here(),
            touched: self.hosted_touched(),
        });
        self.status = format!(
            "Knob {}   •   Click any control on any page, or press {} on it   •   {} calls it off",
            slot + 1,
            self.key_text("remote.take"),
            self.key_text("remote.touch")
        );
        Ok(())
    }
    fn track_here(&self) -> (usize, String) {
        let at = self.now.track;
        let t = self.now.session.tracks.get(at);
        (at, t.map_or(String::new(), |t| t.lane.name.clone()))
    }
    /// A control was clicked. Returns whether a place was waiting for it, so that
    /// the click moves nothing.
    pub(in crate::studio) fn remote_touch(&mut self, action: Action) -> Result<bool> {
        // The knobs of the page itself are what is being filled.
        let own = self.remote_ready() && matches!(action, crate::bridge::Action::Tool(_));
        if self.control.catch.is_none() || own {
            return Ok(false);
        }
        match self.parameter(action) {
            Some((owner, param)) => self.remote_caught(owner, param).map(|_| true),
            None => Ok(false),
        }
    }
    /// See whether a knob was turned in the window of a plug-in.
    pub(in crate::studio) fn remote_listen(&mut self) {
        let Some(c) = &self.control.catch else { return };
        let now = self.hosted_touched();
        if now == c.touched {
            return;
        }
        if let Some((owner, param)) = now {
            if let Err(e) = self.remote_caught(owner, param) {
                self.status = format!("{e:#}");
            }
        }
    }
    fn remote_caught(&mut self, owner: Owner, param: Param) -> Result<()> {
        let Some(c) = &self.control.catch else {
            return Ok(());
        };
        let (slot, mut focus, before) = (c.slot, c.focus, self.control.focus);
        match (focus.level, c.strip) {
            (Level::Project, _) => {}
            // A folder or bus stays the one that was chosen.
            (Level::Strip, strip @ (Strip::Folder(_) | Strip::Bus(_))) => {
                focus.strip = Some((strip, self.now.track, self.arrange.folder));
            }
            _ => ensure!(
                self.track_here() == c.track,
                "These pages are for {}. Click one of its controls, or press {} to stop",
                c.track.1,
                self.key_text("remote.touch")
            ),
        }
        self.control.focus = Focus { slot, ..focus };
        if let Err(e) = self.remote_put(owner, param) {
            // It goes on waiting for one that fits.
            self.control.focus = before;
            return Err(e);
        }
        self.control.catch = None;
        let done = std::mem::take(&mut self.status);
        self.open_control(super::super::pages::Kind::Remote)?;
        self.panel.focus = Some(super::sheet::KNOBS + slot);
        self.status = done;
        Ok(())
    }
    /// Put the control with the keyboard focus on a page: on the place that
    /// waits, or on the next free one of the page of its device, or of the
    /// track or project if the knobs are on those.
    pub(in crate::studio) fn remote_take(&mut self) -> Result<()> {
        let (owner, param) = self
            .focused_parameter()
            .context("Move the focus to a control with a parameter first")?;
        if self.control.catch.is_some() {
            return self.remote_caught(owner, param);
        }
        if matches!(self.view_level(), Level::Device | Level::Kind) {
            ensure!(
                owner == owner_of(self.now.track, &param),
                "Only devices of the selected track have remote controls"
            );
            let l = &self.now.session.tracks[self.now.track].lane;
            let all = places(l);
            let of = |p: &(Place, String)| {
                params(&self.now.session, self.now.track, p.0).contains(&param)
            };
            let device = all.iter().position(of);
            let device = device.context("This control belongs to the track, not to a device")?;
            if device != self.control.focus.device {
                self.control.focus = Focus {
                    device,
                    ..Focus::default()
                };
            }
        }
        let free = self.view_page().and_then(|p| {
            let mut slots = p.0.slots.iter();
            slots.position(Option::is_none)
        });
        self.control.focus.slot = free.unwrap_or(self.control.focus.slot);
        self.remote_put(owner, param)
    }
}
const NO_PAGES: &str = "There are no pages here yet";

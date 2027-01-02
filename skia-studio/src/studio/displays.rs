// SPDX-License-Identifier: GPL-3.0-or-later
//! Display profiles: which windows there are, what each shows and where it is.
//! Seven are built in. What is changed in one is kept with the settings of the
//! program, as are arrangements that were given a name of their own. None of it
//! is part of a project.
use super::{
    notelook::NoteLook,
    windows::{Inset, Show, MOST, PANES},
    *,
};
use crate::audio::curves::Grid;
use std::collections::BTreeMap;

/// How a window shares its room.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Normal,
    /// One panel at a time in the whole window.
    Single,
    /// The same with controls for a finger around it.
    Tablet,
}
/// The part of a display that windows can use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Screen {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Place {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    /// Counted from zero. It only helps where the coordinates do not.
    pub display: usize,
    pub maximised: bool,
    pub full: bool,
}
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Panel {
    pub show: Show,
    #[serde(default)]
    pub page: Option<String>,
    pub share: f32,
    #[serde(default)]
    pub dock: f32,
    #[serde(default)]
    pub layout: layout::Layout,
    /// The browser stands beside it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub browser: bool,
}
/// The help of a window: its topic, and how it stands there.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Reading {
    pub topic: String,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub right: bool,
}
/// The curve window as it was used last in a window: the lines of its grid, and
/// which pictures its list shows. The curve belongs to a project and is not
/// kept here.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Sketch {
    pub across: usize,
    pub up: usize,
    /// The sort of curves, by name. Empty for all.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub sort: String,
}
impl Default for Sketch {
    fn default() -> Self {
        let Grid { across, up } = Grid::default();
        Self {
            across,
            up,
            sort: String::new(),
        }
    }
}
/// The tools in hand in a window: one for each editor. The lanes share that of
/// the arrangement, and the piano roll has two switches for its own.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct InHand {
    pub arrange: super::tools::Tool,
    pub audio: super::tools::Tool,
    pub curve: super::tools::Tool,
    pub notes: super::roll::tools::Tool,
    pub select: bool,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Glass {
    #[serde(default)]
    pub place: Option<Place>,
    #[serde(default)]
    pub pane: usize,
    #[serde(default)]
    pub piano: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub help: Option<Reading>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sketch: Option<Sketch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tools: Option<InHand>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pins: Option<pins::Kept>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look: Option<NoteLook>,
    pub panels: Vec<Panel>,
}
/// What is kept with the settings.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Store {
    /// The one on show. Empty is the first that is built in, and names that
    /// the user gave begin with "=".
    at: String,
    /// With fewer displays than windows, their panels go to the main window.
    pub(super) fold: bool,
    kept: BTreeMap<String, Vec<Glass>>,
    /// Percent of a point in which the sizes are kept, if not one hundred.
    #[serde(skip_serializing_if = "Option::is_none")]
    unit: Option<u16>,
}
impl Store {
    /// Windows are measured in other units than when they were kept: on
    /// another display system, or as the desktop has changed its density.
    pub(super) fn convert(&mut self, unit: f32) {
        let next = (unit * 100.).round().clamp(50., 800.) as u16;
        let old = self.unit.unwrap_or(100).max(1);
        if old == next {
            return;
        }
        let by = |n: &mut u32| {
            *n = (u64::from(*n) * u64::from(next) / u64::from(old)).clamp(100, 32_768) as u32;
        };
        for p in self
            .kept
            .values_mut()
            .flatten()
            .filter_map(|g| g.place.as_mut())
        {
            by(&mut p.w);
            by(&mut p.h);
        }
        self.unit = (next != 100).then_some(next);
    }
    pub fn valid(&self) -> bool {
        let small = |n: i32| (-65_536..=65_536).contains(&n);
        let size = |n: u32| (100..=32_768).contains(&n);
        let place = |p: &Place| small(p.x) && small(p.y) && size(p.w) && size(p.h);
        let panel = |p: &Panel| {
            (0.01..=32_768.).contains(&p.share)
                && (0. ..=8192.).contains(&p.dock)
                && p.layout.valid()
        };
        let glass = |g: &Glass| {
            g.place.as_ref().is_none_or(place)
                && (1..=PANES).contains(&g.panels.len())
                && g.panels.iter().all(panel)
        };
        self.kept
            .values()
            .all(|k| (1..=MOST).contains(&k.len()) && k.iter().all(glass))
    }
}

/// Built-in profiles: how they are kept, their name, and what they are for.
pub(super) const BUILT_IN: [(&str, &str, &str); 7] = [
    (
        "",
        "Single display, large",
        "Arrangement or mixer above a page, in one window",
    ),
    (
        "small",
        "Single display, small",
        "One window with one panel at a time in all of it",
    ),
    (
        "tablet",
        "Tablet",
        "One window with large buttons and keys on the screen",
    ),
    (
        "dual-mixer",
        "Dual display, arranger and mixer",
        "Arrangement with devices, and a window with mixer and launcher",
    ),
    (
        "dual-edit",
        "Dual display, edit",
        "Arrangement, and a window with clip editor and devices",
    ),
    (
        "dual-studio",
        "Dual display, studio",
        "Arrangement with launcher and inspector, and a window with mixer, devices and editor",
    ),
    (
        "triple",
        "Triple display",
        "Arrangement, a window with mixer and launcher, and one with editor and devices",
    ),
];
fn built_in(id: &str) -> Option<Vec<Glass>> {
    use layout::Kind;
    let panel = |show, kind, page: Option<&str>| {
        let mut layout = layout::Layout::default();
        layout.kind = kind;
        if kind == Kind::Mix {
            layout.show_side(false);
        }
        Panel {
            show,
            page: page.map(String::from),
            share: 1.,
            dock: 0.,
            layout,
            browser: false,
        }
    };
    let both = |page| panel(Show::Both, Kind::Arrange, Some(page));
    let alone = || panel(Show::Upper, Kind::Arrange, None);
    let mixer = || panel(Show::Upper, Kind::Mix, None);
    let page = |page| panel(Show::Lower, Kind::Arrange, Some(page));
    let all = match id {
        "" => vec![vec![both("devices")]],
        "small" | "tablet" => vec![vec![alone()]],
        "dual-mixer" => vec![vec![both("devices")], vec![mixer(), page("grid")]],
        "dual-edit" => vec![vec![alone()], vec![page("notes"), page("devices")]],
        "dual-studio" => vec![
            vec![both("grid")],
            vec![mixer(), page("devices"), page("notes")],
        ],
        "triple" => vec![
            vec![alone()],
            vec![mixer(), page("grid")],
            vec![page("notes"), page("devices")],
        ],
        _ => return None,
    };
    let glass = |panels| Glass {
        place: None,
        pane: 0,
        piano: false,
        help: None,
        sketch: None,
        tools: None,
        pins: None,
        look: None,
        panels,
    };
    Some(all.into_iter().map(glass).collect())
}
fn mode_of(id: &str) -> Mode {
    match id {
        "small" => Mode::Single,
        "tablet" => Mode::Tablet,
        _ => Mode::Normal,
    }
}
fn title(id: &str) -> String {
    let known = BUILT_IN.iter().find(|b| b.0 == id);
    match known {
        Some(b) => say(b.1).into(),
        None if id == "=" => say("Own arrangement").into(),
        None => id.trim_start_matches('=').into(),
    }
}
/// How a page is kept. Some are shown in place of a usual one.
pub(super) fn page_name(tab: Tab, inset: Inset) -> String {
    if let Some(name) = inset.name() {
        return name.to_lowercase();
    }
    match tab {
        Tab::Devices => "devices".into(),
        Tab::Mixer => "mixer".into(),
        Tab::Notes => "notes".into(),
        Tab::Tools(n) => PAGES.get(n).map_or("devices".into(), |p| p.to_lowercase()),
    }
}
/// A page of a later version is left out.
pub(super) fn page_of(name: &str) -> Option<(Tab, Inset)> {
    let name = older::page(name);
    let named = |i: &Inset| i.name().is_some_and(|n| n.to_lowercase() == name);
    if let Some(inset) = Inset::all().find(named) {
        return Some((inset.tab()?, inset));
    }
    let tab = match name {
        "devices" => Tab::Devices,
        "mixer" => Tab::Mixer,
        "notes" => Tab::Notes,
        _ => Tab::Tools(PAGES.iter().position(|p| p.to_lowercase() == name)?),
    };
    Some((tab, Inset::None))
}

/// The same place where there is a display for it, or the nearest that is
/// fully on one.
pub fn fit(p: Place, screens: &[Screen]) -> Place {
    let shared = |s: &Screen| {
        let along = |a: i32, n: u32, b: i32, m: u32| {
            ((a + n as i32).min(b + m as i32) - a.max(b)).max(0) as i64
        };
        along(p.x, p.w, s.x, s.w) * along(p.y, p.h, s.y, s.h)
    };
    let best = screens.iter().enumerate().max_by_key(|(k, s)| {
        // Of several that are as good, the one it was on, or the first.
        (shared(s), *k == p.display, std::cmp::Reverse(*k))
    });
    let Some((display, s)) = best else { return p };
    let (w, h) = (p.w.min(s.w), p.h.min(s.h));
    let into = |at: i32, n: u32, from: i32, all: u32| at.clamp(from, from + all as i32 - n as i32);
    Place {
        x: into(p.x, w, s.x, s.w),
        y: into(p.y, h, s.y, s.h),
        w,
        h,
        display,
        ..p
    }
}

/// Lists of the windows and their profiles, by the id of the action.
pub(super) const WINDOWS: [&str; 18] = [
    "window.send",
    "window.send-2",
    "window.send-3",
    "window.bring",
    "window.swap",
    "window.next",
    "window.close",
    "window.open-2",
    "window.open-3",
    "window.full",
    "display.choose",
    "display.save",
    "display.rename",
    "display.delete",
    "display.reset",
    "view.arrange",
    "view.mix",
    "view.edit",
];

impl Studio {
    /// Ids of every profile, those with a name of their own last.
    fn profiles(&self) -> Vec<String> {
        let own = self.prefs.set.windows.kept.keys();
        let own = own.filter(|k| k.len() > 1 && k.starts_with('='));
        let mut all: Vec<String> = BUILT_IN.iter().map(|b| b.0.into()).collect();
        all.extend(own.cloned());
        all
    }
    pub(super) fn profile_name(&self) -> String {
        title(&self.windows.name)
    }
    /// Begin with the windows of the last time, on the displays there are.
    pub fn windows_start(&mut self, screens: Vec<Screen>) {
        self.windows.screens = screens;
        let id = self.prefs.set.windows.at.clone();
        // The windows bring their pages along, and the program starts with this.
        let start = self.start_shown();
        if built_in(&id).is_some() || self.prefs.set.windows.kept.contains_key(&id) {
            self.windows_show(&id);
            if start && !self.start_shown() {
                self.start_first();
            }
        }
    }
    /// Displays came or went. Nothing may stay out of sight.
    pub fn windows_screens(&mut self, screens: Vec<Screen>) {
        if self.windows.screens == screens {
            return;
        }
        let before = self.windows.screens.len();
        self.windows.screens = screens;
        let now = self.windows.screens.len();
        let fold = self.prefs.set.windows.fold;
        if fold && now < before && self.window_count() > now.max(1) {
            // As they were is what comes back with the display.
            self.windows_keep();
        }
        let id = self.windows.name.clone();
        if fold && now != before && (self.windows.folded || self.window_count() > now.max(1)) {
            return self.windows_show(&id);
        }
        self.windows_pull();
    }
    fn windows_show(&mut self, id: &str) {
        let kept = self.prefs.set.windows.kept.get(id).cloned();
        let new = kept.is_none();
        let Some(all) = kept.or_else(|| built_in(id)) else {
            return;
        };
        let room = match self.prefs.set.windows.fold {
            true => self.windows.screens.len().max(1),
            false => MOST,
        };
        self.windows_build(mode_of(id), &all, room, new);
        self.windows.name = id.into();
        self.windows.folded = all.len() > room;
    }
    /// Show the windows of a profile.
    pub fn windows_use(&mut self, id: &str) -> Result<()> {
        ensure!(self.drag.is_none(), "Let go of what is dragged first");
        self.release()?;
        self.browser_make_way()?;
        self.windows_keep();
        self.windows_show(id);
        let at = self.windows.name.clone();
        self.prefer(|s| s.windows.at = at);
        self.status = match self.windows.folded {
            true => said!("{profile_name}   •   Folded into fewer windows", profile_name = self.profile_name()),
            false => self.profile_name().into(),
        };
        Ok(())
    }
    pub(super) fn profile_step(&mut self, d: i32) -> Result<()> {
        let all = self.profiles();
        let n = all.len() as i32;
        let at = all.iter().position(|id| *id == self.windows.name);
        let next = match at {
            Some(k) => (k as i32 + d.signum()).rem_euclid(n),
            None if d > 0 => 0,
            None => n - 1,
        };
        self.windows_use(&all[next as usize].clone())
    }
    /// What this arrangement of windows is called after a panel went elsewhere.
    /// One window that became several is not what its profile promises.
    pub(super) fn own_name(&self) -> String {
        let now = &self.windows.name;
        let same = built_in(now).is_some_and(|b| b.len() > 1 && b.len() == self.window_count());
        let given = now.len() > 1 && now.starts_with('=');
        if same || given {
            now.clone()
        } else {
            "=".into()
        }
    }
    /// Remember the windows as they are.
    pub(super) fn windows_keep(&mut self) {
        self.windows.kept = Some(Instant::now());
        if self.windows.folded {
            return;
        }
        let id = self.windows.name.clone();
        let first = built_in(&id);
        let mut all = self.windows_plan();
        if let Some(mut b) = first.clone().filter(|b| b.len() == 1) {
            // Of one window its place, whether it has the browser and the help,
            // and its own commands. What else it shows is the project's.
            let now = all.swap_remove(0);
            (b[0].place, b[0].help, b[0].pins) = (now.place, now.help, now.pins);
            b[0].panels[0].browser = now.panels.iter().any(|p| p.browser);
            all = b;
        }
        let same = first.is_some_and(|b| b == all);
        self.prefer(|s| {
            s.windows.at.clone_from(&id);
            match same {
                true => {
                    s.windows.kept.remove(&id);
                }
                false => {
                    s.windows.kept.insert(id, all);
                }
            }
        });
    }
    /// The same now and then, for sizes that were changed.
    pub(super) fn windows_keep_soon(&mut self) {
        let old = |t: Instant| t.elapsed().as_secs() >= 2;
        let due = *self.windows.kept.get_or_insert_with(Instant::now);
        if old(due) && self.drag.is_none() {
            self.windows_keep();
        }
    }
    /// Where window `n` goes while nobody has said: on a display of its own,
    /// or a little beside the others.
    pub(super) fn place_for(&self, n: usize) -> Place {
        let all = &self.windows.screens;
        let plain = Screen {
            x: 0,
            y: 0,
            w: 1440,
            h: 900,
        };
        if let Some(s) = all.get(n).filter(|_| all.len() > 1) {
            return Place {
                x: s.x,
                y: s.y,
                w: s.w,
                h: s.h,
                display: n,
                maximised: true,
                full: false,
            };
        }
        let s = all.first().copied().unwrap_or(plain);
        let unit = self.display_unit();
        let by = |n: u32| (n as f32 * unit) as u32;
        let (w, h) = (
            (s.w * 9 / 10).clamp(by(860), by(1440)),
            (s.h * 9 / 10).clamp(by(560), by(900)),
        );
        let place = Place {
            x: s.x + (s.w as i32 - w as i32) / 2 + 48 * n as i32,
            y: s.y + (s.h as i32 - h as i32) / 2 + 36 * n as i32,
            w,
            h,
            ..Place::default()
        };
        fit(place, all)
    }
    /// Bring every window back onto a display.
    fn windows_pull(&mut self) {
        let screens = self.windows.screens.clone();
        self.windows_each(|w| {
            let to = w.place.map(|p| fit(p, &screens));
            if to != w.place {
                w.want(to);
            }
        });
    }
    pub fn profile_save(&mut self) -> Result<()> {
        let old = self.windows.name.strip_prefix('=').unwrap_or_default();
        let old = old.to_string();
        self.enter(
            entry::What::Displays(false),
            "Save the windows as",
            old,
            "Name of this arrangement of windows",
        );
        Ok(())
    }
    pub fn profile_rename(&mut self) -> Result<()> {
        let old = self.own_profile()?;
        self.enter(
            entry::What::Displays(true),
            "Rename the arrangement",
            old,
            "New name of this arrangement of windows",
        );
        Ok(())
    }
    /// Name of the arrangement on show, if the user gave it.
    fn own_profile(&self) -> Result<String> {
        let own = self.windows.name.strip_prefix('=');
        let own = own.filter(|n| !n.is_empty());
        Ok(own.context("Save the windows under a name first")?.into())
    }
    pub(super) fn profile_refusal(&self) -> Option<&'static str> {
        let own = self.own_profile().is_err();
        own.then_some("Save the windows under a name first")
    }
    pub(super) fn profile_named(&mut self, again: bool, text: &str) -> Result<()> {
        ensure!(!text.is_empty(), "Type a name first");
        let id = format!("={text}");
        let known = self.prefs.set.windows.kept.contains_key(&id);
        let built = BUILT_IN.iter().any(|b| b.1.eq_ignore_ascii_case(text));
        ensure!(
            !built && (!known || id == self.windows.name),
            "There is an arrangement of this name already"
        );
        ensure!(
            known || self.prefs.set.windows.kept.len() < 60,
            "Delete an arrangement first"
        );
        let old = replace_name(&mut self.windows.name, id);
        self.windows.folded = false;
        if again || old == "=" {
            self.prefer(|s| {
                s.windows.kept.remove(&old);
            });
        }
        self.windows_keep();
        self.status = said!("Windows are kept as {text}", text = own(text));
        Ok(())
    }
    pub fn profile_delete(&mut self) -> Result<()> {
        let name = self.own_profile()?;
        self.windows_use("")?;
        self.prefer(|s| {
            s.windows.kept.remove(&format!("={name}"));
        });
        self.status = said!("{name} deleted   •   {profile_name}", name, profile_name = self.profile_name());
        Ok(())
    }
    /// Put a built-in profile back to how it came.
    pub fn profile_reset(&mut self) -> Result<()> {
        let id = self.windows.name.clone();
        ensure!(
            built_in(&id).is_some(),
            "Only built-in profiles can be put back"
        );
        self.release()?;
        self.prefer(|s| {
            s.windows.kept.remove(&id);
        });
        self.windows_show(&id);
        self.windows_keep();
        self.status = said!("{profile_name} is as it came", profile_name = self.profile_name());
        Ok(())
    }
    pub(super) fn profile_reset_refusal(&self) -> Option<&'static str> {
        let own = built_in(&self.windows.name).is_none();
        own.then_some("Only built-in profiles can be put back")
    }

    // --------------------------------------------------- lists and settings

    pub(super) fn window_entries(&self, scope: lists::Scope) -> Vec<palette::Entry> {
        let pick = |n| palette::Pick::Listed(scope, n);
        if scope == lists::Scope::Panels {
            let line = |(n, id): (usize, &&'static str)| {
                let i = commands::index(id);
                let c = &commands::registry().list[i];
                palette::Entry {
                    name: c.name.to_string(),
                    category: say(c.category).into(),
                    about: c.about.to_string(),
                    keys: self.key_text(id),
                    why: self.blocked_in(i, &self.layers_below()),
                    pick: pick(n),
                }
            };
            return WINDOWS.iter().enumerate().map(line).collect();
        }
        let line = |(n, id): (usize, String)| {
            let known = BUILT_IN.iter().find(|b| b.0 == id);
            let on = id == self.windows.name;
            palette::Entry {
                name: title(&id),
                category: say(if known.is_some() { "Profile" } else { "Own" }).into(),
                about: match (on, known) {
                    (true, _) => say("On show now").into(),
                    (_, Some(b)) => say(b.2).into(),
                    _ => say("Windows that you arranged").into(),
                },
                keys: String::new(),
                why: None,
                pick: pick(n),
            }
        };
        self.profiles().into_iter().enumerate().map(line).collect()
    }
    pub(super) fn window_entry_start(&self) -> usize {
        let all = self.profiles();
        all.iter()
            .position(|id| *id == self.windows.name)
            .unwrap_or(0)
    }
    pub(super) fn window_entry_run(&mut self, scope: lists::Scope, n: usize) -> Result<()> {
        if scope == lists::Scope::Panels {
            let id = WINDOWS.get(n).context("This is no longer available")?;
            return self.perform(commands::index(id));
        }
        let all = self.profiles();
        let id = all.get(n).context("This is no longer available")?.clone();
        self.windows_use(&id)
    }
    pub(super) fn display_tools(&self) -> [crate::bridge::Tool; 2] {
        [
            tool(
                "Displays",
                "Profile",
                // The heading says what they are about.
                self.profile_name().replacen(" display", "", 1),
                !self.windows.name.is_empty(),
            ),
            tool("Displays", "Display system", own(self.display_text()), false),
        ]
    }
    pub(super) fn display_fold(&mut self) {
        self.prefer(|s| s.windows.fold = !s.windows.fold);
        let (fold, n) = (self.prefs.set.windows.fold, self.windows.screens.len());
        if self.windows.folded || fold && self.window_count() > n.max(1) {
            self.windows_keep();
            let id = self.windows.name.clone();
            self.windows_show(&id);
        }
    }
}
fn replace_name(at: &mut String, to: String) -> String {
    std::mem::replace(at, to)
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! The page about the display system: which one is in use and why, each display
//! and window with its scale, what works here and what does not, and the
//! choices about it. What the pointer and the wheel do differently on some
//! systems is decided here as well.
use super::{settings::turn, *};
use crate::{
    bridge::Tool,
    display::{
        choose::{Outcome, System, Wish},
        wayland, Drawn, Known, Seen, State, Trait,
    },
};

/// Rows for displays and for windows.
const LIST: usize = 6;
const CHOICE: &str = "Display system";
const MANNERS: &str = "Behaviour";
const SCREENS: &str = "Each display";
const WINDOWS: &str = "Each window";
const WORKS: &str = "Works here";
const LIMITS: &str = "Limited here";

/// Whether the pointer stays in place while a knob is turned.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Pointer {
    /// On Wayland, where it could not be put back otherwise.
    #[default]
    Auto,
    Held,
    Free,
}
impl Pointer {
    const ALL: [Self; 3] = [Self::Auto, Self::Held, Self::Free];
    fn name(self) -> &'static str {
        match self {
            Self::Auto => "Automatic",
            Self::Held => "Stays in place",
            Self::Free => "Moves along",
        }
    }
}
/// What is known about the display system, and whether its page is on show.
#[derive(Default)]
pub struct Sight {
    pub known: Known,
    pub open: bool,
}

/// A display as SDL sees it: its name, its place, its size and its units for
/// one point.
pub type Surveyed = (String, (i32, i32), (u32, u32), f32);
/// Whether the displays are others than those that were last asked about.
fn outdated(known: &Known, seen: &[Surveyed]) -> bool {
    let sizes = known.displays.iter().zip(seen).any(|(a, b)| {
        let wide = b.2 .0 as f32 * a.scale - a.pixels.0 as f32;
        wide.abs() > 2. * a.scale
    });
    // Resolution and scale may change so that the size in points stays.
    let scales = known.windows.values().any(|w| {
        let there = known.displays.get(w.display);
        there.is_some_and(|d| (d.scale - w.dense).abs() > 0.01)
    });
    !known.displays.is_empty() && (known.displays.len() != seen.len() || sizes || scales)
}
/// A size as a number of percent.
fn percent(scale: f32) -> String {
    told!("{scale:.0}%", scale = scale * 100.)
}

impl Studio {
    fn known(&self) -> &Known {
        &self.prefs.display.known
    }
    pub fn display_wish(&self) -> Wish {
        self.prefs.set.display
    }
    /// The first window is about to open on this system.
    pub fn display_known(&mut self, known: &Known, wayland: bool) {
        let system = match wayland {
            true => System::Wayland,
            false => System::X11,
        };
        self.prefs.display.known = Known {
            open: true,
            outcome: Outcome {
                system,
                ..Outcome::default()
            },
            ..known.clone()
        };
    }
    /// It is open. Whoever asked for another one is told.
    pub fn display_opened(&mut self, outcome: Outcome) {
        if let Some((system, _)) = outcome.failed.first() {
            self.status = said!(
                "{system} did not open a window, so {system2} is used. Settings, Display system says why",
                system = own(system.name()),
                system2 = own(outcome.system.name())
            );
        }
        self.prefs.display.known.outcome = outcome;
    }
    /// The displays as SDL sees them now.
    pub fn display_survey(&mut self, seen: Vec<Surveyed>, stated: bool) {
        let known = &mut self.prefs.display.known;
        if known.wayland() {
            // SDL does not tell the scale of a display. The compositor does.
            if outdated(known, &seen) {
                if let Ok(found) = wayland::look() {
                    known.found = found;
                }
            }
        }
        let largest = seen.iter().fold(1f32, |n, s| n.max(s.3));
        known.source = match stated {
            true => "By the desktop",
            false if largest > 1. => "By its size",
            false => "",
        };
        let outputs = &known.found.outputs;
        let of = |(k, (name, at, size, unit)): (usize, Surveyed)| {
            let there = outputs.iter().find(|o| o.at == at).or(outputs.get(k));
            match there.filter(|_| known.outcome.system == System::Wayland) {
                Some(o) => Seen {
                    name: [&o.name, &name]
                        .into_iter()
                        .find(|n| !n.is_empty())
                        .cloned()
                        .unwrap_or_default(),
                    pixels: o.pixels,
                    scale: o.scale(),
                },
                None => Seen {
                    name,
                    pixels: (size.0 as i32, size.1 as i32),
                    scale: unit,
                },
            }
        };
        let displays = seen.into_iter().enumerate().map(of).collect();
        known.displays = displays;
        let unit = self.display_unit();
        self.prefs.set.windows.convert(unit);
    }
    /// How a window is drawn now.
    pub fn window_drawn(&mut self, id: u32, (display, dense, scale): (usize, f32, f32)) {
        let now = Drawn {
            display,
            dense,
            scale,
        };
        let windows = &mut self.prefs.display.known.windows;
        if windows.insert(id, now) != Some(now) {
            let there = self.window_ids();
            let windows = &mut self.prefs.display.known.windows;
            windows.retain(|id, _| there.contains(id));
        }
    }
    /// Units in which windows are measured, for one point.
    pub(super) fn display_unit(&self) -> f32 {
        let known = self.known();
        match known.displays.first() {
            Some(d) if !known.wayland() => d.scale,
            _ => 1.,
        }
    }
    /// The same units for one of the interface in a window.
    pub(super) fn units_of(&self, id: u32) -> Option<f32> {
        self.known().windows.get(&id).map(|w| w.scale)
    }
    /// Whether it is known where the windows are.
    pub(super) fn display_positions(&self) -> bool {
        self.known().positions()
    }
    /// The program is on Wayland, and windows of plug-ins may not be.
    pub(super) fn plugin_beside_x(&self) -> bool {
        self.known().wayland()
    }
    /// What the panel of a plug-in says if its window cannot be shown. Those
    /// in the CLAP format may have one for Wayland, which only they know.
    pub(super) fn plugin_window_refusal(&self, file: &Path) -> Option<&'static str> {
        let needs = file.extension().is_some_and(|e| e == "vst3");
        (needs && self.known().lacks_x()).then_some("Needs XWayland")
    }
    pub fn takes_desktop_keys(&self) -> bool {
        self.prefs.set.desktop_keys
    }
    pub fn holds_pointer(&self) -> bool {
        let able = !self.known().wayland() || self.known().found.holds_pointer();
        match self.prefs.set.pointer {
            Pointer::Auto => able && self.known().wayland(),
            Pointer::Held => able,
            Pointer::Free => false,
        }
    }
    /// Something is held that goes by how far the pointer moves and not by
    /// where it is, such as a knob. Faders and whatever is dragged somewhere
    /// are not.
    pub fn turning(&self) -> bool {
        let own = self.drag.as_ref().is_some_and(|d| {
            matches!(
                d.hit.action,
                Pan(_) | Amount(_) | Feedback(_) | Mix(_) | Action::Tempo(pace::Part::Speed)
            )
        });
        own || self.mixer.turns()
            || self.sway.turns()
            || self.nest.turns()
            || self.inspector.turns()
            || self.patch.turns()
            || self.events.turns()
    }
    /// Whether the wheel moves what is under the pointer smoothly. Lists and
    /// values go by whole steps.
    pub fn wheel_smooth(&mut self, id: u32, at: (f32, f32)) -> bool {
        self.window_look(id, at, |a, x, y| {
            if a.overlay() {
                return false;
            }
            let zooms = !a.midi.roll.mods.alt;
            match a.hit(x, y).map(|h| h.action) {
                Some(Action::Help(help::Part::Row(_))) => false,
                Some(Action::Help(_)) => true,
                Some(Roll(p)) => !matches!(p, roll::Part::Do(_)),
                Some(Wave(p)) => !matches!(p, clip::Part::Do(_) | clip::Part::Knob(_)),
                Some(Action::Event(events::Part::Do(_) | events::Part::Knob(_))) => false,
                Some(Action::Event(events::Part::Clip(..))) => zooms,
                Some(Action::Event(_)) => true,
                Some(Action::Patch(p)) => p == patch::Part::Canvas,
                Some(Clip(..) | Left(..) | Right(..) | FadeIn(..) | FadeOut(..) | Seek) => zooms,
                Some(Action::Arrange(p)) => {
                    let lane = matches!(p, arrange::Part::Strand(strands::Part::Graph(_)));
                    zooms && (lane || matches!(p, arrange::Part::Field | arrange::Part::Time))
                }
                _ => false,
            }
        })
    }
    /// Words from the middle button go where the letters go.
    pub fn type_words(&mut self, words: &str) -> Result<()> {
        let lines = self.commenting() && !self.overlay();
        let fits = |c: &char| !c.is_control() || lines && *c == '\n';
        let words: String = words.chars().filter(fits).take(4000).collect();
        match words.is_empty() {
            true => Ok(()),
            false => self.type_text(&words),
        }
    }
    /// Words that are marked in the comment being written.
    pub fn marked_words(&self) -> Option<String> {
        let w = self.desk.comment.as_ref()?;
        let (from, to) = w.selection();
        w.text
            .get(from..to)
            .filter(|t| !t.is_empty())
            .map(String::from)
    }

    // -------------------------------------------------------------- the page

    pub fn open_display(&mut self) -> Result<()> {
        self.action(Action::Tab(Tab::Tools(0)))?;
        self.prefs.display.open = true;
        self.status = say("Display system   •   Click a line to read all of it").into();
        Ok(())
    }
    /// The display system, for the settings page.
    pub(super) fn display_text(&self) -> &str {
        self.known().outcome.system.name()
    }
    fn why(&self) -> String {
        let known = self.known();
        match (known.open, known.outcome.why.as_str()) {
            (false, _) => say("No window is open").into(),
            (true, "") => "–".into(),
            (true, why) => why[..1].to_uppercase() + &why[1..],
        }
    }
    /// The windows and how they are drawn, with what they are called.
    fn drawn(&self) -> Vec<(String, Drawn)> {
        let known = self.known();
        let main = |k: usize, id: &u32| match (k, self.window_count()) {
            (0, 1) => say("This window").to_string(),
            _ => self.window_name(*id),
        };
        let all = known.windows.iter().enumerate();
        all.map(|(k, (id, w))| (main(k, id), *w)).collect()
    }
    pub(super) fn display_page(&self) -> Vec<Tool> {
        let (known, s) = (self.known(), &self.prefs.set);
        let (a, b, c) = known.sdl;
        let sdl = match known.sdl {
            (0, 0, 0) => "–".into(),
            _ => format!("{a}.{b}.{c}"),
        };
        let scale = |n: f32, per: f32| n / per.max(0.01);
        let mut all = vec![
            tool(CHOICE, "Use", s.display.name(), s.display != Wish::Auto),
            tool(CHOICE, "In use", own(known.outcome.system.name()), false),
            tool(CHOICE, "Why", self.why(), false),
            tool(CHOICE, "SDL library", sdl, false),
            tool(
                CHOICE,
                "Back to settings",
                self.key_text("go.settings"),
                false,
            ),
            tool(MANNERS, "Interface scale", self.scale_text(), s.scale != 0),
            tool(
                MANNERS,
                "Pointer on knobs",
                s.pointer.name(),
                s.pointer != Pointer::Auto,
            ),
            tool(
                MANNERS,
                "Desktop shortcuts",
                if s.desktop_keys {
                    "Taken"
                } else {
                    "Left alone"
                },
                s.desktop_keys,
            ),
            tool(
                MANNERS,
                "Plug-in windows",
                if s.plugins_above {
                    "Above"
                } else {
                    "Like others"
                },
                s.plugins_above,
            ),
            tool(
                MANNERS,
                "Fewer displays",
                if s.windows.fold { "Fold in" } else { "Keep" },
                s.windows.fold,
            ),
        ];
        for (k, d) in known.displays.iter().take(LIST).enumerate() {
            let label = format!("{} {}", k + 1, d.name).trim().to_string();
            let value = told!("{pixels}×{pixels2} • {percent}", pixels = d.pixels.0, pixels2 = d.pixels.1, percent = percent(d.scale));
            all.push(tool(SCREENS, label, value, false));
        }
        for (name, w) in self.drawn().iter().take(LIST) {
            let part = scale(w.scale * w.dense, self.units_for(w));
            let mut value = percent(part);
            if known.displays.len() > 1 {
                value += &told!(" • no. {display}", display = w.display + 1);
            }
            all.push(tool(WINDOWS, name.clone(), value, false));
        }
        for (group, works) in [(WORKS, true), (LIMITS, false)] {
            let traits = known.traits();
            for t in traits.iter().filter(|t| (t.2 == State::Works) == works) {
                all.push(tool(group, t.0, t.1, false));
            }
        }
        all
    }
    /// Units of SDL for one point in this window.
    fn units_for(&self, w: &Drawn) -> f32 {
        match self.known().wayland() {
            true => 1.,
            false => w.dense,
        }
    }
    pub(super) fn display_tool(&mut self, k: usize, d: i32) -> Result<()> {
        let what = self.panel.tools.get(k).map(|t| (t.group, t.label.clone()));
        let (group, label) = what.context("Control changed")?;
        let first = self.panel.tools.iter().position(|t| t.group == group);
        let row = k - first.unwrap_or(k);
        match (group, &*label) {
            (CHOICE, "Use") => {
                self.prefer(|s| s.display = turn(&Wish::ALL, s.display, d));
                let next = match self.prefs.set.display {
                    Wish::Auto => "The display system follows the session",
                    Wish::Wayland => "Wayland, or X11 if that fails,",
                    Wish::X11 => "X11, or Wayland if that fails,",
                };
                let over = std::env::var(crate::display::choose::OVERRIDE).is_ok();
                self.status = match over {
                    true => said!("{next} from the next start without TRACKCRAFT_DISPLAY on", next),
                    false => said!("{next} from the next start on", next),
                };
                return Ok(());
            }
            (CHOICE, "Back to settings") => return self.open_settings(),
            (CHOICE, "SDL library") => {
                self.status = say("SDL opens the windows. From 2.26 on it is used with Wayland").into();
                return Ok(());
            }
            (CHOICE, _) => {
                let o = &self.known().outcome;
                let said: Said = match o.failed.first() {
                    Some((s, e)) => {
                        said!("{system} is in use: {what} said \"{e}\"", system = own(o.system.name()), what = own(s.name()), e = own(e))
                    }
                    None if o.why.is_empty() => said!("{system} is in use", system = own(o.system.name())),
                    None => said!("{system} is in use, because {why}", system = own(o.system.name()), why = o.why),
                };
                self.status = said;
                return Ok(());
            }
            (MANNERS, "Interface scale") => return self.scale_turn(d),
            (MANNERS, "Pointer on knobs") => {
                self.prefer(|s| s.pointer = turn(&Pointer::ALL, s.pointer, d))
            }
            (MANNERS, "Desktop shortcuts") => self.prefer(|s| s.desktop_keys = !s.desktop_keys),
            (MANNERS, "Plug-in windows") => self.prefer(|s| s.plugins_above = !s.plugins_above),
            (MANNERS, "Fewer displays") => {
                self.display_fold();
                return Ok(());
            }
            (SCREENS, _) => {
                let d = self.known().displays.get(row).context("Control changed")?;
                self.status = said!(
                    "{label}   •   {pixels} × {pixels2} pixels, {scale:.2} of them for one point",
                    label,
                    pixels = d.pixels.0,
                    pixels2 = d.pixels.1,
                    scale = d.scale
                );
                return Ok(());
            }
            (WINDOWS, _) => {
                let all = self.drawn();
                let w = &all.get(row).context("Control changed")?.1;
                self.status = said!(
                    "{label}   •   {percent} of the display times {percent2} of the interface scale",
                    label,
                    percent = percent(w.dense),
                    percent2 = percent(w.scale / self.units_for(w).max(0.01))
                );
                return Ok(());
            }
            (_, name) => {
                let all = self.known().traits();
                let Trait(_, _, _, text) = all
                    .iter()
                    .find(|t| t.0 == name)
                    .context("Control changed")?;
                self.status = (*text).into();
                return Ok(());
            }
        }
        if let Some(t) = self.display_page().into_iter().nth(k) {
            self.status = said!("{label}   •   {value}", label = t.label, value = t.value);
        }
        Ok(())
    }
}
#[cfg(test)]
#[path = "display_page_tests.rs"]
pub mod tests;

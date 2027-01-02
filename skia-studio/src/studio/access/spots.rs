// SPDX-License-Identifier: GPL-3.0-or-later
//! Spots that are no controls by themselves: pictures, grounds, bars and
//! handles. A picture is the list of what it shows, a handle belongs to the
//! thing that it moves, and what divides a window has a size.
use super::{
    names::{room, Card, Room},
    tree::Role,
    *,
};
use crate::bridge::Spot as Over;

/// Commands that do what dragging a spot does, one step up and one down.
fn pair(a: Action) -> Option<[&'static str; 2]> {
    Some(match a {
        Resize | Action::Window(windows::Part::Divider(_)) => ["view.dock-taller", "view.dock-shorter"],
        Inspect(inspector::Part::Edge) => ["view.side-wider", "view.side-narrower"],
        Action::Hand(tools::Part::Strip) => ["view.right", "view.left"],
        Action::Help(help::Part::Edge) => ["panel.wider", "panel.narrower"],
        _ => return None,
    })
}
/// A width as it is said.
fn points(wide: f32) -> String {
    told!("{number:.0} points", number = wide)
}

impl Studio {
    /// The thing that a spot shows or belongs to, by the key of its node, and
    /// whether it lies where the spot does.
    pub(super) fn pictured(&self, a: Action) -> Option<(String, bool)> {
        let at = |key: &str| Some((key.to_string(), true));
        let of = |key: &str| Some((key.to_string(), false));
        let lane = |n: u16| {
            let p = &self.arrange.strands.seen.get(usize::from(n))?.place;
            Some(format!("lane points {:?} {:?}", p.owner, p.param))
        };
        let over = || self.tell_place(Over::Panel);
        match a {
            // The fields of pages, as far as they show a list or hold things.
            Action::Arrange(part) => match part {
                arrange::Part::Field => of("tracks"),
                arrange::Part::Edge(_) => of("marked time"),
                arrange::Part::Height(n) | arrange::Part::Fold(n) => {
                    Some((self.row_mark(n)?, false))
                }
                arrange::Part::Strand(strands::Part::Graph(n)) => Some((lane(n)?, true)),
                arrange::Part::Strand(strands::Part::Edge(n)) => Some((lane(n)?, false)),
                arrange::Part::Strand(strands::Part::Bar(o)) => Some((format!("lanes {o:?}"), false)),
                arrange::Part::Strand(strands::Part::List) => at("lane choice"),
                arrange::Part::Strand(strands::Part::Pick(n)) => Some((format!("setting {n}"), true)),
                _ => None,
            },
            Left(i, j) | Right(i, j) | FadeIn(i, j) | FadeOut(i, j) => {
                Some((format!("clip {i} {j}"), false))
            }
            Curve => match self.curve_page().chooser.is_some() {
                true => at("curve choice"),
                false if self.curve_page().name.is_empty() => at("graph"),
                false => at("curve points"),
            },
            Action::Curves(part) => match part {
                curves::Part::Canvas => at("board points"),
                curves::Part::Panel => at("board"),
                curves::Part::Back => of("board"),
                _ => None,
            },
            Action::Tables(part) => match part {
                tables::Part::Wave => at("bench wave"),
                tables::Part::Level => at("bench level"),
                tables::Part::Phase => at("bench phase"),
                tables::Part::Strip => at("bench cycles"),
                tables::Part::Panel => at("bench"),
                tables::Part::Back => of("bench"),
                _ => None,
            },
            Action::Library(part) => match part {
                browser::Part::Panel => at("browser"),
                browser::Part::Backdrop => of("browser"),
                browser::Part::Bar if self.desk.board.is_some() => of("board shapes"),
                browser::Part::Bar if self.desk.bench.is_some() => of("bench tables"),
                browser::Part::Bar => of("browser"),
                _ => None,
            },
            Action::Help(part) => match part {
                help::Part::Panel if self.desk.help.manual.is_some() => at("manual"),
                help::Part::Panel => at("help"),
                help::Part::Shade => of("manual"),
                help::Part::Card => at("tour"),
                _ => None,
            },
            Overlay(Over::Backdrop) => Some((over()?, false)),
            Overlay(Over::Shelf) => at("shortcut kinds"),
            Action::Start(start::Part::Panel) | Action::Stock(templates::Part::Panel) => {
                Some((self.page_room().key, true))
            }
            Roll(part) => match part {
                roll::Part::Grid => at("notes"),
                _ => of("notes"),
            },
            Wave(part) => match part {
                clip::Part::Wave => at("wave clip"),
                _ => of("wave clip"),
            },
            Action::Event(part) => match part {
                events::Part::Area => at("events"),
                // Another clip than the one whose events are told.
                events::Part::Clip(i, k) if !self.events_told(i, k) => {
                    Some((format!("clip {i} {k}"), false))
                }
                _ => of("events"),
            },
            Action::Carried(part) => match part {
                carried::Part::Area if self.carried().trace.is_some() => at("event curve points"),
                carried::Part::List => at("event curve choice"),
                carried::Part::Pick(n) => Some((format!("setting {n}"), true)),
                _ => None,
            },
            Action::Patch(patch::Part::Canvas) => match self.patch.popup {
                Some(_) => at("patch list"),
                None => at("modules"),
            },
            Action::Patch(patch::Part::Popup) => at("patch list"),
            Action::Sampler(part) => match part {
                sampler::Part::Map => at("zones"),
                sampler::Part::Keys => of("zones"),
                sampler::Part::Zone(i) => Some((format!("zone {i}"), true)),
                sampler::Part::Edge(i, _) | sampler::Part::Root(i) => {
                    Some((format!("zone {i}"), false))
                }
                sampler::Part::Wave => at("sample view"),
                sampler::Part::Whole | sampler::Part::Mark(_) => of("sample view"),
                sampler::Part::Cut(i) => Some((format!("slice {i}"), true)),
                sampler::Part::Worth(i, _) => Some((format!("slice {i}"), false)),
                _ => None,
            },
            Action::Tempo(pace::Part::Graph) => at("lane points Session Tempo"),
            Action::Tempo(pace::Part::Strip) => at("tempo"),
            Action::Touch(touch::Part::Around) => at("ring"),
            Action::Piano(piano::Part::Keys) => at("piano"),
            _ => None,
        }
    }
    /// The node of a row of the arrangement.
    fn row_mark(&self, n: usize) -> Option<String> {
        use session::folders::Row;
        Some(match self.arrange.rows.get(n)?.row {
            Row::Track(i) => format!("track {i}"),
            Row::Folder(k) => format!("folder {}", self.now.session.folders.get(k)?.id),
        })
    }
    /// The group that a ground holds, and whether it lies where that does.
    pub(super) fn grounds(&self, a: Action) -> Option<(Vec<Room>, bool)> {
        use launch::Part as G;
        let page = |name: &'static str| Some((self.group(name), true));
        let panel = |key: &str, name: &'static str| Some((vec![room(key, Role::Panel, name)], true));
        match a {
            Action::Arrange(arrange::Part::Time | arrange::Part::Flags) => panel("ruler", "Ruler"),
            Inspect(inspector::Part::Panel) => panel("side", "Inspector"),
            Action::Pins(pins::Part::Ground) => panel("pins", "Pinned commands"),
            Grid(G::Area | G::Lanes | G::Across | G::Down) => Some((self.group("Launcher"), false)),
            Strip(mixer::Part::Bar | mixer::Part::View(strips::View::List | strips::View::Edge)) => {
                Some((vec![room("mixer", Role::Panel, "Mixer")], false))
            }
            Action::Carried(carried::Part::Area)
                if self.carried().trace.is_none() || self.carried_choosing() =>
            {
                Some((self.carried_rooms(), true))
            }
            Device(device::Part::Plot) => page("Graph"),
            Device(device::Part::Row) => page("Devices"),
            Action::Nest(nest::Part::List) => {
                let list = room("devices", Role::Tree, "Devices");
                Some((vec![self.page_room(), list], true))
            }
            Action::Nest(nest::Part::Pad) => page("Pad"),
            Action::Touch(touch::Part::Board) => page("Play surface"),
            Sway(modulation::Part::Picture) => page("Modulators"),
            Roll(roll::Part::Panel) => page("Note tools"),
            _ => None,
        }
    }
    /// What is a control after all, though it does not look like one.
    pub(super) fn spot_card(&self, v: &View<'_>, a: Action) -> Option<Card> {
        let sized = |name: lang::Said, rooms: Vec<Room>, text: String| {
            let mut c = Card::new(Role::Spin, name, rooms).value(&text);
            c.steps = true;
            c
        };
        let own = &self.now.session;
        Some(match a {
            Resize | Action::Window(windows::Part::Divider(_)) => {
                let rooms = vec![room("dividers", Role::Panel, "Parts of the window")];
                let name = match a {
                    Action::Window(windows::Part::Divider(k)) => said!("Height of part {number}", number = k + 1),
                    _ => "Height of the page".into(),
                };
                let mut c = sized(name, rooms, say("turned by steps").into());
                c.about = say("How much of the window the page below takes from what is above it").into();
                c
            }
            Inspect(inspector::Part::Edge) => {
                let rooms = vec![room("side", Role::Panel, "Inspector")];
                let mut c = sized("Width of the inspector".into(), rooms, points(v.layout.left()));
                c.about = say("How much of the window the inspector takes").into();
                c
            }
            Action::Help(help::Part::Edge) => {
                let rooms = vec![room("help", Role::Panel, "Help")];
                let width = points(self.prefs.set.help_width as f32);
                let mut c = sized("Width of the help".into(), rooms, width);
                c.about = say("How much of the window the help takes").into();
                c
            }
            Action::Hand(tools::Part::Strip) => {
                let rooms = vec![room("tools Overview", Role::Panel, "Overview")];
                let (from, to) = (self.start, self.start + self.span);
                let text = told!("{from} to {to}", from = say::frame(own, from), to = say::frame(own, to));
                sized("Part of the song in view".into(), rooms, text)
            }
            Seek => {
                let rooms = vec![room("ruler", Role::Panel, "Ruler")];
                let mut c = sized("Play position".into(), rooms, say::frame(own, self.cursor));
                c.about = say("Where playing begins, or has come to. One step is a beat").into();
                c
            }
            Overlay(Over::Category(i)) => {
                let (e, all) = (self.desk.editor.as_ref()?, commands::registry());
                let names = all.categories();
                let name = match usize::from(i).checked_sub(1) {
                    Some(k) => *names.get(k)?,
                    None => "Everything",
                };
                let rooms = vec![
                    room("shortcuts", Role::Dialog, "Keyboard shortcuts"),
                    room("shortcut kinds", Role::List, "Kinds of actions"),
                ];
                Card::new(Role::ListItem, name, rooms).chosen(e.category == usize::from(i))
            }
            Overlay(Over::Pin(n)) => {
                let p = self.desk.palette.as_ref()?;
                let i = p.top + usize::from(n);
                let e = p.rows.get(i)?;
                let on = self.palette_command(i).is_some_and(|i| self.desk.pins.has(i));
                let rooms = vec![
                    room("palette", Role::Dialog, "Find"),
                    room("palette pins", Role::Panel, "Keep as buttons"),
                ];
                let mut c = Card::new(Role::Toggle, told!("Pin {name}", name = say::line(&e.name)), rooms).on(on);
                c.about = say("Keeps a button for it in the bar of pinned commands").into();
                c
            }
            Action::Library(browser::Part::Star(n)) => {
                let b = &self.browser;
                let x = b.found.as_ref()?.item(b.top + usize::from(n))?;
                let rooms = vec![
                    self.browser_room(),
                    room("stars", Role::Panel, "Favorites among the results"),
                ];
                let name = told!("Favorite {name}, result {number}", name = x.about.name, number = b.top + usize::from(n) + 1);
                let mut c = Card::new(Role::Toggle, name, rooms).on(x.favourite);
                c.about = say("Favorites can be listed alone, and stand first").into();
                c
            }
            Action::Library(browser::Part::Column(k)) => {
                use crate::session::library::query::Facet;
                let f = Facet::ALL.get(usize::from(k))?;
                let n = self.browser.filter.chosen(*f).len();
                let rooms = vec![
                    self.browser_room(),
                    room("columns", Role::Tabs, "Only results with"),
                ];
                let name = match n {
                    0 => say(f.name()).to_string(),
                    n => told!("{name}, {number} chosen", name = f.name(), number = n),
                };
                let mut c = Card::new(Role::Tab, name, rooms);
                c.about = say("Choose from this column. A second click lets go of its filters").into();
                c.chosen(self.browser.focus == usize::from(k))
            }
            Action::Library(browser::Part::Turn(k, d)) => {
                let f = self.browser.form.as_ref()?;
                let x = f.fields.get(usize::from(k))?;
                let rooms = vec![room("form", Role::Dialog, f.title.clone())];
                let name = match d > 0 {
                    true => told!("Next choice for {name}", name = lang::lower(&x.name)),
                    false => told!("Previous choice for {name}", name = lang::lower(&x.name)),
                };
                let mut c = Card::new(Role::Button, name, rooms);
                c.about = say("Puts one of the known names into the field").into();
                c
            }
            Action::Event(events::Part::Do(events::Key::Panel(d))) => {
                let all = events::Side::ALL;
                let now = all.iter().position(|p| *p == self.events.panel).unwrap_or(0) as i8;
                let to = all.get(usize::try_from(now + d).ok()?)?;
                let pages = room("event pages", Role::Tabs, "Pages beside the events");
                let mut c = Card::new(Role::Tab, to.name(), vec![self.page_room(), pages]);
                c.about = say("Shows other values of the chosen events").into();
                c.chosen(d == 0 && !self.stretch_shown())
            }
            Action::Event(events::Part::Do(events::Key::Turn(Some(i)))) => {
                let scene = self.events_scene().ok()?;
                let o = scene.events().get(*self.events.picks.first()?)?.acts();
                let on = i < o.cycles && o.mask >> i & 1 != 0;
                let mut c = Card::new(Role::Toggle, told!("Pass {number}", number = i + 1), self.group("Events")).on(on);
                c.about = match i < o.cycles {
                    true => say("Whether the chosen events play in this pass").into(),
                    false => say("Beyond the passes of the chosen events").into(),
                };
                c
            }
            Sway(modulation::Part::Cell(route, step)) => {
                let all = self.sway_cells();
                let c = all.iter().find(|c| c.route == route)?;
                let amount = c.amounts.get(usize::from(step)).copied().unwrap_or(0.);
                let rooms = vec![
                    self.page_room(),
                    room(format!("sets {route}"), Role::Panel, told!("Steps of {name}", name = c.name)),
                ];
                let mut x = sized(
                    said!("Step {number}", number = step + 1),
                    rooms,
                    told!("{amount:.0}%", amount = amount * 100.),
                );
                x.about = say("How far this step moves the setting").into();
                x
            }
            _ => return None,
        })
    }
    /// Whether a spot goes by steps alone.
    pub(super) fn spot_steps(a: Action) -> bool {
        a == Seek || pair(a).is_some()
    }
    /// One step with a spot that has commands for that.
    pub(super) fn spot_step(&mut self, a: Action, d: i32) -> Result<bool> {
        if a == Seek {
            let s = &self.now.session;
            let step = s.section(self.cursor).unit();
            let to = self.cursor as f64 + f64::from(d) * step;
            self.locate(to.max(0.).round() as u64)?;
            return Ok(true);
        }
        let Some([up, down]) = pair(a) else {
            return Ok(false);
        };
        self.perform(commands::index(if d > 0 { up } else { down }))?;
        Ok(true)
    }
}

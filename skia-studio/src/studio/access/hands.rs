// SPDX-License-Identifier: GPL-3.0-or-later
//! The tools of the editors, the layers of the piano roll, the curves that
//! notes and events carry, automation clips, the stretch page, and what is there
//! for fingers.
use super::{
    model::{Focus, Row, Sheet, Way},
    names::{room, Card, Room},
    tree::{Act, Role, State},
    *,
};
use crate::{
    session::launcher::sweeps::Rail,
    studio::{carried as curve, clips::Switch, stretch::Row as Line, tools::Editor, touch::ring},
    workspace,
};

/// What a command that is a switch turns on. The others only do something.
fn switched(a: &Studio, i: usize) -> Option<bool> {
    let snap = a.snap_settings();
    Some(match commands::registry().list.get(i)?.id.as_ref() {
        "snap.relative" => snap.relative,
        "snap.edges" => snap.edges,
        "snap.marks" => snap.marks,
        "view.follow" => a.keeping_up(),
        "keys.slides" => a.prefs.set.slides,
        _ => return None,
    })
}

impl Studio {
    /// A button that runs a command of the list.
    pub(super) fn command_card(&self, i: usize) -> Option<Card> {
        let c = commands::registry().list.get(i)?;
        let card = Card::new(Role::Button, c.name.to_string(), self.command_rooms(&c.id));
        Some(match switched(self, i) {
            Some(on) => card.on(on),
            None if c.id == "snap.division" => card.value(&self.snap_name()),
            None => card,
        })
    }

    /// Where a button of a command stands.
    fn command_rooms(&self, id: &str) -> Vec<Room> {
        let panel = |name: &'static str| room(format!("tools {name}"), Role::Panel, name);
        vec![match id.split('.').next().unwrap_or_default() {
            "snap" | "help" | "go" | "project" | "display" => room("bar", Role::Panel, "Transport"),
            "view" => panel("Overview"),
            "arrange" | "edit" | "range" | "bounce" => panel("What is selected"),
            "track" | "key" => panel("Arrangement"),
            _ => self.page_room(),
        }]
    }

    // -------------------------------------------------------------- tools

    pub(super) fn hand_card(&self, part: tools::Part, said: &str) -> Option<Card> {
        use tools::Part as T;
        let bar = |name: &'static str| vec![room(format!("tools {name}"), Role::Panel, name)];
        Some(match part {
            T::Pick(editor, tool) => {
                let of = match editor {
                    Editor::Arrange | Editor::Lane => "Tools of the arrangement",
                    Editor::Notes => "Tools of the piano roll",
                    Editor::Audio => "Tools of the audio editor",
                    Editor::Curve => "Tools of the automation curve",
                };
                let mut c = Card::new(Role::Toggle, told!("{tool} tool", tool = tool.name()), bar(of))
                    .on(self.tool_of(editor) == Some(tool));
                c.about = said.into();
                c
            }
            T::Layer(i, s) => {
                let i = usize::from(i);
                let l = self.layer_list().get(i)?;
                let name = self.layer_name(i);
                let list = vec![self.page_room(), room("layers", Role::List, "Layers")];
                match s {
                    Switch::Active => {
                        let state = [(l.hidden, "hidden"), (l.locked, "locked"), (l.sound, "sound")];
                        let state = state.map(|(on, word)| if on { say(word) } else { "" });
                        let name = say::list([&*name, state[0], state[1], state[2]]);
                        let mut c = Card::new(Role::ListItem, name, list);
                        c.chosen = self.layer_active() == Some(i);
                        c
                    }
                    Switch::Eye => Card::new(Role::Toggle, told!("Show {name}", name), list).on(!l.hidden),
                    Switch::Lock => Card::new(Role::Toggle, told!("Lock {name}", name), list).on(l.locked),
                }
            }
            T::Back => Card::new(Role::Button, "View before the last zoom", bar("Overview")),
            // The view is moved by keys and commands.
            T::Strip => return None,
        })
    }

    // ------------------------------------------------------------ fingers

    pub(super) fn touch_card(&self, part: touch::Part) -> Option<Card> {
        use touch::Part as T;
        let strip = || vec![room("held keys", Role::Panel, "Keys to hold")];
        Some(match part {
            T::Shape(s) => {
                let on = self.prefs.set.board == s;
                Card::new(Role::Toggle, s.name(), vec![self.page_room()]).on(on)
            }
            T::Mod(m) => {
                let name = told!("Hold {what}", what = m.name());
                Card::new(Role::Toggle, name, strip()).on(self.touch_held(m).0)
            }
            T::Escape => Card::new(Role::Button, "Escape", strip()),
            // Told as a whole. Whoever cannot see the keys plays others.
            T::Ring(_) | T::Around | T::Board => return None,
        })
    }
    /// The ring of actions, which has the keys while it is open.
    pub(super) fn tell_ring(&self, s: &mut Sheet) -> Option<Focus> {
        let r = self.ring()?;
        let half = if r.more { "second half" } else { "first half" };
        let name = told!("Actions for {under}, {half}", under = lang::lower(r.under.name()), half);
        let at = s.room(s.frame, &room("ring", Role::Dialog, name));
        s.tree.nodes[at].state |= State::MODAL;
        let way = |n: usize| Way::Hit(Action::Touch(touch::Part::Ring(n as u8)));
        let items = self.ring_items();
        let list = room("ring actions", Role::List, "Actions");
        s.list(at, &list, items.len(), r.pick, |n| {
            let name = say::list([&*items[n].name, items[n].why.map_or("", say)]);
            let mut row = Row::new(format!("ring {n}"), name, way(n));
            row.off = items[n].why.is_some();
            row
        });
        let turn = if r.more { "Back to the first half" } else { "More actions" };
        let mut b = s.node(&format!("ring {what}", what = ring::AROUND), Role::Button, turn);
        b.about = say("The ring has room for half of the actions at once").into();
        s.put(at, b, way(ring::AROUND));
        Some(Focus::Key(match r.pick {
            Some(n) => format!("ring {n}"),
            None => "ring".into(),
        }))
    }

    // ------------------------------------------------------- event curves

    pub(super) fn carried_rooms(&self) -> Vec<Room> {
        let own = room("event curves", Role::Panel, "Event curves");
        vec![self.page_room(), own]
    }
    pub(super) fn carried_card(&self, v: &View<'_>, part: curve::Part) -> Option<Card> {
        use curve::{Key as K, Part as P};
        let shown = self.carried();
        if let P::Trace(n) = part {
            let to = shown.list.get(usize::from(n))?;
            let mut own = shown.all.iter().filter_map(|h| h.carry.trace(to));
            let name = self.carried_name(to, own.next().map_or("", |t| &t.label)).0;
            let mut rooms = self.carried_rooms();
            rooms.push(room("event curve list", Role::List, "Settings with a curve"));
            let mut c = Card::new(Role::ListItem, say::line(&name), rooms);
            c.chosen = shown.trace.is_some_and(|t| t.to == *to);
            return Some(c);
        }
        let all = workspace::carried::cells(v, &shown);
        let Some((_, label, value, on)) = all.into_iter().find(|c| c.0 == part) else {
            return match part {
                P::Do(K::Open) => {
                    let name = "Curves of notes and events";
                    let rooms = vec![self.page_room()];
                    Some(Card::new(Role::Toggle, name, rooms).on(self.carried_shown()))
                }
                // The list of settings is told as a whole.
                _ => None,
            };
        };
        let own = Card::new(Role::Button, label, self.carried_rooms());
        let none = value == "-";
        let turned = |role| {
            let mut c = own.clone().value(if none { say("none") } else { &value });
            (c.role, c.steps) = (role, true);
            c
        };
        Some(match part {
            P::Knob(_) => turned(Role::Slider),
            P::Do(K::Clock | K::Loop | K::Steady | K::Figure(_) | K::Shape(_)) => turned(Role::Spin),
            P::Do(K::Choose | K::Learn | K::Help) => own.on(on),
            _ => own.value(&value),
        })
    }
    /// The curve of the chosen notes or events with its points, or the list of
    /// settings that it could be for.
    pub(super) fn tell_carried(&self, s: &mut Sheet) -> Option<Focus> {
        let desk = self.carried_desk();
        if let Some(f) = desk.finder.as_ref().filter(|_| self.carried_choosing()) {
            let items = self.carried_found();
            let page = s.rooms(&self.carried_rooms());
            s.entry(page, "setting search", "Find a setting", &f.filter);
            let list = room("event curve choice", Role::List, "Settings");
            s.list(page, &list, items.len(), Some(f.at), |i| {
                let r = &items[i];
                let used = if r.used { say("has an event curve") } else { "" };
                let name = say::list([r.name.as_str(), &r.group, &say::value(&r.value), used]);
                let way = Way::Hit(Action::Carried(curve::Part::Pick(i as u16)));
                Row::new(format!("setting {i}"), name, way)
            });
            return Some(self.searched("setting", &f.filter, f.at, items.len()));
        }
        let shown = self.carried();
        let page = s.rooms(&self.carried_rooms());
        let text = match &shown.trace {
            None if shown.all.is_empty() => say("Select notes or events for their curves").to_string(),
            None => say("No event curve yet").into(),
            Some(t) => {
                let name = self.carried_name(&t.to, &t.label).0;
                let of = match self.events_shown() {
                    true => say::count(shown.same.len(), "event"),
                    false => say::count(shown.same.len(), "note"),
                };
                let points: Vec<_> = t.points.iter().enumerate().collect();
                let mut chosen = points.iter().filter(|p| desk.chosen.contains(&p.1.at));
                let point = match (chosen.next(), desk.chosen.len()) {
                    (Some((i, p)), 1) => {
                        let to = curve::amount_name((p.value * 2. - 1.) * t.amount);
                        let at = curve::time_name(t, p.at);
                        let of = points.len();
                        let (at, to) = (say::value(&at), say::value(&to));
                        told!("point {number} of {of}, {at}, {to}", number = i + 1, of, at, to)
                    }
                    (Some(_), n) => told!("{what} chosen", what = say::count(n, "point")),
                    _ => say::count(points.len(), "point"),
                };
                say::list([&*told!("Event curve for {what}", what = say::line(&name)), &of, &point])
            }
        };
        let mut n = s.node("event curve", Role::Panel, text);
        n.about = self.about(&help::Place::topic("page.event-curves"));
        s.put(page, n, Way::None);
        Some(Focus::Key("event curve".into()))
    }

    // ------------------------------------------------------- stretch page

    /// The row of the stretch page that a command stands for, while it is open.
    pub(super) fn stretch_made(&self, i: usize) -> Option<String> {
        if !self.stretch_shown() {
            return None;
        }
        let id = commands::registry().list.get(i)?.id.as_ref();
        let id = id.strip_suffix(".lower").unwrap_or(id);
        let rows = self.stretch_rows();
        let row = rows.iter().find(|r| r.id() == id)?;
        Some(format!("stretch {id}", id = row.id()))
    }
    /// Its modes and settings. The marked one has the keys if the page does.
    pub(super) fn tell_stretch(&self, s: &mut Sheet) -> Focus {
        let rows = self.stretch_rows();
        let map = self.stretch_map();
        let now = map.as_ref().map(|w| w.style().mode);
        let name = told!("Stretch, {stretch_scope}", stretch_scope = lang::lower(&self.stretch_scope()));
        let page = s.rooms(&[self.page_room()]);
        let at = self.stretch_row();
        let all = room("stretch", Role::List, name);
        let list = s.list(page, &all, rows.len(), Some(at), |i| {
            let r = rows[i];
            let name = match r {
                Line::Mode(m) if now == Some(m) => told!("{what}, in use", what = m.name()),
                Line::Mode(m) => say(m.name()).into(),
                Line::Setting(x) => {
                    let value = map.as_ref().map_or(String::new(), |w| say::value(&x.value(w)));
                    say::list([say(x.name()), &value])
                }
                Line::Usual => told!("New clips, {usual_mode}", usual_mode = self.now.session.usual_mode().name()),
            };
            let mut row = Row::new(format!("stretch {id}", id = r.id()), name, Way::Stretch(r.id()));
            row.about = say(r.about()).into();
            row
        });
        for (n, i) in s.tree.nodes[list].children.clone().into_iter().enumerate() {
            if !matches!(rows[n], Line::Mode(_)) {
                s.tree.nodes[i].acts = vec![Act::Press, Act::Up, Act::Down];
            }
        }
        Focus::Key(format!("stretch {id}", id = rows[at].id()))
    }
    /// Use a row of it, or turn it one step.
    pub(super) fn stretch_step(&mut self, id: &str, d: i32) -> Result<()> {
        let id = match d < 0 {
            true => format!("{id}.lower"),
            false => id.to_string(),
        };
        self.perform(commands::index(&id))
    }

    // ------------------------------------------------------------ folders

    /// The row of a folder in the launcher.
    pub(super) fn group_card(&self, v: &View<'_>, part: launch::Part) -> Option<Card> {
        use launch::Part as G;
        let s = &self.now.session;
        let head = |id: u16| {
            let f = s.folder(id)?;
            let own = room(format!("folder column {id}"), Role::Panel, told!("{name}, folder", name = f.name));
            Some((f, vec![self.page_room(), own]))
        };
        let line = |id: u16| {
            let k = s.folders.iter().position(|f| f.id == id);
            k.map(launch::groups::Row::Folder)
        };
        Some(match part {
            G::Group(id, j) => {
                let (f, _) = head(id)?;
                let all = launch::groups::numbers(s, Some(id));
                let clips = s.folder_tracks(id).filter(|i| !s.slot_free(*i, j));
                let own = s.sweep(Rail::Bus(f.bus), j).filter(|_| f.bus != 0);
                let state = match self.live.state_of(all.clone(), j) {
                    launch::Now::Idle => String::new(),
                    now => lang::small(&now),
                };
                let held = match clips.count() {
                    0 => say("empty").into(),
                    n => say::count(n, "clip"),
                };
                let held = match own {
                    Some(x) => {
                        let moves = launch::sweeps::about(s, Rail::Bus(f.bus), x);
                        say::list([&*held, &told!("automation of {moves}", moves)])
                    }
                    None => held,
                };
                let name = say::list([&*told!("Scene {number}", number = j + 1), &held, &state]);
                let mut c = self.in_grid(name, line(id), Some(j));
                c.chosen = self.live.head && self.live.folder == Some(id) && self.live.slot == j;
                c.about = say::name(&workspace::said(v, Grid(part)));
                c
            }
            G::GroupLabel(id) => self.in_grid(told!("{name}, folder", name = head(id)?.0.name), line(id), None),
            G::GroupFold(id) => {
                let (f, rooms) = head(id)?;
                let mut c = Card::new(Role::Button, "Fold this folder", rooms);
                c.folded = Some(f.folded);
                c
            }
            G::GroupStop(id) => Card::new(Role::Button, "Stop its clips", head(id)?.1),
            G::GroupBack(id) => Card::new(Role::Button, "Back to the arrangement", head(id)?.1),
            _ => return None,
        })
    }
    /// The row of a bus in the launcher, or a slot of a track with automation.
    pub(super) fn rail_card(&self, v: &View<'_>, part: launch::Part) -> Option<Card> {
        use launch::{groups::Row as Line, Part as G};
        let s = &self.now.session;
        let (rail, j) = match part {
            G::Cell(i, j) => (Rail::Track(i), Some(j)),
            G::Rail(id, j) => (Rail::Bus(id), Some(j)),
            G::RailLabel(id) | G::RailStop(id) | G::RailBack(id) => (Rail::Bus(id), None),
            _ => return None,
        };
        let (row, name) = (rail.number(), self.rail_name(rail));
        let Some(j) = j else {
            let own = room(format!("column {row}"), Role::Panel, told!("{name}, launcher", name));
            if let (G::RailLabel(_), Rail::Bus(id)) = (part, rail) {
                return Some(self.in_grid(told!("{name}, bus", name), Some(Line::Bus(id)), None));
            }
            let label = match part {
                G::RailStop(_) => "Stop the automation",
                _ => "Back to the lanes",
            };
            return Some(Card::new(Role::Button, label, vec![self.page_room(), own]));
        };
        let line = match rail {
            Rail::Track(i) => Line::Track(i),
            Rail::Bus(id) => Line::Bus(id),
        };
        let held = match s.sweep(rail, j) {
            Some(x) => {
                let own = x.cue().name.as_str();
                let moves = told!("automation of {what}", what = launch::sweeps::about(s, rail, x));
                say::list([own, &moves])
            }
            None => say("empty").into(),
        };
        let state = match self.live.state(row, j) {
            launch::Now::Idle => String::new(),
            now => lang::small(&now),
        };
        let name = say::list([&*told!("Scene {number}", number = j + 1), &held, &state]);
        let mut c = self.in_grid(name, Some(line), Some(j));
        c.about = match self.live.read_out(row, j) {
            Some(turn) => turn,
            None => say::name(&workspace::said(v, Grid(part))),
        };
        let here = match rail {
            Rail::Track(i) => i == self.now.track && !self.live.head,
            Rail::Bus(id) => self.live.bus == Some(id),
        };
        Some(c.chosen(here && self.live.slot == j))
    }
    /// The clips in a folder that touch each other, as they are chosen together.
    pub(super) fn block_card(&self, row: usize, n: usize) -> Option<Card> {
        let s = &self.now.session;
        let session::folders::Row::Folder(k) = self.arrange.rows.get(row)?.row else {
            return None;
        };
        let f = s.folders.get(k)?;
        let span @ (a, b) = *s.folder_blocks(f.id).get(n)?;
        let clips = say::count(s.folder_clips(f.id, span).len(), "clip");
        let name = told!("{clips}, {what} to {with}", clips, what = say::frame(s, a), with = say::frame(s, b));
        let list = room(format!("blocks {id}", id = f.id), Role::List, told!("Clips in {name}", name = f.name));
        let mut c = Card::new(Role::ListItem, name, vec![list]);
        c.chosen = self.block_picked(f.id, span);
        Some(c)
    }

    // -------------------------------------------------- automation clips

    /// The automation clips of the lane that has the keys. The one that is
    /// chosen alone has them.
    pub(super) fn tell_blocks(&self, s: &mut Sheet) -> Option<Focus> {
        let l = &self.arrange.strands;
        let p = l.at.as_ref()?;
        let own = &self.now.session;
        let blocks = &own.held(p.owner, &p.param)?.blocks;
        let has = |i: usize| l.blocks.has(p.owner, &p.param, blocks[i].at);
        let mut chosen = (0..blocks.len()).filter(|i| has(*i));
        let one = chosen.next().filter(|_| chosen.next().is_none());
        let name = say::line(&self.strand_name(p.owner, &p.param).1);
        let list = room("automation clips", Role::List, told!("Automation clips of {name}", name));
        s.list(s.frame, &list, blocks.len(), one, |i| {
            let b = &blocks[i];
            let name = match b.name.as_str() {
                "" => told!("Automation clip {number}", number = i + 1),
                name => told!("Automation clip {name}", name = lang::own(name)),
            };
            let place = told!("{what} to {with}", what = say::frame(own, b.at), with = say::frame(own, b.end()));
            let word = |on: bool, word: &'static str| if on { say(word) } else { "" };
            let name = say::list([
                &*name,
                &place,
                word(b.muted, "muted"),
                word(b.cycle.is_some(), "looped"),
            ]);
            let mut r = Row::new(format!("block {i}"), name, Way::Block(i));
            r.chosen = has(i);
            r
        });
        one.map(|i| Focus::Key(format!("block {i}")))
    }
}

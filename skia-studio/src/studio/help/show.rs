// SPDX-License-Identifier: GPL-3.0-or-later
//! "Show me": from a topic to the thing itself. It opens pages and marks
//! controls, and never changes the project.
use super::{article::thing, things::Thing, *};
use crate::{
    audio::instruments,
    studio::{
        commands::{index, registry, Run},
        controls::{self, Sheet},
        patch::Key as Nodes,
    },
};

/// What of a topic can be shown.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Control(Sheet, &'static str, &'static str),
    /// An action, in the palette.
    Command(usize),
    Thing(Thing),
    /// A page, by the actions that open it.
    Page(&'static str),
}
/// What a place in the help can bring up, if there is anything.
pub fn target(place: &Place) -> Option<Target> {
    if let Some(row) = &place.row {
        if let Some(c) = controls::all().find(|c| c.named() && c.id() == *row) {
            return Some(Target::Control(c.sheet, c.group, c.label));
        }
        if let Some(i) = registry().find(row) {
            return Some(Target::Command(i));
        }
    }
    if let Some(i) = place.topic.strip_prefix("command.") {
        return registry().find(i).map(Target::Command);
    }
    if let Some(t) = thing(&place.topic) {
        return Some(Target::Thing(t));
    }
    pages::way(&place.topic).map(Target::Page)
}

impl Studio {
    /// The place in the help that "Show me" is about.
    pub fn help_shown(&self) -> Option<&Place> {
        let g = &self.desk.help;
        let manual = g.manual.as_ref().filter(|m| !m.keys);
        let place = manual.map(|m| &m.reader.place);
        place.or_else(|| Some(&g.panel.as_ref()?.reader.place))
    }
    pub(in crate::studio) fn help_show(&mut self) -> Result<()> {
        let chosen = match &self.desk.help.manual {
            Some(m) if m.keys => match m.rows.get(m.at) {
                Some(Entry::Command(i)) => Some(Target::Command(*i)),
                _ => None,
            },
            _ => self.help_shown().and_then(target),
        };
        let Some(target) = chosen else {
            self.status = "There is nothing to open for this topic".into();
            return Ok(());
        };
        let topic = self.help_shown().map_or(String::new(), |p| p.topic.clone());
        let manual = self.desk.help.manual.take();
        // What is shown may lie behind the window of the browser.
        let done = self.browser_make_way();
        let done = done.and_then(|()| self.help_reach(&target));
        if done.is_err() {
            // The text stays where the thing cannot be reached now.
            self.desk.help.manual = manual;
            return done;
        }
        if let Some(p) = &mut self.desk.help.panel {
            p.focus = false;
        }
        // The keys go on where the eye is led.
        self.desk.help.keyed = true;
        self.desk.help.mark = match target {
            // It is always there, and nothing in it has the focus.
            _ if topic == "page.transport" && self.now.session.tracks.is_empty() => Some(Stop),
            _ if topic == "page.transport" => Some(Play),
            Target::Thing(Thing::Insert(fx)) if self.tab == Page::Devices => {
                let lane = self.now.session.tracks.get(self.now.track).map(|t| &t.lane);
                lane.and_then(|l| l.chain.iter().position(|d| d.fx == fx))
                    .map(Amount)
            }
            _ => self.help_focus(),
        };
        Ok(())
    }
    fn help_reach(&mut self, target: &Target) -> Result<()> {
        match *target {
            Target::Control(sheet, group, label) => self.help_point(sheet, group, label),
            Target::Page("go.instrument") if self.inst_free() => {
                // Every kind has these pages, and there is none yet.
                self.help_choose(instruments::Kind::Sampler)
            }
            Target::Page(ids) => ids.split(' ').try_for_each(|id| self.help_page_by(id)),
            Target::Command(i) => {
                let c = &registry().list[i];
                if let Run::Control(sheet, group, label, _) = c.run {
                    return self.help_point(sheet, group, label);
                }
                self.help_name(&c.name)
            }
            Target::Thing(t) => self.help_thing(t),
        }
    }
    fn help_page_by(&mut self, id: &str) -> Result<()> {
        if id == "file.library" && self.browser.shown == Some(browser::Place::Panel) {
            self.browser.keys = true;
            return Ok(());
        }
        // These close what they open, and it may be open already.
        let there = match id {
            "keys.panel" => self.playing.panel,
            "arrange.takes" => self.lanes_ready(),
            "notes.tools" => self.midi.roll.tools.open,
            _ => false,
        };
        if there {
            return Ok(());
        }
        let i = index(id);
        if let Some(why) = self.blocked_in(i, &self.layers_below()) {
            anyhow::bail!("{why}");
        }
        self.perform(i)?;
        self.focus_panel();
        self.arrange.focus = matches!(id, "view.arrange" | "arrange.takes");
        Ok(())
    }
    /// The track does not play an instrument of the collection.
    fn inst_free(&self) -> bool {
        let lane = self.now.session.tracks.get(self.now.track).map(|t| &t.lane);
        let patch = lane.and_then(|l| l.sequence.as_ref()?.patch.as_ref());
        patch.is_none()
    }
    /// Bring a control into view, with the focus on it.
    fn help_point(&mut self, sheet: Sheet, group: &str, label: &str) -> Result<()> {
        ensure!(!self.capturing(), commands::TAKING);
        if let Some(why) = self.missing(sheet, group, label) {
            anyhow::bail!("{why}");
        }
        self.focus_panel();
        self.show_control(sheet, group, label).map(|_| ())
    }
    /// The palette with one action on show.
    fn help_name(&mut self, name: &str) -> Result<()> {
        self.show_list(lists::Scope::All)?;
        self.overlay_text(name);
        Ok(())
    }
    fn help_thing(&mut self, t: Thing) -> Result<()> {
        ensure!(!self.capturing(), commands::TAKING);
        let none = self.now.session.tracks.is_empty();
        match t {
            Thing::Device(kind) => {
                ensure!(!none, commands::NO_TRACKS);
                let lane = &self.now.session.tracks[self.now.track].lane;
                let here = (0..lane.sound.len())
                    .find(|i| lane.sound.module(*i).is_some_and(|m| m.kind == kind));
                self.focus_panel();
                if let Some(i) = here {
                    return self.open_device(i);
                }
                if kind == crate::audio::sound::Kind::Plugin {
                    return self.help_name(&registry().list[index("plugin.add")].name);
                }
                self.open_device(self.sound_at().0)?;
                self.show_control(Sheet::Sound, "Chain", "Add or remove")?;
                let family = t.family().unwrap_or_default();
                self.status = format!(
                    "Add a device here, then choose the family {family} and the type {}",
                    kind.name()
                );
                Ok(())
            }
            Thing::Insert(fx) => {
                ensure!(!none, commands::NO_TRACKS);
                let chain = &self.now.session.tracks[self.now.track].lane.chain;
                if chain.iter().any(|d| d.fx == fx) {
                    self.focus_panel();
                    return self.perform(index("go.devices"));
                }
                self.help_point(Sheet::Mix, "Add", t.name())
            }
            Thing::Modulator(kind) => {
                let add = |c: &commands::Command| matches!(c.run, Run::Mover(k) if k == kind);
                let i = registry().list.iter().position(add);
                self.help_name(&registry().list[i.context("Unknown modulator")?].name)
            }
            Thing::Module(kind) => {
                ensure!(!none, commands::NO_TRACKS);
                self.perform(index("go.patch"))?;
                self.patch.list = false;
                self.focus_panel();
                self.patch_key(Nodes::Add, false)?;
                self.patch.text(kind.name());
                Ok(())
            }
            Thing::NoteFx(kind) => {
                self.focus_panel();
                self.open_note_effects()?;
                let lane = self.now.session.tracks.get(self.now.track).map(|t| &t.lane);
                let fx = lane.and_then(|l| Some(&l.sequence.as_ref()?.fx));
                if let Some(i) = fx.and_then(|c| c.0.iter().position(|d| d.kind == kind)) {
                    self.choose_notefx(i);
                    self.show_control(Sheet::NoteFx, "Note effects", "Device")?;
                    return Ok(());
                }
                self.show_control(Sheet::NoteFx, "Chain", "Add or remove")?;
                self.status = format!("Add an effect here, then choose the type {}", kind.name());
                Ok(())
            }
            Thing::Instrument(kind) => {
                if self.help_plays(kind) {
                    self.focus_panel();
                    return self.open_instrument();
                }
                self.help_choose(kind)
            }
            Thing::Way(_) => match self.help_plays(instruments::Kind::Sampler) {
                true => self.help_point(Sheet::Instrument, "Playing", "Plays as"),
                false => self.help_choose(instruments::Kind::Sampler),
            },
            Thing::Pad(_) | Thing::Voice(_) => match self.help_plays(instruments::Kind::Drums) {
                true => self.help_point(Sheet::Instrument, "Pad", "Sound"),
                false => self.help_choose(instruments::Kind::Drums),
            },
        }
    }
    /// The selected track plays this instrument.
    fn help_plays(&self, kind: instruments::Kind) -> bool {
        let lane = self.now.session.tracks.get(self.now.track).map(|t| &t.lane);
        let patch = lane.and_then(|l| l.sequence.as_ref()?.patch.as_ref());
        patch.is_some_and(|p| p.kind == kind)
    }
    /// The control that gives a track another instrument.
    fn help_choose(&mut self, kind: instruments::Kind) -> Result<()> {
        self.focus_panel();
        let label = match self.now.session.tracks.is_empty() {
            true => ("Sequence", "New sequence"),
            false => ("Instrument", "Instrument"),
        };
        self.show_control(Sheet::Midi, label.0, label.1)?;
        self.status = format!("Choose the instrument {} here", kind.name());
        Ok(())
    }
}

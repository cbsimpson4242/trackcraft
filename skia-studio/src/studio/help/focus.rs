// SPDX-License-Identifier: GPL-3.0-or-later
//! What the user is at: the one place that turns a control, a page or a thing
//! on a page into its topic. The panel, the hints and the tests all ask here.
use super::{
    article::{home, setting_row},
    pages,
    things::Thing,
    *,
};
use crate::{
    audio::{
        automation::{self as auto, knob_scale, Owner, Param},
        instruments,
        sound::Kind as Sound,
    },
    session::{notefx, rig::EDGES},
    studio::{
        commands::{registry, Context},
        nest::{
            page::Knob,
            tree::{Item, Row},
            Part as Nested,
        },
        palette::Pick,
        patch::{At, Spot as Node},
    },
};

/// The topic of a setting that can have a curve, and its row there.
pub fn of_param(p: &Param) -> Option<Place> {
    let named = |thing: Thing, name: Option<&str>| {
        Some(Place {
            topic: thing.id(),
            row: name.map(|n| setting_row(None, n)),
        })
    };
    let page = |id: &str| Some(Place::topic(id));
    let layer = |group: &str, label: &str| {
        let c = controls::find(controls::Sheet::Container, group, label);
        c.map(|c| Place::row("page.container", c.id()))
            .or_else(|| page("page.container"))
    };
    match p {
        Param::Module { kind, param, .. } => {
            let spec = kind.specs().get(*param as usize);
            named(Thing::Device(*kind), spec.map(|s| s.name))
        }
        Param::Node { kind, param, .. } | Param::NoteNode { kind, param, .. } => {
            let spec = kind.info().params.get(*param as usize);
            named(Thing::Module(*kind), spec.map(|s| s.name))
        }
        Param::Notes { kind, param, .. } => {
            let spec = kind.specs().get(*param as usize);
            named(Thing::NoteFx(*kind), spec.map(|s| s.name))
        }
        Param::Modulator { kind, param, .. } => {
            let spec = kind.specs().get(*param as usize);
            named(Thing::Modulator(*kind), spec.map(|s| s.name))
        }
        Param::Patch { kind, id } => {
            let topic = Thing::Instrument(*kind).id();
            let layout = kind.layout();
            let Some(i) = layout.find(id) else {
                return Some(Place::topic(topic));
            };
            // One pad stands for all of them.
            let title = match kind {
                instruments::Kind::Drums if layout.title(i).starts_with("Pad ") => "Pad 1",
                _ => layout.title(i),
            };
            let row = setting_row(Some(title), layout.param(i).name);
            Some(Place::row(topic, row))
        }
        Param::Zone { .. } => page("page.sampler"),
        Param::Voice(_) => page("page.modulation"),
        Param::Plugin { .. } | Param::Hosted { .. } | Param::Player { .. } => page("page.plugins"),
        Param::Send(_) | Param::Sidechain(_) => page("page.buses"),
        Param::Room | Param::Tremolo | Param::AutoPan => page("guide.older-pages"),
        Param::Volume | Param::Balance | Param::Mute => page("page.mixer"),
        Param::Insert { fx, knob, .. } => {
            named(Thing::Insert(*fx), knob_scale(*fx, *knob).map(|k| k.0))
        }
        Param::Macro(_) => page("page.modulation"),
        Param::Instrument(_) => page("page.midi"),
        Param::Control(_) => page("page.track-midi"),
        Param::Route { .. } | Param::Global(_) => page("page.modulation"),
        Param::Gain | Param::Pan => page("page.automation"),
        Param::Tempo => page("page.tempo"),
        Param::Crossfade | Param::CueLevel | Param::CueMix => page("page.cue"),
        Param::Trim(_) => page("guide.stems-view"),
        Param::Groove(_) => page("page.groove"),
        // The strip of a layer is on the page of its container.
        Param::Within { param, .. } => match **param {
            Param::Volume => layer("Layer", "Level"),
            Param::Balance => layer("Layer", "Pan"),
            Param::Mute => layer("Layer", "Mute"),
            _ => of_param(param),
        },
        Param::Edge { edge, .. } => match EDGES.get(*edge as usize) {
            Some(name) => layer("Notes it plays", name),
            None => page("page.container"),
        },
        // What sort of container it is, only the project knows.
        Param::Rig(_) => page("page.container"),
        // A curve that scales or moves a setting is about that setting.
        Param::Over(_, param) => of_param(param),
    }
}
/// An action on its own: the topic it belongs to, at its row.
pub fn of_command(at: usize) -> Place {
    let c = &registry().list[at];
    if let commands::Run::Mover(kind) = c.run {
        // Told with what it adds.
        return Place::topic(Thing::Modulator(kind).id());
    }
    let id = c.id.to_string();
    match home(at) {
        Some(topic) => Place::row(topic, id),
        None => Place::topic(format!("command.{id}")),
    }
}

impl Studio {
    /// Lanes, events and takes have keys of their own while a clip or a track
    /// stays selected, and so have automation clips, event curves, the page
    /// with the stretch modes, and the curve window, which can lie over the
    /// arrangement. The help is about them then.
    fn help_within(&self) -> Option<Place> {
        let first = *self.layers_below().first()?;
        use Context::*;
        let line = matches!(first, Blocks | Carried | Stretch);
        let own = line || matches!(first, Strands | Events | Takes | Board | Bench);
        own.then(|| Place::topic(pages::of_context(first)))
    }
    /// The control that the keys work on, where there is one on the screen.
    pub(in crate::studio) fn help_focus(&self) -> Option<Action> {
        if self.overlay() || self.desk.help.manual.is_some() || self.drawing() || self.milling() {
            return None;
        }
        if self.browsing() {
            return Some(Action::Library(self.browser_spot()));
        }
        if self.starting() {
            return Some(Action::Start(self.start_spot()));
        }
        if self.stocking() {
            return Some(Action::Stock(self.stock_spot()));
        }
        if self.inspector.focus {
            let row = self.inspector.at;
            return Some(Action::Inspect(inspector::Part::Row(row)));
        }
        if let Some(a) = self.plain_focus() {
            return Some(a);
        }
        if self.arrange.focus {
            if self.help_within().is_some() {
                return None;
            }
            let j = self.now.clip;
            let lane = &self.now.session.tracks.get(self.now.track)?.lane;
            let clip = lane.clips.get(j).is_some_and(|c| !c.is_blank());
            return Some(match clip {
                true => Clip(self.now.track, j),
                false => Select(self.now.track),
            });
        }
        if self.mixer_ready() {
            use mixer::{Part as M, Spot as S};
            let Some(s) = self.mixer.strips.get(self.mixer.at) else {
                return Some(Strip(match self.mixer.spot {
                    S::Desk(k) => M::Desk(k as u8),
                    S::Law => M::Law,
                    _ => M::Master,
                }));
            };
            let at = self.mixer.at as u16;
            // The faders of tracks are the same as in the arrangement.
            let track = match s.lane {
                mixer::Lane::Track(i) => Some(i),
                _ => None,
            };
            return Some(Strip(match (self.mixer.spot, track) {
                (S::Volume, Some(i)) => return Some(Volume(i)),
                (S::Pan, Some(i)) => return Some(Pan(i)),
                (spot, _) => match spot {
                    S::Volume => M::Volume(at),
                    S::Pan => M::Pan(at),
                    S::Output => M::Output(at),
                    S::Group => M::Group(at),
                    S::Send(i) => M::Send(at, i as u16),
                    S::Insert(i) => M::Insert(at, i as u16),
                    S::Knob(k) => M::Knob(at, k as u8),
                    S::Page => M::Page(at, super::super::strips::knobs::Leaf::Name),
                    S::Desk(k) => M::Desk(k as u8),
                    S::Law => M::Law,
                },
            }));
        }
        if self.tree_ready() {
            let rows = self.tree();
            return (!rows.is_empty()).then(|| Action::Nest(Nested::Row(self.tree_at(&rows))));
        }
        if self.cards_ready() {
            return self.chosen_card().map(|i| Action::Nest(Nested::Card(i)));
        }
        if self.rows_ready() {
            let r = &self.midi.fx.rows;
            return Some(Action::Rows(rows::Part::Cell(r.row as u8, r.step as u8)));
        }
        if self.grid_ready() {
            use launch::Part as G;
            return Some(Grid(match self.live.chip {
                Some(k) => G::Chip(k),
                None if self.slot_lanes_ready() => G::Comp(takes::Part::Take(
                    self.now.track,
                    self.live.slot,
                    self.live.lanes.take,
                )),
                None if self.live.bus.is_some() => {
                    G::Rail(self.live.bus.unwrap_or(0), self.live.slot)
                }
                None if self.live.folder.is_some() => {
                    G::Group(self.live.folder.unwrap_or(0), self.live.slot)
                }
                None if self.live.head => G::Scene(self.live.slot),
                None => G::Cell(self.now.track, self.live.slot),
            }));
        }
        if self.curve_ready() {
            let c = self.curve_page().focus;
            return Some(c.map_or(Curve, |c| Auto(envelope::Part::Do(c))));
        }
        let tool = matches!(self.tab, Page::Tools(_)).then_some(self.panel.focus);
        tool.flatten().map(Tool)
    }
    /// Where the control in question is on the screen.
    pub(in crate::studio) fn help_spot(&self) -> Option<Hit> {
        let a = match self.desk.help.keyed {
            true => self.help_focus(),
            false => self.hover.or_else(|| self.help_focus()),
        }?;
        // A field behind other things says nothing about a place.
        let wide = |h: &&Hit| h.action == a && h.w < 700. && h.h < 400.;
        self.hits.iter().rev().find(wide).copied()
    }
    /// The topic of whatever the user is at.
    pub(in crate::studio) fn help_place(&self) -> Place {
        if self.desk.choices.is_some() {
            return Place::topic("panel.choices");
        }
        if let Some(p) = &self.desk.palette {
            return match p.rows.get(p.at).map(|e| &e.pick) {
                Some(Pick::Command(i)) => of_command(*i),
                Some(Pick::Tool(group, label)) => self
                    .panel
                    .tools
                    .iter()
                    .position(|t| t.group == *group && t.label == *label)
                    .map_or_else(|| Place::topic("panel.palette"), |i| self.help_of(Tool(i))),
                Some(Pick::Track(..)) => Place::topic("panel.track-head"),
                Some(Pick::Marker(_)) => Place::topic("page.markers"),
                Some(Pick::Scene(_)) => Place::topic("page.launcher"),
                _ => Place::topic("panel.palette"),
            };
        }
        if let Some(e) = &self.desk.editor {
            let at = e.selected();
            return at.map_or_else(|| Place::topic("panel.shortcuts"), of_command);
        }
        if let Some(f) = &self.desk.dialog {
            return Place::topic(f.purpose.topic());
        }
        if self.desk.ask.is_some() || self.entering() {
            return Place::topic("panel.text");
        }
        let pointed = self.hover.filter(|_| !self.desk.help.keyed);
        let pointed = pointed.filter(|a| !matches!(a, Action::Help(_)));
        if let Some(a) = pointed {
            return self.help_of(a);
        }
        if self.drawing() {
            return Place::topic("panel.curves");
        }
        if self.milling() {
            return Place::topic("panel.wavetable");
        }
        if self.browsing() {
            return self.help_browser(self.browser_spot());
        }
        if let Some(p) = self.help_within() {
            return p;
        }
        // The canvas and the graph of a device have a focus of their own.
        if self.patch_ready() && !self.arrange.focus && !self.inspector.focus {
            return self.help_node(true);
        }
        if let Some(a) = self.help_focus() {
            return self.help_of(a);
        }
        if let Some((owner, p)) = self.device_focus() {
            return self
                .help_param(owner, &p)
                .unwrap_or_else(|| Place::topic("page.device"));
        }
        if self.tree_ready() {
            return Place::topic("page.device-list");
        }
        if self.tab == Page::Devices {
            return self.help_of(Tab(Page::Devices));
        }
        match self.layers_below().first() {
            Some(Context::Global | Context::Sheet(_)) | None => self.help_page(),
            Some(c) => Place::topic(pages::of_context(*c)),
        }
    }
    /// The topic of the page on show.
    fn help_page(&self) -> Place {
        self.help_tab(self.tab)
    }
    fn help_tab(&self, tab: Page) -> Place {
        let here = (tab == self.tab).then(|| self.sheet()).flatten();
        if here == Some(controls::Sheet::Wires) {
            return Place::topic(pages::of_face(self.wires_face()));
        }
        if let Some(sheet) = here {
            return Place::topic(pages::of_sheet(sheet));
        }
        Place::topic(match tab {
            Page::Devices => "page.devices",
            Page::Mixer => "page.mixer",
            Page::Notes if self.wave_clip().is_some() => "page.audio-clip",
            Page::Notes => "page.piano",
            Page::Tools(0) if tab == self.tab && self.front.open => "page.start",
            Page::Tools(0) if tab == self.tab && self.stock.open => "page.templates",
            Page::Tools(0) => "page.session",
            Page::Tools(1) => "page.takes",
            Page::Tools(2) => "page.clip",
            Page::Tools(3) => "page.midi",
            Page::Tools(crate::studio::touch::board::KEYS) => "page.keys",
            Page::Tools(5) => "page.inserts",
            Page::Tools(6) => "page.sound",
            Page::Tools(7) => "guide.help",
            Page::Tools(8) => "page.time",
            Page::Tools(9) => "page.launcher",
            Page::Tools(10) => "page.automation",
            Page::Tools(11) => "page.modular",
            Page::Tools(_) => "page.modulation",
        })
    }
    /// The module of the patch that the pointer or the focus is on.
    pub(in crate::studio) fn help_node(&self, keys: bool) -> Place {
        let none = || Place::topic("page.modular");
        let Some(p) = self.patch_shown() else {
            return none();
        };
        let c = &self.patch;
        if let Some(popup) = &c.popup {
            let kind = popup.kind().map(|k| Place::topic(Thing::Module(k).id()));
            return kind.unwrap_or_else(|| Place::topic("panel.modules"));
        }
        let spot = match keys {
            true => c.focus.filter(|_| c.panel.is_none()).map(|id| (id, c.at)),
            false => match c.hover {
                Some(Node::In(id, i)) => Some((id, At::In(i))),
                Some(Node::Out(id, i)) => Some((id, At::Out(i))),
                Some(Node::Knob(id, i)) => Some((id, At::Knob(i))),
                Some(Node::Step(id, i)) => Some((id, At::Step(i))),
                Some(Node::Node(id) | Node::Curve(id) | Node::Point(id, _) | Node::Pad(id)) => {
                    Some((id, At::Body))
                }
                _ => None,
            },
        };
        let Some((id, at)) = spot else { return none() };
        match p.node(id) {
            Some(node) => Self::help_part(node, at),
            None => none(),
        }
    }
    /// The same for a socket or setting of a module.
    pub(in crate::studio) fn help_part(node: &crate::audio::modular::Node, at: At) -> Place {
        let info = node.kind.info();
        let name = match at {
            At::Body => None,
            At::In(i) => info.ins.get(i as usize).map(|p| p.name),
            At::Out(i) => info.outs.get(i as usize).map(|p| p.name),
            At::Knob(i) | At::Param(i) => info.params.get(i as usize).map(|p| p.name),
            At::Step(i) => {
                let i = crate::audio::modular::STEP_HEAD + i as usize;
                info.params.get(i).map(|p| p.name)
            }
        };
        Place {
            topic: Thing::Module(node.kind).id(),
            row: name.map(|n| setting_row(None, n)),
        }
    }
    /// The topic of a spot on the screen.
    pub(in crate::studio) fn help_of(&self, a: Action) -> Place {
        // The faders in front of a track belong to the arrangement.
        let head = matches!(a, Volume(_) | Pan(_) | Mute(_) | Solo(_)) && !self.layout.mixing();
        if head {
            return Place::topic("panel.track-head");
        }
        let known = self.parameter(a);
        if let Some(place) = known.and_then(|(o, p)| self.help_param(o, &p)) {
            // What the page says about a control of its own is closer than a
            // general word about its curve.
            if place.row.is_some() || !matches!(a, Tool(_)) {
                return place;
            }
        }
        let page = Place::topic;
        let command = |id: &str| of_command(commands::index(id));
        match a {
            Action::Command(i) | Action::Step(i) => of_command(i as usize),
            Tool(i) => self.help_tool(i),
            Tab(tab) => self.help_tab(tab),
            Action::Nest(part) => self.help_nest(part),
            Action::Device(part) => {
                let at = match part {
                    device::Part::Open(i) | device::Part::Power(i) => self.viewer.module(i),
                    device::Part::Scroll(_) | device::Part::Row => None,
                    _ => self.viewer.shown.first(),
                };
                let own = at.map(|s| page(Thing::Device(s.module.kind).id()));
                own.unwrap_or_else(|| page("page.devices".into()))
            }
            Action::Patch(patch::Part::Canvas | patch::Part::Popup) => self.help_node(false),
            Action::Patch(_) => match commands::action_at(a) {
                Some(i) => of_command(i),
                None => page("page.modular".into()),
            },
            Sway(part) => self.help_sway(part),
            Action::Cell(_) => match self.inst().map(|s| s.page) {
                Some(
                    InstrumentPage::Pads | InstrumentPage::Mixer | InstrumentPage::PadStretch,
                ) => self.help_pad(a),
                _ => page("page.sampler".into()),
            },
            Action::Sampler(sampler::Part::Strip(..)) => page("page.pads".into()),
            Action::Sampler(_) => page("page.sampler".into()),
            Action::Rows(_) => page("page.step-rows".into()),
            Roll(roll::Part::Velocity | roll::Part::Release) => page("page.velocity".into()),
            Roll(roll::Part::Feel) => page("page.expression".into()),
            Roll(roll::Part::Panel | roll::Part::Tools(_)) => page("page.note-tools".into()),
            Clip(..) | Left(..) | Right(..) | FadeIn(..) | FadeOut(..) => page("page.clips".into()),
            Mute(_) | Solo(_) if self.layout.mixing() => page("page.mixer".into()),
            Select(_) => page("panel.track-head".into()),
            Action::Arrange(part) => match part {
                arrange::Part::Time | arrange::Part::Edge(_) => page("page.arranger".into()),
                arrange::Part::Flags | arrange::Part::Flag(_) => page("page.markers".into()),
                arrange::Part::KeyMark(_) => page("page.key".into()),
                arrange::Part::Folder(_) | arrange::Part::Fold(_) => page("page.folders".into()),
                arrange::Part::Takes(_) => page("panel.take-lanes".into()),
                arrange::Part::Height(_) => page("panel.track-head".into()),
                arrange::Part::Strand(part) => page(self.help_strand(part).into()),
                arrange::Part::Block(..) => page("page.folders".into()),
                arrange::Part::Clear | arrange::Part::Field => page("page.arranger".into()),
            },
            Action::Seek | Previous | Next | ScrollUp | ScrollDown => page("page.arranger".into()),
            Action::Resize => command("view.dock-shorter"),
            Action::Project(_) => page("page.tabs".into()),
            Action::Pins(pins::Part::Button(i)) => of_command(i as usize),
            Action::Pins(_) => page("panel.pins".into()),
            Action::Start(part) => match part.command() {
                Some(id) => command(id),
                None => page("page.start".into()),
            },
            Action::Stock(part) => match part.command() {
                Some(id) => command(id),
                None => page("page.templates".into()),
            },
            Action::Window(part) => page(
                match part {
                    windows::Part::Panel | windows::Part::Pane(_) | windows::Part::Divider(_) => {
                        "page.windows"
                    }
                    _ => "panel.touch",
                }
                .into(),
            ),
            Inspect(_) => self.help_field(a),
            Action::Piano(_) => page("panel.piano".into()),
            Action::Curves(_) => page("panel.curves".into()),
            Action::Tables(_) => page("panel.wavetable".into()),
            Action::Hand(_) | Action::Carried(_) | Action::Touch(_) => self.help_line(a),
            Action::Event(_) => self.help_line(a),
            Grid(launch::Part::Comp(_) | launch::Part::Lanes) => page("panel.take-lanes".into()),
            Grid(launch::Part::Rail(..) | launch::Part::RailLabel(_)) => {
                page("panel.slot-automation".into())
            }
            Grid(launch::Part::Help) | Grid(launch::Part::Area) => page("page.launcher".into()),
            Action::Tempo(_) => page("page.tempo".into()),
            Strip(mixer::Part::Desk(_) | mixer::Part::Law) => page("page.cue".into()),
            Strip(mixer::Part::Select(n) | mixer::Part::Volume(n) | mixer::Part::Fold(n))
                if self.mixer.group(n as usize).is_some() =>
            {
                page("guide.stems-view".into())
            }
            Strip(mixer::Part::Cue(_) | mixer::Part::Side(_)) => page("page.cue".into()),
            Strip(mixer::Part::View(strips::View::Row(_) | strips::View::Edge)) => {
                page("page.mixer-lanes".into())
            }
            Master | Strip(_) if commands::action_at(a).is_none() => page("page.mixer".into()),
            Curve => page("page.automation".into()),
            ToggleFx(i) | Amount(i) | Feedback(i) | Mix(i) => {
                let lane = self.now.session.tracks.get(self.now.track).map(|t| &t.lane);
                let own = lane.and_then(|l| l.chain.get(i));
                page(own.map_or("page.devices".into(), |d| Thing::Insert(d.fx).id()))
            }
            Overlay(_) if self.desk.choices.is_some() => page("panel.choices".into()),
            Overlay(_) => page("panel.palette".into()),
            Action::Help(_) => page("guide.help".into()),
            Action::Library(part) => self.help_browser(part),
            a => match commands::action_at(a) {
                Some(i) => of_command(i),
                None => match a {
                    Roll(_) => page("page.piano".into()),
                    Wave(_) => page("page.audio-clip".into()),
                    Grid(_) => page("page.launcher".into()),
                    Auto(_) => page("page.automation".into()),
                    _ => self.help_page(),
                },
            },
        }
    }
    /// A setting of the project, which knows the sort of a container.
    fn help_param(&self, owner: Owner, p: &Param) -> Option<Place> {
        if let (Owner::Track(i) | Owner::Clip(i, _), Param::Rig(k)) = (owner, p.inmost()) {
            let mut lane = &self.now.session.tracks.get(i)?.lane;
            let mut p = p.base();
            while let Param::Within { cell, param } = p {
                lane = &lane.rig.as_ref()?.cell(*cell)?.lane;
                p = param;
            }
            let rig = lane.rig.as_ref()?;
            let name = rig.specs().get(*k as usize).map(|s| s.name);
            return Some(Place {
                topic: Thing::Container(rig.kind).id(),
                row: name.map(|n| setting_row(None, n)),
            });
        }
        of_param(p)
    }
    /// A part of the list of devices, or of the page of a container.
    fn help_nest(&self, part: Nested) -> Place {
        let list = || Place::topic("page.device-list");
        match part {
            Nested::List | Nested::Fold(_) => list(),
            Nested::Do(b) => of_command(commands::index(b.command())),
            Nested::Row(i) | Nested::Power(i) => {
                let rows = self.tree();
                rows.get(i)
                    .and_then(|r| self.help_row(r))
                    .unwrap_or_else(list)
            }
            Nested::Gap(_) => of_command(commands::index("row.after")),
            Nested::Tool(_, t) => of_command(commands::index(t.command())),
            Nested::Card(i) => {
                let row = self.plan().rows.into_iter().nth(i);
                row.and_then(|r| self.help_row(&r))
                    .unwrap_or_else(|| Place::topic("page.devices"))
            }
            Nested::PadAdd => Place::topic("container.Pads"),
            Nested::Pad => self.help_corners(),
            // Level, place and mute are known as settings. The rest is here.
            Nested::Strip(i, knob) => {
                let item = self.strips().get(i).map(|s| s.item.1);
                let layer = match item {
                    Some(Item::Module(_)) => Thing::Device(Sound::Layer).id(),
                    Some(Item::Notes(_)) => Thing::NoteFx(notefx::Kind::Layer).id(),
                    _ => {
                        let label = if knob == Knob::Solo { "Solo" } else { "Layer" };
                        let c = controls::find(controls::Sheet::Container, "Layer", label);
                        let page = || Place::topic("page.container");
                        return c.map_or_else(page, |c| Place::row("page.container", c.id()));
                    }
                };
                match knob {
                    Knob::Solo => Place::row(layer, setting_row(None, "Solo")),
                    _ => Place::topic(layer),
                }
            }
        }
    }
    /// The square with a sound at every corner.
    fn help_corners(&self) -> Place {
        let of = |p: Param| self.help_param(Owner::Track(self.now.track), &p);
        let own = self.corners().and_then(|[x, _]| of(x));
        own.unwrap_or_else(|| Place::topic("page.container"))
    }
    /// What a row of the list of devices stands for.
    fn help_row(&self, r: &Row) -> Option<Place> {
        let l = self.lane_at(r.way).ok()?;
        let q = l.sequence.as_ref();
        let thing = match r.item {
            Item::Notes(id) => {
                let at = auto::note_ids(l).iter().position(|x| *x == id)?;
                Thing::NoteFx(q?.fx.get(at)?.kind)
            }
            Item::Module(id) | Item::Chain(id, _) => {
                Thing::Device(l.sound.module(l.sound.index_of(id)?)?.kind)
            }
            Item::Insert(i) => Thing::Insert(l.chain.get(i)?.fx),
            Item::Rig | Item::Cell(_) => Thing::Container(l.rig.as_ref()?.kind),
            Item::Instrument => match q.and_then(|q| q.patch.as_ref()) {
                Some(p) => Thing::Instrument(p.kind),
                None => return Some(Place::topic("page.midi")),
            },
            Item::Player(_) | Item::Plugin => return Some(Place::topic("page.plugins")),
            Item::Patch => return Some(Place::topic("page.modular")),
        };
        Some(Place::topic(thing.id()))
    }
    /// A part of the browser.
    fn help_browser(&self, part: browser::Part) -> Place {
        use browser::Part as B;
        let b = &self.browser;
        if b.form.is_some() {
            // Whatever is typed there, and its two buttons.
            return Place::topic("panel.preset-form");
        }
        if let Some(i) = commands::action_at(Action::Library(part)) {
            return of_command(i);
        }
        Place::topic(match part {
            _ if b.inside.is_some() => "page.project-inside",
            B::Column(_) | B::Value(..) => "panel.browser-filters",
            _ if b.goal.is_some() => "page.presets",
            _ if b.seat.is_some() => "page.devices",
            _ if self.browser_over() => "panel.browser-window",
            _ => "page.browser",
        })
    }
    /// A control of a tool page.
    fn help_tool(&self, i: usize) -> Place {
        let Some(t) = self.panel.tools.get(i) else {
            return self.help_page();
        };
        if self.tab == Page::Tools(7) {
            let id = commands::QUICK.get(i).copied().unwrap_or("go.help");
            return of_command(commands::index(id));
        }
        let Some(sheet) = self.sheet() else {
            return self.help_page();
        };
        // The device, effect or modulator that the page is about, where its
        // own settings are drawn.
        let subject = self.help_subject(sheet);
        let row = |topic: String| Place::row(topic, setting_row(None, &t.label));
        let Some(c) = controls::find(sheet, t.group, &t.label) else {
            return subject.map_or_else(|| self.help_page(), row);
        };
        match pages::of_control(&c) {
            Some("page.pads") => self.help_pad(Tool(i)),
            Some(topic) if c.named() => match c.alias().and_then(|id| registry().find(id)) {
                // Where it stands for an action, the page still tells about it.
                Some(_) | None => Place::row(topic, c.id()),
            },
            Some(topic) => match subject.filter(|_| sheet == controls::Sheet::NoteFx) {
                Some(subject) if t.group.contains("ettings") => row(subject),
                _ => Place::row(topic, c.id()),
            },
            None => match (sheet, subject) {
                (controls::Sheet::Instrument, Some(topic)) => {
                    Place::row(topic, setting_row(Some(t.group), &t.label))
                }
                (_, Some(topic)) => row(topic),
                _ => Place::topic(pages::of_sheet(sheet)),
            },
        }
    }
    /// The topic of the thing whose settings a page shows.
    fn help_subject(&self, sheet: controls::Sheet) -> Option<String> {
        use controls::Sheet as S;
        let thing = match sheet {
            S::Sound => Thing::Device(self.sound_at().1?.kind),
            S::NoteFx => Thing::NoteFx(self.note_device()?.device.kind),
            S::Modulators => Thing::Modulator(self.sway_chosen()?.kind),
            S::Instrument => Thing::Instrument(self.inst()?.patch.kind),
            S::Container => Thing::Container(self.container()?.1.kind),
            _ => return None,
        };
        Some(thing.id())
    }
    /// The sound on the chosen pad, for the knobs that shape it.
    fn help_pad(&self, a: Action) -> Place {
        let page = Place::topic("page.pads");
        let Some(s) = self
            .inst()
            .filter(|s| s.patch.kind == instruments::Kind::Drums)
        else {
            return page;
        };
        let pad = match a {
            Action::Cell(i) => i,
            _ => s.pad,
        };
        let label = match a {
            Tool(i) => self.panel.tools.get(i).map(|t| (t.group, t.label.as_str())),
            _ => None,
        };
        let knob = |(group, label): (&str, &str)| {
            group == "Character" || group == "Sound" && !matches!(label, "Tune" | "Decay")
        };
        let topic = drum(s.patch, pad).map(|t| t.id());
        match (label, topic) {
            (Some(l), Some(t)) if knob(l) => Place::row(t, setting_row(None, l.1)),
            (Some((group, label)), _) => {
                let c = controls::find(controls::Sheet::Instrument, group, label);
                c.map_or(page, |c| Place::row("page.pads", c.id()))
            }
            (None, Some(t)) => Place::topic(t),
            _ => page,
        }
    }
    fn help_sway(&self, part: modulation::Part) -> Place {
        use modulation::Part as S;
        let chip = |id: u16| {
            let owner = self.sway_owner()?;
            let all = crate::audio::modulation::all(&self.now.session, owner)?;
            let m = all.get(id)?;
            Some(Place::topic(Thing::Modulator(m.kind).id()))
        };
        let own = match part {
            S::Chip(id) => chip(id),
            S::Handle(_) => Some(Place::topic("panel.assigning")),
            S::Picture | S::Kind | S::Open => {
                let m = self.sway_chosen();
                m.map(|m| Place::topic(Thing::Modulator(m.kind).id()))
            }
            S::Line(_) | S::Amount(_) | S::Switch(_) | S::Drop(_) | S::Cell(..) => {
                Some(Place::topic("page.modulation"))
            }
            _ => None,
        };
        own.unwrap_or_else(|| Place::topic("panel.modulators"))
    }
    /// A row of the inspector: the thing behind it, or the panel.
    fn help_field(&self, a: Action) -> Place {
        let panel = Place::topic("panel.inspector");
        if let Inspect(inspector::Part::Dial(..)) = a {
            return Place::topic("panel.histograms");
        }
        let Inspect(inspector::Part::Row(n)) = a else {
            return match commands::action_at(a) {
                Some(i) => of_command(i),
                None => panel,
            };
        };
        let Some(row) = self.inspector.rows.get(n) else {
            return panel;
        };
        use inspector::Field as F;
        let lane = self.now.session.tracks.get(self.now.track).map(|t| &t.lane);
        let topic = |t: Thing| Place::topic(t.id());
        match row.field {
            F::Instrument | F::Preset => {
                let patch = lane.and_then(|l| l.sequence.as_ref()?.patch.as_ref());
                patch.map_or(panel, |p| topic(Thing::Instrument(p.kind)))
            }
            F::Module(id) => {
                let at = lane.and_then(|l| {
                    let i = l.sound.index_of(id)?;
                    l.sound.module(i)
                });
                at.map_or(panel, |m| topic(Thing::Device(m.kind)))
            }
            F::Player(i) => {
                let fx = lane.and_then(|l| l.sequence.as_ref()?.fx.0.get(i));
                fx.map_or(panel, |d| topic(Thing::NoteFx(d.kind)))
            }
            F::Modulator(_) => Place::topic("panel.modulators"),
            F::Spread(..) | F::Histograms | F::Seed => Place::topic("panel.histograms"),
            F::Patch => Place::topic("page.modular"),
            F::Plugin | F::Knob(..) => Place::topic("page.plugins"),
            F::Device | F::Power | F::Amount => {
                let own = lane.and_then(|l| l.chain.get(self.device_at()));
                own.map_or(panel, |d| topic(Thing::Insert(d.fx)))
            }
            F::Sound => Place::topic("page.devices"),
            F::Range | F::Dice => Place::topic("page.random-ranges"),
            F::Ear(_) | F::Listener(_) => Place::topic("guide.listening"),
            F::Input | F::Output | F::Source | F::Kind | F::Heard | F::Monitor => {
                Place::topic("panel.track-ports")
            }
            _ => panel,
        }
    }
}
/// The drum that a pad plays, if it plays one.
fn drum(p: &instruments::Patch, pad: usize) -> Option<Thing> {
    let engine = p.at(instruments::pad_place(pad.min(instruments::PADS - 1), 0));
    Some(match p.pad_model(pad) {
        0 => Thing::Pad(engine as usize % instruments::ENGINES.len()),
        n => Thing::Voice(n),
    })
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! The pointer on the list of devices and on the mixer of a container, and the
//! lists that new devices are chosen from.
use super::{
    cards::Tool,
    edits::{title, New, Place, Where},
    page::Knob,
    tree::{Family, Row},
    *,
};
use crate::{
    audio::{
        automation as auto, instruments,
        sound::{catalog, nest::Spot, Kind as Sound},
    },
    session::{
        notefx::Kind as Note,
        rig::{Berth, Kind as Rig},
    },
};
use lists::Scope;
use palette::{Entry, Pick};

/// Parts of the list and of the container pages that take the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The list itself, beside its rows.
    List,
    Row(usize),
    Fold(usize),
    Power(usize),
    Do(Button),
    /// Something for the chain of the chosen pad.
    PadAdd,
    /// A strip of the small mixer, by the place of its layer.
    Strip(usize, Knob),
    /// The pad of a container with four corners.
    Pad,
    /// A card of the row of devices, by its place among the rows of the plan,
    /// one of its controls, and a gap between cards.
    Card(usize),
    Tool(usize, Tool),
    Gap(usize),
}
/// Keys below the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Add,
    Wrap,
    Unwrap,
    Remove,
    Layers,
}
impl Button {
    pub const ALL: [Self; 5] = [
        Self::Add,
        Self::Wrap,
        Self::Unwrap,
        Self::Remove,
        Self::Layers,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Add => "Add",
            Self::Wrap => "Wrap",
            Self::Unwrap => "Unwrap",
            Self::Remove => "Remove",
            Self::Layers => "To all",
        }
    }
    /// The action that it stands for.
    pub fn command(self) -> &'static str {
        match self {
            Self::Add => "tree.add",
            Self::Wrap => "tree.wrap",
            Self::Unwrap => "tree.unwrap",
            Self::Remove => "tree.remove",
            Self::Layers => "nest.value-layers",
        }
    }
    pub fn about(self) -> &'static str {
        match self {
            Self::Add => "Add a device or container behind the chosen one",
            Self::Wrap => "Put the chosen devices into a container",
            Self::Unwrap => "Put what is in the container in its place",
            Self::Remove => "Remove the chosen devices",
            Self::Layers => "Copy the value of the control in focus to all layers",
        }
    }
}
/// A row on its way to another place.
pub struct Held {
    row: usize,
    from: (f32, f32),
    twice: bool,
    moved: bool,
    /// Where it would go: the place, the row it is drawn at, and whether that
    /// is before the row, in it, or behind it.
    pub to: Option<(Place, usize, Side)>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Before,
    Inside,
    Behind,
}
/// Which side of a row the pointer is on, by how far down it is in it and
/// whether something fits into what the row stands for, and beside it.
pub(super) fn side(share: f32, inside: bool, beside: bool) -> Option<Side> {
    Some(match (share, inside, beside) {
        (s, true, true) if s < 0.28 => Side::Before,
        (s, true, true) if s > 0.8 => Side::Behind,
        (_, true, _) => Side::Inside,
        (s, false, true) if s < 0.5 => Side::Before,
        (_, false, true) => Side::Behind,
        _ => return None,
    })
}

/// Everything that can be added, in the order that the list has it.
fn all() -> Vec<New> {
    let containers = [
        Sound::Chain,
        Sound::Layers,
        Sound::Selector,
        Sound::Corners,
        Sound::TwoWay,
        Sound::BandSplit,
        Sound::MidSide,
        Sound::LeftRight,
    ];
    let mut out = vec![New::Layer];
    out.extend(Rig::ALL.map(New::Rig));
    out.extend(containers.map(New::Module));
    let notes = Note::ALL.iter().copied();
    out.extend(notes.clone().filter(|k| k.holds()).map(New::Notes));
    out.push(New::Plugin);
    out.push(New::Instrument(None));
    out.extend(instruments::Kind::ALL.map(|k| New::Instrument(Some(k))));
    out.extend(notes.filter(|k| !k.holds()).map(New::Notes));
    let rest = catalog::FAMILIES.iter().flat_map(|f| f.1);
    let rest = rest.filter(|k| !containers.contains(k) && **k != Sound::Plugin);
    out.extend(rest.map(|k| New::Module(*k)));
    out
}
fn category(new: New) -> String {
    match new {
        New::Layer => "Chain".into(),
        New::Plugin => "Plug-in".into(),
        New::Rig(_) => "Instrument container".into(),
        New::Instrument(_) => "Instrument".into(),
        New::Notes(k) if k.holds() => "Note container".into(),
        New::Notes(_) => "Note effect".into(),
        New::Module(k) => match catalog::family(k) {
            _ if holds(k) => "Effect container".into(),
            f => catalog::FAMILIES[f].0.into(),
        },
    }
}
fn holds(k: Sound) -> bool {
    k.splits()
}
fn about(new: New) -> &'static str {
    match new {
        New::Layer => "One more chain in the container around the chosen device",
        New::Rig(k) => match k {
            Rig::Chain => "One instrument with devices of its own around it",
            Rig::Layers => "Several instruments play the same notes together",
            Rig::Selector => "Each note goes to one of several instruments",
            Rig::Corners => "Four instruments mixed by a point on a pad",
            Rig::Pads => "Chains on pads of the drum machine, with any instrument",
            Rig::Replacer => "Peaks of the sound of this track strike another instrument",
        },
        New::Module(k) => match k {
            Sound::Chain => "Devices mixed as one, with a dry and a wet part and a gain",
            Sound::Layers => "Chains side by side, each with level, pan, mute and solo",
            Sound::Selector => "One of several chains, switched without a click",
            Sound::Corners => "Four chains mixed by a point on a pad",
            Sound::TwoWay => "Low and high band, each with a chain",
            Sound::BandSplit => "Low, middle and high band, each with a chain",
            Sound::MidSide => "Middle and sides, each with a chain",
            Sound::LeftRight => "Left and right, each with a chain",
            Sound::Receiver => "Brings the sound of another track or bus in here",
            _ => "Sound device",
        },
        New::Notes(k) => match k {
            Note::Layers => "Note effects side by side, whose notes play together",
            Note::Selector => "Each note goes through one of several chains",
            Note::Group => "Note effects as one, with a velocity for all",
            Note::Receiver => "Brings the notes of another track in here",
            _ => "Note effect ahead of the instrument",
        },
        New::Plugin => "A plug-in from a file, which you choose next",
        New::Instrument(_) => "A new layer with it, or in place of the chosen instrument",
    }
}

impl Studio {
    /// The state of the list, for its drawing.
    pub fn nested(&self) -> &Nest {
        &self.nest
    }
    /// The card of the chosen device in the row, as the signal goes.
    pub fn chosen_card(&self) -> Option<usize> {
        self.card_at(&self.plan())
    }
    /// What was chosen in the list, once something was.
    pub(in crate::studio) fn tree_cursor(&self) -> Option<Item> {
        let (way, item) = self
            .nest
            .cursor
            .filter(|_| self.nest.of == self.now.track)?;
        (way == self.way()).then_some(item)
    }
    /// The list has the keys now.
    pub(in crate::studio) fn tree_ready(&self) -> bool {
        self.nest.focus && !self.nest.cards && self.on_devices()
    }
    pub fn tree_enter(&mut self) -> Result<()> {
        ensure!(!self.now.session.tracks.is_empty(), commands::NO_TRACKS);
        self.action(Action::Tab(Tab::Devices))?;
        self.focus_panel();
        (self.nest.focus, self.nest.cards) = (true, false);
        // Panels at the side stay, and give the keys away.
        self.browser_make_way()?;
        self.browser.keys = false;
        self.browser_takes_keys();
        self.tree_say();
        if self.status.is_empty() {
            self.status = NOTHING.into();
        }
        Ok(())
    }
    pub fn tree_leave(&mut self) -> Result<()> {
        self.nest.focus = false;
        self.status = "Keys go to the arrangement".into();
        self.arrange.focus = true;
        Ok(())
    }
    /// A step through the list from any page. Pages of devices follow it.
    pub fn nest_walk(&mut self, step: impl Fn(&mut Self) -> Result<()>) -> Result<()> {
        self.nest_follow_page();
        let page = self.tab;
        let before = self.nest.cursor;
        step(self)?;
        if let (Tab::Tools(3 | 6), Some(row)) = (page, self.chosen_device()) {
            if self.nest.cursor != before {
                let status = std::mem::take(&mut self.status);
                self.nest_show(&row)?;
                self.status = status;
            }
        }
        Ok(())
    }
    /// What the drawing needs to know about a row that is on its way.
    pub fn tree_drop(&self) -> Option<(usize, Side)> {
        if let Some(drag::Mark::List(i, side)) = self.carrying().filter(|o| o.to.is_ok()).map(|o| o.mark) {
            return Some((i, side));
        }
        let h = self.nest.held.as_ref().filter(|h| h.moved)?;
        h.to.map(|t| (t.1, t.2))
    }
    pub(in crate::studio) fn nest_press(
        &mut self,
        part: Part,
        h: Hit,
        x: f32,
        y: f32,
    ) -> Result<()> {
        match part {
            Part::List => (self.nest.focus, self.nest.cards) = (true, false),
            Part::Fold(i) => {
                (self.nest.focus, self.nest.cards) = (true, false);
                self.tree_turn(i);
            }
            Part::Power(i) => {
                let row = self.tree().get(i).context(NOTHING)?.clone();
                (self.nest.focus, self.nest.cards) = (true, false);
                self.nest_switch(vec![row])?;
            }
            // On other pages a row leads to its device.
            Part::Row(i) if self.tab != Tab::Devices => {
                let row = self.tree().get(i).context(NOTHING)?.clone();
                self.nest_show(&row)?;
            }
            Part::PadAdd => self.pad_fill()?,
            Part::Row(i) => {
                let rows = self.tree();
                let row = rows.get(i).context(NOTHING)?;
                (self.nest.focus, self.nest.cards) = (true, false);
                let from = self.tree_at(&rows);
                let from = (rows[from].way, rows[from].item);
                let twice = self.wave.twice();
                let picked = self.tree_picked(&rows);
                let shift = self.midi.roll.mods.shift;
                // Several that are chosen stay so while they are dragged.
                if shift || !(picked.len() > 1 && picked.contains(&i)) {
                    self.tree_go(row.way, row.item);
                    self.nest.anchor = shift.then_some(self.nest.anchor.unwrap_or(from));
                }
                self.tree_say();
                self.nest.held = Some(Held {
                    row: i,
                    from: (x, y),
                    twice,
                    moved: false,
                    to: None,
                });
            }
            Part::Do(b) => {
                (self.nest.focus, self.nest.cards) = (true, false);
                match b {
                    Button::Add => self.nest_list(Where::Behind)?,
                    Button::Wrap => self.nest_list(Where::Around)?,
                    Button::Unwrap => self.nest_unwrap()?,
                    Button::Remove => self.nest_delete()?,
                    Button::Layers => self.value_to_layers()?,
                }
            }
            Part::Strip(i, k) => self.strip_press(i, k, h, x, y)?,
            Part::Pad => self.corner_press(h, x, y)?,
            Part::Card(i) => self.carry_press(i, (x, y))?,
            Part::Tool(i, t) => self.card_tool(i, t)?,
            Part::Gap(i) => self.card_gap_press(i)?,
        }
        Ok(())
    }
    pub(in crate::studio) fn nest_secondary(&mut self, part: Part) -> Result<()> {
        match part {
            Part::Row(i) => {
                let rows = self.tree();
                let row = rows.get(i).context(NOTHING)?;
                self.nest_show(row)
            }
            Part::Power(i) => {
                let row = self.tree().get(i).context(NOTHING)?.clone();
                (self.nest.focus, self.nest.cards) = (true, false);
                let off = row.off;
                self.rows_rest(&[row], !off)
            }
            Part::Strip(i, k) => self.strip_reset(i, k),
            _ => Ok(()),
        }
    }
    /// True while something of these is dragged.
    pub(in crate::studio) fn nest_motion(&mut self, x: f32, y: f32) -> bool {
        if self.carry_motion(x, y) {
            return true;
        }
        match self.turn_motion(x, y) {
            Ok(true) => return true,
            Ok(false) => {}
            Err(e) => {
                self.nest.turn = None;
                self.status = format!("{e:#}");
                return true;
            }
        }
        let Some(mut h) = self.nest.held.take() else {
            return false;
        };
        h.moved |= (x - h.from.0).abs().max((y - h.from.1).abs()) >= 5.;
        if h.moved {
            h.to = self.nest_drop(h.row, x, y);
        }
        self.nest.held = Some(h);
        true
    }
    pub(in crate::studio) fn nest_release(&mut self) -> Result<()> {
        self.nest.turn = None;
        if self.nest.carry.is_some() {
            return self.carry_release();
        }
        let Some(h) = self.nest.held.take() else {
            return Ok(());
        };
        let rows = self.tree();
        if !h.moved {
            if h.twice {
                let row = rows.get(h.row).context(NOTHING)?.clone();
                return self.nest_show(&row);
            }
            // A click among several chooses the one.
            if let Some(r) = rows.get(h.row).filter(|_| !self.midi.roll.mods.shift) {
                self.tree_go(r.way, r.item);
            }
            return Ok(());
        }
        let Some((to, ..)) = h.to else {
            self.status = "It does not fit there".into();
            return Ok(());
        };
        let rows = self.chosen_devices();
        self.nest_carry(rows, to)
    }
    /// What a held row would do where the pointer is.
    fn nest_drop(&self, held: usize, x: f32, y: f32) -> Option<(Place, usize, Side)> {
        let hit = self.hits.iter().find_map(|h| match h.action {
            Action::Nest(Part::Row(i)) => {
                let in_x = x >= h.x - 40. && x < h.x + h.w + 40.;
                (in_x && y >= h.y && y < h.y + h.h).then_some((i, (y - h.y) / h.h))
            }
            _ => None,
        });
        let (i, share) = hit?;
        let rows = self.tree();
        let (own, over) = (rows.get(held)?, rows.get(i)?);
        let picked = self.tree_picked(&rows);
        let within = |k: usize| {
            // Not into itself.
            let depth = rows[k].depth;
            i == k || i > k && rows[k + 1..=i].iter().all(|r| r.depth > depth)
        };
        if picked.iter().any(|&k| within(k)) {
            return None;
        }
        let family = own.item.family();
        let inside = self.nest_end(family, over, true);
        let beside = |behind: bool| self.nest_near(family, over, behind);
        let side = side(share, inside.is_some(), beside(false).is_some())?;
        let to = match side {
            Side::Inside => inside,
            Side::Before => beside(false),
            Side::Behind => beside(true),
        };
        Some((to?, i, side))
    }
    /// The place right before or behind a row, for devices of a family.
    pub(in crate::studio) fn nest_near(&self, family: Family, row: &Row, behind: bool) -> Option<Place> {
        let l = self.lane_at(row.way).ok()?;
        let more = usize::from(behind);
        match (family, row.item) {
            (Family::Modules, Item::Module(id)) => {
                let s = l.sound.spot(l.sound.index_of(id)?)?;
                let layers = s
                    .home
                    .and_then(|(id, _)| l.sound.module(l.sound.index_of(id)?));
                if layers.is_some_and(|m| m.kind.layered()) && !self.layer_moves() {
                    return None;
                }
                Some(Place::Module(
                    row.way,
                    Spot {
                        at: s.at + more,
                        ..s
                    },
                ))
            }
            // The first place behind an instrument is the first of all.
            (Family::Modules, Item::Instrument | Item::Rig | Item::Patch) => {
                Some(Place::Module(row.way, Spot { home: None, at: 0 }))
            }
            (Family::Notes, Item::Notes(id)) => {
                let mut l = l.clone();
                auto::settle_notes(&mut l);
                let all = &l.sequence.as_ref()?.fx;
                let b = all.berth(id)?;
                let layers = b.home.and_then(|id| all.get(all.place(id)?));
                if layers.is_some_and(|d| d.kind.layered()) && !self.layer_moves() {
                    return None;
                }
                Some(Place::Notes(
                    row.way,
                    Berth {
                        at: b.at + more,
                        ..b
                    },
                ))
            }
            (Family::Notes, Item::Instrument | Item::Rig | Item::Player(_)) => {
                let at = l.sequence.as_ref()?.fx.0.len();
                Some(Place::Notes(row.way, Berth { home: None, at }))
            }
            (Family::Cells, Item::Cell(id)) => {
                let at = l.rig.as_ref()?.index(id)? + more;
                Some(Place::Cell(row.way, at))
            }
            (Family::Inserts, Item::Insert(i)) => Some(Place::Insert(i + more)),
            (Family::Players, Item::Player(i)) => Some(Place::Player(row.way, i + more)),
            (Family::Players, Item::Instrument | Item::Plugin) => {
                Some(Place::Player(row.way, l.players.len()))
            }
            _ => None,
        }
    }
    /// What is chosen is a layer, which goes between others of its kind.
    fn layer_moves(&self) -> bool {
        let row = self.chosen_device();
        row.is_some_and(|r| match r.item {
            Item::Module(id) | Item::Notes(id) => self.is_layer(r.way, r.item, id),
            _ => false,
        })
    }
    /// Scroll the list. False if the pointer is elsewhere.
    pub(in crate::studio) fn nest_wheel(&mut self, x: f32, y: f32, up: f32) -> bool {
        let inside = |h: &&Hit| x >= h.x && x < h.x + h.w && y >= h.y && y < h.y + h.h;
        let list = |h: &Hit| h.action == Action::Nest(Part::List);
        if !self.hits.iter().filter(inside).any(list) {
            return false;
        }
        let count = self.tree().len();
        let last = count.saturating_sub(self.nest.fits.get());
        let to = self.nest.scroll as i64 - up.signum() as i64 * 2;
        self.nest.scroll = to.clamp(0, last as i64) as usize;
        true
    }

    // ------------------------------------------------------------------- lists

    /// Open the list of everything that can be added there.
    pub fn nest_list(&mut self, to: Where) -> Result<()> {
        self.editable()?;
        ensure!(!self.now.session.tracks.is_empty(), commands::NO_TRACKS);
        self.nest_follow_page();
        if to == Where::Around {
            self.nest_wraps(false)?;
        }
        self.nest.wants = to;
        self.show_list(Scope::Devices)
    }
    /// The device whose page is in front.
    pub(in crate::studio) fn page_device(&self) -> Option<(Way, Item)> {
        let item = match self.tab {
            Tab::Tools(6) if self.sound_bus().is_none() => Item::Module(self.sound_at().1?.id),
            Tab::Tools(3) => {
                let ids = auto::note_ids(self.lane()?);
                Item::Notes(*ids.get(self.fx_at()?)?)
            }
            _ => return None,
        };
        Some((self.way(), item))
    }
    /// Commands on the page of a device are about that device.
    pub(in crate::studio) fn nest_follow_page(&mut self) {
        let page = self.page_device();
        if let Some((way, item)) = page.filter(|_| self.nest.cursor != page) {
            self.tree_go(way, item);
        }
    }
    /// Whether what is chosen, or on the page in front, is or has a container
    /// around it.
    pub(in crate::studio) fn nest_unwraps(&self, page: bool) -> bool {
        if self.on_bus() {
            return self.bus_holder().is_some();
        }
        let rows = self.tree();
        let at = match self.page_device().filter(|_| page) {
            None => self.tree_at(&rows),
            Some(on) => match rows.iter().position(|r| (r.way, r.item) == on) {
                Some(at) => at,
                // Only what is in a container can be folded away.
                None => return true,
            },
        };
        self.nest_holder(&rows, at).is_some()
    }
    /// Whether there is a container that can take what is chosen, or what is on
    /// the page in front.
    pub(in crate::studio) fn nest_wraps(&self, page: bool) -> Result<()> {
        if self.on_bus() {
            return Ok(());
        }
        let row = || self.chosen_devices().into_iter().next();
        let page = self.page_device().filter(|_| page);
        let (way, item) = match page.or_else(|| row().map(|r| (r.way, r.item))) {
            Some(on) => on,
            None => anyhow::bail!(NOTHING),
        };
        match item {
            Item::Chain(..) => anyhow::bail!("Choose what is in this chain, or the whole container"),
            Item::Patch => anyhow::bail!("The patch of a track has its place. Choose other devices"),
            Item::Insert(_) => anyhow::bail!("This device has its place. Choose others"),
            Item::Module(id) | Item::Notes(id) if self.is_layer(way, item, id) => {
                anyhow::bail!("Choose what is in this layer, or the whole container")
            }
            _ => Ok(()),
        }
    }
    pub(super) fn nest_offers(&self) -> Vec<New> {
        let to = self.nest.wants;
        if self.on_bus() {
            let fits = |n: &New| match n {
                New::Module(k) => to != Where::Around || holds(*k),
                New::Plugin => to == Where::Behind,
                _ => false,
            };
            return all().into_iter().filter(fits).collect();
        }
        if to != Where::Around {
            return all();
        }
        let family = self.chosen_device().map(|r| r.item.family());
        let fits = |n: &New| match (n, family) {
            (New::Module(k), Some(Family::Modules)) => holds(*k),
            (New::Notes(k), Some(Family::Notes)) => k.holds(),
            (New::Rig(k), Some(Family::Cells | Family::Single | Family::Players)) => !k.beside(),
            _ => false,
        };
        all().into_iter().filter(fits).collect()
    }
    pub(in crate::studio) fn nest_entries(&self, why: Option<&'static str>) -> Vec<Entry> {
        let to = self.nest.wants;
        let line = |(i, new): (usize, New)| Entry {
            name: title(new).into(),
            category: category(new),
            about: about(new).into(),
            keys: String::new(),
            why: why.or_else(|| {
                let track = !self.on_bus();
                track.then(|| self.nest_refusal(new, to)).flatten()
            }),
            pick: Pick::Listed(Scope::Devices, i),
        };
        self.nest_offers()
            .into_iter()
            .enumerate()
            .map(line)
            .collect()
    }
    /// The row to begin on: a device of the family that is chosen.
    pub(in crate::studio) fn nest_start(&self) -> usize {
        let Some(row) = self.chosen_device() else {
            return 0;
        };
        let offers = self.nest_offers();
        let at = offers.iter().position(|n| {
            matches!(
                (row.item.family(), n),
                (Family::Modules, New::Module(_))
                    | (Family::Notes, New::Notes(_))
                    | (Family::Cells, New::Rig(_))
            )
        });
        at.unwrap_or(0)
    }
    pub(in crate::studio) fn nest_run(&mut self, n: usize) -> Result<()> {
        let new = *self
            .nest_offers()
            .get(n)
            .context("This is no longer available")?;
        let to = self.nest.wants;
        let page = self.tab;
        self.nest_add(new, to)?;
        if new == New::Plugin || self.on_bus() {
            return Ok(());
        }
        // From a page of devices, the new one is shown there.
        if let (Tab::Tools(3 | 6), Some(row)) = (page, self.chosen_device()) {
            let status = std::mem::take(&mut self.status);
            self.nest_show(&row)?;
            self.status = status;
        }
        Ok(())
    }
    /// Footer text for a part.
    pub fn nest_about(&self, part: Part) -> String {
        let row = |i: usize| self.tree().get(i).map_or(String::new(), |r| r.name.clone());
        match part {
            Part::List => "Devices in the order the sound takes. The wheel scrolls".into(),
            Part::Row(i) if self.tab != Tab::Devices => format!("{}: open its page", row(i)),
            Part::Row(i) => {
                // The key as it is now, if there is one.
                let key = commands::registry().find("nest.focus");
                let key = key.and_then(|k| self.desk.map.keys(k).first());
                let key = key.map(|k| format!(". {k} gives the list the keys"));
                format!(
                    "{}: drag to move, twice opens it{}",
                    row(i),
                    key.unwrap_or_default()
                )
            }
            Part::Fold(i) => format!("Show or hide what is in {}", row(i)),
            Part::Power(i) => format!("Turn {} on or off", row(i)),
            Part::Do(b) => b.about().into(),
            Part::PadAdd => "Give this pad a chain, or put one more device into it".into(),
            Part::Strip(i, k) => {
                let name = self.strips().into_iter().nth(i).map(|s| s.name);
                let name = name.unwrap_or_default();
                match k {
                    Knob::Name => format!("{name}: click to choose"),
                    Knob::Level => format!("{name}: drag the level, right-click resets"),
                    Knob::Pan => format!("{name}: drag the place, right-click centres it"),
                    Knob::Mute => format!("{name}: mute"),
                    Knob::Solo => format!("{name}: solo"),
                }
            }
            Part::Pad => "Drag to mix the four corners".into(),
            Part::Card(_) | Part::Tool(..) | Part::Gap(_) => self.card_about(part),
        }
    }
    /// The address behind a part, to be automated or modulated.
    pub(in crate::studio) fn nest_param(&self, part: Part) -> Option<(auto::Owner, Param)> {
        let owner = self.nest_owner();
        match part {
            Part::Strip(i, k) => self.strip_param(i, k).map(|p| (owner, p)),
            _ => None,
        }
    }
    /// Keep the chosen row in view.
    pub(in crate::studio) fn tree_tick(&mut self) {
        let tracks = self.now.session.tracks.len();
        if std::mem::replace(&mut self.nest.tracks, tracks) != tracks {
            // Others have these places now.
            self.nest.folds.clear();
        }
        if self.tab != Tab::Devices || self.nest.held.is_some() {
            return;
        }
        let rows = self.tree();
        let at = self.tree_at(&rows);
        let fits = self.nest.fits.get().max(1);
        let now = (self.now.track, self.nest.cursor);
        if self.nest.seen != Some(now) {
            self.nest.seen = Some(now);
            let low = (at + 1).saturating_sub(fits);
            self.nest.scroll = self.nest.scroll.clamp(low, at);
        }
        self.nest.scroll = self.nest.scroll.min(rows.len().saturating_sub(fits));
    }
}

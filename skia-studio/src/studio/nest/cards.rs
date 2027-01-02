// SPDX-License-Identifier: GPL-3.0-or-later
//! The row of devices worked in place: which card has the keys, what the
//! controls of a card do, and the gaps that something new goes into. What is
//! chosen is the same in the row and in the list beside it.
use super::{
    row::{Gap, Plan, Seat},
    tree::{Family, Item, Row},
    *,
};
use crate::audio::sound::Patch;

/// A control on a card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Power,
    Fold,
    Replace,
    Twin,
    Name,
    Remove,
}
impl Tool {
    /// Those along the foot of a card, the most useful first.
    pub const FOOT: [Self; 4] = [Self::Replace, Self::Remove, Self::Twin, Self::Name];
    pub fn name(self) -> &'static str {
        match self {
            Self::Power => "Power",
            Self::Fold => "Fold",
            Self::Replace => "Replace",
            Self::Twin => "Duplicate",
            Self::Name => "Rename",
            Self::Remove => "Remove",
        }
    }
    /// The action that it stands for.
    pub fn command(self) -> &'static str {
        match self {
            Self::Power => "row.switch",
            Self::Fold => "row.fold",
            Self::Replace => "row.replace",
            Self::Twin => "row.duplicate",
            Self::Name => "row.rename",
            Self::Remove => "row.remove",
        }
    }
    pub fn about(self) -> &'static str {
        match self {
            Self::Power => "on or off",
            Self::Fold => "fold or unfold the card, or what the container holds",
            Self::Replace => "put another device in its place",
            Self::Twin => "put a copy behind it",
            Self::Name => "give it a name",
            Self::Remove => "take it away",
        }
    }
    /// Whether this card has it.
    pub fn on(self, r: &Row) -> bool {
        let single = r.item.family() == Family::Single;
        let chain = matches!(r.item, Item::Chain(..));
        match self {
            Self::Power => r.power,
            Self::Fold => !matches!(r.item, Item::Cell(_)) || r.folded.is_some(),
            Self::Replace => !chain,
            Self::Twin => !chain && !single,
            Self::Name => matches!(
                r.item,
                Item::Module(_) | Item::Notes(_) | Item::Rig | Item::Cell(_)
            ),
            Self::Remove => !chain,
        }
    }
}

/// A card by its place in the row, or by that of its module in the sound.
#[derive(Clone, Copy, Debug)]
pub enum On {
    Card(usize),
    Module(usize),
}

const GONE: &str = "This card is gone";

impl Studio {
    /// The card that has the keys, or would have them.
    pub fn card_at(&self, plan: &Plan) -> Option<usize> {
        let r = self.chosen_device()?;
        let way = self.way();
        match r.item {
            // The layer that the chain on show is in.
            Item::Cell(_) if plan.lead && plan.rows.first().is_some_and(|x| (x.way, x.item) == (r.way, r.item)) => Some(0),
            _ if r.way == way => plan.card(r.item),
            _ => None,
        }
    }
    /// The row has the keys now.
    pub(in crate::studio) fn cards_ready(&self) -> bool {
        self.nest.focus && self.nest.cards && self.on_devices()
    }
    pub(in crate::studio) fn on_devices(&self) -> bool {
        self.tab == Tab::Devices && !self.now.session.tracks.is_empty()
    }
    /// The modules on the cards from one on, by their places in the sound.
    pub(in crate::studio) fn card_modules<'a>(
        &self,
        first: usize,
        p: &'a Patch,
    ) -> impl Iterator<Item = usize> + 'a {
        let rows = self.plan().rows.into_iter().skip(first);
        rows.filter_map(|r| match r.item {
            Item::Module(id) => p.index_of(id),
            _ => None,
        })
    }
    /// A card that is narrow, as it was folded.
    pub fn slim(&self, r: &Row) -> bool {
        let plain = r.folded.is_none() && Tool::Fold.on(r);
        plain && !self.nest.opens(self.now.track, r.way, r.item, true)
    }
    pub fn card_enter(&mut self) -> Result<()> {
        self.tree_enter()?;
        self.nest.cards = true;
        let plan = self.plan();
        if self.card_at(&plan).is_none() {
            if let Some(r) = plan.rows.first() {
                self.tree_go(r.way, r.item);
            }
        }
        self.card_say();
        Ok(())
    }
    /// The same key goes from the list to the row and back.
    pub fn nest_keys(&mut self) -> Result<()> {
        let list = self.tree_ready();
        match list && !self.arrange.focus && !self.inspector.focus {
            true => self.card_enter(),
            false => self.tree_enter(),
        }
    }
    fn card_say(&mut self) {
        self.status.clear();
        self.tree_say();
        if self.status.is_empty() {
            self.status = NOTHING.into();
        }
    }
    /// To a card further on. The layers of an instrument each have a row of
    /// their own, so they are passed by.
    pub fn card_move(&mut self, d: i32, keep: bool) -> Result<()> {
        let plan = self.plan();
        let own = |r: &Row| r.way == self.way() && !matches!(r.item, Item::Cell(_));
        let lead = usize::from(plan.lead);
        let all: Vec<usize> = (0..plan.rows.len())
            .filter(|&i| i < lead || own(&plan.rows[i]))
            .collect();
        ensure!(!all.is_empty(), NOTHING);
        let at = self.card_at(&plan).unwrap_or(0);
        let at = all.iter().position(|&i| i >= at).unwrap_or(0);
        let to = (at as i64 + d as i64).clamp(0, all.len() as i64 - 1) as usize;
        let (from, to) = (&plan.rows[all[at]], &plan.rows[all[to]]);
        let anchor = self.nest.anchor.filter(|_| self.nest.of == self.now.track);
        let anchor = anchor.unwrap_or((from.way, from.item));
        self.card_go(to);
        self.nest.anchor = keep.then_some(anchor);
        self.card_say();
        Ok(())
    }
    /// Choose a card.
    pub(super) fn card_go(&mut self, r: &Row) {
        self.tree_go(r.way, r.item);
    }
    /// A gap beside the card with the keys, or in it. `None` is inside.
    pub(in crate::studio) fn card_seat(&self, behind: Option<bool>) -> Result<Seat> {
        let plan = self.plan();
        let at = self.card_at(&plan);
        let Some(at) = at else {
            // The first device of all.
            let gap = plan.gaps.first().context(GONE)?;
            ensure!(behind.is_some(), "There is no container to put it into");
            return Ok(gap.seat);
        };
        let r = plan.rows.get(at).context(GONE)?;
        // What is folded away has its gaps, too.
        let track = self.now.track;
        let t = self.now.session.tracks.get(track).context(commands::NO_TRACKS)?;
        let whole = row::plan(t, (track, r.way), &|_, _, _| true);
        let card = match r.item {
            Item::Cell(_) => None,
            item => whole.card(item),
        };
        let gap = match (behind, r.item) {
            (Some(behind), Item::Cell(_)) => whole.gaps.iter().find(|g| {
                let side = if behind { g.seat.left } else { g.seat.right };
                side == Some(r.item)
            }),
            (None, Item::Cell(_)) => plan.gaps.iter().rev().find(|g| g.seat.home.is_none()),
            (Some(behind), _) => card.and_then(|c| whole.beside(c, behind)),
            (None, _) => card.and_then(|c| whole.within(c).or_else(|| {
                // The first of several chains.
                let first = whole.rows.get(c + 1)?;
                matches!(first.item, Item::Chain(..)).then(|| whole.within(c + 1))?
            })),
        };
        match (gap, behind) {
            (Some(g), _) => Ok(g.seat),
            (None, None) => anyhow::bail!("Only a container has something inside"),
            (None, _) => anyhow::bail!("The chains of a container stay as they are. Go inside one"),
        }
    }
    /// What the gap would take, before the browser opens for it.
    pub(in crate::studio) fn card_gap(&self, behind: Option<bool>) -> Result<Gap> {
        let seat = self.card_seat(behind)?;
        let t = self.now.session.tracks.get(seat.track);
        seat.gap(t.context(commands::NO_TRACKS)?)
    }
    pub fn card_add(&mut self, behind: Option<bool>) -> Result<()> {
        let seat = self.card_seat(behind)?;
        self.seat_open(seat)
    }
    /// Inside the chosen container, which is unfolded first.
    pub fn card_in(&mut self) -> Result<()> {
        self.tree_in()?;
        if self.status.starts_with("Nothing is inside yet") {
            self.status = "Nothing is inside yet. Ctrl+Down puts something there".into();
        }
        Ok(())
    }
    pub fn card_out(&mut self) -> Result<()> {
        self.tree_up()
    }
    /// Fold or unfold what has the keys: what a container holds, or a card.
    pub fn card_fold(&mut self) -> Result<()> {
        let plan = self.plan();
        let at = self.card_at(&plan).context(NOTHING)?;
        let r = plan.rows.get(at).context(GONE)?.clone();
        self.card_turn(&r)
    }
    fn card_turn(&mut self, r: &Row) -> Result<()> {
        ensure!(Tool::Fold.on(r), "A layer has a row of its own. Down goes into it");
        let shown = match r.folded {
            Some(folded) => !folded,
            None => !self.slim(r),
        };
        let key = (self.now.track, r.way, r.item);
        self.nest.folds.insert(key, !shown);
        let word = if shown { "folded" } else { "unfolded" };
        self.status = format!("{} {word}", r.name);
        Ok(())
    }
    /// What a control of a card does.
    pub(super) fn card_tool(&mut self, card: usize, tool: Tool) -> Result<()> {
        let plan = self.plan();
        let r = plan.rows.get(card).context(GONE)?.clone();
        (self.nest.focus, self.nest.cards) = (true, true);
        match tool {
            Tool::Fold => return self.card_turn(&r),
            Tool::Power => return self.nest_switch(vec![r]),
            _ => self.card_go(&r),
        }
        match tool {
            Tool::Replace => self.card_replace(),
            Tool::Twin => self.nest_duplicate(),
            Tool::Name => self.nest_rename(),
            _ => self.nest_delete(),
        }
    }
    /// Give a card the keys, for the ring around a finger.
    pub(in crate::studio) fn card_take(&mut self, on: On) {
        let plan = self.plan();
        let i = match on {
            On::Card(i) => Some(i),
            On::Module(n) => {
                let m = self.lane().and_then(|l| l.sound.module(n));
                m.and_then(|m| plan.card(Item::Module(m.id)))
            }
        };
        if let Some(r) = i.and_then(|i| plan.rows.get(i)).cloned() {
            self.focus_panel();
            (self.nest.focus, self.nest.cards) = (true, true);
            self.card_go(&r);
        }
    }
    /// A click on a gap.
    pub(super) fn card_gap_press(&mut self, gap: usize) -> Result<()> {
        let seat = self.plan().gaps.get(gap).context(row::LOST)?.seat;
        (self.nest.focus, self.nest.cards) = (true, true);
        self.seat_open(seat)
    }
    /// A click on a card opens its page. The layer of an instrument leads to its
    /// own row, and from there back out.
    pub(super) fn card_press(&mut self, card: usize) -> Result<()> {
        let plan = self.plan();
        let r = plan.rows.get(card).context(GONE)?.clone();
        (self.nest.focus, self.nest.cards) = (true, true);
        match r.item {
            Item::Cell(_) if plan.lead && card == 0 => self.tree_go(r.way, Item::Rig),
            Item::Cell(_) | Item::Chain(..) | Item::Insert(_) => self.card_go(&r),
            _ => return self.nest_show(&r),
        }
        self.card_say();
        Ok(())
    }
    /// What the foot of the window says about a part of the row.
    pub(super) fn card_about(&self, part: panel::Part) -> String {
        let plan = self.plan();
        let name = |i: usize| plan.rows.get(i).map_or(String::new(), |r| r.name.clone());
        match part {
            panel::Part::Gap(i) => plan.gaps.get(i).map_or(String::new(), |g| {
                let place = self.seat_name(&g.seat);
                match &g.why {
                    Some(why) => format!("{why} ({place})"),
                    None => format!("Add {place}. {}", g.takes()),
                }
            }),
            panel::Part::Tool(i, t) => format!("{}: {}", name(i), t.about()),
            panel::Part::Card(0) if plan.lead => format!("Out of {}", name(0)),
            panel::Part::Card(i) => match plan.rows.get(i).map(|r| r.item) {
                Some(Item::Cell(_)) => format!("Show the devices of {}", name(i)),
                Some(Item::Chain(..) | Item::Insert(_)) => format!("Choose {}", name(i)),
                _ => format!("Open the page of {}", name(i)),
            },
            _ => String::new(),
        }
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! Another device in the place of a card. The browser finds it, a copy of the
//! project tells what goes over and what is lost, and where something is lost
//! the program asks before it does anything. All of it is one step.
use super::*;
use crate::{
    audio::{
        automation::Owner,
        plugins::{presets::Preset, Plugin},
    },
    session::{
        hosted::{self, Player},
        preset::{
            rack::{Rack, Which},
            swap::Account,
            Site,
        },
        Session,
    },
};
use browser::take::row_of;
use entry::{Ask, Matter};

const WHOLE: &str = "Replace what is inside of it, or the whole container";
/// So many things are named one by one.
const TOLD: usize = 8;

/// A device that is ready to take the place of another one.
pub struct Pending {
    pub site: Site,
    pub which: Which,
    pub rack: Rack,
    /// As it comes, so that it takes over values.
    pub plain: bool,
    pub name: String,
    /// What the browser calls it, and what its plug-in starts with.
    pub item: Option<String>,
    pub preset: Option<Preset>,
    /// The step of the history that the account was made for.
    at: u64,
}
impl Pending {
    pub fn new(at: (Site, Which), rack: Rack, name: String) -> Self {
        Self {
            site: at.0,
            which: at.1,
            rack,
            plain: false,
            name,
            item: None,
            preset: None,
            at: 0,
        }
    }
    /// A plug-in where its sort goes.
    pub fn hosted(at: (Site, Which), plugin: Plugin) -> Self {
        let name = plugin.name();
        let mut rack = Rack::default();
        match hosted::role(&plugin) {
            hosted::Role::Player => rack.players.push(Player {
                plugin,
                on: true,
                off: false,
            }),
            _ => rack.plugin = Some((plugin, true)),
        }
        Self::new(at, rack, name)
    }
}
/// Whether a plug-in does what the device does whose place it takes.
pub fn matches(which: Which, plugin: &Plugin) -> bool {
    match hosted::role(plugin) {
        hosted::Role::Effect => matches!(which, Which::Module(_) | Which::Insert(_)),
        hosted::Role::Player => matches!(which, Which::Player(_)),
        hosted::Role::Instrument => matches!(which, Which::Voice | Which::Plugin | Which::Rig),
    }
}
fn listed(all: &[String]) -> String {
    match all.len() {
        n if n > TOLD + 1 => format!("{} and {} more", all[..TOLD].join(", "), n - TOLD),
        _ => all.join(", "),
    }
}

impl Studio {
    /// Open the browser for what takes the place of the chosen card.
    pub(in crate::studio) fn card_replace(&mut self) -> Result<()> {
        let row = self.chosen_device().context(NOTHING)?;
        let here = self.swap_seat(&row)?;
        self.browser_swap(here)
    }
    /// Why the chosen device cannot be replaced.
    pub(in crate::studio) fn swap_refusal(&self) -> Option<&'static str> {
        let row = self.chosen_device()?;
        self.swap_seat(&row).is_err().then_some(WHOLE)
    }
    /// What is replaced with a row: of a layer that is what plays in it.
    fn swap_seat(&self, row: &tree::Row) -> Result<(Site, Which)> {
        ensure!(!matches!(row.item, Item::Chain(..)), WHOLE);
        let (site, which) = self.row_device(self.now.track, row)?;
        if let Item::Module(id) = row.item {
            let l = self.lane_of(site).context(row::LOST)?;
            let m = l.sound.index_of(id).and_then(|i| l.sound.module(i));
            ensure!(m.is_some_and(|m| m.kind != crate::audio::sound::Kind::Layer), WHOLE);
        }
        if !matches!(row.item, Item::Cell(_)) {
            return Ok((site, which));
        }
        let l = self.lane_of(site).context(row::LOST)?;
        let host = l.plugin.as_ref().is_some_and(|p| p.instrument());
        let which = match l.rigged() {
            Some(_) => Which::Rig,
            None if host => Which::Plugin,
            None => Which::Voice,
        };
        Ok((site, which))
    }
    /// Do it on this project.
    fn swap_on(&self, s: &mut Session, p: &Pending) -> Result<Account> {
        // The same plug-in in its other format has an exchange of its own.
        let old = s.rack(p.site, p.which)?.plugins().into_iter().next();
        let new = p.rack.plugins().into_iter().next();
        if let (Some(old), Some(new)) = (old, new) {
            let twin = self.plugin_twin(&old);
            if twin.is_some_and(|t| t == (new.path().to_path_buf(), new.id().to_string())) {
                let seat = s.seat_of(old.uid()).context("This plug-in is gone")?;
                let lost = s.exchange_plugin(seat, new)?;
                let lost = lost.into_iter().map(|n| format!("What moves {n}")).collect();
                return Ok(Account {
                    at: Some(p.which),
                    lost,
                    ..Account::default()
                });
            }
        }
        s.swap_device(p.site, p.which, &p.rack, p.plain)
    }
    /// Tell what would be lost, or do it at once where that is nothing.
    pub(in crate::studio) fn swap_ready(&mut self, mut p: Pending) -> Result<()> {
        self.editable()?;
        let old = self.swap_name(&p);
        let mut s = self.now.session.clone();
        s.use_phrases_everywhere()?;
        let told = self.swap_on(&mut s, &p)?;
        s.conform()?;
        s.settle_folders();
        s.check_whole()?;
        crate::audio::routing::check(&s)?;
        if told.lost.is_empty() {
            return self.swap_do(p);
        }
        let mut lines = vec![format!("Lost: {}", listed(&told.lost))];
        if !told.kept.is_empty() {
            lines.push(format!("Kept: {}", listed(&told.kept)));
        }
        if !told.inside.is_empty() {
            lines.push(format!("Still inside: {}", listed(&told.inside)));
        }
        if !told.values.is_empty() {
            lines.push(format!("Same value as before: {}", listed(&told.values)));
        }
        p.at = self.now.id;
        self.ask(Ask {
            matter: Matter::Device,
            title: format!("Replace {old} with {}?", p.name),
            lines,
            choices: vec!["Replace device", "Cancel"],
            at: 0,
        });
        self.nest.swap = Some(Box::new(p));
        Ok(())
    }
    fn swap_name(&self, p: &Pending) -> String {
        let l = self.lane_of(p.site);
        let item = l.and_then(|l| row_of(l, p.which));
        let Owner::Track(track) = p.site.owner else {
            return "this device".into();
        };
        let all = self.tree_whole(track);
        let row = all.iter().find(|r| r.way == p.site.way && Some(r.item) == item);
        row.map_or("this device".into(), |r| r.name.clone())
    }
    pub(in crate::studio) fn swap_answer(&mut self, n: usize) -> Result<()> {
        let p = self.nest.swap.take();
        if n != 0 {
            self.status = "Nothing was replaced".into();
            return Ok(());
        }
        let p = p.context("Choose the new device once more")?;
        ensure!(p.at == self.now.id, "The project has changed. Choose the new device once more");
        self.swap_do(*p)
    }
    fn swap_do(&mut self, p: Pending) -> Result<()> {
        let old = self.swap_name(&p);
        let label = format!("Replace {old} with {}", p.name);
        let mut next = self.now.session.clone();
        next.use_phrases_everywhere()?;
        let told = self.swap_on(&mut next, &p)?;
        self.arrange_change(&label, move |s| {
            *s = next;
            Ok(())
        })?;
        let l = self.lane_of(p.site);
        if let Some(item) = l.zip(told.at).and_then(|(l, at)| row_of(l, at)) {
            self.tree_go(p.site.way, item);
        }
        if let Some(id) = &p.item {
            self.browser_used(id);
        }
        let mut says = format!("{} stands where {old} was", p.name);
        if !told.values.is_empty() {
            says += &format!("   •   Takes over: {}", listed(&told.values));
        }
        if !told.held.is_empty() {
            says += "   •   Off until its file is approved";
        }
        self.status = says + "   •   Ctrl+Z to undo";
        if let (Some(preset), Some(at)) = (p.preset, told.at) {
            let there = self.now.session.rack(p.site, at)?.plugins();
            if let Some(x) = there.first() {
                self.plugin_preset_load(x.uid(), preset)?;
            }
        }
        Ok(())
    }
}

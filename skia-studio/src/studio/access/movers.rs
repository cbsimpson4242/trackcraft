// SPDX-License-Identifier: GPL-3.0-or-later
//! What moves a control besides the hand on it: its automation curve, the
//! modulators of its track and of every chain on the way, the curves that notes
//! and events carry, and what a controller sends.
use super::*;
use crate::{
    audio::{
        automation::{Owner, Param},
        modulation,
    },
    session::rig::Way,
};

/// The same in a few words, and whether it moves by itself while the song goes.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Moved {
    pub by: String,
    pub alone: bool,
}

impl Studio {
    /// The setting that the keys are on while a modulator is assigned.
    pub(super) fn assigned(&self, hits: &[Hit]) -> Option<model::Focus> {
        if self.layers_below().first() != Some(&commands::Context::Assigning) {
            return None;
        }
        let on = |a: Action| self.sway_mark(a).is_some_and(|m| m.focus && m.open.is_some());
        let at = hits.iter().map(|h| h.action).find(|a| on(*a));
        at.map(model::Focus::Hit)
    }
    pub(super) fn moved_by(&self, a: Action) -> Moved {
        let Some((owner, param)) = self.sway_address(a) else {
            return Moved::default();
        };
        self.movers_of(owner, &param)
    }
    pub(super) fn movers_of(&self, owner: Owner, param: &Param) -> Moved {
        let s = &self.now.session;
        let mut all: Vec<String> = vec![];
        let curve = self.curve_now(owner, param).is_some();
        let alone = curve && self.hand_on(owner, param).is_none();
        if curve {
            all.push(say("its automation curve").into());
        }
        let mut level = Some((Way::default(), param));
        while let Some((at, p)) = level {
            if let Some(list) = modulation::all_in(s, owner, at) {
                for (m, r) in list.reaching(p) {
                    let amount = say::value(&told!("{amount:.0}%", amount = r.amount * 100.));
                    let name = list.title(m.id);
                    all.push(match m.on && r.on {
                        true => told!("{name} by {amount}", name, amount),
                        false => told!("{name} by {amount}, switched off", name, amount),
                    });
                }
            }
            level = match p {
                Param::Within { cell, param } => Some((at.then(*cell), &**param)),
                _ => None,
            };
        }
        if let Owner::Track(i) = owner {
            if let Some((_, amount)) = self.carried_moved(i).iter().find(|m| m.0 == *param) {
                let amount = say::value(&told!("{amount:.0}%", amount = amount * 100.));
                all.push(told!("event curves by {amount}", amount));
            }
        }
        if let Some(from) = self.mapped_text(owner, param) {
            all.push(told!("the controller {from}", from));
        }
        let by = match all.split_last() {
            None => String::new(),
            Some((last, [])) => told!("Moved by {last}.", last),
            Some((last, rest)) => told!("Moved by {rest} and {last}.", rest = rest.join(", "), last),
        };
        Moved { by, alone }
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! One value for all layers: the control that has the focus gives its setting
//! to the same control of the device at the same place in every other layer.
use super::*;
use crate::audio::automation::{self as auto, twins::twins, Owner, Param};

const NO_CONTROL: &str = "Move the focus to a control with a parameter first";
const NO_LAYER: &str = "This control is not in a layer of a container";
const ALONE: &str = "The container has no other layer";

/// Some names with a word between the last two.
fn listed(names: &[String]) -> String {
    let quoted: Vec<_> = names.iter().map(|n| told!("“{n}”", n)).collect();
    match &quoted[..] {
        [a, b] => told!("{a} and {b}", a, b),
        [a, b, rest @ ..] if !rest.is_empty() => {
            told!("{a}, {b} and {rest} more", a, b, rest = rest.len())
        }
        all => all.concat(),
    }
}

impl Studio {
    /// Why the control with the focus has no value for other layers.
    pub(in crate::studio) fn layers_refusal(&self) -> Option<&'static str> {
        let Some((owner, p)) = self.focused_parameter() else {
            return Some(NO_CONTROL);
        };
        match twins(&self.now.session, owner, &p) {
            None => Some(NO_LAYER),
            Some(all) if all.is_empty() => Some(ALONE),
            _ => None,
        }
    }
    pub fn value_to_layers(&mut self) -> Result<()> {
        let (owner, p) = self.focused_parameter().context(NO_CONTROL)?;
        self.value_across(owner, p)
    }
    /// Copy the value of a control to all other layers, in one step.
    pub(in crate::studio) fn value_across(&mut self, owner: Owner, p: Param) -> Result<()> {
        ensure!(!self.capturing(), commands::TAKING);
        ensure!(!self.live.running, commands::LIVE);
        let s = &self.now.session;
        let info = auto::info(s, owner, &p).context("Control changed")?;
        let all = twins(s, owner, &p).context(NO_LAYER)?;
        ensure!(!all.is_empty(), ALONE);
        let (some, none): (Vec<_>, Vec<_>) = all.into_iter().partition(|t| t.param.is_some());
        let lack: Vec<String> = none.into_iter().map(|t| t.layer).collect();
        let lack = match lack.len() {
            0 => String::new(),
            n => counted!(
                n,
                "{layers} has no such device at this place",
                "{layers} have no such device at this place",
                layers = listed(&lack)
            ),
        };
        ensure!(!some.is_empty(), "{lack}", lack);
        let to: Vec<Param> = some.into_iter().filter_map(|t| t.param).collect();
        let shown = auto::read(s, owner, &p).map_or(String::new(), |v| info.scale.show(v));
        let mut next = s.clone();
        let mut moved = false;
        for q in &to {
            moved |= auto::twins::copy(&mut next, owner, &p, q);
        }
        let lack = match lack.as_str() {
            "" => String::new(),
            lack => format!("   •   {lack}"),
        };
        if !moved {
            self.status = said!("{name} is {shown} in every layer already{lack}", name = info.name, shown, lack);
            return Ok(());
        }
        let label = told!("{name} to all layers", name = info.name);
        self.arrange_change(&label, |s| {
            let around = s.clone();
            for q in &to {
                auto::twins::copy(s, owner, &p, q);
            }
            if let Owner::Track(i) = owner {
                s.reprint(i, &around.tracks[i])?;
            }
            Ok(())
        })?;
        for q in &to {
            self.hosted_stand(owner, q);
        }
        self.status = counted!(
            to.len(),
            "{name} is {shown} in {n} more layer{lack}   •   Ctrl+Z to undo",
            "{name} is {shown} in {n} more layers{lack}   •   Ctrl+Z to undo",
            name = info.name,
            shown,
            lack
        ).into();
        Ok(())
    }
}

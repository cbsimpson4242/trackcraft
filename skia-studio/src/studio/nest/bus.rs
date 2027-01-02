// SPDX-License-Identifier: GPL-3.0-or-later
//! Containers among the effects of a bus. A bus has sound devices alone and no
//! list of them, so what is on the device page is what is chosen.
use super::{
    edits::{title, New, Where},
    *,
};
use crate::audio::sound::{nest::Spot, Kind, Module, Patch};

const ADD: &str = "Add a device to this bus first";

impl Studio {
    /// Whether commands for devices are about a bus.
    pub(in crate::studio) fn on_bus(&self) -> bool {
        self.sound_bus().is_some()
    }
    fn bus_devices(
        &mut self,
        label: String,
        edit: impl FnOnce(&mut Patch, usize) -> Result<usize>,
    ) -> Result<()> {
        self.editable()?;
        let mut p = self.sound_patch().context("This bus is gone")?.clone();
        let next = edit(&mut p, self.sound_at().0)?;
        // A device among layers got one around it.
        let layer = p.module(next).is_some_and(|m| m.kind == Kind::Layer);
        let full = layer && p.module(next + 1).is_some();
        self.saying = Some(label.clone());
        let done = self.sound_apply(p);
        self.saying = None;
        done?;
        self.sound_choose(next + usize::from(full));
        self.hosted.close();
        self.hosted_instead();
        self.status = said!("{label}   •   Ctrl+Z to undo", label);
        Ok(())
    }
    pub(super) fn bus_add(&mut self, new: New, to: Where) -> Result<()> {
        let kind = match new {
            New::Module(kind) => kind,
            New::Plugin => return self.add_plugin(),
            _ => bail!("A bus has sound devices only"),
        };
        let word = match to {
            Where::Behind | Where::Inside => "Add",
            Where::Instead => "Replace with",
            Where::Around => "Wrap in",
        };
        let label = told!("{word} {what}", word, what = title(new));
        let chain = self.sound_chain();
        self.bus_devices(label, |p, at| {
            p.enabled |= p.is_empty();
            if to == Where::Around {
                ensure!(!p.is_empty(), ADD);
                return p.wrap(at, 1, kind);
            }
            let mut m = Module::new(kind);
            let spot = match (p.module(at), to) {
                (None, _) => Spot { home: None, at: 0 },
                (Some(old), Where::Inside) => {
                    ensure!(old.contains(), edits::HOLDS_NOTHING);
                    let chain = chain.min(old.chains.len().saturating_sub(1));
                    let count = old.chains.get(chain).map_or(0, Vec::len);
                    Spot {
                        home: Some((old.id, chain)),
                        at: count,
                    }
                }
                (Some(old), Where::Instead) => {
                    ensure!(
                        old.kind != Kind::Layer,
                        "Replace the devices in this layer, or its container"
                    );
                    (m.on, m.off) = (old.on, old.off);
                    let spot = p.spot(at).context(ADD)?;
                    p.remove(at);
                    spot
                }
                _ => {
                    let spot = p.spot(at).context(ADD)?;
                    Spot {
                        at: spot.at + 1,
                        ..spot
                    }
                }
            };
            p.put(spot, vec![m])
        })
    }
    /// The chosen container, or the one around what is chosen.
    pub(super) fn bus_holder(&self) -> Option<usize> {
        holder(self.sound_patch()?, self.sound_at().0)
    }
    pub(super) fn bus_unwrap(&mut self) -> Result<()> {
        self.bus_devices(say("Unwrap container").into(), |p, at| {
            ensure!(!p.is_empty(), ADD);
            p.unwrap(holder(p, at).context(NO_HOLDER)?)
        })
    }
}
fn holder(p: &Patch, at: usize) -> Option<usize> {
    let mut around = vec![p.module(at)?.id];
    around.extend(p.path(at).iter().rev().map(|x| x.0));
    let mut all = around.into_iter().filter_map(|id| p.index_of(id));
    all.find(|i| {
        let m = p.module(*i);
        m.is_some_and(|m| m.kind.splits() && m.kind != Kind::Layer)
    })
}

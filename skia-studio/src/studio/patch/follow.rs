// SPDX-License-Identifier: GPL-3.0-or-later
//! Along a cable by keys: from the port at one of its ends to that at the other.
use super::*;

impl Canvas {
    pub(super) fn follow(&mut self, p: &Patch) -> Result<Outcome> {
        let picked = self.cable.filter(|c| p.cables.iter().any(|d| d.parallel(c)));
        let c = picked.or_else(|| self.at_port(p).first().copied()).or_else(|| {
            let mine = |c: &&Cable| self.focus.is_some_and(|id| c.from == id || c.to == id);
            p.cables.iter().find(mine).copied()
        });
        let c = c.context("Nothing is connected here")?;
        let (out, into) = ((c.from, At::Out(c.output)), (c.to, At::In(c.input)));
        // A cable of a module to itself has both of its ends here.
        let at_end = match c.from == c.to {
            true => self.at == into.1,
            false => self.focus == Some(c.to),
        };
        let (id, at) = if at_end { out } else { into };
        self.focus_on(p, id, at);
        // It stays picked, and leads back.
        self.cable = Some(c);
        Ok(Outcome::Say(self.cable_text(p, &c)))
    }
}

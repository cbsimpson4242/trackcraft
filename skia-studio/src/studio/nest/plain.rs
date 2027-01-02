// SPDX-License-Identifier: GPL-3.0-or-later
//! The knobs of the plain filter, drive and delay, worked with the keys from
//! the list of devices. One of them has the focus until another row is chosen.
use super::{tree::Item, *};
use crate::audio::automation::{self as auto, Knob, Owner};

const PLAIN: &str = "Choose a plain filter, drive or delay in the list. Others have a page";

/// Which knob, and of which row it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Held {
    track: usize,
    device: usize,
    pub knob: Knob,
}

impl Studio {
    /// The knobs of a plain device of the track.
    fn plain_knobs(&self, device: usize) -> Vec<Knob> {
        let Some(t) = self.now.session.tracks.get(self.now.track) else {
            return vec![];
        };
        let all = [Knob::Amount, Knob::Feedback, Knob::Mix].into_iter();
        let have = |k: &Knob| {
            let p = auto::device_param(&t.lane, device, *k);
            p.is_some_and(|p| auto::info(&self.now.session, Owner::Track(self.now.track), &p).is_some())
        };
        all.filter(have).collect()
    }
    /// The plain device that is chosen in the list.
    fn plain_chosen(&self) -> Option<usize> {
        match self.chosen_device()?.item {
            Item::Insert(i) => Some(i).filter(|i| !self.plain_knobs(*i).is_empty()),
            _ => None,
        }
    }
    pub(in crate::studio) fn plain_refusal(&self) -> Option<&'static str> {
        self.plain_chosen().is_none().then_some(PLAIN)
    }
    /// The knob with the focus, while the list has the keys and its device is
    /// chosen.
    pub fn plain_focus(&self) -> Option<Action> {
        let k = self.nest.knob.filter(|k| k.track == self.now.track && self.nest.focus)?;
        (self.tab == Tab::Devices && self.plain_chosen() == Some(k.device)).then_some(match k.knob {
            Knob::Amount => Action::Amount(k.device),
            Knob::Feedback => Action::Feedback(k.device),
            Knob::Mix => Action::Mix(k.device),
        })
    }
    fn plain_say(&mut self, a: Action) -> Result<()> {
        let (owner, p) = self.parameter(a).context("Control changed")?;
        let i = auto::info(&self.now.session, owner, &p).context("Control changed")?;
        let value = i.scale.show(self.nest_value(&p));
        self.status = said!("{name} • {value}", name = i.name, value);
        Ok(())
    }
    /// The next knob, or the first one.
    pub(in crate::studio) fn plain_pick(&mut self, d: i32) -> Result<()> {
        let device = self.plain_chosen().context(PLAIN)?;
        let all = self.plain_knobs(device);
        let now = self.plain_focus().and(self.nest.knob);
        let at = now.and_then(|n| all.iter().position(|k| *k == n.knob));
        let n = all.len() as i32;
        let next = match at {
            Some(at) => (at as i32 + d).rem_euclid(n) as usize,
            None if d < 0 => all.len() - 1,
            None => 0,
        };
        self.nest.knob = Some(Held {
            track: self.now.track,
            device,
            knob: all[next],
        });
        let a = self.plain_focus().context("Give the keys to the list of devices first")?;
        self.plain_say(a)
    }
    pub(in crate::studio) fn plain_turn(&mut self, d: i32, fine: bool) -> Result<()> {
        if self.plain_focus().is_none() {
            return self.plain_pick(1);
        }
        let a = self.plain_focus().context(PLAIN)?;
        let (_, p) = self.parameter(a).context("Control changed")?;
        self.nest_step(p, d, fine)?;
        self.plain_say(a)
    }
    /// The keys go to this knob, as somebody asks for it who reads the page.
    pub(in crate::studio) fn plain_go(&mut self, a: Action) -> Result<()> {
        let (device, knob) = match a {
            Action::Amount(i) => (i, Knob::Amount),
            Action::Feedback(i) => (i, Knob::Feedback),
            Action::Mix(i) => (i, Knob::Mix),
            _ => bail!("This is no longer there"),
        };
        self.tree_enter()?;
        self.tree_go(Way::default(), Item::Insert(device));
        self.nest.knob = Some(Held {
            track: self.now.track,
            device,
            knob,
        });
        let a = self.plain_focus().context("This is no longer there")?;
        self.plain_say(a)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::{self, Fx};

    #[test]
    fn every_plain_knob_turns_by_keys_as_by_the_pointer() -> Result<()> {
        let mut a = super::super::tests::studio()?;
        a.action(Action::Tab(Tab::Devices))?;
        for fx in [Fx::Filter, Fx::Drive, Fx::Delay] {
            let at = a.now.session.tracks[a.now.track].lane.chain.len();
            a.now.session.tracks[a.now.track].lane.chain.push(session::Device::new(fx));
            a.plain_go(Action::Amount(at))?;
            let knobs = a.plain_knobs(at);
            assert_eq!(knobs.len(), if fx == Fx::Delay { 3 } else { 1 });
            for k in knobs {
                assert_eq!(a.nest.knob.map(|h| h.knob), Some(k));
                let p = a.parameter(a.plain_focus().unwrap()).unwrap().1;
                let (was, steps) = (a.nest_value(&p), a.undo.len());
                let d = if was > 0.5 { -1 } else { 1 };
                a.plain_turn(d, false)?;
                assert_ne!(a.nest_value(&p), was, "{fx:?} {k:?}: {}", a.status);
                assert_eq!(a.undo.len(), steps + 1);
                a.action(Action::Undo)?;
                assert_eq!(a.nest_value(&p), was);
                a.plain_pick(1)?;
            }
        }
        Ok(())
    }
}

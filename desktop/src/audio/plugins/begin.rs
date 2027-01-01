// SPDX-License-Identifier: GPL-3.0-or-later
//! A plug-in tells how long it takes as soon as it is open, and some take
//! longer with one setting than with another. So where a curve moves them, a
//! mix that is made for a file opens them with what the curve has where the mix
//! begins. What plays hears of a new latency and is made again.
use super::{live, Plugin};
use crate::{
    audio::automation::{self, Owner, Param},
    session::Session,
};
use std::{borrow::Cow, cell::RefCell};

thread_local! {
    /// The plug-ins that curves move, for the mix that is being prepared on this
    /// thread: each as the project has it, and then with what its curves come to
    /// where that mix begins.
    static MOVED: RefCell<Vec<[Plugin; 2]>> = const { RefCell::new(vec![]) };
}

/// For as long as this is kept, plug-ins open as their curves have them here.
/// The project stays as it is: the mix goes by its curves and its knobs, and
/// relative curves would count twice over a knob that they moved already.
pub struct Begun(Vec<[Plugin; 2]>);
impl Begun {
    pub fn at(s: &Session, start: u64) -> Self {
        Self(MOVED.replace(moved(s, start)))
    }
}
impl Drop for Begun {
    fn drop(&mut self) {
        MOVED.replace(std::mem::take(&mut self.0));
    }
}
/// The plug-in with the settings that it opens with in this mix.
pub(super) fn opened(plugin: &Plugin) -> Cow<'_, Plugin> {
    MOVED.with_borrow(|all| {
        // The number alone does not do: a copy may have that of another one.
        let same = |was: &Plugin| was.uid() == plugin.uid() && was == plugin;
        let new = all.iter().find(|[was, _]| same(was));
        new.map_or(Cow::Borrowed(plugin), |[_, now]| Cow::Owned(now.clone()))
    })
}

fn moved(s: &Session, start: u64) -> Vec<[Plugin; 2]> {
    if live::on_stage() {
        return vec![];
    }
    let mut owners: Vec<Owner> = s.seats().iter().map(|(seat, ..)| seat.owner.host()).collect();
    owners.dedup();
    let mut values = vec![];
    for owner in owners {
        for mut l in automation::lines(s, owner) {
            let hosted = matches!(
                l.param.inmost(),
                Param::Plugin { .. } | Param::Hosted { .. } | Param::Player { .. }
            );
            if !hosted || l.still() {
                continue;
            }
            let v = l.hard(start);
            if v != l.rest() {
                values.push((owner, l.param.clone(), v));
            }
        }
    }
    if values.is_empty() {
        return vec![];
    }
    let mut new = s.clone();
    for (owner, param, v) in values {
        // One that is gone by now has nothing to begin with.
        let _ = automation::write(&mut new, owner, &param, v);
    }
    let all = s.seats().into_iter().zip(new.seats());
    let all = all.filter(|((_, _, was), (_, _, now))| was.params != now.params);
    all.map(|((_, _, was), (_, _, now))| [was.clone(), now.clone()])
        .collect()
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! A plug-in tells how long it takes as soon as it is open, and some take
//! longer with one setting than with another. So where a curve moves them, a
//! mix that is made for a file opens them with what the curve has where the mix
//! begins. What plays hears of a new latency and is made again.
use super::live;
use crate::{
    audio::automation::{self, Owner, Param},
    session::Session,
};
use std::borrow::Cow;

/// The project with the settings of its plug-ins as their curves have them here.
pub fn begun(s: &Session, start: u64) -> Cow<'_, Session> {
    if live::on_stage() {
        return Cow::Borrowed(s);
    }
    let mut owners: Vec<Owner> = s.seats().iter().map(|(seat, ..)| seat.owner.host()).collect();
    owners.dedup();
    let mut moved = vec![];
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
                moved.push((owner, l.param.clone(), v));
            }
        }
    }
    if moved.is_empty() {
        return Cow::Borrowed(s);
    }
    let mut s = s.clone();
    for (owner, param, v) in moved {
        // One that is gone by now has nothing to begin with.
        let _ = automation::write(&mut s, owner, &param, v);
    }
    Cow::Owned(s)
}

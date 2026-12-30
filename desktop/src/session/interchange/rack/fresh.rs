// SPDX-License-Identifier: GPL-3.0-or-later
//! The settings that things got in the latest round. Exchange files count the
//! parameters of a device, so these stand behind all that an earlier build
//! wrote. The next round needs a list of its own behind this one.
use super::*;
use crate::audio::modulation;

pub(super) fn fresh(p: &Param) -> bool {
    let from = match p.inmost() {
        Param::Modulator { kind, param, .. } => (
            *param as usize,
            match kind {
                modulation::Kind::Stack => modulation::spreads::LATER,
                modulation::Kind::Key => 2,
                modulation::Kind::Follower => modulation::shapes::RISE,
                _ => return false,
            },
        ),
        _ => return false,
    };
    from.0 >= from.1
}

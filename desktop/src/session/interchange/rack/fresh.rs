// SPDX-License-Identifier: GPL-3.0-or-later
//! The settings that things got in the latest round. Exchange files count the
//! parameters of a device, so these stand behind all that an earlier build
//! wrote. The next round needs a list of its own behind this one.
use super::*;
use crate::{
    audio::{instruments, modular, modulation},
    session::notefx,
};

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
        Param::Notes { kind, param, .. } => (
            *param as usize,
            match kind {
                notefx::Kind::Selector => notefx::nest::select::FREE,
                notefx::Kind::Reflect => notefx::MEETS,
                _ => return false,
            },
        ),
        Param::Node { kind, param, .. } => (
            *param as usize,
            match kind {
                modular::Kind::Vowel => 5,
                _ => return false,
            },
        ),
        // Drum voices of a third round, and what came with tables that are made
        // in the program.
        Param::Patch { id, .. } => {
            let group = id.split('.').next().unwrap_or_default();
            return id.ends_with(".latest")
                || id == "waves.moves"
                || instruments::FURTHER.contains(&group);
        }
        // Only a selector has so many.
        Param::Rig(param) => (*param as usize, 1 + notefx::nest::select::FREE),
        Param::Module { kind, param, .. } => (
            *param as usize,
            match kind {
                sound::Kind::Selector | sound::Kind::TransientSplit => kind.first(),
                sound::Kind::FreqSplit => kind.first() + 3,
                sound::Kind::Convolver => sound::impulse::SPACE,
                sound::Kind::DelayPlus
                | sound::Kind::DualDelay
                | sound::Kind::PingPong
                | sound::Kind::FourTap => kind.specs().len() - 1,
                // Behind the shape of each of the first bands.
                sound::Kind::EqPlus => kind.first() + 8,
                // Behind the shaper of an earlier round.
                sound::Kind::FilterPair => kind.first() + 3,
                _ => return false,
            },
        ),
        _ => return false,
    };
    from.0 >= from.1
}

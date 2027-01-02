// SPDX-License-Identifier: GPL-3.0-or-later
//! The settings that things got in the latest two rounds. Exchange files count
//! the parameters of a device, so these stand behind all that an earlier build
//! wrote. The next round needs a list of its own behind these.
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
                // "In time" behind it is of the round after that.
                | sound::Kind::FourTap => kind.specs().len() - 2,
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
/// The round after that: how sweeps go by the song, loops in time, and the pads
/// of a kit behind the first ones.
pub(super) fn newer(p: &Param) -> bool {
    match p.inmost() {
        Param::Module { kind, param, .. } => {
            let count = match kind {
                sound::Kind::Chorus | sound::Kind::Flanger => 3,
                sound::Kind::Phaser | sound::Kind::Tremolo => 1,
                sound::Kind::Echo
                | sound::Kind::DelayPlus
                | sound::Kind::DualDelay
                | sound::Kind::PingPong
                | sound::Kind::FourTap => 1,
                _ => return false,
            };
            *param as usize >= kind.specs().len() - count
        }
        Param::Patch { kind, id } => {
            let at = kind.layout().find(id).and_then(|i| instruments::pad_at(*kind, i));
            at.is_some_and(|(pad, _)| pad >= instruments::KNOWN)
        }
        _ => false,
    }
}
/// And the round after that: what the parts of older projects were turned into
/// needs. A reverb keeps the dry sound, and a random modulator has its series.
pub(super) fn last(p: &Param) -> bool {
    match p.inmost() {
        Param::Module { kind: sound::Kind::Convolver, param, .. } => {
            *param as usize >= sound::impulse::KEEP
        }
        Param::Modulator { kind: modulation::Kind::Random, param, .. } => {
            *param as usize >= modulation::eased::FIXED
        }
        _ => false,
    }
}

/// And the one after that: what goes with devices in the key of dynamics.
pub(super) fn latest(p: &Param) -> bool {
    use sound::Kind::*;
    match p.inmost() {
        Param::Module { kind, param, .. } => {
            let count = match kind {
                Compressor | Gate => 2,
                CompPlus | UpDown | Expander | DeEsser => 1,
                _ => return false,
            };
            *param as usize >= kind.specs().len() - count
        }
        _ => false,
    }
}

#[test]
fn what_came_last_stands_behind_all_that_a_file_counts() -> anyhow::Result<()> {
    let mut s = Session::demo()?;
    for kind in [sound::Kind::CompPlus, sound::Kind::Gate, sound::Kind::Convolver, sound::Kind::FourTap, sound::Kind::Tremolo] {
        s.tracks[0].lane.sound.insert(None, sound::Module::new(kind))?;
    }
    s.tracks[0].lane.sound.enabled = true;
    let all = params(&s, Owner::Track(0), Unit::Sound);
    let count = all.iter().filter(|p| latest(p)).count();
    assert_eq!(count, 3);
    let (all, end) = all.split_at(all.len() - count);
    assert!(end.iter().all(latest));
    let count = all.iter().filter(|p| last(p)).count();
    assert_eq!(count, 1);
    assert!(all[all.len() - count..].iter().all(last));
    assert!(newer(&all[all.len() - count - 1]), "the round before stands ahead of it");
    for kind in [modulation::Kind::Random, modulation::Kind::Follower] {
        let m = modulation::Modulator::new(kind, modulation::Home::Track);
        s.tracks[0].lane.modulation.add(m)?;
    }
    let all = params(&s, Owner::Track(0), Unit::Modulators);
    assert_eq!(all.iter().filter(|p| last(p)).count(), 2);
    assert!(all[all.len() - 2..].iter().all(last));
    Ok(())
}

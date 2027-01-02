// SPDX-License-Identifier: GPL-3.0-or-later
//! Banks of pads: the page of the drum machine, the pads for fingers and those
//! of controllers show the same sixteen.
use super::super::{
    shell_tests::{click, find, see, steps},
    strips::unfold::tests::every_pad,
};
use super::board::Board;
use super::tests::tap;
use super::*;
use crate::audio::instruments::{Patch, PADS};
use session::LiveMidi;
use settings::Board as Shape;

fn kit(a: &Studio) -> Patch {
    let q = a.now.session.tracks[0].lane.sequence.as_ref().unwrap();
    q.patch.as_deref().unwrap().clone()
}
/// The keys of the pads for fingers, from the lower left.
fn shown(a: &Studio) -> Vec<u8> {
    match a.board_of(Action::Touch(Part::Board)) {
        Some(Board::Pads(all, _)) => all.iter().map(|c| c.key).collect(),
        _ => vec![],
    }
}
fn bytes(a: &Studio) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.tcs");
    a.now.session.save(&file, false).unwrap();
    std::fs::read(file).unwrap()
}
fn number(id: &str) -> usize {
    let all = &commands::registry().list;
    all.iter().position(|c| c.id == id).unwrap()
}
fn run(a: &mut Studio, id: &str) -> Result<()> {
    a.perform(number(id))?;
    see(a);
    Ok(())
}

#[test]
fn eight_banks_go_round_and_every_note_has_one_pad() -> Result<()> {
    let mut a = every_pad()?;
    let was = bytes(&a);
    a.prefs.set.board = Shape::Kit;
    a.action(Action::Tab(Tab::Tools(board::KEYS)))?;
    see(&mut a);
    see(&mut a);
    a.midi.inst.pad = 3;
    let (p, mut heard) = (kit(&a), vec![]);
    for bank in 0..8 {
        let keys = shown(&a);
        assert_eq!((a.pad_bank(), keys.len()), (Some(bank), 16));
        for (i, key) in keys.iter().enumerate() {
            let pad = bank * 16 + i;
            assert_eq!(*key, p.key_of(pad));
            assert_eq!(a.board_name(*key), Some(format!("Sound {}", pad + 1)));
        }
        heard.extend(keys);
        // The buttons of the page go on as the command does.
        match bank % 2 {
            0 => click(&mut a, Action::Command(number("keys.bank-next") as u16))?,
            _ => run(&mut a, "keys.bank-next")?,
        }
        see(&mut a);
        assert!(a.status.starts_with("Pads "), "{}", a.status);
    }
    assert_eq!((a.pad_bank(), a.midi.inst.pad), (Some(0), 3));
    heard.sort_unstable();
    assert!(heard.into_iter().eq(0..PADS as u8));
    run(&mut a, "keys.bank-previous")?;
    assert_eq!((a.pad_bank(), a.midi.inst.pad), (Some(7), 115));
    // A finger plays the pad that it sees, and nothing in the project moves.
    a.playing.drain().count();
    let Some(Board::Pads(all, _)) = a.board_of(Action::Touch(Part::Board)) else {
        anyhow::bail!("no pads");
    };
    let c = all[15];
    tap(&mut a, 1_000, (c.x + c.w / 2., c.y + c.h / 2.))?;
    let on = a.playing.drain().find_map(|m| match m.1 {
        LiveMidi::On { key, .. } => Some(key),
        _ => None,
    });
    assert_eq!(on, Some(p.key_of(127)));
    assert_eq!(steps(&a), 0);
    assert!(bytes(&a) == was);
    Ok(())
}
#[test]
fn the_pages_of_the_drum_machine_turn_the_same_banks() -> Result<()> {
    let mut a = every_pad()?;
    a.open_instrument()?;
    see(&mut a);
    for group in ["Pad", "Instrument"] {
        let there = |a: &Studio| {
            let mut all = a.panel.tools.iter();
            all.position(|t| (t.group, &*t.label) == (group, "Bank"))
        };
        // The first control goes through the pages.
        let mut turns = 0;
        while there(&a).is_none() {
            a.adjust(0, 1)?;
            see(&mut a);
            turns += 1;
            assert!(turns < 40, "no page with {group}");
        }
        a.midi.inst.pad = 18;
        for bank in [2, 3, 4, 5, 6, 7, 0, 1] {
            a.adjust(there(&a).unwrap(), 1)?;
            see(&mut a);
            assert_eq!((a.pad_bank(), a.midi.inst.pad), (Some(bank), bank * 16 + 2));
            let said = format!("{} of 8", bank + 1);
            assert_eq!(a.panel.tools[there(&a).unwrap()].value, said);
            // All sixteen are there to click.
            for pad in bank * 16..bank * 16 + 16 {
                let strip = sampler::Part::Strip(pad as u8, sampler::Fader::Name);
                find(
                    &a,
                    match group {
                        "Pad" => Action::Cell(pad),
                        _ => Action::Sampler(strip),
                    },
                );
            }
        }
    }
    Ok(())
}
#[test]
fn without_a_drum_machine_there_is_no_bank() -> Result<()> {
    let mut a = every_pad()?;
    a.now.track = 1;
    assert_eq!(a.pad_bank(), None);
    assert!(a.perform(number("keys.bank-next")).unwrap_err().to_string().contains("drum machine"));
    Ok(())
}

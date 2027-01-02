// SPDX-License-Identifier: GPL-3.0-or-later
//! What somebody meets who makes a first song from nothing.
use super::{
    shell_tests::*,
    tools::{Editor, Tool},
    *,
};
use crate::{
    paint::audit,
    session::Session,
};

fn words(a: &mut Studio) -> Vec<String> {
    audit::begin();
    see(a);
    audit::end().into_iter().map(|t| t.0).collect()
}
/// A project with one new instrument track, or with nothing.
fn fresh(tracks: usize) -> Result<Studio> {
    let mut a = Studio::from_session(Session::default(), "New".into());
    for _ in 0..tracks {
        // The first thing in the list is a track with an instrument.
        a.perform(commands::index("track.new"))?;
        key(&mut a, "Enter")?;
    }
    see(&mut a);
    Ok(a)
}

/// The synth that a new track begins with has no pages. The way to them leads
/// to where another instrument is chosen, and from that to its pages.
#[test]
fn the_way_to_an_instrument_leads_to_another_one() -> Result<()> {
    let mut a = fresh(1)?;
    let go = commands::index("go.instrument");
    assert_eq!(a.instrument_refusal(), None);
    a.perform(go)?;
    assert!(a.status.contains("Enter lists the others"), "{}", a.status);
    let plays = |a: &Studio| {
        let seq = a.now.session.tracks[0].lane.sequence.as_ref();
        format!("{:?}", seq.unwrap().instrument)
    };
    let before = plays(&a);
    key(&mut a, "Enter")?;
    go_on(&mut a)?;
    assert_ne!(plays(&a), before);
    assert_eq!(steps(&a), 2);
    // Without a track there is nowhere to go, and it says why.
    let mut none = fresh(0)?;
    assert!(none.instrument_refusal().is_some());
    assert!(none.perform(go).is_err() || !none.status.is_empty());
    Ok(())
}
#[test]
fn the_sound_page_opens_with_the_devices() -> Result<()> {
    let mut a = fresh(1)?;
    key(&mut a, "F7")?;
    let all = words(&mut a);
    // Both sheets have buttons of the same names for their own lists, so the
    // choice of the sheet tells which one it is.
    let at = all.iter().position(|t| t == "Page").context("no choice")?;
    assert_eq!(all[at + 1], "Device");
    assert!(all.iter().any(|t| t == "Add or remove"), "{all:?}");
    Ok(())
}
/// Time is marked and the playhead set before anything is there, for a first
/// recording that goes round in a loop or begins later than at the first bar.
#[test]
fn time_is_marked_in_an_empty_song() -> Result<()> {
    let mut a = fresh(1)?;
    assert!(a.now.session.end() <= 1);
    a.tool_pick(Editor::Arrange, Tool::Time)?;
    let (from, to) = (at(&a, 96_000, 0), at(&a, 288_000, 0));
    drag(&mut a, from, to)?;
    assert_eq!(a.arrange.range, Some((96_000, 288_000)));
    a.locate(480_000)?;
    assert_eq!(a.cursor, 480_000);
    // It stays there when the project changes.
    a.action(Action::Mute(0))?;
    assert_eq!(a.cursor, 480_000);
    Ok(())
}
#[test]
fn a_track_without_devices_counts_none() -> Result<()> {
    let mut a = fresh(1)?;
    a.action(Action::Tab(Tab::Devices))?;
    let all = words(&mut a);
    assert!(!all.iter().any(|t| t.contains("to 0 of")), "{all:?}");
    Ok(())
}
/// The roll has two tools under one key. Out of another tool the key goes back
/// to the last of them, and what the page says is what a drag does.
#[test]
fn the_draw_key_puts_another_tool_away() -> Result<()> {
    let mut a = super::tools::tests::in_roll()?;
    for (own, says) in [(Tool::Pencil, "draw"), (Tool::Pointer, "select")] {
        a.tool_pick(Editor::Notes, own)?;
        for other in [Tool::Time, Tool::Knife, Tool::Eraser, Tool::Spray] {
            a.tool_pick(Editor::Notes, other)?;
            let all = words(&mut a);
            let back = format!("To {says}");
            assert!(all.contains(&back), "{other:?}: {all:?}");
            key(&mut a, "T")?;
            assert_eq!(a.tool_of(Editor::Notes), Some(own), "{other:?}");
            assert!(a.status.to_lowercase().starts_with(says), "{}", a.status);
        }
        key(&mut a, "T")?;
        assert_ne!(a.tool_of(Editor::Notes), Some(own));
    }
    Ok(())
}
/// With no track there is one way alone to a first sequence, in another place
/// of its page. The palette and the help lead to it all the same.
#[test]
fn a_first_sequence_is_found_by_its_name() -> Result<()> {
    let find = |a: &mut Studio| {
        a.help_open(help::Place::topic("instrument.Drums"));
        a.help_show()
    };
    let palette = |a: &mut Studio| {
        let id = commands::index("midi.sequence.new-sequence");
        a.command_run(id, 1)
    };
    for lead in [palette as fn(&mut Studio) -> Result<()>, find] {
        let mut a = fresh(0)?;
        lead(&mut a)?;
        see(&mut a);
        assert_eq!(a.now.session.tracks.len(), 0);
        key(&mut a, "Enter")?;
        assert_eq!((a.now.session.tracks.len(), steps(&a)), (1, 1));
    }
    Ok(())
}

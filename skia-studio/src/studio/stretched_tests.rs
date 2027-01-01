// SPDX-License-Identifier: GPL-3.0-or-later
//! The card that stretches zones and pads as clips are stretched.
use super::*;

fn studio(kind: Kind, page: Page) -> Result<Studio> {
    let mut a = Studio::new(None)?;
    a.midi_tool(0, 1)?;
    while a.now.session.tracks[a.now.track]
        .sequence()?
        .patch
        .is_none_or(|p| p.kind != kind)
    {
        a.inst_next(1)?;
    }
    a.midi.roll.audition = false;
    a.open_instrument()?;
    let all = Page::all(kind);
    a.midi.inst.page = all.iter().position(|p| *p == page).unwrap();
    Ok(a)
}
/// A file of the user, taken in by dropping it.
fn give(a: &mut Studio) -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("tone.wav");
    let at = |i: usize| (i as f32 * 0.05).sin() * 0.3;
    let wave: Vec<f32> = (0..24_000).flat_map(|i| [at(i); 2]).collect();
    std::fs::copy(&crate::session::bank::keep(&wave)?.path, &path)?;
    a.offer(&path)?;
    while a.midi.inst.loading() {
        a.inst_tick()?;
        std::thread::sleep(Duration::from_millis(2));
    }
    Ok(())
}
fn place(a: &Studio, label: &str) -> usize {
    let tools = a.midi_tools();
    let at = tools
        .iter()
        .position(|t| t.group == CARD && t.label == label);
    at.unwrap_or_else(|| panic!("no {label}"))
}
fn value(a: &Studio, label: &str) -> String {
    a.midi_tools()[place(a, label)].value.clone()
}
fn turn(a: &mut Studio, label: &str, d: i32) -> Result<()> {
    let i = place(a, label);
    a.midi_tool(i, d)
}
fn patch(a: &Studio) -> &Patch {
    a.inst().unwrap().patch
}

/// What both have in common: every mode, its settings, one step for each.
fn goes(a: &mut Studio, now: impl Fn(&Patch) -> Option<Style>) -> Result<()> {
    assert_eq!((value(a, "Mode").as_str(), now(patch(a))), ("Off", None));
    for label in ["Setting", "Value"] {
        let e = turn(a, label, 1).unwrap_err().to_string();
        assert_eq!(e, "Choose a mode for the stretching first");
    }
    for mode in Mode::VOICES {
        let undo = a.undo.len();
        turn(a, "Mode", 1)?;
        assert!(a.undo.len() <= undo + 1);
        assert_eq!(value(a, "Mode"), mode.name());
        assert_eq!(now(patch(a)).unwrap().mode, mode);
        let all = settings(mode);
        if all.is_empty() {
            let e = turn(a, "Value", 1).unwrap_err().to_string();
            assert_eq!(e, "This mode has no settings");
            continue;
        }
        a.midi.inst.more.stretch = 0;
        for (setting, what) in all {
            assert_eq!(value(a, "Setting"), setting.lane_name());
            let was = now(patch(a)).unwrap();
            let d = if what.now(&was) < 1. { 1 } else { -1 };
            turn(a, "Value", d)?;
            let new = now(patch(a)).unwrap();
            assert_ne!(new, was, "{mode:?} {what:?}");
            assert_eq!(value(a, "Value"), setting.at(what.now(&new)));
            turn(a, "Setting", 1)?;
        }
    }
    // Round to the beginning, and back to the last one.
    turn(a, "Mode", 1)?;
    assert_eq!(now(patch(a)), None);
    turn(a, "Mode", -1)?;
    assert_eq!(now(patch(a)).unwrap().mode, *Mode::VOICES.last().unwrap());
    Ok(())
}

#[test]
fn a_zone_gets_the_modes_of_clips() -> Result<()> {
    let mut a = studio(Kind::Sampler, Page::ZoneStretch)?;
    assert!(turn(&mut a, "Mode", 1).is_err(), "there is no zone");
    give(&mut a)?;
    goes(&mut a, |p| {
        let z = &p.zones[0];
        assert_eq!(z.way == Way::Stretched, z.stretch.is_some());
        z.stretch
    })?;
    // The length is the one that the zone always had.
    let was = patch(&a).zones[0].beats;
    turn(&mut a, "Lasts beats", 1)?;
    assert_eq!(patch(&a).zones[0].beats, was + 1.);
    // Another way to play leaves the mode where it is found again.
    let all = Page::all(Kind::Sampler);
    let at = |page| all.iter().position(|p| *p == page).unwrap();
    a.midi.inst.page = at(Page::Setup);
    let tools = a.midi_tools();
    let way = tools.iter().position(|t| t.label == "Plays as").unwrap();
    a.midi_tool(way, 1)?;
    a.midi.inst.page = at(Page::ZoneStretch);
    assert_eq!(value(&a, "Mode"), "Off");
    a.midi.inst.page = at(Page::Setup);
    a.midi_tool(way, -1)?;
    a.midi.inst.page = at(Page::ZoneStretch);
    assert_eq!(value(&a, "Mode"), Mode::VOICES.last().unwrap().name());
    Ok(())
}

#[test]
fn a_pad_gets_the_modes_of_clips() -> Result<()> {
    let mut a = studio(Kind::Drums, Page::PadStretch)?;
    let e = turn(&mut a, "Mode", 1).unwrap_err().to_string();
    assert_eq!(e, "Give this pad a sample first");
    give(&mut a)?;
    let pad = a.midi.inst.pad;
    goes(&mut a, |p| p.pad(pad).stretch)?;
    for _ in 0..3 {
        turn(&mut a, "Lasts beats", 1)?;
    }
    assert_eq!(patch(&a).pad(pad).beats, 3.);
    assert_eq!(value(&a, "Lasts beats"), "3");
    for _ in 0..4 {
        turn(&mut a, "Lasts beats", -1)?;
    }
    assert_eq!(value(&a, "Lasts beats"), "As it is");
    Ok(())
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! Histograms, step rows, strum patterns and early notes where they meet the
//! rest of the program: lanes, presets, the help and the network.
use super::{browser::tests::settle, shell_tests::*, *};
use crate::{
    audio::automation::{self as auto, Owner, Param, Point, Shape},
    session::notefx::{rows::ROWS, strokes::strum, Chain, Device, Kind, MAX_DEVICES},
};
use commands::index;

const TRACK: Owner = Owner::Track(0);

/// A track of notes with these effects.
fn having(chain: Vec<Device>) -> Result<Studio> {
    let mut a = Studio::new(None)?;
    a.midi_fx("", |c| *c = Chain(chain))?;
    a.now.session.use_phrases_everywhere()?;
    a.now.session.check_whole()?;
    Ok(a)
}
fn fx(a: &Studio, i: usize) -> Device {
    let q = a.now.session.tracks[a.now.track].lane.sequence.as_ref();
    q.unwrap().fx.0[i].clone()
}
/// Every setting of a device, with what is in its steps.
fn full(kind: Kind) -> Device {
    let mut d = Device::new(kind);
    match kind {
        Kind::Rows => (0..ROWS).for_each(|r| d.shake_row(r, r as u64)),
        Kind::Strum => d = d.strummed(6),
        _ => {}
    }
    d
}

/// All of their settings, and every part of a step and of a stroke, have a name
/// and a lane that is kept with the project and can lie over the clips.
#[test]
fn every_setting_of_the_note_tools_has_a_lane_that_is_kept() -> Result<()> {
    let dir = tempfile::tempdir()?;
    for kind in [Kind::Rows, Kind::Strum, Kind::Humanize] {
        let mut a = having(vec![full(kind)])?;
        auto::settle_notes(&mut a.now.session.tracks[0].lane);
        let s = a.now.session.clone();
        let own = |p: &Param| matches!(p, Param::Notes { .. });
        let all: Vec<_> = auto::list(&s, TRACK).into_iter().filter(own).collect();
        assert_eq!(all.len(), full(kind).settings().count(), "{kind:?}");
        let mut one = s.clone();
        let mut names = std::collections::BTreeSet::new();
        for (n, p) in all.iter().enumerate() {
            let info = auto::info(&s, TRACK, p).with_context(|| format!("{p:?}"))?;
            assert!(
                names.insert(info.label()),
                "two are called {}",
                info.label()
            );
            assert_eq!(auto::fixed(&s, TRACK, p), None, "{}", info.label());
            let line = vec![
                Point::new(0, 0.25, Shape::Hold),
                Point::new(9_600, 0.75, Shape::Hold),
            ];
            auto::store(&mut one, TRACK, p, line)?;
            let over = one.with_shelf(TRACK, |f| f.cover = Some(p.clone()));
            assert!(over.is_some(), "{}", info.label());
            if n < 60 {
                assert!(one.with_shelf(TRACK, |f| f.open(p)).is_some());
            }
        }
        one.check_whole()?;
        let path = dir.path().join("lanes.tcs");
        one.save(&path, true)?;
        let back = Session::open(&path)?;
        assert!(back.shelf(TRACK) == one.shelf(TRACK), "{kind:?}");
        for p in &all {
            let line = auto::points(&back, TRACK, p).with_context(|| format!("{p:?} is gone"))?;
            assert_eq!(line.len(), 2, "{p:?}");
            assert_eq!(Some(line), auto::points(&one, TRACK, p), "{p:?}");
        }
    }
    Ok(())
}

/// A pattern that was made on the page is kept under a name, and comes back
/// stroke for stroke on another track.
#[test]
fn a_strum_pattern_is_kept_as_a_preset_and_used_again() -> Result<()> {
    let dir = tempfile::tempdir()?;
    // Something is in front of it, so that it is not the first one.
    let mut a = having(vec![Device::new(Kind::Transpose), Device::new(Kind::Strum)])?;
    browser::tests::begin(&mut a, dir.path());
    a.midi.fx.device = 1;
    a.perform(index("rows.open"))?;
    see(&mut a);
    // Up, a muted one, softer, faster, over the upper strings, and a swing.
    for k in [
        "Right",
        "Space",
        "Right",
        "Space",
        "Space",
        "Alt+Down",
        "Page Down",
        "Alt+Up",
        "Page Down",
        "Alt+Up",
    ] {
        key(&mut a, k)?;
    }
    a.adjust(8, 1)?;
    let made = fx(&a, 1);
    assert_eq!(made.get(strum::PATTERN), 1);
    assert!(
        made.strokes.len() == 3 && made.get(strum::SWING) > 0,
        "{made:?}"
    );
    a.perform(index("preset.save"))?;
    a.type_text("Evening strum")?;
    key(&mut a, "Enter")?;
    settle(&mut a)?;
    assert!(a.browser.form.is_none(), "{}", a.status);
    // Another track of notes without any effect.
    let seq = session::Sequence::new(120, 1);
    let t = session::sequence_track("Other".into(), seq, session::Voice::Saw, 0, &[])?;
    a.now.session.tracks.push(t);
    a.now.track = a.now.session.tracks.len() - 1;
    a.browser_panel()?;
    settle(&mut a)?;
    browser::tests::search(&mut a, "Evening strum")?;
    key(&mut a, "Enter")?;
    settle(&mut a)?;
    let mut got = fx(&a, 0);
    got.id = made.id;
    assert!(
        got.name.is_empty() || got.name == "Evening strum",
        "{}",
        got.name
    );
    got.name = made.name.clone();
    assert_eq!(got, made);
    Ok(())
}

#[test]
fn the_help_says_how_many_effects_a_track_may_have() {
    let text = include_str!("../help/en/editors.txt");
    let says = format!("up to {MAX_DEVICES} of them");
    assert!(text.contains(&says), "the help does not say \"{says}\"");
    assert!(MAX_DEVICES >= Kind::ALL.len() + 16);
}

/// Controls that come and go with the effect on show are found by name while
/// they are there, and say what is needed while they are not.
#[test]
fn the_palette_leads_to_the_controls_of_the_note_tools() -> Result<()> {
    use controls::Sheet;
    let effects = [Kind::Rows, Kind::Strum, Kind::Humanize];
    let mut led = std::collections::BTreeSet::new();
    let mut all = std::collections::BTreeSet::new();
    for held in [0, 2] {
        for i in 0..effects.len() {
            let mut a = having(effects.map(full).to_vec())?;
            let own = crate::session::notefx::rows::at(0, 1);
            a.midi_fx("", |c| c.0[0] = c.0[0].clone().with(own, held))?;
            a.desk.height = 740.;
            a.midi.fx.device = i;
            for (n, c) in commands::registry().list.iter().enumerate() {
                let commands::Run::Control(sheet @ Sheet::NoteFx, group, label, 1) = c.run else {
                    continue;
                };
                all.insert((group, label));
                let why = a.missing(sheet, group, label);
                let found = a.show_control(sheet, group, label);
                assert_eq!(why, a.blocked_in(n, &a.layers()), "{group} {label}");
                match why {
                    None => {
                        let t = &a.panel.tools[found.with_context(|| c.id.to_string())?];
                        assert_eq!((t.group, t.label.as_ref()), (group, label));
                        led.insert((group, label));
                    }
                    Some(why) => assert!(found.is_err(), "{label} is there despite: {why}"),
                }
            }
        }
    }
    // Patterns of other effects have these. Another test looks at them.
    for label in ["Show", "Steps", "Reset steps"] {
        led.insert(("Note effects", label));
    }
    led.insert(("Steps 13-16", "Part"));
    assert_eq!(led, all);
    Ok(())
}

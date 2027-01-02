// SPDX-License-Identifier: GPL-3.0-or-later
//! Jobs that took more keys or clicks than they should.
use super::{shell_tests::*, *};

/// What a command is for is in view, so nobody has to click there first.
#[test]
fn a_command_of_the_arrangement_is_chosen_by_name_from_the_page_below() -> Result<()> {
    let mut a = Studio::new(None)?;
    see(&mut a);
    for page in ["go.notes", "go.mixer", "go.devices"] {
        a.perform(commands::index(page))?;
        a.arrange.focus = false;
        see(&mut a);
        a.pick_none();
        a.toggle_palette()?;
        a.type_text("Select all clips")?;
        let p = a.desk.palette.as_ref().context("no palette")?;
        let first = p.rows.first().context("nothing found")?;
        assert!(first.category.starts_with("Arrangement") && first.why.is_none(), "{page}: {}", first.name);
        key(&mut a, "Enter")?;
        assert!(a.arrange.focus && a.picked().len() > 8, "{page}");
    }
    // And the other way round.
    a.perform(commands::index("go.launcher"))?;
    a.arrange.focus = true;
    see(&mut a);
    let scene = a.live.slot;
    a.toggle_palette()?;
    a.type_text("Next scene")?;
    let p = a.desk.palette.as_ref().context("no palette")?;
    let first = p.rows.first().context("nothing found")?;
    assert_eq!((first.name.as_str(), first.why), ("Next scene", None));
    key(&mut a, "Enter")?;
    assert!(!a.arrange.focus && a.live.slot == scene + 1);
    Ok(())
}

/// A list that opens with something that cannot be had now begins below it.
#[test]
fn a_list_begins_with_what_can_be_chosen() -> Result<()> {
    let mut a = Studio::new(None)?;
    a.perform(commands::index("go.devices"))?;
    see(&mut a);
    a.perform(commands::index("nest.add"))?;
    let p = a.desk.palette.as_ref().context("no list")?;
    assert!(p.rows[0].why.is_some(), "{} stands first", p.rows[0].name);
    assert!(p.at > 0 && p.rows[p.at].why.is_none());
    Ok(())
}

/// Whoever brings in a file goes on with its clip.
#[test]
fn an_imported_clip_has_the_keys() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("tone.wav");
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut w = hound::WavWriter::create(&path, spec)?;
    (0..48_000).try_for_each(|i| w.write_sample((i % 100) as i16 * 50))?;
    w.finalize()?;
    let mut a = Studio::new(None)?;
    see(&mut a);
    // What was chosen before is not what the keys are for.
    a.pick_clips(vec![(0, 0), (1, 0)]);
    a.arrange.focus = false;
    a.import_now(&path)?;
    assert!(a.arrange.focus, "{}", a.status);
    assert_eq!(a.picked(), [(a.now.session.tracks.len() - 1, 0)]);
    key(&mut a, "Ctrl+X")?;
    let clips = &a.now.session.tracks.last().context("no track")?.lane.clips;
    assert!(clips.iter().all(|c| c.is_blank()), "{}", a.status);
    // Who goes on in the browser keeps its keys.
    (a.arrange.focus, a.browser.keys) = (false, true);
    a.import_now(&path)?;
    assert!(!a.arrange.focus);
    Ok(())
}

/// An empty clip opens where there is something to hear.
#[test]
fn an_empty_clip_opens_at_the_keys_that_the_sampler_plays() -> Result<()> {
    use crate::audio::instruments::{Kind, Patch, Zone};
    for (ends, opens) in [(vec![(36, 47)], 47), (vec![(0, 50), (55, 70)], 60), (vec![(72, 84)], 72), (vec![], 60)] {
        let mut a = Studio::new(None)?;
        a.midi_tool(0, 1)?;
        let track = a.now.track;
        let lane = &mut a.now.session.tracks[track].lane;
        let mut patch = Patch::new(Kind::Sampler);
        patch.zones = ends
            .iter()
            .map(|&(low, high)| Zone { low, high, ..Zone::new("Tone".into(), 0, 48_000, low) })
            .collect();
        let sequence = lane.sequence.as_mut().context("no notes")?;
        sequence.patch = Some(Box::new(patch));
        sequence.notes.clear();
        a.now.id += 1;
        a.perform(commands::index("go.notes"))?;
        see(&mut a);
        assert!(a.midi.roll.notes().is_empty());
        assert_eq!(a.midi.roll.cursor.1, opens, "{ends:?}");
    }
    Ok(())
}

/// Three tracks and one reverb: nobody has to go to each strip.
#[test]
fn a_send_reaches_every_chosen_track_in_one_step() -> Result<()> {
    let mut a = strips::tests::mixing()?;
    let sends = |a: &Studio| {
        let all = a.now.session.tracks.iter();
        all.map(|t| t.lane.routing.sends.iter().map(|x| x.bus).collect::<Vec<_>>()).collect::<Vec<_>>()
    };
    let steps = a.undo.len();
    a.pick_tracks(vec![0, 2]);
    a.perform(commands::index("mixer.add-send"))?;
    let bus = a.now.session.routing.buses[0].id;
    assert_eq!(sends(&a), [vec![bus], vec![], vec![bus]]);
    assert_eq!(a.undo.len(), steps + 1);
    // One that has it already keeps its own level.
    a.pick_tracks(vec![1, 2]);
    a.now.session.tracks[2].lane.routing.sends[0].level = 0.25;
    a.now.track = 1;
    a.mixer_refresh();
    a.perform(commands::index("mixer.add-send"))?;
    assert_eq!(sends(&a), [vec![bus], vec![bus], vec![bus]]);
    assert_eq!(a.now.session.tracks[2].lane.routing.sends[0].level, 0.25);
    // A strip that is not among them goes alone.
    a.perform(commands::index("edit.undo"))?;
    a.perform(commands::index("edit.undo"))?;
    a.pick_tracks(vec![1, 2]);
    a.arrange.tracks.clear();
    a.now.track = 0;
    a.mixer_refresh();
    a.perform(commands::index("mixer.add-send"))?;
    assert_eq!(sends(&a).iter().filter(|s| !s.is_empty()).count(), 1);
    Ok(())
}

/// Nobody finds a curve of the master, so it says where the way goes on.
#[test]
fn the_master_says_how_the_whole_song_is_faded() -> Result<()> {
    let mut a = strips::tests::mixing()?;
    hold(&mut a, "Alt");
    let e = click(&mut a, Action::Master).unwrap_err().to_string();
    assert!(e.contains("Effects on the whole mix"), "{e}");
    assert!(commands::registry().list.iter().any(|c| &*c.name.said() == "Effects on the whole mix"));
    Ok(())
}

/// A new drum machine can be heard, and its first beat is drawn on its pads.
#[test]
fn a_new_drum_machine_plays_and_its_empty_clip_shows_the_pads() -> Result<()> {
    use crate::{audio::instruments::Kind, session::library::factory::Thing};
    let content = Thing::Instrument(Kind::Drums, None).content()?;
    let patch = content.rack().context("no kit")?.voice.clone();
    let Some(crate::session::preset::Voice::Collected(patch, _)) = patch else {
        panic!("no instrument");
    };
    assert!((0..16).all(|i| patch.pad_name(i).is_some()));
    let first = patch.key_of(0);
    let mut a = Studio::new(None)?;
    a.midi_tool(0, 1)?;
    let track = a.now.track;
    let lane = &mut a.now.session.tracks[track].lane;
    let sequence = lane.sequence.as_mut().context("no notes")?;
    sequence.play_with(*patch);
    sequence.notes.clear();
    a.now.id += 1;
    a.perform(commands::index("go.notes"))?;
    see(&mut a);
    assert!(a.midi.roll.drumming());
    assert_eq!(a.midi.roll.cursor.1, first);
    Ok(())
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! New tracks with and without defaults, in a folder made for the test.
use super::super::{
    shell_tests::*,
    templates::{At, Key, Part},
    *,
};
use super::{Kind, Source};
use crate::{bridge::Spot, session::takes::Monitor};
use std::time::Duration;

fn home() -> Result<(tempfile::TempDir, Studio)> {
    let dir = tempfile::tempdir()?;
    let mut a = Studio::new(None)?;
    a.shelf.root = Some(dir.path().canonicalize()?);
    Ok((dir, a))
}
fn run(a: &mut Studio, id: &str) -> Result<()> {
    a.perform(commands::index(id))
}
fn settle(a: &mut Studio) -> Result<()> {
    let limit = Instant::now() + Duration::from_secs(60);
    see(a);
    while a.stock_active() {
        ensure!(Instant::now() < limit, "Timed out");
        std::thread::sleep(Duration::from_millis(2));
        see(a);
    }
    Ok(())
}
fn one_of(a: &Studio, notes: bool) -> usize {
    let mut all = a.now.session.tracks.iter();
    all.position(|t| t.takes_notes() == notes).unwrap()
}

#[test]
fn without_a_default_they_are_plain_and_undone_in_one_step() -> Result<()> {
    let (_dir, mut a) = home()?;
    for (id, tracks, folders, buses) in [
        ("track.new-instrument", 1, 0, 0),
        ("track.new-audio", 1, 0, 0),
        ("track.new-folder", 0, 1, 1),
        ("track.new-bus", 0, 0, 1),
        ("track.new-plain", 1, 0, 0),
    ] {
        (a.now.track, a.arrange.folder) = (1, None);
        let size = |a: &Studio| {
            let s = &a.now.session;
            [s.tracks.len(), s.folders.len(), s.routing.buses.len()]
        };
        let (was, before) = (size(&a), steps(&a));
        run(&mut a, id)?;
        let now = size(&a);
        let more: Vec<usize> = now.iter().zip(was).map(|(a, b)| a - b).collect();
        assert_eq!(more, [tracks, folders, buses], "{id}");
        assert_eq!(steps(&a), before + 1, "{id}");
        if tracks == 1 {
            // Below the selected one, and selected itself.
            assert_eq!(a.now.track, 2, "{id}");
            assert!(a.now.session.tracks[2]
                .lane
                .clips
                .iter()
                .all(|c| c.is_blank()));
        }
        a.action(Undo)?;
        assert_eq!(size(&a), was, "{id}");
    }
    // The button above the tracks asks for the kind.
    see(&mut a);
    click(&mut a, Action::Command(commands::index("track.new") as u16))?;
    see(&mut a);
    click(&mut a, Overlay(Spot::Row(0)))?;
    go_on(&mut a)?;
    keys(&mut a, "Enter")?;
    assert!(a.status.contains("Audio 1"), "{}", a.status);
    Ok(())
}

#[test]
fn every_way_to_a_new_track_uses_the_default() -> Result<()> {
    let (_dir, mut a) = home()?;
    let (keys_at, audio_at) = (one_of(&a, true), one_of(&a, false));
    a.now.session.tracks[keys_at].lane.look.color = 5;
    a.now.session.tracks[keys_at].lane.volume = 0.3;
    a.now.session.tracks[keys_at].lane.record.monitor = Monitor::On;
    a.now.session.tracks[audio_at].lane.look.color = 7;
    for at in [keys_at, audio_at] {
        (a.now.track, a.arrange.folder) = (at, None);
        let before = steps(&a);
        run(&mut a, "track.save-default")?;
        see(&mut a);
        keys(&mut a, "Enter")?;
        assert!(!a.overlay(), "{}", a.status);
        assert_eq!(steps(&a), before, "the project was changed");
    }
    let sound = a.now.session.tracks[keys_at].lane.sound.clone();
    let name = a.now.session.tracks[keys_at].lane.name.clone();
    // The command, and the form.
    run(&mut a, "track.new-instrument")?;
    let l = &a.now.session.tracks[a.now.track].lane;
    assert_eq!(
        (l.look.color, l.volume, l.record.monitor),
        (5, 0.3, Monitor::On)
    );
    assert_eq!((&l.sound, l.name.as_str()), (&sound, &*format!("{name} 2")));
    assert!(l.clips.iter().all(|c| c.is_blank()));
    run(&mut a, "track.new")?;
    keys(&mut a, "Right Enter")?;
    assert_eq!(a.now.session.tracks[a.now.track].lane.look.color, 7);
    // The page of notes adds one with an empty clip to write in.
    a.midi_tool(0, 1)?;
    let l = &a.now.session.tracks[a.now.track].lane;
    assert!(l.look.color == 5 && !l.clips[0].is_blank());
    // Plain, whatever the default is.
    a.now.track = keys_at;
    run(&mut a, "track.new-plain")?;
    let l = &a.now.session.tracks[a.now.track].lane;
    assert_eq!((l.look.color, l.name.as_str()), (0, "Instrument 1"));
    Ok(())
}

#[test]
fn a_folder_and_a_bus_can_be_defaults_too() -> Result<()> {
    let (_dir, mut a) = home()?;
    a.pick_tracks(vec![0, 1]);
    a.group_tracks()?;
    let id = a.now.session.folders[0].id;
    a.folder_name(id, "Rhythm")?;
    a.now.session.routing.buses[0].gain = 0.4;
    a.now.session.folder_mut(id).unwrap().look.color = 4;
    a.pick_folder(id);
    run(&mut a, "track.save-default")?;
    // Without the tracks in it.
    keys(&mut a, "Down Down Down Right Enter")?;
    let count = a.now.session.tracks.len();
    run(&mut a, "track.new-folder")?;
    let s = &a.now.session;
    let f = s.folders.last().unwrap();
    assert_eq!(
        (f.name.as_str(), f.look.color, s.tracks.len()),
        ("Rhythm 2", 4, count)
    );
    assert_eq!(s.routing.bus(f.bus).unwrap().gain, 0.4);
    assert_eq!(s.routing.bus(f.bus).unwrap().name, "Rhythm 2");
    // Grouping makes one like it, with the tracks in it.
    a.pick_tracks(vec![2, 3]);
    let before = steps(&a);
    a.group_tracks()?;
    assert_eq!(steps(&a), before + 1);
    let s = &a.now.session;
    let f = s.folders.last().unwrap();
    assert_eq!((f.look.color, s.folder_tracks(f.id)), (4, 2..4));
    s.check_whole()?;

    run(&mut a, "track.new-bus")?;
    let id = a.now.session.routing.buses.last().unwrap().id;
    a.now.session.routing.buses.last_mut().unwrap().gain = 0.7;
    let mut f = dialog::Dialog::new(dialog::Purpose::NewTrack, "", vec![], "");
    f.items.push(dialog::Item::switch("", true, ""));
    assert!(a.usual_done(Kind::Bus, Source::Bus(id), &f)?);
    run(&mut a, "track.new-bus")?;
    let last = a.now.session.routing.buses.last().unwrap();
    assert_eq!((last.name.as_str(), last.gain), ("Bus 2", 0.7));
    Ok(())
}

#[test]
fn the_page_shows_defaults_and_takes_them_away() -> Result<()> {
    let (dir, mut a) = home()?;
    a.now.track = one_of(&a, true);
    run(&mut a, "track.save-default")?;
    keys(&mut a, "Enter")?;
    let file = dir.path().join("Templates/New tracks/Instrument track.tcs");
    let old = std::fs::read(&file)?;
    a.open_stock()?;
    settle(&mut a)?;
    assert!(a.stock.usual(0).is_some_and(|t| t.sketch.is_some()) && a.stock.usual(1).is_none());
    // It is no template.
    assert!(a.stock.cards.is_empty() && a.templates().is_empty());
    everywhere(&mut a, |hits, _| {
        let is = |h: &&Hit| matches!(h.action, Action::Stock(Part::Usual(_)));
        assert_eq!(hits.iter().filter(is).count(), 4);
    })?;
    // With the pointer into the trash, and with the keys back.
    see(&mut a);
    click(&mut a, Action::Stock(Part::Plain(0)))?;
    keys(&mut a, "Enter")?;
    settle(&mut a)?;
    assert!(!file.exists() && a.stock.usual(0).is_none());
    assert!(a.usual_piece(Kind::Instrument)?.is_none());
    assert_eq!(a.stock.gone.len(), 1);
    keys(&mut a, "Tab")?;
    assert_eq!(a.stock.at, At::Gone(0));
    keys(&mut a, "Enter")?;
    settle(&mut a)?;
    assert!(std::fs::read(&file)? == old && a.stock.gone.is_empty());
    // From the page into the project.
    let count = a.now.session.tracks.len();
    a.stock.at = At::Usual(0);
    a.stock_key(Key::Use)?;
    assert!(!a.stock_shown() && a.now.session.tracks.len() == count + 1);

    // One that is damaged is told about, and a plain one is there all the same.
    std::fs::write(&file, "not a project")?;
    run(&mut a, "track.new-instrument")?;
    assert!(a.status.contains("cannot be used"), "{}", a.status);
    assert_eq!(a.now.session.tracks.len(), count + 2);
    Ok(())
}

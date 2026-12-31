// SPDX-License-Identifier: GPL-3.0-or-later
use super::super::shell_tests::*;
use super::*;
use crate::audio::{phones::Beat, simulated::Output, Playback};
use std::time::Duration;

fn page() -> Result<Studio> {
    let mut a = Studio::new(None)?;
    a.open_cue()?;
    see(&mut a);
    Ok(a)
}
fn at(a: &mut Studio, group: &str, label: &str) -> usize {
    a.refresh_tools(900.);
    let mut all = a.panel.tools.iter();
    let found = all.position(|t| t.group == group && t.label == label);
    found.unwrap_or_else(|| panic!("no {group} {label}"))
}
fn shows(a: &mut Studio, group: &str, label: &str) -> String {
    let k = at(a, group, label);
    a.panel.tools[k].value.clone()
}
fn press(a: &mut Studio, group: &str, label: &str, d: i32) -> Result<()> {
    let k = at(a, group, label);
    a.adjust(k, d)
}

#[test]
fn the_metronome_is_set_on_the_page_and_kept_with_the_program() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("listening.json");
    let mut a = page()?;
    a.load_listening(Some(path.clone()));
    let (project, steps) = (a.now.id, steps(&a));
    // A file of somebody who never touched it is the one of before.
    a.beat_step(1)?;
    let text = std::fs::read_to_string(&path)?;
    assert!(!text.contains("click"), "{text}");
    press(&mut a, CLICK, "Sound", 1)?;
    press(&mut a, CLICK, "First beat", -1)?;
    press(&mut a, CLICK, "Volume", -1)?;
    assert_eq!(shows(&mut a, CLICK, "Sound"), "Wood");
    assert_eq!(shows(&mut a, CLICK, "First beat"), "Thump");
    assert_eq!(shows(&mut a, CLICK, "Volume"), "-1 dB");
    (0..40).try_for_each(|_| a.click_louder(1))?;
    assert_eq!(a.phones.style.level, LEVELS.1);
    // The bar at the cursor, beat by beat.
    assert_eq!(shows(&mut a, ACCENTS, "Beats in a bar"), "4, as here");
    press(&mut a, ACCENTS, "Beat", 1)?;
    press(&mut a, ACCENTS, "Beat", 1)?;
    press(&mut a, ACCENTS, "Its accent", 1)?;
    press(&mut a, ACCENTS, "Its accent", 1)?;
    assert_eq!(shows(&mut a, ACCENTS, "Whole bar"), "1.+.");
    // Another bar, typed at once.
    (0..3).try_for_each(|_| press(&mut a, ACCENTS, "Beats in a bar", 1))?;
    press(&mut a, ACCENTS, "Whole bar", 1)?;
    assert!(a.desk.entry.is_some(), "it asks");
    a.desk.entry = None;
    a.click_typed(7, "1..+.+.")?;
    assert_eq!(shows(&mut a, ACCENTS, "Whole bar"), "1..+.+.");
    assert!(a.click_typed(7, "1..+.+..").is_err() && a.click_typed(7, "loud").is_err());
    // All of it is there again after a start, and none of it in the project.
    let mut b = Studio::new(None)?;
    b.load_listening(Some(path));
    assert_eq!((b.phones.style, b.phones.beat), (a.phones.style, Beat::Cue));
    assert_eq!(b.phones.style.accents.text(4), "1.+.");
    assert_eq!((a.now.id, super::super::shell_tests::steps(&a)), (project, steps));
    // By a right click, and by an empty text.
    press(&mut a, ACCENTS, "Whole bar", -1)?;
    a.click_typed(4, "")?;
    assert_eq!(a.phones.style.accents, Default::default());
    Ok(())
}

#[test]
fn what_is_set_is_heard_while_it_plays() -> Result<()> {
    let heard = |style: Style, late: bool| -> Result<Vec<f32>> {
        let mut a = page()?;
        for t in &mut a.now.session.tracks {
            t.lane.volume = 0.;
        }
        (a.looping, a.cursor) = (false, 0);
        if !late {
            a.phones.style = style;
        }
        let (p, mut out) = Playback::simulated(&a.now.session, 0, false, RATE)?;
        a.play = Some(p);
        a.control.click = true;
        a.control_play();
        let turns = |out: &mut Output, n: usize| -> Vec<f32> {
            (0..n).flat_map(|_| out.play(480, Instant::now())).collect()
        };
        let mut all = turns(&mut out, 100);
        if late {
            a.click_change(|s| *s = style)?;
        }
        all.extend(turns(&mut out, 200));
        a.pause()?;
        Ok(all)
    };
    let style = Style {
        sound: Sound::Wood,
        level: 6,
        ..Style::default()
    };
    let usual = heard(Style::default(), false)?;
    let peak = |all: &[f32]| all.iter().fold(0f32, |m, x| m.max(x.abs()));
    assert!(peak(&usual) > 0.15);
    let other = heard(style, false)?;
    assert!(other != usual && peak(&other) > peak(&usual));
    let late = heard(style, true)?;
    let n = late.len();
    assert!(late[n - 48_000..] == other[n - 48_000..], "a change is heard soon");
    Ok(())
}

#[test]
fn the_click_track_is_a_file_of_the_beats_alone() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = page()?;
    a.shelf.root = Some(dir.path().into());
    a.phones.style.sound = Sound::Ping;
    press(&mut a, CLICK, "Click track", 1)?;
    let began = Instant::now();
    while a.mastering_busy() {
        assert!(began.elapsed().as_secs() < 60, "it does not end");
        std::thread::sleep(Duration::from_millis(5));
        a.mastering_tick()?;
    }
    assert!(a.status.starts_with("Exported click track"), "{}", a.status);
    let mut files = vec![];
    let mut dirs = vec![dir.path().to_path_buf()];
    while let Some(d) = dirs.pop() {
        for e in std::fs::read_dir(d)?.flatten() {
            match e.path().is_dir() {
                true => dirs.push(e.path()),
                false => files.push(e.path()),
            }
        }
    }
    let file = files.iter().find(|f| f.to_string_lossy().ends_with(".click.wav"));
    let mut file = hound::WavReader::open(file.context("no file")?)?;
    assert_eq!(u64::from(file.duration()), a.now.session.end());
    let peak = file.samples::<i32>().filter_map(|x| x.ok()).map(i32::abs).max();
    assert!(peak.unwrap_or(0) > 1_000);
    Ok(())
}

#[test]
fn nothing_about_the_metronomes_sound_is_reachable_from_the_network() {
    let list = commands::registry();
    let mine = list.list.iter().filter(|c| c.id.starts_with("click.") || c.id == "file.export-click");
    let all: Vec<_> = mine.map(|c| c.id.to_string()).collect();
    assert_eq!(all.len(), 7);
    for id in all {
        assert!(!control::net::host::allowed(&id), "{id}");
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! Solo, taps, the playhead, zoom and double-clicks.
use super::*;
use crate::{
    audio::simulated,
    studio::{
        arrange::Part as Lane,
        mixer::Part as Strip_,
        settings::{Follow, OnClip, OnTrack, Rows},
        shell_tests::*,
    },
};

fn solos(a: &Studio) -> Vec<bool> {
    let s = &a.now.session;
    let tracks = s.tracks.iter().map(|t| t.lane.solo);
    tracks
        .chain(s.routing.buses.iter().map(|b| b.solo))
        .collect()
}
fn on(all: &[bool]) -> Vec<usize> {
    (0..all.len()).filter(|&i| all[i]).collect()
}

#[test]
fn one_strip_alone_by_pointer_and_keys_and_everything_cleared() -> Result<()> {
    let mut a = Studio::new(None)?;
    let bus = a.now.session.routing.add("Room")?;
    a.action(Solo(0))?;
    a.action(Solo(3))?;
    let steps_before = steps(&a);
    // Shift+click on a track head. One step to undo.
    see(&mut a);
    let head = *a.hits.iter().find(|h| h.action == Solo(2)).unwrap();
    hold(&mut a, "Shift");
    a.press(head.x + 4., head.y + 4.)?;
    a.release()?;
    hold(&mut a, "");
    assert_eq!((on(&solos(&a)), steps(&a)), (vec![2], steps_before + 1));
    a.action(Undo)?;
    assert_eq!(on(&solos(&a)), [0, 3]);
    // In the mixer by keys, on a track and on the bus after the tracks.
    keys(&mut a, "Ctrl+2 Ctrl+Home Right Shift+O")?;
    assert_eq!(on(&solos(&a)), [1]);
    keys(&mut a, "Ctrl+End Left Shift+O")?;
    assert_eq!(on(&solos(&a)), [6]);
    assert!(a.now.session.routing.bus(bus).unwrap().solo);
    // Once more, and everything is heard again.
    keys(&mut a, "Shift+O")?;
    assert!(on(&solos(&a)).is_empty());
    // By pointer on the bus.
    see(&mut a);
    let s = find(&a, Action::Strip(Strip_::Solo(6)));
    hold(&mut a, "Shift");
    a.press(s.x + 3., s.y + 3.)?;
    a.release()?;
    hold(&mut a, "");
    assert_eq!(on(&solos(&a)), [6]);
    a.action(Solo(1))?;
    keys(&mut a, "Ctrl+U")?;
    assert!(on(&solos(&a)).is_empty());
    a.action(Undo)?;
    assert_eq!(on(&solos(&a)), [1, 6]);

    a.action(Mute(0))?;
    a.now.session.routing.buses[0].mute = true;
    keys(&mut a, "Ctrl+Shift+U")?;
    let s = &a.now.session;
    assert!(!s.tracks[0].lane.mute && !s.routing.buses[0].mute);
    let i = commands::index("track.clear-mutes");
    let why = a.blocked_in(i, &a.layers());
    assert_eq!(why, Some("Nothing is muted"));
    Ok(())
}

/// A folder with a bus is a strip like any other. One without only holds its
/// tracks together, so it is about those.
#[test]
fn folders_are_alone_and_safe_with_what_is_in_them() -> Result<()> {
    let mut a = Studio::new(None)?;
    a.now.session.fold_tracks(&[1, 2], "Pair")?;
    let id = a.now.session.folders[0].bus;
    a.arrange_refresh();
    keys(&mut a, "Ctrl+2")?;
    see(&mut a);
    let there = |a: &Studio| {
        let folder = |s: &mixer::Strip| matches!(s.lane, mixer::Lane::Folder(..));
        a.mixer.strips.iter().position(folder)
    };
    let n = there(&a).context("No strip")?;
    a.mixer_select(n)?;
    let count = a.now.session.tracks.len();
    if id != 0 {
        keys(&mut a, "Shift+O P")?;
        assert_eq!(on(&solos(&a)), [count]);
        assert!(a.now.session.routing.bus(id).unwrap().safe);
        keys(&mut a, "Shift+O P")?;
        assert!(on(&solos(&a)).is_empty());
        assert!(!a.now.session.routing.bus(id).unwrap().safe);
    }
    a.now.session.folders[0].bus = 0;
    a.mixer_refresh();
    a.mixer_select(there(&a).context("No strip")?)?;
    a.action(Solo(0))?;
    keys(&mut a, "Shift+O")?;
    assert_eq!(on(&solos(&a)), [1, 2]);
    keys(&mut a, "P")?;
    let safe = |a: &Studio| -> Vec<bool> {
        let all = a.now.session.tracks.iter();
        all.map(|t| t.lane.routing.safe).collect()
    };
    assert_eq!(on(&safe(&a)), [1, 2]);
    keys(&mut a, "P Shift+O")?;
    assert!(on(&safe(&a)).is_empty() && on(&solos(&a)).is_empty());
    Ok(())
}

/// Clearing solos and mutes works on every page, whatever else has keys there.
#[test]
fn clearing_solos_works_beside_modulators() -> Result<()> {
    let mut a = Studio::new(None)?;
    for page in ["Ctrl+1", "Ctrl+2", "F7", "Ctrl+F11"] {
        keys(&mut a, page)?;
        see(&mut a);
        assert!(a.sway_strip(), "{page}");
        a.action(Solo(1))?;
        a.action(Mute(0))?;
        keys(&mut a, "Ctrl+U Ctrl+Shift+U")?;
        assert!(on(&solos(&a)).is_empty(), "{page}");
        assert!(!a.now.session.tracks[0].lane.mute, "{page}");
    }
    Ok(())
}

#[test]
fn a_safe_strip_is_heard_through_the_solo_of_another() -> Result<()> {
    let mut a = Studio::new(None)?;
    keys(&mut a, "Ctrl+2 Ctrl+Home P")?;
    assert!(a.now.session.tracks[0].lane.routing.safe);
    a.action(Solo(1))?;
    let both = render(&a.now.session)?;
    a.solo_safe(Some(0), None)?;
    let one = render(&a.now.session)?;
    assert_ne!(both, one);
    // Exactly what the two sound like without the others.
    let mut plain = a.now.session.clone();
    for (i, t) in plain.tracks.iter_mut().enumerate() {
        (t.lane.solo, t.lane.mute) = (false, i > 1);
    }
    near(&both, &render(&plain)?, 1e-6);
    // By the right button, with a mark on the key, and kept in the file.
    see(&mut a);
    let s = *a.hits.iter().find(|h| h.action == Solo(0)).unwrap();
    let before = look(&mut a, SIZES[0]);
    a.adjust_at(s.x + 4., s.y + 6., -1)?;
    let after = look(&mut a, SIZES[0]);
    let bar = ((s.x + s.w / 2.) as i32, s.y as i32 + 3);
    let changed = (-2..=2)
        .any(|d| before.get_color((bar.0, bar.1 + d)) != after.get_color((bar.0, bar.1 + d)));
    assert!(changed && a.now.session.tracks[0].lane.routing.safe);
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("safe.tcs");
    a.now.session.save(&path, false)?;
    let s = Session::open(&path)?;
    assert!(s.tracks[0].lane.routing.safe && !s.tracks[1].lane.routing.safe);
    near(&render(&s)?, &both, 1e-6);
    // The solo of the safe strip itself still silences the others.
    a.solo_only(Some(0), None)?;
    let alone = render(&a.now.session)?;
    assert_ne!(alone, both);
    Ok(())
}

#[test]
fn a_projects_bytes_stay_the_same_until_something_new_is_used() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (one, two) = (dir.path().join("One.tcs"), dir.path().join("Two.tcs"));
    let mut a = Studio::new(None)?;
    a.now.session.routing.add("Room")?;
    a.now.session.tracks[0].lane.routing.id = 9;
    a.now.session.save(&one, false)?;
    let text = |p: &Path| -> Result<(Vec<u8>, String)> {
        let data = std::fs::read(p)?;
        let n = u64::from_le_bytes(data[8..16].try_into()?) as usize;
        let head = String::from_utf8(data[16..16 + n].to_vec())?;
        Ok((data, head))
    };
    let (before, head) = text(&one)?;
    // Nothing of this version is in it, so earlier ones can read it, and
    // files of earlier ones look exactly like this.
    assert!(head.contains("\"routing\"") && !head.contains("\"safe\""));
    // Opened, looked at, and saved over: the same bytes.
    a.open_project(&one)?;
    see(&mut a);
    keys(&mut a, "Ctrl+S")?;
    while a.job.is_some() {
        a.tick()?;
    }
    assert!(text(&one)?.0 == before && !a.dirty(), "{}", a.status);
    // An edit gives clips notes of their own. Beyond that, what is taken back
    // leaves nothing behind.
    a.now.session.phrased()?.save(&two, false)?;
    let edited = text(&two)?.0;
    a.solo_safe_here()?;
    a.now.session.save(&two, true)?;
    assert!(text(&two)?.1.contains("\"safe\":true"));
    a.solo_safe_here()?;
    a.now.session.save(&two, true)?;
    assert!(text(&two)?.0 == edited);
    a.action(Undo)?;
    a.action(Undo)?;
    a.now.session.save(&two, true)?;
    assert!(text(&two)?.0 == before);
    Ok(())
}

#[test]
fn taps_set_the_tempo_in_one_step() -> Result<()> {
    let mut a = Studio::new(None)?;
    let t = Instant::now();
    let ms = |n: u64| t + Duration::from_millis(n);
    a.tap_at(ms(0))?;
    assert_eq!((a.now.session.bpm, steps(&a)), (120.into(), 0));
    // Half a second is 120, then the taps settle around 100.
    for n in [600, 1210, 1795, 2400, 3000] {
        a.tap_at(ms(n))?;
    }
    assert_eq!(a.now.session.bpm, 100.07);
    assert_eq!(steps(&a), 1, "one step to undo");
    a.action(Undo)?;
    assert_eq!(a.now.session.bpm, 120);
    // After a rest it begins again, and stays within what can be stored.
    for n in [9000, 9100, 9200, 9300] {
        a.tap_at(ms(n))?;
    }
    assert_eq!((a.now.session.bpm, steps(&a)), (600.into(), 1));
    // Another change in between is a step of its own.
    a.action(Mute(0))?;
    a.tap_at(ms(10_300))?;
    assert_eq!(steps(&a), 3);
    // The section under the playhead is meant, and the pointer taps as well.
    a.cursor = 192_000;
    a.now.session.timing(session::Marker {
        frame: 192_000,
        bpm: 90.into(),
        meter: 4,
    })?;
    see(&mut a);
    let tap = Action::Tempo(pace::Part::Speed);
    let h = find(&a, tap);
    a.manners.taps = Default::default();
    assert!(h.y < 40. && h.w >= 36.);
    // How fast these are is measured, as the machine may hold them up.
    let mut times = vec![];
    for _ in 0..3 {
        let from = Instant::now();
        a.press(h.x + 9., h.y + 9.)?;
        times.push((from, Instant::now()));
        a.release()?;
        std::thread::sleep(Duration::from_millis(300));
    }
    let bpm = |two: Duration| 120. / two.as_secs_f64();
    let least = bpm(times[2].1 - times[0].0) - 0.01;
    let most = bpm(times[2].0 - times[0].1) + 0.01;
    let first = a.now.session.section(0).bpm;
    let there = a.now.session.section(192_000).bpm;
    assert!(
        first != there && (least..=most).contains(&there.f64()),
        "{there} is not within {least}..{most}"
    );
    Ok(())
}

#[test]
fn the_playhead_returns_stays_and_is_followed_as_set() -> Result<()> {
    let mut a = Studio::new(None)?;
    // As with Space, but on a device that is not there.
    let run = |a: &mut Studio, from: u64| -> Result<()> {
        a.cursor = from;
        a.manners.origin = Some(from);
        let (p, mut out) = Playback::simulated(&a.now.session, from, false, RATE)?;
        a.play = Some(p);
        out.settle();
        for _ in 0..12 {
            out.play(4096, Instant::now());
        }
        a.tick()?;
        ensure!(a.cursor > from, "it does not run");
        Ok(())
    };
    run(&mut a, 96_000)?;
    a.action(Play)?;
    assert!(a.play.is_none() && a.cursor > 96_000);
    a.prefs.set.pause = Pause::Return;
    run(&mut a, 96_000)?;
    a.action(Play)?;
    assert_eq!(a.cursor, 96_000);
    for (stop, want) in [(Stop::Song, 0), (Stop::Return, 96_000)] {
        a.prefs.set.stop = stop;
        run(&mut a, 96_000)?;
        a.action(Action::Stop)?;
        assert_eq!((a.cursor, a.play.is_none()), (want, true));
    }
    a.prefs.set.stop = Stop::Stay;
    run(&mut a, 96_000)?;
    a.action(Action::Stop)?;
    assert!(a.cursor > 96_000);

    (a.start, a.span) = (0, 96_000);
    a.cursor = 90_000;
    a.follow_playhead();
    assert_eq!(a.start, 0);
    a.cursor = 100_000;
    a.follow_playhead();
    assert_eq!(a.start, 100_000);
    a.prefs.set.follow = Follow::Smooth;
    a.follow_playhead();
    assert_eq!(a.start, 52_000);
    a.prefs.set.follow = Follow::Off;
    a.cursor = 0;
    a.follow_playhead();
    assert_eq!(a.start, 52_000);
    let _ = simulated::Output::settle;
    Ok(())
}

#[test]
fn views_fit_what_is_selected_and_zoom_around_the_pointer() -> Result<()> {
    let mut a = Studio::new(None)?;
    see(&mut a);
    // Clips, then marked time.
    a.pick_clips(vec![(2, 1), (2, 2)]);
    a.arrange.focus = true;
    let (from, to) = a.selected_time().unwrap();
    keys(&mut a, "Ctrl+Alt+F")?;
    assert!(a.start <= from && a.start + a.span >= to);
    assert!(a.span < (to - from) * 11 / 10);
    a.arrange.range = Some((48_000, 96_000));
    keys(&mut a, "Ctrl+Alt+F")?;
    assert!(a.start < 48_000 && a.start + a.span > 96_000 && a.span < 54_000);
    // The wheel keeps the time under the pointer, and so do two fingers.
    a.action(Fit)?;
    see(&mut a);
    let (x, y) = at(&a, 240_000, 1);
    let time = |a: &Studio| {
        let h = a.ruler().unwrap();
        a.start as f64 + ((x - h.x) / h.w) as f64 * a.span as f64
    };
    let was = time(&a);
    assert!(a.shell_wheel(x, y, 0., 1.));
    assert!(a.span < 768_000 && (time(&a) - was).abs() < 4.);
    let span = a.span;
    a.pinch(x, y, 2.)?;
    assert_eq!(a.span, span / 2);
    assert!((time(&a) - was).abs() < 4.);
    a.pinch(x, y, 0.5)?;
    assert_eq!(a.span, span / 2 * 2);

    // Notes in the piano roll, and a region in the clip editor.
    a.action(Select(0))?;
    a.action(Action::Tab(Tab::Notes))?;
    see(&mut a);
    a.arrange.focus = false;
    let whole = a.midi.roll.span();
    a.roll_key(roll::Key::Pick(1), false)?;
    keys(&mut a, "Ctrl+Alt+F")?;
    assert!(a.midi.roll.span() < whole / 3.);
    let g = find(&a, Roll(Part::Grid));
    let span = a.midi.roll.span();
    a.pinch(g.x + 50., g.y + 20., 0.5)?;
    assert!(a.midi.roll.span() > span * 1.5);
    a.action(Select(1))?;
    see(&mut a);
    a.wave_key(clip::Key::Extend(1), false)?;
    a.wave_key_up()?;
    a.arrange.range = None;
    keys(&mut a, "Ctrl+Alt+F")?;
    assert_eq!(a.status, "Marked region");

    // Rows: presets, and all at once.
    let mut a = wide(40)?;
    see(&mut a);
    keys(&mut a, "Ctrl+Alt+3")?;
    assert_eq!((a.arrange.zoom, a.prefs.set.rows), (1.6, Rows::Large));
    see(&mut a);
    let few = a.arrange.shown(0);
    keys(&mut a, "Ctrl+Alt+H")?;
    see(&mut a);
    assert!(a.arrange.shown(0) > few * 2);
    let mut b = Studio::new(None)?;
    see(&mut b);
    keys(&mut b, "Ctrl+Alt+4 Ctrl+Alt+H")?;
    see(&mut b);
    let all: f32 = b.arrange.heights.iter().sum();
    assert!(
        all <= b.arrange.room + 1. && all > b.arrange.room * 0.8,
        "{all}"
    );
    let field = Action::Arrange(Lane::Field);
    assert!(b.hits.iter().any(|h| h.action == field));
    Ok(())
}

#[test]
fn double_clicks_do_what_is_set() -> Result<()> {
    let mut a = Studio::new(None)?;
    see(&mut a);
    let twice = |a: &mut Studio, action: Action| -> Result<()> {
        see(a);
        let h = *a.hits.iter().find(|h| h.action == action).unwrap();
        let (x, y) = (h.x + h.w * 0.6, h.y + h.h * 0.7);
        for n in [1, 2] {
            a.wave_clicks(n);
            a.press(x, y)?;
            a.release()?;
        }
        Ok(())
    };
    twice(&mut a, Clip(3, 1))?;
    assert_eq!((a.tab, a.now.track, a.now.clip), (Tab::Notes, 3, 1));
    a.prefs.set.on_clip = OnClip::Name;
    twice(&mut a, Clip(4, 0))?;
    assert!(a.entering());
    keys(&mut a, "Esc")?;
    a.prefs.set.on_clip = OnClip::Nothing;
    a.action(Action::Tab(Tab::Devices))?;
    twice(&mut a, Clip(3, 1))?;
    assert!(a.tab == Tab::Devices && !a.typing());
    let name = |a: &mut Studio| -> Result<()> {
        see(a);
        let h = *a.hits.iter().find(|h| h.action == Select(2)).unwrap();
        for n in [1, 2] {
            a.wave_clicks(n);
            a.press(h.x + 20., h.y + 12.)?;
            a.release()?;
        }
        Ok(())
    };
    name(&mut a)?;
    assert!(a.entering() && a.now.track == 2);
    keys(&mut a, "Esc")?;
    a.prefs.set.on_track = OnTrack::Devices;
    a.action(Action::Tab(Tab::Notes))?;
    name(&mut a)?;
    assert!(a.tab == Tab::Devices && a.undo.is_empty());
    Ok(())
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! Sound behind the notes, against recordings whose tones and times are known.
use super::super::super::{
    commands,
    mixer::size_tests::frame,
    shell_tests::*,
    tools::tests::{all_looks, bytes, in_roll, nothing, BAR, BEAT, KEYS},
};
use super::*;
use crate::{
    paint,
    session::{notefx::Groove, tempo, Bpm, PPQ},
    theme::{self, Theme, *},
};
use std::time::Duration;

/// Tones of a key each: from, to, key.
fn tones(name: &str, frames: u64, all: &[(u64, u64, f64)]) -> Result<Track> {
    session::create(name.into(), |w| {
        for i in 0..frames {
            let on = all.iter().filter(|t| (t.0..t.1).contains(&i));
            let hz = |key: f64| 440. * ((key - 69.) / 12.).exp2();
            let one = |t: &(u64, u64, f64)| {
                (std::f64::consts::TAU * hz(t.2) * i as f64 / session::RATE as f64).sin() * 0.7
            };
            let x = on.map(one).sum::<f64>() as f32;
            w.write_sample(x)?;
            w.write_sample(x)?;
        }
        Ok(())
    })
}
/// The piano roll with a track of tones behind it: E in the second beat, and G
/// in the third.
fn ready(kind: Kind) -> Result<Studio> {
    let mut a = in_roll()?;
    let all = [(BEAT, 2 * BEAT, 64.), (2 * BEAT, 3 * BEAT, 67.)];
    a.now.session.tracks.push(tones("Voice", BAR, &all)?);
    a.now.id += 1;
    let i = a.now.session.tracks.len() - 1;
    let new = Source::of(&a.now.session.tracks, i);
    a.midi.roll.tools.look.behind = Behind {
        kind,
        track: Some(new),
    };
    done(&mut a)?;
    Ok(a)
}
/// Until all that is in view has been worked out.
fn done(a: &mut Studio) -> Result<()> {
    let limit = Instant::now() + Duration::from_secs(120);
    loop {
        see(a);
        if !a.behind_active() {
            return Ok(());
        }
        ensure!(Instant::now() < limit, "It takes too long");
        std::thread::sleep(Duration::from_millis(2));
    }
}
fn columns(a: &Studio) -> (Frame, usize) {
    let f = a.midi.roll.frame(a.roll_grid());
    (f, f.area.w as usize)
}
fn heights(a: &Studio) -> Vec<Option<f32>> {
    let (f, n) = columns(a);
    let s = a.behind_scene().unwrap();
    s.heights(&s.spans(&f, n, |i| f.area.x + i as f32))
}
fn colors(a: &Studio, keys: &[u8]) -> Vec<u8> {
    let (f, n) = columns(a);
    let s = a.behind_scene().unwrap();
    s.colors(&s.spans(&f, n, |i| f.area.x + i as f32), keys)
}
/// The column of a beat of the roll.
fn column(a: &Studio, beat: f64) -> usize {
    let (f, _) = columns(a);
    (f.x(beat * f64::from(PPQ)) - f.area.x) as usize
}

#[test]
fn a_wave_lies_where_the_sound_is_heard() -> Result<()> {
    let a = ready(Kind::Wave)?;
    let all = heights(&a);
    // Peaks are made of so many frames, so an edge is only as sharp.
    for (beat, loud) in [(0.5, false), (0.9, false), (1.1, true), (2.5, true), (2.9, true), (3.1, false)] {
        let h = all[column(&a, beat)].context("no clip there")?;
        assert_eq!(h > 0.6, loud, "{beat}: {h}");
        assert_eq!(h < 0.01, !loud, "{beat}: {h}");
    }
    // Fades and levels of the clip are in it.
    let mut b = ready(Kind::Wave)?;
    b.now.session.tracks.last_mut().unwrap().lane.clips[0].level.gain = 0.5;
    b.now.id += 1;
    let i = column(&a, 2.5);
    let (p, q) = (all[i].unwrap(), heights(&b)[i].unwrap());
    assert!((q / p - 0.5).abs() < 0.01, "{p} {q}");
    // A silenced one is not there, and so is none beside the clip.
    b.now.session.tracks.last_mut().unwrap().lane.clips[0].silent = true;
    assert!(b.behind_scene().unwrap().is_empty());
    Ok(())
}

#[test]
fn a_track_with_notes_shows_the_sound_that_it_has_as_well() -> Result<()> {
    for kind in [Kind::Wave, Kind::Spectrum] {
        let mut a = ready(kind)?;
        let keys: Vec<u8> = (55..76).collect();
        let picture = |a: &Studio| match kind {
            Kind::Wave => (heights(a), vec![]),
            _ => (vec![], colors(a, &keys)),
        };
        let own = picture(&a);
        // The same sound beside the notes themselves.
        let from = a.now.session.tracks.len() - 1;
        a.now.session.copy_clips_along(&[(from, 0)], 0, |_| Some(KEYS), false)?;
        assert!(a.now.session.tracks[KEYS].lane.mixed());
        a.now.id += 1;
        a.midi.roll.tools.look.behind.track = None;
        done(&mut a)?;
        assert!(a.behind_has(&a.now.session.tracks[KEYS]));
        // The copy may begin a frame later in its file, which only shows where
        // the sound begins and ends.
        let now = picture(&a);
        let wide = columns(&a).1;
        for beat in [0.5, 1.5, 2.5, 3.5] {
            let i = column(&a, beat);
            match kind {
                Kind::Wave => {
                    let [p, q] = [&now, &own].map(|x| x.0[i].unwrap());
                    assert!((p - q).abs() < 1e-3, "{beat}: {p} {q}");
                }
                _ => {
                    let row = |x: &[u8]| x.iter().skip(i).step_by(wide).copied().collect::<Vec<_>>();
                    let (p, q) = (row(&now.1), row(&own.1));
                    let far = p.iter().zip(&q).map(|(p, q)| p.abs_diff(*q)).max();
                    assert!(p.len() == keys.len() && far <= Some(2), "{beat}: {p:?} {q:?}");
                }
            }
        }
    }
    Ok(())
}

#[test]
fn a_spectrum_is_bright_on_the_rows_of_its_keys() -> Result<()> {
    let a = ready(Kind::Spectrum)?;
    let keys: Vec<u8> = (55..76).collect();
    let all = colors(&a, &keys);
    let wide = all.len() / keys.len();
    for (beat, key) in [(1.5, 64u8), (2.5, 67)] {
        let i = column(&a, beat);
        let at = |k: usize| all[k * wide + i];
        let top = (0..keys.len()).max_by_key(|k| at(*k)).unwrap();
        assert_eq!(keys[top], key, "at {beat}");
        assert!(at(top) > 220 && at(0) < 90, "{} {}", at(top), at(0));
    }
    let quiet = |beat: f64| (0..keys.len()).all(|k| all[k * wide + column(&a, beat)] < 12);
    assert!(quiet(0.3) && quiet(3.7));
    Ok(())
}

/// A track with notes and audio shows its own audio behind its own notes.
#[test]
fn a_track_with_both_kinds_has_its_own_sound_behind_its_notes() -> Result<()> {
    let mut a = in_roll()?;
    let all = [(BEAT, 2 * BEAT, 64.)];
    a.now.session.tracks.push(tones("Voice", BAR, &all)?);
    let i = a.now.session.tracks.len() - 1;
    a.now.session.move_clips(&[(i, 0)], 0, |_| Some(KEYS), false)?;
    assert!(a.now.session.tracks[KEYS].lane.mixed());
    a.now.id += 1;
    for kind in [Kind::Wave, Kind::Spectrum] {
        a.midi.roll.tools.look.behind = Behind { kind, track: None };
        done(&mut a)?;
        assert_eq!(a.behind_track(), Some(KEYS));
        assert!(!a.behind_scene().context("no picture")?.is_empty());
    }
    let keys: Vec<u8> = (55..76).collect();
    let row = colors(&a, &keys);
    let at = |key: u8, beat| row[(key - 55) as usize * (row.len() / keys.len()) + column(&a, beat)];
    assert!(at(64, 1.5) > 220 && at(64, 0.5) < 90 && at(57, 1.5) < 90);
    let tall = heights(&a);
    assert!(tall[column(&a, 1.5)].unwrap() > 0.6 && tall[column(&a, 2.5)].unwrap() < 0.01);
    // Without another track in mind, the command finds the track itself.
    a.midi.roll.tools.look.behind = Behind::default();
    a.perform(commands::index("tools.behind"))?;
    assert_eq!(a.behind_track(), Some(KEYS));
    Ok(())
}

/// Every tick is where `roll_frame` has it, which is where it is heard: with
/// swing, with a groove, in a clip that was cut, and where the tempo moves.
#[test]
fn it_follows_swing_grooves_cuts_and_the_tempo() -> Result<()> {
    let check = |a: &mut Studio, what: &str| -> Result<()> {
        a.now.id += 1;
        see(a);
        let s = a.behind_scene().context("nothing there")?;
        let mut seen = 0;
        for tick in (0..4 * PPQ).step_by(37) {
            if let Ok(frame) = a.roll_frame(tick.into()) {
                assert_eq!(s.frame(tick.into()), Some(frame), "{what} at {tick}");
                seen += 1;
            }
        }
        assert!(seen > 10, "{what}: {seen}");
        assert_eq!(s.frame(-1.), None);
        Ok(())
    };
    let mut a = ready(Kind::Wave)?;
    check(&mut a, "plain")?;
    a.now.session.tracks[KEYS].lane.swing = 40;
    check(&mut a, "swing")?;
    a.now.session.play.groove = Groove {
        on: true,
        shuffle: 80,
        ..Groove::default()
    };
    check(&mut a, "groove")?;
    a.now.session.resize_clips(&[(KEYS, 0)], true, BEAT as i64)?;
    check(&mut a, "cut")?;
    let point = |at, bpm: f64| tempo::Point {
        at,
        bpm: Bpm::from(bpm),
        ramp: true,
    };
    a.now.session.tempo.points = vec![point(0, 90.), point(2 * tempo::QUARTER, 170.)];
    check(&mut a, "tempo")?;
    Ok(())
}

#[test]
fn a_slot_has_the_other_slot_of_its_scene_with_its_rounds() -> Result<()> {
    let t = tones("Loop", BAR, &[(0, BEAT / 2, 60.)])?;
    let mut c = t.lane.clips[0].clone();
    c.len = BAR;
    c.set_cue(|cue| {
        cue.looped = true;
        (cue.loop_start, cue.loop_len) = (BEAT, 2 * BEAT);
    });
    let all = rounds(&c, 8 * BEAT);
    let spans: Vec<_> = all.iter().map(|c| (c.start, c.offset, c.len)).collect();
    assert_eq!(
        spans,
        [
            (0, 0, 3 * BEAT),
            (3 * BEAT, BEAT, 2 * BEAT),
            (5 * BEAT, BEAT, 2 * BEAT),
            (7 * BEAT, BEAT, 2 * BEAT),
        ]
    );
    c.set_cue(|cue| cue.looped = false);
    assert_eq!(rounds(&c, 8 * BEAT).len(), 1);
    Ok(())
}

/// Pixels of the rows, in every theme and contrast: the loud key is as bright
/// as it can be, and the notes stay readable in front of it.
#[test]
fn it_is_seen_in_every_theme_and_notes_stay_in_front() -> Result<()> {
    use crate::{studio::notelook::numbered, workspace::note_face};
    let mut a = ready(Kind::Spectrum)?;
    for theme in Theme::ALL {
        for contrast in [0, 3] {
            a.dress(theme, contrast);
            done(&mut a)?;
            let map = look(&mut a, SIZES[0]);
            let (f, _) = columns(&a);
            let far = |key: i32, beat: f64| {
                let x = f.x(beat * f64::from(PPQ));
                let c = map.get_color((x as i32, (f.y(key) + f.row / 3.) as i32));
                let want = lookup(BEHIND);
                let part = |s: u32, v: u8| (want >> s & 255).abs_diff(v.into());
                part(16, c.r()) + part(8, c.g()) + part(0, c.b())
            };
            // Beside the lines of the grid.
            let (loud, quiet) = (far(67, 2.63), far(66, 0.63));
            assert!(loud < 40 && quiet > loud + 25, "{theme:?} {contrast}: {loud} {quiet}");
            for v in [80u8, 127] {
                let all = (0..16).map(|i| ratio(note_face(numbered(i), v), BEHIND));
                let worst = all.fold(f32::MAX, f32::min);
                let least = if theme == Theme::HighContrast { 3. } else { 1.7 };
                assert!(worst >= least, "{theme:?} {contrast} at {v}: {worst:.2}");
            }
            // And the rows are not lost in it.
            let own = ratio(BEHIND, ROLL_ROW);
            assert!(own > 1.25, "{theme:?} {contrast}: {own:.2}");
        }
    }
    theme::wear(theme::Look::default());
    a.dress(Theme::Dark, 0);
    for kind in [Kind::Wave, Kind::Spectrum] {
        a.midi.roll.tools.look.behind.kind = kind;
        done(&mut a)?;
        assert_eq!(all_looks(&mut a, kind.name()), Vec::<String>::new());
        a.dress(Theme::Dark, 0);
    }
    Ok(())
}

#[test]
fn commands_choose_what_lies_there_and_no_project_changes() -> Result<()> {
    let mut a = ready(Kind::Nothing)?;
    a.midi.roll.tools.look.behind = Behind::default();
    let run = |a: &mut Studio, id: &str| a.perform(commands::index(id));
    nothing(&mut a, "the choices", |a| {
        assert!(a.behind_scene().is_none());
        run(a, "tools.behind")?;
        // The track of the notes has no sound, so it is the first with some.
        let i = a.behind_track().context("no track")?;
        assert!(!a.now.session.tracks[i].takes_notes(), "{}", a.status);
        assert_eq!(a.note_look().behind.kind, Kind::Wave);
        assert!(!a.behind_scene().unwrap().is_empty());
        run(a, "tools.behind")?;
        assert_eq!(a.note_look().behind.kind, Kind::Spectrum);
        done(a)?;
        run(a, "tools.behind-track")?;
        let all = a.behind_entries(None);
        assert_eq!(all.iter().filter(|e| e.name.starts_with('✓')).count(), 1);
        let n = all.iter().position(|e| e.name == "Voice").context("not listed")?;
        a.behind_run(n)?;
        assert_eq!(a.behind_name(), "Voice");
        a.behind_run(0)?;
        assert_eq!(a.behind_track(), Some(KEYS));
        assert!(a.behind_scene().unwrap().is_empty() && a.status.contains("No audio clips"));
        run(a, "tools.behind")?;
        assert!(a.behind_scene().is_none());
        Ok(())
    })
}

#[test]
fn a_window_keeps_it_and_the_track_keeps_its_place() -> Result<()> {
    let mut a = ready(Kind::Spectrum)?;
    let want = a.note_look().behind.clone();
    let plan = serde_json::to_string(&a.windows_plan())?;
    a.midi.roll.tools.look = NoteLook::default();
    let kept: Vec<displays::Glass> = serde_json::from_str(&plan)?;
    a.windows_build(displays::Mode::Normal, &kept, 1, false);
    see(&mut a);
    assert_eq!(a.note_look().behind, want);
    // Another place, then another name.
    let last = a.now.session.tracks.len() - 1;
    a.now.session.tracks.swap(last, last - 1);
    a.now.id += 1;
    see(&mut a);
    assert_eq!(a.behind_track(), Some(last - 1));
    a.now.session.tracks[last - 1].lane.name = "Singer".into();
    a.now.id += 1;
    see(&mut a);
    assert_eq!((a.behind_track(), a.behind_name()), (Some(last - 1), "Singer".into()));
    // Gone, it is said to be.
    a.now.session.tracks.remove(last - 1);
    a.now.id += 1;
    see(&mut a);
    assert!(a.behind_track().is_none() && a.behind_scene().is_none());
    assert_eq!(a.behind_name(), "Singer (not here)");
    // Two of one name are told apart.
    let two = [tones("A", 10, &[])?, tones("B", 10, &[])?, tones("A", 10, &[])?];
    let all: Vec<_> = (0..3).map(|i| Source::of(&two, i).find(&two)).collect();
    assert_eq!(all, [Some(0), Some(1), Some(2)]);
    Ok(())
}

/// The roll at its largest with twenty minutes in hundreds of clips behind it.
#[test]
fn drawing_stays_quick_with_a_picture_behind_the_notes() -> Result<()> {
    let mut a = ready(Kind::Nothing)?;
    let t = a.now.session.tracks.last_mut().unwrap();
    let one = t.lane.clips[0].clone();
    t.lane.clips = (0..600)
        .map(|k| session::Clip {
            start: k * BAR,
            ..one.clone()
        })
        .collect();
    a.now.id += 1;
    let fonts = paint::Fonts::new()?;
    let time = |a: &mut Studio, kind: Kind| -> Result<f64> {
        a.midi.roll.tools.look.behind.kind = kind;
        done(a)?;
        let mut best = f64::MAX;
        for _ in 0..12 {
            best = best.min(frame(a, &fonts)?);
        }
        Ok(best)
    };
    let plain = time(&mut a, Kind::Nothing)?;
    for kind in [Kind::Wave, Kind::Spectrum] {
        let with = time(&mut a, kind)?;
        println!("{}: {with:.1} ms, without {plain:.1} ms", kind.name());
        let more = if cfg!(debug_assertions) { 120. } else { 8. };
        assert!(with - plain < more, "{}: {with:.1} ms after {plain:.1} ms", kind.name());
    }
    Ok(())
}

#[test]
fn pages_are_given_back() -> Result<()> {
    let mut shelf = Shelf::default();
    let t = tones("One", 4 * session::RATE as u64, &[(0, 48_000, 60.)])?;
    let limit = Instant::now() + Duration::from_secs(60);
    while shelf.page(&t.media, 0, 0).is_none() {
        assert_eq!(shelf.tick(), None);
        ensure!(Instant::now() < limit, "It takes too long");
    }
    assert_eq!((shelf.pages.len(), shelf.wants.len()), (1, 0));
    // A look every four moments sees the same.
    while shelf.page(&t.media, 1, 0).is_none() {
        shelf.tick();
        ensure!(Instant::now() < limit, "It takes too long");
    }
    let (fine, rough) = (shelf.page(&t.media, 0, 0), shelf.page(&t.media, 1, 0));
    let (fine, rough) = (fine.unwrap(), rough.unwrap());
    assert!((0..16).all(|k| fine[4 * k] == rough[k]));
    // The audio is gone, and so is what was known about it.
    drop(t);
    shelf.tidy();
    assert!(shelf.pages.is_empty());
    // Audio that cannot be read is said once and not tried again.
    let t = tones("Two", 48_000, &[])?;
    std::fs::remove_file(&t.media.path)?;
    let broken = t.media.clone();
    shelf.page(&broken, 0, 0);
    let mut said = None;
    while said.is_none() {
        said = shelf.tick();
        ensure!(Instant::now() < limit, "It is not said");
    }
    assert!(said.unwrap().contains("missing"));
    assert!(shelf.page(&broken, 0, 0).is_some() && shelf.wants.is_empty());
    Ok(())
}
#[test]
fn a_project_is_the_same_with_it_on() -> Result<()> {
    let mut a = ready(Kind::Nothing)?;
    let before = bytes(&a.now.session)?;
    for kind in [Kind::Wave, Kind::Spectrum] {
        a.midi.roll.tools.look.behind.kind = kind;
        done(&mut a)?;
        assert!(bytes(&a.now.session)? == before);
    }
    Ok(())
}

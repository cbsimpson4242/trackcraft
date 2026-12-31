// SPDX-License-Identifier: GPL-3.0-or-later
//! Several fingers on pages other than the mixer: notes, pads, graphs and the
//! library.
use super::super::shell_tests::{at, find, look, middle, see, steps, wide};
use super::super::tools::tests::in_roll;
use super::board::Board;
use super::tests::{hand, slide, tap};
use super::*;
use crate::audio::{
    modular::{Kind as Block, Node},
    sound::{Kind as Sound, Module},
};
use session::{expression::Lane, LiveMidi};
use settings::{Board as Shape, Strike};

/// The page with keys, as large as the window has it.
fn keys(shape: Shape) -> Result<Studio> {
    let mut a = in_roll()?;
    a.prefs.set.board = shape;
    a.action(Action::Tab(Tab::Tools(board::KEYS)))?;
    see(&mut a);
    see(&mut a);
    a.playing.drain().count();
    Ok(a)
}
fn board(a: &Studio) -> Board {
    a.board_of(Action::Touch(Part::Board)).unwrap()
}
/// Places on different keys, with what they play there.
fn places(a: &Studio, n: usize) -> Vec<((f32, f32), (u8, u8))> {
    let h = find(a, Action::Touch(Part::Board));
    let b = board(a);
    let mut all: Vec<((f32, f32), (u8, u8))> = vec![];
    for k in 0..400 {
        let p = (
            h.x + 4. + k as f32 * (h.w - 8.) / 400.,
            h.y + h.h * (0.7 + (k % 5) as f32 * 0.06),
        );
        let Some(key) = b.at(p.0, p.1) else { continue };
        let far = all.last().is_none_or(|l| p.0 - l.0 .0 > h.w / n as f32 * 0.7);
        if far && all.iter().all(|o| o.1 .0 != key.0) {
            all.push((p, key));
        }
    }
    all.truncate(n);
    assert_eq!(all.len(), n);
    all
}
fn said(a: &mut Studio) -> Vec<LiveMidi> {
    a.playing.drain().map(|m| m.1).collect()
}

#[test]
fn ten_fingers_play_ten_notes_at_once_as_loud_as_their_places() -> Result<()> {
    let mut a = keys(Shape::Piano)?;
    let all = places(&a, 10);
    let from = steps(&a);
    for (n, ((x, y), (key, velocity))) in all.iter().enumerate() {
        hand(&mut a, &format!("{n} down finger {} {x} {y}", n + 1))?;
        // It is on its way with the contact, and not after some time.
        let on = LiveMidi::On {
            channel: 0,
            key: *key,
            velocity: *velocity,
        };
        assert_eq!(said(&mut a), [on]);
    }
    assert_eq!(a.board_marks().count(), 10);
    assert!(all.iter().all(|k| a.playing.lit(k.1 .0)));
    let loud: Vec<u8> = all.iter().map(|k| k.1 .1).collect();
    assert!(loud.iter().any(|v| *v < 105) && loud.iter().any(|v| *v > 115), "{loud:?}");
    see(&mut a);
    for (n, ((x, y), (key, _))) in all.iter().enumerate() {
        hand(&mut a, &format!("{} up finger {} {x} {y}", 900 + n, n + 1))?;
        assert_eq!(said(&mut a), [LiveMidi::Off { channel: 0, key: *key }]);
    }
    assert!(!a.playing.holding() && !a.touch.active());
    assert_eq!(steps(&a), from);
    Ok(())
}
#[test]
fn a_note_is_as_loud_as_its_place_or_as_pressure_or_always_the_same() -> Result<()> {
    let mut a = keys(Shape::Fourths)?;
    let Board::Pads(cells, _) = board(&a) else {
        panic!("no pads")
    };
    let c = cells[1];
    let x = c.x + c.w / 2.;
    let play = |a: &mut Studio, t: u64, y: f32, more: &str| -> Result<u8> {
        let up = t + 50;
        hand(a, &format!("{t} down pen 1 {x} {y} {more}\n{up} up pen 1 {x} {y}"))?;
        match said(a)[0] {
            LiveMidi::On { key, velocity, .. } => {
                assert_eq!(key, c.key);
                Ok(velocity)
            }
            m => panic!("{m:?}"),
        }
    };
    let (top, low) = (c.y + 1., c.y + c.h - 1.);
    let soft = play(&mut a, 0, top, "")?;
    let loud = play(&mut a, 100, low, "")?;
    assert!(soft < 25 && loud > 122, "{soft} {loud}");
    a.prefs.set.strike = Strike::Pressure;
    assert_eq!(play(&mut a, 200, top, "1")?, 127);
    assert!((play(&mut a, 300, low, "0.5")? as i32 - 72).abs() <= 1);
    // Where a screen tells none, the place counts.
    assert_eq!(play(&mut a, 400, top, "")?, soft);
    a.prefs.set.strike = Strike::Even;
    a.playing.velocity = 88;
    assert_eq!(play(&mut a, 500, top, "")?, 88);
    Ok(())
}
#[test]
fn every_finger_bends_its_own_note_and_changes_its_timbre() -> Result<()> {
    let mut a = keys(Shape::Fourths)?;
    let Board::Pads(cells, _) = board(&a) else {
        panic!("no pads")
    };
    let mid = |n: usize| (cells[n].x + cells[n].w / 2., cells[n].y + cells[n].h / 2.);
    let (p, q) = (mid(1), mid(4));
    let each = cells[1].x - cells[0].x;
    hand(
        &mut a,
        &format!(
            "0 down finger 1 {} {}\n2 down finger 2 {} {}",
            p.0, p.1, q.0, q.1
        ),
    )?;
    said(&mut a);
    // One pad further is a semitone in these rows, and two are two.
    let x = p.0 + each;
    hand(&mut a, &format!("20 move finger 1 {x} {}", p.1))?;
    let express = |key: u8, lane, value| LiveMidi::Express {
        channel: 0,
        key,
        lane,
        value,
    };
    assert_eq!(said(&mut a), [express(cells[1].key, Lane::Pitch, 100)]);
    let x = q.0 + 2. * each;
    hand(&mut a, &format!("30 move finger 2 {x} {}", q.1))?;
    assert_eq!(said(&mut a), [express(cells[4].key, Lane::Pitch, 200)]);
    // Up is brighter, and the bend stays.
    let y = q.1 - a.touch.mm(8.);
    hand(&mut a, &format!("40 move finger 2 {x} {y}"))?;
    assert_eq!(said(&mut a), [express(cells[4].key, Lane::Timbre, 500)]);
    // A finger that only trembles says nothing.
    let x = p.0 + each;
    hand(&mut a, &format!("50 move finger 1 {x} {}", p.1 + 1.))?;
    assert_eq!(said(&mut a), []);
    see(&mut a);
    hand(&mut a, "60 up finger 1 0 0\n61 up finger 2 0 0")?;
    // Without slides it plays the keys that it comes to.
    a.prefs.set.slides = false;
    let (x, y) = p;
    hand(
        &mut a,
        &format!(
            "100 down finger 1 {x} {y}\n120 move finger 1 {} {y}\n140 up finger 1 {} {y}",
            x + each,
            x + each
        ),
    )?;
    let ons: Vec<u8> = said(&mut a)
        .iter()
        .filter_map(|m| match m {
            LiveMidi::On { key, .. } => Some(*key),
            _ => None,
        })
        .collect();
    assert_eq!(ons[ons.len() - 2..], [cells[1].key, cells[2].key]);
    assert!(!a.playing.holding());
    Ok(())
}
#[test]
fn pads_lie_in_the_key_of_the_project_and_a_whole_key_is_in_tune() -> Result<()> {
    for shape in [Shape::Scale, Shape::Fourths, Shape::Kit, Shape::Piano] {
        let a = keys(shape)?;
        let b = board(&a);
        let (cells, wide) = match &b {
            Board::Pads(cells, wide) => (cells.clone(), *wide),
            Board::Piano(k) => {
                // An octave of the piano bends by an octave.
                let from = (k.x + 3., k.y + k.h - 3.);
                assert!((b.bend(from, k.w / k.whites() * 7.) - 1200.).abs() < 0.5);
                continue;
            }
        };
        let scale = a.board_scale();
        if shape == Shape::Scale {
            assert!(cells.iter().all(|c| c.inside && scale.has(c.key.into())));
            assert!(cells[0].root);
        }
        for row in cells.chunks(wide) {
            let c = row[0];
            let from = (c.x + c.w / 2., c.y + c.h / 2.);
            for (n, o) in row.iter().enumerate() {
                let cents = b.bend(from, o.x - c.x);
                let want = (f32::from(o.key) - f32::from(c.key)) * 100.;
                assert!((cents - want).abs() < 0.5, "{shape:?} {n}: {cents} {want}");
            }
        }
        let h = find(&a, Action::Touch(Part::Board));
        for c in &cells {
            assert!(c.x >= h.x - 0.1 && c.x + c.w <= h.x + h.w + 0.1);
            assert!(c.y >= h.y - 0.1 && c.y + c.h <= h.y + h.h + 0.1);
            assert!(c.w >= 40. && c.h >= 34., "{shape:?} {c:?}");
        }
    }
    Ok(())
}
#[test]
fn a_view_goes_on_below_a_finger_at_its_edge() -> Result<()> {
    let mut a = wide(3)?;
    see(&mut a);
    a.snap = false;
    (a.start, a.span) = (0, 192_000);
    see(&mut a);
    let start = |a: &Studio| a.now.session.tracks[1].lane.clips[1].start;
    let was = start(&a);
    let p = at(&a, was + 8000, 1);
    let h = a.field().unwrap();
    let from = steps(&a);
    let rim = h.x + h.w - 2.;
    let (x, y) = p;
    hand(
        &mut a,
        &format!("0 down finger 1 {x} {y}\n100 move finger 1 {} {y}\n120 move finger 1 {rim} {y}", x + 40.),
    )?;
    let (view, clip) = (a.start, start(&a));
    // It rests there, and pictures go by.
    for t in 0..30 {
        a.touch_tick(Duration::from_millis(136 + 16 * t))?;
    }
    assert!(a.start > view, "{} {view}", a.start);
    let gone = a.start - view;
    hand(&mut a, &format!("620 up finger 1 {rim} {y}"))?;
    let moved = start(&a) - clip;
    assert!(moved.abs_diff(gone) < 4000, "{moved} {gone}");
    assert_eq!(steps(&a), from + 1);
    // One that begins there and stays does not move it.
    let still = a.start;
    see(&mut a);
    hand(&mut a, &format!("2000 down finger 1 {rim} {y}\n2600 up finger 1 {rim} {y}"))?;
    assert_eq!(a.start, still);
    Ok(())
}
#[test]
fn two_fingers_hold_two_pads_of_a_patch() -> Result<()> {
    let mut a = wide(1)?;
    let mut p = audio::modular::Patch::default();
    for x in [2, 40] {
        let mut n = Node::new(Block::Pad);
        n.at = Some([x, 4]);
        p.add(n)?;
    }
    a.now.session.tracks[0].lane.modular = p;
    a.action(Action::Tab(Tab::Tools(11)))?;
    for _ in 0..3 {
        see(&mut a);
    }
    // Any place on a pad finds it.
    let c = find(&a, Action::Patch(patch::Part::Canvas));
    let mut found: [Vec<(f32, f32)>; 2] = Default::default();
    for i in 0..(c.w as i32 / 4) {
        for j in 0..(c.h as i32 / 4) {
            let q = (c.x + i as f32 * 4., c.y + j as f32 * 4.);
            let on = a.hit(q.0, q.1).is_some_and(|h| h.action == c.action);
            if let Some(id) = a.pad_at(q).filter(|_| on) {
                let ids = &a.now.session.tracks[0].lane.modular.nodes;
                found[ids.iter().position(|n| n.id == id).unwrap()].push(q);
            }
        }
    }
    let corner = |all: &[(f32, f32)]| (all[0], *all.last().unwrap());
    let [(l, m), (n, o)] = [corner(&found[0]), corner(&found[1])];
    let from = steps(&a);
    let set = |a: &Studio, i: usize| {
        let v = &a.now.session.tracks[0].lane.modular.nodes[i].params;
        (v[0], v[1])
    };
    let was = (set(&a, 0), set(&a, 1));
    slide(&mut a, 0, 20, &[(l, m), (o, n)])?;
    let (one, two) = (set(&a, 0), set(&a, 1));
    assert!(one.0 > 0.9 && one.1 < 0.1, "{one:?}");
    assert!(two.0 < 0.1 && two.1 > 0.9, "{two:?}");
    assert_eq!(steps(&a), from + 1);
    a.action(Undo)?;
    assert_eq!((set(&a, 0), set(&a, 1)), was);
    Ok(())
}
#[test]
fn two_fingers_hold_two_points_of_a_graph() -> Result<()> {
    use crate::audio::sound::eq;
    let mut a = wide(1)?;
    let mut m = Module::new(Sound::EqPlus);
    for (n, hz) in [(0, 200.), (1, 3000.)] {
        let at = eq::HEAD + n * eq::EACH;
        (m.params[at], m.params[at + 1]) = (1., hz);
        m.params[at + 2] = 5. - 10. * n as f32;
    }
    let sound = &mut a.now.session.tracks[0].lane.sound;
    sound.enabled = true;
    sound.insert(None, m)?;
    a.open_device(0)?;
    see(&mut a);
    let get = |a: &Studio, n: usize| {
        let p = &a.now.session.tracks[0].lane.sound.modules[0].params;
        let at = eq::HEAD + n * eq::EACH;
        (p[at + 1], p[at + 2])
    };
    let was = (get(&a, 0), get(&a, 1));
    let point = |a: &Studio, n| middle(find(a, Device(device::Part::Handle(n))));
    let (p, q) = (point(&a, 0), point(&a, 1));
    let from = steps(&a);
    slide(
        &mut a,
        0,
        20,
        &[(p, (p.0, p.1 - 40.)), (q, (q.0 + 50., q.1 + 30.))],
    )?;
    let (one, two) = (get(&a, 0), get(&a, 1));
    assert!(one.1 > was.0 .1 + 1. && (one.0 / was.0 .0 - 1.).abs() < 0.03, "{one:?}");
    assert!(two.1 < was.1 .1 - 1. && two.0 > was.1 .0 * 1.2, "{two:?}");
    assert_eq!(steps(&a), from + 1);
    a.action(Undo)?;
    assert_eq!((get(&a, 0), get(&a, 1)), was);
    Ok(())
}
#[test]
fn the_browser_scrolls_and_plays_and_gives_its_files_to_a_finger() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let files = dir.path().join("files");
    std::fs::create_dir_all(&files)?;
    for i in 0..18 {
        let name = format!("Tone {i:02}.wav");
        let mut w = hound::WavWriter::create(
            files.join(name),
            hound::WavSpec {
                channels: 1,
                sample_rate: 48_000,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            },
        )?;
        (0..4800).try_for_each(|k| w.write_sample((k % 90) as i16 * 100))?;
        w.finalize()?;
    }
    let mut a = wide(1)?;
    browser::tests::begin(&mut a, dir.path());
    a.folder_add(files.to_str().context("No text")?)?;
    browser::tests::settle(&mut a)?;
    a.browser_panel()?;
    a.browser_type("Tone")?;
    browser::tests::settle(&mut a)?;
    see(&mut a);
    // Rows by their place on the screen.
    let row = |a: &Studio, n: u16| middle(find(a, Action::Library(browser::Part::Row(n))));
    // Two fingers' breadths up, and other results come below the finger.
    assert_eq!(a.browser.top, 0);
    let (x, y) = row(&a, 4);
    slide(&mut a, 0, 20, &[((x, y), (x, y - 120.))])?;
    see(&mut a);
    let top = a.browser.top;
    assert!(top > 0, "it stayed");
    // A tap chooses one, and it is heard.
    let p = row(&a, 1);
    a.prefs.set.browser.hear = true;
    tap(&mut a, 9000, p)?;
    assert_eq!((a.browser.top, a.browser.at), (top, top + 1));
    // One that rests picks the file up, and lifts it into the lanes.
    let (p, q) = (row(&a, 2), at(&a, 48_000, 0));
    let count = a.now.session.tracks.len();
    let clips = |a: &Studio| -> usize { a.now.session.tracks.iter().map(|t| t.lane.clips.len()).sum() };
    let had = clips(&a);
    hand(&mut a, &format!("12000 down finger 1 {} {}", p.0, p.1))?;
    a.touch_tick(Duration::from_millis(12_600))?;
    assert!(a.browser.item().is_some_and(|i| i.about.name.starts_with("Tone ")));
    hand(&mut a, &format!("12700 move finger 1 {} {}", q.0, q.1))?;
    look(&mut a, (1160, 740));
    hand(&mut a, &format!("12800 up finger 1 {} {}", q.0, q.1))?;
    browser::tests::settle(&mut a)?;
    assert!(a.now.session.tracks.len() + clips(&a) > count + had, "{}", a.status);
    Ok(())
}
/// The least time of some rounds, as other programs may be at work.
fn least(mut f: impl FnMut()) -> f64 {
    (0..12)
        .map(|_| {
            let t = Instant::now();
            f();
            t.elapsed().as_secs_f64() * 1000.
        })
        .fold(f64::MAX, f64::min)
}
#[test]
fn ten_moving_fingers_leave_time_for_every_picture() -> Result<()> {
    let mut a = keys(Shape::Fourths)?;
    a.prefs.set.fingers = settings::Fingers::On;
    see(&mut a);
    let still = least(|| see(&mut a));
    let all = places(&a, 10);
    for (n, (p, _)) in all.iter().enumerate() {
        hand(&mut a, &format!("{n} down finger {} {} {}", n + 1, p.0, p.1))?;
    }
    let mut t = 100;
    let mut moves = |a: &mut Studio| {
        t += 8;
        for (n, (p, _)) in all.iter().enumerate() {
            let k = (t / 8 % 20) as f32;
            let id = crate::touch::Id(0x7463, n as i64 + 1);
            let at = Duration::from_millis(t + n as u64 / 4);
            let to = (p.0 + k * 1.5, p.1 - k);
            let mut c = Contact::new(id, Kind::Finger, Phase::Move, to, at);
            c.pressure = Some(k / 20.);
            a.touch(c).unwrap();
        }
        a.playing.drain().count();
    };
    // As fast as a screen tells, twice in every picture.
    let hands = least(|| {
        moves(&mut a);
        moves(&mut a);
    });
    let frame = least(|| {
        moves(&mut a);
        moves(&mut a);
        see(&mut a);
    });
    assert_eq!(a.board_marks().count(), 10);
    println!("picture {still:.2} ms, 20 movements {hands:.3} ms, both {frame:.2} ms");
    assert!(hands < if cfg!(debug_assertions) { 20. } else { 2. }, "{hands} ms");
    assert!(frame < still * 1.6 + hands + 4., "{frame} ms after {still} ms");
    Ok(())
}
/// The letters are a piano over the same notes, and neither takes one away that
/// the other still holds.
#[test]
fn letters_and_fingers_play_side_by_side_on_the_keys_page() -> Result<()> {
    use sdl2::keyboard::Scancode as S;
    let mut a = keys(Shape::Piano)?;
    a.piano_toggle()?;
    see(&mut a);
    said(&mut a);
    // One that a letter has as well.
    let letters = [S::A, S::S, S::D, S::F, S::G, S::H, S::J, S::K, S::L, S::W, S::E, S::T, S::Y, S::U];
    let mut found = None;
    for s in letters {
        assert!(a.piano_key(Some(s), true, false, false));
        let on = said(&mut a);
        a.piano_key(Some(s), false, false, false);
        said(&mut a);
        let [LiveMidi::On { key, .. }] = on[..] else { panic!("{on:?}") };
        let b = board(&a);
        let h = find(&a, Action::Touch(Part::Board));
        let y = h.y + h.h * 0.8;
        let mut across = (0..(h.w as usize)).map(|k| h.x + k as f32 + 0.5);
        if let Some(x) = across.find(|x| b.at(*x, y).is_some_and(|k| k.0 == key)) {
            found = Some((s, key, (x, y)));
            break;
        }
    }
    let (letter, key, (x, y)) = found.context("a key of both")?;
    for first in [false, true] {
        let mut t = a.touch.now.as_millis() as u64 + 500;
        a.piano_key(Some(letter), true, false, false);
        hand(&mut a, &format!("{t} down finger 1 {x} {y}"))?;
        assert!(a.playing.lit(key));
        t += 100;
        match first {
            true => drop(a.piano_key(Some(letter), false, false, false)),
            false => hand(&mut a, &format!("{t} up finger 1 {x} {y}"))?,
        }
        assert!(a.playing.lit(key), "the other one still holds it");
        t += 100;
        match first {
            false => drop(a.piano_key(Some(letter), false, false, false)),
            true => hand(&mut a, &format!("{t} up finger 1 {x} {y}"))?,
        }
        assert!(!a.playing.lit(key) && !a.playing.holding());
        let last = said(&mut a);
        assert!(matches!(last.last(), Some(LiveMidi::Off { key: k, .. }) if *k == key), "{last:?}");
    }
    // Digits, shortcuts and the key of the ring are left to the program.
    for s in [S::Num1, S::Application, S::F1, S::Up] {
        assert!(!a.piano_key(Some(s), true, false, false), "{s:?}");
    }
    Ok(())
}

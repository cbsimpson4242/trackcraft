// SPDX-License-Identifier: GPL-3.0-or-later
//! Playing with letters and on the drawn keys, without any sound card.
use super::*;
use crate::studio::shell_tests::*;

type Keys = Vec<(u8, u8)>;

pub(in crate::studio) fn down(a: &mut Studio, code: S) -> bool {
    a.piano_key(Some(code), true, false, false)
}
pub(in crate::studio) fn up(a: &mut Studio, code: S) {
    a.piano_key(Some(code), false, false, false);
}
/// What was played, as key and velocity. Zero lets go.
fn heard(a: &mut Studio) -> Vec<(u8, u8)> {
    risen(a).0
}
/// The same, and how fast keys came up.
fn risen(a: &mut Studio) -> (Keys, Keys) {
    let (mut keys, mut rose) = (vec![], vec![]);
    for (_, m, slot) in a.playing.drain() {
        assert_eq!(slot, SLOT);
        match m {
            LiveMidi::On { key, velocity, .. } => keys.push((key, velocity)),
            LiveMidi::Off { key, .. } => keys.push((key, 0)),
            LiveMidi::Lift { key, velocity, .. } => {
                // Right ahead of the end of its note.
                assert!(keys.iter().rev().find(|k| k.0 == key).unwrap().1 > 0);
                rose.push((key, velocity));
            }
            _ => panic!("{m:?}"),
        }
    }
    (keys, rose)
}

#[test]
fn letters_are_a_piano_by_their_place_and_shortcuts_wait() -> Result<()> {
    let mut a = Studio::new(None)?;
    assert!(!down(&mut a, S::A));
    keys(&mut a, "Ctrl+Alt+P")?;
    assert!(a.playing.on);
    see(&mut a);
    // The chip in the header is where the pointer turns it off again.
    let chip = find(&a, Action::Piano(Part::Letters));
    assert!(chip.y < 60. && chip.w > 60.);
    // Two rows from middle C up, with every key in its place.
    let rows = [
        (S::A, 60),
        (S::W, 61),
        (S::S, 62),
        (S::E, 63),
        (S::D, 64),
        (S::F, 65),
        (S::T, 66),
        (S::G, 67),
        (S::Y, 68),
        (S::H, 69),
        (S::U, 70),
        (S::J, 71),
        (S::K, 72),
        (S::O, 73),
        (S::L, 74),
        (S::P, 75),
        (S::Semicolon, 76),
        (S::Apostrophe, 77),
    ];
    for (code, key) in rows {
        assert!(down(&mut a, code));
        up(&mut a, code);
        assert_eq!(heard(&mut a), [(key, 96), (key, 0)], "{code:?}");
        assert!(a.playing.letter(key).is_some());
    }
    // A chord, held keys that repeat, and each let go by itself.
    down(&mut a, S::A);
    down(&mut a, S::D);
    a.piano_key(Some(S::A), true, true, false);
    down(&mut a, S::G);
    up(&mut a, S::D);
    assert_eq!(heard(&mut a), [(60, 96), (64, 96), (67, 96), (64, 0)]);
    assert!(a.playing.lit(60) && !a.playing.lit(64));
    // Octave and velocity reach the next notes, and held ones end as begun.
    down(&mut a, S::X);
    down(&mut a, S::C);
    up(&mut a, S::A);
    down(&mut a, S::A);
    assert_eq!(heard(&mut a), [(60, 0), (72, 88)]);
    // The window goes to the back: nothing hangs.
    a.piano_blur();
    assert_eq!(heard(&mut a), [(67, 0), (72, 0)]);
    assert!(!a.playing.holding());
    // Every letter waits, other keys and combinations go on.
    let id = a.now.id;
    for code in [S::S, S::R, S::Q, S::M, S::B, S::N, S::I, S::L] {
        assert!(down(&mut a, code), "{code:?}");
        up(&mut a, code);
    }
    assert!(!a.capturing() && a.now.id == id);
    for code in [S::Space, S::F1, S::Num1, S::Left, S::Return] {
        assert!(!down(&mut a, code), "{code:?}");
    }
    let saves = !a.piano_key(Some(S::S), true, false, true);
    assert!(saves, "Ctrl+S still saves");
    // Text fields and lists still take typing.
    keys(&mut a, "Ctrl+K")?;
    assert!(!down(&mut a, S::A) && !down(&mut a, S::Escape));
    keys(&mut a, "Esc Ctrl+F2")?;
    assert!(a.typing() && !down(&mut a, S::A));
    keys(&mut a, "Esc")?;
    heard(&mut a);
    // Esc gives the letters back and lets go of what sounds.
    down(&mut a, S::A);
    assert!(down(&mut a, S::Escape) && !a.playing.on);
    assert_eq!(heard(&mut a), [(72, 88), (72, 0)]);
    assert!(!down(&mut a, S::A));
    // The range of octaves keeps every letter on a key that exists.
    for _ in 0..20 {
        a.piano_octave(1)?;
    }
    a.piano_toggle()?;
    down(&mut a, S::Apostrophe);
    assert_eq!(heard(&mut a)[0].0, 125);
    Ok(())
}

/// Letters are notes also where the row of modulators, or assigning one, has
/// keys, and Esc ends whatever was begun last.
#[test]
fn letters_play_where_modulators_have_keys_and_esc_ends_one_thing_at_a_time() -> Result<()> {
    let mut a = Studio::new(None)?;
    keys(&mut a, "Ctrl+1")?;
    see(&mut a);
    let count = |a: &Studio| a.sway_chips().len();
    let before = count(&a);
    a.piano_toggle()?;
    // Shift and U would add a modulator, and D would change one.
    for code in [S::U, S::D] {
        assert!(down(&mut a, code));
        up(&mut a, code);
    }
    assert_eq!((heard(&mut a).len(), count(&a)), (4, before));
    a.piano_toggle()?;
    keys(&mut a, "Shift+U U")?;
    a.piano_toggle()?;
    assert!(a.sway.assign && a.playing.on);
    // As the window does it: what the piano leaves goes on as a shortcut.
    let esc = |a: &mut Studio| -> Result<()> {
        if !down(a, S::Escape) {
            keys(a, "Esc")?;
        }
        Ok(())
    };
    esc(&mut a)?;
    assert!(!a.sway.assign && a.playing.on);
    esc(&mut a)?;
    assert!(!a.playing.on);
    Ok(())
}

#[test]
fn drawn_keys_play_with_the_pointer_and_show_what_arrives() -> Result<()> {
    for size in SIZES {
        let mut a = Studio::new(None)?;
        look(&mut a, size);
        let field = find(&a, Seek);
        keys(&mut a, "Ctrl+Alt+J")?;
        look(&mut a, size);
        // The panel takes its room, and the rest makes it.
        let h = find(&a, Action::Piano(Part::Keys));
        assert!(h.y + h.h <= size.1 as f32 - 24. && h.w > 600.);
        assert_eq!(find(&a, Seek).w, field.w);
        let lowest = a.hits.iter().filter(|h| matches!(h.action, Tool(_) | Seek));
        assert!(lowest.map(|h| h.y + h.h).fold(0., f32::max) <= h.y);
        let shape = a.piano_shape(h.x, h.y, h.w, h.h);
        assert_eq!((shape.low, shape.last()), (36, 84));
        // Every key can be hit where it is drawn, softer above.
        for key in shape.low..=shape.last() {
            let (x, w, tall) = shape.place(key);
            let at = |part: f32| shape.at(x + w / 2., h.y + tall * part);
            let (soft, loud) = (at(0.05), at(0.95).unwrap());
            assert_eq!(loud.0, key);
            assert!(loud.1 > 110);
            if black(key) {
                assert!(soft.is_some_and(|s| s.0 == key && s.1 < 40));
            }
        }
        let spot = |key: u8| {
            let (x, w, tall) = shape.place(key);
            (x + w / 2., h.y + tall * 0.9)
        };
        // A drag plays one key after the other.
        a.press(spot(60).0, spot(60).1)?;
        a.motion(spot(62).0, spot(62).1);
        a.motion(spot(62).0 + 1., spot(62).1);
        a.motion(spot(61).0, spot(61).1);
        a.release()?;
        let (played, rose) = risen(&mut a);
        // A key also comes up as fast as the place of the pointer says.
        assert!(
            rose.iter().all(|r| r.1 > 100) && rose.len() == 3,
            "{rose:?}"
        );
        let keys_: Vec<(u8, bool)> = played.iter().map(|p| (p.0, p.1 > 0)).collect();
        assert_eq!(
            keys_,
            [
                (60, true),
                (60, false),
                (62, true),
                (62, false),
                (61, true),
                (61, false)
            ]
        );
        // Latched, notes go on until they are played again.
        keys(&mut a, "Ctrl+Alt+L")?;
        for key in [60, 64] {
            a.press(spot(key).0, spot(key).1)?;
            a.release()?;
        }
        assert!(a.playing.lit(60) && a.playing.lit(64));
        a.press(spot(60).0, spot(60).1)?;
        a.release()?;
        assert!(!a.playing.lit(60) && a.playing.lit(64));
        keys(&mut a, "Ctrl+Alt+L")?;
        assert!(!a.playing.holding());
        let ons = heard(&mut a);
        assert_eq!(ons.iter().filter(|m| m.1 > 0).count(), 2);
        assert_eq!(ons.iter().filter(|m| m.1 == 0).count(), 2);
        // Keys from a MIDI keyboard light up, and go out when it is lost.
        let plain = look(&mut a, size);
        let on = LiveMidi::On {
            channel: 3,
            key: 67,
            velocity: 90,
        };
        a.playing.watch(on, 0);
        let lit = look(&mut a, size);
        let (x, y) = spot(67);
        let px = (x as i32, y as i32 - 12);
        assert_ne!(plain.get_color(px), lit.get_color(px));
        a.playing.watch(
            LiveMidi::Off {
                channel: 3,
                key: 67,
            },
            0,
        );
        assert_eq!(plain.get_color(px), look(&mut a, size).get_color(px));
        // The buttons and their commands change the range within what MIDI has.
        click(&mut a, Action::Piano(Part::Wide(1)))?;
        click(&mut a, Action::Piano(Part::Low(1)))?;
        assert_eq!((a.prefs.set.low, a.prefs.set.octaves), (4, 5));
        for _ in 0..12 {
            a.piano_range(1, 1)?;
        }
        let s = &a.prefs.set;
        assert!(
            s.low * 12 + s.octaves * 12 <= 127,
            "{} {}",
            s.low,
            s.octaves
        );
        click(&mut a, Action::Piano(Part::Close))?;
        assert!(!a.playing.panel);
    }
    Ok(())
}

#[test]
fn takes_hear_the_letters_like_any_keyboard() -> Result<()> {
    let mut a = Studio::new(None)?;
    // Its first track still has notes of the oldest kind, which play as well.
    a.piano_toggle()?;
    assert!(a.status.starts_with("Letters play notes"));
    a.piano_toggle()?;
    a.action(New)?;
    a.piano_toggle()?;
    assert!(a.status.contains("plain tone"));
    // The take that a MIDI port would be recorded into.
    a.midi_take_for_tests();
    down(&mut a, S::A);
    a.tick()?;
    down(&mut a, S::G);
    std::thread::sleep(std::time::Duration::from_millis(30));
    a.tick()?;
    up(&mut a, S::A);
    up(&mut a, S::G);
    a.tick()?;
    a.notes_record()?;
    let t = a.now.session.tracks.last().context("no track")?;
    let notes = &t.lane.sequence.as_ref().unwrap().notes;
    let keys_: Vec<_> = notes.iter().map(|n| (n.key, n.velocity)).collect();
    assert_eq!(keys_, [(60, 96), (67, 96)]);
    // All notes off reaches what is held here, too.
    down(&mut a, S::A);
    a.panic()?;
    assert!(!a.playing.holding());
    Ok(())
}

/// The rule for every page: while letters play notes, all of them do, with and
/// without Shift, and so do the two keys beside L. Digits, all other signs and
/// whatever has Ctrl or Alt keep their meaning.
#[test]
fn letters_belong_to_the_piano_and_all_other_keys_to_the_page() -> Result<()> {
    use crate::studio::keymap::{ALT, CTRL};
    use sdl2::keyboard::Keycode;
    let mut a = Studio::new(None)?;
    a.piano_toggle()?;
    let (mut taken, mut left) = (0, 0);
    for c in &commands::registry().list {
        for k in &c.defaults {
            // By name, as nothing knows a layout without a window.
            let Some(code) = S::from_name(&k.key.name()) else {
                continue;
            };
            let held = k.mods & (CTRL | ALT) != 0;
            let name = k.key.into_i32();
            let letter = (Keycode::A.into_i32()..=Keycode::Z.into_i32()).contains(&name)
                || [Keycode::Semicolon, Keycode::Quote].contains(&k.key);
            if k.key == Keycode::Escape {
                continue;
            }
            let took = a.piano_key(Some(code), true, false, held);
            a.piano_key(Some(code), false, false, held);
            assert_eq!(took, letter && !held, "{k} of {}", c.id);
            taken += usize::from(took);
            left += usize::from(!took);
        }
    }
    assert!(taken > 100 && left > 300, "{taken} {left}");
    Ok(())
}

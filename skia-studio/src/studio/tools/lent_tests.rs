// SPDX-License-Identifier: GPL-3.0-or-later
//! Tools that are there for as long as their key or a finger is down.
use super::super::{
    super::{shell_tests::*, touch::tests::hand},
    tests::{in_roll, spans, studio, BAR, BEAT, KEYS},
    Part,
};
use super::*;
use sdl2::keyboard::Keycode as K;

fn arranged(a: &Studio) -> Tool {
    a.tool_of(Editor::Arrange).unwrap()
}
fn wait() {
    std::thread::sleep(TAP + Duration::from_millis(20));
}
fn split(a: &mut Studio, at_: u64) -> Result<()> {
    let p = at(a, at_, KEYS);
    a.press(p.0, p.1)?;
    a.release()
}

#[test]
fn a_tap_takes_a_tool_and_a_held_key_lends_it() -> Result<()> {
    let mut a = studio()?;
    key(&mut a, "7")?;
    a.key_up(Some(K::Num7))?;
    assert_eq!(arranged(&a), Tool::Knife, "a tap");
    // Held for a while and not used.
    key(&mut a, "5")?;
    assert_eq!(arranged(&a), Tool::Time);
    wait();
    // The key repeats while it is down.
    a.key(keymap::Chord::parse("5").unwrap(), true)?;
    a.key_up(Some(K::Num5))?;
    assert_eq!(arranged(&a), Tool::Knife);
    // Used at once, however short that was.
    key(&mut a, "4")?;
    a.key_up(Some(K::Num4))?;
    key(&mut a, "7")?;
    split(&mut a, BEAT)?;
    split(&mut a, 2 * BEAT)?;
    a.key_up(Some(K::Num7))?;
    assert_eq!(arranged(&a), Tool::Pointer);
    assert_eq!(spans(&a, KEYS).len(), 4, "it cut twice");
    // The same with the key that uses a tool.
    a.cursor = 3 * BEAT;
    a.now.track = KEYS;
    key(&mut a, "7")?;
    key(&mut a, "9")?;
    a.key_up(Some(K::Num9))?;
    a.key_up(Some(K::Num7))?;
    assert_eq!(arranged(&a), Tool::Pointer);
    // The key of the tool that is in hand already changes nothing.
    key(&mut a, "4")?;
    wait();
    a.key_up(Some(K::Num4))?;
    assert_eq!(arranged(&a), Tool::Pointer);
    Ok(())
}

#[test]
fn a_gesture_keeps_the_tool_it_began_with() -> Result<()> {
    let mut a = studio()?;
    key(&mut a, "8")?;
    let (p, q) = (at(&a, BEAT, KEYS), at(&a, BAR, KEYS));
    a.press(p.0, p.1)?;
    a.key_up(Some(K::Num8))?;
    assert_eq!(arranged(&a), Tool::Eraser, "the stroke goes on");
    a.motion(q.0, q.1);
    a.release()?;
    a.tick()?;
    assert_eq!(arranged(&a), Tool::Pointer);
    assert_eq!(spans(&a, KEYS).len(), 1, "one of two clips is gone");
    Ok(())
}

#[test]
fn keys_that_overlap_give_back_what_was_there_first() -> Result<()> {
    for first in [K::Num7, K::Num8] {
        let mut a = studio()?;
        key(&mut a, "7")?;
        key(&mut a, "8")?;
        wait();
        a.key_up(Some(first))?;
        let other = match first {
            K::Num7 => (K::Num8, Tool::Eraser),
            _ => (K::Num7, Tool::Knife),
        };
        assert_eq!(arranged(&a), other.1);
        a.key_up(Some(other.0))?;
        assert_eq!(arranged(&a), Tool::Pointer);
    }
    // One that was chosen meanwhile in another way stays.
    let mut a = studio()?;
    key(&mut a, "7")?;
    a.tool_pick(Editor::Arrange, Tool::Time)?;
    wait();
    a.key_up(Some(K::Num7))?;
    assert_eq!(arranged(&a), Tool::Time);
    // If the window loses the keys, nobody says that they came up.
    a.tool_pick(Editor::Arrange, Tool::Pointer)?;
    key(&mut a, "7")?;
    a.touch_lost()?;
    assert_eq!(arranged(&a), Tool::Pointer);
    a.key_up(Some(K::Num7))?;
    assert_eq!(arranged(&a), Tool::Pointer);
    Ok(())
}

#[test]
fn the_piano_and_text_fields_keep_their_keys() -> Result<()> {
    let mut a = in_roll()?;
    let own = |a: &Studio| (a.midi.roll.tools.tool, a.midi.roll.select);
    let before = own(&a);
    // Digits are free for tools while letters play.
    a.piano_toggle()?;
    key(&mut a, "7")?;
    assert_eq!(a.tool_of(Editor::Notes), Some(Tool::Knife));
    wait();
    a.key_up(Some(K::Num7))?;
    assert_eq!(own(&a), before);
    a.piano_toggle()?;
    // A digit in a name is a digit.
    a.arrange.focus = true;
    a.rename_row()?;
    let tool = arranged(&a);
    key(&mut a, "7")?;
    a.type_text("7")?;
    a.key_up(Some(K::Num7))?;
    assert_eq!(arranged(&a), tool);
    assert!(a.hands.loans.all.is_empty());
    key(&mut a, "Esc")?;
    Ok(())
}

#[test]
fn a_second_finger_holds_a_tool() -> Result<()> {
    let mut a = studio()?;
    a.prefs.set.fingers = settings::Fingers::On;
    a.prefs.set.glass = false;
    a.touch_window(1440., 900.);
    see(&mut a);
    see(&mut a);
    let knife = Action::Hand(Part::Pick(Editor::Arrange, Tool::Knife));
    let (x, y) = middle(find(&a, knife));
    let p = at(&a, BEAT, KEYS);
    let count = spans(&a, KEYS).len();
    hand(
        &mut a,
        &format!(
            "1000 down finger 1 {x} {y}\n1100 down finger 2 {} {}\n1140 up finger 2 {} {}",
            p.0, p.1, p.0, p.1
        ),
    )?;
    assert_eq!(arranged(&a), Tool::Knife);
    hand(&mut a, &format!("1200 up finger 1 {x} {y}"))?;
    a.tick()?;
    assert_eq!(arranged(&a), Tool::Pointer);
    assert_eq!(spans(&a, KEYS).len(), count + 1, "{}", a.status);
    // A tap switches, as ever. A finger that only rests there does not.
    hand(&mut a, &format!("3000 down finger 1 {x} {y}\n3080 up finger 1 {x} {y}"))?;
    assert_eq!(arranged(&a), Tool::Knife);
    let time = Action::Hand(Part::Pick(Editor::Arrange, Tool::Time));
    let (x, y) = middle(find(&a, time));
    hand(&mut a, &format!("5000 down finger 1 {x} {y}\n6000 up finger 1 {x} {y}"))?;
    assert_eq!(arranged(&a), Tool::Knife);
    Ok(())
}

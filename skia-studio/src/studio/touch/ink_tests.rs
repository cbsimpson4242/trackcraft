// SPDX-License-Identifier: GPL-3.0-or-later
//! Pens: pressure, the other end, the side button and how they lean.
use super::super::shell_tests::{at, find, middle, see, steps, wide};
use super::super::tools::{tests::in_roll, Editor, Tool as Hand};
use super::ring::Under;
use super::tests::hand;
use super::*;
use crate::audio::automation::{self as auto, Owner, Param};
use session::{expression::Lane, LiveMidi};
use settings::{Barrel, Source};

/// A roll with the pencil, and a place in it with room for a note.
fn drawing() -> Result<(Studio, (f32, f32))> {
    let mut a = in_roll()?;
    see(&mut a);
    a.tool_pick(Editor::Notes, Hand::Pencil)?;
    see(&mut a);
    let h = find(&a, Roll(roll::Part::Grid));
    let f = a.midi.roll.frame(a.roll_grid());
    let free = |p: (f32, f32)| {
        (0..12).all(|k| a.midi.roll.touch(&f, p.0 + k as f32 * 8., p.1).is_none())
    };
    let all = (0..60).flat_map(|r| (0..20).map(move |c| (c, r)));
    let mut all = all.map(|(c, r)| {
        (h.x + 30. + c as f32 * (h.w - 160.) / 20., h.y + 6. + r as f32 * (h.h - 12.) / 60.)
    });
    let p = all.find(|p| free(*p)).context("no room")?;
    Ok((a, p))
}
/// The velocity of the note that a pen draws with these pressures and tilts.
fn drawn(a: &mut Studio, t: u64, (x, y): (f32, f32), says: &[&str]) -> Result<u8> {
    let before = a.midi.roll.notes().to_vec();
    let mut text = format!("{t} down pen 1 {x} {y} {}\n", says[0]);
    for (k, s) in says.iter().enumerate().skip(1) {
        let x = x + k as f32 * 6.;
        text += &format!("{} move pen 1 {x} {y} {s}\n", t + 15 * k as u64);
    }
    let x = x + (says.len() - 1) as f32 * 6.;
    text += &format!("{} up pen 1 {x} {y}", t + 300);
    hand(a, &text)?;
    a.roll_sync();
    let new = a.midi.roll.notes().iter().find(|n| {
        !before.iter().any(|b| (b.tick, b.key) == (n.tick, n.key))
    });
    let v = new.with_context(|| format!("no note: {}", a.status))?.velocity;
    a.action(Undo)?;
    a.roll_sync();
    see(a);
    Ok(v)
}

#[test]
fn a_drawn_note_is_as_loud_as_the_pen_was_pressed() -> Result<()> {
    let (mut a, p) = drawing()?;
    // What the settings give a drawn note.
    let usual = a.midi.roll.velocity;
    let from = steps(&a);
    let soft = drawn(&mut a, 0, p, &["0.2", "0.25", "0.3", "0.1"])?;
    let loud = drawn(&mut a, 1000, p, &["0.2", "0.7", "1.0", "0.1"])?;
    assert_eq!(loud, 127, "the most counts, and not the end");
    assert!((35..40).contains(&soft), "{soft}");
    // What a pen does not say, or what is off, leaves the usual velocity.
    assert_eq!(drawn(&mut a, 2000, p, &["", "", ""])?, usual);
    a.prefs.set.notes = Source::Off;
    assert_eq!(drawn(&mut a, 3000, p, &["0.2", "0.7", "1.0"])?, usual);
    a.prefs.set.notes = Source::Tilt;
    assert_eq!(drawn(&mut a, 4000, p, &["1 0 0", "1 0 30", "1 0 30"])?, 64);
    assert_eq!(steps(&a), from);
    // A finger has no pressure that means anything here.
    a.prefs.set.notes = Source::Pressure;
    assert_eq!(a.midi.roll.velocity, usual);
    Ok(())
}
#[test]
fn a_pen_draws_the_level_of_a_curve_with_its_pressure() -> Result<()> {
    let go = |from: Source| -> Result<Vec<f32>> {
        let mut a = wide(2)?;
        a.strand_show(Owner::Track(0), Param::Volume)?;
        a.tool_pick(Editor::Lane, Hand::Pencil)?;
        a.prefs.set.curves = from;
        see(&mut a);
        see(&mut a);
        let graph = a.hits.iter().rev().find(|h| {
            matches!(h.action, Action::Arrange(arrange::Part::Strand(strands::Part::Graph(_))))
        });
        let h = *graph.context("no lane")?;
        let (x, y) = (h.x + h.w * 0.2, h.y + h.h * 0.5);
        let mut text = format!("0 down pen 1 {x} {y} 0.2\n");
        for k in 1..=20 {
            let p = 0.2 + k as f32 * 0.03;
            text += &format!("{} move pen 1 {} {y} {p}\n", k * 10, x + k as f32 * 8.);
        }
        text += &format!("400 up pen 1 {} {y}", x + 160.);
        hand(&mut a, &text)?;
        let all = auto::points(&a.now.session, Owner::Track(0), &Param::Volume);
        let all = all.with_context(|| format!("nothing drawn: {}", a.status))?;
        let (from, to) = (a.at(x + 4.), a.at(x + 156.));
        Ok((0..5)
            .map(|k| auto::value(&all, from + (to - from) * k / 4).unwrap())
            .collect())
    };
    let level = go(Source::Off)?;
    assert!(level.iter().all(|v| (v - 0.5).abs() < 0.08), "{level:?}");
    let rises = go(Source::Pressure)?;
    assert!(rises.windows(2).all(|w| w[1] > w[0] + 0.05), "{rises:?}");
    assert!(rises[0] < 0.3 && rises[4] > 0.7, "{rises:?}");
    Ok(())
}
#[test]
fn the_other_end_erases_with_any_tool_and_only_there() -> Result<()> {
    for tool in [Hand::Pencil, Hand::Pointer, Hand::Knife] {
        let mut a = in_roll()?;
        a.tool_pick(Editor::Notes, tool)?;
        see(&mut a);
        let h = find(&a, Roll(roll::Part::Grid));
        let f = a.midi.roll.frame(a.roll_grid());
        let on = (0..4000).find_map(|k| {
            let p = (
                h.x + 20. + (k % 80) as f32 * (h.w - 40.) / 80.,
                h.y + 4. + (k / 80) as f32 * (h.h - 8.) / 50.,
            );
            a.midi.roll.touch(&f, p.0, p.1).map(|_| p)
        });
        let (x, y) = on.context("a note")?;
        let (n, from) = (a.midi.roll.notes().len(), steps(&a));
        hand(&mut a, &format!("0 hover eraser 1 {x} {y}"))?;
        assert_eq!(a.tool_at(Roll(roll::Part::Grid)).map(|t| t.1), Some(Hand::Eraser));
        hand(&mut a, &format!("20 down eraser 1 {x} {y}\n90 up eraser 1 {x} {y}"))?;
        a.roll_sync();
        assert_eq!(a.midi.roll.notes().len(), n - 1, "{tool:?}: {}", a.status);
        assert_eq!(steps(&a), from + 1);
        assert_eq!(a.tool_of(Editor::Notes), Some(tool), "what is in hand stays there");
        assert_eq!(a.tool_at(Roll(roll::Part::Grid)).map(|t| t.1), Some(tool));
    }
    // In the arrangement it takes the clips that it crosses.
    let mut a = wide(2)?;
    see(&mut a);
    let n = a.now.session.tracks[1].lane.clips.len();
    let (p, q) = (at(&a, 50_000, 1), at(&a, 110_000, 1));
    let mut text = format!("0 down eraser 1 {} {}\n", p.0, p.1);
    for k in 1..=10 {
        let x = p.0 + (q.0 - p.0) * k as f32 / 10.;
        text += &format!("{} move eraser 1 {x} {}\n", k * 20, p.1);
    }
    text += &format!("300 up eraser 1 {} {}", q.0, q.1);
    hand(&mut a, &text)?;
    assert_eq!(a.now.session.tracks[1].lane.clips.len(), n - 2, "{}", a.status);
    Ok(())
}
#[test]
fn the_side_button_opens_the_ring_or_takes_hold_of_the_view() -> Result<()> {
    let mut a = wide(20)?;
    see(&mut a);
    let from = steps(&a);
    let (x, y) = at(&a, 60_000, 1);
    hand(&mut a, &format!("0 down pen 1 {x} {y} 0.5 barrel"))?;
    assert_eq!(a.ring().map(|r| r.under), Some(Under::Clip));
    // To the lower right is the fourth action, which is Mute.
    hand(
        &mut a,
        &format!("50 move pen 1 {} {}\n70 up pen 1 {} {}", x + 60., y + 60., x + 60., y + 60.),
    )?;
    assert!(a.ring().is_none());
    assert_eq!(steps(&a), from + 1, "{}", a.status);
    // Above the glass it opens there and waits for a tap.
    see(&mut a);
    hand(&mut a, &format!("900 hover pen 1 {x} {y}\n920 hover pen 1 {x} {y} 0 barrel"))?;
    assert!(a.ring().is_some());
    a.touch.ring = None;
    a.prefs.set.barrel = Barrel::Pan;
    // Near enough that there is something to the right of the window.
    a.span = 96_000;
    (a.start, a.first) = (48_000, 4);
    see(&mut a);
    let (start, first) = (a.start, a.first);
    let mut text = format!("2000 down pen 1 {x} {y} 0.5 barrel\n");
    for k in 1..=8 {
        let (x, y) = (x - 15. * k as f32, y - 20. * k as f32);
        text += &format!("{} move pen 1 {x} {y} 0.5 barrel\n", 2000 + 20 * k);
    }
    text += &format!("2400 up pen 1 {} {}", x - 120., y - 160.);
    hand(&mut a, &text)?;
    assert!(a.start > start && a.first > first, "{} {}", a.start, a.first);
    assert_eq!(steps(&a), from + 1);
    Ok(())
}
#[test]
fn a_pen_that_leans_on_a_key_changes_its_timbre() -> Result<()> {
    let mut a = wide(1)?;
    a.action(Action::Tab(Tab::Tools(board::KEYS)))?;
    see(&mut a);
    see(&mut a);
    let (x, y) = middle(find(&a, Action::Touch(Part::Board)));
    let y = y + 60.;
    let timbre = |a: &mut Studio, t: u64| -> Result<Vec<i16>> {
        a.playing.drain().count();
        hand(
            a,
            &format!(
                "{t} down pen 1 {x} {y} 0.5 0 0\n{} move pen 1 {x} {y} 0.5 30 0\n{} up pen 1 {x} {y}",
                t + 20,
                t + 60
            ),
        )?;
        let all = a.playing.drain().map(|m| m.1);
        Ok(all
            .filter_map(|m| match m {
                LiveMidi::Express { lane: Lane::Timbre, value, .. } => Some(value),
                _ => None,
            })
            .collect())
    };
    assert!(timbre(&mut a, 0)?.is_empty());
    a.prefs.set.tilt = true;
    assert_eq!(timbre(&mut a, 1000)?.first(), Some(&500));
    Ok(())
}

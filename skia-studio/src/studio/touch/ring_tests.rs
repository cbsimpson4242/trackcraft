// SPDX-License-Identifier: GPL-3.0-or-later
//! The ring of actions and the modifier keys on the screen.
use super::super::shell_tests::{at, find, key, look, middle, see, steps, wide};
use super::super::tools::{
    switch,
    tests::{in_audio, in_roll, HITS},
    Editor, Held as Keys, Tool as Hand,
};
use super::held::{Mod, Stays};
use super::ring::{Under, AROUND, PLACES};
use super::tests::{hand, slide, tap};
use super::*;
use commands::{index, registry};

/// A studio with sizes for fingers.
pub fn fingers(mut a: Studio) -> Studio {
    a.prefs.set.fingers = settings::Fingers::On;
    a.prefs.set.glass = false;
    a.touch_window(1440., 900.);
    see(&mut a);
    see(&mut a);
    a
}
/// A finger that comes down and rests until the ring is there.
pub fn rest(a: &mut Studio, ms: u64, (x, y): (f32, f32)) -> Result<()> {
    hand(a, &format!("{ms} down finger 1 {x} {y}"))?;
    a.touch_tick(Duration::from_millis(ms + 600))
}
pub fn lift(a: &mut Studio, ms: u64, (x, y): (f32, f32)) -> Result<()> {
    hand(
        a,
        &format!("{ms} move finger 1 {x} {y}\n{} up finger 1 {x} {y}", ms + 20),
    )
}

#[test]
fn every_ring_has_commands_that_exist_and_none_twice() {
    for u in Under::ALL {
        let all = u.usual();
        for (n, id) in all.iter().enumerate() {
            // Panics where there is none.
            index(id);
            assert!(!all[..n].contains(id), "{} {id}", u.name());
        }
    }
}
#[test]
fn the_ring_chooses_by_direction_and_by_what_is_below() -> Result<()> {
    let mut a = fingers(wide(3)?);
    let p = at(&a, 60_000, 1);
    rest(&mut a, 0, p)?;
    let r = a.ring().expect("a ring").clone();
    assert_eq!(r.under, Under::Clip);
    let dead = a.touch.mm(7.);
    // A long way off, in every direction, each eighth has its own.
    for turn in 0..360 {
        let (s, c) = (turn as f32).to_radians().sin_cos();
        let far = |d: f32| (p.0 + s * d, p.1 - c * d);
        let want = ((turn + 22) / 45) as usize % AROUND;
        if (turn + 22) % 45 > 1 {
            assert_eq!(r.choice(far(400.), dead), Some(want), "{turn}");
        }
        assert_eq!(r.choice(far(dead - 1.), dead), None);
    }
    for n in 0..AROUND {
        assert_eq!(r.choice(r.place(n), dead), Some(n));
    }
    // Near an edge it moves inside, and directions still count from the finger.
    lift(&mut a, 700, p)?;
    assert!(a.ring().is_some(), "it stays for taps");
    Ok(())
}
#[test]
fn a_ring_that_is_closed_takes_its_words_along() -> Result<()> {
    let mut a = fingers(wide(3)?);
    let p = at(&a, 60_000, 1);
    rest(&mut a, 0, p)?;
    lift(&mut a, 700, p)?;
    assert!(a.ring().is_some() && a.status.contains("Slide"), "{}", a.status);
    key(&mut a, "Esc")?;
    assert!(a.ring().is_none() && a.status.is_empty(), "{}", a.status);
    Ok(())
}
#[test]
fn a_slide_runs_an_action_and_the_middle_leaves_it_open() -> Result<()> {
    let mut a = fingers(wide(3)?);
    let clips = |a: &Studio| a.now.session.tracks[1].lane.clips.len();
    let (n, from) = (clips(&a), steps(&a));
    let p = at(&a, 60_000, 1);
    rest(&mut a, 0, p)?;
    assert_eq!((a.now.track, clips(&a), steps(&a)), (1, n, from), "nothing but chosen");
    look(&mut a, (1440, 900));
    // Straight down is Delete.
    lift(&mut a, 700, (p.0, p.1 + 60.))?;
    assert!(a.ring().is_none());
    assert_eq!((clips(&a), steps(&a)), (n - 1, from + 1), "{}", a.status);
    a.action(Undo)?;
    see(&mut a);
    // Out and back shows the second half, and lifting there keeps it open.
    rest(&mut a, 2000, p)?;
    let (x, y) = p;
    hand(&mut a, &format!("2700 move finger 1 {} {y}\n2720 move finger 1 {x} {y}", x + 60.))?;
    assert!(a.ring().unwrap().more);
    lift(&mut a, 2800, p)?;
    assert!(a.ring().is_some_and(|r| r.more && r.pick.is_none()));
    see(&mut a);
    // A tap on the middle turns it back, and one on an action runs it.
    let q = middle(find(&a, Action::Touch(Part::Ring(AROUND as u8))));
    tap(&mut a, 3000, q)?;
    assert!(!a.ring().unwrap().more);
    see(&mut a);
    let k = middle(find(&a, Action::Touch(Part::Ring(1))));
    tap(&mut a, 3500, k)?;
    assert!(a.ring().is_none());
    assert_eq!(clips(&a), n + 1, "{}", a.status);
    // Beside it a tap only closes it.
    see(&mut a);
    a.hands.at = p;
    a.ring_here()?;
    see(&mut a);
    let was = steps(&a);
    tap(&mut a, 5000, (12., 500.))?;
    assert!(a.ring().is_none() && steps(&a) == was);
    Ok(())
}
#[test]
fn each_thing_has_a_ring_of_its_own() -> Result<()> {
    let open = |a: &mut Studio, p: (f32, f32)| -> Result<Option<Under>> {
        let base = a.touch.now.as_millis() as u64 + 2000;
        let before = steps(a);
        rest(a, base, p)?;
        let found = a.ring().map(|r| r.under);
        // At least the first half has something that can be done.
        if found.is_some() {
            see(a);
            let free = a.ring_items().iter().filter(|i| i.why.is_none()).count();
            // An empty patch has nothing yet but a module to be put in.
            let least = if found == Some(Under::Patch) { 1 } else { 3 };
            assert!(free >= least, "{found:?}: {free}");
            // Every place is inside the window and as large as a finger needs.
            for n in 0..AROUND {
                let h = find(a, Action::Touch(Part::Ring(n as u8)));
                assert!(h.x >= 0. && h.x + h.w <= 1440. && h.y >= 0. && h.y + h.h <= 900.);
                assert!(h.h >= 34. && h.w >= 100.);
            }
        }
        a.touch_lost()?;
        a.touch.ring = None;
        assert_eq!(steps(a), before, "looking changes nothing");
        see(a);
        Ok(found)
    };
    let mut a = fingers(wide(3)?);
    let p = at(&a, 60_000, 0);
    assert_eq!(open(&mut a, p)?, Some(Under::Clip));
    let p = at(&a, 40_000, 1);
    assert_eq!(open(&mut a, p)?, Some(Under::Empty));
    assert_eq!(a.now.track, 1);
    let h = find(&a, Select(2));
    assert_eq!(open(&mut a, (h.x + 40., h.y + 6.))?, Some(Under::Track));
    assert_eq!(a.now.track, 2);
    a.action(Action::Tab(Tab::Mixer))?;
    see(&mut a);
    let strip = a.hits.iter().rev().find(|h| {
        matches!(h.action, Strip(mixer::Part::Select(_)))
            && a.hit(h.x + h.w / 2., h.y + h.h / 2.).is_some_and(|t| t.action == h.action)
    });
    let p = middle(*strip.context("a strip")?);
    assert_eq!(open(&mut a, p)?, Some(Under::Strip));
    a.action(Action::Tab(Tab::Tools(9)))?;
    see(&mut a);
    let p = middle(find(&a, Grid(launch::Part::Cell(0, 0))));
    assert_eq!(open(&mut a, p)?, Some(Under::Slot));
    a.action(Action::Tab(Tab::Tools(11)))?;
    see(&mut a);
    see(&mut a);
    let p = middle(find(&a, Action::Patch(patch::Part::Canvas)));
    assert_eq!(open(&mut a, p)?, Some(Under::Patch));

    let mut a = fingers(in_roll()?);
    let h = find(&a, Roll(roll::Part::Grid));
    let f = a.midi.roll.frame(a.roll_grid());
    let on = |a: &Studio, note: bool| {
        (0..4000).find_map(|k| {
            let p = (
                h.x + 20. + (k % 80) as f32 * (h.w - 40.) / 80.,
                h.y + 4. + (k / 80) as f32 * (h.h - 8.) / 50.,
            );
            (a.midi.roll.touch(&f, p.0, p.1).is_some() == note).then_some(p)
        })
    };
    let note = on(&a, true).context("a note")?;
    assert_eq!(open(&mut a, note)?, Some(Under::Note));
    assert_eq!(a.midi.roll.count(), 1);
    a.tool_pick(Editor::Notes, Hand::Pointer)?;
    let empty = on(&a, false).context("room")?;
    assert_eq!(open(&mut a, empty)?, Some(Under::Grid));

    let mut a = fingers(in_audio(HITS)?);
    let p = middle(find(&a, Action::Event(events::Part::Area)));
    assert_eq!(open(&mut a, p)?, Some(Under::Event));
    Ok(())
}
#[test]
fn a_tool_that_draws_frames_things_after_a_rest() -> Result<()> {
    let mut a = fingers(wide(3)?);
    a.tool_pick(Editor::Arrange, Hand::Pencil)?;
    let from = steps(&a);
    let (p, q) = (at(&a, 40_000, 0), at(&a, 130_000, 1));
    rest(&mut a, 0, p)?;
    let mid = ((p.0 + q.0) / 2., (p.1 + q.1) / 2.);
    hand(&mut a, &format!("700 move finger 1 {} {}", mid.0, mid.1))?;
    lift(&mut a, 800, q)?;
    assert!(a.picked().len() >= 4, "{:?}", a.picked());
    assert_eq!(steps(&a), from, "nothing is drawn");
    assert_eq!(a.midi.roll.mods, roll::Mods::default());
    // Without a way it asks what to do there.
    rest(&mut a, 3000, p)?;
    assert!(a.ring().is_none());
    lift(&mut a, 3700, p)?;
    assert_eq!(a.ring().map(|r| r.under), Some(Under::Empty));
    Ok(())
}
#[test]
fn rings_can_be_changed_and_put_back() -> Result<()> {
    let mut a = wide(1)?;
    a.open_touch()?;
    a.refresh_tools(900.);
    let press = |a: &mut Studio, label: &str, d: i32| -> Result<()> {
        let k = a.panel.tools.iter().position(|t| t.group == "Ring" && t.label == label);
        a.adjust(k.context("a control")?, d)?;
        a.refresh_tools(900.);
        Ok(())
    };
    press(&mut a, "Ring for", 1)?;
    press(&mut a, "Place", 1)?;
    press(&mut a, "Action", 1)?;
    assert!(a.desk.palette.is_some());
    a.touch_tick(Duration::from_millis(5))?;
    a.type_text("notes: select all")?;
    a.type_text("")?;
    // Whichever is first is taken.
    let first = a.desk.palette.as_ref().unwrap().rows[0].name.clone();
    key(&mut a, "Enter")?;
    assert!(a.desk.palette.is_none());
    let now = a.ring_command(Under::Note, 1);
    assert_eq!(registry().list[now].name, first);
    // It is in the settings by its name, and what is not known is not used.
    let text = serde_json::to_string(&a.prefs.set)?;
    assert!(text.contains(&*registry().list[now].id), "{text}");
    press(&mut a, "Action", -1)?;
    assert_eq!(a.ring_command(Under::Note, 1), index(Under::Note.usual()[1]));
    assert!(a.prefs.set.ring.is_empty());
    let own = a.prefs.set.ring.entry("note".into()).or_default();
    own.insert(2, "gone.with-the-wind".into());
    assert_eq!(a.ring_command(Under::Note, 2), index(Under::Note.usual()[2]));
    press(&mut a, "Usual ring", 1)?;
    assert!(a.prefs.set.ring.is_empty());
    for _ in 0..PLACES - 1 {
        press(&mut a, "Place", 1)?;
    }
    assert_eq!(a.touch.edits, (Under::Note, 0));
    Ok(())
}
#[test]
fn keys_on_the_screen_reach_every_row_of_the_table_of_tools() -> Result<()> {
    let mut a = fingers(wide(3)?);
    let button = |a: &Studio, m: Mod| middle(find(a, Action::Touch(Part::Mod(m))));
    let field = find(&a, Action::Arrange(arrange::Part::Field));
    let mut t = 0;
    for tool in Hand::ALL {
        a.tool_pick(Editor::Arrange, tool)?;
        for bits in 0..8 {
            let held = Keys {
                shift: bits & 1 > 0,
                ctrl: bits & 2 > 0,
                alt: bits & 4 > 0,
            };
            for (m, on) in [(Mod::Shift, held.shift), (Mod::Ctrl, held.ctrl), (Mod::Alt, held.alt)] {
                if on {
                    t += 1000;
                    let p = button(&a, m);
                    tap(&mut a, t, p)?;
                }
            }
            let (want, second) = switch(Editor::Arrange, tool, held);
            assert_eq!(a.tool_at(field.action), Some((Editor::Arrange, want, second)));
            // One gesture later they are up again.
            t += 1000;
            let p = middle(find(&a, Solo(0)));
            tap(&mut a, t, p)?;
            assert_eq!(a.midi.roll.mods, roll::Mods::default(), "{tool:?} {bits}");
        }
    }
    Ok(())
}
#[test]
fn a_key_stays_for_one_gesture_or_until_it_is_let_go() -> Result<()> {
    let mut a = fingers(wide(3)?);
    let shift = middle(find(&a, Action::Touch(Part::Mod(Mod::Shift))));
    let solo = middle(find(&a, Solo(0)));
    let on = |a: &Studio| a.midi.roll.mods.shift;
    // Twice keeps it, a third time ends that.
    tap(&mut a, 0, shift)?;
    tap(&mut a, 1000, shift)?;
    assert_eq!(a.touch_held(Mod::Shift), (true, Stays::Locked));
    tap(&mut a, 2000, solo)?;
    assert!(on(&a));
    // What the keyboard says comes with it and takes nothing away.
    a.modifiers(false, true, false);
    assert!(on(&a) && a.midi.roll.mods.ctrl);
    a.modifiers(false, false, false);
    assert!(on(&a));
    tap(&mut a, 3000, shift)?;
    assert!(!on(&a));
    // Held by a finger while another one taps, and only for so long.
    let ((x, y), (u, v)) = (shift, solo);
    hand(&mut a, &format!("4000 down finger 1 {x} {y}\n4100 down finger 2 {u} {v}"))?;
    assert!(on(&a));
    hand(&mut a, &format!("4150 up finger 2 {u} {v}"))?;
    assert!(on(&a));
    hand(&mut a, &format!("4300 up finger 1 {x} {y}"))?;
    assert!(!on(&a) && a.touch_held(Mod::Shift) == (false, Stays::Not));
    Ok(())
}
#[test]
fn without_snap_a_clip_goes_where_the_finger_is() -> Result<()> {
    let start = |a: &Studio| a.now.session.tracks[1].lane.clips[7].start;
    let go = |free: bool| -> Result<(u64, bool)> {
        let mut a = fingers(wide(3)?);
        a.snap = true;
        if free {
            let p = middle(find(&a, Action::Touch(Part::Mod(Mod::Free))));
            tap(&mut a, 0, p)?;
        }
        let p = at(&a, start(&a) + 8000, 1);
        slide(&mut a, 2000, 40, &[(p, (p.0 + 63., p.1))])?;
        Ok((start(&a), a.snap))
    };
    let (on, off) = (go(false)?, go(true)?);
    let mut a = wide(1)?;
    a.snap = true;
    assert_eq!(a.grid(on.0 as f64), on.0, "on the grid");
    assert_ne!(on.0, off.0);
    assert_ne!(a.grid(off.0 as f64), off.0, "beside it");
    assert!(on.1 && off.1, "the setting stays");
    Ok(())
}
#[test]
fn a_slide_on_a_control_goes_through_its_steps_in_one() -> Result<()> {
    let mut a = fingers(wide(1)?);
    a.open_settings()?;
    see(&mut a);
    let k = a.panel.tools.iter().position(|t| t.label == "Autosave");
    let k = k.context("a control")?;
    let was = a.prefs.set.autosave;
    let p = middle(find(&a, Tool(k)));
    slide(&mut a, 0, 20, &[(p, (p.0 + 60., p.1))])?;
    let two = a.prefs.set.autosave;
    a.prefs.set.autosave = was;
    a.adjust(k, 1)?;
    a.adjust(k, 1)?;
    assert_eq!(a.prefs.set.autosave, two);
    slide(&mut a, 2000, 20, &[(p, (p.0 - 60., p.1))])?;
    assert_eq!(a.prefs.set.autosave, was);
    Ok(())
}

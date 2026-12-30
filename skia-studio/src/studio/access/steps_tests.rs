// SPDX-License-Identifier: GPL-3.0-or-later
//! The steps of a note effect and the histograms of the inspector, as a reader
//! has them.
use super::*;
use crate::session::notefx::{Device, Kind};

fn having(kind: Kind) -> Stage {
    let mut a = song();
    let seq = session::Sequence::new(120, 2);
    let t = session::sequence_track("Notes".into(), seq, session::Voice::Saw, 0, &[]).unwrap();
    a.now.session.tracks[0] = t;
    a.now.track = 0;
    a.midi_effects_for_test([kind]).unwrap();
    let mut s = Stage::new(a);
    s.run("rows.open");
    s
}
fn device(s: &Stage) -> Device {
    s.a.rows_device().unwrap()
}

#[test]
fn the_steps_of_a_note_effect_are_told_and_used() {
    let mut s = having(Kind::Rows);
    let mut l = Look::default();
    l.at(&mut s.a, "the step rows");
    l.end();
    let t = s.focused();
    assert!(t.name.starts_with("Row 1, step 1, 100%"), "{t:?}");
    let list = s.find("list", "Steps of row 1");
    assert_eq!(list.children, device(&s).row_steps(0) as i64);
    // The keys go through them, and what they come to is said.
    let said = s.press("Right");
    assert!(said.iter().any(|t| t.contains("Row 1, step 2")), "{said:?}");
    s.press("Down");
    assert!(s.focused().name.starts_with("Row 2, step 2"));
    s.find("list", "Steps of row 2");
    // A reader turns one on, raises it, and it is as with the keys.
    let t = s.focused();
    let before = super::steps(&s.a);
    s.does(&t, "activate");
    assert!(device(&s).cell(1, 1).on);
    let old = device(&s).cell(1, 1).velocity;
    let t = s.focused();
    s.does(&t, "decrement");
    assert!(device(&s).cell(1, 1).velocity < old);
    assert_eq!(super::steps(&s.a), before + 2);
    // Rows are chosen and muted as well.
    let rows = s.find("list", "Rows");
    let all: Vec<_> = s.all().into_iter().filter(|t| t.parent == rows.path).collect();
    assert_eq!(all.len(), crate::session::notefx::rows::ROWS);
    s.does(&all[3], "activate");
    assert_eq!(s.a.rows_sight().row, 3);
    let t = s.find("toggle button", "Mute row 4");
    s.does(&t, "activate");
    assert!(s.thing(&t.path).is("pressed"));
}
#[test]
fn the_strokes_of_a_strum_are_told() {
    let mut s = having(Kind::Strum);
    let mut l = Look::default();
    l.at(&mut s.a, "the strokes");
    l.end();
    let list = s.find("list", "Strokes");
    assert_eq!(list.children, device(&s).stroke_count() as i64);
    let t = s.focused();
    assert!(t.name.starts_with("Stroke 1, "), "{t:?}");
    s.does(&t, "activate");
    assert_ne!(s.focused().name, t.name);
}
#[test]
fn the_controls_of_a_histogram_are_told_and_turned() {
    let mut s = stage();
    s.a.pick_clips(vec![(0, 0), (1, 0)]);
    s.run("view.inspect");
    let is = |r: &inspector::Row| matches!(r.field, inspector::Field::Spread(..));
    let at = s.a.inspector.rows.iter().position(is).unwrap();
    while s.a.inspector.at != at {
        let down = s.a.inspector.at < at;
        s.press(if down { "Down" } else { "Up" });
    }
    let label = s.a.inspector.rows[at].label.clone();
    let t = s.focused();
    assert!(t.name.starts_with(&*label) && !t.about.is_empty(), "{t:?}");
    let mut l = Look::default();
    l.at(&mut s.a, "a histogram");
    l.end();
    let name = format!("Spread of {}", label.to_lowercase());
    let t = s.find("spin button", &name);
    assert_eq!(s.value(&t), "100%");
    let t = s.find("spin button", &format!("Centre of {}", label.to_lowercase()));
    let (before, was) = (super::steps(&s.a), s.value(&t));
    s.does(&t, "increment");
    assert_eq!(super::steps(&s.a), before + 1);
    let t = s.find("spin button", &format!("Centre of {}", label.to_lowercase()));
    assert_ne!(s.value(&t), was);
}

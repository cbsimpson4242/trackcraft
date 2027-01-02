// SPDX-License-Identifier: GPL-3.0-or-later
//! Tools, event curves, automation clips, the stretch page and what is there for
//! fingers, as a reader has them.
use super::*;
use crate::{
    audio::automation::{self as auto, Owner, Param, Point, Shape},
    studio::{settings::Fingers, touch::sizes},
};

/// The first clip of audio that there is.
fn sound(a: &Studio) -> (usize, usize) {
    let all = a.now.session.tracks.iter().enumerate();
    let mut all = all.filter(|(_, t)| !t.takes_notes() && !t.lane.clips.is_empty());
    (all.next().unwrap().0, 0)
}

#[test]
fn pages_for_tools_curves_and_fingers_tell_all_of_their_controls() {
    let mut l = Look::default();
    for (name, mut a) in sizes::pages().unwrap() {
        l.at(&mut a, &name);
        a.prefs.set.fingers = Fingers::On;
        a.touch_window(1160., 740.);
        l.at(&mut a, &format!("{name} for fingers"));
    }
    l.end();
}
#[test]
fn the_stretch_page_is_gone_through_and_used() {
    let mut s = stage();
    (s.a.now.track, s.a.now.clip) = sound(&s.a);
    s.run("go.notes");
    s.run("stretch.page");
    assert!(s.a.stretch_shown(), "{}", s.a.status);
    let first = s.focused();
    assert_eq!(first.role, "list item", "{first:?}");
    // The keys go down it, and each row is said.
    let said = s.press("Down");
    let second = s.focused();
    assert_ne!(first.name, second.name);
    assert!(said.iter().any(|t| t.contains(&*second.name)), "{said:?}");
    // A reader takes that mode as Enter does.
    s.does(&second, "activate");
    let style = |s: &Stage| {
        let c = &s.a.now.session.tracks[s.a.now.track].lane.clips[s.a.now.clip];
        c.elastic.as_ref().map(|w| w.style().mode.name())
    };
    s.until("the clip is stretched", |s| style(s).is_some());
    let mode = style(&s).unwrap();
    assert!(second.name.starts_with(mode), "{mode} for {second:?}");
    assert_eq!(s.focused().name, format!("{mode}, in use"));
}
#[test]
fn the_ring_of_actions_is_a_dialog_with_a_list() {
    let mut s = arranger();
    s.run("touch.ring");
    let all = s.a.ring_items();
    assert!(!all.is_empty());
    let ring = s.find("list", "Actions");
    assert_eq!(ring.children, all.len() as i64);
    s.press("Right");
    let t = s.focused();
    let on = s.a.ring().and_then(|r| r.pick).unwrap();
    assert!(t.name.starts_with(&*all[on].name), "{t:?}");
    s.press("Esc");
    assert!(s.a.ring().is_none());
}
#[test]
fn automation_clips_are_chosen_from_their_list() {
    let mut a = song();
    let (own, p) = (Owner::Track(0), Param::Volume);
    let at = |t, v| Point::new(t, v, Shape::Linear);
    auto::store(&mut a.now.session, own, &p, vec![at(0, 0.2), at(192_000, 0.7)]).unwrap();
    for from in [48_000, 120_000] {
        let to = from + 24_000;
        a.now.session.make_block(own, &p, (from, to)).unwrap();
    }
    a.strand_show(own, p.clone()).unwrap();
    let mut s = Stage::new(a);
    s.settle();
    let list = s.find("list", "Automation clips of Volume");
    assert_eq!(list.children, 2);
    let all: Vec<_> = s.all().into_iter().filter(|t| t.parent == list.path).collect();
    s.does(&all[1], "activate");
    assert!(s.a.arrange.strands.blocks.has(own, &p, 120_000));
    assert!(s.focused().name.starts_with("Automation clip 2"), "{:?}", s.focused());
}

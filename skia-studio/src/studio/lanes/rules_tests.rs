// SPDX-License-Identifier: GPL-3.0-or-later
//! The rules of lanes as they are chosen and seen, and every command of the
//! arrangement with a lane under each of them.
use super::super::{arrange::On, commands, commands::{registry, Context}, settings::NewLanes};
use super::*;
use crate::session::lanes::rules::Rule;

const WIDTH: Param = Param::Balance;
/// One setting for each rule, in the order of `Rule::ALL`.
const THREE: [Param; 3] = [VOLUME, PAN, WIDTH];

fn rule(a: &Studio, p: &Param) -> Option<Rule> {
    a.now.session.shelf(FIRST).rule(p)
}

#[test]
fn a_rule_is_chosen_at_the_lane_by_key_and_by_name() -> Result<()> {
    let mut a = open()?;
    set(&mut a, FIRST, &VOLUME, &RISE);
    let button = |a: &mut Studio| -> Result<Part> {
        see(a);
        Ok(Part::Rule(lane_of(a, FIRST, &VOLUME) as u16))
    };
    assert_eq!(rule(&a, &VOLUME), None);
    // The key at the head of the lane, forwards and back.
    for want in [Some(Rule::Follows), Some(Rule::Stays), Some(Rule::Locked), None] {
        let p = button(&mut a)?;
        exact(&mut a, |a| {
            click(a, action(p))?;
            go_on(a)
        })?;
        assert_eq!(rule(&a, &VOLUME), want);
    }
    let p = action(button(&mut a)?);
    a.strand_give(Place::new(FIRST, VOLUME));
    let h = find(&a, p);
    exact(&mut a, |a| a.secondary(h.x + h.w / 2., h.y + h.h / 2.))?;
    assert_eq!(rule(&a, &VOLUME), Some(Rule::Locked));
    a.strand_rule_here(Some(Rule::Locked))?;
    assert!(a.status.contains("Locked"), "{}", a.status);
    // The button above the lanes.
    a.strand_give(Place::new(FIRST, VOLUME));
    see(&mut a);
    exact(&mut a, |a| {
        click(a, action(Part::Do(Do::Rule)))?;
        go_on(a)
    })?;
    assert_eq!(rule(&a, &VOLUME), None);
    // Keys and names.
    a.strand_give(Place::new(FIRST, VOLUME));
    exact(&mut a, |a| key(a, "L"))?;
    assert_eq!(rule(&a, &VOLUME), Some(Rule::Follows));
    a.strand_give(Place::new(FIRST, VOLUME));
    exact(&mut a, |a| key(a, "Shift+L"))?;
    assert_eq!(rule(&a, &VOLUME), None);
    for (id, want) in [
        ("lanes.rule-lock", Some(Rule::Locked)),
        ("lanes.rule-stay", Some(Rule::Stays)),
        ("lanes.rule-follow", Some(Rule::Follows)),
        ("lanes.rule-project", None),
    ] {
        a.strand_give(Place::new(FIRST, VOLUME));
        exact(&mut a, |a| a.perform(commands::index(id)))?;
        assert_eq!(rule(&a, &VOLUME), want, "{id}");
        // Nothing of it is reached without a lane, and all of it from a script.
        assert!(super::super::control::net::host::allowed(id), "{id}");
    }
    // The tempo goes with time, whatever anybody wants.
    a.strand_show(Owner::PROJECT, Param::Tempo)?;
    see(&mut a);
    let n = steps(&a);
    assert!(a.strand_rule_next(1).is_err());
    assert_eq!(steps(&a), n);
    Ok(())
}

#[test]
fn new_lanes_begin_with_the_rule_of_the_settings() -> Result<()> {
    for (set_to, want) in [
        (NewLanes::Project, None),
        (NewLanes::Follows, Some(Rule::Follows)),
        (NewLanes::Stays, Some(Rule::Stays)),
        (NewLanes::Locked, Some(Rule::Locked)),
    ] {
        let mut a = app()?;
        a.prefs.set.new_lanes = set_to;
        set(&mut a, FIRST, &PAN, &RISE);
        a.undo.clear();
        exact(&mut a, |a| a.strand_show(FIRST, VOLUME))?;
        assert_eq!(rule(&a, &VOLUME), want);
        // One with a curve has the rule that it had, and so has one that is
        // opened again.
        a.strand_show(FIRST, PAN)?;
        assert_eq!(rule(&a, &PAN), None);
        a.strand_give(Place::new(FIRST, VOLUME));
        a.strand_rule_here(Some(Rule::Stays))?;
        a.strand_show(FIRST, VOLUME)?;
        assert_eq!(rule(&a, &VOLUME), Some(Rule::Stays));
    }
    Ok(())
}

#[test]
fn marked_time_in_lanes_leaves_locked_ones_alone() -> Result<()> {
    let mut a = open()?;
    for p in [&VOLUME, &PAN] {
        set(&mut a, FIRST, p, &RISE);
    }
    a.strand_give(Place::new(FIRST, PAN));
    a.strand_rule_here(Some(Rule::Locked))?;
    let mark = |a: &mut Studio, all: &[Param]| {
        a.strand_give(Place::new(FIRST, all[0].clone()));
        let l = &mut a.arrange.strands;
        l.mark = Some((BAR_LEN / 2, BAR_LEN));
        l.marked = all.iter().map(|p| (FIRST, p.clone())).collect();
    };
    let ids = ["arrange.delete-time", "arrange.insert-time", "arrange.duplicate-time"];
    for id in ids {
        let was = curve(&a, FIRST, &PAN);
        mark(&mut a, &[VOLUME, PAN]);
        exact(&mut a, |a| a.perform(commands::index(id)))?;
        assert_eq!(curve(&a, FIRST, &PAN), was, "{id}");
        a.action(Undo)?;
        mark(&mut a, &[VOLUME, PAN]);
        a.perform(commands::index(id))?;
        assert!(a.status.contains("Locked: "), "{id}: {}", a.status);
        a.action(Undo)?;
        // With nothing else marked it says why nothing happens.
        mark(&mut a, &[PAN]);
        let n = steps(&a);
        let why = a.perform(commands::index(id)).unwrap_err().to_string();
        assert!(why.starts_with("Locked: "), "{why}");
        assert_eq!(steps(&a), n);
    }
    // A hand goes on working in it.
    a.strand_give(Place::new(FIRST, PAN));
    see(&mut a);
    a.strand_key(Key::All)?;
    exact(&mut a, |a| key(a, "Up"))?;
    Ok(())
}

/// How the lanes are ruled in a run, and what is selected.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Way {
    On,
    Off,
    Ruled,
}
/// Two tracks with three curves on the first one that move all the time.
fn ruled(way: Way) -> Result<Session> {
    let mut a = app()?;
    for (k, p) in THREE.iter().enumerate() {
        let k = k as u64;
        let at = |n: u64| 500 + k * 900 + n * 7_000;
        let point = |n| Point::new(at(n), ((n * 37 + k * 13) % 101) as f32 / 100., Shape::Linear);
        auto::store(&mut a.now.session, FIRST, p, (0..60).map(point).collect())?;
    }
    a.now.session.strands.follow = way == Way::On;
    if way == Way::Ruled {
        a.now.session.with_shelf(FIRST, |f| {
            for (p, rule) in THREE.iter().zip(Rule::ALL) {
                f.set_rule(p, Some(rule));
            }
        });
    }
    a.now.session.use_phrases_everywhere()?;
    Ok(a.now.session)
}
/// It is open, and there is something to paste.
fn begin(s: &Session) -> Result<Studio> {
    let mut a = Studio::from_session(s.clone(), "Rules".into());
    a.rebuild()?;
    (a.start, a.span) = (0, 4 * BAR_LEN);
    select(&mut a, false)?;
    a.perform(commands::index("arrange.copy"))?;
    a.undo.clear();
    Ok(a)
}
fn select(a: &mut Studio, time: bool) -> Result<()> {
    a.arrange.focus = true;
    a.pick_none();
    a.now.track = 0;
    a.cursor = 60_000;
    (a.arrange.range, a.arrange.lanes) = (None, None);
    if time {
        a.arrange.range = Some((40_000, 110_000));
        a.arrange.on = On::Time;
        a.cursor = 40_000;
    } else {
        see(a);
        click(a, Clip(0, 1))?;
        a.cursor = 60_000;
    }
    see(a);
    Ok(())
}

/// Commands that change curves by moving clips or time. Every one of the
/// arrangement is tried, and one that is not here and does it all the same
/// fails the test.
const MOVING: [&str; 20] = [
    "edit.split",
    "edit.duplicate",
    "edit.delete",
    "arrange.cut",
    "arrange.paste",
    "arrange.nudge-left",
    "arrange.nudge-right",
    "arrange.fine-left",
    "arrange.fine-right",
    "arrange.carry-down",
    "clips.link",
    "clips.repeat-longer",
    "clips.fill",
    "clips.slide-later",
    "clips.slide-earlier",
    "clips.reverse",
    "clips.stretch-start-earlier",
    "clips.stretch-start-later",
    "clips.stretch-end-earlier",
    "clips.stretch-end-later",
];
/// The same that need marked time.
const TIMED: [&str; 4] = [
    "arrange.insert-time",
    "arrange.delete-time",
    "arrange.duplicate-time",
    "range.reverse",
];

#[test]
fn every_command_of_the_arrangement_keeps_to_the_rules() -> Result<()> {
    // Those that ask for a name or a file, or go somewhere else for good.
    let apart = |id: &str| {
        let words = ["export", "bounce", "freeze", "import", "file", "save", "stem", "render"];
        words.iter().any(|w| id.contains(w)) || id.starts_with("edit.undo") || id == "edit.redo"
    };
    let here = |c: &&commands::Command| {
        let families = ["arrange.", "edit.", "clips.", "range.", "events.", "marker."];
        let own = families.iter().any(|f| c.id.starts_with(f));
        own && [Context::Arrange, Context::Global].contains(&c.context) && !apart(&c.id)
    };
    let ids: Vec<String> = registry().list.iter().filter(here).map(|c| c.id.to_string()).collect();
    assert!(ids.len() > 60, "{}", ids.len());
    let mut moving = vec![];
    let mut wrong = vec![];
    for time in [false, true] {
        let three = [ruled(Way::On)?, ruled(Way::Off)?, ruled(Way::Ruled)?];
        let was: Vec<_> = THREE.iter().map(|p| auto::points(&three[0], FIRST, p).unwrap_or_default()).collect();
        for id in &ids {
            let what = format!("{id}, time {time}");
            let mut done = vec![];
            for s in &three {
                let mut a = begin(s)?;
                let a = &mut a;
                select(a, time)?;
                let before = bytes(a);
                let ok = a.perform(commands::index(id)).is_ok();
                a.release()?;
                let n = steps(a);
                if n > 1 {
                    wrong.push(format!("{what} is {n} steps"));
                    continue;
                }
                let status = a.status.clone();
                let after: Vec<_> = THREE.iter().map(|p| curve(a, FIRST, p)).collect();
                let below: Vec<_> = THREE.iter().map(|p| curve(a, SECOND, p)).collect();
                if n == 1 {
                    let new = bytes(a);
                    a.action(Undo)?;
                    assert!(bytes(a) == before, "{what}: undo left something");
                    a.action(Redo)?;
                    assert!(bytes(a) == new, "{what}: redo left something");
                    a.action(Undo)?;
                }
                done.push((ok, after, below, status));
            }
            let [on, off, ruled] = &done[..] else { continue };
            if on.0 != off.0 {
                wrong.push(format!("{what}: {:?} {:?}", on.3, off.3));
            }
            let mut check = |good: bool, about: &str| {
                if !good {
                    wrong.push(format!("{what}: {about}   {:?} {:?} {:?}", on.3, off.3, ruled.3));
                }
            };
            if on.1 == was && off.1 == was && on.2 == off.2 {
                check(ruled.1 == was && ruled.2 == on.2, "moves nothing otherwise");
                continue;
            }
            moving.push((id.clone(), time));
            check(ruled.0, "refused");
            check(ruled.1[0] == on.1[0], "follows");
            check(ruled.2[0] == on.2[0], "follows to another track");
            check(ruled.1[1] == off.1[1], "stays");
            check(ruled.1[2] == was[2], "locked");
            check(ruled.2[1..].iter().all(|c| c.is_empty()), "went to another track");
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    let of = |time| {
        let all = moving.iter().filter(move |m| m.1 == time);
        all.map(|m| &*m.0).collect::<std::collections::BTreeSet<_>>()
    };
    assert_eq!(of(false), MOVING.into());
    assert_eq!(of(true), MOVING.into_iter().chain(TIMED).collect());
    Ok(())
}

#[test]
fn edits_with_more_than_one_step_keep_to_the_rules_as_well() -> Result<()> {
    type Edit = fn(&mut Studio) -> Result<()>;
    let run = |a: &mut Studio, id: &str| a.perform(commands::index(id));
    // Something is copied or marked first, and a number is typed.
    let before: [Edit; 3] = [
        |a| {
            select(a, true)?;
            a.perform(commands::index("arrange.copy"))
        },
        |a| select(a, true),
        |a| {
            select(a, false)?;
            a.arrange.range = Some((52_000, 60_000));
            Ok(())
        },
    ];
    let edits: [(&str, Edit); 3] = [
        ("paste time", |a| a.perform(commands::index("arrange.paste-time"))),
        ("repeat time", |a| a.marked_repeat("3")),
        ("crop", |a| a.perform(commands::index("clips.crop"))),
    ];
    let three = [ruled(Way::On)?, ruled(Way::Off)?, ruled(Way::Ruled)?];
    for (before, (what, edit)) in before.into_iter().zip(edits) {
        let mut done = vec![];
        for s in &three {
            let mut a = begin(s)?;
            before(&mut a)?;
            exact(&mut a, edit)?;
            let after: Vec<_> = THREE.iter().map(|p| curve(&a, FIRST, p)).collect();
            done.push(after);
            run(&mut a, "edit.undo")?;
        }
        let was = auto::points(&three[2], FIRST, &THREE[2]).unwrap_or_default();
        assert_eq!(done[2][0], done[0][0], "{what}: follows");
        assert_eq!(done[2][1], done[1][1], "{what}: stays");
        assert_eq!(done[2][2], was, "{what}: locked");
        assert_ne!(done[0][2], was, "{what} moves nothing");
    }
    Ok(())
}

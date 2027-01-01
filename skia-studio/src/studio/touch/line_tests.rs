// SPDX-License-Identifier: GPL-3.0-or-later
//! Fingers and pens on automation clips, points in lanes with the frame around
//! them, curves that notes and events carry, operators and the stretch page.
use super::super::shell_tests::{find, key, look, middle, see, steps, wide};
use super::super::tools::{
    tests::{bytes, in_audio, in_roll, settle, HITS, SOUND},
    Editor, Tool as Hand,
};
use super::held::Mod;
use super::ring::Under;
use super::ring_tests::{fingers, lift, rest};
use super::tests::{hand, slide, tap};
use super::*;
use crate::audio::automation::{self as auto, Layer, Owner, Param, Point, Shape};
use crate::touch::room;
use commands::{index, registry, Context as Place};
use session::{autoclips::Block, notefx::Operators};
use settings::Source;
use strands::frame::Pull;

const OPEN: carried::Part = carried::Part::Do(carried::Key::Open);
const BAR: u64 = 96_000;
const FIRST: Owner = Owner::Track(0);
const VOLUME: Param = Param::Volume;
type Spot = (f32, f32);

/// Four bars of the first track with a lane for a curve through these points.
fn lane(param: &Param, all: &[(u64, f32)], high: u16) -> Result<Studio> {
    let mut a = wide(2)?;
    a.rebuild()?;
    (a.start, a.span) = (0, 4 * BAR);
    a.strand_show(FIRST, param.clone())?;
    let points = all.iter().map(|p| Point::new(p.0, p.1, Shape::Linear));
    auto::store(&mut a.now.session, FIRST, param, points.collect())?;
    a.now.session.with_shelf(FIRST, |f| {
        f.rows.iter_mut().for_each(|r| r.height = high);
    });
    a.rebuild()?;
    a.snap = true;
    a.undo.clear();
    Ok(fingers(a))
}
/// The same with an automation clip over the second bar.
fn clips() -> Result<Studio> {
    let mut a = lane(&VOLUME, &[(0, 0.2), (BAR, 0.6), (2 * BAR, 0.4)], 90)?;
    a.now.session.make_block(FIRST, &VOLUME, (BAR, 2 * BAR))?;
    a.now.session.with_shelf(FIRST, |f| {
        f.rows.iter_mut().for_each(|r| r.blocks = true);
    });
    a.rebuild()?;
    a.undo.clear();
    see(&mut a);
    Ok(a)
}
fn all(a: &Studio) -> &[Block] {
    a.now.session.blocks(FIRST, &VOLUME)
}
fn spans(a: &Studio) -> Vec<(u64, u64)> {
    all(a).iter().map(|b| (b.at, b.end())).collect()
}
fn curve(a: &Studio, p: &Param) -> Vec<Point> {
    auto::points(&a.now.session, FIRST, p).unwrap_or_default()
}
/// The lane of a setting, and where a time and a value are in it.
fn number(a: &Studio, p: &Param) -> usize {
    let mut seen = a.arrange.strands.seen.iter();
    seen.position(|s| s.place.is(FIRST, p)).expect("a lane")
}
fn spot(a: &Studio, p: &Param, at: u64, v: f32) -> Spot {
    let n = number(a, p);
    let (x, y, w, h) = a.strand_rect(n).unwrap();
    let title = a.strand_title(&a.arrange.strands.seen[n]);
    let t = (at as f64 - a.start as f64) / a.span as f64;
    let (y, h) = (y + title + strands::ROOM, h - title - 2. * strands::ROOM);
    (x + w * t as f32, y + h * (1. - v))
}
/// The next time at which nothing is under way any more.
fn later(a: &Studio) -> u64 {
    a.touch.now.as_millis() as u64 + 2000
}
/// Hold keys of the strip for the next gesture.
fn strip(a: &mut Studio, mods: &[Mod]) -> Result<()> {
    for m in mods {
        let (t, p) = (later(a), middle(find(a, Action::Touch(Part::Mod(*m)))));
        tap(a, t, p)?;
        see(a);
    }
    Ok(())
}
fn pull(a: &mut Studio, from: Spot, to: Spot) -> Result<()> {
    let t = later(a);
    slide(a, t, 30, &[(from, to)])
}
/// One step that comes back and goes again to the byte.
#[track_caller]
fn once(a: &mut Studio, what: &str, f: impl FnOnce(&mut Studio) -> Result<()>) -> Result<()> {
    see(a);
    let (before, n) = (bytes(&a.now.session)?, steps(a));
    f(a)?;
    settle(a);
    let after = bytes(&a.now.session)?;
    assert!(after != before, "{what} did nothing: {}", a.status);
    assert_eq!(steps(a), n + 1, "{what}: {}", a.status);
    a.action(Undo)?;
    settle(a);
    assert!(bytes(&a.now.session)? == before, "{what} left something");
    a.action(Redo)?;
    settle(a);
    assert!(bytes(&a.now.session)? == after, "{what} did not come again");
    Ok(())
}

// ------------------------------------------------------- automation clips

#[test]
fn a_finger_does_with_an_automation_clip_what_the_mouse_does() -> Result<()> {
    let start = clips()?.now;
    let beat = BAR / 4;
    let go = |what: &str, mods: &[Mod], from: (u64, f32), to: u64| -> Result<Studio> {
        let mut a = clips()?;
        let (p, q) = (spot(&a, &VOLUME, from.0, 0.4), spot(&a, &VOLUME, to, 0.4));
        let p = (p.0 + from.1, p.1);
        let q = (q.0 + from.1, q.1);
        strip(&mut a, mods)?;
        once(&mut a, what, |a| pull(a, p, q))?;
        assert_eq!(a.midi.roll.mods, roll::Mods::default(), "{what}: keys are up again");
        Ok(a)
    };
    let mid = 3 * BAR / 2;
    let a = go("move", &[], (mid, 0.), mid + BAR)?;
    assert_eq!(spans(&a), [(2 * BAR, 3 * BAR)]);
    for (mods, links) in [(&[Mod::Ctrl][..], 1), (&[Mod::Ctrl, Mod::Alt], 2)] {
        let a = go("copy", mods, (mid, 0.), mid + BAR)?;
        assert_eq!(spans(&a), [(BAR, 2 * BAR), (2 * BAR, 3 * BAR)]);
        assert_eq!(a.now.session.links_of(&all(&a)[0]), links);
    }
    let a = go("slide", &[Mod::Alt], (mid, 0.), mid + beat)?;
    assert_eq!(spans(&a), [(BAR, 2 * BAR)]);
    assert_ne!(all(&a)[0].offset, start.session.blocks(FIRST, &VOLUME)[0].offset);
    // Edges take a finger that is up to half of its width beside them.
    for beside in [-14., 14.] {
        let a = go("trim the start", &[], (BAR, beside), BAR + beat)?;
        assert_eq!(spans(&a), [(BAR + beat, 2 * BAR)], "{beside}");
        let a = go("trim the end", &[], (2 * BAR, beside), 2 * BAR - beat)?;
        assert_eq!(spans(&a), [(BAR, 2 * BAR - beat)], "{beside}");
        let a = go("loop", &[Mod::Ctrl], (2 * BAR, beside), 4 * BAR - beat)?;
        assert_eq!(spans(&a), [(BAR, 4 * BAR - beat)]);
        assert!(all(&a)[0].cycle.is_some());
        let a = go("stretch", &[Mod::Alt], (2 * BAR, beside), 3 * BAR)?;
        assert_eq!(spans(&a), [(BAR, 3 * BAR)]);
        assert!(all(&a)[0].cycle.is_none());
        assert_ne!(all(&a)[0].pace, session::autoclips::EVEN);
    }
    // Over empty time it makes one.
    let a = go("make", &[], (5 * BAR / 2, 0.), 7 * BAR / 2)?;
    assert_eq!(spans(&a), [(BAR, 2 * BAR), (5 * BAR / 2, 7 * BAR / 2)]);
    Ok(())
}
#[test]
fn the_edges_and_the_middle_of_a_clip_are_as_large_as_a_finger() -> Result<()> {
    use strands::blocks::Grip;
    let mut a = clips()?;
    // One that touches it, and one that is narrow.
    a.now.session.make_block(FIRST, &VOLUME, (2 * BAR, 3 * BAR))?;
    a.rebuild()?;
    see(&mut a);
    let n = number(&a, &VOLUME);
    let sizes = |a: &Studio, at: u64| -> Vec<(Grip, f32)> {
        let (x, _, w, _) = a.strand_rect(n).unwrap();
        let mut all: Vec<(Grip, f32)> = vec![];
        for k in 0..(w as usize) {
            let Some((b, g)) = a.blocks_grip(n, x + k as f32 + 0.5) else { continue };
            if b != at {
                continue;
            }
            match all.last_mut() {
                Some(l) if l.0 == g => l.1 += 1.,
                _ => all.push((g, 1.)),
            }
        }
        all
    };
    for at in [BAR, 2 * BAR] {
        let all = sizes(&a, at);
        assert_eq!(all.iter().map(|x| x.0).collect::<Vec<_>>(), [Grip::Start, Grip::Move, Grip::End]);
        assert!(all.iter().all(|x| x.1 >= room::LEAST - 1.), "{all:?}");
    }
    // Without fingers they are as they were.
    a.prefs.set.fingers = settings::Fingers::Off;
    see(&mut a);
    see(&mut a);
    let all = sizes(&a, BAR);
    assert!(all[0].1 <= 10. && all[2].1 <= 10., "{all:?}");
    Ok(())
}
#[test]
fn a_rest_on_an_automation_clip_opens_a_ring_that_mutes_it() -> Result<()> {
    let mut a = clips()?;
    let p = spot(&a, &VOLUME, 3 * BAR / 2, 0.4);
    let n = steps(&a);
    let t = later(&a);
    rest(&mut a, t, p)?;
    assert_eq!(a.ring().map(|r| r.under), Some(Under::Block));
    assert_eq!((steps(&a), a.blocks_ready()), (n, true), "nothing but chosen");
    see(&mut a);
    // To the lower right, as for the clips of a track.
    lift(&mut a, t + 700, (p.0 + 60., p.1 + 60.))?;
    assert!(all(&a)[0].muted && steps(&a) == n + 1, "{}", a.status);
    // Beside every clip a rest is the start of a drag.
    see(&mut a);
    let (p, q) = (spot(&a, &VOLUME, 5 * BAR / 2, 0.4), spot(&a, &VOLUME, 7 * BAR / 2, 0.4));
    let t = later(&a);
    rest(&mut a, t, p)?;
    assert!(a.ring().is_none());
    lift(&mut a, t + 700, q)?;
    assert_eq!(spans(&a).len(), 2);
    Ok(())
}

// ------------------------------------------------------- points and frames

const HILL: [(u64, f32); 3] = [(BAR, 0.3), (2 * BAR, 0.7), (3 * BAR, 0.4)];

/// A lane with all of its points chosen.
fn framed(high: u16) -> Result<Studio> {
    let mut a = lane(&VOLUME, &HILL, high)?;
    a.strand_give(strands::Place::new(FIRST, VOLUME));
    key(&mut a, "Ctrl+A")?;
    see(&mut a);
    Ok(a)
}
#[test]
fn every_handle_of_the_frame_takes_a_finger_and_none_covers_another() -> Result<()> {
    for high in [24, 30, 58, 80, 116, 200] {
        for (start, span) in [(0, 4 * BAR), (0, 64 * BAR), (BAR, 2 * BAR), (3 * BAR / 2, BAR)] {
            let mut a = framed(high)?;
            (a.start, a.span) = (start, span.min(a.song()));
            see(&mut a);
            let n = number(&a, &VOLUME);
            let (x, y, w, h) = a.strand_rect(n).unwrap();
            let all = a.strand_frame(n).context("a frame")?.pulls();
            for want in [Pull::Top, Pull::Bottom, Pull::Side(false), Pull::Side(true), Pull::Corner(false), Pull::Corner(true)] {
                assert!(all.iter().any(|p| p.0 == want), "{high}: no {want:?}");
            }
            let half = room::LEAST / 2.;
            for (i, (pull, px, py)) in all.iter().enumerate() {
                let inside = px - half >= x - 0.1 && px + half <= x + w + 0.1;
                assert!(inside && (y..y + h).contains(py), "{high} {start}: {pull:?} {px} {py}");
                assert!(h >= room::LEAST - 1., "{high}: {h}");
                for (other, ox, oy) in &all[i + 1..] {
                    let apart = (px - ox).abs().max((py - oy).abs());
                    assert!(apart >= room::LEAST - 0.1, "{high} {start}: {pull:?} {other:?} {apart}");
                }
            }
        }
    }
    Ok(())
}
#[test]
fn no_value_stays_beside_a_curve_when_the_finger_is_gone() -> Result<()> {
    let mut a = lane(&VOLUME, &HILL, 116)?;
    let (p, t) = (spot(&a, &VOLUME, HILL[1].0, HILL[1].1), later(&a));
    let to = (p.0, p.1 + 20.);
    // Slower than the time in which a second finger could join it.
    let mut text = format!("{t} down finger 1 {} {}\n", p.0, p.1);
    for k in 1..=5 {
        text += &format!("{} move finger 1 {} {}\n", t + 30 * k, p.0, p.1 + 4. * k as f32);
    }
    hand(&mut a, &text)?;
    assert!(a.arrange.strands.over.is_some(), "a value to go by");
    lift(&mut a, t + 200, to)?;
    assert!(curve(&a, &VOLUME)[1].value < HILL[1].1 - 0.1);
    assert!(a.arrange.strands.over.is_none(), "it covers what the next finger needs");
    Ok(())
}
#[test]
fn a_finger_changes_all_chosen_points_with_a_handle() -> Result<()> {
    let values = |a: &Studio| -> Vec<f32> { curve(a, &VOLUME).iter().map(|p| p.value).collect() };
    let times = |a: &Studio| -> Vec<u64> { curve(a, &VOLUME).iter().map(|p| p.at).collect() };
    for high in [58, 116] {
        let go = |pull: Pull, dx: f32, dy: f32| -> Result<Studio> {
            let mut a = framed(high)?;
            let n = number(&a, &VOLUME);
            let all = a.strand_frame(n).context("a frame")?.pulls();
            let (_, x, y) = *all.iter().find(|p| p.0 == pull).context("a handle")?;
            // Not on its middle.
            let p = (x + 9., y - 9.);
            once(&mut a, pull.label(), |a| self::pull(a, p, (p.0 + dx, p.1 + dy)))?;
            Ok(a)
        };
        let near = |a: f32, b: f32| (a - b).abs() < 0.02;
        let a = go(Pull::Top, 0., 12.)?;
        let v = values(&a);
        assert!(near(v[0], 0.3) && v[1] < 0.68, "{high} {v:?}");
        let a = go(Pull::Bottom, 0., 14.)?;
        let v = values(&a);
        assert!(near(v[1], 0.7) && v[0] < 0.28, "{high} {v:?}");
        let a = go(Pull::Corner(true), 0., -12.)?;
        let v = values(&a);
        assert!(near(v[0], 0.3) && v[2] > 0.42, "{high} {v:?}");
        let bar = spot(&a, &VOLUME, BAR, 0.).0 - spot(&a, &VOLUME, 0, 0.).0;
        let a = go(Pull::Side(true), -bar, 0.)?;
        assert_eq!(times(&a), [BAR, 3 * BAR / 2, 2 * BAR], "{high}");
        let a = go(Pull::Side(false), bar, 0.)?;
        assert_eq!(times(&a), [2 * BAR, 5 * BAR / 2, 3 * BAR], "{high}");
    }
    Ok(())
}
#[test]
fn a_relative_lane_takes_fingers_and_its_points_have_a_ring() -> Result<()> {
    for layer in [Layer::Add, Layer::Scale] {
        let param = VOLUME.kind(Some(layer));
        let mut a = lane(&param, &HILL, 116)?;
        // A tap adds a point, and a finger near it takes it along.
        let p = spot(&a, &param, 5 * BAR / 2, 0.8);
        once(&mut a, "add", |a| {
            let t = later(a);
            tap(a, t, p)
        })?;
        assert_eq!(curve(&a, &param).len(), 4);
        let q = spot(&a, &param, 5 * BAR / 2, 0.2);
        once(&mut a, "move", |a| pull(a, (p.0 + 11., p.1 + 8.), (q.0 + 11., q.1 + 8.)))?;
        let v = curve(&a, &param)[2];
        assert!(v.at == 5 * BAR / 2 && (v.value - 0.2).abs() < 0.03, "{v:?}");
        // The ring on it deletes it, straight down.
        see(&mut a);
        let t = later(&a);
        rest(&mut a, t, q)?;
        assert_eq!(a.ring().map(|r| r.under), Some(Under::Points));
        lift(&mut a, t + 700, (q.0, q.1 + 60.))?;
        assert_eq!(curve(&a, &param).len(), 3, "{}", a.status);
        // Marked time keeps its mark for the ring.
        a.tool_pick(Editor::Lane, Hand::Time)?;
        let (p, q) = (spot(&a, &param, BAR / 2, 0.5), spot(&a, &param, 5 * BAR / 2, 0.5));
        pull(&mut a, p, q)?;
        let mark = a.arrange.strands.mark.context("a mark")?;
        see(&mut a);
        let t = later(&a);
        let mid = spot(&a, &param, 3 * BAR / 2, 0.5);
        rest(&mut a, t, mid)?;
        assert_eq!(a.ring().map(|r| r.under), Some(Under::Points));
        assert_eq!(a.arrange.strands.mark, Some(mark));
        a.touch_lost()?;
    }
    Ok(())
}

// ------------------------------------------------- curves of notes and events

/// The first notes, or events, with a curve for the volume and the keys.
fn carrying(events: bool, touch: bool) -> Result<Studio> {
    let mut a = if events { in_audio(HITS)? } else { in_roll()? };
    match events {
        true => a.events.picks = vec![1],
        false => a.midi.roll.choose_first(1),
    }
    a.carried_new(Owner::Track(a.now.track), VOLUME)?;
    settle(&mut a);
    a.action(Action::Carried(OPEN))?;
    if !a.carried_shown() {
        a.action(Action::Carried(OPEN))?;
    }
    settle(&mut a);
    assert!(a.carried_shown() && a.carried().trace.is_some(), "{}", a.status);
    a.undo.clear();
    if touch {
        a = fingers(a);
    }
    // The one with the curve fills most of the view.
    let h = a.carried().all[0];
    match events {
        true => {
            // The time there begins somewhere else.
            let off = a.carried_canvas().context("a place")?.start - a.wave.start;
            (a.wave.start, a.wave.span) = (h.from - off - 2_000., h.to - h.from + 4_000.);
            a.wave.whole = false;
        }
        false => {
            let g = a.roll_grid();
            let (from, long) = (h.from, h.to - h.from);
            a.midi.roll.zoom(g, long * 1.5 / a.midi.roll.span(), g.x);
            let by = from - long / 4. - a.midi.roll.frame(g).start;
            a.midi.roll.scroll(g, by, 0.);
        }
    }
    see(&mut a);
    see(&mut a);
    Ok(a)
}
/// Where a part of the length of the curve and a value are.
fn there(a: &Studio, part: f64, v: f32) -> Spot {
    let g = a.carried_canvas().expect("a place");
    let s = a.carried();
    let (h, t) = (s.all[0], s.trace.expect("a curve"));
    (g.x(h.place(&t, t.len as f64 * part)), g.y(v))
}
fn points(a: &Studio) -> Vec<(f64, f32)> {
    let t = a.carried().trace.expect("a curve");
    t.points.iter().map(|p| (p.at as f64 / t.len as f64, p.value)).collect()
}
#[test]
fn a_finger_adds_moves_bends_and_removes_points_of_event_curves() -> Result<()> {
    for events in [false, true] {
        let mut a = carrying(events, true)?;
        a.snap = false;
        let had = points(&a).len();
        for (part, v) in [(0.25, 0.8), (0.75, 0.2)] {
            let p = there(&a, part, v);
            once(&mut a, "add", |a| {
                let t = later(a);
                tap(a, t, p)
            })?;
        }
        assert_eq!(points(&a).len(), had + 2, "{events}: {}", a.status);
        // Half a finger beside the first one still means it.
        let find = |a: &Studio, part: f64| {
            let mut all = points(a).into_iter();
            all.position(|p| (p.0 - part).abs() < 0.03).expect("a point")
        };
        let k = find(&a, 0.25);
        let (p, q) = (there(&a, 0.25, 0.8), there(&a, 0.4, 0.6));
        once(&mut a, "move", |a| pull(a, (p.0 + 9., p.1 + 6.), (q.0 + 9., q.1 + 6.)))?;
        let now = points(&a)[k];
        assert!((now.0 - 0.4).abs() < 0.04 && (now.1 - 0.6).abs() < 0.12, "{events} {now:?}");
        // With Alt on the strip it bends the way between two points.
        let shape = |a: &Studio| a.carried().trace.unwrap().points[k].shape.amount();
        let flat = shape(&a);
        let p = there(&a, 0.58, 0.4);
        strip(&mut a, &[Mod::Alt])?;
        once(&mut a, "bend", |a| pull(a, p, (p.0, p.1 - 24.)))?;
        assert_ne!(shape(&a), flat);
        // The ring of a point deletes it.
        let p = there(&a, 0.75, 0.2);
        let (t, n) = (later(&a), points(&a).len());
        rest(&mut a, t, p)?;
        assert_eq!(a.ring().map(|r| r.under), Some(Under::Trace), "{events}");
        lift(&mut a, t + 700, (p.0, p.1 + 60.))?;
        settle(&mut a);
        assert_eq!(points(&a).len(), n - 1, "{events}: {}", a.status);
        // The button beside the roll, and the one of the page, put it away.
        if !events {
            let h = middle(find_top(&a, Action::Carried(OPEN)));
            a.prefs.set.glass = false;
            let t = later(&a);
            tap(&mut a, t, h)?;
            assert!(!a.carried_shown());
            see(&mut a);
            let h = middle(find_top(&a, Action::Carried(OPEN)));
            let t = later(&a);
            tap(&mut a, t, h)?;
            assert!(a.carried_shown());
        }
    }
    Ok(())
}
fn find_top(a: &Studio, action: Action) -> Hit {
    *a.hits.iter().rfind(|h| h.action == action).expect("on show")
}
#[test]
fn a_button_at_the_edge_is_whole_in_the_glass() -> Result<()> {
    let mut a = fingers(in_roll()?);
    a.prefs.set.glass = true;
    see(&mut a);
    let h = find(&a, Action::Carried(OPEN));
    for part in [0.1, 0.5, 0.9] {
        let (t, p) = (later(&a), (h.x + h.w * part, h.y + h.h / 2.));
        tap(&mut a, t, p)?;
        let g = *a.touch_glass().context("a glass")?;
        let (right, low) = (g.from.0 + g.w / g.wide, g.from.1 + g.h / g.wide);
        assert!(g.from.0 <= h.x && right >= h.x + h.w, "{part}: {g:?} {h:?}");
        assert!(g.from.1 <= h.y && low >= h.y + h.h, "{part}: {g:?} {h:?}");
        // The same tap again means the same button.
        let (x, y) = g.below(p).context("in the glass")?;
        assert_eq!(a.hit(x, y).map(|h| h.action), Some(h.action), "{part}");
        a.touch.glass = None;
    }
    Ok(())
}
#[test]
fn dials_of_the_pages_beside_the_events_turn_under_a_finger() -> Result<()> {
    let mut a = carrying(true, true)?;
    let amount = |a: &Studio| a.carried().trace.unwrap().amount;
    let was = amount(&a);
    let p = middle(find_top(&a, Action::Carried(carried::Part::Knob(carried::Dial::Amount))));
    once(&mut a, "amount", |a| pull(a, p, (p.0, p.1 + 40.)))?;
    assert!(amount(&a) < was, "{} {was}", amount(&a));
    // Operators.
    let mut a = fingers(in_audio(HITS)?);
    a.events.picks = vec![1];
    a.events.panel = events::Side::Operators;
    see(&mut a);
    let chance = |a: &Studio| a.now.session.tracks[HITS].lane.clips[0].events().unwrap()[1].acts().chance;
    let p = middle(find_top(&a, Action::Event(events::Part::Knob(events::Dial::Act(events::Act::Chance)))));
    once(&mut a, "chance", |a| pull(a, p, (p.0, p.1 + 40.)))?;
    assert!(chance(&a) < 100);
    Ok(())
}
#[test]
fn rows_of_the_stretch_page_do_what_they_say_at_a_tap() -> Result<()> {
    let mut a = in_audio(SOUND)?;
    a.perform(index("stretch.page"))?;
    settle(&mut a);
    let mut a = fingers(a);
    assert!(a.stretch_shown());
    let mode = |a: &Studio| a.stretch_map().unwrap().style().mode;
    let was = mode(&a);
    let p = middle(find_top(&a, Action::Command(index("stretch.mode-mix") as u16)));
    once(&mut a, "mode", |a| {
        let t = later(a);
        tap(a, t, p)
    })?;
    assert_ne!(mode(&a), was);
    Ok(())
}

// ------------------------------------------------------------- the ring

/// Chosen events with operators on the page beside them.
fn acting() -> Result<Studio> {
    let mut a = in_audio(HITS)?;
    a.events.picks = vec![1];
    a.perform(index("events.chance-down"))?;
    a.key_up(None)?;
    settle(&mut a);
    a.events.focus = false;
    a.focus_panel();
    a.undo.clear();
    see(&mut a);
    Ok(a)
}
#[test]
fn an_event_with_operators_has_a_ring_for_them() -> Result<()> {
    let mut a = fingers(acting()?);
    let own = |a: &Studio| a.now.session.tracks[HITS].lane.clips[0].events().unwrap()[1].acts();
    let was = own(&a);
    assert_ne!(was, Operators::default());
    let s = a.events_stage().context("a stage")?;
    let e = a.now.session.tracks[HITS].lane.clips[0].events().unwrap()[1].clone();
    let p = (s.x((e.start + e.len / 2) as f64), s.area.y + s.area.h * 0.6);
    let t = later(&a);
    rest(&mut a, t, p)?;
    assert_eq!(a.ring().map(|r| r.under), Some(Under::Acting));
    // Up right is more often, and straight down takes all of them away.
    lift(&mut a, t + 700, (p.0 + 60., p.1 - 50.))?;
    a.key_up(None)?;
    settle(&mut a);
    assert!(own(&a).chance > was.chance, "{}", a.status);
    let t = later(&a);
    a.events.picks = vec![1];
    a.perform(index("events.chance-down"))?;
    a.key_up(None)?;
    settle(&mut a);
    rest(&mut a, t + 1000, p)?;
    assert_eq!(a.ring().map(|r| r.under), Some(Under::Acting));
    lift(&mut a, t + 1700, (p.0, p.1 + 60.))?;
    settle(&mut a);
    assert_eq!(own(&a), Operators::default(), "{}", a.status);
    // Without any it has the ring of every event.
    let t = later(&a);
    rest(&mut a, t, p)?;
    assert_eq!(a.ring().map(|r| r.under), Some(Under::Event));
    Ok(())
}
/// Every page and lane of this kind, with what has the keys there.
fn places() -> Result<Vec<(&'static str, Studio, Place, Under)>> {
    let mut all = vec![];
    let mut a = clips()?;
    a.strand_give(strands::Place::new(FIRST, VOLUME));
    key(&mut a, "Ctrl+A")?;
    all.push(("clips", a, Place::Blocks, Under::Block));
    all.push(("points", framed(116)?, Place::Strands, Under::Points));
    let mut a = carrying(false, false)?;
    a.carried.focus = true;
    all.push(("curves of notes", a, Place::Carried, Under::Trace));
    let mut a = carrying(true, false)?;
    a.carried.focus = true;
    all.push(("curves of events", a, Place::Carried, Under::Trace));
    for (track, under) in [(SOUND, Under::Audio), (HITS, Under::Event)] {
        let mut a = in_audio(track)?;
        a.perform(index("stretch.page"))?;
        settle(&mut a);
        all.push(("stretch", a, Place::Stretch, under));
    }
    all.push(("operators", acting()?, Place::Events, Under::Acting));
    Ok(all)
}
#[test]
fn the_key_of_the_ring_opens_it_for_what_has_the_keys() -> Result<()> {
    for (name, mut a, place, under) in places()? {
        see(&mut a);
        assert_eq!(a.layers_below().first(), Some(&place), "{name}");
        // The pointer lies over a clip of another track, or nowhere.
        a.hands.at = (3., 3.);
        let n = steps(&a);
        key(&mut a, "Menu")?;
        assert_eq!(a.ring().map(|r| r.under), Some(under), "{name}: {}", a.status);
        see(&mut a);
        let free = a.ring_items().iter().filter(|i| i.why.is_none()).count();
        assert!(free >= 3, "{name}: {free}");
        assert_eq!(a.layers_below().first(), Some(&place), "{name} keeps the keys");
        key(&mut a, "Menu")?;
        assert!(a.ring().is_none() && steps(&a) == n, "{name}");
    }
    // No command but the ring has the key, in any context.
    let menu = keymap::Chord::parse("Menu").unwrap();
    let with = registry().list.iter().filter(|c| c.defaults.contains(&menu));
    assert_eq!(with.map(|c| c.id.to_string()).collect::<Vec<_>>(), ["touch.ring"]);
    Ok(())
}
#[test]
fn every_action_of_the_new_rings_has_its_place_there() -> Result<()> {
    // A command whose context is not in reach there could never be run.
    for (name, a, _, under) in places()? {
        let near = a.layers_below();
        for id in under.usual() {
            let c = &registry().list[index(id)];
            assert!(near.contains(&c.context), "{name}: {id}");
        }
    }
    Ok(())
}
#[test]
fn letters_are_a_piano_on_these_pages_too() -> Result<()> {
    use sdl2::keyboard::Scancode as S;
    let all = [
        S::A, S::B, S::C, S::D, S::E, S::F, S::G, S::H, S::I, S::J, S::K, S::L, S::M, S::N, S::O, S::P,
        S::Q, S::R, S::S, S::T, S::U, S::V, S::W, S::X, S::Y, S::Z, S::Semicolon, S::Apostrophe,
    ];
    for (name, mut a, _, _) in places()? {
        a.piano_toggle()?;
        let before = (bytes(&a.now.session)?, steps(&a));
        for s in all {
            assert!(a.piano_key(Some(s), true, false, false), "{name}: {s:?}");
            a.piano_key(Some(s), false, false, false);
        }
        assert!((bytes(&a.now.session)?, steps(&a)) == before, "{name}");
        // The ring opens all the same, and a list that takes text has letters.
        assert!(!a.piano_key(Some(S::Application), true, false, false));
        if a.carried_shown() {
            a.carried_command(carried::Key::Choose)?;
            assert!(a.typing() && !a.piano_key(Some(S::A), true, false, false), "{name}");
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- the pen

/// Draw across the middle of a lane with a rising pressure.
fn stroke(a: &mut Studio, (x, y): Spot, wide: f32, kind: &str) -> Result<()> {
    let t = later(a);
    let mut text = format!("{t} down {kind} 1 {x} {y} 0.1\n");
    for k in 1..=20 {
        let p = 0.1 + k as f32 * 0.04;
        text += &format!("{} move {kind} 1 {} {y} {p}\n", t + k * 10, x + wide * k as f32 / 20.);
    }
    text += &format!("{} up {kind} 1 {} {y}", t + 400, x + wide);
    hand(a, &text)
}
#[test]
fn a_light_hand_changes_little_in_a_relative_lane() -> Result<()> {
    // By layer and by where the pen is: the first and the last level.
    for (layer, high, from, to) in [
        (None, 0.6, 0.1, 0.9),
        (Some(Layer::Add), 0.7, 0.55, 0.95),
        (Some(Layer::Add), 0.3, 0.45, 0.05),
        (Some(Layer::Scale), 0.6, 0.9, 0.1),
    ] {
        let param = VOLUME.kind(layer);
        let mut a = lane(&param, &[], 116)?;
        a.tool_pick(Editor::Lane, Hand::Pencil)?;
        a.prefs.set.curves = Source::Pressure;
        a.prefs.set.feel = Default::default();
        see(&mut a);
        let (p, q) = (spot(&a, &param, BAR, high), spot(&a, &param, 2 * BAR, high));
        once(&mut a, "draw", |a| stroke(a, p, q.0 - p.0, "pen"))?;
        let c = curve(&a, &param);
        let at = |t| auto::value(&c, t).unwrap();
        let (first, last) = (at(BAR + 2_000), at(2 * BAR - 2_000));
        assert!((first - from).abs() < 0.1 && (last - to).abs() < 0.1, "{layer:?}: {first} {last}");
        // Without a source the place counts, as with the mouse.
        a.prefs.set.curves = Source::Off;
        see(&mut a);
        stroke(&mut a, p, q.0 - p.0, "pen")?;
        let v = auto::value(&curve(&a, &param), 3 * BAR / 2).unwrap();
        assert!((v - high).abs() < 0.05, "{layer:?}: {v}");
    }
    Ok(())
}
#[test]
fn pressure_draws_event_curves_from_their_middle() -> Result<()> {
    for events in [false, true] {
        for (above, last) in [(0.7, 0.95), (0.3, 0.05)] {
            let mut a = carrying(events, true)?;
            a.snap = false;
            a.prefs.set.curves = Source::Pressure;
            let (p, q) = (there(&a, 0.2, above), there(&a, 0.8, above));
            strip(&mut a, &[Mod::Ctrl])?;
            once(&mut a, "draw", |a| stroke(a, p, q.0 - p.0, "pen"))?;
            let t = a.carried().trace.unwrap();
            let v = |part: f64| auto::value_at(&t.points, t.len as f64 * part).unwrap();
            assert!((v(0.22) - 0.5).abs() < 0.12, "{events}: {}", v(0.22));
            assert!((v(0.79) - last).abs() < 0.1, "{events}: {}", v(0.79));
        }
    }
    Ok(())
}
#[test]
fn the_eraser_of_a_pen_takes_clips_and_points_that_it_touches() -> Result<()> {
    let mut a = clips()?;
    a.now.session.make_block(FIRST, &VOLUME, (3 * BAR, 7 * BAR / 2))?;
    a.rebuild()?;
    a.undo.clear();
    // With any tool in hand, which stays there.
    a.tool_pick(Editor::Lane, Hand::Pencil)?;
    see(&mut a);
    let (p, q) = (spot(&a, &VOLUME, 5 * BAR / 4, 0.4), spot(&a, &VOLUME, 9 * BAR / 4, 0.4));
    once(&mut a, "erase clips", |a| stroke(a, p, q.0 - p.0, "eraser"))?;
    assert_eq!(spans(&a), [(3 * BAR, 7 * BAR / 2)]);
    assert_eq!(a.tool_of(Editor::Lane), Some(Hand::Pencil));
    // With Alt only a part of one, on the grid.
    let (p, q) = (spot(&a, &VOLUME, 13 * BAR / 4, 0.4), spot(&a, &VOLUME, 15 * BAR / 4, 0.4));
    strip(&mut a, &[Mod::Alt])?;
    once(&mut a, "erase a part", |a| stroke(a, p, q.0 - p.0, "eraser"))?;
    assert_eq!(spans(&a), [(3 * BAR, 13 * BAR / 4)]);

    for events in [false, true] {
        let mut a = carrying(events, false)?;
        a.snap = false;
        let mut t = a.carried().trace.unwrap();
        let len = t.len;
        t.points = [(0.1, 0.5), (0.3, 0.8), (0.5, 0.5), (0.7, 0.5), (0.9, 0.5)]
            .map(|(x, v)| Point::new((len as f64 * x) as u64, v, Shape::Linear))
            .to_vec();
        let who: Vec<usize> = a.carried().all.iter().map(|h| h.index).collect();
        a.carried_give(&who, session::carried::Change::Put(t), "Ready".into())?;
        settle(&mut a);
        a.undo.clear();
        // Past the one that is higher.
        let (p, q) = (there(&a, 0.06, 0.5), there(&a, 0.6, 0.5));
        once(&mut a, "erase points", |a| stroke(a, p, q.0 - p.0, "eraser"))?;
        let left: Vec<i32> = points(&a).iter().map(|p| (p.0 * 10.).round() as i32).collect();
        assert_eq!(left, [3, 7, 9], "{events}");
        // With Alt all on the way go, whatever their height.
        let (p, q) = (there(&a, 0.2, 0.2), there(&a, 0.8, 0.2));
        a.modifiers(false, false, true);
        once(&mut a, "erase all on the way", |a| stroke(a, p, q.0 - p.0, "eraser"))?;
        a.modifiers(false, false, false);
        assert_eq!(points(&a).len(), 1, "{events}");
    }
    Ok(())
}

// ------------------------------------------------------- views and renders

/// Work goes on until new audio is there, and is not taken yet.
fn ready(a: &mut Studio) -> Result<()> {
    for _ in 0..20_000 {
        a.tick()?;
        if a.wave.rendered() {
            a.tick()?;
            assert!(a.wave.rendered(), "it waits for the finger");
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    anyhow::bail!("never ready")
}
/// Two fingers that spread or go somewhere together.
fn two(a: &mut Studio, ways: [(Spot, Spot); 2]) -> Result<()> {
    let t = later(a);
    slide(a, t, 16, &ways)
}
#[test]
fn a_pinch_and_a_flick_over_lanes_of_clips_only_move_the_view() -> Result<()> {
    let mut a = clips()?;
    a.span = 2 * BAR;
    see(&mut a);
    let before = bytes(&a.now.session)?;
    let p = spot(&a, &VOLUME, 5 * BAR / 4, 0.5);
    let span = a.span;
    two(&mut a, [(p, (p.0 - 80., p.1)), ((p.0 + 60., p.1), (p.0 + 140., p.1))])?;
    assert!(a.span < span / 2 * 5 / 4, "{} {span}", a.span);
    a.touch.view.stop();
    see(&mut a);
    let (from, t) = (a.start, later(&a));
    slide(&mut a, t, 8, &[((p.0 + 90., p.1), p), ((p.0 + 150., p.1), (p.0 + 60., p.1))])?;
    assert!(a.start > from);
    assert!(bytes(&a.now.session)? == before && steps(&a) == 0);
    assert!(a.arrange.strands.how().is_none());
    Ok(())
}
#[test]
fn fingers_on_a_clip_that_waits_for_its_audio_lose_nothing() -> Result<()> {
    use session::stretch::Mode;
    let start = |a: &Studio| a.now.session.tracks[SOUND].lane.clips[0].start;
    let mode = |a: &Studio| {
        let c = &a.now.session.tracks[SOUND].lane.clips[0];
        c.elastic.as_ref().map(|w| w.style().mode)
    };
    let waiting = || -> Result<Studio> {
        let mut a = fingers(in_audio(SOUND)?);
        a.span = 8 * BAR;
        a.undo.clear();
        see(&mut a);
        a.wave.patience = Duration::ZERO;
        // From here on nothing looks whether it is done before a finger is down.
        a.perform(index("stretch.mode-mix"))?;
        assert!(a.wave.working());
        Ok(a)
    };
    // The view moves while it waits.
    let mut a = waiting()?;
    let h = *a.hits.iter().find(|h| h.action == Clip(SOUND, 0)).context("the clip")?;
    let p = (h.x + h.w * 0.3, h.y + h.h / 2.);
    let span = a.span;
    two(&mut a, [(p, (p.0 - 50., p.1)), ((p.0 + 60., p.1), (p.0 + 110., p.1))])?;
    assert!(a.span < span && start(&a) == 0, "{} {span}", a.span);
    a.touch.view.stop();
    settle(&mut a);
    assert_eq!((mode(&a), steps(&a)), (Some(Mode::Mix), 1), "{}", a.status);
    // It becomes ready while a finger drags it.
    let mut a = waiting()?;
    let bar = h.w * (BAR as f32 / a.now.session.tracks[SOUND].lane.clips[0].len as f32);
    let t = later(&a);
    let (x, y) = p;
    hand(&mut a, &format!("{t} down finger 1 {x} {y}\n{} move finger 1 {} {y}\n{} move finger 1 {} {y}", t + 120, x + 20., t + 160, x + bar / 2.))?;
    ready(&mut a)?;
    hand(&mut a, &format!("{} move finger 1 {} {y}\n{} up finger 1 {} {y}", t + 200, x + bar, t + 400, x + bar))?;
    let moved = start(&a);
    assert!(moved.abs_diff(BAR) < BAR / 8, "{moved}: {}", a.status);
    // The drag stands. Audio that was made for the clip where it lay is not
    // used, as ever, and that is said.
    let mut said = String::new();
    for _ in 0..20_000 {
        if let Err(e) = a.tick() {
            said = format!("{e:#}");
        }
        if !a.wave.working() {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(said.contains("Repeat the edit"), "{said}");
    assert_eq!((start(&a), mode(&a), steps(&a)), (moved, None, 1));
    a.perform(index("stretch.mode-mix"))?;
    settle(&mut a);
    assert_eq!((start(&a), mode(&a), steps(&a)), (moved, Some(Mode::Mix), 2), "{}", a.status);
    a.action(Undo)?;
    a.action(Undo)?;
    assert_eq!((start(&a), steps(&a)), (0, 0));
    Ok(())
}
#[test]
fn audio_that_is_ready_waits_for_a_curve_in_the_hand() -> Result<()> {
    // The lane holds the project as it was, and would put that back.
    let mut a = clips()?;
    a.wave.patience = Duration::ZERO;
    a.pick_clips(vec![(1, 0)]);
    (a.now.track, a.now.clip) = (1, 0);
    a.perform(index("stretch.mode-mix"))?;
    assert!(a.wave.working());
    let (p, q) = (spot(&a, &VOLUME, 3 * BAR / 2, 0.4), spot(&a, &VOLUME, 5 * BAR / 2, 0.4));
    let t = later(&a);
    hand(&mut a, &format!("{t} down finger 1 {} {}\n{} move finger 1 {} {}", p.0, p.1, t + 120, q.0 - 8., q.1))?;
    ready(&mut a)?;
    hand(&mut a, &format!("{} move finger 1 {} {}\n{} up finger 1 {} {}", t + 200, q.0, q.1, t + 400, q.0, q.1))?;
    settle(&mut a);
    assert_eq!(spans(&a), [(2 * BAR, 3 * BAR)]);
    assert!(a.now.session.tracks[1].lane.clips[0].elastic.is_some(), "{}", a.status);
    assert_eq!(steps(&a), 2);
    Ok(())
}

// --------------------------------------------------------------- on show

/// Lanes and pages of this kind, for the tests of sizes.
pub fn pages() -> Result<Vec<(String, Studio)>> {
    let mut all = vec![];
    let mut a = clips()?;
    a.strand_give(strands::Place::new(FIRST, VOLUME));
    all.push(("Automation clips".into(), a));
    all.push(("Automation points".into(), framed(116)?));
    let param = VOLUME.kind(Some(Layer::Add));
    all.push(("Relative lane".into(), lane(&param, &HILL, 58)?));
    all.push(("Curves of notes".into(), carrying(false, false)?));
    all.push(("Curves of events".into(), carrying(true, false)?));
    let mut a = carrying(false, false)?;
    a.carried_command(carried::Key::Choose)?;
    all.push(("Settings for curves".into(), a));
    all.push(("Operators".into(), {
        let mut a = acting()?;
        a.events.panel = events::Side::Operators;
        a
    }));
    for track in [SOUND, HITS] {
        let mut a = in_audio(track)?;
        a.perform(index("stretch.page"))?;
        settle(&mut a);
        all.push((format!("Stretch {track}"), a));
    }
    Ok(all)
}
/// Pages that came from elsewhere and lie over others: the curve window and
/// its pictures, the help in its window and beside a page, the browser, and
/// everything about playing together.
pub fn others() -> Result<Vec<(String, Studio)>> {
    use crate::audio::modulation::{Home, Kind, Modulator};
    let mut all = vec![];
    for name in ["Curve window", "Pictures of curves"] {
        let mut a = wide(4)?;
        a.now.session.tracks[0].lane.modulation.add(Modulator::new(Kind::Drawn, Home::Track))?;
        a.tidy();
        a.now.track = 0;
        a.action(Action::Tab(Tab::Tools(modulation::PAGE)))?;
        settle(&mut a);
        a.perform(index("shape.edit"))?;
        if name.starts_with("Pictures") {
            settle(&mut a);
            a.perform(index("board.pictures"))?;
        }
        settle(&mut a);
        assert!(a.drawing(), "{name}: {}", a.status);
        all.push((name.into(), a));
    }
    for name in ["Wavetable window", "Pictures of wavetables"] {
        let mut a = wide(4)?;
        a.now.session.tracks[0].lane.modulation.add(Modulator::new(Kind::Scan, Home::Track))?;
        a.tidy();
        a.now.track = 0;
        a.action(Action::Tab(Tab::Tools(modulation::PAGE)))?;
        settle(&mut a);
        a.perform(index("table.edit"))?;
        settle(&mut a);
        if name.starts_with("Pictures") {
            a.perform(index("bench.previous"))?;
        } else {
            a.perform(index("bench.new"))?;
        }
        settle(&mut a);
        assert!(a.milling(), "{name}: {}", a.status);
        all.push((name.into(), a));
    }
    for (name, id) in [
        ("Help panel", "help.focus"),
        ("Help window", "help.manual"),
        ("Key reference", "help.keys"),
        ("Sync page", "go.sync"),
        ("Clock page", "go.sync-midi"),
        ("Browser", "browser.popup"),
    ] {
        let mut a = wide(4)?;
        settle(&mut a);
        a.perform(index(id)).with_context(|| id.to_string())?;
        settle(&mut a);
        all.push((name.into(), a));
    }
    Ok(all)
}

/// Each module that a patch can have is set, wired and chosen with a finger, as
/// large as a tap on "Fit" shows it alone.
#[test]
fn every_module_of_a_patch_is_worked_with_a_finger() -> Result<()> {
    use crate::audio::modular::{Kind as Block, Node, Patch};
    let mut turned = 0;
    for kind in Block::ALL {
        let mut a = wide(1)?;
        let mut p = Patch { nodes: vec![], cables: vec![], ..Patch::default() };
        let mut n = Node::new(*kind);
        n.at = Some([4, 4]);
        p.add(n)?;
        let id = p.nodes[0].id;
        a.now.session.tracks[0].lane.modular = p;
        a.prefs.set.fingers = settings::Fingers::On;
        a.touch_window(1160., 740.);
        a.action(Action::Tab(Tab::Tools(11)))?;
        let draw = |a: &mut Studio| (0..2).for_each(|_| drop(look(a, (1160, 740))));
        draw(&mut a);
        a.perform(index("patch.fit"))?;
        draw(&mut a);
        let c = find(&a, Action::Patch(patch::Part::Canvas));
        let knobs = &patch::shape(*kind).knobs;
        let place = |a: &Studio, k: usize| {
            let at = &patch::shape(*kind).knobs[k];
            let g = patch::GRID * 4.;
            a.patch.screen(g + at.x + at.w / 2., g + at.y + at.h / 2.)
        };
        for k in 0..knobs.len() {
            let from = place(&a, k);
            let inside = from.0 > c.x && from.0 < c.x + c.w && from.1 > c.y && from.1 < c.y + c.h;
            assert!(inside, "{kind:?}: knob {k} at {from:?} lies outside {c:?}");
            let was = a.now.session.tracks[0].lane.modular.clone();
            let ms = 5000 * (k as u64 + 1);
            // Up, and down where it stood at its end.
            for way in [-110., 110.] {
                let to = (from.0, from.1 + way);
                let at = ms + if way > 0. { 2000 } else { 0 };
                slide(&mut a, at, 20, &[(from, to)])?;
                let asks = a.patch.popup.is_some() || a.desk.palette.is_some();
                if asks || a.now.session.tracks[0].lane.modular != was {
                    break;
                }
            }
            // Which track is heard, and which connector of the audio device,
            // comes from a list, which opens at the touch.
            if (*kind == Block::Sidechain || kind.gear()) && k == 0 {
                // Sources have the one with a search.
                let list = match kind {
                    Block::Sidechain => a.desk.palette.take().is_some(),
                    _ => a.patch.popup.take().is_some(),
                };
                assert!(list, "{kind:?}: no list to choose from");
                turned += 1;
                draw(&mut a);
                continue;
            }
            let now = &a.now.session.tracks[0].lane.modular;
            assert!(*now != was, "{kind:?}: a finger does not turn knob {k}: {}", a.status);
            assert_eq!(now.nodes.len(), 1, "{kind:?}");
            assert_eq!(now.nodes[0].at, was.nodes[0].at, "{kind:?} was moved, not turned");
            draw(&mut a);
            turned += 1;
        }
        a.patch_choose(place_of(&a, &c).0, place_of(&a, &c).1)?;
        assert!(a.now.session.tracks[0].lane.modular.index_of(id).is_some());
    }
    assert!(turned > 200, "{turned}");
    Ok(())
}
fn place_of(a: &Studio, c: &Hit) -> (f32, f32) {
    let g = patch::GRID * 4.;
    let (x, y) = a.patch.screen(g + 30., g + 8.);
    (x.max(c.x + 1.), y.max(c.y + 1.))
}

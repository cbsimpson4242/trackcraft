// SPDX-License-Identifier: GPL-3.0-or-later
//! Operators of events from the panel, the inspector and the commands.
use super::*;
use crate::{
    session::notefx::{Occurrence, Operators},
    studio::inspector::Field,
};

fn act(a: &mut Studio, picks: &[usize], o: Operators) -> Result<()> {
    let s = &mut a.now.session;
    s.edit_events(0, Place::Clip(0), picks, &Op::Act(o), &Progress::default())?;
    Ok(())
}
/// One event with each operator, and one with all of them.
pub(super) fn dress(a: &mut Studio) -> Result<()> {
    let o = Operators::default();
    let all = [
        Operators { chance: 40, ..o },
        Operators { repeats: 4, curve: 50, ramp: -70, ..o },
        Operators { occurrence: Occurrence::First, ..o },
        Operators { cycles: 6, mask: 0b10_1011, ..o },
        Operators { rate: 120, ramp: 60, ..o },
        Operators {
            chance: 70,
            repeats: 3,
            occurrence: Occurrence::NotPrevious,
            cycles: 4,
            mask: 0b0101,
            ..o
        },
    ];
    for (k, o) in all.into_iter().enumerate() {
        act(a, &[k], o)?;
    }
    Ok(())
}
fn acts(a: &Studio) -> Vec<Operators> {
    list(a).iter().map(Audio::acts).collect()
}
fn cell(a: &mut Studio, part: Part) -> (f32, f32) {
    see(a);
    let h = a.hits.iter().rev().find(|h| h.action == Action::Event(part));
    let h = h.unwrap_or_else(|| panic!("{part:?} is not on screen"));
    (h.x + h.w / 2., h.y + h.h / 2.)
}

#[test]
fn chosen_events_keep_what_tells_them_apart() -> Result<()> {
    let mut a = studio()?;
    dress(&mut a)?;
    tap(&mut a, "/")?;
    assert_eq!(a.events.panel, Side::Operators);
    pick(&mut a, &[0, 1, 5]);
    // Each from its own value.
    tap(&mut a, "Alt+Shift+L")?;
    let chances = |a: &Studio| acts(a).iter().map(|o| o.chance).collect::<Vec<_>>();
    assert_eq!(chances(&a), [30, 90, 100, 100, 100, 60, 100, 100]);
    tap(&mut a, "Alt+R")?;
    let repeats: Vec<u8> = acts(&a).iter().map(|o| o.repeats).collect();
    assert_eq!(repeats, [2, 5, 1, 1, 1, 4, 1, 1]);
    // A condition is the same for all, by the first of them.
    tap(&mut a, "Ctrl+Alt+E")?;
    let when: Vec<Occurrence> = acts(&a).iter().map(|o| o.occurrence).collect();
    use Occurrence::{Always, First};
    assert_eq!(when, [First, First, First, Always, Always, First, Always, Always]);
    // A pass that some of them have goes off for these.
    pick(&mut a, &[3, 5]);
    tap(&mut a, "Alt+Shift+Z")?;
    let masks: Vec<u8> = acts(&a).iter().map(|o| o.mask & 0b1111).collect();
    assert_eq!((masks[3], masks[5]), (0b1010, 0b0100));
    assert!(key(&mut a, "Alt+Z").is_ok() && a.events.pass == 1);
    // Choices of old stay with their events in another order.
    pick(&mut a, &[0]);
    let number = |a: &Studio, k: usize| list(a)[k].tag.as_ref().unwrap().number;
    let was = number(&a, 0);
    tap(&mut a, "Shift+B")?;
    assert_eq!(number(&a, 1), was);
    Ok(())
}

#[test]
fn the_panel_changes_operators_by_hand() -> Result<()> {
    let mut a = studio()?;
    pick(&mut a, &[1, 2]);
    let tab = Part::Do(Key::Panel(1));
    let (x, y) = cell(&mut a, tab);
    a.press(x, y)?;
    a.release()?;
    go_on(&mut a)?;
    assert_eq!(a.events.panel, Side::Operators);
    assert_eq!(steps(&a), 0);
    let done = |a: &mut Studio, part: Part, by: f32, what: &str| -> Result<Operators> {
        let (before, n) = (bytes(&a.now.session)?, steps(a));
        let (x, y) = cell(a, part);
        a.press(x, y)?;
        if by != 0. {
            a.motion(x, y - by / 2.);
            a.motion(x, y - by);
        }
        a.release()?;
        go_on(a)?;
        settle(a)?;
        one_step(a, &before, n, what)?;
        assert_eq!(a.events.picks, [1, 2], "{what}");
        assert_eq!(acts(a)[1], acts(a)[2]);
        Ok(acts(a)[1])
    };
    let knob = |a: Act| Part::Knob(Dial::Act(a));
    assert_eq!(done(&mut a, knob(Act::Chance), -60., "chance")?.chance, 70);
    assert_eq!(done(&mut a, knob(Act::Passes), 32., "passes")?.cycles, 3);
    let o = done(&mut a, Part::Do(Key::Turn(Some(1))), 0., "pass")?;
    assert!(o.recurs(0) && !o.recurs(1) && o.recurs(2));
    assert_eq!(done(&mut a, knob(Act::Repeats), 48., "repeats")?.repeats, 4);
    assert_eq!(done(&mut a, knob(Act::Timing), 40., "timing")?.curve, 20);
    assert_eq!(done(&mut a, knob(Act::Loudness), -40., "level")?.ramp, -20);
    assert_eq!(done(&mut a, knob(Act::Rate), 96., "rate")?.rate, 120);
    let o = done(&mut a, Part::Do(Key::When(1)), 0., "condition")?;
    assert_eq!(o.occurrence, Occurrence::First);
    done(&mut a, Part::Do(Key::Reseed), 0., "seed")?;
    assert!(done(&mut a, Part::Do(Key::Plain), 0., "plain")?.is_default());
    // It says where the chosen ones differ.
    act(&mut a, &[1], Operators { chance: 10, ..Operators::default() })?;
    let row = |a: &Studio, f: Field| {
        let rows = a.events_rows();
        rows.into_iter().find(|r| r.0 == f).map(|r| r.2).unwrap()
    };
    assert!(row(&a, Field::Event(Some(Act::Chance))).1);
    assert!(!row(&a, Field::Event(Some(Act::Repeats))).1);
    Ok(())
}

#[test]
fn the_inspector_types_operators() -> Result<()> {
    let mut a = studio()?;
    dress(&mut a)?;
    pick(&mut a, &[0, 3]);
    let set = |a: &mut Studio, f: Field, text: &str| -> Result<()> {
        let (before, n) = (bytes(&a.now.session)?, steps(a));
        a.inspect_typed(f, text)?;
        one_step(a, &before, n, text)
    };
    let of = |a: Act| Field::Event(Some(a));
    set(&mut a, of(Act::Chance), "55%")?;
    set(&mut a, of(Act::Repeats), "6")?;
    set(&mut a, of(Act::Timing), "-35")?;
    set(&mut a, of(Act::Loudness), "25")?;
    set(&mut a, Field::EventTurn, "1, 3 4")?;
    let all = acts(&a);
    for o in [all[0], all[3]] {
        assert_eq!((o.chance, o.repeats, o.curve, o.ramp), (55, 6, -35, 25));
        assert!(o.recurs(0) && !o.recurs(1) && o.recurs(2) && o.recurs(3));
    }
    assert_eq!((all[0].cycles, all[3].cycles), (4, 6));
    assert!(a.inspect_typed(Field::EventTurn, "9").is_err());
    a.inspect_step(of(Act::Rate), 1)?;
    assert_eq!(acts(&a)[0].rate, 30);
    a.inspect_step(Field::Event(None), 1)?;
    assert_eq!(acts(&a)[3].occurrence, Occurrence::First);
    Ok(())
}

#[test]
fn written_out_a_clip_sounds_as_it_did() -> Result<()> {
    let mut a = studio()?;
    dress(&mut a)?;
    a.now.session.loop_clips(&[(0, 0)], Looping::Shown)?;
    a.now.session.resize_clips(&[(0, 0)], false, 24 * BEAT as i64)?;
    settle(&mut a)?;
    let mix = render(&a.now.session)?;
    // Another seed, another play. Back again, it is the first one.
    tap(&mut a, "Ctrl+Shift+N")?;
    assert!(render(&a.now.session)? != mix);
    a.action(Undo)?;
    settle(&mut a)?;
    // First what is marked in the arrangement, then the rest.
    assert!(a.events_refusal(Key::WriteOut(true)).is_some());
    a.arrange.range = Some((6 * BEAT, 13 * BEAT));
    tap(&mut a, "Ctrl+Alt+Shift+O")?;
    let clips = |a: &Studio| a.now.session.tracks[0].lane.clips.clone();
    let acting: Vec<bool> = clips(&a).iter().map(Audio::acting).collect();
    assert_eq!(acting, [true, false, true]);
    near(&render(&a.now.session)?, &mix, 1e-6);
    a.now.clip = 2;
    settle(&mut a)?;
    tap(&mut a, "Ctrl+Alt+O")?;
    assert!(!clips(&a)[2].acting());
    near(&render(&a.now.session)?, &mix, 1e-6);
    Ok(())
}

#[test]
fn slices_get_the_operators_that_were_chosen() -> Result<()> {
    let mut a = studio()?;
    pick(&mut a, &[2]);
    for _ in 0..4 {
        tap(&mut a, "Ctrl+Shift+I")?;
    }
    tap(&mut a, "Alt+C")?;
    let all = acts(&a);
    let two = all.iter().filter(|o| o.repeats == 2).count();
    assert!(two >= 2 && all.len() == 7 + two, "{two} of {}", all.len());
    Ok(())
}

/// What the operators do can be seen: signs, attacks and rounds that rest.
#[test]
fn operators_are_seen_on_events() -> Result<()> {
    let fonts = fonts();
    let picture = |a: &mut Studio| -> Result<Vec<u8>> {
        pick(a, &[7]);
        settle(a)?;
        a.status.clear();
        a.refresh_tools(900.);
        let mut surface = skia_safe::surfaces::raster_n32_premul((1440, 900)).unwrap();
        let mut hits = vec![];
        let mut d = crate::paint::Draw {
            canvas: surface.canvas(),
            fonts: &fonts,
            hits: &mut hits,
            sx: 1.,
            sy: 1.,
        };
        crate::workspace::draw(&mut d, &a.view(), 1440., 900.);
        a.hits = hits;
        let pixels = surface.peek_pixels().unwrap();
        Ok(pixels.bytes().unwrap().to_vec())
    };
    let mut a = studio()?;
    a.now.session.loop_clips(&[(0, 0)], Looping::Shown)?;
    a.now.session.resize_clips(&[(0, 0)], false, 8 * BEAT as i64)?;
    a.wave.whole = true;
    let o = Operators::default();
    let bare = picture(&mut a)?;
    let all = [
        Operators { chance: 40, ..o },
        Operators { repeats: 3, ..o },
        Operators { rate: 120, ..o },
        Operators { occurrence: Occurrence::First, ..o },
        Operators { occurrence: Occurrence::NotFirst, ..o },
        Operators { cycles: 3, mask: 0b011, ..o },
    ];
    let mut seen = vec![bare.clone()];
    for o in all {
        act(&mut a, &[2], o)?;
        let now = picture(&mut a)?;
        assert!(seen.iter().all(|p| *p != now), "{o:?} looks like another");
        seen.push(now);
    }
    act(&mut a, &[2], o)?;
    assert!(picture(&mut a)? == bare);
    Ok(())
}

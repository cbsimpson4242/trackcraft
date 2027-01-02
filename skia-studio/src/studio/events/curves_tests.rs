// SPDX-License-Identifier: GPL-3.0-or-later
//! Curves of the settings of a stretch mode: with keys, with the pointer, from
//! the stretch page, and where there is nothing that they could move.
use super::*;
use crate::{
    session::stretch::Curved,
    studio::stretch::{Setting, CURVED},
};

/// The fourth event is stretched in this mode and chosen.
fn stretched(mode: Mode) -> Result<Studio> {
    let mut a = studio()?;
    run(
        &mut a,
        &[3],
        Op::Warp(vec![Edit::Mode(mode), Edit::Length(BEAT * 2)]),
    )?;
    settle(&mut a)?;
    a.undo.clear();
    pick(&mut a, &[3]);
    Ok(a)
}
fn run(a: &mut Studio, picks: &[usize], op: Op) -> Result<()> {
    a.events_run(vec![(picks.to_vec(), op)], "Stretching", "Done".to_string())
}
fn map(a: &Studio, k: usize) -> Warp {
    a.now.session.warp_of(&list(a)[k]).unwrap()
}
fn all(mode: Mode) -> impl Iterator<Item = (Setting, Curved)> {
    let own = Setting::of(mode).iter();
    own.filter_map(|s| Some((*s, s.curve()?)))
}

#[test]
fn every_setting_of_every_mode_gets_a_curve_by_keys_and_by_hand() -> Result<()> {
    for mode in Mode::ALL {
        let mut a = stretched(mode)?;
        let s = a.events_scene()?;
        let lanes = a.events_lanes(&s);
        let own = all(mode).map(|s| Lane::Setting(s.0));
        let want: Vec<Lane> = own.collect();
        assert_eq!(lanes[5..lanes.len() - 1], want, "{mode:?}");
        for (what, curve) in all(mode) {
            let name = format!("{mode:?} {what:?}");
            lane(&mut a, Lane::Setting(what))?;
            let rest = curve.now(&map(&a, 3).style());
            // A first point says what is heard anyway.
            (a.wave.cursor, a.cursor) = (3.5 * BEAT as f64, 3 * BEAT + BEAT / 2);
            let (before, n) = (bytes(&a.now.session)?, steps(&a));
            tap(&mut a, "Enter")?;
            assert_eq!(map(&a, 3).curve(curve).len(), 1, "{name}: {}", a.status);
            assert!(
                (map(&a, 3).curve(curve)[0].value - rest).abs() < 1e-6,
                "{name}"
            );
            one_step(&mut a, &before, n, &name)?;
            // A second one by hand where the pointer is, ahead of the first. Then
            // it is moved with a key.
            let stage = a.events_stage().context("nothing on show")?;
            let high = if rest > 0.5 { 0.25 } else { 0.75 };
            let (x, y) = (spot(&a, 3.25 * BEAT as f64, 0.).0, stage.y(high));
            a.press(x, y)?;
            a.release()?;
            settle(&mut a)?;
            let got = map(&a, 3).curve(curve).to_vec();
            assert!(
                got.len() == 2 && (got[0].value - high).abs() < 0.3,
                "{name} {got:?}"
            );
            a.events.point = Some(0);
            let n = steps(&a);
            a.events_key(
                Key::Level(if got[0].value > 0.5 { -1 } else { 1 }, false),
                false,
            )?;
            a.key_up(None)?;
            settle(&mut a)?;
            let now = map(&a, 3).curve(curve)[0].value;
            assert!(
                steps(&a) == n + 1 && now != got[0].value,
                "{name}: {}",
                a.status
            );
            // Reset takes it away.
            a.events_key(Key::Reset, false)?;
            settle(&mut a)?;
            assert!(map(&a, 3).curve(curve).is_empty(), "{name}");
        }
    }
    Ok(())
}

#[test]
fn a_setting_with_a_curve_says_so_and_is_not_turned() -> Result<()> {
    let mut a = stretched(Mode::Hits)?;
    a.perform(commands::index("stretch.page"))?;
    let row = commands::index("stretch.keep");
    a.stretch_go("stretch.keep")?;
    settle(&mut a)?;
    // The page leads to the curve, and gives it the keys.
    tap(&mut a, "C")?;
    assert_eq!(a.events.lane, Lane::Setting(Setting::Keep));
    assert!(!a.stretch_focus(), "{}", a.status);
    a.wave.cursor = 3.5 * BEAT as f64;
    tap(&mut a, "Enter")?;
    assert_eq!(map(&a, 3).curve(Curved::Kept).len(), 1, "{}", a.status);
    assert_eq!(Setting::Keep.value(&map(&a, 3)), "Curve");
    let why = a.blocked_in(row, &[commands::registry().list[row].context]);
    assert_eq!(why, Some(CURVED));
    let before = bytes(&a.now.session)?;
    assert!(a.perform(row).is_err());
    assert!(bytes(&a.now.session)? == before);
    // The others can be turned as before.
    a.perform(commands::index("stretch.fade"))?;
    settle(&mut a)?;
    assert!(bytes(&a.now.session)? != before);
    // A row that is no setting of the mode has none.
    a.stretch_go("stretch.usual")?;
    assert!(a.perform(commands::index("stretch.curve")).is_err());
    Ok(())
}

#[test]
fn an_event_in_another_mode_shows_no_curve_and_takes_none() -> Result<()> {
    let mut a = stretched(Mode::Hits)?;
    lane(&mut a, Lane::Setting(Setting::Keep))?;
    a.wave.cursor = 3.5 * BEAT as f64;
    tap(&mut a, "Enter")?;
    let curve = map(&a, 3).curve(Curved::Kept).to_vec();
    run(&mut a, &[3], Op::Warp(vec![Edit::Mode(Mode::Light)]))?;
    settle(&mut a)?;
    pick(&mut a, &[3]);
    let e = &list(&a)[3];
    assert!(points(e, Lane::Setting(Setting::Keep)).is_empty());
    let why = a.events_refusal(Key::Add);
    assert_eq!(why, Some(Setting::Keep.needs()));
    let before = bytes(&a.now.session)?;
    assert!(a.events_command(Key::Add).is_err());
    assert!(bytes(&a.now.session)? == before);
    // It is there again in the mode that has it.
    run(&mut a, &[3], Op::Warp(vec![Edit::Mode(Mode::Hits)]))?;
    settle(&mut a)?;
    assert_eq!(map(&a, 3).curve(Curved::Kept), curve);
    Ok(())
}

#[test]
fn heights_of_a_curve_are_told_in_the_words_of_the_setting() {
    let text = |s: Setting, v: f32| Lane::Setting(s).text(v);
    assert_eq!(text(Setting::Formants, 1.), "100%");
    assert_eq!(text(Setting::Sense, 0.25), "25%");
    assert_eq!(text(Setting::Keep, 0.), "5%");
    assert_eq!(text(Setting::Fade, 1.), "2000 ms");
    assert_eq!(text(Setting::Length, 0.), "1.0 ms");
    assert_eq!(text(Setting::Follow, 0.6), "On");
    assert_eq!(text(Setting::After, 0.), "Fade");
    let note = |key: f64| Curved::Note.norm(key);
    let low = session::key::note_name(45, None);
    assert_eq!(text(Setting::Note, note(45.)), low);
    assert_eq!(text(Setting::Note, note(45.25)), format!("{low} +25 ct"));
    for s in Setting::ALL.into_iter().filter(|s| s.curve().is_some()) {
        for v in s.lines() {
            assert!((Lane::Setting(s).heard(*v) - v).abs() < 1e-6, "{s:?}");
            assert!(!text(s, *v).is_empty());
        }
        assert!((0. ..=1.).contains(&s.round(1.)) && s.rung(false) > 0.);
    }
}

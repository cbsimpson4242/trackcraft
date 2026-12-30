// SPDX-License-Identifier: GPL-3.0-or-later
//! Random ranges on the automation page.
use super::*;

#[test]
fn ranges_on_the_page_have_keys_controls_and_handles() -> Result<()> {
    let mut a = app()?;
    a.span = 800;
    let v = |t: u64, v: f32| Point::new(t, v, Shape::Linear);
    auto::store(&mut a.now.session, TRACK, &Param::Gain, vec![v(200, 0.5), v(400, 0.5)])?;
    let wide = |a: &Studio| -> Vec<f32> {
        lane(a, TRACK, &Param::Gain).iter().map(Point::spread).collect()
    };
    let same = |a: &Studio, x: f32, y: f32| {
        let w = wide(a);
        assert!((w[0] - x).abs() < 0.01 && (w[1] - y).abs() < 0.01, "{w:?}");
    };
    a.cursor = 700;
    assert!(a.curve_refusal(Key::Range(1)).is_some() && a.curve_refusal(Key::Dice).is_some());
    a.envelope.selected = vec![200, 400];
    keys(&mut a, &[Key::Range(1), Key::Range(1)])?;
    same(&a, 0.1, 0.1);
    assert_eq!(a.undo.len(), 1);
    a.curve_control(Control::Range, -1)?;
    same(&a, 0.05, 0.05);
    a.curve_refresh();
    assert_eq!(a.envelope.page.random, "±5%");
    let numbers = |a: &Studio| -> Vec<Option<u32>> {
        lane(a, TRACK, &Param::Gain).iter().map(Point::number).collect()
    };
    let (old, n) = (numbers(&a), a.undo.len());
    a.envelope.selected = vec![200];
    a.curve_control(Control::Dice, 1)?;
    assert!(numbers(&a)[0] != old[0] && numbers(&a)[1] == old[1]);
    assert_eq!(a.undo.len(), n + 1);
    a.action(Undo)?;
    assert_eq!(numbers(&a), old);
    // A point with Ctrl and Alt, then the lower end of what it has now.
    a.envelope.selected.clear();
    a.modifiers(false, true, true);
    a.press(400., 100.)?;
    a.motion(400., 70.);
    a.release()?;
    a.modifiers(false, false, false);
    same(&a, 0.05, 0.2);
    assert_eq!(a.envelope.selected, [400]);
    let n = a.undo.len();
    a.press(400., 140.)?;
    a.motion(400., 160.);
    a.release()?;
    same(&a, 0.05, 0.3);
    assert_eq!(a.undo.len(), n + 1);
    // Moving a point takes its range along.
    a.press(400., 100.)?;
    a.motion(500., 90.);
    a.release()?;
    same(&a, 0.05, 0.3);
    assert_eq!(numbers(&a), old);
    // The tempo has none.
    a.envelope.bus = Some(0);
    a.envelope.param = Param::Tempo;
    assert!(a.on_tempo());
    assert_eq!(a.curve_refusal(Key::Range(1)), Some(super::super::super::dice::TEMPO));
    assert!(a.curve_key(Key::Range(1), false).is_err());
    Ok(())
}

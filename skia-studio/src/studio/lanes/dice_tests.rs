// SPDX-License-Identifier: GPL-3.0-or-later
//! Random ranges in lanes: by key, by pointer and typed, for one point and for
//! several, and new dice.
use super::super::super::{
    commands,
    control::net::host::allowed,
    inspector::Field,
};
use super::*;

fn spreads(a: &Studio, owner: Owner, p: &Param) -> Vec<f32> {
    let round = |v: f32| (v * 1000.).round() / 1000.;
    curve(a, owner, p).iter().map(|p| round(p.spread())).collect()
}
fn numbers(a: &Studio, p: &Param) -> Vec<Option<u32>> {
    curve(a, FIRST, p).iter().map(Point::number).collect()
}
fn choose(a: &mut Studio, times: &[u64]) {
    a.strand_give(Place::new(FIRST, VOLUME));
    a.arrange.strands.drop_marks();
    a.arrange.strands.put(FIRST, &VOLUME, times.to_vec());
    see(a);
}

#[test]
fn a_range_has_keys_and_new_dice_are_one_step() -> Result<()> {
    let mut a = open()?;
    set(&mut a, FIRST, &VOLUME, &RISE);
    set(&mut a, FIRST, &PAN, &RISE);
    // Nothing is meant yet, and nothing can be thrown.
    a.strand_give(Place::new(FIRST, VOLUME));
    for id in ["lanes.range-wider", "lanes.range-type", "lanes.range-dice", "lanes.range-none"] {
        assert!(a.blocked_in(commands::index(id), &a.layers()).is_some(), "{id}");
    }
    choose(&mut a, &[0, BAR_LEN]);
    exact(&mut a, |a| key(a, "Y"))?;
    assert_eq!(spreads(&a, FIRST, &VOLUME), [0.05, 0.05, 0.]);
    assert_eq!(pairs(&a, FIRST, &VOLUME), [(0, 0.2), (BAR_LEN, 0.6), (2 * BAR_LEN, 0.4)]);
    let one = numbers(&a, &VOLUME);
    assert!(one[0].is_some() && one[0] != one[1] && one[2].is_none());
    // Keys in a row are one step to undo, and keep the dice.
    exact(&mut a, |a| {
        key(a, "Y")?;
        key(a, "Y")
    })?;
    assert_eq!(spreads(&a, FIRST, &VOLUME), [0.15, 0.15, 0.]);
    assert_eq!(numbers(&a, &VOLUME), one);
    exact(&mut a, |a| key(a, "Shift+Y"))?;
    assert_eq!(spreads(&a, FIRST, &VOLUME), [0.1, 0.1, 0.]);
    // New dice for the chosen point alone, then for the whole lane.
    choose(&mut a, &[0]);
    exact(&mut a, |a| key(a, "E"))?;
    let two = numbers(&a, &VOLUME);
    assert!(two[0] != one[0] && two[1] == one[1]);
    a.arrange.strands.drop_marks();
    exact(&mut a, |a| key(a, "E"))?;
    let three = numbers(&a, &VOLUME);
    assert!(three[0] != two[0] && three[1] != two[1]);
    assert_eq!(spreads(&a, FIRST, &VOLUME), [0.1, 0.1, 0.]);
    // For the song, which leaves the points alone.
    let n = a.now.session.play.dice;
    exact(&mut a, |a| a.perform(commands::index("lanes.dice-song")))?;
    assert!(a.now.session.play.dice != n && numbers(&a, &VOLUME) == three);
    // Marked time over two lanes.
    a.strand_give(Place::new(FIRST, VOLUME));
    a.arrange.strands.drop_marks();
    a.arrange.strands.marked = vec![(FIRST, VOLUME), (FIRST, PAN)];
    a.arrange.strands.mark = Some((BAR_LEN / 2, 2 * BAR_LEN));
    exact(&mut a, |a| key(a, "Y"))?;
    assert_eq!(spreads(&a, FIRST, &VOLUME), [0.1, 0.15, 0.05]);
    assert_eq!(spreads(&a, FIRST, &PAN), [0., 0.05, 0.05]);
    assert_ne!(numbers(&a, &VOLUME)[2], numbers(&a, &PAN)[2]);
    exact(&mut a, |a| key(a, "Shift+E"))?;
    assert_eq!(spreads(&a, FIRST, &VOLUME), [0.1, 0., 0.]);
    assert_eq!(spreads(&a, FIRST, &PAN), [0.; 3]);
    // Everything but the text can be asked for from elsewhere.
    for id in ["wider", "narrower", "dice", "none"] {
        assert!(allowed(&format!("lanes.range-{id}")), "{id}");
    }
    assert!(allowed("lanes.dice-song") && !allowed("lanes.range-type"));
    Ok(())
}

#[test]
fn a_range_is_dragged_and_typed_for_several_points() -> Result<()> {
    let mut a = open()?;
    set(&mut a, FIRST, &VOLUME, &RISE);
    see(&mut a);
    let n = lane_of(&a, FIRST, &VOLUME);
    // From a point with Ctrl and Alt, by as far as the pointer goes.
    a.modifiers(false, true, true);
    let (from, to) = (spot(&a, n, BAR_LEN, 0.6), spot(&a, n, BAR_LEN, 0.8));
    exact(&mut a, |a| drag(a, from, to))?;
    a.modifiers(false, false, false);
    let near = |x: f32, y: f32| (x - y).abs() < 0.03;
    let wide = spreads(&a, FIRST, &VOLUME);
    assert!(wide[0] == 0. && near(wide[1], 0.2) && wide[2] == 0., "{wide:?}");
    assert_eq!(pairs(&a, FIRST, &VOLUME)[1], (BAR_LEN, 0.6));
    // Its ends are handles while it is selected, the lower one downwards.
    let had = curve(&a, FIRST, &VOLUME)[1].spread();
    let (from, to) = (spot(&a, n, BAR_LEN, 0.6 - had), spot(&a, n, BAR_LEN, 0.5 - had));
    exact(&mut a, |a| drag(a, from, to))?;
    assert!(near(spreads(&a, FIRST, &VOLUME)[1], had + 0.1));
    let had = curve(&a, FIRST, &VOLUME)[1].spread();
    let (from, to) = (spot(&a, n, BAR_LEN, 0.6 + had), spot(&a, n, BAR_LEN, 0.6));
    exact(&mut a, |a| drag(a, from, to))?;
    assert!(near(spreads(&a, FIRST, &VOLUME)[1], 0.));
    // Escape leaves everything as it was.
    a.modifiers(false, true, true);
    let before = bytes(&a);
    a.press(from.0, spot(&a, n, BAR_LEN, 0.6).1)?;
    a.motion(from.0, from.1 - 20.);
    assert!(bytes(&a) != before && a.strand_cancel());
    assert!(bytes(&a) == before);
    a.release()?;
    a.modifiers(false, false, false);
    // Typed in the lane, for two points at once.
    choose(&mut a, &[0, 2 * BAR_LEN]);
    exact(&mut a, |a| {
        key(a, "Alt+Shift+Enter")?;
        a.type_text("12.5 %")?;
        key(a, "Enter")
    })?;
    let wide = spreads(&a, FIRST, &VOLUME);
    assert_eq!((wide[0], wide[2]), (0.125, 0.125));
    // And in the inspector, where the row says what they have.
    let row = |a: &mut Studio, f: Field| {
        see(a);
        let r = a.inspector.rows.iter().position(|r| r.field == f);
        a.inspector.focus = true;
        a.arrange.focus = false;
        a.inspector.at = r.expect("a row");
    };
    row(&mut a, Field::Range);
    assert_eq!(a.inspector.rows[a.inspector.at].value, "±12.5%");
    exact(&mut a, |a| {
        row(a, Field::Range);
        key(a, "T")?;
        a.type_text("30")?;
        key(a, "Enter")
    })?;
    let wide = spreads(&a, FIRST, &VOLUME);
    assert_eq!((wide[0], wide[2]), (0.3, 0.3));
    let old = numbers(&a, &VOLUME);
    exact(&mut a, |a| {
        row(a, Field::Range);
        key(a, "Shift+Enter")
    })?;
    assert_eq!(spreads(&a, FIRST, &VOLUME)[0], 0.25);
    exact(&mut a, |a| {
        row(a, Field::Dice);
        key(a, "Enter")
    })?;
    let new = numbers(&a, &VOLUME);
    assert!(new[0] != old[0] && new[2] != old[2] && new[1] == old[1]);
    row(&mut a, Field::Range);
    assert!(a.range_edit(Field::Range, Err(("much", false))).is_err());
    assert!(a.range_edit(Field::Range, Err(("101", false))).is_err());
    Ok(())
}

#[test]
fn a_stepped_setting_takes_steps_and_the_tempo_none() -> Result<()> {
    let mut a = open()?;
    let mute = Param::Mute;
    a.strand_show(FIRST, mute.clone())?;
    set(&mut a, FIRST, &mute, &[(0, 0., Shape::Hold), (BAR_LEN, 1., Shape::Hold)]);
    a.strand_give(Place::new(FIRST, mute.clone()));
    a.arrange.strands.drop_marks();
    a.arrange.strands.put(FIRST, &mute, vec![0]);
    exact(&mut a, |a| key(a, "Y"))?;
    assert_eq!(spreads(&a, FIRST, &mute), [1., 0.]);
    a.strand_show(Owner::PROJECT, Param::Tempo)?;
    see(&mut a);
    a.arrange.strands.put(Owner::PROJECT, &Param::Tempo, vec![0]);
    let n = steps(&a);
    for k in [Key::Range(1), Key::Dice, Key::NoRange] {
        assert_eq!(a.strand_refusal(k), Some(super::super::super::dice::TEMPO));
        assert!(a.strand_key(k).is_err());
    }
    assert_eq!(steps(&a), n);
    Ok(())
}

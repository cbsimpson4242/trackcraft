// SPDX-License-Identifier: GPL-3.0-or-later
//! Random ranges of the points of notes, and what can be typed for a range.
use super::{super::shell_tests::*, *};
use crate::{
    session::sequence::Note,
    studio::{
        commands,
        control::net::host::allowed,
        roll::{feel::Way, Key, Part},
    },
};

#[test]
fn a_range_reads_as_people_write_it() -> Result<()> {
    for (text, want) in [("10", 0.1), (" ±12.5 % ", 0.125), ("none", 0.), ("0", 0.), ("100%", 1.)] {
        assert_eq!(share(text)?, want, "{text}");
        assert_eq!(share(&show(want))?, want);
    }
    for bad in ["", "wide", "-5", "101", "nan"] {
        assert!(share(bad).is_err(), "{bad}");
    }
    assert_eq!(typed_note(Lane::Pitch, "25 ct")?, 25);
    assert_eq!(typed_note(Lane::Pan, "2.5")?, 25);
    assert_eq!(show_note(Lane::Pan, 25), "±2.5%");
    assert!(typed_note(Lane::Pan, "250").is_err());
    Ok(())
}

fn app() -> Result<Studio> {
    let note = |tick, key| Note {
        tick,
        key,
        len: 960,
        velocity: 100,
        expression: Default::default(),
        ops: Default::default(),
    };
    let mut seq = session::Sequence::new(120, 1);
    seq.notes = vec![note(0, 60), note(960, 64)];
    let voice = session::Voice::Saw;
    let track = session::sequence_track("Keys".into(), seq, voice, 0, &[])?;
    let s = Session {
        tracks: vec![track],
        ..Session::default()
    };
    let mut a = Studio::from_session(s, "Notes".into());
    a.action(Action::Tab(Tab::Notes))?;
    see(&mut a);
    a.roll_command(Key::All)?;
    a.roll_command(Key::Feel(Way::Lane(1)))?;
    a.undo.clear();
    see(&mut a);
    Ok(a)
}
fn curves(a: &Studio) -> Vec<Vec<(u16, i16, i16)>> {
    let one = |n: &Note| {
        let line = n.expression.curves.line(Lane::Pitch);
        line.map_or(vec![], |l| {
            let all = l.points().iter().enumerate();
            all.map(|(i, p)| (p.0, p.1, l.spread(i))).collect()
        })
    };
    let seq = a.now.session.tracks[0].lane.sequence.as_ref();
    seq.expect("notes").notes.iter().map(one).collect()
}

#[test]
fn points_of_notes_have_ranges_by_name_by_pointer_and_typed() -> Result<()> {
    let mut a = app()?;
    let run = |a: &mut Studio, id: &str| a.perform(commands::index(id));
    let one = |a: &mut Studio, f: &mut dyn FnMut(&mut Studio) -> Result<()>| -> Result<()> {
        see(a);
        let (before, n) = (curves(a), a.undo.len());
        f(a)?;
        let after = curves(a);
        assert!(before != after && a.undo.len() == n + 1, "{} {}", a.undo.len(), a.status);
        a.action(Undo)?;
        assert_eq!(curves(a), before);
        a.action(Redo)?;
        assert_eq!(curves(a), after);
        see(a);
        Ok(())
    };
    // A point in the middle of both notes, then its range.
    a.roll_command(Key::Feel(Way::Add))?;
    assert!(run(&mut a, "notes.range-dice").is_err());
    one(&mut a, &mut |a| run(a, "notes.range-wider"))?;
    one(&mut a, &mut |a| run(a, "notes.range-wider"))?;
    let all = curves(&a);
    assert!(all.iter().all(|c| c.len() == 1 && c[0].2 == 20), "{all:?}");
    one(&mut a, &mut |a| run(a, "notes.range-narrower"))?;
    assert_eq!(curves(&a)[0][0].2, 10);
    let dice = |a: &Studio| {
        let seq = a.now.session.tracks[0].lane.sequence.as_ref();
        seq.expect("notes").notes[0].expression.curves.dice(Lane::Pitch)
    };
    let (old, n) = (dice(&a), a.undo.len());
    run(&mut a, "notes.range-dice")?;
    assert!(dice(&a) != old && a.undo.len() == n + 1);
    a.action(Undo)?;
    assert_eq!(dice(&a), old);
    a.action(Redo)?;
    // Typed in the inspector for both.
    let row = |a: &mut Studio, f: Field| {
        see(a);
        a.inspector.focus = true;
        a.arrange.focus = false;
        let r = a.inspector.rows.iter().position(|r| r.field == f);
        a.inspector.at = r.expect("a row");
    };
    let picks = a.midi.roll.feel_picked();
    assert_eq!(picks.map(|p| p.len()), Some(2), "undo keeps what is chosen");
    row(&mut a, Field::Range);
    assert_eq!(a.inspector.rows[a.inspector.at].value, "±10 ct");
    one(&mut a, &mut |a| {
        row(a, Field::Range);
        key(a, "T")?;
        a.type_text("50 ct")?;
        key(a, "Enter")
    })?;
    assert!(curves(&a).iter().all(|c| c[0].2 == 50));
    a.inspector.focus = false;
    // The ends of a range are handles, and a point takes its range along.
    let hit = find(&a, Action::Roll(Part::Feel));
    let area = roll::Area { x: hit.x, y: hit.y, w: hit.w, h: hit.h };
    let grid = find(&a, Action::Roll(Part::Grid));
    let grid = roll::Area { x: grid.x, y: grid.y, w: grid.w, h: grid.h };
    let place = |a: &Studio, up: i16| {
        let r = &a.midi.roll;
        let p = r.feel_curve(0)[0];
        (r.frame(grid).x(r.feel_tick(0, p.0)), r.feel_y(&area, p.1 + up))
    };
    one(&mut a, &mut |a| {
        let (from, to) = (place(a, 50), place(a, 90));
        drag(a, from, to)
    })?;
    let wide = curves(&a)[0][0].2;
    assert!((80..=100).contains(&wide), "{wide}");
    a.midi.roll.feel.forget();
    let old = curves(&a);
    one(&mut a, &mut |a| {
        let from = place(a, 0);
        drag(a, from, (from.0 + 30., from.1))
    })?;
    let new = curves(&a);
    assert!(new[0][0].0 > old[0][0].0 && new[0][0].2 == wide, "{new:?}");
    one(&mut a, &mut |a| {
        a.modifiers(false, true, true);
        let from = place(a, 0);
        drag(a, from, (from.0, from.1 - 10.))?;
        a.modifiers(false, false, false);
        Ok(())
    })?;
    assert!(curves(&a)[0][0].2 > wide);
    one(&mut a, &mut |a| run(a, "notes.range-none"))?;
    assert_eq!(curves(&a)[0][0].2, 0);
    for id in ["wider", "narrower", "none", "dice"] {
        assert!(allowed(&format!("notes.range-{id}")), "{id}");
        assert!(id == "none" || allowed(&format!("automation.range-{id}")), "{id}");
    }
    Ok(())
}

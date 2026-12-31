// SPDX-License-Identifier: GPL-3.0-or-later
//! Notes that are scattered over the piano roll.
use super::*;
use crate::{
    session::key::Key as Scale,
    studio::{
        commands,
        shell_tests::{drag, key, steps},
        tools::{
            tests::{in_roll, once},
            Editor, Tool as Hand,
        },
        Action, Studio,
    },
};

type Seen = Vec<(u32, u8, u8)>;
fn ready() -> Result<Studio> {
    let mut a = in_roll()?;
    a.tool_pick(Editor::Notes, Hand::Spray)?;
    let s = &mut a.midi.roll.tools.spray;
    (s.density, s.scatter, s.spread) = (4, 50, 7);
    Ok(a)
}
fn seen(a: &Studio) -> Seen {
    let all = a.midi.roll.notes().iter();
    let mut all: Vec<_> = all.map(|n| (n.tick, n.key, n.velocity)).collect();
    all.sort_unstable();
    all
}
fn stroke(a: &mut Studio, from: (f64, u8), to: (f64, u8)) -> Result<()> {
    let f = a.midi.roll.frame(a.roll_grid());
    let at = |p: (f64, u8)| (f.x(p.0), f.y(p.1.into()) + f.row / 2.);
    let (p, q) = (at(from), at(to));
    drag(a, p, q)
}
const WAY: [(f64, u8); 2] = [(20., 63), (1880., 66)];

#[test]
fn a_stroke_is_one_step_and_the_same_every_time() -> Result<()> {
    let mut a = ready()?;
    let old = seen(&a);
    // `once` compares the bytes after undo and redo.
    once(&mut a, "a stroke", |a| stroke(a, WAY[0], WAY[1]))?;
    let first = seen(&a);
    assert!(first.len() >= old.len() + 12, "{first:?}");
    a.action(Action::Undo)?;
    a.tick()?;
    assert_eq!(seen(&a), old);
    a.action(Action::Redo)?;
    a.tick()?;
    assert_eq!(seen(&a), first);
    a.action(Action::Undo)?;
    a.tick()?;
    stroke(&mut a, WAY[0], WAY[1])?;
    assert_eq!(seen(&a), first, "the same again");
    a.action(Action::Undo)?;
    a.tick()?;
    a.midi.roll.tools.spray.seed = 2;
    stroke(&mut a, WAY[0], WAY[1])?;
    assert_ne!(seen(&a), first, "another seed");
    Ok(())
}

#[test]
fn notes_stay_in_the_key_and_the_velocities_in_their_range() -> Result<()> {
    for scale in [Some(Scale::new(1, 0)), Some(Scale::new(9, 1)), None] {
        let mut a = ready()?;
        a.now.session.tonal.set(0, scale);
        a.midi.roll.unload();
        a.tick()?;
        let old = seen(&a);
        let s = &mut a.midi.roll.tools.spray;
        // Whichever of the two is lower is the lower end.
        (s.low, s.high) = (90, 50);
        stroke(&mut a, WAY[0], WAY[1])?;
        let new: Seen = seen(&a).into_iter().filter(|n| !old.contains(n)).collect();
        assert!(new.len() > 10);
        assert!(new.iter().all(|n| (50..=90).contains(&n.2)), "{new:?}");
        assert!(new.iter().any(|n| n.2 != new[0].2));
        let key = scale.unwrap_or(Scale::new(0, 0));
        let inside = new.iter().all(|n| key.has(n.1.into()));
        assert_eq!(inside, scale.is_some(), "{scale:?} {new:?}");
        // Seven steps of the key at the most, from the way of the pointer.
        assert!(new.iter().all(|n| (48..=81).contains(&n.1)), "{new:?}");
    }
    Ok(())
}

#[test]
fn settings_say_how_many_and_how_far() -> Result<()> {
    let count = |density: u8| -> Result<usize> {
        let mut a = ready()?;
        a.midi.roll.tools.spray = Spray {
            density,
            spread: 0,
            ..Spray::default()
        };
        let old = seen(&a).len();
        stroke(&mut a, (1., 66), (1900., 66))?;
        let new: Seen = seen(&a).into_iter().filter(|n| n.1 == 66).collect();
        let gap = PPQ / u32::from(density);
        assert!(new.iter().all(|n| n.0 % gap == 0), "on the grid: {new:?}");
        Ok(seen(&a).len() - old)
    };
    assert_eq!((count(1)?, count(4)?), (4, 16));
    // The dice are even ones.
    let s = Spray {
        scatter: 100,
        spread: 3,
        low: 1,
        high: 127,
        ..Spray::default()
    };
    let all: Vec<Dab> = (0..4_000).map(|k| s.dab(7, k)).collect();
    assert!(all.iter().all(|d| d.late.abs() <= 0.5 && d.up.abs() <= 3 && d.velocity > 0));
    let mean = all.iter().map(|d| d.late).sum::<f64>() / 4_000.;
    assert!(mean.abs() < 0.02, "{mean}");
    for up in -3..=3 {
        let n = all.iter().filter(|d| d.up == up).count();
        assert!((450..700).contains(&n), "{up}: {n}");
    }
    Ok(())
}

#[test]
fn keys_spray_a_bar_and_change_every_setting() -> Result<()> {
    let mut a = ready()?;
    a.midi.roll.cursor = (0, 70);
    once(&mut a, "a bar", |a| key(a, "9"))?;
    assert!(seen(&a).len() > 14);
    let r = commands::registry();
    let count = steps(&a);
    for id in ["density", "time", "pitch", "low", "high", "seed"] {
        for back in ["", ".lower"] {
            let before = a.midi.roll.tools.spray;
            let i = r.find(&format!("tools.spray-{id}{back}"));
            a.perform(i.context(id)?)?;
            assert_ne!(a.midi.roll.tools.spray, before, "{id}{back}");
        }
    }
    assert_eq!(steps(&a), count, "settings are no steps");
    Ok(())
}

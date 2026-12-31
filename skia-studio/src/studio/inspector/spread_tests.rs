// SPDX-License-Identifier: GPL-3.0-or-later
//! Histograms of a selection, as they are used: with keys, with the pointer,
//! by typing, and for more notes than anybody selects.
use super::super::super::shell_tests::*;
use super::{Dial, Of, Value, *};
use crate::session::{
    edits::Cut, expression::Lane, notefx::Operators, sequence::Expression, stretch::Progress,
    takes::Place, Note,
};
use inspector::Part;
use std::time::Duration;

fn notes(a: &Studio) -> Vec<Note> {
    a.midi.roll.notes().to_vec()
}
/// Four notes on the beats of a clip, all of them selected, whose values are
/// far enough from each other to tell them apart.
fn roll() -> Result<Studio> {
    let mut a = Studio::new(None)?;
    a.action(Action::Tab(Tab::Notes))?;
    see(&mut a);
    a.roll_key(roll::Key::All, false)?;
    let note = |i: u32| Note {
        tick: i * 480 + i * 10,
        key: 60 + i as u8,
        len: 100 + i * 100,
        velocity: 60 + i as u8 * 10,
        expression: Expression {
            pan: i as i8 * 20 - 30,
            timbre: i as i8 * 10,
            touch: 20 + i as i8 * 20,
            lift: (i > 0).then_some(40 + i as u8 * 8),
            ..Default::default()
        },
        ops: Operators {
            chance: 100 - i as u8 * 20,
            ..Default::default()
        },
    };
    let edit = roll::Edit {
        notes: (0..4).map(note).collect(),
        picked: vec![true; 4],
        bars: a.midi.roll.ticks() / session::BAR,
        cursor: a.midi.roll.cursor,
        label: "Four notes".into(),
    };
    a.roll_apply(edit)?;
    a.midi.roll.grid = 240;
    see(&mut a);
    assert_eq!((notes(&a).len(), a.midi.roll.count()), (4, 4));
    Ok(a)
}
/// Whether the tracks hold the same clips with the same values.
fn alike(a: &Session, b: &Session) -> bool {
    a.tracks.len() == b.tracks.len()
        && a.tracks
            .iter()
            .zip(&b.tracks)
            .all(|(a, b)| a.lane == b.lane)
}
fn go(a: &mut Studio, of: Of, v: Value) {
    see(a);
    (a.inspector.focus, a.arrange.focus) = (true, false);
    let here = |r: &inspector::Row| r.field == Field::Spread(of, v);
    a.inspector.at = a.inspector.rows.iter().position(here).unwrap();
    see(a);
}
fn put(a: &mut Studio, of: Of, v: Value, text: &str) -> Result<()> {
    go(a, of, v);
    key(a, "Enter")?;
    a.type_text(text)?;
    key(a, "Enter")?;
    see(a);
    Ok(())
}
/// The values that an editor shows now, whether they are kept or not.
fn shown(a: &Studio, v: Value) -> Vec<f64> {
    let r = &a.midi.roll;
    let all: Vec<Note> = (0..r.notes().len()).map(|i| r.shown(i)).collect();
    let one = |n: &Note| match v {
        Value::Velocity => n.velocity.into(),
        Value::Release => n.expression.lift.unwrap_or(64).into(),
        Value::Pan => n.expression.pan.into(),
        Value::Timbre => n.expression.timbre.into(),
        Value::Pressure => n.expression.touch.into(),
        Value::Chance => n.ops.chance.into(),
        Value::Length => n.len.into(),
        _ => n.tick.into(),
    };
    all.iter().map(one).collect()
}

#[test]
fn every_value_of_notes_takes_a_centre_a_spread_and_a_chaos() -> Result<()> {
    // Old values, then with the centre a step up, with half the spread, and
    // with none.
    #[allow(clippy::type_complexity)]
    #[rustfmt::skip]
    let all: [(Value, [f64; 4], [f64; 4], [f64; 4], f64); 8] = [
        (Value::Velocity, [60., 70., 80., 90.], [61., 71., 81., 91.], [68., 73., 78., 83.], 75.),
        (Value::Release, [64., 48., 56., 64.], [65., 49., 57., 65.], [61., 53., 57., 61.], 58.),
        (Value::Pan, [-30., -10., 10., 30.], [-29., -9., 11., 31.], [-15., -5., 5., 15.], 0.),
        (Value::Timbre, [0., 10., 20., 30.], [1., 11., 21., 31.], [8., 13., 18., 23.], 15.),
        (Value::Pressure, [20., 40., 60., 80.], [21., 41., 61., 81.], [35., 45., 55., 65.], 50.),
        (Value::Chance, [100., 80., 60., 40.], [100., 81., 61., 41.], [85., 75., 65., 55.], 70.),
        (Value::Length, [100., 200., 300., 400.], [105., 205., 305., 405.], [175., 225., 275., 325.], 250.),
        (Value::Offset, [0., 490., 980., 1470.], [1., 491., 981., 1471.], [8., 493., 978., 1463.], -1.),
    ];
    for (v, old, moved, half, even) in all {
        let mut a = roll()?;
        let before = notes(&a);
        assert_eq!(shown(&a, v), old, "{v:?}");
        let n = steps(&a);
        go(&mut a, Of::Notes, v);
        key(&mut a, "Right")?;
        assert_eq!(shown(&a, v), moved, "{v:?} moved");
        // Shown, and not kept yet.
        assert_eq!((notes(&a), steps(&a)), (before.clone(), n));
        keys(&mut a, "Left")?;
        assert_eq!(shown(&a, v), old, "{v:?} back");
        for _ in 0..10 {
            key(&mut a, "Shift+Left")?;
        }
        assert_eq!(shown(&a, v), half, "{v:?} closer");
        // Going on to the next row keeps it, as one step.
        key(&mut a, "Down")?;
        assert_eq!((shown(&a, v), steps(&a)), (half.to_vec(), n + 1));
        a.action(Undo)?;
        see(&mut a);
        assert_eq!(notes(&a), before, "{v:?} undone");
        if even >= 0. {
            put(&mut a, Of::Notes, v, ", 0%")?;
            assert_eq!(shown(&a, v), [even; 4], "{v:?} even");
            assert_eq!(steps(&a), n + 1);
            a.action(Undo)?;
            see(&mut a);
        }
        // Chaos goes by the seed, and Esc gives it up.
        go(&mut a, Of::Notes, v);
        keys(
            &mut a,
            "Ctrl+Right Ctrl+Right Ctrl+Right Ctrl+Right Ctrl+Right Ctrl+Right",
        )?;
        let shaken = shown(&a, v);
        assert_ne!(shaken, old, "{v:?} shaken");
        let most = 6. * v.step() + 0.5;
        assert!(
            shaken.iter().zip(&old).all(|(a, b)| (a - b).abs() <= most),
            "{v:?}"
        );
        key(&mut a, "N")?;
        assert_ne!(shown(&a, v), shaken, "{v:?} by another seed");
        a.spread_reseed(-1)?;
        assert_eq!(shown(&a, v), shaken, "{v:?} by the same seed");
        key(&mut a, "Esc")?;
        assert_eq!((notes(&a), shown(&a, v)), (before, old.to_vec()));
        assert_eq!(steps(&a), n);
        // Once more, and it leaves the inspector.
        key(&mut a, "Esc")?;
        assert!(!a.inspector.focus);
    }
    Ok(())
}

#[test]
fn gain_and_drawn_curves_keep_their_shape() -> Result<()> {
    let mut a = roll()?;
    let gain = |a: &Studio, i: usize, t: f64| notes(a)[i].expression.at(Lane::Gain, t);
    put(&mut a, Of::Notes, Value::Gain, "-6.0206")?;
    for i in 0..4 {
        assert_eq!((gain(&a, i, 0.), gain(&a, i, 1.)), (500., 500.));
    }
    assert_eq!(a.inspector.spread.reach(Of::Notes, Value::Gain), "-6.0 dB");
    // One of them swells. Its loudest point counts, and the shape stays.
    let mut all = notes(&a);
    all[1]
        .expression
        .draw(Lane::Gain, vec![(0, 250), (32768, 1000), (65535, 500)]);
    all[2]
        .expression
        .draw(Lane::Pan, vec![(0, -200), (65535, 600)]);
    all[3]
        .expression
        .draw(Lane::Pressure, vec![(0, 0), (30000, 400), (65535, 100)]);
    let edit = roll::Edit {
        notes: all,
        picked: vec![true; 4],
        bars: a.midi.roll.ticks() / session::BAR,
        cursor: a.midi.roll.cursor,
        label: "Curves".into(),
    };
    a.roll_apply(edit)?;
    go(&mut a, Of::Notes, Value::Gain);
    // The lane shows what comes out while nothing is kept yet.
    a.midi.roll.feel.lane = Some(Lane::Gain);
    let curves = notes(&a)[1].expression.curves;
    for _ in 0..12 {
        key(&mut a, "Left")?;
    }
    assert_eq!(
        a.midi.roll.feel_curve(1),
        [(0, 125), (32768, 501), (65535, 251)]
    );
    assert_eq!(notes(&a)[1].expression.curves, curves);
    key(&mut a, "Tab")?;
    assert_eq!(
        notes(&a)[1].expression.points(Lane::Gain),
        [(0, 125), (32768, 501), (65535, 251)]
    );
    // A pan with a curve moves as a whole, pressure is scaled.
    put(&mut a, Of::Notes, Value::Pan, "10 R, 0")?;
    assert_eq!(
        notes(&a)[2].expression.points(Lane::Pan),
        [(0, 100), (65535, 900)]
    );
    assert_eq!(notes(&a)[0].expression.pan, 10);
    put(&mut a, Of::Notes, Value::Pressure, "80, 0")?;
    assert_eq!(
        notes(&a)[3].expression.points(Lane::Pressure),
        [(0, 0), (30000, 800), (65535, 200)]
    );
    assert_eq!(notes(&a)[0].expression.touch, 80);
    Ok(())
}

#[test]
fn limits_keep_the_order_and_no_note_is_lost() -> Result<()> {
    let mut a = roll()?;
    put(&mut a, Of::Notes, Value::Velocity, "115")?;
    // The two above the centre share what room is left.
    assert_eq!(shown(&a, Value::Velocity), [100., 110., 119., 127.]);
    a.action(Undo)?;
    // The centre itself stops at the limit, and those below keep their
    // distances from it.
    put(&mut a, Of::Notes, Value::Velocity, "500")?;
    assert_eq!(shown(&a, Value::Velocity), [112., 122., 127., 127.]);
    a.action(Undo)?;
    // No note ends behind its clip, and none begins before it.
    let end = a.midi.roll.ticks();
    put(&mut a, Of::Notes, Value::Length, "100000")?;
    assert_eq!(end, 1920);
    // The first is 150 shorter than the centre, the others fill their room.
    assert_eq!(shown(&a, Value::Length), [1770., 1430., 940., 450.]);
    a.action(Undo)?;
    // The grid is a sixteenth again after an undo, and nothing begins farther
    // from its line than half of that.
    put(&mut a, Of::Notes, Value::Offset, "-100")?;
    assert_eq!(shown(&a, Value::Offset), [0., 420., 905., 1395.]);
    // Two notes of one key that belong to one line stay two.
    let mut all = notes(&a);
    (all[0].tick, all[0].key) = (230, 60);
    (all[1].tick, all[1].key) = (250, 60);
    all.sort();
    let edit = roll::Edit {
        notes: all,
        picked: vec![true; 4],
        bars: end / session::BAR,
        cursor: a.midi.roll.cursor,
        label: "Close".into(),
    };
    a.roll_apply(edit)?;
    put(&mut a, Of::Notes, Value::Offset, "0, 0")?;
    assert_eq!(shown(&a, Value::Offset), [240., 250., 960., 1440.]);
    Ok(())
}

#[test]
fn the_pointer_turns_the_controls_and_comes_back_to_the_same_values() -> Result<()> {
    let mut a = roll()?;
    go(&mut a, Of::Notes, Value::Velocity);
    let (before, n, k) = (notes(&a), steps(&a), a.inspector.at);
    let at = |a: &Studio, dial: Dial| middle(find(a, Action::Inspect(Part::Dial(k, dial))));
    let (x, y) = at(&a, Dial::Centre);
    a.press(x, y)?;
    a.motion(x + 30., y);
    assert_eq!(shown(&a, Value::Velocity), [70., 80., 90., 100.]);
    see(&mut a);
    // The panel says so while the notes are what they were.
    assert_eq!(
        a.inspector
            .spread
            .says(Of::Notes, Value::Velocity, Dial::Centre),
        "85"
    );
    assert_eq!(a.inspector.rows[k].value, "70 to 100");
    assert!(a
        .inspector
        .spread
        .trial(Of::Notes, Value::Velocity)
        .is_some());
    assert_eq!(notes(&a), before);
    a.motion(x, y);
    a.release()?;
    assert_eq!((notes(&a), steps(&a)), (before.clone(), n));
    // Down and to the left is less, and one drag is one step.
    let (x, y) = at(&a, Dial::Width);
    drag(&mut a, (x, y), (x - 15., y + 15.))?;
    assert_eq!(
        (shown(&a, Value::Velocity), steps(&a)),
        (vec![68., 73., 78., 83.], n + 1)
    );
    a.action(Undo)?;
    see(&mut a);
    // Esc in the middle of a drag gives it up, and letting go changes nothing.
    let (x, y) = at(&a, Dial::Chaos);
    a.press(x, y)?;
    a.motion(x + 90., y);
    assert_ne!(shown(&a, Value::Velocity), [60., 70., 80., 90.]);
    key(&mut a, "Esc")?;
    a.motion(x + 120., y);
    a.release()?;
    assert_eq!((notes(&a), steps(&a)), (before.clone(), n));
    // A right click is a step down, and a double click types one number.
    let (x, y) = at(&a, Dial::Centre);
    a.secondary(x, y)?;
    assert_eq!(shown(&a, Value::Velocity), [59., 69., 79., 89.]);
    see(&mut a);
    a.wave_clicks(2);
    a.press(x, y)?;
    a.release()?;
    a.wave_clicks(1);
    assert!(a.entering());
    a.type_text("64")?;
    key(&mut a, "Enter")?;
    assert_eq!(
        (shown(&a, Value::Velocity), steps(&a)),
        (vec![49., 59., 69., 79.], n + 2)
    );
    Ok(())
}

#[test]
fn shift_turns_a_histogram_in_small_steps() -> Result<()> {
    let mut a = roll()?;
    go(&mut a, Of::Notes, Value::Velocity);
    let k = a.inspector.at;
    let mut ways = vec![];
    for held in ["", "Shift"] {
        see(&mut a);
        let dial = Action::Inspect(Part::Dial(k, Dial::Centre));
        let (x, y) = middle(find(&a, dial));
        hold(&mut a, held);
        a.press(x, y)?;
        a.motion(x + 30., y);
        ways.push(shown(&a, Value::Velocity)[0] - 60.);
        a.motion(x, y);
        a.release()?;
        hold(&mut a, "");
    }
    assert!(ways[0] == 10. && ways[1] > 0. && ways[1] <= 2., "{ways:?}");
    Ok(())
}

/// A note at the centre is not changed by a spread. It stays selected with the
/// others when that is undone and done again, so the next turn has all of them.
#[test]
fn undo_leaves_the_whole_selection() -> Result<()> {
    let mut a = roll()?;
    let mut all = a.midi.roll.notes().to_vec();
    (all[1].velocity, all[2].velocity) = (75, 75);
    let edit = roll::Edit {
        picked: vec![true; all.len()],
        notes: all,
        bars: 1,
        cursor: a.midi.roll.cursor,
        label: "One in the middle".into(),
    };
    a.roll_apply(edit)?;
    a.midi.roll.grid = 240;
    see(&mut a);
    let before = shown(&a, Value::Velocity);
    assert_eq!(before, [60., 75., 75., 90.]);
    put(&mut a, Of::Notes, Value::Velocity, "75, 20%, 0")?;
    assert_eq!(shown(&a, Value::Velocity), [72., 75., 75., 78.]);
    for step in [Undo, Redo, Undo] {
        a.action(step)?;
        see(&mut a);
        assert_eq!(a.midi.roll.count(), 4);
    }
    assert_eq!(shown(&a, Value::Velocity), before);
    Ok(())
}

/// The note beside the pointer goes while a control is turned, as it would lie
/// over the bars.
#[test]
fn no_hint_lies_over_a_histogram_that_is_turned() -> Result<()> {
    let mut a = roll()?;
    a.desk.help.live = true;
    go(&mut a, Of::Notes, Value::Velocity);
    let dial = Action::Inspect(Part::Dial(a.inspector.at, Dial::Width));
    let (x, y) = middle(find(&a, dial));
    let hint = |a: &mut Studio, x: f32| -> Result<Option<Action>> {
        a.motion(x, y);
        a.tick()?;
        a.hint_wait_over();
        a.tick()?;
        Ok(a.desk.help.hint.shown)
    };
    assert_eq!(hint(&mut a, x)?, Some(dial));
    a.press(x, y)?;
    assert_eq!(hint(&mut a, x + 30.)?, None);
    a.release()?;
    assert_eq!(hint(&mut a, x)?, Some(dial));
    Ok(())
}

#[test]
fn anything_else_keeps_an_open_change_first() -> Result<()> {
    let mut a = roll()?;
    let n = steps(&a);
    go(&mut a, Of::Notes, Value::Velocity);
    keys(&mut a, "Right Right")?;
    assert!(a.holding() && steps(&a) == n);
    // Undo takes back what it has just kept.
    key(&mut a, "Ctrl+Z")?;
    see(&mut a);
    assert_eq!(
        (shown(&a, Value::Velocity), steps(&a)),
        (vec![60., 70., 80., 90.], n)
    );
    assert!(!a.holding());
    key(&mut a, "Ctrl+Y")?;
    see(&mut a);
    assert_eq!(shown(&a, Value::Velocity), [62., 72., 82., 92.]);
    // A click somewhere else keeps it too.
    go(&mut a, Of::Notes, Value::Velocity);
    keys(&mut a, "Right")?;
    click(&mut a, Action::Inspect(Part::Panel))?;
    assert_eq!((shown(&a, Value::Velocity)[0], steps(&a)), (63., n + 2));
    // A field that is closed again leaves the change open, and a number typed
    // into it counts from the values that it began with.
    go(&mut a, Of::Notes, Value::Velocity);
    keys(&mut a, "Right Enter")?;
    assert!(a.entering() && a.holding());
    key(&mut a, "Esc")?;
    assert!(a.holding() && steps(&a) == n + 2);
    key(&mut a, "Enter")?;
    a.type_text("78, 0%")?;
    key(&mut a, "Enter")?;
    assert_eq!(
        (shown(&a, Value::Velocity), steps(&a)),
        (vec![78.; 4], n + 3)
    );
    // Nonsense is refused and stays for another try.
    see(&mut a);
    key(&mut a, "Enter")?;
    a.type_text("loud")?;
    assert!(key(&mut a, "Enter").is_err() && a.entering());
    key(&mut a, "Esc")?;
    assert_eq!(steps(&a), n + 3);
    Ok(())
}

#[test]
fn commands_reach_the_values_by_name_without_the_panel() -> Result<()> {
    let mut a = roll()?;
    let n = steps(&a);
    let run = |a: &mut Studio, id: &str, text: &str| -> Result<()> {
        a.perform(commands::index(id))?;
        a.type_text(text)?;
        key(a, "Enter")?;
        see(a);
        Ok(())
    };
    // The first value unless another is named.
    run(&mut a, "values.centre", "80")?;
    assert_eq!(shown(&a, Value::Velocity), [65., 75., 85., 95.]);
    run(&mut a, "values.centre", "pan 20")?;
    assert_eq!(shown(&a, Value::Pan), [-10., 10., 30., 50.]);
    run(&mut a, "values.spread", "release velocity 0")?;
    assert_eq!(shown(&a, Value::Release), [58.; 4]);
    run(&mut a, "values.chaos", "length 50")?;
    let long = shown(&a, Value::Length);
    assert!(long
        .iter()
        .zip([100., 200., 300., 400.])
        .all(|(a, b)| (a - b).abs() <= 50.));
    assert_ne!(long, [100., 200., 300., 400.]);
    assert_eq!(steps(&a), n + 4);
    // Hidden, or with nothing to spread, they say why.
    a.perform(commands::index("values.histograms"))?;
    see(&mut a);
    let of = |a: &Studio| {
        a.inspector
            .rows
            .iter()
            .filter(|r| matches!(r.field, Field::Spread(..)))
            .count()
    };
    assert_eq!(of(&a), 0);
    assert!(a.perform(commands::index("values.centre")).is_err());
    a.perform(commands::index("values.histograms"))?;
    see(&mut a);
    assert_eq!(of(&a), 9);
    a.roll_key(roll::Key::Escape, false)?;
    see(&mut a);
    assert_eq!(of(&a), 0);
    assert!(a.perform(commands::index("values.centre")).is_err());
    Ok(())
}

/// Let work in the background finish, and draw.
fn settle(a: &mut Studio) -> Result<()> {
    for _ in 0..30_000 {
        a.tick()?;
        if !a.wave_active() && !a.events_active() {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    see(a);
    Ok(())
}
/// Three tones on two tracks, a beat apart. The first is cut into events.
fn sounds() -> Result<Studio> {
    const BEAT: u64 = 24_000;
    let sound = |name: &str| {
        session::create(name.into(), |w| {
            for i in 0..4 * BEAT {
                let x = (i as f32 * 0.03).sin() * 0.3;
                w.write_sample(x)?;
                w.write_sample(x)?;
            }
            Ok(())
        })
    };
    let mut s = Session {
        master: 1.,
        bpm: 120.into(),
        tracks: vec![sound("One")?, sound("Two")?],
        ..Session::default()
    };
    let first = s.tracks[1].lane.clips[0].clone();
    let part = |i: u64| session::Clip {
        start: i * 2 * BEAT,
        offset: i * 2 * BEAT,
        len: BEAT,
        ..first.clone()
    };
    s.tracks[1].lane.clips = vec![part(0), part(1)];
    let cut = Op::Slice(Cut::Grid(1.), None);
    s.edit_events(0, Place::Clip(0), &[0], &cut, &Progress::default())?;
    Ok(Studio::from_session(s, "Tones".into()))
}
fn levels(a: &Studio, of: Of, v: Value) -> Vec<f64> {
    let l = &a.now.session.tracks;
    let list: Vec<&Region> = match of {
        Of::Events => l[0].lane.clips[0].events().unwrap().iter().collect(),
        _ => vec![
            &l[0].lane.clips[0],
            &l[1].lane.clips[0],
            &l[1].lane.clips[1],
        ],
    };
    let round = |x: f64| (x * 1000.).round() / 1000.;
    list.iter().map(|c| round(heard_whole(c, v))).collect()
}

#[test]
fn clips_and_events_take_them_as_well() -> Result<()> {
    for of in [Of::Clips, Of::Events] {
        let mut a = sounds()?;
        let some = match of {
            Of::Events => {
                a.action(Action::Tab(Tab::Notes))?;
                settle(&mut a)?;
                a.events.picks = vec![0, 1, 2, 3];
                4
            }
            _ => {
                a.pick_clips(vec![(0, 0), (1, 0), (1, 1)]);
                3
            }
        };
        settle(&mut a)?;
        for v in Value::SOUND {
            let n = steps(&a);
            let old = levels(&a, of, v);
            assert_eq!(old.len(), some);
            let saved = a.now.session.clone();
            // Apart by chance first, so that there is something to spread.
            let (chaos, most) = match v {
                Value::Gain => ("0, 100, 12", 12.),
                Value::Pan => ("0, 100, 50", 50.),
                Value::Pitch | Value::Formant => ("0, 100, 3", 3.),
                _ => ("60, 100, 40", 40.),
            };
            put(&mut a, of, v, chaos)?;
            settle(&mut a)?;
            let wild = levels(&a, of, v);
            assert_eq!(steps(&a), n + 1, "{of:?} {v:?} {}", a.status);
            assert_ne!(wild, old, "{v:?}");
            let base = if most == 40. { 60. } else { 0. };
            assert!(
                wild.iter().all(|x| (x - base).abs() <= most + 0.1),
                "{wild:?}"
            );
            // Equal in the middle of them.
            put(&mut a, of, v, ", 0")?;
            settle(&mut a)?;
            let even = levels(&a, of, v);
            let mean = wild.iter().sum::<f64>() / wild.len() as f64;
            assert!(
                even.iter().all(|x| (x - mean).abs() < 0.03),
                "{even:?} {mean}"
            );
            a.action(Undo)?;
            settle(&mut a)?;
            assert_eq!(levels(&a, of, v), wild);
            // A gesture that comes back leaves the project alone.
            let there = a.now.session.clone();
            go(&mut a, of, v);
            keys(&mut a, "Right Shift+Right")?;
            if !slow(v) {
                assert!(!alike(&a.now.session, &there));
            }
            keys(&mut a, "Shift+Left Left Down")?;
            settle(&mut a)?;
            assert!(alike(&a.now.session, &there) && steps(&a) == n + 1, "{v:?}");
            a.action(Undo)?;
            settle(&mut a)?;
            assert!(alike(&a.now.session, &saved.phrased()?));
        }
    }
    Ok(())
}

/// A roll with more notes than a track can hold, all of them selected.
#[test]
fn two_hundred_thousand_notes_do_not_stall_the_window() -> Result<()> {
    const N: u32 = 200_000;
    let mut a = roll()?;
    let old = notes(&a)[0];
    let all: Vec<Note> = (0..N)
        .map(|i| Note {
            tick: i * 5,
            key: 30 + (i * 7 % 60) as u8,
            velocity: 1 + (i * 31 % 127) as u8,
            ..old
        })
        .collect();
    let ticks = (N * 5 + 480).div_ceil(session::BAR) * session::BAR;
    let source = a.midi.roll.source().unwrap();
    a.midi.roll.load(source, all, ticks);
    assert_eq!(a.midi.roll.notes().len(), N as usize);
    let debug = cfg!(debug_assertions);
    let least = |f: &mut dyn FnMut()| {
        let all = (0..5).map(|_| {
            let t = crate::audio::pace::Watch::start();
            f();
            t.elapsed()
        });
        all.min().unwrap()
    };
    a.midi.roll.mods = Default::default();
    a.roll_key(roll::Key::All, false)?;
    a.midi
        .roll
        .load(source, a.midi.roll.notes().to_vec(), ticks);
    assert_eq!(a.midi.roll.count(), N as usize);
    let first = least(&mut || {
        a.inspector.spread.print = None;
        a.spread_refresh();
    });
    // Every frame after that only asks whether anything has changed.
    let again = least(&mut || a.spread_refresh());
    assert_eq!(a.inspector.spread.lines().len(), 9);
    a.spread_begin(Of::Notes, Value::Velocity)?;
    let mut i = 0.;
    let motion = least(&mut || {
        i += 1.;
        a.spread_shape(|s| (s.shift, s.width, s.chaos) = (i, 0.9, 5.))
            .unwrap();
    });
    let curved = {
        a.spread_cancel();
        a.spread_begin(Of::Notes, Value::Gain)?;
        least(&mut || {
            i += 0.1;
            a.spread_shape(|s| s.shift = -i).unwrap();
        })
    };
    a.spread_cancel();
    eprintln!(
        "{N} notes: nine histograms {first:?}, a frame {again:?}, a motion {motion:?}, of gain {curved:?}"
    );
    let most = |x: u64| Duration::from_millis(if debug { x * 20 } else { x });
    assert!(first < most(150) && again < most(5), "{first:?} {again:?}");
    assert!(
        motion < most(60) && curved < most(80),
        "{motion:?} {curved:?}"
    );
    Ok(())
}
/// As many notes as one track takes, in four clips that are shown together.
#[test]
fn a_full_track_changes_in_one_step() -> Result<()> {
    const N: u32 = 65_536;
    let mut a = Studio::new(None)?;
    a.action(Action::Tab(Tab::Notes))?;
    see(&mut a);
    a.midi_apply("Many notes", |s, i| {
        s.tracks[i].lane.clips.clear();
        // What a new project has would be too much.
        s.tracks[i].lane.sequence.as_mut().unwrap().clear_notes();
        let mut from = 0;
        for k in 0..4 {
            let note = |i: u32| Note {
                tick: i * 5,
                len: 4,
                key: 30 + (i % 60) as u8,
                velocity: 20 + ((i + k) * 31 % 90) as u8,
                expression: Expression::default(),
                ops: Operators::default(),
            };
            let ticks = (N / 4 * 5).div_ceil(session::BAR) * session::BAR;
            let map = s.sections();
            let to = session::tempo::frame(&map, f64::from((k + 1) * ticks) / session::PPQ as f64);
            s.lay_notes(i, from, to, (0..N / 4).map(note).collect())?;
            from = to;
        }
        Ok(())
    })?;
    a.roll_all_clips()?;
    a.roll_key(roll::Key::All, false)?;
    see(&mut a);
    assert_eq!(notes(&a).len(), N as usize);
    let (old, n) = (notes(&a), steps(&a));
    go(&mut a, Of::Notes, Value::Velocity);
    let t = Instant::now();
    key(&mut a, "Right")?;
    let live = t.elapsed();
    assert_eq!((steps(&a), notes(&a)[0].velocity), (n, old[0].velocity));
    let t = Instant::now();
    a.spread_finish()?;
    let kept = t.elapsed();
    eprintln!("{N} notes of a track: shown {live:?}, kept {kept:?}");
    let new = notes(&a);
    assert_eq!((new.len(), steps(&a)), (N as usize, n + 1), "{}", a.status);
    let up = old
        .iter()
        .zip(&new)
        .all(|(a, b)| b.velocity == a.velocity + 1);
    assert!(up);
    a.action(Undo)?;
    see(&mut a);
    assert_eq!(notes(&a), old);
    Ok(())
}

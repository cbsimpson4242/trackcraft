// SPDX-License-Identifier: GPL-3.0-or-later
//! The steps of a note effect where there are several windows: each of them
//! keeps its page, its chosen step and what is dragged there.
use super::*;
use crate::{
    session::notefx::{rows::Cell, Device, Kind},
    studio::rows::Part,
};

/// A project whose first tracks have these effects, and nothing else to play.
fn having(kinds: &[Kind]) -> Result<Studio> {
    let mut a = wide(4)?;
    for (i, kind) in kinds.iter().enumerate() {
        let seq = session::Sequence::new(120, 2);
        let t = session::sequence_track("Notes".into(), seq, session::Voice::Saw, 0, &[])?;
        a.now.session.tracks[i] = t;
        a.now.track = i;
        a.midi_effects_for_test([*kind])?;
    }
    a.now.track = 0;
    Ok(a)
}
fn open(a: &mut Studio, w: usize, pane: usize, track: usize) -> Result<()> {
    a.window_pane(w, pane);
    a.now.track = track;
    run(a, "rows.open")?;
    seen(a);
    assert!(a.rows_ready(), "{}", a.status);
    Ok(())
}
fn device(a: &Studio, track: usize) -> Device {
    let q = a.now.session.tracks[track].lane.sequence.as_ref();
    q.unwrap().fx.0[0].clone()
}
/// How many steps each window shows.
fn shown(a: &mut Studio) -> Vec<usize> {
    seen(a);
    let n = a.window_ids().len();
    let step = |h: &&crate::bridge::Hit| matches!(h.action, Action::Rows(Part::Cell(..)));
    (0..n)
        .map(|w| a.window_hits(w).iter().filter(step).count())
        .collect()
}

/// In a window with several panes, on the tablet and on a small screen: it is
/// drawn, is named, and takes the pointer and the keys.
#[test]
fn the_steps_are_drawn_and_used_in_every_profile() -> Result<()> {
    for profile in PROFILES {
        let mut a = having(&[Kind::Rows])?;
        a.windows_start(TWO.to_vec());
        a.windows_use(profile)?;
        side_by_side(&mut a);
        seen(&mut a);
        for w in 0..a.window_ids().len() {
            for pane in 0..a.windows.list[w].panes.len() {
                let what = format!("{profile}, window {w}, pane {pane}");
                open(&mut a, w, pane, 0).with_context(|| what.clone())?;
                let w = a.windows.focus;
                assert_eq!(shown(&mut a)[w], 8 * 16, "{what}");
                assert!(titles(&a)[w].contains("Steps"), "{what}: {:?}", titles(&a));
                // By keys, in the window that has them.
                let was = device(&a, 0).cell(1, 2).on;
                a.midi.fx.rows.row = 0;
                a.midi.fx.rows.step = 0;
                for k in ["Down", "Right", "Right", "Space"] {
                    press(&mut a, w, k)?;
                }
                assert_eq!(device(&a, 0).cell(1, 2).on, !was, "{what}");
                // And by a drag, while all windows are drawn again and again.
                let before = device(&a, 0).cell(0, 4);
                let (x, y) = spot(&mut a, w, Action::Rows(Part::Cell(0, 4)));
                let id = a.window_ids()[w];
                a.window_press(x, y)?;
                for k in 1..=4 {
                    a.window_motion(id, x, y + 5. * k as f32);
                    seen(&mut a);
                }
                assert_eq!(device(&a, 0).cell(0, 4), before, "{what}: too soon");
                a.window_release()?;
                let now = device(&a, 0).cell(0, 4);
                assert!(now.velocity < before.velocity, "{what}: {now:?}");
                a.action(Undo)?;
                assert_eq!(device(&a, 0).cell(0, 4), before, "{what}: one step");
                run(&mut a, "go.session")?;
                seen(&mut a);
            }
        }
    }
    Ok(())
}

/// Two windows on the steps of one effect. Each has its own row, step and value,
/// and what is changed in one of them is seen in both.
#[test]
fn two_windows_have_a_step_each() -> Result<()> {
    let mut a = having(&[Kind::Rows])?;
    a.windows_start(TWO.to_vec());
    seen(&mut a);
    a.window_open(3)?;
    side_by_side(&mut a);
    open(&mut a, 0, 0, 0)?;
    for k in ["Down", "Down", "Right", "Page Down"] {
        press(&mut a, 0, k)?;
    }
    let of = |a: &Studio| {
        let r = &a.midi.fx.rows;
        (r.row, r.step, r.field)
    };
    let first = of(&a);
    assert_eq!(first, (2, 1, 2));
    open(&mut a, 1, 1, 0)?;
    assert_eq!(of(&a), (0, 0, 1));
    assert_eq!(shown(&mut a)[..2], [8 * 16; 2]);
    press(&mut a, 1, "End")?;
    press(&mut a, 1, "Space")?;
    assert!(device(&a, 0).cell(0, 15).on);
    a.window_enter(a.window_ids()[0]);
    assert_eq!(of(&a), first);
    press(&mut a, 0, "Space")?;
    assert!(device(&a, 0).cell(2, 1).on);
    a.window_enter(a.window_ids()[1]);
    assert_eq!(of(&a), (0, 15, 1));
    Ok(())
}

#[test]
fn a_profile_remembers_the_steps() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("settings.json");
    let start = || -> Result<Studio> {
        let mut a = having(&[Kind::Rows])?;
        a.load_settings(Some(file.clone()));
        a.windows_start(TWO.to_vec());
        side_by_side(&mut a);
        seen(&mut a);
        Ok(a)
    };
    let mut a = start()?;
    a.windows_use("dual-edit")?;
    side_by_side(&mut a);
    seen(&mut a);
    open(&mut a, 1, 1, 0)?;
    let kept = titles(&a);
    assert!(kept[1].contains("Steps"), "{kept:?}");
    a.windows_keep();
    let mut a = start()?;
    assert_eq!(titles(&a), kept);
    assert_eq!(shown(&mut a)[1], 8 * 16);
    Ok(())
}

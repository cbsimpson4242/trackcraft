// SPDX-License-Identifier: GPL-3.0-or-later
//! Both ways to launch a clip, what letting go of it does and blocks of clips,
//! as they are used: by pointer, keys, commands, fingers and places. The engine
//! has its own tests for the frames.
use super::{
    control::{net::host::allowed, read_at},
    shell_tests::{click, find, hold, keys, look, middle, steps, SIZES},
};
use super::*;
use launch::{blocks, ways};
use session::launcher::{manner::LEAST, Release, Start};

const BAR: u64 = 96_000;
/// The mix runs so far ahead of the device, so what comes at once comes then.
const SOON: u64 = 4_608;

fn run(a: &mut Studio, id: &str) -> Result<()> {
    a.perform(commands::index(id))
}
fn rig(edit: impl Fn(&mut session::launcher::Cue)) -> Result<Rig> {
    let mut a = studio()?;
    (a.arrange.focus, a.inspector.focus) = (false, false);
    a.grid_change("Set", |s| s.edit_slot(0, 0, |c| c.set_cue(&edit)))?;
    Rig::new(a)
}
/// What plays on the first track, and since when.
fn begun(r: &Rig) -> Option<(u64, u64, bool)> {
    let e = r.app.live.heard.get(&0)?;
    e.slot.map(|_| (e.frame, e.from, e.second))
}
fn chip(a: &Studio, knob: Knob) -> String {
    let found = a.grid_chips().into_iter().find(|c| c.knob == knob);
    found.unwrap_or_else(|| panic!("no {knob:?}")).value
}

#[test]
fn alt_launches_the_second_way_by_pointer_and_key() -> Result<()> {
    for by in ["pointer", "key", "play mark"] {
        for second in [false, true] {
            let mut r = rig(|_| {})?;
            look(&mut r.app, SIZES[0]);
            r.run(10_240)?;
            let part = match by {
                "play mark" => Part::Play(0, 0),
                _ => Part::Cell(0, 0),
            };
            hold(&mut r.app, if second { "Alt" } else { "" });
            match by {
                "key" => keys(&mut r.app, if second { "Alt+Enter" } else { "Enter" })?,
                _ => click(&mut r.app, Grid(part))?,
            }
            hold(&mut r.app, "");
            r.out.settle();
            r.run(2 * BAR)?;
            let (at, from, way) = begun(&r).unwrap();
            assert_eq!((from, way), (0, second), "{by}");
            match second {
                true => assert!((10_240..=10_240 + SOON).contains(&at), "{by} {at}"),
                false => assert_eq!(at, BAR, "{by}"),
            }
            // And it is what is heard, to the frame.
            for n in (at + 200..at + BAR).step_by(997) {
                assert_eq!(r.at(n), mark(n - at), "{by} {n}");
            }
        }
    }
    Ok(())
}

#[test]
fn a_command_launches_the_second_way_slots_folders_and_scenes_alike() -> Result<()> {
    let mut r = rig(|c| c.other.start = Some(Start::Step))?;
    r.run(30_208)?;
    run(&mut r.app, "launcher.second")?;
    r.out.settle();
    r.run(40_960)?;
    let (at, from, second) = begun(&r).unwrap();
    assert!(second && at <= 30_208 + SOON && from == at, "{at} {from}");
    assert!(r.app.status.contains("second way") || r.app.live.how(0, 0).unwrap().second);
    // The whole scene, with the focus on the slot and on its head.
    for head in [false, true] {
        r.app.live.head = head;
        let asked = r.played;
        run(&mut r.app, "launcher.scene-second")?;
        r.out.settle();
        r.run(asked + 20_480)?;
        let (at, from, second) = begun(&r).unwrap();
        assert!(second && (asked..=asked + SOON).contains(&at) && from == at % BAR);
    }
    r.app.live.head = false;
    r.app.live.slot = 5;
    assert_eq!(r.app.second_refusal(), Some("This slot is empty"));
    for id in [
        "launcher.second",
        "launcher.scene-second",
        "launcher.next-block",
        "launcher.previous-block",
        "launcher.set.starts",
        "launcher.set.let-go.lower",
        "launcher.set.second-at",
        "launcher.set.all-second-let-go",
    ] {
        // As a launch and the launch point are. None touches files or gear.
        assert!(allowed(id) && allowed("launcher.launch"), "{id}");
    }
    Ok(())
}

/// Hold the slot by key, pointer and place for so many frames.
fn held(r: &mut Rig, by: &str, frames: u64) -> Result<u64> {
    let asked = r.played;
    match by {
        "key" => r.key(Key::Enter(false))?,
        "pointer" => {
            look(&mut r.app, SIZES[0]);
            let (x, y) = middle(find(&r.app, Grid(Part::Cell(0, 0))));
            r.app.press(x, y)?;
        }
        _ => r.app.pad_press(0, 0, true),
    }
    r.out.settle();
    r.run(asked + frames)?;
    match by {
        "key" => r.app.grid_key_up()?,
        "pointer" => r.app.release()?,
        _ => r.app.pad_press(0, 0, false),
    }
    r.out.settle();
    Ok(asked)
}

#[test]
fn letting_go_counts_for_pointer_key_and_pad_however_short_it_is() -> Result<()> {
    for by in ["pointer", "key", "pad"] {
        for (release, frames) in [
            (Release::Stop, 512),
            (Release::Stop, 20_480),
            (Release::Back, 20_480),
            (Release::Nothing, 512),
        ] {
            let mut r = rig(|c| (c.release, c.quantum) = (Some(release), Some(Quantum::Off)))?;
            r.run(10_240)?;
            let asked = held(&mut r, by, frames)?;
            r.run(asked + 60_416)?;
            let what = format!("{by} {release:?} {frames}");
            let all: Vec<bool> = (asked..r.played).map(|n| r.at(n) != 0.).collect();
            let first = all.iter().position(|x| *x).expect("a short press launches") as u64;
            let last = all.iter().rposition(|x| *x).unwrap() as u64;
            assert!(first < SOON + 200, "{what} {first}");
            match release {
                Release::Nothing => assert_eq!(r.state(0, 0), Now::Playing, "{what}"),
                _ => {
                    let least = LEAST.max(frames);
                    assert!((least - 600..least + 1_600).contains(&(last - first)), "{what}: {last}");
                    assert_eq!(r.state(0, 0), Now::Idle, "{what}");
                    assert_eq!(r.app.live.owns(0), release == Release::Stop, "{what}");
                }
            }
        }
    }
    Ok(())
}

#[test]
fn a_release_before_the_clip_begins_is_kept_and_told() -> Result<()> {
    let mut r = rig(|c| (c.release, c.other.release) = (Some(Release::Stop), Some(Release::Back)))?;
    r.run(51_200)?;
    let asked = held(&mut r, "pad", 1_024)?;
    r.run(asked + 2_048)?;
    let how = r.app.live.how(0, 0).unwrap();
    assert_eq!((how.second, how.release, how.gone), (false, Some(Release::Stop), true));
    assert_eq!(r.state(0, 0), Now::Queued);
    let text = r.app.live.read_out(0, 0).unwrap();
    assert!(text.contains("let go, stops once it has begun"), "{text}");
    for (path, value) in [("way", "1"), ("release", "stop"), ("gone", "on")] {
        assert_eq!(read_at(&mut r.app, &format!("grid.cell.1.1.{path}")), value);
    }
    r.run(3 * BAR)?;
    // It waited for the bar, and the stop waited for the next.
    assert_eq!(r.at(BAR + 300), mark(300));
    assert_eq!(r.at(2 * BAR - 1), mark(BAR - 1));
    assert_eq!(r.at(2 * BAR + 2_000), 0.);
    assert_eq!(r.app.live.how(0, 0), None);
    assert_eq!(read_at(&mut r.app, "grid.cell.1.1.way"), "none");
    // Held the second way it says so in the grid, to places and to remote pages.
    r.app.by_way(true, |a| a.pad_press(0, 0, true));
    r.out.settle();
    r.run(r.played + 4_096)?;
    for (path, value) in [("way", "2"), ("release", "back"), ("gone", "off")] {
        assert_eq!(read_at(&mut r.app, &format!("grid.cell.1.1.{path}")), value);
        assert_eq!(read_at(&mut r.app, &format!("remote.{path}")), value);
    }
    let text = r.app.live.told_fully(0, 0).unwrap();
    assert!(text.contains("second way") && text.contains("goes back when let go"), "{text}");
    Ok(())
}

/// Nobody holds what the palette launches, and it plays on.
#[test]
fn a_command_has_no_hand_that_could_let_go() -> Result<()> {
    for id in ["launcher.launch", "launcher.second"] {
        let edit = |c: &mut session::launcher::Cue| {
            (c.release, c.other.release) = (Some(Release::Stop), Some(Release::Stop));
            c.quantum = Some(Quantum::Off);
        };
        let mut r = rig(edit)?;
        run(&mut r.app, id)?;
        r.app.key_up(Some(sdl2::keyboard::Keycode::Return))?;
        r.app.grid_key_up()?;
        r.out.settle();
        r.run(40_960)?;
        assert_eq!(r.state(0, 0), Now::Playing, "{id}");
    }
    Ok(())
}

#[test]
fn a_clip_goes_on_where_it_stopped_also_after_the_transport() -> Result<()> {
    let mut r = rig(|c| {
        c.quantum = Some(Quantum::Off);
        c.set_starts(Some(Start::Stopped));
    })?;
    r.key(Key::Enter(false))?;
    r.run(30_720)?;
    let (at, _, _) = begun(&r).unwrap();
    r.app.action(Play)?;
    assert!(r.app.play.is_none());
    let places = r.app.places();
    let (_, (pos, _)) = places[0];
    assert!((20_000..=30_720 - at).contains(&pos), "{pos}");
    // Another clip in the slot has never stopped anywhere.
    let keep = r.app.now.session.clone();
    r.app.grid_change("Cut", |s| s.edit_slot(0, 0, |c| c.offset += 480))?;
    assert!(r.app.places().is_empty());
    r.app.now.session = keep;
    assert_eq!(r.app.places(), places);
    Ok(())
}

#[test]
fn both_sets_are_turned_below_the_grid_and_in_the_inspector() -> Result<()> {
    use super::inspector::Field;
    let mut a = studio()?;
    (a.arrange.focus, a.inspector.focus) = (false, false);
    let plain = a.now.session.clone();
    let labels: Vec<_> = a.grid_chips().iter().map(|c| c.label).collect();
    let at = labels.iter().position(|l| *l == "Launch at").unwrap();
    let want = ["Launch at", "2: Launch at", "Starts", "2: Starts", "Let go", "2: Let go"];
    assert_eq!(labels[at..at + 6], want);
    let n = steps(&a);
    for (id, knob, value) in [
        ("launcher.set.starts", ways::START, "Beginning"),
        ("launcher.set.starts", ways::START, "Takes over"),
        ("launcher.set.second-starts.lower", ways::START_2, "In step"),
        ("launcher.set.let-go", ways::RELEASE, "Nothing"),
        ("launcher.set.let-go", ways::RELEASE, "Stop"),
        ("launcher.set.second-let-go.lower", ways::RELEASE_2, "Next action"),
        ("launcher.set.second-at", ways::AT_2, "Off"),
    ] {
        run(&mut a, id)?;
        assert_eq!(chip(&a, knob), value, "{id}");
    }
    assert_eq!(steps(&a), n + 7, "one step each");
    let cue = a.now.session.tracks[0].lane.slot(0).unwrap().cue().clone();
    assert_eq!((cue.legato, cue.starts()), (true, Some(Start::Legato)));
    // The inspector has the same rows with the same words.
    look(&mut a, SIZES[0]);
    let rows = &a.inspector.rows;
    for (label, value) in [
        ("2: Starts", "In step"),
        ("Let go", "Stop"),
        ("2: Let go", "Next action"),
        ("2: Launch at", "Off"),
    ] {
        let row = rows.iter().find(|r| r.label == label).unwrap_or_else(|| panic!("no {label}"));
        assert_eq!(row.value, value);
    }
    assert!(rows.iter().any(|r| matches!(r.field, Field::Follow(k) if k == ways::START)));
    for _ in 0..7 {
        a.action(Undo)?;
    }
    assert_eq!(a.now.session.tracks[0].lane, plain.tracks[0].lane);
    Ok(())
}

#[test]
fn the_project_says_what_clips_do_that_leave_it_open() -> Result<()> {
    let a = studio()?;
    let mut r = Rig::new(a)?;
    r.app.now.session.set_launch_quantum(Quantum::Bar);
    r.app.live.head = true;
    let n = steps(&r.app);
    for (id, knob, value) in [
        ("launcher.set.all-start.lower", ways::ALL_START, "In step"),
        ("launcher.set.all-let-go", ways::ALL_RELEASE, "Stop"),
        ("launcher.set.all-second-at", ways::ALL_AT_2, "1/16"),
        ("launcher.set.all-second-start", ways::ALL_START_2, "Takes over"),
        ("launcher.set.all-second-let-go.lower", ways::ALL_RELEASE_2, "Next action"),
    ] {
        run(&mut r.app, id)?;
        assert_eq!(chip(&r.app, knob), value, "{id}");
    }
    assert_eq!(steps(&r.app), n + 5);
    r.app.live.head = false;
    // The playback that runs already goes by them.
    r.run(30_208)?;
    r.app.grid_change("At once", |s| {
        s.edit_slot(0, 0, |c| c.set_cue(|c| c.quantum = Some(Quantum::Off)))
    })?;
    r.app.tick()?;
    let asked = held(&mut r, "pad", 9_216)?;
    r.run(asked + 20_480)?;
    for n in (asked + SOON + 200..asked + 9_000).step_by(97) {
        assert_eq!(r.at(n), mark(n), "in step at {n}");
    }
    assert_eq!(r.state(0, 0), Now::Idle);
    // Put back, nothing of it is in the project.
    for _ in 0..7 {
        r.app.action(Undo)?;
    }
    assert_eq!(r.app.now.session.launcher.habits(), Default::default());
    Ok(())
}

/// Every round that is recorded into a slot in step is as long as the first.
#[test]
fn a_recording_in_step_keeps_its_rounds() -> Result<()> {
    let mut a = studio()?;
    a.now.session.launcher.start = Start::Step;
    a.now.session.launcher.take_bars = 1;
    a.now.session.launcher.rounds = session::takes::rounds::Rounds::ALL[2];
    a.arm(1)?;
    let mut r = Rig::new(a)?;
    r.run(10_240)?;
    r.sing(1, 2, 10_240)?;
    r.run(7 * BAR)?;
    r.finish()?;
    let s = &r.app.now.session;
    let c = s.tracks[1].lane.slot(2).expect("a take");
    assert_eq!(c.len, BAR);
    let takes = c.takes.as_ref().expect("rounds");
    assert!(takes.takes.len() > 1);
    Ok(())
}

#[test]
fn the_focus_goes_from_block_to_block() -> Result<()> {
    let mut a = studio()?;
    (a.arrange.focus, a.inspector.focus) = (false, false);
    let clip = a.now.session.tracks[0].lane.slot(0).cloned();
    for j in [3, 4, 5, 9] {
        a.now.session.put_slot(0, j, clip.clone())?;
    }
    let s = &a.now.session;
    let block = |j| blocks::block(s, 0, j).map(|b| (b.first, b.last));
    assert_eq!([0, 1, 4, 9].map(block), [Some((0, 0)), None, Some((3, 5)), Some((9, 9))]);
    let told = |j| blocks::block(s, 0, j).and_then(|b| b.told(j));
    assert_eq!(told(0), None);
    assert_eq!(told(3).as_deref(), Some("first of a block of 3"));
    assert_eq!(told(4).as_deref(), Some("2 of 3 in its block"));
    assert_eq!(told(5).as_deref(), Some("last of a block of 3"));
    for (key, to) in [("Right", 3), ("Right", 9), ("Left", 3), ("Left", 0), ("Right", 3)] {
        keys(&mut a, &format!("Ctrl+{key}"))?;
        assert_eq!(a.live.slot, to);
    }
    // From within a block back to its beginning.
    a.live.slot = 5;
    run(&mut a, "launcher.previous-block")?;
    assert_eq!(a.live.slot, 3);
    a.live.slot = 9;
    assert!(run(&mut a, "launcher.next-block").is_err());
    // Scenes have blocks of scenes.
    a.live.head = true;
    run(&mut a, "launcher.previous-block")?;
    assert_eq!(a.live.slot, 3);
    Ok(())
}

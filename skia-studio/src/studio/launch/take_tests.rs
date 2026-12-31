// SPDX-License-Identifier: GPL-3.0-or-later
//! Slots that are recorded round after round, the marks and the takes that come
//! of it, and the comp that is made of them below the grid.
use super::*;
use crate::studio::{
    keymap::Chord,
    launch::comp::{room, TITLE},
    takes::{Part as Lane, LANE},
};
use session::takes::{
    rounds::{Plays, Rounds},
    Pass, Place, Take as One, Wanted,
};

const BAR: u64 = 96_000;

fn command(r: &mut Rig, id: &str) -> Result<()> {
    r.app.perform(commands::index(id))?;
    r.out.settle();
    Ok(())
}
/// The second track is armed for audio.
fn ready(bars: u8, rounds: Rounds, plays: Plays) -> Result<Rig> {
    let mut app = studio()?;
    let l = &mut app.now.session.launcher;
    (l.take_bars, l.rounds, l.plays) = (bars, rounds, plays);
    app.arm(1)?;
    app.now.track = 1;
    app.live.slot = 2;
    let mut r = Rig::new(app)?;
    r.run(10_240)?;
    r.sing(1, 2, r.played)?;
    r.out.settle();
    Ok(r)
}
fn lens(r: &Rig, i: usize, j: usize) -> Vec<u64> {
    let t = r.app.now.session.takes(i, Place::Slot(j)).unwrap();
    t.takes.iter().map(|t| t.len).collect()
}
fn whole(r: &Rig, i: usize, j: usize) -> Option<usize> {
    r.app.now.session.takes(i, Place::Slot(j)).unwrap().whole()
}
/// What is heard from `at` on is the recording from `from` on, over and over.
fn goes_round(r: &Rig, at: u64, from: u64, len: u64) {
    for n in (128..2 * len).filter(|n| n % len >= 128) {
        assert_eq!(r.at(at + n), sung(from + n % len), "frame {n}");
    }
}

#[test]
fn every_round_of_audio_becomes_a_take_and_one_plays_on_without_a_gap() -> Result<()> {
    for (plays, mark, on) in [
        (Plays::Last, true, 2),
        (Plays::Best, true, 1),
        (Plays::Best, false, 2),
    ] {
        let mut r = ready(1, Rounds::Count(3), plays)?;
        assert!(r.app.status.contains("3 rounds"), "{}", r.app.status);
        assert!(r.app.mark_refusal().is_some(), "it has not begun");
        r.run(BAR + 48_128)?;
        assert_eq!(r.state(1, 2), Now::Recording);
        assert_eq!(r.app.live.told(1, 2).unwrap(), ["1 of 3", "1/3"]);
        r.run(2 * BAR + 48_128)?;
        let (c, part) = r.app.live.taken(1, 2).unwrap();
        assert_eq!((c.round, c.of), (2, Some(3)));
        assert!((part - 0.5).abs() < 0.05, "{part}");
        assert_eq!(r.app.live.read_out(1, 2).unwrap(), "Records round 2 of 3");
        if mark {
            command(&mut r, "launcher.mark")?;
            // Right after the round this still means the one before.
            r.run(3 * BAR + 8_192)?;
            command(&mut r, "launcher.mark")?;
        }
        r.run(4 * BAR + 24_064)?;
        r.mic = None;
        r.finish()?;
        r.run(7 * BAR)?;
        assert_eq!(lens(&r, 1, 2), [BAR; 3]);
        assert_eq!(whole(&r, 1, 2), Some(on));
        let t = r.app.now.session.takes(1, Place::Slot(2))?;
        let marks: Vec<_> = t.takes.iter().map(|t| t.mark).collect();
        assert_eq!(marks, if mark { [0, 2, 0] } else { [0; 3] });
        // It began on the first bar, and is heard from the fourth on.
        goes_round(&r, 4 * BAR, BAR + on as u64 * BAR, BAR);
        // All of that is one step.
        assert_eq!(r.app.undo.len(), 1);
        r.app.action(Undo)?;
        assert!(filled(&r.app, 1).is_empty());
        r.app.pause()?;
    }
    Ok(())
}

#[test]
fn a_round_begun_between_two_bar_lines_has_whole_bars() -> Result<()> {
    const BEAT: u64 = BAR / 4;
    let mut app = studio()?;
    app.now.session.set_launch_quantum(session::launcher::Quantum::Quarter);
    let l = &mut app.now.session.launcher;
    (l.take_bars, l.rounds) = (1, Rounds::Count(2));
    app.arm(1)?;
    app.now.track = 1;
    app.live.slot = 2;
    let mut r = Rig::new(app)?;
    r.run(10_240)?;
    r.sing(1, 2, r.played)?;
    r.out.settle();
    let start = r.app.live.take.as_ref().unwrap().start;
    assert!(start % BEAT == 0 && start % BAR != 0, "{start}");
    let p = r.app.play.as_ref().unwrap();
    assert_eq!(p.bars_after(start, 1), start + BAR);
    assert_eq!(p.bars_after(start, 3), start + 3 * BAR);
    // From a line on, these are the lines.
    assert_eq!((p.bars_after(0, 1), p.bars_after(BAR, 2)), (BAR, 3 * BAR));
    r.run(start + 2 * BAR + 24_064)?;
    r.mic = None;
    r.finish()?;
    r.run(start + 5 * BAR)?;
    assert_eq!(lens(&r, 1, 2), [BAR; 2]);
    goes_round(&r, start + 2 * BAR, start + BAR, BAR);
    r.app.pause()
}

#[test]
fn the_row_of_the_slot_stays_in_view_when_its_takes_take_room() -> Result<()> {
    let mut r = taken()?;
    let tracks = r.app.now.session.tracks.len();
    let i = tracks - 1;
    let area = |h| Hit { action: Grid(Part::Area), x: 0., y: 0., w: 960., h };
    let draw = |r: &mut Rig, rows: usize| {
        r.app.hits = vec![area(76. + 36. * rows as f32)];
        assert_eq!(r.app.grid_layout().rows, rows);
        r.app.grid_tidy();
    };
    draw(&mut r, tracks);
    r.app.grid_focus(i, 1);
    assert_eq!(r.app.live.top, 0);
    draw(&mut r, 1);
    assert_eq!(r.app.live.top, i);
    // With room again everything is there, and a row that somebody scrolled
    // out of view is not brought back.
    draw(&mut r, tracks);
    assert_eq!(r.app.live.top, 0);
    draw(&mut r, tracks - 1);
    r.app.live.top = 0;
    draw(&mut r, 1);
    assert_eq!(r.app.live.top, 0);
    r.app.pause()
}

#[test]
fn an_open_recording_goes_round_until_it_is_pressed_again() -> Result<()> {
    let mut r = ready(0, Rounds::Open, Plays::Last)?;
    r.run(2 * BAR + 20_000)?;
    // The first press says how long a round is.
    r.app.action(Grid(Part::Cell(1, 2)))?;
    r.run(4 * BAR + 20_000)?;
    assert_eq!(r.state(1, 2), Now::Recording);
    assert_eq!(r.app.live.told(1, 2).unwrap()[0], "Round 2");
    // The next one lets this round end.
    r.app.action(Grid(Part::Cell(1, 2)))?;
    r.run(4 * BAR + 24_000)?;
    assert_eq!(r.app.live.told(1, 2).unwrap()[0], "2 of 2");
    r.run(5 * BAR + 24_000)?;
    r.mic = None;
    r.finish()?;
    r.run(9 * BAR + 2_000)?;
    assert_eq!(lens(&r, 1, 2), [2 * BAR; 2]);
    goes_round(&r, 5 * BAR, 3 * BAR, 2 * BAR);
    r.app.pause()
}

#[test]
fn what_was_begun_when_it_ends_early_is_a_shorter_take() -> Result<()> {
    // One more press does not wait for the round.
    let mut r = ready(2, Rounds::Open, Plays::Last)?;
    r.run(3 * BAR + 8_192)?;
    r.app.action(Grid(Part::Cell(1, 2)))?;
    r.run(3 * BAR + 12_288)?;
    r.app.action(Grid(Part::Cell(1, 2)))?;
    r.run(4 * BAR + 24_064)?;
    r.mic = None;
    r.finish()?;
    r.run(6 * BAR + 2_000)?;
    assert_eq!(lens(&r, 1, 2), [2 * BAR, BAR]);
    assert_eq!(whole(&r, 1, 2), Some(0), "only a whole round plays on");
    for n in 128..BAR {
        assert_eq!(r.at(4 * BAR + n), sung(BAR + n), "frame {n}");
    }
    r.app.pause()?;
    // The same with the transport, which plays nothing after it.
    let mut r = ready(1, Rounds::Count(8), Plays::Best)?;
    r.run(3 * BAR + 48_128)?;
    r.mic = None;
    r.app.action(Play)?;
    let lens = lens(&r, 1, 2);
    assert_eq!(lens[..2], [BAR; 2]);
    assert!(lens.len() == 3 && lens[2] > 40_000 && lens[2] < 50_000, "{lens:?}");
    assert_eq!(whole(&r, 1, 2), Some(1));
    Ok(())
}

#[test]
fn rounds_of_notes_are_takes_that_do_not_join() -> Result<()> {
    let mut app = studio()?;
    let l = &mut app.now.session.launcher;
    (l.take_bars, l.rounds, l.plays) = (1, Rounds::Count(2), Plays::Best);
    app.arm(2)?;
    let mut r = Rig::new(app)?;
    r.app
        .set_midi_input(MidiInput::start("Test".into(), std::io::empty())?);
    r.app.now.track = 2;
    r.app.live.slot = 4;
    r.key(Key::Enter(false))?;
    for (at, key) in [(BAR + 24_000, 60), (2 * BAR + 48_000, 62)] {
        r.run(at + 512)?;
        let on = LiveMidi::On {
            channel: 0,
            key,
            velocity: 100,
        };
        r.app.live_midi(r.time(at), on, 0);
        r.run(at + 12_800)?;
        r.app
            .live_midi(r.time(at + 12_000), LiveMidi::Off { channel: 0, key }, 0);
        if key == 60 {
            r.app.take_mark(1)?;
        }
    }
    r.run(4 * BAR)?;
    assert_eq!(r.state(2, 4), Now::Playing);
    let t = r.app.now.session.takes(2, Place::Slot(4))?;
    let keys: Vec<Vec<_>> = t
        .takes
        .iter()
        .map(|t| t.notes.iter().map(|n| (n.tick, n.key)).collect())
        .collect();
    assert_eq!(keys, [vec![(480, 60)], vec![(960, 62)]]);
    assert_eq!((t.whole(), t.best()), (Some(0), Some(0)));
    let seq = r.app.now.session.tracks[2].content(Place::Slot(4))?;
    assert_eq!(seq.notes.iter().map(|n| n.key).collect::<Vec<_>>(), [60]);
    // The other one can still play, and the best one comes back by a command.
    r.app.grid_change("Other", |s| {
        s.edit_takes(2, Place::Slot(4), |t| {
            t.choose(0, t.len, Some(1))?;
            Ok(vec![(0, t.len)])
        })
    })?;
    command(&mut r, "launcher.best")?;
    assert_eq!(whole(&r, 2, 4), Some(0));
    assert!(r.app.take_best().is_err(), "it plays already");
    r.app.pause()
}

/// Armed for both kinds, a track goes round in two slots. Each has the same
/// rounds as takes, with the same marks, and the notes play on.
#[test]
fn rounds_of_both_kinds_go_into_two_slots() -> Result<()> {
    let mut app = studio()?;
    let s = &mut app.now.session;
    let l = &mut s.launcher;
    (l.take_bars, l.rounds, l.plays) = (1, Rounds::Count(2), Plays::Best);
    s.tracks[2].lane.record.takes = Wanted::Both;
    s.tracks[2].lane.record.input = s.tracks[1].lane.record.input;
    // The slot between them holds automation, which nobody records over.
    s.put_sweep(session::launcher::Rail::Track(2), 3, Some(session::launcher::Sweep::new(4)))?;
    app.arm(2)?;
    app.now.track = 2;
    app.live.slot = 2;
    let mut r = Rig::new(app)?;
    r.app.set_midi_input(MidiInput::start("Test".into(), std::io::empty())?);
    r.run(10_240)?;
    r.sing(2, 2, r.played)?;
    r.run(BAR + 24_512)?;
    let on = LiveMidi::On { channel: 0, key: 60, velocity: 100 };
    r.app.live_midi(r.time(BAR + 24_000), on, 0);
    r.run(BAR + 36_864)?;
    r.app.live_midi(r.time(BAR + 36_000), LiveMidi::Off { channel: 0, key: 60 }, 0);
    command(&mut r, "launcher.mark")?;
    r.run(3 * BAR + 24_064)?;
    r.mic = None;
    r.finish()?;
    r.run(4 * BAR)?;
    let lane = &r.app.now.session.tracks[2].lane;
    let filled: Vec<_> = (0..8).filter(|j| lane.slot(*j).is_some()).collect();
    assert_eq!(filled, [2, 4], "{}", r.app.status);
    assert!(lane.keys_at(Place::Slot(2)) && !lane.keys_at(Place::Slot(4)));
    let names = [2, 4].map(|j| lane.slot(j).unwrap().name());
    assert_eq!(names, ["Keys notes 1", "Keys audio 1"]);
    for j in [2, 4] {
        assert_eq!((lens(&r, 2, j), whole(&r, 2, j)), (vec![BAR; 2], Some(0)));
        let t = r.app.now.session.takes(2, Place::Slot(j))?;
        assert_eq!(t.takes.iter().map(|t| t.mark).collect::<Vec<_>>(), [1, 0]);
    }
    let t = &r.app.now.session.tracks[2];
    let c = t.lane.slot(4).unwrap();
    let mut x = vec![0f32; c.len as usize * 2];
    let mut scratch = x.clone();
    c.mix(&mut t.media_of(c).reader()?, c.offset, &mut x, &mut scratch)?;
    assert!((128..BAR).all(|n| x[n as usize * 2] == sung(BAR + n)));
    assert_eq!(r.state(2, 2), Now::Playing);
    // Another take of the audio goes round in its own slot.
    r.app.live.slot = 4;
    command(&mut r, "launcher.best").unwrap_err();
    assert_eq!(r.app.undo.len(), 1);
    r.app.pause()
}

#[test]
fn the_settings_of_a_recording_are_told_and_kept_in_the_project() -> Result<()> {
    let mut a = studio()?;
    let value = |a: &Studio, knob: Knob| {
        let all = a.grid_chips();
        all.into_iter().find(|c| c.knob == knob).map(|c| c.value)
    };
    assert_eq!(value(&a, Knob::Rounds).unwrap(), "1 round");
    assert_eq!(value(&a, Knob::Keeps), None);
    assert!(a.knob_refusal(Knob::Keeps).is_some());
    let go = |a: &mut Studio, id: &str| a.perform(commands::index(id));
    let steps = a.undo.len();
    go(&mut a, "launcher.set.rounds")?;
    assert_eq!(value(&a, Knob::Rounds).unwrap(), "2 rounds");
    assert_eq!(value(&a, Knob::Keeps).unwrap(), "Last take");
    go(&mut a, "launcher.set.then-play")?;
    assert_eq!(value(&a, Knob::Keeps).unwrap(), "Best take");
    go(&mut a, "launcher.set.rounds.lower")?;
    go(&mut a, "launcher.set.rounds.lower")?;
    assert_eq!(value(&a, Knob::Rounds).unwrap(), "Until stopped");
    assert_eq!(a.undo.len(), steps + 4);
    for _ in 0..4 {
        a.action(Undo)?;
    }
    assert_eq!(a.now.session.launcher.rounds, Rounds::One);
    assert_eq!(a.now.session.launcher.plays, Plays::Last);
    Ok(())
}

/// Three takes of a bar in a slot of the second track, each of one level.
fn taken() -> Result<Rig> {
    let mut app = studio()?;
    app.now.session.set_launch_quantum(Quantum::Quarter);
    let mut all = vec![];
    for k in 0..3 {
        let from = app.now.session.tracks[1].append_audio(BAR, |_, out| {
            out.fill(0.1 * (k + 1) as f32);
            Ok(())
        })?;
        all.push(Pass {
            start: 0,
            len: BAR,
            take: One {
                from: Some(from),
                file: "a.wav".into(),
                ..One::default()
            },
            over: false,
        });
    }
    app.now.session.lay_rounds(1, 1, &all, None, false)?;
    (app.now.track, app.live.slot) = (1, 1);
    Rig::new(app)
}
fn press(r: &mut Rig, keys: &str) -> Result<()> {
    for k in keys.split(' ') {
        r.app.key(Chord::parse(k).unwrap(), false)?;
        r.out.settle();
    }
    Ok(())
}
fn plays(r: &Rig, at: &[u64]) -> Vec<f32> {
    let t = &r.app.now.session.tracks[1];
    let c = t.lane.slot(1).unwrap();
    let mut x = vec![0.; c.len as usize * 2];
    let mut scratch = x.clone();
    let mut media = t.media.reader().unwrap();
    c.mix(&mut media, c.offset, &mut x, &mut scratch).unwrap();
    at.iter().map(|at| x[*at as usize * 2]).collect()
}

#[test]
fn a_slot_is_comped_with_the_keyboard_while_it_plays() -> Result<()> {
    let mut r = taken()?;
    press(&mut r, "V")?;
    assert!(r.app.live.comp && r.app.slot_lanes_ready());
    assert_eq!(r.app.layers()[0], commands::Context::Takes);
    assert!(r.app.lanes_split().is_err(), "nothing plays yet");
    // The grid keeps its own keys: back to it, launch, and here again.
    press(&mut r, "Esc")?;
    assert!(r.app.live.comp && !r.app.slot_lanes_ready());
    press(&mut r, "Enter")?;
    while r.state(1, 1) != Now::Playing {
        r.run(r.played + 1)?;
    }
    let at = r.app.live.heard[&1].frame;
    press(&mut r, "V")?;
    r.run(at + 24_500)?;
    press(&mut r, "X")?;
    r.run(at + 48_500)?;
    press(&mut r, "X Right Up Up Enter")?;
    let comp = r.app.now.session.takes(1, Place::Slot(1))?.comp.clone();
    let from: Vec<_> = comp.iter().map(|r| r.from).collect();
    assert_eq!(comp.len(), 3);
    assert!(from[1].abs_diff(24_000) < 1_600 && from[2].abs_diff(48_000) < 1_600, "{from:?}");
    assert_eq!(plays(&r, &[10_000, 36_000, 70_000]), [0.3, 0.1, 0.3]);
    // Boundaries go along sixteenths.
    press(&mut r, "Ctrl+Right")?;
    let t = r.app.now.session.takes(1, Place::Slot(1))?;
    let next = t.comp[r.app.live.lanes.region].from;
    assert_eq!(next % 6_000, 0, "{next}");
    // It is heard in the next round, and a take alone in place of the comp.
    r.run(at + 2 * BAR)?;
    assert_eq!((r.at(at + BAR + 36_000), r.at(at + BAR + 70_000)), (0.1, 0.3));
    press(&mut r, "Down I")?;
    assert_eq!(r.app.live.lanes.alone, Some((1, 1, 1)));
    let undo = r.app.undo.len();
    r.run(at + 3 * BAR)?;
    assert_eq!((r.at(at + 2 * BAR + 36_000), r.at(at + 2 * BAR + 70_000)), (0.2, 0.2));
    assert_eq!(plays(&r, &[36_000]), [0.1], "the project knows nothing of it");
    // Leaving the lanes gives the comp back.
    press(&mut r, "Esc")?;
    r.run(at + 4 * BAR)?;
    assert_eq!((r.at(at + 3 * BAR + 36_000), r.at(at + 3 * BAR + 70_000)), (0.1, 0.3));
    assert_eq!(r.app.undo.len(), undo);
    // Marks, by the lanes and by the page.
    press(&mut r, "V")?;
    let k = r.app.live.lanes.take;
    press(&mut r, "K K Shift+K")?;
    assert_eq!(r.app.now.session.takes(1, Place::Slot(1))?.takes[k].mark, 1);
    command(&mut r, "takes.best")?;
    assert_eq!(whole(&r, 1, 1), Some(k));
    // The keys that show them hide them again.
    press(&mut r, "V")?;
    assert!(!r.app.live.comp && !r.app.live.lanes.focus);
    // A slot without takes says why there is nothing to show.
    r.app.live.slot = 5;
    assert!(r.app.slot_lanes_toggle().is_err());
    r.app.pause()
}

#[test]
fn a_slot_is_comped_with_the_pointer_and_the_grid_gives_it_room() -> Result<()> {
    let mut r = taken()?;
    r.app.slot_lanes_toggle()?;
    let hit = |action, y, h| Hit {
        action,
        x: 0.,
        y,
        w: 960.,
        h,
    };
    let take = |k| Grid(Part::Comp(Lane::Take(1, 1, k)));
    r.app.hits = vec![
        hit(Grid(Part::Lanes), 100., 3. * LANE),
        hit(take(0), 100., LANE - 1.),
        hit(take(1), 100. + LANE, LANE - 1.),
        hit(Grid(Part::Cell(1, 1)), 10., 30.),
    ];
    // A swipe over the second beat of the first lane. A pixel is 100 frames.
    r.app.grid_press(Part::Comp(Lane::Take(1, 1, 0)), 241., 110.)?;
    assert!(r.app.grid_motion(478., 110.));
    assert_eq!(r.app.live.lanes.swipe(), Some(((1, 1), 0, 24_000, 48_000)));
    r.app.grid_release()?;
    assert_eq!(plays(&r, &[10_000, 36_000, 70_000]), [0.3, 0.1, 0.3]);
    // Marks and a take alone have places of their own.
    r.app.grid_press(Part::Comp(Lane::Mark(1, 1, 2)), 0., 0.)?;
    r.app.grid_press(Part::Comp(Lane::Mark(1, 1, 2)), 0., 0.)?;
    r.app.grid_secondary(Part::Comp(Lane::Mark(1, 1, 2)))?;
    let marks = |r: &Rig| -> Vec<u8> {
        let t = r.app.now.session.takes(1, Place::Slot(1)).unwrap();
        t.takes.iter().map(|t| t.mark).collect()
    };
    assert_eq!(marks(&r), [0, 0, 1]);
    r.app.grid_press(Part::Comp(Lane::Alone(1, 1, 0)), 0., 0.)?;
    assert_eq!(r.app.live.lanes.alone, Some((1, 1, 0)));
    // The wheel goes through the takes.
    r.app.live.lanes.take = 0;
    r.app.lanes_scroll(1)?;
    assert_eq!(r.app.live.lanes.take, 1);
    // A slot that is clicked has the keys, and nothing is heard alone in it.
    r.app.grid_focus(1, 3);
    assert_eq!(r.app.live.lanes.alone, None);
    assert!(!r.app.slot_lanes_ready());
    assert!(room(400., 3) == TITLE + 3. * LANE && room(120., 8) <= 60.);
    r.app.pause()
}

#[test]
fn a_comp_of_a_slot_is_written_into_the_arrangement_with_its_takes() -> Result<()> {
    let mut r = taken()?;
    r.app.pause()?;
    r.app.grid_change("Comp", |s| {
        s.edit_takes(1, Place::Slot(1), |t| {
            t.choose(0, 24_000, Some(0))?;
            Ok(vec![(0, 24_000)])
        })
    })?;
    r.app.now.session.tracks[1].lane.clips.clear();
    r.app.cursor = 0;
    command(&mut r, "launcher.arrange")?;
    let j = r.app.now.session.tracks[1].lane.clips.iter().position(|c| c.takes.is_some());
    let j = j.context("Its takes are gone")?;
    let there = r.app.now.session.takes(1, Place::Clip(j))?.clone();
    let slot = r.app.now.session.takes(1, Place::Slot(1))?;
    assert_eq!((&there.takes, &there.comp), (&slot.takes, &slot.comp));
    // And back into a free slot by the key for it.
    r.app.now.clip = j;
    r.app.live.slot = 6;
    command(&mut r, "launcher.pin")?;
    let back = r.app.now.session.takes(1, Place::Slot(6))?;
    assert_eq!((&there.takes, &there.comp), (&back.takes, &back.comp));
    Ok(())
}

/// A track that records both kinds puts them into two slots, round by round.
#[test]
fn notes_and_audio_recorded_together_have_their_rounds_in_two_slots() -> Result<()> {
    let mut app = studio()?;
    let l = &mut app.now.session.launcher;
    (l.take_bars, l.rounds, l.plays) = (1, Rounds::Count(2), Plays::Last);
    let lane = &mut app.now.session.tracks[2].lane;
    lane.record.takes = session::takes::Wanted::Both;
    lane.record.input = session::takes::Input::Mono(0);
    app.arm(2)?;
    app.now.track = 2;
    app.live.slot = 4;
    // An automation clip stands where the audio would have gone.
    let row = session::launcher::Rail::Track(2);
    app.now.session.put_sweep(row, 5, Some(session::launcher::Sweep::new(4)))?;
    app.now.session.use_phrases_everywhere()?;
    let mut r = Rig::new(app)?;
    r.app
        .set_midi_input(MidiInput::start("Test".into(), std::io::empty())?);
    r.run(10_240)?;
    r.sing(2, 4, r.played)?;
    r.out.settle();
    for (at, key) in [(BAR + 24_000, 60), (2 * BAR + 48_000, 62)] {
        r.run(at + 512)?;
        let on = LiveMidi::On {
            channel: 0,
            key,
            velocity: 100,
        };
        r.app.live_midi(r.time(at), on, 0);
        r.run(at + 12_800)?;
        r.app
            .live_midi(r.time(at + 12_000), LiveMidi::Off { channel: 0, key }, 0);
    }
    r.run(3 * BAR + 24_064)?;
    r.mic = None;
    r.finish()?;
    r.run(4 * BAR)?;
    let s = &r.app.now.session;
    let lane = &s.tracks[2].lane;
    assert!(lane.keys_at(Place::Slot(4)) && !lane.keys_at(Place::Slot(6)));
    assert!(s.sweep(row, 5).is_some() && lane.slot(5).is_none());
    // Two takes each, and what was played is where it was played.
    let notes = s.takes(2, Place::Slot(4))?;
    let keys: Vec<Vec<_>> = notes
        .takes
        .iter()
        .map(|t| t.notes.iter().map(|n| (n.tick, n.key)).collect())
        .collect();
    assert_eq!(keys, [vec![(480, 60)], vec![(960, 62)]]);
    assert_eq!((lens(&r, 2, 4), lens(&r, 2, 6)), (vec![BAR; 2], vec![BAR; 2]));
    assert_eq!((whole(&r, 2, 4), whole(&r, 2, 6)), (Some(1), Some(1)));
    // The notes go on playing, and the audio waits in its slot.
    assert_eq!((r.state(2, 4), r.state(2, 6)), (Now::Playing, Now::Idle));
    // Names count each kind by itself.
    let name = |j| lane.slot(j).unwrap().name().to_string();
    assert!(name(4).ends_with(" notes 1") && name(6).ends_with(" audio 1"));
    // The second round of the audio is what its slot plays.
    let t = &s.tracks[2];
    let c = t.lane.slot(6).unwrap();
    let from = c.offset;
    let mut tape = t.media_of(c).reader()?;
    let mut heard = [0.; 2];
    tape.read(from + 1_000, &mut heard)?;
    assert_eq!(heard[0], sung(2 * BAR + 1_000));
    assert_eq!(r.app.undo.len(), 1);
    r.app.pause()
}

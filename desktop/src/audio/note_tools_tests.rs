// SPDX-License-Identifier: GPL-3.0-or-later
//! Rows of steps, strum patterns and early notes as they are heard: every
//! attack is measured to the frame in what comes out, on the later drums and on
//! patches of the later modules as well.
use super::{
    graph_tests::{
        assert_same,
        union::{export_and_return, heard_live, quiet},
    },
    instruments::{factory, pad_place, percussion, Kind as Sort, Patch as Sound},
    modular::{Cable, Kind as Module, Node, Patch},
    modulation::{self, assign, round::meets, Home, Kind as Mover, Modulator},
    rows_tests::{live_is_exported, one_file},
    tests::render,
    *,
};
use automation::{self as auto, Owner, Param, Point, Shape};
use session::{
    key::Key,
    notefx::{
        rows::{self, all, at, own, Cell, ROWS},
        strokes::{strum, Strings, Stroke, Way},
        Chain, Device, Kind,
    },
    sequence::instrument_track,
    Note, Sequence, BAR,
};

const TRACK: Owner = Owner::Track(0);
/// The first key of a drum machine.
const BASE: u8 = 36;
/// Frames of a sixteenth at 120 beats a minute, and of a beat.
const STEP: usize = 6_000;
const BEAT: usize = 24_000;
/// Rates by their place in the list.
const SIXTEENTHS: i16 = 5;
const QUARTERS: i16 = 11;

fn note(tick: u32, key: u8, len: u32) -> Note {
    Note {
        tick,
        key,
        len,
        velocity: 100,
        expression: Default::default(),
        ops: Default::default(),
    }
}
/// One track with a clip of so many bars and what plays it.
fn song(sound: Sound, notes: Vec<Note>, bars: u32, fx: Vec<Device>) -> Result<Session> {
    let mut q = Sequence::new(120, bars);
    q.play_with(sound);
    let t = instrument_track("Notes".into(), q, 0, vec![])?;
    let mut s = Session {
        bpm: 120.into(),
        master: 1.,
        tracks: vec![t],
        ..Session::default()
    };
    s.tracks[0].lane.clips.clear();
    s.lay_notes(0, 0, bars as u64 * 4 * BEAT as u64, notes)?;
    s.tracks[0].lane.sequence.as_mut().unwrap().fx = Chain(fx);
    s.conform()?;
    s.check_whole()?;
    Ok(s)
}
/// A drum machine with models on its first pads, all of them short.
fn kit(models: &[usize], decay: f32) -> Sound {
    let mut p = Sound::new(Sort::Drums);
    for i in 0..ROWS {
        p.dress(i, models.get(i).copied().unwrap_or(0));
        p.put(pad_place(i, 2), decay);
    }
    p
}
fn dry() -> usize {
    percussion::NAMES
        .iter()
        .position(|n| *n == "Rimshot")
        .unwrap()
}
/// Where something begins after silence, on the left.
fn attacks(pcm: &[f32]) -> Vec<usize> {
    let (mut out, mut still) = (vec![], 1000);
    for (i, f) in pcm.as_chunks::<2>().0.iter().enumerate() {
        if f[0].abs() < 1e-6 {
            still += 1;
        } else {
            if still >= 300 {
                out.push(i);
            }
            still = 0;
        }
    }
    out
}
/// Each time is as late as every hit of this sound is.
fn on_time(got: &[usize], want: &[usize], name: &str) {
    assert_eq!(got.len(), want.len(), "{name}: {got:?} and {want:?}");
    for (g, w) in got.iter().zip(want) {
        assert!((*w..w + 4).contains(g), "{name}: {g} and not {w}");
    }
}
fn step(on: bool) -> Cell {
    Cell {
        on,
        ..Cell::default()
    }
}
/// Rows that play a pad each, with their first step alone and lengths of their
/// own, from the start of the song and without any key.
fn drums(lengths: &[usize]) -> Device {
    let mut d = Device::new(Kind::Rows).with(all::PLAYS, 1);
    d.rows.clear();
    for (r, n) in lengths.iter().enumerate() {
        d = d
            .with(at(r, own::KEY), (BASE + r as u8).into())
            .with(at(r, own::STEPS), *n as i16)
            .with(at(r, own::RATE), SIXTEENTHS);
        *d.cell_mut(r, 0) = step(true);
    }
    d
}

/// Eight rows that strike every held key sixteen times in each step, on the
/// kinds of instruments there are. Nothing grows while that plays, wherever the
/// rows are.
#[test]
fn a_crowd_of_steps_takes_nothing_from_the_heap() -> Result<()> {
    let mut d = Device::new(Kind::Rows);
    d.rows.clear();
    for r in 0..ROWS {
        d = d
            .with(at(r, own::PLAYS), 1)
            .with(at(r, own::MOVED), r as i16)
            .with(at(r, own::STEPS), 1)
            .with(at(r, own::RATE), SIXTEENTHS);
        *d.cell_mut(r, 0) = Cell {
            repeats: rows::MOST,
            ..step(true)
        };
    }
    let chord = || (0..12).map(|i| note(0, 40 + 5 * i, 4 * BAR)).collect();
    let poly = factory(Sort::Polysynth).swap_remove(0);
    let mut inside = Device::new(Kind::Layers);
    inside.chains = vec![Chain(vec![d.clone()])];
    for (name, sound, fx) in [
        ("polysynth", poly.clone(), d.clone()),
        ("drums", kit(&[dry(); ROWS], 20.), d),
        ("in a container", poly, inside),
    ] {
        eprintln!("{name}");
        quiet(&song(sound, chord(), 4, vec![fx])?, 0)?;
    }
    Ok(())
}

#[test]
fn rows_drift_apart_by_their_lengths_and_meet_again() -> Result<()> {
    let lengths = [3, 4, 5];
    // Four bars and one more sixteenth is where all of them begin once more.
    let end = 5 * 4 * BEAT;
    let mut all = vec![];
    for (r, n) in lengths.into_iter().enumerate() {
        // Only this pad has a sound.
        let mut models = [0; ROWS];
        models[r] = dry();
        let s = song(kit(&models, 20.), vec![], 5, vec![drums(&lengths)])?;
        let got = attacks(&render(&s)?);
        let want: Vec<usize> = (0..end).step_by(n * STEP).collect();
        on_time(&got, &want, &format!("{n} steps"));
        all.push(want);
    }
    let together = |t: &usize| all.iter().all(|w| w.contains(t));
    let meet: Vec<usize> = all[0].iter().copied().filter(together).collect();
    assert_eq!(meet, [0, 60 * STEP], "after 3 x 4 x 5 steps");
    // Another rate, another way and a swing: a row of five eighths backward,
    // whose every second step waits for half of one.
    let mut d = drums(&[5])
        .with(at(0, own::RATE), 8)
        .with(at(0, own::WAY), 1)
        .with(at(0, own::SWING), 50);
    *d.cell_mut(0, 0) = step(false);
    *d.cell_mut(0, 3) = step(true);
    let s = song(kit(&[dry()], 20.), vec![], 2, vec![d])?;
    // Backward, step 3 is the second one of every round.
    let want: Vec<usize> = (0..16)
        .filter(|k| k % 5 == 1)
        .map(|k| k * 2 * STEP + if k % 2 == 1 { STEP } else { 0 })
        .collect();
    on_time(&attacks(&render(&s)?), &want, "backward");
    Ok(())
}

#[test]
fn rows_strike_every_later_drum_on_its_step() -> Result<()> {
    let later: Vec<usize> = (percussion::EARLY..percussion::NAMES.len()).collect();
    assert!(later.len() >= 14, "{}", later.len());
    for (n, part) in later.chunks(7).enumerate() {
        // Each row has one step of its own in a bar, so no two come together.
        let mut d = drums(&vec![16; part.len()]);
        for r in 0..part.len() {
            *d.cell_mut(r, 0) = step(false);
            *d.cell_mut(r, 2 * r + 1) = step(true);
        }
        let s = song(kit(part, 60.), vec![], 1, vec![d])?;
        let whole = render(&s)?;
        for (r, model) in part.iter().enumerate() {
            // Without this row nothing is different until its step has come.
            let mut less = s.clone();
            let fx = &mut less.tracks[0].lane.sequence.as_mut().unwrap().fx;
            fx.0[0].put(at(r, own::MUTE) as u16, 1);
            let less = render(&less)?;
            let first = whole.iter().zip(&less).position(|(a, b)| a != b);
            let first = first.with_context(|| percussion::NAMES[*model])? / 2;
            let due = (2 * r + 1) * STEP;
            assert!(
                (due..due + 8).contains(&first),
                "{}: {first} and not {due}",
                percussion::NAMES[*model]
            );
            let loud = whole[due * 2..(due + STEP) * 2]
                .iter()
                .fold(0f32, |m, x| m.max(x.abs()));
            assert!(loud > 0.02, "{}: {loud}", percussion::NAMES[*model]);
        }
        assert!(assert_same(&s, n as u64, 60_000, 1)?);
        live_is_exported(&s, 7_777)?;
        heard_live(&s, n)?;
        quiet(&export_and_return(&s, n)?, n)?;
    }
    Ok(())
}

/// A patch that plays the notes of its track, of the modules that came last: a
/// tone in the scale of the project, whose filter follows the shared phase and
/// opens with a button.
fn modules() -> Result<Patch> {
    use Module::*;
    let mut p = Patch {
        enabled: true,
        voices: 6,
        ..Patch::default()
    };
    let kinds = [
        SharedPhase,
        ScaleSteps,
        RootKey,
        ToggleIn,
        ToggleOut,
        Note,
        Saw,
        Ad,
        Vca,
        Tuner,
        Sixteen,
        Output,
    ];
    for k in kinds {
        let mut n = Node::new(k);
        if k == ToggleIn {
            n.params[0] = 1.;
        }
        p.add(n)?;
    }
    let find = |k: Module| kinds.iter().position(|x| *x == k).unwrap() as u16;
    let mut wire = |from: Module, output: u8, to: Module, input: u8, amount: f32| {
        p.connect(Cable {
            from: find(from),
            output,
            to: find(to),
            input,
            amount,
        })
    };
    wire(SharedPhase, 0, ScaleSteps, 0, 1.)?;
    wire(ToggleIn, 0, ToggleOut, 0, 1.)?;
    wire(Note, 0, RootKey, 0, 1.)?;
    wire(Note, 0, Saw, 0, 1.)?;
    wire(ScaleSteps, 1, Saw, 1, 0.1)?;
    wire(Note, 1, Ad, 0, 1.)?;
    wire(Saw, 0, Vca, 0, 1.)?;
    wire(Ad, 0, Vca, 1, 1.)?;
    // The tuner hears all voices together, so it comes behind the filter.
    wire(Vca, 0, Sixteen, 0, 1.)?;
    wire(Sixteen, 0, Tuner, 0, 1.)?;
    wire(SharedPhase, 0, Sixteen, 1, 2.)?;
    wire(RootKey, 0, Sixteen, 1, 0.5)?;
    wire(ToggleOut, 0, Sixteen, 2, 0.3)?;
    wire(Tuner, 0, Output, 0, 1.)?;
    Ok(p)
}

#[test]
fn rows_play_a_patch_of_the_later_modules() -> Result<()> {
    let mut d = drums(&[3, 5]);
    for r in 0..2 {
        d.put(at(r, own::KEY) as u16, 45 + 7 * r as i16);
        *d.cell_mut(r, 2) = Cell {
            on: true,
            repeats: 2,
            ..Cell::default()
        };
    }
    let sound = factory(Sort::Polysynth).swap_remove(0);
    let mut s = song(sound, vec![], 4, vec![d])?;
    s.tracks[0].lane.modular = modules()?;
    // Live, nothing goes past full scale.
    s.master = 0.3;
    s.tonal.set(0, Some(Key::new(2, 1)));
    s.tonal.change(BAR as u64, Some(Key::new(9, 4)))?;
    s.check_whole()?;
    // The phase of all voices goes around its ends, by a lane and by a route.
    let node = s.tracks[0].lane.modular.nodes[0].id;
    let to = Param::Node {
        node,
        kind: Module::SharedPhase,
        param: 2,
    };
    let line = vec![
        Point::new(0, 0.2, Shape::Linear),
        Point::new(2 * BAR as u64, 0.9, Shape::Linear),
    ];
    auto::store(&mut s, TRACK, &to, line)?;
    let m = Modulator::new(Mover::Macro, Home::Track).with(&[("Value", 1.)]);
    let m = modulation::all_mut(&mut s, TRACK).unwrap().add(m)?;
    assign(&mut s, TRACK, m, 0, &to, 0.6)?;
    let all = modulation::all_mut(&mut s, TRACK).unwrap();
    all.get_mut(m).unwrap().routes[0].around = true;
    assert!(meets(&to));
    s.check_whole()?;
    let whole = render(&s)?;
    // The first row begins alone at its third step, on its frame. The first
    // steps of both are there at the start.
    let mut less = s.clone();
    let fx = &mut less.tracks[0].lane.sequence.as_mut().unwrap().fx;
    *fx.0[0].cell_mut(0, 2) = step(false);
    let first = whole.iter().zip(render(&less)?).position(|(a, b)| *a != b);
    let first = first.context("nothing of it is heard")? / 2;
    assert!((2 * STEP..2 * STEP + 64).contains(&first), "{first}");
    assert!(whole.iter().fold(0f32, |m, x| m.max(x.abs())) > 0.02);
    assert!(assert_same(&s, 3, 60_000, 1)?);
    // From the middle its voices are others, with waves that run free.
    one_file(&s)?;
    heard_live(&s, 0)?;
    quiet(&export_and_return(&s, 0)?, 0)?;
    Ok(())
}

/// Strokes in quarters over three strings that ring apart.
#[test]
fn strokes_are_heard_on_the_grid_and_go_over_the_strings_in_order() -> Result<()> {
    let of = |way, speed, strings| Stroke {
        way,
        velocity: 100,
        speed,
        strings,
    };
    let strokes = vec![
        of(Way::Down, 100, Strings::All),
        of(Way::Up, 200, Strings::All),
        of(Way::Rest, 100, Strings::All),
        of(Way::Down, 100, Strings::Lower),
        of(Way::Up, 50, Strings::Upper),
    ];
    let keys = (0..3)
        .map(|i| note(0, BASE + i, 2 * BAR))
        .collect::<Vec<_>>();
    // Forty milliseconds from one string to the next one.
    let gap = 1_920;
    let mut d = Device::new(Kind::Strum)
        .with(strum::TIME, 40)
        .with(strum::PATTERN, 1)
        .with(strum::COUNT, 5)
        .with(strum::RATE, QUARTERS);
    d.strokes = strokes;
    // When each string is struck, as (beat, how many come before it, speed).
    let want: [&[(usize, usize)]; 3] = [
        &[(0, 0), (1, gap), (3, 0), (5, 0), (6, gap)],
        &[
            (0, gap),
            (1, gap / 2),
            (3, gap),
            (4, 2 * gap),
            (5, gap),
            (6, gap / 2),
        ],
        &[(0, 2 * gap), (1, 0), (4, 0), (5, 2 * gap), (6, 0)],
    ];
    let mut alone = vec![];
    for swing in [0, 50] {
        for (i, want) in want.iter().enumerate() {
            let mut models = [0; 3];
            models[i] = dry();
            let d = d.clone().with(strum::SWING, swing);
            let s = song(kit(&models, 15.), keys.clone(), 2, vec![d])?;
            // Every second stroke of the song comes later, by half a beat here.
            let late = |beat: usize| beat % 2 * BEAT * swing as usize / 100;
            let mut want: Vec<_> = want.iter().map(|(b, k)| b * BEAT + late(*b) + k).collect();
            want.retain(|t| *t < 8 * BEAT);
            on_time(
                &attacks(&render(&s)?),
                &want,
                &format!("string {i}, {swing}"),
            );
            alone.push(s);
        }
    }
    // Without a pattern it is the one stroke that it always was.
    let s = song(
        kit(&[dry(); 3], 15.),
        keys,
        2,
        vec![Device::new(Kind::Strum).with(strum::TIME, 40)],
    )?;
    on_time(&attacks(&render(&s)?), &[0, gap, 2 * gap], "no pattern");
    live_is_exported(&alone[4], 77_777)?;
    Ok(())
}

#[test]
fn early_notes_are_heard_before_their_time_and_never_by_more() -> Result<()> {
    // A bar of silence, so that all of them can come early.
    let beats: Vec<usize> = (4..32).collect();
    let notes = || {
        beats
            .iter()
            .map(|b| note(*b as u32 * 480, BASE, 200))
            .collect::<Vec<_>>()
    };
    for (late, early) in [(0, 60), (25, 40), (30, 0)] {
        let d = Device::new(Kind::Humanize)
            .with(0, late)
            .with(1, 0)
            .with(4, early);
        let mut s = song(kit(&[dry()], 15.), notes(), 8, vec![d])?;
        let got = attacks(&render(&s)?);
        assert_eq!(got.len(), beats.len());
        let ms = |t: usize, b: usize| (t as f64 - (b * BEAT) as f64) / 48.;
        let off: Vec<f64> = got.iter().zip(&beats).map(|(t, b)| ms(*t, *b)).collect();
        println!("{late} late, {early} early: {off:.1?}");
        let (least, most) = (-f64::from(early), f64::from(late) + 0.1);
        assert!(off.iter().all(|x| (least..=most).contains(x)), "{off:?}");
        // They use the room that they have, on both sides.
        let low = off.iter().copied().fold(f64::MAX, f64::min);
        let high = off.iter().copied().fold(f64::MIN, f64::max);
        let wide = most - least;
        assert!(
            low < least + 0.2 * wide && high > most - 0.2 * wide,
            "{off:?}"
        );
        let wait = s.tracks[0].lane.sequence.as_ref().unwrap().fx.wait_ms(120);
        assert!((wait - f64::from(early)).abs() < 0.1, "{wait}");
        // A track beside it, without the effect, is where it was.
        let mut plain = song(kit(&[dry()], 15.), notes(), 8, vec![])?;
        s.tracks[0].lane.mute = true;
        s.tracks.append(&mut plain.tracks);
        s.conform()?;
        let want: Vec<usize> = beats.iter().map(|b| b * BEAT).collect();
        on_time(&attacks(&render(&s)?), &want, "beside it");
    }
    Ok(())
}

/// Every setting that came with them, and every part of a step and a stroke.
fn tools() -> [Device; 3] {
    let mut rows = Device::new(Kind::Rows);
    (0..ROWS).for_each(|r| rows.shake_row(r, r as u64));
    [
        rows,
        Device::new(Kind::Strum).strummed(6),
        Device::new(Kind::Humanize).with(4, 20),
    ]
}
/// None of them ends where it begins, not even the direction of a row, which is
/// a list of ways to go and no turn. A route that is told to go around stops at
/// their ends as any other.
#[test]
fn no_setting_of_the_note_tools_goes_around() -> Result<()> {
    let sound = factory(Sort::Polysynth).swap_remove(0);
    for d in tools() {
        let kind = d.kind;
        let keys = vec![note(0, 48, 900), note(0, 55, 900), note(960, 52, 700)];
        let mut s = song(sound.clone(), keys, 1, vec![d])?;
        modulation::settle(&mut s, TRACK, Home::Track);
        let mine = |s: &Session| -> Vec<Param> {
            let all = auto::list(s, TRACK).into_iter();
            all.filter(|p| matches!(p, Param::Notes { .. })).collect()
        };
        let list = mine(&s);
        assert!(list.len() >= kind.specs().len());
        assert!(!list.iter().any(meets), "{kind:?}");
        // The ones where it would be most likely to matter.
        let named = |name: &str| kind.specs().iter().position(|x| x.name == name);
        let picks = match kind {
            Kind::Rows => vec!["Row 1 direction", "Start"],
            Kind::Strum => vec!["Pattern start", "Stroke swing"],
            _ => vec!["May be early"],
        };
        for name in picks {
            let i = named(name).with_context(|| name.to_string())?;
            let made = |round: bool| -> Result<Vec<f32>> {
                let mut s = s.clone();
                let m = Modulator::new(Mover::Macro, Home::Track).with(&[("Value", 1.)]);
                let m = modulation::all_mut(&mut s, TRACK).unwrap().add(m)?;
                let to = mine(&s)[i].clone();
                assign(&mut s, TRACK, m, 0, &to, 0.99)?;
                let all = modulation::all_mut(&mut s, TRACK).unwrap();
                all.get_mut(m).unwrap().routes[0].around = round;
                render(&s)
            };
            let (stops, round) = (made(false)?, made(true)?);
            assert!(stops == round, "{kind:?}, {name}");
        }
    }
    assert!(rows::address(0, 0, 0) >= 1024);
    Ok(())
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! Curves that notes and events carry along for settings of their track.
use super::{
    voiced::{on, patch, phrase, separate, setting, CHORD},
    *,
};
use crate::{
    audio::{
        event_tests::made,
        graph_tests::{assert_same, song as any},
        instruments,
        launch_tests::Rig,
        modulation::{self, carried::refusal, Home, Kind, Modulator},
        performance::Command,
        pool, device_tests,
    },
    session::{
        carried::{Carry, Change, Trace},
        events::{sample::busy, Op, LEAD},
        launcher::Quantum,
        notefx::Operators,
        sequence::PPQ,
        stretch::Progress,
        takes,
        tempo::{self, Meter},
        Clip,
    },
};

const SLOW: bool = cfg!(debug_assertions);
/// Frames of a beat at 120.
const BEAT: u64 = 24_000;
const P: takes::Place = takes::Place::Clip(0);

fn trace(to: &Param, amount: f32, len: u64, points: &[(u64, f32, Shape)]) -> Trace {
    Trace {
        amount,
        len,
        points: pts(points),
        ..Trace::new(to.clone(), String::new())
    }
}
fn carry(all: &[Trace]) -> Carry {
    Carry::new(all.to_vec(), false).unwrap()
}
fn give(s: &mut Session, k: usize, all: &[Trace]) -> Result<()> {
    edit(s, k, Op::Carry(Change::All(carry(all))))
}
fn edit(s: &mut Session, k: usize, op: Op) -> Result<()> {
    s.edit_events(0, P, &[k], &op, &Progress::default())?;
    Ok(())
}
/// The volume of `steady` at every frame, for what is added to it on the ticks.
/// Between them it goes along a line, which arrives at the end of a tick.
#[track_caller]
fn follows(out: &[f32], from: u64, shift: impl Fn(u64) -> f64) {
    let on = |tick: u64| (0.5 + shift((tick * TICK).max(from / TICK * TICK))).clamp(0., 1.);
    for (i, y) in out.iter().enumerate() {
        let n = from + i as u64;
        let (tick, part) = (n / TICK, (n % TICK + 1) as f64 / TICK as f64);
        let before = on(tick.saturating_sub(1));
        let want = before + (on(tick) - before) * part;
        assert!((*y as f64 - want).abs() < 1e-5, "frame {n}: {y} for {want}");
    }
}
/// Four beats that rise over a quarter of a beat and fall over the next.
const HILL: [(u64, f32, Shape); 3] = [(0, 0.5, LINE), (120, 1., LINE), (240, 0., LINE)];
fn hill(ticks: f64) -> f64 {
    match ticks {
        t if t < 120. => t / 120.,
        t if t < 240. => 1. - (t - 120.) / 60.,
        _ => -1.,
    }
}

#[test]
fn an_event_moves_a_mixer_setting_on_its_frames() -> Result<()> {
    let mut s = steady(3 * BEAT)?;
    edit(&mut s, 0, Op::Split(vec![LEAD + BEAT, LEAD + 2 * BEAT], None))?;
    // Holds its last value to the end of its event, and not a frame longer.
    let vol = |all: &[_], len| trace(&Param::Volume, 0.3, len, all);
    give(&mut s, 1, &[vol(&HILL, 240)])?;
    let in_middle = |n: u64| (BEAT..2 * BEAT).contains(&n);
    let ticks = |n: u64| (n - BEAT) as f64 / BEAT as f64 * PPQ as f64;
    let out = left(&render(&s)?);
    follows(&out, 0, |n| if in_middle(n) { 0.3 * hill(ticks(n)) } else { 0. });
    // Or starts over.
    let cut = [HILL[0], HILL[1], (200, 1. / 3., LINE)];
    let loops = Trace { loops: true, ..vol(&cut, 200) };
    give(&mut s, 1, std::slice::from_ref(&loops))?;
    let out = left(&render(&s)?);
    follows(&out, 0, |n| if in_middle(n) { 0.3 * hill(ticks(n) % 200.) } else { 0. });
    // At another tempo it takes another time, but not if it is in seconds.
    let seconds = Trace {
        seconds: true,
        ..vol(&[(0, 0.5, LINE), (6_000, 1., LINE), (12_000, 0., LINE)], 12_000)
    };
    let mut both = s.clone();
    give(&mut both, 0, &[seconds])?;
    both.bpm = 60.into();
    // The clips stay where they are in time, as audio does.
    let out = left(&render(&both)?);
    follows(&out, 0, |n| match n {
        n if n < BEAT => 0.3 * hill(n as f64 / 50.),
        n if n < 2 * BEAT => 0.3 * hill((ticks(n) / 2.) % 200.),
        _ => 0.,
    });
    // From any place in the song it is the same.
    let all = left(&render(&s)?);
    for start in [BEAT - 100, BEAT + 5_000, BEAT + 7_777, 2 * BEAT - 1] {
        let mut g = Graph::new(&s, start, false)?;
        let mut out = [[0.; 2]; BLOCK];
        for block in 0..20 {
            g.block(&mut out)?;
            for (i, f) in out.iter().enumerate().skip(if block > 0 { 0 } else { 32 }) {
                let at = start as usize + block * BLOCK + i;
                assert!((f[0] - all[at]).abs() < 1e-5, "{start} at {at}");
            }
        }
    }
    Ok(())
}

#[test]
fn curves_of_events_run_along_a_ramp_of_the_tempo() -> Result<()> {
    let mut s = steady(4 * BEAT)?;
    let four = Meter { at: 0, over: 4, under: 4 };
    let beat = |at: f64, bpm: f64, ramp| tempo::Point {
        at: tempo::parts(at),
        bpm: bpm.into(),
        ramp,
    };
    s.set_tempo_map(&[beat(0., 60., true), beat(4., 180., false)], &[four])?;
    let len = s.tracks[0].lane.clips[0].len;
    edit(&mut s, 0, Op::Split(vec![LEAD + 10_000], None))?;
    let t = Trace { loops: true, ..trace(&Param::Volume, 0.3, 480, &HILL) };
    give(&mut s, 1, &[t])?;
    let map = s.sections();
    let out = left(&render(&s)?);
    follows(&out[..len as usize], 0, |n| {
        if n < 10_000 {
            return 0.;
        }
        let beats = tempo::beat(&map, n as f64) - tempo::beat(&map, 10_000.);
        0.3 * hill((beats * PPQ as f64) % 480.)
    });
    Ok(())
}

#[test]
fn events_one_over_the_other_and_repeats_have_curves_of_their_own() -> Result<()> {
    // Repeats start the curve over, or go on in it.
    let mut s = steady(2 * BEAT)?;
    let vol = |all: &[_], len| trace(&Param::Volume, 0.3, len, all);
    edit(&mut s, 0, Op::Act(Operators { repeats: 3, ..Default::default() }))?;
    give(&mut s, 0, &[vol(&HILL, 240)])?;
    // Attacks have short fades, so that the level is looked at elsewhere.
    let check = |s: &Session, shift: &dyn Fn(u64) -> f64| -> Result<()> {
        let out = left(&render(s)?);
        for n in (200..2 * BEAT).step_by(500) {
            if (n % 16_000) < 100 || (n % 16_000) > 15_900 {
                continue;
            }
            let want = 0.5 + shift(n);
            let y = out[n as usize] as f64;
            assert!((y - want).abs() < 2e-3, "{n}: {y} {want}");
        }
        Ok(())
    };
    let ticks = |n: u64| n as f64 / BEAT as f64 * PPQ as f64;
    check(&s, &|n| 0.3 * hill(ticks(n % 16_000)))?;
    edit(&mut s, 0, Op::Carry(Change::Steady(true)))?;
    check(&s, &|n| 0.3 * hill(ticks(n)))?;
    // Written out, both sound as they did.
    for steady in [false, true] {
        edit(&mut s, 0, Op::Carry(Change::Steady(steady)))?;
        let mut flat = s.clone();
        flat.write_out(0, P, None)?;
        assert_eq!(flat.tracks[0].lane.clips[0].events().unwrap().len(), 3);
        let (a, b) = (render(&s)?, render(&flat)?);
        let worst = apart(&a, &b);
        assert!(worst < 1e-6, "{steady}: {worst}");
    }
    Ok(())
}

/// Level of the mixer in one rendering for another one without curves.
fn share(a: &[f32], b: &[f32], n: usize) -> Option<f32> {
    (b[n * 2].abs() > 0.02).then(|| a[n * 2] / b[n * 2])
}

#[test]
fn notes_add_up_on_a_setting_of_the_whole_track() -> Result<()> {
    use instruments::Kind as I;
    let mut s = phrase(&patch(I::Organ), &[(0, 48, 960, 100), (480, 55, 960, 100)])?;
    let plain = render(&s)?;
    let up = trace(&Param::Volume, 0.2, 960, &[(0, 0.5, LINE), (960, 1., LINE)]);
    let down = trace(&Param::Volume, -0.1, 480, &[(0, 1., LINE)]);
    let ring = s.tracks[0].rings_on();
    let notes = |s: &mut Session, all: [Carry; 2]| {
        let q = s.tracks[0].lane.sequence.as_mut().unwrap();
        q.notes.iter_mut().zip(all).for_each(|(n, c)| n.expression.carry = c);
    };
    notes(&mut s, [carry(std::slice::from_ref(&up)), carry(&[down])]);
    s.check_whole()?;
    let out = render(&s)?;
    let mut seen = 0;
    for n in (100..plain.len() / 2 - 100).step_by(37) {
        let Some(y) = share(&out, &plain, n) else { continue };
        let at = n as u64;
        // A note counts until the instrument has rung out after its key.
        let mut shift = 0.;
        if at < 2 * BEAT + ring {
            shift += 0.2 * (at as f32 / (2 * BEAT) as f32).min(1.);
        }
        if (BEAT..3 * BEAT + ring).contains(&at) {
            shift -= 0.1;
        }
        let edges = [0, BEAT, 2 * BEAT + ring, 3 * BEAT + ring];
        if edges.iter().any(|e| (*e..e + 32).contains(&at)) {
            continue;
        }
        seen += 1;
        assert!((y - 2. * (0.5 + shift)).abs() < 2e-3, "{n}: {y} {shift}");
    }
    assert!(seen > 500, "{seen}");
    // The sum stays inside the range.
    let far = trace(&Param::Volume, 1., 480, &[(0, 1., LINE)]);
    notes(&mut s, [carry(std::slice::from_ref(&far)), carry(std::slice::from_ref(&far))]);
    let out = render(&s)?;
    let y = share(&out, &plain, 30_011).or(share(&out, &plain, 30_023)).unwrap();
    assert!((y - 2.).abs() < 1e-3, "{y}");
    // Muted notes bring nothing, and neither does a note without curves.
    notes(&mut s, [Carry::default(); 2]);
    assert!(render(&s)? == plain);
    Ok(())
}

#[test]
fn every_voice_has_the_curves_of_its_own_note() -> Result<()> {
    use instruments::Kind as I;
    for (kind, id) in [
        (I::Polysynth, "filter.cutoff"),
        (I::Wavetable, "osc1.position"),
        (I::Fm, "op2.ratio"),
        (I::Sampler, "filter.cutoff"),
    ] {
        let to = setting(kind, id);
        assert!(modulation::per_voice(&to), "{id}");
        let pitch = Param::Voice(Place::Tune);
        let p = patch(kind);
        // Other curves for every key: one in seconds, one that loops.
        let sets = [
            carry(&[
                trace(&to, 0.4, 700, &[(0, 0., LINE), (700, 1., LINE)]),
                trace(&pitch, 0.1, 100, &[(0, 0.5, LINE), (100, 0.9, HOLD)]),
            ]),
            carry(&[Trace {
                seconds: true,
                ..trace(&to, -0.5, 9_000, &[(0, 1., LINE), (9_000, 0.2, LINE)])
            }]),
            carry(&[Trace {
                loops: true,
                ..trace(&to, 0.3, 90, &[(0, 1., LINE), (90, 0., LINE)])
            }]),
        ];
        let build = |notes: &[(u32, u8, u32, u8)]| {
            let mut s = phrase(&p, notes)?;
            for n in &mut s.tracks[0].lane.sequence.as_mut().unwrap().notes {
                let which = CHORD.iter().position(|c| c.1 == n.key).unwrap();
                n.expression.carry = sets[which];
            }
            Ok(s)
        };
        let d = separate(id, build)?;
        assert!(d < 2e-4, "{kind:?}: {d}");
        let plain = render(&phrase(&p, &CHORD)?)?;
        assert!(apart(&render(&build(&CHORD)?)?, &plain) > 0.01, "{kind:?}");
    }
    Ok(())
}

/// The setting of a voice, and of the track, is where its automation would put
/// it, among modulators that move it too.
#[test]
fn a_note_moves_a_setting_as_a_curve_of_the_track_does() -> Result<()> {
    use instruments::Kind as I;
    let cutoff = setting(I::Polysynth, "filter.cutoff");
    let gain = Param::Module {
        module: 9,
        kind: sound::Kind::Gain,
        param: 0,
    };
    let mut base = phrase(&patch(I::Polysynth), &[(0, 45, 960, 110)])?;
    let mut m = sound::Module::new(sound::Kind::Gain);
    m.id = 9;
    base.tracks[0].lane.sound.modules = vec![m];
    base.tracks[0].lane.sound.enabled = true;
    let lfo = |s: &mut Session, to: &Param| -> Result<()> {
        let m = Modulator::new(Kind::Lfo, Home::Track).with(&[("Rate", 3.)]);
        on(s, m, &[(to.clone(), 0.1)])?;
        Ok(())
    };
    for to in [&cutoff, &gain] {
        let rest = read(&base, TRACK, to).unwrap().min(0.6);
        let line = |by: f32| pts(&[(0, rest, LINE), (2 * BEAT, rest + by, LINE)]);
        let mut a = base.clone();
        store(&mut a, TRACK, to, line(0.05))?;
        lfo(&mut a, to)?;
        let up = trace(to, 0.2, 960, &[(0, 0.5, LINE), (960, 1., LINE)]);
        let q = a.tracks[0].lane.sequence.as_mut().unwrap();
        q.notes[0].expression.carry = carry(&[up]);
        // The curve alone goes as far as both did together.
        let mut b = base.clone();
        store(&mut b, TRACK, to, line(0.25))?;
        lfo(&mut b, to)?;
        let mut without = base.clone();
        store(&mut without, TRACK, to, line(0.05))?;
        lfo(&mut without, to)?;
        let len = 3 * BEAT as usize;
        let (x, y, z) = (render(&a)?, render(&b)?, render(&without)?);
        let near = apart(&x[..len], &y[..len]);
        let far = apart(&x[..len], &z[..len]);
        assert!(near < 5e-3 && far > near * 10., "{to:?}: {near} {far}");
        // It is no automation and no modulator of the track.
        assert_eq!(curves(&a, TRACK).len(), 1);
        assert_eq!(a.tracks[0].lane.modulation.list.len(), 1);
    }
    Ok(())
}

/// What notes and events can carry, for any setting of the track that takes it.
pub(super) fn spread(s: &mut Session, from: usize) -> Result<usize> {
    let mut n = from;
    let mut done = 0;
    for i in 0..s.tracks.len() {
        let owner = Owner::Track(i);
        let all: Vec<Param> = list(s, owner)
            .into_iter()
            .filter(|p| refusal(s, owner, p).is_none())
            .collect();
        if all.is_empty() {
            continue;
        }
        // A few settings, each of them for several notes.
        let some: Vec<_> = (0..12).map(|k| all[(from * 31 + k * 17) % all.len()].clone()).collect();
        let next = |n: &mut usize| {
            *n += 1;
            let mut out: Vec<Trace> = vec![];
            for k in 0..*n % 4 {
                let to = &some[(*n * 5 + k) % some.len()];
                if out.iter().any(|t| t.to == *to) {
                    continue;
                }
                out.push(Trace {
                    seconds: (*n + k).is_multiple_of(3),
                    loops: (*n + k).is_multiple_of(2),
                    ..trace(
                        to,
                        if n.is_multiple_of(2) { 0.4 } else { -0.3 },
                        150 + *n as u64 % 700,
                        &[(0, 0.5, Shape::smooth(0.4)), (70, 0.9, LINE), (140, 0.1, HOLD)],
                    )
                });
            }
            Carry::new(out, n.is_multiple_of(5)).unwrap()
        };
        let l = &mut s.tracks[i].lane;
        for x in l.sequence.iter_mut().flat_map(|q| &mut q.notes) {
            x.expression.carry = next(&mut n);
            done += usize::from(!x.expression.carry.is_empty());
        }
        if s.tracks[i].sequence().is_ok() {
            continue;
        }
        let l = &s.tracks[i].lane;
        let mut places: Vec<takes::Place> = (0..l.clips.len()).map(takes::Place::Clip).collect();
        let slots = l.slots.as_ref().map_or(0, Vec::len);
        places.extend((0..slots).map(takes::Place::Slot));
        for p in places {
            let l = &s.tracks[i].lane;
            let c = match p {
                takes::Place::Clip(j) => l.clips.get(j),
                takes::Place::Slot(j) => l.slot(j),
            };
            let count = c.and_then(Clip::events).map_or(1, <[Clip]>::len);
            for k in 0..count {
                let op = Op::Carry(Change::All(next(&mut n)));
                done += usize::from(s.edit_events(i, p, &[k], &op, &Progress::default()).is_ok());
                if n.is_multiple_of(3) {
                    let ops = Operators { repeats: 3, chance: 80, ..Default::default() };
                    let _ = s.edit_events(i, p, &[k], &Op::Act(ops), &Progress::default());
                }
            }
        }
    }
    s.check_whole()?;
    Ok(done)
}

#[test]
fn carried_curves_sound_the_same_on_any_number_of_threads() -> Result<()> {
    let (mut heard, mut done) = (0, 0);
    for seed in 1..=if SLOW { 3 } else { 24 } {
        let mut s = any(seed)?;
        done += spread(&mut s, seed as usize)?;
        let frames = if SLOW { 12_000 } else { 90_000 };
        heard += usize::from(assert_same(&s, seed, frames, 1)?);
    }
    let mut s = busy()?;
    done += spread(&mut s, 3)?;
    let frames = if SLOW { 30_000 } else { 500_000 };
    heard += usize::from(assert_same(&s, 3, frames, 1)?);
    assert!(heard > 1 && done > 20, "{heard} {done}");
    Ok(())
}

#[test]
fn carried_curves_sound_the_same_live_and_exported() -> Result<()> {
    let dir = tempdir()?;
    for seed in if SLOW { 91..92 } else { 90..104 } {
        let mut s = match seed {
            90 => busy()?,
            91..=95 => any(seed)?,
            _ => made(seed, 30)?.0,
        };
        spread(&mut s, seed as usize)?;
        let mut files = vec![];
        for threads in [1, 2, 3, 4, 8] {
            let path = dir.path().join(format!("{seed}-{threads}.wav"));
            pool::FORCED.set(threads);
            let all = mastering::Options::default();
            let made = mastering::render(&s, &path, all, &mastering::Progress::default());
            pool::FORCED.set(0);
            made?;
            files.push(std::fs::read(path)?);
        }
        assert!(files.iter().all(|f| *f == files[0]), "seed {seed}");
        let file = WavReader::open(dir.path().join(format!("{seed}-1.wav")))?;
        let file: Vec<f32> = file.into_samples::<f32>().collect::<Result<_, _>>()?;
        for threads in [1, 3, 8] {
            pool::FORCED.set(threads);
            let (mut p, mut out) = Playback::simulated_mix(&s, 0, false)?;
            let mut live: Vec<f32> = vec![];
            while live.len() < file.len() {
                out.waits(500);
                live.extend(out.frames(500).as_flattened());
            }
            pool::FORCED.set(0);
            p.stop()?;
            // What is louder than a device can play is cut there, but not in a file.
            let apart = file.iter().zip(&live).position(|(a, b)| a.clamp(-1., 1.) != *b);
            assert_eq!(apart, None, "seed {seed}, {threads} threads");
        }
        let path = dir.path().join(format!("{seed}.tcs"));
        s.save(&path, false)?;
        assert!(render(&Session::open(&path)?)? == render(&s)?, "seed {seed}");
    }
    Ok(())
}

/// A slot that is launched plays the curves of its events from the launch, by
/// the tempo it was launched at.
#[test]
fn a_launched_clip_brings_the_curves_of_its_events() -> Result<()> {
    let mut s = steady(BEAT)?;
    edit(&mut s, 0, Op::Split(vec![LEAD + BEAT / 2], None))?;
    give(&mut s, 1, &[trace(&Param::Volume, 0.3, 240, &HILL)])?;
    let slot = s.tracks[0].lane.for_slot(&s.tracks[0].lane.clips[0]);
    s.tracks[0].lane.clips = vec![Clip::blank()];
    s.set_launch_quantum(Quantum::Off);
    s.put_slot(0, 0, Some(slot))?;
    let mut rig = Rig::new(&s, 0, false)?;
    rig.run(5_000)?;
    rig.send(Command::Press(0, 0));
    rig.run(4 * BEAT)?;
    let events = rig.events();
    let from = events[0].frame;
    // Every round of a loop has them again.
    for n in (from + 300..4 * BEAT).step_by(100) {
        let at = (n - from) % BEAT;
        if at < 32 || (BEAT / 2..BEAT / 2 + 32).contains(&at) {
            continue;
        }
        let shift = match at.checked_sub(BEAT / 2) {
            Some(gone) => 0.3 * hill(gone as f64 / 50.),
            None => 0.,
        };
        let y = rig.heard[n as usize] as f64;
        assert!((y - 0.5 - shift).abs() < 2e-3, "{n}: {y} {shift}");
    }
    // What is captured sounds like it.
    let len = 4 * BEAT;
    rig.heard.truncate(len as usize);
    s.capture_laps(&events, len, false)?;
    let mix = render(&s)?;
    for (n, x) in rig.heard.iter().enumerate().skip(from as usize + 300) {
        let y = mix.get(n * 2).copied().unwrap_or(0.);
        assert!((x - y).abs() < 1e-3, "frame {n}: {x} {y}");
    }
    Ok(())
}

#[test]
fn carried_curves_take_nothing_from_the_heap() -> Result<()> {
    use instruments::Kind as I;
    let mut out = [[0.; 2]; BLOCK];
    // While a clip runs on, notes with curves are struck all the time. What
    // gets ready where a clip begins is there with any modulator of a voice.
    let notes: Vec<_> = (0..60).map(|i| (i * 30, 40 + i as u8 % 30, 100, 100)).collect();
    for kind in [I::Polysynth, I::Sampler, I::Drums] {
        let mut s = phrase(&patch(kind), &notes)?;
        assert!(spread(&mut s, 5)? > 30);
        let mut graph = Graph::new(&s, 0, false)?;
        for _ in 0..4 {
            graph.block(&mut out)?;
        }
        let taken = device_tests::allocations(|| {
            for _ in 0..700 {
                graph.block(&mut out).unwrap();
            }
        });
        assert_eq!(taken, 0, "{kind:?}");
    }
    let mut s = busy()?;
    spread(&mut s, 1)?;
    let mut graph = Graph::new(&s, 0, false)?;
    let taken = device_tests::allocations(|| {
        for _ in 0..400 {
            graph.block(&mut out).unwrap();
        }
    });
    assert_eq!(taken, 0);
    Ok(())
}

/// Curves that stay in the middle change nothing, whatever they are for.
#[test]
fn still_curves_change_nothing() -> Result<()> {
    for seed in 1..=if SLOW { 2 } else { 8 } {
        let mut s = any(seed)?;
        // A fader that something moves comes behind the room of its track, and
        // one that rests ahead of it, which is another sound if the track is
        // panned. So those are moved in both, by a curve that stands still.
        for i in 0..s.tracks.len() {
            let (l, owner) = (&s.tracks[i].lane, Owner::Track(i));
            let still = curves(&s, owner).iter().all(|c| c.param != Param::Volume);
            if l.send > 0. && l.pan != 0. && still {
                let v = read(&s, owner, &Param::Volume).unwrap();
                store(&mut s, owner, &Param::Volume, pts(&[(0, v, LINE)]))?;
            }
        }
        let mut with = s.clone();
        for i in 0..with.tracks.len() {
            let flat = trace(&Param::Volume, 1., 480, &[(0, 0.5, LINE)]);
            for n in with.tracks[i].lane.sequence.iter_mut().flat_map(|q| &mut q.notes) {
                n.expression.carry = carry(std::slice::from_ref(&flat));
            }
        }
        let (a, b) = (render(&s)?, render(&with)?);
        assert!(apart(&a, &b) < 1e-4, "seed {seed}: {}", apart(&a, &b));
    }
    Ok(())
}

/// What 500 notes with curves cost, beside the same notes without any and with
/// a modulator that does the same to all of them.
#[test]
#[ignore = "measures the speed of notes with curves"]
fn hundreds_of_notes_with_curves_are_quick() -> Result<()> {
    use crate::audio::event_tests::timed;
    let cutoff = setting(instruments::Kind::Polysynth, "filter.cutoff");
    let notes: Vec<_> = (0..500u32)
        .map(|i| (i / 4 * 15, 40 + (i % 4 * 5 + i / 4 % 3) as u8, 60, 90))
        .collect();
    let base = phrase(&patch(instruments::Kind::Polysynth), &notes)?;
    let mut all = vec![];
    for (name, to) in [
        ("none", vec![]),
        ("one for every voice", vec![cutoff.clone()]),
        ("one for the track", vec![Param::Volume]),
        ("both", vec![cutoff.clone(), Param::Volume]),
        ("none, but a modulator in every voice", vec![]),
    ] {
        let mut s = base.clone();
        if name.ends_with("voice") && to.is_empty() {
            // Moves the filter all the time, as the curves do.
            let own = Modulator::new(Kind::Adsr, Home::Instrument).with(&[("Attack", 400.)]);
            on(&mut s, own, &[(cutoff.clone(), 0.4)])?;
        }
        let q = s.tracks[0].lane.sequence.as_mut().context("no notes")?;
        for (i, n) in q.notes.iter_mut().enumerate() {
            let top = i as f32 / 500.;
            let one = |to| trace(to, 0.4, 60, &[(0, 0.5, LINE), (30, top, LINE), (60, 0.5, LINE)]);
            let traces: Vec<Trace> = to.iter().map(one).collect();
            n.expression.carry = carry(&traces);
        }
        let ready = timed(9, || Graph::new(&s, s.end() / 2, true).map(drop))?;
        let round = || -> Result<f64> {
            let mut graph = Graph::new(&s, 0, true)?;
            let mut out = [[0.; 2]; BLOCK];
            let blocks = s.end() as usize / BLOCK;
            let began = std::time::Instant::now();
            for _ in 0..blocks {
                graph.block(&mut out)?;
            }
            Ok(began.elapsed().as_secs_f64() * 1e6 / blocks as f64)
        };
        let mut each: Vec<f64> = (0..9).map(|_| round()).collect::<Result<_>>()?;
        each.sort_by(f64::total_cmp);
        println!("500 notes, curves: {name}: ready in {ready:.2} ms, a block of {BLOCK} in {:.2} us", each[4]);
        all.push(each[4]);
    }
    // Curves in the voices cost what a modulator there does.
    assert!(all[1] < all[4] * 1.5 + 20. && all[2] < all[0] * 1.5 + 400., "{all:?}");
    Ok(())
}

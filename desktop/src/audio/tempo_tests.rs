// SPDX-License-Identifier: GPL-3.0-or-later
//! Projects whose tempo and meter change on the way: everything is where the
//! map says, live and exported, on any number of threads.
use super::{
    device_tests::allocations,
    graph_tests::{assert_same, newer, song},
    *,
};
use session::{
    tempo::{parts, Meter, Point},
    Sequence, Voice,
};

mod readers;

/// Without optimization there is only time for a few of them.
const SLOW: bool = cfg!(debug_assertions);

fn point(beat: f64, bpm: f64, ramp: bool) -> Point {
    Point {
        at: parts(beat),
        bpm: bpm.into(),
        ramp,
    }
}
fn meter(beat: f64, over: u8, under: u8) -> Meter {
    Meter {
        at: parts(beat),
        over,
        under,
    }
}
/// Up, down again quickly, a jump, and one more slow ramp to the end.
fn curve() -> [Point; 5] {
    [
        point(0., 96.5, true),
        point(1.5, 171.25, true),
        point(2.25, 60.75, false),
        point(3., 133.33, true),
        point(6., 88., false),
    ]
}
/// A song of the tests for threads, with everything in it, on a curve that
/// looks random and is the same in every run.
fn winding(seed: u64) -> Result<Session> {
    // Every second one has what came with the later devices as well.
    let mut s = if seed.is_multiple_of(2) {
        newer(seed)?
    } else {
        song(seed)?
    };
    let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut dice = |n: u64| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x >> 16) % n
    };
    let mut points = vec![];
    let mut beat = 0.;
    for _ in 0..4 + dice(4) {
        let bpm = 50. + dice(20_000) as f64 / 100.;
        points.push(point(beat, bpm, dice(3) > 0));
        beat += 0.2 + dice(150) as f64 / 100.;
    }
    let (over, under) = (1 + dice(12) as u8, [4, 8, 16][dice(3) as usize]);
    let bar = over as f64 * 4. / under as f64;
    let meters = [meter(0., over, under), meter(bar, 1 + dice(7) as u8, 8)];
    s.retime(&points, &meters)?;
    s.refit_audio()?;
    s.check_whole()?;
    Ok(s)
}

#[test]
fn any_project_on_a_curve_sounds_the_same_on_any_number_of_threads() -> Result<()> {
    let (mut heard, mut flows, mut kept) = (0, 0, 0);
    for seed in 1..=if SLOW { 3 } else { 14 } {
        let s = winding(seed)?;
        let clips = || s.tracks.iter().flat_map(|t| &t.lane.clips);
        flows += clips().filter(|c| c.flow.is_some()).count();
        kept += clips().filter(|c| c.elastic.is_some()).count();
        heard += assert_same(&s, seed, if SLOW { 7_000 } else { 30_000 }, 1)? as usize;
    }
    assert!(heard > 0 && flows > 0);
    assert!(SLOW || heard > 8 && kept > 0, "{heard} {flows} {kept}");
    Ok(())
}

/// Three tracks of keys with note effects, a patch and delays in time.
fn keys() -> Result<Session> {
    let mut s = Session::default();
    let mut seq = Sequence::new(120, 4);
    for i in 0..60 {
        seq.toggle(i * 120, 40 + (i % 24) as u8, 100, 90)?;
    }
    seq.fx = session::notefx::Chain(vec![
        session::notefx::Device::new(session::notefx::Kind::Arpeggiator),
        session::notefx::Device::new(session::notefx::Kind::Echo),
    ]);
    for _ in 0..3 {
        let mut t = session::sequence_track("Keys".into(), seq.clone(), Voice::Saw, 20, &[])?;
        t.lane
            .sound
            .insert(None, sound::Module::new(sound::Kind::Echo))?;
        t.lane.modular = modular::Patch::preset(1);
        t.lane.fx = Fx::Delay;
        s.tracks.push(t);
    }
    s.retime(&curve(), &[meter(0., 5, 8)])?;
    assert!(s.tracks.iter().all(|t| t.flows()));
    Ok(s)
}

/// The mix as the device gets it, and as a file has it.
#[test]
fn a_curve_sounds_the_same_live_and_exported() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut heard = 0;
    for seed in 21..if SLOW { 22 } else { 29 } {
        // Those with everything are too slow to begin in time without
        // optimization.
        let mut s = if SLOW { keys()? } else { winding(seed)? };
        // Slots and randomness belong to a performance. Limits are for files.
        s.tracks.iter_mut().for_each(|t| t.lane.slots = None);
        for l in s.tracks.iter_mut().map(|t| &mut t.lane) {
            l.volume *= 0.04;
        }
        let write = |s: &Session, name: String| -> Result<Vec<f32>> {
            let path = dir.path().join(name);
            let all = mastering::Options::default();
            mastering::render(s, &path, all, &mastering::Progress::default())?;
            let mut file = hound::WavReader::open(&path)?;
            let spec = file.spec();
            assert_eq!((spec.sample_rate, spec.bits_per_sample), (RATE, 32));
            Ok(file.samples::<f32>().collect::<Result<_, _>>()?)
        };
        let peak = |file: &[f32]| file.iter().fold(0f32, |m, x| m.max(x.abs()));
        let mut file = write(&s, format!("{seed}.wav"))?;
        // Chance may build a patch that is loud by nature, such as one over a
        // wave. The master brings it below what a file is limited to.
        if peak(&file) >= 1. {
            s.master *= 0.5 / peak(&file);
            file = write(&s, format!("{seed} lower.wav"))?;
        }
        for threads in [1, 3] {
            pool::FORCED.set(threads);
            let (mut p, mut out) = Playback::simulated_mix(&s, 0, false)?;
            let mut live: Vec<f32> = vec![];
            while live.len() < file.len() {
                out.waits(500);
                live.extend(out.frames(500).as_flattened());
            }
            pool::FORCED.set(0);
            p.stop()?;
            let loud = peak(&file);
            assert!(loud < 1., "seed {seed} is limited");
            heard += usize::from(loud > 1e-3);
            let apart = file.iter().zip(&live).position(|(a, b)| a != b);
            assert_eq!(apart, None, "seed {seed}, {threads} threads");
        }
    }
    assert!(heard > 1);
    Ok(())
}

/// One short sound for each kind of thing that has a place, on a beat each.
#[test]
fn notes_clips_and_loops_are_on_their_beats_to_the_frame() -> Result<()> {
    let mut s = Session::default();
    let mut seq = Sequence::new(120, 2);
    for i in 0..16 {
        seq.toggle(i * session::sequence::PPQ / 2, 60, 60, 127)?;
    }
    s.tracks.push(session::sequence_track(
        "Notes".into(),
        seq,
        Voice::Saw,
        0,
        &[],
    )?);
    let tick = session::create("Tick".into(), |w| {
        for n in 0..200 {
            let x = if n == 0 { 1. } else { 0. };
            w.write_sample(x)?;
            w.write_sample(x)?;
        }
        Ok(())
    })?;
    let mut ticks = tick.clone();
    let clip = tick.lane.clips[0].clone();
    let at = |i: u32| i as f64 * 0.375;
    ticks.lane.clips = (0..16)
        .map(|i| session::Clip {
            start: (at(i) * 24_000.) as u64,
            ..clip.clone()
        })
        .collect();
    ticks.lane.volume = 1.;
    s.tracks.push(ticks);
    s.add_flag(72_000, "Here")?;
    s.cycle = Some((24_000, 96_000));
    s.retime(&curve(), &[meter(0., 7, 8), meter(3.5, 4, 4)])?;
    let map = s.sections();
    let frame = |beat: f64| tempo::frame(&map, beat);
    for i in 0..16 {
        assert_eq!(s.tracks[1].lane.clips[i as usize].start, frame(at(i)));
    }
    assert_eq!(s.cues[0].frame, frame(3.));
    assert_eq!(s.cycle_range(), (frame(1.), frame(4.)));
    // A whole second of audio is one, wherever it stands.
    assert!(s.tracks[1].lane.clips.iter().all(|c| c.len == 200));
    // What is heard has them there as well: a single loud frame each.
    let (notes, clips) = (s.tracks[0].clone(), s.tracks[1].clone());
    s.tracks = vec![clips];
    let out = super::tests::render(&s)?;
    let loud: Vec<u64> = out
        .chunks_exact(2)
        .enumerate()
        .filter(|(_, x)| x[0].abs() > 0.3)
        .map(|(n, _)| n as u64)
        .collect();
    let want: Vec<u64> = (0..16).map(|i| frame(at(i))).collect();
    assert_eq!(loud, want);
    // Notes start where they are struck, out of silence at first.
    s.tracks = vec![notes];
    s.tracks[0].lane.clips[0].start = 0;
    let flow = s.tracks[0].lane.clips[0].flow.clone().context("no flow")?;
    for i in 0..16 {
        assert_eq!(flow.frame(f64::from(i) * 240.), frame(f64::from(i) / 2.));
    }
    // From the middle of the song everything is the same.
    let whole = super::tests::render(&s)?;
    let from = frame(3.);
    let mut g = Graph::new(&s, 0, false)?;
    let (mut again, mut block) = (vec![], [[0.; 2]; BLOCK]);
    loop {
        let n = g.block(&mut block)?;
        again.extend_from_slice(block[..n].as_flattened());
        if n < BLOCK {
            break;
        }
    }
    assert!(whole[from as usize..] == again[from as usize..whole.len()]);
    Ok(())
}

#[test]
fn clicks_follow_ramps_and_meters() -> Result<()> {
    let mut s = Session::default();
    s.retime(
        &curve(),
        &[
            meter(0., 3, 8),
            meter(1.5, 5, 16),
            meter(2.75, 3, 2),
            meter(8.75, 4, 4),
        ],
    )?;
    let map = s.sections();
    let mut click = click::Click::new(&s, false);
    click.on = true;
    let mut out = vec![[0f32; 2]; tempo::frame(&map, 16.) as usize];
    for (i, part) in out.chunks_mut(333).enumerate() {
        click.add(i as u64 * 333, part);
    }
    // Every click begins at zero and rises at once.
    let quiet = |n: usize| n == 0 || out[n - 1][0] == 0.;
    let found: Vec<u64> = (0..out.len() - 1)
        .filter(|n| out[*n][0] == 0. && out[n + 1][0] != 0. && quiet(*n))
        .map(|n| n as u64)
        .collect();
    let mut want = vec![];
    let bars = [
        (0., 0.5, 3),
        (1.5, 0.25, 5),
        (2.75, 2., 3),
        (8.75, 1., 4),
        (12.75, 1., 4),
    ];
    for (at, unit, count) in bars {
        want.extend((0..count).map(|i| (tempo::frame(&map, at + unit * i as f64), i == 0)));
    }
    want.retain(|w| w.0 + 1 < out.len() as u64);
    // Beats of a fast ramp come closer than a click is long, so some start on
    // the sound of the last one. All that start in silence are on a beat.
    let places: Vec<u64> = want.iter().map(|w| w.0).collect();
    assert!(
        found.iter().all(|f| places.contains(f)),
        "{found:?} {places:?}"
    );
    assert!(found.len() + 3 >= places.len(), "{found:?} {places:?}");
    // The first of a bar is the higher and louder one.
    for (at, first) in want {
        let part = &out[at as usize..(at as usize + 500).min(out.len())];
        let peak = part.iter().fold(0f32, |m, y| m.max(y[0].abs()));
        assert_eq!(peak > 0.28, first, "{at}: {peak}");
    }
    // The count-in is one bar of what comes, in its meter and tempo.
    let at = tempo::frame(&map, 2.75);
    let left = (3. * 2. * 60. * RATE as f64 / map[tempo_at(&map, at)].speed(at as f64)) as u64;
    let mut count = vec![[0f32; 2]; left as usize];
    assert_eq!(click.count(at, left, &mut count), left as usize);
    let peaks: Vec<f32> = count
        .chunks(count.len() / 3)
        .take(3)
        .map(|c| c[..600].iter().fold(0f32, |m, y| m.max(y[0].abs())))
        .collect();
    assert!(
        peaks[0] > 0.28 && peaks[1] < 0.28 && peaks[2] < 0.28,
        "{peaks:?}"
    );
    Ok(())
}
fn tempo_at(map: &[session::Section], frame: u64) -> usize {
    map.partition_point(|s| s.frame <= frame) - 1
}

#[test]
fn a_curve_plays_without_allocating() -> Result<()> {
    let s = keys()?;
    let mut g = Graph::new(&s, 0, false)?;
    let mut click = click::Click::new(&s, false);
    click.on = true;
    let (mut out, mut at) = ([[0.; 2]; BLOCK], 0);
    let mut heard = 0f32;
    for round in 0..500 {
        let count = allocations(|| {
            let n = g.block(&mut out).unwrap();
            click.add(at, &mut out[..n]);
            at += n as u64;
        });
        heard = out.iter().fold(heard, |m, y| m.max(y[0].abs()));
        // A clip gets its voices and its part of the file as it begins.
        assert!(count == 0 || round < 2, "{count} in block {round}");
    }
    assert!(heard > 0.01);
    // Nor does the device's callback, at its own speed and a little beside it.
    let (mut p, mut out) = Playback::simulated(&s, 0, false, RATE)?;
    let mut data = [0f32; 960];
    for round in 0..60 {
        p.steer([0., 0.002, -0.003][round % 3]);
        out.waits(600);
        let count = allocations(|| out.fill(&mut data));
        assert_eq!(count, 0, "in callback {round}");
    }
    p.stop()?;
    Ok(())
}

/// Seconds that a device would tell, over a long and winding way.
#[test]
fn long_ramps_end_exactly_where_their_integral_does() -> Result<()> {
    let mut s = Session::default();
    s.retime(
        &[
            point(0., 60., true),
            point(400., 240., true),
            point(900., 33.3, false),
        ],
        &[meter(0., 4, 4)],
    )?;
    let map = s.sections();
    let minutes = |a: f64, b: f64, beats: f64| beats * (b / a).ln() / (b - a);
    let first = minutes(60., 240., 400.) * 60. * RATE as f64;
    let second = minutes(240., 33.3, 500.) * 60. * RATE as f64;
    assert_eq!(map[1].frame, first.round() as u64);
    assert_eq!(map[2].frame, (first + second).round() as u64);
    // Small steps add up to the same place, so nothing drifts.
    let mut sum = 0.;
    let step = 1. / 256.;
    for i in 0..400 * 256 {
        // The parabola rule over 60 / tempo.
        let slow = |b: f64| 60. * RATE as f64 / (60. + 180. * b / 400.);
        let b = i as f64 * step;
        sum += step / 6. * (slow(b) + 4. * slow(b + step / 2.) + slow(b + step));
    }
    assert!((sum - first).abs() < 1e-3, "{sum} {first}");
    Ok(())
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! Clips of audio that hold several events, as everybody who reads them has
//! them: the engine on any number of threads, live and exported, bounces,
//! joins, samplers, ranges of time and other tracks.
use super::{graph_tests::assert_same, tests::render, *};
use session::{
    bounce::{Order, Tail, What},
    clips::Looping,
    edits::Cut,
    elastic::Edit,
    events::{sample::busy, Cross, Op, Reel, LEAD},
    join::Pieces,
    level::Fade,
    stretch::Progress,
    takes::Place,
    Clip,
};
use std::path::Path;

/// Without optimization there is only time for a few of them.
const SLOW: bool = cfg!(debug_assertions);

struct Dice(u64);
impl Dice {
    fn of(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) % n.max(1)
    }
    fn within(&mut self, a: i64, b: i64) -> i64 {
        a + self.of((b - a) as u64) as i64
    }
}
fn sound(i: u64, seed: u64) -> f32 {
    let t = i as f64 / RATE as f64;
    let tone = (t * (190. + 70. * seed as f64) * std::f64::consts::TAU).sin() * 0.12;
    let click = (-((i % 5_000) as f64) / 200.).exp();
    (tone + ((i * (7 + seed)) % 199) as f64 / 900. * click) as f32
}
/// One of the edits, with whatever numbers come.
fn anything(d: &mut Dice, zero: u64, len: u64) -> Op {
    let shape = [Fade::Linear, Fade::Power, Fade::Smooth][d.of(3) as usize];
    let cross = (d.of(2) == 0).then(|| Cross {
        len: 200 + d.of(2_000),
        shape,
    });
    let grid = [0.25, 0.5, 1.][d.of(3) as usize];
    match d.of(26) {
        0 => Op::Move(d.within(-6_000, 6_000)),
        1 => Op::Trim {
            left: d.of(2) == 0,
            by: d.within(-4_000, 4_000),
        },
        2 => Op::Slide(d.within(-5_000, 5_000)),
        3..=5 => {
            let cuts = (0..1 + d.of(4)).map(|_| zero + d.of(len)).collect();
            Op::Split(cuts, cross)
        }
        6 => Op::Slice(Cut::Grid(grid), cross),
        7 => Op::Slice(Cut::Onsets, cross),
        8 => Op::Duplicate,
        9 => Op::Delete {
            close: d.of(2) == 0,
        },
        10 => Op::Gain(0.5 + d.of(100) as f32 / 100.),
        11 => Op::Pan(d.within(-100, 100) as f32 / 100.),
        12 => Op::Mute(None),
        13 => Op::Swap,
        14 => Op::Shuffle(d.of(1 << 40)),
        15 => Op::Shift(d.of(2) == 0),
        16 => Op::Quantize {
            grid,
            strength: d.of(101) as u8,
        },
        17 => Op::Stretch {
            left: d.of(2) == 0,
            by: d.within(-2_000, 2_000),
        },
        18 => Op::Even,
        19 => Op::Cross(cross.unwrap_or_default()),
        20 => Op::Fade {
            out: d.of(2) == 0,
            len: d.of(3_000),
            shape,
        },
        21 => Op::Join,
        22 => Op::Print,
        23 => Op::Warp(vec![Edit::Reverse]),
        24 => Op::Warp(vec![Edit::Pitch(d.within(-500, 500) as i32)]),
        _ => Op::Normalize {
            loudness: false,
            target: -9.,
        },
    }
}
/// Tracks with a few clips each, after some edits of all kinds. Tells which
/// ones took place.
pub(super) fn made(seed: u64, steps: usize) -> Result<(Session, usize)> {
    let mut d = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let quiet = Progress::default();
    let mut s = Session {
        master: 0.8,
        ..Session::default()
    };
    for i in 0..2 + d.of(2) {
        let mut t = session::create(format!("T{i}"), |w| {
            for n in 0..90_000 {
                w.write_sample(sound(n, i))?;
                w.write_sample(sound(n + 50, i))?;
            }
            Ok(())
        })?;
        t.lane.volume = 0.7;
        let one = t.lane.clips[0].clone();
        t.lane.clips = (0..2)
            .map(|k| Clip {
                start: k * 46_000 + d.of(3_000),
                offset: d.of(30_000),
                len: 24_000 + d.of(18_000),
                ..one.clone()
            })
            .collect();
        s.tracks.push(t);
    }
    let mut done = 0;
    for _ in 0..steps {
        let i = d.of(s.tracks.len() as u64) as usize;
        let j = d.of(s.tracks[i].lane.clips.len() as u64) as usize;
        let clips = s.tracks[i].lane.clips.len();
        match d.of(16) {
            0 if clips < 5 => {
                let _ = s.loop_clips(&[(i, j)], Looping::Shown);
                let end = s.tracks[i].lane.clips[j].end() + d.of(20_000);
                let _ = s.resize_clips(&[(i, j)], false, end as i64 / 8);
            }
            1 if clips < 5 => {
                let _ = s.duplicate_clips(&[(i, j)], d.of(2) == 0);
            }
            2 if clips < 5 => {
                let c = &s.tracks[i].lane.clips[j];
                let at = c.start + d.of(c.len);
                let _ = s.split_clips(&[(i, j)], at);
            }
            _ => {
                let c = &s.tracks[i].lane.clips[j];
                let count = c.events().map_or(1, <[Clip]>::len) as u64;
                let picks: Vec<usize> = match count {
                    0 => continue,
                    n => {
                        let (a, b) = (d.of(n), d.of(n));
                        (a.min(b)..=a.max(b)).map(|k| k as usize).collect()
                    }
                };
                // Content of a clip without events counts from elsewhere.
                let zero = c.offset
                    + match c.reel {
                        Some(_) => 0,
                        None => session::events::LEAD,
                    };
                let op = anything(&mut d, zero, c.len);
                if c.events().is_some_and(|e| e.len() > 200) {
                    continue;
                }
                done += usize::from(s.edit_events(i, Place::Clip(j), &picks, &op, &quiet).is_ok());
            }
        }
        s.check_whole()?;
    }
    Ok((s, done))
}
fn steps() -> usize {
    if SLOW {
        12
    } else {
        40
    }
}
#[track_caller]
fn near(a: &[f32], b: &[f32], most: f32, what: &str) {
    let len = a.len().min(b.len());
    let rest = a[len..].iter().chain(&b[len..]);
    let far = a.iter().zip(b).map(|(a, b)| (a - b).abs());
    let all: Vec<f32> = far.chain(rest.map(|x| x.abs())).collect();
    let worst = all.iter().copied().fold(0f32, f32::max);
    let place = |x: Option<usize>| x.map_or(0, |i| i / 2);
    let first = place(all.iter().position(|x| *x > most));
    let last = place(all.iter().rposition(|x| *x > most));
    assert!(worst <= most, "{what}: {worst} apart, in frames {first} to {last}");
    assert!(a.iter().any(|x| x.abs() > 1e-2), "{what} is silent");
}
/// The song with nothing in its launcher and one track, as loud as it is.
fn alone() -> Result<Session> {
    let mut s = busy()?;
    s.tracks.truncate(1);
    s.tracks[0].lane.slots = None;
    let l = &mut s.tracks[0].lane;
    (l.volume, l.pan, s.master) = (1., 0., 1.);
    Ok(s)
}

#[test]
fn songs_with_events_sound_the_same_on_any_number_of_threads() -> Result<()> {
    let mut s = busy()?;
    s.tracks[1].lane.routing.cue = true;
    let frames = if SLOW { 30_000 } else { 700_000 };
    assert!(assert_same(&s, 3, frames, 1)?);
    let (mut heard, mut done) = (0, 0);
    for seed in 1..=if SLOW { 2 } else { 24 } {
        let (mut s, n) = made(seed, steps())?;
        s.tracks[1].lane.routing.cue = true;
        done += n;
        let frames = if SLOW { 12_000 } else { 120_000 };
        heard += usize::from(assert_same(&s, seed, frames, 1)?);
    }
    assert!(heard > 1 && done > 10, "{heard} heard, {done} done");
    Ok(())
}

#[test]
fn songs_with_events_sound_the_same_live_and_exported() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut all = vec![(0, busy()?)];
    for seed in 31..if SLOW { 33 } else { 47 } {
        all.push((seed, made(seed, steps())?.0));
    }
    for (seed, s) in &all {
        let path = |n: usize| dir.path().join(format!("{seed}-{n}.wav"));
        let mut files = vec![];
        for threads in [1, 2, 3, 4, 8] {
            pool::FORCED.set(threads);
            let all = mastering::Options::default();
            let made = mastering::render(s, &path(threads), all, &mastering::Progress::default());
            pool::FORCED.set(0);
            made?;
            files.push(std::fs::read(path(threads))?);
        }
        assert!(files.iter().all(|f| *f == files[0]), "seed {seed}");
        let file = hound::WavReader::open(path(1))?.into_samples::<f32>();
        let file: Vec<f32> = file.collect::<Result<_, _>>()?;
        let loud = file.iter().fold(0f32, |m, x| m.max(x.abs()));
        assert!((1e-2..1.).contains(&loud), "seed {seed} is as loud as {loud}");
        for threads in [1, 3, 8] {
            pool::FORCED.set(threads);
            let (mut p, mut out) = Playback::simulated_mix(s, 0, false)?;
            let mut live: Vec<f32> = vec![];
            while live.len() < file.len() {
                out.waits(500);
                live.extend(out.frames(500).as_flattened());
            }
            pool::FORCED.set(0);
            p.stop()?;
            let apart = file.iter().zip(&live).position(|(a, b)| a != b);
            assert_eq!(apart, None, "seed {seed}, {threads} threads");
        }
        // Saved, it is the same song.
        let (a, b) = (dir.path().join("a.tcs"), dir.path().join("b.tcs"));
        for f in [&a, &b] {
            let _ = std::fs::remove_file(f);
        }
        s.save(&a, false)?;
        let back = Session::open(&a)?;
        back.save(&b, false)?;
        assert!(std::fs::read(&a)? == std::fs::read(&b)?, "seed {seed}");
        assert!(render(&back)? == render(s)?, "seed {seed}");
    }
    Ok(())
}

/// Stems, the cue and a pre-listened track have events as the mix has them.
#[test]
fn stems_and_the_cue_have_the_events() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut s = busy()?;
    s.tracks[1].lane.mute = true;
    s.master = 1.;
    let l = &mut s.tracks[0].lane;
    (l.volume, l.pan) = (1., 0.);
    let read = |p: &Path| -> Result<Vec<f32>> {
        let all = hound::WavReader::open(p)?.into_samples::<f32>();
        Ok(all.collect::<Result<_, _>>()?)
    };
    let opts = mastering::Options::default();
    let quiet = mastering::Progress::default();
    mastering::render(&s, &dir.path().join("mix.wav"), opts, &quiet)?;
    let folder = dir.path().join("stems");
    mastering::render_stems(&s, &folder, opts, &quiet)?;
    let mix = read(&dir.path().join("mix.wav"))?;
    let mut found = 0;
    for f in std::fs::read_dir(&folder)? {
        let f = f?.path();
        if f.to_string_lossy().contains("Voice") {
            near(&read(&f)?, &mix, 1e-6, "stem");
            found += 1;
        }
    }
    assert_eq!(found, 1);
    // The cue has the track alone, and the mix goes on without it.
    s.tracks[0].lane.routing.cue = true;
    let roll = takes::Roll {
        phones: phones::Setup {
            apart: true,
            preview: false,
        },
        ..Default::default()
    };
    let (mut p, mut out) = Playback::simulated_roll(&s, 0, false, RATE, None, roll)?;
    let mut cue = vec![];
    while cue.len() < 400_000 {
        out.waits(500);
        for f in out.wide(500, 4).chunks_exact(4) {
            cue.extend([f[2], f[3]]);
        }
    }
    p.stop()?;
    near(&cue[..400_000], &mix[..400_000], 1e-5, "cue");
    Ok(())
}

#[test]
fn bounces_joins_and_samplers_hear_the_events() -> Result<()> {
    let quiet = Progress::default();
    let s = alone()?;
    let was = render(&s)?;
    for point in [bounce::Point::Raw, bounce::Point::Strip] {
        let dir = tempfile::tempdir()?;
        let order = Order {
            what: What::Spots(vec![bounce::Spot::Track(0)], None),
            point,
            tail: Tail::Silent,
            returns: false,
        };
        let mut new = s.clone();
        new.in_place(&s.print(&order, true, dir.path(), &mastering::Progress::default())?)?;
        new.check_whole()?;
        assert!(!new.tracks[0].lane.has_events());
        near(&render(&new)?, &was, 1e-5, &format!("{point:?} in place"));
        let sound = new.tracks[0].sample(0)?;
        assert_eq!(sound.frames, new.tracks[0].lane.clips[0].len);
    }
    // One clip out of all of them, and each clip by itself.
    let mut new = s.clone();
    new.place_joined(s.join(0, &Pieces::Range(0, s.end()), &quiet)?)?;
    new.check_whole()?;
    let heard = |s: &Session| s.tracks[0].lane.clips.iter().filter(|c| c.heard()).count();
    assert_eq!((heard(&new), new.tracks[0].lane.has_events()), (1, false));
    near(&render(&new)?, &was, 1e-5, "joined");
    let mut new = s.clone();
    for j in 0..s.tracks[0].lane.clips.len() {
        let c = new.tracks[0].lane.clips[j].clone();
        let part = Pieces::Range(c.start, c.end());
        new.place_joined(new.join(0, &part, &quiet)?)?;
    }
    assert!(!new.tracks[0].lane.has_events());
    near(&render(&new)?, &was, 1e-5, "one by one");
    // What a sampler gets of a clip is what the clip plays.
    for (j, c) in s.tracks[0].lane.clips.iter().enumerate() {
        let mut lone = s.clone();
        // Curves that move the track are not in the sound of a clip.
        let curves = vec![];
        lone.tracks[0].lane.clips = vec![Clip { curves, ..c.clone() }];
        let sound = s.tracks[0].sample(j)?;
        assert_eq!(sound.frames, c.len);
        let own = sound.samples(0, c.len)?;
        let all = render(&lone)?;
        let part = &all[c.start as usize * 2..c.end() as usize * 2];
        near(&own, part, 1e-6, "sampled");
    }
    Ok(())
}

/// Kits and samplers with a slice for every event play the clip again.
#[test]
fn events_become_the_slices_of_kits_and_samplers() -> Result<()> {
    let quiet = Progress::default();
    let mut s = alone()?;
    s.tracks[0].lane.clips.truncate(1);
    let c = s.tracks[0].lane.clips[0].clone();
    let cuts = s.cuts(0, 0, Cut::Events, &quiet)?;
    // Where one begins or ends in the clip, and is not too close to another.
    let place = |x: u64| (c.start + x).saturating_sub(c.offset);
    let edges = c.events().context("no events")?.iter();
    let edges: Vec<u64> = edges.flat_map(|e| [place(e.start), place(e.end())]).collect();
    assert!(cuts.len() >= 5 && cuts.iter().all(|x| edges.contains(x)));
    let was = render(&s)?;
    for kit in [
        s.slice_pads(0, 0, &cuts)?,
        s.slice_zones(0, 0, &cuts)?,
    ] {
        let mut new = s.clone();
        new.tracks[0] = kit;
        let l = &mut new.tracks[0].lane;
        (l.volume, l.pan) = (1., 0.);
        let notes = new.tracks[0].sequence()?.notes.len();
        assert_eq!(notes, cuts.len() + 1);
        // As loud all along, within a few percent.
        let power = |x: &[f32]| x.iter().map(|x| f64::from(x * x)).sum::<f64>();
        let is = render(&new)?;
        let (from, to) = (c.start as usize * 2, c.end() as usize * 2);
        let (a, b) = (power(&was[from..to]), power(&is[from..to.min(is.len())]));
        assert!((a / b - 1.).abs() < 0.1, "{a} {b}");
    }
    // In place the clip stays one, and nobody hears the cuts.
    let mut new = s.clone();
    let all: Vec<usize> = (0..c.events().map_or(0, <[Clip]>::len)).collect();
    let op = Op::Slice(Cut::Grid(0.5), None);
    new.edit_events(0, Place::Clip(0), &all, &op, &quiet)?;
    assert_eq!(new.tracks[0].lane.clips.len(), 1);
    assert!(new.tracks[0].lane.clips[0].events().map_or(0, <[Clip]>::len) > all.len());
    near(&render(&new)?, &was, 1e-6, "sliced");
    Ok(())
}

/// Cutting, moving and copying time takes the events along as they sound.
#[test]
fn ranges_and_other_tracks_keep_the_events() -> Result<()> {
    let s = alone()?;
    let was = render(&s)?;
    // Cuts anywhere, also through crossfades and curves.
    let mut new = s.clone();
    for at in [30_001, 47_777, 60_500, 81_000, 99_999, 139_500, 340_000, 450_000, 480_123] {
        let clips = &new.tracks[0].lane.clips;
        let under = (0..clips.len()).filter(|&j| clips[j].start < at && clips[j].end() > at);
        let under: Vec<_> = under.map(|j| (0, j)).collect();
        new.split_clips(&under, at)?;
    }
    assert!(new.tracks[0].lane.clips.len() > s.tracks[0].lane.clips.len() + 5);
    new.check_whole()?;
    near(&render(&new)?, &was, 2e-6, "split");
    // Time that comes in and goes out again. Tempo changes go along with it,
    // and events that lie on their beats hear nothing of it.
    let mut new = s.clone();
    let own = [0];
    new.insert_range(70_000, 24_000, Some(&own))?;
    let is = render(&new)?;
    near(&is[..140_000], &was[..140_000], 2e-6, "ahead of the gap");
    let gap = &is[140_000..188_000];
    assert!(gap.iter().all(|x| *x == 0.));
    new.delete_range((70_000, 94_000), Some(&own))?;
    near(&render(&new)?, &was, 1e-4, "closed again");
    // Copied time sounds as it did, on this track and on another one.
    let piece = s.copy_range((48_000, 144_000), Some(&own))?;
    let end = s.end() + 12_000;
    let mut new = s.clone();
    new.paste_range(&piece, end, &own)?;
    new.check_whole()?;
    let is = render(&new)?;
    let there = &is[end as usize * 2..(end as usize + 96_000) * 2];
    near(there, &was[96_000..288_000], 1e-4, "pasted");
    // Clips that go to the other track bring their audio with them.
    let mut new = busy()?;
    let lifted = new.lift_clips(&[(0, 0), (0, 2)])?;
    let at = s.tracks[0].lane.clips[0].start;
    let put = new.drop_clips(&lifted, at, 1)?;
    assert!(put.iter().all(|p| p.0 == 1));
    let l = &mut new.tracks[1].lane;
    let mine: Vec<Clip> = put.iter().map(|p| l.clips[p.1].clone()).collect();
    assert!(mine.iter().all(|c| c.reel.is_some()));
    l.clips = mine;
    (l.volume, l.pan, new.master) = (1., 0., 1.);
    new.tracks.remove(0);
    new.check_whole()?;
    let mut old = s.clone();
    let l = &mut old.tracks[0].lane;
    l.clips = vec![l.clips[0].clone(), l.clips[2].clone()];
    near(&render(&new)?, &render(&old)?, 1e-6, "on another track");
    Ok(())
}

/// What slots play is captured as it was heard, with their events.
#[test]
fn launched_events_are_those_of_the_arrangement() -> Result<()> {
    let mut s = busy()?;
    s.tracks.truncate(1);
    let l = &mut s.tracks[0].lane;
    (l.volume, l.pan, s.master) = (1., 0., 1.);
    let c = s.tracks[0].lane.clips[0].clone();
    s.tracks[0].lane.clips = vec![Clip::blank()];
    let slot = s.tracks[0].lane.for_slot(&c);
    s.put_slot(0, 0, Some(slot))?;
    let mut old = s.clone();
    old.tracks[0].lane.clips = vec![Clip { start: 0, ..c.clone() }];
    let want = render(&old)?;
    let mut new = s.clone();
    let end = new.arrange_slot(0, 0, 0)?;
    assert_eq!(end, c.len);
    near(&render(&new)?, &want, 1e-6, "arranged");
    Ok(())
}

/// The same audio cut into small pieces, in another order and each with a gain
/// and fades of its own: as the events of one clip on each track, or as clips.
pub(crate) fn pieces(tracks: usize, each: u64, joined: bool) -> Result<Session> {
    const LEN: u64 = 1_200;
    let one = session::create("Pieces".into(), |w| {
        for i in 0..each * LEN {
            w.write_sample(sound(i, 1))?;
            w.write_sample(sound(i, 2))?;
        }
        Ok(())
    })?;
    let piece = |k: u64| {
        let mut c = Clip {
            start: k * LEN,
            offset: k * 7 % each * LEN,
            len: LEN,
            ..Clip::default()
        };
        c.level.gain = 0.5 + (k % 5) as f32 / 10.;
        c.fade_in = Some((c.offset, c.offset + 48));
        c.fade_out = Some((c.offset + LEN - 48, c.offset + LEN));
        c
    };
    let all: Vec<Clip> = (0..each).map(piece).collect();
    let event = |c: &Clip| Clip {
        start: LEAD + c.start,
        tag: Some(Box::default()),
        ..c.clone()
    };
    let mut s = Session {
        master: 0.1,
        bpm: 120.into(),
        ..Session::default()
    };
    for _ in 0..tracks {
        let mut t = one.clone();
        t.lane.clips = match joined {
            false => all.clone(),
            true => vec![Clip {
                offset: LEAD,
                len: each * LEN,
                reel: Some(Box::new(Reel::new(all.iter().map(event).collect()))),
                ..Clip::default()
            }],
        };
        s.tracks.push(t);
    }
    Ok(s)
}
/// Middle of several timings, in milliseconds.
pub(crate) fn timed(n: usize, mut f: impl FnMut() -> Result<()>) -> Result<f64> {
    let mut all = vec![];
    for _ in 0..n {
        let began = std::time::Instant::now();
        f()?;
        all.push(began.elapsed().as_secs_f64() * 1000.);
    }
    all.sort_by(f64::total_cmp);
    Ok(all[n / 2])
}

#[test]
#[ignore = "measures the speed of clips with thousands of events"]
fn thousands_of_events_are_as_quick_as_clips() -> Result<()> {
    let dir = tempfile::tempdir()?;
    for (tracks, each) in [(1, 2_000), (10, 2_000)] {
        let mut mixes = vec![];
        for joined in [false, true] {
            let s = pieces(tracks, each, joined)?;
            let path = dir.path().join(format!("{tracks}-{joined}.tcs"));
            let save = timed(3, || {
                let _ = std::fs::remove_file(&path);
                s.save(&path, false)
            })?;
            let open = timed(3, || Session::open(&path).map(drop))?;
            let mut s = Session::open(&path)?;
            let copy = timed(21, || {
                std::hint::black_box(s.clone());
                Ok(())
            })?;
            let (p, none) = (Place::Clip(0), Progress::default());
            let mut at = 0;
            let one = timed(21, || {
                at += 60;
                match joined {
                    true => s.edit_events(0, p, &[at], &Op::Gain(0.9), &none).map(drop),
                    false => s.each_clip(&[(0, at)], |c| c.level.gain *= 0.9),
                }
            })?;
            let every: Vec<usize> = (0..each as usize).collect();
            let picks: Vec<(usize, usize)> = every.iter().map(|k| (0, *k)).collect();
            let whole = timed(5, || match joined {
                true => s.edit_events(0, p, &every, &Op::Gain(0.99), &none).map(drop),
                false => s.each_clip(&picks, |c| c.level.gain *= 0.99),
            })?;
            let ready = timed(5, || Graph::new(&s, s.end() / 2, true).map(drop))?;
            let mut graph = Graph::new(&s, 0, true)?;
            let mut block = [[0.; 2]; BLOCK];
            let blocks = s.end() as usize / BLOCK;
            let (mut mix, mut slowest) = (vec![], 0f64);
            let began = std::time::Instant::now();
            for _ in 0..blocks {
                let at = std::time::Instant::now();
                graph.block(&mut block)?;
                slowest = slowest.max(at.elapsed().as_secs_f64() * 1000.);
                mix.push(block);
            }
            let each_block = began.elapsed().as_secs_f64() * 1e6 / blocks as f64;
            println!(
                "{} {}: saved in {save:.1} ms, opened in {open:.1} ms, copied in {copy:.3} ms, \
                 one edited in {one:.3} ms, {each} edited in {whole:.2} ms, ready to play in \
                 {ready:.2} ms, a block of {BLOCK} in {each_block:.1} us, slowest {slowest:.2} ms",
                tracks * each as usize,
                if joined { "events" } else { "clips" },
            );
            mixes.push(mix);
        }
        assert!(mixes[0] == mixes[1], "events sound like clips");
    }
    Ok(())
}

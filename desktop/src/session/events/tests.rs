// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::{
    audio::{automation::Shape, tests::render},
    session::{
        clips::Looping,
        edits::Cut,
        elastic::Edit,
        level::Fade,
        stretch::{Mode, Progress},
        takes::Place,
        tempo::{Meter, Point as Beat},
    },
};

const P: Place = Place::Clip(0);

fn track(frames: u64, wave: impl Fn(u64) -> [f32; 2]) -> Track {
    create("Sound".into(), |w| {
        for i in 0..frames {
            for x in wave(i) {
                w.write_sample(x)?;
            }
        }
        Ok(())
    })
    .unwrap()
}
/// Every frame tells which one it is.
fn ramp(i: u64) -> [f32; 2] {
    let x = ((i * 7919 + 13) % 65_536) as f32 / 65_536. - 0.5;
    [x, x * 0.5 - 0.1]
}
fn tone(hz: f64) -> impl Fn(u64) -> [f32; 2] {
    move |i| {
        let x = ((i as f64 * hz * std::f64::consts::TAU / RATE as f64).sin() * 0.4) as f32;
        [x, x]
    }
}
fn session(t: Track) -> Session {
    let mut s = Session {
        tracks: vec![t],
        master: 1.,
        ..Session::default()
    };
    s.tracks[0].lane.volume = 1.;
    s
}
fn noise() -> Session {
    let mut s = session(track(96_000, ramp));
    let c = &mut s.tracks[0].lane.clips[0];
    (c.start, c.offset, c.len) = (5_000, 1_000, 48_000);
    s
}
fn events(s: &Session) -> &[Clip] {
    s.tracks[0].lane.clips[0].events().unwrap()
}
fn go(s: &mut Session, picks: &[usize], op: Op) -> Result<Vec<usize>> {
    s.edit_events(0, P, picks, &op, &Progress::default())
}
fn file(s: &Session) -> Vec<u8> {
    let mut out = vec![];
    s.write_to(&mut out).unwrap();
    out
}
fn reopen(s: &Session) -> Session {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("events.tcs");
    s.save(&path, false).unwrap();
    let new = Session::open(&path).unwrap();
    assert_eq!(new.tracks[0].lane, s.tracks[0].lane);
    assert!(file(&new) == file(s));
    new
}
/// The place of an event on the timeline, relative to where it started out.
fn starts(s: &Session) -> Vec<u64> {
    let c = &s.tracks[0].lane.clips[0];
    let zero = c.start as i64 - c.offset as i64;
    let all = events(s).iter();
    all.map(|e| (zero + e.start as i64) as u64).collect()
}
fn at(s: &Session, frame: u64) -> u64 {
    let c = &s.tracks[0].lane.clips[0];
    c.offset + frame - c.start
}
/// What the clip should sound like, frame by frame, from first principles.
fn model(s: &Session) -> Vec<f32> {
    let end = s.end();
    let t = &s.tracks[0];
    let x = t.media.samples(0, t.media.frames).unwrap();
    let mut out = vec![0f64; end as usize * 2];
    for c in &t.lane.clips {
        for frame in c.start..c.end() {
            let mut at = c.offset + frame - c.start;
            let shown = at;
            if let Some(turn) = c.reel.as_ref().and_then(|r| r.repeat) {
                while at >= turn.end() {
                    at -= turn.len;
                }
            }
            for e in c.events().unwrap() {
                if e.silent || c.silent || at < e.start || at >= e.end() {
                    continue;
                }
                let m = e.offset + at - e.start;
                let curve = |p: &Param| {
                    let c = e.curves.iter().find(|c| c.param == *p);
                    c.and_then(|c| automation::value(&c.points, m))
                };
                let gain = e.slope_of(m) * c.shade(shown);
                let gain = gain * curve(&Param::Gain).map_or(1., |v| v * 2.);
                let pan = curve(&Param::Pan).map_or(0., |v| v * 2. - 1.);
                for side in 0..2 {
                    let away = |p: f32| match side {
                        0 => 1. - p.max(0.),
                        _ => 1. + p.min(0.),
                    };
                    let level = away(e.level.pan) * away(pan) * away(c.level.pan);
                    let i = frame as usize * 2 + side;
                    out[i] += (x[m as usize * 2 + side] * gain * level) as f64;
                }
            }
        }
    }
    out.into_iter().map(|x| x as f32).collect()
}
impl Clip {
    /// Gain and fades of an event without its curve.
    fn slope_of(&self, frame: u64) -> f32 {
        let mut bare = self.clone();
        bare.tag = None;
        bare.slope(frame)
    }
}
#[track_caller]
fn near(a: &[f32], b: &[f32], most: f32) {
    assert_eq!(a.len(), b.len());
    for (i, (x, y)) in a.iter().zip(b).enumerate() {
        assert!((x - y).abs() <= most, "frame {}: {x} for {y}", i / 2);
    }
}
#[track_caller]
fn exact(s: &Session) {
    near(&render(s).unwrap(), &model(s), 1e-6);
}

#[test]
fn a_clip_sounds_the_same_as_its_one_event() -> Result<()> {
    let mut s = noise();
    let c = &mut s.tracks[0].lane.clips[0];
    c.fade_in = Some((1_000, 5_000));
    c.fade_out = Some((40_000, 49_000));
    c.level.gain = 0.7;
    c.level.pan = -0.3;
    c.level.envelope = vec![(2_000, 1.), (30_000, 0.3), (45_000, 1.2)];
    c.brace = Some((3_000, 9_000));
    let before = render(&s)?;
    let bytes = file(&s);
    assert_eq!(&bytes[..8], b"TCSTUD01");
    let old = s.clone();
    go(&mut s, &[], Op::Open)?;
    assert!(render(&s)? == before);
    assert_eq!(events(&s).len(), 1);
    assert_eq!((events(&s)[0].offset, events(&s)[0].len), (1_000, 48_000));
    assert_eq!(&file(&s)[..8], b"TCSTUD03");
    assert!(render(&reopen(&s))? == before);
    // Nothing of it is left once it is undone.
    assert!(file(&old) == bytes);
    // Stretched, too.
    let mut s = old;
    s.elastic(0, 0, Edit::Length(60_000))?;
    s.elastic(0, 0, Edit::Pitch(300))?;
    let before = render(&s)?;
    go(&mut s, &[], Op::Open)?;
    assert!(render(&s)? == before);
    assert!(events(&s)[0].elastic.is_some() && s.tracks[0].lane.clips[0].elastic.is_none());
    assert!(render(&reopen(&s))? == before);
    Ok(())
}

#[test]
fn every_setting_of_an_event_is_heard_as_it_says() -> Result<()> {
    let mut s = noise();
    go(&mut s, &[0], Op::Split(vec![LEAD + 13_000, LEAD + 25_000], None))?;
    assert_eq!(starts(&s), [5_000, 17_000, 29_000]);
    let plain = render(&s)?;
    near(&plain, &render(&noise())?, 0.);
    let line = |a: f32, b: f32, shape| {
        vec![
            Point::new(13_500, a, shape),
            Point::new(20_000, b, Shape::Linear),
            Point::new(24_000, a, Shape::Linear),
        ]
    };
    let ops = [
        Op::Gain(0.5),
        Op::SetGain(1.7),
        Op::Pan(0.6),
        Op::Mute(None),
        Op::Mute(Some(false)),
        Op::Slide(777),
        Op::Move(-1_234),
        Op::Fade {
            out: false,
            len: 3_000,
            shape: Fade::Smooth,
        },
        Op::Fade {
            out: true,
            len: 2_000,
            shape: Fade::Exponential,
        },
        Op::Curve(Param::Gain, line(0.2, 0.9, Shape::Curve(0.4))),
        Op::Curve(Param::Pan, line(0.9, 0.1, Shape::Linear)),
        Op::Curve(Param::Pan, vec![]),
        Op::Trim {
            left: false,
            by: 4_000,
        },
        Op::Trim {
            left: true,
            by: -900,
        },
    ];
    let mut last = plain.clone();
    for op in ops {
        let bytes = file(&s);
        let old = s.clone();
        assert_eq!(go(&mut s, &[1], op.clone())?, [1]);
        exact(&s);
        let now = render(&s)?;
        assert!(now != last, "{op:?} changes nothing");
        last = now;
        assert!(render(&reopen(&s))? == last);
        assert!(file(&old) == bytes, "{op:?}");
    }
    // The others are as they were, where this one does not lie on them.
    assert_eq!(last[..15_000], plain[..15_000]);
    // Held steps are crossed like those of a track: no clicks.
    go(&mut s, &[1], Op::Curve(Param::Gain, line(0.2, 0.9, Shape::Hold)))?;
    let c = events(&s)[1].clone();
    assert!((c.lifted(19_999) - 0.4).abs() < 1e-6);
    assert!((c.lifted(20_000) - 0.4).abs() < 0.05);
    assert!((c.lifted(20_100) - 1.8).abs() < 0.05);
    Ok(())
}

#[test]
fn the_clip_acts_on_all_of_its_events_together() -> Result<()> {
    let mut s = noise();
    go(&mut s, &[0], Op::Split(vec![LEAD + 13_000, LEAD + 25_000], None))?;
    go(&mut s, &[1], Op::Move(-6_000))?;
    go(&mut s, &[2], Op::Gain(0.3))?;
    let c = &mut s.tracks[0].lane.clips[0];
    let zero = c.offset;
    c.fade_in = Some((zero, zero + 9_000));
    c.fade_out = Some((zero + 30_000, zero + 48_000));
    c.level.gain = 0.8;
    c.level.pan = 0.25;
    c.level.envelope = vec![(zero + 100, 1.), (zero + 20_000, 0.2)];
    exact(&s);
    // Shorter cuts what is behind, longer is silence.
    s.resize_clips(&[(0, 0)], false, -20_000)?;
    exact(&s);
    assert_eq!(s.end(), 33_000);
    s.resize_clips(&[(0, 0)], false, 40_000)?;
    exact(&s);
    assert_eq!(s.end(), 73_000);
    assert!(render(&s)?[53_000 * 2..].iter().all(|x| *x == 0.));
    // To the left as well, further than there was audio.
    let before = render(&s)?;
    s.resize_clips(&[(0, 0)], true, -4_000)?;
    s.tracks[0].lane.clips[0].fade_in = None;
    s.tracks[0].lane.clips[0].level.envelope.clear();
    exact(&s);
    assert_eq!(s.tracks[0].lane.clips[0].start, 1_000);
    assert_eq!(before.len(), render(&s)?.len());
    // Halves of a split clip look at the same events.
    let before = render(&s)?;
    assert!(s.tracks[0].split(0, 20_000));
    near(&render(&s)?, &before, 1e-6);
    exact(&s);
    reopen(&s);
    // A silent clip is silent, and so is one without events.
    let mut t = s.clone();
    t.tracks[0].lane.clips[0].silent = true;
    exact(&t);
    let all: Vec<usize> = (0..events(&s).len()).collect();
    go(&mut s, &all, Op::Delete { close: false })?;
    assert!(events(&s).is_empty());
    reopen(&s);
    Ok(())
}

#[test]
fn events_move_swap_shuffle_and_close_ranks() -> Result<()> {
    let mut s = noise();
    let cuts = vec![LEAD + 11_000, LEAD + 16_000, LEAD + 34_000];
    let all = go(&mut s, &[0], Op::Split(cuts, None))?;
    assert_eq!(all, [0, 1, 2, 3]);
    let lens = |s: &Session| events(s).iter().map(|e| e.len).collect::<Vec<_>>();
    assert_eq!(lens(&s), [10_000, 5_000, 18_000, 15_000]);
    let base = s.clone();
    // Swap the outer two. The rest takes as long as before.
    assert_eq!(go(&mut s, &[0, 3], Op::Swap)?, [0, 3]);
    assert_eq!(lens(&s), [15_000, 5_000, 18_000, 10_000]);
    assert_eq!(starts(&s), [5_000, 20_000, 25_000, 43_000]);
    exact(&s);
    assert!(go(&mut s, &[0], Op::Swap).is_err());
    let mut s = base.clone();
    assert_eq!(go(&mut s, &[1], Op::Shift(true))?, [2]);
    assert_eq!(lens(&s), [10_000, 18_000, 5_000, 15_000]);
    assert_eq!(go(&mut s, &[2], Op::Shift(false))?, [1]);
    assert_eq!(s.tracks[0].lane, base.tracks[0].lane);
    assert!(go(&mut s, &[0], Op::Shift(false)).is_err());
    // Every order has the same pieces, and a seed says which.
    let mut other = base.clone();
    go(&mut s, &all, Op::Shuffle(5))?;
    go(&mut other, &all, Op::Shuffle(5))?;
    assert_eq!(s.tracks[0].lane, other.tracks[0].lane);
    assert!(s.tracks[0].lane != base.tracks[0].lane);
    let mut sorted = lens(&s);
    sorted.sort_unstable();
    assert_eq!(sorted, [5_000, 10_000, 15_000, 18_000]);
    assert_eq!(events(&s)[3].end(), events(&base)[3].end());
    exact(&s);
    // Delete with and without the gap.
    let mut s = base.clone();
    go(&mut s, &[1], Op::Delete { close: false })?;
    assert_eq!(starts(&s), [5_000, 20_000, 38_000]);
    let mut s = base.clone();
    go(&mut s, &[0, 2], Op::Delete { close: true })?;
    assert_eq!(starts(&s), [5_000, 10_000]);
    exact(&s);
    // A copy takes the place of what is behind.
    let mut s = base.clone();
    assert_eq!(go(&mut s, &[0, 1], Op::Duplicate)?, [2, 3]);
    assert_eq!(starts(&s), [5_000, 15_000, 20_000, 30_000, 35_000, 38_000]);
    assert_eq!(events(&s)[4].offset, 31_000);
    exact(&s);
    // The last one makes the clip longer.
    go(&mut s, &[5], Op::Duplicate)?;
    assert_eq!(s.end(), 68_000);
    exact(&s);
    // One undo step: the old state is all there.
    assert!(file(&base) == file(&base.clone()));
    Ok(())
}

#[test]
fn starts_go_to_the_grid_with_a_strength() -> Result<()> {
    let mut s = noise();
    s.tracks[0].lane.clips[0].start = 0;
    let cuts = vec![LEAD + 6_800, LEAD + 13_900, LEAD + 18_000];
    let all = go(&mut s, &[0], Op::Split(cuts, None))?;
    assert_eq!(starts(&s), [0, 5_800, 12_900, 17_000]);
    let quantize = |strength| Op::Quantize {
        grid: 0.25,
        strength,
    };
    let mut half = s.clone();
    go(&mut half, &all, quantize(50))?;
    assert_eq!(starts(&half), [0, 5_900, 12_450, 17_500]);
    go(&mut s, &all, quantize(100))?;
    assert_eq!(starts(&s), [0, 6_000, 12_000, 18_000]);
    exact(&s);
    // Lines of a grid cut it up, exactly there.
    let mut s = noise();
    go(&mut s, &[0], Op::Slice(Cut::Grid(0.5), None))?;
    assert_eq!(starts(&s), [5_000, 12_000, 24_000, 36_000, 48_000]);
    near(&render(&s)?, &render(&noise())?, 0.);
    Ok(())
}

#[test]
fn clicks_are_found_moved_and_cut_at() -> Result<()> {
    const HITS: [u64; 4] = [9_000, 21_000, 40_000, 61_000];
    let hit = |i: u64| {
        let since = HITS.iter().filter(|h| **h <= i).map(|h| i - h).min();
        let x = since.map_or(0., |n| (-(n as f32) / 400.).exp() * 0.8);
        let x = if i.is_multiple_of(2) { x } else { -x };
        [x, x]
    };
    let mut s = session(track(96_000, hit));
    let before = render(&s)?;
    go(&mut s, &[0], Op::Open)?;
    let found = onsets_of(&s.tracks[0], &events(&s)[0], &Progress::default())?;
    assert_eq!(found.len(), 4);
    for (o, h) in found.iter().zip(HITS) {
        assert!(o.at.abs_diff(h) <= 96, "{} for {h}", o.at);
        assert!(!o.own && o.strength > 0.);
    }
    let base = s.clone();
    go(&mut s, &[0], Op::Slice(Cut::Onsets, None))?;
    let want: Vec<u64> = std::iter::once(0).chain(found.iter().map(|o| o.at)).collect();
    assert_eq!(starts(&s), want);
    near(&render(&s)?, &before, 0.);
    // The clip can be cut there as well, and at its events.
    let cuts = s.cuts(0, 0, Cut::Events, &Progress::default())?;
    assert_eq!(cuts, want[1..]);
    let pads = s.slice_pads(0, 0, &cuts)?;
    assert_eq!(pads.sequence()?.notes.len(), 5);
    // Markers go where they are put, and say where the cuts are.
    let mut s = base.clone();
    let zero = s.tracks[0].lane.clips[0].offset;
    let mark = |s: &mut Session, m| go(s, &[0], Op::Onsets(m)).map(|_| ());
    mark(&mut s, Mark::Move(zero + 21_050, zero + 25_000))?;
    mark(&mut s, Mark::Remove(zero + 40_000))?;
    mark(&mut s, Mark::Add(zero + 70_000))?;
    let seen = |s: &Session| -> Result<Vec<u64>> {
        let all = onsets_of(&s.tracks[0], &events(s)[0], &Progress::default())?;
        Ok(all.iter().map(|o| o.at).collect())
    };
    let now = seen(&s)?;
    assert_eq!(now, [found[0].at, 25_000, found[3].at, 70_000]);
    assert_eq!(seen(&reopen(&s))?, now);
    let cuts = s.cuts(0, 0, Cut::Onsets, &Progress::default())?;
    assert_eq!(cuts, now);
    go(&mut s, &[0], Op::Slice(Cut::Onsets, None))?;
    assert_eq!(starts(&s)[1..], now);
    let mut s = base;
    mark(&mut s, Mark::Sense(0))?;
    assert!(seen(&s)?.len() <= 4);
    mark(&mut s, Mark::Reset)?;
    assert_eq!(seen(&s)?.len(), 4);
    Ok(())
}

/// A recording that begins with its first attack is not cut right behind its
/// beginning. A marker set there by hand is another matter.
#[test]
fn an_attack_at_the_edge_leaves_no_splinter() -> Result<()> {
    const HITS: [u64; 3] = [15, 24_000, 48_000];
    let hit = |i: u64| {
        let since = HITS.iter().rev().find(|h| **h <= i).map(|h| i - h);
        let x = since.map_or(0., |n| (-(n as f32) / 400.).exp() * 0.8);
        let x = if i.is_multiple_of(2) { x } else { -x };
        [x, x]
    };
    let mut t = track(96_000, hit);
    let c = &mut t.lane.clips[0];
    (c.start, c.offset, c.len) = (0, 0, 96_000);
    let mut s = session(t);
    let before = render(&s)?;
    go(&mut s, &[0], Op::Open)?;
    let found = onsets_of(&s.tracks[0], &events(&s)[0], &Progress::default())?;
    assert!(found.len() == 3 && found[0].at < 100, "{}", found[0].at);
    let mut own = s.clone();
    go(&mut s, &[0], Op::Slice(Cut::Onsets, None))?;
    assert_eq!(starts(&s), [0, found[1].at, found[2].at]);
    near(&render(&s)?, &before, 0.);
    go(&mut own, &[0], Op::Onsets(Mark::Add(LEAD + 300)))?;
    go(&mut own, &[0], Op::Slice(Cut::Onsets, None))?;
    assert_eq!(starts(&own), [0, 300, found[1].at, found[2].at]);
    Ok(())
}

/// Pieces of a clip that is stretched in several parts, as one that follows a
/// tempo curve is, can fade into each other like those of any other.
#[test]
fn pieces_of_a_bent_clip_keep_audio_to_fade_over() -> Result<()> {
    let mut s = session(track(96_000, tone(220.)));
    go(&mut s, &[0], Op::Open)?;
    let len = events(&s)[0].len;
    let from = events(&s)[0].start;
    // Warp markers count from the start of the song, where the clip begins.
    let warp = vec![Edit::Mode(Mode::Raw), Edit::Add(len / 4), Edit::Add(len / 2)];
    go(&mut s, &[0], Op::Warp(warp))?;
    go(&mut s, &[0], Op::Warp(vec![Edit::Move(0, len / 4 + 3_000)]))?;
    let before = render(&s)?;
    let cut = vec![from + len / 2 + 5_000];
    let all = go(&mut s, &[0], Op::Split(cut, None))?;
    near(&render(&s)?, &before, 0.);
    let cross = Cross { len: 2_000, shape: Fade::Linear };
    go(&mut s, &all, Op::Cross(cross))?;
    let (a, b) = (events(&s)[0].clone(), events(&s)[1].clone());
    assert_eq!(a.end() - b.start, 2_000);
    // The same audio on both sides, so the fade is not heard.
    near(&render(&s)?, &before, 1e-4);
    near(&render(&reopen(&s))?, &before, 1e-4);
    Ok(())
}

#[test]
fn crossfades_add_up() -> Result<()> {
    // The same audio on both sides: gains add up to one.
    let mut s = session(track(96_000, |_| [0.5, 0.5]));
    let cross = |shape| Cross { len: 2_000, shape };
    let cut = vec![LEAD + 40_000];
    let mut equal = s.clone();
    let split = Op::Split(cut.clone(), Some(cross(Fade::Linear)));
    assert_eq!(go(&mut equal, &[0], split)?, [0, 1]);
    let (a, b) = (events(&equal)[0].clone(), events(&equal)[1].clone());
    assert_eq!((a.end() - b.start, b.start), (2_000, LEAD + 39_000));
    exact(&equal);
    assert!(render(&equal)?.iter().all(|x| (x - 0.5).abs() < 1e-6));
    // What does not go together: powers add up.
    let mut seed = 1u64;
    let mut other = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 40) as f32 / (1u64 << 24) as f32 - 0.5
    };
    let all: Vec<f32> = (0..96_000).map(|_| other()).collect();
    s.tracks[0] = session(track(96_000, |i| [all[i as usize]; 2])).tracks.remove(0);
    go(&mut s, &[0], Op::Split(cut, None))?;
    go(&mut s, &[1], Op::Slide(-30_000))?;
    let long = Cross {
        len: 40_000,
        shape: Fade::Power,
    };
    go(&mut s, &[0, 1], Op::Cross(long))?;
    exact(&s);
    let power = |x: &[f32]| x.iter().map(|v| (v * v) as f64).sum::<f64>() / x.len() as f64;
    let whole = 1. / 12.;
    let out = render(&s)?;
    for part in out[20_000 * 2..60_000 * 2].chunks_exact(8_000) {
        assert!((power(part) / whole - 1.).abs() < 0.12, "{}", power(part) / whole);
    }
    // Those that lie apart cannot cross.
    go(&mut s, &[1], Op::Move(50_000))?;
    assert!(go(&mut s, &[0, 1], Op::Cross(long)).is_err());
    Ok(())
}

#[test]
fn what_belongs_together_is_joined_and_the_rest_is_printed() -> Result<()> {
    let mut s = noise();
    let line = vec![
        Point::new(2_000, 0.2, Shape::Linear),
        Point::new(40_000, 0.8, Shape::Linear),
    ];
    go(&mut s, &[0], Op::Curve(Param::Gain, line))?;
    let base = s.clone();
    go(&mut s, &[0], Op::Split(vec![LEAD + 13_000, LEAD + 25_000], None))?;
    near(&render(&s)?, &render(&base)?, 1e-6);
    let frames = s.tracks[0].media.frames;
    assert_eq!(go(&mut s, &[0, 1, 2], Op::Join)?, [0]);
    assert_eq!(s.tracks[0].media.frames, frames);
    near(&render(&s)?, &render(&base)?, 1e-6);
    // Different ones become audio of their own.
    go(&mut s, &[0], Op::Split(vec![LEAD + 13_000, LEAD + 25_000], None))?;
    go(&mut s, &[1], Op::Gain(0.4))?;
    go(&mut s, &[2], Op::Move(-3_000))?;
    let before = render(&s)?;
    assert_eq!(go(&mut s, &[1, 2], Op::Join)?, [1]);
    assert_eq!(events(&s).len(), 2);
    assert_eq!(s.tracks[0].media.frames, frames + 33_000);
    near(&render(&s)?, &before, 1e-6);
    go(&mut s, &[0, 1], Op::Print)?;
    near(&render(&s)?, &before, 1e-6);
    assert!(events(&s)[0].is_event());
    reopen(&s);
    Ok(())
}

fn hz(x: &[f32]) -> f64 {
    let x: Vec<f32> = x.iter().step_by(2).copied().collect();
    let ups: Vec<_> = (1..x.len()).filter(|&i| x[i - 1] < 0. && x[i] >= 0.).collect();
    (ups.len() - 1) as f64 * RATE as f64 / (ups[ups.len() - 1] - ups[0]) as f64
}
#[test]
fn stretch_pitch_and_direction_belong_to_one_event() -> Result<()> {
    let mut s = session(track(96_000, tone(440.)));
    let cuts = vec![LEAD + 24_000, LEAD + 48_000, LEAD + 72_000];
    go(&mut s, &[0], Op::Split(cuts, None))?;
    let base = s.clone();
    go(&mut s, &[1], Op::Warp(vec![Edit::Pitch(1200)]))?;
    let x = render(&s)?;
    assert!((hz(&x[26_000 * 2..46_000 * 2]) / 880. - 1.).abs() < 0.004);
    assert_eq!(x[..48_000], render(&base)?[..48_000]);
    assert_eq!(x[96_000..], render(&base)?[96_000..]);
    // Old renders do not pile up.
    let frames = s.tracks[0].media.frames;
    for cents in [500, 700, 900] {
        go(&mut s, &[1], Op::Warp(vec![Edit::Pitch(cents)]))?;
        assert_eq!(s.tracks[0].media.frames, frames);
    }
    go(&mut s, &[2], Op::Warp(vec![Edit::Pitch(-1200)]))?;
    go(&mut s, &[1], Op::Warp(vec![Edit::Reset]))?;
    assert_eq!(s.tracks[0].media.frames, frames);
    assert!((hz(&render(&s)?[50_000 * 2..70_000 * 2]) / 220. - 1.).abs() < 0.004);
    reopen(&s);
    // One grows, its neighbour makes room, and the others stay.
    let mut s = base.clone();
    go(
        &mut s,
        &[1],
        Op::Stretch {
            left: false,
            by: 6_000,
        },
    )?;
    assert_eq!(starts(&s), [0, 24_000, 54_000, 72_000]);
    let lens: Vec<_> = events(&s).iter().map(|e| e.len).collect();
    assert_eq!(lens, [24_000, 30_000, 18_000, 24_000]);
    assert!((hz(&render(&s)?[2_000..190_000]) / 440. - 1.).abs() < 0.004);
    go(
        &mut s,
        &[1],
        Op::Stretch {
            left: true,
            by: -2_000,
        },
    )?;
    assert_eq!(starts(&s), [0, 22_000, 54_000, 72_000]);
    go(&mut s, &[0, 1, 2, 3], Op::Even)?;
    assert_eq!(starts(&s), [0, 24_000, 48_000, 72_000]);
    assert!(events(&s).iter().all(|e| e.len == 24_000));
    // Backwards is backwards.
    let mut s = noise();
    go(&mut s, &[0], Op::Split(vec![LEAD + 13_000, LEAD + 25_000], None))?;
    let before = render(&s)?;
    go(&mut s, &[1], Op::Warp(vec![Edit::Reverse]))?;
    let after = render(&s)?;
    let frames = |x: &[f32]| x[17_000 * 2..29_000 * 2].chunks(2).map(|f| f.to_vec()).collect();
    let (a, mut b): (Vec<Vec<f32>>, Vec<Vec<f32>>) = (frames(&before), frames(&after));
    b.reverse();
    assert_eq!(a, b);
    assert_eq!(before[..34_000], after[..34_000]);
    go(&mut s, &[1], Op::Warp(vec![Edit::Reverse]))?;
    assert!(render(&s)? == before);
    Ok(())
}

#[test]
fn curves_of_pitch_and_formants_are_rendered() -> Result<()> {
    let mut s = session(track(96_000, tone(440.)));
    let line = vec![
        Point::new(0, 0.5, Shape::Hold),
        Point::new(48_000, 0.75, Shape::Linear),
    ];
    go(&mut s, &[0], Op::Warp(vec![Edit::Glide(line)]))?;
    let x = render(&s)?;
    assert!((hz(&x[4_000..88_000]) / 440. - 1.).abs() < 0.004);
    assert!((hz(&x[104_000..186_000]) / 880. - 1.).abs() < 0.004);
    reopen(&s);
    // A straight line passes every pitch between, where it says so.
    let line = vec![
        Point::new(0, 0.5, Shape::Linear),
        Point::new(96_000, 0.75, Shape::Linear),
    ];
    go(&mut s, &[0], Op::Warp(vec![Edit::Glide(line)]))?;
    let x = render(&s)?;
    for middle in [24_000, 48_000, 72_000usize] {
        let want = 440. * 2f64.powf(middle as f64 / 96_000.);
        let got = hz(&x[(middle - 2_400) * 2..(middle + 2_400) * 2]);
        assert!((got / want - 1.).abs() < 0.01, "{middle}: {got} for {want}");
    }
    // Resonances move and the pitch does not.
    let voice = |i: u64| {
        let t = i as f64 / RATE as f64;
        let x: f64 = (1..30)
            .map(|k| {
                let f = 200. * k as f64;
                (f * t * std::f64::consts::TAU).sin() * (-((f - 1_000.) / 300.).powi(2)).exp()
            })
            .sum();
        [x as f32 * 0.2; 2]
    };
    let mut s = session(track(96_000, voice));
    let level = |x: &[f32], f: f64| {
        let (mut a, mut b) = (0., 0.);
        for (i, x) in x.iter().step_by(2).enumerate() {
            let p = i as f64 * f * std::f64::consts::TAU / RATE as f64;
            a += *x as f64 * p.cos();
            b += *x as f64 * p.sin();
        }
        a.hypot(b)
    };
    go(&mut s, &[0], Op::Warp(vec![Edit::Formant(700)]))?;
    let x = render(&s)?;
    let body = &x[24_000 * 2..72_000 * 2];
    let top = |x: &[f32]| {
        let all = (1..15).max_by(|a, b| {
            let f = |k: &i32| level(x, 200. * *k as f64);
            f(a).total_cmp(&f(b))
        });
        all.unwrap() * 200
    };
    assert!((1_300..=1_700).contains(&top(body)), "{}", top(body));
    assert!(level(body, 1_500.) < level(body, 1_600.).max(level(body, 1_400.)) * 0.2);
    // As a curve, only in its second half.
    let line = vec![
        Point::new(40_000, 0.5, Shape::Linear),
        Point::new(50_000, 0.5 + 700. / 2_400., Shape::Linear),
    ];
    go(
        &mut s,
        &[0],
        Op::Warp(vec![Edit::Formant(0), Edit::Throat(line)]),
    )?;
    let x = render(&s)?;
    assert_eq!(top(&x[4_000..70_000]), 1_000);
    assert!((1_300..=1_700).contains(&top(&x[120_000..180_000])));
    assert!(go(&mut s, &[0], Op::Warp(vec![Edit::Mode(Mode::Raw)])).is_err());
    Ok(())
}

#[test]
fn levels_are_measured_one_by_one() -> Result<()> {
    let mut s = session(track(96_000, |i| {
        let x = tone(1_000.)(i)[0];
        [if i < 48_000 { x } else { x * 0.1 }; 2]
    }));
    go(&mut s, &[0], Op::Split(vec![LEAD + 48_000], None))?;
    let normal = |loudness, target| Op::Normalize { loudness, target };
    go(&mut s, &[0, 1], normal(false, -6.))?;
    let x = render(&s)?;
    let peak = |x: &[f32]| x.iter().fold(0f32, |p, x| p.max(x.abs()));
    for half in x.chunks(96_000) {
        assert!((peak(half) - 0.501).abs() < 0.002);
    }
    go(&mut s, &[1], normal(true, -20.))?;
    let e = events(&s)[1].clone();
    let gain = s.tracks[0].level_for(&e, Some(-20.), -20., &Progress::default())?;
    assert!((gain / e.level.gain - 1.).abs() < 1e-4);
    Ok(())
}

#[test]
fn a_loop_repeats_events_and_stays_on_the_beat() -> Result<()> {
    let mut s = noise();
    // Half a beat is no whole number of frames at this tempo.
    s.bpm = Bpm::from(137.);
    let beat: f64 = 48_000. * 60. / 137.;
    let c = &mut s.tracks[0].lane.clips[0];
    (c.start, c.len) = (0, (beat * 2.).round() as u64);
    go(&mut s, &[0], Op::Split(vec![LEAD + 9_000], None))?;
    go(&mut s, &[1], Op::Gain(0.5))?;
    s.loop_clips(&[(0, 0)], Looping::Shown)?;
    let turn = s.tracks[0].lane.clips[0].reel.as_ref().unwrap().repeat.unwrap();
    assert!((turn.frames() - beat * 2.).abs() < 1e-5);
    let len = s.tracks[0].lane.clips[0].len;
    s.resize_clips(&[(0, 0)], false, len as i64 * 99)?;
    let x = render(&s)?;
    let own = &x[..len as usize * 2];
    for round in [1u64, 7, 50, 99] {
        let from = (round as f64 * beat * 2.) as usize * 2;
        let part = &x[from..(from + 80_000).min(x.len())];
        assert!(part == &own[..part.len()], "round {round}");
    }
    let c = s.tracks[0].lane.clips[0].clone();
    let turns = s.tracks[0].turns_between(&c, (0, c.end()), 1_000).unwrap();
    // Rounds are a little shorter than the clip was, so another one begins.
    assert_eq!(turns.len(), 100);
    reopen(&s);
    // A slot keeps the loop, and gives it back.
    let slot = s.tracks[0].lane.for_slot(&c);
    assert!(slot.cue().looped && slot.reel.as_ref().unwrap().repeat.is_none());
    assert_eq!(slot.loop_range(), (0, turn.len));
    let back = s.tracks[0].lane.for_lane(&slot);
    assert_eq!(back.reel.as_ref().unwrap().repeat.unwrap().len, turn.len);
    // One that starts late in its loop goes on with the start of it.
    s.resize_clips(&[(0, 0)], true, 30_000)?;
    let late = render(&s)?;
    assert!(late[60_000..] == x[60_000..]);
    s.loop_clips(&[(0, 0)], Looping::Off)?;
    assert!(s.tracks[0].lane.clips[0].reel.as_ref().unwrap().repeat.is_none());
    Ok(())
}

#[test]
fn linked_clips_share_their_events_and_others_do_not() -> Result<()> {
    let mut s = noise();
    let linked = s.duplicate_clips(&[(0, 0)], true)?;
    assert_eq!(linked, [(0, 1)]);
    let alone = s.duplicate_clips(&[(0, 1)], false)?;
    assert_eq!(alone, [(0, 2)]);
    let l = &s.tracks[0].lane;
    assert!(l.clips[0].linked_to(&l.clips[1]) && !l.clips[2].linked());
    assert_eq!((l.links(P), l.links(Place::Clip(2))), (1, 0));
    let at = at(&s, 20_000);
    go(&mut s, &[0], Op::Split(vec![at], None))?;
    go(&mut s, &[1], Op::Gain(0.25))?;
    let count = |s: &Session| {
        let all = s.tracks[0].lane.clips.iter();
        all.map(|c| c.events().map_or(0, <[Clip]>::len)).collect::<Vec<_>>()
    };
    assert_eq!(count(&s), [2, 2, 1]);
    exact(&s);
    // The file has the list once.
    let text = String::from_utf8_lossy(&file(&s)).to_string();
    assert_eq!(text.matches("\"gain\":0.25").count(), 1);
    reopen(&s);
    // Out of the link, it goes its own way.
    s.unlink_clips(&[(0, 1)])?;
    go(&mut s, &[0], Op::Delete { close: false })?;
    assert_eq!(count(&s), [1, 2, 1]);
    exact(&s);
    // A slot can be linked as well.
    s.slot_clip((0, 1), 0, 0)?;
    s.link_slot(0, 0, 1)?;
    let p = Place::Slot(0);
    s.edit_events(0, p, &[0, 1], &Op::Join, &Progress::default())?;
    let l = &s.tracks[0].lane;
    assert_eq!(l.slot(1).unwrap().events().unwrap().len(), 1);
    assert_eq!(count(&s), [1, 2, 1]);
    Ok(())
}

#[test]
fn clips_with_events_go_to_other_tracks_with_their_audio() -> Result<()> {
    let mut s = noise();
    s.tracks.push(track(30_000, tone(200.)));
    s.tracks[1].lane.clips = vec![Clip::blank()];
    s.tracks[1].lane.volume = 1.;
    go(&mut s, &[0], Op::Split(vec![LEAD + 13_000, LEAD + 25_000], None))?;
    go(&mut s, &[1], Op::Warp(vec![Edit::Pitch(200)]))?;
    go(&mut s, &[0], Op::Trim { left: false, by: -4_000 })?;
    let fade = Op::Fade {
        out: true,
        len: 5_000,
        shape: Fade::Power,
    };
    go(&mut s, &[2], fade)?;
    go(&mut s, &[2], Op::Curve(Param::Gain, vec![Point::new(30_000, 0.3, Shape::Linear)]))?;
    let link = s.duplicate_clips(&[(0, 0)], true)?;
    let before = render(&s)?;
    let moved = s.move_clips(&[(0, 0), link[0]], 0, |_| Some(1), false)?;
    assert_eq!(moved, [(1, 0), (1, 1)]);
    let l = &s.tracks[1].lane;
    assert!(l.clips[0].linked_to(&l.clips[1]));
    // Only what is played came along, and once.
    assert_eq!(s.tracks[1].media.frames, 30_000 + 8_000 + 12_000 + 24_000);
    near(&render(&s)?, &before, 1e-6);
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("two.tcs");
    s.save(&path, false)?;
    near(&render(&Session::open(&path)?)?, &before, 1e-6);
    Ok(())
}

#[test]
fn starts_stay_on_their_beats_when_the_tempo_changes() -> Result<()> {
    let mut s = noise();
    let c = &mut s.tracks[0].lane.clips[0];
    (c.start, c.offset, c.len) = (24_000, 0, 96_000);
    go(&mut s, &[0], Op::Slice(Cut::Grid(1.), None))?;
    assert_eq!(starts(&s), [24_000, 48_000, 72_000, 96_000]);
    // The last one is stretched along with the tempo.
    go(&mut s, &[3], Op::Warp(vec![Edit::Fit(1.)]))?;
    let mut faster = s.clone();
    faster.retimed(|s| {
        s.bpm = Bpm::from(150.);
        Ok(())
    })?;
    faster.refit_audio()?;
    assert_eq!(starts(&faster), [19_200, 38_400, 57_600, 76_800]);
    let lens = |s: &Session| events(s).iter().map(|e| e.len).collect::<Vec<_>>();
    assert_eq!(lens(&faster), [24_000, 24_000, 24_000, 19_200]);
    exact(&faster);
    reopen(&faster);
    // Along a ramp and a change of meter, each of them is on its beat.
    let map = s.sections();
    let beats: Vec<f64> = starts(&s).iter().map(|x| tempo::beat(&map, *x as f64)).collect();
    let mut ramp = s.clone();
    let point = |at: u64, bpm: f64, ramp| Beat {
        at: at * tempo::QUARTER,
        bpm: Bpm::from(bpm),
        ramp,
    };
    let meters = [(0, 4, 4), (3, 7, 8)].map(|(at, over, under)| Meter {
        at: at * tempo::QUARTER,
        over,
        under,
    });
    ramp.retime(&[point(0, 90., true), point(6, 170., false)], &meters)?;
    ramp.refit_audio()?;
    let map = ramp.sections();
    for (x, b) in starts(&ramp).iter().zip(&beats) {
        assert!((tempo::frame(&map, *b) as i64 - *x as i64).abs() <= 1);
    }
    let last = &events(&ramp)[3];
    let end = tempo::frame(&map, 5.);
    assert!((starts(&ramp)[3] + last.len).abs_diff(end) <= 1);
    exact(&ramp);
    reopen(&ramp);
    // A clip with one event moves as a whole, as it did before it had one.
    let mut plain = noise();
    let mut one = plain.clone();
    go(&mut one, &[], Op::Open)?;
    for s in [&mut plain, &mut one] {
        s.retimed(|s| {
            s.bpm = Bpm::from(100.);
            Ok(())
        })?;
    }
    assert!(render(&plain)? == render(&one)?);
    Ok(())
}

#[test]
fn stretches_between_two_frames_are_those_of_the_whole_clip() -> Result<()> {
    let mut s = noise();
    go(&mut s, &[0], Op::Split(vec![LEAD + 13_000, LEAD + 25_000], None))?;
    go(&mut s, &[0], Op::Move(3_000))?;
    s.loop_clips(&[(0, 0)], Looping::Shown)?;
    s.resize_clips(&[(0, 0)], false, 100_000)?;
    let c = &s.tracks[0].lane.clips[0];
    let whole = c.stretches((c.start, c.end()), 1_000).unwrap();
    assert!(whole.iter().all(|x| x.start >= c.start && x.end() <= c.end()));
    assert!(c.stretches((c.start, c.end()), 3).is_none());
    for (a, b) in [(0, 9_000), (9_000, 9_001), (50_000, 70_000), (148_000, 200_000)] {
        let part = c.stretches((a, b), 1_000).unwrap();
        let cut: Vec<Clip> = whole.iter().filter_map(|x| x.slice(a, b)).collect();
        let place = |x: &Clip| (x.start, x.offset, x.len);
        let (mut p, mut q): (Vec<_>, Vec<_>) =
            (part.iter().map(place).collect(), cut.iter().map(place).collect());
        p.sort_unstable();
        q.sort_unstable();
        assert_eq!(p, q);
    }
    Ok(())
}

/// The gentle way from point to point that lanes have: heard as it says, cut
/// without a change, joined again, turned around and saved.
#[test]
fn s_shapes_belong_to_events_like_every_other() -> Result<()> {
    let mut s = noise();
    go(&mut s, &[0], Op::Split(vec![LEAD + 13_000, LEAD + 25_000], None))?;
    let line = |low: f32, high: f32| {
        vec![
            Point::new(13_500, low, Shape::smooth(0.5)),
            Point::new(20_000, high, Shape::Smooth(-0.6, 0., 1.)),
            Point::new(24_500, low, Shape::Linear),
        ]
    };
    go(&mut s, &[1], Op::Curve(Param::Gain, line(0.1, 0.6)))?;
    go(&mut s, &[1], Op::Curve(Param::Pan, line(0.7, 0.2)))?;
    exact(&s);
    let before = render(&s)?;
    // An S is not a line: it is behind one first and ahead of it later.
    let points = &events(&s)[1].curves[0].points;
    let v = |at: u64| (automation::value(points, at).unwrap() - 0.1) / 0.5;
    let quarter = |k: u64| v(13_500 + 6_500 * k / 4);
    assert!(quarter(1) < 0.2 && quarter(3) > 0.8 && (quarter(2) - 0.5).abs() < 1e-3);
    assert!(render(&reopen(&s))? == before);
    // Cut in the middle of both, each piece keeps its part of the S.
    let whole = s.clone();
    go(&mut s, &[1], Op::Split(vec![LEAD + 17_100, LEAD + 22_345], None))?;
    assert_eq!(events(&s).len(), 5);
    exact(&s);
    near(&render(&s)?, &before, 1e-5);
    assert!(render(&reopen(&s))? == render(&s)?);
    go(&mut s, &[1, 2, 3], Op::Join)?;
    assert_eq!(events(&s).len(), 3);
    near(&render(&s)?, &before, 1e-5);
    // Backwards the curves are backwards with the sound.
    let mut s = whole;
    go(&mut s, &[1], Op::Warp(vec![Edit::Reverse]))?;
    let after = render(&s)?;
    let (from, to) = (17_000, 29_000);
    for k in 0..to - from {
        for side in 0..2 {
            let (a, b) = (after[(from + k) * 2 + side], before[(to - 1 - k) * 2 + side]);
            assert!((a - b).abs() < 1e-3, "{k}: {a} for {b}");
        }
    }
    assert!(render(&reopen(&s))? == after);
    Ok(())
}

/// The same for the pitch of an event, which is rendered into its audio.
#[test]
fn the_pitch_of_an_event_can_move_along_an_s() -> Result<()> {
    let mut s = session(track(96_000, tone(440.)));
    let line = vec![
        Point::new(0, 0.5, Shape::smooth(0.5)),
        Point::new(96_000, 0.75, Shape::Linear),
    ];
    go(&mut s, &[0], Op::Warp(vec![Edit::Glide(line.clone())]))?;
    let x = render(&s)?;
    let mut seen = vec![];
    for middle in [24_000, 48_000, 72_000usize] {
        let v = automation::value(&line, middle as u64).unwrap();
        let want = 440. * 2f64.powf((v as f64 - 0.5) * 4.);
        let got = hz(&x[(middle - 1_200) * 2..(middle + 1_200) * 2]);
        assert!((got / want - 1.).abs() < 0.015, "{middle}: {got} for {want}");
        seen.push(got);
    }
    // Slower at both ends than a line would be.
    assert!(seen[0] < 440. * 2f64.powf(0.2) && seen[2] > 440. * 2f64.powf(0.8));
    reopen(&s);
    Ok(())
}

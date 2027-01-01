// SPDX-License-Identifier: GPL-3.0-or-later
//! What a bounce takes has to be what a playback has at the same place, sample
//! by sample. The playback here is the real one, and hears the place through a
//! bus of its own that nothing else plays on.
use super::*;
use crate::audio::{
    automation::Param,
    graph_tests::{newer, noise, song},
    modular,
    routing::{Key, Output, Send},
};
use session::{launcher::Motion, Clip};
use std::fs;

const SONGS: u64 = if cfg!(debug_assertions) { 3 } else { 36 };

fn whole(s: &Session) -> Cut {
    Cut {
        from: 0,
        to: s.end(),
        limit: s.end(),
        quiet: false,
        all: None,
    }
}
fn tap(spot: Spot, point: Point, cuts: Vec<Cut>) -> Tap {
    Tap {
        spot,
        point,
        returns: false,
        alone: false,
        trim: None,
        cuts,
    }
}
const ALONE: Share = Share { done: 0, total: 1 };
fn pcm(p: &Printed) -> Result<Vec<f32>> {
    let mut out = vec![];
    for x in &p.prints {
        p.each(x, |pcm| {
            out.extend_from_slice(pcm);
            Ok(())
        })?;
    }
    Ok(out)
}
fn one(s: &Session, t: Tap) -> Result<Vec<f32>> {
    let dir = tempfile::tempdir()?;
    let all = take(s, &[t], dir.path(), ALONE, &Progress::default())?;
    pcm(&all[0])
}
/// The same song with nothing but one place of it on its way out.
fn heard_at(s: &Session, spot: Spot, point: Point) -> Result<Session> {
    let mut s = s.clone();
    open(&mut s, &[tap(spot, point, vec![])]);
    s.master = 1.;
    if let (Spot::Track(i), Point::Raw) = (spot, point) {
        let notes = s.tracks[i].sequence().is_ok();
        let l = &mut s.tracks[i].lane;
        // Off, and still there for the modulators that live on them.
        l.fx = Fx::Dry;
        l.chain.iter_mut().for_each(|d| d.enabled = false);
        l.sound.modules.iter_mut().for_each(|m| m.on = false);
        l.modular.enabled &= notes;
        (l.depth, l.pan_depth) = (0., 0.);
        l.automation.clear();
        l.pan_curve.clear();
        l.routing.dynamics.key = Key::None;
        // Modulators may move each other on their way to the instrument.
        let plays = |p: &Param| {
            let by = matches!(p, Param::Modulator { .. } | Param::Route { .. });
            by || printed_with(p, notes) || matches!(p, Param::Node { .. })
        };
        l.curves.retain(|c| plays(&c.param));
        let routes = l.modulation.list.iter_mut().flat_map(|m| &mut m.routes);
        routes.for_each(|r| r.on &= plays(&r.to));
    }
    for t in &mut s.tracks {
        let out = &mut t.lane.routing.output;
        if *out == Output::Master {
            *out = Output::Off;
        }
    }
    for b in &mut s.routing.buses {
        if b.output == Output::Master {
            b.output = Output::Off;
        }
    }
    // Cues are blended into what this playback gives out.
    s.tracks.iter_mut().for_each(|t| t.lane.routing.cue = false);
    s.routing.buses.iter_mut().for_each(|b| b.cue = false);
    let m = &mut s.routing.master;
    m.blend = 0.;
    for curves in [&mut m.curves, &mut s.globals.curves] {
        curves.retain(|c| c.param != Param::CueMix);
    }
    let moves = m.modulation.list.iter_mut().flat_map(|m| &mut m.routes);
    moves.for_each(|r| r.on &= r.to != Param::CueMix);
    if point != Point::Strip {
        // A mute that moves belongs to the strip, and stays there. What goes
        // past the fader is silent with it too.
        let quiet = |curves: &mut Vec<automation::Curve>, all: &mut modulation::Modulators| {
            curves.retain(|c| c.param != Param::Mute);
            let routes = all.list.iter_mut().flat_map(|m| &mut m.routes);
            routes.for_each(|r| r.on &= r.to != Param::Mute);
        };
        match spot {
            Spot::Track(i) => {
                let l = &mut s.tracks[i].lane;
                quiet(&mut l.curves, &mut l.modulation);
            }
            Spot::Bus(id) => {
                let b = s.routing.buses.iter_mut().find(|b| b.id == id);
                let b = b.context("No bus")?;
                quiet(&mut b.curves, &mut b.modulation);
            }
            Spot::Folder(_) => (),
        }
    }
    let bus = s.routing.add("Here")?;
    let send = Send {
        bus,
        level: QUIET,
        pre: point != Point::Strip,
    };
    match spot {
        Spot::Track(i) => s.tracks[i].lane.routing.sends.push(send),
        Spot::Bus(id) => {
            let b = s.routing.buses.iter_mut().find(|b| b.id == id);
            b.context("No bus")?.sends.push(send);
        }
        Spot::Folder(_) => bail!("Not here"),
    }
    Ok(s)
}
/// The same song with a clip that nobody hears behind its end, up to where a
/// block of the engine ends.
fn running_on(s: &Session) -> Result<Session> {
    let mut s = s.clone();
    let start = s.end();
    let len = start.next_multiple_of(BLOCK as u64) - start;
    if len > 0 {
        let mut lanes = s.tracks.iter_mut().map(|t| &mut t.lane.clips);
        let long = |c: &&Clip| c.len >= len;
        let (clips, c) = lanes
            .find_map(|l| l.iter().find(long).cloned().map(|c| (l, c)))
            .context("No clip is long enough")?;
        clips.push(Clip {
            start,
            len,
            silent: true,
            ..c
        });
    }
    Ok(s)
}
/// So low that nothing is cut off on its way to a device, and without a loss.
const QUIET: f32 = 1. / 64.;
fn live(s: &Session, frames: u64) -> Result<Vec<f32>> {
    let (_play, mut ear) = Playback::silent(s, 0, false)?;
    let mut out = ear.hear(frames as usize);
    out.resize(frames as usize, [0.; 2]);
    Ok(out.as_flattened().to_vec())
}
/// The same samples. The way that live play takes from here to the output has a
/// pan in the middle, whose far side is a cosine that misses zero by 6e-17. It
/// shows only where the other channel is all there is. Where a patch plays far
/// beyond full scale it grows with that one, by as much for every pan it goes
/// through: four of them make up `OTHER`.
const LEAK: f32 = 1e-15;
const OTHER: f32 = 2.5e-16;
#[track_caller]
fn equal(a: &[f32], b: &[f32], what: &str) {
    if let Some(why) = differs(a, b) {
        panic!("{what}: {why}");
    }
}
fn differs(a: &[f32], b: &[f32]) -> Option<String> {
    if a.len() != b.len() {
        return Some(format!("{} samples and not {}", a.len(), b.len()));
    }
    let leak = |n: usize| LEAK.max(b.get(n ^ 1).map_or(0., |x| x.abs() * OTHER));
    let other = |n: &usize| a[*n] != b[*n] && (a[*n] - b[*n]).abs() > leak(*n);
    let n = (0..a.len()).find(other)?;
    let worst = a.iter().zip(b).map(|(a, b)| (a - b).abs());
    let worst = worst.fold(0f32, f32::max);
    Some(format!(
        "frame {} is {} and not {}, beside {:?} and {:?}, {worst} at most",
        n / 2,
        a[n],
        b[n],
        a.get(n ^ 1),
        b.get(n ^ 1),
    ))
}

/// Songs of all kinds, with a track or bus of each taken at this point. Where
/// chance makes too many of them silent there, or sums up more than one in
/// twelve in another order, more songs follow.
fn as_live(
    point: Point,
    songs: std::ops::Range<u64>,
    make: fn(u64) -> Result<Session>,
) -> Result<()> {
    let (few, most) = (
        songs.end - songs.start,
        songs.start..songs.start + 4 * SONGS,
    );
    let (mut count, mut loud) = (0, 0);
    let mut wrong = vec![];
    let mut sums = 0;
    for seed in most {
        if seed >= songs.end && loud > count / 4 && sums * 12 <= count {
            break;
        }
        count += 1;
        let mut s = make(seed)?;
        // What is deactivated is not bounced.
        let tracks = (0..s.tracks.len()).filter(|i| !s.tracks[*i].lane.rest.track);
        let mut spots: Vec<_> = tracks.map(Spot::Track).collect();
        if point != Point::Raw {
            let buses = s.routing.buses.iter().filter(|b| !b.off);
            spots.extend(buses.map(|b| Spot::Bus(b.id)));
        }
        if spots.is_empty() {
            continue;
        }
        let spot = spots[seed as usize % spots.len()];
        if matches!(spot, Spot::Track(i) if s.tracks[i].lane.midi.output.is_some()) {
            continue;
        }
        if let (Spot::Track(i), true) = (spot, point != Point::Strip) {
            // The room of a track belongs to its sends, but is heard in those
            // ahead of the fader too. See the test of its own.
            let l = &mut s.tracks[i].lane;
            l.send = 0.;
            l.curves.retain(|c| c.param != Param::Room);
            for m in &mut l.modulation.list {
                m.routes
                    .iter_mut()
                    .for_each(|r| r.on &= r.to != Param::Room);
                // One that listens to its own track or takes from its patch hears
                // devices, which are off where nothing but the clips is wanted.
                let hears = m.kind.listens() || m.kind == modulation::Kind::Offered;
                m.on &= point != Point::Raw || !hears;
            }
            // So does a patch that listens to its own track, or to one that has
            // some of it on whatever way.
            if point == Point::Raw && crate::audio::routing::upstream(&s, &[], &[i])?[i] {
                let nodes = s.tracks[i].lane.modular.nodes.iter_mut();
                let ears = nodes.filter(|n| n.kind == modular::Kind::Sidechain);
                ears.for_each(|n| n.params[0] = 0.);
            }
        }
        let mut got = one(&s, tap(spot, point, vec![whole(&s)]))?;
        // The output of a playback ends at full scale, which few of them reach.
        got.iter_mut()
            .for_each(|x| *x = x.clamp(-1. / QUIET, 1. / QUIET));
        let there = heard_at(&s, spot, point)?;
        let mut want = live(&there, s.end())?;
        want.iter_mut().for_each(|x| *x /= QUIET);
        loud += u64::from(want.iter().any(|x| x.abs() > 1e-3));
        // A song that ends within a block of the engine has its last frames in a
        // short one, while a bounce runs on for what is late.
        let last = got.len().min(s.end() as usize / BLOCK * BLOCK * 2);
        let near = |(a, b): (&f32, &f32)| (a - b).abs() < 1e-6;
        if let Some(why) = differs(&got[..last], &want[..last]) {
            // One more bus may change the order in which others are summed up,
            // and with it the last bit of what a track listens to. The bounce of
            // that very song still has to be exact.
            let mut same = one(&there, tap(spot, point, vec![whole(&s)]))?;
            same.iter_mut()
                .for_each(|x| *x = x.clamp(-1. / QUIET, 1. / QUIET));
            let exact = differs(&same[..last], &want[..last]).is_none();
            if exact && got.iter().zip(&want).all(near) {
                sums += 1;
                continue;
            }
            wrong.push(format!("song {seed}, {spot:?}: {why}"));
            continue;
        }
        // The room of a track takes a block as a whole, so its last bit in front
        // of the end goes by what comes behind it: nothing in live play, and what
        // is late in a bounce. How far that is off grows with the loudest sound.
        let top = want.iter().fold(1f32, |a, x| a.max(x.abs()));
        let mut end = got[last..].iter().zip(&want[last..]);
        if !end.all(|(a, b)| (a - b).abs() < 1e-6 * top) {
            wrong.push(format!("song {seed}, {spot:?}: the last block"));
        }
        // Where live play runs on as well, there is nothing to allow for.
        let mut on = live(&running_on(&there)?, s.end().next_multiple_of(BLOCK as u64))?;
        on.iter_mut().for_each(|x| *x /= QUIET);
        if let Some(why) = differs(&got[last..], &on[last..got.len()]) {
            wrong.push(format!("song {seed}, {spot:?}: the last block, whole: {why}"));
        }
    }
    println!("{loud} of {count} songs were heard there, {sums} summed up otherwise");
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(loud > few / 4 && loud > count / 4, "{loud} of {count}");
    assert!(sums * 12 <= count, "{sums} of {count}");
    Ok(())
}
#[test]
fn ahead_of_the_devices_it_is_what_live_play_has() -> Result<()> {
    as_live(Point::Raw, 0..SONGS, song)
}
#[test]
fn ahead_of_the_fader_it_is_what_live_play_has() -> Result<()> {
    as_live(Point::Devices, 100..100 + SONGS, song)
}
#[test]
fn behind_the_fader_it_is_what_live_play_has() -> Result<()> {
    as_live(Point::Strip, 200..200 + SONGS, song)
}
/// Songs with every device, note effect and module there is, along a tempo that
/// changes, with sides of the crossfader and deactivated parts.
#[test]
fn everything_newer_is_what_live_play_has_at_every_point() -> Result<()> {
    for (k, point) in (0..).zip(Point::ALL) {
        let from = 300 + k * 100;
        as_live(point, from..from + SONGS, |seed| {
            let mut s = newer(seed)?;
            along_a_curve(&mut s, seed)?;
            Ok(s)
        })?;
    }
    Ok(())
}
pub(crate) fn along_a_curve(s: &mut Session, seed: u64) -> Result<()> {
    use session::tempo::{Bpm, Meter, Point, QUARTER};
    let at = |beats: u64, bpm: f64, ramp| Point {
        at: beats * QUARTER,
        bpm: Bpm::near(bpm),
        ramp,
    };
    let own = s.bpm.f64().min(200.);
    let points = [
        at(0, s.bpm.f64(), !seed.is_multiple_of(3)),
        at(2, own * 1.31, false),
        at(3, own * 0.77, true),
        at(6, own * 1.1, false),
    ];
    let meters = [
        Meter {
            at: 0,
            over: 2,
            under: 4,
        },
        Meter {
            at: QUARTER * 2,
            over: 5,
            under: 8,
        },
    ];
    s.retime(&points, &meters)?;
    s.refit_audio()
}

#[test]
fn any_number_of_threads_takes_the_same() -> Result<()> {
    for seed in 100..100 + (SONGS / 4).max(1) {
        let s = song(seed)?;
        // What is deactivated is not bounced.
        let inside = |i: &usize| {
            let l = &s.tracks[*i].lane;
            l.midi.output.is_none() && !l.rest.track
        };
        let tracks = (0..s.tracks.len()).filter(inside);
        let mut taps: Vec<_> = tracks
            .map(|i| tap(Spot::Track(i), Point::ALL[i % 3], vec![whole(&s)]))
            .collect();
        let buses = s.routing.buses.iter().filter(|b| !b.off);
        taps.extend(buses.map(|b| tap(Spot::Bus(b.id), Point::Devices, vec![whole(&s)])));
        let mut first: Option<Vec<Vec<u32>>> = None;
        for threads in [1, 2, 4, 8] {
            pool::FORCED.set(threads);
            let dir = tempfile::tempdir()?;
            let all = take(&s, &taps, dir.path(), ALONE, &Progress::default())?;
            let all = all.iter().map(|p| {
                let bits = pcm(p)?.iter().map(|x| x.to_bits()).collect();
                Ok(bits)
            });
            let all = all.collect::<Result<Vec<Vec<u32>>>>()?;
            let first = first.get_or_insert_with(|| all.clone());
            assert!(*first == all, "song {seed} on {threads} threads");
        }
        pool::FORCED.set(0);
    }
    Ok(())
}

/// A song of one second and a half, with something on every track.
fn small() -> Result<Session> {
    let mut s = Session {
        tracks: vec![noise(60_000, 1)?, noise(60_000, 2)?],
        master: 1.,
        ..Session::default()
    };
    for t in &mut s.tracks {
        t.lane.volume = 0.8;
    }
    Ok(s)
}
fn echo(mix: f32) -> session::Device {
    let mut d = session::Device::new(Fx::Delay);
    (d.amount, d.feedback, d.mix) = (0.25, 50., mix.into());
    d
}

#[test]
fn cuts_are_parts_of_the_whole_and_tails_end_by_themselves() -> Result<()> {
    let mut s = small()?;
    let all = one(&s, tap(Spot::Track(0), Point::Devices, vec![whole(&s)]))?;
    let cuts = vec![
        Cut {
            from: 100,
            to: 7_000,
            limit: 7_000,
            quiet: false,
            all: None,
        },
        Cut {
            from: 7_000,
            to: 7_001,
            limit: 9_001,
            quiet: false,
            all: None,
        },
        Cut {
            from: 30_011,
            to: 60_000,
            limit: 80_000,
            quiet: true,
            all: None,
        },
    ];
    let dir = tempfile::tempdir()?;
    let t = tap(Spot::Track(0), Point::Devices, cuts);
    let got = take(&s, &[t], dir.path(), ALONE, &Progress::default())?;
    let lens: Vec<_> = got[0].prints.iter().map(Print::len).collect();
    // A dry clip gains nothing.
    assert_eq!(lens, [6_900, 2_001, 29_989]);
    let want = [&all[200..14_000], &all[14_000..18_002], &all[60_022..]].concat();
    equal(&pcm(&got[0])?, &want, "cuts");
    // An echo rings on for as long as it can be heard.
    s.tracks[0].lane.chain = vec![echo(50.)];
    let cut = |limit, quiet| Cut {
        from: 0,
        to: 60_000,
        limit,
        quiet,
        all: None,
    };
    let t = |c| tap(Spot::Track(0), Point::Devices, vec![c]);
    let long = one(&s, t(cut(60_000 + CEILING, true)))?;
    let fixed = one(&s, t(cut(60_000 + CEILING, false)))?;
    assert_eq!(fixed.len() as u64, (60_000 + CEILING) * 2);
    assert!(long.len() > 130_000 && long.len() < fixed.len() / 2);
    equal(&long, &fixed[..long.len()], "tail");
    assert!(fixed[long.len()..].iter().all(|x| x.abs() <= SILENCE));
    // A limit holds in either case.
    assert_eq!(one(&s, t(cut(61_000, true)))?.len(), 122_000);
    Ok(())
}

#[test]
fn the_room_and_the_fader_come_behind_the_devices() -> Result<()> {
    let mut s = small()?;
    let dry = one(&s, tap(Spot::Track(0), Point::Devices, vec![whole(&s)]))?;
    let l = &mut s.tracks[0].lane;
    (l.send, l.volume, l.pan) = (0.7, 0.3, -0.5);
    let again = one(&s, tap(Spot::Track(0), Point::Devices, vec![whole(&s)]))?;
    equal(&again, &dry, "ahead of the fader");
    let all = one(&s, tap(Spot::Track(0), Point::Strip, vec![whole(&s)]))?;
    s.tracks.truncate(1);
    equal(&all, &live(&s, 60_000)?, "behind it");
    Ok(())
}
#[test]
fn returns_come_with_a_folder_and_nothing_of_others_does() -> Result<()> {
    let mut s = small()?;
    s.tracks.push(noise(60_000, 3)?);
    s.fold_tracks(&[0, 1], "Both")?;
    let folder = s.folders[0].id;
    let hall = s.routing.add("Hall")?;
    for t in &mut s.tracks {
        t.lane.routing.sends = vec![Send {
            bus: hall,
            level: 0.5,
            pre: false,
        }];
    }
    let t = |returns| Tap {
        returns,
        ..tap(Spot::Folder(folder), Point::Strip, vec![whole(&s)])
    };
    // Alone in the song, the folder and what it sends is all there is.
    let mut alone = s.clone();
    alone.tracks[2].lane.clips[0].silent = true;
    equal(&one(&s, t(true))?, &live(&alone, 60_000)?, "with returns");
    let dry = one(&s, t(false))?;
    alone
        .tracks
        .iter_mut()
        .for_each(|t| t.lane.routing.sends.clear());
    equal(&dry, &live(&alone, 60_000)?, "without");
    Ok(())
}

fn slot(s: &mut Session, clip: Clip) {
    s.tracks[0].lane.slots = Some(vec![Some(clip)]);
}
#[test]
fn a_loop_goes_on_from_its_end_as_it_does_live() -> Result<()> {
    for (bpm, len, a) in [(120, 24_000, 0), (97, 29_691, 0), (120, 30_000, 6_000)] {
        let mut s = small()?;
        s.bpm = bpm.into();
        s.tracks[0].lane.chain = vec![echo(50.)];
        let mut clip = Clip {
            len,
            offset: 700,
            ..Clip::default()
        };
        clip.set_cue(|c| c.loop_start = a);
        slot(&mut s, clip.clone());
        let dir = tempfile::tempdir()?;
        let print = |tail| {
            let p = Progress::default();
            take_slot(&s, (0, 0), (Point::Devices, false), tail, dir.path(), ALONE, &p)
        };
        let got = pcm(&print(Some(CEILING))?)?;
        assert_eq!(got.len() as u64, len * 2);
        // What a later round is live, with the way to the loop ahead of it.
        // Where a round is no whole number of frames, their lengths differ, and
        // with them every echo of the round before.
        let motion = Motion::new(&clip, bpm, Rate::FILE);
        let rounds = 2 + SETTLE * RATE as u64 / (len - a);
        let frames = motion.plays(0, rounds);
        let mut there = heard_at(&s, Spot::Track(0), Point::Devices)?;
        there.markers.clear();
        let mut g = Graph::new(&there, 0, false)?;
        let (tx, _rx) = mpsc::channel();
        g.open_with(Some((Some(0), 0)), &tx);
        let (mut all, mut block) = (vec![], [[0.; 2]; BLOCK]);
        while (all.len() as u64) < frames {
            let n = g.block(&mut block)?;
            all.extend(block[..n].iter().map(|f| f.map(|x| x / QUIET)));
        }
        let all_even = (1..rounds).all(|n| motion.plays(0, n + 1) - motion.plays(0, n) == len - a);
        assert_eq!(all_even, bpm == 120);
        let off = |at: u64, age: u64| {
            let (x, y) = (&got[at as usize * 2..], all[age as usize]);
            (x[0] - y[0]).abs().max((x[1] - y[1]).abs())
        };
        let worst = (0..a).map(|k| off(k, k)).fold(0., f32::max);
        assert!(worst < 2. * SAME, "{worst} on the way at {bpm}");
        let round = |n: u64| {
            let start = motion.plays(0, n);
            let end = motion.plays(0, n + 1).min(start + len - a);
            // Rounds that never are the same are led over to each other.
            let end = if all_even { end } else { end - BLEND - 1 };
            let worst = (start..end).map(|age| off(a + age - start, age));
            (worst.fold(0., f32::max), start)
        };
        let best = (2..rounds).map(round).min_by(|a, b| a.0.total_cmp(&b.0));
        let (worst, start) = best.context("No round")?;
        assert!(worst < 2. * SAME, "{worst} at {bpm}");
        // And goes on where that one began, as if it had been there before.
        assert!(off(len - 1, start - 1) < 2. * SAME, "the seam at {bpm}");
        // Without a tail it is one dry pass, cut at its end.
        let dry = pcm(&print(None)?)?;
        let first: Vec<_> = all[..len as usize].as_flattened().to_vec();
        equal(&dry, &first, "dry");
        assert!(got != dry);
    }
    Ok(())
}
#[test]
fn a_single_pass_keeps_its_tail_and_its_entry() -> Result<()> {
    let mut s = small()?;
    s.tracks[0].lane.chain = vec![echo(50.)];
    let mut clip = Clip {
        len: 20_000,
        ..Clip::default()
    };
    clip.set_cue(|c| (c.looped, c.entry) = (false, 3_000));
    slot(&mut s, clip);
    let dir = tempfile::tempdir()?;
    let p = Progress::default();
    let t = Some(CEILING);
    let got = pcm(&take_slot(
        &s,
        (0, 0),
        (Point::Devices, false),
        t,
        dir.path(),
        ALONE,
        &p,
    )?)?;
    assert!(got.len() > 50_000);
    assert!(got[..6_000].iter().all(|x| *x == 0.));
    let mut there = s.clone();
    let l = &mut there.tracks[0].lane;
    (l.clips[0].offset, l.clips[0].len) = (3_000, 17_000);
    let want = one(
        &there,
        tap(
            Spot::Track(0),
            Point::Devices,
            vec![Cut {
                from: 0,
                to: 17_000,
                limit: 17_000 + CEILING,
                quiet: true,
                all: None,
            }],
        ),
    )?;
    equal(&got[6_000..], &want, "one pass");
    Ok(())
}

#[test]
fn a_bounce_that_is_cancelled_leaves_no_file() -> Result<()> {
    let s = small()?;
    let dir = tempfile::tempdir()?;
    let progress = Arc::new(Progress::default());
    let long = Cut {
        from: 0,
        to: 60_000,
        limit: 3600 * RATE as u64,
        quiet: false,
        all: None,
    };
    let stop = progress.clone();
    let path = dir.path().to_owned();
    let watcher = thread::spawn(move || {
        // There is a file, and there is sound in it.
        let long = |f: fs::DirEntry| f.metadata().map_or(0, |m| m.len());
        let begun = || fs::read_dir(&path).unwrap().flatten().any(|f| long(f) > 4_096);
        crate::audio::tests::wait("no file", begun);
        stop.cancel();
        std::time::Instant::now()
    });
    let t = tap(Spot::Track(0), Point::Strip, vec![long]);
    let why = take(&s, &[t], dir.path(), ALONE, &progress).map(drop);
    let late = watcher.join().unwrap().elapsed();
    assert!(why.unwrap_err().to_string().contains("cancelled"));
    assert_eq!(fs::read_dir(dir.path())?.count(), 0);
    println!("Stopped after {late:?}");
    Ok(())
}
/// Frames that a track is behind the cursor in the mixer.
pub(crate) fn late(s: &Session, node: usize) -> Result<usize> {
    let g = Graph::new(s, 0, false)?;
    Ok(g.router.as_ref().map_or(0, |r| r.late(node).0))
}

/// A mute that moves belongs to the strip, which the printed sound goes through
/// again.
#[test]
fn a_bus_is_taken_ahead_of_a_mute_that_moves() -> Result<()> {
    use crate::audio::automation::{Curve, Point as Knot, Shape};
    let mut s = small()?;
    let bus = s.routing.add("Both")?;
    for t in &mut s.tracks {
        t.lane.routing.output = Output::Bus(bus);
    }
    let at = |point| tap(Spot::Bus(bus), point, vec![whole(&s)]);
    let [ahead, behind] = [Point::Devices, Point::Strip].map(at);
    let open = [one(&s, ahead)?, one(&s, behind)?];
    let points = [(0, 0.), (20_000, 1.), (40_000, 0.)];
    s.routing.buses[0].curves = vec![Curve {
        param: Param::Mute,
        label: String::new(),
        points: points.map(|(at, x)| Knot::new(at, x, Shape::Hold)).to_vec(),
    }];
    let at = |point| tap(Spot::Bus(bus), point, vec![whole(&s)]);
    equal(&one(&s, at(Point::Devices))?, &open[0], "ahead");
    let shut = one(&s, at(Point::Strip))?;
    assert!(shut[60_000..70_000].iter().all(|x| *x == 0.));
    equal(&shut[..40_000], &open[1][..40_000], "before");
    Ok(())
}

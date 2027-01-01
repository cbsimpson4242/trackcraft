// SPDX-License-Identifier: GPL-3.0-or-later
//! The settings of the groove along curves of the song: notes move on the very
//! tick that a curve does, and whoever plays the song hears the same.
use super::*;
use crate::{
    audio::automation::{dice::Pass, lilt::*},
    session::{
        notefx::{Cue, Groove, Part, Plan, Song, Span, Spot},
        BAR, PPQ,
    },
};

const PROJECT: Owner = Owner::PROJECT;
/// A tempo at which no beat is a whole number of frames.
const BPM: u32 = 127;

fn param(b: Beat) -> Param {
    Param::Groove(b)
}
/// A note on every thirty-second, for some bars.
fn grid(bars: u32) -> Result<Session> {
    let mut seq = Sequence::new(BPM, bars);
    let step = PPQ / 8;
    let note = |k| Note {
        tick: k * step,
        key: 60,
        len: step / 2,
        velocity: 80,
        expression: Default::default(),
        ops: Default::default(),
    };
    seq.notes = (0..bars * BAR / step).map(note).collect();
    let track = session::sequence_track("Notes".into(), seq, Voice::Sine, 0, &[])?;
    let mut s = Session {
        master: 1.,
        bpm: BPM.into(),
        tracks: vec![track],
        ..Session::default()
    };
    s.play.groove = Groove {
        on: true,
        shuffle: 0,
        ..Groove::default()
    };
    s.use_phrases_everywhere()?;
    Ok(s)
}
/// Every attack of a track, with what the loop has played before it.
fn attacks(s: &Session, ahead: u64) -> Vec<Cue> {
    let t = &s.tracks[0];
    let Some(plan) = Plan::of(s, t, s.sections().into()) else {
        return vec![];
    };
    let mut out = vec![];
    for p in Plan::parts(&t.lane.clips).iter().filter(|p| !p.silent) {
        let mut span = p.span(0);
        span.spot = span.spot.ahead(ahead);
        let mut pass = plan.pass_over(span, p.flow(), p.rings());
        // The result must not depend on how much is asked for at once.
        for to in (0..).step_by(777) {
            pass.advance(to, |c| {
                if c.on {
                    out.push(c)
                }
            });
            if pass.done() {
                break;
            }
        }
    }
    out
}
fn frame(tick: f64) -> u64 {
    (tick * RATE as f64 * 60. / (BPM as f64 * PPQ as f64)).round() as u64
}
fn held(b: Beat, all: &[(u32, f64)]) -> Vec<Point> {
    let scale = info(&Session::default(), PROJECT, &param(b)).unwrap().scale;
    let point = |&(tick, v): &(u32, f64)| Point::new(frame(tick as f64), scale.norm(v), HOLD);
    all.iter().map(point).collect()
}

#[test]
fn shuffle_and_its_steps_change_on_the_very_tick() -> Result<()> {
    let mut s = grid(4)?;
    // By bar and beat: straight, a triplet feel, other steps, and in the middle
    // of a pair, which waits for the next one.
    let amounts = [(0, 0.), (BAR, 0.33), (2 * BAR + PPQ, 0.6), (3 * BAR + 100, 0.75)];
    let steps = [(0, 1.), (2 * BAR, 2.), (3 * BAR, 0.)];
    store(&mut s, PROJECT, &param(Beat::Shuffle), held(Beat::Shuffle, &amounts))?;
    store(&mut s, PROJECT, &param(Beat::Step), held(Beat::Step, &steps))?;
    let last = |all: &[(u32, f64)], tick: u32| all.iter().rfind(|x| x.0 <= tick).unwrap().1;
    let want = |tick: u32| {
        let half = tick / 960 * 960;
        let step = [60, 120, 240, 480][last(&steps, half) as usize];
        let pair = tick / (2 * step) * 2 * step;
        let share = (last(&amounts, pair) * 100.).round() / 100.;
        let p = (tick - pair) as f64;
        let step = step as f64;
        frame(pair as f64 + match p < step {
            true => p * (1. + share),
            false => step * (1. + share) + (p - step) * (1. - share),
        })
    };
    let heard = attacks(&s, 0);
    assert_eq!(heard.len(), 4 * 32);
    for (k, c) in heard.iter().enumerate() {
        let tick = k as u32 * PPQ / 8;
        assert!(c.frame.abs_diff(want(tick)) <= 1, "tick {tick}: {} {}", c.frame, want(tick));
    }
    // The same again once it is saved, and once its clip is cut in the middle
    // of a pair or moved together with its curves.
    let dir = tempdir()?;
    let path = dir.path().join("lilt.tcs");
    s.save(&path, false)?;
    let again = Session::open(&path)?;
    let places = |s: &Session| attacks(s, 0).iter().map(|c| c.frame).collect::<Vec<_>>();
    assert_eq!(places(&again), places(&s));
    let mut cut = s.clone();
    cut.split_clips(&[(0, 0)], frame(2. * BAR as f64 + 250.))?;
    assert_eq!(cut.tracks[0].lane.clips.len(), 2);
    let own = places(&cut);
    assert!(places(&s).iter().all(|f| own.contains(f)));
    Ok(())
}

#[test]
fn accents_change_on_the_very_tick() -> Result<()> {
    let mut s = grid(4)?;
    let amounts = [(0, 0.), (BAR, 1.), (3 * BAR, 0.4)];
    let every = [(0, 2.), (2 * BAR, 4.)];
    let phases = [(0, 0.), (2 * BAR + PPQ, 0.25)];
    store(&mut s, PROJECT, &param(Beat::Accent), held(Beat::Accent, &amounts))?;
    store(&mut s, PROJECT, &param(Beat::Every), held(Beat::Every, &every))?;
    store(&mut s, PROJECT, &param(Beat::Phase), held(Beat::Phase, &phases))?;
    let last = |all: &[(u32, f64)], tick: u32| all.iter().rfind(|x| x.0 <= tick).unwrap().1;
    for (k, c) in attacks(&s, 0).iter().enumerate() {
        let tick = k as u32 * PPQ / 8;
        // What the settings of the song make of it if they stand still.
        let still = {
            let mut s = grid(4)?;
            let g = &mut s.play.groove;
            g.accent = (last(&amounts, tick) * 100.) as u8;
            g.accent_rate = Groove::ACCENTS[last(&every, tick) as usize].0;
            g.phase = (last(&phases, tick) * 100.) as u8;
            attacks(&s, 0).get(k).map_or(80, |c| c.velocity)
        };
        assert!(c.velocity.abs_diff(still) <= 1, "tick {tick}: {} {still}", c.velocity);
    }
    Ok(())
}

#[test]
fn a_flat_curve_is_the_setting_and_whoever_opts_out_does() -> Result<()> {
    let mut s = grid(2)?;
    s.play.groove = Groove {
        on: true,
        shuffle: 48,
        rate: 240,
        accent: 70,
        accent_rate: 960,
        phase: 35,
    };
    let want = attacks(&s, 0);
    let mut flat = s.clone();
    for b in Beat::ALL {
        let v = read(&s, PROJECT, &param(b)).unwrap();
        store(&mut flat, PROJECT, &param(b), vec![Point::new(0, v, LINE)])?;
        // The knob says something else now, which nobody hears.
        write(&mut flat, PROJECT, &param(b), 0.)?;
    }
    assert!(attacks(&flat, 0) == want);
    // The very same setting comes back from its place in the lane.
    for b in Beat::ALL {
        restore(&mut flat, &s, PROJECT, &param(b));
    }
    assert_eq!(flat.play.groove, s.play.groove);
    // Switched off, or left out by the clip or the track, nothing follows.
    let straight = {
        let mut s = s.clone();
        s.play.groove = Groove::default();
        render(&s)?
    };
    let mut clip = flat.clone();
    clip.tracks[0].lane.clips[0].straight = true;
    let mut track = flat.clone();
    track.tracks[0].lane.sequence.as_mut().unwrap().straight = true;
    let mut off = flat.clone();
    off.play.groove.on = false;
    let mut deaf = flat.clone();
    deaf.play.groove.shuffle = 0;
    deaf.play.groove.accent = 0;
    deaf.with_shelf(PROJECT, |f| f.deaf = true);
    for s in [clip, track, off, deaf] {
        assert!(apart(&render(&s)?, &straight) < 1e-6);
    }
    Ok(())
}

#[test]
fn an_older_project_has_no_word_of_it() -> Result<()> {
    let mut s = grid(1)?;
    s.play.groove.shuffle = 33;
    let dir = tempdir()?;
    let path = dir.path().join("plain.tcs");
    let text = |s: &Session| -> Result<Vec<u8>> {
        s.save(&path, true)?;
        Ok(std::fs::read(&path)?)
    };
    let old = text(&s)?;
    store(&mut s, PROJECT, &param(Beat::Shuffle), vec![Point::new(5, 0.4, LINE)])?;
    assert_ne!(text(&s)?, old);
    s.globals.curves.clear();
    assert!(text(&s)? == old);
    assert!(modulation::refusal(&s, PROJECT, &param(Beat::Accent)).is_some());
    Ok(())
}

#[test]
fn ranges_of_the_groove_throw_anew_in_every_round_of_the_loop() -> Result<()> {
    let mut s = grid(2)?;
    s.play.seed = 9;
    let points: Vec<_> = held(Beat::Shuffle, &[(0, 0.3), (BAR, 0.4)])
        .into_iter()
        .map(|p| p.ranged(0.3, p.at as u32 + 1))
        .collect();
    store(&mut s, PROJECT, &param(Beat::Shuffle), points.clone())?;
    let places = |ahead| attacks(&s, ahead).iter().map(|c| c.frame).collect::<Vec<_>>();
    let len = s.end();
    let rounds = [0, len, 2 * len].map(places);
    assert!(rounds[0] != rounds[1] && rounds[1] != rounds[2] && rounds[0] != rounds[2]);
    let lilt = Lilt::of(&s).unwrap();
    for (k, round) in rounds.iter().enumerate() {
        let share = lilt.at(Beat::Shuffle, 0, Pass::time(k as u64 * len)).unwrap();
        let second = frame(120. * (1. + share));
        assert!(round[2].abs_diff(second) <= 1, "{k}: {} {second}", round[2]);
    }
    // Live, round and round, wherever playback begins: each round is the song
    // with the values that it drew.
    let first = left(&render(&s)?);
    let mut drawn = vec![first.clone()];
    for k in 1..3 {
        let at = |f| lilt.at(Beat::Shuffle, f, Pass::time(k * len)).unwrap();
        let shares = [(0, at(0)), (BAR, at(frame(BAR as f64)))];
        let mut one = s.clone();
        store(&mut one, PROJECT, &param(Beat::Shuffle), held(Beat::Shuffle, &shares))?;
        drawn.push(left(&render(&one)?));
    }
    for from in [0, len / 3] {
        let mut g = Graph::new(&s, from, true)?;
        let mut out = [[0.; 2]; BLOCK];
        let mut heard: Vec<f32> = vec![];
        while heard.len() < 3 * len as usize {
            let n = g.block(&mut out)?;
            heard.extend(out[..n].iter().map(|f| f[0]));
        }
        for (i, x) in heard.iter().enumerate() {
            let at = from as usize + i;
            let (k, f) = (at / len as usize, at % len as usize);
            // The last note of one round rings into the next one.
            if k > 2 || i < 12_000 && from > 0 || f < 12_000 && k > 0 {
                continue;
            }
            let want = drawn[k].get(f).copied().unwrap_or(0.);
            assert!((x - want).abs() < 1e-4, "round {k}, {f}: {x} for {want}");
        }
    }
    Ok(())
}

#[test]
fn a_clip_that_was_launched_reads_the_groove_where_the_song_is() -> Result<()> {
    let mut s = grid(2)?;
    let bar = frame(BAR as f64);
    store(
        &mut s,
        PROJECT,
        &param(Beat::Shuffle),
        held(Beat::Shuffle, &[(0, 0.), (BAR, 0.5)]),
    )?;
    let plan = Plan::of(&s, &s.tracks[0], s.sections().into()).context("no plan")?;
    let third = |at: i64, lap: u64| {
        let mut song = Song::new(at, None);
        song.lap = lap;
        let span = Span {
            start: 0,
            from: 0,
            to: bar,
            cycle: 0,
            straight: false,
            song: Song::default(),
            pass: 0,
            spot: Spot { song, ahead: 0 },
            grid: Default::default(),
        };
        let mut out = vec![];
        plan.pass(span).advance(u64::MAX / 4, |c| out.extend(c.on.then_some(c.frame)));
        out[2]
    };
    let (straight, late) = (frame(120.), frame(180.));
    assert_eq!(third(0, 0), straight);
    assert!(third(bar as i64, 0).abs_diff(late) <= 1);
    // The second round of a loop of two bars, and one of a loop of one.
    assert_eq!(third(2 * bar as i64, 2 * bar), straight);
    assert!(third(3 * bar as i64, 2 * bar).abs_diff(late) <= 1);
    assert_eq!(third(3 * bar as i64, bar), straight);
    // The arrangement does the same with a copy of the clip.
    let parts: Vec<Part> = Plan::parts(&s.tracks[0].lane.clips);
    assert_eq!(parts[0].span(0).spot, Spot::at(0));
    Ok(())
}

#[test]
fn a_modulator_that_swings_with_the_song_follows_the_curve() -> Result<()> {
    use modulation::Kind;
    let mut s = grid(2)?;
    s.play.groove.shuffle = 20;
    s.play.groove.rate = 240;
    let add = |s: &mut Session| -> Result<Vec<f32>> {
        let mut m = modulation::Modulator::new(Kind::Swung, modulation::Home::Track);
        m.params[5] = 2.;
        let id = s.tracks[0].lane.modulation.add(m)?;
        modulation::assign(s, TRACK, id, 0, &Param::Volume, 0.4)?;
        render(s)
    };
    assert!(!modulation::follows_groove(&s));
    // The notes stay where they are, and only the modulator swings.
    s.tracks[0].lane.clips[0].straight = true;
    let mut still = s.clone();
    let want = add(&mut still)?;
    assert!(modulation::follows_groove(&still));
    let mut flat = s.clone();
    for b in [Beat::Shuffle, Beat::Step] {
        let v = read(&s, PROJECT, &param(b)).unwrap();
        store(&mut flat, PROJECT, &param(b), vec![Point::new(0, v, LINE)])?;
        write(&mut flat, PROJECT, &param(b), 0.)?;
    }
    assert!(apart(&add(&mut flat)?, &want) < 1e-5);
    let mut moves = s.clone();
    let points = held(Beat::Shuffle, &[(0, 0.2), (BAR, 0.7)]);
    store(&mut moves, PROJECT, &param(Beat::Shuffle), points)?;
    let bar = 2 * frame(BAR as f64) as usize;
    let mix = add(&mut moves)?;
    assert!(apart(&mix[..bar - 200], &want[..bar - 200]) < 1e-5);
    assert!(apart(&mix[bar..], &want[bar..]) > 1e-3);
    Ok(())
}

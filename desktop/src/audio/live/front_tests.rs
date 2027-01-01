// SPDX-License-Identifier: GPL-3.0-or-later
//! The live part in the callback of a device that is not there.
use super::*;
use crate::{
    audio::{automation::Param, graph_tests::song, notes::curve_tests::{session, track}, takes::Roll, Frame, Playback},
    session::LiveMidi,
};
use std::time::{Duration, Instant};

/// A song without what is rounded another way in steps of another length, see
/// `split_tests`.
fn plain(seed: u64) -> Result<Session> {
    let mut s = song(seed)?;
    for t in &mut s.tracks {
        t.lane.send = 0.;
        t.lane.curves.retain(|c| c.param != Param::Room);
    }
    Ok(s)
}
fn live(tracks: &[usize]) -> Roll {
    Roll {
        live: tracks.to_vec(),
        ..Roll::default()
    }
}
/// Frames of callbacks with lengths of their own.
fn lengths(mut seed: u64) -> impl FnMut() -> usize {
    move || {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(7);
        1 + (seed >> 40) as usize % [64, 256, 512, 1100][(seed >> 33) as usize % 4]
    }
}
#[test]
fn a_song_sounds_the_same_while_a_track_is_live() -> Result<()> {
    for seed in 1..=if cfg!(debug_assertions) { 2 } else { 10 } {
        let s = plain(seed)?;
        let some = seed as usize % s.tracks.len();
        for rate in [s.rate.hz(), 44_100] {
            let start = if seed.is_multiple_of(2) { 0 } else { s.end().saturating_sub(20_000) };
            let hear = |roll: Roll| -> Result<Vec<Frame>> {
                let (p, mut out) = Playback::simulated_roll(&s, start, false, rate, None, roll)?;
                let (mut all, mut next) = (vec![], lengths(seed));
                while all.len() < 40_000 && !p.done() {
                    let n = next();
                    out.waits(n);
                    all.extend(out.frames(n));
                }
                assert_eq!(p.meter().1, 0, "seed {seed}: the queue ran dry");
                assert_eq!(out.front().map_or(0, |f| f.missed()), 0, "seed {seed}");
                Ok(all)
            };
            let (a, b) = (hear(Roll::default())?, hear(live(&[some]))?);
            let bits = |f: &Frame| f.map(f32::to_bits);
            let n = a.len().min(b.len());
            let apart = (0..n).find(|i| bits(&a[*i]) != bits(&b[*i]));
            assert_eq!(apart, None, "seed {seed}, track {some}, rate {rate}");
            // Silence may follow.
            assert!(a[n..].iter().chain(&b[n..]).all(|f| *f == [0.; 2]), "seed {seed}");
        }
    }
    Ok(())
}

#[test]
fn a_song_goes_on_the_same_when_more_of_it_gets_live() -> Result<()> {
    let mut whole = 0;
    for seed in 1..=if cfg!(debug_assertions) { 2 } else { 24 } {
        let s = plain(seed)?;
        let some = seed as usize % s.tracks.len();
        let other = (some + 1) % s.tracks.len();
        // What is live from the beginning, and then after so many frames.
        type Plan = (Vec<usize>, Vec<(usize, Vec<usize>)>);
        let hear = |(begin, then): &Plan| -> Result<Vec<Frame>> {
            let hz = s.rate.hz();
            let (p, mut out) = Playback::simulated_roll(&s, 0, false, hz, None, live(begin))?;
            let (mut all, mut next) = (vec![], lengths(seed));
            let mut then = then.iter().peekable();
            while all.len() < 50_000 && !p.done() {
                if let Some((_, played)) = then.next_if(|t| t.0 <= all.len()) {
                    assert!(p.replace_live(&s, false, played)?);
                }
                let n = next();
                out.waits(n);
                all.extend(out.frames(n));
            }
            assert_eq!(p.meter().1, 0, "seed {seed}: the queue ran dry");
            assert_eq!(out.front().map_or(0, |f| f.missed()), 0, "seed {seed}");
            Ok(all)
        };
        let apart = |a: &[Frame], b: &[Frame]| {
            let bits = |f: &Frame| f.map(f32::to_bits);
            let n = a.len().min(b.len());
            let found = (0..n).find(|i| bits(&a[*i]) != bits(&b[*i]));
            found.map(|i| (i, a[i], b[i]))
        };
        let before = hear(&(vec![], vec![]))?;
        // Some of what these songs hold begins anew in a graph that takes
        // over. They say nothing about parts.
        if apart(&before, &hear(&(vec![], vec![(9_000, vec![])]))?).is_some() {
            continue;
        }
        whole += 1;
        let plans: [Plan; 3] = [
            (vec![], vec![(9_000, vec![some])]),
            (vec![some], vec![(9_000, vec![some])]),
            (vec![], vec![(5_000, vec![some]), (20_000, vec![other])]),
        ];
        for plan in &plans {
            let pair = apart(&before, &hear(plan)?);
            assert_eq!(pair, None, "seed {seed}, {plan:?}");
        }
    }
    println!("{whole} songs go on without a trace");
    assert!(cfg!(debug_assertions) || whole > 3);
    Ok(())
}

/// One track that an instrument of the program can play, with no notes.
fn silent(name: &str) -> Result<Session> {
    let mut s = session(track(name, Default::default())?);
    let mut seq = s.tracks[0].sequence()?;
    seq.notes.clear();
    let bank = s.tracks[0].bank.clone();
    s.reinstrument(0, seq, bank)?;
    Ok(s)
}
#[test]
fn a_key_is_heard_one_block_of_the_device_later() -> Result<()> {
    let s = silent("Polysynth")?;
    let id = s.tracks[0].lane.routing.id;
    for block in [32usize, 64, 256, 1024] {
        let (p, mut out) = Playback::simulated_roll(&s, 0, false, s.rate.hz(), None, live(&[0]))?;
        let (began, rate) = (Instant::now(), s.rate.f64());
        let moment = |frame: usize| began + Duration::from_secs_f64(frame as f64 / rate);
        let mut all: Vec<f32> = vec![];
        let struck = 20 * block + block / 3;
        for k in 0..60 {
            let at = k * block;
            // The callback comes at the beginning of each block, and the key
            // somewhere within the one before.
            if (at..at + block).contains(&(struck + block)) {
                let on = LiveMidi::On {
                    channel: 0,
                    key: 60,
                    velocity: 100,
                };
                assert!(p.strike(id, on, moment(struck)));
            }
            out.waits(block);
            let mut data = vec![0f32; block * 2];
            let asked = memory::asked();
            out.fill_at(&mut data, moment(at));
            assert_eq!(memory::asked(), asked, "the callback asked for memory");
            all.extend(data.chunks_exact(2).map(|f| f[0]));
        }
        let first = all.iter().position(|x| *x != 0.);
        let first = first.expect("nothing was heard");
        let late = first - struck;
        assert!((block..=block + 8).contains(&late), "{late} frames for {block}");
    }
    Ok(())
}

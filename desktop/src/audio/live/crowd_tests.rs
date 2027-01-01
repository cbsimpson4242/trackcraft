// SPDX-License-Identifier: GPL-3.0-or-later
//! Many tracks that are played at the same time.
use super::{board::number, *};
use crate::{
    audio::{
        notes::curve_tests::{session, track},
        pace::worked,
        routing::Output as Way,
        sound::{Kind, Module, Patch},
        takes::Roll,
        Playback, BLOCK,
    },
    session::LiveMidi,
};
use std::time::{Duration, Instant};

const MANY: usize = 64;

fn crowd() -> Result<Session> {
    let mut s = session(track("Polysynth", Default::default())?);
    while s.tracks.len() < MANY {
        let name = ["Polysynth", "FM synth", "Organ"][s.tracks.len() % 3];
        s.tracks.push(track(name, Default::default())?);
    }
    let bus = s.routing.add("All")?;
    for (i, t) in s.tracks.iter_mut().enumerate() {
        t.lane.routing.id = i as u16 + 1;
        t.lane.routing.output = Way::Bus(bus);
        t.lane.clips.clear();
        t.lane.sound = Patch {
            enabled: true,
            modules: vec![Module::new(Kind::EqPlus)],
            ..Default::default()
        };
    }
    // One more has notes, so that the song is as long as they are.
    s.tracks.push(track("Organ", Default::default())?);
    s.routing.buses[0].effects = Patch {
        enabled: true,
        modules: vec![Module::new(Kind::ReverbPlus)],
        ..Default::default()
    };
    Ok(s)
}

/// 64 tracks with an instrument and an equalizer each, and a reverb behind all of
/// them, answer one key within the time of a block of the device. The median
/// counts, and that is the processor time of the thread of the device alone.
#[test]
fn sixty_four_tracks_play_within_a_block() -> Result<()> {
    let s = crowd()?;
    for stand in [true, false] {
        let roll = Roll {
            live: (0..MANY).collect(),
            stand,
            ..Roll::default()
        };
        let from = if stand { s.still(0) } else { s.clone() };
        let (p, mut out) = Playback::simulated_roll(&from, 0, false, s.chosen.hz(), None, roll)?;
        let mut call = || {
            out.waits(BLOCK);
            let before = worked();
            let all = out.play(BLOCK, Instant::now());
            (worked() - before, all)
        };
        (0..20).for_each(|_| {
            call();
        });
        for i in 0..MANY {
            let on = LiveMidi::On {
                channel: 0,
                key: 60,
                velocity: 90,
            };
            assert!(p.strike(number(&s, i), on, Instant::now()));
        }
        let (mut times, mut loud) = (vec![], 0f32);
        for _ in 0..200 {
            let (took, all) = call();
            times.push(took);
            loud = all.iter().fold(loud, |m, x| m.max(x.abs()));
        }
        assert!((0..MANY).all(|i| p.track_peak(i) > 1e-4), "{stand}: a track is silent");
        assert!(loud > 0.01);
        times.sort_unstable();
        let lasts = Duration::from_secs_f64(BLOCK as f64 / s.chosen.f64());
        let (half, most) = (times[times.len() / 2], times[times.len() - 1]);
        println!("RESULT {MANY} live tracks, standing {stand}: {half:?}, at most {most:?}, of {lasts:?}");
        assert!(cfg!(debug_assertions) || half < lasts, "{half:?} of {lasts:?}");
    }
    Ok(())
}

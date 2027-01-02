// SPDX-License-Identifier: GPL-3.0-or-later
//! Hardware behind what is played live: it is late by its own delay and two
//! blocks of the device, and no more, while the rest of the song keeps the
//! hardware that it has.
use super::{gear::*, *};
use crate::{
    audio::{live::board::number, takes::Roll, Listened, Listening},
    session::LiveMidi,
};

/// Frames that the cable takes from each output to the input of its number.
const CABLE: usize = 300;
/// Callbacks before somebody plays.
const QUIET: usize = 30;

/// The speakers are on outputs 3 and 4, so that no cable leads from there.
fn double(block: usize) -> (Double, Rig) {
    let d = taped(6, 6, block);
    d.bench().cable = Some(CABLE);
    let rig = d.rig();
    let mut section = Section::default();
    section.main.jack = Pair(2);
    rig.wire(section);
    (d, rig)
}
fn on(key: u8) -> LiveMidi {
    LiveMidi::On {
        channel: 0,
        key,
        velocity: 100,
    }
}
fn live(tracks: &[usize], stand: bool) -> Roll {
    Roll {
        live: tracks.to_vec(),
        stand,
        ..Roll::default()
    }
}
fn begin(rig: &Rig, s: &Session, roll: Roll) -> Result<Playback> {
    let still = roll.stand.then(|| s.still(0));
    Playback::on(rig, still.as_ref().unwrap_or(s), 0, false, None, roll)
}
/// A key that came long ago is heard with the next block.
fn strike(p: &Playback, s: &Session, track: usize, key: u8) {
    let long = Instant::now().checked_sub(std::time::Duration::from_secs(1));
    assert!(p.strike(number(s, track), on(key), long.expect("it is later than that")));
}
/// What is heard from the callback on at which a key goes down.
fn played(s: &Session, block: usize, stand: bool, frames: usize) -> Result<Vec<Frame>> {
    let (d, rig) = double(block);
    let p = begin(&rig, s, live(&[0], stand))?;
    d.run(QUIET * block);
    let from = pair(&d, 2).len();
    strike(&p, s, 0, 60);
    d.run(frames);
    Ok(pair(&d, 2)[from..].to_vec())
}
/// Frames that the effect is late: the cable and what the callbacks need, in
/// whole control ticks.
fn round(block: usize) -> usize {
    (CABLE + bay::near(block)).next_multiple_of(16)
}
fn first(all: &[Frame]) -> usize {
    all.iter().position(|f| f[0] != 0.).expect("nothing is heard")
}
fn level(all: &[Frame]) -> f32 {
    all.iter().fold(0., |m, f| m.max(f[0].abs()))
}

#[test]
fn a_played_note_comes_back_from_hardware_at_once() -> Result<()> {
    for block in [64, 256, 480] {
        for stand in [true, false] {
            let mut s = song(vec![melody(vec![], vec![])]);
            let dry = played(&s, block, stand, 20_000)?;
            s.tracks[0].lane.sound = effect(Pair(0), Pair(0), CABLE);
            let wet = played(&s, block, stand, 20_000)?;
            let (a, b) = (first(&dry), first(&wet));
            assert!(a <= block + 64, "{block} {stand}: {a}");
            assert_eq!(b - a, round(block), "{block} {stand}");
            let n = wet.len() - b;
            assert!(wet[b..] == dry[a..][..n], "{block} {stand}: another sound comes back");
        }
    }
    Ok(())
}
/// The input is on one connector, and the effect on two others.
#[test]
fn an_input_is_heard_through_hardware() -> Result<()> {
    let block = 256;
    let mut all = vec![];
    for through in [false, true] {
        let mut t = track("Voice", 2, |_| 0.);
        t.lane.clips = vec![Clip::blank()];
        if through {
            t.lane.sound = effect(Pair(0), Pair(0), CABLE);
        }
        let s = song(vec![t]);
        let (d, rig) = double(block);
        // Nothing leads from output 5 to input 5 but what is sung there.
        d.bench().air = Some(Box::new(|at, c| {
            if c == 4 && at >= 60 * 256 { noise(at as usize) } else { 0. }
        }));
        let mut line = takes::Line::through(&rig, 6)?;
        let p = begin(&rig, &s, live(&[0], true))?;
        let voice = Listened {
            track: number(&s, 0),
            picks: vec![4],
        };
        let heard = Listening::open(&mut line, p.keys(), s.chosen, vec![voice])?;
        heard.gate(0, true);
        d.run(40_000);
        all.push(pair(&d, 2)[60 * block..].to_vec());
    }
    let (a, b) = (first(&all[0]), first(&all[1]));
    assert!(a <= block, "{a}");
    assert_eq!(b - a, round(block));
    let n = all[1].len() - b;
    assert!(level(&all[1]) > 0.1 && all[1][b..] == all[0][a..][..n]);
    Ok(())
}
/// A track that is not played keeps its hardware, in time with the song.
#[test]
fn both_parts_of_a_song_have_their_own_hardware() -> Result<()> {
    let block = 256;
    let mut other = track("Other", 96_000, |n| noise(n as usize) / 4.);
    other.lane.sound = effect(Pair(4), Pair(4), CABLE);
    let mut keys = melody(vec![], vec![]);
    keys.lane.sound = effect(Pair(0), Pair(0), CABLE);
    let s = song(vec![keys, other]);
    let hear = |roll: Roll, key: bool| -> Result<(Vec<Frame>, usize)> {
        let (d, rig) = double(block);
        let p = begin(&rig, &s, roll)?;
        d.run(20_000);
        let at = d.at() as usize;
        if key {
            strike(&p, &s, 0, 60);
        }
        d.run(20_000);
        let from = zero(&p);
        assert_eq!(p.meter().1, 0);
        Ok((pair(&d, 2)[from..].to_vec(), at - from))
    };
    let (whole, _) = hear(Roll::default(), false)?;
    let (apart, _) = hear(live(&[0], false), false)?;
    let n = whole.len().min(apart.len()).min(34_000);
    assert!(level(&whole[..n]) > 0.1);
    for i in 0..n {
        assert_eq!(whole[i], apart[i], "frame {i}");
    }
    let (played, at) = hear(live(&[0], false), true)?;
    let n = n.min(played.len());
    assert!(played[..at] == whole[..at]);
    let alone: Vec<Frame> = (at..n).map(|i| [played[i][0] - whole[i][0]; 2]).collect();
    let here = alone.iter().position(|f| f[0].abs() > 1e-4).context("no note")?;
    assert!(here <= 2 * block + round(block), "{here}");
    assert!(level(&alone[alone.len() - 2_000..]) > 0.01);
    Ok(())
}
/// What is on its way through hardware arrives, whatever the transport does.
#[test]
fn a_note_in_hardware_sounds_on_over_start_and_stop() -> Result<()> {
    let block = 256;
    let mut keys = melody(vec![], vec![]);
    keys.lane.sound = effect(Pair(0), Pair(0), CABLE);
    let mut other = track("Other", 480_000, |_| 0.);
    other.lane.sound = effect(Pair(4), Pair(4), CABLE);
    for tracks in [vec![keys.clone()], vec![keys, other]] {
        let s = song(tracks);
        let (d, rig) = double(block);
        let mut p = begin(&rig, &s, live(&[0], true))?;
        d.run(QUIET * block);
        strike(&p, &s, 0, 60);
        d.run(20_000);
        let from = pair(&d, 2).len();
        let steady = level(&pair(&d, 2)[from - 4_000..]);
        assert!(steady > 0.05);
        for stand in [false, true, false] {
            if stand {
                p.rest()?;
            }
            let still = stand.then(|| s.still(0));
            let to = still.as_ref().unwrap_or(&s);
            let next = p.change_over(to, 0, false, None, live(&[0], stand))?;
            p = next.context("it cannot go on")?;
            d.run(20_000);
        }
        let all = &pair(&d, 2)[from..];
        for (k, part) in all.chunks_exact(1_000).enumerate() {
            let here = level(part);
            assert!((here - steady).abs() < steady * 0.1, "{k}: {here} for {steady}");
        }
        let jump = all.windows(2).map(|w| (w[1][0] - w[0][0]).abs()).fold(0., f32::max);
        // A tone at middle C moves by less than a twenty-fifth of it in a frame.
        assert!(jump < steady / 25., "{jump} of {steady}");
    }
    Ok(())
}

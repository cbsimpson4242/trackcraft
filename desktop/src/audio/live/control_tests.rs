// SPDX-License-Identifier: GPL-3.0-or-later
//! What somebody turns while playing is heard in what is played live at once,
//! and not when the mix gets there, which is twenty blocks ahead.
use super::{
    carry_tests::{Act, Player},
    hand_tests::put,
    through_tests::devices,
    *,
};
use crate::{
    audio::{
        notes::curve_tests::{session, track},
        routing::{Place, Send},
        sound::{Kind, Module},
        Playback, BLOCK,
    },
    session::rig::Way,
};

const MOVES: usize = 60;

fn song() -> Result<Session> {
    let mut s = session(track("Organ", Default::default())?);
    s.tracks.push(track("Organ", Default::default())?);
    for (i, t) in s.tracks.iter_mut().enumerate() {
        t.lane.routing.id = i as u16 + 1;
    }
    put(&mut s, vec![])?;
    let mut seq = s.tracks[1].sequence()?;
    seq.notes.clear();
    let bank = s.tracks[1].bank.clone();
    s.reinstrument(1, seq, bank)?;
    let bus = s.routing.add("Room")?;
    s.routing.buses[0].effects = devices(vec![Module::new(Kind::Gain)]);
    s.tracks[0].lane.sound = devices(vec![Module::new(Kind::Gain)]);
    s.tracks[0].lane.routing.sends = vec![Send {
        bus,
        level: 0.5,
        pre: false,
    }];
    Ok(s)
}
type Hand = fn(&mut Session, &Playback);

#[test]
fn a_control_is_heard_within_two_blocks_of_what_is_played() -> Result<()> {
    let hands: [(&str, Hand); 7] = [
        ("fader", |s, p| {
            s.tracks[0].lane.volume *= 0.25;
            p.update(s);
        }),
        ("pan", |s, p| {
            s.tracks[0].lane.pan = 1.;
            p.update(s);
        }),
        ("mute", |s, p| {
            s.tracks[0].lane.mute = true;
            p.update(s);
        }),
        ("solo", |s, p| {
            s.tracks[1].lane.solo = true;
            p.update(s);
        }),
        ("master", |s, p| {
            s.master *= 0.25;
            p.update(s);
        }),
        ("device", |s, p| {
            s.tracks[0].lane.sound.modules[0].params[0] = -12.;
            p.set_sound(Place::Track(0), Way::default(), vec![(0, 0, -12.)]);
        }),
        ("device of a bus", |s, p| {
            s.routing.buses[0].effects.modules[0].params[0] = -12.;
            p.set_sound(Place::Bus(0), Way::default(), vec![(0, 0, -12.)]);
        }),
    ];
    for start in [None, Some((40, Act::Start(0)))] {
        let acts: Vec<_> = start.into_iter().chain([(20, Act::On(60))]).collect();
        let still = Player::new(&song()?, BLOCK)?.play(MOVES + 60, &acts)?.heard;
        for (name, hand) in hands {
            let all: Vec<_> = acts.iter().copied().chain([(MOVES, Act::Move(hand))]).collect();
            let p = Player::new(&song()?, BLOCK)?.play(MOVES + 60, &all)?;
            let bits = |f: &Frame| f.map(f32::to_bits);
            let apart = still.iter().zip(&p.heard).position(|(a, b)| bits(a) != bits(b));
            let when = format!("{name}, playing {}", start.is_some());
            let at = apart.context(when.clone())?;
            assert!(at >= MOVES * BLOCK, "{when}: the rest is another one, too");
            let late = at - MOVES * BLOCK;
            assert!(late <= 2 * BLOCK, "{when}: heard after {late} frames");
        }
    }
    Ok(())
}

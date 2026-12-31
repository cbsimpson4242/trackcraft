// SPDX-License-Identifier: GPL-3.0-or-later
//! Notes and controllers that a patch takes and gives.
use super::*;
use crate::audio::{modular::engine::SAID, notes::Touch as Move};
use crate::session::expression::Lane;

/// Plays a patch as a note effect and collects what it says.
fn speak(p: &Patch, frames: usize, events: &[(usize, u8, u8)], block: usize) -> Vec<Said> {
    let mut e = Engine::speaking(p, 120, Rate::FILE).unwrap();
    let mut out = vec![];
    let mut said = Vec::with_capacity(SAID);
    let mut at = 0;
    while at < frames {
        let n = block.min(frames - at);
        let list: Vec<_> = events
            .iter()
            .filter(|v| (at..at + n).contains(&v.0))
            .map(|v| ((v.0 - at) as u16, v.1, v.2))
            .collect();
        e.process(&mut vec![0.; n * 2], &list, at as u64);
        e.said(&mut said);
        out.extend(said.iter().copied());
        at += n;
    }
    out
}
/// Attacks as frame, key and velocity, and releases as frames.
fn plain(said: &[Said]) -> (Vec<(u64, u8, u8)>, Vec<u64>) {
    let mut on = vec![];
    let mut off = vec![];
    for s in said {
        match s.what {
            Saying::On { key, velocity, .. } => on.push((s.at, key, velocity)),
            Saying::Off => off.push(s.at),
            _ => {}
        }
    }
    (on, off)
}
fn wired(nodes: &[(Kind, &[(usize, f32)])], cables: &[(u16, u8, u16, u8, f32)]) -> Patch {
    patch(nodes, cables)
}

#[test]
fn notes_pass_through_to_the_frame() {
    // All eight signals of a note, from one end to the other.
    let cables: Vec<_> = (0..8).map(|k| (0, k, 1, k, 1.)).collect();
    let p = wired(&[(Kind::NoteIn, &[]), (Kind::NoteOut, &[])], &cables);
    assert!(p.speaks() && !p.active());
    let events = [(7, 60, 100), (1000, 64, 1), (1500, 60, 0), (3333, 64, 0)];
    for block in [1, 37, 256] {
        let (on, off) = plain(&speak(&p, 6000, &events, block));
        assert_eq!(on, [(7, 60, 100), (1000, 64, 1)]);
        assert_eq!(off, [1500, 3333]);
    }
    // Without a cable it follows the note as well.
    let p = wired(&[(Kind::NoteOut, &[(0, 0.5)])], &[]);
    let (on, off) = plain(&speak(&p, 3000, &[(5, 72, 100), (900, 72, 0)], 256));
    assert_eq!((on, off), (vec![(5, 72, 64)], vec![900]));
    // The same key again ends the note before it.
    let (on, off) = plain(&speak(&p, 3000, &[(5, 72, 100), (900, 72, 90)], 256));
    assert_eq!((on.len(), off), (2, vec![900]));
    // As an instrument the patch says nothing, and switched off neither.
    let mut e = Engine::new(&p, 120).unwrap();
    e.process(&mut [0.; 64], &[(0, 60, 100)], 0);
    let mut said = Vec::with_capacity(8);
    e.said(&mut said);
    assert!(said.is_empty());
    let mut off = p.clone();
    off.nodes[0].on = false;
    assert!(!off.speaks());
}
#[test]
fn notes_are_made_and_changed() {
    // A chord of two: the note itself and a fifth above, half as loud.
    let p = wired(
        &[
            (Kind::NoteIn, &[]),
            (Kind::NoteOut, &[]),
            (Kind::Transpose, &[(0, 7.)]),
            (Kind::NoteOut, &[]),
        ],
        &[
            (0, 2, 1, 2, 1.),
            (0, 1, 2, 0, 1.),
            (2, 0, 3, 1, 1.),
            (0, 2, 3, 2, 0.5),
        ],
    );
    let (on, off) = plain(&speak(&p, 4000, &[(10, 60, 100), (2000, 60, 0)], 100));
    assert_eq!(on, [(10, 60, 100), (10, 67, 50)]);
    assert_eq!(off, [2000, 2000]);
    // Held notes repeat with a clock of 6000 frames, and stop with the key.
    let p = wired(
        &[(Kind::Clock, &[]), (Kind::NoteOut, &[])],
        &[(0, 0, 1, 0, 1.)],
    );
    let (on, off) = plain(&speak(&p, 40000, &[(100, 60, 100), (13000, 60, 0)], 256));
    let at: Vec<u64> = on.iter().map(|n| n.0).collect();
    assert_eq!(at, [100, 6000, 12000]);
    assert_eq!(off, [3000, 9000, 15000]);
    // Without any note, a fixed pitch and the song's clock make a melody.
    let mut p = wired(
        &[
            (Kind::Clock, &[]),
            (Kind::PitchSteps, &[]),
            (Kind::NoteOut, &[(1, 10.), (2, 1.)]),
        ],
        &[(0, 0, 2, 0, 1.), (1, 0, 2, 1, 1.)],
    );
    p.nodes[1].params[STEP_HEAD..][..4].copy_from_slice(&[0., 3., 7., 12.]);
    assert!(!p.voiced()[2]);
    let said = speak(&p, 24000, &[], 256);
    let keys: Vec<u8> = plain(&said).0.iter().map(|n| n.1).collect();
    assert_eq!(keys, [60, 63, 67, 72]);
    assert!(matches!(said[0].what, Saying::On { channel: 9, .. }));
    // Pitches that no key has are left out.
    p.cables[1].amount = 0.;
    let i = p.add(Node::new(Kind::Constant)).unwrap();
    p.nodes[i].params[0] = 9.;
    p.connect(Cable {
        from: i as u16,
        output: 0,
        to: 2,
        input: 1,
        amount: 1.,
    })
    .unwrap();
    assert!(plain(&speak(&p, 24000, &[], 256)).0.is_empty());
}
#[test]
fn late_notes_outlive_their_keys() {
    // An echo 4800 frames late, of keys that are down for 1000.
    let p = wired(
        &[
            (Kind::GateDelay, &[(0, 100.), (1, 100.)]),
            (Kind::NoteOut, &[]),
            (Kind::NoteOut, &[]),
        ],
        &[(0, 0, 1, 0, 1.)],
    );
    for block in [64, 500] {
        let (on, off) = plain(&speak(&p, 20000, &[(100, 60, 100), (1100, 60, 0)], block));
        let at: Vec<u64> = on.iter().map(|n| n.0).collect();
        assert_eq!((at, off), (vec![100, 4900], vec![1100, 5900]));
    }
    let mut e = Engine::speaking(&p, 120, Rate::FILE).unwrap();
    e.process(&mut [0.; 64], &[(0, 60, 100), (20, 60, 0)], 0);
    assert!(e.sounding());
    e.process(&mut vec![0.; 40000], &[], 32);
    assert!(!e.sounding());
}
#[test]
fn expression_and_channels_go_along() {
    let cables: Vec<_> = (0..8).map(|k| (0, k, 1, k, 1.)).collect();
    let p = wired(&[(Kind::NoteIn, &[]), (Kind::NoteOut, &[])], &cables);
    let mut e = Engine::speaking(&p, 120, Rate::FILE).unwrap();
    let mut said = Vec::with_capacity(SAID);
    e.channel(60, 4);
    e.touch(
        60,
        Touch {
            timbre: 0.5,
            pan: -0.25,
            ..Touch::default()
        },
    );
    let moves = [
        (0, Lane::Gain, 0.5),
        (200, Lane::Pressure, 1.),
        (200, Lane::Pitch, 0.3),
    ];
    let moves = moves.map(|(at, lane, value)| Move {
        at,
        key: 60,
        lane,
        value,
    });
    e.follow(&moves);
    e.process(&mut vec![0.; 1000], &[(0, 60, 100)], 0);
    e.said(&mut said);
    let Saying::On { channel, feel, .. } = said[0].what else {
        panic!("{:?}", said[0]);
    };
    assert_eq!(channel, 4);
    for (a, b) in feel.iter().zip([0., 0., 0.5, 0.5, -0.25]) {
        near(*a, b, 1e-3);
    }
    // Later movements follow within a few frames.
    let last = |lane: u8| {
        let mut mine = said.iter().filter_map(|s| match s.what {
            Saying::Move { lane: l, value } if l == lane => Some(value),
            _ => None,
        });
        mine.next_back().unwrap()
    };
    near(last(0), 30., 0.5);
    near(last(1), 1., 0.01);
    // A filter for one channel, and a gate for one key.
    let p = wired(
        &[(Kind::NoteIn, &[(0, 3.)]), (Kind::NoteOut, &[])],
        &[(0, 0, 1, 0, 1.)],
    );
    let mut e = Engine::speaking(&p, 120, Rate::FILE).unwrap();
    e.channel(60, 2);
    e.process(&mut [0.; 128], &[(0, 60, 100), (0, 61, 100)], 0);
    e.said(&mut said);
    assert_eq!(plain(&said).0, [(0, 60, 102)]);
}
#[test]
fn keys_and_controllers_can_be_watched() {
    let run_with = |kind: Kind, set: &[(&str, f32)], output| {
        let b = Bench::new(kind, set, &[], &[]);
        let events = [(10, 36, 64), (20, 48, 127), (30, 36, 0), (40, 48, 0)];
        b.notes(output, &vec![0.; 100], &[], &events)[0].clone()
    };
    let y = run_with(Kind::KeyGate, &[("Key", 36.)], 0);
    assert_eq!((ups(&y), y[29], y[30]), (vec![10], 1., 0.));
    near(
        run_with(Kind::KeyGate, &[("Key", 36.)], 1)[50],
        64. / 127.,
        1e-6,
    );
    let y = run_with(Kind::KeysHeld, &[], 0);
    assert_eq!((y[5], y[15], y[25], y[35], y[45]), (0., 1., 2., 1., 0.));
    let y = run_with(Kind::KeysHeld, &[], 2);
    assert_eq!((y[15], y[25], y[35], y[45]), (-2., -2., -1., -1.));
    assert_eq!(run_with(Kind::KeysHeld, &[], 3)[25], -1.);

    let p = patch(
        &[
            (Kind::ControlIn, &[(0, 7.), (1, 2.), (2, 0.1)]),
            (Kind::Output, &[]),
        ],
        &[(0, 0, 1, 0, 1.)],
    );
    let mut e = Engine::new(&p, 120).unwrap();
    let mut x = vec![0.; 1000];
    // Only the second channel counts, from its own frame on.
    e.control(10, 0, 7, 100);
    e.control(100, 1, 7, 127);
    e.control(400, 1, 8, 3);
    e.process(&mut x, &[], 0);
    assert_eq!(peak(&x[..200]), 0.);
    assert_eq!(x[200 + 60], 1.);
}
#[test]
fn controllers_are_sent_when_they_move() {
    let p = wired(
        &[
            (Kind::BeatPhase, &[(0, 1.)]),
            (Kind::ControlOut, &[(0, 74.), (1, 2.)]),
        ],
        &[(0, 0, 1, 0, 1.)],
    );
    let said = speak(&p, 24000, &[], 256);
    let values: Vec<u8> = said
        .iter()
        .map(|s| match s.what {
            Saying::Control { channel, cc, value } => {
                assert_eq!((channel, cc), (2, 74));
                value
            }
            _ => panic!(),
        })
        .collect();
    // Every value once on the way up.
    assert_eq!(values, (0..=127).collect::<Vec<u8>>());
    // Standing still, it speaks once.
    let p = wired(&[(Kind::ControlOut, &[(2, 0.5)])], &[]);
    assert_eq!(speak(&p, 24000, &[], 256).len(), 1);
}
#[test]
fn values_are_offered_by_name() {
    let mut p = patch(
        &[
            (Kind::Macro, &[(0, 0.75)]),
            (Kind::ValueOut, &[]),
            (Kind::Output, &[]),
        ],
        &[(0, 0, 1, 0, 1.), (1, 0, 2, 0, 1.)],
    );
    p.nodes[1].name = "Wobble".into();
    let mut e = Engine::new(&p, 120).unwrap();
    let mut x = [0.; 64];
    e.process(&mut x, &[], 0);
    assert_eq!(e.offered().collect::<Vec<_>>(), [(1, 0.75)]);
    assert_eq!(x[10], 0.75);
}

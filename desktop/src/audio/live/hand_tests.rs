// SPDX-License-Identifier: GPL-3.0-or-later
//! What a hand plays is what a clip with the same notes plays.
use super::{hands::Hand, split_tests::Two, *};
use crate::{
    audio::{
        modular,
        notes::curve_tests::{all, session, track},
        plugins::{guest_tests::guest_vst3, studio_tests as hosted},
        BLOCK,
    },
    session::{
        notefx::{Chain, Device, Kind},
        LiveMidi, Note, Rate, Sequence, STEP,
    },
};

/// Messages by frame, in order.
type Score = Vec<(u64, LiveMidi)>;

/// What the live part gives for so many blocks of a song while this is played
/// on a track.
fn play(s: &Session, track: usize, score: &Score, blocks: usize, steps: Option<u64>) -> Result<Vec<Frame>> {
    let mut two = Two::new(s, 0, false, 1, &[track])?;
    two.steps = steps;
    let bend = s.tracks[track].lane.sequence.as_ref().and_then(|q| q.patch.as_ref()?.bend_range());
    let mut hand = Hand::new(s.tracks[track].lane.routing.id, bend.unwrap_or(2.));
    let mut next = score.iter().peekable();
    let mut out = vec![];
    let mut buf = [[0.; 2]; BLOCK];
    for _ in 0..blocks {
        let source = &mut two.live.sources[track];
        let end = two.live.now + source.foremost() + 4 * BLOCK as u64;
        while let Some((at, m)) = next.next_if(|n| n.0 < end) {
            hand.play(*at, source, *m);
        }
        let n = two.block(&mut buf)?;
        out.extend_from_slice(&buf[..n]);
    }
    Ok(out)
}
/// The same from the notes of a clip, in a graph that nobody has cut.
pub(super) fn written(s: &Session, blocks: usize) -> Result<Vec<Frame>> {
    let mut g = Graph::new(s, 0, false)?;
    g.seed(1);
    let mut buf = [[0.; 2]; BLOCK];
    let mut out = vec![];
    for _ in 0..blocks {
        let n = g.block(&mut buf)?;
        out.extend_from_slice(&buf[..n]);
    }
    Ok(out)
}

/// Two chords and a key that is struck again, on and off the grid.
fn notes(key: u8) -> Vec<Note> {
    let one = |tick, up: u8, len, velocity| Note {
        tick,
        key: key + up,
        len,
        velocity,
        expression: Default::default(),
        ops: Default::default(),
    };
    vec![
        one(STEP, 0, STEP * 3, 100),
        one(STEP + 7, 4, STEP * 2, 70),
        one(STEP * 5, 0, STEP, 120),
        one(STEP * 6, 0, STEP * 4, 90),
    ]
}
/// The same by hand.
fn score(seq: &Sequence, notes: &[Note], rate: Rate) -> Score {
    let mut all = vec![];
    for n in notes {
        let at = |tick| seq.frame_at(tick, 0, rate);
        let (channel, key, velocity) = (0, n.key, n.velocity);
        all.push((at(n.tick), LiveMidi::On { channel, key, velocity }));
        all.push((at(n.tick + n.len), LiveMidi::Off { channel, key }));
    }
    // Releases first, as a clip has them.
    all.sort_by_key(|(at, m)| (*at, matches!(m, LiveMidi::On { .. })));
    all
}
pub(super) fn put(s: &mut Session, notes: Vec<Note>) -> Result<()> {
    let mut seq = s.tracks[0].sequence()?;
    seq.notes = notes;
    let bank = s.tracks[0].bank.clone();
    s.reinstrument(0, seq, bank)
}
pub(super) fn same(name: &str, a: &[Frame], b: &[Frame]) {
    assert!(a.iter().any(|x| x[0].abs() > 1e-3), "{name} is silent");
    let apart = a.iter().zip(b).position(|(x, y)| x.map(f32::to_bits) != y.map(f32::to_bits));
    if let Some(i) = apart {
        let far = a.iter().zip(b).map(|(x, y)| (x[0] - y[0]).abs()).fold(0., f32::max);
        panic!("{name}: frame {i}, {:?} and {:?}, {far} at most", a[i], b[i]);
    }
}
/// Play the notes both ways on the first track of a song, at the rate that it
/// has chosen.
pub(super) fn both(name: &str, mut s: Session, key: u8) -> Result<()> {
    let notes = notes(key);
    put(&mut s, notes.clone())?;
    let a = written(&s.at_own(), 400)?;
    let score = score(&s.tracks[0].sequence()?, &notes, s.chosen);
    put(&mut s, vec![])?;
    for steps in [None, Some(3)] {
        let b = play(&s.at_own(), 0, &score, 400, steps)?;
        same(&format!("{name} {steps:?} {:?}", s.chosen), &a, &b[..a.len()]);
    }
    Ok(())
}

#[test]
fn a_hand_plays_every_instrument_as_a_clip_does() -> Result<()> {
    for (name, key) in all() {
        both(&name, session(track(&name, Default::default())?), key)?;
    }
    Ok(())
}
#[test]
fn a_hand_plays_as_a_clip_does_at_other_rates() -> Result<()> {
    for rate in OTHERS {
        for (name, key) in all() {
            let mut s = session(track(&name, Default::default())?);
            s.chosen = rate;
            both(&name, s, key)?;
        }
    }
    Ok(())
}
#[test]
fn a_hand_plays_patches_and_plugins_as_a_clip_does() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    crate::audio::plugins::use_config(tmp.path());
    let plain = || Ok::<_, anyhow::Error>(session(track("Synth", Default::default())?));
    for preset in [0, 1, 2, 3, 9] {
        let mut s = plain()?;
        s.tracks[0].lane.modular = modular::Patch::preset(preset);
        both(modular::PRESETS[preset], s, 57)?;
    }
    for (name, p) in [
        ("multi", hosted::studio("multi")),
        ("choir", hosted::studio("choir")),
        ("parts", guest_vst3(1)),
    ] {
        let mut s = plain()?;
        s.tracks[0].lane.plugin = Some(p);
        s.settle_plugins();
        both(name, s, 60)?;
    }
    Ok(())
}
#[test]
fn note_effects_make_the_same_of_what_a_hand_plays() -> Result<()> {
    for kind in [Kind::Arpeggiator, Kind::Chord, Kind::Echo] {
        let mut s = session(track("Polysynth", Default::default())?);
        let fx = Chain(vec![Device::new(kind)]);
        s.tracks[0].lane.sequence.as_mut().unwrap().fx = fx;
        both(kind.name(), s, 57)?;
    }
    Ok(())
}

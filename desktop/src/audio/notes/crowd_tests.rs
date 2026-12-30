// SPDX-License-Identifier: GPL-3.0-or-later
//! Blocks in which more notes begin and end than usual.
use super::*;
use crate::audio::device_tests::allocations;

/// Every key goes up and down again within one block. The thread that makes
/// the sound has the room for it already.
#[test]
fn all_keys_at_once_take_nothing_from_the_heap() -> Result<()> {
    let mut s = Session::default();
    let seq = session::Sequence::new(120, 1);
    let voice = session::Voice::Saw;
    let t = session::sequence_track("Keys".into(), seq, voice, 10, &[])?;
    s.tracks.push(t);
    let mut n = Notes::telling(&s, &s.tracks[0], s.sections().into())?;
    let strike = |n: &mut Notes, at: u64, on: bool, id: u64| {
        let cues = &mut n.live.as_mut().unwrap().cues;
        cues.extend((0..128).map(|key| (at + EPOCH, on, key, 100, 0, id + key as u64)));
    };
    let mut block = |start: u64, cues: &[(u64, bool, u64)]| {
        n.begin(start, start == 0);
        cues.iter()
            .for_each(|&(at, on, id)| strike(&mut n, at, on, id));
        let took = allocations(|| n.finish(start + 256));
        (took, n.events.clone())
    };
    let down = |at| (0..128).map(move |key| (at, key, 100));
    let up = |at| (0..128).map(move |key| (at, key, 0));

    let (took, events) = block(0, &[(9, true, 0)]);
    assert_eq!(took, 0);
    assert!(events.into_iter().eq(down(9)));
    let (took, events) = block(256, &[(256 + 40, false, 0), (256 + 41, true, 500)]);
    assert_eq!(took, 0);
    assert!(events.into_iter().eq(up(40).chain(down(41))));
    let (took, events) = block(512, &[(512, false, 500)]);
    assert_eq!(took, 0);
    assert!(events.into_iter().eq(up(0)));
    Ok(())
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! Conditions that compare a note with those before it, and the channel of a
//! note, against examples written out by hand.
use super::{tests::*, *};
use Occurrence::*;

fn when(x: Occurrence) -> Operators {
    ops(|o| o.occurrence = x)
}
fn sent(channel: u8, x: Occurrence) -> Operators {
    ops(|o| (o.channel, o.occurrence) = (channel, x))
}
/// Places and keys of what is heard in a round, in steps of 120 ticks.
fn on(s: &Sequence, cycle: u32) -> Vec<(u64, u8)> {
    let out = heard(&plan(s, Play::default()), span(cycle));
    out.iter().map(|n| (n.0 / 120, n.1)).collect()
}

/// One note at a time: the key of the one before decides.
#[test]
fn a_note_can_go_by_the_key_of_the_one_before() {
    for (x, want) in [
        // The first always plays. After 60 and 60 both 64 are left out, and as
        // what is not heard does not count, the last one follows a 60 again.
        (SameKey, [(0, 60), (2, 60), (8, 60)]),
        (OtherKey, [(0, 60), (4, 64), (8, 60)]),
    ] {
        let rest = [(240, 60), (480, 64), (720, 64), (960, 60)];
        let mut notes = vec![(0, 60, ops(|_| ()))];
        notes.extend(rest.map(|(tick, key)| (tick, key, when(x))));
        let s = bar(&notes);
        assert_eq!(on(&s, 0), want, "{x:?}");
        assert_eq!(on(&s, 1), want, "{x:?}");
    }
}

/// Notes that begin together are one moment. One key of it is enough to be the
/// same, and they are not compared with each other.
#[test]
fn chords_are_one_moment() {
    let s = bar(&[
        (0, 60, ops(|_| ())),
        (0, 64, ops(|_| ())),
        // Both stand in the chord before, and the third does not.
        (240, 60, when(SameKey)),
        (240, 64, when(OtherKey)),
        (240, 67, when(OtherKey)),
        // 60 and 67 were heard last.
        (480, 60, when(SameKey)),
        (480, 64, when(SameKey)),
        (480, 67, when(OtherKey)),
        // Only 60 was.
        (720, 60, when(OtherKey)),
        (720, 67, when(OtherKey)),
        (720, 67 + 12, when(OtherKey)),
    ]);
    assert_eq!(
        on(&s, 0),
        [(0, 60), (0, 64), (2, 60), (2, 67), (4, 60), (6, 67), (6, 79)]
    );
}

/// Nothing was heard before the first note of a round, whichever one it is, and
/// what was silent or muted is looked past.
#[test]
fn every_round_begins_anew_and_silence_is_looked_past() {
    for (x, plays) in [(SameKey, false), (OtherKey, true), (SameChannel, false), (OtherChannel, true)] {
        let s = bar(&[(0, 60, when(x)), (960, 60, ops(|_| ()))]);
        for cycle in 0..3 {
            assert_eq!(on(&s, cycle).len(), 1 + usize::from(plays), "{x:?} {cycle}");
        }
    }
    let s = bar(&[
        (0, 60, ops(|_| ())),
        (240, 62, ops(|o| o.mute = true)),
        (480, 64, ops(|o| o.chance = 0)),
        (720, 65, when(NotFirst)),
        (960, 60, when(SameKey)),
        (1200, 65, when(OtherKey)),
    ]);
    assert_eq!(on(&s, 0), [(0, 60), (8, 60), (10, 65)]);
    // 65 is heard in the second round, and 60 is another key then.
    assert_eq!(on(&s, 1), [(0, 60), (6, 65)]);
}

/// The same for channels, whatever the keys are.
#[test]
fn a_note_can_go_by_the_channel_of_the_one_before() {
    let s = bar(&[
        (0, 60, sent(0, Always)),
        (240, 62, sent(0, SameChannel)),
        (480, 64, sent(3, SameChannel)),
        (720, 65, sent(3, OtherChannel)),
        (960, 67, sent(3, SameChannel)),
        (1200, 69, sent(15, OtherChannel)),
        (1440, 71, sent(3, SameChannel)),
    ]);
    assert_eq!(on(&s, 0), [(0, 60), (2, 62), (6, 65), (8, 67), (10, 69)]);
    // A chord on two channels is the same as either.
    let s = bar(&[
        (0, 60, sent(1, Always)),
        (0, 62, sent(2, Always)),
        (240, 60, sent(1, SameChannel)),
        (240, 62, sent(2, SameChannel)),
        (240, 64, sent(3, OtherChannel)),
        (240, 65, sent(1, OtherChannel)),
    ]);
    assert_eq!(on(&s, 0).len(), 5);
}

/// The channel reaches whatever plays the notes, and effects go by it.
#[test]
fn notes_carry_their_channel() {
    let channels = |s: &Sequence| {
        let mut out = vec![];
        plan(s, Play::default()).pass(span(0)).advance(u64::MAX / 4, |c| {
            if c.on {
                out.push((c.key, c.channel));
            }
        });
        out
    };
    let mut s = bar(&[
        (0, 60, sent(0, Always)),
        (240, 62, sent(4, Always)),
        (480, 64, ops(|o| (o.channel, o.repeats) = (15, 2))),
    ]);
    assert_eq!(channels(&s), [(60, 0), (62, 4), (64, 15), (64, 15)]);
    let mut filter = Device::new(Kind::ChannelFilter);
    let at = (0..filter.kind.specs().len()).find(|i| filter.kind.specs()[*i].name == "Channel 5");
    filter.put(at.unwrap() as u16, 0);
    s.fx = Chain(vec![filter]);
    assert_eq!(channels(&s), [(60, 0), (64, 15), (64, 15)]);
}

/// Projects that use none of this are saved as they were, one that does is read
/// back, and what cannot be is refused.
#[test]
fn files_hold_what_is_used_alone() {
    let text = |o: &Operators| serde_json::to_string(o).unwrap();
    let plain = text(&ops(|o| o.chance = 50));
    assert!(!plain.contains("channel"), "{plain}");
    for x in Occurrence::ALL {
        let o = sent(7, x);
        assert_eq!(serde_json::from_str::<Operators>(&text(&o)).unwrap(), o);
        assert!(o.valid());
        assert_eq!(sent(0, x).valid_event(), !x.of_notes(), "{x:?}");
    }
    assert!(!sent(1, Always).valid_event());
    assert!(!sent(16, Always).valid());
    assert!(ops(|o| o.channel = 1).summary().contains("channel 2"));
}

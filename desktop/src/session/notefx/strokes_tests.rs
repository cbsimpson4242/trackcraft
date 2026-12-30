// SPDX-License-Identifier: GPL-3.0-or-later
use super::super::tests::{play, Plain};
use super::*;

/// Eighths without any time between the strings.
fn blank(strokes: &[Stroke]) -> Device {
    let mut d = Device::new(Kind::Strum).with(TIME, 0).with(PATTERN, 1);
    d.strokes = strokes.to_vec();
    d.with(COUNT, strokes.len() as i16)
}
fn chord(from: i64, to: i64) -> Vec<Plain> {
    [60, 64, 67].map(|k| (from, to, k, 100)).to_vec()
}
fn sorted(mut all: Vec<Plain>) -> Vec<Plain> {
    all.sort_unstable();
    all
}
fn starts(all: &[Plain], key: u8) -> Vec<i64> {
    all.iter().filter(|n| n.2 == key).map(|n| n.0).collect()
}

#[test]
fn a_held_chord_is_strummed_in_time() {
    let at = PATTERNS.iter().position(|p| p.0 == "Campfire").unwrap();
    let d = Device::new(Kind::Strum).with(TIME, 0).strummed(at);
    assert_eq!(d.strum_pattern(), Some(at));
    // Written out by hand from "D.dU.udu", in eighths of 240 ticks. The light
    // strokes up leave the lowest of three strings alone.
    let mut want = vec![
        (0, 480, 60, 100),
        (480, 720, 60, 75),
        (720, 1440, 60, 95),
        (1440, 1920, 60, 75),
    ];
    for key in [64, 67] {
        want.extend([
            (0, 480, key, 100),
            (480, 720, key, 75),
            (720, 1200, key, 95),
            (1200, 1440, key, 65),
            (1440, 1680, key, 75),
            (1680, 1920, key, 65),
        ]);
    }
    assert_eq!(sorted(play(&[d], &chord(0, 1920), 1920)), sorted(want));
}

#[test]
fn strokes_have_a_way_a_speed_and_strings() {
    let of = |way, speed, strings| Stroke {
        way,
        speed,
        strings,
        ..Stroke::default()
    };
    let d = blank(&[
        Stroke::default(),
        of(Way::Up, 200, Strings::All),
        of(Way::Muted, 100, Strings::All),
        of(Way::Rest, 100, Strings::All),
        of(Way::Down, 100, Strings::Lower),
    ]);
    // 25 ms are 24 ticks at 120 BPM, and 40 ms a little more than 38.
    let out = play(&[d.with(TIME, 25)], &chord(0, 1200), 1200);
    let want = vec![
        // Down: the lowest first.
        (0, 264, 60, 100),
        (24, 252, 64, 100),
        (48, 240, 67, 100),
        // Up: the highest first, twice as fast. Damped by the next one.
        (240, 480, 67, 100),
        (252, 480, 64, 100),
        (264, 480, 60, 100),
        // Muted: short and quiet, and nothing goes on ringing.
        (480, 518, 60, 45),
        (504, 542, 64, 45),
        (528, 566, 67, 45),
        // The lower two of three, until the keys are let go.
        (960, 1200, 60, 100),
        (984, 1200, 64, 100),
    ];
    assert_eq!(sorted(out), sorted(want));
}

#[test]
fn the_pattern_keeps_to_the_song_or_to_the_first_key() {
    let d = blank(&[Stroke::default(); 4]);
    // In the middle of a stroke it waits for the next one.
    let out = play(std::slice::from_ref(&d), &chord(100, 900), 960);
    assert_eq!(starts(&out, 60), [240, 480, 720]);
    // A hand that is a little late still gets the one it was meant for.
    let out = play(std::slice::from_ref(&d), &chord(250, 900), 960);
    assert_eq!(starts(&out, 60), [250, 480, 720]);
    let first = d.clone().with(START, 1);
    let out = play(&[first], &chord(100, 900), 960);
    assert_eq!(starts(&out, 60), [100, 340, 580, 820]);
    // Every second stroke comes later.
    let out = play(&[d.with(SWING, 50)], &chord(0, 960), 960);
    assert_eq!(starts(&out, 60), [0, 360, 480, 840]);
}

#[test]
fn strings_come_and_go_while_it_plays() {
    let d = blank(&[Stroke::default(); 2]);
    let notes = [(0, 700, 60, 100), (0, 300, 64, 100), (300, 700, 72, 90)];
    let out = play(std::slice::from_ref(&d), &notes, 960);
    // A new key waits for the next stroke. One that is let go ends at once.
    let of = |key| -> Vec<(i64, i64)> {
        let own = out.iter().filter(|n| n.2 == key);
        own.map(|n| (n.0, n.1)).collect()
    };
    assert_eq!(of(60), [(0, 240), (240, 480), (480, 700)]);
    assert_eq!(of(64), [(0, 240), (240, 300)]);
    assert_eq!(of(72), [(480, 700)]);
    // The last finger of a chord, a moment behind the others, is one more
    // string of the same stroke.
    let notes = [(0, 480, 60, 100), (4, 480, 64, 100), (9, 480, 67, 100)];
    let out = play(&[d.with(TIME, 5)], &notes, 480);
    let first: Vec<i64> = [60, 64, 67].map(|k| starts(&out, k)[0]).to_vec();
    assert_eq!(first, [0, 4, 9]);
    assert_eq!(starts(&out, 64).len(), 2);
}

#[test]
fn it_counts_from_the_song_wherever_a_clip_begins() -> Result<()> {
    let mut s = Session {
        bpm: 120.into(),
        ..Session::default()
    };
    let empty = Sequence::new(120, 2);
    s.tracks.push(crate::session::sequence_track(
        "T".into(),
        empty,
        Voice::Saw,
        0,
        &[],
    )?);
    s.tracks[0].lane.clips.clear();
    let map = s.sections();
    // The clip begins on the second sixteenth of beat two.
    let (from, to) = (tempo::frame(&map, 1.25), tempo::frame(&map, 5.));
    let note = |key| Note {
        tick: 0,
        key,
        len: 1800,
        velocity: 100,
        expression: Default::default(),
        ops: Default::default(),
    };
    s.lay_notes(0, from, to, [60, 64, 67].map(note).to_vec())?;
    let mut d = blank(&[Stroke::default(); 4]);
    for i in 0..4 {
        d.stroke_mut(i).velocity = 10 * (i as u8 + 1);
    }
    s.tracks[0].lane.sequence.as_mut().unwrap().fx = Chain(vec![d]);
    let made = s.made_notes(0, 0, (0, to))?;
    let own: Vec<_> = made
        .iter()
        .filter(|n| n.key == 60)
        .map(|n| (n.tick, n.velocity))
        .collect();
    // Eighths of the song: number three is the one at beat 2 and a half.
    assert_eq!(own[..4], [(720, 40), (960, 10), (1200, 20), (1440, 30)]);
    Ok(())
}

#[test]
fn without_a_pattern_it_is_the_effect_that_it_was() -> Result<()> {
    let old = Device::new(Kind::Strum);
    let json = r#"[{"kind":"Strum","on":true,"values":[20,0]}]"#;
    assert_eq!(serde_json::to_string(&Chain(vec![old.clone()]))?, json);
    assert_eq!(
        serde_json::from_str::<Chain>(json)?.0,
        std::slice::from_ref(&old)
    );
    // What a pattern would be does not matter as long as it is off.
    let busy = old.clone().strummed(2).with(PATTERN, 0).with(SWING, 30);
    for order in 0..4 {
        let (a, b) = (
            old.clone().with(ORDER, order),
            busy.clone().with(ORDER, order),
        );
        let notes = [chord(0, 900), chord(1000, 1500), vec![(1510, 1700, 72, 80)]].concat();
        assert_eq!(play(&[a], &notes, 1920), play(&[b], &notes, 1920));
    }
    // And it is the old code that plays it.
    let stage = |d: &Device, moving: &Moving| {
        let clock = Clock {
            unit: unit(120.into()),
            ..Clock::default()
        };
        Stage::new(d, 0, 1, 120.into(), clock, moving)
            .extra
            .is_some()
    };
    let dial = |p: usize| {
        Moving(vec![Dial {
            device: 0,
            what: What::Setting(p as u16),
        }])
    };
    assert!(!stage(&busy, &Moving::default()));
    assert!(!stage(&old, &dial(TIME)));
    assert!(stage(&old, &dial(PATTERN)));
    assert!(stage(&busy.with(PATTERN, 1), &Moving::default()));
    Ok(())
}

#[test]
fn patterns_are_valid_and_differ() -> Result<()> {
    for (i, p) in PATTERNS.iter().enumerate() {
        let d = Device::new(Kind::Strum).strummed(i);
        let chain = Chain(vec![d.clone()]);
        assert!(chain.valid(), "{}", p.0);
        assert_eq!(d.strum_pattern(), Some(i), "{}", p.0);
        assert_eq!(Chain::from_json(&chain.to_json()?)?, chain);
        assert!(p.0.len() <= 15);
        let out = play(&[d], &chord(0, 1920), 1920);
        assert!(out.len() > 6, "{}", p.0);
    }
    // Bad files are refused.
    let mut d = Device::new(Kind::Strum);
    d.stroke_mut(3).velocity = 0;
    assert!(!Chain(vec![d]).valid());
    let mut d = Device::new(Kind::Echo);
    d.strokes = vec![Stroke::default()];
    assert!(!Chain(vec![d]).valid());
    Ok(())
}

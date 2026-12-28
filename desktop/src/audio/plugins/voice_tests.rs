// SPDX-License-Identifier: GPL-3.0-or-later
//! Parameters of hosted instruments that move for single notes, with the two
//! synthetic plug-ins that add up what each of their voices hears.
use super::{studio_tests::studio, tests::setup, *};
use crate::{
    audio::{
        automation::{self, Owner, Param as Auto},
        graph_tests::assert_same,
        modulation::{self, assign, Home, Kind, Modulator},
        tests::render,
        Playback, Speaker, BLOCK,
    },
    session::{self, Session},
};

const TRACK: Owner = Owner::Track(0);
/// The fixtures give this share of the sum, so that nothing clips.
const SHARE: f32 = 256.;
/// Tick, key, length and velocity at 60 beats a minute: 100 frames a tick.
type Part<'a> = &'a [(u32, u8, u32, u8)];
fn frames(tick: u32) -> usize {
    tick as usize * 100
}
fn song(plugin: &Plugin, part: Part) -> Result<Session> {
    let mut seq = session::Sequence::new(60, 1);
    seq.notes = part
        .iter()
        .map(|&(tick, key, len, velocity)| session::Note {
            tick,
            key,
            len,
            velocity,
            expression: Default::default(),
            ops: Default::default(),
        })
        .collect();
    let mut t = session::sequence_track("Keys".into(), seq, session::Voice::Saw, 0, &[])?;
    t.lane.plugin = Some(plugin.clone());
    (t.lane.volume, t.lane.pan) = (1., 0.);
    let mut s = Session {
        master: 1.,
        tracks: vec![t],
        ..Session::default()
    };
    s.settle_plugins();
    Ok(s)
}
fn knob(s: &Session, id: u32) -> Auto {
    let all = automation::list(s, TRACK);
    let mut all = all.into_iter();
    all.find(|p| matches!(p, Auto::Plugin { id: i, .. } if *i == id))
        .expect("the parameter")
}
fn moved(s: &Session, m: Modulator, id: u32, by: f32) -> Result<Session> {
    let mut s = s.clone();
    let to = knob(&s, id);
    let all = modulation::all_mut(&mut s, TRACK).context("no track")?;
    let m = all.add(m)?;
    assign(&mut s, TRACK, m, 0, &to, by)?;
    Ok(s)
}
fn make(kind: Kind, set: &[(&str, f32)]) -> Modulator {
    Modulator::new(kind, Home::Instrument).with(set)
}
/// What each side has at a frame, before the share is taken.
fn at(mix: &[f32], frame: usize) -> [f32; 2] {
    [mix[frame * 2] * SHARE, mix[frame * 2 + 1] * SHARE]
}
#[track_caller]
fn near(got: [f32; 2], want: [f32; 2]) {
    for (a, b) in got.iter().zip(want) {
        assert!(
            (a - b).abs() < 2e-3 * b.abs().max(1.),
            "{got:?} is not {want:?}"
        );
    }
}
/// The two sums of voices with their force and what they hear.
fn sums(voices: &[(f32, f32)]) -> [f32; 2] {
    let one = |f: fn(f32) -> f32| voices.iter().map(|(v, x)| v * f(*x)).sum();
    [one(|x| x), one(|x| x * x)]
}
fn force(velocity: u8) -> f32 {
    velocity as f32 / 127.
}

#[test]
fn a_plugin_says_what_it_can_move_for_a_note() -> Result<()> {
    let _dir = setup();
    let (choir, keyed) = (studio("choir"), studio("keyed"));
    let has = choir.has();
    assert_eq!(
        (&has.noted[..], &has.keyed[..]),
        (&[1000, 1001][..], &[][..])
    );
    assert_eq!((has.voices, choir.room()), (32, Some((32, 1))));
    let has = keyed.has();
    // The third one only says that it moves, for all notes at once.
    assert_eq!((&has.noted[..], &has.keyed[..]), (&[][..], &[1000][..]));
    assert_eq!((has.voices, keyed.room()), (0, None));
    // The others are stored as they were.
    for name in ["multi", "midi", "late"] {
        let p = studio(name);
        let text = serde_json::to_string(&p)?;
        for word in ["noted", "keyed", "voices", "stack"] {
            assert!(!text.contains(word), "{name}: {word}");
        }
        assert!(!p.has().moves_notes(1000));
    }
    let mut four = choir.clone();
    four.stack = 4;
    assert!(four.valid() && four.room() == Some((8, 4)));
    let back: Plugin = serde_json::from_str(&serde_json::to_string(&four)?)?;
    assert_eq!((back.stack, back.has()), (4, choir.has()));
    four.stack = 17;
    assert!(!four.valid());
    Ok(())
}

/// Two notes at once hear different amounts, and the value stays.
#[test]
fn each_note_has_its_own_amount_of_a_parameter() -> Result<()> {
    let _dir = setup();
    let part = [(0, 60, 400, 127), (100, 64, 200, 40), (120, 60, 400, 90)];
    let s = song(&studio("choir"), &part[..2])?;
    let plain = render(&s)?;
    near(at(&plain, 5_000), sums(&[(1., 1.)]));
    near(at(&plain, 15_000), sums(&[(1., 1.), (force(40), 1.)]));
    // The level goes from 0 to 4 and is at 1. Force opens it by a half at most.
    let by_force = moved(&s, make(Kind::Velocity, &[]), 1000, 0.5)?;
    let mix = render(&by_force)?;
    let hears = |v: u8| (force(v), 1. + 2. * force(v));
    near(at(&mix, 5_000), sums(&[hears(127)]));
    near(at(&mix, 15_000), sums(&[hears(127), hears(40)]));
    near(at(&mix, 35_000), sums(&[hears(127)]));
    // Each keeps its own amount while it fades.
    near(at(&mix, 30_100), sums(&[hears(127), hears(40)]));
    // One key twice at once: the plug-in tells both apart.
    let twice = song(&studio("choir"), &[part[0], part[2]])?;
    let twice = moved(&twice, make(Kind::Velocity, &[]), 1000, 0.5)?;
    near(at(&render(&twice)?, 20_000), sums(&[hears(127), hears(90)]));
    // A parameter with steps lands on them. The knob is at 0 of 4.
    let steps = moved(&s, make(Kind::Velocity, &[]), 1001, 1.)?;
    let step = |v: u8| (force(v), 1. + 8. * (force(v) * 4.).round());
    near(at(&render(&steps)?, 15_000), sums(&[step(127), step(40)]));
    // Down below its range is its end.
    let down = moved(&s, make(Kind::Velocity, &[]), 1000, -1.)?;
    let low = |v: u8| (force(v), (1. - 4. * force(v)).max(0.));
    near(at(&render(&down)?, 15_000), sums(&[low(127), low(40)]));
    // It cannot do this with the third, which moves for all of them.
    let whole = moved(&s, make(Kind::Velocity, &[]), 1002, 0.25)?;
    let mix = render(&whole)?;
    let gain = 1. + force(40);
    let want = sums(&[(1., 1.), (force(40), 1.)]).map(|x| x * gain);
    near(at(&mix, 15_000), want);
    Ok(())
}
/// Envelopes begin with their notes, wherever others are, and hands and curves
/// move the value below all of them.
#[test]
fn envelopes_of_notes_add_up_over_a_moving_value() -> Result<()> {
    let _dir = setup();
    let choir = studio("choir");
    let hill = || {
        let set = [
            ("Attack", 80.),
            ("Decay", 200.),
            ("Sustain", 0.3),
            ("Release", 300.),
        ];
        make(Kind::Adsr, &set)
    };
    let part = [(0, 60, 300, 100), (77, 67, 150, 70), (301, 60, 60, 120)];
    let build = |part: Part| -> Result<Session> {
        let mut s = moved(&song(&choir, part)?, hill(), 1000, 0.6)?;
        let to = knob(&s, 1000);
        let line = [(0, 0.05), (40_000, 0.35)];
        let points = line.map(|(at, v)| automation::Point::new(at, v, automation::Shape::Linear));
        automation::store(&mut s, TRACK, &to, points.to_vec())?;
        Ok(s)
    };
    let whole = render(&build(&part)?)?;
    let mut sum = vec![0f32; whole.len()];
    for n in part {
        for (y, x) in sum.iter_mut().zip(render(&build(&[n])?)?) {
            *y += x;
        }
    }
    let far = whole.iter().zip(&sum).map(|(a, b)| (a - b).abs());
    assert!(far.fold(0., f32::max) < 1e-6);
    // It moves by more than the curve does: up to its height and back.
    let level = |frame: usize| at(&whole, frame)[0] / force(100);
    assert!(level(3_840) > 2.3 && level(500) < 1. && level(7_600) < level(3_840));
    Ok(())
}
/// Every voice of a stack has its own place, and all of them end.
#[test]
fn a_stack_of_plugin_voices_spreads_out() -> Result<()> {
    let _dir = setup();
    let mut choir = studio("choir");
    choir.stack = 5;
    let part = [(0, 60, 200, 127), (100, 64, 100, 64)];
    let s = song(&choir, &part)?;
    near(at(&render(&s)?, 5_000), sums(&[(1., 1.); 5]));
    let spread = moved(&s, make(Kind::Stack, &[]), 1000, 0.2)?;
    let place = |v: u8, i: usize| (force(v), 1. + 0.8 * (i as f32 / 2. - 1.));
    let five = |v: u8| (0..5).map(move |i| place(v, i));
    let mix = render(&spread)?;
    near(at(&mix, 5_000), sums(&five(127).collect::<Vec<_>>()));
    let both: Vec<_> = five(127).chain(five(64)).collect();
    near(at(&mix, 15_000), sums(&both));
    assert_eq!(at(&mix, 20_600), [0.; 2], "all have ended");
    // More voices than it has are not asked for by one note.
    choir.stack = 16;
    assert_eq!(choir.room(), Some((2, 16)));
    // One that cannot play a key twice at once gets each note once.
    let mut keyed = studio("keyed");
    keyed.stack = 5;
    near(
        at(&render(&song(&keyed, &part)?)?, 5_000),
        sums(&[(1., 1.)]),
    );
    Ok(())
}
/// Some plug-ins only tell keys apart.
#[test]
fn a_plugin_that_moves_keys_gets_amounts_for_keys() -> Result<()> {
    let _dir = setup();
    let part = [(0, 60, 400, 127), (100, 64, 200, 40)];
    let s = song(&studio("keyed"), &part)?;
    let mix = render(&moved(&s, make(Kind::Velocity, &[]), 1000, 0.5)?)?;
    let hears = |v: u8| (force(v), 1. + 2. * force(v));
    near(at(&mix, 15_000), sums(&[hears(127), hears(40)]));
    near(at(&mix, 35_000), sums(&[hears(127)]));
    Ok(())
}
/// A plug-in that says nothing about notes is moved as a whole by the last
/// note, and is sent what it always was. It would fall over anything else.
#[test]
fn others_are_moved_as_a_whole_as_before() -> Result<()> {
    let _dir = setup();
    let mut multi = studio("multi");
    multi.set(1000, 0.2)?;
    // Asking for a stack changes nothing about it either.
    multi.stack = 8;
    let part = [(0, 60, 400, 127), (100, 60 + 12, 200, 40)];
    let s = song(&multi, &part)?;
    let host = Host::for_mix(s.tracks[0].lane.plugin.as_ref().unwrap(), 0)?;
    assert!(host.guests.is_none());
    let s = moved(&s, make(Kind::Velocity, &[]), 1000, 0.5)?;
    let mix = render(&s)?;
    let left = |frame: usize| mix[frame * 2];
    // The first output plays the first key: its force times the level.
    assert!((left(5_000) - (0.2 + 0.5)).abs() < 1e-3, "{}", left(5_000));
    let later = 0.2 + 0.5 * force(40);
    assert!((left(15_000) - later).abs() < 1e-3, "{}", left(15_000));
    Ok(())
}
/// Hundreds of notes one after another, each with its own number and amount.
#[test]
fn notes_that_have_ended_make_room_for_others() -> Result<()> {
    let _dir = setup();
    let part: Vec<_> = (0..700u32)
        .map(|i| (i * 2, 30 + (i * 7 % 60) as u8, 1, 30 + (i * 13 % 90) as u8))
        .collect();
    let s = song(&studio("choir"), &part)?;
    let mix = render(&moved(&s, make(Kind::Velocity, &[]), 1000, 0.5)?)?;
    let hears = |v: u8| (force(v), 1. + 2. * force(v));
    for i in (3..part.len()).step_by(37) {
        // Each lasts for 100 frames and 480 more.
        let now = frames(part[i].0) + 50;
        let sounding: Vec<_> = part[..=i]
            .iter()
            .filter(|n| frames(n.0) + 100 + 480 > now)
            .map(|n| hears(n.3))
            .collect();
        assert!(sounding.len() >= 3);
        near(at(&mix, now), sums(&sounding));
    }
    Ok(())
}
/// The same live and in an export, on any number of threads, with every kind of
/// modulator and after it was saved.
#[test]
fn moved_notes_are_the_same_everywhere() -> Result<()> {
    let _dir = setup();
    let mut choir = studio("choir");
    choir.stack = 3;
    let part = [(0, 60, 200, 127), (61, 64, 150, 80), (190, 60, 100, 50)];
    let mut s = song(&choir, &part)?;
    for (i, kind) in Kind::ALL.into_iter().enumerate() {
        // Those that listen elsewhere have nothing to hear here.
        if kind.listens() || kind.feeds().is_empty() && !make(kind, &[]).noted() {
            continue;
        }
        s = moved(&s, make(kind, &[]), 1000 + (i % 2) as u32, 0.03)?;
    }
    s = moved(
        &s,
        make(Kind::Lfo, &[("Rate", 7.), ("Start", 1.)]),
        1000,
        0.1,
    )?;
    let mix = render(&s)?;
    assert!(mix.iter().any(|x| x.abs() > 1e-3) && mix.iter().all(|x| x.is_finite()));
    let bits = |x: &[f32]| x.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
    assert!(bits(&mix) == bits(&render(&s)?), "it differs from itself");
    assert!(assert_same(&s, 5, 12_000, 1)?);
    let (mut play, mut speaker) = Playback::prepare(&s, 0, false, crate::audio::RATE, 0)?;
    let heard = listen(&play, &mut speaker, mix.len() / 2);
    play.stop()?;
    assert!(heard.len() >= mix.len(), "it ends early");
    // Playback only differs by its limit at full scale.
    let limited = mix.iter().map(|x| x.clamp(-1., 1.));
    let far = heard.iter().zip(limited);
    let far = far.into_iter().position(|(a, b)| (a - b).abs() > 1e-15);
    assert_eq!(far, None, "live differs");
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("a.tcs");
    s.save(&path, false)?;
    let back = Session::open(&path)?;
    let (a, b) = (&s.tracks[0].lane, &back.tracks[0].lane);
    assert_eq!(b.plugin.as_ref().unwrap().stack, 3);
    assert_eq!(a.modulation, b.modulation);
    assert!(bits(&mix) == bits(&render(&back)?), "saved, it differs");
    Ok(())
}
/// What a sound device would get, block by block.
fn listen(p: &Playback, speaker: &mut Speaker, frames: usize) -> Vec<f32> {
    let mut out = vec![];
    while out.len() < frames * 2 && !p.done() {
        let mut data = [0f32; 2 * BLOCK];
        while speaker.rx.slots() < BLOCK && !speaker.rx.is_abandoned() {
            thread::yield_now();
        }
        let n = speaker.rx.slots().min(BLOCK);
        speaker.fill(&mut data);
        out.extend_from_slice(&data[..n * 2]);
    }
    out
}

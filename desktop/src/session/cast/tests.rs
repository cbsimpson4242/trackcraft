// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::{
    audio::{
        graph_tests::{newer, union::whole},
        plugins::tests::setup,
    },
    session::{
        clips::Repeat,
        launcher::Motion,
        notefx::Plan,
        sequence::{Note, PPQ},
        tempo::{parts, Meter, Point as Beat},
    },
};
use serde_json::Value;

/// Other rates than that of files.
fn others() -> impl Iterator<Item = Rate> {
    Rate::ALL.into_iter().filter(|r| *r != Rate::FILE)
}
/// A song whose tempo rises, with a phrase that is cut, repeated and launched,
/// and ends between ticks.
fn curved() -> Result<Session> {
    let mut seq = Sequence::new(120, 4);
    seq.notes = (0..31u32)
        .map(|k| Note {
            tick: k * 121,
            key: 40 + k as u8,
            len: 90,
            velocity: 100,
            expression: Default::default(),
            ops: Default::default(),
        })
        .collect();
    let track = sequence::sequence_track("Keys".into(), seq, Voice::Saw, 0, &[])?;
    let mut s = Session {
        tracks: vec![track],
        ..Session::default()
    };
    s.tracks[0].lane.swing = 33;
    s.use_phrases(0)?;
    s.tracks[0].split(0, 100_001);
    s.tracks[0].split(1, 200_003);
    {
        let c = &mut s.tracks[0].lane.clips[2];
        c.start = 401_117;
        c.len = 500_009;
        let repeat = Repeat {
            from: 3 * PPQ,
            len: 7 * PPQ / 4,
        };
        c.notes.as_mut().unwrap().repeat = Some(repeat);
    }
    let mut slot = s.tracks[0].lane.clips[0].clone();
    slot.set_cue(|c| {
        (c.loop_start, c.loop_len, c.entry) = (24_000, 48_000, 6_000);
    });
    s.tracks[0].lane.slots = Some(vec![Some(slot)]);
    let beat = |at: f64, bpm: f64, ramp: bool| Beat {
        at: parts(at),
        bpm: bpm.into(),
        ramp,
    };
    let points = [beat(0., 97.3, true), beat(9.3, 171., false), beat(20., 60., true), beat(31., 140., false)];
    let meters = [(0., 4), (12., 3)].map(|(at, over)| Meter {
        at: parts(at),
        over,
        under: 4,
    });
    s.retime(&points, &meters)?;
    Ok(s)
}
fn songs() -> Result<Vec<Session>> {
    let mut all = vec![events::sample::busy()?, curved()?];
    for n in 0..12 {
        all.push(newer(n)?);
    }
    for n in 0..6 {
        all.push(whole(n)?);
    }
    Ok(all)
}
/// Frame, on or off, key, velocity and what tells the note from others.
type Said = (u64, bool, u8, u8, u64);
/// Everything that the notes of a track do, without what they are played by.
fn heard(s: &Session, t: &Track) -> Result<Vec<Said>> {
    let plan = Plan::always(s, t, s.sections().into())?;
    let mut out = vec![];
    for p in Plan::parts(&t.laid()) {
        // A second behind, as a pass may begin before the song.
        let shift = s.rate.u64();
        let mut pass = plan.pass_over(p.span(shift), p.flow(), p.rings());
        pass.advance(p.end + shift, |c| {
            out.push((c.frame - shift, c.on, c.key, c.velocity, c.id));
        });
    }
    out.sort();
    Ok(out)
}

#[test]
fn at_the_rate_of_files_the_engine_gets_the_project_itself() -> Result<()> {
    let s = curved()?;
    assert!(matches!(s.at_rate(Rate::FILE), Cow::Borrowed(x) if std::ptr::eq(x, &s)));
    Ok(())
}

#[test]
fn clips_go_to_the_nearest_frame_and_what_met_still_meets() -> Result<()> {
    let _dir = setup();
    for (n, s) in songs()?.iter().enumerate() {
        // The copy has nothing of what is deactivated.
        let s = s.woken();
        for rate in others() {
            let new = s.at_rate(rate);
            for (t, u) in s.tracks.iter().zip(&new.tracks) {
                let spelled = s.spelled(t);
                let (old, new) = (spelled.laid(), new.spelled(u).into_owned());
                let new = new.laid();
                assert_eq!(old.len(), new.len());
                for (a, b) in old.iter().zip(new.iter()) {
                    let at = |x: i64| rate.signed(x);
                    assert_eq!(b.start, rate.long(a.start), "song {n} {rate:?}");
                    assert_eq!(b.end(), rate.long(a.end()), "song {n} {rate:?}");
                    let zero = a.start as i64 - a.offset as i64;
                    assert_eq!(b.start as i64 - b.offset as i64, at(zero));
                    let begin = zero - a.along as i64;
                    let place = |x: u64| (at(begin + x as i64) - at(begin)) as u64;
                    assert_eq!(b.fade_in.map(|f| f.0), a.fade_in.map(|f| place(f.0)));
                    assert_eq!(b.fade_out.map(|f| f.1), a.fade_out.map(|f| place(f.1).max(place(f.0) + 1)));
                }
            }
        }
    }
    Ok(())
}

/// An engine that gets the copy sounds as long and begins at the same moments.
#[test]
fn an_engine_plays_the_copy_in_time() -> Result<()> {
    let start = 24_691;
    let mut seq = Sequence::new(120, 1);
    seq.notes = vec![Note {
        tick: 0,
        key: 69,
        len: PPQ,
        velocity: 127,
        expression: Default::default(),
        ops: Default::default(),
    }];
    let mut track = sequence::sequence_track("Keys".into(), seq, Voice::Saw, 0, &[])?;
    track.lane.clips[0].start = start;
    let s = Session {
        tracks: vec![track],
        ..Session::default()
    };
    let first = |s: &Session| -> Result<usize> {
        let pcm = crate::audio::tests::excerpt(s, 0, s.rate.usize())?;
        assert!(pcm.iter().all(|x| x.is_finite()) && pcm.iter().any(|x| x.abs() > 0.05));
        let at = pcm.chunks_exact(2).position(|f| f[0] != 0.);
        at.context("nothing is heard")
    };
    let lead = first(&s)? - start as usize;
    assert!(lead < 4, "{lead}");
    for rate in others() {
        let at = first(&s.at_rate(rate))?;
        let far = at as i64 - rate.long(start) as i64;
        assert!((0..4).contains(&far), "{far} at {rate:?}");
    }
    Ok(())
}
/// Repeats and events are laid out for the copy, which must not bring back what
/// is deactivated.
#[test]
fn what_is_deactivated_stays_silent_at_every_rate() -> Result<()> {
    let _dir = setup();
    let mut laid = 0;
    for mut s in songs()? {
        for (i, t) in s.tracks.iter_mut().enumerate() {
            t.lane.rest.track = i % 2 == 0;
            t.lane.clips.iter_mut().for_each(|c| c.off = true);
        }
        for rate in others() {
            let new = s.at_rate(rate);
            for t in &new.tracks {
                laid += usize::from(t.laid.is_some());
                assert!(new.spelled(t).laid().iter().all(|c| !c.heard()), "{rate:?}");
                assert!(new.awake().spelled(t).laid().iter().all(|c| !c.heard()));
            }
        }
    }
    assert!(laid > 20, "{laid}");
    Ok(())
}

#[test]
fn notes_play_on_the_nearest_frame_at_every_rate() -> Result<()> {
    let _dir = setup();
    let mut all = 0;
    for (n, s) in songs()?.iter().enumerate() {
        let s = s.woken();
        for (i, t) in s.tracks.iter().enumerate().filter(|t| t.1.takes_notes()) {
            // What note effects do on their own clock is not looked at here.
            let mut s = Session::clone(&s);
            if let Some(q) = &mut s.tracks[i].lane.sequence {
                q.fx.0.clear();
            }
            let before = heard(&s, &s.tracks[i])?;
            all += before.len();
            for rate in others() {
                let new = s.at_rate(rate);
                let after = heard(&new, &new.tracks[i])?;
                let key = |c: &Said| (c.4, c.1, c.2, c.3, c.0);
                let split = |all: &[Said]| {
                    let mut all = all.to_vec();
                    all.sort_by_key(key);
                    all.into_iter().partition::<Vec<_>, _>(|c| c.1)
                };
                let ((a, ends), (b, others)) = (split(&before), split(&after));
                assert_eq!(a.len(), b.len(), "song {n} track {i} {rate:?}");
                for (a, b) in a.iter().zip(&b) {
                    let want = (rate.long(a.0), a.1, a.2, a.3, a.4);
                    assert_eq!(want, *b, "song {n} track {i} {:?} {rate:?}", t.lane.name);
                }
                // A few ends of notes lie a frame of files away, which nobody
                // hears. One at the end of a clip may be left to that.
                let near = |x: u64, y: u64| x.abs_diff(y) <= rate.long(1).max(1);
                let clips = s.spelled(&s.tracks[i]).laid().into_owned();
                let last = |at: u64| clips.iter().any(|c| near(rate.long(c.end()), at));
                for b in &others {
                    let mut same = ends.iter().filter(|a| a.4 == b.4);
                    let found = last(b.0) || same.any(|a| near(rate.long(a.0), b.0));
                    assert!(found, "song {n} track {i} {b:?} {rate:?}");
                }
                for a in &ends {
                    let at = rate.long(a.0);
                    let mut same = others.iter().filter(|b| a.4 == b.4);
                    let found = last(at) || same.any(|b| near(at, b.0));
                    assert!(found, "song {n} track {i} {a:?} {rate:?}");
                }
            }
        }
    }
    assert!(all > 2_000, "{all}");
    Ok(())
}

#[test]
fn beats_are_at_the_same_moments_at_every_rate() -> Result<()> {
    let _dir = setup();
    for s in songs()? {
        let old = s.sections();
        for rate in others() {
            let new = s.at_rate(rate).sections();
            assert_eq!(old.len(), new.len());
            for (a, b) in old.iter().zip(&new) {
                assert_eq!(
                    (b.frame, b.beats, b.bpm, b.to, b.meter, b.bar, b.lead, b.rate),
                    (rate.long(a.frame), a.beats, a.bpm, a.to, a.meter, a.bar, a.lead, rate)
                );
            }
            for k in 0..4_000 {
                let beat = k as f64 * 0.37;
                let (a, b) = (tempo::place(&old, beat), tempo::place(&new, beat));
                // To a billionth of the way there.
                let there = a * rate.times();
                assert!((there - b).abs() <= there * 1e-9 + 1e-6, "{rate:?} {beat} {there} {b}");
                assert!((tempo::beat(&new, b) - beat).abs() < 1e-6);
            }
        }
    }
    Ok(())
}

#[test]
fn launched_loops_keep_the_tempo_at_every_rate() -> Result<()> {
    for bpm in [60., 97.3, 120., 133.337, 174.] {
        for count in [1u64, 3, 16, 61, 256] {
            let exact = count as f64 * 15. / bpm;
            let frames = (exact * RATE as f64).round() as u64;
            let mut c = Clip {
                start: 12_345,
                offset: 1_003,
                len: frames + 5_000,
                ..Clip::default()
            };
            c.set_cue(|c| (c.loop_start, c.loop_len) = (777, frames));
            for rate in others() {
                let own = c.cast_slot(rate, &mut Shared::default());
                let m = Motion::new(&own, Bpm::from(bpm), rate);
                let first = own.cue().loop_start;
                assert_eq!(first, rate.long(777), "{rate:?}");
                for k in [1u64, 2, 999, 100_000] {
                    let real = exact * k as f64 * rate.f64();
                    let at = (first + m.plays(0, k)) as f64 - first as f64;
                    assert!((at - first as f64 - real).abs() <= 1., "{bpm} {count} {rate:?} {k}");
                }
                // No frame is held.
                let mut at = 0;
                while at < 40 * frames {
                    let step = m.at(0, at).unwrap();
                    assert!(!step.held || step.run <= 1, "{bpm} {count} {rate:?} {at}");
                    at += step.run;
                }
            }
        }
    }
    Ok(())
}

/// Where a number is a place or a length in frames, by the names around it.
/// All others stay as they are.
const FRAMES: [&str; 33] = [
    "clips/start", "clips/offset", "clips/len", "clips/fade_in/", "clips/fade_out/",
    "clips/level/envelope//0", "clips/curves/points//0", "clips/blend/at",
    "clips/turn/from", "clips/turn/to", "clips/turn/hush", "clips/turn/song/at",
    "clips/turn/song/lap", "clips/turn/song/from", "clips/launch/loop_start",
    "clips/launch/loop_len", "clips/launch/entry", "clips/reel/repeat/from",
    "clips/reel/repeat/len", "clips/reel/list/start", "clips/reel/list/offset",
    "clips/reel/list/len", "clips/reel/list/fade_in/", "clips/reel/list/fade_out/",
    "clips/reel/list/level/envelope//0", "clips/reel/list/curves/points//0",
    "pan_curve//0", "automation//0", "curves/points//0", "strands/clips/under//0",
    "strands/clips/blocks/at", "strands/clips/blocks/len", "clips/reel/repeat/part",
];

/// Every number of a value, with the names around it.
fn numbers(v: &Value, name: &str, out: &mut Vec<(String, f64)>) {
    match v {
        Value::Number(n) => out.push((name.into(), n.as_f64().unwrap())),
        Value::Array(all) => {
            // Only of points and pairs does it matter which one it is.
            let small = all.first().is_some_and(Value::is_number) && all.len() <= 4;
            for (i, x) in all.iter().enumerate() {
                let own = match small && !name.ends_with("fade_in") && !name.ends_with("fade_out") {
                    true => format!("{name}/{i}"),
                    false if x.is_number() || x.is_array() => format!("{name}/"),
                    false => name.into(),
                };
                numbers(x, &own, out);
            }
        }
        Value::Object(all) => {
            for (k, x) in all {
                numbers(x, &format!("{name}/{k}"), out);
            }
        }
        _ => {}
    }
}
/// What of a track is kept, without what the engine is not given.
fn kept(t: &Track) -> Vec<(String, f64)> {
    fn bare(v: &mut Value) {
        match v {
            Value::Array(all) => all.iter_mut().for_each(bare),
            Value::Object(all) => {
                all.remove("takes");
                all.remove("brace");
                all.values_mut().for_each(bare);
            }
            _ => {}
        }
    }
    let mut v = serde_json::to_value(&t.lane).unwrap();
    bare(&mut v);
    let mut out = vec![];
    numbers(&v, "", &mut out);
    out
}

#[test]
fn at_twice_the_rate_only_frames_double() -> Result<()> {
    let _dir = setup();
    let double = Rate::try_from(96_000).unwrap();
    let mut seen = std::collections::BTreeSet::new();
    for (n, s) in songs()?.iter().enumerate() {
        let new = s.at_rate(double);
        for (t, u) in s.woken().tracks.iter().zip(&new.tracks) {
            // A slot is told how long its loop is, also where all else is as
            // usual, and then writes down all that it could say.
            let (mut t, mut u) = (t.clone(), u.clone());
            // Clips that double as slots are given to the engine as slots.
            t.lane.slots = Some(t.lane.launches());
            for l in [&mut t.lane, &mut u.lane] {
                let slots = l.slots.iter_mut().flatten().flatten();
                slots.for_each(|c| c.set_cue(|cue| cue.round = 1));
            }
            let (a, b) = (kept(&t), kept(&u));
            assert_eq!(a.len(), b.len(), "song {n}");
            for ((name, a), (other, b)) in a.iter().zip(&b) {
                assert_eq!(name, other);
                let slots = name.replace("/slots", "/clips");
                let own = slots.trim_start_matches('/');
                match FRAMES.iter().find(|f| own == **f) {
                    Some(f) => {
                        seen.insert(*f);
                        assert_eq!(2. * a, *b, "song {n} {name}");
                    }
                    None => assert_eq!(a, b, "song {n} {name}: a place in time?"),
                }
            }
        }
    }
    println!("{} of {} places were seen", seen.len(), FRAMES.len());
    for f in FRAMES.iter().filter(|f| !seen.contains(**f)) {
        println!("not in these songs: {f}");
    }
    assert!(seen.len() > 15);
    Ok(())
}

/// The bytes of its file.
fn file(s: &Session) -> Result<Vec<u8>> {
    let mut out = vec![];
    s.write_to(&mut out)?;
    Ok(out)
}

#[test]
fn a_project_keeps_its_rate_and_nothing_else_changes() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let first = curved()?;
    let before = file(&first)?;
    let word = |all: &[u8], w: &str| all.windows(w.len()).any(|x| x == w.as_bytes());
    let mut s = first;
    for rate in others() {
        s.chosen = rate;
        let path = dir.path().join(format!("{}.tcs", rate.hz()));
        s.save(&path, false)?;
        let back = Session::open(&path)?;
        assert_eq!((back.chosen, back.rate), (rate, Rate::FILE));
        // The mark is the same: an older version stops at the word.
        let own = file(&back)?;
        assert_eq!(own[..8], before[..8]);
        assert!(word(&own, &format!("\"rate\":{}}}", rate.hz())));
        s = back;
    }
    s.chosen = Rate::FILE;
    assert!(file(&s)? == before);
    assert!(!word(&before, "\"rate\":48000"));
    Ok(())
}

#[test]
fn no_other_rate_is_read() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut s = curved()?;
    s.chosen = Rate::try_from(96_000).unwrap();
    let mut bytes = file(&s)?;
    let word = b"\"rate\":96000}";
    let at = bytes.windows(word.len()).position(|x| x == word).unwrap();
    bytes[at + 7..at + 12].copy_from_slice(b"95000");
    let path = dir.path().join("x.tcs");
    std::fs::write(&path, bytes)?;
    assert!(Session::open(&path).is_err());
    Ok(())
}

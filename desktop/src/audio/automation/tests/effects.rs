// SPDX-License-Identifier: GPL-3.0-or-later
//! Settings of note effects under curves and modulators, as they are heard.
use super::*;
use crate::audio::modulation::{self, assign, Home, Kind as Mover, Modulator};
use notefx::{Chain, Device as Effect, Kind};

const NOTES: &[(u32, u8, u32, u8)] = &[
    (0, 60, 200, 100),
    (0, 64, 330, 80),
    (240, 55, 100, 120),
    (500, 67, 170, 60),
    (1000, 62, 230, 90),
];
fn played(chain: Vec<Effect>) -> Result<Session> {
    let mut q = Sequence::new(120, 1);
    q.notes = NOTES
        .iter()
        .map(|&(tick, key, len, velocity)| Note {
            tick,
            key,
            len,
            velocity,
            expression: Default::default(),
            ops: Default::default(),
        })
        .collect();
    q.fx = Chain(chain);
    let t = session::sequence_track("Notes".into(), q, Voice::Sine, 0, &[])?;
    let mut s = Session {
        master: 1.,
        tracks: vec![t],
        ..Session::default()
    };
    // A second track, whose chords can be listened to.
    let mut q = Sequence::new(120, 1);
    q.notes = [(0, 57), (0, 60), (0, 64), (480, 53), (480, 57), (480, 60)]
        .map(|(tick, key)| Note {
            tick,
            key,
            len: 480,
            velocity: 100,
            expression: Default::default(),
            ops: Default::default(),
        })
        .into();
    let mut guide = session::sequence_track("Guide".into(), q, Voice::Sine, 0, &[])?;
    guide.lane.mute = true;
    s.tracks.push(guide);
    if let routing::Key::Track(id) = routing::track_key(&mut s, 1)? {
        for d in &mut s.tracks[0].lane.sequence.as_mut().unwrap().fx.0 {
            if d.kind == Kind::ChordFit {
                d.values[1] = id as i16;
            }
        }
    }
    Ok(s)
}
fn effect(kind: Kind) -> Effect {
    let mut d = Effect::new(kind);
    if kind == Kind::Arpeggiator || kind == Kind::StepPlayer {
        for (i, s) in d.pattern().iter_mut().enumerate() {
            (s.velocity, s.pitch) = (60 + (i * 37 % 100) as u8, (i * 5 % 13) as i8);
        }
    }
    // What has nothing to play has nothing to be heard: rows without a step, a
    // pattern that is off.
    match kind {
        Kind::Rows => (0..notefx::rows::ROWS).for_each(|r| d.shake_row(r, r as u64)),
        Kind::Strum => d = d.strummed(6),
        _ => {}
    }
    d
}
fn own(s: &Session) -> Vec<Param> {
    let mut all = list(s, TRACK);
    all.retain(|p| matches!(p, Param::Notes { .. } | Param::NoteNode { .. }));
    all.retain(|p| modulation::refusal(s, TRACK, p).is_none());
    all
}
/// Moved by nothing that counts, so that it is played in the same way.
fn live(s: &Session) -> Result<Session> {
    let mut s = s.clone();
    let m = Modulator::new(Mover::Macro, Home::Track);
    let m = modulation::all_mut(&mut s, TRACK).unwrap().add(m)?;
    let to = own(&s)[0].clone();
    assign(&mut s, TRACK, m, 0, &to, 0.)?;
    Ok(s)
}

/// A curve that stands still, a macro and a modulator of the effect itself do
/// what the knob would, from the first note on.
#[test]
fn every_note_effect_moves_as_its_knobs_do() -> Result<()> {
    let (mut count, mut heard, mut bad) = (0, 0, vec![]);
    for kind in Kind::ALL.into_iter().filter(|k| *k != Kind::Patch) {
        let base = played(vec![effect(kind)])?;
        let plain = render(&live(&base)?)?;
        let all = own(&base);
        let chain = &base.tracks[0].lane.sequence.as_ref().unwrap().fx;
        let settled = chain.0[0].settings().filter(|p| chain.0[0].settled(*p));
        assert_eq!(all.len() + settled.count(), chain.0[0].settings().count());
        for (n, to) in all.iter().enumerate() {
            // Steps are many, and the later ones all like the first.
            if n >= chain.0[0].kind.specs().len() + 6 {
                break;
            }
            count += 1;
            if cfg!(debug_assertions) && count % 7 != 0 {
                continue;
            }
            let now = read(&base, TRACK, to).context("no value")?;
            let by = if now > 0.5 { -0.45 } else { 0.45 };
            let mut knob = live(&base)?;
            write(&mut knob, TRACK, to, now + by)?;
            let want = render(&knob)?;
            heard += usize::from(want != plain);
            let mut curve = base.clone();
            store(&mut curve, TRACK, to, pts(&[(0, now + by, LINE)]))?;
            let mut all = vec![("curve", render(&curve)?)];
            let note = modulation::homes(&base, TRACK);
            let note = note
                .iter()
                .map(|h| h.0)
                .find(|h| matches!(h, Home::Notes(_)));
            let note = note.context("no home")?;
            for (name, home) in [("track", Home::Track), ("effect", note)] {
                let mut s = base.clone();
                modulation::settle(&mut s, TRACK, home);
                let known = modulation::homes(&s, TRACK);
                let home = match home {
                    Home::Notes(_) => known
                        .iter()
                        .map(|h| h.0)
                        .find(|h| matches!(h, Home::Notes(_)))
                        .unwrap(),
                    home => home,
                };
                let m = Modulator::new(Mover::Macro, home).with(&[("Value", 1.)]);
                let m = modulation::all_mut(&mut s, TRACK).unwrap().add(m)?;
                let to = own(&s)[n].clone();
                assign(&mut s, TRACK, m, 0, &to, by)?;
                all.push((name, render(&s)?));
            }
            for (name, got) in all {
                let n = got.len().min(want.len());
                let d = apart(&got[..n], &want[..n]);
                if d > 1e-6 {
                    bad.push(format!("{kind:?} {:?} by {name}: {d}", to));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
    assert!(cfg!(debug_assertions) || count > 180, "{count}");
    assert!(
        heard * 3 > count / if cfg!(debug_assertions) { 7 } else { 1 },
        "{heard} of {count}"
    );
    Ok(())
}

/// Two places of a curve are two knobs, one after the other, and a modulator is
/// late by no more than it says.
#[test]
fn note_effects_follow_on_their_frame_from_anywhere() -> Result<()> {
    let base = played(vec![effect(Kind::Transpose)])?;
    let to = own(&base)[0].clone();
    // The last note is 50,000 frames into the song.
    let turned = |v: f32| -> Result<Vec<f32>> {
        let mut s = live(&base)?;
        write(&mut s, TRACK, &to, v)?;
        render(&s)
    };
    let (a, b) = (turned(0.5)?, turned(0.75)?);
    assert_ne!(a, b);
    let check = |x: &[f32], cut: usize, name: &str| {
        assert!(apart(&x[..cut * 2], &a[..cut * 2]) < 1e-6, "{name}");
        // The one before has long come to its end.
        assert!(apart(&x[50_000 * 2..], &b[50_000 * 2..]) < 1e-6, "{name}");
    };
    let mut s = base.clone();
    // A step takes 64 frames, and the note comes after it.
    let at = 49_900;
    store(&mut s, TRACK, &to, pts(&[(0, 0.5, HOLD), (at, 0.75, HOLD)]))?;
    let curve = render(&s)?;
    check(&curve, 50_000, "curve");
    // From the middle, and around a loop, it is where it was.
    for start in [30_000u64, 47_001] {
        let mut g = Graph::new(&s, start, false)?;
        let mut buf = [[0.; 2]; BLOCK];
        let mut out = vec![];
        while out.len() < 90_000 {
            let n = g.block(&mut buf)?;
            assert!(n > 0, "the song ends early");
            out.extend(buf[..n].iter().flatten());
        }
        let from = start as usize * 2;
        let quiet = (50_000 - start as usize) * 2;
        let part = &curve[from..from + out.len()];
        assert!(apart(&out[quiet..], &part[quiet..]) < 1e-6, "{start}");
    }
    // A step of a modulator that is worked out with the notes.
    let mut s = base.clone();
    let m = Modulator::new(Mover::Macro, Home::Track);
    let id = modulation::all_mut(&mut s, TRACK).unwrap().add(m)?;
    assign(&mut s, TRACK, id, 0, &to, 0.25)?;
    let value = list(&s, TRACK)
        .into_iter()
        .find(|p| matches!(p, Param::Modulator { param: 0, .. }))
        .context("no macro")?;
    for (at, name, hit) in [(49_000, "in time", true), (49_990, "too late", false)] {
        let mut s = s.clone();
        store(&mut s, TRACK, &value, pts(&[(0, 0., HOLD), (at, 1., HOLD)]))?;
        let got = render(&s)?;
        let (want, part) = (if hit { &b } else { &a }, 50_000 * 2..60_000 * 2);
        let near = apart(&got[part.clone()], &want[part]);
        assert!(near < 1e-6, "{name}: {near}");
    }
    Ok(())
}

/// Effects that look ahead do so by as much as they ever may, and nothing is
/// lost or cut on the way.
#[test]
fn settings_that_move_the_time_of_notes_agree_with_blocks_of_any_kind() -> Result<()> {
    let chain = [Kind::Quantize, Kind::Humanize, Kind::Echo, Kind::Length];
    let mut s = played(chain.map(effect).into())?;
    // Sections end anywhere, and cut the blocks of the mix.
    s.markers = vec![session::Marker {
        frame: 33_333,
        bpm: 93.into(),
        meter: 4,
    }];
    let lfo = Modulator::new(Mover::Lfo, Home::Track).with(&[("Rate", 3.3)]);
    let id = modulation::all_mut(&mut s, TRACK).unwrap().add(lfo)?;
    for (i, to) in own(&s).iter().enumerate() {
        if i % 3 == 0 {
            let _ = assign(&mut s, TRACK, id, 0, to, 0.4);
        } else if i % 3 == 1 {
            store(
                &mut s,
                TRACK,
                to,
                pts(&[(0, 0., LINE), (40_000, 1., LINE), (90_000, 0.2, HOLD)]),
            )?;
        }
    }
    let want = render(&s)?;
    assert!(want.iter().any(|x| x.abs() > 0.01));
    // Playback, export and stems have the same to the last bit, and so does an
    // engine that waits for its device.
    let (mut p, mut speaker) = Playback::prepare(&s, 0, false, RATE, 0)?;
    let heard = listen(&p, &mut speaker, usize::MAX);
    p.stop()?;
    same(heard.as_flattened(), &want);
    let dir = tempdir()?;
    let file = dir.path().join("mix.wav");
    export(&s, &file)?;
    same(&wav(&file)?, &want);
    s.save(&dir.path().join("a.tcs"), false)?;
    let again = Session::open(&dir.path().join("a.tcs"))?;
    same(&render(&again)?, &want);
    Ok(())
}

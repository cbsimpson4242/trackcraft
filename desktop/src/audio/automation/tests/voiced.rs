// SPDX-License-Identifier: GPL-3.0-or-later
//! Modulators that every note of an instrument has for itself.
use super::*;
use crate::{
    audio::{
        instruments::{self, Patch},
        modulation::{self, assign, Home, Kind, Modulator},
    },
    session::bank,
};

pub(super) fn phrase(patch: &Patch, notes: &[(u32, u8, u32, u8)]) -> Result<Session> {
    let mut seq = Sequence::new(120, 1);
    seq.notes = notes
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
    let mut samples = vec![];
    if patch.kind == instruments::Kind::Sampler {
        let tone: Vec<f32> = (0..60_000)
            .map(|i| ((i / 2) as f32 * 0.03).sin() * 0.4)
            .collect();
        samples = vec![bank::keep(&tone)?];
    }
    seq.play_with(patch.clone());
    let mut t = session::sequence::instrument_track("Keys".into(), seq, 0, samples)?;
    t.lane.volume = 1.;
    Ok(Session {
        master: 1.,
        tracks: vec![t],
        ..Session::default()
    })
}
pub(super) fn older(instrument: Instrument, notes: &[(u32, u8, u32, u8)]) -> Result<Session> {
    let mut seq = Sequence::new(120, 1);
    seq.instrument = instrument;
    seq.notes = notes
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
    (seq.osc_mix, seq.fm, seq.osc_interval) = (20, 10, 7);
    seq.release = 60;
    let mut t = session::sequence_track("Synth".into(), seq, Voice::Saw, 0, &[])?;
    t.lane.volume = 1.;
    Ok(Session {
        master: 1.,
        tracks: vec![t],
        ..Session::default()
    })
}
pub(super) fn patch(kind: instruments::Kind) -> Patch {
    let mut p = Patch::new(kind);
    if kind == instruments::Kind::Sampler {
        p.zones = instruments::zones::map(&[("a A2".into(), 30_000)]);
        p.zones[0].repeat = Some((8_000, 21_000));
    }
    if kind == instruments::Kind::Drums {
        p = instruments::factory(kind).swap_remove(0);
    }
    p
}
pub(super) fn on(s: &mut Session, m: Modulator, to: &[(Param, f32)]) -> Result<u16> {
    let id = modulation::all_mut(s, TRACK).unwrap().add(m)?;
    for (p, amount) in to {
        assign(s, TRACK, id, 0, p, *amount)?;
    }
    Ok(id)
}
pub(super) fn make(kind: Kind, set: &[(&str, f32)]) -> Modulator {
    Modulator::new(kind, Home::Instrument).with(set)
}
pub(super) fn setting(kind: instruments::Kind, id: &str) -> Param {
    Param::Patch {
        kind,
        id: id.into(),
    }
}
/// A chord whose notes begin and end at different times.
pub(super) const CHORD: [(u32, u8, u32, u8); 3] = [(0, 48, 1400, 120), (240, 55, 700, 60), (480, 64, 900, 90)];

/// The chord must be the sum of its notes played alone, which it only is if
/// every note has movement of its own.
pub(super) fn separate(name: &str, make: impl Fn(&[(u32, u8, u32, u8)]) -> Result<Session>) -> Result<f32> {
    let whole = render(&make(&CHORD)?)?;
    let mut sum = vec![0f32; whole.len()];
    for n in CHORD {
        for (y, x) in sum.iter_mut().zip(render(&make(&[n])?)?) {
            *y += x;
        }
    }
    let d = apart(&whole, &sum);
    assert!(whole.iter().any(|x| x.abs() > 0.01), "{name} is silent");
    Ok(d)
}

#[test]
fn every_note_of_a_chord_has_its_own_envelope() -> Result<()> {
    use instruments::Kind as I;
    let envelope = || {
        make(
            Kind::Adsr,
            &[("Attack", 60.), ("Decay", 300.), ("Sustain", 0.2)],
        )
    };
    let lfo = || make(Kind::Lfo, &[("Rate", 6.), ("Start", 1.), ("Fade in", 200.)]);
    let pitch = Param::Voice(Place::Tune);
    let level = Param::Voice(Place::Gain);
    let pan = Param::Voice(Place::Pan);
    for (kind, ids) in [
        (
            I::Polysynth,
            vec!["filter.cutoff", "osc1.tune", "osc1.width", "out.level"],
        ),
        (
            I::Wavetable,
            vec!["filter.cutoff", "osc1.position", "unison.spread"],
        ),
        (
            I::Fm,
            vec!["to1.from2", "op2.ratio", "filter.cutoff", "out.level"],
        ),
        (I::Phase, vec!["filter.cutoff", "out.level"]),
        (I::Organ, vec!["low.bar16", "out.level"]),
        (I::Sampler, vec!["filter.cutoff", "play.tune", "play.level"]),
    ] {
        let p = patch(kind);
        let layout = kind.layout();
        let ids: Vec<_> = ids
            .into_iter()
            .filter(|id| layout.find(id).is_some())
            .collect();
        assert!(!ids.is_empty(), "{kind:?}");
        let plain = render(&phrase(&p, &CHORD)?)?;
        let build = |notes: &[_]| {
            let mut s = phrase(&p, notes)?;
            let mut to: Vec<_> = ids.iter().map(|id| (setting(kind, id), -0.25)).collect();
            to.push((pitch.clone(), 0.2));
            // A setting of one zone is every note's own as well.
            to.extend(zone_param(&s.tracks[0].lane, 0, Place::Tune).map(|p| (p, -0.2)));
            on(&mut s, envelope(), &to)?;
            on(&mut s, lfo(), &[(level.clone(), 0.2), (pan.clone(), 0.4)])?;
            on(&mut s, make(Kind::Velocity, &[]), &[(level.clone(), 0.2)])?;
            // Something the whole track shares, on top of it.
            let free = make(Kind::Lfo, &[("Rate", 3.)]);
            on(&mut s, free, &[(to[0].0.clone(), 0.1)])?;
            Ok(s)
        };
        // Notes of an organ know whether another key is down already.
        let d = separate(kind.name(), build)?;
        assert!(d < 2e-4, "{kind:?}: {d}");
        assert!(apart(&render(&build(&CHORD)?)?, &plain) > 0.02, "{kind:?}");
    }
    Ok(())
}
#[test]
fn notes_of_the_older_synth_have_their_own_envelopes_too() -> Result<()> {
    let build = |notes: &[_]| -> Result<Session> {
        let mut s = older(Instrument::Synth, notes)?;
        on(
            &mut s,
            make(Kind::Adsr, &[("Attack", 80.), ("Decay", 200.)]),
            &[
                (Param::Instrument(Tone::SecondSine), 0.5),
                (Param::Instrument(Tone::Interval), 0.2),
            ],
        )?;
        on(
            &mut s,
            make(Kind::Velocity, &[]),
            &[
                (Param::Instrument(Tone::PhaseMod), 0.3),
                (Param::Instrument(Tone::Attack), 0.2),
                (Param::Instrument(Tone::Release), 0.3),
            ],
        )?;
        Ok(s)
    };
    // Undo the limit, which works on the sum.
    let wide =
        |s: &Session| -> Result<Vec<f32>> { Ok(render(s)?.iter().map(|x| x.atanh()).collect()) };
    let whole = wide(&build(&CHORD)?)?;
    let mut sum = vec![0f32; whole.len()];
    for n in CHORD {
        for (y, x) in sum.iter_mut().zip(wide(&build(&[n])?)?) {
            *y += x;
        }
    }
    let d = apart(&whole, &sum);
    assert!(d < 2e-4, "{d}");
    let plain = render(&older(Instrument::Synth, &CHORD)?)?;
    assert!(apart(&render(&build(&CHORD)?)?, &plain) > 0.02);
    Ok(())
}
#[test]
fn a_steady_modulator_on_a_voice_is_the_knob_moved() -> Result<()> {
    use instruments::Kind as I;
    // Velocity is worked out by each voice, and is one for all of these.
    let up = || make(Kind::Velocity, &[]);
    for kind in I::ALL {
        let p = patch(kind);
        let layout = kind.layout();
        let notes: Vec<_> = match kind {
            I::Drums => (0..8).map(|i| (i * 200, 36 + i as u8, 300, 127)).collect(),
            _ => CHORD.map(|(at, key, len, _)| (at, key, len, 127)).to_vec(),
        };
        let mut seen = 0;
        for i in 0..layout.len() {
            let to = setting(kind, &layout.id(i));
            if !modulation::per_voice(&to) || (i % 3 != 1 && cfg!(debug_assertions)) {
                continue;
            }
            let param = layout.param(i);
            // Other settings of the drums are the same for the other pads.
            if kind == I::Drums && i > 3 + 13 * 3 {
                continue;
            }
            let now = param.norm(p.at(i));
            let by = if now > 0.5 { -0.3 } else { 0.3 };
            let mut moved = phrase(&p, &notes)?;
            on(&mut moved, up(), &[(to.clone(), by)])?;
            // The same from a macro, which reaches the whole track at once.
            let mut whole = phrase(&p, &notes)?;
            on(
                &mut whole,
                make(Kind::Macro, &[("Value", 1.)]),
                &[(to.clone(), by)],
            )?;
            let d = apart(&render(&moved)?, &render(&whole)?);
            assert!(d < 3e-4, "{kind:?} {}: {d}", layout.id(i));
            seen += 1;
        }
        assert!(seen > 5, "{kind:?} {seen}");
    }
    Ok(())
}
#[test]
fn voices_play_the_same_from_anywhere_and_in_every_export() -> Result<()> {
    use instruments::Kind as I;
    for kind in [I::Polysynth, I::Sampler, I::Drums] {
        let notes: Vec<_> = match kind {
            I::Drums => (0..8).map(|i| (i * 200, 36 + i as u8, 300, 100)).collect(),
            _ => CHORD.to_vec(),
        };
        let p = patch(kind);
        let id = if kind == I::Drums {
            "pad01.tone"
        } else {
            "filter.cutoff"
        };
        let to = kind.layout().find(id).map(|_| setting(kind, id));
        let mut s = phrase(&p, &notes)?;
        let mut targets = vec![
            (Param::Voice(Place::Tune), 0.1),
            (Param::Voice(Place::Gain), -0.2),
        ];
        targets.extend(to.map(|t| (t, 0.2)));
        on(
            &mut s,
            make(
                Kind::Adsr,
                &[("Attack", 90.), ("Decay", 700.), ("Sustain", 0.1)],
            ),
            &targets,
        )?;
        let mix = render(&s)?;
        let (mut play, mut speaker) = Playback::prepare(&s, 0, false, RATE, 0)?;
        let heard = listen(&play, &mut speaker, usize::MAX);
        play.stop()?;
        let limited: Vec<_> = mix.iter().map(|x| x.clamp(-1., 1.)).collect();
        same(heard.as_flattened(), &limited);
        // Joined in the middle, each voice has the envelope it would have had.
        let start = 30_000;
        let mut g = Graph::new(&s, start, false)?;
        let mut buf = [[0.; 2]; BLOCK];
        let mut out = vec![];
        for _ in 0..40 {
            g.block(&mut buf)?;
            out.extend(buf.iter().flatten());
        }
        let d = apart(&out, &mix[start as usize * 2..][..out.len()]);
        assert!(d < 2e-3, "{kind:?}: {d}");
        // Launched, it is the same clip.
        let mut live = s.clone();
        live.tracks[0].lane.slots = Some(vec![Some(live.tracks[0].lane.clips[0].clone())]);
        live.set_launch_quantum(session::launcher::Quantum::Off);
        let (tx, _rx) = std::sync::mpsc::channel();
        let mut g = Graph::new(&live, 0, false)?;
        g.open_with(Some((None, 0)), &tx);
        let mut out = vec![];
        for _ in 0..150 {
            g.block(&mut buf)?;
            out.extend(buf.iter().flatten());
        }
        let d = apart(&out, &mix[..out.len()]);
        assert!(d < 1e-6, "{kind:?} launched: {d}");
    }
    Ok(())
}
/// Voices with modulators of their own take nothing from the heap that they
/// would not take without them.
#[test]
fn modulated_voices_allocate_no_more_than_others() -> Result<()> {
    use instruments::Kind as I;
    let taken = |s: &Session| -> Result<u64> {
        let mut g = Graph::new(s, 0, true)?;
        let mut out = [[0.; 2]; BLOCK];
        // Lists find their size on the first ways round.
        for _ in 0..1200 {
            g.block(&mut out)?;
        }
        let mut result = Ok(0);
        let count = crate::audio::device_tests::allocations(|| {
            for _ in 0..375 {
                result = g.block(&mut out);
            }
        });
        assert_eq!(result?, BLOCK);
        Ok(count)
    };
    let lively = |s: &Session| -> Result<Session> {
        // Played live like the others, but moved by nothing.
        let mut s = s.clone();
        let mut seq = s.tracks[0].sequence()?;
        let transpose = session::notefx::Kind::Transpose;
        seq.fx.0.push(session::notefx::Device::new(transpose));
        s.resequence(0, seq, Voice::Saw, 0)?;
        Ok(s)
    };
    let envelope = || make(Kind::Adsr, &[]);
    for (mut s, to) in [
        (
            phrase(&patch(I::Polysynth), &CHORD)?,
            setting(I::Polysynth, "filter.cutoff"),
        ),
        (
            older(Instrument::Synth, &CHORD)?,
            Param::Instrument(Tone::SecondSine),
        ),
    ] {
        let plain = taken(&lively(&s)?)?;
        on(&mut s, envelope(), &[(to.clone(), 0.4)])?;
        let count = taken(&s)?;
        assert!(count <= plain, "{to:?}: {count} against {plain}");
    }
    Ok(())
}
#[test]
fn longer_releases_and_lower_samples_ring_to_their_end() -> Result<()> {
    use instruments::Kind as I;
    let p = Patch::new(I::Polysynth).with(&[("amp_env.release", 20.)]);
    let to = setting(I::Polysynth, "amp_env.release");
    let mut s = phrase(&p, &[(0, 60, 240, 127)])?;
    on(&mut s, make(Kind::Velocity, &[]), &[(to, 0.4)])?;
    let out = left(&render(&s)?);
    let gate = 12_000;
    let tail = |from: usize| {
        out[from..from + 2000]
            .iter()
            .fold(0f32, |a, x| a.max(x.abs()))
    };
    // Twenty milliseconds have turned into more than half a second.
    assert!(tail(gate + 12_000) > 1e-3, "{}", tail(gate + 12_000));
    let mut p = patch(I::Sampler);
    p.zones[0].repeat = None;
    let mut s = phrase(&p, &[(0, 69, 1900, 127)])?;
    let short = left(&render(&s)?);
    on(
        &mut s,
        make(Kind::Velocity, &[]),
        &[(Param::Voice(Place::Tune), -0.25)],
    )?;
    let long = left(&render(&s)?);
    let last = |v: &[f32]| v.iter().rposition(|x| x.abs() > 1e-3).unwrap_or(0);
    let (a, b) = (last(&short), last(&long));
    assert!(b as f32 > a as f32 * 1.9, "{a} {b}");
    Ok(())
}

/// Pressure and timbre come from the curves of each note, for each voice in
/// the instruments, and from the last note for everything else.
#[test]
fn curves_of_notes_feed_modulators_of_their_own_voices() -> Result<()> {
    use session::expression::{Curves, Lane as Finger, LIFE};
    let kind = instruments::Kind::Polysynth;
    let press =
        |lane, from: i16, to: i16| Curves::default().with(lane, vec![(0, from), (LIFE, to)]);
    // The kind of modulator, the lane that feeds it, and one that does not.
    for (m, lane, other) in [
        (Kind::Pressure, Finger::Pressure, Finger::Timbre),
        (Kind::Timbre, Finger::Timbre, Finger::Pressure),
    ] {
        let build = |notes: &[(u32, u8, u32, u8)], to: &Param, by: f32| -> Result<Session> {
            let mut s = phrase(&patch(kind), notes)?;
            let seq = s.tracks[0].lane.sequence.as_mut().unwrap();
            for n in &mut seq.notes {
                // Each note its own way, and one of them none at all.
                n.expression.curves = match n.key {
                    48 => press(lane, 0, 1000),
                    55 => press(lane, 800, 100),
                    _ => press(other, 0, 900),
                };
            }
            on(&mut s, make(m, &[]), &[(to.clone(), by)])?;
            Ok(s)
        };
        let level = Param::Voice(Place::Gain);
        let d = separate(kind.name(), |n| build(n, &level, -0.4))?;
        assert!(d < 2e-4, "{m:?}: {d}");
        let alone = |n: usize, by: f32| render(&build(&CHORD[n..n + 1], &level, by)?);
        for n in 0..2 {
            let change = apart(&alone(n, -0.4)?, &alone(n, 0.)?);
            assert!(change > 0.02, "{m:?} of note {n}: {change}");
        }
        // The note without that curve stays as it is.
        assert!(apart(&alone(2, -0.4)?, &alone(2, 0.)?) < 1e-6, "{m:?}");
        // The fader follows whoever was struck last.
        let fader = |by: f32| render(&build(&CHORD[..1], &Param::Volume, by)?);
        let (still, moved) = (fader(0.)?, fader(-0.4)?);
        let ratio = |at: usize| {
            let peak = |x: &[f32]| x[at..at + 2000].iter().fold(0f32, |m, x| m.max(x.abs()));
            peak(&moved) / peak(&still)
        };
        assert!(ratio(4_000) > 0.85 && ratio(50_000) < 0.75, "{m:?}");
    }
    Ok(())
}
/// How fast a key comes up is kept with its note, and reaches the envelope of
/// that note alone.
#[test]
fn speeds_of_releases_reach_the_modulator_for_them() -> Result<()> {
    let kind = instruments::Kind::Polysynth;
    let level = Param::Voice(Place::Gain);
    let build = |notes: &[(u32, u8, u32, u8)], older_: bool, to: &Param| -> Result<Session> {
        let mut s = match older_ {
            true => older(Instrument::Synth, notes)?,
            false => phrase(&patch(kind), notes)?,
        };
        let seq = s.tracks[0].lane.sequence.as_mut().unwrap();
        if let Some(p) = seq.patch.as_mut() {
            let at = kind
                .layout()
                .find("release")
                .or(kind.layout().find("amp.release"));
            if let Some(at) = at {
                p.put(at, 400.);
            }
        }
        for n in &mut seq.notes {
            n.expression.lift = match n.key {
                48 => Some(127),
                55 => Some(10),
                _ => None,
            };
        }
        let m = make(Kind::Lift, &[("Where unknown", 0.)]);
        on(&mut s, m, &[(to.clone(), 0.5)])?;
        Ok(s)
    };
    let d = separate("speeds", |n| build(n, false, &level))?;
    assert!(d < 2e-4, "{d}");
    // The fader of the track goes by the last key that came up.
    let gains: Vec<f32> = (0..3)
        .map(|n| {
            let s = build(&CHORD[n..n + 1], true, &Param::Volume)?;
            let mut g = Graph::new(&s, 0, false)?;
            let mut out = [[0.; 2]; BLOCK];
            // Past the end of each.
            let end = (CHORD[n].0 + CHORD[n].2) as usize * 50 + 2_000;
            for _ in 0..end / BLOCK {
                g.block(&mut out)?;
            }
            let mut found = vec![];
            for m in g.sources.iter_mut().filter_map(|s| s.modulation.as_mut()) {
                found.push(m.heard(0));
            }
            Ok(found[0])
        })
        .collect::<Result<_>>()?;
    for (gain, want) in gains.iter().zip([1., 10. / 127., 0.]) {
        assert!((gain - want).abs() < 1e-3, "{gains:?}");
    }
    // A note without a speed is written as it always was.
    let note = build(&CHORD[2..], false, &level)?.tracks[0]
        .lane
        .sequence
        .clone();
    let text = serde_json::to_string(&note)?;
    assert!(!text.contains("lift"), "{text}");
    Ok(())
}

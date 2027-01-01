// SPDX-License-Identifier: GPL-3.0-or-later
//! What the modes that came later promise, measured on made signals. The
//! limits here are the stated ones. They say how exact the arithmetic is, not
//! how it sounds: nobody has listened to it.
use super::*;
use crate::audio::exact::Exact;
use crate::session::{
    elastic::{Edit, Warp, HANDS},
    tempo::{Meter, Point as Place},
};

#[path = "curved_tests.rs"]
mod curved;

const NEW: [Mode; 5] = [Mode::Mix, Mode::Voice, Mode::Light, Mode::Cycle, Mode::Hits];
/// Half speed, 80, 125 and 200 percent, as lengths of four seconds.
const LENGTHS: [u64; 4] = [384_000, 240_000, 153_600, 96_000];
const SHIFTS: [i32; 4] = [-1200, -300, 300, 1200];
const FRAMES: u64 = 192_000;
/// Without optimization there is only time for a few cases.
const SLOW: bool = cfg!(debug_assertions);

fn session(wave: impl Fn(u64) -> f32) -> Result<Session> {
    // The right side is half as loud throughout.
    sides(|i| {
        let x = wave(i);
        [x, x * 0.5]
    })
}
fn sides(wave: impl Fn(u64) -> [f32; 2]) -> Result<Session> {
    let mut s = Session::default();
    s.tracks.push(create("Signal".into(), |w| {
        for i in 0..FRAMES {
            for x in wave(i) {
                w.write_sample(x)?;
            }
        }
        Ok(())
    })?);
    Ok(s)
}
fn tone(hz: f64) -> impl Fn(u64) -> f32 {
    move |i| ((i as f64 * hz * TAU / RATE as f64).xsin() * 0.5) as f32
}
fn both(s: &Session) -> Result<Vec<f32>> {
    let c = &s.tracks[0].lane.clips[0];
    s.tracks[0].media.samples(c.offset, c.len)
}
fn heard(s: &Session) -> Result<Vec<f32>> {
    Ok(both(s)?.chunks_exact(2).map(|f| f[0]).collect())
}
/// A clip whose sound is written beforehand, and the edits that made it.
fn written(s: &Session, mode: Mode, edits: &[Edit]) -> Result<(Session, Vec<Edit>)> {
    let mut s = s.clone();
    let all: Vec<_> = std::iter::once(Edit::Mode(mode))
        .chain(edits.iter().cloned())
        .collect();
    let done = s.warped(0, 0, &all, &Progress::default())?;
    s.adopt(done)?;
    Ok((s, all))
}
fn made(s: &Session, mode: Mode, edits: &[Edit]) -> Result<Session> {
    let mut live = s.clone();
    let (s, all) = written(s, mode, edits)?;
    // So whatever is measured here holds for the sound made in play as well.
    if mode != Mode::Mix {
        let _hold = Hold::new();
        live.adopt(live.warped(0, 0, &all, &Progress::later())?)?;
        let end = live.tracks[0].lane.clips[0].len;
        let played = live::tests::heard(&live, (0, end), &[256], &Haste::default())?;
        assert!(played == both(&s)?, "{mode:?} plays as it is written");
    }
    Ok(s)
}
/// Every speed, then every shift.
fn cases() -> Vec<(u64, i32)> {
    let mut all: Vec<_> = LENGTHS.iter().map(|l| (*l, 0)).collect();
    all.extend(SHIFTS.iter().map(|c| (FRAMES, *c)));
    if SLOW {
        all = vec![all[1], all[3], all[6]];
    }
    all
}
fn settings(len: u64, cents: i32) -> Vec<Edit> {
    vec![Edit::Length(len), Edit::Pitch(cents)]
}
fn amplitude(x: &[f32], hz: f64) -> f64 {
    let (mut c, mut s, mut sum) = (0., 0., 0.);
    for (i, v) in x.iter().enumerate() {
        let w = 0.5 - 0.5 * (TAU * i as f64 / x.len() as f64).xcos();
        let (q, p) = (TAU * hz * i as f64 / RATE as f64).xsin_cos();
        c += w * *v as f64 * p;
        s += w * *v as f64 * q;
        sum += w;
    }
    2. * (c * c + s * s).sqrt() / sum
}
/// Cents between the strongest frequency near one and that one.
fn off(x: &[f32], want: f64) -> f64 {
    let (mut at, mut step) = (want, want * 0.02);
    while step > want * 1e-6 {
        let near = [at - step, at, at + step];
        let best = near.map(|hz| amplitude(x, hz));
        if best[1] >= best[0] && best[1] >= best[2] {
            step *= 0.4;
        } else {
            at = near[if best[0] > best[2] { 0 } else { 2 }];
        }
    }
    1200. * (at / want).xlog2()
}
fn level(x: &[f32]) -> f64 {
    (x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len() as f64).sqrt()
}
fn db(x: f64) -> f64 {
    20. * x.max(1e-12).xlog10()
}
fn steepest(x: &[f32]) -> f32 {
    x.windows(2).fold(0f32, |m, w| m.max((w[1] - w[0]).abs()))
}
fn noise(i: u64) -> f32 {
    let mut x = (i + 99).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    x = (x ^ x >> 31).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    (x >> 40) as f32 / (1 << 23) as f32 - 1.
}
const HITS: [u64; 6] = [12_345, 40_000, 61_111, 90_500, 130_000, 151_500];
/// Clicks that ring for a moment, alone.
fn clicks(i: u64) -> f32 {
    let last = HITS.iter().rev().find(|h| **h <= i);
    last.map_or(0., |h| {
        let t = (i - h) as f32;
        0.9 * (-t / 60.).xexp() * (t * 0.35).xcos()
    })
}
/// A sung vowel: pulses at `f0`, a function of seconds, through resonances.
fn vowel(f0: impl Fn(f64) -> f64, peaks: &[f64]) -> Vec<f32> {
    let mut phase = 0f64;
    let pulses: Vec<f64> = (0..FRAMES)
        .map(|i| {
            phase += f0(i as f64 / RATE as f64) / RATE as f64;
            let on = phase >= 1.;
            phase -= f64::from(on);
            f64::from(on)
        })
        .collect();
    let mut out = vec![0f64; pulses.len()];
    for hz in peaks {
        let r = (-PI * 90. / RATE as f64).xexp();
        let (a, b) = (2. * r * (TAU * hz / RATE as f64).xcos(), -r * r);
        let (mut p, mut q) = (0., 0.);
        for (x, y) in pulses.iter().zip(&mut out) {
            let v = x + a * p + b * q;
            (q, p) = (p, v);
            *y += v * 0.02;
        }
    }
    out.iter().map(|v| *v as f32).collect()
}
/// Centre of the energy of the partials of `f0` between two frequencies.
fn resonance(x: &[f32], f0: f64, (from, to): (f64, f64)) -> f64 {
    let (mut sum, mut total) = (0., 0.);
    for k in 1..=(to / f0) as usize {
        let hz = f0 * k as f64;
        if hz >= from {
            let e = amplitude(x, hz).powi(2);
            sum += e * hz;
            total += e;
        }
    }
    sum / total
}

#[test]
fn lengths_are_exact_and_attacks_land_within_a_frame() -> Result<()> {
    let source = session(clicks)?;
    for mode in NEW {
        for (len, cents) in cases() {
            let s = made(&source, mode, &settings(len, cents))?;
            let x = heard(&s)?;
            assert_eq!(x.len() as u64, len, "{mode:?} {len} {cents}");
            for h in HITS {
                let want = (h as f64 * len as f64 / FRAMES as f64).round() as usize;
                let near = &x[want - 2400..want + 1200];
                let at = near
                    .iter()
                    .position(|v| v.abs() > 0.45)
                    .map(|i| i as i64 - 2400);
                let at =
                    at.with_context(|| format!("{mode:?} {len} {cents}: no attack at {want}"))?;
                assert!(at.abs() <= 1, "{mode:?} {len} {cents}: {at} frames off");
                // Nothing of it is heard before.
                let before = db(level(&near[..2352]) / level(&near[2352..2880]));
                assert!(before < -40., "{mode:?} {len} {cents}: {before} dB before");
            }
        }
    }
    Ok(())
}

#[test]
fn a_sine_keeps_its_pitch_and_level() -> Result<()> {
    let own = 0.5 / 2f64.sqrt();
    for hz in if SLOW {
        &[440.][..]
    } else {
        &[110., 440., 1234.5, 3400.][..]
    } {
        let source = session(tone(*hz))?;
        for mode in [Mode::Mix, Mode::Light, Mode::Voice] {
            // One voice has no resonances of its own if it is a sine. They
            // have to go with the pitch.
            if mode == Mode::Voice && *hz > 1900. {
                continue;
            }
            for (len, cents) in cases() {
                let mut edits = settings(len, cents);
                if mode == Mode::Voice {
                    edits.push(Edit::Formant(cents));
                }
                let x = heard(&made(&source, mode, &edits)?)?;
                let want = hz * 2f64.xpowf(cents as f64 / 1200.);
                for part in x[9600..x.len() - 9600].chunks_exact(9600) {
                    let ripple = db(level(part) / own);
                    let say = format!("{mode:?} {hz} Hz {len} {cents}");
                    assert!(ripple.abs() < 0.25, "{say}: {ripple} dB");
                    // Within a second and a half of its end a cell may turn by
                    // half a cycle to meet the next.
                    let room = 1.5 + 1200. * (1. + 0.45 / hz * (want / hz).max(1.)).xlog2();
                    let cents = off(part, want);
                    assert!(cents.abs() < room, "{say}: {cents} cents");
                }
            }
        }
    }
    Ok(())
}

#[test]
fn a_held_chord_goes_on_under_hits() -> Result<()> {
    let notes = [164.81, 220., 277.18, 659.3, 1318.5];
    let hit = |i: u64| {
        let t = (i % 12_000) as f32;
        if i < 12_000 {
            return 0.;
        }
        noise(i) * 0.4 * (-t / 400.).xexp()
    };
    let source = session(|i| notes.iter().map(|n| tone(*n)(i) * 0.25).sum::<f32>() + hit(i))?;
    let worst = |mode: Mode, len: u64| -> Result<f64> {
        let x = heard(&made(&source, mode, &[Edit::Length(len)])?)?;
        let mut worst = 0f64;
        for part in x[9600..x.len() - 9600].chunks_exact(9600) {
            for n in notes {
                worst = worst.max(db(amplitude(part, n) / 0.125).abs());
            }
        }
        Ok(worst)
    };
    for len in if SLOW { &LENGTHS[1..2] } else { &LENGTHS[..] } {
        let mix = worst(Mode::Mix, *len)?;
        assert!(mix < 1.5, "{len}: {mix} dB");
    }
    // The all-round mode begins every note anew with each hit.
    let (all_round, mix) = (worst(Mode::Stretch, 96_000)?, worst(Mode::Mix, 96_000)?);
    assert!(mix * 3. < all_round, "{mix} dB and {all_round} dB");
    Ok(())
}

/// A kick that sweeps down through the note of the bass must not cancel what is
/// left of that note before it.
#[test]
fn a_bass_goes_on_until_the_kick() -> Result<()> {
    const BEAT: u64 = 12_000;
    let kick = |i: u64| {
        let t = (i % BEAT) as f32 / RATE as f32;
        let sweep = 70. * t + 1.5 * (1. - (-40. * t).xexp());
        let body = (std::f32::consts::TAU * sweep).xsin() * 0.3 * (-14. * t).xexp();
        let on = if i < BEAT { 0. } else { (t * 4000.).min(1.) };
        (body + noise(i) * 0.25 * (-60. * t).xexp()) * on
    };
    for hz in [82.4, 98., 110.] {
        let source = session(|i| tone(hz)(i) * 0.25 + kick(i))?;
        for len in if SLOW { &LENGTHS[1..2] } else { &LENGTHS[..] } {
            let x = heard(&made(&source, Mode::Mix, &[Edit::Length(*len)])?)?;
            // Two rounds of the note, moved up to where the kick begins.
            let round = (2. * RATE as f64 / hz) as usize;
            for beat in 2..15 {
                let hit = (beat * BEAT * len / 192_000) as usize;
                for back in (0..1_440).step_by(240) {
                    let part = &x[hit - back - round..hit - back];
                    let left = db(amplitude(part, hz) / 0.125);
                    assert!(left > -4., "{hz} Hz, {len}, {beat}: {left} dB");
                }
            }
        }
    }
    Ok(())
}

#[test]
fn a_voice_keeps_its_resonances_or_moves_them_as_set() -> Result<()> {
    let source = vowel(|_| 110., &[700., 1900.]);
    let source = session(|i| source[i as usize])?;
    let bands = [(350., 1300.), (1400., 3000.)];
    let plain = heard(&source)?;
    let own = bands.map(|b| resonance(&plain[8000..184_000], 110., b));
    for (cents, formant) in [
        (300, 0),
        (-300, 0),
        (1200, 0),
        (-1200, 0),
        (0, 400),
        (400, -400),
    ] {
        for mode in [Mode::Voice, Mode::Mix] {
            if SLOW && (mode == Mode::Mix || cents == 300) {
                continue;
            }
            let mut edits = vec![Edit::Pitch(cents), Edit::Formant(formant)];
            if mode == Mode::Mix {
                // Here they move along with the pitch, unless held.
                edits.push(Edit::Formants(true));
            }
            let x = heard(&made(&source, mode, &edits)?)?;
            let body = &x[8000..x.len() - 8000];
            let f0 = 110. * 2f64.xpowf(cents as f64 / 1200.);
            let say = format!("{mode:?} {cents} {formant}");
            assert!(off(body, f0).abs() < 4., "{say}: {}", off(body, f0));
            let moved = 2f64.xpowf(formant as f64 / 1200.);
            for (b, own) in bands.iter().zip(own) {
                let got = resonance(body, f0, *b) / (own * moved);
                assert!((got - 1.).abs() < 0.08, "{say}: {got} of what it should be");
            }
        }
    }
    Ok(())
}

#[test]
fn a_wavering_sawtooth_is_repeated_by_whole_periods() -> Result<()> {
    // Five and a half times a second, half a semitone either way.
    let hz = |t: f64| 180. * 2f64.xpowf(0.5 / 12. * (TAU * 5.5 * t).xsin());
    let mut phase = 0f64;
    let wave: Vec<f32> = (0..FRAMES)
        .map(|i| {
            phase = (phase + hz(i as f64 / RATE as f64) / RATE as f64).fract();
            (0.4 - 0.8 * phase) as f32
        })
        .collect();
    let source = session(|i| wave[i as usize])?;
    let jumps = |x: &[f32]| -> Vec<usize> {
        let mut all: Vec<usize> = vec![];
        for i in 2..x.len() {
            // Played at another pitch a jump takes more than one frame.
            if x[i] - x[i - 2] > 0.4 && all.last().is_none_or(|l| i > l + 8) {
                all.push(i);
            }
        }
        all
    };
    for (len, cents) in cases() {
        let x = heard(&made(&source, Mode::Voice, &settings(len, cents))?)?;
        let all = jumps(&x[4800..x.len() - 4800]);
        // One jump in every period, and every period as long as the pitch at
        // that time asks for: within one part in forty.
        let ratio = 2f64.xpowf(cents as f64 / 1200.);
        for w in all.windows(2) {
            let at = (4800 + w[0]) as f64 * FRAMES as f64 / len as f64 / RATE as f64;
            let want = RATE as f64 / hz(at) / ratio;
            let got = (w[1] - w[0]) as f64 / want;
            assert!((got - 1.).abs() < 0.025, "{len} {cents} at {at}: {got}");
        }
        let want = (len - 9600) as f64 / RATE as f64 * 180. * ratio;
        assert!((all.len() as f64 / want - 1.).abs() < 0.02, "{len} {cents}");
    }
    Ok(())
}

#[test]
fn a_cycle_hums_at_its_length_and_sings_at_its_note() -> Result<()> {
    // At a quarter of the speed every cycle begins a quarter of its length
    // further into the source. So a held tone splits into lines as far apart as
    // the pitch of the cycle, around the one it would have at that speed.
    let source = session(tone(400.))?;
    let cycle = |s: &Session, edits: &[Edit]| -> Result<Vec<f32>> {
        let mut all = vec![Edit::Length(4 * FRAMES)];
        all.extend_from_slice(edits);
        Ok(heard(&made(s, Mode::Cycle, &all)?)?[20_000..116_000].to_vec())
    };
    let lines = |x: &[f32], apart: f64, from: f64| -> f64 {
        let all = (-60..=60).map(|n| (from + apart * n as f64).abs());
        let sum: f64 = all.map(|hz| amplitude(x, hz).powi(2) / 2.).sum();
        sum / level(x).powi(2)
    };
    let twenty = cycle(&source, &[Edit::Knob(Knob::Length(230))])?;
    let hz = 1000. / 23.;
    let (own, other) = (lines(&twenty, hz, 100.), lines(&twenty, hz * 1.1, 100.));
    assert!(own > 0.95 && other < 0.5, "{own} {other}");
    // The A below middle C, 220 Hz.
    let a = cycle(&source, &[Edit::Knob(Knob::Note(Some(57)))])?;
    let (own, other) = (lines(&a, 220., 100.), lines(&a, 207.65, 100.));
    assert!(own > 0.95 && other < 0.5, "{own} {other}");
    // What happens once in the source comes again after a cycle, less what the
    // source moved on in it.
    let repeats = |x: &[f32], lag: usize| {
        let (a, b) = (&x[..x.len() - lag], &x[lag..]);
        similarity(a, b) as f64 / similarity(a, a) as f64
    };
    let source = session(|i| noise(i) * 0.3)?;
    let plain = cycle(&source, &[Edit::Knob(Knob::Length(200))])?;
    assert!(repeats(&plain, 720) > 0.5, "{}", repeats(&plain, 720));
    // An octave up, a cycle that follows is half as long, others stay.
    let up = |follow: bool| {
        cycle(
            &source,
            &[
                Edit::Knob(Knob::Length(200)),
                Edit::Knob(Knob::Follow(follow)),
                Edit::Pitch(1200),
            ],
        )
    };
    let (stays, follows) = (up(false)?, up(true)?);
    let (own, other) = (repeats(&stays, 840), repeats(&stays, 420));
    assert!(own > 0.5 && other.abs() < 0.15, "{own} {other}");
    assert!(repeats(&follows, 420) > 0.5, "{}", repeats(&follows, 420));
    // More of a blend makes it another sound, equally loud.
    let edits = [Edit::Knob(Knob::Length(200)), Edit::Knob(Knob::Blend(100))];
    let soft = cycle(&source, &edits)?;
    let louder = db(level(&soft) / level(&plain));
    assert!(soft != plain && louder.abs() < 1., "{louder} dB");
    // At the speed of the source nothing repeats: it is the source.
    let s = made(&source, Mode::Cycle, &[Edit::Length(FRAMES)])?;
    assert_eq!(heard(&s)?, heard(&source)?);
    Ok(())
}

#[test]
fn slices_keep_what_they_are_told_and_end_as_asked() -> Result<()> {
    let wave = |i: u64| clicks(i) * 0.5 + tone(200.)(i) * 0.3;
    let source = session(wave)?;
    let plain = heard(&source)?;
    let (from, to) = (90_500usize, 130_000usize);
    for keep in [50u8, 100] {
        for after in After::ALL {
            let edits = [
                Edit::Length(2 * FRAMES),
                Edit::Fade(10),
                Edit::Knob(Knob::After(after)),
                Edit::Knob(Knob::Keep(keep)),
            ];
            let x = heard(&made(&source, Mode::Hits, &edits)?)?;
            let kept = (to - from) * keep as usize / 100;
            let slice = &x[from * 2..to * 2];
            let say = format!("{after:?} {keep}");
            // What is kept is the source, but for the last blend.
            let same = slice
                .iter()
                .zip(&plain[from..])
                .position(|(a, b)| (a - b).abs() > 1e-6);
            let same = same.context("Nothing but the source")?;
            assert!(same + 1200 >= kept, "{say}: {same} of {kept}");
            let tail = level(&slice[kept + 2400..slice.len() - 2400]);
            let own = level(&plain[from + 2400..from + kept]);
            match after {
                After::Fade => assert_eq!(tail, 0., "{say}"),
                _ => assert!(db(tail / own).abs() < 1.5, "{say}: {tail} {own}"),
            }
            let step = steepest(&slice[2400..slice.len() - 100]);
            assert!(
                step < steepest(&plain[from + 2400..to]) * 1.6,
                "{say}: {step}"
            );
        }
    }
    // At the speed of the source it leaves its gaps too, and all of it is the
    // source again.
    let gates = |keep| {
        [
            Edit::Mode(Mode::Hits),
            Edit::Knob(Knob::Keep(keep)),
            Edit::Fade(5),
        ]
    };
    let half = made(&source, Mode::Hits, &gates(50))?;
    let x = heard(&half)?;
    let middle = (from + to) / 2;
    let mut same = x[from..middle].iter().zip(&plain[from..]);
    assert!(same.all(|(a, b)| (a - b).abs() < 1e-6));
    let gap = x[middle + 300..to - 100].iter().position(|x| *x != 0.);
    assert_eq!(gap, None, "of {}", to - middle);
    let again = made(&half, Mode::Hits, &gates(100))?;
    assert_eq!(again.tracks[0].lane.clips[0].offset, 0);
    // The least it can keep.
    assert!(made(&source, Mode::Hits, &[Edit::Knob(Knob::Keep(4))]).is_err());
    // A lower sensitivity finds fewer slices to do that with.
    let count = |sense: u8| -> Result<usize> {
        let edits = [Edit::Sense(sense), Edit::Length(2 * FRAMES)];
        let s = made(&source, Mode::Hits, &edits)?;
        let w = s.warp_of(&s.tracks[0].lane.clips[0])?;
        let heard =
            crate::session::onsets::analyze(&s.tracks[0].media, w.region(), &Progress::default())?;
        Ok(heard.onsets(w.style().sense).len())
    };
    assert!(count(0)? <= count(100)?);
    Ok(())
}

#[test]
fn the_image_stays_where_it_was() -> Result<()> {
    // One note on either side, one in the middle, one turned around on the
    // right, and hits half to the left.
    let source = sides(|i| {
        let middle = tone(330.)(i) * 0.3;
        let turned = tone(1500.)(i) * 0.2;
        let hit = clicks(i) * 0.3;
        [
            tone(220.)(i) * 0.4 + middle + turned + hit,
            tone(587.)(i) * 0.4 + middle - turned + hit * 0.5,
        ]
    })?;
    for mode in NEW {
        for (len, cents) in cases() {
            let mut edits = settings(len, cents);
            if mode == Mode::Voice {
                edits.push(Edit::Formant(cents));
            }
            let x = both(&made(&source, mode, &edits)?)?;
            let up = 2f64.xpowf(cents as f64 / 1200.);
            // Between two hits, late enough for all of them.
            let at = (100_000 * len / FRAMES) as usize;
            let part = &x[at * 2..(at + 9600) * 2];
            let side = |c: usize| -> Vec<f32> { part.iter().skip(c).step_by(2).copied().collect() };
            let (l, r) = (side(0), side(1));
            let say = format!("{mode:?} {len} {cents}");
            let share = |hz: f64| db(amplitude(&l, hz * up) / amplitude(&r, hz * up));
            if matches!(mode, Mode::Mix) {
                assert!(
                    share(220.) > 45. && share(587.) < -45.,
                    "{say}: a side leaks"
                );
                assert!(share(330.).abs() < 0.1, "{say}: {}", share(330.));
                // Turned around it still cancels.
                let sum: Vec<f32> = l.iter().zip(&r).map(|(a, b)| a + b).collect();
                let rest = db(amplitude(&sum, 1500. * up) / amplitude(&l, 1500. * up));
                assert!(rest < -45., "{say}: {rest} dB");
            }
        }
    }
    // The other modes treat both sides as one, whatever is on them.
    let source = session(|i| tone(220.)(i) + clicks(i) * 0.3)?;
    for mode in NEW {
        for (len, cents) in cases() {
            let x = both(&made(&source, mode, &settings(len, cents))?)?;
            let apart = x.chunks_exact(2).map(|f| (f[0] * 0.5 - f[1]).abs());
            let worst = apart.fold(0f32, f32::max);
            assert!(worst < 1e-4, "{mode:?} {len} {cents}: {worst}");
        }
    }
    Ok(())
}

#[test]
fn nothing_clicks_and_silence_stays_silent() -> Result<()> {
    let chord = |i: u64| tone(220.)(i) * 0.4 + tone(331.)(i) * 0.3 + tone(523.)(i) * 0.2;
    let source = session(chord)?;
    let own = steepest(&heard(&source)?);
    let nothing = session(|_| 0.)?;
    for mode in NEW {
        for (len, cents) in cases() {
            for back in [false, true] {
                let mut edits = settings(len, cents);
                if back {
                    edits.push(Edit::Reverse);
                }
                let say = format!("{mode:?} {len} {cents} {back}");
                let x = heard(&made(&source, mode, &edits)?)?;
                // Faster playing makes for larger steps.
                let up = 2f32.xpowf(cents as f32 / 1200.).max(1.);
                assert!(
                    steepest(&x) < own * up * 2.2,
                    "{say}: {}",
                    steepest(&x) / own
                );
                let x = both(&made(&nothing, mode, &edits)?)?;
                assert!(x.iter().all(|x| *x == 0.), "{say}");
            }
        }
    }
    Ok(())
}

#[test]
fn backwards_every_attack_ends_where_it_should() -> Result<()> {
    let source = session(clicks)?;
    for mode in NEW {
        for len in [FRAMES, 240_000, 153_600] {
            let edits = [Edit::Length(len), Edit::Reverse];
            let x = heard(&made(&source, mode, &edits)?)?;
            for h in HITS {
                let want = ((FRAMES - h) as f64 * len as f64 / FRAMES as f64).round() as usize;
                let near = &x[want - 1200..want + 1200];
                let last = near.iter().rposition(|v| v.abs() > 0.45);
                let last = last.with_context(|| format!("{mode:?} {len}: no attack at {want}"))?;
                let at = last as i64 - 1199;
                assert!(at.abs() <= 2, "{mode:?} {len}: {at} frames off");
            }
        }
        let s = made(&source, mode, &[Edit::Reverse])?;
        let (x, plain) = (heard(&s)?, heard(&source)?);
        let apart = x.iter().zip(plain.iter().rev()).map(|(a, b)| (a - b).abs());
        assert!(apart.fold(0f32, f32::max) < 1e-3, "{mode:?}");
    }
    Ok(())
}

#[test]
fn markers_and_a_tempo_ramp_hold_attacks_in_place() -> Result<()> {
    // Eight beats, half a second apart, over a held note.
    let wave = |i: u64| {
        let t = (i % 24_000) as f32;
        0.8 * (-t / 60.).xexp() * (t * 0.35).xcos() + tone(150.)(i) * 0.05
    };
    let source = session(wave)?;
    let attack = |x: &[f32], want: usize| -> Result<i64> {
        let near = &x[want - 600..want + 600];
        let at = near.iter().position(|v| v.abs() > 0.4);
        let at = at.with_context(|| format!("no attack at {want}"))?;
        Ok(at as i64 - 600)
    };
    for mode in [
        &NEW[..],
        &[Mode::Stretch, Mode::Raw, Mode::Slice, Mode::Grain],
    ]
    .concat()
    {
        // By hand: every second beat somewhere else.
        let mut edits: Vec<Edit> = (1..8).map(|k| Edit::Add(k * 24_000)).collect();
        let places: Vec<u64> = (1..8).map(|k| k * 24_000 + (k % 3) * 1_777).collect();
        edits.extend(places.iter().enumerate().map(|(i, p)| Edit::Move(i, *p)));
        let x = heard(&made(&source, mode, &edits)?)?;
        for p in &places {
            let at = attack(&x, *p as usize).with_context(|| format!("{mode:?}"))?;
            assert!(at.abs() <= 1, "{mode:?} at {p}: {at} frames off");
        }
        // Along a ramp from 100 to 160 BPM. The first modes do not hold an
        // attack there that is near to where they follow the ramp, but for Raw,
        // which has no attacks. They have to stay as they are.
        if matches!(mode, Mode::Stretch | Mode::Slice | Mode::Grain) {
            continue;
        }
        let mut s = source.clone();
        s.set_tempo_map(
            &[
                Place {
                    at: 0,
                    bpm: 100.into(),
                    ramp: true,
                },
                Place {
                    at: crate::session::tempo::parts(8.),
                    bpm: 160.into(),
                    ramp: false,
                },
            ],
            &[Meter {
                at: 0,
                over: 4,
                under: 4,
            }],
        )?;
        let s = made(&s, mode, &[Edit::Fit(8.)])?;
        let x = heard(&s)?;
        let map = s.sections();
        for k in 1..8 {
            let want = crate::session::tempo::frame(&map, k as f64) as usize;
            let at = attack(&x, want).with_context(|| format!("{mode:?} ramp"))?;
            // Anchors along a ramp follow it to half a millisecond.
            assert!(at.abs() <= 25, "{mode:?} beat {k}: {at} frames off");
        }
    }
    Ok(())
}

#[test]
fn any_number_of_threads_and_any_order_of_edits_makes_the_same_audio() -> Result<()> {
    let voice = vowel(|t| 140. + 8. * (t * 30.).xsin(), &[600., 1700.]);
    let source = session(|i| clicks(i) * 0.4 + voice[i as usize] + noise(i) * 0.01)?;
    for mode in NEW {
        let edits = [
            Edit::Length(300_000),
            Edit::Pitch(250),
            Edit::Bend(vec![(50_000, 0), (100_000, 300), (150_000, -200)]),
        ];
        let one = both(&made(&source, mode, &edits)?)?;
        for threads in [1, 2, 3, 4, 8] {
            HANDS.set(threads);
            let other = made(&source, mode, &edits);
            HANDS.set(0);
            assert!(both(&other?)? == one, "{mode:?} on {threads} threads");
        }
        // One edit after another, which uses again what has not changed.
        let mut s = made(&source, mode, &[Edit::Add(90_500), Edit::Move(0, 99_000)])?;
        let far = s.warped(0, 0, &[Edit::Move(0, 97_000)], &Progress::default())?;
        let whole = s.tracks[0].lane.clips[0].len;
        assert!(far.rendered <= whole);
        s.adopt(far)?;
        let straight = made(&source, mode, &[Edit::Add(90_500), Edit::Move(0, 97_000)])?;
        assert!(both(&s)? == both(&straight)?, "{mode:?}");
    }
    Ok(())
}

#[test]
fn new_settings_are_saved_and_older_versions_are_told() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let source = session(clicks)?;
    let mark = |s: &Session, name: &str| -> Result<(String, Session)> {
        let path = dir.path().join(name);
        s.save(&path, false)?;
        let bytes = std::fs::read(&path)?;
        Ok((
            String::from_utf8_lossy(&bytes[..8]).into(),
            Session::open(&path)?,
        ))
    };
    for (i, mode) in [Mode::Stretch, Mode::Raw, Mode::Slice, Mode::Grain]
        .into_iter()
        .enumerate()
    {
        let s = made(&source, mode, &[Edit::Length(200_000)])?;
        let (own, again) = mark(&s, &format!("old {i}.tcs"))?;
        assert_eq!(own, "TCSTUD01", "{mode:?}");
        assert_eq!(again.tracks[0].lane, s.tracks[0].lane);
        // Not a word about what it does not use.
        let text = serde_json::to_string(&s.tracks[0].lane.clips[0])?;
        assert!(
            !text.contains("cycle") && !text.contains("cutting"),
            "{text}"
        );
    }
    for (i, mode) in NEW.into_iter().enumerate() {
        let edits = [
            Edit::Length(200_000),
            Edit::Knob(Knob::Length(333)),
            Edit::Knob(Knob::Note(Some(40))),
            Edit::Knob(Knob::Blend(60)),
            Edit::Knob(Knob::Follow(true)),
            Edit::Knob(Knob::After(After::Hold)),
            Edit::Knob(Knob::Keep(45)),
        ];
        let s = made(&source, mode, &edits)?;
        let (own, again) = mark(&s, &format!("new {i}.tcs"))?;
        assert_eq!(own, "TCSTUD05", "{mode:?}");
        assert_eq!(again.tracks[0].lane, s.tracks[0].lane);
        assert!(both(&again)? == both(&s)?);
        // It goes on from there without a difference.
        let next = [Edit::Length(210_000)];
        let (a, b) = (made(&s, mode, &next)?, made(&again, mode, &next)?);
        assert!(both(&a)? == both(&b)?);
    }
    // The project's own mode is one more thing to tell.
    let mut s = source.clone();
    s.stretching = Some(Mode::Raw);
    let (own, again) = mark(&s, "raw.tcs")?;
    assert_eq!(
        (own.as_str(), again.stretching),
        ("TCSTUD05", Some(Mode::Raw))
    );
    Ok(())
}

#[test]
fn clips_begin_in_the_mode_of_their_project() -> Result<()> {
    let mut s = session(clicks)?;
    let clip = |s: &Session| s.tracks[0].lane.clips[0].clone();
    assert_eq!(s.warp_of(&clip(&s))?.style().mode, Mode::Stretch);
    s.stretching = Some(Mode::Light);
    assert_eq!(s.warp_of(&clip(&s))?.style().mode, Mode::Light);
    let before = clip(&s);
    s.elastic(0, 0, Edit::Length(200_000))?;
    assert_eq!(Warp::of(&clip(&s))?.style().mode, Mode::Light);
    // Clips that are stretched already keep what they have.
    s.stretching = None;
    assert_eq!(s.warp_of(&clip(&s))?.style().mode, Mode::Light);
    s.elastic(0, 0, Edit::Reset)?;
    assert_eq!(clip(&s), before);
    Ok(())
}

/// The four first modes make what they made before the others came. The marks
/// are the energy of thirds of the audio, which any computer finds alike. That
/// every bit is the same was found by running both versions on one computer.
#[test]
fn the_first_modes_sound_as_they_did() -> Result<()> {
    let voice = vowel(|_| 130., &[600., 1700.]);
    let source = session(|i| clicks(i) * 0.4 + tone(220.)(i) * 0.2 + voice[i as usize] * 0.3)?;
    let mut found = vec![];
    for mode in [Mode::Stretch, Mode::Raw, Mode::Slice, Mode::Grain] {
        let mut edits = vec![
            Edit::Add(50_000),
            Edit::Move(0, 57_000),
            Edit::Length(250_001),
        ];
        if mode != Mode::Raw {
            edits.push(Edit::Pitch(350));
        }
        let x = heard(&made(&source, mode, &edits)?)?;
        for part in x.chunks_exact(83_333) {
            let sum: f64 = part.iter().map(|v| *v as f64).map(|v| v * v).sum();
            found.push((sum * 100.).round() / 100.);
        }
    }
    for (got, own) in found.iter().zip(FIRST) {
        assert!((got / own - 1.).abs() < 1e-4, "{found:?}");
    }
    Ok(())
}
const FIRST: [f64; 12] = [
    471.8, 473.4, 472.99, 477.61, 476.76, 476.66, 282.61, 320.52, 288.66, 472.09, 472.75, 471.14,
];

/// The time that every mode takes for 32 clips. Prints a table for the notes
/// of a release. Only the order of the modes is a promise.
#[test]
#[ignore = "takes a while; prints what each mode costs"]
fn what_thirty_two_clips_cost() -> Result<()> {
    let notes = [110., 164.81, 220., 277.18, 659.3];
    let voice = vowel(|t| 140. + 8. * (t * 30.).xsin(), &[600., 1700.]);
    let source = session(|i| {
        let chord: f32 = notes.iter().map(|n| tone(*n)(i) * 0.15).sum();
        chord + clicks(i) * 0.3 + voice[i as usize] * 0.4
    })?;
    let mut all = vec![];
    HANDS.set(1);
    for mode in Mode::ALL {
        // What is found out once about the audio is not counted.
        let edits = |k: u64| {
            let mut all = vec![Edit::Length(240_000 + k)];
            if mode != Mode::Raw {
                all.push(Edit::Pitch(200));
            }
            all
        };
        written(&source, mode, &edits(99))?;
        let from = std::time::Instant::now();
        for k in 0..32 {
            written(&source, mode, &edits(k))?;
        }
        let took = from.elapsed().as_secs_f64();
        all.push((mode, took));
    }
    HANDS.set(0);
    println!("32 stereo clips of 5 s, on one thread:");
    for (mode, took) in &all {
        println!(
            "{:8} {:7.0} ms, {:5.0} times real time",
            mode.name(),
            took * 1000.,
            160. / took
        );
    }
    let of = |m: Mode| all.iter().find(|a| a.0 == m).map_or(0., |a| a.1);
    if !SLOW {
        assert!(of(Mode::Light) * 4. < of(Mode::Mix));
        assert!(of(Mode::Light) < of(Mode::Stretch));
    }
    Ok(())
}

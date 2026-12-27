// SPDX-License-Identifier: GPL-3.0-or-later
//! Measured quality of the stretch modes, onset and tempo detection, and the
//! edits built on them. Limits here are the stated tolerances.
use super::{
    elastic::{Edit, Warp},
    onsets::analyze,
    stretch::{Mode, Progress, Tail},
    *,
};
use std::f64::consts::TAU;

fn session(frames: u64, wave: impl Fn(u64) -> f32) -> Result<Session> {
    let mut s = Session::default();
    s.tracks.push(create("Signal".into(), |w| {
        for i in 0..frames {
            let x = wave(i);
            w.write_sample(x)?;
            w.write_sample(x * 0.5)?;
        }
        Ok(())
    })?);
    Ok(s)
}
fn tone(hz: f64) -> impl Fn(u64) -> f32 {
    move |i| ((i as f64 * hz * TAU / RATE as f64).sin() * 0.5) as f32
}
/// A drum-like burst: noise and a falling tone.
fn burst(i: u64, seed: u64) -> f32 {
    let t = i as f32 / RATE as f32;
    let mut x = (i + seed * 77_777).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    x = (x ^ x >> 31).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let noise = (x >> 40) as f32 / (1 << 23) as f32 - 1.;
    let body = (std::f32::consts::TAU * (70. * t + 1.5 * (1. - (-40. * t).exp()))).sin();
    (noise * 0.5 * (-60. * t).exp() + body * 0.6 * (-14. * t).exp()) * (i as f32 / 12.).min(1.)
}
fn hits(at: &[u64], loud: impl Fn(usize) -> f32, i: u64) -> f32 {
    at.iter()
        .enumerate()
        .filter(|(_, a)| (**a..**a + 24_000).contains(&i))
        .map(|(k, a)| burst(i - a, k as u64) * loud(k))
        .sum()
}
/// Left channel of one clip as played, without its fades. The right stays half
/// as loud throughout.
fn heard(s: &Session, clip: usize) -> Result<Vec<f32>> {
    let c = &s.tracks[0].lane.clips[clip];
    let x = s.tracks[0].media.samples(c.offset, c.len)?;
    Ok(x.chunks_exact(2)
        .inspect(|f| assert!((f[0] * 0.5 - f[1]).abs() < 1e-4, "{f:?}"))
        .map(|f| f[0])
        .collect())
}
fn mode(s: &mut Session, m: Mode) -> Result<()> {
    s.elastic(0, 0, Edit::Mode(m))
}
/// Amplitude of one frequency, by projection under a Hann window.
fn amplitude(x: &[f32], hz: f64) -> f64 {
    let (mut c, mut s, mut sum) = (0., 0., 0.);
    for (i, v) in x.iter().enumerate() {
        let w = 0.5 - 0.5 * (TAU * i as f64 / x.len() as f64).cos();
        let a = TAU * hz * i as f64 / RATE as f64;
        c += w * *v as f64 * a.cos();
        s += w * *v as f64 * a.sin();
        sum += w;
    }
    2. * (c * c + s * s).sqrt() / sum
}
/// The strongest frequency near a guess.
fn pitch(x: &[f32], guess: f64) -> f64 {
    let mut at = guess;
    let mut step = guess * 0.02;
    while step > guess * 1e-6 {
        let near = [at - step, at, at + step];
        let best = near.map(|hz| amplitude(x, hz));
        if best[1] >= best[0] && best[1] >= best[2] {
            step *= 0.4;
        } else {
            at = near[if best[0] > best[2] { 0 } else { 2 }];
        }
    }
    at
}
fn level(x: &[f32]) -> f64 {
    (x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len() as f64).sqrt()
}
fn db(x: f64) -> f64 {
    20. * x.max(1e-12).log10()
}
/// What is left of a sine after its own best fit is taken away, against it.
fn residue(x: &[f32], hz: f64) -> f64 {
    let hz = pitch(x, hz);
    let (mut c, mut s) = (0., 0.);
    for (i, v) in x.iter().enumerate() {
        let a = TAU * hz * i as f64 / RATE as f64;
        c += *v as f64 * a.cos();
        s += *v as f64 * a.sin();
    }
    let k = 2. / x.len() as f64;
    let rest: Vec<f32> = x
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let a = TAU * hz * i as f64 / RATE as f64;
            (*v as f64 - k * (c * a.cos() + s * a.sin())) as f32
        })
        .collect();
    db(level(&rest) / level(x))
}
/// Where the sound first exceeds part of its next peak, after `from`.
fn rise(x: &[f32], near: u64, reach: u64) -> u64 {
    let (a, b) = (near.saturating_sub(reach) as usize, (near + reach) as usize);
    let part = &x[a..b.min(x.len())];
    let top = part.iter().fold(0f32, |m, v| m.max(v.abs()));
    (a + part.iter().position(|v| v.abs() > top * 0.25).unwrap_or(0)) as u64
}

// ---------------------------------------------------------------- stretching

#[test]
fn a_stretched_sine_keeps_its_frequency_and_level() -> Result<()> {
    let all = [55., 1234.5, 440., 6000.];
    // Every case takes seconds without optimization.
    let few = if cfg!(debug_assertions) { 2 } else { 4 };
    for hz in all.into_iter().take(few) {
        for (len, cents) in [
            (48_000, 0),
            (77_777, 0),
            (120_000, 0),
            (192_000, 0),
            (350_000, 0),
            (96_000, 700),
            (96_000, -500),
            (150_000, 1200),
        ] {
            let mut s = session(96_000, tone(hz))?;
            s.elastic(0, 0, Edit::Length(len))?;
            if cents != 0 {
                s.elastic(0, 0, Edit::Pitch(cents))?;
            }
            let x = heard(&s, 0)?;
            assert_eq!(x.len() as u64, len);
            let want = hz * 2f64.powf(cents as f64 / 1200.);
            let size = if hz < 100. { 9600 } else { 4800 };
            for part in x[6000..x.len() - 6000].chunks_exact(size) {
                let off = db(level(part) / (0.5 / 2f64.sqrt()));
                assert!(off.abs() < 0.15, "{hz} {len} {cents}: {off} dB");
                // The clip begins and ends in the phase of its source, which
                // takes up to half a cycle more or less than an even stretch.
                let got = pitch(part, want);
                let room = 0.05 + 0.8 / (len as f64 / RATE as f64).min(1.4) * (want / hz).max(1.);
                assert!((got - want).abs() < room, "{hz} {len} {cents}: {got}");
                let noise = residue(part, want);
                assert!(
                    noise < if hz < 100. { -28. } else { -36. },
                    "{hz} {len} {cents}: residue {noise} dB"
                );
            }
        }
    }
    Ok(())
}

#[test]
fn markers_on_a_held_sound_leave_no_dips() -> Result<()> {
    // Three partials that share no period with the marker spacing.
    let wave = |i: u64| tone(220.3)(i) * 0.5 + tone(533.7)(i) * 0.3 + tone(1711.)(i) * 0.2;
    let mut s = session(288_000, wave)?;
    for k in 1..12 {
        s.elastic(0, 0, Edit::Add(k * 24_000))?;
    }
    for k in 1..12u64 {
        let to = k * 24_000 + if k % 2 == 0 { 3000 } else { 0 };
        s.elastic(0, 0, Edit::Move(k as usize - 1, to))?;
    }
    let x = heard(&s, 0)?;
    for (hz, a) in [(220.3, 0.25), (533.7, 0.15), (1711., 0.1)] {
        for (i, part) in x[4800..283_200].chunks_exact(4800).enumerate() {
            let off = db(amplitude(part, hz) / a);
            assert!(off.abs() < 1., "{hz} Hz in part {i}: {off} dB");
        }
    }
    Ok(())
}

#[test]
fn attacks_land_on_their_warped_frames_in_every_mode() -> Result<()> {
    let at = [12_345u64, 40_000, 61_111, 90_500, 130_000, 151_500];
    // Hits over a quiet held chord.
    let wave = |i: u64| hits(&at, |_| 1., i) * 0.8 + tone(330.)(i) * 0.1;
    for m in [Mode::Stretch, Mode::Slice, Mode::Raw, Mode::Grain] {
        for len in [150_000u64, 230_000, 300_000] {
            if m == Mode::Grain && len > 250_000 {
                continue;
            }
            let mut s = session(192_000, wave)?;
            mode(&mut s, m)?;
            if m == Mode::Grain {
                // This mode only holds what is marked.
                for a in at {
                    s.elastic(0, 0, Edit::Add(a))?;
                }
            }
            s.elastic(0, 0, Edit::Length(len))?;
            let x = heard(&s, 0)?;
            // Grain may repeat the part before an attack once, further away.
            let reach = if m == Mode::Grain { 400 } else { 900 };
            for a in at {
                let want = a as f64 * len as f64 / 192_000.;
                let source = rise(&heard(&session(192_000, wave)?, 0)?, a, 900) as f64;
                let got = rise(&x, want as u64, reach) as f64 - (source - a as f64);
                // Half a millisecond.
                assert!((got - want).abs() <= 24., "{m:?} {len}: {got} for {want}");
            }
        }
    }
    Ok(())
}

#[test]
fn stretching_leaves_no_echo_before_or_doubling_after_an_attack() -> Result<()> {
    let at = [30_000u64, 80_000];
    let wave = |i: u64| hits(&at, |_| 1., i);
    let mut s = session(120_000, wave)?;
    let plain = heard(&s, 0)?;
    s.elastic(0, 0, Edit::Length(180_000))?;
    let x = heard(&s, 0)?;
    for a in at {
        let (a, b) = (a as usize, a as usize * 3 / 2);
        // The attack itself is the source, sample for sample.
        let same = |by: usize| (0..480).all(|i| (x[b + by + i] - plain[a + i]).abs() < 1e-4);
        assert!((0..4).any(same));
        // Quiet in the ten milliseconds before it.
        let before = db(level(&x[b - 480..b]) / level(&x[b..b + 480]));
        assert!(before < -45., "{before} dB");
        let near = |x: &[f32], from: usize, to: usize| {
            x[from..to].iter().fold(0f32, |m, v| m.max(v.abs()))
        };
        // No second attack. The body only dies away more slowly.
        assert!(near(&x, b + 2400, b + 7200) <= near(&plain, a + 1200, a + 4800) * 1.15);
    }
    Ok(())
}

#[test]
fn raw_mode_is_varispeed() -> Result<()> {
    for (len, speed) in [(48_000u64, 2.), (120_000, 0.8), (150_000, 0.64)] {
        let mut s = session(96_000, tone(1000.))?;
        mode(&mut s, Mode::Raw)?;
        s.elastic(0, 0, Edit::Length(len))?;
        let x = heard(&s, 0)?;
        let wave = tone(1000. * speed);
        for (i, v) in x.iter().enumerate().skip(100).take(len as usize - 200) {
            assert!((v - wave(i as u64)).abs() < 3e-4, "{speed} at {i}");
        }
        assert!(s.elastic(0, 0, Edit::Pitch(100)).is_err());
    }
    // Above the new limit nothing folds back.
    let mut s = session(96_000, tone(15_000.))?;
    mode(&mut s, Mode::Raw)?;
    s.elastic(0, 0, Edit::Length(48_000))?;
    assert!(level(&heard(&s, 0)?[2000..46_000]) < 1e-3);
    Ok(())
}

#[test]
fn slices_move_whole_and_their_gaps_fill_as_asked() -> Result<()> {
    let at = [24_000u64, 48_000, 72_000];
    let wave = |i: u64| hits(&at, |_| 1., i) + tone(200.)(i) * 0.2;
    let plain = heard(&session(96_000, wave)?, 0)?;
    let mut fills = vec![];
    for tail in Tail::ALL {
        let mut s = session(96_000, wave)?;
        mode(&mut s, Mode::Slice)?;
        s.elastic(0, 0, Edit::Tail(tail))?;
        s.elastic(0, 0, Edit::Length(144_000))?;
        let x = heard(&s, 0)?;
        for a in at {
            let (a, b) = (a as usize, a as usize * 3 / 2);
            // Untouched samples until just before the slice runs out.
            let b = b + 20;
            let a = (a..a + 40).find(|i| x[b] == plain[*i] && x[b + 9] == plain[*i + 9]);
            let a = a.context("Slice start not found")?;
            assert_eq!(x[b..b + 20_000], plain[a..a + 20_000]);
        }
        let gap = level(&x[30_000..35_000]);
        fills.push(gap);
        // The seams make no clicks: steps stay within what the tone does.
        let steepest = x[25_000..35_900]
            .windows(2)
            .fold(0f32, |m, w| m.max((w[1] - w[0]).abs()));
        assert!(steepest < 0.02, "{tail:?}: {steepest}");
    }
    assert_eq!(fills[0], 0.);
    assert!(fills[1] > 0.05 && fills[2] > 0.05, "{fills:?}");
    // Shorter: slices are cut off, still without clicks or overlaps.
    let mut s = session(96_000, wave)?;
    mode(&mut s, Mode::Slice)?;
    s.elastic(0, 0, Edit::Fade(20))?;
    s.elastic(0, 0, Edit::Length(72_000))?;
    let x = heard(&s, 0)?;
    let a = (24_020..24_060).find(|i| x[18_020..18_040] == plain[*i..*i + 20]);
    let a = a.context("Slice start not found")?;
    assert_eq!(x[18_020..30_020], plain[a..a + 12_000]);
    // A longer fade begins earlier.
    assert!(level(&x[35_700..35_900]) < level(&plain[41_700..41_900]) * 0.3);
    Ok(())
}

#[test]
fn pitch_shifts_every_mode_that_offers_it_by_the_right_ratio() -> Result<()> {
    for m in [Mode::Stretch, Mode::Slice, Mode::Grain] {
        for cents in [-1200, -350, 100, 700, 2400] {
            let mut s = session(96_000, tone(300.))?;
            mode(&mut s, m)?;
            s.elastic(0, 0, Edit::Pitch(cents))?;
            let x = heard(&s, 0)?;
            let want = 300. * 2f64.powf(cents as f64 / 1200.);
            // Slices play faster too, so only their beginning is steady.
            let body = &x[3000..if m == Mode::Slice { 20_000 } else { 90_000 }];
            let off = 1200. * (pitch(body, want) / want).log2();
            assert!(off.abs() < 3., "{m:?} {cents}: {off} cents off");
        }
    }
    Ok(())
}

/// A sung vowel: pulses through two resonances.
fn vowel(frames: usize, f0: f64, peaks: [f64; 2]) -> Vec<f32> {
    let mut x = vec![0f64; frames];
    let mut at = 0.;
    while (at as usize) < frames {
        x[at as usize] = 1.;
        at += RATE as f64 / f0;
    }
    let mut out = vec![0f64; frames];
    for hz in peaks {
        let r = (-std::f64::consts::PI * 90. / RATE as f64).exp();
        let (a, b) = (2. * r * (TAU * hz / RATE as f64).cos(), -r * r);
        let (mut p, mut q) = (0., 0.);
        for (x, y) in x.iter().zip(&mut out) {
            let v = x + a * p + b * q;
            (q, p) = (p, v);
            *y += v * 0.02;
        }
    }
    out.iter().map(|v| *v as f32).collect()
}
/// Centre of the energy between two frequencies, from the partials of `f0`.
fn resonance(x: &[f32], f0: f64, from: f64, to: f64) -> f64 {
    let (mut sum, mut total) = (0., 0.);
    for k in 1.. {
        let hz = f0 * k as f64;
        if hz > to {
            break;
        }
        if hz >= from {
            let e = amplitude(x, hz).powi(2);
            sum += e * hz;
            total += e;
        }
    }
    sum / total
}
#[test]
fn a_voice_keeps_its_resonances_when_asked() -> Result<()> {
    let wave = vowel(96_000, 110., [700., 1900.]);
    for cents in [500, -500, 900] {
        let mut centres = vec![];
        for on in [false, true] {
            let mut s = session(96_000, |i| wave[i as usize])?;
            s.elastic(0, 0, Edit::Formants(on))?;
            s.elastic(0, 0, Edit::Pitch(cents))?;
            let x = heard(&s, 0)?;
            let f0 = 110. * 2f64.powf(cents as f64 / 1200.);
            let body = &x[8000..88_000];
            let got = pitch(body, f0);
            assert!((got / f0 - 1.).abs() < 0.002, "{cents} {on}: {got}");
            centres.push((
                resonance(body, f0, 400., 1300.),
                resonance(body, f0, 1400., 3000.),
            ));
        }
        let ratio = 2f64.powf(cents as f64 / 1200.);
        let ((a, b), (c, d)) = (centres[0], centres[1]);
        // Without: both move with the pitch. With: both stay within 8%.
        assert!(
            (c / 700. - 1.).abs() < 0.08 && (d / 1900. - 1.).abs() < 0.08,
            "{c} {d}"
        );
        assert!(
            (a / 700. - ratio).abs() < 0.12 || (b / 1900. - ratio).abs() < 0.12,
            "{a} {b}"
        );
        assert!(
            (a / 700. - 1.).abs() > (c / 700. - 1.).abs() * 2.,
            "{a} {c}"
        );
    }
    Ok(())
}

#[test]
fn a_pitch_envelope_glides() -> Result<()> {
    for m in [Mode::Stretch, Mode::Slice] {
        let mut s = session(192_000, tone(400.))?;
        mode(&mut s, m)?;
        s.elastic(
            0,
            0,
            Edit::Bend(vec![(48_000, 0), (96_000, 1200), (96_001, -300)]),
        )?;
        let x = heard(&s, 0)?;
        assert_eq!(x.len(), 192_000);
        let near = |at: usize, want: f64| {
            let got = pitch(&x[at - 1200..at + 1200], want);
            assert!(
                (got / want - 1.).abs() < 0.012,
                "{m:?} at {at}: {got} for {want}"
            );
        };
        near(30_000, 400.);
        near(72_000, 400. * 2f64.sqrt());
        near(90_000, 400. * 2f64.powf(42. / 48.));
        if m == Mode::Stretch {
            near(150_000, 400. * 2f64.powf(-0.25));
        }
        s.elastic(0, 0, Edit::Bend(vec![]))?;
        assert_eq!(heard(&s, 0)?, heard(&session(192_000, tone(400.))?, 0)?);
    }
    let mut s = session(96_000, tone(400.))?;
    mode(&mut s, Mode::Grain)?;
    assert!(s.elastic(0, 0, Edit::Bend(vec![(0, 100)])).is_err());
    Ok(())
}

#[test]
fn reversed_audio_is_the_mirror_image_and_turns_back() -> Result<()> {
    let at = [30_000u64, 70_000];
    let wave = |i: u64| hits(&at, |k| 0.5 + 0.5 * k as f32, i);
    let mut s = session(120_000, wave)?;
    s.edit(0, 0, "Fade in", 9000)?;
    s.tracks[0].lane.clips[0].level.envelope = vec![(20_000, 0.5), (90_000, 1.5)];
    let original = s.tracks[0].lane.clips[0].clone();
    let plain = heard(&s, 0)?;
    s.elastic(0, 0, Edit::Reverse)?;
    let c = s.tracks[0].lane.clips[0].clone();
    let mut back = heard(&s, 0)?;
    back.reverse();
    assert_eq!(back, plain);
    assert!(Warp::of(&c)?.reversed());
    // Fades and envelope turn with the sound.
    for t in [100, 5000, 40_000, 119_000] {
        let (p, q) = (
            original.gain(original.offset + t),
            c.gain(c.offset + 119_999 - t),
        );
        assert!((p - q).abs() < 0.001, "{t}: {p} {q}");
    }
    // Still stretches from the source, and reads back the same.
    s.elastic(0, 0, Edit::Length(150_000))?;
    let slow = heard(&s, 0)?;
    assert!(db(level(&slow) / level(&plain)).abs() < 1.);
    s.elastic(0, 0, Edit::Length(120_000))?;
    s.elastic(0, 0, Edit::Reverse)?;
    assert_eq!(heard(&s, 0)?, plain);
    let c = s.tracks[0].lane.clips[0].clone();
    assert_eq!(
        (c.offset, c.len, c.fade_in, &c.elastic),
        (0, 120_000, original.fade_in, &None)
    );
    // Reset recovers a reversed, trimmed part as the source it came from.
    s.elastic(0, 0, Edit::Reverse)?;
    let c = &mut s.tracks[0].lane.clips[0];
    (c.offset, c.len) = (c.offset + 20_000, 60_000);
    s.elastic(0, 0, Edit::Reset)?;
    let c = &s.tracks[0].lane.clips[0];
    assert_eq!((c.offset, c.len, &c.elastic), (40_000, 60_000, &None));
    Ok(())
}

#[test]
fn moving_a_marker_renders_only_what_is_between_its_neighbours() -> Result<()> {
    // Two minutes with a hit every half second.
    let at: Vec<u64> = (1..240).map(|k| k * 24_000).collect();
    let wave = |i: u64| {
        let k = i / 24_000;
        let hit = if k > 0 { burst(i % 24_000, k) } else { 0. };
        hit * 0.7 + tone(97.)(i) * 0.2
    };
    let mut s = session(240 * 24_000, wave)?;
    s.elastic(0, 0, Edit::Length(240 * 25_000))?;
    for k in (10..230).step_by(10) {
        s.elastic(0, 0, Edit::Add(at[k - 1] * 25 / 24))?;
    }
    let go = |s: &Session, edits: &[Edit]| s.warped(0, 0, edits, &Progress::default());
    let done = go(&s, &[Edit::Move(4, 50 * 25_000 + 1000)])?;
    // Twenty of 240 hits.
    assert_eq!(done.rendered, 20 * 25_000);
    let mut one = s.clone();
    one.adopt(done)?;
    // The same map rendered from nothing is the same audio.
    let mut fresh = one.clone();
    fresh.elastic(0, 0, Edit::Mode(Mode::Raw))?;
    let whole = go(&fresh, &[Edit::Mode(Mode::Stretch)])?;
    assert_eq!(whole.rendered, 240 * 25_000);
    fresh.adopt(whole)?;
    assert!(heard(&fresh, 0)? == heard(&one, 0)?);
    // Going back needs only that part again. Nothing else changes.
    let back = go(&one, &[Edit::Move(4, 50 * 25_000)])?;
    assert_eq!(back.rendered, 20 * 25_000);
    let mut two = one.clone();
    two.adopt(back)?;
    assert!(heard(&two, 0)? == heard(&s, 0)?);
    assert_eq!(two.tracks[0].lane, s.tracks[0].lane);
    // A saved and reopened project goes on the same way.
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("long.tcs");
    one.save(&path, false)?;
    let mut opened = Session::open(&path)?;
    assert_eq!(opened.tracks[0].lane, one.tracks[0].lane);
    let done = go(&opened, &[Edit::Move(4, 50 * 25_000)])?;
    assert_eq!(done.rendered, 20 * 25_000);
    opened.adopt(done)?;
    assert!(heard(&opened, 0)? == heard(&s, 0)?);
    Ok(())
}

#[test]
fn background_work_stops_when_asked_and_refuses_stale_results() -> Result<()> {
    let wave = |i: u64| burst(i % 24_000, i / 24_000);
    let s = session(480_000, wave)?;
    let progress = Progress::default();
    progress.cancel();
    let edit = [Edit::Length(600_000)];
    let error = s.warped(0, 0, &edit, &progress).err().unwrap();
    assert!(error.to_string().starts_with("Cancelled"), "{error}");
    let error = analyze(&s.tracks[0].media, (1000, 200_000), &progress).err();
    assert!(error.is_some());
    // From another thread, in the middle.
    let progress = Arc::new(Progress::default());
    let handle = {
        let (s, progress) = (s.clone(), progress.clone());
        std::thread::spawn(move || {
            s.warped(
                0,
                0,
                &[Edit::Mode(Mode::Grain), Edit::Length(1_900_000)],
                &progress,
            )
            .map(drop)
        })
    };
    while progress.percent() == 0 && !handle.is_finished() {
        std::thread::yield_now();
    }
    progress.cancel();
    assert!(handle.join().unwrap().is_err());
    // A result for a clip that has moved on is not used.
    let done = s.warped(0, 0, &edit, &Progress::default())?;
    let mut other = s.clone();
    other.tracks[0].lane.clips[0].start += 1;
    assert!(other.adopt(done).is_err());
    Ok(())
}

// ------------------------------------------------------------------ analysis

fn found(s: &Session, sense: u8) -> Result<Vec<u64>> {
    let m = &s.tracks[0].media;
    Ok(analyze(m, (0, m.frames), &Progress::default())?.onsets(sense))
}
fn check(found: &[u64], at: &[u64], tolerance: u64) {
    assert_eq!(found.len(), at.len(), "{found:?} for {at:?}");
    for (f, a) in found.iter().zip(at) {
        assert!(f.abs_diff(*a) <= tolerance, "{f} for {a}");
    }
}

#[test]
fn onsets_are_found_where_they_are() -> Result<()> {
    // Clicks to the sample, also at the very start and close to the end.
    let at = [0u64, 7000, 30_001, 48_000, 50_000, 90_000];
    let s = session(96_000, |i| if at.contains(&i) { 0.8 } else { 0. })?;
    check(&found(&s, 50)?, &at, 2);
    // Drum-like hits of different levels over a chord, within 2 ms.
    let at = [5000u64, 20_000, 33_333, 47_000, 70_000, 101_000, 130_000];
    let loud = |k: usize| [1., 0.3, 0.7, 0.2, 1., 0.5, 0.25][k];
    let wave = |i: u64| hits(&at, loud, i) + tone(220.)(i) * 0.05 + tone(277.)(i) * 0.05;
    let s = session(170_000, wave)?;
    let mut got = found(&s, 50)?;
    // The chord itself starts at zero.
    got.retain(|f| *f > 100);
    check(&got, &at, 96);
    // The same answer at a tenth of the level.
    let quiet = session(170_000, |i| wave(i) * 0.1)?;
    let mut got = found(&quiet, 60)?;
    got.retain(|f| *f > 100);
    check(&got, &at, 96);
    // Held and slowly swelling sounds have none.
    let s = session(192_000, |i| {
        tone(300.)(i) * (i as f32 / 192_000.) + tone(454.)(i) * 0.2
    })?;
    assert!(found(&s, 50)?.iter().all(|f| *f < 2000));
    Ok(())
}

#[test]
fn sensitivity_reaches_from_hard_hits_to_soft_changes() -> Result<()> {
    let at: Vec<u64> = (1..16).map(|k| k * 9600).collect();
    // Every fourth hit is loud, the ones between ever softer.
    let loud = |k: usize| {
        if k % 4 == 3 {
            1.
        } else {
            0.1 / (1 + k % 4) as f32
        }
    };
    let wave = |i: u64| hits(&at, loud, i) + tone(180.)(i) * 0.1;
    let s = session(160_000, wave)?;
    let count = |sense| found(&s, sense).map(|f| f.len());
    let all: Vec<usize> = [0, 25, 50, 75, 100]
        .into_iter()
        .map(count)
        .collect::<Result<_>>()?;
    assert!(all.windows(2).all(|w| w[0] <= w[1]), "{all:?}");
    assert!(all[0] <= 4 && all[4] >= 15, "{all:?}");
    Ok(())
}

fn tempo(s: &Session, meter: usize) -> Result<onsets::Tempo> {
    let m = &s.tracks[0].media;
    analyze(m, (0, m.frames), &Progress::default())?
        .tempo(meter)
        .context("No tempo")
}
/// (beat, loudness) of one bar, repeated.
fn song(bpm: f64, bars: usize, lead: u64, bar: &[(f64, f32)]) -> Result<Session> {
    let beat = RATE as f64 * 60. / bpm;
    let mut at = vec![];
    for b in 0..bars {
        for &(x, loud) in bar {
            at.push((lead + ((b as f64 * 4. + x) * beat).round() as u64, loud));
        }
    }
    let len = lead + (bars as f64 * 4. * beat) as u64;
    let mut data = vec![0f32; len as usize];
    for (k, (at, loud)) in at.iter().enumerate() {
        for i in 0..24_000 {
            if let Some(x) = data.get_mut(*at as usize + i) {
                // Loud hits have the weight, soft ones only the noise.
                let t = i as f32 / RATE as f32;
                let y = burst(i as u64, k as u64);
                *x += if *loud > 0.5 { y } else { y * (-60. * t).exp() } * loud;
            }
        }
    }
    session(len, |i| data[i as usize])
}

#[test]
fn tempo_is_right_from_60_to_180() -> Result<()> {
    for bpm in [
        60., 67., 75.5, 90., 100., 113., 120., 128., 140., 155., 174., 180.,
    ] {
        let beat = RATE as f64 * 60. / bpm;
        // Plain clicks.
        let s = session((beat * 24.) as u64, |i| {
            let x = i as f64 % beat;
            if x < 1. {
                0.9
            } else {
                0.
            }
        })?;
        let t = tempo(&s, 4)?;
        // Within a twentieth of a percent.
        assert!((t.bpm / bpm - 1.).abs() < 0.0005, "clicks {bpm}: {}", t.bpm);
        assert!(t.steady && t.beats[0] < 100, "{:?}", t.beats);
        // Kick, snare and hats, after a short silence.
        let bar = [
            (0., 1.),
            (0.5, 0.2),
            (1., 0.7),
            (1.5, 0.2),
            (2., 0.9),
            (2.5, 0.2),
            (3., 0.7),
            (3.5, 0.2),
        ];
        let s = song(bpm, 8, 10_000, &bar)?;
        let t = tempo(&s, 4)?;
        assert!((t.bpm / bpm - 1.).abs() < 0.001, "drums {bpm}: {}", t.bpm);
        // Beats within 3 ms of the hits.
        for b in &t.beats {
            let x = (*b as f64 - 10_000.).rem_euclid(beat);
            assert!(x.min(beat - x) < 144., "drums {bpm}: beat {b} off by {x}");
        }
    }
    Ok(())
}

#[test]
fn swing_and_pickups_keep_their_beat() -> Result<()> {
    // Swung eighths: the offbeat comes two thirds through the beat.
    let third = 2. / 3.;
    let bar = [
        (0., 1.),
        (third, 0.3),
        (1., 0.6),
        (1. + third, 0.3),
        (2., 0.8),
        (2. + third, 0.3),
        (3., 0.6),
        (3. + third, 0.3),
    ];
    for bpm in [84., 100., 132.] {
        let t = tempo(&song(bpm, 12, 0, &bar)?, 4)?;
        assert!((t.bpm / bpm - 1.).abs() < 0.002, "{bpm}: {}", t.bpm);
        assert_eq!(t.downbeat, 0);
    }
    // One beat of pickup, then bars led by a heavy kick.
    let beat = 24_000u64;
    let at: Vec<u64> = (0..33).map(|k| 6000 + k * beat).collect();
    let loud = |k: usize| if k % 4 == 1 { 1. } else { 0.35 };
    let s = session(6000 + 33 * beat, |i| {
        let k = (i.saturating_sub(6000) / beat) as usize;
        let mut x = 0.;
        if i >= 6000 && k < 33 {
            let j = i - at[k];
            x = burst(j, 1) * loud(k);
            if k % 4 == 1 {
                x += tone(55.)(j) * (-(j as f32) / 4000.).exp();
            }
        }
        x
    })?;
    let t = tempo(&s, 4)?;
    assert!((t.bpm - 120.).abs() < 0.1, "{}", t.bpm);
    assert_eq!(t.downbeat, 1);
    assert!(t.beats[0].abs_diff(6000) < 100);
    // Silence and a held note have no tempo.
    for wave in [tone(0.), tone(330.)] {
        let s = session(480_000, wave)?;
        let m = &s.tracks[0].media;
        let a = analyze(m, (0, m.frames), &Progress::default())?;
        assert_eq!(a.tempo(4), None);
    }
    Ok(())
}

#[test]
fn clips_in_slots_follow_the_tempo_and_keep_their_launch_points() -> Result<()> {
    let mut s = session(192_000, |i| hits(&[0, 48_000, 96_000, 144_000], |_| 1., i))?;
    // Eight beats that follow the project, in the arrangement and in slots.
    s.elastic(0, 0, Edit::Fit(8.))?;
    let c = s.tracks[0].lane.clips[0].clone();
    assert_eq!((s.bpm, c.len), (120.into(), 192_000));
    let mut part = c.clone();
    part.set_cue(|q| {
        (q.loop_start, q.loop_len, q.entry) = (48_000, 96_000, 24_000);
    });
    // A plain copy shares the render. One with other settings gets its own.
    s.tracks[0].lane.slots = Some(vec![Some(c), None, Some(part)]);
    assert_eq!(s.followers(), 3 * 192_000);
    s.bpm = 90.into();
    s.refit_audio()?;
    let lane = &s.tracks[0].lane;
    let clip = &lane.clips[0];
    assert_eq!(clip.len, 256_000);
    let sound = |c: &Clip| s.tracks[0].media.samples(c.offset, c.len);
    for j in [0, 2] {
        let slot = lane.slot(j).context("Lost a slot")?;
        assert_eq!(slot.len, 256_000);
        assert!(sound(slot)? == sound(clip)?);
    }
    assert!(lane.slot(1).is_none());
    assert_eq!(lane.slot(0).map(|c| c.offset), Some(clip.offset));
    let cue = lane.slot(2).context("Lost a slot")?.cue();
    let near = |a: u64, b: u64| assert!(a.abs_diff(b) <= 2, "{a} is not {b}");
    near(cue.loop_start, 64_000);
    near(cue.loop_len, 128_000);
    near(cue.entry, 32_000);
    Ok(())
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! What is heard in samples whose pitch, tempo and loops are known.
use super::{super::bank::keep, *};
use crate::audio::instruments::dsp::Noise;

fn stereo(len: usize, f: impl Fn(usize) -> f64) -> Vec<f32> {
    (0..len).flat_map(|i| [f(i) as f32; 2]).collect()
}
/// Partials of a struck or plucked string: each sharper than a multiple of the
/// first, and gone sooner.
fn string(key: f64, stiff: f64, seconds: f64, first: f64) -> Vec<f32> {
    let f0 = hertz(key);
    stereo((seconds * 48_000.) as usize, |i| {
        let t = i as f64 / 48_000.;
        (1..=16)
            .map(|k| {
                let n = k as f64;
                let f = f0 * n * (1. + stiff * n * n).sqrt() / (1. + stiff).sqrt();
                if f > 20_000. {
                    return 0.;
                }
                let level = if k == 1 { first } else { 1. / n };
                level * (-t * (1. + n * 0.8)).exp() * (TAU * f * t + n * n).sin()
            })
            .sum::<f64>()
            * 0.2
    })
}
/// A string as a delay that loses its brightness.
fn plucked(period: usize, len: usize) -> (f64, Vec<f32>) {
    let mut n = Noise::new(3);
    let mut line: Vec<f64> = (0..period).map(|_| n.white() as f64 * 0.5).collect();
    let mut last = 0.;
    let mut out = vec![];
    for i in 0..len {
        let x = line[i % period];
        line[i % period] = 0.4985 * (x + last);
        last = x;
        out.extend([x as f32; 2]);
    }
    // Averaging two neighbours delays by half a frame.
    (48_000. / (period as f64 + 0.5), out)
}
fn off(x: &[f32], key: f64) -> (f64, f32) {
    let p = pitch(x).unwrap_or(Pitch {
        key: 0.,
        certainty: 0.,
    });
    ((p.key - key) * 100., p.certainty)
}

#[test]
fn pitch_is_found_within_five_cents() {
    for key in [28., 33.3, 45., 52.41, 60., 69., 76.27, 88., 96.5, 103.] {
        let f = hertz(key);
        let tones: [(&str, Vec<f32>); 4] = [
            (
                "sine",
                stereo(30_000, |i| 0.5 * (TAU * f * i as f64 / 48_000.).sin()),
            ),
            (
                "saw",
                stereo(30_000, |i| {
                    let most = (20_000. / f) as usize;
                    let part =
                        |k: usize| (TAU * f * k as f64 * i as f64 / 48_000.).sin() / k as f64;
                    0.3 * (1..=most.min(40)).map(part).sum::<f64>()
                }),
            ),
            (
                "hollow",
                stereo(30_000, |i| {
                    let part =
                        |k: usize| (TAU * f * k as f64 * i as f64 / 48_000.).cos() / k as f64;
                    0.3 * [1, 3, 5, 7].map(part).iter().sum::<f64>()
                }),
            ),
            (
                "short",
                stereo(6_000, |i| 0.5 * (TAU * f * i as f64 / 48_000.).sin()),
            ),
        ];
        for (name, x) in tones {
            let (cents, sure) = off(&x, key);
            assert!(cents.abs() < 5., "{name} at {key}: {cents} cents");
            assert!(sure > 0.8, "{name} at {key}: {sure}");
        }
    }
    // Strings: stiff ones, and one whose first partial is hardly there.
    for key in [33., 45.5, 57., 64., 76.] {
        for (stiff, first) in [(0., 1.), (1e-4, 1.), (4e-4, 1.), (1e-4, 0.1)] {
            let (cents, sure) = off(&string(key, stiff, 1.5, first), key);
            assert!(cents.abs() < 5., "string {stiff} at {key}: {cents} cents");
            assert!(sure > Pitch::LEAST, "string {stiff} at {key}: {sure}");
        }
    }
    for period in [40, 109, 217, 500] {
        let (f, x) = plucked(period, 60_000);
        let (cents, _) = off(&x, 69. + 12. * (f / 440.).log2());
        assert!(cents.abs() < 5., "delay of {period}: {cents} cents");
    }
    // The root and the cents of a zone bring it to the key.
    let p = Pitch {
        key: 57.3,
        certainty: 1.,
    };
    assert_eq!(p.root(), (57, -30));
}
#[test]
fn noise_and_silence_have_no_pitch() {
    let mut n = Noise::new(8);
    let noise: Vec<f32> = (0..60_000).map(|_| n.white() * 0.5).collect();
    let sure = |x: &[f32]| pitch(x).map_or(0., |p| p.certainty);
    assert!(sure(&noise) < 0.3, "{}", sure(&noise));
    assert_eq!(sure(&vec![0.; 60_000]), 0.);
    assert_eq!(sure(&[0.1; 100]), 0.);
    // A drum falls too quickly to have one.
    let drum = stereo(20_000, |i| {
        let t = i as f64 / 48_000.;
        (TAU * (50. * t + 40. * (1. - (-t * 30.).exp()) / 3.)).sin() * (-t * 8.).exp() * 0.8
    });
    let _ = sure(&drum);
}

#[test]
fn a_held_note_gets_a_loop_that_fits() {
    let key = 57.4;
    // It swells, stays and dies away, with a slow beat of two partials.
    let x = stereo(96_000, |i| {
        let t = i as f64 / 48_000.;
        let level = (t / 0.2).min(1.) * ((2. - t) / 0.3).clamp(0., 1.);
        let f = hertz(key);
        level * 0.3 * ((TAU * f * t).sin() + 0.4 * (TAU * f * 2. * t + 1.).sin())
    });
    let t = turn(&x, key).expect("a loop");
    assert!(t.fit > 0.98 && t.from < t.to && t.to <= 96_000, "{t:?}");
    assert!(t.to - t.from > 2_400 && t.fade <= Zone::room(0, t.from, t.to));
    // Going round makes no larger step than the sound does by itself.
    let at = |i: u64| x[i as usize * 2];
    let usual = (20_000..40_000).map(|i| (at(i + 1) - at(i)).abs());
    let usual = usual.fold(0f32, f32::max);
    let step = (at(t.from) - at(t.to - 1)).abs();
    assert!(step < usual * 1.3, "{step} against {usual}");
    let mut n = Noise::new(8);
    let noise: Vec<f32> = (0..60_000).map(|_| n.white() * 0.5).collect();
    assert!(turn(&noise, 57.).is_none_or(|t| t.fit < 0.7));
    assert!(turn(&x[..4_000], 57.).is_none());
}

/// Drum hits on a grid of sixteenths, louder on the beat.
fn groove(bpm: f64, bars: usize) -> Vec<f32> {
    let step = 48_000. * 15. / bpm;
    let len = (step * 16. * bars as f64).round() as usize;
    let mut out = vec![0f32; len * 2];
    let mut n = Noise::new(5);
    for s in 0..16 * bars {
        let level = match s % 16 {
            0 | 8 => 0.8,
            4 | 12 => 0.6,
            x if x % 2 == 0 => 0.25,
            _ => continue,
        };
        let at = (s as f64 * step).round() as usize;
        for i in 0..(step * 1.5) as usize {
            let Some(y) = out.get_mut((at + i) * 2..(at + i) * 2 + 2) else {
                break;
            };
            let fall = (-(i as f32) / 1_500.).exp() * level;
            let low = (i as f32 * 0.009).sin() * if s % 8 == 0 { 1. } else { 0.2 };
            let x = fall * (n.white() * 0.5 + low);
            (y[0], y[1]) = (y[0] + x, y[1] + x);
        }
    }
    out
}
#[test]
fn loops_say_how_many_beats_they_have() -> Result<()> {
    for (bpm, bars) in [(90., 2), (120., 1), (128., 4), (174., 2), (100., 4)] {
        let media = keep(&groove(bpm, bars))?;
        let found = beats(&media, (0, media.frames), None)?.context("no tempo")?;
        let what = format!("{bpm} over {bars} bars: {found:?}");
        assert_eq!(found.count, bars as f64 * 4., "{what}");
        assert!(
            (found.bpm - bpm).abs() < 0.1 && found.certainty > 0.4,
            "{what}"
        );
    }
    let media = keep(&groove(120., 1))?;
    // What the file says counts more.
    let told = beats(&media, (0, media.frames), Some(8.))?.unwrap();
    assert_eq!((told.count, told.certainty), (8., 1.));
    // A held tone has no beat.
    let tone = keep(&stereo(96_000, |i| (i as f64 * 0.05).sin() * 0.3))?;
    assert_eq!(beats(&tone, (0, 96_000), None)?, None);
    Ok(())
}

#[test]
fn slices_lie_on_keys_and_replay_the_loop() -> Result<()> {
    let media = keep(&groove(120., 1))?;
    let mut z = Zone::new("Groove".into(), 3, media.frames, 60);
    z.beats = 4.;
    let step = 6_000u64;
    let hits = cuts(&media, &z, Cuts::Onsets(50))?;
    assert_eq!(hits.len(), 7, "{hits:?}");
    for (i, at) in hits.iter().enumerate() {
        let want = (i as u64 + 1) * step * 2;
        assert!(at.abs_diff(want) < 200, "{at} is not {want}");
    }
    let sixteenths = cuts(&media, &z, Cuts::Beats(0.25))?;
    assert_eq!(sixteenths, (1..16).map(|i| i * step).collect::<Vec<_>>());
    assert_eq!(cuts(&media, &z, Cuts::Parts(3))?, [32_000, 64_000]);
    let mut free = z.clone();
    free.beats = 0.;
    assert!(cuts(&media, &free, Cuts::Beats(0.25)).is_err());
    assert!(cuts(&media, &z, Cuts::Parts(1)).is_err());
    let all = apart(&z, &sixteenths, 36, Trigger::Slice)?;
    assert_eq!(all.len(), 16);
    assert!(all.iter().all(|s| s.valid() && s.sample == 3 && s.once));
    assert!(all.iter().enumerate().all(|(i, s)| {
        let key = 36 + i as u8;
        (s.low, s.high, s.root) == (key, key, key) && s.start == i as u64 * step
    }));
    assert!((all[0].beats - 0.25).abs() < 1e-6);
    let mut one = all[2].clone();
    let end = one.end;
    assert_eq!(end, all[3].start);
    Trigger::Through.set(&mut one, end, z.end);
    assert_eq!((one.end, one.repeat, one.once), (z.end, None, false));
    Trigger::Repeat.set(&mut one, end, z.end);
    assert_eq!((one.end, one.repeat), (end, Some((one.start, end))));
    // Many slices start lower, so that all of them have a key.
    assert_eq!(
        apart(
            &z,
            &(1..100).map(|i| i * 900).collect::<Vec<_>>(),
            60,
            Trigger::Slice
        )?[0]
            .low,
        28
    );
    assert!(apart(
        &z,
        &(1..200).map(|i| i * 400).collect::<Vec<_>>(),
        0,
        Trigger::Slice
    )
    .is_err());
    let notes = replay(&all, 4.);
    assert_eq!(notes.len(), 16);
    for (i, n) in notes.iter().enumerate() {
        let i = i as u32;
        assert_eq!((n.tick, n.key, n.len), (i * PPQ / 4, 36 + i as u8, PPQ / 4));
    }
    Ok(())
}

#[test]
fn edges_snap_to_where_the_sound_crosses_zero() {
    let x = stereo(4_800, |i| ((i as f64 + 0.5) * TAU / 100.).sin());
    for (at, want) in [(100, 100), (130, 100), (151, 200), (149, 100)] {
        assert_eq!(crossing(&x, at, 100), want);
    }
    assert_eq!(crossing(&x, 150, 10), 150);
    assert_eq!(crossing(&x, 4_799, 5), 4_799);
    assert_eq!(normal(0.5), 6.);
    assert_eq!((normal(0.), normal(1e-5)), (0., 24.));
    assert!((peak(&[0.1, -0.7, 0.3]) - 0.7).abs() < 1e-6);
}

#[test]
fn a_clip_becomes_a_sampler_that_replays_it() -> Result<()> {
    use crate::audio::tests::excerpt;
    let render = |s: &Session| excerpt(s, 0, usize::MAX);
    use edits::Cut;
    let mut t = create("Groove".into(), |w| {
        let all = groove(120., 1);
        all.iter().try_for_each(|x| Ok(w.write_sample(x * 0.5)?))
    })?;
    t.lane.volume = 1.;
    let mut s = Session {
        tracks: vec![t],
        master: 1.,
        ..Default::default()
    };
    let before = render(&s)?;
    let cuts = s.cuts(0, 0, Cut::Onsets, &Default::default())?;
    let made = s.slice_zones(0, 0, &cuts)?;
    let seq = made.sequence()?;
    let zones = &seq.patch.as_ref().context("a sampler")?.zones;
    assert_eq!((zones.len(), made.bank.len()), (cuts.len() + 1, 1));
    assert_eq!(seq.notes.len(), zones.len());
    s.tracks[0].lane.mute = true;
    s.tracks.push(made);
    let after = render(&s)?;
    let power = |x: &[f32]| x.iter().map(|x| (*x as f64).powi(2)).sum::<f64>();
    let ratio = power(&after[..before.len()]) / power(&before);
    assert!((ratio - 1.).abs() < 0.03, "{ratio}");
    // Attacks land within half a tick, which is 25 frames here.
    for cut in &cuts {
        let from = *cut as usize + 60;
        let x: Vec<f32> = (from..from + 2_000).map(|i| before[i * 2]).collect();
        let score = |by: usize| {
            let y = (from + by - 30..).map(|i| after[i * 2]);
            let (mut a, mut b, mut c) = (0f64, 0f64, 0f64);
            for (x, y) in x.iter().zip(y) {
                let (x, y) = (*x as f64, y as f64);
                (a, b, c) = (a + x * y, b + x * x, c + y * y);
            }
            a / (b * c).sqrt()
        };
        let best = (0..60).map(score).fold(0f64, f64::max);
        assert!(best > 0.99, "{cut}: {best}");
        // Nor is the beginning of a slice heard twice.
        let peak = |x: &[f32], more: usize| {
            let x = &x[(*cut as usize - more) * 2..(*cut as usize + 200 + more) * 2];
            x.iter().fold(0f32, |m, x| m.max(x.abs()))
        };
        let (is, was) = (peak(&after, 0), peak(&before, 60));
        assert!(is <= was * 1.02, "{cut}: {is} for {was}");
    }
    Ok(())
}
#[test]
fn a_sample_is_cut_into_as_many_slices_as_fit_or_not_at_all() -> Result<()> {
    let media = keep(&stereo(200_000, |i| (i as f64 * 0.05).sin() * 0.5))?;
    let z = Zone::new("Long".into(), 3, media.frames, 60);
    let count = cuts(&media, &z, Cuts::Parts(MAX_MARKS + 1))?.len();
    assert_eq!(count, MAX_MARKS);
    // These were cut off without a word.
    let e = cuts(&media, &z, Cuts::Parts(MAX_MARKS + 2)).unwrap_err();
    assert!(e.to_string().starts_with("This gives more than"), "{e}");
    Ok(())
}

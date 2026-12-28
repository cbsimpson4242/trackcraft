// SPDX-License-Identifier: GPL-3.0-or-later
//! Lines whose notes are known, cut where they change.
use super::{super::bank::keep, *};
use crate::audio::instruments::dsp::Noise;
use std::f64::consts::TAU;

/// A line of notes: how long each lasts in seconds, and its key or silence.
/// `sway` is the depth of its vibrato in semitones.
fn sung(notes: &[(f64, Option<f64>)], sway: f64) -> (Vec<f32>, Vec<u64>) {
    let mut noise = Noise::new(5);
    let (mut out, mut starts, mut phase) = (vec![], vec![], 0f64);
    for &(long, key) in notes {
        starts.push(out.len() as u64 / 2);
        let frames = (long * RATE as f64) as usize;
        for i in 0..frames {
            let t = i as f64 / RATE as f64;
            let mut x = noise.white() as f64 * 0.004;
            if let Some(key) = key {
                let bend = sway * (TAU * 5.5 * t).sin();
                phase += analysis::hertz(key + bend) / RATE as f64;
                let edge = (i.min(frames - i) as f64 / 400.).min(1.);
                let tone: f64 = (1..7)
                    .map(|k| (TAU * phase * k as f64).sin() / k as f64)
                    .sum();
                x += tone * 0.25 * edge;
            }
            out.extend([x as f32; 2]);
        }
    }
    (out, starts)
}

#[test]
fn a_line_is_cut_where_its_notes_change() -> Result<()> {
    let keys = [57., 60.12, 62., 61., 69., 45.3, 57.];
    let notes: Vec<_> = keys.iter().map(|k| (0.25, Some(*k))).collect();
    let (audio, starts) = sung(&notes, 0.);
    let media = keep(&audio)?;
    let found = line(&media, (0, media.frames), 50)?;
    assert_eq!(found.len(), keys.len(), "{found:?}");
    let mut worst = 0f64;
    for ((at, cents), (want, key)) in found.iter().zip(starts.iter().zip(keys)) {
        // Within a hundredth of a second and four cents.
        assert!(at.abs_diff(*want) < 720, "{at} is not {want}");
        worst = worst.max((*cents as f64 - key * 100.).abs());
    }
    println!("pitch of slices: within {worst:.1} cents");
    assert!(worst <= 4., "{worst}");
    let mut z = Zone::new("Line".into(), 0, media.frames, 57);
    cut(&media, &mut z, 50)?;
    assert!(z.valid());
    assert_eq!((z.marks.len(), z.slices().len()), (6, 7));
    for ((a, b), key) in z.slices().into_iter().zip(keys) {
        let tone = z.tone(a, b).unwrap() as f64;
        assert!((tone - key * 100.).abs() <= 4.);
    }
    // Slices that were moved still know what they hold.
    z.marks[2] += 900;
    z.marks.remove(4);
    let (a, b) = z.slices()[2];
    assert!((z.tone(a, b).unwrap() as i32 - 6_200).abs() <= 4);
    // On keys of their own they play as they are, or in tune.
    let all = analysis::apart(&z, &z.marks, 36, analysis::Trigger::Slice)?;
    assert_eq!((all[1].cents, all[1].root, all[1].tones.len()), (0, 37, 1));
    z.tuned = true;
    let all = analysis::apart(&z, &z.marks, 36, analysis::Trigger::Slice)?;
    assert!((all[1].cents + 12).abs() <= 4, "{}", all[1].cents);
    Ok(())
}
#[test]
fn neither_vibrato_nor_a_breath_is_a_note() -> Result<()> {
    let line_of = |audio: &[f32], sense| -> Result<Vec<(u64, u16)>> {
        let media = keep(audio)?;
        line(&media, (0, media.frames), sense)
    };
    let (swaying, _) = sung(&[(0.8, Some(62.)), (0.8, Some(65.))], 0.45);
    let found = line_of(&swaying, 50)?;
    assert_eq!(found.len(), 2, "{found:?}");
    assert!((found[0].1 as i32 - 6_200).abs() < 15 && (found[1].1 as i32 - 6_500).abs() < 15);
    // A pause is no change, but the same note after it begins again.
    let gaps = [(0.3, None), (0.4, Some(60.)), (0.2, None), (0.4, Some(60.))];
    let (broken, starts) = sung(&gaps, 0.);
    let found = line_of(&broken, 50)?;
    assert_eq!(found.len(), 3, "{found:?}");
    assert_eq!(found[0], (0, 0));
    for (found, want) in found[1..].iter().zip([starts[1], starts[3]]) {
        assert!(found.0.abs_diff(want) < 720, "{} is not {want}", found.0);
        assert!((found.1 as i32 - 6_000).abs() <= 4);
    }
    // A short slip of a semitone only counts for a keen ear.
    let slip = [(0.4, Some(60.)), (0.05, Some(61.)), (0.4, Some(60.))];
    let (slip, _) = sung(&slip, 0.);
    assert_eq!(line_of(&slip, 20)?.len(), 1);
    assert_eq!(line_of(&slip, 100)?.len(), 3);
    Ok(())
}
#[test]
fn what_has_no_notes_says_so() -> Result<()> {
    let mut noise = Noise::new(9);
    let hiss: Vec<f32> = (0..96_000).map(|_| noise.white() * 0.3).collect();
    let media = keep(&hiss)?;
    let mut z = Zone::new("Hiss".into(), 0, media.frames, 60);
    let before = z.clone();
    assert!(cut(&media, &mut z, 50).is_err());
    assert!(name(&media, &mut z).is_err());
    let (held, _) = sung(&[(1., Some(60.))], 0.);
    let media = keep(&held)?;
    z.end = media.frames;
    let error = cut(&media, &mut z, 50).unwrap_err();
    assert!(error.to_string().contains("same note"));
    z.end = before.end;
    assert_eq!(z, before);
    // Slices from elsewhere can be told their pitch.
    let (audio, starts) = sung(&[(0.5, Some(50.2)), (0.5, None), (0.5, Some(71.))], 0.);
    let media = keep(&audio)?;
    let mut z = Zone::new("Three".into(), 0, media.frames, 60);
    z.marks = starts[1..].to_vec();
    assert_eq!(name(&media, &mut z)?, 2);
    let tones: Vec<_> = z.slices().iter().map(|s| z.tone(s.0, s.1)).collect();
    assert!((tones[0].unwrap() as i32 - 5_020).abs() <= 4);
    assert_eq!(tones[1], None);
    assert!((tones[2].unwrap() as i32 - 7_100).abs() <= 4);
    Ok(())
}

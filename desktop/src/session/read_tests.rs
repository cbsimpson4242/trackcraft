// SPDX-License-Identifier: GPL-3.0-or-later
//! What the session makes of recordings: how they sound stretched and bent, and
//! what is read from them, such as attacks, beats, notes and pitches. Played by
//! `audio::same_tests`, as all of it has to be the same on every machine.
use super::{
    bank::keep,
    elastic::Edit,
    stretch::{Mode, Progress, Tail},
    tempo::{Meter, Point},
    *,
};
use crate::audio::{automation, exact::Exact};
use std::f64::consts::TAU;

/// What is read or heard, and how to come to it.
type Later = (String, Box<dyn FnOnce() -> Vec<f32>>);

/// A line of notes that sways, over hits on an even beat, in stereo.
fn recording(seconds: f64) -> Vec<f32> {
    let (mut phase, mut seed) = (0f64, 77u32);
    let keys = [57., 60.12, 62., 61., 69., 45.3, 57.];
    let mut out = vec![];
    for i in 0..(seconds * RATE as f64) as usize {
        let t = i as f64 / RATE as f64;
        let key = keys[(t / 0.45) as usize % keys.len()] + 0.1 * (TAU * 5.5 * t).xsin();
        phase += analysis::hertz(key) / RATE as f64;
        let tone: f64 = (1..7)
            .map(|k| (TAU * phase * k as f64).xsin() / k as f64)
            .sum();
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let noise = seed as i32 as f64 / i32::MAX as f64;
        let hit = (-(t % 0.5) * 60.).xexp() * noise + 0.004 * noise;
        let y = tone * 0.2 * (1. - (-(t % 0.45) * 90.).xexp()) + hit * 0.4;
        out.extend([y as f32, (y * 0.5) as f32]);
    }
    out
}
/// All of a number, for those that say so much.
fn put(out: &mut Vec<f32>, x: f64) {
    out.extend([x as f32, (x - x as f32 as f64) as f32]);
}
fn stretched(edits: &[Edit]) -> Result<Vec<f32>> {
    let mut s = Session::default();
    s.tracks.push(create("Recording".into(), |w| {
        let all = recording(2.);
        all.iter().try_for_each(|x| Ok(w.write_sample(*x)?))
    })?);
    for e in edits {
        s.elastic(0, 0, e.clone())?;
    }
    let c = &s.tracks[0].lane.clips[0];
    s.tracks[0].media.samples(c.offset, c.len)
}
/// The stems of a mix, one after the other.
fn split(n: usize) -> Result<Vec<f32>> {
    let mix = &stems::mixes::all(RATE as f64, 3.)[[0, 2, 5][n]];
    let media = keep(mix.sum().as_flattened())?;
    let ways = (stems::Ways::Five, stems::Quality::Fast);
    let mut all = vec![vec![]; stems::Ways::Five.stems().len()];
    let mut out = |i: usize, _, x: &[f32]| {
        all[i].extend_from_slice(x);
        Ok(())
    };
    let none = Progress::default();
    stems::job::separate(&media, (0, media.frames), ways, 1, &none, &mut out)?;
    Ok(all.concat())
}
/// Attacks and how strong they are, then the tempo and its beats.
fn attacks() -> Result<Vec<f32>> {
    let media = keep(&recording(12.))?;
    let found = onsets::analyze(&media, (0, media.frames), &Progress::default())?;
    let mut out = vec![];
    for (at, strength) in found.strong(100) {
        out.extend([at as f32, strength]);
    }
    let tempo = found.tempo(4).context("no tempo")?;
    put(&mut out, tempo.bpm);
    out.extend([tempo.certainty, tempo.downbeat as f32]);
    out.extend(tempo.beats.iter().map(|b| *b as f32));
    let beats = analysis::beats(&media, (0, media.frames), None)?.context("no beats")?;
    put(&mut out, beats.bpm);
    put(&mut out, beats.count);
    Ok(out)
}
/// Where the notes of a line begin, and the pitch and loop of one of them.
fn notes() -> Result<Vec<f32>> {
    let audio = recording(3.15);
    let media = keep(&audio)?;
    let mut out = vec![];
    for sense in [10, 50, 90] {
        for (at, cents) in pitches::line(&media, (0, media.frames), sense)? {
            out.extend([at as f32, cents as f32]);
        }
    }
    let note = &audio[..40_000];
    let pitch = analysis::pitch(note).context("no pitch")?;
    put(&mut out, pitch.key);
    out.push(pitch.certainty);
    if let Some(turn) = analysis::turn(note, pitch.key) {
        out.extend([turn.from as f32, turn.to as f32, turn.fade as f32, turn.fit]);
    }
    Ok(out)
}
/// The frames of beats, and the beats of frames, on ramps.
fn beats() -> Result<Vec<f32>> {
    let point = |i: usize| Point {
        at: tempo::parts(i as f64 * 7.3),
        bpm: [120., 61.7, 200., 143.21, 90.][i].into(),
        ramp: i != 2,
    };
    let four = Meter {
        at: 0,
        over: 4,
        under: 4,
    };
    let mut s = Session::default();
    s.set_tempo_map(&[0, 1, 2, 3, 4].map(point), &[four])?;
    let map = s.sections();
    let mut out = vec![];
    for i in 0..4_000 {
        let frame = tempo::frame(&map, i as f64 * 0.01);
        out.push(frame as f32);
        put(&mut out, tempo::beat(&map, i as f64 * 311.));
    }
    Ok(out)
}
pub(crate) fn all() -> Vec<Later> {
    let bend = |a: f32, b: f32| {
        let shape = automation::Shape::bent(0.);
        vec![
            automation::Point::new(0, a, shape),
            automation::Point::new(60_000, b, shape),
        ]
    };
    let mut out: Vec<Later> = vec![];
    let mut add = |name: String, play: Box<dyn FnOnce() -> Result<Vec<f32>>>| {
        out.push((name, Box::new(move || play().unwrap())));
    };
    for mode in Mode::ALL {
        let own = vec![Edit::Mode(mode), Edit::Tail(Tail::PingPong)];
        let mut bent = vec![Edit::Glide(bend(0.4, 0.7))];
        if mode.shapes() {
            bent.push(Edit::Throat(bend(0.6, 0.45)));
        }
        let ways = [
            ("longer", vec![Edit::Length(130_000)]),
            ("shorter", vec![Edit::Length(61_000)]),
            ("higher", vec![Edit::Pitch(350)]),
            ("bent", bent),
            (
                "lower voice",
                vec![Edit::Formants(true), Edit::Pitch(-730), Edit::Formant(200)],
            ),
        ];
        for (name, edits) in ways {
            // Not every mode can do everything.
            let can = match name {
                "longer" | "shorter" => true,
                "higher" => mode != Mode::Raw,
                "bent" => mode.bends(),
                _ => mode.holds_formants(),
            };
            if !can {
                continue;
            }
            let edits = [own.clone(), edits].concat();
            let play = move || stretched(&edits);
            add(format!("clip {} {name}", mode.name()), Box::new(play));
        }
    }
    for (n, name) in ["everything", "drums and bass", "voice"]
        .into_iter()
        .enumerate()
    {
        add(format!("stems of {name}"), Box::new(move || split(n)));
    }
    add("read attacks".into(), Box::new(attacks));
    add("read notes".into(), Box::new(notes));
    add("read beats".into(), Box::new(beats));
    out
}

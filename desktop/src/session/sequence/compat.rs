// SPDX-License-Identifier: GPL-3.0-or-later
//! Projects written before the instrument collection. The edit lists and the
//! numbers below were recorded with the build that came before it.
use super::*;

/// The edit list of a three-track project, as that build saved it.
const OLD_PROJECT: &str = include_str!("compat.json");
/// Rounding in `sin` and `exp` differs between C libraries by less than this.
const TOLERANCE: f32 = 2e-6;

fn source() -> Vec<f32> {
    // Whole number arithmetic, so the source is the same everywhere.
    (0..6000i32)
        .flat_map(|i| {
            let saw = |p: i32| ((i % p) * 2 - p) as f32 / p as f32;
            [saw(109) * 0.5, saw(163) * 0.25]
        })
        .collect()
}
fn sequence(kind: Instrument) -> Sequence {
    let mut s = Sequence::new(150, 1);
    s.instrument = kind;
    (s.osc_mix, s.osc_interval, s.fm) = (30, 7, 20);
    (s.attack, s.release) = (6, 90);
    if kind == Instrument::Sampler {
        s.sample = Some(Sample {
            len: 6000,
            root: 57,
        });
    }
    let keys = [36u8, 38, 42, 46, 39, 45, 49, 56];
    s.notes = keys
        .iter()
        .enumerate()
        .map(|(i, &k)| Note {
            tick: i as u32 * 210,
            key: if kind == Instrument::Drums { k } else { k + 14 },
            len: 150 + 40 * i as u32,
            velocity: 60 + 8 * i as u8,
            expression: Expression {
                pan: [-70, -50, -30, -10, 10, 30, 50, 70][i],
                cents: i as i16 * 9 - 30,
                slide: if i % 3 == 1 { 700 } else { 0 },
                pressure: i as i8 * 12 - 40,
                ..Default::default()
            },
            ops: Default::default(),
        })
        .collect();
    s
}
fn tracks() -> Vec<Track> {
    [
        (Instrument::Synth, Voice::Saw),
        (Instrument::Drums, Voice::Sine),
        (Instrument::Sampler, Voice::Sine),
    ]
    .map(|(kind, voice)| {
        let data = source();
        let data: &[f32] = if kind == Instrument::Sampler {
            &data
        } else {
            &[]
        };
        sequence_track(format!("{kind:?}"), sequence(kind), voice, 20, data).unwrap()
    })
    .into()
}
/// Every 1543rd sample, which covers both channels.
fn probe(x: &[f32]) -> Vec<f32> {
    x.iter().step_by(1543).copied().collect()
}

/// The rendered tracks and the exported mix, as recorded.
fn recorded() -> Vec<Vec<f32>> {
    let line = |l: &str| l.split(' ').map(|x| x.parse().unwrap()).collect();
    include_str!("compat.txt").lines().map(line).collect()
}
#[track_caller]
fn same(name: &str, x: &[f32], old: &[f32]) {
    let x = probe(x);
    assert_eq!(x.len(), old.len(), "{name}");
    for (i, (a, b)) in x.iter().zip(old).enumerate() {
        assert!((a - b).abs() <= TOLERANCE, "{name} at {i}: {a} was {b}");
    }
}

#[test]
fn projects_from_before_open_and_sound_the_same() -> Result<()> {
    let old = recorded();
    let fresh = tracks();
    // The file as it was written then: edit list, then the audio.
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("old.tcs");
    let mut file = MAGIC.to_vec();
    file.extend((OLD_PROJECT.len() as u64).to_le_bytes());
    file.extend(OLD_PROJECT.as_bytes());
    for t in &fresh {
        file.extend(std::fs::read(&t.media.path)?);
    }
    std::fs::write(&path, file)?;
    let mut s = Session::open(&path)?;
    for (i, t) in fresh.iter().enumerate() {
        let name = &t.lane.name;
        assert_eq!(s.tracks[i].lane, t.lane, "{name}");
        let stored = read_frames(&s.tracks[i].media.path, 0, t.media.frames)?;
        same(name, &stored, &old[i]);
        // Rendering all of it again from the notes gives the same audio.
        let mut seq = s.tracks[i].sequence()?;
        let first = seq.clone();
        seq.release += 1;
        let (voice, swing) = (t.lane.voice, t.lane.swing);
        s.resequence(i, seq, voice, swing)?;
        s.resequence(i, first, voice, swing)?;
        let again = read_frames(&s.tracks[i].media.path, 0, t.media.frames)?;
        assert!(again == stored, "{name}");
    }
    let out = dir.path().join("mix.wav");
    crate::audio::export(&s, &out)?;
    let x: Vec<f32> = WavReader::open(&out)?
        .samples::<f32>()
        .collect::<std::result::Result<_, _>>()?;
    same("mix", &x, &old[3]);
    // Nothing new is written for them, so the earlier build can still read it.
    let value: serde_json::Value = serde_json::from_str(OLD_PROJECT)?;
    for (i, t) in s.tracks.iter().enumerate() {
        let now = serde_json::to_value(&t.lane.sequence)?;
        assert_eq!(now, value["tracks"][i][0]["sequence"]);
    }
    Ok(())
}

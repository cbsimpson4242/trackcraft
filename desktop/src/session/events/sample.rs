// SPDX-License-Identifier: GPL-3.0-or-later
//! Projects with everything that events can do, for tests of what reads them.
use super::*;
use crate::{
    audio::automation::{Curve, Shape},
    session::{
        clips::Looping,
        elastic::Edit,
        launcher::Cue,
        level::Fade,
        stretch::Progress,
        takes::{Pass, Place, Take},
        tempo::{Meter, Point as Beat},
    },
};

/// Sound that is different everywhere: a gliding voice with clicks.
fn wave(i: u64, seed: u64) -> f32 {
    let t = i as f64 / RATE as f64;
    let f = 170. + 40. * seed as f64 + 30. * (t * 1.3).sin();
    let voice: f64 = (1..6).map(|k| (t * f * k as f64 * std::f64::consts::TAU).sin() / (k * k) as f64).sum();
    let click = (-((i % 12_000) as f64) / 900.).exp();
    ((voice * 0.2 + ((i * (7 + seed)) % 211) as f64 / 1_000. * click) * 0.6) as f32
}
fn audio(name: &str, frames: u64, seed: u64) -> Result<Track> {
    let mut t = create(name.into(), |w| {
        for i in 0..frames {
            w.write_sample(wave(i, seed))?;
            w.write_sample(wave(i + 40, seed))?;
        }
        Ok(())
    })?;
    t.lane.volume = 0.8;
    Ok(t)
}
fn line(all: &[(u64, f32, Shape)]) -> Vec<Point> {
    all.iter().map(|p| Point::new(p.0, p.1, p.2)).collect()
}

/// Two tracks over a tempo ramp and a change of the meter. The first one has
/// events with every setting, loops, links, takes and launcher clips.
pub(crate) fn busy() -> Result<Session> {
    let none = Progress::default();
    let mut s = Session {
        tracks: vec![audio("Voice", 480_000, 0)?, audio("Other", 240_000, 3)?],
        master: 0.9,
        ..Session::default()
    };
    let beat = |at: f64, bpm: f64, ramp: bool| Beat {
        at: tempo::parts(at),
        bpm: bpm.into(),
        ramp,
    };
    let tempo = [
        beat(0., 120., false),
        beat(4., 120., true),
        beat(12., 90., false),
    ];
    let meter = |at: f64, over: u8| Meter {
        at: tempo::parts(at),
        over,
        under: 4,
    };
    s.set_tempo_map(&tempo, &[meter(0., 4), meter(16., 3)])?;
    let c = &mut s.tracks[0].lane.clips[0];
    (c.start, c.offset, c.len) = (30_000, 20_000, 150_000);
    c.fade_in = Some((20_000, 26_000));
    c.fade_out = Some((160_000, 170_000));
    c.level.gain = 0.9;
    c.level.pan = 0.2;
    c.level.shape = (Fade::Smooth, Fade::Linear);
    c.set_cue(|c| c.name = "Verse".into());
    let p = Place::Clip(0);
    let mut go = |picks: &[usize], op: Op| s.edit_events(0, p, picks, &op, &none);
    let at = |x: u64| LEAD + x;
    let cross = Some(Cross {
        len: 2_400,
        shape: Fade::Power,
    });
    let cuts = [40_000, 60_000, 80_000, 100_000, 120_000, 140_000];
    go(&[0], Op::Split(cuts.map(at).to_vec(), cross))?;
    go(&[0], Op::Curve(
        Param::Gain,
        line(&[
            (22_000, 0.3, Shape::Linear),
            (30_000, 0.6, Shape::Curve(0.5)),
            (36_000, 0.4, Shape::Hold),
            (38_000, 0.5, Shape::Hold),
        ]),
    ))?;
    go(&[1], Op::Warp(vec![Edit::Pitch(350)]))?;
    go(&[1], Op::Name("Up".into()))?;
    go(&[1], Op::Color(4))?;
    go(&[2], Op::Curve(
        Param::Pan,
        line(&[(60_000, 0.1, Shape::Linear), (80_000, 0.9, Shape::Linear)]),
    ))?;
    go(&[3], Op::Warp(vec![Edit::Reverse]))?;
    go(&[3], Op::Gain(0.7))?;
    go(&[4], Op::Mute(Some(true)))?;
    go(&[5], Op::Stretch { left: false, by: 3_000 })?;
    let glide = line(&[(120_000, 0.5, Shape::Linear), (140_000, 0.6, Shape::Linear)]);
    go(&[5], Op::Warp(vec![Edit::Glide(glide)]))?;
    go(&[6], Op::Warp(vec![Edit::Formant(-300)]))?;
    go(&[6], Op::Move(-1_500))?;
    // An older take of the same, and one that was played over two of them.
    let mut second = Clip {
        start: 300_000,
        offset: 200_000,
        len: 96_000,
        ..Clip::default()
    };
    second.curves = vec![Curve {
        param: Param::Gain,
        label: String::new(),
        points: line(&[(210_000, 0.4, Shape::Linear), (290_000, 0.6, Shape::Linear)]),
    }];
    s.tracks[0].lane.clips.push(second);
    let p = Place::Clip(1);
    let cuts = vec![LEAD + 220_000, LEAD + 240_000];
    s.edit_events(0, p, &[0], &Op::Split(cuts, None), &none)?;
    s.edit_events(0, p, &[1], &Op::Move(5_000), &none)?;
    // A loop, whose rounds are cut by its end, and a linked copy of it.
    let c = Clip {
        start: 420_000,
        offset: 300_000,
        len: 36_000,
        ..Clip::default()
    };
    s.tracks[0].lane.clips.push(c);
    let p = Place::Clip(2);
    s.edit_events(0, p, &[0], &Op::Split(vec![LEAD + 311_000], cross), &none)?;
    s.edit_events(0, p, &[0], &Op::Pan(-0.5), &none)?;
    s.loop_clips(&[(0, 2)], Looping::Shown)?;
    s.resize_clips(&[(0, 2)], false, 60_000)?;
    s.duplicate_clips(&[(0, 2)], true)?;
    // Takes with a comp.
    let from = s.tracks[0].append_audio(3 * 48_000, |at, out| {
        for (i, f) in out.chunks_exact_mut(2).enumerate() {
            f.fill(wave(at + i as u64 + 77_777, 2 + (at + i as u64) / 48_000));
        }
        Ok(())
    })?;
    let start = s.tracks[0].lane.clips.iter().map(Clip::end).max().unwrap_or(0) + 10_000;
    let passes: Vec<Pass> = (0..3)
        .map(|k| Pass {
            start,
            len: 48_000,
            take: Take {
                from: Some(from + k * 48_000),
                file: "take.wav".into(),
                rate: RATE,
                ..Take::default()
            },
            over: false,
        })
        .collect();
    let j = s.lay_passes(0, &passes)?[0];
    s.edit_takes(0, Place::Clip(j), |t| {
        t.choose(10_000, 22_000, Some(0))?;
        t.choose(22_000, 30_000, Some(1))?;
        Ok(vec![])
    })?;
    // Launcher clips of all of them.
    let clips = s.tracks[0].lane.clips.clone();
    for (k, c) in clips.iter().enumerate() {
        let c = s.tracks[0].lane.for_slot(c);
        s.put_slot(0, k, Some(c))?;
    }
    let slots = s.tracks[0].lane.slots.as_mut().context("Missing slots")?;
    if let Some(c) = &mut slots[0] {
        c.set_cue(|c: &mut Cue| (c.looped, c.loop_start, c.loop_len) = (true, 10_000, 60_000));
    }
    Ok(s)
}

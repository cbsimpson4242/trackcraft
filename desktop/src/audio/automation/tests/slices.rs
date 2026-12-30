// SPDX-License-Identifier: GPL-3.0-or-later
//! The free values of slices, which a modulator gives to the notes that play
//! them, in whole projects.
use super::*;
use crate::audio::{
    instruments::{Kind as I, Patch, Pick, Zone},
    modulation::{self, assign, Home, Kind, Modulator},
};

const FRAMES: usize = 48_000;
/// Four slices of one tone, so that they differ by nothing but their values.
fn zone(pick: Pick, values: [f32; 4]) -> Zone {
    let mut z = Zone::new("Tone".into(), 0, FRAMES as u64, 60);
    z.marks = vec![12_000, 24_000, 36_000];
    z.pick = pick;
    for (i, v) in values.into_iter().enumerate() {
        z.set_worth(i, 1, v);
    }
    z
}
fn song(zone: Zone, keys: &[u8], to: &[(Param, f32)]) -> Result<Session> {
    // A whole number of waves fits into each slice.
    let wave = |i: usize| (i as f32 * std::f32::consts::TAU / 100.).sin() * 0.4;
    let tone: Vec<f32> = (0..FRAMES).flat_map(|i| [wave(i); 2]).collect();
    let mut p = Patch::new(I::Sampler);
    p.zones = vec![zone];
    let mut seq = Sequence::new(120, 1);
    let note = |(i, &key): (usize, &u8)| Note {
        tick: i as u32 * 240,
        key,
        len: 200,
        velocity: 100,
        expression: Default::default(),
        ops: Default::default(),
    };
    seq.notes = keys.iter().enumerate().map(note).collect();
    seq.play_with(p);
    let media = vec![crate::session::bank::keep(&tone)?];
    let mut t = session::sequence::instrument_track("Keys".into(), seq, 0, media)?;
    t.lane.volume = 1.;
    let mut s = Session {
        master: 1.,
        tracks: vec![t],
        ..Session::default()
    };
    let m = Modulator::new(Kind::Slice, Home::Instrument);
    let all = modulation::all_mut(&mut s, TRACK).context("no track")?;
    let id = all.add(m)?;
    for (p, by) in to {
        assign(&mut s, TRACK, id, 1, p, *by)?;
    }
    Ok(s)
}

/// A slice with a value sounds as every slice does that has it, whatever the
/// others have, and in each way to choose one.
#[test]
fn each_note_gets_the_values_of_its_slice() -> Result<()> {
    let to = [
        (Param::Voice(Place::Tune), 0.05),
        (Param::Voice(Place::Pan), 0.5),
    ];
    let values = [0.5, 0., -0.75, 1.];
    for (i, v) in values.into_iter().enumerate() {
        // The lowest key plays the first slice.
        let key = i as u8;
        let mine = render(&song(zone(Pick::Key, values), &[key], &to)?)?;
        let all = render(&song(zone(Pick::Key, [v; 4]), &[key], &to)?)?;
        same(&mine, &all);
        assert!(mine.iter().any(|x| x.abs() > 0.02));
        let none = render(&song(zone(Pick::Key, [0.; 4]), &[key], &to)?)?;
        assert_eq!(super::apart(&mine, &none) > 1e-3, v != 0., "slice {i}");
    }
    // The whole zone goes by its first slice.
    let mine = render(&song(zone(Pick::Whole, values), &[60], &to)?)?;
    same(
        &mine,
        &render(&song(zone(Pick::Whole, [0.5; 4]), &[60], &to)?)?,
    );
    // Backwards the last slice is heard first, and keeps what is its own.
    let turned = |values| {
        let mut z = zone(Pick::Key, values);
        z.turned = true;
        song(z, &[0], &to)
    };
    same(&render(&turned(values)?)?, &render(&turned([1.; 4])?)?);
    Ok(())
}
/// The knob for slices may be moved by a modulator as well. The note goes by
/// the slice that it really plays.
#[test]
fn a_knob_that_is_moved_brings_its_slice_and_the_values_of_it() -> Result<()> {
    let to = [(Param::Voice(Place::Tune), 0.05)];
    let moved = |values| -> Result<Session> {
        let mut s = song(zone(Pick::Knob, values), &[60], &to)?;
        let knob = Param::Patch {
            kind: I::Sampler,
            id: "slices.place".into(),
        };
        let mut m = Modulator::new(Kind::Macro, Home::Instrument);
        m.params[0] = 1.;
        let id = modulation::all_mut(&mut s, TRACK)
            .context("no track")?
            .add(m)?;
        assign(&mut s, TRACK, id, 0, &knob, 1.)?;
        Ok(s)
    };
    let mine = render(&moved([0.5, 0., -0.75, 1.])?)?;
    same(&mine, &render(&moved([1.; 4])?)?);
    assert!(super::apart(&mine, &render(&moved([0.5; 4])?)?) > 1e-3);
    Ok(())
}
/// In turn and by chance, on any number of threads, live, in a file and after
/// it was saved, without allocating.
#[test]
fn slice_values_are_the_same_everywhere() -> Result<()> {
    let to = [
        (Param::Voice(Place::Tune), 0.05),
        (Param::Voice(Place::Pan), 0.5),
    ];
    for pick in [Pick::Turn, Pick::Random, Pick::Knob] {
        let s = song(
            zone(pick, [0.5, 0., -0.75, 1.]),
            &[60, 62, 60, 65, 60, 62],
            &to,
        )?;
        depth::everywhere(&s, pick.name())?;
    }
    Ok(())
}

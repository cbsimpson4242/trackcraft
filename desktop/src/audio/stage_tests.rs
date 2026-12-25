// SPDX-License-Identifier: GPL-3.0-or-later
//! Projects as each earlier stage of the program wrote them. They open, are
//! saved again byte for byte, and sound as that stage played them.
//!
//! The edit lists and every 151st sample of the mix were written by those
//! builds. The audio beside them is made here. Alpha 7 has its own test in
//! `device_tests`.
use super::*;
use std::fs;
use tempfile::tempdir;

const FRAMES: u32 = 38_400;
/// The audio of a track, by a number of its own.
fn media(i: u32) -> Result<Vec<u8>> {
    let mut wav = std::io::Cursor::new(vec![]);
    let mut w = WavWriter::new(&mut wav, session::spec())?;
    for n in 0..FRAMES {
        let v = ((n * (i + 3)) % 200) as f32 / 400. - 0.25;
        w.write_sample(v)?;
        w.write_sample(-v / 2.)?;
    }
    w.finalize()?;
    Ok(wav.into_inner())
}
/// The whole file, from its edit list and the numbers of its tracks.
fn file(header: &[u8], tracks: &[u32]) -> Result<Vec<u8>> {
    let mut file = b"TCSTUD01".to_vec();
    file.extend((header.len() as u64).to_le_bytes());
    file.extend(header);
    for &i in tracks {
        file.extend(media(i)?);
    }
    Ok(file)
}
/// Open it, save it again, and compare it with what its stage played.
fn check(header: &[u8], mix: &[u8], tracks: &[u32], close: f32) -> Result<Session> {
    let file = file(header, tracks)?;
    let dir = tempdir()?;
    let (old, again) = (dir.path().join("old.tcs"), dir.path().join("again.tcs"));
    fs::write(&old, &file)?;
    let s = Session::open(&old)?;
    s.save(&again, false)?;
    assert!(fs::read(&again)? == file, "saved again it is another file");
    let mix: Vec<f32> = serde_json::from_slice(mix)?;
    let now = super::tests::render(&s)?;
    let some: Vec<f32> = now.into_iter().step_by(151).collect();
    assert_eq!(some.len(), mix.len());
    let worst = some.iter().zip(&mix).map(|(a, b)| (a - b).abs());
    let worst = worst.fold(0f32, f32::max);
    println!("differs by up to {worst:e}");
    assert!(worst <= close, "sounds different by {worst}");
    Ok(s)
}

#[test]
fn a_project_with_a_launcher_curves_and_instruments_is_unchanged() -> Result<()> {
    let s = check(
        include_bytes!("fixtures/launcher-header.json"),
        include_bytes!("fixtures/launcher-mix.json"),
        &[0, 1, 2],
        1e-6,
    )?;
    assert!(s.tracks[0].lane.slot(0).is_some() && !s.tracks[0].lane.curves.is_empty());
    assert!(s.folders.is_empty() && s.mappings.is_empty());
    Ok(())
}
#[test]
fn a_project_with_every_device_and_module_is_unchanged() -> Result<()> {
    let s = check(
        include_bytes!("fixtures/devices-header.json"),
        include_bytes!("fixtures/devices-mix.json"),
        &[0, 1, 2, 4, 5, 6, 7, 8, 9, 10],
        1e-6,
    )?;
    let racks = s.tracks[3..].iter().map(|t| &t.lane.sound);
    let kinds: Vec<_> = racks
        .flat_map(|p| (0..p.len()).filter_map(|i| Some(p.module(i)?.kind)))
        .collect();
    // All that came after the first ten.
    assert!(sound::Kind::ALL[10..].iter().all(|k| kinds.contains(k)));
    assert!(s.tracks[2].lane.modular.nodes.len() > modular::Kind::ALL.len());
    Ok(())
}
#[test]
fn a_project_with_note_curves_mappings_and_midi_ports_is_unchanged() -> Result<()> {
    let s = check(
        include_bytes!("fixtures/control-header.json"),
        include_bytes!("fixtures/control-mix.json"),
        &[0, 1, 2, 7],
        // The level of a patch's voices glides between the points of a curve
        // since, where it went in steps.
        1e-3,
    )?;
    assert_eq!(s.mappings.len(), 2);
    let notes = &s.tracks[1].lane.sequence.as_ref().unwrap().notes;
    assert!(!notes[0].expression.curves.is_empty());
    assert!(s.tracks[3].lane.midi.output.is_some());
    assert!(!s.tracks[2].lane.modular.remotes.is_empty());
    Ok(())
}
#[test]
fn a_project_with_folders_markers_and_notes_about_it_is_unchanged() -> Result<()> {
    let s = check(
        include_bytes!("fixtures/shell-header.json"),
        include_bytes!("fixtures/shell-mix.json"),
        &[0, 1, 2],
        1e-6,
    )?;
    assert_eq!((s.folders.len(), s.cues.len()), (2, 1));
    assert_eq!(s.info.title, "A title");
    assert_eq!(s.tracks[0].lane.look.color, 2);
    Ok(())
}

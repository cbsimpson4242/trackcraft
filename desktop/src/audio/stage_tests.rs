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
/// The files of all stages.
pub(crate) fn files() -> Result<Vec<(&'static str, Vec<u8>)>> {
    let many = [0, 1, 2, 4, 5, 6, 7, 8, 9, 10];
    macro_rules! header {
        ($name:literal) => {
            &include_bytes!(concat!("fixtures/", $name, "-header.json"))[..]
        };
    }
    let all: [(_, _, &[u32]); 10] = [
        ("launcher", header!("launcher"), &[0, 1, 2]),
        ("devices", header!("devices"), &many),
        ("control", header!("control"), &[0, 1, 2, 7]),
        ("shell", header!("shell"), &[0, 1, 2]),
        ("exchange", header!("exchange"), &[0, 1, 2]),
        ("engine", header!("engine"), &[0, 1, 2, 3, 4]),
        ("modulators", header!("modulators"), &[0, 1, 2]),
        ("keys", header!("keys"), &[0, 1, 2]),
        (
            "more-devices",
            header!("more-devices"),
            &[0, 1, 2, 3, 4, 5, 6],
        ),
        ("note-patches", header!("note-patches"), &[0, 1, 2]),
    ];
    let made = all.map(|(name, header, tracks)| Ok((name, file(header, tracks)?)));
    made.into_iter().collect()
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
    // All that came after the first ten, up to that build.
    let known = |k: &&sound::Kind| **k as usize <= sound::Kind::Vector as usize;
    let mut then = sound::Kind::ALL[10..].iter().filter(known);
    assert!(then.all(|k| kinds.contains(k)));
    // As many as there were then: the second part begins with this one.
    assert!(s.tracks[2].lane.modular.nodes.len() > modular::Kind::Trio as usize);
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
#[test]
fn a_project_that_was_imported_is_unchanged() -> Result<()> {
    let s = check(
        include_bytes!("fixtures/exchange-header.json"),
        include_bytes!("fixtures/exchange-mix.json"),
        &[0, 1, 2],
        1e-6,
    )?;
    let q = s.tracks[1].lane.sequence.as_ref().unwrap();
    assert_eq!(q.program, Some(33));
    // It waits for the user to find it, with all its settings.
    let p = s.tracks[0].lane.plugin.as_ref().unwrap();
    assert!(!p.approved() && s.tracks[0].lane.bypass && p.params().len() == 1);
    assert!(s.tracks[2].lane.clips[0].silent && !s.tracks[2].lane.is_blank());
    Ok(())
}
/// Written by the first build that mixes on several cores.
#[test]
fn a_project_with_groups_buses_and_keys_is_unchanged() -> Result<()> {
    let s = check(
        include_bytes!("fixtures/engine-header.json"),
        include_bytes!("fixtures/engine-mix.json"),
        &[0, 1, 2, 3, 4],
        1e-6,
    )?;
    assert_eq!(s.routing.buses.len(), 2);
    assert!(s.tracks[0].lane.bus && s.tracks[1].lane.duck);
    assert!(graph_tests::assert_same(&s, 1, FRAMES as usize, 1)?);
    Ok(())
}
#[test]
fn a_project_with_every_kind_of_modulator_is_unchanged() -> Result<()> {
    let s = check(
        include_bytes!("fixtures/modulators-header.json"),
        include_bytes!("fixtures/modulators-mix.json"),
        &[0, 1, 2],
        1e-6,
    )?;
    let kinds = |i: usize| s.tracks[i].lane.modulation.list.len();
    // All of the first sixteen kinds, one of them twice.
    assert_eq!((kinds(0), kinds(1)), (10, 7));
    assert_eq!(s.routing.buses[0].modulation.list.len(), 2);
    assert!(graph_tests::assert_same(&s, 1, FRAMES as usize, 1)?);
    Ok(())
}
/// Written by the build that gave projects a key.
#[test]
fn a_project_with_a_key_that_changes_is_unchanged() -> Result<()> {
    let s = check(
        include_bytes!("fixtures/keys-header.json"),
        include_bytes!("fixtures/keys-mix.json"),
        &[0, 1, 2],
        1e-6,
    )?;
    assert_eq!(s.tonal.marks.len(), 3);
    let notes = &s.tracks[0].lane.sequence.as_ref().unwrap().notes;
    assert_eq!(
        notes.iter().filter(|n| n.expression.lift.is_some()).count(),
        4
    );
    assert!(graph_tests::assert_same(&s, 1, FRAMES as usize, 1)?);
    Ok(())
}
/// The twelve sound devices from the tuner on, and the eleven note effects from
/// Bend in on, one of which listens to another track.
#[test]
fn a_project_with_the_second_set_of_devices_is_unchanged() -> Result<()> {
    use session::notefx;
    let s = check(
        include_bytes!("fixtures/more-devices-header.json"),
        include_bytes!("fixtures/more-devices-mix.json"),
        &[0, 1, 2, 3, 4, 5, 6],
        1e-6,
    )?;
    let racks = s.tracks.iter().map(|t| &t.lane.sound);
    let sounds: Vec<_> = racks.flat_map(|p| &p.modules).map(|m| m.kind).collect();
    let mut second = sound::Kind::ALL.to_vec();
    second.retain(|k| (sound::Kind::Tuner as usize..).contains(&(*k as usize)));
    second.retain(|k| *k as usize <= sound::Kind::BandSplit as usize);
    assert_eq!(second.len(), 12);
    assert!(second.iter().all(|k| sounds.contains(k)));
    let chains = s.tracks.iter().flat_map(|t| &t.lane.sequence);
    let notes: Vec<_> = chains.flat_map(|q| &q.fx.0).map(|d| d.kind).collect();
    let second = &notefx::Kind::ALL[13..24];
    assert_eq!(second[0], notefx::Kind::Bend);
    assert_eq!(second[10], notefx::Kind::ChannelMap);
    assert!(second.iter().all(|k| notes.contains(k)));
    assert!(graph_tests::assert_same(&s, 1, FRAMES as usize, 1)?);
    Ok(())
}
/// The 105 modules of the second part, texts and frames on the canvas, and
/// patches among the note effects.
#[test]
fn a_project_with_the_second_part_of_the_modules_is_unchanged() -> Result<()> {
    use modular::Kind;
    let s = check(
        include_bytes!("fixtures/note-patches-header.json"),
        include_bytes!("fixtures/note-patches-mix.json"),
        &[0, 1, 2],
        1e-6,
    )?;
    let p = &s.tracks[0].lane.modular;
    let part = &Kind::ALL[Kind::Trio as usize..][..105];
    assert!(part.iter().all(|k| p.nodes.iter().any(|n| n.kind == *k)));
    assert_eq!((p.remarks.len(), p.regions.len()), (1, 1));
    let chains = s.tracks.iter().flat_map(|t| &t.lane.sequence);
    let patches = chains.flat_map(|q| &q.fx.0).filter(|d| d.patch.is_some());
    assert_eq!(patches.count(), 3);
    assert!(graph_tests::assert_same(&s, 1, FRAMES as usize, 1)?);
    Ok(())
}

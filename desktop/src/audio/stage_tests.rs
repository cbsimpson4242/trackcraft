// SPDX-License-Identifier: GPL-3.0-or-later
//! Projects as each earlier stage of the program wrote them. They open, are
//! saved again byte for byte, and sound as that stage played them.
//!
//! The edit lists and every 151st sample of the mix were written by those
//! builds. The audio beside them is made here. Alpha 7 has its own test in
//! `device_tests`.
use super::{same_tests::Again, *};
use std::fs;
use tempfile::tempdir;

#[path = "stage_tests/deeper.rs"]
mod deeper;
#[path = "stage_tests/drawn.rs"]
pub(crate) mod drawn;
#[path = "stage_tests/gear.rs"]
mod gear;
#[path = "stage_tests/joint.rs"]
mod joint;
#[path = "stage_tests/tools.rs"]
mod tools;

const FRAMES: u32 = 38_400;
/// Audio that a comp has put behind that of a track, as the stretches of it
/// that it plays. `REST` is silence. The first number stands for the track.
type Comp = (u32, u32, &'static [(u32, u32)]);
const REST: u32 = u32::MAX;
const COMPS: [Comp; 9] = [
    (
        100,
        0,
        &[
            (24_000, 3_000),
            (3_000, 4_000),
            (REST, 2_000),
            (33_000, 3_000),
        ],
    ),
    (101, 1, &[(0, 20_000), (6_000, 12_000), (32_000, 6_400)]),
    // What bounces have put there: a clip, two joined ones and a slot.
    (
        104,
        0,
        &[
            (5_000, 8_000),
            (20_000, 3_000),
            (REST, 2_000),
            (30_000, 5_000),
            (2_000, 6_000),
        ],
    ),
    // Two that were joined and a slot, and marked time.
    (
        105,
        1,
        &[
            (4_000, 7_000),
            (REST, 2_000),
            (30_000, 5_000),
            (12_000, 8_000),
        ],
    ),
    (106, 2, &[(6_000, 8_000)]),
    // Stretched and tuned events of a clip, and two takes with one more.
    (111, 0, &[(500, 23_800)]),
    (112, 1, &[(700, 46_480)]),
    // Two events that were stretched.
    (113, 0, &[(600, 19_920)]),
    // One stretched event of a clip that was cut.
    (114, 0, &[(0, 18_000)]),
];
/// A track that has nothing but what was bounced to it: its number, the track
/// that comes from, and the parts.
const ALONE: Comp = (107, 0, &[(2_000, 9_000), (500, 12_000)]);
/// Tracks that are silent for so many frames, as notes may be printed.
const SILENT: [(u32, u32); 5] = [
    (102, 192_000),
    (103, 96_000),
    (108, 10_240),
    (109, 38_400 * 8),
    (110, 38_400),
];
/// The tracks of what the last build of each line wrote.
const MAIN: [u32; 11] = [0, 103, 2, 3, 100, 101, 102, 0, 1, 2, 3];
const VOICES: [u32; 10] = [0, 1, 0, 1, 2, 0, 1, 2, 5, 6];
/// Three tracks, and behind them the sample that the first one strikes.
const NESTED: [u32; 4] = [0, 103, 103, 4];
const CANVAS: [u32; 13] = [0, 1, 2, 0, 1, 2, 3, 4, 5, 6, 0, 1, 2];
const TOGETHER: [u32; 6] = [0, 1, 103, 103, 103, 5];
const BOUNCED: [u32; 5] = [0, 107, 105, 106, 108];
const PARTS: [u32; 6] = [0, 1, 103, 103, 103, 103];
/// The audio of a track, by a number of its own.
fn media(i: u32) -> Result<Vec<u8>> {
    let mut wav = std::io::Cursor::new(vec![]);
    let mut w = WavWriter::new(&mut wav, session::spec())?;
    let comp = COMPS.iter().find(|c| c.0 == i);
    let silent = SILENT.iter().find(|s| s.0 == i);
    let comp = comp.or((i == ALONE.0).then_some(&ALONE));
    let own = match silent {
        Some(s) => (REST, s.1),
        None => (0, if i == ALONE.0 { 0 } else { FRAMES }),
    };
    let i = comp.map_or(i, |c| c.1);
    let more = comp.map_or(&[][..], |c| c.2);
    for &(from, len) in [own].iter().chain(more) {
        for n in 0..len {
            let v = match from {
                REST => 0.,
                from => (((from + n) * (i + 3)) % 200) as f32 / 400. - 0.25,
            };
            w.write_sample(v)?;
            w.write_sample(if from == REST { 0. } else { -v / 2. })?;
        }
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
    let all: [(_, _, &[u32]); 44] = [
        ("launcher", header!("launcher"), &[0, 1, 2]),
        ("devices", header!("devices"), &many),
        ("control", header!("control"), &[0, 1, 2, 7]),
        ("shell", header!("shell"), &[0, 1, 2]),
        ("exchange", header!("exchange"), &[0, 1, 2]),
        ("engine", header!("engine"), &[0, 1, 2, 3, 4]),
        ("modulators", header!("modulators"), &[0, 1, 2]),
        ("daily", header!("daily"), &[0, 1, 2, 3]),
        ("takes", header!("takes"), &[100, 101, 102]),
        ("plugins", header!("plugins"), &[0, 103, 2, 3]),
        ("sampler", header!("sampler"), &[0, 1, 2, 5, 6]),
        ("movers", header!("movers"), &[0, 1]),
        ("keys", header!("keys"), &[0, 1, 2]),
        (
            "more-devices",
            header!("more-devices"),
            &[0, 1, 2, 3, 4, 5, 6],
        ),
        ("note-patches", header!("note-patches"), &[0, 1, 2]),
        ("line-main", header!("line-main"), &MAIN),
        ("line-voices", header!("line-voices"), &VOICES),
        ("line-canvas", header!("line-canvas"), &CANVAS),
        ("together", header!("together"), &TOGETHER),
        ("tempo", header!("tempo"), &[0, 1, 102]),
        ("cues", header!("cues"), &[0, 1, 2, 3, 4]),
        ("bounces", header!("bounces"), &[104, 1, 1, 2]),
        ("bounced", header!("bounced"), &BOUNCED),
        ("outside", header!("outside"), &[0, 1, 2]),
        ("merged", header!("merged"), &[0, 1, 102]),
        ("deeper", header!("deeper"), &[0, 1, 2, 3, 4, 5, 7, 8, 5, 6]),
        ("containers", header!("containers"), &NESTED),
        ("line-nested", header!("line-nested"), &NESTED),
        ("parts", header!("parts"), &PARTS),
        ("stacked-layers", header!("stacked-layers"), &[0, 103]),
        ("asleep", header!("asleep"), &[0, 103]),
        ("effects", header!("effects"), &[0, 1, 2, 3, 4, 5, 6]),
        ("lanes", header!("lanes"), &[0, 1, 2]),
        ("guests", header!("guests"), &[0, 103, 2]),
        ("parameters", header!("parameters"), &[0, 103, 2]),
        ("clips", header!("clips"), &[109, 110, 2]),
        ("events", header!("events"), &[111, 112, 2, 1]),
        ("rounds", header!("rounds"), &[109, 2]),
        ("joint", header!("joint"), &joint::TRACKS),
        ("drawn", header!("drawn"), &drawn::TRACKS),
        ("gear", header!("gear"), &gear::TRACKS),
        ("acts", header!("acts"), &[113, 103]),
        ("layers", header!("layers"), &[113, 103]),
        ("tools", header!("tools"), &tools::TRACKS),
    ];
    let made = all.map(|(name, header, tracks)| Ok((name, file(header, tracks)?)));
    made.into_iter().collect()
}
/// The whole file, from its edit list and the numbers of its tracks.
pub(super) fn file(header: &[u8], tracks: &[u32]) -> Result<Vec<u8>> {
    // Clips with notes of their own came with the second form of the file, and
    // clips that hold several events with the third. The fifth has operators on
    // events, curves that they and notes carry, and more ways to stretch.
    let has = |word: &[u8]| header.windows(word.len()).any(|x| x == word);
    let acts = [&b"\"carry\""[..], b"\"cycle\"", b"\"cutting\"", b"\"number\"", b"\"stretching\"", b"\"Over\"", b"\"blocks\"", b"\"sweeps\""];
    let mut file = match () {
        _ if acts.into_iter().any(has) => *b"TCSTUD05",
        _ if has(b"\"reel\"") => *b"TCSTUD03",
        _ if has(b"\"phrases\"") => *b"TCSTUD02",
        _ => *b"TCSTUD01",
    }
    .to_vec();
    file.extend((header.len() as u64).to_le_bytes());
    file.extend(header);
    for &i in tracks {
        file.extend(media(i)?);
    }
    // Long states of plug-ins stand behind the audio.
    let list: serde_json::Value = serde_json::from_slice(header)?;
    for size in list["states"].as_array().into_iter().flatten() {
        let size = size.as_u64().context("no size")?;
        file.extend((0..size as u32).map(|i| (i * 7 % 251) as u8));
    }
    Ok(file)
}
/// What is kept of a mix.
fn some(mix: Vec<f32>) -> Vec<f32> {
    mix.into_iter().step_by(151).collect()
}
/// Plays the projects of all stages once more and writes what they are now. The
/// one that plays differently on purpose stays as its stage left it.
#[test]
#[ignore = "writes the reference"]
fn write_the_stage_sounds_again() -> Result<()> {
    let Some(mut again) = Again::new() else {
        return Ok(());
    };
    let _dir = plugins::tests::setup();
    let fixtures = concat!(env!("CARGO_MANIFEST_DIR"), "/../desktop/src/audio/fixtures");
    let dir = tempdir()?;
    let path = dir.path().join("project.tcs");
    for (name, bytes) in files()? {
        if name == "control" {
            continue;
        }
        let file = format!("{name}-mix.json");
        let mut kept: Vec<f32> =
            serde_json::from_slice(&fs::read(Path::new(fixtures).join(&file))?)?;
        fs::write(&path, bytes)?;
        let now = some(super::tests::render(&Session::open(&path)?)?);
        again.take(&format!("project {name}"), &mut kept, now);
        again.keep(&file, &serde_json::to_string(&kept)?);
    }
    again.tell("the projects of all stages");
    Ok(())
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
    let some = some(now);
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
        0.,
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
        0.,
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
        0.,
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
        0.,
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
        0.,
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
        0.,
    )?;
    let kinds = |i: usize| s.tracks[i].lane.modulation.list.len();
    // All of the first sixteen kinds, one of them twice.
    assert_eq!((kinds(0), kinds(1)), (10, 7));
    assert_eq!(s.routing.buses[0].modulation.list.len(), 2);
    assert!(graph_tests::assert_same(&s, 1, FRAMES as usize, 1)?);
    Ok(())
}
/// Written by the build that brought settings, themes and real saving.
#[test]
fn a_project_with_strips_that_solos_spare_is_unchanged() -> Result<()> {
    let s = check(
        include_bytes!("fixtures/daily-header.json"),
        include_bytes!("fixtures/daily-mix.json"),
        &[0, 1, 2, 3],
        0.,
    )?;
    assert!(s.tracks[2].lane.solo && s.tracks[3].lane.routing.safe);
    assert!(s.routing.buses.iter().all(|b| b.safe));
    assert!(graph_tests::assert_same(&s, 1, FRAMES as usize, 1)?);
    Ok(())
}
/// Written by the build that brought takes.
#[test]
fn a_project_with_takes_and_comps_is_unchanged() -> Result<()> {
    use session::takes::{Input, Monitor, Place};
    let s = check(
        include_bytes!("fixtures/takes-header.json"),
        include_bytes!("fixtures/takes-mix.json"),
        &[100, 101, 102],
        0.,
    )?;
    let t = s.takes(0, Place::Clip(0))?;
    assert_eq!((t.takes.len(), t.comp.len()), (3, 4));
    assert!(s.takes(1, Place::Clip(0))?.flat);
    assert_eq!(s.takes(2, Place::Clip(0))?.takes.len(), 2);
    let l = &s.tracks[0].lane;
    assert_eq!(
        (l.record.input, l.record.monitor),
        (Input::Mono(2), Monitor::On)
    );
    assert!(graph_tests::assert_same(&s, 1, FRAMES as usize, 1)?);
    Ok(())
}
/// Written by the build that brought plug-ins anywhere in the chain. None of
/// them is approved, so all are off.
#[test]
fn a_project_with_plugins_anywhere_is_unchanged() -> Result<()> {
    let _dir = tempdir()?;
    plugins::use_config(_dir.path());
    let s = check(
        include_bytes!("fixtures/plugins-header.json"),
        include_bytes!("fixtures/plugins-mix.json"),
        &[0, 103, 2, 3],
        0.,
    )?;
    let seats = s.seats();
    assert!(seats.len() == 4 && seats.iter().all(|x| !x.1 && !x.2.approved()));
    let long = seats.iter().map(|x| x.2.state().bytes().unwrap().len());
    assert_eq!(long.max(), Some(300_000));
    assert_eq!((s.feeder(2), s.routing.main), (Some((1, 0)), 1));
    assert!(graph_tests::assert_same(&s, 1, FRAMES as usize, 1)?);
    Ok(())
}
/// Written by the first build whose sampler plays zones in five ways, with a
/// kit and a track of synthesised drum voices beside it.
#[test]
fn a_project_with_every_way_of_the_sampler_and_drum_voices_is_unchanged() -> Result<()> {
    use instruments::Kind;
    let s = check(
        include_bytes!("fixtures/sampler-header.json"),
        include_bytes!("fixtures/sampler-mix.json"),
        &[0, 1, 2, 5, 6],
        0.,
    )?;
    let patch = |i: usize| s.tracks[i].lane.sequence.as_ref().unwrap().patch.as_deref();
    let [ways, kit, drum] = [0, 1, 2].map(|i| patch(i).unwrap());
    let has = |w: &instruments::Way| ways.zones.iter().any(|z| z.way == *w);
    // All that there were then.
    assert_eq!(instruments::Way::ALL[5], instruments::Way::Stretched);
    assert!(instruments::Way::ALL[..5].iter().all(has));
    assert!(
        (0..instruments::PADS)
            .filter(|i| kit.pad_model(*i) > 0)
            .count()
            > 6
    );
    assert_eq!(drum.kind, Kind::Drum);
    assert!(graph_tests::assert_same(&s, 1, FRAMES as usize, 1)?);
    Ok(())
}
/// Written by the first build with knobs of the project and sounds that move
/// voices on every frame.
#[test]
fn a_project_with_later_modulators_and_its_own_knobs_is_unchanged() -> Result<()> {
    let s = check(
        include_bytes!("fixtures/movers-header.json"),
        include_bytes!("fixtures/movers-mix.json"),
        &[0, 1],
        0.,
    )?;
    let list = &s.tracks[0].lane.modulation.list;
    let has = |k: &modulation::Kind| list.iter().any(|m| m.kind == *k);
    // All that there were then.
    assert_eq!(modulation::Kind::ALL[42], modulation::Kind::Offered);
    assert!(modulation::Kind::ALL[..42].iter().all(has));
    assert_eq!(s.globals.name(3), "Weight");
    assert_eq!(s.globals.curves.len(), 1);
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
        0.,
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
        0.,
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
        0.,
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
/// Three lines of work went on side by side for a while. These were written by
/// the last build of each before they came together, from the projects of its
/// own stages in one, with a curve and a modulator more on every track.
#[test]
fn projects_of_three_lines_that_came_together_are_unchanged() -> Result<()> {
    macro_rules! check {
        ($name:literal, $tracks:expr) => {
            check(
                include_bytes!(concat!("fixtures/", $name, "-header.json")),
                include_bytes!(concat!("fixtures/", $name, "-mix.json")),
                &$tracks,
                0.,
            )
            .context($name)?
        };
    }
    let main = check!("line-main", MAIN);
    assert!(main.seats().len() > 1);
    assert!(main.tracks.iter().any(|t| t.lane.routing.safe));
    let mut clips = main.tracks.iter().flat_map(|t| &t.lane.clips);
    assert!(clips.any(|c| c.takes.is_some()));
    let voices = check!("line-voices", VOICES);
    assert_eq!(voices.globals.name(5), "Last");
    let patches = voices.tracks.iter().flat_map(|t| &t.lane.sequence);
    let ways = patches.flat_map(|q| &q.patch).flat_map(|p| &p.zones);
    assert!(ways.map(|z| z.way as usize).max() >= Some(4));
    let canvas = check!("line-canvas", CANVAS);
    assert_eq!(canvas.tonal.marks.len(), 3);
    let nodes = canvas.tracks.iter().flat_map(|t| &t.lane.modular.nodes);
    assert!(nodes.count() > 100);
    for s in [&main, &voices, &canvas] {
        let moved =
            |t: &session::Track| !t.lane.curves.is_empty() && !t.lane.modulation.list.is_empty();
        assert!(s.tracks.iter().filter(|t| moved(t)).count() > 5);
        assert!(graph_tests::assert_same(s, 1, FRAMES as usize, 1)?);
    }
    Ok(())
}
/// Written by the last build of the three lines in one: a sampler, a kit and an
/// organ with note effects, every kind of modulator, a key that changes and a
/// project knob that moves.
#[test]
fn a_project_of_the_three_lines_in_one_is_unchanged() -> Result<()> {
    let s = check(
        include_bytes!("fixtures/together-header.json"),
        include_bytes!("fixtures/together-mix.json"),
        &TOGETHER,
        0.,
    )?;
    let moves = s.tracks.iter().map(|t| t.lane.modulation.list.len());
    assert!(moves.sum::<usize>() > 40);
    let fx = s.tracks.iter().flat_map(|t| &t.lane.sequence);
    assert!(fx.flat_map(|q| &q.fx.0).count() > 6);
    assert_eq!((s.tonal.marks.len(), s.globals.curves.len()), (1, 1));
    assert!(graph_tests::assert_same(&s, 1, FRAMES as usize, 1)?);
    Ok(())
}
/// Written by the build that brought tempo curves and meters.
#[test]
fn a_project_with_a_tempo_curve_and_meters_is_unchanged() -> Result<()> {
    let s = check(
        include_bytes!("fixtures/tempo-header.json"),
        include_bytes!("fixtures/tempo-mix.json"),
        &[0, 1, 102],
        0.,
    )?;
    let (points, meters) = (s.points(), s.meters());
    assert_eq!((points.len(), meters.len()), (4, 2));
    assert!(points[0].ramp && points[0].bpm == 101.25 && !points[2].ramp);
    assert_eq!((meters[1].over, meters[1].under), (7, 16));
    assert!(s.tracks[2].lane.clips[0].flow.is_some());
    assert!(graph_tests::assert_same(&s, 1, FRAMES as usize, 1)?);
    Ok(())
}
/// Written by the build that brought lanes with automation: every way between
/// two points, lanes of all sizes, a curve over the clips, curves that are off
/// and a track whose curves are not read.
#[test]
fn a_project_with_lanes_and_bent_curves_is_unchanged() -> Result<()> {
    let s = check(
        include_bytes!("fixtures/lanes-header.json"),
        include_bytes!("fixtures/lanes-mix.json"),
        &[0, 1, 2],
        0.,
    )?;
    use automation::{Owner, Param, Shape};
    let first = s.shelf(Owner::Track(0));
    assert_eq!((first.rows.len(), first.off.len()), (4, 1));
    assert!(first.rows[1].folded && first.rows[2].height == 116);
    assert_eq!(first.cover, Some(Param::Volume));
    assert!(s.shelf(Owner::Track(1)).deaf && s.shelf(Owner::Track(2)).shut);
    assert!(!s.reads(Owner::Track(0), &Param::Mute) && s.reads(Owner::Track(0), &Param::Volume));
    assert_eq!((s.strands.follow, s.strands.tempo), (true, Some(true)));
    let ways = s.tracks[0].lane.curves.iter().flat_map(|c| &c.points);
    let bent = |p: &&automation::Point| matches!(p.shape, Shape::Smooth(..));
    assert!(ways.filter(bent).count() > 4);
    assert!(graph_tests::assert_same(&s, 1, FRAMES as usize, 1)?);
    Ok(())
}
/// Written by the build that brought the cue, the crossfader, next actions
/// of scenes, comments, and tracks, devices and clips that are deactivated.
#[test]
fn a_project_with_cues_a_crossfader_and_deactivated_parts_is_unchanged() -> Result<()> {
    let s = check(
        include_bytes!("fixtures/cues-header.json"),
        include_bytes!("fixtures/cues-mix.json"),
        &[0, 1, 2, 3, 4],
        0.,
    )?;
    let m = &s.routing.master;
    assert_eq!(
        (m.law, m.blend, m.curves.len()),
        (master::Law::Linear, 0.25, 1)
    );
    let l = |i: usize| &s.tracks[i].lane;
    assert!(l(1).routing.cue && l(1).chain[1].off && l(1).sound.modules[1].off);
    assert!(l(2).rest.track && l(3).rest.patch && l(3).clips[1].off);
    assert!(s.routing.buses[0].cue && s.routing.buses[1].off);
    assert_eq!(l(0).comment, "Louder\nin the chorus");
    assert_eq!(
        (l(0).clips[0].comment.as_str(), s.launcher.seed),
        ("First take", 9)
    );
    assert!(s.scene(0).follow.is_some() && l(0).slot(0).unwrap().cue().grid);
    Ok(())
}
/// Written by the build that brought the page for bounces, and with what is on
/// it: clips on a new track, clips joined, a slot and marked time in their
/// place, and a recording of the master.
#[test]
fn a_project_bounced_from_the_page_is_unchanged() -> Result<()> {
    let s = check(
        include_bytes!("fixtures/bounced-header.json"),
        include_bytes!("fixtures/bounced-mix.json"),
        &BOUNCED,
        0.,
    )?;
    let l = |i: usize| &s.tracks[i].lane;
    let silent: Vec<_> = l(0).clips.iter().map(|c| c.silent).collect();
    assert_eq!(silent, [true, false, true]);
    assert!(l(1).name.ends_with("(audio)") && l(1).clips.len() == 2);
    assert_eq!((l(2).clips.len(), l(3).clips.len()), (2, 3));
    let slot = l(2).slot(1).context("slot")?;
    assert!(slot.cue().looped && slot.cue().name == "Riff");
    assert!(l(4).mute && l(4).clips[0].start == 4_000);
    assert!(graph_tests::assert_same(&s, 1, FRAMES as usize, 1)?);
    Ok(())
}
/// Written by the build that brought bounces: a clip and a slot that were
/// bounced where they are, two clips joined, and a track bounced to a new one.
#[test]
fn a_project_with_bounces_is_unchanged() -> Result<()> {
    let s = check(
        include_bytes!("fixtures/bounces-header.json"),
        include_bytes!("fixtures/bounces-mix.json"),
        &[104, 1, 1, 2],
        0.,
    )?;
    let l = &s.tracks[0].lane;
    assert_eq!((l.clips.len(), l.clips[1].len), (2, 10_000));
    assert!(l.slot(0).is_some_and(|c| c.cue().looped && c.len == 6_000));
    assert!(s.tracks[1].lane.mute && s.tracks[2].lane.name.ends_with("(audio)"));
    assert!(graph_tests::assert_same(&s, 1, FRAMES as usize, 1)?);
    Ok(())
}
/// Tracks and buses on connectors of the device, and hardware among devices.
#[test]
fn a_project_with_ports_and_hardware_is_unchanged() -> Result<()> {
    use io::Jack;
    use session::takes::Input;
    let s = check(
        include_bytes!("fixtures/outside-header.json"),
        include_bytes!("fixtures/outside-mix.json"),
        &[0, 1, 2],
        0.,
    )?;
    let port = routing::Output::Port;
    assert_eq!(s.tracks[0].lane.routing.output, port(Jack::Pair(2)));
    assert_eq!(s.routing.buses[0].output, port(Jack::Mono(63)));
    let inputs = s.tracks.iter().map(|t| t.lane.record.input);
    assert!(inputs.eq([Input::Pair(4), Input::None, Input::Mono(17)]));
    let spots = io::bay::spots(&s);
    assert_eq!(spots.len(), 3);
    let notes = &s.tracks[1].lane.sound.modules[0];
    assert_eq!(notes.kind, sound::Kind::HardwareSynth);
    assert_eq!(notes.port.as_deref(), Some("Some port"));
    assert_eq!(io::bay::needs(&s).len(), 3);
    assert!(graph_tests::assert_same(&s, 1, FRAMES as usize, 1)?);
    Ok(())
}
/// Written by the first build that had all of it: a tempo curve and meters, the
/// cue and the crossfader, a chain that came from a preset with one part
/// deactivated, hardware that is deactivated, and connectors of the device.
#[test]
fn a_project_with_all_that_came_together_later_is_unchanged() -> Result<()> {
    use io::Jack;
    let s = check(
        include_bytes!("fixtures/merged-header.json"),
        include_bytes!("fixtures/merged-mix.json"),
        &[0, 1, 102],
        0.,
    )?;
    let l = |i: usize| &s.tracks[i].lane;
    assert_eq!((s.points().len(), s.meters().len()), (4, 2));
    assert!(l(0).routing.cue && l(0).routing.side == Some(master::Side::A));
    assert_eq!(
        (s.routing.master.fade, l(2).routing.side),
        (0.4, Some(master::Side::B))
    );
    let modules = &l(0).sound.modules;
    assert!(modules.len() > 2 && modules[1].off);
    assert_eq!(modules.iter().filter(|m| m.off).count(), 1);
    let hardware = l(1).sound.modules.last().context("no device")?;
    assert_eq!(
        (hardware.kind, hardware.off),
        (sound::Kind::HardwareFx, true)
    );
    // It asks for no connector, so an export needs no hardware.
    assert!(io::bay::spots(&s).is_empty());
    assert_eq!(l(1).routing.output, routing::Output::Port(Jack::Pair(6)));
    assert_eq!(l(1).record.input, session::takes::Input::Mono(3));
    assert_eq!(l(2).comment, "Later in the bar");
    assert!(graph_tests::assert_same(&s, 1, FRAMES as usize, 1)?);
    Ok(())
}

/// Containers of instruments, sound devices and note effects in each other, with
/// chains of pads, a replacer, receivers of both kinds and places in devices.
/// Curves and modulators reach into them.
#[test]
fn a_project_with_devices_inside_devices_is_unchanged() -> Result<()> {
    use crate::audio::{automation::Param, sound::Kind as Fx};
    use session::{notefx::Kind as Note, rig::Kind};
    let s = check(
        include_bytes!("fixtures/containers-header.json"),
        include_bytes!("fixtures/containers-mix.json"),
        &NESTED,
        0.,
    )?;
    let lanes: Vec<_> = s.tracks.iter().flat_map(|t| t.lane.lanes()).collect();
    let rigs: Vec<_> = lanes.iter().filter_map(|l| l.rig.as_ref()).collect();
    for kind in Kind::ALL {
        assert!(rigs.iter().any(|r| r.kind == kind), "{kind:?}");
    }
    assert!(rigs.iter().any(|r| r.depth() == 2));
    let mut sounds = vec![];
    for p in lanes.iter().map(|l| &l.sound) {
        sounds.extend((0..p.len()).filter_map(|i| p.module(i)));
    }
    let more = [Fx::Receiver, Fx::DelayPlus, Fx::Reverb];
    for kind in Fx::ALL.into_iter().filter(|k| k.splits()).chain(more) {
        let one = sounds.iter().find(|m| m.kind == kind);
        // The oldest one that holds devices has fixtures of its own.
        assert!(one.is_some() || kind == Fx::Split, "{kind:?}");
        assert!(one.is_none_or(|m| kind == Fx::Receiver || !m.chains[0].is_empty()));
    }
    let mut notes = vec![];
    for q in lanes.iter().filter_map(|l| l.sequence.as_ref()) {
        notes.extend(q.fx.all().into_iter().map(|d| d.kind));
    }
    for kind in [
        Note::Group,
        Note::Layers,
        Note::Selector,
        Note::Layer,
        Note::Receiver,
    ] {
        assert!(notes.contains(&kind), "{kind:?}");
    }
    for t in &s.tracks {
        let inside =
            |p: &Param| matches!(p, Param::Within { .. } | Param::Rig(_) | Param::Edge { .. });
        assert!(t.lane.curves.iter().filter(|c| inside(&c.param)).count() > 2);
        let routes = t.lane.modulation.list.iter().flat_map(|m| &m.routes);
        assert!(routes.filter(|r| inside(&r.to)).count() > 1);
    }
    let deep = s.tracks[1].lane.within(&[1, 2]).context("no such chain")?;
    assert_eq!(deep.modulation.list.len(), 1);
    assert!(s.routing.buses.iter().any(|b| b.effects.len() > 3));
    Ok(())
}
/// The same after the browser, the audio page and those containers met:
/// hardware in chains and bands, a container that came from a preset, and a
/// receiver of a track with an output of its own.
#[test]
fn a_project_with_presets_and_hardware_in_containers_is_unchanged() -> Result<()> {
    use crate::audio::sound::Kind as Fx;
    use io::Jack;
    use session::rig::Kind;
    let s = check(
        include_bytes!("fixtures/line-nested-header.json"),
        include_bytes!("fixtures/line-nested-mix.json"),
        &NESTED,
        0.,
    )?;
    let far = routing::Output::Port(Jack::Pair(2));
    assert_eq!(s.tracks[0].lane.routing.output, far);
    let key = routing::Key::Track(s.tracks[0].lane.routing.id);
    let spots = io::bay::spots(&s);
    assert_eq!(spots.len(), 3);
    assert_eq!(spots.iter().filter(|x| !x.way.path().is_empty()).count(), 2);
    assert!(spots.iter().any(|x| x.notes.is_some()));
    let own = &s.tracks[0].lane.sound;
    let split = own.modules.iter().rfind(|m| m.kind == Fx::TwoWay);
    let low = &split.context("no split")?.chains[0][0];
    assert_eq!(low.kind, Fx::HardwareFx);
    let heard = |l: &session::Lane| {
        let all = (0..l.sound.len()).filter_map(|i| l.sound.module(i));
        all.into_iter()
            .any(|m| m.tap.as_ref().is_some_and(|t| t.key == key))
    };
    assert!(s.tracks[2].lane.lanes().into_iter().any(heard));
    // What a preset brought is the same as where it was saved.
    let kinds = |i: usize| -> Vec<Kind> {
        let lanes = s.tracks[i].lane.lanes();
        lanes
            .iter()
            .filter_map(|l| Some(l.rig.as_ref()?.kind))
            .collect()
    };
    assert!(
        kinds(2).ends_with(&kinds(1)),
        "{:?} {:?}",
        kinds(1),
        kinds(2)
    );
    assert!(graph_tests::assert_same(&s, 1, FRAMES as usize, 1)?);
    Ok(())
}
/// Written by the first build with synths of chosen parts, wavetables of the
/// project, combined oscillators and stacks of voices.
#[test]
fn a_project_with_chosen_parts_tables_and_stacks_is_unchanged() -> Result<()> {
    use instruments::Kind;
    let _dir = tempdir()?;
    plugins::use_config(_dir.path());
    let s = check(
        include_bytes!("fixtures/parts-header.json"),
        include_bytes!("fixtures/parts-mix.json"),
        &PARTS,
        0.,
    )?;
    let patch = |i: usize| s.tracks[i].lane.sequence.as_ref().unwrap().patch.as_deref();
    let [parts, tables, pairs] = [2, 3, 4].map(|i| patch(i).unwrap());
    assert_eq!(
        [parts.kind, tables.kind, pairs.kind],
        [Kind::Parts, Kind::Wavetable, Kind::Polysynth]
    );
    let stacks = [parts, tables, pairs].map(|p| p.get("stack.voices"));
    assert_eq!(stacks, [Some(4.), Some(2.), Some(1.)]);
    assert_eq!(pairs.get("pair.how"), Some(3.));
    // The long table stands behind the audio, and is as long as it was.
    let long = tables.waves[0].as_ref().unwrap();
    assert_eq!((long.size(), long.cycles()), (1024, 150));
    assert_eq!(s.waves().len(), 2);
    let p = s.tracks[5].lane.plugin.as_ref().unwrap();
    assert!(p.stack == 3 && p.has().moves_notes(7) && !p.approved());
    assert!(graph_tests::assert_same(&s, 1, FRAMES as usize, 1)?);
    Ok(())
}
/// Written by the first build with those synths and containers together: a
/// stacked synth of parts, a stacked one with wavetables and a synth that
/// became a patch, in the layers of one container.
#[test]
fn a_project_with_stacks_in_layers_is_unchanged() -> Result<()> {
    use instruments::{room, Kind};
    use session::rig;
    let s = check(
        include_bytes!("fixtures/stacked-layers-header.json"),
        include_bytes!("fixtures/stacked-layers-mix.json"),
        &[0, 103],
        0.,
    )?;
    let l = &s.tracks[1].lane;
    let r = l.rig.as_ref().context("no container")?;
    assert_eq!((r.kind, r.cells.len()), (rig::Kind::Layers, 3));
    let plays = |i: usize| {
        let q = r.cells[i].lane.sequence.as_ref();
        let p = q.and_then(|q| q.patch.as_ref()).unwrap();
        (p.kind, room(p).1)
    };
    assert_eq!(plays(0), (Kind::Parts, 4));
    assert_eq!(plays(1), (Kind::Wavetable, 4));
    assert!(r.cells[2].lane.modular.active());
    let into = l.modulation.list.iter().flat_map(|m| &m.routes);
    assert!(into.filter(|r| !r.to.split().0.path().is_empty()).count() > 1);
    assert!(!l.curves[0].param.split().0.path().is_empty());
    assert_eq!(s.waves().len(), 2);
    assert!(graph_tests::assert_same(&s, 1, FRAMES as usize, 1)?);
    Ok(())
}
/// Written by the first build that could deactivate parts of containers: a
/// layer with an echo on the beat in a band of a split, one in a layer of an
/// instrument, and a whole layer with its synth, along a ramp and a change of
/// meter, with a cue, a side of the crossfader and comments.
#[test]
fn a_project_with_deactivated_layers_is_unchanged() -> Result<()> {
    let s = check(
        include_bytes!("fixtures/asleep-header.json"),
        include_bytes!("fixtures/asleep-mix.json"),
        &[0, 103],
        0.,
    )?;
    assert_eq!((s.points().len(), s.meters().len()), (2, 2));
    assert!(s.points()[0].ramp && s.meters()[1].over == 5);
    let [a, b] = [0, 1].map(|i| &s.tracks[i].lane);
    assert!(a.routing.cue && b.routing.side == Some(master::Side::B));
    assert_eq!(a.comment, "Echo in the lows only");
    assert_eq!(s.info.comments, "Two parts, one of them asleep");
    let rests = |p: &sound::Patch| {
        let all = (0..p.len()).filter_map(|i| p.module(i));
        let off = all.filter(|m| m.off).map(|m| m.kind);
        off.collect::<Vec<_>>()
    };
    assert_eq!(
        rests(&a.sound),
        [sound::Kind::Layer, sound::Kind::DelayPlus]
    );
    let r = b.rig.as_ref().context("no container")?;
    assert_eq!(
        r.cells.iter().map(|c| c.off).collect::<Vec<_>>(),
        [false, true, false]
    );
    assert_eq!(rests(&r.cells[0].lane.sound), [sound::Kind::Layer]);
    assert!(graph_tests::assert_same(&s, 1, FRAMES as usize, 1)?);
    Ok(())
}
/// Devices of the second part of the collection, and what older ones got.
#[test]
fn a_project_with_deeper_devices_is_unchanged() -> Result<()> {
    let s = check(
        include_bytes!("fixtures/effects-header.json"),
        include_bytes!("fixtures/effects-mix.json"),
        &[0, 1, 2, 3, 4, 5, 6],
        0.,
    )?;
    let racks = s.tracks.iter().map(|t| &t.lane.sound);
    let all: Vec<_> = racks
        .flat_map(|p| (0..p.len()).filter_map(|i| p.module(i)))
        .collect();
    use sound::Kind;
    let new = [
        Kind::Blur,
        Kind::Offset,
        Kind::Clipper,
        Kind::Passive,
        Kind::Mids,
    ];
    assert!(new.iter().all(|k| all.iter().any(|m| m.kind == *k)));
    // Older devices with more settings than they had once.
    let more = |m: &&&sound::Module| {
        let mut all = m.params.iter().zip(m.kind.specs());
        all.any(|(v, s)| s.later && *v != s.default)
    };
    assert!(all.iter().filter(more).count() > 15);
    let spaces = all.iter().filter_map(|m| m.impulse.as_ref());
    assert_eq!(spaces.filter(|i| i.four()).count(), 1);
    assert!(graph_tests::assert_same(&s, 1, FRAMES as usize, 1)?);
    Ok(())
}
/// Written by the build that brought processes for several plug-ins, layouts of
/// channels, and windows that keep their size. None of the plug-ins is there.
#[test]
fn a_project_with_plugins_that_were_set_up_is_unchanged() -> Result<()> {
    let dir = tempdir()?;
    plugins::use_config(dir.path());
    let s = check(
        include_bytes!("fixtures/guests-header.json"),
        include_bytes!("fixtures/guests-mix.json"),
        &[0, 103, 2],
        0.,
    )?;
    let all: Vec<_> = s.seats().into_iter().map(|x| x.2).collect();
    assert_eq!(all.len(), 5);
    // They were on, and wait for their files.
    assert!(all.iter().all(|p| p.held && !p.approved()));
    let with = |name: &str| *all.iter().find(|p| p.name() == name).expect("gone");
    assert_eq!(with("Shapes").layout, Some(71));
    assert_eq!(with("Purpose").sized, Some((640, 480)));
    assert_eq!(with("Purpose").window, Some((40, 60)));
    let asks = with("Asks");
    assert!(asks.key.is_some() && asks.own_bypass().is_some_and(|x| x.value == 1.));
    assert!(with("Kit").instrument() && with("Kit").ring == 10);
    assert!(graph_tests::assert_same(&s, 1, FRAMES as usize, 1)?);
    Ok(())
}
/// Written by the build in which lanes and plug-ins came together: parameters
/// of plug-ins with curves in lanes, one of them over the clips and one that is
/// off. The plug-ins are not there, and their curves wait for them.
#[test]
fn a_project_with_plugin_parameters_in_lanes_is_unchanged() -> Result<()> {
    use automation::{Owner, Param};
    let dir = tempdir()?;
    plugins::use_config(dir.path());
    let s = check(
        include_bytes!("fixtures/parameters-header.json"),
        include_bytes!("fixtures/parameters-mix.json"),
        &[0, 103, 2],
        0.,
    )?;
    let hosted = |p: &Param| matches!(p, Param::Hosted { .. } | Param::Plugin { .. });
    for i in [0, 2] {
        let (owner, shelf) = (Owner::Track(i), s.shelf(Owner::Track(i)));
        let row = shelf.rows.iter().find(|r| hosted(&r.param));
        let param = &row.expect("no lane").param;
        let points = automation::points(&s, owner, param).expect("no curve");
        assert_eq!(points.len(), 4);
        // Its name and range are known without the plug-in.
        let info = automation::info(&s, owner, param).expect("no such parameter");
        assert!(!info.group.is_empty() && !info.name.is_empty());
        assert_eq!(s.reads(owner, param), i == 0);
    }
    let first = s.shelf(Owner::Track(0));
    assert!(first.cover.as_ref().is_some_and(hosted));
    assert!(s.shelf(Owner::Track(2)).rows[0].height == 116);
    assert!(graph_tests::assert_same(&s, 1, FRAMES as usize, 1)?);
    Ok(())
}
/// Written by the build that gave clips their own notes, with the first header
/// that earlier ones refuse: loops, links, a clip that rings on, one that is
/// muted, some that lie on each other, and slots.
#[test]
fn a_project_with_clips_of_their_own_notes_is_unchanged() -> Result<()> {
    use session::takes::Place;
    let s = check(
        include_bytes!("fixtures/clips-header.json"),
        include_bytes!("fixtures/clips-mix.json"),
        &[109, 110, 2],
        0.,
    )?;
    let l = |i: usize| &s.tracks[i].lane;
    assert!(l(0).phrased() && l(1).phrased() && !l(2).phrased());
    let clips = &l(0).clips;
    let repeats: Vec<_> = clips.iter().filter_map(|c| c.repeat()).collect();
    assert!(repeats.len() == 3 && repeats.iter().all(|r| (r.from, r.len) == (480, 960)));
    assert_eq!((clips[0].name(), clips[0].cue().plays), ("Turn", 2));
    assert_eq!(l(0).links(Place::Clip(0)), 1);
    assert_eq!(l(0).links(Place::Slot(0)), 1);
    assert!(clips.iter().any(|c| c.rings()) && clips.iter().any(|c| c.silent));
    // Two that an older project had on each other are heard together.
    let over = |c: &&session::Clip| c.notes.as_ref().is_some_and(|v| v.over);
    assert_eq!(l(1).clips.iter().filter(over).count(), 1);
    assert!(graph_tests::assert_same(&s, 1, FRAMES as usize, 1)?);
    Ok(())
}
/// Written by the build that brought several events in one clip of audio, with
/// the third header, which earlier ones refuse: events with every setting, a
/// comp of takes, a loop with a linked copy and a slot, and one plain clip.
#[test]
fn a_project_with_events_in_its_clips_is_unchanged() -> Result<()> {
    use session::takes::Place;
    let s = check(
        include_bytes!("fixtures/events-header.json"),
        include_bytes!("fixtures/events-mix.json"),
        &[111, 112, 2, 1],
        0.,
    )?;
    let clip = |i: usize| &s.tracks[i].lane.clips[0];
    let events = clip(0).events().context("no events")?;
    assert_eq!((events.len(), clip(0).source_start()), (7, 2_000));
    let tag = |k: usize| events[k].tag.as_ref().unwrap();
    assert_eq!((&tag(1).name[..], tag(1).color), ("Up", 4));
    assert!(tag(2).onsets.is_some() && events[4].silent);
    assert!(events[0].curves.len() == 1 && events[2].curves.len() == 1);
    let warp = |k: usize| events[k].elastic.as_ref().unwrap();
    assert!(warp(1).cents() == 350 && warp(3).reversed());
    assert!(warp(5).glide().len() == 2 && warp(5).source_len() != warp(5).len());
    assert!(warp(6).formant() == -300 && warp(6).throat().len() == 2);
    // The comp and the events are the same regions.
    let comp = s.takes(1, Place::Clip(0))?;
    assert_eq!((comp.takes.len(), clip(1).events().map(<[_]>::len)), (2, Some(3)));
    let l = &s.tracks[2].lane;
    assert!(l.clips[0].loops() && l.clips[0].events() == l.clips[1].events());
    assert!(l.slot(1).is_some_and(|c| c.events().is_some() && c.cue().looped));
    assert!(clip(3).events().is_none());
    assert!(graph_tests::assert_same(&s, 1, FRAMES as usize, 1)?);
    Ok(())
}
/// Written by the build in which lanes and clips came together: a clip of notes
/// and one of audio with events, each in a loop with a linked copy and with a
/// curve of its own that repeats, on tracks with two lanes, and automation that
/// goes along with clips. Builds that know only one of the two refuse it.
#[test]
fn a_project_with_repeating_curves_under_lanes_is_unchanged() -> Result<()> {
    use automation::{Owner, Param};
    let s = check(
        include_bytes!("fixtures/rounds-header.json"),
        include_bytes!("fixtures/rounds-mix.json"),
        &[109, 2],
        0.,
    )?;
    assert!(s.strands.follow);
    assert_eq!(s.shelf(Owner::Track(0)).cover, Some(Param::Pan));
    for i in 0..2 {
        let l = &s.tracks[i].lane;
        assert_eq!(s.shelf(Owner::Track(i)).rows.len(), 2);
        let c = &l.clips[0];
        assert!(c.loops() && c.linked() && l.cycle(c).rounds(c).len() > 1);
        assert_eq!((c.events().is_some(), c.notes.is_some()), (i == 1, i == 0));
        // Every round has the points of the first one.
        let heard = automation::heard(l, c, &Param::Pan, (0, session::MAX_FRAMES), 200);
        let heard = heard.context("no curve")?;
        let points = heard.points.context("too many")?;
        assert_eq!(c.curves[0].points.len(), 3);
        let high = points.iter().filter(|p| (p.value - 0.8).abs() < 1e-3).count();
        assert!(!heard.turns.is_empty() && high >= heard.turns.len(), "{points:?}");
        // The lanes below have an S, and are cut by no clip.
        for p in [Param::Volume, Param::Balance] {
            let points = automation::points(&s, Owner::Track(i), &p).context("no lane")?;
            assert_eq!(points.len(), 4);
            assert!(matches!(points[0].shape, automation::Shape::Smooth(..)));
        }
    }
    assert!(graph_tests::assert_same(&s, 1, FRAMES as usize, 1)?);
    Ok(())
}
/// Written by the build in which ways to stretch, operators on events and curves
/// that notes and events carry came together: a clip of audio with events in
/// two of the later modes, three with operators and one with a curve, and a
/// clip of notes with curves on one of them, each on a track with a lane.
#[test]
fn a_project_with_stretched_events_that_act_is_unchanged() -> Result<()> {
    use automation::{Owner, Param};
    use session::stretch::Mode;
    let (header, tracks) = (include_bytes!("fixtures/acts-header.json"), &[113, 103]);
    let s = check(header, include_bytes!("fixtures/acts-mix.json"), tracks, 0.)?;
    assert_eq!(s.stretching, Some(Mode::Light));
    let c = &s.tracks[0].lane.clips[0];
    let events = c.events().context("no events")?;
    let style = |k: usize| events[k].elastic.as_ref().map(|w| w.style());
    assert_eq!(style(0).map(|x| (x.mode, x.cycle.length)), Some((Mode::Cycle, 140)));
    assert_eq!(style(2).map(|x| (x.mode, x.cutting.keep)), Some((Mode::Hits, 45)));
    let acts: Vec<_> = events.iter().map(|e| e.acts()).collect();
    assert_eq!((acts[1].repeats, acts[2].rate, acts[3].chance), (3, 60, 80));
    assert!(acts[0].is_default() && c.acting());
    assert_eq!(events[0].carry().traces()[0].to, Param::Volume);
    let notes = &s.tracks[1].sequence()?.notes;
    let carry = notes[1].expression.carry;
    assert!(carry.steady() && carry.traces().len() == 2 && carry.traces()[1].seconds);
    assert!(notes[0].expression.carry.is_empty() && notes[2].expression.carry.is_empty());
    for i in 0..2 {
        assert_eq!(s.shelf(Owner::Track(i)).rows.len(), 1);
        assert!(automation::points(&s, Owner::Track(i), &Param::Volume).is_some());
    }
    assert!(graph_tests::assert_same(&s, 1, FRAMES as usize, 1)?);

    // One mark says all of it, so that builds that know only a part refuse the
    // file. A mark that they gave to other things before is only taken where
    // nothing would be lost.
    let dir = tempdir()?;
    let path = dir.path().join("marked.tcs");
    let whole = file(header, tracks)?;
    assert_eq!(&whole[..8], b"TCSTUD05");
    let open = |mark: &[u8; 8], words: &[(&str, &str)]| -> Result<Session> {
        let mut text = String::from_utf8(header.to_vec())?;
        for (a, b) in words {
            assert!(text.contains(a), "{a}");
            text = text.replacen(a, b, 1);
        }
        let mut new = file(text.as_bytes(), tracks)?;
        new[..8].copy_from_slice(mark);
        fs::write(&path, new)?;
        Session::open(&path)
    };
    let says = |r: Result<Session>| r.err().map(|e| e.to_string()).unwrap_or_default();
    let same = open(b"TCSTUD04", &[])?;
    let again = dir.path().join("again.tcs");
    same.save(&again, false)?;
    assert!(fs::read(again)? == whole, "it differs in more than its mark");
    let newer = "saved by a newer version";
    assert!(says(open(b"TCSTUD04", &[("\"stretching\"", "\"bending\"")])).contains(newer));
    assert!(says(open(b"TCSTUD06", &[])).contains(newer));
    // Even where a word would only be passed over.
    let more = [("\"stretching\"", "\"unheard\":[1],\"stretching\"")];
    assert!(says(open(b"TCSTUD04", &more)).contains(newer));
    Ok(())
}
/// The same song from the build in which curves that are laid over others and
/// clips of automation came to all that. The volume of the audio has a curve
/// that moves it, the panning of the notes an automation clip that plays three
/// times, and their clip a curve that scales its level.
#[test]
fn a_project_with_every_layer_of_curves_is_unchanged() -> Result<()> {
    use automation::{Layer, Owner, Param};
    let (header, tracks) = (include_bytes!("fixtures/layers-header.json"), &[113, 103]);
    let s = check(
        header,
        include_bytes!("fixtures/layers-mix.json"),
        tracks,
        0.,
    )?;
    let (one, two) = (Owner::Track(0), Owner::Track(1));
    let more = Param::Volume.kind(Some(Layer::Add));
    assert_eq!(automation::points(&s, one, &more).context("no curve")?.len(), 3);
    let blocks = s.blocks(two, &Param::Pan);
    let b = blocks.first().context("no automation clip")?;
    assert_eq!((blocks.len(), b.at, b.end()), (1, 12_000, 30_000));
    assert!(b.cycle.is_some() && b.name == "Sway");
    let own = &s.tracks[1].lane.clips[0].curves;
    assert_eq!(own[0].param, Param::Gain.kind(Some(Layer::Scale)));
    assert!(s.tracks[0].lane.clips[0].acting());
    assert!(!s.tracks[1].sequence()?.notes[1].expression.carry.is_empty());
    assert!(graph_tests::assert_same(&s, 1, FRAMES as usize, 1)?);
    // The build that had only these gave them a mark that others used as well.
    let dir = tempdir()?;
    let path = dir.path().join("marked.tcs");
    let whole = file(header, tracks)?;
    let open = |text: String| -> Result<Session> {
        let mut new = file(text.as_bytes(), tracks)?;
        new[..8].copy_from_slice(b"TCSTUD04");
        fs::write(&path, new)?;
        Session::open(&path)
    };
    let text = String::from_utf8(header.to_vec())?;
    let again = dir.path().join("again.tcs");
    open(text.clone())?.save(&again, false)?;
    assert!(fs::read(again)? == whole, "it differs in more than its mark");
    for (a, b) in [("\"Scale\"", "\"Divide\""), ("\"blocks\"", "\"pieces\"")] {
        assert!(text.contains(a), "{a}");
        let e = open(text.replacen(a, b, 1)).err().context("it was read")?;
        assert!(e.to_string().contains("saved by a newer version"), "{e}");
    }
    Ok(())
}

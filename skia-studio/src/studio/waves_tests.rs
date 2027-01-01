// SPDX-License-Identifier: GPL-3.0-or-later
//! Tables of a project's own on the pages: from files and clips to
//! instruments, modules and modulators.
use super::*;
use crate::{
    audio::{modular, modulation},
    studio::{modulation as sway, patch::Key as Node},
};
use std::f64::consts::TAU;

fn patch(a: &Studio) -> &Patch {
    let t = &a.now.session.tracks[a.now.track];
    t.lane.sequence.as_ref().unwrap().patch.as_ref().unwrap()
}
fn studio(kind: Kind) -> Result<Studio> {
    let mut a = Studio::new(None)?;
    a.midi_tool(0, 1)?;
    while a.inst_kind() != Some(kind) {
        a.inst_next(1)?;
    }
    a.midi.roll.audition = false;
    a.open_instrument()?;
    let all = Page::all(kind);
    a.midi.inst.page = all.iter().position(|p| *p == Page::Waves).unwrap();
    Ok(a)
}
fn control(a: &mut Studio, label: &str, d: i32) -> Result<()> {
    let tools = a.midi_tools();
    let i = tools.iter().position(|t| t.label == label);
    a.midi_tool(i.unwrap_or_else(|| panic!("no {label}")), d)
}
fn value(a: &Studio, label: &str) -> String {
    let t = a.midi_tools().into_iter().find(|t| t.label == label);
    t.unwrap_or_else(|| panic!("no {label}")).value
}
/// Cycles with one more harmonic each.
fn cycles(dir: &Path, name: &str, count: usize, size: usize) -> Result<PathBuf> {
    let path = dir.join(name);
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 44_100,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut out = hound::WavWriter::create(&path, spec)?;
    for i in 0..count * size {
        let t = (i % size) as f64 / size as f64;
        let all = (1..=i / size + 1).map(|h| (TAU * h as f64 * t).sin() / h as f64);
        out.write_sample(all.sum::<f64>() as f32 * 0.5)?;
    }
    out.finalize()?;
    Ok(path)
}
/// A clip of one note on a track of its own, which is selected.
fn sing(a: &mut Studio, key: f64) -> Result<()> {
    let hz = 440. * ((key - 69.) / 12.).exp2();
    let at = |i: usize| {
        let t = hz * i as f64 / RATE as f64;
        let all = (1..=8).map(|h| (TAU * h as f64 * t).sin() / h as f64);
        all.sum::<f64>() as f32 * 0.4
    };
    let sound: Vec<f32> = (0..RATE as usize).flat_map(|i| [at(i); 2]).collect();
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("Voice.wav");
    std::fs::copy(&bank::keep(&sound)?.path, &path)?;
    a.add_track(session::import(&path)?)
}

#[test]
fn an_oscillator_takes_a_file_from_the_list_or_a_drop() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let row = cycles(dir.path(), "Row.wav", 5, 2048)?;
    let odd = cycles(dir.path(), "Odd.wav", 4, 600)?;
    for kind in [Kind::Wavetable, Kind::Parts] {
        let mut a = studio(kind)?;
        assert_eq!(value(&a, "Table"), "Built in");
        control(&mut a, "Load file", 1)?;
        assert!(a.panel.browser.is_some() && a.inst().is_none());
        let page = a.midi.inst.page;
        a.drop_file(&row)?;
        assert!(a.panel.browser.is_none());
        assert_eq!(
            (a.inst().unwrap().page, a.midi.inst.page),
            (Page::Waves, page)
        );
        let own = patch(&a).waves[0].as_ref().unwrap();
        assert_eq!((own.cycles(), own.size(), &*own.name), (5, 2048, "Row"));
        assert_eq!(value(&a, "Table"), "Row");
        assert!(a.status.contains("5 cycles"), "{}", a.status);
        if kind == Kind::Parts {
            assert_eq!(patch(&a).get("osc.type"), Some(6.));
        }
        // A drop on the page, with rows of the length that was set.
        a.midi.inst.waves.row = 600 - 32;
        control(&mut a, "Row length", 1)?;
        assert_eq!(a.midi.inst.waves.row, 576);
        a.midi.inst.waves.row = 600;
        assert_eq!(value(&a, "File holds"), "Own length");
        a.offer(&odd)?;
        let own = patch(&a).waves[0].as_ref().unwrap();
        assert_eq!((own.cycles(), own.size()), (4, 600));
        // A file that holds none leaves everything as it was.
        a.midi.inst.waves.holds = 1;
        assert!(a
            .drop_file(&cycles(dir.path(), "Short.wav", 1, 100)?)
            .is_err());
        assert_eq!(value(&a, "Table"), "Odd");
        // Each step can be taken back.
        a.action(Undo)?;
        assert_eq!(patch(&a).waves[0].as_ref().unwrap().name, "Row");
        control(&mut a, "Remove table", 1)?;
        assert!(patch(&a).waves[0].is_none());
        assert!(control(&mut a, "Remove table", 1).is_err());
        a.action(Undo)?;
        assert_eq!(value(&a, "Table"), "Row");
        // The table travels with the project.
        let path = dir.path().join(format!("{kind:?}.tcs"));
        a.now.session.save(&path, false)?;
        assert_eq!(Session::open(&path)?.waves()[0].name, "Row");
    }
    Ok(())
}
/// A folder of single cycles, by one of its files from the list or by the
/// folder itself, in the order of the numbers in the names.
#[test]
fn a_folder_of_cycles_is_one_table() -> Result<()> {
    let dir = tempfile::tempdir()?;
    for (k, name) in ["Wave 1.wav", "Wave 2.wav", "Wave 10.wav"].iter().enumerate() {
        let sizes = [2048, 600, 337];
        cycles(dir.path(), name, 1, sizes[k])?;
    }
    let mut a = studio(Kind::Wavetable)?;
    while value(&a, "File holds") != "Its folder" {
        control(&mut a, "File holds", 1)?;
    }
    a.drop_file(&dir.path().join("Wave 2.wav"))?;
    let own = patch(&a).waves[0].clone().context("No table")?;
    assert_eq!((own.cycles(), own.size()), (3, 2048), "{}", a.status);
    assert!(a.status.contains("from 3 files of the folder"), "{}", a.status);
    a.action(Undo)?;
    assert!(patch(&a).waves[0].is_none());
    // A folder needs no such choice.
    while value(&a, "File holds") != "Guess" {
        control(&mut a, "File holds", 1)?;
    }
    a.drop_file(dir.path())?;
    assert_eq!(patch(&a).waves[0].as_ref().map(|o| o.cycles()), Some(3));
    Ok(())
}
#[test]
fn a_list_that_was_closed_wants_nothing_more() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let row = cycles(dir.path(), "Row.wav", 5, 2048)?;
    let mut a = studio(Kind::Wavetable)?;
    control(&mut a, "Load file", 1)?;
    a.action(Action::Tab(Tab::Tools(0)))?;
    a.panel.browser = None;
    a.browse(dir.path().into())?;
    let tracks = a.now.session.tracks.len();
    a.drop_file(&row)?;
    // It became a track like any other file.
    while a.exchange_pending() {
        a.tick()?;
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(a.now.session.tracks.len(), tracks + 1);
    assert!(a.now.session.waves().is_empty());
    Ok(())
}
#[test]
fn both_oscillators_share_the_tables_of_the_project() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = studio(Kind::Wavetable)?;
    control(&mut a, "Table", 1)?;
    assert!(a.status.contains("no table yet") && a.now.session.waves().is_empty());
    a.drop_file(&cycles(dir.path(), "One.wav", 3, 256)?)?;
    control(&mut a, "Oscillator", 1)?;
    assert_eq!(
        (value(&a, "Oscillator"), value(&a, "Table")),
        ("2 of 2".into(), "Built in".into())
    );
    a.drop_file(&cycles(dir.path(), "Two.wav", 4, 256)?)?;
    assert_eq!(value(&a, "Table"), "Two");
    for want in ["Built in", "One", "Two"] {
        control(&mut a, "Table", 1)?;
        // Without a second place that keeps it, the last one is forgotten.
        let there = want != "Two";
        assert_eq!(value(&a, "Table"), if there { want } else { "Built in" });
    }
    control(&mut a, "Table", -1)?;
    assert_eq!(value(&a, "Table"), "One");
    // On the pages of settings the name stands in the place of the set, which
    // stays as it was.
    a.midi.inst.page = 0;
    let set = patch(&a).get("osc1.table");
    assert_eq!(value(&a, "Table"), "One");
    assert!(control(&mut a, "Table", 1).is_err());
    assert_eq!(patch(&a).get("osc1.table"), set);
    Ok(())
}
#[test]
fn a_table_is_cut_from_a_clip_or_its_region() -> Result<()> {
    let mut a = studio(Kind::Wavetable)?;
    let synth = a.now.track;
    sing(&mut a, 50.3)?;
    let voice = a.now.track;
    a.now.track = synth;
    a.open_instrument()?;
    // Recordings come before what instruments play.
    for _ in 0..a.waves_clips().len() {
        if value(&a, "Clip") != "Voice 1" {
            control(&mut a, "Clip", 1)?;
        }
    }
    assert_eq!(value(&a, "Clip"), "Voice 1");
    control(&mut a, "Most cycles", -1)?;
    control(&mut a, "Cut a table", 1)?;
    let own = patch(&a).waves[0].as_ref().unwrap();
    assert_eq!((own.cycles(), &*own.name), (32, "Voice"));
    assert!(a.status.contains("D3 +30 cents"), "{}", a.status);
    // From the audio editor, as a track of its own.
    (a.now.track, a.now.clip) = (voice, 0);
    a.now.session.tracks[voice].lane.clips[0].brace = Some((0, RATE as u64 / 2));
    let count = a.now.session.tracks.len();
    a.wave_table()?;
    while a.now.session.tracks.len() == count {
        a.tick()?;
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(a.now.track, voice + 1);
    let seq = a.now.session.tracks[voice + 1].sequence()?;
    assert_eq!((seq.notes[0].key, patch(&a).kind), (50, Kind::Wavetable));
    a.action(Undo)?;
    assert_eq!(a.now.session.tracks.len(), count);
    Ok(())
}
#[test]
fn a_module_takes_a_table_from_its_list() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = studio(Kind::Wavetable)?;
    a.drop_file(&cycles(dir.path(), "One.wav", 3, 256)?)?;
    sing(&mut a, 57.)?;
    let mut p = modular::Patch::default();
    let kinds = [
        modular::Kind::Wavetable,
        modular::Kind::TableLfo,
        modular::Kind::Noise,
    ];
    for (i, kind) in kinds.into_iter().enumerate() {
        p.add(modular::Node::new(kind))?;
        assert_eq!(p.nodes[i].id, i as u16);
    }
    a.now.session.tracks[a.now.track].lane.modular = p;
    a.action(Action::Tab(Tab::Tools(11)))?;
    let track = a.now.track;
    let own = |a: &Studio, id: u16| {
        let p = &a.now.session.tracks[track].lane.modular;
        p.node(id).unwrap().waves.as_ref().map(|w| w.name.clone())
    };
    let choose = |a: &mut Studio, id: u16, text: &str| -> Result<()> {
        a.patch.focus = Some(id);
        a.patch_key(Node::Record, false)?;
        let popup = a.patch.popup.as_ref().context("No list")?;
        assert_eq!(popup.title, "Wavetable for this module");
        a.type_text(text)?;
        a.patch_key(Node::Accept(false), false)
    };
    choose(&mut a, 0, "one")?;
    assert_eq!(own(&a, 0).as_deref(), Some("One"));
    // Its name stands where the built-in tables are chosen.
    let text = |a: &Studio| {
        let p = &a.now.session.tracks[track].lane.modular;
        crate::studio::patch::knob_text(p.node(0).unwrap(), 4)
    };
    assert_eq!(text(&a), "One");
    choose(&mut a, 1, "voice")?;
    assert_eq!(own(&a, 1).as_deref(), Some("Voice"));
    assert!(a.status.contains("Cut at A3"), "{}", a.status);
    choose(&mut a, 0, "built-in")?;
    assert_eq!(own(&a, 0), None);
    assert_ne!(text(&a), "One");
    // Those that come with the program stand there as well.
    let name = audio::wavetable::supply::ALL[5].name;
    choose(&mut a, 0, name)?;
    assert_eq!(own(&a, 0).as_deref(), Some(name));
    a.action(Undo)?;
    // From a file, and back to the canvas.
    choose(&mut a, 0, "load a file")?;
    assert!(a.panel.browser.is_some() && !a.patch_ready());
    a.drop_file(&cycles(dir.path(), "Two.wav", 4, 256)?)?;
    assert!(a.patch_ready());
    assert_eq!(own(&a, 0).as_deref(), Some("Two"));
    a.action(Undo)?;
    assert_eq!(own(&a, 0), None);
    // Others take none.
    a.patch.focus = Some(2);
    assert!(a.patch_key(Node::Record, false).is_err());
    Ok(())
}
#[test]
fn the_scanning_modulator_takes_a_table() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = studio(Kind::Wavetable)?;
    a.drop_file(&cycles(dir.path(), "One.wav", 3, 256)?)?;
    a.open_modulators()?;
    a.sway_add(modulation::Kind::Scan)?;
    let press = |a: &mut Studio, label: &str, d: i32| -> Result<()> {
        a.panel.tools = a.sway_tools();
        let i = a.panel.tools.iter().position(|t| t.label == label);
        a.sway_tool(i.unwrap_or_else(|| panic!("no {label}")), d)
    };
    let own = |a: &Studio| {
        let m = a.sway_chosen().unwrap();
        m.waves.as_ref().map(|w| w.name.clone())
    };
    // The picture shows what it reads.
    let picture = |a: &Studio| sway::forecast(a.sway_chosen().unwrap(), 64).unwrap();
    let before = picture(&a);
    press(&mut a, "Own table", 1)?;
    assert_eq!(own(&a).as_deref(), Some("One"));
    let now = picture(&a);
    assert!(now.iter().all(|x| x.is_finite()) && now != before);
    press(&mut a, "Own table", 1)?;
    assert_eq!(own(&a), None);
    assert_eq!(picture(&a), before);
    press(&mut a, "Load table", 1)?;
    a.drop_file(&cycles(dir.path(), "Two.wav", 4, 256)?)?;
    assert!(a.tab == Tab::Tools(sway::PAGE));
    assert_eq!(own(&a).as_deref(), Some("Two"));
    let shown = a.sway_tools();
    let row = shown.iter().find(|t| t.label == "Own table").unwrap();
    assert_eq!(row.value, "Two");
    Ok(())
}
/// What asked for a table gets it, wherever it is and whatever is on show by
/// then, and the same cycles are kept once.
#[test]
fn a_table_goes_to_the_layer_that_asked_for_it() -> Result<()> {
    use crate::session::rig::{Kind as Rigs, Way};
    let dir = tempfile::tempdir()?;
    let one = cycles(dir.path(), "One.wav", 3, 256)?;
    let again = dir.path().join("Again.wav");
    std::fs::copy(&one, &again)?;
    for kind in [Kind::Wavetable, Kind::Parts] {
        let mut a = studio(kind)?;
        let track = a.now.track;
        let id = a.now.session.tracks[track].enclose(Rigs::Layers)?;
        let way = Way::new(&[id]);
        let own = |a: &Studio| {
            let l = a.now.session.tracks[track].lane.within(way.path()).unwrap();
            let p = l.sequence.as_ref().unwrap().patch.clone().unwrap();
            p.waves[0].as_ref().map(|w| w.name.clone())
        };
        a.walk_to(way);
        a.open_instrument()?;
        assert_eq!(value(&a, "Table"), "Built in");
        control(&mut a, "Load file", 1)?;
        // Up to the container while the list is open.
        a.walk_to(Way::default());
        a.drop_file(&one)?;
        assert_eq!(own(&a).as_deref(), Some("One"), "{}", a.status);
        assert!(a.way() == way && value(&a, "Table") == "One");
        // A modulator of the layer gets one of its own.
        a.open_modulators()?;
        a.sway_add(modulation::Kind::Scan)?;
        a.panel.tools = a.sway_tools();
        let i = a.panel.tools.iter().position(|t| t.label == "Load table");
        a.sway_tool(i.context("no such control")?, 1)?;
        a.drop_file(&again)?;
        let l = a.now.session.tracks[track].lane.within(way.path()).unwrap();
        let there = l.modulation.list.iter().filter(|m| m.waves.is_some());
        assert_eq!(there.count(), 1, "{}", a.status);
        // A layer that is gone gets nothing, and the page says so.
        a.open_instrument()?;
        control(&mut a, "Load file", 1)?;
        a.now.session.tracks[track].lane.rig = None;
        assert!(a.drop_file(&one).is_err());
        assert!(a.now.session.waves().is_empty());
    }
    Ok(())
}
#[test]
fn a_kept_sound_brings_its_table_along() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = studio(Kind::Parts)?;
    // As long as they get.
    a.drop_file(&cycles(dir.path(), "Long.wav", 256, 2048)?)?;
    let kept = patch(&a).clone();
    store(dir.path(), 3, &kept, &vec![])?;
    let (back, bank) = recall(dir.path(), 3)?;
    assert!(back == kept && bank.is_empty());
    Ok(())
}

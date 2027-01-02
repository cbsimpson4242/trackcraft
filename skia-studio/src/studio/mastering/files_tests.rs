// SPDX-License-Identifier: GPL-3.0-or-later
//! Parts, names and tags on the export page, as a person uses them.
use super::super::super::{commands::Step, dialog::Purpose, *};
use super::{super::Work, Files, READY, SHOWN};
use crate::{
    audio::mastering::{ranges::Which, Format},
    bridge::Spot,
};
use std::fs;

fn room() -> Result<(tempfile::TempDir, Studio)> {
    let dir = tempfile::tempdir()?;
    let mut a = Studio::new(None)?;
    a.shelf.root = Some(dir.path().canonicalize()?);
    a.title = "Evening".into();
    Ok((dir, a))
}
fn finish(a: &mut Studio) -> Result<()> {
    let began = Instant::now();
    while a.mastering_busy() {
        assert!(began.elapsed().as_secs() < 60, "The export did not finish");
        std::thread::sleep(std::time::Duration::from_millis(5));
        a.mastering_tick()?;
    }
    Ok(())
}
/// The files that exports made, in order.
fn made(a: &Studio) -> Result<Vec<String>> {
    let all = fs::read_dir(a.place("Skia")?)?;
    let mut all = all
        .map(|e| Ok(e?.file_name().to_string_lossy().into_owned()))
        .collect::<Result<Vec<_>>>()?;
    all.sort();
    Ok(all)
}
impl Studio {
    fn command(&mut self, id: &str) -> Result<()> {
        self.perform(commands::index(id))
    }
}
fn shown(a: &Studio) -> Vec<(String, bool)> {
    a.desk.dialog.as_ref().unwrap().shows.clone()
}
fn text(a: &mut Studio, item: usize, text: &str) -> Result<()> {
    a.desk.dialog.as_mut().unwrap().at = item;
    a.dialog_step(Step::Wipe)?;
    a.dialog_type(text);
    Ok(())
}
fn markers(a: &mut Studio) -> Result<u64> {
    let end = a.now.session.end();
    a.now.session.add_flag(24_000, "Verse")?;
    a.now.session.add_flag(60_000, "")?;
    a.now.session.add_flag(90_000, "Verse")?;
    Ok(end)
}

#[test]
fn names_are_shown_while_they_are_typed() -> Result<()> {
    let (_dir, mut a) = room()?;
    markers(&mut a)?;
    a.command("file.export-names")?;
    let height = SHOWN.0 + SHOWN.1 + 2;
    assert_eq!(shown(&a).len(), height);
    // As they are before anybody chose something.
    assert!(shown(&a)[0].0.starts_with("Files: Evening 01.wav"));
    assert!(shown(&a)[SHOWN.0].0.starts_with("Stems: 01 "));
    // A bounce of the selected track, and the song as a MIDI file.
    assert!(shown(&a)[height - 2].0.starts_with("Bounces: Evening "));
    assert_eq!(shown(&a)[height - 1].0, "MIDI files: Evening 01.mid");
    // Letter by letter. A field that is not closed says what fields there are.
    a.dialog_step(Step::Move(1))?;
    a.dialog_type("{proj");
    let (says, bad) = shown(&a)[0].clone();
    assert!(bad && says.contains("{project}") && shown(&a).len() == height);
    assert!(a.dialog_step(Step::Accept).is_err() && a.desk.dialog.is_some());
    assert_eq!(a.shelf.settings.export, Files::default());
    a.dialog_type("ect} mix");
    assert_eq!(shown(&a)[0], ("Files: Evening mix.wav".into(), false));
    // The ready-made ones fill the text, and know it again when it is typed.
    a.dialog_step(Step::First)?;
    a.dialog_step(Step::Across(1))?;
    let f = a.desk.dialog.as_ref().unwrap();
    assert_eq!((f.picked(0), f.said(1)), (1, ""));
    a.dialog_step(Step::Across(1))?;
    let f = a.desk.dialog.as_ref().unwrap();
    assert_eq!((f.picked(0), f.said(1)), (2, "{project}"));
    text(&mut a, 1, "{date} {project} {take}")?;
    let f = a.desk.dialog.as_ref().unwrap();
    assert_eq!(READY[f.picked(0)].0, "Date first");
    assert!(shown(&a)[0].0.ends_with(" Evening 01.wav"));
    a.dialog_type("x");
    assert_eq!(a.desk.dialog.as_ref().unwrap().picked(0), 0);
    // Stems with one name are marked before anything is written.
    text(&mut a, 2, "{project}")?;
    let stems = shown(&a)[SHOWN.0..SHOWN.0 + SHOWN.1].to_vec();
    assert!(stems.iter().all(|s| s.1), "{stems:?}");
    assert!(stems[0].0.contains("the same name twice"));
    assert!(stems[SHOWN.1 - 1].0.contains("more"));
    text(&mut a, 2, "{number} {track}")?;
    assert!(shown(&a)[SHOWN.0..].iter().all(|s| !s.1));
    a.dialog_step(Step::Accept)?;
    assert!(a.desk.dialog.is_none());
    let set = &a.shelf.settings.export;
    assert_eq!(set.files, "{date} {project} {take}x");
    assert_eq!(set.stems, "{number} {track}");
    // Escape changes nothing, and the pointer works the same form.
    a.command("file.export-names")?;
    a.dialog_press(Spot::Row(0), 1)?;
    assert_eq!(a.desk.dialog.as_ref().unwrap().picked(0), 1);
    a.dialog_step(Step::Close)?;
    assert_eq!(a.shelf.settings.export.files, "{date} {project} {take}x");
    // The settings come back with the next start.
    let kept = serde_json::to_string(&a.shelf.settings.export)?;
    assert_eq!(
        serde_json::from_str::<Files>(&kept)?,
        a.shelf.settings.export
    );
    assert_eq!(serde_json::from_str::<Files>("{}")?, Files::default());
    Ok(())
}

#[test]
fn a_clash_stops_the_export_and_a_take_goes_on() -> Result<()> {
    let (_dir, mut a) = room()?;
    a.cursor = 9_600;
    a.mastering_tool(13, 1)?;
    a.shelf.settings.export.files = "{project}".into();
    a.action(Export)?;
    finish(&mut a)?;
    assert_eq!(made(&a)?, ["Evening.wav"]);
    let first = fs::read(a.place("Skia")?.join("Evening.wav"))?;
    a.action(Export)?;
    let q = a.desk.ask.take().context("Nothing was asked")?;
    assert_eq!(q.title, "Evening.wav is there already");
    assert!(!a.mastering_busy());
    a.command("file.export-names")?;
    let (says, bad) = shown(&a)[0].clone();
    assert!(bad && says.contains("there already"), "{says}");
    text(&mut a, 1, "{project} {take}")?;
    assert_eq!(shown(&a)[0], ("Files: Evening 01.wav".into(), false));
    a.dialog_step(Step::Accept)?;
    for _ in 0..2 {
        a.action(Export)?;
        finish(&mut a)?;
    }
    assert_eq!(
        made(&a)?,
        ["Evening 01.wav", "Evening 02.wav", "Evening.wav"]
    );
    // Nothing that was there has changed.
    assert_eq!(first, fs::read(a.place("Skia")?.join("Evening.wav"))?);
    // Stems have a folder with such a name, and their own names in it.
    a.shelf.settings.export.stems = "{project} {number}".into();
    a.mastering_start(Work::Stems)?;
    finish(&mut a)?;
    let folder = a.place("Skia")?.join("Evening 01.stems");
    assert!(folder.join("Evening 01.wav").is_file(), "{:?}", made(&a)?);
    a.shelf.settings.export.stems = "{project}".into();
    let before = made(&a)?;
    let why = a.mastering_start(Work::Stems).unwrap_err().to_string();
    assert!(why.contains("Several stems"), "{why}");
    assert_eq!(made(&a)?, before);
    Ok(())
}

#[test]
fn parts_of_the_song_become_files() -> Result<()> {
    let (_dir, mut a) = room()?;
    let end = a.now.session.end();
    let value = |a: &Studio| a.mastering_tools()[23].value.clone();
    assert_eq!(value(&a), "Page range");
    a.mastering_tool(23, -1)?;
    // Without markers it says so, and stays chosen.
    assert_eq!(a.mastering.settings.which, Which::Named);
    assert!(a.status.contains("Put markers"), "{}", a.status);
    assert!(a.action(Export).is_err());
    markers(&mut a)?;
    a.mastering_tool(23, -1)?;
    assert!(a.status.contains("4 files"), "{}", a.status);
    // Together they are the song, in this order and without a gap.
    a.action(Export)?;
    finish(&mut a)?;
    let want = [
        "Evening 01 - 01 Start.wav",
        "Evening 01 - 02 Verse.wav",
        "Evening 01 - 03 Marker 2.wav",
        "Evening 01 - 04 Verse.wav",
    ];
    assert_eq!(made(&a)?, want);
    assert!(a.status.starts_with("Exported 4 files"), "{}", a.status);
    let frames = |a: &Studio, name: &str| -> Result<Vec<f32>> {
        let mut file = session::decode::open(&a.place("Skia")?.join(name))?.context("no audio")?;
        let mut pcm = vec![];
        while file.read(&mut pcm)? > 0 {}
        Ok(pcm)
    };
    let mut all = vec![];
    for (name, len) in want.iter().zip([24_000, 36_000, 30_000, end - 90_000]) {
        let part = frames(&a, name)?;
        assert_eq!(part.len() as u64, len * 2, "{name}");
        all.extend(part);
    }
    a.mastering_tool(15, 1)?;
    assert_eq!(value(&a), "Page range");
    a.shelf.settings.export.files = "All".into();
    a.action(Export)?;
    finish(&mut a)?;
    assert!(frames(&a, "All.wav")? == all);
    // Those with a name only. Two verses need more than their name.
    a.mastering_tool(23, -1)?;
    a.shelf.settings.export.files = "{marker}".into();
    let why = a.action(Export).unwrap_err().to_string();
    assert!(
        why.contains("Several files would be called Verse.wav"),
        "{why}"
    );
    a.shelf.settings.export.files = "{marker} {number}".into();
    a.action(Export)?;
    finish(&mut a)?;
    let new = |n: &&String| n.starts_with("Verse");
    let new = made(&a)?.iter().filter(new).cloned().collect::<Vec<_>>();
    assert_eq!(new, ["Verse 01.wav", "Verse 02.wav"]);
    Ok(())
}

#[test]
fn the_loop_and_the_marked_time_are_parts_too() -> Result<()> {
    let (_dir, mut a) = room()?;
    let end = a.now.session.end();
    a.mastering_tool(16, 3)?;
    a.export_which()?;
    assert_eq!(a.mastering.settings.which, Which::Loop);
    // No loop is all of it, with the tail.
    assert_eq!(a.mastering_options()?.range, None);
    assert_eq!(a.mastering_options()?.tail, 3);
    a.arrange.cycle = Some((9_600, 19_200));
    let o = a.mastering_options()?;
    assert_eq!((o.range, o.tail), (Some((9_600, 19_200)), 0));
    assert_eq!(a.mastering_tools()[16].value, "Song end only");
    a.export_which()?;
    assert!(a.status.contains("Mark some time"), "{}", a.status);
    assert!(a.action(Export).is_err() && a.mastering_start(Work::Stems).is_err());
    a.arrange.range = Some((48_000, end + 5));
    let o = a.mastering_options()?;
    assert_eq!((o.range, o.tail), (Some((48_000, end)), 3));
    a.arrange.range = Some((end, end + 5));
    let why = a.action(Export).unwrap_err().to_string();
    assert!(why.contains("behind the song"), "{why}");
    // A measurement is outdated once the marked time is another.
    a.arrange.range = Some((0, 9_600));
    a.mastering_start(Work::Analyze)?;
    finish(&mut a)?;
    assert!(a.mastering_tools()[17].active);
    a.arrange.range = Some((0, 4_800));
    assert!(!a.mastering_tools()[17].active);
    Ok(())
}

#[test]
fn tags_belong_to_the_project_and_go_into_the_file() -> Result<()> {
    let (_dir, mut a) = room()?;
    a.cursor = 9_600;
    a.mastering_tool(13, 1)?;
    a.mastering.settings.format = Format::Flac;
    a.shelf.settings.export.files = "{take}".into();
    let undo = a.undo.len();
    // Nothing filled in, nothing in the file.
    a.action(Export)?;
    finish(&mut a)?;
    let plain = fs::read(a.place("Skia")?.join("01.flac"))?;
    let has = |data: &[u8], text: &str| data.windows(text.len()).any(|w| w == text.as_bytes());
    assert!(!has(&plain, "TITLE=") && !has(&plain, "ARTIST="));
    assert_eq!(a.mastering_tools()[25].value, "Nothing filled in");
    a.mastering_tool(25, 1)?;
    let purpose = &a.desk.dialog.as_ref().unwrap().purpose;
    assert_eq!(*purpose, Purpose::Tags);
    assert!(shown(&a)[0].0.contains("Fill in one"));
    a.dialog_type("Night");
    text(&mut a, 1, "Somebody")?;
    text(&mut a, 2, "Days")?;
    text(&mut a, 3, "2031")?;
    let says = shown(&a);
    assert_eq!(says[0].0, "Night");
    assert!(says[1].0.starts_with("No comment") && says[2].0.contains("BPM"));
    a.dialog_step(Step::Accept)?;
    let i = &a.now.session.info;
    assert_eq!((&*i.title, &*i.author), ("Night", "Somebody"));
    assert_eq!((&*i.album, &*i.year), ("Days", "2031"));
    assert_eq!(a.undo.len(), undo + 1, "one step");
    assert_eq!(a.mastering_tools()[25].value, "4 filled in");
    a.action(Export)?;
    finish(&mut a)?;
    let full = fs::read(a.place("Skia")?.join("02.flac"))?;
    for text in ["TITLE=Night", "ARTIST=Somebody", "ALBUM=Days", "2031"] {
        assert!(has(&full, text), "{text}");
    }
    // Switched off, the file is as it was without them.
    a.command("file.export-tags")?;
    a.desk.dialog.as_mut().unwrap().at = 4;
    a.dialog_type(" ");
    assert_eq!(shown(&a)[0].0, "Files get no tags");
    a.dialog_step(Step::Accept)?;
    assert_eq!(a.undo.len(), undo + 1, "the texts are the same");
    assert_eq!(a.mastering_tools()[25].value, "Off");
    a.action(Export)?;
    finish(&mut a)?;
    assert!(fs::read(a.place("Skia")?.join("03.flac"))? == plain);
    // A key has no place in some of them, and the form says so.
    a.shelf.settings.export.tags = true;
    a.mastering.settings.format = Format::Alac;
    a.command("file.export-tags")?;
    assert!(shown(&a)[2].0.contains("ALAC has no place for a key"));
    Ok(())
}

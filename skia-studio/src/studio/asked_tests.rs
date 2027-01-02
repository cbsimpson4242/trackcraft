// SPDX-License-Identifier: GPL-3.0-or-later
//! Fifty things that somebody asks who has never used the program. One of the
//! first three results has to lead to the answer, in the palette and in the
//! help.
use super::*;
use crate::studio::{
    commands::{registry, Context},
    help::{self, article::Texts, search::Index, Place},
    palette::Pick,
    Studio,
};
use anyhow::{Context as _, Result};

/// A question, the commands that answer it and the topics that do.
const NEWCOMER: [(&str, &str, &str); 57] = [
    ("how do I make it louder", "go.mixer", "page.mixer"),
    ("why is there no sound", "go.audio", "guide.no-sound"),
    ("record my voice", "transport.record", "page.recording guide.audio-hardware"),
    ("plug in a microphone", "go.audio", "page.audio-device guide.audio-hardware"),
    ("connect a keyboard", "go.ports", "page.ports"),
    ("my keyboard does nothing", "go.ports", "page.ports guide.playing"),
    ("play notes with the computer keyboard", "keys.piano", "panel.piano"),
    ("add a drum beat", "browser.popup file.library", "page.pads page.browser"),
    ("add an effect", "nest.add", "page.device-list page.devices"),
    ("add reverb", "nest.add", "device.Reverb device.ReverbPlus"),
    ("echo", "nest.add", "device.Echo"),
    ("fix a wrong note of the singer", "clips.events", "page.events"),
    ("tune vocals", "clips.events", "page.events"),
    ("make it slower", "tempo.type tempo.down", "guide.tempo page.tempo"),
    ("change the speed", "tempo.type", "guide.tempo page.tempo"),
    ("change bpm", "tempo.type", "guide.tempo page.tempo"),
    ("change key", "key.choose key.change", "page.key"),
    ("pitch up", "notes.transpose-up audio.pitch-up", "page.note-tools page.audio-clip"),
    ("loop", "transport.loop arrange.loop", "page.arranger page.transport"),
    ("repeat a section", "arrange.duplicate-time", "page.arranger"),
    ("copy and paste", "arrange.copy edit.duplicate", "page.arranger page.clips"),
    ("undo", "edit.undo", "page.project page.transport"),
    ("go back to yesterday", "project.versions", "page.project page.files"),
    ("cut a clip", "edit.split", "page.arranger page.tools"),
    ("trim", "audio.crop", "page.arranger page.clip"),
    ("fade out", "go.automate go.automation plugin.mix", "guide.fade-out"),
    ("crossfade", "takes.fade-shorter go.clip", "page.clips page.clip"),
    ("remove noise", "nest.add", "device.Gate"),
    ("too loud", "go.mixer", "page.mixer device.Limiter"),
    ("red light", "go.mixer", "page.mixer page.mixer-meters"),
    ("change the colour of a track", "track.color-next color.edit color.track", "panel.colors panel.track-head"),
    ("crackling", "go.audio", "page.audio-device"),
    ("delay when I play", "go.audio", "page.audio-device guide.playing"),
    ("metronome", "transport.click", "page.transport"),
    ("count in", "record.page", "page.recording"),
    ("save as mp3", "file.export", "page.export"),
    ("share my song", "file.export", "page.export guide.export-files"),
    ("export stems", "file.export-options file.export-parts", "page.export guide.stems"),
    ("import midi", "file.browse", "page.files page.exchange"),
    ("open a wav", "file.browse", "page.files page.browser"),
    ("where are my files", "project.recent go.start", "page.files page.project"),
    ("dark mode", "view.theme", "page.settings"),
    ("bigger text", "view.scale-up", "page.settings guide.window"),
    ("shortcuts", "help.shortcuts", "panel.shortcuts guide.keyboard"),
    ("two screens", "window.open-2", "guide.screens"),
    ("automation", "go.automate go.automation", "page.automation"),
    ("turn volume down over time", "go.automate go.automation", "page.automation guide.fade-out"),
    ("sidechain", "nest.add source.choose", "guide.listening"),
    ("filter the sidechain", "go.key-devices", "device.ChannelKey"),
    ("make the reverb tail darker", "nest.add", "guide.devices-inside"),
    ("export my sampler", "instrument.export", "page.sampler"),
    ("play only if the previous note was another one", "notes.condition-next", "page.operators"),
    ("mute a track", "track.mute", "panel.track-head page.mixer"),
    ("delete a track", "track.delete", "panel.track-head page.arranger"),
    ("start over", "file.new", "page.files guide.first-song"),
    // Two that came up later.
    ("play two instruments at once", "midi.split record.arm", "guide.playing"),
    ("send these tracks to a reverb", "mixer.add-send", "page.buses"),
];

fn found(a: &mut Studio, query: &str) -> Result<Vec<String>> {
    a.toggle_palette()?;
    a.type_text(query)?;
    let p = a.desk.palette.take().context("no palette")?;
    let rows = p.rows.iter().take(3);
    Ok(rows
        .map(|e| match e.pick {
            Pick::Command(i) => registry().list[i].id.to_string(),
            _ => e.name.clone(),
        })
        .collect())
}
#[test]
fn a_newcomer_finds_the_command() -> Result<()> {
    let mut a = Studio::new(None)?;
    let mut missed = vec![];
    for (query, commands, _) in NEWCOMER {
        let rows = found(&mut a, query)?;
        if !commands.split(' ').any(|c| rows.iter().any(|r| r == c)) {
            missed.push(format!("{query}: {rows:?}"));
        }
    }
    assert!(missed.is_empty(), "{}", missed.join("\n"));
    Ok(())
}
#[test]
fn a_newcomer_finds_the_topic() {
    let index = Index::new(&Texts::default());
    let mut missed = vec![];
    for (query, _, topics) in NEWCOMER {
        let rows = index.find(query);
        let rows: Vec<&Place> = rows.iter().take(3).map(|f| &f.place).collect();
        // A row of a page leads there as well.
        if !topics.split(' ').any(|t| rows.iter().any(|p| p.topic == t)) {
            missed.push(format!("{query}: {rows:?}"));
        }
    }
    assert!(missed.is_empty(), "{}", missed.join("\n"));
}
/// Every line names what there is, and only what the palette can show.
#[test]
fn every_answer_is_there() {
    let texts = Texts::default();
    let known = help::search::topics(&texts);
    let mut wrong = vec![];
    for (ways, commands, topics) in ASKED {
        for id in commands.split_whitespace() {
            let c = registry().find(id).map(|i| &registry().list[i]);
            if !c.is_some_and(|c| !c.context.fixed() || c.context == Context::Global) {
                wrong.push(format!("command {id}"));
            }
        }
        for id in topics.split_whitespace().filter(|id| !known.iter().any(|t| t.id == **id)) {
            wrong.push(format!("topic {id}"));
        }
        for way in ways.split(',').filter(|w| words(w).is_empty()) {
            wrong.push(format!("nothing in {way:?} of {ways}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
#[test]
fn words_are_read_as_they_are_typed() {
    assert_eq!(plain("How do I make it louder?"), "louder");
    assert_eq!(words("Why can’t I hear the drums?"), ["why", "cant", "i", "hear", "the", "drum"]);
    // What is exact stays where it was, and a word is known before its end.
    let first = |q| commands(q).first().map(|c| c.0);
    assert_eq!(first("loud"), Some("go.mixer"));
    assert_eq!(first("metron"), Some("transport.click"));
    assert!(commands("zzz").is_empty() && commands("").is_empty());
}

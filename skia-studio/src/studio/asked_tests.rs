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
const NEWCOMER: [(&str, &str, &str); 52] = [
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

/// The same in the other languages that come with the program. Whoever asks in
/// German or Spanish gets there as well.
const GERMAN: [(&str, &str, &str); 46] = [
    ("Wie mache ich das lauter?", "go.mixer", "page.mixer"),
    ("warum höre ich nichts", "go.audio", "guide.no-sound"),
    ("kein Ton", "go.audio", "guide.no-sound"),
    ("meine Stimme aufnehmen", "transport.record", "page.recording guide.audio-hardware"),
    ("ein Mikrofon anschließen", "go.audio", "page.audio-device guide.audio-hardware"),
    ("Keyboard anschließen", "go.ports", "page.ports"),
    ("mit der Computertastatur spielen", "keys.piano", "panel.piano"),
    ("Schlagzeug", "browser.popup file.library", "page.pads page.browser"),
    ("einen Effekt hinzufügen", "nest.add", "page.device-list page.devices"),
    ("mehr Hall", "nest.add", "device.Reverb device.ReverbPlus"),
    ("Echo", "nest.add", "device.Echo"),
    ("falscher Ton im Gesang", "clips.events", "page.events"),
    ("langsamer machen", "tempo.type tempo.down", "guide.tempo page.tempo"),
    ("Geschwindigkeit ändern", "tempo.type", "guide.tempo page.tempo"),
    ("Tonart ändern", "key.choose key.change", "page.key"),
    ("höher stimmen", "notes.transpose-up audio.pitch-up", "page.note-tools page.audio-clip"),
    ("Loop", "transport.loop arrange.loop", "page.arranger page.transport"),
    ("einen Abschnitt wiederholen", "arrange.duplicate-time", "page.arranger"),
    ("kopieren und einfügen", "arrange.copy edit.duplicate", "page.arranger page.clips"),
    ("rückgängig", "edit.undo", "page.project page.transport"),
    ("zurück zu gestern", "project.versions", "page.project page.files"),
    ("einen Clip schneiden", "edit.split", "page.arranger page.tools"),
    ("ausblenden", "go.automate go.automation plugin.mix", "guide.fade-out"),
    ("Rauschen entfernen", "nest.add", "device.Gate"),
    ("zu laut", "go.mixer", "page.mixer device.Limiter"),
    ("es knackt", "go.audio", "page.audio-device"),
    ("Verzögerung beim Spielen", "go.audio", "page.audio-device guide.playing"),
    ("Metronom", "transport.click", "page.transport"),
    ("einzählen", "record.page", "page.recording"),
    ("als MP3 speichern", "file.export", "page.export"),
    ("mein Lied teilen", "file.export", "page.export guide.export-files"),
    ("Stems exportieren", "file.export-options file.export-parts", "page.export guide.stems"),
    ("MIDI importieren", "file.browse", "page.files page.exchange"),
    ("wo sind meine Dateien", "project.recent go.start", "page.files page.project"),
    ("dunkler Modus", "view.theme", "page.settings"),
    ("größere Schrift", "view.scale-up", "page.settings guide.window"),
    ("Tastenkürzel", "help.shortcuts", "panel.shortcuts guide.keyboard"),
    ("zwei Bildschirme", "window.open-2", "guide.screens"),
    ("Automation", "go.automate go.automation", "page.automation"),
    ("eine Spur stummschalten", "track.mute", "panel.track-head page.mixer"),
    ("eine Spur löschen", "track.delete", "panel.track-head page.arranger"),
    ("von vorn anfangen", "file.new", "page.files guide.first-song"),
    ("zwei Instrumente gleichzeitig spielen", "midi.split record.arm", "guide.playing"),
    ("diese Spuren an einen Hall schicken", "mixer.add-send", "page.buses"),
    // English goes on working.
    ("make it louder", "go.mixer", "page.mixer"),
    ("crackling", "go.audio", "page.audio-device"),
];
const SPANISH: [(&str, &str, &str); 46] = [
    ("¿Cómo lo hago más fuerte?", "go.mixer", "page.mixer"),
    ("por qué no hay sonido", "go.audio", "guide.no-sound"),
    ("no se oye nada", "go.audio", "guide.no-sound"),
    ("grabar mi voz", "transport.record", "page.recording guide.audio-hardware"),
    ("conectar un micrófono", "go.audio", "page.audio-device guide.audio-hardware"),
    ("conectar un teclado", "go.ports", "page.ports"),
    ("tocar notas con el teclado del ordenador", "keys.piano", "panel.piano"),
    ("batería", "browser.popup file.library", "page.pads page.browser"),
    ("añadir un efecto", "nest.add", "page.device-list page.devices"),
    ("reverberación", "nest.add", "device.Reverb device.ReverbPlus"),
    ("eco", "nest.add", "device.Echo"),
    ("afinar la voz", "clips.events", "page.events"),
    ("más lento", "tempo.type tempo.down", "guide.tempo page.tempo"),
    ("cambiar la velocidad", "tempo.type", "guide.tempo page.tempo"),
    ("cambiar la tonalidad", "key.choose key.change", "page.key"),
    ("subir el tono", "notes.transpose-up audio.pitch-up", "page.note-tools page.audio-clip"),
    ("bucle", "transport.loop arrange.loop", "page.arranger page.transport"),
    ("repetir una sección", "arrange.duplicate-time", "page.arranger"),
    ("copiar y pegar", "arrange.copy edit.duplicate", "page.arranger page.clips"),
    ("deshacer", "edit.undo", "page.project page.transport"),
    ("volver a ayer", "project.versions", "page.project page.files"),
    ("cortar un clip", "edit.split", "page.arranger page.tools"),
    ("fundido de salida", "go.automate go.automation plugin.mix", "guide.fade-out"),
    ("quitar ruido", "nest.add", "device.Gate"),
    ("demasiado fuerte", "go.mixer", "page.mixer device.Limiter"),
    ("se corta el sonido", "go.audio", "page.audio-device"),
    ("retraso cuando toco", "go.audio", "page.audio-device guide.playing"),
    ("metrónomo", "transport.click", "page.transport"),
    ("cuenta atrás", "record.page", "page.recording"),
    ("guardar como MP3", "file.export", "page.export"),
    ("compartir mi canción", "file.export", "page.export guide.export-files"),
    ("exportar stems", "file.export-options file.export-parts", "page.export guide.stems"),
    ("importar MIDI", "file.browse", "page.files page.exchange"),
    ("dónde están mis archivos", "project.recent go.start", "page.files page.project"),
    ("modo oscuro", "view.theme", "page.settings"),
    ("letra más grande", "view.scale-up", "page.settings guide.window"),
    ("atajos de teclado", "help.shortcuts", "panel.shortcuts guide.keyboard"),
    ("dos pantallas", "window.open-2", "guide.screens"),
    ("automatización", "go.automate go.automation", "page.automation"),
    ("silenciar una pista", "track.mute", "panel.track-head page.mixer"),
    ("borrar una pista", "track.delete", "panel.track-head page.arranger"),
    ("empezar de nuevo", "file.new", "page.files guide.first-song"),
    ("tocar dos instrumentos a la vez", "midi.split record.arm", "guide.playing"),
    ("enviar estas pistas a una reverb", "mixer.add-send", "page.buses"),
    ("make it louder", "go.mixer", "page.mixer"),
    ("crackling", "go.audio", "page.audio-device"),
];
#[test]
fn a_newcomer_finds_both_in_another_language() -> Result<()> {
    use crate::{lang, studio::languages};
    for (code, all) in [("de", GERMAN), ("es", SPANISH)] {
        let missed = lang::speaking(None, || -> Result<Vec<String>> {
            let built = languages::BUILT.iter().find(|b| b.code == code).context("no such language")?;
            let mut a = Studio::new(None)?;
            a.prefs.set.language = built.name.into();
            a.language_settle();
            assert!(lang::now().is_some_and(|t| t.code == code), "{code} is not spoken");
            let index = Index::new(&a.desk.help.texts);
            let mut missed = vec![];
            for (query, commands, topics) in all {
                let rows = found(&mut a, query)?;
                if !commands.split(' ').any(|c| rows.iter().any(|r| r == c)) {
                    missed.push(format!("{query}: {rows:?}"));
                }
                let rows = index.find(query);
                let rows: Vec<&Place> = rows.iter().take(3).map(|f| &f.place).collect();
                if !topics.split(' ').any(|t| rows.iter().any(|p| p.topic == t)) {
                    missed.push(format!("{query}: {rows:?}"));
                }
            }
            Ok(missed)
        })?;
        assert!(missed.is_empty(), "{code}:\n{}", missed.join("\n"));
    }
    Ok(())
}

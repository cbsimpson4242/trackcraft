// SPDX-License-Identifier: GPL-3.0-or-later
//! What people ask for in words that the program does not use: each line has
//! such words, the commands that answer them and the topics of the help. The
//! command palette and the search of the help both put these first.

use crate::lang::say;
use std::collections::HashSet;

/// Words on the left, several ways divided by commas, then ids of commands, then
/// topics. All words of a way have to be in the question, in any order. A
/// language has its own ways for each line, which need not be as many.
type Line = (&'static str, &'static str, &'static str);

const ASKED: &[Line] = &[
    // ------------------------------------------------------------- loudness
    (
        "louder, loud, volume, boost, turn up, quiet, quieter, softer, level",
        "go.mixer view.mix nest.add",
        "page.mixer guide.sound-path device.Limiter",
    ),
    ("turn down", "go.mixer view.mix", "page.mixer guide.sound-path"),
    (
        "too loud, clip red, clipping, red light, distort, distorted, distortion",
        "go.mixer nest.add",
        "page.mixer device.Limiter page.mixer-meters",
    ),
    (
        "loudness export, mastering, master song",
        "file.export-options plugin.mix",
        "page.export device.Limiter",
    ),
    (
        "no sound, hear nothing, not hear, cant hear, silent, silence, no audio, mute everything",
        "go.audio track.clear-mutes track.clear-solos",
        "guide.no-sound page.audio-device guide.sound-path",
    ),
    ("sound card, speaker, speakers, headphone, headphones, output", "go.audio go.cue", "page.audio-device page.audio-monitors page.cue"),
    (
        "crackle, crackling, crackles, stutter, stuttering, glitch, glitches, dropout, dropouts, pops, clicks noise, gaps, slow computer, cpu, processor, lag, lagging",
        "go.audio go.engine bounce.in-place",
        "page.audio-device page.engine guide.bounce",
    ),
    (
        "latency, delay play, delay hear, delay key, delay when, late, behind",
        "go.audio cue.late",
        "page.audio-device guide.playing page.audio-check",
    ),
    // ------------------------------------------------------------ recording
    (
        "record, recording, record voice, sing, vocal, vocals, voice, record guitar",
        "transport.record record.arm record.page",
        "page.recording guide.audio-hardware page.takes",
    ),
    (
        "microphone, mic, plug in, plug guitar, input, guitar",
        "go.audio record.arm record.page",
        "page.audio-device guide.audio-hardware page.recording",
    ),
    ("hear myself, monitor, monitoring", "go.cue record.page", "page.recording page.audio-monitors"),
    ("record again, another take, second take", "transport.record arrange.takes", "page.takes panel.take-lanes"),
    ("best part, best take, comp, comping", "arrange.takes takes.best", "panel.take-lanes page.takes"),
    ("count in, count-in, countdown, precount", "record.page transport.click", "page.recording page.transport"),
    ("click track, click, metronome, beat hear", "transport.click click.sound file.export-click", "page.transport page.recording"),
    // ---------------------------------------------------------------- keys
    (
        "connect keyboard, midi keyboard, keyboard nothing, keyboard work, controller, midi device, usb keyboard",
        "go.ports go.midi keys.piano",
        "page.ports guide.playing page.stations",
    ),
    (
        "computer keyboard, play keyboard, typing keyboard, play notes, play piano, piano, letters",
        "keys.piano keys.panel go.ports",
        "panel.piano guide.playing page.keys",
    ),
    (
        "split keyboard, two instruments, both instruments, layer instruments",
        "midi.split midi.heard record.arm",
        "guide.playing page.track-midi",
    ),
    ("stuck note, note hanging, hanging, panic, stop notes", "midi.panic transport.stop", "page.ports guide.playing"),
    // -------------------------------------------------------------- sounds
    (
        "drum, drums, beat, drum beat, drum machine, kick, snare, hihat, hat",
        "browser.popup file.library tools.drums",
        "page.pads page.browser page.note-tools",
    ),
    (
        "instrument, synth, synthesizer, sound, sounds, bass, strings, organ, sample, samples, preset, loops",
        "file.library browser.popup go.instrument",
        "guide.sounds page.browser page.instruments",
    ),
    ("add track, new track, another track, make track", "browser.popup track.duplicate file.library", "page.new-tracks page.browser"),
    (
        "effect, effects, fx, add effect",
        "nest.add browser.popup go.devices",
        "page.device-list page.devices page.browser",
    ),
    ("reverb, room, hall, space, wet", "nest.add browser.popup go.devices", "device.Reverb device.ReverbPlus device.Convolver"),
    ("echo, delay, repeats", "nest.add browser.popup go.devices", "device.Echo device.DelayPlus device.PingPong"),
    ("eq, equalizer, equaliser, treble, muddy, tone", "nest.add browser.popup go.devices", "device.Eq device.EqPlus device.Tilt"),
    (
        "compressor, compress, compression, punch, punchy",
        "nest.add browser.popup go.devices",
        "device.Compressor device.CompPlus device.Transient",
    ),
    ("limiter, limit", "nest.add browser.popup go.devices", "device.Limiter device.TruePeak"),
    (
        "noise, remove noise, hiss, hum, background, noise gate, gate",
        "nest.add browser.popup go.devices",
        "device.Gate device.Expander device.Highpass",
    ),
    (
        "chorus, flanger, phaser, tremolo, distortion add, overdrive, filter, deesser, widen, wide, wider, vocoder",
        "nest.add browser.popup go.devices",
        "page.device-list page.devices",
    ),
    ("sidechain, side chain, duck, ducking, pump, pumping", "nest.add source.choose", "guide.listening device.Compressor device.CompPlus"),
    ("plugin, plugins, plug-in, vst, vst3, clap", "plugin.add plugin.folders plugin.page", "page.plugins panel.plugin-approval"),
    // --------------------------------------------------------- pitch and key
    (
        "tune, tune vocal, out tune, false note, wrong note, off key, pitch correct, pitch correction",
        "clips.events go.notes audio.pitch-up",
        "page.events page.audio-clip page.stretch",
    ),
    (
        "transpose, pitch up, pitch down, pitch, higher, lower note, octave",
        "notes.transpose-up audio.pitch-up clips.events",
        "page.note-tools page.audio-clip page.stretch",
    ),
    ("change key, key song, key, scale, which key", "key.choose key.change", "page.key page.piano"),
    // --------------------------------------------------------------- tempo
    (
        "slower, faster, speed, tempo, bpm, speed up, slow down",
        "tempo.type transport.tap tempo.point",
        "guide.tempo page.tempo page.time",
    ),
    ("speed clip, slower clip, stretch, stretch clip, time stretch, fit tempo, match tempo", "audio.fit go.stretch stretch.page", "page.stretch page.stretch-modes page.audio-clip"),
    ("time signature, 3/4, 6/8, waltz, meter, beats bar", "meter.type meter.add", "guide.tempo page.time"),
    (
        "off time, out time, timing, in time, quantise, quantize, tighten, on beat, sloppy",
        "notes.quantize audio.quantize go.notes",
        "page.note-tools page.audio-clip page.groove",
    ),
    ("swing, groove, shuffle, human, humanize", "go.notes notes.quantize", "page.groove page.note-tools"),
    // ----------------------------------------------------------- arranging
    ("loop, loop section, play again, over and over", "arrange.loop transport.loop launcher.launch", "page.arranger page.transport page.launcher"),
    (
        "repeat, repeat section, duplicate, duplicate section, same again, chorus again",
        "arrange.duplicate-time edit.duplicate range.repeat",
        "page.arranger page.clips",
    ),
    ("copy, paste, copy paste", "arrange.copy arrange.paste edit.duplicate", "page.arranger page.clips"),
    (
        "undo, mistake, go back, take back, revert, oops",
        "edit.undo edit.history project.versions",
        "page.project page.files page.transport",
    ),
    (
        "yesterday, older version, old version, earlier version, go back yesterday, backup, crash, crashed, lost, recover, restore",
        "project.versions file.open-backup record.recover",
        "page.project page.files page.start",
    ),
    ("cut, cut clip, split, chop, slice, divide", "edit.split tool.knife audio.slice", "page.arranger page.tools page.audio-clip"),
    ("trim, shorten, shorter clip, crop, length clip", "audio.crop edit.split", "page.arranger page.clip page.audio-clip"),
    ("move clip, move, drag, shift", "arrange.nudge-right arrange.carry-down tool.pointer", "page.arranger page.tools"),
    ("join, glue, merge, combine, consolidate", "bounce.join audio.consolidate", "page.bounce page.clips"),
    ("remove silence, delete section, remove section, delete bars, shorten song, cut out", "arrange.delete-time arrange.range-clips", "page.arranger"),
    ("insert silence, add bars, make room, empty bars, longer song", "arrange.insert-time arrange.range-clips", "page.arranger"),
    ("verse, chorus part, section, parts, marker, name part", "marker.add marker.list", "page.markers page.arranger"),
    ("backwards, backward, reverse", "audio.reverse range.reverse", "page.audio-clip page.arranger"),
    (
        "fade, fade out, fade in, fadeout, end song, ending",
        "go.automate go.automation plugin.mix",
        "guide.fade-out page.clips page.automation",
    ),
    ("crossfade, cross fade, smooth cut, blend", "takes.fade-shorter go.clip", "page.clips page.clip page.audio-clip"),
    ("chord, chords, melody, write notes, draw notes, piano roll, midi notes, edit notes", "go.notes tool.pencil browser.popup", "page.piano page.midi guide.first-song"),
    // ---------------------------------------------------------- automation
    (
        "volume over time, turn over time, change over time, automate, automation, knob move",
        "go.automate lanes.open go.automation",
        "page.automation page.lanes guide.fade-out",
    ),
    ("wobble, lfo, modulate, modulation, move itself", "go.modulators", "page.modulation panel.modulators panel.assigning"),
    // --------------------------------------------------------------- tracks
    ("mute, silence track, turn off track", "track.mute mixer.mute rest.track", "panel.track-head page.mixer page.rest"),
    ("solo, only one track, hear one", "track.solo track.solo-only track.clear-solos", "panel.track-head page.mixer"),
    ("delete track, remove track", "track.delete track.mute", "panel.track-head page.arranger"),
    ("send track, send reverb, send echo, send bus, reverb bus, share reverb", "mixer.add-send go.routing", "page.buses page.mixer"),
    ("group, folder, submix, bus", "track.group go.routing mixer.add-send", "page.folders page.buses"),
    ("rename, name track", "track.rename arrange.name", "panel.track-head panel.inspector"),
    ("color, colour", "track.color-next arrange.color-next view.note-colors", "panel.track-head guide.note-colors"),
    ("pan, left right, one side, balance", "go.mixer view.mix", "page.mixer page.device-list"),
    // --------------------------------------------------------------- files
    (
        "mp3, wav, flac, save as mp3, save as wav, bounce song, render, export, make file, finish song, audio file",
        "file.export file.export-options",
        "page.export guide.export-files guide.first-song",
    ),
    ("share, share song, send song, send friend, upload, burn", "file.export file.export-options project.collect", "page.export guide.export-files page.files"),
    ("stems, each track file, separate tracks, export tracks", "file.export-options file.export-parts stems.split", "page.export guide.stems guide.export-files"),
    ("vocals song, remove vocal, karaoke, separate song, instrumental", "stems.split", "guide.stems guide.stem-types"),
    (
        "midi file, import midi, open midi, load midi",
        "file.browse file.exchange file.export-midi",
        "page.files page.exchange page.midi",
    ),
    (
        "open, load, import, import audio, open wav, open mp3, load song, add song, add file, insert audio, load wav",
        "file.browse file.library",
        "page.files page.browser page.exchange",
    ),
    (
        "where files, find files, my files, lost files, where saved, missing file, folder files, where project",
        "project.recent go.start go.session",
        "page.files page.project page.start",
    ),
    ("save, save song, keep", "file.save file.save-as project.collect", "page.files page.project"),
    ("start over, new song, blank, begin again, empty project, new project", "file.new project.templates", "page.files guide.first-song page.templates"),
    ("other program, another program, move program", "file.exchange file.export-dawproject", "page.exchange page.files"),
    // -------------------------------------------------------------- looking
    ("dark, dark mode, light mode, bright, theme, colours program, skin", "view.theme go.settings", "page.settings"),
    (
        "bigger text, text bigger, text small, bigger, font, too small, read, larger, tiny",
        "view.scale-up view.scale-auto view.scale-down",
        "page.settings guide.window guide.screens",
    ),
    ("full screen, fullscreen", "window.full", "guide.screens page.windows"),
    ("two screen, second screen, second monitor, two monitor, two window", "window.open-2 window.panels display.dual-edit", "guide.screens page.windows page.displays"),
    ("zoom, see more, see whole, whole song", "view.fit view.zoom-in view.zoom-out", "page.arranger guide.pointer"),
    (
        "shortcut, shortcuts, hotkey, hotkeys, keys list, which key, change shortcut",
        "help.shortcuts help.keys",
        "panel.shortcuts guide.keyboard",
    ),
    ("help, learn, tutorial, manual, how start, beginner, first song, begin", "help.tour help.manual go.help", "guide.first-song guide.help guide.window"),
    ("settings, preferences, options", "go.settings go.audio", "page.settings page.audio"),
    ("tune guitar, tuner", "nest.add browser.popup", "device.Tuner"),
    ("live, perform, launch, launcher, jam", "go.launcher launcher.launch", "page.launcher"),
];

/// Words that carry nothing by themselves.
const FILLER: &str =
    "a, about, am, an, and, any, are, as, at, be, but, can, change, could, do, does, for, from, get, give, \
     has, have, how, i, if, im, in, into, is, it, its, just, like, make, me, my, need, of, on, one, or, \
     please, put, set, should, so, some, something, than, that, the, them, there, this, to, use, want, was, \
     way, what, when, where, which, while, why, will, with, would, you, your";

/// Questions are asked in the chosen language, or in English.
fn fillers() -> HashSet<&'static str> {
    [FILLER, say(FILLER)].into_iter().flat_map(|all| all.split(", ")).collect()
}
/// The words of a text in small letters, without signs and in the singular.
fn words(text: &str) -> Vec<String> {
    let low = text.to_lowercase().replace(['\'', '’'], "");
    let split = low.split(|c: char| !c.is_alphanumeric() && c != '/' && c != '-');
    split.filter(|w| !w.is_empty()).map(single).collect()
}
fn single(word: &str) -> String {
    let long = word.chars().count() > 3;
    match word.strip_suffix('s').filter(|_| long && !word.ends_with("ss")) {
        Some(one) => one.into(),
        None => word.into(),
    }
}
/// What is left of a question without the words that say nothing.
pub fn plain(query: &str) -> String {
    let filler = fillers();
    let own = |w: &&str| !filler.contains(w.trim_matches(|c: char| !c.is_alphanumeric()));
    let low = query.to_lowercase();
    let left: Vec<&str> = low.split_whitespace().filter(own).collect();
    left.join(" ").trim_matches(['?', '¿', '!', '¡', '.', ',']).into()
}

#[derive(Clone, Copy)]
enum Side {
    Commands,
    Topics,
}
/// What answers a question, with how well it fits beside names that do.
fn answers(query: &str, side: Side) -> Vec<(&'static str, i32)> {
    let (asked, filler) = (words(query), fillers());
    let typed = asked.last().filter(|w| w.chars().count() > 2);
    let telling = asked.iter().filter(|w| !filler.contains(w.as_str())).count() as i32;
    let mut out: Vec<(&'static str, i32)> = vec![];
    for (ways, commands, topics) in ASKED {
        let fit = |way: &str, ends: bool| {
            let way = words(way);
            // Other languages have more endings than the one of the plural.
            let bent = |q: &String, w: &String| {
                let long = q.strip_prefix(w.as_str()).map_or(usize::MAX, |end| end.chars().count());
                ends && w.chars().count() > 3 && long < 4
            };
            // The last word may still be on its way.
            let there = |w: &String| {
                asked.iter().any(|q| q == w || bent(q, w)) || typed.is_some_and(|t| t.len() * 2 > w.len() && w.starts_with(t.as_str()))
            };
            let all = way.iter().all(there);
            let own = way.iter().filter(|w| !filler.contains(w.as_str())).count() as i32;
            // Nothing else was said, so this is what is meant.
            let whole = if telling <= own { 60 } else { 0 };
            all.then_some(75 + 55 * way.len() as i32 - 12 * (telling - own).max(0) + whole)
        };
        let here = say(ways);
        let english = ways.split(',').filter_map(|w| fit(w, false));
        let here = here.split(',').filter(|_| here != *ways).filter_map(|w| fit(w, true));
        let Some(best) = english.chain(here).max() else {
            continue;
        };
        let ids = match side {
            Side::Commands => commands,
            Side::Topics => topics,
        };
        for (place, id) in ids.split_whitespace().enumerate() {
            let worth = best - place as i32 * 4;
            match out.iter_mut().find(|o| o.0 == id) {
                Some(known) => known.1 = known.1.max(worth),
                None => out.push((id, worth)),
            }
        }
    }
    out
}
/// Ids of commands that do what is asked for.
pub fn commands(query: &str) -> Vec<(&'static str, i32)> {
    answers(query, Side::Commands)
}
/// Ids of topics that tell about it.
pub fn topics(query: &str) -> Vec<(&'static str, i32)> {
    answers(query, Side::Topics)
}

#[cfg(test)]
#[path = "asked_tests.rs"]
mod tests;

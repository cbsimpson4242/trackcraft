// SPDX-License-Identifier: GPL-3.0-or-later
//! Which topic a page, a set of keys or a control has, and how to get to what
//! a topic is about. A new page is missed by the compiler here.
use super::things;
use crate::studio::{
    commands::Context,
    controls::{Control, Sheet},
    device, modulation, nest,
    wires::Face,
};

/// The topic of a set of controls.
pub fn of_sheet(sheet: Sheet) -> &'static str {
    match sheet {
        Sheet::Files => "page.files",
        Sheet::Session => "page.session",
        Sheet::Cue => "page.cue",
        Sheet::Outgoing => "page.files-out",
        Sheet::Engine => "page.engine",
        Sheet::Wires => "page.audio",
        Sheet::Master => "page.export",
        Sheet::Project => "page.project",
        Sheet::Settings => "page.settings",
        Sheet::Display => "page.display-system",
        Sheet::Exchange => "page.exchange",
        Sheet::Takes => "page.takes",
        Sheet::Recording => "page.recording",
        Sheet::Clip => "page.clip",
        Sheet::Bounce => "page.bounce",
        Sheet::Stretch => "page.stretch",
        Sheet::Midi => "page.midi",
        Sheet::Detail => "page.note-detail",
        Sheet::NoteFx => "page.notefx",
        Sheet::Instrument => "page.instruments",
        Sheet::Ports => "page.ports",
        Sheet::Mappings => "page.mappings",
        Sheet::Remotes => "page.remotes",
        Sheet::TrackMidi => "page.track-midi",
        Sheet::Controllers => "page.stations",
        Sheet::Network => "page.network",
        Sheet::Inserts => "page.inserts",
        Sheet::Buses => "page.buses",
        Sheet::Sound => "page.sound",
        Sheet::Hosted => "page.plugins",
        Sheet::Time => "page.time",
        Sheet::Patch => "page.patch-list",
        Sheet::Modulators => "page.modulation",
        Sheet::Automation => "page.automation",
        Sheet::Audio => "page.audio-clip",
        Sheet::Container => "page.container",
        Sheet::Sync => "page.sync",
        Sheet::SyncMidi => "page.sync-midi",
        Sheet::Touch => "page.touch",
    }
}
/// The topic of a part of the audio page.
pub(in crate::studio) fn of_face(face: Face) -> &'static str {
    match face {
        Face::Device => "page.audio-device",
        Face::Set => "page.audio-set",
        Face::Check => "page.audio-check",
        Face::Monitors => "page.audio-monitors",
        Face::Connectors => "page.audio-connectors",
        Face::Hardware => "page.audio-hardware",
        Face::Used => "page.audio-used",
        Face::Missing => "page.audio-missing",
    }
}
/// The part of the audio page that has a control. Two of them are in all.
fn face_of(group: &str, label: &str) -> Option<Face> {
    Some(match (group, label) {
        ("Audio", "Page" | "Back to settings") => return None,
        ("Audio", "State") | ("Device" | "Channels" | "Now" | "Server transport", _) => {
            Face::Device
        }
        ("The set" | "Devices of the set" | "Chosen device" | "How it runs", _) => Face::Set,
        (
            "System check" | "Real-time priority" | "Limits of the user" | "Processor and timer"
            | "The device as asked" | "MIDI ports",
            _,
        ) => Face::Check,
        ("Audio", "Clashes" | "More in use")
        | (
            "Outputs in use" | "Inputs in use" | "Clock offsets" | "Plug-ins"
            | "Ports of the clock",
            _,
        ) => Face::Used,
        ("Audio", _) | ("Not on this device" | "More of them" | "Even more", _) => Face::Missing,
        ("Main speakers" | "Second speakers" | "Headphones" | "For all", _) => Face::Monitors,
        ("Test signal" | "Round trip" | "Hardware devices" | "Real time", _) => Face::Hardware,
        _ => Face::Connectors,
    })
}
/// The topic of a set of keys.
pub fn of_context(context: Context) -> &'static str {
    match context {
        Context::Global => "guide.keyboard",
        Context::Notes => "page.piano",
        Context::NoteTools => "page.note-tools",
        Context::NoteSteps => "page.step-input",
        Context::Launcher => "page.launcher",
        Context::Curve => "page.automation",
        Context::Audio => "page.audio-clip",
        Context::Events => "page.events",
        Context::Stretch => "page.stretch-modes",
        Context::Carried => "page.event-curves",
        Context::Blocks => "page.automation-clips",
        Context::Device => "page.device",
        Context::Devices => "page.devices",
        Context::Canvas => "page.modular",
        Context::Arrange => "page.arranger",
        Context::Takes => "panel.take-lanes",
        Context::Strands => "page.lanes",
        Context::Inspector => "panel.inspector",
        Context::Spread => "panel.histograms",
        Context::Mixer => "page.mixer",
        Context::Rows => "page.step-rows",
        Context::Modulators => "panel.modulators",
        Context::Drawn => "page.modulation",
        Context::Assigning => "panel.assigning",
        Context::ZoneMap | Context::Sample => "page.sampler",
        Context::Sheet(sheet) => of_sheet(sheet),
        Context::Text => "panel.text",
        Context::Comment => "panel.comment",
        Context::Board => "panel.curves",
        Context::Bench => "panel.wavetable",
        Context::Mixing => "panel.colors",
        Context::Chooser => "panel.parameters",
        Context::Browser => "page.browser",
        Context::Start => "page.start",
        Context::Stock => "page.templates",
        Context::Modules => "panel.modules",
        Context::List => "panel.palette",
        Context::Tree => "page.device-list",
        Context::Pins => "panel.pins",
        Context::Help | Context::Manual => "guide.help",
    }
}
/// The topic that tells of a control. Settings of devices, instruments and
/// modulators are told with the thing they belong to, and give nothing here.
pub fn of_control(c: &Control) -> Option<&'static str> {
    Some(match (c.sheet, c.group, c.label) {
        (Sheet::Sound, device::GROUP, label) => {
            // What chooses a band or a point is no setting of its own.
            return (!things::of_devices().contains(label)).then_some("page.device");
        }
        (Sheet::Modulators, group, label) => {
            let own = modulation::settings();
            let own = own.iter().any(|s| (s.0, s.1) == (group, label));
            if own && things::of_modulators().contains(label) {
                return None;
            }
            of_sheet(c.sheet)
        }
        // They belong to the sort of container that has them.
        (Sheet::Container, nest::page::SETTINGS, _) => return None,
        (Sheet::Instrument, "Instrument", "Oscillator" | "Table" | "Remove table")
        | (Sheet::Instrument, "From a file" | "From audio", _) => "guide.wavetables",
        (Sheet::Instrument, "Pad" | "Pad strip" | "Level" | "Character", _)
        | (Sheet::Instrument, "Sound", "Tune" | "Decay") => "page.pads",
        // It only counts, and is no setting.
        (Sheet::Instrument, "Voice stack", "Most voices") => "page.instruments",
        (Sheet::Instrument, "Instrument", "First key" | "Soft clip" | "Output") => "page.pads",
        (
            Sheet::Instrument,
            "Instrument",
            "Page" | "Kind" | "Preset" | "Listen" | "Reset" | "To a patch",
        )
        | (
            Sheet::Instrument,
            "Factory sounds" | "More sounds" | "Your sounds" | "Even more sounds",
            _,
        ) => "page.instruments",
        (
            Sheet::Instrument,
            "Instrument" | "Keys" | "Range" | "Loop" | "Marker" | "Playing" | "Blend" | "Choke"
            | "Own envelope" | "Cut" | "To keys" | "Together" | "Sampler file" | "Slice values"
            | "Variants",
            _,
        ) => "page.sampler",
        (Sheet::Instrument, "Clip stretch", _) => "sampler-mode.Stretched",
        (Sheet::Instrument, ..) => return None,
        (Sheet::Wires, group, label) => face_of(group, label).map_or("page.audio", of_face),
        (Sheet::NoteFx, "This row" | "All rows" | "Clip" | "Pattern" | "Strings", _)
        | (Sheet::NoteFx, "Note effects", "Row" | "Value" | "Mute row" | "Pattern" | "Use pattern" | "Randomize row" | "Shift row" | "Row channel") => "page.step-rows",
        (Sheet::NoteFx, "Play when" | "Repeats" | "In loops 1-4" | "In loops 5-8", _)
        | (Sheet::NoteFx, "Note effects", "Selected" | "Mute" | "Clear all") => "page.operators",
        (Sheet::NoteFx, "Shuffle" | "Accent" | "Random choices", _)
        | (Sheet::NoteFx, "Note effects", "Groove" | "This track" | "This clip") => "page.groove",
        (Sheet::Settings, "Library", _) => "page.settings-library",
        (Sheet::Settings, "Playing", "Solos") => "panel.track-head",
        (Sheet::Settings, "Displays", "Meter law") => "page.mixer-meters",
        _ => of_sheet(c.sheet),
    })
}

/// What opens the thing that a topic is about: the ids of one command, or of
/// several that follow each other. The kinds of devices, modulators and modules
/// have ways of their own.
pub const WAYS: &[(&str, &str)] = &[
    ("guide.help", "go.help"),
    ("page.transport", "view.arrange"),
    ("page.arranger", "view.arrange"),
    ("page.markers", "marker.list"),
    ("page.key", "key.choose"),
    ("page.files", "file.browse"),
    ("page.session", "go.session"),
    ("page.engine", "go.engine"),
    ("page.cue", "go.cue"),
    ("page.bounce", "bounce.page"),
    ("page.rest", "view.arrange"),
    ("page.follow", "go.launcher"),
    ("page.tempo", "view.arrange tempo.curve"),
    ("page.audio", "go.audio"),
    ("page.audio-device", "go.audio-device"),
    ("page.audio-monitors", "go.audio-monitors"),
    ("page.audio-connectors", "go.audio-connectors"),
    ("page.audio-hardware", "go.audio-hardware"),
    ("page.audio-set", "go.audio-set"),
    ("page.audio-check", "go.audio-check"),
    ("page.audio-used", "go.audio-used"),
    ("page.audio-missing", "go.audio-missing"),
    ("page.export", "file.export-options"),
    ("page.project", "project.page"),
    ("page.start", "go.start"),
    ("page.templates", "go.templates"),
    ("page.new-tracks", "track.new"),
    ("page.settings", "go.settings"),
    ("page.display-system", "go.display"),
    ("page.exchange", "file.exchange"),
    ("page.files-out", "go.files-out"),
    ("page.windows", "window.panels"),
    ("panel.pins", "pins.focus"),
    ("page.displays", "display.choose"),
    ("page.browser", "file.library"),
    ("panel.browser-window", "browser.popup"),
    ("page.project-inside", "file.library"),
    ("page.presets", "preset.replace"),
    ("page.previews", "file.library"),
    ("page.collections", "file.library"),
    ("page.settings-library", "go.settings"),
    ("page.takes", "go.takes"),
    ("page.recording", "record.page"),
    ("panel.take-lanes", "view.arrange arrange.takes"),
    ("panel.slot-automation", "go.launcher"),
    ("panel.choices", "view.mix"),
    ("panel.patterns", "view.arrange clips.pattern"),
    ("page.clip", "go.clip"),
    ("page.stretch", "go.stretch"),
    ("page.audio-clip", "go.notes"),
    ("page.piano", "go.notes"),
    ("page.note-tools", "go.notes notes.tools"),
    ("page.midi", "go.midi"),
    ("page.notefx", "go.note-effects"),
    ("page.step-rows", "rows.open"),
    ("page.instruments", "go.instrument"),
    ("page.sampler", "go.instrument"),
    ("page.pads", "go.instrument"),
    ("page.ports", "go.ports"),
    ("page.mappings", "go.mappings"),
    ("page.controllers", "go.mappings"),
    ("page.remotes", "go.remotes"),
    ("page.track-midi", "go.track-midi"),
    ("page.stations", "go.controllers"),
    ("page.network", "go.network"),
    ("page.launcher", "go.launcher"),
    ("page.lanes", "view.arrange lanes.open"),
    ("page.events", "go.notes"),
    ("page.tools", "view.arrange tool.pointer"),
    ("page.layers", "go.notes layers.show"),
    ("page.stretch-modes", "stretch.page"),
    ("page.event-operators", "go.notes"),
    ("page.event-curves", "go.notes"),
    ("page.relative", "view.arrange lanes.open"),
    ("page.lane-rules", "view.arrange lanes.open"),
    ("page.random-ranges", "view.arrange lanes.open"),
    ("page.automation-clips", "view.arrange lanes.open"),
    ("page.touch", "go.touch"),
    ("page.keys", "go.keys"),
    ("panel.ring", "touch.ring"),
    ("page.sync", "go.sync"),
    ("page.sync-midi", "go.sync-midi"),
    ("page.inserts", "go.inserts"),
    ("page.buses", "go.routing"),
    ("page.mixer", "view.mix"),
    ("page.mixer-lanes", "view.mix mixer.lanes"),
    ("page.mixer-meters", "view.mix mixer.tall"),
    ("page.mixer-devices", "view.mix mixer.pictures"),
    ("page.mixer-layers", "view.mix"),
    ("page.mixer-remotes", "view.mix mixer.knobs"),
    ("page.devices", "go.devices"),
    ("page.sound", "go.sound"),
    ("page.device", "go.device"),
    ("page.device-list", "nest.focus"),
    ("page.container", "nest.container"),
    ("page.plugins", "plugin.page"),
    ("panel.plugin-approval", "plugin.add"),
    ("page.time", "go.time"),
    ("page.modular", "go.patch"),
    ("page.modulation", "go.modulators"),
    ("page.automation", "go.automation"),
    ("panel.parameters", "go.automation automation.choose"),
    ("panel.inspector", "view.inspect"),
    ("panel.histograms", "view.inspect"),
    ("panel.track-ports", "view.inspect"),
    ("panel.piano", "keys.panel"),
    ("panel.palette", "help.palette"),
    ("panel.shortcuts", "help.shortcuts"),
];
pub fn way(topic: &str) -> Option<&'static str> {
    WAYS.iter().find(|w| w.0 == topic).map(|w| w.1)
}

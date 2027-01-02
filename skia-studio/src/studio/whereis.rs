// SPDX-License-Identifier: GPL-3.0-or-later
//! Where on the screen a command is, for whoever has no key for it: the
//! control that does the same, or why there is none. The shortcuts page says
//! it for every command without a key. A new command that is on no page and in
//! no line here is found by the test below.
use super::{
    commands::{registry, Context, Run, QUICK},
    controls::{self, Control, Sheet},
    pins,
    roll::tools::desk,
};
use Spot::*;

/// What does the same as a command.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Spot {
    /// A control on a page, and whether the right button does it.
    Page(Control, bool),
    /// A row of the note tools: its page and its name.
    Note(usize, &'static str),
    /// Something else on the screen. What is in “these” is written there.
    On(&'static str),
    /// Nothing, and why.
    No(&'static str),
}
/// A line for one command, or for all whose names begin like this.
enum Is {
    At(Sheet, &'static str, &'static str),
    Text(&'static str),
    None(&'static str),
}
use Is::{At, None as Nothing, Text};

const PRESETS: Is = Nothing("Presets are saved from the thing that they are of, which has no button for it");
const VIEW: Is = Nothing("It changes only how much is seen");

#[rustfmt::skip]
const LINES: &[(&str, Is)] = &[
    ("transport.tap", Text("Click the tempo in the bar above, once for every beat")),
    ("transport.click", At(Sheet::Cue, "Listening", "Metronome")),
    ("tempo.point", Text("Click the curve in the tempo lane")),
    ("tempo.remove", Text("Right-click a point of the curve in the tempo lane")),
    ("tempo.curve", Text("Click the name of the tempo lane")),
    ("tempo.next", At(Sheet::Time, "Navigate", "Next")),
    ("tempo.previous", At(Sheet::Time, "Navigate", "Previous")),
    ("tempo.*", Text("Drag the tempo in the bar above, or turn the wheel over it")),
    ("meter.type", Text("Click the meter in the bar above")),
    ("meter.add", Text("Double-click the strip with the meters in the tempo lane")),
    ("meter.remove", Text("Right-click the meter in the tempo lane")),
    ("meter.later", Text("Drag the meter in the tempo lane to another bar")),
    ("meter.earlier", Text("Drag the meter in the tempo lane to another bar")),
    ("meter.shorter", Text("Click the meter in the bar above and type another")),
    ("meter.longer", Text("Click the meter in the bar above and type another")),
    ("meter.*", Text("Turn the wheel over the meter in the bar above")),
    ("go.key-devices", Text("Add the device for the channel key from the list of devices")),
    ("engine.*", At(Sheet::Engine, "Engine", "Cores")),
    ("go.audio-*", At(Sheet::Wires, "Audio", "Page")),
    ("audio.dim", At(Sheet::Wires, "Main speakers", "Dim")),
    ("audio.mono", At(Sheet::Wires, "Main speakers", "Mono")),
    ("audio.main", At(Sheet::Wires, "Main speakers", "Heard")),
    ("audio.second", At(Sheet::Wires, "Second speakers", "Heard")),
    ("audio.phones", At(Sheet::Wires, "Headphones", "Heard")),
    ("file.save-as", Text("Right-click “Save” on the Session page")),
    ("file.save-copy", Nothing("“Save” writes to the file that is open, and there is no button for another one")),
    ("file.open-backup", Nothing("It goes back behind the last save, which no button should do by mistake")),
    ("midi.heard", At(Sheet::Takes, "Track", "Heard")),
    ("midi.split", At(Sheet::TrackMidi, "Keys it takes", "Lowest key")),
    ("midi.whole", At(Sheet::TrackMidi, "Keys it takes", "Highest key")),
    ("click.sound", At(Sheet::Cue, "Metronome", "Sound")),
    ("click.first", At(Sheet::Cue, "Metronome", "First beat")),
    ("click.louder", At(Sheet::Cue, "Metronome", "Volume")),
    ("click.softer", At(Sheet::Cue, "Metronome", "Volume")),
    ("click.accents", At(Sheet::Cue, "Accents", "Whole bar")),
    ("click.usual", Text("Right-click “Whole bar” under “Accents” on the “Cue” page")),
    ("out.copy", Text("Click a row of “Selected here” on the “Files out” page")),
    ("out.show", Text("Right-click a row of “Selected here” on the “Files out” page")),
    ("out.tracks", At(Sheet::Outgoing, "Selected here", "Tracks")),
    ("out.loop", At(Sheet::Outgoing, "Selected here", "Loop range")),
    ("out.take", At(Sheet::Outgoing, "Selected here", "Take")),
    ("out.slice", At(Sheet::Outgoing, "Selected here", "Slice")),
    ("out.preset", At(Sheet::Outgoing, "Selected here", "Preset")),
    ("out.made", Text("Click the first row of “Made lately” on the “Files out” page")),
    ("file.export-which", At(Sheet::Master, "Files", "Parts")),
    ("file.rename-project", At(Sheet::Project, "Notes", "Title")),
    ("browser.popup", Nothing("It shows the browser as a window for the place that has the keys")),
    ("preset.next", Text("Scroll the presets in the browser and choose one")),
    ("preset.previous", Text("Scroll the presets in the browser and choose one")),
    ("preset.*", PRESETS),
    ("project.rate-down", At(Sheet::Project, "Sound", "Sample rate")),
    ("project.close", Text("The cross on the tab of the project")),
    ("project.next", Text("Click the tab of the project")),
    ("project.previous", Text("Click the tab of the project")),
    ("project.move-*", Text("Drag the tab of the project")),
    ("edit.undo", Text("The arrow for undo in the bar above")),
    ("edit.redo", Text("The arrow for redo in the bar above")),
    ("edit.split", Text("The button that splits clips in the bar above")),
    ("edit.next-clip", Text("Click the clip")),
    ("edit.previous-clip", Text("Click the clip")),
    ("snap.division", Text("The value of the grid beside the magnet, in the strip of tools")),
    ("snap.*", Text("The buttons for the grid beside the magnet, in the strip of tools")),
    ("track.new", Text("The button with the plus above the heads of the tracks")),
    ("view.follow", Text("The button with the playhead beside “Overview”")),
    ("tool.use*", Text("Choose the tool in the strip of tools, and click with it")),
    ("select.*", Text("Drag a frame around clips, or click them with Ctrl or Shift held")),
    ("layers.show", Nothing("It opens the editor for all clips that are selected")),
    ("view.arrange", Text("“Arrange” at the top right")),
    ("view.mix", Text("“Mix” at the top right")),
    ("view.edit", Text("“Edit” at the top right")),
    ("view.stems", Text("“Stems” above the strips of the mixer")),
    ("view.inspector", Text("The small arrow at the head of the inspector")),
    ("view.left", Text("The arrows at the right end of the strip of tools, or the wheel")),
    ("view.right", Text("The arrows at the right end of the strip of tools, or the wheel")),
    ("view.zoom-in", Text("The magnifiers at the right end of the strip of tools")),
    ("view.zoom-out", Text("The magnifiers at the right end of the strip of tools")),
    ("view.zoom-back", Text("The arrow that turns back, beside “Overview”")),
    ("view.up", Text("The arrow for earlier tracks, or the wheel")),
    ("view.down", Text("The arrow for later tracks, or the wheel")),
    ("view.inspect", Text("Click a row of the inspector")),
    ("view.switch", Text("Click the arrangement or the panel")),
    ("view.dock-*", Text("Drag the edge between the arrangement and the panel")),
    ("view.side-*", Text("Drag the edge of the inspector")),
    ("view.rows-taller", Text("Drag the lower edge of a track")),
    ("view.rows-shorter", Text("Drag the lower edge of a track")),
    ("view.rows-fit", VIEW),
    ("view.rows-*", At(Sheet::Settings, "Look", "Track height")),
    ("view.scale-*", At(Sheet::Settings, "Look", "Interface scale")),
    ("view.theme", At(Sheet::Settings, "Look", "Theme")),
    ("view.*", VIEW),
    ("marker.add", Text("Double-click the row of markers")),
    ("marker.rename", Text("Double-click the marker")),
    ("marker.remove", Text("Right-click the marker")),
    ("marker.move", Text("Drag the marker")),
    ("marker.*", Text("Click the marker")),
    ("key.change", At(Sheet::Time, "Key", "From list")),
    ("key.next", Text("Click the key in the row of keys above the tracks")),
    ("key.previous", Text("Click the key in the row of keys above the tracks")),
    ("key.*", Text("Drag the key in the row of keys above the tracks")),
    ("track.rename", Text("Double-click the name in the mixer, or “Name” in the inspector")),
    ("track.bounce", At(Sheet::Bounce, "Bounce", "To files")),
    ("track.next", Text("Click the track")),
    ("track.previous", Text("Click the track")),
    ("track.up", Text("Drag the track by its name")),
    ("track.down", Text("Drag the track by its name")),
    ("track.folder-bus", Text("“Bus” in the inspector of a folder")),
    ("track.fold*", Text("Click the arrow before the name of the folder")),
    ("track.color-*", Text("“Color” in the inspector")),
    ("track.taller", Text("Drag the lower edge of the track, or “Height” in the inspector")),
    ("track.shorter", Text("Drag the lower edge of the track, or “Height” in the inspector")),
    ("track.solo-only", Text("Click S on the track with Shift held")),
    ("track.solo-safe", Text("Right-click S on the track")),
    ("track.new-plain", Text("The button with the plus above the heads of the tracks")),
    ("track.new-*", Text("The button with the plus above the heads of the tracks, which asks for the kind")),
    ("track.side*", Text("A and B on the strip in the mixer")),
    ("track.delete", At(Sheet::Clip, "Track", "Remove track")),
    ("track.*", Nothing("The rows of tracks have no buttons but those for sound")),
    ("cue.louder", At(Sheet::Cue, "Cue", "Level")),
    ("cue.softer", At(Sheet::Cue, "Cue", "Level")),
    ("cue.mix-*", At(Sheet::Cue, "Cue", "Mix")),
    ("cue.outputs", At(Sheet::Cue, "Listening", "Outputs")),
    ("cue.metronome", At(Sheet::Cue, "Listening", "Metronome")),
    ("fade.curve", At(Sheet::Cue, "Crossfader", "Curve")),
    ("fade.*", At(Sheet::Cue, "Crossfader", "Position")),
    ("rest.device", Text("Click the switch of the device in the mixer with Shift held")),
    ("rest.track", Text("Click M in the mixer with Shift held, or “Active” in the inspector")),
    ("rest.clip", Text("“Active” in the inspector of the clip")),
    ("color.*", Text("The colored square of a “Color” row in the inspector, or “Any color” in the launcher")),
    ("comment.*", Text("“Comment” in the inspector of what is chosen")),
    ("touch.mode", At(Sheet::Touch, "Fingers", "Touch mode")),
    ("touch.ring", Text("Rest a finger or the pen on something")),
    ("keys.layout", At(Sheet::Touch, "Keys page", "Layout")),
    ("sync.lead", At(Sheet::Sync, "In the session", "Led by")),
    ("sync.follow", At(Sheet::SyncMidi, "Follow", "Follow a port")),
    ("sync.send", At(Sheet::SyncMidi, "Port", "Clock")),
    ("shape.choose", Text("The pictures in the window for drawn curves")),
    ("shape.edit", Text("“Edit curve” beside the drawn curve")),
    ("shape.save", Text("“Save” in the window for drawn curves")),
    ("table.choose", Text("The list in the window for wavetables")),
    ("table.edit", Text("“Edit table” beside the wavetable")),
    ("table.save", Text("“Save” in the window for wavetables")),
    ("stem.solo", Text("S on the strip of the type in the stems view of the mixer")),
    ("stem.mute", Text("M on the strip of the type in the stems view of the mixer")),
    ("stem.trim-*", Text("The fader of the type in the stems view of the mixer")),
    ("stem.select", Text("Click the strip of the type in the stems view of the mixer")),
    ("stem.disarm", Nothing("It is for all tracks of a type at once, and strips of types cannot be armed")),
    ("stem.color", Nothing("It is for all tracks of a type at once, and strips of types have no color")),
    ("stem.*", Text("“Stem type” in the inspector")),
    ("window.next", Text("Click the other window")),
    ("window.close", Text("The button that the desktop gives the window")),
    ("window.full", Nothing("The desktop decides what a button of the window does")),
    ("window.*", Text("The button beside the tabs of the pages, which lists where a panel can go")),
    ("display.*", Text("The button beside the tabs of the pages, which lists the display profiles")),
    ("go.start", Text("The small house before the tabs of the projects")),
    ("go.stretch", Text("Right-click “Stretch” on the Clip page")),
    ("go.templates", Text("“Templates” on the start page")),
    ("go.automate", Text("Click the control with Alt held")),
    ("go.ports", At(Sheet::Settings, "Playing notes", "Controllers")),
    ("go.mappings", At(Sheet::Ports, "MIDI ports", "Show")),
    ("go.remotes", At(Sheet::Ports, "MIDI ports", "Show")),
    ("go.track-midi", At(Sheet::Ports, "MIDI ports", "Show")),
    ("go.routing", At(Sheet::Inserts, "Files", "Buses and sends")),
    ("go.inserts", At(Sheet::Hosted, "Plug-in", "Add plug-in")),
    ("remote.next-page", At(Sheet::Remotes, "Remote controls", "Show")),
    ("remote.previous-page", At(Sheet::Remotes, "Remote controls", "Show")),
    ("remote.next-device", At(Sheet::Remotes, "Remote controls", "Device")),
    ("remote.previous-device", At(Sheet::Remotes, "Remote controls", "Device")),
    ("remote.next-level", At(Sheet::Remotes, "Remote controls", "Pages of")),
    ("remote.previous-level", At(Sheet::Remotes, "Remote controls", "Pages of")),
    ("remote.take", At(Sheet::Remotes, "Edit knob", "Touch")),
    ("remote.page-add", At(Sheet::Remotes, "Pages", "Add page")),
    ("remote.page-copy", At(Sheet::Remotes, "Pages", "Copy page")),
    ("remote.page-name", At(Sheet::Remotes, "Pages", "Page name")),
    ("remote.page-tags", At(Sheet::Remotes, "Pages", "Tags")),
    ("remote.page-remove", At(Sheet::Remotes, "Pages", "Remove page")),
    ("remote.page-later", At(Sheet::Remotes, "Pages", "Order")),
    ("remote.page-earlier", At(Sheet::Remotes, "Pages", "Order")),
    ("remote.page-*", At(Sheet::Remotes, "Remote controls", "Show")),
    ("remote.knob-name", At(Sheet::Remotes, "Edit knob", "Name")),
    ("remote.knob-clear", At(Sheet::Remotes, "Edit knob", "Clear knob")),
    ("remote.knob-*", At(Sheet::Remotes, "Edit knob", "Place")),
    ("control.learn*", At(Sheet::Mappings, "New mapping", "Learn")),
    ("controllers.reload", At(Sheet::Controllers, "Script", "Reload")),
    ("network.toggle", At(Sheet::Network, "Network control", "Listen")),
    ("keys.record", Text("The round button for recording, with a track for notes armed")),
    ("keys.bank-*", At(Sheet::Touch, "Keys page", "Pads")),
    ("keys.strike", At(Sheet::Touch, "Keys page", "Velocity")),
    ("keys.latch", Text("“Latch” above the piano")),
    ("keys.octave-*", At(Sheet::Settings, "Playing notes", "Octave")),
    ("keys.louder", At(Sheet::Settings, "Playing notes", "Velocity")),
    ("keys.softer", At(Sheet::Settings, "Playing notes", "Velocity")),
    ("keys.range-up", At(Sheet::Settings, "Playing notes", "Lowest key")),
    ("keys.range-down", At(Sheet::Settings, "Playing notes", "Lowest key")),
    ("keys.range-*", At(Sheet::Settings, "Playing notes", "Octaves shown")),
    ("keyset.*", Text("“Shortcut sets” below this list")),
    ("pins.show", Text("Pin a command in the palette, or “Show pinned commands” on the Help page")),
    ("pins.focus", Text("Click the bar of pinned commands")),
    ("pins.*", Text("Right-click the button on the bar of pinned commands")),
    ("plugin.page", Text("Click a plug-in on the mixer or among the devices")),
    ("plugin.add", At(Sheet::Hosted, "Plug-in", "Add plug-in")),
    ("plugin.window", At(Sheet::Hosted, "Plug-in", "Own window")),
    ("plugin.reload", At(Sheet::Hosted, "State", "Reload")),
    ("plugin.bring-back", At(Sheet::Hosted, "Process", "Bring back")),
    ("plugin.controls", At(Sheet::Hosted, "Plug-in", "Page")),
    ("plugin.bypass", At(Sheet::Hosted, "Playing", "Bypass")),
    ("plugin.presets", At(Sheet::Hosted, "Programs", "All presets")),
    ("plugin.programs", At(Sheet::Hosted, "Programs", "All programs")),
    ("plugin.menu", At(Sheet::Hosted, "Menus", "Plug-in menu")),
    ("plugin.parameter-menu", At(Sheet::Hosted, "Menus", "Parameter menu")),
    ("plugin.send-message", At(Sheet::Hosted, "Exclusive", "Send")),
    ("plugin.next-preset", At(Sheet::Hosted, "Presets", "Preset")),
    ("plugin.previous-preset", At(Sheet::Hosted, "Presets", "Preset")),
    ("plugin.outputs", At(Sheet::Hosted, "Side-chain", "Make tracks")),
    ("plugin.record", At(Sheet::Hosted, "Notes", "Record notes")),
    ("plugin.mix", Nothing("The bus of the whole mix is made when it is first opened")),
    ("plugin.list", At(Sheet::Hosted, "Setup", "Add plug-in")),
    ("plugin.*", Text("The last rows of the list that “Add plug-in” opens")),
    ("focus.*", Text("Click the control, or right-click it to lower it")),
    ("help.focus", Nothing("It tells of what the pointer is on, so a button could only tell of itself")),
    ("help.hints", At(Sheet::Settings, "Help", "Hints")),
    ("help.language", At(Sheet::Settings, "Help", "Language")),
    ("help.write-manual", Nothing("It is needed once, to print or to send the manual")),
    ("help.tour-*", Text("The buttons on the card of the tour")),
    ("lanes.master", Text("The switch for lanes beside the master below the tracks")),
    ("lanes.master-choose", Text("Open the lanes of the master, then + in the bar above them")),
    ("lanes.open", Text("The switch for lanes beside the name of the track")),
    ("lanes.back-*", Text("The button in the bar above the lanes that hands back to automation")),
    ("lanes.kind*", Text("The button for the kind of curve in the head of the lane")),
    ("lanes.tool-*", Text("The tools in the bar above the lanes")),
    ("lanes.show-setting", Text("Click the control with Alt held, then + in the bar above the lanes")),
    ("values.histograms", Text("“Histograms” in the inspector")),
    ("values.*", Text("The dials beside a value in the inspector, with several things selected")),
    ("rows.open", Text("Click a step on the page of the Step rows or Strum effect")),
    ("rows.write", At(Sheet::NoteFx, "All rows", "Write to a clip")),
    ("stretch.*", Text("The rows of the page “Stretch modes and settings”")),
    ("nest.focus", Text("Click the list of devices")),
    ("nest.add*", Text("“Add” below the list of devices")),
    ("nest.replace", Nothing("With the pointer, add the new device and remove the old one")),
    ("nest.wrap", Text("“Wrap” below the list of devices")),
    ("nest.unwrap", Text("“Unwrap” below the list of devices")),
    ("nest.pad-effects", At(Sheet::Instrument, "Instrument", "Effects")),
    ("nest.*", Text("Click the device or the chain in the list of devices")),
    ("modulator.new.*", Text("“Add” beside the modulators, then “Kind” on the page of the new one")),
    ("file.renew", Nothing("Only older projects need it, and the first change of an older part does the same")),
    ("modulator.down", At(Sheet::Modulators, "Route", "Level goes")),
    ("modulator.gently", At(Sheet::Modulators, "Route", "Moves")),
    ("modulator.around", At(Sheet::Modulators, "Route", "Past the end")),
    ("modulator.keys-*", Nothing("It lays all points of the key curve anew. By hand, drag them in the picture")),
    ("modulator.numbers", Nothing("The numbers are typed. One by one they are settings on the page")),
    ("modulator.name-knob", Nothing("The name is typed. The knob is turned on its page")),
    ("modulator.power", At(Sheet::Modulators, "Modulator", "Power")),
    ("modulator.remove", At(Sheet::Modulators, "Modulator", "Add or remove")),
    ("modulator.later", At(Sheet::Modulators, "Modulator", "Move")),
    ("modulator.earlier", At(Sheet::Modulators, "Modulator", "Move")),
    ("clips.export*", At(Sheet::Midi, "MIDI", "Export MIDI")),
    ("clips.stretch-*", Text("Drag the edge of the clip with Alt held")),
    ("clips.pattern", Text("“Pattern” in the inspector")),
    ("clips.same", Text("“Equal clips” in the inspector")),
    ("takes.best", Nothing("It looks for the most marks. By hand, click the name of the take that has them")),
    ("lanes.rule-*", Text("The arrow, pin or lock at the head of the lane, which goes through the rules")),
    ("notes.channel-*", Text("“Channel” in the inspector, with notes chosen")),
    ("notes.range-dice", Text("“Dice” in the inspector, with points chosen")),
    ("notes.range-*", Text("“Random range” in the inspector, or drag a point with Ctrl and Alt held")),
    ("launcher.best", Nothing("It looks for the most marks. By hand, choose one with “Take” below the slots")),
    ("launcher.automation", Text("“Automation” or “Curves” below the slots, after a click on the slot")),
    ("launcher.alone", Text("“Launch” below the slots, after a click on a scene of a folder")),
    ("launcher.pattern", Text("“Pattern” below the slots, after a click on the slot")),
    ("launcher.same", Text("“Equal clips” below the slots, after a click on the slot")),
    ("clips.write-out", Nothing("It works on marked time, which has no buttons")),
    ("curves.open", Text("“Settings” beside the lane below the notes")),
    ("launcher.again-cursor*", Nothing("“Again” below the slots starts a clip from its beginning. Only an open editor has a cursor")),
    ("launcher.again*", Text("“Again” below the slots, after a click on the slot")),
    ("notes.pattern", Text("“Pattern” in the inspector of the clip, or below the slots")),
    ("notes.same", Text("“Equal clips” in the inspector of the clip, or below the slots")),
    ("launcher.set.*", Text("Its row in the settings below the slots, after a click on the slot or the scene")),
    ("source.choose", Text("“Key from” on the page of the device")),
    ("source.place", Text("“Taken” on the page of the device")),
    ("source.hear", Text("“Hear key” on the page of the device")),
    ("source.listeners", At(Sheet::Buses, "Routing", "Page")),
    ("automation.forget", At(Sheet::Automation, "Playback", "MIDI")),
    ("tool.*", Text("The strip of tools of the editor")),
    ("go.*", Text("Its tab in the row of pages")),
];

/// What is true of the rest of the keys of a place.
fn rest(place: Context) -> Is {
    match place {
        Context::Global => Nothing("Nothing on the screen does it yet"),
        Context::Text | Context::Comment => Nothing("It belongs to typing. Click or drag in the text instead"),
        Context::Chooser
        | Context::Modules
        | Context::List
        | Context::Browser
        | Context::Start
        | Context::Stock => Text("Click a row of the list, turn the wheel over it, or use the buttons beside it"),
        Context::Help | Context::Manual => Text("Click what is written there, or turn the wheel over it"),
        Context::Pins => Text("Click or right-click a button on the bar of pinned commands"),
        Context::Notes | Context::NoteTools => Text("Click, drag or right-click the notes, or change them in the inspector"),
        Context::NoteSteps => Nothing("It belongs to entering notes step by step with the keys"),
        Context::Launcher => Text("Click, drag or right-click the slots and scenes, and the settings below them"),
        Context::Curve | Context::Drawn => Text("Click, drag or right-click the points of the curve"),
        Context::Audio | Context::Events | Context::Stretch => {
            Text("Click, drag or right-click in the clip, or use the settings below it")
        }
        Context::Carried => Text("Click, drag or right-click the points, or use the buttons beside them"),
        Context::Device => Text("Drag the points in the picture of the device"),
        Context::Devices | Context::Tree => Text("Click, drag or right-click the rows of the list of devices"),
        Context::Canvas => Text("Click and drag the modules and cables, or use the buttons above the canvas"),
        Context::Arrange | Context::Takes => {
            Text("Click, drag or right-click the clips, or change them in the inspector")
        }
        Context::Strands | Context::Blocks => {
            Text("Click, drag or right-click in the lane, or use the bar above the lanes")
        }
        Context::Inspector | Context::Spread => Text("Drag, click or right-click the row of the inspector"),
        Context::Mixer => Text("Click, drag or right-click the parts of a strip"),
        Context::Rows => Text("Click and drag the steps"),
        Context::Modulators => Text("The modulators beside the device, and their page"),
        Context::Assigning => Text("Drag the handle of the modulator onto the control"),
        Context::Board => Text("Click, drag or right-click in the window for drawn curves"),
        Context::Mixing => Text("Drag or click in the window for colors"),
        Context::Bench => Text("Click, drag or right-click in the window for wavetables"),
        Context::ZoneMap | Context::Sample => Text("Click and drag in the picture of the sample or the zones"),
        Context::Sheet(_) => Text("The controls of its page"),
    }
}
fn read(is: &Is, lowers: bool) -> Spot {
    match is {
        At(sheet, group, label) => match controls::find(*sheet, group, label) {
            Some(c) => Page(c, lowers),
            None => No("Its control is gone"),
        },
        Text(t) => On(t),
        Nothing(t) => No(t),
    }
}
/// The control that does what a command does.
pub fn of(command: usize) -> Spot {
    let c = &registry().list[command];
    let id = &*c.id;
    let (plain, lowers) = match id.strip_suffix(".lower") {
        Some(plain) => (plain, true),
        None => (id, false),
    };
    if let Run::Control(sheet, group, label, d) = c.run {
        if let Some(c) = controls::find(sheet, group, label) {
            return Page(c, d < 0);
        }
    }
    if let Some(c) = controls::all().find(|k| k.alias() == Some(plain)) {
        return Page(c, lowers);
    }
    if let Some(i) = desk::ITEMS.iter().find(|i| i.id == plain) {
        return Note(i.page, i.label);
    }
    let fits = |line: &&(&str, Is)| match line.0.strip_suffix('*') {
        Some(start) => id.starts_with(start),
        None => line.0 == plain,
    };
    if let Some(line) = LINES.iter().find(fits) {
        return read(&line.1, lowers);
    }
    if QUICK.contains(&id) {
        return On("Its row on the Help page");
    }
    read(&rest(c.context), lowers)
}
/// The same in words.
pub fn told(command: usize) -> String {
    match of(command) {
        Page(c, right) => {
            let label = if c.named() { c.label } else { "its rows" };
            let how = if right { "right-click " } else { "" };
            format!("On the screen: {}, {how}{}: {label}", c.sheet.name(), c.group)
        }
        Note(page, label) => format!("On the screen: note tools, {}: {label}", desk::PAGES[page]),
        On(text) => format!("On the screen: {text}"),
        No(why) if pins::fits(command) => format!("No control: {why}. Pin it for a button"),
        No(why) => format!("No control: {why}"),
    }
}

#[cfg(test)]
#[path = "whereis_tests.rs"]
mod tests;

// SPDX-License-Identifier: GPL-3.0-or-later
//! Everything that controller scripts and network messages can reach, in one
//! table: `bank.track[2].level` in a script is `/bank/track/2/level` in a
//! message. The table is what both look places up in, and what the reference in
//! the help is made from.
use super::walk::Step;
use std::sync::OnceLock;

#[path = "places/more.rs"]
mod more;
pub use more::{Mover, Remote, Song, Steps, User};

/// What is kept at a place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// A setting from 0 to 1. It has more to tell: see `Aspect`.
    Setting,
    /// Any number between two ends, and whether only whole ones.
    Number(f64, f64, bool),
    Switch,
    Text,
    /// `#rrggbb`, or none.
    Color,
    /// Down and up, with how hard from 0 to 1.
    Gate,
    /// Something that is done. The text is what it takes.
    Action(&'static str),
}
impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Setting => "setting",
            Self::Number(_, _, true) => "whole number",
            Self::Number(..) => "number",
            Self::Switch => "switch",
            Self::Text => "text",
            Self::Color => "color",
            Self::Gate => "pressed",
            Self::Action(_) => "action",
        }
    }
}
/// What else a setting has, behind one more point or slash.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Aspect {
    #[default]
    Value,
    Text,
    Name,
    Steps,
    Touch,
}
pub const ASPECTS: &[(&str, Aspect, &str)] = &[
    (
        "text",
        Aspect::Text,
        "The value in its own unit, such as -6.0 dB.",
    ),
    ("name", Aspect::Name, "What the setting is called."),
    (
        "steps",
        Aspect::Steps,
        "How many steps it has from end to end. 0 is smooth.",
    ),
    (
        "touch",
        Aspect::Touch,
        "On while a hand is on it. While automation is written, on takes hold and off lets go.",
    ),
];
pub fn aspect(name: &str) -> Option<Aspect> {
    ASPECTS.iter().find(|a| a.0 == name).map(|a| a.1)
}

/// What a place means to the program.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Spot {
    Playing,
    Recording,
    /// The recording of the master, and how long it is.
    Mastered,
    MasterTime,
    Looping,
    LoopStart,
    LoopEnd,
    Tempo,
    Beat,
    Clock,
    Seconds,
    Length,
    Click,
    Punch,
    PunchIn,
    PunchOut,
    Play,
    Stop,
    Tap,
    Bars,
    Jog,
    Writing,
    Strays,
    HandBack,
    Clip(Part),
    SyncOn,
    SyncMembers,
    Tracks,
    CursorMove,
    Track(Of, Field),
    BankStart,
    BankSize,
    BankMove,
    BankFollow,
    Device,
    Devices,
    DeviceName,
    DeviceMove,
    DeviceStep(Step),
    DeviceDepth,
    DeviceHolds,
    DeviceActive,
    DevicePreset,
    DeviceReplace,
    Page,
    Pages,
    PageName,
    PageMove,
    Knob,
    Remote(Remote),
    Steps(Steps),
    Song(Song),
    Mover(Mover),
    User(User),
    Browser(Browse),
    Window(Glass),
    Buses,
    Bus(Strip),
    /// A layer or pad of the cursor track.
    Layer(Strip),
    Layers,
    Master(Strip),
    /// The trim of one of the usual stem types.
    Trim(u8),
    GridTrack,
    GridScene,
    GridWidth,
    GridHeight,
    GridMove,
    CellState,
    CellName,
    CellColor,
    CellTurn(Turn),
    CellPress,
    CellSecond,
    GridSecond,
    SceneSecond,
    CellDo(Cell),
    Scenes,
    SceneName,
    SceneState,
    SceneLaunch,
    ColumnStop,
    ColumnBusy,
    /// The clip of a track that is launched, and how far it is.
    ColumnClip,
    ColumnTurn(Turn),
    GridStop,
    Drums,
    DrumFirst,
    DrumName,
    DrumKey,
    DrumLit,
    DrumHit,
    NotesPlay,
    NotesStop,
    NotesBend,
    NotesPressure,
    NotesControl,
    NotesOff,
    Root,
    Scale,
    Command,
    CommandName,
    CommandReady,
    Param,
    Undo,
    Redo,
    CanUndo,
    CanRedo,
    Status,
    Title,
    Dirty,
}
/// Which track a place is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Of {
    Cursor,
    Bank,
    All,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Field {
    Exists,
    Number,
    Name,
    Color,
    Level,
    Pan,
    Mute,
    Solo,
    Arm,
    Records,
    Monitor,
    Selected,
    Select,
    Meter,
    Cue,
    Side,
    Active,
    Reading,
    Writing,
    Strays,
    HandBack,
    Sends,
    Send,
    SendName,
    Param,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Strip {
    Exists,
    Name,
    Level,
    Pan,
    Mute,
    Solo,
    Meter,
    Cue,
    Side,
    Active,
    /// Only the master has these.
    Fade,
    CueLevel,
    CueMix,
}
/// What there is about the selected clip of the arrangement.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    Exists,
    Name,
    Start,
    Length,
    Loops,
    Linked,
    Audio,
    Devices,
}
/// What can be done with the browser.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Browse {
    Open,
    Search,
    Count,
    Number,
    Name,
    Move,
    Try,
    Commit,
    Cancel,
}
/// The windows of the program.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Glass {
    Count,
    Number,
    Pages,
    Next,
    Send,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Turn {
    Progress,
    Round,
    Rounds,
    Wait,
    Words,
    /// How it was launched, and what letting go of it does.
    Way,
    Release,
    Gone,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Cell {
    Launch,
    Record,
    Select,
}

/// A row of the table. In a path `#` stands for a number from 1 and `@` for a
/// text, which in a message is the rest of the address.
#[derive(Debug)]
pub struct Place {
    #[cfg(test)]
    pub path: &'static str,
    pub parts: Vec<&'static str>,
    pub kind: Kind,
    /// It can be given a value.
    pub write: bool,
    pub spot: Spot,
    pub about: &'static str,
}
impl Place {
    /// As a script writes it.
    pub fn script(&self) -> String {
        let mut out = String::new();
        for (i, p) in self.parts.iter().enumerate() {
            match *p {
                "#" => out.push_str("[n]"),
                "@" => out.push_str("[\"...\"]"),
                p if i == 0 => out.push_str(p),
                p => {
                    out.push('.');
                    out.push_str(p);
                }
            }
        }
        if let Kind::Action(takes) = self.kind {
            out.push('(');
            out.push_str(takes);
            out.push(')');
        }
        out
    }
    /// As a network message has it.
    pub fn address(&self) -> String {
        let part = |p: &&str| match *p {
            "#" => "/n".to_string(),
            "@" => "/...".into(),
            p => format!("/{p}"),
        };
        self.parts.iter().map(part).collect()
    }
}

const BEATS: Kind = Kind::Number(0., 1e9, false);
const COUNT: Kind = Kind::Number(0., 1e6, true);
const PLACE: Kind = Kind::Number(1., 1e6, true);
type Row = (&'static str, Kind, bool, Spot, &'static str);
const ROWS: &[Row] = {
    use Kind::*;
    use Spot as S;
    &[
        ("transport.playing", Switch, true, S::Playing, "Whether the song plays. Giving it a value starts or stops it."),
        ("transport.recording", Switch, true, S::Recording, "Whether a take is recorded."),
        ("transport.master", Switch, false, S::Mastered, "Whether the master is recorded to a file."),
        ("transport.master_time", Text, false, S::MasterTime, "How long that recording is so far, in minutes and seconds."),
        ("transport.loop", Switch, true, S::Looping, "Whether playback goes round."),
        ("transport.loop_start", BEATS, false, S::LoopStart, "Where the loop begins, in beats from the start of the song."),
        ("transport.loop_end", BEATS, false, S::LoopEnd, "Where it ends."),
        ("transport.tempo", Number(20., 666., false), true, S::Tempo, "Beats a minute at the playhead. A new value goes to the point of the tempo map that is in force there, to a tenth, once the control rests. While the program follows another clock it stays as it is."),
        ("transport.position", BEATS, true, S::Beat, "The playhead in beats from the start of the song."),
        ("transport.seconds", BEATS, true, S::Seconds, "The playhead in seconds."),
        ("transport.length", BEATS, false, S::Length, "The end of the song in beats."),
        ("transport.clock", Text, false, S::Clock, "The playhead as bar, beat, sixteenth and ticks."),
        ("transport.click", Switch, true, S::Click, "The metronome."),
        ("transport.punch", Switch, true, S::Punch, "Whether takes are kept only between two points. On sets them to the loop, or to what is selected."),
        ("transport.punch_in", BEATS, true, S::PunchIn, "The first of the two, in beats."),
        ("transport.punch_out", BEATS, true, S::PunchOut, "The second."),
        ("transport.writing", Number(0., 3., true), true, S::Writing, "How automation is written: 0 only plays it, 1 is touch, 2 is latch and 3 is write. A track can have a mode of its own."),
        ("transport.strays", Switch, false, S::Strays, "Whether some setting that has a curve was moved by hand and stays where it was put."),
        ("transport.hand_back", Action(""), false, S::HandBack, "Hands every such setting back to its curve."),
        ("clip.exists", Switch, false, S::Clip(Part::Exists), "Whether a clip of the arrangement is selected. The places below are about that one."),
        ("clip.name", Text, false, S::Clip(Part::Name), "The name of the clip."),
        ("clip.start", BEATS, false, S::Clip(Part::Start), "Where it begins, in beats from the start of the song."),
        ("clip.length", BEATS, false, S::Clip(Part::Length), "How many beats it lasts."),
        ("clip.loop", Switch, true, S::Clip(Part::Loops), "Whether the clip repeats what it shows until it ends."),
        ("clip.linked", Switch, false, S::Clip(Part::Linked), "Whether it shares its content with a linked clip."),
        ("clip.audio", Switch, false, S::Clip(Part::Audio), "Whether it holds audio. A clip that does not holds notes, whatever else is on its track."),
        ("clip.devices", Switch, true, S::Clip(Part::Devices), "Whether its audio goes through the devices of the track. Off, it comes in behind them. Clips of notes have none of this."),
        ("sync.on", Switch, true, S::SyncOn, "Whether this copy takes part in a shared session. Clients of the network can only read it."),
        ("sync.members", COUNT, false, S::SyncMembers, "How many copies are in the session, with this one."),
        ("transport.play", Action(""), false, S::Play, "Plays, or pauses if it plays already."),
        ("transport.stop", Action(""), false, S::Stop, "Stops and goes back."),
        ("transport.tap", Action(""), false, S::Tap, "One tap of the tempo."),
        ("transport.bars", Action("count"), false, S::Bars, "Moves the playhead by so many bars."),
        ("transport.jog", Action("steps"), false, S::Jog, "Moves the playhead by so many sixteenths."),
        ("tracks.count", COUNT, false, S::Tracks, "How many tracks there are."),
        ("track.next", Action(""), false, S::CursorMove, "The track below."),
        ("track.previous", Action(""), false, S::CursorMove, "The track above."),
        ("bank.start", PLACE, true, S::BankStart, "The first track of the bank."),
        ("bank.size", Number(1., 64., true), true, S::BankSize, "How many tracks the bank has. 8 unless a script says otherwise."),
        ("bank.follow", Switch, true, S::BankFollow, "Whether the bank goes to the cursor track when another one becomes it. On at first."),
        ("bank.move", Action("tracks"), false, S::BankMove, "Moves the bank by so many tracks."),
        ("bank.next", Action(""), false, S::BankMove, "The next bank."),
        ("bank.previous", Action(""), false, S::BankMove, "The bank before."),
        ("device.count", COUNT, false, S::Devices, "How many devices the cursor track has: note effects, its instrument, modules and inserts."),
        ("device.number", PLACE, true, S::Device, "Which of them the cursor is on."),
        ("device.name", Text, false, S::DeviceName, "What it is called."),
        ("device.next", Action(""), false, S::DeviceMove, "The next device."),
        ("device.previous", Action(""), false, S::DeviceMove, "The device before."),
        ("device.pages", COUNT, false, S::Pages, "How many pages of eight settings it has."),
        ("device.page", PLACE, true, S::Page, "Which page the knobs are on."),
        ("device.page_name", Text, false, S::PageName, "What the page is called."),
        ("device.next_page", Action(""), false, S::PageMove, "The next page."),
        ("device.previous_page", Action(""), false, S::PageMove, "The page before."),
        ("device.knob.#", Setting, true, S::Knob, "One of the eight settings of the page."),
        ("device.into", Action(""), false, S::DeviceStep(Step::Into), "The first device in this one, if it is a container or has chains of its own."),
        ("device.out", Action(""), false, S::DeviceStep(Step::Out), "The device that this one is in."),
        ("device.next_beside", Action(""), false, S::DeviceStep(Step::Next), "The next device of the same chain."),
        ("device.previous_beside", Action(""), false, S::DeviceStep(Step::Previous), "The one before in the same chain."),
        ("device.next_chain", Action(""), false, S::DeviceStep(Step::NextChain), "The first device of the next layer or chain of the container."),
        ("device.previous_chain", Action(""), false, S::DeviceStep(Step::PreviousChain), "The first device of the layer or chain before."),
        ("device.depth", COUNT, false, S::DeviceDepth, "How many devices it is in, one within the other. 0 is right on the track."),
        ("device.holds", Switch, false, S::DeviceHolds, "Whether there are devices in it."),
        ("device.active", Switch, true, S::DeviceActive, "Off deactivates it: it takes no processing and keeps its settings."),
        ("device.next_preset", Action(""), false, S::DevicePreset, "The next preset for it. Clients of the network pass over those with plug-ins."),
        ("device.previous_preset", Action(""), false, S::DevicePreset, "The preset before."),
        ("device.replace", Action(""), false, S::DeviceReplace, "Opens the browser for something in its place. What is chosen there sits in its place for a try, until browser.commit keeps it or browser.cancel puts the old one back."),
        ("browser.open", Switch, true, S::Browser(Browse::Open), "Whether the browser is on show. The keys stay with whatever has them."),
        ("browser.search", Text, true, S::Browser(Browse::Search), "What is searched for. A new text begins a new search."),
        ("browser.count", COUNT, false, S::Browser(Browse::Count), "How many results there are."),
        ("browser.number", PLACE, true, S::Browser(Browse::Number), "Which of them is chosen."),
        ("browser.name", Text, false, S::Browser(Browse::Name), "What it is called."),
        ("browser.next", Action(""), false, S::Browser(Browse::Move), "The next result."),
        ("browser.previous", Action(""), false, S::Browser(Browse::Move), "The result before."),
        ("browser.try", Action(""), false, S::Browser(Browse::Try), "Plays the chosen result, or tries it in place of the device that the browser was opened for."),
        ("browser.commit", Action(""), false, S::Browser(Browse::Commit), "Uses the chosen result, like Enter. Clients of the network can use presets without plug-ins, and samples."),
        ("browser.cancel", Action(""), false, S::Browser(Browse::Cancel), "Puts back what was there before a try, and stops what plays."),
        ("window.count", COUNT, false, S::Window(Glass::Count), "How many windows are open."),
        ("window.number", Number(1., 3., true), true, S::Window(Glass::Number), "The window that has the keys. 1 is the main window."),
        ("window.pages", Number(0., 3., true), true, S::Window(Glass::Pages), "The window in which pages open that are asked for from here, by commands such as go.mixer. 0 leaves it to the program."),
        ("window.next", Action(""), false, S::Window(Glass::Next), "Gives the keys to the next window."),
        ("window.send", Action("number"), false, S::Window(Glass::Send), "Sends the panel that has the keys to the window of this number, which opens if it is the next one."),
        ("grid.track", PLACE, true, S::GridTrack, "The first track of the window on the launcher."),
        ("grid.scene", PLACE, true, S::GridScene, "Its first scene."),
        ("grid.width", Number(1., 64., true), true, S::GridWidth, "Tracks in the window. 8 at first."),
        ("grid.height", Number(1., 64., true), true, S::GridHeight, "Scenes in the window. 8 at first."),
        ("grid.move", Action("tracks, scenes"), false, S::GridMove, "Moves the window."),
        ("grid.second", Switch, true, S::GridSecond, "While it is on, press launches clips the second way, for a button that is held beside the pads."),
        ("grid.stop", Action(""), false, S::GridStop, "Stops every launched clip."),
        ("grid.cell.#.#.state", Text, false, S::CellState, "What a slot does: empty, armed, loaded, queued, playing, recording or stopping. The first number is the track, the second the scene."),
        ("grid.cell.#.#.name", Text, false, S::CellName, "The name of its clip."),
        ("grid.cell.#.#.color", Color, false, S::CellColor, "The color of its clip."),
        ("grid.cell.#.#.progress", Number(0., 1., false), false, S::CellTurn(Turn::Progress), "How much of its round a playing clip has done, from 0 to 1."),
        ("grid.cell.#.#.round", COUNT, false, S::CellTurn(Turn::Round), "Which round of its loop it is in, counted from its launch or from the last time that something could have followed it."),
        ("grid.cell.#.#.rounds", COUNT, false, S::CellTurn(Turn::Rounds), "The round after which something follows it. Nothing where that does not count rounds."),
        ("grid.cell.#.#.wait", BEATS, false, S::CellTurn(Turn::Wait), "Beats until a waiting clip begins, a stopping one ends or a recording starts, with their fraction."),
        ("grid.cell.#.#.turn", Text, false, S::CellTurn(Turn::Words), "The same in a few words for a display: 3 of 4, or in 2 beats."),
        ("grid.cell.#.#.way", COUNT, false, S::CellTurn(Turn::Way), "1 for a clip that plays or waits after a launch the first way, 2 after one the second way."),
        ("grid.cell.#.#.release", Text, false, S::CellTurn(Turn::Release), "What happens to a clip once it is let go, while something holds it: stop, back or next."),
        ("grid.cell.#.#.gone", Switch, false, S::CellTurn(Turn::Gone), "Whether a clip that waits was let go already. What that does comes once it has begun."),
        ("grid.cell.#.#.press", Gate, true, S::CellPress, "What a pad does: launches the clip the way it is set to, records into an empty slot of an armed track, or stops the track. 0 lets go of the clip."),
        ("grid.cell.#.#.second", Gate, true, S::CellSecond, "The same, but the clip is launched the second way."),
        ("grid.cell.#.#.launch", Action(""), false, S::CellDo(Cell::Launch), "Launches the clip, whatever way it is set to."),
        ("grid.cell.#.#.record", Action(""), false, S::CellDo(Cell::Record), "Records into an empty slot, and ends a take. Its track gets armed."),
        ("grid.cell.#.#.select", Action(""), false, S::CellDo(Cell::Select), "Puts the focus of the launcher there."),
        ("grid.column.#.stop", Action(""), false, S::ColumnStop, "Stops the clip of a track."),
        ("grid.column.#.busy", Switch, false, S::ColumnBusy, "Whether a launched clip has the track."),
        ("grid.column.#.clip", Text, false, S::ColumnClip, "The name of the clip that plays on a track, or else of the one that waits there."),
        ("grid.column.#.progress", Number(0., 1., false), false, S::ColumnTurn(Turn::Progress), "How much of its round that clip has done, from 0 to 1."),
        ("grid.column.#.round", COUNT, false, S::ColumnTurn(Turn::Round), "Which round it is in, as for a slot."),
        ("grid.column.#.rounds", COUNT, false, S::ColumnTurn(Turn::Rounds), "The round after which something follows it."),
        ("grid.column.#.wait", BEATS, false, S::ColumnTurn(Turn::Wait), "Beats until the next clip of the track begins, or until it stops."),
        ("grid.column.#.turn", Text, false, S::ColumnTurn(Turn::Words), "The same in a few words for a display."),
        ("scenes.count", COUNT, false, S::Scenes, "How many scenes there are."),
        ("grid.row.#.launch", Action(""), false, S::SceneLaunch, "Launches a scene of the window."),
        ("grid.row.#.second", Action(""), false, S::SceneSecond, "Launches it the second way."),
        ("grid.row.#.name", Text, false, S::SceneName, "Its name."),
        ("grid.row.#.state", Text, false, S::SceneState, "The most that a slot of it does, in the words of a slot."),
        ("layers.count", COUNT, false, S::Layers, "How many layers and drum pads the instrument of the cursor track has, however deep they are."),
        ("layer.#.exists", Switch, false, S::Layer(Strip::Exists), "Whether there is a layer or pad of this number. They are counted as the mixer unfolds them."),
        ("layer.#.name", Text, false, S::Layer(Strip::Name), "Its name."),
        ("layer.#.level", Setting, true, S::Layer(Strip::Level), "Its volume. 0.5 is 0 dB for a layer, and 0.83 for a pad."),
        ("layer.#.pan", Setting, true, S::Layer(Strip::Pan), "Its place between left and right. 0.5 is the middle."),
        ("layer.#.mute", Switch, true, S::Layer(Strip::Mute), "Whether it is muted."),
        ("layer.#.solo", Switch, true, S::Layer(Strip::Solo), "Whether it is soloed among those beside it."),
        ("layer.#.active", Switch, true, S::Layer(Strip::Active), "Off deactivates it: it takes no processing and keeps its settings."),
        ("layer.#.meter", Number(0., 4., false), false, S::Layer(Strip::Meter), "Its peak. 1 is full scale."),
        ("buses.count", COUNT, false, S::Buses, "How many buses the mixer has."),
        ("bus.#.exists", Switch, false, S::Bus(Strip::Exists), "Whether there is a bus of this number."),
        ("bus.#.name", Text, false, S::Bus(Strip::Name), "Its name."),
        ("bus.#.level", Setting, true, S::Bus(Strip::Level), "Its volume. 0.5 is 0 dB."),
        ("bus.#.pan", Setting, true, S::Bus(Strip::Pan), "Its place between left and right. 0.5 is the middle."),
        ("bus.#.mute", Switch, true, S::Bus(Strip::Mute), "Whether it is muted."),
        ("bus.#.solo", Switch, true, S::Bus(Strip::Solo), "Whether it is soloed."),
        ("bus.#.cue", Switch, true, S::Bus(Strip::Cue), "Whether it is heard on the cue."),
        ("bus.#.side", Number(0., 2., true), true, S::Bus(Strip::Side), "Its side of the crossfader: 0 is neither, 1 is A and 2 is B."),
        ("bus.#.active", Switch, true, S::Bus(Strip::Active), "Off deactivates it: it takes no processing and keeps its settings."),
        ("bus.#.meter", Number(0., 4., false), false, S::Bus(Strip::Meter), "Its peak. 1 is full scale."),
        ("stem.drums", Setting, true, S::Trim(0), "The trim of all drums, as in the stems view of the mixer. Half is 0 dB."),
        ("stem.bass", Setting, true, S::Trim(1), "The trim of the bass."),
        ("stem.voice", Setting, true, S::Trim(2), "The trim of all voices."),
        ("stem.melody", Setting, true, S::Trim(3), "The trim of the melody."),
        ("stem.harmony", Setting, true, S::Trim(4), "The trim of the harmony."),
        ("stem.effects", Setting, true, S::Trim(5), "The trim of all effects."),
        ("stem.other", Setting, true, S::Trim(6), "The trim of what is marked as other."),
        ("master.level", Setting, true, S::Master(Strip::Level), "The volume of the mix. Two thirds are 0 dB."),
        ("master.crossfader", Setting, true, S::Master(Strip::Fade), "The crossfader. 0 is side A and 1 is side B."),
        ("master.cue_level", Setting, true, S::Master(Strip::CueLevel), "How loud the cue is."),
        ("master.cue_mix", Setting, true, S::Master(Strip::CueMix), "How much of the mix is heard along with the cue."),
        ("master.meter", Number(0., 4., false), false, S::Master(Strip::Meter), "The peak of the mix. 1 is full scale."),
        ("drums.ready", Switch, false, S::Drums, "Whether the track that has the focus has a drum machine."),
        ("drums.first", Number(1., 128., true), true, S::DrumFirst, "The pad that pad 1 stands for. It is the first one of the bank that the window shows. Another number holds until that goes to another bank."),
        ("drums.pad.#.name", Text, false, S::DrumName, "The sound on a pad, or no text."),
        ("drums.pad.#.key", COUNT, false, S::DrumKey, "The key that plays it."),
        ("drums.pad.#.lit", Switch, false, S::DrumLit, "Whether it is held on a keyboard, a pad or the screen."),
        ("drums.pad.#.hit", Gate, true, S::DrumHit, "Plays it."),
        ("notes.play", Action("key, velocity"), false, S::NotesPlay, "Plays a key on the track that has the focus. It is recorded like a key of a keyboard. The velocity goes from 0 to 1."),
        ("notes.stop", Action("key"), false, S::NotesStop, "Lets it go."),
        ("notes.bend", Action("value"), false, S::NotesBend, "The pitch wheel, with 0.5 in the middle."),
        ("notes.pressure", Action("value, key"), false, S::NotesPressure, "Pressure of the channel, or of one key."),
        ("notes.control", Action("number, value"), false, S::NotesControl, "Any other controller, from 0 to 119."),
        ("notes.off", Action(""), false, S::NotesOff, "Lets every key go, everywhere."),
        ("key.root", Number(0., 11., true), true, S::Root, "The root of the key of the project at the playhead, from 0 for C. None without a key. A new one holds from where that key began, and without a key it begins C major or whatever root is asked for."),
        ("key.scale", Text, true, S::Scale, "The name of its scale, such as Major or Dorian. No text takes the key away."),
        ("command.@", Action(""), false, S::Command, "Runs a command by its id. See the ids of commands."),
        ("command_name.@", Text, false, S::CommandName, "What the command is called."),
        ("command_ready.@", Switch, false, S::CommandReady, "Whether it can run now."),
        ("param.@", Setting, true, S::Param, "Any setting that can be automated, by its address: whose it is, its group and its name, such as track/1/mixer/volume. The network page shows the address of the setting that was moved last."),
        ("history.undo", Action(""), false, S::Undo, "Takes the last step back."),
        ("history.redo", Action(""), false, S::Redo, "Does it again."),
        ("history.can_undo", Switch, false, S::CanUndo, "Whether there is a step to take back."),
        ("history.can_redo", Switch, false, S::CanRedo, "Whether there is one to do again."),
        ("program.status", Text, true, S::Status, "The line at the foot of the window. A text given to it is shown there."),
        ("program.project", Text, false, S::Title, "The name of the project."),
        ("program.changed", Switch, false, S::Dirty, "Whether it has changes that are not saved."),
    ]
};
/// Fields of a track, for the cursor track, the bank, and every track.
const FIELDS: &[(&str, Kind, bool, Field, &str)] = {
    use Field as F;
    use Kind::*;
    &[
        (
            "exists",
            Switch,
            false,
            F::Exists,
            "Whether there is such a track.",
        ),
        (
            "number",
            PLACE,
            false,
            F::Number,
            "Its place in the project.",
        ),
        ("name", Text, true, F::Name, "Its name."),
        (
            "color",
            Color,
            true,
            F::Color,
            "Its color. A new one becomes the nearest that tracks can have.",
        ),
        ("level", Setting, true, F::Level, "Its volume. 0.5 is 0 dB."),
        (
            "pan",
            Setting,
            true,
            F::Pan,
            "Its place between left and right. 0.5 is the middle.",
        ),
        ("mute", Switch, true, F::Mute, "Whether it is muted."),
        ("solo", Switch, true, F::Solo, "Whether it is soloed."),
        (
            "arm",
            Switch,
            true,
            F::Arm,
            "Whether it is armed for clips.",
        ),
        (
            "records",
            Number(0., 3., true),
            true,
            F::Records,
            "Which clips a recording makes on it: 0 is what it plays, 1 is notes, 2 is audio and 3 is one of each at once.",
        ),
        (
            "monitor",
            Number(0., 2., true),
            true,
            F::Monitor,
            "How its input is heard: 0 is off, 1 is auto and 2 is always.",
        ),
        (
            "selected",
            Switch,
            false,
            F::Selected,
            "Whether it is the cursor track.",
        ),
        (
            "select",
            Action(""),
            false,
            F::Select,
            "Makes it the cursor track.",
        ),
        (
            "meter",
            Number(0., 4., false),
            false,
            F::Meter,
            "Its peak. 1 is full scale.",
        ),
        (
            "cue",
            Switch,
            true,
            F::Cue,
            "Whether it is heard on the cue.",
        ),
        (
            "side",
            Number(0., 2., true),
            true,
            F::Side,
            "Its side of the crossfader: 0 is neither, 1 is A and 2 is B.",
        ),
        (
            "active",
            Switch,
            true,
            F::Active,
            "Off deactivates it: it takes no processing and keeps its settings.",
        ),
        (
            "reading",
            Switch,
            true,
            F::Reading,
            "Whether it listens to its curves.",
        ),
        (
            "writing",
            Number(0., 3., true),
            true,
            F::Writing,
            "How moves of its settings are written: 0 is off or as transport.writing says, 1 is touch, 2 is latch and 3 is write.",
        ),
        (
            "strays",
            Switch,
            false,
            F::Strays,
            "Whether one of its settings was moved by hand and no longer follows its curve.",
        ),
        (
            "hand_back",
            Action(""),
            false,
            F::HandBack,
            "Hands its settings back to their curves.",
        ),
        ("sends", COUNT, false, F::Sends, "How many sends it has."),
        ("send.#", Setting, true, F::Send, "The level of a send."),
        (
            "send_name.#",
            Text,
            false,
            F::SendName,
            "The bus it goes to.",
        ),
        (
            "param.@",
            Setting,
            true,
            F::Param,
            "Any of its settings, by group and name, such as mixer/volume.",
        ),
    ]
};

pub fn all() -> &'static [Place] {
    static ALL: OnceLock<Vec<Place>> = OnceLock::new();
    ALL.get_or_init(|| {
        let place = |path: &'static str, kind, write, spot, about| Place {
            parts: path.split('.').collect(),
            #[cfg(test)]
            path,
            kind,
            write,
            spot,
            about,
        };
        let mut out = vec![];
        for (path, kind, write, spot, about) in ROWS.iter().chain(more::ROWS) {
            out.push(place(path, *kind, *write, *spot, about));
        }
        for (root, of) in [
            ("track", Of::Cursor),
            ("bank.track.#", Of::Bank),
            ("tracks.#", Of::All),
        ] {
            for (field, kind, write, what, about) in FIELDS {
                // These live as long as the program, once.
                let path = Box::leak(format!("{root}.{field}").into_boxed_str());
                let write = *write || (of == Of::Cursor && *what == Field::Number);
                out.push(place(path, *kind, write, Spot::Track(of, *what), about));
            }
        }
        out
    })
}
/// Whether a word begins the path of a place.
pub fn root(name: &str) -> bool {
    all().iter().any(|p| p.parts[0] == name)
}
/// Words that begin places since scripts were written without them. A script
/// that calls something of its own like this goes on to mean that.
pub fn later(name: &str) -> bool {
    more::ROOTS.contains(&name)
}
/// The place of a path, with `None` where a number or text stands.
pub fn find(path: &[Option<&str>]) -> Option<&'static Place> {
    let same = |p: &&Place| {
        p.parts.len() == path.len()
            && p.parts.iter().zip(path).all(|(p, x)| match (*p, x) {
                ("#" | "@", None) => true,
                (p, Some(x)) => p == *x,
                _ => false,
            })
    };
    all().iter().find(same)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_place_is_there_once_and_is_told() {
        let mut seen = std::collections::BTreeSet::new();
        for p in all() {
            assert!(seen.insert(p.path), "{} is there twice", p.path);
            assert!(p.about.len() > 8 && p.about.ends_with('.'), "{}", p.path);
            let path: Vec<_> = p
                .parts
                .iter()
                .map(|x| (!matches!(*x, "#" | "@")).then_some(*x))
                .collect();
            assert!(std::ptr::eq(find(&path).unwrap(), p), "{}", p.path);
            assert!(!(p.write && matches!(p.kind, Kind::Action(_))));
        }
        assert_eq!(
            find(&[Some("bank"), Some("track"), None, Some("level")])
                .unwrap()
                .address(),
            "/bank/track/n/level"
        );
        assert!(root("transport") && !root("fader"));
    }
}

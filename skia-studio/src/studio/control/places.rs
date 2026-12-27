// SPDX-License-Identifier: GPL-3.0-or-later
//! Everything that controller scripts and network messages can reach, in one
//! table: `bank.track[2].level` in a script is `/bank/track/2/level` in a
//! message. The table is what both look places up in, and what the reference in
//! the help is made from.
use std::sync::OnceLock;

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
    ("text", Aspect::Text, "The value in its own unit, such as -6.0 dB."),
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
    Page,
    Pages,
    PageName,
    PageMove,
    Knob,
    Buses,
    Bus(Strip),
    Master(Strip),
    GridTrack,
    GridScene,
    GridWidth,
    GridHeight,
    GridMove,
    CellState,
    CellName,
    CellColor,
    CellPress,
    CellDo(Cell),
    Scenes,
    SceneName,
    SceneState,
    SceneLaunch,
    ColumnStop,
    ColumnBusy,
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
    Monitor,
    Selected,
    Select,
    Meter,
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
        ("transport.loop", Switch, true, S::Looping, "Whether playback goes round."),
        ("transport.loop_start", BEATS, false, S::LoopStart, "Where the loop begins, in beats from the start of the song."),
        ("transport.loop_end", BEATS, false, S::LoopEnd, "Where it ends."),
        ("transport.tempo", Number(30., 300., true), true, S::Tempo, "Beats a minute under the playhead. A new value holds from the start of that part of the song."),
        ("transport.position", BEATS, true, S::Beat, "The playhead in beats from the start of the song."),
        ("transport.seconds", BEATS, true, S::Seconds, "The playhead in seconds."),
        ("transport.length", BEATS, false, S::Length, "The end of the song in beats."),
        ("transport.clock", Text, false, S::Clock, "The playhead as bar, beat, sixteenth and ticks."),
        ("transport.click", Switch, true, S::Click, "The metronome."),
        ("transport.punch", Switch, true, S::Punch, "Whether takes are kept only between two points. On sets them to the loop, or to what is selected."),
        ("transport.punch_in", BEATS, true, S::PunchIn, "The first of the two, in beats."),
        ("transport.punch_out", BEATS, true, S::PunchOut, "The second."),
        ("transport.writing", Number(0., 3., true), true, S::Writing, "How automation is written: 0 only plays it, 1 is touch, 2 is latch and 3 is write."),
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
        ("grid.track", PLACE, true, S::GridTrack, "The first track of the window on the launcher."),
        ("grid.scene", PLACE, true, S::GridScene, "Its first scene."),
        ("grid.width", Number(1., 64., true), true, S::GridWidth, "Tracks in the window. 8 at first."),
        ("grid.height", Number(1., 64., true), true, S::GridHeight, "Scenes in the window. 8 at first."),
        ("grid.move", Action("tracks, scenes"), false, S::GridMove, "Moves the window."),
        ("grid.stop", Action(""), false, S::GridStop, "Stops every launched clip."),
        ("grid.cell.#.#.state", Text, false, S::CellState, "What a slot does: empty, armed, loaded, queued, playing, recording or stopping. The first number is the track, the second the scene."),
        ("grid.cell.#.#.name", Text, false, S::CellName, "The name of its clip."),
        ("grid.cell.#.#.color", Color, false, S::CellColor, "The color of its clip."),
        ("grid.cell.#.#.press", Gate, true, S::CellPress, "What a pad does: launches the clip the way it is set to, records into an empty slot of an armed track, or stops the track."),
        ("grid.cell.#.#.launch", Action(""), false, S::CellDo(Cell::Launch), "Launches the clip, whatever way it is set to."),
        ("grid.cell.#.#.record", Action(""), false, S::CellDo(Cell::Record), "Records into an empty slot, and ends a take. Its track gets armed."),
        ("grid.cell.#.#.select", Action(""), false, S::CellDo(Cell::Select), "Puts the focus of the launcher there."),
        ("grid.column.#.stop", Action(""), false, S::ColumnStop, "Stops the clip of a track."),
        ("grid.column.#.busy", Switch, false, S::ColumnBusy, "Whether a launched clip has the track."),
        ("scenes.count", COUNT, false, S::Scenes, "How many scenes there are."),
        ("grid.row.#.launch", Action(""), false, S::SceneLaunch, "Launches a scene of the window."),
        ("grid.row.#.name", Text, false, S::SceneName, "Its name."),
        ("grid.row.#.state", Text, false, S::SceneState, "The most that a slot of it does, in the words of a slot."),
        ("buses.count", COUNT, false, S::Buses, "How many buses the mixer has."),
        ("bus.#.exists", Switch, false, S::Bus(Strip::Exists), "Whether there is a bus of this number."),
        ("bus.#.name", Text, false, S::Bus(Strip::Name), "Its name."),
        ("bus.#.level", Setting, true, S::Bus(Strip::Level), "Its volume. 0.5 is 0 dB."),
        ("bus.#.pan", Setting, true, S::Bus(Strip::Pan), "Its place between left and right. 0.5 is the middle."),
        ("bus.#.mute", Switch, true, S::Bus(Strip::Mute), "Whether it is muted."),
        ("bus.#.solo", Switch, true, S::Bus(Strip::Solo), "Whether it is soloed."),
        ("bus.#.meter", Number(0., 4., false), false, S::Bus(Strip::Meter), "Its peak. 1 is full scale."),
        ("master.level", Setting, true, S::Master(Strip::Level), "The volume of the mix. Two thirds are 0 dB."),
        ("master.meter", Number(0., 4., false), false, S::Master(Strip::Meter), "The peak of the mix. 1 is full scale."),
        ("drums.ready", Switch, false, S::Drums, "Whether the track that has the focus has a drum machine."),
        ("drums.first", Number(1., 64., true), true, S::DrumFirst, "The pad that pad 1 stands for."),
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
        ("key.root", Number(0., 11., true), false, S::Root, "The root of the key of the project at the playhead, from 0 for C. None without a key."),
        ("key.scale", Text, false, S::Scale, "The name of its scale."),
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
        ("exists", Switch, false, F::Exists, "Whether there is such a track."),
        ("number", PLACE, false, F::Number, "Its place in the project."),
        ("name", Text, true, F::Name, "Its name."),
        ("color", Color, true, F::Color, "Its color. A new one becomes the nearest that tracks can have."),
        ("level", Setting, true, F::Level, "Its volume. 0.5 is 0 dB."),
        ("pan", Setting, true, F::Pan, "Its place between left and right. 0.5 is the middle."),
        ("mute", Switch, true, F::Mute, "Whether it is muted."),
        ("solo", Switch, true, F::Solo, "Whether it is soloed."),
        ("arm", Switch, true, F::Arm, "Whether it is armed for clips."),
        ("monitor", Number(0., 2., true), true, F::Monitor, "How its input is heard: 0 is off, 1 is auto and 2 is always."),
        ("selected", Switch, false, F::Selected, "Whether it is the cursor track."),
        ("select", Action(""), false, F::Select, "Makes it the cursor track."),
        ("meter", Number(0., 4., false), false, F::Meter, "Its peak. 1 is full scale."),
        ("sends", COUNT, false, F::Sends, "How many sends it has."),
        ("send.#", Setting, true, F::Send, "The level of a send."),
        ("send_name.#", Text, false, F::SendName, "The bus it goes to."),
        ("param.@", Setting, true, F::Param, "Any of its settings, by group and name, such as mixer/volume."),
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
        for (path, kind, write, spot, about) in ROWS {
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
            find(&[Some("bank"), Some("track"), None, Some("level")]).unwrap().address(),
            "/bank/track/n/level"
        );
        assert!(root("transport") && !root("fader"));
    }
}

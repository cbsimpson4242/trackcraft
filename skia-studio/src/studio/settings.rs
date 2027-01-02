// SPDX-License-Identifier: GPL-3.0-or-later
//! Settings of the program: how it looks, how it saves and how it behaves.
//! They live in one small file, take effect at once and belong to no project.
//! The settings page shows them as ordinary controls, so the palette finds
//! every one of them.
use super::{
    midi::{GRIDS, LENGTHS},
    *,
};
use crate::{bridge::Tool, theme};
use serde_json::{Map, Value};
use std::fs;

/// Interface scales on offer, in percent. Zero follows the window.
pub const SCALES: [u16; 14] = [
    0, 75, 80, 90, 100, 110, 125, 150, 175, 200, 225, 250, 275, 300,
];
/// Minutes between recovery copies. Zero writes none.
pub const AUTOSAVE: [u8; 4] = [0, 1, 5, 10];
/// Dots in an inch of the screen. Zero takes what the screen tells.
pub const DOTS: [u16; 13] = [
    0, 72, 96, 110, 120, 144, 163, 192, 216, 240, 264, 300, 340,
];
pub const CONTRASTS: std::ops::RangeInclusive<i8> = -1..=3;
/// A setting that is one of a few things.
pub(in crate::studio) trait Turns {
    /// On to another of them, or what is taken from their list.
    fn step(&mut self, d: i32);
}
macro_rules! choices {
    ($(#[$m:meta])* $name:ident { $($(#[$d:meta])* $v:ident $text:literal),* $(,)? }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
        #[serde(rename_all = "kebab-case")]
        pub enum $name { $($(#[$d])* $v),* }
        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$v),*];
            pub fn name(self) -> &'static str {
                match self { $(Self::$v => $text),* }
            }
        }
        impl Turns for $name {
            fn step(&mut self, d: i32) {
                *self = choices::value(Self::ALL, *self, d.signum(), |x| x.name());
            }
        }
    };
}
choices! {
    /// What Space does to the playhead when it stops playback.
    Pause {
        #[default] Stay "Stays where it is",
        Return "Back to its start",
    }
}
choices! {
    /// Where the Stop key and button put the playhead.
    Stop {
        #[default] Song "Start of the song",
        Return "Back to its start",
        Stay "Stays where it is",
    }
}
choices! {
    /// How the view follows the playhead.
    Follow {
        #[default] Page "By page",
        Smooth "Continuous",
        Off "Off",
    }
}
choices! {
    /// A double-click on a clip of the arrangement.
    OnClip {
        #[default] Open "Editor",
        Name "Rename",
        Nothing "Nothing",
    }
}
choices! {
    /// A double-click on the name of a track.
    OnTrack {
        #[default] Name "Rename",
        Devices "Show devices",
        Nothing "Nothing",
    }
}
choices! {
    /// What becomes of other solos with a new one.
    Solos {
        #[default] Add "Join others",
        Alone "One at a time",
    }
}
choices! {
    /// When a clip that plays from a slot is heard as it was edited.
    Edits {
        #[default] Now "At once",
        Round "Next round",
    }
}
choices! {
    /// Height of the rows of the arrangement.
    Rows {
        Small "Small",
        #[default] Medium "Medium",
        Large "Large",
        Huge "Very large",
    }
}
choices! {
    /// When the note about a control appears.
    Hints {
        Off "Off",
        Soon "At once",
        #[default] Rest "After a moment",
        Late "After a while",
    }
}
choices! {
    /// What lanes that are new do when clips or time are moved.
    NewLanes {
        #[default] Project "As the project",
        Follows "Follow clips",
        Stays "Stay",
        Locked "Locked",
    }
}
impl NewLanes {
    pub fn rule(self) -> Option<session::lanes::rules::Rule> {
        use session::lanes::rules::Rule;
        match self {
            Self::Project => None,
            Self::Follows => Some(Rule::Follows),
            Self::Stays => Some(Rule::Stays),
            Self::Locked => Some(Rule::Locked),
        }
    }
}
choices! {
    /// Whether the program can be read aloud and used by other programs.
    Reader {
        #[default] Auto "Automatic",
        On "On",
        Off "Off",
    }
}
choices! {
    /// What a screen reader is told of by itself.
    Says {
        #[default] All "Everything",
        Main "What matters",
        Errors "Errors",
    }
}
choices! {
    /// Where the help panel goes.
    Side {
        #[default] Free "Opposite",
        Right "Right",
        Left "Left",
    }
}
impl Rows {
    pub fn zoom(self) -> f32 {
        match self {
            Self::Small => 0.6,
            Self::Medium => 1.,
            Self::Large => 1.6,
            Self::Huge => 2.6,
        }
    }
}
choices! {
    /// When things are drawn for fingers.
    Fingers {
        Off "Off",
        On "On",
        /// As long as a finger was used last.
        #[default] Auto "Automatic",
    }
}
choices! {
    /// How a finger turns a knob.
    Turn {
        #[default] Straight "Up and down",
        Round "Around it",
    }
}
choices! {
    /// What lies on the page with keys.
    Board {
        #[default] Piano "Piano keys",
        /// Only the notes of the project's key.
        Scale "Pads in the key",
        /// Every note, with rows a fourth apart.
        Fourths "Pads in fourths",
        Kit "Drum pads",
    }
}
choices! {
    /// Where the velocity of a touched key comes from.
    Strike {
        #[default] Place "By place",
        /// Of screens that report it. By place on others.
        Pressure "By pressure",
        /// The velocity of the letters.
        Even "Even",
    }
}
choices! {
    /// What of a pen says how much.
    Source {
        #[default] Pressure "Pressure",
        /// From upright to lying.
        Tilt "Tilt",
        Off "Off",
    }
}
choices! {
    /// What the button at the side of a pen does.
    Barrel {
        #[default] Ring "Ring of actions",
        Pan "Moves the view",
    }
}
choices! {
    /// How the height of a meter goes with the level, see `strips/law.rs`.
    Law {
        /// The same height for each decibel, from -54 up.
        #[default] Even "Even steps",
        /// The same from -90 up, for quiet music.
        Deep "Even, down to -90",
        /// Half of the height for the upper twenty decibels.
        Upper "Wide at the top",
        /// Zero stands twenty decibels below full scale.
        Twenty "Zero at -20 dB",
    }
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: theme::Theme,
    pub contrast: i8,
    /// Percent, or zero for automatic.
    pub scale: u16,
    pub rows: Rows,
    /// Minutes between recovery copies of unsaved work.
    pub autosave: u8,
    pub pause: Pause,
    pub stop: Stop,
    pub follow: Follow,
    pub on_clip: OnClip,
    pub on_track: OnTrack,
    pub new_lanes: NewLanes,
    pub solos: Solos,
    pub edits: Edits,
    /// New clips get a name from their track, their kind and a count.
    pub names: bool,
    /// Piano roll: grid, length and velocity of new notes, in ticks.
    pub grid: u32,
    pub length: u32,
    pub velocity: u8,
    /// Bars of a new sequence.
    pub bars: u32,
    /// Snap and loop in projects that are opened or made.
    pub snap: bool,
    pub looping: bool,
    /// Lowest C of the piano panel, by octave, and how many octaves it shows.
    pub low: u8,
    pub octaves: u8,
    /// Help: notes about controls, the panel, the folder of another language,
    /// and whether the tour was taken or declined.
    pub hints: Hints,
    pub reader: Reader,
    pub says: Says,
    pub help_side: Side,
    pub help_width: u16,
    pub language: String,
    pub toured: bool,
    /// Where presets are, and how the browser plays them.
    pub browser: browser::Wishes,
    /// The display system from the next start on, and what is particular to it,
    /// see `display_page.rs`.
    pub display: crate::display::choose::Wish,
    pub pointer: display_page::Pointer,
    pub desktop_keys: bool,
    pub plugins_above: bool,
    /// The windows of the program, see `displays.rs`.
    pub(super) windows: displays::Store,
    /// Fingers: how they turn knobs, and the dots in an inch of the screen if
    /// it does not say so itself.
    pub fingers: Fingers,
    pub turn: Turn,
    pub dots: u16,
    /// A tap between two small controls enlarges them.
    pub glass: bool,
    /// The page with keys: what lies on it, and what a finger does there.
    pub board: Board,
    pub strike: Strike,
    pub slides: bool,
    /// Modifier keys at the lower end of the window while it is for fingers.
    pub keys: bool,
    /// Commands in the ring that are not the usual ones, by what it is for and
    /// by place.
    pub ring: std::collections::BTreeMap<String, std::collections::BTreeMap<u8, String>>,
    /// Pens: where the velocity of drawn notes and the level of drawn curves come
    /// from, how pressure is taken, the side button, and whether leaning it
    /// changes the timbre of a touched key.
    pub notes: Source,
    pub curves: Source,
    pub feel: crate::touch::pen::Feel,
    pub barrel: Barrel,
    pub tilt: bool,
    /// The mixer: the law of the meters.
    pub law: Law,
    /// Nothing moves on by itself, see `motion.rs`.
    pub less_motion: bool,
    /// Written by a later version, and kept.
    #[serde(flatten)]
    other: Map<String, Value>,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: Default::default(),
            contrast: 0,
            scale: 0,
            rows: Default::default(),
            autosave: 1,
            pause: Default::default(),
            stop: Default::default(),
            follow: Default::default(),
            on_clip: Default::default(),
            on_track: Default::default(),
            new_lanes: Default::default(),
            solos: Default::default(),
            edits: Default::default(),
            names: true,
            grid: session::STEP,
            length: session::STEP,
            velocity: 96,
            bars: 1,
            snap: true,
            looping: true,
            low: 3,
            octaves: 4,
            hints: Default::default(),
            reader: Default::default(),
            says: Default::default(),
            help_side: Default::default(),
            help_width: help::WIDTH,
            language: String::new(),
            toured: false,
            browser: Default::default(),
            display: Default::default(),
            pointer: Default::default(),
            desktop_keys: false,
            plugins_above: true,
            windows: Default::default(),
            fingers: Default::default(),
            turn: Default::default(),
            dots: 0,
            glass: true,
            board: Default::default(),
            strike: Default::default(),
            slides: true,
            keys: true,
            ring: Default::default(),
            notes: Default::default(),
            curves: Source::Off,
            feel: Default::default(),
            barrel: Default::default(),
            tilt: false,
            law: Default::default(),
            less_motion: false,
            other: Map::new(),
        }
    }
}
impl Settings {
    fn valid(&self) -> bool {
        CONTRASTS.contains(&self.contrast)
            && SCALES.contains(&self.scale)
            && AUTOSAVE.contains(&self.autosave)
            && GRIDS.iter().any(|s| s.0 == self.grid)
            && LENGTHS.iter().any(|s| s.0 == self.length)
            && (1..=127).contains(&self.velocity)
            && (1..=session::MAX_BARS).contains(&self.bars)
            && (1..=7).contains(&self.octaves)
            && self.low <= 9
            && help::WIDTHS.contains(&self.help_width)
            && self.browser.valid()
            && self.windows.valid()
            && DOTS.contains(&self.dots)
    }
    /// Takes every entry that makes sense and leaves the others at what they
    /// are by default. The second value counts those.
    fn read(data: &[u8]) -> Result<(Self, usize)> {
        let Value::Object(entries) = serde_json::from_slice(data)? else {
            anyhow::bail!("No settings in it");
        };
        let (mut good, mut now, mut bad) = (Map::new(), Self::default(), 0);
        for (key, value) in entries {
            let mut next = good.clone();
            next.insert(key, value);
            match serde_json::from_value::<Self>(Value::Object(next.clone())) {
                Ok(s) if s.valid() => (good, now) = (next, s),
                _ => bad += 1,
            }
        }
        Ok((now, bad))
    }
}

/// The settings, where they are kept, and what else moves from project to
/// project with them.
pub struct Prefs {
    pub set: Settings,
    /// None keeps them in memory, as tests do.
    file: Option<PathBuf>,
    /// The settings page is shown in place of the session page.
    pub page: bool,
    /// Scale that the window has room for, and shows. The program tells.
    pub shown: f32,
    pub(super) journal: recovery::Journal,
    pub(super) display: display_page::Sight,
}
impl Default for Prefs {
    fn default() -> Self {
        Self {
            set: Default::default(),
            file: None,
            page: false,
            shown: 1.,
            journal: Default::default(),
            display: Default::default(),
        }
    }
}

pub(super) fn on(x: bool) -> &'static str {
    if x {
        "On"
    } else {
        "Off"
    }
}
fn ticks(all: &[(u32, &'static str)], n: u32) -> &'static str {
    all.iter().find(|s| s.0 == n).map_or("", |s| s.1)
}

impl Studio {
    /// Read the settings. Only the program itself calls this, so tests never
    /// touch a real settings folder.
    pub fn load_settings(&mut self, path: Option<PathBuf>) {
        let Some(path) = path else { return };
        let read = |p: &Path| -> Result<(Settings, usize)> {
            ensure!(p.metadata()?.len() < 1 << 20, "File too large");
            Settings::read(&fs::read(p)?)
        };
        match read(&path) {
            Ok((set, bad)) => {
                self.prefs.set = set;
                if bad > 0 {
                    self.status = format!("{bad} settings were not understood and are at default");
                }
            }
            Err(_) if !path.exists() => {}
            Err(e) => {
                // A copy stays for whoever wants to repair it.
                let _ = fs::copy(&path, path.with_extension("json.bak"));
                self.status = format!("{} unreadable: {e:#}", path.display());
            }
        }
        let (folder, first) = (path.parent().map(Path::to_owned), !path.exists());
        self.prefs.file = Some(path);
        self.settle_prefs(true);
        self.help_begin(folder.as_deref(), first);
    }
    pub(super) fn store_settings(&mut self) {
        let Some(path) = &self.prefs.file else { return };
        let write = || -> Result<()> {
            fs::create_dir_all(path.parent().context("Missing settings folder")?)?;
            session::swap_file(path, |file| {
                Ok(serde_json::to_writer_pretty(file, &self.prefs.set)?)
            })
        };
        if let Err(e) = write() {
            self.status = format!("Settings not saved: {e:#}");
        }
    }
    /// Change something, let it take effect and keep it.
    pub(super) fn prefer(&mut self, change: impl FnOnce(&mut Settings)) {
        let before = self.prefs.set.clone();
        change(&mut self.prefs.set);
        if self.prefs.set == before {
            return;
        }
        let (a, b) = (&before, &self.prefs.set);
        if (a.grid, a.length, a.velocity) != (b.grid, b.length, b.velocity) {
            self.midi.begin_with(b.grid, b.length, b.velocity);
        }
        if a.rows != b.rows {
            self.arrange.zoom = b.rows.zoom();
            self.reveal_row(session::folders::Row::Track(self.now.track));
        }
        self.access_settle(false);
        self.store_settings();
    }
    /// A project that is new here begins with what is set.
    pub(super) fn settle_prefs(&mut self, again: bool) {
        if std::mem::replace(&mut self.keep.settled, true) && !again {
            return;
        }
        let set = &self.prefs.set;
        self.midi.begin_with(set.grid, set.length, set.velocity);
        self.arrange.zoom = set.rows.zoom();
        self.snap = set.snap;
        self.looping = set.looping;
    }
    /// The colours that everything is drawn in.
    pub fn look(&self) -> theme::Look {
        theme::Look {
            theme: self.prefs.set.theme,
            contrast: self.prefs.set.contrast,
        }
    }
    #[cfg(test)]
    pub fn dress(&mut self, theme: theme::Theme, contrast: i8) {
        self.prefer(|s| (s.theme, s.contrast) = (theme, contrast));
    }
    /// The scale that was chosen, if any.
    pub fn fixed_scale(&self) -> Option<f32> {
        match self.prefs.set.scale {
            0 => None,
            n => Some(n as f32 / 100.),
        }
    }
    /// The scale the window is drawn at.
    pub fn scaled(&mut self, shown: f32) {
        self.prefs.shown = shown;
    }
    pub fn scale_step(&mut self, d: i32) -> Result<()> {
        let next = self.scale_beside(d).context(match d > 0 {
            true => "This is the largest scale",
            false => "This is the smallest scale",
        })?;
        self.prefer(|s| s.scale = next);
        self.status = format!("Interface at {next}%");
        Ok(())
    }
    /// The next step. From automatic, it is the one beside what is shown.
    pub(super) fn scale_beside(&self, d: i32) -> Option<u16> {
        let now = match self.prefs.set.scale {
            0 => (self.prefs.shown * 100.).round() as u16,
            n => n,
        };
        let mut all = SCALES[1..].iter().copied();
        match d > 0 {
            true => all.find(|s| *s > now),
            false => all.rev().find(|s| *s < now),
        }
    }
    pub fn scale_auto(&mut self) -> Result<()> {
        self.prefer(|s| s.scale = 0);
        self.status = "Interface scale follows the window".into();
        Ok(())
    }
    pub(super) fn scale_turn(&mut self, d: i32) -> Result<()> {
        let name = |n: &u16| match n {
            0 => "Automatic".into(),
            n => format!("{n}%"),
        };
        let next = choices::turn(&SCALES, &self.prefs.set.scale, d.signum(), name)?;
        self.prefer(|s| s.scale = next);
        // How much of it there is room for is known with the next picture.
        match self.prefs.set.scale {
            0 => return self.scale_auto(),
            n => self.status = format!("Interface at {n}%"),
        }
        Ok(())
    }
    pub fn theme_step(&mut self, d: i32) -> Result<()> {
        let now = self.prefs.set.theme;
        let next = choices::turn(&theme::Theme::ALL, &now, d.signum(), |t| t.name())?;
        self.prefer(|s| s.theme = next);
        self.status = format!("{} theme", self.prefs.set.theme.name());
        Ok(())
    }
    pub fn rows_preset(&mut self, rows: Rows) -> Result<()> {
        self.prefer(|s| s.rows = rows);
        // Also when it was chosen before and the rows were changed since.
        self.arrange.zoom = rows.zoom();
        self.reveal_row(session::folders::Row::Track(self.now.track));
        self.status = format!("{} rows", rows.name());
        Ok(())
    }
    pub fn open_settings(&mut self) -> Result<()> {
        self.action(Action::Tab(Tab::Tools(0)))?;
        self.prefs.page = true;
        self.status = "Settings   •   They apply at once   •   F1 returns to Session".into();
        Ok(())
    }
    pub(super) fn scale_text(&self) -> String {
        let shown = (self.prefs.shown * 100.).round() as u16;
        match self.prefs.set.scale {
            0 => format!("Auto • {shown}%"),
            n if shown + 1 < n => format!("{shown}% of {n}%"),
            n => format!("{n}%"),
        }
    }
    pub(super) fn settings_tools(&self) -> Vec<Tool> {
        let s = &self.prefs.set;
        let key = |id: &str| self.key_text(id);
        let play = &self.playing;
        vec![
            tool("Look", "Theme", s.theme.name(), false),
            tool(
                "Look",
                "Contrast",
                theme::contrast_name(s.contrast),
                s.contrast != 0,
            ),
            tool("Look", "Interface scale", self.scale_text(), s.scale != 0),
            tool("Look", "Track height", s.rows.name(), false),
            tool("Look", "Back to session", key("go.session"), false),
            tool(
                "Saving",
                "Autosave",
                match s.autosave {
                    0 => "Off".to_string(),
                    n => format!("Every {n} min"),
                },
                s.autosave != 0,
            ),
            tool("Saving", "Snapshots", key("project.versions"), false),
            tool(
                "Saving",
                "Open last projects",
                if self.shelf.settings.reopen {
                    "On start"
                } else {
                    "Off"
                },
                self.shelf.settings.reopen,
            ),
            tool(
                "Saving",
                "Start page",
                if self.shelf.settings.no_start {
                    "Off"
                } else {
                    "On start"
                },
                !self.shelf.settings.no_start,
            ),
            tool(
                "Library",
                "Library folder",
                Self::folder_text(self.library_folder().as_ref()),
                s.browser.library.is_some(),
            ),
            tool(
                "Library",
                "Other folders",
                arrange::count(s.browser.folders.len(), "folder"),
                false,
            ),
            tool(
                "Library",
                "Remove folder",
                Self::folder_text(s.browser.folders.last()),
                false,
            ),
            tool(
                "Library",
                "Project folders",
                match self.start_folders().len() {
                    0 => "None".to_string(),
                    n => n.to_string(),
                },
                false,
            ),
            tool(
                "Library",
                "Creator",
                match s.browser.creator.as_str() {
                    "" => "Nobody",
                    name => name,
                },
                false,
            ),
            tool(
                "Library",
                "Preview level",
                format!("{}%", s.browser.level),
                false,
            ),
            tool(
                "Library",
                "Hear at once",
                on(s.browser.hear),
                s.browser.hear,
            ),
            tool(
                "Library",
                "Samples in tempo",
                on(s.browser.fit),
                s.browser.fit,
            ),
            tool(
                "Library",
                "Keep mappings",
                on(s.browser.keep),
                s.browser.keep,
            ),
            tool("Audio", "Audio device", key("go.audio"), false),
            tool("Audio", "Monitors", "Open", false),
            tool("Playing", "Space", s.pause.name(), false),
            tool("Playing", "Stop", s.stop.name(), false),
            tool(
                "Playing",
                "Follow playhead",
                s.follow.name(),
                s.follow != Follow::Off,
            ),
            tool("Playing", "Solos", s.solos.name(), s.solos != Solos::Add),
            tool("Playing", "Snap at first", on(s.snap), s.snap),
            tool("Playing", "Loop at first", on(s.looping), s.looping),
            tool(
                "Playing",
                "Playing slots",
                s.edits.name(),
                s.edits == Edits::Round,
            ),
            tool(
                "Playing",
                "Sync",
                self.sync_mark().map_or("Off", |m| m.name),
                self.sync_mark().is_some(),
            ),
            tool("Editing", "Double-click clip", s.on_clip.name(), false),
            tool("Editing", "Double-click track", s.on_track.name(), false),
            tool(
                "Editing",
                "New lanes",
                s.new_lanes.name(),
                s.new_lanes != NewLanes::Project,
            ),
            tool("Editing", "Name new clips", on(s.names), s.names),
            tool("Editing", "Note grid", ticks(&GRIDS, s.grid), false),
            tool("Editing", "Note length", ticks(&LENGTHS, s.length), false),
            tool("Editing", "Note velocity", s.velocity, false),
            tool(
                "Editing",
                "New sequence",
                arrange::count(s.bars as usize, "bar"),
                false,
            ),
            tool(
                "Screen reader",
                "Support",
                s.reader.name(),
                s.reader != Reader::Off,
            ),
            tool("Screen reader", "Listening", self.access_line(), false),
            tool("Screen reader", "Announced", s.says.name(), s.says != Says::All),
            tool("Playing notes", "Computer keys", key("keys.piano"), play.on),
            tool("Playing notes", "Octave", play.octave_name(), false),
            tool("Playing notes", "Velocity", play.velocity, false),
            tool(
                "Playing notes",
                "Piano panel",
                key("keys.panel"),
                play.panel,
            ),
            tool(
                "Playing notes",
                "Lowest key",
                format!("C{}", s.low as i32 - 1),
                false,
            ),
            tool("Playing notes", "Octaves shown", s.octaves, false),
            tool("Playing notes", "Controllers", "Open", false),
            tool("Playing notes", "Network control", "Open", false),
            tool("Help", "Hints", s.hints.name(), s.hints != Hints::Off),
            tool("Help", "Help panel", s.help_side.name(), false),
            tool("Help", "Language", self.language_name(), false),
            tool("Help", "Manual", key("help.manual"), false),
            tool("Help", "Shortcuts", key("help.shortcuts"), false),
            tool("Help", "Tour", key("help.tour"), false),
            tool("Displays", "Touch, pen", s.fingers.name(), false),
        ]
        .into_iter()
        .chain(self.display_tools())
        .chain([
            tool("Displays", "Meter law", s.law.name(), false),
            tool("Displays", "Motion", if s.less_motion { "Less" } else { "Full" }, s.less_motion),
        ])
        .collect()
    }
    pub(super) fn settings_tool(&mut self, k: usize, d: i32) -> Result<()> {
        let what = self.panel.tools.get(k).map(|t| (t.group, t.label.clone()));
        let (group, label) = what.context("Control changed")?;
        let by = |n: u8, d: i32, low: i32, high: i32| (n as i32 + d).clamp(low, high) as u8;
        match (group, label.as_str()) {
            (_, "Theme") => return self.theme_step(d),
            (_, "Contrast") => {
                let all: Vec<i8> = CONTRASTS.collect();
                let now = self.prefs.set.contrast - CONTRASTS.start();
                let name = |i: usize| theme::contrast_name(all[i]);
                let next = all[choices::pick_to(now as usize, d, all.len(), name)?];
                self.prefer(|s| s.contrast = next)
            }
            (_, "Interface scale") => return self.scale_turn(d),
            (_, "Track height") => {
                let now = self.prefs.set.rows;
                let next = choices::turn(Rows::ALL, &now, d.signum(), |r| r.name())?;
                return self.rows_preset(next);
            }
            ("Displays", "Motion") => {
                let less = choices::either(self.prefs.set.less_motion, ["Full", "Less"])?;
                self.prefer(|s| s.less_motion = less)
            }
            (_, "Back to session") => self.prefs.page = false,
            (_, "Profile") => return self.profile_step(d),
            (_, "Display system") => return self.open_display(),
            (_, "Touch, pen") => return self.open_touch(),
            (_, "Autosave") => {
                let name = |n: &u8| match n {
                    0 => "Off".to_string(),
                    n => format!("Every {n} min"),
                };
                let now = self.prefs.set.autosave;
                let next = choices::turn(&AUTOSAVE, &now, d.signum(), name)?;
                self.prefer(|s| s.autosave = next);
                self.panel.restart();
                self.status = match self.prefs.set.autosave {
                    0 => "No recovery copies are written by themselves".into(),
                    n => format!("Unsaved work gets a recovery copy every {n} min"),
                };
                return Ok(());
            }
            (_, "Snapshots") => return self.show_list(lists::Scope::Versions),
            (_, "Open last projects") => return self.toggle_reopen(),
            (_, "Start page") => {
                self.start_toggle();
                return Ok(());
            }
            (_, "Project folders") if d < 0 => return self.start_drop_folder(),
            (_, "Project folders") => return self.start_ask_folder(),
            (_, "Sync") => return self.open_sync(),
            (_, "Shortcuts") => return self.perform(commands::index("help.shortcuts")),
            (_, "Space") => self.prefer(|s| s.pause.step(d)),
            (_, "Stop") => self.prefer(|s| s.stop.step(d)),
            (_, "Follow playhead") => self.prefer(|s| s.follow.step(d)),
            (_, "Meter law") => self.prefer(|s| s.law.step(d)),
            (_, "Solos") => self.prefer(|s| s.solos.step(d)),
            (_, "Snap at first") => self.prefer(|s| s.snap = !s.snap),
            (_, "Loop at first") => self.prefer(|s| s.looping = !s.looping),
            (_, "Double-click clip") => self.prefer(|s| s.on_clip.step(d)),
            (_, "Double-click track") => self.prefer(|s| s.on_track.step(d)),
            (_, "New lanes") => self.prefer(|s| s.new_lanes.step(d)),
            (_, "Playing slots") => self.prefer(|s| s.edits.step(d)),
            (_, "Name new clips") => self.prefer(|s| s.names = !s.names),
            (_, "Note grid") => {
                let (all, name) = (GRIDS.map(|g| g.0), |n: &u32| ticks(&GRIDS, *n));
                self.prefer(|s| s.grid = choices::value(&all, s.grid, d.signum(), name))
            }
            (_, "Note length") => {
                let (all, name) = (LENGTHS.map(|g| g.0), |n: &u32| ticks(&LENGTHS, *n));
                self.prefer(|s| s.length = choices::value(&all, s.length, d.signum(), name))
            }
            (_, "Note velocity") => self.prefer(|s| s.velocity = by(s.velocity, d * 4, 1, 127)),
            (_, "New sequence") => {
                let all = [1, 2, 4, 8, 16, 32, 64u32];
                let now = self.prefs.set.bars;
                let next = || {
                    let to = if d > 0 { (now * 2).min(64) } else { (now / 2).max(1) };
                    Ok(all.iter().position(|n| *n >= to).unwrap_or(6))
                };
                let at = all.iter().position(|n| *n == now);
                let name = |i: usize| arrange::count(all[i] as usize, "bar");
                let next = all[choices::choose(at, all.len(), name, next)?];
                self.prefer(|s| s.bars = next)
            }
            (_, "Computer keys") => return self.piano_toggle(),
            (_, "Octave") => return self.piano_octave(d),
            (_, "Velocity") => return self.piano_velocity(d * 8),
            (_, "Piano panel") => return self.piano_panel(),
            (_, "Lowest key") => return self.piano_range(d, 0),
            (_, "Octaves shown") => return self.piano_range(0, d),
            (_, "Audio device") => return self.open_audio(),
            (_, "Monitors") => return self.open_monitors(),
            (_, "Controllers") => return self.perform(commands::index("go.controllers")),
            (_, "Network control") => return self.perform(commands::index("go.network")),
            (_, "Hints") => self.prefer(|s| s.hints.step(d)),
            ("Screen reader", "Support") => self.prefer(|s| s.reader.step(d)),
            ("Screen reader", "Announced") => self.prefer(|s| s.says.step(d)),
            (_, "Listening") => return self.access_help(),
            (_, "Help panel") => self.prefer(|s| s.help_side.step(d)),
            (_, "Language") => return self.language_step(d),
            (_, "Manual") => return self.perform(commands::index("help.manual")),
            (_, "Tour") => return self.perform(commands::index("help.tour")),
            ("Library", name) => return self.library_wish(name, d),
            _ => anyhow::bail!("Control changed"),
        }
        let value = self.settings_tools().into_iter().nth(k);
        if let Some(t) = value {
            self.status = format!("{}   •   {}", t.label, t.value);
        }
        Ok(())
    }
}

mod motion;
#[cfg(test)]
#[path = "settings_tests.rs"]
mod tests;

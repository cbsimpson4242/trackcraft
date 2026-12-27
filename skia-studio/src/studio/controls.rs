// SPDX-License-Identifier: GPL-3.0-or-later
//! What every control on the tool pages does. The palette, the shortcuts page,
//! the status line and the exported key list all read this table.
//!
//! A row is heading, label, right click and description. The heading and label
//! are the ones the page draws, so a row follows its control when others move.
//! The right click is "" where it lowers the value, "=" where it does nothing
//! else, or words that finish "Right-click ...". A label of "*" describes every
//! control under that heading which has no row of its own. A description that
//! starts with "@" names the action the control stands for.
//!
//! Settings of the instrument collection are not listed one by one. They come
//! from the lists the instruments keep themselves, and `SOUND` describes them.
use super::{clip, device, envelope, modulation, patch};
use crate::{
    audio::instruments::{Kind, Unit, KNOBS},
    bridge::Action,
};
use std::{borrow::Cow, sync::OnceLock};

/// One set of controls. Several can share a function key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Sheet {
    Files,
    Session,
    Engine,
    Master,
    /// Notes, templates and snapshots of the project.
    Project,
    /// How the program looks, saves and behaves.
    Settings,
    Exchange,
    Library,
    Takes,
    Recording,
    Clip,
    Stretch,
    /// Bounces, their files and the recording of the master.
    Bounce,
    Midi,
    Detail,
    NoteFx,
    Instrument,
    /// MIDI ports, mappings, remote controls and the connections of a track.
    Ports,
    Mappings,
    Remotes,
    TrackMidi,
    Launch,
    Mix,
    Buses,
    Sound,
    /// Hosted plug-ins, on the page of the sound devices.
    Hosted,
    Time,
    Patch,
    Modulators,
    /// Drawn by the automation page itself, not from a list of tools.
    Automation,
    /// The same for the editor of an audio clip on the Notes tab.
    Audio,
}
impl Sheet {
    /// Tool page the sheet is drawn on, counted from zero.
    pub fn page(self) -> usize {
        match self {
            Self::Files
            | Self::Session
            | Self::Engine
            | Self::Master
            | Self::Project
            | Self::Settings
            | Self::Exchange
            | Self::Library => 0,
            Self::Takes | Self::Recording => 1,
            Self::Clip | Self::Stretch | Self::Bounce => 2,
            Self::Midi | Self::Detail | Self::NoteFx | Self::Instrument => 3,
            Self::Ports | Self::Mappings | Self::Remotes | Self::TrackMidi => 3,
            Self::Launch => 4,
            Self::Mix | Self::Buses => 5,
            Self::Sound | Self::Hosted => 6,
            Self::Time => 8,
            Self::Automation => 10,
            Self::Patch => 11,
            Self::Modulators => modulation::PAGE,
            // Not a tool page.
            Self::Audio => 13,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Files => "File list",
            Self::Session => "Session page",
            Self::Engine => "Engine page",
            Self::Master => "Export page",
            Self::Project => "Project page",
            Self::Settings => "Settings page",
            Self::Exchange => "Import and export page",
            Self::Library => "Library",
            Self::Bounce => "Bounce page",
            Self::Takes => "Takes page",
            Self::Recording => "Recording page",
            Self::Clip => "Clip page",
            Self::Stretch => "Stretch page",
            Self::Midi => "MIDI page",
            Self::Detail => "Note detail page",
            Self::NoteFx => "Note effect pages",
            Self::Instrument => "Instrument pages",
            Self::Ports => "MIDI ports page",
            Self::Mappings => "Mappings page",
            Self::Remotes => "Remote controls page",
            Self::TrackMidi => "Track MIDI page",
            Self::Launch => "Launch page",
            Self::Mix => "Mix page",
            Self::Buses => "Bus pages",
            Self::Sound => "Sound pages",
            Self::Hosted => "Plug-in pages",
            Self::Time => "Time page",
            Self::Patch => "Patch pages",
            Self::Modulators => "Modulator page",
            Self::Automation => "Automation page",
            Self::Audio => "Audio clip editor",
        }
    }
    /// First part of a control's stable id.
    fn id(self) -> &'static str {
        match self {
            Self::Files => "files",
            Self::Session => "session",
            Self::Engine => "engine-page",
            Self::Master => "export",
            Self::Project => "project-page",
            Self::Settings => "settings",
            Self::Exchange => "exchange",
            Self::Library => "library-page",
            Self::Bounce => "bounce",
            Self::Takes => "takes",
            Self::Recording => "recording",
            Self::Clip => "clip",
            Self::Stretch => "stretch",
            Self::Midi => "midi",
            Self::Detail => "note",
            Self::NoteFx => "notefx",
            Self::Instrument => "instrument",
            Self::Ports => "ports",
            Self::Mappings => "mappings",
            Self::Remotes => "remotes",
            Self::TrackMidi => "track-midi",
            Self::Launch => "launch",
            Self::Mix => "mix",
            Self::Buses => "bus",
            Self::Sound => "sound",
            Self::Hosted => "plugin-page",
            Self::Time => "time",
            Self::Patch => "patch",
            Self::Modulators => "modulator-page",
            Self::Automation => "curves",
            Self::Audio => "waveform",
        }
    }
}

#[derive(Clone, Copy)]
pub struct Control {
    pub sheet: Sheet,
    pub group: &'static str,
    pub label: &'static str,
    right: &'static str,
    about: &'static str,
}
impl Control {
    /// Action this control stands for, if it has no description of its own.
    pub fn alias(&self) -> Option<&'static str> {
        self.about.strip_prefix('@')
    }
    pub fn about(&self) -> &'static str {
        if self.alias().is_some() {
            ""
        } else {
            self.about
        }
    }
    /// What the right button does, as a sentence, where that is worth saying.
    pub fn right(&self) -> Option<String> {
        match self.right {
            "=" => None,
            "" => Some("Right-click lowers it".into()),
            other => Some(format!("Right-click {other}")),
        }
    }
    /// The right button is an action of its own.
    pub fn lowers(&self) -> bool {
        self.right != "="
    }
    /// Named controls can have keys. "*" rows only describe.
    pub fn named(&self) -> bool {
        self.label != "*"
    }
    /// "takes.punch.in-at-cursor". Kept in the shortcut file, so a control that
    /// changes its heading or label loses its key.
    pub fn id(&self) -> String {
        let slug = |s: &str| {
            let s = s.split(" / ").next().unwrap_or(s).to_lowercase();
            let words = s.split(|c: char| !c.is_alphanumeric());
            words
                .filter(|w| !w.is_empty())
                .collect::<Vec<_>>()
                .join("-")
        };
        let (a, b) = (slug(self.group), slug(self.label));
        format!("{}.{a}.{b}", self.sheet.id())
    }
}

type Row = (&'static str, &'static str, &'static str, &'static str);
#[rustfmt::skip]
const TABLE: &[(Sheet, &[Row])] = &[
    (
        Sheet::Session,
        &[
            ("Project", "New session", "opens notes, templates and snapshots", "@file.new"),
            ("Project", "Open or import", "=", "@file.browse"),
            ("Project", "Save", "asks for a new name", "@file.save"),
            ("Project", "Export master", "opens format and loudness options", "@file.export"),
            ("Library", "Library / sessions", "browses saved sessions", "@file.library"),
            ("Library", "Recovery", "=", "Browse the automatic recovery copies"),
            ("Library", "Takes", "=", "Browse recorded takes"),
            ("Library", "Demo", "=", "Load the demo song"),
            ("Audio", "Input", "goes back one", "Choose the audio input device"),
            ("Audio", "Output", "goes back one", "Choose the audio output device"),
            ("Audio", "Buffer", "", "Frames per audio block. Small reacts faster, large is safer"),
            ("Audio", "Rate", "", "Sample rate asked of the audio device"),
            ("Audio", "Monitor", "=", "Hear the input while recording. Use headphones"),
            ("Timeline", "Tempo", "", "Tempo at the start of the song"),
            ("Timeline", "Snap", "=", "@edit.snap"),
            ("Timeline", "Loop", "=", "@transport.loop"),
            ("Timeline", "Fit", "=", "@view.fit"),
            ("Exchange", "File formats", "=", "@file.exchange"),
            ("Exchange", "DAWproject", "=", "@file.export-dawproject"),
            ("Exchange", "All MIDI", "=", "@file.export-midi"),
            ("Program", "Settings", "=", "@go.settings"),
            ("Program", "Shortcuts", "=", "@help.shortcuts"),
            ("Program", "Computer keys", "=", "@keys.piano"),
            ("Program", "Piano panel", "=", "@keys.panel"),
            ("Engine", "Cores", "", "Cores that mix. Auto leaves one free, 1 mixes on the audio thread alone"),
            ("Engine", "Load", "=", "@go.engine"),
            ("Engine", "Late blocks", "=", "@engine.reset"),
        ],
    ),
    (
        Sheet::Exchange,
        &[
            ("Import", "Import files", "=", "@file.browse"),
            ("Import", "Several files", "=", "Give every imported file a track, or put them on one track in a row"),
            ("Import", "More channels", "goes back one", "Mix files with more than two channels to stereo, or split them"),
            ("Import", "Loops", "=", "Stretch loops that say how long they are to the song tempo"),
            ("Import", "Fit last loop", "=", "Make the loop imported last follow the song tempo"),
            ("MIDI files", "Tempo map", "goes back one", "Take tempo and meter from MIDI files, or keep those of the project"),
            ("MIDI files", "Tracks", "=", "Make a track for every channel, or keep the tracks of the file"),
            ("MIDI files", "Write notes", "=", "Export notes with effects, repeats, chance and groove, or as written"),
            ("MIDI files", "Export all MIDI", "=", "@file.export-midi"),
            ("Projects", "Export DAWproject", "=", "@file.export-dawproject"),
            ("Projects", "Export folder", "=", "@file.export-folder"),
            ("Projects", "Results", "=", "@file.results"),
            ("Audio files", "Export clips", "=", "@file.export-clips"),
            ("Audio files", "Stems and MIDI", "=", "@file.export-parts"),
            ("Audio files", "Format", "=", "@file.export-options"),
            ("Audio files", "Cancel", "=", "@file.cancel-exchange"),
            ("Results", "Back to options", "=", "Return to the import and export options"),
            ("Results", "Earlier lines", "=", "Scroll the results up"),
            ("Results", "Later lines", "=", "Scroll the results down"),
            ("Results", "Save as text", "=", "Write the results to a text file"),
        ],
    ),
    (
        Sheet::Engine,
        &[
            ("Engine", "Page", "goes back one", "Show the next tracks and buses"),
            ("Engine", "Cores", "", "Cores that mix. Auto leaves one free, 1 mixes on the audio thread alone"),
            ("Engine", "Load", "=", "Time a block takes, of the time it lasts. Click to forget the peak"),
            ("Engine", "Late blocks", "=", "Blocks that took longer than they last. Click to start again"),
            ("Engine", "Back to session", "=", "Return to the Session page"),
            ("Load by track", "*", "=", "Share of the work and time in every block. Click to select the track"),
            ("More tracks", "*", "=", "Share of the work and time in every block. Click to select the track"),
            ("Load by bus", "*", "=", "Share of the work and time in every block. Click for the bus pages"),
        ],
    ),
    (
        Sheet::Master,
        &[
            ("Export", "Export master", "=", "Render the range below with these settings"),
            ("Export", "Export stems", "=", "Render every track to its own file in a new folder"),
            ("Export", "Analyze only", "=", "Measure loudness and peaks without writing a file"),
            ("Export", "Cancel", "=", "Stop the export that is running"),
            ("Format", "Format", "goes back one", "File format of the export"),
            ("Format", "Sample rate", "", "Sample rate of the exported file"),
            ("Format", "Bit depth", "", "Bits per sample. 32-bit float never clips"),
            ("Format", "Quality", "", "Bit rate of a compressed file"),
            ("Format", "Dither", "goes back one", "Noise that hides rounding at low bit depths"),
            ("Loudness", "Normalize", "=", "Bring the export to the target loudness"),
            ("Loudness", "Preset", "goes back one", "Loudness targets for common destinations"),
            ("Loudness", "Target", "", "Loudness to reach, in LUFS"),
            ("Loudness", "Peak ceiling", "", "Highest true peak allowed, in dBTP"),
            ("Range", "Start at cursor", "=", "Begin the export at the playhead"),
            ("Range", "End at cursor", "=", "End the export at the playhead"),
            ("Range", "Selected clip", "=", "Export only the time of the selected clip"),
            ("Range", "Whole song", "=", "Export from start to end"),
            ("Range", "Effect tail", "", "Seconds kept after the end for echoes and reverb"),
            ("Results", "*", "=", "Measured by the last export or analysis"),
        ],
    ),
    (
        Sheet::Project,
        &[
            ("Notes", "Title", "=", "Title of the piece, kept in the project"),
            ("Notes", "Author", "=", "Who made it, kept in the project"),
            ("Notes", "Comments", "=", "Anything worth remembering, kept in the project"),
            ("Notes", "Back to session", "=", "Return to the session controls"),
            ("Files", "Collect and save", "=", "@project.collect"),
            ("Files", "Size on disk", "=", "Size of the last file, and where it is"),
            ("Files", "Plug-ins outside", "=", "What the project needs besides its own file"),
            ("Files", "Recent projects", "=", "@project.recent"),
            ("Templates", "Save as template", "=", "@project.save-template"),
            ("Templates", "New from template", "=", "@project.templates"),
            ("Templates", "New projects start", "goes back one", "Choose the template of new projects, or an empty one"),
            ("Templates", "Open last projects", "=", "@project.reopen-all"),
            ("Going back", "Undo history", "=", "@edit.history"),
            ("Going back", "Snapshots", "=", "@project.versions"),
            ("Going back", "Snapshot now", "=", "@project.snapshot"),
            ("Going back", "Reopen closed", "=", "@project.reopen"),
            ("Recent", "*", "takes it off the list", "Open this project"),
        ],
    ),
    (
        Sheet::Settings,
        &[
            ("Look", "Theme", "goes back one", "Dark, light, or high contrast"),
            ("Look", "Contrast", "", "How far text and lines stand out from what is behind them"),
            ("Look", "Interface scale", "goes back one", "Size of everything, as far as there is room. Automatic follows the window"),
            ("Look", "Track height", "goes back one", "Height of the rows of the arrangement, here and in new projects"),
            ("Look", "Back to session", "=", "Return to the session controls"),
            ("Saving", "Autosave", "goes back one", "How often unsaved work gets a recovery copy. The project's file is not touched"),
            ("Saving", "Snapshots", "=", "@project.versions"),
            ("Saving", "Open last projects", "=", "@project.reopen-all"),
            ("Saving", "Shortcuts", "=", "@help.shortcuts"),
            ("Playing", "Space", "goes back one", "Where the playhead goes when Space stops playback"),
            ("Playing", "Stop", "goes back one", "Where the playhead goes with the Stop button and key"),
            ("Playing", "Follow playhead", "goes back one", "Turn the page when the playhead leaves the view, keep it in the middle, or stay"),
            ("Playing", "Snap at first", "=", "Whether projects start with snap to grid"),
            ("Playing", "Loop at first", "=", "Whether projects start with loop turned on"),
            ("Editing", "Double-click clip", "goes back one", "What a double-click on a clip of the arrangement does"),
            ("Editing", "Double-click track", "goes back one", "What a double-click on the name of a track does"),
            ("Editing", "Note grid", "goes back one", "Grid of the piano roll"),
            ("Editing", "Note length", "goes back one", "Length of a note that is added with a click"),
            ("Editing", "Note velocity", "", "Velocity of new notes"),
            ("Editing", "New sequence", "", "Bars of a new sequence"),
            ("Playing notes", "Computer keys", "=", "@keys.piano"),
            ("Playing notes", "Octave", "", "Octave of the computer keys"),
            ("Playing notes", "Velocity", "", "Velocity of the computer keys"),
            ("Playing notes", "Piano panel", "=", "@keys.panel"),
            ("Playing notes", "Lowest key", "", "Where the keys of the piano panel begin"),
            ("Playing notes", "Octaves shown", "", "How many octaves the piano panel shows"),
        ],
    ),
    (
        Sheet::Library,
        &[
            ("Library", "Search", "=", "Search file and folder names"),
            ("Library", "Show", "goes back one", "Show one kind of file, or favorites only"),
            ("Library", "Page", "goes back one", "Turn to the next page of files"),
            ("Library", "Add folder", "removes the last folder", "Add a folder to the library"),
            ("Selected", "Preview", "=", "Hear up to 30 seconds of the selected file, or stop"),
            ("Selected", "Load", "=", "Open the selected project, or add the file as a track"),
            ("Selected", "Favorite", "=", "Mark the selected file as a favorite"),
            ("Selected", "Close", "=", "@library.close"),
            ("Files", "*", "=", "Select this file"),
            ("More files", "*", "=", "Select this file"),
            ("Rename track", "*", "=", "Type a track name. Enter renames and Esc cancels"),
            ("Rename project", "*", "=", "Type a project name. Enter renames and Esc cancels"),
        ],
    ),
    (
        Sheet::Takes,
        &[
            ("Capture", "Record / stop", "=", "@transport.record"),
            ("Capture", "Headphone thru", "=", "Hear the inputs of armed tracks through their devices. Use headphones"),
            ("Capture", "Offset frames", "", "Move new takes earlier than the devices ask for, 1 ms at a time"),
            ("Capture", "Takes", "=", "Browse recorded takes"),
            ("Punch", "In at cursor", "=", "Keep recorded audio from the playhead on"),
            ("Punch", "Out at cursor", "=", "Keep recorded audio up to the playhead"),
            ("Punch", "Clear range", "=", "Remove both punch points"),
            ("Punch", "Go to in", "=", "Move the playhead to the punch-in point"),
            ("Inputs", "Track mode", "", "New tracks while none is armed: one in stereo, or one for each input"),
            ("Inputs", "Export stems", "=", "Render every track to its own file"),
            ("Inputs", "Meter", "", "Beats in a bar at the start of the song"),
            ("Inputs", "Tempo", "", "Tempo at the start of the song"),
            ("Warp", "Set anchor", "=", "Hold the sound under the playhead, ready to move"),
            ("Warp", "Move anchor", "=", "Stretch so the anchored sound lands at the playhead"),
            ("Warp", "Nudge left", "=", "Pull the anchored sound 10 ms earlier"),
            ("Warp", "Nudge right", "=", "Push the anchored sound 10 ms later"),
            ("Track", "More settings", "=", "@record.page"),
            ("Track", "Armed", "=", "@record.arm"),
            ("Track", "Records", "goes back one", "Input, track, bus or port that this track records"),
            ("Track", "Channel", "goes back one", "MIDI channel that this track records"),
            ("Track", "Heard", "goes back one", "Hear the input always, never, or while it is not in the way"),
        ],
    ),
    (
        Sheet::Recording,
        &[
            ("Takes", "Back to takes", "=", "Return to the Takes page"),
            ("Takes", "File format", "=", "Keep new takes as 24-bit or as 32-bit float"),
            ("Takes", "Offset samples", "", "Move new takes earlier than the devices ask for, by single samples"),
            ("Takes", "Recover", "=", "@record.recover"),
            ("Before", "Pre-roll", "", "Bars that are played before the recording begins"),
            ("Before", "Count-in", "", "Bars that are counted before playback begins"),
            ("Before", "Punch marked time", "=", "@record.punch"),
            ("Before", "Clear punch", "=", "@record.punch-clear"),
            ("Notes", "Played notes", "=", "Add new notes to those of the clip, or let them take their place"),
            ("Notes", "Loop rounds", "=", "Keep every round of a loop as a take, or all of them as one"),
            ("Notes", "Quantize", "goes back one", "Move recorded notes to a grid. One undo brings back how they were played"),
            ("Notes", "Last phrase", "=", "@record.phrase"),
            ("Comp", "Take lanes", "=", "@arrange.takes"),
            ("Comp", "Crossfade", "", "Length of the joins between the takes of a comp"),
            ("Comp", "Hear take", "=", "@takes.alone"),
            ("Comp", "Flatten", "=", "@takes.flatten"),
            ("Split takes", "At playhead", "=", "@takes.split"),
            ("Split takes", "At bars", "=", "@takes.split-bars"),
            ("Split takes", "At onsets", "=", "@takes.split-onsets"),
            ("Split takes", "Join regions", "=", "@takes.join"),
            ("Master", "Record master", "=", "@master.record"),
            ("Master", "Folder and format", "=", "@bounce.page"),
        ],
    ),
    (
        Sheet::Clip,
        &[
            ("Edit", "Split all", "=", "Cut every clip under the playhead"),
            ("Edit", "Duplicate", "=", "@edit.duplicate"),
            ("Edit", "Slip source", "slips it back", "Slide the audio 10 ms inside its clip"),
            ("Edit", "Silence", "=", "Mute this clip and keep it in place"),
            ("Blend", "Fade in", "makes it shorter", "Fade the clip in over 50 ms, then 10 ms more each time"),
            ("Blend", "Fade out", "makes it shorter", "Fade the clip out over 50 ms, then 10 ms more each time"),
            ("Blend", "Crossfade", "=", "Blend this clip with the ones it overlaps"),
            ("Blend", "Clear fades", "=", "Remove both fades"),
            ("Takes", "Comp group", "", "Tracks with the same number are takes of one part"),
            ("Takes", "Comp region", "=", "Silence other takes in the group during this clip"),
            ("Takes", "Stretch", "opens stretch markers and pitch", "Make the clip 10 percent longer"),
            ("Takes", "Fit to bar", "=", "Stretch the clip to exactly one bar"),
            ("Track", "Move earlier", "=", "Move every clip on the track one beat earlier"),
            ("Track", "Move later", "=", "Move every clip on the track one beat later"),
            ("Track", "Remove track", "=", "Delete the selected track. Undo brings it back"),
            ("Track", "Print stems", "=", "Render every track to its own file"),
            ("Shape", "Fade in curve", "goes back one", "How the fade in rises"),
            ("Shape", "Fade out curve", "goes back one", "How the fade out falls"),
            ("Shape", "Gain", "", "Level of this clip before the track's effects"),
            ("Shape", "Pan", "", "Place of this clip between left and right"),
            ("Print", "Normalize", "aims for -14 LUFS", "Set the clip gain for a 0 dB peak"),
            ("Print", "Reverse", "=", "Play the clip backwards. The recording is kept"),
            ("Print", "Select next clip", "=", "Select the following clip too, for consolidating"),
            ("Print", "Consolidate", "=", "Print the region, the selected clips or this clip into one"),
            ("Bounce", "More settings", "=", "@bounce.page"),
            ("Bounce", "To new track", "=", "@bounce.new-track"),
            ("Bounce", "In place", "=", "@bounce.in-place"),
            ("Bounce", "Join selected", "=", "@bounce.join"),
        ],
    ),
    (
        Sheet::Bounce,
        &[
            ("Bounce", "To new track", "=", "@bounce.new-track"),
            ("Bounce", "In place", "=", "@bounce.in-place"),
            ("Bounce", "To files", "=", "@bounce.files"),
            ("Bounce", "Cancel", "=", "@bounce.cancel"),
            ("Sound", "Source", "goes back one", "What is bounced: the last selection, or always clips, marked time, tracks or slots"),
            ("Sound", "Tap point", "goes back one", "Take the sound ahead of the devices, ahead of the fader, or after volume and pan"),
            ("Sound", "Tail", "", "What rings on after the end: until it is silent, nothing, or some bars"),
            ("Sound", "Folder sends", "=", "Take folders and buses together with the returns that they send to"),
            ("Clips", "Back to clip", "=", "Return to the Clip page"),
            ("Clips", "Original", "=", "Mute what was bounced to a new track, or let it play on"),
            ("Clips", "Join selected", "=", "@bounce.join"),
            ("Files", "Format", "goes back one", "File format of bounces, recordings of the master and exports"),
            ("Files", "Sample rate", "", "Sample rate of the files"),
            ("Files", "Bit depth", "", "Bits per sample. 32-bit float never clips"),
            ("Files", "Quality", "", "Bit rate of a compressed file"),
            ("Files", "Folder", "=", "Type the folder for bounced files and recordings of the master"),
            ("Master", "Record master", "=", "@master.record"),
            ("Master", "Add recording", "=", "@master.add"),
        ],
    ),
    (
        Sheet::Stretch,
        &[
            ("Markers", "Back to clip", "=", "Return to the clip controls"),
            ("Markers", "Reset stretch", "=", "Play the clip at its original speed and pitch"),
            ("Markers", "Add marker", "=", "Pin the sound under the playhead to its time"),
            ("Markers", "Remove marker", "removes all of them", "Delete the selected marker"),
            ("Move", "Marker", "goes back one", "Select the next marker"),
            ("Move", "To cursor", "=", "Move the selected marker to the playhead"),
            ("Move", "To nearest beat", "=", "Move the selected marker to the closest beat"),
            ("Move", "Nudge", "moves it earlier", "Move the selected marker 5 ms later"),
            ("Pitch", "Semitones", "", "Change pitch by a semitone and keep the length"),
            ("Pitch", "Cents", "", "Change pitch by a hundredth of a semitone"),
            ("Pitch", "Length", "", "Make the clip one beat longer and keep the pitch"),
            ("Pitch", "Speed", "", "Play the clip faster and keep the pitch"),
            ("Tempo", "Source BPM", "", "Tempo of the recording"),
            ("Tempo", "Beats", "", "Number of beats in the recording"),
            ("Tempo", "Half / double", "halves them", "Double the number of beats"),
            ("Tempo", "Fit to tempo", "=", "Stretch to the song tempo and follow later changes"),
            ("Sound", "Mode", "goes back one", "How the audio is stretched: by parts, slices, grains or speed"),
            ("Sound", "Formants", "=", "Keep the character of a voice when its pitch changes"),
            ("Sound", "Fill gaps", "goes back one", "What plays in the gaps after slices that moved apart"),
            ("Sound", "Slice fade", "", "Fade at the end of every slice"),
            ("Sound", "Sensitivity", "", "Listen for weaker attacks too"),
            ("Onsets", "Follow tempo", "=", "Find the tempo of the recording and fit it to the project's"),
            ("Onsets", "Quantize", "changes the strength", "Move attacks towards the grid"),
            ("Onsets", "Slice to clips", "cuts on the grid", "Cut the clip into clips at its attacks"),
            ("Onsets", "Slice to kit", "cuts on the grid", "Make a drum machine track with a pad for each attack"),
        ],
    ),
    (
        Sheet::Midi,
        &[
            ("Sequence", "New sequence", "opens note detail", "Add a track with an empty sequence"),
            ("Instrument", "New sequence", "=", "@midi.sequence.new-sequence"),
            ("Sequence", "Bars", "", "Length of the sequence. Every repeat follows"),
            ("Sequence", "View bar", "", "Show the next bar of the sequence"),
            ("Sequence", "Octaves", "", "Show higher keys"),
            ("Notes", "Quantize", "changes the grid", "Move every note to the grid"),
            ("Notes", "Swing", "", "Delay every second sixteenth note"),
            ("Notes", "Velocity", "", "Velocity of new notes and of the last one added"),
            ("Notes", "Note length", "", "Length of new notes and of the last one added"),
            ("Instrument", "Instrument", "goes back one", "Play this track's notes with the next instrument"),
            ("Instrument", "Edit sound", "=", "@go.instrument"),
            ("Instrument", "Preset", "goes back one", "Load the next factory sound of this instrument"),
            ("Instrument", "Listen", "=", "Play a note with this instrument"),
            ("Instrument", "Voice", "goes back one", "Waveform of the built-in synth"),
            ("Instrument", "Root key", "", "Key that plays the sample at its own pitch"),
            ("Instrument", "Attack", "", "Time a note takes to reach full level"),
            ("Instrument", "Release", "", "Time a note takes to fade after it ends"),
            ("MIDI", "MIDI input", "disconnects", "Connect the next MIDI port"),
            ("MIDI", "Record / cue", "toggles a monitor tone", "Record notes from the MIDI input"),
            ("MIDI", "CC learn", "changes the target", "Turn a knob to control the target shown"),
            ("MIDI", "Export MIDI", "writes note curves too, as MPE", "Write this sequence as a standard MIDI file"),
            ("Playing", "Note effects", "=", "@go.note-effects"),
            ("Playing", "Operators", "=", "Chance, repeats and conditions of selected notes"),
            ("Playing", "Groove", "=", "Shuffle, accents and fills for the project"),
            ("Playing", "Effect library", "=", "Load, copy and store chains of note effects"),
        ],
    ),
    (
        Sheet::Ports,
        &[
            ("MIDI ports", "Show", "goes back one", "Ports, mappings, remote controls, or this track's connections"),
            ("MIDI ports", "Port", "goes back one", "Choose the port that the settings on this page are for"),
            ("MIDI ports", "State", "=", "Whether the port is here, and look for new ones"),
            ("MIDI ports", "All notes off", "=", "@midi.panic"),
            ("Use it for", "Notes", "=", "Play and record notes from this port"),
            ("Use it for", "Control surface", "=", "Let its knobs, faders and buttons move the project"),
            ("Use it for", "Clock input", "=", "Follow the tempo, start and stop of a device there"),
            ("Use it for", "Clock output", "=", "Send tempo, start and stop to a device there"),
            ("Use it for", "Instrument out", "=", "Let tracks send their notes to an instrument there"),
            ("Channels", "Zones", "goes back one", "Read single notes as MPE sends them, or one note on each channel"),
            ("Channels", "Member channels", "", "Channels of the zone that carry notes. The other zone makes room"),
            ("Channels", "Note bend", "", "Semitones that a full bend moves one note"),
            ("Channels", "Master bend", "", "Semitones that a full bend moves the whole zone"),
            ("Device", "Profile", "goes back one", "What the controls of this device do, from a built-in or your own file"),
            ("Device", "Reload profiles", "=", "Read the files in the controllers folder of your settings again"),
            ("Device", "Late by", "", "How late an instrument there sounds. Its notes are sent so much earlier"),
            ("Device", "Forget port", "=", "Stop using this port and drop its settings"),
            ("MIDI files", "Read as MPE", "goes back one", "Give imported notes curves of their own where a file has channels for that"),
        ],
    ),
    (
        Sheet::Mappings,
        &[
            ("Mappings", "Show", "goes back one", "Ports, mappings, remote controls, or this track's connections"),
            ("Mappings", "Mapping", "goes back one", "Choose the mapping that the settings on this page are for"),
            ("Mappings", "Kept in", "goes back one", "Move it to the project, to every project, or to the port's profile"),
            ("Mappings", "Delete", "=", "Remove this mapping"),
            ("Control", "Message", "=", "Learn another control for the same parameter"),
            ("Control", "Port", "goes back one", "The port it has to come from, or any"),
            ("Control", "Channel", "goes back one", "The channel it has to come on, or any"),
            ("Control", "Kind", "goes back one", "Positions, one of three kinds of steps, or a button"),
            ("Moves", "Parameter", "=", "Say what this control moves"),
            ("Moves", "On", "=", "Move the parameter on the selected track, or always on this one"),
            ("Moves", "Lowest", "", "What the low end of the control stands for"),
            ("Moves", "Highest", "", "What the high end of the control stands for"),
            ("Moves", "Invert", "=", "Turn the control around"),
            ("Moves", "Takeover", "goes back one", "Jump to the control, wait until it passes, or scale both to meet"),
            ("New mapping", "Target", "goes back one", "What the next control that is learned will do"),
            ("New mapping", "Learn", "=", "Move a control to bind it to the target. Again to cancel"),
            ("New mapping", "Keep in", "goes back one", "Where new mappings are kept"),
            ("All mappings", "*", "=", "Choose this mapping"),
        ],
    ),
    (
        Sheet::Remotes,
        &[
            ("Remote controls", "Show", "goes back one", "Ports, mappings, remote controls, or this track's connections"),
            ("Remote controls", "Device", "goes back one", "Put the eight knobs on the next device of this track"),
            ("Remote controls", "Knobs", "goes back one", "Show the next page of this device"),
            ("Remote controls", "Learn knob", "=", "Move a control to bind it to this knob, whatever the device"),
            ("Knobs 1-4", "*", "", "The parameter on this knob"),
            ("Knobs 5-8", "*", "", "The parameter on this knob"),
            ("Edit knob", "Knob", "goes back one", "Choose the knob to edit"),
            ("Edit knob", "Parameter", "goes back one", "Put the next parameter of the device on this knob"),
            ("Edit knob", "Name", "=", "Give this knob a name of its own"),
            ("Edit knob", "Clear knob", "=", "Leave this knob without a parameter"),
            ("Pages", "Add page", "=", "Add an empty page after this one"),
            ("Pages", "Remove page", "=", "Remove this page"),
            ("Pages", "Page name", "=", "Rename this page"),
            ("Pages", "Reset pages", "=", "Go back to the pages that are made for the device"),
        ],
    ),
    (
        Sheet::TrackMidi,
        &[
            ("Track MIDI", "Show", "goes back one", "Ports, mappings, remote controls, or this track's connections"),
            ("Track MIDI", "Notes from", "goes back one", "Listen to every input, to one, or to none"),
            ("Track MIDI", "From channel", "goes back one", "Listen to every channel or to one"),
            ("Track MIDI", "All notes off", "=", "@midi.panic"),
            ("Send notes to", "Port", "goes back one", "Play this track's notes on an instrument outside of the computer"),
            ("Send notes to", "Channel", "goes back one", "Channel of the instrument. From 9 on, MPE uses the upper zone"),
            ("Send notes to", "Expression", "goes back one", "All notes on one channel, or MPE with so many"),
            ("Send notes to", "Bend range", "", "Semitones the instrument bends for a full wheel"),
            ("Its sound", "Program", "goes back one", "Program to choose on the instrument"),
            ("Its sound", "Bank", "", "Bank to choose before the program"),
            ("Its sound", "Controller", "goes back one", "Choose one of the controllers added below"),
            ("Its sound", "Its value", "", "Value of this controller. It can be automated and learned"),
            ("Its sound", "Add or remove", "removes the one shown", "Add a controller to send to the instrument"),
            ("Audio return", "Input", "goes back one", "The audio input that the instrument comes back on"),
            ("Audio return", "Listen", "=", "Hear that input beside the mix. Use headphones"),
            ("Audio return", "Record return", "=", "Play the song and record the instrument to a new track"),
            ("Audio return", "Late by", "", "How late the instrument sounds. Its notes are sent so much earlier"),
        ],
    ),
    (
        Sheet::Detail,
        &[
            ("Detail", "Back", "=", "Return to the MIDI controls"),
            ("Detail", "Event", "goes back one", "Select the next note"),
            ("Detail", "Key", "", "Pitch of this note"),
            ("Detail", "Velocity", "", "How hard this note is played"),
            ("Timing", "Start • tick", "", "Start of this note. A beat has 480 ticks"),
            ("Timing", "Length • tick", "", "Length of this note, one tick at a time"),
            ("Timing", "Length • step", "", "Length of this note, one sixteenth at a time"),
            ("Timing", "Offset offbeats", "", "Move every second sixteenth 5 ticks later"),
            ("Expression", "Pan", "", "Place this note to the left or right"),
            ("Expression", "Tune • cents", "", "Detune this note"),
            ("Expression", "Slide • cents", "", "Pitch this note glides to by its end"),
            ("Expression", "End gain • %", "", "Level this note reaches by its end"),
            ("Synth", "Second sine", "", "Mix in a second sine oscillator"),
            ("Synth", "Interval", "", "Semitones between the two oscillators"),
            ("Synth", "Phase mod", "", "How much the second oscillator bends the first"),
            ("Synth", "Reset note", "=", "Remove pan, tuning, slide and end gain"),
            ("Touch", "Timbre", "", "Make this note darker or brighter"),
            ("Touch", "End pressure", "", "How hard the key is pressed by the end of this note"),
            ("Touch", "Edit sound", "=", "@go.instrument"),
            ("Touch", "Reset note", "=", "Remove everything set on this page from the note"),
        ],
    ),
    (
        Sheet::NoteFx,
        &[
            ("Note effects", "Page", "goes back one", "Effects, arp pattern, operators, groove, library"),
            ("Note effects", "Device", "goes back one", "Select the next note effect in the chain"),
            ("Note effects", "Type", "goes back one", "Change what this effect does"),
            ("Note effects", "Power", "=", "Turn this effect on or off"),
            ("Chain", "Add or remove", "removes it", "Add a note effect after this one"),
            ("Chain", "Move", "moves it earlier", "Move this effect later in the chain"),
            ("Chain", "Settings", "goes back one", "Show the next settings of this effect"),
            ("Chain", "Reset device", "=", "Put this effect back to its defaults"),
            ("Settings", "*", "", "Setting of the selected note effect"),
            ("More settings", "*", "", "Setting of the selected note effect"),
            ("Note effects", "Show", "goes back one", "Edit velocity, gate or pitch of the steps"),
            ("Note effects", "Steps", "", "Number of steps in the arpeggiator pattern"),
            ("Note effects", "Reset steps", "=", "Make every step plain again"),
            ("Steps 1-4", "*", "", "Value of this arpeggiator step"),
            ("Steps 5-8", "*", "", "Value of this arpeggiator step"),
            ("Steps 9-12", "*", "", "Value of this arpeggiator step"),
            ("Steps 13-16", "*", "", "Value of this arpeggiator step"),
            ("Note effects", "Selected", "goes back one", "Select the next note"),
            ("Note effects", "Mute", "=", "Keep the selected notes from playing"),
            ("Note effects", "Clear all", "=", "Make the selected notes plain again"),
            ("Play when", "Chance", "", "How often the selected notes play"),
            ("Play when", "Condition", "goes back one", "Play on a first pass, a fill and so on"),
            ("Play when", "Loop length", "", "Passes in the recurrence set on the right"),
            ("Play when", "New track seed", "goes back one", "Make other random choices on this track"),
            ("Repeats", "Count", "", "Times each selected note repeats inside its length"),
            ("Repeats", "Speed up", "", "Bunch the repeats toward the end"),
            ("Repeats", "Louder", "", "Raise the level over the repeats"),
            ("Repeats", "Notes view", "=", "@go.notes"),
            ("In loops 1-4", "*", "=", "Play or rest in this pass"),
            ("In loops 5-8", "*", "=", "Play or rest in this pass"),
            ("Note effects", "Groove", "=", "Turn the project groove on or off"),
            ("Note effects", "This track", "=", "Let this track follow the groove"),
            ("Note effects", "This clip", "=", "Let this clip follow the groove"),
            ("Shuffle", "Amount", "", "How late every second step lands"),
            ("Shuffle", "Step", "goes back one", "Size of the steps that shuffle"),
            ("Shuffle", "Triplet feel", "=", "Turn on an even triplet shuffle"),
            ("Shuffle", "Reset groove", "=", "Put the groove back to its defaults"),
            ("Accent", "Amount", "", "How much louder accented steps are"),
            ("Accent", "Every", "goes back one", "Distance between accents"),
            ("Accent", "Phase", "", "Shift the accents along the bar"),
            ("Accent", "Fills", "goes back one", "When notes marked On fill play"),
            ("Random choices", "Project seed", "", "Make other random choices everywhere"),
            ("Random choices", "New track seed", "goes back one", "Make other random choices on this track"),
            ("Note effects", "Copy effects", "=", "Copy this chain for another track"),
            ("Note effects", "Paste effects", "=", "Replace this chain with the copied one"),
            ("Note effects", "Clear effects", "=", "Remove every note effect from this track"),
            ("Factory chains", "*", "=", "Load this chain of note effects"),
            ("More factory chains", "*", "=", "Load this chain of note effects"),
            ("Your chains", "Slot", "", "Choose a slot to save or load"),
            ("Your chains", "Save", "=", "Store this chain in an empty slot"),
            ("Your chains", "Load", "=", "Replace this chain with the stored one"),
            ("Your chains", "Next empty slot", "=", "Go to the next free slot"),
        ],
    ),
    (
        Sheet::Instrument,
        &[
            ("Instrument", "Page", "goes back one", "Next page of this instrument"),
            ("Instrument", "Kind", "goes back one", "Play this track's notes with the next instrument"),
            ("Instrument", "Preset", "goes back one", "Load the next factory sound"),
            ("Instrument", "Listen", "=", "Play a note with this sound"),
            ("Instrument", "First key", "", "Key that plays pad 1. The others follow"),
            ("Instrument", "Soft clip", "=", "Round off the loudest peaks of the kit"),
            ("Instrument", "Output", "", "Level of the whole kit"),
            ("Instrument", "Add sample", "=", "Choose a file for a new zone. Files can be dropped here too"),
            ("Instrument", "Add folder", "=", "Choose a file and add every sample next to it"),
            ("Instrument", "Map by names", "=", "Lay the zones out over the keys that their names say"),
            ("Instrument", "Remove zone", "=", "Take the selected zone away"),
            ("Instrument", "Reset", "=", "Put every setting back to its default. Samples stay"),
            ("Pad", "Bank", "goes back one", "Go to the next sixteen pads"),
            ("Pad", "Pad", "goes back one", "Select the next pad and hear it"),
            ("Pad", "Sound", "goes back one", "What this pad plays, a drum voice or a sample"),
            ("Pad", "Choke group", "", "Pads with the same number cut each other off"),
            ("Pad", "Load sample", "removes the sample", "Choose a file for this pad. Files can be dropped on pads too"),
            ("Pad", "Listen", "=", "Play this pad"),
            ("Sound", "Tune", "", "Pitch of this pad"),
            ("Sound", "Decay", "", "How long this pad sounds"),
            ("Level", "Gain", "", "Level of this pad"),
            ("Level", "Pan", "", "Place this pad to the left or right"),
            ("Level", "Velocity", "", "How much softer hits are quieter"),
            ("Level", "Sample start", "", "Skip the beginning of the sample"),
            ("Level", "Classic key", "", "Drum of the older kit that this pad plays"),
            ("Level", "Clear pad", "=", "Take the sound off this pad"),
            ("Keys", "Zone", "goes back one", "Select the next zone and hear it"),
            ("Keys", "Lowest key", "", "First key that plays this zone"),
            ("Keys", "Highest key", "", "Last key that plays this zone"),
            ("Keys", "Root key", "", "Key that plays the sample at its own pitch"),
            ("Keys", "Fine tune", "", "Detune this zone"),
            ("Keys", "Takes turns", "", "Zones with numbers sound one after the other"),
            ("Range", "Softest", "", "Softest velocity that plays this zone"),
            ("Range", "Loudest", "", "Loudest velocity that plays this zone"),
            ("Range", "Gain", "", "Level of this zone"),
            ("Range", "Pan", "", "Place this zone to the left or right"),
            ("Range", "Start", "", "Where the sample starts to play"),
            ("Range", "End", "", "Where the sample ends"),
            ("Loop", "Loop", "=", "Repeat part of the sample while the key is down"),
            ("Loop", "Loop start", "", "Where the repeated part begins"),
            ("Loop", "Loop end", "", "Where the repeated part ends"),
            ("Loop", "Crossfade", "", "Blend the end of the loop into its beginning"),
            ("Loop", "Plays", "=", "Play to the end of the sample, or while the key is held"),
            ("Loop", "Listen", "=", "Play this zone"),
            ("Factory sounds", "*", "=", "Load this sound. Samples stay"),
            ("More sounds", "*", "=", "Load this sound. Samples stay"),
            ("Your sounds", "Slot", "goes back one", "Choose a slot to save or load"),
            ("Your sounds", "Save", "=", "Store this sound with its samples in an empty slot"),
            ("Your sounds", "Load", "=", "Replace this sound with the stored one"),
            ("Your sounds", "Next empty slot", "=", "Go to the next free slot"),
        ],
    ),
    (
        Sheet::Launch,
        &[
            ("Slot", "Scene", "goes back one", "Choose the scene to work on"),
            ("Slot", "Pin clip", "=", "Put the selected clip in this slot"),
            ("Slot", "Clear slot", "=", "Empty this slot"),
            ("Slot", "Length", "", "Length of the clip in this slot"),
            ("Perform", "Launch clip", "=", "@launcher.launch"),
            ("Perform", "Return track", "=", "@launcher.return"),
            ("Perform", "Launch scene", "=", "@launcher.scene"),
            ("Perform", "Return all", "=", "@launcher.return-all"),
            ("Playback", "Grid", "", "Where launches wait for, unless a clip says otherwise"),
            ("Playback", "Print on stop", "=", "Write the performance to the arrangement on stop"),
            ("Playback", "MIDI pads", "sends clock and feedback", "Launch from MIDI keys 36 to 51"),
            ("Playback", "Clock in", "=", "Follow the clock and transport of the MIDI input"),
            ("Playback", "Follow", "goes back one", "What this track does when a clip ends"),
            ("Scenes", "*", "=", "Launch this scene"),
            ("Bounce", "Slot in place", "=", "Turn the clip in this slot into audio with the same loop"),
            ("Bounce", "Slot to track", "=", "Print the clip in this slot to a slot of a new audio track"),
        ],
    ),
    (
        Sheet::Mix,
        &[
            ("Mix", "Page", "opens buses and sends", "Switch between routing and inserts"),
            ("Mix", "Group", "", "Group fader and key for this track"),
            ("Mix", "Route", "goes back one", "Send to the master or group, or duck under the group"),
            ("Mix", "Group gain", "", "Level of the whole group"),
            ("Channel", "Room send", "", "How much of the track goes to the room reverb"),
            ("Channel", "Tremolo", "", "Depth of a level wobble"),
            ("Channel", "Auto pan", "", "Depth of movement from side to side"),
            ("Channel", "Period", "", "Length of one tremolo and auto pan cycle"),
            ("Automation", "Target", "=", "Switch between the gain and pan curves"),
            ("Automation", "At cursor", "", "Add a point at the playhead, then raise it"),
            ("Automation", "Curve", "=", "Switch between linear and held points"),
            ("Automation", "Points", "=", "Go to the point closest to the playhead"),
            ("Edit", "Previous", "=", "Go to the previous automation point"),
            ("Edit", "Next", "=", "Go to the next automation point"),
            ("Edit", "Remove point", "=", "Delete the point at the playhead"),
            ("Edit", "Clear lane", "=", "Delete every point on this curve"),
            ("Mix", "Find plugins", "=", "List CLAP and VST3 files on this computer"),
            ("Mix", "File", "goes back one", "Choose a plug-in file and show its path"),
            ("Mix", "Trust & run", "tries the next class in the file", "Run this file. Click again to confirm. Trusted files only"),
            ("Plugin", "Bypass", "=", "Turn the plug-in on or off"),
            ("Plugin", "Remove", "=", "Take the plug-in off this track"),
            ("Plugin", "Parameter", "goes back one", "Choose a plug-in parameter"),
            ("Plugin", "Value", "", "Value of the chosen parameter"),
            ("Chain", "Device", "goes back one", "Select the next device in the chain"),
            ("Chain", "Bypass", "=", "Turn the selected device on or off"),
            ("Chain", "Move", "moves it earlier", "Move the selected device later in the chain"),
            ("Chain", "Remove", "=", "Delete the selected device"),
            ("Add", "Filter", "=", "Add a filter to the end of the chain"),
            ("Add", "Drive", "=", "Add a drive to the end of the chain"),
            ("Add", "Delay", "=", "Add a delay to the end of the chain"),
            ("Add", "Editor / path", "shows the file path", "Open the plug-in's own window"),
        ],
    ),
    (
        Sheet::Hosted,
        &[
            ("Plug-in", "Page", "goes back one", "The plug-in itself, its parameters, or what it is connected to"),
            ("Plug-in", "Device", "goes back one", "Choose a plug-in of this channel"),
            ("Plug-in", "Power", "=", "Turn this plug-in on or off"),
            ("Plug-in", "Own window", "=", "Open or close the plug-in's own window"),
            ("Plug-in", "Add plug-in", "=", "Choose a plug-in file for this channel"),
            ("Plug-in", "Bank", "goes back one", "Show the next eight parameters"),
            ("Plug-in", "Last touched", "=", "Go to the knob last turned in a plug-in's own window"),
            ("State", "Health", "=", "Whether the plug-in runs, or why it stopped"),
            ("State", "Reload", "=", "Start the plug-in again with the settings of the project"),
            ("State", "Processor", "=", "Share of one processor core that this plug-in needs"),
            ("State", "Latency", "=", "Delay of this plug-in, which the mix makes up for"),
            ("Presets", "Preset", "goes back one", "Load the next preset that the plug-in offers"),
            ("Presets", "Load preset", "=", "Choose a preset file"),
            ("Presets", "Save preset", "=", "Save the settings as a preset file in Music/TrackCraft/Presets"),
            ("Presets", "Remove", "=", "Take this plug-in off the channel"),
            ("Setup", "Add plug-in", "=", "Choose another plug-in file for this channel, behind this one"),
            ("Setup", "Move", "moves it earlier", "Move this plug-in later in its chain"),
            ("Setup", "Window scale", "goes back one", "Size of the contents of the plug-in's own window"),
            ("Setup", "Longest tail", "", "How long this plug-in may ring on behind the end of the song"),
            ("Parameters", "*", "", "Setting of this plug-in"),
            ("More parameters", "*", "", "Setting of this plug-in"),
            ("Side-chain", "Listens to", "goes back one", "Track or bus that the plug-in's side-chain input hears"),
            ("Side-chain", "Taken", "=", "Hear that channel before or after its fader"),
            ("Side-chain", "Further outputs", "=", "Outputs of this instrument besides the main one"),
            ("Side-chain", "Make tracks", "=", "Add a track for every further output that has none"),
            ("Notes", "Takes notes", "=", "Whether notes reach this plug-in"),
            ("Notes", "Sends notes", "=", "Whether this plug-in makes notes"),
            ("Notes", "Record notes", "=", "Note down what the plug-ins of this track play, on a new track"),
            ("Notes", "Note effects", "=", "Plug-ins that change the notes ahead of the instrument"),
            ("Controllers", "Controller", "goes back one", "Choose a MIDI controller"),
            ("Controllers", "Send it", "=", "Send this controller to the instrument, with a curve if you draw one"),
            ("Controllers", "Curve", "=", "Show the curve of this controller"),
            ("Controllers", "All sent", "=", "List the controllers that this instrument is sent"),
            ("Controllers", "Resting value", "", "Value of this controller where it has no curve"),
        ],
    ),
    (
        Sheet::Buses,
        &[
            ("Routing", "Page", "goes back one", "Track, bus, dynamics, effects or meters"),
            ("Routing", "Bus", "goes back one", "Select the next bus"),
            ("Routing", "Bus level", "=", "Show the meters of every bus"),
            ("Routing", "Add or remove", "removes this bus", "Add a bus"),
            ("Track output", "Output", "goes back one", "Where this track sends its sound"),
            ("Track output", "New group", "=", "Add a bus and route this track to it"),
            ("Track output", "New return", "=", "Add a bus and send this track to it"),
            ("Track output", "Reset routing", "=", "Put the routing of this track back to plain"),
            ("Track send", "Send to", "goes back one", "Bus this send feeds"),
            ("Track send", "Level", "", "Level sent to the bus. The first click adds it"),
            ("Track send", "Tap", "=", "Send before or after the fader"),
            ("Track send", "Remove send", "=", "Delete this send"),
            ("Track", "Track", "goes back one", "Select the next track"),
            ("Track", "Volume", "", "Fader of this track"),
            ("Track", "Mute", "=", "@track.mute"),
            ("Track", "Solo", "=", "@track.solo"),
            ("Bus", "Output", "goes back one", "Where this bus sends its sound"),
            ("Bus", "Gain", "", "Level of this bus"),
            ("Bus", "Pan", "", "Place this bus to the left or right"),
            ("Bus", "Name", "goes back one", "Choose the next name for this bus"),
            ("Bus send", "Send to", "goes back one", "Bus this send feeds"),
            ("Bus send", "Level", "", "Level sent to the other bus. The first click adds it"),
            ("Bus send", "Tap", "=", "Send before or after the bus fader"),
            ("Bus send", "Remove send", "=", "Delete this send"),
            ("Bus state", "Mute", "=", "Silence this bus"),
            ("Bus state", "Solo", "=", "Hear only this bus and other solos"),
            ("Bus state", "Move", "moves it earlier", "Move this bus later in the list"),
            ("Bus state", "Reset mix", "=", "Set gain, pan, mute and solo back"),
            ("Sidechain", "Apply to", "=", "Switch between the track and the bus"),
            ("Sidechain", "Key", "goes back one", "Track or bus that drives the dynamics"),
            ("Sidechain", "Key tap", "=", "Listen to the key before or after its fader"),
            ("Sidechain", "Mode", "=", "Switch between compressor and gate"),
            ("Response", "Threshold", "", "Level at which the dynamics start to work"),
            ("Response", "Ratio", "", "How strongly the level is held back"),
            ("Response", "Range", "", "Largest change the dynamics may make"),
            ("Response", "Reset response", "=", "Put threshold, ratio, range and timing back"),
            ("Timing", "Attack", "", "Time the dynamics take to react"),
            ("Timing", "Release", "", "Time the dynamics take to let go"),
            ("Timing", "Reduction", "=", "Change being made now. Shown while playing"),
            ("Timing", "Remove key", "=", "Stop listening to another track or bus"),
            ("Bus effects", "Effects", "=", "Turn the effects of this bus on or off"),
            ("Bus effects", "Module", "goes back one", "Select the next effect module"),
            ("Bus effects", "Type", "goes back one", "Change what this module does"),
            ("Bus effects", "Add or remove module", "removes it", "Add a module after this one"),
            ("Module", "Parameter", "goes back one", "Choose a setting of this module"),
            ("Module", "Coarse", "", "Change the setting in large steps"),
            ("Module", "Fine", "", "Change the setting in small steps"),
            ("Module", "Reset value", "=", "Put this setting back to its default"),
            ("Chain", "Power", "=", "Turn this module on or off"),
            ("Chain", "Move module", "moves it earlier", "Move this module later in the chain"),
            ("Chain", "Factory sound", "goes back one", "Load the next ready-made chain"),
            ("Chain", "Copy track sound", "=", "Use the sound design of the selected track"),
            ("Levels", "*", "=", "Open this bus"),
            ("More levels", "*", "=", "Open this bus"),
            ("Other levels", "*", "=", "Open this bus"),
        ],
    ),
    (
        Sheet::Sound,
        &[
            ("Sound", "Page", "goes back one", "Modules, modulation, sources, library or device"),
            ("Sound", "Track sound", "=", "Turn the sound design of this track on or off"),
            ("Sound", "Bus sound", "=", "Turn the effects of this bus on or off"),
            ("Sound", "Sound of", "goes back one", "Show the sound of the track, or of the next bus"),
            ("Sound", "Module", "goes back one", "Select the next module"),
            ("Sound", "Parameter", "goes back one", "Select the next setting of this module"),
            ("Module", "Power", "=", "Turn this module on or off"),
            ("Module", "Type", "goes back one", "Change what this module does"),
            ("Module", "Move", "moves it earlier", "Move this module later in the chain"),
            ("Module", "Add or remove", "removes it", "Add a module after this one"),
            ("Device", "Power", "=", "Turn this device on or off"),
            ("Device", "Family", "goes back one", "Choose another kind of device: tone, dynamics, space and so on"),
            ("Device", "Type", "goes back one", "Choose the next device of this family"),
            ("Device", "Preset", "goes back one", "Load the next factory setting of this device"),
            ("Chain", "Add or remove", "removes it", "Add a device after this one"),
            ("Chain", "Move", "moves it earlier", "Move this device later in the chain"),
            ("Chain", "Edit chain", "goes back one", "Choose the part of this split to work on"),
            ("Chain", "Add inside", "=", "Add a device to the chosen part of this split"),
            ("Slots", "Slot", "goes back one", "Choose a slot to save or load one device"),
            ("Slots", "Save device", "=", "Store this device in an empty slot"),
            ("Slots", "Load device", "=", "Replace this device with the stored one"),
            ("Slots", "Impulse file", "takes the file away", "Choose the recording of a space for the convolver"),
            ("Slots", "Split routing", "goes back one", "Parallel, mid/side, stereo or frequency bands"),
            ("Graph", "Point", "puts it back", "@device.up"),
            ("Graph", "Open device", "=", "@go.device"),
            ("Graph", "Device power", "opens its page", "@sound.device.power"),
            ("Graph", "Later devices", "goes the other way", "@device.row-next"),
            ("Graph", "Earlier devices", "goes the other way", "@device.row-previous"),
            ("Value", "Coarse", "", "Change the setting in large steps"),
            ("Value", "Fine", "", "Change the setting in small steps"),
            ("Value", "Reset", "=", "Put this setting back to its default"),
            ("Value", "Modulate", "removes its modulation", "Let an LFO or other source move this setting"),
            ("Split", "Routing", "goes back one", "Parallel, mid/side, stereo or frequency bands"),
            ("Split", "Chains", "removes the last one", "Add a parallel chain"),
            ("Split", "Edit chain", "goes back one", "Choose the chain to work on"),
            ("Split", "Add inside", "=", "Add a module to the chosen chain"),
            ("Route", "Route", "goes back one", "Select the next modulation route"),
            ("Route", "Source", "goes back one", "What moves the setting"),
            ("Route", "To module", "goes back one", "Module this route changes"),
            ("Route", "To parameter", "goes back one", "Setting this route changes"),
            ("Amount", "Depth", "", "How far the source moves the setting"),
            ("Amount", "Fine depth", "", "The same in steps of one percent"),
            ("Amount", "Invert", "=", "Turn the movement upside down"),
            ("Amount", "Add or remove", "removes this route", "Add a route to the selected setting"),
            ("Macros", "*", "", "A knob that routes can use as their source"),
            ("LFO", "LFO", "=", "Switch between the two LFOs"),
            ("LFO", "Shape", "goes back one", "Waveform of this LFO"),
            ("LFO", "Rate", "goes back one", "Speed of this LFO, in Hz or note values"),
            ("LFO", "Phase", "", "Where in its cycle this LFO starts"),
            ("Follower", "Attack", "", "How fast the follower reacts to level"),
            ("Follower", "Release", "", "How slowly the follower lets go"),
            ("Follower", "Gain", "", "Sensitivity of the follower"),
            ("Follower", "Reset follower", "=", "Put the follower back to its defaults"),
            ("Random", "Step", "goes back one", "How often a new random value is drawn"),
            ("Random", "Glide", "", "Smoothness between random values"),
            ("Random", "Seed", "", "Choose another random sequence"),
            ("Random", "Reset random", "=", "Put the random source back to its defaults"),
            ("Factory sounds", "*", "=", "Load this sound. It replaces the current one"),
            ("Your sounds", "Slot", "", "Choose a slot to save or load"),
            ("Your sounds", "Save", "=", "Store this sound in an empty slot"),
            ("Your sounds", "Load", "=", "Replace this sound with the stored one"),
            ("Your sounds", "Next empty slot", "=", "Go to the next free slot"),
            ("Track", "Copy sound", "=", "Copy this sound for another track"),
            ("Track", "Paste sound", "=", "Replace this sound with the copied one"),
            ("Track", "Reset macros", "=", "Set the four macros to zero"),
            ("Track", "Clear sound", "=", "Remove every module and route"),
        ],
    ),
    (
        Sheet::Time,
        &[
            ("Section", "At cursor", "=", "Start a section at the playhead"),
            ("Section", "Tempo", "", "Tempo of the section under the playhead"),
            ("Section", "Meter", "", "Beats in a bar of this section"),
            ("Section", "Remove", "=", "Join this section to the one before"),
            ("Navigate", "Previous", "=", "Go to the previous section"),
            ("Navigate", "Next", "=", "Go to the next section"),
            ("Navigate", "Go to start", "=", "Go to the start of this section"),
            ("Navigate", "Snap", "=", "@edit.snap"),
            ("Workspace", "Profile", "goes back one", "Choose one of four stored workspaces"),
            ("Workspace", "Store settings", "=", "Keep devices, layouts, snap, loop and MIDI map"),
            ("Workspace", "Recall settings", "=", "Load the stored workspace"),
            ("Workspace", "Dock height", "=", "Give this panel its automatic height"),
            ("Library", "My music", "=", "Browse your music folder"),
            ("Library", "Recent takes", "=", "Browse recorded takes"),
            ("Library", "Recovery", "=", "Browse the automatic recovery copies"),
            ("Library", "Latest copy", "=", "Open the newest readable recovery copy"),
        ],
    ),
    (
        Sheet::Patch,
        &[
            ("Canvas", "Power", "=", "@patch.set.power"),
            ("Canvas", "Voices", "", "@patch.set.voices"),
            ("Canvas", "Stack", "", "@patch.set.stack"),
            ("Canvas", "Detune", "", "@patch.set.detune"),
            ("Canvas", "Spread", "", "@patch.set.spread"),
            ("Canvas", "Glide", "", "@patch.set.glide"),
            ("Canvas", "Rate", "", "@patch.set.rate"),
            ("Canvas", "Macro knob", "puts it back", "@patch.raise"),
            ("Modular", "Page", "goes back one", "Nodes, cables or library, and on to the canvas"),
            ("Modular", "Track patch", "=", "Turn the modular patch of this track on or off"),
            ("Modular", "Node", "goes back one", "Select the next node"),
            ("Modular", "Parameter", "goes back one", "Select the next setting of this node"),
            ("Node", "Power", "=", "Turn this node on or off"),
            ("Node", "Type", "goes back one", "Change what this node does"),
            ("Node", "Add node", "=", "Add a node, then choose its type"),
            ("Node", "Remove node", "=", "Delete this node and its cables"),
            ("Value", "Coarse", "", "Change the setting in large steps"),
            ("Value", "Fine", "", "Change the setting in small steps"),
            ("Value", "Reset", "=", "Put this setting back to its default"),
            ("Value", "Copy of node", "=", "Add a copy that hears the same inputs"),
            ("Patch", "Go to source", "takes the last cable", "Select a node that feeds this one"),
            ("Patch", "Go to target", "takes the last cable", "Select a node this one feeds"),
            ("Patch", "Voices", "", "Notes that can sound at once"),
            ("Patch", "Glide", "", "Time pitch takes to move between notes"),
            ("Cable", "Cable", "goes back one", "Select the next cable"),
            ("Cable", "Amount", "", "Strength of this cable"),
            ("Cable", "Fine amount", "", "The same in small steps"),
            ("Cable", "Invert", "=", "Turn the signal upside down"),
            ("Ends", "From node", "goes back one", "Node this cable starts at"),
            ("Ends", "Output", "goes back one", "Output this cable starts at"),
            ("Ends", "To node", "goes back one", "Node this cable ends at"),
            ("Ends", "Input", "goes back one", "Input this cable ends at"),
            ("Patching", "From this node", "=", "Run a cable from this node to another"),
            ("Patching", "Into this node", "=", "Run a cable from another node to this one"),
            ("Patching", "Insert node", "=", "Put an amplifier in the middle of this cable"),
            ("Patching", "Remove cable", "=", "Delete this cable"),
            ("Instruments", "*", "=", "Load this instrument. It plays the track's notes"),
            ("Effects", "*", "=", "Load this effect. It processes the track's audio"),
            ("Track", "Copy patch", "=", "Copy this patch for another track"),
            ("Track", "Paste patch", "=", "Replace this patch with the copied one"),
            ("Track", "Remove unused", "=", "Delete nodes that never reach the output"),
            ("Track", "Clear patch", "=", "Remove every node and cable"),
        ],
    ),
    // Settings of the modulators are not listed. They come from their kinds.
    (
        Sheet::Modulators,
        &[
            ("Modulator", "Of", "goes back one", "Track, bus or device whose modulators are shown"),
            ("Modulator", "Modulator", "goes back one", "Choose the next modulator of this device"),
            ("Modulator", "Kind", "goes back one", "Turn it into another kind of modulator. Its routes stay"),
            ("Modulator", "Add or remove", "removes this one", "Add a modulator to this device"),
            ("Modulator", "Move", "moves it earlier", "Move this modulator later in its row"),
            ("Modulator", "Power", "=", "Turn this modulator on or off"),
            ("Modulator", "Assign", "=", "Choose knobs that this modulator moves"),
            ("Route", "Route", "goes back one", "Choose the next setting that it moves"),
            ("Route", "Goes to", "goes back one", "Let this route move the next setting instead"),
            ("Route", "Amount", "", "How far it moves the setting, up or down"),
            ("Route", "Fine amount", "", "The same in steps of one percent"),
            ("Route", "Active", "=", "Turn this route on or off"),
            ("Route", "Add route or remove", "removes this route", "Add a route. Assigning on a device page is quicker"),
            ("Route", "Uses", "goes back one", "Which of the two values of a pad this route takes"),
        ],
    ),
    // Every control of these two stands for an action of its own.
    (
        Sheet::Automation,
        &[
            ("Curves", "Owner", "goes back one", "@automation.owner-next"),
            ("Curves", "Curve list", "goes back one", "@automation.next"),
            ("Curves", "Add curve", "=", "@automation.choose"),
            ("Curves", "Remove", "=", "@automation.clear"),
            ("Points", "Shape", "goes back one", "@automation.shape"),
            ("Points", "Bend", "bends the other way", "@automation.bend-up"),
            ("Points", "Value", "", "@automation.up"),
            ("Points", "Spread", "gathers the values", "@automation.spread"),
            ("Points", "Graph", "removes a point", "@automation.insert"),
            ("Playback", "Mode", "goes back one", "@automation.mode"),
            ("Playback", "MIDI", "forgets the controller", "@automation.learn"),
        ],
    ),
    (
        Sheet::Audio,
        &[
            ("Clip", "Edit", "goes back one", "@audio.lane-next"),
            ("Clip", "Mode", "goes back one", "@audio.mode-next"),
            ("Clip", "Gain", "", "@audio.gain-up"),
            ("Clip", "Formants / gaps", "goes back one", "@audio.option-next"),
            ("Clip", "Pan", "", "@audio.pan-right"),
            ("Clip", "Pitch", "", "@audio.pitch-up"),
            ("Clip", "Onsets", "", "@audio.onsets-more"),
            ("Clip", "Grid", "makes it coarser", "@audio.grid-finer"),
            ("Clip", "Strength", "", "@audio.strength-up"),
            ("Clip", "Quantize", "=", "@audio.quantize"),
            ("Clip", "Follow", "fits the length", "@audio.follow"),
            ("Clip", "Slice", "cuts on the grid", "@audio.slice"),
            ("Clip", "Reverse", "=", "@audio.reverse"),
            ("Clip", "Make kit", "cuts on the grid", "@audio.kit"),
            ("Clip", "Normalize", "aims for -14 LUFS", "@audio.normalize"),
            ("Clip", "Consolidate", "=", "@audio.consolidate"),
            ("Clip", "Loop region", "=", "@audio.loop"),
            ("Clip", "Keys", "=", "@audio.help"),
        ],
    ),
    (
        Sheet::Files,
        &[
            ("Browse", "Parent", "=", "Go up one folder"),
            ("Browse", "Previous", "=", "Show the previous files"),
            ("Browse", "Next", "=", "Show the next files"),
            ("Browse", "Close", "=", "Close the file list"),
            ("Files", "*", "=", "Open this folder, or load this file"),
            ("More", "*", "=", "Open this folder, or load this file"),
            ("Items", "*", "=", "Open this folder, or load this file"),
        ],
    ),
];

/// Settings of the instrument collection: the start of a heading, the label
/// and the description. The first match counts.
#[rustfmt::skip]
const SOUND: &[(&str, &str, &str)] = &[
    ("Sound", "Tone", "How bright this pad is"),
    ("Sound", "Drive", "Push this pad into distortion"),
    ("Sound", "Sweep", "How far the pitch falls after the hit"),
    ("Sound", "Sweep time", "How long the pitch takes to fall"),
    ("Sound", "Click", "Level of the click at the start"),
    ("Sound", "", "Shapes the sound of this pad"),
    ("Oscillator", "Shape", "Waveform of this oscillator, blended from one to the next"),
    ("Oscillator", "Pulse width", "Width of the pulse, where the shape is one"),
    ("Oscillator", "Table", "Set of waves this oscillator reads"),
    ("Oscillator", "Position", "Where in the table the wave is read"),
    ("Oscillator", "Tune", "Pitch of this oscillator in semitones"),
    ("Oscillator", "Fine", "Detune this oscillator"),
    ("Oscillator", "Level", "Level of this oscillator"),
    ("Mixer", "Sync 2 to 1", "Restart the second oscillator with the first"),
    ("Mixer", "Sub level", "Level of the oscillator below the others"),
    ("Mixer", "Sub shape", "Waveform of the sub oscillator"),
    ("Mixer", "Sub octave", "How far the sub oscillator lies below"),
    ("Unison", "Voices", "Copies of the oscillators for every note"),
    ("Unison", "Spread", "Place the copies between left and right"),
    ("Unison", "Env to shape", "How far the filter envelope moves the waveform"),
    ("Unison", "", "How far the copies are detuned"),
    ("", "Noise level", "Level of the noise"),
    ("", "Noise tilt", "Make the noise darker or brighter"),
    ("", "Noise decay", "How long the noise takes to fade"),
    ("", "Noise sustain", "Level of the noise while the key is held"),
    ("", "Key softening", "Modulate less on high keys, so they stay clear"),
    ("Filter envelope", "Velocity", "How much harder keys open the filter further"),
    ("Bend envelope", "Velocity", "How much harder keys bend the shape further"),
    ("Filter", "Type", "What the filter lets through"),
    ("Filter", "Cutoff", "Where the filter starts to work"),
    ("Filter", "Resonance", "Raise the sound around the cutoff"),
    ("Filter", "Drive", "Push the sound into the filter"),
    ("Filter", "Key track", "How far the cutoff follows the keys"),
    ("Filter", "Envelope", "How far the filter envelope moves the cutoff"),
    ("", "Attack", "Time to rise after a key goes down"),
    ("", "Release", "Time to fade after the key comes up"),
    ("Percussion", "Percussion", "Add a short strike on a harmonic"),
    ("Percussion", "Level", "Level of the strike"),
    ("Percussion", "Decay", "How long the strike lasts"),
    ("Percussion", "Key click", "Click of the contacts when a key goes down"),
    ("Percussion", "Release click", "Click of the contacts when a key comes up"),
    ("", "Decay", "Time to fall to the sustain level"),
    ("", "Sustain", "Level while the key is held"),
    ("", "Velocity", "How much softer keys are quieter"),
    ("LFO 1 to", "", "How far LFO 1 moves this"),
    ("LFO 2 to", "", "How far LFO 2 moves this"),
    ("LFO", "Shape", "Waveform of this LFO"),
    ("LFO", "Rate", "Speed of this LFO when it runs free"),
    ("LFO", "Clock", "Run at a note value of the song tempo, or free"),
    ("LFO", "Start", "Run on freely, or start again with every note"),
    ("LFO", "Fade in", "Time the LFO takes to reach its depth"),
    ("Voices", "Mode", "Play chords, or one note at a time"),
    ("", "Voices", "Most notes that sound at once"),
    ("Voices", "Glide", "Time the pitch takes to move between keys"),
    ("", "Bend range", "Semitones for a full pitch bend"),
    ("Expression", "Pressure", "What pressing harder does to the sound"),
    ("Expression", "Pressure gain", "How much pressing harder raises the level"),
    ("Expression", "Timbre", "What the timbre of a note does to the sound"),
    ("Expression", "Timbre cutoff", "How far the timbre of a note moves the cutoff"),
    ("Expression", "Timbre shape", "How far the timbre of a note moves the waveform"),
    ("Speaker", "Turns", "Speed of the turning speaker"),
    ("Speaker", "Depth", "How strongly the speaker colours the sound"),
    ("Speaker", "Vibrato", "Depth of the pitch vibrato"),
    ("Speaker", "Vibrato rate", "Speed of the pitch vibrato"),
    ("Speaker", "Chorus", "Mix the vibrato with the plain sound"),
    ("", "Pressure swell", "How far pressure works like a swell pedal"),
    ("", "Drive", "Push the sound into soft distortion"),
    ("Operator", "Ratio", "Pitch as a multiple of the key"),
    ("Operator", "Fine", "Detune this operator"),
    ("Operator", "Follows", "Follow the keys, or stay at one pitch"),
    ("Operator", "Fixed at", "Pitch of an operator that does not follow the keys"),
    ("Operator", "Output", "How much of this operator is heard"),
    ("Distortion", "Shape", "How this operator reads its wave"),
    ("Distortion", "Distortion", "How far the wave is bent"),
    ("Distortion", "", "Setting of the bent wave of this operator"),
    ("Into operator", "", "How far that operator bends this one"),
    ("Playback", "Tune", "Pitch of every sample in semitones"),
    ("Playback", "Fine", "Detune every sample"),
    ("Playback", "Start offset", "Skip the beginning of every sample"),
    ("Playback", "Soft starts late", "Skip more of the beginning on soft notes"),
    ("", "Output", "Level of this instrument"),
    ("Low drawbars", "", "Level of this pipe. Low bars give the body"),
    ("High drawbars", "", "Level of this pipe. High bars give the brightness"),
];
/// Headings and labels of an instrument's own settings, as its pages draw them.
fn settings(kind: Kind) -> impl Iterator<Item = (&'static str, &'static str, bool)> {
    let layout = kind.layout();
    // The drum machine shows its settings pad by pad, with rows of their own.
    let count = if kind == Kind::Drums { 0 } else { layout.len() };
    (0..count).filter_map(|i| {
        let id = layout.id(i);
        let prefix = id.split('.').next()?;
        let group = layout.groups().iter().find(|g| g.prefix == prefix)?;
        let param = layout.param(i);
        match &group.title {
            Cow::Borrowed(title) => {
                Some((*title, param.name, matches!(param.unit, Unit::Choice(_))))
            }
            Cow::Owned(_) => None,
        }
    })
}
/// Knobs of the drum voices. Which of them a pad has depends on its sound.
fn knobs() -> impl Iterator<Item = &'static str> {
    KNOBS.iter().flatten().copied().filter(|name| *name != "-")
}
/// Whether an instrument has a control on one of its pages.
pub fn plays(kind: Kind, group: &str, label: &str) -> bool {
    // Pads and zones have rows of their own. The organ has a card for keys, too.
    let listed = || {
        let rows = TABLE.iter().filter(|t| t.0 == Sheet::Instrument);
        let mut rows = rows.flat_map(|t| t.1);
        rows.any(|r| r.0 == group && r.1 == label)
    };
    match (group, label) {
        ("Instrument", "First key" | "Soft clip" | "Output") => kind == Kind::Drums,
        ("Instrument", "Add sample" | "Add folder" | "Map by names" | "Remove zone") => {
            kind == Kind::Sampler
        }
        ("Instrument" | "Factory sounds" | "More sounds" | "Your sounds", _) => true,
        _ if settings(kind).any(|s| (s.0, s.1) == (group, label)) => true,
        ("Sound", _) if knobs().any(|k| k == label) => kind == Kind::Drums,
        ("Pad" | "Sound" | "Level", _) => kind == Kind::Drums && listed(),
        ("Keys" | "Range" | "Loop", _) => kind == Kind::Sampler && listed(),
        _ => false,
    }
}
fn table() -> &'static [Control] {
    static ALL: OnceLock<Vec<Control>> = OnceLock::new();
    ALL.get_or_init(|| {
        let row = |sheet, &(group, label, right, about): &Row| Control {
            sheet,
            group,
            label,
            right,
            about,
        };
        let rows = TABLE.iter();
        let mut all: Vec<_> = rows
            .flat_map(|(sheet, rows)| rows.iter().map(|r| row(*sheet, r)))
            .collect();
        let pads = knobs().map(|name| ("Sound", name, false));
        let all_settings = Kind::ALL.into_iter().flat_map(settings);
        for (group, label, choice) in all_settings.chain(pads) {
            let mine =
                |c: &Control| (c.sheet, c.group, c.label) == (Sheet::Instrument, group, label);
            if all.iter().any(mine) {
                continue;
            }
            let fits = |s: &&(&str, &str, &str)| {
                group.starts_with(s.0) && (s.1.is_empty() || s.1 == label)
            };
            let about = SOUND.iter().find(fits).map_or("", |s| s.2);
            let right = if choice { "goes back one" } else { "" };
            all.push(row(Sheet::Instrument, &(group, label, right, about)));
        }
        // Settings of the sound devices, from the lists they keep themselves.
        for (label, kinds, right) in device::settings() {
            let first: Vec<_> = kinds.iter().take(3).map(|k| k.name()).collect();
            let more = match kinds.len().saturating_sub(3) {
                0 => String::new(),
                n => format!(" and {n} more"),
            };
            // The table lives as long as the program.
            let about = format!("Setting of {}{more}", first.join(", "));
            let about = Box::leak(about.into_boxed_str());
            all.push(row(Sheet::Sound, &(device::GROUP, label, right, about)));
        }
        // And those of every kind of modulator.
        for setting in modulation::settings() {
            all.push(row(Sheet::Modulators, &setting));
        }
        all
    })
}
/// The row for a control that is drawn by the automation page or the clip
/// editor.
pub fn row_of(a: Action) -> Option<Control> {
    use clip::{Key, Knob, Part as Wave};
    use envelope::{Control as Curves, Part as Auto};
    let (sheet, label) = match a {
        Action::Auto(Auto::Do(c)) => (
            Sheet::Automation,
            match c {
                Curves::Owner => "Owner",
                Curves::Lanes => "Curve list",
                Curves::Add => "Add curve",
                Curves::Remove => "Remove",
                Curves::Shape => "Shape",
                Curves::Bend => "Bend",
                Curves::Value => "Value",
                Curves::Scale => "Spread",
                Curves::Mode => "Mode",
                Curves::Learn => "MIDI",
                Curves::Graph => "Graph",
            },
        ),
        Action::Curve => (Sheet::Automation, "Graph"),
        Action::Patch(patch::Part::Setting(k)) => {
            // As they stand beside the canvas.
            let names = [
                "Power", "Voices", "Stack", "Detune", "Spread", "Glide", "Rate",
            ];
            (Sheet::Patch, *names.get(k)?)
        }
        Action::Patch(patch::Part::Macro(_)) => (Sheet::Patch, "Macro knob"),
        Action::Device(part) => (
            Sheet::Sound,
            match part {
                device::Part::Handle(_) => "Point",
                device::Part::Open(_) => "Open device",
                device::Part::Power(_) => "Device power",
                device::Part::Scroll(1) => "Later devices",
                device::Part::Scroll(_) => "Earlier devices",
                // What the graph is good for depends on the device.
                device::Part::Plot | device::Part::Row => return None,
            },
        ),
        Action::Wave(part) => (
            Sheet::Audio,
            match part {
                Wave::Knob(Knob::Gain) => "Gain",
                Wave::Knob(Knob::Pan) => "Pan",
                Wave::Knob(Knob::Pitch) => "Pitch",
                Wave::Knob(Knob::Sense) => "Onsets",
                Wave::Knob(Knob::Strength) => "Strength",
                Wave::Do(Key::Lane(_)) => "Edit",
                Wave::Do(Key::Mode(_)) => "Mode",
                Wave::Do(Key::Option(_)) => "Formants / gaps",
                Wave::Do(Key::Grid(_)) => "Grid",
                Wave::Do(Key::Quantize) => "Quantize",
                Wave::Do(Key::Follow) => "Follow",
                Wave::Do(Key::Slice(_)) => "Slice",
                Wave::Do(Key::Reverse) => "Reverse",
                Wave::Do(Key::Kit(_)) => "Make kit",
                Wave::Do(Key::Normalize(_)) => "Normalize",
                Wave::Do(Key::Consolidate) => "Consolidate",
                Wave::Do(Key::Loop) => "Loop region",
                Wave::Do(Key::Help) => "Keys",
                _ => return None,
            },
        ),
        _ => return None,
    };
    // Labels that other pages share stand for an action here.
    all().find(|c| c.sheet == sheet && c.label == label && c.alias().is_some())
}
/// The action such a control stands for.
pub fn action_of(a: Action) -> Option<&'static str> {
    row_of(a)?.alias()
}
pub fn all() -> impl Iterator<Item = Control> {
    table().iter().copied()
}
/// The row for a control as a page draws it.
pub fn find(sheet: Sheet, group: &str, label: &str) -> Option<Control> {
    // "Results (outdated)" is still the same heading.
    let group = group.split(" (").next().unwrap_or(group);
    let mine = |c: &Control| c.sheet == sheet && c.group == group;
    all()
        .find(|c| mine(c) && c.label == label)
        .or_else(|| all().find(|c| mine(c) && !c.named()))
}

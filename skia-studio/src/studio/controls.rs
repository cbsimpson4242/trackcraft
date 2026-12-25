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

/// One set of controls. Several can share a function key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Sheet {
    Files,
    Session,
    Master,
    Library,
    Takes,
    Clip,
    Stretch,
    Midi,
    Detail,
    NoteFx,
    Launch,
    Mix,
    Buses,
    Sound,
    Time,
    Patch,
}
impl Sheet {
    /// Tool page the sheet is drawn on, counted from zero.
    pub fn page(self) -> usize {
        match self {
            Self::Files | Self::Session | Self::Master | Self::Library => 0,
            Self::Takes => 1,
            Self::Clip | Self::Stretch => 2,
            Self::Midi | Self::Detail | Self::NoteFx => 3,
            Self::Launch => 4,
            Self::Mix | Self::Buses => 5,
            Self::Sound => 6,
            Self::Time => 8,
            Self::Patch => 11,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Files => "File list",
            Self::Session => "Session page",
            Self::Master => "Export page",
            Self::Library => "Library",
            Self::Takes => "Takes page",
            Self::Clip => "Clip page",
            Self::Stretch => "Stretch page",
            Self::Midi => "MIDI page",
            Self::Detail => "Note detail page",
            Self::NoteFx => "Note effect pages",
            Self::Launch => "Launch page",
            Self::Mix => "Mix page",
            Self::Buses => "Bus pages",
            Self::Sound => "Sound pages",
            Self::Time => "Time page",
            Self::Patch => "Patch pages",
        }
    }
    /// First part of a control's stable id.
    fn id(self) -> &'static str {
        match self {
            Self::Files => "files",
            Self::Session => "session",
            Self::Master => "export",
            Self::Library => "library-page",
            Self::Takes => "takes",
            Self::Clip => "clip",
            Self::Stretch => "stretch",
            Self::Midi => "midi",
            Self::Detail => "note",
            Self::NoteFx => "notefx",
            Self::Launch => "launch",
            Self::Mix => "mix",
            Self::Buses => "bus",
            Self::Sound => "sound",
            Self::Time => "time",
            Self::Patch => "patch",
        }
    }
}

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
            ("Project", "New session", "=", "@file.new"),
            ("Project", "Open or import", "=", "@file.browse"),
            ("Project", "Save copy", "=", "@file.save"),
            ("Project", "Export master", "opens format and loudness options", "@file.export"),
            ("Library", "Library / sessions", "browses saved sessions", "@file.library"),
            ("Library", "Recovery", "=", "Browse the automatic recovery copies"),
            ("Library", "Takes", "=", "Browse recorded takes"),
            ("Library", "Demo", "=", "Load the demo song. Save changes first"),
            ("Audio", "Input", "goes back one", "Choose the audio input device"),
            ("Audio", "Output", "goes back one", "Choose the audio output device"),
            ("Audio", "Buffer", "", "Frames per audio block. Small reacts faster, large is safer"),
            ("Audio", "Rate", "", "Sample rate asked of the audio device"),
            ("Audio", "Monitor", "=", "Hear the input while recording. Use headphones"),
            ("Timeline", "Tempo", "", "Tempo at the start of the song"),
            ("Timeline", "Snap", "=", "@edit.snap"),
            ("Timeline", "Loop", "=", "@transport.loop"),
            ("Timeline", "Fit", "=", "@view.fit"),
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
            ("Save as", "*", "=", "Type a new file name. Enter saves and Esc cancels"),
            ("Rename track", "*", "=", "Type a track name. Enter renames and Esc cancels"),
            ("Rename project", "*", "=", "Type a project name. Enter renames and Esc cancels"),
        ],
    ),
    (
        Sheet::Takes,
        &[
            ("Capture", "Record / stop", "=", "@transport.record"),
            ("Capture", "Headphone thru", "=", "Hear the input while recording. Use headphones"),
            ("Capture", "Offset frames", "", "Move new takes earlier to make up for device delay"),
            ("Capture", "Takes", "=", "Browse recorded takes"),
            ("Punch", "In at cursor", "=", "Keep recorded audio from the playhead on"),
            ("Punch", "Out at cursor", "=", "Keep recorded audio up to the playhead"),
            ("Punch", "Clear range", "=", "Remove both punch points"),
            ("Punch", "Go to in", "=", "Move the playhead to the punch-in point"),
            ("Inputs", "Track mode", "", "Record stereo, or one mono track for each input"),
            ("Inputs", "Export stems", "=", "Render every track to its own file"),
            ("Inputs", "Meter", "", "Beats in a bar at the start of the song"),
            ("Inputs", "Tempo", "", "Tempo at the start of the song"),
            ("Warp", "Set anchor", "=", "Hold the sound under the playhead, ready to move"),
            ("Warp", "Move anchor", "=", "Stretch so the anchored sound lands at the playhead"),
            ("Warp", "Nudge left", "=", "Pull the anchored sound 10 ms earlier"),
            ("Warp", "Nudge right", "=", "Push the anchored sound 10 ms later"),
        ],
    ),
    (
        Sheet::Clip,
        &[
            ("Edit", "Split all", "=", "Cut every clip under the playhead"),
            ("Edit", "Duplicate", "=", "@edit.duplicate"),
            ("Edit", "Slip source", "slips it back", "Slide the audio 10 ms inside its clip"),
            ("Edit", "Silence", "=", "Mute this clip and keep it in place"),
            ("Blend", "Fade in", "=", "Start the clip with a 50 ms fade"),
            ("Blend", "Fade out", "=", "End the clip with a 50 ms fade"),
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
        ],
    ),
    (
        Sheet::Stretch,
        &[
            ("Markers", "Back to clip", "=", "Return to the clip controls"),
            ("Markers", "Reset stretch", "=", "Play the clip at its original speed and pitch"),
            ("Markers", "Add marker", "=", "Pin the sound under the playhead to its time"),
            ("Markers", "Remove marker", "=", "Delete the selected marker"),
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
            ("Instrument", "Instrument", "goes back one", "Choose synth, drums or sampler"),
            ("Instrument", "Voice", "goes back one", "Waveform of the built-in synth"),
            ("Instrument", "Root key", "", "Key that plays the sample at its own pitch"),
            ("Instrument", "Attack", "", "Time a note takes to reach full level"),
            ("Instrument", "Release", "", "Time a note takes to fade after it ends"),
            ("MIDI", "MIDI input", "disconnects", "Connect the next MIDI port"),
            ("MIDI", "Record / cue", "toggles a monitor tone", "Record notes from the MIDI input"),
            ("MIDI", "CC learn", "changes the target", "Turn a knob to control the target shown"),
            ("MIDI", "Export MIDI", "=", "Write this sequence as a standard MIDI file"),
            ("Playing", "Note effects", "=", "@go.note-effects"),
            ("Playing", "Operators", "=", "Chance, repeats and conditions of selected notes"),
            ("Playing", "Groove", "=", "Shuffle, accents and fills for the project"),
            ("Playing", "Effect library", "=", "Load, copy and store chains of note effects"),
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
            ("Playback", "Grid", "", "Beat on which launched clips start"),
            ("Playback", "Print on stop", "=", "Write the performance to the arrangement on stop"),
            ("Playback", "MIDI pads", "sends clock and feedback", "Launch from MIDI keys 36 to 51"),
            ("Playback", "Follow", "goes back one", "What this track does when a clip ends"),
            ("Scenes", "*", "=", "Launch this scene"),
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
            ("Sound", "Page", "goes back one", "Modules, modulation, sources or library"),
            ("Sound", "Track sound", "=", "Turn the sound design of this track on or off"),
            ("Sound", "Module", "goes back one", "Select the next module"),
            ("Sound", "Parameter", "goes back one", "Select the next setting of this module"),
            ("Module", "Power", "=", "Turn this module on or off"),
            ("Module", "Type", "goes back one", "Change what this module does"),
            ("Module", "Move", "moves it earlier", "Move this module later in the chain"),
            ("Module", "Add or remove", "removes it", "Add a module after this one"),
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
            ("Workspace", "Store settings", "=", "Keep devices, dock, snap, loop and MIDI map"),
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
            ("Modular", "Page", "goes back one", "Nodes, cables or library"),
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

pub fn all() -> impl Iterator<Item = Control> {
    TABLE.iter().flat_map(|(sheet, rows)| {
        rows.iter().map(|&(group, label, right, about)| Control {
            sheet: *sheet,
            group,
            label,
            right,
            about,
        })
    })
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

// SPDX-License-Identifier: GPL-3.0-or-later
//! The page of note tools: every tool with its name, description and keys. The
//! registry, the page beside the notes and the hints all read this table.
use crate::lang::say;
use super::*;
use Act as A;
use Look::*;

pub const PAGES: [&str; 7] = [
    "Edit", "Velocity", "Quantize", crate::lang::twice::TONALITY, "Steps", "View", "Draw",
];
pub const QUANTIZE: usize = 2;

/// How a row reads and what it takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    /// Does something when it is used.
    Do,
    /// Goes up and down.
    Value,
    /// Is on or off.
    Switch,
}
pub struct Item {
    pub page: usize,
    pub act: Act,
    /// Which way, for tools that go two ways.
    pub way: i8,
    pub look: Look,
    /// Kept in the shortcut file. Never change or reuse one.
    pub id: &'static str,
    pub keys: &'static [&'static str],
    /// Keys that lower a value.
    pub lower: &'static [&'static str],
    /// On the page, and in the registry.
    pub label: &'static str,
    pub name: &'static str,
    pub about: &'static str,
}
type Keys = &'static [&'static str];
#[allow(clippy::too_many_arguments)]
const fn item(
    page: usize,
    act: Act,
    way: i8,
    look: Look,
    id: &'static str,
    keys: Keys,
    label: &'static str,
    name: &'static str,
    about: &'static str,
) -> Item {
    Item {
        page,
        act,
        way,
        look,
        id,
        keys,
        lower: &[],
        label,
        name,
        about,
    }
}
const fn low(mut item: Item, lower: Keys) -> Item {
    item.lower = lower;
    item
}

#[rustfmt::skip]
pub static ITEMS: &[Item] = &[
    item(0, A::Pick(Tool::Knife), 1, Switch, "tools.knife", &["K"], "Knife", "Knife tool", "Click a note to split it, or drag a line across several"),
    item(0, A::Pick(Tool::Glue), 1, Switch, "tools.glue", &["G"], "Glue", "Glue tool", "Click a note to join it with the next one of its key, or drag over several"),
    item(0, A::Pick(Tool::Eraser), 1, Switch, "tools.eraser", &["E"], "Eraser", "Eraser tool", "Drag over notes to delete them"),
    item(0, A::Pick(Tool::Stretch), 1, Switch, "tools.stretch-tool", &["W"], "Stretch by dragging", "Stretch tool", "Drag left or right to make the selected notes shorter or longer together"),
    item(0, A::Split, 1, Do, "tools.split", &["X"], "Split at cursor", "Split notes at cursor", "Cut the selected notes, or the one under the note cursor, at its time"),
    item(0, A::Join, 1, Do, "tools.join", &["J"], "Join touching", "Join touching notes", "Make one note of those on the same key that touch or overlap"),
    item(0, A::Join, -1, Do, "tools.join-all", &["Shift+J"], "Join across gaps", "Join notes across gaps", "Make one note of all selected notes on the same key"),
    item(0, A::Double, 1, Do, "tools.double", &["Shift+W"], "Twice as long", "Double note times", "Play the selected notes at half the speed"),
    item(0, A::Double, -1, Do, "tools.halve", &["Alt+W"], "Half as long", "Halve note times", "Play the selected notes at twice the speed"),
    item(0, A::Ratio, 1, Value, "tools.ratio", &[], "Ratio", "Stretch ratio", "How much longer or shorter the next row makes notes"),
    item(0, A::Stretch, 1, Do, "tools.stretch", &["R"], "Stretch by ratio", "Stretch notes by ratio", "Scale starts and lengths of the selected notes by the ratio"),
    item(0, A::Stretch, -1, Do, "tools.stretch-back", &["Shift+R"], "By inverse ratio", "Stretch notes by inverse ratio", "Scale starts and lengths of the selected notes the other way"),
    item(0, A::Pick(Tool::Stamp), 1, Switch, "tools.stamp-tool", &["C"], "Chord stamp", "Chord stamp tool", "Click to write a chord on that key, drag for its length"),
    item(0, A::ChordKind, 1, Value, "tools.chord-kind", &["Shift+C"], "Chord", "Chord kind", "Kind of chord to write. The first eight take their notes from the project's key"),
    item(0, A::Voicing, 1, Value, "tools.voicing", &["Shift+V"], "Voicing", "Chord voicing", "Which note of the chord lies lowest, and how far apart they are"),
    item(0, A::Stamp, 1, Do, "tools.stamp", &["P"], "Write chord at cursor", "Write chord", "Write the chosen chord on the note cursor"),
    item(0, A::StrumTime, 1, Value, "tools.strum-time", &[], "Strum time", "Strum time", "Ticks from the first note of a strummed chord to its last. A beat has 480"),
    item(0, A::StrumCurve, 1, Value, "tools.strum-curve", &[], "Strum curve", "Strum curve", "Above zero the first notes follow each other faster, below zero the last ones"),
    item(0, A::Strum, 1, Do, "tools.strum-up", &["M"], "Strum up", "Strum chords up", "Delay the notes of every chord one by one from the lowest"),
    item(0, A::Strum, -1, Do, "tools.strum-down", &["Shift+M"], "Strum down", "Strum chords down", "Delay the notes of every chord one by one from the highest"),

    item(1, A::Brush, 1, Switch, "tools.brush", &["B"], "Brush", "Velocity brush", "Paint velocities by hand under the notes, instead of drawing a straight line"),
    item(1, A::Center, 1, Value, "tools.center", &[], "Center", "Velocity center", "Velocity that stays when others are compressed or expanded"),
    item(1, A::Amount, 1, Value, "tools.amount", &[], "Amount", "Velocity scaling amount", "How much compress and expand change"),
    item(1, A::Spread, -1, Do, "tools.compress", &["Y"], "Compress", "Compress velocities", "Bring the velocities of the selected notes closer to the center"),
    item(1, A::Spread, 1, Do, "tools.expand", &["Shift+Y"], "Expand", "Expand velocities", "Move the velocities of the selected notes away from the center"),
    item(1, A::ReleaseLane, 1, Switch, "tools.release-lane", &["O"], "Release lane", "Release velocity lane", "Show how fast keys come up, below the velocities"),
    item(1, A::Release, 1, Do, "tools.release-up", &["A"], "Release up", "Raise release velocity", "Let the keys of the selected notes come up faster, by 8"),
    item(1, A::Release, -1, Do, "tools.release-down", &["Shift+A"], "Release down", "Lower release velocity", "Let the keys of the selected notes come up slower, by 8"),
    item(1, A::ReleaseFine, 1, Do, "tools.release-up-fine", &["Alt+A"], "Release up by 1", "Raise release velocity slightly", "Let the keys of the selected notes come up faster, by 1"),
    item(1, A::ReleaseFine, -1, Do, "tools.release-down-fine", &["Alt+Shift+A"], "Release down by 1", "Lower release velocity slightly", "Let the keys of the selected notes come up slower, by 1"),
    item(1, A::ReleaseRamp, 1, Do, "tools.release-ramp", &["V"], "Release ramp", "Release velocity ramp", "Draw a line from the first selected release velocity to the last"),
    item(1, A::ReleaseClear, 1, Do, "tools.release-clear", &["Shift+O"], "Clear release", "Clear release velocity", "Leave it to the instrument how the keys come up"),

    item(2, A::Grid, 1, Value, "tools.grid", &["Alt+Q"], "Grid", "Quantize grid", "Lines that notes go to, also triplets and dotted, or the grid of the roll"),
    item(2, A::Strength, 1, Value, "tools.strength", &[], "Strength", "Quantize strength", "How far notes go towards their lines"),
    item(2, A::Swing, 1, Value, "tools.swing", &[], "Swing", "Quantize swing", "How late every second line is. 33% makes triplets"),
    item(2, A::Window, 1, Value, "tools.window", &[], "Leave within", "Quantize window", "Leave notes alone that are already this close to a line"),
    item(2, A::Starts, 1, Switch, "tools.starts", &[], "Starts", "Quantize target: starts", "Move the starts of notes, with their lengths"),
    item(2, A::Ends, 1, Switch, "tools.ends", &[], "Ends", "Quantize target: ends", "Move the ends of notes to lines of their own"),
    item(2, A::Lengths, 1, Switch, "tools.lengths", &[], "Lengths", "Quantize target: lengths", "Make lengths whole steps of the grid, wherever the notes begin"),
    item(2, A::Preview, 1, Switch, "tools.preview", &["Shift+Q"], "Show result", "Preview quantize", "Outline where the notes would go before anything changes"),
    item(2, A::Quantize, 1, Do, "tools.quantize", &["Q"], "Quantize", "Quantize with settings", "Move the selected notes, or all, as this page says"),
    item(2, A::Late, 1, Value, "tools.late", &[], "Random time", "Humanize timing", "Most ticks that humanize moves a note earlier or later. A beat has 480"),
    item(2, A::Loud, 1, Value, "tools.loud", &[], "Random velocity", "Humanize velocity", "Most that humanize changes a velocity"),
    item(2, A::Seed, 1, Value, "tools.seed", &[], "Seed", "Humanize seed", "The same seed always makes the same choices"),
    item(2, A::Humanize, 1, Do, "tools.humanize", &["H"], "Humanize", "Humanize notes", "Move times and velocities by random amounts within the bounds"),
    item(2, A::Legato, 1, Do, "tools.legato", &["L"], "Legato", "Extend to next note", "Legato: let every selected note last until the next one begins"),
    item(2, A::Length, 1, Value, "tools.length", &[], "Length", "Fixed note length", "Length that the next row gives to notes"),
    item(2, A::SetLength, 1, Do, "tools.set-length", &["F"], "Set length", "Set fixed length", "Give all selected notes the same length"),
    item(2, A::Overlaps, 1, Do, "tools.overlaps", &["Z"], "Remove overlaps", "Remove note overlaps", "End notes where the next one on their key begins"),
    item(2, A::Doubles, 1, Do, "tools.doubles", &["Shift+Z"], "Remove duplicates", "Remove duplicate notes", "Keep one of the notes that begin together on one key"),

    item(3, A::Choose, 1, Do, "tools.key", &["N"], "Choose from list", "Choose key", "Choose root and scale from the list of all keys, at the playhead"),
    item(3, A::Root, 1, Value, "tools.root", &[], "Root", "Key root", "Root of the key at the playhead"),
    item(3, A::Scale, 1, Value, "tools.scale", &[], "Scale", "Key scale", "Scale of the key at the playhead"),
    item(3, A::Spell, 1, Value, "tools.spelling", &[], "Spelling", "Key spelling", "Name notes with sharps or flats, or as the key signature has them"),
    item(3, A::Change, 1, Do, "tools.key-change", &["Shift+N"], "Change here", "Change key at playhead", "Begin another key at the playhead, chosen from the list"),
    item(3, A::Unchange, 1, Do, "tools.key-remove", &["Alt+N"], "Remove key", "Remove key at playhead", "Take away the key change before the playhead, or the key of the project"),
    item(3, A::Shade, 1, Switch, "tools.shade", &["Shift+K"], "Shade the key", "Shade key in roll", "Light the rows of the key and mark its root"),
    low(item(3, A::Fold, 1, Value, "tools.fold", &["Shift+F"], "Fold rows", "Fold rows", "Show all rows, only those of the key, or only those with notes"), &["Alt+Shift+F"]),
    item(3, A::InKey, 1, Switch, "tools.in-key", &["I"], "Stay in key", "Stay in key", "Draw, move and transpose notes by steps of the key instead of semitones"),
    item(3, A::Degree, 1, Do, "tools.degree-up", &["U"], "Up a step", "Transpose up in key", "Move the selected notes to the next note of the key"),
    item(3, A::Degree, -1, Do, "tools.degree-down", &["Shift+U"], "Down a step", "Transpose down in key", "Move the selected notes to the note of the key below"),
    item(3, A::Snap(Pull::Nearest), 1, Do, "tools.snap-key", &["S"], "Snap to nearest", "Snap notes to key", "Move notes outside the key to its nearest note"),
    item(3, A::Snap(Pull::Up), 1, Do, "tools.snap-key-up", &["Shift+S"], "Snap up", "Snap notes up to key", "Move notes outside the key up to its next note"),
    item(3, A::Snap(Pull::Down), 1, Do, "tools.snap-key-down", &["Alt+S"], "Snap down", "Snap notes down to key", "Move notes outside the key down to its next note"),
    item(3, A::Invert, 1, Do, "tools.invert", &["T"], "Invert pitch", "Invert notes", "Turn the selected notes upside down, by steps of the key while Stay in key is on"),
    item(3, A::Reverse, 1, Do, "tools.reverse", &["Alt+R"], "Reverse time", "Reverse notes", "Play the selected notes from last to first"),
    item(3, A::Mirror, 1, Do, "tools.mirror", &["Shift+T"], "Mirror both", "Mirror notes", "Turn the selected notes around in time and pitch"),
    item(3, A::Correct, 1, Value, "tools.correct", &["Shift+L"], "Correct playing", "Correct live notes to key", "Bring notes from keyboards into the key as they are played and recorded"),

    item(4, A::Steps, 1, Switch, "tools.steps", &["Shift+D"], "Step input", "Step input", "Write each note or chord from a keyboard at the note cursor, and go on by a step"),
    item(4, A::StepLength, 1, Value, "tools.step-length", &[], "Step", "Step input length", "Length of a step, also triplets and dotted"),
    item(4, A::StepVelocity, 1, Value, "tools.step-velocity", &[], "Velocity", "Step input velocity", "Write notes as loud as they are played, or all the same"),
    item(4, A::Rest, 1, Do, "tools.step-rest", &[], "Rest", "Step input rest", "Leave a step empty"),
    item(4, A::Tie, 1, Do, "tools.step-tie", &[], "Tie", "Step input tie", "Make the last step longer by a step"),
    item(4, A::Back, 1, Do, "tools.step-back", &[], "Back", "Step input back", "Take the last step back"),

    item(5, A::Hear, 1, Switch, "tools.hear", &["Shift+P"], "Hear edits", "Hear notes while editing", "Hear notes as they are drawn, moved and chosen"),
    item(5, A::Sound, 1, Do, "tools.sound", &["Alt+P"], "Hear playhead", "Hear notes under playhead", "Play all notes that lie under the playhead"),
    item(5, A::Scrub, 1, Do, "tools.scrub-right", &["Shift+."], "Scrub right", "Scrub right", "Move the playhead a grid step later and hear what lies there"),
    item(5, A::Scrub, -1, Do, "tools.scrub-left", &["Shift+,"], "Scrub left", "Scrub left", "Move the playhead a grid step earlier and hear what lies there"),
    item(5, A::Ghosts, 1, Switch, "tools.ghosts", &["Shift+G"], "Ghost notes", "Ghost notes", "Show the notes of other tracks faintly behind"),
    item(5, A::GhostTracks, 1, Do, "tools.ghost-tracks", &["Alt+G"], "Ghost tracks", "Choose ghost tracks", "Choose which tracks show their notes behind"),
    item(5, A::Drums, 1, Switch, "tools.drums", &["Shift+B"], "Drum view", "Drum view", "Show a row for every pad of a drum instrument, and hits instead of lengths"),
    item(5, A::Tint, 1, Value, "tools.colors", &[], "Colors", "Color notes by", "Color notes as their clip is, or by channel, pitch class, velocity, or the layer or pad that they play"),
    item(5, A::Legend, 1, Switch, "tools.legend", &[], "Names of colors", "Names of note colors", "Say above the notes what their colors stand for"),
    item(5, A::Behind, 1, Value, "tools.behind", &[], "Sound behind", "Sound behind notes", "Show the wave or the spectrum of audio clips behind the notes, in time with them"),
    item(5, A::BehindTrack, 1, Do, "tools.behind-track", &[], "Sound of", "Choose sound behind notes", "Choose the track whose audio clips lie behind the notes"),
    item(5, A::RowHear, 1, Do, "tools.row-hear", &["Shift+H"], "Hear row", "Hear row", "Play the key or pad of the note cursor's row"),
    item(5, A::RowMute, 1, Do, "tools.row-mute", &["Shift+X"], "Mute row", "Mute row", "Keep all notes on the note cursor's row from playing, or bring them back"),

    item(6, A::Pick(Tool::Pitch), 1, Switch, "tools.pitch-tool", &[], "Pitch pen", "Pitch pen", "Add and drag points of pitch on a chosen note, or glide with Alt from a note to a later one"),
    item(6, A::PitchGrain, 1, Value, "tools.pitch-steps", &[], "Pitch goes to", "Pitch steps", "Drawn pitch goes to notes of the key, to semitones or to cents, on the notes and in the pitch lane"),
    item(6, A::Glide, 1, Do, "tools.glide", &[], "Glide to next note", "Glide to next note", "Let the end of the selected notes slide to the pitch of the note that comes next"),
    item(6, A::GlideLength, 1, Value, "tools.glide-length", &[], "Glide length", "Glide length", "How much of a note, counted from its end, a glide takes"),
    item(6, A::Pick(Tool::Vibrato), 1, Switch, "tools.vibrato-tool", &[], "Vibrato pen", "Vibrato pen", "Drag along a note to let its pitch swing there, or with Alt to make it straight"),
    item(6, A::VibratoRate, 1, Value, "tools.vibrato-rate", &[], "Vibrato rate", "Vibrato rate", "Swings of a drawn vibrato in a second, at the tempo where the clip begins"),
    item(6, A::VibratoDepth, 1, Value, "tools.vibrato-depth", &[], "Vibrato depth", "Vibrato depth", "How far a drawn vibrato goes to either side, in cents"),
    item(6, A::Vibrato, 1, Do, "tools.vibrato", &[], "Write vibrato", "Write vibrato", "Add a vibrato to the selected notes, from the chosen point on or all along"),
    item(6, A::Vibrato, -1, Do, "tools.vibrato-clear", &[], "Straighten pitch", "Straighten pitch", "Draw a straight line of pitch in the selected notes, from the chosen point on or all along"),
    item(6, A::Pick(Tool::Audition), 1, Switch, "tools.audition-tool", &[], "Audition", "Audition tool on the roll", "Sweep a line over notes to hear them for as long as the button is held"),
    item(6, A::InTime, 1, Switch, "tools.audition-time", &[], "Plays on in time", "Audition in time", "Let the audition tool play the clip on from where it is, instead of all notes under it at once"),
    item(6, A::Pick(Tool::Spray), 1, Switch, "tools.spray-tool", &[], "Spray", "Spray tool on the roll", "Drag to scatter notes along the way of the pointer, or with Alt to erase"),
    item(6, A::SprayDensity, 1, Value, "tools.spray-density", &[], "Spray density", "Spray density", "Notes that the spray tool writes in a beat, or copies of clips in a bar"),
    item(6, A::SprayScatter, 1, Value, "tools.spray-time", &[], "Spread in time", "Spray spread in time", "How far sprayed notes and clips stray from their places in time"),
    item(6, A::SpraySpread, 1, Value, "tools.spray-pitch", &[], "Spread in pitch", "Spray spread in pitch", "How far sprayed notes and clips stray up and down, in notes of the key or semitones"),
    item(6, A::SprayLow, 1, Value, "tools.spray-low", &[], "Softest", "Softest sprayed note", "Lowest velocity that the spray tool gives"),
    item(6, A::SprayHigh, 1, Value, "tools.spray-high", &[], "Loudest", "Loudest sprayed note", "Highest velocity that the spray tool gives"),
    item(6, A::SpraySeed, 1, Value, "tools.spray-seed", &[], "Spray seed", "Spray seed", "The same seed and the same stroke always write the same notes"),
];
/// Keys while step input is on: id, keys, the tool, name and description.
#[allow(clippy::type_complexity)]
#[rustfmt::skip]
pub const STEPPING: [(&str, &[&str], Act, i8, &str, &str); 6] = [
    ("steps.rest", &["."], A::Rest, 1, "Rest", "Leave a step empty"),
    ("steps.tie", &["/"], A::Tie, 1, "Tie", "Make the last step, or the chord that is held, longer by a step"),
    ("steps.back", &[",", "Backspace"], A::Back, 1, "Back a step", "Take the last step back"),
    ("steps.shorter", &["["], A::StepLength, -1, "Shorter steps", "Write shorter notes from here on"),
    ("steps.longer", &["]"], A::StepLength, 1, "Longer steps", "Write longer notes from here on"),
    ("steps.end", &["Esc"], A::Steps, 1, "End step input", "Leave step input and keep what was written"),
];

/// Rows of a page.
pub fn rows(page: usize) -> impl Iterator<Item = &'static Item> {
    ITEMS.iter().filter(move |i| i.page == page)
}
/// The row of a tool.
pub fn item_of(act: Act, way: i8) -> Option<&'static Item> {
    let mine = || ITEMS.iter().filter(move |i| i.act == act);
    mine().find(|i| i.way == way).or_else(|| mine().next())
}

impl Roll {
    /// What a row says at its right end.
    pub fn desk_value(&self, act: Act) -> String {
        let t = &self.tools;
        let on = |on: bool| say(if on { "On" } else { "Off" }).to_string();
        let rate = |i: usize| match i <= SLOWEST {
            true => say(RATES[i].1).to_string(),
            false => told!("Roll, {rate_name}", rate_name = rate_name(self.step())),
        };
        match act {
            A::Pick(tool) => on(t.tool == tool),
            A::Brush => on(t.brush),
            A::Ratio => {
                let (a, b) = RATIOS[t.ratio % RATIOS.len()];
                told!("{a}:{b}", a, b)
            }
            A::ChordKind => say(STAMPS[t.chord % STAMPS.len()].name).into(),
            A::Voicing => say(VOICINGS[t.voicing % VOICINGS.len()]).into(),
            A::StrumTime => told!("{strum} ticks", strum = t.strum),
            A::StrumCurve => match t.curve {
                0 => say("Even").into(),
                c => told!("{c:+}", c),
            },
            A::Center => match t.center {
                0 => say("Average").into(),
                v => v.to_string(),
            },
            A::Amount => told!("{amount}%", amount = t.amount),
            A::ReleaseLane => on(t.release),
            A::Grid => rate(t.grid),
            A::Strength => told!("{strength}%", strength = t.strength),
            A::Swing => told!("{swing}%", swing = t.swing),
            A::Window => match t.window {
                0 => say("Nothing").into(),
                w => told!("{w}% of grid", w),
            },
            A::Starts => on(t.starts),
            A::Ends => on(t.ends),
            A::Lengths => on(t.lengths),
            A::Preview => on(t.preview),
            A::Late => told!("{late} ticks", late = t.late),
            A::Loud => told!("±{loud}", loud = t.loud),
            A::Seed => t.seed.to_string(),
            A::Length => rate(t.length),
            A::Root => t
                .here
                .map_or(say("None").into(), |k| k.letter(k.root.into()).into()),
            A::Scale => t.here.map_or(say("None").into(), |k| say(k.scale().short).into()),
            A::Spell => say(match t.here.map(|k| k.spelling) {
                None | Some(key::Spelling::Auto) => "Automatic",
                Some(key::Spelling::Sharps) => "Sharps",
                Some(key::Spelling::Flats) => "Flats",
            })
            .into(),
            A::Shade => on(t.shade),
            A::Fold => {
                let all = Fold::ALL.iter().find(|f| f.0 == t.fold);
                all.map_or("", |f| say(f.1)).into()
            }
            A::InKey => on(t.in_key),
            A::Correct => say(match t.correct {
                None => "Off",
                Some(Pull::Nearest) => "Nearest",
                Some(Pull::Up) => "Up",
                Some(Pull::Down) => "Down",
            })
            .into(),
            A::Steps => on(t.steps.on),
            A::StepLength => rate(t.steps.length),
            A::StepVelocity => match t.steps.velocity {
                0 => say("As played").into(),
                v => v.to_string(),
            },
            A::Hear => on(self.audition),
            A::Ghosts => on(t.ghosted),
            A::GhostTracks => match t.others.len() {
                0 => say("None").into(),
                1 => say("1 track").into(),
                n => told!("{n} tracks", n),
            },
            A::Drums => on(t.drums),
            A::Tint => say(t.look.tint.name()).into(),
            A::Legend => on(t.look.legend),
            A::Behind => say(t.look.behind.kind.name()).into(),
            A::BehindTrack => t.look.behind.track_name(),
            A::PitchGrain => say(t.pen.grain.name()).into(),
            A::GlideLength => told!("{glide}% of the note", glide = t.pen.glide),
            A::VibratoRate => told!("{rate}.{pen} Hz", rate = t.pen.rate / 10, pen = t.pen.rate % 10),
            A::VibratoDepth => told!("{depth} cents", depth = t.pen.depth),
            A::InTime => on(t.in_time),
            A::SprayDensity => told!("{density} in a beat", density = t.spray.density),
            A::SprayScatter => told!("{scatter}%", scatter = t.spray.scatter),
            A::SpraySpread => told!("±{spread}", spread = t.spray.spread),
            A::SprayLow => t.spray.low.to_string(),
            A::SprayHigh => t.spray.high.to_string(),
            A::SpraySeed => t.spray.seed.to_string(),
            _ => String::new(),
        }
    }
    /// The marked row of the page.
    pub fn desk_row(&self) -> Option<&'static Item> {
        rows(self.tools.page).nth(self.tools.row)
    }
    /// Go along the rows, or to another page.
    pub fn desk_walk(&mut self, act: Act, d: i8) {
        let t = &mut self.tools;
        match act {
            Act::Page => {
                t.page = round(t.page, d, PAGES.len());
                (t.row, t.top) = (0, 0);
            }
            _ => t.row = round(t.row, d, rows(t.page).count()),
        }
    }
    /// Keep the marked row in view where there is room for so many.
    pub fn desk_top(&self, room: usize) -> usize {
        let t = &self.tools;
        let count = rows(t.page).count();
        let most = count.saturating_sub(room);
        let low = (t.row + 1).saturating_sub(room);
        t.top.clamp(low.min(t.row), t.row).min(most)
    }
}
fn rate_name(ticks: u32) -> String {
    let known = RATES.iter().find(|r| r.0 == ticks);
    known.map_or_else(|| told!("{ticks} ticks", ticks), |r| say(r.1).into())
}

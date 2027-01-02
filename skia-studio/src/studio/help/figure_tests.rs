// SPDX-License-Identifier: GPL-3.0-or-later
//! Every figure in the help, in digits or as a word, is one of these:
//!
//! - an end, the normal value or a choice of the setting that its line is
//!   about, which is looked up without being named here,
//! - what the program counts, which stands in [`counted`] or in `said` of
//!   `number_tests.rs` and is compared with the program,
//! - or in [`plain`]: an example, a fact about sound or MIDI, or a design that
//!   was compared with the code when it was written down here.
//!
//! The word "two" mostly says that things come in pairs. Where it counts
//! something of the program it stands in [`counted`], and it is not asked for
//! anywhere else. Whoever writes a new figure is told so by the first test.
use super::{
    super::{
        control::{remote, stations},
        displays,
        inspector::spread::Dial,
        midi, strands, sync, tables, timeline,
        roll::feel::Grain,
        touch, wires,
    },
    article::english,
    number_tests::{number, said},
    text::{self, Kind as Mark, Topic},
    things::{Fact, Range, Thing},
    tour,
};
use crate::{
    audio::{
        click,
        io::{self, joint::deck},
        instruments::{percussion, Way, KNOBS, MAX_VOICES, PADS},
        modular,
        modulation::kinds,
        plugins::{live::HANG, twice::Prefer},
        sound::{self, nest, tools::SWEEP, contour, eq, midi_out::control},
        wavetable,
    },
    session::{
        control::SLOTS,
        library::Facet, rig,
        sequence::PPQ,
        stems, stretch,
        takes::{rounds, MAX_TAKES},
        tempo::Bpm,
        Rate, RATE,
    },
};
use std::collections::{BTreeMap, HashSet};

fn facts(id: &str) -> Vec<Fact> {
    let thing = Thing::all().into_iter().find(|t| t.id() == id);
    thing.unwrap_or_else(|| panic!("{id} is gone")).facts()
}
/// How many settings, inputs or outputs of this name a thing has. A `#` in it
/// stands for any number.
fn like(id: &str, mark: Mark, name: &str) -> usize {
    let one = |f: &&Fact| f.mark == mark && text::fits(name, &f.name);
    facts(id).iter().filter(one).count()
}
fn set(id: &str, name: &str) -> usize {
    like(id, Mark::Setting, name)
}
fn range(id: &str, name: &str) -> Range {
    let all = facts(id).into_iter();
    let mut all = all.filter(|f| f.mark == Mark::Setting && f.name == name);
    let fact = all.next().unwrap_or_else(|| panic!("{id} has no {name}"));
    fact.range.unwrap()
}
/// How many choices a setting has, all of them or those with some words.
fn choices(id: &str, name: &str) -> usize {
    range(id, name).names.len()
}
fn named(id: &str, name: &str, part: &str) -> usize {
    let names = range(id, name).names;
    names.iter().filter(|n| n.contains(part)).count()
}
/// The end of a setting as a number, without its unit.
fn high(id: &str, name: &str) -> usize {
    let end = range(id, name).high;
    let end: String = end.chars().take_while(char::is_ascii_digit).collect();
    end.parse().unwrap()
}
/// How many groups of settings a thing has, such as its operators.
fn grouped(id: &str, name: &str) -> usize {
    let facts = facts(id);
    let groups: HashSet<_> = facts.iter().filter_map(|f| f.group.as_deref()).collect();
    groups.into_iter().filter(|g| text::fits(name, g)).count()
}
/// Cents of the steps that drawn pitch goes to, by their name.
fn grain(name: &str) -> usize {
    let all = Grain::ALL.into_iter();
    let one = all.filter(|g| g.name() == name).map(|g| g.step() as usize).next();
    one.unwrap_or_else(|| panic!("no steps of {name}"))
}
type Counted = (&'static str, &'static str, Vec<usize>);

/// What the program counts: the topic, words of it with the figures in them,
/// and what the program says these are, in their order.
fn counted() -> Vec<Counted> {
    let voices = MAX_VOICES;
    let bands = eq::ALL;
    let point = contour::POINTS;
    let pads = *midi::PAD_KEYS.start() as usize..=*midi::PAD_KEYS.end() as usize;
    let ports = sync::net::PORTS;
    vec![
        (
            "page.files-out",
            "48,000 samples in a second and 32 bits",
            vec![RATE as usize, 8 * std::mem::size_of::<f32>()],
        ),
        (
            "page.project",
            "six rates, from 44,100 to 192,000 samples in a second",
            {
                let all = Rate::ALL.map(|r| r.hz() as usize);
                vec![all.len(), all[0], all[all.len() - 1]]
            },
        ),
        ("page.start", "sample rate other than 48 kHz", vec![RATE as usize / 1000]),
        ("page.project", "A new project has 48 kHz", vec![RATE as usize / 1000]),
        ("page.project", "at another rate than 48 kHz", vec![RATE as usize / 1000]),
        ("page.project", "mean those of 48 kHz in every project", vec![RATE as usize / 1000]),
        ("panel.browser-filters", "Ten columns", vec![Facet::ALL.len()]),
        ("container.Corners", "Four instruments", vec![nest::corners(0., 0., false).len()]),
        ("container.Corners", "All four play", vec![nest::corners(0., 0., false).len()]),
        (
            "container.Corners",
            "of the four corners",
            vec![nest::corners(0., 0., false).len()],
        ),
        ("page.stations", "five of them for common", vec![stations::SHIPPED.len()]),
        (
            "device.Eq",
            "Three bands",
            vec![set("device.Eq", "Low gain") + set("device.Eq", "Peak gain") + set("device.Eq", "High gain")],
        ),
        ("device.Eq", "with sixteen bands", vec![bands]),
        ("device.Phaser", "Deep twelve has twelve stages", vec![12, 12]),
        ("device.EqPlus", "Sixteen bands", vec![bands]),
        ("device.EqPlus", "Two more shapes", vec![choices("device.EqPlus", "1 Shape") - 1]),
        ("device.EqPlus", "200% doubles", vec![high("device.EqPlus", "Scale")]),
        ("device.CompPlus", "five characters", vec![choices("device.CompPlus", "Character")]),
        (
            "device.Multiband",
            "three or four bands",
            vec![3, choices("device.Multiband", "Bands") + 2],
        ),
        (
            "device.Convolver",
            "Seventeen spaces",
            vec![choices("device.Convolver", "Impulse") + choices("device.Convolver", "Space") - 2],
        ),
        ("device.Convolver", "Nine more spaces", vec![choices("device.Convolver", "Space") - 1]),
        ("device.FourTap", "Four echoes", vec![set("device.FourTap", "# Time")]),
        ("device.FourTap", "the four lengths", vec![set("device.FourTap", "# Length")]),
        ("device.FourTap", "all four taps", vec![set("device.FourTap", "# Time")]),
        ("device.Resonator", "Six tuned", vec![set("device.Resonator", "# Pitch")]),
        ("device.Resonator", "the six pitches", vec![set("device.Resonator", "# Pitch")]),
        ("device.Saturator", "six curves", vec![choices("device.Saturator", "Curve")]),
        (
            "device.Isolator",
            "Three bands",
            vec![set("device.Isolator", "Low") + set("device.Isolator", "Mid") + set("device.Isolator", "High")],
        ),
        ("device.Nudge", "three amounts", vec![choices("device.Nudge", "Move by")]),
        ("device.FilterPair", "Two filters", vec![set("device.FilterPair", "# Cutoff")]),
        ("device.FilterPair", "six shapes", vec![choices("device.FilterPair", "Shaper") - 1]),
        ("device.FilterPair", "the two folds", vec![named("device.FilterPair", "Shaper", "old")]),
        (
            "device.FilterPair",
            "of three rougher",
            vec![choices("device.FilterPair", "1 Character") - 1],
        ),
        ("device.Ladder", "six shapes", vec![choices("device.Ladder", "Shaper") - 1]),
        ("device.Ladder", "the two folds", vec![named("device.Ladder", "Shaper", "old")]),
        ("device.Contour", "with 32 points", vec![point]),
        ("device.Contour", "two curves", vec![set("device.Contour", "# Point #") / point]),
        ("device.Contour", "four groups of eight belong", vec![point / 8, 8]),
        ("device.Contour", "the last four", vec![point / 8]),
        ("device.FreqSplit", "four to eight bands", vec![4, high("device.FreqSplit", "Chains")]),
        ("device.MidiControl", "with eight knobs", vec![control::SLOTS]),
        ("device.MidiControl", "up to 119 and", vec![control::CONTROLLERS.into()]),
        ("device.MidiControl", "up to 31;", vec![control::PAIRS.into()]),
        ("device.MidiProgram", "from 1 to 128", vec![1, high("device.MidiProgram", "Program")]),
        ("device.MidiSong", "the first eight", vec![8]),
        (
            "device.Clipper",
            "all three into",
            vec![set("device.Clipper", "Low ceiling") + set("device.Clipper", "Mid ceiling") + set("device.Clipper", "High ceiling")],
        ),
        (
            "device.Mids",
            "Three broad",
            vec![set("device.Mids", "Low boost") + set("device.Mids", "Dip") + set("device.Mids", "High boost")],
        ),
        ("device.Corners", "Four chains", vec![nest::corners(0., 0., false).len()]),
        ("device.Corners", "the four corners", vec![nest::corners(0., 0., false).len()]),
        ("device.MidSide", "Two chains", vec![2]),
        ("device.LeftRight", "Two chains", vec![2]),
        ("drum.classic", "the four knobs", vec![KNOBS[0].len()]),
        ("drum.burst-clap", "from two to six", vec![2, 6]),
        ("drum.fm-clap", "from two to six", vec![2, 6]),
        ("page.lanes", "Seven tools", vec![strands::Tool::ALL.len()]),
        (
            "page.launcher",
            "the keys 36 to 51",
            vec![pads.clone().min().unwrap(), pads.max().unwrap()],
        ),
        ("panel.ring", "Eight actions around", vec![touch::ring::AROUND]),
        ("panel.ring", "eight more behind", vec![touch::ring::PLACES - touch::ring::AROUND]),
        (
            "shared.stack",
            "to sixteen",
            vec![high("instrument.Polysynth", "Stacked voices")],
        ),
        ("instrument.Polysynth", "Two oscillators", vec![2]),
        ("instrument.Fm", "Four sine waves", vec![grouped("instrument.Fm", "Operator #")]),
        ("instrument.Phase", "Four operators", vec![grouped("instrument.Phase", "Operator #")]),
        (
            "instrument.Organ",
            "Nine drawbars",
            vec![facts("instrument.Organ").iter().filter(|f| f.name.ends_with('\'')).count()],
        ),
        ("instrument.Sampler", "six ways", vec![Way::ALL.len()]),
        ("instrument.Drums", "128 pads in eight banks", vec![PADS, PADS / 16]),
        ("container.Pads", "Each of the 128 pads", vec![*rig::Kind::Pads.room().end()]),
        ("instrument.Drums", "The six knobs", vec![percussion::knobs(1).len()]),
        ("instrument.Drum", "the six knobs", vec![percussion::knobs(1).len()]),
        ("modulator.Lfo", "every 16 frames", vec![crate::audio::automation::TICK as usize]),
        ("modulator.Path", "120 beats", vec![120]),
        ("modulator.Scan", "eight sets", vec![kinds::SETS.len()]),
        ("modulator.Blend", "four or eight values", vec![4, kinds::CORNERS]),
        ("modulator.Blend", "Four or eight of them", vec![4, kinds::CORNERS]),
        ("modulator.Reshape", "beyond the 32 of", vec![kinds::FEW]),
        ("modulator.Global", "of eight knobs", vec![kinds::KNOBS]),
        (
            "modulator.Stack",
            "all twelve",
            vec![choices("modulator.Stack", "Spread") + choices("modulator.Stack", "More spreads") - 1],
        ),
        ("modulator.Stack", "the last nine", vec![choices("modulator.Stack", "More spreads") - 1]),
        ("modulator.Stack", "the first 32", vec![kinds::FEW]),
        (
            "modulator.Slice",
            "Three numbers",
            vec![like("modulator.Slice", Mark::Output, "Value #")],
        ),
        ("modulator.Formula", "all six", vec![6]),
        ("module.Oscillator", "four shapes", vec![choices("module.Oscillator", "Shape")]),
        ("module.Filter", "four modes", vec![choices("module.Filter", "Mode")]),
        ("module.Mixer", "four sounds", vec![like("module.Mixer", Mark::Input, "In #")]),
        ("module.Mixer", "All four", vec![like("module.Mixer", Mark::Input, "In #")]),
        ("module.Mixer8", "All eight", vec![like("module.Mixer8", Mark::Input, "In #")]),
        ("module.Mixer2", "for two oscillators", vec![like("module.Mixer2", Mark::Input, "In #")]),
        ("module.Drive", "three curves", vec![choices("module.Drive", "Shape")]),
        ("module.Math", "the five sums", vec![choices("module.Math", "Do")]),
        ("module.Sub", "Three more waves", vec![choices("module.Sub", "More shapes") - 1]),
        ("module.Colour", "five colors", vec![choices("module.Colour", "Colour")]),
        ("page.modular", "room for 256 texts", vec![modular::MAX_REMARKS]),
        ("module.Sample", "twenty seconds", vec![modular::many::MAX_NUMBERS / 2 / 48000]),
        (
            "module.Svf",
            "four outputs",
            vec![facts("module.Svf").iter().filter(|f| f.mark == Mark::Output).count()],
        ),
        ("module.Vowel", "five singers", vec![choices("module.Vowel", "Voice")]),
        (
            "module.Vowel",
            "22 spoken vowels, ten English and twelve Dutch",
            vec![choices("module.Vowel", "To vowel"), named("module.Vowel", "To vowel", "Eng."), named("module.Vowel", "To vowel", "Dutch")],
        ),
        ("module.Vowel", "the five sung", vec![high("module.Vowel", "Vowel") + 1]),
        ("module.Shape", "five curves", vec![choices("module.Shape", "Curve")]),
        ("module.Route", "of eight places", vec![like("module.Route", Mark::Output, "Out #")]),
        ("module.Relation", "six ways", vec![choices("module.Relation", "Is")]),
        ("module.Trio", "Three waves", vec![3]),
        ("module.PoleMix", "in fifteen ways", vec![choices("module.PoleMix", "Mode")]),
        ("module.Character", "Five kinds", vec![choices("module.Character", "Colour")]),
        ("module.Drawn*", "beyond the sixteen", vec![modular::FEW]),
        (
            "module.ThreeBands",
            "three bands",
            vec![facts("module.ThreeBands").iter().filter(|f| f.mark == Mark::Output).count()],
        ),
        (
            "notefx.Arpeggiator",
            "another twelve ways",
            vec![choices("notefx.Arpeggiator", "More orders") - 1],
        ),
        ("notefx.Layer", "four limits", vec![4]),
        ("page.container", "four limits", vec![4]),
        ("page.audio", "eight parts", vec![wires::Face::ALL.len()]),
        ("page.audio-device", "between three ways", vec![io::Kind::ALL.len()]),
        ("page.audio-set", "Ten seconds after the start", vec![deck::SETTLED as usize]),
        ("page.audio-check", "for five seconds", vec![io::silent::SECONDS as usize]),
        ("page.cue", "between five sounds", vec![click::Sound::ALL.len()]),
        (
            "page.bounce",
            "30 seconds at most",
            vec![(crate::audio::bounce::CEILING / u64::from(RATE)) as usize],
        ),
        ("page.time", "four stored", vec![timeline::STORED]),
        (
            "page.tempo",
            "from 20 to 666",
            vec![Bpm::MIN.f64() as usize, Bpm::MAX.f64() as usize],
        ),
        ("page.sampler", "three values of its own, “Value 1” to “Value 3”", vec![3, 1, 3]),
        ("guide.pictures", "its three values", vec![3]),
        ("guide.pictures", "“Value 1” to “Value 3”", vec![1, 3]),
        ("page.pads", "banks of sixteen", vec![16]),
        ("panel.curves", "at its 32 places", vec![point]),
        ("panel.colors", "of which there are 12", vec![super::super::colors::FIXED]),
        ("panel.colors", "change it by 10", vec![super::super::colors::COARSE as usize]),
        ("panel.wavetable", "its first 128 harmonics", vec![wavetable::sheet::BARS]),
        ("panel.wavetable", "know 64 places", vec![tables::SPOTS]),
        ("panel.wavetable", "does at 55 Hz", vec![wavetable::LOWEST as usize]),
        ("guide.wavetables", "cycles of 2048 samples", vec![wavetable::sheet::SIZE]),
        ("panel.wavetable", "are 74 tables", vec![wavetable::supply::ALL.len()]),
        (
            "guide.wavetables",
            "has 16 to 8,192 samples",
            vec![wavetable::SHORTEST, wavetable::LONGEST],
        ),
        ("page.remotes", "Eight knobs", vec![SLOTS]),
        ("page.remotes", "to eight knobs", vec![SLOTS]),
        ("page.remotes", "four sorts", vec![remote::levels::Level::ALL.len()]),
        ("page.plugins", "about two seconds", vec![HANG.as_secs() as usize]),
        ("page.plugins", "three choices", vec![Prefer::ALL.len()]),
        ("page.instruments", "and 64 voices of its own", vec![voices]),
        ("page.sync", "36420 to 36427", vec![ports.start.into(), usize::from(ports.end) - 1]),
        ("page.sync-midi", "next four", vec![sync::page::midi::ROWS]),
        (
            "page.expression",
            "steps of 50, 10 or 1 cent",
            vec![grain("50 cents"), grain("10 cents"), grain("1 cent")],
        ),
        ("page.launcher", "three times at most", vec![rounds::MARKS.into()]),
        ("panel.take-lanes", "one, two or three marks", vec![1, 2, rounds::MARKS.into()]),
        ("panel.take-lanes", "at most 512 of them", vec![MAX_TAKES]),
        ("page.mixer-remotes", "Eight controls", vec![SLOTS]),
        ("page.mixer-remotes", "with eight knobs", vec![SLOTS]),
        ("page.mixer-remotes", "the eight knobs of the program", vec![SLOTS]),
        ("page.mixer-remotes", "the eight knobs go", vec![SLOTS]),
        ("page.mixer-remotes", "room for all eight", vec![SLOTS]),
        ("page.stretch-modes", "nine ways", vec![stretch::Mode::ALL.len()]),
        ("page.relative", "three automation curves", vec![3]),
        ("tour.welcome", "twelve steps", vec![tour::count() - 1]),
        ("page.displays", "Seven are built in", vec![displays::BUILT_IN.len()]),
        (
            "page.displays",
            "Three profiles are for two",
            vec![displays::BUILT_IN.iter().filter(|p| p.0.starts_with("dual")).count(), 2],
        ),
        ("guide.stems", "With five", vec![stems::Ways::Five.stems().len()]),
        ("guide.stems", "about three times", vec![3]),
        ("device.HarmonicSplit", "With three", vec![choices("device.HarmonicSplit", "Parts") + 1]),
        ("device.LoudSplit", "With three", vec![choices("device.LoudSplit", "Parts") + 1]),
        ("device.EqPlus", "The first eight wait", vec![eq::BANDS]),
        ("device.Tone", "in ten seconds", vec![SWEEP as usize]),
        ("page.note-detail", "has 480 ticks", vec![PPQ as usize]),
        ("modulator.Select", "if three or more", vec![3]),
        ("module.Transport", "at zero after 256", vec![256]),
        ("panel.histograms", "Three controls", vec![Dial::ALL.len()]),
        ("panel.histograms", "all three numbers", vec![Dial::ALL.len()]),
        ("page.sampler", "which of the three", vec![3]),
        ("guide.window", "Three layouts", vec![3]),
    ]
}

/// Figures that no table of the program holds, with the reason. A topic that
/// ends in `*` stands for all that begin so.
fn plain() -> Vec<(&'static str, &'static [(&'static str, &'static str)])> {
    vec![
        (
            "Two things make a pair, or many are meant and none are counted.",
            &[
                ("*", "hundred hertz"),
                ("page.follow", "in six of ten cases"),
                ("page.step-rows", "about two of five of them"),
                ("notefx.Reflect", "shows two notes"),
                ("guide.fingers", "in all three"),
                ("page.keys", "for ten fingers"),
                ("guide.sounds", "two or three words"),
                ("device.Convolver", "takes twice"),
            ],
        ),
        (
            "An example or advice, whose numbers the reader changes.",
            &[
                ("guide.controller", "CC 20 with"),
                ("guide.controller", "only 1 and 127, or 65 and 63"),
                ("guide.controller", "knob volume[4] cc 20"),
                ("guide.controller", "button silence[4] note 35"),
                ("guide.controller", "button go note 48"),
                ("guide.controller", "four knobs for the volumes of four tracks"),
                ("guide.controller", "counts from 1 to"),
                ("guide.controller", "CC 21 to 24"),
                ("guide.controller", "window.pages = 2"),
                ("guide.export-files", "always 01"),
                ("guide.tempo", "such as 96 or 124.5"),
                ("guide.tempo", "Type 7/8"),
                ("page.time", "the 8 in 7/8"),
                ("page.tempo", "such as 7/8"),
                ("panel.text", "-6 dB, 20 ms or 5.2.1"),
                ("panel.colors", "change it by one"),
                ("panel.colors", "from 0 to 359 degrees"),
                ("panel.colors", "at 0, green at 120 and blue at 240"),
                ("panel.colors", "from 0 to 100 percent"),
                ("panel.colors", "six digits after a #"),
                ("panel.histograms", "such as 80, 50%, 5"),
                ("panel.histograms", "pan 20 or length 240"),
                ("page.follow", "With 60 percent"),
                ("guide.screen-reader", "1.2 kilohertz"),
                ("page.automation-clips", "under four bars"),
                ("module.DrawnPhase", "over eight bars"),
                ("panel.slot-automation", "over eight bars"),
                ("panel.patterns", "such as Bass notes 2"),
                ("panel.patterns", "called Bass automation 1"),
                ("page.launcher", "for example 3 of 4"),
                ("module.PhaseRate", "Three over four gives three cycles for every four"),
                ("module.Turns", "Four envelopes on four outputs"),
                ("page.event-operators", "every thirty-second note"),
                ("modulator.Formula", "set the cube to 1 and the rest to 0"),
                ("modulator.Formula", "for five even folds try 0, 5, 0, -20, 0, 16"),
                ("module.Add", "from -1 to 1 runs from 0 to 2"),
                ("device.Flanger", "then, and Mix at 50% makes them"),
                ("device.Phaser", "then, and Mix at 50% makes them"),
                ("device.Phaser", "best with Mix at 50%"),
                ("insert.Delay", "and the next. 0.5 is an eighth"),
                ("guide.wavetables", "other. Most have 2048 or 256 samples"),
                ("guide.wavetables", "Most have 2048 or 256 samples in"),
                ("guide.wavetables", "rows of 2048 or 256 samples come first"),
                ("panel.wavetable", "both from 0 to 1"),
                ("panel.wavetable", "as c goes from 0 to 1"),
                ("panel.wavetable", "pow take two values, mix and clamp take three"),
                // Measured in wavetable/made_tests.rs at every rate.
                ("guide.wavetables", "more than 80 dB below it"),
                ("guide.screens", "For three screens"),
                ("page.cue", "1 for the first sound"),
                ("page.cue", "In a bar of six, 1.+.+. makes three pairs"),
            ],
        ),
        (
            "A fact about sound, numbers or MIDI, or the ends of a signal.",
            &[
                (
                    "container.Selector",
                    "128 stands for pressure, 129 for pitch bend, and 130 for program",
                ),
                ("notefx.Selector", "128 is pressure, 129 pitch bend and 130 the program"),
                ("page.stations", "With the grid of 64 pads, press"),
                ("device.Compressor", "How strongly. At 4:1 a peak four"),
                ("device.Compressor", "At 4:1 a peak four decibels over"),
                ("device.RingMod", "sine. Below about 20 Hz you hear"),
                ("device.CompPlus", "top each of the three has a third"),
                ("device.CompPlus", "taken away. At 50% it is 2:1"),
                ("device.CompPlus", "away. At 50% it is 2:1, at 100% the"),
                ("device.Contour", "32 points from 20 Hz to 20 kHz"),
                ("device.Contour", "from 20 Hz to 20 kHz. There"),
                ("device.Contour", "octave around 1 kHz"),
                ("device.VoltClock", "sequencers want 1, 2, 4 or 24"),
                ("device.VoltClock", "want 1, 2, 4 or 24"),
                ("device.MidiControl", "controller has 128 steps. A 14-bit"),
                ("device.MidiControl", "the middle at 50%"),
                ("device.MidiProgram", "gear counts from 0; choose one"),
                ("device.MidiProgram", "Controller 32 of the bank"),
                ("device.MidiClock", "page, always has 24 ticks in a"),
                ("device.Blur", "cloud is. Around ten milliseconds"),
                ("device.Blur", "soft, above a hundred it becomes"),
                ("page.velocity", "is played, from 1 to 127. What"),
                ("page.velocity", "played, from 1 to 127. What that"),
                ("modulator.Pitches", "Gives each of the twelve note names"),
                ("modulator.Stack", "Equal steps from -1 for the first"),
                ("modulator.Stack", "first voice to 1 for the last"),
                ("modulator.Stack", "Exponent: above 1 most voices"),
                ("modulator.Stack", "middle, below 1 they crowd"),
                ("modulator.Stack", "Powers bends. At 1 it is the"),
                ("modulator.Formula", "input goes from -1 to 1, or only"),
                ("modulator.Formula", "goes from -1 to 1, or only from"),
                ("modulator.Formula", "zero, down to -1. Unipolar"),
                ("shared.module", "the cycle, from 0 to 1"),
                ("shared.module", "cycle, from 0 to 1"),
                ("shared.module", "and growls. At 1 the frequency"),
                ("shared.module", "in octaves: at 1 it doubles"),
                ("shared.sequence", "the steps from 0 to 1. Unpatched"),
                ("shared.sequence", "steps from 0 to 1. Unpatched"),
                ("module.Note", "was struck, from 0 to 1"),
                ("module.Note", "struck, from 0 to 1"),
                ("module.Filter", "Raises the Q; at 1 it doubles"),
                ("module.Amp", "gain input is at 1"),
                ("module.Quantize", "count in octaves, twelve steps give"),
                ("module.Quantize", "steps between 0 and 1"),
                ("module.Phasor", "Rises from 0 to 1 in each"),
                ("module.Phasor", "Rises from 0 to 1 in each cycle"),
                ("module.Slope", "takes to climb by 1"),
                ("module.Slope", "takes to drop by 1"),
                ("module.Vowel", "the vowel; each 1 is one letter"),
                ("module.Vowel", "to Morph, and 1 is the whole"),
                ("module.Select", "the number, so 1 is the next"),
                ("module.Route", "the number, so 1 is the next"),
                ("module.Exponent", "into a factor: 1 becomes 2"),
                ("module.Exponent", "factor: 1 becomes 2 and 2 becomes"),
                ("module.Exponent", "becomes 2 and 2 becomes 4"),
                ("module.Exponent", "and 2 becomes 4. Use it to"),
                ("module.SineOf", "the cycle, where 1 is a whole"),
                ("module.SineOf", "The sine, from -1 to 1"),
                ("module.SineOf", "sine, from -1 to 1"),
                ("module.TanhOf", "softly between -1 and 1. Small"),
                ("module.TanhOf", "between -1 and 1. Small values"),
                ("module.Counter", "first pulse gives 0"),
                ("module.PhaseWindow", "opening, from 0 to 1"),
                ("module.PhaseSplit", "Runs from 0 to 1 while"),
                ("module.PhaseSplit", "Runs from 0 to 1 while this"),
                ("module.SideGains", "left gain, where 1 is full level"),
                ("module.SideGains", "right gain, where 1 is full level"),
                ("module.StackGate", "number, counted from 1. The switches"),
                ("module.DbValue", "factor, which is 1 at zero decibels"),
                ("module.Bender", "signal lies between 0 and 1 or on"),
                ("module.Bender", "between 0 and 1 or on both"),
                ("module.Bender", "both sides of 0"),
                ("module.SCurve", "signal lies between 0 and 1 or on"),
                ("module.SCurve", "between 0 and 1 or on both"),
                ("module.SCurve", "both sides of 0"),
                ("module.DbRange", "when the input is 0"),
                ("module.DbRange", "when the input is 1"),
                ("module.PitchSum", "semitones a value of 1 stands for"),
                ("module.PitchSum", "for a value of 1 at this input"),
                ("module.Reciprocal", "share of one: 2 becomes a"),
                ("module.Reciprocal", "a half becomes 2"),
                ("module.SignOf", "1 above zero"),
                ("module.SignOf", "1 above zero, -1 below and"),
                ("module.SignOf", "zero, -1 below and 0 at zero"),
                ("module.ExpBase", "Raises 2, e or 10 to"),
                ("module.ExpBase", "Raises 2, e or 10 to the power"),
                ("module.ExpBase", "comes in. With 2 it turns octaves"),
                ("module.ToDb", "a level, where 1 is full, into"),
                ("module.ToDb", "level as a factor, 1 for full"),
                ("module.FromDb", "The level, 1 at zero decibels"),
                ("module.WholePower", "With a power of 2, an envelope"),
                ("module.Root", "the square root, 3 the cube root"),
                ("module.NoteGain", "The factor, 1 for a note"),
                ("module.NoteIn", "channel, counted from 1"),
                ("module.ControlOut", "Whether it reads 0 to 1 or both"),
                ("module.ControlOut", "it reads 0 to 1 or both sides"),
                ("module.ControlOut", "both sides of 0"),
                ("module.ValueOut", "both sides of 0 or above it"),
                ("module.GearOut", "a cable it is 1"),
                ("module.VoltsIn", "voltage as a number, 1 at the most"),
                ("module.VoltsOut", "that the number 1 becomes, as"),
                ("module.Tuner", "needle for up to fifty cents to either"),
                ("module.Tuner", "nearest note. One is fifty cents too"),
                ("module.ScaleSteps", "note that is step 0"),
                ("module.ScaleSteps", "way from 0 or -1 up to 1 into"),
                ("module.ScaleSteps", "0 or -1 up to 1 into equal"),
                ("module.ScaleSteps", "the step, from 0 for the root"),
                ("module.RootKey", "of keys, from 1"),
                ("module.Sixteen", "the gain. One is 24 decibels"),
                ("notefx.Arpeggiator", "the step. Above 100% notes overlap"),
                ("notefx.Chord", "so a third is 2"),
                ("notefx.Echo", "In semitones, twelve climbs in"),
                ("notefx.NoteMap", "Gives each of the twelve notes another"),
                ("notefx.Retune", "old tunings, set twelve values yourself"),
                ("page.engine", "it lasts. Above 100 percent there"),
                ("page.export", "Dither belongs to 16-bit and 24-bit"),
                ("page.export", "to 16-bit and 24-bit files"),
                ("panel.histograms", "their centre. 100% is what it"),
                ("panel.histograms", "is what it was, 0% makes all"),
                ("panel.histograms", "and more than 100% moves them"),
                ("page.mixer", "right-click it for 0 dB. The number"),
                ("page.mixer", "level went over 0 dB; a click"),
                ("page.mixer", "some room below 0 dB on the"),
                ("guide.stem-types", "sets it to 0 dB"),
                ("guide.stems-view", "stays as well. At 0 dB it does"),
                ("guide.fade-out", "the fade begins, at 0 dB. Click"),
                ("tour.mixer", "click sets it to 0 dB"),
                ("page.mixer-meters", "a peak went over 0 dB"),
                ("page.mixer-meters", "with 0 where the level is 20 dB below full scale, and +20 at"),
                ("page.mixer-meters", "of the last three seconds in LUFS"),
                ("page.mixer-meters", "begins after three seconds of"),
            ],
        ),
        (
            "How a design is built, compared with its code when this was written.",
            &[
                ("guide.devices-inside", "0.4 ms for devices of this program and 5.4 ms"),
                ("guide.devices-inside", "Hardware needs 176 ms and"),
                ("guide.devices-inside", "at 0 dBFS or below"),
                // The next test compares them as well.
                ("guide.devices-inside", "about 250 ms in the reverb and about 376 ms in"),
                ("guide.devices-inside", "takes 1 dB away makes the room die away by up to 0.9 dB more"),
                ("guide.devices-inside", "takes away everything by up to 4.6 dB"),
                // The tests of the laws and of the true peak hold these.
                ("page.mixer-meters", "from -54 dB to +6 dB"),
                ("page.mixer-meters", "Even, down to -90"),
                ("page.mixer-meters", "half of the height for the 26 dB from -20 to +6"),
                ("page.mixer-meters", "Zero at -20 dB: from -60 dB up"),
                ("page.mixer-meters", "worked out four times as densely"),
                ("page.mixer-meters", "a steady tone below 20 kHz"),
                ("page.mixer-meters", "Four columns stand beside"),
                ("page.mixer-meters", "every 6 dB down to 24 dB"),
                ("page.mixer-devices", "a line for every 6 dB"),
                ("panel.slot-automation", "four bars long"),
                // The next test compares this one.
                ("page.audio-set", "within 0.1 milliseconds"),
                ("page.stations", "The script for eight knobs turns"),
                ("guide.controller", "“Script”. The eight knobs are"),
                ("guide.controller", "follow, so the same eight work at any"),
                ("device.Chorus", "voices. Ensemble has three voices close"),
                ("device.Chorus", "side. Drift has four voices that"),
                ("device.Phaser", "Stages says. Soft four has four stages"),
                ("device.Phaser", "Soft four has four stages near"),
                ("device.Phaser", "feedback. Lamp has four stages far"),
                ("device.EqPlus", "turn for every twelve decibels of"),
                ("device.Convolver", "file. A file with four channels is"),
                ("device.Convolver", "Cistern goes on for eight seconds. Forest"),
                ("device.FilterPair", "snarls. Ripple has four peaks below"),
                ("device.Ladder", "resonant filter of four stages in"),
                ("device.FreqSplit", "High and Band 5. Like those"),
                ("device.FreqSplit", "chain again. Cross 1 and Cross"),
                ("device.FreqSplit", "Cross 1 and Cross 3 are then the"),
                ("device.FreqSplit", "border and Cross 2 is the middle"),
                ("insert.Filter", "the cutoff, by 12 dB for every"),
                ("drum.clap", "the older set: three quick bursts"),
                ("drum.low-tom", "deepest of the three toms. The"),
                ("drum.low-tom", "three toms. The three share their"),
                ("drum.mid-tom", "theirs so that the three sound like"),
                ("drum.high-tom", "highest of the three toms, with"),
                ("drum.struck-tube", "or a tube with five ringing modes"),
                ("drum.two-band-clap", "that is charged three times in a"),
                ("drum.struck-cowbell", "Five ringing modes"),
                ("drum.struck-cowbell", "Loudness of the three high rings"),
                ("drum.bridge-tom", "rounder than the three other toms"),
                ("drum.rod-closed-hat", "Hiss through five filters that"),
                ("drum.fm-closed-hat", "Three pairs of high"),
                ("drum.split-cymbal", "Six square tones"),
                ("shared.analog", "Starts oscillator 2 over with"),
                ("shared.analog", "of oscillator 1. Tune the"),
                ("shared.deeper", "only oscillator 1 is heard"),
                ("shared.deeper", "gives oscillator 1, the sub tone"),
                ("instrument.Parts", "Wave blend mixes three waves, Warped"),
                ("instrument.Parts", "lies under the three sharp peaks"),
                ("instrument.Organ", "pipe. Each step is 3 decibels"),
                ("instrument.Sampler", "has steps and twelve bits, Gritty"),
                ("modulator.Follower", "nearly reaches three times over"),
                ("modulator.Follower", "down, in the same three shapes with"),
                ("modulator.Mix", "movement for Level 1"),
                ("modulator.Mix", "movement for Level 2"),
                ("modulator.Mix", "movement for Level 3"),
                ("modulator.Mix", "movement for Level 4"),
                ("modulator.Stack", "picture shows eight stacked voices"),
                ("module.Ladder", "Four stages in"),
                ("module.Vowel", "Four peaks placed"),
                ("module.Vowel", "place, and the four settings behind"),
                ("module.Duo", "each other at four times the"),
                ("module.PoleMix", "Mixes the four stages of"),
                ("module.Nodes", "low-pass with three ringing peaks"),
                ("module.Peaks", "gentle filter with three sharp peaks"),
                ("module.DrawnShape", "Works at four times the"),
                ("module.Character", "Works at four times the"),
                ("module.Fizz", "bright low-pass of 12 decibels an"),
                ("module.Ripple", "low-pass with four peaks and"),
                ("module.Ripple", "four peaks and four dips below"),
                ("page.display-system", "pixels counts as 200%, and any"),
                ("page.display-system", "and any other as 100%"),
                ("page.cue", "plays both: at 0 you hear the"),
                ("page.cue", "alone there, at 100 the cue alone"),
                ("page.cue", "alone, and at 50 both. “Metronome”"),
            ],
        ),
    ]
}

/// The figures of a text with the places where they stand. A minus belongs to
/// its figure, and a figure such as 7/8 is two.
fn figures(text: &str) -> Vec<(std::ops::Range<usize>, String)> {
    let mut out = vec![];
    let letter = |c: char| c.is_alphanumeric() || c == '-';
    let mut at = 0;
    while let Some(c) = text[at..].chars().next() {
        let before = text[..at].chars().next_back();
        let inside = before.is_some_and(|b| b.is_alphanumeric() || b == '.');
        let rest = &text[at..];
        let minus = usize::from(rest.starts_with('-'));
        let digits = rest[minus..].starts_with(|c: char| c.is_ascii_digit());
        let len = if inside || !(digits || c.is_alphabetic()) {
            0
        } else if digits {
            let end = rest[minus..].find(|c: char| !c.is_ascii_digit() && !",.:".contains(c));
            let whole = &rest[..end.map_or(rest.len(), |e| e + minus)];
            whole.trim_end_matches([',', '.', ':']).len()
        } else {
            let end = rest.find(|c| !letter(c)).unwrap_or(rest.len());
            let word = rest[..end].to_lowercase();
            if amount(&word).is_some_and(|n| n > 2.) {
                end
            } else {
                0
            }
        };
        if len > 0 {
            out.push((at..at + len, text[at..at + len].to_lowercase()));
        }
        // On to the next word, or past this figure.
        at += len.max(c.len_utf8());
    }
    out
}
/// What a figure says, without its sign.
fn amount(word: &str) -> Option<f64> {
    let more = [
        ("twenty", 20.),
        ("thirty", 30.),
        ("forty", 40.),
        ("fifty", 50.),
        ("sixty", 60.),
        ("sixty-four", 64.),
        ("hundred", 100.),
        ("thousand", 1000.),
        ("million", 1e6),
    ];
    let known = more.iter().find(|m| m.0 == word).map(|m| m.1);
    let word = word.trim_start_matches('-').replace(',', "");
    known
        .or_else(|| word.parse().ok())
        .or_else(|| number(&word).map(|n| n as f64))
}
/// Where `part` stands in a text.
fn places<'a>(text: &'a str, part: &'a str) -> impl Iterator<Item = std::ops::Range<usize>> + 'a {
    text.match_indices(part).map(|(at, s)| at..at + s.len())
}
/// The words that a reader sees: links by their words, commands left out.
fn seen(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find(['[', '<']) {
        out.push_str(&rest[..at]);
        let shut = if rest[at..].starts_with('[') { ']' } else { '>' };
        let Some(end) = rest[at..].find(shut).map(|e| at + e) else {
            break;
        };
        let inner = &rest[at + 1..end];
        match (shut, inner.split_once('|')) {
            (']', Some((_, words))) => out.push_str(words),
            (']', None) => out.push_str(&rest[at..=end]),
            _ => out.push_str("<>"),
        }
        rest = &rest[end + 1..];
    }
    out + rest
}
/// The reference is written by the program from the tables and limits that it
/// goes by itself, and the words of the pages have places for numbers.
const MADE: [&str; 6] = [
    "guide.addresses",
    "guide.command-ids",
    "guide.places",
    "guide.script-functions",
    "guide.script-language",
    "words",
];
/// Every text of the help with its topic, and the names of the settings that
/// it is about.
pub(super) fn texts() -> Vec<(&'static Topic, &'static [String], String)> {
    let mut out = vec![];
    let all = english().topics().chain(english().shared().map(|s| s.1));
    for t in all.filter(|t| !MADE.contains(&&*t.id)) {
        let all = t.words().count() - t.rows.len();
        out.extend(t.words().take(all).map(|w| (t, &[][..], seen(w))));
        for r in &t.rows {
            let names = if r.kind == Mark::Setting { &r.names[..] } else { &[] };
            out.push((t, names, seen(&r.text)));
        }
    }
    out
}
pub(super) fn on(pattern: &str, id: &str) -> bool {
    match pattern.strip_suffix('*') {
        Some(start) => id.starts_with(start),
        None => pattern == id,
    }
}
/// The words and numbers that the ranges of settings have, by topic and name.
fn ranges() -> BTreeMap<(String, String), HashSet<String>> {
    let mut out = BTreeMap::<_, HashSet<String>>::new();
    for thing in Thing::all() {
        let id = thing.id();
        let topic = english().topic(&id);
        let shared = topic.into_iter().flat_map(|t| &t.share);
        let ids: Vec<String> = shared.map(|s| format!("shared.{s}")).chain([id.clone()]).collect();
        for f in thing.facts().into_iter().filter(|f| f.mark == Mark::Setting) {
            let Some(r) = f.range else { continue };
            for id in &ids {
                let words = out.entry((id.clone(), f.name.clone())).or_default();
                words.extend([&r.low, &r.high, &r.normal].into_iter().chain(&r.names).cloned());
            }
        }
    }
    out
}

#[test]
fn every_figure_in_the_help_has_a_source() {
    let (counted, plain, said, ranges) = (counted(), plain(), said(), ranges());
    let mut unused: HashSet<(&str, &str)> = counted.iter().map(|c| (c.0, c.1)).collect();
    unused.extend(plain.iter().flat_map(|p| p.1).copied());
    let mut bad = vec![];
    for (t, names, text) in texts() {
        let mut known = vec![];
        for (topic, words, _) in counted.iter().filter(|c| on(c.0, &t.id)) {
            known.extend(places(&text, words).inspect(|_| {
                unused.remove(&(*topic, *words));
            }));
        }
        for (topic, words) in plain.iter().flat_map(|p| p.1).filter(|p| on(p.0, &t.id)) {
            known.extend(places(&text, words).inspect(|_| {
                unused.remove(&(*topic, *words));
            }));
        }
        for (_, pattern, _) in said.iter().filter(|s| s.0 == t.id) {
            let before = pattern.split_once('#').unwrap().0;
            for p in places(&text, before) {
                let rest = &text[p.end..];
                known.push(p.start..p.end + rest.find(' ').unwrap_or(rest.len()));
            }
        }
        // What its own setting says of itself.
        let mut own = HashSet::new();
        for ((id, name), words) in &ranges {
            if *id == t.id && names.iter().any(|n| n == name || text::fits(n, name)) {
                for w in words {
                    own.extend(figures(w).into_iter().filter_map(|f| amount(&f.1)).map(f64::to_bits));
                }
            }
        }
        for (place, word) in figures(&text) {
            let own = amount(&word).is_some_and(|n| own.contains(&n.to_bits()));
            if !own && !known.iter().any(|k| k.start <= place.start && place.end <= k.end) {
                let from = text[..place.start].char_indices().rev().nth(30).map_or(0, |c| c.0);
                let end = text[place.end..].char_indices().nth(30);
                let end = end.map_or(text.len(), |c| place.end + c.0);
                bad.push(format!("{}: {word} in “{}”", t.id, &text[from..end]));
            }
        }
    }
    bad.extend(unused.iter().map(|(t, w)| format!("{t} does not say “{w}” any more")));
    bad.sort();
    assert!(bad.is_empty(), "\n  {}", bad.join("\n  "));
}
#[test]
fn what_the_help_counts_is_what_the_program_has() {
    let all = texts();
    let mut bad = vec![];
    for (id, words, want) in counted() {
        assert!(all.iter().any(|a| on(id, &a.0.id)), "{id} is no topic");
        // "Two" counts here, unlike anywhere else.
        let mut says = vec![];
        for word in words.split([' ', '”', ';']) {
            let word = word.to_lowercase();
            let word = word.trim_matches(|c: char| !c.is_alphanumeric() && c != '-');
            let word = word.strip_suffix("-band").unwrap_or(word);
            says.extend(amount(word).filter(|n| *n != 0.));
        }
        let want: Vec<f64> = want.into_iter().map(|n| n as f64).collect();
        if says != want {
            bad.push(format!("{id} says {says:?} in “{words}”, and it is {want:?}"));
        }
    }
    assert!(bad.is_empty(), "\n  {}", bad.join("\n  "));
    // The only one that is no whole number.
    let near = format!("within {} milliseconds", deck::LIMIT * 1e3);
    let mut set = all.iter().filter(|t| t.0.id == "page.audio-set");
    assert!(set.any(|t| t.2.contains(&near)), "{near}");
    // And what the devices in the loop of a delay need.
    let least = |inside: sound::Kind| {
        let mut m = sound::Module::new(sound::Kind::Echo);
        m.room(0).unwrap().push(sound::Module::new(inside));
        m.least_round(crate::session::Rate::FILE).unwrap()
    };
    let (own, block) = (least(sound::Kind::Gain), least(sound::Kind::Receiver));
    let near = format!("{own:.1} ms for devices of this program and {block:.1} ms with");
    let mut set = all.iter().filter(|t| t.0.id == "guide.devices-inside");
    assert!(set.any(|t| t.2.contains(&near)), "{near}");
    let near = format!("Hardware needs {:.0} ms and", least(sound::Kind::HardwareFx));
    let mut set = all.iter().filter(|t| t.0.id == "guide.devices-inside");
    assert!(set.any(|t| t.2.contains(&near)), "{near}");
    // A round of each reverb, to the nearest two milliseconds, and what devices
    // in it take in one. The law stands in `sound/checks/rooms.rs`.
    let round = |kind: sound::Kind| {
        let [ms, more] = sound::Module::new(kind).round(crate::session::Rate::FILE).unwrap();
        assert_eq!(more, 0.);
        (ms / 2.).round() * 2.
    };
    let falls = |db: f64| -80. * (7. / 8. + 10f64.powf(-db / 10.) / 8.).log10();
    for near in [
        format!("about {} ms in the reverb", round(sound::Kind::Reverb)),
        format!("about {} ms in the modulated reverb", round(sound::Kind::ReverbPlus)),
        format!("takes 1 dB away makes the room die away by up to {:.1} dB more", falls(1.)),
        format!("takes away everything by up to {:.1} dB", falls(1000.)),
    ] {
        let mut set = all.iter().filter(|t| t.0.id == "guide.devices-inside");
        assert!(set.any(|t| t.2.contains(&near)), "{near}");
    }
}

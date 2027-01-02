// SPDX-License-Identifier: GPL-3.0-or-later
//! Numbers in the help are those of the program: whoever moves a limit is told
//! here which text speaks of it, and whoever writes "up to" some number has to
//! say here where it comes from.
use super::{
    article::english,
    text::Topic,
    things::{Fact, Thing},
};
use crate::{
    audio::{
        curves,
        instruments::{stretched, MAX_VOICES, MAX_ZONES},
        io, modular,
        modulation::{self, kinds},
        routing::{MAX_BUSES, MAX_SENDS},
        sound::{self, contour, midi_out::control},
        wavetable,
    },
    session::{
        carried, folders,
        notefx::{self, nest, rows, Operators},
        range::Info,
        stretch::Style,
        MAX_FRAMES, MAX_TRACKS, RATE,
    },
    studio::{browser, history, keymap, pins, projects, snapshots, tools::spray, windows},
};

/// The highest value of a setting, as its page has it.
fn high(id: &str, name: &str) -> usize {
    let thing = Thing::all().into_iter().find(|t| t.id() == id);
    let facts = thing.unwrap_or_else(|| panic!("{id} is gone")).facts();
    let fact = facts.iter().find(|f| f.name == name);
    let range = fact.and_then(|f| f.range.as_ref());
    let range = range.unwrap_or_else(|| panic!("{id} has no {name}"));
    let last = range.names.last().unwrap_or(&range.high);
    let high: f64 = last
        .parse()
        .unwrap_or_else(|_| panic!("{id}, {name}: {last}"));
    high as usize
}
/// How many settings of one sort a thing has, such as "1 pitch" to "8 pitch".
fn count(id: &str, name: &str) -> usize {
    let thing = Thing::all().into_iter().find(|t| t.id() == id);
    let facts = thing.unwrap_or_else(|| panic!("{id} is gone")).facts();
    let one = |f: &&Fact| {
        let number = f.name.strip_suffix(name).map(str::trim);
        number.is_some_and(|n| n.parse::<usize>().is_ok())
    };
    facts.iter().filter(one).count()
}
/// The words of the help with numbers that the program knows better, by topic.
/// A `#` stands for the number, in figures or as a word.
pub(super) fn said() -> Vec<(&'static str, &'static str, usize)> {
    let hours = (MAX_FRAMES / u64::from(RATE) / 3600) as usize;
    let four = kinds::FEEDS;
    let mut all = vec![
        (
            "page.audio-set",
            "or use up to # of them together",
            crate::audio::io::joint::MOST,
        ),
        (
            "page.tabs",
            "Up to # projects can be open",
            projects::MOST_TABS,
        ),
        ("page.session", "have up to # tracks", MAX_TRACKS),
        ("page.mixer-meters", "up to # at once", crate::audio::ears::EARS),
        ("page.mixer-layers", "up to # dB", crate::studio::strips::unfold::HIGH as usize),
        ("page.session", "last up to # hours", hours),
        ("page.project", "Up to # are kept", snapshots::VERSIONS),
        ("page.project", "take up to # GB", (snapshots::ROOM >> 30) as usize),
        (
            "page.project",
            "needs more than # GB",
            ((snapshots::ROOM - snapshots::MORE) >> 30) as usize,
        ),
        ("page.project", "add up to # GB", (snapshots::MORE >> 30) as usize),
        ("page.project", "up to # steps", history::HISTORY),
        ("page.previews", "up to # seconds", browser::files::START as usize),
        ("page.previews", "for # seconds each", browser::parade::EACH as usize),
        ("page.audio-connectors", "up to # letters", io::ports::NAME),
        ("panel.comment", "up to # letters", Info::LONGEST),
        ("panel.shortcuts", "up to # keys", keymap::MOST),
        ("panel.shortcuts", "up to # sets", keymap::sets::MOST_SETS),
        ("panel.shortcuts", "up to # letters", keymap::sets::LONGEST),
        ("panel.pins", "with up to # buttons", pins::MOST),
        ("page.buses", "up to # buses", MAX_BUSES),
        ("page.buses", "up to # sends", MAX_SENDS),
        ("page.sound", "up to # chains", sound::MAX_CHAINS),
        // The first place is the track itself.
        ("page.sound", "up to # containers", sound::MAX_DEPTH - 1),
        ("page.sound", "or # with layers", sound::MAX_DEPTH / 2),
        ("page.device-list", "# levels deep", nest::DEEP),
        (
            "page.instruments",
            "an instrument has # voices in all",
            MAX_VOICES,
        ),
        ("page.sampler", "up to # zones", MAX_ZONES),
        ("sampler-mode.Stretched", "up to # of these voices", stretched::VOICES),
        ("sampler-mode.Stretched", "up to # steps", stretched::TEMPOS),
        (
            "sampler-mode.Stretched",
            "in the mode Stretch counts as #",
            Style::fresh().weight().into(),
        ),
        ("page.notefx", "up to # of them", notefx::MAX_DEVICES),
        ("page.folders", "up to # folders", folders::MAX_FOLDERS),
        ("panel.curves", "up to # points", curves::MOST),
        ("panel.wavetable", "up to # characters", wavetable::formula::TEXT),
        ("panel.wavetable", "up to # of them", wavetable::MOST),
        ("guide.wavetables", "up to # cycles", wavetable::MOST),
        ("guide.wavetables", "up to # MB", wavetable::HEAVY >> 20),
        ("guide.audition", "up to # copies", spray::MOST),
        ("page.windows", "one to # panels", windows::PANES),
        ("guide.screens", "up to # windows", windows::MOST),
        ("container.Layers", "room for # layers", nest::LAYERS),
        ("device.Contour", "with # points", contour::POINTS),
        (
            "device.Chorus",
            "up to # slightly",
            high("device.Chorus", "Voices"),
        ),
        (
            "device.Chorus",
            "up to # voices",
            high("device.Chorus", "Voices"),
        ),
        (
            "device.MidiControl",
            "up to # and pairs",
            usize::from(control::CONTROLLERS),
        ),
        (
            "device.MidiControl",
            "pairs up to #",
            usize::from(control::PAIRS),
        ),
        (
            "page.event-curves",
            "up to # event curves",
            carried::MAX_TRACES,
        ),
        (
            "page.event-curves",
            "up to # settings",
            carried::MAX_SETTINGS,
        ),
        (
            "page.event-operators",
            "up to #",
            usize::from(Operators::MAX_CYCLES),
        ),
        ("notefx.Rows", "up to # rows", rows::ROWS),
        ("modulator.Stack", "up to # in all", kinds::POINTS),
        ("modulator.Stages", "up to # stages", modulation::STAGES),
        ("modulator.Steps", "up to # levels", modulation::STEPS),
        ("modulator.Drawn", "up to # points", kinds::POINTS),
        ("modulator.Path", "up to # segments", kinds::SEGMENTS),
        ("modulator.Sets", "Up to # steps", kinds::SIDES),
        ("modulator.Reshape", "up to # in all", kinds::POINTS),
        ("modulator.Select", "up to # modulators", four),
        ("modulator.Mix", "up to # modulators", four),
        ("module.GateSteps", "up to # steps", modular::STEPS),
        ("module.PitchSteps", "up to # notes", modular::STEPS),
        ("module.Array", "up to # values", modular::STEPS),
        ("module.Spectrum", "up to # sounds", 4),
        // Not a limit: it starts over there.
        ("module.SharedPhase", "counted up to #", 1024),
        (
            "notefx.Chord",
            "up to # notes",
            count("notefx.Chord", "pitch"),
        ),
        (
            "notefx.StepPlayer",
            "up to # steps",
            high("notefx.StepPlayer", "Steps"),
        ),
    ];
    let drawn = ["Wave", "Phase", "Lfo", "Env", "Shape"];
    all.extend(drawn.map(|n| {
        let id: &str = Box::leak(format!("module.Drawn{n}").into_boxed_str());
        (id, "up to # in all", modular::POINTS)
    }));
    all
}
/// A number in figures or as a word.
pub(super) fn number(word: &str) -> Option<usize> {
    let word = word.trim_matches(|c: char| !c.is_alphanumeric());
    const WORDS: [&str; 18] = [
        "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
        "eleven", "twelve", "thirteen", "fourteen", "fifteen", "sixteen",
        "seventeen",
    ];
    let known = WORDS.iter().position(|w| *w == word);
    known.or_else(|| word.replace(',', "").parse().ok())
}
/// The numbers that stand in a text where `pattern` has its `#`.
fn found(text: &str, pattern: &str) -> Vec<usize> {
    let (before, after) = pattern.split_once('#').unwrap();
    let places = text.match_indices(before);
    let after = after.trim_start();
    let numbers = places.filter_map(|(at, _)| {
        let rest = &text[at + before.len()..];
        let (word, next) = rest.split_once(' ').unwrap_or((rest, ""));
        next.starts_with(after).then(|| number(word)).flatten()
    });
    numbers.collect()
}
fn all_words(t: &Topic) -> String {
    t.words().collect::<Vec<_>>().join(" | ")
}

#[test]
fn numbers_in_the_help_are_those_of_the_program() {
    let mut bad = vec![];
    for (id, pattern, want) in said() {
        let Some(t) = english().topic(id) else {
            bad.push(format!("{id} is no topic"));
            continue;
        };
        match found(&all_words(t), pattern).as_slice() {
            [] => bad.push(format!("{id} does not say {pattern:?}, which is {want}")),
            all if all.iter().any(|n| *n != want) => {
                bad.push(format!(
                    "{id} says {all:?} for {pattern:?}, and it is {want}"
                ));
            }
            _ => {}
        }
    }
    assert!(bad.is_empty(), "\n  {}", bad.join("\n  "));
}
/// So that no limit is written down that nobody looks after.
#[test]
fn every_limit_in_the_help_is_looked_after() {
    let known = said();
    let mut bad = vec![];
    for t in english().topics().chain(english().shared().map(|s| s.1)) {
        let text = all_words(t);
        for start in ["up to ", "Up to "] {
            for (at, _) in text.match_indices(start) {
                let rest = &text[at..];
                let word = rest[start.len()..].split(' ').next().unwrap_or_default();
                // "Up to one" says how far something goes, not how many.
                let Some(n) = number(word).filter(|n| *n > 1) else {
                    continue;
                };
                let mine = known.iter().filter(|k| k.0 == t.id);
                let of = |k: &(&str, &str, usize)| {
                    let (before, after) = k.1.split_once('#').unwrap();
                    before.ends_with(start) && {
                        let end = &rest[start.len() + word.len()..];
                        k.2 == n && (end.starts_with(after) || after.is_empty())
                    }
                };
                if !mine.clone().any(of) {
                    let end = rest.char_indices().nth(50).map_or(rest.len(), |c| c.0);
                    bad.push(format!("{}: {}", t.id, &rest[..end]));
                }
            }
        }
    }
    assert!(bad.is_empty(), "\n  {}", bad.join("\n  "));
}

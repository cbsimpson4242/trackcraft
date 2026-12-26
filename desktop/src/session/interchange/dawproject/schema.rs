// SPDX-License-Identifier: GPL-3.0-or-later
//! The structure of the public DAWproject 1.0 schema as far as TrackCraft
//! writes it, for checking documents without the schema at hand.
use crate::session::interchange::xml::{Document, Element};
use anyhow::{bail, ensure, Result};
use std::collections::HashSet;

/// Attributes, with `!` for required ones, and children in their order. A
/// group in brackets may come in any order and number, `?` allows none.
const TYPES: &[(&str, &str, &str)] = &[
    (
        "Project",
        "version!",
        "Application Transport? Structure? Arrangement? Scenes?",
    ),
    ("Application", "name! version!", ""),
    ("Transport", "", "Tempo? TimeSignature?"),
    (
        "Real",
        "id name color comment parameterID min max unit! value",
        "",
    ),
    ("Bool", "id name color comment parameterID value", ""),
    (
        "TimeSignature",
        "id name color comment parameterID numerator! denominator!",
        "",
    ),
    ("Structure", "", "[Track Channel]"),
    (
        "Track",
        "id name color comment contentType loaded",
        "Channel? [Track]",
    ),
    (
        "Channel",
        "id name color comment audioChannels destination role solo",
        "Devices? Mute? Pan? Sends? Volume?",
    ),
    (
        "Devices",
        "",
        "[Device Vst2Plugin Vst3Plugin ClapPlugin BuiltinDevice]",
    ),
    (
        "Plugin",
        "id name color comment deviceID deviceName! deviceRole! deviceVendor loaded pluginVersion",
        "Parameters? Enabled? State?",
    ),
    (
        "BuiltinDevice",
        "id name color comment deviceID deviceName! deviceRole! deviceVendor loaded",
        "Parameters? Enabled? State?",
    ),
    (
        "Parameters",
        "",
        "[RealParameter BoolParameter IntegerParameter]",
    ),
    ("State", "path! external", ""),
    ("File", "path! external", ""),
    ("Sends", "", "[Send]"),
    (
        "Send",
        "id name color comment destination type",
        "Enable? Pan? Volume",
    ),
    (
        "Arrangement",
        "id name color comment",
        "Lanes? Markers? TempoAutomation? TimeSignatureAutomation?",
    ),
    (
        "Lanes",
        "id name color comment timeUnit track",
        "[Lanes Notes Clips ClipSlot Warps Audio Points]",
    ),
    ("Clips", "id name color comment timeUnit track", "[Clip]"),
    (
        "Clip",
        "name color comment time! duration contentTimeUnit playStart playStop loopStart loopEnd \
         fadeTimeUnit fadeInTime fadeOutTime enable reference",
        "<Lanes Notes Clips Warps Audio Points>?",
    ),
    (
        "ClipSlot",
        "id name color comment timeUnit track hasStop",
        "Clip?",
    ),
    ("Notes", "id name color comment timeUnit track", "[Note]"),
    (
        "Note",
        "time! duration! channel! key! vel rel",
        "<Lanes Points>?",
    ),
    (
        "Warps",
        "id name color comment timeUnit track contentTimeUnit!",
        "<Audio> [Warp]",
    ),
    ("Warp", "time! contentTime!", ""),
    (
        "Audio",
        "id name color comment timeUnit track algorithm channels! sampleRate! duration!",
        "File",
    ),
    (
        "Points",
        "id name color comment timeUnit track unit",
        "Target [RealPoint BoolPoint TimeSignaturePoint]",
    ),
    ("Target", "parameter expression channel key controller", ""),
    ("RealPoint", "time! value! interpolation", ""),
    ("BoolPoint", "time! value!", ""),
    ("TimeSignaturePoint", "time! numerator! denominator!", ""),
    (
        "Markers",
        "id name color comment timeUnit track",
        "[Marker]",
    ),
    ("Marker", "name color comment time!", ""),
    ("Scenes", "", "[Scene]"),
    ("Scene", "id name color comment", "<Lanes ClipSlot>"),
];
/// Elements named after what they are for.
fn kind(name: &str) -> &str {
    match name {
        "Tempo" | "Pan" | "Volume" | "RealParameter" => "Real",
        "Mute" | "Enabled" | "Enable" => "Bool",
        "ClapPlugin" | "Vst3Plugin" => "Plugin",
        "TempoAutomation" | "TimeSignatureAutomation" => "Points",
        other => other,
    }
}
/// Values that only some words are allowed for.
const WORDS: &[(&str, &str)] = &[
    ("timeUnit", "beats seconds"),
    ("contentTimeUnit", "beats seconds"),
    ("fadeTimeUnit", "beats seconds"),
    (
        "unit",
        "linear normalized percent decibel hertz semitones seconds beats bpm",
    ),
    ("deviceRole", "instrument noteFX audioFX analyzer"),
    ("role", "regular master effect submix vca"),
    ("type", "pre post"),
    ("contentType", "audio automation notes video markers tracks"),
    ("interpolation", "hold linear"),
    (
        "expression",
        "gain pan transpose timbre formant pressure channelController channelPressure \
         polyPressure pitchBend programChange",
    ),
];
const FLAGS: &str = "loaded solo enable external hasStop";
const NUMBERS: &str = "time duration contentTime playStart playStop loopStart loopEnd fadeInTime \
                       fadeOutTime min max parameterID numerator denominator channel key vel rel \
                       audioChannels channels sampleRate";
const REFERENCES: &str = "destination track parameter reference";

fn has(list: &str, word: &str) -> bool {
    list.split_whitespace().any(|w| w == word)
}

pub fn check(text: &str) -> Result<()> {
    let doc = Document::parse(text.as_bytes().to_vec())?;
    let (mut ids, mut wanted) = (HashSet::new(), vec![]);
    ensure!(doc.root().name() == "Project", "Wrong root");
    element(doc.root(), &mut ids, &mut wanted)?;
    for w in wanted {
        ensure!(ids.contains(&w), "{w} is referred to and is not there");
    }
    Ok(())
}
fn element(e: Element, ids: &mut HashSet<String>, wanted: &mut Vec<String>) -> Result<()> {
    let name = e.name();
    let Some((_, attrs, content)) = TYPES.iter().find(|t| t.0 == kind(name)) else {
        bail!("<{name}> is not in the schema")
    };
    for (a, v) in e.attrs() {
        let known = attrs
            .split_whitespace()
            .any(|x| x.trim_end_matches('!') == a);
        ensure!(known, "<{name}> has no attribute {a}");
        if let Some((_, words)) = WORDS.iter().find(|w| w.0 == a) {
            ensure!(
                v.split_whitespace().all(|v| has(words, v)),
                "{a}={v:?} on <{name}>"
            );
        }
        ensure!(!has(FLAGS, a) || v == "true" || v == "false", "{a}={v:?}");
        ensure!(!has(NUMBERS, a) || v.parse::<f64>().is_ok(), "{a}={v:?}");
        if a == "id" {
            let plain = v.starts_with(|c: char| c.is_ascii_alphabetic());
            ensure!(
                plain && ids.insert(v.to_string()),
                "id {v:?} twice or malformed"
            );
        } else if has(REFERENCES, a) {
            wanted.push(v.to_string());
        }
    }
    for a in attrs.split_whitespace().filter_map(|a| a.strip_suffix('!')) {
        ensure!(e.attr(a).is_some(), "<{name}> needs {a}");
    }
    let mut children = e.children().peekable();
    let mut rest = *content;
    while !rest.is_empty() {
        rest = rest.trim_start();
        let (item, any, one) = match rest.as_bytes()[0] {
            b'[' | b'<' => {
                let end = rest.find([']', '>']).unwrap_or(rest.len() - 1);
                let item = &rest[1..end];
                let any = rest.starts_with('[');
                rest = &rest[end + 1..];
                (item, any, !any && !rest.starts_with('?'))
            }
            _ => {
                let end = rest.find([' ', '?']).unwrap_or(rest.len());
                let item = &rest[..end];
                rest = &rest[end..];
                (item, false, !rest.starts_with('?'))
            }
        };
        rest = rest.trim_start_matches('?');
        let mut found = false;
        while children.peek().is_some_and(|c| has(item, c.name())) {
            if found && !any {
                break;
            }
            found = true;
            children.next();
        }
        ensure!(found || !one, "<{name}> needs {item}");
    }
    if let Some(c) = children.next() {
        bail!("<{}> cannot stand there in <{name}>", c.name());
    }
    e.children().try_for_each(|c| element(c, ids, wanted))
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! Languages that nobody speaks. The program makes them from its English, to
//! find what is cut off, what breaks and what nobody can translate.
use super::{
    file::Entry,
    rules::{parts, Part, Rule},
    Tongue,
};
use std::sync::OnceLock;

/// Every word is about two fifths longer, vowels have accents, and what is put
/// into a text stands the other way round.
pub fn long() -> &'static Tongue {
    static ONE: OnceLock<&'static Tongue> = OnceLock::new();
    ONE.get_or_init(|| make("language: Lõngér\nenglish: Longer\ncode: x-long\ndecimal: ,\n", &longer))
}
/// The same length, in letters that run from right to left.
pub fn backwards() -> &'static Tongue {
    static ONE: OnceLock<&'static Tongue> = OnceLock::new();
    let head = "language: Backwards\nenglish: Backwards\ncode: x-back\ndirection: right-to-left\n";
    ONE.get_or_init(|| {
        make(head, &|t| {
            let all = parts(&longer(t)).into_iter().map(|p| match p {
                Part::Place(name) => format!("{{{name}}}"),
                Part::Text(t) => t.replace('{', "{{").replace('}', "}}").chars().map(turned).collect(),
            });
            all.collect()
        })
    })
}
/// English again, after a mark that no name has. A text without one was never
/// looked up.
pub const MARK: char = '\u{b7}';
pub fn marked() -> &'static Tongue {
    static ONE: OnceLock<&'static Tongue> = OnceLock::new();
    ONE.get_or_init(|| make("language: Marked\ncode: x-mark\ndecimal: ,\n", &|t| {
        // Before every word, as a page may break a text anywhere.
        let mut out = String::from(MARK);
        for word in t.split_inclusive(' ') {
            if out.len() > MARK.len_utf8() && !word.starts_with('{') {
                out.push(MARK);
            }
            out.push_str(word);
        }
        out
    }))
}
/// Texts of the program that were shown in some language and have no entry in
/// the list of all texts.
static MISSED: std::sync::Mutex<std::collections::BTreeSet<String>> =
    std::sync::Mutex::new(std::collections::BTreeSet::new());
pub fn missed(text: &str) {
    let letters = text.chars().filter(|c| c.is_alphabetic()).count();
    // Other tests speak other languages at the same time, and a word may be the
    // same in those.
    let looks = super::now().is_some_and(|t| std::ptr::eq(t, marked()));
    if looks && letters > 1 && !text.contains(MARK) {
        MISSED.lock().unwrap().insert(text.into());
    }
}
pub fn all_missed() -> Vec<String> {
    // What nobody has to translate, as the check of the languages has it too.
    let known = include_str!("../../../tools/languages/not_texts.txt");
    let known: Vec<&str> = known.lines().filter_map(|l| l.strip_prefix("text ")).collect();
    let word = |text: &str| {
        let own: String = parts(text).iter().map(|p| if let Part::Text(t) = p { t } else { " " }).collect();
        own.split(|c: char| !c.is_alphabetic()).any(|w| w.len() > 1 && !SAME.contains(&w))
    };
    let all = MISSED.lock().unwrap();
    all.iter().filter(|t| word(t) && !known.contains(&t.as_str())).cloned().collect()
}
/// Units and keys, and what else is written in the same way everywhere.
pub const SAME: [&str; 44] = [
    "TrackCraft", "BPM", "Hz", "kHz", "dB", "dBFS", "dBTP", "LU", "LUFS", "ms", "st", "ct", "KB", "MB", "GB", "MiB",
    "kbps", "min", "inf", "Ctrl", "Alt", "Shift", "Esc", "Keypad", "Enter", "tcs", "wav", "mid", "lang", "CC", "DC",
    "MIDI", "FFmpeg", "nd", "rd", "th", "WAV", "AIFF", "FLAC", "ALAC", "Ogg", "Vorbis", "Opus", "MP",
];
/// English again, by the way of a file.
pub fn same() -> &'static Tongue {
    static ONE: OnceLock<&'static Tongue> = OnceLock::new();
    ONE.get_or_init(|| make("language: English\ncode: en\n", &|t| t.into()))
}

fn make(head: &str, change: &dyn Fn(&str) -> String) -> &'static Tongue {
    let words = |entry: &Entry, forms: &[(String, Rule)]| {
        let text = |t: &str| change(t);
        Some(match entry.one {
            None => vec![(String::new(), text(entry.text))],
            Some(one) => forms
                .iter()
                .map(|(name, _)| (name.clone(), text(if name == "one" { one } else { entry.text })))
                .collect(),
        })
    };
    Tongue::made(head, &words).expect("a language of our own")
}

fn accent(c: char) -> char {
    match c {
        'a' => 'ä',
        'e' => 'é',
        'i' => 'í',
        'o' => 'ö',
        'u' => 'ü',
        'n' => 'ñ',
        'A' => 'Å',
        'E' => 'É',
        'I' => 'Î',
        'O' => 'Ø',
        'U' => 'Ü',
        _ => c,
    }
}
fn longer(text: &str) -> String {
    let all = parts(text);
    let mut places: Vec<&Part> = all.iter().filter(|p| matches!(p, Part::Place(_))).collect();
    let mut out = String::new();
    for p in &all {
        match p {
            // The last one comes first.
            Part::Place(_) => {
                if let Some(Part::Place(name)) = places.pop() {
                    out += &format!("{{{name}}}");
                }
            }
            Part::Text(t) => out += &words(t),
        }
    }
    out
}
fn words(text: &str) -> String {
    let (mut out, mut length) = (String::new(), 0);
    let end = |out: &mut String, length: &mut usize| {
        let more = (*length * 2 + 2) / 5;
        out.extend("éñdüng".chars().cycle().take(more));
        *length = 0;
    };
    for c in text.chars() {
        if c.is_alphabetic() {
            out.push(accent(c));
            length += 1;
            continue;
        }
        end(&mut out, &mut length);
        if c == '{' || c == '}' {
            // A brace of the text itself.
            out.push(c);
        }
        out.push(c);
    }
    end(&mut out, &mut length);
    out
}
/// A letter of a script that is written from right to left.
fn turned(c: char) -> char {
    if !c.is_alphabetic() {
        return c;
    }
    let n = c.to_lowercase().next().map_or(0, |c| c as u32) % 27;
    char::from_u32('\u{5d0}' as u32 + n).unwrap_or(c)
}

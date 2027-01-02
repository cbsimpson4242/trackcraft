// SPDX-License-Identifier: GPL-3.0-or-later
//! Values and places as they are spoken. What is on the screen has to be short,
//! and what is heard has to be words: "1.20 kHz" becomes "1.2 kilohertz".
use crate::lang::{self, say};
use crate::session::Session;

/// A unit after a number, for one and for several.
const UNITS: &[(&str, &str, &str)] = &[
    ("kHz", "kilohertz", "kilohertz"),
    ("Hz", "hertz", "hertz"),
    ("dB", "decibel", "decibels"),
    ("ms", "millisecond", "milliseconds"),
    ("s", "second", "seconds"),
    ("st", "semitone", "semitones"),
    ("ct", "cent", "cents"),
    ("BPM", "beat per minute", "beats per minute"),
    ("LUFS", "loudness units", "loudness units"),
    ("L", "left", "left"),
    ("R", "right", "right"),
    ("A", "towards A", "towards A"),
    ("B", "towards B", "towards B"),
];

const _: [&str; 20] = crate::texts![
    "kilohertz", "hertz", "decibel", "decibels", "millisecond", "milliseconds", "second", "seconds",
    "semitone", "semitones", "cent", "cents", "beat per minute", "beats per minute", "loudness units",
    "left", "right", "towards A", "towards B", "plus {short}",
];

/// "1.20" as "1.2", "-3.0" as "-3" and "+0.5" as "plus 0.5".
fn number(word: &str) -> Option<String> {
    let word = &*lang::typed(word);
    let bare = word.trim_start_matches(['+', '-']);
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let short = match bare.split_once('.') {
        Some((a, b)) if digits(a) && digits(b) => {
            let b = b.trim_end_matches('0');
            if b.is_empty() {
                a.to_string()
            } else {
                format!("{a}.{b}")
            }
        }
        None if digits(bare) => bare.to_string(),
        _ => return None,
    };
    let short = lang::decimal(short);
    let none = short.bytes().all(|b| matches!(b, b'0' | b'.' | b','));
    Some(match word.as_bytes()[0] {
        _ if none => short,
        b'+' => told!("plus {short}", short),
        b'-' => told!("-{short}", short),
        _ => short,
    })
}

/// A value in words.
pub fn value(text: &str) -> String {
    match text.trim() {
        "C" => return say("center").into(),
        "-inf dB" => return say("silent").into(),
        _ => {}
    }
    let mut out: Vec<String> = vec![];
    // The number that the next word may be a unit of.
    let mut before: Option<String> = None;
    for word in text.split_whitespace() {
        if matches!(word, "•" | "/" | "|") {
            if let Some(last) = out.last_mut().filter(|w| !w.ends_with(',')) {
                last.push(',');
            }
            before = None;
            continue;
        }
        let (core, tail) = match word.strip_suffix([',', ';']) {
            Some(core) => (core, ","),
            None => (word, ""),
        };
        let unit = UNITS.iter().find(|u| u.0 == core);
        if let (Some(n), Some((_, one, more))) = (&before, unit) {
            let single = matches!(n.as_str(), "1" | "-1") || *n == told!("plus {short}", short = 1);
            out.push(told!("{what}{tail}", what = if single { one } else { more }, tail));
            before = None;
            continue;
        }
        let ratio = core.strip_suffix(":1").and_then(number);
        before = number(core);
        out.push(match (&before, ratio) {
            (_, Some(n)) => told!("{n} to 1{tail}", n, tail),
            (Some(n), _) => told!("{n}{tail}", n, tail),
            _ => word.into(),
        });
    }
    out.join(" ").trim_end_matches(',').into()
}

/// What a control says about itself, up to where it explains how to use it.
pub fn name(text: &str) -> String {
    let text = line(text);
    text.split(". ").next().unwrap_or(&text).to_string()
}

/// Words of the screen with its dots between them, as one sentence.
pub fn line(text: &str) -> String {
    let parts = text.split('•').map(str::trim).filter(|p| !p.is_empty());
    let mut out = String::new();
    for p in parts {
        if !out.is_empty() {
            out += if out.ends_with(['.', '!', '?', ':', ',']) {
                " "
            } else {
                ", "
            };
        }
        out += p;
    }
    out
}

/// The same for the status line. The keys that turn a control up and down are
/// shown there with every one of them, and need not be said each time.
pub fn status(text: &str) -> String {
    let nothing = lang::own("");
    let keys = told!("{label} • {value}   Enter +   Shift+Enter −", label = nothing, value = nothing);
    line(text.split(keys.trim_start_matches([' ', '•'])).next().unwrap_or(text))
}

/// The number that a value begins with, if it is the only one in it.
pub fn leading(text: &str) -> Option<f64> {
    let plus = told!("plus {short}", short = "");
    let text = lang::typed(text.strip_prefix(&plus).unwrap_or(text));
    let from = text.find(|c: char| c.is_ascii_digit())?;
    if !text[..from].trim_end_matches('-').is_empty() {
        return None;
    }
    let sign = text[..from].ends_with('-');
    let rest = &text[from..];
    let end = rest
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(rest.len());
    let n: f64 = rest[..end].trim_end_matches('.').parse().ok()?;
    // In "1/4" and "1/8" it is not what differs.
    let more = rest[end..].contains(|c: char| c.is_ascii_digit());
    (!more).then_some(if sign { -n } else { n })
}

/// "bar 5", "bar 5 beat 2" or "bar 5 beat 2 part 3".
pub fn place((bar, beat, part): (u64, u64, u64)) -> String {
    match (beat, part) {
        (1, 1) => told!("bar {bar}", bar),
        (_, 1) => told!("bar {bar} beat {beat}", bar, beat),
        _ => told!("bar {bar} beat {beat} part {part}", bar, beat, part),
    }
}
pub fn frame(s: &Session, at: u64) -> String {
    let text = s.position(at);
    let mut n = text.split('.').map(|p| p.parse().unwrap_or(1));
    let mut next = || n.next().unwrap_or(1);
    place((next(), next(), next()))
}
/// "1 note", "3 notes".
pub use crate::lang::count;
/// Words with commas between those that say anything.
pub fn list<'a>(words: impl IntoIterator<Item = &'a str>) -> String {
    let words = words.into_iter().filter(|w| !w.is_empty());
    words.collect::<Vec<_>>().join(", ")
}
/// "C#4" as "C sharp 4".
pub fn key(name: &str) -> String {
    let mut out = String::new();
    let mut last = ' ';
    for c in name.chars() {
        match c {
            '#' | '♯' => out += say(" sharp "),
            'b' | '♭' if last.is_ascii_uppercase() => out += say(" flat "),
            c if c.is_ascii_digit() || c == '-' => {
                if last.is_alphabetic() {
                    out.push(' ');
                }
                out.push(c);
            }
            c => out.push(c),
        }
        last = c;
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_told_in_words() {
        for (shown, told) in [
            ("1.20 kHz", "1.2 kilohertz"),
            ("440 Hz", "440 hertz"),
            ("-3.0 dB", "-3 decibels"),
            ("1.0 dB", "1 decibel"),
            ("-inf dB", "silent"),
            ("C", "center"),
            ("30 L", "30 left"),
            ("+7.0 st", "plus 7 semitones"),
            ("4.0:1", "4 to 1"),
            ("50%", "50%"),
            ("0.00 s", "0 seconds"),
            ("Auto • 100%", "Auto, 100%"),
            ("After a moment", "After a moment"),
            ("L", "L"),
            ("Bank A", "Bank A"),
            ("", ""),
        ] {
            assert_eq!(value(shown), told, "{shown}");
        }
        assert_eq!(line("Saved   •   2 s   •   "), "Saved, 2 s");
        assert_eq!(line("Stop. • Again"), "Stop. Again");
        assert_eq!(status("Tour •    Enter +   Shift+Enter −"), "Tour");
        assert_eq!(
            status("Pan • 9 L   Enter +   Shift+Enter −   T types a value"),
            "Pan, 9 L"
        );
        assert_eq!(leading("-12.5 decibels"), Some(-12.5));
        assert_eq!((leading("plus 3"), leading("Off")), (Some(3.), None));
        assert_eq!((leading("1/8"), leading("Take 2")), (None, None));
        assert_eq!(place((5, 1, 1)), "bar 5");
        assert_eq!(place((5, 3, 2)), "bar 5 beat 3 part 2");
        assert_eq!(key("C#4"), "C sharp 4");
        assert_eq!(key("Bb-1"), "B flat -1");
        assert_eq!(key("G9"), "G 9");
    }
}

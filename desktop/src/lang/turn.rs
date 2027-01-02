// SPDX-License-Identifier: GPL-3.0-or-later
//! The order of the letters on the screen in a language that is written from
//! right to left. A text is kept in the order in which it is read; this puts
//! one line of it into the order in which it is drawn. Numbers and words in
//! Latin letters stay as they are in the middle of it.
//!
//! It does what the rules of Unicode for a line in such a language come to, as
//! far as an interface needs them: there are no marks for the direction inside
//! of a text, as a language file may not have any.
use std::borrow::Cow;

#[derive(Clone, Copy, PartialEq)]
enum Way {
    /// From right to left, as the language is.
    Own,
    Latin,
    Number,
    /// Goes with what is on both sides of it.
    Between,
}
fn way(c: char) -> Way {
    match c {
        '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{feff}' => Way::Own,
        c if c.is_ascii_digit() => Way::Number,
        c if c.is_alphabetic() => Way::Latin,
        _ => Way::Between,
    }
}
fn mirrored(c: char) -> char {
    match c {
        '(' => ')',
        ')' => '(',
        '[' => ']',
        ']' => '[',
        '{' => '}',
        '}' => '{',
        '<' => '>',
        '>' => '<',
        '«' => '»',
        '»' => '«',
        c => c,
    }
}
/// One line as it is drawn from left to right.
pub fn drawn(text: &str) -> String {
    let all: Vec<char> = text.chars().collect();
    let mut ways: Vec<Way> = all.iter().map(|c| way(*c)).collect();
    // A sign and a point belong to the number, as in -1.5 or 12:30.
    for i in 0..all.len() {
        let number = |i: Option<usize>| i.and_then(|i| ways.get(i)) == Some(&Way::Number);
        let sign = "+-−".contains(all[i]) && number(Some(i + 1));
        let point = ".,:/".contains(all[i]) && number(i.checked_sub(1)) && number(Some(i + 1));
        let percent = "%°".contains(all[i]) && number(i.checked_sub(1));
        if sign || point || percent {
            ways[i] = Way::Number;
        }
    }
    // What lies between two pieces from left to right goes with them.
    let forward = |w: Way| matches!(w, Way::Latin | Way::Number);
    let mut i = 0;
    while i < all.len() {
        if ways[i] != Way::Between {
            i += 1;
            continue;
        }
        let end = (i..all.len()).find(|&k| ways[k] != Way::Between).unwrap_or(all.len());
        let both = i > 0 && end < all.len() && forward(ways[i - 1]) && forward(ways[end]);
        // Two numbers beside each other are a list, and that runs backwards.
        let numbers = both && ways[i - 1] == Way::Number && ways[end] == Way::Number;
        ways[i..end].fill(if both && !numbers { Way::Latin } else { Way::Own });
        i = end;
    }
    let mut out = String::with_capacity(text.len());
    let mut end = all.len();
    while end > 0 {
        let runs = forward(ways[end - 1]);
        let begin = (0..end).rev().take_while(|&k| forward(ways[k]) == runs).last().unwrap_or(end - 1);
        match runs {
            true => out.extend(&all[begin..end]),
            false => out.extend(all[begin..end].iter().rev().map(|c| mirrored(*c))),
        }
        end = begin;
    }
    out
}
/// The same, if that is how the language in use is written.
pub fn line(text: &str) -> Cow<'_, str> {
    match super::now() {
        Some(t) if t.backwards => Cow::Owned(drawn(text)),
        _ => Cow::Borrowed(text),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_run_backwards_and_numbers_do_not() {
        for (read, seen) in [
            ("אבג", "גבא"),
            ("אבג דה", "הד גבא"),
            ("אבג 12.5 דה", "הד 12.5 גבא"),
            ("אב -3 dB", "-3 dB בא"),
            ("אב (גד)", "(דג) בא"),
            ("Kick", "Kick"),
            ("Kick 2", "Kick 2"),
            ("אב: Kick 2, גד", "דג ,Kick 2 :בא"),
            ("אב…", "…בא"),
            ("12 / 16", "16 / 12"),
            ("", ""),
        ] {
            assert_eq!(drawn(read), seen, "{read:?}");
        }
        assert_eq!(line("אבג"), "אבג", "English has them in the order of whoever wrote them");
    }
}

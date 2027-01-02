// SPDX-License-Identifier: GPL-3.0-or-later
//! What stands between the words: places for what is put in, and which form of
//! a word belongs to a number.
use std::borrow::Cow;

/// A piece of a text with places.
#[derive(Clone, Debug, PartialEq)]
pub enum Part {
    Text(String),
    Place(String),
}
/// Take a text apart at its places. `{{` and `}}` are braces.
pub fn parts(text: &str) -> Vec<Part> {
    let (mut out, mut plain, mut rest) = (vec![], String::new(), text);
    while let Some(c) = rest.chars().next() {
        rest = &rest[c.len_utf8()..];
        if (c == '{' || c == '}') && rest.starts_with(c) {
            plain.push(c);
            rest = &rest[1..];
        } else if let (true, Some((name, after))) = (c == '{', rest.split_once('}')) {
            if !plain.is_empty() {
                out.push(Part::Text(std::mem::take(&mut plain)));
            }
            let name = name.split(':').next().unwrap_or_default();
            out.push(Part::Place(name.into()));
            rest = after;
        } else {
            plain.push(c);
        }
    }
    if !plain.is_empty() {
        out.push(Part::Text(plain));
    }
    out
}
/// Put them together again.
pub fn fill<'a>(parts: &[Part], find: &dyn Fn(&str) -> Option<&'a str>) -> String {
    let all = parts.iter().map(|p| match p {
        Part::Text(t) => t.as_str(),
        Part::Place(name) => find(name).unwrap_or_default(),
    });
    all.collect()
}
/// A text without the widths and precisions of its places, which is how files
/// have it, and the names of the places in order.
pub fn places(text: &'static str) -> (String, Vec<&'static str>) {
    let (mut key, mut names, mut rest) = (String::new(), vec![], text);
    while let Some(at) = rest.find(['{', '}']) {
        let double = rest[at..].starts_with("{{") || rest[at..].starts_with("}}");
        if double {
            key += &rest[..at + 2];
            rest = &rest[at + 2..];
            continue;
        }
        let end = rest[at..].find('}').map_or(rest.len(), |e| at + e);
        let name = rest[at + 1..end].split(':').next().unwrap_or_default();
        key += &rest[..=at];
        key += name;
        key.push('}');
        names.push(name);
        rest = &rest[(end + 1).min(rest.len())..];
    }
    (key + rest, names)
}
/// The places of names that differ by their numbers.
pub const NUMBERS: [&str; 3] = ["n", "m", "k"];
/// "3 Point 1" is `{n} Point {m}` with 3 and 1.
pub fn numbered(text: &str) -> (String, Vec<String>) {
    let (mut form, mut numbers) = (String::new(), vec![]);
    let mut rest = text;
    while let Some(at) = rest.find(|c: char| c.is_ascii_digit()) {
        let Some(name) = NUMBERS.get(numbers.len()) else {
            break;
        };
        let number = &rest[at..];
        let whole = number.find(|c: char| !c.is_ascii_digit()).unwrap_or(number.len());
        // With what stands behind a point.
        let more = number[whole..].strip_prefix('.').map_or(0, |r| {
            let n = r.find(|c: char| !c.is_ascii_digit()).unwrap_or(r.len());
            if n > 0 { n + 1 } else { 0 }
        });
        form += &format!("{}{{{name}}}", &rest[..at]);
        numbers.push(number[..whole + more].into());
        rest = &number[whole + more..];
    }
    (form + rest, numbers)
}
/// Whether two texts have the same places. A language may use one twice.
pub fn same_places(a: &[Part], b: &[Part]) -> bool {
    fn names(all: &[Part]) -> Vec<&str> {
        let names = all.iter().filter_map(|p| match p {
            Part::Place(n) => Some(n.as_str()),
            Part::Text(_) => None,
        });
        let mut names: Vec<_> = names.collect();
        names.sort_unstable();
        names.dedup();
        names
    }
    names(a) == names(b)
}

/// Digits of a text with the decimal sign of a language.
pub fn decimals(text: &str, sign: char) -> Cow<'_, str> {
    let all = text.as_bytes();
    let digit = |i: Option<&u8>| i.is_some_and(u8::is_ascii_digit);
    let point = |i: usize| all[i] == b'.' && digit(all.get(i + 1)) && i > 0 && digit(all.get(i - 1));
    if !(0..all.len()).any(point) {
        return Cow::Borrowed(text);
    }
    let out = text.char_indices();
    Cow::Owned(out.map(|(i, c)| if c == '.' && point(i) { sign } else { c }).collect())
}

/// When a form of a word is used, as `n = 1` or `n % 10 = 2..4 and n % 100 !=
/// 12..14`. Several ways are told apart by `or`. An empty rule is for whatever
/// is left.
#[derive(Clone, Debug, PartialEq)]
pub struct Rule(Vec<Vec<Test>>);
#[derive(Clone, Copy, Debug, PartialEq)]
struct Test {
    by: Option<u64>,
    is: bool,
    from: u64,
    to: u64,
}
impl Rule {
    pub fn read(text: &str) -> Option<Self> {
        if text.trim().is_empty() {
            return Some(Self(vec![]));
        }
        let ways = text.split(" or ");
        let ways = ways.map(|w| w.split(" and ").map(Test::read).collect::<Option<Vec<_>>>());
        ways.collect::<Option<Vec<_>>>().map(Self)
    }
    pub fn holds(&self, n: u64) -> bool {
        self.0.is_empty() || self.0.iter().any(|way| way.iter().all(|t| t.holds(n)))
    }
}
impl Test {
    fn read(text: &str) -> Option<Self> {
        let (left, is, right) = match text.split_once("!=") {
            Some((l, r)) => (l, false, r),
            None => text.split_once('=').map(|(l, r)| (l, true, r))?,
        };
        let number = |t: &str| t.trim().parse::<u64>().ok();
        let by = match left.trim().split_once('%') {
            Some((n, by)) if n.trim() == "n" => Some(number(by).filter(|by| *by > 0)?),
            None if left.trim() == "n" => None,
            _ => return None,
        };
        let (from, to) = match right.split_once("..") {
            Some((a, b)) => (number(a)?, number(b)?),
            None => (number(right)?, number(right)?),
        };
        Some(Self { by, is, from, to })
    }
    fn holds(&self, n: u64) -> bool {
        let n = self.by.map_or(n, |by| n % by);
        (self.from..=self.to).contains(&n) == self.is
    }
}

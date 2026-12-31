// SPDX-License-Identifier: GPL-3.0-or-later
//! The rate of the engine stands in one place. This reads the sources of both
//! editors and fails where the number is written out again, so that the rate can
//! be told to everything from one place one day.
//!
//! Tests may write it, and so may lists of the rates that files and devices
//! have. Comments and texts are not looked at.
use super::RATE;
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

/// Where the number is not the rate of the engine, or is the one constant, with
/// how often it stands there.
const KNOWN: [(&str, usize, &str); 7] = [
    ("desktop/src/session.rs", 1, "the constant"),
    ("desktop/src/audio.rs", 1, "rates of a device, the best first"),
    ("desktop/src/audio/resample.rs", 1, "rates of a device"),
    ("desktop/src/audio/mastering/delivery.rs", 2, "rates of files, and the dither for the lower ones"),
    ("desktop/src/audio/mastering/flac.rs", 1, "the code of a rate in a file"),
    ("desktop/src/session/decode/flac.rs", 1, "the codes of rates in a file"),
    ("skia-studio/src/studio/events.rs", 1, "lengths of fades to choose from"),
];

/// The code alone: comments go, and texts and letters are empty.
fn code(text: &str) -> String {
    let c: Vec<char> = text.chars().collect();
    let at = |i: usize| c.get(i).copied().unwrap_or('\0');
    let word = |x: char| x.is_alphanumeric() || x == '_';
    let (mut out, mut i) = (String::new(), 0);
    while i < c.len() {
        match (c[i], at(i + 1)) {
            ('/', '/') => {
                while i < c.len() && c[i] != '\n' {
                    i += 1;
                }
            }
            ('/', '*') => {
                let mut deep = 0;
                loop {
                    match (at(i), at(i + 1)) {
                        ('/', '*') => (deep, i) = (deep + 1, i + 2),
                        ('*', '/') => (deep, i) = (deep - 1, i + 2),
                        ('\0', _) => break,
                        _ => i += 1,
                    }
                    if deep == 0 {
                        break;
                    }
                }
            }
            ('r', '"' | '#') if i == 0 || !word(c[i - 1]) || c[i - 1] == 'b' => {
                let mut k = i + 1;
                while at(k) == '#' {
                    k += 1;
                }
                let marks = k - i - 1;
                if at(k) != '"' {
                    // A name that would be a word of the language otherwise.
                    out.push(c[i]);
                    i += 1;
                    continue;
                }
                k += 1;
                while k < c.len() && !(c[k] == '"' && (1..=marks).all(|m| at(k + m) == '#')) {
                    k += 1;
                }
                out.push_str("\"\"");
                i = k + marks + 1;
            }
            ('"', _) => {
                i += 1;
                while i < c.len() && c[i] != '"' {
                    i += if c[i] == '\\' { 2 } else { 1 };
                }
                out.push_str("\"\"");
                i += 1;
            }
            // A letter, not a lifetime.
            ('\'', '\\') => {
                i += 3;
                while i < c.len() && c[i] != '\'' {
                    i += 1;
                }
                i += 1;
            }
            ('\'', _) if at(i + 2) == '\'' => i += 3,
            (x, _) => {
                out.push(x);
                i += 1;
            }
        }
    }
    out
}
/// Without whatever is there for tests only, and the names of the modules that
/// are files of tests.
fn without_tests(code: &str) -> (String, Vec<String>) {
    let (mut out, mut files, mut rest) = (String::new(), vec![], code);
    while let Some(at) = rest.find("#[cfg(") {
        let end = at + rest[at..].find(']').map_or(rest.len() - at, |n| n + 1);
        let about = &rest[at..end];
        let only = about == "#[cfg(test)]" || about.starts_with("#[cfg(all(test");
        out.push_str(&rest[..if only { at } else { end }]);
        rest = &rest[end..];
        if !only {
            continue;
        }
        // One item: up to its end sign, or to the brace that closes it.
        let mut deep = 0;
        let mut until = rest.len();
        for (i, x) in rest.char_indices() {
            match x {
                '{' | '(' | '[' => deep += 1,
                '}' | ')' | ']' => deep -= 1,
                _ => {}
            }
            // Also a field or a branch, which ends with what holds it.
            if x == ';' && deep == 0 || x == '}' && deep <= 0 || x == ',' && deep == 0 {
                until = i + usize::from(deep == 0);
                break;
            }
        }
        let item = &rest[..until];
        if let Some(name) = item.strip_suffix(';').and_then(|i| i.rsplit_once("mod ")) {
            files.push(name.1.trim().to_string());
        }
        rest = &rest[until..];
    }
    out.push_str(rest);
    (out, files)
}
/// How often a number of this size is written out, in whichever way.
fn written(code: &str, number: f64) -> usize {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let c: Vec<char> = code.chars().collect();
    let (mut i, mut found) = (0, 0);
    while i < c.len() {
        if !word(c[i]) {
            i += 1;
            continue;
        }
        let first = i;
        let digits = c[i].is_ascii_digit();
        while i < c.len() {
            let next = c.get(i + 1).copied().unwrap_or(' ');
            // A point belongs to a number, but not two of them or a call.
            let point = digits && c[i] == '.' && next != '.' && !next.is_ascii_alphabetic();
            if !word(c[i]) && !point {
                break;
            }
            i += 1;
        }
        // A field of a tuple, but not the end of a range.
        let after = |n: usize| first >= n && c[first - n] == '.';
        if !digits || after(1) && !after(2) {
            continue;
        }
        let text: String = c[first..i].iter().filter(|c| **c != '_').collect();
        let kinds = ["f32", "f64", "usize", "isize", "u16", "u32", "u64", "u128", "i32", "i64", "i128"];
        let bare = kinds.iter().find_map(|k| text.strip_suffix(k)).unwrap_or(&text);
        let value = match bare.strip_prefix("0x") {
            Some(hex) => u64::from_str_radix(hex, 16).ok().map(|n| n as f64),
            None => bare.parse().ok(),
        };
        found += usize::from(value == Some(number));
    }
    found
}
fn sources(dir: &Path, all: &mut Vec<PathBuf>) {
    for e in fs::read_dir(dir).unwrap().flatten() {
        let path = e.path();
        if path.is_dir() {
            sources(&path, all);
        } else if path.extension().is_some_and(|x| x == "rs") {
            all.push(path);
        }
    }
}

#[test]
fn the_rate_of_the_engine_is_written_once() {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let root = here.parent().unwrap();
    let mut all = vec![];
    for part in ["desktop/src", "skia-studio/src"] {
        sources(&root.join(part), &mut all);
    }
    assert!(all.len() > 500, "only {} files", all.len());
    // Files of tests, by the modules that are declared so and by their names.
    let mut tests = BTreeSet::new();
    let mut codes = vec![];
    for path in &all {
        let (code, files) = without_tests(&code(&fs::read_to_string(path).unwrap()));
        let (dir, stem) = (path.parent().unwrap(), path.file_stem().unwrap());
        for name in files {
            // Beside a file that is a folder's own, in its folder otherwise.
            for base in [dir.to_path_buf(), dir.join(stem)] {
                tests.insert(base.join(&name));
            }
        }
        codes.push((path, code));
    }
    let named = |p: &Path| {
        let mut parts = p.strip_prefix(root).unwrap().iter().filter_map(|x| x.to_str());
        parts.any(|x| x.trim_end_matches(".rs").ends_with("tests"))
    };
    let tested = |p: &Path| {
        named(p) || p.ancestors().any(|a| tests.contains(&a.with_extension("")))
    };
    let mut wrong = vec![];
    for (path, code) in codes.iter().filter(|c| !tested(c.0)) {
        let name = path.strip_prefix(root).unwrap().to_string_lossy();
        let known = KNOWN.iter().find(|k| k.0 == name).map_or(0, |k| k.1);
        let found = written(code, f64::from(RATE));
        if found != known {
            wrong.push(format!("{name}: {found} instead of {known}"));
        }
    }
    let none = KNOWN.iter().filter(|k| !root.join(k.0).is_file());
    wrong.extend(none.map(|k| format!("{} is gone ({})", k.0, k.2)));
    assert!(
        wrong.is_empty(),
        "The rate of the engine is `session::RATE`. Define others by it:\n  {}",
        wrong.join("\n  ")
    );
}

#[test]
fn the_number_is_found_in_every_shape_and_nowhere_else() {
    let n = f64::from(RATE);
    for text in ["48000", "48_000.", "48_000.0", "48000f32", "48e3", "4.8e4", "0xBB80", "48_000_u64", "x*48000/2", "[1,48000]", "0..48000", "48000..9"] {
        assert_eq!(written(&code(text), n), 1, "{text}");
    }
    for text in ["48001", "148000", "x48000", "a.48000", "0.48000", "// 48000", "/* 48000 /* */ 48000 */", "\"48000\"", "r#\"4\"48000\"#", "'4'"] {
        assert_eq!(written(&code(text), n), 0, "{text}");
    }
    let source = "const A: u32 = 48000; #[cfg(test)] mod t { const B: u32 = 48000; fn f() {} }\n\
                  #[cfg(test)]\n#[path = \"x.rs\"] mod far;\nfn g<'a>(x: &'a str) { 48000. }\n\
                  struct S { #[cfg(test)] a: [u8; 48000], b: u8 }\n\
                  #[cfg(not(test))] const C: u32 = 48000;";
    let (left, files) = without_tests(&code(source));
    assert_eq!((written(&left, n), files), (3, vec!["far".to_string()]), "{left}");
}

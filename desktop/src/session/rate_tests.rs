// SPDX-License-Identifier: GPL-3.0-or-later
//! The rate of project files stands in one place. This reads the sources of both
//! editors and fails where the number is written out again, and where code that
//! makes sound reads the constant: that has to work at the rate it is given when
//! it is prepared (`Rate`, `session/rate.rs`).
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
const KNOWN: [(&str, usize, &str); 6] = [
    ("desktop/src/session.rs", 1, "the constant"),
    ("desktop/src/audio/resample.rs", 1, "rates of a device"),
    ("desktop/src/audio/mastering/delivery.rs", 2, "rates of files, and the dither for the lower ones"),
    ("desktop/src/audio/mastering/flac.rs", 1, "the code of a rate in a file"),
    ("desktop/src/session/decode/flac.rs", 1, "the codes of rates in a file"),
    ("skia-studio/src/studio/events.rs", 1, "lengths of fades to choose from"),
];

/// Where everything that sounds is.
const SOUNDS: [&str; 3] = ["desktop/src/audio", "desktop/src/session/stretch", "desktop/src/session/notefx"];
/// The code there that names the rate of files all the same, how often, and why
/// that is right. Whoever adds a line says why its frames are not the engine's.
const READS: [(&str, usize, &str); 53] = [
    ("desktop/src/audio.rs", 2, "until the queue is told, and the latency that the editor gets"),
    ("desktop/src/audio/automation.rs", 1, "nothing to turn there"),
    ("desktop/src/audio/automation/cover.rs", 2, "until it is told, and for the editor, which counts as a project does"),
    ("desktop/src/audio/performance.rs", 9, "what the editor asks and is told counts as a project does"),
    ("desktop/src/audio/takes/mix/joined.rs", 2, "runs at several rates, and the half of a take for the project"),
    ("desktop/src/audio/audition.rs", 1, "keys played live belong to the device"),
    ("desktop/src/audio/bounce.rs", 3, "a limit of the song, and whether a print needs frames for the project"),
    ("desktop/src/audio/preview.rs", 1, "the clock tells frames of the project"),
    ("desktop/src/audio/carry.rs", 1, "what one playback tells the next counts as a project does"),
    ("desktop/src/audio/even.rs", 4, "what is made at another rate is held to what there is at that of files"),
    ("desktop/src/audio/handover.rs", 1, "a length of the device, only told to the editor"),
    ("desktop/src/audio/instruments.rs", 1, "what a copied rush may hold in a file"),
    ("desktop/src/audio/instruments/before_drums.rs", 1, "the drums as they were, for a test"),
    ("desktop/src/audio/instruments/drums.rs", 1, "until it is read"),
    ("desktop/src/audio/instruments/motion.rs", 1, "samples keep their own rate"),
    ("desktop/src/audio/instruments/parts/canvas.rs", 7, "a patch that is written, not played"),
    ("desktop/src/audio/instruments/parts/draw.rs", 8, "pictures"),
    ("desktop/src/audio/instruments/pictures.rs", 10, "pictures"),
    ("desktop/src/audio/instruments/sampler.rs", 1, "samples keep their own rate"),
    ("desktop/src/audio/instruments/stretched.rs", 1, "samples keep their own rate"),
    ("desktop/src/audio/io/bay.rs", 2, "what a project says of hardware"),
    ("desktop/src/audio/io/calibrate.rs", 2, "its own signals, without the engine"),
    ("desktop/src/audio/io/joint.rs", 1, "until the project is known"),
    ("desktop/src/audio/io/loopback.rs", 1, "what a project says of hardware"),
    ("desktop/src/audio/io/server.rs", 2, "places in the song, for others"),
    ("desktop/src/audio/mastering/delivery.rs", 1, "the first choice for a file"),
    ("desktop/src/audio/modular/kinds.rs", 6, "where a setting does nothing, and the name or number of a setting"),
    ("desktop/src/audio/modular/many.rs", 1, "what a file may hold"),
    ("desktop/src/audio/modular/part.rs", 1, "an empty place"),
    ("desktop/src/audio/modular/sample.rs", 1, "what a file may hold"),
    ("desktop/src/audio/modulation.rs", 2, "the name or number of a setting"),
    ("desktop/src/audio/modulation/kernel.rs", 1, "pictures"),
    ("desktop/src/audio/modulation/kinds.rs", 3, "the name or number of a setting"),
    ("desktop/src/audio/plugins/helper.rs", 1, "until the first place is told"),
    ("desktop/src/audio/sound/filters.rs", 1, "where a circuit ends, in hertz"),
    ("desktop/src/audio/sound/fx/crush.rs", 1, "where a setting does nothing"),
    ("desktop/src/audio/sound/impulse.rs", 17, "rooms are made as files are and then converted, and shown as files are"),
    ("desktop/src/audio/sound/impulse/spaces.rs", 11, "rooms are made as files are and then converted"),
    ("desktop/src/audio/sound/impulse/suit.rs", 4, "converts them"),
    ("desktop/src/audio/sound/mids.rs", 1, "pictures"),
    ("desktop/src/audio/sound/passive.rs", 1, "pictures"),
    ("desktop/src/audio/sound/still.rs", 3, "works on files"),
    ("desktop/src/audio/takes.rs", 3, "the half of a take for the project, and its length"),
    ("desktop/src/audio/warm.rs", 1, "nothing to turn there"),
    ("desktop/src/audio/wavetable/cut.rs", 5, "works on files"),
    ("desktop/src/session/notefx.rs", 10, "plans of the editor, and the name or number of a setting, and whether stored audio has the rate of the project"),
    ("desktop/src/session/notefx/again.rs", 4, "the name or number of a setting"),
    ("desktop/src/session/notefx/grid.rs", 3, "the name or number of a setting"),
    ("desktop/src/session/notefx/keep.rs", 4, "the name or number of a setting"),
    ("desktop/src/session/notefx/rows.rs", 2, "the name or number of a setting"),
    ("desktop/src/session/notefx/strokes.rs", 5, "the name or number of a setting"),
    ("desktop/src/session/notefx/written.rs", 2, "notes that are written into a project"),
    ("desktop/src/session/stretch/voice.rs", 3, "samples are stretched at their own rate, as clips are"),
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
/// How often the constant is read, by its own name or as a `Rate`.
fn read(code: &str) -> usize {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let words: Vec<&str> = code.split(|c| !word(c)).filter(|w| !w.is_empty()).collect();
    let pairs = words.windows(2).filter(|w| w[0] == "Rate" && matches!(w[1], "FILE" | "default"));
    words.iter().filter(|w| **w == "RATE").count() + pairs.count()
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

/// The code of both editors without its tests, by the paths of the files.
fn programs() -> Vec<(String, String)> {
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
    let left = codes.into_iter().filter(|c| !tested(c.0));
    let name = |p: &Path| p.strip_prefix(root).unwrap().to_string_lossy().into_owned();
    left.map(|(path, code)| (name(path), code)).collect()
}
/// What is not as a list says.
fn differs(
    all: &[(String, String)],
    known: &[(&str, usize, &str)],
    count: impl Fn(&str) -> usize,
) -> Vec<String> {
    let mut wrong = vec![];
    for (name, code) in all {
        let known = known.iter().find(|k| k.0 == name).map_or(0, |k| k.1);
        let found = count(code);
        if found != known {
            wrong.push(format!("{name}: {found} instead of {known}"));
        }
    }
    let none = known.iter().filter(|k| all.iter().all(|a| a.0 != k.0));
    wrong.extend(none.map(|k| format!("{} is gone ({})", k.0, k.2)));
    wrong
}

#[test]
fn the_rate_of_the_engine_is_written_once() {
    let wrong = differs(&programs(), &KNOWN, |code| written(code, f64::from(RATE)));
    assert!(
        wrong.is_empty(),
        "The rate of files is `session::RATE`. Define others by it:\n  {}",
        wrong.join("\n  ")
    );
}

/// Whoever makes sound is told the rate and never looks it up.
#[test]
fn nothing_that_sounds_reads_the_rate_of_files() {
    let mut all = programs();
    all.retain(|a| SOUNDS.iter().any(|s| a.0.starts_with(s)));
    assert!(all.len() > 250, "only {} files", all.len());
    let wrong = differs(&all, &READS, read);
    assert!(
        wrong.is_empty(),
        "Take the rate that the engine hands down when it prepares something \
         (`Rate`), not the constant. If these frames really are those of files, \
         say so in `READS`:\n  {}",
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

#[test]
fn reading_the_constant_is_found_under_every_name() {
    for text in ["RATE as f32", "session::RATE", "Rate::FILE.f32()", "Rate::default()", "use super::{BLOCK, RATE};"] {
        assert_eq!(read(&code(text)), 1, "{text}");
    }
    for text in ["rate.f32()", "RATES", "self.RATE_OF", "Rate::ALL", "Style::default()", "// RATE", "\"RATE\""] {
        assert_eq!(read(&code(text)), 0, "{text}");
    }
}

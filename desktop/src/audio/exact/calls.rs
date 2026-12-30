// SPDX-License-Identifier: GPL-3.0-or-later
//! Finds calls of the system's maths library in what makes sound.
//!
//! `x.sin()` sounds a little different on another machine; `x.xsin()` does not.
//! A file that is not in `LEFT` may have none of these calls, and one that is
//! may not get more of them.
use std::path::{Path, PathBuf};

const NAMES: [&str; 25] = [
    "sin", "cos", "sin_cos", "tan", "asin", "acos", "atan", "atan2", "sinh", "cosh", "tanh",
    "asinh", "acosh", "atanh", "exp", "exp2", "exp_m1", "ln", "ln_1p", "log", "log2", "log10",
    "powf", "cbrt", "hypot",
];

/// Why a file may still call the system.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Why {
    /// Heard, and not converted yet. Projects may sound different by rounding
    /// where the libraries differ. Take the calls over with `Exact`, write the
    /// references again that move, and delete the line.
    Heard,
    /// Decides something before it sounds, such as where an attack is, or is
    /// worked out once and then kept as a number. Not converted yet either.
    Decided,
    /// Drawn, measured for a display, or written as text. Nobody hears it.
    Shown,
}
use Why::*;

/// Files below `desktop/src`, or below `native/src` with `native/` before their
/// names, how many calls each may have, and why.
#[rustfmt::skip]
const LEFT: &[(&str, usize, Why)] = &[
    ("audio/audition.rs", 5, Heard),
    ("audio/automation.rs", 10, Heard),
    ("audio/click.rs", 1, Heard),
    ("audio/curves/built_in.rs", 8, Heard),
    ("audio/handover.rs", 1, Heard),
    ("audio/instruments.rs", 1, Heard),
    ("audio/instruments/analog.rs", 11, Heard),
    ("audio/instruments/bins.rs", 6, Heard),
    ("audio/instruments/character.rs", 4, Heard),
    ("audio/instruments/deeper.rs", 5, Heard),
    ("audio/instruments/drums.rs", 11, Heard),
    ("audio/instruments/dsp.rs", 22, Heard),
    ("audio/instruments/motion.rs", 5, Heard),
    ("audio/instruments/operators.rs", 6, Heard),
    ("audio/instruments/organ.rs", 2, Heard),
    ("audio/instruments/params.rs", 6, Heard),
    ("audio/instruments/partials.rs", 4, Heard),
    ("audio/instruments/parts/draw.rs", 1, Shown),
    ("audio/instruments/percussion.rs", 18, Heard),
    ("audio/instruments/percussion/flavours.rs", 6, Heard),
    ("audio/instruments/pictures.rs", 1, Shown),
    ("audio/instruments/sampler.rs", 6, Heard),
    ("audio/instruments/single.rs", 1, Heard),
    ("audio/io/wiring.rs", 1, Heard),
    ("audio/levels.rs", 3, Shown),
    ("audio/load.rs", 1, Shown),
    ("audio/master.rs", 1, Heard),
    ("audio/mastering.rs", 1, Heard),
    ("audio/mastering/flac.rs", 4, Decided),
    ("audio/modular/dsp.rs", 19, Heard),
    ("audio/modular/engine.rs", 1, Heard),
    ("audio/modular/legacy.rs", 15, Heard),
    ("audio/modular/run.rs", 20, Heard),
    ("audio/modular/run/curve.rs", 2, Heard),
    ("audio/modular/run/filters.rs", 3, Heard),
    ("audio/modular/run/guides.rs", 1, Heard),
    ("audio/modular/run/newer.rs", 2, Heard),
    ("audio/modular/run/shapers.rs", 4, Heard),
    ("audio/modular/run/signals.rs", 5, Heard),
    ("audio/modular/run/sixteen.rs", 5, Heard),
    ("audio/modular/run/sums.rs", 10, Heard),
    ("audio/modular/run/waves.rs", 1, Heard),
    ("audio/modular/spec.rs", 3, Heard),
    ("audio/modular/tap.rs", 3, Shown),
    ("audio/modular/tuner.rs", 2, Heard),
    ("audio/modulation/kernel.rs", 5, Heard),
    ("audio/modulation/kernel/later.rs", 9, Heard),
    ("audio/modulation/sift.rs", 1, Heard),
    ("audio/rate.rs", 1, Heard),
    ("audio/resample.rs", 1, Heard),
    ("audio/rig.rs", 2, Heard),
    ("audio/rig/replace.rs", 4, Heard),
    ("audio/routing.rs", 4, Heard),
    ("audio/sound.rs", 11, Heard),
    ("audio/sound/bands.rs", 2, Heard),
    ("audio/sound/blur.rs", 2, Heard),
    ("audio/sound/catalog.rs", 1, Decided),
    ("audio/sound/clipper.rs", 4, Heard),
    ("audio/sound/contour.rs", 7, Heard),
    ("audio/sound/dynamics.rs", 9, Heard),
    ("audio/sound/echoes.rs", 8, Heard),
    ("audio/sound/echoes/heads.rs", 1, Heard),
    ("audio/sound/eq.rs", 4, Heard),
    ("audio/sound/fft.rs", 3, Heard),
    ("audio/sound/filters.rs", 18, Heard),
    ("audio/sound/fx.rs", 17, Heard),
    ("audio/sound/fx/crush.rs", 4, Heard),
    ("audio/sound/fx/shift.rs", 1, Heard),
    ("audio/sound/fx/swirl.rs", 17, Heard),
    ("audio/sound/hosted.rs", 1, Heard),
    ("audio/sound/impulse.rs", 13, Heard),
    ("audio/sound/kit.rs", 24, Heard),
    ("audio/sound/nest.rs", 2, Heard),
    ("audio/sound/over.rs", 5, Heard),
    ("audio/sound/passive.rs", 4, Heard),
    ("audio/sound/picture.rs", 36, Shown),
    ("audio/sound/pitch.rs", 9, Heard),
    ("audio/sound/place.rs", 1, Heard),
    ("audio/sound/rotary.rs", 2, Heard),
    ("audio/sound/space.rs", 7, Heard),
    ("audio/sound/spectral.rs", 28, Heard),
    ("audio/sound/tones.rs", 2, Heard),
    ("audio/sound/tools.rs", 2, Heard),
    ("audio/sound/tracker.rs", 4, Heard),
    ("audio/sound/view.rs", 3, Shown),
    ("audio/sound/vocoder.rs", 5, Heard),
    ("audio/steer.rs", 1, Heard),
    ("audio/wavetable.rs", 2, Heard),
    ("audio/wavetable/cut.rs", 7, Decided),
    ("native/dsp.rs", 19, Heard),
    ("native/render.rs", 1, Heard),
    ("native/room.rs", 1, Heard),
    ("native/util.rs", 2, Heard),
    ("session.rs", 8, Decided),
    ("session/analysis.rs", 15, Decided),
    ("session/decode/aiff.rs", 1, Decided),
    ("session/events/shape.rs", 2, Decided),
    ("session/expression.rs", 2, Heard),
    ("session/interchange/dawproject/read.rs", 2, Decided),
    ("session/interchange/folder.rs", 1, Decided),
    ("session/interchange/multisample/sf2.rs", 3, Decided),
    ("session/interchange/multisample/sfz.rs", 1, Decided),
    ("session/interchange/song.rs", 1, Decided),
    ("session/lanes/draw.rs", 2, Decided),
    ("session/launcher.rs", 1, Heard),
    ("session/level.rs", 4, Heard),
    ("session/notefx.rs", 5, Heard),
    ("session/notefx/hits.rs", 4, Heard),
    ("session/notefx/shade.rs", 3, Heard),
    ("session/notefx/tuning.rs", 4, Heard),
    ("session/onsets.rs", 7, Decided),
    ("session/pitches.rs", 3, Decided),
    ("session/rig/edits.rs", 1, Decided),
    ("session/sequence.rs", 17, Heard),
    ("session/sequence/live.rs", 3, Heard),
    ("session/stretch.rs", 21, Heard),
    ("session/studio.rs", 3, Heard),
    ("session/takes.rs", 1, Heard),
    ("session/tempo.rs", 2, Heard),
];

/// Rust without its comments and texts, which may speak of anything. Lines stay
/// where they were.
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let skip = if rest.starts_with("//") {
            rest.find('\n').unwrap_or(rest.len())
        } else if rest.starts_with("'\"'") {
            3
        } else if c == '"' {
            let mut end = 1;
            let bytes = rest.as_bytes();
            while end < bytes.len() && bytes[end] != b'"' {
                end += 1 + usize::from(bytes[end] == b'\\');
            }
            (end + 1).min(rest.len())
        } else {
            0
        };
        let taken = skip.max(c.len_utf8());
        if skip == 0 {
            out.push(c);
        } else {
            out.extend(rest[..taken].chars().filter(|c| *c == '\n'));
            out.push(' ');
        }
        rest = &rest[taken..];
    }
    out
}
/// Lines with a call, one for each call. Tests at the end of a file do not count.
fn calls(text: &str) -> Vec<usize> {
    let mut text = plain(text);
    let tests = text.match_indices("\n#[cfg(test)]\n").map(|(i, _)| i);
    let own = tests.into_iter().find(|i| {
        let mut after = text[i + 14..].lines().skip_while(|l| l.starts_with("#["));
        after
            .next()
            .is_some_and(|l| l.contains("mod ") && l.ends_with('{'))
    });
    text.truncate(own.unwrap_or(text.len()));
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let mut found = vec![];
    for (i, dot) in text.match_indices(['.', ':']) {
        let after = &text[i + 1..];
        let name = &after[..after.find(|c| !word(c)).unwrap_or(after.len())];
        let next = after[name.len()..].chars().next();
        // `.sin()`, or `f32::sin` handed on as it is.
        let called = match dot {
            "." => next == Some('('),
            _ => ["f32:", "f64:"].iter().any(|t| text[..i].ends_with(t)),
        };
        // The engine writes its messages with `self.log("…")`.
        let own = name == "log" && text[..i].ends_with("self");
        if called && !own && NAMES.contains(&name) {
            found.push(1 + text[..i].matches('\n').count());
        }
    }
    found
}
/// Files that only tests are built from, and the functions themselves.
fn for_tests(name: &str) -> bool {
    if name == "session/events/sample.rs" {
        return true;
    }
    name.split('/').any(|part| {
        let part = part.trim_end_matches(".rs");
        part.ends_with("_tests")
            || part.starts_with("before_")
            || ["tests", "checks", "simulated", "exact"].contains(&part)
    })
}
fn files(folder: &Path, all: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files(&path, all);
        } else if path.extension().is_some_and(|e| e == "rs") {
            all.push(path);
        }
    }
}

#[test]
fn nothing_new_that_sounds_asks_the_system_for_its_maths() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let (editor, engine) = (root.join("desktop/src"), root.join("native/src"));
    let mut all = vec![editor.join("audio.rs"), editor.join("session.rs")];
    files(&editor.join("audio"), &mut all);
    files(&editor.join("session"), &mut all);
    assert!(all.len() > 100, "the sources are where they were");
    let count = all.len();
    files(&engine, &mut all);
    assert!(all.len() > count + 10, "and those of the engine");
    all.sort();
    let (mut wrong, mut seen, mut left) = (vec![], 0, 0);
    for path in &all {
        let name = match path.strip_prefix(&editor) {
            Ok(name) => name.to_str().unwrap().to_string(),
            Err(_) => {
                let name = path.strip_prefix(&engine).unwrap();
                format!("native/{}", name.to_str().unwrap())
            }
        };
        let name = &name[..];
        if for_tests(name) {
            continue;
        }
        let lines = calls(&std::fs::read_to_string(path).unwrap());
        let entry = LEFT.iter().find(|l| l.0 == name);
        let may = entry.map_or(0, |l| l.1);
        seen += usize::from(entry.is_some());
        left += lines.len();
        if lines.len() > may {
            wrong.push(format!(
                "{name} has {} calls such as .sin() or .powf(), and may have {may}, in lines \
                 {lines:?}. Use .xsin() or .xpowf() of audio::exact, which give the same \
                 everywhere.",
                lines.len()
            ));
        } else if lines.len() < may {
            wrong.push(format!(
                "{name} has only {} calls now: lower its number in LEFT, or delete the line.",
                lines.len()
            ));
        }
    }
    assert_eq!(seen, LEFT.len(), "LEFT names a file that is gone");
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    println!("{left} calls are left, in {seen} files: {:?}", {
        [Heard, Decided, Shown].map(|w| {
            let of = LEFT.iter().filter(|l| l.2 == w);
            (w, of.map(|l| l.1).sum::<usize>())
        })
    });
}
#[test]
fn the_search_finds_calls_and_nothing_else() {
    let text = r#"
// x.sin()
let a = "x.sin()"; let q = '"'; let b = x.sin();
let c = x.map(f32::exp2).xsin() + self.exp + exp(x) + dsp::exp(x);
let d = y.sin_cos().0 + z
    .powf(2.);
#[cfg(test)]
fn one() {}
fn two() { x.tanh(); self.log("a message") }
#[cfg(test)]
#[allow(unused)]
mod tests {
    x.tanh()
}
"#;
    assert_eq!(calls(text), [3, 4, 5, 6, 9]);
}

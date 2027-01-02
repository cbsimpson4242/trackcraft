// SPDX-License-Identifier: GPL-3.0-or-later
//! English words that stand for two things, which another language calls by two
//! names. A "Folder" of tracks is one thing and the "Folder" that folds a wave
//! another.
//!
//! The rarer of both has a constant here, which is told from every other text
//! by where it lies in memory. So it can stand in a table of names, compares
//! like the word itself, and is written to files like it. Its entry in the files
//! of a language has the place at the end of its name: `lang.twice.folder@wave`.
//! In memory the word lies behind the name of its place. Alone it would be the
//! same bytes as the word with the other meaning, and an optimized build keeps
//! equal constants only once.
macro_rules! twice {
    ($($name:ident: $place:literal $word:literal;)+) => {
        $(pub const $name: &str = {
            static BYTES: [u8; $place.len() + $word.len()] = bytes($place, $word);
            // SAFETY: they are the bytes of a text.
            unsafe { std::str::from_utf8_unchecked(BYTES.split_at($place.len()).1) }
        };)+
        /// Every one of them with the place that it belongs to.
        pub const ALL: &[(&str, &str)] = &[$(($place, $name)),+];
        /// The same words with their other meaning, as they stand in the code.
        #[cfg(test)]
        pub const PLAIN: &[&str] = &[$($word),+];
    };
}
const fn bytes<const N: usize>(place: &str, word: &str) -> [u8; N] {
    let (mut out, mut i) = ([0; N], 0);
    let (place, word) = (place.as_bytes(), word.as_bytes());
    while i < N {
        out[i] = if i < place.len() { place[i] } else { word[i - place.len()] };
        i += 1;
    }
    out
}
twice! {
    WAVE_FOLDER: "wave" "Folder";
    WAVE_FOLD: "wave" "Fold";
    WAVE_CLIPS: "wave" "Clips";
    UTILITY: "effect" "Tool";
    UTILITIES: "effect" "Tools";
    COMPRESSOR: "effect" "Comp";
    PICTURES: "module" "Displays";
    LEVEL_METER: "module" "Meter";
    MATHS_ADD: "maths" "Add";
    MATHS_POWER: "maths" "Power";
    MATHS_SCALE: "maths" "Scale";
    MATHS_WRAP: "maths" "Wrap";
    DRUM_SNAP: "drum" "Snap";
    BALL_BOUNCE: "ball" "Bounce";
    SPLIT_CLIP: "clip" "Split";
    LAUNCH_PAGE: "page" "Launch";
    ENGINE_LOAD: "engine" "Load";
    IS_OPEN: "state" "Open";
    DISPLAY_SCALE: "display" "Scale";
    THEME_LIGHT: "theme" "Light";
    STRETCH_LIGHT: "stretch" "Light";
    TONALITY: "music" "Key";
    TONALITY_FROM: "music" "Key from";
    KEYED_BY: "sidechain" "Key";
    LAYER_LIST: "list" "Layers";
    KEY_SPACE: "key" "Space";
    KEY_DELETE: "key" "Delete";
    KEY_INSERT: "key" "Insert";
    KEY_HOME: "key" "Home";
    KEY_END: "key" "End";
    KEY_LEFT: "key" "Left";
    KEY_RIGHT: "key" "Right";
    KEY_UP: "key" "Up";
    KEY_DOWN: "key" "Down";
    KEY_SHIFT: "key" "Shift";
}
/// Some of them again, for the arms of a `match`. Clippy 1.96 works out every
/// constant there and crashes at one that points to a static.
pub mod arm {
    macro_rules! again {
        ($($name:ident)+) => { $(pub static $name: &str = super::$name;)+ };
    }
    again! {
        BALL_BOUNCE
        COMPRESSOR
        DISPLAY_SCALE
        IS_OPEN
        KEYED_BY
        KEY_SHIFT
        PICTURES
        SPLIT_CLIP
        STRETCH_LIGHT
        THEME_LIGHT
        TONALITY
        UTILITY
        WAVE_FOLDER
    }
}

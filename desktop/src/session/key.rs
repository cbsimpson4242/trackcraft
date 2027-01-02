// SPDX-License-Identifier: GPL-3.0-or-later
//! The key of a project: a root, a scale and how its notes are spelled, and
//! the places on the timeline where it changes.
//!
//! There is one table of scales for everything that knows about keys. Projects
//! and note effects name a scale by its place in the table, so new ones only
//! ever go to the end.
use super::*;

/// Steps of a scale above its root, one bit for each semitone.
const fn mask(steps: &[u8]) -> u16 {
    let (mut out, mut i) = (0, 0);
    while i < steps.len() {
        out |= 1 << steps[i];
        i += 1;
    }
    out
}
pub struct Scale {
    /// As it reads after a root: "D natural minor".
    pub name: &'static str,
    /// For narrow controls, up to twelve letters.
    pub short: &'static str,
    pub steps: u16,
    /// Semitones from the root to the major key with the same signature.
    major: u8,
}
const fn scale(name: &'static str, short: &'static str, steps: &[u8], major: u8) -> Scale {
    Scale {
        name,
        short,
        steps: mask(steps),
        major,
    }
}
/// Names of one small word, which the list of all texts would take for the
/// name of a file or a field.
const _: [&str; 8] = crate::texts!["major", "blues", "chromatic", "altered", "augmented", "enigmatic", "insen", "kumoi"];
pub const SCALES: [Scale; 40] = [
    scale("major", "Major", &[0, 2, 4, 5, 7, 9, 11], 0),
    scale("natural minor", "Minor", &[0, 2, 3, 5, 7, 8, 10], 3),
    scale("harmonic minor", "Harmonic min", &[0, 2, 3, 5, 7, 8, 11], 3),
    scale("melodic minor", "Melodic min", &[0, 2, 3, 5, 7, 9, 11], 3),
    scale("Dorian", "Dorian", &[0, 2, 3, 5, 7, 9, 10], 10),
    scale("Phrygian", "Phrygian", &[0, 1, 3, 5, 7, 8, 10], 8),
    scale("Lydian", "Lydian", &[0, 2, 4, 6, 7, 9, 11], 7),
    scale("Mixolydian", "Mixolydian", &[0, 2, 4, 5, 7, 9, 10], 5),
    scale("Locrian", "Locrian", &[0, 1, 3, 5, 6, 8, 10], 1),
    scale("major pentatonic", "Major penta", &[0, 2, 4, 7, 9], 0),
    scale("minor pentatonic", "Minor penta", &[0, 3, 5, 7, 10], 3),
    scale("blues", "Blues", &[0, 3, 5, 6, 7, 10], 3),
    scale("whole tone", "Whole tone", &[0, 2, 4, 6, 8, 10], 0),
    scale(
        "chromatic",
        "Chromatic",
        &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
        0,
    ),
    // Everything above was there before projects had keys.
    scale(
        "diminished half-whole",
        "Dim half",
        &[0, 1, 3, 4, 6, 7, 9, 10],
        3,
    ),
    scale(
        "diminished whole-half",
        "Dim whole",
        &[0, 2, 3, 5, 6, 8, 9, 11],
        3,
    ),
    scale("Hungarian minor", "Hungar min", &[0, 2, 3, 6, 7, 8, 11], 3),
    scale("Phrygian dominant", "Phryg dom", &[0, 1, 4, 5, 7, 8, 10], 8),
    scale("double harmonic", "Double harm", &[0, 1, 4, 5, 7, 8, 11], 8),
    scale("harmonic major", "Harmonic maj", &[0, 2, 4, 5, 7, 8, 11], 0),
    scale("Lydian dominant", "Lydian dom", &[0, 2, 4, 6, 7, 9, 10], 7),
    scale("Lydian augmented", "Lydian aug", &[0, 2, 4, 6, 8, 9, 11], 7),
    scale("altered", "Altered", &[0, 1, 3, 4, 6, 8, 10], 1),
    scale("Neapolitan minor", "Neapol min", &[0, 1, 3, 5, 7, 8, 11], 3),
    scale("Neapolitan major", "Neapol maj", &[0, 1, 3, 5, 7, 9, 11], 3),
    scale(
        "Ukrainian Dorian",
        "Ukrain dor",
        &[0, 2, 3, 6, 7, 9, 10],
        10,
    ),
    scale("half diminished", "Half dim", &[0, 2, 3, 5, 6, 8, 10], 3),
    scale(
        "Mixolydian flat six",
        "Mixo flat 6",
        &[0, 2, 4, 5, 7, 8, 10],
        5,
    ),
    scale("Hungarian major", "Hungar maj", &[0, 3, 4, 6, 7, 9, 10], 0),
    scale("major blues", "Major blues", &[0, 2, 3, 4, 7, 9], 0),
    scale(
        "bebop dominant",
        "Bebop dom",
        &[0, 2, 4, 5, 7, 9, 10, 11],
        5,
    ),
    scale("augmented", "Augmented", &[0, 3, 4, 7, 8, 11], 0),
    scale("Prometheus", "Prometheus", &[0, 2, 4, 6, 9, 10], 7),
    scale("enigmatic", "Enigmatic", &[0, 1, 4, 6, 8, 10, 11], 0),
    scale("Hirajoshi", "Hirajoshi", &[0, 2, 3, 7, 8], 3),
    scale("insen", "Insen", &[0, 1, 5, 7, 10], 8),
    scale("Iwato", "Iwato", &[0, 1, 5, 6, 10], 1),
    scale("kumoi", "Kumoi", &[0, 2, 3, 7, 9], 10),
    scale("Egyptian", "Egyptian", &[0, 2, 5, 7, 10], 10),
    scale("Persian", "Persian", &[0, 1, 4, 5, 6, 8, 11], 8),
];
/// The short names, for lists of choices.
pub const SHORT: [&str; SCALES.len()] = {
    let mut out = [""; SCALES.len()];
    let mut i = 0;
    while i < out.len() {
        out[i] = SCALES[i].short;
        i += 1;
    }
    out
};
pub const SHARPS: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];
pub const FLATS: [&str; 12] = [
    "C", "Db", "D", "Eb", "E", "F", "Gb", "G", "Ab", "A", "Bb", "B",
];
/// Whether a note belongs to a scale on a root.
pub fn in_scale(key: i32, root: i16, scale: i16) -> bool {
    let degree = (key - root as i32).rem_euclid(12);
    SCALES[scale as usize % SCALES.len()].steps >> degree & 1 != 0
}

/// Names of the notes between those of the plain letters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Spelling {
    /// As the key signature has them.
    #[default]
    Auto,
    Sharps,
    Flats,
}
impl Spelling {
    fn is_auto(&self) -> bool {
        *self == Self::Auto
    }
}
/// Which way a note outside the key goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pull {
    #[default]
    Nearest,
    Up,
    Down,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Key {
    /// Semitones above C.
    pub root: u8,
    /// Place in `SCALES`.
    pub scale: u8,
    #[serde(default, skip_serializing_if = "Spelling::is_auto")]
    pub spelling: Spelling,
}
impl Key {
    pub fn new(root: u8, scale: u8) -> Self {
        Self {
            root: root % 12,
            scale: scale % SCALES.len() as u8,
            spelling: Spelling::Auto,
        }
    }
    fn valid(&self) -> bool {
        self.root < 12 && usize::from(self.scale) < SCALES.len()
    }
    pub fn scale(&self) -> &'static Scale {
        &SCALES[usize::from(self.scale) % SCALES.len()]
    }
    pub fn has(&self, key: i32) -> bool {
        in_scale(key, self.root.into(), self.scale.into())
    }
    pub fn is_root(&self, key: i32) -> bool {
        key.rem_euclid(12) == i32::from(self.root)
    }
    /// The notes of the key in any octave, one bit for each from C.
    pub fn classes(&self) -> u16 {
        let steps = u32::from(self.scale().steps) << (self.root % 12);
        (steps | steps >> 12) as u16 & 0xFFF
    }
    /// The first `notes` notes of the seventh chord on its root, up to four.
    pub fn chord(&self, notes: usize) -> u16 {
        let root = i32::from(self.root);
        let fits = |d: &&i32| self.has(root + **d);
        let tones = STAMPS[1].tones.iter().take(notes.saturating_sub(1));
        let tones = tones.filter_map(|all| all.iter().find(fits));
        tones.fold(1 << root, |out, d| out | 1 << (root + d).rem_euclid(12))
    }
    /// As a number that threads can hand to each other. No key is zero.
    pub(super) fn pack(key: Option<Self>) -> u32 {
        key.map_or(0, |k| 1 << 16 | u32::from(k.scale) << 8 | u32::from(k.root))
    }
    pub(super) fn unpack(x: u32) -> Option<Self> {
        (x != 0).then(|| Self::new(x as u8, (x >> 8) as u8))
    }
    /// Notes in an octave.
    pub fn count(&self) -> i32 {
        self.scale().steps.count_ones() as i32
    }
    /// Semitones from the root to a degree of its octave, from zero.
    fn degree(&self, n: i32) -> i32 {
        let all = (0..12).filter(|i| self.scale().steps >> i & 1 != 0);
        all.clone().nth(n as usize).unwrap_or(0)
    }
    /// Number of the note of the scale at a key, or else of the one below it.
    pub fn index(&self, key: i32) -> i32 {
        let from = key - i32::from(self.root);
        let upto = (2u32 << from.rem_euclid(12)) - 1;
        let here = (u32::from(self.scale().steps) & upto).count_ones() as i32;
        from.div_euclid(12) * self.count() + here - 1
    }
    /// The key with a number that `index` gives.
    pub fn nth(&self, index: i32) -> i32 {
        let n = self.count();
        i32::from(self.root) + 12 * index.div_euclid(n) + self.degree(index.rem_euclid(n))
    }
    /// So many notes of the scale up or down. From between two of them, the
    /// first step goes to the next one that way. May leave the range of keys.
    pub fn step(&self, key: i32, by: i32) -> i32 {
        match by {
            0 => key,
            by if by < 0 && !self.has(key) => self.nth(self.index(key) + by + 1),
            by => self.nth(self.index(key) + by),
        }
    }
    /// The note of the scale for any note. Of two that are as near, the lower.
    pub fn snap(&self, key: u8, pull: Pull) -> u8 {
        let at = i32::from(key);
        let fits = |k: &i32| (0..128).contains(k) && self.has(*k);
        let found = match pull {
            Pull::Nearest => (0..12).flat_map(|d| [at - d, at + d]).find(fits),
            Pull::Up => (at..at + 12).find(fits),
            Pull::Down => (at - 11..=at).rev().find(fits),
        };
        found.map_or(key, |k| k as u8)
    }

    /// Sharps of the key signature, or flats below zero, as MIDI files count.
    pub fn fifths(&self) -> i8 {
        let tonic = (self.root + self.scale().major) % 12;
        let plain = match (tonic, self.root) {
            // Six of either. The one that spells its own root more simply.
            (6, 1 | 3 | 8 | 10) => -6,
            _ => [0, -5, 2, -3, 4, -1, 6, 1, -4, 3, -2, 5][usize::from(tonic)],
        };
        match self.spelling {
            Spelling::Flats if plain >= 5 => plain - 12,
            Spelling::Sharps if plain <= -5 => plain + 12,
            _ => plain,
        }
    }
    /// Whether the signature reads as a minor key.
    pub fn minor(&self) -> bool {
        self.scale().steps & 0b1_1000 == 0b1000
    }
    /// The major or minor key of a signature.
    pub fn signed(fifths: i8, minor: bool) -> Self {
        let fifths = fifths.clamp(-7, 7);
        let tonic = (i32::from(fifths) * 7).rem_euclid(12) as u8;
        let mut key = match minor {
            true => Self::new(tonic + 9, 1),
            false => Self::new(tonic, 0),
        };
        if key.fifths() != fifths {
            key.spelling = match fifths > 0 {
                true => Spelling::Sharps,
                false => Spelling::Flats,
            };
        }
        key
    }
    fn names(&self) -> &'static [&'static str; 12] {
        let flat = match self.spelling {
            Spelling::Auto => self.fifths() < 0,
            other => other == Spelling::Flats,
        };
        if flat {
            &FLATS
        } else {
            &SHARPS
        }
    }
    /// Name of a note without its octave.
    pub fn letter(&self, key: i32) -> &'static str {
        self.names()[key.rem_euclid(12) as usize]
    }
    /// "D Dorian".
    pub fn label(&self) -> String {
        format!("{} {}", self.letter(self.root.into()), self.scale().name)
    }
    /// The same in the language of the program, for what is shown.
    pub fn told(&self) -> String {
        told!("{letter} {scale}", letter = crate::lang::own(self.letter(self.root.into())), scale = self.scale().name)
    }
    /// The key of a label.
    pub fn parse(text: &str) -> Option<Self> {
        let (root, name) = text.trim().split_once(' ')?;
        let scale = SCALES.iter().position(|s| s.name == name.trim())? as u8;
        let find = |all: &[&str; 12]| all.iter().position(|n| *n == root);
        let root = find(&SHARPS).or(find(&FLATS))? as u8;
        let plain = Self::new(root, scale);
        let ways = [Spelling::Auto, Spelling::Sharps, Spelling::Flats];
        let mut ways = ways.map(|spelling| Self { spelling, ..plain }).into_iter();
        ways.find(|k| k.label() == text.trim())
    }
}
/// Name of a note with its octave, spelled as a key has it. Without one, notes
/// between the letters are sharps.
pub fn note_name(key: u8, of: Option<Key>) -> String {
    let all = of.map_or(&SHARPS, |k| k.names());
    format!("{}{}", all[key as usize % 12], key as i32 / 12 - 1)
}

/// A key from a place on the timeline on. None is no key: every note belongs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mark {
    pub frame: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<Key>,
}
/// The key at the start of a project, and its changes in order of time.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Tonal {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<Key>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub marks: Vec<Mark>,
}
pub const MAX_MARKS: usize = 512;
impl Tonal {
    pub fn is_default(&self) -> bool {
        self.key.is_none() && self.marks.is_empty()
    }
    pub fn valid(&self) -> bool {
        self.marks.len() <= MAX_MARKS
            && self.key.is_none_or(|k| k.valid())
            && self.marks.windows(2).all(|w| w[0].frame < w[1].frame)
            && self
                .marks
                .iter()
                .all(|m| (1..=MAX_FRAMES).contains(&m.frame) && m.key.is_none_or(|k| k.valid()))
    }
    /// Place of the change in force at a frame. None is the start.
    pub fn part(&self, frame: u64) -> Option<usize> {
        self.marks
            .partition_point(|m| m.frame <= frame)
            .checked_sub(1)
    }
    /// The key in force at a frame.
    pub fn at(&self, frame: u64) -> Option<Key> {
        self.part(frame).map_or(self.key, |i| self.marks[i].key)
    }
    /// Every key by the frame from which it holds, the first from the start on.
    pub fn line(&self) -> Arc<[(u64, Option<Key>)]> {
        let marks = self.marks.iter().map(|m| (m.frame, m.key));
        [(0, self.key)].into_iter().chain(marks).collect()
    }
    /// Frame after `frame` where the key changes next.
    pub fn next(&self, frame: u64) -> Option<u64> {
        let i = self.marks.partition_point(|m| m.frame <= frame);
        self.marks.get(i).map(|m| m.frame)
    }
    /// Change the key that is in force at a frame, from where it began.
    pub fn set(&mut self, frame: u64, key: Option<Key>) {
        match self.part(frame) {
            Some(i) => self.marks[i].key = key,
            None => self.key = key,
        }
    }
    /// Begin a key at a frame.
    pub fn change(&mut self, frame: u64, key: Option<Key>) -> Result<()> {
        ensure!(frame <= MAX_FRAMES, "Timeline limit reached");
        if frame == 0 {
            self.key = key;
            return Ok(());
        }
        match self.marks.binary_search_by_key(&frame, |m| m.frame) {
            Ok(i) => self.marks[i].key = key,
            Err(i) => {
                ensure!(
                    self.marks.len() < MAX_MARKS,
                    "Up to {MAX_MARKS} key changes",
                    MAX_MARKS);
                self.marks.insert(i, Mark { frame, key });
            }
        }
        Ok(())
    }
    /// Take a stretch of time out. The key after it stays what it was.
    pub(super) fn close(&mut self, a: u64, b: u64) {
        let after = self.at(b);
        self.marks.retain(|m| !(a..=b).contains(&m.frame));
        for m in &mut self.marks {
            if m.frame > b {
                m.frame -= b - a;
            }
        }
        if self.at(a) != after || a == 0 {
            let _ = self.change(a, after);
        }
    }
    /// Put time in. Everything from `at` on moves back.
    pub(super) fn open(&mut self, at: u64, len: u64) {
        for m in &mut self.marks {
            if m.frame >= at.max(1) {
                m.frame += len;
            }
        }
        self.marks.retain(|m| m.frame <= MAX_FRAMES);
    }
    /// The keys between two frames, counted from the first.
    pub(super) fn slice(&self, a: u64, b: u64) -> Self {
        let inside = self.marks.iter().filter(|m| a < m.frame && m.frame < b);
        Self {
            key: self.at(a),
            marks: inside
                .map(|m| Mark {
                    frame: m.frame - a,
                    ..*m
                })
                .collect(),
        }
    }
    /// Put the keys of a slice over `len` frames from `at` on.
    pub(super) fn lay(&mut self, piece: &Self, at: u64, len: u64) -> Result<()> {
        let end = at + len;
        let after = self.at(end);
        self.marks.retain(|m| !(at..end).contains(&m.frame));
        if self.at(at) != piece.key {
            self.change(at, piece.key)?;
        }
        for m in &piece.marks {
            self.change(at + m.frame, m.key)?;
        }
        if self.at(end) != after && end < MAX_FRAMES {
            self.change(end, after)?;
        }
        Ok(())
    }
}

// ----------------------------------------------------------------- chords

/// Notes of a chord above its lowest, by what they are for. The first that the
/// key has is taken, so one kind is major on one degree and minor on another.
pub struct Stamp {
    pub name: &'static str,
    /// Choices for every note after the first, best first.
    tones: &'static [&'static [i32]],
    /// Just as written, whatever the key.
    fixed: bool,
}
const THIRD: &[i32] = &[4, 3];
const FIFTH: &[i32] = &[7, 6, 8];
const SEVENTH: &[i32] = &[11, 10, 9];
pub const STAMPS: [Stamp; 17] = [
    stamp("Triad", &[THIRD, FIFTH]),
    stamp("Seventh", &[THIRD, FIFTH, SEVENTH]),
    stamp("Ninth", &[THIRD, FIFTH, SEVENTH, &[14, 13]]),
    stamp("Sixth", &[THIRD, FIFTH, &[9, 8]]),
    stamp("Suspended second", &[&[2, 1], FIFTH]),
    stamp("Suspended fourth", &[&[5, 6], FIFTH]),
    stamp("Fifth", &[FIFTH]),
    stamp("Octave", &[&[12]]),
    fixed("Major", &[&[4], &[7]]),
    fixed("Minor", &[&[3], &[7]]),
    fixed("Diminished", &[&[3], &[6]]),
    fixed("Augmented", &[&[4], &[8]]),
    fixed("Major seventh", &[&[4], &[7], &[11]]),
    fixed("Minor seventh", &[&[3], &[7], &[10]]),
    fixed("Dominant seventh", &[&[4], &[7], &[10]]),
    fixed("Half diminished", &[&[3], &[6], &[10]]),
    fixed("Diminished seventh", &[&[3], &[6], &[9]]),
];
const fn stamp(name: &'static str, tones: &'static [&'static [i32]]) -> Stamp {
    Stamp {
        name,
        tones,
        fixed: false,
    }
}
const fn fixed(name: &'static str, tones: &'static [&'static [i32]]) -> Stamp {
    Stamp {
        name,
        tones,
        fixed: true,
    }
}
pub const VOICINGS: [&str; 5] = [
    "Root position",
    "First inversion",
    "Second inversion",
    "Third inversion",
    "Open",
];
impl Stamp {
    /// Keys of the chord on a note, lowest first. Notes past either end of the
    /// range are left out.
    pub fn keys(&self, root: u8, of: Option<Key>, voicing: usize) -> Vec<u8> {
        let of = of.filter(|_| !self.fixed);
        let root = of.map_or(root, |k| k.snap(root, Pull::Nearest));
        let low = i32::from(root);
        let mut out = vec![low];
        for choices in self.tones {
            let fits = |d: &&i32| of.is_none_or(|k| k.has(low + **d));
            // A scale without any of them has something close by.
            let near = |d: i32| of.map_or(low + d, |k| k.nth(k.index(low + d)));
            let found = choices.iter().find(fits).map(|d| low + d);
            out.push(found.unwrap_or_else(|| near(choices[0])));
        }
        out.dedup();
        match voicing {
            n @ 1..=3 => (0..n.min(out.len() - 1)).for_each(|i| out[i] += 12),
            // Every second note an octave up.
            4 => (1..out.len()).step_by(2).for_each(|i| out[i] += 12),
            _ => {}
        }
        out.retain(|k| (0..128).contains(k));
        out.sort_unstable();
        out.dedup();
        out.into_iter().map(|k| k as u8).collect()
    }
}

/// Chords by the semitones above their root, one bit each. Of several that
/// fit, the first is meant.
const CHORDS: [(&[u8], &str); 34] = [
    (&[0, 4, 7], ""),
    (&[0, 3, 7], "m"),
    (&[0, 3, 6], "dim"),
    (&[0, 4, 8], "aug"),
    (&[0, 4, 7, 11], "maj7"),
    (&[0, 3, 7, 10], "m7"),
    (&[0, 4, 7, 10], "7"),
    (&[0, 3, 6, 10], "m7b5"),
    (&[0, 3, 6, 9], "dim7"),
    (&[0, 3, 7, 11], "m(maj7)"),
    (&[0, 4, 8, 10], "7#5"),
    (&[0, 4, 8, 11], "maj7#5"),
    (&[0, 4, 6, 10], "7b5"),
    (&[0, 4, 7, 9], "6"),
    (&[0, 3, 7, 9], "m6"),
    (&[0, 2, 7], "sus2"),
    (&[0, 5, 7], "sus4"),
    (&[0, 5, 7, 10], "7sus4"),
    (&[0, 2, 4, 7], "add9"),
    (&[0, 2, 3, 7], "m(add9)"),
    (&[0, 2, 4, 7, 11], "maj9"),
    (&[0, 2, 3, 7, 10], "m9"),
    (&[0, 2, 4, 7, 10], "9"),
    (&[0, 2, 5, 7, 10], "9sus4"),
    (&[0, 1, 4, 7, 10], "7b9"),
    (&[0, 3, 4, 7, 10], "7#9"),
    (&[0, 2, 4, 7, 9], "6/9"),
    (&[0, 2, 3, 5, 7, 10], "m11"),
    (&[0, 2, 4, 7, 9, 10], "13"),
    (&[0, 2, 4, 6, 7, 11], "maj7#11"),
    // Without the fifth, which is the first to go.
    (&[0, 4, 11], "maj7"),
    (&[0, 4, 10], "7"),
    (&[0, 3, 10], "m7"),
    (&[0, 3, 11], "m(maj7)"),
];
const INTERVALS: [&str; 12] = [
    "octave",
    "minor second",
    "major second",
    "minor third",
    "major third",
    "fourth",
    "tritone",
    "fifth",
    "minor sixth",
    "major sixth",
    "minor seventh",
    "major seventh",
];
/// What some notes that sound together are called. None for a single note, or
/// for notes without a name of their own.
pub fn chord(keys: &[u8], of: Option<Key>) -> Option<String> {
    let bass = *keys.iter().min()?;
    let name = |pc: u8| of.map_or(SHARPS[usize::from(pc) % 12], |k| k.letter(pc.into()));
    let set = keys.iter().fold(0u16, |s, k| s | 1 << (k % 12));
    if set.count_ones() <= 2 {
        let other = keys.iter().filter(|k| *k % 12 != bass % 12).min();
        let other = other.or(keys.iter().find(|k| **k != bass))?;
        let interval = INTERVALS[usize::from(other - bass) % 12];
        return Some(format!("{} {interval}", name(bass)));
    }
    // From the lowest note up, so that a chord goes by its bass if it can.
    (0..12).find_map(|i| {
        let root = (bass + i) % 12;
        let turned = (set >> root | set << (12 - root)) & 0xFFF;
        let (_, suffix) = CHORDS.iter().find(|c| mask(c.0) == turned)?;
        Some(match i {
            0 => format!("{}{suffix}", name(root)),
            _ => format!("{}{suffix}/{}", name(root), name(bass)),
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_has_the_scales_musicians_ask_for() {
        // As projects from before have them, by place.
        let old: [u16; 14] = [
            0b1010_1011_0101,
            0b0101_1010_1101,
            0b1001_1010_1101,
            0b1010_1010_1101,
            0b0110_1010_1101,
            0b0101_1010_1011,
            0b1010_1101_0101,
            0b0110_1011_0101,
            0b0101_0110_1011,
            0b0010_1001_0101,
            0b0100_1010_1001,
            0b0100_1110_1001,
            0b0101_0101_0101,
            0b1111_1111_1111,
        ];
        assert_eq!(old[..], SCALES.map(|s| s.steps)[..14]);
        for (i, s) in SCALES.iter().enumerate() {
            assert!(s.steps & 1 == 1 && s.steps < 1 << 12, "{}", s.name);
            assert!(s.short.len() <= 12 && s.major < 12, "{}", s.name);
            let twin = SCALES[..i].iter().find(|o| o.steps == s.steps);
            assert!(twin.is_none(), "{} is there twice", s.name);
            let names = SCALES[..i].iter().find(|o| o.name == s.name);
            assert!(names.is_none(), "{} is there twice", s.name);
        }
        assert!(SCALES.len() >= 23);
        let steps = |name: &str| {
            let s = SCALES.iter().find(|s| s.name == name).unwrap();
            let all = (0..12).filter(|i| s.steps >> i & 1 != 0);
            all.collect::<Vec<_>>()
        };
        assert_eq!(steps("diminished half-whole"), [0, 1, 3, 4, 6, 7, 9, 10]);
        assert_eq!(steps("Hungarian minor"), [0, 2, 3, 6, 7, 8, 11]);
        assert_eq!(steps("Phrygian dominant"), [0, 1, 4, 5, 7, 8, 10]);
        assert_eq!(steps("double harmonic"), [0, 1, 4, 5, 7, 8, 11]);
    }
    #[test]
    fn steps_follow_the_scale_from_anywhere() {
        let c = Key::new(0, 0);
        assert_eq!(
            [1, 2, 7, -1, -7].map(|n| c.step(60, n)),
            [62, 64, 72, 59, 48]
        );
        // C# lies between. Its first step goes to the neighbour.
        assert_eq!([1, 2, -1, -2].map(|n| c.step(61, n)), [62, 64, 60, 59]);
        assert_eq!(c.step(61, 0), 61);
        for (s, _) in SCALES.iter().enumerate() {
            for root in 0..12 {
                let k = Key::new(root, s as u8);
                for key in 0..128 {
                    let up = k.step(key, 1);
                    let next = (key + 1..).find(|n| k.has(*n)).unwrap();
                    assert_eq!(up, next);
                    let below = (-40..key).rev().find(|n| k.has(*n)).unwrap();
                    assert_eq!(k.step(key, -1), below);
                    if k.has(key) {
                        assert_eq!(k.nth(k.index(key)), key);
                        assert_eq!(k.step(key, k.count()), key + 12);
                    }
                }
            }
        }
        let snap = |key, pull| c.snap(key, pull);
        assert_eq!(
            [61, 63, 66, 60].map(|k| snap(k, Pull::Nearest)),
            [60, 62, 65, 60]
        );
        assert_eq!([61, 66].map(|k| snap(k, Pull::Up)), [62, 67]);
        assert_eq!([61, 66].map(|k| snap(k, Pull::Down)), [60, 65]);
        // At the ends of the range a note stays inside.
        let k = Key::new(1, 0);
        assert_eq!(
            (k.snap(127, Pull::Up), k.snap(127, Pull::Nearest)),
            (127, 126)
        );
    }
    #[test]
    fn keys_are_spelled_as_their_signature_has_it() {
        let label = |root, scale| Key::new(root, scale).label();
        assert_eq!(label(2, 4), "D Dorian");
        assert_eq!(label(10, 0), "Bb major");
        assert_eq!(label(1, 1), "C# natural minor");
        assert_eq!(label(3, 1), "Eb natural minor");
        assert_eq!(label(6, 0), "F# major");
        assert_eq!(label(5, 1), "F natural minor");
        assert_eq!(note_name(70, Some(Key::new(5, 0))), "Bb4");
        assert_eq!(note_name(70, Some(Key::new(7, 0))), "A#4");
        assert_eq!(note_name(61, None), "C#4");
        for minor in [false, true] {
            for fifths in -7..=7 {
                let k = Key::signed(fifths, minor);
                assert_eq!((k.fifths(), k.minor()), (fifths, minor));
                assert_eq!(k.letter(k.root.into()).contains('b'), {
                    let flat = [-7, -6, -5, -4, -3, -2, -1].contains(&fifths);
                    flat && FLATS[usize::from(k.root)].contains('b')
                });
            }
        }
        for scale in 0..SCALES.len() as u8 {
            for root in 0..12 {
                for spelling in [Spelling::Auto, Spelling::Sharps, Spelling::Flats] {
                    let k = Key {
                        spelling,
                        ..Key::new(root, scale)
                    };
                    let back = Key::parse(&k.label()).unwrap();
                    assert_eq!((back.root, back.scale), (root, scale));
                    assert_eq!(back.label(), k.label());
                }
            }
        }
        assert_eq!(Key::parse("H major"), None);
        assert_eq!(Key::parse("C"), None);
    }
    #[test]
    fn changes_follow_the_time_they_are_in() -> Result<()> {
        let (c, d, e) = (Key::new(0, 0), Key::new(2, 4), Key::new(4, 1));
        let mut t = Tonal::default();
        assert!(t.is_default() && t.at(500).is_none());
        t.set(0, Some(c));
        t.change(1000, Some(d))?;
        t.change(3000, None)?;
        t.change(2000, Some(e))?;
        assert!(t.valid());
        let at = |t: &Tonal| [0, 999, 1000, 2500, 3000].map(|f| t.at(f));
        assert_eq!(at(&t), [Some(c), Some(c), Some(d), Some(e), None]);
        assert_eq!(
            (t.next(0), t.next(1000), t.next(3000)),
            (Some(1000), Some(2000), None)
        );
        // Without the time from 500 to 2500, E minor follows C major.
        let mut cut = t.clone();
        cut.close(500, 2500);
        assert_eq!(
            [499, 500, 999, 1000].map(|f| cut.at(f)),
            [Some(c), Some(e), Some(e), None]
        );
        let mut wide = t.clone();
        wide.open(1000, 100);
        assert_eq!(
            [1099, 1100, 3100].map(|f| wide.at(f)),
            [Some(c), Some(d), None]
        );
        // A copied stretch brings its keys, and what follows keeps its own.
        let piece = t.slice(500, 1500);
        t.lay(&piece, 4000, 1000)?;
        assert_eq!(
            [3999, 4000, 4500, 5000].map(|f| t.at(f)),
            [None, Some(c), Some(d), None]
        );
        assert!(t.valid());
        let text = serde_json::to_string(&t)?;
        assert_eq!(serde_json::from_str::<Tonal>(&text)?, t);
        t.marks[0].frame = 0;
        assert!(!t.valid());
        Ok(())
    }
    #[test]
    fn chords_have_names_and_stamps_fit_the_key() {
        let name = |keys: &[u8]| chord(keys, None);
        assert_eq!(name(&[60, 64, 67]).as_deref(), Some("C"));
        assert_eq!(name(&[57, 60, 64, 67]).as_deref(), Some("Am7"));
        assert_eq!(name(&[60, 64, 67, 69]).as_deref(), Some("C6"));
        assert_eq!(name(&[64, 67, 72]).as_deref(), Some("C/E"));
        assert_eq!(name(&[59, 62, 65, 67]).as_deref(), Some("G7/B"));
        assert_eq!(name(&[60, 67]).as_deref(), Some("C fifth"));
        assert_eq!(name(&[60, 72]).as_deref(), Some("C octave"));
        assert_eq!(name(&[60]), None);
        assert_eq!(name(&[60, 61, 62, 63]), None);
        let f = Some(Key::new(5, 0));
        assert_eq!(chord(&[58, 62, 65], f).as_deref(), Some("Bb"));
        let c = Some(Key::new(0, 0));
        let triads = [60, 62, 64, 65, 67, 69, 71].map(|k| {
            let keys = STAMPS[0].keys(k, c, 0);
            chord(&keys, c).unwrap()
        });
        assert_eq!(triads, ["C", "Dm", "Em", "F", "G", "Am", "Bdim"]);
        let sevenths = [60, 62, 67, 71].map(|k| chord(&STAMPS[1].keys(k, c, 0), c).unwrap());
        assert_eq!(sevenths, ["Cmaj7", "Dm7", "G7", "Bm7b5"]);
        assert_eq!(STAMPS[0].keys(60, c, 1), [64, 67, 72]);
        assert_eq!(STAMPS[0].keys(60, c, 4), [60, 67, 76]);
        // C# is not in the key, so the chord stands on C.
        assert_eq!(STAMPS[0].keys(61, c, 0), [60, 64, 67]);
        assert_eq!(STAMPS[9].keys(61, c, 0), [61, 64, 68]);
        assert_eq!(STAMPS[0].keys(125, None, 0), [125]);
        for s in &STAMPS {
            for (i, _) in SCALES.iter().enumerate() {
                let k = Key::new(3, i as u8);
                let keys = s.keys(63, Some(k), 0);
                assert!(!keys.is_empty() && (s.fixed || keys.iter().all(|x| k.has((*x).into()))));
            }
        }
    }
}

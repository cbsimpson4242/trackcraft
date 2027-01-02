// SPDX-License-Identifier: GPL-3.0-or-later
//! What a result is heard with that has no notes of its own: a line, a pair of
//! chords, one long note or a few strokes, by the category that it is in.
use super::*;
use session::{Note, STEP};

/// Steps of a sixteenth, keys and velocities. All of them are two bars long.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Phrase {
    /// A line that goes up and down, and a chord behind it.
    Line,
    /// The same without the chord, two octaves below.
    Low,
    /// Two chords, one for each bar.
    Chords,
    /// A chord that is held all the time, for what moves by itself.
    Held,
    /// One note that stays, and another far above it.
    Long,
    /// One sound struck again and again, harder and softer.
    Struck,
}
impl Phrase {
    /// What fits to a category of the library.
    pub fn of(category: &str) -> Self {
        match category {
            "Bass" => Self::Low,
            "Pad" | "Strings" | "Choir" | "Organ" => Self::Chords,
            "Rhythm" => Self::Held,
            "Texture" | "Effect" => Self::Long,
            "Percussion" | "Drums" => Self::Struck,
            _ => Self::Line,
        }
    }
    pub fn notes(self) -> Vec<Note> {
        let note = |(step, len, key, velocity): (u32, u32, u8, u8)| Note {
            tick: step * STEP,
            key,
            len: len * STEP,
            velocity,
            expression: Default::default(),
            ops: Default::default(),
        };
        let line = [0, 3, 7, 12, 10, 7, 3, 7].into_iter().enumerate();
        let line = move |low: u8| line.clone().map(move |(i, up)| (i as u32 * 2, 2, low + up, 92));
        let chord = |at: u32, len: u32, keys: &[u8]| {
            let all = keys.iter().map(|k| (at, len, *k, 86));
            all.collect::<Vec<_>>()
        };
        let all: Vec<_> = match self {
            Self::Line => line(60).chain(chord(16, 12, &[60, 63, 67, 72])).collect(),
            Self::Low => line(36).chain(chord(16, 12, &[36])).collect(),
            Self::Chords => {
                let first = chord(0, 15, &[48, 60, 63, 67]);
                first.into_iter().chain(chord(16, 14, &[44, 60, 63, 68])).collect()
            }
            Self::Held => chord(0, 30, &[48, 55, 60, 63]),
            Self::Long => vec![(0, 30, 48, 92), (12, 16, 67, 80)],
            Self::Struck => [
                (0, 110),
                (4, 80),
                (6, 60),
                (8, 110),
                (12, 90),
                (14, 50),
                (16, 120),
                (19, 70),
                (22, 100),
                (24, 127),
            ]
            .map(|(step, velocity)| (step, 1, 60, velocity))
            .to_vec(),
        };
        all.into_iter().map(note).collect()
    }
}

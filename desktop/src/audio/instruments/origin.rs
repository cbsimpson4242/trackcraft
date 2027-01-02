// SPDX-License-Identifier: GPL-3.0-or-later
//! What a file said about the sound that came out of it: who made it, what
//! kind of sound it is and the words that it is found by. It changes nothing
//! that is heard. A preset that is saved of the sound begins with these words,
//! and so does a file that is written of it.
use serde::{Deserialize, Serialize};

/// Longest texts, in characters, and how many words.
const LINE: usize = 80;
const TEXT: usize = 2_000;
const WORDS: usize = 32;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Origin {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub category: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub maker: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub comment: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
}
impl Origin {
    /// Without what is too long or said twice. None if nothing is left.
    pub fn tidy(mut self) -> Option<Self> {
        let line = |s: &str| {
            let clean = s.chars().map(|c| if c.is_control() { ' ' } else { c });
            let all: String = clean.collect();
            let short: String = all.trim().chars().take(LINE).collect();
            short.trim_end().to_string()
        };
        self.category = line(&self.category);
        self.maker = line(&self.maker);
        let text: String = self.comment.trim().chars().take(TEXT).collect();
        self.comment = text.trim_end().into();
        let mut tags: Vec<String> = vec![];
        for t in self.tags.iter().map(|t| line(t)) {
            let known = tags.iter().any(|x| x.eq_ignore_ascii_case(&t));
            if !t.is_empty() && !known && tags.len() < WORDS {
                tags.push(t);
            }
        }
        self.tags = tags;
        Some(self).filter(|o| *o != Self::default())
    }
    pub(super) fn valid(&self) -> bool {
        let short = |s: &String| s.chars().count() <= LINE;
        short(&self.category)
            && short(&self.maker)
            && self.comment.chars().count() <= TEXT
            && self.tags.len() <= WORDS
            && self.tags.iter().all(short)
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! What is written on a patch: free text, and coloured frames that hold parts
//! of it together. Neither changes the sound.
use super::*;

/// Most texts, and most frames, on one patch.
pub const MAX_REMARKS: usize = 256;
pub const MAX_TEXT: usize = 400;
/// Largest frame in grid units.
const MAX_SIZE: u16 = 16000;

/// Text at a place of its own, in grid units.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Note {
    pub at: [i16; 2],
    pub text: String,
    /// As a heading that can be read from afar.
    #[serde(default, skip_serializing_if = "is_default")]
    pub large: bool,
}
/// Characters in one line of a text on the canvas, and half as many in one that
/// is large.
pub const LINE: usize = 34;
/// The lines a text is shown in.
pub fn lines(text: &str, large: bool) -> Vec<String> {
    let room = if large { LINE / 2 } else { LINE };
    let mut out = vec![];
    for part in text.split('\n') {
        let mut line = String::new();
        for word in part.split(' ') {
            if !line.is_empty() && line.chars().count() + word.chars().count() >= room {
                out.push(std::mem::take(&mut line));
            }
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
        out.push(line);
    }
    out
}
/// A coloured frame with a title. Nodes that lie in it move along with it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Frame {
    pub at: [i16; 2],
    pub size: [u16; 2],
    /// Place among the colours that tracks may have.
    #[serde(default, skip_serializing_if = "is_default")]
    pub colour: u8,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
}
impl Frame {
    /// The place lies in the frame.
    pub fn holds(&self, at: [i16; 2]) -> bool {
        let inside = |k: usize| {
            let (at, from) = (at[k] as i32, self.at[k] as i32);
            (from..from + self.size[k] as i32).contains(&at)
        };
        inside(0) && inside(1)
    }
}
fn placed(at: &[i16; 2]) -> bool {
    at.iter().all(|v| (-MAX_PLACE..=MAX_PLACE).contains(v))
}
fn plain(text: &str) -> bool {
    text.chars().count() <= MAX_TEXT && !text.contains(|c: char| c.is_control() && c != '\n')
}
impl Patch {
    fn room_for(texts: usize, frames: usize) -> Result<()> {
        ensure!(
            texts.max(frames) <= MAX_REMARKS,
            "A patch has up to {MAX_REMARKS} texts and as many frames",
            MAX_REMARKS);
        Ok(())
    }
    pub(super) fn check_remarks(&self) -> Result<()> {
        Self::room_for(self.remarks.len(), self.regions.len())?;
        let good = |r: &Note| placed(&r.at) && plain(&r.text) && !r.text.is_empty();
        ensure!(self.remarks.iter().all(good), "A text cannot be shown");
        let good = |f: &Frame| {
            placed(&f.at)
                && f.size.iter().all(|v| (1..=MAX_SIZE).contains(v))
                && plain(&f.title)
                && !f.title.contains('\n')
        };
        ensure!(self.regions.iter().all(good), "A frame cannot be shown");
        Ok(())
    }
    /// Take over what is written on another patch, moved by some grid units.
    pub(super) fn join_remarks(&mut self, piece: &Self, by: [i16; 2]) -> Result<()> {
        let texts = self.remarks.len() + piece.remarks.len();
        Self::room_for(texts, self.regions.len() + piece.regions.len())?;
        let shift = |at: [i16; 2]| {
            let fit = |v: i16, d: i16| v.saturating_add(d).clamp(-MAX_PLACE, MAX_PLACE);
            [fit(at[0], by[0]), fit(at[1], by[1])]
        };
        let texts = piece.remarks.iter();
        self.remarks.extend(texts.map(|r| Note {
            at: shift(r.at),
            ..r.clone()
        }));
        let frames = piece.regions.iter();
        self.regions.extend(frames.map(|f| Frame {
            at: shift(f.at),
            ..f.clone()
        }));
        Ok(())
    }
}

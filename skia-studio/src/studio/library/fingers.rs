// SPDX-License-Identifier: GPL-3.0-or-later
//! Fingers in the library: they turn its pages, hear a file with a tap and
//! carry one out.
use super::*;

/// Tools of the page before its files.
const FILES: usize = 8;

impl Studio {
    /// The file that a row of the page stands for.
    pub(in crate::studio) fn library_row(&self, i: usize) -> Option<PathBuf> {
        if !self.library_active() || self.library.prompt().is_some() {
            return None;
        }
        let n = i.checked_sub(FILES)?;
        self.library.results().nth(n).map(|e| e.path.clone())
    }
    pub(in crate::studio) fn library_turn(&mut self, d: i32) {
        if self.library_active() && self.library.prompt().is_none() {
            let last = self.library.pages() as i32 - 1;
            self.library.page = (self.library.page as i32 + d).clamp(0, last) as usize;
        }
    }
    /// A tap on a file that can be heard plays it, and a second one stops it.
    pub(in crate::studio) fn library_tap(&mut self, path: &Path) -> Result<()> {
        match Kind::of(path) {
            Some(Kind::Sample | Kind::Midi) => self.library_preview(),
            _ => Ok(()),
        }
    }
}

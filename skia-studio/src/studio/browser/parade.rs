// SPDX-License-Identifier: GPL-3.0-or-later
//! Hearing all results of the browser one after the other, a few seconds each.
//! It goes through what the filters leave, so with a category chosen it plays
//! that category. It is the preview of `hear.rs` that is heard, and like that it
//! touches no project.
use super::*;
use crate::audio::preview::Phase;

/// So long each of them is heard, in seconds. That is two bars at 120 beats a
/// minute and what rings on after them for a moment.
pub const EACH: f64 = 5.;

/// Where it is. Whoever chooses another result ends it.
pub(super) struct Parade {
    id: String,
    /// How many were heard, this one with them.
    heard: usize,
}
/// What goes on by itself. A plug-in is not started for it, and whole projects
/// are long.
fn fits(i: &Item) -> bool {
    let silent = matches!(
        i.what,
        What::Plugin | What::Project | What::Preset(Kind::Curve | Kind::Shape)
    );
    !silent && i.trouble.is_none() && !matches!(i.origin, Origin::Offered(..))
}
impl Studio {
    pub fn parading(&self) -> bool {
        self.browser.hear.parade.is_some()
    }
    /// Begin with the chosen result, or stop.
    pub(super) fn parade_toggle(&mut self) -> Result<()> {
        if let Some(t) = self.browser.hear.parade.take() {
            self.hear_stop();
            self.status = said!("Stopped after {what}", what = arrange::count(t.heard, "result"));
            return Ok(());
        }
        ensure!(
            self.browser.goal.is_none(),
            "Here each result is tried in place of a device. Go through them with the arrows"
        );
        let all = self.browser.count();
        ensure!(all > 0, "Nothing was found that could be heard");
        // From the last one it begins again at the top.
        let from = if self.browser.at + 1 < all { self.browser.at } else { 0 };
        ensure!(
            self.parade_go(from, 0)?,
            "None of these results can be heard by itself"
        );
        Ok(())
    }
    /// The next one that can be heard, from a place in the list on. False if
    /// there is none.
    fn parade_go(&mut self, from: usize, heard: usize) -> Result<bool> {
        let found = self.browser.found.as_ref();
        let next = found.and_then(|f| {
            let mut left = (from..f.len()).filter_map(|i| Some((i, f.item(i)?.clone())));
            left.find(|x| fits(&x.1))
        });
        let Some((at, item)) = next else {
            return Ok(false);
        };
        self.browser.focus = RESULTS;
        self.browser.at = at;
        self.browser_step();
        self.browser.settled = None;
        let (all, a) = (self.browser.count(), &item.about);
        let mut text = told!("{number} of {all}   •   {name}", number = at + 1, all, name = item.called());
        if !a.comment.is_empty() {
            text = told!("{text}   •   {about}", text, about = lang::known(&a.comment));
        }
        let id = item.id.clone();
        self.hear_item(item)?;
        self.status = text.into();
        self.browser.hear.parade = Some(Parade {
            id,
            heard: heard + 1,
        });
        Ok(true)
    }
    /// Go on when it was heard for long enough, is over or could not be heard.
    pub(super) fn parade_tick(&mut self) -> Result<()> {
        let Some(t) = &self.browser.hear.parade else {
            return Ok(());
        };
        if self.browser.item().is_none_or(|i| i.id != t.id) {
            self.browser.hear.parade = None;
            return Ok(());
        }
        let over = match &self.browser.hear.phase {
            Phase::Ended | Phase::Failed(_) => true,
            Phase::Sounding => self.hearing().is_some_and(|h| h.1 >= EACH),
            Phase::Idle | Phase::Preparing => false,
        };
        if !over {
            return Ok(());
        }
        let heard = t.heard;
        let gone = self.parade_go(self.browser.at + 1, heard);
        if !matches!(gone, Ok(true)) {
            self.hear_stop();
            self.status = said!("{what} heard   •   That was the last", what = arrange::count(heard, "result"));
        }
        gone.map(drop)
    }
}

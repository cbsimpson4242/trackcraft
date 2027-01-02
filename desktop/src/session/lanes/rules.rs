// SPDX-License-Identifier: GPL-3.0-or-later
//! What the curve of a lane does when clips or time are moved. There is one rule
//! for each lane that has one of its own, and that of the project, which is
//! `Shared::follow`, for all others.
//!
//! |          | clips move, are copied, cut  | time is put in or taken out |
//! |----------|------------------------------|-----------------------------|
//! | follows  | goes along                   | goes along                  |
//! | stays    | stays                        | goes along                  |
//! | locked   | stays, and says so           | stays, and says so          |
//!
//! - "Along" is what happens to the clips: a stretch that goes, is copied,
//!   deleted, cropped, turned around, stretched or cut takes its curve along.
//! - A curve that goes to another track lands in the lane of the same setting
//!   there. A lane with a rule of its own takes it only if that rule is to
//!   follow. One without takes it if the project wants that or the lane that it
//!   comes from says so itself, and then has that rule as well.
//! - The lanes of a folder's bus go along with the blocks of clips that its row
//!   shows, see `groups.rs`. They do so only by a rule of their own.
//! - A change of tempo leaves every lane on its beats, a locked one, too.
//! - Drawing, recording and erasing in the lane itself is no edit of clips. It
//!   works in every lane.
use crate::lang::say;
use super::*;
use crate::audio::automation::Point;

/// What a curve does when clips or time are moved.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Rule {
    Follows,
    Stays,
    Locked,
}
impl Rule {
    #[cfg(test)]
    pub const ALL: [Self; 3] = [Self::Follows, Self::Stays, Self::Locked];
    pub fn name(self) -> &'static str {
        match self {
            Self::Follows => "Follows clips",
            Self::Stays => "Stays",
            Self::Locked => "Locked",
        }
    }
    pub fn says(self) -> &'static str {
        match self {
            Self::Follows => "goes along with the clips above it",
            Self::Stays => "stays where it is when clips move, and goes along with time",
            Self::Locked => "is not changed by any edit of clips or time",
        }
    }
}

impl Shelf {
    /// The rule that a lane has of its own.
    pub fn rule(&self, param: &Param) -> Option<Rule> {
        let own = self.rules.iter().find(|r| r.0 == *param);
        own.map(|r| r.1)
    }
    pub fn set_rule(&mut self, param: &Param, rule: Option<Rule>) {
        let at = self.rules.iter().position(|r| r.0 == *param);
        match (at, rule) {
            (Some(i), Some(rule)) => self.rules[i].1 = rule,
            (Some(i), None) => drop(self.rules.remove(i)),
            (None, Some(rule)) => self.rules.push((param.clone(), rule)),
            (None, None) => {}
        }
    }
    /// As `open`. A lane that is new gets this rule, if there is one.
    pub fn open_with(&mut self, param: &Param, rule: Option<Rule>) -> usize {
        if rule.is_some() {
            self.set_rule(param, rule);
        }
        self.open(param)
    }
    fn has(&self, rule: Rule) -> bool {
        self.rules.iter().any(|r| r.1 == rule)
    }
}

/// Locked curves as they were before an edit of time, with the tempo map that
/// they were on.
type Kept = (Vec<Section>, Vec<(Owner, Param, Vec<Point>, Option<autoclips::Held>)>);

impl Session {
    /// What the project wants for lanes without a rule of their own.
    pub fn usual_rule(&self) -> Rule {
        match self.strands.follow {
            true => Rule::Follows,
            false => Rule::Stays,
        }
    }
    /// What the curve of a setting does when clips or time are moved.
    pub fn rule(&self, owner: Owner, param: &Param) -> Rule {
        let own = self.shelf(owner).rule(param);
        own.unwrap_or_else(|| self.usual_rule())
    }
    pub fn follows(&self, owner: Owner, param: &Param) -> bool {
        self.rule(owner, param) == Rule::Follows
    }
    pub fn locked(&self, owner: Owner, param: &Param) -> bool {
        self.shelf(owner).rule(param) == Some(Rule::Locked)
    }
    /// Some curve of an owner may go along with clips.
    pub fn goes_along(&self, owner: Owner) -> bool {
        self.strands.follow || self.shelf(owner).has(Rule::Follows)
    }
    /// Some curve of some track or folder may go along, or is locked and says
    /// that it does not.
    pub fn any_along(&self) -> bool {
        let buses = self.strands.buses.iter().flat_map(|b| &b.1.rules);
        let rules = self.tracks.iter().flat_map(|t| &t.lane.strands.rules).chain(buses);
        self.strands.follow || rules.into_iter().any(|r| r.1 != Rule::Stays)
    }
    /// Curves of an owner that go along with clips.
    pub(in crate::session) fn go_along(&self, owner: Owner) -> Vec<Param> {
        if !self.goes_along(owner) {
            return vec![];
        }
        let mut all = self.drawn(owner);
        all.retain(|p| self.follows(owner, p));
        all
    }
    /// Those that go along where clips move, but not time. A folder has no
    /// clips of its own, so its lanes have to say it themselves.
    pub(in crate::session) fn with_clips(&self, owner: Owner) -> Vec<Param> {
        let mut all = self.go_along(owner);
        all.retain(|p| self.with_clip(owner, p));
        all
    }
    pub(in crate::session) fn with_clip(&self, owner: Owner, param: &Param) -> bool {
        self.clip_rule(owner, param) == Rule::Follows
    }
    /// The rule of a lane as it counts when clips move.
    pub fn clip_rule(&self, owner: Owner, param: &Param) -> Rule {
        let own = self.shelf(owner).rule(param);
        own.unwrap_or_else(|| match owner {
            Owner::Bus(_) => Rule::Stays,
            _ => self.usual_rule(),
        })
    }
    /// Whether the lane of a setting takes what a clip brings along. `own` says
    /// that the lane it comes from follows clips by a rule of its own.
    pub(in crate::session) fn welcomes(&self, owner: Owner, param: &Param, own: bool) -> bool {
        match self.shelf(owner).rule(param) {
            Some(rule) => rule == Rule::Follows,
            None => own || self.strands.follow,
        }
    }
    /// Remember that a lane is locked and would have been changed.
    pub(in crate::session) fn kept_locked(&mut self, owner: Owner, param: &Param) {
        let name = auto::info(self, owner, param).map(|i| i.label());
        let name = name.unwrap_or_else(|| say("A setting").into());
        if !self.strands.kept.contains(&name) {
            self.strands.kept.push(name);
        }
    }
    /// The same for all locked lanes of a track or folder that move over a
    /// stretch, where they would have gone along with clips otherwise.
    pub(in crate::session) fn kept_over(&mut self, owner: Owner, span: (u64, u64)) {
        if !self.shelf(owner).has(Rule::Locked) {
            return;
        }
        for p in self.drawn(owner) {
            if self.locked(owner, &p) {
                let all = auto::points(self, owner, &p).unwrap_or_default();
                if auto::stirs(&all, span) {
                    self.kept_locked(owner, &p);
                }
            }
        }
    }
    /// No lane has a rule of its own any more, in a copy that is made to be
    /// written out and not to be kept.
    pub(in crate::session) fn unruled(&mut self) {
        let tracks = self.tracks.iter_mut().map(|t| &mut t.lane.strands);
        let buses = self.strands.buses.iter_mut().map(|b| &mut b.1);
        tracks.chain(buses).for_each(|f| f.rules.clear());
    }
    fn lock(&self) -> Option<Kept> {
        let mut all = vec![];
        for owner in self.owners() {
            for (param, rule) in &self.shelf(owner).rules {
                if *rule == Rule::Locked && *param != Param::Tempo {
                    let points = auto::points(self, owner, param).unwrap_or_default();
                    let held = self.held(owner, param).cloned();
                    all.push((owner, param.clone(), points, held));
                }
            }
        }
        (!all.is_empty()).then(|| (self.sections(), all))
    }
    /// An edit of time that leaves locked lanes as they are. Where it brings
    /// another tempo, they stay on their beats.
    pub(in crate::session) fn around_locks<T>(
        &mut self,
        edit: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        let Some((before, all)) = self.lock() else {
            return edit(self);
        };
        let out = edit(self)?;
        let after = self.sections();
        let to = |x: u64| tempo::frame(&after, tempo::snapped(&before, x as i64));
        for (owner, param, mut points, mut held) in all {
            if before != after {
                points.iter_mut().for_each(|p| p.at = to(p.at));
                auto::unmet(&mut points);
                held.iter_mut().for_each(|h| h.carry(&to));
            }
            let now = auto::points(self, owner, &param).unwrap_or_default();
            if now == points && self.held(owner, &param) == held.as_ref() {
                continue;
            }
            self.kept_locked(owner, &param);
            match held {
                // On another map its curve is made anew from the automation
                // clips, as for every other lane.
                Some(h) if before != after => self.edit_blocks(owner, &param, |now, _| {
                    *now = h;
                    Ok(())
                })?,
                held => {
                    self.drop_blocks(owner, &param);
                    auto::store_whole(self, owner, &param, points)?;
                    held.into_iter().for_each(|h| self.put_held(owner, h));
                }
            }
        }
        Ok(out)
    }
}

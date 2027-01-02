// SPDX-License-Identifier: GPL-3.0-or-later
//! What a lane does when clips or time are moved, as it is chosen: the key at
//! its head, the button above it, the commands, and what lanes that are new get
//! from the settings. What the rules mean is in `session/lanes/rules.rs`.
use super::*;
use crate::session::lanes::rules::Rule;

/// In the order in which they are stepped through. None is that of the project.
const STEPS: [Option<Rule>; 4] = [
    None,
    Some(Rule::Follows),
    Some(Rule::Stays),
    Some(Rule::Locked),
];
const NO_RULE: &str = "The tempo always goes with time";
/// Some curves, by whom they belong to and what they move.
type Curves = Vec<(Owner, Param)>;

fn no_rule(owner: Owner) -> &'static str {
    match owner.host() {
        Owner::Bus(_) => "No rule",
        _ => "As project",
    }
}
impl Studio {
    /// The rule for a lane that is about to be opened, if it is a new one.
    pub(in crate::studio) fn lane_new_rule(&self, owner: Owner, param: &Param) -> Option<Rule> {
        self.lane_rule_in(&self.now.session, owner, param)
    }
    /// A curve got other points since this project. If it began without a lane
    /// that was opened for it, as those below the strips of the mixer do, it
    /// gets the rule of new lanes now.
    pub(super) fn lane_begun(&mut self, was: &Session, owner: Owner, param: &Param) {
        if let Some(rule) = self.lane_rule_in(was, owner, param) {
            let s = &mut self.now.session;
            let shelf = s.shelf(owner);
            if shelf.at(param).is_none() && shelf.rule(param).is_none() {
                s.with_shelf(owner, |f| f.set_rule(param, Some(rule)));
            }
        }
    }
    fn lane_rule_in(&self, s: &Session, owner: Owner, param: &Param) -> Option<Rule> {
        let shelf = s.shelf(owner);
        let known = shelf.at(param).is_some() || shelf.rule(param).is_some();
        let drawn = || auto::points(s, owner, param).is_some_and(|p| !p.is_empty());
        let new = *param != Param::Tempo && !known && !drawn();
        self.prefs.set.new_lanes.rule().filter(|_| new)
    }
    /// What a lane does, in two or three words, and whether it says so itself.
    pub fn strand_rule_name(&self, owner: Owner, param: &Param) -> (&'static str, bool) {
        let own = self.now.session.shelf(owner).rule(param);
        // The switch of the project is about tracks and their clips.
        (own.map_or(no_rule(owner), Rule::name), own.is_some())
    }
    fn strand_rule_say(&mut self, place: &Place) {
        let s = &self.now.session;
        let rule = s.clip_rule(place.owner, &place.param);
        let (_, name) = self.strand_name(place.owner, &place.param);
        let own = self.strand_rule_name(place.owner, &place.param).1;
        let bus = match place.owner {
            Owner::Bus(id) => Some(id),
            _ => None,
        };
        let whose = match (own, bus) {
            (true, _) => "",
            (false, Some(_)) => ", as it has no rule",
            (false, None) => ", as the project has it",
        };
        let folder = |id: u16| s.folders.iter().any(|f| id != 0 && f.bus == id);
        let says = match (rule, bus) {
            (Rule::Follows, Some(id)) if folder(id) => {
                "goes along with whole blocks of clips in its folder"
            }
            (Rule::Follows, Some(_)) => "goes along with time. There are no clips below it",
            _ => rule.says(),
        };
        self.status = format!("{name}: {}{whose}. It {says}", rule.name());
    }
    pub(super) fn strand_rule(&mut self, place: &Place, rule: Option<Rule>) -> Result<()> {
        ensure!(place.param != Param::Tempo, NO_RULE);
        self.strand_shelf("Automation when clips move", place.owner, |f| {
            f.set_rule(&place.param, rule);
        })?;
        self.strand_rule_say(place);
        Ok(())
    }
    pub(super) fn strand_rule_step(&mut self, place: &Place, d: i32) -> Result<()> {
        let now = self.now.session.shelf(place.owner).rule(&place.param);
        let none = no_rule(place.owner);
        let name = |r: &Option<Rule>| r.map_or(none, Rule::name);
        self.strand_rule(place, choices::turn(&STEPS, &now, d.signum(), name)?)
    }
    /// The same for the lane with the keys.
    pub fn strand_rule_here(&mut self, rule: Option<Rule>) -> Result<()> {
        let place = self.strand_lane()?;
        self.strand_rule(&place, rule)
    }
    pub fn strand_rule_next(&mut self, d: i32) -> Result<()> {
        let place = self.strand_lane()?;
        self.strand_rule_step(&place, d)
    }
    pub fn strand_rule_refusal(&self) -> Option<&'static str> {
        let place = self.arrange.strands.at.as_ref();
        let tempo = place.is_some_and(|p| p.param == Param::Tempo);
        tempo.then_some(NO_RULE)
    }
    /// Curves that an edit of marked time may change. An error if all of them
    /// are locked, and else the names of those that are.
    pub(in crate::studio) fn strand_unlocked(
        &self,
        all: Curves,
    ) -> Result<(Curves, Vec<String>)> {
        let locked = |c: &(Owner, Param)| self.now.session.locked(c.0, &c.1);
        let (locked, free): (Vec<_>, Vec<_>) = all.into_iter().partition(locked);
        let names: Vec<String> = locked.iter().map(|c| self.strand_name(c.0, &c.1).1).collect();
        ensure!(
            !free.is_empty() || names.is_empty(),
            "Locked: {}. Its rule for clips and time keeps it as it is",
            some_names(&names)
        );
        Ok((free, names))
    }
}
/// One or two names, or how many more there are.
pub(super) fn some_names(all: &[String]) -> String {
    match all {
        [] => String::new(),
        [one] => one.clone(),
        [one, two] => format!("{one} and {two}"),
        [one, rest @ ..] => format!("{one} and {} more curves", rest.len()),
    }
}

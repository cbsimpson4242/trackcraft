// SPDX-License-Identifier: GPL-3.0-or-later
//! What the mixer can show beside faders, sends and inserts: how a strip follows
//! its automation, and the lanes of one setting below all strips. Each window
//! chooses for itself. What is on show is part of its layout, and what it is
//! about, such as a setting of this project, goes along with its view.
//!
//! `row` has the lanes. Drawn by `workspace/strips.rs`.
use super::device::pool::{self, Which};
use super::{mixer::Lane, *};
use crate::audio::{
    automation::{self as auto, Owner, Param},
    ears::At,
    routing::Place as Whose,
};
use crate::session::rig::Way;

#[path = "strips/heeds.rs"]
mod heeds;
#[path = "strips/knobs.rs"]
pub mod knobs;
#[path = "strips/law.rs"]
mod law;
#[path = "strips/pictures.rs"]
pub mod pictures;
#[path = "strips/row.rs"]
pub mod row;
#[path = "strips/unfold.rs"]
pub mod unfold;
#[path = "strips/printed.rs"]
pub mod printed;

/// What a window shows in its mixer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Look {
    /// Height of the lanes below the strips, or none.
    #[serde(skip_serializing_if = "zero")]
    pub lanes: u16,
    /// The meters take most of each strip.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub tall: bool,
    /// Devices are shown with a picture of what they do.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub pictures: bool,
    /// Eight remote controls are on each strip.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub knobs: bool,
}
/// What the list of strips depends on, apart from the project.
pub type Built = (bool, Vec<unfold::Open>);
fn zero(n: &u16) -> bool {
    *n == 0
}
impl Look {
    pub fn plain(&self) -> bool {
        *self == Self::default()
    }
    pub fn valid(&self) -> bool {
        self.lanes == 0 || (row::LOW..=row::HIGH).contains(&self.lanes)
    }
}
/// What a window looks at in its mixer, as far as that is about this project.
#[derive(Clone, Debug, Default)]
pub struct Own {
    pub row: row::Setting,
    /// The list of what is on show is open.
    pub menu: bool,
    /// Strips whose loudness is shown, and devices that are, as far as they
    /// are in view.
    pub ears: Vec<At>,
    pub looks: Vec<Which>,
    /// Chains whose layers or pads have strips, and those strips in view.
    pub open: Vec<unfold::Open>,
    pub inner: Vec<Lane>,
    /// Strips in view, where their remote controls are shown.
    pub knobs: Option<Vec<Lane>>,
}

/// Parts of a strip that are here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Piece {
    /// How moves are written, whether curves are followed, and everything back
    /// to its curve.
    Mode,
    Read,
    Back,
}
/// Parts of the mixer that are about all strips.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    /// The list of these, and its ground.
    Menu,
    List,
    /// The lanes below the strips, on and off.
    Lanes,
    /// Meters that take most of a strip.
    Tall,
    /// Devices with small pictures.
    Pictures,
    /// Eight remote controls.
    Knobs,
    /// Their setting, and the upper edge that sets their height.
    Row(row::Of),
    Edge,
}
/// What there is to say about a setting and its curve.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sign {
    /// It follows its curve.
    Reads,
    /// It was moved by hand and stays there.
    Held,
    /// Its curve is not listened to.
    Off,
    /// A hand draws the curve now.
    Writes,
}
impl Sign {
    pub fn about(self) -> &'static str {
        match self {
            Self::Reads => "follows its automation curve",
            Self::Held => "held by hand",
            Self::Off => "its automation curve is off",
            Self::Writes => "its automation curve is written",
        }
    }
}

impl Studio {
    /// The strip that a track or bus has.
    pub(super) fn strip_owned(&self, owner: Owner) -> Option<usize> {
        let mine = |lane: Lane| match (lane, owner) {
            (Lane::Track(i), Owner::Track(k)) => i == k,
            (Lane::Folder(_, a) | Lane::Bus(a), Owner::Bus(b)) => a != 0 && a == b,
            _ => false,
        };
        let m = &self.mixer;
        if owner == Owner::PROJECT {
            return Some(m.strips.len());
        }
        m.strips.iter().position(|s| mine(s.lane))
    }
    /// Whose settings a strip has. The master is one past the last.
    pub fn strip_owner(&self, n: usize) -> Option<Owner> {
        let Some(s) = self.mixer.strips.get(n) else {
            return (n == self.mixer.strips.len()).then_some(Owner::PROJECT);
        };
        match s.lane {
            Lane::Track(i) | Lane::Layer(i, _) | Lane::Pad(i, ..) => Some(Owner::Track(i)),
            Lane::Folder(_, 0) => None,
            Lane::Folder(_, id) | Lane::Bus(id) => Some(Owner::Bus(id)),
            Lane::Stem(_) => Some(Owner::PROJECT),
        }
    }
    /// How a setting stands to its curve, if it has one.
    pub fn strand_sign(&self, owner: Owner, param: &Param) -> Option<Sign> {
        if self.hand_on(owner, param).is_some() {
            return Some(Sign::Writes);
        }
        let s = &self.now.session;
        let own = |c: &auto::Curve| c.param == *param && !c.points.is_empty();
        if !auto::curves(s, owner).iter().any(own) {
            return None;
        }
        Some(match s.shelf(owner.host()).held.contains(param) {
            true => Sign::Held,
            false if s.reads(owner, param) => Sign::Reads,
            false => Sign::Off,
        })
    }
    /// What the curve of a setting says at the playhead, whether it is followed
    /// or not.
    pub fn strand_wants(&self, owner: Owner, param: &Param) -> Option<f32> {
        let points = self.strand_points(owner, param);
        auto::value(&points, auto::home(&self.now.session, owner, self.cursor))
    }
    /// The same for a control of the mixer that is drawn.
    pub fn strip_sign(&self, a: Action) -> Option<(Sign, f32)> {
        let (owner, param) = self.parameter(a)?;
        let sign = self.strand_sign(owner, &param)?;
        Some((sign, self.strand_wants(owner, &param)?))
    }
    /// The same in words, for whoever does not see it.
    pub(super) fn strip_told(&self, a: Action) -> Option<String> {
        let (owner, param) = self.parameter(a)?;
        let (sign, wants) = self.strip_sign(a)?;
        let wants = self.strand_value(owner, &param, wants);
        Some(match sign {
            Sign::Reads | Sign::Writes => say(sign.about()).into(),
            _ => told!("{about}, which is at {wants}", about = sign.about(), wants),
        })
    }

    // -------------------------------------------------------------- what it does

    /// A part of a strip. `d` is -1 for the right button.
    pub(super) fn strip_piece(&mut self, n: usize, p: Piece, d: i32) -> Result<()> {
        self.mixer_select(n)?;
        match p {
            Piece::Mode => self.strip_mode(d),
            Piece::Read => self.strip_read(),
            Piece::Back => self.strip_back(),
        }
    }
    fn strip_host(&self) -> Result<Owner> {
        let owner = self.strip_owner(self.mixer.at);
        owner.context("This folder has no bus")
    }
    /// The next way of writing for the strip with the focus.
    pub fn strip_mode(&mut self, d: i32) -> Result<()> {
        let owner = self.strip_host()?;
        self.strand_step_mode(owner, d);
        Ok(())
    }
    pub fn strip_read(&mut self) -> Result<()> {
        let owner = self.strip_host()?;
        self.strand_listen(owner)
    }
    pub fn strip_back(&mut self) -> Result<()> {
        let owner = self.strip_host()?;
        self.strand_return(owner, None)
    }
    pub fn strip_auto_refusal(&self) -> Option<&'static str> {
        let none = self.strip_owner(self.mixer.at).is_none();
        none.then_some("This folder has no bus")
    }
    pub fn strip_back_refusal(&self) -> Option<&'static str> {
        let Some(owner) = self.strip_owner(self.mixer.at) else {
            return self.strip_auto_refusal();
        };
        let held = &self.now.session.shelf(owner).held;
        held.is_empty().then_some(strands::NOT_HELD)
    }
    pub fn strips_look(&self) -> Look {
        self.layout.strips
    }
    /// Keys go to the strips themselves.
    pub fn strips_keys(&self) -> bool {
        self.mixer_ready() && !self.strands_ready()
    }
    /// A lane below them gives the keys back.
    pub(super) fn strips_keys_back(&mut self) {
        let l = &mut self.arrange.strands;
        if l.at.as_ref().is_some_and(|p| p.cell) {
            l.focus = false;
        }
    }
    pub fn strips_menu(&mut self) -> Result<()> {
        self.mixer.own.menu = !self.mixer.own.menu;
        self.status = match self.mixer.own.menu {
            true => "Choose what the mixer of this window shows",
            false => "The list is closed",
        }
        .into();
        Ok(())
    }
    /// Close the list, if it is open where the keys go.
    pub(super) fn strips_dismiss(&mut self) -> bool {
        let open = self.mixer.own.menu && self.mixer_ready() && !self.typing();
        self.mixer.own.menu &= !open;
        open
    }
    /// What the list offers, with its name and whether it is on.
    pub fn strips_list(&self) -> Vec<(View, &'static str, bool)> {
        let look = &self.layout.strips;
        vec![
            (View::Tall, "Tall meters", look.tall),
            (View::Pictures, "Pictures of devices", look.pictures),
            (View::Knobs, "Remote controls", look.knobs),
            (
                View::Lanes,
                "Automation lanes below the strips",
                look.lanes > 0,
            ),
        ]
    }
    pub(super) fn strips_built(&self) -> Built {
        (self.layout.strips.pictures, self.mixer.own.open.clone())
    }
    pub fn law(&self) -> settings::Law {
        self.prefs.set.law
    }
    pub fn strips_tall(&mut self) -> Result<()> {
        let on = !self.layout.strips.tall;
        self.layout.strips.tall = on;
        self.layout.strips.knobs &= !on;
        if on && std::mem::take(&mut self.layout.strips.pictures) {
            self.mixer_refresh();
        }
        self.status = match on {
            true => "Tall meters   •   Backspace clears their marks",
            false => "The strips show faders, sends and inserts",
        }
        .into();
        Ok(())
    }
    /// Find out whose loudness and which devices are in view, by what was drawn
    /// last.
    fn strips_watch(&mut self) {
        self.mixer.own.ears.clear();
        self.mixer.own.looks.clear();
        self.mixer.own.inner.clear();
        self.mixer.own.knobs = None;
        if self.mixer_shown() && self.layout.strips.pictures {
            self.mixer.own.looks = self.strips_seen();
        }
        if !self.mixer_shown() {
            return;
        }
        if self.layout.strips.knobs {
            let seen = self.hits.iter().filter_map(|h| match h.action {
                Action::Strip(mixer::Part::Select(n)) => self.mixer.strips.get(usize::from(n)),
                _ => None,
            });
            self.mixer.own.knobs = Some(seen.map(|s| s.lane).collect());
        }
        let tall = self.layout.strips.tall;
        if !tall && self.mixer.own.open.is_empty() {
            return;
        }
        let (mut ears, mut looks, mut inner) = (vec![], vec![], vec![]);
        let (m, s) = (&self.mixer, &self.now.session);
        let seen = self.hits.iter().filter_map(|h| match h.action {
            Action::Strip(mixer::Part::Select(n)) => m.strips.get(usize::from(n)),
            _ => None,
        });
        for x in seen {
            inner.extend(Some(x.lane).filter(|l| l.inner()));
            if !tall {
                continue;
            }
            let (at, place, patch) = match x.lane {
                Lane::Track(i) => (At::Track(i), Whose::Track(i), &s.tracks[i].lane.sound),
                Lane::Folder(_, id) | Lane::Bus(id) => match s.routing.index(id) {
                    Some(i) => (At::Bus(i), Whose::Bus(i), &s.routing.buses[i].effects),
                    None => continue,
                },
                Lane::Layer(i, way) => {
                    let t = s.tracks.get(i);
                    let l = t.and_then(|t| t.lane.within(way.path()));
                    looks.extend(l.and_then(|l| {
                        let mut all = (0..l.sound.len()).filter_map(|k| l.sound.module(k));
                        let m = all.find(|m| pool::reports(m.kind).is_some())?;
                        Some((Whose::Track(i), way, m.id))
                    }));
                    continue;
                }
                Lane::Stem(_) | Lane::Pad(..) => continue,
            };
            ears.push(at);
            let first = (0..patch.len()).filter_map(|k| patch.module(k));
            let first = first.into_iter().find(|m| pool::reports(m.kind).is_some());
            looks.extend(first.map(|m| (place, Way::default(), m.id)));
        }
        if tall {
            (self.mixer.own.ears, self.mixer.own.looks) = (ears, looks);
        }
        self.mixer.own.inner = inner;
    }
    /// What all windows look at together is measured, and the rest is not.
    /// Then the levels of the strips get what was found.
    pub(super) fn strips_tick(&mut self, fall: f32) {
        self.strips_watch();
        let own = |o: &Own| (o.ears.clone(), o.looks.clone(), o.inner.clone());
        let mine = self.mixer_shown().then(|| own(&self.mixer.own));
        let others = self.windows.others().filter(|o| o.mixes());
        let (mut ears, mut looks, mut inner) = (vec![], vec![], vec![]);
        for (a, b, c) in mine.into_iter().chain(others.map(|o| own(o.beside()))) {
            ears.extend(a);
            looks.extend(b);
            inner.extend(c);
        }
        let mine = self.mixer.own.knobs.clone();
        let beside = self.windows.others().filter(|o| o.mixes());
        let knobs = beside.filter_map(|o| o.beside().knobs.clone()).chain(mine);
        let knobs = knobs.reduce(|a, b| [a, b].concat());
        self.knobs_tick(knobs.as_deref());
        self.inner_tick(&inner, fall);
        self.pool_tick(&looks);
        if let Some(p) = self.handplay.sounding(&self.play) {
            p.levels().ears.want(&ears);
            if !ears.is_empty() {
                p.levels().ears.listen();
            }
        }
        let told = |at: At| self.handplay.sounding(&self.play).and_then(|p| p.levels().ears.told(at));
        for at in ears {
            let told = told(at);
            let level = match at {
                At::Track(i) => self.mixer.tracks.get_mut(i),
                At::Bus(i) => self.mixer.buses.get_mut(i).map(|b| &mut b.1),
            };
            let Some(level) = level else { continue };
            level.short = told.map(|t| t.short);
            if let Some(t) = told {
                level.top = Some(level.top.unwrap_or(0.).max(t.peak));
            }
        }
        for which in looks {
            let cut = self
                .mixer
                .pool
                .find(which)
                .filter(|s| pool::reports(s.shown.module.kind).is_some());
            let cut = cut.map(|s| s.cut());
            let level = match which.0 {
                Whose::Track(i) if inner.contains(&Lane::Layer(i, which.1)) => {
                    let mut own = self.mixer.inner.iter_mut();
                    let own = own.find(|l| l.0 == Lane::Layer(i, which.1));
                    own.map(|l| &mut l.1)
                }
                Whose::Track(i) => self.mixer.tracks.get_mut(i),
                Whose::Bus(i) => self.mixer.buses.get_mut(i).map(|b| &mut b.1),
            };
            // The first of several is what a meter shows.
            if let Some(l) = level.filter(|l| l.cut.is_none()) {
                l.cut = cut;
            }
        }
    }
    pub(super) fn strips_view(&mut self, part: View, d: i32) -> Result<()> {
        match part {
            View::Menu => self.strips_menu(),
            View::List => Ok(()),
            View::Lanes => self.row_toggle(),
            View::Tall => self.strips_tall(),
            View::Pictures => self.strips_pictures(),
            View::Knobs => self.strips_knobs(),
            View::Row(of) => self.row_about(of, d),
            View::Edge => Ok(()),
        }
    }
}

#[cfg(test)]
#[path = "strips/meter_tests.rs"]
mod meter_tests;
#[cfg(test)]
#[path = "strips/picture_tests.rs"]
mod picture_tests;
#[cfg(test)]
#[path = "strips/reach_tests.rs"]
pub mod reach_tests;
#[cfg(test)]
#[path = "strips/tests.rs"]
pub mod tests;

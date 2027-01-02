// SPDX-License-Identifier: GPL-3.0-or-later
//! The lanes below the strips: one setting for all of them, over the time that
//! the arrangement shows. They are lanes like those there, with their tools,
//! keys and steps to undo, see `studio/lanes.rs`. Only their place is another
//! one, which `Place::cell` says, and that is where they were drawn last.
use super::*;
use crate::studio::{
    arrange::Part as Spot,
    strands::{Part, Place, Seen},
};

/// Lowest, highest and usual height of the lanes with their bar.
pub const LOW: u16 = 84;
pub const HIGH: u16 = 420;
const USUAL: u16 = 132;
/// The bar with their setting and the tools.
pub fn bar() -> f32 {
    crate::touch::room::or(22., 34.)
}
/// Name and value above each lane.
pub const HEAD: f32 = 16.;

/// The setting that the lanes are about.
#[derive(Clone, Debug, PartialEq)]
pub struct Setting(pub Param);
impl Default for Setting {
    fn default() -> Self {
        Self(Param::Volume)
    }
}
/// Quick ways to a setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Of {
    Volume,
    Pan,
    Mute,
    /// The sends of the strip with the focus, one after the other.
    Send,
    /// What was moved last.
    Last,
    /// Any, from the list.
    Find,
}
impl Of {
    pub const ALL: [Self; 6] = [
        Self::Volume,
        Self::Pan,
        Self::Mute,
        Self::Send,
        Self::Last,
        Self::Find,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Volume => "Volume",
            Self::Pan => "Pan",
            Self::Mute => "Mute",
            Self::Send => "Sends",
            Self::Last => "Last moved",
            Self::Find => "Find",
        }
    }
    pub fn about(self) -> &'static str {
        match self {
            Self::Volume => "Lanes of the faders",
            Self::Pan => "Lanes of the pans",
            Self::Mute => "Lanes of the mutes",
            Self::Send => {
                "Lanes of a send. Click again for the next one, right-click goes back one"
            }
            Self::Last => "Lanes of the setting that was moved last",
            Self::Find => "Find any setting of the chosen strip",
        }
    }
    /// It is what this setting is.
    pub fn is(self, p: &Param) -> bool {
        match self {
            Self::Volume => *p.base() == Param::Volume,
            Self::Pan => *p.base() == Param::Balance,
            Self::Mute => *p.base() == Param::Mute,
            Self::Send => matches!(p.base(), Param::Send(_)),
            Self::Last | Self::Find => false,
        }
    }
}

impl Studio {
    /// The lanes are on show, below the strips of this window.
    pub(in crate::studio) fn row_shown(&self) -> bool {
        self.layout.strips.lanes > 0 && self.mixer_shown()
    }
    /// What the lane below a strip is about, if that has the setting.
    pub fn row_param(&self, n: usize) -> Option<(Owner, Param)> {
        let param = &self.mixer.own.row.0;
        if let Some(Lane::Stem(k)) = self.mixer.strips.get(n).map(|s| s.lane) {
            // The fader of a type is its trim.
            return self.stem_fader(k).filter(|_| *param == Param::Volume);
        }
        let owner = self.strip_owner(n)?;
        // Layers and pads have the usual ones at places of their own.
        let own = self.mixer.strips.get(n).map(|s| s.lane).filter(|l| l.inner());
        let own = match own {
            Some(lane) => Some(lane.setting(param.clone())?),
            None => None,
        };
        let param = own.as_ref().unwrap_or(param);
        let s = &self.now.session;
        let there = auto::info(s, owner, param).is_some() && auto::fixed(s, owner, param).is_none();
        there.then(|| (owner, param.clone()))
    }
    /// The strip with this lane, whether it is in view or not.
    pub fn strip_with(&self, p: &Place) -> Option<usize> {
        if !p.cell || !self.row_shown() {
            return None;
        }
        let is = |n: &usize| {
            self.row_param(*n)
                .is_some_and(|(o, q)| o == p.owner && q == p.param)
        };
        if let (Param::Trim(_), true) = (&p.param, self.mixer.stems.on) {
            return (0..self.mixer.strips.len()).find(is);
        }
        let own = self.strip_owned(p.owner)?;
        // Those of its layers and pads come right behind it.
        let all = &self.mixer.strips;
        let inner = (own + 1..all.len()).take_while(|n| all[*n].lane.inner());
        std::iter::once(own).chain(inner).find(is)
    }
    /// A lane got the keys, and its strip goes along.
    pub(in crate::studio) fn strip_follow(&mut self, p: &Place) {
        if let Some(n) = self.strip_with(p) {
            self.mixer.at = n;
        }
    }
    /// Put the lanes of the strips in view behind those of the arrangement.
    pub(in crate::studio) fn row_cells(&mut self) {
        let seen = &self.arrange.strands.seen;
        // As high as they were drawn last.
        let high = self.hits.iter().find_map(|h| match h.action {
            Action::Arrange(Spot::Strand(Part::Graph(n))) => {
                let cell = seen.get(usize::from(n)).is_some_and(|s| s.place.cell);
                cell.then_some(h.h)
            }
            _ => None,
        });
        self.arrange.strands.seen.retain(|s| !s.place.cell);
        if !self.row_shown() {
            return;
        }
        let usual = f32::from(self.layout.strips.lanes) - bar() - HEAD;
        let h = high.unwrap_or(usual);
        let m = &self.mixer;
        // Some more, as a window that gets wider shows them at once.
        let all = m.left..m.count().min(m.left + m.shown.max(64));
        let all = all.map(|k| m.strip_at(k)).chain([m.strips.len()]);
        let lanes = all.filter_map(|n| self.row_param(n));
        let lanes: Vec<Seen> = lanes
            .map(|(owner, param)| Seen {
                place: Place {
                    cell: true,
                    ..Place::new(owner, param)
                },
                row: None,
                top: 0.,
                h,
                folded: false,
            })
            .collect();
        self.arrange.strands.seen.extend(lanes);
    }
    /// Which of the lanes on show is that of a strip.
    pub fn row_cell(&self, n: usize) -> Option<usize> {
        let (owner, param) = self.row_param(n)?;
        let mut seen = self.arrange.strands.seen.iter();
        seen.position(|s| s.place.cell && s.place.owner == owner && s.place.param == param)
    }
    /// A part of a lane that is pressed belongs to the mixer.
    pub(in crate::studio) fn row_has(&self, part: Part) -> bool {
        let cell = |n: u16| {
            let s = self.arrange.strands.seen.get(usize::from(n));
            s.is_some_and(|s| s.place.cell)
        };
        match part {
            Part::Name(n) | Part::Fold(n) | Part::Shut(n) | Part::Power(n) | Part::Device(n) => {
                cell(n)
            }
            Part::Kind(n) | Part::Into(n) | Part::Blocks(n) | Part::Edge(n) | Part::Graph(n) => {
                cell(n)
            }
            Part::Rule(n) => cell(n),
            Part::Tool(_) | Part::Do(_) => !self.arrange.focus && self.row_shown(),
            Part::Pick(_) | Part::Turn(_) | Part::Used | Part::Last | Part::Every | Part::List => {
                self.arrange.strands.finder.as_ref().is_some_and(|f| f.cell)
            }
            _ => false,
        }
    }
    /// A lane that is asked for by its setting opens here.
    pub(in crate::studio) fn row_takes(&self, param: &Param) -> bool {
        *param != Param::Tempo && self.row_shown() && self.mixer_ready()
    }

    // ------------------------------------------------------------- what is shown

    /// Show the lanes of a setting, with that of this strip chosen.
    pub(in crate::studio) fn row_show(&mut self, owner: Owner, param: Param) -> Result<()> {
        ensure!(
            *param.base() != Param::Tempo,
            "The tempo has its lane in the arrangement"
        );
        self.release()?;
        let owner = owner.host();
        let info = auto::info(&self.now.session, owner, &param);
        let name = info.context("This control has no lane")?.label();
        if let Some(why) = auto::fixed(&self.now.session, owner, &param) {
            anyhow::bail!(why);
        }
        if self.layout.strips.lanes == 0 {
            self.layout.strips.lanes = USUAL;
        }
        self.arrange.focus = false;
        self.inspector.focus = false;
        self.arrange.strands.finder = None;
        let trim = matches!(param, Param::Trim(_)) && self.layout.stems;
        self.mixer.own.row = Setting(if trim { Param::Volume } else { param.clone() });
        self.row_cells();
        self.strand_give(Place {
            cell: true,
            ..Place::new(owner, param)
        });
        self.mixer_reveal();
        self.row_cells();
        self.status = format!("{name}   •   Click a lane or press N to add a point");
        Ok(())
    }
    /// The lanes come, or go.
    pub fn row_toggle(&mut self) -> Result<()> {
        self.release()?;
        let on = self.layout.strips.lanes == 0;
        self.layout.strips.lanes = if on { USUAL } else { 0 };
        if on && !self.mixer_shown() {
            self.action(Action::Tab(Tab::Mixer))?;
        }
        self.row_cells();
        let l = &mut self.arrange.strands;
        if !on && l.at.as_ref().is_some_and(|p| p.cell) {
            (l.at, l.focus) = (None, false);
        }
        self.status = match on {
            true => "Lanes below the strips   •   Click in one to edit it",
            false => "No lanes below the strips. Their curves are still heard",
        }
        .into();
        Ok(())
    }
    /// Another height for all of them.
    pub(in crate::studio) fn row_height(&mut self, to: impl FnOnce(u16) -> u16) -> Result<()> {
        let now = self.layout.strips.lanes;
        ensure!(now > 0, "Show the lanes below the strips first");
        let to = to(now).clamp(LOW, HIGH);
        self.layout.strips.lanes = to;
        self.status = format!("Lanes below the strips {to} high");
        Ok(())
    }
    pub fn row_taller(&mut self, d: i32) -> Result<()> {
        self.row_height(|h| (i32::from(h) + d * 24).max(0) as u16)
    }
    /// What lies behind the lane with the keys: the arrangement, or the strips.
    pub(in crate::studio) fn strand_ground(&self) -> commands::Context {
        match self.arrange.strands.at.as_ref().is_some_and(|p| p.cell) {
            true => commands::Context::Mixer,
            false => commands::Context::Arrange,
        }
    }
    /// The setting that a button of the bar stands for.
    pub fn row_about(&mut self, of: Of, d: i32) -> Result<()> {
        let n = self.mixer.at;
        let param = match of {
            Of::Volume => Param::Volume,
            Of::Pan => Param::Balance,
            Of::Mute => Param::Mute,
            Of::Send => self.row_send(d)?,
            Of::Last => {
                let last = self.arrange.strands.touched.clone();
                let (owner, param) = last.context("No setting was moved yet")?;
                return self.row_show(owner, param);
            }
            Of::Find => {
                let owner = self.strip_owner(n).context("This folder has no bus")?;
                self.arrange.focus = false;
                return self.strand_seek(owner, true);
            }
        };
        self.row_put(param)
    }
    /// Lanes of this setting for all strips, whichever have it.
    fn row_put(&mut self, param: Param) -> Result<()> {
        self.release()?;
        if self.layout.strips.lanes == 0 {
            self.layout.strips.lanes = USUAL;
        }
        self.mixer.own.row = Setting(param);
        // The lane with the keys gives way to the new one of its strip.
        let ours = self.arrange.strands.at.as_ref().is_some_and(|p| p.cell);
        self.row_cells();
        if ours {
            let next = self.row_param(self.mixer.at);
            let l = &mut self.arrange.strands;
            l.drop_marks();
            match next {
                Some((owner, param)) => {
                    l.at = Some(Place {
                        cell: true,
                        ..Place::new(owner, param)
                    })
                }
                None => (l.at, l.focus) = (None, false),
            }
        }
        self.status = format!("Lanes below the strips: {}", self.row_name());
        Ok(())
    }
    fn row_send(&self, d: i32) -> Result<Param> {
        let s = &self.now.session;
        // Those of the strip with the focus come first, or else of any.
        let own = self.mixer.strips.get(self.mixer.at);
        let own: Vec<u16> = own.map_or(vec![], |x| x.sends.iter().map(|x| x.0).collect());
        let all = match own.is_empty() {
            true => {
                let fed = |id: &u16| {
                    let to = |l: &[audio::routing::Send]| l.iter().any(|x| x.bus == *id);
                    s.tracks.iter().any(|t| t.lane.lanes().iter().any(|l| to(&l.routing.sends)))
                        || s.routing.buses.iter().any(|b| to(&b.sends))
                };
                s.routing.buses.iter().map(|b| b.id).filter(fed).collect()
            }
            false => own,
        };
        ensure!(!all.is_empty(), "No strip has a send yet");
        let now = match self.mixer.own.row.0.base() {
            Param::Send(id) => all.iter().position(|x| x == id),
            _ => None,
        };
        let n = all.len() as i32;
        let step = || Ok(now.map_or(0, |i| (i as i32 + d).rem_euclid(n) as usize));
        let row = |i: usize| choices::Row::new(s.routing.bus(all[i]).map_or("", |b| &b.name)).id(all[i]);
        let at = choices::choose(now, all.len(), row, step)?;
        Ok(Param::Send(all[at]))
    }
    /// The next setting in the order of the bar, from fader to sends.
    pub fn row_turn(&mut self, d: i32) -> Result<()> {
        ensure!(self.row_shown(), NO_ROW);
        let now = self.mixer.own.row.0.clone();
        let mut all = vec![Param::Volume, Param::Balance, Param::Mute];
        let strip = self.mixer.strips.get(self.mixer.at);
        let sends = strip.into_iter().flat_map(|s| &s.sends);
        all.extend(sends.map(|x| Param::Send(x.0)));
        let at = all.iter().position(|p| *p == now);
        let step = || {
            Ok(match at {
                Some(i) => (i as i32 + d).rem_euclid(all.len() as i32) as usize,
                None => 0,
            })
        };
        let bus = |id| self.now.session.routing.bus(id).map_or("", |b| &b.name);
        let row = |i: usize| match &all[i] {
            Param::Volume => choices::Row::new("Volume"),
            Param::Balance => choices::Row::new("Pan"),
            Param::Mute => choices::Row::new("Mute"),
            Param::Send(id) => choices::Row::new(bus(*id)).within("Sends").id(*id),
            _ => choices::Row::default(),
        };
        let to = choices::choose(at, all.len(), row, step)?;
        self.row_put(all.swap_remove(to))
    }
    /// The lane of the control that the focus of the mixer is on, with the keys.
    pub fn row_mine(&mut self) -> Result<()> {
        let (owner, param) = match self.mixer_focused() {
            Some(x) => x,
            None => self
                .row_param(self.mixer.at)
                .context("Move to a fader, a pan or a send first")?,
        };
        self.row_show(owner, param)
    }
    /// The keys go to the lane of the next strip that has one.
    pub(in crate::studio) fn row_step(&mut self, d: i32) -> Result<()> {
        let to = self.row_next(d).context(match d > 0 {
            true => "No lane further right",
            false => "No lane further left",
        })?;
        let (owner, param) = self.row_param(to).context(NO_ROW)?;
        self.strand_select(owner);
        self.mixer.at = to;
        self.mixer_reveal();
        self.row_cells();
        self.strand_give(Place {
            cell: true,
            ..Place::new(owner, param)
        });
        self.strand_say();
        Ok(())
    }
    fn row_next(&self, d: i32) -> Option<usize> {
        let m = &self.mixer;
        let last = m.count() as i64;
        let from = m.place(m.at)? as i64;
        let all = (1..=last).map(|k| from + k * i64::from(d.signum()));
        let mut all = all.take_while(|k| (0..=last).contains(k));
        let n = |k: i64| m.strip_at(k as usize);
        all.find(|k| self.row_param(n(*k)).is_some()).map(n)
    }
    /// Why the keys cannot go to another lane.
    pub(in crate::studio) fn row_edge(&self, d: i32) -> Option<&'static str> {
        self.row_next(d).is_none().then_some("No other lane there")
    }
    pub fn strip_row_refusal(&self) -> Option<&'static str> {
        (!self.row_shown()).then_some(NO_ROW)
    }
    /// The wheel over the lanes: along in time, or nearer and further.
    pub(in crate::studio) fn row_wheel(&mut self, x: f32, y: f32, across: f32, up: f32) -> bool {
        let over = self.hits.iter().any(|h| {
            let n = match h.action {
                Action::Arrange(Spot::Strand(p @ Part::Graph(_))) => p,
                _ => return false,
            };
            let inside = x >= h.x && x < h.x + h.w && y >= h.y && y < h.y + h.h;
            inside && self.row_has(n)
        });
        if !over {
            return false;
        }
        // Shift goes along, as in the arrangement.
        let (across, up) = match self.midi.roll.mods.shift {
            true => (across - up, 0.),
            false => (across, up),
        };
        if across != 0. {
            let step = (self.span / 16).max(1) as f64 * f64::from(across);
            let last = self.song().saturating_sub(self.span) as f64;
            self.start = (self.start as f64 + step).clamp(0., last) as u64;
        }
        up == 0. || self.arrange_zoom(x, y, 1.5f64.powf(-f64::from(up)))
    }
    /// Its name where no strip has to have it.
    pub fn row_name(&self) -> String {
        let param = &self.mixer.own.row.0;
        let plain = match param.base() {
            Param::Volume => Some("Volume".to_string()),
            Param::Balance => Some("Pan".into()),
            Param::Mute => Some("Mute".into()),
            Param::Send(id) => {
                let b = self.now.session.routing.bus(*id);
                Some(b.map_or("A send that is gone".into(), |b| {
                    format!("Send to {}", b.name)
                }))
            }
            _ => None,
        };
        let name = plain.unwrap_or_else(|| {
            let m = &self.mixer;
            let at = std::iter::once(m.at).chain(0..=m.strips.len());
            let info = at.filter_map(|n| self.strip_owner(n));
            let mut info = info.filter_map(|o| auto::info(&self.now.session, o, param.base()));
            info.next()
                .map_or("No strip has this".into(), |i| i.label())
        });
        match param.layer() {
            Some(l) => format!("{name} {}", l.sign()),
            None => name,
        }
    }
}
const NO_ROW: &str = "Show the lanes below the strips first";

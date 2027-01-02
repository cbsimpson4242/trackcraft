// SPDX-License-Identifier: GPL-3.0-or-later
//! The eight remote controls on each strip. The strip of the selected track
//! shows the page that the knobs of the program are on. Every other one keeps
//! the page that it was on last, and gives it to the knobs once its track is
//! selected while they are on show.
use super::super::{
    control::remote::{Focus, Level, Seat, Shown, Stay},
    mixer::{Lane, Spot, Strip},
    *,
};
use crate::{
    audio::automation::{self as auto, Owner, Param},
    session::control::{Page, Strip as Home, SLOTS},
};

const NONE: &str = "This strip has no remote controls";
const ONE: &str = "There is no other page of remote controls here";

/// How the page of a strip is turned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leaf {
    Back,
    On,
    /// Its name. A second click opens the page that sets it up.
    Name,
    /// The line below those that have room goes on with this knob.
    Rest(u8),
}
/// The page that a strip was on last.
#[derive(Debug)]
struct Kept {
    lane: Lane,
    /// Finds a track again that got another place.
    name: String,
    focus: Focus,
    stay: Stay,
}
/// The page of a strip, which is asked for in every picture.
struct Sight {
    lane: Lane,
    of: (u64, u64, Seat),
    level: Level,
    page: Option<(Page, usize, usize)>,
    title: String,
}
#[derive(Default)]
pub struct Knobs {
    kept: Vec<Kept>,
    sights: Vec<Sight>,
    /// The last page of a strip that has only just come into view, as each of
    /// its knobs asks for it.
    last: std::cell::RefCell<Option<Sight>>,
    /// The track that the knobs of the program went along with, while the
    /// section is on show.
    here: Option<usize>,
}
impl Knobs {
    fn sight(&self, lane: Lane) -> Option<&Sight> {
        self.sights.iter().find(|s| s.lane == lane)
    }
}
/// What the page of a strip is called, and its place among how many.
pub struct Head {
    pub name: String,
    /// The device or strip that it is of.
    pub of: String,
    pub at: usize,
    pub count: usize,
}

impl Studio {
    /// The pages that a folder or bus has of its own.
    fn knobs_home(&self, lane: Lane) -> Option<Home> {
        let home = match lane {
            Lane::Folder(k, _) => Home::Folder(self.now.session.folders.get(k)?.id),
            Lane::Bus(id) => Home::Bus(id),
            _ => return None,
        };
        (!self.now.session.strip_pages(home).is_empty()).then_some(home)
    }
    fn knobs_kept(&self, lane: Lane) -> Option<Focus> {
        let mut all = self.mixer.knobs.kept.iter();
        all.find(|k| k.lane == lane).map(|k| k.focus)
    }
    /// Whose knobs a strip shows, and which.
    fn knobs_seat(&self, lane: Lane) -> Option<Seat> {
        let track = self.now.track;
        if let Lane::Track(i) = lane {
            if i == track {
                return Some(self.seat());
            }
            let focus = self.knobs_kept(lane).unwrap_or_else(|| self.knobs_first(i));
            return Some(Seat::own(i, focus));
        }
        let home = self.knobs_home(lane)?;
        let mut focus = self.knobs_kept(lane).unwrap_or_default();
        (focus.level, focus.strip) = (Level::Strip, Some((home, track, None)));
        Some(Seat::own(track, focus))
    }
    /// A track that nobody turned a page of begins with its own pages, or with
    /// those of its first device.
    fn knobs_first(&self, track: usize) -> Focus {
        let own = !self.now.session.strip_pages(Home::Track(track)).is_empty();
        Focus {
            level: if own { Level::Strip } else { Level::Device },
            ..Focus::default()
        }
    }
    fn knobs_made(&self, lane: Lane) -> Option<Sight> {
        let seat = self.knobs_seat(lane)?;
        let level = self.seat_level(&seat);
        Some(Sight {
            lane,
            of: (self.now.id, self.control.kinds_at, seat),
            level,
            page: self.seat_page(&seat),
            title: self.seat_title(&seat, level),
        })
    }
    /// Once for every picture: the pages of the strips that windows show. An
    /// empty list is none.
    pub(super) fn knobs_tick(&mut self, seen: Option<&[Lane]>) {
        let Some(seen) = seen else {
            self.mixer.knobs.here = None;
            self.mixer.knobs.sights.clear();
            return;
        };
        let (s, id) = (&self.now.session, self.now.id);
        for k in &mut self.mixer.knobs.kept {
            let Lane::Track(i) = &mut k.lane else {
                continue;
            };
            *i = super::unfold::place_of(&s.tracks, *i, &k.name);
            if let Some(t) = s.tracks.get(*i) {
                k.name.clone_from(&t.lane.name);
            }
            k.focus.device = k.stay.find(s, id, *i, k.focus.device);
        }
        let track = self.now.track;
        let lane = Lane::Track(track);
        match self.mixer.knobs.here.replace(track) {
            // The knobs come along to the page of the track.
            Some(was) if was != track => {
                let kept = self.knobs_kept(lane);
                self.control.focus = kept.unwrap_or_else(|| self.knobs_first(track));
            }
            _ => {}
        }
        self.knobs_keep(lane, self.control.focus);
        let mut old = std::mem::take(&mut self.mixer.knobs.sights);
        for lane in seen {
            if self.mixer.knobs.sight(*lane).is_some() {
                continue;
            }
            let was = old.iter().position(|x| x.lane == *lane);
            let was = was.map(|i| old.swap_remove(i));
            let same = |x: &Sight| {
                let key = (self.now.id, self.control.kinds_at);
                (x.of.0, x.of.1) == key && self.knobs_seat(*lane) == Some(x.of.2)
            };
            let next = was.filter(same).or_else(|| self.knobs_made(*lane));
            self.mixer.knobs.sights.extend(next);
        }
    }
    fn knobs_keep(&mut self, lane: Lane, focus: Focus) {
        let name = match lane {
            Lane::Track(i) => match self.now.session.tracks.get(i) {
                Some(t) => t.lane.name.clone(),
                None => return,
            },
            _ => String::new(),
        };
        let all = &mut self.mixer.knobs.kept;
        match all.iter_mut().find(|k| k.lane == lane) {
            Some(k) => k.focus = focus,
            None => all.push(Kept {
                lane,
                name,
                focus,
                stay: Stay::default(),
            }),
        }
    }
    /// The page of a strip, whether it is in view or not.
    fn knobs_page<T>(&self, lane: Lane, f: impl FnOnce(&Sight) -> Option<T>) -> Option<T> {
        if let Some(s) = self.mixer.knobs.sight(lane) {
            return f(s);
        }
        let of = (self.now.id, self.control.kinds_at, self.knobs_seat(lane)?);
        let mut last = self.mixer.knobs.last.borrow_mut();
        if last.as_ref().is_none_or(|s| (s.lane, s.of) != (lane, of)) {
            *last = self.knobs_made(lane);
        }
        f(last.as_ref()?)
    }
    pub fn knobs_head(&self, lane: Lane) -> Option<Head> {
        self.knobs_page(lane, |s| {
            let (page, at, count) = s.page.as_ref()?;
            Some(Head {
                name: page.name.clone(),
                of: s.title.clone(),
                at: *at,
                count: *count,
            })
        })
    }
    /// The setting that a knob of a strip is on, and the name it has there.
    fn knob_goal(&self, lane: Lane, k: usize) -> Option<(Owner, Param, String)> {
        self.knobs_page(lane, |s| {
            let slot = s.page.as_ref()?.0.slots.get(k)?.as_ref()?;
            let owner = self.seat_owner(&s.of.2, s.level, slot)?;
            Some((owner, slot.param.clone(), slot.name.clone()))
        })
    }
    pub(in crate::studio) fn knob_param(&self, lane: Lane, k: usize) -> Option<(Owner, Param)> {
        self.knob_goal(lane, k)
            .map(|(owner, param, _)| (owner, param))
    }
    /// A knob of a strip with its name and where it is.
    pub fn strip_knob(&self, lane: Lane, k: usize) -> Option<Shown> {
        let (owner, param, name) = self.knob_goal(lane, k)?;
        self.shown(owner, param, name)
    }
    /// What the keys go through on a strip.
    pub(in crate::studio) fn knob_spots(&self, s: &Strip) -> Vec<Spot> {
        if !self.layout.strips.knobs || self.knobs_head(s.lane).is_none() {
            return vec![];
        }
        let there = |k: &usize| self.knob_goal(s.lane, *k).is_some();
        let knobs = (0..SLOTS).filter(there).map(Spot::Knob);
        std::iter::once(Spot::Page).chain(knobs).collect()
    }

    // ----------------------------------------------------------- what it does

    fn knobs_lane(&self) -> Result<Lane> {
        let s = self.mixer.strips.get(self.mixer.at);
        s.map(|s| s.lane).context(NONE)
    }
    /// The next page of the strip with the focus, or the one before.
    pub fn knobs_turn(&mut self, d: i32) -> Result<()> {
        let lane = self.knobs_lane()?;
        let head = self.knobs_head(lane).context(NONE)?;
        let seat = self.knobs_seat(lane).context(NONE)?;
        let focus = match lane {
            Lane::Track(_) => self.seat_turn(&seat, d)?,
            // A folder or bus only has its own.
            _ => {
                ensure!(head.count > 1, ONE);
                let pages = self.seat_pages(&seat, Level::Strip);
                let row = |i: usize| {
                    let name = pages.get(i).map_or("", |p| p.name.as_str());
                    choices::Row::new(name).id(i as u64)
                };
                let to = choices::pick(head.at, d, head.count, row)?;
                let mut f = seat.focus;
                f.turn(Level::Strip, to);
                f
            }
        };
        if lane == Lane::Track(self.now.track) {
            self.control.focus = focus;
        }
        self.knobs_keep(lane, focus);
        self.mixer.knobs.sights.retain(|s| s.lane != lane);
        self.mixer.spot = Spot::Page;
        self.knobs_say();
        Ok(())
    }
    pub(in crate::studio) fn knobs_say(&mut self) {
        let head = self.knobs_lane().ok().and_then(|l| self.knobs_head(l));
        self.status = match head {
            Some(h) => format!(
                "Remote controls   •   {}   •   {} {}/{}",
                h.of,
                h.name,
                h.at + 1,
                h.count
            ),
            None => NONE.into(),
        };
    }
    pub fn knobs_refusal(&self) -> Option<&'static str> {
        let head = self.knobs_lane().ok().and_then(|l| self.knobs_head(l));
        head.is_none().then_some(NONE)
    }
    /// The page where they are chosen and named.
    pub(in crate::studio) fn knobs_open(&mut self) -> Result<()> {
        let lane = self.knobs_lane()?;
        if let Some(home) = self.knobs_home(lane) {
            self.remote_strip_choose(home);
            self.control.focus.level = Level::Strip;
        }
        self.open_control(control::pages::Kind::Remote)
    }
    pub(in crate::studio) fn knobs_leaf(&mut self, leaf: Leaf, d: i32, twice: bool) -> Result<()> {
        match leaf {
            // The arrows turn it, and only the name asks for the page.
            Leaf::Back => choices::by_steps(|| self.knobs_turn(-d)),
            Leaf::On => choices::by_steps(|| self.knobs_turn(d)),
            Leaf::Name if twice => self.knobs_open(),
            Leaf::Name => {
                self.mixer.spot = Spot::Page;
                self.knobs_say();
                let more = || self.knobs_head(self.knobs_lane().ok()?).filter(|h| h.count > 1);
                match choices::listing() && more().is_some() {
                    true => self.knobs_turn(d),
                    false => Ok(()),
                }
            }
            Leaf::Rest(k) => {
                self.mixer.spot = Spot::Knob(k.into());
                self.mixer_say();
                Ok(())
            }
        }
    }
    /// One step of the chosen knob, or a tenth of one.
    pub(in crate::studio) fn knob_step(&mut self, d: i32, fine: bool) -> Result<()> {
        let (owner, param) = self.mixer_focused().context("Nothing is on this knob")?;
        if let Some(why) = auto::fixed(&self.now.session, owner, &param) {
            anyhow::bail!("{why}");
        }
        let info = auto::info(&self.now.session, owner, &param);
        let steps = info.context("This setting is gone")?.scale.steps();
        let now = self
            .param_now(owner, &param)
            .context("This setting is gone")?;
        let next = match steps {
            0 => now + if fine { 0.002 } else { 0.02 } * d as f32,
            n => ((now * n as f32).round() + d as f32) / n as f32,
        };
        self.part_put(owner, param, next.clamp(0., 1.))
    }
    /// Back to its usual value, where it has one.
    pub(in crate::studio) fn knob_reset(&mut self, k: usize) -> Result<()> {
        let goal = self.knob_param(self.knobs_lane()?, k);
        let (owner, param) = goal.context("Nothing is on this knob")?;
        if let Some(why) = auto::fixed(&self.now.session, owner, &param) {
            anyhow::bail!("{why}");
        }
        let info = auto::info(&self.now.session, owner, &param);
        let scale = info.context("This setting is gone")?.scale;
        let rest = usual(&param, &scale);
        let rest = rest.context("This setting has no usual value to go back to")?;
        self.part_put(owner, param, scale.norm(rest))?;
        self.mixer_say();
        Ok(())
    }
    /// Move a knob by hand, as the page of its device does. All of it is one
    /// step of the history.
    pub(in crate::studio) fn knob_drag(&mut self, owner: Owner, p: Param, v: f32) -> Result<()> {
        if let Some(why) = auto::fixed(&self.now.session, owner, &p) {
            anyhow::bail!("{why}");
        }
        self.param_moved(owner, p, v)
    }
    pub fn strips_knobs(&mut self) -> Result<()> {
        let look = &mut self.layout.strips;
        look.knobs = !look.knobs;
        let on = look.knobs;
        // Tall meters need their room.
        look.tall &= !on;
        if matches!(self.mixer.spot, Spot::Knob(_) | Spot::Page) {
            self.mixer.spot = Spot::Volume;
        }
        self.status = match on {
            true => "Remote controls on the strips   •   Click an arrow for another page",
            false => "The remote controls are off the strips",
        }
        .into();
        Ok(())
    }
}
/// What a setting is before anybody turns it, where it has such a value.
fn usual(param: &Param, scale: &auto::Scale) -> Option<f64> {
    use auto::Scale as S;
    Some(match (param.inmost(), scale) {
        (_, S::Sound(s)) => s.default.into(),
        (_, S::Node(s)) => s.default.into(),
        (_, S::Patch(p)) => p.default.into(),
        (_, S::Notes(s)) => s.default.into(),
        (Param::Volume, _) => 1.,
        (Param::Balance, _) => 0.,
        _ => return None,
    })
}

#[cfg(test)]
#[path = "knob_tests.rs"]
pub mod tests;

// SPDX-License-Identifier: GPL-3.0-or-later
//! Curves that are laid over others, as far as a whole project knows of them.

use super::*;
use crate::audio::automation::{self as auto, Curve, Layer, Owner, Param};

impl Session {
    /// Something in it is news to builds that know one curve for every setting
    /// alone. They refuse its file.
    pub(super) fn layered(&self) -> bool {
        let news = |c: &Curve| c.param.layer().is_some();
        let tracks = self.tracks.iter().map(|t| &t.lane);
        let clips = tracks.clone().flat_map(Lane::all_clips);
        let buses = self.routing.buses.iter();
        let mut curves = (tracks.clone().flat_map(|l| &l.curves))
            .chain(clips.flat_map(|c| &c.curves))
            .chain(buses.clone().flat_map(|b| &b.curves))
            .chain(&self.routing.master.curves)
            .chain(&self.globals.curves);
        let shelves = tracks.map(|l| &l.strands);
        let mut shelves = shelves.chain(self.strands.buses.iter().map(|b| &b.1));
        let mut swept = self.tracks.iter().map(|t| &t.lane.sweeps);
        if swept.any(|s| !s.is_empty()) || buses.clone().any(|b| !b.sweeps.is_empty()) {
            return true;
        }
        let blocks = shelves.clone().any(lanes::Shelf::blocky);
        blocks || curves.any(news) || shelves.any(|s| s.params().any(|p| p.layer().is_some()))
    }
}
impl Session {
    /// Put everything that is laid over a setting into its absolute curve, what
    /// the clips on the timeline do to it as well. It sounds the same. Clips in
    /// slots keep theirs.
    pub fn flatten(&mut self, owner: Owner, param: &Param) -> Result<bool> {
        let param = param.base().clone();
        let off = Layer::ALL.map(|l| param.kind(Some(l)));
        let off = off.iter().chain([&param]).any(|p| !self.reads(owner, p));
        ensure!(!off, "Switch all curves of this setting on first");
        let points = auto::merged(self, owner, &param);
        let gone =
            |c: &Curve| c.param.base() == &param && (points.is_some() || c.param.layer().is_some());
        if let Owner::Track(i) = owner {
            let clips = &mut self.tracks[i].lane.clips;
            clips.iter_mut().for_each(|c| c.curves.retain(|c| !gone(c)));
        }
        for layer in Layer::ALL {
            auto::remove(self, owner, &param.kind(Some(layer)));
        }
        let Some(points) = points else {
            return Ok(false);
        };
        self.drop_blocks(owner, &param);
        auto::store(self, owner, &param, points)?;
        Ok(true)
    }
    /// The same project for programs that know one curve for a setting: all of
    /// them are flattened. None if it has nothing else.
    pub fn flattened(&self) -> Option<Self> {
        if !self.layered() {
            return None;
        }
        let mut s = Self::heard(std::borrow::Cow::Borrowed(self)).into_owned();
        for owner in s.owners() {
            s.with_shelf(owner, |f| {
                (f.deaf, f.off, f.held) = (false, vec![], vec![]);
                f.clips.clear();
                f.rows.iter_mut().for_each(|r| r.blocks = false);
                f.rows.retain(|r| r.param.layer().is_none());
                f.cover.take_if(|p| p.layer().is_some());
            });
            let mut all: Vec<Param> = vec![];
            let clips = match owner {
                Owner::Track(i) => &s.tracks[i].lane.clips[..],
                _ => &[],
            };
            let own = auto::curves(&s, owner).iter();
            for c in own.chain(clips.iter().flat_map(|c| &c.curves)) {
                if c.param.layer().is_some() && !all.contains(c.param.base()) {
                    all.push(c.param.base().clone());
                }
            }
            for p in all {
                // A curve for something that is gone goes nowhere.
                let _ = s.flatten(owner, &p);
            }
            let Owner::Track(i) = owner else { continue };
            // Clips in slots stand on their own: theirs go over the control.
            let mut lane = s.tracks[i].lane.clone();
            for c in lane.slots.iter_mut().flatten().flatten() {
                let over = c.curves.iter().filter(|x| x.param.layer().is_some());
                let mut base: Vec<Param> = over.map(|x| x.param.base().clone()).collect();
                base.dedup();
                for p in base {
                    let Some(points) = auto::merged_clip(&s, owner, c, &p) else {
                        continue;
                    };
                    c.curves.retain(|x| x.param != p);
                    let label = auto::info(&s, owner, &p).map(|i| i.label());
                    c.curves.push(Curve {
                        param: p,
                        label: label.unwrap_or_default().chars().take(200).collect(),
                        points,
                    });
                }
            }
            let slots = lane.slots.iter_mut().flatten().flatten();
            for c in lane.clips.iter_mut().chain(slots) {
                c.curves.retain(|c| c.param.layer().is_none());
            }
            lane.curves.retain(|c| c.param.layer().is_none());
            s.tracks[i].lane = lane;
        }
        for b in &mut s.routing.buses {
            b.curves.retain(|c| c.param.layer().is_none());
        }
        s.routing
            .master
            .curves
            .retain(|c| c.param.layer().is_none());
        s.globals.curves.retain(|c| c.param.layer().is_none());
        Some(s)
    }
}
/// A clip on the timeline, or in a slot of the launcher: by its track and place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Holder {
    Clip(usize, usize),
    Slot(usize, usize),
}
impl Holder {
    pub fn track(self) -> Owner {
        let (Holder::Clip(i, _) | Holder::Slot(i, _)) = self;
        Owner::Track(i)
    }
}
/// The kinds in the order in which they are stepped through.
pub const KINDS: [Option<Layer>; 3] = [None, Some(Layer::Add), Some(Layer::Scale)];
/// What a kind of curve does, in one word.
pub fn kind_name(kind: Option<Layer>) -> &'static str {
    match kind {
        None => "Value",
        Some(Layer::Add) => "Offset",
        Some(Layer::Scale) => "Scale",
    }
}
impl Clip {
    /// Which kinds of curve it has, by their signs.
    pub fn curve_signs(&self) -> String {
        let has = |k: &Option<Layer>| {
            let mut all = self.curves.iter();
            all.any(|c| c.param.layer() == *k && !c.points.is_empty())
        };
        let kinds = KINDS.into_iter().filter(has);
        kinds.map(|k| k.map_or("=", Layer::sign)).collect()
    }
}
impl Session {
    pub fn held_clip(&self, at: Holder) -> Option<&Clip> {
        match at {
            Holder::Clip(i, j) => self.tracks.get(i)?.lane.clips.get(j),
            Holder::Slot(i, j) => self.tracks.get(i)?.lane.slots.as_ref()?.get(j)?.as_ref(),
        }
    }
    /// The next kind that a curve of a clip can be, as the clip has no other
    /// one like it.
    pub fn next_kind(&self, at: Holder, param: &Param, d: i32) -> Result<Option<Layer>> {
        let c = self.held_clip(at).context("Select a clip first")?;
        let k = KINDS.iter().position(|k| *k == param.layer()).unwrap_or(0) as i32;
        let near = [1, 2].map(|n| KINDS[(k + n * d.signum()).rem_euclid(3) as usize]);
        let can = |k: &Option<Layer>| match k {
            None => Ok(()),
            Some(l) => match auto::relative::refusal(self, at.track(), *l, param.base()) {
                Some(why) => Err(anyhow::anyhow!(why)),
                None => Ok(()),
            },
        };
        let free = |k: &Option<Layer>| c.curves.iter().all(|x| x.param != param.kind(*k));
        let mut why = "The clip has a curve of every kind for this setting".to_string();
        for k in near {
            match can(&k) {
                Err(e) => why = e.to_string(),
                Ok(()) if free(&k) => return Ok(k),
                Ok(()) => {}
            }
        }
        anyhow::bail!(why)
    }
    /// Make a curve of a clip one of another kind. Its points stay where they
    /// are drawn.
    pub fn turn_kind(&mut self, at: Holder, param: &Param, kind: Option<Layer>) -> Result<Param> {
        let to = param.kind(kind);
        let label = auto::info(self, at.track(), &to).map(|i| i.label());
        let label = label.context("This parameter no longer exists")?;
        let clip = match at {
            Holder::Clip(i, j) => self.tracks.get_mut(i).and_then(|t| t.lane.clips.get_mut(j)),
            Holder::Slot(i, j) => {
                let slots = self.tracks.get_mut(i).and_then(|t| t.lane.slots.as_mut());
                slots.and_then(|s| s.get_mut(j)?.as_mut())
            }
        };
        let list = &mut clip.context("Select a clip first")?.curves;
        ensure!(
            list.iter().all(|c| c.param != to),
            "The clip has such a curve already"
        );
        let curve = list.iter_mut().find(|c| c.param == *param);
        let curve = curve.context("The clip has no such curve")?;
        curve.param = to.clone();
        curve.label = label.chars().take(200).collect();
        Ok(to)
    }
    /// Split an absolute curve into one that stands still and an offset around
    /// it. It sounds the same.
    pub fn make_relative(&mut self, owner: Owner, param: &Param) -> Result<()> {
        let param = param.base().clone();
        if let Some(why) = auto::relative::refusal(self, owner, Layer::Add, &param) {
            anyhow::bail!(why);
        }
        let points = auto::soft(self, owner, &param).filter(|p| !p.is_empty());
        let mut points = points.context("This setting has no curve to split")?;
        let kinds = Layer::ALL.map(|l| param.kind(Some(l)));
        let some = |c: &Curve| kinds.contains(&c.param) && !c.points.is_empty();
        ensure!(
            !auto::curves(self, owner).iter().any(some),
            "This setting has a relative curve already. Flatten them first"
        );
        if let Owner::Track(i) = owner {
            let own = |c: &Curve| c.param == param && !c.points.is_empty();
            let taken = |c: &Clip| c.curves.iter().any(own);
            ensure!(
                !self.tracks[i].lane.all_clips().any(taken),
                "A clip has a curve of its own for this setting, which the offset would move too"
            );
        }
        let scale = auto::info(self, owner, &param)
            .context("This parameter no longer exists")?
            .scale;
        let values = points.iter().map(|p| p.value);
        let (low, high) = values.fold((1f32, 0f32), |(a, b), v| (a.min(v), b.max(v)));
        let middle = match scale.steps() {
            0 => (low + high) / 2.,
            _ => scale.norm(scale.plain((low + high) / 2.)),
        };
        let first = points[0].at;
        for p in &mut points {
            *p = p.through(|v| ((v - middle + 1.) / 2.).clamp(0., 1.));
        }
        let flat = auto::Point::new(first, middle, auto::Shape::Linear);
        kinds.iter().for_each(|p| self.drop_blocks(owner, p));
        self.drop_blocks(owner, &param);
        auto::store(self, owner, &param, vec![flat])?;
        auto::store(self, owner, &kinds[0], points)
    }
}

#[cfg(test)]
impl Session {
    pub fn layered_for_tests(&self) -> bool {
        self.layered()
    }
}

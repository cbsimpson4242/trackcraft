// SPDX-License-Identifier: GPL-3.0-or-later
//! The three kinds of curve a setting can have, as lanes: its own, one that
//! moves its value up and down, and one that scales it. What these do is in
//! `audio/automation/relative.rs`. Here is how to get from one to another,
//! which of them a hand writes into, and where a setting comes out.
use super::*;
use crate::audio::automation::{relative, Layer};
use relative::Sum;

/// The kinds in the order in which they are stepped through.
const KINDS: [Option<Layer>; 3] = [None, Some(Layer::Add), Some(Layer::Scale)];

impl Studio {
    /// Open the lane of another kind of curve for the setting of a lane, or
    /// put that one over the clips.
    pub(super) fn strand_kind(&mut self, place: &Place, layer: Option<Layer>) -> Result<()> {
        let owner = place.owner;
        let param = place.param.kind(layer);
        if let Some(why) = auto::fixed(&self.now.session, owner, &param) {
            anyhow::bail!(why);
        }
        if place.cell {
            return self.row_show(owner, param);
        }
        let cover = place.cover;
        let rule = self.lane_new_rule(owner, &param);
        self.strand_shelf("Another kind of curve", owner, |f| match cover {
            true => f.cover = Some(param.clone()),
            false => {
                let known = f.at(&param).is_some();
                f.open_with(&param, rule);
                if let (false, Some(i)) = (known, f.at(&place.param)) {
                    f.shift(&param, i + 1);
                }
            }
        })?;
        self.strand_select(owner);
        let now = Place {
            owner,
            param,
            cover,
            cell: false,
        };
        self.strand_give(now.clone());
        self.strand_reveal();
        let (_, name) = self.strand_name(owner, &now.param);
        let about = match layer {
            None => "The value itself",
            Some(Layer::Add) => "Moves the value up or down. The middle changes nothing",
            Some(Layer::Scale) => "Takes the value towards zero. The top changes nothing",
        };
        self.status = format!("{name}   •   {about}");
        Ok(())
    }
    /// The next kind that the setting of a lane can have.
    pub(super) fn strand_kind_next(&self, place: &Place, d: i32) -> Option<Option<Layer>> {
        let now = place.param.layer();
        let at = KINDS.iter().position(|k| *k == now)? as i32;
        let fits = |k: &Option<Layer>| {
            let p = place.param.kind(*k);
            *k != now && auto::fixed(&self.now.session, place.owner, &p).is_none()
        };
        let step = |n: i32| KINDS[(at + n * d.signum()).rem_euclid(3) as usize];
        (1..3).map(step).find(fits)
    }
    pub(super) fn strand_kind_step(&mut self, place: &Place, d: i32) -> Result<()> {
        let why = "This setting has only one kind of curve";
        let step = || {
            self.strand_kind_next(place, d).with_context(|| {
                let s = &self.now.session;
                let over = |l| relative::refusal(s, place.owner, l, place.param.base());
                over(Layer::Add).unwrap_or(why)
            })
        };
        let fixed = |k| auto::fixed(&self.now.session, place.owner, &place.param.kind(k));
        let why = |k| fixed(k).map(|w| w.to_string());
        let next = choices::settings::curve(place.param.layer(), why, step)?;
        self.strand_kind(place, next)
    }
    /// The lane of one kind for the setting that has the keys, or for the
    /// control that was moved last.
    pub fn strand_kind_here(&mut self, layer: Option<Layer>) -> Result<()> {
        if let Some(place) = self
            .arrange
            .strands
            .at
            .clone()
            .filter(|_| self.strands_ready())
        {
            return self.strand_kind(&place, layer);
        }
        let (owner, param) = self.strand_aim().context(NO_AIM)?;
        let param = param.kind(layer);
        if let Some(why) = auto::fixed(&self.now.session, owner.host(), &param) {
            anyhow::bail!(why);
        }
        self.strand_show(owner, param)
    }
    pub fn strand_kind_refusal(&self, layer: Option<Layer>) -> Option<&'static str> {
        let here = self
            .arrange
            .strands
            .at
            .as_ref()
            .filter(|_| self.strands_ready());
        let aim = here.map(|p| (p.owner, p.param.clone()));
        let Some((owner, param)) = aim.or_else(|| self.strand_aim()) else {
            return Some(NO_AIM);
        };
        let param = param.kind(layer);
        auto::fixed(&self.now.session, owner.host(), &param)
    }

    /// Put the curves over a setting into its own, or split its own into a flat
    /// one and an offset around it.
    pub(in crate::studio) fn strand_flatten(
        &mut self,
        owner: Owner,
        param: &Param,
        split: bool,
    ) -> Result<()> {
        if let Some(why) = self.strand_flatten_refusal(owner, param, split) {
            anyhow::bail!(why);
        }
        self.finish_write();
        let base = param.base().clone();
        let label = if split { "Make relative" } else { "Flatten" };
        let offset = base.kind(Some(Layer::Add));
        let rule = self.lane_new_rule(owner, &offset);
        let shown = self.now.session.shelf(owner).at(&base).is_some();
        // The lanes change together with the curves, as one step to undo.
        self.arrange_change(label, |s| {
            match split {
                true => s.make_relative(owner, &base)?,
                false => s.flatten(owner, &base).map(drop)?,
            }
            s.with_shelf(owner, |f| match split {
                true if shown => {
                    let known = f.at(&offset).is_some();
                    f.open_with(&offset, rule);
                    if let (false, Some(i)) = (known, f.at(&base)) {
                        f.shift(&offset, i + 1);
                    }
                }
                true => (),
                false => {
                    let over = |p: &Param| p.layer().is_some() && *p.base() == base;
                    f.rows.retain(|r| !shown || !over(&r.param));
                }
            });
            if split && shown {
                // Devices keep the numbers by which lanes know them.
                auto::settle(s, owner, &offset);
            }
            Ok(())
        })?;
        let l = &mut self.arrange.strands;
        l.into.retain(|x| x.0 != owner || *x.1.base() != base);
        if split && shown {
            self.strand_kind(&Place::new(owner, base.clone()), offset.layer())?;
        } else if shown {
            self.strand_give(Place::new(owner, base.clone()));
        }
        let (_, name) = self.strand_name(owner, &base);
        self.status = match split {
            true => format!("{name}: a flat curve, and an offset with the way it went"),
            false => format!("{name}: one curve with all that was laid over it"),
        };
        Ok(())
    }
    pub(in crate::studio) fn strand_flatten_refusal(
        &self,
        owner: Owner,
        param: &Param,
        split: bool,
    ) -> Option<&'static str> {
        let s = &self.now.session;
        let base = param.base();
        if *base == Param::Tempo {
            return Some("The tempo has one curve");
        }
        if self.live.running {
            return Some(commands::LIVE);
        }
        if self.capturing() {
            return Some(commands::TAKING);
        }
        if !split {
            let clips = match owner {
                Owner::Track(i) => s.tracks.get(i).map_or(&[][..], |t| &t.lane.clips),
                _ => &[],
            };
            let own = auto::curves(s, owner).iter();
            let mut all = own.chain(clips.iter().flat_map(|c| &c.curves));
            let over = |c: &auto::Curve| c.param.layer().is_some() && c.param.base() == base;
            return (!all.any(over)).then_some("Nothing is laid over this setting");
        }
        let mut trial = auto::points(s, owner, base).unwrap_or_default();
        trial.truncate(1);
        trial
            .is_empty()
            .then_some("This setting has no curve to split")
    }
    pub fn strand_flatten_here(&mut self, split: bool) -> Result<()> {
        let place = self.arrange.strands.at.clone();
        let place = place.context("Open an automation lane first")?;
        self.strand_flatten(place.owner, &place.param, split)
    }

    // --------------------------------------------------------------- writing

    /// The curve that a control writes into: its own, unless one of the others
    /// was chosen for that.
    pub(in crate::studio) fn strand_into(&self, owner: Owner, param: &Param) -> Param {
        let mut all = self.arrange.strands.into.iter();
        let chosen = all.find(|x| x.0 == owner && x.1.base() == param.base());
        chosen.map_or_else(|| param.base().clone(), |x| x.1.clone())
    }
    /// A setting has more than one curve, so that it matters which is written.
    pub fn strand_several(&self, owner: Owner, param: &Param) -> bool {
        let s = &self.now.session;
        let mine = |p: &Param| p.layer().is_some() && p.base() == param.base();
        param.layer().is_some()
            || s.shelf(owner).params().any(mine)
            || auto::curves(s, owner).iter().any(|c| mine(&c.param))
    }
    pub fn strand_written(&self, owner: Owner, param: &Param) -> bool {
        self.strand_into(owner, param) == *param
    }
    /// Let the control of a setting write into this curve from now on.
    pub(super) fn strand_write_into(&mut self, owner: Owner, param: &Param) -> Result<()> {
        ensure!(*param != Param::Tempo, "The tempo is drawn, not written");
        self.finish_write();
        let l = &mut self.arrange.strands;
        l.into
            .retain(|x| x.0 != owner || x.1.base() != param.base());
        if param.layer().is_some() {
            l.into.push((owner, param.clone()));
        }
        let (group, name) = self.strand_name(owner, param);
        self.status = format!("What is moved while writing goes into {group} • {name}");
        Ok(())
    }
    pub fn strand_write_here(&mut self) -> Result<()> {
        let place = self.arrange.strands.at.clone();
        let place = place.context("Open an automation lane first")?;
        // A second time puts it back to the setting's own curve.
        let param = match self.strand_written(place.owner, &place.param) {
            true => place.param.kind(None),
            false => place.param.clone(),
        };
        self.strand_write_into(place.owner, &param)
    }

    // ------------------------------------------------------ where it comes out

    /// What other curves do to a setting at a frame, but for the track's own of
    /// one kind.
    pub(in crate::studio) fn strand_sum(
        &self,
        owner: Owner,
        param: &Param,
        at: u64,
        but: Option<Layer>,
    ) -> Option<Sum> {
        let own = |layer: Layer, drawn: Option<f32>| {
            let hand = || self.hand_on(owner, &param.kind(Some(layer)));
            match but == Some(layer) {
                true => None,
                false => hand().or(drawn),
            }
        };
        relative::sum_by(&self.now.session, owner, param, at, own)
    }
    /// Where a setting comes out that stands at a value itself, if something is
    /// laid over it.
    pub fn strand_lands(&self, owner: Owner, param: &Param, v: f32) -> Option<f32> {
        self.strand_lands_at(owner, param, v, self.cursor)
    }
    pub(in crate::studio) fn strand_lands_at(
        &self,
        owner: Owner,
        param: &Param,
        v: f32,
        at: u64,
    ) -> Option<f32> {
        if param.layer().is_some() {
            return None;
        }
        let sum = self.strand_sum(owner, param, at, None)?;
        Some(relative::mix(&self.now.session, owner, param)?.lay(v, sum))
    }
}
const NO_AIM: &str = "Open an automation lane, or move a control first";

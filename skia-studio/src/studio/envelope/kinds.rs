// SPDX-License-Identifier: GPL-3.0-or-later
//! Which kind of curve the automation page shows, and what makes one curve of
//! several and the other way round.
use super::*;
use crate::session::layers::Holder;
use auto::Layer;

const PLACED: &str = "Everything is placed by the tempo's own curve, so nothing goes over it";
const HELD: &str = "The clip has a curve of this kind already";
const ON_TRACK: &str = "Curves are put together on the track. Choose it with Ctrl+Page Up";

impl Studio {
    /// The curve of a clip becomes one of another kind. On a track, where all three
    /// have their place, another one is shown.
    pub(super) fn curve_kind_step(&mut self, d: i32) -> Result<()> {
        let owner = self.curve_owner();
        let param = self.curve_param().context("Add a curve first")?;
        if let Owner::Slot(rail, j) = owner {
            let next = self.sweep_kind_turn((rail, j), &param, d)?;
            self.curve_lane(|s| s.turn_sweep_kind((rail, j), &param, next).map(drop))?;
            self.envelope.param = param.kind(next);
            self.status = match next {
                None => "While the clip plays, the curve takes the place of the lane's",
                Some(Layer::Add) => "The curve moves the setting up and down while the clip plays",
                Some(Layer::Scale) => "The curve takes the setting towards zero while the clip plays",
            }
            .into();
            return Ok(());
        }
        let Owner::Clip(i, j) = owner else {
            let step = || {
                let next = self.curve_kind_near(owner, &param, d);
                let next = next.context("This setting has only one kind of curve")?;
                Ok(next.layer())
            };
            let fixed = |k| auto::fixed(&self.now.session, owner, &param.kind(k));
            let why = |k| fixed(k).map(|w| w.to_string());
            let next = param.kind(choices::settings::curve(param.layer(), why, step)?);
            let points = auto::points(&self.now.session, owner, &next);
            if points.is_none() {
                self.curve_lane(|s| auto::store(s, owner, &next, vec![]))?;
            }
            self.curve_select(next);
            return Ok(());
        };
        let at = Holder::Clip(i, j);
        let next = self.clip_kind_turn(at, &param, d)?;
        self.curve_lane(|s| s.turn_kind(at, &param, next).map(drop))?;
        self.envelope.param = param.kind(next);
        self.status = match next {
            None => "In this clip the curve takes the place of the track's",
            Some(Layer::Add) => "The curve moves what the track does up and down in this clip",
            Some(Layer::Scale) => "The curve takes what the track does towards zero in this clip",
        }
        .into();
        Ok(())
    }
    /// Another kind for a curve of an automation clip in a slot.
    pub(in crate::studio) fn sweep_kind_turn(
        &self,
        at: (crate::session::launcher::Rail, usize),
        param: &Param,
        d: i32,
    ) -> Result<Option<Layer>> {
        let s = &self.now.session;
        let sweep = s.sweep(at.0, at.1).context("This slot is empty")?;
        let why = |k| {
            let p = param.kind(k);
            let has = sweep.named().any(|x| *x == p);
            let fixed = || auto::fixed(s, at.0.owner(), &p).map(|w| w.to_string());
            let unfit = || {
                let fits = s.can_sweep(at.0.owner(), &p);
                (!fits).then(|| "A slot cannot hold this curve".to_string())
            };
            has.then(|| HELD.to_string()).or_else(fixed).or_else(unfit)
        };
        choices::settings::curve(param.layer(), why, || s.next_sweep_kind(at, param, d))
    }
    /// The same for a curve of any other clip.
    pub(in crate::studio) fn clip_kind_turn(
        &self,
        at: Holder,
        param: &Param,
        d: i32,
    ) -> Result<Option<Layer>> {
        let s = &self.now.session;
        let c = s.held_clip(at).context("Select a clip first")?;
        let why = |k: Option<Layer>| {
            let p = param.kind(k);
            let has = c.curves.iter().any(|x| x.param == p);
            let over = |l| auto::relative::refusal(s, at.track(), l, param.base());
            let over = || k.and_then(over).map(|w| w.to_string());
            has.then(|| HELD.to_string()).or_else(over)
        };
        choices::settings::curve(param.layer(), why, || s.next_kind(at, param, d))
    }
    fn curve_kind_near(&self, owner: Owner, param: &Param, d: i32) -> Option<Param> {
        let kinds = crate::session::layers::KINDS;
        let now = kinds.iter().position(|k| *k == param.layer())? as i32;
        let step = |n: i32| param.kind(kinds[(now + n * d.signum()).rem_euclid(3) as usize]);
        let fits = |p: &Param| auto::fixed(&self.now.session, owner, p).is_none();
        [1, 2].map(step).into_iter().find(fits)
    }
    pub(super) fn curve_kind_refusal(&self, d: i32) -> Option<&'static str> {
        if self.on_tempo() {
            return Some(PLACED);
        }
        let param = self.curve_param()?;
        match self.curve_owner() {
            Owner::Clip(i, j) => {
                let next = self.now.session.next_kind(Holder::Clip(i, j), &param, d);
                let why = "The clip has a curve of every kind that this setting takes";
                next.err().map(|_| why)
            }
            Owner::Slot(rail, j) => {
                let next = self.now.session.next_sweep_kind((rail, j), &param, d);
                let why = "The clip has a curve of every kind that this setting takes";
                next.err().map(|_| why)
            }
            owner => {
                let near = self.curve_kind_near(owner, &param, d);
                near.is_none()
                    .then_some("This setting has only one kind of curve")
            }
        }
    }
    pub(super) fn curve_flatten(&mut self, d: i32) -> Result<()> {
        let owner = self.curve_owner();
        let param = self.curve_param().context("Add a curve first")?;
        ensure!(owner.host() == owner, ON_TRACK);
        self.strand_flatten(owner, &param, d < 0)?;
        self.curve_select(param.kind(None));
        Ok(())
    }
    pub(super) fn curve_flatten_refusal(&self, d: i32) -> Option<&'static str> {
        let owner = self.curve_owner();
        if owner.host() != owner {
            return Some(ON_TRACK);
        }
        self.strand_flatten_refusal(owner, &self.curve_param()?, d < 0)
    }
}

#[cfg(test)]
impl Studio {
    /// Two points in a curve that begins where its owner does.
    pub(super) fn strand_store_for_tests(&mut self, owner: Owner, param: &Param) -> Result<()> {
        let from = match owner {
            Owner::Clip(i, j) => self.now.session.tracks[i].lane.clips[j].start,
            _ => 0,
        };
        let points = vec![
            Point::new(from + 100, 0.3, Shape::Linear),
            Point::new(from + 9_000, 0.6, Shape::Linear),
        ];
        auto::store(&mut self.now.session, owner, param, points)?;
        self.rebuild()
    }
}

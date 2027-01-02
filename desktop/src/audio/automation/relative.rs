// SPDX-License-Identifier: GPL-3.0-or-later
//! Curves that are laid over a setting instead of giving its value.
//!
//! A setting can have three curves at once, each under an address of its own:
//! the absolute one under the setting's, and two more under `Param::Over` with
//! that address inside. All of them are kept, drawn, recorded, copied and
//! switched off like any other curve. This is how they come together:
//!
//! 1. The value begins with the absolute curve, or with where the knob or the
//!    hand is while there is none, on the 0 to 1 of the setting's range. A clip
//!    with an absolute curve takes the place of the track's.
//! 2. Every `Scale` curve multiplies its distance from the setting's zero. That
//!    is the low end of the range, or the middle where the range goes equally
//!    far to both sides, as for pan. 1 changes nothing.
//! 3. Every `Add` curve moves it by up to the whole range up or down. The
//!    middle of the curve changes nothing.
//! 4. The sum is kept within the range, and modulation comes on top of that.
//!
//! The curves of the track and of the clip that plays count alike, so their
//! order makes no difference. Settings with less than `FINE` steps are moved by
//! whole steps, and are not scaled. The tempo has no such curves: every place
//! in the project is worked out from its one curve.

use crate::lang::say;
use super::*;

/// Settings with at least so many steps count as continuous ones.
pub const FINE: u32 = 100;

/// How a curve acts on the value of a setting that it does not give itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Layer {
    /// Moves it up or down.
    Add,
    /// Takes it towards zero.
    Scale,
}
/// These, and what a lane without them has.
const _: [&str; 3] = crate::texts!["value", "offset", "scale"];
impl Layer {
    pub const ALL: [Layer; 2] = [Layer::Add, Layer::Scale];
    /// The value of the curve that changes nothing.
    pub fn neutral(self) -> f32 {
        match self {
            Layer::Add => 0.5,
            Layer::Scale => 1.,
        }
    }
    /// What the curve is called next to the name of its setting.
    pub fn name(self) -> &'static str {
        match self {
            Layer::Add => "offset",
            Layer::Scale => "scale",
        }
    }
    /// One sign for it.
    pub fn sign(self) -> &'static str {
        match self {
            Layer::Add => "±",
            Layer::Scale => "×",
        }
    }
}
impl Param {
    /// The setting that is heard to move: itself, or what it is laid over.
    pub fn base(&self) -> &Param {
        match self {
            Param::Over(_, of) => of.base(),
            other => other,
        }
    }
    /// The bus of a send, of the strip itself or of a layer in its instrument.
    pub fn sends_to(&self) -> Option<u16> {
        match self.inmost() {
            Param::Send(id) => Some(*id),
            _ => None,
        }
    }
    pub fn sends_to_mut(&mut self) -> Option<&mut u16> {
        match self {
            Param::Send(id) => Some(id),
            Param::Within { param, .. } | Param::Over(_, param) => param.sends_to_mut(),
            _ => None,
        }
    }
    /// The same setting's curve of another kind, None being the absolute one.
    pub fn kind(&self, layer: Option<Layer>) -> Param {
        let base = self.base().clone();
        match layer {
            Some(layer) => Param::Over(layer, Box::new(base)),
            None => base,
        }
    }
    /// The address that `f` gives for the setting, for the same kind of curve.
    pub fn through(&self, f: impl FnOnce(&Param) -> Option<Param>) -> Option<Param> {
        match self {
            Param::Over(layer, of) => Some(f(of)?.kind(Some(*layer))),
            own => f(own),
        }
    }
    pub fn layer(&self) -> Option<Layer> {
        match self {
            Param::Over(layer, _) => Some(*layer),
            _ => None,
        }
    }
    /// Nothing is laid over what is itself laid over something, and chains are
    /// inside of it.
    pub fn sound(&self) -> bool {
        let mut of = match self {
            Param::Over(_, of) if matches!(**of, Param::Tempo) => return false,
            Param::Over(_, of) => &**of,
            own => own,
        };
        while let Param::Within { param, .. } = of {
            of = param;
        }
        !matches!(of, Param::Over(..))
    }
}

/// How far up or down, as a part of the range.
pub(super) fn offset(v: f64) -> String {
    match (v * 1000.).round() / 10. {
        0. => say("No change").into(),
        v => told!("{v:+.1}%", v),
    }
}
pub(super) fn paces(v: f64) -> String {
    match v.round() as i64 {
        0 => say("No change").into(),
        n if n.abs() == 1 => told!("{n:+} step", n),
        n => told!("{n:+} steps", n),
    }
}

/// What a relative curve of a setting looks like. None for settings that are
/// gone or that never have one.
pub(super) fn info(s: &Session, owner: Owner, layer: Layer, of: &Param) -> Option<Info> {
    if matches!(of, Param::Over(..) | Param::Tempo | Param::Voice(_)) {
        return None;
    }
    let base = super::info(s, owner, of)?;
    let steps = Mix::of(&base.scale).steps.unwrap_or(0);
    let scale = match layer {
        Layer::Add if steps > 0 => Scale::Own(Range {
            min: -(steps as f64),
            max: steps as f64,
            taper: Taper::Lin,
            unit: Unit::Paces,
            steps: 2 * steps,
        }),
        Layer::Add => range(-1., 1., Taper::Lin, Unit::Offset),
        Layer::Scale => PART,
    };
    let name = told!("{name} {sign} {layer}", name = base.name, sign = layer.sign(), layer = layer.name());
    // Where longer words have no room, the sign says it alone.
    crate::lang::could_be(&name, || {
        let of = crate::lang::shorter(&base.name);
        format!("{} {}", of.as_deref().unwrap_or(&base.name), layer.sign())
    });
    Some(Info {
        group: base.group,
        name,
        scale,
    })
}
/// Why a setting cannot have such a curve.
pub fn refusal(s: &Session, owner: Owner, layer: Layer, of: &Param) -> Option<&'static str> {
    match of {
        Param::Over(..) => return Some("This curve is laid over another one already"),
        Param::Tempo => {
            return Some("Everything is placed by the tempo's own curve, so nothing goes over it")
        }
        Param::Voice(_) => return Some("Only modulators move this, note by note"),
        _ => {}
    }
    if let Some(why) = fixed(s, owner, of) {
        return Some(why);
    }
    let steps = Mix::of(&super::info(s, owner, of)?.scale).steps;
    (layer == Layer::Scale && steps.is_some())
        .then_some("A setting with a few steps can be moved by steps, but not scaled")
}
/// Whether a setting can have such a curve now.
pub fn takes(s: &Session, owner: Owner, layer: Layer, of: &Param) -> bool {
    info(s, owner, layer, of).is_some() && refusal(s, owner, layer, of).is_none()
}

/// How curves act on one setting.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Mix {
    /// What scaling goes towards.
    zero: f32,
    /// Steps from one end to the other, if there are few.
    steps: Option<u32>,
}
impl Mix {
    pub fn of(scale: &Scale) -> Self {
        let (low, middle, high) = (scale.plain(0.), scale.plain(0.5), scale.plain(1.));
        let sides = low < 0. && low == -high && middle.abs() < high * 1e-6;
        Self {
            zero: if sides || *scale == CROSS { 0.5 } else { 0. },
            steps: Some(scale.steps()).filter(|n| (1..FINE).contains(n)),
        }
    }
    pub fn stepped(&self) -> bool {
        self.steps.is_some()
    }
    #[cfg(test)]
    pub fn zero(&self) -> f32 {
        self.zero
    }
    /// The value of a setting at `v` with all this laid over it.
    pub fn lay(&self, v: f32, sum: Sum) -> f32 {
        if sum == Sum::NONE {
            return v;
        }
        let v = match self.steps {
            Some(n) => (v * n as f32).round() / n as f32,
            None if sum.scale == 1. => v,
            None => self.zero + (v - self.zero) * sum.scale,
        };
        (v + sum.add).clamp(0., 1.)
    }
    /// One more curve at a value.
    pub fn join(&self, sum: &mut Sum, layer: Layer, value: f32) {
        match (layer, self.steps) {
            (Layer::Add, None) => sum.add += 2. * value - 1.,
            (Layer::Add, Some(n)) => {
                let n = n as f32;
                sum.add += ((2. * value - 1.) * n).round() / n;
            }
            (Layer::Scale, None) => sum.scale *= value,
            (Layer::Scale, Some(_)) => {}
        }
    }
    /// Where a curve of this kind has to be for the setting to come out at
    /// `want`, with `v` below it and `sum` from all the others.
    pub fn needed(&self, layer: Layer, v: f32, sum: Sum, want: f32) -> f32 {
        let at = match layer {
            Layer::Add => (want - self.lay_open(v, sum) + 1.) / 2.,
            Layer::Scale => {
                let way = (v - self.zero) * sum.scale;
                match way.abs() < 1e-6 {
                    true => 1.,
                    false => (want - sum.add - self.zero) / way,
                }
            }
        };
        at.clamp(0., 1.)
    }
    /// Where the setting itself has to be for that.
    pub fn below(&self, sum: Sum, want: f32) -> f32 {
        let at = match self.steps {
            Some(_) => want - sum.add,
            None if sum.scale.abs() < 1e-3 => return want,
            None => self.zero + (want - sum.add - self.zero) / sum.scale,
        };
        at.clamp(0., 1.)
    }
    /// As `lay`, before it is kept within the range.
    fn lay_open(&self, v: f32, sum: Sum) -> f32 {
        match self.steps {
            Some(n) => (v * n as f32).round() / n as f32 + sum.add,
            None => self.zero + (v - self.zero) * sum.scale + sum.add,
        }
    }
}
/// Everything that is laid over a setting at a moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sum {
    scale: f32,
    add: f32,
}
impl Sum {
    pub const NONE: Sum = Sum { scale: 1., add: 0. };
}

/// One curve over a line: that of the track, or those of its clips.
struct Part {
    layer: Layer,
    clips: bool,
    line: Line,
}
/// Everything over a line. Without anything, a line is what it always was.
#[derive(Default)]
pub(super) struct Overlay {
    mix: Mix,
    parts: Vec<Part>,
}
impl Overlay {
    pub fn of(s: &Session, owner: Owner, param: &Param) -> Self {
        let mut out = Self::default();
        if param.layer().is_some() {
            return out;
        }
        let list = curves(s, owner);
        let lane = track_of(s, owner);
        for layer in Layer::ALL {
            let own = |c: &Curve| c.param.layer() == Some(layer) && c.param.base() == param;
            let track = list.iter().any(own);
            let clips = lane.is_some_and(|l| played(l).any(|c| c.curves.iter().any(own)));
            let swept = cover::swept(s, owner, &param.kind(Some(layer)));
            if !(track || clips || swept) || !takes(s, owner, layer, param) {
                continue;
            }
            let over = param.kind(Some(layer));
            // Together with the seed that its ranges are thrown with.
            let mut data = Data::of(s, owner, &over);
            let above = data.clips.take();
            let line = |data| Line::new(over.clone(), data, layer.neutral(), s.rate);
            if track || swept {
                out.parts.push(Part {
                    layer,
                    clips: false,
                    line: line(data).covered(swept.then(|| s.play.throws())),
                });
            }
            if clips {
                out.parts.push(Part {
                    layer,
                    clips: true,
                    line: line(above.map_or_else(Data::unlaid, |d| *d)),
                });
            }
        }
        if !out.parts.is_empty() {
            out.mix = super::info(s, owner, param).map_or(out.mix, |i| Mix::of(&i.scale));
        }
        out
    }
    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }
    /// Both lay the same over a line.
    pub fn same(&self, other: &Self, line: impl Fn(&Line, &Line) -> bool) -> bool {
        let pairs = || self.parts.iter().zip(&other.parts);
        let like = |(a, b): (&Part, &Part)| {
            (a.layer, a.clips) == (b.layer, b.clips) && line(&a.line, &b.line)
        };
        self.parts.len() == other.parts.len() && pairs().all(like)
    }
    pub fn each(&mut self, mut f: impl FnMut(&mut Line)) {
        self.parts.iter_mut().for_each(|p| f(&mut p.line));
    }
    pub fn sum(&self, f: impl Fn(&Line) -> f32) -> Sum {
        let mut sum = Sum::NONE;
        for p in &self.parts {
            self.mix.join(&mut sum, p.layer, f(&p.line));
        }
        sum
    }
    /// The next frame in order.
    pub fn next(&mut self, frame: u64, hard: bool) -> Sum {
        let mut sum = Sum::NONE;
        for p in &mut self.parts {
            let v = p.line.run(frame, hard);
            self.mix.join(&mut sum, p.layer, v);
        }
        sum
    }
    pub fn corner(&mut self, frame: u64) -> bool {
        // Every one of them has to keep its place.
        let mut found = false;
        self.each(|l| found |= l.corner(frame));
        found
    }
    /// Go on from what was over another line. What has come fades in from no
    /// change. What has gone is made up for by the line itself: this is where
    /// that has to begin for the same value.
    pub fn follow(&mut self, old: &Line) -> impl Fn(f32) -> f32 {
        let last = |p: &Part| p.line.last.map_or(p.layer.neutral(), |(_, v)| v);
        let same = |a: &Part, b: &Part| (a.layer, a.clips) == (b.layer, b.clips);
        for p in &mut self.parts {
            match old.over.parts.iter().find(|o| same(o, p)) {
                Some(o) => p.line.follow(&o.line),
                None => {
                    p.line.last = old.last.map(|(at, _)| (at, p.layer.neutral()));
                    p.line.moved = true;
                    (p.line.shift, p.line.wrap) = (old.shift, old.wrap);
                }
            }
        }
        let (mut kept, mut gone, mix) = (Sum::NONE, Sum::NONE, old.over.mix);
        for o in &old.over.parts {
            let stays = self.parts.iter().any(|p| same(p, o));
            let to = if stays { &mut kept } else { &mut gone };
            mix.join(to, o.layer, last(o));
        }
        move |v| match gone == Sum::NONE {
            true => v,
            false => {
                let all = Sum {
                    scale: kept.scale * gone.scale,
                    add: kept.add + gone.add,
                };
                mix.below(kept, mix.lay(v, all))
            }
        }
    }
    pub(super) fn part(&mut self, layer: Layer, clips: bool) -> Option<&mut Line> {
        let mut all = self.parts.iter_mut();
        let found = all.find(|p| (p.layer, p.clips) == (layer, clips))?;
        Some(&mut found.line)
    }
}

impl Data {
    /// What clips give without a curve among them.
    fn unlaid() -> Self {
        Self {
            own: Some(vec![]),
            ..Self::default()
        }
    }
    /// For a relative curve: the track's, and apart from it what its clips
    /// have, as both are heard at once.
    pub(super) fn over(s: &Session, owner: Owner, param: &Param) -> Self {
        let clips = match owner {
            Owner::Track(i) => s.tracks.get(i).map(|t| (i, &t.lane)),
            _ => None,
        };
        let has = |c: &Clip| {
            let mut all = c.curves.iter();
            all.any(|x| x.param == *param && !x.points.is_empty())
        };
        let clips = clips.filter(|(_, l)| played(l).any(has)).map(|(i, _)| {
            Box::new(Self {
                points: laid(s, i, param).unwrap_or_default(),
                ..Self::unlaid()
            })
        });
        Self {
            points: points(s, owner, param).unwrap_or_default(),
            clips,
            ..Self::default()
        }
    }
}
impl Line {
    /// The two units a line can be in: what 0 to 1 is multiplied with there,
    /// and what is added.
    fn units(&self) -> (f32, f32) {
        match (&self.param, self.data.plain) {
            (Param::Gain, true) => (2., 0.),
            (_, true) => (2., -1.),
            _ => (1., 0.),
        }
    }
    /// The value with a sum of others laid over it.
    pub(super) fn with(&self, v: f32, sum: Sum) -> f32 {
        if sum == Sum::NONE {
            return v;
        }
        let (by, from) = self.units();
        self.over.mix.lay((v - from) / by, sum) * by + from
    }
    pub(super) fn laid_over(&self, v: f32, f: impl Fn(&Line) -> f32) -> f32 {
        match self.over.is_empty() {
            true => v,
            false => self.with(v, self.over.sum(f)),
        }
    }
    /// The same change of a value in the units of this line.
    pub(super) fn in_units(&self, v: f32, f: impl Fn(f32) -> f32) -> f32 {
        let (by, from) = self.units();
        let n = (v - from) / by;
        let to = f(n);
        if to == n {
            v
        } else {
            to * by + from
        }
    }
    /// New points for this line, or for a curve that is laid over it.
    pub fn set_for(&mut self, param: &Param, mut data: Data) {
        let Some(layer) = param.layer() else {
            return self.set(data);
        };
        let clips = data.clips.take();
        if let Some(l) = self.over.part(layer, false) {
            l.set(data);
        }
        if let Some(l) = self.over.part(layer, true) {
            l.set(clips.map_or_else(Data::unlaid, |d| *d));
        }
    }
    /// A hand on this line, or on the track's curve over it. What clips lay
    /// over it goes on.
    pub fn touch_for(&mut self, param: &Param, value: Option<f32>) {
        match param.layer() {
            None => self.touch(value),
            Some(layer) => {
                if let Some(l) = self.over.part(layer, false) {
                    l.touch(value);
                }
            }
        }
    }
}

/// What the curves over a setting do at a frame of the timeline, if there are
/// any that count. `own` may give another value for the track's curve of a kind
/// than the one that is drawn, or none.
pub fn sum_by(
    s: &Session,
    owner: Owner,
    param: &Param,
    frame: u64,
    own: impl Fn(Layer, Option<f32>) -> Option<f32>,
) -> Option<Sum> {
    let host = owner.host();
    let base = param.base();
    let mut out: Option<Sum> = None;
    let mut mix = None;
    for layer in Layer::ALL {
        let mine = |c: &Curve| c.param.layer() == Some(layer) && c.param.base() == base;
        let on = |c: &Curve| mine(c) && !c.points.is_empty();
        let track = curves(s, host).iter().find(|c| on(c));
        let track = track.and_then(|c| value(&c.points, frame));
        let track = track.filter(|_| s.reads(host, &base.kind(Some(layer))));
        let track = own(layer, track);
        let i = match host {
            Owner::Track(i) => Some(i),
            _ => None,
        };
        let lane = track_of(s, host);
        let clips = lane.is_some_and(|l| l.clips.iter().any(|c| c.curves.iter().any(on)));
        let clips = clips && s.reads(host, &base.kind(Some(layer)));
        if track.is_none() && !clips {
            continue;
        }
        if !takes(s, host, layer, base) {
            continue;
        }
        let mix = *mix.get_or_insert_with(|| {
            super::info(s, host, base).map_or(Mix::default(), |i| Mix::of(&i.scale))
        });
        let sum = out.get_or_insert(Sum::NONE);
        if let Some(v) = track {
            mix.join(sum, layer, v);
        }
        if let (true, Some(i)) = (clips, i) {
            let over = base.kind(Some(layer));
            if let Some(v) = laid(s, i, &over).and_then(|p| value(&p, frame)) {
                mix.join(sum, layer, v);
            }
        }
    }
    out
}
/// How curves act on a setting.
pub fn mix(s: &Session, owner: Owner, param: &Param) -> Option<Mix> {
    Some(Mix::of(&super::info(s, owner, param.base())?.scale))
}

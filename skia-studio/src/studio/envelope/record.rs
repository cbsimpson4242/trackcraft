// SPDX-License-Identifier: GPL-3.0-or-later
//! Writing curves while the song plays. A hand is on a parameter for as long
//! as its control is moved; what it does is recorded against the transport
//! and heard at once. The controls themselves stay where they were.
//!
//! While clips are launched the same happens: the curves of the track or bus
//! are written where the timeline is below the clips, over loops round by
//! round, and nothing is written into slots. Launches, overdubs and takes do
//! not end it. What a hand did is noted down in the time of the performance as
//! well, so that a print has it where it was heard, also over a launched clip
//! that has a curve of its own.
use super::*;
use crate::audio::automation::SOFT;

/// How far a recorded curve may be from what the hand did.
const CLOSE: f32 = 0.002;
/// How long a click or a controller message counts as holding on.
const BRIEF: Duration = Duration::from_millis(450);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hold {
    /// Until the pointer lets go.
    Drag,
    /// One of several short moves.
    Brief,
}

/// Movement reduced to the points that matter, as it comes in.
#[derive(Default)]
pub(super) struct Trail {
    kept: Vec<Point>,
    end: Option<(u64, f32)>,
    /// Slopes from the last kept point that pass close to all since.
    low: f64,
    high: f64,
    steps: bool,
}
impl Trail {
    pub(super) fn push(&mut self, at: u64, value: f32) {
        let shape = if self.steps {
            Shape::Hold
        } else {
            Shape::Linear
        };
        let Some(start) = self.kept.last().copied() else {
            self.kept.push(Point::new(at, value, shape));
            self.open();
            return;
        };
        if self.steps {
            if value != start.value && at > start.at {
                self.kept.push(Point::new(at, value, shape));
            }
            self.end = Some((at, value));
            return;
        }
        let last = self.end.map_or(start.at, |e| e.0);
        if at <= last {
            return;
        }
        let slope = |start: &Point, v: f32| (v - start.value) as f64 / (at - start.at) as f64;
        let mut start = start;
        let s = slope(&start, value);
        if let Some((t, v)) = self.end.filter(|_| s < self.low || s > self.high) {
            start = Point::new(t, v, shape);
            self.kept.push(start);
            self.open();
        }
        self.low = self.low.max(slope(&start, value - CLOSE));
        self.high = self.high.min(slope(&start, value + CLOSE));
        self.end = Some((at, value));
    }
    /// A value that came before the end, where nothing had moved since. False
    /// if something had.
    fn late(&mut self, at: u64, value: f32) -> bool {
        let Some(start) = self.kept.last().map(|p| p.at) else {
            return false;
        };
        let end = self.end.filter(|e| at <= e.0 && at > start);
        let Some((_, old)) = end else { return false };
        self.end = (at > start + 1).then_some((at - 1, old));
        self.push(at, value);
        true
    }
    fn open(&mut self) {
        (self.low, self.high) = (f64::NEG_INFINITY, f64::INFINITY);
        self.end = None;
    }
    pub(super) fn points(&self) -> Vec<Point> {
        let mut out = self.kept.clone();
        if let (Some((at, v)), false) = (self.end, self.steps) {
            out.push(Point::new(at, v, Shape::Linear));
        }
        out
    }
}

struct Hand {
    owner: Owner,
    param: Param,
    /// The curve before it was touched, and the control while it had none.
    original: Vec<Point>,
    /// The project then, if automation clips lie in the lane.
    before: Option<Box<Session>>,
    rest: f32,
    value: f32,
    /// Where the hand wants the setting itself, for a relative curve.
    want: Option<f32>,
    from: u64,
    last: u64,
    trail: Trail,
    until: Option<Instant>,
}
fn blocks_in(s: &Session, owner: Owner, param: &Param) -> Option<Box<Session>> {
    s.held(owner, param).map(|_| Box::new(s.clone()))
}
impl Hand {
    /// The original curve with what was written so far.
    fn curve(&self) -> Vec<Point> {
        let part = |at: u64| {
            let mut all = self.original.clone();
            if auto::cut(&mut all, at).is_none() {
                let shape = if self.trail.steps {
                    Shape::Hold
                } else {
                    Shape::Linear
                };
                all.push(Point::new(at, self.rest, shape));
            }
            all
        };
        let written = self.trail.points();
        let mut out = vec![];
        let lead = if self.trail.steps { 1 } else { SOFT };
        if self.from > 0 {
            let at = self.from.saturating_sub(lead);
            out = part(at);
            out.retain(|p| p.at <= at);
            if let Some(p) = out.last_mut().filter(|_| !self.trail.steps) {
                p.shape = Shape::Linear;
            }
            out.retain(|p| p.at < self.from);
        }
        let end = self.last + lead;
        let mut after = vec![];
        if end <= MAX_FRAMES {
            after = part(end);
            after.retain(|p| p.at >= end);
        }
        out.extend(written);
        out.extend(after);
        if self.trail.steps {
            // Only changes matter.
            out.dedup_by(|b, a| b.value == a.value && a.shape == Shape::Hold);
        }
        out
    }
}
/// One undo step's worth of writing.
pub(super) struct Pass {
    id: u64,
    hands: Vec<Hand>,
}

impl Studio {
    /// Moves are written to curves now, also while takes are recorded. What is
    /// moved on a track that does not write goes into its take instead.
    pub(in crate::studio) fn armed(&self) -> bool {
        (self.envelope.mode > 0 || self.strand_arms())
            && self.play.is_some()
            && !self.midi_recording()
    }
    /// Whether a control writes a curve while takes are recorded. Nothing else
    /// of the project changes then.
    pub(in crate::studio) fn writes_beside_takes(&self, a: Action) -> bool {
        let param = match a {
            Action::Arrange(arrange::Part::Strand(strands::Part::Graph(n))) => {
                let seen = self.arrange.strands.seen.get(usize::from(n));
                seen.map(|s| (s.place.owner, s.place.param.clone()))
            }
            a => self.parameter(a),
        };
        param.is_some_and(|(owner, p)| self.param_beside_takes(owner, &p))
    }
    pub(in crate::studio) fn param_beside_takes(&self, owner: Owner, param: &Param) -> bool {
        let fixed = auto::fixed(&self.now.session, owner, param).is_some();
        self.recording() && self.strand_writes(owner) && *param != Param::Tempo && !fixed
    }
    /// Go on writing in a step of its own after another edit.
    pub(in crate::studio) fn write_on(&mut self) {
        let fresh = |p: &Pass| p.id != self.now.id;
        if self.envelope.pass.as_ref().is_some_and(fresh) {
            self.commit_step(self.now.clone());
            if let Some(p) = &mut self.envelope.pass {
                p.id = self.now.id;
            }
        }
    }
    /// The same for the settings of one track or bus.
    pub(in crate::studio) fn strand_writes(&self, owner: Owner) -> bool {
        self.armed() && self.strand_mode(owner) > 0
    }
    pub(in crate::studio) fn envelope_writing(&self) -> bool {
        self.envelope.pass.is_some()
    }
    /// The value a hand is giving a parameter.
    pub(in crate::studio) fn hand_on(&self, owner: Owner, param: &Param) -> Option<f32> {
        let hands = &self.envelope.pass.as_ref()?.hands;
        let on = |h: &&Hand| h.owner == owner && h.param == *param;
        hands.iter().find(on).map(|h| h.value)
    }
    /// Move a control by hand at the place that is heard now.
    pub(in crate::studio) fn take_hold(&mut self, owner: Owner, param: Param, v: f32, how: Hold) {
        if let Some(at) = self.play.as_ref().map(|p| p.position()) {
            let base = self.now.clone();
            self.hold_control(base, owner, param, v, how, at);
        }
    }
    /// Draw into one curve by hand, whichever its control writes into.
    pub(in crate::studio) fn take_hold_in(
        &mut self,
        owner: Owner,
        curve: Param,
        v: f32,
        how: Hold,
    ) {
        if let Some(at) = self.play.as_ref().map(|p| p.position()) {
            let base = self.now.clone();
            self.hold(base, owner, curve, v, how, at);
        }
    }
    /// A control was moved to a value. That goes into its own curve, or into the
    /// relative one that was chosen: this then gets what brings the setting to
    /// that value where it is heard now, and keeps it until the next move.
    fn hold_control(
        &mut self,
        base: Revision,
        owner: Owner,
        param: Param,
        v: f32,
        how: Hold,
        at: u64,
    ) {
        let to = self.strand_into(owner, &param);
        let Some(layer) = to.layer() else {
            return self.hold(base, owner, param, v, how, at);
        };
        let hands = self.envelope.pass.iter().flat_map(|p| &p.hands);
        let mine = |h: &&Hand| h.owner == owner && h.param == to;
        let hand = { hands }.find(mine).filter(|h| h.want == Some(v));
        let value = hand.map(|h| h.value).or_else(|| {
            let below = self.curve_at(owner, &param, at);
            let others = self.strand_sum(owner, &param, at, Some(layer));
            let others = others.unwrap_or(auto::relative::Sum::NONE);
            let mix = auto::relative::mix(&self.now.session, owner, &param)?;
            Some(mix.needed(layer, below, others, v))
        });
        let Some(value) = value else { return };
        self.hold(base, owner, to.clone(), value, how, at);
        let hands = self.envelope.pass.iter_mut().flat_map(|p| &mut p.hands);
        if let Some(h) = { hands }.find(|h| h.owner == owner && h.param == to) {
            h.want = Some(v);
        }
    }
    /// Where a control begins that is moved to write.
    fn hand_start(&self, owner: Owner, param: &Param, at: u64) -> f32 {
        let v = self.curve_at(owner, param, at);
        match self.strand_into(owner, param).layer() {
            Some(_) => self.strand_lands_at(owner, param, v, at).unwrap_or(v),
            None => v,
        }
    }
    /// As `take_hold_in`, at any place. `base` is what undo goes back to.
    fn hold(&mut self, base: Revision, owner: Owner, param: Param, v: f32, how: Hold, at: u64) {
        if !self.strand_writes(owner) || auto::fixed(&self.now.session, owner, &param).is_some() {
            return;
        }
        let Some(scale) = auto::info(&self.now.session, owner, &param).map(|i| i.scale) else {
            return;
        };
        let open = self
            .envelope
            .pass
            .as_ref()
            .is_some_and(|p| p.id == self.now.id);
        // A file saved in the meantime owns the current revision.
        if !open || self.saved == self.now.id {
            self.commit_step(base);
            let hands = self.envelope.pass.take().map_or(vec![], |p| p.hands);
            self.envelope.pass = Some(Pass {
                id: self.now.id,
                hands,
            });
        }
        let missing = auto::points(&self.now.session, owner, &param).is_none();
        if missing {
            let rule = self.lane_new_rule(owner, &param);
            if auto::store(&mut self.now.session, owner, &param, vec![]).is_err() {
                return;
            }
            if rule.is_some() {
                self.now.session.with_shelf(owner, |f| f.set_rule(&param, rule));
            }
        }
        let original = auto::points(&self.now.session, owner, &param).unwrap_or_default();
        let before = blocks_in(&self.now.session, owner, &param);
        let rest = match &param {
            p if p.envelope() => 0.5,
            p => auto::read(&self.now.session, owner, p).unwrap_or(v),
        };
        let v = land(Some(scale), v);
        let until = (how == Hold::Brief).then(|| Instant::now() + BRIEF);
        let Some(pass) = &mut self.envelope.pass else {
            return;
        };
        let found = pass
            .hands
            .iter()
            .position(|h| h.owner == owner && h.param == param);
        let i = found.unwrap_or_else(|| {
            pass.hands.push(Hand {
                owner,
                param: param.clone(),
                original,
                before,
                rest,
                value: v,
                want: None,
                from: at,
                last: at,
                trail: Trail {
                    steps: scale.steps() > 0,
                    ..Trail::default()
                },
                until,
            });
            pass.hands.len() - 1
        });
        let h = &mut pass.hands[i];
        (h.value, h.until) = (v, until);
        if at >= h.last {
            h.last = at;
            h.trail.push(at, v);
        } else if how == Hold::Drag && h.trail.late(at, v) {
            // The picture was ahead of the finger. It had the old value there.
            h.trail.push(h.last, v);
        }
        if missing {
            // The graph has to know a curve before it can move.
            if let Err(e) = self.rebuild() {
                self.status = said!("{e:#}", e);
            }
        }
        if let Some(play) = &self.play {
            play.touch(owner, &param, Some(v));
        }
    }
    /// Tell a graph that has just been prepared about the hands.
    pub(in crate::studio) fn hold_on(&self) {
        self.sway_hold();
        if let (Some(play), Some(pass)) = (&self.play, &self.envelope.pass) {
            for h in &pass.hands {
                play.touch(h.owner, &h.param, Some(h.value));
            }
        }
    }
    /// The pointer let go. Latched values stay until playback stops.
    pub(in crate::studio) fn let_go(&mut self) {
        let now = Instant::now();
        if let Some(mut pass) = self.envelope.pass.take() {
            for h in pass.hands.iter_mut().filter(|h| h.until.is_none()) {
                if self.strand_mode(h.owner) == 1 {
                    h.until = Some(now);
                }
            }
            self.envelope.pass = Some(pass);
        }
        self.write_tick();
    }
    /// The same for one parameter, whose own hand let go elsewhere.
    pub(in crate::studio) fn let_go_of(&mut self, owner: Owner, param: &Param) {
        if self.strand_mode(owner) != 1 {
            return;
        }
        let param = &self.strand_into(owner, param);
        if let Some(pass) = &mut self.envelope.pass {
            let mine = |h: &&mut Hand| h.owner == owner && h.param == *param;
            for h in pass.hands.iter_mut().filter(mine) {
                h.until = Some(Instant::now());
            }
        }
        self.write_tick();
    }
    /// Go on writing up to the place that is heard now.
    pub(in crate::studio) fn write_tick(&mut self) {
        if !self.armed() {
            return;
        }
        let at = self.play.as_ref().map_or(0, |p| p.position());
        self.write_at(at);
    }
    pub(super) fn write_at(&mut self, at: u64) {
        if self.live.running {
            // A take or an overdub came in between. This goes on after it.
            self.write_on();
        }
        // A control that is being dragged on any page.
        let dragged = self.drag.as_ref().filter(|d| d.changed).and_then(|d| {
            let (owner, param) = self.parameter(d.hit.action)?;
            Some((owner, param, d.base.clone()))
        });
        if let Some((owner, param, base)) = dragged {
            if let Some(v) = auto::read(&self.now.session, owner, &param) {
                let base = self.envelope.before.clone().unwrap_or(base);
                // What is written must not depend on where the control was.
                let mut clean = self.now.session.clone();
                auto::restore(&mut clean, &base.session, owner, &param);
                let dragged = std::mem::replace(&mut self.now.session, clean);
                self.hold_control(base, owner, param.clone(), v, Hold::Drag, at);
                auto::restore(&mut self.now.session, &dragged, owner, &param);
            }
        }
        if self.envelope.mode == 3 {
            // The curves of a clip are drawn, not written.
            let owner = self.curve_owner();
            let shown = self.curve_param();
            if let Some(param) = shown.filter(|_| owner.host() == owner) {
                if self.hand_on(owner, &param).is_none() {
                    let v = self.curve_at(owner, &param, at);
                    let base = self.now.clone();
                    self.hold(base, owner, param, v, Hold::Drag, at);
                }
            }
        }
        for (owner, param) in self.strand_rewrites() {
            if self.hand_on(owner, &param).is_none() {
                let v = self.curve_at(owner, &param, at);
                let base = self.now.clone();
                self.hold(base, owner, param, v, Hold::Drag, at);
            }
        }
        let Some(mut pass) = self.envelope.pass.take() else {
            return;
        };
        let now = Instant::now();
        let shift = self.live_ahead(at);
        pass.hands.retain_mut(|h| {
            if at < h.last {
                // The loop began again, and so does the curve.
                let s = &self.now.session;
                h.original = auto::points(s, h.owner, &h.param).unwrap_or_default();
                h.before = blocks_in(s, h.owner, &h.param);
                (h.from, h.last) = (at, at);
                h.trail = Trail {
                    steps: h.trail.steps,
                    ..Trail::default()
                };
            }
            h.last = at;
            h.trail.push(at, h.value);
            let curve = h.curve();
            if self.live.running {
                self.live.note(auto::Written {
                    owner: h.owner,
                    param: h.param.clone(),
                    shift,
                    from: h.from,
                    to: h.last,
                    trail: h.trail.points(),
                    before: h.original.clone(),
                    curve: curve.clone(),
                });
            }
            let s = &mut self.now.session;
            let stored = match &h.before {
                Some(from) => s.store_over(from, h.owner, &h.param, curve),
                None => auto::store(s, h.owner, &h.param, curve),
            }
            .is_ok();
            let touch = self.strand_mode(h.owner) == 1;
            let keep = stored && !(touch && h.until.is_some_and(|t| now >= t));
            if !keep {
                self.hand_off(h);
            }
            keep
        });
        if !pass.hands.is_empty() {
            self.envelope.pass = Some(pass);
        }
    }
    fn hand_off(&self, h: &Hand) {
        if let Some(play) = &self.play {
            self.strand_play(h.owner, &h.param);
            play.touch(h.owner, &h.param, None);
        }
    }
    /// End writing. Everything so far is in the project already.
    pub(in crate::studio) fn finish_write(&mut self) {
        if let Some(pass) = self.envelope.pass.take() {
            for h in &pass.hands {
                self.hand_off(h);
            }
            let n = pass.hands.len();
            self.status = said!("{n} curves written   •   Ctrl+Z to undo", n);
        }
    }

    // ----------------------------------------------------- controls elsewhere

    /// Begin a drag from where the curve has the control.
    pub(in crate::studio) fn seed(&mut self, a: Action) {
        self.envelope.before = None;
        if !self.armed() {
            return;
        }
        let Some((owner, param)) = self.parameter(a) else {
            return;
        };
        if !self.strand_writes(owner) {
            return;
        }
        let used = auto::points(&self.now.session, owner, &param).is_some_and(|p| !p.is_empty())
            || self.strand_into(owner, &param).layer().is_some();
        if used {
            let v = self.hand_start(owner, &param, self.cursor);
            let before = self.now.clone();
            if auto::write(&mut self.now.session, owner, &param, v).is_ok() {
                self.envelope.before = Some(before);
            }
        }
    }
    /// After a drag that was written to a curve, or meant to be, the control
    /// goes back. False leaves the drag to be an ordinary edit.
    pub(in crate::studio) fn hand_released(&mut self, d: &Drag) -> bool {
        let before = self.envelope.before.take();
        if !self.armed() && before.is_none() {
            return false;
        }
        let Some((owner, param)) = self.parameter(d.hit.action) else {
            return false;
        };
        if before.is_none() && !self.strand_writes(owner) {
            return false;
        }
        let base = before.as_ref().unwrap_or(&d.base).clone();
        let into = self.strand_into(owner, &param);
        let mut written = self.hand_on(owner, &into).is_some();
        let v = auto::read(&self.now.session, owner, &param);
        auto::restore(&mut self.now.session, &base.session, owner, &param);
        if d.changed && !written {
            // Over before it was first looked at.
            if let (Some(v), Some(at)) = (v, self.play.as_ref().map(|p| p.position())) {
                self.hold_control(base, owner, param, v, Hold::Drag, at);
                written = true;
            }
        }
        if written {
            self.let_go();
        }
        self.update_mix();
        written || !d.changed || before.is_some()
    }
    /// An edit that only moved one parameter is written to its curve while
    /// writing is armed. Any other ends the pass.
    pub(in crate::studio) fn absorb(&mut self, base: &Revision) -> bool {
        self.envelope.quiet = false;
        if !self.armed() {
            return false;
        }
        let Some((owner, param)) = one_move(&base.session, &self.now.session) else {
            self.finish_write();
            return false;
        };
        let s = &self.now.session;
        if !self.strand_writes(owner) {
            return false;
        }
        if auto::fixed(s, owner, &param).is_some() {
            self.finish_write();
            return false;
        }
        let read = |s: &Session| auto::read(s, owner, &param);
        let (Some(old), Some(new)) = (read(&base.session), read(s)) else {
            return false;
        };
        let into = self.strand_into(owner, &param);
        let used = auto::points(s, owner, &param).is_some_and(|p| !p.is_empty())
            || into.layer().is_some()
            || self.hand_on(owner, &param).is_some();
        let steps = auto::info(s, owner, &param).map_or(0, |i| i.scale.steps());
        let at = self.play.as_ref().map_or(0, |p| p.position());
        // Clicks step from where the curve is, not from the resting control.
        let v = match used.then(|| self.hand_start(owner, &param, at)) {
            None => new,
            Some(v) if steps == 1 => 1. - v.round(),
            Some(v) => (v + new - old).clamp(0., 1.),
        };
        self.now.session = base.session.clone();
        self.envelope.quiet = param != Param::Mute;
        self.hold_control(base.clone(), owner, param, v, Hold::Brief, at);
        true
    }
    /// Whether the graph already has what an edit changed.
    pub(in crate::studio) fn settled(&mut self) -> bool {
        std::mem::take(&mut self.envelope.quiet)
    }
    /// A learned controller moved a parameter to a value, a moment ago.
    pub(in crate::studio) fn controller(
        &mut self,
        owner: Owner,
        param: Param,
        v: f32,
        ago: Duration,
    ) {
        let Some(at) = self.play.as_ref().map(|p| p.position()) else {
            return;
        };
        let (param, v) = self.now.session.of_today(owner, param, v);
        let late = (ago.as_secs_f64() * RATE as f64) as u64;
        let base = self.now.clone();
        self.hold_control(base, owner, param, v, Hold::Brief, at.saturating_sub(late));
    }
    /// The same for a finger, which has its hand on it until `let_go_of`. It is
    /// written at the very frame that was current when the finger moved, and
    /// not where the last block of sound ended.
    pub(in crate::studio) fn finger(
        &mut self,
        owner: Owner,
        param: Param,
        v: f32,
        ago: Duration,
    ) {
        let when = self.moment().checked_sub(ago);
        let Some(p) = &self.play else { return };
        let (at, done) = (p.position(), p.performed() as f64);
        let then = when.and_then(|t| p.clock().frame_at(t));
        let late = then.map_or(0., |f| (done - f).clamp(0., RATE as f64));
        let at = at.saturating_sub(late.round() as u64);
        let base = self.now.clone();
        self.hold(base, owner, param, v, Hold::Drag, at);
    }
    /// The same for a control that knows when a finger is on it. It holds on
    /// until `let_go_of`.
    pub(in crate::studio) fn controller_held(
        &mut self,
        owner: Owner,
        param: Param,
        v: f32,
        ago: Duration,
    ) {
        let Some(at) = self.play.as_ref().map(|p| p.position()) else {
            return;
        };
        let (param, v) = self.now.session.of_today(owner, param, v);
        let late = (ago.as_secs_f64() * RATE as f64) as u64;
        let base = self.now.clone();
        self.hold(base, owner, param, v, Hold::Drag, at.saturating_sub(late));
    }
}

/// What notes play by, but for the settings that have a lane.
fn beside(s: &Session) -> (session::notefx::Play, bool) {
    let play = session::notefx::Play {
        groove: Default::default(),
        ..s.play
    };
    (play, s.play.groove.on)
}
/// The only difference between two sessions, if that is one parameter.
pub(in crate::studio) fn one_move(old: &Session, new: &Session) -> Option<(Owner, Param)> {
    if old.tracks.len() != new.tracks.len()
        || old.routing.buses.len() != new.routing.buses.len()
        || !old.time_same(new)
        || old.quantum != new.quantum
        || (old.master, old.bus_gain) != (new.master, new.bus_gain)
        || old.extra_groups != new.extra_groups
        || beside(old) != beside(new)
    {
        return None;
    }
    let tracks = old.tracks.iter().zip(&new.tracks).enumerate();
    let tracks = tracks
        .filter(|(_, (a, b))| a.lane != b.lane)
        .map(|(i, _)| Owner::Track(i));
    let buses = old.routing.buses.iter().zip(&new.routing.buses);
    let buses = buses.filter(|(a, b)| a != b).map(|(a, _)| Owner::Bus(a.id));
    let project = (&old.globals, &old.routing.master) != (&new.globals, &new.routing.master)
        || old.play != new.play;
    let mut owners = tracks.chain(buses).chain(project.then_some(Owner::PROJECT));
    let owner = owners.next()?;
    if owners.next().is_some() {
        return None;
    }
    let mut moved = auto::list(old, owner)
        .into_iter()
        .filter(|p| auto::read(old, owner, p) != auto::read(new, owner, p));
    let param = moved.next()?;
    if moved.next().is_some() {
        return None;
    }
    // Everything else has to be the same.
    let mut trial = old.clone();
    auto::restore(&mut trial, new, owner, &param);
    let same = match owner {
        Owner::Track(i) | Owner::Clip(i, _) => {
            // Clips follow a render of new instrument settings.
            let (a, b) = (&trial.tracks[i], &new.tracks[i]);
            let media = a.same_audio(b);
            a.lane == b.lane && (media || param.played())
        }
        Owner::PROJECT => {
            trial.globals == new.globals
                && trial.routing.master == new.routing.master
                && trial.play == new.play
        }
        Owner::Bus(_) => trial.routing == new.routing,
        Owner::Slot(..) => false,
    };
    same.then_some((owner, param))
}

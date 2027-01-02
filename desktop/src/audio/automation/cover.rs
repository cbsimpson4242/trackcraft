// SPDX-License-Identifier: GPL-3.0-or-later
//! What automation clips of the launcher do to a setting.
//!
//! While one of them plays, its curve takes the place of the lane of the same
//! kind. An absolute curve also comes before the one that a clip with music has
//! for the setting. A relative one takes the place of the lane's, and what
//! clips with music lay over the setting goes on beside it. A hand on the
//! setting comes before all of that, and modulation is added on top.
//!
//! Once the clip is over, stopped or replaced by one without a curve for the
//! setting, its own choice counts: the last value stays, the one from before
//! the clip comes back, or the lane is followed again. Clips that take over
//! from each other count as one for the value from before. A value that stays
//! ends as soon as a hand lets go of the setting or its knob is moved, and
//! going back to the arrangement always gives the setting back to its lane.
use super::*;
use crate::{
    audio::deck::Launch,
    session::launcher::{Ending, Rail},
};

#[derive(Clone)]
enum Way {
    /// The lane, or whatever is there without these clips.
    Open,
    Hold(f32),
    Clip {
        clip: Arc<Clip>,
        curve: usize,
        motion: Motion,
        /// Launched on this performance frame, from this position.
        at: u64,
        entry: u64,
        /// See `Scene`.
        first: u64,
    },
}
/// What counts from performance frame `from` on.
#[derive(Clone)]
struct Span {
    from: u64,
    way: Way,
    /// Where the setting was before the clip.
    origin: f32,
}
impl Span {
    fn plays(&self, frame: u64) -> bool {
        match &self.way {
            Way::Clip {
                motion, at, entry, ..
            } => motion.at(*entry, frame.saturating_sub(*at)).is_some(),
            _ => false,
        }
    }
}
/// Frames over which one thing is read straight on.
struct Part<'a> {
    from: u64,
    to: u64,
    what: Read<'a>,
}
enum Read<'a> {
    Open,
    Flat(f32),
    /// Points, the frame there minus the performance frame, and the pass that
    /// their ranges are thrown on.
    Points(&'a [Point], i64, Pass),
}
pub(super) struct Cover {
    spans: VecDeque<Span>,
    /// All of them are kept, for a print.
    whole: bool,
    /// The seed of the project, for points with a range.
    seed: u32,
    /// That of whoever counts the performance.
    rate: Rate,
}
impl Default for Cover {
    fn default() -> Self {
        Self::new(0, Rate::FILE)
    }
}
impl Cover {
    fn new(seed: u32, rate: Rate) -> Self {
        Self {
            rate,
            spans: VecDeque::with_capacity(RUNS),
            whole: false,
            seed,
        }
    }
    /// The same project may get other dice.
    pub(super) fn reseed(&mut self, seed: u32) {
        self.seed = seed;
    }
    /// Whoever reads points of a clip on some pass.
    fn throw(&self, pass: Pass) -> Throw {
        let seed = self.seed;
        Throw { seed, pass }
    }
    pub fn is_empty(&self) -> bool {
        self.spans.is_empty()
    }
    fn part(&self, at: u64) -> Part<'_> {
        let i = self.spans.partition_point(|s| s.from <= at);
        let end = self.spans.get(i).map_or(u64::MAX, |s| s.from);
        let whole = |from, what| Part {
            from,
            to: end,
            what,
        };
        let Some(s) = i.checked_sub(1).map(|i| &self.spans[i]) else {
            return whole(0, Read::Open);
        };
        let Way::Clip {
            clip,
            curve,
            motion,
            at: began,
            entry,
            first: thrown,
        } = &s.way
        else {
            return match s.way {
                Way::Hold(v) => whole(s.from, Read::Flat(v)),
                _ => whole(s.from, Read::Open),
            };
        };
        let points = &clip.curves[*curve].points[..];
        let age = at.saturating_sub(*began);
        if motion.at(*entry, age).is_none() {
            let from = (*began + clip.len.saturating_sub(*entry)).max(s.from);
            let last = || {
                let t = self.throw(Pass::heard(*thrown, self.rate));
                dice::value_on(points, clip.offset + clip.len - 1, t).unwrap_or(s.origin)
            };
            return match clip.cue().end {
                Ending::Keep => whole(from, Read::Flat(last())),
                Ending::Back => whole(from, Read::Flat(s.origin)),
                Ending::Lane => whole(from, Read::Open),
            };
        }
        let round = motion.turn((*entry, *entry, 0), age);
        // As for clips with music: every launch and every round throws anew.
        let pass = Pass::heard(*thrown, self.rate).and(Pass::turn(round.cycle as u64));
        // It may have begun before the song did.
        let start = (*began + age) as i64 - round.since as i64;
        let to = (start + (round.to - round.from) as i64).max(0) as u64;
        let (first, last) = match at < to {
            true => (start.max(0) as u64, to),
            // The odd frame that keeps a loop in time repeats the last one.
            false => (to, to + 1),
        };
        let here = match at < to {
            true => clip.offset + round.from + round.since,
            false => clip.offset + round.to - 1,
        };
        Part {
            from: first.max(s.from),
            to: last.min(end),
            what: Read::Points(points, here as i64 - at as i64, pass),
        }
    }
    /// Put a span there. Whatever was to come from then on is forgotten.
    fn push(&mut self, span: Span) {
        self.cut(span.from);
        if self.spans.len() == RUNS && !self.whole {
            self.spans.pop_front();
        }
        self.spans.push_back(span);
    }
    /// The clips play something else from a frame on. `last` is where the
    /// setting was right before.
    fn turn(&mut self, param: &Param, from: u64, scene: &Scene, last: f32) {
        let before = from.saturating_sub(1);
        let back = self.spans.back();
        let origin = match back {
            Some(s) if s.plays(before) => s.origin,
            _ => last,
        };
        let curve = match scene {
            Scene::Clip { clip, .. } if !clip.silent => {
                let mine = |c: &Curve| c.param == *param && !c.points.is_empty();
                clip.curves.iter().position(mine)
            }
            _ => None,
        };
        let way = match (scene, curve) {
            (Scene::Arrangement, _) => match back.map(|s| &s.way) {
                None | Some(Way::Open) => return,
                _ => Way::Open,
            },
            (
                Scene::Clip {
                    clip,
                    motion,
                    at,
                    entry,
                    first,
                },
                Some(curve),
            ) => Way::Clip {
                clip: clip.clone(),
                curve,
                motion: *motion,
                at: *at,
                entry: *entry,
                first: *first,
            },
            _ => match back.map(|s| &s.way) {
                Some(Way::Clip { clip, .. }) => match clip.cue().end {
                    Ending::Keep => Way::Hold(last),
                    Ending::Back => Way::Hold(origin),
                    Ending::Lane => Way::Open,
                },
                _ => return,
            },
        };
        self.push(Span { from, way, origin });
    }
    fn cut(&mut self, from: u64) {
        while self.spans.back().is_some_and(|s| s.from >= from) {
            self.spans.pop_back();
        }
    }
}

/// What a launch lets the clips of its row play.
fn scene(e: &Launch) -> Scene {
    match (&e.clip, e.stop) {
        (Some(clip), _) => Scene::Clip {
            clip: clip.clone(),
            motion: Motion::new(clip, e.bpm, e.rate),
            at: e.frame,
            entry: e.from,
            first: e.thrown(),
        },
        (None, true) => Scene::Rest,
        _ => Scene::Arrangement,
    }
}

/// What the automation clips of the launcher do to a setting, for whoever shows
/// where it is.
pub struct Shown {
    pub owner: Owner,
    pub param: Param,
    cover: Cover,
}
impl Shown {
    pub fn new(owner: Owner, param: Param, seed: u32) -> Self {
        Self {
            owner,
            param,
            cover: Cover::new(seed, Rate::FILE),
        }
    }
    /// The project has other dice from now on.
    pub fn reseed(&mut self, seed: u32) {
        self.cover.reseed(seed);
    }
    /// The value at a performance frame. None if the lane or the knob has it.
    pub fn at(&self, at: u64) -> Option<f32> {
        match self.cover.part(at).what {
            Read::Open => None,
            Read::Flat(v) => Some(v),
            Read::Points(p, off, pass) => {
                dice::value_on(p, frame(at, off), self.cover.throw(pass))
            }
        }
    }
    /// A clip of the row begins or ends. `lane` is where the setting was right
    /// before, had there been no such clip.
    pub fn launch(&mut self, e: &Launch, lane: f32) {
        self.turn(e.frame, &scene(e), lane);
    }
    /// The clip that plays has other curves from a frame on. `began` is the
    /// frame of its launch, the place in the clip where that went, and where its
    /// dice count from.
    pub fn renew(
        &mut self,
        from: u64,
        clip: &Arc<Clip>,
        motion: Motion,
        (at, entry, first): (u64, u64, u64),
        lane: f32,
    ) {
        let scene = Scene::Clip {
            clip: clip.clone(),
            motion,
            at,
            entry,
            first,
        };
        self.turn(from, &scene, lane);
    }
    fn turn(&mut self, from: u64, scene: &Scene, lane: f32) {
        self.cover.cut(from);
        let last = self.at(from.saturating_sub(1)).unwrap_or(lane);
        self.cover.turn(&self.param, from, scene, last);
    }
    /// A hand has had it, or its knob was moved. What only stays ends here.
    pub fn let_go(&mut self, at: u64) {
        if matches!(self.cover.part(at).what, Read::Flat(_)) {
            self.cover.push(Span {
                from: at,
                way: Way::Open,
                origin: 0.,
            });
        }
    }
}

/// Whether an automation clip in a slot of this owner has such a curve.
pub(super) fn swept(s: &Session, owner: Owner, param: &Param) -> bool {
    let all = s.sweeps(Rail::of(owner));
    let mut all = crate::session::launcher::sweeps::curves(all);
    all.any(|c| c.param == *param)
}

impl Line {
    /// Room for what clips of the launcher do to it, whose ranges are thrown
    /// with a seed.
    pub(super) fn covered(mut self, seed: Option<u32>) -> Self {
        self.cover = seed.map(|seed| Box::new(Cover::new(seed, self.rate)));
        self
    }
    /// The value at a performance frame, a hand aside.
    fn stood(&self, at: u64) -> f32 {
        match &self.cover {
            Some(cover) => self.plain(&cover.part(at), at),
            None => self.rest,
        }
    }
    /// From performance frame `from` on, this is what the automation clips of
    /// the launcher play: nothing of theirs, a stop, or a clip.
    pub(in crate::audio) fn lead(&mut self, param: &Param, from: u64, scene: &Scene) {
        match param.layer() {
            None => self.lead_on(from, scene),
            Some(layer) => {
                if let Some(l) = self.over.part(layer, false) {
                    l.lead_on(from, scene);
                }
            }
        }
    }
    fn lead_on(&mut self, from: u64, scene: &Scene) {
        let Some(cover) = &mut self.cover else { return };
        cover.cut(from);
        let last = self.stood(from.saturating_sub(1));
        let Some(cover) = &mut self.cover else { return };
        cover.turn(&self.param, from, scene, last);
    }
    /// A hand has had the setting in the meantime: a value that only stays from
    /// a clip that is over ends here.
    pub(super) fn let_go(&mut self) {
        let from = self.last.map_or(0, |(at, _)| at.max(-1) + 1) as u64;
        let Some(cover) = &mut self.cover else { return };
        if !matches!(cover.part(from).what, Read::Flat(_)) {
            return;
        }
        let i = cover.spans.partition_point(|s| s.from < from);
        let old = cover.spans.get(i).filter(|s| s.from == from);
        if old.is_some() {
            // Something else begins right here.
            return;
        }
        if cover.spans.len() == RUNS && !cover.whole {
            cover.spans.pop_front();
        }
        let i = cover.spans.partition_point(|s| s.from < from);
        let open = Span {
            from,
            way: Way::Open,
            origin: 0.,
        };
        cover.spans.insert(i, open);
        // Where a clip begins that is known already, it now comes after this.
        let next = cover.spans.get(i + 1);
        let next = next.filter(|s| matches!(s.way, Way::Clip { .. }));
        if let Some(at) = next.map(|s| s.from) {
            let origin = self.stood(at - 1);
            if let Some(cover) = &mut self.cover {
                cover.spans[i + 1].origin = origin;
            }
        }
    }
    /// Go on from what clips of the launcher did to another line.
    pub(super) fn follow_cover(&mut self, old: &Line) {
        if let (Some(new), Some(was)) = (&mut self.cover, &old.cover) {
            new.spans.clear();
            new.spans.extend(was.spans.iter().cloned());
        }
    }
    /// The value at a performance frame, as far as one of these clips has a
    /// part in it.
    pub(super) fn lead_at(&self, at: i64, hard: bool) -> Option<f32> {
        let cover = self.cover.as_ref().filter(|c| !c.is_empty())?;
        let at = at.max(0) as u64;
        let part = cover.part(at);
        let far = part.from == 0 || at - part.from >= self.soft_over();
        if matches!(part.what, Read::Open) && (far || hard) {
            return None;
        }
        Some(self.led(cover, part, at, hard))
    }
    /// The same wherever it comes from. Without `hard`, every step within the
    /// curves and between them is crossed as it will be once they are printed.
    fn led<'a>(&self, cover: &'a Cover, mut part: Part<'a>, at: u64, hard: bool) -> f32 {
        let now = self.plain(&part, at);
        if hard {
            return now;
        }
        let mut rest = 0.;
        let soft = self.soft_over();
        loop {
            rest += self.steps(&part, at);
            let since = at - part.from;
            if part.from == 0 || since >= soft {
                return now + rest;
            }
            let before = cover.part(part.from - 1);
            let step = self.plain(&before, part.from - 1) - self.plain(&part, part.from);
            if step.abs() > STEP {
                rest += step * unfinished(since, soft);
            }
            part = before;
        }
    }
    fn cover_throw(&self, pass: Pass) -> Throw {
        self.cover.as_ref().map_or(Throw::default(), |c| c.throw(pass))
    }
    /// The value in a part, with every step at once.
    fn plain(&self, part: &Part, at: u64) -> f32 {
        match part.what {
            Read::Flat(v) => v,
            Read::Points(p, off, pass) => {
                dice::value_on(p, frame(at, off), self.cover_throw(pass)).unwrap_or(self.rest)
            }
            Read::Open if self.runs.is_empty() => {
                let (at, t) = (self.timeline(at as i64), self.at_lap(at as i64));
                dice::value_on(&self.data.points, at, t).unwrap_or(self.rest)
            }
            Read::Open => self.plainly(&self.stretch(at), at),
        }
    }
    /// What is left at `at` of the steps inside of a part.
    fn steps(&self, part: &Part, at: u64) -> f32 {
        let (high, soft) = (at.min(part.to - 1), self.soft_over());
        match part.what {
            Read::Flat(_) => 0.,
            Read::Points(p, off, pass) => {
                within(p, off, (part.from, high), at, self.cover_throw(pass), soft)
            }
            Read::Open if self.runs.is_empty() => {
                // The loop of the song may have started over in between.
                let mut rest = match self.wrap {
                    Some((wrap, _)) if (part.from + 1..=high).contains(&wrap) => {
                        self.around(at as i64)
                    }
                    _ => 0.,
                };
                let off = self.timeline(high as i64) as i64 - high as i64;
                let t = self.at_lap(high as i64);
                rest += within(&self.data.points, off, (part.from, high), at, t, soft);
                rest
            }
            Read::Open => {
                let mut rest = 0.;
                let mut high = high;
                loop {
                    let s = self.stretch(high);
                    let from = s.from.max(part.from);
                    let t = self.throw(s.pass);
                    rest += within(self.read(&s), s.off, (from, high), at, t, soft);
                    if s.from <= part.from || at - s.from >= soft {
                        return rest;
                    }
                    high = s.from - 1;
                    let before = self.plainly(&self.stretch(high), high);
                    let step = before - self.plainly(&s, s.from);
                    if step.abs() > STEP {
                        rest += step * unfinished(at - s.from, soft);
                    }
                }
            }
        }
    }
    /// As `corner`, where one of these clips has a part in it.
    pub(super) fn lead_corner(&self, now: i64) -> Option<bool> {
        let cover = self.cover.as_ref().filter(|c| !c.is_empty())?;
        let at = now.max(0) as u64;
        let part = cover.part(at);
        if part.from == at || part.to == at + 1 {
            return Some(true);
        }
        match part.what {
            Read::Open => None,
            Read::Flat(_) => Some(false),
            Read::Points(p, off, _) => {
                let here = (at as i64 + off).max(0) as u64;
                let i = p.partition_point(|p| p.at <= here);
                let held = i > 0 && p[i - 1].shape == Shape::Hold;
                Some(
                    i > 0 && p[i - 1].at == here
                        || held && p.get(i).is_some_and(|b| b.at == here + 1),
                )
            }
        }
    }
}
/// Write what the automation clips of the launcher did in a performance up to
/// `end` into the curves of their rows and, where clips on the timeline have
/// curves of their own there, into those. Everything else is printed already.
/// What a hand has `written` in the meantime is there, and stays.
pub fn printed(s: &mut Session, events: &[Launch], end: u64, written: &[Written]) -> Result<()> {
    let mut rows: Vec<Rail> = vec![];
    for rail in events.iter().filter_map(|e| Rail::numbered(e.track)) {
        if !rows.contains(&rail) {
            rows.push(rail);
        }
    }
    for rail in rows {
        let owner = rail.owner();
        let mine = |e: &&Launch| e.track == rail.number() && e.frame < end;
        let events: Vec<_> = events.iter().filter(mine).collect();
        let mut params: Vec<&Param> = vec![];
        let clips = events.iter().filter_map(|e| e.clip.as_deref());
        for c in clips.flat_map(|c| &c.curves) {
            if !c.points.is_empty() && !params.contains(&&c.param) {
                params.push(&c.param);
            }
        }
        for param in params {
            if s.can_sweep(owner, param) {
                print(s, owner, param, &events, end, written)?;
            }
        }
    }
    Ok(())
}
fn print(
    s: &mut Session,
    owner: Owner,
    param: &Param,
    events: &[&Launch],
    end: u64,
    written: &[Written],
) -> Result<()> {
    let hands: Vec<(u64, u64)> = written
        .iter()
        .filter(|w| w.owner == owner && w.param == *param)
        .map(|w| (w.from + w.shift, w.to + w.shift + 1))
        .collect();
    // A line goes through all of it once more.
    let rest = param.layer().map(|l| l.neutral());
    let rest = rest.or_else(|| read(s, owner, param)).unwrap_or(0.);
    let mut data = Data::of(s, owner, param);
    if data.plain {
        data = Data {
            points: points(s, owner, param).unwrap_or_default(),
            ..Data::default()
        };
    }
    let mut line = Line::new(param.clone(), data, rest, s.rate).covered(Some(s.play.throws()));
    line.cover.iter_mut().for_each(|c| c.whole = true);
    let mut ends: Vec<u64> = hands.iter().map(|h| h.1).collect();
    ends.sort_unstable();
    let mut ends = ends.into_iter().peekable();
    let mut release = |line: &mut Line, until: u64| {
        while let Some(at) = ends.next_if(|at| *at <= until) {
            line.last = Some((at as i64 - 1, 0.));
            line.let_go();
        }
    };
    for e in events {
        release(&mut line, e.frame);
        line.lead_on(e.frame, &scene(e));
    }
    release(&mut line, end);
    let Some(cover) = line.cover.as_deref().filter(|c| !c.is_empty()) else {
        return Ok(());
    };
    let mut old = points(s, owner, param).unwrap_or_default();
    if old.is_empty() {
        // Without a lane it stood where its knob is.
        old.push(Point::new(0, rest, Shape::Hold));
    }
    let own = |c: &Clip| c.curves.iter().any(|c| c.param == *param);
    let clips = match owner {
        Owner::Track(i) => s.tracks[i].lane.clips.iter().any(own),
        _ => false,
    };
    let mut traces: Vec<Written> = vec![];
    let mut count = 0;
    let mut at = 0;
    while at < end {
        // Together up to where the setting is given back, or a hand comes.
        let from = at;
        let mut trail: Vec<Point> = vec![];
        while at < end {
            let hand = hands.iter().find(|h| (h.0..h.1).contains(&at));
            let part = cover.part(at);
            if hand.is_some() || matches!(part.what, Read::Open) {
                break;
            }
            let next = hands.iter().map(|h| h.0).filter(|h| *h > at).min();
            let to = part.to.min(next.unwrap_or(end)).min(end);
            let mut piece = match part.what {
                Read::Flat(v) => vec![Point::new(at, v, Shape::Hold)],
                Read::Points(p, off, pass) => {
                    let mut p = super::around(p, (frame(at, off), frame(to, off))).to_vec();
                    cut(&mut p, frame(at, off));
                    cut(&mut p, frame(to - 1, off));
                    p.retain(|p| (frame(at, off)..frame(to, off)).contains(&p.at));
                    for p in &mut p {
                        p.at = (p.at as i64 - off) as u64;
                    }
                    // Its ranges land where they were heard.
                    dice::on_pass(&mut p, pass);
                    p
                }
                Read::Open => vec![],
            };
            count += piece.len();
            ensure!(count <= MOST, "Performance too dense to capture");
            join(&mut trail, &piece);
            trail.append(&mut piece);
            at = to;
        }
        if at > from {
            splice(&mut old, (from, at), &trail);
            if clips {
                traces.push(Written {
                    owner,
                    param: param.clone(),
                    shift: 0,
                    from,
                    to: at - 1,
                    trail,
                    before: vec![],
                    curve: vec![],
                });
            }
            continue;
        }
        let hand = hands.iter().filter(|h| (h.0..h.1).contains(&at));
        at = match hand.map(|h| h.1).max() {
            Some(end) => end,
            None => cover.part(at).to,
        };
    }
    unmet(&mut old);
    store(s, owner, param, old)?;
    if let Owner::Track(i) = owner {
        handed(&mut s.tracks[i].lane.clips, i, &traces);
    }
    Ok(())
}
/// Points that a print may add to one curve.
const MOST: usize = 1 << 18;
/// Put a stretch of points in the place of what is there.
fn splice(all: &mut Vec<Point>, (from, to): (u64, u64), new: &[Point]) {
    if let Some(before) = from.checked_sub(1) {
        cut(all, before);
    }
    let after = cut(all, to).unwrap_or(all.len());
    let tail = all.split_off(after);
    all.retain(|p| p.at < from);
    let mut new = new.to_vec();
    // The last value stays up to the frame before the end.
    cut(&mut new, to - 1);
    join(all, &new);
    join(&mut new, &tail);
    all.extend(new);
    all.extend(tail);
}
fn frame(at: u64, off: i64) -> u64 {
    (at as i64 + off).max(0) as u64
}

/// What is left at `at` of the held steps between two performance frames, the
/// first one not counted. The frame of the curve is `off` more.
fn within(p: &[Point], off: i64, (from, to): (u64, u64), at: u64, t: Throw, soft: u64) -> f32 {
    let i = p.partition_point(|p| p.at <= frame(to, off));
    let mut rest = 0.;
    for j in (1..i).rev() {
        let since = (at as i64 + off - p[j].at as i64) as u64;
        if p[j].at <= frame(from, off) || since >= soft {
            break;
        }
        if p[j - 1].shape == Shape::Hold {
            rest += (p[j - 1].thrown(t) - p[j].thrown(t)) * unfinished(since, soft);
        }
    }
    rest
}

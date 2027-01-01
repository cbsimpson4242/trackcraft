// SPDX-License-Identifier: GPL-3.0-or-later
//! One level for everything of a stem type, which is the fader of the stems
//! view.
//!
//! A trim is a gain of its own behind the fader of every member. It never
//! writes to a member: their faders and the curves of their faders stay as they
//! are, and what is heard is both together. So the balance inside of a type is
//! kept, and a lane of a trim and a lane of a member work side by side.
//!
//! It is applied in one place, `Node::play` in `routing.rs`, to what a strip has
//! behind its fader. Its output, the sends behind the fader, keys that listen
//! there, meters and stems have it, and sends ahead of the fader do not. The way
//! of a trim is worked out once for each block at the cursor, like that of the
//! crossfader, and everyone reads the part that belongs to its own sound.
//!
//! The members are those of `Session::members`: a bus that others of its type
//! play into is none, or they would be turned down twice.
use super::{
    automation::{Line, Owner, Param, Scene, Visit},
    modulation::run::Engine,
    routing::{Router, Stretch},
    Frame, BLOCK,
};
use crate::audio::exact::Exact;
use crate::session::{stemtypes::Type, Rate, Session};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// Highest gain, as of any fader.
pub const MOST: f32 = 2.;
/// The lowest gain of a trim, -80 dB, in a render whose sound goes through that
/// trim again. What was turned down further could not be turned up again.
const LEAST: f32 = 1e-4;
/// Types that the meters have room for. More of them play, but show nothing.
pub const METERS: usize = 64;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Trim {
    of: Type,
    gain: f32,
}
/// As a project keeps them. A trim at rest is the same as none, and is left out
/// of the file.
#[derive(Clone, Debug, Default)]
pub struct Trims {
    /// By type.
    list: Vec<Trim>,
    /// Who belongs to which type, where that is not said by the project itself:
    /// in the copies of it that an export makes.
    lent: Option<Vec<(Owner, Type)>>,
}
impl Trims {
    fn moved(&self) -> impl Iterator<Item = &Trim> {
        self.list.iter().filter(|t| t.gain != 1.)
    }
    /// All of them are at rest.
    pub fn is_empty(&self) -> bool {
        self.moved().next().is_none()
    }
    // Range checks also reject NaN.
    pub fn valid(&self) -> bool {
        self.list
            .iter()
            .all(|t| t.of.valid() && (0. ..=MOST).contains(&t.gain))
            && self.list.windows(2).all(|t| t[0].of < t[1].of)
    }
    pub fn gain(&self, of: &Type) -> f32 {
        let at = self.list.iter().find(|t| t.of == *of);
        at.map_or(1., |t| t.gain)
    }
    pub fn gain_mut(&mut self, of: &Type) -> &mut f32 {
        let at = match self.list.binary_search_by(|t| t.of.cmp(of)) {
            Ok(at) => at,
            Err(at) => {
                let new = Trim {
                    of: of.clone(),
                    gain: 1.,
                };
                self.list.insert(at, new);
                at
            }
        };
        &mut self.list[at].gain
    }
    pub fn types(&self) -> impl Iterator<Item = &Type> {
        self.moved().map(|t| &t.of)
    }
    pub fn lend(&mut self, to: Vec<(Owner, Type)>) {
        self.lent = Some(to);
    }
}
impl PartialEq for Trims {
    fn eq(&self, other: &Self) -> bool {
        self.moved().eq(other.moved()) && self.lent == other.lent
    }
}
impl Serialize for Trims {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.collect_seq(self.moved())
    }
}
impl<'de> Deserialize<'de> for Trims {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        let mut list = Vec::<Trim>::deserialize(from)?;
        list.sort_by(|a, b| a.of.cmp(&b.of));
        Ok(Self { list, lent: None })
    }
}

/// Who is turned down by which trim: the types of a project, and one of them for
/// each member, tracks first and then buses.
pub struct Parts {
    pub types: Vec<Type>,
    pub of: Vec<Option<usize>>,
}
impl Parts {
    pub fn new(s: &Session) -> Self {
        let tracks = s.tracks.len();
        let mut of = vec![None; tracks + s.routing.buses.len()];
        let at = |owner: Owner| match owner {
            Owner::Track(i) => Some(i).filter(|i| *i < tracks),
            Owner::Bus(id) => s.routing.index(id).map(|k| tracks + k),
            Owner::Clip(..) | Owner::Slot(..) => None,
        };
        if let Some(lent) = &s.routing.master.trims.lent {
            let mut types: Vec<Type> = lent.iter().map(|x| x.1.clone()).collect();
            types.sort_unstable();
            types.dedup();
            for (owner, t) in lent {
                if let Some(i) = at(*owner) {
                    of[i] = types.iter().position(|x| x == t);
                }
            }
            return Self { types, of };
        }
        if !s.typed() {
            return Self { types: vec![], of };
        }
        let all = s.types();
        let types = all.used();
        for (n, t) in types.iter().enumerate() {
            let m = s.members(&all, t);
            for i in m.tracks {
                of[i] = Some(n);
            }
            for i in m.buses.into_iter().filter_map(|id| at(Owner::Bus(id))) {
                of[i] = Some(n);
            }
        }
        Self { types, of }
    }
}
/// What a strip knows of its trim.
#[derive(Default)]
pub(super) struct Hold {
    of: Option<(usize, Type)>,
    /// The gain at the end of the last block.
    gain: f32,
    /// It goes over from this gain in the next block, since it was of another
    /// type until now.
    from: Option<f32>,
}
impl Parts {
    pub(super) fn hold(&self, i: usize) -> Hold {
        let of = self.of.get(i).copied().flatten();
        Hold {
            of: of.map(|n| (n, self.types[n].clone())),
            gain: 1.,
            from: None,
        }
    }
}
impl Hold {
    pub fn of(&self) -> Option<usize> {
        self.of.as_ref().map(|o| o.0)
    }
    pub fn is(&self, of: &Type) -> bool {
        self.of.as_ref().is_some_and(|o| o.1 == *of)
    }
    pub fn apply(&mut self, all: &Bank, late: usize, post: &mut [f32]) {
        self.gain = self.pass(all, late, post);
        self.from = None;
    }
    /// The same for another signal of the strip, ahead of `apply`. Returns the
    /// gain that it has ended with.
    pub fn pass(&self, all: &Bank, late: usize, post: &mut [f32]) -> f32 {
        match (&self.of, self.from) {
            (Some((n, _)), from) => all.apply(*n, late, from, post),
            (None, Some(from)) => {
                for (i, f) in post.chunks_exact_mut(2).take(all.frames).enumerate() {
                    let gain = from + (1. - from) * (i + 1) as f32 / all.frames as f32;
                    f[0] *= gain;
                    f[1] *= gain;
                }
                1.
            }
            _ => self.gain,
        }
    }
    /// Go on from the same strip in another graph.
    pub fn follow(&mut self, old: &Self) {
        let type_of = |h: &Self| h.of.as_ref().map(|o| o.1.clone());
        self.gain = old.gain;
        self.from = match type_of(self) == type_of(old) {
            true => old.from,
            false => Some(old.gain),
        };
    }
}
/// Types that a project has a trim for: those in use, and others that were in
/// use when their trim was moved.
pub fn types(s: &Session) -> Vec<Type> {
    let m = &s.routing.master;
    let mut all = s.types().used();
    all.extend(m.trims.types().cloned());
    all.extend(m.curves.iter().filter_map(|c| match c.param.base() {
        Param::Trim(t) => Some(t.clone()),
        _ => None,
    }));
    all.sort_unstable();
    all.dedup();
    all
}
/// Whether a trim does anything at all.
pub fn moves(s: &Session, of: &Type) -> bool {
    let m = &s.routing.master;
    let own = |p: &Param| matches!(p.base(), Param::Trim(t) if t == of);
    m.trims.gain(of) != 1.
        || m.curves.iter().any(|c| own(&c.param))
        || m.modulation
            .list
            .iter()
            .flat_map(|m| &m.routes)
            .any(|r| own(&r.to))
}

/// What moved trims send to the engine.
pub(super) fn rests(s: &Session) -> Vec<(Type, f32)> {
    let trims = &s.routing.master.trims;
    let all = trims.list.iter();
    all.map(|t| (t.of.clone(), t.gain / MOST)).collect()
}

/// One of them while the graph runs.
struct Way {
    of: Type,
    line: Line,
    /// Gains of the last frames, by how many have come before them.
    past: Box<[f32]>,
    /// For how many frames the gain has been the same.
    same: usize,
    last: f32,
    /// What the members play, each at its own moment. The meter reads what all
    /// of them have added to.
    sum: Box<[Frame]>,
    /// In some bounces, where the gain is never lower than `LEAST`: what it
    /// would be in the song, for as many frames as `past` has.
    meant: Box<[f32]>,
}
/// All of them.
pub(super) struct Bank {
    rate: Rate,
    ways: Vec<Way>,
    lead: usize,
    /// Frames worked out, and those of them in the last block.
    made: usize,
    frames: usize,
    /// Where the meters have got to.
    heard: usize,
}
impl Bank {
    /// `lead` is how late the latest of the members is. The lines of trims with
    /// curves or modulators are taken out of `lines`.
    pub fn new(s: &Session, lead: usize, lines: &mut Vec<Line>) -> Self {
        let size = (lead + 2 * BLOCK).next_power_of_two();
        let ways = Parts::new(s).types.into_iter().map(|of| {
            let gain = s.routing.master.trims.gain(&of);
            let param = Param::Trim(of.clone());
            let line = match lines.iter().position(|l| l.param == param) {
                Some(at) => lines.remove(at),
                None => Line::fixed(param, gain / MOST, s.rate),
            };
            Way {
                of,
                line,
                past: vec![gain; size].into(),
                same: size,
                last: gain,
                sum: vec![[0.; 2]; size].into(),
                meant: Box::default(),
            }
        });
        Self {
            rate: s.rate,
            ways: ways.collect(),
            lead,
            made: 0,
            frames: 0,
            heard: 0,
        }
    }
    /// Never turn a type down so far that it could not be turned up again. Says
    /// where it is.
    pub fn hold_up(&mut self, of: &Type) -> Option<usize> {
        let at = self.ways.iter().position(|w| w.of == *of)?;
        let w = &mut self.ways[at];
        if w.meant.is_empty() {
            w.meant = w.past.clone();
            w.past.iter_mut().for_each(|x| *x = x.max(LEAST));
            w.last = w.last.max(LEAST);
        }
        Some(at)
    }
    /// The gains of such a type in the last block, and what they would be in the
    /// song.
    pub fn held(&self, of: usize) -> impl Iterator<Item = (f32, f32)> + '_ {
        let first = self.made.wrapping_sub(self.frames);
        let w = &self.ways[of];
        let at = move |i: usize| first.wrapping_add(i) & (w.past.len() - 1);
        (0..self.frames).map(move |i| (w.past[at(i)], w.meant[at(i)]))
    }
    pub fn tie(&mut self, m: &Engine) {
        self.ways.iter_mut().for_each(|w| m.tie(&mut w.line));
    }
    pub fn visit(&mut self, f: Visit) {
        self.ways.iter_mut().for_each(|w| f(&mut w.line));
    }
    /// The faders were moved by hand.
    pub fn rest(&mut self, to: &[(Type, f32)]) {
        for w in &mut self.ways {
            let to = to.iter().find(|t| t.0 == w.of).map_or(1. / MOST, |t| t.1);
            if w.line.rest() != to {
                w.line.move_rest(to);
            }
        }
    }
    /// Work out the next block.
    pub fn run(&mut self, spans: &[Stretch], frames: usize) {
        let (made, scene) = (self.made, Scene::Arrangement);
        for w in &mut self.ways {
            let mask = w.past.len() - 1;
            let still = w.line.still();
            let mut at_ = made;
            for &(start, count, _, shift) in spans {
                let mut gain = None;
                for at in start..start + count as u64 {
                    let next = match gain.filter(|_| still) {
                        Some(gain) => gain,
                        None => {
                            w.line.enter(at + shift, shift, &scene);
                            w.line.at(at) * MOST
                        }
                    };
                    gain = Some(next);
                    let next = match w.meant.get_mut(at_ & mask) {
                        Some(meant) => {
                            *meant = next;
                            next.max(LEAST)
                        }
                        None => next,
                    };
                    w.same = if next == w.last { w.same + 1 } else { 1 };
                    w.last = next;
                    w.past[at_ & mask] = next;
                    at_ = at_.wrapping_add(1);
                }
            }
        }
        self.frames = frames;
        self.made = made.wrapping_add(frames);
    }
    /// Turn down a member that is `late` frames behind the cursor, and say with
    /// which gain that has ended.
    fn apply(&self, of: usize, late: usize, from: Option<f32>, post: &mut [f32]) -> f32 {
        let Some(w) = self.ways.get(of) else {
            return 1.;
        };
        if from.is_none() && w.last == 1. && w.same >= late + self.frames {
            return 1.;
        }
        let first = self.made.wrapping_sub(self.frames + late);
        let mask = w.past.len() - 1;
        let frames = post.chunks_exact_mut(2).take(self.frames);
        let mut gain = w.last;
        for (i, f) in frames.enumerate() {
            gain = w.past[first.wrapping_add(i) & mask];
            if let Some(from) = from {
                let t = (i + 1) as f32 / self.frames as f32;
                gain = from + (gain - from) * t;
            }
            f[0] *= gain;
            f[1] *= gain;
        }
        gain
    }
    /// Add up what the members of each type have played in the last block, and
    /// tell the meters.
    pub fn hear(&mut self, router: Option<&Router>, out: &Meters) {
        let frames = self.frames;
        let start = self.made.wrapping_sub(frames);
        // The meters did not hear all of what came before.
        if std::mem::replace(&mut self.heard, self.made) != start {
            for w in &mut self.ways {
                w.sum.fill([0.; 2]);
            }
        }
        for i in 0..router.map_or(0, Router::len) {
            let Some((of, late, post)) = router.and_then(|r| r.member(i)) else {
                continue;
            };
            let Some(w) = self.ways.get_mut(of) else {
                continue;
            };
            let (first, mask) = (start.wrapping_sub(late), w.sum.len() - 1);
            for (k, f) in post.chunks_exact(2).take(frames).enumerate() {
                let to = &mut w.sum[first.wrapping_add(k) & mask];
                to[0] += f[0];
                to[1] += f[1];
            }
        }
        let first = start.wrapping_sub(self.lead);
        for (n, w) in self.ways.iter_mut().enumerate() {
            let (mut peak, mut squares) = (0f32, [0f32; 2]);
            let mask = w.sum.len() - 1;
            for k in 0..frames {
                let f = std::mem::take(&mut w.sum[first.wrapping_add(k) & mask]);
                peak = peak.max(f[0].abs()).max(f[1].abs());
                squares = [squares[0] + f[0] * f[0], squares[1] + f[1] * f[1]];
            }
            let square = squares[0].max(squares[1]) / frames.max(1) as f32;
            out.tell(n, peak, square, (frames, self.rate));
        }
        out.end(self.ways.len());
    }
}

/// Levels of the types in the order of `Types::used`, with the steady fall of
/// all meters.
pub struct Meters {
    peaks: [AtomicU32; METERS],
    squares: [AtomicU32; METERS],
}
impl Default for Meters {
    fn default() -> Self {
        Self {
            peaks: std::array::from_fn(|_| Default::default()),
            squares: std::array::from_fn(|_| Default::default()),
        }
    }
}
impl Meters {
    fn tell(&self, n: usize, peak: f32, square: f32, (frames, rate): (usize, Rate)) {
        let (Some(p), Some(s)) = (self.peaks.get(n), self.squares.get(n)) else {
            return;
        };
        let read = |c: &AtomicU32| f32::from_bits(c.load(Relaxed));
        let past = |time: f32| (-(frames as f32) / (rate.f32() * time)).xexp();
        let held = read(p) * past(0.25);
        let next = if held < 1e-5 { peak } else { peak.max(held) };
        p.store(next.to_bits(), Relaxed);
        let old = read(s);
        let next = square + (old - square) * past(super::levels::WINDOW);
        let next = if next < 1e-10 { 0. } else { next };
        s.store(next.to_bits(), Relaxed);
    }
    /// There are no more than `count` types.
    fn end(&self, count: usize) {
        for n in count..METERS {
            if self.peaks[n].load(Relaxed) == 0 {
                break;
            }
            self.peaks[n].store(0, Relaxed);
            self.squares[n].store(0, Relaxed);
        }
    }
    pub fn peak(&self, n: usize) -> f32 {
        let cell = self.peaks.get(n);
        cell.map_or(0., |c| f32::from_bits(c.load(Relaxed)))
    }
    /// Root mean square of the louder channel, as linear gain.
    pub fn rms(&self, n: usize) -> f32 {
        let cell = self.squares.get(n);
        cell.map_or(0., |c| f32::from_bits(c.load(Relaxed)).sqrt())
    }
}

#[cfg(test)]
#[path = "trim/tests.rs"]
mod tests;

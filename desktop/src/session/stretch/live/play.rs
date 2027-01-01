// SPDX-License-Identifier: GPL-3.0-or-later
//! Playing what is not written yet.
//!
//! A few machines follow what is heard. One makes the part that plays, one gets
//! the next part ready, and one is left for a clip that fades into another or
//! begins soon. The work of a part does not come evenly: near its end
//! everything waits for the end of its source, so what that needs is spread
//! over the time until then.
//!
//! Where the work for one block would be more than a block can have, as after a
//! jump into the middle of a long part, a plain sound of the same place stands
//! in (`rough.rs`) until the machine has come as far. That is counted and told.
//! From one to the other the step between two samples is taken out and given
//! back over five milliseconds. What is made as it should be is never touched.
use super::{
    super::steps::{Done, Machine, Out, Room},
    rough::Rough,
    *,
};

/// How much time there is for the sound. The engine says so before each block.
#[derive(Clone, Default)]
pub struct Haste(Arc<Pressed>);
#[derive(Default)]
struct Pressed {
    how: AtomicU8,
    /// Frames that something else stood in for under it.
    strained: AtomicU64,
}
impl Haste {
    /// Nobody waits: everything is made as it should be. It begins like that.
    const CALM: u8 = 0;
    const LIVE: u8 = 1;
    /// Hardly anything is left of what was made beforehand.
    const LATE: u8 = 2;
    #[cfg(test)]
    pub fn calm(&self) {
        self.0.how.store(Self::CALM, Relaxed);
    }
    pub fn live(&self, late: bool) {
        let how = if late { Self::LATE } else { Self::LIVE };
        self.0.how.store(how, Relaxed);
    }
    /// Like `strained`, without what other playbacks did.
    #[cfg(test)]
    pub fn strained(&self) -> u64 {
        self.0.strained.load(Relaxed)
    }
    fn strain(&self, frames: u64) {
        self.0.strained.fetch_add(frames, Relaxed);
        STRAINED.fetch_add(frames, Relaxed);
    }
    fn get(&self) -> u8 {
        self.0.how.load(Relaxed)
    }
}
static STRAINED: AtomicU64 = AtomicU64::new(0);
/// Frames for which something else had to stand in for stretched sound, since
/// the program began.
pub fn strained() -> u64 {
    STRAINED.load(Relaxed)
}

const SEATS: usize = 3;
/// Calls for which a machine that was heard stays where it is.
const STAY: u64 = 4;
/// Frames beyond which going on is no better than beginning again.
const FAR: u64 = 2 * CHUNK as u64;
/// Frames at the rate of files over which a step is given back.
const GLUE: usize = 240;
/// Frames of one call at most.
const CALL: usize = 2048;

/// One machine and the part that it is at.
struct Seat {
    machine: Machine,
    out: Out,
    what: Option<(usize, usize)>,
    /// Frame of the part that `out` begins with.
    at: u64,
    /// The frame that follows what was asked for last.
    next: u64,
    used: u64,
}
/// Whoever hears one place after the other.
#[derive(Clone, Copy, Default)]
struct Ear {
    at: u64,
    last: [f32; 2],
    sort: Sort,
    rest: [f32; 2],
    left: usize,
    used: u64,
}
/// Two ways to make a sound that do not go on from each other.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::session) enum Sort {
    /// As it should be.
    #[default]
    True,
    /// Another mode for one that cannot play live.
    Stand,
    Rough(usize, usize),
}
pub(in crate::session) struct Live {
    own: Vec<(Arc<Fresh>, Feed<'static>)>,
    seats: Vec<Seat>,
    rough: (Rough, Option<usize>),
    ears: [Ear; 4],
    haste: Haste,
    glue: usize,
    clock: u64,
}
impl Fresh {
    /// What a machine plays of it.
    fn tune(&self) -> &Score {
        self.stand.as_ref().unwrap_or(&self.score)
    }
    /// The part of that at a frame, and where that begins and ends.
    fn spot(&self, at: u64) -> (usize, u64, u64) {
        let Some(stand) = &self.stand else {
            let i = self.part(at);
            return (i, self.at[i], self.at[i + 1]);
        };
        // Its parts are pieces of ours.
        let own = self.part(at);
        let begin = self.score.parts[own].t.0;
        let t = begin + at - self.at[own];
        let i = stand.parts.partition_point(|p| p.t.0 <= t).max(1) - 1;
        let p = &stand.parts[i];
        let from = self.at[own] + p.t.0 - begin;
        (i, from, from + p.len())
    }
}
impl Live {
    /// For all of these that are not written yet.
    pub fn new(all: Vec<Arc<Fresh>>, haste: Haste) -> Result<Self> {
        let own = all
            .into_iter()
            .map(|f| Ok((f.clone(), f.feed()?)))
            .collect::<Result<Vec<_>>>()?;
        let room = Room::of(own.iter().map(|o| o.0.tune()));
        let seats = (0..SEATS).map(|_| Seat {
            machine: Machine::new(&room),
            out: Out::new(CALL.max(CHUNK)),
            what: None,
            at: 0,
            next: 0,
            used: 0,
        });
        let fold = own.iter().map(|o| o.0.score.recipe.rate.of(GLUE)).max();
        Ok(Self {
            seats: seats.collect(),
            own,
            rough: (Rough::new(), None),
            ears: Default::default(),
            haste,
            glue: fold.unwrap_or(GLUE),
            clock: STAY + 1,
        })
    }
    /// Frames from `at` of the place of `f` on, all of which lie in there.
    pub fn read(
        &mut self,
        f: &Arc<Fresh>,
        mut at: u64,
        mut out: &mut [f32],
        place: u64,
    ) -> Result<()> {
        let mut place = place;
        while !out.is_empty() {
            let n = (out.len() / 2).min(CALL) as u64;
            let ready = f.ready(at).min(n);
            let (n, sort) = if ready > 0 {
                f.read(at, &mut out[..ready as usize * 2])?;
                (ready, Sort::True)
            } else {
                let Some(o) = self.own.iter().position(|o| Arc::ptr_eq(&o.0, f)) else {
                    bail!("This sound was not expected");
                };
                let n = n.min(f.spot(at).2 - at);
                let sort = self.make(o, at, &mut out[..n as usize * 2])?;
                (n, sort)
            };
            let (part, rest) = out.split_at_mut(n as usize * 2);
            self.join(place, sort, part);
            (out, at, place) = (rest, at + n, place + n);
        }
        f.hear(at);
        self.go_on(f, at)
    }
    /// Let what follows at `place` go on from what was heard there before.
    pub fn join(&mut self, place: u64, sort: Sort, out: &mut [f32]) {
        let (frames, _) = out.as_chunks_mut::<2>();
        let Some(&last) = frames.last() else {
            return;
        };
        self.clock += 1;
        let old = self.ears.iter().position(|e| e.at == place && e.used > 0);
        let i = old.unwrap_or_else(|| {
            let all = self.ears.iter().enumerate();
            all.min_by_key(|(_, e)| e.used).map_or(0, |e| e.0)
        });
        let e = &mut self.ears[i];
        if old.is_none() {
            *e = Ear::default();
            e.sort = sort;
        } else if e.sort != sort {
            let first = frames[0];
            e.rest = [e.last[0] - first[0], e.last[1] - first[1]];
            e.left = self.glue;
            e.sort = sort;
        }
        e.last = last;
        if e.left > 0 {
            for y in frames.iter_mut() {
                let x = e.left as f32 / self.glue as f32;
                let w = x * x * (3. - 2. * x);
                *y = [y[0] + e.rest[0] * w, y[1] + e.rest[1] * w];
                e.left -= 1;
                e.last = *y;
                if e.left == 0 {
                    e.last = last;
                    break;
                }
            }
        }
        e.at = place + frames.len() as u64;
        e.used = self.clock;
    }
    /// What is heard at a place does not go on from what was there before.
    pub fn cut(&mut self, place: u64) {
        let here = self.ears.iter_mut().filter(|e| e.at == place);
        here.for_each(|e| *e = Ear::default());
    }
    /// The machine that is at a frame of a part, if there is one.
    fn find(&self, what: (usize, usize), t: u64) -> Option<usize> {
        let near = |s: &Seat| t == s.next || t >= s.at && t <= s.at + s.out.len() as u64 + FAR;
        let all = self.seats.iter();
        all.enumerate()
            .filter(|(_, s)| s.what == Some(what) && t >= s.at && near(s))
            .min_by_key(|(_, s)| t - s.at)
            .map(|s| s.0)
    }
    /// Send the machine that was needed least to a frame of a part.
    fn send(&mut self, what: (usize, usize), t: u64, kind: bool) -> Result<Option<usize>> {
        let all = self.seats.iter().enumerate();
        let Some((i, s)) = all.min_by_key(|(_, s)| s.used) else {
            return Ok(None);
        };
        if kind && s.what.is_some() && s.used + STAY > self.clock {
            return Ok(None);
        }
        let s = &mut self.seats[i];
        s.out.clear();
        s.what = Some(what);
        s.at = s.machine.begin(self.own[what.0].0.tune(), what.1, t)?;
        s.next = t;
        s.used = self.clock;
        Ok(Some(i))
    }
    /// Let a machine work on. Tells how many of `most` steps are left.
    fn work(&mut self, i: usize, until: u64, mut most: u64) -> Result<u64> {
        let s = &mut self.seats[i];
        let Some((o, _)) = s.what else {
            return Ok(most);
        };
        let (fresh, feed) = &mut self.own[o];
        while most > 0 && s.at + (s.out.len() as u64) < until {
            let done = s.machine.step(fresh.tune(), feed, &mut s.out)?;
            let gone = s.next.saturating_sub(s.at).min(s.out.len() as u64);
            s.out.take(gone as usize);
            s.at += gone;
            if done != Done::More {
                break;
            }
            most -= 1;
        }
        Ok(most)
    }
    /// Steps that one call may take.
    fn most(&self, n: u64) -> u64 {
        match self.haste.get() {
            Haste::CALM => u64::MAX,
            Haste::LIVE => 8 + n / 24,
            _ => 1 + n / 256,
        }
    }
    /// Make frames of one part.
    fn make(&mut self, o: usize, at: u64, out: &mut [f32]) -> Result<Sort> {
        self.clock += 1;
        let n = out.len() as u64 / 2;
        let (part, from, _) = self.own[o].0.spot(at);
        let t = at - from;
        let what = (o, part);
        let i = match self.find(what, t) {
            Some(i) => i,
            None => self.send(what, t, false)?.context("No machine")?,
        };
        let s = &mut self.seats[i];
        (s.next, s.used) = (t, self.clock);
        let gone = (t - s.at).min(s.out.len() as u64);
        s.out.take(gone as usize);
        s.at += gone;
        let most = self.most(n);
        self.work(i, t + n, most)?;
        let calm = self.haste.get() == Haste::CALM;
        let s = &mut self.seats[i];
        s.next = t + n;
        if s.at == t && s.out.len() as u64 >= n {
            out.copy_from_slice(&s.out.all()[..n as usize * 2]);
            s.out.take(n as usize);
            s.at += n;
            return Ok(match self.own[o].0.stand.is_some() {
                true => Sort::Stand,
                false => Sort::True,
            });
        }
        ensure!(!calm, "A part came out too short");
        let gone = (t + n - s.at).min(s.out.len() as u64);
        s.out.take(gone as usize);
        s.at += gone;
        self.haste.strain(n);
        if self.rough.1 != Some(o) {
            self.rough.0.clear();
            self.rough.1 = Some(o);
        }
        let (fresh, feed) = &mut self.own[o];
        self.rough.0.play((fresh.tune(), part), feed, t, out)?;
        Ok(Sort::Rough(o, part))
    }
    /// Work ahead of frame `at`, which comes next, as far as there is time.
    fn go_on(&mut self, f: &Arc<Fresh>, at: u64) -> Result<()> {
        if self.haste.get() != Haste::LIVE {
            return Ok(());
        }
        let Some(o) = self.own.iter().position(|o| Arc::ptr_eq(&o.0, f)) else {
            return Ok(());
        };
        let end = f.at[f.at.len() - 1];
        if at > 0 {
            let (part, from, to) = f.spot(at - 1);
            let n = 256;
            if at < to && f.ready(at) == 0 {
                if let Some(i) = self.find((o, part), at - from) {
                    let (t, s) = (at - from, &mut self.seats[i]);
                    let (owed, far) = match s.machine.hurdle() {
                        Some(h) => (s.machine.owed(h + n), h.saturating_sub(t)),
                        None => (s.machine.owed(t + n * 2), n),
                    };
                    let steps = (owed * n).div_ceil(far.max(n)).min(self.most(n));
                    self.work(i, u64::MAX, steps)?;
                }
            }
            // Short parts go by sooner than what follows them can be made.
            let (mut next, soon) = (to, self.own[o].0.score.recipe.rate.u64() / 2);
            for _ in 1..SEATS {
                if next >= end || next - at > soon && next > to {
                    break;
                }
                self.warm(o, next, next - at)?;
                next = self.own[o].0.spot(next).2;
            }
        }
        Ok(())
    }
    /// Get ready for frame `at`, which comes in so many frames.
    fn warm(&mut self, o: usize, at: u64, far: u64) -> Result<()> {
        let f = &self.own[o].0;
        if far > f.score.recipe.rate.u64() || f.ready(at) > 0 {
            return Ok(());
        }
        let (part, from, _) = f.spot(at);
        let (t, n) = (at - from, 256);
        let i = match self.find((o, part), t) {
            Some(i) => i,
            None => match self.send((o, part), t, true)? {
                Some(i) => i,
                None => return Ok(()),
            },
        };
        let s = &mut self.seats[i];
        s.used = self.clock;
        // Soon after its beginning it may need nearly all that it is made of.
        let (owed, far, until) = match s.machine.hurdle() {
            Some(h) => (s.machine.owed(h + n), far + h.saturating_sub(t), u64::MAX),
            None => (s.machine.owed(t + n * 2), far, t + n * 2),
        };
        let steps = (owed * n).div_ceil(far.max(n)).min(self.most(n));
        self.work(i, until, steps)?;
        Ok(())
    }
    /// Have a machine at frame `at` of the place of `f`, for whoever goes on from
    /// about there, and one for a part that begins within `beyond` frames.
    pub fn prepare(&mut self, f: &Arc<Fresh>, at: u64, beyond: u64) -> Result<()> {
        if f.ready(at) > 0 {
            return Ok(());
        }
        f.hear(at);
        let Some(o) = self.own.iter().position(|o| Arc::ptr_eq(&o.0, f)) else {
            return Ok(());
        };
        self.clock += 1;
        let (part, from, to) = f.spot(at);
        let (t, what) = (at - from, (o, part));
        let i = match self.find(what, t) {
            Some(i) => i,
            None => self.send(what, t, false)?.context("No machine")?,
        };
        let s = &mut self.seats[i];
        s.used = self.clock;
        // What needs all at once soon is better had now.
        let soon = t + self.own[o].0.score.recipe.rate.u64() / 4;
        let until = match s.machine.hurdle() {
            Some(h) if h < soon => h + 1,
            _ => t,
        };
        self.work(i, until.max(t + CALL as u64), u64::MAX)?;
        match to < at + beyond && to < f.at[f.at.len() - 1] {
            true => self.prepare(f, to, 0),
            false => Ok(()),
        }
    }
    /// Frame `at` of the place of `f` is heard in so many frames.
    pub fn expect(&mut self, f: &Arc<Fresh>, at: u64, far: u64) -> Result<()> {
        if f.ready(at) > 0 {
            return Ok(());
        }
        f.hear(at);
        match self.own.iter().position(|o| Arc::ptr_eq(&o.0, f)) {
            Some(o) if self.haste.get() == Haste::LIVE => self.warm(o, at, far),
            _ => Ok(()),
        }
    }
}

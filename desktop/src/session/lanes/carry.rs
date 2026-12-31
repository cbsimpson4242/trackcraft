// SPDX-License-Identifier: GPL-3.0-or-later
//! Automation that goes along with clips. Nothing here knows what a clip is:
//! `carry_curves` is told which stretches of time went where, and moves what
//! the curves of those tracks, and of the buses of folders, do there.
use super::*;
use crate::audio::automation::{Point, Shape};
use autoclips::travel::Lot;
use std::{borrow::Cow, collections::HashMap};

/// A stretch of the time of a track, or of a folder's bus, that went, or was
/// copied, somewhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Went {
    pub owner: Owner,
    pub from: u64,
    pub to: u64,
    /// Whose it is and the frame where it begins now. None if it is gone.
    pub now: Option<(Owner, u64)>,
    /// It is still where it was as well.
    pub copy: bool,
}
/// Curves over a stretch, for a track that may be in another project.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bundle {
    pub len: u64,
    pub curves: Vec<(Param, Vec<Point>)>,
    /// What each of them is called.
    names: Vec<String>,
    /// The tempo it is from and its first frame there, if it is above notes.
    /// These keep their beats at another tempo, where audio keeps its frames.
    beats: Option<(Arc<[Section]>, u64)>,
    /// Automation clips there.
    lots: Vec<Lot>,
    /// Those that follow clips by a rule of their own.
    own: Vec<Param>,
}
/// Where so many frames behind `from` are behind `at`, on the same beats.
fn on_beats(own: &[Section], from: u64, map: &[Section], at: u64) -> impl Fn(u64) -> u64 {
    let (own, map): (Vec<_>, Vec<_>) = (own.into(), map.into());
    let one = |map: &[Section]| {
        let same = map.iter().all(|s| s.steady() && s.bpm == map[0].bpm);
        same.then_some(map[0].bpm)
    };
    let still = own == map && from == at || one(&own).is_some_and(|b| one(&map) == Some(b));
    let by = tempo::snapped(&map, at as i64) - tempo::snapped(&own, from as i64);
    move |x| match still {
        true => x,
        false => {
            let beat = tempo::snapped(&own, (from + x) as i64) + by;
            tempo::frame(&map, beat).saturating_sub(at)
        }
    }
}
impl Bundle {
    /// As it is from a frame of another tempo on, or of the same.
    pub(super) fn laid(&self, map: &[Section], at: u64) -> Cow<'_, Self> {
        let Some((own, from)) = &self.beats else {
            return Cow::Borrowed(self);
        };
        let place = on_beats(own, *from, map, at);
        let len = place(self.len + 1).max(1) - 1;
        let blocks = |f: &dyn Fn(u64) -> bool| {
            let mut all = self.lots.iter().flat_map(|l| &l.blocks);
            all.all(|b| f(b.at) && f(b.end()))
        };
        let same = len == self.len && blocks(&|at| place(at) == at);
        if same && self.curves.iter().flat_map(|c| &c.1).all(|p| place(p.at) == p.at) {
            return Cow::Borrowed(self);
        }
        let mut out = self.clone();
        out.len = len;
        for (_, points) in &mut out.curves {
            points.iter_mut().for_each(|p| p.at = place(p.at).min(len));
            auto::keep_last(points);
        }
        out.lots
            .iter_mut()
            .for_each(|l| l.carry(&|at| place(at).min(len + 1)));
        // It is there now, and stays if it is laid there again.
        out.beats = Some((map.into(), at));
        Cow::Owned(out)
    }
    /// Its first so many frames.
    pub(super) fn first(&self, frames: u64) -> Self {
        let mut out = self.clone();
        let last = frames.max(1) - 1;
        if last < out.len {
            out.len = last;
            for c in &mut out.curves {
                c.1 = auto::within(&c.1, (0, last));
            }
            out.lots.iter_mut().for_each(|l| l.first(last + 1));
        }
        out
    }
    /// Some of it follows clips wherever they go.
    pub(in crate::session) fn insists(&self) -> bool {
        let mine = |p: &Param| self.own.contains(p);
        self.curves.iter().any(|c| mine(&c.0)) || self.lots.iter().any(|l| mine(&l.param))
    }
    pub(super) fn name(&self, param: &Param) -> Option<&str> {
        let at = self.curves.iter().position(|c| c.0 == *param)?;
        self.names.get(at).map(String::as_str)
    }
}

fn moves(points: &[Point]) -> bool {
    points.iter().any(|p| !p.level(&points[0]))
}
/// A curve that has nothing of its own between two frames any more: it stays
/// where it was before them.
pub fn rest(points: &[Point], (from, to): (u64, u64)) -> Vec<Point> {
    let before = from.saturating_sub(1);
    let there = auto::dice::here(points, if from > 0 { before } else { to });
    let there = there.unwrap_or(Point::new(0, 0., Shape::Hold));
    let end = |at, shape| Point { at, shape, ..there };
    let inner = vec![end(from, Shape::Hold), end(to, Shape::Linear)];
    let mut out = draw::lay(points, (from, to), inner);
    // Two points that say the same need only one to say it.
    let mut i = 1;
    while i + 1 < out.len() {
        let (a, b, c) = (out[i - 1], out[i], out[i + 1]);
        let ours = (from.saturating_sub(1)..=to + 1).contains(&b.at);
        let held = a.shape == Shape::Hold && b.shape == Shape::Hold;
        if ours && a.level(&b) && (held || b.level(&c)) {
            out.remove(i);
        } else {
            i += 1;
        }
    }
    out
}

/// A track or bus and two frames.
type Stretch = (Owner, u64, u64);

impl Session {
    /// Every curve of a track that goes along with clips, over a stretch of its
    /// time.
    pub fn bundle(&self, owner: Owner, (from, to): (u64, u64)) -> Bundle {
        // Its last frame, as the one after belongs to what follows.
        let to = to.max(from + 1) - 1;
        let along = self.with_clips(owner);
        let curves = along.iter().cloned().filter_map(|p| {
            let points = auto::points(self, owner, &p)?;
            // One value all the way is the same everywhere.
            moves(&points).then(|| (p, stretch::lift(&points, (from, to))))
        });
        let curves: Vec<_> = curves.collect();
        let name = |p: &Param| auto::info(self, owner, p).map(|i| i.label());
        let beats = self.keeps_beats(owner).then(|| (self.sections().into(), from));
        Bundle {
            beats,
            len: to - from,
            lots: {
                let mut lots = self.lots(owner, (from, to + 1));
                lots.retain(|l| self.with_clip(owner, &l.param));
                lots
            },
            own: {
                let rules = self.shelf(owner).rules.iter();
                let own = rules.filter(|r| r.1 == rules::Rule::Follows);
                own.map(|r| r.0.clone()).collect()
            },
            names: curves.iter().map(|c| name(&c.0).unwrap_or_default()).collect(),
            curves,
        }
    }
    /// Whether clips of a track stay on their beats where the tempo is another.
    /// A folder does if any of its tracks does.
    fn keeps_beats(&self, owner: Owner) -> bool {
        let notes = |t: &Track| t.lane.sequence.is_some() || !t.lane.notes.is_empty();
        match owner {
            Owner::Track(i) => self.tracks.get(i).is_some_and(notes),
            Owner::Bus(id) => {
                let own = self.folders.iter().filter(|f| id != 0 && f.bus == id);
                let mut all = own.flat_map(|f| self.folder_tracks(f.id));
                all.any(|i| notes(&self.tracks[i]))
            }
            Owner::Clip(..) | Owner::Slot(..) => false,
        }
    }
    /// The end of what so many frames from `at` on have room for, of a stretch
    /// that comes from somewhere else on the same timeline.
    pub(super) fn room_for(&self, (owner, from, to): Stretch, at: u64, len: u64) -> u64 {
        if !self.keeps_beats(owner) {
            return to.min(from + len);
        }
        let map = self.sections();
        let end = from + on_beats(&map, at, &map, from)(len);
        // Rounding is no reason to leave the last frame behind.
        match end + 1 >= to {
            true => to,
            false => end,
        }
    }
    /// Lay curves over those of a track or bus from a frame on. Returns how many
    /// belong to settings that it does not have.
    pub fn unpack(&mut self, owner: Owner, at: u64, what: &Bundle) -> Result<usize> {
        let lost = self.unpack_all(owner, &[(at, what)])?;
        Ok(lost.len())
    }
    /// The same for many, of which the later ones win. Returns the settings that
    /// it does not have.
    pub(super) fn unpack_all(
        &mut self,
        owner: Owner,
        all: &[(u64, &Bundle)],
    ) -> Result<Vec<Param>> {
        let map = self.sections();
        let all: Vec<_> = all.iter().map(|(at, what)| (*at, what.laid(&map, *at))).collect();
        let mut params: Vec<&Param> = vec![];
        let curves = all.iter().flat_map(|a| a.1.curves.iter().map(|c| &c.0));
        let lots = all.iter().flat_map(|a| a.1.lots.iter().map(|l| &l.param));
        for param in curves.chain(lots) {
            if !params.contains(&param) {
                params.push(param);
            }
        }
        let mut lost = vec![];
        for param in params {
            let known = auto::info(self, owner, param).is_some();
            let own = all.iter().any(|a| a.1.own.contains(param));
            let taken = self.welcomes(owner, param, own);
            if !known || auto::fixed(self, owner, param).is_some() || !taken {
                match self.shelf(owner).rule(param) {
                    Some(rules::Rule::Locked) if known => self.kept_locked(owner, param),
                    // From a project that wants it into one that does not.
                    None if known && !taken => {}
                    _ => lost.push(param.clone()),
                }
                continue;
            }
            if own && self.shelf(owner).rule(param).is_none() {
                let new = auto::points(self, owner, param).is_none_or(|p| p.is_empty());
                let rule = Some(rules::Rule::Follows).filter(|_| new);
                self.with_shelf(owner, |f| f.set_rule(param, rule));
            }
            let blocks = |b: &Bundle| b.lots.iter().any(|l| l.param == *param);
            if self.held(owner, param).is_some() || all.iter().any(|a| blocks(&a.1)) {
                for (at, what) in &all {
                    let points = what.curves.iter().find(|c| c.0 == *param);
                    let bare = points.map(|c| Lot::bare(param, &c.1));
                    let lot = what.lots.iter().find(|l| l.param == *param);
                    if let Some(lot) = lot.or(bare.as_ref()) {
                        self.lay_lot(owner, lot, (*at, what.len + 1))?;
                    }
                }
                continue;
            }
            let ways = all.iter().filter_map(|(at, what)| {
                let own = what.curves.iter().find(|c| c.0 == *param)?;
                Some((*at, what.len, &own.1[..]))
            });
            let ways: Vec<_> = ways.collect();
            let mut old = auto::points(self, owner, param).unwrap_or_default();
            if let Some(first) = ways.iter().map(|w| w.0).min().filter(|_| old.is_empty()) {
                // Outside of the stretch it goes on standing where its knob is.
                let own = auto::read(self, owner, param).unwrap_or(0.5);
                old.push(Point::new(first.saturating_sub(1), own, Shape::Linear));
            }
            let points = stretch::put_all(old, &ways);
            auto::store(self, owner, param, points)?;
        }
        Ok(lost)
    }
    /// Take what the curves of tracks do in some stretches of time to other
    /// ones. All of them are read before any is written. A curve for a setting
    /// that the other track does not have stays where it is. Returns how many
    /// of those there were. `strands.left` has their names.
    pub fn carry_curves(&mut self, all: &[Went]) -> Result<usize> {
        // Neighbours that go the same way go as one, without a seam.
        let mut whole: Vec<Went> = vec![];
        let mut sorted = all.to_vec();
        sorted.retain(|w| w.from < w.to && w.now != Some((w.owner, w.from)));
        sorted.sort_by_key(|w| (w.owner, w.from, w.to));
        for w in sorted {
            let goes_on = |a: &Went| {
                let along = match (a.now, w.now) {
                    (Some(x), Some(y)) => x.0 == y.0 && x.1 + (w.from - a.from) == y.1,
                    (None, None) => true,
                    _ => false,
                };
                a.owner == w.owner && a.copy == w.copy && w.from <= a.to && along
            };
            match whole.last_mut().filter(|a| goes_on(a)) {
                Some(a) => a.to = a.to.max(w.to),
                None => whole.push(w),
            }
        }
        // Many copies of one stretch are read once.
        let mut known: HashMap<Stretch, usize> = HashMap::new();
        let mut lifted: Vec<Bundle> = vec![];
        let from: Vec<usize> = whole
            .iter()
            .map(|w| {
                let next = lifted.len();
                *known.entry((w.owner, w.from, w.to)).or_insert_with(|| {
                    lifted.push(self.bundle(w.owner, (w.from, w.to)));
                    next
                })
            })
            .collect();
        for w in &whole {
            self.kept_over(w.owner, (w.from, w.to - 1));
        }
        for (w, &k) in whole.iter().zip(&from).filter(|(w, _)| !w.copy) {
            let owner = w.owner;
            let lots = lifted[k].lots.iter().map(|l| &l.param);
            let mut params: Vec<&Param> = lifted[k].curves.iter().map(|c| &c.0).collect();
            params.extend(lots.filter(|p| lifted[k].curves.iter().all(|c| c.0 != **p)));
            for param in params {
                let own = lifted[k].own.contains(param);
                let fits = |(to, _): (Owner, u64)| {
                    let there = || auto::info(self, to, param).is_some();
                    to == owner || there() && self.welcomes(to, param, own)
                };
                if !w.now.is_none_or(fits) {
                    continue;
                }
                if self.held(owner, param).is_some() {
                    self.lift_lot(owner, param, (w.from, w.to))?;
                    continue;
                }
                let old = auto::points(self, owner, param).unwrap_or_default();
                auto::store(self, owner, param, rest(&old, (w.from, w.to - 1)))?;
            }
        }
        // By whom they go to. The order is that of time, so that nearly all
        // of them are laid behind the one before.
        let mut lands: Vec<(Owner, u64, Owner, usize)> = vec![];
        for (w, &k) in whole.iter().zip(&from) {
            lands.extend(w.now.map(|(to, at)| (to, at, w.owner, k)));
        }
        lands.sort_by_key(|l| (l.0, l.1));
        let mut left: Vec<(Owner, Param)> = vec![];
        let mut names = vec![];
        for all in lands.chunk_by(|a, b| a.0 == b.0) {
            let ways: Vec<_> = all.iter().map(|l| (l.1, &lifted[l.3])).collect();
            for param in self.unpack_all(all[0].0, &ways)? {
                let has = |l: &&(Owner, u64, Owner, usize)| {
                    lifted[l.3].curves.iter().any(|c| c.0 == param)
                };
                for l in all.iter().filter(has) {
                    let one = (l.2, param.clone());
                    if !left.contains(&one) {
                        let info = auto::info(self, l.2, &param);
                        names.extend(info.map(|i| i.label()));
                        left.push(one);
                    }
                }
            }
        }
        self.left_behind(names);
        Ok(left.len())
    }
    /// A point in every curve of a track or bus where its clips are cut.
    pub fn cut_curves(&mut self, owner: Owner, at: u64) -> Result<()> {
        for p in self.with_clips(owner) {
            let mut points = auto::points(self, owner, &p).unwrap_or_default();
            if moves(&points) && self.held(owner, &p).is_none() {
                auto::cut(&mut points, at);
                auto::store(self, owner, &p, points)?;
            }
        }
        Ok(())
    }
}

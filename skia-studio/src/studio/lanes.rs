// SPDX-License-Identifier: GPL-3.0-or-later
//! Automation in the arrangement: lanes below tracks, folders with a bus and
//! the ruler, or one curve over the clips. Which lanes there are and what is
//! listened to is in `session/lanes.rs`, and what tools do to a curve in the
//! files beside it. Here is what is on show, which lane has the keys, and the
//! states of every track. `edit` holds what keys do, `pointer` the pointer.
use super::{
    arrange::Part as Spot,
    tools::{Editor, Tool as Hand},
    *,
};
use crate::audio::automation::{self as auto, Curve, Owner, Param, Point, Scale};
use session::{
    folders::{Line, Row},
    lanes::{
        draw::Wave,
        stretch::{Anchor, Edit},
        Shelf, HEIGHTS, HIGHEST, LOWEST,
    },
};
use std::{borrow::Cow, time::Duration};

#[path = "autoclips.rs"]
pub mod blocks;
#[path = "lanes/chooser.rs"]
mod chooser;
#[cfg(test)]
#[path = "lanes/clips_tests.rs"]
mod clips_tests;
#[cfg(test)]
#[path = "lanes/draw_tests.rs"]
mod draw_tests;
#[path = "lanes/dice.rs"]
pub mod dice;
#[path = "lanes/edit.rs"]
mod edit;
#[path = "lanes/fingers.rs"]
pub mod fingers;
#[path = "lanes/frame.rs"]
pub mod frame;
#[path = "lanes/kinds.rs"]
mod kinds;
#[path = "lanes/pointer.rs"]
mod pointer;
#[path = "lanes/points.rs"]
mod points;
#[path = "lanes/rules.rs"]
mod rules;
#[cfg(test)]
#[path = "lanes/tests.rs"]
mod tests;
#[path = "lanes/typed.rs"]
mod typed;
pub use edit::{hollow, period_name, Key};
pub(super) use edit::NO_LANE;
pub use frame::Pull;
pub use pointer::{How, Zone};
pub use typed::Ask;

/// Height of the bar above the lanes of a track, and of a folded lane.
pub const BAR: f32 = 22.;
pub const SHUT: f32 = 18.;
/// Usual height of the curve of tempo.
pub const TEMPO: f32 = pace::LANE - pace::STRIP;
/// Room above and below a curve in its lane.
pub const ROOM: f32 = 5.;

/// What the tool in hand does in a lane. There is one choice for clips and lanes,
/// see `studio/tools.rs`. The pencil has three ways of drawing here, and the lanes
/// remember which one was used last.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tool {
    #[default]
    Point,
    Range,
    Pencil,
    Line,
    Shape,
    Knife,
    Erase,
}
impl Tool {
    pub const ALL: [Self; 7] = [
        Self::Point,
        Self::Range,
        Self::Pencil,
        Self::Line,
        Self::Shape,
        Self::Knife,
        Self::Erase,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Point => "Points",
            Self::Range => "Range",
            Self::Pencil => "Pencil",
            Self::Line => "Line",
            Self::Shape => "Shapes",
            Self::Knife => "Knife",
            Self::Erase => "Eraser",
        }
    }
    /// The tool of all editors that it belongs to.
    pub fn hand(self) -> Hand {
        match self {
            Self::Point => Hand::Pointer,
            Self::Range => Hand::Time,
            Self::Pencil | Self::Line | Self::Shape => Hand::Pencil,
            Self::Knife => Hand::Knife,
            Self::Erase => Hand::Eraser,
        }
    }
    pub fn about(self) -> &'static str {
        match self {
            Self::Point => "Click adds a point, drag moves it, Shift+drag frames points, Alt+drag bends the line, Alt+click changes its shape",
            Self::Range => "Drag marks time over lanes, and over tracks if you end on one. In marked time drag up or down to shift, an edge to stretch, the top to scale, its corners to tilt",
            Self::Pencil => "Draw freely. Few points are kept. By keys, Up and Down set the pen and Right draws",
            Self::Line => "Drag a straight line. Enter draws one through the marked time",
            Self::Shape => "Drag over time to repeat a shape on the grid. Enter fills the marked time",
            Self::Knife => "Click adds a point where the line is, over all lanes you drag across. Alt cuts at every grid line",
            Self::Erase => "Drag over points to take them away. With Alt what is around them stays as it is. Enter clears the marked time",
        }
    }
}

/// Settings of the tools, and what is done to marked time, on the bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Do {
    Wave,
    Period,
    Depth,
    Seed,
    Close,
    Anchor,
    Way,
    Reverse,
    Mirror,
    Thin,
    Again,
    /// Random ranges of the selected points, and new dice for them.
    Range,
    Dice,
    Follow,
    Rule,
    /// Something about automation clips.
    Block(blocks::Deed),
}

/// What can be pointed at. Lanes are named by their place in `seen`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The switch beside the name of a track: opens or puts away its lanes.
    Open(Owner),
    /// The bar above lanes, and its switches.
    Bar(Owner),
    Add(Owner),
    Reads(Owner),
    Mode(Owner),
    Back(Owner),
    Tool(Tool),
    Do(Do),
    Name(u16),
    Fold(u16),
    Shut(u16),
    Power(u16),
    Device(u16),
    /// The lane of the next kind of curve.
    Kind(u16),
    /// Controls write into this curve.
    Into(u16),
    /// The lane is about automation clips, or about points.
    Blocks(u16),
    /// What the lane does when clips or time are moved.
    Rule(u16),
    Edge(u16),
    Graph(u16),
    /// The list of settings.
    Pick(u16),
    Turn(i16),
    Used,
    Last,
    Every,
    List,
}
#[cfg(test)]
fn action(p: Part) -> Action {
    Action::Arrange(Spot::Strand(p))
}

/// A curve in one of the places where it can be shown.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub owner: Owner,
    pub param: Param,
    /// Over the clips, not in a lane of its own.
    pub cover: bool,
    /// Below a strip of the mixer, see `studio/strips/row.rs`.
    pub cell: bool,
}
impl Place {
    pub fn new(owner: Owner, param: Param) -> Self {
        Self {
            owner,
            param,
            cover: false,
            cell: false,
        }
    }
    pub(in crate::studio) fn is(&self, owner: Owner, param: &Param) -> bool {
        self.owner == owner && self.param == *param
    }
}
/// A lane that has room now.
#[derive(Clone, Debug, PartialEq)]
pub struct Seen {
    pub place: Place,
    /// The row it belongs to, or the part below the ruler.
    pub row: Option<usize>,
    /// Below the top of that.
    pub top: f32,
    pub h: f32,
    pub folded: bool,
}
/// The bar above the lanes of an owner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bar {
    pub owner: Owner,
    pub row: Option<usize>,
    pub top: f32,
}
/// Points of a curve that are selected.
#[derive(Clone, Debug, PartialEq)]
pub struct Chosen {
    pub owner: Owner,
    pub param: Param,
    pub times: Vec<u64>,
}
/// Part of a curve that was copied.
#[derive(Clone, Debug, PartialEq)]
struct Piece {
    len: u64,
    points: Vec<Point>,
}

pub struct Lanes {
    /// The lanes have the keys, and which of them.
    pub focus: bool,
    pub at: Option<Place>,
    pub seen: Vec<Seen>,
    pub bars: Vec<Bar>,
    /// Height of everything below the ruler that does not scroll with the
    /// rows, of what is in it, and how far that is scrolled.
    pub head: f32,
    pub all: f32,
    pub slid: f32,
    /// How far the first row is scrolled out of view.
    inner: (usize, f32),
    pub chosen: Vec<Chosen>,
    /// Marked time, and the curves it is about.
    pub mark: Option<(u64, u64)>,
    pub marked: Vec<(Owner, Param)>,
    /// How the pencil draws here.
    pub draws: Tool,
    /// Automation clips that are selected, and what is copied of them.
    pub blocks: blocks::Blocks,
    pub wave: Wave,
    /// In quarter notes.
    pub period: f64,
    pub depth: f32,
    pub seed: u32,
    pub anchor: Anchor,
    /// How far a thinned curve may be from what was drawn.
    pub close: f32,
    /// Where the pencil is while it is moved by keys.
    pub pen: Option<(u64, f32)>,
    /// Frame and value under the pointer, with its lane.
    pub over: Option<(usize, u64, f32)>,
    /// The part of marked time under it.
    pub zone: Option<Zone>,
    /// The handle of selected points under it, with its lane.
    pub pull: Option<(usize, Pull)>,
    copied: Vec<Piece>,
    pub(super) held: Option<pointer::Held>,
    pub finder: Option<chooser::Finder>,
    /// Write modes of tracks and buses. They are not saved, so that no project
    /// opens ready to write over itself.
    pub modes: Vec<(Owner, usize)>,
    /// Relative curves that controls write into, in place of the setting's own
    /// curve. Not saved either.
    pub(super) into: Vec<(Owner, Param)>,
    /// The setting that was moved by hand last.
    pub touched: Option<(Owner, Param)>,
    /// The point that the last click added. A double-click on it is no wish to
    /// type.
    fresh: Option<u64>,
    /// When the view last moved below something that is held.
    scrolled: Option<Instant>,
    /// The last step by key, which a repeated one goes on with.
    pub(super) step: Option<(u64, Key, Instant)>,
    /// Curves that playback was told to leave out.
    quiet: Vec<(Owner, Param)>,
    /// Curves that could not go along with clips in the last edit.
    left: Vec<String>,
    /// Those that are locked and stayed for that.
    pub(super) kept: Vec<String>,
    /// A typed value that only the plug-in of its lane understands.
    asked: Option<typed::Asked>,
}
impl Default for Lanes {
    fn default() -> Self {
        Self {
            focus: false,
            at: None,
            seen: vec![],
            bars: vec![],
            head: 0.,
            all: 0.,
            slid: 0.,
            inner: (0, 0.),
            chosen: vec![],
            mark: None,
            marked: vec![],
            draws: Tool::Pencil,
            blocks: Default::default(),
            wave: Wave::Sine,
            period: 1.,
            depth: 1.,
            seed: 1,
            anchor: Anchor::default(),
            close: 0.01,
            pen: None,
            over: None,
            zone: None,
            pull: None,
            copied: vec![],
            held: None,
            finder: None,
            modes: vec![],
            into: vec![],
            touched: None,
            fresh: None,
            scrolled: None,
            step: None,
            quiet: vec![],
            left: vec![],
            kept: vec![],
            asked: None,
        }
    }
}
/// What one window shows of the lanes. Curves, selection and tools are the same
/// in all of them.
#[derive(Default)]
pub struct Sight {
    focus: bool,
    at: Option<Place>,
    seen: Vec<Seen>,
    bars: Vec<Bar>,
    head: f32,
    all: f32,
    slid: f32,
    inner: (usize, f32),
    over: Option<(usize, u64, f32)>,
    zone: Option<Zone>,
    finder: Option<chooser::Finder>,
}
impl Lanes {
    /// Another window has the seat.
    pub(super) fn trade(&mut self, o: &mut Sight) {
        use std::mem::swap;
        swap(&mut self.focus, &mut o.focus);
        swap(&mut self.at, &mut o.at);
        swap(&mut self.seen, &mut o.seen);
        swap(&mut self.bars, &mut o.bars);
        swap(&mut self.head, &mut o.head);
        swap(&mut self.all, &mut o.all);
        swap(&mut self.slid, &mut o.slid);
        swap(&mut self.inner, &mut o.inner);
        swap(&mut self.over, &mut o.over);
        swap(&mut self.zone, &mut o.zone);
        swap(&mut self.finder, &mut o.finder);
    }
}
/// The track or bus of a row.
pub fn owner_of(s: &Session, row: Row) -> Option<Owner> {
    match row {
        Row::Track(i) => Some(Owner::Track(i)),
        Row::Folder(k) => {
            let id = s.folders.get(k)?.bus;
            s.routing.index(id).map(|_| Owner::Bus(id))
        }
    }
}
fn high(r: &session::lanes::Row) -> f32 {
    match r.folded {
        true => SHUT,
        // A finger finds something in every open lane.
        false => f32::from(r.height).max(crate::touch::room::or(0., 35.)),
    }
}
/// Where a curve over the clips begins: below their titles, by which these are
/// held. Clips so low that they are all title leave everything to the curve.
pub fn cover_top(own: f32) -> f32 {
    match crate::workspace::title_of(own - 5.) {
        Some(title) => (3. + title).ceil(),
        None => 2.,
    }
}
impl Lanes {
    /// Draw in another project as in this one.
    pub(super) fn take_over(&mut self, from: &Self) {
        (self.draws, self.wave, self.period) = (from.draws, from.wave, from.period);
        (self.depth, self.anchor, self.seed) = (from.depth, from.anchor, from.seed);
        self.close = from.close;
    }
    /// How far the first row in view is scrolled out of it.
    pub fn inside(&self, first: usize) -> f32 {
        match self.inner.0 == first {
            true => self.inner.1,
            false => 0.,
        }
    }
    /// The first row is in view from its top on.
    pub fn whole_row(&mut self) {
        self.inner = (0, 0.);
    }
    pub fn times(&self, owner: Owner, param: &Param) -> &[u64] {
        let mine = |c: &&Chosen| c.owner == owner && c.param == *param;
        self.chosen.iter().find(mine).map_or(&[], |c| &c.times)
    }
    fn put(&mut self, owner: Owner, param: &Param, mut times: Vec<u64>) {
        times.sort_unstable();
        times.dedup();
        self.chosen
            .retain(|c| c.owner != owner || c.param != *param);
        if !times.is_empty() {
            self.chosen.push(Chosen {
                owner,
                param: param.clone(),
                times,
            });
        }
    }
    pub fn marks(&self, owner: Owner, param: &Param) -> bool {
        let mine = |m: &(Owner, Param)| m.0 == owner && m.1 == *param;
        self.mark.is_some() && self.marked.iter().any(mine)
    }
    /// The lane that has the keys, among those with room.
    pub fn here(&self) -> Option<usize> {
        let at = self.at.as_ref()?;
        self.seen.iter().position(|s| s.place == *at)
    }
    /// The lane a step from the one at a place, among those of the arrangement or
    /// among those of the mixer.
    fn beside(&self, from: usize, d: i32) -> Option<&Seen> {
        let to = usize::try_from(from as i64 + i64::from(d)).ok()?;
        let cell = self.seen.get(from)?.place.cell;
        self.seen.get(to).filter(|s| s.place.cell == cell)
    }
    pub(in crate::studio) fn drop_marks(&mut self) {
        self.chosen.clear();
        self.mark = None;
        self.marked.clear();
        self.pen = None;
        self.blocks.picked.clear();
    }
    /// Lay the lanes of one owner out from a height on. Returns where they end.
    fn stack(&mut self, shelf: &Shelf, owner: Owner, row: Option<usize>, from: f32) -> f32 {
        let own = |r: &&session::lanes::Row| r.param != Param::Tempo;
        let some = shelf.shown().iter().any(|r| own(&r));
        if !some && (shelf.cover.is_none() || row.is_none()) {
            return from;
        }
        self.bars.push(Bar {
            owner,
            row,
            top: from,
        });
        let mut at = from + BAR;
        for r in shelf.shown().iter().filter(own) {
            self.seen.push(Seen {
                place: Place::new(owner, r.param.clone()),
                row,
                top: at,
                h: high(r),
                folded: r.folded,
            });
            at += high(r);
        }
        at
    }
    /// Find room for every lane.
    /// `tempo` is the height of its lane, or none.
    /// `own` is the height of each row for itself, and `tall` that with all that
    /// is below it already.
    pub fn arrange(
        &mut self,
        s: &Session,
        rows: &[Line],
        tempo: f32,
        own: &[f32],
        tall: &[f32],
    ) -> Vec<f32> {
        self.seen.clear();
        self.bars.clear();
        if tempo > 0. {
            self.seen.push(Seen {
                place: Place::new(Owner::PROJECT, Param::Tempo),
                row: None,
                top: pace::STRIP,
                h: tempo - pace::STRIP,
                folded: tempo < pace::STRIP + 8.,
            });
        }
        // Lanes of the project and of buses without a row of their own.
        let of = |l: &Line| owner_of(s, l.row);
        let listed = |o: Owner| rows.iter().any(|l| of(l) == Some(o));
        let mut at = 0.;
        for (id, shelf) in &s.strands.buses {
            let owner = Owner::Bus(*id);
            if !listed(owner) {
                at = self.stack(shelf, owner, None, at);
            }
        }
        self.all = at;
        let mut out = tall.to_vec();
        for (r, l) in rows.iter().enumerate() {
            let Some(owner) = of(l) else { continue };
            let shelf = s.shelf(owner);
            if let Some(param) = &shelf.cover {
                self.seen.push(Seen {
                    place: Place {
                        owner,
                        param: param.clone(),
                        cover: true,
                        cell: false,
                    },
                    row: Some(r),
                    top: cover_top(own[r]),
                    h: own[r] - cover_top(own[r]) - 3.,
                    folded: false,
                });
            }
            out[r] = self.stack(shelf, owner, Some(r), tall[r]);
        }
        if out.get(self.inner.0).is_none_or(|h| self.inner.1 >= *h) {
            self.inner = (0, 0.);
        }
        out
    }
}

/// Every setting that is not listened to although it has a curve.
fn hushed(s: &Session) -> Vec<(Owner, Param)> {
    let mut out = vec![];
    let tracks = s.tracks.iter().enumerate();
    let tracks = tracks.map(|(i, t)| (Owner::Track(i), &t.lane.strands));
    let buses = s.strands.buses.iter().map(|b| (Owner::Bus(b.0), &b.1));
    for (owner, _) in tracks.chain(buses).filter(|x| x.1.hushes()) {
        let all = s.drawn(owner).into_iter();
        out.extend(all.filter(|p| !s.reads(owner, p)).map(|p| (owner, p)));
    }
    out
}

impl Studio {
    // ------------------------------------------------------------ what is shown

    /// Height of the part below the ruler, with the lane of the tempo.
    pub(super) fn strand_head(&mut self, room: f32) -> f32 {
        let tempo = self.tempo.height();
        let l = &mut self.arrange.strands;
        // The rows keep half of the room.
        let most = (room * 0.5 - tempo).max(0.);
        l.head = tempo + l.all.min(most).floor();
        l.slid = l.slid.clamp(0., (l.all - (l.head - tempo)).max(0.));
        l.head
    }
    /// Height of the tempo lane, as its place on the shelf says.
    pub(super) fn strand_tempo(&self) -> f32 {
        let shelf = self.now.session.shelf(Owner::PROJECT);
        match shelf.rows.iter().find(|r| r.param == Param::Tempo) {
            Some(r) if r.folded => pace::STRIP + 1.,
            Some(r) => f32::from(r.height).max(pace::STRIP + 24.),
            None => pace::LANE,
        }
    }
    /// The points of a curve, without copying them where that can be.
    pub fn strand_points(&self, owner: Owner, param: &Param) -> Cow<'_, [Point]> {
        if *param == Param::Tempo {
            return Cow::Owned(self.tempo_points());
        }
        let s = &self.now.session;
        let some = |c: &&Curve| c.param == *param && !c.points.is_empty();
        match auto::curves(s, owner).iter().find(some) {
            Some(c) => Cow::Borrowed(&c.points),
            None => Cow::Owned(auto::points(s, owner, param).unwrap_or_default()),
        }
    }
    pub fn strand_scale(&self, owner: Owner, param: &Param) -> Option<Scale> {
        auto::info(&self.now.session, owner, param).map(|i| i.scale)
    }
    /// Lowest and highest value that a lane shows.
    pub fn strand_reach(&self, param: &Param) -> (f32, f32) {
        match param {
            Param::Tempo => self.tempo_range(),
            _ => (0., 1.),
        }
    }
    /// What a setting stands at now, in its own unit.
    pub fn strand_value(&self, owner: Owner, param: &Param, norm: f32) -> String {
        let scale = self.strand_scale(owner, param);
        scale.map_or_else(|| "Missing".into(), |s| s.show(norm))
    }
    /// Where a setting is at the playhead, by its curve or by hand.
    pub fn strand_now(&self, owner: Owner, param: &Param) -> f32 {
        self.curve_now(owner, param)
            .unwrap_or_else(|| self.curve_at(owner, param, self.cursor))
    }
    /// Where the line of a curve rests while it has no points.
    pub fn strand_rest(&self, owner: Owner, param: &Param) -> f32 {
        match (owner, param.envelope()) {
            (Owner::Track(_), true) => 0.5,
            _ => auto::read(&self.now.session, owner, param).unwrap_or(0.),
        }
    }
    /// Device and name of the setting that a lane shows.
    pub fn strand_name(&self, owner: Owner, param: &Param) -> (String, String) {
        if let Some(i) = auto::info(&self.now.session, owner, param) {
            return (i.group, i.name);
        }
        let mut all = auto::curves(&self.now.session, owner).iter();
        let kept = all.find(|c| c.param == *param).map(|c| c.label.clone());
        let label = kept.unwrap_or_else(|| "No longer here".into());
        match label.split_once(" • ") {
            Some((a, b)) => (a.into(), b.into()),
            None => (String::new(), label),
        }
    }
    pub fn strand_owner(&self, owner: Owner) -> String {
        let s = &self.now.session;
        match owner.host() {
            Owner::Track(i) => s.tracks.get(i).map_or("", |t| &t.lane.name).into(),
            Owner::PROJECT => "Master".into(),
            Owner::Bus(id) => s.routing.bus(id).map_or("Bus", |b| &b.name).into(),
            Owner::Clip(..) | Owner::Slot(..) => String::new(),
        }
    }
    /// Keys go to a lane.
    pub fn strands_ready(&self) -> bool {
        let l = &self.arrange.strands;
        let there = |p: &Place| match p.cell {
            true => self.mixer_ready(),
            false => self.arrange.focus,
        };
        l.focus && l.at.as_ref().is_some_and(there)
    }
    /// Keep to lanes and points that are there. Called with every change.
    pub(super) fn strand_tidy(&mut self) {
        self.blocks_tidy();
        let s = &self.now.session;
        let known = |o: Owner| match o {
            Owner::Track(i) => i < s.tracks.len(),
            Owner::Bus(id) => id == 0 || s.routing.index(id).is_some(),
            Owner::Clip(..) | Owner::Slot(..) => false,
        };
        let l = &mut self.arrange.strands;
        l.modes.retain(|m| m.1 > 0 && known(m.0));
        l.marked.retain(|m| known(m.0));
        l.into.retain(|m| known(m.0));
        if l.marked.is_empty() {
            l.mark = None;
        }
        if l.touched.as_ref().is_some_and(|t| !known(t.0)) {
            l.touched = None;
        }
        let chosen = std::mem::take(&mut l.chosen);
        let mut left = vec![];
        for mut c in chosen.into_iter().filter(|c| known(c.owner)) {
            let points = self.strand_points(c.owner, &c.param);
            let there = |t: &u64| points.binary_search_by_key(t, |p| p.at).is_ok();
            c.times.retain(there);
            if !c.times.is_empty() {
                left.push(c);
            }
        }
        self.arrange.strands.chosen = left;
        let shown = |p: &Place| {
            let shelf = self.now.session.shelf(p.owner);
            match p.cover {
                _ if p.cell => self.strip_with(p).is_some(),
                true => shelf.cover.as_ref() == Some(&p.param),
                false if p.param == Param::Tempo => self.tempo.shown,
                false => shelf.shown().iter().any(|r| r.param == p.param),
            }
        };
        let gone = |p: &Place| !known(p.owner) || !shown(p);
        if self.arrange.strands.at.as_ref().is_some_and(gone) {
            let l = &mut self.arrange.strands;
            (l.at, l.focus, l.pen) = (None, false, None);
        }
    }
    /// Tracks have new places. What was about them goes along.
    pub(super) fn strand_follow(&mut self, track: &dyn Fn(usize) -> Option<usize>) {
        let to = |o: Owner| match o {
            Owner::Track(i) => track(i).map(Owner::Track),
            o => Some(o),
        };
        let l = &mut self.arrange.strands;
        l.chosen
            .retain_mut(|c| to(c.owner).map(|o| c.owner = o).is_some());
        l.marked.retain_mut(|c| to(c.0).map(|o| c.0 = o).is_some());
        let picked = &mut l.blocks.picked;
        picked.retain_mut(|c| to(c.owner).map(|o| c.owner = o).is_some());
        l.modes.retain_mut(|c| to(c.0).map(|o| c.0 = o).is_some());
        l.into.retain_mut(|c| to(c.0).map(|o| c.0 = o).is_some());
        l.touched = l.touched.take().and_then(|t| Some((to(t.0)?, t.1)));
        l.at = l.at.take().and_then(|p| {
            Some(Place {
                owner: to(p.owner)?,
                ..p
            })
        });
        l.quiet.clear();
    }
    /// The tempo has changed, and everything keeps to its beats.
    pub(super) fn strand_retime(&mut self, to: &dyn Fn(u64) -> u64) {
        let l = &mut self.arrange.strands;
        for c in &mut l.chosen {
            c.times.iter_mut().for_each(|t| *t = to(*t));
        }
        l.blocks.picked.iter_mut().for_each(|p| p.at = to(p.at));
        l.mark = l.mark.map(|(a, b)| (to(a), to(b))).filter(|m| m.0 < m.1);
        l.pen = l.pen.map(|p| (to(p.0), p.1));
    }

    // ------------------------------------------------------------- the shelf

    /// A change to what is shown or listened to, as one step to undo. It never
    /// touches a curve.
    pub(super) fn strand_mark<T>(
        &mut self,
        label: &str,
        edit: impl FnOnce(&mut Session) -> Option<T>,
    ) -> Result<T> {
        self.release()?;
        let base = self.now.clone();
        let Some(out) = edit(&mut self.now.session) else {
            self.now = base;
            anyhow::bail!("This track or bus is gone");
        };
        let same = base.session.strands == self.now.session.strands
            && base.session.folders == self.now.session.folders
            && (base.session.tracks.iter().zip(&self.now.session.tracks))
                .all(|(a, b)| a.lane.strands == b.lane.strands);
        if !same {
            self.saying = Some(label.into());
            self.commit_step(base);
            self.saying = None;
            self.strand_sync();
        }
        self.tempo_refresh();
        self.arrange_refresh();
        Ok(out)
    }
    fn strand_shelf<T>(
        &mut self,
        label: &str,
        owner: Owner,
        edit: impl FnOnce(&mut Shelf) -> T,
    ) -> Result<T> {
        self.strand_mark(label, |s| {
            let out = s.with_shelf(owner, edit);
            // Devices keep the numbers by which lanes know them.
            let all: Vec<Param> = s.shelf(owner).params().cloned().collect();
            all.iter().for_each(|p| auto::settle(s, owner, p));
            out
        })
    }
    /// The track or bus that keys of the arrangement are about.
    pub(super) fn strand_host(&self) -> Option<Owner> {
        if let Some(p) = self
            .arrange
            .strands
            .at
            .as_ref()
            .filter(|_| self.strands_ready())
        {
            return Some(p.owner);
        }
        let s = &self.now.session;
        if let Some(id) = self.arrange.folder {
            let bus = s.folder(id).map_or(0, |f| f.bus);
            return s.routing.index(bus).map(|_| Owner::Bus(bus));
        }
        (self.now.track < s.tracks.len()).then_some(Owner::Track(self.now.track))
    }
    pub(in crate::studio) fn strand_give(&mut self, place: Place) {
        self.arrange.focus = !place.cell;
        self.strip_follow(&place);
        self.inspector.focus = false;
        self.arrange.lanes_of.focus = false;
        self.midi.roll.tools.focus = false;
        let l = &mut self.arrange.strands;
        if l.at.as_ref() != Some(&place) {
            l.pen = None;
        }
        l.at = Some(place);
        l.focus = true;
    }
    /// Select the track of a lane, so that the rest of the program follows.
    pub(in crate::studio) fn strand_select(&mut self, owner: Owner) {
        if let Owner::Track(i) = owner.host() {
            if i != self.now.track && i < self.now.session.tracks.len() {
                self.finish_write();
                self.envelope.mode = 0;
                (self.now.track, self.now.clip) = (i, 0);
                self.arrange.clips.clear();
                self.arrange.tracks.clear();
            }
            self.arrange.folder = None;
        }
    }
    /// Open the lanes of a track, or put them away. With `list`, one that has
    /// none asks which.
    pub fn strand_open(&mut self, owner: Owner) -> Result<()> {
        let shelf = self.now.session.shelf(owner);
        let (some, shown) = (!shelf.rows.is_empty(), !shelf.shown().is_empty());
        if !some {
            let mut all = self.now.session.drawn(owner);
            all.retain(|p| *p != Param::Tempo);
            if all.is_empty() {
                return self.strand_choose(owner);
            }
            return self.strand_every(owner);
        }
        let label = match shown {
            true => "Hide automation lanes",
            false => "Show automation lanes",
        };
        self.strand_shelf(label, owner, |f| f.shut = shown)?;
        self.strand_select(owner);
        match shown {
            true => self.strand_leave()?,
            false => {
                let rows = &self.now.session.shelf(owner).rows;
                let first = rows.iter().find(|r| r.param != Param::Tempo);
                if let Some(param) = first.map(|r| r.param.clone()) {
                    self.strand_give(Place::new(owner, param));
                    self.strand_reveal();
                }
            }
        }
        self.status = label.into();
        Ok(())
    }
    /// The same from the keyboard: lanes on show first get the keys.
    pub fn strand_open_here(&mut self) -> Result<()> {
        let owner = self.strand_host().context("Select a track first")?;
        let mut seen = self.arrange.strands.seen.iter();
        let first = seen.find(|x| x.place.owner == owner && !x.place.cell);
        if let Some(x) = first.filter(|_| !self.strands_ready()) {
            let place = x.place.clone();
            self.strand_give(place);
            self.strand_reveal();
            self.strand_say();
            return Ok(());
        }
        self.strand_open(owner)
    }
    /// A lane for every setting that has a curve.
    pub fn strand_every(&mut self, owner: Owner) -> Result<()> {
        let mut all = self.now.session.drawn(owner);
        all.retain(|p| *p != Param::Tempo);
        ensure!(!all.is_empty(), "Nothing of it has a curve yet");
        self.strand_shelf("Lanes for every curve", owner, |f| {
            for p in &all {
                f.open(p);
            }
        })?;
        self.arrange.strands.finder = None;
        self.strand_select(owner);
        self.strand_give(Place::new(owner, all[0].clone()));
        self.strand_reveal();
        self.status = format!("{} for every curve", arrange::count(all.len(), "lane"));
        Ok(())
    }
    /// Open the lane of a setting from anywhere in the program.
    pub fn strand_show(&mut self, owner: Owner, param: Param) -> Result<()> {
        let owner = owner.host();
        let info = auto::info(&self.now.session, owner, &param);
        let name = info.context("This control has no lane")?.label();
        if let Some(why) = auto::fixed(&self.now.session, owner, &param) {
            anyhow::bail!(why);
        }
        if self.row_takes(&param) {
            return self.row_show(owner, param);
        }
        if self.layout.mixing() {
            self.layout_show(layout::Kind::Arrange)?;
        }
        self.arrange.strands.finder = None;
        if param == Param::Tempo {
            self.strand_mark("Show the tempo lane", |s| {
                s.strands.tempo = Some(true);
                Some(())
            })?;
        } else {
            let rule = self.lane_new_rule(owner, &param);
            self.strand_mark("Show an automation lane", |s| {
                if let Owner::Track(i) = owner {
                    // What it is in has to be open too.
                    let path = s.folder_path(s.tracks.get(i)?.lane.folder);
                    for f in s.folders.iter_mut().filter(|f| path.contains(&f.id)) {
                        f.folded = false;
                    }
                }
                auto::settle(s, owner, &param);
                s.with_shelf(owner, |f| f.open_with(&param, rule))
            })?;
            if let Owner::Track(i) = owner {
                let hidden = |l: &Line| l.row != Row::Track(i);
                if self.arrange.rows.iter().all(hidden) {
                    self.arrange.filter.clear();
                    self.arrange_refresh();
                }
            }
        }
        self.strand_select(owner);
        self.strand_give(Place::new(owner, param));
        self.strand_reveal();
        self.status = format!("{name}   •   Click the lane or press N to add a point");
        Ok(())
    }
    /// The control with the focus, or the setting that was moved last.
    pub(super) fn strand_aim(&self) -> Option<(Owner, Param)> {
        let focused = (!self.arrange.focus).then(|| self.focused()).flatten();
        focused.or_else(|| self.arrange.strands.touched.clone())
    }
    pub fn strand_show_here(&mut self) -> Result<()> {
        let aim = self.strand_aim();
        let (owner, param) = aim.context("Move a control or give it the focus first")?;
        self.strand_show(owner, param)
    }
    /// Take a lane away. Its curve stays.
    fn strand_close(&mut self, place: &Place) -> Result<()> {
        if place.cell {
            return self.row_toggle();
        }
        let (owner, param) = (place.owner, place.param.clone());
        let next = self.strand_beside(place);
        if place.cover {
            self.strand_shelf("Hide the curve over the clips", owner, |f| f.cover = None)?;
        } else if param == Param::Tempo {
            return self.tempo_lane_toggle();
        } else {
            self.strand_shelf("Remove an automation lane", owner, |f| f.close(&param))?;
        }
        if let Some(p) = next {
            self.strand_give(p);
        }
        self.status = "Lane removed. Its curve is still heard   •   Ctrl+Z to undo".into();
        Ok(())
    }
    /// The lane below another one of the same owner, or above it.
    fn strand_beside(&self, place: &Place) -> Option<Place> {
        let seen = &self.arrange.strands.seen;
        let at = seen.iter().position(|s| s.place == *place)?;
        let mine = |s: &Seen| s.place.owner == place.owner && s.place.cell == place.cell;
        let mine = |i: &usize| seen.get(*i).is_some_and(mine);
        let next = Some(at + 1).filter(mine);
        let next = next.or(at.checked_sub(1).filter(mine))?;
        Some(seen[next].place.clone())
    }
    /// Show a curve over the clips in place of the one there, or none.
    pub fn strand_cover(&mut self) -> Result<()> {
        let owner = self.strand_host().context("Select a track first")?;
        ensure!(
            owner != Owner::PROJECT,
            "The master has no clips to show a curve over"
        );
        let lane = self.arrange.strands.at.clone();
        let lane = lane.filter(|p| self.strands_ready() && p.owner == owner && !p.cell);
        let shelf = self.now.session.shelf(owner);
        let now = shelf.cover.clone();
        let drawn = || self.now.session.drawn(owner).first().cloned();
        let want = match lane {
            Some(p) if p.cover => None,
            Some(p) => Some(p.param).filter(|p| now.as_ref() != Some(p)),
            None if now.is_some() => None,
            None => drawn().or(Some(Param::Volume)),
        };
        let rule = want.as_ref().and_then(|p| self.lane_new_rule(owner, p));
        self.strand_shelf("Curve over the clips", owner, |f| {
            if let (Some(p), Some(rule)) = (&want, rule) {
                f.set_rule(p, Some(rule));
            }
            f.cover = want.clone();
        })?;
        match want {
            Some(param) => {
                let name = self.strand_name(owner, &param);
                self.strand_give(Place {
                    owner,
                    param,
                    cover: true,
                    cell: false,
                });
                self.strand_reveal();
                self.status = format!("{} • {} lies over the clips", name.0, name.1);
            }
            None => self.status = "No curve over the clips".into(),
        }
        Ok(())
    }
    /// Curves go along with clips from now on, or no longer.
    pub fn strand_carry(&mut self) -> Result<()> {
        let on = !self.now.session.strands.follow;
        self.strand_mark("Move automation with clips", |s| {
            s.strands.follow = on;
            Some(())
        })?;
        self.status = match on {
            true => "Moving, copying and deleting clips takes the curves over them along",
            false => "Curves stay where they are when clips move",
        }
        .into();
        Ok(())
    }

    /// Remember which curves could not go along with clips in this edit.
    pub(super) fn strand_left(&mut self) {
        let left = std::mem::take(&mut self.now.session.strands.left);
        if !left.is_empty() {
            self.arrange.strands.left = left;
        }
        let kept = std::mem::take(&mut self.now.session.strands.kept);
        if !kept.is_empty() {
            self.arrange.strands.kept = kept;
        }
    }
    /// Say so, behind what the edit has to say itself.
    pub(super) fn strand_say_left(&mut self) {
        let left = std::mem::take(&mut self.arrange.strands.left);
        let kept = std::mem::take(&mut self.arrange.strands.kept);
        for (what, names) in [("Stayed in its lane", left), ("Locked", kept)] {
            if !names.is_empty() {
                let names = rules::some_names(&names);
                self.status = format!("{}   •   {what}: {names}", self.status);
            }
        }
    }
    fn strand_went(&mut self, all: &[session::lanes::Went]) {
        if let Err(e) = self.now.session.carry_curves(all) {
            self.status = format!("{e:#}");
        }
    }
    /// The one selected clip was split, duplicated or deleted.
    pub(super) fn strand_clip(&mut self, a: Action, (i, j): (usize, usize), base: &Revision) {
        if !self.now.session.any_along() {
            return;
        }
        let clip = base.session.tracks.get(i).and_then(|t| t.lane.clips.get(j));
        let (Some(c), Some(time)) = (clip, base.session.heard_time((i, j))) else {
            return;
        };
        // A clip may be all that a folder has there.
        let blocks = base.session.whole_blocks(&[(i, j)]);
        let (owner, from, to) = (Owner::Track(i), time.1, time.2);
        let went = |now: Option<u64>, copy| -> Vec<_> {
            let own = session::lanes::Went {
                owner,
                from,
                to,
                now: now.map(|at| (owner, at)),
                copy,
            };
            let folders = blocks.iter().map(|b| b.went(now, copy));
            [own].into_iter().chain(folders).collect()
        };
        match a {
            Action::Duplicate => self.strand_went(&went(Some(c.end()), true)),
            Action::Delete => self.strand_went(&went(None, false)),
            Action::Split => {
                let at = self.cursor;
                let cut = blocks.iter().filter(|b| b.span.0 < at && at < b.span.1);
                let owners: Vec<_> = cut.map(|b| b.owner()).chain([owner]).collect();
                for owner in owners {
                    if let Err(e) = self.now.session.cut_curves(owner, at) {
                        self.status = format!("{e:#}");
                    }
                }
            }
            _ => {}
        }
    }

    // ------------------------------------------------------ reading and writing

    /// How moves of an owner's settings are written: by its own mode, or by
    /// that of the automation page.
    pub fn strand_mode(&self, owner: Owner) -> usize {
        let own = self.strand_own_mode(owner);
        match own {
            0 => self.envelope.mode,
            n => n,
        }
    }
    pub fn strand_own_mode(&self, owner: Owner) -> usize {
        let owner = owner.host();
        let mut all = self.arrange.strands.modes.iter();
        all.find(|m| m.0 == owner).map_or(0, |m| m.1)
    }
    pub(super) fn strand_arms(&self) -> bool {
        !self.arrange.strands.modes.is_empty()
    }
    pub fn strand_set_mode(&mut self, owner: Owner, mode: usize) {
        self.finish_write();
        let modes = &mut self.arrange.strands.modes;
        modes.retain(|m| m.0 != owner);
        if mode > 0 {
            modes.push((owner, mode));
        }
        let name = self.strand_owner(owner);
        self.status = match mode {
            0 => format!("{name} follows its curves and writes nothing"),
            1 => format!("{name} writes what you move while playing, until you let go"),
            2 => format!("{name} writes what you move while playing, until playback stops"),
            _ => format!("{name} writes over the curves in its open lanes while playing"),
        };
        if owner == Owner::PROJECT && mode > 0 && self.tempo.shown {
            self.status += "   •   The tempo is drawn, not written";
        }
    }
    pub fn strand_step_mode(&mut self, owner: Owner, d: i32) -> Result<()> {
        let all = envelope::MODES;
        let now = self.strand_own_mode(owner) as usize;
        let next = choices::pick(now, d, all.len(), |i| all[i])?;
        self.strand_set_mode(owner, next);
        Ok(())
    }
    /// Curves in open lanes of tracks that write over everything.
    pub(super) fn strand_rewrites(&self) -> Vec<(Owner, Param)> {
        let l = &self.arrange.strands;
        let all = l.modes.iter().filter(|m| m.1 == 3);
        all.flat_map(|m| {
            let rows = self.now.session.shelf(m.0).shown().iter();
            let open = rows.filter(|r| !r.folded && r.param != Param::Tempo);
            let open = open.filter(|r| self.strand_written(m.0, &r.param));
            open.map(|r| (m.0, r.param.clone()))
        })
        .collect()
    }
    /// Listen to all curves of an owner, or to none.
    pub fn strand_listen(&mut self, owner: Owner) -> Result<()> {
        let on = self.now.session.shelf(owner).deaf;
        let label = if on {
            "Read automation"
        } else {
            "Stop reading automation"
        };
        self.strand_shelf(label, owner, |f| f.deaf = !on)?;
        let name = self.strand_owner(owner);
        self.status = match on {
            true => format!("{name} follows its curves"),
            false => format!("{name} stays where its controls are. Its curves are kept"),
        };
        Ok(())
    }
    /// Switch one curve off or on, or hand its setting back to it.
    pub fn strand_power(&mut self, owner: Owner, param: &Param) -> Result<()> {
        ensure!(*param != Param::Tempo, "The tempo always follows its curve");
        if self.now.session.shelf(owner).held.contains(param) {
            return self.strand_return(owner, Some(param));
        }
        let on = self.now.session.shelf(owner).off.contains(param);
        let label = if on { "Curve on" } else { "Curve off" };
        self.strand_shelf(label, owner, |f| match on {
            true => f.off.retain(|p| p != param),
            false => f.off.push(param.clone()),
        })?;
        self.status = match on {
            true => "This curve moves its setting again",
            false => "This curve is off. Its setting stays where you put it",
        }
        .into();
        Ok(())
    }
    /// Hand settings that were moved by hand back to their curves: one, or all
    /// of an owner.
    pub fn strand_return(&mut self, owner: Owner, param: Option<&Param>) -> Result<()> {
        let held = &self.now.session.shelf(owner).held;
        let some = param.map_or(!held.is_empty(), |p| held.contains(p));
        ensure!(some, NOT_HELD);
        self.strand_shelf("Hand back to automation", owner, |f| match param {
            Some(p) => f.held.retain(|h| h != p),
            None => f.held.clear(),
        })?;
        self.status = "The curve has it again".into();
        Ok(())
    }
    pub fn strand_return_all(&mut self) -> Result<()> {
        let s = &self.now.session;
        let some = |o: &Owner| !s.shelf(*o).held.is_empty();
        let all: Vec<Owner> = s.owners().into_iter().filter(some).collect();
        ensure!(!all.is_empty(), NOT_HELD);
        self.strand_mark("Hand everything back to automation", |s| {
            for o in all {
                s.with_shelf(o, |f| f.held.clear());
            }
            Some(())
        })?;
        self.status = "Every curve has its setting again".into();
        Ok(())
    }
    /// Some setting was moved by hand while its curve was on.
    pub fn strand_strays(&self) -> bool {
        let s = &self.now.session;
        let buses = s.strands.buses.iter().any(|b| !b.1.held.is_empty());
        buses || s.tracks.iter().any(|t| !t.lane.strands.held.is_empty())
    }
    /// A hand has moved a setting. If a curve moves it as well, the hand wins
    /// until it is handed back.
    pub(super) fn strand_hand(&mut self, owner: Owner, param: Param) {
        let owner = owner.host();
        if self.now.session.steers(owner, &param) && param != Param::Tempo {
            self.now
                .session
                .with_shelf(owner, |f| f.held.push(param.clone()));
            self.strand_sync();
            self.hosted_stand(owner, &param);
            let (group, name) = self.strand_name(owner, &param);
            let key = self.desk.map.label("lanes.back-all");
            self.status = format!("{group} • {name} is held by hand   •   {key} hands it back");
        }
        self.arrange.strands.touched = Some((owner, param));
    }
    /// A control is being turned that is not written. It leaves its curve.
    pub(super) fn strand_touch(&mut self, owner: Owner, param: &Param) {
        if !self.strand_writes(owner) && self.now.session.steers(owner, param) {
            self.strand_hand(owner, param.clone());
        }
    }
    /// An edit that is not written to a curve. If all it did was to move one
    /// setting, a hand did that.
    pub(super) fn strand_moved(&mut self, base: &Revision) {
        if let Some((owner, param)) = envelope::one_move(&base.session, &self.now.session) {
            self.strand_hand(owner, param);
        }
    }
    /// Once per frame: what is dragged now leaves its curve at once.
    pub(super) fn strand_tick(&mut self) {
        let held = self.drag.as_ref().filter(|d| d.changed);
        if let Some((owner, param)) = held.and_then(|d| self.parameter(d.hit.action)) {
            self.strand_touch(owner, &param);
        }
        self.strand_sync();
        self.strand_edge();
    }
    /// Tell playback about curves that are listened to or left out since.
    pub(super) fn strand_sync(&mut self) {
        let now = hushed(&self.now.session);
        if now == self.arrange.strands.quiet {
            return;
        }
        let old = std::mem::replace(&mut self.arrange.strands.quiet, now);
        if let Some(play) = &self.play {
            let now = &self.arrange.strands.quiet;
            let gone = old.iter().filter(|x| !now.contains(x));
            let new = now.iter().filter(|x| !old.contains(x));
            let mut notes = false;
            for (owner, param) in gone.chain(new) {
                play.curve(&self.now.session, *owner, param);
                notes |= matches!(param.base(), Param::Groove(_));
            }
            if notes {
                // Notes have to be made anew before they lie elsewhere.
                self.rebuild_soon();
            }
        }
    }
    /// The page or device that a lane's setting is on.
    pub fn strand_device(&mut self, owner: Owner, param: &Param) -> Result<()> {
        self.release()?;
        self.strand_select(owner);
        // Its page may be that of a chain in a container.
        let (way, param) = param.split();
        self.walk_to(way);
        match param {
            Param::Rig(_) => return self.open_container(),
            Param::Edge { cell, .. } => {
                self.tree_go(way, nest::tree::Item::Cell(*cell));
                return self.open_container();
            }
            // The strip of a layer is on the page of its container.
            Param::Volume | Param::Balance | Param::Mute => {
                if let Some((outer, id)) = way.out() {
                    self.walk_to(outer);
                    self.tree_go(outer, nest::tree::Item::Cell(id));
                    return self.open_container();
                }
            }
            _ => {}
        }
        let s = &self.now.session;
        let lane = |i: usize| {
            let own = s.tracks.get(i).and_then(|t| t.lane.within(way.path()));
            own.context("This layer is gone")
        };
        match (owner.host(), param) {
            (Owner::Track(_), Param::Insert { .. }) => self.action(Action::Tab(Tab::Devices))?,
            (Owner::Track(i), Param::Module { module, .. } | Param::Hosted { module, .. }) => {
                let at = lane(i)?.sound.index_of(*module);
                self.open_device(at.context("This device is gone")?)?
            }
            (Owner::Bus(id), Param::Module { module, .. } | Param::Hosted { module, .. })
                if id != 0 =>
            {
                let at = s.routing.bus(id).and_then(|b| b.effects.index_of(*module));
                self.open_bus_device(id, at.context("This device is gone")?)?
            }
            (Owner::Track(_), Param::Macro(_)) => self.open_device(0)?,
            (Owner::Track(_), Param::Node { .. }) => self.action(Action::Tab(Tab::Tools(11)))?,
            (Owner::Track(i), Param::Plugin { .. }) => {
                let p = lane(i)?.plugin.as_ref();
                let uid = p.context("This plug-in is gone")?.uid();
                self.show_plugin(uid)?
            }
            (Owner::Track(i), Param::Player { at, .. }) => {
                let p = lane(i)?.players.get(usize::from(*at));
                let uid = p.context("This plug-in is gone")?.plugin.uid();
                self.show_plugin(uid)?
            }
            (o, Param::Modulator { modulator, .. } | Param::Route { modulator, .. }) => {
                self.show_modulator(o, way, *modulator)?
            }
            (Owner::Track(_), Param::Instrument(_)) => {
                self.show_control(controls::Sheet::Midi, "Instrument", "Instrument")?;
            }
            (Owner::Track(_), Param::Patch { .. } | Param::Zone { .. } | Param::Voice(_)) => {
                self.open_instrument()?
            }
            (Owner::Track(_), Param::Notes { .. } | Param::NoteNode { .. }) => {
                self.perform(commands::index("go.note-effects"))?
            }
            (Owner::PROJECT, Param::Tempo) => self.action(Action::Tab(Tab::Tools(8)))?,
            (_, Param::Crossfade | Param::CueLevel | Param::CueMix) => self.open_cue()?,
            (_, Param::Trim(_)) => self.stems_show(true)?,
            (Owner::PROJECT, Param::Groove(b)) => self.groove_show(*b)?,
            (Owner::PROJECT, Param::Global(_)) => self.perform(commands::index("go.modulators"))?,
            _ => self.action(Action::Tab(Tab::Mixer))?,
        }
        self.hosted_find(owner, param.base());
        let (group, name) = self.strand_name(owner, param);
        self.status = format!("{group}   •   {name}");
        Ok(())
    }

    // --------------------------------------------------------------- scrolling

    /// Scroll as little as possible to show the lane with the keys.
    pub(super) fn strand_reveal(&mut self) {
        self.tempo_refresh();
        self.arrange_refresh();
        let tempo = self.tempo.height();
        let l = &self.arrange.strands;
        let Some(x) = l.here().map(|n| l.seen[n].clone()).filter(|x| !x.place.cell) else {
            return;
        };
        match x.row {
            None => {
                let room = (l.head - tempo).max(1.);
                let slid = l.slid.min(x.top).max(x.top + x.h - room);
                self.arrange.strands.slid = slid.max(0.);
            }
            Some(r) => {
                let top = self.arrange.above(r) + x.top;
                let room = self.arrange.room;
                let now = self.arrange.above(self.first) + l.inside(self.first);
                // Its bar stays at the upper edge of the view.
                let bar = if x.place.cover { x.top } else { BAR };
                let to = now.max(top + x.h - room).min(top - bar);
                if to != now {
                    self.scroll_to(to);
                }
            }
        }
    }
    /// Scroll the rows to a height below the first one of all.
    pub(super) fn scroll_to(&mut self, y: f32) {
        let whole: f32 = self.arrange.heights.iter().sum();
        let y = y.clamp(0., (whole - self.arrange.room).max(0.));
        let row = self.arrange.row_at(y).unwrap_or(0);
        self.first = row;
        let inner = (y - self.arrange.above(row)).max(0.).floor();
        self.arrange.strands.inner = (row, inner);
    }
    /// The wheel over names while lanes are open: by height, not by rows, as a
    /// track with its lanes may be higher than the view.
    pub(super) fn strand_wheel(&mut self, y: f32, up: f32) -> bool {
        let below = self
            .hits
            .iter()
            .find(|h| h.action == Action::Arrange(Spot::Field));
        if below.is_some_and(|h| y < h.y) && self.arrange.strands.all > 0. {
            let l = &mut self.arrange.strands;
            let most = (l.all - (l.head - self.tempo.height())).max(0.);
            l.slid = (l.slid - up * 40.).clamp(0., most);
            return true;
        }
        if self.arrange.strands.seen.iter().all(|x| x.row.is_none()) {
            return false;
        }
        let first = self.first;
        let now = self.arrange.above(first) + self.arrange.strands.inside(first);
        self.scroll_to(now - up * 60.);
        true
    }

    /// Another height for a lane.
    fn strand_height(&mut self, place: &Place, to: impl FnOnce(u16) -> u16) -> Result<()> {
        ensure!(!place.cover, "A curve over clips is as high as its track");
        if place.cell {
            return self.row_height(to);
        }
        let param = place.param.clone();
        self.strand_shelf("Height of a lane", place.owner, |f| {
            if param == Param::Tempo && f.at(&param).is_none() {
                f.rows.insert(0, session::lanes::Row::new(param.clone()));
                f.rows[0].height = pace::LANE as u16;
            }
            if let Some(i) = f.at(&param) {
                f.rows[i].height = to(f.rows[i].height).clamp(LOWEST, HIGHEST);
                f.rows[i].folded = false;
            }
        })?;
        self.strand_reveal();
        Ok(())
    }
    /// The next of the three quick heights.
    fn strand_size(&mut self, place: &Place, d: i32) -> Result<()> {
        let shelf = self.now.session.shelf(place.owner);
        let h = match shelf.at(&place.param) {
            _ if place.cell => self.layout.strips.lanes,
            Some(i) => shelf.rows[i].height,
            None => pace::LANE as u16,
        };
        let near = |i: &usize| HEIGHTS[*i].abs_diff(h);
        let at = (0..HEIGHTS.len()).min_by_key(near).unwrap_or(1);
        let name = |i: usize| ["Low", "Medium", "High"][i];
        let to = HEIGHTS[choices::pick(at, d, HEIGHTS.len(), name)?];
        self.strand_height(place, |_| to)
    }
    fn strand_fold(&mut self, place: &Place) -> Result<()> {
        ensure!(!place.cover, "Only a lane can be folded");
        ensure!(!place.cell, ROW);
        let param = place.param.clone();
        let folded = self.strand_shelf("Fold a lane", place.owner, |f| {
            if param == Param::Tempo && f.at(&param).is_none() {
                f.rows.insert(0, session::lanes::Row::new(param.clone()));
                f.rows[0].height = pace::LANE as u16;
            }
            let i = f.at(&param)?;
            f.rows[i].folded ^= true;
            Some(f.rows[i].folded)
        })?;
        self.status = match folded {
            Some(true) => "Lane folded",
            _ => "Lane unfolded",
        }
        .into();
        Ok(())
    }
    fn strand_shift(&mut self, place: &Place, d: i32) -> Result<()> {
        ensure!(
            !place.cover && place.param != Param::Tempo,
            "This one stays at the top"
        );
        ensure!(!place.cell, ROW);
        let param = place.param.clone();
        self.strand_shelf("Move a lane", place.owner, |f| {
            let at = f.at(&param)? as i32;
            f.shift(&param, (at + d).max(0) as usize)
        })?;
        self.strand_reveal();
        self.status = "Lane moved".into();
        Ok(())
    }
}
/// Lanes below strips have the order of these.
pub(super) const ROW: &str = "Lanes in the mixer stay below their strips";
pub(super) const NOT_HELD: &str = "No setting with a curve is held by hand";

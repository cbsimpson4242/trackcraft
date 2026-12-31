// SPDX-License-Identifier: GPL-3.0-or-later
//! The arrangement as something to edit: which clips, tracks and stretch of
//! time are selected, what keys and the pointer do with them, and markers.
//! What the edits mean for the project is in `session/range.rs`. Tracks and
//! folders as such are looked after in `tracks.rs`.
use super::*;
use crate::audio::{
    automation::Param,
    modulation::{Home, Modulators},
};
use session::{
    folders::{Line, Row},
    range::Piece,
    ranges::curves::Time,
    transfer::{Clips, Tracks},
};

#[path = "tools/blocks.rs"]
pub(super) mod blocks;
#[path = "tools/lanes.rs"]
pub(super) mod strokes;

/// Parts of the arrangement that can be pointed at, besides clips.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// Lanes where nothing else is.
    Field,
    /// The strip of the ruler that marks time, and the ends of what it marks.
    Time,
    Edge(bool),
    /// The strip with markers, and one of them.
    Flags,
    Flag(usize),
    /// The key at the start, and from one on its changes.
    KeyMark(usize),
    /// Rows by their position in `rows`: the lower edge, and a folder's name.
    Height(usize),
    Fold(usize),
    Folder(usize),
    /// A block of clips on the row of a folder: the row and its place there.
    Block(usize, usize),
    /// Clears the track filter.
    Clear,
    /// Lanes with the takes of a track.
    Takes(takes::Part),
    /// Lanes with automation, and everything about them.
    Strand(strands::Part),
}
/// What the keys and menus of the arrangement do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Copy,
    Cut,
    Paste,
    /// Put copied time in and move the rest back.
    PasteTime,
    All,
    /// Every clip in the marked time.
    InRange,
    Escape,
    Nudge(i32),
    NudgeFine(i32),
    Carry(i32),
    Track(i32),
    MoreTracks(i32),
    Clip(i32),
    MoreClips(i32),
    Cursor(i32),
    Range(i32),
    RangeOfClips,
    LoopRange,
    InsertTime,
    DeleteTime,
    DuplicateTime,
    MuteClips,
    Name,
    Color(i32),
    Open,
}
/// What a delete or a copy is about: whatever was touched last.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum On {
    #[default]
    Clips,
    Tracks,
    Time,
}
/// Clips on their way to other tracks, or copies of them.
#[derive(Clone, Debug, PartialEq)]
pub struct Ghost {
    pub dt: i64,
    /// Track and clip, and the track each would go to.
    pub clips: Vec<(usize, usize, usize)>,
    pub copy: bool,
    /// The copies share their notes with the originals.
    pub linked: bool,
    /// Every clip can be played where it would go.
    pub fits: bool,
}
/// A frame on the timeline and a height below the first row.
type Spot = (f64, f32);
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Grab {
    /// Not a drag yet.
    Press,
    Band(Spot, Spot),
    Range {
        from: u64,
        /// Rows the drag began on, if it is about some tracks only.
        row: Option<usize>,
    },
    /// A new clip on a row.
    Draw {
        from: u64,
        to: u64,
        row: usize,
    },
    Flag(u64),
    /// A key change, by its place among them.
    KeyMark(usize),
    Height {
        row: Row,
        from: u16,
    },
    /// A track or folder on its way, and the row it would come before.
    Row(Row),
}
struct Held {
    grab: Grab,
    part: Action,
    from: (f32, f32),
    spot: Spot,
    twice: bool,
    keep: Vec<(usize, usize)>,
    base: Option<Revision>,
}
/// Where a dragged track would go: a line at a height, or into a folder row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drop {
    pub y: f32,
    pub into: Option<usize>,
    pub depth: u8,
    pub(super) place: session::folders::Place,
}

/// Things copied from the arrangement, for this project or another.
#[derive(Clone)]
pub enum Copied {
    Clips(Clips),
    Time(Box<Piece>),
    Tracks(Tracks),
    Devices(Box<Carried>),
    /// Devices from anywhere in a chain, with everything in them.
    Nested(Box<session::rig::Parcel>),
}
/// Everything a track does to its sound: the device chain, the sound devices
/// and the patch, with the modulators that belong to them or move them.
#[derive(Clone, Default)]
pub struct Carried {
    pub chain: Vec<Device>,
    /// What each device of the chain is called there.
    ids: Vec<u16>,
    pub sound: audio::sound::Patch,
    pub modular: audio::modular::Patch,
    pub modulation: Modulators,
    /// Routes that lead to something else on the track, by name.
    pub left: Vec<String>,
    /// What they listen to, by name.
    heard: session::heard::Names,
}
impl session::heard::Listens for Carried {
    fn keys_mut(&mut self, f: &mut dyn FnMut(audio::routing::Key) -> Option<audio::routing::Key>) {
        self.sound.keys_mut(f);
        self.modular.keys_mut(f);
        self.modulation.keys_mut(f);
    }
}
impl Carried {
    pub fn of(l: &session::Lane) -> Self {
        let ids = audio::automation::device_ids(l);
        let patched = !l.modular.nodes.is_empty();
        let module = |id: u16| l.sound.index_of(id).is_some();
        let (modulation, left) = l.modulation.alongside(
            |h| match h {
                Home::Module(id) => module(id),
                Home::Insert(id) => ids.contains(&id),
                Home::Patch => patched,
                _ => false,
            },
            |p| match p {
                Param::Module { module: id, .. } | Param::Hosted { module: id, .. } => module(*id),
                Param::Macro(_) => !l.sound.is_empty(),
                Param::Insert { device, .. } => ids.contains(device),
                Param::Node { .. } => patched,
                _ => false,
            },
        );
        Self {
            chain: l.chain.clone(),
            ids,
            sound: l.sound.clone(),
            modular: l.modular.clone(),
            modulation,
            left,
            heard: Default::default(),
        }
    }
    /// Take the names of what they listen to along.
    pub fn named(mut self, s: &Session) -> Self {
        self.heard = session::heard::Names::of(s, &mut self);
        self
    }
    /// The same in another project, where what they listened to is looked for
    /// by name.
    pub fn abroad(&self, s: &mut Session) -> Result<Self> {
        use session::heard::Listens;
        let mut new = self.clone();
        let found = self.heard.find(s, &mut new.left)?;
        new.keys_mut(&mut |key| found.key(key));
        Ok(new)
    }
    /// Add all of it to a track. Returns what modulators lost on the way.
    pub fn put(&self, l: &mut session::Lane) -> Result<Vec<String>> {
        if let Some(why) = self.refusal(l) {
            anyhow::bail!(why);
        }
        // Curves and routes name devices by identity, so copies start without
        // one. They only get theirs stored once a route needs it.
        let bare = l.sound.is_empty();
        let from = l.chain.len();
        let copies = self.chain.iter().map(|d| Device { id: 0, ..d.clone() });
        l.chain.extend(copies);
        let all = audio::automation::device_ids(l);
        if !self.modulation.list.is_empty() {
            l.chain.iter_mut().zip(&all).for_each(|(d, id)| d.id = *id);
        }
        let old = self.ids.iter().copied();
        let devices: Vec<(u16, u16)> = old.zip(all[from..].iter().copied()).collect();
        let modules = l.sound.append(&self.sound)?;
        if !self.modular.nodes.is_empty() {
            let retired = l.modular.retired.max(self.modular.retired);
            l.modular = self.modular.clone();
            l.modular.retired = retired;
        }
        let new = |all: &[(u16, u16)], id: u16| all.iter().find(|x| x.0 == id).map(|x| x.1);
        let mut all = self.modulation.clone();
        let mut lost = self.left.clone();
        lost.extend(all.repoint(|_| None, Some));
        l.modulation.graft(
            &all,
            |h| match h {
                Home::Module(id) => new(&modules, id).map_or(Home::Track, Home::Module),
                Home::Insert(id) => new(&devices, id).map_or(Home::Track, Home::Insert),
                Home::Patch => Home::Patch,
                _ => Home::Track,
            },
            |p| {
                Some(match p.clone() {
                    Param::Module {
                        module,
                        kind,
                        param,
                    } => Param::Module {
                        module: new(&modules, module)?,
                        kind,
                        param,
                    },
                    Param::Hosted { module, id } => Param::Hosted {
                        module: new(&modules, module)?,
                        id,
                    },
                    Param::Insert { device, fx, knob } => Param::Insert {
                        device: new(&devices, device)?,
                        fx,
                        knob,
                    },
                    // The macros of a sound that is here already stay its own.
                    Param::Macro(_) if !bare => return None,
                    p => p,
                })
            },
        )?;
        Ok(lost)
    }
    /// Devices, where a patch counts as one.
    pub fn count(&self) -> usize {
        self.chain.len() + self.sound.len() + usize::from(!self.modular.nodes.is_empty())
    }
    /// Why they cannot be added to a track.
    pub fn refusal(&self, l: &session::Lane) -> Option<&'static str> {
        if l.chain.len() + self.chain.len() > 8 {
            return Some("Eight devices per chain");
        }
        if l.sound.len() + self.sound.len() > audio::sound::MAX_MODULES {
            return Some("Too many sound devices");
        }
        (!self.modular.nodes.is_empty() && !l.modular.nodes.is_empty())
            .then_some("This track has a patch already")
    }
}

pub struct Arrange {
    /// Keys go to the arrangement rather than to the panel below.
    pub focus: bool,
    pub on: On,
    /// Several selected clips in order. Empty while there is only one.
    pub clips: Vec<(usize, usize)>,
    /// Several selected tracks in order. Empty while there is only one.
    pub tracks: Vec<usize>,
    /// The folder with the focus, in place of a track.
    pub folder: Option<u16>,
    pub range: Option<(u64, u64)>,
    /// Tracks the marked time is about. None means everything.
    pub lanes: Option<Vec<usize>>,
    /// Curves whose lanes were marked together with these tracks.
    pub curves: Vec<(crate::audio::automation::Owner, crate::audio::automation::Param)>,
    /// Part of the song that loops instead of all of it.
    pub cycle: Option<(u64, u64)>,
    /// Marker with the focus, by its frame.
    pub flag: Option<u64>,
    /// Visible rows, and how high they are.
    pub rows: Vec<Line>,
    pub heights: Vec<f32>,
    /// The part of each height that is for the row itself, above its takes.
    pub own: Vec<f32>,
    pub lanes_of: takes::Lanes,
    pub strands: strands::Lanes,
    /// Usual row height against the automatic one.
    pub zoom: f32,
    /// Height of the lanes in view.
    pub room: f32,
    pub filter: String,
    pub ghost: Option<Ghost>,
    pub drop: Option<Drop>,
    /// Edges or content of clips that follow the pointer.
    pub(super) pull: Option<clips::Pull>,
    /// A selected clip that a click with Ctrl may take out.
    toggled: Option<(usize, usize)>,
    held: Option<Held>,
    /// The folder whose blocks the keys go through, and the one that the
    /// pointer has a block of.
    group: Option<u16>,
    whole: Option<blocks::Whole>,
    /// Where the pointer was last, for scrolling at the edges.
    pub(super) pointer: (f32, f32),
    scrolled: Option<Instant>,
}
impl Default for Arrange {
    fn default() -> Self {
        Self {
            focus: false,
            on: On::Clips,
            clips: vec![],
            tracks: vec![],
            folder: None,
            range: None,
            lanes: None,
            curves: vec![],
            cycle: None,
            flag: None,
            rows: vec![],
            heights: vec![],
            own: vec![],
            lanes_of: Default::default(),
            strands: Default::default(),
            zoom: 1.,
            room: 240.,
            filter: String::new(),
            ghost: None,
            drop: None,
            pull: None,
            toggled: None,
            held: None,
            group: None,
            whole: None,
            pointer: (0., 0.),
            scrolled: None,
        }
    }
}
impl Arrange {
    /// The tracks that marked time is about. Lanes are marked afresh, and what
    /// was marked in lanes alone is not any more.
    pub(super) fn mark_on(&mut self, tracks: Option<Vec<usize>>) {
        self.lanes = tracks;
        self.curves.clear();
        self.strands.mark = None;
    }
    /// No time is marked on tracks any more.
    pub(super) fn unmark(&mut self) {
        self.range = None;
        self.lanes = None;
        self.curves.clear();
        if self.on == On::Time {
            self.on = On::Clips;
        }
    }
    /// Forget what the pointer holds.
    pub(super) fn let_go(&mut self) {
        self.held = None;
    }
    pub fn picked(&self, track: usize, clip: usize) -> bool {
        self.clips.binary_search(&(track, clip)).is_ok()
    }
    /// A track or folder is dragged to another place.
    pub fn carries_row(&self) -> bool {
        matches!(self.grab(), Some(Grab::Row(_)))
    }
    pub fn grab(&self) -> Option<Grab> {
        self.held.as_ref().map(|h| h.grab)
    }
    /// The frame drawn around clips while the pointer is held: frames and
    /// heights below the first row.
    pub fn band(&self) -> Option<(Spot, Spot)> {
        match self.held.as_ref()?.grab {
            Grab::Band(a, b) => Some(((a.0.min(b.0), a.1.min(b.1)), (a.0.max(b.0), a.1.max(b.1)))),
            _ => None,
        }
    }
    /// Height of everything above a row.
    pub fn above(&self, row: usize) -> f32 {
        self.heights.iter().take(row).sum()
    }
    /// Row at a height below the first one.
    pub fn row_at(&self, y: f32) -> Option<usize> {
        let mut top = 0.;
        self.heights
            .iter()
            .position(|h| {
                top += h;
                y < top
            })
            .filter(|_| y >= 0.)
    }
    /// Rows in view from `first` on.
    pub fn shown(&self, first: usize) -> usize {
        let mut left = self.room + 0.5;
        let rows = self.heights.iter().skip(first);
        rows.take_while(|h| {
            left -= **h;
            left >= 0.
        })
        .count()
    }
    /// The last first row that leaves no empty space below.
    pub(super) fn last(&self) -> usize {
        let mut left = self.room + 0.5;
        let rows = self.heights.iter().rev();
        let fit = rows
            .take_while(|h| {
                left -= **h;
                left >= 0.
            })
            .count();
        (self.heights.len() - fit).min(self.heights.len().saturating_sub(1))
    }
}
pub fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}
/// Lowest automatic row, which still shows a clip and its name.
const LOW: f32 = 34.;
/// Lowest and highest usual row height, against the automatic one.
pub(super) const ZOOM: (f32, f32) = (0.5, 4.);

impl Studio {
    // --------------------------------------------------------------- rows

    /// Work out the visible rows again. Called whenever the project or the
    /// window may have changed.
    pub(super) fn arrange_refresh(&mut self) {
        let s = &self.now.session;
        let a = &mut self.arrange;
        a.rows = if a.filter.is_empty() {
            s.outline(false)
        } else {
            let hit = |name: &str| name.to_lowercase().contains(&a.filter);
            let found = |i: usize| {
                let l = &s.tracks[i].lane;
                hit(&l.name)
                    || s.folder_path(l.folder)
                        .iter()
                        .any(|id| s.folder(*id).is_some_and(|f| hit(&f.name)))
            };
            let mut rows = s.outline(true);
            rows.retain(|l| match l.row {
                Row::Track(i) => found(i),
                Row::Folder(k) => {
                    let id = s.folders[k].id;
                    hit(&s.folders[k].name) || s.folder_tracks(id).any(found)
                }
            });
            rows
        };
        // For fingers a row has its name and its keys below each other.
        let roomy = crate::touch::room::on();
        let (least, low) = if roomy { (68., 34.) } else { (LOW, 22.) };
        let base = (a.room / if roomy { 4. } else { 6. }).max(least) * a.zoom;
        let high = |l: &Line| {
            let look = match l.row {
                Row::Track(i) => s.tracks[i].lane.look,
                Row::Folder(k) => s.folders[k].look,
            };
            (base * look.percent() as f32 / 100.).clamp(low, 640.)
        };
        a.own = a.rows.iter().map(high).collect();
        a.lanes_of.punch = self.panel.punch_in.zip(self.panel.punch_out);
        let below = |l: &Line| match l.row {
            Row::Track(i) => a.lanes_of.count(s, i) as f32 * takes::LANE,
            Row::Folder(_) => 0.,
        };
        let below: Vec<f32> = a.rows.iter().map(below).collect();
        a.heights = a.own.iter().zip(below).map(|(h, b)| h + b).collect();
        a.heights = a
            .strands
            .arrange(s, &a.rows, self.tempo.height(), &a.own, &a.heights);
        self.first = self.first.min(self.arrange.last());
    }
    pub(super) fn last_row(&self) -> usize {
        self.arrange.last()
    }
    /// Row of a track or folder. Inside a folded folder, that of the folder.
    pub(super) fn row_of(&self, row: Row) -> Option<usize> {
        let at = |r: Row| self.arrange.rows.iter().position(|l| l.row == r);
        at(row).or_else(|| {
            let s = &self.now.session;
            let id = match row {
                Row::Track(i) => s.tracks.get(i)?.lane.folder,
                Row::Folder(k) => s.folders.get(k)?.parent,
            };
            let mut path = s.folder_path(id);
            path.reverse();
            path.iter().find_map(|id| {
                let k = s.folders.iter().position(|f| f.id == *id)?;
                at(Row::Folder(k))
            })
        })
    }
    /// Scroll as little as possible to show a row.
    pub(super) fn reveal_row(&mut self, row: Row) {
        self.arrange_refresh();
        let Some(at) = self.row_of(row) else { return };
        if at <= self.first {
            self.first = at;
            self.arrange.strands.whole_row();
        }
        let a = &self.arrange;
        while self.first < at && self.first + a.shown(self.first) <= at {
            self.first += 1;
        }
    }
    /// Keep the selection on the same clips and tracks after a change, or let
    /// go of what is gone.
    pub(super) fn arrange_follow(&mut self, old: &Session) {
        use crate::audio::automation::Owner;
        self.remote_keep(old);
        self.time_follow(old);
        use std::sync::Arc;
        let s = &self.now.session;
        let same = |i: usize, k: usize| {
            let (a, b) = (&old.tracks[i], &s.tracks[k]);
            Arc::ptr_eq(&a.media, &b.media) && a.lane.name == b.lane.name
        };
        let still = old.tracks.len() == s.tracks.len()
            && (0..s.tracks.len()).all(|i| {
                Arc::ptr_eq(&old.tracks[i].media, &s.tracks[i].media)
                    || old.tracks[i].lane.name == s.tracks[i].lane.name
            });
        let track = |i: usize| -> Option<usize> {
            if still {
                return Some(i).filter(|i| *i < s.tracks.len());
            }
            if i >= old.tracks.len() {
                return None;
            }
            // Copies of a track look alike. The closest one is meant.
            (0..s.tracks.len())
                .filter(|k| same(i, *k))
                .min_by_key(|k| (k.abs_diff(i), *k))
        };
        // The same clip if there still is one, or else the one in its place.
        let mut used: Vec<(usize, usize)> = vec![];
        let mut clip = |(i, j): (usize, usize)| -> Option<(usize, usize)> {
            let c = old.tracks.get(i)?.lane.clips.get(j)?;
            let k = track(i)?;
            let clips = &s.tracks[k].lane.clips;
            let whole =
                |x: &session::Clip| (x.start, x.offset, x.len) == (c.start, c.offset, c.len);
            let same = (0..clips.len())
                .filter(|n| whole(&clips[*n]) && !used.contains(&(k, *n)))
                .min_by_key(|n| n.abs_diff(j));
            let like = |x: &session::Clip| {
                let edge = x.start == c.start || x.end() == c.end();
                !x.is_blank() && ((x.offset, x.len) == (c.offset, c.len) || edge)
            };
            let near = || clips.get(j).is_some_and(like).then_some(j);
            let found = (k, same.or_else(near)?);
            used.push(found);
            Some(found)
        };
        let mut clips: Vec<_> = vec![];
        for c in &self.arrange.clips {
            clips.extend(clip(*c));
        }
        clips.sort_unstable();
        clips.dedup();
        let list = |l: &[usize]| {
            let mut l: Vec<usize> = l.iter().filter_map(|i| track(*i)).collect();
            l.sort_unstable();
            l.dedup();
            l
        };
        let tracks = list(&self.arrange.tracks);
        let lanes = self.arrange.lanes.as_deref().map(list);
        let others = list(&self.midi.roll.tools.others);
        self.midi.roll.tools.others = others;
        if !still && self.live.armed.len() == old.tracks.len() {
            let mut armed = vec![false; s.tracks.len()];
            for (i, _) in self.live.armed.iter().enumerate().filter(|a| *a.1) {
                if let Some(k) = track(i) {
                    armed[k] = true;
                }
            }
            self.live.armed = armed;
        }
        if !still {
            let old = std::mem::take(&mut self.arrange.lanes_of.open);
            let mut open = vec![false; s.tracks.len()];
            for (i, _) in old.iter().enumerate().filter(|o| *o.1) {
                if let Some(k) = track(i) {
                    open[k] = true;
                }
            }
            self.arrange.lanes_of.open = open;
        }
        let mut curves = self.arrange.curves.clone();
        curves.retain_mut(|c| match &mut c.0 {
            Owner::Track(i) => track(*i).map(|k| *i = k).is_some(),
            Owner::Bus(id) => *id == 0 || s.routing.index(*id).is_some(),
            Owner::Clip(..) => false,
        });
        if !still {
            let to: Vec<_> = (0..old.tracks.len()).map(track).collect();
            self.strand_follow(&|i| to.get(i).copied().flatten());
        }
        let s = &self.now.session;
        let a = &mut self.arrange;
        a.clips = if clips.len() > 1 { clips } else { vec![] };
        a.tracks = if tracks.len() > 1 { tracks } else { vec![] };
        if lanes.as_ref().is_some_and(Vec::is_empty) {
            a.range = None;
        }
        a.lanes = lanes.filter(|l| !l.is_empty());
        a.curves = curves;
        if a.folder.is_some_and(|id| s.folder(id).is_none()) {
            a.folder = None;
        }
        if a.flag
            .is_some_and(|at| !s.cues.iter().any(|f| f.frame == at))
        {
            a.flag = None;
        }
    }

    // ---------------------------------------------------------- selection

    /// Selected clips in order. A track without clips has none.
    pub fn picked(&self) -> Vec<(usize, usize)> {
        if !self.arrange.clips.is_empty() {
            return self.arrange.clips.clone();
        }
        let here = (self.now.track, self.now.clip);
        let c = self.now.session.tracks.get(here.0);
        let real = c.and_then(|t| t.lane.clips.get(here.1));
        real.filter(|c| !c.is_blank())
            .map(|_| here)
            .into_iter()
            .collect()
    }
    /// More than the one clip that has always been selected.
    pub(super) fn grouped(&self) -> bool {
        let more = self.arrange.focus && self.arrange.on != On::Clips;
        more || self.arrange.clips.len() > 1 || self.lanes_only()
    }
    pub(super) fn pick_clips(&mut self, mut clips: Vec<(usize, usize)>) {
        clips.sort_unstable();
        clips.dedup();
        let here = (self.now.track, self.now.clip);
        // The piano roll goes from a slot to what is selected here.
        self.midi.sheet.slot = None;
        if let Some(first) = clips.first() {
            if !clips.contains(&here) {
                if first.0 != self.now.track {
                    self.finish_write();
                    self.envelope.mode = 0;
                }
                (self.now.track, self.now.clip) = *first;
            }
            self.arrange.on = On::Clips;
            self.arrange.folder = None;
            self.arrange.tracks.clear();
        }
        self.arrange.clips = if clips.len() > 1 { clips } else { vec![] };
    }
    pub(super) fn pick_none(&mut self) {
        let a = &mut self.arrange;
        a.clips.clear();
        a.tracks.clear();
        a.unmark();
        a.flag = None;
        a.on = On::Clips;
    }
    /// Clips that touch a stretch of time on some rows.
    pub(super) fn clips_within(
        &self,
        (a, b): (u64, u64),
        tracks: impl Fn(usize) -> bool,
    ) -> Vec<(usize, usize)> {
        let all = self.now.session.tracks.iter().enumerate();
        all.filter(|(i, _)| tracks(*i))
            .flat_map(|(i, t)| {
                let clips = t.lane.clips.iter().enumerate();
                clips
                    .filter(|(_, c)| !c.is_blank() && c.start < b && c.end() > a)
                    .map(move |(j, _)| (i, j))
            })
            .collect()
    }
    /// Tracks in view between two rows.
    pub(super) fn tracks_between(&self, a: usize, b: usize) -> Vec<usize> {
        let (a, b) = (a.min(b), a.max(b));
        let s = &self.now.session;
        let mut out = vec![];
        for l in self.arrange.rows.iter().take(b + 1).skip(a) {
            match l.row {
                Row::Track(i) => out.push(i),
                // A folded folder stands for what is in it.
                Row::Folder(k) if s.folders[k].folded && self.arrange.filter.is_empty() => {
                    out.extend(s.folder_tracks(s.folders[k].id))
                }
                // One that is open, too, unless its tracks are meant as well.
                Row::Folder(k) if a == b => out.extend(s.folder_tracks(s.folders[k].id)),
                Row::Folder(_) => {}
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }
    /// Tracks in view, with those of folded folders.
    pub(super) fn tracks_shown(&self) -> Vec<usize> {
        self.tracks_between(0, self.arrange.rows.len())
    }
    fn track_line(&self) -> Vec<usize> {
        let rows = self.arrange.rows.iter();
        rows.filter_map(|l| match l.row {
            Row::Track(i) => Some(i),
            _ => None,
        })
        .collect()
    }
    /// The step that editing with keys goes by: a sixteenth, or a millisecond.
    fn step_frames(&self, at: u64, fine: bool) -> u64 {
        if fine {
            return RATE as u64 / 1000;
        }
        self.now.session.stretch_of(at, self.snap_beats(at)).round() as u64
    }
    pub(super) fn editable(&self) -> Result<()> {
        ensure!(!self.live.running, "Stop the performance before editing");
        ensure!(!self.capturing(), commands::TAKING);
        Ok(())
    }
    /// The pointer holds a part of the song, or a hand is written to a curve.
    /// Both know the song as it was, so nobody else changes its time meanwhile.
    pub(super) fn holding(&self) -> bool {
        self.drag.is_some()
            || self.inspector.spread.holding()
            || self.arrange.held.is_some()
            || self.arrange.strands.held.is_some()
            || self.envelope_writing()
            || self.hosted_held()
    }
    /// One undoable change, with a name for the history.
    pub(super) fn arrange_change<T>(
        &mut self,
        label: &str,
        edit: impl FnOnce(&mut Session) -> Result<T>,
    ) -> Result<T> {
        let out = self.arrange_mark(label, edit)?;
        self.rebuild()?;
        self.status = format!("{label}   •   Ctrl+Z to undo");
        Ok(out)
    }
    /// The same for changes that cannot be heard, such as names and colours.
    /// The engine is left alone.
    pub(super) fn arrange_mark<T>(
        &mut self,
        label: &str,
        edit: impl FnOnce(&mut Session) -> Result<T>,
    ) -> Result<T> {
        self.editable()?;
        self.release()?;
        self.finish_write();
        let mut next = self.now.clone();
        next.session.use_phrases_everywhere()?;
        let out = edit(&mut next.session)?;
        // Notes that are somewhere else keep their beats at the tempo there.
        next.session.conform()?;
        next.session.settle_folders();
        next.session.check_whole()?;
        next.track = next.track.min(next.session.tracks.len().saturating_sub(1));
        let clips = next.session.tracks.get(next.track);
        let clips = clips.map_or(1, |t| t.lane.clips.len());
        next.clip = next.clip.min(clips.saturating_sub(1));
        let whole = self.span >= self.now.session.end();
        let base = std::mem::replace(&mut self.now, next);
        self.saying = Some(label.into());
        self.commit(base);
        self.saying = None;
        if whole {
            // The whole song stays in view, longer or shorter.
            self.start = 0;
            self.span = self.song();
        }
        self.arrange_refresh();
        self.status = format!("{label}   •   Ctrl+Z to undo");
        Ok(out)
    }
    /// Frames of the song, or of an empty stretch to begin on.
    pub(super) fn song(&self) -> u64 {
        match self.now.session.end() {
            0 | 1 => RATE as u64 * 16,
            end => end,
        }
    }

    // --------------------------------------------------------------- keys

    pub fn arrange_do(&mut self, k: Key) -> Result<()> {
        match k {
            Key::Copy => self.arrange_copy(),
            Key::Cut => {
                self.editable()?;
                self.arrange_copy()?;
                self.arrange_delete("Cut")
            }
            Key::Paste => self.arrange_paste(false),
            Key::PasteTime => self.arrange_paste(true),
            Key::All => {
                self.release()?;
                let rows = self.arrange.rows.len();
                let shown = self.tracks_between(0, rows);
                let all = self.clips_within((0, u64::MAX), |i| shown.contains(&i));
                ensure!(!all.is_empty(), "There are no clips yet");
                self.status = format!("{} selected", count(all.len(), "clip"));
                self.pick_clips(all);
                Ok(())
            }
            Key::InRange => {
                let range = self.marked()?;
                let lanes = self.arrange.lanes.clone();
                let on = |i| lanes.as_ref().is_none_or(|l| l.contains(&i));
                let all = self.clips_within(range, on);
                ensure!(!all.is_empty(), "No clips in the marked time");
                self.status = format!("{} selected", count(all.len(), "clip"));
                self.pick_clips(all);
                Ok(())
            }
            Key::Escape => {
                if self.arrange_cancel() {
                    self.status = "Cancelled. Nothing changed".into();
                } else {
                    self.pick_none();
                    self.arrange.folder = None;
                    self.status = "Nothing marked".into();
                }
                Ok(())
            }
            Key::Nudge(d) | Key::NudgeFine(d) => {
                let clips = self.picked();
                let (from, _) = self
                    .now
                    .session
                    .clip_span(&clips)
                    .context("Select a clip first")?;
                let fine = matches!(k, Key::NudgeFine(_));
                let step = self.step_frames(if d < 0 { from.max(1) - 1 } else { from }, fine);
                // The first step of a loose clip goes to the grid.
                let to = match fine || !self.snap {
                    true => from as i64 + d as i64 * step as i64,
                    false => self.snap_beside(from, d) as i64,
                };
                let dt = to.max(0) - from as i64;
                ensure!(dt != 0, "Already at the start");
                let words = if d < 0 { "earlier" } else { "later" };
                let label = format!("Move {} {words}", count(clips.len(), "clip"));
                self.arrange_change(&label, |s| s.move_clips_along(&clips, dt, Some, false))?;
                Ok(())
            }
            Key::Carry(d) => {
                let clips = self.picked();
                ensure!(!clips.is_empty(), "Select a clip first");
                let line = self.track_line();
                let to = |i: usize| {
                    let at = line.iter().position(|t| *t == i)?;
                    line.get(usize::try_from(at as i64 + d as i64).ok()?)
                        .copied()
                };
                self.carry_clips(&clips, 0, to, None)
            }
            Key::Track(d) => self.step_row(d, false),
            Key::MoreTracks(d) => self.step_row(d, true),
            Key::Clip(d) => {
                if self.block_step(d, false)? {
                    return Ok(());
                }
                self.arrange.clips.clear();
                self.arrange.on = On::Clips;
                self.step_clip(d)
            }
            Key::MoreClips(d) => {
                if self.block_step(d, true)? {
                    return Ok(());
                }
                let mut clips = self.picked();
                self.step_clip(d)?;
                clips.push((self.now.track, self.now.clip));
                self.status = format!("{} selected", count(clips.len(), "clip"));
                self.pick_clips(clips);
                Ok(())
            }
            Key::Cursor(d) => {
                let to = self.beside(self.cursor, d);
                self.locate(to)?;
                self.show_frame(to);
                self.status = "Playhead moved".into();
                Ok(())
            }
            Key::Range(d) => {
                // One end follows the playhead, the other stays.
                let (a, b) = self.arrange.range.unwrap_or((self.cursor, self.cursor));
                let other = if self.cursor == a { b } else { a };
                let to = self.beside(self.cursor, d);
                self.cursor = to;
                self.show_frame(to);
                let range = (to.min(other), to.max(other));
                self.arrange.range = Some(range).filter(|r| r.0 < r.1);
                self.arrange.on = On::Time;
                self.say_range();
                Ok(())
            }
            Key::RangeOfClips => {
                let clips = self.picked();
                let span = self.now.session.clip_span(&clips);
                self.arrange.range = Some(span.context("Select a clip first")?);
                self.arrange.mark_on(None);
                self.arrange.on = On::Time;
                self.say_range();
                Ok(())
            }
            Key::LoopRange => self.loop_range(),
            Key::InsertTime if self.lanes_only() => {
                self.lane_time("Insert time in lanes", Time::Insert)
            }
            Key::DeleteTime if self.lanes_only() => {
                self.lane_time("Delete time in lanes", Time::Delete)
            }
            Key::DuplicateTime if self.lanes_only() => {
                self.lane_time("Duplicate time in lanes", Time::Again(1))
            }
            Key::InsertTime => {
                let (a, b) = self.marked()?;
                let lanes = self.arrange.lanes.clone();
                let beside = self.curves_apart();
                self.arrange_change("Insert silence", |s| {
                    s.insert_range(a, b - a, lanes.as_deref())?;
                    s.time_curves((a, b), Time::Insert, &beside)
                })?;
                Ok(())
            }
            Key::DeleteTime => {
                let range = self.marked()?;
                let lanes = self.arrange.lanes.clone();
                let beside = self.curves_apart();
                self.arrange_change("Delete time", |s| {
                    s.delete_range(range, lanes.as_deref())?;
                    s.time_curves(range, Time::Delete, &beside)
                })?;
                self.arrange.range = None;
                self.arrange.on = On::Clips;
                self.cursor = range.0.min(self.now.session.end());
                Ok(())
            }
            Key::DuplicateTime => {
                let (a, b) = self.marked()?;
                let lanes = self.arrange.lanes.clone();
                let beside = self.curves_apart();
                self.arrange_change("Duplicate time", |s| {
                    s.duplicate_range((a, b), lanes.as_deref())?;
                    s.time_curves((a, b), Time::Again(1), &beside)
                })?;
                let s = &self.now.session;
                // As many beats, which is another time under a tempo curve.
                let end = match s.tempo.is_default() {
                    true => b + b - a,
                    false => s.ahead(b, s.quarters(a, b)),
                };
                self.arrange.range = Some((b, end));
                Ok(())
            }
            Key::MuteClips => {
                let clips = self.picked();
                ensure!(!clips.is_empty(), "Select a clip first");
                let s = &self.now.session;
                let on = clips.iter().any(|c| !s.tracks[c.0].lane.clips[c.1].silent);
                let word = if on { "Mute" } else { "Unmute" };
                let label = format!("{word} {}", count(clips.len(), "clip"));
                self.arrange_change(&label, |s| {
                    for (i, j) in clips {
                        s.tracks[i].lane.clips[j].silent = on;
                    }
                    Ok(())
                })
            }
            Key::Name => {
                let clips = self.picked();
                let c = *clips.first().context("Select a clip first")?;
                let name = self.now.session.tracks[c.0].lane.clips[c.1].cue();
                let name = name.name.clone();
                let title = match clips.len() {
                    1 => "Name of this clip".into(),
                    n => format!("Name of {n} clips"),
                };
                self.enter(
                    entry::What::Clips,
                    &title,
                    name,
                    "Empty shows the track's name",
                );
                Ok(())
            }
            Key::Color(d) => {
                let clips = self.picked();
                let c = *clips.first().context("Select a clip first")?;
                let most = session::launcher::MAX_COLOR as i32 + 1;
                let now = self.now.session.tracks[c.0].lane.clips[c.1].cue().color;
                let next = (now as i32 + d).rem_euclid(most) as u8;
                self.arrange_mark("Clip color", |s| {
                    for (i, j) in clips {
                        s.tracks[i].lane.clips[j].set_cue(|c| c.color = next);
                    }
                    Ok(())
                })
            }
            Key::Open => {
                ensure!(!self.picked().is_empty(), "Select a clip first");
                self.action(Tab(Tab::Notes))?;
                self.arrange.focus = false;
                Ok(())
            }
        }
    }
    /// Why a key cannot do anything now, as the action itself would say.
    pub(super) fn arrange_refusal(&self, k: Key) -> Option<&'static str> {
        let reads = matches!(
            k,
            Key::Copy
                | Key::All
                | Key::InRange
                | Key::Escape
                | Key::Track(_)
                | Key::MoreTracks(_)
                | Key::Range(_)
                | Key::RangeOfClips
                | Key::Open
                | Key::Name
        );
        if self.live.running && !reads {
            return Some(commands::LIVE);
        }
        if self.capturing() && !matches!(k, Key::Escape) {
            return Some(commands::TAKING);
        }
        let none = self.picked().is_empty();
        match k {
            _ if self.now.session.tracks.is_empty() && k != Key::Escape && k != Key::Paste => {
                Some(commands::NO_TRACKS)
            }
            Key::InsertTime | Key::DeleteTime | Key::DuplicateTime if self.lanes_only() => {
                self.strand_refusal(strands::Key::Delete)
            }
            Key::InRange if self.lanes_only() => Some(super::tools::NO_CLIPS),
            Key::InRange | Key::InsertTime | Key::DeleteTime | Key::DuplicateTime
                if self.arrange.range.is_none() =>
            {
                Some("Mark some time on the ruler first")
            }
            Key::LoopRange
                if self.arrange.range.is_none() && self.arrange.cycle.is_none() && none =>
            {
                Some("Mark some time on the ruler first")
            }
            Key::Nudge(_)
            | Key::NudgeFine(_)
            | Key::Carry(_)
            | Key::RangeOfClips
            | Key::MuteClips
            | Key::Name
            | Key::Color(_)
            | Key::Open
                if none =>
            {
                Some("Select a clip first")
            }
            Key::Paste if self.shelf.copied.is_none() => Some("Copy something first"),
            Key::PasteTime if !matches!(self.shelf.copied, Some((_, Copied::Time(_)))) => {
                Some("Copy a stretch of time first")
            }
            _ => None,
        }
    }
    /// Why the selection cannot be split.
    pub(super) fn split_refusal(&self) -> Option<&'static str> {
        if self.lanes_only() {
            return self.strand_refusal(strands::Key::Delete);
        }
        let s = &self.now.session;
        let cut = |clips: &[(usize, usize)], at: u64| {
            clips.iter().any(|&(i, j)| {
                let c = &s.tracks[i].lane.clips[j];
                !c.is_blank() && c.start < at && at < c.end()
            })
        };
        let some = match (self.arrange.on, self.arrange.range) {
            (On::Time, Some((a, b))) => {
                let lanes = self.arrange.lanes.as_ref();
                let on = |i| lanes.is_none_or(|l| l.contains(&i));
                let clips = self.clips_within((a, b), on);
                cut(&clips, a) || cut(&clips, b) || !self.curves_beside().is_empty()
            }
            (On::Tracks, _) => {
                let (tracks, _) = self.chosen();
                let at = self.cursor;
                cut(
                    &self.clips_within((at, at + 1), |i| tracks.contains(&i)),
                    at,
                )
            }
            _ => cut(&self.picked(), self.cursor),
        };
        (!some).then_some("Move the playhead inside a selected clip")
    }
    fn marked(&self) -> Result<(u64, u64)> {
        self.arrange
            .range
            .context("Mark some time on the ruler first")
    }
    pub(super) fn say_range(&mut self) {
        let Some((a, b)) = self.arrange.range else {
            self.status = "No time marked".into();
            return;
        };
        let what = match &self.arrange.lanes {
            None => "all tracks".into(),
            Some(l) => count(l.len(), "track"),
        };
        let what = match self.arrange.curves.len() {
            0 => what,
            n => format!("{what} and {}", count(n, "lane")),
        };
        let secs = (b - a) as f64 / RATE as f64;
        self.status =
            format!("{secs:.2} s marked on {what}   •   P loops it, Shift+Delete takes it out");
    }
    fn beside(&self, at: u64, d: i32) -> u64 {
        let step = self.step_frames(if d < 0 { at.max(1) - 1 } else { at }, false);
        let to = (at as i64 + d as i64 * step as i64).max(0) as f64;
        let to = if self.snap { self.grid(to) } else { to as u64 };
        to.min(self.now.session.end())
    }
    /// Scroll as little as possible to show a frame.
    pub(super) fn show_frame(&mut self, at: u64) {
        let last = self.song().saturating_sub(self.span);
        if at < self.start {
            self.start = at.min(last);
        } else if at > self.start + self.span {
            self.start = (at - self.span + self.span / 8).min(last);
        }
    }
    /// Move the playhead, and go on playing from there.
    pub(super) fn locate(&mut self, frame: u64) -> Result<()> {
        self.release()?;
        self.finish_write();
        ensure!(!self.live.running, "Stop the performance first");
        ensure!(!self.capturing(), commands::TAKING);
        let play = self.play.is_some();
        self.pause()?;
        self.cursor = frame.min(self.now.session.end());
        if play {
            self.start_playing()?;
        }
        Ok(())
    }
    fn loop_range(&mut self) -> Result<()> {
        self.editable()?;
        let clips = self.picked();
        let want = self
            .arrange
            .range
            .or_else(|| self.now.session.clip_span(&clips));
        // Asked again, the whole song repeats.
        let want = want.filter(|r| self.arrange.cycle != Some(*r));
        if let Some((a, b)) = want {
            ensure!(b - a >= 256, "Mark a longer stretch to loop");
            self.arrange.cycle = want;
            self.looping = true;
            self.status = "Loops the marked time   •   P again loops the song".into();
        } else {
            self.arrange.cycle = None;
            self.status = "Loops the whole song".into();
        }
        self.rebuild()
    }
    fn arrange_copy(&mut self) -> Result<()> {
        if self.lanes_only() {
            return self.strand_key(strands::Key::Copy);
        }
        ensure!(!self.now.session.tracks.is_empty(), commands::NO_TRACKS);
        if self.arrange.on == On::Tracks {
            return self.copy_tracks();
        }
        if let (On::Time, Some(range)) = (self.arrange.on, self.arrange.range) {
            let lanes = self.arrange.lanes.as_deref();
            let beside = self.curves_apart();
            let piece = self.now.session.copy_marked(range, lanes, &beside)?;
            self.status = format!(
                "{:.2} s of {} copied",
                piece.len as f64 / RATE as f64,
                count(piece.lanes.len(), "track")
            );
            self.copied_from_here(Copied::Time(Box::new(piece)));
            return Ok(());
        }
        let clips = self.picked();
        let lifted = self.now.session.lift_clips(&clips)?;
        self.status = format!("{} copied", count(clips.len(), "clip"));
        self.copied_from_here(Copied::Clips(lifted));
        Ok(())
    }
    pub(super) fn copied_from_here(&mut self, what: Copied) {
        self.shelf.copied = Some((self.key, what));
    }
    /// Delete what is selected and leave its place empty.
    pub(super) fn arrange_delete(&mut self, word: &str) -> Result<()> {
        if self.lanes_only() {
            return self.lane_time(&format!("{word} marked automation"), Time::Clear);
        }
        if self.arrange.on == On::Tracks {
            return self.delete_tracks();
        }
        if let (On::Time, Some(range)) = (self.arrange.on, self.arrange.range) {
            let lanes = self.arrange.lanes.clone();
            let beside = self.curves_beside();
            return self.arrange_change(&format!("{word} marked time"), |s| {
                let clips = s.clear_range_along(range, lanes.as_deref())?;
                let curves = s.time_curves(range, Time::Clear, &beside)?;
                ensure!(clips || curves, "Nothing in the marked time");
                Ok(())
            });
        }
        let clips = self.picked();
        ensure!(!clips.is_empty(), "Select a clip first");
        let label = format!("{word} {}", count(clips.len(), "clip"));
        let last = clips[0];
        self.arrange_change(&label, |s| s.delete_clips_along(&clips))?;
        self.arrange.clips.clear();
        self.now.track = last.0;
        let left = self.now.session.tracks[last.0].lane.clips.len();
        self.now.clip = last.1.min(left - 1);
        Ok(())
    }
    /// Repeat what is selected right after itself.
    pub(super) fn arrange_duplicate(&mut self) -> Result<()> {
        if self.lanes_only() {
            return self.strand_key(strands::Key::Duplicate);
        }
        if self.arrange.on == On::Tracks {
            return self.duplicate_tracks();
        }
        if let (On::Time, Some((a, b))) = (self.arrange.on, self.arrange.range) {
            // Over what is there. "Duplicate time" moves the rest back.
            let lanes = self.arrange.lanes.clone();
            let beside = self.curves_apart();
            self.arrange_change("Duplicate marked clips", |s| {
                let mut piece = s.copy_marked((a, b), lanes.as_deref(), &beside)?;
                piece.whole = false;
                let to: Vec<usize> = piece.lanes.iter().map(|l| l.index).collect();
                s.paste_range(&piece, b, &to)
            })?;
            self.arrange.range = Some((b, b + b - a));
            return Ok(());
        }
        let clips = self.picked();
        let (a, b) = self
            .now
            .session
            .clip_span(&clips)
            .context("Select a clip first")?;
        let label = format!("Duplicate {}", count(clips.len(), "clip"));
        let dt = (b - a) as i64;
        let new = self.arrange_change(&label, |s| s.copy_clips_along(&clips, dt, Some, false))?;
        self.pick_new(new);
        Ok(())
    }
    /// Cut every selected clip under the playhead, or at both ends of the
    /// marked time.
    pub(super) fn arrange_split(&mut self) -> Result<()> {
        if self.lanes_only() {
            return self.lane_time("Cut lanes at marked time", Time::Cut);
        }
        let (clips, places) = match (self.arrange.on, self.arrange.range) {
            (On::Time, Some((a, b))) => {
                let lanes = self.arrange.lanes.clone();
                let on = |i| lanes.as_ref().is_none_or(|l| l.contains(&i));
                (self.clips_within((a, b), on), vec![a, b])
            }
            (On::Tracks, _) => {
                let (tracks, _) = self.chosen();
                let at = self.cursor;
                let on = |i| tracks.contains(&i);
                (self.clips_within((at, at + 1), on), vec![at])
            }
            _ => (self.picked(), vec![self.cursor]),
        };
        let mut cuts = 0;
        let marked = self.arrange.range.filter(|_| self.arrange.on == On::Time);
        let beside = marked.map_or(vec![], |_| self.curves_beside());
        let new = self.arrange_change("Split clips", |s| {
            let mut clips = clips;
            for at in places {
                let (next, n) = s.split_clips_along(&clips, at)?;
                (clips, cuts) = (next, cuts + n);
            }
            let curves = match marked {
                Some(range) => s.time_curves(range, Time::Cut, &beside)?,
                None => false,
            };
            ensure!(
                cuts > 0 || curves,
                "Move the playhead inside a selected clip"
            );
            Ok(clips)
        })?;
        if self.arrange.on == On::Clips {
            self.pick_new(new);
        }
        Ok(())
    }
    pub(super) fn pick_new(&mut self, clips: Vec<(usize, usize)>) {
        if let Some(first) = clips.first() {
            (self.now.track, self.now.clip) = *first;
        }
        self.pick_clips(clips);
        let end = self.now.session.clip_span(&self.picked());
        if let Some((a, _)) = end {
            self.show_frame(a);
        }
    }
    /// Move or copy clips to other tracks, with their audio.
    fn carry_clips(
        &mut self,
        clips: &[(usize, usize)],
        dt: i64,
        to: impl Fn(usize) -> Option<usize>,
        // Linked copies or not. None moves them.
        copy: Option<bool>,
    ) -> Result<()> {
        let word = if copy.is_some() { "Copy" } else { "Move" };
        let label = format!("{word} {}", count(clips.len(), "clip"));
        let new = self.arrange_change(&label, |s| match copy {
            Some(linked) => s.copy_clips_along(clips, dt, to, linked),
            None => s.move_clips_along(clips, dt, to, false),
        })?;
        self.pick_new(new);
        self.reveal_row(Row::Track(self.now.track));
        Ok(())
    }
    fn arrange_paste(&mut self, insert: bool) -> Result<()> {
        let (home, what) = self.shelf.copied.clone().context("Copy something first")?;
        let home = home == self.key;
        let at = self.cursor;
        match what {
            Copied::Tracks(t) => {
                ensure!(!insert, "Copy a stretch of time first");
                self.paste_tracks(&t, home)
            }
            Copied::Devices(list) => {
                ensure!(!insert, "Copy a stretch of time first");
                self.paste_devices(&list, home)
            }
            Copied::Nested(_) => {
                ensure!(!insert, "Copy a stretch of time first");
                self.nest_paste()
            }
            Copied::Clips(c) => {
                ensure!(!insert, "Copy a stretch of time first");
                let track = self.now.track;
                let n: usize = c.lanes.iter().map(|l| l.2.len()).sum();
                let label = format!("Paste {}", count(n, "clip"));
                let new = self.arrange_change(&label, |s| s.drop_clips(&c, at, track))?;
                self.pick_new(new);
                self.reveal_row(Row::Track(self.now.track));
                Ok(())
            }
            Copied::Time(mut piece) => {
                let count = self.now.session.tracks.len();
                // Everything goes back to where it was, if that is here.
                let whole = piece.whole && home && piece.lanes.iter().all(|l| l.index < count);
                let first = piece.lanes[0].index;
                let top = self.now.track;
                let to: Vec<usize> = piece
                    .lanes
                    .iter()
                    .map(|l| match whole {
                        true => l.index,
                        false => top + l.index - first,
                    })
                    .collect();
                if !whole {
                    piece.whole = false;
                }
                let label = if insert {
                    "Insert copied time"
                } else {
                    "Paste time"
                };
                self.arrange_change(label, |s| {
                    // Tracks that are missing here, or play something else, are
                    // added with their instruments.
                    let mut to = to;
                    for (l, i) in piece.lanes.iter().zip(&mut to) {
                        if !s.fits(*i, &l.track) {
                            let one = l.track.clone();
                            let empty = Clips {
                                lanes: vec![(0, one, vec![])],
                                len: 0,
                                along: vec![],
                            };
                            s.drop_clips(&empty, 0, usize::MAX)?;
                            *i = s.tracks.len() - 1;
                        }
                    }
                    if insert {
                        let scope = (!whole).then_some(&to[..]);
                        s.insert_range(at.min(s.end()), piece.len, scope)?;
                        s.insert_beside(&piece, at, &to)?;
                    }
                    s.paste_range(&piece, at, &to)
                })?;
                self.arrange.range = Some((at, at + piece.len));
                self.arrange.on = On::Time;
                Ok(())
            }
        }
    }
    pub(super) fn arrange_name(&mut self, name: &str) -> Result<()> {
        let clips = self.picked();
        ensure!(!clips.is_empty(), "Select a clip first");
        self.arrange_mark("Rename clip", |s| {
            for (i, j) in clips {
                s.tracks[i].lane.clips[j].set_cue(|c| c.name = name.into());
            }
            Ok(())
        })
    }

    // ------------------------------------------------------------ markers

    pub fn flag_add(&mut self) -> Result<()> {
        let at = self.cursor;
        let taken = self.now.session.cues.iter().any(|f| f.frame == at);
        ensure!(!taken, "There is a marker already");
        let n = self.now.session.cues.len() + 1;
        self.arrange_mark("Add marker", |s| s.add_flag(at, &format!("Marker {n}")))?;
        self.arrange.flag = Some(at);
        Ok(())
    }
    /// The same with a name of its own, for controllers.
    pub(super) fn flag_put(&mut self, name: &str) -> Result<()> {
        ensure!(!self.holding(), "Let go of the pointer first");
        self.flag_add()?;
        let at = self.cursor;
        let flag = self.now.session.cues.iter_mut().find(|f| f.frame == at);
        if let Some(f) = flag.filter(|_| !name.is_empty()) {
            // Still the one step to undo.
            f.name = name.chars().take(80).collect();
        }
        Ok(())
    }
    /// Go to the marker after the playhead, or the one before.
    pub fn flag_step(&mut self, d: i32) -> Result<()> {
        let at = self.cursor;
        let all = &self.now.session.cues;
        let to = match d > 0 {
            true => all.iter().find(|f| f.frame > at),
            // While playing, a moment behind a marker still counts as at it.
            false => {
                let slack = if self.play.is_some() {
                    RATE as u64 / 2
                } else {
                    0
                };
                all.iter().rev().find(|f| f.frame + slack < at)
            }
        };
        let words = if d > 0 {
            "No later marker"
        } else {
            "No earlier marker"
        };
        let f = to.context(words)?.clone();
        self.flag_go(&f)
    }
    pub(super) fn flag_go(&mut self, f: &session::range::Flag) -> Result<()> {
        self.locate(f.frame)?;
        self.arrange.flag = Some(f.frame);
        let last = self.song().saturating_sub(self.span);
        if !(self.start..self.start + self.span).contains(&f.frame) {
            self.start = f.frame.saturating_sub(self.span / 8).min(last);
        }
        self.status = format!("Playhead at {}", f.name);
        Ok(())
    }
    /// The marker with the focus, or else the last one before the playhead.
    pub(super) fn flag_here(&self) -> Option<usize> {
        let all = &self.now.session.cues;
        let own = self.arrange.flag;
        let named = own.and_then(|at| all.iter().position(|f| f.frame == at));
        named.or_else(|| {
            all.partition_point(|f| f.frame <= self.cursor)
                .checked_sub(1)
        })
    }
    pub fn flag_rename(&mut self) -> Result<()> {
        let i = self.flag_here().context("Add a marker first")?;
        let f = self.now.session.cues[i].clone();
        self.enter(
            entry::What::Flag(f.frame),
            "Name of this marker",
            f.name,
            "",
        );
        Ok(())
    }
    pub(super) fn flag_name(&mut self, at: u64, name: &str) -> Result<()> {
        ensure!(!name.is_empty(), "Type a name first");
        self.arrange_mark("Rename marker", |s| {
            let f = s.cues.iter_mut().find(|f| f.frame == at);
            f.context("This marker is gone")?.name = name.into();
            Ok(())
        })
    }
    pub fn flag_remove(&mut self) -> Result<()> {
        let i = self.flag_here().context("Add a marker first")?;
        self.arrange_mark("Remove marker", |s| {
            s.cues.remove(i);
            Ok(())
        })
    }
    /// Bring the marker with the focus to the playhead.
    pub fn flag_move(&mut self) -> Result<()> {
        let i = self.flag_here().context("Add a marker first")?;
        let at = self.cursor;
        self.arrange_mark("Move marker", |s| s.move_flag(i, at))?;
        self.arrange.flag = Some(at);
        Ok(())
    }

    // ------------------------------------------------------------ pointer

    pub(super) fn field(&self) -> Option<Hit> {
        let field = Action::Arrange(Part::Field);
        self.hits.iter().find(|h| h.action == field).copied()
    }
    /// Frame and height below the first row, also outside the lanes.
    pub(super) fn spot(&self, x: f32, y: f32) -> Spot {
        let h = match self.field().or(self.ruler()) {
            Some(h) => h,
            None => return (self.cursor as f64, 0.),
        };
        let t = self.start as f64 + ((x - h.x) / h.w.max(1.)) as f64 * self.span as f64;
        let top = self.field().map_or(0., |f| y - f.y);
        let above = self.arrange.above(self.first) + self.arrange.strands.inside(self.first);
        (t.max(0.), top + above)
    }
    /// A press on a clip. True if the drag that follows is about clips.
    pub(super) fn arrange_press_clip(&mut self, a: Action, i: usize, j: usize) -> bool {
        let mods = self.midi.roll.mods;
        // The one clip that is always selected counts once it was meant, and
        // several do while they are on the piano roll.
        let several = !self.arrange.clips.is_empty();
        let meant = (self.arrange.focus || several) && self.arrange.on == On::Clips;
        self.arrange.focus = true;
        self.arrange.lanes_of.focus = false;
        self.arrange.strands.focus = false;
        self.midi.sheet.slot = None;
        (self.arrange.group, self.arrange.whole) = (None, None);
        let whole = matches!(a, Clip(..));
        self.arrange.folder = None;
        if whole && mods.shift && !mods.ctrl && (i, j) != (self.now.track, self.now.clip) {
            // Everything between the last clip and this one.
            let (k, l) = (self.now.track, self.now.clip);
            let tracks = &self.now.session.tracks;
            let from = tracks.get(k).and_then(|t| t.lane.clips.get(l));
            let to = &tracks[i].lane.clips[j];
            let (a, b) = from.map_or((to.start, to.end()), |c| {
                (c.start.min(to.start), c.end().max(to.end()))
            });
            let rows = (self.row_of(Row::Track(k)), self.row_of(Row::Track(i)));
            let between = match rows {
                (Some(a), Some(b)) => self.tracks_between(a, b),
                _ => vec![i],
            };
            let mut clips = self.clips_within((a, b), |t| between.contains(&t));
            clips.extend(self.arrange.clips.iter().copied());
            if i == k {
                // The editor below consolidates the same clips.
                self.wave_extend(j);
            }
            self.status = format!("{} selected", count(clips.len(), "clip"));
            self.pick_clips(clips);
            return false;
        }
        self.wave.extent = None;
        if self.now.track != i {
            self.finish_write();
            self.envelope.mode = 0;
        }
        let picked = self.arrange.picked(i, j);
        let edge = matches!(a, Left(..) | Right(..));
        let adds = whole && mods.ctrl && !mods.alt;
        let kept = (whole || edge) && picked || adds;
        self.arrange.toggled = (adds && picked).then_some((i, j));
        if adds && !picked {
            let mut clips = if meant { self.picked() } else { vec![] };
            clips.push((i, j));
            self.arrange.clips.clear();
            self.pick_clips(clips);
        }
        if !kept {
            self.arrange.clips.clear();
        }
        self.arrange.on = On::Clips;
        self.arrange.tracks.clear();
        (self.now.track, self.now.clip) = (i, j);
        self.arrange.ghost = None;
        true
    }
    /// Clips follow the pointer: along their own tracks at once, to others and
    /// as copies when they are let go.
    pub(super) fn arrange_drag(&mut self, x: f32, y: f32) {
        self.arrange.pointer = (x, y);
        if self.drag.as_ref().is_some_and(|d| !d.changed) {
            // Clips of notes cover each other as they will once they are there.
            if let Err(e) = self.now.session.use_phrases_everywhere() {
                self.status = format!("{e:#}");
            }
        }
        let Some(d) = &self.drag else { return };
        let Clip(i, j) = d.hit.action else { return };
        let base = &d.base;
        let c = &base.session.tracks[i].lane.clips[j];
        let from = self.arrange.held.as_ref().map(|h| h.spot);
        let to = self.spot(x, y);
        let dt = to.0 - from.map_or(to.0, |f| f.0);
        let clips = match self.arrange.clips.contains(&(i, j)) {
            true => self.arrange.clips.clone(),
            false => vec![(i, j)],
        };
        let (first, last) = base.session.clip_span(&clips).unwrap_or((c.start, c.end()));
        let start = self.snap_from(c.start, (c.start as f64 + dt).max(0.)) as i64;
        let dt = (start - c.start as i64)
            .max(-(first as i64))
            .min((MAX_FRAMES - last) as i64);
        // Down or up by as many tracks as the pointer has passed.
        let line = self.track_line();
        let at = |i: usize| line.iter().position(|t| *t == i);
        let row = self.arrange.row_at(to.1).and_then(|r| {
            let near = self.arrange.rows[..=r].iter().rev();
            let mut tracks = near.filter_map(|l| match l.row {
                Row::Track(i) => Some(i),
                _ => None,
            });
            at(tracks.next()?)
        });
        let mut dy = match (row, at(i), self.field()) {
            (Some(b), Some(a), Some(_)) => b as i64 - a as i64,
            _ => 0,
        };
        let places: Vec<i64> = clips
            .iter()
            .filter_map(|c| at(c.0))
            .map(|p| p as i64)
            .collect();
        let (low, high) = (places.iter().min(), places.iter().max());
        if let (Some(low), Some(high)) = (low, high) {
            dy = dy.clamp(-low, line.len() as i64 - 1 - high);
        }
        if self.arrange.whole.is_some() {
            // What a folder holds stays on its tracks.
            dy = 0;
        }
        let copy = self.midi.roll.mods.ctrl;
        let linked = copy && self.midi.roll.mods.shift;
        let ghost = (copy || dy != 0).then(|| {
            let s = &base.session;
            let to = |i: usize| {
                // Tracks in a folded folder keep what is theirs.
                let k = at(i).map(|p| (p as i64 + dy).max(0) as usize);
                k.and_then(|k| line.get(k)).copied().unwrap_or(i)
            };
            Ghost {
                dt,
                copy,
                linked,
                fits: clips.iter().all(|c| s.fits(to(c.0), &s.tracks[c.0])),
                clips: clips.iter().map(|&(i, j)| (i, j, to(i))).collect(),
            }
        });
        let still = ghost.is_some();
        let starts: Vec<u64> = clips
            .iter()
            .map(|&(i, j)| {
                let at = base.session.tracks[i].lane.clips[j].start;
                if still {
                    at
                } else {
                    (at as i64 + dt) as u64
                }
            })
            .collect();
        for (&(i, j), start) in clips.iter().zip(starts) {
            self.now.session.tracks[i].lane.clips[j].start = start;
        }
        self.arrange.ghost = ghost;
        self.drag.as_mut().unwrap().changed = true;
    }
    /// The end of a drag of clips. True if nothing is left to do.
    pub(super) fn arrange_drop(&mut self, d: &Drag) -> Result<bool> {
        let ghost = self.arrange.ghost.take();
        self.arrange.held = None;
        let Clip(i, j) = d.hit.action else {
            return Ok(false);
        };
        let whole = self.arrange.whole.take();
        if whole.is_none() && d.changed && self.clip_to_slot(d, (i, j))? {
            return Ok(true);
        }
        if let Some(g) = ghost {
            self.now = d.base.clone();
            ensure!(
                g.fits,
                "This track cannot play these clips. Notes go on instrument tracks, audio on audio tracks"
            );
            let clips: Vec<_> = g.clips.iter().map(|c| (c.0, c.1)).collect();
            let to = |i: usize| g.clips.iter().find(|c| c.0 == i).map(|c| c.2);
            self.carry_clips(&clips, g.dt, to, g.copy.then_some(g.linked))?;
            return Ok(true);
        }
        if d.changed {
            // Along its own track: the same as with the keys.
            let start = |s: &Session| s.tracks[i].lane.clips[j].start as i64;
            let dt = start(&self.now.session) - start(&d.base.session);
            self.now = d.base.clone();
            if dt != 0 {
                let clips = match self.arrange.clips.contains(&(i, j)) {
                    true => self.arrange.clips.clone(),
                    false => vec![(i, j)],
                };
                let label = format!("Move {}", count(clips.len(), "clip"));
                let new = self.arrange_change(&label, |s| {
                    s.move_clips_along(&clips, dt, Some, false)
                })?;
                self.pick_clips(new);
            }
            return Ok(true);
        }
        if let Some(w) = whole {
            return self.block_clicked(w, d.x);
        }
        let mods = self.midi.roll.mods;
        if mods.ctrl && mods.alt {
            self.clip_cut(i, j, self.at(d.x))?;
            return Ok(true);
        }
        if !d.changed {
            if self.midi.roll.mods.ctrl && self.arrange.clips.len() > 1 {
                // A click with Ctrl on a clip that was in takes it out.
                if self.arrange.toggled.take() == Some((i, j)) {
                    let mut clips = self.arrange.clips.clone();
                    clips.retain(|c| *c != (i, j));
                    if let Some(last) = clips.last() {
                        (self.now.track, self.now.clip) = *last;
                    }
                    self.pick_clips(clips);
                }
                self.status = format!("{} selected", count(self.picked().len(), "clip"));
                return Ok(true);
            }
            self.arrange.clips.clear();
        }
        Ok(false)
    }

    /// Remember where the pointer went down.
    pub(super) fn arrange_hold(&mut self, part: Action, x: f32, y: f32) {
        self.arrange.pointer = (x, y);
        self.arrange.held = Some(Held {
            grab: Grab::Press,
            part,
            from: (x, y),
            spot: self.spot(x, y),
            twice: self.wave.twice(),
            keep: vec![],
            base: None,
        });
    }
    pub(super) fn arrange_press(&mut self, part: Part, x: f32, y: f32) -> Result<()> {
        if let Part::Block(row, n) = part {
            return self.block_press(row, n, x, y);
        }
        self.arrange.focus = true;
        if let Part::Strand(p) = part {
            return self.strand_press(p, x, y);
        }
        self.arrange.strands.focus = false;
        if let Part::Takes(p) = part {
            return self.lanes_press(p, x);
        }
        self.arrange.lanes_of.focus = false;
        match part {
            Part::Clear => {
                self.arrange.filter.clear();
                self.arrange_refresh();
                self.reveal_row(Row::Track(self.now.track));
                self.status = "All tracks shown".into();
                return Ok(());
            }
            Part::Fold(row) => {
                let Some(Row::Folder(k)) = self.arrange.rows.get(row).map(|l| l.row) else {
                    return Ok(());
                };
                return self.fold_toggle(self.now.session.folders[k].id);
            }
            Part::Folder(row) => {
                let Some(r) = self.arrange.rows.get(row).map(|l| l.row) else {
                    return Ok(());
                };
                return self.head_press(r, x, y);
            }
            _ => {}
        }
        self.arrange_hold(Action::Arrange(part), x, y);
        let mods = self.midi.roll.mods;
        let spot = self.spot(x, y);
        let frame = self.at(x);
        let range = self.arrange.range;
        let held = self.arrange.held.as_mut().unwrap();
        match part {
            Part::Field if mods.alt => {
                let row = self.arrange.row_at(spot.1);
                self.arrange.held.as_mut().unwrap().grab = Grab::Range { from: frame, row };
            }
            Part::Field if mods.ctrl || held.twice => {
                let row = self.arrange.row_at(spot.1);
                let own = row.filter(|r| {
                    matches!(self.arrange.rows[*r].row, Row::Track(i)
                        if self.now.session.tracks[i].takes_notes())
                });
                let Some(row) = own else { return Ok(()) };
                self.editable()?;
                if mods.ctrl {
                    self.arrange.held.as_mut().unwrap().grab = Grab::Draw {
                        from: frame,
                        to: frame,
                        row,
                    };
                    return Ok(());
                }
                self.arrange.held = None;
                let Row::Track(i) = self.arrange.rows[row].row else {
                    return Ok(());
                };
                return self.clip_in_bar(i, spot.0 as u64);
            }
            Part::Field if mods.shift => held.keep = self.arrange.clips.clone(),
            Part::Edge(late) => {
                let (a, b) = range.context("Mark some time first")?;
                let from = if late { a } else { b };
                held.grab = Grab::Range { from, row: None };
            }
            Part::Time if mods.shift && self.arrange.range.is_some() => {
                // The nearer end comes here.
                let (a, b) = range.context("Mark some time first")?;
                let from = if frame.abs_diff(a) < frame.abs_diff(b) {
                    b
                } else {
                    a
                };
                held.grab = Grab::Range { from, row: None };
                self.arrange_move(x, y);
            }
            Part::Flags if held.twice => {
                self.arrange.held = None;
                self.locate(frame)?;
                return self.flag_add();
            }
            Part::Flag(i) => {
                let f = self
                    .now
                    .session
                    .cues
                    .get(i)
                    .context("This marker is gone")?;
                self.arrange.flag = Some(f.frame);
                if held.twice {
                    self.arrange.held = None;
                    return self.flag_rename();
                }
            }
            Part::KeyMark(_) if held.twice => {
                self.arrange.held = None;
                return self.key_choose();
            }
            Part::Height(row) => {
                let row = self.arrange.rows.get(row).context("This row is gone")?.row;
                let s = &self.now.session;
                let look = match row {
                    Row::Track(i) => s.tracks[i].lane.look,
                    Row::Folder(k) => s.folders[k].look,
                };
                held.base = Some(self.now.clone());
                held.grab = Grab::Height {
                    row,
                    from: look.percent(),
                };
            }
            _ => {}
        }
        Ok(())
    }
    /// A press on the name of a track or folder.
    pub(super) fn head_press(&mut self, row: Row, x: f32, y: f32) -> Result<()> {
        self.arrange.focus = true;
        self.arrange.strands.focus = false;
        let mods = self.midi.roll.mods;
        let s = &self.now.session;
        match row {
            Row::Track(i) if mods.ctrl || mods.shift => {
                ensure!(i < s.tracks.len(), "Select an available track");
                let mut tracks = self.chosen().0;
                if mods.shift {
                    let here = Row::Track(self.now.track);
                    if let (Some(a), Some(b)) = (self.row_of(here), self.row_of(row)) {
                        tracks.extend(self.tracks_between(a, b));
                    }
                } else if tracks.contains(&i) && tracks.len() > 1 {
                    tracks.retain(|t| *t != i);
                } else {
                    tracks.push(i);
                }
                self.pick_tracks(tracks);
            }
            Row::Track(i) => {
                let kept = self.arrange.tracks.contains(&i) && self.arrange.on == On::Tracks;
                let tracks = std::mem::take(&mut self.arrange.tracks);
                self.action(Select(i))?;
                self.arrange.on = On::Tracks;
                if kept {
                    self.arrange.tracks = tracks;
                }
            }
            Row::Folder(k) => {
                let id = s.folders.get(k).context("This folder is gone")?.id;
                if self.wave.twice() {
                    return self.fold_toggle(id);
                }
                self.pick_folder(id);
            }
        }
        let part = match row {
            Row::Track(i) => Select(i),
            Row::Folder(k) => Action::Arrange(Part::Folder(k)),
        };
        self.arrange_hold(part, x, y);
        self.arrange.held.as_mut().unwrap().keep = vec![(usize::MAX, 0)];
        Ok(())
    }
    /// The pointer moved while something of the arrangement is held.
    pub(super) fn arrange_motion(&mut self, x: f32, y: f32) -> bool {
        if self.strand_motion(x, y) || self.lanes_motion(x) {
            return true;
        }
        if self.arrange.held.is_none() || self.drag.is_some() {
            return false;
        }
        self.arrange_move(x, y);
        true
    }
    fn arrange_move(&mut self, x: f32, y: f32) {
        self.arrange.pointer = (x, y);
        let spot = self.spot(x, y);
        let frame = self.at(x);
        let whole = self.now.session.end();
        let Some(h) = &self.arrange.held else { return };
        let began = h.spot.0 as u64;
        let began = if self.snap {
            self.grid(began as f64)
        } else {
            began
        };
        let Some(h) = &mut self.arrange.held else {
            return;
        };
        let far = (x - h.from.0).abs().max((y - h.from.1).abs()) >= 4.;
        if h.grab == Grab::Press {
            if !far {
                return;
            }
            h.grab = match h.part {
                Action::Arrange(Part::Field) => Grab::Band(h.spot, spot),
                Action::Arrange(Part::Time | Part::Flags) => Grab::Range {
                    from: began.min(whole),
                    row: None,
                },
                Action::Arrange(Part::Flag(i)) => match self.now.session.cues.get(i) {
                    Some(f) => {
                        h.base = Some(self.now.clone());
                        Grab::Flag(f.frame)
                    }
                    None => return,
                },
                Action::Arrange(Part::KeyMark(i @ 1..)) => {
                    h.base = Some(self.now.clone());
                    Grab::KeyMark(i - 1)
                }
                Select(i) if !self.live.running => Grab::Row(Row::Track(i)),
                Action::Arrange(Part::Folder(k)) if !self.live.running => Grab::Row(Row::Folder(k)),
                _ => return,
            };
        }
        let grab = self.arrange.held.as_ref().unwrap().grab;
        match grab {
            Grab::Press => {}
            Grab::Band(a, _) => {
                let (from, to) = (a.0.min(spot.0) as u64, a.0.max(spot.0) as u64);
                let last = self.arrange.rows.len().saturating_sub(1);
                let row = |y: f32| match y < 0. {
                    true => 0,
                    false => self.arrange.row_at(y).unwrap_or(last),
                };
                let tracks = self.tracks_between(row(a.1), row(spot.1));
                // Below the last row there is nothing to catch.
                let bottom: f32 = self.arrange.heights.iter().sum();
                let mut clips = match a.1.min(spot.1) < bottom {
                    true => self.clips_within((from, to.max(from + 1)), |i| tracks.contains(&i)),
                    false => vec![],
                };
                let held = self.arrange.held.as_mut().unwrap();
                held.grab = Grab::Band(a, spot);
                clips.extend(held.keep.iter().copied());
                self.status = format!("{} selected", count(clips.len(), "clip"));
                if clips.is_empty() {
                    self.arrange.clips.clear();
                } else {
                    self.pick_clips(clips);
                }
            }
            Grab::Range { from, row } => {
                let (a, b) = (from.min(frame), from.max(frame));
                self.arrange.range = (a < b).then_some((a, b));
                self.arrange.on = On::Time;
                if row.is_some() {
                    let y0 = self.arrange.held.as_ref().map_or(y, |h| h.from.1);
                    let (tracks, curves) = self.strand_spanned((y0, y), None);
                    self.arrange.mark_on((!tracks.is_empty()).then_some(tracks));
                    self.arrange.curves = curves;
                } else if matches!(
                    self.arrange.held.as_ref().unwrap().part,
                    Action::Arrange(Part::Time | Part::Flags)
                ) {
                    self.arrange.mark_on(None);
                }
                self.say_range();
            }
            Grab::Draw { from, row, .. } => {
                // A new clip may lie behind the end of the song.
                let to = self.grid(spot.0);
                let held = self.arrange.held.as_mut().unwrap();
                held.grab = Grab::Draw { from, to, row };
            }
            Grab::Flag(at) => {
                let base = self.arrange.held.as_ref().unwrap().base.as_ref();
                let Some(base) = base else { return };
                let mut cues = base.session.cues.clone();
                let taken = cues.iter().any(|f| f.frame == frame && f.frame != at);
                if let Some(f) = cues.iter_mut().find(|f| f.frame == at).filter(|_| !taken) {
                    f.frame = frame;
                    cues.sort_by_key(|f| f.frame);
                    self.now.session.cues = cues;
                    self.arrange.flag = Some(frame);
                }
            }
            Grab::KeyMark(i) => {
                let marks = &mut self.now.session.tonal.marks;
                let low = i.checked_sub(1).map_or(0, |k| marks[k].frame);
                let high = marks.get(i + 1).map_or(MAX_FRAMES, |m| m.frame);
                // It stays between its neighbours.
                if low < frame && frame < high {
                    marks[i].frame = frame;
                }
            }
            Grab::Height { row, from } => {
                let base = (self.arrange.room / 6.).max(LOW) * self.arrange.zoom;
                let moved = (y - self.arrange.held.as_ref().unwrap().from.1) / base.max(1.);
                let percent = from as i32 + (moved * 100.).round() as i32;
                // Close to the usual height it settles there.
                let percent = if (92..=108).contains(&percent) {
                    100
                } else {
                    percent
                };
                let s = &mut self.now.session;
                match row {
                    Row::Track(i) => {
                        if let Some(t) = s.tracks.get_mut(i) {
                            t.lane.look.set_percent(percent);
                        }
                    }
                    Row::Folder(k) => {
                        if let Some(f) = s.folders.get_mut(k) {
                            f.look.set_percent(percent);
                        }
                    }
                }
                self.arrange_refresh();
            }
            Grab::Row(row) => self.arrange.drop = self.drop_at(row, spot.1),
        }
    }
    /// The pointer was let go. False if the arrangement held nothing.
    pub(super) fn arrange_release(&mut self) -> Result<bool> {
        if self.strand_release()? || self.lanes_release()? {
            return Ok(true);
        }
        if self.drag.is_some() {
            return Ok(false);
        }
        let Some(h) = self.arrange.held.take() else {
            return Ok(false);
        };
        let drop = self.arrange.drop.take();
        match h.grab {
            Grab::Press => match h.part {
                Action::Arrange(Part::Field | Part::Time | Part::Flags) => {
                    let to = self.at(h.from.0);
                    self.pick_none();
                    if h.part == Action::Arrange(Part::Field) {
                        // An empty lane is a way to its track.
                        let row = self.arrange.row_at(h.spot.1);
                        let row = row.and_then(|r| self.arrange.rows.get(r)).map(|l| l.row);
                        match row {
                            Some(Row::Track(i)) if i != self.now.track => {
                                self.action(Select(i))?;
                            }
                            Some(Row::Folder(k)) => {
                                self.pick_folder(self.now.session.folders[k].id)
                            }
                            _ => {}
                        }
                        self.arrange.on = On::Clips;
                    }
                    self.locate(to)?;
                }
                Action::Arrange(Part::Flag(i)) => {
                    if let Some(f) = self.now.session.cues.get(i).cloned() {
                        self.flag_go(&f)?;
                    }
                }
                Action::Arrange(Part::KeyMark(i)) => {
                    let marks = &self.now.session.tonal.marks;
                    let at = i.checked_sub(1).and_then(|i| marks.get(i));
                    self.locate(at.map_or(0, |m| m.frame))?;
                    self.status = self.key_here().map_or("No key".into(), |k| k.label());
                }
                Select(i) if !h.keep.is_empty() => {
                    // A plain click keeps only this one of several.
                    let mods = self.midi.roll.mods;
                    if !mods.ctrl && !mods.shift && i == self.now.track {
                        self.arrange.tracks.clear();
                    }
                }
                _ => {}
            },
            Grab::Band(..) => {}
            Grab::Range { .. } => {
                // Later edits happen where the marked time begins.
                if let Some((a, _)) = self.arrange.range {
                    if self.play.is_none() && !self.live.running && !self.capturing() {
                        self.cursor = a;
                    }
                }
            }
            Grab::Draw { from, to, row } => {
                let (a, b) = (from.min(to), from.max(to));
                let row = self.arrange.rows.get(row).map(|l| l.row);
                if let (true, Some(Row::Track(i))) = (a < b, row) {
                    self.clip_draw(&[i], a, b)?;
                }
            }
            Grab::Flag(_) | Grab::KeyMark(_) | Grab::Height { .. } => {
                if let Some(base) = h.base {
                    let keys = base.session.tonal != self.now.session.tonal;
                    let edited = keys
                        || base.session.cues != self.now.session.cues
                        || base.session.folders != self.now.session.folders
                        || base
                            .session
                            .tracks
                            .iter()
                            .zip(&self.now.session.tracks)
                            .any(|(a, b)| a.lane.look != b.lane.look);
                    if edited {
                        self.commit(base);
                        self.arrange_refresh();
                        if keys {
                            self.rebuild()?;
                        }
                        self.status = "Moved   •   Ctrl+Z to undo".into();
                    }
                }
            }
            Grab::Row(row) => {
                if let Some(d) = drop {
                    self.move_rows(row, d.place)?;
                }
            }
        }
        Ok(true)
    }
    /// Let go of a drag and undo what it did.
    pub(super) fn arrange_cancel(&mut self) -> bool {
        if self.strand_cancel() {
            return true;
        }
        let clip = |d: &Drag| {
            matches!(
                d.hit.action,
                Clip(..) | Left(..) | Right(..) | FadeIn(..) | FadeOut(..)
            )
        };
        if self.drag.as_ref().is_some_and(clip) {
            let d = self.drag.take().unwrap();
            self.now = d.base;
            self.arrange.pull = None;
            self.arrange.ghost = None;
            self.arrange.held = None;
            return true;
        }
        let Some(h) = self.arrange.held.take() else {
            return false;
        };
        self.arrange.drop = None;
        if let Some(base) = h.base {
            self.now = base;
            self.arrange_refresh();
        }
        if matches!(h.grab, Grab::Band(..) | Grab::Range { .. }) {
            self.pick_none();
        }
        true
    }
    /// The right button on the arrangement.
    pub(super) fn arrange_secondary(&mut self, part: Part, x: f32, y: f32) -> Result<()> {
        self.arrange.focus = true;
        match part {
            Part::Strand(p) => self.strand_secondary(p, x, y),
            Part::Takes(p) => self.lanes_secondary(p),
            Part::Flag(i) => {
                self.arrange.flag = self.now.session.cues.get(i).map(|f| f.frame);
                self.flag_remove()
            }
            Part::KeyMark(i) => self.arrange_change("Key removed", |s| {
                match i.checked_sub(1) {
                    Some(i) if i < s.tonal.marks.len() => drop(s.tonal.marks.remove(i)),
                    _ => s.tonal.key = None,
                }
                Ok(())
            }),
            Part::Time | Part::Edge(_) | Part::Flags => {
                self.pick_none();
                self.status = "No time marked".into();
                Ok(())
            }
            Part::Height(row) => {
                let row = self.arrange.rows.get(row).context("This row is gone")?.row;
                self.arrange_mark("Usual row height", |s| {
                    match row {
                        Row::Track(i) => s.tracks[i].lane.look.height = 0,
                        Row::Folder(k) => s.folders[k].look.height = 0,
                    }
                    Ok(())
                })
            }
            _ => Ok(()),
        }
    }
    /// Scroll while something is held at the edge of the lanes.
    pub(super) fn arrange_tick(&mut self) {
        if self.out.away() {
            return;
        }
        let clip = |d: &Drag| matches!(d.hit.action, Clip(..)) && d.changed;
        let drag = self.drag.as_ref().is_some_and(clip);
        let moving = |h: &Held| {
            matches!(
                h.grab,
                Grab::Band(..)
                    | Grab::Range { .. }
                    | Grab::Draw { .. }
                    | Grab::Flag(_)
                    | Grab::KeyMark(_)
                    | Grab::Row(_)
            )
        };
        if !(drag || self.drag.is_none() && self.arrange.held.as_ref().is_some_and(moving)) {
            return;
        }
        let Some(h) = self.field() else { return };
        let now = Instant::now();
        let soon = self
            .arrange
            .scrolled
            .is_some_and(|t| now - t < std::time::Duration::from_millis(60));
        if soon {
            return;
        }
        let (x, y) = self.arrange.pointer;
        let rows = matches!(self.arrange.grab(), Some(Grab::Row(_)));
        let across = match x {
            _ if rows => 0,
            x if x < h.x + 10. => -1,
            x if x > h.x + h.w - 10. => 1,
            _ => 0,
        };
        let down = match y {
            y if y < h.y + 4. => -1,
            y if y > h.y + h.h - 6. => 1,
            _ => 0,
        };
        // The ruler lies above the lanes and does not scroll them.
        let ruler = matches!(
            self.arrange.grab(),
            Some(Grab::Range { row: None, .. } | Grab::Flag(_) | Grab::KeyMark(_))
        );
        let down = if ruler { 0 } else { down };
        let before = (self.start, self.first);
        let last = self.song().saturating_sub(self.span);
        let step = (self.span / 24).max(1) as i64;
        self.start = (self.start as i64 + across * step).clamp(0, last as i64) as u64;
        self.first = (self.first as i64 + down).clamp(0, self.arrange.last() as i64) as usize;
        if before == (self.start, self.first) {
            return;
        }
        self.arrange.scrolled = Some(now);
        if drag {
            self.arrange_drag(x, y);
        } else {
            self.arrange_move(x, y);
        }
    }
    /// Something is held that scrolls by itself.
    pub(super) fn arrange_active(&self) -> bool {
        self.arrange.held.is_some() || self.arrange.strands.how().is_some()
    }
    /// The wheel over the arrangement: tracks over their names, time with
    /// Shift, row height with Alt. Without a key it zooms, as it always has.
    pub(super) fn arrange_wheel(&mut self, heads: bool, y: f32, across: f32, up: f32) -> bool {
        let m = self.midi.roll.mods;
        let last = self.song().saturating_sub(self.span);
        let slide = |a: &mut Self, by: f32| {
            let step = (a.span / 12).max(1) as f32 * by;
            a.start = (a.start as i64 + step as i64).clamp(0, last as i64) as u64;
        };
        if across != 0. {
            slide(self, across);
        }
        if up == 0. {
            return across != 0.;
        }
        if m.alt {
            self.zoom_rows(if up > 0. { 1 } else { -1 });
        } else if m.shift {
            slide(self, -up);
        } else if heads && self.strand_wheel(y, up) {
        } else if heads {
            let to = self.first as i64 - (up * 2.).round() as i64;
            self.first = to.clamp(0, self.arrange.last() as i64) as usize;
        } else {
            return false;
        }
        true
    }
    pub(super) fn zoom_rows(&mut self, d: i32) {
        let z = self.arrange.zoom * 1.25f32.powi(d);
        // Come to rest at the automatic height on the way.
        let z = if (z - 1.).abs() < 0.08 { 1. } else { z };
        self.arrange.zoom = z.clamp(ZOOM.0, ZOOM.1);
        self.reveal_row(Row::Track(self.now.track));
        self.status = format!("Row height {:.0}%", self.arrange.zoom * 100.);
    }
}

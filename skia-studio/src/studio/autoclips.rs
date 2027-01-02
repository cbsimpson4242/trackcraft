// SPDX-License-Identifier: GPL-3.0-or-later
//! Automation clips on their lanes. What they are is in
//! `session/autoclips.rs`. A lane is either about points or about clips: in the
//! second case the pointer and the keys take hold of whole blocks. Here are
//! what is selected and everything that is done by a key or a button, and in
//! the files beside it the pointer and the files on disk.
use super::*;
use crate::audio::automation::Layer;
use session::autoclips::{Block, Ground, Held, Place as At, Side};

#[path = "autoclips/files.rs"]
mod files;
#[path = "autoclips/pointer.rs"]
mod pointer;
#[path = "autoclips/tools.rs"]
mod tools;
pub use pointer::Grip;

/// What can be done to automation clips.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deed {
    /// Between points and clips.
    Mode,
    /// Marked time becomes a clip.
    Make,
    /// Selected clips become points, or all of the lane.
    Dissolve,
    Step(i32),
    Extend(i32),
    All,
    Shift(i32),
    ShiftFine(i32),
    /// Into the lane above or below.
    Across(i32),
    Start(i32),
    End(i32),
    Slide(i32),
    Repeat,
    Round(i32),
    Stretch(i32),
    Reverse,
    Split,
    Join,
    Mute,
    Delete,
    Copy,
    Cut,
    Paste {
        linked: bool,
    },
    Duplicate {
        linked: bool,
    },
    Unique,
    Name,
    Color(i32),
    /// Into the lane of the next kind of curve.
    Kind(i32),
    /// Go on with the points of the clip.
    Points,
    Save,
    Load,
    Escape,
    /// The buttons that did not fit beside the others.
    More,
}
impl Deed {
    /// On its button.
    pub fn name(self) -> &'static str {
        match self {
            Self::Mode => "Clips",
            Self::Make => "Make clip",
            Self::Dissolve => "Dissolve",
            Self::Duplicate { linked: false } => "Copy",
            Self::Duplicate { linked: true } => "Link",
            Self::Unique => "Unique",
            Self::Split => lang::twice::arm::SPLIT_CLIP,
            Self::Join => "Join",
            Self::Repeat => "Loop",
            Self::Stretch(_) => "Stretch",
            Self::Reverse => "Reverse",
            Self::Mute => "Mute",
            Self::Name => "Name",
            Self::Color(_) => "Colour",
            Self::Kind(_) => "Kind",
            Self::Save => "Save",
            Self::Load => "Load",
            Self::Delete => "Delete",
            Self::More => "More",
            _ => "",
        }
    }
    pub fn about(self) -> &'static str {
        match self {
            Self::Mode => "Take hold of automation clips in this lane, or of points",
            Self::Make => {
                "Make an automation clip of the marked time or of a bar. It sounds the same"
            }
            Self::Dissolve => {
                "Turn the selected automation clips, or all here, into points. It sounds the same"
            }
            Self::Duplicate { linked: false } => "Put a copy behind each selected automation clip",
            Self::Duplicate { linked: true } => {
                "Put a linked copy behind each. What is changed in one changes in all"
            }
            Self::Unique => "Give linked automation clips content of their own",
            Self::Split => "Cut the selected automation clips at the playhead",
            Self::Join => "Make one automation clip of the selected ones in this lane",
            Self::Repeat => {
                "Repeat what is between the edges once the clip is longer, or stop that"
            }
            Self::Stretch(_) => "Make the content slower, right-click for faster",
            Self::Reverse => "Turn the content around. A linked one becomes its own",
            Self::Mute => "Leave the selected automation clips out, or hear them again",
            Self::Name => "Type a name for the selected automation clips",
            Self::Color(_) => "The next colour, right-click for the one before",
            Self::Kind(_) => "Move them to the lane of the value itself, the offset or the scale",
            Self::Save => "Save this automation clip in the library, by name",
            Self::Load => "Put an automation clip from the library at the playhead",
            Self::Delete => "Delete the selected automation clips. The curve below them is heard",
            Self::More => "Show the other buttons for automation clips",
            _ => "",
        }
    }
    /// The same the other way round, for the right button.
    pub(super) fn back(self) -> Self {
        match self {
            Self::Stretch(d) => Self::Stretch(-d),
            Self::Color(d) => Self::Color(-d),
            Self::Kind(d) => Self::Kind(-d),
            d => d,
        }
    }
    /// Name of its step to undo.
    fn label(self) -> &'static str {
        match self {
            Self::Make => "Make an automation clip",
            Self::Dissolve => "Dissolve automation clips",
            Self::Shift(_) | Self::ShiftFine(_) | Self::Across(_) => "Move automation clips",
            Self::Start(_) | Self::End(_) => "Trim automation clips",
            Self::Slide(_) => "Slide automation in its clip",
            Self::Repeat | Self::Round(_) => "Repeat automation clips",
            Self::Stretch(_) => "Stretch automation clips",
            Self::Reverse => "Reverse automation clips",
            Self::Split => "Split automation clips",
            Self::Join => "Join automation clips",
            Self::Mute => "Mute automation clips",
            Self::Delete => "Delete automation clips",
            Self::Cut => "Cut automation clips",
            Self::Paste { .. } => "Paste automation clips",
            Self::Duplicate { linked: false } => "Copy automation clips",
            Self::Duplicate { linked: true } => "Link automation clips",
            Self::Unique => "Make automation clips unique",
            Self::Name => "Name automation clips",
            Self::Color(_) => "Colour of automation clips",
            Self::Kind(_) => "Kind of automation clips",
            _ => "Automation clips",
        }
    }
}
/// The buttons of a lane with clips, in their order.
pub const BUTTONS: [Deed; 18] = [
    Deed::Make,
    Deed::Duplicate { linked: false },
    Deed::Duplicate { linked: true },
    Deed::Unique,
    Deed::Split,
    Deed::Join,
    Deed::Repeat,
    Deed::Stretch(1),
    Deed::Reverse,
    Deed::Mute,
    Deed::Delete,
    Deed::Name,
    Deed::Color(1),
    Deed::Kind(1),
    Deed::Dissolve,
    Deed::Save,
    Deed::Load,
    Deed::Mode,
];
type Turn = Box<dyn Fn(&mut Held, &Ground) -> Result<u64>>;
/// Height of the title of a block.
const TITLE: f32 = 12.;
const NONE: &str = "Select an automation clip first";
const EMPTY: &str = "There is no automation clip in this lane";

/// A copied block: how far behind the first one it begins, and its lane.
#[derive(Clone, Debug, PartialEq)]
struct Kept {
    behind: u64,
    param: Param,
    owner: Owner,
    block: Block,
}
#[derive(Default)]
pub struct Blocks {
    /// Selected ones, by lane and first frame.
    pub picked: Vec<At>,
    /// What the pointer would take hold of: a lane, a first frame, and the
    /// part of the block.
    pub over: Option<(usize, u64, Grip)>,
    kept: Vec<Kept>,
    /// Which of the buttons are shown, where there is no room for all.
    pub page: usize,
    /// The library is here and not in its usual folder.
    pub(super) folder: Option<PathBuf>,
}
impl Blocks {
    pub fn has(&self, owner: Owner, param: &Param, at: u64) -> bool {
        let mine = |p: &At| p.at == at && p.owner == owner && p.param == *param;
        self.picked.iter().any(mine)
    }
}

impl Studio {
    /// The pointer and the keys take hold of blocks in this lane.
    pub fn blocky(&self, place: &Place) -> bool {
        let shelf = self.now.session.shelf(place.owner);
        let row = shelf.at(&place.param).map(|i| &shelf.rows[i]);
        !place.cover && row.is_some_and(|r| r.blocks)
    }
    /// Height of the titles of blocks above the curve of a lane.
    pub fn strand_title(&self, s: &Seen) -> f32 {
        let p = &s.place;
        let some = s.h >= 40. && !p.cover;
        match some && !self.now.session.blocks(p.owner, &p.param).is_empty() {
            true => TITLE,
            false => 0.,
        }
    }
    /// Keys go to the blocks of a lane.
    pub fn blocks_ready(&self) -> bool {
        let at = self.arrange.strands.at.as_ref();
        self.strands_ready() && at.is_some_and(|p| self.blocky(p))
    }
    /// Select one block of the lane with the keys, by its place there.
    pub(in crate::studio) fn blocks_go(&mut self, i: usize) -> Result<()> {
        const GONE: &str = "This is no longer there";
        let place = self.arrange.strands.at.clone().context(GONE)?;
        let held = self.now.session.held(place.owner, &place.param);
        let at = held.and_then(|h| h.blocks.get(i)).context(GONE)?.at;
        self.blocks_pick(vec![at_of(&place, at)]);
        self.inspector.focus = false;
        (self.arrange.focus, self.arrange.strands.focus) = (!place.cell, true);
        Ok(())
    }
    /// Selected blocks that are there, those of one lane together and in the
    /// order of time.
    pub(super) fn blocks_tidy(&mut self) {
        let mut all = std::mem::take(&mut self.arrange.strands.blocks.picked);
        let s = &self.now.session;
        all.retain(|p| {
            let known = s.owners().contains(&p.owner);
            known
                && s.held(p.owner, &p.param)
                    .is_some_and(|h| h.at(p.at).is_some())
        });
        self.arrange.strands.blocks.picked = all;
    }
    pub(super) fn blocks_pick(&mut self, all: Vec<At>) {
        self.arrange.strands.drop_marks();
        self.arrange.strands.blocks.picked = all;
    }
    pub fn blocks_get(&self, p: &At) -> Option<&Block> {
        let h = self.now.session.held(p.owner, &p.param)?;
        h.at(p.at).map(|i| &h.blocks[i])
    }
    /// What an edit is about: selected blocks, or the one at the playhead in
    /// the lane with the keys.
    fn blocks_aim(&self) -> Vec<At> {
        let l = &self.arrange.strands;
        if !l.blocks.picked.is_empty() {
            return l.blocks.picked.clone();
        }
        let here = l.at.as_ref().and_then(|p| {
            let h = self.now.session.held(p.owner, &p.param)?;
            let at = h.blocks[h.over(self.cursor)?].at;
            Some(at_of(p, at))
        });
        here.into_iter().collect()
    }
    /// An edit of blocks as one step to undo. Playback hears every curve that
    /// is another then.
    pub(super) fn blocks_change<T>(
        &mut self,
        deed: Deed,
        goes_on: bool,
        edit: impl FnOnce(&mut Session) -> Result<T>,
    ) -> Result<T> {
        self.editable()?;
        self.finish_write();
        let base = self.now.clone();
        let out = match edit(&mut self.now.session) {
            Ok(out) => out,
            Err(e) => {
                self.now = base;
                return Err(e);
            }
        };
        self.blocks_commit(deed.label(), goes_on.then_some(Key::Block(deed)), base)?;
        Ok(out)
    }
    pub(super) fn blocks_commit(
        &mut self,
        label: &str,
        key: Option<Key>,
        base: Revision,
    ) -> Result<()> {
        let (s, old) = (&self.now.session, &base.session);
        let owners = s.owners();
        if owners.iter().all(|o| s.shelf(*o) == old.shelf(*o)) {
            return Ok(());
        }
        let curves = s.lanes_unlike(old);
        let none = |c: &(Owner, Param)| auto::points(old, c.0, &c.1).is_none();
        let new = curves.iter().any(none);
        self.strand_commit(label, key, base, curves.iter().map(|c| (c.0, &c.1)), new)?;
        self.arrange_refresh();
        self.strand_tidy();
        Ok(())
    }
    /// Playback has a curve as it is now, and those that are linked with it.
    pub(in crate::studio) fn strand_play(&self, owner: Owner, param: &Param) {
        let Some(play) = &self.play else { return };
        let s = &self.now.session;
        play.curve(s, owner, param);
        for (o, p) in s.linked_lanes(owner, param) {
            play.curve(s, o, &p);
        }
    }

    // ------------------------------------------------------------------ keys

    pub(super) fn blocks_key(&mut self, place: &Place, d: Deed) -> Result<()> {
        if let Some(why) = self.blocks_refusal(place, d) {
            bail!(why);
        }
        if let Some(done) = self.blocks_in_time(place, d) {
            return done;
        }
        let all = self.blocks_aim();
        let n = arrange::count(all.len(), "automation clip");
        let undo = "Ctrl+Z to undo";
        match d {
            Deed::Mode => {
                let on = !self.blocky(place);
                self.blocks_mode(place, on)?;
            }
            Deed::Make => {
                let span = self.blocks_span();
                let (owner, param) = (place.owner, place.param.clone());
                let rule = self.lane_new_rule(owner, &param);
                let made = self.blocks_change(d, false, |s| {
                    // The lane shows it, also if the curve lies over the clips.
                    s.with_shelf(owner, |f| f.open_with(&param, rule));
                    s.make_block(owner, &param, span)
                })?;
                self.strand_give(Place::new(owner, param));
                self.blocks_pick(vec![made]);
                self.status = said!("Made an automation clip. It sounds as before   •   {undo}", undo);
            }
            Deed::Dissolve => {
                let some = !self.arrange.strands.blocks.picked.is_empty();
                let lanes = match some {
                    true => lanes_of(&all),
                    false => vec![(place.owner, place.param.clone())],
                };
                let n = self.blocks_change(d, false, |s| {
                    let mut n = 0;
                    for (o, p) in lanes {
                        n += s.dissolve(o, &p, |b| {
                            let mine = |x: &At| (x.owner, &x.param, x.at) == (o, &p, b.at);
                            !some || all.iter().any(mine)
                        })?;
                    }
                    Ok(n)
                })?;
                let n = arrange::count(n, "automation clip");
                self.status = said!("{n} turned into points. It sounds as before   •   {undo}", n, undo);
            }
            Deed::Step(by) | Deed::Extend(by) => {
                self.blocks_walk(place, by, matches!(d, Deed::Extend(_)))?
            }
            Deed::All => {
                let every = self.now.session.blocks(place.owner, &place.param).iter();
                let every = every.map(|b| at_of(place, b.at)).collect();
                self.blocks_pick(every);
                self.blocks_say();
            }
            Deed::Shift(by) | Deed::ShiftFine(by) => {
                let first = all.iter().map(|p| p.at).min().context(NONE)?;
                let to = self.strand_step(first, by, matches!(d, Deed::ShiftFine(_)));
                ensure!(to != first, "Already at the start");
                let dt = to as i64 - first as i64;
                let now = self.blocks_change(d, true, |s| {
                    s.place_blocks(&all, None, |p| Some(later(p, dt)))
                })?;
                self.blocks_pick(now);
                self.blocks_say();
            }
            Deed::Across(by) => {
                let to = self.blocks_beside(place, by)?;
                self.blocks_to(d, &all, to)?;
            }
            Deed::Kind(by) => {
                let next = self.strand_kind_next(place, by);
                let next = next.context("This setting has only one kind of curve")?;
                let to = Place::new(place.owner, place.param.kind(next));
                self.blocks_to(d, &all, to)?;
            }
            Deed::Start(_)
            | Deed::End(_)
            | Deed::Slide(_)
            | Deed::Repeat
            | Deed::Round(_)
            | Deed::Stretch(_)
            | Deed::Reverse => {
                let turns: Vec<_> = all.iter().map(|p| self.blocks_turn(d, p)).collect();
                let goes_on = !matches!(d, Deed::Repeat | Deed::Reverse);
                let now = self.blocks_change(d, goes_on, |s| {
                    let one = |(p, turn): (&At, &Turn)| {
                        let at = s.edit_blocks(p.owner, &p.param, |h, g| turn(h, g))?;
                        Ok(At { at, ..p.clone() })
                    };
                    all.iter().zip(&turns).map(one).collect::<Result<Vec<_>>>()
                })?;
                let b = now.first().and_then(|p| self.blocks_get(p)).cloned();
                self.blocks_pick(now);
                self.blocks_say();
                match (d, b) {
                    (Deed::Slide(_), _) => {
                        self.status = say("The content moved between its edges").into()
                    }
                    (Deed::Repeat, Some(b)) => self.status = match b.cycle {
                        Some(_) => {
                            "Repeats what was between its edges. Pull its right edge, or press ]"
                        }
                        None => "No longer repeats",
                    }
                    .into(),
                    (Deed::Stretch(_), Some(b)) => {
                        let now = 1e11 / b.pace as f64;
                        self.status = said!("Lasts {now:.0}% as long as it was made", now)
                    }
                    (Deed::Reverse, _) => self.status = said!("{n} turned around   •   {undo}", n, undo),
                    _ => {}
                }
            }
            Deed::Split => {
                let at = self.cursor;
                let inside = |p: &&At| {
                    let b = self.blocks_get(p);
                    b.is_some_and(|b| b.at < at && at < b.end())
                };
                let cut: Vec<At> = all.iter().filter(inside).cloned().collect();
                ensure!(!cut.is_empty(), "The playhead is not inside of it");
                let late = self.blocks_change(d, false, |s| {
                    let one = |p| s.split_block(p, at);
                    cut.iter().map(one).collect::<Result<Vec<_>>>()
                })?;
                self.blocks_pick(late);
                self.status = said!("Split at the playhead   •   {undo}", undo);
            }
            Deed::Join => {
                let lanes = lanes_of(&all);
                let now = self.blocks_change(d, false, |s| {
                    let one = |(o, p): (Owner, Param)| {
                        let mine = all.iter().filter(|x| x.owner == o && x.param == p);
                        let mine: Vec<u64> = mine.map(|x| x.at).collect();
                        s.join_blocks(o, &p, &mine)
                    };
                    lanes.into_iter().map(one).collect::<Result<Vec<_>>>()
                })?;
                self.blocks_pick(now);
                self.status = said!("{n} joined   •   {undo}", n, undo);
            }
            Deed::Mute => {
                let on = !all
                    .iter()
                    .all(|p| self.blocks_get(p).is_some_and(|b| b.muted));
                self.blocks_change(d, false, |s| {
                    s.each_block(&all, false, |b| std::mem::replace(&mut b.muted, on) != on)
                })?;
                self.status = match on {
                    true => said!("{n} muted", n),
                    false => said!("{n} heard again", n),
                };
            }
            Deed::Delete => {
                self.blocks_change(d, false, |s| s.delete_blocks(&all))?;
                self.status = said!("{n} deleted   •   {undo}", n, undo);
            }
            Deed::Copy => {
                self.blocks_keep(&all);
                self.status = said!("{n} copied   •   Ctrl+V puts it at the playhead", n);
            }
            Deed::Cut => {
                self.blocks_keep(&all);
                self.blocks_change(d, false, |s| s.delete_blocks(&all))?;
                self.status = said!("{n} cut   •   Ctrl+V puts it at the playhead", n);
            }
            Deed::Paste { linked } => self.blocks_paste(place, d, linked)?,
            Deed::Duplicate { linked } => {
                let first = all.iter().map(|p| p.at).min().context(NONE)?;
                let ends = all.iter().filter_map(|p| self.blocks_get(p));
                let dt = ends.map(Block::end).max().unwrap_or(first) - first;
                let now = self.blocks_change(d, false, |s| {
                    s.place_blocks(&all, Some(linked), |p| Some(later(p, dt as i64)))
                })?;
                self.blocks_pick(now);
                self.status = match linked {
                    true => said!("{n} linked. What changes in one changes in all   •   {undo}", n, undo),
                    false => said!("{n} copied behind itself   •   {undo}", n, undo),
                };
            }
            Deed::Unique => {
                self.blocks_change(d, false, |s| s.unlink_blocks(&all))?;
                self.status = said!("{n} with content of its own", n);
            }
            Deed::Name => {
                let name = self.blocks_get(&all[0]).map(|b| b.name.clone());
                self.blocks_pick(all);
                let what = entry::What::Strand(Ask::Name);
                self.enter(
                    what,
                    "Name of the automation clip",
                    name.unwrap_or_default(),
                    "",
                );
            }
            Deed::Color(by) => {
                let most = i32::from(session::launcher::MAX_COLOR) + 1;
                let old = self.blocks_get(&all[0]).map_or(0, |b| b.color);
                let to = (i32::from(old) + by).rem_euclid(most) as u8;
                self.blocks_change(d, false, |s| {
                    s.each_block(&all, true, |b| std::mem::replace(&mut b.color, to) != to)
                })?;
                self.status = match to {
                    0 => say("The colour of the lane").into(),
                    n => said!("Colour {n}", n),
                };
            }
            Deed::Points => {
                let b = self.blocks_get(&all[0]).cloned().context(NONE)?;
                self.blocks_mode(place, false)?;
                let l = &mut self.arrange.strands;
                l.drop_marks();
                l.mark = Some((b.at, b.end()));
                l.marked = vec![(place.owner, place.param.clone())];
                self.status = say("Points of this automation clip   •   P goes back to clips").into();
            }
            Deed::Save => {
                let name = self.blocks_get(&all[0]).map(|b| b.name.clone());
                self.blocks_pick(vec![all[0].clone()]);
                let note = "It can be used in every project";
                let what = entry::What::Strand(Ask::Save);
                self.enter(
                    what,
                    "Save this automation clip as",
                    name.unwrap_or_default(),
                    note,
                );
            }
            Deed::Load => {
                let some = !self.blocks_library()?.list().is_empty();
                ensure!(some, "Save an automation clip in the library first");
                self.show_list(lists::Scope::Curves)?;
            }
            Deed::Escape => {
                let l = &mut self.arrange.strands;
                if l.blocks.picked.is_empty() {
                    return self.strand_key(Key::Escape);
                }
                l.blocks.picked.clear();
                self.status = say("Nothing selected").into();
            }
            Deed::More => {
                let b = &mut self.arrange.strands.blocks;
                b.page = b.page.wrapping_add(1);
            }
        }
        Ok(())
    }
    /// Take hold of blocks in a lane from now on, or of points.
    fn blocks_mode(&mut self, place: &Place, on: bool) -> Result<()> {
        ensure!(!place.cover, "A curve over the clips has points only");
        let param = place.param.clone();
        let label = if on {
            "Clips in a lane"
        } else {
            "Points in a lane"
        };
        self.strand_shelf(label, place.owner, |f| {
            if let Some(i) = f.at(&param) {
                f.rows[i].blocks = on;
            }
        })?;
        self.strand_give(place.clone());
        let l = &mut self.arrange.strands;
        l.drop_marks();
        l.blocks.picked.clear();
        l.blocks.over = None;
        self.status = match on {
            true => "This lane is about automation clips   •   Drag over time to make one",
            false => "This lane is about points. They go into the clip that they are over",
        }
        .into();
        Ok(())
    }
    /// What a key makes of a single block, whose first frame that gives back.
    fn blocks_turn(&self, d: Deed, p: &At) -> Turn {
        let at = p.at;
        let end = self.blocks_get(p).map_or(at, Block::end);
        let line = |from: u64, by: i32| self.strand_step(from, by, false);
        match d {
            Deed::Start(by) => {
                let to = line(at, by);
                Box::new(move |h, g| h.trim(at, Side::Left, to, &g.map))
            }
            Deed::End(by) => {
                let to = line(end, by);
                Box::new(move |h, g| h.trim(at, Side::Right, to, &g.map))
            }
            Deed::Slide(by) => {
                let step = (tempo::QUARTER / 4) as i64 * i64::from(by);
                Box::new(move |h, _| h.slide(at, step).map(|_| at))
            }
            Deed::Round(by) => Box::new(move |h, g| h.again(at, by, &g.map).map(|_| at)),
            Deed::Stretch(by) => {
                let to = line(end, by);
                Box::new(move |h, g| {
                    ensure!(to > at, "It cannot get any shorter");
                    h.stretch(at, to - at, &g.map).map(|_| at)
                })
            }
            Deed::Reverse => Box::new(move |h, g| h.reverse(at, &g.map).map(|_| at)),
            _ => Box::new(move |h, g| h.cycle(at, &g.map).map(|_| at)),
        }
    }
    /// The next lane of a setting above or below that can have clips.
    fn blocks_beside(&self, place: &Place, d: i32) -> Result<Place> {
        let seen = &self.arrange.strands.seen;
        let at = seen.iter().position(|s| s.place == *place);
        let at = at.context("Open an automation lane first")? as i64;
        let mut to = (1..).map(|n| at + n * i64::from(d.signum()));
        let fits = |i: i64| {
            let s = usize::try_from(i).ok().and_then(|i| seen.get(i));
            let s = s.filter(|s| s.place.cell == place.cell);
            s.map(|s| !s.place.cover && s.place.param != Param::Tempo)
        };
        let to = to.find(|i| fits(*i) != Some(false));
        let to = to.and_then(|i| seen.get(usize::try_from(i).ok()?));
        Ok(to.context("No other lane there")?.place.clone())
    }
    /// Move blocks into another lane, at the same time.
    fn blocks_to(&mut self, d: Deed, all: &[At], to: Place) -> Result<()> {
        ensure!(
            lanes_of(all).len() == 1,
            "Select automation clips of one lane"
        );
        let rule = self.lane_new_rule(to.owner, &to.param);
        let now = self.blocks_change(d, false, |s| {
            s.with_shelf(to.owner, |f| {
                let i = f.open_with(&to.param, rule);
                f.rows[i].blocks = true;
            });
            auto::settle(s, to.owner, &to.param);
            s.place_blocks(all, None, |p| Some(at_of(&to, p.at)))
        })?;
        self.strand_select(to.owner);
        self.strand_give(to.clone());
        self.strand_reveal();
        self.blocks_pick(now);
        let (group, name) = self.strand_name(to.owner, &to.param);
        self.status = said!("Now in {group} • {name}", group, name);
        Ok(())
    }
    /// Time for a new block: what is marked in the lanes or in the arrangement,
    /// selected points, or the bar at the playhead.
    fn blocks_span(&self) -> (u64, u64) {
        let l = &self.arrange.strands;
        let first = l.chosen.iter().map(|c| c.times[0]).min();
        let last = l
            .chosen
            .iter()
            .filter_map(|c| c.times.last().copied())
            .max();
        let points = first.zip(last).filter(|(a, b)| a < b);
        let marked = l.mark.or(points).or(self.arrange.range);
        marked.unwrap_or_else(|| {
            let map = self.now.session.sections();
            let from = tempo::last_line(&map, self.cursor, session::tempo::Section::measure);
            let bar = tempo::at(&map, from).measure();
            let to = tempo::frame(&map, tempo::beat(&map, from as f64) + bar);
            (from, to.max(from + 1))
        })
    }
    fn blocks_walk(&mut self, place: &Place, d: i32, more: bool) -> Result<()> {
        let blocks = self.now.session.blocks(place.owner, &place.param);
        let picked = &self.arrange.strands.blocks.picked;
        let mine = picked.iter().filter(|p| at_of(place, p.at) == **p);
        let mut times: Vec<u64> = mine.map(|p| p.at).collect();
        times.sort_unstable();
        let next = match (d > 0, times.first(), times.last()) {
            (true, _, Some(at)) => blocks.iter().find(|b| b.at > *at),
            (false, Some(at), _) => blocks.iter().rfind(|b| b.at < *at),
            // From the playhead on, the one there first.
            (true, ..) => blocks.iter().find(|b| b.end() > self.cursor),
            (false, ..) => blocks.iter().rfind(|b| b.at <= self.cursor),
        };
        let end = if d > 0 { blocks.last() } else { blocks.first() };
        let at = next.or(end).context(EMPTY)?.at;
        if !more {
            times.clear();
        }
        times.push(at);
        times.dedup();
        let picked = times.into_iter().map(|t| at_of(place, t)).collect();
        self.blocks_pick(picked);
        self.show_frame(at);
        self.blocks_say();
        Ok(())
    }
    fn blocks_keep(&mut self, all: &[At]) {
        let first = all.iter().map(|p| p.at).min().unwrap_or(0);
        let kept = all.iter().filter_map(|p| {
            Some(Kept {
                behind: p.at - first,
                param: p.param.clone(),
                owner: p.owner,
                block: self.blocks_get(p)?.clone(),
            })
        });
        self.arrange.strands.blocks.kept = kept.collect();
    }
    /// Copied blocks to the playhead. Those of one lane go into the lane with
    /// the keys, others into the lanes that they are from.
    fn blocks_paste(&mut self, place: &Place, d: Deed, linked: bool) -> Result<()> {
        let kept = self.arrange.strands.blocks.kept.clone();
        let one = kept
            .windows(2)
            .all(|w| (w[0].owner, &w[0].param) == (w[1].owner, &w[1].param));
        let at = self.cursor;
        let now = self.blocks_change(d, false, |s| {
            let mut out = vec![];
            for k in kept {
                let to = match one {
                    true => at_of(place, at + k.behind),
                    false => At {
                        owner: k.owner,
                        param: k.param,
                        at: at + k.behind,
                    },
                };
                s.lay_block(&to, k.block, linked)?;
                out.push(to);
            }
            Ok(out)
        })?;
        let n = arrange::count(now.len(), "automation clip");
        self.blocks_pick(now);
        self.status = match linked {
            true => said!("{n} pasted, linked where the original is still there", n),
            false => said!("{n} pasted   •   Ctrl+Z to undo", n),
        };
        Ok(())
    }
    /// A typed name.
    pub(super) fn blocks_named(&mut self, text: &str) -> Result<()> {
        let all = self.blocks_aim();
        ensure!(!all.is_empty(), NONE);
        let name = text.trim().to_string();
        self.blocks_change(Deed::Name, false, |s| {
            s.each_block(&all, true, |b| {
                let new = b.name != name;
                b.name.clone_from(&name);
                new
            })
        })?;
        self.blocks_say();
        Ok(())
    }
    /// The selected blocks in the status line.
    pub(super) fn blocks_say(&mut self) {
        let all = &self.arrange.strands.blocks.picked;
        let said = match &all[..] {
            [] => say("No automation clip selected").into(),
            [p] => {
                let Some(b) = self.blocks_get(p) else { return };
                let name = match b.name.is_empty() {
                    true => say("Automation clip"),
                    false => &b.name,
                };
                let secs = b.len as f64 / RATE as f64;
                let mut text = told!("{name}   •   {strand_time}   •   {secs:.2} s", name = own(name), strand_time = self.strand_time(b.at), secs);
                let links = self.now.session.links_of(b);
                if links > 1 {
                    text += &told!("   •   Linked with {links} more", links = links - 1);
                }
                if b.cycle.is_some() {
                    text += say("   •   Repeats");
                }
                if b.muted {
                    text += say("   •   Muted");
                }
                text.into()
            }
            all => said!("{all} automation clips selected", all = all.len()),
        };
        self.status = said;
    }
    /// Why something cannot be done now.
    pub(super) fn blocks_refusal(&self, place: &Place, d: Deed) -> Option<&'static str> {
        let s = &self.now.session;
        if place.param == Param::Tempo {
            return Some("The tempo has one free-form curve");
        }
        let looks = matches!(
            d,
            Deed::Mode
                | Deed::Step(_)
                | Deed::Extend(_)
                | Deed::All
                | Deed::Copy
                | Deed::Save
                | Deed::Points
                | Deed::Escape
                | Deed::More
        );
        if !looks && self.live.running {
            return Some(commands::LIVE);
        }
        if !looks && self.capturing() {
            return Some(commands::TAKING);
        }
        if let Some(why) = auto::fixed(s, place.owner, &place.param) {
            return Some(why);
        }
        if let Some(why) = self.blocks_time_refusal(place, d) {
            return why;
        }
        let some = !s.blocks(place.owner, &place.param).is_empty();
        let aim = self.blocks_aim();
        match d {
            Deed::Mode if place.cover => Some("A curve over the clips has points only"),
            Deed::Load => {
                let library = self.blocks_library();
                let none = library.map_or(true, |l| l.list().is_empty());
                none.then_some("Save an automation clip in the library first")
            }
            Deed::Mode | Deed::Make | Deed::Escape | Deed::More => None,
            Deed::Paste { .. } => {
                let kept = &self.arrange.strands.blocks.kept;
                kept.is_empty().then_some("Copy an automation clip first")
            }
            Deed::Step(_) | Deed::Extend(_) | Deed::All => (!some).then_some(EMPTY),
            Deed::Dissolve => (!some && aim.is_empty()).then_some(EMPTY),
            _ if aim.is_empty() => Some(NONE),
            Deed::Join if lanes_of(&aim).len() == aim.len() => {
                Some("Select two automation clips of one lane first")
            }
            Deed::Points if place.cover => Some("A curve over the clips has points only"),
            Deed::Shift(by) | Deed::ShiftFine(by) => {
                let first = aim.iter().map(|p| p.at).min().unwrap_or(0);
                let to = self.strand_step(first, by, matches!(d, Deed::ShiftFine(_)));
                (to == first).then_some("Already at the start")
            }
            Deed::Split => {
                let inside = |b: &Block| b.at < self.cursor && self.cursor < b.end();
                let some = aim.iter().any(|p| self.blocks_get(p).is_some_and(inside));
                (!some).then_some("The playhead is not inside of it")
            }
            Deed::Across(_) | Deed::Kind(_) if lanes_of(&aim).len() > 1 => {
                Some("Select automation clips of one lane")
            }
            Deed::Across(by) => match self.blocks_beside(place, by) {
                Ok(to) => auto::fixed(s, to.owner, &to.param),
                Err(_) => Some("No other lane there"),
            },
            Deed::Kind(by) => {
                let next = self.strand_kind_next(place, by);
                next.is_none()
                    .then_some("This setting has only one kind of curve")
            }
            Deed::Start(_)
            | Deed::End(_)
            | Deed::Slide(_)
            | Deed::Repeat
            | Deed::Round(_)
            | Deed::Stretch(_)
            | Deed::Reverse => {
                // The same edit on a copy says what is in its way.
                aim.iter().take(16).find_map(|p| {
                    let mut trial = s.held(p.owner, &p.param)?.clone();
                    let done = self.blocks_turn(d, p)(&mut trial, &s.ground(&p.param));
                    let e = done.err()?;
                    let known = e.downcast_ref::<&'static str>().copied();
                    Some(known.unwrap_or("This does not fit into the lane"))
                })
            }
            Deed::Unique => {
                let linked = |p: &At| self.blocks_get(p).is_some_and(|b| b.link != 0);
                (!aim.iter().any(linked)).then_some("This automation clip is not linked")
            }
            _ => None,
        }
    }
}
pub(super) fn at_of(p: &Place, at: u64) -> At {
    At {
        owner: p.owner,
        param: p.param.clone(),
        at,
    }
}
pub(super) fn later(p: &At, dt: i64) -> At {
    At {
        at: (p.at as i64 + dt).max(0) as u64,
        ..p.clone()
    }
}
pub(super) fn lanes_of(all: &[At]) -> Vec<(Owner, Param)> {
    let mut out: Vec<(Owner, Param)> = vec![];
    for p in all {
        if !out.iter().any(|x| x.0 == p.owner && x.1 == p.param) {
            out.push((p.owner, p.param.clone()));
        }
    }
    out
}
/// The kind of a lane by name.
pub(super) fn kind_of(layer: Option<Layer>) -> &'static str {
    match layer {
        None => "value",
        Some(Layer::Add) => "offset",
        Some(Layer::Scale) => "scale",
    }
}

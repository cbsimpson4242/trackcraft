// SPDX-License-Identifier: GPL-3.0-or-later
//! Take lanes: every take of a clip in a lane of its own below its track, and
//! the comp that is made by swiping over them. What a comp is, and how it gets
//! into the project's audio or notes, is in `session/takes.rs`.
use super::*;
use session::{
    edits::Cut,
    stretch::Progress,
    takes::{Place, Takes, FADE, MAX_FADE, MAX_REGIONS},
};

/// Height of one lane, and the most that are shown of one track at once.
pub const LANE: f32 = 26.;
pub const SHOWN: usize = 8;
/// How close to a boundary the pointer takes hold of it.
const NEAR: f32 = 5.;

/// Parts of the lanes that can be pointed at, by track, clip and take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// Opens or closes the lanes of a track, from the clip's title.
    Open(usize, usize),
    /// The switch that arms a track.
    Arm(usize),
    Take(usize, usize, usize),
    /// Hears one take alone.
    Alone(usize, usize, usize),
    /// Says how good a take is.
    Mark(usize, usize, usize),
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Grab {
    /// Not a drag yet.
    Press {
        take: usize,
        from: u64,
    },
    Swipe {
        take: usize,
        from: u64,
        to: u64,
    },
    Seam {
        region: usize,
        to: u64,
    },
}
struct Held {
    grab: Grab,
    x: f32,
    moved: bool,
    clip: (usize, usize),
}
#[derive(Default)]
pub struct Lanes {
    /// Tracks whose lanes are open.
    pub open: Vec<bool>,
    /// The lanes have the keys, and which take and region they are about.
    pub focus: bool,
    pub take: usize,
    pub region: usize,
    /// First lane in view.
    pub top: usize,
    /// A take that is heard alone: track, clip and take.
    pub alone: Option<(usize, usize, usize)>,
    /// Tracks that are being recorded, and the time that is.
    pub taping: Option<(Vec<usize>, u64, u64)>,
    /// The only time that is recorded.
    pub punch: Option<(u64, u64)>,
    held: Option<Held>,
}
impl Lanes {
    pub fn is_open(&self, track: usize) -> bool {
        self.open.get(track) == Some(&true)
    }
    /// What a swipe would choose if it ended now: clip, take, and frames of the
    /// comp. Or where a boundary would go.
    pub fn swipe(&self) -> Option<((usize, usize), usize, u64, u64)> {
        let h = self.held.as_ref()?;
        match h.grab {
            Grab::Swipe { take, from, to } => Some((h.clip, take, from.min(to), from.max(to))),
            _ => None,
        }
    }
    pub fn seam(&self) -> Option<((usize, usize), usize, u64)> {
        let h = self.held.as_ref()?;
        match h.grab {
            Grab::Seam { region, to } => Some((h.clip, region, to)),
            _ => None,
        }
    }
    /// Lanes that a track shows.
    pub fn count(&self, s: &Session, track: usize) -> usize {
        if !self.is_open(track) {
            return 0;
        }
        let clips = s.tracks.get(track).into_iter().flat_map(|t| &t.lane.clips);
        let counts = clips.filter_map(|c| Some(c.takes.as_ref()?.takes.len()));
        counts.max().unwrap_or(0).min(SHOWN)
    }
}
/// Timeline frame of the start of a comp.
pub fn zero(c: &session::Clip, t: &Takes) -> i64 {
    c.start as i64 - (c.offset as i64 - t.at as i64)
}

impl Studio {
    #[cfg(test)]
    fn arrange_punch(&self) -> Option<(u64, u64)> {
        self.panel.punch_in.zip(self.panel.punch_out)
    }
    /// The lanes of a slot are meant, and not those of a clip.
    fn slot_mode(&self) -> bool {
        self.live.lanes.focus && !self.arrange.focus
    }
    /// The lanes that have the keys: those below the grid of the launcher, or
    /// else those in the arrangement.
    fn lanes(&mut self) -> &mut Lanes {
        match self.slot_mode() {
            true => &mut self.live.lanes,
            false => &mut self.arrange.lanes_of,
        }
    }
    fn lanes_now(&self) -> &Lanes {
        match self.slot_mode() {
            true => &self.live.lanes,
            false => &self.arrange.lanes_of,
        }
    }
    /// The selected clip, or the chosen slot, and its takes.
    fn comp(&self) -> Result<((usize, usize), &Takes)> {
        let j = match self.slot_mode() {
            true => self.live.slot,
            false => self.now.clip,
        };
        let at = (self.now.track, j);
        Ok((at, self.now.session.takes(at.0, self.lanes_place(j))?))
    }
    fn lanes_place(&self, j: usize) -> Place {
        match self.slot_mode() {
            true => Place::Slot(j),
            false => Place::Clip(j),
        }
    }
    /// Where the comp of these takes begins: on the timeline, or in its slot.
    fn lanes_zero(&self, (i, j): (usize, usize), t: &Takes) -> i64 {
        let lane = &self.now.session.tracks[i].lane;
        match lane.at_place(self.lanes_place(j)) {
            Some(c) if self.slot_mode() => t.at as i64 - c.offset as i64,
            Some(c) => zero(c, t),
            None => 0,
        }
    }
    /// One undoable change to the clip that the lanes are about.
    fn lanes_change(
        &mut self,
        label: &str,
        change: impl FnOnce(&mut Session) -> Result<()>,
    ) -> Result<()> {
        match self.slot_mode() {
            true => self.grid_change(label, change),
            false => self.arrange_change(label, change),
        }
    }
    /// The lanes are open on the selected clip and have the keys.
    pub(super) fn lanes_ready(&self) -> bool {
        self.arrange.focus && self.arrange.lanes_of.focus && self.comp().is_ok()
    }
    /// The same for the lanes of a slot.
    pub(super) fn slot_lanes_ready(&self) -> bool {
        self.slot_mode() && self.grid_ready() && self.comp().is_ok()
    }
    /// Why nothing can be done with takes now.
    pub(super) fn lanes_refusal(&self) -> Option<&'static str> {
        if self.slot_mode() {
            return self.slot_lanes_refusal();
        }
        if self.live.running {
            return Some(commands::LIVE);
        }
        if self.capturing() {
            return Some(commands::TAKING);
        }
        let c = self.now.session.tracks.get(self.now.track);
        let c = c.and_then(|t| t.lane.clips.get(self.now.clip));
        c.is_none_or(|c| c.takes.is_none())
            .then_some("Select a clip that was recorded more than once first")
    }
    /// Keep the focus on takes that are there.
    pub(super) fn lanes_tidy(&mut self) {
        let count = self.now.session.tracks.len();
        self.arrange.lanes_of.open.resize(count, false);
        let clip = Place::Clip(self.now.clip);
        let slot = Place::Slot(self.live.slot);
        let s = &self.now.session;
        let seen = self.slot_lanes_shown();
        tidy(&mut self.arrange.lanes_of, s, self.now.track, clip, SHOWN);
        tidy(&mut self.live.lanes, s, self.now.track, slot, seen);
    }
    /// Show other takes of the slot. The chosen one stays in view.
    pub(super) fn lanes_scroll(&mut self, d: i32) -> Result<()> {
        if !self.slot_mode() {
            self.live.lanes.focus = true;
        }
        match self.comp() {
            Ok(_) => self.lanes_take(d),
            Err(_) => Ok(()),
        }
    }
    pub(super) fn lanes_say(&mut self) {
        let l = self.lanes_now();
        let (take, region) = (l.take, l.region);
        let Ok((_, t)) = self.comp() else { return };
        let Some((from, to, now)) = t.regions().nth(region) else {
            return;
        };
        let name = |k: usize| t.takes[k].name.clone();
        let secs = |f: u64| f as f64 / RATE as f64;
        self.status = format!(
            "{}   •   Region {} of {} plays {}, {:.2} to {:.2} s   •   Enter uses this take here",
            name(take),
            region + 1,
            t.comp.len(),
            now.map_or("nothing".into(), name),
            secs(from),
            secs(to),
        );
    }

    /// Show the takes below a track, or hide them.
    pub fn lanes_toggle(&mut self) -> Result<()> {
        let i = self.now.track;
        ensure!(i < self.now.session.tracks.len(), commands::NO_TRACKS);
        self.live.lanes.focus = false;
        self.lanes_tidy();
        let open = !self.arrange.lanes_of.is_open(i);
        self.lanes().open[i] = open;
        if open {
            let t = &self.now.session.tracks[i];
            let some = |c: &session::Clip| c.takes.is_some();
            ensure_open(&mut self.arrange.lanes_of, t.lane.clips.iter().any(some), i)?;
            if !t.lane.clips.get(self.now.clip).is_some_and(some) {
                self.now.clip = t.lane.clips.iter().position(some).unwrap_or(0);
                self.arrange.clips.clear();
            }
            self.lanes_enter()
        } else {
            self.lanes_leave()?;
            self.reveal_row(session::folders::Row::Track(i));
            self.status = "Takes hidden".into();
            Ok(())
        }
    }
    /// Give the lanes of the selected clip the keys.
    pub fn lanes_enter(&mut self) -> Result<()> {
        self.live.lanes.focus = false;
        self.lanes_tidy();
        let ((i, _), t) = self.comp()?;
        let region = t.region_at(self.comp_cursor().unwrap_or(0));
        let take = t.comp[region].take.map_or(0, usize::from);
        let l = &mut self.arrange.lanes_of;
        l.open[i] = true;
        (l.focus, l.region, l.take) = (true, region, take);
        self.arrange.strands.focus = false;
        self.arrange.focus = true;
        self.inspector.focus = false;
        self.lanes_tidy();
        self.reveal_row(session::folders::Row::Track(i));
        self.lanes_say();
        Ok(())
    }
    pub fn lanes_leave(&mut self) -> Result<()> {
        if self.lanes().held.take().is_some() {
            self.status = "Cancelled. Nothing changed".into();
            return Ok(());
        }
        if self.slot_mode() {
            return self.slot_lanes_leave();
        }
        self.lanes().focus = false;
        self.lanes_alone(None)?;
        self.status = "Keys go to the arrangement".into();
        Ok(())
    }
    /// The playhead as a frame of the comp, if it is inside.
    fn comp_cursor(&self) -> Option<u64> {
        let (at, t) = self.comp().ok()?;
        let cursor = match self.slot_mode() {
            // Where the clip in the slot plays.
            true => self.live.within(at.0, at.1)?,
            false => self.cursor,
        };
        let here = u64::try_from(cursor as i64 - self.lanes_zero(at, t)).ok()?;
        (here < t.len).then_some(here)
    }

    // --------------------------------------------------------------- keys

    pub(super) fn lanes_take(&mut self, d: i32) -> Result<()> {
        let count = self.comp()?.1.takes.len() as i32;
        let l = self.lanes();
        l.take = (l.take as i32 + d).clamp(0, count - 1) as usize;
        self.lanes_tidy();
        // Whoever listens to one take goes on with the next.
        if self.lanes_now().alone.is_some() {
            self.lanes_alone_here()?;
        }
        self.lanes_say();
        Ok(())
    }
    pub(super) fn lanes_region(&mut self, d: i32) -> Result<()> {
        let (at, t) = self.comp()?;
        let count = t.comp.len() as i32;
        let region = (self.lanes_now().region as i32 + d).clamp(0, count - 1) as usize;
        let from = t.comp[region].from as i64;
        let c = self.now.session.tracks[at.0].lane.clips.get(at.1);
        let c = c.filter(|_| !self.slot_mode());
        let frame = c.map(|c| (zero(c, t) + from).max(c.start as i64) as u64);
        self.lanes().region = region;
        if let Some(frame) = frame {
            self.show_frame(frame);
        }
        self.lanes_say();
        Ok(())
    }
    /// One undoable change to the takes of the selected clip.
    fn lanes_edit(
        &mut self,
        label: &str,
        edit: impl FnOnce(&mut Takes) -> Result<Vec<(u64, u64)>>,
    ) -> Result<()> {
        let (i, j) = self.comp()?.0;
        let p = self.lanes_place(j);
        self.lanes_change(label, |s| s.edit_takes(i, p, edit))?;
        self.lanes_tidy();
        Ok(())
    }
    /// The focused take sounds in the focused region.
    pub(super) fn lanes_use(&mut self) -> Result<()> {
        let l = self.lanes_now();
        let (take, region) = (l.take, l.region);
        let (_, t) = self.comp()?;
        let (from, to, now) = t.regions().nth(region).context("Choose a region")?;
        ensure!(now != Some(take), "This take is playing here already");
        self.lanes_choose(take, from, to)
    }
    /// The same over the marked time, or all of the clip.
    pub(super) fn lanes_use_marked(&mut self) -> Result<()> {
        let take = self.lanes_now().take;
        let (at, t) = self.comp()?;
        let zero = self.lanes_zero(at, t);
        // Time is marked in the arrangement alone.
        let range = self.arrange.range.filter(|_| !self.slot_mode());
        let part = range.map(|(a, b)| {
            let at = |f: u64| (f as i64 - zero).clamp(0, t.len as i64) as u64;
            (at(a), at(b))
        });
        let (from, to) = part.filter(|p| p.0 < p.1).unwrap_or((0, t.len));
        self.lanes_choose(take, from, to)
    }
    fn lanes_choose(&mut self, take: usize, from: u64, to: u64) -> Result<()> {
        let name = self.comp()?.1.takes[take].name.clone();
        self.lanes_edit("Comp", |t| {
            t.choose(from, to, Some(take))?;
            Ok(vec![(from, to)])
        })?;
        let (_, t) = self.comp()?;
        let region = t.region_at(from);
        let l = self.lanes();
        (l.take, l.region) = (take, region);
        self.lanes_tidy();
        self.status = format!("{name} plays here   •   Ctrl+Z to undo");
        Ok(())
    }
    /// Move the start of the focused region.
    pub(super) fn lanes_shift(&mut self, d: i32, fine: bool) -> Result<()> {
        let region = self.lanes_now().region;
        let (at, t) = self.comp()?;
        ensure!(region > 0, "The first region begins with the clip");
        let zero = self.lanes_zero(at, t);
        let now = (zero + t.comp[region].from as i64).max(0) as u64;
        let step = self.lanes_step(now, d, fine);
        let to = (step as i64 - zero).max(0) as u64;
        self.lanes_edit("Move a comp boundary", |t| Ok(vec![t.shift(region, to)?]))?;
        self.lanes_say();
        Ok(())
    }
    /// The next line of the grid, or a millisecond on.
    fn lanes_step(&self, at: u64, d: i32, fine: bool) -> u64 {
        if fine {
            return (at as i64 + d as i64 * RATE as i64 / 1000).max(0) as u64;
        }
        if self.slot_mode() {
            return self.slot_line(at as f64, d);
        }
        let map = self.now.session.sections();
        (0..d.unsigned_abs()).fold(at, |at, _| match d > 0 {
            true => tempo::next_line(&map, at, |_| 0.25),
            false => tempo::last_line(&map, at.saturating_sub(1), |_| 0.25),
        })
    }
    pub(super) fn lanes_split(&mut self) -> Result<()> {
        let at = self.comp_cursor();
        let at = at.context(match self.slot_mode() {
            true => "Launch this slot first. It is cut where it plays",
            false => "Move the playhead inside the clip",
        })?;
        self.lanes_cut("Split a comp region", vec![at])
    }
    pub(super) fn lanes_split_at(&mut self, cut: Cut) -> Result<()> {
        let take = self.lanes_now().take;
        let ((i, j), _) = self.comp()?;
        let s = &self.now.session;
        let at = s.comp_cuts(i, self.lanes_place(j), Some(take), cut, &Progress::default())?;
        ensure!(!at.is_empty(), "There is nothing to split at in this clip");
        let label = match cut {
            Cut::Onsets => "Split takes at onsets",
            _ => "Split takes at bars",
        };
        self.lanes_cut(label, at)
    }
    fn lanes_cut(&mut self, label: &str, at: Vec<u64>) -> Result<()> {
        let mut count = 0;
        self.lanes_edit(label, |t| {
            count = t.cut(at);
            ensure!(count > 0, "This is split already");
            ensure!(
                t.comp.len() <= MAX_REGIONS,
                "A comp has up to {MAX_REGIONS} regions. Join some first"
            );
            Ok(vec![])
        })?;
        let regions = self.comp()?.1.comp.len();
        self.status = format!("{regions} regions   •   Left and Right choose one, Enter its take");
        Ok(())
    }
    pub(super) fn lanes_join(&mut self) -> Result<()> {
        let region = self.lanes_now().region;
        let (from, to, _) = self.comp()?.1.regions().nth(region).context("No region")?;
        self.lanes_edit("Join comp regions", |t| {
            t.join(region)?;
            Ok(vec![(from, to)])
        })?;
        self.lanes().region = region.saturating_sub(1);
        self.lanes_say();
        Ok(())
    }
    pub(super) fn lanes_rest(&mut self) -> Result<()> {
        let region = self.lanes_now().region;
        let (from, to, _) = self.comp()?.1.regions().nth(region).context("No region")?;
        self.lanes_edit("Silence a comp region", |t| {
            t.choose(from, to, None)?;
            Ok(vec![(from, to)])
        })
    }
    pub(super) fn lanes_fade(&mut self, d: i32) -> Result<()> {
        let place = Place::Clip(self.comp()?.0 .1);
        ensure!(
            !self.now.session.tracks[self.now.track].lane.keys_at(place),
            "Notes are joined without a crossfade"
        );
        const STEPS: [u32; 10] = [0, 48, 96, 240, FADE, 960, 2_400, 4_800, 9_600, MAX_FADE];
        let now = self.comp()?.1.fade;
        let next = match d > 0 {
            true => STEPS.into_iter().find(|s| *s > now),
            false => STEPS.into_iter().rev().find(|s| *s < now),
        };
        let next = next.context("No longer or shorter crossfade")?;
        self.lanes_edit("Comp crossfade", |t| {
            t.fade = next;
            Ok(vec![])
        })?;
        self.status = format!("Joins fade over {} ms", next as f64 * 1000. / RATE as f64);
        Ok(())
    }
    /// The length of the joins, for the Takes page.
    pub(super) fn lanes_fade_text(&self) -> String {
        match self.comp() {
            Ok((_, t)) => format!("{} ms", t.fade as f64 * 1000. / RATE as f64),
            Err(_) => "-".into(),
        }
    }
    pub(super) fn lanes_remove(&mut self) -> Result<()> {
        let take = self.lanes_now().take;
        let ((i, j), t) = self.comp()?;
        let name = t.takes[take].name.clone();
        self.lanes_alone(None)?;
        let p = self.lanes_place(j);
        self.lanes_change("Remove a take", |s| s.remove_take(i, p, take))?;
        self.lanes_tidy();
        self.status = format!("{name} removed   •   Ctrl+Z to undo");
        Ok(())
    }
    pub fn lanes_flatten(&mut self) -> Result<()> {
        let ((i, j), t) = self.comp()?;
        let written = t.flat;
        let p = self.lanes_place(j);
        self.lanes_alone(None)?;
        if written {
            self.lanes_change("Remove all takes", |s| s.drop_takes(i, p))?;
            self.lanes().focus = false;
            self.status = "The takes are gone. The clip plays on   •   Ctrl+Z to undo".into();
            return Ok(());
        }
        self.lanes_change("Flatten comp", |s| s.flatten_takes(i, p))?;
        let stay = self.now.session.takes(i, p).is_ok();
        self.status = match stay {
            true => {
                "An ordinary clip now   •   Its takes stay until you flatten it again   •   Ctrl+Z to undo"
            }
            false => "Its events play on without the takes   •   Ctrl+Z to undo",
        }
        .into();
        if !stay {
            self.lanes().focus = false;
        }
        Ok(())
    }

    // ------------------------------------------------------------ audition

    /// Hear the focused take alone, or the comp again.
    pub(super) fn lanes_audition(&mut self) -> Result<()> {
        let ((i, j), _) = self.comp()?;
        let me = (i, j, self.lanes_now().take);
        match self.lanes_now().alone {
            Some(now) if now == me => self.lanes_alone(None)?,
            _ => self.lanes_alone(Some(me))?,
        }
        self.status = match self.lanes_now().alone {
            Some(_) => "This take is heard alone   •   Again for the comp",
            None => "The comp is heard",
        }
        .into();
        Ok(())
    }
    fn lanes_alone_here(&mut self) -> Result<()> {
        let ((i, j), _) = self.comp()?;
        let take = self.lanes_now().take;
        self.lanes_alone(Some((i, j, take)))
    }
    pub(super) fn lanes_alone(&mut self, what: Option<(usize, usize, usize)>) -> Result<()> {
        if self.lanes_now().alone == what {
            return Ok(());
        }
        self.lanes().alone = what;
        if self.slot_mode() {
            // The slot plays on with it, or with its comp.
            return self.live_sync().map(|_| ());
        }
        if self.recording() || self.live.running {
            return Ok(());
        }
        let view = self.lanes_heard()?;
        let Some(p) = &self.play else { return Ok(()) };
        let s = view.as_ref().unwrap_or(&self.now.session);
        if !p.replace_graph(s, self.looping)? {
            self.pause()?;
            self.start_playing()?;
        }
        Ok(())
    }
    /// The project as it is heard while one take plays alone. It is never
    /// saved or exported like this.
    pub(super) fn lanes_heard(&self) -> Result<Option<Session>> {
        let Some((i, j, k)) = self.arrange.lanes_of.alone else {
            return Ok(None);
        };
        if self.now.session.takes(i, Place::Clip(j)).is_err() {
            return Ok(None);
        }
        let mut s = self.now.session.clone();
        s.edit_takes(i, Place::Clip(j), |t| {
            ensure!(k < t.takes.len(), "This take is gone");
            t.choose(0, t.len, Some(k))?;
            Ok(vec![(0, t.len)])
        })?;
        // It is for whoever listens, and not for the mix.
        let lane = &mut s.tracks[i].lane;
        (lane.routing.cue, lane.mute) = (true, true);
        Ok(Some(s))
    }

    // ------------------------------------------------------------- pointer

    fn lanes_pick(&mut self, i: usize, j: usize, take: Option<usize>) {
        if self.slot_mode() {
            if let Some(take) = take {
                self.live.lanes.take = take;
            }
            return self.lanes_tidy();
        }
        if (self.now.track, self.now.clip) != (i, j) {
            self.finish_write();
            (self.now.track, self.now.clip) = (i, j);
            self.arrange.clips.clear();
            self.arrange.tracks.clear();
            self.arrange.folder = None;
        }
        self.arrange.on = arrange::On::Clips;
        self.arrange.focus = true;
        self.inspector.focus = false;
        let l = self.lanes();
        l.focus = true;
        if let Some(take) = take {
            l.take = take;
        }
        self.lanes_tidy();
    }
    /// A frame of the comp under the pointer. Alt leaves the grid alone.
    fn lanes_at(&self, x: f32) -> Option<u64> {
        let (left, wide, start, span) = self.lanes_view()?;
        let (at, t) = self.comp().ok()?;
        let part = ((x - left) / wide.max(1.)) as f64;
        let raw = (start as f64 + part * span as f64).max(0.);
        let frame = match self.midi.roll.mods.alt {
            true => raw.round() as u64,
            false if self.slot_mode() => self.slot_line(raw, 0),
            false => self.grid(raw),
        };
        Some((frame as i64 - self.lanes_zero(at, t)).clamp(0, t.len as i64) as u64)
    }
    /// Left edge and width of the lanes on the screen, and the first frame and
    /// the number of frames that they show.
    fn lanes_view(&self) -> Option<(f32, f32, u64, u64)> {
        if self.slot_mode() {
            return self.slot_lanes_view();
        }
        let h = self.ruler()?;
        Some((h.x, h.w, self.start, self.span))
    }
    /// The boundary under the pointer.
    fn lanes_seam(&self, x: f32) -> Option<usize> {
        let (left, wide, start, span) = self.lanes_view()?;
        let (here, t) = self.comp().ok()?;
        let zero = self.lanes_zero(here, t);
        let at = |f: u64| {
            let f = (zero + f as i64) as f64 - start as f64;
            left + (f / span.max(1) as f64) as f32 * wide
        };
        let near = |k: &usize| (at(t.comp[*k].from) - x).abs() <= NEAR;
        let far = |k: &usize| ((at(t.comp[*k].from) - x).abs() * 100.) as i32;
        (1..t.comp.len()).filter(near).min_by_key(far)
    }
    pub(super) fn lanes_press(&mut self, part: Part, x: f32) -> Result<()> {
        let (i, j, k) = match part {
            Part::Arm(i) => {
                ensure!(!self.capturing(), commands::TAKING);
                return self.arm(i);
            }
            Part::Open(i, j) => {
                self.lanes_pick(i, j, None);
                return self.lanes_toggle();
            }
            Part::Alone(i, j, k) => {
                self.lanes_pick(i, j, Some(k));
                return self.lanes_audition();
            }
            Part::Mark(i, j, k) => {
                self.lanes_pick(i, j, Some(k));
                // A click adds one, so there is nothing to ask.
                return choices::by_steps(|| self.lanes_mark(1));
            }
            Part::Take(i, j, k) => (i, j, k),
        };
        let slot = self.slot_mode();
        ensure!(slot || !self.live.running, "Stop the performance before editing");
        ensure!(!self.capturing(), commands::TAKING);
        if self.now.session.takes(i, self.lanes_place(j)).is_err() {
            return Ok(());
        }
        self.lanes_pick(i, j, Some(k));
        let Some(from) = self.lanes_at(x) else {
            return Ok(());
        };
        let grab = match self.lanes_seam(x) {
            Some(region) => Grab::Seam { region, to: from },
            None => Grab::Press { take: k, from },
        };
        self.lanes().held = Some(Held {
            grab,
            x,
            moved: false,
            clip: (i, j),
        });
        Ok(())
    }
    pub(super) fn lanes_motion(&mut self, x: f32) -> bool {
        if self.lanes_now().held.is_none() {
            return false;
        }
        let Some(at) = self.lanes_at(x) else {
            return true;
        };
        if let Some(h) = &mut self.lanes().held {
            h.moved |= (x - h.x).abs() >= 3.;
            h.grab = match h.grab {
                Grab::Press { .. } | Grab::Seam { .. } if !h.moved => h.grab,
                Grab::Press { take, from } | Grab::Swipe { take, from, .. } => {
                    Grab::Swipe { take, from, to: at }
                }
                Grab::Seam { region, .. } => Grab::Seam { region, to: at },
            };
        }
        true
    }
    pub(super) fn lanes_release(&mut self) -> Result<bool> {
        let Some(h) = self.lanes().held.take() else {
            return Ok(false);
        };
        if self.comp().map_or(true, |c| c.0 != h.clip) {
            return Ok(true);
        }
        match h.grab {
            Grab::Press { take, .. } => {
                // A click gives the region under the pointer to this take.
                let Some(raw) = self.lanes_raw(h.x) else {
                    return Ok(true);
                };
                let (_, t) = self.comp()?;
                let region = t.region_at(raw);
                let l = self.lanes();
                (l.region, l.take) = (region, take);
                let now = self.comp()?.1.comp[region].take;
                match now == Some(take as u16) {
                    true => self.lanes_say(),
                    false => self.lanes_use()?,
                }
            }
            Grab::Swipe { take, from, to } if from != to => {
                self.lanes_choose(take, from.min(to), from.max(to))?;
            }
            Grab::Seam { region, to } => {
                self.lanes().region = region;
                if h.moved {
                    self.lanes_edit("Move a comp boundary", |t| Ok(vec![t.shift(region, to)?]))?;
                }
                self.lanes_say();
            }
            Grab::Swipe { .. } => {}
        }
        Ok(true)
    }
    fn lanes_raw(&self, x: f32) -> Option<u64> {
        let (left, wide, start, span) = self.lanes_view()?;
        let (at, t) = self.comp().ok()?;
        let part = ((x - left) / wide.max(1.)) as f64;
        let frame = start as i64 + (part * span as f64) as i64;
        Some((frame - self.lanes_zero(at, t)).clamp(0, t.len as i64 - 1) as u64)
    }
    pub(super) fn lanes_secondary(&mut self, part: Part) -> Result<()> {
        match part {
            Part::Take(i, j, k) | Part::Alone(i, j, k) => {
                self.lanes_pick(i, j, Some(k));
                self.lanes_audition()
            }
            Part::Mark(i, j, k) => {
                self.lanes_pick(i, j, Some(k));
                self.lanes_mark(-1)
            }
            Part::Arm(i) => self.source_step(i, 1),
            Part::Open(i, j) => {
                self.lanes_pick(i, j, None);
                self.lanes_say();
                Ok(())
            }
        }
    }
    /// Another take plays throughout a slot of the launcher.
    pub(super) fn slot_take(&mut self, i: usize, j: usize, d: i32) -> Result<()> {
        let t = self.now.session.takes(i, Place::Slot(j))?;
        let (now, count) = (t.whole(), t.takes.len());
        let step = || Ok((now.map_or(-1, |k| k as i32) + d).rem_euclid(count as i32) as usize);
        let next = choices::choose(now, count, |k| t.takes[k].name.clone(), step)?;
        let name = t.takes[next].name.clone();
        self.grid_change(&format!("{name} plays in this slot"), |s| {
            s.edit_takes(i, Place::Slot(j), |t| {
                t.choose(0, t.len, Some(next))?;
                Ok(vec![(0, t.len)])
            })
        })
    }
}
/// Keep the lanes of a clip or a slot within what it has.
fn tidy(l: &mut Lanes, s: &Session, track: usize, p: Place, seen: usize) {
    match s.takes(track, p) {
        Ok(t) => {
            let (takes, regions) = (t.takes.len(), t.comp.len());
            l.take = l.take.min(takes - 1);
            l.region = l.region.min(regions - 1);
            l.top = l.top.min(takes.saturating_sub(seen));
            l.top = l.top.min(l.take).max((l.take + 1).saturating_sub(seen));
        }
        Err(_) => l.top = 0,
    }
    if let Some((i, j, k)) = l.alone {
        let place = match p {
            Place::Clip(_) => Place::Clip(j),
            Place::Slot(_) => Place::Slot(j),
        };
        if s.takes(i, place).map_or(true, |t| k >= t.takes.len()) {
            l.alone = None;
        }
    }
}
fn ensure_open(l: &mut Lanes, some: bool, i: usize) -> Result<()> {
    if !some {
        l.open[i] = false;
        anyhow::bail!("Record over a clip again, and its takes are shown here");
    }
    Ok(())
}
/// Reasons and rows of the registry use these.
impl Studio {
    pub(super) fn lanes_bars(&mut self) -> Result<()> {
        self.lanes_split_at(Cut::Grid(0.))
    }
    pub(super) fn lanes_onsets(&mut self) -> Result<()> {
        self.lanes_split_at(Cut::Onsets)
    }
    /// Say how good the focused take is. Past the best mark there is none.
    pub(super) fn lanes_mark(&mut self, d: i32) -> Result<()> {
        let k = self.lanes_now().take;
        let ((i, j), t) = self.comp()?;
        let now = t.takes.get(k).context("Choose one of the takes")?.mark;
        let name = |m: usize| match m {
            0 => "No mark".to_string(),
            m => m.to_string(),
        };
        let most = usize::from(session::takes::rounds::MARKS);
        let next = choices::pick(now.into(), d, most + 1, name)?;
        self.mark_at(i, self.lanes_place(j), k, next as u8)
    }
    /// The take with the best mark plays all through the clip.
    pub(super) fn lanes_best(&mut self) -> Result<()> {
        let (_, t) = self.comp()?;
        let k = t.best().context("No take of this clip has a mark yet")?;
        ensure!(t.whole() != Some(k), "The best take plays already");
        let len = t.len;
        self.lanes_choose(k, 0, len)
    }
}

#[cfg(test)]
impl Studio {
    /// A few takes of one clip and a comp of them, with their lanes open.
    pub fn lanes_for_tests(&mut self) -> Result<()> {
        use session::takes::{Pass, Take};
        let i = self.now.track;
        let keys = self.now.session.tracks[i].takes_notes();
        let pass = |k: u8| Pass {
            start: 0,
            len: 48_000,
            take: Take {
                from: (!keys).then_some(k as u64 * 1_000),
                notes: match keys {
                    true => vec![session::Note {
                        tick: 0,
                        key: 50 + k,
                        len: 200,
                        velocity: 90,
                        expression: Default::default(),
                        ops: Default::default(),
                    }],
                    false => vec![],
                },
                ..Take::default()
            },
            over: false,
        };
        let j = self.now.session.lay_passes(i, &[0, 1, 2].map(pass))?[0];
        self.now.clip = j;
        self.now.session.edit_takes(i, Place::Clip(j), |t| {
            t.choose(10_000, 30_000, Some(1))?;
            Ok(vec![(10_000, 30_000)])
        })?;
        self.arrange.focus = true;
        self.arrange_refresh();
        self.lanes_toggle()
    }
}
#[cfg(test)]
#[path = "takes_tests.rs"]
mod tests;

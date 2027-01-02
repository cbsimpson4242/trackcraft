// SPDX-License-Identifier: GPL-3.0-or-later
//! What the row of a folder shows of its tracks, as something to work on. A
//! block is a stretch of time that clips of the folder fill without a gap
//! between them. Choosing one chooses all of its clips, so that whatever is
//! done to clips is done to them.
use super::*;

/// A block that the pointer has.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Whole {
    folder: u16,
    span: (u64, u64),
    /// It was selected before a press with Ctrl, which may take it out.
    again: bool,
}

impl Studio {
    fn block_name(&self, id: u16) -> String {
        let f = self.now.session.folder(id);
        f.map_or(String::new(), |f| f.name.clone())
    }
    /// The folder that keys go through block by block, and the block of it that
    /// is selected.
    fn block_here(&self) -> Option<(u16, Option<usize>)> {
        let s = &self.now.session;
        let clips = self.picked();
        // The track with the focus may be out of sight in a folder.
        let hidden = || {
            let l = self
                .arrange
                .rows
                .get(self.row_of(Row::Track(self.now.track))?)?;
            match l.row {
                Row::Folder(k) => Some(s.folders[k].id),
                _ => None,
            }
        };
        let group = self.arrange.group.filter(|id| s.folder(*id).is_some());
        for id in [group, self.arrange.folder, hidden()].into_iter().flatten() {
            let whole = |b: &(u64, u64)| {
                let own = s.folder_clips(id, *b);
                clips.iter().all(|c| own.contains(c)) && s.stand_for(&clips, &own)
            };
            let at = s.folder_blocks(id).iter().position(whole);
            if at.is_some() || Some(id) != group {
                return Some((id, at.filter(|_| self.arrange.folder.is_none())));
            }
        }
        None
    }
    /// Select a block, alone or with what is selected already.
    fn block_pick(&mut self, id: u16, span: (u64, u64), more: bool) {
        let mut clips = self.now.session.folder_clips(id, span);
        let n = clips.len();
        if more {
            clips.extend(self.picked());
        }
        let first = clips.first().copied();
        if let (false, Some((i, j))) = (more, first) {
            if i != self.now.track {
                self.finish_write();
                self.envelope.mode = 0;
            }
            (self.now.track, self.now.clip) = (i, j);
        }
        self.pick_clips(clips);
        self.arrange.group = Some(id);
        let s = &self.now.session;
        let tracks: Vec<usize> = s.folder_tracks(id).collect();
        let bus = s.folder(id).map_or(0, |f| f.bus);
        let mut lanes = s.folder_lanes(&tracks);
        lanes.retain(|l| l.0 == crate::audio::automation::Owner::Bus(bus));
        let along = match lanes.len() {
            0 => String::new(),
            n => told!(", with {count} of the folder", count = count(n, "lane")),
        };
        self.status = said!(
            "{count} in {block_name} selected{along}",
            count = count(self.picked().len().max(n), "clip"),
            block_name = self.block_name(id),
            along
        );
    }
    /// The next or the previous block for the keys. False if they are not about
    /// a folder.
    pub(super) fn block_step(&mut self, d: i32, more: bool) -> Result<bool> {
        let Some((id, here)) = self.block_here() else {
            return Ok(false);
        };
        self.editable()?;
        self.release()?;
        let blocks = self.now.session.folder_blocks(id);
        let beside = |n: usize| n.checked_add_signed(d.signum() as isize);
        let next = match here {
            Some(n) => beside(n),
            // The one at the playhead or behind it, or ahead of it.
            None if d > 0 => blocks.iter().position(|b| b.1 > self.cursor),
            None => blocks.iter().rposition(|b| b.0 < self.cursor),
        };
        let found = next.and_then(|n| Some((n, *blocks.get(n)?)));
        let (n, span) = found.context("No clips of this folder in that direction")?;
        self.block_pick(id, span, more);
        self.bring_time(span);
        self.status = said!("Block {number} of {blocks}   •   {status}", number = n + 1, blocks = blocks.len(), status = self.status);
        Ok(true)
    }
    /// Scroll so that a stretch of time is in view.
    pub(in crate::studio) fn bring_time(&mut self, (from, to): (u64, u64)) {
        if from < self.start || to > self.start + self.span {
            let last = self.song().saturating_sub(self.span);
            self.start = from.saturating_sub(self.span / 8).min(last);
        }
    }
    pub(super) fn block_press(&mut self, row: usize, n: usize, x: f32, y: f32) -> Result<()> {
        let line = self.arrange.rows.get(row).map(|l| l.row);
        let Some(Row::Folder(k)) = line else {
            return Ok(());
        };
        let id = self.now.session.folders[k].id;
        let blocks = self.now.session.folder_blocks(id);
        let Some(&span) = blocks.get(n) else {
            return Ok(());
        };
        let mods = self.midi.roll.mods;
        if self.wave.twice() && !mods.ctrl && !mods.shift {
            return self.fold_toggle(id);
        }
        self.editable()?;
        // The one clip that is always selected counts once it was meant.
        let meant = self.arrange.focus && self.arrange.on == On::Clips;
        self.arrange.focus = true;
        self.arrange.lanes_of.focus = false;
        self.arrange.strands.focus = false;
        let old = if meant { self.picked() } else { vec![] };
        let clips = self.now.session.folder_clips(id, span);
        let again = clips.iter().all(|c| old.contains(c));
        self.arrange.toggled = None;
        self.arrange.folder = None;
        self.wave.extent = None;
        if mods.shift && !mods.ctrl {
            // Everything between the last block and this one.
            let at = self.block_here().filter(|b| b.0 == id).and_then(|b| b.1);
            let from = at.map_or(span, |n| blocks[n]);
            self.block_pick(id, (from.0.min(span.0), from.1.max(span.1)), true);
            return Ok(());
        }
        let adds = mods.ctrl && !mods.alt;
        if !again {
            self.block_pick(id, span, adds && meant);
        }
        self.arrange.on = On::Clips;
        self.arrange.tracks.clear();
        self.arrange.group = Some(id);
        self.arrange.ghost = None;
        let first = clips.iter().min_by_key(|c| {
            let start = self.now.session.tracks[c.0].lane.clips[c.1].start;
            (start, **c)
        });
        let &(i, j) = first.context("The clips are gone")?;
        (self.now.track, self.now.clip) = (i, j);
        // From here on it goes as a drag of the first of its clips.
        self.arrange_hold(Clip(i, j), x, y);
        self.arrange.whole = Some(Whole {
            folder: id,
            span,
            again: again && adds,
        });
        self.drag = Some(Drag {
            hit: Hit {
                action: Clip(i, j),
                x,
                y,
                w: 1.,
                h: 1.,
            },
            x,
            y,
            base: self.now.clone(),
            changed: false,
        });
        Ok(())
    }
    /// A block was clicked and not dragged. True if nothing is left to do.
    pub(super) fn block_clicked(&mut self, w: Whole, x: f32) -> Result<bool> {
        let mods = self.midi.roll.mods;
        let clips = self.now.session.folder_clips(w.folder, w.span);
        if mods.ctrl && mods.alt {
            let mut tracks: Vec<usize> = clips.iter().map(|c| c.0).collect();
            tracks.dedup();
            self.tool_cut(&tracks, &[self.at(x)])?;
            return Ok(true);
        }
        if mods.ctrl {
            if w.again {
                let mut left = self.picked();
                left.retain(|c| !clips.contains(c));
                if let Some(last) = left.last() {
                    (self.now.track, self.now.clip) = *last;
                }
                self.pick_clips(left);
                self.status = said!("{count} selected", count = count(self.arrange.clips.len(), "clip"));
            }
            return Ok(true);
        }
        self.block_pick(w.folder, w.span, false);
        Ok(false)
    }
    /// Whether all clips of a folder in a stretch of time are selected.
    pub fn block_picked(&self, id: u16, span: (u64, u64)) -> bool {
        let a = &self.arrange;
        let one = [(self.now.track, self.now.clip)];
        let clips: &[(usize, usize)] = match a.clips.is_empty() {
            true if a.group == Some(id) => &one,
            _ => &a.clips,
        };
        let s = &self.now.session;
        a.on == On::Clips && s.stand_for(clips, &s.folder_clips(id, span))
    }
}

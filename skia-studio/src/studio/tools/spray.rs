// SPDX-License-Identifier: GPL-3.0-or-later
//! The spray tool in the arrangement: copies of the selected clips along the
//! way of the pointer. `roll/spray.rs` has its settings, its dice and what it
//! does among notes.
//!
//! A copy goes to the track under the pointer if clips of its kind can lie
//! there, and else to the track that it comes from. Like any clip that is
//! moved, it covers what lies there already. Copies of notes stray in pitch by
//! steps of the key at their place, or by semitones without one, except those
//! of drums, and their loudest note gets the velocity that the dice say. Copies
//! of audio keep their pitch, and are turned down by as much.
use super::*;
use arrange::count;
use roll::tools::spray::{Dab, Spray, Way};
use session::tempo;

/// As many copies come from one stroke.
pub const MOST: usize = 256;
/// The loudest velocity there is.
const FULL: f32 = 127.;

/// One copy on its way.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drop {
    /// The clip that it is of.
    pub of: (usize, usize),
    pub track: usize,
    pub start: u64,
    pub len: u64,
    pub dab: Dab,
}
pub struct Stroke {
    way: Way,
    salt: u64,
    /// Quarter notes from one to the next.
    gap: f64,
    from: Vec<(usize, usize)>,
    pub drops: Vec<Drop>,
}

impl Studio {
    /// Rows of the arrangement, and parts of one.
    fn spray_row(&self, y: f32) -> f64 {
        let h = self.spot(0., y).1;
        let Some(row) = self.arrange.row_at(h) else {
            let below = h >= 0.;
            return if below {
                self.arrange.rows.len() as f64 - 0.5
            } else {
                0.
            };
        };
        let tall = self.arrange.heights.get(row).map_or(1., |h| h.max(1.));
        row as f64 + f64::from(((h - self.arrange.above(row)) / tall).clamp(0., 0.999))
    }
    fn spray_begin(&mut self, frame: f64, row: f64) -> Result<Stroke> {
        let from = self.picked();
        ensure!(!from.is_empty(), "Select the clips to scatter first");
        let map = self.now.session.sections();
        let beat = tempo::beat(&map, frame);
        let bar = self.now.session.section(frame as u64).measure();
        let gap = bar / f64::from(self.midi.roll.tools.spray.density.max(1));
        let first = self.grid(frame);
        let mut s = Stroke {
            way: Way::new((beat / gap, row * 4.)),
            salt: Spray::salt(first, row as u64),
            gap,
            from,
            drops: vec![],
        };
        self.spray_to(&mut s, frame, row);
        Ok(s)
    }
    pub(super) fn spray_press(&mut self, x: f32, y: f32) -> Result<()> {
        self.arrange.focus = true;
        self.inspector.focus = false;
        self.editable()?;
        let s = self.spray_begin(self.spot(x, y).0, self.spray_row(y))?;
        self.hands.stroke = Some(super::Stroke::Spray(s));
        Ok(())
    }
    pub(super) fn spray_stroke(&mut self, s: &mut Stroke, x: f32, y: f32) {
        self.spray_to(s, self.spot(x, y).0, self.spray_row(y));
    }
    fn spray_to(&mut self, s: &mut Stroke, frame: f64, row: f64) {
        let settings = self.midi.roll.tools.spray;
        let map = self.now.session.sections();
        let to = (tempo::beat(&map, frame) / s.gap, row * 4.);
        for (k, at, row) in s.way.to(to) {
            if s.drops.len() == MOST {
                break;
            }
            let dab = settings.dab(s.salt, k);
            let of = s.from[(dab.pick % s.from.len() as u64) as usize];
            let line = self.grid(tempo::place(&map, at * s.gap));
            let beat = tempo::beat(&map, line as f64) + dab.late * s.gap;
            let start = tempo::place(&map, beat.max(0.)).round() as u64;
            let track = self.spray_track(of.0, (row / 4.) as usize);
            let len = self.now.session.tracks[of.0].lane.clips[of.1].len;
            if start + len > MAX_FRAMES {
                continue;
            }
            let twice = |d: &Drop| (d.track, d.start) == (track, start);
            if !s.drops.iter().any(twice) {
                s.drops.push(Drop {
                    of,
                    track,
                    start,
                    len,
                    dab,
                });
            }
        }
        self.status = match s.drops.len() {
            MOST => format!("{MOST} copies   •   One stroke makes no more"),
            n => count(n, "copy").replace("copys", "copies"),
        };
    }
    /// The track of a row, if a clip of this one can lie there.
    fn spray_track(&self, from: usize, row: usize) -> usize {
        let all = &self.now.session.tracks;
        let kind = |i: usize| all[i].takes_notes();
        match self.arrange.rows.get(row).map(|r| r.row) {
            Some(session::folders::Row::Track(i)) if kind(i) == kind(from) => i,
            _ => from,
        }
    }
    pub(super) fn spray_done(&mut self, s: Stroke) -> Result<()> {
        if s.drops.is_empty() {
            self.status = "There was no room for a copy".into();
            return Ok(());
        }
        let label = match s.drops.len() {
            1 => "Spray 1 clip".into(),
            n => format!("Spray {n} clips"),
        };
        let new = self.arrange_change(&label, |song| spray(song, &s.drops))?;
        self.arrange.on = arrange::On::Clips;
        self.arrange.tracks.clear();
        self.pick_clips(new);
        Ok(())
    }
    /// With the keys: a stroke over marked time, or over a bar from the
    /// playhead on.
    pub(super) fn spray_use(&mut self) -> Result<()> {
        self.arrange.focus = true;
        let marked = self.arrange.range;
        let marked = marked.filter(|_| self.arrange.on == arrange::On::Time);
        let bar = self.now.session.section(self.cursor).measure();
        let end = self.now.session.ahead(self.cursor, bar);
        let (a, b) = marked.unwrap_or((self.cursor, end));
        let track = self.now.track;
        let row = |r: &session::folders::Line| r.row == session::folders::Row::Track(track);
        let row = self.arrange.rows.iter().position(row).unwrap_or(0) as f64 + 0.5;
        let mut s = self.spray_begin(a as f64, row)?;
        self.spray_to(&mut s, b.saturating_sub(1).max(a) as f64, row);
        self.spray_done(s)
    }
    /// Copies that the stroke under way is about to make.
    pub fn spray_drops(&self) -> &[Drop] {
        match &self.hands.stroke {
            Some(super::Stroke::Spray(s)) => &s.drops,
            _ => &[],
        }
    }
}

/// Lay the copies down, one after the other. Returns where they are.
fn spray(song: &mut Session, drops: &[Drop]) -> Result<Vec<(usize, usize)>> {
    let mut starts = vec![];
    for d in drops {
        let c = song.tracks[d.of.0].lane.clips.get(d.of.1);
        let from = c.context("Select a clip first")?.start;
        let dt = d.start as i64 - from as i64;
        let new = song.copy_clips_along(&[d.of], dt, |_| Some(d.track), false)?;
        let &(i, j) = new.first().context("There is no room for this copy")?;
        starts.push((i, song.tracks[i].lane.clips[j].start));
        vary(song, (i, j), &d.dab)?;
    }
    let mut out = vec![];
    for (i, start) in starts {
        // What is on top there is the copy that came last.
        let clips = &song.tracks[i].lane.clips;
        out.extend(clips.iter().rposition(|c| c.start == start).map(|j| (i, j)));
    }
    Ok(out)
}
fn vary(song: &mut Session, (i, j): (usize, usize), dab: &Dab) -> Result<()> {
    let Ok(seq) = song.tracks[i].sequence() else {
        let c = &mut song.tracks[i].lane.clips[j];
        c.level.gain *= f32::from(dab.velocity) / FULL;
        return Ok(());
    };
    let start = song.tracks[i].lane.clips[j].start;
    let key = song.tonal.at(start);
    let up = if seq.percussive() { 0 } else { dab.up };
    song.edit_notes_of(&[(i, j)], |s, (from, to)| {
        let mine = |n: &&mut session::Note| (from..to).contains(&n.tick);
        let moved = |n: &session::Note| match key {
            Some(k) if up != 0 => k.step(k.snap(n.key, session::key::Pull::Nearest).into(), up),
            _ => i32::from(n.key) + up,
        };
        let all = || s.notes.iter().filter(|n| (from..to).contains(&n.tick));
        // All of them stay on the keyboard, or none of them stray.
        let fits = all().all(|n| (0..128).contains(&moved(n)));
        let top = all().map(|n| n.velocity).max().unwrap_or(1).max(1);
        for n in s.notes.iter_mut().filter(mine) {
            if fits {
                n.key = moved(n) as u8;
            }
            let v = f32::from(n.velocity) * f32::from(dab.velocity) / f32::from(top);
            n.velocity = v.round().clamp(1., FULL) as u8;
        }
        s.tidy();
        Ok(())
    })
}

#[cfg(test)]
#[path = "spray_tests.rs"]
mod tests;

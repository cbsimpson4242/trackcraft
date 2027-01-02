// SPDX-License-Identifier: GPL-3.0-or-later
//! Selecting more, or other things, by what is selected: the same few choices
//! in the arrangement, the piano roll, the events of a clip and a curve.
use super::super::{arrange::count, *};
use super::Editor;
use roll::deck;
use session::{folders::HUES, launcher::MAX_COLOR};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    /// All on the selected tracks, or in the clip.
    Track,
    /// From the first selected thing on, or from the playhead.
    ToEnd,
    /// What is not selected now.
    Invert,
    /// Notes of the same key, and of the same key in any octave.
    Pitch,
    Octaves,
    Name,
    Color,
}
/// What is selected then.
enum Found {
    Clips(Vec<(usize, usize)>),
    Notes(Vec<bool>),
    Events(Vec<usize>),
    Points(Vec<u64>),
}
type Reason = &'static str;

const NO_CLIPS: Reason = "There are no clips yet";
const NO_NOTES: Reason = "There are no notes yet";
const NO_EVENTS: Reason = "This clip has no events";
const NO_POINTS: Reason = "This curve has no points yet";
const ALL: Reason = "Everything is selected already";
const ELSEWHERE: Reason = "Select clips, notes or events for this";
const MILLING: Reason = "The wavetable window has one place at a time. Close it to select elsewhere";
const DRAWING: Reason = "The curve window has one point at a time. Close it to select elsewhere";

impl Studio {
    pub fn select(&mut self, what: Choice) -> Result<()> {
        self.release()?;
        let found = self.select_found(what).map_err(|e| anyhow!(e))?;
        let said: String = match found {
            Found::Clips(clips) => {
                let text = count(clips.len(), "clip");
                self.pick_clips(clips);
                text
            }
            Found::Notes(picked) => {
                let n = picked.iter().filter(|p| **p).count();
                self.midi.roll.pick_set(picked);
                count(n, "note")
            }
            Found::Events(picks) => {
                let text = count(picks.len(), "event");
                (self.events.picks, self.events.point) = (picks, None);
                text
            }
            Found::Points(times) => {
                let text = count(times.len(), "point");
                match self.strands_ready() {
                    true => self.strand_select_points(times),
                    false => self.envelope.selected = times,
                }
                text
            }
        };
        self.status = said!("{what} selected", what = said);
        Ok(())
    }
    pub fn select_refusal(&self, what: Choice) -> Option<Reason> {
        self.select_found(what).err()
    }
    fn select_found(&self, what: Choice) -> Result<Found, Reason> {
        if self.capturing() {
            return Err(commands::TAKING);
        }
        if self.drawing() {
            return Err(DRAWING);
        }
        if self.milling() {
            return Err(MILLING);
        }
        if self.events_focused() {
            return self.select_events(what);
        }
        match self.tool_editor() {
            Editor::Arrange => self.select_clips(what),
            Editor::Notes => self.select_notes(what),
            Editor::Audio => self.select_events(what),
            Editor::Curve => {
                let all = self.curve_points().iter().map(|p| p.at).collect();
                self.select_points(what, all, &self.envelope.selected)
            }
            Editor::Lane => {
                let p = self.arrange.strands.at.as_ref().ok_or(NO_POINTS)?;
                let all = self.strand_points(p.owner, &p.param);
                let all = all.iter().map(|q| q.at).collect();
                let on = self.arrange.strands.times(p.owner, &p.param);
                self.select_points(what, all, on)
            }
        }
    }
    fn select_clips(&self, what: Choice) -> Result<Found, Reason> {
        let s = &self.now.session;
        if self.live.running {
            return Err(commands::LIVE);
        }
        let shown = self.tracks_shown();
        let every = |on: &dyn Fn(usize) -> bool| self.clips_within((0, u64::MAX), on);
        let all = every(&|i| shown.contains(&i));
        if all.is_empty() {
            return Err(NO_CLIPS);
        }
        let clip = |(i, j): (usize, usize)| &s.tracks[i].lane.clips[j];
        let lanes = self.arrange.on == arrange::On::Tracks || self.arrange.folder.is_some();
        let picked = if lanes { vec![] } else { self.picked() };
        let own: Vec<usize> = match picked.is_empty() {
            true => self.reached(),
            false => picked.iter().map(|c| c.0).collect(),
        };
        let found: Vec<_> = match what {
            Choice::Track => every(&|i| own.contains(&i)),
            Choice::ToEnd => {
                let first = picked.iter().map(|c| clip(*c).start).min();
                let from = first.unwrap_or(self.cursor);
                let mut all = every(&|i| own.contains(&i));
                all.retain(|c| clip(*c).start >= from);
                all
            }
            Choice::Invert => {
                let rest = all.iter().filter(|c| !picked.contains(c));
                let rest: Vec<_> = rest.copied().collect();
                if rest.is_empty() {
                    return Err(ALL);
                }
                rest
            }
            Choice::Name | Choice::Color => {
                if picked.is_empty() {
                    return Err("Select a clip first");
                }
                let name = |c: (usize, usize)| match clip(c).cue().name.as_str() {
                    // A clip without one shows that of its track.
                    "" => s.tracks[c.0].lane.name.clone(),
                    own => own.into(),
                };
                let color = |c: (usize, usize)| match clip(c).cue().color {
                    0 => match s.tracks[c.0].lane.look.color {
                        0 => MAX_COLOR + 1 + (c.0 % HUES as usize) as u8,
                        own => own,
                    },
                    own => own,
                };
                let same = |c: &(usize, usize)| match what {
                    Choice::Name => picked.iter().any(|p| name(*p) == name(*c)),
                    _ => picked.iter().any(|p| color(*p) == color(*c)),
                };
                all.into_iter().filter(same).collect()
            }
            Choice::Pitch | Choice::Octaves => return Err(ELSEWHERE),
        };
        match found.is_empty() {
            true => Err("No clips there"),
            false => Ok(Found::Clips(found)),
        }
    }
    fn select_notes(&self, what: Choice) -> Result<Found, Reason> {
        let roll = &self.midi.roll;
        let notes = roll.notes();
        if !self.roll_ready() || notes.is_empty() {
            return Err(NO_NOTES);
        }
        let on: Vec<_> = (0..notes.len()).filter(|i| roll.picked(*i)).collect();
        let row = |key: u8, octaves: bool| match octaves && key < deck::LANES {
            true => key % 12,
            // Drums have no octaves.
            false => key,
        };
        let found: Vec<bool> = match what {
            Choice::Track => {
                // Of several clips, those of the active one's track.
                let layers = self.layer_list();
                let here = |n: &session::Note| match n.ops.layer {
                    0 => true,
                    l => layers
                        .get(l as usize - 1)
                        .is_some_and(|l| l.track == self.now.track),
                };
                notes.iter().map(here).collect()
            }
            Choice::ToEnd => {
                let first = on.first().map_or(roll.cursor.0, |i| notes[*i].tick);
                notes.iter().map(|n| n.tick >= first).collect()
            }
            Choice::Invert => (0..notes.len()).map(|i| !roll.picked(i)).collect(),
            Choice::Pitch | Choice::Octaves => {
                let wide = what == Choice::Octaves;
                let mut keys: Vec<u8> = on.iter().map(|i| notes[*i].key).collect();
                if keys.is_empty() {
                    keys.push(roll.cursor.1);
                }
                let same = |k: u8| {
                    let drum = k >= deck::LANES;
                    let like =
                        |x: &u8| (*x >= deck::LANES) == drum && row(*x, wide) == row(k, wide);
                    keys.iter().any(like)
                };
                notes.iter().map(|n| same(n.key)).collect()
            }
            Choice::Name | Choice::Color => return Err(ELSEWHERE),
        };
        match (found.contains(&true), what) {
            (true, _) => Ok(Found::Notes(found)),
            (_, Choice::Invert) => Err(ALL),
            _ => Err("No notes there"),
        }
    }
    fn select_events(&self, what: Choice) -> Result<Found, Reason> {
        let scene = self
            .events_scene()
            .map_err(|_| "Select an audio clip first")?;
        let all = scene.events();
        if all.is_empty() || !self.events_shown() && !self.events_focused() {
            return Err(NO_EVENTS);
        }
        let picks = &self.events.picks;
        let first = picks.first().and_then(|k| all.get(*k));
        let tag = |k: usize| all[k].tag.as_ref();
        let name = |k: usize| tag(k).map_or("", |t| t.name.as_str());
        let color = |k: usize| tag(k).map_or(0, |t| t.color);
        let like = |same: &dyn Fn(usize, usize) -> bool| match picks.is_empty() {
            true => Err("Choose an event first"),
            false => Ok((0..all.len())
                .filter(|k| picks.iter().any(|p| *p < all.len() && same(*p, *k)))
                .collect::<Vec<_>>()),
        };
        let found: Vec<usize> = match what {
            Choice::Track => (0..all.len()).collect(),
            Choice::ToEnd => {
                let here = Self::events_fold(&scene, self.events_cursor(&scene));
                let from = first.map_or(here, |e| e.start);
                (0..all.len()).filter(|k| all[*k].start >= from).collect()
            }
            Choice::Invert => {
                let rest: Vec<_> = (0..all.len()).filter(|k| !picks.contains(k)).collect();
                if rest.is_empty() {
                    return Err(ALL);
                }
                rest
            }
            Choice::Name => like(&|a, b| name(a) == name(b))?,
            Choice::Color => like(&|a, b| color(a) == color(b))?,
            Choice::Pitch | Choice::Octaves => return Err(ELSEWHERE),
        };
        match found.is_empty() {
            true => Err("No events there"),
            false => Ok(Found::Events(found)),
        }
    }
    fn select_points(&self, what: Choice, all: Vec<u64>, on: &[u64]) -> Result<Found, Reason> {
        if all.is_empty() {
            return Err(NO_POINTS);
        }
        let found: Vec<u64> = match what {
            Choice::Track => all,
            Choice::ToEnd => {
                let from = on.iter().min().copied();
                let from = from.unwrap_or(self.cursor);
                all.into_iter().filter(|t| *t >= from).collect()
            }
            Choice::Invert => {
                let rest: Vec<_> = all.into_iter().filter(|t| !on.contains(t)).collect();
                if rest.is_empty() {
                    return Err(ALL);
                }
                rest
            }
            _ => return Err(ELSEWHERE),
        };
        match found.is_empty() {
            true => Err("No points there"),
            false => Ok(Found::Points(found)),
        }
    }
}

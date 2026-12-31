// SPDX-License-Identifier: GPL-3.0-or-later
//! What the effects of a track make of its notes, for whoever wants to see it
//! or keep it: the notes themselves for a clip, and the steps that a generator
//! is at. Both come out of the very engine that plays.
use super::*;
use crate::{
    audio::automation::Foreseen,
    session::{mixed::Kind as Holds, takes::Place},
};

/// Clips may begin ahead of the song. The clock of the passes begins this much
/// sooner.
const SHIFT: u64 = RATE as u64 * 600;
/// A key that is held where the track has no clip at all.
const HELD_KEY: u8 = 60;

/// The place in the list, from the outside, of the effect that has or holds the
/// one at `at` among all.
fn outer(fx: &Chain, at: usize) -> Option<usize> {
    let mut first = 0;
    fx.0.iter().position(|d| {
        first += d.count();
        at < first
    })
}
impl Session {
    /// Only this track with its effects up to the one at `at`.
    fn up_to(&self, track: usize, at: usize) -> Result<Self> {
        let t = self.tracks.get(track).context("Select a track")?;
        let mut seq = t.sequence()?;
        let last = outer(&seq.fx, at).context("This effect is gone")?;
        seq.fx.0.truncate(last + 1);
        ensure!(
            seq.fx.get(at).is_some_and(Device::plays) && seq.fx.0[last].plays(),
            "Turn the device on first"
        );
        let mut s = self.clone();
        s.tracks[track].lane.sequence = Some(seq);
        Ok(s)
    }
    /// Every note that starts between two frames of the timeline when it comes
    /// out of the effect at `at`, in ticks from the first of them. Without a
    /// clip there, one key is held all the time.
    pub fn made_notes(&self, track: usize, at: usize, (from, to): (u64, u64)) -> Result<Vec<Note>> {
        ensure!(from < to, "Select a range of time first");
        let mut s = self.up_to(track, at)?;
        let sections: Arc<[Section]> = s.sections().into();
        let some = |s: &Session| {
            let clips = s.tracks[track].laid();
            let parts = Plan::parts(&clips, s.rate).into_iter();
            parts
                .filter(|p| !p.silent && p.begin < to && p.end > from)
                .collect::<Vec<_>>()
        };
        let mut parts = some(&s);
        if parts.is_empty() {
            let beats = tempo::beat(&sections, to as f64) - tempo::beat(&sections, from as f64);
            let note = Note {
                tick: 0,
                key: HELD_KEY,
                len: (beats * PPQ as f64).round().max(1.) as u32,
                velocity: 100,
                expression: Expression::default(),
                ops: Operators::default(),
            };
            s.lay_notes(track, from, to, vec![note])?;
            parts = some(&s);
        }
        let t = &s.tracks[track];
        let mut plan = Plan::always(&s, t, sections.clone())?;
        // Accents come again when the clip plays.
        plan.lean = None;
        let foreseen = Foreseen::new(&s, t);
        let look = |k: usize, frame: u64| {
            let at = frame.saturating_sub(SHIFT);
            foreseen.as_ref().map_or(0., |f| f.at(k, at))
        };
        let look = foreseen.as_ref().map(|_| &look as Look);
        let ticks = |frame: u64| tempo::beat(&sections, frame as f64) * PPQ as f64;
        let zero = ticks(from);
        let mut out: Vec<Note> = vec![];
        for part in parts {
            let span = part.span(SHIFT);
            let mut pass = plan.pass_over(span, part.flow(), part.rings());
            // Its own clock is straight, whatever swing and groove do later.
            let time = |frame: u64, timing: &Timing| {
                let own = (frame + span.from).saturating_sub(span.start);
                timing.time(own) as f64 / SUB as f64
            };
            let base = {
                let lead = ticks(part.begin) - zero;
                lead - time(part.begin + SHIFT, &pass.timing)
            };
            let timing = pass.timing.clone();
            let place = |frame: u64| time(frame, &timing) + base;
            let (first, last) = (from.max(part.begin) + SHIFT, to.min(part.end) + SHIFT);
            let mut open: Vec<(u64, u64, usize)> = vec![];
            let mut now = first.min(span.start);
            while !pass.done() && now < last {
                now = (now + RATE as u64).min(last);
                let mut full = false;
                pass.led(
                    now,
                    look,
                    |c| {
                        if !c.on {
                            if let Some(i) = open.iter().position(|o| o.0 == c.id) {
                                let (_, on, k) = open.swap_remove(i);
                                let end = place(c.frame.min(last));
                                out[k].len = (end - place(on)).round().max(1.) as u32;
                            }
                        } else if (first..last).contains(&c.frame) {
                            full = out.len() == MAX_NOTES;
                            if full {
                                return;
                            }
                            open.push((c.id, c.frame, out.len()));
                            out.push(Note {
                                tick: place(c.frame).round().max(0.) as u32,
                                key: c.key,
                                len: 1,
                                velocity: c.velocity,
                                expression: c.expression,
                                ops: Operators::default(),
                            });
                        }
                    },
                    |_| {},
                );
                ensure!(!full, "These are more notes than one clip can hold");
            }
            for (_, on, k) in open {
                let end = place(last);
                out[k].len = (end - place(on)).round().max(1.) as u32;
            }
        }
        out.sort_unstable();
        out.dedup_by_key(|n| (n.tick, n.key));
        Ok(out)
    }
    /// Put what an effect makes into a clip of its own, in the place of
    /// whatever the track had there, and turn off all that made it: its notes
    /// go through the effects behind them only. Returns the clip and how many
    /// notes it has.
    pub fn write_made(
        &mut self,
        track: usize,
        at: usize,
        (from, to): (u64, u64),
    ) -> Result<(usize, usize)> {
        let notes = self.made_notes(track, at, (from, to))?;
        ensure!(!notes.is_empty(), "No step plays there");
        let count = notes.len();
        // Clips of audio that lie there stay.
        let clip = self.on_half(track, Holds::Notes, |s| {
            s.clear_range((from, to), Some(&[track]))?;
            s.lay_notes(track, from, to, notes)
        })?;
        let place = self.whole_place(track, (Holds::Notes, Place::Clip(clip)))?;
        let Place::Clip(clip) = place else {
            bail!("Missing clip");
        };
        let seq = self.tracks[track].lane.sequence.as_mut();
        let seq = seq.context("This track plays no notes")?;
        let last = outer(&seq.fx, at).context("This effect is gone")?;
        seq.fx.0[..=last].iter_mut().for_each(|d| d.on = false);
        Ok((clip, count))
    }
    /// The steps that a generator of a track is at while the song plays.
    pub fn probe(&self, track: usize, at: usize, frame: u64) -> Option<Probe> {
        let s = self.up_to(track, at).ok()?;
        let t = &s.tracks[track];
        let clips = t.laid();
        let mut parts = Plan::parts(&clips, s.rate).into_iter();
        let part = parts.find(|p| !p.silent && p.begin <= frame && p.end > frame)?;
        let plan = Plan::always(&s, t, s.sections().into()).ok()?;
        Some(Probe {
            pass: plan.pass_over(part.span(SHIFT), part.flow(), part.rings()),
            range: (part.begin, part.end),
            place: at as u64 + 1,
            now: 0,
        })
    }
}

/// One play of a clip that nobody hears, for the picture of a generator.
/// Settings that move stand still in it.
pub struct Probe {
    pass: Pass,
    range: (u64, u64),
    place: u64,
    now: u64,
}
impl Probe {
    /// The steps at a frame of the timeline. None if it lies behind what has
    /// been asked for, or in another clip: then there has to be a new one.
    pub fn heads(&mut self, frame: u64) -> Option<rows::Heads> {
        if frame < self.now || !(self.range.0..self.range.1).contains(&frame) {
            return None;
        }
        self.now = frame;
        self.pass.advance(frame + SHIFT + 1, |_| {});
        self.pass.engine.heads(self.place)
    }
}
impl Engine {
    fn heads(&self, place: u64) -> Option<rows::Heads> {
        self.stages.iter().find_map(|s| s.heads(place))
    }
}
impl Stage {
    fn heads(&self, place: u64) -> Option<rows::Heads> {
        if self.place == place {
            return self.extra.as_ref()?.heads();
        }
        let mut inside = self.nest.iter().flat_map(|n| n.stages_ref());
        inside.find_map(|s| s.heads(place))
    }
}
#[cfg(test)]
#[path = "written_tests.rs"]
mod tests;

// SPDX-License-Identifier: GPL-3.0-or-later
//! What needs the sound of events: their stretch and pitch, onsets, levels, and
//! printing several as one.
use super::*;
use crate::session::{
    elastic::{Edit, Warp},
    onsets::analyze,
    stretch::Progress,
};
use trackcraft_native::dsp::Meter;

/// An onset of an event.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Onset {
    /// Frames after the start of the event.
    pub at: u64,
    /// Media frame of the original audio.
    pub source: u64,
    pub strength: f32,
    /// Put there by hand.
    pub own: bool,
}
/// How sensitive detection is before anyone changes that.
pub const SENSE: u8 = 50;
/// Onsets closer than this are the same one: 5 ms.
const SAME: u64 = 240;

/// The onsets of an event, or of a clip that plays one stretch.
pub fn onsets_of(t: &Track, e: &Clip, progress: &Progress) -> Result<Vec<Onset>> {
    let w = Warp::of(e)?;
    let own = e.tag.as_ref().and_then(|t| t.onsets.as_deref());
    let sense = own.map_or_else(
        || e.elastic.as_ref().map_or(SENSE, |w| w.style().sense),
        |o| o.sense,
    );
    let (a, b) = w.region();
    let heard = analyze(&t.media, (a, b), progress)?;
    let mut all: Vec<(u64, f32, bool)> = heard
        .strong(sense)
        .into_iter()
        .map(|(at, s)| (at, s, false))
        .collect();
    if let Some(o) = own {
        all.retain(|x| o.removed.iter().all(|r| r.abs_diff(x.0) >= SAME));
        all.retain(|x| o.added.iter().all(|r| r.abs_diff(x.0) >= SAME));
        let inside = o.added.iter().filter(|x| (a..b).contains(*x));
        all.extend(inside.map(|&x| (x, 1., true)));
    }
    let mut out: Vec<Onset> = all
        .into_iter()
        .filter_map(|(source, strength, own)| {
            let seen = w.seen([source].into_iter())[0];
            let at = w.time_of(seen as f64).round().max(0.) as u64;
            (at < e.len).then_some(Onset {
                at,
                source,
                strength,
                own,
            })
        })
        .collect();
    out.sort_by_key(|o| o.at);
    Ok(out)
}

impl Clip {
    pub(in crate::session) fn tag_mut(&mut self) -> &mut Tag {
        self.tag.get_or_insert_with(Box::default)
    }
    /// The media frame of the original audio that an event plays at a content
    /// frame.
    pub fn source_of(&self, at: u64) -> Result<u64> {
        let w = Warp::of(self)?;
        let t = at.clamp(self.start, self.end() - 1) - self.start;
        Ok(w.media_frame(w.source_at(t as f64)).max(0.) as u64)
    }
    pub(super) fn mark(&mut self, t: &Track, mark: Mark, progress: &Progress) -> Result<()> {
        let found = match mark {
            Mark::Remove(at) | Mark::Move(at, _) => {
                let at = at.saturating_sub(self.start);
                let all = onsets_of(t, self, progress)?;
                let near = all.into_iter().min_by_key(|o| o.at.abs_diff(at));
                Some(near.context("This event has no onsets")?)
            }
            _ => None,
        };
        let to = match mark {
            Mark::Add(at) | Mark::Move(_, at) => Some(self.source_of(at)?),
            _ => None,
        };
        let sense = self.elastic.as_ref().map_or(SENSE, |w| w.style().sense);
        let tag = self.tag_mut();
        if mark == Mark::Reset {
            tag.onsets = None;
            return Ok(());
        }
        let o = tag.onsets.get_or_insert_with(|| {
            Box::new(Onsets {
                sense,
                ..Onsets::default()
            })
        });
        if let Mark::Sense(sense) = mark {
            o.sense = sense.min(100);
        }
        if let Some(old) = found {
            match old.own {
                true => o.added.retain(|x| *x != old.source),
                false => o.removed.push(old.source),
            }
        }
        if let Some(to) = to {
            o.removed.retain(|x| x.abs_diff(to) >= SAME || found.is_some());
            o.added.push(to);
        }
        for list in [&mut o.added, &mut o.removed] {
            list.sort_unstable();
            list.dedup();
        }
        Ok(())
    }
}

impl Track {
    /// The gain at which the peak of a clip or an event, or its loudness in
    /// LUFS, reaches a target. Fades and curves count, pan does not.
    pub(in crate::session) fn level_for(
        &self,
        c: &Clip,
        loudness: Option<f64>,
        target: f64,
        progress: &Progress,
    ) -> Result<f32> {
        let mut c = c.clone();
        (c.level.gain, c.level.pan) = (1., 0.);
        if c.tag.is_some() {
            c.curves.retain(|x| x.param != Param::Pan);
        }
        let mut media = self.media.reader()?;
        let mut meter = Meter::new(RATE, 2, false);
        let mut block = vec![0f32; 1 << 15];
        let mut scratch = block.clone();
        progress.begin(c.len);
        let mut peak = 0f32;
        for at in (0..c.len).step_by(block.len() / 2) {
            let n = (c.len - at).min(block.len() as u64 / 2);
            let block = &mut block[..n as usize * 2];
            block.fill(0.);
            c.mix(&mut media, c.offset + at, block, &mut scratch)?;
            peak = block.iter().fold(peak, |p, x| p.max(x.abs()));
            if loudness.is_some() {
                meter.push(block);
            }
            progress.step(n)?;
        }
        ensure!(peak > 1e-6, "The clip is silent");
        let gain = match loudness {
            None => 10f64.xpowf(target / 20.) / peak as f64,
            Some(_) => {
                let now = meter.result().integrated;
                ensure!(
                    now.is_finite(),
                    "Loudness needs at least 0.4 seconds of audible sound"
                );
                10f64.xpowf((target - now) / 20.)
            }
        };
        Ok((gain as f32).clamp(0., level::MAX_GAIN))
    }
    /// One event over a stretch of the content that sounds like all of these,
    /// with audio of its own behind the rest.
    pub(in crate::session) fn print_events(
        &mut self,
        events: &[Clip],
        (from, to): (u64, u64),
        progress: &Progress,
    ) -> Result<Clip> {
        ensure!(from < to, "Select an event first");
        let clip = Clip {
            offset: from,
            len: to - from,
            reel: Some(Box::new(Reel::new(events.to_vec()))),
            ..Clip::default()
        };
        let mut media = self.media.reader()?;
        let mut scratch = vec![0f32; 1 << 15];
        progress.begin(to - from);
        let at = self.append_audio(to - from, |at, out| {
            out.fill(0.);
            clip.mix(&mut media, from + at, out, &mut scratch)?;
            progress.step(out.len() as u64 / 2)
        })?;
        Ok(Clip {
            start: from,
            offset: at,
            len: to - from,
            tag: Some(Box::default()),
            ..Clip::default()
        })
    }
}

impl Session {
    /// Change the stretch of some events. They are worked on as if they lay in
    /// the arrangement of a track with the same audio, `zero` frames on from
    /// their content. New audio goes behind the rest. What they played before
    /// stays there, for others that may need it. See `Track::forget`.
    pub(in crate::session) fn warp_on(
        &self,
        t: &mut Track,
        events: &mut [Clip],
        picks: &[usize],
        zero: i64,
        progress: &Progress,
        edits: impl Fn(&Warp) -> Result<Vec<Edit>>,
    ) -> Result<()> {
        let mut desk = self.desk(t.clone());
        // Everything up to here is in use.
        let last = Clip {
            offset: t.media.frames - 1,
            len: 1,
            ..Clip::default()
        };
        desk.tracks[0].lane.clips = vec![last, Clip::default()];
        desk.tracks[0].lane.slots = Some(vec![]);
        for &k in picks {
            let e = &events[k];
            let edits = edits(&Warp::of(e)?)?;
            if edits.is_empty() {
                continue;
            }
            let start = (zero + e.start as i64).max(0) as u64;
            let mut own = e.clone();
            own.start = start;
            desk.tracks[0].lane.clips[1] = own;
            let done = desk.warped(0, 1, &edits, progress)?;
            desk.adopt(done)?;
            let frames = desk.tracks[0].media.frames;
            let lane = &mut desk.tracks[0].lane;
            lane.clips[0].offset = frames - 1;
            let mut new = lane.clips[1].clone();
            new.start = (e.start as i64 + new.start as i64 - start as i64).max(0) as u64;
            let back = |c: &Clip| c.elastic.as_ref().is_some_and(Warp::reversed);
            if back(e) != back(&new) && !e.carry().is_empty() {
                // Its curves for the track turn around with its sound.
                let map = self.sections();
                let beat = |at: u64| tempo::beat(&map, at as f64);
                let beats = (beat(start + e.len) - beat(start)) * tempo::QUARTER as f64;
                new.set_carry(e.carry().turned(beats.round() as u64, e.len)?);
            }
            events[k] = new;
        }
        let done = desk.tracks.pop().context("Missing track")?;
        if !Arc::ptr_eq(&t.media, &done.media) {
            t.media = done.media;
            t.lane.has_appended_audio = true;
        }
        Ok(())
    }
}

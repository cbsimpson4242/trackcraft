// SPDX-License-Identifier: GPL-3.0-or-later
//! Stretched sound that plays while it is written: what the engine tells those
//! who make it. How much time there is, and which clip comes next, so that the
//! work for its beginning is done before it begins.
use super::*;
use crate::{
    audio::{carry::Place, Graph},
    session::{launcher::step, stretch::Haste},
};
use std::time::Instant;

impl Graph {
    /// Play what is not written yet instead of waiting for it. Made for the
    /// thread that plays; whatever exports reads without this and waits.
    pub(in crate::audio) fn play_live(&mut self, haste: &Haste) -> Result<()> {
        self.sources
            .iter_mut()
            .try_for_each(|s| s.play_live(haste))?;
        crate::session::stretch::warm();
        Ok(())
    }
}
impl Source {
    pub(in crate::audio) fn play_live(&mut self, haste: &Haste) -> Result<()> {
        self.reel.play_live(haste)?;
        match &mut self.rig {
            Some(rig) => rig
                .cells
                .iter_mut()
                .try_for_each(|c| c.source.play_live(haste)),
            None => Ok(()),
        }
    }
}
impl Reel {
    pub fn play_live(&mut self, haste: &Haste) -> Result<()> {
        let files = self.media.iter_mut().chain(&mut self.tape);
        files.into_iter().try_for_each(|r| r.play_live(haste))
    }
    fn waits(&self) -> bool {
        let files = self.media.iter().chain(&self.tape);
        files.into_iter().any(session::Reader::waits)
    }
    /// Source frame `offset` of a clip comes in so many frames.
    fn expect(&mut self, c: &Clip, offset: u64, far: u64) -> Result<()> {
        match self.sounding(c, offset) {
            Some((file, at)) => file.expect(at, far),
            None => Ok(()),
        }
    }
    fn prepare(&mut self, c: &Clip, offset: u64, until: Instant) -> Result<()> {
        match self.sounding(c, offset) {
            Some((file, at)) if Instant::now() < until => file.prepare(at),
            _ => Ok(()),
        }
    }
    /// Where the sound of a clip at a source frame is read from.
    fn sounding(&mut self, c: &Clip, offset: u64) -> Option<(&mut session::Reader, u64)> {
        let file = match c.audio {
            true => &mut self.tape,
            false => &mut self.media,
        };
        let file = file.as_mut()?;
        let Some(events) = &c.reel else {
            return Some((file, offset));
        };
        let mut first = None;
        let _ = events.each((offset, offset + 1), |p| {
            first = first.or(Some(p.offset));
            Ok::<_, ()>(())
        });
        first.map(|at| (file, at))
    }
}
/// Have the sound at a place ready, and a little of what follows it.
pub fn prepare(
    place: Place,
    (bank, clips): (&[Option<Arc<Clip>>], &[Clip]),
    reel: &mut Reel,
    until: Instant,
) -> Result<()> {
    if !reel.waits() {
        return Ok(());
    }
    match place {
        Place::Slot(j, pos) => match bank.get(j).and_then(Option::as_ref) {
            Some(c) if pos < c.len => reel.prepare(c, c.offset + pos, until),
            _ => Ok(()),
        },
        Place::Timeline(t) => {
            let here = |c: &&Clip| !c.silent && c.start <= t && t < c.end();
            let mut all = clips.iter().filter(here);
            all.try_for_each(|c| reel.prepare(c, c.offset + t - c.start, until))
        }
    }
}
impl Deck {
    pub fn prepare(
        &self,
        place: Place,
        clips: &[Clip],
        reel: &mut Reel,
        until: Instant,
    ) -> Result<()> {
        prepare(place, (&self.bank, clips), reel, until)
    }
    /// Tell what is heard after frame `now` within a second.
    pub fn look_ahead(&self, now: u64, clips: &[Clip], reel: &mut Reel) -> Result<()> {
        if !reel.waits() {
            return Ok(());
        }
        let reach = self.rate.u64();
        match &self.state {
            State::Stopped => {}
            State::Arrangement => {
                let t = now.saturating_sub(self.shift);
                let clips = || clips.iter().filter(|c| !c.silent);
                for c in clips().filter(|c| c.start >= t && c.start < t + reach) {
                    reel.expect(c, c.offset, c.start - t)?;
                }
                let turn = self.lap.filter(|l| l.to > t && l.to - t < reach);
                if let Some(l) = turn {
                    for c in clips().filter(|c| c.start <= l.from && l.from < c.end()) {
                        reel.expect(c, c.offset + l.from - c.start, l.to - t)?;
                    }
                }
                // Events after the one that plays.
                for c in clips().filter(|c| c.start < t && t < c.end()) {
                    coming(c, c.offset + t - c.start, reach, reel)?;
                }
            }
            State::Playing(v) => {
                let age = now.saturating_sub(v.at);
                if let Some(step) = v.motion.at(v.from, age) {
                    let next = v.motion.at(v.from, age + step.run);
                    if let Some(next) = next.filter(|_| step.run < reach) {
                        reel.expect(&v.clip, v.clip.offset + next.pos, step.run)?;
                    }
                    coming(&v.clip, v.clip.offset + step.pos, step.run.min(reach), reel)?;
                }
                if let Some(at) = v.align.filter(|at| *at > now && at - now < reach) {
                    let spot = step::spot(&self.road, &v.clip, v.bpm, at);
                    let motion = Motion::new(&v.clip, spot.bpm, self.rate);
                    if let Some(step) = motion.at(spot.from, 0) {
                        reel.expect(&v.clip, v.clip.offset + step.pos, at - now)?;
                    }
                }
            }
        }
        for e in &self.pending {
            let far = e.frame.saturating_sub(now);
            let clip = e.clip.as_ref().or_else(|| self.slot(e.slot?));
            if let Some(c) = clip.filter(|_| far < reach) {
                let from = match e.start == Start::Step {
                    true => Motion::new(c, e.bpm, e.rate).at(e.from, 0).map_or(0, |s| s.pos),
                    false => e.from,
                };
                reel.expect(c, c.offset + from.min(c.len.saturating_sub(1)), far)?;
            }
        }
        Ok(())
    }
}
/// The next event of a clip after a frame of its content.
fn coming(c: &Clip, at: u64, reach: u64, reel: &mut Reel) -> Result<()> {
    let Some(events) = &c.reel else {
        return Ok(());
    };
    let mut next = None;
    let _ = events.each((at, at + reach), |p| match p.at > at {
        true => {
            next = Some((p.offset, p.at - at));
            Err(())
        }
        false => Ok(()),
    });
    let Some((offset, far)) = next else {
        return Ok(());
    };
    let file = match c.audio {
        true => &mut reel.tape,
        false => &mut reel.media,
    };
    file.as_mut().map_or(Ok(()), |f| f.expect(offset, far))
}

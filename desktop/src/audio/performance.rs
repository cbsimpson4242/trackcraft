// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use std::{cell::RefCell, collections::VecDeque};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Launch {
    pub track: usize,
    pub slot: Option<usize>,
    pub frame: u64,
}

// The worker has rendered ahead of the speakers. Only expose transitions
// once the device has consumed audio on the far side of the boundary.
pub(super) struct Feedback {
    rx: mpsc::Receiver<Launch>,
    pending: RefCell<VecDeque<Launch>>,
}

impl Feedback {
    pub fn new(rx: mpsc::Receiver<Launch>) -> Self {
        Self {
            rx,
            pending: RefCell::default(),
        }
    }
    fn heard(&self, at: u64) -> Vec<Launch> {
        let mut pending = self.pending.borrow_mut();
        for event in self.rx.try_iter() {
            pending.retain(|e| e.frame != event.frame || e.track != event.track);
            let at = pending.partition_point(|e| e.frame <= event.frame);
            pending.insert(at, event);
        }
        let n = pending.iter().take_while(|e| e.frame < at).count();
        pending.drain(..n).collect()
    }
}

impl Playback {
    pub fn launch(&self, track: Option<usize>, slot: Option<usize>) -> Result<()> {
        ensure!(!self.cycle && !self.done(), "Launch during linear playback");
        ensure!(
            self.slots
                .iter()
                .enumerate()
                .any(|(i, bank)| track.is_none_or(|t| t == i)
                    && slot.is_none_or(|j| bank.get(j) == Some(&true))),
            "Empty slot"
        );
        ensure!(
            mapped(&self.sections, self.position(), self.quantum) < self.end,
            "No launch boundary before arrangement end"
        );
        self.changes
            .send(Update::Launch(track, slot))
            .map_err(|_| anyhow!("Playback already rendered"))
    }
    pub fn drain_launches(&self) -> Vec<Launch> {
        self.feedback.heard(self.position())
    }
}

fn mapped(map: &[session::Section], at: u64, q: u32) -> u64 {
    let section = map[map.partition_point(|s| s.frame <= at) - 1];
    (section.frame + boundary(at - section.frame, section.bpm, q)).min(section.end)
}
fn boundary(at: u64, bpm: u32, quantum: u32) -> u64 {
    if quantum == 0 {
        return at;
    }
    let minute = RATE as u64 * 60 * quantum as u64;
    let bpm = bpm as u64;
    // First rounded grid point strictly after at, including nonintegral BPM periods.
    (((at * bpm + (bpm - 1) / 2) / minute + 1) * minute + bpm / 2) / bpm
}

impl Graph {
    pub(super) fn queue(
        &mut self,
        track: Option<usize>,
        slot: Option<usize>,
        tx: &mpsc::Sender<Launch>,
    ) {
        let delay = self
            .sources
            .iter()
            .filter_map(|s| s.host.as_ref().map(plugins::Host::latency))
            .max()
            .unwrap_or(0);
        let frame = mapped(
            &self.sections,
            self.cursor.position() as u64 + delay as u64,
            self.quantum,
        );
        if frame >= self.end {
            return;
        }
        for (i, source) in self.sources.iter_mut().enumerate() {
            if track.is_some_and(|t| t != i)
                || slot.is_some_and(|j| match &source.slots {
                    Some(bank) => bank.get(j).is_none_or(Option::is_none),
                    None => j >= source.clips.len(),
                })
            {
                continue;
            }
            let event = Launch {
                track: i,
                slot,
                frame,
            };
            if source.pending.back().is_some_and(|e| e.frame == frame) {
                source.pending.pop_back();
            }
            source.feedback = Some((i, tx.clone()));
            source.pending.push_back(event);
            let _ = tx.send(event);
        }
    }
}

pub fn automation(points: &[(u64, f32)], frame: u64, stepped: bool) -> f32 {
    let i = points.partition_point(|&(x, _)| x <= frame);
    if stepped && i > 0 {
        return points[i - 1].1;
    }
    match (i.checked_sub(1).map(|j| points[j]), points.get(i)) {
        (Some((x, a)), Some(&(y, b))) => a + (b - a) * ((frame - x) as f32 / (y - x) as f32),
        (Some((_, a)), _) => a,
        (_, Some(&(_, b))) => b,
        _ => 1.,
    }
}

impl Source {
    pub(super) fn read(&mut self, span: std::ops::Range<i64>, dst: &mut [f32]) -> Result<()> {
        let Some(host) = self.host.as_ref() else {
            let jump = self.next != Some(span.start);
            self.next = Some(span.end);
            return self.process(span, dst, jump);
        };
        let delay = host.latency() as i64;
        let jump = self.next != Some(span.start);
        if jump {
            // Prime with exactly the declared latency at startup, seeks and loop wraps.
            let mut at = span.start;
            let mut scratch = [0f32; BLOCK * 2];
            while at < span.start + delay {
                let n = (span.start + delay - at).min(BLOCK as i64);
                let buf = &mut scratch[..n as usize * 2];
                buf.fill(0.);
                self.process(at..at + n, buf, at == span.start)?;
                at += n;
            }
        }
        self.process(
            span.start + delay..span.end + delay,
            dst,
            jump && delay == 0,
        )?;
        self.next = Some(span.end);
        Ok(())
    }

    fn process(&mut self, span: std::ops::Range<i64>, dst: &mut [f32], jump: bool) -> Result<()> {
        if jump {
            self.synth.reset();
        }
        let mut at = span.start;
        while at < span.end {
            let section =
                self.sections[self.sections.partition_point(|s| s.frame <= at as u64) - 1];
            let end = if section.end > MAX_FRAMES {
                span.end
            } else {
                span.end.min(section.end as i64)
            };
            let buf = &mut dst[(at - span.start) as usize * 2..(end - span.start) as usize * 2];
            if let Some(notes) = &mut self.notes {
                notes.begin(at as u64, jump && at == span.start);
            }
            if let Some(host) = &mut self.host {
                if (jump && at == span.start) || at as u64 == section.frame {
                    host.timing(at as u64, section, jump && at == span.start)?;
                }
            }
            self.input(at..end, buf, section)?;
            if !self.instrument {
                if let Some(host) = &mut self.host {
                    host.process(buf)?;
                }
            }
            at = end;
        }
        Ok(())
    }
    fn input(
        &mut self,
        span: std::ops::Range<i64>,
        dst: &mut [f32],
        section: session::Section,
    ) -> Result<()> {
        let mut at = span.start as u64;
        while at < span.end as u64 {
            while self.pending.front().is_some_and(|e| e.frame <= at) {
                if let Some(notes) = &mut self.notes {
                    notes.transition(at);
                }
                self.active = self.pending.pop_front().filter(|e| e.slot.is_some());
            }
            let until = self
                .pending
                .front()
                .map_or(span.end as u64, |e| e.frame.min(span.end as u64));
            let launched = self.active.filter(|l| l.slot.is_some()).map(|l| l.frame);
            let mut mix = |clip: &session::Clip, a: u64, b: u64, offset: u64| -> Result<()> {
                if clip.silent {
                    return Ok(());
                }
                if let Some(notes) = &mut self.notes {
                    notes.clip(clip, a, b, offset, launched)?;
                    if notes.live() {
                        return Ok(());
                    }
                }
                if self.instrument {
                    return Ok(());
                }
                if self.pos != offset {
                    self.file.seek(SeekFrom::Start(self.data + offset * 8))?;
                }
                let first = (a - span.start as u64) as usize * 2;
                let dst = &mut dst[first..first + (b - a) as usize * 2];
                let mut bytes = [0; BLOCK * 8];
                let mut at = offset;
                for dst in dst.chunks_mut(BLOCK * 2) {
                    let bytes = &mut bytes[..dst.len() * 4];
                    self.file.read_exact(bytes).context("Truncated audio")?;
                    let frames = bytes.as_chunks::<4>().0.chunks_exact(2);
                    for (i, (pair, frame)) in dst.chunks_exact_mut(2).zip(frames).enumerate() {
                        let gain = clip.gain(at + i as u64);
                        pair[0] += f32::from_le_bytes(frame[0]) * gain;
                        pair[1] += f32::from_le_bytes(frame[1]) * gain;
                    }
                    at += dst.len() as u64 / 2;
                }
                self.pos = at;
                Ok(())
            };
            if let Some(Launch {
                slot: Some(j),
                frame,
                ..
            }) = self.active
            {
                let c = match &self.slots {
                    Some(bank) => bank.get(j).and_then(Option::as_ref),
                    None => self.clips.get(j),
                }
                .context("Launch slot unavailable")?;
                // Resolve follow transitions on the audio timeline, even within a block.
                // Explicit launches were applied above and win on ties.
                if self.follow != 0 && at > frame && at - frame >= c.len {
                    let slot = if self.follow == 2 {
                        ((j + 1)..16).find(|&n| match &self.slots {
                            Some(bank) => bank.get(n).is_some_and(Option::is_some),
                            None => n < self.clips.len(),
                        })
                    } else {
                        None
                    };
                    let (track, tx) = self.feedback.as_ref().context("Missing launch feedback")?;
                    let event = Launch {
                        track: *track,
                        slot,
                        frame: at,
                    };
                    let _ = tx.send(event);
                    if let Some(notes) = &mut self.notes {
                        notes.transition(at);
                    }
                    self.active = slot.map(|_| event);
                    continue;
                }
                let phase = (at - frame) % c.len;
                let end = until.min(at + c.len - phase);
                mix(c, at, end, c.offset + phase)?;
                at = end;
            } else {
                for c in &self.clips {
                    let a = at.max(c.start);
                    let b = until.min(c.end());
                    if a < b {
                        mix(c, a, b, c.offset + a - c.start)?;
                    }
                }
                at = until;
            }
        }
        if let Some(notes) = &mut self.notes {
            notes.finish(span.end as u64);
            if self.instrument {
                dst.fill(0.);
                self.host
                    .as_mut()
                    .context("Missing instrument host")?
                    .process_notes(dst, &notes.events)?;
            } else {
                notes.render(dst);
            }
        }
        self.synth.section(section);
        self.synth.process(
            dst,
            self.notes.as_ref().map_or(&[], |n| n.events.as_slice()),
            span.start as u64,
        );
        let modulated = self.depth != 0. || self.pan_depth != 0.;
        if !self.automation.is_empty() || !self.pan_curve.is_empty() || modulated {
            for (i, pair) in dst.chunks_exact_mut(2).enumerate() {
                let frame = span.start as u64 + i as u64;
                let mut gain = automation(&self.automation, frame, self.stepped);
                // Absolute phase keeps seeks and loop wraps locked to the song.
                let mut pan = if self.pan_curve.is_empty() {
                    0.
                } else {
                    automation(&self.pan_curve, frame, self.stepped)
                };
                if modulated {
                    let beats = section.beats
                        + (frame - section.frame) as f64 * section.bpm as f64 / (60. * RATE as f64);
                    let wave = (beats * self.radians_per_beat).sin() as f32;
                    gain *= 1. - self.depth * (1. - wave) * 0.5;
                    pan = (pan + self.pan_depth * wave).clamp(-1., 1.);
                }
                pair[0] *= gain * (1. - pan.max(0.));
                pair[1] *= gain * (1. + pan.min(0.));
            }
        }
        self.rack.section(section);
        self.rack.process(dst, span.start as u64);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn feedback_only_reports_the_last_choice_after_audio_passes_the_boundary() {
        let (tx, rx) = mpsc::channel();
        let feedback = Feedback::new(rx);
        for slot in [Some(0), Some(1), None] {
            tx.send(Launch {
                frame: 123,
                track: 0,
                slot,
            })
            .unwrap();
        }
        assert!(feedback.heard(123).is_empty());
        assert_eq!(
            feedback.heard(124),
            vec![Launch {
                frame: 123,
                track: 0,
                slot: None
            }]
        );
        assert!(feedback.heard(125).is_empty());
    }
    #[test]
    fn beat_grid_does_not_drift() {
        for bpm in 30..=300 {
            for n in [1, 2, 7, 100, 10000] {
                let beat = |i: u64| (i * 60 * RATE as u64 + bpm as u64 / 2) / bpm as u64;
                assert_eq!(boundary(beat(n) - 1, bpm, 1), beat(n));
                assert_eq!(boundary(beat(n), bpm, 1), beat(n + 1));
            }
        }
    }
}

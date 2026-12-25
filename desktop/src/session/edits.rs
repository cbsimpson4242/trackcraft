// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::audio::Launch;
use std::process::Command;

impl Clip {
    pub fn slice(&self, from: u64, to: u64) -> Option<Self> {
        let start = from.max(self.start);
        let end = to.min(self.end());
        (start < end).then(|| Self {
            start,
            offset: self.offset + start - self.start,
            len: end - start,
            ..self.clone()
        })
    }

    pub fn gain(&self, frame: u64) -> f32 {
        if self.silent {
            return 0.;
        }
        let ramp = |(a, b): (u64, u64)| {
            (frame.saturating_sub(a) as f32 / (b - a).saturating_sub(1).max(1) as f32).min(1.)
        };
        self.fade_in.map_or(1., ramp) * (1. - self.fade_out.map_or(0., ramp))
    }
}

impl Track {
    pub fn punch(
        path: &Path,
        start: u64,
        compensation: u64,
        punch: Option<(u64, u64)>,
    ) -> Result<Self> {
        let mut t = Self::take(path, 0)?;
        let (a, b) = punch.unwrap_or((0, MAX_FRAMES));
        ensure!(
            a < b && b <= MAX_FRAMES && start < MAX_FRAMES && compensation <= RATE as u64,
            "Invalid punch range or compensation"
        );
        let first = a.max(start.saturating_sub(compensation));
        let last = b.min((start + t.media.frames).saturating_sub(compensation));
        ensure!(
            first < last,
            "No audio inside punch range. Full take at {}",
            path.display()
        );
        t.lane.clips[0] = Clip {
            start: first,
            offset: first + compensation - start,
            len: last - first,
            ..Default::default()
        };
        Ok(t)
    }

    fn stretch(&mut self, index: usize, frames: u64) -> Result<()> {
        let c = &self.lane.clips[index];
        ensure!(
            (1..=MAX_MEDIA - self.media.frames).contains(&frames) && c.start + frames <= MAX_FRAMES,
            "Stretch exceeds media or timeline limit"
        );
        let speed = c.len as f64 / frames as f64;
        ensure!(
            (0.5..=2.).contains(&speed),
            "Choose between half and twice the original length"
        );
        let temp = NamedTempFile::new()?;
        let filter=format!("atrim=start_sample={}:end_sample={},asetpts=PTS-STARTPTS,atempo={speed},apad,atrim=end_sample={frames}",c.offset,c.offset+c.len);
        let result = Command::new("ffmpeg")
            .args(["-nostdin", "-v", "error", "-y", "-i"])
            .arg(&self.media.path)
            .args(["-af", &filter, "-c:a", "pcm_f32le", "-f", "wav"])
            .arg(temp.path())
            .status()
            .context("Stretch requires FFmpeg")?;
        ensure!(result.success(), "FFmpeg stretch failed");
        let mut stretched = WavReader::open(temp.path())?;
        ensure!(
            stretched.duration() as u64 == frames && stretched.spec() == spec(),
            "Invalid stretched audio"
        );
        // Keep sibling placements on the original samples. Undo owns the old media.
        let replacement = create(self.lane.name.clone(), |out| {
            let mut original = WavReader::open(&self.media.path)?;
            for x in original.samples::<f32>().chain(stretched.samples::<f32>()) {
                out.write_sample(x?)?;
            }
            Ok(())
        })?;
        let (first, end) = (c.offset, self.media.frames);
        let curves = crate::audio::automation::remap(c, |at| {
            end + ((at - first) as f64 / speed).round() as u64
        });
        self.lane.clips[index] = Clip {
            start: c.start,
            offset: end,
            len: frames,
            silent: c.silent,
            curves,
            ..Default::default()
        };
        self.media = replacement.media;
        // A stretched lane has extra source regions. Preserve them on future synth edits.
        self.lane.has_appended_audio = true;
        Ok(())
    }
}

impl Session {
    /// Render both sides independently. The original media remains intact for undo.
    pub fn warp(&mut self, track: usize, index: usize, from: u64, to: u64) -> Result<()> {
        self.written(track)?;
        let mut next = self.clone();
        let t = next.tracks.get_mut(track).context("Select a track")?;
        let c = t.lane.clips.get(index).context("Select a clip")?.clone();
        ensure!(
            from != to && c.start < to && to < c.end() && t.split(index, from),
            "Keep anchor and destination inside the clip"
        );
        t.stretch(index, to - c.start)?;
        t.lane.clips[index + 1].start = to;
        t.stretch(index + 1, c.end() - to)?;
        *self = next;
        Ok(())
    }
    pub fn edit(&mut self, track: usize, clip: usize, action: &str, frames: u64) -> Result<()> {
        let c = self
            .tracks
            .get(track)
            .and_then(|t| t.lane.clips.get(clip))
            .context("Select a clip")?
            .clone();
        match action {
            "Group split" => {
                let mut changed = false;
                for t in &mut self.tracks {
                    for i in (0..t.lane.clips.len()).rev() {
                        changed |= t.split(i, frames);
                    }
                }
                ensure!(changed, "Move the cursor inside a clip");
            }
            "Comp" => {
                let group = self.tracks[track].lane.comp_group;
                ensure!(
                    group != 0
                        && self
                            .tracks
                            .iter()
                            .filter(|t| t.lane.comp_group == group)
                            .count()
                            > 1,
                    "Assign at least two takes to the same comp group"
                );
                for (i, t) in self.tracks.iter_mut().enumerate() {
                    if t.lane.comp_group != group {
                        continue;
                    }
                    if i == track {
                        t.lane.clips[clip].silent = false;
                        continue;
                    }
                    for j in (0..t.lane.clips.len()).rev() {
                        t.split(j, c.end());
                        t.split(j, c.start);
                    }
                    for part in &mut t.lane.clips {
                        if part.start >= c.start && part.end() <= c.end() {
                            part.silent = true;
                        }
                    }
                }
            }
            "Stretch" => {
                self.written(track)?;
                self.tracks[track].stretch(clip, frames)?
            }
            "Fade in" | "Fade out" => {
                ensure!(
                    (2..=c.len).contains(&frames),
                    "Fade must fit inside the clip"
                );
                let target = &mut self.tracks[track].lane.clips[clip];
                if action == "Fade in" {
                    target.fade_in = Some((c.offset, c.offset + frames));
                } else {
                    target.fade_out = Some((c.offset + c.len - frames, c.offset + c.len));
                }
            }
            "Crossfade" => {
                let clips = &mut self.tracks[track].lane.clips;
                let (j, next) = clips
                    .iter()
                    .enumerate()
                    .filter(|(_, n)| {
                        n.start > c.start && n.start + 1 < c.end() && n.end() >= c.end()
                    })
                    .min_by_key(|(_, n)| n.start)
                    .context("Overlap the end with a later clip on this lane")?;
                let overlap = c.end() - next.start;
                clips[j].fade_in = Some((next.offset, next.offset + overlap));
                clips[clip].fade_out = Some((c.offset + c.len - overlap, c.offset + c.len));
            }
            _ => bail!("Unknown edit"),
        }
        Ok(())
    }

    pub fn capture(&mut self, events: &[Launch], end: u64) -> Result<()> {
        ensure!(
            end <= self.end() && events.windows(2).all(|w| w[0].frame <= w[1].frame),
            "Invalid performance range"
        );
        let mut next = self.clone();
        let mut count = 0;
        for (i, t) in next.tracks.iter_mut().enumerate() {
            let original = &self.tracks[i].lane.clips;
            let mut clips = Vec::new();
            let mut add = |part: Clip| -> Result<()> {
                count += 1;
                ensure!(count <= 32000, "Performance too dense to capture");
                clips.push(part);
                Ok(())
            };
            let mut from = 0;
            let mut active: Option<usize> = None;
            let mut changed = false;
            for e in events
                .iter()
                .filter(|e| e.track == i && e.frame < end)
                .chain(std::iter::once(&Launch {
                    track: i,
                    slot: None,
                    frame: end,
                }))
            {
                if let Some(slot) = active {
                    let c = self.tracks[i]
                        .lane
                        .slot(slot)
                        .context("Missing launch clip")?;
                    while from < e.frame {
                        let len = c.len.min(e.frame - from);
                        add(Clip {
                            start: from,
                            len,
                            ..c.clone()
                        })?;
                        from += len;
                    }
                } else {
                    for part in original.iter().filter_map(|c| c.slice(from, e.frame)) {
                        add(part)?;
                    }
                }
                active = e.slot;
                changed |= active.is_some();
                from = e.frame;
            }
            if changed {
                for part in original.iter().filter_map(|c| c.slice(end, MAX_FRAMES)) {
                    add(part)?;
                }
                t.lane
                    .slots
                    .get_or_insert_with(|| original.iter().take(16).cloned().map(Some).collect());
                t.lane.clips = clips;
            }
        }
        *self = next;
        Ok(())
    }
}

pub(super) fn valid_notes(notes: &[(u8, u8, u8)]) -> bool {
    notes.len() <= 2048
        && notes
            .iter()
            .all(|&(step, key, v)| step < 16 && key < 128 && (1..128).contains(&v))
}

#[cfg(test)]
pub fn pattern(bpm: u32, notes: Vec<(u8, u8, u8)>) -> Result<Track> {
    synth(bpm, notes, Voice::Sine, 0)
}

impl Session {
    /// Only invoked by an explicit user action. Never construct a filter from
    /// session metadata during load, playback or export.
    pub fn print_effect(
        &mut self,
        track: usize,
        library: &str,
        label: &str,
        controls: &str,
    ) -> Result<()> {
        use std::process::Stdio;
        use std::time::{Duration, Instant};
        self.written(track)?;
        let t = self.tracks.get_mut(track).context("Select a lane")?;
        for name in [library, label] {
            ensure!(
                !name.is_empty()
                    && name.len() <= 128
                    && name
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'),
                "Use a library base name and plugin label"
            );
        }
        let mut filter = format!("ladspa=file={library}:plugin={label}");
        if !controls.is_empty() {
            ensure!(
                controls.len() <= 1024
                    && controls
                        .split('|')
                        .all(|v| v.parse::<f32>().is_ok_and(f32::is_finite)),
                "Use finite control values separated by |"
            );
            filter.push_str(":controls=");
            filter.push_str(controls);
        }
        let temp = NamedTempFile::new()?;
        let mut child = Command::new("ffmpeg")
            .args(["-nostdin", "-v", "error", "-y", "-i"])
            .arg(&t.media.path)
            .args(["-af", &filter, "-ac", "2", "-c:a", "pcm_f32le", "-f", "wav"])
            .arg(temp.path())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .context("Printing needs FFmpeg with LADSPA")?;
        let start = Instant::now();
        loop {
            if let Some(status) = child.try_wait()? {
                ensure!(
                    status.success(),
                    "Could not print effect. Check installed LADSPA library, label and controls"
                );
                break;
            }
            if start.elapsed() > Duration::from_secs(120) {
                let _ = child.kill();
                let _ = child.wait();
                bail!("Effect timed out. Original lane intact")
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let path = temp.path().to_owned();
        let media = inspect(&path, Some(temp.into_temp_path()))?;
        ensure!(
            media.frames == t.media.frames,
            "Effect changed duration. Original lane intact"
        );
        t.media = Arc::new(media);
        t.lane.effect_print = Some((library.into(), label.into(), controls.into()));
        Ok(())
    }
}

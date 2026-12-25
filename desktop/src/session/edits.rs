// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(dead_code)] // Classic offers only part of this.
use super::{
    elastic::{used, Edit, Warp},
    onsets::analyze,
    sequence::{MAX_KIT, SEAM},
    stretch::Progress,
    *,
};
use crate::audio::{automation, Launch};
use std::process::Command;
use trackcraft_native::dsp::Meter;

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
        next.elastic(track, index, Edit::Length(to - c.start))?;
        next.tracks[track].lane.clips[index + 1].start = to;
        next.elastic(track, index + 1, Edit::Length(c.end() - to))?;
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
            "Stretch" => self.elastic(track, clip, Edit::Length(frames))?,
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

/// Where to cut a clip.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cut {
    Onsets,
    Markers,
    /// Lines this many beats apart.
    Grid(f64),
}
/// Most pieces one cut may make.
pub const MAX_SLICES: usize = 8192;
/// Closest cuts: 10 ms.
const NEAR: u64 = 480;

/// A range that was printed to audio, ready to be put in a session.
pub struct Printed {
    track: usize,
    base: Vec<Clip>,
    from: Arc<Media>,
    media: Arc<Media>,
    clips: Vec<Clip>,
    /// The new clip.
    pub clip: usize,
}

impl Session {
    fn clip(&self, track: usize, clip: usize) -> Result<(&Track, &Clip)> {
        let t = self.tracks.get(track).context("Select a clip")?;
        Ok((t, t.lane.clips.get(clip).context("Select a clip")?))
    }
    /// Timeline frames inside a clip, rising and at least 10 ms apart.
    pub fn cuts(
        &self,
        track: usize,
        clip: usize,
        cut: Cut,
        progress: &Progress,
    ) -> Result<Vec<u64>> {
        let (t, c) = self.clip(track, clip)?;
        if cut == Cut::Onsets {
            // They are looked for in the stored audio.
            self.written(track)?;
        }
        let w = Warp::of(c)?;
        let mut at: Vec<u64> = match cut {
            Cut::Onsets => {
                let heard = analyze(&t.media, w.region(), progress)?;
                w.seen(heard.onsets(w.style().sense).into_iter())
                    .into_iter()
                    .map(|s| c.start + w.time_of(s as f64).round().max(0.) as u64)
                    .collect()
            }
            Cut::Markers => w.markers().iter().map(|m| c.start + m.1).collect(),
            Cut::Grid(beats) => {
                ensure!((0.01..=64.).contains(&beats), "Choose a grid");
                let mut out = vec![];
                for s in self.sections() {
                    let step = beats * RATE as f64 * 60. / s.bpm as f64;
                    let first = c.start.max(s.frame) - s.frame;
                    let mut n = (first as f64 / step).ceil();
                    loop {
                        let at = s.frame + (n * step).round() as u64;
                        if at >= s.end.min(c.end()) || out.len() > MAX_SLICES {
                            break;
                        }
                        out.push(at);
                        n += 1.;
                    }
                }
                out
            }
        };
        let mut last = c.start;
        at.retain(|a| {
            let good = *a >= last + NEAR && a + NEAR <= c.end();
            if good {
                last = *a;
            }
            good
        });
        ensure!(
            !at.is_empty(),
            match cut {
                Cut::Onsets => "No onsets inside the clip. Raise the sensitivity",
                Cut::Markers => "No warp markers inside the clip",
                Cut::Grid(_) => "No grid lines inside the clip",
            }
        );
        ensure!(at.len() < MAX_SLICES, "Too many slices. Choose fewer cuts");
        Ok(at)
    }

    /// Cut a clip into clips in place. They sound the same as before. Each
    /// takes just its own part of the clip's automation.
    pub fn slice(&mut self, track: usize, clip: usize, cuts: &[u64]) -> Result<()> {
        let (_, c) = self.clip(track, clip)?;
        ensure!(
            cuts.windows(2).all(|w| w[0] < w[1])
                && cuts.iter().all(|a| c.start < *a && *a < c.end()),
            "Cut inside the clip"
        );
        let edges: Vec<u64> = std::iter::once(c.start)
            .chain(cuts.iter().copied())
            .chain(std::iter::once(c.end()))
            .collect();
        let parts: Vec<Clip> = edges
            .windows(2)
            .filter_map(|w| c.slice(w[0], w[1]))
            .map(|mut p| {
                let (from, to) = (p.offset, p.offset + p.len);
                p.fade_in = p.fade_in.filter(|f| f.1 > from);
                p.fade_out = p.fade_out.filter(|f| f.0 < to);
                p.brace = p.brace.filter(|b| b.0 < to && b.1 > from);
                p.curves = automation::remap(&p, |at| at);
                p.pruned()
            })
            .collect();
        let clips = &mut self.tracks[track].lane.clips;
        clips.splice(clip..clip + 1, parts);
        Ok(())
    }

    /// A sampler track with one pad per slice, and notes that replay the clip
    /// through a copy of the track's devices. Its clip keeps the automation of
    /// what both tracks have: gain and pan ahead of the devices, and those.
    /// The rest stays with the original.
    pub fn slice_kit(&self, track: usize, clip: usize, cuts: &[u64]) -> Result<Track> {
        self.written(track)?;
        let (t, c) = self.clip(track, clip)?;
        ensure!(!c.silent, "Select a clip that is not silenced");
        ensure!(
            c.len <= MAX_KIT,
            "A kit holds up to four minutes. Mark a shorter region"
        );
        let edges: Vec<u64> = std::iter::once(c.start)
            .chain(cuts.iter().copied())
            .chain(std::iter::once(c.end()))
            .collect();
        ensure!(edges.windows(2).all(|w| w[0] < w[1]), "Cut inside the clip");
        let count = edges.len() - 1;
        ensure!(
            count <= 128,
            "{count} slices, but a kit has 128 pads. Lower the sensitivity or cut on a wider grid"
        );
        let mut source = vec![0f32; c.len as usize * 2];
        let mut scratch = source.clone();
        c.mix(&mut t.media.reader()?, c.offset, &mut source, &mut scratch)?;
        let bpm = self.section(c.start).bpm;
        let per = RATE as f64 * 60. / (bpm as f64 * PPQ as f64);
        let tick = |at: u64| ((at - c.start) as f64 / per).round() as u32;
        let bars = (tick(c.end()) + 1).div_ceil(BAR).max(1);
        ensure!(bars <= MAX_BARS, "The clip is too long for one sequence");
        let mut seq = Sequence::new(bpm, bars);
        // The first pad on C1 leaves room for all of them.
        let root = if count <= 92 { 36 } else { (128 - count) as u8 };
        seq.instrument = Instrument::Sampler;
        seq.attack = 0;
        seq.release = 0;
        seq.sample = Some(Sample { len: c.len, root });
        for (i, w) in edges.windows(2).enumerate() {
            let (from, to) = (w[0] - c.start, w[1] - c.start);
            // Each pad runs on into the next, where one fades into the other.
            let len = (to + SEAM).min(c.len) - from;
            seq.pads.push((from as u32, len as u32));
            let (a, b) = (tick(w[0]), tick(w[1]) + 1);
            seq.notes.push(Note {
                tick: a,
                key: root + i as u8,
                len: (b - a).max(1).min(seq.ticks() - a),
                velocity: 127,
                expression: Default::default(),
                ops: Default::default(),
            });
        }
        seq.tidy();
        let name: String = format!("Slices {}", t.lane.name).chars().take(80).collect();
        let mut out = sequence_track(name, seq, Voice::Sine, 0, &source)?;
        let new = &mut out.lane.clips[0];
        new.start = c.start;
        new.len = new.len.min(c.len);
        ensure!(new.end() <= MAX_FRAMES, "Clip exceeds timeline limit");
        // Sounds the way the original does from here on.
        out.lane.volume = t.lane.volume;
        out.lane.pan = t.lane.pan;
        out.lane.chain = t.lane.chain.clone();
        let new = &mut out.lane.clips[0];
        new.curves = automation::remap(c, |at| at - c.offset);
        new.curves.retain(|x| {
            use automation::Param::{Gain, Insert, Pan};
            let ours = |id| t.lane.chain.iter().any(|d| d.id == id && id != 0);
            matches!(x.param, Gain | Pan)
                || matches!(x.param, Insert { device, .. } if ours(device))
        });
        Ok(out)
    }

    /// The clip gain at which its peak, or its loudness in LUFS, reaches a
    /// target. Fades and the gain envelope count, pan does not.
    pub fn normal_gain(
        &self,
        track: usize,
        clip: usize,
        loudness: Option<f64>,
        target: f64,
        progress: &Progress,
    ) -> Result<f32> {
        self.written(track)?;
        let (t, c) = self.clip(track, clip)?;
        let mut c = c.clone();
        (c.level.gain, c.level.pan) = (1., 0.);
        let mut media = t.media.reader()?;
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
            None => 10f64.powf(target / 20.) / peak as f64,
            Some(_) => {
                let now = meter.result().integrated;
                ensure!(
                    now.is_finite(),
                    "Loudness needs at least 0.4 seconds of audible sound"
                );
                10f64.powf((target - now) / 20.)
            }
        };
        Ok((gain as f32).clamp(0., level::MAX_GAIN))
    }

    /// Print everything the clips of a track do between two frames into one
    /// clip, before the track's own effects. The sources stay. Automation the
    /// clips brought along acts on those effects, so it is not printed: the new
    /// clip takes it over.
    pub fn consolidate(
        &self,
        track: usize,
        (from, to): (u64, u64),
        progress: &Progress,
    ) -> Result<Printed> {
        let t = self.tracks.get(track).context("Select a track")?;
        ensure!(
            t.lane.plugin.as_ref().is_none_or(|p| !p.instrument())
                && !(t.lane.modular.active() && t.sequence().is_ok()),
            "Bounce the instrument to audio before consolidating"
        );
        self.written(track)?;
        ensure!(from < to && to <= MAX_FRAMES, "Select a range");
        let inside = t.lane.clips.iter().filter_map(|c| c.slice(from, to));
        let inside: Vec<Clip> = inside.collect();
        ensure!(!inside.is_empty(), "No clips in this range");
        let len = to - from;
        let mut keep = t.media.frames;
        if keep + len > MAX_MEDIA {
            // Give up what no clip plays any more.
            let slots = t.lane.slots.iter().flatten().flatten();
            keep = t
                .lane
                .clips
                .iter()
                .chain(slots)
                .map(used)
                .max()
                .unwrap_or(0);
        }
        ensure!(keep + len <= MAX_MEDIA, "Track audio exceeds three hours");
        let mut out = media::Build::new(&t.media, keep);
        let slot = out.reserve(len)?;
        let mut media = t.media.reader()?;
        let mut block = vec![0f32; 1 << 15];
        let mut scratch = block.clone();
        progress.begin(len);
        for at in (0..len).step_by(block.len() / 2) {
            let n = (len - at).min(block.len() as u64 / 2);
            let block = &mut block[..n as usize * 2];
            block.fill(0.);
            let (a, b) = (from + at, from + at + n);
            for c in &inside {
                let (p, q) = (a.max(c.start), b.min(c.end()));
                if p < q {
                    let part = &mut block[(p - a) as usize * 2..(q - a) as usize * 2];
                    c.mix(&mut media, c.offset + p - c.start, part, &mut scratch)?;
                }
            }
            slot.write(at, block)?;
            progress.step(n)?;
        }
        let new = Clip {
            start: from,
            offset: keep,
            len,
            curves: automation::gathered(self, track, (from, to), keep),
            ..Clip::default()
        };
        let mut clips = vec![];
        for c in &t.lane.clips {
            clips.extend(c.slice(0, from));
            clips.extend(c.slice(to, MAX_FRAMES));
        }
        let clip = clips.iter().filter(|c| c.start < from).count();
        clips.sort_by_key(|c| c.start);
        clips.insert(clip, new);
        Ok(Printed {
            track,
            base: t.lane.clips.clone(),
            from: t.media.clone(),
            media: Arc::new(out.finish()?),
            clips,
            clip,
        })
    }
    pub fn place(&mut self, printed: Printed) -> Result<()> {
        let t = self.tracks.get_mut(printed.track);
        let t = t
            .filter(|t| t.lane.clips == printed.base && Arc::ptr_eq(&t.media, &printed.from))
            .context("The track changed meanwhile. Repeat the edit")?;
        t.media = printed.media;
        t.lane.clips = printed.clips;
        t.lane.has_appended_audio = true;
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
        let input = t.media.flat()?;
        let mut child = Command::new("ffmpeg")
            .args(["-nostdin", "-v", "error", "-y", "-i"])
            .arg(&input.path)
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

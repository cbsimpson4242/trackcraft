// SPDX-License-Identifier: GPL-3.0-or-later
use super::{
    elastic::{used, Edit, Warp},
    onsets::analyze,
    sequence::{instrument_track, MAX_KIT, SEAM},
    stretch::Progress,
    takes::Place,
    *,
};
use crate::audio::{
    automation,
    instruments::{self, Kind, Pad, Patch, Zone},
    wavetable::{self, Own},
};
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
}

impl Track {
    #[allow(dead_code)] // Only Classic records one take at a time.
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
                        n.audio == c.audio && n.start > c.start && n.start + 1 < c.end() && n.end() >= c.end()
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
}

/// See `Session::slices`. Frames count from the start of the clip.
struct Slices {
    name: String,
    edges: Vec<u64>,
    len: u64,
    /// Key of the first one.
    root: u8,
    source: Vec<f32>,
    seq: Sequence,
}
/// Where to cut a clip.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cut {
    Onsets,
    Markers,
    /// Where the events of the clip begin and end.
    Events,
    /// Lines this many beats apart.
    Grid(f64),
}
/// Most pieces one cut may make.
pub const MAX_SLICES: usize = 8192;
/// Closest cuts: 10 ms.
const NEAR: u64 = 480;

/// Leave out cuts that are too close to each other or to the edges of a clip.
fn apart(at: &mut Vec<u64>, c: &Clip) {
    let mut last = c.start;
    at.retain(|a| {
        let good = *a >= last + NEAR && a + NEAR <= c.end();
        if good {
            last = *a;
        }
        good
    });
}
/// Cuts of a clip that come from its events.
fn event_cuts(t: &Track, c: &Clip, cut: Cut, progress: &Progress) -> Result<Vec<u64>> {
    let all = c.stretches((c.start, c.end()), MAX_SLICES);
    let all = all.context("Too many slices. Choose fewer cuts")?;
    let mut at = vec![];
    for e in all.iter().filter(|e| !e.silent) {
        match cut {
            Cut::Markers => {
                let w = Warp::of(e)?;
                at.extend(w.markers().iter().map(|m| e.start + m.1));
            }
            Cut::Onsets => {
                let found = events::onsets_of(t, e, progress)?;
                at.extend(found.iter().map(|o| e.start + o.at));
            }
            _ => at.extend([e.start, e.end()]),
        }
    }
    at.sort_unstable();
    at.dedup();
    apart(&mut at, c);
    ensure!(
        !at.is_empty(),
        match cut {
            Cut::Onsets => "No onsets inside the clip. Raise the sensitivity",
            Cut::Markers => "No warp markers inside the clip",
            _ => "This clip has a single event",
        }
    );
    ensure!(at.len() < MAX_SLICES, "Too many slices. Choose fewer cuts");
    Ok(at)
}

/// A range that was printed to audio, ready to be put in a session.
pub struct Printed {
    track: usize,
    base: Vec<Clip>,
    from: Track,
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
        if let Some((s, Place::Clip(clip))) = self.aside(track, Place::Clip(clip))? {
            return s.cuts(track, clip, cut, progress);
        }
        let (t, c) = self.clip(track, clip)?;
        if cut == Cut::Onsets {
            // They are looked for in the stored audio.
            self.flat(track)?;
        }
        if matches!(cut, Cut::Events) || c.reel.is_some() && !matches!(cut, Cut::Grid(_)) {
            return event_cuts(t, c, cut, progress);
        }
        let w = || Warp::of(c);
        let mut at: Vec<u64> = match cut {
            Cut::Events => vec![],
            Cut::Onsets => {
                let w = w()?;
                let heard = analyze(&t.media, w.region(), progress)?;
                w.seen(heard.onsets(w.style().sense).into_iter())
                    .into_iter()
                    .map(|s| c.start + w.time_of(s as f64).round().max(0.) as u64)
                    .collect()
            }
            Cut::Markers => w()?.markers().iter().map(|m| c.start + m.1).collect(),
            Cut::Grid(beats) => {
                ensure!((0.01..=64.).contains(&beats), "Choose a grid");
                let map = self.sections();
                let next = |at: &u64| Some(tempo::next_line(&map, *at, |_| beats));
                let lines = std::iter::successors(next(&c.start), next);
                lines
                    .take_while(|at| *at < c.end())
                    .take(MAX_SLICES + 1)
                    .collect()
            }
        };
        apart(&mut at, c);
        ensure!(
            !at.is_empty(),
            match cut {
                Cut::Onsets => "No onsets inside the clip. Raise the sensitivity",
                Cut::Markers => "No warp markers inside the clip",
                Cut::Events => "This clip has a single event",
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
                if !p.loops() {
                    // One that repeats needs all of its round.
                    p.curves = automation::remap(&p, |at| at);
                }
                p.pruned()
            })
            .collect();
        let clips = &mut self.tracks[track].lane.clips;
        clips.splice(clip..clip + 1, parts);
        Ok(())
    }

    /// A drum machine track with one pad per slice, and notes that replay the
    /// clip through a copy of the track's devices. Its clip keeps the automation
    /// of what both tracks have: gain and pan ahead of the devices, and those.
    /// The rest stays with the original. More slices than the drum machine has
    /// pads go to the sampler, a key each.
    pub fn slice_pads(&self, track: usize, clip: usize, cuts: &[u64]) -> Result<Track> {
        let slices = self.slices(track, clip, cuts)?;
        let count = slices.edges.len() - 1;
        let mut patch = if count <= instruments::PADS {
            Patch::new(Kind::Drums)
        } else {
            Patch::new(Kind::Sampler).with(&[
                ("play.level", 0.),
                ("filter.cutoff", 20_000.),
                ("filter.track", 0.),
                ("filter.envelope", 0.),
                ("filter.resonance", 0.),
                ("amp_env.attack", 0.),
                ("amp_env.velocity", 100.),
                ("voice.count", 64.),
            ])
        };
        let mut bank = vec![];
        for (i, w) in slices.edges.windows(2).enumerate() {
            let (from, to) = (w[0], (w[1] + SEAM).min(slices.len));
            let mut part = slices.source[from as usize * 2..to as usize * 2].to_vec();
            // Neighbours fade into each other, so in a row they add up to the
            // recording. Voices end a moment after the sample does.
            for k in 0..SEAM.min(to - from) {
                let gain = k as f32 / SEAM as f32;
                let last = (to - from - 1 - k) as usize;
                let edges = [(from > 0, k as usize), (w[1] < slices.len, last)];
                for (_, at) in edges.into_iter().filter(|e| e.0) {
                    part[at * 2] *= gain;
                    part[at * 2 + 1] *= gain;
                }
            }
            part.resize(part.len() + 2 * SEAM as usize, 0.);
            let name = format!("Slice {}", i + 1);
            if patch.kind == Kind::Drums {
                for (k, value) in [(0, instruments::SAMPLE as f32), (2, 10_000.), (4, 0.)] {
                    patch.put(instruments::pad_place(i, k), value);
                }
                let sample = Some(i as u16);
                *patch.pad_mut(i) = Pad {
                    name,
                    sample,
                    ..Pad::default()
                };
            } else {
                let key = slices.root + i as u8;
                let frames = part.len() as u64 / 2;
                patch.zones.push(Zone {
                    low: key,
                    high: key,
                    once: true,
                    ..Zone::new(name, i as u16, frames, key)
                });
            }
            bank.push(bank::keep(&part)?);
        }
        let mut seq = slices.seq.clone();
        seq.play_with(patch);
        let out = instrument_track(slices.name.clone(), seq, 0, bank)?;
        self.sliced(track, clip, out)
    }
    /// A sampler track with a zone for every slice, all of one recording, and
    /// notes that replay the clip. The zones can be moved on from there.
    pub fn slice_zones(&self, track: usize, clip: usize, cuts: &[u64]) -> Result<Track> {
        let slices = self.slices(track, clip, cuts)?;
        let mut patch = Patch::new(Kind::Sampler).with(&[
            ("play.level", 0.),
            ("amp_env.attack", 0.),
            ("amp_env.velocity", 100.),
            ("voice.count", 64.),
        ]);
        let mut whole = Zone::new(slices.name.clone(), 0, slices.len, slices.root);
        let seconds = slices.len as f64 / RATE as f64;
        whole.beats = (seconds * slices.seq.bpm.f64() / 60.) as f32;
        let edges = slices.edges.len();
        let marks = &slices.edges[1..edges - 1];
        let trigger = analysis::Trigger::Slice;
        patch.zones = match marks.is_empty() {
            true => vec![whole],
            false => analysis::apart(&whole, marks, slices.root, trigger)?,
        };
        let mut seq = slices.seq.clone();
        seq.play_with(patch);
        let bank = vec![bank::keep(&slices.source)?];
        let out = instrument_track(slices.name.clone(), seq, 0, bank)?;
        self.sliced(track, clip, out)
    }
    /// The marked region of a clip, or all of it.
    fn marked(&self, track: usize, clip: usize) -> Result<Clip> {
        let (_, c) = self.clip(track, clip)?;
        let region = c.brace.and_then(|(a, b)| {
            let at = |f: u64| c.place(f).max(0) as u64;
            c.slice(at(a), at(b))
        });
        Ok(region.unwrap_or_else(|| c.clone()))
    }
    /// A wavetable from what a clip sounds like, and the pitch it was cut at.
    pub fn clip_waves(&self, track: usize, clip: usize, count: usize) -> Result<(Own, f64)> {
        let (name, sound) = self.clip_sound(track, clip)?;
        wavetable::cut(&name, &sound, count)
    }
    /// The same for a clip without a pitch: each cycle is the spectrum at its
    /// place.
    pub fn clip_spectra(&self, track: usize, clip: usize, count: usize) -> Result<Own> {
        let (name, sound) = self.clip_sound(track, clip)?;
        wavetable::spectra(&name, &sound, count)
    }
    /// What a clip or its marked region sounds like, and the name of its track.
    fn clip_sound(&self, track: usize, clip: usize) -> Result<(String, Vec<f32>)> {
        if let Some((s, Place::Clip(clip))) = self.aside(track, Place::Clip(clip))? {
            return s.clip_sound(track, clip);
        }
        self.written(track)?;
        let t = self.tracks.get(track).context("Select a clip")?;
        let c = self.marked(track, clip)?;
        ensure!(!c.silent, "Select a clip that is not silenced");
        ensure!(
            c.len <= RATE as u64 * 60,
            "A wavetable comes from up to one minute. Mark a shorter region"
        );
        let mut source = vec![0f32; c.len as usize * 2];
        let mut scratch = source.clone();
        c.mix(&mut t.media.reader()?, c.offset, &mut source, &mut scratch)?;
        Ok((t.lane.name.clone(), source))
    }
    /// A track with a synth on such a table, and one note as long as the clip
    /// at the pitch it had.
    pub fn wave_track(&self, track: usize, clip: usize, count: usize) -> Result<Track> {
        let (own, key) = self.clip_waves(track, clip, count)?;
        let (t, c) = (&self.tracks[track], self.marked(track, clip)?);
        let mut patch = Patch::new(Kind::Wavetable).with(&[("osc2.level", 0.)]);
        patch.waves[0] = Some(own);
        let map = self.sections();
        let bpm = tempo::at(&map, c.start).bpm_at(c.start);
        let beat = |at: u64| tempo::beat(&map, at as f64);
        let ticks = (beat(c.end()) - beat(c.start)) * PPQ as f64;
        let bars = (ticks as u32 + 1).div_ceil(BAR).max(1);
        ensure!(bars <= MAX_BARS, "The clip is too long for one sequence");
        let mut seq = Sequence::new(bpm, bars);
        seq.notes.push(Note {
            tick: 0,
            key: key.round().clamp(0., 127.) as u8,
            len: (ticks as u32).clamp(1, seq.ticks()),
            velocity: 100,
            expression: Default::default(),
            ops: Default::default(),
        });
        seq.play_with(patch);
        let name = format!("Waves {}", t.lane.name).chars().take(80).collect();
        let mut out = instrument_track(name, seq, 0, vec![])?;
        let new = &mut out.lane.clips[0];
        new.start = c.start;
        ensure!(new.end() <= MAX_FRAMES, "Clip exceeds timeline limit");
        Ok(out)
    }
    /// As earlier builds made a kit: the recording once, behind the notes of a
    /// one-sample sampler that is cut into pads. Projects have them still.
    #[cfg(test)]
    pub fn slice_kit(&self, track: usize, clip: usize, cuts: &[u64]) -> Result<Track> {
        let slices = self.slices(track, clip, cuts)?;
        let mut seq = slices.seq.clone();
        seq.instrument = Instrument::Sampler;
        seq.attack = 0;
        seq.release = 0;
        let (len, root) = (slices.len, slices.root);
        seq.sample = Some(Sample { len, root });
        for w in slices.edges.windows(2) {
            // Each pad runs on into the next, where one fades into the other.
            let size = (w[1] + SEAM).min(len) - w[0];
            seq.pads.push((w[0] as u32, size as u32));
        }
        let name = slices.name.clone();
        let out = sequence_track(name, seq, Voice::Sine, 0, &slices.source)?;
        self.sliced(track, clip, out)
    }
    /// What a clip sounds like, where it is cut, and notes that play the parts
    /// one after the other.
    fn slices(&self, track: usize, clip: usize, cuts: &[u64]) -> Result<Slices> {
        if let Some((s, Place::Clip(clip))) = self.aside(track, Place::Clip(clip))? {
            return s.slices(track, clip, cuts);
        }
        self.flat(track)?;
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
        let heard = self.spelled(t);
        heard.lane.clips[clip].mix(&mut t.media.reader()?, c.offset, &mut source, &mut scratch)?;
        let map = self.sections();
        let bpm = tempo::at(&map, c.start).bpm_at(c.start);
        let zero = tempo::beat(&map, c.start as f64);
        let tick = |at: u64| {
            let beat = tempo::beat(&map, at as f64) - zero;
            (beat * PPQ as f64).round() as u32
        };
        let bars = (tick(c.end()) + 1).div_ceil(BAR).max(1);
        ensure!(bars <= MAX_BARS, "The clip is too long for one sequence");
        let mut seq = Sequence::new(bpm, bars);
        // The first pad on C1 leaves room for all of them.
        let root = if count <= 92 { 36 } else { (128 - count) as u8 };
        for (i, w) in edges.windows(2).enumerate() {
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
        Ok(Slices {
            name: format!("Slices {}", t.lane.name).chars().take(80).collect(),
            edges: edges.iter().map(|at| at - c.start).collect(),
            len: c.len,
            root,
            source,
            seq,
        })
    }
    /// Put a kit where its clip was, and let it sound the way that did.
    fn sliced(&self, track: usize, clip: usize, mut out: Track) -> Result<Track> {
        let (t, c) = self.clip(track, clip)?;
        let new = &mut out.lane.clips[0];
        new.start = c.start;
        new.len = new.len.min(c.len);
        ensure!(new.end() <= MAX_FRAMES, "Clip exceeds timeline limit");
        // Sounds the way the original does from here on.
        out.lane.volume = t.lane.volume;
        out.lane.pan = t.lane.pan;
        out.lane.chain = t.lane.chain.clone();
        let new = &mut out.lane.clips[0];
        new.curves = automation::remap(&t.lane.written_out(c), |at| at - c.offset);
        new.curves.retain(|x| {
            use automation::Param::{Gain, Insert, Pan};
            let ours = |id| t.lane.chain.iter().any(|d| d.id == id && id != 0);
            let p = x.param.base();
            matches!(p, Gain | Pan) || matches!(p, Insert { device, .. } if ours(*device))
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
        if let Some((s, Place::Clip(clip))) = self.aside(track, Place::Clip(clip))? {
            return s.normal_gain(track, clip, loudness, target, progress);
        }
        self.flat(track)?;
        let (t, _) = self.clip(track, clip)?;
        let heard = self.spelled(t);
        t.level_for(&heard.lane.clips[clip], loudness, target, progress)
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
        ensure!(from < to && to <= MAX_FRAMES, "Select a range");
        let part = |t: &Track| -> Vec<Clip> {
            let heard = self.spelled(t);
            let inside = heard.lane.clips.iter().filter_map(|c| c.slice(from, to));
            inside.collect()
        };
        // Notes first, as the audio beside them joins in behind the instrument.
        let halves: Vec<Track> = match t.takes_notes() {
            true => {
                let half = |kind| t.half(kind, self.pace());
                mixed::Kind::ALL.into_iter().map(half).collect::<Result<_>>()?
            }
            false => vec![t.clone()],
        };
        let mut heard = vec![];
        for h in &halves {
            let mut own = part(h);
            own.retain(|c| !c.is_blank());
            if !own.is_empty() {
                if h.takes_notes() {
                    self.flat(track)?;
                }
                heard.push((own, h.media.reader()?));
            }
        }
        ensure!(!heard.is_empty(), "No clips in this range");
        let plays = |c: &Clip, e: &Clip| e.start < c.offset + c.len && c.offset < e.end();
        let carries = |c: &Clip| c.carrying().iter().any(|e| !e.carry().is_empty() && plays(c, e));
        let mut inside = heard.iter().flat_map(|h| &h.0);
        ensure!(!inside.any(carries), "{}", carried::STUCK);
        // One clip goes one way through the channel.
        let mut past = heard.iter().flat_map(|h| &h.0).map(|c| c.past);
        let first = past.next().unwrap_or_default();
        ensure!(
            past.all(|p| p == first),
            "Some of these clips go through the devices of the track and others do not. Join each sort by itself, or bounce them in place"
        );
        let len = to - from;
        // The audio of the track, behind which it goes.
        let sound = halves.last().unwrap_or(t);
        let mut keep = if t.sounds().is_some() { sound.media.frames } else { 0 };
        if keep + len > MAX_MEDIA {
            // Give up what no clip plays any more.
            keep = sound.lane.all_clips().map(used).max().unwrap_or(0);
        }
        ensure!(keep + len <= MAX_MEDIA, media::LONG);
        let mut out = media::Build::new(&sound.media, keep);
        let slot = out.reserve(len)?;
        let mut block = vec![0f32; 1 << 15];
        let mut scratch = block.clone();
        progress.begin(len);
        for at in (0..len).step_by(block.len() / 2) {
            let n = (len - at).min(block.len() as u64 / 2);
            let block = &mut block[..n as usize * 2];
            block.fill(0.);
            let (a, b) = (from + at, from + at + n);
            for (own, media) in &mut heard {
                for c in own.iter() {
                    let (p, q) = (a.max(c.start), b.min(c.end()));
                    if p < q {
                        let part = &mut block[(p - a) as usize * 2..(q - a) as usize * 2];
                        c.mix(media, c.offset + p - c.start, part, &mut scratch)?;
                    }
                }
            }
            slot.write(at, block)?;
            progress.step(n)?;
        }
        let new = Clip {
            start: from,
            offset: keep,
            len,
            audio: t.takes_notes(),
            past: first,
            curves: automation::gathered(self, track, (from, to), keep),
            ..Clip::default()
        };
        let mut clips = vec![];
        for c in self.turned(&t.lane.clips).iter() {
            clips.extend(c.slice(0, from));
            clips.extend(c.slice(to, MAX_FRAMES));
        }
        let clip = clips.iter().filter(|c| c.start < from).count();
        clips.sort_by_key(|c| c.start);
        clips.insert(clip, new);
        Ok(Printed {
            track,
            base: t.lane.clips.clone(),
            from: t.clone(),
            media: Arc::new(out.finish()?),
            clips,
            clip,
        })
    }
    pub fn place(&mut self, printed: Printed) -> Result<()> {
        let t = self.tracks.get_mut(printed.track);
        let t = t
            .filter(|t| t.lane.clips == printed.base && t.same_audio(&printed.from))
            .context("The track changed meanwhile. Repeat the edit")?;
        t.lane.clips = printed.clips;
        if t.takes_notes() {
            t.tape = Some(printed.media);
            return t.tidy_phrases();
        }
        t.media = printed.media;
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
pub fn pattern(bpm: impl Into<Bpm>, notes: Vec<(u8, u8, u8)>) -> Result<Track> {
    synth(bpm, notes, Voice::Sine, 0)
}

impl Session {
    /// Only invoked by an explicit user action. Never construct a filter from
    /// session metadata during load, playback or export.
    #[allow(dead_code)] // Only Classic prints an effect on its own.
    pub fn print_effect(
        &mut self,
        track: usize,
        library: &str,
        label: &str,
        controls: &str,
    ) -> Result<()> {
        use std::process::Stdio;
        use std::time::{Duration, Instant};
        self.flat(track)?;
        let t = self.tracks.get_mut(track).context("Select a lane")?;
        ensure!(
            t.tape.is_none(),
            "This prints a whole track. Bounce the clips of notes on it first"
        );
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

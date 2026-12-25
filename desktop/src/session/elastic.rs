// SPDX-License-Identifier: GPL-3.0-or-later
//! Editable time warp and pitch. The anchor map always refers to the original
//! samples, so every edit renders from those and never from an earlier render.
//! The result is cached after the track's media, like other rendered edits.
#![allow(dead_code)]
use super::*;

pub const MAX_ANCHORS: usize = 64;
pub const MAX_CENTS: i32 = 2400;
/// Closest anchors an edit may create: 10 ms, in source and on the timeline.
pub const GAP: u64 = 480;
/// Beat positions are stored in millionths, which survive JSON exactly.
const BEAT: f64 = 1e6;
// Splitting beside an anchor would leave a sliver. Drop such anchors.
const SLIVER: f64 = 8.;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Warp {
    /// First media frame of the audio this map produces.
    cache: u64,
    /// (source media frame, frame after `cache`). Includes both edges.
    anchors: Vec<(u64, u64)>,
    #[serde(default)]
    cents: i32,
    /// (frame after `cache`, millionths of a beat) from the last tempo fit.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    beats: Vec<(u64, u64)>,
}

/// Positions are absolute timeline frames. Marker numbers skip the clip edges.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Edit {
    Add(u64),
    Move(usize, u64),
    Remove(usize),
    /// Hundredths of a semitone, independent of length.
    Pitch(i32),
    /// Scale the whole map to this many frames.
    Length(u64),
    /// Make the clip last this many beats, following the project tempo map.
    Fit(f64),
    /// Play the original samples again at their own speed.
    Reset,
}

/// Piecewise linear. The end segments continue past the ends.
fn at(points: &[(f64, f64)], x: f64) -> f64 {
    let i = points
        .partition_point(|p| p.0 <= x)
        .clamp(1, points.len() - 1);
    let (a, b) = (points[i - 1], points[i]);
    a.1 + (x - a.0) * (b.1 - a.1) / (b.0 - a.0)
}
fn flip(points: &[(f64, f64)]) -> Vec<(f64, f64)> {
    points.iter().map(|&(a, b)| (b, a)).collect()
}
fn rising(points: &[(u64, u64)]) -> bool {
    points
        .windows(2)
        .all(|w| w[0].0 < w[1].0 && w[0].1 < w[1].1)
}

impl Warp {
    /// Structure only. A clip split, trimmed, slipped or copied from a warped
    /// one keeps the whole map, and may even be dragged off its cached audio.
    /// It still plays exactly what its offset names, so it must still open.
    pub fn valid(&self, _clip: &Clip, media_frames: u64) -> bool {
        let n = self.anchors.len();
        (2..=MAX_ANCHORS).contains(&n)
            && rising(&self.anchors)
            && self.anchors[0].1 == 0
            && self.anchors[n - 1].0 <= media_frames
            && (self.anchors[n - 1].0 <= self.cache || self.untouched())
            && self
                .cache
                .checked_add(self.len())
                .is_some_and(|end| end <= media_frames)
            && (-MAX_CENTS..=MAX_CENTS).contains(&self.cents)
            && (self.beats.is_empty()
                || (2..=MAX_ANCHORS * 2).contains(&self.beats.len())
                    && rising(&self.beats)
                    && self.beats[0] == (0, 0)
                    && self.beats[self.beats.len() - 1].0 == self.len())
    }
    pub fn cents(&self) -> i32 {
        self.cents
    }
    /// Rendered length.
    pub fn len(&self) -> u64 {
        self.anchors[self.anchors.len() - 1].1
    }
    /// Original frames the clip draws on.
    pub fn source_len(&self) -> u64 {
        self.anchors[self.anchors.len() - 1].0 - self.anchors[0].0
    }
    /// Movable markers as (source media frame, frame after the clip start).
    pub fn markers(&self) -> &[(u64, u64)] {
        &self.anchors[1..self.anchors.len() - 1]
    }
    /// Length in beats set by the last tempo fit.
    pub fn beats(&self) -> Option<f64> {
        self.beats.last().map(|b| b.1 as f64 / BEAT)
    }
    /// The map changes nothing, so the clip plays its original samples.
    fn untouched(&self) -> bool {
        let first = self.anchors[0].0;
        self.cents == 0 && self.cache == first && self.anchors.iter().all(|&(s, t)| s - first == t)
    }
    fn map(&self) -> Vec<(f64, f64)> {
        self.anchors
            .iter()
            .map(|&(s, t)| (t as f64, s as f64))
            .collect()
    }

    /// The map for exactly the part this clip plays, whether or not it has
    /// been warped before.
    pub fn of(clip: &Clip) -> Result<Self> {
        ensure!(clip.len > 0, "Empty clip");
        let Some(w) = &clip.elastic else {
            return Ok(Self {
                cache: clip.offset,
                anchors: vec![(clip.offset, 0), (clip.offset + clip.len, clip.len)],
                cents: 0,
                beats: vec![],
            });
        };
        ensure!(
            w.untouched() || clip.elastic_bounds().is_some(),
            "Clip extends past its stretched audio. Trim it back or reset the stretch"
        );
        let from = clip.offset as f64 - w.cache as f64;
        let to = from + clip.len as f64;
        let map = w.map();
        let inside = |t: u64| t as f64 > from + SLIVER && (t as f64) < to - SLIVER;
        let first = at(&map, from).round() as u64;
        let last = (at(&map, to).round() as u64).max(first + 1);
        let mut anchors = vec![(first, 0)];
        anchors.extend(
            w.anchors
                .iter()
                .filter(|a| inside(a.1) && a.0 > first && a.0 < last)
                .map(|a| (a.0, (a.1 as f64 - from) as u64)),
        );
        anchors.push((last, clip.len));
        let mut beats = vec![];
        if !w.beats.is_empty() {
            let pulse: Vec<_> = w.beats.iter().map(|b| (b.0 as f64, b.1 as f64)).collect();
            let base = at(&pulse, from);
            beats.push((0, 0));
            beats.extend(
                w.beats
                    .iter()
                    .filter(|b| inside(b.0))
                    .map(|b| ((b.0 as f64 - from) as u64, (b.1 as f64 - base) as u64)),
            );
            beats.push((clip.len, (at(&pulse, to) - base).round() as u64));
            if !rising(&beats) {
                beats.clear();
            }
        }
        Ok(Self {
            cache: clip.offset,
            anchors,
            cents: w.cents,
            beats,
        })
    }

    fn scale(&mut self, frames: u64) {
        let ratio = frames as f64 / self.len() as f64;
        for t in self
            .anchors
            .iter_mut()
            .map(|a| &mut a.1)
            .chain(self.beats.iter_mut().map(|b| &mut b.0))
        {
            *t = (*t as f64 * ratio).round() as u64;
        }
    }

    /// Place the content's beats on the project's. Tempo changes under the clip
    /// become anchors. Earlier corrections keep their musical position.
    fn fit(&mut self, start: u64, beats: f64, session: &Session) -> Result<()> {
        ensure!(
            beats.is_finite() && (0.01..=100_000.).contains(&beats),
            "Choose a length in beats"
        );
        let old = self.len() as f64;
        let sections = session.sections();
        let rate = |s: &Section| s.bpm as f64 / (60. * RATE as f64);
        let here = session.section(start);
        let zero = here.beats + (start - here.frame) as f64 * rate(&here);
        let frame = |beat: f64| {
            let i = sections.partition_point(|s| s.beats <= zero + beat).max(1);
            let s = &sections[i - 1];
            s.frame as f64 + (zero + beat - s.beats) / rate(s) - start as f64
        };
        // Position in the present map to beats, evenly spread before any fit.
        let total = self.beats.last().map_or(1., |b| b.1 as f64);
        let pulse: Vec<(f64, f64)> = if self.beats.is_empty() {
            vec![(0., 0.), (old, beats)]
        } else {
            self.beats
                .iter()
                .map(|b| (b.0 as f64, b.1 as f64 * beats / total))
                .collect()
        };
        let (map, back) = (self.map(), flip(&pulse));
        let bends: Vec<f64> = sections[1..]
            .iter()
            .map(|s| s.beats - zero)
            .filter(|b| *b > 0. && *b < beats)
            .collect();
        let mut points: Vec<(f64, f64)> = self
            .anchors
            .iter()
            .map(|a| (a.0 as f64, at(&pulse, a.1 as f64)))
            .collect();
        for beat in bends
            .iter()
            .copied()
            .chain(pulse[1..pulse.len() - 1].iter().map(|p| p.1))
        {
            let source = at(&map, at(&back, beat));
            if points.iter().all(|p| {
                (p.0 - source).abs() >= GAP as f64 && (frame(p.1) - frame(beat)).abs() >= GAP as f64
            }) {
                points.push((source, beat));
            }
        }
        points.sort_by(|a, b| a.0.total_cmp(&b.0));
        self.anchors = points
            .iter()
            .map(|&(s, b)| (s.round() as u64, frame(b).round().max(0.) as u64))
            .collect();
        self.beats = std::iter::once((0., 0.))
            .chain(bends.iter().map(|&b| (frame(b), b)))
            .chain(std::iter::once((self.len() as f64, beats)))
            .map(|(t, b)| (t.round() as u64, (b * BEAT).round() as u64))
            .collect();
        let end = self.len();
        self.beats.dedup_by_key(|b| b.0);
        if self.beats.len() > MAX_ANCHORS || !rising(&self.beats) {
            self.beats = vec![(0, 0), (end, (beats * BEAT).round() as u64)];
        }
        Ok(())
    }

    fn apply(&mut self, edit: Edit, start: u64, session: &Session) -> Result<()> {
        // Markers are 0-based between the edges.
        let marker = |i: usize, n: usize| -> Result<usize> {
            ensure!(i < n - 2, "Select a warp marker");
            Ok(i + 1)
        };
        let clear = |a: (u64, u64), b: (u64, u64)| a.0 + GAP <= b.0 && a.1 + GAP <= b.1;
        let n = self.anchors.len();
        match edit {
            Edit::Add(frame) => {
                ensure!(n < MAX_ANCHORS, "Warp marker limit reached");
                let t = frame
                    .checked_sub(start)
                    .filter(|t| (1..self.len()).contains(t))
                    .context("Move the cursor inside the clip")?;
                let new = (at(&self.map(), t as f64).round() as u64, t);
                let i = self.anchors.partition_point(|a| a.1 < t);
                ensure!(
                    clear(self.anchors[i - 1], new) && clear(new, self.anchors[i]),
                    "Keep markers 10 ms from each other and the clip edges"
                );
                self.anchors.insert(i, new);
            }
            Edit::Move(i, frame) => {
                let i = marker(i, n)?;
                let new = (
                    self.anchors[i].0,
                    frame
                        .checked_sub(start)
                        .context("Keep the marker inside the clip")?,
                );
                ensure!(
                    self.anchors[i - 1].1 + GAP <= new.1 && new.1 + GAP <= self.anchors[i + 1].1,
                    "Keep the marker between its neighbours"
                );
                self.anchors[i] = new;
            }
            Edit::Remove(i) => {
                self.anchors.remove(marker(i, n)?);
            }
            Edit::Pitch(cents) => {
                ensure!(
                    (-MAX_CENTS..=MAX_CENTS).contains(&cents),
                    "Pitch range is two octaves"
                );
                self.cents = cents;
            }
            Edit::Length(frames) => {
                ensure!((GAP..=MAX_MEDIA).contains(&frames), "Invalid clip length");
                self.scale(frames);
            }
            Edit::Fit(beats) => self.fit(start, beats, session)?,
            Edit::Reset => {
                let (first, last) = (self.anchors[0].0, self.anchors[n - 1].0);
                self.anchors = vec![(first, 0), (last, last - first)];
                self.cents = 0;
                self.beats.clear();
            }
        }
        Ok(())
    }

    fn renderable(&self) -> Result<()> {
        ensure!(
            self.anchors.len() <= MAX_ANCHORS && rising(&self.anchors),
            "Warp markers are too close"
        );
        // Small allowance for rounding where a clip was split.
        ensure!(
            self.anchors.windows(2).all(|w| {
                let (s, t) = (w[1].0 - w[0].0, w[1].1 - w[0].1);
                s <= t * 4 + 64 && t <= s * 4 + 64
            }),
            "Stretch between a quarter and four times the original speed"
        );
        Ok(())
    }
}

impl Clip {
    /// Media range that holds this clip's stretched audio. Limit trims and slips
    /// to it. None when the clip plays original samples, or has left the range.
    pub fn elastic_bounds(&self) -> Option<(u64, u64)> {
        let w = self.elastic.as_ref().filter(|w| !w.untouched())?;
        let range = (w.cache, w.cache + w.len());
        (self.offset >= range.0 && self.offset + self.len <= range.1).then_some(range)
    }
}

/// Last media frame a clip relies on.
fn used(c: &Clip) -> u64 {
    [c.fade_in, c.fade_out]
        .into_iter()
        .flatten()
        .map(|f| f.1)
        .chain(c.elastic.iter().map(|w| w.cache + w.len()))
        .fold(c.offset + c.len, u64::max)
}

impl Session {
    /// Called on the editor's draft so a failed fit cancels the tempo edit.
    pub fn refit_audio(&mut self) -> Result<()> {
        for i in 0..self.tracks.len() {
            for j in 0..self.tracks[i].lane.clips.len() {
                let clip = &self.tracks[i].lane.clips[j];
                if clip.elastic.as_ref().and_then(Warp::beats).is_none() {
                    continue;
                }
                if let Some(beats) = Warp::of(clip)?.beats() {
                    self.elastic(i, j, Edit::Fit(beats))?;
                }
            }
        }
        Ok(())
    }

    /// Edit a clip's warp and render it once from the original samples. The
    /// clip keeps its start. Any error leaves the session as it was.
    pub fn elastic(&mut self, track: usize, clip: usize, edit: Edit) -> Result<()> {
        let t = self.tracks.get(track).context("Select a track")?;
        ensure!(
            edit == Edit::Reset
                || (t.lane.plugin.as_ref().is_none_or(|p| !p.instrument())
                    && !(t.lane.modular.active() && t.sequence().is_ok())),
            "Bounce the instrument to audio before warping"
        );
        if edit != Edit::Reset {
            self.written(track)?;
        }
        let c = t.lane.clips.get(clip).context("Select a clip")?;
        let old = Warp::of(c).or_else(|e| match (&c.elastic, edit) {
            // Recover a clip dragged off its cache: keep the whole region.
            (Some(w), Edit::Reset) => Ok(w.clone()),
            _ => Err(e),
        })?;
        let mut new = old.clone();
        new.apply(edit, c.start, self)?;
        new.renderable()?;
        let len = new.len();
        ensure!(
            edit == Edit::Reset || c.len >= GAP && len >= GAP,
            "Clip is too short to stretch"
        );
        ensure!(c.start + len <= MAX_FRAMES, "Clip exceeds timeline limit");

        // Replace this clip's previous render unless another placement, slot or
        // later render still sits in or after it. Originals always precede it.
        let siblings = || {
            t.lane
                .clips
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != clip)
                .map(|(_, c)| c)
                .chain(t.lane.slots.iter().flatten().flatten())
        };
        let keep = c
            .elastic
            .as_ref()
            .filter(|w| !w.untouched())
            .map(|w| w.cache)
            .filter(|&cache| siblings().all(|c| used(c) <= cache))
            .unwrap_or(t.media.frames);

        new.cache = new.anchors[0].0;
        let render = !new.untouched();
        if render {
            new.cache = keep;
        }
        // Fades follow the content they were drawn on.
        let (before, after) = (old.map(), flip(&new.map()));
        let end = new.cache + len;
        let moved = |p: u64| {
            let source = at(&before, p as f64 - old.cache as f64);
            (new.cache as f64 + at(&after, source)).round().max(0.) as u64
        };
        let fade = |f: Option<(u64, u64)>, rising: bool| {
            let (a, b) = f?;
            if b <= c.offset {
                // Already complete: no effect, or fully faded out.
                return (!rising && new.cache > 0).then(|| (new.cache - 1, new.cache));
            }
            if a >= c.offset + c.len {
                return rising.then_some((end, end + 1));
            }
            let a = moved(a);
            Some((a, moved(b).max(a + 1)))
        };
        let (mut fade_in, mut fade_out) = (fade(c.fade_in, true), fade(c.fade_out, false));
        // A fade may run past the clip. Its end must still name a media frame.
        let mut pad = 0;
        for f in [&mut fade_in, &mut fade_out].into_iter().flatten() {
            if render {
                pad = pad.max(f.1.saturating_sub(end));
            } else {
                f.1 = f.1.min(keep);
                f.0 = f.0.min(f.1 - 1);
            }
        }
        ensure!(
            !render || end + pad <= MAX_MEDIA,
            "Track audio exceeds three hours"
        );

        let media = if render || keep < t.media.frames {
            let made = create(String::new(), |out| {
                let mut original = WavReader::open(&t.media.path)?;
                for x in original.samples::<f32>().take(keep as usize * 2) {
                    out.write_sample(x?)?;
                }
                if render {
                    stretch(&t.media.path, &new.anchors, new.cents, |l, r| {
                        out.write_sample(l)?;
                        out.write_sample(r)?;
                        Ok(())
                    })?;
                    for _ in 0..pad * 2 {
                        out.write_sample(0f32)?;
                    }
                }
                Ok(())
            })?;
            Some(made.media)
        } else {
            None
        };
        let plain = !render && new.markers().is_empty() && new.beats.is_empty();
        let next = Clip {
            start: c.start,
            offset: new.cache,
            len,
            fade_in,
            fade_out,
            silent: c.silent,
            straight: c.straight,
            elastic: (!plain).then_some(new),
            launch: c.launch.clone(),
            blend: vec![],
            turn: None,
        };
        let t = &mut self.tracks[track];
        if let Some(media) = media {
            t.media = media;
        }
        // The map names exact samples, so notes must not be rendered again.
        t.lane.has_appended_audio |= !plain;
        t.lane.clips[clip] = next;
        Ok(())
    }
}

// Waveform-similarity overlap-add. Windows are HOP apart in an intermediate
// signal that is `pitch` times too long, which is then resampled to length.
const HOP: i64 = 1024;
const SEARCH: i64 = 512;
const ZEROS: f64 = 16.;
const PHASES: usize = 512;

/// A forward-moving window on one region of a WAV. Silence outside the region.
struct Source {
    wav: WavReader<BufReader<File>>,
    region: (i64, i64),
    base: i64,
    data: Vec<f32>,
    next: i64,
}
impl Source {
    fn load(&mut self, from: i64, to: i64) -> Result<()> {
        let end = self.base + self.data.len() as i64 / 2;
        if from < self.base || from > end {
            self.data.clear();
            self.base = from;
        } else if from - self.base > 1 << 16 {
            self.data.drain(..(from - self.base) as usize * 2);
            self.base = from;
        }
        let mut pos = self.base + self.data.len() as i64 / 2;
        while pos < to {
            let (lo, hi) = self.region;
            if pos < lo || pos >= hi {
                let until = if pos < lo { to.min(lo) } else { to };
                self.data
                    .resize(self.data.len() + (until - pos) as usize * 2, 0.);
                pos = until;
                continue;
            }
            if self.next != pos {
                self.wav.seek(pos as u32)?;
            }
            let until = to.min(hi);
            let had = self.data.len();
            for x in self.wav.samples::<f32>().take((until - pos) as usize * 2) {
                self.data.push(x?);
            }
            ensure!(
                self.data.len() - had == (until - pos) as usize * 2,
                "Missing source audio"
            );
            pos = until;
            self.next = until;
        }
        Ok(())
    }
    /// Loaded frames `from..from + n`.
    fn get(&self, from: i64, n: i64) -> &[f32] {
        let i = (from - self.base) as usize * 2;
        &self.data[i..i + n as usize * 2]
    }
}

/// Correlation against the energy of `b`. Independent lanes let it vectorize.
fn similarity(a: &[f32], b: &[f32]) -> f32 {
    let (mut dot, mut energy) = ([0f32; 8], [0f32; 8]);
    for (x, y) in a.chunks_exact(8).zip(b.chunks_exact(8)) {
        for k in 0..8 {
            dot[k] += x[k] * y[k];
            energy[k] += y[k] * y[k];
        }
    }
    dot.iter().sum::<f32>() / (energy.iter().sum::<f32>() + 1e-9).sqrt()
}
/// Every fourth frame.
fn thin(x: &[f32]) -> Vec<f32> {
    x.chunks_exact(2).step_by(4).flatten().copied().collect()
}

struct Stretcher {
    source: Source,
    /// (intermediate frame, source frame)
    map: Vec<(f64, f64)>,
    pins: Vec<(i64, i64)>,
    /// Centre of the current window: intermediate and source.
    centre: i64,
    from: i64,
    fade: Vec<f32>,
}
impl Stretcher {
    fn new(path: &Path, anchors: &[(u64, u64)], pitch: f64) -> Result<Self> {
        let map: Vec<_> = anchors
            .iter()
            .map(|a| (a.1 as f64 * pitch, a.0 as f64))
            .collect();
        let first = anchors[0].0 as i64;
        Ok(Self {
            source: Source {
                wav: WavReader::open(path)?,
                region: (first, anchors[anchors.len() - 1].0 as i64),
                base: first,
                data: vec![],
                next: 0,
            },
            pins: map
                .iter()
                .map(|p| (p.0.round() as i64, p.1 as i64))
                .collect(),
            map,
            centre: 0,
            from: first,
            fade: (0..HOP)
                .map(|i| 0.5 - 0.5 * (std::f32::consts::PI * i as f32 / HOP as f32).cos())
                .collect(),
        })
    }
    /// Choose the source position of the window centred at `centre`.
    fn pick(&mut self, centre: i64) -> Result<i64> {
        // Both windows over an anchor use its exact position, so a transient
        // under the anchor lands on its frame without a ghost.
        let i = self.pins.partition_point(|p| p.0 < centre);
        if let Some(p) = self.pins[i.saturating_sub(1)..(i + 1).min(self.pins.len())]
            .iter()
            .min_by_key(|p| (p.0 - centre).abs())
            .filter(|p| (p.0 - centre).abs() < HOP)
        {
            return Ok(p.1 + centre - p.0);
        }
        let (lo, hi) = self.source.region;
        let (lo, hi) = (lo + HOP, hi - HOP);
        let natural = self.from + HOP;
        let mut ideal = at(&self.map, centre as f64).round() as i64;
        if lo > hi {
            return Ok(ideal);
        }
        ideal = ideal.clamp(lo, hi);
        if (natural - ideal).abs() <= 1 {
            return Ok(natural);
        }
        let (a, b) = ((ideal - SEARCH).max(lo), (ideal + SEARCH).min(hi));
        self.source
            .load(natural.min(a) - HOP, natural.max(b) + HOP)?;
        let target = self.source.get(natural - HOP, HOP);
        // Coarse pass on every fourth position and frame, then a full one near it.
        let first = ideal - (ideal - a) / 4 * 4;
        let (coarse, wide) = (
            thin(target),
            thin(self.source.get(first - HOP, b - first + HOP)),
        );
        let rough = |at: i64| {
            let i = (at - first) as usize / 4 * 2;
            similarity(&coarse, &wide[i..i + coarse.len()])
        };
        let score = |at: i64| similarity(target, self.source.get(at - HOP, HOP));
        let mut best = (rough(ideal), ideal);
        for at in (first..=b).step_by(4) {
            let s = rough(at);
            if s > best.0 {
                best = (s, at);
            }
        }
        let near = best.1;
        best.0 = score(near);
        for at in (near - 3).max(a)..=(near + 3).min(b) {
            let s = score(at);
            if s > best.0 {
                best = (s, at);
            }
        }
        Ok(best.1)
    }
    /// Append the HOP frames between this window's centre and the next.
    fn advance(&mut self, out: &mut Vec<f32>) -> Result<()> {
        let centre = self.centre + HOP;
        let to = self.pick(centre)?;
        self.source
            .load(self.from.min(to - HOP), (self.from + HOP).max(to))?;
        let a = self.source.get(self.from, HOP);
        let b = self.source.get(to - HOP, HOP);
        if self.from == to - HOP {
            out.extend_from_slice(a);
        } else {
            for (i, (x, y)) in a.chunks_exact(2).zip(b.chunks_exact(2)).enumerate() {
                let w = self.fade[i];
                out.push(x[0] + (y[0] - x[0]) * w);
                out.push(x[1] + (y[1] - x[1]) * w);
            }
        }
        self.centre = centre;
        self.from = to;
        Ok(())
    }
}

/// Emit exactly the mapped length.
fn stretch(
    path: &Path,
    anchors: &[(u64, u64)],
    cents: i32,
    mut emit: impl FnMut(f32, f32) -> Result<()>,
) -> Result<()> {
    let pitch = 2f64.powf(cents as f64 / 1200.);
    let mut s = Stretcher::new(path, anchors, pitch)?;
    let frames = anchors[anchors.len() - 1].1;
    let mut mid: Vec<f32> = vec![];
    if cents == 0 {
        let mut left = frames as usize;
        while left > 0 {
            mid.clear();
            s.advance(&mut mid)?;
            for f in mid.chunks_exact(2).take(left) {
                emit(f[0], f[1])?;
            }
            left -= left.min(HOP as usize);
        }
        return Ok(());
    }
    // Blackman-windowed sinc. Raising pitch also lowers the cutoff.
    let cutoff = (1. / pitch).min(1.);
    let half = (ZEROS / cutoff).ceil() as i64;
    let taps = half as usize * 2;
    // One row of tap weights per fraction of a frame, plus one to blend into.
    let mut table = Vec::with_capacity((PHASES + 1) * taps);
    for phase in 0..=PHASES {
        for k in 0..taps as i64 {
            let x = ((k - half + 1) as f64 - phase as f64 / PHASES as f64).abs() * cutoff;
            let (p, w) = (std::f64::consts::PI * x, std::f64::consts::PI * x / ZEROS);
            let sinc = if x < 1e-9 { 1. } else { p.sin() / p };
            let window = 0.42 + 0.5 * w.cos() + 0.08 * (2. * w).cos();
            table.push(if x < ZEROS {
                (cutoff * sinc * window) as f32
            } else {
                0.
            });
        }
    }
    // Silence before the first frame, so every output has a full set of taps.
    mid.resize(half as usize * 2, 0.);
    let mut base = -half;
    for n in 0..frames {
        let x = n as f64 * pitch;
        let i = x as i64;
        while base + mid.len() as i64 / 2 <= i + half {
            s.advance(&mut mid)?;
        }
        let from = i - half + 1;
        if from - base > 1 << 14 {
            mid.drain(..(from - base) as usize * 2);
            base = from;
        }
        let phase = (x - i as f64) * PHASES as f64;
        let row = phase as usize * taps;
        let blend = (phase - phase.floor()) as f32;
        let (a, b) = (&table[row..row + taps], &table[row + taps..row + taps * 2]);
        let start = (from - base) as usize * 2;
        // The tap count is even, so pairs of stereo frames cover it.
        let mut sum = [0f32; 4];
        for ((f, a), b) in mid[start..start + taps * 2]
            .chunks_exact(4)
            .zip(a.chunks_exact(2))
            .zip(b.chunks_exact(2))
        {
            let w = [a[0] + (b[0] - a[0]) * blend, a[1] + (b[1] - a[1]) * blend];
            sum[0] += f[0] * w[0];
            sum[1] += f[1] * w[0];
            sum[2] += f[2] * w[1];
            sum[3] += f[3] * w[1];
        }
        let (l, r) = (sum[0] + sum[2], sum[1] + sum[3]);
        emit(l, r)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(frames: u64, wave: impl Fn(u64) -> f32) -> Result<Session> {
        let mut s = Session::default();
        s.tracks.push(create("Signal".into(), |w| {
            for i in 0..frames {
                w.write_sample(wave(i))?;
                w.write_sample(-wave(i))?;
            }
            Ok(())
        })?);
        Ok(s)
    }
    fn tone(hz: f64) -> impl Fn(u64) -> f32 {
        move |i| ((i as f64 * hz * std::f64::consts::TAU / RATE as f64).sin() * 0.5) as f32
    }
    fn clicks(at: &'static [u64]) -> impl Fn(u64) -> f32 {
        move |i| if at.contains(&i) { 1. } else { 0. }
    }
    fn media(t: &Track) -> Result<Vec<f32>> {
        Ok(WavReader::open(&t.media.path)?
            .samples::<f32>()
            .collect::<std::result::Result<_, _>>()?)
    }
    /// Left channel of one clip as played, without its fades.
    fn heard(s: &Session, clip: usize) -> Result<Vec<f32>> {
        let c = &s.tracks[0].lane.clips[clip];
        let x = media(&s.tracks[0])?;
        Ok(x[c.offset as usize * 2..(c.offset + c.len) as usize * 2]
            .chunks_exact(2)
            .inspect(|f| assert_eq!(f[0], -f[1]))
            .map(|f| f[0])
            .collect())
    }
    fn hz(x: &[f32]) -> f64 {
        let ups: Vec<_> = (1..x.len())
            .filter(|&i| x[i - 1] < 0. && x[i] >= 0.)
            .collect();
        (ups.len() - 1) as f64 * RATE as f64 / (ups[ups.len() - 1] - ups[0]) as f64
    }
    fn level(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }
    fn reopen(s: &Session) -> Result<Session> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("warp.tcs");
        s.save(&path, false)?;
        let opened = Session::open(&path)?;
        assert_eq!(opened.tracks[0].lane, s.tracks[0].lane);
        assert_eq!(media(&opened.tracks[0])?, media(&s.tracks[0])?);
        Ok(opened)
    }

    #[test]
    fn length_and_pitch_are_independent() -> Result<()> {
        for (len, cents) in [
            (192000, 0),
            (48000, 0),
            (96000, 1200),
            (96000, -700),
            (130000, 350),
        ] {
            let mut s = session(96000, tone(440.))?;
            s.elastic(0, 0, Edit::Length(len))?;
            s.elastic(0, 0, Edit::Pitch(cents))?;
            let x = heard(&s, 0)?;
            assert_eq!(x.len() as u64, len);
            let body = &x[4000..x.len() - 4000];
            let want = 440. * 2f64.powf(cents as f64 / 1200.);
            assert!(
                (hz(body) / want - 1.).abs() < 0.004,
                "{len} {cents}: {}",
                hz(body)
            );
            // No dropouts or doubling at any window join.
            for part in body.chunks_exact(2400) {
                assert!(
                    (level(part) - 0.3535).abs() < 0.03,
                    "{len} {cents}: {}",
                    level(part)
                );
            }
        }
        Ok(())
    }

    #[test]
    fn several_anchors_place_transients_exactly() -> Result<()> {
        let mut s = session(192000, clicks(&[30000, 70000, 121000]))?;
        let source = media(&s.tracks[0])?;
        s.tracks[0].lane.clips[0].start = 1000;
        for p in [30000, 70000, 121000] {
            s.elastic(0, 0, Edit::Add(1000 + p))?;
        }
        // Markers alone need no render.
        assert_eq!(s.tracks[0].media.frames, 192000);
        reopen(&s)?;
        for (i, p) in [(0, 24000), (1, 72000), (2, 120001)] {
            s.elastic(0, 0, Edit::Move(i, 1000 + p))?;
        }
        let peaks = |x: &[f32]| -> Vec<usize> { (0..x.len()).filter(|&i| x[i] > 0.9).collect() };
        assert_eq!(peaks(&heard(&s, 0)?), [24000, 72000, 120001]);
        // Original intact, one cached render, same outer bounds.
        assert_eq!(media(&s.tracks[0])?[..source.len()], source);
        assert_eq!(s.tracks[0].media.frames, 192000 * 2);
        let c = s.tracks[0].lane.clips[0].clone();
        assert_eq!((c.start, c.len), (1000, 192000));
        // Editing after reopening continues from the original samples.
        let mut s = reopen(&s)?;
        s.elastic(0, 0, Edit::Pitch(1200))?;
        s.elastic(0, 0, Edit::Pitch(0))?;
        assert_eq!(peaks(&heard(&s, 0)?), [24000, 72000, 120001]);
        s.elastic(0, 0, Edit::Remove(1))?;
        let w = Warp::of(&s.tracks[0].lane.clips[0])?;
        assert_eq!(w.markers(), [(30000, 24000), (121000, 120001)]);
        s.elastic(0, 0, Edit::Reset)?;
        let c = &s.tracks[0].lane.clips[0];
        assert_eq!(
            (c.start, c.offset, c.len, &c.elastic),
            (1000, 0, 192000, &None)
        );
        assert_eq!(media(&s.tracks[0])?, source);
        Ok(())
    }

    #[test]
    fn unwarped_spans_stay_bit_exact() -> Result<()> {
        let mut s = session(192000, tone(331.))?;
        let before = heard(&s, 0)?;
        for p in [48000, 96000, 144000] {
            s.elastic(0, 0, Edit::Add(p))?;
        }
        s.elastic(0, 0, Edit::Move(1, 100000))?;
        let after = heard(&s, 0)?;
        assert_eq!(after[..48000], before[..48000]);
        assert_eq!(after[144000 + 1024..], before[144000 + 1024..]);
        assert_ne!(after[48000..144000], before[48000..144000]);
        s.elastic(0, 0, Edit::Move(1, 96000))?;
        assert_eq!(s.tracks[0].media.frames, 192000);
        assert_eq!(heard(&s, 0)?, before);
        Ok(())
    }

    #[test]
    fn split_and_trimmed_parts_keep_editing() -> Result<()> {
        let mut s = session(96000, clicks(&[20000, 60000]))?;
        s.elastic(0, 0, Edit::Length(192000))?;
        s.elastic(0, 0, Edit::Add(120000))?;
        assert!(s.tracks[0].split(0, 100000));
        s.tracks[0].lane.clips[1].len -= 12000;
        let s2 = reopen(&s)?;
        let left = heard(&s2, 0)?;
        let mut s = s2;
        s.elastic(0, 1, Edit::Pitch(500))?;
        // The sibling still plays from the shared render.
        assert_eq!(heard(&s, 0)?, left);
        let (a, b) = (&s.tracks[0].lane.clips[0], &s.tracks[0].lane.clips[1]);
        assert_eq!((a.end(), b.start, b.len), (100000, 100000, 80000));
        let w = Warp::of(b)?;
        assert_eq!(
            (w.source_len(), w.markers()),
            (40000, &[(60000, 20000)][..])
        );
        // Repeated edits replace their own render.
        let frames = s.tracks[0].media.frames;
        s.elastic(0, 1, Edit::Pitch(300))?;
        assert_eq!(s.tracks[0].media.frames, frames);
        // Dragging off the render still opens; edits explain, reset recovers.
        s.tracks[0].lane.clips[1].offset -= 100;
        assert!(s.tracks[0].lane.clips[1].elastic_bounds().is_none());
        let mut s = reopen(&s)?;
        assert!(s.elastic(0, 1, Edit::Pitch(0)).is_err());
        s.elastic(0, 1, Edit::Reset)?;
        let c = &s.tracks[0].lane.clips[1];
        assert_eq!((c.start, c.offset, c.len), (100000, 50000, 40000));
        Ok(())
    }

    #[test]
    fn fades_follow_content_and_stay_valid() -> Result<()> {
        let mut s = session(96000, tone(200.))?;
        s.edit(0, 0, "Fade in", 4800)?;
        s.edit(0, 0, "Fade out", 48000)?;
        // Cut inside the fade so its end lies past the left part.
        assert!(s.tracks[0].split(0, 72000));
        s.tracks[0].lane.clips.truncate(1);
        let gain = |s: &Session, f: u64| {
            let c = &s.tracks[0].lane.clips[0];
            c.gain(c.offset + f)
        };
        assert!((gain(&s, 60000) - 0.75).abs() < 0.001);
        s.elastic(0, 0, Edit::Length(144000))?;
        assert!((gain(&s, 4800) - 0.5).abs() < 0.001);
        assert!((gain(&s, 120000) - 0.75).abs() < 0.001);
        let mut s = reopen(&s)?;
        s.elastic(0, 0, Edit::Reset)?;
        assert_eq!(s.tracks[0].lane.clips[0].fade_out, Some((48000, 96000)));
        reopen(&s)?;
        Ok(())
    }

    #[test]
    fn fits_the_tempo_map_and_refits_from_the_source() -> Result<()> {
        // Eight beats recorded at 100 BPM: one every 28800 frames.
        let beats: &'static [u64] = &[28800, 57600, 86400, 115200, 144000, 172800, 201600];
        let mut s = session(230400, clicks(beats))?;
        s.elastic(0, 0, Edit::Fit(8.))?;
        assert_eq!(s.tracks[0].lane.clips[0].len, 192000);
        // Halfway through, the project slows to 80 BPM.
        s.timing(Marker {
            frame: 96000,
            bpm: 80,
            meter: 4,
        })?;
        for _ in 0..2 {
            s.refit_audio()?;
            let c = &s.tracks[0].lane.clips[0];
            assert_eq!(c.len, 96000 + 4 * 36000);
            let w = Warp::of(c)?;
            assert_eq!(w.markers(), [(115200, 96000)]);
            assert_eq!(w.beats(), Some(8.));
            assert!(heard(&s, 0)?[96000] > 0.9);
        }
        let mut s = reopen(&s)?;
        s.markers.clear();
        s.elastic(0, 0, Edit::Fit(8.))?;
        let w = Warp::of(&s.tracks[0].lane.clips[0])?;
        assert_eq!((w.len(), w.markers()), (192000, &[(115200, 96000)][..]));
        // A split part knows its own share of the beats.
        assert!(s.tracks[0].split(0, 48000));
        assert_eq!(Warp::of(&s.tracks[0].lane.clips[1])?.beats(), Some(6.));
        Ok(())
    }

    #[test]
    fn bad_edits_and_files_change_nothing() -> Result<()> {
        let mut s = session(96000, tone(90.))?;
        s.elastic(0, 0, Edit::Add(40000))?;
        let (lane, path) = (s.tracks[0].lane.clone(), s.tracks[0].media.path.clone());
        for edit in [
            Edit::Add(0),
            Edit::Add(40100),
            Edit::Add(96000),
            Edit::Move(0, 100),
            Edit::Move(0, 96000),
            Edit::Move(1, 50000),
            Edit::Move(usize::MAX, 50000),
            Edit::Remove(1),
            Edit::Pitch(2401),
            Edit::Length(0),
            Edit::Length(20000),
            Edit::Length(MAX_MEDIA),
            Edit::Fit(f64::NAN),
            Edit::Fit(0.),
            Edit::Fit(1000.),
        ] {
            assert!(s.elastic(0, 0, edit).is_err(), "{edit:?}");
            assert_eq!(s.tracks[0].lane, lane);
            assert_eq!(s.tracks[0].media.path, path);
        }
        assert!(s.elastic(1, 0, Edit::Reset).is_err());
        assert!(s.elastic(0, 1, Edit::Reset).is_err());
        s.elastic(0, 0, Edit::Fit(3.))?;
        let clip = s.tracks[0].lane.clips[0].clone();
        let good = clip.elastic.clone().unwrap();
        let frames = s.tracks[0].media.frames;
        assert!(good.valid(&clip, frames));
        let damage: [fn(&mut Warp); 9] = [
            |w| w.cache = u64::MAX,
            |w| w.cache -= 1,
            |w| w.anchors.clear(),
            |w| w.anchors[0].1 = 1,
            |w| w.anchors[1].0 = w.anchors[0].0,
            |w| w.anchors[2].0 = u64::MAX,
            |w| w.cents = i32::MIN,
            |w| w.beats[1].0 += 1,
            |w| w.beats.truncate(1),
        ];
        for (i, damage) in damage.into_iter().enumerate() {
            let mut bad = good.clone();
            damage(&mut bad);
            assert!(!bad.valid(&clip, frames), "case {i}");
        }
        Ok(())
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! Editable time warp and pitch. The anchor map always refers to the original
//! samples, so every edit renders from those and never from an earlier render.
//! The result is cached after the track's media, like other rendered edits.
//! Only parts an edit changed are rendered. See `stretch` for how they sound.
use super::{
    mixed::Kind,
    onsets::{analyze, Analysis, Tempo},
    stretch::{
        self, Curved, Curves,
        at,
        live::{write_later, Fresh},
        tracker::listen,
        Feed, Knob, Mode, Part, Progress, Recipe, Renderer, Score, Style, Tail,
    },
    *,
};
use crate::audio::automation::{self, Point};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

/// Enough for a marker on every beat of a twelve-hour recording.
pub const MAX_ANCHORS: usize = 1 << 17;
pub const MAX_CENTS: i32 = 2400;
pub const MAX_BENDS: usize = 4096;
/// Furthest that resonances move.
pub const MAX_FORMANT: i32 = 1200;
/// Closest anchors an edit may create: 10 ms, in source and on the timeline.
pub const GAP: u64 = 480;
/// Beat positions are stored in millionths, which survive JSON exactly.
const BEAT: f64 = 1e6;
// Splitting beside an anchor would leave a sliver. Drop such anchors.
const SLIVER: f64 = 8.;
/// Changes whenever the same map would sound different, so audio from another
/// version is never mixed with new parts.
const ENGINE: u8 = 1;

fn none<T: Default + PartialEq>(x: &T) -> bool {
    *x == T::default()
}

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
    #[serde(default, skip_serializing_if = "none")]
    style: Style,
    /// Set on a reversed clip. Source frames in this map then count backwards:
    /// frame `v` stands for media frame `mirror - 1 - v`.
    #[serde(default, skip_serializing_if = "none")]
    mirror: Option<u64>,
    /// Pitch envelope: (source frame, cents) on top of `cents`.
    #[serde(default, skip_serializing_if = "none")]
    bend: Vec<(u64, i32)>,
    /// How far resonances are moved, in cents.
    #[serde(default, skip_serializing_if = "none")]
    formant: i32,
    /// Curves of pitch and of resonances over source frames, on top of those.
    /// Half way up is no change. See `stretch::GLIDE` and `stretch::THROAT`.
    #[serde(default, skip_serializing_if = "none")]
    glide: Vec<Point>,
    #[serde(default, skip_serializing_if = "none")]
    throat: Vec<Point>,
    /// Curves of settings of the mode over source frames, in place of those.
    #[serde(default, skip_serializing_if = "none")]
    curves: Curves,
    /// Version that rendered exactly this map into `cache`, or zero.
    #[serde(default, skip_serializing_if = "none")]
    engine: u8,
}

/// Positions are absolute timeline frames. Marker numbers skip the clip edges.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    Add(u64),
    /// Hold a source frame, as this map counts them, at a timeline frame.
    Pin(u64, u64),
    Move(usize, u64),
    Remove(usize),
    /// Remove every marker and keep the length.
    Clear,
    /// Hundredths of a semitone, independent of length.
    Pitch(i32),
    /// The pitch envelope, as (source frame, cents).
    Bend(Vec<(u64, i32)>),
    /// Hundredths of a semitone that resonances move.
    Formant(i32),
    /// Curves of pitch and of resonances, over source frames.
    Glide(Vec<Point>),
    Throat(Vec<Point>),
    /// The curve of a setting of the mode, over source frames.
    Curve(Curved, Vec<Point>),
    /// Scale the whole map to this many frames.
    Length(u64),
    /// Play so many frames more before and after what there is, from the audio
    /// between two media frames.
    Widen(u64, u64, (u64, u64)),
    /// Make the clip last this many beats, following the project tempo map.
    Fit(f64),
    /// Play the original samples again at their own speed.
    Reset,
    Mode(Mode),
    Formants(bool),
    Tail(Tail),
    /// Milliseconds at the end of a slice.
    Fade(u16),
    /// Onset sensitivity from 0 to 100.
    Sense(u8),
    /// A setting that one of the modes has for itself.
    Knob(Knob),
    /// Play the clip backwards, or forwards again.
    Reverse,
    /// Move onsets this many percent of the way to the grid, in beats.
    Quantize {
        grid: f64,
        strength: u8,
    },
    /// Find tempo and bar starts and put them on the project's.
    Follow,
    /// Take over a whole map that was made elsewhere.
    Chart(Box<Chart>),
}
/// A warp as another program or file describes it.
#[derive(Clone, Debug, PartialEq)]
pub struct Chart {
    /// (source media frame, frame after the clip start), with both edges.
    pub anchors: Vec<(u64, u64)>,
    /// (frame after the clip start, beat after it), with both edges. Empty for
    /// a clip that keeps its time when the tempo changes.
    pub beats: Vec<(u64, f64)>,
    pub cents: i32,
    pub bend: Vec<(u64, i32)>,
    pub style: Style,
}
impl Edit {
    /// Needs the recording to be analyzed first.
    pub fn listens(&self) -> bool {
        matches!(self, Self::Quantize { .. } | Self::Follow)
    }
}

const SHAPED: &str = "Formants move in Stretch, Mix and Voice mode only";
/// Points of a curve in order and in range.
fn drawn(points: &[Point]) -> bool {
    let curve = automation::Curve {
        param: automation::Param::Gain,
        label: String::new(),
        points: points.to_vec(),
    };
    points.len() <= MAX_BENDS && automation::valid(&[curve])
}
fn flip(points: &[(f64, f64)]) -> Vec<(f64, f64)> {
    points.iter().map(|&(a, b)| (b, a)).collect()
}
fn rising(points: &[(u64, u64)]) -> bool {
    points
        .windows(2)
        .all(|w| w[0].0 < w[1].0 && w[0].1 < w[1].1)
}
/// Small allowance for rounding where a clip was split.
fn playable(a: (u64, u64), b: (u64, u64)) -> bool {
    let (s, t) = (b.0 - a.0, b.1 - a.1);
    s <= t * 4 + 64 && t <= s * 4 + 64
}

/// Beats of the project tempo map against frames, without a search per beat.
struct Pace {
    sections: Vec<Section>,
}
impl Pace {
    fn new(session: &Session) -> Self {
        Self {
            sections: session.sections(),
        }
    }
    fn rate(s: &Section) -> f64 {
        s.bpm.f64() / (60. * RATE as f64)
    }
    fn beat(&self, frame: f64) -> f64 {
        tempo::beat(&self.sections, frame)
    }
    fn frame(&self, beat: f64) -> f64 {
        tempo::place(&self.sections, beat)
    }
    /// Beats between two others where a clip that follows needs an anchor:
    /// tempo changes, and enough places in a ramp to stay within half a
    /// millisecond of it.
    fn bends(&self, from: f64, to: f64) -> Vec<f64> {
        let mut out = vec![];
        for (i, s) in self.sections.iter().enumerate() {
            let end = s.beats + s.span;
            if end <= from || s.beats >= to {
                continue;
            }
            // The tempo of a new meter alone is no other tempo.
            let old = i.checked_sub(1).map(|i| self.sections[i]);
            if old.is_some_and(|o| !(o.steady() && s.steady() && o.bpm == s.bpm)) {
                out.push(s.beats);
            }
            if !s.steady() {
                let slow = s.bpm.min(s.to).f64();
                let slope = (s.to.f64() - s.bpm.f64()).abs() / s.span;
                let step = (8. * 24. * slow / slope * slow / (60. * RATE as f64)).sqrt();
                let count = (s.span / step.clamp(0.25, 16.)).ceil();
                let line = (1..count as u32).map(|k| s.beats + s.span * k as f64 / count);
                out.extend(line);
            }
        }
        out.retain(|b| *b > from && *b < to);
        out
    }
    /// The line nearest to a frame. Every section starts its own grid.
    fn line(&self, frame: f64, grid: f64) -> f64 {
        let i = self
            .sections
            .partition_point(|s| s.frame as f64 <= frame)
            .max(1);
        let s = &self.sections[i - 1];
        if !s.plain() || self.sections.get(i).is_some_and(|n| n.lead > 0.) {
            let at = frame.round().max(0.) as u64;
            return tempo::nearest_line(&self.sections, at, |_| grid) as f64;
        }
        let step = grid / Self::rate(s);
        let line = s.frame as f64 + ((frame - s.frame as f64) / step).round() * step;
        line.min(s.end as f64)
    }
    /// Bar lines before and after a frame.
    fn bar(&self, frame: f64) -> (f64, f64) {
        let i = self
            .sections
            .partition_point(|s| s.frame as f64 <= frame)
            .max(1);
        let s = &self.sections[i - 1];
        if !s.plain() || self.sections.get(i).is_some_and(|n| n.lead > 0.) {
            let at = frame.floor().max(0.) as u64;
            let line = tempo::last_line(&self.sections, at, Section::measure);
            let next = tempo::next_line(&self.sections, at, Section::measure);
            return (line as f64, next as f64);
        }
        let bar = s.meter as f64 / Self::rate(s);
        let n = ((frame - s.frame as f64) / bar).floor().max(0.);
        let at = s.frame as f64 + n * bar;
        (at, (at + bar).min(s.end as f64))
    }
}

impl Warp {
    /// Structure only. A clip split, trimmed, slipped or copied from a warped
    /// one keeps the whole map, and may even be dragged off its cached audio.
    /// It still plays exactly what its offset names, so it must still open.
    pub fn valid(&self, _clip: &Clip, media_frames: u64) -> bool {
        let n = self.anchors.len();
        if !(2..=MAX_ANCHORS).contains(&n) || !rising(&self.anchors) || self.anchors[0].1 != 0 {
            return false;
        }
        let last = self.anchors[n - 1].0;
        // The end of the source in media frames.
        let source = match self.mirror {
            None => Some(last),
            Some(m) => m.checked_sub(self.anchors[0].0).filter(|_| last <= m),
        };
        source.is_some_and(|end| end <= media_frames && (end <= self.cache || self.untouched()))
            && self
                .cache
                .checked_add(self.len())
                .is_some_and(|end| end <= media_frames)
            && (-MAX_CENTS..=MAX_CENTS).contains(&self.cents)
            && self.style.valid()
            && (-MAX_FORMANT..=MAX_FORMANT).contains(&self.formant)
            && drawn(&self.glide)
            && drawn(&self.throat)
            && stretch::valid_curves(&self.curves)
            && self.curves.iter().all(|c| drawn(&c.1))
            && self.bend.len() <= MAX_BENDS
            && self.bend.windows(2).all(|w| w[0].0 < w[1].0)
            && self
                .bend
                .iter()
                .all(|b| (-MAX_CENTS..=MAX_CENTS).contains(&b.1))
            && (self.beats.is_empty()
                || (2..=MAX_ANCHORS * 2).contains(&self.beats.len())
                    && rising(&self.beats)
                    && self.beats[0] == (0, 0)
                    && self.beats[self.beats.len() - 1].0 == self.len())
    }
    pub fn cents(&self) -> i32 {
        self.cents
    }
    pub fn style(&self) -> Style {
        self.style
    }
    pub fn styled(self, style: Style) -> Self {
        Self { style, ..self }
    }
    pub fn reversed(&self) -> bool {
        self.mirror.is_some()
    }
    pub fn bend(&self) -> &[(u64, i32)] {
        &self.bend
    }
    pub fn formant(&self) -> i32 {
        self.formant
    }
    pub fn glide(&self) -> &[Point] {
        &self.glide
    }
    pub fn throat(&self) -> &[Point] {
        &self.throat
    }
    /// The settings of the mode that have a curve.
    pub fn curves(&self) -> &Curves {
        &self.curves
    }
    pub fn curve(&self, what: Curved) -> &[Point] {
        stretch::curve_of(&self.curves, what).unwrap_or(&[])
    }
    /// Every slice of it may end before its time does.
    fn gates(&self) -> bool {
        let kept = self.curve(Curved::Kept);
        match self.style.mode == Mode::Hits && !kept.is_empty() {
            true => kept.iter().any(|p| p.value < 1.),
            false => self.style.gates(),
        }
    }
    /// Every curve over the frames of the source.
    fn lines(&mut self) -> impl Iterator<Item = &mut Vec<Point>> {
        let own = self.curves.iter_mut().map(|c| &mut c.1);
        [&mut self.glide, &mut self.throat].into_iter().chain(own)
    }
    /// None of the curves and shifts that only events have.
    fn unshaped(&self) -> bool {
        let flat = |c: &[Point]| c.iter().all(|p| p.value == 0.5);
        self.formant == 0 && flat(&self.glide) && flat(&self.throat)
    }
    /// Rendered length.
    pub fn len(&self) -> u64 {
        self.anchors[self.anchors.len() - 1].1
    }
    /// Original frames the clip draws on.
    pub fn source_len(&self) -> u64 {
        self.anchors[self.anchors.len() - 1].0 - self.anchors[0].0
    }
    /// Movable markers as (source frame, frame after the clip start).
    pub fn markers(&self) -> &[(u64, u64)] {
        &self.anchors[1..self.anchors.len() - 1]
    }
    /// Markers and both edges.
    pub fn anchors(&self) -> &[(u64, u64)] {
        &self.anchors
    }
    /// Length in beats set by the last tempo fit.
    pub fn beats(&self) -> Option<f64> {
        self.beats.last().map(|b| b.1 as f64 / BEAT)
    }
    /// Source frame that sounds a time after the clip start.
    pub fn source_at(&self, t: f64) -> f64 {
        let a = &self.anchors;
        let i = a.partition_point(|p| p.1 as f64 <= t).clamp(1, a.len() - 1);
        let (a, b) = (a[i - 1], a[i]);
        a.0 as f64 + (t - a.1 as f64) * (b.0 - a.0) as f64 / (b.1 - a.1) as f64
    }
    /// The time after the clip start at which a source frame sounds.
    pub fn time_of(&self, s: f64) -> f64 {
        let a = &self.anchors;
        let i = a.partition_point(|p| p.0 as f64 <= s).clamp(1, a.len() - 1);
        let (a, b) = (a[i - 1], a[i]);
        a.1 as f64 + (s - a.0 as f64) * (b.1 - a.1) as f64 / (b.0 - a.0) as f64
    }
    /// The media frame a source frame of this map stands for.
    pub fn media_frame(&self, s: f64) -> f64 {
        self.mirror.map_or(s, |m| m as f64 - s)
    }
    /// The source in media frames.
    pub fn region(&self) -> (u64, u64) {
        let (a, b) = (self.anchors[0].0, self.anchors[self.anchors.len() - 1].0);
        self.mirror.map_or((a, b), |m| (m - b, m - a))
    }
    /// Where the stretched audio is, unless the clip plays the original.
    pub(super) fn cached(&self) -> Option<(u64, u64)> {
        (!self.untouched()).then(|| (self.cache, self.cache + self.len()))
    }
    /// Its stretched audio once more, from what is where its source was. Lies
    /// behind the last frame of `media`.
    pub(super) fn again(&mut self, media: &Arc<Media>, progress: &Progress) -> Result<Arc<Media>> {
        self.renew();
        let t = Track::whole(String::new(), media.clone());
        let (plain, keep) = (Clip::default(), media.frames);
        Session::default().parts(&t, &plain, self, keep, 0, progress, &mut 0)
    }
    /// It was rendered by this build.
    pub(super) fn renew(&mut self) {
        self.engine = ENGINE;
    }
    /// Follow audio that has moved inside the media.
    pub(super) fn relocate(&mut self, to: impl Fn(u64) -> u64) {
        let from = self.region().0;
        let by = from - to(from);
        self.cache = to(self.cache);
        match &mut self.mirror {
            Some(m) => *m -= by,
            None => {
                self.anchors.iter_mut().for_each(|a| a.0 -= by);
                self.bend.iter_mut().for_each(|b| b.0 -= by);
                let points = self.lines().flatten();
                points.for_each(|p| p.at = p.at.saturating_sub(by));
            }
        }
    }
    /// The same for audio that lies further behind in the media now.
    pub(super) fn delay(&mut self, by: u64) {
        self.cache += by;
        match &mut self.mirror {
            Some(m) => *m += by,
            None => {
                self.anchors.iter_mut().for_each(|a| a.0 += by);
                self.bend.iter_mut().for_each(|b| b.0 += by);
                self.lines().flatten().for_each(|p| p.at += by);
            }
        }
    }
    /// Media frames as this map counts them, rising.
    pub fn seen(&self, frames: impl DoubleEndedIterator<Item = u64>) -> Vec<u64> {
        match self.mirror {
            None => frames.collect(),
            Some(m) => frames.rev().map(|f| m.saturating_sub(f)).collect(),
        }
    }
    /// The map changes nothing, so the clip plays its original samples.
    pub(super) fn untouched(&self) -> bool {
        let first = self.anchors[0].0;
        self.cents == 0
            && self.mirror.is_none()
            && self.bend.iter().all(|b| b.1 == 0)
            && self.unshaped()
            && !self.gates()
            && self.cache == first
            && self.anchors.iter().all(|&(s, t)| s - first == t)
    }

    /// The map for exactly the part this clip plays, whether or not it has
    /// been warped before.
    pub fn of(clip: &Clip) -> Result<Self> {
        ensure!(clip.len > 0, "Empty clip");
        ensure!(clip.reel.is_none(), "Select an event of this clip");
        let Some(w) = &clip.elastic else {
            return Ok(Self {
                cache: clip.offset,
                anchors: vec![(clip.offset, 0), (clip.offset + clip.len, clip.len)],
                cents: 0,
                beats: vec![],
                style: Style::fresh(),
                mirror: None,
                bend: vec![],
                formant: 0,
                glide: vec![],
                throat: vec![],
                curves: vec![],
                engine: 0,
            });
        };
        ensure!(
            w.untouched() || clip.elastic_bounds().is_some(),
            "Clip extends past its stretched audio. Trim it back or reset the stretch"
        );
        let from = clip.offset as f64 - w.cache as f64;
        let to = from + clip.len as f64;
        if from == 0. && clip.len == w.len() {
            return Ok(w.clone());
        }
        let inside = |t: u64| t as f64 > from + SLIVER && (t as f64) < to - SLIVER;
        let first = w.source_at(from).round() as u64;
        let last = (w.source_at(to).round() as u64).max(first + 1);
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
            style: w.style,
            mirror: w.mirror,
            bend: w.bend.clone(),
            formant: w.formant,
            glide: w.glide.clone(),
            throat: w.throat.clone(),
            curves: w.curves.clone(),
            engine: 0,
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
    fn fit(&mut self, start: u64, beats: f64, pace: &Pace) -> Result<()> {
        ensure!(
            beats.is_finite() && (0.01..=100_000.).contains(&beats),
            "Choose a length in beats"
        );
        let old = self.len() as f64;
        let zero = pace.beat(start as f64);
        let frame = |beat: f64| pace.frame(zero + beat) - start as f64;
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
        let back = flip(&pulse);
        let bends = pace.bends(zero, zero + beats);
        let bends: Vec<f64> = bends.into_iter().map(|b| b - zero).collect();
        // (source, beat, frame), always rising.
        let mut points: Vec<(f64, f64, f64)> = self
            .anchors
            .iter()
            .map(|a| {
                let beat = at(&pulse, a.1 as f64);
                (a.0 as f64, beat, frame(beat))
            })
            .collect();
        let mut more: Vec<f64> = bends
            .iter()
            .copied()
            .chain(pulse[1..pulse.len() - 1].iter().map(|p| p.1))
            .collect();
        more.sort_by(f64::total_cmp);
        let fixed = std::mem::take(&mut points);
        let mut more = more.into_iter().peekable();
        for next in fixed {
            while let Some(beat) = more.next_if(|b| *b <= next.1) {
                let new = (self.source_at(at(&back, beat)), beat, frame(beat));
                let clear = |a: &(f64, f64, f64), b: &(f64, f64, f64)| {
                    (a.0 - b.0).abs() >= GAP as f64 && (a.2 - b.2).abs() >= GAP as f64
                };
                if points.last().is_some_and(|p| clear(p, &new)) && clear(&new, &next) {
                    points.push(new);
                }
            }
            points.push(next);
        }
        self.anchors = points
            .iter()
            .map(|p| (p.0.round() as u64, p.2.round().max(0.) as u64))
            .collect();
        self.beats = std::iter::once((0., 0.))
            .chain(bends.iter().map(|&b| (frame(b), b)))
            .chain(std::iter::once((self.len() as f64, beats)))
            .map(|(t, b)| (t.round() as u64, (b * BEAT).round() as u64))
            .collect();
        let end = self.len();
        self.beats.dedup_by_key(|b| b.0);
        if !rising(&self.beats) {
            self.beats = vec![(0, 0), (end, (beats * BEAT).round() as u64)];
        }
        Ok(())
    }

    /// Move onsets toward the grid. Of several with one line, the closest goes
    /// and the others keep their distance to it.
    fn quantize(
        &mut self,
        start: u64,
        grid: f64,
        strength: u8,
        onsets: &[u64],
        pace: &Pace,
    ) -> Result<()> {
        ensure!(
            (0.01..=16.).contains(&grid) && strength <= 100,
            "Choose a grid and a strength up to 100%"
        );
        let (first, end) = (self.anchors[0], self.anchors[self.anchors.len() - 1]);
        // (line, distance, source, frame)
        let mut best: Vec<(f64, f64, u64, f64)> = vec![];
        for &s in onsets.iter().filter(|s| (first.0 + 1..end.0).contains(s)) {
            let t = self.time_of(s as f64) + start as f64;
            let line = pace.line(t, grid);
            let new = (line, (t - line).abs(), s, t);
            match best.last_mut() {
                Some(b) if b.0 == line => {
                    if new.1 < b.1 {
                        *b = new;
                    }
                }
                _ => best.push(new),
            }
        }
        ensure!(!best.is_empty(), "No onsets to move. Raise the sensitivity");
        let clear =
            |a: (u64, u64), b: (u64, u64)| a.0 + GAP <= b.0 && a.1 + GAP <= b.1 && playable(a, b);
        let mut anchors = vec![first];
        for (line, _, s, t) in best {
            let to = t + (line - t) * strength as f64 / 100.;
            let new = (s, (to - start as f64).round().max(0.) as u64);
            if clear(anchors[anchors.len() - 1], new) {
                anchors.push(new);
            }
        }
        while anchors.len() > 1 && !clear(anchors[anchors.len() - 1], end) {
            anchors.pop();
        }
        ensure!(
            anchors.len() > 1,
            "The onsets are too close to the clip edges"
        );
        anchors.push(end);
        self.anchors = anchors;
        self.beats.clear();
        Ok(())
    }

    /// Put detected beats on the project's and bar starts on a bar line. The
    /// clip may move by up to half a bar for that. Returns its new start.
    fn follow(&mut self, start: u64, tempo: &Tempo, pace: &Pace) -> Result<u64> {
        ensure!(
            self.mirror.is_none(),
            "Turn the clip forwards to follow its tempo"
        );
        let (first, last) = (self.anchors[0].0, self.anchors[self.anchors.len() - 1].0);
        let mut beats: Vec<u64> = tempo
            .beats
            .iter()
            .copied()
            .filter(|b| (first..last).contains(b))
            .collect();
        // Cut on the beat to within a millisecond is cut on the beat.
        let early = beats.first().map_or(0, |b| b - first);
        if tempo.steady && early <= 48 {
            beats.iter_mut().for_each(|b| *b -= early);
        }
        ensure!(
            beats.len() >= 2,
            "No steady beat found. Set the source BPM by hand"
        );
        let down = tempo.downbeat.min(beats.len() - 1);
        // Where the bar start sounds now decides which bar line it takes.
        let now = start as f64 + self.time_of(beats[down] as f64);
        let (before, after) = pace.bar(now);
        let mut line = if now - before <= after - now {
            before
        } else {
            after
        };
        let lead = match beats[0] - first {
            // The first beat is the start of the clip.
            0..GAP => 0.,
            n => n as f64,
        };
        // Sound before the first beat keeps its own speed.
        let mut begin;
        loop {
            let beat = pace.beat(line) - down as f64;
            begin = if beat >= 0. {
                pace.frame(beat) - lead
            } else {
                -1.
            };
            if begin >= -0.5 {
                break;
            }
            line = pace.bar(line + 1.).1;
            ensure!(line < MAX_FRAMES as f64, "Clip exceeds timeline limit");
        }
        let begin = begin.round().max(0.) as u64;
        let zero = pace.beat(begin as f64);
        let from = pace.beat(line) - down as f64 - zero;
        self.anchors = vec![(first, 0), (last, last - first)];
        let mut pulse = vec![(0u64, 0f64)];
        let step = if tempo.steady { beats.len() - 1 } else { 1 };
        for (i, b) in beats.iter().enumerate().step_by(step) {
            let t = b - first;
            let (p, q) = (pulse[pulse.len() - 1], from + i as f64);
            if t >= p.0 + GAP && q > p.1 {
                pulse.push((t, q));
            } else if pulse.len() == 1 {
                // The first beat is the start of the clip.
                pulse[0].1 = q.max(0.);
            }
        }
        let period = RATE as f64 * 60. / tempo.bpm;
        let end = last - first;
        let (t, q) = pulse[pulse.len() - 1];
        let total = q + (end - t) as f64 / period;
        if end - t < GAP && pulse.len() > 1 {
            pulse.pop();
        }
        pulse.push((end, total));
        let base = pulse[0].1;
        self.beats = pulse
            .iter()
            .map(|p| (p.0, ((p.1 - base) * BEAT).round() as u64))
            .collect();
        ensure!(rising(&self.beats), "No steady beat found");
        self.fit(begin, total - base, pace)?;
        Ok(begin)
    }

    /// Returns the clip's new start, which only `Follow` moves.
    fn apply(
        &mut self,
        edit: &Edit,
        start: u64,
        session: &Session,
        heard: Option<&Analysis>,
    ) -> Result<u64> {
        // Markers are 0-based between the edges.
        let marker = |i: usize, n: usize| -> Result<usize> {
            ensure!(i < n - 2, "Select a warp marker");
            Ok(i + 1)
        };
        let n = self.anchors.len();
        self.engine = 0;
        match *edit {
            Edit::Add(frame) => {
                let t = frame
                    .checked_sub(start)
                    .filter(|t| (1..self.len()).contains(t))
                    .context("Move the cursor inside the clip")?;
                self.insert((self.source_at(t as f64).round() as u64, t))?;
            }
            Edit::Pin(source, frame) => {
                let t = frame
                    .checked_sub(start)
                    .filter(|t| (1..self.len()).contains(t))
                    .context("Keep the marker inside the clip")?;
                match self.markers().iter().position(|m| m.0 == source) {
                    Some(i) => {
                        return self.apply(&Edit::Move(i, frame), start, session, heard);
                    }
                    None => self.insert((source, t))?,
                }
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
            Edit::Clear => {
                self.anchors = vec![self.anchors[0], self.anchors[n - 1]];
            }
            Edit::Pitch(cents) => {
                ensure!(
                    (-MAX_CENTS..=MAX_CENTS).contains(&cents),
                    "Pitch range is two octaves"
                );
                ensure!(
                    self.style.mode != Mode::Raw,
                    "In Raw mode pitch follows speed. Choose Stretch to change it alone"
                );
                self.cents = cents;
            }
            Edit::Bend(ref bend) => {
                ensure!(
                    self.style.mode.bends(),
                    "Pitch envelopes need another mode than Raw or Grain"
                );
                ensure!(
                    bend.len() <= MAX_BENDS
                        && bend.windows(2).all(|w| w[0].0 < w[1].0)
                        && bend.iter().all(|b| (-MAX_CENTS..=MAX_CENTS).contains(&b.1)),
                    "Pitch range is two octaves"
                );
                self.bend = bend.clone();
            }
            Edit::Formant(cents) => {
                ensure!(
                    (-MAX_FORMANT..=MAX_FORMANT).contains(&cents),
                    "Formants move by up to an octave"
                );
                ensure!(cents == 0 || self.style.mode.shapes(), "{SHAPED}", SHAPED);
                self.formant = cents;
            }
            Edit::Glide(ref points) => {
                ensure!(
                    points.is_empty() || self.style.mode.bends(),
                    "Pitch curves need another mode than Raw or Grain"
                );
                ensure!(drawn(points), "Damaged curve");
                self.glide = points.clone();
            }
            Edit::Throat(ref points) => {
                ensure!(
                    points.is_empty() || self.style.mode.shapes(),
                    "{SHAPED}",
                    SHAPED);
                ensure!(drawn(points), "Damaged curve");
                self.throat = points.clone();
            }
            Edit::Curve(what, ref points) => {
                ensure!(
                    points.is_empty() || Curved::of(self.style.mode).contains(&what),
                    "{mode} does not have this setting",
                    mode = self.style.mode.name()
                );
                ensure!(drawn(points), "Damaged curve");
                stretch::set_curve(&mut self.curves, what, points);
            }
            Edit::Length(frames) => {
                ensure!((GAP..=MAX_MEDIA).contains(&frames), "Invalid clip length");
                self.scale(frames);
            }
            Edit::Widen(left, right, limits) => {
                return Ok(start - self.widen(left, right, limits).min(start));
            }
            Edit::Fit(beats) => self.fit(start, beats, &Pace::new(session))?,
            Edit::Chart(ref c) => {
                ensure!(
                    c.anchors.len() >= 2
                        && c.anchors[0].1 == 0
                        && c.cents.abs() <= MAX_CENTS
                        && c.bend.len() <= MAX_BENDS,
                    "Damaged warp markers"
                );
                self.anchors = c.anchors.clone();
                self.cents = c.cents;
                self.bend = c.bend.clone();
                self.style = c.style;
                self.mirror = None;
                self.beats = c
                    .beats
                    .iter()
                    .map(|b| (b.0, (b.1 * BEAT).round() as u64))
                    .collect();
                let whole = self.beats.first() == Some(&(0, 0))
                    && self.beats.last().map(|b| b.0) == Some(self.len());
                if !whole || !rising(&self.beats) {
                    self.beats.clear();
                }
            }
            Edit::Reset => {
                let (first, last) = self.region();
                self.anchors = vec![(first, 0), (last, last - first)];
                self.cents = 0;
                self.beats.clear();
                self.bend.clear();
                (self.formant, self.glide, self.throat) = (0, vec![], vec![]);
                self.curves.clear();
                self.mirror = None;
                self.style = session.usual_style();
            }
            Edit::Mode(mode) => {
                ensure!(
                    mode != Mode::Grain || self.bend.is_empty() && self.glide.is_empty(),
                    "Clear the pitch envelope before using Grain"
                );
                ensure!(
                    mode.shapes() || self.formant == 0 && self.throat.is_empty(),
                    "{SHAPED}",
                    SHAPED);
                self.style.mode = mode;
            }
            Edit::Formants(on) => self.style.formants = on,
            Edit::Tail(tail) => self.style.tail = tail,
            Edit::Fade(ms) => self.style.fade = ms.min(stretch::FADE),
            Edit::Sense(sense) => self.style.sense = sense.min(100),
            Edit::Knob(knob) => {
                let mut style = self.style;
                style.turn(knob);
                ensure!(style.valid(), "Out of range");
                self.style = style;
            }
            Edit::Reverse => {
                let k = self
                    .mirror
                    .unwrap_or(self.anchors[0].0 + self.anchors[n - 1].0);
                let len = self.len();
                self.mirror = match self.mirror {
                    Some(_) => None,
                    None => Some(k),
                };
                self.anchors = self
                    .anchors
                    .iter()
                    .rev()
                    .map(|a| (k - a.0, len - a.1))
                    .collect();
                self.bend = self
                    .bend
                    .iter()
                    .rev()
                    .map(|b| (k.saturating_sub(b.0), b.1))
                    .collect();
                self.bend.dedup_by_key(|b| b.0);
                for line in self.lines() {
                    *line = automation::turned(line, |at| k.saturating_sub(at));
                }
                if let Some(total) = self.beats.last().map(|b| b.1) {
                    self.beats = self
                        .beats
                        .iter()
                        .rev()
                        .map(|b| (len - b.0, total - b.1))
                        .collect();
                }
            }
            Edit::Quantize { grid, strength } => {
                let heard = heard.context("Analyze the clip first")?;
                let onsets = self.seen(heard.onsets(self.style.sense).into_iter());
                self.quantize(start, grid, strength, &onsets, &Pace::new(session))?;
            }
            Edit::Follow => {
                let heard = heard.context("Analyze the clip first")?;
                let here = session.section(start);
                // Beats of a whole bar in quarter notes, if it has whole ones.
                let meter = match here.measure().fract() == 0. {
                    true => here.measure() as usize,
                    false => here.meter as usize,
                };
                let tempo = heard
                    .tempo(meter)
                    .context("No steady beat found. Set the source BPM by hand")?;
                return self.follow(start, &tempo, &Pace::new(session));
            }
        }
        Ok(start)
    }
    /// Go on at both ends at the speed there is. Returns by how much it starts
    /// earlier.
    fn widen(&mut self, left: u64, right: u64, (lo, hi): (u64, u64)) -> u64 {
        let (lo, hi) = self.mirror.map_or((lo, hi), |m| {
            (m.saturating_sub(hi), m.saturating_sub(lo))
        });
        let n = self.anchors.len();
        let speed = |a: (u64, u64), b: (u64, u64)| (b.0 - a.0) as f64 / (b.1 - a.1) as f64;
        let pace = |a: (u64, u64), b: (u64, u64)| (b.1 - a.1) as f64 / (b.0 - a.0) as f64;
        let (first, last) = (self.anchors[0], self.anchors[n - 1]);
        let s = speed(first, self.anchors[1]);
        let l = (left as f64).min(first.0.saturating_sub(lo) as f64 / s) as u64;
        let s2 = speed(self.anchors[n - 2], last);
        let r = (right as f64).min(hi.saturating_sub(last.0) as f64 / s2) as u64;
        if let [a, b, ..] = self.beats[..] {
            let lead = (l as f64 * pace(a, b)).round() as u64;
            let k = self.beats.len();
            let tail = r as f64 * pace(self.beats[k - 2], self.beats[k - 1]);
            for b in &mut self.beats[1..] {
                *b = (b.0 + l, b.1 + lead);
            }
            let end = &mut self.beats[k - 1];
            *end = (end.0 + r, end.1 + tail.round() as u64);
        }
        self.anchors[1..].iter_mut().for_each(|a| a.1 += l);
        self.anchors[0].0 -= (l as f64 * s).round() as u64;
        let end = &mut self.anchors[n - 1];
        *end = (end.0 + (r as f64 * s2).round() as u64, end.1 + r);
        l
    }
    fn insert(&mut self, new: (u64, u64)) -> Result<()> {
        ensure!(
            self.anchors.len() < MAX_ANCHORS,
            "Warp marker limit reached"
        );
        let clear = |a: (u64, u64), b: (u64, u64)| a.0 + GAP <= b.0 && a.1 + GAP <= b.1;
        let i = self
            .anchors
            .partition_point(|a| a.1 < new.1)
            .clamp(1, self.anchors.len() - 1);
        ensure!(
            clear(self.anchors[i - 1], new) && clear(new, self.anchors[i]),
            "Keep markers 10 ms from each other and the clip edges"
        );
        self.anchors.insert(i, new);
        Ok(())
    }

    fn renderable(&self) -> Result<()> {
        ensure!(
            self.anchors.len() <= MAX_ANCHORS && rising(&self.anchors),
            "Warp markers are too close"
        );
        ensure!(
            self.anchors.windows(2).all(|w| playable(w[0], w[1])),
            "Stretch between a quarter and four times the original speed"
        );
        Ok(())
    }
    /// What the clip would look like after an edit, without its audio. For
    /// edits that need no analysis.
    pub fn preview(&self, edit: &Edit, start: u64, session: &Session) -> Result<Self> {
        let mut new = self.clone();
        new.apply(edit, start, session, None)?;
        new.renderable()?;
        Ok(new)
    }

    fn recipe(&self, media: &Media) -> Recipe {
        Recipe {
            rate: media.rate,
            region: (self.anchors[0].0, self.anchors[self.anchors.len() - 1].0),
            mirror: self.mirror,
            style: self.style,
            cents: self.cents,
            bend: self.bend.clone(),
            formant: self.formant,
            glide: self.glide.clone(),
            throat: self.throat.clone(),
            curves: (self.curves.iter())
                .filter(|c| Curved::of(self.style.mode).contains(&c.0))
                .cloned()
                .collect(),
            cells: vec![],
            voice: None,
        }
    }
    /// Whether its mode goes by the hits in the source, and by its pitch.
    pub(super) fn asks(&self) -> (bool, bool) {
        let hits = match self.style.mode {
            // Backwards there are no attacks to protect.
            Mode::Stretch => self.mirror.is_none(),
            Mode::Raw | Mode::Grain => false,
            _ => true,
        };
        (hits, self.style.mode == Mode::Voice)
    }
    /// The parts this map is made of, cut where its mode wants that.
    fn cuts(&self, recipe: &mut Recipe, media: &Media, progress: &Progress) -> Result<Vec<Part>> {
        let (hits, voice) = self.asks();
        if !hits {
            return Ok(recipe.settle(&self.anchors, &[], |_| vec![]));
        }
        if voice {
            recipe.voice = Some(listen(media, self.region(), progress)?);
        }
        let heard = analyze(media, self.region(), progress)?;
        // Onsets as this map counts source frames.
        let paced: Vec<u64> = self.beats.iter().map(|b| b.0).collect();
        Ok(recipe.settle(&self.anchors, &paced, |sense| {
            let all = heard.strong(sense).into_iter();
            match self.mirror {
                None => all.collect(),
                Some(m) => all.rev().map(|o| (m.saturating_sub(o.0), o.1)).collect(),
            }
        }))
    }
}

/// Anchors of a map that a piece keeps beyond each of its edges.
const BESIDE: usize = 16;

impl Clip {
    /// Media range that holds this clip's stretched audio. Limit trims and slips
    /// to it. None when the clip plays original samples, or has left the range.
    pub fn elastic_bounds(&self) -> Option<(u64, u64)> {
        let w = self.elastic.as_ref().filter(|w| !w.untouched())?;
        let range = (w.cache, w.cache + w.len());
        (self.offset >= range.0 && self.offset + self.len <= range.1).then_some(range)
    }
    /// First frame of the original recording this clip plays.
    pub fn source_start(&self) -> u64 {
        if let Some(events) = self.events() {
            let Some(e) = events.iter().find(|e| e.end() > self.offset) else {
                return 0;
            };
            let cut = self.offset.saturating_sub(e.start);
            let mut e = e.clone();
            (e.offset, e.len) = (e.offset + cut, e.len - cut);
            return e.source_start();
        }
        match &self.elastic {
            Some(w) if !w.untouched() => w
                .media_frame(w.source_at(self.offset as f64 - w.cache as f64))
                .max(0.) as u64,
            _ => self.offset,
        }
    }
    /// The same clip with the part of its map that it plays and some more on both
    /// sides, for when many clips share one render. What is beyond its edges is
    /// what a fade or a longer edge takes.
    pub(super) fn pruned(mut self) -> Self {
        let Some(w) = self.elastic.as_ref().filter(|w| w.anchors.len() > 2) else {
            return self;
        };
        if self.elastic_bounds().is_none() {
            return self;
        }
        let (from, to) = (self.offset - w.cache, self.offset - w.cache + self.len);
        let last = w.anchors.len() - 1;
        let first = w.anchors.partition_point(|a| a.1 <= from);
        let from = w.anchors[first.saturating_sub(1 + BESIDE)].1.min(from);
        let after = w.anchors.partition_point(|a| a.1 < to);
        let to = w.anchors[(after + BESIDE).min(last)].1.max(to);
        let wide = Self {
            offset: w.cache + from,
            len: to - from,
            ..self.clone()
        };
        if let Ok(own) = Warp::of(&wide) {
            self.elastic = Some(own);
        }
        self
    }
}

/// Last media frame a clip relies on.
pub(super) fn used(c: &Clip) -> u64 {
    let own = c.pieces().iter().map(used_by).max().unwrap_or(0);
    match (&c.reel, &c.takes) {
        // Its own times are not those of the tape.
        (Some(_), Some(t)) => own.max(t.taken()),
        _ => own,
    }
}
fn used_by(c: &Clip) -> u64 {
    [c.fade_in, c.fade_out]
        .into_iter()
        .flatten()
        .map(|f| f.1)
        .chain(c.elastic.iter().map(|w| w.cache + w.len()))
        .chain(c.takes.iter().map(|t| t.reach()))
        .fold(c.offset + c.len, u64::max)
}
/// Where this clip's own render begins, if nothing else on the track sits in
/// or after it. Originals always precede it.
fn spare(t: &Track, clip: usize) -> u64 {
    let kind = t.kind(&t.lane.clips[clip]);
    let siblings = || {
        t.lane
            .clips
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != clip)
            .map(|(_, c)| c)
            .chain(t.lane.slots.iter().flatten().flatten())
            .filter(|c| t.kind(c) == kind)
    };
    t.lane.clips[clip]
        .elastic
        .as_ref()
        .filter(|w| !w.untouched())
        .map(|w| w.cache)
        .filter(|&cache| siblings().all(|c| used(c) <= cache))
        .filter(|&cache| {
            t.lane.clips[clip]
                .takes
                .as_ref()
                .is_none_or(|t| t.reach() <= cache)
        })
        .unwrap_or(t.media_for(kind).frames)
}

#[cfg(test)]
thread_local! {
    /// Threads that render, for tests that compare them. Zero for as usual.
    pub static HANDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A part of a map on its way into the media.
enum Lay {
    /// From a frame on there is so much of it already.
    Old(u64, u64),
    New(u64),
}

/// A finished edit, ready to be put in a session.
#[derive(Clone)]
pub struct Done {
    track: usize,
    clip: usize,
    /// What it was made from.
    base: Clip,
    from: Arc<Media>,
    /// The track then, for a clip of notes that becomes one of audio.
    beside: Option<Track>,
    keep: u64,
    media: Option<Arc<Media>>,
    next: Clip,
    printed: bool,
    /// Frames that had to be rendered.
    #[cfg(test)]
    pub rendered: u64,
}

impl Session {
    /// The grid line nearest to a timeline frame, for a grid in beats.
    pub fn grid_line(&self, frame: f64, beats: f64) -> u64 {
        Pace::new(self).line(frame.max(0.), beats).round().max(0.) as u64
    }
    /// Clips that follow the project tempo, in frames to render again.
    pub fn followers(&self) -> u64 {
        let lanes = self.tracks.iter().map(|t| &t.lane);
        let slots = lanes
            .clone()
            .flat_map(|l| l.slots.iter().flatten().flatten());
        lanes
            .flat_map(|l| &l.clips)
            .chain(slots)
            .flat_map(Clip::pieces)
            .filter(|c| c.elastic.as_ref().and_then(Warp::beats).is_some())
            .map(|c| c.len)
            .sum()
    }
    /// Called on the editor's draft so a failed fit cancels the tempo edit.
    pub fn refit_audio(&mut self) -> Result<()> {
        self.refit(&Progress::default())
    }
    pub(super) fn refit_followers(&mut self, progress: &Progress) -> Result<()> {
        self.foresee(progress)?;
        for i in 0..self.tracks.len() {
            if self.tracks[i].tape.is_some() {
                self.on_half(i, Kind::Audio, |s| s.refit_track(i, progress))?;
            } else {
                self.refit_track(i, progress)?;
            }
        }
        Ok(())
    }
    /// Clips of audio alone.
    fn refit_track(&mut self, i: usize, progress: &Progress) -> Result<()> {
        self.refit_events(i, progress)?;
        // Slots mostly hold copies of clips, which share their render.
        let mut fitted: Vec<(Clip, Clip)> = vec![];
        for j in 0..self.tracks[i].lane.clips.len() {
            let old = self.tracks[i].lane.clips[j].clone();
            if self.refit_clip(i, j, progress)? {
                fitted.push((old, self.tracks[i].lane.clips[j].clone()));
            }
        }
        // Without slots of their own, the clips stand in for them.
        let count = self.tracks[i].lane.slots.as_ref().map_or(0, Vec::len);
        for j in 0..count {
            let follows = |c: &&Clip| c.elastic.as_ref().and_then(Warp::beats).is_some();
            let Some(c) = self.tracks[i].lane.slot(j).filter(follows).cloned() else {
                continue;
            };
            let same = |x: &&(Clip, Clip)| {
                let old = Clip {
                    start: c.start,
                    launch: c.launch.clone(),
                    ..x.0.clone().unprinted()
                };
                x.0.launch == c.launch && old == c
            };
            let new = match fitted.iter().find(same) {
                Some((_, new)) => new.clone(),
                None => {
                    // It is worked on as if it lay in the arrangement.
                    let lane = &mut self.tracks[i].lane;
                    let mut c = c.clone();
                    c.start = 0;
                    lane.clips.push(c);
                    let last = lane.clips.len() - 1;
                    let done = self.refit_clip(i, last, progress);
                    let new = self.tracks[i].lane.clips.pop();
                    done?;
                    new.context("Missing clip")?
                }
            };
            let slots = self.tracks[i].lane.slots.as_mut();
            slots.context("Missing slots")?[j] = Some(Clip {
                start: c.start,
                ..new.unprinted()
            });
        }
        Ok(())
    }
    /// Fit one clip that follows the tempo to where it lies now, unless it does
    /// already.
    pub(super) fn refit_here(&mut self, track: usize, clip: usize, progress: &Progress) -> Result<()> {
        let c = &self.tracks[track].lane.clips[clip];
        let fits = match &c.elastic {
            Some(w) if !w.beats.is_empty() => {
                let pace = Pace::new(self);
                let zero = pace.beat(c.start as f64);
                let beat = |b: u64| b as f64 / BEAT;
                let on = |(at, b): &(u64, u64)| {
                    (pace.frame(zero + beat(*b)) - (c.start + at) as f64).abs() < 2.
                };
                let total = w.beats[w.beats.len() - 1].1;
                let bends = pace.bends(zero, zero + beat(total)).len();
                w.beats.iter().all(on) && bends + 2 == w.beats.len()
            }
            _ => true,
        };
        if !fits {
            self.refit_clip(track, clip, progress)?;
        }
        Ok(())
    }
    fn refit_clip(&mut self, track: usize, clip: usize, progress: &Progress) -> Result<bool> {
        let c = &self.tracks[track].lane.clips[clip];
        if c.elastic.as_ref().and_then(Warp::beats).is_none() {
            return Ok(false);
        }
        if let Some(beats) = Warp::of(c)?.beats() {
            let done = self.warped(track, clip, &[Edit::Fit(beats)], progress)?;
            self.adopt(done)?;
        }
        Ok(true)
    }

    /// Edit a clip's warp and render what changed from the original samples.
    /// The clip keeps its start. Any error leaves the session as it was.
    pub fn elastic(&mut self, track: usize, clip: usize, edit: Edit) -> Result<()> {
        let done = self.warped(track, clip, &[edit], &Progress::default())?;
        self.adopt(done)
    }

    /// `warped` on a track with notes, among its clips of audio alone. A clip of
    /// notes becomes one of them, unless nothing about its sound changes.
    fn warped_beside(
        &self,
        (t, track): (&Track, usize),
        (c, clip): (&Clip, usize),
        edits: &[Edit],
        progress: &Progress,
    ) -> Result<Done> {
        let mut desk = self.clone();
        let turns = t.keys(c);
        let at = match turns {
            false => {
                desk.tracks[track] = t.half(Kind::Audio, self.pace())?;
                t.lane.rank(clip)
            }
            true => {
                self.flat(track)?;
                let (half, at) = self.heard_as_audio(track, takes::Place::Clip(clip))?;
                desk.tracks[track] = half;
                at
            }
        };
        if t.lane.slots.is_none() {
            // What stands in for slots is no other use of its audio.
            desk.tracks[track].lane.slots = None;
        }
        let mut done = desk.warped(track, at, edits, progress)?;
        if turns {
            if !done.printed {
                (done.next, done.media) = (c.clone(), None);
            } else if done.media.is_none() {
                done.media = Some(desk.tracks[track].media.clone());
            }
            done.beside = Some(t.clone());
            done.from = t.media.clone();
        }
        done.next.audio = !turns || done.printed;
        (done.clip, done.base) = (clip, c.clone());
        Ok(done)
    }
    /// Put a finished edit in place, unless what it was made from has changed.
    pub fn adopt(&mut self, done: Done) -> Result<()> {
        let t = self.tracks.get_mut(done.track);
        let t = t
            .filter(|t| {
                t.lane.clips.get(done.clip) == Some(&done.base)
                    && Arc::ptr_eq(t.media_of(&done.base), &done.from)
                    && match &done.beside {
                        Some(old) => t.same_audio(old),
                        None => spare(t, done.clip) == done.keep,
                    }
            })
            .context("The clip changed meanwhile. Repeat the edit")?;
        if t.takes_notes() {
            // Its audio lies beside the notes of the track, which stay.
            if let Some(media) = done.media {
                t.tape = Some(media);
            }
            let events = done.base.events().map(events::renders);
            t.lane.clips[done.clip] = done.next;
            if let Some(old) = events {
                self.on_half(done.track, Kind::Audio, |s| {
                    let t = &mut s.tracks[done.track];
                    t.relink(takes::Place::Clip(done.clip));
                    t.forget(old)
                })?;
            }
            return Ok(());
        }
        if let Some(media) = done.media {
            t.media = media;
        }
        // The map names exact samples, so notes must not be rendered again.
        t.lane.has_appended_audio |= done.printed;
        let events = done.base.events().map(events::renders);
        t.lane.clips[done.clip] = done.next;
        if let Some(old) = events {
            t.relink(takes::Place::Clip(done.clip));
            t.forget(old)?;
        }
        Ok(())
    }

    /// The work of `elastic`, for any thread. Edits apply in order and render
    /// once.
    pub fn warped(
        &self,
        track: usize,
        clip: usize,
        edits: &[Edit],
        progress: &Progress,
    ) -> Result<Done> {
        let t = self.tracks.get(track).context("Select a track")?;
        let c = t.lane.clips.get(clip).context("Select a clip")?;
        if t.takes_notes() {
            return self.warped_beside((t, track), (c, clip), edits, progress);
        }
        if c.reel.is_some() {
            let (next, clip_now) = self.warped_whole(t, c, edits, progress)?;
            return Ok(Done {
                track,
                clip,
                base: c.clone(),
                from: t.media.clone(),
                beside: None,
                keep: spare(t, clip),
                media: Some(next.media),
                next: clip_now,
                printed: next.lane.has_appended_audio,
                #[cfg(test)]
                rendered: 0,
            });
        }
        let old = self.warp_of(c).or_else(|e| match (&c.elastic, edits) {
            // Recover a clip dragged off its cache: keep the whole region.
            (Some(w), [Edit::Reset]) => Ok(w.clone()),
            _ => Err(e),
        })?;
        let mut new = old.clone();
        let mut start = c.start;
        for edit in edits {
            let heard = match edit.listens() {
                true => Some(analyze(&t.media, new.region(), progress)?),
                false => None,
            };
            start = new.apply(edit, start, self, heard.as_ref())?;
        }
        new.renderable()?;
        let len = new.len();
        ensure!(
            edits == [Edit::Reset] || c.len >= GAP && len >= GAP,
            "Clip is too short to stretch"
        );
        ensure!(start + len <= MAX_FRAMES, "Clip exceeds timeline limit");

        // Replace this clip's previous render unless something else needs it.
        let keep = spare(t, clip);
        new.cache = new.anchors[0].0;
        let render = !new.untouched();
        if render {
            new.cache = keep;
            new.engine = ENGINE;
        }
        // Fades and envelopes follow the content they were drawn on.
        let end = new.cache + len;
        let turned = old.mirror.is_some() != new.mirror.is_some();
        let real = |w: &Warp, s: f64| w.media_frame(s);
        let moved = |p: u64| {
            let source = real(&old, old.source_at(p as f64 - old.cache as f64));
            let seen = real(&new, source);
            (new.cache as f64 + new.time_of(seen)).round().max(0.) as u64
        };
        let fade = |f: Option<(u64, u64)>, rising: bool| {
            let (a, b) = f?;
            // Already complete before the clip, or not begun within it.
            let (before, after) = (b <= c.offset, a >= c.offset + c.len);
            if before && rising || after && !rising {
                return None;
            }
            if before || after {
                // Silent throughout.
                return if rising != turned {
                    Some((end, end + 1))
                } else {
                    (new.cache > 0).then(|| (new.cache - 1, new.cache))
                };
            }
            let (a, b) = (moved(a), moved(b));
            let (a, b) = if turned { (b, a) } else { (a, b) };
            Some((a, b.max(a + 1)))
        };
        let (mut fade_in, mut fade_out) = (fade(c.fade_in, true), fade(c.fade_out, false));
        let mut level = c.level.clone();
        level.envelope = c.level.envelope.iter().map(|p| (moved(p.0), p.1)).collect();
        if turned {
            std::mem::swap(&mut fade_in, &mut fade_out);
            level.shape = (level.shape.1, level.shape.0);
            level.envelope.reverse();
        }
        automation::unmet_line(&mut level.envelope);
        let brace = c.brace.map(|(a, b)| {
            let (a, b) = (moved(a), moved(b));
            (a.min(b), a.max(b).max(a.min(b) + 1))
        });
        // What rang on comes first backwards.
        let tail = c.tail.filter(|_| !turned).map(moved);
        // So does the clip's automation. Backwards, the frame that ended where
        // a point stands begins there.
        let curves = if turned {
            automation::mirror(c, |p| moved(p + 1))
        } else {
            automation::remap(c, moved)
        };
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
            "A track holds up to 24 hours of audio"
        );

        let mut rendered = 0;
        let media = if render {
            // Nothing sounds different: point at the audio that is there.
            Some(self.parts(t, c, &new, keep, pad, progress, &mut rendered)?)
        } else if keep < t.media.frames {
            Some(Arc::new(media::Build::new(&t.media, keep).finish()?))
        } else {
            None
        };
        let plain = !render
            && new.markers().is_empty()
            && new.beats.is_empty()
            && new.bend.is_empty()
            && new.unshaped()
            && new.glide.is_empty()
            && new.throat.is_empty()
            && new.curves.is_empty()
            && new.style == self.usual_style();
        let next = Clip {
            start,
            offset: new.cache,
            len,
            fade_in,
            fade_out,
            silent: c.silent,
            straight: c.straight,
            curves,
            audio: c.audio,
            past: c.past,
            tail,
            elastic: (!plain).then(|| new.clone()),
            level,
            brace,
            launch: c.launch.clone(),
            blend: vec![],
            turn: None,
            takes: c.takes.clone(),
            flow: None,
            off: c.off,
            comment: c.comment.clone(),
            notes: None,
            grid: Grid::default(),
            told: None,
            along: 0,
            reel: None,
            tag: c.tag.clone(),
            over: None,
        };
        let cache = new.cache;
        let mut next = next;
        if c.launch.is_some() && (len != c.len || turned) {
            // Loop and entry of a launch stay on the same sound.
            let place = |at: u64| moved(c.offset + at.min(c.len)).clamp(cache, end) - cache;
            next.set_cue(|cue| {
                let (a, b) = c.loop_range();
                let (p, q) = (place(a), place(b));
                let (p, q) = (p.min(q), p.max(q));
                if cue.loop_start > 0 || cue.loop_len > 0 {
                    let to_end = q >= len;
                    cue.loop_start = p.min(len - 1);
                    cue.loop_len = if to_end { 0 } else { (q - p).max(1) };
                }
                if cue.entry > 0 && !turned {
                    cue.entry = place(cue.entry).min(len - 1);
                }
            });
        }
        Ok(Done {
            track,
            clip,
            base: c.clone(),
            from: t.media.clone(),
            beside: None,
            keep,
            media,
            next,
            printed: !plain,
            #[cfg(test)]
            rendered,
        })
    }

    /// Media with the audio of `new` from frame `keep` on. Parts that sound as
    /// they did are taken from where they are.
    #[allow(clippy::too_many_arguments)]
    fn parts(
        &self,
        t: &Track,
        c: &Clip,
        new: &Warp,
        keep: u64,
        pad: u64,
        progress: &Progress,
        rendered: &mut u64,
    ) -> Result<Arc<Media>> {
        let mut out = media::Build::new(&t.media, keep);
        let mut recipe = new.recipe(&t.media);
        // What is new, and everything in the order in which it is heard.
        let mut work: Vec<Part> = vec![];
        let mut order: Vec<Lay> = vec![];
        if new.style.mode == Mode::Grain {
            let whole = recipe.parts(&new.anchors, &[])[0];
            work.push(whole);
            order.push(Lay::New(new.len()));
        } else {
            let parts = new.cuts(&mut recipe, &t.media, progress)?;
            // Only a map that was rendered as it stands tells where parts are.
            let before = c
                .elastic
                .as_ref()
                .filter(|w| w.engine == ENGINE && w.style == new.style && !w.untouched());
            let old = match before {
                Some(w) => {
                    let mut recipe = w.recipe(&t.media);
                    let parts = w.cuts(&mut recipe, &t.media, progress)?;
                    Some((recipe, parts, w.cache))
                }
                None => None,
            };
            for part in parts {
                if recipe.plain(&part) {
                    order.push(Lay::Old(part.s.0, part.len()));
                    continue;
                }
                let same = old.as_ref().and_then(|(was, parts, cache)| {
                    let i = parts.binary_search_by_key(&part.s.0, |p| p.s.0).ok()?;
                    recipe
                        .same(&part, was, &parts[i])
                        .then_some(cache + parts[i].t.0)
                });
                match same {
                    Some(from) => order.push(Lay::Old(from, part.len())),
                    None => {
                        order.push(Lay::New(part.len()));
                        work.push(part);
                    }
                }
            }
        }
        *rendered = work.iter().map(Part::len).sum();
        progress.begin(*rendered);
        let score = Score::new(recipe, work, &new.anchors);
        if !progress.waits() && *rendered > 0 {
            let slot = out.aside(*rendered)?;
            let fresh = Fresh::new(score, &t.media, slot.clone())?;
            let mut at = 0;
            for lay in order {
                match lay {
                    Lay::Old(from, len) => out.reuse(from, len),
                    Lay::New(len) => {
                        out.place(&fresh, &slot, at, len);
                        at += len;
                    }
                }
            }
            out.reserve(pad)?.rest()?;
            let media = Arc::new(out.finish()?);
            fresh.tell(&media);
            write_later(&fresh);
            return Ok(media);
        }
        let mut slots = vec![];
        for lay in order {
            match lay {
                Lay::Old(from, len) => out.reuse(from, len),
                Lay::New(len) => slots.push(out.reserve(len)?),
            }
        }
        let next = AtomicUsize::new(0);
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get() / 2);
        #[cfg(test)]
        let threads = Some(HANDS.get()).filter(|n| *n > 0).unwrap_or(threads);
        let threads = threads.clamp(1, 8).min(slots.len());
        std::thread::scope(|s| -> Result<()> {
            let run = || -> Result<()> {
                let recipe = &score.recipe;
                let feed = Feed::new(&t.media, recipe.region, recipe.mirror)?;
                let mut renderer = Renderer::new(feed, &score);
                loop {
                    let i = next.fetch_add(1, Relaxed);
                    let Some(slot) = slots.get(i) else {
                        return Ok(());
                    };
                    let mut at = 0;
                    renderer.render(&score, i, progress, |x| {
                        slot.write(at, x)?;
                        at += x.len() as u64 / 2;
                        Ok(())
                    })?;
                }
            };
            let all: Vec<_> = (1..threads).map(|_| s.spawn(run)).collect();
            // This thread helps, so small edits start no other.
            let mut done = if threads > 0 { run() } else { Ok(()) };
            for h in all {
                let r = h
                    .join()
                    .unwrap_or_else(|_| Err(anyhow!("Stretch worker stopped")));
                done = done.and(r);
            }
            done
        })?;
        let slot = out.reserve(pad)?;
        let zero = [0f32; 1 << 13];
        for at in (0..pad).step_by(zero.len() / 2) {
            let n = (pad - at).min(zero.len() as u64 / 2) as usize;
            slot.write(at, &zero[..n * 2])?;
        }
        Ok(Arc::new(out.finish()?))
    }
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
        t.media.samples(0, t.media.frames)
    }
    /// Left channel of one clip as played, without its fades.
    fn heard(s: &Session, clip: usize) -> Result<Vec<f32>> {
        let c = &s.tracks[0].lane.clips[clip];
        let x = media(&s.tracks[0])?;
        Ok(x[c.offset as usize * 2..(c.offset + c.len) as usize * 2]
            .chunks_exact(2)
            .inspect(|f| assert!((f[0] + f[1]).abs() < 1e-5))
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
            bpm: 80.into(),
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
            assert!(s.elastic(0, 0, edit.clone()).is_err(), "{edit:?}");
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

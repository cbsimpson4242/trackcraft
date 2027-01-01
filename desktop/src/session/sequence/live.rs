// SPDX-License-Identifier: GPL-3.0-or-later
//! Instrument settings that move along the timeline, and a player for them.
//!
//! `Moving` holds the settings. `Tone` reads them for whoever plays the notes:
//! `Live` below for notes just as they are written, or the engine's own notes
//! for tracks with note effects, operators or groove.
//!
//! `Live` plays a sequence as the arrangement reaches it. The rendered audio
//! cannot follow moving settings, as one bar of it may stand in many places.
//! Everything else is the same sound: with settings that stand still this
//! gives what is in the rendered file. The older instruments are prepared
//! before playback and do not allocate while they run.
//!
//! An instrument of the collection carries its voices on from frame to frame.
//! Where a clip is joined, it first plays what was struck before in silence.
use super::*;
use crate::audio::{
    automation::{tone, tone as tone_of, Line, Tone as Setting, Visit, TICK},
    instruments::{Event, Host, Program, Spot},
    modulation::{
        run::Voiced,
        voices::{Guide, Older, Solo},
    },
};

/// Longest span played at once.
const SPAN: usize = 256;
/// Most voices whose second oscillator is carried from span to span. Others
/// are worked out anew each time.
const CARRIED: usize = 256;

fn frames_of(ms: f32, rate: Rate) -> u64 {
    (ms * rate.f32() / 1000.).round() as u64
}

/// Phase of a second oscillator whose interval moves.
#[derive(Clone, Copy)]
pub(crate) struct Second {
    /// Next frame of the note, counted as its attack is.
    pub next: u64,
    /// Phase at the start of the current tick, for the main phase `from`.
    pub base: f64,
    pub from: f64,
    pub rate: f64,
}
impl Second {
    /// Take up a new rate where a tick of the timeline begins.
    #[inline(always)]
    pub fn turn(&mut self, frame: i64, rate: f64, phase: impl FnOnce() -> f64) {
        if frame.rem_euclid(TICK as i64) == 0 {
            let now = phase();
            self.base += (now - self.from) * self.rate;
            (self.from, self.rate) = (now, rate);
        }
    }
}

/// One moving setting of an instrument of the collection.
struct Dial {
    line: Line,
    spot: Spot,
    /// Its value in each tick of a span, and the last of them.
    values: [f32; SPAN / TICK as usize + 2],
    now: f32,
}

/// The settings of a built-in instrument as curves on the timeline.
pub(crate) struct Moving {
    rate: Rate,
    /// In the order of `Setting`.
    tones: [Line; 5],
    /// Second sine and phase modulation on each frame from `start`.
    values: [[f32; 2]; SPAN],
    /// Interval ratio on each frame.
    rates: [f64; SPAN],
    start: u64,
    /// Settings of the collection instead. They change on ticks of the
    /// performance, wherever a block begins.
    dials: Vec<Dial>,
    /// The settings are those of an instrument of the collection.
    collected: bool,
    shift: u64,
    next: Option<u64>,
    /// Modulators that every voice works out for itself.
    voiced: Option<Voiced>,
    /// The same for the older instruments, and their settings as shares of
    /// their ranges.
    older: Option<Older>,
    norms: Box<[[f32; 3]; SPAN]>,
}
/// The settings of an older instrument as one of its voices has them, over
/// the frames that `Moving::begin` was given.
pub(crate) struct Alone {
    values: [[f32; 2]; SPAN],
    rates: [f64; SPAN],
    start: i64,
}
impl Alone {
    pub fn new() -> Self {
        Self {
            values: [[0.; 2]; SPAN],
            rates: [1.; SPAN],
            start: 0,
        }
    }
    #[inline(always)]
    pub fn here(&self, frame: i64) -> ([f32; 2], f64) {
        let i = (frame - self.start) as usize;
        (self.values[i], self.rates[i])
    }
}
impl Moving {
    pub fn older(&self) -> Option<&Older> {
        self.older.as_ref()
    }
    /// Work out the settings of one note for frames `from..to` of a clock that
    /// is `ahead` of the performance. Takes its attack where it is struck, and
    /// its release where its key comes up.
    #[allow(clippy::too_many_arguments)]
    pub fn alone(
        &self,
        note: &mut Solo,
        s: &mut Strike,
        tone: &Tone,
        (from, to): (u64, u64),
        ahead: i64,
        out: &mut Alone,
    ) {
        let Some(older) = &self.older else { return };
        out.start = self.start as i64;
        let mut clock = s.start.max(from);
        while clock < to {
            let frame = clock as i64 - ahead;
            let (fresh, held) = (note.fresh(), note.holds());
            let gate = s.gate.saturating_sub(s.start);
            let goal = older.look(note, frame, clock - s.start, gate);
            if fresh {
                note.at = goal;
                tone.onset_by(s, &goal);
            }
            if fresh || held && !note.holds() {
                tone.gate_by(s, &goal);
            }
            // In a straight line up to the end of this tick.
            let left = TICK as i64 - frame.rem_euclid(TICK as i64);
            let mut end = (clock + left as u64).min(to);
            if s.gate > clock {
                end = end.min(s.gate);
            }
            let step: [f32; 5] = std::array::from_fn(|i| (goal[i] - note.at[i]) / left as f32);
            for clock in clock..end {
                for (x, d) in note.at.iter_mut().zip(step) {
                    *x += d;
                }
                let i = (clock - from) as usize;
                let [mix, fm, interval] = self.norms[i];
                let moved = |t: Setting, norm: f32| {
                    tone_of(t, (norm + note.at[t as usize]).clamp(0., 1.)) as f32
                };
                out.values[i] = [
                    moved(Setting::SecondSine, mix),
                    moved(Setting::PhaseMod, fm) * 100.,
                ];
                let interval = (interval + goal[Setting::Interval as usize]).clamp(0., 1.);
                out.rates[i] = (tone_of(Setting::Interval, interval) / 12.).xexp2();
            }
            clock = end;
        }
    }
    /// Longest release a curve can ask for, in frames.
    pub fn longest_release(rate: Rate) -> u64 {
        rate.u64() * 5
    }
    pub fn new(tones: [Line; 5], rate: Rate) -> Self {
        Self {
            rate,
            tones,
            values: [[0.; 2]; SPAN],
            rates: [1.; SPAN],
            start: 0,
            dials: vec![],
            collected: false,
            shift: 0,
            next: None,
            voiced: None,
            older: None,
            norms: Box::new([[0.; 3]; SPAN]),
        }
    }
    pub(crate) fn sway(&mut self, voiced: Option<Voiced>) {
        let older = voiced.as_ref().filter(|_| !self.collected);
        self.older = older.and_then(Older::new);
        self.voiced = voiced;
    }
    /// What a host of the collection needs for its voices. Its clock is this
    /// much ahead of the performance.
    pub(crate) fn guide(&self, program: &Program, ahead: i64) -> Option<Box<Guide>> {
        Guide::new(self.voiced.as_ref()?, program, ahead)
    }
    /// Whether voices would still move the same way with it.
    pub(crate) fn serves(&self, guide: &Guide) -> bool {
        self.voiced.as_ref().is_some_and(|v| guide.serves(v))
    }
    /// For an instrument of the collection.
    pub fn dials(lines: Vec<(Line, Spot)>, rate: Rate) -> Self {
        let rest = |t| Line::fixed(crate::audio::automation::Param::Instrument(t), 0., rate);
        let tones = [
            rest(Setting::Attack),
            rest(Setting::Release),
            rest(Setting::SecondSine),
            rest(Setting::Interval),
            rest(Setting::PhaseMod),
        ];
        let mut out = Self::new(tones, rate);
        let dial = |(line, spot): (Line, Spot)| Dial {
            line,
            spot,
            values: [0.; SPAN / TICK as usize + 2],
            now: 0.,
        };
        out.collected = true;
        out.dials = lines.into_iter().map(dial).collect();
        out
    }
    pub fn spots(&self) -> Vec<Spot> {
        self.dials.iter().map(|d| d.spot).collect()
    }
    pub fn visit(&mut self, f: Visit) {
        if !self.collected {
            self.tones.iter_mut().for_each(f);
        } else {
            self.dials.iter_mut().for_each(|d| f(&mut d.line));
        }
    }
    /// Go on from what another one was doing.
    pub fn follow(&mut self, old: &mut Self) {
        old.visit(&mut |old| {
            self.visit(&mut |new| {
                if new.param == old.param {
                    new.follow(old);
                }
            })
        });
    }
    /// How far the span that `begin` was given had gone into its first tick.
    fn phase(&self) -> usize {
        ((self.start + self.shift) % TICK) as usize
    }
    /// Turn a program to where its settings are `i` frames into the span.
    pub fn turn(&self, p: &mut Program, i: usize) {
        let k = (self.phase() + i) / TICK as usize;
        p.turn(self.dials.iter().map(|d| (d.spot, d.values[k])));
    }
    /// The same for any timeline frame.
    pub fn turn_at(&self, p: &mut Program, frame: i64) {
        let past = (frame + self.shift as i64).rem_euclid(TICK as i64);
        let all = self.dials.iter();
        p.turn(all.map(|d| (d.spot, d.line.aim(frame - past))));
    }
    /// The frame of the span where settings change next.
    pub fn change(&self, i: usize) -> usize {
        if self.dials.is_empty() {
            return usize::MAX;
        }
        let tick = TICK as usize;
        (self.phase() + i) / tick * tick + tick - self.phase()
    }
    fn plain(&self, t: Setting, (frame, known): (i64, i64), by: &[f32; 5]) -> f32 {
        let norm = self.tones[t as usize].aim_since(frame, known) + by[t as usize];
        tone(t, norm.clamp(0., 1.)) as f32
    }
    fn ratio(&self, frame: i64) -> f64 {
        let frame = frame.div_euclid(TICK as i64) * TICK as i64 + TICK as i64 - 1;
        let line = &self.tones[Setting::Interval as usize];
        (tone(Setting::Interval, line.aim(frame)) / 12.).xexp2()
    }
    /// Attack in frames and the decay of drums for a note struck here, whose
    /// own modulators move them `by` so much.
    pub fn onset(&self, frame: i64, by: &[f32; 5]) -> (f32, f32) {
        let attack = self.plain(Setting::Attack, (frame, frame), by);
        let attack = frames_of(attack, self.rate).max(self.rate.long(48));
        let stretch = self.plain(Setting::Release, (frame, frame), by) / 40.;
        (attack as f32, stretch.clamp(0.25, 4.))
    }
    /// Release in frames for a key that comes up here, as far as modulation is
    /// `known`.
    pub fn release(&self, frame: i64, known: i64, by: &[f32; 5]) -> u64 {
        let release = self.plain(Setting::Release, (frame, known), by);
        frames_of(release, self.rate).max(self.rate.long(240))
    }
    /// Modulators move these settings, so that they are only known once a
    /// block is about to be played.
    pub fn swayed(&self) -> bool {
        self.tones.iter().any(Line::sways)
    }
    /// The interval moves, so the second oscillator has to be followed.
    pub fn turning(&self) -> bool {
        !self.tones[Setting::Interval as usize].still() || self.older.is_some()
    }
    /// Second sine and phase modulation, and the interval's ratio, at one of
    /// the frames given to `begin`.
    #[inline(always)]
    pub fn here(&self, frame: i64) -> ([f32; 2], f64) {
        let i = (frame - self.start as i64) as usize;
        (self.values[i], self.rates[i])
    }
    /// Read the settings for the next frames of the timeline, which the
    /// performance is `shift` ahead of.
    pub fn begin(&mut self, start: u64, shift: u64, frames: usize) {
        (self.start, self.shift) = (start, shift);
        if self.collected {
            let phase = self.phase();
            let on = self.next == Some(start + shift);
            for d in &mut self.dials {
                let ticks = (0..phase + frames).step_by(TICK as usize);
                for (k, i) in ticks.enumerate() {
                    d.now = match i.checked_sub(phase) {
                        Some(i) => d.line.at(start + i as u64),
                        None if on => d.now,
                        None => d.line.aim(start as i64 - phase as i64),
                    };
                    d.values[k] = d.now;
                }
            }
            self.next = Some(start + shift + frames as u64);
            return;
        }
        let mut last = None;
        for i in 0..frames.min(SPAN) {
            let frame = start + i as u64;
            let norms =
                [Setting::SecondSine, Setting::PhaseMod].map(|t| self.tones[t as usize].at(frame));
            let mix = tone(Setting::SecondSine, norms[0]) as f32;
            let fm = tone(Setting::PhaseMod, norms[1]) as f32;
            self.values[i] = [mix, fm * 100.];
            let tick = frame | (TICK - 1);
            let rate = match last {
                Some((t, rate)) if t == tick => rate,
                _ => {
                    let v = self.tones[Setting::Interval as usize].at(tick);
                    (tone(Setting::Interval, v) / 12.).xexp2()
                }
            };
            last = Some((tick, rate));
            self.rates[i] = rate;
            if self.older.is_some() {
                let interval = self.tones[Setting::Interval as usize].at(tick);
                self.norms[i] = [norms[0], norms[1], interval];
            }
        }
    }
    /// Phase of the second oscillator where a note is first met. `place` is
    /// the timeline frame that notes count from.
    pub(super) fn enter(&self, s: &Strike, pitch: &Pitch, place: i64, at: u64) -> Second {
        let onset = place + s.start as i64;
        let mut out = Second {
            next: at,
            base: 0.,
            from: 0.,
            rate: self.ratio(onset),
        };
        // The same ticks that playing up to here would have gone through.
        let mut here = onset;
        loop {
            here = (here.div_euclid(TICK as i64) + 1) * TICK as i64;
            let from = here - place;
            if from >= at as i64 {
                return out;
            }
            let phase = || pitch.time(from as u64 - s.start).1 * pitch.delta;
            out.turn(here, self.ratio(here), phase);
        }
    }
}

/// Places of an instrument of the collection that sound at once: a clip, and
/// ones that are fading out.
const HEADS: usize = 8;
/// Its voices for one place where the notes are being played.
struct Head {
    place: i64,
    /// Source frame, and the next event there.
    next: u64,
    event: usize,
    host: Host,
    heard: bool,
}
struct Band {
    program: Program,
    events: Vec<Event>,
    heads: Vec<Head>,
}
impl Band {
    /// Add source frames from `offset` on. `frame` is where that is in the
    /// span, and frame zero of the source is at `place`.
    fn play(
        &mut self,
        moving: &Moving,
        (key, place): (i64, i64),
        offset: u64,
        frame: usize,
        out: &mut [[f32; 2]],
    ) {
        let here = |h: &Head| h.place == key && h.next == offset;
        let i = self.heads.iter().position(here).unwrap_or_else(|| {
            if self.heads.len() < HEADS {
                self.heads.push(Head {
                    place: key,
                    next: offset,
                    event: 0,
                    host: Host::new(self.program.clone()),
                    heard: true,
                });
            }
            let idle = self.heads.iter().position(|h| !h.heard);
            let i = idle.unwrap_or(self.heads.len() - 1);
            let h = &mut self.heads[i];
            h.host.reset();
            h.place = key;
            h.event = self.events.partition_point(|e| e.at < offset);
            let turn = |p: &mut Program, at: u64| moving.turn_at(p, place + at as i64);
            h.host
                .catch_up(&self.events[..h.event], offset, Some(&turn));
            i
        });
        let h = &mut self.heads[i];
        h.heard = true;
        let mut from = 0;
        while from < out.len() {
            let at = offset + from as u64;
            moving.turn(&mut h.host.program, frame + from);
            while let Some(e) = self.events.get(h.event).filter(|e| e.at <= at) {
                h.host.event(e);
                h.event += 1;
            }
            let next = self.events.get(h.event).map_or(u64::MAX, |e| e.at);
            let to = ((next - offset).min(out.len() as u64) as usize)
                .min(moving.change(frame + from) - frame);
            h.host.render(&mut out[from..to], None);
            from = to;
        }
        h.host.program.finish(out);
        h.next = offset + out.len() as u64;
    }
}

/// Plays the notes of a track as they are written.
pub struct Live {
    rate: Rate,
    /// In order of attack.
    strikes: Vec<Strike>,
    /// The furthest frame any strike up to here can reach.
    reach: Vec<u64>,
    /// Without its notes.
    seq: Sequence,
    voice: Voice,
    source: Vec<f32>,
    total: u64,
    moving: Moving,
    /// Strike, place and phase of voices being carried, and whether they were
    /// heard in this span.
    seconds: Vec<(usize, i64, Second, bool)>,
    /// Plays instead, for an instrument of the collection.
    band: Option<Band>,
}
impl Live {
    /// Places that an instrument of the collection has been ready for so far.
    /// The thread that mixes ahead makes those where a clip needs one more.
    #[cfg(test)]
    pub(crate) fn opened(&self) -> usize {
        self.band.as_ref().map_or(0, |b| b.heads.len())
    }
    pub(crate) fn new(t: &Track, moving: Moving) -> Result<Self> {
        let (mut seq, rate) = (t.sequence()?, moving.rate);
        let band = seq.program(&t.bank, rate, &[])?.map(|program| Band {
            program,
            events: events(&seq, t.lane.swing, rate),
            heads: Vec::with_capacity(HEADS),
        });
        let source = match seq.sample {
            Some(s) => t.media.samples(seq.frames_at(rate), s.len)?,
            None => vec![],
        };
        let total = seq.frames_at(rate);
        let strikes = match &band {
            Some(_) => vec![],
            None => strikes(&seq, t.lane.voice, t.lane.swing, &source, rate)?,
        };
        seq.notes.clear();
        let mut furthest = 0;
        let reach = strikes.iter().map(|s| {
            let stop = match seq.instrument {
                Instrument::Drums => s.start + ringing(s.key, 4., rate),
                _ => s.gate + Moving::longest_release(rate),
            };
            furthest = stop.min(total).max(furthest);
            furthest
        });
        Ok(Self {
            rate,
            reach: reach.collect(),
            strikes,
            seq,
            voice: t.lane.voice,
            source,
            total,
            moving,
            seconds: Vec::with_capacity(CARRIED),
            band,
        })
    }
    pub fn visit(&mut self, f: Visit) {
        self.moving.visit(f);
    }
    pub(crate) fn follow(&mut self, old: &mut Self) {
        self.moving.follow(&mut old.moving);
    }
    /// Read the moving settings for the next frames of the performance, which
    /// is `shift` ahead of the timeline.
    pub fn begin(&mut self, start: u64, shift: u64, frames: usize) {
        self.moving.begin(start - shift, shift, frames);
        self.seconds.retain_mut(|s| std::mem::take(&mut s.3));
        for h in self.band.iter_mut().flat_map(|b| &mut b.heads) {
            h.heard = false;
        }
    }
    /// Add the part of a clip that sounds from performance frame `a` on to
    /// `dst`, with every frame's gain changed on the way. False leaves it to
    /// the rendered file.
    pub fn lay(
        &mut self,
        clip: &Clip,
        a: u64,
        offset: u64,
        dst: &mut [f32],
        shape: impl Fn(u64, f32) -> f32,
    ) -> bool {
        let frames = dst.len() / 2;
        let end = offset + frames as u64;
        let since = (a - self.moving.shift - self.moving.start) as usize;
        if end > self.total || since + frames > SPAN {
            return false;
        }
        // Notes keep their place in the performance when the timeline loops.
        let key = a as i64 - offset as i64;
        let place = key - self.moving.shift as i64;
        let mut out = [[0f32; 2]; SPAN];
        if let Some(band) = &mut self.band {
            let out = &mut out[..frames];
            band.play(&self.moving, (key, place), offset, since, out);
            self.level(clip, offset, out, dst, shape);
            return true;
        }
        let tone = Tone::new(&self.seq, self.voice, &self.source, self.rate);
        let tone = tone.moving(Some(&self.moving), place);
        let out = &mut out[..frames];
        let mut k = self.strikes.partition_point(|s| s.start < end);
        while k > 0 && self.reach[k - 1] > offset {
            k -= 1;
            let mut s = self.strikes[k];
            tone.onset(&mut s);
            tone.gate(&mut s);
            s.stop = s.stop.min(self.total);
            let carried = self.seconds.iter().position(|x| (x.0, x.1) == (k, key));
            let mut second = carried.map(|i| self.seconds[i].2);
            tone.carry(&s, offset, out, &mut second);
            // Only a voice that sounded here has come this far.
            if let Some(x) = second.filter(|x| x.next > offset) {
                match carried {
                    Some(i) => self.seconds[i] = (k, key, x, true),
                    None if self.seconds.len() < CARRIED => {
                        self.seconds.push((k, key, x, true));
                    }
                    None => {}
                }
            }
        }
        for y in &mut *out {
            *y = y.map(|x| tone.bound(x));
        }
        self.level(clip, offset, out, dst, shape);
        true
    }
    /// Add what the notes give to `dst` as the clip shapes it.
    fn level(
        &self,
        clip: &Clip,
        offset: u64,
        out: &[[f32; 2]],
        dst: &mut [f32],
        shape: impl Fn(u64, f32) -> f32,
    ) {
        let [left, right] = clip.level.sides();
        for (i, (pair, y)) in dst.chunks_exact_mut(2).zip(out).enumerate() {
            let at = offset + i as u64;
            let gain = shape(i as u64, tail(&self.seq, at, self.rate) * clip.gain(at));
            pair[0] += y[0] * (gain * left);
            pair[1] += y[1] * (gain * right);
        }
    }
}

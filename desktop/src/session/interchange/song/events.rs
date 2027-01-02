// SPDX-License-Identifier: GPL-3.0-or-later
//! Clips of audio inside a clip, both ways. They are the events of that clip.
use super::*;
use crate::session::{
    elastic::Warp,
    events::{List, Reel, Tag, Turn, LEAD},
    stretch::GLIDE,
};
use std::borrow::Cow;

/// What a clip holds that is a list of further ones.
#[derive(Clone, Debug, Default)]
pub struct Inner {
    /// Level and pan of all of them together. The rest of it is not used.
    pub over: Sound,
    /// At content beats, and not looped.
    pub list: Vec<Piece>,
}

/// The events of a clip as a file holds them: each with the frame of the
/// song's clock that it starts on. Ones that would start before that clock does
/// lose what they have there. Also returns the content frame that stands at the
/// start of the clock. A clip in a slot that repeats something has every round
/// of it, as the loop of a slot is another one.
pub fn placed(c: &Clip, slot: bool) -> (Vec<(usize, Clip, u64)>, i64) {
    let Some(r) = &c.reel else {
        return (vec![], 0);
    };
    let rounds = r.repeat.is_some() && slot;
    let first = match r.repeat {
        Some(t) if !slot => t.from.min(c.offset),
        _ => c.offset,
    };
    let start = if slot { 0 } else { c.start };
    let zero = c.offset as i64 - start.max(c.offset - first) as i64;
    let list = match rounds {
        true => Cow::Owned(unrolled(r, c)),
        false => Cow::Borrowed(r.list()),
    };
    let all = list.iter().enumerate().filter_map(|(k, e)| {
        let e = match zero > 0 {
            true => e.slice(zero as u64, u64::MAX)?,
            false => e.clone(),
        };
        let at = (e.start as i64 - zero) as u64;
        (at + e.len <= MAX_FRAMES).then_some((k, e, at))
    });
    (all.collect(), zero)
}
/// What a clip plays of its events, round after round.
fn unrolled(r: &Reel, c: &Clip) -> Vec<Clip> {
    let mut out = vec![];
    // Full, it stops early.
    let _ = r.each((c.offset, c.offset + c.len), |p| {
        if out.len() == crate::session::events::MAX_EVENTS {
            return Err(());
        }
        out.push(Clip {
            start: p.at,
            offset: p.offset,
            len: p.len,
            ..r.list()[p.event].clone()
        });
        Ok(())
    });
    out
}
/// The level and pan of an event over the media frames where its lines have
/// points, as formats can say them: with straight ways between them.
pub fn lines(e: &Clip) -> [Vec<(u64, f64)>; 2] {
    let line = |param: Param, own: f64, scale: fn(f64) -> f64, both: fn(f64, f64) -> f64| {
        let curve = e.curves.iter().find(|c| c.param == param);
        let Some(points) = curve.map(|c| &c.points).filter(|p| !p.is_empty()) else {
            return vec![];
        };
        let mut out: Vec<(u64, f64)> = vec![];
        let all = straight(points);
        for (i, p) in all.iter().enumerate() {
            out.push((p.at, both(own, scale(p.value.into()))));
            // A step has its value until the frame before the next one.
            if let Some(next) = all.get(i + 1).filter(|n| p.shape == Shape::Hold && n.at > p.at + 1)
            {
                out.push((next.at - 1, both(own, scale(p.value.into()))));
            }
        }
        out
    };
    let gain = line(Param::Gain, e.level.gain.into(), |v| v * 2., |a, b| a * b);
    let pan = line(
        Param::Pan,
        e.level.pan.into(),
        |v| v * 2. - 1.,
        |a, b| (a + b).clamp(-1., 1.),
    );
    let envelope = &e.level.envelope;
    if gain.is_empty() && !envelope.is_empty() {
        let own = f64::from(e.level.gain);
        let all = envelope.iter().map(|p| (p.0, f64::from(p.1) * own));
        return [all.collect(), pan];
    }
    [gain, pan]
}

/// How the content of a clip in a file lies in frames.
struct Ground {
    clock: Clock,
    /// Beat of the clock at content zero.
    beat: f64,
    /// Content frame of ours at frame zero of the clock.
    zero: f64,
}
impl Ground {
    /// Between frames.
    fn at(&self, content: f64) -> f64 {
        self.zero + self.clock.frame(self.beat + content)
    }
}

impl Builder<'_> {
    /// The files that a clip needs.
    pub(super) fn needs(p: &Piece) -> Vec<&str> {
        match &p.body {
            Body::Audio(a) => vec![&a.file],
            Body::Events(e) => e.list.iter().flat_map(Self::needs).collect(),
            Body::Notes(_) => vec![],
        }
    }
    /// A clip with the events that a file lists in it.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn whole(
        &mut self,
        s: &Session,
        desk: &mut Session,
        strip: &Strip,
        job: &Job,
        inner: &Inner,
        files: &[(String, u64, Arc<Media>)],
        known: &mut Vec<(Chart, Clip)>,
        clock: &Clock,
        ours: bool,
    ) -> Result<Option<Clip>> {
        let p = &job.piece;
        let slot = job.slot.is_some();
        let exact = p.exact.as_deref().filter(|x| ours && x.reel.is_some());
        let (lo, hi) = job.window();
        // Content lies on the beats of the song where the clip is, as long as
        // all of it is in the song.
        let early = inner.list.iter().map(|x| x.at).fold(lo, f64::min);
        let ground = Ground {
            clock: clock.clone(),
            beat: match slot || p.at - p.from + early < -1e-9 {
                true => 0.,
                false => p.at - p.from,
            },
            zero: 0.,
        };
        let base = exact.map_or(LEAD, |x| match slot {
            true => x.offset + x.cue().entry.min(x.len - 1),
            false => x.offset,
        });
        let ground = Ground {
            zero: base as f64 - ground.at(p.from),
            ..ground
        };
        let content = |t: f64| ground.at(t);
        let mut c = Clip {
            start: if slot { 0 } else { frame_of(clock, p.at) },
            offset: content(if slot { lo } else { p.from }).round().max(0.) as u64,
            ..Clip::default()
        };
        c.len = match slot {
            true => (content(hi).round() as u64).saturating_sub(c.offset).max(1),
            false => span(clock, p.at, p.len),
        };
        let mut reel = Reel::default();
        if let Some((a, b)) = p.cycle.filter(|_| !slot) {
            let turn = Turn::of(content(a).round() as u64, content(b) - content(a));
            if turn.len >= crate::session::events::LEAST {
                reel.repeat = Some(turn);
            }
        }
        let mut same = exact.is_some_and(|x| {
            let near = |a: u64, b: u64| a.abs_diff(b) <= 1;
            let turns = x.reel.as_ref().and_then(|r| r.repeat);
            let turns = match (turns, reel.repeat) {
                (Some(a), Some(b)) => {
                    near(a.from, b.from) && (a.frames() - b.frames()).abs() < 0.01
                }
                (None, None) => true,
                // Its rounds were written one by one.
                _ => slot && reel.repeat.is_none(),
            };
            turns && near(x.offset, c.offset) && near(x.len, c.len)
        });
        // The very events that were written, if these are still they.
        let held = exact.map(|x| placed(x, slot)).unwrap_or_default();
        same &= held.0.len() == inner.list.len();
        let mut jobs = vec![];
        for x in &inner.list {
            let mut x = x.clone();
            x.at += ground.beat;
            jobs.push(Job {
                piece: x,
                slot: None,
            });
        }
        if same {
            same = jobs.iter().zip(&held.0).all(|(j, h)| alike(j, h, files, clock));
        }
        if let Some(x) = exact.filter(|_| same) {
            reel.clone_from(x.reel.as_ref().context("Missing events")?);
            c.offset = x.offset;
        } else {
            let mut events = vec![];
            for j in &jobs {
                self.progress.step(0)?;
                let Body::Audio(a) = &j.piece.body else {
                    continue;
                };
                let made = self.stretch(desk, j, files, known, clock, None, true)?;
                let Some((mut made, place, start)) = made else {
                    continue;
                };
                let whole = desk.tracks[0].media.frames;
                let media = self.clothe(&mut made, &place, j, a, clock, whole);
                let at = start as f64 + ground.zero;
                if at < 0. {
                    continue;
                }
                events.push(event(made, j, at.round() as u64, media));
            }
            if events.is_empty() {
                self.report
                    .lost(told!("Clip {name:?}, whose audio is missing", name = p.name));
                return Ok(None);
            }
            let most = crate::session::events::MAX_EVENTS;
            if events.len() > most {
                events.truncate(most);
                self.report
                    .lost(told!("Events of clip {name:?} after the first {most}", name = p.name, most));
            }
            reel.set(List::new(events));
        }
        c.reel = Some(Box::new(reel));
        c.silent = p.silent;
        c.comment.clone_from(&p.comment);
        dress(&mut c, job, content, clock, MAX_FRAMES * 2);
        let over = &inner.over;
        c.level.gain = over.gain.clamp(0., level::MAX_GAIN as f64) as f32;
        c.level.pan = over.pan.clamp(-1., 1.) as f32;
        if over.swell.len() > level::MAX_POINTS {
            self.report.lost(told!(
                "Gain points of clip {name:?} after the first {what}",
                name = p.name,
                what = level::MAX_POINTS
            ));
        }
        for (at, v) in &over.swell {
            let at = content(*at).round().max(0.) as u64;
            let v = v.clamp(0., MAX_POINT.into()) as f32;
            let points = &mut c.level.envelope;
            if points.last().is_none_or(|p| p.0 < at) && points.len() < level::MAX_POINTS {
                points.push((at, v));
            }
        }
        c.curves = self.inner(s, strip, p, content);
        if let Some(x) = exact {
            adopt(&mut c, x, MAX_FRAMES * 2, slot);
            if !same {
                c.takes = None;
            }
        }
        Ok(Some(c))
    }
}

/// A clip that lay in another one as an event of it.
fn event(c: Clip, job: &Job, at: u64, media: impl Fn(f64) -> f64) -> Clip {
    let p = &job.piece;
    let mut e = Clip {
        start: at,
        curves: vec![],
        launch: None,
        ..c
    };
    if let Body::Audio(a) = &p.body {
        let line = |param: Param, points: Vec<(u64, f64)>| {
            let mut out: Vec<Point> = vec![];
            for (at, v) in points {
                if out.last().is_none_or(|l| l.at < at) {
                    out.push(Point::new(at, v.clamp(0., 1.) as f32, Shape::Linear));
                }
            }
            (!out.is_empty()).then_some(Curve {
                param,
                label: String::new(),
                points: out,
            })
        };
        // Lines within the range of a curve are one that can be edited.
        let swell = std::mem::take(&mut e.level.envelope);
        if swell.iter().any(|p| p.1 > 2.) {
            e.level.envelope = swell;
        } else {
            let points = swell.iter().map(|p| (p.0, f64::from(p.1) / 2.));
            e.curves.extend(line(Param::Gain, points.collect()));
        }
        let points = a.sweep.iter().map(|p| (media(p.0).round() as u64, (p.1 + 1.) / 2.));
        if let Some(c) = line(Param::Pan, points.collect()) {
            // The line has all of it.
            e.level.pan = 0.;
            e.curves.push(c);
        }
    }
    let name = p.name.chars().filter(|c| !c.is_control()).take(80);
    e.tag = Some(Box::new(Tag {
        name: name.collect(),
        color: p.color,
        ..Tag::default()
    }));
    e.silent = p.silent;
    e.comment.clear();
    e
}

/// Whether a clip inside another one is the event that was written.
fn alike(
    job: &Job,
    (_, e, at): &(usize, Clip, u64),
    files: &[(String, u64, Arc<Media>)],
    clock: &Clock,
) -> bool {
    let p = &job.piece;
    let Body::Audio(a) = &p.body else {
        return false;
    };
    let Some((_, base, media)) = files.iter().find(|f| f.0 == a.file) else {
        return false;
    };
    let Some(l) = lie(job, a, clock, *base, media.frames) else {
        return false;
    };
    let near = |a: u64, b: u64| a.abs_diff(b) <= 2;
    let long = |c: &Chart| c.anchors[c.anchors.len() - 1].1;
    let warp = e.elastic.as_ref().filter(|w| !w.reversed());
    let sound = match (&l.chart, warp) {
        (Some(chart), Some(w)) => {
            // A line of the pitch has all of it.
            let cents = match w.glide() {
                [] => chart.cents,
                _ => w.cents(),
            };
            let chart = Chart {
                cents,
                ..chart.clone()
            };
            follows(w, Some(e), &chart)
        }
        (None, None) => near(l.clip.offset, e.offset),
        _ => false,
    };
    let close = |a: f64, b: f64| (a - b).abs() <= 1e-4 * b.abs().max(1.);
    let [gain, pan] = lines(e);
    let ends = |seen: &[(f64, f64)], own: &[(u64, f64)], still: f64, value: f64| match own {
        [] => seen.is_empty() && close(still, value),
        // One value throughout is no line in a file.
        _ if own.iter().all(|p| p.1 == own[0].1) => close(still, own[0].1),
        _ => {
            seen.len() == own.len() && seen.iter().zip(own).all(|(a, b)| close(a.1, b.1))
        }
    };
    let fade = |f: Option<(u64, u64)>| {
        let shown = f.map(|(a, b)| (a.max(e.offset), b.min(e.offset + e.len)));
        shown.map_or(0, |(a, b)| b.saturating_sub(a))
    };
    let frames = |at: f64, beats: f64| (clock.frame(at + beats) - clock.frame(at)).round() as u64;
    let t = e.tag.as_deref().cloned().unwrap_or_default();
    near(l.clip.start, *at)
        && near(l.chart.as_ref().map_or(l.clip.len, long), e.len)
        && sound
        && p.silent == e.silent
        && ends(&a.swell, &gain, a.gain, e.level.gain.into())
        && ends(&a.sweep, &pan, a.pan, e.level.pan.into())
        && near(frames(p.at, p.fades.0), fade(e.fade_in))
        && near(frames(p.at + p.len - p.fades.1, p.fades.1), fade(e.fade_out))
        && p.name == t.name
        && p.color == t.color
        && e.elastic.as_ref().is_none_or(|w| {
            // The file has the pitch of a line, if one can be said at all.
            let curve = curve_of_pitch(w);
            w.reversed() || curve.is_empty() || a.bend.len() == curve.len()
        })
}
/// Points of a pitch curve as source frames and cents.
pub fn curve_of_pitch(w: &Warp) -> Vec<(u64, f64)> {
    let own = f64::from(w.cents());
    let mut out: Vec<(u64, f64)> = vec![];
    let all = straight(w.glide());
    for (i, p) in all.iter().enumerate() {
        let cents = own + (f64::from(p.value) * 2. - 1.) * GLIDE;
        out.push((p.at, cents));
        if let Some(n) = all.get(i + 1).filter(|n| p.shape == Shape::Hold && n.at > p.at + 1) {
            out.push((n.at - 1, cents));
        }
    }
    out
}

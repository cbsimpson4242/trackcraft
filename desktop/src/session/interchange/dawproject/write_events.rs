// SPDX-License-Identifier: GPL-3.0-or-later
//! Clips with events as clips that hold further ones.
use super::*;
use crate::session::interchange::song::events::{lines, placed};

impl Export<'_> {
    pub(super) fn clip_of_events(&mut self, i: usize, c: &Clip, slot: bool) -> Result<()> {
        let name = self.s.tracks[i].lane.name.clone();
        let Some(reel) = &c.reel else { return Ok(()) };
        let (events, zero) = placed(c, slot);
        let clock = self.clock.clone();
        let cue = c.cue();
        let entry = if slot { cue.entry.min(c.len - 1) } else { 0 };
        let place = |content: f64| clock.beat(content - zero as f64);
        let start = if slot { 0 } else { c.start + entry };
        let beats = |from: u64, len: u64| {
            clock.beat((from + len) as f64) - clock.beat(from as f64)
        };
        // Times inside count from the start of the song, or of the slot.
        let first = (c.offset as i64 - zero) as u64;
        self.xml
            .start("Clip")
            .number("time", if slot { 0. } else { clock.beat(start as f64) })
            .number(
                "duration",
                match slot {
                    true => beats(first + entry, c.len - entry),
                    false => beats(start, c.len),
                },
            )
            .attr("contentTimeUnit", "beats")
            .number("playStart", place((c.offset + entry) as f64));
        if slot {
            self.xml
                .number("playStop", place((c.offset + c.len) as f64));
            if cue.looped {
                let (a, b) = c.loop_range();
                self.xml
                    .number("loopStart", place((c.offset + a) as f64))
                    .number("loopEnd", place((c.offset + b) as f64));
            }
        } else if let Some(t) = reel.repeat {
            self.xml
                .number("loopStart", place(t.from as f64))
                .number("loopEnd", place(t.from as f64 + t.frames()));
        }
        let shown = |f: Option<(u64, u64)>| {
            f.map(|(a, b)| (a.max(c.offset), b.min(c.offset + c.len)))
                .filter(|(a, b)| a < b)
        };
        let fade = |f: Option<(u64, u64)>| {
            shown(f).map_or(0., |(a, b)| match slot {
                true => place(b as f64) - place(a as f64),
                false => beats(c.start + a - c.offset, b - a),
            })
        };
        let (up, down) = (fade(c.fade_in), fade(c.fade_out));
        if up > 0. || down > 0. {
            self.xml
                .attr("fadeTimeUnit", "beats")
                .number("fadeInTime", up)
                .number("fadeOutTime", down);
        }
        self.dress(c);
        if c.level.shape != Default::default() && (up > 0. || down > 0.) {
            self.report
                .rough("Curved fades are written with their length only");
        }
        let mut own: Vec<Expression> = vec![];
        let gain = f64::from(c.level.gain);
        if !c.level.envelope.is_empty() {
            let points = c.level.envelope.iter();
            let points = points.map(|p| (place(p.0 as f64), f64::from(p.1) * gain));
            own.push(("gain", "linear", points.collect()));
        } else if c.level.gain != 1. {
            own.push(("gain", "linear", vec![(place(c.offset as f64), gain)]));
        }
        if c.level.pan != 0. {
            let pan = (f64::from(c.level.pan) + 1.) / 2.;
            own.push(("pan", "normalized", vec![(place(c.offset as f64), pan)]));
        }
        let curves: Vec<_> = c.curves.iter().filter(|c| !c.points.is_empty()).collect();
        let nested = !own.is_empty() || !curves.is_empty();
        if nested {
            let id = self.id();
            self.xml.start("Lanes").attr("id", id);
        }
        let id = self.id();
        self.xml
            .start("Clips")
            .attr("id", id)
            .attr("timeUnit", "beats");
        for (_, e, at) in &events {
            self.stretch(i, e, Some(*at), false)?;
        }
        self.xml.end();
        own.into_iter().for_each(|l| self.shade(l));
        for x in curves {
            let Some(target) = self.tracks[i].param(&x.param).map(String::from) else {
                self.report.lost(told!(
                    "Automation in a clip on {name:?} of {label:?}, which is no longer there",
                    name,
                    label = x.label
                ));
                continue;
            };
            let points: Vec<_> = crate::session::interchange::song::straight(&x.points)
                .iter()
                .map(|p| (place(p.at as f64), f64::from(p.value), p.shape))
                .collect();
            self.points(&x.param, &target, &points);
        }
        if nested {
            self.xml.end();
        }
        self.xml.end();
        // What other programs make of it.
        let list = reel.list();
        let mut end = 0;
        let mut over = false;
        for e in list {
            over |= e.start < end;
            end = end.max(e.end());
        }
        if over {
            self.report.rough(told!(
                "Events in clips on {name:?} lie on each other. Other programs may only play the \
                 upper one, without the crossfade",
                name));
        }
        if list.iter().any(|e| e.elastic.as_ref().is_some_and(shaped)) {
            self.report.rough(told!(
                "Shifted formants of events on {name:?} are kept for TrackCraft. Export audio to \
                 have them elsewhere",
                name));
        }
        if list.iter().any(|e| e.elastic.as_ref().is_some_and(|w| !w.curves().is_empty())) {
            self.report.rough(told!(
                "Settings of the stretching that move over events on {name:?} are kept for \
                 TrackCraft. Export audio to have them elsewhere",
                name));
        }
        if reel.acting() {
            self.report.rough(told!(
                "Chance, repeats and conditions of events on {name:?} are kept for TrackCraft. \
                 Other programs play each of these events once, every time. Write out what the \
                 operators do to have it elsewhere",
                name));
        }
        if reel.link != 0 {
            self.report.rough(told!(
                "Linked clips on {name:?} are linked in TrackCraft. For other programs each is a \
                 clip of its own",
                name));
        }
        Ok(())
    }
    /// The level and pan of an event, which may have lines for them.
    pub(super) fn event_lines(&self, e: &Clip, place: &dyn Fn(f64) -> f64) -> Vec<Expression> {
        let mut out: Vec<Expression> = vec![];
        let first = place(e.offset as f64);
        let [gain, pan] = lines(e);
        let line = |points: &[(u64, f64)], scale: fn(f64) -> f64| -> Vec<(f64, f64)> {
            let all = points.iter();
            all.map(|p| (place(p.0 as f64), scale(p.1))).collect()
        };
        if !gain.is_empty() {
            out.push(("gain", "linear", line(&gain, |v| v)));
        } else if e.level.gain != 1. {
            out.push(("gain", "linear", vec![(first, e.level.gain.into())]));
        }
        let side: fn(f64) -> f64 = |v| (v + 1.) / 2.;
        if !pan.is_empty() {
            out.push(("pan", "normalized", line(&pan, side)));
        } else if e.level.pan != 0. {
            out.push(("pan", "normalized", vec![(first, side(e.level.pan.into()))]));
        }
        out
    }
}
fn shaped(w: &Warp) -> bool {
    w.formant() != 0 || !w.throat().is_empty()
}

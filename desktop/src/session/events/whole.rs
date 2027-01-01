// SPDX-License-Identifier: GPL-3.0-or-later
//! Stretch, pitch and direction of a whole clip with events: all of them
//! change alike and keep their places in it.
use super::*;
use crate::session::{
    elastic::{Edit, Warp},
    stretch::Progress,
};

impl Clip {
    /// Put everything that names content frames, except for its offset and its
    /// events, somewhere else. `place` never falls.
    pub(super) fn reframe(&mut self, place: &dyn Fn(u64) -> u64) {
        let pair = |f: Option<(u64, u64)>| {
            f.map(|f| (place(f.0), place(f.1)))
                .filter(|f| f.0 < f.1)
        };
        (self.fade_in, self.fade_out) = (pair(self.fade_in), pair(self.fade_out));
        self.brace = pair(self.brace);
        self.tail = self.tail.map(place);
        if let Some(t) = &mut self.turn {
            let from = t.from;
            (t.from, t.to) = (place(t.from), place(t.to));
            t.to = t.to.max(t.from + 1);
            t.hush = t.hush.map(|h| place(from + h).saturating_sub(t.from));
        }
        self.level
            .envelope
            .iter_mut()
            .for_each(|p| p.0 = place(p.0));
        automation::unmet_line(&mut self.level.envelope);
        for c in &mut self.curves {
            c.points.iter_mut().for_each(|p| p.at = place(p.at));
            automation::unmet(&mut c.points);
        }
        if self.launch.is_some() {
            let zero = self.offset;
            let part = |x: u64| place(zero + x).saturating_sub(zero);
            self.set_cue(|cue| {
                let end = cue.loop_start + cue.loop_len;
                let looped = cue.loop_len > 0;
                cue.loop_start = part(cue.loop_start);
                if looped {
                    cue.loop_len = part(end).saturating_sub(cue.loop_start).max(1);
                }
                cue.entry = part(cue.entry);
            });
        }
    }
    /// The same with everything the other way around, between its own ends. A
    /// clip that goes through its loop goes backwards through every round, and
    /// through what it has ahead of that.
    fn turn_around(&mut self) {
        let turn = self.reel.as_ref().and_then(|r| r.repeat);
        if let Some(t) = turn {
            self.rewound(t);
        }
        if let Some(t) = &mut self.turn {
            // Passes go on in their order, from the one that it begins in.
            (t.from, t.to) = (t.from.max(self.offset), self.offset + self.len);
        }
        let sum = 2 * self.offset + self.len;
        let turn = turn.filter(|t| self.offset + self.len > t.end());
        let round = turn.map(|t| (self.offset.min(t.from), t.end()));
        let (first, end) = round.unwrap_or((self.offset, self.offset + self.len));
        let inner = |x: u64| (first + end).saturating_sub(x);
        let other = |x: u64| sum.saturating_sub(x);
        let pair = |f: Option<(u64, u64)>| {
            f.map(|f| (other(f.1), other(f.0)))
                .filter(|f| f.0 < f.1)
        };
        (self.fade_in, self.fade_out) = (pair(self.fade_out), pair(self.fade_in));
        self.level.shape = (self.level.shape.1, self.level.shape.0);
        self.brace = pair(self.brace);
        // What rang on comes first now.
        self.tail = None;
        let line = &mut self.level.envelope;
        line.iter_mut().for_each(|p| p.0 = other(p.0));
        line.reverse();
        line.dedup_by_key(|p| p.0);
        if round.is_some() {
            for c in self.curves.iter_mut().filter(|c| !c.points.is_empty()) {
                let own = automation::within(&c.points, (first, end - 1));
                c.points = automation::turned(&own, |x| inner(x + 1));
            }
        } else {
            self.curves = automation::mirror(self, |x| other(x + 1));
        }
        if let Some(r) = &mut self.reel {
            let events = r.list().iter().map(|e| Clip {
                start: inner(e.end()),
                ..e.clone()
            });
            r.list = Some(List::new(events.collect()));
            if let Some(t) = r.repeat.as_mut().filter(|_| round.is_none()) {
                t.from = other(t.end());
            }
        }
    }
}

/// Where the content goes that begins at `starts`, if what follows each of them
/// takes so many times as long. `zero` stays where it is.
fn closed_up(starts: &[(u64, f64)], zero: u64) -> impl Fn(u64) -> u64 {
    // (from, to, how fast from there on)
    let mut line: Vec<(f64, f64, f64)> = vec![];
    for &(at, speed) in starts {
        let to = match line.last() {
            Some(l) => l.1 + (at as f64 - l.0) * l.2,
            None => at as f64,
        };
        match line.last_mut() {
            Some(l) if l.0 == at as f64 => l.2 = speed,
            _ => line.push((at as f64, to, speed)),
        }
    }
    let raw = move |x: u64| {
        let i = line.partition_point(|l| l.0 <= x as f64).max(1) - 1;
        let l = line.get(i).copied().unwrap_or((0., 0., 1.));
        l.1 + (x as f64 - l.0) * l.2
    };
    let by = zero as f64 - raw(zero);
    move |x| (raw(x) + by).round().max(0.) as u64
}

impl Session {
    /// `Session::warped` for a clip with events. Returns the track with all new
    /// audio, and the clip.
    pub(in crate::session) fn warped_whole(
        &self,
        t: &Track,
        c: &Clip,
        edits: &[Edit],
        progress: &Progress,
    ) -> Result<(Track, Clip)> {
        let (mut t, mut c) = (t.clone(), c.clone());
        for edit in edits {
            self.warp_whole(&mut t, &mut c, edit, progress)?;
        }
        ensure!(c.len > 0, "Clip is too short to stretch");
        ensure!(c.start + c.len <= MAX_FRAMES, "Clip exceeds timeline limit");
        let events = c.events().unwrap_or_default();
        ensure!(
            events.iter().all(|e| e.valid_event(t.media.frames)),
            "This would leave an event without audio"
        );
        c.set_link(c.link());
        Ok((t, c))
    }
    fn warp_whole(
        &self,
        t: &mut Track,
        c: &mut Clip,
        edit: &Edit,
        progress: &Progress,
    ) -> Result<()> {
        let old = c.events().unwrap_or_default().to_vec();
        let all: Vec<usize> = (0..old.len()).collect();
        let mut events = old.clone();
        let zero = c.start as i64 - c.offset as i64;
        let (offset, len) = (c.offset, c.len);
        let mut place: Option<Box<dyn Fn(u64) -> u64>> = None;
        match edit {
            Edit::Length(n) => {
                let ratio = *n as f64 / len as f64;
                ensure!(*n > 0 && ratio.is_finite(), "Invalid clip length");
                let to = move |x: u64| {
                    let by = (x as f64 - offset as f64) * ratio;
                    (offset as f64 + by).round().max(0.) as u64
                };
                for k in all {
                    let e = &old[k];
                    let want = to(e.end()) - to(e.start);
                    self.warp_on(t, &mut events, &[k], zero, progress, |_| {
                        Ok(vec![Edit::Length(want)])
                    })?;
                    events[k].start = to(e.start);
                }
                place = Some(Box::new(to));
            }
            Edit::Fit(beats) => {
                ensure!(
                    beats.is_finite() && (0.01..=100_000.).contains(beats),
                    "Choose a length in beats"
                );
                let map = self.sections();
                let (start, beats) = (c.start as f64, *beats);
                let first = tempo::beat(&map, start);
                let beat = move |x: u64| (x as f64 - offset as f64) / len as f64 * beats;
                let to = move |x: u64| {
                    let at = first + beat(x);
                    // Nothing has a tempo ahead of the start of the project.
                    let song = match at >= 0. {
                        true => tempo::place(&map, at),
                        false => at * map[0].bpm.beat(),
                    };
                    (offset as f64 + song - start).round().max(0.) as u64
                };
                for k in all {
                    let e = &old[k];
                    events[k].start = to(e.start);
                    let own = beat(e.end()) - beat(e.start);
                    self.warp_on(t, &mut events, &[k], zero, progress, |_| {
                        Ok(vec![Edit::Fit(own)])
                    })?;
                }
                place = Some(Box::new(to));
            }
            Edit::Reset => {
                let back = |e: &Clip| e.elastic.as_ref().is_some_and(Warp::reversed);
                if !old.is_empty() && old.iter().all(back) {
                    // The order of a clip that was reversed goes back as well.
                    self.warp_on(t, &mut events, &all, zero, progress, |_| {
                        Ok(vec![Edit::Reverse])
                    })?;
                    if let Some(r) = &mut c.reel {
                        r.set(List::new(events));
                    }
                    c.turn_around();
                    return self.warp_whole(t, c, edit, progress);
                }
                self.warp_on(t, &mut events, &all, zero, progress, |_| {
                    Ok(vec![Edit::Reset])
                })?;
                let pace: Vec<(u64, f64)> = old
                    .iter()
                    .zip(&events)
                    .map(|(a, b)| (a.start, b.len as f64 / a.len as f64))
                    .collect();
                let to = closed_up(&pace, offset);
                for (e, old) in events.iter_mut().zip(&old) {
                    e.start = to(old.start);
                }
                place = Some(Box::new(to));
            }
            Edit::Reverse => {
                self.warp_on(t, &mut events, &all, zero, progress, |_| {
                    Ok(vec![Edit::Reverse])
                })?;
            }
            Edit::Pitch(_)
            | Edit::Formant(_)
            | Edit::Mode(_)
            | Edit::Formants(_)
            | Edit::Tail(_)
            | Edit::Fade(_)
            | Edit::Sense(_)
            | Edit::Knob(_) => {
                self.warp_on(t, &mut events, &all, zero, progress, |_| {
                    Ok(vec![edit.clone()])
                })?;
            }
            _ => {
                let [e] = &old[..] else {
                    bail!("Select an event of this clip")
                };
                let exact = (e.start, e.len) == (offset, len);
                self.warp_on(t, &mut events, &[0], zero, progress, |_| {
                    Ok(vec![edit.clone()])
                })?;
                let new = &events[0];
                if (new.start, new.len) != (e.start, e.len) {
                    ensure!(exact, "Select the event of this clip");
                    c.start = (c.start as i64 + new.start as i64 - e.start as i64).max(0) as u64;
                    events[0].start = offset;
                    let (n, m) = (events[0].len, len);
                    let to = move |x: u64| match x <= offset {
                        true => x,
                        false => {
                            let by = (x - offset) as u128 * n as u128 / m as u128;
                            offset + by as u64
                        }
                    };
                    place = Some(Box::new(to));
                }
            }
        }
        if let Some(r) = &mut c.reel {
            r.set(List::new(events));
        }
        if *edit == Edit::Reverse {
            c.turn_around();
        }
        if let Some(to) = place {
            let end = to(offset + len);
            if let Some(turn) = c.reel.as_mut().and_then(|r| r.repeat.as_mut()) {
                let ratio = (end - offset) as f64 / len as f64;
                *turn = Turn::of(to(turn.from), turn.frames() * ratio);
                ensure!(turn.valid(), "This loop would be too short");
            }
            c.reframe(&*to);
            c.len = end - offset;
        }
        let timed = matches!(
            edit,
            Edit::Length(_) | Edit::Fit(_) | Edit::Reverse | Edit::Follow | Edit::Chart(_)
        );
        if let Some(t) = c.takes.as_mut().filter(|t| !t.flat) {
            t.stretched = timed || t.stretched && *edit != Edit::Reset;
        }
        Ok(())
    }
}

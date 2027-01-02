// SPDX-License-Identifier: GPL-3.0-or-later
//! Several clips of a track as one: audio is printed as it sounds ahead of the
//! devices, and notes stay notes. Clips of both kinds that were chosen together
//! become one of audio, for which the notes are printed.
use super::{bounce::Sounded, mixed::Kind, stretch::Progress, *};
use crate::audio::automation;
use std::borrow::Cow;

/// A track with the new clip on it, and what it was made of.
pub struct Joined {
    track: usize,
    base: Track,
    new: Track,
    pub clip: usize,
    /// Notes among them were printed for it.
    pub printed: bool,
    /// All of the new clips: notes and audio become one each.
    #[cfg(test)]
    pub clips: Vec<usize>,
}
impl Joined {
    pub fn track(&self) -> usize {
        self.track
    }
}
/// What is joined.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pieces {
    /// Clips by position. Others that lie between them stay.
    Clips(Vec<usize>),
    /// All that plays between two frames.
    Range(u64, u64),
}
/// Steps of a bent fade as straight lines.
const STEPS: u64 = 32;

impl Session {
    pub fn join(&self, track: usize, what: &Pieces, progress: &Progress) -> Result<Joined> {
        let base = self.tracks.get(track).context("Select a track")?.clone();
        if base.tape.is_some() {
            return self.join_kinds(track, base, what, progress);
        }
        let mut own = vec![];
        let mut rest = vec![];
        // Clips of notes are joined as they are heard: without what others cover.
        let mut shown = Cow::Borrowed(&base);
        let (from, to) = match what {
            Pieces::Clips(all) => {
                let list = || base.lane.clips.iter().enumerate();
                let chosen = list().filter(|(j, c)| all.contains(j) && c.heard());
                let ends: Vec<_> = chosen.map(|(_, c)| (c.start, c.end())).collect();
                let from = ends.iter().map(|x| x.0).min().unwrap_or(0);
                let to = ends.iter().map(|x| x.1).max().unwrap_or(0);
                if base.lane.phrased() {
                    let t = shown.to_mut();
                    t.cut_covered((from, to));
                    // Those between them are heard on top of the new one.
                    for (j, c) in t.lane.clips.iter_mut().enumerate() {
                        if let Some(v) = &mut c.notes {
                            v.over |= !all.contains(&j) && (from..to).contains(&c.start);
                        }
                    }
                }
                for (j, c) in shown.lane.clips.iter().enumerate() {
                    match all.contains(&j) && c.heard() {
                        true => own.push(c.clone()),
                        false => rest.push(c.clone()),
                    }
                }
                let from = own.iter().map(|c| c.start).min();
                let to = own.iter().map(Clip::end).max();
                let span = from.zip(to);
                span.context("Select clips that are not silenced")?
            }
            Pieces::Range(from, to) => {
                ensure!(from < to && *to <= MAX_FRAMES, "Select a range");
                if base.lane.phrased() {
                    shown.to_mut().cut_covered((*from, *to));
                }
                for c in &shown.lane.clips {
                    if !c.heard() {
                        rest.push(c.clone());
                        continue;
                    }
                    rest.extend(c.slice(0, *from));
                    own.extend(c.slice(*from, *to));
                    rest.extend(c.slice(*to, MAX_FRAMES));
                }
                ensure!(!own.is_empty(), "No clips in this range");
                (*from, *to)
            }
        };
        own.sort_by_key(|c| c.start);
        let mut s = self.clone();
        s.tracks[track].lane.clips = own.clone();
        let notes = base.takes_notes();
        let mut made = if notes {
            s.join_along(track, &own, (from, to))?
        } else {
            let printed = s.consolidate(track, (from, to), progress)?;
            let i = printed.clip;
            s.place(printed)?;
            s.tracks[track].lane.clips.swap_remove(i)
        };
        // One name and colour, as long as there is one.
        let cue = own.iter().map(Clip::cue);
        let mut named = cue.filter(|c| !c.name.is_empty() || c.color != 0);
        if let Some(first) = named.next() {
            made.set_cue(|c| (c.name, c.color) = (first.name.clone(), first.color));
        }
        // Comments one below the other, as far as there is room.
        let mut comment = String::new();
        for c in own.iter().filter(|c| !c.comment.is_empty()) {
            let more = match comment.is_empty() {
                true => c.comment.clone(),
                false => format!("{comment}\n{}", c.comment),
            };
            if rest::fits(&more) && c.comment != comment {
                comment = more;
            }
        }
        made.comment = comment;
        made.straight = own.iter().all(|c| c.straight);
        let mut new = s.tracks.swap_remove(track);
        rest.retain(|c| !c.is_blank());
        rest.push(made.clone());
        rest.sort_by_key(|c| c.start);
        let clip = rest.iter().position(|c| *c == made).unwrap_or(0);
        new.lane.clips = rest;
        Ok(Joined {
            track,
            base,
            new,
            clip,
            printed: false,
            #[cfg(test)]
            clips: vec![clip],
        })
    }
    /// The same on a track with notes and audio, where each stays what it is.
    fn join_kinds(
        &self,
        track: usize,
        base: Track,
        what: &Pieces,
        progress: &Progress,
    ) -> Result<Joined> {
        let mut s = self.clone();
        let mut new = base.clone();
        let mut parts = vec![];
        for kind in Kind::ALL {
            let heard = |c: &Clip| base.kind(c) == kind && c.heard();
            let all = base.lane.clips.iter().enumerate().filter(|x| heard(x.1));
            match what {
                Pieces::Clips(some) => {
                    let own = all.filter(|(j, _)| some.contains(j));
                    let own: Vec<usize> = own.map(|(j, _)| base.lane.rank(j)).collect();
                    if own.len() > 1 {
                        parts.push((kind, Pieces::Clips(own)));
                    }
                }
                Pieces::Range(a, b) => {
                    let mut inside = all.filter(|(_, c)| c.start < *b && *a < c.end());
                    if inside.next().is_some() {
                        parts.push((kind, what.clone()));
                    }
                }
            }
        }
        ensure!(
            !parts.is_empty(),
            "Notes and audio do not become one clip. Select several clips of a kind, or bounce them"
        );
        let mut found = vec![];
        for (kind, own) in parts {
            let half = new.half(kind, self.pace())?;
            s.tracks[track] = half.clone();
            let made = s.join(track, &own, progress)?;
            new.weave(kind, &half, made.new);
            found.push((kind, made.clip));
        }
        let place = |x: &(Kind, usize)| new.lane.nth(x.0, x.1);
        let mut clips: Vec<usize> = found.iter().filter_map(place).collect();
        clips.sort_unstable();
        Ok(Joined {
            track,
            base,
            clip: *clips.first().context("Missing clip")?,
            printed: false,
            #[cfg(test)]
            clips,
            new,
        })
    }
    /// Whether these clips of a track are of both kinds, as far as they are
    /// heard. Only sound can be one clip of that.
    pub fn blends(&self, track: usize, clips: &[usize]) -> bool {
        let Some(t) = self.tracks.get(track) else {
            return false;
        };
        let all = clips.iter().filter_map(|j| t.lane.clips.get(*j));
        let mut all = all.filter(|c| c.heard() && !c.is_blank()).map(|c| t.keys(c));
        all.next().is_some_and(|first| all.any(|k| k != first))
    }
    /// Join the clips of a track of which the notes were printed. `self` is the
    /// project that those were printed from.
    pub fn join_sounded(&self, track: usize, by: &Sounded, progress: &Progress) -> Result<Joined> {
        let own = by.clips.iter().filter(|c| c.0 == track).map(|c| c.1);
        let j = by.session.join(track, &Pieces::Clips(own.collect()), progress)?;
        let base = self.tracks.get(track).context("Select a track")?.clone();
        Ok(Joined {
            base,
            printed: true,
            ..j
        })
    }
    /// Put the joined clip in. The track has to be as it was.
    pub fn place_joined(&mut self, j: Joined) -> Result<()> {
        let end = self.course();
        let t = self.tracks.get_mut(j.track);
        let t = t
            .filter(|t| {
                t.lane.clips == j.base.lane.clips
                    && t.lane.sequence == j.base.lane.sequence
                    && t.same_audio(&j.base)
            })
            .context("The track changed meanwhile. Repeat the edit")?;
        (t.media, t.tape) = (j.new.media, j.new.tape);
        t.lane.clips = j.new.lane.clips;
        t.lane.sequence = j.new.lane.sequence;
        t.lane.notes = j.new.lane.notes;
        t.lane.has_appended_audio = j.new.lane.has_appended_audio;
        if j.printed || j.base.lane.clips.iter().any(|c| c.tail.is_some()) {
            // What rings on behind the song still does not count.
            self.keep_course(end)?;
        }
        Ok(())
    }
    /// The same as `join_notes` where the tempo changes. The track of this copy
    /// has nothing but these clips.
    fn join_along(&mut self, track: usize, own: &[Clip], span: (u64, u64)) -> Result<Clip> {
        if !self.winds(track) {
            return self.join_notes(track, own, span);
        }
        self.straight(track, |desk, there| {
            let own = desk.tracks[0].lane.clips.clone();
            let made = desk.join_notes(0, &own, (there(span.0), there(span.1)))?;
            desk.tracks[0].lane.clips = vec![made];
            Ok(())
        })?;
        let made = self.tracks[track].lane.clips.pop();
        let mut made = made.context("No clips in this range")?;
        // Rounding does not reach into what follows.
        made.len = made.len.min((span.1 - made.start).max(1));
        Ok(made)
    }
    /// Write the notes of these clips behind all others of the track, each
    /// where it is played, and return the clip that plays them.
    fn join_notes(&mut self, track: usize, own: &[Clip], (from, to): (u64, u64)) -> Result<Clip> {
        let level = together(own, (from, to))?;
        if self.tracks[track].lane.phrased() {
            return self.join_phrases(track, own, (from, to), level);
        }
        let t = &mut self.tracks[track];
        let (seq, swing) = (t.sequence()?, t.lane.swing);
        let mut notes = vec![];
        for c in own {
            let a = seq.tick_at(c.offset, swing).round() as u32;
            let b = seq.tick_at(c.offset + c.len, swing).round() as u32;
            // The first frame of the clip on the source's timeline.
            let zero = seq.frame(a, swing);
            let place = |tick: u32| {
                let at = (seq.frame(a + tick, swing) - zero) + c.start - from;
                seq.tick_at(at, swing).round() as u32
            };
            for mut n in seq.part(a, b.max(a + 1)) {
                let end = place(n.tick + n.len);
                n.tick = place(n.tick);
                n.len = end.saturating_sub(n.tick).max(1);
                notes.push(n);
            }
        }
        notes.sort_unstable();
        // Two clips over each other may strike the same key at once.
        notes.dedup_by(|b, a| {
            let same = (a.tick, a.key) == (b.tick, b.key);
            if same {
                a.len = a.len.max(b.len);
            }
            same
        });
        let bar = Sequence::new(seq.bpm, 1).frames();
        let bars = (to - from).div_ceil(bar).max(1);
        // A bar may be rounded down by a frame.
        let last = notes.iter().map(|n| n.tick + n.len).max().unwrap_or(0);
        let bars = u32::try_from(bars)?.max(last.div_ceil(BAR));
        let offset = t.extend(bars, notes)?;
        let short = t.source_frames() - offset < to - from;
        let offset = match short {
            true => {
                let more = t.sequence()?;
                ensure!(more.bars < MAX_BARS, "This track holds {MAX_BARS} bars", MAX_BARS);
                t.extend(1, vec![])?;
                offset
            }
            false => offset,
        };
        self.as_one(track, (from, to), offset, level)
    }
    fn as_one(
        &self,
        track: usize,
        (from, to): (u64, u64),
        offset: u64,
        level: level::Level,
    ) -> Result<Clip> {
        let mut clip = Clip {
            start: from,
            offset,
            len: to - from,
            level,
            ..Clip::default()
        };
        for p in &mut clip.level.envelope {
            p.0 = p.0 - from + offset;
        }
        clip.curves = automation::gathered(self, track, (from, to), offset);
        Ok(clip)
    }
    /// The same for clips with phrases: the notes that they play, repeats
    /// written out, become the phrase of the new one.
    fn join_phrases(
        &mut self,
        track: usize,
        own: &[Clip],
        (from, to): (u64, u64),
        level: level::Level,
    ) -> Result<Clip> {
        let t = &self.tracks[track];
        let (mut seq, swing) = (t.sequence()?, t.lane.swing);
        let last = own.iter().max_by_key(|c| c.end());
        let ring = last.is_some_and(Clip::rings);
        let mut notes = vec![];
        for c in own {
            t.each_note(c, c.end(), |x| {
                // Where it lies on the bars of the new clip, whose first tick
                // is where that starts.
                let place = |frame: u64| {
                    let at = seq.tick_at(frame.saturating_sub(from), swing);
                    at.round() as u32
                };
                let (tick, end) = (place(x.start), place(x.end));
                let len = end.saturating_sub(tick).max(1);
                let n = Note {
                    tick,
                    len,
                    ..x.heard(seq.bpm)
                };
                notes.push(n);
            });
        }
        notes.sort_unstable();
        notes.dedup_by(|b, a| {
            let same = (a.tick, a.key) == (b.tick, b.key);
            if same {
                a.len = a.len.max(b.len);
            }
            same
        });
        let bar = Sequence::new(seq.bpm, 1).frames();
        let least = (to - from).div_ceil(bar).max(1);
        let end = notes.iter().map(|n| n.tick + n.len).max().unwrap_or(0);
        let mut bars = u32::try_from(least)?.max(end.div_ceil(BAR));
        // A bar may be rounded down by a frame.
        bars += (Sequence::new(seq.bpm, bars).frames() < to - from) as u32;
        ensure!(bars <= MAX_BARS, "A clip holds {MAX_BARS} bars", MAX_BARS);
        let t = &mut self.tracks[track];
        let p = t.add_phrase(&mut seq, bars, 0, notes)?;
        seq.holds(0)?;
        let offset = seq.frame(p.start(), swing);
        t.retape(seq)?;
        let mut clip = self.as_one(track, (from, to), offset, level)?;
        clip.notes = Some(Box::new(clips::View {
            phrase: p.id,
            ring,
            ..Default::default()
        }));
        Ok(clip)
    }
}

/// What clips do to their level, as one that lasts over all of them. Times of
/// the envelope are frames of the song.
fn together(own: &[Clip], (from, to): (u64, u64)) -> Result<level::Level> {
    let plain = |c: &Clip| {
        c.level.is_default() && c.fade_in.is_none() && c.fade_out.is_none() && c.blend.is_empty()
    };
    let pan = own[0].level.pan;
    ensure!(
        own.iter().all(|c| c.level.pan == pan),
        "These clips are panned differently. Give them one pan, or bounce them"
    );
    let gain = own[0].level.gain;
    let flat = |c: &Clip| {
        let level = level::Level {
            gain: 1.,
            pan: 0.,
            ..c.level.clone()
        };
        plain(&Clip { level, ..c.clone() }) && c.level.gain == gain
    };
    if own.iter().all(flat) {
        return Ok(level::Level {
            gain,
            pan,
            ..Default::default()
        });
    }
    ensure!(
        own.windows(2).all(|w| w[0].end() <= w[1].start),
        "Clips that lie over each other have levels of their own. Bounce them instead"
    );
    let mut all: Vec<(u64, f32)> = vec![];
    for c in own {
        let (a, b) = (c.offset, c.offset + c.len - 1);
        let mut at = vec![a, b];
        for (x, y) in [c.fade_in, c.fade_out].into_iter().flatten() {
            at.extend((0..=STEPS).map(|k| x + (y - x).saturating_sub(1) * k / STEPS));
            at.push(y);
        }
        for e in &c.blend {
            let steps = 0..=8;
            let near = steps.map(|k| e.at + (launcher::BLEND * k / 8) as i64);
            at.extend(near.filter_map(|x| u64::try_from(x).ok()));
        }
        at.extend(c.level.envelope.iter().map(|p| p.0));
        at.retain(|x| (a..=b).contains(x));
        at.sort_unstable();
        at.dedup();
        all.extend(at.iter().map(|&x| (c.start + x - a, c.shade(x))));
    }
    all.dedup_by_key(|p| p.0);
    // Points on a straight line say nothing.
    let mut points: Vec<(u64, f32)> = vec![];
    for p in all {
        while let [.., a, b] = points[..] {
            let t = (b.0 - a.0) as f32 / (p.0 - a.0) as f32;
            if (a.1 + (p.1 - a.1) * t - b.1).abs() > 1e-5 {
                break;
            }
            points.pop();
        }
        points.push(p);
    }
    ensure!(
        points.len() <= level::MAX_POINTS && points.iter().all(|p| (from..to).contains(&p.0)),
        "These clips have too many level changes to join"
    );
    let most = points.iter().fold(0f32, |m, p| m.max(p.1));
    let most = if most > 0. { most } else { 1. };
    points.iter_mut().for_each(|p| p.1 /= most);
    Ok(level::Level {
        gain: most.min(level::MAX_GAIN),
        pan,
        envelope: points,
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::tests::render;

    fn go(s: &Session, track: usize, what: Pieces) -> Result<Session> {
        let mut new = s.clone();
        let j = s.join(track, &what, &Progress::default())?;
        assert!(!new.tracks[track].lane.clips.is_empty());
        let clip = j.clip;
        new.place_joined(j)?;
        assert!(!new.tracks[track].lane.clips[clip].silent);
        Ok(new)
    }
    fn tone() -> Result<Track> {
        create("Tone".into(), |w| {
            for k in 0..96_000 {
                let x = (k as f32 * 0.03).sin() * 0.4;
                w.write_sample(x)?;
                w.write_sample(-x)?;
            }
            Ok(())
        })
    }
    fn cut(start: u64, offset: u64, len: u64) -> Clip {
        Clip {
            start,
            offset,
            len,
            ..Clip::default()
        }
    }
    fn near(a: &[f32], b: &[f32], most: f32) {
        assert_eq!(a.len(), b.len());
        for (i, (x, y)) in a.iter().zip(b).enumerate() {
            assert!((x - y).abs() <= most, "frame {}: {x} for {y}", i / 2);
        }
    }

    #[test]
    fn audio_keeps_its_gaps_fades_and_gains() -> Result<()> {
        let mut t = tone()?;
        let mut clips = vec![
            cut(1_000, 500, 10_000),
            cut(20_000, 0, 8_000),
            cut(28_000, 40_000, 8_000),
            cut(50_000, 7, 5_000),
        ];
        clips[0].fade_in = Some((500, 2_500));
        clips[0].fade_out = Some((9_000, 10_500));
        clips[0].level.shape.1 = level::Fade::Smooth;
        clips[1].level.gain = 0.3;
        clips[1].level.pan = -0.5;
        clips[2].level.envelope = vec![(40_000, 0.2), (44_000, 1.5)];
        t.lane.clips = clips;
        let s = Session {
            tracks: vec![t],
            ..Session::default()
        };
        let before = render(&s)?;
        let new = go(&s, 0, Pieces::Clips(vec![0, 1, 2]))?;
        let l = &new.tracks[0].lane;
        assert_eq!(l.clips.len(), 2);
        assert_eq!((l.clips[0].start, l.clips[0].len), (1_000, 35_000));
        assert_eq!(l.clips[1], s.tracks[0].lane.clips[3]);
        let after = render(&new)?;
        near(&after, &before, 1e-6);
        assert!(after[22_000..40_000].iter().all(|x| *x == 0.));
        // One that lies between and was not chosen stays as it is.
        let new = go(&s, 0, Pieces::Clips(vec![0, 2]))?;
        assert_eq!(new.tracks[0].lane.clips.len(), 3);
        near(&render(&new)?, &before, 1e-6);
        // A range cuts what reaches out of it.
        let new = go(&s, 0, Pieces::Range(5_000, 30_000))?;
        let starts: Vec<_> = new.tracks[0].lane.clips.iter().map(|c| c.start).collect();
        assert_eq!(starts, [1_000, 5_000, 30_000, 50_000]);
        near(&render(&new)?, &before, 1e-6);
        assert!(s
            .join(0, &Pieces::Range(12_000, 19_000), &Progress::default())
            .is_err());
        Ok(())
    }

    fn keys(swing: u8) -> Result<Session> {
        let mut seq = Sequence::new(120, 2);
        seq.release = 5;
        seq.notes = (0..16)
            .map(|k| Note {
                tick: k * STEP * 2 + if k % 3 == 1 { STEP } else { 0 },
                key: 50 + k as u8,
                // The one before bar two is over when that begins.
                len: if k == 7 { STEP / 2 } else { STEP },
                velocity: 60 + k as u8,
                expression: Default::default(),
                ops: Default::default(),
            })
            .collect();
        let mut t = sequence_track("Keys".into(), seq, Voice::Sine, swing, &[])?;
        // Bar two, half a bar of nothing, and the first half of bar one.
        t.lane.clips = vec![cut(0, 96_000, 96_000), cut(144_000, 0, 48_000)];
        Ok(Session {
            tracks: vec![t],
            ..Session::default()
        })
    }
    #[test]
    fn notes_stay_notes_where_they_were_played() -> Result<()> {
        for swing in [0, 40] {
            let s = keys(swing)?;
            let before = render(&s)?;
            let new = go(&s, 0, Pieces::Clips(vec![0, 1]))?;
            let t = &new.tracks[0];
            assert!(t.takes_notes());
            assert_eq!(t.lane.clips.len(), 1);
            let c = &t.lane.clips[0];
            assert_eq!((c.start, c.len, c.offset), (0, 192_000, 192_000));
            assert!(c.level.is_default());
            let seq = t.sequence()?;
            let own: Vec<_> = seq.notes.iter().filter(|n| n.tick >= 2 * BAR).collect();
            assert_eq!(own.len(), 12);
            assert!(own
                .iter()
                .all(|n| !(3 * BAR..3 * BAR + BAR / 2).contains(&n.tick)));
            near(&render(&new)?, &before, 1e-6);
        }
        Ok(())
    }
    #[test]
    fn levels_of_note_clips_become_one_envelope() -> Result<()> {
        let mut s = keys(0)?;
        let clips = &mut s.tracks[0].lane.clips;
        clips[0].level.gain = 6.;
        clips[0].fade_out = Some((180_000, 192_000));
        clips[1].level.gain = 0.5;
        clips[1].fade_in = Some((0, 9_000));
        clips[1].level.shape.0 = level::Fade::Power;
        let before = render(&s)?;
        let new = go(&s, 0, Pieces::Clips(vec![0, 1]))?;
        near(&render(&new)?, &before, 2e-3);
        // Pans cannot be told apart in one clip.
        s.tracks[0].lane.clips[1].level.pan = 0.5;
        let what = Pieces::Clips(vec![0, 1]);
        assert!(s.join(0, &what, &Progress::default()).is_err());
        Ok(())
    }
    #[test]
    fn a_track_that_changed_meanwhile_is_left_alone() -> Result<()> {
        let s = keys(0)?;
        let j = s.join(0, &Pieces::Clips(vec![0, 1]), &Progress::default())?;
        let mut other = s.clone();
        other.tracks[0].lane.clips[0].len -= 1;
        let before = other.tracks[0].lane.clone();
        assert!(other.place_joined(j).is_err());
        assert!(other.tracks[0].lane == before);
        Ok(())
    }
}

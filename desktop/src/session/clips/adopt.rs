// SPDX-License-Identifier: GPL-3.0-or-later
//! Tracks of older projects, whose clips all look at one long sequence.
//!
//! The rule: every clip becomes a clip of notes as it is, in the place where it
//! is, and plays what it played. Nothing is moved on the tape and nothing is
//! rendered again. Clips that look at the same bars were one content already,
//! as an edit in one was heard in the other, so they are linked. A phrase goes
//! from the first bar of such a group to where the next one begins, so notes
//! that no clip shows stay with the clip before them, and those ahead of the
//! first one with that. Bars ahead of it without a note are nobody's. Clips that
//! lie on each other go on sounding together.
//!
//! Splitting at stretches of silence instead would change what note effects,
//! counted repeats and random choices make of the notes, and would leave
//! nothing to hang fades, automation, names and takes on.
use super::{laid::Path, *};

/// Bars of the tape that some clips of an older track look at.
#[derive(Clone, Debug, PartialEq)]
struct Group {
    from: u32,
    to: u32,
    /// Clips by their number among all of the track, with their ticks.
    clips: Vec<(usize, f64, f64)>,
}

/// Which phrases a track of an older project falls into, and the group of each
/// clip.
fn groups(seq: &Sequence, clips: &[&Clip], swing: u8) -> Vec<Group> {
    let bar = BAR as f64;
    let mut all: Vec<Group> = vec![];
    for (i, c) in clips.iter().enumerate().filter(|(_, c)| !c.is_blank() && !c.audio) {
        let path = Path::of(seq, swing, c);
        let (mut a, mut b) = (path.first, path.last);
        if let Some(t) = &c.takes {
            a = a.min(path.axis.whole(t.at, swing));
            b = b.max(path.axis.whole(t.at + t.len, swing));
        }
        let from = ((a / bar + 1e-6).floor() as u32).min(seq.bars - 1);
        let to = ((b / bar - 1e-6).ceil() as u32).clamp(from + 1, seq.bars.max(from + 1));
        all.push(Group {
            from,
            to,
            clips: vec![(i, path.first, path.last)],
        });
    }
    all.sort_by_key(|g| (g.from, g.to));
    let mut out: Vec<Group> = vec![];
    for g in all {
        match out.last_mut() {
            Some(last) if g.from < last.to => {
                last.to = last.to.max(g.to);
                last.clips.extend(g.clips);
            }
            _ => out.push(g),
        }
    }
    // A note that is held from one into the next keeps them together.
    let mut k = 1;
    while k < out.len() {
        let line = out[k].from * BAR;
        let first = seq.notes.partition_point(|n| n.tick < line);
        match seq.notes[..first].iter().any(|n| n.tick + n.len > line) {
            true => {
                let next = out.remove(k);
                let last = &mut out[k - 1];
                last.to = last.to.max(next.to);
                last.clips.extend(next.clips);
            }
            false => k += 1,
        }
    }
    // Hidden notes stay with the group before them, and those ahead of the
    // first one with that.
    let starts: Vec<u32> = out.iter().map(|g| g.from).collect();
    for (k, g) in out.iter_mut().enumerate() {
        if k == 0 {
            let first = seq.notes.first().map_or(g.from, |n| n.tick / BAR);
            g.from = g.from.min(first);
        }
        g.to = starts.get(k + 1).copied().unwrap_or(seq.bars).max(g.to);
    }
    out
}

impl Track {
    /// Keep the notes of an older track in phrases from now on. It sounds as it
    /// did. True if it did not have them before.
    pub fn adopt(&mut self) -> Result<bool> {
        if self.lane.phrased() || !self.takes_notes() {
            return Ok(false);
        }
        let mut seq = self.sequence()?;
        if self.lane.sequence.is_none() {
            // A pattern of one bar sounds the same as a sequence, but for
            // rounding, so what was rendered stays.
            if self.media.frames != seq.frames() {
                let (voice, swing) = (self.lane.voice, self.lane.swing);
                self.media = sequence::rendered(seq.clone(), voice, swing, &[], self.bank.clone())?;
            }
            self.lane.notes.clear();
            self.stale = None;
        }
        let swing = self.lane.swing;
        if self.lane.is_blank() && !seq.notes.is_empty() {
            // Its notes have lost their clips. A muted one keeps them.
            let len = seq.frames();
            self.lane.clips = vec![Clip {
                len,
                silent: true,
                ..Clip::default()
            }];
        }
        let all: Vec<&Clip> = self.lane.all_clips().collect();
        let found = groups(&seq, &all, swing);
        let mut views: Vec<Option<View>> = vec![None; all.len()];
        let mut link = 0;
        for (k, g) in found.iter().enumerate() {
            let id = k as u32 + 1;
            seq.phrases.push(Phrase {
                id,
                at: g.from,
                bars: g.to - g.from,
                base: (g.from * BAR) as i32,
            });
            // Clips that show the same notes are linked, over others if need be.
            let mut clips = g.clips.clone();
            clips.sort_by(|a, b| a.1.total_cmp(&b.1));
            let mut start = 0;
            let mut reach = f64::MIN;
            for i in 0..=clips.len() {
                let apart = clips.get(i).is_none_or(|c| c.1 >= reach - 1e-6);
                if apart {
                    let group = &clips[start..i];
                    if group.len() > 1 {
                        link += 1;
                    }
                    for c in group {
                        views[c.0] = Some(View {
                            phrase: id,
                            link: if group.len() > 1 { link } else { 0 },
                            ..View::default()
                        });
                    }
                    start = i;
                    reach = f64::MIN;
                }
                if let Some(c) = clips.get(i) {
                    reach = reach.max(c.2);
                }
            }
        }
        let mut end = 0;
        let clips = &self.lane.clips;
        let mut order: Vec<usize> = (0..clips.len())
            .filter(|&i| !clips[i].is_blank() && !clips[i].audio)
            .collect();
        order.sort_by_key(|&i| (clips[i].start, i));
        for i in order {
            let c = &clips[i];
            if let Some(v) = &mut views[i] {
                v.over = c.start < end;
            }
            end = end.max(c.end());
        }
        drop(all);
        for (c, v) in self.lane.all_clips_mut().zip(views) {
            c.notes = v.map(Box::new);
        }
        self.lane.sequence = Some(seq);
        Ok(true)
    }
}
impl Session {
    /// Keep the notes of a track in phrases, before something is done to its
    /// clips. Tracks of audio are none of its business.
    pub fn use_phrases(&mut self, track: usize) -> Result<()> {
        let t = self.tracks.get_mut(track).context("Choose a track")?;
        t.adopt()?;
        Ok(())
    }
    /// Keep all notes in phrases, before a project is edited.
    pub fn use_phrases_everywhere(&mut self) -> Result<()> {
        self.tracks
            .iter_mut()
            .try_for_each(|t| t.adopt().map(|_| ()))
    }
    /// This project with all notes in phrases, for work that is planned beside
    /// the program and put into the edited project later.
    pub fn phrased(&self) -> Result<Session> {
        let mut own = self.clone();
        own.use_phrases_everywhere()?;
        Ok(own)
    }
    /// The end of an edit. See `Track::tidy_phrases`.
    pub fn tidy_phrases(&mut self) -> Result<()> {
        self.tracks.iter_mut().try_for_each(Track::tidy_phrases)
    }
}

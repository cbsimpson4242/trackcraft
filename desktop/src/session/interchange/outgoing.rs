// SPDX-License-Identifier: GPL-3.0-or-later
//! What leaves the program one piece at a time, for other programs: a clip, a
//! take, a slice of a sample, the clips of a track in one, a stretch of a track,
//! or a preset.
//!
//! `Session::goods` looks a piece up and takes what it needs of the project, which
//! costs next to nothing. `Goods::pour` then writes the file from its first byte
//! to its last, to a disk or to whatever else takes bytes, and always the same
//! bytes for the same piece. So whoever keeps files can find out whether one is
//! there already without writing it.
//!
//! Audio leaves as it is heard ahead of the devices of its track. Notes leave as
//! a MIDI file that begins where the piece does, with tempo, meter and key.
use super::{
    super::{
        events::Pass,
        mixed::Kind,
        preset::{About, Content, Preset, SUFFIX},
        takes::Place,
        *,
    },
    export::only,
    smf, Report,
};
use stretch::Progress;

/// One thing that can leave, by its place in the project.
#[derive(Clone, Debug, PartialEq)]
pub enum Piece {
    Clip(usize, Place),
    /// One of the takes of a clip, by number.
    Take(usize, Place, usize),
    /// Frames of a sample that the instrument of a track has.
    Slice {
        track: usize,
        sample: usize,
        part: (u64, u64),
        name: String,
    },
    /// All clips of one kind that a track plays, from its first clip of any kind
    /// to the end of the last, so that both kinds of a track fit together.
    Track(usize, Kind),
    /// The same between two frames. The file is exactly so long.
    Span(usize, (u64, u64), Kind),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    /// Fades, gain and stretch are in the audio. Otherwise a clip is the part of
    /// its recording that it shows, as it was recorded.
    pub printed: bool,
    /// Notes are written as the note effects of the track play them.
    pub effects: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Sound,
    Notes,
    Preset,
}
enum Body {
    Bytes(Vec<u8>),
    /// Frames of a recording as they are.
    Plain(Arc<Media>, (u64, u64)),
    /// Clips as they are heard between two frames.
    Mixed(Arc<Media>, Vec<Clip>, (u64, u64)),
    Preset(Box<Preset>),
}
/// A piece that is ready to be written.
pub struct Goods {
    pub sort: Sort,
    /// Where it is from: the name of the track, and the one of the clip, the take
    /// or the slice if it has one.
    pub track: String,
    pub name: String,
    /// Of the track as the mixer counts, from one. Zero for a preset.
    pub number: usize,
    /// That of the project, for audio.
    rate: Rate,
    body: Body,
}
const BLOCK: usize = 1 << 14;

impl Goods {
    pub fn preset(name: &str, content: &Content) -> Result<Self> {
        Ok(Self {
            sort: Sort::Preset,
            track: String::new(),
            name: name.into(),
            number: 0,
            rate: Rate::FILE,
            body: Body::Preset(Box::new(Preset::new(About::named(name), content)?)),
        })
    }
    pub fn ending(&self) -> &'static str {
        match self.sort {
            Sort::Sound => "wav",
            Sort::Notes => "mid",
            Sort::Preset => SUFFIX,
        }
    }
    /// Frames of audio, which is what takes time.
    pub fn frames(&self) -> u64 {
        match &self.body {
            Body::Plain(_, (a, b)) | Body::Mixed(_, _, (a, b)) => {
                self.rate.long(*b) - self.rate.long(*a)
            }
            _ => 0,
        }
    }
    /// How long the file is, if that is known without writing it.
    pub fn size(&self) -> Option<u64> {
        match &self.body {
            Body::Bytes(b) => Some(b.len() as u64),
            Body::Preset(_) => None,
            _ => {
                let head = wave::head_at(self.rate, self.frames()).ok()?;
                Some(head.len() as u64 + self.frames() * 8)
            }
        }
    }
    /// Write all of it. Counts its frames in `progress`, and ends early if that
    /// is cancelled.
    pub fn pour(&self, out: &mut impl Write, progress: &Progress) -> Result<()> {
        let (media, clips, (from, to)) = match &self.body {
            Body::Bytes(b) => return Ok(out.write_all(b)?),
            Body::Preset(p) => return p.write_to(out),
            Body::Plain(media, span) => (media, None, *span),
            Body::Mixed(media, clips, span) => (media, Some(clips), *span),
        };
        let clips = clips.map(|all| match self.rate {
            Rate::FILE => all.clone(),
            rate => cast::clips_at(all, rate),
        });
        let (from, to) = (self.rate.long(from), self.rate.long(to));
        let mut reader = media.reader_at(self.rate)?;
        out.write_all(&wave::head_at(self.rate, to - from)?)?;
        let mut block = vec![0f32; BLOCK * 2];
        let mut scratch = block.clone();
        let mut bytes = Vec::with_capacity(BLOCK * 8);
        for a in (from..to).step_by(BLOCK) {
            let b = to.min(a + BLOCK as u64);
            let block = &mut block[..(b - a) as usize * 2];
            match &clips {
                None => reader.read(a, block)?,
                Some(clips) => {
                    block.fill(0.);
                    for c in clips {
                        let (p, q) = (a.max(c.start), b.min(c.end()));
                        if p < q {
                            let part = &mut block[(p - a) as usize * 2..(q - a) as usize * 2];
                            c.mix(&mut reader, c.offset + p - c.start, part, &mut scratch)?;
                        }
                    }
                }
            }
            bytes.clear();
            block.iter().for_each(|x| bytes.extend(x.to_le_bytes()));
            out.write_all(&bytes)?;
            progress.step(b - a)?;
        }
        Ok(())
    }
}

impl Clip {
    /// The frames of the recording that it shows, if it is one part of it and
    /// nothing else.
    fn shown(&self) -> Option<(u64, u64)> {
        let (from, to) = (self.offset, self.offset + self.len);
        if let Some(events) = self.events() {
            if self.loops() {
                return None;
            }
            // Its events lie on a timeline of their own, in frames of the clip.
            let heard = events.iter().filter(|e| e.heard());
            let mut heard = heard.filter_map(|e| e.slice(from, to));
            let one = heard.next()?;
            return match heard.next() {
                None => one.shown(),
                Some(_) => None,
            };
        }
        let Some(w) = self.elastic.as_ref().filter(|w| !w.untouched()) else {
            return Some((from, to));
        };
        let (cache, _) = self.elastic_bounds()?;
        let source = |x: u64| w.media_frame(w.source_at((x - cache) as f64)).round() as u64;
        let (a, b) = (source(from), source(to));
        let (low, high) = w.region();
        // A clip that is turned around shows its recording from behind.
        let part = (a.min(b).max(low), a.max(b).min(high));
        (part.0 < part.1).then_some(part)
    }
}

impl Session {
    /// Look a piece up. What cannot leave says why.
    pub fn goods(&self, piece: &Piece, shape: Shape) -> Result<Goods> {
        const GONE: &str = "This is no longer there";
        let index = match *piece {
            Piece::Clip(t, _) | Piece::Take(t, ..) | Piece::Track(t, _) | Piece::Span(t, ..) => t,
            Piece::Slice { track, .. } => track,
        };
        let t = self.tracks.get(index).context(GONE)?;
        let (name, sort, body) = match piece {
            Piece::Clip(_, p) => {
                let c = t.lane.at_place(*p).filter(|c| !c.is_blank());
                let name = c.context("Select a clip first")?.name().into();
                let c = self.settled(index, *p)?;
                let (sort, body) = match t.kind(&c) {
                    Kind::Notes => (Sort::Notes, self.sung(index, c, shape)?),
                    Kind::Audio => (Sort::Sound, self.sound(index, c, shape)),
                };
                (name, sort, body)
            }
            Piece::Take(_, p, k) => {
                let c = t.lane.at_place(*p).context(GONE)?;
                let all = c.takes.as_deref().context("This clip has no takes")?;
                let take = all.takes.get(*k).context(GONE)?;
                let name = match c.name() {
                    "" => take.name.clone(),
                    n => format!("{n} {}", take.name),
                };
                let (sort, body) = match take.from {
                    Some(from) => {
                        let part = (from, from + take.len);
                        (Sort::Sound, Body::Plain(t.media_of(c).clone(), part))
                    }
                    None => (Sort::Notes, self.sung_take(index, c, all, *k, shape)?),
                };
                (name, sort, body)
            }
            Piece::Slice {
                sample, part, name, ..
            } => {
                let media = t.bank.get(*sample).context(GONE)?;
                let part = (part.0, part.1.min(media.frames));
                ensure!(part.0 < part.1, "There is no audio in this slice");
                (name.clone(), Sort::Sound, Body::Plain(media.clone(), part))
            }
            Piece::Track(_, kind) => {
                let clips = || t.lane.clips.iter().filter(|c| c.heard() && !c.is_blank());
                let from = clips().map(|c| c.start).min();
                let to = clips().map(Clip::end).max();
                let span = from
                    .zip(to)
                    .context("This track has no clips to be heard")?;
                let (sort, body) = self.between(index, *kind, span, shape)?;
                (String::new(), sort, body)
            }
            Piece::Span(_, span, kind) => {
                let (sort, body) = self.between(index, *kind, *span, shape)?;
                (crate::lang::say("Loop").into(), sort, body)
            }
        };
        Ok(Goods {
            sort,
            track: t.lane.name.clone(),
            name,
            number: index + 1,
            rate: self.chosen,
            body,
        })
    }
    /// A clip with all that it was told by chance or by its place written into it.
    fn settled(&self, track: usize, p: Place) -> Result<Clip> {
        let c = self.tracks[track]
            .lane
            .at_place(p)
            .context("Select a clip first")?;
        let sections = self.sections();
        let pass: Option<Pass> = self.pass_of(track, p, &sections);
        let new = pass
            .filter(|_| c.acting())
            .and_then(|p| c.spelled(&p, usize::MAX));
        let mut new = new.unwrap_or_else(|| c.clone());
        // Whoever takes it out wants to hear it.
        (new.silent, new.off) = (false, false);
        Ok(new)
    }
    fn sound(&self, track: usize, c: Clip, shape: Shape) -> Body {
        let media = self.tracks[track].media_of(&c).clone();
        match c.shown().filter(|_| !shape.printed) {
            Some(part) => Body::Plain(media, part),
            None => {
                let span = (c.start, c.end());
                Body::Mixed(media, vec![c], span)
            }
        }
    }
    /// All clips of one kind on a track between two frames.
    fn between(
        &self,
        track: usize,
        kind: Kind,
        (from, to): (u64, u64),
        shape: Shape,
    ) -> Result<(Sort, Body)> {
        ensure!(
            from < to && to <= MAX_FRAMES,
            "Set the ends of the loop first"
        );
        let t = &self.tracks[track];
        if kind == Kind::Audio {
            let heard = self.spelled(t);
            let all = heard.lane.clips.iter();
            let all = all.filter(|c| c.heard() && t.kind(c) == kind);
            let inside: Vec<Clip> = all.filter_map(|c| c.slice(from, to)).collect();
            ensure!(
                !inside.is_empty(),
                "No clips of this track are in the range"
            );
            return Ok((
                Sort::Sound,
                Body::Mixed(t.media_for(kind).clone(), inside, (from, to)),
            ));
        }
        let notes: Vec<Clip> = t.lane.clips.iter().filter(|c| t.keys(c)).cloned().collect();
        let first = notes.first().context("This track has no clips of notes")?;
        let mut one = only(self, track, first.clone())?;
        one.tracks[0].lane.clips = notes;
        Ok((Sort::Notes, self.midi(one, (from, to), shape)?))
    }
    fn sung(&self, track: usize, c: Clip, shape: Shape) -> Result<Body> {
        let span = (c.start, c.end());
        self.midi(only(self, track, c)?, span, shape)
    }
    /// A take of notes, as long as it was played, where the clip has it.
    fn sung_take(
        &self,
        track: usize,
        c: &Clip,
        all: &takes::Takes,
        k: usize,
        shape: Shape,
    ) -> Result<Body> {
        let take = &all.takes[k];
        let begin = (c.start + all.at).saturating_sub(c.offset);
        let mut one = only(self, track, c.clone())?;
        let t = &mut one.tracks[0];
        let mut new = t.append_notes(take.notes.clone(), all.len)?;
        new.start = begin;
        t.lane.clips = vec![new];
        self.midi(one, (begin + take.start, begin + take.end()), shape)
    }
    /// The file holds notes, and plug-ins of their track change them in a way
    /// that is not in it.
    pub fn leaves_plugins_out(&self, piece: &Piece, shape: Shape) -> bool {
        let of = |i: usize| self.tracks.get(i).map(|t| &t.lane);
        let (track, notes) = match piece {
            Piece::Clip(i, p) | Piece::Take(i, p, _) => (*i, of(*i).is_some_and(|l| l.keys_at(*p))),
            Piece::Track(i, k) | Piece::Span(i, _, k) => (*i, *k == Kind::Notes),
            Piece::Slice { track, .. } => (*track, false),
        };
        shape.effects && notes && of(track).is_some_and(|l| l.changed_by_plugins())
    }
    /// The notes of a project with one track between two frames.
    fn midi(&self, mut one: Session, (from, to): (u64, u64), shape: Shape) -> Result<Body> {
        one.tonal = self.tonal.clone();
        // What sounds before and behind is not part of it. Clips that begin
        // together once they are cut must not cover each other in another way.
        let t = &mut one.tracks[0];
        if t.lane.phrased() {
            t.cut_covered((from, to));
        }
        let all = t.lane.clips.iter().filter(|c| c.heard());
        t.lane.clips = all.filter_map(|c| c.slice(from, to)).collect();
        ensure!(
            !t.lane.clips.is_empty(),
            "No clips of this track are in the range"
        );
        if from > 0 {
            one.delete_range((0, from), None)?;
        }
        one.conform()?;
        let title = one.tracks[0].lane.name.clone();
        let mut quiet = Report::default();
        let made = smf::bytes(&one, &title, Some(to - from), shape.effects, &mut quiet);
        Ok(Body::Bytes(made.context("There are no notes in this")?.1))
    }
}

#[cfg(test)]
mod tests;

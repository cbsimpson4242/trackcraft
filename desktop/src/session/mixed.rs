// SPDX-License-Identifier: GPL-3.0-or-later
//! Notes and audio side by side on one track.
//!
//! What a clip holds is a fact of the clip. A track that has notes keeps what
//! they sound like in its media, as ever, and the audio of its clips of audio
//! on a tape beside that, so neither moves when the other is written again.
//! Such a clip says so with `Clip::audio`. A track without notes has only
//! clips of audio, which play its media and say nothing.
//!
//! The rule for the file: a clip with that word needs a tape, which the edit
//! list names in `tapes` and which follows the audio of the tracks. Both are
//! left out as long as no track holds both kinds. Older versions refuse words
//! that they do not know, so they never take one kind for the other, and no
//! mark of its own is needed.
//!
//! Most edits are about clips of one kind. They work on a half: the track with
//! clips of that kind alone, which is what a track was before. `on_half` and
//! `by_kind` put what comes out back beside the others.
use super::{clips::Picks, takes::{Place, Wanted}, *};

/// What a clip holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    Notes,
    Audio,
}
impl Kind {
    pub const ALL: [Self; 2] = [Self::Notes, Self::Audio];
    pub fn other(self) -> Self {
        match self {
            Self::Notes => Self::Audio,
            Self::Audio => Self::Notes,
        }
    }
}

impl Lane {
    /// Whether it has notes of its own, and room for more of them.
    pub fn takes_notes(&self) -> bool {
        !self.printed() && (self.sequence.is_some() || !self.notes.is_empty())
    }
    pub fn kind(&self, c: &Clip) -> Kind {
        match self.takes_notes() && !c.audio {
            true => Kind::Notes,
            false => Kind::Audio,
        }
    }
    /// Whether a clip of this track plays notes.
    pub fn keys(&self, c: &Clip) -> bool {
        self.kind(c) == Kind::Notes
    }
    pub fn kind_at(&self, p: Place) -> Option<Kind> {
        Some(self.kind(self.at_place(p)?))
    }
    pub fn keys_at(&self, p: Place) -> bool {
        self.kind_at(p) == Some(Kind::Notes)
    }
    /// Whether a recording makes clips of this kind here.
    pub fn records(&self, kind: Kind) -> bool {
        match self.record.takes {
            Wanted::Usual => kind == self.usual(),
            Wanted::Notes => kind == Kind::Notes,
            Wanted::Audio => kind == Kind::Audio,
            Wanted::Both => true,
        }
    }
    /// What is meant for this track if nobody says so.
    pub fn usual(&self) -> Kind {
        // Notes that were brought to a track of audio do not change its use.
        let guests = self.mute_keys() && self.all_clips().any(|c| c.audio);
        match self.takes_notes() && !guests {
            true => Kind::Notes,
            false => Kind::Audio,
        }
    }
    /// Whether it has clips of both kinds.
    pub fn mixed(&self) -> bool {
        let real = |kind| {
            let mut all = self.all_clips().filter(|c| !c.is_blank());
            all.any(|c| self.kind(c) == kind)
        };
        self.takes_notes() && real(Kind::Audio) && real(Kind::Notes)
    }
    /// Where a clip stands among those of its kind.
    pub(super) fn rank(&self, j: usize) -> usize {
        let Some(c) = self.clips.get(j) else { return j };
        let kind = self.kind(c);
        let before = self.clips[..j].iter();
        before.filter(|c| self.kind(c) == kind).count()
    }
    /// The place of a clip that is so many of its kind behind the first.
    pub(super) fn nth(&self, kind: Kind, n: usize) -> Option<usize> {
        let all = self.clips.iter().enumerate();
        let mut own = all.filter(|(_, c)| self.kind(c) == kind).map(|c| c.0);
        own.nth(n)
    }
    /// Whether clips here have to skip inserts, for which the mixer has no place.
    pub fn skips(&self) -> bool {
        let has = self.fx != Fx::Dry || self.chain.iter().any(|d| d.enabled && d.fx != Fx::Dry);
        has && self.all_clips().any(|c| c.past)
    }
    /// Nothing has been chosen that would play its notes: they came to a track
    /// that had none. They are silent, but go on to whoever listens to them.
    pub fn mute_keys(&self) -> bool {
        let plain = |s: &Sequence| {
            let fresh = Sequence {
                notes: vec![],
                phrases: vec![],
                fx: Default::default(),
                ..s.clone()
            };
            fresh == Sequence::new(s.bpm, s.bars)
        };
        self.rest.instrument
            && self.instrument().is_none()
            && self.rigged().is_none()
            && self.voice == Voice::Sine
            && self.midi.output.is_none()
            && self.sequence.as_ref().is_some_and(plain)
    }
    /// Whether nothing about it says that it should have notes.
    fn bare(&self) -> bool {
        let fx = self.sequence.as_ref().is_some_and(|s| !s.fx.is_empty());
        self.mute_keys()
            && !fx
            && self.swing == 0
            && self.players.is_empty()
    }
}

impl Track {
    pub fn kind(&self, c: &Clip) -> Kind {
        self.lane.kind(c)
    }
    /// Whether a clip of this track plays notes.
    pub fn keys(&self, c: &Clip) -> bool {
        self.lane.keys(c)
    }
    /// The audio that a clip of this track plays, rendered notes or a tape.
    pub fn media_of(&self, c: &Clip) -> &Arc<Media> {
        self.media_for(self.kind(c))
    }
    /// How far a clip of this track can reach into what it plays.
    pub fn frames_of(&self, c: &Clip) -> u64 {
        match self.keys(c) {
            true => self.source_frames(),
            false => self.media_of(c).frames,
        }
    }
    /// Whether the clip that is so far down the list plays audio.
    pub fn sound_at(&self, j: usize) -> bool {
        self.lane.clips.get(j).is_some_and(|c| !self.keys(c))
    }
    /// Take the clips and the audio of another state of this track, and leave
    /// its settings as they are.
    pub fn take_sound(&mut self, new: Self) {
        (self.media, self.tape) = (new.media, new.tape);
        (self.lane.clips, self.lane.slots) = (new.lane.clips, new.lane.slots);
        self.lane.has_appended_audio = new.lane.has_appended_audio;
    }
    pub fn media_for(&self, kind: Kind) -> &Arc<Media> {
        match (&self.tape, kind) {
            (Some(tape), Kind::Audio) if self.takes_notes() => tape,
            _ => &self.media,
        }
    }
    /// Whether nothing was written for this track since it was like another one.
    pub fn same_audio(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.media, &other.media)
            && match (&self.tape, &other.tape) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (a, b) => a.is_none() && b.is_none(),
            }
    }
    /// Work on its audio as if it had no notes. Whatever `f` adds is there for
    /// clips that follow.
    pub(super) fn on_audio<T>(&mut self, f: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        let mut next = self.clone();
        next.adopt()?;
        let was = next.half(Kind::Audio, next.sequence()?.bpm)?;
        let mut half = was.clone();
        let done = f(&mut half)?;
        next.weave(Kind::Audio, &was, half);
        *self = next;
        Ok(done)
    }
    /// Its clips of audio, however it keeps them. None if there never was one.
    pub fn sounds(&self) -> Option<&Arc<Media>> {
        match self.takes_notes() {
            true => self.tape.as_ref(),
            false => Some(&self.media),
        }
    }
    /// Whether an edit of clips of this kind can go to the track as it is.
    pub(super) fn only(&self, kind: Kind) -> bool {
        self.tape.is_none() && self.takes_notes() == (kind == Kind::Notes)
    }
    /// The track with its clips of one kind alone. Without any there is a
    /// stand-in, as on every track without clips. A track that never had notes
    /// gets a place for them at `bpm`, which nothing plays.
    pub(super) fn half(&self, kind: Kind, bpm: Bpm) -> Result<Self> {
        if self.only(kind) {
            return Ok(self.clone());
        }
        let mut t = self.clone();
        t.tape = None;
        let own = |c: &Clip| self.kind(c) == kind && !c.is_blank();
        let bare = |c: &Clip| Clip {
            audio: false,
            ..c.clone()
        };
        t.lane.clips = self.lane.clips.iter().filter(|c| own(c)).map(bare).collect();
        t.lane.settle_clips();
        // Without slots of its own its clips stand in for them, both kinds.
        let count = self.lane.clips.len().min(launcher::MAX_SCENES);
        let bank = match &self.lane.slots {
            Some(bank) => Some(bank.clone()),
            None => self.tape.as_ref().map(|_| self.lane.stand_ins(count)),
        };
        if let Some(bank) = bank {
            let pick = |c: &Option<Clip>| c.as_ref().filter(|c| own(c)).map(bare);
            t.lane.slots = Some(bank.iter().map(pick).collect());
        }
        let l = &mut t.lane;
        match kind {
            Kind::Audio => {
                (l.sequence, l.has_appended_audio) = (None, true);
                l.notes.clear();
                t.stale = None;
                t.media = match &self.tape {
                    Some(tape) => tape.clone(),
                    None => import_rest()?.media,
                };
            }
            Kind::Notes if self.takes_notes() => {}
            Kind::Notes => {
                let old = l.sequence.take();
                let seq = match old {
                    // Its notes were printed. What played them still can.
                    Some(s) => Sequence {
                        notes: vec![],
                        phrases: vec![],
                        bars: 1,
                        // Its source went along with the notes.
                        sample: None,
                        pads: vec![],
                        instrument: match s.sample {
                            Some(_) => Instrument::Synth,
                            None => s.instrument,
                        },
                        ..s
                    },
                    None => {
                        l.rest.instrument = true;
                        l.voice = Voice::Sine;
                        l.swing = 0;
                        Sequence::new(bpm, 1)
                    }
                };
                (l.has_appended_audio, l.effect_print) = (false, None);
                l.notes.clear();
                t.stale = None;
                t.media =
                    sequence::rendered(seq.clone(), l.voice, l.swing, &[], self.bank.clone())?;
                l.sequence = Some(seq);
            }
        }
        Ok(t)
    }
    /// Its clips of audio alone, without anything that only plays notes.
    pub(super) fn heard_alone(&self, bpm: Bpm) -> Result<Self> {
        let mut t = self.half(Kind::Audio, bpm)?;
        if !self.takes_notes() {
            return Ok(t);
        }
        let l = &mut t.lane;
        if l.instrument().is_some() {
            (l.plugin, l.bypass, l.rest.plugin) = (None, false, false);
        }
        l.rig = l.rig.take().filter(|r| r.kind.beside());
        l.players.clear();
        l.rest.instrument = false;
        l.midi = Default::default();
        t.compact_bank()?;
        Ok(t)
    }
    /// Put a half back that was taken from this track and may have been edited
    /// since. Everything else that it says about the track counts as well.
    pub(super) fn weave(&mut self, kind: Kind, was: &Self, half: Self) {
        if self.only(kind) {
            *self = half;
            return;
        }
        let marked = |mut c: Clip| {
            c.audio = kind == Kind::Audio;
            c
        };
        let base = std::mem::replace(self, half);
        // What is there already, as a track with room for both would say it.
        let there = |c: &Clip| Clip {
            audio: base.kind(c) == Kind::Audio,
            ..c.clone()
        };
        let mine = |c: &Clip| c.audio == (kind == Kind::Audio);
        let old: Vec<Clip> = base.lane.clips.iter().map(there).collect();
        let new = std::mem::take(&mut self.lane.clips);
        self.lane.clips = woven(old, new.into_iter().map(marked).collect(), mine);
        self.lane.settle_clips();
        // A stand-in may know a place that no other one has.
        if let ([now], [was]) = (&mut self.lane.clips[..], &base.lane.clips[..]) {
            if now.is_blank() && was.is_blank() {
                *now = was.clone();
            }
        }
        let new = self.lane.slots.take();
        // Nothing has been put into slots that only stood for clips.
        let standing = base.lane.slots.is_none() && new == was.lane.slots;
        if let Some(new) = new.filter(|_| !standing) {
            let bank = |l: &Lane| match &l.slots {
                Some(bank) => bank.clone(),
                None => l.stand_ins(new.len()),
            };
            let (old, before) = (bank(&base.lane), bank(&was.lane));
            let count = new.len().max(old.len());
            let mut new = new.into_iter();
            let merged = (0..count).map(|k| {
                let now = new.next().flatten();
                match now == before.get(k).cloned().flatten() {
                    true => old.get(k).cloned().flatten().map(|c| there(&c)),
                    false => now.map(marked),
                }
            });
            self.lane.slots = Some(merged.collect());
        }
        match kind {
            Kind::Notes => {
                self.tape = match base.takes_notes() {
                    true => base.tape,
                    false => Some(base.media),
                };
            }
            Kind::Audio => {
                self.tape = Some(std::mem::replace(&mut self.media, base.media));
                (self.bank, self.stale) = (base.bank, base.stale);
                let l = &mut self.lane;
                (l.sequence, l.notes) = (base.lane.sequence, base.lane.notes);
                (l.voice, l.swing) = (base.lane.voice, base.lane.swing);
                l.effect_print = base.lane.effect_print;
                l.has_appended_audio = base.lane.has_appended_audio;
            }
        }
    }
    /// Take in the clips of audio of a track that a file made of the same one.
    pub fn join_kinds(&mut self, mut audio: Self, bpm: Bpm) -> Result<()> {
        // Its stand-in may know a place that no other one has.
        let blank = self.lane.clips.iter().find(|c| c.is_blank()).cloned();
        for (a, b) in [(true, false), (false, true)] {
            let slots = [&self.lane.slots, &audio.lane.slots].map(Option::is_none);
            if slots == [a, b] {
                let l = if a { &mut self.lane } else { &mut audio.lane };
                l.slots = Some(vec![]);
            }
        }
        let was = self.half(Kind::Audio, bpm)?;
        let mut half = was.clone();
        half.media = audio.media;
        (half.lane.clips, half.lane.slots) = (audio.lane.clips, audio.lane.slots);
        self.weave(Kind::Audio, &was, half);
        if let ([only], Some(blank)) = (&mut self.lane.clips[..], blank) {
            if only.is_blank() {
                *only = blank;
            }
        }
        Ok(())
    }
    /// Put its clips into an order of kinds that is known, or else in that of
    /// their places.
    pub(super) fn order_kinds(&mut self, known: Option<Vec<Kind>>) {
        let count = |all: &[Kind], k| all.iter().filter(|x| **x == k).count();
        let now: Vec<Kind> = self.lane.clips.iter().map(|c| self.kind(c)).collect();
        let fits = |k: &Vec<Kind>| Kind::ALL.iter().all(|x| count(k, *x) == count(&now, *x));
        let Some(known) = known.filter(fits) else {
            self.lane.clips.sort_by_key(|c| c.start);
            return;
        };
        let old = std::mem::take(&mut self.lane.clips);
        let mut parts: [std::collections::VecDeque<Clip>; 2] = Default::default();
        for (c, kind) in old.into_iter().zip(now) {
            parts[(kind == Kind::Audio) as usize].push_back(c);
        }
        let next = known.iter().filter_map(|k| parts[(*k == Kind::Audio) as usize].pop_front());
        self.lane.clips = next.collect();
    }
    /// The track without its clips of one kind, and what they played.
    pub(super) fn without(&mut self, kind: Kind, bpm: Bpm) -> Result<()> {
        self.adopt()?;
        let half = self.half(kind, bpm)?;
        let empty = half.emptied()?;
        self.weave(kind, &half, empty);
        self.settle_kinds();
        Ok(())
    }
    /// Bring a clip of another track onto this one. It keeps its kind, whatever
    /// there was here before: notes on a track without an instrument are silent
    /// until it gets one. A place for them is kept at `bpm`.
    pub(super) fn graft_any(
        &mut self,
        from: &Track,
        c: &Clip,
        bpm: Bpm,
        carry: (usize, &mut clips::Carry),
    ) -> Result<Clip> {
        let kind = from.kind(c);
        if from.only(kind) && self.only(kind) {
            return self.graft_with(from, c, carry);
        }
        let mut next = self.clone();
        next.adopt()?;
        let source;
        let from = match from.only(kind) {
            true => from,
            false => {
                source = from.half(kind, bpm)?;
                &source
            }
        };
        let was = next.half(kind, bpm)?;
        let mut half = was.clone();
        let bare = Clip {
            audio: false,
            ..c.clone()
        };
        let mut out = half.graft_with(from, &bare, carry)?;
        next.weave(kind, &was, half);
        out.audio = kind == Kind::Audio && next.takes_notes();
        *self = next;
        Ok(out)
    }
    /// Look after the two kinds when an edit is over: a tape that no clip plays
    /// goes, and so does a place for notes that is empty and that nobody chose
    /// anything for. So a track with one kind of clips is what it always was.
    pub fn settle_kinds(&mut self) {
        if !self.takes_notes() {
            self.tape = None;
            self.lane.all_clips_mut().for_each(|c| c.audio = false);
            return;
        }
        if self.tape.is_none() {
            return;
        }
        let real = |c: &&Clip| !c.is_blank();
        if !self.lane.all_clips().any(|c| c.audio) {
            self.tape = None;
        } else if self.lane.bare() && self.lane.all_clips().filter(real).all(|c| c.audio) {
            self.media = self.tape.take().unwrap_or_else(|| self.media.clone());
            let l = &mut self.lane;
            (l.sequence, l.has_appended_audio) = (None, true);
            l.rest.instrument = false;
            l.all_clips_mut().for_each(|c| c.audio = false);
            // What a container beside the audio plays stays in the bank.
            self.stale = None;
        }
    }
    /// A track that had nothing to play its notes with has it now, since one of
    /// the ways to choose an instrument was taken. `old` is what it was before.
    pub fn wake_keys(&mut self, old: &Self) {
        if old.lane.mute_keys() && !self.lane.mute_keys() {
            self.lane.rest.instrument = false;
        }
    }
    /// Put the audio of both kinds into one media, each clip where its own is
    /// there. Clips of audio still say what they are.
    pub(super) fn pour(&mut self, bpm: Bpm) -> Result<()> {
        if self.tape.is_none() {
            return Ok(());
        }
        let half = self.half(Kind::Audio, bpm)?;
        let mut all = self.half(Kind::Notes, bpm)?;
        (all.lane.sequence, all.lane.has_appended_audio) = (None, true);
        all.lane.notes.clear();
        for c in self.lane.all_clips_mut().filter(|c| c.audio) {
            let bare = Clip {
                audio: false,
                ..c.clone()
            };
            *c = Clip {
                audio: true,
                ..all.graft(&half, &bare)?
            };
        }
        (self.media, self.tape) = (all.media, None);
        Ok(())
    }
    /// Give a track room for clips of a kind that it does not have yet, without
    /// a clip in it. Unless one follows, `settle_kinds` takes it away again.
    pub fn make_room(&mut self, kind: Kind, bpm: Bpm) -> Result<()> {
        if self.only(kind) || self.tape.is_some() {
            return Ok(());
        }
        self.adopt()?;
        let half = self.half(kind, bpm)?;
        self.weave(kind, &half.clone(), half);
        Ok(())
    }
}

/// Clips of one kind in the place of those that were there. Each kind keeps
/// its order. Clips that nothing was done to stay where they are in the list.
fn woven(old: Vec<Clip>, new: Vec<Clip>, mine: impl Fn(&Clip) -> bool) -> Vec<Clip> {
    let new: Vec<Clip> = new.into_iter().filter(|c| !c.is_blank()).collect();
    let old: Vec<Clip> = old.into_iter().filter(|c| !c.is_blank()).collect();
    let own: Vec<usize> = (0..old.len()).filter(|&i| mine(&old[i])).collect();
    if own.len() == new.len() {
        let mut out = old;
        for (i, c) in own.into_iter().zip(new) {
            out[i] = c;
        }
        return out;
    }
    // Places of those that are the same at either end of the list.
    let same = |(i, c): (&usize, &Clip)| old[*i] == *c;
    let head = own.iter().zip(&new).take_while(|&x| same(x)).count();
    let left = own.len().min(new.len()) - head;
    let tail = own.iter().rev().zip(new.iter().rev());
    let tail = tail.take(left).take_while(|&x| same(x)).count();
    let count = new.len();
    let place = |k: usize| match k {
        k if k < head => own[k],
        k if k >= count - tail => own[k + own.len() - count],
        _ => own.get(head).copied().unwrap_or(old.len()),
    };
    let mut others = (0..old.len()).filter(|i| !mine(&old[*i])).peekable();
    let mut out = Vec::with_capacity(old.len() + new.len());
    for (k, c) in new.into_iter().enumerate() {
        while let Some(i) = others.next_if(|&i| i < place(k)) {
            out.push(old[i].clone());
        }
        out.push(c);
    }
    out.extend(others.map(|i| old[i].clone()));
    out
}

/// Where clips are after an edit, by track and position.
type Places = Vec<(usize, usize)>;

impl Session {
    /// The tempo that notes of a new track are kept at.
    pub fn pace(&self) -> Bpm {
        self.sections().first().map_or(self.bpm, |s| s.bpm)
    }
    pub(super) fn settle_kinds(&mut self) {
        self.tracks.iter_mut().for_each(Track::settle_kinds);
    }
    /// Work on the clips of one kind of a track as if there were no others.
    /// `f` finds a track of that kind at the same place, whose clips are
    /// counted without the others.
    pub(super) fn on_half<T>(
        &mut self,
        track: usize,
        kind: Kind,
        f: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        let t = self.tracks.get(track).context("Choose a track")?;
        if t.only(kind) {
            return f(self);
        }
        self.on_halves(&[track], kind, f)
    }
    /// The same for several tracks.
    fn on_halves<T>(
        &mut self,
        tracks: &[usize],
        kind: Kind,
        f: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        let bpm = self.pace();
        let mut held = vec![];
        for &i in tracks {
            let mut base = self.tracks.get(i).context("Choose a track")?.clone();
            if base.only(kind) {
                continue;
            }
            base.adopt()?;
            let half = base.half(kind, bpm)?;
            held.push((i, base, half));
        }
        let mut before = vec![];
        for (i, _, half) in &held {
            before.push(std::mem::replace(&mut self.tracks[*i], half.clone()));
        }
        let done = f(self);
        for ((i, mut base, was), old) in held.into_iter().zip(before) {
            let now = std::mem::replace(&mut self.tracks[i], old);
            if done.is_ok() {
                base.weave(kind, &was, now);
                self.tracks[i] = base;
            }
        }
        done
    }
    /// Empty some time on a track of what it has of one kind.
    pub fn clear_kind(&mut self, track: usize, kind: Kind, range: (u64, u64)) -> Result<()> {
        let t = self.tracks.get(track).context("Choose a track")?;
        if !t.only(kind) && !t.lane.clips.iter().any(|c| t.kind(c) == kind) {
            return Ok(());
        }
        self.on_half(track, kind, |s| s.clear_range(range, Some(&[track])).map(|_| ()))
    }
    /// Which half a clip is in, and where. None for a track of one kind, which
    /// needs no parting.
    pub(super) fn halved(&self, track: usize, p: Place) -> Option<(Kind, Place)> {
        let t = self.tracks.get(track).filter(|t| t.tape.is_some())?;
        let kind = t.lane.kind_at(p)?;
        Some(match p {
            Place::Clip(j) => (kind, Place::Clip(t.lane.rank(j))),
            slot => (kind, slot),
        })
    }
    /// Do something to one clip of a track that holds both kinds. `f` is given
    /// its place among those of its kind.
    pub(super) fn at_half<T>(
        &mut self,
        track: usize,
        (kind, p): (Kind, Place),
        f: impl FnOnce(&mut Self, Place) -> Result<T>,
    ) -> Result<T> {
        if matches!(p, Place::Slot(_)) {
            self.bank(track)?;
        }
        self.on_half(track, kind, |s| f(s, p))
    }
    /// Where a clip of a half is on the track.
    pub(super) fn whole_place(&self, track: usize, (kind, p): (Kind, Place)) -> Result<Place> {
        let lane = &self.tracks.get(track).context("Choose a track")?.lane;
        Ok(match p {
            Place::Clip(n) => Place::Clip(lane.nth(kind, n).context("Missing clip")?),
            slot => slot,
        })
    }
    /// This project with one half of a track in its place, to look at or to
    /// render from, and where a clip is in it.
    pub(super) fn aside(&self, track: usize, p: Place) -> Result<Option<(Self, Place)>> {
        let Some((kind, p)) = self.halved(track, p) else {
            return Ok(None);
        };
        let mut s = self.clone();
        s.tracks[track] = self.tracks[track].half(kind, self.pace())?;
        Ok(Some((s, p)))
    }
    /// The clips of audio of a track with one more, which sounds as a clip of
    /// notes does in the audio that is kept of it, and where that one is.
    pub(super) fn heard_as_audio(&self, track: usize, p: Place) -> Result<(Track, usize)> {
        let t = self.tracks.get(track).context("Choose a track")?;
        let c = t.lane.at_place(p).context("Select a clip")?;
        let bpm = self.pace();
        let mut half = t.half(Kind::Audio, bpm)?;
        let mut printed = t.half(Kind::Notes, bpm)?;
        (printed.lane.sequence, printed.lane.has_appended_audio) = (None, true);
        printed.lane.notes.clear();
        let bare = Clip {
            notes: None,
            flow: None,
            takes: None,
            ..c.clone()
        };
        let clip = half.graft(&printed, &bare)?;
        half.lane.clips.retain(|c| !c.is_blank());
        half.lane.clips.push(clip);
        let at = half.lane.clips.len() - 1;
        Ok((half, at))
    }
    /// Turn a clip of notes into a clip of audio that sounds the same, from the
    /// audio that is kept of it. It stays where it is among the others. Fails
    /// for notes that sound otherwise when they are played, see `flat`.
    pub(super) fn to_audio(&mut self, track: usize, p: Place) -> Result<()> {
        let kind = self.tracks.get(track).and_then(|t| t.lane.kind_at(p));
        if kind != Some(Kind::Notes) {
            return Ok(());
        }
        self.flat(track)?;
        if matches!(p, Place::Slot(_)) {
            self.bank(track)?;
        }
        let (half, at) = self.heard_as_audio(track, p)?;
        let t = &mut self.tracks[track];
        let mut clip = half.lane.clips[at].clone();
        clip.audio = true;
        *t.lane.at_place_mut(p).context("Select a clip")? = clip;
        t.tape = Some(half.media);
        Ok(())
    }
    /// Do something to the audio of a clip, with its track as if that had only
    /// clips of audio. A clip of notes becomes one of those first.
    pub(super) fn as_audio<T>(
        &mut self,
        track: usize,
        p: Place,
        f: impl FnOnce(&mut Self, Place) -> Result<T>,
    ) -> Result<T> {
        let before = self.tracks.get(track).context("Choose a track")?.clone();
        if !before.takes_notes() {
            return f(self, p);
        }
        let work = || {
            self.to_audio(track, p)?;
            let at = self.halved(track, p).context("Select a clip")?;
            self.at_half(track, at, f)
        };
        let done = work();
        if done.is_err() {
            self.tracks[track] = before;
        }
        done
    }
    /// Whether clips have to be parted by their kind for an edit that takes
    /// them to other tracks.
    pub(super) fn apart(&self, clips: Picks, to: &dyn Fn(usize) -> Option<usize>) -> bool {
        clips.iter().any(|&(i, j)| {
            let Some(t) = self.tracks.get(i) else { return false };
            let Some(c) = t.lane.clips.get(j) else { return false };
            let there = to(i).and_then(|k| self.tracks.get(k));
            t.tape.is_some() || there.is_some_and(|x| !x.only(t.kind(c)))
        })
    }
    /// Do something to clips of both kinds, one kind after the other. `f` is
    /// given those of one kind, counted without the others, and says where its
    /// clips are now. `to` is where clips of a track may go.
    pub(super) fn by_kind<T>(
        &mut self,
        clips: Picks,
        to: &dyn Fn(usize) -> Option<usize>,
        mut f: impl FnMut(&mut Self, Picks) -> Result<(Places, T)>,
    ) -> Result<(Places, Vec<T>)> {
        let (mut found, mut out) = (vec![], vec![]);
        let before = self.tracks.clone();
        // Both by the places that they have now.
        let mut parts: [Places; 2] = Default::default();
        for &(i, j) in clips {
            let Some(t) = self.tracks.get(i) else { continue };
            let Some(c) = t.lane.clips.get(j) else { continue };
            let part = &mut parts[(t.kind(c) == Kind::Audio) as usize];
            part.push((i, t.lane.rank(j)));
        }
        for (kind, own) in Kind::ALL.into_iter().zip(parts) {
            if own.is_empty() {
                continue;
            }
            let mut tracks: Vec<usize> = own.iter().map(|c| c.0).collect();
            tracks.extend(own.iter().filter_map(|c| to(c.0)));
            tracks.retain(|i| *i < self.tracks.len());
            tracks.sort_unstable();
            tracks.dedup();
            match self.on_halves(&tracks, kind, |s| f(s, &own)) {
                Ok((places, more)) => {
                    found.extend(places.into_iter().map(|p| (kind, p)));
                    out.push(more);
                }
                Err(e) => {
                    self.tracks = before;
                    return Err(e);
                }
            }
        }
        let place = |(kind, (i, n)): (Kind, (usize, usize))| {
            let j = self.tracks.get(i)?.lane.nth(kind, n)?;
            Some((i, j))
        };
        let mut places: Places = found.into_iter().filter_map(place).collect();
        places.sort_unstable();
        for i in clips.iter().flat_map(|c| [Some(c.0), to(c.0)]).flatten() {
            if let Some(t) = self.tracks.get_mut(i) {
                // It counts clips, and none of them goes here.
                t.settle_kinds();
            }
        }
        Ok((places, out))
    }
    /// The same for an edit that leaves every clip on its track and says
    /// nothing about where they are.
    pub(super) fn each_kind(
        &mut self,
        clips: Picks,
        mut f: impl FnMut(&mut Self, Picks) -> Result<()>,
    ) -> Result<()> {
        self.by_kind(clips, &|i| Some(i), |s, own| Ok((vec![], f(s, own)?)))
            .map(|_| ())
    }
}

// ---------------------------------------------------------------- the file

/// Tapes that a project file holds beside the audio of its tracks. One that no
/// clip plays any more is not worth a word.
pub(super) fn tapes(tracks: &[Track]) -> impl Iterator<Item = (usize, &Arc<Media>)> {
    let all = tracks.iter().enumerate();
    all.filter_map(|(i, t)| Some((i, t.heard_tape()?)))
}
impl Track {
    fn heard_tape(&self) -> Option<&Arc<Media>> {
        let own = || self.takes_notes() && self.lane.all_clips().any(|c| c.audio);
        self.tape.as_ref().filter(|_| own())
    }
}
/// Whether every tape that a file names belongs to a track with notes and with
/// clips of audio beside them, and whether each of those has one.
pub(super) fn check(tapes: &[(usize, u64)], tracks: &[(Lane, u64)]) -> Result<()> {
    let wants = |l: &Lane| l.all_clips().any(|c| c.audio);
    let mut left = tapes.iter().peekable();
    for (i, (lane, _)) in tracks.iter().enumerate() {
        let tape = left.next_if(|t| t.0 == i);
        ensure!(
            tape.is_some() == wants(lane)
                && (tape.is_none() || lane.takes_notes() && lane.sequence.is_some()),
            "Bad tapes of tracks"
        );
    }
    ensure!(
        left.next().is_none() && tapes.iter().all(|t| t.1 <= MAX_MEDIA * 8 + 4096),
        "Bad tapes of tracks"
    );
    Ok(())
}
/// Read the tapes that follow the audio of the tracks, and look at the clips
/// that play them.
pub(super) fn read(
    tapes: &[(usize, u64)],
    input: &mut impl Read,
    tracks: &mut [Track],
) -> Result<()> {
    for &(i, bytes) in tapes {
        let mut file = NamedTempFile::new()?;
        ensure!(
            io::copy(&mut input.by_ref().take(bytes), &mut file)? == bytes,
            "Truncated project audio"
        );
        let path = file.path().to_owned();
        let tape = inspect(&path, Some(file.into_temp_path()))?;
        let t = &mut tracks[i];
        let mut own = t.lane.all_clips().filter(|c| c.audio);
        ensure!(own.all(|c| c.fits_tape(tape.frames)), "Invalid clip placement");
        t.tape = Some(Arc::new(tape));
    }
    Ok(())
}
impl Clip {
    /// Whether all that a clip of audio says lies on a tape of this length.
    fn fits_tape(&self, frames: u64) -> bool {
        // Events have a timeline of their own.
        let room = match self.reel.is_some() {
            true => MAX_FRAMES * 2,
            false => frames,
        };
        let mut fades = [self.fade_in, self.fade_out].into_iter().flatten();
        (1..=room).contains(&self.len)
            && self.offset <= room - self.len
            && self.start <= MAX_FRAMES.saturating_sub(self.len)
            && self.notes.is_none()
            && self.flow.is_none()
            && crate::audio::automation::valid_to(room, &self.curves)
            && self.level.valid()
            && self.brace.is_none_or(|(a, b)| a < b)
            && self.elastic.as_ref().is_none_or(|w| w.valid(self, frames))
            && self.takes.as_ref().is_none_or(|t| t.valid(room))
            && fades.all(|(a, b)| a < b && b <= room)
            && self.valid_launch()
            && self.valid_reel(frames)
            && rest::fits(&self.comment)
    }
}

#[cfg(test)]
pub(super) mod tests;
#[cfg(test)]
mod travel_tests;

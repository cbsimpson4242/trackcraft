// SPDX-License-Identifier: GPL-3.0-or-later
//! Sound behind the notes of the piano roll: the wave or the spectrum of audio
//! clips, where they are heard while the notes play. Each window remembers what
//! it shows, and nothing of it is in the project.
//!
//! A spectrum is worked out beside the program, in pages that are kept for a
//! while. Drawing asks for the pages that it needs and shows those it gets.
use super::*;
use crate::{
    audio::sound::still::{Keys, RANGE, REACH},
    session::{takes::Place, Clip, Media, Reader, Track, PEAK},
    studio::{
        lists::Scope,
        notelook::NoteLook,
        palette::{Entry, Pick},
        roll::Frame,
    },
};
use std::{
    borrow::Cow,
    cell::RefCell,
    collections::HashMap,
    sync::{Arc, Weak},
    thread::JoinHandle,
};

#[cfg(test)]
#[path = "behind_tests.rs"]
mod tests;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    #[default]
    Nothing,
    Wave,
    Spectrum,
}
impl Kind {
    pub const ALL: [Self; 3] = [Self::Nothing, Self::Wave, Self::Spectrum];
    pub fn name(self) -> &'static str {
        match self {
            Self::Nothing => "Nothing",
            Self::Wave => "Wave",
            Self::Spectrum => "Spectrum",
        }
    }
    fn next(self, d: i32) -> Self {
        let at = Self::ALL.iter().position(|k| *k == self).unwrap_or(0) as i32;
        Self::ALL[(at + d).rem_euclid(Self::ALL.len() as i32) as usize]
    }
}
/// A track by its name, since another project has other ones and tracks move.
/// Of several with the same name it is the one with this number.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Source {
    name: String,
    #[serde(default)]
    nth: usize,
}
impl Source {
    fn of(tracks: &[Track], i: usize) -> Self {
        let name = tracks[i].lane.name.clone();
        let same = |t: &&Track| t.lane.name == name;
        Self {
            nth: tracks[..i].iter().filter(same).count(),
            name,
        }
    }
    fn find(&self, tracks: &[Track]) -> Option<usize> {
        let mut all = tracks.iter().enumerate();
        let mut same = all.by_ref().filter(|t| t.1.lane.name == self.name);
        same.nth(self.nth).map(|t| t.0)
    }
}
/// What a window shows.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Behind {
    pub kind: Kind,
    /// Another track. Without one it is the track of the notes.
    pub track: Option<Source>,
}
impl Behind {
    pub fn track_name(&self) -> String {
        match &self.track {
            Some(s) => s.name.clone(),
            None => "This track".into(),
        }
    }
}

// ------------------------------------------------------------ worked out

/// Moments in a page.
const MOMENTS: u64 = 64;
/// Pages that are kept, of eight kilobytes each.
const PAGES: usize = 4_096;
/// Pages that are waited for, and how many of them are made in one go.
const WAITING: usize = 256;
const AT_ONCE: usize = 6;
/// Every depth has moments that are four times as far apart.
const DEEPEST: u8 = 8;

type Page = Vec<[u8; 128]>;
type Name = (usize, u8, u64);
struct Kept {
    /// While this is there no other audio gets the same address.
    media: Weak<Media>,
    page: Arc<Page>,
    used: u64,
}
struct Want {
    media: Arc<Media>,
    depth: u8,
    at: u64,
}
impl Want {
    fn name(&self) -> Name {
        (Arc::as_ptr(&self.media) as usize, self.depth, self.at)
    }
}
/// A page that was asked for, or why there is none.
type Made = (Want, Result<Page>);
#[derive(Default)]
struct Shelf {
    pages: HashMap<Name, Kept>,
    wants: Vec<Want>,
    turn: u64,
    job: Option<JoinHandle<Vec<Made>>>,
    /// Pictures that are still to be drawn with what has come.
    fresh: u8,
}
/// Frames from one moment to the next.
fn hop(depth: u8) -> u64 {
    1024 << (2 * depth)
}
/// Frames around a place, silent where there are none.
fn load(r: &mut Reader, from: i64, frames: u64, out: &mut [f32]) -> Result<()> {
    out.fill(0.);
    let to = (from + out.len() as i64 / 2).min(frames as i64);
    let a = from.max(0);
    if a >= to {
        return Ok(());
    }
    let skip = (a - from) as usize * 2;
    let len = (to - a) as usize * 2;
    r.read(a as u64, &mut out[skip..skip + len])
}
fn work(keys: &mut Keys, w: &Want) -> Result<Page> {
    let mut reader = w.media.reader()?;
    let (step, frames) = (hop(w.depth), w.media.frames);
    let first = w.at * MOMENTS * step;
    let place = |k: u64| (first + k * step) as i64 - REACH as i64 / 2;
    if w.depth > 0 {
        let mut part = vec![0.; REACH * 2];
        let one = |k| {
            load(&mut reader, place(k), frames, &mut part)?;
            Ok(keys.read(&part))
        };
        return (0..MOMENTS).map(one).collect();
    }
    let mut all = vec![0.; ((MOMENTS - 1) * step) as usize * 2 + REACH * 2];
    load(&mut reader, place(0), frames, &mut all)?;
    let part = |k: u64| (k * step) as usize * 2;
    Ok((0..MOMENTS)
        .map(|k| keys.read(&all[part(k)..part(k) + REACH * 2]))
        .collect())
}
impl Shelf {
    /// A page, or a note that it is wanted.
    fn page(&mut self, media: &Arc<Media>, depth: u8, at: u64) -> Option<Arc<Page>> {
        let want = Want {
            media: media.clone(),
            depth,
            at,
        };
        let name = want.name();
        self.turn += 1;
        if let Some(k) = self.pages.get_mut(&name) {
            k.used = self.turn;
            return Some(k.page.clone());
        }
        if !self.wants.iter().any(|w| w.name() == name) {
            if self.wants.len() == WAITING {
                self.wants.remove(0);
            }
            self.wants.push(want);
        }
        None
    }
    fn active(&self) -> bool {
        self.job.is_some() || !self.wants.is_empty() || self.fresh > 0
    }
    /// Take what is done and begin with what is asked for. What was asked for
    /// last comes first. Says so if audio cannot be read.
    fn tick(&mut self) -> Option<String> {
        self.fresh = self.fresh.saturating_sub(1);
        let mut trouble = None;
        if self.job.as_ref().is_some_and(|j| j.is_finished()) {
            let all = self.job.take().and_then(|j| j.join().ok());
            for (w, page) in all.unwrap_or_default() {
                // Nothing is tried again and again.
                let page = page.unwrap_or_else(|e| {
                    trouble = Some(format!("The spectrum behind the notes is missing: {e:#}"));
                    vec![[0; 128]; MOMENTS as usize]
                });
                let kept = Kept {
                    media: Arc::downgrade(&w.media),
                    page: Arc::new(page),
                    used: self.turn,
                };
                self.wants.retain(|o| o.name() != w.name());
                self.pages.insert(w.name(), kept);
            }
            self.fresh = 2;
            self.tidy();
        }
        if self.job.is_none() && !self.wants.is_empty() {
            let from = self.wants.len().saturating_sub(AT_ONCE);
            let now = self.wants.split_off(from);
            self.job = Some(std::thread::spawn(move || {
                let mut keys = Keys::default();
                let page = |w: Want| {
                    let page = work(&mut keys, &w);
                    (w, page)
                };
                now.into_iter().map(page).collect()
            }));
        }
        trouble
    }
    fn tidy(&mut self) {
        self.pages.retain(|_, k| k.media.strong_count() > 0);
        if self.pages.len() > PAGES {
            let mut all: Vec<u64> = self.pages.values().map(|k| k.used).collect();
            all.sort_unstable();
            let old = all[all.len() / 4];
            self.pages.retain(|_, k| k.used > old);
        }
    }
}
/// What stays between two pictures.
#[derive(Default)]
pub(in crate::studio) struct Room {
    shelf: RefCell<Shelf>,
    /// The track that was chosen last, its place, and how many tracks there
    /// were. If its name is gone and nothing else is, it has another name.
    known: Option<(Source, usize, usize)>,
}

// ------------------------------------------------------------- on the roll

/// Audio clips as the open notes meet them.
pub struct Scene<'a> {
    pub kind: Kind,
    media: &'a Arc<Media>,
    clips: Vec<Cow<'a, Clip>>,
    /// The open clip of notes, and how its ticks lie in time.
    own: &'a Clip,
    zero: u64,
    time: Clock,
    shelf: &'a RefCell<Shelf>,
}
/// Frames of the song under each column, where there are any.
pub type Spans = Vec<Option<(u64, u64)>>;

/// Clips of audio on a track, which one with notes may have as well.
fn sounds(t: &Track) -> impl Iterator<Item = &Clip> {
    let some = !t.takes_notes() || t.lane.phrased();
    t.lane.clips.iter().filter(move |c| some && is_sound(c))
}
fn is_sound(c: &Clip) -> bool {
    c.notes.is_none() && !c.is_blank() && !c.silent && !c.off
}
/// A slot from the moment that it starts, with its rounds one after the other.
fn rounds(c: &Clip, until: u64) -> Vec<Clip> {
    const MOST: u64 = 256;
    let (a, b) = c.loop_range();
    let looped = c.cue().looped && b > a;
    let first = Clip {
        start: 0,
        len: if looped { b } else { c.len },
        ..c.clone()
    };
    let again = if looped { until.saturating_sub(b).div_ceil(b - a) } else { 0 };
    let next = |k: u64| Clip {
        start: b + k * (b - a),
        offset: c.offset + a,
        len: b - a,
        ..c.clone()
    };
    [first].into_iter().chain((0..again.min(MOST)).map(next)).collect()
}
/// How loud a clip is between two frames of what it plays, from zero to one.
fn level(c: &Clip, media: &Media, (a, b): (u64, u64)) -> f32 {
    let bin = PEAK as u64;
    let peak = if b - a >= bin {
        c.crest(media, (a, b))
    } else {
        // Closer than that the outline goes from one peak to the next.
        let x = (a as f64 / bin as f64 - 0.5).max(0.);
        let k = x as u64;
        let of = |k: u64| c.crest(media, (k * bin, (k + 1) * bin));
        of(k) + (of(k + 1) - of(k)) * x.fract() as f32
    };
    peak * c.shade(a)
}
impl Scene<'_> {
    pub fn is_empty(&self) -> bool {
        self.clips.is_empty()
    }
    /// Where the song is when a tick of the roll plays. In a slot it counts
    /// from the moment of the launch.
    pub fn frame(&self, tick: f64) -> Option<u64> {
        if tick < 0. {
            return None;
        }
        let from = |tick: f64| self.time.frame(tick) as i64 - self.own.offset as i64;
        let mut at = from(tick);
        if let Some(r) = self.own.repeat().filter(|r| at < 0 && tick >= f64::from(r.from)) {
            // What lies ahead of the clip is heard in the next round.
            at = from(tick + f64::from(r.len));
        }
        u64::try_from(self.zero as i64 + at).ok()
    }
    /// The time under columns whose left edges `x` tells.
    pub fn spans(&self, f: &Frame, columns: usize, x: impl Fn(usize) -> f32) -> Spans {
        let edge = |i| self.frame(f.tick(x(i)));
        let edges: Vec<_> = (0..=columns).map(edge).collect();
        let one = |e: &[Option<u64>]| e[0].zip(e[1]).filter(|(a, b)| a < b);
        edges.windows(2).map(one).collect()
    }
    /// Every clip with the columns that it sounds in, and what it plays there.
    fn each(&self, spans: &Spans, mut f: impl FnMut(usize, &Clip, (u64, u64))) {
        let mut from = 0;
        while from < spans.len() {
            let Some(mut last) = spans[from] else {
                from += 1;
                continue;
            };
            let mut run = vec![last];
            for s in spans[from + 1..].iter().map_while(|s| *s) {
                if s.0 < last.0 {
                    break;
                }
                run.push(s);
                last = s;
            }
            for c in &self.clips {
                if c.end() <= run[0].0 || c.start >= last.1 {
                    continue;
                }
                let a = run.partition_point(|s| s.1 <= c.start);
                let b = run.partition_point(|s| s.0 < c.end());
                for (i, s) in run.iter().enumerate().take(b).skip(a) {
                    let p = s.0.max(c.start) - c.start + c.offset;
                    let q = s.1.min(c.end()) - c.start + c.offset;
                    f(from + i, c, (p, q));
                }
            }
            from += run.len();
        }
    }
    /// Height of the wave in every column, from zero to one. None where no clip
    /// is.
    pub fn heights(&self, spans: &Spans) -> Vec<Option<f32>> {
        let mut out = vec![None; spans.len()];
        self.each(spans, |i, c, part| {
            let v = level(c, self.media, part).clamp(0., 1.);
            out[i] = Some(out[i].map_or(v, |o: f32| o.max(v)));
        });
        out
    }
    /// How bright every one of these keys is in every column, a row for each
    /// key. What is not worked out yet is dark.
    pub fn colors(&self, spans: &Spans, keys: &[u8]) -> Vec<u8> {
        let wide = spans.len();
        let mut out = vec![0; wide * keys.len()];
        let mut shelf = self.shelf.borrow_mut();
        // The page at hand, and which one it is.
        let mut open = ((u8::MAX, 0), None);
        self.each(spans, |i, c, (a, b)| {
            let (long, mid) = (b - a, (a + b) / 2);
            let mut depth = 0;
            while depth < DEEPEST && hop(depth + 1) <= long {
                depth += 1;
            }
            let mut add = |source: u64, shade: f32| {
                let at = (source + hop(depth) / 2) / hop(depth);
                let name = (depth, at / MOMENTS);
                if open.0 != name {
                    open = (name, shelf.page(self.media, depth, name.1));
                }
                let Some(page) = &open.1 else {
                    return;
                };
                let all = &page[(at % MOMENTS) as usize];
                let less = 20. * shade.max(1e-6).log10() / RANGE * 255.;
                for (row, key) in keys.iter().enumerate() {
                    let v = all.get(usize::from(*key)).copied().unwrap_or(0);
                    let v = if v == 0 { 0. } else { f32::from(v) + less };
                    let to = &mut out[row * wide + i];
                    *to = (*to).max(v.clamp(0., 255.) as u8);
                }
            };
            if c.reel.is_none() {
                return add(mid, c.shade(mid));
            }
            let at = c.start + mid - c.offset;
            for e in c.stretches((at, at + 1), 8).unwrap_or_default() {
                if !e.silent {
                    let source = e.offset + at.saturating_sub(e.start);
                    add(source, e.shade(source));
                }
            }
        });
        out
    }
}

impl Studio {
    /// The track whose sound this window shows behind the notes.
    pub fn behind_track(&self) -> Option<usize> {
        match &self.note_look().behind.track {
            Some(s) => s.find(&self.now.session.tracks),
            None => Some(self.now.track),
        }
    }
    /// What lies behind the notes, if there is to be something.
    pub fn behind_scene(&self) -> Option<Scene<'_>> {
        let kind = self.note_look().behind.kind;
        if kind == Kind::Nothing {
            return None;
        }
        let (own, t) = (self.midi.sheet.clip.as_ref()?, self.sheet_track()?);
        let other = self.now.session.tracks.get(self.behind_track()?)?;
        let time = Clock::new(t, u32::MAX).with(self.now.session.play.groove_of(t, own), own);
        let slot = match self.sheet_look() {
            sheet::Look::Clip(Place::Slot(j)) => Some(j),
            _ => None,
        };
        let clips = match slot {
            None => sounds(other).map(Cow::Borrowed).collect(),
            Some(j) => {
                let end = time.frame(self.midi.roll.ticks().into());
                let c = other.lane.slot(j).filter(|c| is_sound(c));
                let c = c.filter(|_| !other.takes_notes() || other.lane.phrased());
                let all = c.map_or(vec![], |c| rounds(c, end));
                all.into_iter().map(Cow::Owned).collect()
            }
        };
        Some(Scene {
            kind,
            media: &other.media,
            clips,
            own,
            zero: if slot.is_some() { 0 } else { own.start },
            time,
            shelf: &self.midi.behind.shelf,
        })
    }
    /// Something of the spectrum is still to come or to be drawn.
    pub(in crate::studio) fn behind_active(&self) -> bool {
        self.midi.behind.shelf.borrow().active()
    }
    pub(super) fn behind_tick(&mut self) {
        let trouble = self.midi.behind.shelf.borrow_mut().tick();
        if let Some(e) = trouble {
            self.status = e;
        }
        // A track that gets another name is still the one that was chosen.
        let tracks = &self.now.session.tracks;
        let Some(own) = self.note_look().behind.track.clone() else {
            self.midi.behind.known = None;
            return;
        };
        if let Some(i) = own.find(tracks) {
            self.midi.behind.known = Some((own, i, tracks.len()));
            return;
        }
        let known = self.midi.behind.known.take();
        let known = known.filter(|k| k.0 == own && k.2 == tracks.len());
        if let Some((_, i, _)) = known {
            let new = Source::of(tracks, i);
            let look: &mut NoteLook = &mut self.midi.roll.tools.look;
            look.behind.track = Some(new.clone());
            self.looks_each(|look| {
                if look.behind.track.as_ref() == Some(&own) {
                    look.behind.track = Some(new.clone());
                }
            });
        }
    }

    // ------------------------------------------------------------- choices

    /// Tracks with audio clips, after the track of the notes itself.
    fn behind_choices(&self) -> Vec<Option<usize>> {
        let all = self.now.session.tracks.iter().enumerate();
        let other = |(i, t): &(usize, &Track)| *i != self.now.track && self.behind_has(t);
        let others = all.filter(other).map(|t| Some(t.0));
        [None].into_iter().chain(others).collect()
    }
    fn behind_has(&self, t: &Track) -> bool {
        let slots = t.lane.slots.iter().flatten().flatten();
        let bank = !t.takes_notes() && slots.into_iter().any(is_sound);
        bank || sounds(t).next().is_some()
    }
    pub(in crate::studio) fn behind_name(&self) -> String {
        let name = self.note_look().behind.track_name();
        match self.behind_track() {
            Some(_) => name,
            None => format!("{name} (not here)"),
        }
    }
    fn behind_tell(&mut self) {
        let look = self.note_look().behind.clone();
        let has = self.behind_track().map(|i| self.behind_has(&self.now.session.tracks[i]));
        let name = self.behind_name();
        self.status = match (look.kind, has) {
            (Kind::Nothing, _) => "Nothing behind the notes".into(),
            (k, Some(true)) => format!("{} behind the notes   •   {name}", k.name()),
            (k, _) => format!("{} behind the notes   •   No audio clips: {name}", k.name()),
        };
    }
    /// Nothing, the wave or the spectrum.
    pub(super) fn behind_turn(&mut self, d: i32) -> Result<()> {
        let kind = self.note_look().behind.kind.next(d);
        self.midi.roll.tools.look.behind.kind = kind;
        // The first time there is something to see at once.
        let here = self.now.session.tracks.get(self.now.track);
        let own = here.is_some_and(|t| self.behind_has(t));
        if kind != Kind::Nothing && self.note_look().behind.track.is_none() && !own {
            if let Some(Some(i)) = self.behind_choices().get(1).copied() {
                let new = Source::of(&self.now.session.tracks, i);
                self.midi.roll.tools.look.behind.track = Some(new);
            }
        }
        self.behind_tell();
        Ok(())
    }
    pub(super) fn behind_list(&mut self) -> Result<()> {
        ensure!(
            self.behind_choices().len() > 1 || self.note_look().behind.track.is_some(),
            "No other track has audio clips"
        );
        self.show_list(Scope::Behind)
    }
    pub(super) fn behind_entries(&self, why: Option<&'static str>) -> Vec<Entry> {
        let now = self.note_look().behind.track.is_some().then(|| self.behind_track());
        let entry = |(n, c): (usize, Option<usize>)| {
            let on = now.map_or(c.is_none(), |now| c.is_some() && c == now);
            let (name, category) = match c {
                None => ("This track".into(), "The track of the notes".into()),
                Some(i) => {
                    let name = self.now.session.tracks[i].lane.name.clone();
                    (name, format!("Track {}", i + 1))
                }
            };
            Entry {
                name: format!("{}{name}", if on { "✓ " } else { "" }),
                category,
                about: if on { "Shown behind" } else { "Not shown" }.into(),
                keys: String::new(),
                why,
                pick: Pick::Listed(Scope::Behind, n),
            }
        };
        self.behind_choices().into_iter().enumerate().map(entry).collect()
    }
    pub(super) fn behind_run(&mut self, n: usize) -> Result<()> {
        let c = *self.behind_choices().get(n).context("This is no longer available")?;
        let track = c.map(|i| Source::of(&self.now.session.tracks, i));
        let look = &mut self.midi.roll.tools.look.behind;
        look.track = track;
        if look.kind == Kind::Nothing {
            look.kind = Kind::Wave;
        }
        self.behind_tell();
        Ok(())
    }
}

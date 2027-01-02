// SPDX-License-Identifier: GPL-3.0-or-later
//! What a split does to a project.
//!
//! `prepare` picks the clips, `Plan::run` works out their stems without a
//! change to the project, and `place_stems` puts these into it: one track for
//! each stem below its source, in a folder with the name of the source, with
//! clips that lie and play as the old ones did. The old ones stay and are
//! silenced.
//!
//! Only sound as it was recorded is taken apart. What the clips stretch or turn
//! around is stretched again from each stem, by the same map.
//!
//! Clips of notes are printed first, in a copy of the project that nobody gets
//! to see. The stems are of that, and the notes stay where they are, silenced
//! like any other source. They are known again by what they play.
use super::{
    hook::{self, Hook},
    job, Quality, Stem, Ways,
};
use crate::{
    audio::automation::{Owner, Param},
    session::{
        bounce,
        events::{List, Reel},
        lanes::Shelf,
        media::Build,
        mixed::Kind,
        preset::content,
        stretch::Progress,
        takes::Tape,
        *,
    },
};
use std::os::unix::fs::FileExt;

/// Sound to both sides of a clip that comes along, so that its ends can still
/// be pulled out by as much.
pub const SPARE: u64 = RATE as u64;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum What {
    /// Clips of the arrangement, by track and position.
    Clips(Vec<(usize, usize)>),
    /// What these tracks play between two frames.
    Range(Vec<usize>, (u64, u64)),
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Order {
    pub what: What,
    pub ways: Ways,
    pub quality: Quality,
}

/// The clips of one track that are taken apart.
struct Part {
    /// Where the track was, and what it is known by later.
    track: usize,
    media: Arc<Media>,
    name: String,
    /// The clips as they were, or the range.
    clips: Vec<Clip>,
    range: Option<(u64, u64)>,
    /// What is heard of them.
    heard: Vec<Clip>,
    /// Some of them are notes, and `media` and `heard` are only known once these
    /// are printed.
    notes: bool,
}
/// What is printed for a split of notes.
struct Sound {
    /// The project as it was, where a range that is split is clips of its own.
    from: Session,
    order: bounce::Order,
    /// The clips of every part with notes.
    clips: Vec<(usize, usize)>,
}
/// Everything that a split needs, away from the project.
pub struct Plan {
    parts: Vec<Part>,
    sound: Option<Box<Sound>>,
    ways: Ways,
    quality: Quality,
}
/// The stems of one track.
struct Done {
    /// Clips that play them, the same for every stem.
    clips: Vec<Clip>,
    media: Vec<Arc<Media>>,
}
pub struct Split {
    plan: Arc<Plan>,
    /// For each part of the plan.
    all: Vec<Done>,
    /// Sources whose sides are the same.
    pub mono: usize,
}

/// A track with these clips silenced, and those clips before that. `at` holds
/// their positions, or the range is taken from every clip of audio in it, and
/// with `notes` from those as well.
fn taken(
    t: &Track,
    at: &[usize],
    range: Option<(u64, u64)>,
    notes: bool,
) -> Result<(Lane, Vec<Clip>)> {
    let mut lane = t.lane.clone();
    let mut heard = vec![];
    match range {
        Some((from, to)) => {
            let mut clips = vec![];
            for c in &lane.clips {
                let cut = c.slice(from, to).filter(|_| c.heard() && (notes || !t.keys(c)));
                let Some(cut) = cut else {
                    clips.push(c.clone());
                    continue;
                };
                clips.extend(c.slice(0, from));
                clips.push(Clip {
                    silent: true,
                    ..cut.clone()
                });
                clips.extend(c.slice(to, MAX_FRAMES));
                heard.push(cut);
            }
            lane.clips = clips;
        }
        None => {
            for &j in at {
                let c = lane.clips.get_mut(j).context("Select a clip")?;
                ensure!(c.heard(), "Select clips that are not silenced");
                heard.push(c.clone());
                c.silent = true;
            }
        }
    }
    Ok((lane, heard))
}
/// The same clip, wherever it lies now.
fn same(a: &Clip, b: &Clip) -> bool {
    a.offset == b.offset
        && a.len == b.len
        && Clip {
            start: 0,
            ..a.clone()
        } == Clip {
            start: 0,
            ..b.clone()
        }
}
/// The notes of a clip with their places in it.
fn played(t: &Track, c: &Clip) -> Vec<(u64, u64, Note)> {
    let mut all = vec![];
    let bpm = t.sequence().map_or(120.into(), |s| s.bpm);
    t.each_note(c, c.end(), |x| all.push((x.start - c.start, x.end - c.start, x.heard(bpm))));
    all
}

impl Session {
    /// Look at what an order asks for. Fails without anything to split.
    pub fn split_plan(&self, order: &Order) -> Result<Plan> {
        let mut parts = self.split_look(order)?;
        let sound = match parts.iter().any(|p| p.notes) {
            true => Some(Box::new(self.split_sound(&mut parts, order)?)),
            false => None,
        };
        Ok(Plan {
            parts,
            sound,
            ways: order.ways,
            quality: order.quality,
        })
    }
    /// Whether there is anything to split, without looking at whether its notes
    /// can be printed.
    pub fn splits(&self, order: &Order) -> Result<()> {
        self.split_look(order).map(drop)
    }
    fn split_look(&self, order: &Order) -> Result<Vec<Part>> {
        let mut parts = vec![];
        let mut add = |track: usize, at: Vec<usize>, range, notes| -> Result<()> {
            let t = self.tracks.get(track).context("Select a clip")?;
            ensure!(
                !t.lane.rest.track,
                "{name} is deactivated. Reactivate it before splitting it",
                name = t.lane.name
            );
            let (_, heard) = taken(t, &at, range, notes)?;
            let heard: Vec<Clip> = heard.into_iter().filter(|c| !c.is_blank()).collect();
            if !heard.is_empty() {
                parts.push(Part {
                    track,
                    media: t.media_for(Kind::Audio).clone(),
                    name: t.lane.name.clone(),
                    clips: at.iter().map(|&j| t.lane.clips[j].clone()).collect(),
                    range,
                    notes: heard.iter().any(|c| t.keys(c)),
                    heard,
                });
            }
            Ok(())
        };
        match &order.what {
            What::Clips(all) => {
                let mut all = all.clone();
                all.sort_unstable();
                all.dedup();
                for own in all.chunk_by(|a, b| a.0 == b.0) {
                    add(own[0].0, own.iter().map(|c| c.1).collect(), None, true)?;
                }
            }
            What::Range(tracks, range) => {
                ensure!(range.0 < range.1, "Mark a stretch of time first");
                let mut all = tracks.clone();
                all.sort_unstable();
                all.dedup();
                let rests = |i: &usize| self.tracks.get(*i).is_none_or(|t| t.lane.rest.track);
                let awake: Vec<usize> = all.iter().copied().filter(|i| !rests(i)).collect();
                if let (true, Some(i)) = (awake.is_empty(), all.first()) {
                    add(*i, vec![], Some(*range), true)?;
                }
                // Notes may lie beside the audio and stay. They are meant where
                // there is nothing else.
                let plays = |i: &usize| {
                    let t = &self.tracks[*i];
                    let inside = |c: &&Clip| c.heard() && c.start < range.1 && c.end() > range.0;
                    let mut all = t.lane.clips.iter().filter(inside);
                    all.any(|c| !c.is_blank() && !t.keys(c))
                };
                let notes = !awake.iter().any(plays);
                for i in awake {
                    add(i, vec![], Some(*range), notes)?;
                }
            }
        }
        ensure!(!parts.is_empty(), "There is nothing here to split");
        ensure!(
            self.tracks.len() + parts.len() * order.ways.stems().len() <= MAX_TRACKS,
            "Track limit reached"
        );
        Ok(parts)
    }
    /// What to print for the parts with notes. Fails if that cannot be done.
    fn split_sound(&self, parts: &mut [Part], order: &Order) -> Result<Sound> {
        let mut from = self.phrased()?;
        let mut clips = vec![];
        for p in parts.iter().filter(|p| p.notes) {
            let t = from.tracks.get_mut(p.track).context("Select a clip")?;
            let Some((a, b)) = p.range else {
                let What::Clips(all) = &order.what else {
                    continue;
                };
                clips.extend(all.iter().filter(|c| c.0 == p.track));
                continue;
            };
            t.cut_covered((a, b));
            let mut all = vec![];
            for c in std::mem::take(&mut t.lane.clips) {
                match c.slice(a, b).filter(|_| c.heard()) {
                    Some(cut) => {
                        all.extend(c.slice(0, a));
                        clips.push((p.track, all.len()));
                        all.push(cut);
                        all.extend(c.slice(b, MAX_FRAMES));
                    }
                    None => all.push(c),
                }
            }
            t.lane.clips = all;
        }
        clips.sort_unstable();
        clips.dedup();
        for p in parts.iter_mut().filter(|p| p.notes) {
            let own = clips.iter().filter(|c| c.0 == p.track);
            p.clips = own.map(|c| from.tracks[c.0].lane.clips[c.1].clone()).collect();
        }
        let order = from.sound_order(&from.notes_among(&clips))?;
        Ok(Sound { from, order, clips })
    }
    /// The same order for this state of the project, if what it is about is
    /// still there.
    pub fn split_again(&self, plan: &Plan) -> Result<Order> {
        let mut clips = vec![];
        let mut tracks = vec![];
        let mut range = None;
        for p in &plan.parts {
            let (i, at) = self.find(p, plan.sound.as_deref())?;
            clips.extend(at.into_iter().map(|j| (i, j)));
            tracks.push(i);
            range = range.or(p.range);
        }
        Ok(Order {
            what: match range {
                Some(range) => What::Range(tracks, range),
                None => What::Clips(clips),
            },
            ways: plan.ways,
            quality: plan.quality,
        })
    }
    /// Where the track of a part and its clips are now.
    fn find(&self, p: &Part, from: Option<&Sound>) -> Result<(usize, Vec<usize>)> {
        let here = |i: usize| -> Option<Vec<usize>> {
            let t = self.tracks.get(i)?;
            if let Some(from) = from.filter(|_| p.notes) {
                return p.again(from.from.tracks.get(p.track)?, t);
            }
            let media = t.sounds()?;
            if media.origin() != p.media.origin() {
                return None;
            }
            let kept = |c: &Clip| unmoved(c, media, &p.media);
            if p.range.is_some() {
                let (_, heard) = taken(t, &[], p.range, false).ok()?;
                let heard: Vec<_> = heard.iter().filter(|c| !c.is_blank()).collect();
                let all = heard.len() == p.heard.len() && heard.iter().all(|c| kept(c));
                return (all && heard.iter().zip(&p.heard).all(|(a, b)| **a == *b)).then(Vec::new);
            }
            let mut out: Vec<usize> = vec![];
            for c in &p.clips {
                let all = || t.lane.clips.iter().enumerate();
                let free = |j: &usize| !out.contains(j);
                let exact = all().find(|(j, x)| free(j) && *x == c);
                let moved = || all().find(|(j, x)| free(j) && same(x, c));
                let (j, _) = exact.or_else(moved).filter(|(_, x)| kept(x))?;
                out.push(j);
            }
            Some(out)
        };
        // Two tracks often play the same notes, so the one that goes by the name
        // is asked first.
        let named = |i: &usize| p.notes && self.tracks.get(*i).is_some_and(|t| t.lane.name == p.name);
        let all = || std::iter::once(p.track).chain(0..self.tracks.len());
        let all = all().filter(named).chain(all());
        let mut all = all.filter_map(|i| Some((i, here(i)?)));
        let name = &p.name;
        all.next()
            .with_context(|| told!("What {name} plays changed meanwhile. Split it again", name))
    }
}

impl Plan {
    /// What to call it: the name of its track, or how many there are.
    pub fn name(&self) -> String {
        match &self.parts[..] {
            [one] => one.name.clone(),
            all => told!("{all} tracks", all = all.len()),
        }
    }
    /// The project and the order by which its notes are printed, if there are
    /// any.
    pub fn prints(&self) -> Option<(&Session, &bounce::Order)> {
        self.sound.as_ref().map(|s| (&s.from, &s.order))
    }
    /// The clips it is about, by the audio that they play, for a mark on them.
    pub fn about(&self, t: &Track, c: &Clip) -> bool {
        self.parts.iter().any(|p| {
            let known = match p.notes {
                true => t.lane.name == p.name,
                false => !t.keys(c) && t.media_of(c).origin() == p.media.origin(),
            };
            known
                && match p.range {
                    Some((a, b)) => c.heard() && c.start < b && c.end() > a,
                    None => p.clips.iter().any(|x| x == c || same(x, c)),
                }
        })
    }
    /// Work out the stems. Their audio goes to files in `dir`, which last as
    /// long as anything plays them.
    pub fn run(
        self: &Arc<Self>,
        hook: Option<&Hook>,
        dir: &Path,
        progress: &Progress,
    ) -> Result<Split> {
        let sounded = self.sound.as_ref().map(|s| {
            let new = s.from.sounded(&s.order, &s.clips, dir, progress)?;
            let part = |p: &Part| p.notes.then(|| p.sounded(&new));
            anyhow::Ok(self.parts.iter().map(part).collect::<Vec<_>>())
        });
        let sounded = sounded.transpose()?.unwrap_or_default();
        let part = |(k, p)| sounded.get(k).and_then(Option::as_ref).unwrap_or(p);
        let parts: Vec<&Part> = self.parts.iter().enumerate().map(part).collect();
        let mut total = 0;
        for p in &parts {
            let (used, _) = needed(&p.heard, p.media.frames);
            let sound = used.iter().map(|r| r.1 - r.0).sum();
            let renders = renders(&p.heard).iter().map(|w| w.1).sum::<u64>();
            let stems = self.ways.stems().len() as u64;
            total += job::weight(sound, self.quality) + renders * stems;
        }
        progress.begin(total);
        let (ways, quality) = (self.ways, self.quality);
        let mut out = Split {
            plan: self.clone(),
            all: vec![],
            mono: 0,
        };
        for part in parts {
            let done = part.run((ways, quality), hook, dir, progress)?;
            out.mono += usize::from(done.1);
            out.all.push(done.0);
        }
        Ok(out)
    }
}

/// Ranges of a track's media with sound as it was recorded that clips need,
/// and ranges with that and with what was stretched from it.
#[allow(clippy::type_complexity)]
fn needed(clips: &[Clip], frames: u64) -> (Vec<(u64, u64)>, Vec<(u64, u64)>) {
    let (mut sound, mut all) = (vec![], vec![]);
    for e in clips.iter().flat_map(|c| c.pieces()) {
        content::wanted(e, &mut all);
        let warp = e.elastic.as_ref();
        let own = match warp.filter(|w| w.cached().is_some()) {
            Some(w) => w.region(),
            None => {
                let ends = [e.fade_in, e.fade_out].into_iter().flatten();
                let own = (e.offset, e.offset + e.len);
                ends.fold(own, |a, f| (a.0.min(f.0), a.1.max(f.1)))
            }
        };
        let own = match warp {
            Some(w) => (own.0.min(w.region().0), own.1.max(w.region().1)),
            None => own,
        };
        sound.push((own.0.saturating_sub(SPARE), own.1 + SPARE));
    }
    all.extend(sound.iter().copied());
    for r in sound.iter_mut().chain(&mut all) {
        r.1 = r.1.min(frames);
    }
    (content::joined(&mut sound), content::joined(&mut all))
}
/// What clips play of stretched audio: each stretch once, with its length.
fn renders(clips: &[Clip]) -> Vec<(elastic::Warp, u64, u64)> {
    let mut all: Vec<(elastic::Warp, u64, u64)> = vec![];
    for e in clips.iter().flat_map(|c| c.pieces()) {
        let Some(w) = &e.elastic else { continue };
        if let Some((a, b)) = w.cached() {
            all.push((w.clone(), b - a, a));
        }
    }
    all.sort_by_key(|w| (std::cmp::Reverse(w.1), w.2));
    let mut out: Vec<(elastic::Warp, u64, u64)> = vec![];
    for w in all {
        if !out.iter().any(|o| o.2 <= w.2 && w.2 + w.1 <= o.2 + o.1) {
            out.push(w);
        }
    }
    out
}

/// Whether all that a clip plays is at the same place in both. Audio that was
/// added behind it does not matter.
fn unmoved(c: &Clip, a: &Media, b: &Media) -> bool {
    let mut used = vec![];
    c.pieces().iter().for_each(|e| content::wanted(e, &mut used));
    used.iter().all(|&(x, y)| a.places(x, y) == b.places(x, y))
}

impl Part {
    /// Where the clips of a part with notes are on a track, which was `old`. It
    /// goes by what the notes play, as they are in no file. All of them may have
    /// moved along the song, but only together.
    fn again(&self, old: &Track, now: &Track) -> Option<Vec<usize>> {
        let alike = |c: &Clip, x: &Clip| match old.keys(c) {
            true => c.len == x.len && now.keys(x) && played(old, c) == played(now, x),
            false => {
                let (a, b) = (now.media_for(Kind::Audio), old.media_for(Kind::Audio));
                let known = !now.keys(x) && (x == c || same(x, c));
                known && a.origin() == b.origin() && unmoved(x, a, b)
            }
        };
        if let Some((a, b)) = self.range {
            let mut now = now.clone();
            now.cut_covered((a, b));
            let (_, heard) = taken(&now, &[], self.range, true).ok()?;
            let heard: Vec<_> = heard.iter().filter(|c| !c.is_blank()).collect();
            let mut pairs = self.clips.iter().zip(&heard);
            let all = heard.len() == self.clips.len()
                && pairs.all(|(c, x)| c.start == x.start && alike(c, x));
            return all.then(Vec::new);
        }
        let mut out: Vec<usize> = vec![];
        let mut by = None;
        for c in &self.clips {
            let free = |x: &(usize, &Clip)| {
                let went = x.1.start as i64 - c.start as i64;
                x.1.heard() && !out.contains(&x.0) && by.is_none_or(|by| by == went)
            };
            let all = || now.lane.clips.iter().enumerate().filter(free);
            let stayed = all().find(|(_, x)| x.start == c.start && alike(c, x));
            let (j, x) = stayed.or_else(|| all().find(|(_, x)| alike(c, x)))?;
            by = Some(x.start as i64 - c.start as i64);
            out.push(j);
        }
        Some(out)
    }
    /// The same part with the sound of its notes.
    fn sounded(&self, by: &bounce::Sounded) -> Self {
        let t = &by.session.tracks[self.track];
        let own = by.clips.iter().filter(|c| c.0 == self.track);
        Self {
            track: self.track,
            media: t.media_for(Kind::Audio).clone(),
            name: self.name.clone(),
            clips: self.clips.clone(),
            range: self.range,
            heard: own.map(|c| t.lane.clips[c.1].clone()).collect(),
            notes: true,
        }
    }
    /// The stems, and whether its sides are the same.
    fn run(
        &self,
        (ways, quality): (Ways, Quality),
        hook: Option<&Hook>,
        dir: &Path,
        progress: &Progress,
    ) -> Result<(Done, bool)> {
        let (sound, all) = needed(&self.heard, self.media.frames);
        let place = |at: u64| {
            let mut before = 0;
            for &(a, b) in &all {
                if at <= b {
                    return before + at.max(a) - a;
                }
                before += b - a;
            }
            before
        };
        let kept = |at: u64| all.iter().any(|&(a, b)| (a..b).contains(&at));
        let frames: u64 = all.iter().map(|r| r.1 - r.0).sum();
        // The same list for every clip that shares one.
        let mut lists: Vec<(List, List)> = vec![];
        let mut clips = vec![];
        for c in &self.heard {
            let mut c = Clip {
                audio: false,
                takes: None,
                turn: None,
                launch: None,
                ..c.clone()
            };
            match &mut c.reel {
                Some(r) => r.set(renewed(r, &mut lists, |e| {
                    content::relocated(e, &place, &kept)
                })),
                None => c = content::relocated(&c, &place, &kept),
            }
            clips.push(c);
        }
        // The others that one was linked to may have stayed behind.
        let alone: Vec<bool> = clips
            .iter()
            .map(|c| clips.iter().filter(|x| x.linked_to(c)).count() == 1)
            .collect();
        for (c, _) in clips.iter_mut().zip(alone).filter(|x| x.1) {
            c.set_link(0);
        }

        let count = ways.stems().len();
        let tapes = (0..count)
            .map(|_| Tape::new(dir))
            .collect::<Result<Vec<_>>>()?;
        let files = tapes.iter().map(Tape::file).collect::<Result<Vec<_>>>()?;
        for f in &files {
            f.set_len(frames * 8)?;
        }
        let mut bytes = vec![];
        let mut put = |stem: usize, at: u64, x: &[f32]| -> Result<()> {
            bytes.clear();
            bytes.extend(x.iter().flat_map(|x| x.to_le_bytes()));
            files[stem]
                .write_all_at(&bytes, at * 8)
                .context("Not enough space for the stems")
        };
        let mut mono = true;
        for &(a, b) in &sound {
            let to = place(a);
            let mut out = |stem: usize, at: u64, x: &[f32]| put(stem, to + at, x);
            match hook {
                Some(hook) => {
                    hook::separate(hook, &self.media, (a, b), ways, dir, progress, &mut out)?;
                    progress.step(job::weight(b - a, quality))?;
                }
                None => {
                    let what = (ways, quality);
                    let threads = job::threads();
                    job::separate(&self.media, (a, b), what, threads, progress, &mut out)?;
                }
            }
            mono = mono && job::mono(&self.media, (a, b))?;
        }
        let whole = |tape: &Tape| -> Result<Arc<Media>> {
            let rest = import_rest()?;
            let mut build = Build::new(&rest.media, 0);
            build.attach(tape, 0, frames)?;
            Ok(Arc::new(build.finish()?))
        };
        let again = renders(&clips);
        let mut media = vec![];
        for (stem, tape) in tapes.iter().enumerate() {
            let mut own = whole(tape)?;
            if !again.is_empty() {
                for (warp, len, at) in &again {
                    let new = stretched(warp, &own, progress)?;
                    let mut reader = new.reader()?;
                    let mut block = vec![0f32; 1 << 15];
                    for i in (0..*len).step_by(block.len() / 2) {
                        let n = (len - i).min(block.len() as u64 / 2) as usize * 2;
                        reader.read(own.frames + i, &mut block[..n])?;
                        put(stem, at + i, &block[..n])?;
                    }
                    progress.step(*len)?;
                }
                // Its outline is of all that is in it now.
                own = whole(tape)?;
            }
            media.push(own);
        }
        let fresh = |e: &Clip| {
            let mut e = e.clone();
            e.elastic.iter_mut().for_each(elastic::Warp::renew);
            e
        };
        let mut lists = vec![];
        for c in &mut clips {
            match &mut c.reel {
                Some(r) => r.set(renewed(r, &mut lists, fresh)),
                None => *c = fresh(c),
            }
        }
        Ok((Done { clips, media }, mono && hook.is_none()))
    }
}
/// The list of a reel with every event changed, the same one for the same one.
fn renewed(r: &Reel, known: &mut Vec<(List, List)>, f: impl Fn(&Clip) -> Clip) -> List {
    let old = r.shared();
    if let Some(k) = known.iter().find(|k| k.0.is(&old)) {
        return k.1.clone();
    }
    let new = List::new(old.iter().map(f).collect());
    known.push((old, new.clone()));
    new
}
/// Stretch once more, and stop as soon as the whole split is to stop.
fn stretched(warp: &elastic::Warp, media: &Arc<Media>, progress: &Progress) -> Result<Arc<Media>> {
    let inner = Progress::default();
    std::thread::scope(|s| {
        let work = s.spawn(|| warp.clone().again(media, &inner));
        while !work.is_finished() {
            if progress.cancelled() {
                inner.cancel();
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let done = work.join();
        done.unwrap_or_else(|_| Err(anyhow!("The split stopped")))
    })
}

/// Whether a folder can take over all that a track does to its sound, so that
/// it acts on the stems together as it did on their source.
fn folds(l: &Lane, clips: &[Clip]) -> bool {
    // A folder has its devices behind all of its tracks, so clips could not go
    // past them there.
    let past = !l.sound.modules.is_empty() && clips.iter().any(|c| c.past);
    let older = past
        || l.fx != Fx::Dry
        || !l.chain.is_empty()
        || l.modular.active()
        || l.plugin.is_some()
        || l.rig.is_some()
        || l.send != 0.
        || l.group != 0
        || l.bus
        || l.duck;
    // A clip can move a device while it plays. A folder has no clips, so such a
    // device has to stay with them.
    let mut moved = clips.iter().flat_map(|c| &c.curves);
    // Neither has it events that could carry a curve for one.
    let events = clips.iter().flat_map(|c| c.carrying());
    let mut along = events.flat_map(|e| e.carry().traces());
    let moved = moved.any(|c| follows(&c.param)) || along.any(|t| follows(&t.to));
    let swept = launcher::sweeps::curves(&l.sweeps);
    let room = l.curves.iter().chain(swept).any(|c| *c.param.base() == Param::Room);
    !older && !moved && !room && l.modulation.list.is_empty()
}
/// Whether a curve belongs to what the folder takes over.
fn follows(p: &Param) -> bool {
    p.strip() || matches!(p.base(), Param::Module { .. } | Param::Hosted { .. })
}
/// The lanes and switches of the source for those of its settings that go to
/// the folder, or for the others.
fn shelf_of(l: &Lane, folder: bool) -> Shelf {
    let mut own = l.strands.clone();
    own.rename(|p| follows(p) == folder);
    // Pages of remote controls go with what they turn.
    let held = |p: &control::Page| p.slots.iter().any(Option::is_some);
    own.remotes.0.retain(held);
    own
}

impl Session {
    /// Put stems on new tracks. Returns the new folders and where their tracks
    /// are, from top to bottom.
    pub fn place_stems(&mut self, split: &Split) -> Result<Vec<(u16, Vec<usize>)>> {
        let mut next = self.clone();
        let end = self.course();
        let plan = &split.plan;
        let stems = plan.ways.stems();
        ensure!(
            next.tracks.len() + split.all.len() * stems.len() <= MAX_TRACKS,
            "Track limit reached"
        );
        let mut places = vec![];
        for (d, part) in split.all.iter().zip(&plan.parts) {
            let (i, at) = next.find(part, plan.sound.as_deref())?;
            ensure!(
                places.iter().all(|p: &(usize, _, _, _)| p.0 != i),
                "The clips are on one track now. Split them again"
            );
            places.push((i, at, d, part));
        }
        // From the last one on, so that the places of others stay the same.
        places.sort_by_key(|p| std::cmp::Reverse(p.0));
        let mut out: Vec<(u16, Vec<usize>)> = vec![];
        for (i, at, d, part) in places {
            if part.notes {
                // What lies under them stays unheard.
                next.keep_hidden([i]);
                let t = &mut next.tracks[i];
                let chosen: Vec<_> = match part.range {
                    Some(range) => vec![range],
                    None => at.iter().map(|&j| (t.lane.clips[j].start, t.lane.clips[j].end())).collect(),
                };
                chosen.into_iter().for_each(|span| t.cut_covered(span));
            }
            let (lane, heard) = taken(&next.tracks[i], &at, part.range, part.notes)?;
            let pace = next.pace();
            // The stems have nothing to do with notes that lie beside it.
            let source = next.tracks[i].heard_alone(pace)?.lane;
            next.tracks[i].lane = lane;
            // They may have moved along the song.
            let heard: Vec<u64> = heard
                .iter()
                .filter(|c| !c.is_blank())
                .map(|c| c.start)
                .collect();
            let mut clips = d.clips.clone();
            if part.notes {
                // Those that lay side by side are one print.
                let was = part.clips.iter().find(|c| !c.is_blank()).map_or(0, |c| c.start);
                let now = heard.first().copied().unwrap_or(was);
                clips.iter_mut().for_each(|c| c.start = c.start + now - was);
            } else {
                clips.iter_mut().zip(heard).for_each(|(c, start)| c.start = start);
            }
            let folded = folds(&source, &clips);
            let tracks: Vec<Track> = stems
                .iter()
                .zip(&d.media)
                .map(|(stem, media)| stem_track(self, &source, *stem, media, &clips, folded))
                .collect();
            let count = tracks.len();
            next.keep_colors();
            let above = i + 1;
            next.tracks.splice(above..above, tracks);
            let new: Vec<usize> = (above..above + count).collect();
            let plain = next.clone();
            let (id, map) = next.fold_tracks(&new, &source.name)?;
            if folded && next.hand_over(id, &source).is_err() {
                // The folder has no bus, or that cannot do all of it. Each of
                // the tracks gets what the source has, then.
                next = plain;
                for (k, stem) in new.iter().zip(stems) {
                    let media = next.tracks[*k].media.clone();
                    next.tracks[*k] = stem_track(self, &source, *stem, &media, &clips, false);
                }
                next.fold_tracks(&new, &source.name)?;
            }
            // Whatever the source was marked as, the folder is.
            if let Some(f) = next.folder_mut(id) {
                f.stem.clone_from(&source.stem);
            }
            for o in &mut out {
                o.1.iter_mut().for_each(|k| *k += count);
            }
            out.push((id, new.iter().map(|k| map[*k]).collect()));
        }
        out.reverse();
        if split.plan.sound.is_some() {
            next.keep_course(end)?;
        }
        next.settle_folders();
        next.check_whole()?;
        *self = next;
        Ok(out)
    }
    /// Let the bus of a folder do what a track does behind its envelopes.
    fn hand_over(&mut self, folder: u16, l: &Lane) -> Result<()> {
        let id = self.folder(folder).map_or(0, |f| f.bus);
        let bus = self.routing.buses.iter_mut().find(|b| b.id == id);
        let b = bus.filter(|_| id != 0).context("This folder has no bus")?;
        (b.gain, b.pan) = (l.volume as f32, l.pan as f32);
        (b.mute, b.solo) = (l.mute, l.solo);
        b.output = l.routing.output;
        b.sends = l.routing.sends.clone();
        b.dynamics = l.routing.dynamics;
        (b.safe, b.side) = (l.routing.safe, l.routing.side);
        b.effects = l.sound.clone();
        let own = l.curves.iter().filter(|c| follows(&c.param));
        b.curves = own.cloned().collect();
        b.sweeps = launcher::sweeps::only(&l.sweeps, follows);
        let mut shelf = shelf_of(l, true);
        // Nothing lies over the clips of a folder, so that has a lane instead.
        if let Some(p) = shelf.cover.take() {
            let shut = shelf.shut;
            shelf.open(&p);
            shelf.shut = shut;
        }
        // A folder keeps the pages of its bus.
        let pages = std::mem::take(&mut shelf.remotes);
        if let Some(f) = self.folder_mut(folder) {
            f.remotes = pages;
        }
        self.with_shelf(Owner::Bus(id), |s| *s = shelf);
        self.check_whole()
    }
}
/// A new track with one of the stems. What a folder does is left out.
fn stem_track(
    s: &Session,
    source: &Lane,
    stem: Stem,
    media: &Arc<Media>,
    clips: &[Clip],
    folded: bool,
) -> Track {
    let mut t = Track::whole(stem.name().into(), media.clone());
    let mut l = Lane {
        name: stem.name().into(),
        clips: clips.to_vec(),
        slots: None,
        solo: false,
        feed: None,
        has_appended_audio: true,
        effect_print: None,
        midi: Default::default(),
        look: Default::default(),
        record: Default::default(),
        comment: String::new(),
        comp_group: 0,
        ..source.clone()
    };
    l.look.height = source.look.height;
    if folded {
        l.strands = shelf_of(source, false);
    }
    // What was switched off stays off. The same lanes under each of the stems
    // would only take up room, so they are put away.
    l.strands.shut |= !l.strands.rows.is_empty();
    l.stem = Some(stem.kind());
    (l.routing.id, l.routing.cue) = (0, false);
    if folded {
        l.sound = Default::default();
        l.routing = Default::default();
        l.routing.output = s.folder_output(source.folder);
        (l.volume, l.pan, l.mute) = (1., 0., false);
        l.curves.retain(|c| !follows(&c.param));
        l.sweeps = launcher::sweeps::only(&l.sweeps, |p| !follows(p));
    }
    t.lane = l;
    t
}

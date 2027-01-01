// SPDX-License-Identifier: GPL-3.0-or-later
//! Stretched sound for the voices of an instrument.
//!
//! A clip has one map, and its sound is stored. A note can have any pitch and
//! begin at any time, so nothing of it is stored: every voice has a machine of
//! its own that makes what is heard next from the recording in memory. It is
//! the same machine as that of a clip, so both make the same bits.
//!
//! What a machine has to know is worked out before anything plays, for every
//! key and for every tempo that there can be. That is a [`Kit`]. A recording
//! that loops has up to three legs: the way to the end of its loop, one round,
//! which is made again and again, and what follows once the key is up. Each leg
//! begins and ends with the untouched source, as all parts do, so they meet
//! without a seam.
use super::{
    super::onsets::{self, Analysis},
    live::hands,
    steps::{Done, Machine, Out, Room},
    *,
};
use std::sync::{Mutex, Weak};

#[cfg(test)]
#[path = "voice_tests.rs"]
mod tests;

/// A recording in memory as an instrument plays it: turned round, or with its
/// loop written out one round after the other.
pub(crate) trait Ground: Send + Sync {
    /// Frames from `from` on, with silence where there are none. Once the loop
    /// was `left`, what it ends with follows the first round.
    fn read(&self, left: bool, from: i64, out: &mut [f32]);
    /// Different for all that are there at the same time.
    fn key(&self) -> Vec<i64>;
    /// Bytes that it keeps in memory.
    fn size(&self) -> usize;
}
/// What is to be made of it. Places are frames of the recording as it is heard.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Spec {
    /// The way to its end, or to the end of its loop.
    pub way: (u64, u64),
    /// Frames of one round, and of what follows when the loop is left.
    pub round: Option<(u64, Option<u64>)>,
    pub turned: bool,
    pub style: Style,
    /// In order, and how much longer than the recording it can be.
    pub cents: Vec<i32>,
    pub ratios: Vec<f64>,
}
impl Style {
    /// Whether the voices of an instrument can play in this mode. Mix takes
    /// longer than it lasts and cannot be made in steps.
    pub fn sounds_in_voices(&self) -> bool {
        self.valid() && self.mode != Mode::Mix
    }
}
impl Style {
    /// How many voices one counts as: in Stretch it takes at least twice as long
    /// as in any other mode.
    pub fn weight(&self) -> u8 {
        if self.mode == Mode::Stretch {
            2
        } else {
            1
        }
    }
}
impl Mode {
    /// Those that voices can play.
    pub const VOICES: [Self; 8] = [
        Self::Stretch,
        Self::Raw,
        Self::Slice,
        Self::Grain,
        Self::Voice,
        Self::Light,
        Self::Cycle,
        Self::Hits,
    ];
}
/// Shorter rounds are made several at once, in milliseconds. One that can be
/// left ends sooner.
const ROUND: (f32, f32) = (500., 125.);
const FASTEST: f64 = 1. / 16.;
const SLOWEST: f64 = 16.;

/// What is known of a recording, whatever is made of it.
struct Heard {
    hits: Option<Analysis>,
    voice: Option<Arc<tracker::Voice>>,
}
impl Heard {
    fn new(
        ground: &dyn Ground,
        left: bool,
        region: (u64, u64),
        asks: (bool, bool),
    ) -> Result<Self> {
        let feed = || Ok(Feed::over(ground, left, region));
        let calm = Progress::default();
        Ok(Self {
            hits: match asks.0 {
                true => Some(onsets::analyze_from(&feed, region, &calm)?),
                false => None,
            },
            voice: match asks.1 {
                true => Some(Arc::new(tracker::find(&feed, Rate::FILE, region, &calm)?)),
                false => None,
            },
        })
    }
}
/// One way through a piece of the recording.
struct Leg {
    score: Score,
    /// Where each part begins, and the end.
    at: Vec<u64>,
}
impl Leg {
    fn new(
        heard: &Heard,
        spec: &Spec,
        (span, last): ((u64, u64), bool),
        (ratio, cents): (f64, i32),
    ) -> Self {
        let len = ((span.1 - span.0) as f64 * ratio).round().max(1.) as u64;
        let anchors = [(span.0, 0), (span.1, len)];
        let mut recipe = Recipe {
            rate: Rate::FILE,
            region: span,
            mirror: None,
            style: spec.style,
            cents,
            bend: vec![],
            formant: 0,
            glide: vec![],
            throat: vec![],
            curves: vec![],
            cells: vec![],
            voice: heard.voice.clone(),
        };
        let strong = |sense| heard.hits.as_ref().map_or(vec![], |h| h.strong(sense));
        let parts = recipe.settle(&anchors, &[], strong);
        let at = parts.iter().map(|p| p.t.0).chain([len]).collect();
        let mut score = Score::new(recipe, parts, &anchors);
        score.lands = !last;
        Self { score, at }
    }
    fn len(&self) -> u64 {
        self.at[self.at.len() - 1]
    }
    fn part(&self, at: u64) -> usize {
        self.at
            .partition_point(|a| *a <= at)
            .clamp(1, self.at.len() - 1)
            - 1
    }
}
const WAY: usize = 0;
const ROUNDS: usize = 1;
const AFTER: usize = 2;
/// One pitch at one speed.
type Tune = [Option<Leg>; 3];
/// All that voices can play of one recording.
pub(crate) struct Kit {
    ground: Arc<dyn Ground>,
    spec: Spec,
    region: (u64, u64),
    /// By speed, and then by pitch.
    tunes: Vec<Tune>,
    /// What each of them begins with, where a note could not wait for it.
    heads: Vec<Vec<f32>>,
    /// What a machine needs that plays them.
    room: Room,
}
/// The kits that there are. Those that were asked for last stay a while after
/// nothing plays them any more: a song that is stopped and played again, or
/// written to a file, would have to wait for all of them otherwise.
struct Shelf {
    all: Vec<(Vec<i64>, Spec, Weak<Kit>)>,
    /// With their size, the last one at the end.
    last: Vec<(usize, Arc<Kit>)>,
}
/// Bytes of kits that nothing may be playing.
const SHELF: usize = 128 << 20;
static KITS: Mutex<Shelf> = Mutex::new(Shelf {
    all: vec![],
    last: vec![],
});
impl Shelf {
    fn find(&mut self, key: &[i64], spec: &Spec) -> Option<Arc<Kit>> {
        self.all.retain(|k| k.2.strong_count() > 0);
        let mut all = self.all.iter().filter(|k| k.0 == key && k.1 == *spec);
        all.find_map(|k| k.2.upgrade())
    }
    /// Keep it in front of the others, and give back what has no room.
    fn keep(&mut self, kit: &Arc<Kit>, most: usize) -> Vec<(usize, Arc<Kit>)> {
        self.last.retain(|k| !Arc::ptr_eq(&k.1, kit));
        self.last.push((kit.size(), kit.clone()));
        let mut room = most;
        let fits = |k: &&(usize, Arc<Kit>)| {
            let some = k.0 <= room;
            room = room.saturating_sub(k.0);
            some
        };
        let stay = self.last.iter().rev().take_while(fits).count();
        self.last.drain(..self.last.len() - stay).collect()
    }
}

impl Kit {
    /// What is there already is used again, so that an edit of something else
    /// costs nothing.
    pub fn of(ground: Arc<dyn Ground>, spec: Spec) -> Result<Arc<Self>> {
        let key = ground.key();
        let lock = || KITS.lock().unwrap_or_else(|e| e.into_inner());
        let there = lock().find(&key, &spec);
        let kit = match there {
            Some(kit) => kit,
            None => {
                let kit = Arc::new(Self::new(ground, spec)?.begun()?);
                let weak = Arc::downgrade(&kit);
                lock().all.push((key, kit.spec.clone(), weak));
                kit
            }
        };
        // What goes is let go of without holding up others.
        let gone = lock().keep(&kit, SHELF);
        drop(gone);
        Ok(kit)
    }
    /// About the memory that it takes, with its recording.
    fn size(&self) -> usize {
        let parts: usize = self.scores().map(|s| s.parts.len()).sum();
        let heads: usize = self.heads.iter().map(Vec::len).sum();
        let tunes = self.tunes.len() * size_of::<Tune>() + parts * size_of::<Part>();
        self.ground.size() + tunes + heads * size_of::<f32>()
    }
    fn new(ground: Arc<dyn Ground>, mut spec: Spec) -> Result<Self> {
        let (a, b) = spec.way;
        ensure!(a < b && !spec.cents.is_empty(), "Nothing to stretch");
        ensure!(spec.style.sounds_in_voices(), "Notes cannot play this mode");
        for r in &mut spec.ratios {
            *r = r.clamp(FASTEST, SLOWEST);
        }
        ensure!(!spec.ratios.is_empty(), "Nothing to stretch");
        let mode = spec.style.mode;
        let asks = (
            // Backwards there are no attacks to protect.
            !(matches!(mode, Mode::Raw | Mode::Grain) || mode == Mode::Stretch && spec.turned),
            mode == Mode::Voice,
        );
        // A short round is over before it pays to begin one.
        let round = spec.round.map(|(len, after)| {
            let least = if after.is_some() { ROUND.1 } else { ROUND.0 };
            let least = Rate::FILE.ms(least) as u64;
            len.max(1) * least.div_ceil(len.max(1)).max(1)
        });
        let region = (a, b + round.map_or(0, |r| r * 2));
        let heard = Heard::new(&*ground, false, region, asks)?;
        let after = match (round, spec.round.and_then(|r| r.1)) {
            (Some(_), Some(len)) => {
                let end = (a, b + len.max(1));
                Some((end, Heard::new(&*ground, true, end, asks)?))
            }
            _ => None,
        };
        let count = spec.ratios.len() * spec.cents.len();
        let next = std::sync::atomic::AtomicUsize::new(0);
        let work = || {
            let mut own = vec![];
            loop {
                let i = next.fetch_add(1, Relaxed);
                if i >= count {
                    return own;
                }
                let n = spec.cents.len();
                let how = (spec.ratios[i / n], spec.cents[i % n]);
                let leg = |heard, span| Leg::new(heard, &spec, span, how);
                let tune: Tune = [
                    Some(leg(&heard, ((a, b), round.is_none()))),
                    round.map(|r| leg(&heard, ((b, b + r), false))),
                    after
                        .as_ref()
                        .map(|(end, heard)| leg(heard, ((b, end.1), true))),
                ];
                own.push((i, tune));
            }
        };
        let mut tunes = std::thread::scope(|s| {
            let all: Vec<_> = (1..hands().min(count)).map(|_| s.spawn(work)).collect();
            let mut own = work();
            for h in all {
                own.extend(h.join().ok()?);
            }
            Some(own)
        })
        .context("Stretch worker stopped")?;
        tunes.sort_by_key(|t| t.0);
        let tunes: Vec<Tune> = tunes.into_iter().map(|t| t.1).collect();
        let legs = tunes.iter().flatten().flatten();
        let room = Room::of(legs.map(|l| &l.score));
        Ok(Self {
            ground,
            spec,
            region: (a, if round.is_some() { u64::MAX / 4 } else { b }),
            tunes,
            heads: vec![],
            room,
        })
    }
    /// Make what the tunes begin with. In Stretch a machine works out most of a
    /// part before the first frame that is not the source itself, and a chord
    /// would want all of that at once.
    fn begun(mut self) -> Result<Self> {
        let count = self.tunes.len();
        if self.spec.style.mode != Mode::Stretch || count > HEADS {
            return Ok(self);
        }
        let next = std::sync::atomic::AtomicUsize::new(0);
        let work = || -> Result<Vec<(usize, Vec<f32>)>> {
            let (mut own, mut machine) = (vec![], Machine::new(&self.room));
            let mut raw = Out::new(CHUNK);
            loop {
                let i = next.fetch_add(1, Relaxed);
                let Some(tune) = self.tunes.get(i) else {
                    return Ok(own);
                };
                let leg = tune[WAY].as_ref().context("Missing leg")?;
                let most = (leg.len() as usize - 1).min(AHEAD) * 2;
                let (mut out, mut part) = (Vec::with_capacity(most), 0);
                let mut feed = Feed::over(&*self.ground, false, self.region);
                while out.len() < most {
                    raw.clear();
                    machine.begin(&leg.score, part, 0)?;
                    let long = (leg.at[part + 1] - leg.at[part]) as usize * 2;
                    let end = (out.len() + long).min(most);
                    while out.len() < end {
                        machine.step(&leg.score, &mut feed, &mut raw)?;
                        let n = raw.all().len().min(end - out.len());
                        out.extend_from_slice(&raw.all()[..n]);
                        raw.take(n / 2);
                    }
                    part += 1;
                }
                own.push((i, out));
            }
        };
        let mut all = std::thread::scope(|s| {
            let others: Vec<_> = (1..hands().min(count)).map(|_| s.spawn(work)).collect();
            let mut own = work()?;
            for h in others {
                own.extend(h.join().ok().context("Stretch worker stopped")??);
            }
            Ok::<_, anyhow::Error>(own)
        })?;
        all.sort_by_key(|h| h.0);
        self.heads = all.into_iter().map(|h| h.1).collect();
        Ok(self)
    }
    /// See `Style::weight`.
    pub fn weight(&self) -> u8 {
        self.spec.style.weight()
    }
    fn scores(&self) -> impl Iterator<Item = &Score> {
        self.tunes.iter().flatten().flatten().map(|l| &l.score)
    }
    /// The pitch that is nearest to one in cents.
    pub fn cents(&self, cents: f32) -> i32 {
        self.spec.cents[self.pitch(cents)]
    }
    fn pitch(&self, cents: f32) -> usize {
        let far = |c: i32| (c as f32 - cents).abs();
        let all = &self.spec.cents;
        let i = all.partition_point(|c| (*c as f32) < cents);
        match i {
            0 => 0,
            i if i == all.len() || far(all[i - 1]) <= far(all[i]) => i - 1,
            i => i,
        }
    }
    fn speed(&self, ratio: f64) -> usize {
        let far = |r: f64| (r / ratio).xln().abs();
        let all = self.spec.ratios.iter().enumerate();
        all.min_by(|a, b| far(*a.1).total_cmp(&far(*b.1)))
            .map_or(0, |r| r.0)
    }
    /// Frames until it is over, or none if it goes on.
    pub fn lasts(&self) -> Option<u64> {
        let all = self.tunes.iter().filter_map(|t| t[WAY].as_ref());
        match self.spec.round {
            Some(_) => None,
            None => all.map(Leg::len).max(),
        }
    }
}

/// Frames that are made ahead of what is heard, so that the work for a part is
/// spread over the one before it.
const AHEAD: usize = 2 * CHUNK;
/// Frames that are kept at hand: those, what one step can add to them, and some
/// that were heard.
const WINDOW: usize = AHEAD + 3 * CHUNK;
/// While that is not reached, a step is taken whenever so many frames went by.
/// One step lays down twice as many.
const PACE: u64 = 128;
/// Steps that are not worth to be spread.
const FEW: u64 = 2;
/// Most pitches and speeds of one recording whose beginnings are kept.
const HEADS: usize = 512;
/// What is made now.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Spot {
    pitch: usize,
    speed: usize,
    leg: usize,
    part: usize,
    /// Frames of the part so far.
    at: u64,
}
/// The state of one voice, and all the room that it needs. Places are frames at
/// the rate of files since it began.
pub(crate) struct Player {
    kit: Option<Arc<Kit>>,
    machine: Machine,
    raw: Out,
    /// Made frames from `base` on.
    window: Vec<f32>,
    base: u64,
    spot: Spot,
    /// Frames of the machine that nobody wants.
    waste: u64,
    /// The machine has to be sent there first.
    cold: bool,
    left: bool,
    over: bool,
    /// Speed of the rounds that follow.
    next: usize,
    /// The leg is made, and nothing follows it yet.
    ended: bool,
    /// What lies from this frame on was made before it was known what follows:
    /// this leg at this speed, if nothing changes until then.
    guess: Option<(u64, Option<(usize, usize)>)>,
    /// A share of a step that is due.
    debt: f64,
}
impl Clone for Player {
    fn clone(&self) -> Self {
        let none = Room::default();
        let room = self.kit.as_ref().map_or(&none, |k| &k.room);
        let mut new = Self::with(Machine::new(room));
        new.clone_from(self);
        new
    }
    /// Both must have been made for the same kits. The machine is sent to where
    /// the other one is, from which on it makes the same.
    fn clone_from(&mut self, old: &Self) {
        self.kit.clone_from(&old.kit);
        self.window.clear();
        self.window.extend_from_slice(&old.window);
        (self.base, self.spot) = (old.base, old.spot);
        (self.left, self.over, self.next) = (old.left, old.over, old.next);
        (self.ended, self.guess, self.debt) = (old.ended, old.guess, old.debt);
        self.cold = true;
    }
}
impl Player {
    /// For any of these kits.
    pub fn new(kits: &[Arc<Kit>]) -> Self {
        let all = kits.iter().fold(Room::default(), |r, k| r.join(&k.room));
        Self::with(Machine::new(&all))
    }
    fn with(machine: Machine) -> Self {
        Self {
            kit: None,
            machine,
            raw: Out::new(CHUNK),
            window: Vec::with_capacity(WINDOW * 2),
            base: 0,
            spot: Spot {
                pitch: 0,
                speed: 0,
                leg: WAY,
                part: 0,
                at: 0,
            },
            waste: 0,
            cold: true,
            left: false,
            over: true,
            next: 0,
            ended: false,
            guess: None,
            debt: 0.,
        }
    }
    /// Play from a share of the way on, and go by the pitch and the speed that
    /// are nearest.
    pub fn begin(&mut self, kit: &Arc<Kit>, (cents, ratio): (f32, f64), late: f32) {
        let (pitch, speed) = (kit.pitch(cents), kit.speed(ratio));
        self.kit = Some(kit.clone());
        self.window.clear();
        self.base = 0;
        (self.cold, self.left, self.over) = (true, false, false);
        (self.ended, self.guess) = (false, None);
        self.next = speed;
        self.spot = Spot {
            pitch,
            speed,
            leg: WAY,
            part: 0,
            at: 0,
        };
        if let Some(leg) = self.leg() {
            let mut at = (leg.len() as f64 * late.clamp(0., 1.) as f64) as u64;
            let head = kit.heads.get(speed * kit.spec.cents.len() + pitch);
            let head = head.filter(|_| at == 0).map_or(&[][..], |h| h);
            at += head.len() as u64 / 2;
            let part = leg.part(at);
            let from = at - leg.at[part];
            (self.spot.part, self.spot.at) = (part, from);
            self.window.extend_from_slice(head);
        }
    }
    /// The pitch that it goes by, in cents.
    pub fn cents(&self) -> i32 {
        let kit = self.kit.as_ref();
        kit.map_or(0, |k| k.spec.cents[self.spot.pitch])
    }
    /// Rounds that begin from now on are at the speed nearest to this.
    pub fn pace(&mut self, ratio: f64) {
        if let Some(kit) = self.kit.as_ref().filter(|k| k.spec.ratios.len() > 1) {
            self.next = kit.speed(ratio);
        }
    }
    /// The loop ends with this round.
    pub fn leave(&mut self) {
        self.left = true;
    }
    fn end(&self) -> u64 {
        self.base + self.window.len() as u64 / 2
    }
    fn leg(&self) -> Option<&Leg> {
        let Spot {
            pitch, speed, leg, ..
        } = self.spot;
        let kit = self.kit.as_ref()?;
        let tune = kit.tunes.get(speed * kit.spec.cents.len() + pitch)?;
        tune[leg].as_ref()
    }
    /// Frames of the part that is made now.
    fn long(&self) -> u64 {
        let part = self.spot.part;
        self.leg().map_or(0, |l| l.at[part + 1] - l.at[part])
    }
    /// The leg that comes after one, and its speed.
    fn follows(&self, leg: usize) -> Option<(usize, usize)> {
        let after = self.kit.as_ref()?.spec.round?.1;
        match leg {
            AFTER => None,
            _ if self.left && after.is_some() => Some((AFTER, self.next)),
            _ => Some((ROUNDS, self.next)),
        }
    }
    /// Begin a leg, or stop.
    fn go(&mut self, to: Option<(usize, usize)>) {
        (self.cold, self.ended) = (true, false);
        match to {
            Some((leg, speed)) => {
                self.over = false;
                self.spot = Spot {
                    leg,
                    speed,
                    part: 0,
                    at: 0,
                    ..self.spot
                };
            }
            None => self.over = true,
        }
    }
    /// The part is made.
    fn turn(&mut self) {
        let parts = self.leg().map_or(0, |l| l.score.parts.len());
        if self.spot.part + 1 < parts {
            self.cold = true;
            self.spot.at = 0;
            self.spot.part += 1;
        } else {
            self.ended = true;
        }
    }
    /// What lies before this frame is heard now, so what follows a leg there is
    /// no longer a guess.
    fn decide(&mut self, to: u64) {
        let Some((from, guess)) = self.guess.filter(|g| g.0 < to) else {
            return;
        };
        self.guess = None;
        // A guess is never about what follows the end.
        let now = self.follows(ROUNDS);
        if now != guess {
            self.window.truncate((from - self.base) as usize * 2);
            self.go(now);
        }
    }
    /// Let the machine work on. Returns false if there is nothing more to do.
    fn work(&mut self) -> Result<bool> {
        if self.ended && !self.over {
            self.go(self.follows(self.spot.leg));
        }
        let Some(kit) = self.kit.as_ref().filter(|_| !self.over) else {
            return Ok(false);
        };
        let Spot {
            pitch,
            speed,
            leg,
            part,
            at,
        } = self.spot;
        let tune = &kit.tunes[speed * kit.spec.cents.len() + pitch];
        let score = &tune[leg].as_ref().context("Missing leg")?.score;
        if self.cold {
            self.raw.clear();
            let from = self.machine.begin(score, part, at)?;
            self.waste = at - from.min(at);
            self.cold = false;
        }
        let mut feed = Feed::over(&*kit.ground, leg == AFTER, kit.region);
        let done = self.machine.step(score, &mut feed, &mut self.raw)?;
        let gone = self.waste.min(self.raw.len() as u64);
        self.raw.take(gone as usize);
        self.waste -= gone;
        // A part never has more than its frames.
        let n = (self.raw.len() as u64).min(self.long() - at);
        self.window
            .extend_from_slice(&self.raw.all()[..n as usize * 2]);
        self.raw.take(n as usize);
        self.spot.at += n;
        if self.spot.at >= self.long() || done == Done::All {
            self.turn();
        }
        Ok(true)
    }
    fn room(&self) -> bool {
        self.window.len() / 2 + CHUNK <= WINDOW
    }
    /// Have the frames from `from` up to `to` at hand, which are no more than
    /// a few hundred. Those before are forgotten.
    pub fn fill(&mut self, from: u64, to: u64) -> Result<()> {
        self.decide(to);
        // Jump over what nobody hears.
        if from > self.end() {
            let mut more = from - self.end();
            while more > 0 && !self.over {
                if self.ended {
                    self.go(self.follows(self.spot.leg));
                    continue;
                }
                let rest = self.long() - self.spot.at;
                if more < rest {
                    self.spot.at += more;
                    self.cold = true;
                    break;
                }
                more -= rest;
                self.turn();
            }
            self.window.clear();
            self.base = from;
        }
        let gone = (from.saturating_sub(self.base) as usize).min(self.window.len() / 2);
        if gone >= CHUNK || !self.room() {
            self.window.copy_within(gone * 2.., 0);
            self.window.truncate(self.window.len() - gone * 2);
            self.base += gone as u64;
        }
        while self.end() < to {
            if !self.work()? {
                break;
            }
        }
        Ok(())
    }
    /// A share of the work that would come at once later on, while `n` frames go
    /// by from frame `at` on. The sound does not depend on it.
    pub fn spread(&mut self, at: u64, n: u64) -> Result<()> {
        if self.over || n == 0 {
            return Ok(());
        }
        let calm = ((at + n) / PACE - at / PACE) * u64::from(self.end() < at + AHEAD as u64);
        let hurdle = self.machine.hurdle().filter(|_| !self.cold && !self.ended);
        let owed = hurdle.map_or(0, |h| self.machine.owed(h + 1));
        let steps = match hurdle {
            // Otherwise it is past that, and has only to lay down what it knows.
            Some(h) if owed > FEW => {
                // Frames until the one from which on all of it is needed.
                let far = (self.end() + h.saturating_sub(self.spot.at)).saturating_sub(at);
                self.debt += owed as f64 * n as f64 / far.max(n) as f64;
                let whole = self.debt.floor();
                self.debt -= whole;
                whole as u64
            }
            _ => calm,
        };
        for _ in 0..steps {
            if !self.room() {
                break;
            }
            if self.ended {
                let to = self.follows(self.spot.leg);
                if self.guess.is_some() || to.is_none() {
                    break;
                }
                self.guess = Some((self.end(), to));
            }
            let was = (self.spot.leg, self.spot.part);
            self.work()?;
            if (self.spot.leg, self.spot.part) != was {
                break;
            }
        }
        Ok(())
    }
    /// A frame that is at hand, or silence.
    #[inline]
    pub fn frame(&self, i: i64) -> [f32; 2] {
        let held = usize::try_from(i - self.base as i64).ok();
        let here = held.and_then(|k| self.window.get(k * 2..k * 2 + 2));
        here.map_or([0.; 2], |f| [f[0], f[1]])
    }
}

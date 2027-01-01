// SPDX-License-Identifier: GPL-3.0-or-later
//! Every mode as a machine that makes one part after another, a small piece of
//! work at a time.
//!
//! There is one way to make the sound of a part, and it is this one. Whoever
//! works it out beforehand takes all steps in a row, and the engine takes as
//! many as it needs while it plays. So both make the same bits: nothing that is
//! made depends on how many steps are taken at once, on who asks, or on how
//! much is asked for.
//!
//! All room that a machine needs is made with it, for the largest of the parts
//! that it will be given. From then on no step allocates, locks or waits. Its
//! only way outside is the `Feed`, which reads as any clip does.
use super::*;

mod cuts;
mod grain;
mod laid;
mod slide;
mod sung;
mod weave;
pub(super) use grain::Course;
pub(super) use slide::{kernel, Out, Slide};

/// Frames laid down in one step.
const LAY: usize = 256;

/// What is known of a part before it is made, which is found out once and then
/// shared by all that make it.
pub(super) struct Aid {
    clock: Clock,
    /// For the modes that render cells.
    chart: Option<Chart>,
    /// For Voice: the periods in this part.
    runs: Vec<Vec<tracker::Mark>>,
    /// Frames of the part and of its source where something starts.
    starts: Vec<(f64, f64)>,
}
/// Everything that decides how a clip sounds: the recipe and its parts.
pub(in crate::session) struct Score {
    pub recipe: Recipe,
    pub parts: Vec<Part>,
    /// For Grain, which goes by the whole map.
    course: Option<Course>,
    aids: Vec<Aid>,
    /// These are what lies between the markers of a cell of Mix that is too
    /// short for its windows.
    cut: bool,
    /// Something goes on where this ends, so Voice has to be back in the source
    /// by then. A clip is over there, and keeps its last copy.
    pub lands: bool,
}
use cells::Chart;
impl Score {
    pub fn new(recipe: Recipe, parts: Vec<Part>, anchors: &[(u64, u64)]) -> Self {
        let grain = recipe.style.mode == Mode::Grain;
        let course = grain.then(|| Course::new(anchors, recipe.cents));
        let aids = parts.iter().map(|p| Aid::of(&recipe, p)).collect();
        Self {
            aids,
            recipe,
            parts,
            course,
            cut: false,
            lands: false,
        }
    }
    /// The cell of a part that `Mix` makes as a whole, which takes longer than
    /// it lasts and cannot be cut into steps.
    pub fn mixed(&self, i: usize) -> Option<&Cell> {
        let part = &self.parts[i];
        let long = part.span().min(part.len()) >= vocoder::sizes(self.recipe.rate).least;
        let mix = self.recipe.style.mode == Mode::Mix && Kind::of(self, i) != Kind::Plain;
        self.recipe.cell(part).filter(|_| mix && long)
    }
    /// What can play in place of a mode that cannot be made as it plays: the
    /// same map in Stretch, held at every marker.
    pub fn stand(&self) -> Option<Self> {
        if self.recipe.style.mode != Mode::Mix {
            return None;
        }
        let mut parts = vec![];
        for p in &self.parts {
            match self.recipe.cell(p) {
                None => parts.push(*p),
                Some(cell) => parts.extend(cell.pins.windows(2).map(|w| Part {
                    s: (w[0].s, w[1].s),
                    t: (w[0].t, w[1].t),
                })),
            }
        }
        let mut own = Self::new(self.recipe.clone(), parts, &[]);
        own.cut = true;
        Some(own)
    }
    /// The map of a clip that is made as a whole.
    pub(super) fn course(&self) -> Option<&Course> {
        self.course.as_ref()
    }
    /// The same part as what lies between its markers, for `Mix` alone.
    pub fn between(&self, i: usize) -> Option<Self> {
        let mix = self.recipe.style.mode == Mode::Mix && Kind::of(self, i) != Kind::Plain;
        let cell = self.recipe.cell(&self.parts[i]).filter(|_| mix)?;
        let piece = |w: &[cells::Pin]| Part {
            s: (w[0].s, w[1].s),
            t: (w[0].t, w[1].t),
        };
        let parts = cell.pins.windows(2).map(piece).collect();
        let mut own = Self::new(self.recipe.clone(), parts, &[]);
        own.cut = true;
        Some(own)
    }
}
impl Aid {
    fn of(recipe: &Recipe, part: &Part) -> Self {
        let hz = recipe.rate.hz();
        let mode = recipe.style.mode;
        let none = |clock| Self {
            clock,
            chart: None,
            runs: vec![],
            starts: vec![],
        };
        let calm = match mode {
            Mode::Light => {
                let size = similar::sizes(hz);
                (size.before, size.after)
            }
            Mode::Cycle => cyclic::calm(hz),
            Mode::Voice => periods::calm(hz),
            Mode::Grain => {
                return none(Clock {
                    table: vec![],
                    len: part.len(),
                    steady: Some(1.),
                })
            }
            _ => return none(Clock::new(recipe, part)),
        };
        let Some(cell) = recipe.cell(part) else {
            return none(Clock::new(recipe, part));
        };
        if mode != Mode::Voice {
            let chart = Chart::new(recipe, cell, calm.0, calm.1);
            return Self {
                clock: Clock::new(recipe, part),
                chart: Some(chart),
                runs: vec![],
                starts: vec![],
            };
        }
        // Pitch does not change how fast the source goes by.
        let clock = || Clock {
            table: vec![],
            len: part.len(),
            steady: Some(1.),
        };
        let chart = Chart::with(clock(), recipe, cell, calm.0, calm.1);
        let (a, b) = (part.s.0 as f64, part.s.1 as f64);
        let voice = recipe.voice.as_ref();
        let last = chart.pins.len() - 1;
        let pins = chart.pins.iter().enumerate();
        let starts = pins.filter(|(i, p)| p.2 || *i == 0 || *i == last);
        Self {
            starts: starts.map(|(_, p)| (p.0, p.1 as f64)).collect(),
            clock: clock(),
            chart: Some(chart),
            runs: voice.map_or(vec![], |v| periods::seen(v, recipe.mirror, (a, b))),
        }
    }
}

/// What a step did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Done {
    /// Something, and there is more to do.
    More,
    /// Nothing: what is made has to be taken away first.
    Full,
    /// The part is complete.
    All,
}

/// One kind of work.
trait Work: Send {
    /// Start with part `i`, whose frames before `from` nobody wants. What is
    /// made begins at the frame that this returns, which is not after it.
    fn begin(&mut self, score: &Score, i: usize, from: u64) -> u64;
    fn step(&mut self, score: &Score, feed: &mut Feed, out: &mut Out) -> Result<Done>;
    /// Steps until frame `to` of the part is made, as well as one can tell.
    fn owed(&self, to: u64) -> u64;
    /// The frame from which on everything waits for the end of the part, if
    /// there is such a place ahead.
    fn hurdle(&self) -> Option<u64> {
        None
    }
}
/// A kernel is made by asking for it, which has to be done beforehand.
fn ready(_: &Sinc) {}
/// Steps for frames that are laid down in order.
fn laying(from: u64, to: u64) -> u64 {
    to.saturating_sub(from).div_ceil(LAY as u64)
}

/// Makes the parts of scores whose needs it was made for.
pub(super) struct Machine {
    now: Kind,
    plain: Option<Box<cuts::Plain>>,
    raw: Option<Box<cuts::Raw>>,
    slice: Option<Box<cuts::Slice>>,
    hits: Option<Box<cuts::Hits>>,
    laid: Option<Box<laid::Laid>>,
    sung: Option<Box<sung::Sung>>,
    weave: Option<Box<weave::Weave>>,
    grain: Option<Box<grain::Grain>>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Idle,
    Plain,
    Raw,
    Slice,
    Hits,
    Laid,
    Sung,
    Weave,
    Grain,
}
impl Kind {
    fn of(score: &Score, i: usize) -> Self {
        let (recipe, part) = (&score.recipe, &score.parts[i]);
        let mode = recipe.style.mode;
        let changed = recipe.tuned(part)
            || recipe.shaped(part)
            || recipe.gates(part)
            || !recipe.cell(part).is_none_or(Cell::even);
        if part.span() == part.len() && !changed && mode != Mode::Grain && !score.cut {
            return Self::Plain;
        }
        match mode {
            Mode::Grain => Self::Grain,
            Mode::Raw => Self::Raw,
            Mode::Slice => Self::Slice,
            Mode::Stretch | Mode::Mix => Self::Weave,
            Mode::Voice => Self::Sung,
            Mode::Light | Mode::Cycle => Self::Laid,
            Mode::Hits => Self::Hits,
        }
    }
}
impl Machine {
    /// Room for any part of these scores.
    pub fn new<'a>(scores: impl Iterator<Item = &'a Score> + Clone) -> Self {
        let parts = || {
            let all = scores.clone();
            all.flat_map(|s| (0..s.parts.len()).map(move |i| (s, i)))
        };
        let of = |kind| parts().filter(move |(s, i)| Kind::of(s, *i) == kind);
        let any = |kind| of(kind).next().is_some();
        Self {
            now: Kind::Idle,
            plain: any(Kind::Plain).then(Box::default),
            raw: any(Kind::Raw).then(|| Box::new(cuts::Raw::new(of(Kind::Raw)))),
            slice: any(Kind::Slice).then(|| Box::new(cuts::Slice::new(of(Kind::Slice)))),
            hits: any(Kind::Hits).then(|| Box::new(cuts::Hits::new(of(Kind::Hits)))),
            laid: any(Kind::Laid).then(|| Box::new(laid::Laid::new(of(Kind::Laid)))),
            sung: any(Kind::Sung).then(|| Box::new(sung::Sung::new(of(Kind::Sung)))),
            weave: any(Kind::Weave).then(|| Box::new(weave::Weave::new(of(Kind::Weave)))),
            grain: any(Kind::Grain).then(|| Box::new(grain::Grain::new(of(Kind::Grain)))),
        }
    }
    fn work(&mut self) -> Option<&mut dyn Work> {
        fn some<T: Work>(x: &mut Option<Box<T>>) -> Option<&mut dyn Work> {
            x.as_deref_mut().map(|x| x as &mut dyn Work)
        }
        match self.now {
            Kind::Idle => None,
            Kind::Plain => some(&mut self.plain),
            Kind::Raw => some(&mut self.raw),
            Kind::Slice => some(&mut self.slice),
            Kind::Hits => some(&mut self.hits),
            Kind::Laid => some(&mut self.laid),
            Kind::Sung => some(&mut self.sung),
            Kind::Weave => some(&mut self.weave),
            Kind::Grain => some(&mut self.grain),
        }
    }
    /// See `Work::begin`. A machine that was made for other scores refuses.
    pub fn begin(&mut self, score: &Score, i: usize, from: u64) -> Result<u64> {
        self.now = Kind::of(score, i);
        let work = self.work().context("This was made for other clips")?;
        Ok(work.begin(score, i, from))
    }
    pub fn step(&mut self, score: &Score, feed: &mut Feed, out: &mut Out) -> Result<Done> {
        let work = self.work().context("Nothing to make")?;
        work.step(score, feed, out)
    }
    pub fn owed(&mut self, to: u64) -> u64 {
        self.work().map_or(0, |w| w.owed(to))
    }
    pub fn hurdle(&mut self) -> Option<u64> {
        self.work().and_then(|w| w.hurdle())
    }
}

/// Makes parts as a whole, for what is worked out beforehand.
pub(super) struct Press {
    machine: Machine,
    out: Out,
}
impl Press {
    pub fn new(score: &Score) -> Self {
        Self {
            machine: Machine::new(std::iter::once(score)),
            out: Out::new(CHUNK),
        }
    }
    pub fn part(
        &mut self,
        (score, i): (&Score, usize),
        feed: &mut Feed,
        progress: &Progress,
        mut emit: impl FnMut(&[f32]) -> Result<()>,
    ) -> Result<()> {
        self.out.clear();
        self.machine.begin(score, i, 0)?;
        let mut count = 0u32;
        loop {
            let done = self.machine.step(score, feed, &mut self.out)?;
            count += 1;
            if count.is_multiple_of(16) {
                ensure!(!progress.cancelled(), "Cancelled. Nothing changed");
            }
            let have = self.out.len();
            if have > 0 && (done != Done::More || have == CHUNK) {
                progress.step(have as u64)?;
                emit(self.out.all())?;
                self.out.clear();
            }
            if done == Done::All {
                return Ok(());
            }
        }
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! The groove as settings of the song: what each of them is called, and the
//! curves that move them.
//!
//! Nothing reads these curves while it sounds. Whoever works out notes asks
//! where a setting is at a frame of the song, without the soft steps that a
//! level gets, because a step in the middle of a bar means the note there.
use crate::lang::say;
use super::*;
use crate::session::notefx::Groove;

/// One setting of the groove. Names are part of the file format.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Beat {
    /// How late every second step is.
    Shuffle,
    /// The size of these steps.
    Step,
    /// How far accents raise and lower velocities.
    Accent,
    /// The distance between them.
    Every,
    /// How far the first one is moved.
    Phase,
}
impl Beat {
    pub const ALL: [Self; 5] = [
        Self::Shuffle,
        Self::Step,
        Self::Accent,
        Self::Every,
        Self::Phase,
    ];
    /// Asked while notes are made, so nothing here takes memory.
    fn scale(self) -> Scale {
        use Taper::Lin;
        let names = |all: &'static [(u32, &'static str)]| {
            Scale::Own(Range {
                min: 0.,
                max: all.len() as f64 - 1.,
                taper: Lin,
                unit: Unit::Named(all),
                steps: all.len() as u32 - 1,
            })
        };
        let most = Groove::MAX_SHUFFLE as f64 / 100.;
        match self {
            Self::Shuffle => range(0., most, Lin, Unit::Percent),
            Self::Step => names(&Groove::STEPS),
            Self::Accent => PART,
            Self::Every => names(&Groove::ACCENTS),
            Self::Phase => range(0., 0.99, Lin, Unit::Percent),
        }
    }
    pub(super) fn info(self) -> Info {
        let name = match self {
            Self::Shuffle => "Shuffle",
            Self::Step => "Shuffle step",
            Self::Accent => "Accent",
            Self::Every => "Accent every",
            Self::Phase => "Accent phase",
        };
        Info {
            group: say("Groove").into(),
            name: say(name).into(),
            scale: self.scale(),
        }
    }
}
fn place(all: &[(u32, &str)], ticks: u32) -> f64 {
    all.iter().position(|x| x.0 == ticks).unwrap_or(0) as f64
}
impl Groove {
    /// Where one of the settings stands, in its own unit.
    pub fn setting(&self, b: Beat) -> f64 {
        match b {
            Beat::Shuffle => self.shuffle as f64 / 100.,
            Beat::Step => place(&Self::STEPS, self.rate),
            Beat::Accent => self.accent as f64 / 100.,
            Beat::Every => place(&Self::ACCENTS, self.accent_rate),
            Beat::Phase => self.phase as f64 / 100.,
        }
    }
    /// Move one of them. A hand sets whole hundredths.
    pub fn put(&mut self, b: Beat, to: f64) {
        let part = |most: u8| (to * 100.).round().clamp(0., most as f64) as u8;
        let ticks = |all: &[(u32, &str)]| all[(to.max(0.).round() as usize).min(all.len() - 1)].0;
        match b {
            Beat::Shuffle => self.shuffle = part(Self::MAX_SHUFFLE),
            Beat::Step => self.rate = ticks(&Self::STEPS),
            Beat::Accent => self.accent = part(100),
            Beat::Every => self.accent_rate = ticks(&Self::ACCENTS),
            Beat::Phase => self.phase = part(99),
        }
    }
}

/// The settings of the groove that curves move.
pub struct Lilt {
    lines: Vec<(Beat, Line)>,
}
impl PartialEq for Lilt {
    fn eq(&self, other: &Self) -> bool {
        let pairs = || self.lines.iter().zip(&other.lines);
        self.lines.len() == other.lines.len() && pairs().all(|(a, b)| a.0 == b.0 && a.1.same(&b.1))
    }
}
impl std::fmt::Debug for Lilt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.lines.iter().map(|l| l.0)).finish()
    }
}
impl Lilt {
    /// None if the groove stands still.
    pub fn of(s: &Session) -> Option<Arc<Self>> {
        let some = |c: &Curve| matches!(c.param.base(), Param::Groove(_)) && !c.points.is_empty();
        if !s.globals.curves.iter().any(some) {
            return None;
        }
        // Nothing here asks a line that nobody listens to.
        let s = &*s.woken();
        let mut lines = vec![];
        for b in Beat::ALL {
            let param = Param::Groove(b);
            let mine = |c: &Curve| {
                some(c) && *c.param.base() == param && s.reads(Owner::PROJECT, &c.param)
            };
            if s.globals.curves.iter().any(mine) {
                lines.push((b, Line::of(s, Owner::PROJECT, param)));
            }
        }
        (!lines.is_empty()).then(|| Arc::new(Self { lines }))
    }
    pub fn moves(&self, b: Beat) -> bool {
        self.lines.iter().any(|l| l.0 == b)
    }
    /// Where a setting is at a frame of the song, in its own unit, on some
    /// pass. None if it stands still.
    pub fn at(&self, b: Beat, frame: u64, pass: Pass) -> Option<f64> {
        let line = &self.lines.iter().find(|l| l.0 == b)?.1;
        Some(b.scale().plain(line.sharp(frame, pass)))
    }
}
/// The curves of a setting for a swinging modulator, which reads it all the
/// time. It must not hear it move within a pair of steps, as notes do not
/// either, so they go in stairs.
pub(in crate::audio) fn held(s: &Session, b: Beat, to: Param) -> Option<Line> {
    let lilt = Lilt::of(s).filter(|_| s.play.groove.on)?;
    let mut line = Line::of(&s.woken(), Owner::PROJECT, Param::Groove(b));
    if !lilt.moves(b) {
        return None;
    }
    let mut last = 0;
    let ends = |l: &Line| l.data.points.last().map_or(0, |p| p.at);
    line.each_data(&mut |l| last = ends(l).max(last));
    let (sections, rate) = (s.sections(), s.rate);
    let step = lilt.lines.iter().filter(|l| l.0 == Beat::Step);
    step.for_each(|l| last = last.max(ends(&l.1)));
    let frame = |beat: f64| crate::session::tempo::frame(&sections, beat);
    let mut times = vec![];
    // Half a bar of four is a pair of the largest steps.
    for half in 0.. {
        let begin = half as f64 * 2.;
        let at = frame(begin);
        times.push(at);
        if at > last {
            break;
        }
        if b == Beat::Step {
            continue;
        }
        let step = lilt.at(Beat::Step, at + Groove::near(rate), Pass::FIRST);
        let step = step.unwrap_or(s.play.groove.setting(Beat::Step));
        let pair = Groove::STEPS[step as usize].0 * 2;
        times.extend((1..960 / pair).map(|k| frame(begin + (k * pair) as f64 / 480.)));
    }
    line.each_data(&mut |l| {
        if !l.data.points.is_empty() {
            l.data.points = stairs(&l.data.points, &times, rate);
        }
    });
    line.param = to;
    Some(line)
}
/// The curve as somebody sees it who only looks at some moments.
fn stairs(points: &[Point], times: &[u64], rate: Rate) -> Vec<Point> {
    let mut out: Vec<Point> = vec![];
    for &at in times {
        let look = at + Groove::near(rate);
        let i = points.partition_point(|p| p.at <= look);
        // The point there, or one that is cut between its neighbours.
        let near = &points[i.saturating_sub(1)..(i + 1).min(points.len())];
        let mut near = near.to_vec();
        let Some(k) = cut(&mut near, look) else {
            continue;
        };
        let now = Point {
            at,
            shape: Shape::Hold,
            ..near[k]
        };
        if out.last().is_none_or(|p| !p.level(&now)) {
            out.push(now);
        }
    }
    out
}
impl Line {
    /// The curves alone at a frame of the song, with every step where it is
    /// drawn.
    pub(super) fn sharp(&self, frame: u64, pass: Pass) -> f32 {
        let v = dice::value_on(&self.data.points, frame, self.throw(pass)).unwrap_or(self.rest);
        self.laid_over(v, |l| l.sharp(frame, pass))
    }
    /// Both say the same as long as nobody holds them.
    fn same(&self, other: &Self) -> bool {
        (&self.param, &self.data, self.rest) == (&other.param, &other.data, other.rest)
            && self.over.same(&other.over, Self::same)
    }
    /// This line and those that are laid over it.
    fn each_data(&mut self, f: &mut dyn FnMut(&mut Line)) {
        f(self);
        self.over.each(|l| f(l));
    }
}

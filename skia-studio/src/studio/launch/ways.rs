// SPDX-License-Identifier: GPL-3.0-or-later
//! The two ways to launch a clip and what letting go of it does: their settings
//! for a clip and for the project, whatever holds a slot, and where clips
//! stopped, which a transport that starts anew goes on from.
use super::*;
use session::launcher::{Habits, Manner, Release, Start};

/// Which launch setting is meant: of the project or of a clip, of the second
/// way or of the first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Way {
    pub all: bool,
    pub second: bool,
    pub what: What,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    At,
    Start,
    Release,
}
impl Way {
    const fn new(all: bool, second: bool, what: What) -> Self {
        Self { all, second, what }
    }
    /// The same words for both ways and for the project.
    pub fn label(self) -> &'static str {
        match (self.all, self.second, self.what) {
            (false, false, What::At) => "Launch at",
            (false, false, What::Start) => "Starts",
            (false, false, What::Release) => "Let go",
            (false, true, What::At) => "2: Launch at",
            (false, true, What::Start) => "2: Starts",
            (false, true, What::Release) => "2: Let go",
            (true, false, What::At) => "All: Launch at",
            (true, false, What::Start) => "All: Starts",
            (true, false, What::Release) => "All: Let go",
            (true, true, What::At) => "All 2: Launch at",
            (true, true, What::Start) => "All 2: Starts",
            (true, true, What::Release) => "All 2: Let go",
        }
    }
}
pub const AT: Knob = Knob::Way(Way::new(false, false, What::At));
pub const START: Knob = Knob::Way(Way::new(false, false, What::Start));
pub const RELEASE: Knob = Knob::Way(Way::new(false, false, What::Release));
pub const AT_2: Knob = Knob::Way(Way::new(false, true, What::At));
pub const START_2: Knob = Knob::Way(Way::new(false, true, What::Start));
pub const RELEASE_2: Knob = Knob::Way(Way::new(false, true, What::Release));
pub const ALL_START: Knob = Knob::Way(Way::new(true, false, What::Start));
pub const ALL_RELEASE: Knob = Knob::Way(Way::new(true, false, What::Release));
pub const ALL_AT_2: Knob = Knob::Way(Way::new(true, true, What::At));
pub const ALL_START_2: Knob = Knob::Way(Way::new(true, true, What::Start));
pub const ALL_RELEASE_2: Knob = Knob::Way(Way::new(true, true, What::Release));

/// One step through a list of choices. With `none` there is one before them,
/// which follows the project.
pub fn turned<T: Copy + PartialEq>(all: &[T], now: Option<T>, none: bool, d: i32) -> Option<T> {
    let lead = i32::from(none);
    let at = now.and_then(|n| all.iter().position(|x| *x == n));
    let at = at.map_or(0, |k| k as i32 + lead);
    let next = (at + d).rem_euclid(all.len() as i32 + lead);
    usize::try_from(next - lead).ok().map(|k| all[k])
}
/// The value of one of the settings of a clip as it is shown.
pub fn shown(cue: &Cue, way: Way) -> Option<&'static str> {
    match (way.second, way.what) {
        (false, What::At) => cue.quantum.map(Quantum::name),
        (false, What::Start) => cue.starts().map(Start::name),
        (false, What::Release) => cue.release.map(Release::name),
        (true, What::At) => cue.other.quantum.map(Quantum::name),
        (true, What::Start) => cue.other.start.map(Start::name),
        (true, What::Release) => cue.other.release.map(Release::name),
    }
}
/// Turn one of them.
pub fn turn_cue(c: &mut Cue, way: Way, d: i32) {
    match (way.second, way.what) {
        (false, What::At) => c.quantum = turned(&Quantum::ALL, c.quantum, true, d),
        (false, What::Start) => c.set_starts(turned(&Start::ALL, c.starts(), true, d)),
        (false, What::Release) => c.release = turned(&Release::ALL, c.release, true, d),
        (true, What::At) => c.other.quantum = turned(&Quantum::ALL, c.other.quantum, true, d),
        (true, What::Start) => c.other.start = turned(&Start::ALL, c.other.start, true, d),
        (true, What::Release) => c.other.release = turned(&Release::ALL, c.other.release, true, d),
    }
}

/// Give one of them to another clip.
pub fn copy(from: &Cue, to: &mut Cue, way: Way) {
    match (way.second, way.what) {
        (false, What::At) => to.quantum = from.quantum,
        (false, What::Start) => to.set_starts(from.starts()),
        (false, What::Release) => to.release = from.release,
        (true, What::At) => to.other.quantum = from.other.quantum,
        (true, What::Start) => to.other.start = from.other.start,
        (true, What::Release) => to.other.release = from.other.release,
    }
}
/// What a setting is for, in a line.
pub fn about(knob: Knob) -> &'static str {
    let Knob::Way(way) = knob else { return "" };
    match (way.all, way.second, way.what) {
        (false, false, What::At) => "Where a launch waits for. Default follows the project",
        (false, false, What::Start) => {
            "From the beginning, the place of the clip before, where it stopped, or in step with the song"
        }
        (false, false, What::Release) => {
            "What letting go does: nothing, stop, back to what played before, or the next action"
        }
        (false, true, What::At) => "The same for a launch the second way, with Alt held",
        (false, true, What::Start) => "From where a launch the second way plays, with Alt held",
        (false, true, What::Release) => "What letting go does after a launch the second way",
        (true, false, What::At) => "Where launches wait for, unless a clip says otherwise",
        (true, false, What::Start) => "From where clips play that do not say it themselves",
        (true, false, What::Release) => "What letting go does to clips that do not say it themselves",
        (true, true, What::At) => "Where launches the second way wait for, unless a clip says so",
        (true, true, What::Start) => "From where clips play after a launch the second way",
        (true, true, What::Release) => "What letting go does after a launch the second way",
    }
}

/// How a clip is launched that plays, waits or is held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct How {
    pub second: bool,
    /// What happens once it is let go, while something holds it.
    pub release: Option<Release>,
    /// It was let go before it began, and that is still to come.
    pub gone: bool,
}
impl How {
    /// In words, if there is anything to say.
    pub fn told(&self) -> Option<String> {
        let what = self.release.map(|r| match r {
            Release::Nothing => "plays on",
            Release::Stop => "stops",
            Release::Back => "goes back",
            Release::Next => "goes on to its next action",
        });
        let what = what.map(|what| match self.gone {
            true => format!("let go, {what} once it has begun"),
            false => format!("{what} when let go"),
        });
        let way = self.second.then(|| "second way".to_string());
        let all: Vec<String> = way.into_iter().chain(what).collect();
        (!all.is_empty()).then(|| all.join(", "))
    }
}

/// Where a clip of a slot stopped, as the editor remembers it over playbacks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::studio) struct Stopped {
    /// What the clip played, so that another one in its slot starts anew.
    from: (u64, bool),
    place: (u64, u32),
}

impl Live {
    /// A clip ends at a performance frame. Where it is then is remembered.
    pub(super) fn stopped_at(&mut self, track: usize, frame: u64) {
        let Some(e) = self.heard.get(&track) else { return };
        let (Some(slot), Some(c)) = (e.slot, &e.clip) else {
            return;
        };
        let motion = Motion::new(c, e.bpm, e.rate);
        let age = frame.saturating_sub(e.frame);
        let place = motion.at(e.from, age).map(|s| {
            let round = motion.turn((e.from, e.open, e.cycle), age).cycle;
            (s.pos, round)
        });
        match place {
            Some(place) => {
                let from = (c.offset, c.audio);
                self.places.insert((track, slot), Stopped { from, place });
            }
            // It was over. The next launch begins at its beginning.
            None => {
                self.places.remove(&(track, slot));
            }
        }
    }
    /// How a slot is launched that plays or waits.
    pub fn how(&self, track: usize, slot: usize) -> Option<How> {
        let track = self.seat(track, slot);
        let waits = self.waiting(track).filter(|e| e.slot == Some(slot));
        let plays = || {
            let e = self.heard.get(&track).filter(|e| e.slot == Some(slot))?;
            self.progress(track).map(|_| e)
        };
        let e = waits.or_else(plays)?;
        let gone = waits.is_some_and(|e| e.gone.is_some());
        let held = gone || self.held.contains(&(track, slot));
        let base = self.base.as_ref()?;
        let manner = e.clip.as_ref().map(|c| base.manner(c.cue(), e.second));
        Some(How {
            second: e.second,
            release: manner.filter(|m| held && m.held()).map(|m| m.release),
            gone,
        })
    }
}

impl Studio {
    /// Do something that launches, in the second way or in the first.
    pub(in crate::studio) fn by_way<T>(
        &mut self,
        second: bool,
        act: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let before = std::mem::replace(&mut self.live.second, second);
        let done = act(self);
        self.live.second = before;
        done
    }
    fn manner_of(&self, i: usize, j: usize, second: bool) -> Option<Manner> {
        Some(self.now.session.manner(self.cue_at(i, j)?, second))
    }
    /// Whether letting go of a slot does anything. Such a slot is launched when
    /// it is pressed, and cannot be dragged by its body.
    pub(in crate::studio) fn slot_holds(&self, i: usize, j: usize, second: bool) -> bool {
        self.manner_of(i, j, second).is_some_and(|m| m.held())
    }
    /// A setting of both ways, turned by one step.
    pub(super) fn way_turn(&mut self, way: Way, d: i32) -> Result<()> {
        if !way.all {
            self.cue_on().context("This slot is empty")?;
            let (i, j) = (self.grid_number(), self.live.slot);
            return self.slot_cue("Launch settings changed", i, j, |c| turn_cue(c, way, d));
        }
        let l = &self.now.session.launcher;
        let (mut start, mut release, mut other) = (l.start, l.release, l.other);
        let text = match (way.second, way.what) {
            (false, What::At) => return self.knob(Knob::Global, d, false),
            (false, What::Start) => {
                start = turned(&Start::ALL, Some(start), false, d).unwrap_or_default();
                format!("Clips start: {}", start.name())
            }
            (false, What::Release) => {
                release = turned(&Release::ALL, Some(release), false, d).unwrap_or_default();
                format!("Letting go of a clip: {}", release.name())
            }
            (true, What::At) => {
                let now = Some(other.quantum.unwrap_or(Quantum::Off));
                let next = turned(&Quantum::ALL, now, false, d);
                other.quantum = next.filter(|q| *q != Quantum::Off);
                let name = next.unwrap_or(Quantum::Off).name();
                format!("The second way waits for {name}")
            }
            (true, What::Start) => {
                let next = turned(&Start::ALL, Some(other.start.unwrap_or_default()), false, d);
                other.start = next.filter(|x| *x != Start::default());
                format!("The second way starts: {}", next.unwrap_or_default().name())
            }
            (true, What::Release) => {
                let now = Some(other.release.unwrap_or_default());
                let next = turned(&Release::ALL, now, false, d);
                other.release = next.filter(|x| *x != Release::default());
                let name = next.unwrap_or_default().name();
                format!("Letting go the second way: {name}")
            }
        };
        self.grid_change(&text, |s| {
            let l = &mut s.launcher;
            (l.start, l.release, l.other) = (start, release, other);
            Ok(())
        })
    }
    /// What the project says of a launch setting.
    pub(super) fn way_of_all(&self, way: Way) -> &'static str {
        let h: Habits = self.now.session.launcher.habits();
        match (way.second, way.what) {
            (false, What::At) => self.now.session.launch_quantum().name(),
            (false, What::Start) => h.start.name(),
            (false, What::Release) => h.release.name(),
            (true, What::At) => h.other.quantum.unwrap_or(Quantum::Off).name(),
            (true, What::Start) => h.other.start.unwrap_or_default().name(),
            (true, What::Release) => h.other.release.unwrap_or_default().name(),
        }
    }
    /// Where clips stopped that are still in their slots, for a playback that
    /// begins.
    pub(in crate::studio) fn places(&self) -> audio::performance::Places {
        let found = self.live.places.iter().filter(|((row, slot), x)| {
            let c = sweeps::played(&self.now.session, *row, *slot);
            c.is_some_and(|c| (c.offset, c.audio) == x.from)
        });
        found.map(|(at, x)| (*at, x.place)).collect()
    }
    /// Launch what has the focus the second way.
    pub(super) fn launch_second(&mut self, scene: bool) -> Result<()> {
        let j = self.live.slot;
        let (i, folder) = (self.now.track, self.live.folder);
        self.by_way(true, |a| {
            if folder.is_some() && !scene {
                return a.group_launch(folder, Some(j));
            }
            if scene || a.live.whole() {
                return a.launch(None, Some(j));
            }
            a.key_holds(j, true);
            match a.live.bus {
                Some(_) => a.bus_act(),
                None => a.slot_act(i, j),
            }
        })
    }
    /// The slot with the focus, if letting go of it does anything.
    pub(super) fn held_here(&self, second: bool) -> Option<(usize, usize)> {
        let (i, j) = (self.grid_number(), self.live.slot);
        let one = self.live.folder.is_none() && !self.live.whole();
        (one && self.slot_holds(i, j, second)).then_some((i, j))
    }
    /// A button of a controller that launches the slot with the focus goes down.
    /// Gives that slot if the button has to let go of it later.
    pub(in crate::studio) fn button_holds(&mut self, command: &str) -> Option<(usize, usize)> {
        let second = match command {
            "launcher.launch" => false,
            "launcher.second" => true,
            _ => return None,
        };
        let (i, j) = self.held_here(second)?;
        self.live.chip = None;
        let done = self.release();
        let done = done.and_then(|()| self.by_way(second, |a| a.slot_press(i, j, true)));
        if let Err(e) = done {
            self.status = format!("{e:#}");
        }
        Some((i, j))
    }
    /// The launch key goes down on the slot with the focus.
    pub(super) fn key_holds(&mut self, j: usize, second: bool) {
        let i = self.grid_number();
        if self.slot_holds(i, j, second) {
            self.live.gate = Some((i, j, false));
        }
    }
    /// Why the focus has no second way to launch.
    pub(in crate::studio) fn second_refusal(&self) -> Option<&'static str> {
        let j = self.live.slot;
        if self.live.folder.is_some() || self.live.whole() {
            return None;
        }
        let full = self.cue_at(self.grid_number(), j).is_some();
        (!full).then_some("This slot is empty")
    }
}

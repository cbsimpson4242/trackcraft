// SPDX-License-Identifier: GPL-3.0-or-later
//! Operators of the chosen events: chance, conditions, recurrence and repeats,
//! turned and switched for all of them together. What they mean is in
//! `session/notefx.rs` and `session/events/operators.rs`. The rows of the
//! inspector for them are here too.
use super::*;
use crate::{
    session::notefx::{Operators, Play, RATES},
    studio::{
        inspector::{agree, number, Change as Turned, Field},
        Change,
    },
};

/// What the panel beside the events shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Side {
    #[default]
    Event,
    Operators,
    /// Curves for settings of the track, see `studio/carried.rs`.
    Curves,
}
impl Side {
    pub const ALL: [Self; 3] = [Self::Event, Self::Operators, Self::Curves];
    pub fn name(self) -> &'static str {
        match self {
            Self::Event => "Event",
            Self::Operators => "Operators",
            Self::Curves => "Curves",
        }
    }
}
/// Operators with a value that is turned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Chance,
    /// Passes in one recurrence.
    Passes,
    Repeats,
    Rate,
    Timing,
    Loudness,
}
impl Act {
    /// What a held key comes to, as `Key` counts ten for a step and one for a
    /// fine one.
    pub(super) fn steps(self, so_far: i32) -> f32 {
        match self {
            Self::Chance | Self::Timing | Self::Loudness => so_far as f32 / 2.,
            _ => so_far as f32 * 0.4,
        }
    }
    /// Operators with this one turned by some steps, of which the pointer makes
    /// one for every four pixels.
    pub(super) fn turned(self, mut o: Operators, steps: f32) -> Operators {
        let percent = (steps * 2.).round() as i32;
        let by = (steps / 4.).round() as i32;
        let signed = |v: i8| (i32::from(v) + percent).clamp(-100, 100) as i8;
        match self {
            Self::Chance => o.chance = (i32::from(o.chance) + percent).clamp(0, 100) as u8,
            Self::Timing => o.curve = signed(o.curve),
            Self::Loudness => o.ramp = signed(o.ramp),
            Self::Rate => {
                let now = RATES.iter().position(|r| r.0 == u32::from(o.rate));
                let to = now.map_or(0, |i| i as i32 + 1) + by;
                let to = to.clamp(0, RATES.len() as i32) as usize;
                o.rate = to.checked_sub(1).map_or(0, |i| RATES[i].0 as u16);
            }
            Self::Passes | Self::Repeats => {
                let d = by.signum() as i8;
                for _ in 0..by.abs() {
                    let one = match self {
                        Self::Passes => Change::Loop(d),
                        _ => Change::Repeats(d),
                    };
                    // These only go to their limits.
                    let _ = one.apply(&mut o);
                }
                if self == Self::Repeats && by != 0 {
                    o.rate = 0;
                }
            }
        }
        o
    }
    pub(super) fn say(self, o: &Operators) -> String {
        match self {
            Self::Chance => told!("Events play {chance}% of the time", chance = o.chance),
            Self::Passes if o.cycles == 1 => say("Events play in every pass").into(),
            Self::Passes => told!("A pattern of {cycles} passes", cycles = o.cycles),
            Self::Repeats if o.repeats == 1 => say("Events play once").into(),
            Self::Repeats => told!("Events play {repeats} times in their length", repeats = o.repeats),
            Self::Rate if o.rate == 0 => say("The number of repeats counts").into(),
            Self::Rate => told!("Events start again every {rate_name}", rate_name = rate_name(o.rate)),
            Self::Timing => match o.curve {
                0 => say("Repeats are even").into(),
                c if c > 0 => told!("Repeats speed up by {c}", c),
                c => told!("Repeats slow down by {what}", what = -i32::from(c)),
            },
            Self::Loudness => match o.ramp {
                0 => say("Repeats are as loud as each other").into(),
                r if r > 0 => told!("Repeats grow louder by {r}", r),
                r => told!("Repeats fade by {what}", what = -i32::from(r)),
            },
        }
    }
}
pub fn rate_name(rate: u16) -> &'static str {
    let found = RATES.iter().find(|r| r.0 == u32::from(rate));
    found.map_or("Off", |r| r.1)
}
/// Kinds of operators that slices can get.
const SLICES: u8 = 7;
pub fn on_slices(k: u8) -> (String, Operators) {
    let mut o = Operators::default();
    match k {
        1..=3 => o.chance = 100 - 25 * k,
        4..=6 => o.repeats = k - 2,
        _ => {}
    }
    let name = match k {
        1..=3 => told!("{chance}%", chance = o.chance),
        4..=6 => format!("x{}", o.repeats),
        _ => say("Plain").into(),
    };
    (name, o)
}
fn turn_name(o: &Operators) -> String {
    match o.cycles {
        1 => say("Every").into(),
        n => (0..n).filter(|i| o.mask >> i & 1 != 0).map(|i| (i + 1).to_string()).collect::<Vec<_>>().join(" "),
    }
}

impl Studio {
    /// Whether some of the chosen events have operators.
    pub(super) fn events_acting(&self, s: &Scene) -> bool {
        let picks = self.events_picked(s, false).unwrap_or_default();
        picks.iter().any(|k| s.events().get(*k).is_some_and(|e| !e.acts().is_default()))
    }
    /// Why the marked stretch of time cannot be written out.
    pub(in crate::studio) fn events_stretch_refusal(&self) -> Option<&'static str> {
        let Some((a, b)) = self.arrange.range else {
            return Some("Mark a stretch of time in the arrangement first");
        };
        let tracks = self.chosen().0;
        let lanes = tracks.iter().filter_map(|i| self.now.session.tracks.get(*i));
        let mut clips = lanes.flat_map(|t| &t.lane.clips);
        let some = clips.any(|c| c.acting() && c.start < b && a < c.end());
        (!some).then_some("No clip in the marked stretch has events with operators")
    }
    /// Change the operators of the chosen events, each from what it has.
    fn events_turn(&mut self, done: &str, change: impl Fn(&mut Operators) -> Result<()>) -> Result<()> {
        let s = self.events_scene()?;
        let picks = self.events_picked(&s, false)?;
        let all = groups(&picks, s.events(), |e| {
            let mut o = e.acts();
            change(&mut o)?;
            Ok(o)
        })?;
        let steps = all.into_iter().map(|(o, k)| (k, Op::Act(o))).collect();
        self.events_run(steps, "Changing", known(done).show().into_owned())?;
        self.events.picks = picks;
        Ok(())
    }
    pub(super) fn events_act(&mut self, k: Key, s: &Scene) -> Result<()> {
        match k {
            Key::Panel(d) => {
                self.stretch_leave();
                let now = Side::ALL.iter().position(|p| *p == self.events.panel);
                let next = now.unwrap_or(0) as i32 + i32::from(d);
                self.events.panel = Side::ALL[next.rem_euclid(Side::ALL.len() as i32) as usize];
                self.status = match self.events.panel {
                    Side::Event => INTRO,
                    Side::Operators => "When the chosen events play, and how often",
                    Side::Curves => "",
                }
                .into();
                self.carried_turned();
            }
            Key::Pass(d) => {
                self.events.pass = (i32::from(self.events.pass) + i32::from(d)).rem_euclid(8) as u8;
                self.events.panel = Side::Operators;
                self.stretch_leave();
                self.status = said!("Pass {pass}   •   Alt+Shift+Z switches it", pass = self.events.pass + 1);
            }
            Key::OnSlices(d) => {
                let to = i32::from(self.events.slices) + i32::from(d);
                self.events.slices = to.rem_euclid(i32::from(SLICES)) as u8;
                self.status = match on_slices(self.events.slices) {
                    (_, o) if o.is_default() => say("Slices are plain events").into(),
                    (_, o) if o.repeats > 1 => said!("Slices play {repeats} times each", repeats = o.repeats),
                    (name, _) => said!("Slices play {name} of the time", name),
                };
            }
            Key::When(d) => {
                let picks = self.events_picked(s, false)?;
                // All of them get what follows the first one's.
                let mut o = s.events()[picks[0]].acts();
                Change::When(d).apply(&mut o)?;
                let to = o.occurrence;
                return self.events_turn(&told!("Condition: {to}", to = to.name()), |o| {
                    o.occurrence = to;
                    Ok(())
                });
            }
            Key::Turn(i) => {
                let i = i.unwrap_or(self.events.pass);
                self.events.pass = i;
                let picks = self.events_picked(s, false)?;
                let first = s.events()[picks[0]].acts();
                let mut now = first;
                Change::Turn(i).apply(&mut now)?;
                let on = now.mask >> i & 1 != 0;
                let done = told!("Pass {number} of {cycles} {what}", number = i + 1, cycles = first.cycles, what = if on { "plays" } else { "rests" });
                return self.events_turn(&done, |o| match i < o.cycles && (o.mask >> i & 1 != 0) != on {
                    true => Change::Turn(i).apply(o),
                    false => Ok(()),
                });
            }
            Key::Plain => return self.events_turn("Operators removed", |o| Change::Clear.apply(o)),
            Key::Reseed => {
                let picks = self.events.picks.clone();
                self.events_op(true, Op::Reseed, "Choosing", "New seed: the clip chooses anew")?;
                self.events.picks = picks;
            }
            Key::WriteOut(false) => {
                let (track, place) = (s.track, s.place);
                self.arrange_change("Write out operators", |s| s.write_out(track, place, None))?;
                self.events.picks.clear();
                self.events_tidy();
            }
            Key::WriteOut(true) => {
                let range = self.arrange.range.context("Mark a stretch of time first")?;
                let tracks = self.chosen().0;
                self.arrange_change("Write out operators", |s| {
                    for i in tracks {
                        write_stretch(s, i, range)?;
                    }
                    Ok(())
                })?;
                self.events_tidy();
            }
            Key::Fills(d) => {
                let all = Play::FILLS;
                let now = all.iter().position(|f| f.0 == self.now.session.play.fill);
                let to = now.unwrap_or(0) as i32 + i32::from(d);
                let to = all[to.rem_euclid(all.len() as i32) as usize];
                self.arrange_change("Fills", |s| {
                    s.play.fill = to.0;
                    Ok(())
                })?;
                self.status = said!("Fills: {to}   •   Ctrl+Z to undo", to = to.1);
            }
            _ => {}
        }
        Ok(())
    }

    // ----------------------------------------------------------- inspector

    /// Rows of the inspector for the chosen events: what each says, whether
    /// they agree, and whether it can be typed.
    pub(in crate::studio) fn events_rows(&self) -> Vec<(Field, &'static str, (String, bool), bool)> {
        if !(self.events_shown() || self.events_focused()) || self.layout.mixing() {
            return vec![];
        }
        let Ok(s) = self.events_scene() else { return vec![] };
        let picks = self.events.picks.iter().filter_map(|k| s.events().get(*k));
        let all: Vec<Operators> = picks.map(Audio::acts).collect();
        if all.is_empty() {
            return vec![];
        }
        let of = |f: fn(&Operators) -> String| agree(all.iter().map(f), String::clone);
        let act = |a: Act| Field::Event(Some(a));
        vec![
            (act(Act::Chance), "Chance", of(|o| told!("{chance}%", chance = o.chance)), true),
            (Field::Event(None), "Plays", of(|o| crate::lang::say(o.occurrence.name()).into()), false),
            (act(Act::Passes), "Passes", of(|o| o.cycles.to_string()), true),
            (Field::EventTurn, "In passes", of(turn_name), true),
            (act(Act::Repeats), "Repeats", of(|o| o.repeats.to_string()), true),
            (act(Act::Rate), "Rate", of(|o| say(rate_name(o.rate)).into()), false),
            (act(Act::Timing), "Speed up", of(|o| told!("{curve:+}", curve = o.curve)), true),
            (act(Act::Loudness), "Louder", of(|o| told!("{ramp:+}", ramp = o.ramp)), true),
        ]
    }
    pub(in crate::studio) fn events_inspect(&mut self, f: Field, change: &Turned) -> Result<()> {
        self.release()?;
        match (f, change) {
            (Field::Event(Some(a)), Turned::Step(d, fine)) => {
                let unit = if *fine { 1 } else { 10 };
                let steps = a.steps(d * unit);
                self.events_turn("Operators changed", |o| {
                    *o = a.turned(*o, steps);
                    Ok(())
                })
            }
            (Field::Event(Some(a)), Turned::Set(text) | Turned::Add(text)) => {
                let typed = number(text)?.0.round();
                // An amount goes on top of what each of them has.
                let add = matches!(change, Turned::Add(_));
                self.events_turn("Operators changed", |o| {
                    let to = |now: f64| if add { now + typed } else { typed };
                    match a {
                        Act::Chance => o.chance = to(o.chance.into()).clamp(0., 100.) as u8,
                        Act::Timing => o.curve = to(o.curve.into()).clamp(-100., 100.) as i8,
                        Act::Loudness => o.ramp = to(o.ramp.into()).clamp(-100., 100.) as i8,
                        // By the same steps as the panel, so its limits hold.
                        _ => {
                            let now = if a == Act::Passes { o.cycles } else { o.repeats };
                            let by = to(now.into()).clamp(1., 64.) as f32 - f32::from(now);
                            *o = a.turned(*o, by * 4.);
                            if a == Act::Repeats {
                                o.rate = 0;
                            }
                        }
                    }
                    Ok(())
                })
            }
            (Field::Event(None), Turned::Step(d, _)) => {
                let s = self.events_scene()?;
                self.events_act(Key::When(d.signum() as i8), &s)
            }
            (Field::EventTurn, Turned::Step(d, _)) => {
                let s = self.events_scene()?;
                match d.signum() {
                    1 => self.events_act(Key::Turn(None), &s),
                    _ => self.events_act(Key::Pass(1), &s),
                }
            }
            (Field::EventTurn, Turned::Set(text)) => {
                let text = text.replace(',', " ");
                let all: Vec<u8> = text
                    .split_whitespace()
                    .map(|p| p.parse().context("Type the passes that play, such as 1 3 4"))
                    .collect::<Result<_>>()?;
                let good = !all.is_empty() && all.iter().all(|p| (1..=8).contains(p));
                ensure!(good, "Type the passes that play, such as 1 3 4");
                self.events_turn("Operators changed", |o| {
                    let most = *all.iter().max().unwrap_or(&1);
                    o.cycles = o.cycles.max(most).max(2);
                    let rest = !((1u16 << o.cycles) - 1) as u8;
                    o.mask = all.iter().fold(rest, |m, p| m | 1 << (p - 1));
                    Ok(())
                })
            }
            _ => Ok(()),
        }
    }
}
/// Write out every clip of a track with operators, as far as a stretch of time
/// goes.
fn write_stretch(s: &mut session::Session, track: usize, range: (u64, u64)) -> Result<()> {
    let mut k = 0;
    while let Some(c) = s.tracks[track].lane.clips.get(k) {
        if c.acting() && c.start < range.1 && range.0 < c.end() {
            if let Place::Clip(at) = s.write_out(track, Place::Clip(k), Some(range))? {
                k = at;
            }
        }
        k += 1;
    }
    Ok(())
}

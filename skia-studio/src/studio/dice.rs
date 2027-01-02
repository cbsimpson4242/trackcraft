// SPDX-License-Identifier: GPL-3.0-or-later
//! Random ranges of points: how far each may land from its value, and which
//! dice it is thrown with. The same steps, the same typed text and the same
//! rows of the inspector serve the points of a lane, those of the automation
//! page and those of the expression curves of notes.
use super::{inspector::Field, *};
use crate::{
    audio::automation::{dice as thrown, Param, Point},
    session::{expression::Lane, notefx::hash},
};

pub(super) const TEMPO: &str = "Tempo has no random ranges";
pub(super) const NONE: &str = "No point here has a random range";

/// What an edit does to a range. All are shares of the whole setting.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Turn {
    /// By so much, but never less than nothing.
    By(f32),
    Is(f32),
}
impl Turn {
    pub fn on(self, old: f32) -> f32 {
        let new = match self {
            Self::By(d) => old + d,
            Self::Is(x) => x,
        };
        // Steps down end at nothing and not close to it.
        if new < 5e-4 {
            0.
        } else {
            new.min(1.)
        }
    }
}
/// One step of a key. A setting of steps goes by its own.
pub(super) fn step(steps: u32) -> f32 {
    match steps {
        0 => 0.05,
        n => 1. / n as f32,
    }
}
/// "±10 %", "10" or "25 ct" as a number.
fn amount(text: &str) -> Result<f32> {
    let text = text.trim().to_lowercase();
    let low = lang::meant(&text, &crate::texts!["none", "off"]).is_some();
    let text = lang::typed(&text);
    let body = text.trim_start_matches(['±', '+']).trim();
    let units = crate::texts!["percent", "cents", "cent", "ct", "%"];
    let cut = units.iter().find_map(|u| body.strip_suffix(u).or_else(|| body.strip_suffix(say(u))));
    let n: Option<f32> = cut.unwrap_or(body).trim().parse().ok();
    let n = if low { Some(0.) } else { n };
    let n = n.filter(|n| n.is_finite());
    n.context("Type how far to both sides, such as 10, or 0 for none")
}
/// What was typed for the points of a setting, as a share of it.
pub(super) fn share(text: &str) -> Result<f32> {
    let n = amount(text)?;
    ensure!((0. ..=100.).contains(&n), "Type a range from 0 to 100 %");
    Ok(n / 100.)
}
pub(super) fn show(spread: f32) -> String {
    match spread {
        0. => say("None").into(),
        s if (s * 100. - (s * 100.).round()).abs() < 0.05 => told!("±{number:.0}%", number = s * 100.),
        s => told!("±{number:.1}%", number = s * 100.),
    }
}
/// The same for a point of a note, in the unit of its lane.
pub fn show_note(lane: Lane, spread: i16) -> String {
    match (lane, spread) {
        (_, 0) => say("None").into(),
        (Lane::Pitch, s) => told!("±{s} ct", s),
        (_, s) if s % 10 == 0 => told!("±{number}%", number = s / 10),
        (_, s) => told!("±{what:.1}%", what = f32::from(s) / 10.),
    }
}
fn typed_note(lane: Lane, text: &str) -> Result<i16> {
    let n = amount(text)?;
    let (most, by, unit) = match lane {
        Lane::Pitch => (f32::from(lane.widest()), 1., "ct"),
        _ => (f32::from(lane.widest()) / 10., 10., "%"),
    };
    ensure!(
        (0. ..=most).contains(&n),
        "Type a range from 0 to {most:.0} {unit}",
        most,
        unit);
    Ok((n * by).round() as i16)
}
/// Numbers that nobody can foresee, for new dice.
pub(super) fn chance() -> u32 {
    use std::time::{SystemTime, UNIX_EPOCH};
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = now.map_or(0, |t| t.as_nanos() as u64);
    // Two calls may come within one tick of the clock.
    static CALLS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let call = CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    hash(now, call) as u32
}
/// Other ranges for some points of a curve.
pub(super) fn widened(points: &[Point], times: &[u64], turn: Turn, chance: u32) -> Vec<Point> {
    let mut all = points.to_vec();
    let picked = |p: &Point| times.contains(&p.at);
    thrown::widen(&mut all, picked, |s| turn.on(s), chance);
    all
}

/// Whose points the inspector is about.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Whose {
    /// Of the automation page.
    Page,
    Lane,
    Notes,
}

impl Studio {
    fn range_whose(&self) -> Option<Whose> {
        let notes = self.tab == Tab::Notes && self.roll_ready() && !self.layout.mixing();
        if notes && self.midi.roll.feel_picked().is_some_and(|p| !p.is_empty()) {
            return Some(Whose::Notes);
        }
        let curve = self.curve_ready() && !self.envelope.selected.is_empty() && !self.on_tempo();
        if curve && self.curve_points().iter().any(|p| self.envelope.selected.contains(&p.at)) {
            return Some(Whose::Page);
        }
        let l = &self.arrange.strands;
        let some = l.chosen.iter().any(|c| c.param != Param::Tempo);
        some.then_some(Whose::Lane)
    }
    /// Rows of the inspector about the chosen points: what they say, whether
    /// they differ, and whether they can be typed.
    pub(super) fn range_rows(&self) -> Vec<(Field, &'static str, (String, bool), bool)> {
        let Some(whose) = self.range_whose() else {
            return vec![];
        };
        let (range, some) = match whose {
            Whose::Notes => {
                let lane = self.midi.roll.feel_lane().unwrap_or(Lane::Pitch);
                let all = self.midi.roll.feel_picked().unwrap_or_default();
                let some = all.iter().any(|s| *s > 0);
                (inspector::agree(all.into_iter(), |s| show_note(lane, *s)), some)
            }
            _ => {
                let all: Vec<f32> = match whose {
                    Whose::Page => {
                        let chosen = &self.envelope.selected;
                        let all = self.curve_points();
                        let all = all.iter().filter(|p| chosen.contains(&p.at));
                        all.map(Point::spread).collect()
                    }
                    _ => self.strand_spreads(),
                };
                let some = all.iter().any(|s| *s > 0.);
                (inspector::agree(all.into_iter(), |s| show(*s)), some)
            }
        };
        let dice = if some { "Throw anew" } else { "None" };
        vec![
            (Field::Range, "Random range", range, true),
            (Field::Dice, "Dice", (say(dice).into(), false), false),
        ]
    }
    /// A step or a typed text for one of them. `text` with true is added to
    /// what each point has.
    pub(super) fn range_edit(
        &mut self,
        f: Field,
        by: std::result::Result<(i32, bool), (&str, bool)>,
    ) -> Result<()> {
        let whose = self.range_whose().context("Choose points first")?;
        if f == Field::Dice {
            return match whose {
                Whose::Page => self.curve_dice(),
                Whose::Lane => self.strand_dice(),
                Whose::Notes => self.roll_command(roll::Key::Feel(roll::feel::Way::Dice)),
            };
        }
        if whose == Whose::Notes {
            let lane = self.midi.roll.feel_lane().unwrap_or(Lane::Pitch);
            let turn = match by {
                Ok((d, fine)) => {
                    let big = roll::dice::range_step(lane);
                    (d as i16 * if fine { (big / 10).max(1) } else { big }, true)
                }
                Err((text, true)) if text.trim().starts_with('-') => {
                    (-typed_note(lane, &text.trim()[1..])?, true)
                }
                Err((text, more)) => (typed_note(lane, text)?, more),
            };
            self.editable()?;
            self.release()?;
            let edit = self.midi.roll.feel_spread(turn)?;
            return edit.map_or(Ok(()), |e| self.roll_apply(e));
        }
        let turn = |steps: u32| -> Result<Turn> {
            Ok(match by {
                Ok((d, true)) if steps == 0 => Turn::By(d as f32 * 0.005),
                Ok((d, _)) => Turn::By(d as f32 * step(steps)),
                Err((text, true)) => match text.trim().strip_prefix('-') {
                    Some(less) => Turn::By(-share(less)?),
                    None => Turn::By(share(text)?),
                },
                Err((text, false)) => Turn::Is(share(text)?),
            })
        };
        match whose {
            Whose::Page => self.curve_range_turn(None, turn),
            _ => self.strand_range_turn(None, turn),
        }
    }
    /// New dice for every range of the song at once.
    pub(super) fn dice_song(&mut self) -> Result<()> {
        ensure!(self.dice_song_refusal().is_none(), "Nothing in this song has a random range");
        self.arrange_change("New dice for the song", |s| {
            let old = s.play.dice;
            let new = thrown::number(old, chance());
            s.play.dice = if new == 0 || new == old { old ^ 1 | 2 } else { new };
            Ok(())
        })?;
        self.status = say("Every random range of the song lands elsewhere now   •   Ctrl+Z to undo").into();
        Ok(())
    }
    pub(super) fn dice_song_refusal(&self) -> Option<&'static str> {
        let some = self.now.session.any_range();
        (!some).then_some("Nothing in this song has a random range")
    }
}

#[cfg(test)]
#[path = "dice_tests.rs"]
mod tests;

// SPDX-License-Identifier: GPL-3.0-or-later
//! Values and times that are typed: "-6 dB at 5.1.1", "2.4 kHz", "@ 12.5 s".
//! A value is read in the unit in which the setting shows it, whatever that
//! is, by looking for the number that the setting would show the same way.
use super::{edit::Edits, *};
use crate::audio::plugins::live;
use entry::What;

/// What is being asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Value and time of the selected points.
    Point,
    /// How often a stretch is repeated.
    Times,
    /// Random range of the selected points.
    Range,
    /// Name of automation clips, and of one in the library.
    Name,
    Save,
}

/// The first number in a text, with what follows it.
fn number(text: &str) -> Option<(f64, &str)> {
    let text = text.trim();
    let body = text.strip_prefix('+').unwrap_or(text);
    let end = body
        .char_indices()
        .find(|(i, c)| !(c.is_ascii_digit() || *c == '.' || *i == 0 && *c == '-'))
        .map_or(body.len(), |c| c.0);
    let n: f64 = body[..end].parse().ok()?;
    n.is_finite().then(|| (n, body[end..].trim()))
}
/// The part of a shown value that is a number, times a thousand where its unit
/// says so.
fn worth(text: &str) -> Option<f64> {
    let text = lang::typed(text);
    let (n, unit) = number(&text)?;
    let unit = unit.to_lowercase();
    let left = unit.starts_with('l') || unit == "a";
    let big = unit.starts_with("khz") || unit == "k" || unit == "s";
    Some(match big {
        true => n * 1000.,
        _ if left => -n,
        _ => n,
    })
}
/// The place of a typed value in the range of a setting.
pub(in crate::studio) fn parse(scale: &Scale, text: &str) -> Option<f32> {
    let text = text.trim();
    let low = text.to_lowercase();
    if low.is_empty() {
        return None;
    }
    let shown = |v: f32| scale.show(v).to_lowercase();
    // A name, as of a kind of filter or a switch.
    let steps = scale.steps();
    if steps > 0 && steps <= 4096 {
        let all = (0..=steps).map(|i| i as f32 / steps as f32);
        let named: Vec<f32> = all.filter(|v| shown(*v) == low).collect();
        if let Some(v) = named.first() {
            return Some(*v);
        }
    }
    for end in [0., 0.5, 1.] {
        // "C", "Middle" and "-inf dB" are at one of these.
        let name = shown(end);
        if name == low || low == "-inf" && name.starts_with("-inf") {
            return Some(end);
        }
    }
    let want = worth(&low)?;
    // Anything that has a number at each place is looked through for the
    // closest one, first coarsely and then between two neighbours.
    let at = |v: f32| worth(&shown(v));
    let n = if steps > 0 { steps.min(4096) } else { 512 };
    let far = |v: f32| at(v).map(|x| (x - want).abs());
    let mut best: Option<(f64, f32)> = None;
    for i in 0..=n {
        let v = i as f32 / n as f32;
        if let Some(d) = far(v) {
            if best.is_none_or(|b| d < b.0) {
                best = Some((d, v));
            }
        }
    }
    let (_, near) = best?;
    let ends = [at(0.), at(0.001), at(0.999), at(1.)];
    let known: Vec<f64> = ends.into_iter().flatten().collect();
    let least = known.iter().copied().fold(f64::MAX, f64::min);
    let most = known.iter().copied().fold(f64::MIN, f64::max);
    if want < least.min(at(near)?) - 1e-6 || want > most.max(at(near)?) + 1e-6 {
        return None;
    }
    if steps > 0 {
        return Some(near);
    }
    let cell = 1. / n as f32;
    // What the number means exactly, for those that are shown in whole units.
    let exact = [
        want,
        want / 100.,
        10f64.xpowf(want / 20.),
        want * 1000.,
        want / 1000.,
        (want + 100.) / 200.,
    ];
    let fits = |v: &f32| far(*v).is_some_and(|d| d <= want.abs().max(1.) * 1e-3 + 1e-9);
    let close = |v: &f32| (v - near).abs() <= 2. * cell;
    let mut all = exact.iter().map(|x| scale.norm(*x));
    if let Some(v) = all.find(|v| (0. ..=1.).contains(v) && fits(v) && close(v)) {
        return Some(v);
    }
    // Between two places that show less and more.
    let (mut a, mut b) = ((near - cell).max(0.), (near + cell).min(1.));
    let rises = at(b)? >= at(a)?;
    for _ in 0..40 {
        let m = (a + b) / 2.;
        match (at(m)? < want) == rises {
            true => a = m,
            false => b = m,
        }
    }
    Some(b)
}

/// Words that were given to a plug-in, and the points that they are for.
pub(super) struct Asked {
    /// The plug-in and its parameter.
    at: (u64, u32),
    words: String,
    revision: u64,
    place: Place,
    times: Vec<u64>,
    to: Option<u64>,
}
/// A number within the range of a parameter whose plug-in does not help.
fn plain(scale: &Scale, text: &str) -> Result<f32> {
    let (low, high) = (scale.plain(0.), scale.plain(1.));
    let v = number(&lang::typed(text)).filter(|n| n.1.is_empty()).map(|n| n.0);
    let v = v.filter(|v| (low..=high).contains(v));
    let v = v.with_context(|| told!("“{text}” means nothing here. {low} to {high} do", text = own(text), low, high))?;
    Ok(scale.norm(v))
}

impl Studio {
    /// "5.1.1" is a bar with beat and sixteenth, "12.5 s" seconds.
    fn strand_when(&self, text: &str) -> Option<u64> {
        let text = text.trim().to_lowercase();
        let text = lang::typed(&text);
        let secs = text.strip_suffix("ms").map(|t| (t, 0.001));
        let secs = secs.or_else(|| text.strip_suffix('s').map(|t| (t, 1.)));
        if let Some((n, unit)) = secs {
            let n: f64 = n.trim().parse().ok()?;
            let at = n * unit * RATE as f64;
            let fits = (0. ..=MAX_FRAMES as f64).contains(&at);
            return fits.then(|| at.round() as u64);
        }
        let parts: Vec<u64> = text
            .split('.')
            .map(|p| p.trim().parse().ok())
            .collect::<Option<_>>()?;
        let (bar, beat, part) = match parts[..] {
            [bar] => (bar, 1, 1),
            [bar, beat] => (bar, beat, 1),
            [bar, beat, part] => (bar, beat, part),
            _ => return None,
        };
        if bar == 0 || beat == 0 || part == 0 || bar > 1_000_000 || beat > 32 || part > 4 {
            return None;
        }
        let map = self.now.session.sections();
        let from = tempo::bar(&map, bar);
        let unit = tempo::at(&map, from).unit();
        let on = (beat - 1) as f64 * unit + (part - 1) as f64 * unit / 4.;
        let at = tempo::frame(&map, tempo::beat(&map, from as f64) + on);
        (at <= MAX_FRAMES).then_some(at)
    }
    pub(in crate::studio) fn strand_ask(&mut self, ask: Ask) -> Result<()> {
        self.editable()?;
        let place = self.strand_lane()?;
        if place.param == Param::Tempo {
            self.tempo_free()?;
        }
        let l = &self.arrange.strands;
        match ask {
            Ask::Point => {
                let times = l.times(place.owner, &place.param);
                let at = *times.first().context("Select a point first")?;
                let points = self.strand_points(place.owner, &place.param);
                let i = points.binary_search_by_key(&at, |p| p.at);
                let p = i.map_or(None, |i| points.get(i)).copied();
                let p = p.context("This point is gone")?;
                let n = times.len();
                let text = told!(
                    "{strand_value} @ {what:.5} s",
                    strand_value = self.strand_value(place.owner, &place.param, p.value),
                    what = at as f64 / RATE as f64
                );
                let title = match n {
                    1 => say("Value and time of this point").into(),
                    n => told!("Value of {n} points, and time of the first", n),
                };
                let note = "Such as -6 dB @ 5.1.1 or @ 12.5 s. Either part can be left out";
                self.enter(What::Strand(ask), &title, text, note);
            }
            Ask::Times => {
                ensure!(l.mark.is_some() || !l.chosen.is_empty(), edit::NO_AIM);
                let note = "How many times it comes again after itself";
                self.enter(What::Strand(ask), "Repeat automation", "4".into(), note);
            }
            Ask::Range => {
                if let Some(why) = self.strand_range_refusal(false) {
                    bail!(why);
                }
                let all = self.strand_spreads();
                let title = told!("Random range of {what}", what = arrange::count(all.len(), "point"));
                let (text, mixed) =
                    inspector::agree(all.into_iter(), |s| super::super::dice::show(*s));
                let text = if mixed || text == say("None") { String::new() } else { text };
                let note = "Percent of the setting to both sides, such as 10. 0 takes it away";
                self.enter(What::Strand(ask), &title, text, note);
            }
            Ask::Name => return self.strand_key(Key::Block(blocks::Deed::Name)),
            Ask::Save => return self.strand_key(Key::Block(blocks::Deed::Save)),
        }
        Ok(())
    }
    /// What was typed for it.
    pub(in crate::studio) fn strand_typed(&mut self, ask: Ask, text: &str) -> Result<()> {
        match ask {
            Ask::Name => return self.blocks_named(text),
            Ask::Save => return self.blocks_save(text),
            Ask::Range => {
                let to = super::super::dice::share(text)?;
                return self
                    .strand_range_turn(None, |_| Ok(super::super::dice::Turn::Is(to)));
            }
            _ => {}
        }
        if ask == Ask::Times {
            let n = text.trim().parse().ok();
            return self.strand_again(n.context("Type a whole number")?);
        }
        let place = self.strand_lane()?;
        let (owner, param) = (place.owner, place.param);
        let (value, when) = match text.split_once('@') {
            Some((v, t)) => (v.trim(), Some(t.trim())),
            None => (text.trim(), None),
        };
        let scale = self.strand_scale(owner, &param);
        let scale = scale.context("This setting is no longer here")?;
        let times = self.arrange.strands.times(owner, &param).to_vec();
        let first = *times.first().context("Select a point first")?;
        let points = self.strand_points(owner, &param).into_owned();
        // The text shows less than the point may have. What was not changed
        // stays as exact as it was.
        let old = points.binary_search_by_key(&first, |p| p.at);
        let old = old.map_or(0., |i| points[i].value);
        let same = value == scale.show(old);
        let mut asks = None;
        let v = match value.is_empty() || same {
            true => None,
            false if scale.hosted().is_some() => {
                asks = scale.hosted();
                None
            }
            false => {
                let low = scale.show(0.);
                let v = parse(&scale, value);
                Some(v.with_context(|| told!("Type a value from {low} to {show}", low, show = scale.show(1.)))?)
            }
        };
        let at = match when.filter(|t| !t.is_empty()) {
            None => None,
            Some(t) => {
                let at = self.strand_when(t);
                Some(at.context("Type a time such as 5.1.1 or 12.5 s")?)
            }
        };
        let same = |at: &u64| told!("{what:.5}", what = *at as f64 / RATE as f64);
        let at = at.filter(|at| same(at) != same(&first));
        if let Some((uid, id)) = asks {
            // Only the plug-in knows what its words mean. It answers later.
            let asked = Asked {
                at: (uid, id),
                words: value.into(),
                revision: self.now.id,
                place: Place::new(owner, param.clone()),
                times: times.clone(),
                to: at,
            };
            let runs = live::find(uid).filter(|i| i.status() == live::Status::Running);
            let Some(i) = runs else {
                let v = plain(&scale, value)?;
                return self.strand_put(&asked.place, &times, Some(v), at);
            };
            i.order(live::Job::Mean(id, value.into()));
            self.arrange.strands.asked = Some(asked);
            self.status = said!("Asking {label} what that means", label = i.label);
            return Ok(());
        }
        self.strand_put(&Place::new(owner, param), &times, v, at)
    }
    /// A plug-in says what a typed value means. By then the points have to be
    /// the ones that it was typed for.
    pub(in crate::studio) fn strand_meant(
        &mut self,
        from: (u64, u32),
        words: &str,
        value: Option<f64>,
    ) -> Result<()> {
        let mine = |a: &mut Asked| a.at == from && a.words == words;
        let Some(asked) = self.arrange.strands.asked.take_if(mine) else {
            return Ok(());
        };
        let scale = self.strand_scale(asked.place.owner, &asked.place.param);
        let scale = scale.context("This setting is no longer here")?;
        ensure!(
            asked.revision == self.now.id,
            "The song has changed meanwhile. Type the value again"
        );
        let v = match value {
            Some(v) => scale.norm(v),
            None => plain(&scale, words)?,
        };
        self.strand_put(&asked.place, &asked.times, Some(v), asked.to)
    }
    /// Give points a value, and the first of them a time.
    fn strand_put(
        &mut self,
        place: &Place,
        times: &[u64],
        v: Option<f32>,
        at: Option<u64>,
    ) -> Result<()> {
        let (owner, param) = (place.owner, place.param.clone());
        let points = self.strand_points(owner, &param).into_owned();
        let first = *times.first().context("Select a point first")?;
        let dt = at.map_or(0, |at| at as i64 - first as i64);
        ensure!(
            param != Param::Tempo || first > 0 || dt == 0,
            "The tempo at the start stays there"
        );
        let (out, times) = edit::swapped(&points, times, |p| Point {
            at: (p.at as i64 + dt).clamp(0, MAX_FRAMES as i64) as u64,
            value: v.unwrap_or(p.value),
            ..*p
        });
        let edits: Edits = vec![(owner, param.clone(), out)];
        let done = self.strand_apply("Set a point", None, edits)?;
        let tempo = param == Param::Tempo;
        let keep = Chosen {
            owner,
            param,
            times,
        };
        self.strand_chosen(vec![keep], tempo && done);
        self.strand_say();
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    /// Whatever a setting shows can be typed again and means the same.
    #[test]
    fn a_value_is_read_as_it_is_shown() {
        let s = Session::demo().unwrap();
        let mut n = 0;
        for owner in s.owners() {
            for p in auto::list(&s, owner) {
                let scale = auto::info(&s, owner, &p).unwrap().scale;
                for v in [0., 0.13, 0.25, 0.5, 0.77, 1.] {
                    let v = envelope::land(Some(scale), v);
                    let text = scale.show(v);
                    let back = parse(&scale, &text);
                    let back = back.unwrap_or_else(|| panic!("{p:?}: {text}"));
                    let again = scale.show(back);
                    let same = again == text
                        || worth(&again)
                            .zip(worth(&text))
                            .is_some_and(|(a, b)| (a - b).abs() <= b.abs().max(1.) * 0.011);
                    assert!(same, "{p:?}: {text} became {again}");
                    n += 1;
                }
            }
        }
        assert!(n > 100, "{n}");
    }
}

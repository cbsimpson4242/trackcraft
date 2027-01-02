// SPDX-License-Identifier: GPL-3.0-or-later
//! The side inputs of a plug-in, each with a source of its own.
//!
//! The first one is kept where the only one of older projects is. Any other is
//! kept with the name that the plug-in gives it, and is found again by it if
//! the plug-in puts its inputs into another order. The list of inputs itself is
//! known only while the program runs, and comes from the plug-in every time.
use crate::lang::say;
use super::{wire::Known, *};

/// Most side inputs of one plug-in that are used.
pub const MAX_SIDES: usize = 16;

/// The source of a side input behind the first one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Further {
    /// Its place among the side inputs, which is at least one.
    pub at: u8,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    pub tap: Tap,
}

/// Audio for the side inputs of a block: stereo, one input after another, and
/// only those whose bits are set.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sides<'a> {
    pub which: u32,
    pub pcm: &'a [f32],
}
impl<'a> Sides<'a> {
    pub fn fits(&self, samples: usize) -> bool {
        self.which < 1 << MAX_SIDES
            && self.pcm.len() == self.which.count_ones() as usize * samples
            && self.which & 1 << MAX_SIDES == 0
    }
    /// What an input gets, if anything is connected to it.
    pub fn get(&self, at: usize, samples: usize) -> Option<&'a [f32]> {
        if at >= MAX_SIDES || self.which & 1 << at == 0 {
            return None;
        }
        let ahead = (self.which & ((1 << at) - 1)).count_ones() as usize;
        self.pcm.get(ahead * samples..(ahead + 1) * samples)
    }
}
impl Wanted {
    /// Whether an input bus is connected, where `mains` of them, one or none,
    /// are not side inputs. An instrument often has no main one.
    pub fn input(&self, bus: usize, mains: usize) -> bool {
        match bus.checked_sub(mains) {
            None => true,
            Some(at) => at < MAX_SIDES && self.sides & 1 << at != 0,
        }
    }
}
/// What a plug-in tells of its input buses, less the main one. One without
/// channels is left out at the end, and stays as a place in between.
pub(super) fn told(all: impl Iterator<Item = Output>) -> Vec<Output> {
    let mut all: Vec<_> = all.take(MAX_SIDES).collect();
    while all.last().is_some_and(|b| b.channels == 0) {
        all.pop();
    }
    all
}
/// The list is not part of a project, so that one is the same after a plug-in
/// has run as before.
pub(super) fn thin<S: serde::Serializer>(has: &Opened, to: S) -> std::result::Result<S::Ok, S::Error> {
    let sides = Known::default();
    Opened { sides, ..has.clone() }.serialize(to)
}

#[allow(dead_code)] // Classic plays with sources but does not choose them.
impl Plugin {
    /// Its side inputs, by name. Until it has run, there are those that it was
    /// known to have.
    pub fn sides(&self) -> Vec<Output> {
        if !self.has.sides.is_empty() || !self.has.side {
            return self.has.sides.0.clone();
        }
        let last = self.further.last().map_or(0, |f| f.at as usize);
        let named = |i: usize| {
            let kept = self.further.iter().find(|f| f.at as usize == i);
            Output {
                name: kept.map_or(String::new(), |f| f.name.clone()),
                channels: 2,
            }
        };
        (0..=last).map(named).collect()
    }
    /// What a side input is called.
    pub fn side_name(&self, at: usize) -> String {
        let name = self.sides().get(at).map(|b| b.name.trim().to_string());
        match name.filter(|n| !n.is_empty()) {
            Some(name) => name,
            None if self.sides().len() < 2 => say("Side input").into(),
            None => told!("Side input {at}", at = at + 1),
        }
    }
    /// The source of a side input, whether or not there is such an input.
    pub fn tap(&self, at: usize) -> Option<Tap> {
        match at {
            0 => self.key,
            _ => (self.further.iter().find(|f| f.at as usize == at)).map(|f| f.tap),
        }
    }
    pub fn listen_to(&mut self, at: usize, tap: Option<Tap>) {
        if at == 0 {
            self.key = tap;
            return;
        }
        let name = self.sides().get(at).map_or(String::new(), |b| b.name.clone());
        self.further.retain(|f| f.at as usize != at);
        let at = at.min(MAX_SIDES - 1) as u8;
        self.further
            .extend(tap.map(|tap| Further { at, name, tap }));
        self.further.sort_by_key(|f| f.at);
    }
    /// All that have a source, whether there are such inputs or not.
    pub fn taps(&self) -> impl Iterator<Item = (usize, Tap)> + '_ {
        let further = self.further.iter().map(|f| (f.at as usize, f.tap));
        self.key.map(|t| (0, t)).into_iter().chain(further)
    }
    /// Those that the plug-in really hears.
    pub fn ears(&self) -> impl Iterator<Item = (usize, Tap)> + '_ {
        let there = |i: usize| match self.has.sides.get(i) {
            Some(bus) => bus.channels > 0,
            None => self.has.side && (i == 0 || self.has.sides.is_empty()),
        };
        self.taps().filter(move |t| there(t.0))
    }
    pub fn taps_mut(&mut self, f: &mut dyn FnMut(&mut Option<Tap>)) {
        f(&mut self.key);
        self.further.retain_mut(|x| {
            let mut tap = Some(x.tap);
            f(&mut tap);
            tap.is_some_and(|t| {
                x.tap = t;
                true
            })
        });
    }
    /// The inputs that are to be connected, as bits.
    pub fn side_bits(&self) -> u32 {
        let bits = self.ears().map(|t| 1 << t.0.min(MAX_SIDES - 1));
        bits.fold(0, |a, b: u32| a | b)
    }
    /// Sources go along with their inputs if those have another place now.
    pub(super) fn refind_sides(&mut self) {
        let sides = &self.has.sides;
        let mut taken: Vec<u8> = vec![];
        for f in &mut self.further {
            let same = |b: &Output| b.name == f.name;
            let here = sides.get(f.at as usize).is_some_and(same);
            if sides.is_empty() || f.name.is_empty() || here {
                taken.push(f.at);
                continue;
            }
            // Never the first one, which has a source of its own.
            let mut all = sides.iter().enumerate().skip(1).filter(|b| same(b.1));
            if let (Some((at, _)), None) = (all.next(), all.next()) {
                if !taken.contains(&(at as u8)) {
                    f.at = at as u8;
                }
            }
            taken.push(f.at);
        }
        self.further.sort_by_key(|f| f.at);
        self.further.dedup_by_key(|f| f.at);
    }
    pub(super) fn valid_sides(&self) -> bool {
        self.further.iter().all(|f| {
            (1..MAX_SIDES).contains(&(f.at as usize))
                && f.name.chars().count() <= 200
                && f.tap.valid()
        }) && self.further.is_sorted_by(|a, b| a.at < b.at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tap(id: u16) -> Tap {
        Tap::track(id).unwrap()
    }
    fn bus(name: &str) -> Output {
        Output {
            name: name.into(),
            channels: 2,
        }
    }
    #[test]
    fn each_input_gets_its_part_of_the_block() {
        let pcm: Vec<f32> = (0..12).map(|x| x as f32).collect();
        let s = Sides {
            which: 0b1011,
            pcm: &pcm,
        };
        assert!(s.fits(4) && !s.fits(6));
        assert_eq!(s.get(0, 4), Some(&pcm[..4]));
        assert_eq!(s.get(1, 4), Some(&pcm[4..8]));
        assert_eq!(s.get(2, 4), None);
        assert_eq!(s.get(3, 4), Some(&pcm[8..]));
        assert_eq!(s.get(40, 4), None);
        assert!(Sides::default().fits(4));
    }
    #[test]
    fn sources_are_kept_by_place_and_by_name() -> Result<()> {
        let mut p = Plugin::default();
        let empty = serde_json::to_string(&p)?;
        let mut has = Opened {
            side: true,
            sides: Known(vec![bus("Key"), bus("Duck"), bus("Voice")]),
            ..Opened::default()
        };
        p.note(has.clone());
        // What it has is known now, and no word more is saved.
        assert_eq!(p.sides().len(), 3);
        let word = serde_json::to_string(&p)?;
        assert!(!word.contains("Duck") && !word.contains("further"), "{word}");
        assert_ne!(word, empty);
        p.listen_to(0, Some(tap(1)));
        p.listen_to(2, Some(tap(3)));
        p.listen_to(1, Some(tap(2)));
        assert_eq!(p.side_bits(), 0b111);
        let again: Plugin = serde_json::from_str(&serde_json::to_string(&p)?)?;
        assert!(again.valid_sides());
        assert_eq!(again.further, p.further);
        assert_eq!(again.side_name(2), "Voice");
        assert_eq!(again.side_name(0), "Side input 1");
        // Another order: they follow, but for the first one.
        has.sides.0.swap(1, 2);
        p.note(has.clone());
        let all: Vec<_> = p.taps().map(|t| (t.0, t.1.plain().unwrap())).collect();
        assert_eq!(all, [(0, 1), (1, 3), (2, 2)]);
        // Fewer inputs: the sources wait for the time when they are there.
        has.sides.0.truncate(1);
        p.note(has.clone());
        assert_eq!((p.ears().count(), p.taps().count()), (1, 3));
        (has.side, has.sides) = (false, Known::default());
        p.note(has);
        assert_eq!((p.side_bits(), p.taps().count()), (0, 3));
        p.listen_to(1, None);
        p.taps_mut(&mut |t| *t = t.filter(|t| t.plain() != Some(1)));
        assert_eq!(p.taps().map(|t| t.0).collect::<Vec<_>>(), [2]);
        Ok(())
    }
}

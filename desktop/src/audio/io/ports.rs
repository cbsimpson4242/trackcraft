// SPDX-License-Identifier: GPL-3.0-or-later
//! The connectors of a device: single channels, and pairs of them, with names.
//!
//! A project says which channels a track plays to or records from. How the
//! channels of a device are put together and what they are called belongs to the
//! machine, so the program remembers that for each device.
use serde::{Deserialize, Serialize};

/// Most channels that are used of a device, each way.
pub const MOST: usize = 64;
/// Longest name of a port.
pub const NAME: usize = 24;

/// One channel, or two that follow each other. The first channel is zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Jack {
    Pair(u8),
    Mono(u8),
}
impl Default for Jack {
    fn default() -> Self {
        Jack::Pair(0)
    }
}
impl Jack {
    pub fn first(self) -> usize {
        match self {
            Jack::Mono(n) | Jack::Pair(n) => n as usize,
        }
    }
    pub fn last(self) -> usize {
        self.first() + self.width() - 1
    }
    pub fn width(self) -> usize {
        match self {
            Jack::Mono(_) => 1,
            Jack::Pair(_) => 2,
        }
    }
    pub fn valid(self) -> bool {
        self.last() < MOST
    }
    /// Whether a device with so many channels has it.
    pub fn there(self, channels: usize) -> bool {
        self.last() < channels
    }
    /// The same from another channel on.
    pub fn to(self, first: usize) -> Self {
        match self {
            Jack::Mono(_) => Jack::Mono(first as u8),
            Jack::Pair(_) => Jack::Pair(first as u8),
        }
    }
    pub fn covers(self, channel: usize) -> bool {
        (self.first()..=self.last()).contains(&channel)
    }
    /// The numbers that are printed on the device.
    pub fn label(self) -> String {
        match self {
            Jack::Mono(n) => format!("{}", n + 1),
            Jack::Pair(n) => format!("{}-{}", n + 1, n + 2),
        }
    }
    /// As one number, for a setting of a device: single channels from 1, pairs
    /// from 65, and zero for none.
    pub fn code(jack: Option<Self>) -> f32 {
        match jack {
            None => 0.,
            Some(Jack::Mono(n)) => n as f32 + 1.,
            Some(Jack::Pair(n)) => (n as usize + MOST + 1) as f32,
        }
    }
    pub fn of_code(code: f32) -> Option<Self> {
        let n = code.round().max(0.) as usize;
        match n {
            0 => None,
            n if n <= MOST => Some(Jack::Mono(n as u8 - 1)),
            n if n < MOST * 2 => Some(Jack::Pair((n - MOST - 1) as u8)),
            _ => None,
        }
    }
    /// Highest number that `code` gives.
    pub const CODES: f32 = (MOST * 2 - 1) as f32;
}

/// Channels that the user has put together or named.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Port {
    pub jack: Jack,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// The user says that it passes voltages that stand still.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dc: bool,
    /// It is never used, so it is in no list to choose from.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// It comes first in every list to choose from.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub favourite: bool,
}
impl Port {
    pub fn new(jack: Jack) -> Self {
        Self {
            jack,
            name: String::new(),
            dc: false,
            hidden: false,
            favourite: false,
        }
    }
    fn flag(&self, mark: Mark) -> bool {
        match mark {
            Mark::Dc => self.dc,
            Mark::Hidden => self.hidden,
            Mark::Favourite => self.favourite,
        }
    }
    fn flag_mut(&mut self, mark: Mark) -> &mut bool {
        match mark {
            Mark::Dc => &mut self.dc,
            Mark::Hidden => &mut self.hidden,
            Mark::Favourite => &mut self.favourite,
        }
    }
}
/// What the user can say about a port.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    /// It passes voltages that stand still.
    Dc,
    Hidden,
    Favourite,
}
/// One side of a device. Channels that nobody has touched are pairs.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Side(Vec<Port>);
impl Side {
    /// Drop what does not make sense, from a file that somebody has edited.
    pub fn sane(mut self) -> Self {
        let mut taken = [false; MOST];
        self.0.retain_mut(|p| {
            let free = p.jack.valid() && !(p.jack.first()..=p.jack.last()).any(|c| taken[c]);
            if free {
                (p.jack.first()..=p.jack.last()).for_each(|c| taken[c] = true);
            }
            p.name = clean(&p.name);
            free
        });
        self.0.sort_by_key(|p| p.jack.first());
        self
    }
    /// The ports of several devices whose channels lie side by side, each with
    /// so many. No pair goes from one to the next.
    pub fn beside(all: impl Iterator<Item = (Self, usize)>) -> Self {
        let mut ports = vec![];
        let mut first = 0;
        for (side, count) in all {
            let own = side.all(count.min(MOST - first));
            ports.extend(own.into_iter().map(|p| Port {
                jack: p.jack.to(first + p.jack.first()),
                ..p
            }));
            first = (first + count).min(MOST);
        }
        Self(ports)
    }
    /// Every port of a device with so many channels, in order.
    pub fn all(&self, channels: usize) -> Vec<Port> {
        let mut all = vec![];
        let mut at = 0;
        while at < channels.min(MOST) {
            let own = self.0.iter().find(|p| p.jack.first() == at);
            let taken = |c: usize| self.0.iter().any(|p| p.jack.covers(c));
            let port = match own.filter(|p| p.jack.there(channels)) {
                Some(p) => p.clone(),
                // An odd one is left over between others and at the end.
                None => Port::new(
                    match at + 1 < channels && !taken(at + 1) && at.is_multiple_of(2) {
                        true => Jack::Pair(at as u8),
                        false => Jack::Mono(at as u8),
                    },
                ),
            };
            at = port.jack.last() + 1;
            all.push(port);
        }
        all
    }
    /// The ports to choose from: favourites first, and none that is hidden.
    pub fn choice(&self, channels: usize) -> Vec<Port> {
        let mut all = self.all(channels);
        all.retain(|p| !p.hidden);
        all.sort_by_key(|p| !p.favourite);
        all
    }
    /// The same channel by channel, where only one of them is wanted.
    pub fn singles(&self, channels: usize) -> Vec<Jack> {
        let all = self.choice(channels);
        let single = |p: &Port| (p.jack.first()..=p.jack.last()).map(|c| Jack::Mono(c as u8));
        all.iter().flat_map(single).collect()
    }
    /// The name that the user gave a port, if any.
    pub fn named(&self, jack: Jack) -> Option<String> {
        let whole = self.0.iter().find(|p| p.jack == jack && !p.name.is_empty());
        if let Some(p) = whole {
            return Some(p.name.clone());
        }
        // One side of a named pair.
        let Jack::Mono(n) = jack else { return None };
        let pair = |p: &&Port| p.jack.width() == 2 && p.jack.covers(n as usize);
        let p = self.0.iter().find(pair).filter(|p| !p.name.is_empty())?;
        let side = if p.jack.first() == n as usize {
            "L"
        } else {
            "R"
        };
        Some(format!("{} {side}", p.name))
    }
    /// The port that the user calls so.
    pub fn find(&self, name: &str) -> Option<Jack> {
        let name = clean(name);
        if name.is_empty() {
            return None;
        }
        let same = |jack: &Jack| {
            let own = self.named(*jack);
            own.is_some_and(|n| n.to_lowercase() == name.to_lowercase())
        };
        let whole = self.0.iter().map(|p| p.jack).find(same);
        whole.or_else(|| (0..MOST as u8).map(Jack::Mono).find(same))
    }
    /// Its name, or its numbers.
    #[cfg(test)]
    pub fn name(&self, jack: Jack) -> String {
        self.named(jack).unwrap_or_else(|| jack.label())
    }
    fn put(&mut self, port: Port) {
        self.0
            .retain(|p| p.jack.last() < port.jack.first() || p.jack.first() > port.jack.last());
        self.0.push(port);
        self.0.sort_by_key(|p| p.jack.first());
    }
    pub fn rename(&mut self, jack: Jack, name: &str) {
        if jack.valid() {
            let port = self.marked(jack);
            self.put(Port {
                name: clean(name),
                ..port
            });
        }
    }
    /// Whether all of its channels are DC-coupled, as the user says.
    pub fn dc(&self, jack: Jack) -> bool {
        self.has(jack, Mark::Dc)
    }
    /// Whether all of its channels have a mark.
    pub fn has(&self, jack: Jack, mark: Mark) -> bool {
        let marked = |c| self.0.iter().any(|p| p.flag(mark) && p.jack.covers(c));
        (jack.first()..=jack.last()).all(marked)
    }
    /// A port without a name that has the marks of its channels.
    fn marked(&self, jack: Jack) -> Port {
        Port {
            dc: self.has(jack, Mark::Dc),
            hidden: self.has(jack, Mark::Hidden),
            favourite: self.has(jack, Mark::Favourite),
            ..Port::new(jack)
        }
    }
    /// Give a port a mark, or take it away. A favourite is not hidden.
    pub fn mark(&mut self, jack: Jack, mark: Mark, on: bool) {
        if on && jack.valid() && !self.0.iter().any(|p| p.jack == jack) {
            let port = self.marked(jack);
            self.put(port);
        }
        let Some(p) = self.0.iter_mut().find(|p| p.jack == jack) else {
            return;
        };
        *p.flag_mut(mark) = on;
        match mark {
            Mark::Hidden if on => p.favourite = false,
            Mark::Favourite if on => p.hidden = false,
            _ => {}
        }
    }
    /// Make two single ports out of a pair.
    pub fn split(&mut self, jack: Jack) {
        let Jack::Pair(n) = jack else { return };
        let name = self.0.iter().find(|p| p.jack == jack);
        let name = name.map(|p| p.name.clone()).unwrap_or_default();
        let port = self.marked(jack);
        for (c, side) in [(n, "L"), (n + 1, "R")] {
            let name = match name.is_empty() {
                true => String::new(),
                false => clean(&format!("{name} {side}")),
            };
            self.put(Port {
                jack: Jack::Mono(c),
                name,
                ..port.clone()
            });
        }
    }
    /// Put a port and the channel behind it together. False at the last one.
    pub fn join(&mut self, jack: Jack, channels: usize) -> bool {
        let pair = Jack::Pair(jack.first() as u8);
        if jack.width() == 2 || !pair.there(channels) || !pair.valid() {
            return false;
        }
        let (was, port) = (self.0.clone(), self.marked(pair));
        let find = |c: usize| was.iter().find(|p| p.jack == Jack::Mono(c as u8));
        let name = find(jack.first()).map(|p| p.name.clone());
        let name = name.unwrap_or_default();
        let next = find(jack.first() + 1).map(|p| p.name.clone());
        // What `split` has made goes back to what it was.
        let name = match (name.strip_suffix(" L"), next.as_deref()) {
            (Some(stem), Some(r)) if r.strip_suffix(" R") == Some(stem) => stem.into(),
            _ => name,
        };
        // The other half of a pair that began a channel later stays single.
        let cut = was
            .iter()
            .find(|p| p.jack == Jack::Pair(jack.first() as u8 + 1));
        if let Some(p) = cut.cloned() {
            self.split(p.jack);
        }
        self.put(Port { name, ..port });
        true
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}
fn clean(name: &str) -> String {
    let all = name.trim().chars().filter(|c| !c.is_control());
    all.take(NAME).collect::<String>().trim_end().into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channels_group_into_ports_and_keep_their_names() {
        let mut side = Side::default();
        let jacks = |s: &Side, n| s.all(n).iter().map(|p| p.jack).collect::<Vec<_>>();
        use Jack::{Mono, Pair};
        assert_eq!(jacks(&side, 5), [Pair(0), Pair(2), Mono(4)]);
        side.split(Pair(0));
        side.rename(Mono(0), "  Mic 1\n");
        side.rename(Pair(2), "Synth");
        assert_eq!(jacks(&side, 6), [Mono(0), Mono(1), Pair(2), Pair(4)]);
        assert_eq!(side.name(Mono(0)), "Mic 1");
        assert_eq!(side.name(Mono(1)), "2");
        assert_eq!(side.name(Pair(2)), "Synth");
        assert_eq!(side.name(Mono(3)), "Synth R");
        assert_eq!(side.name(Pair(4)), "5-6");
        // And the other way round.
        assert_eq!(side.find("mic 1"), Some(Mono(0)));
        assert_eq!(side.find(" Synth"), Some(Pair(2)));
        assert_eq!(side.find("Synth R"), Some(Mono(3)));
        assert_eq!((side.find("5-6"), side.find(" ")), (None, None));
        // Splitting and joining again gives the same.
        let was = side.clone();
        side.split(Pair(2));
        assert_eq!(side.name(Mono(2)), "Synth L");
        assert!(side.join(Mono(2), 8));
        assert_eq!(side, was);
        // A pair may begin on any channel.
        assert!(side.join(Mono(1), 8));
        assert_eq!(jacks(&side, 6), [Mono(0), Pair(1), Mono(3), Pair(4)]);
        assert!(!side.join(Mono(5), 6) && !side.join(Pair(4), 6));
        let text = serde_json::to_string(&side).unwrap();
        let back: Side = serde_json::from_str(&text).unwrap();
        assert_eq!(back.sane(), side);
        // On a smaller device a pair may be cut in half.
        assert_eq!(jacks(&side, 2), [Mono(0), Mono(1)]);
        assert_eq!(side.all(64).last().map(|p| p.jack), Some(Pair(62)));
    }

    #[test]
    fn a_port_that_passes_voltages_stays_marked() {
        use Jack::{Mono, Pair};
        let mut side = Side::default();
        side.mark(Pair(2), Mark::Dc, true);
        assert!(side.dc(Pair(2)) && side.dc(Mono(3)) && !side.dc(Pair(3)));
        side.rename(Pair(2), "Gear");
        side.split(Pair(2));
        assert!(side.dc(Mono(2)) && side.dc(Mono(3)));
        assert_eq!(side.name(Mono(2)), "Gear L");
        side.mark(Mono(3), Mark::Dc, false);
        assert!(side.join(Mono(2), 8));
        assert!(!side.dc(Pair(2)) && !side.dc(Mono(2)));
        // It is kept, and one without a mark is written as it always was.
        assert!(!serde_json::to_string(&side).unwrap().contains("dc"));
        side.mark(Pair(2), Mark::Dc, true);
        let text = serde_json::to_string(&side).unwrap();
        let back: Side = serde_json::from_str(&text).unwrap();
        assert_eq!(back.sane(), side);
    }

    #[test]
    fn hidden_ports_are_left_out_and_favourites_come_first() {
        use Jack::{Mono, Pair};
        let mut side = Side::default();
        let jacks = |s: &Side, n| s.choice(n).iter().map(|p| p.jack).collect::<Vec<_>>();
        assert_eq!(jacks(&side, 6), [Pair(0), Pair(2), Pair(4)]);
        side.mark(Pair(4), Mark::Favourite, true);
        side.mark(Pair(0), Mark::Hidden, true);
        assert_eq!(jacks(&side, 6), [Pair(4), Pair(2)]);
        assert_eq!(side.singles(6), [Mono(4), Mono(5), Mono(2), Mono(3)]);
        assert_eq!(side.all(6).len(), 3, "they are still there");
        // Both marks go along when channels are put together otherwise.
        side.split(Pair(4));
        side.rename(Mono(5), "Mic");
        assert_eq!(jacks(&side, 6), [Mono(4), Mono(5), Pair(2)]);
        side.mark(Mono(4), Mark::Favourite, false);
        assert_eq!(jacks(&side, 6), [Mono(5), Pair(2), Mono(4)]);
        side.split(Pair(0));
        assert!(side.has(Mono(1), Mark::Hidden));
        side.mark(Mono(1), Mark::Hidden, false);
        assert!(side.join(Mono(0), 6));
        assert!(!side.has(Pair(0), Mark::Hidden));
        // One of them rules out the other.
        side.mark(Pair(2), Mark::Hidden, true);
        side.mark(Pair(2), Mark::Favourite, true);
        assert!(!side.has(Pair(2), Mark::Hidden));
        let text = serde_json::to_string(&side).unwrap();
        let back: Side = serde_json::from_str(&text).unwrap();
        assert_eq!(back.sane(), side);
        // Who has set none of it has a file as before.
        let mut plain = Side::default();
        plain.rename(Pair(0), "Desk");
        let text = serde_json::to_string(&plain).unwrap();
        assert_eq!(text, r#"[{"jack":{"pair":0},"name":"Desk"}]"#);
        // A set of devices has the marks of each of them.
        let set = Side::beside([(side, 6), (plain, 2)].into_iter());
        assert_eq!(jacks(&set, 8), [Pair(2), Mono(5), Pair(0), Mono(4), Pair(6)]);
        assert_eq!(set.name(Pair(6)), "Desk");
    }

    #[test]
    fn a_port_is_one_number() {
        for n in 0..=Jack::CODES as usize {
            let jack = Jack::of_code(n as f32);
            assert_eq!(Jack::code(jack), n as f32, "{jack:?}");
            assert!(jack.is_none_or(Jack::valid));
        }
        assert_eq!(Jack::of_code(Jack::CODES + 1.), None);
    }
}

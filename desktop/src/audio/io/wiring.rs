// SPDX-License-Identifier: GPL-3.0-or-later
//! Which channels of the device each part of the program's sound goes to.
//!
//! The engine hands the device several stereo strands side by side: the master
//! first, then one for each connector that tracks, buses and hardware devices
//! play to, and one for whatever is heard ahead of the mix. `Section` is what the
//! user has set for this device: where the master goes, a second pair of
//! speakers, headphones, their levels, dim and mono. All of it is applied here,
//! behind everything that an export, a stem or a recording of the master hears.
use super::{
    ports::{Jack, MOST},
    volts,
};
use crate::audio::exact::Exact;
use serde::{Deserialize, Serialize};

/// What a strand carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Feed {
    /// The mix. Always the first strand.
    Master,
    /// Heard ahead of the mix: tracks and buses on the cue, notes that are played
    /// by hand and what the browser lets hear. `Section::cue` says where. The
    /// mixing thread fills in the cue in `desk::Strands::gather`, and the output
    /// adds the rest.
    Cue,
    /// What makes the mix and the cue as loud as the project blends them, in the
    /// place where both are heard. See `phones::Phones::blend`.
    Blend,
    /// Tracks and buses that play to a connector.
    Port(Jack),
    /// What hardware devices send there. Never heard anywhere else.
    Send(Jack),
    /// A voltage for gear. It only goes where nothing else plays, as it could
    /// harm ears and loudspeakers.
    Volts(Jack),
}

/// One place where the master is heard.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Monitor {
    pub on: bool,
    pub jack: Jack,
    /// Decibels.
    pub level: f32,
    pub dim: bool,
    pub mono: bool,
}
impl Default for Monitor {
    fn default() -> Self {
        Self {
            on: true,
            jack: Jack::Pair(0),
            level: 0.,
            dim: false,
            mono: false,
        }
    }
}
impl Monitor {
    pub const LOW: f32 = -60.;
    pub const HIGH: f32 = 12.;
    fn off(first: u8) -> Self {
        Self {
            on: false,
            jack: Jack::Pair(first),
            ..Self::default()
        }
    }
    fn gain(&self, dim: f32) -> f32 {
        if !self.on || self.level <= Self::LOW {
            return 0.;
        }
        let db = self.level + if self.dim { dim } else { 0. };
        // Exactly one when nothing is set, so the mix arrives bit for bit.
        match db {
            0. => 1.,
            db => 10f32.xpowf(db / 20.),
        }
    }
    fn sane(&mut self) {
        let level = if self.level.is_finite() {
            self.level
        } else {
            0.
        };
        self.level = level.clamp(Self::LOW, Self::HIGH);
        if !self.jack.valid() {
            self.jack = Jack::default();
        }
    }
}

/// Where sound goes whose own connector this device does not have.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lost {
    #[default]
    Master,
    Silence,
}

/// What the user has set for one device.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Section {
    /// The master's own output.
    pub main: Monitor,
    pub second: Monitor,
    pub phones: Monitor,
    /// How much quieter dim is, in decibels.
    pub dim: f32,
    /// Where the cue and previews are heard. None is where the master is.
    pub cue: Option<Jack>,
    pub lost: Lost,
}
impl Default for Section {
    fn default() -> Self {
        Self {
            main: Monitor::default(),
            second: Monitor::off(2),
            phones: Monitor::off(4),
            dim: -20.,
            cue: None,
            lost: Lost::Master,
        }
    }
}
/// The three places where the master is heard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Main,
    Second,
    Phones,
}
impl Place {
    pub const ALL: [Place; 3] = [Place::Main, Place::Second, Place::Phones];
    pub fn name(self) -> &'static str {
        match self {
            Place::Main => "Main speakers",
            Place::Second => "Second speakers",
            Place::Phones => "Headphones",
        }
    }
}
impl Section {
    pub fn at(&self, place: Place) -> &Monitor {
        match place {
            Place::Main => &self.main,
            Place::Second => &self.second,
            Place::Phones => &self.phones,
        }
    }
    pub fn at_mut(&mut self, place: Place) -> &mut Monitor {
        match place {
            Place::Main => &mut self.main,
            Place::Second => &mut self.second,
            Place::Phones => &mut self.phones,
        }
    }
    /// From a file that somebody may have edited.
    pub fn sane(mut self) -> Self {
        Place::ALL.iter().for_each(|p| self.at_mut(*p).sane());
        if !(-60. ..=0.).contains(&self.dim) {
            self.dim = -20.;
        }
        self.cue = self.cue.filter(|j| j.valid());
        self
    }
    /// The master's connector, or the first that this device has instead.
    pub fn master(&self, channels: usize) -> Jack {
        match self.main.jack {
            jack if jack.there(channels) => jack,
            _ if channels > 1 => Jack::Pair(0),
            _ => Jack::Mono(0),
        }
    }
}

impl Section {
    /// The place that the cue shares with others, and that place's connector, on
    /// a device with so many channels. None if it has a connector to itself.
    fn cued(&self, channels: usize) -> Option<Monitor> {
        let main = Monitor {
            jack: self.master(channels),
            ..self.main
        };
        let Some(jack) = self.cue.filter(|j| j.there(channels)) else {
            return Some(main);
        };
        let all = [main, self.second, self.phones];
        let mut there = all.into_iter().filter(|m| m.jack == jack);
        let first = there.clone().next();
        there.find(|m| m.on).or(first)
    }
    /// Whether the mix or the cue is heard on any channel of a connector: always
    /// where the main speakers are, and on the others while they are on.
    pub fn heard(&self, jack: Jack, channels: usize) -> bool {
        self.listener(jack, channels).is_some()
    }
    /// What is heard there.
    pub fn listener(&self, jack: Jack, channels: usize) -> Option<&'static str> {
        let on = |m: &Monitor| m.on && volts::meet(m.jack, jack);
        if volts::meet(self.master(channels), jack) || volts::meet(self.main.jack, jack) {
            Some(Place::Main.name())
        } else if on(&self.second) {
            Some(Place::Second.name())
        } else if on(&self.phones) {
            Some(Place::Phones.name())
        } else {
            let cue = self.cue.filter(|j| volts::meet(*j, jack));
            cue.map(|_| "The cue")
        }
    }
    /// Whether the cue is heard in the same place as the mix, so that the two
    /// are blended.
    #[cfg(test)]
    pub fn blends(&self, channels: usize) -> bool {
        self.cued(channels).is_some_and(|m| m.on)
    }
}

/// One way from a strand to one or two channels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Way {
    pub strand: usize,
    pub channels: [usize; 2],
    /// Both sides on a single channel, or summed to both.
    pub sum: bool,
    pub gain: f32,
    /// Of the same place in another wiring, to go on from its level.
    pub mark: u8,
}
/// Every way that is heard on a device with so many channels.
pub fn ways(section: &Section, feeds: &[Feed], channels: usize) -> Vec<Way> {
    let mut all = vec![];
    if channels == 0 {
        return all;
    }
    let mut add = |strand: usize, jack: Jack, gain: f32, mono: bool, mark: u8| {
        all.push(Way {
            strand,
            channels: [jack.first(), jack.last()],
            sum: mono || jack.width() == 1,
            gain,
            mark,
        });
    };
    let master = section.master(channels);
    let main = Monitor {
        jack: master,
        ..section.main
    };
    let at_master = |add: &mut dyn FnMut(usize, Jack, f32, bool, u8), strand, mark: u8| {
        // A connector that is missing leaves the others alone.
        for (i, m) in [main, section.second, section.phones].iter().enumerate() {
            if m.jack.there(channels) {
                add(strand, m.jack, m.gain(section.dim), m.mono, mark + i as u8);
            }
        }
    };
    for (i, feed) in feeds.iter().enumerate() {
        match *feed {
            Feed::Master => at_master(&mut add, i, 0),
            Feed::Cue => match section.cue.filter(|j| j.there(channels)) {
                Some(jack) => {
                    // On speakers or headphones it is as loud as they are set,
                    // also while the mix is not heard there.
                    let place = section.cued(channels);
                    let place = place.map(|m| Monitor { on: true, ..m });
                    let gain = place.map_or(1., |m| m.gain(section.dim));
                    add(i, jack, gain, place.is_some_and(|m| m.mono), 10);
                }
                None => add(i, master, main.gain(section.dim), main.mono, 10),
            },
            Feed::Blend => {
                if let Some(m) = section.cued(channels).filter(|m| m.on) {
                    add(i, m.jack, m.gain(section.dim), m.mono, 15);
                }
            }
            Feed::Port(jack) if jack.there(channels) => add(i, jack, 1., false, 20),
            // As if it were in the mix, but only for the ears.
            Feed::Port(_) if section.lost == Lost::Master => at_master(&mut add, i, 20),
            Feed::Port(_) => {}
            Feed::Send(jack) if jack.there(channels) => add(i, jack, 1., false, 30),
            Feed::Send(_) => {}
            Feed::Volts(jack) => {
                let free = !section.heard(jack, channels)
                    && !feeds.iter().any(|f| match f {
                        Feed::Port(other) | Feed::Send(other) => volts::meet(jack, *other),
                        _ => false,
                    });
                if free && jack.there(channels) {
                    add(i, jack, 1., false, 40);
                }
            }
        }
    }
    all
}
/// Most strands of one playback.
pub const STRANDS: usize = MOST + 4;

#[cfg(test)]
mod tests {
    use super::*;
    use Jack::{Mono, Pair};

    #[test]
    fn the_plain_wiring_is_the_first_pair_and_nothing_else() {
        let ways = ways(&Section::default(), &[Feed::Master], 8);
        let main = Way {
            strand: 0,
            channels: [0, 1],
            sum: false,
            gain: 1.,
            mark: 0,
        };
        assert_eq!(ways[0], main);
        assert!(ways[1..].iter().all(|w| w.gain == 0.));
    }

    #[test]
    fn missing_ports_go_to_the_master_or_nowhere() {
        let mut s = Section::default();
        s.main.jack = Pair(6);
        let feeds = [Feed::Master, Feed::Port(Pair(8)), Feed::Send(Mono(9))];
        let heard = |s: &Section, n| -> Vec<(usize, [usize; 2])> {
            let all = ways(s, &feeds, n);
            let all = all.iter().filter(|w| w.gain > 0.);
            all.map(|w| (w.strand, w.channels)).collect()
        };
        assert_eq!(heard(&s, 10), [(0, [6, 7]), (1, [8, 9]), (2, [9, 9])]);
        assert_eq!(heard(&s, 8), [(0, [6, 7]), (1, [6, 7])]);
        assert_eq!(heard(&s, 2), [(0, [0, 1]), (1, [0, 1])]);
        assert_eq!(heard(&s, 1), [(0, [0, 0]), (1, [0, 0])]);
        s.lost = Lost::Silence;
        assert_eq!(heard(&s, 2), [(0, [0, 1])]);
        assert!(ways(&s, &feeds, 0).is_empty());
    }

    #[test]
    fn a_voltage_never_goes_where_somebody_listens() {
        let gone = |s: &Section, other: &[Feed], jack| {
            let feeds = [&[Feed::Master, Feed::Volts(jack)], other].concat();
            ways(s, &feeds, 12).iter().all(|w| w.strand != 1)
        };
        let mut s = Section::default();
        assert!(gone(&s, &[], Mono(0)) && gone(&s, &[], Mono(1)));
        // Second speakers and headphones that are off play nothing.
        assert!(!gone(&s, &[], Mono(3)) && !gone(&s, &[], Mono(4)));
        s.second.on = true;
        s.phones.on = true;
        s.cue = Some(Pair(6));
        for n in 0..12 {
            assert_eq!(gone(&s, &[], Mono(n)), n < 8, "{n}");
        }
        // Silent speakers can be turned up at any time.
        s.main.on = false;
        assert!(gone(&s, &[], Mono(0)));
        assert!(gone(&s, &[Feed::Port(Pair(8))], Mono(9)));
        assert!(gone(&s, &[Feed::Send(Mono(9))], Mono(9)));
        assert!(!gone(&s, &[Feed::Send(Mono(10))], Mono(9)));
        assert!(gone(&s, &[], Mono(12)));
        // The master falls back to the first pair, where its own is missing.
        s.main.jack = Pair(20);
        assert!(gone(&s, &[], Mono(0)));
    }

    #[test]
    fn a_damaged_file_gives_a_usable_section() {
        let text = r#"{"main":{"level":1e9,"jack":{"pair":63}},"dim":7.0}"#;
        let s: Section = serde_json::from_str::<Section>(text).unwrap().sane();
        assert_eq!((s.main.level, s.main.jack), (Monitor::HIGH, Pair(0)));
        assert_eq!(s.dim, -20.);
    }
}

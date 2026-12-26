// SPDX-License-Identifier: GPL-3.0-or-later
//! One channel for each note, both ways: the zones of MPE, and the simpler
//! habit of older controllers and synths to give every note the next channel.
//!
//! `Resolver` turns what arrives into notes with an expression of their own.
//! `Spreader` gives notes channels and writes the bytes.
use super::{expression::Lane, LiveMidi};
use serde::{Deserialize, Serialize};

/// Channels of one zone besides its master, and semitones of a full bend.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Zone {
    pub members: u8,
    pub bend: u8,
    pub master: u8,
}
impl Default for Zone {
    fn default() -> Self {
        Self {
            members: 15,
            bend: 48,
            master: 2,
        }
    }
}
/// How a port uses its channels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Zones {
    /// Channel 1 is the master, and the members follow it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lower: Option<Zone>,
    /// Channel 16 is the master, and the members come before it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upper: Option<Zone>,
    /// Without zones, every channel carries one note at a time, and a full
    /// bend is so many semitones. Zero for an ordinary port.
    #[serde(skip_serializing_if = "none")]
    pub each: u8,
}
fn none(x: &u8) -> bool {
    *x == 0
}
/// What one channel is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    Plain,
    /// Master or member of the lower zone, or of the upper one.
    Master(bool),
    Member(bool),
    Each,
}
impl Zones {
    pub fn mpe() -> Self {
        Self {
            lower: Some(Zone::default()),
            ..Self::default()
        }
    }
    pub fn plain(&self) -> bool {
        *self == Self::default()
    }
    pub fn valid(&self) -> bool {
        let zone = |z: &Option<Zone>| z.is_none_or(|z| (1..=15).contains(&z.members));
        let each = |z: &Option<Zone>| z.map_or(0, |z| z.members as u32 + 1);
        zone(&self.lower)
            && zone(&self.upper)
            && (self.lower.is_none() || self.upper.is_none() || self.members() <= 14)
            && each(&self.lower) + each(&self.upper) <= 16
            && [self.lower, self.upper]
                .iter()
                .flatten()
                .all(|z| (1..=96).contains(&z.bend) && z.master <= 96)
            && self.each <= 96
    }
    fn members(&self) -> u8 {
        let all = [self.lower, self.upper];
        all.iter().flatten().map(|z| z.members).sum()
    }
    /// Give a zone so many members, zero to remove it. The other one makes
    /// room, as the MPE specification has it.
    pub fn resize(&mut self, upper: bool, members: u8) {
        let members = members.min(15);
        let (zone, other) = match upper {
            true => (&mut self.upper, &mut self.lower),
            false => (&mut self.lower, &mut self.upper),
        };
        *zone = (members > 0).then(|| Zone {
            members,
            ..zone.unwrap_or_default()
        });
        if members > 0 {
            let room = 14u8.saturating_sub(members);
            *other = other
                .map(|z| Zone {
                    members: z.members.min(room),
                    ..z
                })
                .filter(|z| z.members > 0);
        }
    }
    pub fn channel(&self, channel: u8) -> Use {
        let channel = channel & 15;
        if let Some(z) = self.lower {
            if channel == 0 {
                return Use::Master(false);
            }
            if channel <= z.members {
                return Use::Member(false);
            }
        }
        if let Some(z) = self.upper {
            if channel == 15 {
                return Use::Master(true);
            }
            if channel >= 15 - z.members {
                return Use::Member(true);
            }
        }
        if self.lower.is_none() && self.upper.is_none() && self.each > 0 {
            return Use::Each;
        }
        Use::Plain
    }
    fn zone(&self, upper: bool) -> Zone {
        let zone = if upper { self.upper } else { self.lower };
        zone.unwrap_or_default()
    }
    /// Channels that can carry notes with an expression of their own.
    fn carriers(&self, upper: bool) -> std::ops::RangeInclusive<u8> {
        match (upper, self.lower, self.upper) {
            (false, Some(z), _) => 1..=z.members,
            (true, _, Some(z)) => 15 - z.members..=14,
            _ => 0..=15,
        }
    }
    pub fn describe(&self) -> String {
        let zone = |name: &str, z: Option<Zone>| z.map(|z| format!("{name} {}", z.members));
        let zones = [zone("Lower", self.lower), zone("Upper", self.upper)];
        let zones: Vec<_> = zones.into_iter().flatten().collect();
        match (zones.is_empty(), self.each) {
            (false, _) => zones.join(" + "),
            (true, 0) => "Off".into(),
            (true, n) => format!("Channel per note ±{n}"),
        }
    }
}

/// Cents, pressure and timbre, in the units of their lanes.
type State = [i16; 3];
const LANES: [Lane; 3] = [Lane::Pitch, Lane::Pressure, Lane::Timbre];
fn cents(bend: i16, range: u8) -> i32 {
    // Full scale is one step less upwards.
    let full = if bend > 0 { 8191 } else { 8192 };
    bend as i32 * range as i32 * 100 / full
}
fn share(value: u8) -> i16 {
    (value.min(127) as i32 * 1000 / 127) as i16
}
fn side(value: u8) -> i16 {
    ((value.min(127) as f32 - 64.) / 63. * 1000.).max(-1000.) as i16
}

/// Reads a port that has zones. Notes keep their member channel, which tells
/// apart notes on one key, and what a channel does becomes `LiveMidi::Express`
/// for its notes. Everything on the master reaches the whole zone.
#[derive(Clone, Debug)]
pub struct Resolver {
    pub zones: Zones,
    channels: [State; 16],
    masters: [State; 2],
    /// The parameter each channel has selected, for the messages that set up
    /// zones and bend ranges.
    parameter: [(u8, u8); 16],
    held: Vec<(u8, u8)>,
    /// Zones were changed by the device.
    pub announced: bool,
}
impl Resolver {
    pub fn new(zones: Zones) -> Self {
        Self {
            zones,
            channels: [[0; 3]; 16],
            masters: [[0; 3]; 2],
            parameter: [(127, 127); 16],
            held: Vec::with_capacity(128),
            announced: false,
        }
    }
    fn value(&self, channel: u8, k: usize) -> i16 {
        let own = self.channels[channel as usize & 15][k] as i32;
        let master = match self.zones.channel(channel) {
            Use::Member(upper) => self.masters[upper as usize][k] as i32,
            _ => 0,
        };
        let (low, high) = LANES[k].range();
        (own + master).clamp(low as i32, high as i32) as i16
    }
    /// Tell the notes that `channel` moves about one lane.
    fn tell(&self, channel: u8, k: usize, sink: &mut impl FnMut(LiveMidi)) {
        let zone = match self.zones.channel(channel) {
            Use::Master(upper) => Some(upper),
            _ => None,
        };
        for &(ch, key) in &self.held {
            let mine = match zone {
                Some(upper) => matches!(self.zones.channel(ch), Use::Member(u) if u == upper),
                None => ch == channel,
            };
            if mine {
                sink(LiveMidi::Express {
                    channel: ch,
                    key,
                    lane: LANES[k],
                    value: self.value(ch, k),
                });
            }
        }
    }
    fn lane(&mut self, channel: u8, k: usize, value: i16, sink: &mut impl FnMut(LiveMidi)) {
        match self.zones.channel(channel) {
            Use::Master(upper) => self.masters[upper as usize][k] = value,
            _ => self.channels[channel as usize & 15][k] = value,
        }
        self.tell(channel, k, sink);
    }
    pub fn feed(&mut self, message: LiveMidi, mut sink: impl FnMut(LiveMidi)) {
        use LiveMidi::*;
        let channel = match message {
            Bend { channel, .. }
            | Pressure { channel, .. }
            | On { channel, .. }
            | Off { channel, .. }
            | Lift { channel, .. }
            | Control { channel, .. }
            | Express { channel, .. } => channel & 15,
        };
        if let Control { control, value, .. } = message {
            if self.parameters(channel, control, value) {
                return sink(message);
            }
        }
        let zone = match self.zones.channel(channel) {
            Use::Plain => return sink(message),
            other => other,
        };
        let range = match zone {
            Use::Master(upper) => self.zones.zone(upper).master,
            Use::Member(upper) => self.zones.zone(upper).bend,
            _ => self.zones.each,
        };
        let master = matches!(zone, Use::Master(_));
        match message {
            On {
                key, velocity: 1.., ..
            } if !master => {
                self.held.retain(|h| *h != (channel, key));
                self.held.push((channel, key));
                sink(message);
                for (k, lane) in LANES.into_iter().enumerate() {
                    let value = self.value(channel, k);
                    if value != lane.rest() {
                        sink(Express {
                            channel,
                            key,
                            lane,
                            value,
                        });
                    }
                }
            }
            On {
                key, velocity: 0, ..
            }
            | Off { key, .. } => {
                self.held.retain(|h| *h != (channel, key));
                sink(message);
            }
            Lift { .. } => sink(message),
            Bend { value, .. } => {
                let cents = cents(value, range).clamp(-9600, 9600) as i16;
                self.lane(channel, 0, cents, &mut sink)
            }
            Pressure {
                key: None, value, ..
            } => self.lane(channel, 1, share(value), &mut sink),
            Pressure {
                key: Some(key),
                value,
                ..
            } => sink(Express {
                channel,
                key,
                lane: Lane::Pressure,
                value: share(value),
            }),
            Control {
                control: 74, value, ..
            } => self.lane(channel, 2, side(value), &mut sink),
            Control {
                control: control @ (64 | 120 | 123),
                value,
                ..
            } if master => {
                // Pedals and panics are for every note of the zone.
                let Use::Master(upper) = zone else { return };
                sink(message);
                for channel in self.zones.carriers(upper) {
                    sink(Control {
                        channel,
                        control,
                        value,
                    });
                }
                if control != 64 {
                    let zones = self.zones;
                    self.held
                        .retain(|h| zones.channel(h.0) != Use::Member(upper));
                }
            }
            other => sink(other),
        }
    }
    /// Registered parameters: number 0 is the bend range, 6 sets up a zone.
    fn parameters(&mut self, channel: u8, control: u8, value: u8) -> bool {
        let at = &mut self.parameter[channel as usize];
        match control {
            101 => at.0 = value,
            100 => at.1 = value,
            // Another kind of parameter is selected now.
            98 | 99 => *at = (127, 127),
            6 => match (*at, self.zones.channel(channel)) {
                ((0, 6), _) if channel == 0 || channel == 15 => {
                    let upper = channel == 15;
                    let old = if upper {
                        &mut self.zones.upper
                    } else {
                        &mut self.zones.lower
                    };
                    *old = None;
                    self.zones.resize(upper, value);
                    self.announced = true;
                    self.channels = [[0; 3]; 16];
                    self.masters[upper as usize] = [0; 3];
                }
                ((0, 0), Use::Member(upper)) | ((0, 0), Use::Master(upper)) => {
                    let master = matches!(self.zones.channel(channel), Use::Master(_));
                    let zone = if upper {
                        &mut self.zones.upper
                    } else {
                        &mut self.zones.lower
                    };
                    if let Some(z) = zone {
                        let range = value.clamp(1, 96);
                        *(if master { &mut z.master } else { &mut z.bend }) = range;
                        self.announced = true;
                    }
                }
                _ => {}
            },
            38 | 96 | 97 => {}
            _ => return false,
        }
        true
    }
    /// The port went away, and whatever it held is let go.
    pub fn release(&mut self, mut sink: impl FnMut(LiveMidi)) {
        for (channel, key) in self.held.drain(..) {
            sink(LiveMidi::Off { channel, key });
        }
    }
}

// ---------------------------------------------------------------- sending

/// Where the notes of one part go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channels {
    /// All on one, counted from zero. Its bend and brightness follow the
    /// latest note, a full bend being so many semitones, and pressure goes to
    /// each key.
    One { channel: u8, bend: u8 },
    /// One for each note, in a zone.
    Spread { upper: bool, zone: Zone },
}
#[derive(Clone, Copy, Debug)]
struct Out {
    key: u8,
    channel: u8,
    serial: u64,
}
/// Gives notes their channels, and leaves out what a channel has already.
#[derive(Clone, Debug)]
pub struct Spreader {
    pub channels: Channels,
    notes: Vec<Out>,
    /// When each channel lost its last note.
    freed: [u64; 16],
    serial: u64,
    bend: [Option<i16>; 16],
    timbre: [Option<u8>; 16],
    pressure: [Option<u8>; 16],
}
impl Spreader {
    pub fn new(channels: Channels) -> Self {
        Self {
            channels,
            notes: Vec::with_capacity(128),
            freed: [0; 16],
            serial: 0,
            bend: [None; 16],
            timbre: [None; 16],
            pressure: [None; 16],
        }
    }
    fn carriers(&self) -> std::ops::RangeInclusive<u8> {
        match self.channels {
            Channels::One { channel, .. } => channel & 15..=channel & 15,
            Channels::Spread { upper, zone } => {
                let members = zone.members.clamp(1, 15);
                if upper {
                    15 - members..=14
                } else {
                    1..=members
                }
            }
        }
    }
    /// Zone and bend range, as a receiver has to be told once.
    pub fn setup(&self, out: &mut Vec<u8>) {
        let rpn = |out: &mut Vec<u8>, ch: u8, n: u8, value: u8| {
            let s = 0xb0 | ch;
            out.extend([s, 101, 0, s, 100, n, s, 6, value, s, 38, 0]);
            out.extend([s, 101, 127, s, 100, 127]);
        };
        match self.channels {
            Channels::One { channel, bend } => rpn(out, channel & 15, 0, bend),
            Channels::Spread { upper, zone } => {
                let master = if upper { 15 } else { 0 };
                rpn(out, master, 6, zone.members);
                rpn(out, master, 0, zone.master);
                for ch in self.carriers() {
                    rpn(out, ch, 0, zone.bend);
                }
            }
        }
    }
    fn range(&self) -> u8 {
        match self.channels {
            Channels::One { bend, .. } => bend,
            Channels::Spread { zone, .. } => zone.bend,
        }
    }
    fn one(&self) -> bool {
        matches!(self.channels, Channels::One { .. })
    }
    fn write(&mut self, n: Out, lane: Lane, value: i16, out: &mut Vec<u8>) {
        let ch = n.channel as usize;
        match lane {
            Lane::Pitch => {
                let full = self.range().max(1) as f32 * 100.;
                let x = (value as f32 / full * 8192.).round().clamp(-8192., 8191.) as i16;
                if self.bend[ch].replace(x) != Some(x) {
                    let raw = (x + 8192) as u16;
                    out.extend([0xe0 | n.channel, (raw & 127) as u8, (raw >> 7) as u8]);
                }
            }
            Lane::Pressure => {
                let x = (value as i32 * 127 / 1000).clamp(0, 127) as u8;
                if self.one() {
                    out.extend([0xa0 | n.channel, n.key, x]);
                } else if self.pressure[ch].replace(x) != Some(x) {
                    out.extend([0xd0 | n.channel, x]);
                }
            }
            Lane::Timbre => {
                let x = (64. + value as f32 / 1000. * 63.).round().clamp(0., 127.) as u8;
                if self.timbre[ch].replace(x) != Some(x) {
                    out.extend([0xb0 | n.channel, 74, x]);
                }
            }
            // No common message has a level or a place for one note.
            Lane::Gain | Lane::Pan => {}
        }
    }
    /// Strike a key. `start` gives the lanes that are not at rest, which
    /// arrive before the attack, as receivers expect.
    pub fn on(&mut self, key: u8, velocity: u8, start: &[(Lane, i16)], out: &mut Vec<u8>) {
        self.off(key, out);
        self.serial += 1;
        let load = |ch: u8| self.notes.iter().filter(|n| n.channel == ch).count();
        // An empty channel rests as long as it can, so releases ring out.
        let channel = self
            .carriers()
            .min_by_key(|&ch| (load(ch), self.freed[ch as usize], ch))
            .unwrap_or(0);
        let n = Out {
            key,
            channel,
            serial: self.serial,
        };
        for lane in LANES {
            let value = start.iter().find(|s| s.0 == lane).map(|s| s.1);
            let value = value.unwrap_or(lane.rest());
            let ch = channel as usize;
            let quiet = match lane {
                // Fresh channels are at rest already.
                Lane::Pitch => self.bend[ch].is_none(),
                Lane::Pressure => self.one() || self.pressure[ch].is_none(),
                _ => self.timbre[ch].is_none(),
            };
            if value != lane.rest() || !quiet {
                self.write(n, lane, value, out);
            }
        }
        out.extend([0x90 | channel, key & 127, velocity.clamp(1, 127)]);
        self.notes.push(n);
    }
    pub fn off(&mut self, key: u8, out: &mut Vec<u8>) {
        self.lift(key, 0, out);
    }
    /// The same at a speed.
    pub fn lift(&mut self, key: u8, velocity: u8, out: &mut Vec<u8>) {
        while let Some(i) = self.notes.iter().position(|n| n.key == key) {
            let n = self.notes.remove(i);
            self.serial += 1;
            self.freed[n.channel as usize] = self.serial;
            out.extend([0x80 | n.channel, key & 127, velocity & 127]);
        }
    }
    pub fn express(&mut self, key: u8, lane: Lane, value: i16, out: &mut Vec<u8>) {
        let Some(&n) = self.notes.iter().find(|n| n.key == key) else {
            return;
        };
        // On a shared channel the latest note leads.
        let latest = self.notes.iter().map(|n| n.serial).max();
        if lane != Lane::Pressure && self.one() && latest != Some(n.serial) {
            return;
        }
        self.write(n, lane, value, out);
    }
    /// Release every key that is down.
    pub fn quiet(&mut self, out: &mut Vec<u8>) {
        while let Some(n) = self.notes.last().copied() {
            self.off(n.key, out);
        }
    }
    /// The same, and whatever else the receiver may still hold.
    pub fn panic(&mut self, out: &mut Vec<u8>) {
        self.quiet(out);
        for ch in self.carriers() {
            out.extend([0xb0 | ch, 64, 0, 0xb0 | ch, 123, 0]);
        }
    }
    pub fn holding(&self) -> usize {
        self.notes.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use LiveMidi::*;

    fn feed(r: &mut Resolver, m: LiveMidi) -> Vec<LiveMidi> {
        let mut out = vec![];
        r.feed(m, |m| out.push(m));
        out
    }
    fn on(channel: u8, key: u8) -> LiveMidi {
        On {
            channel,
            key,
            velocity: 100,
        }
    }
    fn cc(channel: u8, control: u8, value: u8) -> LiveMidi {
        Control {
            channel,
            control,
            value,
        }
    }
    fn say(channel: u8, key: u8, lane: Lane, value: i16) -> LiveMidi {
        Express {
            channel,
            key,
            lane,
            value,
        }
    }

    #[test]
    fn channels_belong_to_their_zones() {
        let mut z = Zones::mpe();
        assert_eq!(z.channel(0), Use::Master(false));
        assert_eq!(z.channel(15), Use::Member(false));
        z.resize(true, 4);
        // The lower zone makes room for the new one.
        assert_eq!(z.lower.unwrap().members, 10);
        assert!(z.valid());
        assert_eq!(z.channel(10), Use::Member(false));
        assert_eq!(z.channel(11), Use::Member(true));
        assert_eq!(z.channel(15), Use::Master(true));
        z.resize(false, 15);
        assert_eq!(z.upper, None);
        z.resize(false, 0);
        assert!(z.plain() && z.channel(3) == Use::Plain);
        let each = Zones { each: 24, ..z };
        assert_eq!(each.channel(0), Use::Each);
        let bad = Zones {
            lower: Some(Zone::default()),
            upper: Some(Zone::default()),
            each: 0,
        };
        assert!(!bad.valid());
    }

    #[test]
    fn members_bend_their_own_note_and_the_master_all_of_them() {
        let mut r = Resolver::new(Zones::mpe());
        // Set before the attack, as MPE has it.
        assert!(feed(
            &mut r,
            Bend {
                channel: 1,
                value: 4096
            }
        )
        .is_empty());
        let got = feed(&mut r, on(1, 60));
        assert_eq!(got, [on(1, 60), say(1, 60, Lane::Pitch, 2400)]);
        assert_eq!(feed(&mut r, on(2, 60)), [on(2, 60)]);
        let got = feed(
            &mut r,
            Pressure {
                channel: 2,
                key: None,
                value: 127,
            },
        );
        assert_eq!(got, [say(2, 60, Lane::Pressure, 1000)]);
        assert_eq!(
            feed(&mut r, cc(2, 74, 1)),
            [say(2, 60, Lane::Timbre, -1000)]
        );
        // Two semitones on the master, on top of what the first note has.
        let got = feed(
            &mut r,
            Bend {
                channel: 0,
                value: -8192,
            },
        );
        let want = [say(1, 60, Lane::Pitch, 2200), say(2, 60, Lane::Pitch, -200)];
        assert_eq!(got, want);
        // The pedal goes to every member channel.
        assert_eq!(feed(&mut r, cc(0, 64, 127)).len(), 16);
        feed(
            &mut r,
            Off {
                channel: 1,
                key: 60,
            },
        );
        assert_eq!(
            feed(
                &mut r,
                Bend {
                    channel: 1,
                    value: 0
                }
            ),
            []
        );
        let mut left = vec![];
        r.release(|m| left.push(m));
        assert_eq!(
            left,
            [Off {
                channel: 2,
                key: 60
            }]
        );
    }

    #[test]
    fn a_device_can_announce_its_zones_and_ranges() {
        let mut r = Resolver::new(Zones::default());
        for (ch, c, v) in [(15, 101, 0), (15, 100, 6), (15, 6, 5)] {
            feed(&mut r, cc(ch, c, v));
        }
        assert!(r.announced);
        assert_eq!(r.zones.upper.map(|z| (z.members, z.bend)), Some((5, 48)));
        assert_eq!(r.zones.lower, None);
        // The bend range on any member is that of the zone.
        for (ch, c, v) in [(12, 101, 0), (12, 100, 0), (12, 6, 24)] {
            feed(&mut r, cc(ch, c, v));
        }
        assert_eq!(r.zones.upper.unwrap().bend, 24);
        // Data for anything else changes nothing.
        for (ch, c, v) in [(12, 99, 1), (12, 98, 8), (12, 6, 90)] {
            feed(&mut r, cc(ch, c, v));
        }
        assert_eq!(r.zones.upper.unwrap().bend, 24);
        // Channels outside every zone are ordinary ones.
        let bend = Bend {
            channel: 3,
            value: 77,
        };
        assert_eq!(feed(&mut r, bend), [bend]);
    }

    #[test]
    fn notes_get_the_channel_that_has_rested_longest() {
        let zone = Zone {
            members: 3,
            ..Zone::default()
        };
        let mut s = Spreader::new(Channels::Spread { upper: false, zone });
        let mut out = vec![];
        s.on(60, 90, &[], &mut out);
        s.on(64, 91, &[(Lane::Pitch, 2400)], &mut out);
        assert_eq!(out, [0x91, 60, 90, 0xe2, 0, 96, 0x92, 64, 91]);
        out.clear();
        s.express(60, Lane::Pressure, 1000, &mut out);
        s.express(60, Lane::Pressure, 999, &mut out);
        s.express(64, Lane::Timbre, 1000, &mut out);
        assert_eq!(out, [0xd1, 127, 0xd1, 126, 0xb2, 74, 127]);
        out.clear();
        s.off(60, &mut out);
        s.on(67, 80, &[], &mut out);
        // Channel 4 was never used. Channel 2 comes back later, at rest.
        assert_eq!(out, [0x81, 60, 0, 0x93, 67, 80]);
        out.clear();
        s.on(69, 80, &[], &mut out);
        assert_eq!(out, [0xd1, 0, 0x91, 69, 80]);
        out.clear();
        // All in use: one is shared rather than cut.
        s.on(72, 80, &[], &mut out);
        assert_eq!(out[out.len() - 2..], [72, 80]);
        assert_eq!(s.holding(), 4);
        out.clear();
        s.quiet(&mut out);
        assert_eq!((s.holding(), out.len()), (0, 12));
    }

    #[test]
    fn one_channel_follows_its_latest_note() {
        let mut s = Spreader::new(Channels::One {
            channel: 9,
            bend: 2,
        });
        let mut out = vec![];
        s.setup(&mut out);
        assert_eq!(out[..9], [0xb9, 101, 0, 0xb9, 100, 0, 0xb9, 6, 2]);
        out.clear();
        s.on(60, 1, &[], &mut out);
        s.on(62, 2, &[], &mut out);
        s.express(60, Lane::Pitch, 100, &mut out);
        s.express(62, Lane::Pitch, 100, &mut out);
        s.express(60, Lane::Pressure, 500, &mut out);
        let want = [0x99, 60, 1, 0x99, 62, 2, 0xe9, 0, 96, 0xa9, 60, 63];
        assert_eq!(out, want);
        out.clear();
        s.panic(&mut out);
        assert_eq!(out[out.len() - 6..], [0xb9, 64, 0, 0xb9, 123, 0]);
    }

    #[test]
    fn what_is_spread_reads_back_as_it_was() {
        let zone = Zone::default();
        let mut s = Spreader::new(Channels::Spread { upper: true, zone });
        let mut out = vec![];
        s.setup(&mut out);
        s.on(
            60,
            100,
            &[(Lane::Pitch, -1234), (Lane::Timbre, 500)],
            &mut out,
        );
        s.on(61, 100, &[(Lane::Pressure, 250)], &mut out);
        let mut r = Resolver::new(Zones::default());
        let mut parser = super::super::midi::Parser::default();
        let mut got = vec![];
        for b in out {
            if let Some(m) = parser.feed(b) {
                r.feed(m, |m| got.push(m));
            }
        }
        assert_eq!(r.zones.upper, Some(zone));
        got.retain(|m| !matches!(m, Control { .. }));
        let lanes: Vec<_> = got
            .iter()
            .filter_map(|m| match m {
                Express {
                    key, lane, value, ..
                } => Some((*key, *lane, *value)),
                _ => None,
            })
            .collect();
        assert_eq!(lanes.len(), 3);
        for ((key, lane, value), want) in lanes.iter().zip([
            (60, Lane::Pitch, -1234),
            (60, Lane::Timbre, 500),
            (61, Lane::Pressure, 250),
        ]) {
            assert_eq!((*key, *lane), (want.0, want.1));
            assert!((value - want.2).abs() < 9, "{value} for {want:?}");
        }
    }
}

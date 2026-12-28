// SPDX-License-Identifier: GPL-3.0-or-later
//! What the members of a shared session say to each other. This comment is the
//! specification of version 1.
//!
//! # Packets
//!
//! Every packet is one UDP datagram. Numbers are big-endian, `i64` is two's
//! complement. A packet is a header of 36 bytes, a body whose length depends
//! on the kind alone, and a check of 4 bytes:
//!
//! | byte | size | header |
//! |-----:|-----:|--------|
//! |    0 |    4 | the letters `TCsc` |
//! |    4 |    1 | version, 1 |
//! |    5 |    1 | kind: 1 hello, 2 bye, 3 ask, 4 answer |
//! |    6 |    2 | length of the whole packet, with header and check |
//! |    8 |    8 | member: a random number that is new each time one joins |
//! |   16 |    8 | session: a random number, 0 for a member that has none yet |
//! |   24 |    8 | sequence: counts the packets of a member, from 1 |
//! |   32 |    2 | port on which the member hears packets sent to it alone |
//! |   34 |    2 | flags of the member: 1 it starts and stops together with |
//! |      |      | others, 2 its song has a tempo map, 4 it plays |
//!
//! The check is the CRC-32 with the polynomial `EDB88320` (reflected, all ones
//! at the start and inverted at the end) of everything before it.
//!
//! | byte | size | hello, 132 bytes in all |
//! |-----:|-----:|-------|
//! |   36 |   16 | version of the timeline: a counter and the member who set it |
//! |   52 |    4 | tempo in millionths of a beat per minute |
//! |   56 |    4 | length of a bar in millionths of a beat |
//! |   60 |    8 | `i64` a moment of the common clock in microseconds |
//! |   68 |    8 | `i64` the beat at that moment, in millionths |
//! |   76 |    8 | `i64` a beat on which a bar begins, in millionths |
//! |   84 |   16 | version of the transport, like that of the timeline |
//! |  100 |    8 | `i64` the beat on which it starts or has stopped |
//! |  108 |    4 | 1 if it plays, 0 if it does not |
//! |  112 |   16 | version of the lead |
//! |  128 |    8 | the member whose tempo map the session follows, or 0 |
//!
//! A bye has no body. It is said on leaving, 40 bytes.
//!
//! | byte | size | ask and answer, 64 bytes both |
//! |-----:|-----:|-------|
//! |   36 |    8 | a random number, which the answer repeats |
//! |   44 |    8 | answer: `i64` common clock when the question came in |
//! |   52 |    8 | answer: `i64` common clock when the answer went out |
//!
//! In a question both clocks are 0. It is as long as its answer, so nobody can
//! make a member send more than was sent to it.
//!
//! # Where they go
//!
//! Members hear on the first free of a small range of ports, so that several
//! of them can run on one computer. Hellos and byes go to every port of that
//! range: within one computer to 127.0.0.1, on a network to a multicast group
//! of the local scope with a time to live of 1, which no router passes on.
//! Questions and answers go to one member. A packet that does not come from a
//! network this computer is directly part of is not read.
//!
//! # Clocks
//!
//! No wall clock is ever sent or trusted. The common clock counts
//! microseconds since the session began. Each member keeps the distance from
//! its own steady clock to it, asks the others for theirs in turn, and takes
//! the middle of the clocks of a round trip. See `member.rs` for what it does
//! with the answers.
//!
//! # Versions
//!
//! The timeline, the transport and the lead each belong to nobody and can be
//! set by anyone. Whoever sets one adds 1 to its counter and signs with its
//! member number. The higher counter wins and, with equal ones, the higher
//! member number, so all end up with the same whatever order packets come in.
//!
//! # What is not read
//!
//! Anything with another first word, version, kind or length, a wrong check,
//! a number outside its range, or a sequence that was seen before or is too
//! old, is counted and otherwise ignored. What a hello says only counts once
//! its member has answered a question of our own, so a recording of an earlier
//! packet is never believed. Nothing in a packet is text, a path or a name.
use crate::session::tempo::Bpm;

pub(crate) const MAGIC: [u8; 4] = *b"TCsc";
pub(crate) const VERSION: u8 = 1;
const HEADER: usize = 36;
const CHECK: usize = 4;
const HELLO: usize = HEADER + 100 + CHECK;
const BYE: usize = HEADER + CHECK;
const ASK: usize = HEADER + 24 + CHECK;
/// No packet is longer than this. A buffer of one more shows those that are.
pub(crate) const LONGEST: usize = HELLO;

/// Clocks and beats beyond this are nobody's: more than a hundred years.
const FAR: i64 = 1 << 52;
/// So are counters. One a millisecond takes thousands of years to get here.
pub(crate) const COUNTED: u64 = 1 << 48;
/// The longest bar, in millionths of a beat.
pub(crate) const LONGEST_BAR: u32 = 256 * BEAT as u32;
/// Millionths of a beat.
pub(crate) const BEAT: i64 = 1_000_000;

/// Whose word counts: the higher counter, then the higher member.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Stamp {
    pub count: u64,
    pub by: u64,
}
/// Tempo and beat of the session on its common clock.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Timeline {
    pub stamp: Stamp,
    pub bpm: Bpm,
    /// Length of a bar, and a beat on which one begins, in millionths.
    pub bar: u32,
    pub line: i64,
    /// A moment in microseconds, and the beat there in millionths.
    pub at: i64,
    pub beat: i64,
}
impl Default for Timeline {
    fn default() -> Self {
        Self {
            stamp: Stamp::default(),
            bpm: Bpm::default(),
            bar: 4 * BEAT as u32,
            line: 0,
            at: 0,
            beat: 0,
        }
    }
}
impl Timeline {
    /// The beat at some moment of the common clock.
    pub fn beat(&self, at: f64) -> f64 {
        let minutes = (at - self.at as f64) / 60e6;
        self.beat as f64 / BEAT as f64 + minutes * self.bpm.f64()
    }
    /// The moment of a beat, in microseconds of the common clock.
    pub fn when(&self, beat: f64) -> f64 {
        let beats = beat - self.beat as f64 / BEAT as f64;
        self.at as f64 + beats * 60e6 / self.bpm.f64()
    }
    pub fn bar(&self) -> f64 {
        self.bar as f64 / BEAT as f64
    }
    /// Beats since the last bar line.
    #[cfg(test)]
    pub fn phase(&self, beat: f64) -> f64 {
        (beat - self.line as f64 / BEAT as f64).rem_euclid(self.bar())
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Transport {
    pub stamp: Stamp,
    pub playing: bool,
    pub beat: i64,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Lead {
    pub stamp: Stamp,
    /// 0 for nobody.
    pub member: u64,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Flags {
    pub together: bool,
    pub mapped: bool,
    pub playing: bool,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Body {
    Hello(Timeline, Transport, Lead),
    Bye,
    Ask { nonce: u64 },
    Answer { nonce: u64, came: i64, went: i64 },
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Packet {
    pub member: u64,
    pub session: u64,
    pub sequence: u64,
    pub port: u16,
    pub flags: Flags,
    pub body: Body,
}
/// Why a packet was not read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Bad {
    /// Not one of ours, or damaged.
    Garbage,
    Long,
    Version,
}

fn crc(bytes: &[u8]) -> u32 {
    let mut c = !0u32;
    for b in bytes {
        c ^= *b as u32;
        for _ in 0..8 {
            c = c >> 1 ^ (0xedb8_8320 & (c & 1).wrapping_neg());
        }
    }
    !c
}

/// Takes numbers off the front. The length has been looked at before.
struct Take<'a>(&'a [u8]);
impl Take<'_> {
    fn bytes<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (head, rest) = self.0.split_first_chunk::<N>()?;
        self.0 = rest;
        Some(*head)
    }
    fn u16(&mut self) -> Option<u16> {
        self.bytes().map(u16::from_be_bytes)
    }
    fn u32(&mut self) -> Option<u32> {
        self.bytes().map(u32::from_be_bytes)
    }
    fn u64(&mut self) -> Option<u64> {
        self.bytes().map(u64::from_be_bytes)
    }
    /// A clock or a beat, within reason.
    fn far(&mut self) -> Option<i64> {
        let x = self.bytes().map(i64::from_be_bytes)?;
        (-FAR..=FAR).contains(&x).then_some(x)
    }
    fn stamp(&mut self) -> Option<Stamp> {
        let (count, by) = (self.u64()?, self.u64()?);
        (count <= COUNTED).then_some(Stamp { count, by })
    }
}

impl Packet {
    pub fn write(&self) -> Vec<u8> {
        let (kind, length) = match self.body {
            Body::Hello(..) => (1, HELLO),
            Body::Bye => (2, BYE),
            Body::Ask { .. } => (3, ASK),
            Body::Answer { .. } => (4, ASK),
        };
        let mut out = Vec::with_capacity(length);
        out.extend(MAGIC);
        out.extend([VERSION, kind]);
        out.extend((length as u16).to_be_bytes());
        for x in [self.member, self.session, self.sequence] {
            out.extend(x.to_be_bytes());
        }
        out.extend(self.port.to_be_bytes());
        let f = self.flags;
        let flags = f.together as u16 | (f.mapped as u16) << 1 | (f.playing as u16) << 2;
        out.extend(flags.to_be_bytes());
        let stamp = |out: &mut Vec<u8>, s: Stamp| {
            out.extend(s.count.to_be_bytes());
            out.extend(s.by.to_be_bytes());
        };
        match self.body {
            Body::Hello(t, r, l) => {
                stamp(&mut out, t.stamp);
                out.extend((t.bpm.micros() as u32).to_be_bytes());
                out.extend(t.bar.to_be_bytes());
                for x in [t.at, t.beat, t.line] {
                    out.extend(x.to_be_bytes());
                }
                stamp(&mut out, r.stamp);
                out.extend(r.beat.to_be_bytes());
                out.extend((r.playing as u32).to_be_bytes());
                stamp(&mut out, l.stamp);
                out.extend(l.member.to_be_bytes());
            }
            Body::Bye => {}
            Body::Ask { nonce } => {
                out.extend(nonce.to_be_bytes());
                out.extend([0; 16]);
            }
            Body::Answer { nonce, came, went } => {
                out.extend(nonce.to_be_bytes());
                out.extend(came.to_be_bytes());
                out.extend(went.to_be_bytes());
            }
        }
        out.extend(crc(&out).to_be_bytes());
        debug_assert_eq!(out.len(), length);
        out
    }

    pub fn read(bytes: &[u8]) -> Result<Self, Bad> {
        if bytes.len() < 5 || bytes[..4] != MAGIC {
            return Err(Bad::Garbage);
        }
        if bytes[4] != VERSION {
            return Err(Bad::Version);
        }
        if bytes.len() > LONGEST {
            return Err(Bad::Long);
        }
        Self::body(bytes).ok_or(Bad::Garbage)
    }
    fn body(bytes: &[u8]) -> Option<Self> {
        let kind = *bytes.get(5)?;
        let length = match kind {
            1 => HELLO,
            2 => BYE,
            3 | 4 => ASK,
            _ => return None,
        };
        let mut t = Take(&bytes[6..]);
        if bytes.len() != length || t.u16()? as usize != length {
            return None;
        }
        let (text, check) = bytes.split_last_chunk::<CHECK>()?;
        if crc(text) != u32::from_be_bytes(*check) {
            return None;
        }
        let (member, session, sequence) = (t.u64()?, t.u64()?, t.u64()?);
        let (port, flags) = (t.u16()?, t.u16()?);
        if member == 0 || sequence == 0 || port == 0 || flags > 7 {
            return None;
        }
        let body = match kind {
            1 => {
                let (stamp, bpm, bar) = (t.stamp()?, Bpm::of_micros(t.u32()?), t.u32()?);
                let (at, beat, line) = (t.far()?, t.far()?, t.far()?);
                if !bpm.valid() || !(BEAT as u32 / 16..=LONGEST_BAR).contains(&bar) {
                    return None;
                }
                let time = Timeline {
                    stamp,
                    bpm,
                    bar,
                    line,
                    at,
                    beat,
                };
                let (stamp, beat, playing) = (t.stamp()?, t.far()?, t.u32()?);
                if playing > 1 {
                    return None;
                }
                let transport = Transport {
                    stamp,
                    playing: playing == 1,
                    beat,
                };
                let lead = Lead {
                    stamp: t.stamp()?,
                    member: t.u64()?,
                };
                Body::Hello(time, transport, lead)
            }
            2 => Body::Bye,
            _ => {
                let (nonce, came, went) = (t.u64()?, t.far()?, t.far()?);
                match kind {
                    3 if (came, went) == (0, 0) => Body::Ask { nonce },
                    4 if came <= went => Body::Answer { nonce, came, went },
                    _ => return None,
                }
            }
        };
        Some(Self {
            member,
            session,
            sequence,
            port,
            flags: Flags {
                together: flags & 1 != 0,
                mapped: flags & 2 != 0,
                playing: flags & 4 != 0,
            },
            body,
        })
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub fn samples() -> Vec<Packet> {
        let stamp = |count, by| Stamp { count, by };
        let time = Timeline {
            stamp: stamp(7, 0x1122_3344_5566_7788),
            bpm: Bpm::near(127.5),
            bar: 3_500_000,
            line: -250_000,
            at: 1_234_567,
            beat: -9_876_543,
        };
        let transport = Transport {
            stamp: stamp(3, 5),
            playing: true,
            beat: 16_000_000,
        };
        let lead = Lead {
            stamp: stamp(1, 9),
            member: 9,
        };
        let nonce = 0xfeed_beef_0bad_cafe;
        [
            Body::Hello(time, transport, lead),
            Body::Bye,
            Body::Ask { nonce },
            Body::Answer {
                nonce,
                came: 5,
                went: 6,
            },
        ]
        .into_iter()
        .map(|body| Packet {
            member: 0x0102_0304_0506_0708,
            session: 0x1112_1314_1516_1718,
            sequence: 42,
            port: 36_421,
            flags: Flags {
                together: true,
                mapped: false,
                playing: true,
            },
            body,
        })
        .collect()
    }

    #[test]
    fn packets_are_laid_out_as_written_down() {
        // The check value that everyone gives for this CRC.
        assert_eq!(crc(b"123456789"), 0xcbf4_3926);
        let all: Vec<_> = samples().iter().map(Packet::write).collect();
        let lengths: Vec<_> = all.iter().map(Vec::len).collect();
        assert_eq!(lengths, [140, 40, 64, 64]);
        let h = &all[0];
        assert_eq!(&h[..8], b"TCsc\x01\x01\x00\x8c");
        assert_eq!(h[8..16], [1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(h[16..24], [0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18]);
        assert_eq!(h[24..32], 42u64.to_be_bytes());
        assert_eq!(h[32..36], [0x8e, 0x45, 0, 5]);
        assert_eq!(h[36..44], 7u64.to_be_bytes());
        assert_eq!(h[52..56], 127_500_000u32.to_be_bytes());
        assert_eq!(h[56..60], 3_500_000u32.to_be_bytes());
        assert_eq!(h[60..68], 1_234_567i64.to_be_bytes());
        assert_eq!(h[68..76], (-9_876_543i64).to_be_bytes());
        assert_eq!(h[76..84], (-250_000i64).to_be_bytes());
        assert_eq!(h[84..92], 3u64.to_be_bytes());
        assert_eq!(h[100..108], 16_000_000i64.to_be_bytes());
        assert_eq!(h[108..112], [0, 0, 0, 1]);
        assert_eq!(h[112..120], 1u64.to_be_bytes());
        assert_eq!(h[128..136], 9u64.to_be_bytes());
        for (p, bytes) in samples().iter().zip(&all) {
            assert_eq!(Packet::read(bytes), Ok(*p));
        }
    }

    #[test]
    fn nothing_but_a_whole_packet_is_read() {
        for p in samples() {
            let good = p.write();
            // Cut off anywhere, or with something behind.
            for n in 0..good.len() {
                assert!(Packet::read(&good[..n]).is_err(), "{n} bytes");
            }
            let mut long = good.clone();
            long.push(0);
            assert!(Packet::read(&long).is_err());
            long.resize(LONGEST + 1, 0);
            assert_eq!(Packet::read(&long), Err(Bad::Long));
            // Any one bit the other way.
            for bit in 0..good.len() * 8 {
                let mut bad = good.clone();
                bad[bit / 8] ^= 1 << (bit % 8);
                let want = if bit / 8 == 4 {
                    Bad::Version
                } else {
                    Bad::Garbage
                };
                assert_eq!(Packet::read(&bad), Err(want), "bit {bit}");
            }
        }
        // Numbers out of range, with a check that is right.
        let set = |k: usize, at: usize, new: &[u8]| {
            let mut bytes = samples()[k].write();
            let end = bytes.len() - CHECK;
            bytes[at..at + new.len()].copy_from_slice(new);
            let check = crc(&bytes[..end]);
            bytes[end..].copy_from_slice(&check.to_be_bytes());
            Packet::read(&bytes)
        };
        assert!(set(0, 24, &43u64.to_be_bytes()).is_ok());
        let huge = i64::MAX.to_be_bytes();
        for (k, at, new) in [
            (0, 5, &[9][..]),
            (0, 5, &[2]),
            (0, 8, &[0; 8]),
            (0, 24, &[0; 8]),
            (0, 32, &[0, 0]),
            (0, 34, &[0, 8]),
            (0, 36, &[255; 8]),
            (0, 52, &[0; 4]),
            (0, 52, &[255; 4]),
            (0, 56, &[0; 4]),
            (0, 56, &[255; 4]),
            (0, 60, &huge),
            (0, 68, &huge),
            (0, 76, &huge),
            (0, 108, &[0, 0, 0, 2]),
            (2, 50, &[1]),
            (3, 44, &7i64.to_be_bytes()),
        ] {
            assert_eq!(set(k, at, new), Err(Bad::Garbage), "{k} {at}");
        }
    }
}

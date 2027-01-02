// SPDX-License-Identifier: GPL-3.0-or-later
//! MIDI time code: hours, minutes, seconds and frames of film or video, which
//! name a moment of the recording and not a beat. Which bar that is follows
//! from the tempo map.
//!
//! While something runs, eight messages of two bytes spell one time code over
//! two frames, and its moment is that of the first of them. After a jump and
//! at a standstill the whole of it comes in one longer message.
use super::*;
use serde::{Deserialize, Serialize};

/// Frames a second. 29.97 is 30000/1001. Its drop kind leaves out numbers, not
/// frames, to agree with the clock on the wall.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Rate {
    #[serde(rename = "24")]
    F24,
    #[default]
    #[serde(rename = "25")]
    F25,
    #[serde(rename = "29.97-drop")]
    Drop,
    #[serde(rename = "29.97")]
    F2997,
    #[serde(rename = "30")]
    F30,
}
impl Rate {
    pub const ALL: [Self; 5] = [Self::F24, Self::F25, Self::Drop, Self::F2997, Self::F30];
    pub fn name(self) -> &'static str {
        match self {
            Self::F24 => "24",
            Self::F25 => "25",
            Self::Drop => "29.97 drop",
            Self::F2997 => "29.97",
            Self::F30 => "30",
        }
    }
    /// The number that stands for it in a message. The last two share one.
    fn code(self) -> u8 {
        match self {
            Self::F24 => 0,
            Self::F25 => 1,
            Self::Drop => 2,
            Self::F2997 | Self::F30 => 3,
        }
    }
    /// The one that a message means. What it leaves open is as it was set.
    fn of(code: u8, set: Self) -> Self {
        match code & 3 {
            0 => Self::F24,
            1 => Self::F25,
            2 => Self::Drop,
            _ if set == Self::F2997 => Self::F2997,
            _ => Self::F30,
        }
    }
    /// Frame numbers in a second.
    pub fn count(self) -> i64 {
        match self {
            Self::F24 => 24,
            Self::F25 => 25,
            _ => 30,
        }
    }
    /// Frames in a real second.
    pub fn speed(self) -> f64 {
        match self {
            Self::Drop | Self::F2997 => 30_000. / 1001.,
            r => r.count() as f64,
        }
    }
    /// Frames in a day of time code.
    pub fn day(self) -> i64 {
        match self {
            Self::Drop => 24 * 6 * TEN,
            r => r.count() * 86_400,
        }
    }
}
/// Frames in ten minutes and in one of the nine minutes with fewer, dropped.
const TEN: i64 = 17_982;
const MINUTE: i64 = 1_798;

/// One time code. The first is 00:00:00:00.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Stamp {
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    pub frame: u8,
}
impl Stamp {
    /// The time code of a frame, counted from the first. It starts over after
    /// a day.
    pub fn of(rate: Rate, frame: i64) -> Self {
        let mut n = frame.rem_euclid(rate.day());
        if rate == Rate::Drop {
            // Numbers 0 and 1 are left out in every minute but each tenth.
            let (tens, rest) = (n / TEN, n % TEN);
            let late = if rest < 1_800 {
                0
            } else {
                1 + (rest - 1_800) / MINUTE
            };
            n += tens * 18 + late * 2;
        }
        let fps = rate.count();
        let s = n / fps;
        Self {
            hour: (s / 3600) as u8,
            minute: (s / 60 % 60) as u8,
            second: (s % 60) as u8,
            frame: (n % fps) as u8,
        }
    }
    /// The frame it names. None for numbers that do not exist.
    pub fn frame(self, rate: Rate) -> Option<i64> {
        let fps = rate.count();
        let [h, m, s, f] = [self.hour, self.minute, self.second, self.frame].map(i64::from);
        if h > 23 || m > 59 || s > 59 || f >= fps {
            return None;
        }
        let mut n = ((h * 60 + m) * 60 + s) * fps + f;
        if rate == Rate::Drop {
            if m % 10 != 0 && s == 0 && f < 2 {
                return None;
            }
            let minutes = h * 60 + m;
            n -= 2 * (minutes - minutes / 10);
        }
        Some(n)
    }
    /// The nearest one that there is.
    pub fn near(self, rate: Rate) -> Self {
        let mut s = Self {
            hour: self.hour.min(23),
            minute: self.minute.min(59),
            second: self.second.min(59),
            frame: self.frame.min(rate.count() as u8 - 1),
        };
        if s.frame(rate).is_none() {
            // Left out by drop frame time code.
            s.frame = 2;
        }
        s
    }
    /// "1:02:03:04", with other marks between them as well.
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = vec![];
        for part in text.trim().split([':', ';', '.', ' ', ',']) {
            parts.push(part.trim().parse::<u8>().ok()?);
        }
        // Less than four of them are the last ones.
        let mut all = [0; 4];
        let first = 4usize.checked_sub(parts.len())?;
        all[first..].copy_from_slice(&parts);
        let [hour, minute, second, frame] = all;
        Some(Self {
            hour,
            minute,
            second,
            frame,
        })
    }
    pub fn text(self, rate: Rate) -> String {
        let Self {
            hour,
            minute,
            second,
            frame,
        } = self;
        let mark = if rate == Rate::Drop { ';' } else { ':' };
        told!("{hour:02}:{minute:02}:{second:02}{mark}{frame:02}", hour, minute, second, mark, frame)
    }
    /// The number `k` of the eight short messages.
    pub fn piece(self, rate: Rate, k: u8) -> [u8; 2] {
        let v = match k / 2 {
            0 => self.frame,
            1 => self.second,
            2 => self.minute,
            _ => self.hour | rate.code() << 5,
        };
        let half = if k & 1 == 0 { v & 15 } else { v >> 4 };
        [0xf1, k << 4 | half]
    }
    /// The one long message, for every device.
    pub fn whole(self, rate: Rate) -> [u8; 10] {
        let hour = self.hour | rate.code() << 5;
        let (m, s, f) = (self.minute, self.second, self.frame);
        [0xf0, 0x7f, 0x7f, 1, 1, hour, m, s, f, 0xf7]
    }
    /// The same back, with the number of the rate.
    fn read(hour: u8, minute: u8, second: u8, frame: u8) -> (Self, u8) {
        let stamp = Self {
            hour: hour & 31,
            minute: minute & 63,
            second: second & 63,
            frame: frame & 31,
        };
        (stamp, hour >> 5 & 3)
    }
}

/// Time code of a song, and where on it the song begins.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Tape {
    pub rate: Rate,
    /// Frame of the time code at which the first bar begins.
    pub start: i64,
}
impl Tape {
    /// Time code frames at a frame of the timeline.
    pub fn at(&self, place: f64) -> f64 {
        self.start as f64 + place / RATE as f64 * self.rate.speed()
    }
    /// The place on the timeline of a time code frame. It is before the song
    /// if that has not begun yet, by up to half a day.
    pub fn place(&self, frame: f64) -> f64 {
        let day = self.rate.day() as f64;
        let since = (frame - self.start as f64 + day / 2.).rem_euclid(day) - day / 2.;
        since / self.rate.speed() * RATE as f64
    }
}

// ------------------------------------------------------------------ sending

/// The time code of one playback, in the order of its frames.
pub(super) struct Reel {
    pub tape: Tape,
    lap: Option<Lap>,
    lap_start: f64,
    /// Quarters of a frame, counted from time code zero.
    quarter: i64,
    /// The whole of it is said before the first piece.
    told: bool,
}
impl Reel {
    /// From a performance frame on.
    pub fn new(tape: Tape, lap: Option<Lap>, from: f64) -> Self {
        let whole = from.max(0.) as u64;
        let lap_start = lap.map_or(0., |lap| (whole - lap.timeline(whole)) as f64);
        Self {
            tape,
            lap,
            lap_start,
            quarter: Self::first(&tape, from - lap_start),
            told: false,
        }
    }
    /// Eight pieces belong together, and begin with an even frame.
    fn first(tape: &Tape, place: f64) -> i64 {
        (tape.at((place - 0.51).max(0.)) / 2.).ceil() as i64 * 8
    }
    fn place(&self, quarter: i64) -> f64 {
        let frames = quarter as f64 / 4. - self.tape.start as f64;
        frames / self.tape.rate.speed() * RATE as f64
    }
    /// The next message and the performance frame it is due.
    pub fn next(&mut self) -> (f64, Vec<u8>) {
        let mut place = self.place(self.quarter);
        if let Some(lap) = self.lap.filter(|l| place >= l.to as f64 - 0.5) {
            // Round the loop. Whoever listens has to jump as well.
            self.lap_start += lap.len() as f64;
            self.quarter = Self::first(&self.tape, lap.from as f64);
            self.told = false;
            place = self.place(self.quarter).min(lap.to as f64 - 1.);
        }
        let stamp = Stamp::of(self.tape.rate, self.quarter.div_euclid(8) * 2);
        let mut out = vec![];
        if !self.told {
            out.extend(stamp.whole(self.tape.rate));
        }
        let k = self.quarter.rem_euclid(8) as u8;
        out.extend(stamp.piece(self.tape.rate, k));
        (self.lap_start + place, out)
    }
    /// Go on where another one is by now, if that is the same place.
    pub fn follow(&mut self, old: &Self, was: f64, to: f64) {
        let same = (self.tape.at(to) - old.tape.at(was)).abs() < 0.5 && self.tape == old.tape;
        if same && self.quarter.abs_diff(old.quarter) <= 8 {
            (self.quarter, self.told) = (old.quarter, old.told);
        }
    }
    pub fn done(&mut self) {
        (self.quarter, self.told) = (self.quarter + 1, true);
    }
}

// ---------------------------------------------------------------- following

/// What came in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Word {
    Piece(u8),
    Whole([u8; 4]),
}
/// The time code of another device, from its messages and their times.
pub(crate) struct Chase {
    /// The rate to assume where a message does not say.
    pub set: Rate,
    pub rate: Rate,
    halves: [u8; 8],
    /// Pieces in order so far, up to eight.
    row: usize,
    last: Option<u8>,
    /// Quarter frames since time code zero, and when they came.
    line: filter::Line,
    /// The number that the last piece had.
    quarter: Option<i64>,
    /// A whole time code has said so since the last gap.
    sure: bool,
    /// A time code that was given at a standstill.
    pub parked: Option<Stamp>,
    /// Pieces that did not come.
    pub missed: u64,
}
impl Chase {
    pub fn new(set: Rate) -> Self {
        Self {
            set,
            rate: set,
            halves: [0; 8],
            row: 0,
            last: None,
            line: filter::Line::new(filter::CODE),
            quarter: None,
            sure: false,
            parked: None,
            missed: 0,
        }
    }
    fn lose(&mut self) {
        (self.quarter, self.row, self.last) = (None, 0, None);
        self.sure = false;
        self.line.clear();
    }
    /// Seconds of a quarter frame.
    fn period(&self) -> f64 {
        0.25 / self.rate.speed()
    }
    /// Take in a message. True if it says that the other device has jumped.
    pub fn feed(&mut self, at: Instant, word: Word) -> bool {
        match word {
            Word::Whole([h, m, s, f]) => {
                let (stamp, code) = Stamp::read(h, m, s, f);
                let rate = Rate::of(code, self.set);
                let Some(frame) = stamp.frame(rate) else {
                    return false;
                };
                // One that says what is known anyway changes nothing.
                let known = self
                    .frame(at)
                    .is_some_and(|x| (x - frame as f64).abs() < 1.5);
                if known && rate == self.rate {
                    return false;
                }
                self.lose();
                (self.rate, self.parked) = (rate, Some(stamp));
                true
            }
            Word::Piece(byte) => self.piece(at, byte >> 4 & 7, byte & 15),
        }
    }
    fn piece(&mut self, at: Instant, k: u8, half: u8) -> bool {
        let mut jumped = false;
        // After a gap it may be anywhere, until all eight have come again.
        self.sure &= self.silent(at) < 2.;
        if let (Some(quarter), Some(expect)) = (self.quarter, self.expect(at)) {
            // Which of the eight it is tells how many were lost, as long as
            // the time that has passed fits.
            let near = expect.round() as i64;
            let off = (k as i64 - near).rem_euclid(8);
            let new = near + if off > 4 { off - 8 } else { off };
            if new > quarter && (new as f64 - expect).abs() < 2.5 {
                self.missed += (new - quarter - 1) as u64;
                self.quarter = Some(new);
                self.line.add(at, new as f64);
            } else {
                self.lose();
                jumped = true;
            }
        }
        let next = self.last.is_none_or(|l| (l + 1) % 8 == k);
        self.last = Some(k);
        self.row = match (next, k) {
            (_, 0) => 1,
            (true, _) if self.row > 0 => self.row + 1,
            _ => 0,
        };
        self.halves[k as usize] = half;
        if k == 7 && self.row == 8 {
            let h = &self.halves;
            let v = |k: usize| h[k] | h[k + 1] << 4;
            let (stamp, code) = Stamp::read(v(6), v(4), v(2), v(0));
            let rate = Rate::of(code, self.set);
            let Some(frame) = stamp.frame(rate) else {
                return jumped;
            };
            let said = frame * 4 + 7;
            if self.quarter == Some(said) && rate == self.rate {
                self.sure = true;
                return jumped;
            }
            // Found for the first time, or somewhere else than expected.
            let was = self.quarter.is_some();
            self.lose();
            (self.rate, self.last) = (rate, Some(7));
            (self.quarter, self.parked, self.sure) = (Some(said), None, true);
            self.line.start(at, said as f64, self.period());
            jumped |= was;
        }
        jumped
    }
    /// Quarter frames at a moment, by what is known so far.
    fn expect(&self, at: Instant) -> Option<f64> {
        self.quarter?;
        self.line.at(at).map(|x| x.0)
    }
    /// The time code frame at a moment. It runs on by itself for as long as
    /// `alive` says so.
    pub fn frame(&self, at: Instant) -> Option<f64> {
        self.expect(at).map(|q| q / 4.)
    }
    /// Frames since something came.
    pub fn silent(&self, at: Instant) -> f64 {
        let last = self.line.last();
        last.map_or(f64::INFINITY, |t| {
            at.saturating_duration_since(t).as_secs_f64() * self.rate.speed()
        })
    }
    /// How fast it runs, compared with the time code's own rate, once that
    /// can be told.
    pub fn speed(&self) -> Option<f64> {
        self.line.period().map(|p| self.period() / p)
    }
    /// Seconds by which single messages miss their place.
    pub fn jitter(&self) -> f64 {
        self.line.jitter()
    }
    /// It is known where the other device is.
    pub fn locked(&self, at: Instant, dropout: u32) -> bool {
        self.sure && self.quarter.is_some() && self.silent(at) <= dropout as f64 + 0.5
    }
}

#[cfg(test)]
#[path = "code_tests.rs"]
mod tests;

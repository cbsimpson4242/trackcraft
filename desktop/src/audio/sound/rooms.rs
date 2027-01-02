// SPDX-License-Identifier: GPL-3.0-or-later
//! Devices in the loop of a reverb.
//!
//! A reverb is not one loop but many lines that feed each other, and devices
//! have two sides. So the loop is cut in two directions of all that goes round,
//! one for each side, at right angles to each other. What lies in them goes
//! through the devices and comes back into the same two directions, and the rest
//! goes on by itself. Nothing is lost or counted twice at such a cut, so a device
//! that changes nothing leaves the reverb as it is to the bit, and one that is
//! late makes the room larger and never lets it grow louder by itself.
//!
//! Left where it is, such a cut would never meet what rings beside it, and one
//! that came by the same way each time would leave room for what goes along with
//! it. So it turns slowly from one of eight directions of each side to another, in
//! an order without a pattern (`Turn`). An eighth of the sound lies in it at any
//! time, so each part of the sound goes through the devices once, on average, in
//! the time that half of all lines take together. That is one round, and whatever
//! takes some decibels away adds them to the decay once in each, as far as the
//! parts do not overlap; `checks/rooms.rs` has the law.
//!
//! As in a delay, the devices are given what goes round as much sooner as they
//! take (`rounds.rs` has the two halves and the limiter). Where the shortest line
//! is too short for that, the round takes longer by what is missing.
use super::{
    rounds::{self, Hold, Take, Takes, Trip, Trips},
    space::Mover,
    *,
};
use trackcraft_native::glide::rounded;

/// Each side is the sum of eight lines. This is what each of them gets back of
/// it.
const SHARE: f32 = 1. / 8.;
/// What the four allpasses behind the combs of the first reverb add to the level
/// of noise. The devices and the limiter behind them hear the sum that much
/// louder, which is about as loud as the tail leaves the reverb. The larger one
/// needs nothing of the kind.
const ALLS: f32 = 49. / 9.;
/// Frames from one direction of the cut to the next, at the rate of files.
const PATTERN: usize = 1024;
/// Frames in which devices that are new in a loop come in, at the rate of files.
const SOFT: usize = 960;

impl Trip {
    /// How much sooner the devices get what goes round, with the shortest line
    /// that long. Below zero it is later, for blocks that need more than that.
    #[inline]
    pub fn sooner(&self, shortest: f32) -> f32 {
        (self.early as f32).min(shortest - self.nearest() as f32)
    }
}

/// The directions of the cut on their way through the eight lines of a side. Each
/// is a pattern of signs, all at right angles to each other, and the way from one
/// to the next is a turn between them, so that it is as long everywhere.
#[derive(Clone)]
pub(super) struct Turn {
    /// How much there is of a pattern and of the next, for each frame.
    way: Box<[[f32; 2]]>,
    order: [u8; 64],
    now: u64,
}
impl Turn {
    fn new(rate: Rate) -> Self {
        let count = rate.of(PATTERN);
        let way = (0..count).map(|i| {
            let t = i as f32 / count as f32;
            // Slow at both ends, so that no line starts or stops at once.
            let angle = std::f32::consts::FRAC_PI_2 * t * t * (3. - 2. * t);
            [angle.xcos(), angle.xsin()]
        });
        let (mut order, mut dice) = ([0; 64], 0x9E37_79B9_7F4A_7C15u64);
        for n in 1..64 {
            // Always another one, also where the order begins again with zero.
            while order[n] == order[n - 1] || n == 63 && order[n] == 0 {
                dice ^= dice << 13;
                dice ^= dice >> 7;
                dice ^= dice << 17;
                order[n] = (dice >> 40) as u8 % 8;
            }
        }
        Self {
            way: way.collect(),
            order,
            now: 0,
        }
    }
    /// The share of each line in the next frame, or in the one `sooner` after it.
    #[inline]
    pub fn next(&mut self, sooner: isize) -> [f32; 8] {
        let at = self.now.saturating_add_signed(sooner as i64) as usize;
        self.now += 1;
        let (n, i) = (at / self.way.len(), at % self.way.len());
        let [now, then] = self.way[i];
        let (a, b) = (self.order[n % 64], self.order[(n + 1) % 64]);
        let sign = |m: u8, x: f32| if m.count_ones().is_multiple_of(2) { x } else { -x };
        std::array::from_fn(|k| sign(a & k as u8, now) + sign(b & k as u8, then))
    }
}

/// What a loop with devices in it needs besides the reverb itself.
pub(super) struct Room {
    pub trip: Trip,
    pub takes: Takes,
    /// The cut for what is sent to the devices. What comes back has the same one.
    pub turn: Turn,
    back: Back,
}
/// What came back from the devices, for the frames of one call of `send`.
pub(super) struct Back {
    pcm: Box<[f32]>,
    from: usize,
    pub turn: Turn,
    hold: Hold,
    /// How much of it counts, which is all of it unless the devices are new, and
    /// how many frames pass before it begins to.
    share: f32,
    wait: usize,
    step: f32,
}
impl Back {
    /// What frame `i` adds to the lines of each direction, where `own` is what is in
    /// it now. The smaller `input`, the less do the devices change.
    #[inline]
    pub fn more(&mut self, i: usize, own: [f32; 2], input: f32) -> [f32; 2] {
        let at = (self.from + i) * 2;
        let back = self.hold.run([self.pcm[at], self.pcm[at + 1]]);
        if self.share < 1. {
            match self.wait {
                0 => self.share = (self.share + self.step).min(1.),
                _ => self.wait -= 1,
            }
        }
        let share = SHARE * rounded(self.share) * input;
        [0, 1].map(|ch| (back[ch] - own[ch]) * share)
    }
}
impl Room {
    pub fn new(kind: Kind, trip: Trip) -> Self {
        let turn = Turn::new(trip.rate);
        Self {
            trip,
            takes: Takes::new(kind, trip),
            turn: turn.clone(),
            back: Back {
                pcm: vec![0.; trip.room * 2].into(),
                from: 0,
                turn,
                hold: Hold::new(trip.rate),
                share: 1.,
                wait: 0,
                step: 1. / trip.rate.of(SOFT) as f32,
            },
        }
    }
    /// The devices are others than before and hear this loop for the first time.
    pub fn open_softly(&mut self) {
        (self.back.share, self.back.wait) = (0., self.trip.early + self.trip.room);
    }
    pub fn under_way(&mut self) -> &mut [f32] {
        &mut self.takes.pcm[..self.takes.count * 2]
    }
    /// Go through all calls of `send` again, now that the devices are done.
    pub fn each(&mut self, mut f: impl FnMut(&Take, &Ramp, &mut Back)) {
        let count = self.takes.count * 2;
        self.back.pcm[..count].copy_from_slice(&self.takes.pcm[..count]);
        for (take, p) in self.takes.all() {
            self.back.from = take.from;
            f(&take, &p, &mut self.back);
        }
        self.takes.clear();
    }
}
/// The larger reverb with devices in its loop.
pub(super) struct Late {
    pub room: Room,
    /// What moves along the lines where it is read for the devices.
    pub round: Mover,
}

/// The same for the first reverb: what its combs filter for the devices.
pub(super) struct Combs {
    room: Room,
    low: [[f32; 8]; 2],
}
/// What is left after a comb, and how much its filter darkens that.
fn losses(p: &[f32]) -> (f32, f32) {
    (0.7 + 0.28 * p[1], p[2] * 0.6)
}
impl Reverb {
    /// Frames in all lines of a side, and in the shortest one.
    fn lengths(rate: Rate) -> (f64, f32) {
        let all = COMBS.map(|n| comb(n, 0, rate));
        (all.iter().sum::<usize>() as f64, all[0] as f32)
    }
    pub fn round_trip(&mut self, trip: Trip) {
        self.late = Some(Box::new(Combs {
            room: Room::new(Kind::Reverb, trip),
            low: [[0.; 8]; 2],
        }));
    }
    pub fn trips(&mut self) -> Option<&mut dyn Trips> {
        match self.late {
            Some(_) => Some(self),
            None => None,
        }
    }
    pub fn go_on(&mut self, old: &mut Self) {
        std::mem::swap(&mut self.pre, &mut old.pre);
        std::mem::swap(&mut self.combs, &mut old.combs);
        std::mem::swap(&mut self.alls, &mut old.alls);
        if let Some(late) = &mut self.late {
            late.low = match &old.late {
                Some(old) => old.low,
                None => self.combs.each_ref().map(|side| side.each_ref().map(|c| c.low)),
            };
            late.room.open_softly();
        }
    }
    /// As `run`, with what came back from the devices.
    fn frame(&mut self, x: f32, feedback: f32, damp: &even::Dull, back: &mut Back, i: usize) -> [f32; 2] {
        let mut out = [0.; 2];
        let mut round = [[0.; 8]; 2];
        for (ch, y) in out.iter_mut().enumerate() {
            for (c, round) in self.combs[ch].iter_mut().zip(&mut round[ch]) {
                let now = c.data[c.at];
                *round = damp.next(&mut c.low, now) * feedback;
                *y += now;
            }
        }
        let cut = back.turn.next(0);
        let own = round.map(|side| side.iter().zip(cut).map(|(y, c)| y * c).sum::<f32>() * ALLS);
        let more = back.more(i, own, 1. / ALLS);
        for (ch, y) in out.iter_mut().enumerate() {
            for ((c, round), cut) in self.combs[ch].iter_mut().zip(&round[ch]).zip(cut) {
                c.write(x * 0.045 + *round + more[ch] * cut);
            }
            for a in &mut self.alls[ch] {
                *y = a.allpass(*y);
            }
        }
        out
    }
}
impl Trips for Reverb {
    fn send(&mut self, p: &Ramp, buf: &[f32]) {
        let (feedback, damp) = losses(p.to);
        let damp = self.damper(damp);
        let Some(late) = &mut self.late else { return };
        let first = late.room.takes.count;
        late.room.takes.begin(p, buf.len() / 2);
        for i in first..first + buf.len() / 2 {
            // The cut goes with the sound: what is read sooner lies in it as it
            // will when it gets there. Combs of both sides are that long.
            let shortest = self.combs[0][0].data.len();
            let sooner = late.room.trip.sooner(shortest as f32) as isize;
            let cut = late.room.turn.next(sooner);
            for (ch, side) in self.combs.iter().enumerate() {
                let mut sum = 0.;
                for ((c, low), cut) in side.iter().zip(&mut late.low[ch]).zip(cut) {
                    let n = c.data.len();
                    let at = (c.at + i) as isize + sooner;
                    let y = c.data[at.rem_euclid(n as isize) as usize];
                    sum += damp.next(low, y) * feedback * cut;
                }
                late.room.takes.pcm[i * 2 + ch] = sum * ALLS;
            }
        }
    }
    fn under_way(&mut self) -> &mut [f32] {
        self.late.as_mut().map_or(&mut [], |l| l.room.under_way())
    }
    fn give(&mut self, buf: &mut [f32]) {
        let Some(mut late) = self.late.take() else {
            return;
        };
        late.room.each(|take, p, back| {
            let (feedback, damp) = losses(p.to);
            let damp = self.damper(damp);
            let part = take.from * 2..(take.from + take.frames) * 2;
            for (i, f) in buf[part].chunks_exact_mut(2).enumerate() {
                let delay = p.get(3, i) * p.rate.f32() / 1000.;
                let x = self.enter((f[0] + f[1]) * 0.5, delay);
                let [l, r] = self.frame(x, feedback, &damp, back, i);
                let side = (1. - p.get(4, i)) * 0.5;
                f[0] = l + (r - l) * side;
                f[1] = r + (l - r) * side;
            }
        });
        self.late = Some(late);
    }
}

impl Module {
    /// How long one round through the loop of a reverb takes in milliseconds,
    /// with the devices that are in it, and how much of that is theirs as no
    /// line is long enough to hide it. None for what is no such reverb.
    pub fn round(&self, rate: Rate) -> Option<[f64; 2]> {
        if !rounds::roams(self.kind) {
            return None;
        }
        let (all, shortest) = match self.kind {
            Kind::Reverb => Reverb::lengths(rate),
            _ => space::lengths(&self.params, rate),
        };
        let more = Trip::of(self, rate).map_or(0., |t| {
            (t.early as f32 - t.sooner(shortest)).max(0.) as f64
        });
        let ms = |frames: f64| frames * 1000. / rate.f64();
        Some([ms(all + more), ms(more)])
    }
}

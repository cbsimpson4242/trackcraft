// SPDX-License-Identifier: GPL-3.0-or-later
//! Converting sound that is made as it plays.
//!
//! A stretched clip can be heard before it is written (`stretch/live.rs`). The
//! machines that make it then give one frame after the other at the rate of
//! files and cannot go back. So whoever listens at another rate has a window of
//! what came last, just as long as the filter needs, and every frame is asked
//! for once. What comes out is what the same filter makes of the written sound.
//!
//! The filter looks a little before the beginning of a clip and behind its end.
//! What lies there in the audio of the track is made as well. It may belong to
//! another clip, so a step from that to the clip is left alone.
use super::*;
use crate::session::stretch::Haste;

/// Places that are heard at the same time, such as clips that fade into each
/// other. As many as `Live` can tell apart.
const PLACES: usize = 4;
/// Frames that are converted in one go.
const CALL: usize = 512;

pub(super) struct Flows {
    all: [Flow; PLACES],
    /// Room for what is read, both channels in turn.
    pcm: Vec<f32>,
    clock: u64,
}
/// Somebody who hears one frame after the other.
struct Flow {
    /// The frames from `from` on, for each channel.
    side: [Vec<f64>; 2],
    from: i64,
    /// The frame of the engine that comes next.
    next: u64,
    used: u64,
}
impl Flow {
    fn end(&self) -> i64 {
        self.from + self.side[0].len() as i64
    }
}
impl Flows {
    fn new(kernel: &Kernel) -> Self {
        let room = kernel.span(0, CALL as u64).1 + 2;
        let side = || Vec::with_capacity(room);
        Self {
            all: std::array::from_fn(|_| Flow {
                side: [side(), side()],
                from: 0,
                next: 0,
                used: 0,
            }),
            pcm: vec![0.; room * 2],
            clock: 0,
        }
    }
    /// Frames from `at` on of what `plain` has.
    fn read(
        &mut self,
        (kernel, plain): (&Kernel, &mut Reader),
        mut at: u64,
        out: &mut [f32],
    ) -> Result<()> {
        for out in out.chunks_mut(CALL * 2) {
            let n = out.len() as u64 / 2;
            self.clock += 1;
            let old = self.all.iter().position(|f| f.used > 0 && f.next == at);
            let all = self.all.iter().enumerate();
            let i = old.or_else(|| all.min_by_key(|(_, f)| f.used).map(|f| f.0));
            let flow = &mut self.all[i.unwrap_or(0)];
            let (from, len) = kernel.span(at, n);
            if old.is_none() || from < flow.from || from > flow.end() {
                flow.side.iter_mut().for_each(Vec::clear);
                flow.from = from;
                // Nobody has heard what comes before this. Within a clip it is
                // made in one go with what is heard first.
                let here = from + kernel.context() as i64 - 1;
                let begun = plain.begun((here + 1).max(0) as u64) as i64;
                if begun + 1 >= here {
                    flow.load(plain, begun.max(from), &mut self.pcm)?;
                    if let Ok(first) = u64::try_from(begun) {
                        plain.cut(first);
                    }
                }
            }
            let gone = (from - flow.from) as usize;
            flow.side.iter_mut().for_each(|s| drop(s.drain(..gone)));
            flow.from = from;
            // A machine that fails has no place from which to go on.
            flow.used = 0;
            flow.load(plain, from + len as i64, &mut self.pcm)?;
            kernel.shape(at, out, [&flow.side[0], &flow.side[1]]);
            at += n;
            (flow.next, flow.used) = (at, self.clock);
        }
        Ok(())
    }
}
impl Flow {
    /// Go on up to a frame. There is silence before the first and after the last
    /// one of the audio.
    fn load(&mut self, plain: &mut Reader, to: i64, pcm: &mut [f32]) -> Result<()> {
        let from = self.end();
        let n = (to - from).max(0) as usize;
        let pcm = &mut pcm[..n * 2];
        pcm.fill(0.);
        let (a, b) = (from.max(0), to.min(plain.frames as i64));
        if a < b {
            let part = (a - from) as usize * 2..(b - from) as usize * 2;
            plain.read(a as u64, &mut pcm[part])?;
        }
        for (ch, side) in self.side.iter_mut().enumerate() {
            side.extend(pcm.iter().skip(ch).step_by(2).map(|x| f64::from(*x)));
        }
        Ok(())
    }
}

impl Turn {
    /// See `Reader::play_live`.
    pub fn play_live(&mut self, haste: &Haste) -> Result<()> {
        self.plain.play_live(haste)?;
        self.flows = self.plain.waits().then(|| Flows::new(&self.kernel));
        Ok(())
    }
    pub fn waits(&self) -> bool {
        self.flows.is_some()
    }
    /// The frame of files that is asked for first to hear one of the engine,
    /// within the piece that is heard there, and how much sooner that is.
    fn early(&self, at: u64) -> (u64, u64) {
        let here = self.rate.back(at);
        let back = self.kernel.context() as u64;
        // Two places that are next to each other may be rounded apart.
        let begun = self.plain.begun((here + 1).min(self.plain.frames - 1));
        (here.saturating_sub(back).max(begun), back)
    }
    pub fn expect(&mut self, at: u64, far: u64) -> Result<()> {
        let (at, back) = self.early(at);
        self.plain.expect(at, self.rate.back(far).saturating_sub(back))
    }
    pub fn prepare(&mut self, at: u64) -> Result<()> {
        let (at, back) = self.early(at);
        // The first call asks for more than the block that is heard, so a
        // machine for a part that begins just then would come too late.
        self.plain.prepare_for(at, 2 * CALL as u64 + back)
    }
    /// Frames from `at` on, which are all inside. Nothing is kept.
    pub fn read_live(&mut self, mut at: u64, mut out: &mut [f32]) -> Result<()> {
        let Some(flows) = &mut self.flows else {
            return Ok(());
        };
        while !out.is_empty() {
            let end = at + out.len() as u64 / 2;
            // What has its own frames is never made here.
            let own = |f: &Fine| (self.rate.long(f.at), self.rate.long(f.end()));
            let next = self.fine.iter().find(|f| own(&f.0).1 > at);
            let (to, fine) = match next {
                Some((f, k)) if own(f).0 <= at => (own(f).1.min(end), Some((f, k))),
                Some((f, _)) => (own(f).0.min(end), None),
                None => (end, None),
            };
            let (part, rest) = out.split_at_mut((to - at) as usize * 2);
            match fine {
                None => flows.read((&self.kernel, &mut self.plain), at, part)?,
                Some((f, None)) => f.sheet.read(at as i64 + f.shift, part)?,
                Some((f, Some(k))) => {
                    k.render(at, part, |x, y| f.sheet.read(x + f.shift, y))?;
                }
            }
            (out, at) = (rest, to);
        }
        Ok(())
    }
}

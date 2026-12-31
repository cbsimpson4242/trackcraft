// SPDX-License-Identifier: GPL-3.0-or-later
//! Sends of single layers. A layer sends what it adds to its container, behind
//! its own level, place and mute or ahead of them. On its way out that takes
//! the strips of the layers around it and of the track, but none of their
//! devices, which only hear all layers together. The mixer finds one signal for
//! each bus and tap, whatever number of layers sends there.
use super::*;
use crate::{
    audio::{routing::MAX_GAIN, Raw},
    session::Lane,
};

/// A bus, and whether the signal is taken ahead of the fader.
pub(in crate::audio) type To = (u16, bool);

/// Where the layers of a lane send to, on any level, each once.
pub(in crate::audio) fn sent(l: &Lane) -> Vec<To> {
    fn walk(l: &Lane, out: &mut Vec<To>) {
        for c in l.rig.iter().flat_map(|r| &r.cells) {
            for s in &c.lane.routing.sends {
                if !out.contains(&(s.bus, s.pre)) {
                    out.push((s.bus, s.pre));
                }
            }
            walk(&c.lane, out);
        }
    }
    let mut out = vec![];
    walk(l, &mut out);
    out
}

/// What layers of a container send to one bus, added up.
pub(in crate::audio) struct Spout {
    pub to: To,
    sum: Box<[f32]>,
    /// The same as late as what comes out of the devices behind the container.
    /// Nobody asks for it without a mixer that has buses.
    pub late: Option<Raw>,
}
impl Spout {
    fn new(to: To) -> Self {
        Self {
            to,
            sum: vec![0.; BLOCK * 2].into(),
            late: None,
        }
    }
    pub fn write(&mut self, len: usize) {
        if let Some(raw) = &mut self.late {
            raw.write(&self.sum[..len]);
        }
    }
}
pub(super) fn spouts(l: &Lane) -> Vec<Spout> {
    sent(l).into_iter().map(Spout::new).collect()
}
/// One way from a layer to a spout of its container.
struct Out {
    to: usize,
    /// A spout of the container inside of the layer, or its own sound.
    from: Option<usize>,
    pre: bool,
    level: Option<Line>,
    wait: Wait,
}
/// Everything that a layer sends.
#[derive(Default)]
pub(super) struct Outs(Vec<Out>);
impl Outs {
    /// The levels get their address on the track of the container, whose other
    /// lines they stand with.
    pub fn new(
        cell: &session::rig::Cell,
        spouts: &[Spout],
        lines: &mut Vec<Line>,
        rate: Rate,
    ) -> Self {
        let at = |to: To| spouts.iter().position(|s| s.to == to);
        let own = cell.lane.routing.sends.iter().filter_map(|s| {
            let mut level = automation::one(lines, Param::Send(s.bus), s.level / MAX_GAIN, rate);
            level.param = Param::Within {
                cell: cell.id,
                param: Box::new(Param::Send(s.bus)),
            };
            Some(Out {
                to: at((s.bus, s.pre))?,
                from: None,
                pre: s.pre,
                level: Some(level),
                wait: Wait::default(),
            })
        });
        let mut out: Vec<Out> = own.collect();
        let rig = cell.lane.rig.as_ref().filter(|r| r.on);
        for (k, to) in rig
            .map_or(vec![], |_| sent(&cell.lane))
            .into_iter()
            .enumerate()
        {
            out.extend(at(to).map(|n| Out {
                to: n,
                from: Some(k),
                pre: to.1,
                level: None,
                wait: Wait::default(),
            }));
        }
        Self(out)
    }
    pub fn visit(&mut self, f: Visit) {
        self.0
            .iter_mut()
            .filter_map(|o| o.level.as_mut())
            .for_each(f);
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    /// They wait as long as the layer itself.
    fn hold(&mut self, frames: usize) {
        self.0.iter_mut().for_each(|o| o.wait = Wait::new(frames));
    }
    pub fn adopt(&mut self, old: &mut Self) {
        for (new, old) in self.0.iter_mut().zip(&mut old.0) {
            if (new.to, new.from, new.pre) == (old.to, old.from, old.pre) {
                new.wait.adopt(&mut old.wait, 0);
            }
        }
    }
    /// One frame of all of them. `own` is what the layer plays, `inner` what
    /// comes out of the container in it.
    #[inline]
    pub fn run(
        &mut self,
        (i, at): (usize, u64),
        own: [f32; 2],
        inner: Option<&Engine>,
        way: &Way,
        spouts: &mut [Spout],
    ) {
        for o in &mut self.0 {
            let from = o
                .from
                .map(|k| inner.and_then(|r| r.spouts.get(k)?.late.as_ref()));
            let x = match from {
                None => own,
                Some(raw) => raw.map_or([0.; 2], |r| [r.pcm[2 * i], r.pcm[2 * i + 1]]),
            };
            let mut z = match o.pre {
                true => x.map(|x| x * way.open),
                false => way.behind(x),
            };
            o.wait.run(&mut z);
            let mut level = o.level.as_mut().map_or(1., |l| l.at(at) * MAX_GAIN);
            if !o.pre {
                level *= way.part;
            }
            let sum = &mut spouts[o.to].sum[2 * i..2 * i + 2];
            sum[0] += z[0] * level;
            sum[1] += z[1] * level;
        }
    }
}
/// What the strip of a layer does to one frame.
pub(super) struct Way {
    pub matrix: [f32; 4],
    /// The strip of its pad.
    pub sides: [f32; 2],
    /// How far neither the mute of the layer nor that of its pad is closed.
    pub open: f32,
    /// Behind its wait: how much of it is in the mix of four corners.
    pub part: f32,
    /// As `open`, for the layer alone.
    pub gate: f32,
}
impl Way {
    fn behind(&self, x: [f32; 2]) -> [f32; 2] {
        let m = &self.matrix;
        let z = [m[0] * x[0] + m[1] * x[1], m[2] * x[0] + m[3] * x[1]];
        [
            z[0] * self.gate * self.sides[0],
            z[1] * self.gate * self.sides[1],
        ]
    }
}
/// The strip of a pad in this moment, and how far that is open.
pub(super) fn pad([a, b]: [[f32; 2]; 2], t: f32) -> ([f32; 2], f32) {
    let open = |x: [f32; 2]| f32::from(x != [0.; 2]);
    let sides = std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t);
    (sides, open(a) + (open(b) - open(a)) * t)
}

impl Engine {
    /// Nothing has been sent in these frames yet.
    pub(super) fn dry(&mut self, len: usize) {
        self.spouts.iter_mut().for_each(|s| s.sum[..len].fill(0.));
    }
    /// The level of the container and the mix of a replacer, in one frame.
    #[inline]
    pub(super) fn weigh(spouts: &mut [Spout], i: usize, gain: f32) {
        for s in spouts.iter_mut().filter(|s| !s.to.1) {
            s.sum[2 * i] *= gain;
            s.sum[2 * i + 1] *= gain;
        }
    }
}
impl Source {
    /// Take what the layers of this track send as late as what comes out of its
    /// devices. The router asks for it once every wait is known.
    pub(in crate::audio) fn open_spouts(&mut self) {
        let late = self.rack.delay() + self.behind();
        let Some(rig) = &mut self.rig else { return };
        if rig.spouts.is_empty() {
            return;
        }
        for s in &mut rig.spouts {
            s.late = Some(Raw::new(late));
        }
        for c in &mut rig.cells {
            c.outs.hold(c.wait.frames());
            c.source.open_spouts();
        }
    }
    pub(in crate::audio) fn spouts(&mut self) -> &mut [Spout] {
        self.rig.as_mut().map_or(&mut [], |r| &mut r.spouts)
    }
    /// A part of a block begins, of so many samples.
    pub(in crate::audio) fn begin_spouts(&mut self, len: usize) {
        for s in self.spouts() {
            s.late.iter_mut().for_each(|r| r.begin(len));
        }
    }
    /// The part is over, and whoever reads it finds all of it.
    pub(super) fn fill_spouts(&mut self, len: usize) {
        for s in self.spouts() {
            s.late.iter_mut().for_each(|r| {
                r.take(len / 2);
            });
        }
    }
    /// Go on with what waits in the spouts of an older source.
    pub(super) fn adopt_spouts(&mut self, old: &mut Source) {
        for s in self.spouts() {
            let before = old.spouts().iter_mut().find(|o| o.to == s.to);
            let raws = s.late.as_mut().zip(before.and_then(|o| o.late.as_mut()));
            if let Some((new, old)) = raws {
                if new.wait.frames() == old.wait.frames() {
                    std::mem::swap(&mut new.wait, &mut old.wait);
                }
            }
        }
    }
}

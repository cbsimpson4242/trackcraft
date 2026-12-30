// SPDX-License-Identifier: GPL-3.0-or-later
//! What a finger that rests in a lane is about, for the ring of actions there,
//! and the level that the pressure of a pen gives to each kind of curve.
use super::*;
use crate::audio::automation::Layer;

/// What lies at a place of a lane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lies {
    /// An automation clip, or marked time in a lane of them.
    Block,
    /// A point, or points and marked time around it.
    Points,
}

/// The level of a curve for a pen that is pressed by `p`, from 0 to 1. A curve
/// that belongs to a setting itself goes from its lowest value to its highest.
/// A light hand changes nothing in a relative one: it stays at the middle of an
/// offset, and pressing moves away from there to the side on which the pen is,
/// and at the top of a scale, which pressing lowers.
pub fn pressed(layer: Option<Layer>, p: f32, above: bool) -> f32 {
    match layer {
        None => p,
        Some(Layer::Add) if above => 0.5 + p / 2.,
        Some(Layer::Add) => 0.5 - p / 2.,
        Some(Layer::Scale) => 1. - p,
    }
}

impl Studio {
    /// The value that a pen draws where the pointer is at `v`.
    pub(in crate::studio) fn strand_inked(&self, param: &Param, v: f32) -> f32 {
        let p = self.touch_level();
        p.map_or(v, |p| pressed(param.layer(), p, v >= 0.5))
    }
    /// Choose what lies at a place of a lane and give the lane the keys, for
    /// commands that work on what is chosen. None where there is nothing.
    pub(in crate::studio) fn strand_point_at(&mut self, n: usize, x: f32, y: f32) -> Result<Option<Lies>> {
        let place = self.strand_place(n as u16)?;
        let (owner, param) = (place.owner, place.param.clone());
        if self.strand_writes(owner) {
            // A hand on the curve writes it.
            return Ok(None);
        }
        let frame = self.strand_spot(n, x, y).0 as u64;
        let l = &self.arrange.strands;
        let marks = l.mark.filter(|_| l.marks(owner, &param));
        let marked = marks.is_some_and(|(a, b)| (a..=b).contains(&frame));
        let blocky = self.blocky(&place);
        let lies = match blocky {
            true => Lies::Block,
            false => Lies::Points,
        };
        let mut keep = marked;
        let mut only = None;
        if !marked && !blocky {
            // What is chosen stays so if the place is one of it or among it.
            let times = l.times(owner, &param);
            only = self.strand_near(n, x, y);
            keep = match only {
                Some(at) => times.contains(&at),
                None => times.first().zip(times.last()).is_some_and(|(a, b)| (*a..=*b).contains(&frame)),
            };
        }
        if !marked && blocky {
            only = self.blocks_grip(n, x).map(|b| b.0);
        }
        if !keep && only.is_none() {
            return Ok(None);
        }
        self.strand_select(owner);
        self.strand_give(place.clone());
        match only.filter(|_| !keep) {
            Some(at) if blocky => {
                self.blocks_tidy();
                let me = session::autoclips::Place { owner, param, at };
                if !self.arrange.strands.blocks.picked.contains(&me) {
                    self.blocks_pick(vec![me]);
                }
            }
            Some(at) => {
                let l = &mut self.arrange.strands;
                l.drop_marks();
                l.put(owner, &param, vec![at]);
                self.strand_say();
            }
            None => {}
        }
        Ok(Some(lies))
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! A project whose time stands still, for what is played while the song does
//! not. Every track and bus is there and in its place, with its instrument,
//! its devices, its routes and its settings, but no clip and no slot. Whatever
//! moves over time rests where it is at the cursor: tempo, meter, key, and every
//! automation curve, which is kept as one point, so that it is still a curve
//! for whatever asks which settings are moved.
use super::*;
use crate::audio::{
    automation::{self as auto, Curve, Point, Shape},
    performance,
};

/// The curves with what they say at a frame.
fn rest(all: &mut [Curve], at: u64) {
    for c in all {
        if let Some(value) = auto::value(&c.points, at) {
            c.points = vec![Point::new(0, value, Shape::Hold)];
        }
    }
}
fn rest_line(all: &mut Vec<(u64, f32)>, at: u64, stepped: bool) {
    if !all.is_empty() {
        *all = vec![(0, performance::automation(all, at, stepped))];
    }
}
impl Lane {
    fn rest(&mut self, at: u64) {
        rest(&mut self.curves, at);
        rest_line(&mut self.automation, at, self.stepped);
        rest_line(&mut self.pan_curve, at, self.stepped);
        self.strands.clips.clear();
        self.clips.clear();
        self.slots = None;
        self.sweeps.clear();
        for cell in self.rig.iter_mut().flat_map(|r| &mut r.cells) {
            cell.lane.rest(at);
        }
    }
}
impl Session {
    /// This project as it stands at a frame.
    pub fn still(&self, at: u64) -> Self {
        let mut s = self.clone();
        let here = self.section(at);
        for (t, was) in s.tracks.iter_mut().zip(&self.tracks) {
            // The curves of the clip under the cursor come before those of the
            // track.
            let spelled = self.spelled(was);
            let laid = spelled.laid();
            let under = laid.iter().rfind(|c| !c.silent && (c.start..c.end()).contains(&at));
            let own = under.map(|c| {
                let mut own = c.curves.clone();
                rest(&mut own, at - c.start + c.offset);
                own
            });
            t.lane.rest(at);
            t.laid = None;
            t.tape = None;
            for c in own.into_iter().flatten().filter(|c| !c.points.is_empty()) {
                match t.lane.curves.iter_mut().find(|x| x.param == c.param) {
                    Some(x) => x.points = c.points,
                    None => t.lane.curves.push(c),
                }
            }
            // It never ends.
            t.lane.clips = vec![Clip {
                start: s.rate.most() - 1,
                ..Clip::blank()
            }];
        }
        for b in &mut s.routing.buses {
            rest(&mut b.curves, at);
            b.sweeps.clear();
        }
        rest(&mut s.routing.master.curves, at);
        rest(&mut s.globals.curves, at);
        s.strands.buses.iter_mut().for_each(|(_, all)| all.clips.clear());
        s.tonal.key = self.tonal.at(at);
        s.tonal.marks.clear();
        (s.bpm, s.meter) = (here.bpm_at(at), here.meter);
        s.markers.clear();
        s.tempo = tempo::Tempo {
            under: here.under,
            ..Default::default()
        };
        s.cues.clear();
        s.cycle = None;
        s
    }
}

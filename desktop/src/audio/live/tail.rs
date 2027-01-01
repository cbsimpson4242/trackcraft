// SPDX-License-Identifier: GPL-3.0-or-later
//! What happens to the mix behind its graph, on the way to the queue of the
//! device: recordings of it, the metronome, meters, the cue, the strands beside
//! it, and another rate. Whoever makes the last of the mix has this, which is
//! the thread that mixes ahead or, while something is played live, the callback
//! of the device. It goes from the one to the other as it is, so that nothing
//! that rings in a filter is lost.
use crate::audio::{
    click, io::desk::Strands, levels, load, phones, resample::Resampler, routing, takes, Frame, Graph,
    BLOCK,
};
use crate::session::{launcher::road::Gauge, Rate};
use rtrb::Producer;
use std::sync::{
    atomic::{AtomicU32, Ordering::Relaxed},
    Arc,
};

/// Whoever listens to single tracks and buses.
pub(in crate::audio) struct Ears {
    /// The rate of the mix.
    pub own: Rate,
    /// How its frames go together with those of the project.
    pub gauge: Gauge,
    pub taps: Vec<takes::Tap>,
    pub peaks: Arc<[AtomicU32]>,
    pub routes: Arc<routing::Meters>,
    pub levels: levels::Tap,
    /// Performance frame of the next one that is handed on, as the engine
    /// counts.
    pub made: u64,
}
impl Ears {
    /// The next `n` frames of everything that a graph plays. What another graph
    /// plays is left alone.
    fn strips(&mut self, graph: &mut Graph, n: usize) {
        for (i, peak) in self.peaks.iter().enumerate() {
            peak.fetch_max(graph.track_peak(i).to_bits(), Relaxed);
        }
        self.routes.publish(graph.router.as_ref(), self.own, n);
        let out = &self.levels.out;
        let router = graph.router.as_ref();
        let here = |i| router.is_none_or(|r| !r.away(i));
        out.within.hear(&mut graph.sources, n, self.own, here);
    }
    /// The same for a graph whose mix goes on to another one.
    pub fn aside(&mut self, graph: &mut Graph, n: usize) {
        let none = [[0.; 2]; BLOCK];
        let at = (self.gauge.back(self.made), self.made);
        for tap in &mut self.taps {
            tap.hear(graph, at, &none[..n]);
        }
        if n > 0 {
            self.strips(graph, n);
            self.levels.strips(&graph.mixer, graph.router.as_ref(), n);
        }
        self.made += n as u64;
    }
}

pub(in crate::audio) struct Tail {
    pub tx: Producer<Frame>,
    pub convert: Option<Resampler>,
    pub strands: Strands,
    pub click: click::Click,
    pub heard: phones::Phones,
    pub mix: Option<takes::Tap>,
    pub ears: Ears,
    /// How long the live part takes.
    pub hand: load::Hand,
}
impl Tail {
    /// A part of the count-in. The song stands still, but hardware may have
    /// begun.
    pub fn count(&mut self, graph: &mut Graph, buf: &mut [Frame]) {
        self.heard.count(graph, buf);
        self.strands.gather(graph, true, &self.heard, buf.len());
    }
    /// The same over what is played in the meantime by another graph, which is in
    /// `own`.
    pub fn lead_in(
        &mut self,
        next: &mut Graph,
        graph: &mut Graph,
        own: &[Frame],
        buf: &mut [Frame],
    ) {
        for (x, y) in buf.iter_mut().zip(own) {
            *x = [x[0] + y[0], x[1] + y[1]];
        }
        self.ears.strips(graph, buf.len());
        self.ears.levels.strips(&graph.mixer, graph.router.as_ref(), buf.len());
        self.heard.count(graph, buf);
        self.strands.gather(next, true, &self.heard, buf.len());
        self.strands.gather_more(graph, false, buf.len());
    }
    /// A part of the mix, which comes out of here as it is heard.
    pub fn hear(&mut self, graph: &mut Graph, buf: &mut [Frame]) {
        let (made, n) = (self.ears.made, buf.len());
        let at = (self.ears.gauge.back(made), made);
        for tap in self.ears.taps.iter_mut().chain(&mut self.mix) {
            tap.hear(graph, at, buf);
        }
        self.heard.beats(&self.click, made, buf);
        if n > 0 {
            self.ears.strips(graph, n);
            let levels = &mut self.ears.levels;
            levels.hear(&graph.mixer, graph.router.as_ref(), buf);
            graph.desk.trims.hear(graph.router.as_ref(), &levels.out.types);
        }
        self.strands.fold(graph, buf);
        self.heard.finish(graph, &self.click, made, buf);
        self.ears.made += n as u64;
        // Whatever is not the mix joins here, or goes beside it.
        self.strands.gather(graph, false, &self.heard, n);
    }
    /// Put it into the queue, where there is room for a whole block.
    pub fn send(&mut self, buf: &[Frame]) {
        let Self {
            tx,
            convert,
            strands,
            ..
        } = self;
        for (i, &frame) in buf.iter().enumerate() {
            match convert {
                Some(convert) => {
                    convert.push(frame);
                    strands.push(i);
                    while let Some(frame) = convert.pull() {
                        tx.push(frame).expect("reserved block");
                        strands.pull(|x| tx.push(x).expect("reserved block"));
                    }
                }
                None => {
                    tx.push(frame).expect("reserved block");
                    strands.each(i, |x| tx.push(x).expect("reserved block"));
                }
            }
        }
    }
    /// The next frame of what the filter still holds of the last moments of the
    /// song, once there is room for it. False when nothing is left.
    pub fn flush(&mut self) -> bool {
        let Some(frame) = self.convert.as_mut().and_then(|c| c.flush()) else {
            return false;
        };
        let tx = &mut self.tx;
        let _ = tx.push(frame);
        self.strands.flush(|x| {
            let _ = tx.push(x);
        });
        true
    }
    /// Entries of the queue that one block takes at most.
    pub fn block(&self) -> usize {
        let long = self.convert.as_ref().map_or(BLOCK, |r| r.most(BLOCK));
        long * self.width()
    }
    /// Strands side by side, with the mix.
    pub fn width(&self) -> usize {
        1 + self.strands.len()
    }
}

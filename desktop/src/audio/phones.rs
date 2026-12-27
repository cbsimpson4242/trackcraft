// SPDX-License-Identifier: GPL-3.0-or-later
//! The way of the cue to whoever listens to it. With a pair of outputs of its
//! own it leaves the mix alone. Otherwise the two share one output, blended on
//! the way there. No export, stem or take ever passes here.
use super::*;

/// Outputs a device may have.
pub const MAX_OUTPUTS: u16 = 64;

/// Where the metronome is heard.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Beat {
    #[default]
    Main,
    Cue,
    Both,
}
impl Beat {
    pub const ALL: [Self; 3] = [Self::Main, Self::Cue, Self::Both];
    pub fn name(self) -> &'static str {
        match self {
            Self::Main => "Main",
            Self::Cue => "Cue",
            Self::Both => "Both",
        }
    }
    pub fn step(self, by: i32) -> Self {
        let at = Self::ALL.iter().position(|b| *b == self).unwrap_or(0) as i32;
        Self::ALL[(at + by).rem_euclid(3) as usize]
    }
}

/// How a playback is heard.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Setup {
    /// The cue has outputs of its own.
    pub apart: bool,
    /// All of it is only a preview, and goes where the cue goes.
    pub preview: bool,
}

/// The first of the two outputs that the cue goes to, counted from zero, if
/// the device has them.
pub fn pair(config: &AudioConfig, channels: u16) -> Option<usize> {
    // The first two belong to the mix.
    let first = config.cue.checked_sub(1)?;
    (first >= 2 && first + 2 <= channels).then_some(first as usize)
}

/// On the worker's side.
pub(super) struct Phones {
    pub setup: Setup,
    pub beat: Beat,
    pub cue: Box<[Frame; BLOCK]>,
}
impl Phones {
    pub fn new(setup: Setup) -> Self {
        Self {
            setup,
            beat: Beat::Main,
            cue: Box::new([[0.; 2]; BLOCK]),
        }
    }
    /// The beats before the song begins, which have just been written to `buf`.
    pub fn count(&mut self, graph: &Graph, buf: &mut [Frame]) {
        let cue = &mut self.cue[..buf.len()];
        match self.beat {
            Beat::Main => cue.fill([0.; 2]),
            _ => cue.copy_from_slice(buf),
        }
        if self.beat == Beat::Cue {
            buf.fill([0.; 2]);
        }
        let level = graph.desk.resting();
        self.share(buf, std::iter::repeat(level));
    }
    /// The metronome in the mix.
    pub fn beats(&self, click: &click::Click, made: u64, buf: &mut [Frame]) {
        if self.beat != Beat::Cue {
            click.add(made, buf);
        }
    }
    /// Finish a block that begins with performance frame `made`.
    pub fn finish(&mut self, graph: &Graph, click: &click::Click, made: u64, buf: &mut [Frame]) {
        let cue = &mut self.cue[..buf.len()];
        if self.setup.preview {
            cue.copy_from_slice(buf);
            buf.fill([0.; 2]);
        } else {
            cue.copy_from_slice(&graph.cue[..buf.len()]);
            if self.beat != Beat::Main {
                click.add(made, cue);
            }
        }
        self.share(buf, graph.desk.levels(graph.lead()));
    }
    fn share(&mut self, buf: &mut [Frame], levels: impl Iterator<Item = (f32, [f32; 2])>) {
        let frames = buf.iter_mut().zip(self.cue.iter_mut());
        for ((mix, cue), (level, [main, own])) in frames.zip(levels) {
            for (mix, cue) in mix.iter_mut().zip(cue) {
                *cue *= level;
                if !self.setup.apart {
                    // A preview is all there is, wherever the blend stands.
                    let own = if self.setup.preview { 1. } else { own };
                    *mix = *mix * main + *cue * own;
                }
            }
        }
    }
}

/// On the side of the device: the cue, in step with the mix.
pub(super) struct Second {
    pub rx: Consumer<Frame>,
    pub convert: Option<Resampler>,
    /// Moves on just as the mix does.
    pub steer: steer::Steer,
    /// The first of its outputs.
    pub at: usize,
}
impl Second {
    /// The frame that goes with the one that `mix` has just given at this
    /// speed. The worker hands the cue on first, so it is there by then.
    pub fn next(&mut self, speed: f64, mix: &steer::Steer) -> Frame {
        if self.convert.is_none() {
            let frame = self.steer.along(mix, speed, &mut self.rx);
            return frame.map_or([0.; 2], |x| x.0);
        }
        next(&mut self.rx, &mut self.convert).unwrap_or([0.; 2])
    }
}
pub(super) fn next(rx: &mut Consumer<Frame>, convert: &mut Option<Resampler>) -> Option<Frame> {
    let Some(convert) = convert else {
        return rx.pop().ok();
    };
    loop {
        if let Some(frame) = convert.pull() {
            return Some(frame);
        }
        convert.push(rx.pop().ok()?);
    }
}
/// The worker's end of a queue to the device, at the device's rate.
pub(super) struct Line {
    pub tx: Producer<Frame>,
    pub convert: Option<Resampler>,
}
impl Line {
    pub fn push(&mut self, frames: &[Frame]) {
        let Some(convert) = &mut self.convert else {
            for &frame in frames {
                self.tx.push(frame).expect("reserved block");
            }
            return;
        };
        for &frame in frames {
            convert.push(frame);
            while let Some(frame) = convert.pull() {
                self.tx.push(frame).expect("reserved block");
            }
        }
    }
    /// The filter still holds the last moments of the song.
    pub fn flush(&mut self) {
        while let Some(frame) = self.convert.as_mut().and_then(Resampler::flush) {
            while self.tx.is_full() && !self.tx.is_abandoned() {
                thread::sleep(Duration::from_millis(1));
            }
            let _ = self.tx.push(frame);
        }
    }
}

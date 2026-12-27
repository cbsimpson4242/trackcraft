// SPDX-License-Identifier: GPL-3.0-or-later
//! What the cue is made of on its way to whoever listens to it. Where it is
//! heard is up to `io::wiring`: on the outputs that the user chose for whatever
//! is heard ahead of the mix. Those may be the ones where the mix is heard, and
//! then the two are blended there. No export, stem or take ever passes here.
use super::*;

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
    /// The cue goes to the device beside the mix. Otherwise there is one stereo
    /// output, and the cue is blended into the mix ahead of it.
    pub apart: bool,
    /// All of it is only a preview, and goes where the cue goes.
    pub preview: bool,
}

/// The cue on the mixing thread.
pub(super) struct Phones {
    pub setup: Setup,
    pub beat: Beat,
    /// What is cued, at the level of the cue.
    pub cue: Box<[Frame; BLOCK]>,
    /// What has to be added where the cue meets the mix, so that both are there
    /// as the blend says. Exactly nothing while it stands in the middle.
    pub blend: Box<[Frame; BLOCK]>,
}
impl Phones {
    pub fn new(setup: Setup) -> Self {
        let silence = || Box::new([[0.; 2]; BLOCK]);
        Self {
            setup,
            beat: Beat::Main,
            cue: silence(),
            blend: silence(),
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
        let own = self.cue.iter_mut().zip(self.blend.iter_mut());
        let frames = buf.iter_mut().zip(own);
        for ((mix, (cue, blend)), (level, [main, own])) in frames.zip(levels) {
            for ((mix, cue), blend) in mix.iter_mut().zip(cue).zip(blend) {
                *cue *= level;
                if self.setup.preview {
                    // A preview is all there is, wherever the blend stands. On
                    // outputs of its own it is heard there and nowhere else.
                    *blend = 0.;
                    if !self.setup.apart {
                        *mix += *cue;
                    }
                } else if self.setup.apart {
                    *blend = *mix * (main - 1.) + *cue * (own - 1.);
                } else {
                    *mix = *mix * main + *cue * own;
                }
            }
        }
    }
}

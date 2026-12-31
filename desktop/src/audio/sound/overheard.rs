// SPDX-License-Identifier: GPL-3.0-or-later
//! The key of a device on show: how loud it is, and the key itself in place of
//! what the device plays for as long as somebody wants to hear it. It belongs
//! to the running program, so it is never saved and never in an export.
use crate::session::Rate;
use std::sync::{
    atomic::{AtomicBool, AtomicU32, Ordering::Relaxed},
    Arc,
};

/// Stands for the instrument of a chain where a device is meant otherwise.
pub const INSTRUMENT: u16 = u16::MAX - 1;
/// The first of its note effects. The others are below it.
pub const PLAYER: u16 = u16::MAX - 2;
/// Frames from the device to its key and back, at the rate of files.
const FADE: usize = 512;

/// The end that the screen holds.
#[derive(Default)]
pub struct Keyhole {
    /// Which side input, for a plug-in.
    side: u8,
    peak: AtomicU32,
    hear: AtomicBool,
    /// How much of it is heard by now, for a graph that takes the place of
    /// another one.
    share: AtomicU32,
}
#[allow(dead_code)] // Classic does not show it.
impl Keyhole {
    pub fn new(side: usize) -> Self {
        Self {
            side: side.min(255) as u8,
            ..Self::default()
        }
    }
    /// The loudest that came by since the last look.
    pub fn peak(&self) -> f32 {
        f32::from_bits(self.peak.swap(0, Relaxed))
    }
    pub fn hear(&self, on: bool) {
        self.hear.store(on, Relaxed);
    }
    pub fn hears(&self) -> bool {
        self.hear.load(Relaxed)
    }
}

/// The end in the engine. One that is no longer looked at fades out first.
pub(in crate::audio) struct Over {
    of: Arc<Keyhole>,
    gone: bool,
    share: f32,
}
impl Over {
    /// Look at what was found for a device, or no longer at anything.
    pub fn look(now: &mut Option<Self>, found: Option<&Arc<Keyhole>>) {
        match (now.as_mut(), found) {
            (Some(o), Some(of)) => (o.of, o.gone) = (of.clone(), false),
            (Some(o), None) if o.share > 0. => o.gone = true,
            (_, None) => *now = None,
            (None, Some(of)) => {
                *now = Some(Self {
                    of: of.clone(),
                    gone: false,
                    share: f32::from_bits(of.share.load(Relaxed)),
                });
            }
        }
    }
    pub fn side(&self) -> usize {
        self.of.side.into()
    }
    /// How much of what comes out is the key by now.
    pub fn share(&self) -> f32 {
        self.share
    }
    /// The next frames of a device, with its key for each of them.
    pub fn run(&mut self, rate: Rate, buf: &mut [f32], key: impl Fn(usize) -> [f32; 2]) {
        let most = 1. / rate.of(FADE) as f32;
        let to = if self.of.hears() && !self.gone { 1. } else { 0. };
        let mut peak = f32::from_bits(self.of.peak.load(Relaxed));
        for (i, f) in buf.chunks_exact_mut(2).enumerate() {
            let key = key(i).map(|x| if x.is_finite() { x } else { 0. });
            peak = peak.max(key[0].abs()).max(key[1].abs());
            if self.share != to {
                let step = (to - self.share).clamp(-most, most);
                self.share = (self.share + step).clamp(0., 1.);
            }
            if self.share > 0. {
                for (y, x) in f.iter_mut().zip(key) {
                    *y += (x - *y) * self.share;
                }
            }
        }
        self.of.peak.store(peak.to_bits(), Relaxed);
        self.of.share.store(self.share.to_bits(), Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_faded_in_and_out_and_its_peak_is_told_once() {
        let of = Arc::new(Keyhole::new(2));
        let mut now = None;
        Over::look(&mut now, Some(&of));
        let play = |now: &mut Option<Over>| {
            let mut buf = vec![0.25; 2048];
            now.as_mut().unwrap().run(Rate::FILE, &mut buf, |_| [-0.5, 0.75]);
            buf
        };
        // Only looked at: nothing changes.
        assert_eq!(play(&mut now), vec![0.25; 2048]);
        assert_eq!((of.peak(), of.peak()), (0.75, 0.));
        assert_eq!(now.as_ref().unwrap().side(), 2);
        of.hear(true);
        let up = play(&mut now);
        assert_eq!(up[2046..], [-0.5, 0.75]);
        let steps = up.chunks(2).zip(up.chunks(2).skip(1));
        assert!(steps.clone().all(|(a, b)| (a[1] - b[1]).abs() < 0.002));
        // Whoever goes away while it is heard leaves without a click.
        Over::look(&mut now, None);
        let down = play(&mut now);
        assert!((down[1] - 0.75).abs() < 0.002);
        assert_eq!(down[2046..], [0.25; 2]);
        Over::look(&mut now, None);
        assert!(now.is_none());
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! Where clips of audio come into a track.
//!
//! On a track without notes a clip of audio is what the track plays, and goes
//! through everything it has. On a track with notes such clips are laid by
//! themselves and added behind whatever plays the notes: the instrument of the
//! program, a plug-in, a container, hardware's silence, or a patch that does
//! not listen to the sound of its track. From there on it is one signal, so the
//! envelope of the track, its devices and its strip treat both alike. The notes,
//! with their effects and everything that runs per voice, know nothing of it.
//!
//! A clip that a bounce made with the devices in it has been through them. It
//! comes in behind all of them, on a track of either kind, ahead of the
//! dynamics, the pan and the fader.
//!
//! Both wait as long as the sound does that they are added to, so they are on
//! time wherever the notes are.
use super::{sound::Wait, BLOCK};
use crate::session::Clip;

/// Which way a clip takes into its track.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Entry {
    /// What the track plays: the audio of a track without notes, or notes that
    /// are written.
    Main,
    /// Behind what plays the notes.
    Beside,
    /// Behind the devices.
    Past,
}
impl Entry {
    pub fn of(c: &Clip) -> Self {
        match (c.past, c.audio) {
            (true, _) => Self::Past,
            (_, true) => Self::Beside,
            _ => Self::Main,
        }
    }
}

type Pcm = Box<[f32; BLOCK * 2]>;

/// Clips on one of the ways that are not the main one.
pub(super) struct Way {
    wait: Wait,
    pcm: Pcm,
    /// Something was laid since `begin`.
    laid: bool,
    /// Frames since then that only had silence in them.
    quiet: usize,
}
impl Way {
    fn new() -> Self {
        Self {
            wait: Wait::default(),
            pcm: Box::new([0.; BLOCK * 2]),
            laid: false,
            quiet: usize::MAX,
        }
    }
    fn late(&mut self, frames: usize) {
        if self.wait.frames() != frames {
            self.wait = Wait::new(frames);
            self.quiet = usize::MAX;
        }
    }
    fn begin(&mut self, len: usize) {
        self.pcm[..len].fill(0.);
        self.laid = false;
    }
    /// Room for clips, from a sample of this stretch on.
    pub fn part(&mut self, range: std::ops::Range<usize>) -> &mut [f32] {
        self.laid = true;
        &mut self.pcm[range]
    }
    /// What comes out for a stretch, or None as long as that is silence.
    fn end(&mut self, len: usize) -> Option<&[f32]> {
        if self.laid {
            self.quiet = 0;
        } else if self.quiet >= self.wait.frames() {
            return None;
        } else {
            self.quiet += len / 2;
        }
        self.wait.run(&mut self.pcm[..len]);
        Some(&self.pcm[..len])
    }
}

/// The clips of audio that do not come in at the front of their track.
pub(super) struct Aside {
    pub beside: Way,
    pub past: Way,
    /// What comes in behind the devices in the frames that the mixer has asked
    /// for, which may be fewer than are run through the devices.
    out: Pcm,
    part: usize,
    sounds: bool,
}
impl Aside {
    pub fn new() -> Self {
        Self {
            beside: Way::new(),
            past: Way::new(),
            out: Box::new([0.; BLOCK * 2]),
            part: 0,
            sounds: false,
        }
    }
    /// How late the notes are where the one comes in, and the whole track where
    /// the other one does.
    pub fn late(&mut self, beside: usize, past: usize) {
        self.beside.late(beside);
        self.past.late(past);
    }
    /// Before the mixer asks for so many samples.
    pub fn ask(&mut self, len: usize) {
        self.part = len;
        if std::mem::take(&mut self.sounds) {
            self.out.fill(0.);
        }
    }
    /// Before clips are laid for a stretch.
    pub fn begin(&mut self, len: usize) {
        self.beside.begin(len);
        self.past.begin(len);
    }
    /// Add what comes in behind the instrument.
    pub fn join(&mut self, dst: &mut [f32]) {
        if let Some(own) = self.beside.end(dst.len()) {
            add(dst, own);
        }
    }
    /// Keep what comes in behind the devices until they are through, and return
    /// it for the stretch.
    pub fn keep(&mut self, len: usize) -> Option<&[f32]> {
        let own = self.past.end(len);
        let all = &mut self.out[..self.part];
        // Only the last frames are asked for. A run-up is for the waits.
        let n = len.min(all.len());
        if own.is_some() || self.sounds {
            all.copy_within(n.., 0);
            let from = all.len() - n;
            match own {
                Some(own) => all[from..].copy_from_slice(&own[len - n..]),
                None => all[from..].fill(0.),
            }
            self.sounds = true;
        }
        own
    }
    /// Add what was kept to what the devices made of the rest.
    pub fn finish(&mut self, dst: &mut [f32]) {
        if self.sounds {
            add(dst, &self.out[..dst.len()]);
        }
    }
}
fn add(dst: &mut [f32], own: &[f32]) {
    dst.iter_mut().zip(own).for_each(|(y, x)| *y += x);
}

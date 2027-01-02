// SPDX-License-Identifier: GPL-3.0-or-later
//! A key that went through devices before the strip goes by it.
//!
//! The device Channel key stands in the chain of a channel and has the key of
//! that channel go through what is in it; see `sound/keyed.rs`. What comes out
//! is brought here, in step with the sound of the channel, and the dynamics of
//! the strip measure it in place of the key itself. Both are heard in the same
//! block, so a track squeezes its sound before its fader and need not wait for
//! another node again.
use super::{align::Waits, Desk, Node, Spans, BLOCK};
use crate::audio::{Raw, Source};

/// What a strip gets from the device: the key, and how far that is heard in
/// place of the channel.
pub(super) struct Given {
    key: Box<[f32]>,
    share: Box<[f32]>,
    /// For a track, whose sound is squeezed while it is taken in.
    desk: Option<Box<Desk>>,
}
impl Given {
    pub fn new(track: bool) -> Self {
        let room = || vec![0.; BLOCK * 2].into();
        Self {
            key: room(),
            share: room(),
            desk: track.then(|| Box::new(Desk::new())),
        }
    }
    pub fn take(&mut self, [key, share]: [&[f32]; 2]) {
        self.key[..key.len()].copy_from_slice(key);
        self.share[..share.len()].copy_from_slice(share);
    }
    /// The same for a bus, where both are still to wait for what is behind the
    /// device.
    pub fn take_in(&mut self, from: Option<[&[f32]; 2]>, waits: &mut Waits, frames: usize) {
        let own = [&mut self.key, &mut self.share];
        match from {
            Some(from) => own.into_iter().zip(from).for_each(|(y, x)| y[..x.len()].copy_from_slice(x)),
            None => own.into_iter().for_each(|y| y.fill(0.)),
        }
        waits.given[0].run(&mut self.key[..frames * 2]);
        waits.given[1].run(&mut self.share[..frames * 2]);
    }
    pub fn key(&self) -> &[f32] {
        &self.key
    }
    /// Lead over to the key, where that is asked for.
    pub fn show(&self, sound: &mut [f32]) {
        for ((y, k), share) in sound.iter_mut().zip(&*self.key).zip(&*self.share) {
            if *share != 0. {
                *y += (k - *y) * share;
            }
        }
    }
    /// What else the channel sends is not heard meanwhile.
    pub fn hide(&self, sound: &mut [f32]) {
        let pairs = sound.iter_mut().zip(&*self.share);
        pairs.for_each(|(y, share)| *y *= 1. - share);
    }
}
impl Node {
    pub(super) fn load_given(&mut self, given: [&[f32]; 2]) {
        if let Some(own) = &mut self.given {
            own.take(given);
        }
    }
    /// The dynamics of a track that has its key already.
    pub(super) fn squeeze(&mut self, spans: Spans<'_>, frames: usize) {
        let desk = self.given.as_mut().and_then(|g| g.desk.take());
        let Some(mut desk) = desk else { return };
        let none = [0.; BLOCK * 2];
        self.detect(&none, spans, frames, &mut desk);
        let gains = &desk.gains[..frames];
        if let Some(kept) = &mut self.gains {
            kept[..frames].copy_from_slice(gains);
        }
        for x in std::iter::once(&mut self.pre).chain(&mut self.spouts) {
            for (f, g) in x.chunks_exact_mut(2).zip(gains) {
                f[0] *= g;
                f[1] *= g;
            }
        }
        if let Some(own) = &mut self.given {
            own.show(&mut self.pre[..frames * 2]);
            self.spouts.iter_mut().for_each(|x| own.hide(&mut x[..frames * 2]));
            own.desk = Some(desk);
        }
    }
}
impl Source {
    /// Keep what the device gives in step with what the strip gets, if the strip
    /// has a key at all.
    pub(super) fn give_key(&mut self) {
        let behind = self.rack.strip_key().map(|l| l + self.behind());
        self.given_key = behind.map(|late| Box::new([Raw::new(late), Raw::new(late)]));
    }
}

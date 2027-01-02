// SPDX-License-Identifier: GPL-3.0-or-later
//! One pad of a drum machine as an instrument of its own.
use super::{
    drums::{place, CHOKING, FIRST, PAD_SIZE, SOLO},
    Kind, Patch, MUTE,
};

/// Key that plays a chain which stands for a pad.
const KEY: f32 = 60.;
/// Where level and place of a pad are.
const GAIN: usize = 7;
const PAN: usize = 8;
const _: () = assert!(CHOKING == PAN + 1 && FIRST > CHOKING);

impl Patch {
    /// A drum machine that has this pad alone, on the key that a chain of a pad
    /// is played by. What still counts for a pad with a chain stays behind:
    /// level, pan, choke group, mute and solo. None for an empty pad.
    pub fn lone_pad(&self, pad: usize) -> Option<Self> {
        if self.kind != Kind::Drums {
            return None;
        }
        // It goes into the project.
        let name = crate::lang::plainly(|| self.pad_name(pad))?;
        let mut out = Self::new(Kind::Drums);
        out.set("kit.base", KEY);
        let left = [GAIN, PAN, CHOKING, MUTE, SOLO];
        for k in (0..PAD_SIZE).filter(|k| !left.contains(k)) {
            out.put(place(0, k), self.at(place(pad, k)));
        }
        if let Some(own) = self.pads.get(pad) {
            *out.pad_mut(0) = own.clone();
            out.pad_mut(0).off = false;
        }
        out.name = name;
        Some(out)
    }
}

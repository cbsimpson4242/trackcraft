// SPDX-License-Identifier: GPL-3.0-or-later
//! Fingers and pens, from raw contacts to gestures. Nothing in here knows the
//! project or draws anything, and time comes from outside, so that a list of
//! contacts always gives the same gestures.
//!
//! `contacts.rs` says what one contact is and how large a millimetre is,
//! `gestures.rs` turns contacts into taps, long presses, drags, pans, pinches
//! and holds, `inertia.rs` lets a view run on after a flick, and `pen.rs` has
//! what a pen can tell beyond its place. `feed.rs` reads the events of the
//! windowing library, and `replay.rs` plays a recorded list for developers.
//! What the gestures do is in `studio/touch.rs`.
#[path = "touch/contacts.rs"]
pub mod contacts;
#[path = "touch/feed.rs"]
pub mod feed;
#[path = "touch/gestures.rs"]
pub mod gestures;
#[path = "touch/inertia.rs"]
pub mod inertia;
#[path = "touch/pen.rs"]
pub mod pen;
#[path = "touch/replay.rs"]
pub mod replay;
#[path = "touch/room.rs"]
pub mod room;
#[cfg(test)]
#[path = "touch/tests.rs"]
mod tests;

pub use contacts::{Contact, Density, Id, Kind, Phase};
pub use gestures::{Claim, Gesture, Gestures};

// SPDX-License-Identifier: GPL-3.0-or-later
//! Native TrackCraft engine. Only the prepared mixer and frame transport
//! belong on the audio path. Project loading, devices and rendering perform I/O.

pub mod audio_io;
pub mod dsp;
pub mod ear;
/// The same file as in the editors, for the same bits.
#[allow(dead_code)] // The engine does without some.
#[path = "../../desktop/src/audio/exact/mod.rs"]
pub mod exact;
mod jack;
pub use jack::list_ports as list_jack_ports;
pub mod media;
pub mod mixer;
pub mod project;
pub mod render;
pub mod room;
pub mod server;
pub mod sinks;
pub mod transport;
pub mod util;

#[cfg(test)]
mod tests;

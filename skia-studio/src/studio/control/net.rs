// SPDX-License-Identifier: GPL-3.0-or-later
//! Network control with Open Sound Control. `osc` knows the bytes, `server`
//! has the thread that listens, and `host` knows what an address means.
//!
//! Nothing that arrives can name a file or start a program: a message reaches
//! what `places` has, and of the commands only those that `host::allowed` lets
//! through.
#[path = "net/gear.rs"]
mod gear;
pub use gear::connector;
#[path = "net/host.rs"]
pub mod host;
#[path = "net/osc.rs"]
pub mod osc;
#[path = "net/server.rs"]
pub mod server;
#[cfg(test)]
#[path = "net/tests.rs"]
mod tests;

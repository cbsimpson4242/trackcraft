// SPDX-License-Identifier: GPL-3.0-or-later
//! Where a graph says which clips it has launched.
use crate::audio::deck::Launch;
use rtrb::Producer;
use std::{
    cell::UnsafeCell,
    sync::{mpsc::Sender, Arc},
};

#[derive(Clone)]
pub(in crate::audio) enum Report {
    /// To the thread that mixes, by any of those that help it.
    Mix(Sender<Launch>),
    /// Out of the callback of the device.
    Live(Arc<Alone>),
}
impl Report {
    pub fn send(&self, e: &Launch) {
        match self {
            Self::Mix(tx) => drop(tx.send(e.clone())),
            Self::Live(tx) => tx.push(e.clone()),
        }
    }
    pub fn live(tx: Producer<Launch>) -> Self {
        Self::Live(Arc::new(Alone(UnsafeCell::new(tx))))
    }
}
impl From<&Sender<Launch>> for Report {
    fn from(tx: &Sender<Launch>) -> Self {
        Self::Mix(tx.clone())
    }
}
impl From<&Report> for Report {
    fn from(tx: &Report) -> Self {
        tx.clone()
    }
}
/// The end of a queue that all tracks of a live part share. One thread at a
/// time has that part, with everything in it: whoever makes it hands it over to
/// the callback, and the callback does all of its work by itself.
pub(in crate::audio) struct Alone(UnsafeCell<Producer<Launch>>);
// SAFETY: see above. The graph that holds all copies goes from one thread to
// another as a whole, and a live part has no threads that help it.
unsafe impl Send for Alone {}
// SAFETY: as above.
unsafe impl Sync for Alone {}
impl Alone {
    fn push(&self, e: Launch) {
        // SAFETY: nobody else has a reference, as the one thread that has the
        // graph is here, and this function does not call itself.
        let tx = unsafe { &mut *self.0.get() };
        let _ = tx.push(e);
    }
}

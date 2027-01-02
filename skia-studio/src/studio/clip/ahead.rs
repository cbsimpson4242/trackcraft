// SPDX-License-Identifier: GPL-3.0-or-later
//! Clips that follow the tempo are listened to beside the program, as soon as
//! they are there. So their hits are known when the tempo changes, and the
//! change is heard at once.
use super::*;

#[derive(Default)]
pub(super) struct Ahead {
    /// The state of the project that was looked at last.
    seen: Option<u64>,
    running: Option<(JoinHandle<()>, Arc<Progress>)>,
}
impl Drop for Ahead {
    fn drop(&mut self) {
        if let Some((handle, progress)) = self.running.take() {
            progress.cancel();
            let _ = handle.join();
        }
    }
}
impl Studio {
    pub(super) fn wave_foresee(&mut self) {
        let ahead = &mut self.wave.ahead;
        if let Some((handle, _)) = ahead.running.take_if(|r| r.0.is_finished()) {
            // What could not be read is asked for again by whoever needs it.
            let _ = handle.join();
        }
        if ahead.running.is_some() || ahead.seen == Some(self.now.id) {
            return;
        }
        ahead.seen = Some(self.now.id);
        if self.now.session.followers() == 0 {
            return;
        }
        let (song, progress) = (self.now.session.clone(), Arc::new(Progress::default()));
        let shared = progress.clone();
        let work = move || {
            session::stretch::yield_to_others();
            drop(song.foresee(&shared));
        };
        let named = std::thread::Builder::new().name("clip hits".into());
        if let Ok(handle) = named.spawn(work) {
            ahead.running = Some((handle, progress));
        }
    }
}

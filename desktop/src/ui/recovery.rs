// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

pub(super) struct Recovery {
    next: Instant,
    saved: Option<u64>,
    exists: bool,
    path: PathBuf,
    worker: Option<JoinHandle<Result<()>>>,
}

fn folder() -> PathBuf {
    home().join("Music/TrackCraft/Recovery")
}

impl Default for Recovery {
    fn default() -> Self {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        Self {
            next: Instant::now() + Duration::from_secs(30),
            saved: None,
            exists: false,
            path: folder().join(format!("Recovery-{stamp}.tcs")),
            worker: None,
        }
    }
}

impl Studio {
    pub(super) fn poll_recovery(&mut self, ctx: &Context) {
        if let Some(worker) = &self.recovery.worker {
            if !worker.is_finished() {
                ctx.request_repaint_after(Duration::from_secs(1));
                return;
            }
            let result = self
                .recovery
                .worker
                .take()
                .unwrap()
                .join()
                .unwrap_or_else(|_| Err(anyhow::anyhow!("Recovery worker failed")));
            if let Err(e) = result {
                self.recovery.saved = None;
                self.fail(format!("Recovery copy failed • {e}"));
            } else {
                self.recovery.exists = true;
            }
            self.recovery.next = Instant::now() + Duration::from_secs(30);
        }
        if !self.dirty
            || self.session.tracks.is_empty()
            || self.recovery.saved == Some(self.revision)
        {
            return;
        }
        if self.gesture || self.recording.is_some() || self.task.is_some() {
            ctx.request_repaint_after(Duration::from_secs(1));
            return;
        }
        if self.recovery.next > Instant::now() {
            ctx.request_repaint_after(self.recovery.next.saturating_duration_since(Instant::now()));
            return;
        }
        let snapshot = self.session.clone();
        let path = self.recovery.path.clone();
        self.recovery.saved = Some(self.revision);
        let replace = self.recovery.exists;
        self.recovery.worker = Some(std::thread::spawn(move || {
            std::fs::create_dir_all(path.parent().unwrap())?;
            snapshot.save(&path, replace)
        }));
    }
    pub(super) fn opened_path(&mut self, path: Option<PathBuf>) {
        self.recovery = Recovery::default();
        let recovered = path.as_ref().is_some_and(|p| p.starts_with(folder()));
        self.path = path.filter(|_| !recovered);
        self.dirty = recovered;
        if recovered {
            self.message("Recovered copy • Save As to keep your edits");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recovery_is_atomic_and_keeps_the_working_document_dirty() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let ctx = Context::default();
        let mut app = Studio::new(&ctx, None);
        app.session
            .tracks
            .push(session::pattern(120, vec![(0, 60, 127)])?);
        app.dirty = true;
        let path = temp.path().join("copy.tcs");
        app.recovery.path = path.clone();
        for gain in [0.7, 0.3] {
            app.revision += 1;
            app.session.master = gain;
            app.recovery.next = Instant::now();
            app.poll_recovery(&ctx);
            while !app.recovery.worker.as_ref().unwrap().is_finished() {
                std::thread::sleep(Duration::from_millis(2));
            }
            app.poll_recovery(&ctx);
            assert!(app.dirty && app.path.is_none());
            assert_eq!(Session::open(&path)?.master, gain);
        }
        app.opened_path(Some(folder().join("saved.tcs")));
        assert!(app.dirty && app.path.is_none());
        Ok(())
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! When the windows are drawn for what comes from outside.
//!
//! An open port, a script or the network may bring something at any moment, so
//! the program looks after them many times a second (`attends`). That alone
//! is nothing to draw. Only what came, or what the program did by itself, is,
//! and then for a little longer, until whatever it set going has come to rest.
use super::*;

/// How often the program looks while something may come, in milliseconds.
pub const OFTEN: u32 = 16;
/// How long the windows are drawn after the last time.
const SEEN: Duration = Duration::from_millis(300);

/// The last time that something came or changed.
#[derive(Default)]
pub struct Stir(Option<Instant>);
impl Stir {
    fn lasts(&self, now: Instant) -> bool {
        self.0.is_some_and(|at| now.saturating_duration_since(at) < SEEN)
    }
}

impl Studio {
    /// Something came from outside that a window may show.
    pub(in crate::studio) fn stirs(&mut self) {
        self.control.stir.0 = Some(Instant::now());
    }
    pub(in crate::studio) fn stirred(&self) -> bool {
        self.control.stir.lasts(Instant::now())
    }
    /// Something may come at any moment, and has to be looked for.
    pub fn attends(&self) -> bool {
        let c = &self.control;
        c.ports.active() || c.stations.busy() || c.net.busy()
    }
    /// The pages of scripts and of the network tell what passes, as it does.
    pub(in crate::studio) fn attends_on_show(&self) -> bool {
        let c = &self.control;
        c.page.open.is_some() && (c.stations.busy() || c.net.busy())
    }
    /// A clock that leads sends all the time. Only the page about it shows that.
    pub(in crate::studio) fn beats_stir(&mut self, beats: &[(Instant, session::Beat)]) {
        use session::Beat::{Quarter, Tick};
        let more = beats.iter().any(|b| !matches!(b.1, Tick | Quarter(_)));
        if more || self.sync.open && !beats.is_empty() {
            self.stirs();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{super::tests::Rig, *};
    use crate::audio::tests::wait;

    /// Look as the program does while nothing happens, until nothing is drawn.
    fn rests(r: &mut Rig, after: &str) {
        wait(after, || {
            r.tick().unwrap();
            !r.animating()
        });
    }
    /// An open port is looked after all the time, and the windows are drawn for
    /// what comes from it and not for its being there.
    #[test]
    fn a_port_in_use_is_drawn_for_only_when_something_comes() -> Result<()> {
        let mut r = Rig::new(Studio::new(None)?, &[("dev", "Device")])?;
        assert!(!r.attends());
        let setup = r.control.ports.setup_mut("dev");
        (setup.roles.notes, setup.roles.clock_in) = (true, true);
        r.tick()?;
        assert!(r.status.contains("connected"), "{}", r.status);
        assert!(r.animating() && r.attends(), "nobody would see that");
        rests(&mut r, "it is drawn for a port alone");
        for _ in 0..50 {
            r.tick()?;
            assert!(r.attends() && !r.animating());
        }
        // A key that goes down, a knob and a device that starts the song.
        for bytes in [&[0x90, 60, 100][..], &[0x80, 60, 0], &[0xb0, 20, 64], &[0xfc]] {
            r.send(bytes)?;
            assert!(r.animating(), "{bytes:x?} is not drawn");
            rests(&mut r, "it goes on being drawn");
        }
        // A clock that ticks is heard, and is drawn on its own page alone.
        r.send(&[0xf8])?;
        assert!(!r.animating());
        r.perform(commands::index("go.sync"))?;
        rests(&mut r, "the page is drawn for nothing");
        r.send(&[0xf8])?;
        assert!(r.animating());
        // Nothing that the program says by itself waits for the next key.
        rests(&mut r, "the tick of a clock is drawn for ever");
        r.desk.unplug("dev");
        wait("nobody saw it go", || !r.control.ports.reads("dev"));
        r.control.ports.refresh();
        r.tick()?;
        assert!(r.status.contains("disconnected"), "{}", r.status);
        assert!(r.animating() && !r.attends());
        Ok(())
    }
}

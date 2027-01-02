// SPDX-License-Identifier: GPL-3.0-or-later
//! The rate at which the open project works everything out.
use super::*;
use crate::session::Rate;

impl Studio {
    /// The next of the rates that there are, and round again.
    pub(in crate::studio) fn project_rate_step(&mut self, d: i32) -> Result<()> {
        let now = self.now.session.chosen;
        let at = Rate::ALL.iter().position(|r| *r == now).unwrap_or(1) as i32;
        let next = (at + d).rem_euclid(Rate::ALL.len() as i32);
        self.project_rate(Rate::ALL[next as usize])
    }
    /// Lets the engine work at another rate, as one step to undo. A song that
    /// plays goes on from where it is.
    pub(in crate::studio) fn project_rate(&mut self, rate: Rate) -> Result<()> {
        ensure!(!self.live.running, commands::LIVE);
        ensure!(!self.capturing(), commands::TAKING);
        ensure!(!self.busy(), commands::BUSY);
        if self.now.session.chosen == rate {
            return Ok(());
        }
        self.change(|s, _, _| {
            s.run_at(rate);
            Ok(())
        })?;
        self.rate_tick();
        let mut said = told!("The project works at {rate}", rate = rate.name());
        if let Some(device) = self.converted() {
            said += &told!(", the device at {what}", what = audio::khz(device));
        }
        match self.now.session.converted() {
            0 => {}
            n => said += &counted!(n, "   •   The audio of {n} track is converted", "   •   The audio of {n} tracks is converted"),
        }
        self.status = (said + say("   •   Ctrl+Z to undo")).into();
        Ok(())
    }
    /// Converts the audio of the open project while nothing plays. Playback does
    /// that for itself.
    fn rate_warm(&mut self) {
        let key = (self.now.id, self.now.session.chosen);
        let idle = self.play.is_none() && key.1 != Rate::FILE;
        match &self.wires.warm {
            Some((of, _)) if idle && *of == key => {}
            None if !idle => {}
            _ => {
                let new = || audio::warm::Warm::new(&self.now.session, self.cursor);
                self.wires.warm = idle.then(|| (key, new()));
            }
        }
    }
    /// Whatever sounds outside of the song follows the rate of the project, also
    /// after a step back or in another tab.
    pub(in crate::studio) fn rate_tick(&mut self) {
        self.rate_warm();
        let own = self.now.session.chosen;
        self.patch.own = own;
        if std::mem::replace(&mut self.wires.near, own) != own {
            self.midi.idle_cue = None;
            if self.play.is_none() {
                self.panel.output_rate = None;
                self.wires.tried = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{bridge::Tab, studio::controls::Sheet};

    fn footer(a: &Studio) -> Option<u32> {
        a.view().converted
    }
    #[test]
    fn the_rate_of_a_project_is_one_step_and_moves_nothing() -> Result<()> {
        let mut a = Studio::new(None)?;
        a.change(|s, _, _| s.use_phrases_everywhere())?;
        let before = a.now.session.clone();
        let steps = a.undo.len();
        let mut seen = vec![];
        for _ in Rate::ALL {
            a.perform(commands::index("project.rate-up"))?;
            seen.push(a.now.session.chosen.hz());
            assert!(a.status.contains(&a.now.session.chosen.name()), "{}", a.status);
        }
        assert_eq!(seen, [88_200, 96_000, 176_400, 192_000, 44_100, 48_000]);
        assert_eq!(a.undo.len(), steps + Rate::ALL.len());
        a.perform(commands::index("project.rate-down"))?;
        assert_eq!(a.now.session.chosen.hz(), 44_100);
        // Every place in it is where it was.
        for (t, old) in a.now.session.tracks.iter().zip(&before.tracks) {
            assert_eq!(t.lane.clips, old.lane.clips);
            assert!(Arc::ptr_eq(&t.media, &old.media));
        }
        a.action(crate::bridge::Action::Undo)?;
        assert_eq!(a.now.session.chosen, Rate::FILE);
        Ok(())
    }
    #[test]
    fn a_project_at_the_usual_rate_says_nothing_of_it() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut a = Studio::new(None)?;
        let read = |a: &Studio, name: &str| -> Result<Vec<u8>> {
            let path = dir.path().join(name);
            a.now.session.save(&path, false)?;
            Ok(fs::read(&path)?)
        };
        a.change(|s, _, _| s.use_phrases_everywhere())?;
        let plain = read(&a, "plain.tcs")?;
        a.project_rate(Rate::ALL[3])?;
        let other = read(&a, "other.tcs")?;
        let says = b"\"rate\":96000";
        let told = |file: &[u8]| file.windows(says.len()).any(|w| w == says);
        assert!(!told(&plain) && told(&other));
        assert_eq!(Session::open(&dir.path().join("other.tcs"))?.chosen.hz(), 96_000);
        a.project_rate(Rate::FILE)?;
        assert!(read(&a, "back.tcs")? == plain);
        Ok(())
    }
    #[test]
    fn pages_and_the_footer_tell_the_rate() -> Result<()> {
        let mut a = Studio::new(None)?;
        a.panel.output_rate = Some(48_000);
        assert_eq!(footer(&a), None);
        a.perform(commands::index("project.page"))?;
        a.refresh_tools(800.);
        assert_eq!(a.sheet(), Some(Sheet::Project));
        let at = |a: &Studio| a.panel.tools.iter().position(|t| t.label == "Sample rate").unwrap();
        assert_eq!(a.panel.tools[at(&a)].value, "48 kHz");
        let k = at(&a);
        a.adjust(k, -1)?;
        a.refresh_tools(800.);
        assert_eq!(a.panel.tools[at(&a)].value, "44.1 kHz");
        // The device is asked anew, and does not follow in this test.
        a.panel.output_rate = Some(48_000);
        assert_eq!(footer(&a), Some(48_000));
        assert_eq!(a.device().near.hz(), 44_100);
        // The rows below the setting still open what they name.
        assert!(matches!(a.tab, Tab::Tools(_)));
        Ok(())
    }
}

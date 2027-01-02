// SPDX-License-Identifier: GPL-3.0-or-later
//! How the metronome sounds: its sounds, its level and the accents of each
//! meter, on the page about the cue. All of it belongs to the program and is
//! kept with how one listens, so a project never changes by it. The beats can be
//! written to a file of their own.
use super::*;
use crate::{
    audio::click::{Accent, Sound, Style, BEATS, LEVELS},
    bridge::Tool,
};

const CLICK: &str = "Metronome";
const ACCENTS: &str = "Accents";
/// Rows of the page ahead of these.
pub(super) const FIRST: usize = 13;

/// Which bar and which beat of it the page is about.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Bar {
    /// None is the meter at the cursor.
    meter: Option<usize>,
    beat: usize,
}

impl Studio {
    /// The meter that the accents on the page are for.
    fn click_meter(&self) -> usize {
        let here = || {
            let map = self.now.session.sections();
            session::tempo::at(&map, self.cursor).meter as usize
        };
        self.phones.bar.meter.unwrap_or_else(here).clamp(1, BEATS)
    }
    fn click_beat(&self) -> usize {
        self.phones.bar.beat.min(self.click_meter() - 1)
    }
    pub(super) fn click_rows(&self) -> Vec<Tool> {
        let style = &self.phones.style;
        let (meter, beat) = (self.click_meter(), self.click_beat());
        let usual = style.accents.usual(meter);
        let accent = style.accents.get(meter, beat);
        let level = match style.level {
            0 => "0 dB".to_string(),
            n => format!("{n:+} dB"),
        };
        let range = (LEVELS.1 - LEVELS.0) as f32;
        vec![
            tool(CLICK, "Sound", style.sound.name(), style.sound != Sound::Beep),
            tool(
                CLICK,
                "First beat",
                style.first.map_or("Same, higher", Sound::name),
                style.first.is_some(),
            ),
            Tool {
                level: (style.level - LEVELS.0) as f32 / range,
                ..tool(CLICK, "Volume", level, false)
            },
            tool(CLICK, "Click track", "New file", false),
            tool(
                ACCENTS,
                "Beats in a bar",
                match self.phones.bar.meter {
                    None => format!("{meter}, as here"),
                    Some(_) => meter.to_string(),
                },
                false,
            ),
            tool(ACCENTS, "Whole bar", style.accents.text(meter), !usual),
            tool(ACCENTS, "Beat", format!("{} of {meter}", beat + 1), false),
            tool(
                ACCENTS,
                "Its accent",
                accent.name(),
                accent != Accent::Plain,
            ),
        ]
    }
    pub(super) fn click_tool(&mut self, k: usize, d: i32) -> Result<()> {
        match k {
            0 => self.click_sound(d),
            1 => self.click_first(d),
            2 => self.click_louder(d),
            3 => self.click_export(),
            4 => {
                let name = |n: usize| arrange::count(n + 1, "beat");
                let next = choices::pick(self.click_meter() - 1, d, BEATS, name)?;
                self.phones.bar = Bar {
                    meter: Some(next + 1),
                    beat: 0,
                };
                self.status = format!(
                    "Accents of bars with {} beats   •   They count wherever a song has that meter",
                    next + 1
                );
                Ok(())
            }
            5 if d < 0 => self.click_usual(),
            5 => self.click_ask(),
            6 => {
                let (meter, beat) = (self.click_meter(), self.click_beat());
                let name = |n: usize| format!("Beat {}", n + 1);
                self.phones.bar.beat = choices::pick(beat, d, meter, name)?;
                Ok(())
            }
            _ => {
                let (meter, beat) = (self.click_meter(), self.click_beat());
                let now = self.phones.style.accents.get(meter, beat);
                let next = choices::turn(&Accent::ALL, &now, d.signum(), |a| a.name())?;
                self.click_change(|s| s.accents.set(meter, beat, next))?;
                self.status = format!(
                    "Beat {} of {meter}: {}   •   {}",
                    beat + 1,
                    next.name(),
                    self.phones.style.accents.text(meter)
                );
                Ok(())
            }
        }
    }
    /// Change how it sounds, now and from the next start on.
    fn click_change(&mut self, change: impl FnOnce(&mut Style)) -> Result<()> {
        change(&mut self.phones.style);
        self.phones.style = self.phones.style.sane();
        if let Some(p) = &self.play {
            p.click_dress(self.phones.style);
        }
        self.listening_store()
    }
    pub(super) fn click_sound(&mut self, d: i32) -> Result<()> {
        let next = choices::turn(&Sound::ALL, &self.phones.style.sound, d.signum(), |s| s.name())?;
        self.click_change(|s| s.sound = next)?;
        self.status = format!("Metronome: {}", next.name());
        Ok(())
    }
    pub(super) fn click_first(&mut self, d: i32) -> Result<()> {
        let now = self.phones.style.first;
        let next = choices::maybe(&Sound::ALL, &now, d.signum(), "Same, higher", |s| s.name())?;
        self.click_change(|s| s.first = next)?;
        self.status = match next {
            None => "The first beat has the sound of the others, but higher".into(),
            Some(sound) => format!("First beat: {}", sound.name()),
        };
        Ok(())
    }
    pub(super) fn click_louder(&mut self, d: i32) -> Result<()> {
        self.click_change(|s| s.level += d)?;
        self.status = format!("Metronome at {:+} dB", self.phones.style.level);
        Ok(())
    }
    /// The accents of the bar on the page as they are for everybody at first.
    pub(super) fn click_usual(&mut self) -> Result<()> {
        let meter = self.click_meter();
        self.click_change(|s| s.accents.reset(meter))?;
        self.status = format!("Bars of {meter}: the first beat stands out, as usual");
        Ok(())
    }
    /// Type a whole bar.
    pub(super) fn click_ask(&mut self) -> Result<()> {
        let meter = self.click_meter();
        self.enter(
            entry::What::Accents(meter),
            &format!("Accents of a bar with {meter} beats"),
            self.phones.style.accents.text(meter),
            "1 first sound, + strong, . plain, - silent. Leave it empty for the usual ones",
        );
        Ok(())
    }
    pub(super) fn click_typed(&mut self, meter: usize, text: &str) -> Result<()> {
        if text.trim().is_empty() {
            self.phones.bar.meter = Some(meter);
            return self.click_usual();
        }
        let mut accents = self.phones.style.accents;
        accents.read(meter, text)?;
        self.click_change(|s| s.accents = accents)?;
        self.status = format!("Bars of {meter}: {}", accents.text(meter));
        Ok(())
    }
    pub(super) fn click_export_refusal(&self) -> Option<&'static str> {
        if self.now.session.end() == 0 {
            return Some("The song is empty");
        }
        if self.mastering_busy() || self.busy() {
            return Some("Wait for the current file to finish");
        }
        self.mastering_range_refusal()
    }
    /// Write the beats of the range of the export page to a file of their own.
    pub(super) fn click_export(&mut self) -> Result<()> {
        self.mastering_start(mastering::Work::Click)
    }
}

#[cfg(test)]
#[path = "metronome_tests.rs"]
mod tests;

// SPDX-License-Identifier: GPL-3.0-or-later
//! Zones of the sampler and pads that are stretched as clips are: the card with
//! the mode, its settings and the length in beats. What it does to the sound is
//! in `audio/instruments/stretched.rs`.
//!
//! These are facts of the zone or pad, as its sample and its loop are, and have
//! no lane: what voices need for them is worked out before anything plays. The
//! tuning, which moves while a note sounds, has the lane that it always had.
use super::*;
use crate::audio::instruments::Way;
use crate::studio::stretch::Setting;
use session::stretch::{Curved, Mode, Style};

const CARD: &str = "Clip stretch";
/// Most quarter notes of a zone or pad.
const LONGEST: f32 = 4_096.;

/// What the chosen zone or pad says of it.
#[derive(Clone, Copy)]
struct Now {
    style: Option<Style>,
    beats: f32,
}
fn now_of(s: &Shown<'_>) -> Option<Now> {
    if s.page == Page::PadStretch {
        let pad = s.patch.pad(s.pad);
        return Some(Now {
            style: pad.stretch.filter(|_| samples(s.patch, s.pad)),
            beats: pad.beats,
        });
    }
    let z = s.patch.zones.get(s.zone)?;
    Some(Now {
        style: (z.way == Way::Stretched).then(|| z.style()),
        beats: z.beats,
    })
}
/// A pad plays recordings.
fn samples(p: &Patch, pad: usize) -> bool {
    let engine = p.at(crate::audio::instruments::pad_place(pad, 0)) as usize;
    engine == SAMPLE && p.pad_model(pad) == 0 && p.pad(pad).sample.is_some()
}
/// The settings of a mode that a note can have. The shift of formants belongs
/// to the events of a clip.
fn settings(mode: Mode) -> Vec<(Setting, Curved)> {
    let all = Setting::of(mode).iter();
    all.filter_map(|s| Some((*s, s.curve()?))).collect()
}
/// Off, and then every mode.
fn next_mode(now: Option<Style>, d: i32) -> Result<Option<Style>> {
    let all = Mode::VOICES;
    let at = now.and_then(|s| all.iter().position(|m| *m == s.mode));
    let name = |i: usize| i.checked_sub(1).map_or("Off", |i| all[i].name());
    let next = choices::pick(at.map_or(0, |i| i + 1), d, all.len() + 1, name)?;
    let mode = next.checked_sub(1).map(|i| all[i]);
    Ok(mode.map(|mode| Style {
        mode,
        ..now.unwrap_or(Style::fresh())
    }))
}
/// The setting one step further. What has a few choices comes round.
fn stepped(
    style: Style,
    (setting, what): (Setting, Curved),
    d: i32,
    fine: bool,
) -> Result<Style> {
    let (mut next, was) = (style, what.now(&style));
    if let Some(n) = what.choices() {
        let at = (was * (n - 1) as f32).round() as usize;
        let share = |i: usize| i as f32 / (n - 1) as f32;
        let all: Vec<String> = (0..n).map(|i| setting.at(share(i))).collect();
        let texts: Vec<&str> = all.iter().map(String::as_str).collect();
        let to = match choices::switch(&texts) {
            true => cycle(at, n, d),
            false => choices::pick(at, d, n, |i| texts[i])?,
        };
        what.put(&mut next, share(to));
        return Ok(next);
    }
    // Small steps may round to the value that is there.
    for k in 1..=40 {
        let v = (was + setting.rung(fine) * (k * d) as f32).clamp(0., 1.);
        what.put(&mut next, setting.round(v));
        if next != style {
            break;
        }
    }
    Ok(next)
}

impl Studio {
    /// The setting that the card shows, if the mode has any.
    fn stretched_setting(&self, style: Style) -> Option<(Setting, Curved)> {
        let all = settings(style.mode);
        all.get(self.midi.inst.more.stretch % all.len().max(1))
            .copied()
    }
    /// The zones of this sampler follow the tempo of the song.
    fn song_leads(&self) -> bool {
        let s = self.inst();
        s.is_some_and(|s| s.patch.get("motion.tempo").unwrap_or(0.) > 0.)
    }
    pub(super) fn stretched_tools(&self, s: &Shown<'_>) -> Vec<Tool> {
        let now = now_of(s);
        let style = now.and_then(|n| n.style);
        let setting = style.and_then(|x| self.stretched_setting(x));
        let beats = now.map_or(0., |n| n.beats);
        let mode = match (now, style) {
            (None, _) => "-",
            (_, None) => "Off",
            (_, Some(x)) => x.mode.name(),
        };
        let name = setting.map_or("-", |x| x.0.lane_name());
        let value = match (style, setting) {
            (Some(x), Some((setting, what))) => setting.at(what.now(&x)),
            _ => "-".into(),
        };
        let long = match beats > 0. {
            true => format!("{}", (beats * 100.).round() / 100.),
            false => "As it is".into(),
        };
        let mut out = match s.page {
            Page::PadStretch => {
                let key = s.patch.key_of(s.pad);
                let bank = format!("{} of {}", s.pad / BANK + 1, PADS / BANK);
                let pad = format!("{} {}", s.pad + 1, show_key(key));
                vec![
                    tool("Pad", "Bank", bank, false),
                    tool("Pad", "Pad", pad, false),
                ]
            }
            _ => {
                let count = s.patch.zones.len();
                let zone = now.map_or("-".into(), |_| format!("{} of {count}", s.zone + 1));
                vec![tool("Keys", "Zone", zone, false)]
            }
        };
        out.extend([
            tool(CARD, "Mode", mode, style.is_some()),
            tool(CARD, "Setting", name, false),
            tool(CARD, "Value", value, false),
            tool(CARD, "Lasts beats", long, style.is_some() && beats > 0.),
            tool(CARD, "Listen", "", false),
        ]);
        out
    }
    /// Control `i` of the page.
    pub(super) fn stretched_page(&mut self, i: usize, d: i32, fine: bool) -> Result<()> {
        let s = self.inst().context("Control changed")?;
        let (page, pad, zone) = (s.page, s.pad, s.zone);
        let k = match (page, i) {
            (Page::PadStretch, 2 | 3) => {
                let step = if i == 2 { BANK } else { 1 };
                let next = self.pad_turn(pad, step, d)?;
                self.inst_pick(next);
                return Ok(());
            }
            (Page::PadStretch, _) => i - 4,
            (_, 2) => {
                let count = s.patch.zones.len();
                ensure!(count > 0, "Add a sample first, or drop files here");
                let next = self.zone_turn(zone, d)?;
                self.inst_pick(next);
                return Ok(());
            }
            _ => i - 3,
        };
        if k == 4 {
            self.inst_listen();
            return Ok(());
        }
        let now = now_of(&s).context("Add a sample first, or drop files here")?;
        if page == Page::PadStretch {
            ensure!(samples(s.patch, pad), "Give this pad a sample first");
        }
        let (mut style, mut beats, mut says) = (now.style, now.beats, String::new());
        match k {
            0 => {
                style = next_mode(style, d)?;
                says = match style {
                    None => "Plays at the speed of its pitch again".into(),
                    Some(x) => format!("{}   •   {}", x.mode.name(), x.mode.about()),
                };
            }
            1 | 2 => {
                let x = style.context("Choose a mode for the stretching first")?;
                let chosen = self
                    .stretched_setting(x)
                    .context("This mode has no settings")?;
                if k == 1 {
                    let all = settings(x.mode);
                    let at = &mut self.midi.inst.more.stretch;
                    let now = *at % all.len();
                    *at = choices::pick(now, d, all.len(), |i| all[i].0.name())?;
                    return Ok(());
                }
                style = Some(stepped(x, chosen, d, fine)?);
            }
            _ => {
                let by = if fine { 0.25 } else { 1. } * d as f32;
                beats = (beats + by).clamp(0., LONGEST);
                says = match page {
                    Page::ZoneStretch if !self.song_leads() => {
                        "Length in beats set   •   Set Follows on the page Motion to Song tempo to use it".into()
                    }
                    _ => "Length in beats set".into(),
                };
            }
        }
        self.inst_turn(i, &says, |p| {
            if page == Page::PadStretch {
                let pad = p.pad_mut(pad);
                (pad.stretch, pad.beats) = (style, beats);
                return Ok(());
            }
            let z = p.zones.get_mut(zone).context("Select a zone")?;
            z.beats = beats;
            match style {
                Some(x) => (z.way, z.stretch) = (Way::Stretched, Some(x)),
                None if z.way == Way::Stretched => (z.way, z.stretch) = (Way::Repitch, None),
                None => {}
            }
            Ok(())
        })
    }
}

#[cfg(test)]
#[path = "stretched_tests.rs"]
mod tests;

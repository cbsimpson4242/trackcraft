// SPDX-License-Identifier: GPL-3.0-or-later
//! Drum kits. Pads stand one behind the other, several to a line:
//!
//! ```text
//! Kick: Bridge kick, tune -2, decay 1.2, Click 40; Snare: FM snare
//! all decay 0.8, Drive 20
//! level -4
//! ```
//!
//! The decay is against the usual one of the voice. Level, place and choke group
//! of a pad are those that `PLACES` has for its name, unless it says otherwise.
//! A kit begins with the pads of its category, and a pad with the name of one of
//! those takes its place. What `all` says comes on top, where a voice has such a knob.
use super::{tone, *};
use crate::audio::instruments::{pad_place, percussion, Kind, Patch};
use preset::{rack::Voice, Kind as Of};

/// How loud a pad is beside the others in decibels, where it stands from left
/// to right, and its choke group, by words in its name.
const PLACES: &[(&str, f32, f32, f32)] = &[
    ("kick", 0., 0., 0.),
    ("snare", -2., 0., 0.),
    ("closed", -9., 14., 1.),
    ("pedal", -11., 14., 1.),
    ("open", -10., 14., 1.),
    ("hat", -9., 14., 1.),
    ("clap", -4., -6., 0.),
    ("rim", -6., -16., 0.),
    ("low tom", -3., -30., 0.),
    ("mid tom", -3., 0., 0.),
    ("high tom", -3., 30., 0.),
    ("crash", -8., -22., 2.),
    ("splash", -9., -26., 2.),
    ("choke", -8., -22., 2.),
    ("ride", -10., 26., 0.),
    ("cowbell", -10., -20., 0.),
    ("shaker", -10., -28., 0.),
    ("tambourine", -9., 28., 0.),
    ("muted", -6., 20., 3.),
    ("ringing", -6., 20., 3.),
    ("low", -5., -20., 0.),
    ("high", -6., 20., 0.),
    ("", -7., 10., 0.),
];
const KNOBS: [usize; 6] = [3, 4, 5, 6, 14, 15];

pub(super) fn content(s: &Sound) -> Result<Content> {
    let mut p = Patch::new(Kind::Drums);
    p.name = s.name.into();
    let mut at = 0;
    for line in s.lines.iter().filter(|l| !l.starts_with("all ")) {
        if let Some(value) = line.strip_prefix("level ") {
            p.set("kit.level", number(value)?);
            continue;
        }
        for one in line.split(';').map(str::trim).filter(|x| !x.is_empty()) {
            // One with a name that is there already takes its place.
            let name = one.split(':').next().unwrap_or_default();
            let there = (0..at).find(|i| p.pad_name(*i).as_deref() == Some(name));
            pad(&mut p, there.unwrap_or(at), one).with_context(|| format!("pad {one}"))?;
            at += usize::from(there.is_none());
        }
    }
    for line in s.lines.iter().filter_map(|l| l.strip_prefix("all ")) {
        for one in listed(line) {
            let (name, value) = one.rsplit_once(' ').context("no value")?;
            (0..at).try_for_each(|i| more(&mut p, i, name, number(value)?))?;
        }
    }
    let rack = Rack {
        voice: Some(Voice::Collected(Box::new(p), vec![])),
        ..Rack::default()
    };
    Ok(Content::Rack(Of::Kit, Box::new(rack)))
}
fn pad(p: &mut Patch, at: usize, text: &str) -> Result<()> {
    let (name, text) = text.split_once(':').context("no name")?;
    let mut parts = listed(text);
    let model = tone::model(parts.next().unwrap_or_default())?;
    p.dress(at, model);
    p.pad_mut(at).name = name.into();
    let low = name.to_lowercase();
    let place = PLACES
        .iter()
        .find(|x| low.contains(x.0))
        .context("no place")?;
    let id = |x: &str| format!("pad{:02}.{x}", at + 1);
    for (what, value) in [("gain", place.1), ("pan", place.2), ("choke", place.3)] {
        p.set(&id(what), value);
    }
    for one in parts {
        let (what, value) = one.rsplit_once(' ').context("no value")?;
        let value = number(value)?;
        match what {
            "decay" => drop(p.set(&id(what), percussion::MODELS[model].decay * value)),
            "tune" | "gain" | "pan" | "choke" => drop(p.set(&id(what), value)),
            _ => {
                let (i, value) = tone::knob(model, one)?;
                p.put(pad_place(at, KNOBS[i]), value);
            }
        }
    }
    Ok(())
}
/// Moves what every pad has by so much. Decays are multiplied.
fn more(p: &mut Patch, at: usize, what: &str, by: f32) -> Result<()> {
    let set = |p: &mut Patch, i: usize, by: &dyn Fn(f32) -> f32| {
        let spec = p.kind.layout().param(i);
        let (min, max) = (spec.min, spec.max);
        let now = p.at(i);
        p.put(i, by(now).clamp(min, max));
    };
    let id = |x: &str| format!("pad{:02}.{x}", at + 1);
    let find = |p: &Patch, x: &str| p.kind.layout().find(&id(x)).context("no such setting");
    match what {
        "decay" => set(p, find(p, what)?, &|x| x * by),
        "tune" => set(p, find(p, what)?, &|x| x + by),
        // How far apart the pads stand.
        "pan" => set(p, find(p, what)?, &|x| x * by),
        _ => {
            let model = p.pad_model(at);
            let all = &percussion::MODELS[model].knobs;
            if let Some(i) = all.iter().position(|k| k.0 == what) {
                set(p, pad_place(at, KNOBS[i]), &|x| x + by);
            }
        }
    }
    Ok(())
}

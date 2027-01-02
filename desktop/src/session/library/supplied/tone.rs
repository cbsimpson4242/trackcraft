// SPDX-License-Identifier: GPL-3.0-or-later
//! Sounds of instruments. Their settings are written as
//!
//! ```text
//! filter.cutoff 900, filter_env.decay 300
//! wheel filter.cutoff 0.2, lfo1_to.pitch 0.01
//! knobs filter.cutoff Cut, filter.resonance Edge
//! mod Steps | Steps 8, Step 2 0.5 | filter.cutoff 0.3
//! env amp_env 1 300 50 200
//! wave 2 Small bell
//! model Sweep kick | Click 40, Drive 20
//! level -3.5
//! ```
//!
//! What the wheel moves is a share of the range of that setting. The knobs are
//! the first page of remote controls, eight of them with names. The level is in
//! decibels and is what brings a sound into the band that all of them share. An
//! envelope has attack, decay, sustain and release in one line, and an oscillator
//! can read one of the calculated tables that come with the program.
use super::*;
use crate::{
    audio::{
        automation::Param,
        exact::Exact,
        instruments::{percussion, Kind, Patch, Zone},
        modulation::{Home, Kind as Mover},
        wavetable::supply,
    },
    session::{
        bank,
        control::{Book, Page, Slot, SLOTS},
        RATE,
    },
};
use preset::{rack::Voice, Kind as Of};
use std::sync::Arc;

pub(super) fn content(s: &Sound, kind: Kind) -> Result<Content> {
    let mut patch = Patch::new(kind);
    patch.name = s.name.into();
    let (mut wheel, mut knobs, mut moving) = ("", "", vec![]);
    let to = |id: &str| -> Result<Param> {
        let known = kind.layout().find(id);
        known.with_context(|| format!("no setting {id}"))?;
        Ok(Param::Patch {
            kind,
            id: id.into(),
        })
    };
    for line in &s.lines {
        // What comes later takes the place of what the category says.
        if let Some(line) = line.strip_prefix("wheel ") {
            wheel = line;
        } else if let Some(line) = line.strip_prefix("knobs ") {
            knobs = line;
        } else if let Some(line) = line.strip_prefix("mod ") {
            moving.push(modulator(line, Home::Instrument, to)?);
        } else if let Some(value) = line.strip_prefix("level ") {
            settings(&mut patch, &format!("{} {value}", level(kind)))?;
        } else if let Some(line) = line.strip_prefix("wave ") {
            let (to, name) = headed(line)?;
            let i = supply::ALL.iter().position(|w| w.name == name);
            let own = i
                .and_then(supply::own)
                .with_context(|| format!("no table {name}"))?;
            let to = patch.waves.get_mut(number(to)? as usize - 1);
            *to.context("no such oscillator")? = Some(own.clone());
        } else if let Some(line) = line.strip_prefix("model ") {
            let (name, knobs) = line.split_once('|').unwrap_or((line, ""));
            let model = model(name.trim())?;
            patch.dress_alone(model);
            for one in listed(knobs) {
                let (i, value) = knob(model, one)?;
                settings(&mut patch, &format!("knob.{} {value}", LETTERS[i]))?;
            }
        } else {
            settings(&mut patch, line)?;
        }
    }
    let own = own_knobs(&patch);
    if kind == Kind::Drum && knobs.is_empty() {
        knobs = &own;
    }
    if !knobs.is_empty() {
        let mut page = Page {
            name: "Main".into(),
            ..Page::default()
        };
        for (i, one) in listed(knobs).enumerate() {
            anyhow::ensure!(i < SLOTS, "more than {SLOTS} controls");
            let (id, name) = headed(one)?;
            // A knob of a drum voice is called as that calls it.
            let of = LETTERS
                .iter()
                .position(|l| id.strip_prefix("knob.") == Some(l));
            let name = of.map_or(name, |i| percussion::knobs(patch.alone())[i]);
            page.slots[i] = Some(Slot {
                name: name.into(),
                ..Slot::new(to(id)?)
            });
        }
        patch.remotes = Book(vec![page]);
    }
    if !wheel.is_empty() {
        let text = format!("{:?} | Number 1, Smooth 20 | {wheel}", Mover::Midi);
        let mut m = modulator(&text, Home::Instrument, to)?;
        m.name = "Wheel".into();
        moving.insert(0, m);
    }
    let mut rack = Rack {
        voice: Some(Voice::Collected(Box::new(patch), vec![])),
        ..Rack::default()
    };
    hold(&mut rack, moving);
    Ok(Content::Rack(Of::Instrument, Box::new(rack)))
}
pub(super) const LETTERS: [&str; 6] = ["a", "b", "c", "d", "e", "f"];
/// A calculated drum by its name.
pub(super) fn model(name: &str) -> Result<usize> {
    let all = percussion::NAMES.iter().position(|n| *n == name);
    all.filter(|i| *i > 0)
        .with_context(|| format!("no drum voice {name}"))
}
/// One of the six knobs of a drum voice by its name, and its value.
pub(super) fn knob(model: usize, text: &str) -> Result<(usize, f32)> {
    let (name, value) = text
        .rsplit_once(' ')
        .with_context(|| format!("{text} has no value"))?;
    let i = percussion::MODELS[model]
        .knobs
        .iter()
        .position(|k| k.0 == name);
    Ok((
        i.with_context(|| format!("no knob {name}"))?,
        number(value)?,
    ))
}
/// The controls of a drum voice: the knobs that it has, and what all have.
fn own_knobs(p: &Patch) -> String {
    let all = percussion::knobs(p.alone());
    let own = all.iter().zip(LETTERS).filter(|k| *k.0 != "-");
    let own = own.map(|(name, letter)| format!("knob.{letter} {name}"));
    let rest = [
        "hit.decay Decay",
        "hit.tune Tune",
        "filter.cutoff Cutoff",
        "filter.drive Push",
    ];
    let own: Vec<_> = own.chain(rest.map(String::from)).take(SLOTS).collect();
    own.join(", ")
}
/// Settings of a patch by their ids.
pub(super) fn settings(patch: &mut Patch, text: &str) -> Result<()> {
    for one in listed(text) {
        let (id, value) = headed(one)?;
        if id == "env" {
            let (group, values) = headed(value)?;
            let parts = ["attack", "decay", "sustain", "release"];
            for (part, value) in parts.iter().zip(values.split_whitespace()) {
                settings(patch, &format!("{group}.{part} {value}"))?;
            }
            continue;
        }
        let i = patch.kind.layout().find(id);
        let i = i.with_context(|| format!("no setting {id}"))?;
        let value = number(value)?;
        anyhow::ensure!(
            patch.kind.layout().param(i).holds(value),
            "{one} is out of range"
        );
        patch.set(id, value);
    }
    Ok(())
}
/// The setting for how loud an instrument is as a whole.
pub(super) fn level(kind: Kind) -> &'static str {
    match kind {
        Kind::Fm | Kind::Phase => "feel.level",
        Kind::Sampler => "play.level",
        Kind::Drums => "kit.level",
        _ => "out.level",
    }
}

/// A sound of the sampler has nothing to play until the user gives it a sample.
/// So that it can be heard before that, it gets a plain calculated tone here.
pub fn sounding(mut rack: Rack) -> Result<Rack> {
    if let Some(Voice::Collected(p, bank)) = &mut rack.voice {
        if p.kind == Kind::Sampler && p.zones.is_empty() {
            let tone = tone()?;
            let mut zone = Zone::new("Tone".into(), 0, tone.frames, 60);
            zone.repeat = Some((ROUND, ROUND * 2));
            p.zones.push(zone);
            *bank = vec![tone];
        }
    }
    Ok(rack)
}
/// Frames after which the tone begins again, and those of one of its waves,
/// which is a third of a cent below middle C.
const ROUND: u64 = WAVE as u64 * 392;
const WAVE: usize = 367;
/// Three seconds of a bright steady tone that breathes a little.
fn tone() -> Result<Arc<Media>> {
    static TONE: OnceLock<Option<Arc<Media>>> = OnceLock::new();
    let made = TONE.get_or_init(|| {
        let turn = |x: f64| (std::f64::consts::TAU * x).xsin();
        let wave = |tilt: f64| -> Vec<f64> {
            let one = |i: usize| {
                let all = 1..=60;
                let all =
                    all.map(|h| turn((h * i % WAVE) as f64 / WAVE as f64) / (h as f64).xpowf(tilt));
                all.sum::<f64>() * 0.35
            };
            (0..WAVE).map(one).collect()
        };
        let (bright, dark) = (wave(1.), wave(1.6));
        let frames = ROUND as usize * 2 + RATE as usize / 100;
        let mut pcm = Vec::with_capacity(frames * 2);
        for i in 0..frames {
            let m = 0.5 + 0.5 * turn(i as f64 / ROUND as f64 - 0.25);
            let x = bright[i % WAVE] * (1. - m) + dark[i % WAVE] * m;
            pcm.extend([x as f32; 2]);
        }
        bank::keep(&pcm).ok()
    });
    made.clone().context("The tone for samplers cannot be kept")
}

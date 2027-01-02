// SPDX-License-Identifier: GPL-3.0-or-later
//! Settings of effects, several devices in a row, chains of note effects and
//! modulators. A device is its name and its settings:
//!
//! ```text
//! Echo | Mix 0.3, Beats 0.5, Ping-pong 1
//! ```
//!
//! A choice is written by its name. Settings that are not written down stay
//! where they usually are. Steps of a note effect stand behind a further bar.
use super::*;
use crate::session::notefx;
use preset::Kind as Of;

/// A device by its name, as the program shows it or as its kind is called.
fn device(text: &str) -> Result<sound::Module> {
    let (name, settings) = text.split_once('|').unwrap_or((text, ""));
    let name = name.trim();
    let all = sound::Kind::ALL.into_iter();
    let kind = all
        .clone()
        .find(|k| format!("{k:?}") == name)
        .or_else(|| all.clone().find(|k| k.name() == name));
    let mut m = sound::Module::new(kind.with_context(|| format!("no device {name}"))?);
    for one in listed(settings) {
        let (i, value) = setting(m.kind.specs(), one)?;
        m.params[i] = value;
    }
    Ok(m)
}
pub(super) fn effect(s: &Sound, kind: sound::Kind) -> Result<Content> {
    let m = device(&format!("{kind:?} | {}", s.lines.join(", ")))?;
    let mut rack = Rack::default();
    rack.sound.enabled = true;
    rack.sound.insert(None, m)?;
    Ok(Content::Rack(Of::Device, Box::new(rack)))
}
pub(super) fn row(s: &Sound) -> Result<Content> {
    let mut rack = Rack::default();
    rack.sound.enabled = true;
    for line in &s.lines {
        rack.sound.insert(None, device(line)?)?;
    }
    Ok(Content::Rack(Of::Chain, Box::new(rack)))
}
pub(super) fn notes(s: &Sound) -> Result<Content> {
    let mut rack = Rack::default();
    for line in &s.lines {
        rack.notes.0.push(note_effect(line)?);
    }
    let kind = match rack.notes.0.len() {
        1 => Of::Notes,
        _ => Of::Chain,
    };
    Ok(Content::Rack(kind, Box::new(rack)))
}
fn note_effect(text: &str) -> Result<notefx::Device> {
    let mut parts = text.split('|').map(str::trim);
    let name = parts.next().unwrap_or_default();
    let kind = notefx::Kind::ALL
        .into_iter()
        .find(|k| k.name() == name || format!("{k:?}") == name);
    let mut d = notefx::Device::new(kind.with_context(|| format!("no note effect {name}"))?);
    for one in listed(parts.next().unwrap_or_default()) {
        let specs = kind.map_or(&[][..], |k| k.specs());
        let found = specs.iter().enumerate();
        let found =
            found.filter(|(_, s)| one.strip_prefix(s.name).is_some_and(|r| r.starts_with(' ')));
        let (i, spec) = found
            .max_by_key(|(_, s)| s.name.len())
            .with_context(|| format!("nothing is called {one}"))?;
        let word = one[spec.name.len()..].trim();
        let value = (spec.min..=spec.max).find(|v| spec.show(*v) == word);
        let value = match value {
            Some(v) => v,
            None => word
                .parse()
                .with_context(|| format!("{word} is no value of {}", spec.name))?,
        };
        anyhow::ensure!(
            (spec.min..=spec.max).contains(&value),
            "{one} is out of range"
        );
        d = d.with(i, value);
    }
    if let Some(steps) = parts.next() {
        d.steps = steps.split_whitespace().map(step).collect::<Result<_>>()?;
    }
    Ok(d)
}
/// A step: how far up, and behind it `/` the velocity and `~` the length in
/// percent. A point is a rest.
fn step(text: &str) -> Result<notefx::Step> {
    let mut s = notefx::Step::default();
    if text == "." {
        s.velocity = 0;
        return Ok(s);
    }
    let (text, gate) = text.split_once('~').unwrap_or((text, "100"));
    let (pitch, velocity) = text.split_once('/').unwrap_or((text, "100"));
    (s.pitch, s.velocity, s.gate) = (pitch.parse()?, velocity.parse()?, gate.parse()?);
    Ok(s)
}
pub(super) fn mover(s: &Sound, kind: modulation::Kind) -> Result<Content> {
    let text = format!("{kind:?} | {}", s.lines.join(", "));
    let mut m = modulator(&text, modulation::Home::Track, |_| {
        bail!("it moves nothing yet")
    })?;
    m.name = s.name.into();
    let mut rack = Rack::default();
    hold(&mut rack, vec![m]);
    Ok(Content::Rack(Of::Modulator, Box::new(rack)))
}

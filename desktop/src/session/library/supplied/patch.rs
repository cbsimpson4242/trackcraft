// SPDX-License-Identifier: GPL-3.0-or-later
//! Patches of the modular environment, written as a text:
//!
//! ```text
//! say What it shows, which stands on its canvas
//! voices 1, glide 60, legato, stack 3, detune 12, spread 0.6, oversample 2
//! flt: Ladder "Filter" Cutoff 400, Resonance 0.3
//! line: PitchSteps Length 4 ! 0 7 12 7
//! saw > flt > vca > out; env.Out > flt.Cutoff 2.5
//! ```
//!
//! A module has a word that the wires call it by, its kind, a name if it has one,
//! and its settings. Behind `!` stand the values of its steps, or the points of
//! its curve as `place,level,bend`. A wire goes from the first output to the
//! first input where no port is named, and a number behind it is its amount. A
//! plus behind a pitch input keeps the pitch of the note under what is patched.
//! `KNOWN` has modules that are there as soon as a wire names them.
use super::*;
use crate::audio::modular::{self, Cable, Kind, Node, Patch, POINT};
use crate::session::notefx;
use preset::Kind as Of;

const KNOWN: &[(&str, Kind)] = &[
    ("in", Kind::Input),
    ("out", Kind::Output),
    ("pitch", Kind::PitchIn),
    ("gate", Kind::GateIn),
    ("hit", Kind::Velocity),
    ("finger", Kind::Expression),
    ("voice", Kind::VoiceInfo),
    ("note", Kind::NoteIn),
    ("play", Kind::NoteOut),
    ("held", Kind::KeysHeld),
];
/// Lines that one column of the text on the canvas has if its sentences allow
/// it, and the grid units between two columns.
const DEEP: usize = 4;
const COLUMN: i16 = 31;
/// Grid units that so many lines take, and lines of a large text, with the space
/// around them.
const fn high(lines: usize) -> i16 {
    lines as i16 * 2 + 2
}
const fn high_large(lines: usize) -> i16 {
    lines as i16 * 4 + 3
}

pub(super) fn sound(s: &Sound) -> Result<Content> {
    let rack = Rack {
        modular: patch(s)?,
        ..Rack::default()
    };
    Ok(Content::Rack(Of::Patch, Box::new(rack)))
}
pub(super) fn notes(s: &Sound) -> Result<Content> {
    let mut d = notefx::Device::new(notefx::Kind::Patch);
    d.patch = Some(notefx::Program::new(patch(s)?)?);
    let mut rack = Rack::default();
    rack.notes.0.push(d);
    Ok(Content::Rack(Of::Notes, Box::new(rack)))
}

fn told(s: &modular::Spec) -> Told {
    let names = match s.unit {
        modular::Unit::Choice(names) => names,
        _ => &[],
    };
    (s.name, (s.min, s.max), names)
}

/// A name in large letters and below it what is said about it, in columns of
/// whole sentences, above the modules.
pub(super) fn canvas(name: &str, text: &str) -> Vec<modular::Remark> {
    let deep = |text: &str| modular::lines(text, false).len();
    let mut columns: Vec<String> = vec![];
    for sentence in text.split_inclusive(". ").map(str::trim) {
        let more = columns.last().map(|c| format!("{c} {sentence}"));
        match more.filter(|m| deep(m) <= DEEP) {
            Some(more) => *columns.last_mut().unwrap() = more,
            None => columns.push(sentence.into()),
        }
    }
    let top = -high(columns.iter().map(|c| deep(c)).max().unwrap_or(0));
    let over = top - high_large(modular::lines(name, true).len());
    let mut out = vec![modular::Remark {
        at: [0, over],
        text: name.into(),
        large: true,
    }];
    out.extend(columns.into_iter().zip(0..).map(|(text, k)| modular::Remark {
        at: [k * COLUMN, top],
        text,
        large: false,
    }));
    out
}

struct Build {
    patch: Patch,
    words: Vec<&'static str>,
}
fn patch(s: &Sound) -> Result<Patch> {
    let mut b = Build {
        patch: Patch {
            enabled: true,
            voices: 8,
            ..Patch::default()
        },
        words: vec![],
    };
    let (mut wires, mut level) = (vec![], 0.);
    for line in &s.lines {
        let at = || format!("line {line}");
        if let Some(text) = line.strip_prefix("say ") {
            b.say(s.name, text);
        } else if let Some((word, text)) = line.split_once(": ").filter(|x| !x.0.contains(' ')) {
            b.module(word, text).with_context(at)?;
        } else if line.contains('>') {
            wires.push(*line);
        } else if let Some(text) = line.strip_prefix("level ") {
            level = number(text)?;
        } else {
            listed(line)
                .try_for_each(|one| b.whole(one))
                .with_context(at)?;
        }
    }
    for line in wires {
        for row in line.split(';') {
            b.row(row).with_context(|| format!("wire {row}"))?;
        }
    }
    // How loud the whole patch is stands on the wires that lead out of it.
    let is_out = |id: u16| b.patch.nodes[id as usize].kind == modular::Kind::Output;
    let outs: Vec<bool> = b.patch.cables.iter().map(|c| is_out(c.to)).collect();
    for (c, _) in b.patch.cables.iter_mut().zip(&outs).filter(|x| *x.1) {
        c.amount = (c.amount * 10f32.xpowf(level / 20.) * 1000.).round() / 1000.;
    }
    b.patch.check()?;
    Ok(b.patch)
}
impl Build {
    fn say(&mut self, name: &str, text: &str) {
        self.patch.remarks = canvas(name, text);
    }
    /// What counts for the whole patch.
    fn whole(&mut self, text: &str) -> Result<()> {
        if text == "legato" {
            self.patch.legato = true;
            return Ok(());
        }
        let (name, value) = headed(text)?;
        let p = &mut self.patch;
        let value = number(value)?;
        match name {
            "voices" => p.voices = value as u8,
            "glide" => p.glide_ms = value,
            "stack" => p.stack = value as u8,
            "detune" => p.detune = value,
            "spread" => p.spread = value,
            "oversample" => p.oversample = value as u8,
            _ => anyhow::bail!("{name} is nothing that a patch has"),
        }
        Ok(())
    }
    fn module(&mut self, word: &'static str, text: &str) -> Result<u16> {
        anyhow::ensure!(!self.words.contains(&word), "{word} is there already");
        let (text, data) = text.split_once('!').unwrap_or((text, ""));
        let (kind, mut text) = headed(text).unwrap_or((text.trim(), ""));
        let kind = Kind::ALL.iter().find(|k| format!("{k:?}") == kind);
        let mut n = Node::new(*kind.context("no such module")?);
        if let Some(rest) = text.strip_prefix('"') {
            let (name, rest) = rest.split_once('"').context("a name without an end")?;
            (n.name, text) = (name.into(), rest);
        }
        for one in listed(text) {
            let (i, value) = chosen(n.kind.info().params.iter().map(told), one)?;
            n.params[i] = value;
        }
        let data: Vec<&str> = data.split_whitespace().collect();
        if let Some(head) = n.kind.drawn() {
            n.use_points(data.len().max(2));
            for (k, point) in data.iter().enumerate() {
                let mut all = [0.; POINT];
                for (x, text) in all.iter_mut().zip(point.split(',')) {
                    *x = number(text)?;
                }
                n.params[head + 1 + k * POINT..][..POINT].copy_from_slice(&all);
            }
        } else {
            let first = n.kind.info().params.iter().position(|s| s.name == "Step 1");
            for (k, x) in data.iter().enumerate() {
                let i = first.context("it has no steps")? + k;
                *n.params.get_mut(i).context("too many steps")? = number(x)?;
            }
        }
        n.id = self.words.len() as u16;
        self.words.push(word);
        self.patch.nodes.push(n);
        Ok(self.words.len() as u16 - 1)
    }
    /// Whether `node.Port` names a port of that node, all of it.
    fn is_port(&mut self, text: &str) -> bool {
        let Some((word, port)) = text.split_once('.') else {
            return false;
        };
        let Ok(id) = self.find(word) else {
            return false;
        };
        let info = self.patch.nodes[id as usize].kind.info();
        let port = port.trim_end_matches('+');
        info.ins.iter().chain(info.outs).any(|p| p.name == port)
    }
    fn find(&mut self, word: &str) -> Result<u16> {
        if let Some(i) = self.words.iter().position(|w| *w == word) {
            return Ok(i as u16);
        }
        let known = KNOWN.iter().find(|k| k.0 == word);
        let (word, kind) = known.with_context(|| format!("no module {word}"))?;
        self.module(word, &format!("{kind:?}"))
    }
    /// Modules one behind the other.
    fn row(&mut self, text: &str) -> Result<()> {
        let mut last = None;
        for part in text.split('>').map(str::trim) {
            // The number at the end of `mix.In 2` belongs to the name.
            let (text, amount) = match part.rsplit_once(' ') {
                Some((a, b))
                    if b.parse::<f32>().is_ok() && last.is_some() && !self.is_port(part) =>
                {
                    (a.trim(), number(b)?)
                }
                _ => (part, 1.),
            };
            let (word, port) = match text.split_once('.') {
                Some((a, b)) => (a, Some(b)),
                None => (text, None),
            };
            let id = self.find(word)?;
            let kind = self.patch.nodes[id as usize].kind;
            // A port in the middle of a row is the input of that name, or else
            // the output, and then the first input takes what comes.
            if let Some((from, output)) = last {
                let plus = port.is_some_and(|p| p.ends_with('+'));
                let name = port.map(|p| p.trim_end_matches('+'));
                let (ins, outs) = (kind.info().ins, kind.info().outs);
                let name = name.filter(|n| {
                    ins.iter().any(|p| p.name == *n) || outs.iter().all(|p| p.name != *n)
                });
                let input = match name {
                    Some(name) => ins.iter().position(|p| p.name == name),
                    None => Some(0),
                };
                let input = input.with_context(|| format!("{word} has no such input"))? as u8;
                self.patch.cables.push(Cable {
                    from,
                    output,
                    to: id,
                    input,
                    amount,
                });
                if plus {
                    let from = self.find("pitch")?;
                    let amount = 1.;
                    self.patch.cables.push(Cable {
                        from,
                        output: 0,
                        to: id,
                        input,
                        amount,
                    });
                }
            }
            let outs = kind.info().outs;
            let output = port.and_then(|name| outs.iter().position(|p| p.name == name));
            anyhow::ensure!(
                last.is_some() || output.is_some() || port.is_none(),
                "{word} has no such output"
            );
            last = Some((id, output.unwrap_or(0) as u8));
        }
        Ok(())
    }
}

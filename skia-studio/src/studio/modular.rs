// SPDX-License-Identifier: GPL-3.0-or-later
//! Patching tools for the selected track's modular patch, as rows of controls
//! instead of the canvas in `patch.rs`. The first card is constant and its Page
//! control chooses what the other three show, and leads back to the canvas.
use super::{patch::instead, *};
use crate::{
    audio::{
        automation::Param,
        modular::{
            Cable, Kind, Node, Patch, Spec, Unit, MAX_AMOUNT, MAX_GLIDE, MAX_VOICES, PRESETS,
        },
    },
    bridge::Tool,
};

const PAGES: [&str; 3] = ["Nodes", "Cables", "Library"];
/// Patches on the Library page. The canvas lists all of them.
const SHELF: usize = 8;

/// What the page is looking at. Undo and track changes can shrink the patch,
/// so every index is clamped where it is used.
#[derive(Default)]
pub(super) struct Editor {
    page: usize,
    node: usize,
    param: usize,
    cable: usize,
    pub(super) copied: Option<Patch>,
}
impl Editor {
    fn node(&self, p: &Patch) -> Option<usize> {
        p.nodes.len().checked_sub(1).map(|n| self.node.min(n))
    }
    fn cable(&self, p: &Patch) -> Option<usize> {
        p.cables.len().checked_sub(1).map(|n| self.cable.min(n))
    }
    fn param(&self, n: &Node) -> Option<(usize, &'static Spec)> {
        let specs = n.kind.info().params;
        let i = self.param.min(specs.len().checked_sub(1)?);
        Some((i, &specs[i]))
    }
    fn select(&mut self, node: usize) {
        (self.node, self.param) = (node, 0);
    }
}

fn cycle(i: usize, d: i32, n: usize) -> usize {
    (i as i64 + d as i64).rem_euclid(n.max(1) as i64) as usize
}
/// Every other position, nearest first in direction `d`.
fn others(i: usize, d: i32, n: usize) -> impl Iterator<Item = usize> {
    (1..n as i32).map(move |k| cycle(i, d * k, n))
}
/// Position and kind, short enough for a control's value.
fn title(p: &Patch, i: usize) -> String {
    let name = match p.nodes[i].kind {
        _ if !p.nodes[i].name.is_empty() => &p.nodes[i].name,
        Kind::Oscillator => "Osc",
        Kind::Amp => "Amp",
        Kind::Hold => "Hold",
        k => k.name(),
    };
    // Controls have room for twelve letters.
    format!("{} {name}", i + 1).chars().take(12).collect()
}
fn end(p: &Patch, id: u16) -> Result<usize> {
    p.index_of(id).context("Missing node")
}

impl Studio {
    fn modular_patch(&self) -> Option<&Patch> {
        let track = self.now.session.tracks.get(self.now.track)?;
        Some(&track.lane.modular)
    }

    /// The parameter that control `k` sets.
    pub(super) fn modular_param(&self, k: usize) -> Option<Param> {
        let p = self.modular_patch()?;
        let n = &p.nodes[self.modular.node(p)?];
        let (param, _) = self.modular.param(n)?;
        let here =
            k == 3 || (self.modular.page.is_multiple_of(PAGES.len()) && (8..=10).contains(&k));
        here.then_some(Param::Node {
            node: n.id,
            kind: n.kind,
            param: param as u8,
        })
    }

    pub(super) fn modular_tools(&self) -> Vec<Tool> {
        let Some(p) = self.modular_patch() else {
            return vec![];
        };
        let e = &self.modular;
        let none = || "None".to_string();
        let at = e.node(p);
        let node = at.map(|i| &p.nodes[i]);
        let param = node.and_then(|n| e.param(n));
        let mut out = vec![
            tool("Modular", "Page", PAGES[e.page % PAGES.len()], false),
            tool(
                "Modular",
                "Track patch",
                match (p.enabled, p.active()) {
                    (false, _) => "Off",
                    (true, true) => "On",
                    (true, false) => "No output",
                },
                p.enabled,
            ),
            tool(
                "Modular",
                "Node",
                at.map_or_else(none, |i| title(p, i)),
                false,
            ),
            tool(
                "Modular",
                "Parameter",
                param.map_or("None", |(_, s)| s.name),
                false,
            ),
        ];
        out.extend(match e.page % PAGES.len() {
            0 => {
                let on = node.is_some_and(|n| n.on);
                let value = node.zip(param).map_or_else(none, |(n, (i, s))| {
                    match super::patch::given(n, i) {
                        true => "Project".into(),
                        false => s.show(n.params[i]),
                    }
                });
                let count = |f: &dyn Fn(&Cable, u16) -> bool| {
                    node.map_or(0, |n| p.cables.iter().filter(|c| f(c, n.id)).count())
                };
                vec![
                    tool("Node", "Power", if on { "On" } else { "Off" }, on),
                    tool(
                        "Node",
                        "Type",
                        node.map_or("None", |n| n.kind.name()),
                        false,
                    ),
                    tool("Node", "Add node", p.nodes.len(), false),
                    tool("Node", "Remove node", "", false),
                    tool("Value", "Coarse", &value, false),
                    tool("Value", "Fine", &value, false),
                    tool("Value", "Reset", "", false),
                    tool("Value", "Copy of node", "Add", false),
                    tool("Patch", "Go to source", count(&|c, id| c.to == id), false),
                    tool("Patch", "Go to target", count(&|c, id| c.from == id), false),
                    tool("Patch", "Voices", p.voices, false),
                    tool("Patch", "Glide", format!("{:.0} ms", p.glide_ms), false),
                ]
            }
            1 => {
                let at = e.cable(p);
                let c = at.map(|i| p.cables[i]);
                let from = c.and_then(|c| Some((c, p.index_of(c.from)?)));
                let to = c.and_then(|c| Some((c, p.index_of(c.to)?)));
                let amount = c.map_or_else(none, |c| format!("{:+.2}", c.amount));
                let output = from.and_then(|(c, i)| {
                    let outs = p.nodes[i].kind.info().outs;
                    outs.get(c.output as usize).map(|p| p.name)
                });
                let input = to.and_then(|(c, i)| {
                    let ins = p.nodes[i].kind.info().ins;
                    ins.get(c.input as usize).map(|p| p.name)
                });
                vec![
                    tool(
                        "Cable",
                        "Cable",
                        at.map_or_else(none, |i| format!("{} of {}", i + 1, p.cables.len())),
                        false,
                    ),
                    tool("Cable", "Amount", &amount, false),
                    tool("Cable", "Fine amount", &amount, false),
                    tool("Cable", "Invert", "", c.is_some_and(|c| c.amount < 0.)),
                    tool(
                        "Ends",
                        "From node",
                        from.map_or_else(none, |(_, i)| title(p, i)),
                        false,
                    ),
                    tool("Ends", "Output", output.unwrap_or("None"), false),
                    tool(
                        "Ends",
                        "To node",
                        to.map_or_else(none, |(_, i)| title(p, i)),
                        false,
                    ),
                    tool("Ends", "Input", input.unwrap_or("None"), false),
                    tool("Patching", "From this node", "Connect", false),
                    tool("Patching", "Into this node", "Connect", false),
                    tool("Patching", "Insert node", "In cable", false),
                    tool("Patching", "Remove cable", "", false),
                ]
            }
            _ => {
                let mut v: Vec<_> = PRESETS
                    .iter()
                    .take(SHELF)
                    .enumerate()
                    .map(|(i, name)| {
                        let on = p
                            .nodes
                            .iter()
                            .map(|n| (n.kind, &n.params))
                            .eq(Patch::preset(i).nodes.iter().map(|n| (n.kind, &n.params)));
                        tool(
                            if i < 4 { "Instruments" } else { "Effects" },
                            name,
                            if on { "Loaded" } else { "Load" },
                            on,
                        )
                    })
                    .collect();
                v.extend([
                    tool("Track", "Copy patch", "", e.copied.is_some()),
                    tool(
                        "Track",
                        "Paste patch",
                        if e.copied.is_some() { "Ready" } else { "None" },
                        false,
                    ),
                    tool("Track", "Remove unused", "Nodes", false),
                    tool("Track", "Clear patch", "", false),
                ]);
                v
            }
        });
        out
    }

    /// Apply control `k`: `d` is 1 for a left click and -1 for a right click.
    pub(super) fn modular_tool(&mut self, k: usize, d: i32) -> Result<()> {
        // A drag in progress owns its own undo step.
        self.release()?;
        let old = self
            .modular_patch()
            .context("Select a track to patch its sound")?;
        let mut p = old.clone();
        let d = d.signum();
        let e = &mut self.modular;
        e.page %= PAGES.len();
        // Each page edits a copy of the patch. An error or an invalid result
        // leaves the session alone; an unchanged patch makes no undo step.
        let note = match k {
            0 => {
                // Past the last page lies the canvas.
                let n = PAGES.len();
                let step = || Ok(if d > 0 { e.page + 1 } else { cycle(e.page, d, n) });
                let name = |i: usize| PAGES.get(i).copied().unwrap_or("Canvas");
                let to = choices::choose(Some(e.page), n + 1, name, step)?;
                e.page = to % n;
                self.patch.list = to < n;
                String::new()
            }
            1 => {
                p.enabled = !p.enabled;
                match (p.enabled, p.active()) {
                    (false, _) => "Modular patch bypassed",
                    (true, true) => "Modular patch on. It replaces the track's own audio",
                    (true, false) => "Modular patch on. Connect an audio out to hear it",
                }
                .into()
            }
            2 => {
                let at = e.node(&p).context("Add a node first")?;
                let row = |i: usize| node_row(&p, i);
                e.select(choices::pick(at, d, p.nodes.len(), row)?);
                describe(&p, e.node)
            }
            3 => {
                let at = e.node(&p).context("Add a node first")?;
                let n = &p.nodes[at];
                let (i, _) = e.param(n).context("This node has no settings")?;
                let specs = n.kind.info().params;
                e.param = choices::pick(i, d, n.params.len(), |i| specs[i].name)?;
                String::new()
            }
            4..=15 => match e.page {
                0 => nodes(e, &mut p, k - 4, d)?,
                1 => cables(e, &mut p, k - 4, d)?,
                _ => library(e, &mut p, k - 4)?,
            },
            _ => anyhow::bail!("Unknown modular control"),
        };
        p.check()?;
        if self.modular_patch() != Some(&p) {
            self.change(|s, track, _| {
                s.tracks[track].lane.modular = p;
                Ok(())
            })?;
        }
        if !note.is_empty() {
            self.status = note;
        }
        Ok(())
    }
}

fn describe(p: &Patch, i: usize) -> String {
    let voiced = p.voiced().get(i).copied().unwrap_or_default();
    format!(
        "{} runs {}",
        p.nodes[i].kind.name(),
        if voiced {
            "once for every voice"
        } else {
            "once for the whole track"
        }
    )
}

fn nodes(e: &mut Editor, p: &mut Patch, k: usize, d: i32) -> Result<String> {
    match k {
        2 => {
            if p.nodes.is_empty() {
                p.enabled = true;
            }
            let i = p.add(Node::new(Kind::Oscillator))?;
            e.select(i);
            return Ok("Node added. Choose its type, then connect it".into());
        }
        10 => {
            p.voices = (p.voices as i32 + d).clamp(1, MAX_VOICES as i32) as u8;
            return Ok(if p.voices == 1 {
                "One voice plays the newest held note".into()
            } else {
                String::new()
            });
        }
        11 => {
            // Doubling steps from 10 ms, with zero below them.
            p.glide_ms = match (p.glide_ms, d > 0) {
                (g, true) if g < 10. => 10.,
                (g, true) => (g * 2.).min(MAX_GLIDE),
                (g, false) if g <= 10. => 0.,
                (g, false) => (g / 2.).max(10.),
            };
            return Ok(String::new());
        }
        _ => {}
    }
    let at = e.node(p).context("Add a node first")?;
    let id = p.nodes[at].id;
    match k {
        0 => p.nodes[at].on = !p.nodes[at].on,
        1 => {
            let now = Kind::ALL
                .iter()
                .position(|k| *k == p.nodes[at].kind)
                .unwrap_or(0);
            let n = Kind::ALL.len();
            let as_kind = |k: usize| {
                let mut q = p.clone();
                q.retype(at, Kind::ALL[k]);
                q
            };
            // Pass over kinds the patch has no room for.
            let step = || {
                let next = others(now, d, n).find(|k| as_kind(*k).valid());
                next.context("No other type fits here")
            };
            let row = |k: usize| {
                let why = (!as_kind(k).valid()).then_some("The patch has no room for it");
                choices::Row::new(Kind::ALL[k].name()).refused(why)
            };
            let next = as_kind(choices::choose(Some(now), n, row, step)?);
            let lost = p.cables.len();
            *p = next;
            e.param = 0;
            if p.cables.len() < lost {
                return Ok("Type changed. Cables that no longer fit were removed".into());
            }
            return Ok(describe(p, at));
        }
        3 => {
            p.remove(at);
            e.select(at.saturating_sub(1));
            return Ok("Node removed with its cables".into());
        }
        7 => {
            let i = p.add(p.nodes[at].clone())?;
            // Copies hear what the original hears.
            for c in p.cables.clone() {
                if c.to == id && c.from != id {
                    let to = p.nodes[i].id;
                    p.connect(Cable { to, ..c })?;
                }
            }
            e.select(i);
            return Ok("Node copied with its inputs. Connect its output".into());
        }
        8 | 9 => {
            let ends: Vec<_> = p
                .cables
                .iter()
                .filter_map(|c| match k {
                    8 => (c.to == id).then_some(c.from),
                    _ => (c.from == id).then_some(c.to),
                })
                .collect();
            let next = if d > 0 { ends.first() } else { ends.last() };
            e.select(end(p, *next.context("Nothing is connected here")?)?);
            return Ok(describe(p, e.node));
        }
        _ => {
            let n = &mut p.nodes[at];
            let (i, s) = e.param(n).context("This node has no settings")?;
            let v = n.params[i];
            n.params[i] = match k {
                6 => s.default,
                _ => turn(s, v, d, k == 4)?,
            };
        }
    }
    Ok(String::new())
}

/// Move a setting by one click. Named choices go around; the rest stop.
pub(super) fn turn(s: &'static Spec, v: f32, d: i32, coarse: bool) -> Result<f32> {
    if let Some(to) = choices::settings::node(s, v) {
        return Ok(to?.round());
    }
    let d = d as f32;
    Ok(match s.unit {
        Unit::Choice(names) => cycle(v as usize, d as i32, names.len()) as f32,
        _ if s.whole() => {
            let size = match s.unit {
                Unit::Semitones => 12.,
                Unit::Cents => 10.,
                _ => 4.,
            };
            (v + d * if coarse { size } else { 1. }).clamp(s.min, s.max)
        }
        _ => s.value(s.norm(v) + d * if coarse { 0.05 } else { 0.005 }),
    })
}

fn node_row(p: &Patch, i: usize) -> choices::Row {
    choices::Row::new(format!("{} {}", i + 1, p.nodes[i].title())).id(p.nodes[i].id)
}
/// Move cable `at` to another of these. Steps go to the first of `options`
/// that the patch accepts.
fn rewire(
    p: &mut Patch,
    at: usize,
    options: &[Cable],
    row: impl Fn(&Cable) -> choices::Row,
) -> Result<()> {
    let old = p.cables[at];
    let fits = |c: &Cable| {
        let mut q = p.clone();
        q.cables[at] = *c;
        q.valid()
    };
    let mut all = vec![old];
    all.extend(options);
    let order = |c: &Cable| {
        let place = |id| p.index_of(id).unwrap_or(0);
        (place(c.from), c.output, place(c.to), c.input)
    };
    all.sort_by_key(order);
    let place = |c: &Cable| all.iter().position(|x| x == c);
    let step = || {
        let next = options.iter().find(|c| fits(c)).and_then(place);
        next.context("Nothing else can be connected here")
    };
    let name = |i: usize| {
        let why = (!fits(&all[i])).then_some("The patch cannot take this cable");
        row(&all[i]).refused(why)
    };
    let to = choices::choose(place(&old), all.len(), name, step)?;
    p.cables[at] = all[to];
    Ok(())
}

fn cables(e: &mut Editor, p: &mut Patch, k: usize, d: i32) -> Result<String> {
    if let 8 | 9 = k {
        let at = e.node(p).context("Add a node first")?;
        let here = &p.nodes[at];
        let count = p.nodes.len();
        let mut options = vec![];
        for i in others(at, if k == 8 { 1 } else { -1 }, count) {
            let (from, to) = if k == 8 {
                (here, &p.nodes[i])
            } else {
                (&p.nodes[i], here)
            };
            for input in 0..to.kind.info().ins.len() as u8 {
                for output in 0..from.kind.info().outs.len() as u8 {
                    options.push(Cable {
                        from: from.id,
                        output,
                        to: to.id,
                        input,
                        amount: 1.,
                    });
                }
            }
        }
        // Empty inputs come first; the sort keeps the order within each half.
        let taken = |c: &Cable| p.cables.iter().any(|b| (b.to, b.input) == (c.to, c.input));
        options.sort_by_key(taken);
        let mut why = None;
        for c in options {
            match p.connect(c) {
                Ok(i) => {
                    e.cable = i;
                    return Ok("Connected. Choose its ends and amount".into());
                }
                Err(e) => why = why.or(Some(e)),
            }
        }
        return Err(why.unwrap_or_else(|| anyhow::anyhow!("Nothing can be connected here")));
    }
    let at = e.cable(p).context("Connect two nodes first")?;
    let c = p.cables[at];
    let (from, to) = (end(p, c.from)?, end(p, c.to)?);
    let outs = |i: usize| p.nodes[i].kind.info().outs.len();
    let ins = |i: usize| p.nodes[i].kind.info().ins.len();
    let count = p.nodes.len();
    match k {
        0 => {
            let name = |id| p.index_of(id).map_or_else(String::new, |i| title(p, i));
            let row = |i: usize| {
                let c = p.cables[i];
                let text = format!("{} {} to {}", i + 1, name(c.from), name(c.to));
                choices::Row::new(text).id(i as u64)
            };
            e.cable = choices::pick(at, d, p.cables.len(), row)?;
        }
        1 | 2 => {
            // Whole hundredths, so repeated clicks land back where they began.
            let size = if k == 1 { 25. } else { 1. };
            let v = ((c.amount * 100.).round() + d as f32 * size) / 100.;
            p.cables[at].amount = v.clamp(-MAX_AMOUNT, MAX_AMOUNT);
        }
        3 => p.cables[at].amount = -c.amount,
        4..=7 => {
            let options: Vec<Cable> = match k {
                4 => others(from, d, count)
                    .flat_map(|i| (0..outs(i)).map(move |o| (i, o)))
                    .map(|(i, o)| Cable {
                        from: p.nodes[i].id,
                        output: o as u8,
                        ..c
                    })
                    .collect(),
                5 => others(c.output as usize, d, outs(from))
                    .map(|o| Cable {
                        output: o as u8,
                        ..c
                    })
                    .collect(),
                6 => others(to, d, count)
                    .flat_map(|i| (0..ins(i)).map(move |o| (i, o)))
                    .map(|(i, o)| Cable {
                        to: p.nodes[i].id,
                        input: o as u8,
                        ..c
                    })
                    .collect(),
                _ => others(c.input as usize, d, ins(to))
                    .map(|o| Cable {
                        input: o as u8,
                        ..c
                    })
                    .collect(),
            };
            let q = p.clone();
            let row = |c: &Cable| {
                let (id, port, outs) = match k {
                    4 | 5 => (c.from, c.output, true),
                    _ => (c.to, c.input, false),
                };
                let i = q.index_of(id).unwrap_or(0);
                let info = q.nodes[i].kind.info();
                let ports = if outs { info.outs } else { info.ins };
                let port = (ports.get(usize::from(port)).map_or("", |p| p.name), port);
                let row = choices::Row::new(port.0).id(u64::from(id) << 8 | u64::from(port.1));
                match k {
                    5 | 7 => row,
                    _ => row.within(format!("{} {}", i + 1, q.nodes[i].title())),
                }
            };
            rewire(p, at, &options, row)?;
        }
        10 => {
            let i = p.add(Node::new(Kind::Amp))?;
            let id = p.nodes[i].id;
            p.cables[at].to = id;
            p.cables[at].input = 0;
            p.connect(Cable {
                from: id,
                output: 0,
                amount: 1.,
                ..c
            })?;
            e.select(i);
            e.page = 0;
            return Ok("Amplifier inserted in the cable. Choose its type".into());
        }
        _ => {
            p.cables.remove(at);
            e.cable = at.saturating_sub(1);
            return Ok("Cable removed".into());
        }
    }
    Ok(String::new())
}

fn library(e: &mut Editor, p: &mut Patch, k: usize) -> Result<String> {
    let note = match k {
        0..=7 => {
            *p = instead(p, Patch::preset(k))?;
            if k < 4 {
                "Instrument loaded. It plays this track's notes"
            } else {
                "Effect loaded. It processes this track's audio"
            }
        }
        8 => {
            e.copied = Some(p.clone());
            return Ok("Patch copied. Select another track to paste it".into());
        }
        9 => {
            *p = instead(p, e.copied.clone().context("Copy a patch first")?)?;
            "Patch pasted"
        }
        10 => {
            let hears = |p: &Patch| p.nodes.iter().any(|n| n.kind == Kind::Output);
            ensure!(hears(p), "Add an audio out first, or every node would go");
            match p.tidy() {
                0 => return Ok("Every node reaches an audio out".into()),
                n => {
                    e.select(0);
                    return Ok(format!("Removed {n} nodes that could not be heard"));
                }
            }
        }
        _ => {
            *p = instead(p, Patch::default())?;
            "Patch cleared"
        }
    };
    e.select(0);
    e.cable = 0;
    Ok(note.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn patch(a: &Studio) -> &Patch {
        a.modular_patch().unwrap()
    }
    fn page(a: &mut Studio, page: usize) {
        while a.modular.page != page {
            a.modular_tool(0, 1).unwrap();
        }
    }
    /// Sixteen controls in four cards, all within the panel's text limits.
    fn check(a: &Studio) {
        let tools = a.modular_tools();
        assert_eq!(tools.len(), 16);
        for card in tools.chunks(4) {
            assert!(card.iter().all(|t| t.group == card[0].group));
        }
        for t in &tools {
            assert!(t.label.chars().count() <= 16, "{}", t.label);
            assert!(t.value.chars().count() <= 12, "{}: {}", t.label, t.value);
        }
    }

    #[test]
    fn every_control_is_safe_in_every_state() -> Result<()> {
        let mut a = Studio::new(None)?;
        let mut full = Patch::default();
        for kind in Kind::ALL.iter().cycle().take(32) {
            let _ = full.add(Node::new(*kind));
        }
        while full.nodes.len() < 32 {
            full.add(Node::new(Kind::Hold))?;
        }
        let starts = [99, 0, 2, 4, 5].map(Patch::preset);
        for start in starts.into_iter().chain([full]) {
            for p in 0..PAGES.len() {
                for i in 0..16 {
                    for d in [1, -1] {
                        a.now.session.tracks[0].lane.modular = start.clone();
                        a.modular = Editor {
                            page: p,
                            node: 99,
                            param: 99,
                            cable: 99,
                            copied: None,
                        };
                        check(&a);
                        for _ in 0..3 {
                            let _ = a.modular_tool(i, d);
                            assert!(patch(&a).valid());
                            check(&a);
                        }
                    }
                }
            }
        }
        assert!(a.modular_tool(16, 1).is_err());
        // Selection can outlive its track.
        a.now.track = 99;
        assert!(a.modular_tools().is_empty() && a.modular_tool(4, 1).is_err());
        a.now.session.tracks.clear();
        a.now.track = 0;
        assert!(a.modular_tools().is_empty() && a.modular_tool(1, 1).is_err());
        Ok(())
    }

    #[test]
    fn build_an_instrument_by_hand_and_undo_it() -> Result<()> {
        let mut a = Studio::new(None)?;
        a.modular_tool(6, 1)?;
        a.modular_tool(6, 1)?;
        // On to Audio out.
        while patch(&a).nodes[1].kind != Kind::Output {
            a.modular_tool(5, 1)?;
        }
        assert_eq!(patch(&a).nodes[1].kind, Kind::Output);
        assert!(patch(&a).enabled && !patch(&a).active());
        a.modular_tool(2, 1)?;
        page(&mut a, 1);
        a.modular_tool(12, 1)?;
        assert!(patch(&a).active());
        // An amplifier goes into the cable; an envelope opens it.
        a.modular_tool(14, 1)?;
        assert_eq!((a.modular.page, patch(&a).nodes.len()), (0, 3));
        a.modular_tool(6, 1)?;
        for _ in 0..3 {
            a.modular_tool(5, 1)?;
        }
        assert_eq!(patch(&a).nodes[3].kind, Kind::Envelope);
        page(&mut a, 1);
        a.modular_tool(12, 1)?;
        // It lands on the first free input and is then moved to the gain.
        for _ in 0..4 {
            if patch(&a).cables[2].to != 2 {
                a.modular_tool(10, 1)?;
            }
        }
        if patch(&a).cables[2].input != 1 {
            a.modular_tool(11, 1)?;
        }
        let c = patch(&a).cables[2];
        assert_eq!((c.from, c.to, c.input), (3, 2, 1));
        a.modular_tool(5, -1)?;
        assert_eq!(patch(&a).cables[2].amount, 0.75);
        a.modular_tool(7, 1)?;
        assert_eq!(patch(&a).cables[2].amount, -0.75);
        assert_eq!(patch(&a).voiced(), [true, false, true, true]);
        assert!(a.dirty());
        // Refused edits and mere navigation leave no undo step.
        let steps = a.undo.len();
        a.modular_tool(2, 1)?;
        a.modular_tool(4, 1)?;
        a.modular_tool(16, 1).unwrap_err();
        assert_eq!(a.undo.len(), steps);
        for _ in 0..steps {
            a.action(Undo)?;
        }
        assert_eq!(patch(&a), &Patch::default());
        assert!(!a.dirty());
        check(&a);
        Ok(())
    }

    #[test]
    fn loops_are_only_offered_through_a_delay() -> Result<()> {
        let mut a = Studio::new(None)?;
        page(&mut a, 2);
        a.modular_tool(8, 1)?;
        assert_eq!(patch(&a), &Patch::preset(4));
        // The echo's delay passes over every type that could not hold its loop.
        page(&mut a, 0);
        for _ in 0..3 {
            a.modular_tool(2, 1)?;
        }
        assert_eq!(patch(&a).nodes[a.modular.node].kind, Kind::Delay);
        a.modular_tool(5, 1)?;
        assert_eq!(patch(&a).nodes[3].kind, Kind::Output);
        assert!(a.status.contains("removed"));
        a.modular_tool(7, 1)?;
        assert!(patch(&a).valid() && patch(&a).nodes.len() == 6);
        Ok(())
    }

    #[test]
    fn copy_between_tracks_and_clear() -> Result<()> {
        let mut a = Studio::new(None)?;
        page(&mut a, 2);
        a.modular_tool(5, 1)?;
        a.modular_tool(12, 1)?;
        a.action(Select(1))?;
        check(&a);
        assert_eq!(patch(&a), &Patch::default());
        a.modular_tool(13, 1)?;
        assert_eq!(patch(&a), &Patch::preset(1));
        a.modular_tool(14, 1)?;
        assert_eq!(patch(&a), &Patch::preset(1));
        a.modular_tool(15, 1)?;
        // Only the addresses that were used stay behind.
        let empty = Patch {
            retired: 8,
            ..Patch::default()
        };
        assert_eq!(patch(&a), &empty);
        assert_eq!(a.now.session.tracks[0].lane.modular, Patch::preset(1));
        Ok(())
    }

    #[test]
    fn patches_survive_the_project_file() -> Result<()> {
        let mut a = Studio::new(None)?;
        page(&mut a, 2);
        a.modular_tool(7, 1)?;
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("modular.tcs");
        a.now.session.save(&path, false)?;
        let b = Studio::new(Some(&path))?;
        assert_eq!(patch(&b), &Patch::preset(3));
        Ok(())
    }
}

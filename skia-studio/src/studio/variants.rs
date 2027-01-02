// SPDX-License-Identifier: GPL-3.0-or-later
//! Several samples for one sound: files that are dropped together become
//! variants of a pad or of a zone, which notes play in turn or at random. And
//! the three free values of each slice, which modulators read.
use super::*;
use crate::audio::instruments::{Pad, TURNS, VALUES};

/// What becomes of files that are dropped together.
pub(super) const SEVERAL: [&str; 3] = ["Apart", "In turn", "At random"];

/// What a pad or zone gets from files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Joins {
    /// They take the place of what a pad has.
    Pad(usize),
    /// They come beside it.
    PadMore(usize),
    Zone(usize),
}
impl Joins {
    /// Whether files for both belong to one step.
    pub fn with(self, first: Self) -> bool {
        match (first, self) {
            (Self::Pad(a), Self::PadMore(b)) => a == b,
            (a, b) => a == b,
        }
    }
    pub fn kind(self) -> Kind {
        match self {
            Self::Zone(_) => Kind::Sampler,
            _ => Kind::Drums,
        }
    }
}

/// Zones that take turns with one, or share its chances, and itself.
pub(super) fn mates(zones: &[Zone], at: usize) -> Vec<usize> {
    let Some(z) = zones.get(at) else {
        return vec![];
    };
    let place = |z: &Zone| (z.low, z.high, z.soft, z.loud, z.late);
    let way = |z: &Zone| (z.turn > 0, z.chance.is_some());
    let all = zones.iter().enumerate();
    let alike = |o: &Zone| way(z) != (false, false) && way(o) == way(z) && place(o) == place(z);
    all.filter(|(i, o)| *i == at || alike(o))
        .map(|(i, _)| i)
        .collect()
}
/// Put samples beside a zone, so that its keys play one of them all.
fn join(
    p: &mut Patch,
    bank: &mut Bank,
    at: usize,
    all: Vec<sampler::Heard>,
    random: bool,
) -> Result<usize> {
    let model = p.zones.get(at).context("Select a zone")?.clone();
    let mut group = mates(&p.zones, at);
    let count = group.len() + all.len();
    ensure!(count <= TURNS as usize, "A zone has up to {TURNS} variants");
    ensure!(
        p.zones.len() + all.len() <= MAX_ZONES,
        "A sampler holds up to {MAX_ZONES} zones"
    );
    let end = group.last().map_or(at, |i| *i) + 1;
    for (k, heard) in all.into_iter().enumerate() {
        let mut z = model.clone();
        z.id = 0;
        z.name = heard.name.chars().take(80).collect();
        z.sample = bank.len() as u16;
        (z.start, z.end) = (0, heard.media.frames);
        // What belongs to the other recording.
        (z.repeat, z.fade, z.bounce) = (None, 0, false);
        (z.marks, z.tones, z.values) = (vec![], vec![], vec![]);
        z.beats = heard.beats();
        bank.push(heard.media);
        p.zones.insert(end + k, z);
        group.push(end + k);
    }
    // Zones after the place where they went in are not of the group.
    for (k, i) in group.iter().enumerate() {
        let z = &mut p.zones[*i];
        let share = |k: usize| k as f32 / count as f32;
        (z.turn, z.chance) = match random {
            true => (0, Some((share(k), share(k + 1)))),
            false => (k as u8 + 1, None),
        };
    }
    Ok(end)
}

impl Studio {
    /// Where a file goes that is dropped on a pad or a zone while files that
    /// come together are to be variants.
    pub(super) fn joins(&self, page: Page, pad: usize) -> Option<Joins> {
        if self.midi.inst.several.is_multiple_of(SEVERAL.len()) {
            return None;
        }
        let zones = self.inst()?.patch.zones.len();
        let chosen = self.midi.inst.zone;
        let to = match (page, self.hover) {
            (Page::Pads | Page::Mixer | Page::PadStretch, _) => {
                let busy =
                    |t: &Target| matches!(t, Target::Join(j) if Joins::PadMore(pad).with(*j));
                let e = &self.midi.inst;
                let waits = e.waiting.last().is_some_and(|w| busy(&w.1));
                match waits || e.job.as_ref().is_some_and(|j| busy(&j.target)) {
                    true => Joins::PadMore(pad),
                    false => Joins::Pad(pad),
                }
            }
            (Page::Zones | Page::ZoneStretch, Some(Action::Cell(i))) => Joins::Zone(i),
            (
                Page::Map,
                Some(Action::Sampler(
                    sampler::Part::Zone(i) | sampler::Part::Edge(i, _) | sampler::Part::Root(i),
                )),
            ) => Joins::Zone(i as usize),
            (Page::Wave | Page::Setup | Page::Slices | Page::ZoneStretch, _) => Joins::Zone(chosen),
            _ => return None,
        };
        match to {
            Joins::Zone(i) if i >= zones => None,
            to => Some(to),
        }
    }
    /// Choose one file for the pad or zone on show.
    pub(super) fn variant_browse(&mut self) -> Result<()> {
        let s = self.inst().context("Control changed")?;
        let to = match s.page {
            Page::Pads => Joins::PadMore(s.pad),
            _ => {
                ensure!(!s.patch.zones.is_empty(), "Add a sample first");
                Joins::Zone(s.zone)
            }
        };
        self.inst_browse(Target::Join(to))
    }
    pub(super) fn variants_step(&mut self, d: i32) -> Result<()> {
        let s = &mut self.midi.inst.several;
        *s = choices::pick(*s % SEVERAL.len(), d, SEVERAL.len(), |i| SEVERAL[i])?;
        self.status = match *s {
            0 => {
                "Files that are dropped together go apart: one pad after the other, or a zone each"
            }
            1 => "Files that are dropped together on a pad or zone take turns there",
            _ => "Files that are dropped together on a pad or zone are drawn at random there",
        }
        .into();
        Ok(())
    }
    /// Samples that were read become variants, in one step.
    pub(super) fn variants_take(&mut self, to: Joins, loaded: Vec<sampler::Heard>) -> Result<()> {
        let random = self.midi.inst.several % SEVERAL.len() == 2;
        let count = loaded.len();
        self.midi.inst.last = None;
        match to {
            Joins::Zone(at) => {
                let mut first = at;
                // A zone that has variants already stays with their way.
                self.patch_edit("", |p, bank| {
                    let random = match p.zones.get(at) {
                        Some(z) if z.turn > 0 => false,
                        Some(z) if z.chance.is_some() => true,
                        _ => random,
                    };
                    first = join(p, bank, at, loaded, random)?;
                    Ok(())
                })?;
                self.midi.inst.zone = first;
            }
            Joins::Pad(pad) | Joins::PadMore(pad) => {
                let fresh = matches!(to, Joins::Pad(_));
                self.patch_edit("", |p, bank| {
                    let was = p.pad(pad);
                    let sounds = p.at(crate::audio::instruments::pad_place(pad, 0)) as usize
                        == SAMPLE
                        && p.pad_model(pad) == 0;
                    let adds = !fresh && sounds && was.sample.is_some();
                    let mut all: Vec<u16> = match adds {
                        true => was.takes().collect(),
                        false => vec![],
                    };
                    ensure!(
                        all.len() + count <= Pad::VARIANTS,
                        "A pad has up to {} samples",
                        Pad::VARIANTS
                    );
                    let way = match was.variants.is_empty() || !adds {
                        true => random,
                        false => was.random,
                    };
                    let mut loaded = loaded.into_iter();
                    if !adds {
                        let heard = loaded.next().context("No sample")?;
                        put_sample(p, bank, pad, heard);
                        all.extend(p.pad(pad).sample);
                    }
                    for heard in loaded {
                        all.push(bank.len() as u16);
                        bank.push(heard.media);
                    }
                    p.pad_mut(pad).play(&all, way);
                    Ok(())
                })?;
                self.midi.inst.pad = pad;
            }
        }
        let all = self.inst().map_or(0, |s| variants_of(&s));
        self.status = format!("{} added   •   {}", plural(count, "variant"), said(all));
        Ok(())
    }
    /// The way that the variants on show are chosen.
    pub(super) fn variants_turn(&mut self, i: usize, d: i32) -> Result<()> {
        let s = self.inst().context("Control changed")?;
        let (page, pad, zone) = (s.page, s.pad, s.zone);
        ensure!(variants_of(&s) > 1, "Add a variant first");
        if page == Page::Pads {
            return self.inst_turn(i, "", |p| {
                let pad = p.pad_mut(pad);
                pad.random = !pad.random;
                Ok(())
            });
        }
        let _ = d;
        self.inst_turn(i, "", |p| {
            let group = mates(&p.zones, zone);
            let random = p.zones[zone].turn > 0;
            for (k, i) in group.iter().enumerate() {
                let share = |k: usize| k as f32 / group.len() as f32;
                let z = &mut p.zones[*i];
                (z.turn, z.chance) = match random {
                    true => (0, Some((share(k), share(k + 1)))),
                    false => (k as u8 + 1, None),
                };
            }
            Ok(())
        })
    }
    /// Take the last sample of a pad away, or the chosen zone out of its turn.
    pub(super) fn variant_drop(&mut self) -> Result<()> {
        let s = self.inst().context("Control changed")?;
        let (page, pad) = (s.page, s.pad);
        ensure!(
            page == Page::Pads && variants_of(&s) > 1,
            "There is no variant to take away"
        );
        self.midi.inst.last = None;
        self.patch_edit("Last variant removed", |p, _| {
            let was = p.pad(pad);
            let all: Vec<u16> = was.takes().collect();
            p.pad_mut(pad).play(&all[..all.len() - 1], was.random);
            Ok(())
        })
    }
    /// The controls for all this, in one card.
    pub(super) fn variants_tools(&self, s: &Shown<'_>) -> Vec<Tool> {
        let count = variants_of(s);
        let way = match (s.page, s.patch.zones.get(s.zone)) {
            _ if count < 2 => "-",
            (Page::Pads, _) => SEVERAL[1 + usize::from(s.patch.pad(s.pad).random)],
            (_, z) => SEVERAL[1 + usize::from(z.is_some_and(|z| z.chance.is_some()))],
        };
        let several = self.midi.inst.several % SEVERAL.len();
        vec![
            tool("Variants", "Files together", SEVERAL[several], several > 0),
            tool(
                "Variants",
                "Add variant",
                plural(count, "sample"),
                count > 1,
            ),
            tool("Variants", "Chosen", way, count > 1),
        ]
    }
    pub(super) fn variants_page(&mut self, k: usize, i: usize, d: i32) -> Result<()> {
        match k {
            0 => {
                self.variants_step(d)
            }
            1 if d < 0 => self.variant_drop(),
            1 => self.variant_browse(),
            _ => self.variants_turn(i, d),
        }
    }
}
fn said(count: usize) -> String {
    format!("{} in all   •   Ctrl+Z to undo", plural(count, "sample"))
}
/// Samples that the pad or zone on show has to choose from.
fn variants_of(s: &Shown<'_>) -> usize {
    match s.page {
        Page::Pads | Page::Mixer => {
            let pad = s.patch.pad(s.pad);
            let plays = s.patch.pad_model(s.pad) == 0
                && s.patch.at(crate::audio::instruments::pad_place(s.pad, 0)) as usize == SAMPLE;
            if plays {
                pad.takes().count()
            } else {
                0
            }
        }
        _ => mates(&s.patch.zones, s.zone).len(),
    }
}

// ----------------------------------------------------------- slice values

/// What `Studio` keeps for the list of slices.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cut {
    /// The slice that is chosen.
    pub slice: usize,
    /// Which of its values the pointer sets on the waveform.
    pub which: usize,
    /// The first row of the list, if there is room for as many.
    pub top: usize,
}
impl Studio {
    fn slice_now(&self) -> Result<(usize, usize, usize)> {
        let s = self.inst().context("Control changed")?;
        let z = s.patch.zones.get(s.zone).context("Add a sample first")?;
        let count = z.slices().len();
        let slice = self.midi.inst.more.cut.slice.min(count.saturating_sub(1));
        Ok((s.zone, slice, count))
    }
    pub(super) fn slice_values(&self, s: &Shown<'_>) -> Vec<Tool> {
        const CARD: &str = "Slice values";
        let z = s.patch.zones.get(s.zone);
        let count = z.map_or(0, |z| z.slices().len());
        let cut = self.midi.inst.more.cut;
        let slice = cut.slice.min(count.saturating_sub(1));
        let chosen = match count {
            0 => "-".into(),
            n => format!("{} of {n}", slice + 1),
        };
        let mut out = vec![tool(CARD, "Slice", chosen, false)];
        let worth = z.map_or([0.; VALUES], |z| z.worth(slice));
        for (i, v) in worth.into_iter().enumerate() {
            let name = format!("Value {}", i + 1);
            out.push(tool(CARD, &name, shown(v), v != 0.));
        }
        let drags = format!("Value {}", cut.which % VALUES + 1);
        out.push(tool(CARD, "On wave", drags, false));
        out
    }
    /// A control of that card, counted from its first.
    pub(in crate::studio) fn slice_value(&mut self, k: usize, at: usize, d: i32, fine: bool) -> Result<()> {
        let (zone, slice, count) = self.slice_now()?;
        match k {
            0 => {
                let name = |i: usize| (i + 1).to_string();
                self.midi.inst.more.cut.slice = choices::pick(slice, d, count, name)?;
                self.slice_said();
            }
            1..=VALUES => {
                let by = if fine { 0.01 } else { 0.05 } * d as f32;
                self.inst_turn(at, "", |p| {
                    let z = p.zones.get_mut(zone).context("Select a zone")?;
                    let next = ((z.worth(slice)[k - 1] + by) * 100.).round() / 100.;
                    z.set_worth(slice, k - 1, next);
                    Ok(())
                })?;
                self.slice_said();
            }
            _ => {
                let which = &mut self.midi.inst.more.cut.which;
                let name = |i: usize| format!("Value {}", i + 1);
                *which = choices::pick(*which % VALUES, d, VALUES, name)?;
                self.status = format!("Dragging a slice up and down sets value {}", *which + 1);
            }
        }
        Ok(())
    }
    pub(super) fn slice_said(&mut self) {
        let Ok((zone, slice, _)) = self.slice_now() else {
            return;
        };
        let Some(s) = self.inst() else { return };
        let v = s.patch.zones[zone].worth(slice).map(shown);
        self.status = format!("Slice {}   •   {}", slice + 1, v.join("   •   "));
    }
    /// A slice was pressed on the waveform or in the list.
    pub(in crate::studio) fn slice_press(&mut self, slice: usize, top: Option<usize>) {
        let cut = &mut self.midi.inst.more.cut;
        cut.slice = slice;
        cut.top = top.unwrap_or(cut.top);
        self.slice_said();
    }
    /// Turn the list.
    pub(super) fn slice_scroll(&mut self, rows: std::ops::RangeInclusive<usize>, up: f32) {
        let Ok((_, slice, count)) = self.slice_now() else {
            return;
        };
        let (first, last) = rows.into_inner();
        let room = last + 1 - first;
        let by = -(up * 3.).round() as i64;
        let top = (first as i64 + by).clamp(0, count.saturating_sub(room) as i64) as usize;
        let cut = &mut self.midi.inst.more.cut;
        (cut.top, cut.slice) = (top, slice.clamp(top, top + room - 1));
    }
}
/// A free value as it is shown.
pub fn shown(v: f32) -> String {
    match (v * 100.).round() as i32 {
        0 => "0%".into(),
        n => format!("{n:+}%"),
    }
}

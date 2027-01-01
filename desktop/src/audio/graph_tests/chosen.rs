// SPDX-License-Identifier: GPL-3.0-or-later
//! Songs of synths whose parts are chosen, with combined oscillators, tables of
//! their own and stacks of voices, moved by every modulator that voices have,
//! beside a plug-in whose notes move by themselves.
use super::{
    union::{export_and_return, heard_live, mover, quiet},
    *,
};
use crate::audio::{
    plugins::{studio_tests::studio, tests::setup},
    curves::{Dot, Drawing, Line},
    wavetable::{supply, Own},
};
use instruments::{Kind as I, Patch};
use std::collections::BTreeSet;

pub(in crate::audio) const SONGS: usize = 5;
/// Tracks of synths in each.
const MORE: usize = 4;

/// A few cycles that turn from one shape into another.
fn cycles(d: &mut Dice, long: bool) -> Result<Own> {
    let (count, size) = if long { (24, 2048) } else { (5, 256) };
    let rich = 1 + d.of(9);
    let mut pcm = vec![];
    for k in 0..count {
        let x = k as f32 / (count - 1) as f32;
        pcm.extend((0..size).map(|i| {
            let t = i as f32 / size as f32 * std::f32::consts::TAU;
            t.xsin() * (1. - x) + (t * (1 + rich) as f32).xsin() * x + (t * 2.).xcos() * 0.2
        }));
    }
    Own::new(if long { "Long" } else { "Short" }, &pcm, size)
}
/// Anything that came with these synths, and all that the one of parts has.
fn synth(d: &mut Dice, kind: I, turn: usize) -> Result<Patch> {
    let mut p = Patch::new(kind);
    let layout = kind.layout();
    for i in 0..layout.len() {
        let id = layout.id(i);
        // What came later has dice of its own, and the rest stays as it was.
        let fresh = id == "waves.moves" || further(&id);
        let some = !fresh && (kind == I::Parts || kind.added(&id));
        if some && !id.starts_with("out.") && d.one(3) {
            p.put(i, layout.param(i).plain(d.real()));
        }
    }
    for (id, count) in [
        ("osc.type", 7),
        ("filter.type", 7),
        ("filter_form.type", 4),
        ("amp_form.type", 4),
        ("pair.how", 8),
    ] {
        if let Some(i) = layout.find(id) {
            p.put(i, ((turn % count) as f32).min(layout.param(i).max));
        }
    }
    p.set("sub.level", d.real() * 50.);
    p.set("voice.count", 6.);
    p.set("stack.voices", 1. + d.of(5) as f32);
    for i in 0..2 {
        if !kind.tables().is_empty() && !d.one(3) {
            p.waves[i] = Some(cycles(d, i == 0)?);
        }
    }
    // Only one has a second oscillator.
    if kind == I::Parts {
        p.waves[1] = None;
    }
    further_still(&mut p, turn)?;
    Ok(p)
}
fn further(id: &str) -> bool {
    instruments::FURTHER.contains(&id.split('.').next().unwrap_or_default())
}
/// Supplied tables, smooth moves of their position, and the oscillators that
/// take the place of the first seven, every other time.
fn further_still(p: &mut Patch, turn: usize) -> Result<()> {
    let d = &mut Dice::new(9_300 + turn as u64);
    for w in p.waves.iter_mut().flatten() {
        if d.one(2) {
            *w = supply::own(d.of(supply::ALL.len())).context("a table")?.clone();
        }
    }
    p.set("waves.moves", d.of(2) as f32);
    if p.kind != I::Parts || turn.is_multiple_of(2) {
        return Ok(());
    }
    let layout = p.kind.layout();
    for i in (0..layout.len()).filter(|i| further(&layout.id(*i))) {
        if d.one(2) {
            p.put(i, layout.param(i).plain(d.real()));
        }
    }
    p.set("more.type", (1 + turn / 2 % 3) as f32);
    let mut at = 0.;
    let points = (0..3 + d.of(30)).map(|_| {
        at += d.real() as f64 * 0.03;
        Dot::new(at, d.real() as f64 * 2. - 1., [Line::Straight, Line::Hold][d.of(2)])
    });
    p.drawn = Some(Drawing::new(true, points.collect()).closed()?);
    Ok(())
}
pub(in crate::audio) fn song_of(n: usize) -> Result<Session> {
    let mut s = song(820 + n as u64)?;
    let d = &mut Dice::new(8_200 + n as u64);
    for i in 0..s.tracks.len() {
        s.tracks[i].lane.solo = false;
        for c in s.tracks[i].lane.curves.clone() {
            automation::settle(&mut s, Owner::Track(i), &c.param);
        }
    }
    s.routing.buses.iter_mut().for_each(|b| b.solo = false);
    let first = s.tracks.len();
    for k in 0..=MORE {
        let kind = match k {
            0 => I::Polysynth,
            1 => I::Wavetable,
            _ => I::Parts,
        };
        let mut seq = notes(d, k % 2 == 0);
        if k < MORE {
            seq.play_with(synth(d, kind, n * 2 + k % 2)?);
        }
        let mut t = match k {
            MORE => session::sequence_track("Choir".into(), seq, Voice::Saw, 0, &[])?,
            _ => session::sequence::instrument_track("Chosen".into(), seq, 0, vec![])?,
        };
        t.lane.volume = 0.4;
        if k == MORE {
            let mut choir = studio("choir");
            choir.stack = 1 + n as u8;
            t.lane.plugin = Some(choir);
        }
        if k == 1 {
            // The oscillator of the canvas reads tables of its own, too.
            let mut p = modular::Patch {
                enabled: true,
                ..Default::default()
            };
            let mut osc = modular::Node::new(modular::Kind::Wavetable);
            osc.waves = Some(cycles(d, false)?);
            let from = p.add(osc)?;
            let to = p.add(modular::Node::new(modular::Kind::Output))?;
            let (from, to) = (p.nodes[from].id, p.nodes[to].id);
            p.connect(modular::Cable {
                from,
                output: 0,
                to,
                input: 0,
                amount: 0.2,
            })?;
            t.lane.modular = p;
        }
        s.tracks.push(t);
    }
    s.settle_plugins();
    let groups = s.tracks.iter().map(|t| usize::from(t.lane.group)).max();
    let groups = groups.unwrap_or(0).max(s.extra_groups.len());
    s.extra_groups.resize(groups, 1.);
    for k in 0..=MORE {
        let owner = Owner::Track(first + k);
        let mut some = curves(d, &s, owner, 6);
        some.retain(|c| modulation::refusal(&s, owner, &c.param).is_none());
        for c in &some {
            automation::settle(&mut s, owner, &c.param);
        }
        s.tracks[first + k].lane.curves = some;
        let turn = (n * (MORE + 1) + k) * 2;
        let mut kinds = vec![Mover::Stack, Mover::Scan, Mover::Adsr];
        kinds.extend((turn..turn + 2).map(|i| Mover::ALL[i % Mover::ALL.len()]));
        for (i, kind) in kinds.into_iter().enumerate() {
            if kind.listens() {
                continue;
            }
            let mut m = Modulator::new(kind, Home::Instrument);
            if kind == Mover::Stack {
                m = m.with(&[("Spread", (n % 3) as f32), ("Random", (k % 2) as f32)]);
            }
            if kind == Mover::Scan {
                m.waves = Some(cycles(d, true)?);
            }
            mover(d, &mut s, owner, m, i)?;
        }
    }
    Ok(s)
}

#[test]
fn chosen_parts_tables_and_stacks_are_the_same_on_any_number_of_threads() -> Result<()> {
    let _dir = setup();
    let mut seen = BTreeSet::new();
    let mut heard = 0;
    for n in 0..SONGS {
        let s = song_of(n)?;
        for p in s.tracks.iter().filter_map(|t| t.lane.sequence.as_ref()) {
            let Some(p) = &p.patch else { continue };
            for id in [
                "osc.type",
                "filter.type",
                "filter_form.type",
                "amp_form.type",
                "pair.how",
                "more.type",
                "waves.moves",
            ] {
                seen.extend(p.get(id).map(|v| format!("{id} {v}")));
            }
            seen.extend((p.get("stack.voices") > Some(1.)).then(|| "stacked".into()));
        }
        assert!(!s.waves().is_empty());
        if !SLOW || n == 0 {
            let frames = if SLOW { 4_000 } else { 16_000 };
            heard += usize::from(assert_same(&s, n as u64 * 5, frames, 1)?);
        }
    }
    assert!(heard > 0);
    // Seven oscillators and filters, four envelopes twice, eight ways to pair,
    // three further oscillators or none, and two ways for a position to move.
    let all = 7 + 7 + 4 + 4 + 8 + 1 + 4 + 2;
    assert!(seen.len() >= all, "{seen:?}");
    Ok(())
}
#[test]
fn chosen_parts_tables_and_stacks_play_as_they_are_exported() -> Result<()> {
    let _dir = setup();
    for n in 0..if SLOW { 1 } else { SONGS } {
        let s = export_and_return(&song_of(n)?, n)?;
        if !SLOW {
            heard_live(&s, n)?;
        }
    }
    Ok(())
}
#[test]
fn chosen_parts_tables_and_stacks_take_nothing_from_the_heap() -> Result<()> {
    let _dir = setup();
    for n in 0..if SLOW { 1 } else { SONGS } {
        quiet(&song_of(n)?, n)?;
    }
    Ok(())
}

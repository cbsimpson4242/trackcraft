// SPDX-License-Identifier: GPL-3.0-or-later
//! Stem types with their trims, routes that go around the ends of a setting and
//! drawn curves with all the points there can be, for songs made up at random.
//! Each takes numbers of its own, so that the rest of a song is the same with
//! and without it.
use super::*;
use crate::audio::curves::{places, Dot, Drawing, Line, MOST};
use session::{folders::Row, stemtypes::Type};

/// Stem types on some tracks, folders and buses, and trims of them, some of
/// which move or are moved.
pub(super) fn types(d: &mut Dice, s: &mut Session) -> Result<()> {
    let mut all = Type::ALL.to_vec();
    all.push(Type::Named("Own".into()));
    for i in 0..s.tracks.len() {
        if !d.one(3) {
            s.set_type(Row::Track(i), Some(d.pick(&all)));
        }
    }
    for k in 0..s.folders.len() {
        if d.one(3) {
            s.set_type(Row::Folder(k), Some(d.pick(&all)));
        }
    }
    let ids: Vec<u16> = s.routing.buses.iter().map(|b| b.id).collect();
    for id in ids {
        if d.one(3) {
            s.set_bus_type(id, Some(d.pick(&all)))?;
        }
    }
    // The first type has a trim and the second a lane, and the others may.
    for (k, of) in s.types().used().into_iter().enumerate() {
        let param = automation::Param::Trim(of.clone());
        if k == 0 || d.one(2) {
            *s.routing.master.trims.gain_mut(&of) = d.real() * trim::MOST;
        }
        if k == 1 || d.one(2) {
            let points = (0..3)
                .map(|k| Point::new(k * 9_001, d.real(), Shape::Linear))
                .collect();
            automation::store(s, Owner::PROJECT, &param, points)?;
        }
    }
    Ok(())
}

/// Clips of audio on tracks with notes and clips of notes among audio, in the
/// arrangement and in slots. Some have been through the devices already, and
/// some tracks have nothing to play their notes with.
pub(super) fn kinds(d: &mut Dice, s: &mut Session) -> Result<()> {
    let keys = |t: &session::Track| t.takes_notes() && t.lane.midi.output.is_none();
    let from = s.tracks.iter().find(|t| keys(t)).cloned();
    for i in 0..s.tracks.len() {
        if d.one(3) || s.tracks[i].lane.midi.output.is_some() {
            continue;
        }
        let (other, c) = match (keys(&s.tracks[i]), &from) {
            (false, None) => continue,
            (false, Some(t)) => (t.clone(), t.lane.clips[0].clone()),
            (true, _) => {
                let t = noise(20_000 + d.of(30_000) as u64, d.next())?;
                let c = t.lane.clips[0].clone();
                (t, c)
            }
        };
        let old = s.tracks[i].takes_notes();
        for _ in 0..1 + d.of(2) {
            let mut c = Clip {
                start: d.of(40_000) as u64,
                ..s.graft(i, &other, &c)?
            };
            c.past = c.audio && d.one(3);
            s.tracks[i].lane.clips.push(c);
        }
        let slot = d.of(4).min(s.scene_count().max(1) - 1);
        s.paste_slot(&other, &c, i, slot)?;
        if !old && d.one(2) {
            s.tracks[i].lane.rest.instrument = false;
        }
        for c in s.tracks[i].lane.clips.iter_mut() {
            c.past |= c.audio && d.one(5);
        }
    }
    Ok(())
}

/// Lead a route around the ends of some setting on every track and bus that has
/// one whose ends meet, and draw what the drawn modulators repeat.
pub(super) fn circles(d: &mut Dice, s: &mut Session) -> Result<()> {
    let mut owners: Vec<Owner> = (0..s.tracks.len()).map(Owner::Track).collect();
    owners.extend(s.routing.buses.iter().map(|b| Owner::Bus(b.id)));
    for owner in owners {
        let mut round = automation::list(s, owner);
        round.retain(|p| {
            modulation::round::meets(p) && modulation::refusal(s, owner, p).is_none()
        });
        let all = modulation::all_mut(s, owner).context("no place")?;
        for m in all.list.iter_mut().filter(|m| m.kind == Mover::Drawn) {
            places::to_modulator(m, &hills(d))?;
        }
        let from = all.list.iter().map(|m| m.id).collect::<Vec<_>>();
        if !from.is_empty() && !round.is_empty() {
            let (from, to) = (d.pick(&from), d.pick(&round));
            // A modulator that would move itself is refused.
            let _ = modulation::assign(s, owner, from, 0, &to, 0.3 + d.real() * 0.7);
        }
        let all = modulation::all_mut(s, owner).context("no place")?;
        for r in all.list.iter_mut().flat_map(|m| &mut m.routes) {
            r.around = modulation::round::meets(&r.to);
        }
    }
    Ok(())
}
fn hills(d: &mut Dice) -> Drawing {
    let lines = [
        Line::Hold,
        Line::Straight,
        Line::Curved,
        Line::Smooth,
        Line::Bent,
    ];
    let dots = (0..MOST).map(|i| Dot {
        at: i as f64 / (MOST - 1) as f64,
        level: f64::from(d.real()),
        line: d.pick(&lines),
        bend: 0.25,
    });
    Drawing::new(false, dots.collect())
}

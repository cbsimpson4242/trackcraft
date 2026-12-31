// SPDX-License-Identifier: GPL-3.0-or-later
//! Stem types with their trims, routes that go around the ends of a setting,
//! drawn curves with all the points there can be and points with random ranges,
//! for songs made up at random.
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
/// Random ranges for half of the points of all curves and of all notes, and a
/// seed for them.
pub(super) fn ranges(d: &mut Dice, s: &mut Session) -> Result<()> {
    s.play.seed = d.next() as u32;
    let mut owners: Vec<Owner> = (0..s.tracks.len()).map(Owner::Track).collect();
    owners.extend(s.routing.buses.iter().map(|b| Owner::Bus(b.id)));
    owners.push(Owner::PROJECT);
    let roll = |d: &mut Dice, points: &mut Vec<Point>| {
        for p in points.iter_mut() {
            if d.one(2) {
                *p = p.ranged(0.01 + d.real() * 0.4, d.next() as u32);
            }
        }
    };
    for owner in owners {
        let all: Vec<_> = automation::curves(s, owner).iter().map(|c| c.param.clone()).collect();
        for param in all {
            // Automation clips keep curves of their own.
            if param == automation::Param::Tempo || s.held(owner, &param).is_some() {
                continue;
            }
            let mut points = automation::points(s, owner, &param).unwrap_or_default();
            roll(d, &mut points);
            automation::store(s, owner, &param, points)?;
        }
    }
    let bend = |d: &mut Dice, n: &mut session::Note| {
        for lane in Lane::ALL {
            let points = n.expression.points(lane);
            if points.is_empty() {
                continue;
            }
            // A little of the pitch goes a long way.
            let most = lane.widest() as usize / if lane == Lane::Pitch { 40 } else { 2 };
            let points = points.into_iter().map(|p| (p, d.of(most) as i16)).collect();
            n.expression.curves = n.expression.curves.with_ranges(lane, points);
        }
    };
    for t in &mut s.tracks {
        for c in t.lane.all_clips_mut() {
            c.curves.iter_mut().for_each(|c| roll(d, &mut c.points));
        }
        let notes = t.lane.sequence.iter_mut().flat_map(|q| &mut q.notes);
        notes.for_each(|n| bend(d, n));
    }
    Ok(())
}
/// A groove whose settings move, some of them under a relative curve as well.
pub(super) fn lilts(d: &mut Dice, s: &mut Session) -> Result<()> {
    use automation::{lilt::Beat, Layer, Param};
    s.play.groove.on = true;
    for b in Beat::ALL {
        for layer in [None, Some(Layer::Add)] {
            if !d.one(if layer.is_none() { 2 } else { 4 }) {
                continue;
            }
            let shapes = [Shape::Hold, Shape::Linear, Shape::Curve(0.4)];
            let points = (0..4u64).map(|k| {
                let at = k * 11_003 + d.of(9_000) as u64;
                let p = Point::new(at, d.real(), d.pick(&shapes));
                match d.one(2) {
                    true => p.ranged(0.05 + d.real() * 0.3, d.next() as u32),
                    false => p,
                }
            });
            let points = points.collect();
            automation::store(s, Owner::PROJECT, &Param::Groove(b).kind(layer), points)?;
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

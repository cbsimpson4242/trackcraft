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

/// Sources of their own for devices, modules of patches and modulators, and
/// for keys of channels: tracks and buses behind and ahead of their faders,
/// and the chain of the device. What would feed back stays as it was. A song
/// that hears an input plays in real time only, see `io/tests/keys.rs`.
/// Tells how many devices of the song listen to something of their own.
pub(super) fn keys(d: &mut Dice, s: &mut Session) -> Result<usize> {
    use crate::audio::{modular, plugins::Tap, routing::Key, sound};
    use session::listening::Who;
    let mut owners: Vec<Owner> = (0..s.tracks.len()).map(Owner::Track).collect();
    owners.extend(s.routing.buses.iter().map(|b| Owner::Bus(b.id)));
    // Two compressors in a row on one channel, each to go by another key.
    let on = d.pick(&owners);
    let rack = match on {
        Owner::Track(i) => &mut s.tracks[i].lane.sound,
        Owner::Bus(id) => {
            let at = s.routing.index(id).context("no bus")?;
            &mut s.routing.buses[at].effects
        }
        _ => unreachable!(),
    };
    rack.enabled = true;
    for kind in [sound::Kind::CompPlus, sound::Kind::Gate] {
        rack.insert(rack.len().checked_sub(1), sound::Module::new(kind))?;
    }
    let mut all: Vec<Who> = vec![];
    for owner in &owners {
        all.push(Who::Channel(*owner));
        let (rack, movers, track) = match *owner {
            Owner::Track(i) => (&s.tracks[i].lane.sound, &s.tracks[i].lane.modulation, Some(i)),
            Owner::Bus(id) => {
                let b = s.routing.bus(id).context("no bus")?;
                (&b.effects, &b.modulation, None)
            }
            _ => unreachable!(),
        };
        let way = Default::default();
        let devices = (0..rack.len()).filter_map(|i| rack.module(i));
        let keyed = devices.filter(|m| m.kind.takes_key());
        all.extend(keyed.map(|m| Who::Device(*owner, way, m.id)));
        let hears = movers.list.iter().filter(|m| m.kind.hears_sound());
        all.extend(hears.map(|m| Who::Modulator(*owner, way, m.id)));
        if let Some(i) = track {
            let nodes = s.tracks[i].lane.modular.nodes.iter();
            let nodes = nodes.filter(|n| n.kind == modular::Kind::Sidechain);
            all.extend(nodes.map(|n| Who::Module(i, way, n.id)));
        }
    }
    for who in all {
        let new = matches!(who, Who::Device(owner, ..) if owner == on);
        if !new && !d.one(3) {
            continue;
        }
        let tap = match d.of(8) {
            0 if who.takes_own() => Tap::OWN,
            _ => {
                let from = d.pick(&owners);
                let tap = s.source_of(from)?;
                let pre = d.one(2);
                let ahead = pre && who.takes_all() && matches!(tap.key, Key::Track(_));
                Tap {
                    pre,
                    first: ahead && d.one(3),
                    ..tap
                }
            }
        };
        let old = s.clone();
        s.listen(who, Some(tap))?;
        if routing::check(s).is_err() {
            *s = old;
        }
    }
    let own = s.listeners();
    let own = own.iter().filter(|l| !l.shared);
    Ok(own.filter(|l| matches!(l.who, Who::Device(..))).count())
}

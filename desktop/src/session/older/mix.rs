// SPDX-License-Identifier: GPL-3.0-or-later
//! Numbered groups, ducking and the room of each track, as buses.
//!
//! A group is a bus at the gain of the group, one for each place that its
//! tracks went to. A ducked track is turned down by the dynamics of its channel
//! or of a bus behind it, which follow the bus of its group. Where the fader of a
//! track moves, or something takes the track ahead of it, the room was ahead of
//! the fader as well, and is a device at the end of the chain. Else it is a bus
//! with the same impulse, which goes wherever the track goes and takes all that
//! is done to the track behind its fader, since the room was there as well.
use super::*;
use crate::audio::exact::Exact;
use crate::audio::routing::{self, Bus, Channel, Dynamics, Key, Mode, Output, Send, Side};
use crate::audio::sound::{self, impulse};

/// A send goes twice as far up as the room did.
pub(super) const ROOM: f32 = 0.5;
/// Whether a bus is the room of an older project.
pub(super) fn is_room(s: &Session, id: u16) -> bool {
    let first = s.routing.bus(id).and_then(|b| b.effects.module(0));
    first.is_some_and(impulse::is_first)
}

/// The address of the amount of that room, if it is a device of the track.
pub(super) fn inside(l: &Lane) -> Option<Param> {
    let all = (0..l.sound.len()).filter_map(|i| l.sound.module(i));
    let m = all.filter(|m| impulse::is_first(m)).find(|m| m.params[impulse::KEEP] == 1.)?;
    Some(Param::Module { module: m.id, kind: m.kind, param: 0 })
}
/// The device that plays it, with so much of everything else as is given.
fn hall(mix: f32, keep: bool) -> Result<sound::Module> {
    let mut hall = sound::Module::new(sound::Kind::Convolver);
    let set = [("Mix", mix), ("Space", (impulse::SPACES.len() - 1) as f32), ("Dry sound", f32::from(keep))];
    for (name, v) in set {
        let at = hall.kind.specs().iter().position(|x| x.name == name);
        hall.params[at.context("This device is not here")?] = v;
    }
    Ok(hall)
}

/// How a ducked track followed its group.
fn follower(key: Key) -> Dynamics {
    // These were given as a share of the way for each frame at 48 kHz.
    let ms = |share: f64| (-1000. / (RATE as f64 * (-share).xln_1p())) as f32;
    Dynamics {
        key,
        pre: false,
        mode: Mode::Duck,
        ratio: 6.,
        range_db: 60.,
        attack_ms: ms(0.01),
        release_ms: ms(0.0002),
        ..Dynamics::default()
    }
}
fn grouped(s: &Session, i: usize) -> bool {
    let l = &s.tracks[i].lane;
    l.bus || l.duck
}
fn roomy(s: &Session, i: usize) -> bool {
    s.tracks[i].lane.send != 0. || named(s, i, &Param::Room)
}
pub(super) fn uses(s: &Session, i: usize) -> bool {
    grouped(s, i) || roomy(s, i)
}

/// Who listens to a track, and where: behind its fader, or ahead of it.
fn heard(s: &Session, i: usize) -> [bool; 2] {
    let id = s.tracks[i].lane.routing.id;
    let mut out = [false; 2];
    for l in s.listeners() {
        if id != 0 && l.tap.key == Key::Track(id) && !l.tap.first {
            out[usize::from(l.tap.pre)] = true;
        }
    }
    out
}
/// The same for what it sends to buses, layers of its instrument included.
fn sends(s: &Session, i: usize) -> [bool; 2] {
    let l = &s.tracks[i].lane;
    let mut out = [false; 2];
    for send in &l.routing.sends {
        out[usize::from(send.pre)] = true;
    }
    let inner = l.lanes().into_iter().skip(1);
    for send in inner.flat_map(|l| &l.routing.sends) {
        out[usize::from(send.pre)] = true;
    }
    out
}
/// Some setting of a kind on a track moves.
fn moves(s: &Session, i: usize, of: impl Fn(&Param) -> bool) -> bool {
    let l = &s.tracks[i].lane;
    auto::params(l).into_iter().any(|p| of(p.base()))
        || launcher::sweeps::curves(&l.sweeps).any(|c| of(c.param.base()))
        || l.modulation.list.iter().flat_map(|m| &m.routes).any(|r| of(&r.to))
        || l.carried().into_iter().any(|p| of(p.base()))
}
/// A device of the track that would take the key of its channel.
fn asks(s: &Session, i: usize) -> bool {
    let lanes = s.tracks[i].lane.lanes().into_iter();
    lanes.flat_map(|l| (0..l.sound.len()).filter_map(|k| l.sound.module(k))).any(|m| m.asks() && m.tap.is_none())
}
fn trimmed(s: &Session, i: usize) -> bool {
    s.tracks[i].lane.stem.is_some() && !s.routing.master.trims.is_empty()
}

/// Why a group has to stay as it is.
fn group_refusal(s: &Session, members: &[usize], ducked: &[usize], gain: f32) -> Option<String> {
    let name = |i: usize| s.tracks[i].lane.name.clone();
    if !(0. ..=routing::MAX_GAIN).contains(&gain) {
        return Some(say("its gain is higher than a bus can have").into());
    }
    for &i in members {
        let c = &s.tracks[i].lane.routing;
        let [post, _] = sends(s, i);
        if gain != 1. && (post || heard(s, i)[0]) {
            return Some(told!("{what} is sent or listened to behind the gain of the group", what = name(i)));
        }
        if ducked.is_empty() {
            continue;
        }
        if c.dynamics.key != Key::None {
            return Some(told!("{what} has dynamics of its own, which the group did not hear", what = name(i)));
        }
        if c.side.is_some() {
            return Some(told!("{what} is on a side of the crossfader, which the group did not hear", what = name(i)));
        }
        if trimmed(s, i) {
            return Some(told!("{what} has the trim of a stem type, which the group did not hear", what = name(i)));
        }
    }
    None
}

/// What stands behind a track that is ducked or has a room.
struct Way {
    /// Its own dynamics have to go to a bus, since the room takes them too.
    lead: bool,
    /// It is ducked by the dynamics of its channel.
    here: bool,
    /// Its room is ahead of its fader.
    inside: bool,
}
fn way(s: &Session, i: usize, ducked: bool) -> std::result::Result<Way, String> {
    let room = roomy(s, i);
    let c = &s.tracks[i].lane.routing;
    let own = c.dynamics.key != Key::None;
    let [post, pre] = sends(s, i);
    let [near, far] = heard(s, i);
    let after = post || near;
    if room {
        let l = &s.tracks[i].lane;
        if !(0. ..=1.).contains(&l.send) {
            return Err(say("its amount is out of the usual range").into());
        }
        if let Some(why) = stuck(s, i, &Param::Room) {
            return Err(say(why).into());
        }
        // With its fader out of the way of the mixer, the room was ahead of it.
        let faded = moves(s, i, |p| matches!(p, Param::Volume | Param::Balance | Param::Mute));
        let taken = pre || far || spouts(s, i);
        let early = faded || taken || moves(s, i, |p| *p == Param::Room);
        // What a send to a bus would do otherwise.
        let typed = l.stem.clone().map(Param::Trim);
        let trims = &s.routing.master.curves;
        let why = if near || after && (own || ducked || moves(s, i, |p| matches!(p, Param::Send(_)))) {
            Some("the track is sent or listened to with its room")
        } else if own && moves(s, i, |p| matches!(p, Param::Sidechain(_))) {
            Some("the dynamics of the track move")
        } else if own && asks(s, i) {
            Some("the dynamics of the track are heard ahead of its fader as well")
        } else if typed.is_some_and(|t| trims.iter().any(|c| *c.param.base() == t)) {
            Some("the trim of its stem type moves")
        } else if c.sends.len() >= routing::MAX_SENDS {
            Some("the track has as many sends as fit")
        } else {
            None
        };
        // A pan gives each side something of the other one. Without it a place
        // ahead of a fader is as good as one behind it.
        if faded || taken || early && l.pan != 0. || why.is_some() && l.pan == 0. {
            if let Some(why) = behind(l) {
                return Err(say(why).into());
            }
            return duck_way(s, i, ducked, true);
        }
        if let Some(why) = why {
            return Err(say(why).into());
        }
        return Ok(Way { lead: own, here: false, inside: false });
    }
    duck_way(s, i, ducked, false)
}
/// What is at work between the devices of a track and its room.
fn behind(l: &Lane) -> Option<&'static str> {
    let slots = l.slots.iter().flatten().flatten();
    if l.fx != Fx::Dry || l.chain.iter().any(|d| d.enabled && d.fx != Fx::Dry) {
        Some("an effect of the first releases is behind the devices of the track")
    } else if l.plugin.as_ref().is_some_and(|p| !p.instrument()) {
        Some("a plug-in is behind the devices of the track")
    } else if l.clips.iter().chain(slots).any(|c| c.past) {
        Some("a clip comes in behind the devices of the track")
    } else if !l.sound.enabled && !l.sound.is_empty() {
        Some("the devices of the track are switched off")
    } else {
        None
    }
}
fn duck_way(s: &Session, i: usize, ducked: bool, inside: bool) -> std::result::Result<Way, String> {
    let own = s.tracks[i].lane.routing.dynamics.key != Key::None;
    let [post, pre] = sends(s, i);
    let [near, far] = heard(s, i);
    let after = post || near;
    let here = ducked && !own && !pre && !far && !asks(s, i);
    if ducked && !here && after {
        return Err(say("the track is sent or listened to both ahead of its ducking and behind it").into());
    }
    Ok(Way { lead: false, here, inside })
}
/// Layers of its instrument send to buses.
fn spouts(s: &Session, i: usize) -> bool {
    let l = &s.tracks[i].lane;
    l.rig.is_some() && l.lanes().into_iter().skip(1).any(|l| !l.routing.sends.is_empty())
}

/// Buses that were made, by what they are for.
#[derive(Default)]
struct Made {
    /// Group and where it goes.
    groups: Vec<(u16, Output, u16)>,
    keys: Vec<(u16, u16)>,
    ducks: Vec<(u16, Output, u16)>,
    rooms: Vec<(Output, Option<Side>, Option<stemtypes::Type>, u16)>,
}
fn bus<'a>(s: &'a mut Session, name: &str, output: Output) -> Result<&'a mut Bus> {
    // The same group may go to several places, and each has a bus of its own.
    let taken = |s: &Session, name: &str| s.routing.buses.iter().any(|b| b.name == name);
    let mut title = name.to_string();
    let mut n = 2;
    while taken(s, &title) {
        title = format!("{name} ({n})");
        n += 1;
    }
    let id = s.routing.add(&title)?;
    let at = s.routing.index(id).context("This bus is gone")?;
    let b = &mut s.routing.buses[at];
    b.output = output;
    Ok(b)
}
fn called(s: &Session, id: u16) -> String {
    s.routing.bus(id).map_or(String::new(), |b| b.name.clone())
}
fn feed(s: &mut Session, from: u16, to: u16) {
    if let Some(at) = s.routing.index(from) {
        s.routing.buses[at].sends.push(Send { bus: to, level: 1., pre: false });
    }
}
impl Made {
    fn group(&mut self, s: &mut Session, g: u16, output: Output) -> Result<u16> {
        if let Some(b) = self.groups.iter().find(|b| (b.0, b.1) == (g, output)) {
            return Ok(b.2);
        }
        let gain = s.group_gain(g);
        let b = bus(s, &told!("Group {number}", number = g + 1), output)?;
        b.gain = gain;
        let id = b.id;
        self.groups.push((g, output, id));
        Ok(id)
    }
    /// What ducked tracks follow: the bus of the group, or what several of them
    /// add up to.
    fn key(&mut self, s: &mut Session, g: u16) -> Result<Key> {
        if let Some(k) = self.keys.iter().find(|k| k.0 == g) {
            return Ok(Key::Bus(k.1));
        }
        let all: Vec<u16> = self.groups.iter().filter(|b| b.0 == g).map(|b| b.2).collect();
        let id = match all[..] {
            [one] => one,
            _ => {
                let id = bus(s, &told!("Group {number} together", number = g + 1), Output::Off)?.id;
                all.iter().for_each(|b| feed(s, *b, id));
                id
            }
        };
        self.keys.push((g, id));
        Ok(Key::Bus(id))
    }
    fn duck(&mut self, s: &mut Session, g: u16, output: Output) -> Result<u16> {
        if let Some(b) = self.ducks.iter().find(|b| (b.0, b.1) == (g, output)) {
            return Ok(b.2);
        }
        let key = self.key(s, g)?;
        let b = bus(s, &told!("Ducked by group {number}", number = g + 1), output)?;
        b.dynamics = follower(key);
        let id = b.id;
        self.ducks.push((g, output, id));
        Ok(id)
    }
    /// The room for a track that goes to `output`. One that is sent elsewhere
    /// as well has a room of its own, which goes there too.
    fn room(&mut self, s: &mut Session, i: usize, output: Output) -> Result<u16> {
        let l = &s.tracks[i].lane;
        let c = &l.routing;
        let (side, name) = (c.side, l.name.clone());
        let along: Vec<Send> = c.sends.iter().filter(|x| !x.pre).copied().collect();
        // A trim is ahead of the send already.
        let stem = l.stem.clone().filter(|_| s.routing.master.trims.is_empty());
        let same = |r: &&(Output, Option<Side>, Option<stemtypes::Type>, u16)| (r.0, r.1, &r.2) == (output, side, &stem);
        if let Some(r) = self.rooms.iter().find(same).filter(|_| along.is_empty()) {
            return Ok(r.3);
        }
        let own = !along.is_empty();
        let title = if own { told!("Room of {name}", name) } else { say("Room").into() };
        let b = bus(s, &title, output)?;
        b.effects.insert(None, hall(1., false)?)?;
        b.effects.enabled = true;
        (b.side, b.stem, b.sends) = (side, stem.clone(), along);
        let id = b.id;
        if !own {
            self.rooms.push((output, side, stem, id));
        }
        Ok(id)
    }
}

/// Let one track go the new way.
fn lead(s: &mut Session, made: &mut Made, i: usize, w: &Way, out: &mut Report) -> Result<()> {
    let l = &s.tracks[i].lane;
    let g = l.group;
    let name = &l.name.clone();
    let (member, ducked) = (l.bus, l.duck && !l.bus);
    let ducked = ducked && made.groups.iter().any(|b| b.0 == g);
    let first = l.routing.output;
    let mut to = first;
    if member {
        let id = made.group(s, g, first)?;
        to = Output::Bus(id);
        out.done.push(told!("{name}: its group is the bus “{called}”", name, called = called(s, id)));
    } else if ducked && !w.here {
        let id = made.duck(s, g, first)?;
        to = Output::Bus(id);
        out.done.push(told!("{name}: ducked by the dynamics of the bus “{called}”", name, called = called(s, id)));
    }
    if w.lead {
        // The room took the dynamics of the track as well.
        let dynamics = std::mem::take(&mut s.tracks[i].lane.routing.dynamics);
        let b = bus(s, &told!("{name} with its room", name), to)?;
        b.dynamics = dynamics;
        to = Output::Bus(b.id);
    }
    if w.inside {
        let l = &mut s.tracks[i].lane;
        let level = std::mem::take(&mut l.send) as f32;
        l.sound.insert(None, hall(level, true)?)?;
        l.sound.enabled = true;
        let to = inside(l).context("The room is gone")?;
        shift(s, i, &Move { from: Param::Room, to, low: 0., part: 1. });
        out.done.push(told!("{name}: its room is the last device of the track", name));
    } else if roomy(s, i) {
        let id = made.room(s, i, to)?;
        let l = &mut s.tracks[i].lane;
        let level = std::mem::take(&mut l.send) as f32;
        l.routing.sends.push(Send { bus: id, level, pre: false });
        let m = Move { from: Param::Room, to: Param::Send(id), low: 0., part: ROOM };
        shift(s, i, &m);
        out.done.push(told!("{name}: its room is the send to the bus “{called}”", name, called = called(s, id)));
    }
    let key = match ducked && w.here {
        true => Some(made.key(s, g)?),
        false => None,
    };
    let c: &mut Channel = &mut s.tracks[i].lane.routing;
    c.output = to;
    if let Some(key) = key {
        c.dynamics = follower(key);
        out.done.push(told!("{name}: ducked by the dynamics of its channel", name));
    }
    let l = &mut s.tracks[i].lane;
    (l.group, l.bus, l.duck) = (0, false, false);
    Ok(())
}

pub(super) fn renew(s: &mut Session, out: &mut Report) {
    let count = s.tracks.len();
    let mut used: Vec<u16> = (0..count).filter(|i| grouped(s, *i)).map(|i| s.tracks[i].lane.group).collect();
    used.sort_unstable();
    used.dedup();
    let mut made = Made::default();
    let mut done = vec![false; count];
    // A group is turned over as a whole or not at all.
    for g in used {
        let of = |s: &Session, i: usize| s.tracks[i].lane.group == g;
        let members: Vec<usize> = (0..count).filter(|i| of(s, *i) && s.tracks[*i].lane.bus).collect();
        let ducked: Vec<usize> = (0..count).filter(|i| of(s, *i) && s.tracks[*i].lane.duck && !s.tracks[*i].lane.bus).collect();
        let what = told!("Group {number}", number = g + 1);
        let follows = if members.is_empty() { &[][..] } else { &ducked[..] };
        let refused = group_refusal(s, &members, follows, s.group_gain(g));
        let all = || members.iter().chain(&ducked).copied();
        let ways = all().map(|i| {
            let named = |why| format!("{}: {why}", s.tracks[i].lane.name);
            way(s, i, follows.contains(&i)).map(|w| (i, w)).map_err(named)
        });
        let ways = match refused {
            Some(why) => Err(why),
            None => ways.collect::<std::result::Result<Vec<_>, _>>(),
        };
        all().for_each(|i| done[i] = true);
        match ways {
            Err(why) => out.keep(what, why),
            Ok(ways) => attempt(s, &mut made, &ways, &what, out),
        }
    }
    for i in (0..count).filter(|i| !done[*i]) {
        if !roomy(s, i) {
            continue;
        }
        let what = told!("The room of {name}", name = s.tracks[i].lane.name);
        match way(s, i, false) {
            Err(why) => out.keep(what, why),
            Ok(w) => attempt(s, &mut made, &[(i, w)], &what, out),
        }
    }
    if (0..count).all(|i| !grouped(s, i)) {
        (s.bus_gain, s.extra_groups) = (1., vec![]);
    }
}
/// Do it on a copy, which counts only if the project can play it.
fn attempt(s: &mut Session, made: &mut Made, ways: &[(usize, Way)], what: &str, out: &mut Report) {
    let marks = [made.groups.len(), made.keys.len(), made.ducks.len(), made.rooms.len()];
    let mut new = s.clone();
    let mut said = Report::default();
    let tried = ways
        .iter()
        .try_for_each(|(i, w)| lead(&mut new, made, *i, w, &mut said))
        .and_then(|()| routing::check(&new));
    match tried {
        Ok(()) => {
            *s = new;
            out.done.extend(said.done);
            out.rounded = true;
        }
        Err(e) => {
            made.groups.truncate(marks[0]);
            made.keys.truncate(marks[1]);
            made.ducks.truncate(marks[2]);
            made.rooms.truncate(marks[3]);
            out.keep(what, format!("{e:#}"));
        }
    }
}

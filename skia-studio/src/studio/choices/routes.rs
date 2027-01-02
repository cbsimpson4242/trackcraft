// SPDX-License-Identifier: GPL-3.0-or-later
//! Where tracks and buses can play and send to. What would feed back into
//! itself is worked out once for everything in the list, and not again for
//! every bus in it.
use super::*;
use crate::{
    audio::routing::{self, ring, Output, Send, MAX_BUSES, MAX_SENDS},
    studio::mixer::{sends_mut, Lane},
};
use std::collections::{HashMap, HashSet};

const RING: &str = "It is heard here already, so this would feed back into itself";
const LOOP: &str = "This would feed back into itself";

/// Buses by position, those of folders behind all others, and how many are not
/// of a folder.
fn buses(s: &Session) -> (Vec<usize>, usize) {
    let own: HashSet<u16> = s.folders.iter().map(|f| f.bus).collect();
    let all = 0..s.routing.buses.len();
    let (own, mut out): (Vec<_>, Vec<_>) = all.partition(|i| own.contains(&s.routing.buses[*i].id));
    let plain = out.len();
    out.extend(own);
    (out, plain)
}
fn bus_row(s: &Session, at: usize, plain: bool) -> Row {
    let b = &s.routing.buses[at];
    let group = if plain { "Buses" } else { "Folders" };
    Row::new(&b.name).within(group).id(b.id)
}

// ------------------------------------------------------------------ outputs

/// Everything that some tracks, or a bus, can play to.
pub(in crate::studio) struct Outputs {
    all: Vec<(Output, Row)>,
}
impl Studio {
    /// What these can play to, by position with the tracks first. `ports` are
    /// those of the audio device that are offered.
    pub(in crate::studio) fn outputs(
        &self,
        s: &Session,
        of: &[usize],
        now: Option<Output>,
    ) -> Outputs {
        let tracks = s.tracks.len();
        let heard = ring::within(s, of);
        let ring = |at: usize| match (heard.get(tracks + at), of.contains(&(tracks + at))) {
            (Some(true), true) => Some(LOOP),
            (Some(true), _) => Some(RING),
            _ => None,
        };
        // All that goes to the master goes through that bus.
        let main = s.routing.index(s.routing.main);
        let main = main.filter(|at| !of.contains(&(tracks + at)));
        let mut all = vec![(
            Output::Master,
            Row::new("Master").refused(main.and_then(ring)),
        )];
        let (order, plain) = buses(s);
        all.extend(order.iter().enumerate().map(|(k, at)| {
            let row = bus_row(s, *at, k < plain).refused(ring(*at));
            (Output::Bus(s.routing.buses[*at].id), row)
        }));
        let none = Row::new(self.output_name(Output::Off));
        all.push((Output::Off, none.within("No output")));
        let now = now.or_else(|| match of.first()? {
            i if *i < tracks => Some(s.tracks[*i].lane.routing.output),
            i => Some(s.routing.buses.get(i - tracks)?.output),
        });
        let ports = self.output_ports(now.unwrap_or_default());
        all.extend(ports.into_iter().map(|o| {
            let row = Row::new(self.output_name(o));
            (o, row.within("Outputs of the audio device"))
        }));
        Outputs { all }
    }
    /// Another one of them: what was taken from the list, or the next one that
    /// is possible.
    pub(in crate::studio) fn output_turn(
        &self,
        ways: &Outputs,
        now: Output,
        // Whether all that this is for play there.
        agree: bool,
        d: i32,
    ) -> Result<Output> {
        let all = &ways.all;
        let at = all.iter().position(|o| o.0 == now);
        let free = |i: usize| all[i].1.why.is_none();
        let step = || {
            let next = pass(at.unwrap_or(0), d, all.len(), free);
            next.context("Nothing else can be chosen without feedback")
        };
        let now = at.filter(|_| agree);
        Ok(all[choose(now, all.len(), |i| all[i].1.clone(), step)?].0)
    }
}

/// Another track, by its place.
pub(in crate::studio) fn track(s: &Session, now: usize, d: i32) -> Result<usize> {
    let name = |i: usize| Row::new(&s.tracks[i].lane.name).id(i as u64);
    pick(now, d, s.tracks.len(), name)
}
/// Another bus, by its place. With `from`, which is a channel by position, those
/// that it cannot be sent to cannot be taken.
pub(in crate::studio) fn bus(
    s: &Session,
    now: usize,
    d: i32,
    from: Option<usize>,
) -> Result<usize> {
    let n = s.routing.buses.len();
    let step = || (now as i64 + i64::from(d)).rem_euclid(n.max(1) as i64) as usize;
    if !listing() {
        return Ok(step());
    }
    let (order, plain) = buses(s);
    let heard = from.map(|i| ring::within(s, &[i])).unwrap_or_default();
    let closes = |at: usize| heard.get(s.tracks.len() + at) == Some(&true);
    let row = |k: usize| {
        let at = order[k];
        bus_row(s, at, k < plain).refused(closes(at).then_some(RING))
    };
    let place = order.iter().position(|at| *at == now);
    Ok(order[choose(place, n, row, || Ok(place.unwrap_or(0)))?])
}
// -------------------------------------------------------------------- sends

/// What a new send goes to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::studio) enum Goal {
    New,
    Bus(u16),
}
struct Goals {
    all: Vec<(Goal, Row)>,
    /// How many of them are no bus of a folder, with the new one.
    plain: usize,
}
/// The place of a strip among all channels, with the tracks first.
fn node(s: &Session, lane: Lane) -> Option<usize> {
    match lane {
        Lane::Track(i) | Lane::Layer(i, _) | Lane::Pad(i, ..) => Some(i),
        Lane::Folder(_, id) | Lane::Bus(id) => Some(s.tracks.len() + s.routing.index(id)?),
        Lane::Stem(_) => None,
    }
}
fn strip_name(s: &Session, lane: Lane) -> String {
    match lane {
        Lane::Track(i) | Lane::Layer(i, _) | Lane::Pad(i, ..) => {
            s.tracks.get(i).map_or(String::new(), |t| t.lane.name.clone())
        }
        Lane::Folder(_, id) | Lane::Bus(id) => {
            s.routing.bus(id).map_or(String::new(), |b| b.name.clone())
        }
        Lane::Stem(_) => String::new(),
    }
}
impl Goals {
    fn new(s: &mut Session, lanes: &[Lane]) -> Result<Self> {
        // Who of them sends to a bus already.
        let mut known: HashMap<u16, usize> = HashMap::new();
        for lane in lanes {
            let sends = sends_mut(s, *lane)?.iter().map(|x| x.bus);
            let sends: Vec<u16> = sends.collect();
            if sends.len() >= MAX_SENDS {
                // Of several, it is told which one is full.
                ensure!(lanes.len() > 1, "Up to {MAX_SENDS} sends");
                anyhow::bail!("Up to {MAX_SENDS} sends, which {} has", strip_name(s, *lane));
            }
            sends.into_iter().for_each(|b| *known.entry(b).or_default() += 1);
        }
        let of: Vec<usize> = lanes.iter().filter_map(|l| node(s, *l)).collect();
        let (tracks, heard) = (s.tracks.len(), ring::within(s, &of));
        let full = s.routing.buses.len() >= MAX_BUSES;
        let full = full.then(|| format!("There are {MAX_BUSES} buses, which is as many as there can be"));
        let mut all = vec![(Goal::New, Row::new("New bus").refused(full))];
        let (order, plain) = buses(s);
        let mut first = 1;
        for (k, at) in order.into_iter().enumerate() {
            let id = s.routing.buses[at].id;
            if known.get(&id) == Some(&lanes.len()) {
                continue;
            }
            let why = match (heard.get(tracks + at), of.contains(&(tracks + at))) {
                (Some(true), true) => Some(LOOP),
                (Some(true), _) => Some(RING),
                _ => None,
            };
            first += usize::from(k < plain);
            all.push((Goal::Bus(id), bus_row(s, at, k < plain).refused(why)));
        }
        Ok(Self { all, plain: first })
    }
    /// The one that is taken, or the next that nothing keeps from being fed.
    /// Without one it is a new bus. Those of folders already hold tracks.
    fn take(&self) -> Result<Goal> {
        let free = |i: &usize| self.all[*i].1.why.is_none();
        let step = || Ok((1..self.plain).find(free).unwrap_or(0));
        let at = choose(None, self.all.len(), |i| self.all[i].1.clone(), step)?;
        Ok(self.all[at].0)
    }
}
/// Send these to a bus, one and the same for all of them. Those that send there
/// already stay as they are.
pub(in crate::studio) fn add_sends(s: &mut Session, lanes: &[Lane]) -> Result<u16> {
    ensure!(!lanes.is_empty(), "Select a strip first");
    let bus = match Goals::new(s, lanes)?.take()? {
        Goal::Bus(id) => id,
        Goal::New => {
            let n = s.routing.buses.len() + 1;
            s.routing.add(&format!("Return {n}"))?
        }
    };
    for lane in lanes {
        let all = sends_mut(s, *lane)?;
        if all.iter().all(|x| x.bus != bus) {
            all.push(Send {
                bus,
                level: 0.5,
                pre: false,
            });
        }
    }
    routing::check(s)?;
    Ok(bus)
}
impl Studio {
    /// Add a send to the strip with the focus, and to all tracks that are
    /// chosen with it.
    pub(in crate::studio) fn send_add(&mut self) -> Result<()> {
        let n = self.mixer.at;
        let strip = self.mixer.strips.get(n).context("The master has no sends")?;
        let own = strip.lane;
        let chosen = self.chosen().0;
        let lanes = match own {
            Lane::Track(i) if chosen.contains(&i) => chosen.into_iter().map(Lane::Track).collect(),
            lane => vec![lane],
        };
        let count = lanes.len();
        let mut bus = 0;
        self.arrange_change("Add send", |s| {
            bus = add_sends(s, &lanes)?;
            Ok(())
        })?;
        self.mixer_refresh();
        let name = self.output_name(Output::Bus(bus));
        let sends = self.mixer.strips.get(n).map_or(&[][..], |s| &s.sends);
        let at = sends.iter().position(|x| x.0 == bus);
        self.mixer.spot = mixer::Spot::Send(at.unwrap_or(0));
        if count > 1 {
            let all = arrange::count(count, "track");
            self.status = format!("{all} send to {name}   •   Ctrl+Z to undo");
        }
        Ok(())
    }
}

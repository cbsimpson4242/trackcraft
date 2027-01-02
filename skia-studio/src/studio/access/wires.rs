// SPDX-License-Identifier: GPL-3.0-or-later
//! Who sends to whom and who listens to whom, as a list on each strip of the
//! mixer: where its sound goes, what comes in, what it listens to and by whom
//! it is heard. What goes together is found once after each edit.
use super::{
    model::{Row, Sheet, Way},
    names::{room, QUIET},
    tree::Role,
    *,
};
use crate::{
    audio::{
        automation::Owner,
        routing::{Key, Output, Send},
    },
    session::listening::Listener,
};
use mixer::{Lane, Part};

/// A track by its place, or a bus by its number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum End {
    Track(usize),
    Bus(u16),
}
fn end(o: Owner) -> Option<End> {
    Some(match o.host() {
        Owner::Track(i) | Owner::Clip(i, _) => End::Track(i),
        Owner::Bus(id) => End::Bus(id),
        Owner::Slot(..) => return None,
    })
}
#[derive(Clone, Copy, Debug)]
enum Wire {
    /// The whole sound of this one comes in.
    Output(End),
    /// A part of it, with the level and whether it is taken before the fader.
    Send(End, f32, bool),
    /// Another one listens here.
    Heard(Listener),
    /// Something on this one listens elsewhere.
    Hears(Listener),
}
/// What the lists were made of, and the connections of each strip.
#[derive(Default)]
pub(super) struct Wires {
    of: Option<(u64, usize)>,
    all: HashMap<End, Vec<Wire>>,
}

fn level(x: f32) -> String {
    let db = 20. * f64::from(x).max(1e-5).log10();
    match db <= QUIET {
        true => say("silent").into(),
        false => say::value(&told!("{db:.1} dB", db)),
    }
}

impl Studio {
    fn wire(&self) {
        let s = &self.now.session;
        let of = Some((self.now.id, s.tracks.len()));
        let mut w = self.access.wires.borrow_mut();
        if w.of == of {
            return;
        }
        let mut all: HashMap<End, Vec<Wire>> = HashMap::new();
        let mut put = |from: End, out: Option<Output>, sends: &[Send]| {
            if let Some(Output::Bus(id)) = out {
                all.entry(End::Bus(id)).or_default().push(Wire::Output(from));
            }
            for x in sends {
                let wire = Wire::Send(from, x.level, x.pre);
                all.entry(End::Bus(x.bus)).or_default().push(wire);
            }
        };
        for (i, t) in s.tracks.iter().enumerate() {
            put(End::Track(i), Some(t.lane.routing.output), &t.lane.routing.sends);
            for l in t.lane.layers() {
                put(End::Track(i), None, &l.routing.sends);
            }
        }
        for b in &s.routing.buses {
            put(End::Bus(b.id), Some(b.output), &b.sends);
        }
        let tracks = s.tracks.iter().enumerate().filter(|(_, t)| t.lane.routing.id != 0);
        let known: HashMap<u16, usize> = tracks.map(|(i, t)| (t.lane.routing.id, i)).collect();
        for l in s.listeners() {
            let to = match l.tap.key {
                Key::Track(id) => known.get(&id).map(|i| End::Track(*i)),
                Key::Bus(id) => Some(End::Bus(id)),
                _ => None,
            };
            if let Some(to) = to {
                all.entry(to).or_default().push(Wire::Heard(l));
            }
            if let Some(own) = end(l.who.owner()).filter(|_| l.tap.key != Key::Own) {
                all.entry(own).or_default().push(Wire::Hears(l));
            }
        }
        *w = Wires { of, all };
    }
    fn end_name(&self, e: End) -> String {
        match e {
            End::Track(i) => self.track_title(i),
            End::Bus(id) => self.key_name(Key::Bus(id)),
        }
    }
    /// The connections of the strips that are in view.
    pub(super) fn tell_wires(&self, s: &mut Sheet, hits: &[Hit]) {
        for h in hits {
            let Action::Strip(Part::Select(n)) = h.action else {
                continue;
            };
            let n = usize::from(n);
            let Some(x) = self.mixer.strips.get(n) else {
                continue;
            };
            let own = match x.lane {
                Lane::Track(i) => End::Track(i),
                Lane::Folder(_, id) | Lane::Bus(id) if id != 0 => End::Bus(id),
                _ => continue,
            };
            let key = format!("wires {own:?}");
            if s.known(&key).is_some() {
                continue;
            }
            self.wire();
            let mut rows: Vec<(String, Option<End>)> = vec![];
            let named = |id: u16| self.end_name(End::Bus(id));
            let routing = &self.now.session.routing;
            let (out, sends) = match own {
                End::Track(i) => {
                    let r = &self.now.session.tracks[i].lane.routing;
                    (r.output, &r.sends)
                }
                End::Bus(id) => match routing.buses.iter().find(|b| b.id == id) {
                    Some(b) => (b.output, &b.sends),
                    None => continue,
                },
            };
            rows.push(match out {
                Output::Bus(id) => (told!("Goes to {name}", name = named(id)), Some(End::Bus(id))),
                _ => (told!("Goes to {name}", name = x.output), None),
            });
            let early = |pre: bool| if pre { say(", before the fader") } else { "" };
            for k in sends {
                let text = told!(
                    "Sends to {name}, {level}{early}",
                    name = named(k.bus),
                    level = level(k.level),
                    early = lang::own(early(k.pre))
                );
                rows.push((text, Some(End::Bus(k.bus))));
            }
            let kept = self.access.wires.borrow();
            let session = &self.now.session;
            for w in kept.all.get(&own).into_iter().flatten() {
                rows.push(match w {
                    Wire::Output(e) => (told!("{name} comes in", name = self.end_name(*e)), Some(*e)),
                    Wire::Send(e, x, pre) => {
                        let name = self.end_name(*e);
                        let text = told!("{name} sends here, {level}{early}", name, level = level(*x), early = lang::own(early(*pre)));
                        (text, Some(*e))
                    }
                    Wire::Heard(l) => {
                        let (name, title) = (session.listener_name(l.who), session.listener_title(l.who));
                        (told!("{title} on {name} listens to it", title, name), end(l.who.owner()))
                    }
                    Wire::Hears(l) => {
                        let title = session.listener_title(l.who);
                        let text = told!("{title} listens to {name}", title, name = self.tap_name(&l.tap));
                        let to = session.source_owner(l.tap).and_then(end);
                        (text, to)
                    }
                });
            }
            let parent = s.rooms(&self.strip_room(n));
            let list = room(key.clone(), Role::List, "Connections");
            s.list(parent, &list, rows.len(), None, |i| {
                let (text, to) = &rows[i];
                let way = to.map_or(Way::None, Way::Wire);
                Row::new(format!("{key} {i}"), say::line(text), way)
            });
        }
    }
    /// Go to the strip at the other end.
    pub(super) fn wire_go(&mut self, to: End) -> Result<()> {
        let is = |x: &mixer::Strip| match (x.lane, to) {
            (Lane::Track(i), End::Track(k)) => i == k,
            (Lane::Folder(_, id) | Lane::Bus(id), End::Bus(k)) => id == k,
            _ => false,
        };
        let n = self.mixer.strips.iter().position(is);
        let n = n.context("Its strip is in a closed folder, or is not shown")?;
        self.focus_panel();
        self.mixer_select(n)?;
        self.status = self.end_name(to).into();
        Ok(())
    }
}

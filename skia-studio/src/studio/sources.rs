// SPDX-License-Identifier: GPL-3.0-or-later
//! What a device, a side input, a module or a modulator listens to: a list with
//! a search that is the same for all of them, and the page that shows who
//! listens to whom.
use super::{
    hosted::Feed,
    lists::Scope,
    palette::{Entry, Pick},
    *,
};
use crate::audio::{
    automation::Owner,
    io::Jack,
    plugins::{Plugin, Tap},
    routing::{self, Key, Place},
    sound::{
        overheard::{Keyhole, INSTRUMENT, PLAYER},
        Kind,
    },
};
use crate::bridge::Tool;
use session::{
    hosted::{Seat, Spot},
    listening::{Listener, Who},
    rig::Way,
};
use std::sync::Arc;

const NONE: &str = "Choose a device that listens to a key first";
const RING: &str = "This would feed back into itself";
pub(super) const HEAR: &str = "Hear key";
const FIRST: &str = "Choose what it listens to first";
/// Lines of the page at once.
pub(super) const LINES: usize = 8;
const SHOWS: [&str; 3] = ["Who hears it", "What it hears", "The whole project"];
const GROUP: &str = "Listening";
const PLACES: [(&str, bool, bool); 3] = [
    ("After fader", false, false),
    ("Before fader", true, false),
    ("Before devices", false, true),
];

/// What a window remembers of them.
#[derive(Default)]
pub(super) struct Sight {
    /// Which side input of a plug-in its page is about.
    pub side: usize,
    show: usize,
    top: usize,
}
#[derive(Default)]
pub(super) struct Sources {
    /// What the list that is open now is for.
    wants: Option<Who>,
    pub sight: Sight,
    /// The device whose key is on show, on the page with the keys.
    look: Option<(Who, Arc<Keyhole>)>,
    /// What the engine was told of it, by the mix that it was told to.
    sent: Option<(usize, Who)>,
    level: f32,
}
/// What a line of the list does.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Choice {
    /// The device goes by the signal that it works on.
    Without,
    Nothing,
    Tap(Tap),
    /// A track, which has no number yet if nobody listened to it so far.
    Track(usize),
}
struct Line {
    name: String,
    category: String,
    about: String,
    why: Option<&'static str>,
    choice: Choice,
    now: bool,
}

fn place(t: &Tap) -> usize {
    match (t.first, t.pre) {
        (true, _) => 2,
        (_, true) => 1,
        _ => 0,
    }
}
/// Places where the sound of a channel can be taken. A bus has no devices ahead
/// of its own, and the key of a channel has always had two.
fn places(who: Who, key: Key) -> usize {
    match who.takes_all() && matches!(key, Key::Track(_)) {
        true => 3,
        false => 2,
    }
}

impl Studio {
    // ------------------------------------------------------------ who listens

    /// The device, side input, module or modulator that the page in front is
    /// about, if it can listen to something.
    pub(super) fn source_here(&self) -> Option<Who> {
        let s = &self.now.session;
        match self.tab {
            Tab::Tools(6) if self.hosted_open() => {
                let (seat, _, p) = self.hosted_seat()?;
                let count = p.sides().len();
                (count > 0).then(|| Who::Side(seat, self.sources.sight.side.min(count - 1)))
            }
            Tab::Tools(6) => {
                let m = self.sound_at().1?;
                self.device_listens(m)
                    .then(|| Who::Device(self.sound_owner(), self.sound_way(), m.id))
            }
            Tab::Tools(5) if self.routes => self.routing_channel().map(Who::Channel),
            patch::PAGE => {
                let id = self.patch_listener()?;
                Some(Who::Module(self.now.track, self.way(), id))
            }
            Tab::Tools(modulation::PAGE) => {
                let m = self.sway_chosen().filter(|m| m.kind.hears_sound())?;
                Some(Who::Modulator(self.sway_owner()?, self.sway_way(), m.id))
            }
            _ => {
                let row = self.chosen_device()?;
                let l = s.tracks.get(self.now.track)?.lane.within(row.way.path())?;
                let owner = Owner::Track(self.now.track);
                match row.item {
                    nest::tree::Item::Module(id) => {
                        let m = l.sound.module(l.sound.index_of(id)?)?;
                        if m.hosted.as_ref().is_some_and(|p| !p.sides().is_empty()) {
                            let spot = Spot::Module(id);
                            let way = row.way;
                            return Some(Who::Side(Seat { owner, way, spot }, 0));
                        }
                        self.device_listens(m)
                            .then_some(Who::Device(owner, row.way, id))
                    }
                    _ => None,
                }
            }
        }
    }
    pub(super) fn source_place_refusal(&self) -> Option<&'static str> {
        let Some(who) = self.source_here() else {
            return Some(NONE);
        };
        let own = self.now.session.ear(who).filter(|_| self.keyed(who));
        let there = own.and_then(|t| self.now.session.source_owner(t));
        there.is_none().then_some(FIRST)
    }
    pub(super) fn listeners_refusal(&self) -> Option<&'static str> {
        let none = self.now.session.tracks.is_empty();
        none.then_some(commands::NO_TRACKS)
    }
    pub(super) fn device_listens(&self, m: &audio::sound::Module) -> bool {
        m.kind == Kind::Receiver || m.kind.takes_key()
    }
    pub(super) fn source_refusal(&self) -> Option<&'static str> {
        self.source_here().is_none().then_some(NONE)
    }
    /// It goes by a key now, and not by the signal that it works on.
    fn keyed(&self, who: Who) -> bool {
        let Who::Device(owner, way, id) = who else {
            return true;
        };
        let m = self.module_at(owner, way, id);
        m.is_some_and(|m| m.kind == Kind::Receiver || m.asks())
    }
    pub(super) fn module_at(
        &self,
        owner: Owner,
        way: Way,
        id: u16,
    ) -> Option<&audio::sound::Module> {
        let s = &self.now.session;
        let p = match owner.host() {
            Owner::Slot(..) => return None,
            Owner::Bus(id) => &s.routing.bus(id)?.effects,
            Owner::Track(i) | Owner::Clip(i, _) => &s.tracks.get(i)?.lane.within(way.path())?.sound,
        };
        p.module(p.index_of(id)?)
    }
    /// What it hears, with the key of its channel where that is it.
    fn source_heard(&self, who: Who) -> Option<Tap> {
        let s = &self.now.session;
        let own = s.ear(who);
        let shared = matches!(who, Who::Device(..)) && self.takes_channel(who);
        own.or_else(|| shared.then(|| s.channel_key(who.owner())).flatten())
            .filter(|_| self.keyed(who))
    }
    /// Without a source of its own it goes by the key of its channel.
    fn takes_channel(&self, who: Who) -> bool {
        let Who::Device(owner, way, id) = who else {
            return false;
        };
        let m = self.module_at(owner, way, id);
        m.is_some_and(|m| m.kind.takes_key())
    }

    // ----------------------------------------------------------------- words

    /// The source in words, and where it is taken.
    pub(super) fn tap_name(&self, t: &Tap) -> String {
        let name = match t.key {
            Key::Input(jack) => self.jack_name(true, jack),
            key => self.key_name(key),
        };
        match place(t) {
            0 => name,
            n => format!("{name}, {}", PLACES[n].0.to_lowercase()),
        }
    }
    /// What a control shows for something that can listen.
    pub(super) fn heard_name(&self, who: Who) -> String {
        if !self.keyed(who) {
            return "Own signal".into();
        }
        match self.now.session.ear(who) {
            Some(t) => self.tap_name(&t),
            None if self.takes_channel(who) => match self.now.session.channel_key(who.owner()) {
                Some(t) => format!("Channel: {}", self.tap_name(&t)),
                None => "Channel: nothing".into(),
            },
            None => "Nothing".into(),
        }
    }
    pub(super) fn source_place(&self, who: Who) -> &'static str {
        let t = self.now.session.ear(who).filter(|_| self.keyed(who));
        t.filter(|t| self.now.session.source_owner(*t).is_some())
            .map_or("—", |t| PLACES[place(&t)].0)
    }

    // ----------------------------------------------- side inputs of a plug-in

    /// The side input that the pages of a plug-in are about.
    pub(super) fn side_shown(&self, p: &Plugin) -> usize {
        self.sources.sight.side.min(p.sides().len().saturating_sub(1))
    }
    pub(super) fn side_source(&mut self, seat: Seat, p: &Plugin, d: i32) -> Result<()> {
        ensure!(
            !p.sides().is_empty(),
            "{} has no side-chain input",
            p.name()
        );
        self.source_tool(Who::Side(seat, self.side_shown(p)), d)
    }
    pub(super) fn side_tools(&self, seat: Seat, p: &Plugin, out: &mut Vec<Tool>) {
        const G: &str = "Side input";
        const ALL: [&str; 2] = ["Side inputs", "More side inputs"];
        let (all, at) = (p.sides(), self.side_shown(p));
        let who = Who::Side(seat, at);
        let none = all.is_empty();
        let or = |text: String| if none { "None".into() } else { text };
        let channels = all.get(at).map_or(0, |b| b.channels);
        let name = match all.len() {
            0 | 1 => or(p.side_name(at)),
            n => format!("{}, {} of {n}", p.side_name(at), at + 1),
        };
        let wide = match channels {
            0 => "Not in use",
            1 => "Mono",
            2 => "Stereo",
            _ => "Its first two",
        };
        out.extend([
            tool("Plug-in", "Side input", name, false),
            tool("Plug-in", "Input channels", or(wide.into()), false),
            tool(
                G,
                "Listens to",
                or(self.heard_name(who)),
                p.tap(at).is_some(),
            ),
            tool(G, "Taken", self.source_place(who), false),
            self.source_meter(G),
            tool(G, "Who listens", "Show", false),
        ]);
        let first = at / LINES * LINES;
        for i in 0..LINES {
            let group = ALL[i / 4];
            let k = first + i;
            out.push(match all.get(k) {
                Some(_) => {
                    let name = format!("{} {}", k + 1, p.side_name(k));
                    tool(group, &name, self.heard_name(Who::Side(seat, k)), k == at)
                }
                None => tool(group, "—", "", false),
            });
        }
    }
    pub(super) fn side_tool(&mut self, seat: Seat, p: &Plugin, k: usize, d: i32) -> Result<()> {
        let (count, at) = (p.sides().len(), self.side_shown(p));
        ensure!(count > 0, "{} has no side-chain input", p.name());
        let who = Who::Side(seat, at);
        match k {
            2 => {
                self.sources.sight.side = choices::pick(at, d, count, |i| p.side_name(i))?;
            }
            3 => {
                self.status = format!(
                    "{} of {} takes this many channels of what it listens to",
                    p.side_name(at),
                    p.name()
                );
            }
            4 => return self.source_tool(who, d),
            5 => return self.source_turn_place(who, d),
            6 => return self.source_hear(),
            7 => return self.listeners_open(seat.owner, 1),
            _ => {
                let k = at / LINES * LINES + k - 8;
                ensure!(k < count, "This plug-in has no further side input");
                self.sources.sight.side = k;
                return self.source_tool(Who::Side(seat, k), d);
            }
        }
        Ok(())
    }

    // -------------------------------------------------------------- the list

    pub(super) fn source_list(&mut self) -> Result<()> {
        let who = self.source_here().context(NONE)?;
        self.source_ask(who)
    }
    /// Open the list for something, wherever it is.
    pub(super) fn source_ask(&mut self, who: Who) -> Result<()> {
        self.editable()?;
        if who.takes_all() {
            self.ask_channels(true);
        }
        self.sources.wants = Some(who);
        self.show_list(Scope::Sources)
    }
    fn source_lines(&self, who: Who) -> Vec<Line> {
        let s = &self.now.session;
        let (own, keyed) = (s.ear(who), self.keyed(who));
        let line = |name: String, category: String, about: String, choice: Choice| Line {
            now: keyed
                && match choice {
                    Choice::Without => false,
                    Choice::Nothing => own.is_none(),
                    Choice::Tap(t) => own == Some(t),
                    Choice::Track(_) => false,
                },
            name,
            category,
            about,
            why: None,
            choice,
        };
        let mut all = vec![];
        if self.takes_channel(who) {
            let mut without = line(
                "Its own signal".into(),
                "No key".into(),
                "The device listens to what it works on".into(),
                Choice::Without,
            );
            without.now = !keyed;
            all.push(without);
            let name = match s.channel_key(who.owner()) {
                Some(t) => format!("Key of the channel: {}", self.tap_name(&t)),
                None => "Key of the channel, which has none yet".into(),
            };
            let about = "What every device here hears that has no source of its own";
            all.push(line(name, "Channel".into(), about.into(), Choice::Nothing));
        } else {
            let about = match who {
                Who::Modulator(..) => "The modulator follows the sound of its own device",
                _ => "It hears silence",
            };
            all.push(line(
                "Nothing".into(),
                "No source".into(),
                about.into(),
                Choice::Nothing,
            ));
        }
        if who.takes_own() {
            all.push(line(
                self.key_name(Key::Own),
                "Own chain".into(),
                "What comes into this chain, before any device has changed it".into(),
                Choice::Tap(Tap::OWN),
            ));
        }
        // Where the present one is taken, in front of all the others.
        if let Some(t) = own.filter(|t| s.source_owner(*t).is_some()) {
            for &(name, pre, first) in &PLACES[..places(who, t.key)] {
                all.push(line(
                    format!("{}, {}", self.key_name(t.key), name.to_lowercase()),
                    "Where".into(),
                    "The same source, taken here".into(),
                    Choice::Tap(Tap { pre, first, ..t }),
                ));
            }
        }
        let (tracks, from) = (s.tracks.len(), who.owner().host());
        let node = match from {
            Owner::Slot(..) => None,
            Owner::Track(i) | Owner::Clip(i, _) => Some(i),
            Owner::Bus(id) => s.routing.index(id).map(|b| tracks + b),
        };
        let closing = match node.filter(|_| !who.aside()) {
            Some(node) => routing::ring::closing(s, node),
            None => vec![],
        };
        let heard = own.and_then(|t| s.source_owner(t));
        let mut channel = |i: usize, name: &str, category: String, owner: Owner, choice: Choice| {
            let same = owner == from;
            if same && !who.aside() {
                return;
            }
            let mut l = line(name.into(), category, String::new(), choice);
            l.about = match (same, &who) {
                (true, _) => "This channel, behind everything on it. One block late".into(),
                (_, Who::Device(..) | Who::Channel(_)) => "Its whole sound".into(),
                (_, who) if who.aside() => "Its whole sound, one block late".into(),
                _ => "Its whole sound".into(),
            };
            l.why = closing.get(i).is_some_and(|c| *c).then_some(RING);
            l.now = keyed && heard == Some(owner);
            all.push(l);
        };
        for (i, t) in s.tracks.iter().enumerate() {
            let category = format!("Track {}", i + 1);
            channel(i, &t.lane.name, category, Owner::Track(i), Choice::Track(i));
        }
        for (i, b) in s.routing.buses.iter().enumerate() {
            let choice = Choice::Tap(Tap::at(Key::Bus(b.id)).unwrap_or(Tap::NOTHING));
            channel(tracks + i, &b.name, "Bus".into(), Owner::Bus(b.id), choice);
        }
        if who.takes_all() {
            for jack in self.source_jacks(own.and_then(|t| t.jack())) {
                let mut l = line(
                    self.jack_name(true, jack),
                    "Input".into(),
                    "An input of the audio device, as it comes in".into(),
                    Choice::Tap(Tap::input(jack)),
                );
                if self.control.net.guard.is_some() {
                    l.why = Some("Choose inputs at the program itself");
                }
                all.push(l);
            }
        }
        all
    }
    /// Inputs of the device, favourites first, whole and channel by channel, and
    /// the one that is used even if it is hidden or not there.
    pub(super) fn source_jacks(&self, used: Option<Jack>) -> Vec<Jack> {
        let mut all = self.port_choice(true);
        all.extend(self.port_singles(true));
        all.extend(used);
        let mut out = vec![];
        for jack in all {
            if !out.contains(&jack) {
                out.push(jack);
            }
        }
        out
    }
    pub(super) fn source_entries(&self, why: Option<&'static str>) -> Vec<Entry> {
        let Some(who) = self.sources.wants else {
            return vec![];
        };
        let entry = |(i, l): (usize, Line)| Entry {
            name: l.name,
            category: l.category,
            about: match l.now {
                true => format!("Heard now   •   {}", l.about),
                false => l.about,
            },
            keys: String::new(),
            why: why.or(l.why),
            pick: Pick::Listed(Scope::Sources, i),
        };
        let lines = self.source_lines(who).into_iter();
        lines.enumerate().map(entry).collect()
    }
    /// The row to begin on: the source that is heard now.
    pub(super) fn source_start(&self) -> usize {
        let who = self.sources.wants;
        let lines = who.map(|who| self.source_lines(who)).unwrap_or_default();
        lines.iter().position(|l| l.now).unwrap_or(0)
    }
    pub(super) fn source_run(&mut self, n: usize, name: &str) -> Result<()> {
        const GONE: &str = "This is no longer available";
        let who = self.sources.wants.context(GONE)?;
        let lines = self.source_lines(who);
        let line = lines.get(n).filter(|l| l.name == name).context(GONE)?;
        self.source_put(who, line.choice)
    }
    fn source_put(&mut self, who: Who, choice: Choice) -> Result<()> {
        let was = self.now.session.ear(who);
        self.saying = Some(self.source_words(who).into());
        let done = self.change(|s, _, _| {
            let tap = match choice {
                Choice::Without => {
                    s.listen(who, None)?;
                    return s.unkey(who);
                }
                Choice::Nothing => None,
                Choice::Tap(t) => Some(t),
                Choice::Track(i) => {
                    // It is taken where the one before was.
                    let t = s.source_of(Owner::Track(i))?;
                    Some(match was {
                        Some(w) if s.source_owner(w).is_some() => Tap { key: t.key, ..w },
                        _ => t,
                    })
                }
            };
            let tap = match (choice, was) {
                (Choice::Tap(t), Some(w))
                    if matches!(t.key, Key::Bus(_))
                        && t.key != w.key
                        && s.source_owner(w).is_some() =>
                {
                    Some(Tap { pre: w.pre, ..t })
                }
                _ => tap,
            };
            s.listen(who, tap)
        });
        self.saying = None;
        done?;
        self.wires_noted();
        self.source_say(who);
        Ok(())
    }
    /// What undo calls it.
    fn source_words(&self, who: Who) -> &'static str {
        match who {
            Who::Side(..) => "Side-chain source",
            _ => "Key source",
        }
    }
    fn source_say(&mut self, who: Who) {
        let title = self.now.session.listener_title(who);
        let late = match self.source_heard(who) {
            Some(t) if t.jack().is_some() => ", as late as the audio device needs",
            Some(_) if who.aside() => ", one block late",
            _ => "",
        };
        self.status = format!(
            "{title} listens to: {}{late}   •   Ctrl+Z to undo",
            self.heard_name(who)
        );
    }
    /// Another place at the same channel.
    pub(super) fn source_turn_place(&mut self, who: Who, d: i32) -> Result<()> {
        let was = self.now.session.ear(who).filter(|_| self.keyed(who));
        let was = was.filter(|t| self.now.session.source_owner(*t).is_some());
        let was = was.context(FIRST)?;
        let n = places(who, was.key);
        let next = choices::pick(place(&was), d, n, |i| PLACES[i].0)?;
        let (_, pre, first) = PLACES[next];
        self.saying = Some("Side-chain tap".into());
        let done = self.change(|s, _, _| s.listen(who, Some(Tap { pre, first, ..was })));
        self.saying = None;
        done?;
        self.source_say(who);
        Ok(())
    }
    pub(super) fn source_place_now(&mut self) -> Result<()> {
        let who = self.source_here().context(NONE)?;
        self.editable()?;
        self.source_turn_place(who, 1)
    }
    /// The next channel, without the list.
    pub(super) fn heard_step(&mut self, who: Who, d: i32) -> Result<()> {
        let was = self.now.session.ear(who);
        self.saying = Some(self.source_words(who).into());
        let done = self.turn_source(who.owner(), was, d, &|s, tap| s.listen(who, tap));
        self.saying = None;
        done
    }
    /// What a control for the source does: a click opens the list, and a right
    /// click goes back one.
    pub(super) fn source_tool(&mut self, who: Who, d: i32) -> Result<()> {
        if choices::listing() {
            return self.source_choose(who);
        }
        match d > 0 {
            true => self.source_ask(who),
            false => self.heard_step(who, d),
        }
    }

    /// The same list at the control itself.
    fn source_choose(&mut self, who: Who) -> Result<()> {
        self.editable()?;
        if who.takes_all() {
            self.ask_channels(true);
        }
        let lines = self.source_lines(who);
        let now = lines.iter().position(|l| l.now);
        let row = |i: usize| {
            let l = &lines[i];
            let (group, id) = match l.choice {
                Choice::Track(i) => ("Tracks", Some(i as u64)),
                Choice::Tap(t) if l.category != "Where" => match t.key {
                    Key::Bus(id) => ("Buses", Some(u64::from(id))),
                    Key::Input(_) => ("Inputs of the audio device", None),
                    _ => ("", None),
                },
                Choice::Tap(_) => ("Where it is taken", None),
                _ => ("", None),
            };
            let row = choices::Row::new(&l.name).within(group).refused(l.why);
            choices::Row { id, ..row }
        };
        let at = choices::choose(now, lines.len(), row, || Ok(now.unwrap_or(0)))?;
        self.source_put(who, lines[at].choice)
    }

    // ----------------------------------------------------------- the key itself

    /// The device whose key can be heard and measured now.
    fn source_open(&self) -> Option<Who> {
        if self.tab != Tab::Tools(6) || self.layout.mixing() {
            return None;
        }
        let who = self.source_here()?;
        let now = self.keyed(who) && self.source_heard(who).is_some();
        (now && matches!(who, Who::Device(..) | Who::Side(..))).then_some(who)
    }
    /// Follow the page. The key is heard no longer once that is left.
    pub(super) fn source_tick(&mut self, decay: f32) {
        let who = self.source_open();
        if self.sources.look.as_ref().map(|l| l.0) != who {
            let side = |who| match who {
                Who::Side(_, at) => at,
                _ => 0,
            };
            self.sources.look = who.map(|who| (who, Arc::new(Keyhole::new(side(who)))));
            self.sources.level = 0.;
        }
        let s = &mut self.sources;
        let Some(play) = self.handplay.sounding(&self.play) else {
            (s.sent, s.level) = (None, 0.);
            return;
        };
        let mix = std::ptr::from_ref(play.routing()) as usize;
        let want = who.map(|who| (mix, who));
        if s.sent != want {
            let place = |who: Who| {
                let place = match who.owner().host() {
                    Owner::Slot(..) => return None,
                    Owner::Bus(id) => Place::Bus(self.now.session.routing.index(id)?),
                    Owner::Track(i) | Owner::Clip(i, _) => Place::Track(i),
                };
                let id = match who {
                    Who::Side(Seat { spot, .. }, _) => match spot {
                        Spot::Module(id) => id,
                        Spot::Own => INSTRUMENT,
                        Spot::Player(at) => PLAYER - at as u16,
                    },
                    Who::Device(.., id) => id,
                    _ => return None,
                };
                Some((place, who.way(), id))
            };
            let one = s.look.iter().filter_map(|(who, hole)| {
                let (place, way, id) = place(*who)?;
                Some((place, way, id, hole.clone()))
            });
            play.look(one.collect());
            s.sent = want;
        }
        let peak = s.look.as_ref().map_or(0., |l| l.1.peak());
        s.level = peak.max(s.level * decay);
    }
    pub(super) fn source_hears(&self) -> bool {
        self.sources.look.as_ref().is_some_and(|l| l.1.hears())
    }
    /// Its loudness, and whether it is heard now.
    pub(super) fn source_meter(&self, group: &'static str) -> Tool {
        let on = self.source_hears();
        let db = 20. * self.sources.level.max(1e-9).log10();
        let level = match (&self.sources.look, self.handplay.sounding(&self.play)) {
            (Some(_), Some(_)) if db > -90. => format!("{db:.0} dB"),
            (Some(_), Some(_)) => "Silent".into(),
            _ => "—".into(),
        };
        let text = if on { "On" } else { "Off" };
        let mut t = tool(group, HEAR, format!("{text}  {level}"), on);
        t.level = ((db + 60.) / 60.).clamp(0., 1.);
        t
    }
    pub(super) fn source_hear_refusal(&self) -> Option<&'static str> {
        match self.source_open() {
            Some(_) => None,
            None if self.source_here().is_some() => Some(FIRST),
            None => Some("Open the page of a device that listens to a key first"),
        }
    }
    /// Hear the key in the place of the device, and the device again.
    pub(super) fn source_hear(&mut self) -> Result<()> {
        if let Some(why) = self.source_hear_refusal() {
            anyhow::bail!(why);
        }
        self.source_tick(0.);
        let (who, hole) = self.sources.look.as_ref().context(FIRST)?;
        let on = !hole.hears();
        hole.hear(on);
        let title = self.now.session.listener_title(*who);
        self.status = match on {
            true => format!("The key of {title} is heard in its place, until you leave this page"),
            false => format!("{title} is heard again"),
        };
        Ok(())
    }

    // ---------------------------------------------------- who listens to whom

    /// The channel that the routing page is about.
    fn routing_channel(&self) -> Option<Owner> {
        let s = &self.now.session;
        match self.routing.about_bus() {
            true => {
                let at = self.routing.bus(&s.routing)?;
                Some(Owner::Bus(s.routing.buses[at].id))
            }
            false => (self.now.track < s.tracks.len()).then_some(Owner::Track(self.now.track)),
        }
    }
    /// Those that hear a channel, that are on it, or all of them.
    pub(super) fn listeners_of(&self, owner: Owner, show: usize) -> Vec<Listener> {
        self.listeners_among(&self.now.session.listeners(), owner, show)
    }
    pub(super) fn listeners_among(
        &self,
        all: &[Listener],
        owner: Owner,
        show: usize,
    ) -> Vec<Listener> {
        let key = match owner.host() {
            Owner::Slot(..) => Key::None,
            Owner::Bus(id) => Key::Bus(id),
            Owner::Track(i) | Owner::Clip(i, _) => {
                let t = self.now.session.tracks.get(i);
                Key::Track(t.map_or(0, |t| t.lane.routing.id))
            }
        };
        let fits = |l: &&Listener| match show {
            0 => l.tap.key == key && key != Key::Track(0),
            1 => l.who.owner().host() == owner,
            _ => true,
        };
        all.iter().filter(fits).copied().collect()
    }
    pub(super) fn listeners_page(&self) -> Vec<Tool> {
        let s = &self.now.session;
        let owner = self.routing_channel();
        let show = self.sources.sight.show % SHOWS.len();
        let all = owner.map(|o| self.listeners_of(o, show)).unwrap_or_default();
        let top = self.sources.sight.top.min(all.len().saturating_sub(1)) / LINES * LINES;
        let name = match owner {
            Some(Owner::Bus(id)) => self.key_name(Key::Bus(id)),
            Some(Owner::Track(i)) => s.tracks[i].lane.name.clone(),
            _ => "None".into(),
        };
        let key = owner.map_or("None".into(), |o| self.heard_name(Who::Channel(o)));
        let mut out = vec![
            tool(GROUP, "Channel", name, self.routing.about_bus()),
            tool(GROUP, "Show", SHOWS[show], false),
            tool(
                GROUP,
                "Lines",
                match all.len() {
                    0 => "None".into(),
                    n => format!("{} to {} of {n}", top + 1, (top + LINES).min(n)),
                },
                false,
            ),
            tool(
                GROUP,
                "Key of the channel",
                key,
                owner.is_some_and(|o| s.channel_key(o).is_some()),
            ),
        ];
        for i in 0..LINES {
            let group = ["Who listens", "More listeners"][i / 4];
            let l = all.get(top + i);
            let mut t = match l {
                Some(l) => {
                    let name = match show {
                        1 => s.listener_title(l.who),
                        _ => s.listener_name(l.who),
                    };
                    let mut hears = self.tap_name(&l.tap);
                    if l.shared {
                        hears += " (channel)";
                    }
                    tool(group, &format!("{} {name}", top + i + 1), hears, false)
                }
                None => tool(group, "—", "", false),
            };
            if l.is_none() {
                t.label = "—".into();
            }
            out.push(t);
        }
        out
    }
    pub(super) fn listeners_tool(&mut self, k: usize, d: i32) -> Result<()> {
        let owner = self.routing_channel().context("Choose a track")?;
        let show = self.sources.sight.show % SHOWS.len();
        let count = self.listeners_of(owner, show).len();
        match k {
            0 => {
                self.routing.about_other(&self.now.session.routing)?;
                self.sources.sight.top = 0;
            }
            1 => {
                self.sources.sight.show = choices::pick(show, d, SHOWS.len(), |i| SHOWS[i])?;
                self.sources.sight.top = 0;
            }
            2 => {
                let pages = count.div_ceil(LINES).max(1);
                let now = self.sources.sight.top / LINES;
                self.sources.sight.top = choices::pick(now, d, pages, choices::leaf)? * LINES;
            }
            3 => return self.source_tool(Who::Channel(owner), d),
            _ => {
                let top = self.sources.sight.top.min(count.saturating_sub(1)) / LINES * LINES;
                let all = self.listeners_of(owner, show);
                let l = *all.get(top + k - 4).context("Nobody listens here")?;
                if d > 0 {
                    return self.listener_show(l.who);
                }
                ensure!(
                    !l.shared,
                    "This device goes by the key of its channel. Take that away there"
                );
                self.editable()?;
                return self.source_put(l.who, Choice::Nothing);
            }
        }
        Ok(())
    }
    /// The page of what listens.
    pub(super) fn listener_show(&mut self, who: Who) -> Result<()> {
        match who {
            Who::Channel(owner) => {
                self.listeners_open(owner, 1)?;
            }
            Who::Device(owner, way, id) => self.device_show(owner, way, id)?,
            Who::Side(seat, at) => {
                let uid = self.now.session.plugin(seat).context("This plug-in is gone")?;
                self.show_plugin(uid.uid())?;
                self.hosted.page = hosted::SIDES;
                self.sources.sight.side = at;
            }
            Who::Module(track, way, id) => {
                self.show_track(track)?;
                self.walk_to(way);
                self.patch_module(id)?;
            }
            Who::Modulator(owner, way, id) => {
                if let Owner::Track(i) = owner.host() {
                    self.show_track(i)?;
                }
                self.show_modulator(owner, way, id)?;
            }
        }
        self.status = self.now.session.listener_name(who);
        Ok(())
    }
    pub(super) fn listeners_open(&mut self, owner: Owner, show: usize) -> Result<()> {
        if let Owner::Track(i) = owner.host() {
            self.show_track(i)?;
        }
        self.open_routing()?;
        let r = &self.now.session.routing;
        match owner.host() {
            Owner::Bus(id) => self.routing.about(r.index(id), super::routing::LISTENERS),
            _ => self.routing.about(None, super::routing::LISTENERS),
        }
        (self.sources.sight.show, self.sources.sight.top) = (show, 0);
        Ok(())
    }
    /// One of those that the inspector lists: on the channel, or listening to it.
    pub(super) fn listener_open(&mut self, on: bool, at: usize) -> Result<()> {
        let all = self.listeners_of(self.inspected_owner(), usize::from(on));
        let who = all.get(at).context("Nobody listens here")?.who;
        self.listener_show(who)
    }
    pub(super) fn ear_turn(&mut self, at: usize, d: i32) -> Result<()> {
        let all = self.listeners_of(self.inspected_owner(), 1);
        let who = all.get(at).context("Nobody listens here")?.who;
        self.source_tool(who, d)
    }
    /// Who listens to the channel that is chosen.
    pub(super) fn listeners_now(&mut self) -> Result<()> {
        let owner = self.inspected_owner();
        self.listeners_open(owner, 0)?;
        let n = self.listeners_of(owner, 0).len();
        self.status = match n {
            0 => "Nobody listens to this channel".into(),
            n => format!("{} to this channel", arrange::count(n, "listener")),
        };
        Ok(())
    }
}
impl Feed {
    /// A channel as a source among those that the controls go through.
    pub fn find(s: &session::Session, tap: Option<Tap>) -> Self {
        let owner = tap.and_then(|t| s.source_owner(t));
        owner.map_or(Self::Nothing, Self::of)
    }
}
#[cfg(test)]
#[path = "sources/tests.rs"]
mod tests;

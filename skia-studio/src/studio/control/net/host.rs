// SPDX-License-Identifier: GPL-3.0-or-later
//! What network messages mean: the same places that scripts have, as
//! addresses, and a few words for clients themselves. Replies and changes go
//! back to whoever asked.
use super::{
    super::{
        places::{self, Aspect, Kind, Place, Spot},
        reach::{Cursor, Reach},
        script::{
            run::{Index, World},
            Value,
        },
        stations::{Feed, Way},
        *,
    },
    gear,
    osc::{self, Arg, Message},
    server::{Packet, Server},
};
use serde::{Deserialize, Serialize};
use std::{
    net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket},
    sync::atomic::Ordering::Relaxed,
    time::SystemTime,
};

/// Clients at once, what each may follow, and what may wait for its time.
pub const CLIENTS: usize = 16;
pub const FOLLOWED: usize = 1024;
const PATTERNS: usize = 128;
const LATER: usize = 1024;
pub const LATEST: Duration = Duration::from_secs(60);
/// A client that says nothing for so long is forgotten.
pub const SILENCE: Duration = Duration::from_secs(120);
/// How often a followed value is sent: normally, and at the very most.
const RATE: Duration = Duration::from_millis(50);
const FASTEST: u64 = 20;
/// Addresses that one pattern may stand for.
const MEANT: usize = 512;
/// Messages taken from the server at once, and answers in reply to them.
const TAKEN: usize = 512;
const ANSWERS: usize = 4096;
/// Addresses that a script may be allowed.
pub const TARGETS: usize = 8;
pub const PORT: u16 = 9000;
/// The shared clock of a session listens on a few ports of its own.
pub fn clock(port: u16) -> bool {
    crate::studio::sync::PORTS.contains(&port)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Setup {
    /// Off until the user turns it on.
    pub on: bool,
    pub port: u16,
    /// Other computers reach it as well. Off as well.
    pub everywhere: bool,
}
impl Default for Setup {
    fn default() -> Self {
        Self {
            on: false,
            port: PORT,
            everywhere: false,
        }
    }
}
impl Setup {
    pub fn sane(mut self) -> Self {
        if self.port < 1024 || clock(self.port) {
            self.port = PORT;
        }
        self
    }
}

/// Words for clients themselves, besides the places.
pub const VERBS: &[(&str, &str, &str)] = &[
    ("/get", "/get \"address\"", "Asks for a value. The reply has the address of what was asked and its value. An address of a value without anything behind it asks as well."),
    ("/subscribe", "/subscribe \"address\" milliseconds", "Tells the value now and whenever it changes, at most every so many milliseconds: 50 unless you say otherwise, and no less than 20. A pattern follows all that it fits."),
    ("/unsubscribe", "/unsubscribe \"address\"", "Ends that. Without an address it ends all of them."),
    ("/list", "/list \"track/1\"", "Tells the address and name of every setting of a track, a bus or the project: track/1, bus/1 or project. The replies are /list with the address and the name, and one with the count at the end."),
    ("/cursor", "/cursor \"own\"", "Whether track, bank and device follow the selection or are the client's own: own or selection."),
    ("/ping", "/ping", "Is answered with /pong. A client that says nothing for two minutes is forgotten, so send this now and then."),
];

struct Sub {
    address: String,
    place: &'static Place,
    at: Vec<Index>,
    aspect: Aspect,
    every: Duration,
    last: Option<Value>,
    looked: Option<Instant>,
}
pub struct Client {
    pub at: SocketAddr,
    pub heard: Instant,
    cursor: Cursor,
    /// What it asked to follow, and what that stands for in this project.
    patterns: Vec<(String, Duration)>,
    subs: Vec<Sub>,
    /// The project that this was worked out for.
    version: Option<u64>,
}
impl Client {
    pub fn follows(&self) -> usize {
        self.subs.len()
    }
}
struct Later {
    due: Instant,
    from: SocketAddr,
    message: Message,
}
#[derive(Default)]
pub struct Net {
    pub set: Setup,
    server: Option<Server>,
    /// The project before a message, and what it reached: see `gear`.
    pub guard: Option<(u64, gear::Reached)>,
    /// Why it does not listen, and when that was last tried.
    trouble: Option<(String, Instant)>,
    pub clients: Vec<Client>,
    later: Vec<Later>,
    /// Sends for scripts while the server is off.
    out: [Option<UdpSocket>; 2],
    pub feed: Feed,
    /// The setting that was moved last.
    pub last: Option<(Owner, Param)>,
    /// Its address, for the project that `version` counts.
    pub told: Option<(Owner, Param, String)>,
    version: Option<u64>,
    notes: Vec<(Instant, LiveMidi)>,
}

/// An address that a script may be allowed. Only numbers: a name would have to
/// be asked for somewhere.
pub fn target(text: &str) -> Option<SocketAddr> {
    let text = text.trim();
    let text = match text.strip_prefix("localhost:") {
        Some(port) => format!("127.0.0.1:{port}"),
        None => text.into(),
    };
    text.parse().ok().filter(|a: &SocketAddr| a.port() > 0)
}
/// A message as the monitor shows it.
pub fn shown(address: &str, values: &[Value]) -> String {
    let all: Vec<String> = values.iter().take(16).map(Value::show).collect();
    let text = format!("{address} {all}", all = all.join(" "));
    text.trim_end().chars().take(200).collect()
}
/// Kinds of command that a message may run. A kind that is not here, such as
/// one that somebody adds, may not.
const KINDS: &[&str] = &[
    "Transport",
    "Tempo and meter",
    "Edit",
    "Markers",
    "Key of the project",
    "Track",
    "Stem types",
    "View",
    "Layout",
    "Go to",
    "Controllers",
    "Playing notes",
    "Tool pages",
    "Inspector",
    "Histograms",
    "Step rows",
    "Step rows of the track",
    "Mixer",
    "Recording",
    "Take lanes",
    "Modulators",
    "Drawn curves",
    "Curve window",
    "Wavetables",
    "Wavetable window",
    "Device graph",
    "Devices tab",
    "Tools",
    "Select",
    "Layers",
    "Views",
    "Snapping",
    "Notes and events: curves",
];
const FAMILIES: &[&str] = &[
    "Arrangement: ",
    "Notes: ",
    "Clip launcher: ",
    "Automation: ",
    "Automation lanes",
    "Events: ",
    "Event curves: ",
    "Automation clips: ",
];
/// Whether a message may run a command. Those that read or write files, start
/// plug-ins, or change the settings of the program are for whoever sits here,
/// and so is what people write to each other in comments. The browser and the
/// windows have places of their own, which know who asks.
pub fn allowed(id: &str) -> bool {
    let r = commands::registry();
    let Some(i) = r.find(id) else { return false };
    let c = &r.list[i];
    let kind = KINDS.contains(&c.category) || FAMILIES.iter().any(|f| c.category.starts_with(f));
    let files = [
        "bounce", "freeze", "export", "import", "file", "folder", "sample", "save", "load",
        "recover", "write-", "network", "plugin", "learn", "comment", "stems.",
    ];
    // These use whatever has the focus, which may be a button for a file or the
    // window of a plug-in. The last ones are settings of the program, and a page
    // that looks through the user's folders.
    let blind = [
        "focus.",
        "inspector.open",
        "inspector.type",
        "spread.type",
        "lanes.device",
        "lanes.type",
        "lanes.range-type",
        "events.name",
        "blocks.name",
        "range.repeat",
        "mixer.open",
        "view.theme",
        "view.scale",
        "help.language",
        "go.display",
        "go.start",
        "go.templates",
        "track.new",
        "track.save-default",
        "launcher.set.edits",
        "launcher.set.clock",
        // A key may be an input that nobody hears until then.
        "source.hear",
        // The same for the input of a track.
        "midi.heard",
    ];
    // The pictures in the curve window are files of the library, chosen as in
    // the browser. Enter uses the one with the focus.
    let pictures = ["shape.choose", "board.add", "board.pictures", "board.sort"];
    // The same of the wavetable window. What it makes out of clips and
    // expressions takes the place of a whole table, which is for whoever sees it.
    let pictures = [&pictures[..], &["table.choose", "bench."]].concat();
    kind && !matches!(c.run, commands::Run::Control(..))
        && !files.iter().any(|f| c.id.contains(f))
        && !blind.iter().any(|b| c.id.starts_with(b))
        && !pictures.iter().any(|p| c.id.starts_with(p))
}

impl Net {
    pub fn listening(&self) -> Option<SocketAddr> {
        self.server.as_ref().map(|s| s.at)
    }
    pub fn trouble(&self) -> Option<&str> {
        self.trouble.as_ref().map(|t| t.0.as_str())
    }
    /// Packets that were taken, ignored and lost.
    pub fn counts(&self) -> [u64; 3] {
        let c = self.server.as_ref().map(|s| &s.counts);
        c.map_or([0; 3], |c| {
            [&c.taken, &c.ignored, &c.lost].map(|n| n.load(Relaxed))
        })
    }
    pub fn busy(&self) -> bool {
        self.server.is_some() || self.set.on
    }
    pub fn moved_on(&mut self) {
        self.later.clear();
        self.last = None;
        for c in &mut self.clients {
            c.cursor.moved_on();
            c.version = None;
        }
    }
    /// Send a message for a script to one of the addresses it may send to.
    pub fn send(
        &mut self,
        may: &[String],
        to: &Value,
        address: &str,
        values: &[Value],
    ) -> std::result::Result<String, String> {
        let at = match to {
            Value::Num(n) if *n >= 1. && n.fract() == 0. => may.get(*n as usize - 1),
            Value::Text(t) => may.iter().find(|m| target(m) == target(t)),
            _ => None,
        };
        let Some(to) = at.and_then(|a| target(a)) else {
            return Err(told!(
                "Messages to {show} are not allowed. Add the address on the controllers page",
                show = to.show()
            ));
        };
        let fine = address.starts_with('/')
            && address.len() <= osc::ADDRESS
            && address.bytes().all(|b| (33..127).contains(&b));
        if !fine {
            return Err(told!("\"{address}\" is no address. It begins with /", address = lang::own(address)));
        }
        let m = Message::new(address, values.iter().flat_map(Arg::of).collect());
        let bytes = osc::write(&m);
        if bytes.len() > osc::PACKET {
            return Err(crate::lang::say("This message is too long").into());
        }
        if let Some(s) = self
            .server
            .as_ref()
            .filter(|_| self.set.everywhere != to.ip().is_loopback())
        {
            s.send(to, &bytes);
        } else {
            let near = to.ip().is_loopback();
            let out = &mut self.out[usize::from(near)];
            if out.is_none() {
                let host: IpAddr = match (near, to.is_ipv4()) {
                    (true, true) => Ipv4Addr::LOCALHOST.into(),
                    (false, true) => Ipv4Addr::UNSPECIFIED.into(),
                    _ => return Err(crate::lang::say("Only addresses with four numbers can be sent to").into()),
                };
                let s = UdpSocket::bind((host, 0)).map_err(|e| e.to_string())?;
                s.set_nonblocking(true).map_err(|e| e.to_string())?;
                *out = Some(s);
            }
            if let Some(s) = out {
                let _ = s.send_to(&bytes, to);
            }
        }
        Ok(format!("{to}   {shown}", shown = shown(address, values)))
    }
    fn answer(&self, to: SocketAddr, all: &[Message]) {
        if let Some(s) = &self.server {
            osc::bundles(all).iter().for_each(|b| s.send(to, b));
        }
    }
}

/// What an address stands for.
struct Meant {
    address: String,
    place: &'static Place,
    at: Vec<Index>,
    aspect: Aspect,
}
/// Every place whose path fits an address, which may have patterns in it.
fn meant(w: &mut Reach<'_>, address: &str) -> Vec<Meant> {
    let parts: Vec<&str> = address.trim_start_matches('/').split('/').collect();
    let mut out: Vec<Meant> = vec![];
    for place in places::all() {
        let open = place.parts.last() == Some(&"@");
        let n = place.parts.len();
        let mut ways = vec![(&parts[..], Aspect::Value)];
        if let (Kind::Setting, Some((last, rest))) = (place.kind, parts.split_last()) {
            ways.extend(places::aspect(last).map(|a| (rest, a)));
        }
        for (parts, aspect) in ways {
            if parts.len() < n || (!open && parts.len() > n) {
                continue;
            }
            spread(w, place, parts, aspect, &mut out);
            if out.len() >= MEANT {
                return out;
            }
        }
    }
    out
}
/// Fill the numbers and texts of one place from the parts of an address.
fn spread(
    w: &mut Reach<'_>,
    place: &'static Place,
    parts: &[&str],
    aspect: Aspect,
    out: &mut Vec<Meant>,
) {
    let mut left = 20_000;
    let mut all: Vec<(String, Vec<Index>)> = vec![(String::new(), vec![])];
    for (k, p) in place.parts.iter().enumerate() {
        let x = parts[k];
        match *p {
            "#" => {
                let mut next = vec![];
                for (path, at) in all {
                    let many = osc::wild(x);
                    let numbers = match (many, x.parse::<i64>()) {
                        (true, _) => 1..=w.count(place, &at) as i64,
                        (_, Ok(n)) if n >= 1 => n..=n,
                        _ => continue,
                    };
                    for n in numbers {
                        let text = n.to_string();
                        if many && !osc::part(x.as_bytes(), text.as_bytes(), &mut left) {
                            continue;
                        }
                        let mut at = at.clone();
                        at.push(Index::Num(n));
                        next.push((format!("{path}/{text}"), at));
                        if next.len() >= MEANT {
                            break;
                        }
                    }
                }
                all = next;
            }
            "@" => {
                let rest = parts[k..].join("/");
                let mut next = vec![];
                for (path, at) in all {
                    let names = match osc::wild(&rest) {
                        true => w.texts(place, &at),
                        false if w.has_text(place, &at, &rest) => vec![rest.clone()],
                        false => vec![],
                    };
                    let fits = |n: &String| *n == rest || osc::fits(&rest, n);
                    for n in names.into_iter().filter(fits) {
                        let mut at = at.clone();
                        at.push(Index::Text(n.as_str().into()));
                        next.push((format!("{path}/{n}"), at));
                        if next.len() >= MEANT {
                            break;
                        }
                    }
                }
                all = next;
            }
            p => {
                if !osc::part(x.as_bytes(), p.as_bytes(), &mut left) {
                    return;
                }
                all.iter_mut().for_each(|a| {
                    a.0.push('/');
                    a.0.push_str(p);
                });
            }
        }
        if all.is_empty() {
            return;
        }
    }
    let tail = places::ASPECTS.iter().find(|a| a.1 == aspect);
    for (mut address, at) in all {
        if out.len() >= MEANT {
            return;
        }
        if let Some(t) = tail {
            address.push('/');
            address.push_str(t.0);
        }
        out.push(Meant {
            address,
            place,
            at,
            aspect,
        });
    }
}
/// A place that has a value to tell.
fn readable(p: &Place) -> bool {
    !matches!(p.kind, Kind::Action(_) | Kind::Gate)
}
fn said(address: &str, v: &Value) -> Message {
    Message::new(address, Arg::of(v))
}
fn trouble(text: impl Into<String>) -> Message {
    Message::new("/error", vec![Arg::Text(text.into())])
}
/// What a message may do to the connections of the project, and so has to be
/// looked at. Knobs and notes cannot.
fn connects(w: &Reach<'_>, place: &Place, at: &[Index]) -> Option<gear::Step> {
    let id = match at.first() {
        Some(Index::Text(id)) => id,
        _ => "",
    };
    Some(match (place.kind, place.spot) {
        (
            _,
            Spot::NotesPlay
            | Spot::NotesStop
            | Spot::NotesBend
            | Spot::NotesPressure
            | Spot::NotesControl
            | Spot::NotesOff,
        ) => return None,
        // That is as it was before somebody tried something.
        (_, Spot::Browser(places::Browse::Cancel)) => return None,
        (_, Spot::Browser(_)) => gear::Step::Other,
        (_, Spot::Undo) => gear::Step::Undo,
        (_, Spot::Redo) => gear::Step::Redo,
        (_, Spot::Command) if id == "edit.undo" => gear::Step::Undo,
        (_, Spot::Command) if id == "edit.redo" => gear::Step::Redo,
        (Kind::Action(_) | Kind::Switch, _) => gear::Step::Other,
        // A knob that was given a command does the same as that.
        (_, Spot::User(places::User::Knob)) => match at.first() {
            Some(Index::Num(n)) => {
                let all = w.a.user_commands((*n as usize).wrapping_sub(1));
                match all.first()?.as_str() {
                    "edit.undo" => gear::Step::Undo,
                    "edit.redo" => gear::Step::Redo,
                    _ => gear::Step::Other,
                }
            }
            _ => return None,
        },
        _ => return None,
    })
}
/// Do one thing of a message, unless it lets something reach the gear outside.
fn within(
    w: &mut Reach<'_>,
    place: &Place,
    at: &[Index],
    act: impl FnOnce(&mut Reach<'_>) -> std::result::Result<(), String>,
) -> std::result::Result<(), String> {
    // Files of the user are not read for it, whichever way it takes.
    let act = |w: &mut Reach<'_>| {
        w.a.shelf.guest = true;
        let done = act(w);
        w.a.shelf.guest = false;
        done
    };
    let Some(step) = connects(w, place, at) else {
        return act(w);
    };
    w.a.net_guard();
    let done = act(w);
    w.a.net_unguard(step)?;
    done
}
/// Carry out one message of a client. Returns what it is told.
fn obey(w: &mut Reach<'_>, m: &Message) -> Vec<Message> {
    let first = match m.args.first() {
        Some(Arg::Text(t)) => Some(t.as_str()),
        _ => None,
    };
    let asked = m.address == "/get";
    let address = match (asked, first) {
        (true, Some(a)) if a.starts_with('/') => a,
        (true, _) => return vec![trouble("/get takes an address")],
        _ => m.address.as_str(),
    };
    let args = if asked { &[][..] } else { &m.args[..] };
    let values: Vec<Value> = args.iter().map(Arg::value).collect();
    let all = meant(w, address);
    if all.is_empty() {
        return vec![trouble(format!("There is nothing at {address}"))];
    }
    let many = osc::wild(address);
    let mut out = vec![];
    for x in all {
        let done = match x.place.kind {
            Kind::Action(takes) => {
                // The way up of a button that sends 1 and 0.
                let up = takes.is_empty() && values.first().is_some_and(|v| !v.yes());
                if asked || up {
                    continue;
                }
                match (x.place.spot, x.at.first()) {
                    (Spot::Command, Some(Index::Text(id))) if !allowed(id) => {
                        Err(format!("{id} cannot be run from the network"))
                    }
                    (Spot::Command, _) if many => Err("Commands are run one by one".into()),
                    // What comes after one that is gone is counted anew.
                    (Spot::Song(_) | Spot::Mover(_), Some(_)) if many => {
                        Err(format!("{address} is done one by one", address = x.address))
                    }
                    _ => within(w, x.place, &x.at, |w| w.act(x.place, &x.at, &values)),
                }
            }
            _ if values.is_empty() && !readable(x.place) => {
                Err(format!("{address} takes a value", address = x.address))
            }
            _ if values.is_empty() => match w.read(x.place, &x.at, x.aspect) {
                Ok(v) => {
                    // What is not there is only told to who asked for it.
                    if !many || !matches!(v, Value::None) {
                        out.push(said(&x.address, &v));
                    }
                    Ok(())
                }
                Err(e) => Err(e),
            },
            _ if !x.place.write
                || matches!(x.aspect, Aspect::Text | Aspect::Name | Aspect::Steps) =>
            {
                Err(format!("{address} can only be read", address = x.address))
            }
            _ => within(w, x.place, &x.at, |w| {
                w.write(x.place, &x.at, x.aspect, &values[0])
            }),
        };
        if let Err(e) = done {
            out.push(trouble(e));
            if many {
                break;
            }
        }
        if out.len() >= MEANT {
            break;
        }
    }
    out
}

impl Studio {
    /// Start or stop listening, as the settings say.
    fn net_connect(&mut self) {
        let n = &mut self.control.net;
        let right = n.server.as_ref().is_some_and(|s| {
            n.set.on
                && (s.at.port() == n.set.port || n.set.port == 0)
                && s.at.ip().is_loopback() != n.set.everywhere
        });
        if n.server.is_some() && !right {
            n.server = None;
            n.clients.clear();
            n.later.clear();
        }
        if !n.set.on {
            n.trouble = None;
            return;
        }
        let recent = |t: &(String, Instant)| t.1.elapsed() < Duration::from_secs(3);
        if n.server.is_some() || n.trouble.as_ref().is_some_and(recent) {
            return;
        }
        match Server::start(n.set.port, n.set.everywhere) {
            Ok(s) => (n.server, n.trouble) = (Some(s), None),
            Err(e) => n.trouble = Some((format!("{e:#}"), Instant::now())),
        }
    }
    /// Change how the network is listened to, and do so.
    pub fn net_change(&mut self, edit: impl FnOnce(&mut Setup)) {
        edit(&mut self.control.net.set);
        self.control.net.trouble = None;
        self.stations_store();
        self.net_connect();
    }
    pub fn net_toggle(&mut self) -> Result<()> {
        self.net_change(|s| s.on ^= true);
        let n = &self.control.net;
        self.status = match (n.set.on, n.listening(), n.trouble()) {
            (false, ..) => crate::lang::say("Network control off").into(),
            (_, Some(at), _) if at.ip().is_loopback() => {
                said!(
                    "Network control on port {port}   •   This computer only",
                    port = at.port()
                )
            }
            (_, Some(at), _) => {
                said!(
                    "Network control on port {port}   •   Any computer can reach it",
                    port = at.port()
                )
            }
            (.., Some(why)) => why.to_string().into(),
            _ => crate::lang::say("Network control is starting").into(),
        };
        Ok(())
    }
    /// What clients have sent, what they follow, and the notes they play.
    pub(in crate::studio::control) fn net_tick(&mut self) -> Vec<(Instant, LiveMidi)> {
        self.net_connect();
        self.net_last();
        let Some(server) = &self.control.net.server else {
            return vec![];
        };
        let packets: Vec<Packet> = server.packets.try_iter().take(TAKEN).collect();
        let now = Instant::now();
        for p in packets {
            for (tag, message) in p.messages {
                let wait = osc::wait(tag, SystemTime::now());
                let Some(wait) = wait else {
                    self.net_message(p.from, message, p.at);
                    continue;
                };
                let n = &mut self.control.net;
                if wait > LATEST || n.later.len() >= LATER {
                    n.server.iter().for_each(|s| {
                        s.counts.ignored.fetch_add(1, Relaxed);
                    });
                    continue;
                }
                n.later.push(Later {
                    due: now + wait,
                    from: p.from,
                    message,
                });
            }
        }
        // Those whose time has come, in the order of their times.
        let later = &mut self.control.net.later;
        if later.iter().any(|l| l.due <= now) {
            let (mut due, rest) = std::mem::take(later)
                .into_iter()
                .partition(|l| l.due <= now);
            *later = rest;
            let all: &mut Vec<Later> = &mut due;
            all.sort_by_key(|l| l.due);
            for l in due {
                self.net_message(l.from, l.message, l.due);
            }
        }
        self.net_follow();
        std::mem::take(&mut self.control.net.notes)
    }
    /// Keep in mind what was moved, by whatever moved it.
    fn net_last(&mut self) {
        let moved = self.midi.moved.as_ref().map(|m| (m.1, m.2.clone()));
        if let Some(m) = moved.or_else(|| self.focused_parameter()) {
            self.control.net.last = Some(m);
        }
        let n = &self.control.net;
        let fresh = n.told.as_ref().map(|t| (t.0, &t.1)) == n.last.as_ref().map(|l| (l.0, &l.1));
        // Only whoever looks at the page wants to know.
        let shown = self.controls_shown(pages::Kind::Network);
        if !shown || (fresh && n.version == Some(self.now.id)) {
            return;
        }
        let last = n.last.clone();
        let told = last.and_then(|(o, p)| Some((o, p.clone(), self.address_of(o, &p)?)));
        let version = Some(self.now.id);
        (self.control.net.told, self.control.net.version) = (told, version);
    }
    /// The client that a packet is from. A new one gets a place if there is
    /// one, or that of whoever has been silent for the longest.
    fn net_client(&mut self, from: SocketAddr, at: Instant) -> usize {
        let all = &mut self.control.net.clients;
        if let Some(i) = all.iter().position(|c| c.at == from) {
            all[i].heard = at;
            return i;
        }
        if all.len() >= CLIENTS {
            let old = (0..all.len()).min_by_key(|i| all[*i].heard);
            self.net_forget(old.unwrap_or(0));
        }
        let all = &mut self.control.net.clients;
        all.push(Client {
            at: from,
            heard: at,
            cursor: Cursor::default(),
            patterns: vec![],
            subs: vec![],
            version: None,
        });
        all.len() - 1
    }
    /// Let go of all that a client holds down, and of the client.
    pub fn net_forget(&mut self, i: usize) {
        self.net_event(i, Instant::now(), |w, _| w.let_all_go());
        self.control.net.clients.remove(i);
    }
    fn net_event<T>(
        &mut self,
        i: usize,
        at: Instant,
        f: impl FnOnce(&mut Reach<'_>, &mut Client) -> T,
    ) -> T {
        let mut clients = std::mem::take(&mut self.control.net.clients);
        let mut notes = std::mem::take(&mut self.control.net.notes);
        let mut cursor = std::mem::take(&mut clients[i].cursor);
        let epoch = self.control.stations.epoch;
        let mut reach = Reach::new(self, &mut cursor, at, &mut notes);
        reach.far = true;
        let done = f(&mut reach, &mut clients[i]);
        clients[i].cursor = cursor;
        self.control.net.notes = notes;
        self.control.net.clients = clients;
        if self.control.stations.epoch != epoch {
            // Another project came on show, which had no clients to tell.
            self.control.net.moved_on();
        }
        done
    }
    fn net_message(&mut self, from: SocketAddr, m: Message, at: Instant) {
        self.stirs();
        let i = self.net_client(from, at);
        let values: Vec<Value> = m.args.iter().map(Arg::value).collect();
        let line = format!("{from}   {shown}", shown = shown(&m.address, &values));
        self.control.net.feed.add(at, Way::In, line);
        if self.stations_far(from, &m.address, &values, at) {
            return;
        }
        let text = match m.args.first() {
            Some(Arg::Text(t)) => Some(t.clone()),
            _ => None,
        };
        let answers = match (m.address.as_str(), text) {
            // Answers of another program like this one, or of this one to
            // itself. Two that answer answers would never end.
            ("/error" | "/pong", _) => return,
            ("/ping", _) => vec![Message::new("/pong", vec![])],
            ("/subscribe", Some(a)) if a.starts_with('/') => {
                let ms = m.args.get(1).and_then(Arg::num);
                let every = ms.map_or(RATE, |ms| {
                    Duration::from_millis((ms.clamp(0., 60_000.) as u64).max(FASTEST))
                });
                let c = &mut self.control.net.clients[i];
                c.patterns.retain(|p| p.0 != a);
                if c.patterns.len() >= PATTERNS {
                    vec![trouble("There are too many subscriptions")]
                } else {
                    c.patterns.push((a.clone(), every));
                    // Told again, whether or not it was followed before.
                    c.subs.retain(|s| !osc::fits(&a, &s.address));
                    c.version = None;
                    let none = self.net_event(i, at, |w, _| meant(w, &a).is_empty());
                    match none && !osc::wild(&a) {
                        true => {
                            self.control.net.clients[i].patterns.pop();
                            vec![trouble(format!("There is nothing at {a}"))]
                        }
                        false => vec![],
                    }
                }
            }
            ("/subscribe", _) => vec![trouble("/subscribe takes an address")],
            ("/unsubscribe", a) => {
                let c = &mut self.control.net.clients[i];
                c.patterns.retain(|p| a.as_ref().is_some_and(|a| p.0 != *a));
                c.version = None;
                vec![]
            }
            ("/cursor", Some(way)) if way == "own" || way == "selection" => {
                let track = self.now.track;
                self.net_event(i, at, |w, _| w.let_all_go());
                let c = &mut self.control.net.clients[i];
                c.cursor = match way.as_str() {
                    "own" => Cursor::own(track),
                    _ => Cursor::default(),
                };
                vec![]
            }
            ("/cursor", _) => vec![trouble("/cursor takes own or selection")],
            ("/list", Some(whose)) => self.net_list(whose.trim_matches('/')),
            ("/list", _) => vec![trouble("/list takes track/1, bus/1 or project")],
            _ => self.net_event(i, at, |w, _| obey(w, &m)),
        };
        self.net_answer(from, answers);
    }
    fn net_answer(&mut self, to: SocketAddr, mut all: Vec<Message>) {
        all.truncate(ANSWERS);
        let now = Instant::now();
        for m in all.iter().take(8) {
            let values: Vec<Value> = m.args.iter().map(Arg::value).collect();
            let line = format!("{to}   {shown}", shown = shown(&m.address, &values));
            self.control.net.feed.add(now, Way::Out, line);
        }
        self.control.net.answer(to, &all);
    }
    fn net_list(&mut self, whose: &str) -> Vec<Message> {
        let Some((owner, whose)) = self.owner_at(whose) else {
            return vec![trouble(format!("There is no {whose}"))];
        };
        let all = self.addresses(owner);
        // Names of what older projects had are understood, and told only where
        // something has it.
        let known = auto::list(&self.now.session, owner);
        let told = |p: &Param| !crate::session::older::is_old(p) || known.contains(p);
        let all: Vec<_> = all.iter().filter(|x| told(&x.1)).collect();
        let mut out = vec![];
        for (address, param) in all.iter().take(ANSWERS - 1) {
            let name = auto::info(&self.now.session, owner, param).map(|i| i.name);
            let args = [
                format!("/param/{whose}/{address}"),
                name.unwrap_or_default(),
            ];
            out.push(Message::new("/list", args.map(Arg::Text).to_vec()));
        }
        if all.len() > out.len() {
            out.pop();
        }
        let count = out.len();
        if all.len() > count {
            out.push(trouble(format!(
                "{whose} has {all} settings, and a list holds {count}",
                all = all.len()
            )));
        }
        let count = Arg::Int(count as i32);
        out.push(Message::new("/list", vec![count]));
        out
    }
    /// Tell every client what has changed of what it follows.
    fn net_follow(&mut self) {
        let now = Instant::now();
        let mut i = 0;
        while i < self.control.net.clients.len() {
            if now.saturating_duration_since(self.control.net.clients[i].heard) > SILENCE {
                self.net_forget(i);
                continue;
            }
            let version = self.now.id;
            let (to, all) = self.net_event(i, now, |w, c| {
                if c.version != Some(version) {
                    c.version = Some(version);
                    let mut old = std::mem::take(&mut c.subs);
                    for (pattern, every) in &c.patterns {
                        for x in meant(w, pattern) {
                            let known = c.subs.iter().any(|s| s.address == x.address);
                            if known || !readable(x.place) || c.subs.len() >= FOLLOWED {
                                continue;
                            }
                            let was = old.iter().position(|s| s.address == x.address);
                            let was = was.map(|k| old.swap_remove(k));
                            c.subs.push(Sub {
                                last: was.as_ref().and_then(|s| s.last.clone()),
                                looked: was.and_then(|s| s.looked),
                                address: x.address,
                                place: x.place,
                                at: x.at,
                                aspect: x.aspect,
                                every: *every,
                            });
                        }
                    }
                }
                let mut out = vec![];
                for s in &mut c.subs {
                    if s.looked
                        .is_some_and(|t| now.saturating_duration_since(t) < s.every)
                    {
                        continue;
                    }
                    let v = w.read(s.place, &s.at, s.aspect).unwrap_or_default();
                    if s.last.as_ref() != Some(&v) {
                        out.push(said(&s.address, &v));
                        // From here on it rests. What is still the same may
                        // be told as soon as it is not.
                        s.looked = Some(now);
                        s.last = Some(v);
                    }
                }
                (c.at, out)
            });
            if !all.is_empty() {
                self.net_answer(to, all);
            }
            i += 1;
        }
    }
}

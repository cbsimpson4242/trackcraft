// SPDX-License-Identifier: GPL-3.0-or-later
//! The thread that talks to screen readers. It finds the bus that they use,
//! says that the program is there, answers their questions from the last tree
//! that it was given, and hands on what they want done. The program never
//! waits for it, and makes trees only while `live` is on: when somebody has
//! asked to be told of events, or has asked anything within the last while.
//! Without a message bus, or with nobody there, it sleeps.
use super::{
    serve::{self, Done, Home},
    tree::{Deed, Id, Tree},
    wire::{Arg, Kind, Line, Message, BUS},
};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, AtomicU8, Ordering::Relaxed},
        mpsc::{channel, Receiver, RecvTimeoutError, Sender},
        Arc,
    },
    time::{Duration, Instant},
};

const HOST: &str = "org.a11y.Bus";
const HOST_AT: &str = "/org/a11y/bus";
const STATUS: &str = "org.a11y.Status";
const REGISTRY: &str = "org.a11y.atspi.Registry";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
/// Somebody who asks without being told of events is still there.
const STAYS: Duration = Duration::from_secs(30);
/// How long a question waits for the first tree, and a deed to be done.
const PATIENCE: Duration = Duration::from_secs(5);

/// How it stands, for the settings page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Standing {
    #[default]
    Off,
    /// There is no message bus on this computer.
    Alone,
    /// There is one, and no screen reader has said that it is there.
    Waiting,
    /// There should be a bus for readers, and it does not answer.
    Failed,
    /// Joined, and nobody listens.
    Ready,
    Listening,
}
impl Standing {
    const ALL: [Self; 6] = [
        Self::Off,
        Self::Alone,
        Self::Waiting,
        Self::Failed,
        Self::Ready,
        Self::Listening,
    ];
}
/// Something that somebody at the other side wants done.
#[derive(Debug)]
pub struct Ask {
    pub ticket: u64,
    pub id: Id,
    pub deed: Deed,
    pub at: Instant,
}
impl Ask {
    /// Nobody waits for the answer any more, so it is not done either.
    pub fn stale(&self) -> bool {
        self.at.elapsed() > PATIENCE
    }
}
#[derive(Default)]
struct Shared {
    live: AtomicBool,
    standing: AtomicU8,
}
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum From {
    Session,
    Tools,
}
enum Event {
    Heard(From, u32, anyhow::Result<Message>),
    Tree(Arc<Tree>),
    Say(String, bool),
    Done(u64, Result<(), String>),
    Stop,
}
pub type Wake = Arc<dyn Fn() + Send + Sync>;

pub struct Bus {
    tx: Sender<Event>,
    pub asks: Receiver<Ask>,
    shared: Arc<Shared>,
}
impl Bus {
    /// Look for screen readers. `always` joins them even when none has said
    /// that it is there, and starts what they need. `wake` is called, from the
    /// thread, whenever the program should look here.
    pub fn start(address: Option<String>, always: bool, wake: Wake) -> std::io::Result<Self> {
        let (tx, rx) = channel();
        let (asks_tx, asks) = channel();
        let shared = Arc::new(Shared::default());
        let mut w = Worker {
            tx: tx.clone(),
            asks: asks_tx,
            shared: shared.clone(),
            wake,
            always,
            session: None,
            tools: None,
            joins: 0,
            home: Home::default(),
            tree: None,
            listeners: vec![],
            called: None,
            waits: HashMap::new(),
            held: vec![],
            doing: HashMap::new(),
            tickets: 0,
            again: None,
            tries: 0,
        };
        let thread = std::thread::Builder::new().name("screen-reader".into());
        thread.spawn(move || w.run(address, rx))?;
        Ok(Self { tx, asks, shared })
    }
    /// Somebody wants to know what is on the screen.
    pub fn live(&self) -> bool {
        self.shared.live.load(Relaxed)
    }
    pub fn standing(&self) -> Standing {
        Standing::ALL[self.shared.standing.load(Relaxed) as usize]
    }
    pub fn show(&self, tree: Arc<Tree>) {
        let _ = self.tx.send(Event::Tree(tree));
    }
    pub fn say(&self, text: String, hard: bool) {
        let _ = self.tx.send(Event::Say(text, hard));
    }
    pub fn done(&self, ticket: u64, how: Result<(), String>) {
        let _ = self.tx.send(Event::Done(ticket, how));
    }
}
impl Drop for Bus {
    fn drop(&mut self) {
        // It ends by itself, and nobody waits for it.
        let _ = self.tx.send(Event::Stop);
    }
}
/// Where the message bus of the session is, if there is one.
pub fn session() -> Option<String> {
    let named = std::env::var("DBUS_SESSION_BUS_ADDRESS");
    named.ok().filter(|a| !a.is_empty()).or_else(|| {
        let at = std::path::PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?).join("bus");
        at.exists().then(|| format!("unix:path={}", at.display()))
    })
}

/// What an answer is about.
enum Wait {
    Enabled,
    Address,
    Joined,
    Listeners,
}
struct Worker {
    tx: Sender<Event>,
    asks: Sender<Ask>,
    shared: Arc<Shared>,
    wake: Wake,
    always: bool,
    session: Option<Line>,
    tools: Option<Line>,
    /// Counts the connections, so that the end of an old one is known as such.
    joins: u32,
    home: Home,
    tree: Option<Arc<Tree>>,
    /// Who asked for which events.
    listeners: Vec<(String, String)>,
    called: Option<Instant>,
    waits: HashMap<(From, u32), Wait>,
    /// Questions that wait for the first tree.
    held: Vec<(Message, Instant)>,
    doing: HashMap<u64, (Message, Instant)>,
    tickets: u64,
    /// When to look for readers again after they went without a word.
    again: Option<Instant>,
    tries: u32,
}
impl Worker {
    fn run(&mut self, address: Option<String>, rx: Receiver<Event>) {
        self.stand(Standing::Waiting);
        match address.map(|a| self.open(From::Session, &a)) {
            Some(Ok(line)) => self.session = Some(line),
            _ => self.stand(Standing::Alone),
        }
        self.watch();
        loop {
            let got = match self.due() {
                Some(t) => rx.recv_timeout(t.saturating_duration_since(Instant::now())),
                None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match got {
                Ok(Event::Heard(from, join, m)) => self.heard(from, join, m),
                Ok(Event::Tree(t)) => self.show(t),
                Ok(Event::Say(text, hard)) => self.announce(&text, hard),
                Ok(Event::Done(ticket, how)) => self.finish(ticket, how),
                Ok(Event::Stop) | Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {}
            }
            self.times();
        }
    }
    fn stand(&self, s: Standing) {
        let old = self.shared.standing.swap(s as u8, Relaxed);
        if old != s as u8 {
            (self.wake)();
        }
    }
    fn open(&mut self, from: From, address: &str) -> anyhow::Result<Line> {
        let (line, mut ear) = Line::open(address)?;
        self.joins += 1;
        let (tx, join) = (self.tx.clone(), self.joins);
        let thread = std::thread::Builder::new().name("screen-reader-ear".into());
        thread.spawn(move || loop {
            let m = ear.next();
            let end = m.is_err();
            if tx.send(Event::Heard(from, join, m)).is_err() || end {
                return;
            }
        })?;
        Ok(line)
    }
    /// Send on one of the lines. One that does not take it any more is closed.
    fn send(&mut self, from: From, m: Message) -> Option<u32> {
        let line = match from {
            From::Session => &mut self.session,
            From::Tools => &mut self.tools,
        };
        let sent = line.as_mut()?.send(m);
        if sent.is_err() {
            self.lost(from);
        }
        sent.ok()
    }
    fn ask(&mut self, from: From, m: Message, wait: Wait) {
        if let Some(n) = self.send(from, m) {
            self.waits.insert((from, n), wait);
        }
    }
    fn hear(&mut self, from: From, rule: &str) {
        let m = Message::call(BUS, "/org/freedesktop/DBus", BUS, "AddMatch");
        let m = m.with([rule.into()]);
        self.send(from, Message { quiet: true, ..m });
    }
    fn lost(&mut self, from: From) {
        match from {
            From::Session => {
                self.session = None;
                self.stand(Standing::Alone);
            }
            From::Tools => {
                self.leave();
                self.stand(Standing::Waiting);
                // The bus for readers may come back, and is asked for less and
                // less often.
                let long = Duration::from_millis(500) * 2u32.pow(self.tries.min(7));
                self.tries += 1;
                self.again = Some(Instant::now() + long);
            }
        }
        self.waits.retain(|(f, _), _| *f != from);
    }
    fn leave(&mut self) {
        self.tools = None;
        self.home = Home::default();
        self.tree = None;
        self.listeners.clear();
        self.called = None;
        self.held.clear();
        self.doing.clear();
        self.shared.live.store(false, Relaxed);
    }

    // ------------------------------------------------- finding the readers

    /// Hear when readers come and go, and see whether one is there.
    fn watch(&mut self) {
        self.hear(
            From::Session,
            &format!("type='signal',sender='{BUS}',interface='{BUS}',member='NameOwnerChanged',arg0='{HOST}'"),
        );
        self.hear(
            From::Session,
            &format!("type='signal',path='{HOST_AT}',interface='{PROPERTIES}',member='PropertiesChanged'"),
        );
        self.look();
    }
    fn look(&mut self) {
        self.again = None;
        if self.always {
            return self.find();
        }
        let m = Message::call(HOST, HOST_AT, PROPERTIES, "GetAll").with([STATUS.into()]);
        // Whether one is there is no reason to start anything.
        self.ask(From::Session, Message { asleep: true, ..m }, Wait::Enabled);
    }
    fn find(&mut self) {
        if self.tools.is_none() {
            let m = Message::call(HOST, HOST_AT, HOST, "GetAddress");
            self.ask(From::Session, m, Wait::Address);
        }
    }
    fn join(&mut self, address: &str) {
        let line = match self.open(From::Tools, address) {
            Ok(line) => line,
            Err(_) => return self.stand(Standing::Failed),
        };
        self.home.name = line.name.clone();
        self.tools = Some(line);
        for member in ["EventListenerRegistered", "EventListenerDeregistered"] {
            self.hear(
                From::Tools,
                &format!("type='signal',interface='{REGISTRY}',member='{member}'"),
            );
        }
        self.hear(
            From::Tools,
            &format!("type='signal',sender='{BUS}',interface='{BUS}',member='NameOwnerChanged'"),
        );
        self.embed();
        self.stand(Standing::Ready);
    }
    /// Say that the program is there.
    fn embed(&mut self) {
        let us = Arg::Group(vec![
            self.home.name.clone().into(),
            Arg::Path(serve::HOME.into()),
        ]);
        let m = Message::call(REGISTRY, serve::HOME, "org.a11y.atspi.Socket", "Embed");
        self.ask(From::Tools, m.with([us]), Wait::Joined);
        let m = Message::call(
            REGISTRY,
            "/org/a11y/atspi/registry",
            REGISTRY,
            "GetRegisteredEvents",
        );
        self.ask(From::Tools, m, Wait::Listeners);
    }

    // ----------------------------------------------------- what comes in

    fn heard(&mut self, from: From, join: u32, m: anyhow::Result<Message>) {
        let ours = match from {
            From::Session => self.session.is_some(),
            // An older connection has ended long ago.
            From::Tools => self.tools.is_some() && join == self.joins,
        };
        if !ours {
            return;
        }
        let Ok(m) = m else {
            return self.lost(from);
        };
        match (m.kind, from) {
            (Kind::Call, From::Tools) => self.called(m),
            (Kind::Call, From::Session) => {
                let no = m.refuse("UnknownObject", "There is nothing here");
                self.send(from, no);
            }
            (Kind::Signal, _) => self.signal(from, &m),
            (Kind::Reply | Kind::Error, _) => {
                if let Some(w) = self.waits.remove(&(from, m.answers)) {
                    self.answered(w, &m);
                }
            }
        }
    }
    fn answered(&mut self, wait: Wait, m: &Message) {
        let fine = m.kind == Kind::Reply;
        match wait {
            Wait::Enabled => {
                let all = m.arg(0).map_or(&[][..], Arg::items);
                let on = all.iter().any(|p| match p {
                    Arg::Pair(k, v) => {
                        matches!(k.text(), Some("IsEnabled" | "ScreenReaderEnabled"))
                            && v.switch() == Some(true)
                    }
                    _ => false,
                });
                if on {
                    self.find();
                } else {
                    self.leave();
                    self.stand(Standing::Waiting);
                }
            }
            Wait::Address if fine && self.tools.is_none() => {
                let address = m.text(0).to_string();
                self.join(&address);
            }
            Wait::Address => {
                if self.tools.is_none() {
                    self.stand(Standing::Failed);
                }
            }
            Wait::Joined => {
                if let (true, Some([a, b])) = (fine, m.arg(0).map(Arg::items)) {
                    let s = |a: &Arg| a.text().unwrap_or_default().to_string();
                    self.home.desktop = (s(a), s(b));
                    self.tries = 0;
                }
            }
            Wait::Listeners => {
                let all = m.arg(0).map_or(&[][..], Arg::items);
                self.listeners = all
                    .iter()
                    .filter_map(|p| match p.items() {
                        [a, b, ..] => Some((a.text()?.into(), b.text()?.into())),
                        _ => None,
                    })
                    .collect();
                self.heed(true);
            }
        }
    }
    fn signal(&mut self, from: From, m: &Message) {
        let word = |i: usize| m.text(i).to_string();
        match (from, m.member.as_str()) {
            (From::Session, "PropertiesChanged") if m.text(0) == STATUS => self.look(),
            (From::Session, "NameOwnerChanged") if m.text(0) == HOST && !m.text(2).is_empty() => {
                self.look();
            }
            (From::Tools, "EventListenerRegistered") => {
                let first = self.listeners.is_empty();
                self.listeners.push((word(0), word(1)));
                self.heed(first);
            }
            (From::Tools, "EventListenerDeregistered") => {
                let gone = (word(0), word(1));
                if let Some(i) = self.listeners.iter().position(|l| *l == gone) {
                    self.listeners.swap_remove(i);
                }
                self.heed(false);
            }
            (From::Tools, "NameOwnerChanged") if m.text(2).is_empty() => {
                self.listeners.retain(|l| l.0 != m.text(0));
                self.heed(false);
            }
            (From::Tools, "NameOwnerChanged") if m.text(0) == REGISTRY => self.embed(),
            _ => {}
        }
    }
    /// Who listens has changed. The first one hears what has the focus.
    fn heed(&mut self, first: bool) {
        let here = !self.listeners.is_empty();
        if self.tools.is_some() {
            self.stand(if here {
                Standing::Listening
            } else {
                Standing::Ready
            });
        }
        match self.tree.clone() {
            Some(t) if first && here => self.tell(None, &t),
            _ => {}
        }
        self.enliven();
    }
    fn enliven(&mut self) {
        let asked = self.called.is_some_and(|t| t.elapsed() < STAYS);
        let live = self.tools.is_some() && (!self.listeners.is_empty() || asked);
        if self.shared.live.swap(live, Relaxed) != live {
            if !live {
                self.tree = None;
            }
            (self.wake)();
        }
    }
    fn called(&mut self, m: Message) {
        match (m.interface.as_str(), m.member.as_str(), m.text(1)) {
            ("org.freedesktop.DBus.Peer", "Ping", _) => {
                let yes = m.answer([]);
                self.send(From::Tools, yes);
                return;
            }
            // The registry itself, which does not mean that anybody listens.
            (PROPERTIES, "Set", "Id") if m.path == serve::HOME => {
                self.home.number = m.whole(2) as i32;
                let yes = m.answer([]);
                self.send(From::Tools, yes);
                return;
            }
            _ => {}
        }
        self.called = Some(Instant::now());
        self.enliven();
        match self.tree.clone() {
            Some(t) => self.serve(&t, m),
            None => self.held.push((m, Instant::now())),
        }
    }
    fn serve(&mut self, t: &Tree, m: Message) {
        match serve::answer(t, &self.home, &m) {
            Done::Say(a) if !m.quiet => {
                self.send(From::Tools, a);
            }
            Done::Say(_) => {}
            Done::Number(n) => {
                self.home.number = n;
                self.send(From::Tools, m.answer([]));
            }
            Done::Ask(id, deed) => {
                self.tickets += 1;
                let (ticket, at) = (self.tickets, Instant::now());
                self.doing.insert(ticket, (m, at));
                let _ = self.asks.send(Ask {
                    ticket,
                    id,
                    deed,
                    at,
                });
                (self.wake)();
            }
        }
    }

    // --------------------------------------------------- what goes out

    fn show(&mut self, t: Arc<Tree>) {
        if self.tools.is_none() || !self.shared.live.load(Relaxed) {
            return;
        }
        let old = self.tree.replace(t.clone());
        self.tell(old.as_deref(), &t);
        for (m, _) in std::mem::take(&mut self.held) {
            self.serve(&t, m);
        }
    }
    fn tell(&mut self, old: Option<&Tree>, t: &Tree) {
        if self.listeners.is_empty() {
            return;
        }
        for m in serve::events(old, t, &self.home.name) {
            if self.send(From::Tools, m).is_none() {
                return;
            }
        }
    }
    fn announce(&mut self, text: &str, hard: bool) {
        if let (Some(t), false) = (&self.tree, self.listeners.is_empty()) {
            let m = serve::announce(t, text, hard);
            self.send(From::Tools, m);
        }
    }
    fn finish(&mut self, ticket: u64, how: Result<(), String>) {
        let Some((m, _)) = self.doing.remove(&ticket) else {
            return;
        };
        let set = m.interface == PROPERTIES;
        let a = match how {
            Ok(()) if set => m.answer([]),
            Err(e) if set => m.refuse("Failed", &e),
            how => m.answer([how.is_ok().into()]),
        };
        if !m.quiet {
            self.send(From::Tools, a);
        }
    }

    // ------------------------------------------------------------- times

    /// When something has to be done although nothing comes in.
    fn due(&self) -> Option<Instant> {
        let asked = self.called.filter(|_| self.listeners.is_empty());
        let waiting = self.held.iter().chain(self.doing.values());
        let all = waiting.map(|(_, at)| *at + PATIENCE);
        all.chain(self.again).chain(asked.map(|t| t + STAYS)).min()
    }
    fn times(&mut self) {
        let now = Instant::now();
        if self.again.is_some_and(|t| now >= t) {
            self.look();
        }
        if self.called.is_some_and(|t| now >= t + STAYS) {
            self.called = None;
            self.enliven();
        }
        let late = |at: &Instant| now >= *at + PATIENCE;
        let mut gone = vec![];
        self.held.retain(|(m, at)| {
            if late(at) {
                gone.push(m.clone());
            }
            !late(at)
        });
        self.doing.retain(|_, (m, at)| {
            if late(at) {
                gone.push(m.clone());
            }
            !late(at)
        });
        for m in gone {
            self.send(From::Tools, m.refuse("NoReply", "The program is busy"));
        }
    }
}

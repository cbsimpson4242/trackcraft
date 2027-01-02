// SPDX-License-Identifier: GPL-3.0-or-later
//! For tests: a message bus of its own, and somebody on it who does what a
//! screen reader does. It is told of events, asks about what has the focus,
//! and says it. It also stands in for the services that readers start.
use super::{
    super::shell_tests::{see, SIZES},
    wire::{Arg, Ear, Kind, Line, Message, BUS},
    *,
};
use std::{
    collections::HashMap,
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
    sync::mpsc::{channel, Receiver},
};

pub const HOST: &str = "org.a11y.Bus";
pub const REGISTRY: &str = "org.a11y.atspi.Registry";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
pub const ROOT: &str = "/org/a11y/atspi/accessible/root";
pub const FACE: &str = "org.a11y.atspi.Accessible";
const EVENTS: &str = "org.a11y.atspi.Event.";

/// Runs only for the test, and starts nothing by itself.
pub struct Daemon {
    child: Child,
    pub address: String,
    _dir: tempfile::TempDir,
}
impl Daemon {
    pub fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("bus.conf");
        let text = format!(
            "<busconfig><type>session</type><listen>unix:path={}/bus</listen>\
             <policy context=\"default\"><allow send_destination=\"*\" eavesdrop=\"true\"/>\
             <allow eavesdrop=\"true\"/><allow own=\"*\"/></policy></busconfig>",
            dir.path().display()
        );
        std::fs::write(&config, text).unwrap();
        let mut child = Command::new("dbus-daemon")
            .arg(format!("--config-file={}", config.display()))
            .args(["--nofork", "--nopidfile", "--nosyslog", "--print-address"])
            .stdout(Stdio::piped())
            .spawn()
            .expect("these tests need the program dbus-daemon, from the package dbus");
        let mut address = String::new();
        let out = child.stdout.take().unwrap();
        BufReader::new(out).read_line(&mut address).unwrap();
        Self {
            child,
            address: address.trim().into(),
            _dir: dir,
        }
    }
}
impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// What the client knows about one thing after asking for all of it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Thing {
    pub path: String,
    pub role: String,
    pub name: String,
    pub about: String,
    pub parent: String,
    pub index: i64,
    pub children: i64,
    pub faces: Vec<String>,
    pub states: Vec<&'static str>,
}
impl Thing {
    pub fn is(&self, state: &str) -> bool {
        self.states.contains(&state)
    }
}
fn read_states(a: &Arg) -> Vec<&'static str> {
    let part = |i: usize| a.items().get(i).and_then(Arg::whole).unwrap_or(0) as u64;
    let all = part(0) | part(1) << 32;
    let on = |w: &&(tree::State, &'static str)| all & w.0 .0 != 0;
    tree::State::WORDS.iter().filter(on).map(|w| w.1).collect()
}

pub struct Reader {
    line: Line,
    rx: Receiver<Message>,
    address: String,
    /// A reader has said that it is there.
    pub here: bool,
    pub wants: Vec<String>,
    /// The program, by its name on the bus.
    pub app: String,
    answers: HashMap<u32, Message>,
    pub events: Vec<Message>,
}
impl Reader {
    pub fn new(bus: &Daemon, here: bool) -> Self {
        let (line, mut ear): (Line, Ear) = Line::open(&bus.address).unwrap();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            while let Ok(m) = ear.next() {
                if tx.send(m).is_err() {
                    return;
                }
            }
        });
        let mut r = Self {
            line,
            rx,
            address: bus.address.clone(),
            here,
            wants: vec![],
            app: String::new(),
            answers: HashMap::new(),
            events: vec![],
        };
        let own = |member: &str| Message::call(BUS, "/org/freedesktop/DBus", BUS, member);
        for name in [REGISTRY, HOST] {
            let m = own("RequestName").with([name.into(), 4u32.into()]);
            r.line.send(m).unwrap();
        }
        r
    }
    /// Ask for events, as readers do when they start.
    pub fn listen(&mut self) {
        let m = Message::call(BUS, "/org/freedesktop/DBus", BUS, "AddMatch");
        let rule = "type='signal',path_namespace='/org/a11y/atspi/accessible'";
        self.line.send(m.with([rule.into()])).unwrap();
        self.wants.push("object:state-changed:focused".into());
        self.tell("EventListenerRegistered");
    }
    pub fn stop(&mut self) {
        self.tell("EventListenerDeregistered");
        self.wants.clear();
    }
    fn tell(&mut self, member: &str) {
        let m = Message::signal("/org/a11y/atspi/registry", REGISTRY, member);
        let m = m.with([
            self.line.name.as_str().into(),
            self.wants[0].as_str().into(),
        ]);
        self.line.send(m).unwrap();
    }
    /// A reader starts or ends: the switch for all programs is turned.
    pub fn turn(&mut self, on: bool) {
        self.here = on;
        let m = Message::signal("/org/a11y/bus", PROPERTIES, "PropertiesChanged");
        let now = Arg::named([("IsEnabled".to_string(), on.into())]);
        let body = ["org.a11y.Status".into(), now, Arg::strings([""; 0])];
        self.line.send(m.with(body)).unwrap();
    }
    pub fn pump(&mut self) {
        while let Ok(m) = self.rx.try_recv() {
            match m.kind {
                Kind::Call => {
                    let back = self.serve(&m);
                    self.line.send(back).unwrap();
                }
                Kind::Signal if m.interface.starts_with(EVENTS) => self.events.push(m),
                Kind::Signal => {}
                _ => {
                    self.answers.insert(m.answers, m);
                }
            }
        }
    }
    fn serve(&mut self, m: &Message) -> Message {
        match m.member.as_str() {
            "GetAll" => {
                let on = |name: &str| (name.to_string(), self.here.into());
                m.answer([Arg::named([on("IsEnabled")])])
            }
            "GetAddress" => m.answer([self.address.as_str().into()]),
            "Embed" => {
                self.app = m.from.clone();
                let root = Arg::Path(ROOT.into());
                m.answer([Arg::Group(vec![self.line.name.as_str().into(), root])])
            }
            "GetRegisteredEvents" => {
                let one = |w: &String| {
                    Arg::Group(vec![self.line.name.as_str().into(), w.as_str().into()])
                };
                let all = self.wants.iter().map(one).collect();
                m.answer([Arg::List("(ss)".into(), all)])
            }
            _ => m.refuse("UnknownMethod", "The reader has no such thing"),
        }
    }
}

/// The program with a reader beside it.
pub struct Stage {
    pub a: Studio,
    pub r: Reader,
    pub size: (u32, u32),
    /// Stops when the stage goes.
    _bus: Daemon,
    /// What had the focus when it was heard last.
    at: String,
    /// That and what it was in.
    inside: Vec<String>,
}
impl Stage {
    pub fn new(a: Studio) -> Self {
        let mut s = Self::quiet(a, true);
        s.r.listen();
        s.until("the program joins", |s| {
            s.a.access_standing() == Standing::Listening && s.r.said("focused")
        });
        s.heard();
        s
    }
    /// Nobody has asked for events yet.
    pub fn quiet(mut a: Studio, here: bool) -> Self {
        let bus = Daemon::new();
        let r = Reader::new(&bus, here);
        see(&mut a);
        a.access_start(Some(bus.address.clone()), Arc::new(|| ()));
        Self {
            a,
            r,
            size: SIZES[0],
            _bus: bus,
            at: String::new(),
            inside: vec![],
        }
    }
    /// What the main loop does once.
    pub fn step(&mut self) {
        self.a.access_tick();
        super::super::shell_tests::look(&mut self.a, self.size);
        self.a.access_show(true, true);
        self.r.pump();
    }
    /// The same without a new picture, for waiting.
    fn rest(&mut self) {
        match self.a.access_tick() {
            true => self.step(),
            false => {
                self.a.access_show(true, false);
                self.r.pump();
            }
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    pub fn until(&mut self, what: &str, f: impl Fn(&Self) -> bool) {
        let begin = Instant::now();
        while !f(self) {
            assert!(
                begin.elapsed() < Duration::from_secs(20),
                "waited for: {what}, {}",
                self.a.status
            );
            self.rest();
        }
    }
    pub fn call(&mut self, path: &str, face: &str, member: &str, args: Vec<Arg>) -> Message {
        let m = Message::call(&self.r.app, path, face, member).with(args);
        let n = self.r.line.send(m).unwrap();
        self.until(member, |s| s.r.answers.contains_key(&n));
        self.r.answers.remove(&n).unwrap()
    }
    pub fn ask(&mut self, path: &str, face: &str, member: &str, args: Vec<Arg>) -> Vec<Arg> {
        let m = self.call(path, face, member, args);
        assert_eq!(m.kind, Kind::Reply, "{face}.{member}: {}", m.text(0));
        m.body
    }
    pub fn get(&mut self, path: &str, face: &str, name: &str) -> Arg {
        let args = vec![face.into(), name.into()];
        match self.ask(path, PROPERTIES, "Get", args).remove(0) {
            Arg::Any(a) => *a,
            a => a,
        }
    }
    pub fn word(&mut self, path: &str, face: &str, name: &str) -> String {
        self.get(path, face, name).text().unwrap_or_default().into()
    }

    // --------------------------------------------------------- looking around

    /// Everything there is, asked for thing by thing from the top.
    pub fn walk(&mut self) -> Vec<Thing> {
        let mut out = vec![];
        let mut open = vec![(ROOT.to_string(), String::new(), -1)];
        while let Some((path, parent, index)) = open.pop() {
            let t = self.thing(&path);
            assert_eq!(t.index, index, "{t:?}");
            assert_eq!(t.parent, parent, "{t:?}");
            let kids = self.ask(&path, FACE, "GetChildren", vec![]).remove(0);
            for (k, c) in kids.items().iter().enumerate().rev() {
                let to = c.items()[1].text().unwrap().to_string();
                open.push((to, path.clone(), k as i64));
            }
            out.push(t);
        }
        out
    }
    pub fn thing(&mut self, path: &str) -> Thing {
        let all = self.ask(path, PROPERTIES, "GetAll", vec![FACE.into()]);
        let all = all[0].items().to_vec();
        let get = |name: &str| {
            let found = all.iter().find_map(|p| match p {
                Arg::Pair(k, v) if k.text() == Some(name) => Some((**v).clone()),
                _ => None,
            });
            match found.unwrap_or_else(|| panic!("{path} has no {name}")) {
                Arg::Any(a) => *a,
                a => a,
            }
        };
        let text = |a: &Arg| a.text().unwrap_or_default().to_string();
        let parent = match path {
            ROOT => String::new(),
            _ => text(&get("Parent").items()[1]),
        };
        let role = self.ask(path, FACE, "GetRoleName", vec![]);
        let state = self.ask(path, FACE, "GetState", vec![]);
        let faces = self.ask(path, FACE, "GetInterfaces", vec![]);
        let index = self.ask(path, FACE, "GetIndexInParent", vec![]);
        Thing {
            path: path.into(),
            role: text(&role[0]),
            name: text(&get("Name")),
            about: text(&get("Description")),
            parent,
            index: index[0].whole().unwrap(),
            children: get("ChildCount").whole().unwrap(),
            faces: faces[0].items().iter().map(text).collect(),
            states: read_states(&state[0]),
        }
    }
    /// Everything at once, as those take it who keep a copy.
    pub fn all(&mut self) -> Vec<Thing> {
        let m = self.ask(
            "/org/a11y/atspi/cache",
            "org.a11y.atspi.Cache",
            "GetItems",
            vec![],
        );
        let text = |a: &Arg| a.text().unwrap_or_default().to_string();
        let thing = |a: &Arg| {
            let p = a.items();
            Thing {
                path: text(&p[0].items()[1]),
                role: tree::Role::ALL
                    .iter()
                    .find(|r| **r as i64 == p[7].whole().unwrap())
                    .unwrap()
                    .word()
                    .into(),
                name: text(&p[6]),
                about: text(&p[8]),
                parent: text(&p[2].items()[1]),
                index: p[3].whole().unwrap(),
                children: p[4].whole().unwrap(),
                faces: p[5].items().iter().map(text).collect(),
                states: read_states(&p[9]),
            }
        };
        m[0].items().iter().map(thing).collect()
    }
    /// The one of this role whose name begins like this.
    pub fn find(&mut self, role: &str, name: &str) -> Thing {
        let mut all = self.all();
        match all
            .iter()
            .position(|t| t.role == role && t.name.starts_with(name))
        {
            Some(i) => all.swap_remove(i),
            None => {
                let near: Vec<_> = all
                    .iter()
                    .filter(|t| t.role == role)
                    .map(|t| &t.name)
                    .collect();
                panic!("no {role} {name:?} among {near:?}")
            }
        }
    }
    pub fn focused(&mut self) -> Thing {
        let mut all = self.all();
        let on: Vec<usize> = (0..all.len()).filter(|i| all[*i].is("focused")).collect();
        assert_eq!(on.len(), 1, "one thing has the focus");
        all.swap_remove(on[0])
    }

    // ----------------------------------------------------------- doing things

    /// Whether it was done.
    pub fn act(&mut self, t: &Thing, what: &str) -> bool {
        let face = "org.a11y.atspi.Action";
        let all = self.ask(&t.path, face, "GetActions", vec![]).remove(0);
        let name = |a: &Arg| a.items()[0].text() == Some(what);
        let i = all.items().iter().position(name);
        let i = i.unwrap_or_else(|| panic!("{t:?} cannot {what}"));
        let done = self.ask(&t.path, face, "DoAction", vec![(i as i32).into()]);
        done[0].switch().unwrap()
    }
    /// Set the number of something. What went wrong, if that is refused.
    pub fn set(&mut self, t: &Thing, v: f64) -> Result<(), String> {
        let args = vec![
            "org.a11y.atspi.Value".into(),
            "CurrentValue".into(),
            Arg::any(v),
        ];
        let m = self.call(&t.path, PROPERTIES, "Set", args);
        match m.kind {
            Kind::Reply => Ok(()),
            _ => Err(m.text(0).into()),
        }
    }
    /// Low, high, step and present value.
    pub fn number(&mut self, t: &Thing) -> [f64; 4] {
        let all = [
            "MinimumValue",
            "MaximumValue",
            "MinimumIncrement",
            "CurrentValue",
        ];
        all.map(|n| {
            self.get(&t.path, "org.a11y.atspi.Value", n)
                .number()
                .unwrap()
        })
    }
    pub fn value(&mut self, t: &Thing) -> String {
        self.word(&t.path, "org.a11y.atspi.Value", "Text")
    }
    pub fn text(&mut self, t: &Thing) -> String {
        let args = vec![0.into(), (-1).into()];
        let all = self.ask(&t.path, "org.a11y.atspi.Text", "GetText", args);
        all[0].text().unwrap().into()
    }

    // ------------------------------------------------------------- speaking

    pub fn key(&mut self, k: &str) {
        self.r.events.clear();
        if let Err(e) = super::super::shell_tests::key(&mut self.a, k) {
            // As the main loop reports it.
            self.a.status = format!("{e:#}").into();
            self.a.access_fail(&format!("{e:#}"));
        }
        self.settle();
    }
    pub fn type_in(&mut self, text: &str) {
        self.r.events.clear();
        self.a.type_text(text).unwrap();
        self.settle();
    }
    /// Until all that was brought about has come: an answer comes after it.
    pub fn settle(&mut self) {
        self.step();
        self.step();
        self.until("the tree", |s| !s.a.access.owed);
        self.get(ROOT, FACE, "Name");
        self.r.pump();
    }
    /// What is said about a thing when it gets the focus.
    pub fn says(&mut self, path: &str) -> String {
        let t = self.thing(path);
        let mut out = vec![];
        let has = |f: &str| t.faces.iter().any(|x| x.ends_with(f));
        if !t.name.is_empty() {
            out.push(t.name.clone());
        }
        match t.role.as_str() {
            "toggle button" => {
                out.push(t.role.clone());
                out.push(
                    if t.is("pressed") {
                        "pressed"
                    } else {
                        "not pressed"
                    }
                    .into(),
                );
            }
            "entry" => {
                out.push(t.role.clone());
                out.push(self.text(&t));
            }
            "list item" | "tree item" | "page tab" => {
                let p = self.thing(&t.parent);
                if t.role == "page tab" {
                    out.push(t.role.clone());
                }
                if t.is("expandable") {
                    out.push(
                        if t.is("expanded") {
                            "expanded"
                        } else {
                            "collapsed"
                        }
                        .into(),
                    );
                }
                out.push(format!("{} of {}", t.index + 1, p.children));
            }
            "panel" => {}
            _ => out.push(t.role.clone()),
        }
        if has(".Value") {
            out.push(self.value(&t));
        }
        if !t.is("enabled") {
            out.push("grayed".into());
        }
        out.retain(|p| !p.is_empty());
        out.join(", ")
    }
    /// Names of what is entered on the way to a thing from what had the focus
    /// before.
    fn around(&mut self, to: &str) -> String {
        let mut all = vec![];
        let mut at = self.thing(to).parent;
        while at != ROOT && !at.is_empty() {
            all.push(self.thing(&at));
            at = all.last().unwrap().parent.clone();
        }
        let mut out = String::new();
        for t in all.iter().rev() {
            let known = self.inside.contains(&t.path);
            let tells = matches!(
                t.role.as_str(),
                "panel" | "dialog" | "list item" | "tree item"
            );
            if !known && tells && !t.name.is_empty() {
                out += &t.name;
                out += if t.role == "dialog" {
                    " dialog: "
                } else {
                    ": "
                };
            }
        }
        self.inside = all.into_iter().map(|t| t.path).collect();
        self.inside.push(to.into());
        out
    }
    /// What is heard of the events that have come: the focus, changes to what
    /// has it, and what is announced.
    pub fn heard(&mut self) -> Vec<String> {
        let all = std::mem::take(&mut self.r.events);
        let mut out = vec![];
        let mut focus = std::mem::take(&mut self.at);
        for m in &all {
            let any = |m: &Message| match m.arg(3) {
                Some(Arg::Any(a)) => a.text().unwrap_or_default().to_string(),
                a => a.and_then(Arg::text).unwrap_or_default().to_string(),
            };
            match (m.member.as_str(), m.text(0)) {
                ("StateChanged", "focused") if m.whole(1) == 1 => {
                    let around = self.around(&m.path);
                    focus = m.path.clone();
                    let own = self.says(&focus);
                    out.push(around + &own);
                }
                ("PropertyChange", "accessible-value") if m.path == focus => {
                    let t = self.thing(&m.path);
                    out.push(self.value(&t));
                }
                ("StateChanged", "pressed" | "checked" | "expanded") if m.path == focus => {
                    let on = if m.whole(1) == 1 { "" } else { "not " };
                    let word = m.text(0);
                    if word != "checked" {
                        out.push(format!("{on}{word}"));
                    }
                }
                ("PropertyChange", "accessible-name") if m.path == focus => {
                    out.push(any(m));
                }
                ("TextChanged", what) => out.push(format!("{what}: {}", any(m))),
                ("Announcement", _) => {
                    let hard = if m.whole(1) == 2 { "! " } else { "~ " };
                    out.push(format!("{hard}{}", any(m)));
                }
                _ => {}
            }
        }
        self.at = focus;
        out
    }
}
impl Reader {
    /// Whether an event with this detail has come.
    pub fn said(&self, detail: &str) -> bool {
        self.events.iter().any(|m| m.text(0) == detail)
    }
    /// Whether an announcement with these words has come.
    pub fn announced(&self, words: &str) -> bool {
        let text = |m: &Message| match m.arg(3) {
            Some(Arg::Any(a)) => a.text().unwrap_or_default().contains(words),
            a => a.and_then(Arg::text).is_some_and(|t| t.contains(words)),
        };
        let all = self.events.iter().filter(|m| m.member == "Announcement");
        all.into_iter().any(text)
    }
}

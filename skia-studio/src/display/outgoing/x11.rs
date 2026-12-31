// SPDX-License-Identifier: GPL-3.0-or-later
//! Dragging out on X11: the protocol XDND, version 5, from the side of the
//! source, and the clipboard. SDL holds the pointer as long as the button is
//! down, so this only asks where it is, sixty times a second, and talks to the
//! window below it.
use super::{
    copied, dragged, late, written,
    xcb::{half, word, Ask, Xcb},
    End, Line, News, Order, Patience, Picture,
};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

const STEP: Duration = Duration::from_millis(14);
/// The version spoken here, and the oldest one that is worth talking to.
const VERSION: u32 = 5;
const OLDEST: u32 = 3;
const ESCAPE: u32 = 0xff1b;

/// Numbers of the core protocol.
const ATOM: u32 = 4;
const INTEGER: u32 = 19;
const WINDOW: u32 = 33;
const PROPERTY_CHANGES: u32 = 1 << 22;
const STRUCTURE: u32 = 1 << 17;
const BUTTON: u16 = 1 << 8;

macro_rules! atoms {
    ($($field:ident $name:literal),* $(,)?) => {
        struct Atoms { $($field: u32),* }
        impl Atoms {
            fn read(x: &Xcb) -> Option<Self> {
                Some(Self { $($field: atom(x, $name)?),* })
            }
        }
    };
}
atoms! {
    aware "XdndAware", proxy "XdndProxy", types "XdndTypeList", enter "XdndEnter",
    position "XdndPosition", status "XdndStatus", leave "XdndLeave", drop "XdndDrop",
    finished "XdndFinished", selection "XdndSelection", copy "XdndActionCopy",
    clipboard "CLIPBOARD", targets "TARGETS", stamp "TIMESTAMP",
    kind "_NET_WM_WINDOW_TYPE", dnd "_NET_WM_WINDOW_TYPE_DND",
    solid "_NET_WM_WINDOW_OPACITY", time "TRACKCRAFT_TIME",
}
fn atom(x: &Xcb, name: &str) -> Option<u32> {
    let a = Ask::new(16, 0).half(name.len() as u16).half(0);
    Some(word(&x.ask(a.bytes(name.as_bytes()))?, 8)).filter(|a| *a != 0)
}

/// The connection, and what is known of the display.
pub struct Desk {
    x: Xcb,
    atoms: Atoms,
    /// Of the types that are offered, in the order of `mod.rs`.
    kinds: Vec<(u32, &'static str)>,
    root: u32,
    visual: u32,
    depth: u8,
    /// Pictures can be given to the server as they are made here.
    plain: bool,
    escape: Option<usize>,
    /// Never seen. It owns what is offered.
    own: u32,
    shape: Option<u8>,
}
impl Desk {
    pub fn open(name: Option<&str>) -> Option<Self> {
        let x = Xcb::open(name)?;
        let s = &x.setup;
        let byte = |at: usize| s.get(at).copied().unwrap_or_default();
        let mut at = 40 + usize::from(half(s, 24)).next_multiple_of(4) + usize::from(byte(29)) * 8;
        for _ in 0..x.screen {
            let depths = byte(at + 39);
            at += 40;
            for _ in 0..depths {
                at += 8 + usize::from(half(s, at + 2)) * 24;
            }
        }
        let (root, visual, depth) = (word(s, at), word(s, at + 32), byte(at + 38));
        // Four bytes for a pixel, the lowest one first, as Skia writes them.
        let plain = byte(30) == 0 && matches!(depth, 24 | 32);
        let (first, last) = (byte(34), byte(35));
        let count = last.saturating_sub(first).saturating_add(1);
        let keys = x.ask(Ask::new(101, 0).bytes(&[first, count, 0, 0]))?;
        let per = usize::from(keys[1]).max(1);
        let escape = (32..keys.len())
            .step_by(4)
            .position(|k| word(&keys, k) == ESCAPE)
            .map(|k| usize::from(first) + k / per);
        let atoms = Atoms::read(&x)?;
        let mut kinds: Vec<(u32, &'static str)> = vec![];
        for name in copied().chain(dragged()) {
            if !kinds.iter().any(|k| k.1 == name) {
                kinds.push((atom(&x, name)?, name));
            }
        }
        let name = b"SHAPE";
        let shape = Ask::new(98, 0).half(name.len() as u16).half(0).bytes(name);
        let shape = x.ask(shape).filter(|a| a[8] != 0).map(|a| a[9]);
        let own = x.id();
        // Input only, of one point, and watched for its properties.
        let make = Ask::new(1, 0).words(&[own, root]).half(0).half(0);
        let make = make.half(1).half(1).half(0).half(2).word(0);
        x.tell(make.word(1 << 11).word(PROPERTY_CHANGES));
        x.flush();
        Some(Self {
            x,
            atoms,
            kinds,
            root,
            visual,
            depth,
            plain,
            escape,
            own,
            shape,
        })
    }
    fn put(&self, window: u32, name: u32, kind: u32, wide: bool, data: &[u8]) {
        let (format, count) = if wide {
            (32, data.len() / 4)
        } else {
            (8, data.len())
        };
        let ask = Ask::new(18, 0).words(&[window, name, kind]);
        let ask = ask.bytes(&[format, 0, 0, 0]).word(count as u32);
        self.x.tell(ask.bytes(data));
    }
    fn words(&self, window: u32, name: u32, kind: u32, all: &[u32]) {
        let data: Vec<u8> = all.iter().flat_map(|n| n.to_ne_bytes()).collect();
        self.put(window, name, kind, true, &data);
    }
    /// The first word of a property.
    fn get(&self, window: u32, name: u32, kind: u32) -> Option<u32> {
        let a = Ask::new(20, 0).words(&[window, name, kind, 0, 1]);
        let a = self.x.ask(a)?;
        (a[1] == 32 && word(&a, 16) >= 1).then(|| word(&a, 32))
    }
    /// The clock of the server, which every message carries. It comes with
    /// news about a property. Other events that come first go to `events`.
    fn time(&self, events: &mut Vec<[u8; 32]>) -> u32 {
        self.words(self.own, self.atoms.time, INTEGER, &[]);
        // Any answer, behind which the news must have come.
        self.x.ask(Ask::new(43, 0));
        let mut now = 0;
        while let Some(e) = self.x.read() {
            match e[0] & 0x7f == 28 && word(&e, 8) == self.atoms.time {
                true => now = word(&e, 12),
                false => events.push(e),
            }
        }
        now
    }
    fn message(&self, to: Target, kind: u32, data: [u32; 5]) {
        let mut e = vec![33, 32, 0, 0];
        for n in [to.window, kind].into_iter().chain(data) {
            e.extend(n.to_ne_bytes());
        }
        self.x.tell(Ask::new(25, 0).words(&[to.sent, 0]).bytes(&e));
    }
    /// Where the pointer is, and whether the button is down.
    fn pointer(&self) -> Option<((i16, i16), bool)> {
        let a = self.x.ask(Ask::new(38, 0).word(self.root))?;
        let at = (half(&a, 16) as i16, half(&a, 18) as i16);
        Some((at, half(&a, 24) & BUTTON != 0))
    }
    fn escaped(&self) -> bool {
        let Some(k) = self.escape else { return false };
        let keys = self.x.ask(Ask::new(44, 0));
        keys.is_some_and(|a| a.get(8 + k / 8).is_some_and(|b| b >> (k % 8) & 1 != 0))
    }
    fn takes(&self, window: u32) -> Option<Target> {
        let a = &self.atoms;
        // Another window may speak for this one, and says so itself.
        let other = self.get(window, a.proxy, WINDOW);
        let other = other.filter(|p| self.get(*p, a.proxy, WINDOW) == Some(*p));
        let sent = other.unwrap_or(window);
        let version = self.get(sent, a.aware, ATOM)?;
        (version >= OLDEST).then_some(Target {
            window,
            sent,
            version: version.min(VERSION),
        })
    }
    fn under(&self, (x, y): (i16, i16), own: &[Own]) -> Under {
        let mut at = self.root;
        let mut below = Under::Nothing;
        // No program nests its windows deeper.
        for _ in 0..64 {
            let ask = Ask::new(40, 0).words(&[self.root, at]);
            let Some(a) = self.x.ask(ask.half(x as u16).half(y as u16)) else {
                break;
            };
            if let Some(o) = own.iter().find(|o| o.window == at) {
                let place = (half(&a, 12) as i16, half(&a, 14) as i16);
                return Under::Own(Some((o.window, place)));
            }
            if own.iter().any(|o| o.frame == at) {
                below = Under::Own(None);
            } else if at != self.root && !matches!(below, Under::Own(_)) {
                if let Some(t) = self.takes(at) {
                    return Under::Other(t);
                }
            }
            at = word(&a, 8);
            if at == 0 {
                break;
            }
        }
        match below {
            Under::Nothing => self
                .takes(self.root)
                .filter(|t| t.sent != t.window)
                .map_or(Under::Nothing, Under::Other),
            own => own,
        }
    }
    /// The windows of this program, each with the one that the desktop has put
    /// around it.
    fn frames(&self, own: &[u64]) -> Vec<Own> {
        let mut all = vec![];
        for window in own.iter().map(|w| *w as u32) {
            let mut frame = window;
            while let Some(a) = self.x.ask(Ask::new(15, 0).word(frame)) {
                match word(&a, 12) {
                    0 => break,
                    parent if parent == self.root => break,
                    parent => frame = parent,
                }
            }
            all.push(Own { window, frame });
        }
        all
    }
    /// A small window that goes along with the pointer and takes no clicks.
    fn show(&self, p: &Picture) -> Option<u32> {
        let (w, h) = (p.width as u16, p.height as u16);
        if !self.plain || w == 0 || h == 0 || p.pixels.len() != p.width * p.height * 4 {
            return None;
        }
        let x = &self.x;
        let (map, tool, window) = (x.id(), x.id(), x.id());
        x.tell(
            Ask::new(53, self.depth)
                .words(&[map, self.root])
                .half(w)
                .half(h),
        );
        x.tell(Ask::new(55, 0).words(&[tool, map, 0]));
        // A request has a largest size, so the rows go in portions.
        let row = p.width * 4;
        let most = (200_000 / row).max(1);
        for (k, part) in p.pixels.chunks(row * most).enumerate() {
            let rows = (part.len() / row) as u16;
            let ask = Ask::new(72, 2).words(&[map, tool]).half(w).half(rows);
            let ask = ask.half(0).half((k * most) as u16);
            x.tell(ask.bytes(&[0, self.depth, 0, 0]).bytes(part));
        }
        let ask = Ask::new(1, self.depth).words(&[window, self.root]);
        let ask = ask
            .half(-9999i16 as u16)
            .half(-9999i16 as u16)
            .half(w)
            .half(h);
        let ask = ask.half(0).half(1).word(self.visual);
        // Its picture, no border, and nothing for the window manager to do.
        x.tell(ask.word(1 | 1 << 3 | 1 << 9).words(&[map, 0, 1]));
        x.tell(Ask::new(54, 0).word(map));
        x.tell(Ask::new(60, 0).word(tool));
        self.words(window, self.atoms.kind, ATOM, &[self.atoms.dnd]);
        let solid = (u32::MAX as f64 * 0.9) as u32;
        self.words(window, self.atoms.solid, 6, &[solid]);
        if let Some(code) = self.shape {
            // The part that the pointer can hit: none.
            let ask = Ask::new(code, 1).bytes(&[0, 2, 0, 0]).word(window);
            x.tell(ask.half(0).half(0));
        }
        x.tell(Ask::new(8, 0).word(window));
        Some(window)
    }
    fn place(&self, window: u32, (x, y): (i16, i16)) {
        // Where it is, and above all others.
        let ask = Ask::new(12, 0).word(window).half(1 | 2 | 1 << 6).half(0);
        self.x
            .tell(ask.words(&[x as i32 as u32, y as i32 as u32, 0]));
    }
    fn own(&self, selection: u32, time: u32) -> bool {
        let ask = Ask::new(22, 0).words(&[self.own, selection, time]);
        self.x.tell(ask);
        let a = self.x.ask(Ask::new(23, 0).word(selection));
        a.is_some_and(|a| word(&a, 8) == self.own)
    }
    /// Another program asks for what is offered.
    fn answer(&self, e: &[u8; 32], files: Option<&[PathBuf]>, since: u32) -> bool {
        let [asker, selection, target, property] = [12, 16, 20, 24].map(|at| word(e, at));
        let property = if property == 0 { target } else { property };
        let clip = selection == self.atoms.clipboard;
        let offered = |name: &str| match clip {
            true => copied().any(|k| k == name),
            false => dragged().any(|k| k == name),
        };
        let kind = self.kinds.iter().find(|k| k.0 == target && offered(k.1));
        let done = match (files, kind) {
            (None, _) => false,
            _ if target == self.atoms.targets => {
                let kinds = self.kinds.iter().filter(|k| offered(k.1)).map(|k| k.0);
                let all: Vec<u32> = [target, self.atoms.stamp]
                    .into_iter()
                    .chain(kinds)
                    .collect();
                self.words(asker, property, ATOM, &all);
                true
            }
            _ if target == self.atoms.stamp => {
                self.words(asker, property, INTEGER, &[since]);
                true
            }
            (Some(files), Some((atom, name))) => match written(name, files) {
                Some(data) => {
                    self.put(asker, property, *atom, false, &data);
                    true
                }
                None => false,
            },
            _ => false,
        };
        let mut n = vec![31, 0, 0, 0];
        let property = if done { property } else { 0 };
        for w in [word(e, 4), asker, selection, target, property, 0, 0] {
            n.extend(w.to_ne_bytes());
        }
        self.x.tell(Ask::new(25, 0).words(&[asker, 0]).bytes(&n));
        done && kind.is_some()
    }
}
#[derive(Clone, Copy, Debug)]
struct Own {
    window: u32,
    frame: u32,
}
#[derive(Clone, Copy, Debug, PartialEq)]
struct Target {
    window: u32,
    /// The window that gets the messages.
    sent: u32,
    version: u32,
}
enum Under {
    Nothing,
    Own(Option<(u32, (i16, i16))>),
    Other(Target),
}
/// What is on its way out.
struct Drag {
    held: bool,
    files: Option<Vec<PathBuf>>,
    picture: Option<Picture>,
    shown: Option<u32>,
    target: Option<Target>,
    /// Over a window of this program again.
    home: bool,
    takes: bool,
    /// The last place that was told, and since when it waits for an answer.
    told: Option<(i16, i16)>,
    waits: Option<Instant>,
    /// Where the button went up, and when.
    up: Option<((i16, i16), Instant)>,
    dropped: Option<Instant>,
    asked: bool,
}
struct Out {
    desk: Desk,
    line: Line,
    patience: Patience,
    own: Vec<Own>,
    watching: bool,
    /// The last drag ended outside, before SDL told that the button is up.
    gone: bool,
    /// While watching: it has been told that the pointer is outside.
    left: bool,
    drag: Option<Drag>,
    events: Vec<[u8; 32]>,
    /// What the last drag offered. Some programs ask late.
    last: Option<Vec<PathBuf>>,
    clip: Option<Vec<PathBuf>>,
    since: [u32; 2],
}

pub(super) fn run(desk: Desk, line: Line, patience: Patience) {
    let mut out = Out {
        desk,
        line,
        patience,
        own: vec![],
        watching: false,
        gone: false,
        left: false,
        drag: None,
        events: vec![],
        last: None,
        clip: None,
        since: [0; 2],
    };
    loop {
        let busy = out.watching || out.drag.is_some();
        let fd = out.desk.x.fd;
        if out.events.is_empty() {
            out.line.wait(fd, busy.then_some(STEP));
        }
        while let Some(order) = out.line.next() {
            if !out.order(order) {
                out.finish(End::Cancelled);
                out.desk.x.flush();
                return;
            }
        }
        out.listen();
        out.step();
        out.listen();
        out.desk.x.flush();
        if out.desk.x.broken() {
            out.finish(End::Failed);
            // Nothing is left to do but to say so.
            while !matches!(out.line.orders.recv(), Err(_) | Ok(Order::Quit)) {}
            return;
        }
    }
}
impl Out {
    fn order(&mut self, order: Order) -> bool {
        match order {
            Order::Quit => return false,
            Order::Watch(own) => {
                self.own = self.desk.frames(&own);
                (self.watching, self.left, self.gone) = (true, false, false);
            }
            Order::Idle => self.watching = false,
            Order::Begin { picture, held, .. } => {
                self.finish(End::Cancelled);
                (self.last, self.gone) = (None, false);
                self.drag = Some(Drag {
                    held,
                    files: None,
                    picture,
                    shown: None,
                    target: None,
                    home: false,
                    takes: false,
                    told: None,
                    waits: None,
                    up: None,
                    dropped: None,
                    asked: false,
                });
            }
            Order::Files(files) => {
                let time = self.desk.time(&mut self.events);
                if let Some(d) = &mut self.drag {
                    d.files = Some(files);
                    self.since[0] = time;
                    let a = &self.desk.atoms;
                    let kinds: Vec<u32> = dragged()
                        .filter_map(|n| Some(self.desk.kinds.iter().find(|k| k.1 == n)?.0))
                        .collect();
                    self.desk.words(self.desk.own, a.types, ATOM, &kinds);
                    if !self.desk.own(a.selection, time) {
                        self.finish(End::Failed);
                    }
                }
            }
            Order::Failed => self.finish(End::Failed),
            Order::Cancel => self.finish(End::Cancelled),
            Order::Settle(tell) => {
                let _ = tell.send(self.settle());
            }
            Order::Clipboard(files, tell) => {
                let time = self.desk.time(&mut self.events);
                self.since[1] = time;
                self.clip = Some(files);
                let done = self.desk.own(self.desk.atoms.clipboard, time);
                if !done {
                    self.clip = None;
                }
                let _ = tell.send(done);
            }
        }
        true
    }
    /// The button is up, as SDL has it. Was that outside?
    fn settle(&mut self) -> bool {
        if self.gone {
            return true;
        }
        let Some((at, _)) = self.desk.pointer() else {
            return false;
        };
        let inside = matches!(self.desk.under(at, &self.own), Under::Own(_));
        if let Some(d) = &mut self.drag {
            let (at, _) = *d.up.get_or_insert((at, Instant::now()));
            let inside = matches!(self.desk.under(at, &self.own), Under::Own(_));
            return d.held || !inside;
        }
        // Too quick for a step in between. The files are still made, and go to
        // where the button went up.
        if self.watching && !inside && !self.left {
            self.left = true;
            self.line.tell(News::Left);
        }
        self.watching && !inside
    }
    /// It is over, or there was none.
    fn finish(&mut self, end: End) {
        if self.drag.as_ref().is_some_and(|d| d.dropped.is_none()) {
            self.leave();
        }
        let Some(d) = self.drag.take() else { return };
        if let Some(w) = d.shown {
            self.desk.x.tell(Ask::new(4, 0).word(w));
        }
        self.last = d.files;
        self.watching = false;
        self.gone = end != End::Home;
        self.line.tell(News::End(end));
    }
    fn leave(&mut self) {
        let Some(d) = &mut self.drag else { return };
        if let Some(t) = d.target.take() {
            let a = &self.desk.atoms;
            self.desk.message(t, a.leave, [self.desk.own, 0, 0, 0, 0]);
        }
        (d.waits, d.told) = (None, None);
        if std::mem::take(&mut d.takes) {
            self.line.tell(News::Over(false));
        }
    }
    fn listen(&mut self) {
        loop {
            let e = match self.events.is_empty() {
                false => self.events.remove(0),
                true => match self.desk.x.next() {
                    Some(e) => e,
                    None => return,
                },
            };
            let a = &self.desk.atoms;
            match e[0] & 0x7f {
                // An error: the window that it is about is gone.
                0 => self.gone(word(&e, 4)),
                17 => self.gone(word(&e, 8)),
                29 => {
                    let selection = word(&e, 12);
                    // One from before the last copy says nothing any more.
                    let new = word(&e, 4).wrapping_sub(self.since[1]) as i32 >= 0;
                    if selection == a.clipboard && new {
                        self.clip = None;
                    }
                }
                30 => {
                    let clip = word(&e, 16) == a.clipboard;
                    let drag = self.drag.as_ref().and_then(|d| d.files.as_ref());
                    let files = match clip {
                        true => self.clip.as_ref(),
                        false => drag.or(self.last.as_ref()),
                    };
                    let since = self.since[usize::from(clip)];
                    let given = self.desk.answer(&e, files.map(|f| &f[..]), since);
                    if let Some(d) = self.drag.as_mut().filter(|_| given && !clip) {
                        d.asked = true;
                    }
                }
                33 => self.heard(&e),
                _ => {}
            }
        }
    }
    fn gone(&mut self, window: u32) {
        let Some(d) = &mut self.drag else { return };
        if !d
            .target
            .is_some_and(|t| t.window == window || t.sent == window)
        {
            return;
        }
        d.target = None;
        if d.dropped.is_some() || d.up.is_some() {
            return self.finish(End::Vanished);
        }
        self.leave();
    }
    /// What is below the pointer has answered.
    fn heard(&mut self, e: &[u8; 32]) {
        let (kind, from, flags) = (word(e, 8), word(e, 12), word(e, 16));
        let a = &self.desk.atoms;
        let Some(d) = &mut self.drag else { return };
        let Some(t) = d.target.filter(|t| t.window == from) else {
            return;
        };
        if kind == a.status {
            d.waits = None;
            let takes = flags & 1 != 0;
            if std::mem::replace(&mut d.takes, takes) != takes {
                self.line.tell(News::Over(takes));
            }
        } else if kind == a.finished && d.dropped.is_some() {
            // Only the newest version says whether it worked.
            let taken = t.version < 5 || flags & 1 != 0;
            self.finish(if taken { End::Taken } else { End::Refused });
        }
    }
    fn step(&mut self) {
        if self.drag.is_none() {
            return self.watch();
        }
        let up = self.drag.as_ref().and_then(|d| d.up);
        if let Some(since) = self.drag.as_ref().and_then(|d| d.dropped) {
            if late(since, self.patience.taking) {
                let asked = self.drag.as_ref().is_some_and(|d| d.asked);
                self.finish(if asked { End::Taken } else { End::Silent });
            }
            return;
        }
        if self.desk.escaped() {
            return self.finish(End::Cancelled);
        }
        let at = match (up, self.desk.pointer()) {
            (Some((at, _)), _) => at,
            (None, Some((at, down))) => {
                if let Some(d) = self.drag.as_mut().filter(|_| !down) {
                    d.up = Some((at, Instant::now()));
                }
                at
            }
            (None, None) => return self.finish(End::Failed),
        };
        let under = self.desk.under(at, &self.own);
        let Some(d) = &mut self.drag else { return };
        let up = d.up;
        if let (Under::Own(place), false) = (&under, d.held) {
            if !d.home {
                d.home = true;
                if let Some(w) = d.shown {
                    self.desk.x.tell(Ask::new(10, 0).word(w));
                }
                let place = place.map(|(w, (x, y))| (w.into(), x.into(), y.into()));
                self.leave();
                self.line.tell(News::Back(place));
            }
            if up.is_some() {
                self.finish(End::Home);
            }
            return;
        }
        if std::mem::take(&mut d.home) {
            if let Some(w) = d.shown {
                self.desk.x.tell(Ask::new(8, 0).word(w));
            }
            self.line.tell(News::Left);
        }
        if d.shown.is_none() {
            // Made once. Without one the drag works all the same.
            if let Some(p) = d.picture.take() {
                d.shown = self.desk.show(&p);
            }
        }
        if let Some(w) = d.shown {
            let near = |n: i16| n.saturating_add(14);
            self.desk.place(w, (near(at.0), near(at.1)));
        }
        if d.files.is_none() {
            // They are still being written. The drop waits for them.
            return;
        }
        let target = match under {
            Under::Other(t) => Some(t),
            _ => None,
        };
        if target != d.target {
            self.leave();
            if let Some(t) = target {
                self.enter(t);
            }
        }
        self.over(at, up);
    }
    fn watch(&mut self) {
        if !self.watching || self.left {
            return;
        }
        if let Some((at, down)) = self.desk.pointer() {
            if down && !matches!(self.desk.under(at, &self.own), Under::Own(_)) {
                self.left = true;
                self.line.tell(News::Left);
            }
        }
    }
    fn enter(&mut self, t: Target) {
        // To hear when it goes away.
        let ask = Ask::new(2, 0).words(&[t.window, 1 << 11, STRUCTURE]);
        self.desk.x.tell(ask);
        let mut data = [self.desk.own, t.version << 24 | 1, 0, 0, 0];
        for (k, name) in dragged().take(3).enumerate() {
            data[2 + k] = self
                .desk
                .kinds
                .iter()
                .find(|k| k.1 == name)
                .map_or(0, |k| k.0);
        }
        self.desk.message(t, self.desk.atoms.enter, data);
        if let Some(d) = &mut self.drag {
            d.target = Some(t);
        }
    }
    /// Over another program: tell it where, and let go once it has answered.
    fn over(&mut self, at: (i16, i16), up: Option<((i16, i16), Instant)>) {
        let Some(d) = &self.drag else { return };
        let Some(t) = d.target else {
            if up.is_some() {
                self.finish(End::Refused);
            }
            return;
        };
        if d.waits.is_some() {
            // The clock runs from when the button went up, or from the last
            // word to it if the files were late.
            let since = up.map(|(_, u)| u.max(d.waits.unwrap_or(u)));
            if since.is_some_and(|s| late(s, self.patience.answer)) {
                self.finish(End::Silent);
            }
            return;
        }
        if d.told != Some(at) {
            let time = self.desk.time(&mut self.events);
            let place = u32::from(at.0 as u16) << 16 | u32::from(at.1 as u16);
            let a = &self.desk.atoms;
            self.desk
                .message(t, a.position, [self.desk.own, 0, place, time, a.copy]);
            if let Some(d) = &mut self.drag {
                (d.told, d.waits) = (Some(at), Some(Instant::now()));
            }
        } else if up.is_some() {
            if !d.takes {
                return self.finish(End::Refused);
            }
            let time = self.desk.time(&mut self.events);
            let a = &self.desk.atoms;
            self.desk.message(t, a.drop, [self.desk.own, 0, time, 0, 0]);
            if let Some(d) = &mut self.drag {
                d.dropped = Some(Instant::now());
                if let Some(w) = d.shown.take() {
                    self.desk.x.tell(Ask::new(4, 0).word(w));
                }
            }
        }
    }
}

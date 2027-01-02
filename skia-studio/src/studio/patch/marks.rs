// SPDX-License-Identifier: GPL-3.0-or-later
//! Texts and frames on the canvas, modules put into a cable or in the place of
//! another, drawn curves, and whose patch the canvas shows.
use super::*;
use crate::{
    audio::modular::{Region, Remark, MAX_TEXT, POINT, POINTS},
    session::notefx::{self, Device, Program, MAX_DEVICES},
};

/// Whose patch is on the canvas.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Home {
    /// The one that plays or changes the sound of the track.
    #[default]
    Track,
    /// A note effect of the track, by its place in the chain.
    Notes(usize),
}
/// A text or a frame, by position in the patch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Text(usize),
    Frame(usize),
}

/// Characters in one line of a text, and how wide and high it is.
const LINE: usize = 34;
pub const LINE_H: f32 = 15.;
const LARGE: f32 = 2.2;
/// Height of a frame's title, and side of the corner that sizes it.
pub const BAR: f32 = 20.;
pub const CORNER: f32 = 14.;
const LEAST: u16 = 8;

/// The lines a text is shown in.
pub fn lines(text: &str, large: bool) -> Vec<String> {
    let room = if large { LINE / 2 } else { LINE };
    let mut out = vec![];
    for part in text.split('\n') {
        let mut line = String::new();
        for word in part.split(' ') {
            if !line.is_empty() && line.chars().count() + word.chars().count() >= room {
                out.push(std::mem::take(&mut line));
            }
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
        out.push(line);
    }
    out
}
/// Room that a text takes on the canvas.
pub fn text_area(r: &Remark) -> Area {
    let all = lines(&r.text, r.large);
    let size = if r.large { LARGE } else { 1. };
    let wide = all.iter().map(|l| l.chars().count()).max().unwrap_or(0);
    // Large ones are bold.
    let each = if r.large { 7.4 } else { 6.4 };
    Area {
        x: r.at[0] as f32 * GRID,
        y: r.at[1] as f32 * GRID,
        w: (wide as f32 * each * size + 14.).max(40.),
        h: all.len() as f32 * LINE_H * size + 10.,
    }
}
/// The place closest to that of a new text where no node and no other text lies
/// over it.
fn clear_of(p: &Patch, r: &Remark) -> [i16; 2] {
    let mut laid = p.clone();
    settle(&mut laid);
    let nodes = laid.nodes.iter().map(|n| {
        let (at, s) = (n.at.unwrap_or_default(), shape(n.kind));
        Area {
            x: at[0] as f32 * GRID,
            y: at[1] as f32 * GRID,
            w: s.w,
            h: s.h,
        }
    });
    let taken: Vec<Area> = nodes.chain(p.remarks.iter().map(text_area)).collect();
    let free = |at: [i16; 2]| {
        let a = text_area(&Remark { at, ..r.clone() });
        let over =
            |b: &Area| a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;
        !taken.iter().any(over)
    };
    let ring = |n: i32| {
        let along = (-n..=n).flat_map(move |k| [[k, n], [k, -n], [n, k], [-n, k]]);
        let near = |by: &[i32; 2]| by[0] * by[0] + by[1] * by[1];
        let mut all: Vec<_> = along.collect();
        all.sort_by_key(near);
        all
    };
    let mut places = (0..80).flat_map(ring).map(|by| shifted(r.at, by));
    places.find(|at| free(*at)).unwrap_or(r.at)
}
pub fn frame_area(f: &Region) -> Area {
    Area {
        x: f.at[0] as f32 * GRID,
        y: f.at[1] as f32 * GRID,
        w: f.size[0] as f32 * GRID,
        h: f.size[1] as f32 * GRID,
    }
}
fn shifted(at: [i16; 2], by: [i32; 2]) -> [i16; 2] {
    let limit = MAX_PLACE as i32;
    let fit = |k: usize| (at[k] as i32 + by[k]).clamp(-limit, limit) as i16;
    [fit(0), fit(1)]
}
/// Positions of the nodes and texts that move along with a frame.
fn held(p: &Patch, f: &Region) -> (Vec<usize>, Vec<usize>) {
    let nodes = places(p).into_iter().enumerate();
    let nodes = nodes.filter(|(_, at)| f.holds(*at)).map(|n| n.0).collect();
    let texts = p.remarks.iter().enumerate();
    (
        nodes,
        texts.filter(|(_, r)| f.holds(r.at)).map(|t| t.0).collect(),
    )
}
/// Move a text, or a frame with all that lies in it. `base` is the patch before
/// the gesture, with a place for every node.
fn shift(p: &mut Patch, mark: Mark, by: [i32; 2]) {
    match mark {
        Mark::Text(i) => {
            if let Some(r) = p.remarks.get_mut(i) {
                r.at = shifted(r.at, by);
            }
        }
        Mark::Frame(i) => {
            let Some(f) = p.regions.get(i).cloned() else {
                return;
            };
            let (nodes, texts) = held(p, &f);
            for k in nodes {
                p.nodes[k].at = p.nodes[k].at.map(|at| shifted(at, by));
            }
            for k in texts {
                p.remarks[k].at = shifted(p.remarks[k].at, by);
            }
            p.regions[i].at = shifted(f.at, by);
        }
    }
}
fn sized(f: &mut Region, by: [i32; 2]) {
    for (v, d) in f.size.iter_mut().zip(by) {
        *v = (*v as i32 + d).clamp(LEAST as i32, 16000) as u16;
    }
}
/// A gesture on a text or frame goes on, `by` grid steps from its start.
pub(super) fn drag_mark(base: &Patch, grab: &Grab, by: [i32; 2]) -> Patch {
    let mut work = base.clone();
    settle(&mut work);
    match grab {
        Grab::Mark(m) => shift(&mut work, *m, by),
        Grab::Size(i) => {
            if let Some(f) = work.regions.get_mut(*i) {
                sized(f, by);
            }
        }
        _ => {}
    }
    work
}
/// A text in full, or a frame with its title and what lies in it.
pub fn mark_whole(p: &Patch, m: Mark) -> String {
    match m {
        Mark::Text(i) => p.remarks.get(i).map_or(String::new(), |r| {
            told!("Text: {replace}", replace = r.text.replace('\n', " "))
        }),
        Mark::Frame(i) => p.regions.get(i).map_or(mark_text(p, m), |f| {
            let (nodes, _) = held(p, f);
            let names = nodes.iter().map(|k| p.nodes[*k].title().to_string());
            let all: Vec<String> = [String::new()].into_iter().chain(names).collect();
            told!("{mark_text}{all}", mark_text = mark_text(p, m), all = all.join(", "))
        }),
    }
}
/// What the last text or frame is called in the status line.
pub fn mark_text(p: &Patch, m: Mark) -> String {
    match m {
        Mark::Text(i) => p.remarks.get(i).map_or(String::new(), |r| {
            let start: String = r.text.replace('\n', " ").chars().take(40).collect();
            told!("Text: {start}", start)
        }),
        Mark::Frame(i) => p.regions.get(i).map_or(String::new(), |f| {
            let title = if f.title.is_empty() {
                "no title"
            } else {
                &f.title
            };
            let modules = lang::count(held(p, f).0.len(), "module");
            told!("Frame: {title}, {modules}", title = own(title), modules)
        }),
    }
}

/// The texts and frames that go along with the chosen nodes, by position:
/// frames whose modules are all chosen, and the texts in those and among the
/// nodes. With all nodes goes all that is written.
fn along(p: &Patch, ids: &[u16]) -> (Vec<usize>, Vec<usize>) {
    if p.nodes.iter().all(|n| ids.contains(&n.id)) {
        return (
            (0..p.remarks.len()).collect(),
            (0..p.regions.len()).collect(),
        );
    }
    let mut room = [[i32::MAX; 2], [i32::MIN; 2]];
    for (n, at) in p.nodes.iter().zip(places(p)) {
        if ids.contains(&n.id) {
            let s = shape(n.kind);
            for (k, size) in [s.w, s.h].into_iter().enumerate() {
                room[0][k] = room[0][k].min(at[k] as i32);
                room[1][k] = room[1][k].max(at[k] as i32 + (size / GRID) as i32);
            }
        }
    }
    let among = |r: &Remark| (0..2).all(|k| (room[0][k]..room[1][k]).contains(&(r.at[k] as i32)));
    let texts = p.remarks.iter().enumerate();
    let mut texts: Vec<usize> = texts.filter(|t| among(t.1)).map(|t| t.0).collect();
    let mut frames = vec![];
    for (i, f) in p.regions.iter().enumerate() {
        let (nodes, own) = held(p, f);
        let all = nodes.iter().all(|k| ids.contains(&p.nodes[*k].id));
        if all && !nodes.is_empty() {
            frames.push(i);
            texts.extend(own);
        }
    }
    texts.sort_unstable();
    texts.dedup();
    (texts, frames)
}
/// Parts of a patch around the chosen nodes, with what is written there.
pub(super) fn piece(p: &Patch, ids: &[u16]) -> Patch {
    with_marks(p, ids, &along(p, ids))
}
fn with_marks(p: &Patch, ids: &[u16], (texts, frames): &(Vec<usize>, Vec<usize>)) -> Patch {
    let mut out = p.piece(ids);
    out.remarks = texts.iter().map(|k| p.remarks[*k].clone()).collect();
    out.regions = frames.iter().map(|k| p.regions[*k].clone()).collect();
    out
}
/// Take these away again, in one go.
fn without(p: &mut Patch, ids: &[u16], (texts, frames): &(Vec<usize>, Vec<usize>)) {
    for id in ids {
        if let Some(i) = p.index_of(*id) {
            p.remove(i);
        }
    }
    let mut k = 0..;
    p.remarks.retain(|_| !k.next().is_some_and(|k| texts.contains(&k)));
    let mut k = 0..;
    p.regions.retain(|_| !k.next().is_some_and(|k| frames.contains(&k)));
}
/// Cut the chosen nodes, and what `piece` takes along.
pub(super) fn cut(p: &mut Patch, ids: &[u16]) {
    let marks = along(p, ids);
    without(p, ids, &marks);
}
/// What a text or frame is when it is copied by itself: a frame has all that
/// lies in it.
fn lifted(p: &Patch, mark: Mark) -> (Vec<u16>, (Vec<usize>, Vec<usize>)) {
    match mark {
        Mark::Text(i) => (vec![], (vec![i], vec![])),
        Mark::Frame(i) => {
            let (nodes, texts) = held(p, &p.regions[i]);
            let ids = nodes.iter().map(|k| p.nodes[*k].id).collect();
            (ids, (texts, vec![i]))
        }
    }
}
/// The upper left corner of a piece: that of its nodes, or of what is written
/// if it has none.
pub(super) fn corner(piece: &Patch) -> [i16; 2] {
    let mut all: Vec<_> = piece.nodes.iter().filter_map(|n| n.at).collect();
    if all.is_empty() {
        all.extend(piece.remarks.iter().map(|r| r.at));
        all.extend(piece.regions.iter().map(|f| f.at));
    }
    [0, 1].map(|k| all.iter().map(|a| a[k]).min().unwrap_or(0))
}

// ------------------------------------------------------------ drawn curves

/// Change how many points a drawn curve has. A new one goes in the middle of
/// the longest line and changes nothing much; the last but one goes first.
pub(super) fn repoint(n: &mut Node, count: usize) {
    let count = count.clamp(2, POINTS);
    while let Some(curve) = n.curve().filter(|c| c.count() != count) {
        let now = curve.count();
        let done = if now < count {
            let wide = |k: &usize| curve.place(k + 1).0 - curve.place(*k).0;
            let k = (0..now - 1).max_by(|a, b| wide(a).total_cmp(&wide(b)));
            let k = k.unwrap_or(0);
            let at = (curve.place(k).0 + curve.place(k + 1).0) / 2.;
            insert_point(n, at, curve.read(at)).is_some()
        } else {
            remove_point(n, now - 2)
        };
        if !done {
            return;
        }
    }
}
/// Returns the position of the new point, if there is room for it.
pub(super) fn insert_point(n: &mut Node, at: f32, level: f32) -> Option<usize> {
    let (from, curve) = (n.kind.drawn()?, n.curve()?);
    let count = curve.count();
    if count == POINTS {
        return None;
    }
    let k = (1..count).find(|k| curve.place(*k).0 >= at)?;
    let start = from + 1;
    let part = start + k * POINT..start + (count + 1) * POINT;
    n.params[part].rotate_right(POINT);
    let new = [at.clamp(0., 1.), level.clamp(-1., 1.), 0.];
    n.params[start + k * POINT..][..POINT].copy_from_slice(&new);
    n.ways.insert(k);
    n.use_points(count + 1);
    Some(k)
}
pub(super) fn remove_point(n: &mut Node, k: usize) -> bool {
    let count = n.points();
    // Both ends stay, and there is always a line.
    let Some(from) = n
        .kind
        .drawn()
        .filter(|_| count > 2 && k > 0 && k + 1 < count)
    else {
        return false;
    };
    let start = from + 1;
    n.params[start + k * POINT..start + count * POINT].rotate_left(POINT);
    n.ways.remove(k);
    n.use_points(count - 1);
    true
}

// --------------------------------------------------------- other modules

/// The port of `kind` that takes the place of port `k` of the old one: of the
/// same name, then in the same place, then the first of its signal.
fn alike(old: &[modular::Port], new: &[modular::Port], k: usize) -> Option<usize> {
    let was = old.get(k)?;
    let named = |p: &modular::Port| p.name == was.name && p.signal == was.signal;
    let here = |i: usize| new.get(i).is_some_and(|p| p.signal == was.signal);
    new.iter()
        .position(named)
        .or_else(|| here(k).then_some(k))
        .or_else(|| new.iter().position(|p| p.signal == was.signal))
        .or_else(|| (k < new.len()).then_some(k))
}
/// Put another kind of module in the place of a node, with its address, place,
/// name, cables and whatever settings both have.
pub(super) fn swap(p: &mut Patch, id: u16, kind: Kind) -> Result<()> {
    let i = p.index_of(id).context("Missing node")?;
    let old = p.nodes[i].clone();
    let (was, now) = (old.kind.info(), kind.info());
    let mut new = Node {
        id,
        on: old.on,
        at: old.at,
        name: old.name.clone(),
        sample: old.sample.clone().filter(|_| kind.records()),
        ..Node::new(kind)
    };
    for (v, s) in old.params.iter().zip(was.params) {
        let same = |t: &&modular::Spec| t.name == s.name && t.unit == s.unit;
        if let Some(k) = now.params.iter().position(|t| same(&t)) {
            new.params[k] = v.clamp(now.params[k].min, now.params[k].max);
        }
    }
    p.nodes[i] = new;
    let mut kept: Vec<Cable> = vec![];
    for mut c in std::mem::take(&mut p.cables) {
        let mut fits = true;
        if c.from == id {
            let k = alike(was.outs, now.outs, c.output as usize);
            fits &= k.is_some();
            c.output = k.unwrap_or(0) as u8;
        }
        if c.to == id {
            let k = alike(was.ins, now.ins, c.input as usize);
            fits &= k.is_some();
            c.input = k.unwrap_or(0) as u8;
        }
        if fits && !kept.iter().any(|d| d.parallel(&c)) {
            kept.push(c);
        }
    }
    p.cables = kept;
    p.check()
}
/// How well a kind could stand in for another: cables that would stay, signals
/// alike, and the same family.
fn likeness(p: &Patch, id: u16, kind: Kind) -> i32 {
    let Some(old) = p.node(id) else { return 0 };
    let (was, now) = (old.kind.info(), kind.info());
    let mut points = i32::from(was.family == now.family) * 4;
    for c in &p.cables {
        let mut look = |a: &[modular::Port], b: &[modular::Port], k: u8| {
            let same = alike(a, b, k as usize).map(|i| b[i].signal);
            points += match same {
                Some(s) if s == a[k as usize].signal => 3,
                Some(_) => 0,
                None => -12,
            };
        };
        if c.to == id {
            look(was.ins, now.ins, c.input);
        }
        if c.from == id {
            look(was.outs, now.outs, c.output);
        }
    }
    points
}

impl Canvas {
    pub(super) fn families(popup: &Popup) -> Option<usize> {
        matches!(popup.ask, Ask::Add(..) | Ask::Into(..) | Ask::Swap(_)).then_some(16)
    }
    /// Kinds of modules as rows, best first where `rank` tells them apart.
    pub(super) fn kinds(fits: impl Fn(Kind) -> bool, rank: impl Fn(Kind) -> i32) -> Vec<Row> {
        let mut all: Vec<Kind> = vec![];
        for family in Family::ALL {
            let mine = Kind::ALL.iter().filter(|k| k.family() == family);
            all.extend(mine.filter(|k| fits(**k)));
        }
        all.sort_by_key(|k| -rank(*k));
        let row = |k: Kind| Row {
            label: say(k.name()).into(),
            side: say(k.family().name()).into(),
            pick: Pick::Kind(k),
        };
        all.into_iter().map(row).collect()
    }
    pub(super) fn ask_into(&mut self, p: &Patch) -> Result<()> {
        let c = self.current(p).context("Pick a cable with C first")?;
        let carries = signal(p, End::Out(c.from, c.output));
        // Those that take and give what the cable carries come first.
        let same = |ports: &[modular::Port]| i32::from(ports.first().map(|q| q.signal) == carries);
        let rows = Self::kinds(
            |k| !k.info().ins.is_empty() && !k.info().outs.is_empty(),
            |k| {
                let made = matches!(
                    k.family(),
                    Family::Oscillator | Family::Io | Family::Display
                );
                (same(k.info().ins) + same(k.info().outs)) * 2 - i32::from(made)
            },
        );
        self.ask(Ask::Into(c), "Module for this cable", rows);
        Ok(())
    }
    pub(super) fn ask_swap(&mut self, p: &Patch) -> Result<()> {
        let id = self.focus.context("Move the focus to a node first")?;
        let now = p.node(id).context("Missing node")?.kind;
        let rows = Self::kinds(|k| k != now, |k| likeness(p, id, k));
        self.ask(Ask::Swap(id), "Module in its place", rows);
        Ok(())
    }
    /// Cut a cable and put a new module between its ends.
    pub(super) fn put_into(&mut self, p: &Patch, c: Cable, kind: Kind) -> Result<Outcome> {
        let mut next = p.clone();
        settle(&mut next);
        let ends = |id| next.node(id).and_then(|n| Some((n.at?, shape(n.kind))));
        let (Some((a, s)), Some((b, _))) = (ends(c.from), ends(c.to)) else {
            bail!("The cable is gone");
        };
        let mine = shape(kind);
        let wide = (s.w / GRID) as i32;
        // In the middle of the gap, if there is one.
        let x = (a[0] as i32 + wide + b[0] as i32 - (mine.w / GRID) as i32) / 2;
        let y = (a[1] as i32 + b[1] as i32) / 2;
        let at = shifted([0, 0], [x.max(a[0] as i32 + 1), y]);
        let mut n = Node::new(kind);
        n.at = Some(free(&next, at, kind));
        let i = next.add(n)?;
        let id = next.nodes[i].id;
        let mut all = next.cables.iter();
        let k = all
            .position(|d| d.parallel(&c))
            .context("The cable is gone")?;
        next.cables.remove(k);
        let into = Loose {
            end: End::Out(c.from, c.output),
            amount: c.amount,
        };
        let port = suited(&next, id, into).context("This module takes nothing")?;
        join(&mut next, into, port)?;
        let on = Loose {
            end: End::In(c.to, c.input),
            amount: 1.,
        };
        let port = suited(&next, id, on).context("This module gives nothing")?;
        join(&mut next, on, port)?;
        self.chosen = vec![id];
        self.popup = None;
        self.focus_on(&next, id, At::Body);
        Ok(edit("Module put into the cable", next))
    }

    // -------------------------------------------------- texts and frames

    pub(super) fn ask_text(&mut self, p: &Patch, i: Option<usize>) {
        let row = Row {
            label: say("Keep this text").into(),
            side: say("Shift+Enter: new line").into(),
            pick: Pick::Rename,
        };
        let at = match self.pointer.filter(|(x, y)| self.area.has(*x, *y)) {
            Some((x, y)) => self.world(x, y),
            None => (
                self.view.x + self.area.w / self.view.zoom / 3.,
                self.view.y + self.area.h / self.view.zoom / 4.,
            ),
        };
        self.ask(
            Ask::Write(i, [snap(at.0), snap(at.1)]),
            "Text on the canvas",
            vec![row],
        );
        if let (Some(popup), Some(r)) = (&mut self.popup, i.and_then(|i| p.remarks.get(i))) {
            popup.text = r.text.clone();
        }
    }
    pub(super) fn ask_title(&mut self, p: &Patch, i: usize) {
        let row = Row {
            label: say("Use this title").into(),
            side: String::new(),
            pick: Pick::Rename,
        };
        self.ask(Ask::Title(i), "Title of the frame", vec![row]);
        if let (Some(popup), Some(f)) = (&mut self.popup, p.regions.get(i)) {
            (popup.text, popup.fresh) = (f.title.clone(), true);
        }
    }
    /// Take what was typed for a text.
    pub(super) fn write(
        &mut self,
        p: &Patch,
        i: Option<usize>,
        at: [i16; 2],
        text: &str,
    ) -> Result<Outcome> {
        let text: String = text.trim().chars().take(MAX_TEXT).collect();
        let mut next = p.clone();
        let label = match i {
            Some(i) => {
                let r = next.remarks.get_mut(i).context("The text is gone")?;
                ensure!(!text.is_empty(), "Delete removes the text");
                r.text = text;
                "Text changed"
            }
            None => {
                ensure!(!text.is_empty(), "Type a text first");
                let mut r = Remark {
                    at,
                    text,
                    large: false,
                };
                r.at = clear_of(p, &r);
                next.remarks.push(r);
                "Text added"
            }
        };
        next.check()?;
        self.mark_on(Mark::Text(i.unwrap_or(next.remarks.len() - 1)));
        Ok(self.unless_same(label, p, next))
    }
    /// Put the focus on a text or frame, and have it in sight.
    pub(in crate::studio) fn mark_show(&mut self, m: Mark) {
        self.mark_on(m);
    }
    pub(super) fn mark_on(&mut self, m: Mark) {
        (self.mark, self.focus, self.at) = (Some(m), None, At::Body);
        (self.panel, self.cable) = (None, None);
        self.chosen.clear();
    }
    /// A frame around the chosen nodes, or an empty one.
    pub(super) fn frame(&mut self, p: &Patch) -> Result<Outcome> {
        let mut next = p.clone();
        settle(&mut next);
        let ids = self.picked();
        let mut low = [i32::MAX; 2];
        let mut high = [i32::MIN; 2];
        for n in next.nodes.iter().filter(|n| ids.contains(&n.id)) {
            let (at, s) = (n.at.unwrap_or_default(), shape(n.kind));
            for (k, size) in [s.w, s.h].into_iter().enumerate() {
                low[k] = low[k].min(at[k] as i32);
                high[k] = high[k].max(at[k] as i32 + (size / GRID) as i32);
            }
        }
        if ids.is_empty() || low[0] == i32::MAX {
            let (x, y) = match self.pointer.filter(|(x, y)| self.area.has(*x, *y)) {
                Some((x, y)) => self.world(x, y),
                None => (
                    self.view.x + self.area.w / self.view.zoom / 3.,
                    self.view.y + self.area.h / self.view.zoom / 4.,
                ),
            };
            low = [snap(x) as i32 + 2, snap(y) as i32 + 5];
            high = [low[0] + 28, low[1] + 14];
        }
        let at = shifted([0, 0], [low[0] - 2, low[1] - 5]);
        // Another colour than the last one has.
        let colour = next.regions.last().map_or(0, |f| (f.colour + 1) % 6);
        next.regions.push(Region {
            at,
            size: [
                (high[0] - at[0] as i32 + 2).clamp(LEAST as i32, 16000) as u16,
                (high[1] - at[1] as i32 + 2).clamp(LEAST as i32, 16000) as u16,
            ],
            colour,
            title: String::new(),
        });
        next.check()?;
        self.mark_on(Mark::Frame(next.regions.len() - 1));
        Ok(edit("Frame added", next))
    }
    /// Go through all texts and frames, and from the last back to the nodes.
    pub(super) fn next_mark(&mut self, p: &Patch, d: i32) -> Result<Outcome> {
        let texts = (0..p.remarks.len()).map(Mark::Text);
        let all: Vec<Mark> = texts.chain((0..p.regions.len()).map(Mark::Frame)).collect();
        ensure!(
            !all.is_empty(),
            "Write a text with E or frame nodes with Shift+E first"
        );
        let now = self.mark.and_then(|m| all.iter().position(|a| *a == m));
        let next = match now {
            None if d < 0 => all.len() - 1,
            None => 0,
            Some(i) => (i as i32 + d).rem_euclid(all.len() as i32) as usize,
        };
        self.mark_on(all[next]);
        let a = match all[next] {
            Mark::Text(i) => text_area(&p.remarks[i]),
            Mark::Frame(i) => frame_area(&p.regions[i]),
        };
        self.show_area(a);
        Ok(Outcome::Say(told!(
            "{mark_text} • Enter edits, Ctrl+arrows move, Del removes",
            mark_text = mark_text(p, all[next])
        )))
    }
    /// What a key does to the text or frame that has the focus. None if it is
    /// meant for something else.
    pub(super) fn mark_key(&mut self, p: &Patch, k: Key) -> Result<Option<Outcome>> {
        let Some(mark) = self.mark else {
            return Ok(None);
        };
        let mut next = p.clone();
        let label = match (k, mark) {
            (Key::Enter | Key::Rename, Mark::Text(i)) => {
                self.ask_text(p, Some(i));
                return Ok(Some(Outcome::Nothing));
            }
            (Key::Enter | Key::Rename, Mark::Frame(i)) => {
                self.ask_title(p, i);
                return Ok(Some(Outcome::Nothing));
            }
            (Key::Nudge(dx, dy), _) => {
                settle(&mut next);
                shift(&mut next, mark, [dx, dy]);
                "Moved"
            }
            (Key::Extend(dx, dy), Mark::Frame(i)) => {
                sized(&mut next.regions[i], [dx * 2, dy * 2]);
                "Frame sized"
            }
            (Key::Adjust(d, _), Mark::Frame(i)) => {
                let c = &mut next.regions[i].colour;
                *c = (*c as i32 + d).rem_euclid(6) as u8;
                "Frame coloured"
            }
            (Key::Adjust(d, _), Mark::Text(i)) => {
                next.remarks[i].large = d > 0;
                "Text sized"
            }
            (Key::Toggle, Mark::Frame(i)) => {
                // From the frame to the nodes in it.
                let (nodes, _) = held(p, &p.regions[i]);
                self.chosen = nodes.iter().map(|k| p.nodes[*k].id).collect();
                (self.mark, self.focus) = (None, self.chosen.first().copied());
                return Ok(Some(Outcome::Say(told!("{chosen} chosen", chosen = self.chosen.len()))));
            }
            (Key::Delete, _) => {
                match mark {
                    Mark::Text(i) => drop(next.remarks.remove(i)),
                    Mark::Frame(i) => drop(next.regions.remove(i)),
                }
                self.mark = None;
                "Removed"
            }
            (Key::Copy | Key::Cut | Key::Duplicate, _) => {
                settle(&mut next);
                let (ids, marks) = lifted(&next, mark);
                let piece = with_marks(&next, &ids, &marks);
                if k == Key::Duplicate {
                    return self.insert(next, &piece, [3, 3], "Duplicated").map(Some);
                }
                let what = mark_text(p, mark);
                (self.clip, self.pasted) = (Some(piece), 0);
                if k == Key::Copy {
                    let said = told!("{what} copied. Paste it here or in another patch", what);
                    return Ok(Some(Outcome::Say(said)));
                }
                without(&mut next, &ids, &marks);
                self.mark = None;
                "Cut"
            }
            (Key::Move(..) | Key::Tab(_), _) => {
                // Back to the nodes.
                self.mark = None;
                return Ok(None);
            }
            _ => return Ok(None),
        };
        Ok(Some(self.unless_same(label, p, next)))
    }
    /// The text or frame at a place on the canvas. Frames are taken by their
    /// title, and sized by their lower right corner.
    pub(super) fn find_mark(&self, p: &Patch, x: f32, y: f32) -> Option<Spot> {
        for (i, r) in p.remarks.iter().enumerate().rev() {
            if text_area(r).has(x, y) {
                return Some(Spot::Text(i));
            }
        }
        for (i, f) in p.regions.iter().enumerate().rev() {
            let a = frame_area(f);
            if !a.has(x, y) {
                continue;
            }
            if x >= a.x + a.w - CORNER && y >= a.y + a.h - CORNER {
                return Some(Spot::Corner(i));
            }
            if y < a.y + BAR {
                return Some(Spot::Frame(i));
            }
        }
        None
    }
    pub(super) fn press_mark(&mut self, p: &Patch, spot: Spot, x: f32, y: f32, again: bool) {
        let (mark, grab) = match spot {
            Spot::Text(i) => (Mark::Text(i), Grab::Mark(Mark::Text(i))),
            Spot::Frame(i) => (Mark::Frame(i), Grab::Mark(Mark::Frame(i))),
            Spot::Corner(i) => (Mark::Frame(i), Grab::Size(i)),
            _ => return,
        };
        self.mark_on(mark);
        if again {
            self.begin(p, Grab::Done, x, y);
            match mark {
                Mark::Text(i) => self.ask_text(p, Some(i)),
                Mark::Frame(i) => self.ask_title(p, i),
            }
        } else {
            self.begin(p, grab, x, y);
        }
    }
    /// The curve or pad under the pointer follows it.
    pub(super) fn drag_shape(&mut self, p: &Patch, x: f32, y: f32) -> Outcome {
        let mut work = self.shown(p).clone();
        let Some(Drag { grab, .. }) = &self.drag else {
            return Outcome::Nothing;
        };
        let (Grab::Point(id, _) | Grab::Pad(id)) = *grab else {
            return Outcome::Nothing;
        };
        let point = match *grab {
            Grab::Point(_, k) => Some(k as usize),
            _ => None,
        };
        let Some(i) = work.index_of(id) else {
            return Outcome::Nothing;
        };
        let (at, kind) = (places(&work)[i], work.nodes[i].kind);
        let Some(a) = shape(kind).curve else {
            return Outcome::Nothing;
        };
        let (wx, wy) = self.world(x, y);
        let across = ((wx - at[0] as f32 * GRID - a.x) / a.w).clamp(0., 1.);
        let up = (1. - (wy - at[1] as f32 * GRID - a.y) / a.h).clamp(0., 1.);
        let first = match (point, kind.drawn()) {
            (Some(k), Some(from)) => from + 1 + k * POINT,
            _ => 0,
        };
        let level = if point.is_some() { up * 2. - 1. } else { up };
        put(&mut work, id, first as u8, across);
        put(&mut work, id, first as u8 + 1, level);
        if work == *self.shown(p) {
            return Outcome::Nothing;
        }
        self.work = Some(work);
        if let Some(d) = &mut self.drag {
            d.moved = true;
        }
        // Both settings move, and one of them is heard at once. The other
        // follows when the point is let go.
        Outcome::Turn(id, first as u8 + 1, level)
    }
    /// A double click on a curve adds a point there.
    pub(super) fn add_point(&mut self, p: &Patch, id: u16, x: f32, y: f32) -> Outcome {
        let mut next = p.clone();
        let Some(i) = next.index_of(id) else {
            return Outcome::Nothing;
        };
        let (at, kind) = (places(&next)[i], next.nodes[i].kind);
        let (Some(a), Some(from)) = (shape(kind).curve, kind.drawn()) else {
            return Outcome::Nothing;
        };
        let (wx, wy) = self.world(x, y);
        let across = (wx - at[0] as f32 * GRID - a.x) / a.w;
        let level = 1. - 2. * (wy - at[1] as f32 * GRID - a.y) / a.h;
        match insert_point(&mut next.nodes[i], across, level) {
            Some(k) => {
                self.at = At::Param((from + 1 + k * POINT + 1) as u8);
                edit("Point added", next)
            }
            None => Outcome::Say(told!("A curve has up to {POINTS} points", POINTS)),
        }
    }
    pub(super) fn drop_point(&mut self, p: &Patch, id: u16, k: u8) -> Outcome {
        let mut next = p.clone();
        let Some(n) = next.node_mut(id) else {
            return Outcome::Nothing;
        };
        if remove_point(n, k as usize) {
            self.at = At::Body;
            edit("Point removed", next)
        } else {
            Outcome::Say(say("Both ends of a curve stay").into())
        }
    }
}

// ---------------------------------------------------------------- project

/// The patch of a track that a canvas shows.
pub fn shown_of(l: &session::Lane, home: Home) -> &Patch {
    of(l, home).map_or(&l.modular, Program::patch)
}
fn of(l: &session::Lane, home: Home) -> Option<&Program> {
    let Home::Notes(k) = home else { return None };
    l.sequence.as_ref()?.fx.get(k)?.patch.as_ref()
}
impl Studio {
    /// Whose patch the canvas shows, as far as it is still there.
    pub(in crate::studio) fn patch_home(&self) -> Home {
        match self.lane().and_then(|l| of(l, self.patch.home)) {
            Some(_) => self.patch.home,
            None => Home::Track,
        }
    }
    /// From the track's patch to its note patches and back. The first time one
    /// is added.
    pub(super) fn patch_go(&mut self) -> Result<()> {
        let seq = self
            .lane()
            .context("Select a track first")?
            .sequence
            .as_ref();
        let chain = seq.map(|s| s.fx.clone()).unwrap_or_default();
        let from = match self.patch_home() {
            Home::Track => 0,
            Home::Notes(k) => k + 1,
        };
        let all = chain.all();
        let next = (from..all.len()).find(|k| all[*k].patch.is_some());
        match next {
            Some(k) => self.patch_show(Home::Notes(k)),
            None if from > 0 => self.patch_show(Home::Track),
            None => {
                ensure!(
                    all.len() < MAX_DEVICES,
                    "A track holds up to {MAX_DEVICES} effects",
                    MAX_DEVICES);
                self.midi_fx("Note patch added", |c| {
                    c.0.push(Device::new(notefx::Kind::Patch))
                })?;
                self.patch_show(Home::Notes(all.len()));
            }
        }
        self.status = match self.patch_home() {
            Home::Track => say("The track's own patch").into(),
            Home::Notes(k) => said!(
                "Note patch, effect {number} of the track • its notes go on to the instrument",
                number = k + 1
            ),
        };
        Ok(())
    }
    pub(in crate::studio) fn patch_show(&mut self, home: Home) {
        self.patch.rest();
        self.patch.home = home;
        self.patch.hover = None;
        (self.patch.focus, self.patch.at, self.patch.mark) = (None, At::Body, None);
        self.patch.chosen.clear();
        self.patch.seen = self.patch.seen.map(|s| (s.0, SETTLE));
    }
    /// Give a note effect another version of its patch.
    pub(super) fn patch_notes(&mut self, k: usize, label: &str, next: Patch) -> Result<()> {
        let program = Program::new(next)?;
        self.midi_fx(label, |c| {
            if let Some(d) = c.get_mut(k) {
                d.patch = Some(program);
            }
        })
    }
    /// A controller goes to the patches of the selected track while it plays.
    pub(in crate::studio) fn patch_control(&mut self, m: session::LiveMidi) {
        let session::LiveMidi::Control {
            channel,
            control,
            value,
        } = m
        else {
            return;
        };
        if let Some(p) = self.sounding().filter(|p| !p.done()) {
            // Playback may end at any moment, and nobody misses it then.
            let _ = p.control(self.now.track, channel % 16, control, value);
        }
    }
}
/// Where a node has its curve or pad, and the corner of the node.
pub(super) fn drawn_area(p: &Patch, id: u16) -> Option<(Area, (f32, f32))> {
    let i = p.index_of(id)?;
    let at = places(p)[i];
    let a = shape(p.nodes[i].kind).curve?;
    Some((a, (at[0] as f32 * GRID, at[1] as f32 * GRID)))
}

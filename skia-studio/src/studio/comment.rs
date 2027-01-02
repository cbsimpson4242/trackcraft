// SPDX-License-Identifier: GPL-3.0-or-later
//! Comments on tracks, buses, clips, slots, scenes, markers and the project,
//! and the field with several lines that they are written in. The lines are
//! broken where they are drawn, by `workspace/comment.rs`, which knows how wide
//! the letters are, and the cursor moves by what was drawn last.
use super::*;
use session::range::Info;
use std::cell::{Cell, RefCell};

/// What a comment is about. With several tracks or clips, all get the same.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum About {
    Tracks(Vec<usize>),
    Bus(u16),
    Clips(Vec<(usize, usize)>),
    /// Track and scene of a launcher slot.
    Slot(usize, usize),
    Scene(usize),
    /// A marker, by its frame.
    Marker(u64),
    Project,
}
/// How far the cursor goes, back with less than zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Go {
    Letter(i32),
    Word(i32),
    Line(i32),
    Leaf(i32),
    /// To the start or end of the line, and of the whole text.
    Edge(i32),
    Whole(i32),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// Move, and select on the way.
    Move(Go, bool),
    Erase(Go),
    Break,
    All,
    Copy,
    Cut,
    Paste,
    Undo,
    Redo,
    Keep,
    Cancel,
}
/// One line as it is drawn: its bytes, and where each letter begins, with the
/// end of the last one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Line {
    pub from: usize,
    pub to: usize,
    pub marks: Vec<(usize, f32)>,
}
/// Lines for the width and the text they were made for.
#[derive(Default)]
struct Laid {
    width: f32,
    version: u64,
    lines: Vec<Line>,
}
/// Height of a line, and what is left around the text.
pub const LINE: f32 = 18.;
pub const PAD: f32 = 9.;
/// Lines that a page key moves by.
pub const LEAF: i32 = 8;
const STEPS: usize = 200;

type State = (String, usize, usize);
/// Text with a cursor and a selection. Both are places between two letters,
/// counted in bytes.
#[derive(Default)]
pub struct Writing {
    pub title: String,
    pub text: String,
    pub at: usize,
    /// The other end of the selection.
    pub mark: usize,
    about: Option<About>,
    /// The state of the project that it was opened in, and what was there.
    of: (u64, String),
    /// Where the cursor would like to be while it goes up and down.
    goal: Option<f32>,
    laid: RefCell<Laid>,
    version: u64,
    /// First line in view, which follows the cursor until the wheel turns.
    pub top: Cell<usize>,
    pub follow: Cell<bool>,
    undo: Vec<State>,
    redo: Vec<State>,
    /// Letters typed one after the other are one step to undo.
    typing: bool,
    /// The pointer selects.
    held: bool,
}

/// Part of the letter before it: accents, and what joins or colours symbols.
fn joined(c: char) -> bool {
    matches!(c, '\u{300}'..='\u{36f}' | '\u{1ab0}'..='\u{1aff}' | '\u{1dc0}'..='\u{1dff}'
        | '\u{20d0}'..='\u{20ff}' | '\u{fe00}'..='\u{fe0f}' | '\u{200d}'
        | '\u{1f3fb}'..='\u{1f3ff}')
}
/// The place after the letter that begins at `at`.
fn after(text: &str, at: usize) -> usize {
    let mut all = text[at..].chars();
    let Some(first) = all.next() else {
        return at;
    };
    let (mut end, mut last) = (at + first.len_utf8(), first);
    for c in all {
        if !joined(c) && last != '\u{200d}' || c == '\n' {
            break;
        }
        (end, last) = (end + c.len_utf8(), c);
    }
    end
}
/// The place before the letter that ends at `at`.
fn before(text: &str, at: usize) -> usize {
    let mut place = at;
    while let Some(c) = text[..place].chars().next_back() {
        place -= c.len_utf8();
        let tied = text[..place].ends_with('\u{200d}');
        if !(joined(c) || tied) {
            break;
        }
    }
    place
}
fn word(text: &str, mut at: usize, d: i32) -> usize {
    let gap = |c: char| !c.is_alphanumeric();
    if d > 0 {
        let inside = |at: usize| text[at..].chars().next().map(gap);
        while inside(at) == Some(false) {
            at = after(text, at);
        }
        while inside(at) == Some(true) {
            at = after(text, at);
        }
    } else {
        let inside = |at: usize| text[..at].chars().next_back().map(gap);
        while inside(at) == Some(true) {
            at = before(text, at);
        }
        while inside(at) == Some(false) {
            at = before(text, at);
        }
    }
    at
}
/// Break text into lines of this width, behind a space where there is one.
fn lay(text: &str, width: f32, measure: &dyn Fn(&str) -> f32) -> Vec<Line> {
    let mut out = vec![];
    let mut push = |from: usize, to: usize| {
        let mut marks = vec![(from, 0.)];
        let mut at = from;
        while at < to {
            at = after(text, at).min(to);
            marks.push((at, measure(&text[from..at])));
        }
        out.push(Line { from, to, marks });
    };
    let mut start = 0;
    for part in text.split('\n') {
        let end = start + part.len();
        let mut from = start;
        while from < end && measure(&text[from..end]) > width {
            // The longest beginning that fits, found by halves.
            let ends: Vec<usize> = {
                let mut all = vec![];
                let mut at = from;
                while at < end {
                    at = after(text, at);
                    all.push(at);
                }
                all
            };
            let fits = ends.partition_point(|to| measure(&text[from..*to]) <= width);
            let most = ends[fits.max(1) - 1];
            let space = text[from..most].rfind(' ').map(|i| from + i + 1);
            let to = space.unwrap_or(most);
            push(from, to);
            from = to;
        }
        push(from, end);
        start = end + 1;
    }
    out
}

impl Writing {
    fn new(about: About, title: String, text: String) -> Self {
        Self {
            title,
            at: text.len(),
            mark: text.len(),
            text,
            about: Some(about),
            follow: Cell::new(true),
            ..Self::default()
        }
    }
    /// Text that is only shown.
    pub fn plain(text: String) -> Self {
        Self {
            text,
            ..Self::default()
        }
    }
    pub fn selection(&self) -> (usize, usize) {
        (self.at.min(self.mark), self.at.max(self.mark))
    }
    /// The lines for a width, as they are drawn. Kept until the text changes.
    pub fn lines(
        &self,
        width: f32,
        measure: &dyn Fn(&str) -> f32,
    ) -> std::cell::Ref<'_, Vec<Line>> {
        let stale = {
            let l = self.laid.borrow();
            l.lines.is_empty() || (l.width, l.version) != (width, self.version)
        };
        if stale {
            *self.laid.borrow_mut() = Laid {
                width,
                version: self.version,
                lines: lay(&self.text, width, measure),
            };
        }
        std::cell::Ref::map(self.laid.borrow(), |l| &l.lines)
    }
    /// The same between two drawings, when several keys come at once.
    fn now(&self) -> std::cell::Ref<'_, Vec<Line>> {
        let width = self.laid.borrow().width;
        let width = if width > 0. { width } else { 480. };
        self.lines(width, &|s| s.chars().count() as f32 * 7.)
    }
    /// The line with the cursor. At a break this is the one that begins.
    pub fn line_of(lines: &[Line], at: usize) -> usize {
        lines.partition_point(|l| l.from <= at).max(1) - 1
    }
    fn beside(line: &Line, x: f32) -> usize {
        let near = line.marks.iter().min_by(|a, b| {
            let far = |m: &(usize, f32)| (m.1 - x).abs();
            far(a).total_cmp(&far(b))
        });
        near.map_or(line.from, |m| m.0)
    }
    /// Lines that break behind a space end before it, or the cursor would
    /// stand on the next one.
    fn within(&self, lines: &[Line], n: usize, at: usize) -> usize {
        let broken = lines
            .get(n + 1)
            .is_some_and(|next| next.from == lines[n].to);
        if broken && at == lines[n].to && at > lines[n].from {
            return before(&self.text, at);
        }
        at
    }
    fn target(&mut self, go: Go) -> usize {
        let (text, at) = (&self.text, self.at);
        match go {
            Go::Letter(d) if d > 0 => after(text, at),
            Go::Letter(_) => before(text, at),
            Go::Word(d) => word(text, at, d),
            Go::Whole(d) => {
                if d > 0 {
                    text.len()
                } else {
                    0
                }
            }
            Go::Edge(d) => {
                let lines = self.now();
                let n = Self::line_of(&lines, at);
                if d > 0 {
                    self.within(&lines, n, lines[n].to)
                } else {
                    lines[n].from
                }
            }
            Go::Line(d) | Go::Leaf(d) => {
                let d = if matches!(go, Go::Leaf(_)) {
                    d * LEAF
                } else {
                    d
                };
                let (to, x) = {
                    let lines = self.now();
                    let n = Self::line_of(&lines, at);
                    let here = lines[n].marks.iter().find(|m| m.0 == at);
                    let x = self.goal.unwrap_or(here.map_or(0., |m| m.1));
                    let to = n as i32 + d;
                    let last = lines.len() as i32 - 1;
                    let place = match to {
                        ..=-1 if n == 0 => 0,
                        to if to > last && n as i32 == last => text.len(),
                        to => {
                            let k = to.clamp(0, last) as usize;
                            self.within(&lines, k, Self::beside(&lines[k], x))
                        }
                    };
                    (place, x)
                };
                self.goal = Some(x);
                to
            }
        }
    }
    fn changed(&mut self) {
        self.version += 1;
        self.follow.set(true);
        self.goal = None;
    }
    fn remember(&mut self, typing: bool) {
        if typing && self.typing && self.at == self.mark {
            return;
        }
        self.typing = typing;
        self.redo.clear();
        self.undo.push((self.text.clone(), self.at, self.mark));
        if self.undo.len() > STEPS {
            self.undo.remove(0);
        }
    }
    /// Put text in place of the selection. False if some of it had no room.
    pub fn insert(&mut self, new: &str, typing: bool) -> bool {
        let new = new
            .replace("\r\n", "\n")
            .replace('\r', "\n")
            .replace('\t', "    ");
        let new = new.chars().filter(|c| *c == '\n' || !c.is_control());
        let (a, b) = self.selection();
        let kept = self.text.chars().count() - self.text[a..b].chars().count();
        let room = Info::LONGEST.saturating_sub(kept);
        let all: String = new.collect();
        let fits: String = all.chars().take(room).collect();
        if fits.is_empty() && a == b {
            return all.is_empty();
        }
        self.remember(typing && !fits.contains('\n'));
        self.text.replace_range(a..b, &fits);
        (self.at, self.mark) = (a + fits.len(), a + fits.len());
        self.changed();
        fits.len() == all.len()
    }
    fn cut(&mut self) {
        let (a, b) = self.selection();
        if a < b {
            self.remember(false);
            self.text.replace_range(a..b, "");
            (self.at, self.mark) = (a, a);
            self.changed();
        }
    }
    pub(super) fn go(&mut self, go: Go, select: bool) {
        self.typing = false;
        let (a, b) = self.selection();
        self.at = match go {
            // A selection is left at the end that lies this way.
            Go::Letter(d) if a < b && !select => {
                if d > 0 {
                    b
                } else {
                    a
                }
            }
            go => self.target(go),
        };
        if !select {
            self.mark = self.at;
        }
        if !matches!(go, Go::Line(_) | Go::Leaf(_)) {
            self.goal = None;
        }
        self.follow.set(true);
    }
    fn step_back(&mut self, undo: bool) {
        let (from, to) = match undo {
            true => (&mut self.undo, &mut self.redo),
            false => (&mut self.redo, &mut self.undo),
        };
        if let Some((text, at, mark)) = from.pop() {
            let text = std::mem::replace(&mut self.text, text);
            to.push((text, self.at, self.mark));
            (self.at, self.mark) = (at, mark);
            self.typing = false;
            self.changed();
        }
    }
    /// The cursor goes to a place in the field, counted from its corner.
    fn point(&mut self, x: f32, y: f32, select: bool) {
        let place = {
            let lines = self.now();
            let n = ((y - PAD) / LINE).floor() as i64 + self.top.get() as i64;
            let n = n.clamp(0, lines.len() as i64 - 1) as usize;
            self.within(&lines, n, Self::beside(&lines[n], x - PAD))
        };
        self.at = place;
        if !select {
            self.mark = place;
        }
        (self.typing, self.goal) = (false, None);
    }
}

/// The beginning of a comment, on one line.
pub fn brief(comment: &str) -> &str {
    comment
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("")
}

impl Studio {
    pub fn commenting(&self) -> bool {
        self.desk.comment.is_some()
    }
    pub(super) fn comment_of(&self, about: &About) -> Option<&str> {
        let s = &self.now.session;
        Some(match about {
            About::Tracks(all) => {
                let mut all = all.iter().map(|i| s.tracks.get(*i));
                let first = &all.next()??.lane.comment;
                let same = all.all(|t| t.is_some_and(|t| t.lane.comment == *first));
                if same {
                    first
                } else {
                    ""
                }
            }
            About::Bus(id) => &s.routing.bus(*id)?.comment,
            About::Clips(all) => {
                let clip = |&(i, j): &(usize, usize)| s.tracks.get(i)?.lane.clips.get(j);
                let mut all = all.iter().map(clip);
                let first = &all.next()??.comment;
                let same = all.all(|c| c.is_some_and(|c| c.comment == *first));
                if same {
                    first
                } else {
                    ""
                }
            }
            About::Slot(i, j) => match self.sweep_at(*i, *j) {
                Some((_, x)) => &x.comment,
                None => &s.tracks.get(*i)?.lane.slot(*j)?.comment,
            },
            About::Scene(j) if *j < s.scene_count() => {
                s.launcher.scenes.get(*j).map_or("", |x| &x.comment)
            }
            About::Scene(_) => return None,
            About::Marker(at) => &s.cues.iter().find(|f| f.frame == *at)?.comment,
            About::Project => &s.info.comments,
        })
    }
    fn comment_title(&self, about: &About) -> String {
        let s = &self.now.session;
        let quoted = |kind: &str, name: &str| match name {
            "" => told!("Comment on this {kind}", kind = lang::lower(kind)),
            n => told!("Comment on {kind} \"{n}\"", kind = lang::lower(kind), n = own(n)),
        };
        match about {
            About::Tracks(all) if all.len() > 1 => {
                told!("Comment on {what}", what = arrange::count(all.len(), "track"))
            }
            About::Tracks(all) => {
                let t = all.first().and_then(|i| s.tracks.get(*i));
                quoted("Track", t.map_or("", |t| &t.lane.name))
            }
            About::Bus(id) => quoted("Bus", s.routing.bus(*id).map_or("", |b| &b.name)),
            About::Clips(all) if all.len() > 1 => {
                told!("Comment on {what}", what = arrange::count(all.len(), "clip"))
            }
            About::Clips(all) => {
                let c = all
                    .first()
                    .and_then(|(i, j)| s.tracks.get(*i)?.lane.clips.get(*j));
                quoted("Clip", c.map_or("", |c| &c.cue().name))
            }
            About::Slot(i, j) => quoted("Slot", &self.slot_name(*i, *j)),
            About::Scene(j) => match s.scene(*j).name.as_str() {
                "" => told!("Comment on scene {number}", number = j + 1),
                n => quoted("Scene", n),
            },
            About::Marker(at) => {
                let f = s.cues.iter().find(|f| f.frame == *at);
                quoted("Marker", f.map_or("", |f| &f.name))
            }
            About::Project => say("Comment on the project").into(),
        }
    }
    /// What has the focus, wherever the keys go.
    pub(super) fn comment_here(&self) -> About {
        let s = &self.now.session;
        let strip = || -> Option<About> {
            Some(match self.focus_row() {
                session::folders::Row::Folder(k) => About::Bus(s.folders.get(k)?.bus),
                _ if s.tracks.is_empty() => return None,
                _ => About::Tracks(self.chosen().0),
            })
        };
        let clips = || {
            let all = self.picked();
            (!all.is_empty()).then_some(About::Clips(all))
        };
        let found = if self.inspector.focus {
            let row = self.inspector.rows.get(self.inspector.at);
            return self.comment_in(row.map_or("", |r| r.section));
        } else if self.arrange.focus {
            match self.arrange.on {
                arrange::On::Tracks => strip(),
                _ => clips().or_else(strip),
            }
        } else if self.mixer_ready() {
            use mixer::Lane;
            match self.mixer.strips.get(self.mixer.at).map(|x| x.lane) {
                Some(Lane::Track(_)) => strip(),
                Some(Lane::Folder(_, id) | Lane::Bus(id)) => Some(About::Bus(id)),
                Some(Lane::Stem(_) | Lane::Layer(..) | Lane::Pad(..)) | None => None,
            }
        } else if self.grid_ready() {
            let (i, j) = (self.now.track, self.live.slot);
            match self.live.head {
                _ if self.sweep_here().is_some() => Some(About::Slot(self.grid_number(), j)),
                true if self.live.bus.is_some() => self.live.bus.map(About::Bus),
                true => Some(About::Scene(j)),
                false if s.tracks[i].lane.slot(j).is_some() => Some(About::Slot(i, j)),
                false => strip(),
            }
        } else {
            clips().or_else(strip)
        };
        found.unwrap_or(About::Project)
    }
    /// What a section of the inspector is about.
    pub(super) fn comment_in(&self, section: &str) -> About {
        let s = &self.now.session;
        let tracks = || match self.focus_row() {
            session::folders::Row::Folder(k) => About::Bus(s.folders.get(k).map_or(0, |f| f.bus)),
            _ if s.tracks.is_empty() => About::Project,
            _ => About::Tracks(self.chosen().0),
        };
        match section {
            "Clip" | "In the launcher" => About::Clips(self.picked()),
            inspector::SLOT => About::Slot(self.grid_number(), self.live.slot),
            inspector::SCENE => About::Scene(self.live.slot),
            inspector::MARKER => self.marker_here().unwrap_or(About::Project),
            inspector::MASTER | inspector::PROJECT => About::Project,
            _ => tracks(),
        }
    }
    /// The whole comment behind a row of the inspector.
    pub fn comment_shown(&self, section: &str) -> Option<&str> {
        self.comment_of(&self.comment_in(section))
    }
    /// Why a comment cannot be written now.
    pub(super) fn comment_refusal(&self, about: &About) -> Option<&'static str> {
        if self.capturing() {
            return Some(commands::TAKING);
        }
        let grid = matches!(about, About::Slot(..) | About::Scene(_));
        if self.live.running && !grid {
            return Some(commands::LIVE);
        }
        match about {
            About::Bus(0) => Some("This folder has no bus. Comment on its tracks"),
            _ if self.comment_of(about).is_some() => None,
            About::Slot(..) => Some("This slot is empty"),
            _ => Some("Select something first"),
        }
    }
    pub(super) fn comment_open(&mut self, about: About) -> Result<()> {
        if let Some(why) = self.comment_refusal(&about) {
            bail!(why);
        }
        self.release()?;
        self.hover = None;
        let title = self.comment_title(&about);
        let text = self.comment_of(&about).unwrap_or_default().to_string();
        let of = (self.now.id, text.clone());
        let mut field = Writing::new(about, title, text);
        field.of = of;
        self.desk.comment = Some(field);
        Ok(())
    }
    pub(super) fn comment_edit(&mut self) -> Result<()> {
        self.comment_open(self.comment_here())
    }
    pub(super) fn marker_here(&self) -> Option<About> {
        let f = self.now.session.cues.get(self.flag_here()?)?;
        Some(About::Marker(f.frame))
    }
    /// Other windows go on while a comment is written. What it is about may not
    /// be there any more, or something else in its place.
    fn comment_meant(&self, w: &Writing, about: &About) -> Result<()> {
        let same = w.of.0 == self.now.id
            || self.comment_title(about) == w.title
                && self.comment_of(about) == Some(w.of.1.as_str());
        ensure!(
            same,
            "The project was changed in another window. Copy the text or press Esc"
        );
        Ok(())
    }
    fn comment_set(&mut self, about: &About, text: &str) -> Result<()> {
        if self.comment_of(about) == Some(text) {
            self.status = say("Comment unchanged").into();
            return Ok(());
        }
        let text = text.to_string();
        let gone = "It is gone";
        match *about {
            About::Slot(i, j) => {
                match self.sweep_at(i, j).map(|(rail, _)| rail) {
                    Some(rail) => self.grid_change("Comment kept", |s| {
                        s.edit_sweep(rail, j, |x| x.comment = text)
                    }),
                    None => self.grid_change("Comment kept", |s| {
                        s.edit_slot(i, j, |c| c.comment = text)
                    }),
                }
            }
            About::Scene(j) => self.grid_change("Comment kept", |s| {
                s.scenes_mut().get_mut(j).context(gone)?.comment = text;
                Ok(())
            }),
            _ => self.arrange_mark("Comment", |s| {
                match about {
                    About::Tracks(all) => {
                        for i in all {
                            let t = s.tracks.get_mut(*i).context(gone)?;
                            t.lane.comment = text.clone();
                        }
                    }
                    About::Clips(all) => {
                        for (i, j) in all {
                            let t = s.tracks.get_mut(*i).context(gone)?;
                            t.lane.clips.get_mut(*j).context(gone)?.comment = text.clone();
                        }
                    }
                    About::Bus(id) => {
                        let b = s.routing.buses.iter_mut().find(|b| b.id == *id);
                        b.context(gone)?.comment = text;
                    }
                    About::Marker(at) => {
                        let f = s.cues.iter_mut().find(|f| f.frame == *at);
                        f.context(gone)?.comment = text;
                    }
                    _ => s.info.comments = text,
                }
                Ok(())
            }),
        }
    }

    // --------------------------------------------------------------- input

    pub(super) fn comment_type(&mut self, text: &str) {
        if let Some(w) = &mut self.desk.comment {
            if !w.insert(text, true) {
                self.status = say("A comment holds 4000 characters").into();
            }
        }
    }
    pub(super) fn comment_key(&mut self, key: Key) -> Result<()> {
        let Some(w) = &mut self.desk.comment else {
            return Ok(());
        };
        match key {
            Key::Move(go, select) => w.go(go, select),
            Key::Erase(go) => {
                if w.at == w.mark {
                    w.mark = w.target(go);
                }
                w.cut();
            }
            Key::Break => {
                w.insert("\n", true);
            }
            Key::All => (w.mark, w.at) = (0, w.text.len()),
            Key::Copy | Key::Cut => {
                let (a, b) = w.selection();
                if a < b {
                    self.desk.copied = Some(w.text[a..b].to_string());
                    self.desk.lends = true;
                }
                if key == Key::Cut {
                    w.cut();
                }
            }
            Key::Paste => {
                let text = self.desk.copied.clone().unwrap_or_default();
                if !w.insert(&text, false) {
                    self.status = say("A comment holds 4000 characters").into();
                }
            }
            Key::Undo => w.step_back(true),
            Key::Redo => w.step_back(false),
            Key::Cancel => {
                self.desk.comment = None;
                self.status = say("Cancelled").into();
            }
            Key::Keep => {
                let w = self.desk.comment.take().unwrap();
                let about = w.about.clone().unwrap_or(About::Project);
                let done = self.comment_meant(&w, &about);
                let done = done.and_then(|_| self.comment_set(&about, w.text.trim_end()));
                if done.is_err() {
                    // A refused text stays for another try.
                    self.desk.comment = Some(w);
                }
                return done;
            }
        }
        Ok(())
    }
    /// A press while the field is open. Everything else waits below it.
    pub(super) fn comment_press(&mut self, hit: Hit, x: f32, y: f32) -> Result<()> {
        use crate::bridge::Spot;
        let twice = self.wave.twice();
        let Action::Overlay(spot) = hit.action else {
            return Ok(());
        };
        match spot {
            Spot::Field => {
                let select = self.midi.roll.mods.shift;
                if let Some(w) = &mut self.desk.comment {
                    w.point(x - hit.x, y - hit.y, select);
                    w.held = true;
                    if twice {
                        // The word under the pointer.
                        let to = word(&w.text, w.at, 1);
                        let from = word(&w.text, to, -1);
                        let end = from + w.text[from..to].trim_end().len();
                        (w.mark, w.at, w.held) = (from, end, false);
                    }
                }
                Ok(())
            }
            Spot::Choice(0) => self.comment_key(Key::Keep),
            Spot::Choice(_) => self.comment_key(Key::Cancel),
            _ => Ok(()),
        }
    }
    pub(super) fn comment_motion(&mut self, x: f32, y: f32) -> bool {
        use crate::bridge::Spot;
        let field = Action::Overlay(Spot::Field);
        let at = self.hits.iter().rev().find(|h| h.action == field).copied();
        match (&mut self.desk.comment, at) {
            (Some(w), Some(h)) if w.held => {
                w.point(x - h.x, y - h.y, true);
                w.follow.set(true);
                true
            }
            _ => false,
        }
    }
    pub(super) fn comment_release(&mut self) {
        if let Some(w) = &mut self.desk.comment {
            w.held = false;
        }
    }
    pub fn comment_wheel(&mut self, up: f32) {
        if let Some(w) = &mut self.desk.comment {
            let last = w.now().len().saturating_sub(1) as i64;
            let to = w.top.get() as i64 - (up * 2.).round() as i64;
            w.top.set(to.clamp(0, last) as usize);
            w.follow.set(false);
        }
    }
    /// Text that was copied here since the last call, for the clipboard that
    /// all programs share.
    pub fn lent(&mut self) -> Option<String> {
        std::mem::take(&mut self.desk.lends)
            .then(|| self.desk.copied.clone())
            .flatten()
    }
    /// What that clipboard holds, from before a paste.
    pub fn borrow_text(&mut self, text: String) {
        if !text.is_empty() {
            self.desk.copied = Some(text);
        }
    }
}

#[cfg(test)]
#[path = "comment_tests.rs"]
mod tests;

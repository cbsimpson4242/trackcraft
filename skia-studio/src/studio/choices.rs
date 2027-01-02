// SPDX-License-Identifier: GPL-3.0-or-later
//! One list for every control that holds a choice. A click on the control or
//! Enter on it opens the list, and what is taken from it is set.
//!
//! Each control says what it can be in one place only: where its step is
//! worked out, by `pick`, `turn` or `choose`. The wheel, the right button, the
//! other keys, controllers, scripts and the network go to the next place there.
//! A hand that asks gets everything that there is from the same call, before
//! anything has changed, and what it takes then goes through that call once
//! more. So a list and its steps cannot differ, and what is taken is the same
//! edit as a step. `workspace/choices.rs` draws the list.
use super::{commands::Step, *};
use crate::{bridge::Spot, touch::room};
use std::{cell::RefCell, fmt, rc::Rc};

#[path = "choices/routes.rs"]
pub(super) mod routes;
#[path = "choices/settings.rs"]
pub(super) mod settings;

// ------------------------------------------------------ what there is to take

/// One of the things that a control can be set to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub name: String,
    /// What it belongs to. Rows of one group stand together below its name.
    pub group: String,
    /// Why it cannot be taken now.
    pub why: Option<String>,
    /// Tells rows of one name apart.
    pub id: Option<u64>,
    /// A colour that is shown beside the name.
    pub hue: Option<u8>,
}
impl Row {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            ..Self::default()
        }
    }
    pub fn within(mut self, group: impl Into<String>) -> Self {
        self.group = group.into();
        self
    }
    pub fn refused(mut self, why: Option<impl Into<String>>) -> Self {
        self.why = why.map(Into::into);
        self
    }
    pub fn id(mut self, id: impl Into<u64>) -> Self {
        self.id = Some(id.into());
        self
    }
    /// One of the colours of tracks and clips. Zero is none of its own.
    pub fn hue(mut self, hue: u8) -> Self {
        self.hue = Some(hue).filter(|h| *h > 0);
        self
    }
    fn same(&self, o: &Self) -> bool {
        match (self.id, o.id) {
            (Some(a), Some(b)) => a == b && self.group == o.group,
            _ => self.name == o.name && self.group == o.group,
        }
    }
}
impl From<&str> for Row {
    fn from(name: &str) -> Self {
        Self::new(name)
    }
}
impl From<&&str> for Row {
    fn from(name: &&str) -> Self {
        Self::new(*name)
    }
}
impl From<String> for Row {
    fn from(name: String) -> Self {
        Self::new(name)
    }
}

/// Everything that a control can be, and what it is.
struct List {
    rows: Vec<Row>,
    now: Option<usize>,
}
enum Way {
    /// A list is wanted. It is put here.
    Ask(Option<List>),
    /// This row of it was taken.
    Take(usize, Row),
    /// Steps only, whatever is pressed.
    Steps,
}
thread_local! {
    static WAY: RefCell<Option<Way>> = const { RefCell::new(None) };
}
#[cfg(test)]
thread_local! {
    /// A choice went on by a step.
    static STEPPED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
/// Whether a choice went on by a step since this was asked last.
#[cfg(test)]
pub(super) fn stepped() -> bool {
    STEPPED.with(|s| s.replace(false))
}
/// Puts back how choices are made, however `f` ends.
struct Held(Option<Way>);
impl Held {
    fn new(way: Way) -> Self {
        Self(WAY.with(|w| w.replace(Some(way))))
    }
}
impl Drop for Held {
    fn drop(&mut self) {
        WAY.with(|w| w.replace(self.0.take()));
    }
}
/// What is pressed meanwhile goes on by steps.
pub(super) fn by_steps<R>(f: impl FnOnce() -> R) -> R {
    let _held = Held::new(Way::Steps);
    f()
}

/// Ends an edit before it has begun, as its list is shown in its place.
#[derive(Debug)]
struct Asked;
impl fmt::Display for Asked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Take one from the list")
    }
}
impl std::error::Error for Asked {}
/// Nothing was done, as a list is shown first.
pub(super) fn asks_first(e: &anyhow::Error) -> bool {
    e.is::<Asked>()
}

/// The place that a control gets, out of `n`. `step` tells where a step leads.
/// Nothing may have changed before this is called.
pub(super) fn choose<R: Into<Row>>(
    now: Option<usize>,
    n: usize,
    row: impl Fn(usize) -> R,
    step: impl FnOnce() -> Result<usize>,
) -> Result<usize> {
    let all = || (0..n).map(|i| row(i).into());
    let found = WAY.with(|w| match &mut *w.borrow_mut() {
        None | Some(Way::Steps) => None,
        Some(Way::Ask(list)) => {
            let rows = all().collect();
            *list = Some(List { rows, now });
            Some(Err(Asked.into()))
        }
        Some(Way::Take(at, taken)) => {
            let is = |r: &Row| taken.same(r);
            let here = (*at < n).then(|| row(*at).into()).filter(is);
            let here = here.map(|r| (*at, r));
            let found = here.or_else(|| all().enumerate().find(|r| is(&r.1)));
            Some(match found {
                Some((_, Row { why: Some(why), .. })) => Err(anyhow::anyhow!(why)),
                Some((i, _)) => Ok(i),
                None => Err(anyhow::anyhow!("{} is no longer there", taken.name)),
            })
        }
    });
    #[cfg(test)]
    STEPPED.with(|s| s.set(s.get() || found.is_none()));
    found.unwrap_or_else(step)
}
/// The same where the steps go round.
pub(super) fn pick<R: Into<Row>>(
    now: usize,
    d: i32,
    n: usize,
    row: impl Fn(usize) -> R,
) -> Result<usize> {
    let round = || Ok((now as i64 + i64::from(d)).rem_euclid(n.max(1) as i64) as usize);
    choose((now < n).then_some(now), n, row, round)
}
/// The same where they end at the first and the last.
pub(super) fn pick_to<R: Into<Row>>(
    now: usize,
    d: i32,
    n: usize,
    row: impl Fn(usize) -> R,
) -> Result<usize> {
    let to = || Ok((now as i64 + i64::from(d)).clamp(0, n.max(1) as i64 - 1) as usize);
    choose((now < n).then_some(now), n, row, to)
}
/// The same in a list of values. One that is not in it steps from the first.
pub(super) fn turn<T: Clone + PartialEq, R: Into<Row>>(
    all: &[T],
    now: &T,
    d: i32,
    row: impl Fn(&T) -> R,
) -> Result<T> {
    ensure!(!all.is_empty(), "There is nothing to choose from");
    let at = all.iter().position(|x| x == now);
    let n = all.len() as i64;
    let next = || Ok((at.unwrap_or(0) as i64 + i64::from(d)).rem_euclid(n) as usize);
    Ok(all[choose(at, all.len(), |i| row(&all[i]), next)?].clone())
}
/// The same for a setting that cannot refuse. It stays as it is while a list is
/// asked for.
pub(super) fn value<T: Copy + PartialEq, R: Into<Row>>(
    all: &[T],
    now: T,
    d: i32,
    row: impl Fn(&T) -> R,
) -> T {
    turn(all, &now, d, row).unwrap_or(now)
}
/// The same with nothing at all in front of the others.
pub(super) fn maybe<T: Clone + PartialEq, R: Into<Row>>(
    all: &[T],
    now: &Option<T>,
    d: i32,
    none: &str,
    row: impl Fn(&T) -> R,
) -> Result<Option<T>> {
    let at = match now {
        None => Some(0),
        Some(x) => all.iter().position(|y| y == x).map(|i| i + 1),
    };
    let n = all.len() + 1;
    let name = |i: usize| match i.checked_sub(1) {
        None => Row::new(none),
        Some(i) => row(&all[i]).into(),
    };
    let next = || Ok((at.unwrap_or(0) as i64 + i64::from(d)).rem_euclid(n as i64) as usize);
    let to = choose(at, n, name, next)?;
    Ok(to.checked_sub(1).map(|i| all[i].clone()))
}
/// The next place that is free, past those that are not. `None` if there is no
/// other.
pub(super) fn pass(now: usize, d: i32, n: usize, free: impl Fn(usize) -> bool) -> Option<usize> {
    let to = |k: i64| (now as i64 + k * i64::from(d.signum())).rem_euclid(n as i64) as usize;
    (1..n as i64).map(to).find(|i| free(*i))
}
/// What a page of several is called.
pub(super) fn leaf(i: usize) -> String {
    format!("Page {}", i + 1)
}
/// Whether a list is asked for, or something was taken from one.
pub(super) fn listing() -> bool {
    WAY.with(|w| matches!(&*w.borrow(), Some(Way::Ask(_) | Way::Take(..))))
}
/// On or off is no list. It changes over with every press.
pub(super) fn switch(names: &[&str]) -> bool {
    matches!(names, ["Off", "On"] | ["On", "Off"])
}

/// One of two things that both have a name. `now` says whether it is the second.
pub(super) fn either(now: bool, names: [&str; 2]) -> Result<bool> {
    Ok(pick(now.into(), 1, 2, |i| names[i])? == 1)
}

// ------------------------------------------------------------ the open list

/// A line of the list. Rows are counted in what the search has left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Line {
    /// The name of a group, by a row that is in it.
    Head(usize),
    Row(usize),
    /// A part of the reason of a row.
    Why(usize, usize),
}
/// More rows than this have the search field from the start.
const MANY: usize = 10;
/// The most that a list is high.
const TALL: f32 = 460.;
/// Letters of a reason in one line.
const WIDE: usize = 58;
pub const PAD: f32 = 5.;
const MARGIN: f32 = 6.;

type Again = Rc<dyn Fn(&mut Studio) -> Result<()>>;
pub struct Choices {
    /// The control that it is for.
    pub title: String,
    pub rows: Vec<Row>,
    /// What the control is now. To take that changes nothing.
    pub now: Option<usize>,
    pub query: String,
    /// What the search has left, in the order of `rows`.
    pub found: Vec<usize>,
    /// The marked one of those.
    pub at: usize,
    pub lines: Vec<Line>,
    /// The first line in view.
    pub top: usize,
    /// Where the control is in its window.
    pub spot: Option<[f32; 4]>,
    /// The longest texts, which the width goes by.
    pub wide: Vec<String>,
    /// The reasons in lines, by their rows.
    whys: Vec<Vec<String>>,
    /// The line of each row in `found`.
    starts: Vec<usize>,
    /// How high all of its lines are together, before anything is typed.
    most: f32,
    folded: Vec<String>,
    again: Again,
    /// The control, where a press opened the list.
    pressed: Option<Hit>,
    /// What the page looked like to a click, and what it was about.
    hits: Vec<Hit>,
    serial: u64,
}
fn lines_of(text: &str) -> Vec<String> {
    let mut all: Vec<String> = vec![];
    for word in text.split_whitespace() {
        match all.last_mut() {
            Some(l) if l.chars().count() + word.chars().count() < WIDE => {
                l.push(' ');
                l.push_str(word);
            }
            _ => all.push(word.into()),
        }
    }
    all
}
impl Choices {
    fn new(list: List, title: String, spot: Option<[f32; 4]>, again: Again) -> Self {
        let why = |r: &Row| r.why.as_deref().map(lines_of).unwrap_or_default();
        let whys: Vec<_> = list.rows.iter().map(why).collect();
        let names = list.rows.iter().map(|r| &r.name);
        let mut texts: Vec<(usize, &String)> = names
            .chain(list.rows.iter().map(|r| &r.group))
            .chain(whys.iter().flatten())
            .map(|t| (t.chars().count(), t))
            .collect();
        // Letters differ in width, so a few of the longest are measured.
        let few = texts.len().min(12);
        if few < texts.len() {
            texts.select_nth_unstable_by(few, |a, b| b.0.cmp(&a.0));
        }
        let wide = texts[..few].iter().map(|t| t.1.clone()).collect();
        let mut c = Self {
            title,
            now: list.now,
            query: String::new(),
            found: vec![],
            at: 0,
            lines: vec![],
            top: 0,
            spot,
            wide,
            whys,
            starts: vec![],
            most: 0.,
            folded: vec![],
            rows: list.rows,
            again,
            pressed: None,
            hits: vec![],
            serial: 0,
        };
        c.search();
        c.most = c.high();
        c.at = c.now.unwrap_or(0);
        c
    }
    /// It has a field for its search.
    pub fn field(&self) -> bool {
        self.rows.len() > MANY || !self.query.is_empty()
    }
    pub fn why(&self, row: usize, line: usize) -> &str {
        &self.whys[row][line]
    }
    /// Work out which rows are left and the lines that they make.
    fn search(&mut self) {
        let kept = self.found.get(self.at).copied();
        let n = self.rows.len();
        let want = self.query.trim().to_lowercase();
        self.found = if want.is_empty() {
            (0..n).collect()
        } else {
            if self.folded.len() != n {
                self.folded = self.rows.iter().map(|r| r.name.to_lowercase()).collect();
            }
            let begins = |t: &str| {
                t.match_indices(&want).any(|(i, _)| {
                    let before = t[..i].chars().next_back();
                    before.is_none_or(|c| !c.is_alphanumeric())
                })
            };
            let first: Vec<_> = (0..n).filter(|i| begins(&self.folded[*i])).collect();
            match first.is_empty() {
                true => (0..n).filter(|i| self.folded[*i].contains(&want)).collect(),
                false => first,
            }
        };
        self.at = match want.is_empty() {
            true => kept.or(self.now).unwrap_or(0),
            // What begins with it comes before what has a word that does.
            false => {
                let whole = |i: &usize| self.folded[*i].starts_with(&want);
                self.found.iter().position(whole).unwrap_or(0)
            }
        };
        self.lines.clear();
        self.starts.clear();
        let mut group = "";
        for (k, i) in self.found.iter().enumerate() {
            let r = &self.rows[*i];
            if r.group != group {
                group = &r.group;
                if !group.is_empty() {
                    self.lines.push(Line::Head(k));
                }
            }
            self.starts.push(self.lines.len());
            self.lines.push(Line::Row(k));
            self.lines.extend((0..self.whys[*i].len()).map(|w| Line::Why(k, w)));
        }
        self.top = 0;
    }
    pub fn height(line: Line) -> f32 {
        match line {
            Line::Head(_) => 20.,
            Line::Row(_) => room::or(22., room::LEAST),
            Line::Why(..) => 14.,
        }
    }
    /// What stands above the rows.
    pub fn above(&self) -> f32 {
        let title = if self.spot.is_none() { 24. } else { 0. };
        title + if self.field() { 38. } else { PAD }
    }
    /// The lines that are left, as far as they can matter.
    fn high(&self) -> f32 {
        let mut all = if self.lines.is_empty() { 30. } else { 0. };
        for l in &self.lines {
            all += Self::height(*l);
            if all > TALL {
                break;
            }
        }
        all
    }
    /// Where it is in a window of that height, and how high. Typing takes lines
    /// away and never moves the field: below its control the list gets shorter,
    /// above it the room stays.
    pub fn place(&self, h: f32) -> (f32, f32) {
        let more = self.above() + PAD;
        let all = (more + self.high()).min(TALL);
        let most = (more + self.most).min(TALL);
        let Some([_, y, _, high]) = self.spot else {
            let most = most.min(h - 2. * MARGIN);
            return ((h - most) / 2., all.min(most));
        };
        let below = h - MARGIN - (y + high + 2.);
        let above = y - 2. - MARGIN;
        match most <= below || below >= above {
            true => (y + high + 2., all.min(below)),
            false => (y - 2. - most.min(above), most.min(above)),
        }
    }
    /// The room for lines in a window of that height.
    pub fn room(&self, h: f32) -> f32 {
        self.place(h).1 - self.above() - PAD
    }
    /// Lines that are whole in view, as the first and the one behind the last.
    pub fn seen(&self, room: f32) -> std::ops::Range<usize> {
        let mut y = 0.;
        let rest = self.lines[self.top.min(self.lines.len())..].iter();
        let fits = |l: &&Line| {
            y += Self::height(**l);
            y <= room + 0.5
        };
        self.top..self.top + rest.take_while(fits).count()
    }
    /// The last line that can be the first in view.
    fn lowest(&self, room: f32) -> usize {
        self.back(self.lines.len(), room)
    }
    /// The first line in view if the one before `end` is the last.
    fn back(&self, end: usize, room: f32) -> usize {
        let mut y = 0.;
        let fits = |l: &&Line| {
            y += Self::height(**l);
            y <= room + 0.5
        };
        end - self.lines[..end].iter().rev().take_while(fits).count()
    }
    /// Bring the marked row into view.
    fn follow(&mut self, room: f32) {
        let Some(&line) = self.starts.get(self.at) else {
            self.top = 0;
            return;
        };
        let why = self.whys[self.found[self.at]].len();
        let first = match line.checked_sub(1).map(|i| self.lines[i]) {
            Some(Line::Head(_)) => line - 1,
            _ => line,
        };
        self.top = self.top.clamp(self.back(line + 1 + why, room).min(first), first);
        self.top = self.top.min(self.lowest(room));
    }
    /// Show what the control is in the middle, as it opens.
    fn settle(&mut self, room: f32) {
        let line = self.starts.get(self.at).copied().unwrap_or(0);
        self.top = self.back(line, room / 2.);
        self.follow(room);
    }
    /// The same by rows, for the wheel. The marked row stays in view.
    fn scroll(&mut self, by: i32, room: f32) {
        let most = self.lowest(room) as i64;
        self.top = (self.top as i64 + i64::from(by)).clamp(0, most.max(0)) as usize;
        let seen = self.seen(room);
        let inside = |k: usize| seen.contains(&self.starts[k]);
        if self.starts.is_empty() || inside(self.at) {
            return;
        }
        let up = self.starts[self.at] < seen.start;
        let near = match up {
            true => self.starts.partition_point(|s| *s < seen.start),
            false => self.starts.partition_point(|s| *s < seen.end).max(1) - 1,
        };
        self.at = near.min(self.found.len() - 1);
    }
    fn rows_in(&self, room: f32) -> usize {
        let seen = self.seen(room);
        let rows = self.lines[seen].iter().filter(|l| matches!(l, Line::Row(_)));
        rows.count().max(2) - 1
    }
}

// ------------------------------------------------------------ in the program

/// What somebody uses a control with.
#[derive(Clone, Copy, Debug)]
pub(super) enum Hand {
    Pointer(Hit, f32, f32),
    Keys,
}
impl Studio {
    /// All that `f` changes in the project is one step to undo.
    pub(super) fn as_one<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let was = self.serial;
        let done = f(self);
        for _ in 1..self.serial.saturating_sub(was) {
            self.undo.pop();
        }
        done
    }
    /// A press by hand asks for the lists of what it presses.
    pub(super) fn by_hand<R>(&mut self, hand: Hand, f: impl FnOnce(&mut Self) -> R) -> R {
        let was = self.desk.hand.replace(hand);
        let done = f(self);
        self.desk.hand = was;
        done
    }
    /// Do something that may be a choice. Where a hand does it, what it could
    /// choose is shown in a list, and `f` is done again with what it takes.
    /// Otherwise it is done at once, which is a step.
    pub(super) fn by_choice(&mut self, f: impl Fn(&mut Self) -> Result<()> + 'static) -> Result<()> {
        let Some(hand) = self.desk.hand else {
            return f(self);
        };
        if WAY.with(|w| w.borrow().is_some()) {
            return f(self);
        }
        let was = self.status.clone();
        let (done, list) = {
            let _held = Held::new(Way::Ask(None));
            let done = f(self);
            let list = WAY.with(|w| match &mut *w.borrow_mut() {
                Some(Way::Ask(list)) => list.take(),
                _ => None,
            });
            (done, list)
        };
        let Some(list) = list else { return done };
        self.status = was;
        self.choices_open(list, hand, Rc::new(f));
        Ok(())
    }
    fn choices_open(&mut self, list: List, hand: Hand, again: Again) {
        let hit = match hand {
            Hand::Pointer(h, ..) => Some(h),
            Hand::Keys => self.keys_spot(),
        };
        // A command that has no control in reach says what it is for.
        let named = self.desk.asking.map(|i| commands::registry().list[i].name.to_string());
        let title = named.or_else(|| hit.and_then(|h| self.choice_title(h.action)));
        // Where those that are selected differ, none of it is what they are.
        let mixed = match hit.map(|h| h.action) {
            Some(Action::Inspect(inspector::Part::Row(i))) => {
                self.inspector.rows.get(i).is_some_and(|r| r.mixed)
            }
            _ => false,
        };
        let list = List {
            now: list.now.filter(|_| !mixed),
            ..list
        };
        let up = self.pane_up();
        let spot = hit.map(|h| match hand {
            // It opens at the pointer where the control is large.
            Hand::Pointer(_, x, y) if h.h > 60. => [x - 20., y - 8. + up, 40., 16.],
            _ => [h.x, h.y + up, h.w, h.h],
        });
        let zoom = self.windows.lists();
        let spot = spot.map(|s| s.map(|v| v / zoom));
        let mut c = Choices::new(list, title.unwrap_or_default(), spot, again);
        c.hits.clone_from(&self.hits);
        c.pressed = hit.filter(|_| matches!(hand, Hand::Pointer(..)));
        c.serial = self.now.id;
        c.settle(c.room(self.windows.tall(self.desk.height)));
        self.hover = None;
        self.desk.choices = Some(c);
    }
    /// The control that the keys are at, where it is drawn.
    fn keys_spot(&self) -> Option<Hit> {
        let form = self.desk.dialog.as_ref().filter(|_| self.desk.palette.is_none());
        let a = match form {
            Some(f) => Overlay(Spot::Row(f.at as u16)),
            None => self.help_focus()?,
        };
        let find = |a: Action| self.hits.iter().rev().find(|h| h.action == a).copied();
        let strip = || {
            let Strip(_) = a else { return None };
            // A send or a device that is out of sight is still of this strip.
            find(Strip(mixer::Part::Output(self.mixer.at as u16)))
        };
        find(a).or_else(strip)
    }
    fn choice_title(&self, a: Action) -> Option<String> {
        Some(match a {
            Tool(i) => self.panel.tools.get(i)?.label.clone(),
            Action::Inspect(inspector::Part::Row(i)) => {
                self.inspector.rows.get(i)?.label.trim().into()
            }
            Overlay(Spot::Row(i)) if self.desk.dialog.is_some() => {
                let f = self.desk.dialog.as_ref()?;
                f.items.get(usize::from(i))?.label.clone()
            }
            a => self.title_of(a)?,
        })
    }
    fn choices_room(&self) -> f32 {
        let h = self.windows.tall(self.desk.height);
        self.desk.choices.as_ref().map_or(0., |c| c.room(h))
    }
    pub(super) fn choices_step(&mut self, step: Step) -> Result<()> {
        let room = self.choices_room();
        let Some(c) = &mut self.desk.choices else {
            return Ok(());
        };
        let count = c.found.len();
        match step {
            Step::Move(d) | Step::Focus(d) => {
                c.at = (c.at as i64 + i64::from(d)).rem_euclid(count.max(1) as i64) as usize;
            }
            Step::Leaf(d) => {
                let by = i64::from(d) * c.rows_in(room) as i64;
                c.at = (c.at as i64 + by).clamp(0, count.max(1) as i64 - 1) as usize;
            }
            Step::First => c.at = 0,
            Step::Last => c.at = count.saturating_sub(1),
            Step::Accept => return self.choices_take(),
            Step::Close => {
                self.desk.choices = None;
                return Ok(());
            }
            Step::Erase if c.query.pop().is_some() => c.search(),
            Step::Wipe if !c.query.is_empty() => {
                c.query.clear();
                c.search();
            }
            _ => return Ok(()),
        }
        self.choices_follow();
        Ok(())
    }
    fn choices_follow(&mut self) {
        let room = self.choices_room();
        if let Some(c) = &mut self.desk.choices {
            c.follow(room);
        }
    }
    pub(super) fn choices_type(&mut self, text: &str) {
        if let Some(c) = &mut self.desk.choices {
            if palette::append(&mut c.query, text) {
                c.search();
                self.choices_follow();
            }
        }
    }
    pub(super) fn choices_press(&mut self, spot: Spot, d: i32) -> Result<()> {
        let Some(c) = &mut self.desk.choices else {
            return Ok(());
        };
        match spot {
            Spot::Row(n) if d > 0 => {
                let line = c.lines.get(c.top + usize::from(n)).copied();
                if let Some(Line::Row(k) | Line::Why(k, _)) = line {
                    c.at = k;
                    return self.choices_take();
                }
            }
            Spot::Backdrop => self.desk.choices = None,
            _ => {}
        }
        Ok(())
    }
    /// The second press of a double click falls beside the list that the first
    /// one opened. A row of the inspector and the page of knobs on a strip have
    /// a use for both.
    pub(super) fn choices_twice(&mut self, x: f32, y: f32) -> Result<bool> {
        let Some(c) = self.desk.choices.as_ref().filter(|_| self.wave.twice()) else {
            return Ok(false);
        };
        let Some(h) = c.pressed.filter(|h| {
            (h.x..h.x + h.w).contains(&x) && (h.y..h.y + h.h).contains(&y)
        }) else {
            return Ok(false);
        };
        let beside = self.hit(x, y).is_some_and(|h| h.action == Overlay(Spot::Backdrop));
        if let (Action::Strip(part @ mixer::Part::Page(..)), true) = (h.action, beside) {
            self.desk.choices = None;
            self.mixer_press(part, h, x, y)?;
            return Ok(true);
        }
        let Action::Inspect(part @ inspector::Part::Row(i)) = h.action else {
            return Ok(false);
        };
        let typed = self.inspector.rows.get(i).is_some_and(|r| r.typed);
        if !beside || !typed && self.inspect_open_refusal().is_some() {
            return Ok(false);
        }
        self.desk.choices = None;
        self.inspect_press(part, x, y)?;
        Ok(true)
    }
    pub(super) fn choices_wheel(&mut self, up: f32) {
        let room = self.choices_room();
        if let Some(c) = &mut self.desk.choices {
            c.scroll(-(up * 3.).round() as i32, room);
        }
    }
    /// Go to one of the rows that are left.
    pub(super) fn choices_go(&mut self, at: usize) -> Result<()> {
        let c = self.desk.choices.as_mut().context("The list is closed")?;
        c.at = at.min(c.found.len().saturating_sub(1));
        self.choices_follow();
        Ok(())
    }
    /// Set what is marked, and close the list.
    fn choices_take(&mut self) -> Result<()> {
        let c = self.desk.choices.as_ref().context("The list is closed")?;
        let Some(&at) = c.found.get(c.at) else {
            return Ok(());
        };
        if let Some(why) = &c.rows[at].why {
            self.status = why.clone();
            return Ok(());
        }
        let Some(mut c) = self.desk.choices.take() else {
            return Ok(());
        };
        if Some(at) == c.now {
            return Ok(());
        }
        ensure!(
            c.serial == self.now.id,
            "The project has changed meanwhile. Open the list again"
        );
        let hits = std::mem::replace(&mut self.hits, std::mem::take(&mut c.hits));
        let done = {
            let _held = Held::new(Way::Take(at, c.rows[at].clone()));
            (c.again)(self)
        };
        self.hits = hits;
        done
    }
    /// What a search in the open list has found, for a voice.
    pub(super) fn choices_found(&self) -> Option<(&str, usize, Option<String>)> {
        let c = self.desk.choices.as_ref()?;
        let first = c.found.get(c.at).map(|i| c.rows[*i].name.clone());
        Some((&c.query, c.found.len(), first))
    }
}

#[cfg(test)]
#[path = "choices/tests.rs"]
mod tests;

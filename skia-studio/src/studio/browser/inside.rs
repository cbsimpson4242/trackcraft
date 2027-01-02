// SPDX-License-Identifier: GPL-3.0-or-later
//! A project that is not open, in the browser: its tracks, buses, scenes and
//! clips, to hear one or bring some of them into the project on show. The list
//! and the project itself are read by threads, and the file is never written.
//! What is brought along is worked out in `session/catalog/inside.rs`, and
//! `workspace/inside.rs` draws this.
use super::{take::Target, *};
use crate::{
    audio::preview::Show,
    studio::dialog::{Dialog, Item as Line, Purpose},
    workspace::browser::inside::rows,
};
use session::{
    catalog::{
        self,
        inside::{contents, Contents, Entry, Goal as Aim, Part as Thing},
        Stamp,
    },
    folders::{Place as Spot, Row as Track},
};

/// Largest file that is read only to hear something of it.
const HEARD: u64 = 400 << 20;
/// Longest preview of a part.
const MOST: u64 = RATE as u64 * 30;
/// More missing buses than this are answered with one switch.
const SWITCHES: usize = 8;

/// A line of the list: the title of a group with how many it has, or one of
/// the entries.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Row {
    Head(&'static str, usize),
    Entry(usize),
}
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Want {
    Send(Vec<Thing>, Option<Target>),
    Hear(Thing),
}
/// One under the pointer, on its way to the project.
struct Carried {
    name: String,
    from: (f32, f32),
    at: (f32, f32),
    begun: bool,
    goal: Option<(Target, Hit)>,
}
type Work<T> = Option<JoinHandle<Result<T>>>;
pub struct Inside {
    pub path: PathBuf,
    pub name: String,
    /// What is searched for in it.
    pub text: String,
    pub at: usize,
    pub top: usize,
    pub rows: Vec<Row>,
    pub marked: Vec<Thing>,
    pub contents: Option<Contents>,
    pub trouble: Option<String>,
    look: Work<Contents>,
    /// The project as it was opened, for as long as it is on show here.
    whole: Option<(Stamp, Session)>,
    load: Work<(Stamp, Session)>,
    want: Option<Want>,
    /// Buses that it needs and that are not here, while the user is asked.
    gaps: Vec<(u16, String)>,
    carry: Option<Carried>,
    pressed: Option<(usize, Instant)>,
}
fn stamp(path: &Path) -> Result<Stamp> {
    let there = std::fs::metadata(path).context("This project is no longer there")?;
    Ok(catalog::stamp(&there))
}
impl Inside {
    fn new(path: PathBuf) -> Self {
        Self {
            name: lib::stem(&path),
            path,
            text: String::new(),
            at: 0,
            top: 0,
            rows: vec![],
            marked: vec![],
            contents: None,
            trouble: None,
            look: None,
            whole: None,
            load: None,
            want: None,
            gaps: vec![],
            carry: None,
            pressed: None,
        }
    }
    fn begin(&mut self) {
        let path = self.path.clone();
        // How much is in each part is said in the language of who asks.
        let tongue = lang::now();
        self.look = Some(std::thread::spawn(move || lang::speaking(tongue, || contents(&path))));
    }
    pub fn reading(&self) -> bool {
        self.look.is_some()
    }
    pub fn loading(&self) -> bool {
        self.load.is_some()
    }
    pub(super) fn active(&self) -> bool {
        self.look.is_some() || self.load.is_some()
    }
    pub fn entry(&self) -> Option<&Entry> {
        self.entry_at(self.at)
    }
    pub fn entry_at(&self, row: usize) -> Option<&Entry> {
        match self.rows.get(row)? {
            Row::Entry(n) => self.contents.as_ref()?.entries.get(*n),
            Row::Head(..) => None,
        }
    }
    /// What is on its way, where it is, and what it would be dropped on.
    pub fn carried(&self) -> Option<(&str, (f32, f32), Option<Hit>)> {
        let c = self.carry.as_ref().filter(|c| c.begun)?;
        Some((&c.name, c.at, c.goal.map(|g| g.1)))
    }
    /// The list for what is searched for, in its groups.
    fn sift(&mut self) {
        let was = self.entry().map(|e| e.part);
        let words: Vec<String> = {
            let text = self.text.to_lowercase();
            text.split_whitespace().map(str::to_owned).collect()
        };
        let all = self.contents.as_ref().map_or(&[][..], |c| &c.entries);
        let group = |t: Thing| match t {
            Thing::Track(_) | Thing::Folder(_) => 0,
            Thing::Bus(_) => 1,
            Thing::Scene(_) => 2,
            Thing::Clip(..) => 3,
            Thing::Slot(..) => 4,
        };
        let names = [
            "Tracks and folders",
            "Buses",
            "Scenes",
            "Clips in the song",
            "Clips in the launcher",
        ];
        let mut rows = vec![];
        for (g, name) in names.into_iter().enumerate() {
            let fits = |e: &Entry| {
                let text = told!("{name} {about}", name = e.name, about = e.about).to_lowercase();
                group(e.part) == g && words.iter().all(|w| text.contains(w))
            };
            let found = all.iter().enumerate().filter(|(_, e)| fits(e));
            let found: Vec<Row> = found.map(|(n, _)| Row::Entry(n)).collect();
            if !found.is_empty() {
                rows.push(Row::Head(name, found.len()));
                rows.extend(found);
            }
        }
        self.rows = rows;
        let same = |r: &usize| self.entry_at(*r).map(|e| e.part) == was;
        let at = (0..self.rows.len()).filter(|_| was.is_some()).find(same);
        self.at = at.unwrap_or(1.min(self.rows.len()));
    }
    fn shift(&mut self, to: usize, way: i32) {
        let last = self.rows.len().saturating_sub(1);
        let mut at = to.min(last);
        // The title of a group is passed over.
        while self.entry_at(at).is_none() {
            match (way < 0 && at > 0, at < last) {
                (true, _) => at -= 1,
                (false, true) => at += 1,
                _ => return,
            }
            if at == 0 {
                at = 1.min(last);
                break;
            }
        }
        self.at = at;
    }
    /// Whatever is marked, or the chosen one.
    fn chosen(&self) -> Result<Vec<Thing>> {
        if !self.marked.is_empty() {
            return Ok(self.marked.clone());
        }
        let e = self.entry().context(match self.reading() {
            true => "The project is still being read",
            false => "Choose something in the list first",
        })?;
        Ok(vec![e.part])
    }
    fn called(&self, parts: &[Thing]) -> String {
        let all = self.contents.iter().flat_map(|c| &c.entries);
        match parts {
            [one] => all
                .clone()
                .find(|e| e.part == *one)
                .map_or(say("It").into(), |e| e.name.clone()),
            parts => arrange::count(parts.len(), "part"),
        }
    }
}
/// One part of a project, alone, with the buses it feeds.
fn heard(from: &Session, part: Thing) -> Result<Show> {
    ensure!(
        !matches!(part, Thing::Bus(_)),
        "A bus has nothing to play by itself"
    );
    let mut s = from.frame();
    let along: Vec<u16> = from.bus_gaps(&[part], &s)?.iter().map(|g| g.0).collect();
    let at = match part {
        Thing::Clip(i, j) => from.tracks[i].lane.clips[j].start,
        _ => 0,
    };
    let to = Aim {
        place: Spot {
            folder: 0,
            index: 0,
        },
        at,
        track: None,
        slot: None,
        scene: 0,
    };
    let new = s.bring(from, &[part], &along, to)?;
    for j in new.scenes {
        for i in 0..s.tracks.len() {
            if s.tracks[i].lane.slot(j).is_some() {
                s.arrange_slot(i, j, 0)?;
            }
        }
    }
    played(s)
}
/// A small project as something to hear, from its first clip on.
pub(super) fn played(mut s: Session) -> Result<Show> {
    ensure!(
        !s.has_plugins(),
        "It needs plug-ins, and a preview starts none. Enter brings it in"
    );
    for t in &mut s.tracks {
        (t.lane.mute, t.lane.solo) = (false, false);
    }
    s.conform()?;
    let clips = s.tracks.iter().flat_map(|t| &t.lane.clips);
    let clips = clips.filter(|c| !c.is_blank());
    let from = clips.clone().map(|c| c.start).min();
    let from = from.context("There is nothing to hear in it")?;
    let end = clips.map(|c| c.end()).max().unwrap_or(from);
    Ok(hear::Stage::show(
        s,
        from,
        (end - from).min(MOST) + RATE as u64,
    ))
}

impl Studio {
    /// Look into the chosen project instead of opening it.
    pub fn browser_inside(&mut self) -> Result<()> {
        let item = self.browser.item().context("Choose a result first")?;
        let path = item.path().filter(|_| item.what == What::Project);
        let path = path
            .context("Only a project can be looked into")?
            .to_owned();
        self.inside_open(path)
    }
    /// The same for any project, in the browser as it is on show, or in the
    /// panel.
    pub(in crate::studio) fn inside_open(&mut self, path: PathBuf) -> Result<()> {
        stamp(&path)?;
        if self.browser.shown.is_none() {
            self.browser_show(Place::Panel, None)?;
        }
        self.trial_end();
        self.hear_stop();
        self.browser.goal = None;
        self.browser.settled = None;
        let mut inside = Inside::new(path);
        inside.begin();
        self.status = said!("Reading what is in {name}", name = inside.name);
        self.browser.inside = Some(inside);
        self.browser.keys = true;
        Ok(())
    }
    pub(super) fn inside_close(&mut self) {
        if self.browser.inside.take().is_some() {
            self.hear_stop();
            self.status = say("Back to the results").into();
        }
    }
    /// Another project is on show, so nothing goes there that was meant for
    /// this one.
    pub(super) fn inside_forget(&mut self) {
        if let Some(i) = &mut self.browser.inside {
            (i.want, i.carry) = (None, None);
        }
    }
    fn inside_rows(&self) -> usize {
        let h = self.windows.whole_height(self.desk.height);
        match self.browser.shown {
            Some(Place::Popup) => rows(true, h),
            _ => rows(false, self.panel_height()),
        }
    }
    /// Keep the chosen one in view.
    fn inside_follow(&mut self) {
        let shown = self.inside_rows();
        if let Some(i) = &mut self.browser.inside {
            let count = i.rows.len();
            // The title above the first one of a group is shown with it.
            let at = match i.at {
                1 => 0,
                n => n,
            };
            follow(&mut i.top, at, shown, count);
        }
    }
    /// The keys go to this row.
    pub(in crate::studio) fn inside_go(&mut self, row: usize) -> Result<()> {
        let i = self.browser.inside.as_mut();
        let i = i.context("This is no longer there")?;
        i.entry_at(row).context("This is no longer there")?;
        i.at = row;
        self.inside_follow();
        Ok(())
    }
    pub(super) fn inside_type(&mut self, text: &str) {
        if let Some(i) = &mut self.browser.inside {
            append(&mut i.text, text, LONGEST);
            i.sift();
            i.top = 0;
        }
        self.inside_follow();
    }
    /// False for keys that do the same as in the results.
    pub(super) fn inside_key(&mut self, k: Key) -> Result<bool> {
        let page = self.inside_rows().max(2) as i32 - 1;
        let Some(i) = &mut self.browser.inside else {
            return Ok(false);
        };
        let (at, count) = (i.at, i.rows.len());
        match k {
            Key::Swap | Key::Auto | Key::Fit | Key::Level(_) | Key::Keep => return Ok(false),
            Key::Move(d) => i.shift(moved(at, d, count), d),
            Key::Leaf(d) => i.shift(moved(at, d * page, count), d),
            Key::Edge(end) => i.shift(if end { count } else { 0 }, if end { -1 } else { 1 }),
            Key::Across(d) | Key::Side(d) => {
                let heads = i.rows.iter().enumerate();
                let heads = heads.filter(|r| matches!(r.1, Row::Head(..)));
                let heads: Vec<usize> = heads.map(|r| r.0).collect();
                if !heads.is_empty() {
                    let here = heads.iter().rposition(|h| *h <= at).unwrap_or(0);
                    let next = (here as i32 + d).rem_euclid(heads.len() as i32);
                    i.shift(heads[next as usize] + 1, 1);
                }
            }
            Key::Erase => {
                i.text.pop();
                i.sift();
            }
            Key::Wipe => {
                i.text.clear();
                i.marked.clear();
                i.sift();
            }
            Key::Mark => {
                let part = i
                    .entry()
                    .context("Choose something in the list first")?
                    .part;
                match i.marked.iter().position(|m| *m == part) {
                    Some(n) => drop(i.marked.remove(n)),
                    None => i.marked.push(part),
                }
                i.shift(moved(at, 1, count), 1);
                self.status = said!("{marked} marked   •   Enter brings them in", marked = i.marked.len());
            }
            Key::Hear if self.browser.hear.active() => self.hear_toggle()?,
            Key::Hear => {
                let part = i
                    .entry()
                    .context("Choose something in the list first")?
                    .part;
                self.inside_want(Want::Hear(part))?;
            }
            Key::Use(beside) => {
                let parts = i.chosen()?;
                let end = Spot {
                    folder: 0,
                    index: self.now.session.tracks.len(),
                };
                let new = Target::New(end, self.cursor);
                self.inside_want(Want::Send(parts, beside.then_some(new)))?;
            }
            Key::Close | Key::Inside => self.inside_close(),
            _ => bail!("Esc goes back to the results first"),
        }
        self.inside_follow();
        Ok(true)
    }
    pub(super) fn inside_press(&mut self, part: Part, hit: Hit, x: f32, y: f32) -> Result<()> {
        let twice = Duration::from_millis(400);
        let shown = self.inside_rows();
        let mods = self.midi.roll.mods;
        let Some(i) = &mut self.browser.inside else {
            return Ok(());
        };
        match part {
            Part::Backdrop => return self.browser_close(),
            Part::Do(k) => return self.browser_key(k),
            Part::Bar => {
                let part = ((y - hit.y) / hit.h.max(1.)).clamp(0., 1.);
                let last = i.rows.len().saturating_sub(shown);
                i.top = (part * last as f32).round() as usize;
            }
            Part::Row(n) => {
                let at = i.top + n as usize;
                let Some(e) = i.entry_at(at).cloned() else {
                    return Ok(());
                };
                i.at = at;
                if mods.ctrl {
                    match i.marked.iter().position(|m| *m == e.part) {
                        Some(n) => drop(i.marked.remove(n)),
                        None => i.marked.push(e.part),
                    }
                    return Ok(());
                }
                let last = i.pressed.replace((at, Instant::now()));
                if last.is_some_and(|(n, t)| n == at && t.elapsed() < twice) {
                    i.pressed = None;
                    return self.browser_key(Key::Use(mods.shift));
                }
                let name = match i.marked.contains(&e.part) {
                    true => i.called(&i.marked),
                    false => e.name,
                };
                i.carry = Some(Carried {
                    name,
                    from: (x, y),
                    at: (x, y),
                    begun: false,
                    goal: None,
                });
            }
            _ => {}
        }
        Ok(())
    }
    /// A right click marks, like in the results.
    pub(super) fn inside_secondary(&mut self, part: Part) -> Result<()> {
        if let (Some(i), Part::Row(n)) = (&mut self.browser.inside, part) {
            let at = i.top + n as usize;
            if i.entry_at(at).is_some() {
                i.at = at;
                self.browser.keys = true;
                return self.browser_key(Key::Mark);
            }
        }
        Ok(())
    }
    pub(super) fn inside_wheel(&mut self, lines: i64) {
        let shown = self.inside_rows();
        if let Some(i) = &mut self.browser.inside {
            let last = i.rows.len().saturating_sub(shown) as i64;
            i.top = (i.top as i64 - lines).clamp(0, last) as usize;
        }
    }
    pub(super) fn inside_motion(&mut self, x: f32, y: f32) -> bool {
        let there = |i: &mut Inside| {
            let c = i.carry.as_mut()?;
            c.at = (x, y);
            c.begun |= (x - c.from.0).abs().max((y - c.from.1).abs()) > 6.;
            Some(c.begun)
        };
        let Some(begun) = self.browser.inside.as_mut().and_then(there) else {
            return false;
        };
        if begun {
            // Only places where a track or a clip can be.
            let goal = self
                .drop_target(x, y)
                .filter(|g| matches!(g.0, Target::Track(..) | Target::New(..) | Target::Slot(..)));
            if let Some(i) = &mut self.browser.inside {
                i.pressed = None;
                if let Some(c) = &mut i.carry {
                    c.goal = goal;
                }
            }
        }
        true
    }
    pub(super) fn inside_release(&mut self) -> Result<()> {
        let Some(i) = &mut self.browser.inside else {
            return Ok(());
        };
        let Some(c) = i.carry.take().filter(|c| c.begun) else {
            return Ok(());
        };
        let goal = c
            .goal
            .context("Drop it on the tracks, a clip slot or below them")?;
        let one = i.entry().map(|e| e.part);
        let parts = match one.filter(|p| !i.marked.contains(p)) {
            Some(one) => vec![one],
            None => i.chosen()?,
        };
        self.inside_want(Want::Send(parts, Some(goal.0)))
    }

    // ------------------------------------------------- the project itself

    /// Do this once the project was opened.
    pub(super) fn inside_want(&mut self, want: Want) -> Result<()> {
        ensure!(
            !self.browser.far,
            "This opens files, so it is used at the computer itself"
        );
        if let Want::Send(..) = want {
            self.editable()?;
        }
        let i = self
            .browser
            .inside
            .as_mut()
            .context("Choose a project first")?;
        ensure!(i.load.is_none(), "Wait until the project is read");
        let now = stamp(&i.path)?;
        let as_listed = i.contents.as_ref().is_some_and(|c| c.stamp == now);
        if !as_listed && i.look.is_none() {
            i.begin();
        }
        ensure!(
            as_listed,
            "The project has changed. Choose again once its list is new"
        );
        i.want = Some(want.clone());
        if i.whole.as_ref().is_some_and(|w| w.0 == now) {
            return self.inside_act();
        }
        let size = std::fs::metadata(&i.path)?.len();
        ensure!(
            size <= HEARD || !matches!(want, Want::Hear(_)),
            "This project is too large to be read for a preview. Enter brings the part in"
        );
        let path = i.path.clone();
        self.status = said!("Reading {name}", name = i.name);
        i.load = Some(std::thread::spawn(move || {
            let s = Session::open(&path)?;
            // It may have been saved while it was read.
            ensure!(stamp(&path)? == now, "The project has changed. Try again");
            Ok((now, s))
        }));
        Ok(())
    }
    pub(super) fn inside_tick(&mut self) -> Result<()> {
        let Some(i) = &mut self.browser.inside else {
            return Ok(());
        };
        const GONE: &str = "The reader stopped";
        if i.look.as_ref().is_some_and(|w| w.is_finished()) {
            let done = i
                .look
                .take()
                .map(|w| w.join().unwrap_or_else(|_| Err(anyhow!(GONE))));
            match done {
                Some(Ok(c)) => {
                    // Places in another version of the file mean something else.
                    i.marked.clear();
                    (i.trouble, i.contents) = (None, Some(c));
                    self.status = said!("{name}   •   Enter brings a part in, Esc goes back", name = i.name);
                }
                Some(Err(e)) => {
                    let why = told!("{e:#}", e);
                    self.status = said!("{name} cannot be read: {why}", name = i.name, why);
                    (i.trouble, i.contents) = (Some(why), None);
                }
                None => {}
            }
            i.sift();
            self.inside_follow();
        }
        let Some(i) = &mut self.browser.inside else {
            return Ok(());
        };
        if i.load.as_ref().is_some_and(|w| w.is_finished()) {
            if let Some(w) = i.load.take() {
                let name = i.name.clone();
                let done = w.join().unwrap_or_else(|_| Err(anyhow!(GONE)));
                i.whole = Some(done.with_context(|| told!("{name} cannot be read", name))?);
                return self.inside_act();
            }
        }
        Ok(())
    }
    fn inside_act(&mut self) -> Result<()> {
        let Some(i) = &mut self.browser.inside else {
            return Ok(());
        };
        let Some((_, from)) = &i.whole else {
            return Ok(());
        };
        match i.want.clone() {
            Some(Want::Hear(part)) => {
                i.want = None;
                let (from, name) = (from.clone(), i.called(&[part]));
                self.hear(name, move || heard(&from, part))
            }
            Some(Want::Send(parts, _)) => {
                i.gaps = from.bus_gaps(&parts, &self.now.session)?;
                match i.gaps.is_empty() {
                    true => self.inside_put(&[]),
                    false => {
                        self.inside_ask();
                        Ok(())
                    }
                }
            }
            None => Ok(()),
        }
    }
    /// Buses that are missing here come along or are left out.
    fn inside_ask(&mut self) {
        let Some(i) = &self.browser.inside else {
            return;
        };
        let n = i.gaps.len();
        let about = "Bring it along with its devices";
        let items = match n {
            n if n <= SWITCHES => {
                let each = i.gaps.iter();
                each.map(|g| Line::switch(&g.1, true, about)).collect()
            }
            _ => vec![Line::switch(
                "All of them",
                true,
                "Bring them with their devices",
            )],
        };
        let mut lines = vec![told!(
            "What you bring in from {name} is connected to {what} that this project does not have.",
            name = i.name,
            what = arrange::count(n, "bus")
        )];
        if n > SWITCHES {
            let names: Vec<&str> = i.gaps.iter().map(|g| &*g.1).collect();
            lines.push(names.join(", "));
        }
        lines.push(say("Without a bus, the sends to it are left out.").into());
        let title = "Bring buses along?";
        self.dialog(Dialog::new(Purpose::Bring, title, items, "Bring in").told(lines));
    }
    pub(in crate::studio) fn inside_done(&mut self, f: &Dialog) -> Result<bool> {
        let i = self.browser.inside.as_ref();
        let gaps = i.map_or(vec![], |i| i.gaps.clone());
        let on = |n: usize| f.on(if gaps.len() <= SWITCHES { n } else { 0 });
        let all = gaps.iter().enumerate();
        let along: Vec<u16> = all.filter(|(n, _)| on(*n)).map(|(_, g)| g.0).collect();
        self.inside_put(&along)?;
        Ok(true)
    }
    /// Where parts go, by what they were dropped on or by what is chosen.
    fn inside_aim(&self, target: Option<Target>) -> Aim {
        let s = &self.now.session;
        let end = Spot {
            folder: 0,
            index: s.tracks.len(),
        };
        let after = |i: usize| {
            let t = s.tracks.get(i);
            t.map_or(end, |t| Spot {
                folder: t.lane.folder,
                index: i + 1,
            })
        };
        let grid = self.grid_ready() && !self.live.head;
        let mut aim = Aim {
            place: match self.focus_row() {
                _ if s.tracks.is_empty() => end,
                Track::Folder(_) | Track::Track(_) => self.below_focus(),
            },
            at: self.cursor,
            track: (self.now.track < s.tracks.len()).then_some(self.now.track),
            slot: grid.then_some(self.live.slot),
            scene: match self.grid_ready() {
                true => (self.live.slot + 1).min(s.scene_count()),
                false => s.scene_count(),
            },
        };
        match target {
            Some(Target::New(place, at)) => {
                (aim.place, aim.at, aim.track, aim.slot) = (place, at, None, None);
            }
            Some(Target::Track(i, at)) => {
                (aim.place, aim.track, aim.slot) = (after(i), Some(i), None);
                aim.at = at.unwrap_or(aim.at);
            }
            Some(Target::Slot(i, j)) => {
                (aim.place, aim.track, aim.slot) = (after(i), Some(i), Some(j));
                aim.scene = j.min(s.scene_count());
            }
            _ => {}
        }
        aim
    }
    fn inside_put(&mut self, along: &[u16]) -> Result<()> {
        let i = self
            .browser
            .inside
            .as_mut()
            .context("Choose a project first")?;
        let (Some(Want::Send(parts, target)), Some((_, from))) = (i.want.take(), &i.whole) else {
            bail!("Choose what to bring in once more");
        };
        let (from, name) = (from.clone(), i.called(&parts));
        i.marked.clear();
        let aim = self.inside_aim(target);
        let label = told!("Bring in {name}", name);
        let new = self.arrange_change(&label, |s| s.bring(&from, &parts, along, aim))?;
        self.browser_done()?;
        if let Some((track, clip)) = new.clips.first() {
            (self.now.track, self.now.clip) = (*track, clip.unwrap_or(0));
        }
        if let (Some(first), Some(last)) = (new.tracks.first(), new.tracks.last()) {
            self.arrange.folder = None;
            (self.now.track, self.now.clip) = (*first, 0);
            let last = *last;
            self.pick_tracks(new.tracks);
            self.reveal_row(Track::Track(last));
        }
        self.status = match new.lost.is_empty() {
            true => said!("{name} is here   •   Ctrl+Z to undo", name),
            false => said!("{name} is here   •   Left out: {lost}", name, lost = new.lost.join(", ")),
        };
        Ok(())
    }
}

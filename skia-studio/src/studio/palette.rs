// SPDX-License-Identifier: GPL-3.0-or-later
//! The command palette and the shortcuts page: what they list, how a search
//! ranks it and what their keys do. `workspace/palette.rs` draws both.
use super::{
    commands::{index, registry, Context, Run, Step},
    controls,
    keymap::{locked, Bound, Chord, Clash},
    lists::Scope,
    *,
};
use crate::{
    bridge::{Spot, Tab as Page},
    workspace::palette::{editor_rows, editor_shelf, palette_rows},
};
use anyhow::Context as _;

const LONGEST: usize = 60;
const RECENT: usize = 12;

// ----------------------------------------------------------------- search

fn starts(text: &[char], i: usize) -> bool {
    i == 0 || !text[i - 1].is_alphanumeric() && text[i].is_alphanumeric()
}
/// How well one typed word fits a text: the start of a word beats the middle,
/// then initials, then letters in order starting at a word.
fn rate(word: &[char], text: &[char]) -> Option<i32> {
    let n = word.len();
    if n == 0 {
        return Some(0);
    }
    let mut best = None;
    for i in 0..(text.len() + 1).saturating_sub(n) {
        if text[i..i + n] != *word {
            continue;
        }
        let whole = text.get(i + n).is_none_or(|c| !c.is_alphanumeric());
        let place = match i {
            0 => 100,
            _ if starts(text, i) => 80,
            _ => 45,
        };
        best = best.max(Some(place + if whole { 10 } else { 0 }));
    }
    if best.is_some() || n < 2 {
        return best;
    }
    let heads: Vec<char> = (0..text.len())
        .filter(|&i| starts(text, i))
        .map(|i| text[i])
        .collect();
    if heads.windows(n).any(|w| w == word) {
        return Some(60);
    }
    let from = |start: usize| {
        let (mut at, mut gaps) = (start, 0);
        for c in &word[1..] {
            let next = text[at + 1..].iter().position(|t| t == c)?;
            gaps += next as i32;
            at += next + 1;
        }
        Some(40 - gaps * 5)
    };
    (0..text.len())
        .filter(|&i| text[i] == word[0] && starts(text, i))
        .filter_map(from)
        .max()
        .filter(|s| *s > 0)
}
/// Score of a whole search against one entry, or None if a word fits nowhere.
/// The name counts most, then the category, the keys and the description.
pub fn score(query: &str, name: &str, category: &str, keys: &str, about: &str) -> Option<i32> {
    let low = |s: &str| s.to_lowercase();
    let chars = |s: &str| low(s).chars().collect::<Vec<_>>();
    let query = low(query.trim());
    let (name, category, about) = (chars(name), chars(category), chars(about));
    if !query.is_empty() && low(keys).split(", ").any(|k| k == query) {
        return Some(300);
    }
    let mut total = 0;
    for word in query.split_whitespace() {
        let word: Vec<char> = word.chars().collect();
        let side = |text: &[char], most: i32| {
            // Loose matches in long texts would find everything.
            rate(&word, text)
                .filter(|s| *s >= 80)
                .map(|s| s * most / 110)
        };
        total += rate(&word, &name)
            .max(side(&category, 40))
            .max(side(&about, 20))?;
    }
    let query: Vec<char> = query.chars().collect();
    if name.starts_with(&query) {
        total += if name.len() == query.len() { 80 } else { 40 };
    }
    Some(total - name.len() as i32 / 8)
}
/// Text shared by both search fields.
pub(super) fn append(query: &mut String, text: &str) -> bool {
    let room = LONGEST.saturating_sub(query.chars().count());
    let new: String = text
        .chars()
        .filter(|c| !c.is_control())
        .take(room)
        .collect();
    query.push_str(&new);
    !new.is_empty()
}
/// Keep a selected row in view with as little movement as possible.
fn follow(top: &mut usize, at: usize, shown: usize, count: usize) {
    *top = (*top)
        .clamp((at + 1).saturating_sub(shown), at)
        .min(count.saturating_sub(shown));
}
fn moved(at: usize, d: i32, count: usize) -> usize {
    (at as i64 + d as i64).clamp(0, count.saturating_sub(1) as i64) as usize
}

// ---------------------------------------------------------------- palette

#[derive(Clone, Debug, PartialEq)]
pub enum Pick {
    Command(usize),
    /// A control on the page now on show, such as a preset, by heading and
    /// label. Pages are redrawn while the palette is open.
    Tool(&'static str, String),
    Track(usize, String),
    Marker(u64),
    Scene(usize),
    /// A row of a list that is not about commands.
    Listed(Scope, usize),
}
pub struct Entry {
    pub name: String,
    pub category: String,
    pub about: String,
    pub keys: String,
    /// Why it cannot run now.
    pub why: Option<&'static str>,
    pub pick: Pick,
}
#[derive(Default)]
pub struct Palette {
    pub scope: Scope,
    pub query: String,
    pub rows: Vec<Entry>,
    /// Selected row, and the first one in view.
    pub at: usize,
    pub top: usize,
}

impl Studio {
    /// The palette or the shortcuts page is open and takes all input.
    pub fn overlay(&self) -> bool {
        self.desk.choices.is_some()
            || self.desk.palette.is_some()
            || self.desk.editor.is_some()
            || self.desk.ask.is_some()
            || self.desk.dialog.is_some()
    }
    /// Open the palette on one of its lists.
    pub(super) fn palette_open(&mut self, scope: Scope) {
        self.desk.palette = Some(Palette {
            scope,
            ..Palette::default()
        });
        self.palette_list();
        let at = self.list_start(scope);
        let shown = self.palette_shown();
        if let Some(p) = &mut self.desk.palette {
            if at > 0 {
                p.at = at.min(p.rows.len().saturating_sub(1));
            }
            follow(&mut p.top, p.at, shown, p.rows.len());
        }
    }
    pub(super) fn toggle_palette(&mut self) -> Result<()> {
        self.release()?;
        self.hover = None;
        self.desk.editor = None;
        if self.desk.palette.take().is_none() {
            self.desk.palette = Some(Palette::default());
            self.palette_list();
        }
        Ok(())
    }
    fn palette_shown(&self) -> usize {
        palette_rows(self.windows.tall(self.desk.height))
    }
    /// Rebuild the list for what is typed and possible now.
    fn palette_list(&mut self) {
        let Some(p) = &self.desk.palette else { return };
        let (query, scope) = (p.query.trim().to_string(), p.scope);
        let mut rows = match scope {
            Scope::All => self.palette_entries(&query),
            scope => self.list_entries(scope),
        };
        self.palette_beside(&mut rows);
        if !query.is_empty() {
            // Other words for what the program does, as people ask for it.
            let asked: Vec<(usize, i32)> = match scope {
                Scope::All => asked::commands(&query),
                _ => vec![],
            }
            .into_iter()
            .map(|(id, worth)| (index(id), worth))
            .collect();
            let plain = asked::plain(&query);
            let mut rated: Vec<_> = rows
                .into_iter()
                .filter_map(|e| {
                    let s = score(&query, &e.name, &e.category, &e.keys, &e.about);
                    let named = || Some(score(&plain, &e.name, &e.category, "", "")? - 30);
                    let s = s.or_else(|| named().filter(|_| !plain.is_empty() && plain != query));
                    let meant = match e.pick {
                        Pick::Command(i) => asked.iter().find(|a| a.0 == i),
                        _ => None,
                    };
                    let s = s.max(meant.map(|a| a.1))?;
                    let recent = match e.pick {
                        Pick::Command(i) => self.desk.recent.contains(&i),
                        _ => false,
                    };
                    // Instruments have many settings, and other actions share
                    // their words.
                    let far = match e.pick {
                        Pick::Command(i) => match registry().list[i].run {
                            Run::Control(s, g, l, _) if self.sheet() != Some(s) => {
                                let gone = self.missing(s, g, l).is_some();
                                let many = s == controls::Sheet::Instrument;
                                i32::from(many) * 70 + i32::from(gone) * 100
                            }
                            _ => 0,
                        },
                        _ => 0,
                    };
                    let s = s + if recent { 8 } else { 0 } - far;
                    // Whoever types the very name of an action gets that one
                    // first, and is told why it cannot run.
                    let whole = far == 0 && e.name.to_lowercase() == query.to_lowercase();
                    let s = if whole { s + 500 } else { s };
                    let not = if meant.is_some() { 20 } else { 65 };
                    Some((s - if e.why.is_some() { not } else { 0 }, e))
                })
                .collect();
            rated.sort_by_key(|(s, _)| std::cmp::Reverse(*s));
            rows = rated.into_iter().map(|x| x.1).collect();
        }
        // Before anything is typed, Enter takes the first one that it can take.
        let can = rows.iter().take(6).position(|e| e.why.is_none());
        let at = can.filter(|_| query.is_empty()).unwrap_or(0);
        if let Some(p) = &mut self.desk.palette {
            (p.rows, p.at, p.top) = (rows, at, 0);
        }
    }
    /// Ask something as if the other half of the pane had the keys: the
    /// arrangement while the page below it has them, and that page otherwise.
    fn as_beside<T>(&mut self, ask: impl FnOnce(&Self, &[Context]) -> T) -> Option<T> {
        if !self.arrangement_beside() || self.drawing() || self.milling() {
            return None;
        }
        let was = (self.arrange.focus, self.inspector.focus);
        (self.arrange.focus, self.inspector.focus) = (!was.0, false);
        let layers = self.layers_behind();
        let said = ask(self, &layers);
        (self.arrange.focus, self.inspector.focus) = was;
        Some(said)
    }
    /// What is chosen by its name for something that is in view gives it the
    /// keys, so nobody has to click there first.
    fn palette_beside(&mut self, rows: &mut [Entry]) {
        let here = self.layers_behind();
        self.as_beside(|a, layers| {
            for e in rows {
                let Pick::Command(i) = e.pick else { continue };
                let own = registry().list[i].context;
                if layers.contains(&own) && !here.contains(&own) {
                    e.why = a.blocked_in(i, layers);
                }
            }
        });
    }
    /// Without a search: recent choices, the page on show, everything global,
    /// then places to go. A search also looks at other pages.
    fn palette_entries(&self, query: &str) -> Vec<Entry> {
        let reg = registry();
        let layers = self.layers_below();
        let sheet = self.sheet();
        let mut order: Vec<usize> = (0..reg.list.len())
            .filter(|&i| {
                let c = &reg.list[i];
                let lower = matches!(c.run, Run::Control(.., -1) | Run::Knob(_, -1));
                let near = layers.contains(&c.context);
                !c.context.fixed() && !lower && (near || !query.is_empty())
            })
            .collect();
        let rank = |i: usize| {
            let recent = self.desk.recent.iter().position(|r| *r == i);
            let layer = layers.iter().position(|l| *l == reg.list[i].context);
            (recent.unwrap_or(usize::MAX), layer.unwrap_or(usize::MAX))
        };
        order.sort_by_key(|&i| rank(i));
        let split = order.partition_point(|&i| {
            let global = reg.list[i].context == Context::Global;
            !global || self.desk.recent.contains(&i)
        });
        let command = |&i: &usize| {
            let c = &reg.list[i];
            let mut about = c.about.to_string();
            let why = self.command_blocked(i);
            if let Run::Knob(knob, _) = c.run {
                let mut chips = self.grid_chips().into_iter();
                if let Some(chip) = chips.find(|c| c.knob == knob) {
                    about = format!("{}   •   {about}", chip.value);
                }
            }
            if let Run::Control(s, group, label, _) = c.run {
                match self.control(s, group, label) {
                    Some(k) => {
                        let value = &self.panel.tools[k].value;
                        if value.contains(char::is_alphanumeric) {
                            about = format!("{value}   •   {about}");
                        }
                    }
                    // Other pages open with the control in focus, unchanged.
                    None if why.is_none() => {
                        about = match sheet == Some(s) {
                            true => format!("On another section   •   {about}"),
                            false => format!("On the {}   •   {about}", s.name()),
                        };
                    }
                    None => {}
                }
            }
            Entry {
                name: c.name.to_string(),
                category: c.category.into(),
                about,
                keys: self
                    .desk
                    .map
                    .keys(i)
                    .first()
                    .map_or(String::new(), Chord::to_string),
                why,
                pick: Pick::Command(i),
            }
        };
        let mut out: Vec<_> = order[..split].iter().map(command).collect();
        out.extend(self.palette_tools());
        out.extend(order[split..].iter().map(command));
        out.extend(self.palette_places());
        out
    }
    /// Why a command cannot run now, wherever its page is.
    pub fn command_blocked(&self, i: usize) -> Option<&'static str> {
        let c = &registry().list[i];
        match c.run {
            Run::Control(s, group, label, _) if self.sheet() == Some(s) => {
                let live = self.live.running;
                live.then_some("Stop the performance first")
                    .or_else(|| self.capturing().then_some("Stop recording first"))
                    .or_else(|| self.missing(s, group, label))
            }
            _ => {
                let mut layers = self.layers_behind();
                if self.turns_to_arrangement(i) {
                    layers.insert(0, Context::Arrange);
                }
                self.blocked_in(i, &layers)
            }
        }
    }
    /// A command of the arrangement that is chosen by its name, while the page
    /// below has the keys: the arrangement is in view, so it gets them.
    fn turns_to_arrangement(&self, i: usize) -> bool {
        registry().list[i].context == Context::Arrange
            && self.arrangement_beside()
            && !self.layers_behind().contains(&Context::Arrange)
            && !self.drawing()
            && !self.milling()
    }
    /// Controls on show whose names change with the song: presets, macros,
    /// files, steps.
    fn palette_tools(&self) -> Vec<Entry> {
        let Some(sheet) = self.sheet() else {
            return vec![];
        };
        let changing = |t: &&crate::bridge::Tool| {
            let known = controls::find(sheet, t.group, &t.label);
            !known.is_some_and(|c| c.named()) && !matches!(t.label.as_str(), "" | "-" | "—")
        };
        let tools = self.panel.tools.iter().filter(changing);
        tools
            .map(|t| {
                let about = controls::find(sheet, t.group, &t.label);
                let about = about.map_or("", |c| c.about());
                Entry {
                    name: format!("{}: {}", t.group, t.label),
                    category: sheet.name().into(),
                    about: match t.value.as_str() {
                        "" => about.into(),
                        value => format!("{value}   •   {about}"),
                    },
                    keys: String::new(),
                    why: self.capturing().then_some("Stop recording first"),
                    pick: Pick::Tool(t.group, t.label.clone()),
                }
            })
            .collect()
    }
    fn palette_places(&self) -> Vec<Entry> {
        let s = &self.now.session;
        let taking = self.capturing().then_some("Stop recording first");
        let live = self.live.running.then_some("Stop the performance first");
        let mut out = vec![];
        for (i, t) in s.tracks.iter().enumerate() {
            out.push(Entry {
                name: t.lane.name.clone(),
                category: format!("Track {}", i + 1),
                about: "Select this track and scroll to it".into(),
                keys: String::new(),
                why: taking,
                pick: Pick::Track(i, t.lane.name.clone()),
            });
        }
        let sections = if s.sections().len() == 1 {
            vec![]
        } else {
            s.sections()
        };
        for f in &s.cues {
            out.push(Entry {
                name: f.name.clone(),
                category: "Markers".into(),
                about: format!("At {}   •   Move the playhead there", s.position(f.frame)),
                keys: String::new(),
                why: taking.or(live),
                pick: Pick::Marker(f.frame),
            });
        }
        for (i, a) in sections.iter().enumerate() {
            out.push(Entry {
                name: format!("Section {} at bar {}", i + 1, a.count(a.frame).0),
                category: format!("Marker {}", i + 1),
                about: format!("{}   •   Move the playhead there", a.words()),
                keys: String::new(),
                why: taking.or(live),
                pick: Pick::Marker(a.frame),
            });
        }
        let scenes = if s.tracks.is_empty() {
            0
        } else {
            s.scene_count()
        };
        for j in 0..scenes {
            let n = s.tracks.iter().filter(|t| t.lane.slot(j).is_some()).count();
            out.push(Entry {
                name: match s.scene(j).name {
                    name if name.is_empty() => format!("Scene {}", j + 1),
                    name => format!("Scene {} {name}", j + 1),
                },
                category: "Clip launcher".into(),
                about: match n {
                    0 => "Empty   •   Show it in the launcher".into(),
                    1 => "1 clip   •   Show it in the launcher".into(),
                    n => format!("{n} clips   •   Show it in the launcher"),
                },
                keys: String::new(),
                why: None,
                pick: Pick::Scene(j),
            });
        }
        // Projects that were open lately, for a search by name.
        for mut e in self.list_entries(Scope::Recent) {
            e.category = "Recent project".into();
            e.about = format!("Open {}", e.about);
            out.push(e);
        }
        out
    }
    /// Run a command that was chosen by its name.
    pub(super) fn command_run(&mut self, i: usize, d: i32) -> Result<()> {
        match registry().list[i].run {
            Run::Control(sheet, group, label, _) => {
                let here = self.control(sheet, group, label);
                let k = choices::by_steps(|| self.show_control(sheet, group, label))?;
                // Only a control already in view is used at once.
                match here {
                    Some(_) if d > 0 => self.by_choice(move |a| a.adjust(k, d)),
                    Some(_) => self.adjust(k, d),
                    None => Ok(()),
                }
            }
            Run::Knob(knob, _) => self.grid_knob(knob, d),
            _ => {
                let own = registry().list[i].context;
                let here = self.layers_behind().contains(&own);
                if !here && self.as_beside(|_, layers| layers.contains(&own)) == Some(true) {
                    self.release()?;
                    self.inspector.focus = false;
                    self.arrange.focus = !self.arrange.focus;
                }
                self.command_by_hand(i)
            }
        }
    }
    /// The command of a row, which can be on the bar of pinned ones.
    pub fn palette_command(&self, row: usize) -> Option<usize> {
        match self.desk.palette.as_ref()?.rows.get(row)?.pick {
            Pick::Command(i) | Pick::Listed(Scope::Pins, i) => Some(i),
            _ => None,
        }
    }
    /// Pin the command of a row, and stay in the list.
    fn palette_pin(&mut self, row: usize) -> Result<()> {
        let i = self.palette_command(row);
        self.pins_toggle(i.context("Only a command can be pinned")?)
    }
    /// Run the selected row. The palette stays open on one that cannot run.
    fn palette_run(&mut self, d: i32) -> Result<()> {
        let Some(p) = &self.desk.palette else {
            return Ok(());
        };
        let Some(pick) = p.rows.get(p.at).map(|e| e.pick.clone()) else {
            return Ok(());
        };
        if let Pick::Listed(scope, n) = pick {
            let e = &p.rows[p.at];
            let name = e.name.clone();
            if let Some(why) = e.why {
                anyhow::bail!("{name}: {why}");
            }
            if scope == Scope::Pins {
                // Often more than one is wanted.
                let at = p.at;
                return self.palette_pin(at);
            }
            self.desk.palette = None;
            self.hover = None;
            return self.list_run(scope, n, &name);
        }
        if let Pick::Command(i) = pick {
            if self.ring_picked(i) {
                self.desk.palette = None;
                self.hover = None;
                return Ok(());
            }
        }
        // The song may have moved on since the list was made.
        let now = self.palette_entries("all");
        let now = now.into_iter().find(|e| e.pick == pick);
        let mut now = now.context("This is no longer available")?;
        self.palette_beside(std::slice::from_mut(&mut now));
        if let Some(why) = now.why {
            if let Some(e) = self
                .desk
                .palette
                .as_mut()
                .and_then(|p| p.rows.get_mut(p.at))
            {
                e.why = Some(why);
            }
            anyhow::bail!("{}: {why}", now.name);
        }
        self.desk.palette = None;
        self.hover = None;
        match pick {
            Pick::Command(i) => {
                self.desk.recent.retain(|r| *r != i);
                self.desk.recent.insert(0, i);
                self.desk.recent.truncate(RECENT);
                self.command_run(i, d)
            }
            Pick::Tool(group, label) => {
                let tools = &self.panel.tools;
                let k = tools
                    .iter()
                    .position(|t| t.group == group && t.label == label);
                let k = k.context("Control changed")?;
                match d > 0 {
                    true => self.by_choice(move |a| a.adjust(k, d)),
                    false => self.adjust(k, d),
                }
            }
            Pick::Track(i, name) => {
                self.show_track(i)?;
                self.status = format!("Track {} selected   •   {name}", i + 1);
                Ok(())
            }
            Pick::Marker(frame) => {
                self.release()?;
                self.finish_write();
                let play = self.play.is_some();
                self.pause()?;
                self.cursor = frame.min(self.now.session.end());
                let last = self.now.session.end().saturating_sub(self.span);
                self.start = frame.saturating_sub(self.span / 8).min(last);
                self.status = "Playhead at the marker".into();
                if play {
                    self.start_playing()?;
                }
                Ok(())
            }
            Pick::Listed(..) => Ok(()),
            Pick::Scene(j) => {
                self.action(Tab(Page::Tools(9)))?;
                self.grid_scene(j);
                let key = self.desk.map.label("launcher.scene");
                self.status = format!("Scene {} chosen", j + 1);
                if !key.is_empty() {
                    self.status += &format!("   •   {key} launches it");
                }
                Ok(())
            }
        }
    }

    // ------------------------------------------------- input for both lists

    pub(super) fn overlay_text(&mut self, text: &str) {
        if self.desk.choices.is_some() {
            self.choices_type(text);
        } else if let Some(p) = &mut self.desk.palette {
            if append(&mut p.query, text) {
                self.palette_list();
            }
        } else if let Some(e) = self.desk.editor.as_mut().filter(|e| e.typing()) {
            if append(&mut e.query, text) {
                (e.chord, e.focus) = (None, 0);
                self.editor_list();
            }
        } else if self.desk.ask.is_none() {
            self.dialog_type(text);
        }
    }
    pub(super) fn overlay_step(&mut self, step: Step) -> Result<()> {
        if self.desk.choices.is_some() {
            return self.choices_step(step);
        }
        if self.desk.palette.is_none() && self.desk.ask.is_some() {
            return self.ask_step(step);
        }
        if self.desk.palette.is_none() && self.desk.dialog.is_some() {
            return self.dialog_step(step);
        }
        if self.desk.palette.is_none() {
            return self.editor_step(step);
        }
        let shown = self.palette_shown();
        let Some(p) = &mut self.desk.palette else {
            return Ok(());
        };
        let count = p.rows.len();
        match step {
            // The ends meet, so Up reaches the last row in one press.
            Step::Move(d) | Step::Focus(d) => {
                p.at = (p.at as i64 + d as i64).rem_euclid(count.max(1) as i64) as usize
            }
            Step::Leaf(d) => p.at = moved(p.at, d * shown as i32, count),
            Step::First => p.at = 0,
            Step::Last => p.at = count.saturating_sub(1),
            Step::Accept => return self.palette_run(1),
            Step::Other => return self.palette_run(-1),
            Step::Pin => {
                let at = p.at;
                return self.palette_pin(at);
            }
            Step::Close => {
                self.desk.palette = None;
                return Ok(());
            }
            Step::Erase | Step::Wipe => {
                if step == Step::Wipe {
                    p.query.clear();
                } else {
                    p.query.pop();
                }
                self.palette_list();
                return Ok(());
            }
            _ => return Ok(()),
        }
        follow(&mut p.top, p.at, shown, count);
        Ok(())
    }
    /// A click on one of the lists. `d` is -1 for the right button.
    pub fn overlay_press(&mut self, spot: Spot, d: i32) -> Result<()> {
        if self.desk.choices.is_some() {
            return self.choices_press(spot, d);
        }
        if let (Spot::Choice(n), 1.., false) = (spot, d, self.overlay()) {
            if self.commenting() {
                let key = if n == 0 { comment::Key::Keep } else { comment::Key::Cancel };
                return self.comment_key(key);
            }
            if self.tinting() {
                return self.color_answer(n);
            }
        }
        if self.desk.palette.is_none() && (self.desk.ask.is_some() || self.entering()) {
            return self.entry_press(spot, d);
        }
        if self.desk.palette.is_none() && self.desk.dialog.is_some() {
            return self.dialog_press(spot, d);
        }
        let Some(p) = &mut self.desk.palette else {
            return self.editor_press(spot, d);
        };
        match spot {
            Spot::Row(i) => {
                let i = p.top + i as usize;
                if i < p.rows.len() {
                    p.at = i;
                    return self.palette_run(d);
                }
            }
            Spot::Pin(i) => {
                p.at = (p.top + i as usize).min(p.rows.len().saturating_sub(1));
                let at = p.at;
                return self.palette_pin(at);
            }
            Spot::Backdrop if d > 0 => self.desk.palette = None,
            _ => {}
        }
        Ok(())
    }
    /// The wheel moves the view and takes the selected row along at its edge.
    pub fn overlay_wheel(&mut self, up: f32) {
        if self.desk.choices.is_some() {
            return self.choices_wheel(up);
        }
        let by = -(up * 3.).round() as i32;
        let height = self.windows.tall(self.desk.height);
        // Over the categories it moves those, and leaves the chosen one.
        let shelf = matches!(self.hover, Some(Overlay(Spot::Shelf | Spot::Category(_))));
        if let (None, Some(e), true) = (&self.desk.palette, &mut self.desk.editor, shelf) {
            if e.typing() {
                let count = registry().categories().len() + 1;
                e.shelf = moved(
                    e.shelf,
                    by,
                    (count + 1).saturating_sub(editor_shelf(height)),
                );
            }
            return;
        }
        let (top, at, count, shown) = match (&mut self.desk.palette, &mut self.desk.editor) {
            (Some(p), _) => (&mut p.top, &mut p.at, p.rows.len(), palette_rows(height)),
            (_, Some(e)) if matches!(e.mode, Mode::Browse) => {
                (&mut e.top, &mut e.at, e.rows.len(), editor_rows(height))
            }
            _ => return,
        };
        *top = moved(*top, by, (count + 1).saturating_sub(shown));
        *at = (*at).clamp(*top, (*top + shown).min(count.max(1)) - 1);
    }
}

// --------------------------------------------------------- shortcuts page

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Browse,
    /// The next key goes to this action, beside its others if `add`.
    Capture {
        command: usize,
        add: bool,
    },
    /// The next key is looked up.
    Find,
    /// A key belongs to `other`. Without a key, the defaults are wanted back.
    Ask {
        command: usize,
        chord: Option<Chord>,
        add: bool,
        other: usize,
        at: usize,
    },
    ResetAll {
        at: usize,
    },
}
pub const BUTTONS: [&str; 10] = [
    "Change key",
    "Add key",
    "Remove keys",
    "Reset",
    "Find by key",
    "Reset all",
    "Write key list",
    "Shortcut sets",
    "Pin to the bar",
    "Close",
];
const SWAP: &str = "Swap keys";
const TAKE: &str = "Use it here";
const CANCEL: &str = "Cancel";

pub struct Editor {
    pub query: String,
    /// Shown instead of a search: what this key does.
    pub chord: Option<Chord>,
    /// 0 is every category.
    pub category: usize,
    /// The first category in view.
    pub shelf: usize,
    /// Registry positions.
    pub rows: Vec<usize>,
    pub at: usize,
    pub top: usize,
    pub mode: Mode,
    /// 0 is the list, then the buttons.
    pub focus: usize,
    pub note: String,
}
impl Editor {
    pub fn typing(&self) -> bool {
        self.mode == Mode::Browse
    }
    pub fn selected(&self) -> Option<usize> {
        self.rows.get(self.at).copied()
    }
    /// Answers to the question being asked.
    pub fn choices(&self, map: &keymap::Keymap) -> Vec<&'static str> {
        match self.mode {
            Mode::Ask {
                command,
                add: false,
                chord: Some(_),
                other,
                ..
            } if map.swaps(command, other) => vec![SWAP, TAKE, CANCEL],
            Mode::Ask { .. } => vec![TAKE, CANCEL],
            Mode::ResetAll { .. } => vec!["Reset all", CANCEL],
            _ => vec![],
        }
    }
    /// What the box over the list says while it waits for a key or an answer.
    pub fn question(&self, map: &keymap::Keymap) -> Option<(String, String)> {
        let reg = registry();
        let name = |i: usize| reg.list[i].name.as_ref();
        let choices = self.choices(map);
        Some(match self.mode {
            Mode::Browse => return None,
            Mode::Capture { command, add } => (
                format!("Press the new keys for {}", name(command)),
                if add {
                    "Its other keys stay. Esc cancels".to_string()
                } else if map.keys(command).is_empty() {
                    "Hold Ctrl, Alt or Shift with another key if you like. Esc cancels".into()
                } else {
                    let old: Vec<_> = map.keys(command).iter().map(Chord::to_string).collect();
                    format!("They replace {}. Esc cancels", old.join(", "))
                },
            ),
            Mode::Find => (
                "Press the keys to look up".into(),
                "The list then shows what they do on every page".into(),
            ),
            Mode::Ask {
                command,
                chord,
                other,
                ..
            } => {
                let place = match reg.list[command].context {
                    Context::Global => String::new(),
                    place => format!("{}: ", place.name()),
                };
                match chord {
                    Some(k) => {
                        let old = map.keys(command).first();
                        let swap = old
                            .filter(|_| choices.len() == 3)
                            .map_or(String::new(), |o| {
                                format!("Swap keys gives {o} to the other. ")
                            });
                        (
                            format!("{k} already runs {}", name(other)),
                            format!("{place}{swap}Use it here takes it from the other"),
                        )
                    }
                    None => (
                        format!("A default key of {} is in use", name(command)),
                        format!("{place}it runs {} now", name(other)),
                    ),
                }
            }
            Mode::ResetAll { .. } => (
                "Reset every shortcut?".into(),
                match map.changes() {
                    _ if map.set().is_some() => {
                        format!("The set {} stays, and can be chosen again", map.set_name())
                    }
                    1 => "The changed action goes back to its default keys".into(),
                    n => format!("{n} changed actions go back to their default keys"),
                },
            ),
        })
    }
    pub fn answer(&mut self) -> Option<&mut usize> {
        match &mut self.mode {
            Mode::Ask { at, .. } | Mode::ResetAll { at } => Some(at),
            _ => None,
        }
    }
}

impl Studio {
    /// The shortcuts page, on the first category with a name like this.
    pub(super) fn show_keys(&mut self, category: &str) -> Result<()> {
        self.desk.editor = None;
        self.toggle_shortcuts()?;
        let names = registry().categories();
        let at = names.iter().position(|n| n.starts_with(category));
        if let Some(e) = &mut self.desk.editor {
            e.category = at.map_or(0, |i| i + 1);
        }
        self.editor_list();
        Ok(())
    }
    pub(super) fn toggle_shortcuts(&mut self) -> Result<()> {
        self.release()?;
        self.hover = None;
        self.desk.palette = None;
        if self.desk.editor.take().is_none() {
            self.desk.editor = Some(Editor {
                query: String::new(),
                chord: None,
                category: 0,
                shelf: 0,
                rows: vec![],
                at: 0,
                top: 0,
                mode: Mode::Browse,
                focus: 0,
                note: String::new(),
            });
            self.editor_list();
        }
        Ok(())
    }
    /// Refill the list and stay on the same action if it is still there.
    fn editor_list(&mut self) {
        let map = &self.desk.map;
        let Some(e) = &mut self.desk.editor else {
            return;
        };
        let reg = registry();
        let old = e.selected();
        let names = reg.categories();
        let wanted = e.category.checked_sub(1).map(|i| names[i]);
        let inside = |i: &usize| wanted.is_none_or(|w| reg.list[*i].category == w);
        e.rows = if let Some(chord) = e.chord {
            let mut contexts: Vec<Context> = vec![];
            for c in &reg.list {
                if !contexts.contains(&c.context) {
                    contexts.push(c.context);
                }
            }
            let found = contexts.iter().filter_map(|c| map.find(&[*c], chord));
            found.collect()
        } else if e.query.trim().is_empty() {
            (0..reg.list.len()).filter(inside).collect()
        } else {
            let mut rated: Vec<_> = (0..reg.list.len())
                .filter(inside)
                .filter_map(|i| {
                    let c = &reg.list[i];
                    let keys: Vec<_> = map.keys(i).iter().map(Chord::to_string).collect();
                    let s = score(&e.query, &c.name, c.category, &keys.join(", "), &c.about)?;
                    Some((std::cmp::Reverse(s), i))
                })
                .collect();
            rated.sort();
            rated.into_iter().map(|x| x.1).collect()
        };
        let same = old.and_then(|o| e.rows.iter().position(|r| *r == o));
        let searching = !e.query.trim().is_empty();
        e.at = same.filter(|_| !searching).unwrap_or(0);
        let count = e.rows.len();
        let height = self.windows.tall(self.desk.height);
        follow(&mut e.top, e.at, editor_rows(height), count);
        follow(
            &mut e.shelf,
            e.category,
            editor_shelf(height),
            names.len() + 1,
        );
    }
    /// Keys while the page waits for one. True if the press was used up.
    pub(super) fn capture(&mut self, chord: Chord, repeat: bool) -> bool {
        let mode = match &self.desk.editor {
            Some(e) if self.desk.palette.is_none() => e.mode,
            _ => return false,
        };
        let (command, add) = match mode {
            Mode::Capture { command, add } => (Some(command), add),
            Mode::Find => (None, false),
            _ => return false,
        };
        if repeat || chord.bare() {
            return true;
        }
        let cancelled = chord.key == sdl2::keyboard::Keycode::ESCAPE;
        if let Some(e) = &mut self.desk.editor {
            e.mode = Mode::Browse;
            if cancelled && command.is_some() {
                e.note = "Cancelled. Nothing changed".into();
                return true;
            }
            if command.is_none() && !cancelled {
                (e.chord, e.category, e.query) = (Some(chord), 0, String::new());
                e.note.clear();
                self.editor_list();
            }
        }
        if let Some(command) = command {
            self.editor_bind(command, Some(chord), add, Clash::Ask);
        }
        true
    }
    /// Give an action a key, or its defaults back, and say what happened.
    fn editor_bind(&mut self, command: usize, chord: Option<Chord>, add: bool, clash: Clash) {
        let reg = registry();
        let name = &reg.list[command].name;
        let result = match chord {
            Some(chord) => self.desk.map.bind(command, chord, add, clash),
            None => self.desk.map.reset(command, clash),
        };
        let note = match result {
            Ok(Bound::Taken(other)) => {
                if let Some(e) = &mut self.desk.editor {
                    e.mode = Mode::Ask {
                        command,
                        chord,
                        add,
                        other,
                        at: 0,
                    };
                }
                String::new()
            }
            Ok(Bound::Done) => match chord {
                Some(k) => format!("{k} now runs {name}. {}", self.neighbours(command, k)),
                None => format!("{name} has its default keys"),
            },
            Err(e) => format!("{e:#}"),
        };
        if let Some(e) = &mut self.desk.editor {
            e.note = note;
        }
        self.editor_list();
    }
    /// The same key in other places is allowed. Say who wins where.
    fn neighbours(&self, command: usize, chord: Chord) -> String {
        let reg = registry();
        let c = &reg.list[command];
        let holds = |i: &usize| *i != command && self.desk.map.keys(*i).contains(&chord);
        let mut others = (0..reg.list.len()).filter(holds).map(|i| &reg.list[i]);
        if c.context == Context::Global {
            let other = others.find(|o| !o.context.fixed());
            other.map_or(String::new(), |o| {
                format!("{} keeps it for {}", o.context.name(), o.name)
            })
        } else {
            let other = others.find(|o| o.context == Context::Global);
            other.map_or(String::new(), |o| {
                format!("{} keeps it outside the {}", o.name, c.context.name())
            })
        }
    }
    fn editor_step(&mut self, step: Step) -> Result<()> {
        let shown = editor_rows(self.windows.tall(self.desk.height));
        let map = &self.desk.map;
        let Some(e) = &mut self.desk.editor else {
            return Ok(());
        };
        let choices = e.choices(map).len();
        if let Some(at) = e.answer() {
            match step {
                Step::Move(d) | Step::Across(d) | Step::Focus(d) => {
                    *at = (*at as i64 + d as i64).rem_euclid(choices as i64) as usize
                }
                Step::Accept => return self.editor_answer(),
                Step::Close => {
                    e.mode = Mode::Browse;
                    e.note = "Cancelled. Nothing changed".into();
                }
                _ => {}
            }
            return Ok(());
        }
        let count = e.rows.len();
        match step {
            Step::Move(d) => (e.at, e.focus) = (moved(e.at, d, count), 0),
            Step::Leaf(d) => (e.at, e.focus) = (moved(e.at, d * shown as i32, count), 0),
            Step::First => (e.at, e.focus) = (0, 0),
            Step::Last => (e.at, e.focus) = (count.saturating_sub(1), 0),
            Step::Across(d) => {
                let n = registry().categories().len() as i32 + 1;
                (e.category, e.chord) = ((e.category as i32 + d).rem_euclid(n) as usize, None);
                self.editor_list();
                return Ok(());
            }
            Step::Focus(d) => {
                let n = BUTTONS.len() as i32 + 1;
                e.focus = (e.focus as i32 + d).rem_euclid(n) as usize;
                return Ok(());
            }
            Step::Accept => {
                let button = e.focus.saturating_sub(1);
                return self.editor_button(button);
            }
            Step::Other => return self.editor_button(1),
            Step::Clear => return self.editor_button(2),
            Step::Reset => return self.editor_button(3),
            Step::FindKey => return self.editor_button(4),
            Step::Pin => return self.editor_button(8),
            Step::Close => {
                self.desk.editor = None;
                return Ok(());
            }
            Step::Erase | Step::Wipe => {
                if e.chord.take().is_none() {
                    if step == Step::Wipe {
                        e.query.clear();
                    } else {
                        e.query.pop();
                    }
                }
                self.editor_list();
                return Ok(());
            }
        }
        follow(&mut e.top, e.at, shown, count);
        Ok(())
    }
    fn editor_button(&mut self, k: usize) -> Result<()> {
        let Some(e) = &mut self.desk.editor else {
            return Ok(());
        };
        e.note.clear();
        match k {
            0..=3 => {
                let Some(i) = e.selected() else {
                    e.note = "Choose an action first".into();
                    return Ok(());
                };
                let c = &registry().list[i];
                if let Some(why) = locked(c) {
                    e.note = why.into();
                    return Ok(());
                }
                match k {
                    2 => {
                        let result = self.desk.map.clear(i);
                        e.note = match result {
                            Ok(()) => format!("{} has no key now", c.name),
                            Err(err) => format!("{err:#}"),
                        };
                        self.editor_list();
                    }
                    3 => self.editor_bind(i, None, false, Clash::Ask),
                    _ => {
                        e.mode = Mode::Capture {
                            command: i,
                            add: k == 1,
                        }
                    }
                }
            }
            4 => e.mode = Mode::Find,
            // The safe answer comes first here.
            5 => e.mode = Mode::ResetAll { at: 1 },
            6 => {
                let result = self.perform(index("help.write-keys"));
                let note = result.map_or_else(|e| format!("{e:#}"), |_| self.status.clone());
                if let Some(e) = &mut self.desk.editor {
                    e.note = note;
                }
            }
            // The page stays below, with whatever was chosen.
            7 => {
                self.desk.map.sets_again();
                self.palette_open(Scope::KeySets);
            }
            8 => {
                let note = match e.selected() {
                    Some(i) => self.pins_toggle(i).map_or_else(|e| format!("{e:#}"), |()| self.status.clone()),
                    None => "Choose an action first".into(),
                };
                if let Some(e) = &mut self.desk.editor {
                    e.note = note;
                }
            }
            _ => self.desk.editor = None,
        }
        Ok(())
    }
    fn editor_answer(&mut self) -> Result<()> {
        let map = &mut self.desk.map;
        let Some(e) = &mut self.desk.editor else {
            return Ok(());
        };
        let choices = e.choices(map);
        let mode = std::mem::replace(&mut e.mode, Mode::Browse);
        match mode {
            Mode::Ask {
                command,
                chord,
                add,
                at,
                ..
            } => match choices.get(at) {
                Some(&SWAP) => self.editor_bind(command, chord, add, Clash::Swap),
                Some(&TAKE) => self.editor_bind(command, chord, add, Clash::Take),
                _ => e.note = "Cancelled. Nothing changed".into(),
            },
            Mode::ResetAll { at: 0 } => {
                let result = map.reset_all();
                e.note = result.map_or_else(
                    |e| format!("{e:#}"),
                    |_| "Every action has its default keys".into(),
                );
                self.editor_list();
            }
            _ => e.note = "Cancelled. Nothing changed".into(),
        }
        Ok(())
    }
    fn editor_press(&mut self, spot: Spot, d: i32) -> Result<()> {
        let map = &self.desk.map;
        let Some(e) = &mut self.desk.editor else {
            return Ok(());
        };
        if d < 0 {
            return Ok(());
        }
        if let Spot::Choice(i) = spot {
            let known = e.choices(map).len();
            if let Some(at) = e.answer().filter(|_| (i as usize) < known) {
                *at = i as usize;
                return self.editor_answer();
            }
            return Ok(());
        }
        // While a key or an answer is awaited, a click elsewhere cancels.
        if !e.typing() {
            if spot != Spot::Panel {
                e.mode = Mode::Browse;
                e.note = "Cancelled. Nothing changed".into();
            }
            return Ok(());
        }
        match spot {
            Spot::Row(i) => {
                let i = e.top + i as usize;
                if i < e.rows.len() {
                    // A click on the selected row changes its key.
                    let again = e.at == i && e.focus == 0;
                    (e.at, e.focus) = (i, 0);
                    e.note.clear();
                    if again {
                        return self.editor_button(0);
                    }
                }
            }
            Spot::Category(i) => {
                (e.category, e.chord, e.focus) = (i as usize, None, 0);
                self.editor_list();
            }
            Spot::Button(i) => {
                e.focus = i as usize + 1;
                return self.editor_button(i as usize);
            }
            Spot::Field => e.focus = 0,
            Spot::Backdrop => self.desk.editor = None,
            _ => {}
        }
        Ok(())
    }
}

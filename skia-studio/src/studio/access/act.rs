// SPDX-License-Identifier: GPL-3.0-or-later
//! Does what a screen reader asks for: what a click or a key does at the same
//! place, by the same way, so that it is undone, refused and heard like that.
use super::{
    model::{Spot, Way},
    names::QUIET,
    tree::{Act, Deed, Id, Role, State, Tree},
    *,
};
use crate::audio::exact::Exact;
use crate::{
    audio::automation::{self as auto, Owner, Param},
    bridge::Spot as Over,
    session::folders,
};
use anyhow::bail;
use commands::Step;

const GONE: &str = "This is no longer there";
const BELOW: &str = "Close what lies over the page first";

impl Studio {
    /// Do something to a node of the tree. The keys that are held do not count.
    pub(super) fn access_do(&mut self, id: Id, deed: Deed) -> Result<()> {
        let held = std::mem::take(&mut self.midi.roll.mods);
        let done = self.access_deed(id, deed);
        self.midi.roll.mods = held;
        done
    }
    fn access_deed(&mut self, id: Id, deed: Deed) -> Result<()> {
        // Made anew, as what the reader saw may be older than the last key.
        let (tree, ways) = self.access_tree(true);
        let mut i = tree.find(id).context(GONE)?;
        let mut deed = deed;
        if let Deed::Pick(k) = deed {
            i = tree
                .child(i, k)
                .context("This one is far from the chosen one. Move closer first")?;
            deed = Deed::Act(Act::Press);
        }
        let n = &tree.nodes[i];
        let spot = ways.get(&n.id).cloned();
        let spot = spot.filter(|s| s.way != Way::None);
        let spot = spot.context("There is nothing to be done with this")?;
        // The help and the tour are beside everything.
        let beside = ["help", "tour"].map(|k| self.access_top(&spot, k));
        let keys = self.window_ids()[self.shown_seat().0];
        let keys = super::tree::mark(&format!("window {keys}"));
        ensure!(clear(&tree, i, keys, &beside), BELOW);
        ensure!(
            n.state.has(State::ENABLED),
            "{}",
            match n.name.rsplit_once(", ") {
                Some((_, why)) if n.role == Role::ListItem => why,
                _ => "This cannot be used now",
            }
        );
        let text = n.text.as_ref().map(|t| t.text.clone());
        let id = n.id;
        let goes = deed == Deed::Focus || n.cell.is_some();
        self.release()?;
        self.shown_enter((spot.window, spot.pane));
        let whole = |text: Option<String>| text.context("There is no text here to change");
        let done = match deed {
            Deed::Act(Act::Press) => {
                self.by_hand(choices::Hand::Keys, |a| a.access_press(&spot))
            }
            // More and less are steps, also where they click the control.
            Deed::Act(Act::Up) => choices::by_steps(|| self.access_step(&spot, 1)),
            Deed::Act(Act::Down) => choices::by_steps(|| self.access_step(&spot, -1)),
            Deed::Focus => self.access_go(&spot),
            Deed::Set(v) => self.access_set(&spot, v),
            Deed::Write(new) => self.access_write(&spot, &whole(text)?, &new),
            Deed::Insert(at, more) => {
                let old = whole(text)?;
                let mut all: Vec<char> = old.chars().collect();
                let at = at.min(all.len());
                all.splice(at..at, more.chars());
                self.access_write(&spot, &old, &String::from_iter(all))
            }
            Deed::Cut(from, to) => {
                let old = whole(text)?;
                let mut all: Vec<char> = old.chars().collect();
                let to = to.min(all.len());
                all.drain(from.min(to)..to);
                self.access_write(&spot, &old, &String::from_iter(all))
            }
            Deed::Pick(_) => Ok(()),
        };
        self.shown_settle();
        if done.is_ok() && goes {
            self.access.near.go(id);
        }
        done
    }

    /// The mark of something that lies over the pages of a window.
    fn access_top(&self, spot: &Spot, key: &str) -> Id {
        let id = self.window_ids()[spot.window];
        let window = tree::mark(&format!("window {id}"));
        tree::within(window, tree::mark(&format!("{id}/top/{key}")))
    }

    // ------------------------------------------------------------- the focus

    /// The keys go there, and nothing else happens.
    fn access_go(&mut self, spot: &Spot) -> Result<()> {
        const NO: &str = "The keys cannot go there. Activate it instead";
        if self.front_go(&spot.way)? || self.picture_go(&spot.way)? {
            return Ok(());
        }
        match &spot.way {
            Way::Tool(..) => {
                let i = self.access_tool(&spot.way)?;
                self.focus_panel();
                self.panel.focus = Some(i);
            }
            Way::Track(i) => {
                self.head_press(folders::Row::Track(*i), 0., 0.)?;
                self.inspector.focus = false;
                self.reveal_row(folders::Row::Track(*i));
                return self.release();
            }
            Way::Folder(id) => {
                self.inspector.focus = false;
                self.arrange.focus = true;
                self.pick_folder(*id);
            }
            Way::Clip(i, j) => {
                ensure!(!self.live.running, "Stop the performance before editing");
                self.pick_clips(vec![(*i, *j)]);
                self.inspector.focus = false;
                self.arrange.focus = true;
                self.arrange.strands.focus = false;
            }
            Way::Note(i) => {
                self.focus_panel();
                self.midi.roll.tools.focus = false;
                self.midi.roll.choose(*i);
            }
            Way::Event(k) => {
                if !self.events_focused() {
                    self.focus_panel();
                }
                self.events_choose(vec![*k], *k);
            }
            Way::Module(id, at) => {
                self.focus_panel();
                self.patch.panel = None;
                self.patch.mark = None;
                (self.patch.focus, self.patch.at) = (Some(*id), *at);
            }
            Way::Mark(m) => {
                self.focus_panel();
                let p = self.patch_shown().context(GONE)?;
                ensure!(!patch::mark_text(p, *m).is_empty(), GONE);
                self.patch.mark_show(*m);
            }
            Way::Palette(i) => {
                let p = self.desk.palette.as_mut().context(GONE)?;
                p.at = (*i).min(p.rows.len().saturating_sub(1));
            }
            Way::Pick(i) => self.choices_go(*i)?,
            Way::Shortcut(i) => {
                let e = self.desk.editor.as_mut().context(GONE)?;
                ensure!(e.typing(), "It waits for a key");
                (e.at, e.focus) = (*i, 0);
            }
            Way::Chapter(i) => {
                let m = self.desk.help.manual.as_mut().context(GONE)?;
                (m.at, m.reader.link) = (*i, None);
            }
            Way::Popup(i) => self.patch.popup.as_mut().context(GONE)?.pick = *i,
            Way::Link(i) => {
                let g = &mut self.desk.help;
                let reader = match (&mut g.manual, &mut g.panel) {
                    (Some(m), _) => &mut m.reader,
                    (_, Some(p)) => {
                        p.focus = true;
                        &mut p.reader
                    }
                    _ => bail!(GONE),
                };
                reader.link = Some(*i);
            }
            Way::Choice(i) => match (&mut self.desk.ask, &mut self.desk.editor) {
                (Some(a), _) => a.at = (*i).min(a.choices.len().saturating_sub(1)),
                (_, Some(e)) => *e.answer().context(NO)? = *i,
                _ => bail!(NO),
            },
            Way::Text | Way::Found(_) | Way::Value(..) if self.browser.shown.is_some() => {
                let layer = self.overlay() || self.entering() || self.commenting();
                if spot.way == Way::Text && layer {
                    return Ok(());
                }
                self.browser_takes_keys();
                self.browser.keys = self.browser.shown == Some(browser::Place::Panel);
                match spot.way {
                    Way::Found(i) => (self.browser.focus, self.browser.at) = (browser::RESULTS, i),
                    Way::Value(k, i) => {
                        self.browser.focus = k;
                        self.browser.values[k].0 = i;
                    }
                    _ => self.browser.focus = browser::RESULTS,
                }
            }
            Way::Text => ensure!(self.typing(), NO),
            Way::Found(_) | Way::Value(..) => bail!(GONE),
            Way::Input(i) => self.browser.form.as_mut().context(GONE)?.at = *i,
            Way::Step(row, step) => self.rows_choose(*row, *step)?,
            Way::Stretch(id) => self.stretch_go(id)?,
            Way::Block(i) => self.blocks_go(*i)?,
            Way::Tint(row) => self.desk.mixing.as_mut().context(GONE)?.row = *row,
            Way::Shape(i) => {
                let b = self.desk.board.as_mut().context(GONE)?;
                (b.at, b.listing) = (*i, false);
            }
            Way::Mill(face, i) => {
                let b = self.desk.bench.as_mut().context(GONE)?;
                b.face = *face;
                match face {
                    tables::Face::Wave => b.spot = *i,
                    tables::Face::Tables => b.choose(*i),
                    _ => b.bar = i + 1,
                }
            }
            Way::Cycle(i) => self.desk.bench.as_mut().context(GONE)?.at = *i,
            Way::Hit(a) => match *a {
                Action::Mixing(colors::Part::Fixed(_)) => {
                    self.desk.mixing.as_mut().context(GONE)?.row = colors::Row::Fixed;
                }
                Clip(i, j) => return self.access_go(&with(spot, Way::Clip(i, j))),
                Action::Inspect(inspector::Part::Row(n)) => {
                    self.inspector.at = n;
                    self.inspector.focus = true;
                    self.arrange.focus = false;
                }
                Action::Inspect(inspector::Part::Dial(k, _)) => {
                    self.inspector.at = k;
                    self.inspector.focus = true;
                    self.arrange.focus = false;
                }
                Action::Patch(patch::Part::Setting(k)) => {
                    self.focus_panel();
                    self.patch.panel = Some(k);
                }
                Action::Patch(patch::Part::Macro(k)) => {
                    self.focus_panel();
                    self.patch.panel = Some(patch::SETTINGS.len() + k);
                }
                Action::Pins(pins::Part::Button(i)) => {
                    let all = self.desk.pins.commands();
                    let at = all.iter().position(|c| *c == usize::from(i));
                    self.pins_go(at.context(GONE)?);
                }
                Amount(_) | Feedback(_) | Mix(_) => self.plain_go(*a)?,
                a if self.access_strip(a)? => {}
                _ => bail!(NO),
            },
            Way::None
            | Way::Search
            | Way::Start(_)
            | Way::Stock(_)
            | Way::Inside(_)
            | Way::Item(_)
            | Way::Point(..)
            | Way::Marker(_)
            | Way::Cable(..)
            | Way::Zone(..)
            | Way::Cut(_)
            | Way::Slice(..)
            | Way::Band(..)
            | Way::Wire(_) => bail!(NO),
        }
        Ok(())
    }
    /// Go to a control of the mixer, if this is one.
    fn access_strip(&mut self, a: Action) -> Result<bool> {
        use mixer::{Part as M, Spot as S};
        let track = |a: &Self, i| {
            let is = |s: &mixer::Strip| s.lane == mixer::Lane::Track(i);
            let n = a.mixer.strips.iter().position(is)?;
            a.mixer.place(n).map(|_| n)
        };
        if !self.mixer_ready() {
            return Ok(false);
        }
        let last = self.mixer.strips.len();
        let (n, spot) = match a {
            Volume(i) => (track(self, i), S::Volume),
            Pan(i) => (track(self, i), S::Pan),
            Strip(part) => match part {
                M::Volume(n) => (Some(n as usize), S::Volume),
                M::Pan(n) => (Some(n as usize), S::Pan),
                M::Output(n) => (Some(n as usize), S::Output),
                M::Group(n) => (Some(n as usize), S::Group),
                M::Send(n, k) => (Some(n as usize), S::Send(k as usize)),
                M::Insert(n, k) => (Some(n as usize), S::Insert(k as usize)),
                M::Knob(n, k) => (Some(n as usize), S::Knob(k as usize)),
                M::Page(n, _) => (Some(n as usize), S::Page),
                M::Desk(k) => (Some(last), S::Desk(k as usize)),
                M::Law => (Some(last), S::Law),
                M::Master => (Some(last), S::Volume),
                _ => return Ok(false),
            },
            _ => return Ok(false),
        };
        let Some(n) = n else { return Ok(false) };
        self.mixer_select(n)?;
        self.mixer.spot = spot;
        Ok(true)
    }
    fn access_tool(&self, way: &Way) -> Result<usize> {
        let Way::Tool(group, label) = way else {
            bail!(GONE)
        };
        let mut all = self.panel.tools.iter();
        let i = all.position(|t| t.group == *group && t.label == *label);
        i.context(GONE)
    }

    // ---------------------------------------------------------- pressing it

    fn access_press(&mut self, spot: &Spot) -> Result<()> {
        match &spot.way {
            Way::Tool(..) => {
                let i = self.access_tool(&spot.way)?;
                self.focus_panel();
                self.panel.focus = Some(i);
                self.action(Tool(i))
            }
            Way::Hit(Action::Inspect(inspector::Part::Row(_))) => {
                self.access_go(spot)?;
                let r = self.inspector.rows.get(self.inspector.at);
                let r = r.context(GONE)?;
                match r.typed && !r.switch() {
                    true => self.inspect_type(),
                    false => self.by_choice(|a| a.inspect_adjust(1, false)),
                }
            }
            // Typed, as nothing is dragged here.
            Way::Hit(Action::Inspect(inspector::Part::Dial(_, dial))) => {
                self.access_go(spot)?;
                self.spread_ask(Some(*dial))
            }
            Way::Hit(a) if Self::spot_steps(*a) => {
                self.status = "Raise or lower this by steps".into();
                Ok(())
            }
            Way::Hit(a) => self.access_click(spot, *a, false),
            Way::Palette(_) | Way::Pick(_) => {
                self.access_go(spot)?;
                self.overlay_step(Step::Accept)
            }
            Way::Shortcut(i) => {
                let e = self.desk.editor.as_ref().context(GONE)?;
                // The keys were there before, and it is used now.
                let used = e.at == *i && e.focus == 0;
                self.access_go(spot)?;
                match used {
                    true => self.overlay_step(Step::Accept),
                    false => Ok(()),
                }
            }
            Way::Chapter(i) => {
                let m = self.desk.help.manual.as_mut().context(GONE)?;
                m.top = m.top.min(*i);
                let row = *i - m.top;
                self.book_press(row)
            }
            Way::Popup(_) => {
                self.access_go(spot)?;
                self.patch_key(patch::Key::Accept(false), false)
            }
            Way::Link(_) => {
                self.access_go(spot)?;
                self.help_key(help::Key::Follow)
            }
            Way::Choice(n) => self.overlay_press(Over::Choice(*n as u8), 1),
            Way::Found(i) => {
                let used = self.browser.focus == browser::RESULTS && self.browser.at == *i;
                self.access_go(spot)?;
                match used {
                    true => self.browser_use(false),
                    false => Ok(()),
                }
            }
            Way::Value(k, i) => {
                self.access_go(spot)?;
                self.browser_value(*k, *i)
            }
            Way::Module(_, at) => {
                self.access_go(spot)?;
                match at {
                    patch::At::Body => Ok(()),
                    _ => self.patch_key(patch::Key::Enter, false),
                }
            }
            // What it says can be changed.
            Way::Mark(_) => {
                self.access_go(spot)?;
                self.patch_key(patch::Key::Enter, false)
            }
            Way::Folder(id) => {
                let here = self.arrange.folder == Some(*id);
                self.access_go(spot)?;
                match here {
                    true => self.fold_toggle(*id),
                    false => Ok(()),
                }
            }
            Way::Step(..) => {
                self.access_go(spot)?;
                self.rows_toggle()
            }
            Way::Stretch(id) => self.stretch_step(id, 1),
            Way::Search | Way::Start(_) | Way::Stock(_) | Way::Inside(_) | Way::Item(_) => {
                self.front_press(&spot.way)
            }
            Way::None
            | Way::Track(_)
            | Way::Clip(..)
            | Way::Block(_)
            | Way::Note(_)
            | Way::Event(_)
            | Way::Text
            | Way::Input(_)
            | Way::Shape(_)
            | Way::Tint(_)
            | Way::Cycle(_)
            | Way::Point(..)
            | Way::Marker(_)
            | Way::Zone(..)
            | Way::Cut(_)
            | Way::Slice(..)
            | Way::Band(..)
            | Way::Wire(_) => self.access_go(spot),
            // To its other end, and there is the way back.
            Way::Cable(..) => {
                self.access_go(spot)?;
                self.patch_key(patch::Key::Follow, false)
            }
            Way::Mill(face, _) => {
                self.access_go(spot)?;
                match face {
                    tables::Face::Tables => self.tables_key(tables::Key::Use),
                    _ => Ok(()),
                }
            }
        }
    }
    /// A click in the middle of it, with the left or the right button.
    fn access_click(&mut self, spot: &Spot, a: Action, other: bool) -> Result<()> {
        let at = self.shown_middle((spot.window, spot.pane), a);
        let (x, y) = at.context("It is out of view, or something lies over it")?;
        if other {
            return self.window_secondary(x, y);
        }
        let done = self.window_press(x, y);
        done.and(self.window_release())
    }

    // ------------------------------------------------------- up, down, to

    fn access_step(&mut self, spot: &Spot, d: i32) -> Result<()> {
        match &spot.way {
            Way::Tool(..) => {
                let i = self.access_tool(&spot.way)?;
                self.focus_panel();
                self.adjust(i, d)
            }
            Way::Mill(face, _) if *face != tables::Face::Tables => {
                self.access_go(spot)?;
                self.tables_key(tables::Key::Up(d, false))
            }
            Way::Module(_, at) => {
                self.access_go(spot)?;
                ensure!(*at != patch::At::Body, "This has no value");
                self.patch_key(patch::Key::Adjust(d, false), false)
            }
            Way::Hit(a) => match *a {
                Action::Inspect(inspector::Part::Row(_)) => {
                    self.access_go(spot)?;
                    self.inspect_adjust(d, false)
                }
                Action::Inspect(inspector::Part::Dial(k, dial)) => {
                    self.access_go(spot)?;
                    self.spread_click(k, dial, d)
                }
                Action::Patch(patch::Part::Setting(k)) => {
                    self.focus_panel();
                    self.patch_key(patch::Key::Set(k, d), false)
                }
                Action::Patch(patch::Part::Macro(_)) => {
                    self.access_go(spot)?;
                    self.patch_key(patch::Key::Adjust(d, false), false)
                }
                Auto(part) => {
                    self.focus_panel();
                    self.curve_part(part, d)
                }
                a if self.spot_step(a, d)? => Ok(()),
                a if self.access_strip(a)? => self.mixer_do(mixer::Key::Turn(d)),
                Master => {
                    let now = 20. * f64::from(self.now.session.master).max(1e-5).xlog10();
                    self.access_master(now.max(QUIET) + f64::from(d))
                }
                a => match self.parameter(a) {
                    Some((owner, p)) => {
                        let (n, _) = self.gauge(owner, &p).context("This has no value")?;
                        let to = (n.now + n.step * f64::from(d)).clamp(n.low, n.high);
                        self.access_turn(a, owner, p, to)
                    }
                    None => self.access_click(spot, a, d < 0),
                },
            },
            Way::Step(..) => {
                self.access_go(spot)?;
                self.rows_nudge(d, false)
            }
            Way::Stretch(id) => self.stretch_step(id, d),
            Way::Tint(_) => {
                self.access_go(spot)?;
                self.color_key(colors::Key::Turn(d))
            }
            Way::Item(_) => self.front_step(&spot.way, d),
            Way::Shape(_) => {
                self.access_go(spot)?;
                self.curves_key(curves::Key::Up(d, false))
            }
            way if self.picture_step(way, d)? => Ok(()),
            _ => bail!("This has no value"),
        }
    }
    fn access_set(&mut self, spot: &Spot, v: f64) -> Result<()> {
        const NO: &str = "This cannot be set to a number. Step it up or down";
        ensure!(v.is_finite(), "This is no number");
        if let Way::Hit(Master | Strip(mixer::Part::Master)) = spot.way {
            return self.access_master(v);
        }
        if let Way::Tint(row) = spot.way {
            self.desk.mixing.as_mut().context(GONE)?.set(row, v as f32);
            return Ok(());
        }
        let (a, of) = match &spot.way {
            Way::Tool(..) => {
                let i = self.access_tool(&spot.way)?;
                self.panel.focus = Some(i);
                (Tool(i), self.parameter(Tool(i)))
            }
            Way::Hit(a) => {
                let of = self.parameter(*a);
                if of.is_some() && self.mixer_ready() {
                    self.access_strip(*a)?;
                }
                (*a, of)
            }
            Way::Module(id, at) => {
                self.access_go(spot)?;
                let patch::At::Knob(i) = at else { bail!(NO) };
                let a = Action::Patch(patch::Part::Canvas);
                (a, self.patch_address(*id, *i))
            }
            _ => bail!(NO),
        };
        let (owner, p) = of.context(NO)?;
        self.access_turn(a, owner, p, v)
    }
    /// The master fader in decibels, as one step to undo.
    fn access_master(&mut self, db: f64) -> Result<()> {
        let level = match db <= QUIET {
            true => 0.,
            false => 10f64.xpowf(db / 20.),
        };
        self.midi.gesture = None;
        self.midi_master(level as f32)?;
        self.midi.gesture = None;
        Ok(())
    }
    /// Set something that can be automated, unless its own control would
    /// refuse. It is one undo step.
    fn access_turn(&mut self, a: Action, owner: Owner, p: Param, v: f64) -> Result<()> {
        let taking = self.capturing() || self.recording() || self.midi_recording();
        let hand = self.strand_writes(owner);
        let strip = matches!(p, Param::Volume | Param::Balance | Param::Mute);
        let free = match a {
            Tool(i) => match self.tab {
                Tab::Tools(page) => {
                    matches!(page, 4 | 7) || self.engine_control(page, i) || self.armed()
                }
                _ => false,
            },
            _ => strip || hand,
        };
        ensure!(
            !self.live.running || free,
            "Stop the performance before editing"
        );
        ensure!(
            !taking || self.writes_beside_takes(a),
            "Stop recording first"
        );
        let info = auto::info(&self.now.session, owner, &p).context(GONE)?;
        if let Some(why) = auto::fixed(&self.now.session, owner, &p) {
            bail!("{why}");
        }
        let v = info.scale.norm(v);
        self.midi.moved = None;
        self.param_moved(owner, p, v)?;
        self.midi.moved = None;
        Ok(())
    }

    // ------------------------------------------------------------------ text

    /// Take back what is there, letter by letter, and type the other text.
    fn access_write(&mut self, spot: &Spot, old: &str, new: &str) -> Result<()> {
        self.access_go(spot)?;
        ensure!(self.typing(), "The keys are not in this field");
        if let Some(w) = &mut self.desk.comment {
            // Its cursor can be anywhere.
            w.go(comment::Go::Whole(1), false);
        }
        let back = keymap::Chord::parse("Backspace").context("No such key")?;
        for _ in old.chars() {
            self.window_key(back, false)?;
        }
        self.type_text(new)
    }
}
fn with(spot: &Spot, way: Way) -> Spot {
    Spot { way, ..*spot }
}
/// Nothing that wants an answer first lies over this node: in the window with
/// the keys, which is `keys`, or in its own.
fn clear(t: &Tree, i: usize, keys: Id, beside: &[Id]) -> bool {
    let frame = |mut i: usize| {
        while i != 0 && t.nodes[i].parent != 0 {
            i = t.nodes[i].parent;
        }
        t.nodes[i].id
    };
    let last = |of: Id| {
        let modal = |i: &usize| t.nodes[*i].state.has(State::MODAL) && frame(*i) == of;
        (0..t.nodes.len()).rev().find(modal)
    };
    let Some(top) = last(keys).or_else(|| last(frame(i))) else {
        return true;
    };
    let mut at = i;
    while at != 0 && at != top {
        if beside.contains(&t.nodes[at].id) {
            return true;
        }
        at = t.nodes[at].parent;
    }
    at == top
}

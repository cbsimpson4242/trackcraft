// SPDX-License-Identifier: GPL-3.0-or-later
//! A small form over the workspace: texts, switches and choices, and a button
//! that uses them. What it is for decides what happens then. It is worked like
//! a list, so Up and Down go through it. Drawn by `workspace/dialog.rs`.
use super::{commands::Step, wires::welcome::Stage, *};
use crate::bridge::Spot;

/// What a form is for.
#[derive(Clone, Debug, PartialEq)]
pub enum Purpose {
    /// Keep the project as a template.
    Template,
    /// Name, text and tags of a template.
    About(PathBuf),
    /// Add a track, a folder or a bus.
    NewTrack,
    /// Let new ones of a kind begin like this one.
    Usual(session::catalog::usual::Kind, newtracks::Source),
    /// Bring buses of another project along, or leave them out.
    Bring,
    /// Names of exported files. The ready-made ones that were chosen last.
    Names(usize),
    /// What exported files say about themselves.
    Tags,
    /// A step of the way in, or that step alone.
    Welcome(Stage, bool),
    /// An output that was named at the start is not there.
    Absent,
}
impl Purpose {
    /// The help topic about it.
    pub fn topic(&self) -> &'static str {
        match self {
            Self::Template | Self::About(_) => "page.templates",
            Self::NewTrack | Self::Usual(..) => "page.new-tracks",
            Self::Bring => "page.project-inside",
            Self::Names(_) | Self::Tags => "guide.export-files",
            Self::Welcome(Stage::Tone, _) => "guide.test-tone",
            Self::Welcome(..) => "guide.first-steps",
            Self::Absent => "page.audio-device",
        }
    }
    /// Its items are controls of the pages themselves, so whatever is pressed
    /// takes effect at once and the form stays.
    pub fn live(&self) -> bool {
        matches!(self, Self::Welcome(..) | Self::Absent)
    }
}
/// What a press on a control of a page does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    /// Lists what it can be.
    Choose,
    Flip(bool),
    Do,
}
/// A control of a page, shown in a form.
#[derive(Clone, Debug, PartialEq)]
pub struct Live {
    pub value: String,
    pub press: Press,
    /// Levels that it shows beside it, by name.
    pub levels: Vec<(&'static str, f32)>,
}
pub enum Field {
    Text {
        text: String,
        /// Shown while there is no text.
        hint: &'static str,
        limit: usize,
        /// Suggested text. Typing replaces it.
        fresh: bool,
    },
    Switch(bool),
    Pick {
        choices: Vec<String>,
        at: usize,
    },
    Live(Live),
}
pub struct Item {
    pub label: String,
    /// What it means, in a few words.
    pub about: &'static str,
    pub field: Field,
}
impl Item {
    pub fn text(label: &str, text: String, hint: &'static str, limit: usize) -> Self {
        Self {
            label: label.into(),
            about: "",
            field: Field::Text {
                fresh: !text.is_empty(),
                text,
                hint,
                limit,
            },
        }
    }
    pub fn switch(label: &str, on: bool, about: &'static str) -> Self {
        Self {
            label: label.into(),
            about,
            field: Field::Switch(on),
        }
    }
    pub fn pick(label: &str, choices: Vec<String>, at: usize, about: &'static str) -> Self {
        Self {
            label: label.into(),
            about,
            field: Field::Pick { choices, at },
        }
    }
    pub fn live(label: &str, value: impl Into<String>, press: Press, about: &'static str) -> Self {
        Self {
            label: label.into(),
            about,
            field: Field::Live(Live {
                value: value.into(),
                press,
                levels: vec![],
            }),
        }
    }
    pub fn metered(mut self, all: Vec<(&'static str, f32)>) -> Self {
        if let Field::Live(l) = &mut self.field {
            l.levels = all;
        }
        self
    }
}
/// What a button below the items does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Back,
    Use,
    Close,
}
pub struct Dialog {
    pub purpose: Purpose,
    pub title: String,
    pub lines: Vec<String>,
    pub items: Vec<Item>,
    /// What comes of it, below the items, and whether that is in the way.
    pub shows: Vec<(String, bool)>,
    /// What was found, in sentences below the items, and whether something
    /// should be done about it.
    pub finds: Vec<(String, bool)>,
    /// Where a step is among others.
    pub step: String,
    pub action: &'static str,
    /// A button that goes back to the step before.
    pub back: Option<&'static str>,
    pub cancel: &'static str,
    /// The item with the keys. After them come the buttons.
    pub at: usize,
    /// Why it was not done, or what it would replace.
    pub note: String,
    /// The user has read what it would replace.
    pub sure: bool,
}
impl Dialog {
    pub fn new(purpose: Purpose, title: &str, items: Vec<Item>, action: &'static str) -> Self {
        Self {
            purpose,
            title: title.into(),
            lines: vec![],
            items,
            shows: vec![],
            finds: vec![],
            step: String::new(),
            action,
            back: None,
            cancel: "Cancel",
            at: 0,
            note: String::new(),
            sure: false,
        }
    }
    /// The buttons below the items, in the order in which they stand.
    pub fn buttons(&self) -> Vec<(Button, &'static str)> {
        let back = self.back.map(|b| (Button::Back, b));
        let goes = (!self.action.is_empty()).then_some((Button::Use, self.action));
        let rest = [(Button::Close, self.cancel)];
        back.into_iter().chain(goes).chain(rest).collect()
    }
    pub(super) fn button(&self, n: usize) -> Option<Button> {
        self.buttons().get(n).map(|b| b.0)
    }
    /// The place of a button among everything that the keys go through.
    pub fn place(&self, which: Button) -> usize {
        let all = self.buttons();
        self.items.len() + all.iter().position(|b| b.0 == which).unwrap_or(all.len() - 1)
    }
    pub fn told(mut self, lines: Vec<String>) -> Self {
        self.lines = lines;
        self
    }
    /// The text of an item, without spaces around it.
    pub fn said(&self, n: usize) -> &str {
        match self.items.get(n).map(|i| &i.field) {
            Some(Field::Text { text, .. }) => text.trim(),
            _ => "",
        }
    }
    pub fn on(&self, n: usize) -> bool {
        matches!(
            self.items.get(n).map(|i| &i.field),
            Some(Field::Switch(true))
        )
    }
    pub fn picked(&self, n: usize) -> usize {
        match self.items.get(n).map(|i| &i.field) {
            Some(Field::Pick { at, .. }) => *at,
            _ => 0,
        }
    }
    fn turn(&mut self, d: i32) -> Result<()> {
        match self.items.get_mut(self.at).map(|i| &mut i.field) {
            Some(Field::Switch(on)) => *on ^= true,
            Some(Field::Pick { choices, at }) => {
                *at = choices::pick(*at, d, choices.len(), |i| choices[i].as_str())?;
            }
            Some(Field::Text { fresh, .. }) => {
                *fresh = false;
                return Ok(());
            }
            // The program does what these are for.
            Some(Field::Live(_)) => return Ok(()),
            None => {
                let (n, all) = (self.items.len(), self.buttons().len() as i32);
                let next = (self.at - n) as i32 + d.signum();
                self.at = n + next.rem_euclid(all) as usize;
                return Ok(());
            }
        }
        self.changed();
        Ok(())
    }
    /// A warning was about something else.
    fn changed(&mut self) {
        self.sure = false;
        self.note.clear();
    }
}

impl Studio {
    pub(super) fn dialog(&mut self, dialog: Dialog) {
        self.desk.palette = None;
        self.desk.editor = None;
        self.desk.entry = None;
        self.desk.dialog = Some(dialog);
    }
    pub(super) fn dialog_type(&mut self, new: &str) {
        let Some(f) = &mut self.desk.dialog else {
            return;
        };
        let Some(Item {
            field: Field::Text {
                text, limit, fresh, ..
            },
            ..
        }) = f.items.get_mut(f.at)
        else {
            if new == " " && f.at < f.items.len() {
                if let Err(e) = self.dialog_hand() {
                    self.status = format!("{e:#}");
                }
            }
            return;
        };
        let new: String = new.chars().filter(|c| !c.is_control()).collect();
        if new.is_empty() {
            return;
        }
        if std::mem::take(fresh) {
            text.clear();
        }
        let room = limit.saturating_sub(text.chars().count());
        text.extend(new.chars().take(room));
        f.changed();
        self.dialog_live();
    }
    /// The item with the keys is used as a click does.
    fn dialog_hand(&mut self) -> Result<()> {
        let hand = choices::Hand::Keys;
        self.by_hand(hand, |a| a.by_choice(|a| a.dialog_turn(1)))
    }
    /// The next choice of the item with the keys, or the other state.
    fn dialog_turn(&mut self, d: i32) -> Result<()> {
        if let Some(f) = &self.desk.dialog {
            let at = f.at;
            if let Some(Field::Live(l)) = f.items.get(at).map(|i| &i.field) {
                let does = l.press == Press::Do;
                // A button is pressed, and has no other side.
                let done = match does && d < 0 {
                    true => Ok(()),
                    false => self.welcome_turn(at, d),
                };
                self.dialog_live();
                return done;
            }
        }
        if let Some(f) = &mut self.desk.dialog {
            f.turn(d)?;
            self.dialog_live();
        }
        Ok(())
    }
    pub(super) fn dialog_step(&mut self, step: Step) -> Result<()> {
        let Some(f) = &mut self.desk.dialog else {
            return Ok(());
        };
        let count = f.items.len() + f.buttons().len();
        let button = f.at.checked_sub(f.items.len()).and_then(|n| f.button(n));
        match step {
            Step::Move(d) | Step::Focus(d) => {
                f.at = (f.at as i32 + d).rem_euclid(count as i32) as usize
            }
            Step::First => f.at = 0,
            Step::Last => f.at = f.place(Button::Use),
            Step::Across(d) if button.is_none() => return self.dialog_turn(d),
            Step::Across(d) => f.turn(d)?,
            Step::Erase | Step::Wipe => {
                if let Some(Item {
                    field: Field::Text { text, fresh, .. },
                    ..
                }) = f.items.get_mut(f.at)
                {
                    *fresh = false;
                    match step {
                        Step::Wipe => text.clear(),
                        _ => {
                            text.pop();
                        }
                    }
                    f.changed();
                }
            }
            Step::Accept if button == Some(Button::Close) => return self.dialog_step(Step::Close),
            Step::Accept if button == Some(Button::Back) => return self.welcome_go(-1),
            Step::Accept if button.is_none() && f.purpose.live() => return self.dialog_hand(),
            Step::Accept => return self.dialog_use(),
            Step::Close if f.purpose.live() => return self.welcome_leave(),
            Step::Close => {
                self.desk.dialog = None;
                self.status = "Cancelled".into();
            }
            _ => {}
        }
        self.dialog_live();
        Ok(())
    }
    pub(super) fn dialog_press(&mut self, spot: Spot, d: i32) -> Result<()> {
        let Some(f) = &mut self.desk.dialog else {
            return Ok(());
        };
        match spot {
            Spot::Row(n) if (n as usize) < f.items.len() => {
                let again = std::mem::replace(&mut f.at, n as usize) == f.at;
                let text = matches!(f.items[f.at].field, Field::Text { .. });
                if !text || again {
                    return self.by_choice(move |a| a.dialog_turn(d));
                }
                self.dialog_live();
                Ok(())
            }
            // What is meant to be read is not closed by a click beside it.
            Spot::Backdrop if f.purpose.live() => Ok(()),
            Spot::Choice(n) if d > 0 => match f.button(n.into()) {
                Some(Button::Use) => self.dialog_use(),
                Some(Button::Back) => self.welcome_go(-1),
                _ => self.dialog_step(Step::Close),
            },
            Spot::Backdrop if d > 0 => self.dialog_step(Step::Close),
            _ => Ok(()),
        }
    }
    /// Show what would come of it as it is now.
    pub(super) fn dialog_live(&mut self) {
        let Some(mut f) = self.desk.dialog.take() else {
            return;
        };
        match f.purpose {
            Purpose::Names(_) => self.names_live(&mut f),
            Purpose::Tags => self.tags_live(&mut f),
            Purpose::Welcome(..) | Purpose::Absent => self.welcome_live(&mut f),
            _ => {}
        }
        self.desk.dialog = Some(f);
    }
    /// Do what it is for. If that fails it stays for another try.
    fn dialog_use(&mut self) -> Result<()> {
        if self.desk.dialog.as_ref().is_some_and(|f| f.purpose.live()) {
            return self.welcome_go(1);
        }
        let Some(mut f) = self.desk.dialog.take() else {
            return Ok(());
        };
        let done = match f.purpose.clone() {
            Purpose::Template => self.template_done(&mut f),
            Purpose::About(path) => self.template_told(&path, &mut f),
            Purpose::NewTrack => self.new_done(&f),
            Purpose::Usual(kind, source) => self.usual_done(kind, source, &f),
            Purpose::Bring => self.inside_done(&f),
            Purpose::Names(_) => self.names_done(&f),
            Purpose::Tags => self.tags_done(&f),
            Purpose::Welcome(..) | Purpose::Absent => Ok(true),
        };
        match done {
            Ok(true) => Ok(()),
            // It has a question first.
            Ok(false) => {
                self.desk.dialog = Some(f);
                Ok(())
            }
            Err(e) => {
                f.note = format!("{e:#}");
                self.desk.dialog = Some(f);
                Err(e)
            }
        }
    }
}

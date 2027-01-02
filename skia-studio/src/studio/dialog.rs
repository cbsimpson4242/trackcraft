// SPDX-License-Identifier: GPL-3.0-or-later
//! A small form over the workspace: texts, switches and choices, and a button
//! that uses them. What it is for decides what happens then. It is worked like
//! a list, so Up and Down go through it. Drawn by `workspace/dialog.rs`.
use super::{commands::Step, *};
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
}
impl Purpose {
    /// The help topic about it.
    pub fn topic(&self) -> &'static str {
        match self {
            Self::Template | Self::About(_) => "page.templates",
            Self::NewTrack | Self::Usual(..) => "page.new-tracks",
            Self::Bring => "page.project-inside",
            Self::Names(_) | Self::Tags => "guide.export-files",
        }
    }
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
}
pub struct Dialog {
    pub purpose: Purpose,
    pub title: String,
    pub lines: Vec<String>,
    pub items: Vec<Item>,
    /// What comes of it, below the items, and whether that is in the way.
    pub shows: Vec<(String, bool)>,
    pub action: &'static str,
    /// The item with the keys. After them come the button and Cancel.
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
            action,
            at: 0,
            note: String::new(),
            sure: false,
        }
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
            None => {
                let n = self.items.len();
                self.at = n + (self.at - n + 1) % 2;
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
                let hand = choices::Hand::Keys;
                let done = self.by_hand(hand, |a| a.by_choice(|a| a.dialog_turn(1)));
                if let Err(e) = done {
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
    /// The next choice of the item with the keys, or the other state.
    fn dialog_turn(&mut self, d: i32) -> Result<()> {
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
        let count = f.items.len() + 2;
        match step {
            Step::Move(d) | Step::Focus(d) => {
                f.at = (f.at as i32 + d).rem_euclid(count as i32) as usize
            }
            Step::First => f.at = 0,
            Step::Last => f.at = count - 2,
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
            Step::Accept if f.at + 1 == count => return self.dialog_step(Step::Close),
            Step::Accept => return self.dialog_use(),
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
            Spot::Choice(0) if d > 0 => self.dialog_use(),
            Spot::Choice(_) | Spot::Backdrop if d > 0 => self.dialog_step(Step::Close),
            _ => Ok(()),
        }
    }
    /// Show what would come of it as it is now.
    fn dialog_live(&mut self) {
        let Some(mut f) = self.desk.dialog.take() else {
            return;
        };
        match f.purpose {
            Purpose::Names(_) => self.names_live(&mut f),
            Purpose::Tags => self.tags_live(&mut f),
            _ => {}
        }
        self.desk.dialog = Some(f);
    }
    /// Do what it is for. If that fails it stays for another try.
    fn dialog_use(&mut self) -> Result<()> {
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

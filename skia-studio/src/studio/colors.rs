// SPDX-License-Identifier: GPL-3.0-or-later
//! The window for a colour of one's own: hue, lightness and strength beside the
//! fixed colours, for tracks, folders, clips, slots, scenes and markers. What is
//! chosen there is worked out in `session/colors.rs`, and a theme shows it so
//! that it can be seen on its ground (`theme::seen`).
use super::{comment::About, *};
use session::colors::{self, Shade, NAMES};

/// The colour that a control goes to, of so many fixed ones. A hand gets all of
/// them in a list by their names, and behind them the one of its own that is
/// there now. `none` says what the first one is where that is not "Automatic".
pub(super) fn chosen(now: u32, d: i32, most: u8, none: Option<&str>) -> Result<u32> {
    let fixed = usize::from(most) + 1;
    let own = colors::rgb(now).is_some();
    let choice = |i: usize| if i == fixed { now } else { i as u32 };
    let row = |i: usize| match none {
        Some(name) if i == 0 => choices::Row::new(name),
        _ => choices::Row::new(colors::name(choice(i))).hue(choice(i)),
    };
    let at = if own { fixed } else { now as usize };
    let step = || Ok(colors::turn(now, d, most) as usize);
    Ok(choice(choices::choose(Some(at), fixed + usize::from(own), row, step)?))
}

/// What gets the colour.
#[derive(Clone, Debug, PartialEq)]
pub enum Of {
    Tracks(Vec<usize>, Vec<u16>),
    Clips(Vec<(usize, usize)>),
    Slot(usize, usize),
    Scene(usize),
    /// A marker, by its frame.
    Marker(u64),
}
/// How many fixed colours there are beside the automatic one.
pub const FIXED: usize = NAMES.len();
/// How far the keys for coarse steps go.
pub(super) const COARSE: i32 = 10;
/// The rows that the keys go through.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Row {
    #[default]
    Hue,
    Light,
    Strength,
    Fixed,
}
impl Row {
    pub const ALL: [Self; 4] = [Self::Hue, Self::Light, Self::Strength, Self::Fixed];
    pub fn name(self) -> &'static str {
        ["Hue", "Lightness", "Strength", "Fixed colors"][self as usize]
    }
    pub(super) fn about(self) -> &'static str {
        match self {
            Self::Hue => "A place on the circle of colors: red at 0, green at 120, blue at 240 degrees",
            Self::Light => "From black at 0 to white at 100 percent",
            Self::Strength => "From grey at 0 to the full color at 100 percent",
            Self::Fixed => "The colors that come with the program",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// Hue from left to right, and lightness from below.
    Field,
    Bar,
    Less(Row),
    More(Row),
    /// The colour by itself, and then the fixed ones.
    Fixed(u8),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Row(i32),
    Turn(i32),
    Keep,
    Cancel,
}
/// A colour that is being chosen.
#[derive(Clone, Debug)]
pub struct Mixing {
    pub title: String,
    of: Of,
    /// The state of the project that it was opened in.
    id: u64,
    was: u32,
    pub choice: u32,
    pub shade: Shade,
    pub row: Row,
    /// What the choice "Automatic" comes to.
    pub plain: u32,
    held: Option<Part>,
}
impl Mixing {
    fn take(&mut self, choice: u32) {
        self.choice = choice;
        let rgb = match choice {
            0 => self.plain,
            c => session::interchange::hue_rgb(c, 0),
        };
        self.shade = Shade::of(rgb);
    }
    fn mix(&mut self, change: impl FnOnce(&mut Shade)) {
        change(&mut self.shade);
        self.choice = colors::own(self.shade.rgb());
    }
    /// A row by its number. The fixed colours have none.
    pub(super) fn set(&mut self, row: Row, to: f32) {
        self.row = row;
        match row {
            Row::Hue => self.mix(|s| s.hue = to.round().rem_euclid(360.)),
            Row::Light => self.mix(|s| s.light = to.round().clamp(0., 100.)),
            Row::Strength => self.mix(|s| s.strength = to.round().clamp(0., 100.)),
            Row::Fixed => {}
        }
    }
    /// A row by so many steps.
    fn turn(&mut self, row: Row, by: i32) {
        let by = by as f32;
        let now = self.shade;
        match row {
            Row::Hue => self.set(row, now.hue.round() + by),
            Row::Light => self.set(row, now.light.round() + by),
            Row::Strength => self.set(row, now.strength.round() + by),
            Row::Fixed => {
                let by = (by as i32).signum();
                self.take(colors::turn(self.choice, by, NAMES.len() as u8));
            }
        }
    }
    pub(super) fn number(&self, row: Row) -> f32 {
        let s = self.shade;
        [s.hue, s.light, s.strength, self.choice as f32][row as usize].round()
    }
    /// The colour in words.
    pub fn says(&self) -> String {
        colors::name(self.choice)
    }
    pub fn value(&self, row: Row) -> String {
        let [hue, strength, light] = self.shade.numbers();
        match row {
            Row::Hue => format!("{hue}\u{b0}"),
            Row::Light => format!("{light}%"),
            Row::Strength => format!("{strength}%"),
            Row::Fixed => colors::name(self.choice),
        }
    }
}

const NOTHING: &str = "Select a track, folder, clip, scene or marker first";

impl Studio {
    /// The window for colours is open, and nothing lies over it.
    pub fn tinting(&self) -> bool {
        self.desk.mixing.is_some()
    }
    fn color_about(&self, about: About) -> Option<Of> {
        let s = &self.now.session;
        Some(match about {
            About::Tracks(_) => {
                let (tracks, folders) = self.chosen();
                Of::Tracks(tracks, folders)
            }
            About::Bus(bus) => {
                let here = match (bus, self.focus_row()) {
                    (0, session::folders::Row::Folder(k)) => s.folders.get(k),
                    (0, _) => None,
                    _ => s.folders.iter().find(|f| f.bus == bus),
                };
                Of::Tracks(vec![], vec![here?.id])
            }
            About::Clips(all) if !all.is_empty() => Of::Clips(all),
            About::Slot(i, j) => Of::Slot(i, j),
            About::Scene(j) => Of::Scene(j),
            About::Marker(at) => Of::Marker(at),
            About::Clips(_) | About::Project => return None,
        })
    }
    pub(super) fn color_here(&self) -> Option<Of> {
        self.color_about(self.comment_here())
    }
    /// The slot or the scene with the focus in the launcher.
    pub(super) fn color_cell(&self) -> Option<Of> {
        let (i, j) = (self.grid_number(), self.live.slot);
        Some(match self.live.head && self.cue_on().is_none() {
            true => Of::Scene(j),
            false => Of::Slot(i, j),
        })
    }
    /// What a section of the inspector is about.
    pub(super) fn color_in(&self, section: &str) -> Option<Of> {
        self.color_about(self.comment_in(section))
    }
    pub(super) fn color_marker(&self) -> Option<Of> {
        self.color_about(self.marker_here()?)
    }
    /// The choice of it, and what it looks like without one.
    pub(super) fn color_of(&self, of: &Of) -> Option<(u32, u32)> {
        let s = &self.now.session;
        let track = |i: usize| {
            let t = s.tracks.get(i)?;
            Some(session::interchange::hue_rgb(t.lane.look.color, i))
        };
        Some(match of {
            Of::Tracks(tracks, folders) => match (folders.first(), tracks.first()) {
                (Some(id), _) => (s.folder(*id)?.look.color, crate::workspace::folder_plain()),
                (_, Some(i)) => {
                    let own = s.tracks.get(*i)?.lane.look.color;
                    (own, session::interchange::hue_rgb(0, *i))
                }
                _ => return None,
            },
            Of::Clips(all) => {
                let (i, j) = *all.first()?;
                (s.tracks.get(i)?.lane.clips.get(j)?.cue().color, track(i)?)
            }
            Of::Slot(i, j) => match self.sweep_at(*i, *j) {
                Some((_, x)) => (x.cue().color, track(*i).unwrap_or(crate::workspace::folder_plain())),
                None => (s.tracks.get(*i)?.lane.slot(*j)?.cue().color, track(*i)?),
            },
            Of::Scene(j) if *j >= s.scene_count() => return None,
            Of::Scene(j) => (s.launcher.scenes.get(*j).map_or(0, |x| x.color), track(0).unwrap_or(0)),
            Of::Marker(at) => {
                let f = s.cues.iter().find(|f| f.frame == *at)?;
                (f.color, crate::workspace::marker_plain())
            }
        })
    }
    fn color_title(&self, of: &Of) -> String {
        let s = &self.now.session;
        let named = |what: &str, name: &str| match name.trim() {
            "" => format!("Color of this {what}"),
            n => format!("Color of the {what} {n:?}"),
        };
        match of {
            Of::Tracks(t, f) => match (&t[..], &f[..]) {
                ([i], []) => named("track", s.tracks.get(*i).map_or("", |t| &t.lane.name)),
                ([], [id]) => named("folder", s.folder(*id).map_or("", |f| &f.name)),
                (t, []) => format!("Color of {} tracks", t.len()),
                ([], f) => format!("Color of {} folders", f.len()),
                (t, f) => format!("Color of {} tracks and folders", t.len() + f.len()),
            },
            Of::Clips(all) => match all[..] {
                [(i, j)] => {
                    let clip = s.tracks.get(i).and_then(|t| t.lane.clips.get(j));
                    named("clip", clip.map_or("", |c| &c.cue().name))
                }
                _ => format!("Color of {} clips", all.len()),
            },
            Of::Slot(i, j) => named("slot", &self.slot_name(*i, *j)),
            Of::Scene(j) => format!("Color of scene {}", j + 1),
            Of::Marker(at) => {
                let f = s.cues.iter().find(|f| f.frame == *at);
                named("marker", f.map_or("", |f| &f.name))
            }
        }
    }
    /// Why no colour can be chosen for it now.
    pub(super) fn color_refusal(&self, of: Option<&Of>) -> Option<&'static str> {
        if self.capturing() {
            return Some(commands::TAKING);
        }
        let Some(of) = of else { return Some(NOTHING) };
        if self.live.running && !matches!(of, Of::Slot(..) | Of::Scene(_)) {
            return Some(commands::LIVE);
        }
        match (self.color_of(of), of) {
            (None, Of::Slot(..)) => Some("This slot is empty"),
            (None, _) => Some(NOTHING),
            _ => None,
        }
    }
    pub(super) fn color_open(&mut self, of: Option<Of>) -> Result<()> {
        if let Some(why) = self.color_refusal(of.as_ref()) {
            anyhow::bail!(why);
        }
        let of = of.context(NOTHING)?;
        let (was, plain) = self.color_of(&of).context(NOTHING)?;
        self.release()?;
        self.hover = None;
        let mut m = Mixing {
            title: self.color_title(&of),
            of,
            id: self.now.id,
            was,
            choice: was,
            shade: Shade::default(),
            row: Row::Hue,
            plain,
            held: None,
        };
        m.take(was);
        self.desk.mixing = Some(m);
        Ok(())
    }
    pub(super) fn color_set(&mut self, of: &Of, color: u32) -> Result<()> {
        let gone = "It is gone";
        match of.clone() {
            Of::Slot(i, j) => self.slot_cue("Clip color", i, j, |c| c.color = color),
            Of::Scene(j) => self.grid_change("Scene color", |s| {
                s.scenes_mut().get_mut(j).context(gone)?.color = color;
                Ok(())
            }),
            Of::Tracks(tracks, folders) => self.arrange_mark("Track color", |s| {
                for i in tracks {
                    s.tracks.get_mut(i).context(gone)?.lane.look.color = color;
                }
                for id in folders {
                    s.folder_mut(id).context(gone)?.look.color = color;
                }
                Ok(())
            }),
            Of::Clips(all) => self.arrange_mark("Clip color", |s| {
                for (i, j) in all {
                    let t = s.tracks.get_mut(i).context(gone)?;
                    t.lane.clips.get_mut(j).context(gone)?.set_cue(|c| c.color = color);
                }
                Ok(())
            }),
            Of::Marker(at) => self.arrange_mark("Marker color", |s| {
                let f = s.cues.iter_mut().find(|f| f.frame == at);
                f.context(gone)?.color = color;
                Ok(())
            }),
        }
    }

    /// The next choice for a row of the inspector, by steps or as it is typed.
    pub(super) fn color_turned(now: u32, change: &inspector::Change, most: u8) -> Result<u32> {
        match change {
            inspector::Change::Set(t) => colors::parse(t, most),
            inspector::Change::Add(_) => anyhow::bail!("Type a color by its name or as #3FAE9F"),
            inspector::Change::Step(d, _) => chosen(now, *d, most, None),
        }
    }
    /// The window for what a row of the inspector is about.
    pub(super) fn color_row(&mut self, k: usize) -> Result<()> {
        let r = self.inspector.rows.get(k).context(NOTHING)?;
        let of = self.color_in(r.section);
        self.color_open(of)
    }
    /// What the answers below the window do.
    pub(super) fn color_answer(&mut self, n: u8) -> Result<()> {
        self.color_key(if n == 0 { Key::Keep } else { Key::Cancel })
    }

    // --------------------------------------------------------------- input

    pub(super) fn color_key(&mut self, key: Key) -> Result<()> {
        let Some(m) = &mut self.desk.mixing else {
            return Ok(());
        };
        match key {
            Key::Row(d) => {
                let all = Row::ALL.len() as i32;
                m.row = Row::ALL[(m.row as i32 + d).rem_euclid(all) as usize];
            }
            Key::Turn(by) => m.turn(m.row, by),
            Key::Cancel => {
                self.desk.mixing = None;
                self.status = "Cancelled".into();
            }
            Key::Keep => {
                let m = m.clone();
                // Other windows go on meanwhile, and something else may be there.
                let same = m.id == self.now.id
                    || self.color_title(&m.of) == m.title
                        && self.color_of(&m.of).is_some_and(|c| c.0 == m.was);
                ensure!(same, "The project was changed in another window. Press Esc");
                if m.choice != m.was {
                    self.color_set(&m.of, m.choice)?;
                }
                self.desk.mixing = None;
                self.status = format!("{}   •   {}", m.title, colors::name(m.choice));
            }
        }
        Ok(())
    }
    pub(super) fn color_press(&mut self, part: Part, x: f32, y: f32) -> Result<()> {
        let Some(m) = &mut self.desk.mixing else {
            return Ok(());
        };
        match part {
            Part::Field | Part::Bar => {
                m.held = Some(part);
                m.row = if part == Part::Bar { Row::Strength } else { Row::Hue };
                self.color_motion(x, y);
            }
            Part::Less(row) | Part::More(row) => {
                m.row = row;
                m.turn(row, if part == Part::More(row) { 1 } else { -1 });
            }
            Part::Fixed(n) => {
                m.row = Row::Fixed;
                m.take(n.into());
            }
        }
        Ok(())
    }
    pub(super) fn color_motion(&mut self, x: f32, y: f32) -> bool {
        let Some(m) = &mut self.desk.mixing else {
            return false;
        };
        let Some(part) = m.held else { return false };
        let here = Action::Mixing(part);
        let Some(h) = self.hits.iter().rev().find(|h| h.action == here) else {
            return false;
        };
        let across = ((x - h.x) / h.w).clamp(0., 1.);
        let up = 1. - ((y - h.y) / h.h).clamp(0., 1.);
        match part {
            Part::Bar => m.mix(|s| s.strength = (across * 100.).round()),
            _ => m.mix(|s| {
                (s.hue, s.light) = ((across * 359.).round(), (up * 100.).round());
            }),
        }
        true
    }
    pub(super) fn color_release(&mut self) {
        if let Some(m) = &mut self.desk.mixing {
            m.held = None;
        }
    }
}
#[rustfmt::skip]
pub(super) fn register(r: &mut commands::Rows) {
    use commands::{Context, Run::{Call, Tint as T}};
    r.section("Colors", Context::Global, 0);
    r.add("color.edit", &[], "Any color", "Choose hue, lightness and strength for the track, folder, clip, slot, scene or marker with the focus", Call(|a| a.color_open(a.color_here())))
        .when(|a| a.color_refusal(a.color_here().as_ref()));
    r.add("color.track", &[], "Any track color", "Choose hue, lightness and strength for the selected tracks or folder", Call(|a| a.color_open(a.color_in("")))) 
        .when(|a| a.color_refusal(a.color_in("").as_ref()));
    r.add("color.clip", &[], "Any clip color", "Choose hue, lightness and strength for the selected clips", Call(|a| a.color_open(a.color_in("Clip"))))
        .when(|a| a.color_refusal(a.color_in("Clip").as_ref()));
    r.add("color.scene", &[], "Any scene color", "Choose hue, lightness and strength for the chosen scene of the launcher", Call(|a| a.color_open(Some(Of::Scene(a.live.slot)))))
        .when(|a| a.color_refusal(Some(&Of::Scene(a.live.slot))));
    r.add("color.marker", &[], "Any marker color", "Choose hue, lightness and strength for the marker at the playhead", Call(|a| a.color_open(a.color_marker())))
        .when(|a| match a.color_marker() {
            None => Some("Go to a marker first"),
            of => a.color_refusal(of.as_ref()),
        });
    r.section("Color window", Context::Mixing, 0);
    r.add("tint.next", &["Down", "Tab"], "Next row", "Go to lightness, strength or the fixed colors", T(Key::Row(1))).repeats();
    r.add("tint.previous", &["Up", "Shift+Tab"], "Previous row", "Go to the row above", T(Key::Row(-1))).repeats();
    r.add("tint.more", &["Right"], "More of it", "Turn the row up by one, or go to the next fixed color", T(Key::Turn(1))).repeats();
    r.add("tint.less", &["Left"], "Less of it", "Turn the row down by one, or go to the fixed color before", T(Key::Turn(-1))).repeats();
    r.add("tint.more-coarse", &["Shift+Right", "Page Up"], "Much more of it", "Turn the row up by ten", T(Key::Turn(COARSE))).repeats();
    r.add("tint.less-coarse", &["Shift+Left", "Page Down"], "Much less of it", "Turn the row down by ten", T(Key::Turn(-COARSE))).repeats();
    r.add("tint.keep", &["Enter", "Keypad Enter"], "Keep this color", "Give it this color and close the window", T(Key::Keep));
    r.add("tint.cancel", &["Esc"], "Keep the color from before", "Close the window and change nothing", T(Key::Cancel));
}

#[cfg(test)]
#[path = "colors_tests.rs"]
mod tests;

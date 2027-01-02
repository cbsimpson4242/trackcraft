// SPDX-License-Identifier: GPL-3.0-or-later
//! The first steps: a short way from the first start to something that sounds.
//! It asks which output to use, plays a soft tone on it, listens to an input if
//! somebody wants that, shows what a keyboard sends, and begins a song.
//!
//! Every control here is one of a page of the program and goes through the same
//! code, so the page shows the same afterwards. What is its own is the order,
//! the tone and the search for the reason why nothing is heard. It is a form
//! (`studio/dialog.rs`) that is made anew from the program at every look.
//!
//! Single steps of it come up alone: the tone from the help and the check of the
//! system, and a form about an output that is gone when the program starts.
use super::{
    check::Line,
    *,
};
use crate::{
    audio::io::tone::{Tone, FIRST, LEVELS},
    studio::{
        dialog::{Button, Dialog, Field, Item, Live, Press, Purpose},
    },
    workspace::key_name,
};
use anyhow::bail;
use std::{
    sync::mpsc::{channel, Receiver},
    time::Duration,
};

/// The steps in their order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Output,
    Tone,
    Input,
    Keys,
    Begin,
}
impl Stage {
    pub const ALL: [Stage; 5] = [
        Stage::Output,
        Stage::Tone,
        Stage::Input,
        Stage::Keys,
        Stage::Begin,
    ];
    fn title(self) -> &'static str {
        match self {
            Stage::Output => "Where does the sound go?",
            Stage::Tone => "Do you hear this?",
            Stage::Input => "Do you want to record something?",
            Stage::Keys => "Is a keyboard or controller connected?",
            Stage::Begin => "What do you want to begin with?",
        }
    }
}

// Labels of controls. Those of a page are called as they are there.
const OUTPUT: &str = "Output device";
const INPUT: &str = "Input device";
const BUFFER: &str = "Buffer size";
const PLAYS: &str = "Plays on";
const SPEAKERS: &str = "Main speakers";
const LEVEL: &str = "Level";
const TONE: &str = "Test tone";
const LOUD: &str = "Loudness";
const YES: &str = "Did you hear it?";
const NO: &str = "Or was there nothing?";
const LISTEN: &str = "Listen to it";
const AGAIN: &str = "Look again";
const EMPTY: &str = "An empty song";
const LIKE: &str = "A template";
const TOUR: &str = "The tour";
const MISSING: &str = "Missing outputs";
const SHOW: &str = "Missing routes";
const SET: &str = "Several devices";

/// Frames in a buffer from which on keys are felt to come late.
pub(in crate::studio) const LARGE: u32 = 2048;
/// Ports that have a line here. The Controllers page has all of them.
pub(in crate::studio) const PORTS: usize = 5;
/// The speakers are so low that little is heard, in decibels.
const LOW: f32 = -30.;
/// Levels that the speakers can be set to here.
const STEPS: [f32; 5] = [-30., -20., -12., -6., 0.];
/// An input has something from here on, as a part of full scale.
const COMES: f32 = 0.02;
/// How often the computer is looked at while a step shows what is found.
const LOOK: Duration = Duration::from_secs(2);

/// Whether the tone was heard, and where.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(super) struct Heard {
    pub on: String,
    pub yes: bool,
}
/// A reason why nothing is heard.
#[derive(Clone, Debug, PartialEq)]
enum Cause {
    /// It goes to where nothing is connected.
    Other,
    /// The card is turned down.
    Card,
    /// The check of the system has found this.
    Found(&'static str, String),
    Cable,
}
/// Where the walk through the reasons is.
#[derive(Default)]
struct Search {
    causes: Vec<Cause>,
    at: usize,
}
#[derive(Default)]
pub(in crate::studio) struct Welcome {
    tone: Option<Tone>,
    /// The one before it, which fades out.
    old: Option<Tone>,
    /// Decibels. None is how it begins.
    level: Option<i32>,
    search: Option<Search>,
    pub(super) heard: Option<Heard>,
    listens: bool,
    /// The input that had something last.
    came: Option<usize>,
    /// The last key, and where it came from.
    key: Option<String>,
    /// The speakers are off or low, and are offered here until the form closes.
    mend: (bool, bool),
    /// What the last control had to say, and whether it refused.
    said: Option<(String, bool)>,
    /// Something was done in this step.
    used: bool,
    /// The settings of the device were kept before.
    pub(super) known: bool,
    /// The program has just started, and looks whether its outputs are there.
    starts: bool,
    looks: Option<Receiver<Result<Vec<String>>>>,
    absent: Option<String>,
    there: Vec<String>,
    stirred: bool,
}
impl Welcome {
    pub(super) fn active(&self) -> bool {
        self.stirred || self.tone.is_some() || self.old.is_some() || self.listens
    }
    pub(super) fn listens(&self) -> bool {
        self.listens
    }
    /// The device changes. Nothing may hold it.
    pub(super) fn let_go(&mut self) {
        (self.tone, self.old, self.came) = (None, None, None);
    }
    #[cfg(test)]
    pub fn plays(&self) -> bool {
        self.tone.as_ref().is_some_and(|t| !t.stopping())
    }
}
fn decibels(n: &i32) -> String {
    format!("{n} dB")
}
/// Everything of a form that is seen, apart from its levels.
type Seen = (Vec<(String, String)>, Vec<(String, bool)>, usize);
fn seen(f: &Dialog) -> Seen {
    let value = |i: &Item| match &i.field {
        Field::Live(l) => l.value.clone(),
        _ => String::new(),
    };
    let items = f.items.iter().map(|i| (i.label.clone(), value(i)));
    (items.collect(), f.finds.clone(), f.at)
}

impl Studio {
    // ------------------------------------------------------------ the beginning

    /// The window is about to open. Without any settings of an earlier start the
    /// first steps come up, in place of the tour, which is one of them.
    pub fn first_steps_offer(&mut self, first: bool) -> bool {
        self.wires.way.starts = true;
        if !first || self.wires.way.known || self.prefs.set.toured || self.overlay() {
            return false;
        }
        // It is not asked twice, whatever happens next.
        self.prefer(|s| s.toured = true);
        self.wires.way.starts = false;
        self.welcome_open(Stage::Output, false);
        true
    }
    pub(in crate::studio) fn first_steps(&mut self) -> Result<()> {
        self.welcome_ready()?;
        self.welcome_open(Stage::Output, false);
        Ok(())
    }
    pub(in crate::studio) fn test_tone(&mut self) -> Result<()> {
        self.welcome_ready()?;
        self.welcome_open(Stage::Tone, true);
        self.tone_start()
    }
    fn welcome_ready(&mut self) -> Result<()> {
        ensure!(!self.capturing(), commands::TAKING);
        ensure!(!self.passing(), "Wait until the song has played for its file");
        self.release()?;
        self.desk.help.manual = None;
        (self.desk.palette, self.desk.choices, self.desk.editor) = (None, None, None);
        if self.desk.help.tour.is_some() {
            self.tour_leave()?;
        }
        Ok(())
    }
    fn welcome_open(&mut self, stage: Stage, alone: bool) {
        let w = &mut self.wires.way;
        (w.search, w.said, w.used) = (None, None, false);
        (w.came, w.key) = (None, None);
        let main = self.section().main;
        self.wires.way.mend = (!main.on, main.level <= LOW);
        if stage == Stage::Keys {
            self.control.ports.refresh();
        }
        self.welcome_form(Purpose::Welcome(stage, alone));
    }
    fn welcome_form(&mut self, purpose: Purpose) {
        let mut f = Dialog::new(purpose, "", vec![], "");
        self.welcome_live(&mut f);
        f.at = 0;
        self.desk.dialog = Some(f);
    }
    /// The form is there, and the keys are in it.
    fn welcome_at(&self) -> Option<&Purpose> {
        let f = self.desk.dialog.as_ref()?;
        f.purpose.live().then_some(&f.purpose)
    }

    // ------------------------------------------------------------- the buttons

    /// The next step or the one before.
    pub(in crate::studio) fn welcome_go(&mut self, d: i32) -> Result<()> {
        let stage = match self.welcome_at() {
            Some(Purpose::Welcome(stage, false)) => *stage,
            Some(Purpose::Absent) if d > 0 => {
                self.welcome_open(Stage::Tone, true);
                return self.tone_start();
            }
            _ => return self.welcome_leave(),
        };
        self.tone_stop();
        self.wires.way.listens = false;
        let to = stage as i32 + d;
        match usize::try_from(to).ok().and_then(|n| Stage::ALL.get(n)) {
            Some(next) => self.welcome_open(*next, false),
            None if d > 0 => return self.welcome_leave(),
            None => {}
        }
        Ok(())
    }
    pub(in crate::studio) fn welcome_leave(&mut self) -> Result<()> {
        let whole = matches!(self.welcome_at(), Some(Purpose::Welcome(_, false)));
        self.welcome_end();
        if whole {
            self.status = "The start page and the Help page have the first steps again".into();
        }
        Ok(())
    }
    fn welcome_end(&mut self) {
        self.tone_stop();
        self.wires.way.listens = false;
        self.desk.dialog = None;
        self.status.clear();
    }

    // ---------------------------------------------------------------- the tone

    fn tone_plays(&self) -> bool {
        self.wires.way.tone.as_ref().is_some_and(|t| !t.stopping())
    }
    /// Where the tone goes: to the connector on which the master is heard.
    fn tone_jack(&mut self) -> Jack {
        let count = self.ask_channels(false).unwrap_or(2);
        self.section().master(count)
    }
    /// The output in words, as it is kept with the answer.
    pub(super) fn tone_place(&self) -> String {
        let count = self.channels(false).unwrap_or(2);
        let jack = self.section().master(count);
        format!("{}, {}", self.device_title(false), self.jack_name(false, jack))
    }
    pub(super) fn tone_start(&mut self) -> Result<()> {
        ensure!(!self.capturing(), commands::TAKING);
        ensure!(!self.passing(), "Wait until the song has played for its file");
        self.tone_stop();
        let jack = self.tone_jack();
        let level = self.wires.way.level.unwrap_or(FIRST);
        let begun = Tone::start(&self.rig(), jack, level);
        match begun {
            Ok(t) => self.wires.way.tone = Some(t),
            Err(e) => {
                let why = format!("The tone does not play: {e:#}");
                self.wires.way.said = Some((why.clone(), true));
                bail!(why);
            }
        }
        Ok(())
    }
    pub(super) fn tone_stop(&mut self) {
        if let Some(t) = self.wires.way.tone.take() {
            t.stop();
            self.wires.way.old = Some(t);
        }
    }
    /// The answer to the question, which the check of the system shows later.
    fn tone_told(&mut self, yes: bool) {
        let on = self.tone_place();
        self.wires.way.heard = Some(Heard { on, yes });
    }
    fn causes(&self) -> Vec<Cause> {
        let mut all = vec![Cause::Other];
        let knobs = self.wires.shelf.volume(&self.card_name());
        if knobs.iter().any(audio::io::volume::Knob::quiet) {
            all.push(Cause::Card);
        }
        let found = self.check_now().into_iter().filter(|l| l.bad && silences(l));
        all.extend(found.map(|l| Cause::Found(l.group, l.label)));
        all.push(Cause::Cable);
        all
    }
    fn card_name(&self) -> String {
        let name = match self.panel.io.system {
            Kind::Direct => self.panel.io.output.clone(),
            _ => None,
        };
        name.unwrap_or("default".into())
    }
    /// What a reason says, and whether the output is chosen beside it.
    fn cause(&self, c: &Cause) -> (String, bool) {
        let says = match c {
            Cause::Other => {
                let text = "The tone may go to an output with nothing connected to it. Choose \
                            another one here while it plays";
                return (text.into(), true);
            }
            Cause::Card => {
                let knobs = self.wires.shelf.volume(&self.card_name());
                let low: Vec<String> = knobs.iter().filter(|k| k.quiet()).map(|k| k.says()).collect();
                match low.is_empty() {
                    true => "The sound card is turned up now".into(),
                    false => format!(
                        "The sound card is turned down: {}. Turn it up in the sound settings of \
                         the desktop, as this program only reads it",
                        low.join(", ")
                    ),
                }
            }
            Cause::Found(group, label) => {
                let mut all = self.check_now().into_iter();
                match all.find(|l| l.group == *group && l.label == *label) {
                    Some(l) if l.bad => format!("{label}: {}", l.says),
                    _ => format!("{label} is all right now"),
                }
            }
            Cause::Cable => {
                let count = self.channels(false).unwrap_or(2);
                let jack = self.section().master(count);
                format!(
                    "The program plays on {}. Look whether the speakers or headphones are \
                     connected there, switched on and turned up. Headphones in a socket often \
                     silence the speakers",
                    self.jack_name(false, jack)
                )
            }
        };
        (says, false)
    }

    // ------------------------------------------------------------ the controls

    /// What a control of a page shows now.
    fn on_page(&self, label: &str) -> String {
        let mut all = vec![];
        self.device_rows(&mut all);
        let t = all.iter().find(|t| t.label == label);
        t.map_or(String::new(), |t| t.value.clone())
    }
    fn page_item(&self, label: &'static str, about: &'static str) -> Item {
        Item::live(label, self.on_page(label), Press::Choose, about)
    }
    fn plays_item(&self) -> Item {
        let jack = self.section().main.jack;
        let about = "The outputs of it that the speakers are connected to";
        Item::live(PLAYS, self.jack_name(false, jack), Press::Choose, about)
    }
    /// The switch and the level of the speakers, where they were in the way.
    fn mend_items(&self, all: &mut Vec<Item>) {
        let main = self.section().main;
        if self.wires.way.mend.0 {
            let about = "Off, nothing of a song is heard there";
            all.push(Item::live(SPEAKERS, on(main.on), Press::Flip(main.on), about));
        }
        if self.wires.way.mend.1 {
            let level = format!("{:.0} dB", main.level);
            let about = "How loud a song is heard there";
            all.push(Item::live(LEVEL, level, Press::Choose, about));
        }
    }
    /// Somebody else decides about the device, or it is several.
    fn fixed(&self) -> Option<String> {
        match self.panel.io.system {
            Kind::Direct => None,
            Kind::Jack => Some("A sound server decides about the device and its buffer.".into()),
            Kind::Joint => Some(format!(
                "{} sound cards are used as one. The part Several devices of the Audio page \
                 changes that.",
                self.panel.io.parts.len()
            )),
        }
    }
    fn output_step_form(&self, f: &mut Dialog) {
        let key = self.key_text("go.audio");
        let text = "Choose the sound card that your speakers or headphones are connected to.";
        f.lines = vec![text.into()];
        f.lines.extend(self.fixed());
        f.lines.push(format!("Later all of this is on the Audio page, {key}."));
        if self.fixed().is_none() {
            f.items.push(self.page_item(OUTPUT, "The sound card to play on"));
        }
        f.items.push(self.plays_item());
        if self.panel.io.system != Kind::Jack {
            f.items.push(self.page_item(BUFFER, "Small reacts faster, large is safer"));
        }
        self.mend_items(&mut f.items);
        f.finds = self.matters();
    }
    /// The one or two things about the computer that matter most, in the order
    /// of how much they do, with what to do.
    fn matters(&self) -> Vec<(String, bool)> {
        let lines = self.check_now();
        let bad = |label: &str| {
            let l = lines.iter().find(|l| l.bad && l.label == label)?;
            Some((format!("{}.", l.says), true))
        };
        let mut all: Vec<(String, bool)> = vec![];
        if let Some(why) = &self.wires.report.lost {
            let text = format!("This output does not open: {why}. Choose another one.");
            all.push((text, true));
        }
        all.extend(bad("Sound cards"));
        all.extend(bad("Other programs"));
        all.extend(bad("Your right to it"));
        let report = &self.wires.report;
        let buffer = match self.panel.io.system {
            Kind::Jack => report.output.map_or(0, |s| s.block),
            _ => self.panel.io.buffer,
        };
        if buffer >= LARGE {
            let rate = report.output.map_or(self.device().near.hz(), |s| s.rate);
            let ms = f64::from(buffer) * 1000. / f64::from(rate.max(1));
            let text = format!(
                "The buffer is large, so what you play is heard up to {ms:.0} ms late. Choose 512 \
                 samples or fewer to play live."
            );
            all.push((text, true));
        }
        all.truncate(2);
        if all.is_empty() {
            all.push(("Nothing that the system check knows is in the way of sound.".into(), false));
        }
        all
    }
    fn tone_step_form(&self, f: &mut Dialog, alone: bool) {
        let w = &self.wires.way;
        let most = LEVELS[LEVELS.len() - 1];
        f.lines = vec![format!(
            "A soft tone comes and goes, left and then right, on {}. It is never louder than {most} \
             dB and is no part of a song.",
            self.tone_place()
        )];
        if alone {
            let key = self.key_text("go.audio");
            f.lines.push(format!("The Audio page has everything about outputs, {key}."));
        }
        let runs = self.tone_plays();
        let [l, r] = w.tone.as_ref().map_or([0.; 2], Tone::levels);
        let start = if runs { "Stop" } else { "Start" };
        let tone = Item::live(TONE, start, Press::Do, "Plays until you stop it");
        f.items.push(tone.metered(vec![("Left", l), ("Right", r)]));
        let level = decibels(&w.level.unwrap_or(FIRST));
        let about = "How loud the tone is below full scale";
        f.items.push(Item::live(LOUD, level, Press::Choose, about));
        let mut more = true;
        if let Some(s) = &w.search {
            match s.causes.get(s.at) {
                Some(c) => {
                    let (text, chooses) = self.cause(c);
                    if chooses {
                        if self.fixed().is_none() {
                            f.items.push(self.page_item(OUTPUT, "The sound card to play on"));
                        }
                        f.items.push(self.plays_item());
                    }
                    let (n, all) = (s.at + 1, s.causes.len());
                    f.finds.push((format!("Reason {n} of {all}. {text}."), true));
                }
                None => {
                    more = false;
                    let text = "These were all the reasons that the program can find. The part \
                                System check of the Audio page shows everything that it knows \
                                about this computer.";
                    f.finds.push((text.into(), true));
                }
            }
        }
        if alone {
            self.mend_items(&mut f.items);
        }
        // There is nothing to answer before it was played.
        if runs || w.used || w.search.is_some() {
            f.items.push(Item::live(YES, "Yes", Press::Do, "The output works"));
            if more {
                let about = match &w.search {
                    Some(_) => "Goes on to the next reason",
                    None => "Goes through the likely reasons, one at a time",
                };
                f.items.push(Item::live(NO, "No", Press::Do, about));
            }
        }
    }
    fn input_step_form(&self, f: &mut Dialog) {
        let w = &self.wires.way;
        let text = "You need an input only to record a voice or an instrument. Nothing listens \
                    until you turn it on here.";
        f.lines = vec![text.into()];
        f.lines.extend(self.fixed());
        let key = self.key_text("go.audio");
        f.lines.push(format!("Later this is on the Audio page, {key}."));
        if self.fixed().is_none() {
            f.items.push(self.page_item(INPUT, "The sound card to record from"));
        }
        if self.panel.io.system != Kind::Jack {
            f.items.push(self.page_item(BUFFER, "Small reacts faster, large is safer"));
        }
        let level = match w.listens {
            true => self.wires.heard.iter().fold(0f32, |a, x| a.max(*x)),
            false => 0.,
        };
        let about = "Shows what comes in, without playing it";
        let listen = Item::live(LISTEN, on(w.listens), Press::Flip(w.listens), about);
        f.items.push(listen.metered(vec![("Input", level)]));
        if w.listens {
            let none = self.channels(true) == Some(0);
            f.finds.push(match w.came {
                _ if none => ("This device has no inputs.".into(), true),
                Some(n) => {
                    let name = self.jack_name(true, Jack::Mono(n.min(255) as u8));
                    (format!("Something comes in on {name}."), false)
                }
                None => ("Nothing comes in yet. Play or say something.".into(), false),
            });
        }
        let r = &self.wires.report;
        let late = match r.output.and(r.input) {
            Some(_) => format!(
                "An input is heard {:.1} ms late through the program, both ways together. ",
                r.round_trip()
            ),
            None => String::new(),
        };
        let hint = "A small buffer reacts faster, a large one is safer.";
        f.finds.push((format!("{late}{hint}"), false));
    }
    fn keys_step_form(&self, f: &mut Dialog) {
        let all = self.control.ports.all();
        let key = self.key_text("go.controllers");
        let text = "A keyboard plays the track that you choose, once its notes are on.";
        f.lines = vec![text.into()];
        f.lines.push(format!("Later this is on the Controllers page, {key}."));
        for (id, name, here) in all.iter().take(PORTS) {
            let plays = self.control.ports.setup(id).roles.notes;
            let value = match here {
                true => on(plays),
                false => "Not connected",
            };
            let about = "Its keys play notes";
            f.items.push(Item::live(name, value, Press::Flip(plays), about));
            if let Some(why) = self.control.ports.trouble(id) {
                f.finds.push((format!("{name} does not open: {why}."), true));
            }
        }
        f.items.push(Item::live(AGAIN, "Look", Press::Do, "For what was connected just now"));
        let more = all.len().saturating_sub(PORTS);
        if more > 0 {
            f.finds.push((format!("{more} more on the Controllers page."), false));
        }
        let plays = all.iter().any(|p| self.control.ports.setup(&p.0).roles.notes);
        let said = match &self.wires.way.key {
            Some(k) => format!("{k} was played."),
            None if all.is_empty() => "Nothing is connected. The letters of the computer keyboard \
                                       can play notes as well."
                .into(),
            None if plays => "Press a key, and it is shown here.".into(),
            None => "Turn on the one that you play, then press a key on it.".into(),
        };
        f.finds.push((said, false));
    }
    fn begin_step_form(&self, f: &mut Dialog) {
        let key = self.key_text("go.start");
        let page = match key.is_empty() {
            true => "the small house before the tabs of the projects".to_string(),
            false => key,
        };
        f.lines = vec![
            "An empty song gets one track with an instrument. The letters of the computer \
             keyboard play it, until Esc makes them shortcuts again."
                .into(),
            format!("Later all of this is on the start page: {page}."),
        ];
        let about = "With a track to play at once";
        f.items.push(Item::live(EMPTY, "Begin", Press::Do, about));
        if self.templates().is_empty() {
            let text = "There are no templates yet. Any project can be saved as one.";
            f.finds.push((text.into(), false));
        } else {
            let about = "A project to begin with, which stays as it is";
            f.items.push(Item::live(LIKE, "Choose one", Press::Choose, about));
        }
        let about = "Goes through the main parts of the program";
        f.items.push(Item::live(TOUR, "Begin", Press::Do, about));
    }
    fn absent_form(&self, f: &mut Dialog) {
        let w = &self.wires.way;
        f.title = "An output is not there".into();
        if let Some(name) = &w.absent {
            let (direct, now) = (self.fixed().is_none(), &self.panel.io.output);
            f.lines.push(match direct && now.as_ref() != Some(name) {
                true => format!("Sound goes to {} now.", self.device_title(false)),
                false => format!(
                    "{name} is set as the output and is not connected. Nothing is heard until it \
                     is back or you choose another one."
                ),
            });
            let there = match w.there.is_empty() {
                true => "There is no other output now.".into(),
                false => format!("There is: {}.", w.there.join(", ")),
            };
            f.lines.push(there);
            f.items.push(match direct {
                true => self.page_item(OUTPUT, "The sound card to play on"),
                false => Item::live(SET, "Show", Press::Do, "The cards that are used as one"),
            });
        }
        let gone = self.gone_outputs();
        if let Some(g) = gone.first() {
            let more = match gone.len() {
                1 => String::new(),
                n => format!(", and {} more", n - 1),
            };
            f.lines.push(format!(
                "This project plays on outputs that this device does not have: {} {}{more}.",
                g.name, g.wants
            ));
            let names: Vec<String> = self.port_choice(false).into_iter().take(8).map(|j| self.jack_name(false, j)).collect();
            f.lines.push(format!("The device has: {}.", names.join(", ")));
            let silent = self.section().lost == Lost::Silence;
            let value = if silent { "Silent" } else { "Master" };
            let about = "Where such tracks are heard meanwhile";
            f.items.push(Item::live(MISSING, value, Press::Choose, about));
            let about = "Every one of them, with what can be done";
            f.items.push(Item::live(SHOW, "Show", Press::Do, about));
        }
        let key = self.key_text("go.audio");
        f.lines.push(format!("The Audio page has all of it, {key}."));
    }
    /// Make the form from what the program is now. The keys stay where they are.
    pub(in crate::studio) fn welcome_live(&mut self, f: &mut Dialog) {
        let at = f.items.get(f.at).map(|i| i.label.clone());
        let button = f.at.checked_sub(f.items.len()).and_then(|n| f.button(n));
        let fresh = f.items.is_empty();
        (f.lines, f.items, f.finds) = (vec![], vec![], vec![]);
        (f.back, f.step) = (None, String::new());
        match f.purpose.clone() {
            Purpose::Welcome(stage, alone) => {
                f.title = stage.title().into();
                match stage {
                    Stage::Output => self.output_step_form(f),
                    Stage::Tone => self.tone_step_form(f, alone),
                    Stage::Input => self.input_step_form(f),
                    Stage::Keys => self.keys_step_form(f),
                    Stage::Begin => self.begin_step_form(f),
                }
                let n = stage as usize + 1;
                let last = n == Stage::ALL.len();
                if !alone {
                    f.step = format!("Step {n} of {}", Stage::ALL.len());
                    f.back = (n > 1).then_some("Back");
                }
                let goes = if self.wires.way.used { "Next" } else { "Skip" };
                f.action = if alone || last { "" } else { goes };
                f.cancel = match (alone, last) {
                    (true, _) => "Close",
                    (_, true) => "Done",
                    _ => "Leave",
                };
                if stage == Stage::Output {
                    // There is always an output, so nothing is skipped.
                    f.action = "Next";
                }
            }
            _ => {
                self.absent_form(f);
                (f.action, f.cancel) = (TONE, "Close");
            }
        }
        f.finds.extend(self.wires.way.said.clone());
        f.at = match (at, button) {
            _ if fresh => 0,
            (Some(label), _) => {
                let same = f.items.iter().position(|i| i.label == label);
                same.unwrap_or(f.at.min(f.items.len() - 1))
            }
            (_, Some(b)) => f.place(b),
            _ => f.place(Button::Close),
        };
    }
    /// Use a control, or go a step on in what it can be.
    pub(in crate::studio) fn welcome_turn(&mut self, at: usize, d: i32) -> Result<()> {
        let f = self.desk.dialog.as_ref().context("This form is closed")?;
        let item = f.items.get(at).context("Control changed")?;
        let (label, purpose) = (item.label.clone(), f.purpose.clone());
        let lists = matches!(&item.field, Field::Live(Live { press: Press::Choose, .. }));
        let was = std::mem::take(&mut self.status);
        let done = match lists {
            true => self.welcome_do(&purpose, at, &label, d),
            // What a button starts may have choices of its own. They are not meant.
            false => choices::by_steps(|| self.welcome_do(&purpose, at, &label, d)),
        };
        if done.as_ref().is_err_and(choices::asks_first) {
            self.status = was;
            return done;
        }
        let w = &mut self.wires.way;
        w.used = true;
        match &done {
            Err(e) => w.said = Some((format!("{e:#}."), true)),
            Ok(()) if self.desk.dialog.is_none() => return done,
            Ok(()) => {
                // The name of a device is shown already, and not said once more.
                let plain = [OUTPUT, INPUT].contains(&&*label) && !self.status.contains('•');
                let said = Some(&self.status).filter(|s| !plain && !s.is_empty());
                w.said = said.map(|s| (format!("{}.", s.replace("   •   ", ". ")), false));
                self.status = was;
            }
        }
        done
    }
    fn welcome_do(&mut self, purpose: &Purpose, at: usize, label: &str, d: i32) -> Result<()> {
        let ports = self.control.ports.all().len().min(PORTS);
        if *purpose == Purpose::Welcome(Stage::Keys, false) && at < ports {
            return self.port_notes(at);
        }
        let main = Place::Main.name();
        // The tone goes on where the sound goes now.
        let sounds = self.tone_plays() && [OUTPUT, PLAYS, BUFFER].contains(&label);
        match label {
            OUTPUT | INPUT | BUFFER => self.device_tool(label, d)?,
            PLAYS => self.monitor_tool(main, PLAYS, d).map(|()| self.wires_noted())?,
            SPEAKERS => self.monitor_tool(main, "Heard", d)?,
            LEVEL => {
                let now = self.section().main.level;
                let level = turn(&STEPS, &now, d, |x| format!("{x:.0} dB"))?;
                self.section_set(|s| s.main.level = level);
            }
            TONE if self.tone_plays() => self.tone_stop(),
            TONE => self.tone_start()?,
            LOUD => {
                let now = self.wires.way.level.unwrap_or(FIRST);
                let level = turn(&LEVELS, &now, d, decibels)?;
                self.wires.way.level = Some(level);
                if let Some(t) = &self.wires.way.tone {
                    t.set(level);
                }
            }
            YES => {
                self.tone_told(true);
                self.tone_stop();
                self.wires.way.search = None;
                if *purpose == Purpose::Welcome(Stage::Tone, false) {
                    return self.welcome_go(1);
                }
                self.status = "The output works   •   If a song is not heard all the same, the help \
                               page “Why is there no sound?” goes on from here"
                    .into();
            }
            NO => {
                self.tone_told(false);
                match &mut self.wires.way.search {
                    Some(s) => s.at += 1,
                    None => {
                        self.check_look();
                        let causes = self.causes();
                        self.wires.way.search = Some(Search { causes, at: 0 });
                    }
                }
            }
            LISTEN => {
                ensure!(!self.capturing(), commands::TAKING);
                let w = &mut self.wires.way;
                w.listens ^= true;
                w.came = None;
                self.wires.heard.clear();
            }
            AGAIN => self.control.ports.refresh(),
            EMPTY => self.begin_empty()?,
            LIKE => {
                let names: Vec<String> = self.templates().into_iter().map(|t| t.0).collect();
                let name = turn(&names, &String::new(), d, |n| n.clone())?;
                self.template_open(&name)?;
                self.welcome_begun()?;
            }
            TOUR => {
                self.welcome_end();
                self.tour_start()?;
                self.tour_step(1)?;
            }
            MISSING => {
                let silent = self.section().lost == Lost::Silence;
                let silent = choices::either(silent, ["Master", "Silent"])?;
                let lost = if silent { Lost::Silence } else { Lost::Master };
                self.section_set(|s| s.lost = lost);
            }
            SHOW | SET => {
                self.welcome_end();
                self.open_face(if label == SET { Face::Set } else { Face::Missing })?;
            }
            _ => bail!("Control changed"),
        }
        if sounds {
            self.tone_start()?;
        }
        Ok(())
    }
    /// The form closes, and the new project is on show.
    fn welcome_begun(&mut self) -> Result<()> {
        let said = std::mem::take(&mut self.status);
        self.welcome_end();
        if self.start_shown() {
            self.start_leave()?;
        }
        self.layout_show(layout::Kind::Arrange)?;
        self.status = said;
        Ok(())
    }
    /// An empty project with a track that sounds when a key is played.
    fn begin_empty(&mut self) -> Result<()> {
        self.new_blank()?;
        self.welcome_begun()?;
        self.new_track(session::catalog::usual::Kind::Instrument, true)?;
        if !self.playing.panel {
            self.piano_panel()?;
        }
        if !self.playing.on {
            self.piano_toggle()?;
        }
        Ok(())
    }

    // --------------------------------------------------------------- the clock

    /// A key that came from a port.
    pub(in crate::studio) fn welcome_key(&mut self, m: &session::LiveMidi, id: &str) {
        let session::LiveMidi::On { key, velocity, .. } = *m else {
            return;
        };
        if matches!(self.welcome_at(), Some(Purpose::Welcome(Stage::Keys, _))) {
            let name = self.port_name(id);
            let text = format!("{} with velocity {velocity} on {name}", key_name(key));
            self.wires.way.key = Some(text);
        }
    }
    pub(super) fn welcome_tick(&mut self) {
        self.absent_tick();
        let way = &mut self.wires.way;
        way.stirred = false;
        if way.old.as_mut().is_some_and(|t| t.poll().is_some()) {
            way.old = None;
        }
        if let Some(over) = way.tone.as_mut().and_then(Tone::poll) {
            way.tone = None;
            if let Err(e) = over {
                way.said = Some((format!("The tone has ended: {e:#}."), true));
            }
        }
        let stage = match self.welcome_at() {
            Some(Purpose::Welcome(stage, _)) => Some(*stage),
            Some(_) => None,
            None => {
                // Another window has the keys, or something else closed it.
                self.tone_stop();
                self.wires.way.listens = false;
                return;
            }
        };
        let others = self.wires.probe.is_some() || self.wires.check.testing();
        if self.capturing() || self.passing() || others {
            self.tone_stop();
            self.wires.way.listens = false;
        }
        if matches!(stage, Some(Stage::Output | Stage::Tone)) {
            self.check_lately(LOOK);
        }
        if stage.is_some() {
            self.wires_look();
        }
        if self.wires.way.listens {
            let top = self.wires.heard.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1));
            if let Some((n, _)) = top.filter(|t| *t.1 > COMES) {
                self.wires.way.came = Some(n);
            }
        }
        let before = self.desk.dialog.as_ref().map(seen);
        self.dialog_live();
        self.wires.way.stirred = before != self.desk.dialog.as_ref().map(seen);
    }

    // ------------------------------------------------------- an output is gone

    fn gone_outputs(&self) -> Vec<Gone> {
        let mut all = self.gone();
        all.retain(|g| match g.from {
            Route::Track(_) | Route::Bus(_) => true,
            Route::Input(_) => false,
            Route::Gear(_) => g.name.ends_with(" to"),
        });
        all
    }
    /// Once after the start: are the outputs there that the settings and the
    /// project name? Other threads ask the system, which can take a while.
    fn absent_tick(&mut self) {
        if !self.wires.way.starts {
            return;
        }
        if self.wires.way.looks.is_none() {
            let (tx, rx) = channel();
            let shelf = self.wires.shelf.clone();
            let look = move || drop(tx.send(shelf.names(false)));
            let begun = std::thread::Builder::new().name("outputs".into()).spawn(look);
            if begun.is_err() {
                self.wires.way.starts = false;
                return;
            }
            self.wires.way.looks = Some(rx);
        }
        // Questions about work that was not saved come first.
        let free = !self.overlay() && self.desk.help.tour.is_none() && !self.capturing();
        if !free || self.play.is_some() {
            return;
        }
        let Some(Ok(names)) = self.wires.way.looks.as_ref().map(Receiver::try_recv) else {
            return;
        };
        (self.wires.way.starts, self.wires.way.looks) = (false, None);
        let Ok(names) = names else { return };
        let io = &self.panel.io;
        let mut wanted: Vec<String> = match io.system {
            Kind::Direct => io.output.iter().cloned().collect(),
            Kind::Joint => io.parts.iter().map(|p| p.device.clone()).collect(),
            Kind::Jack => vec![],
        };
        wanted.retain(|n| n != "default" && !names.contains(n));
        self.wires.way.absent = (!wanted.is_empty()).then(|| wanted.join(", "));
        self.wires.way.there = names;
        self.gone_learn();
        if self.wires.way.absent.is_some() || !self.gone_outputs().is_empty() {
            self.wires.way.said = None;
            self.welcome_form(Purpose::Absent);
        }
    }
}
/// What the check finds that can keep all sound away, and not only make gaps.
fn silences(l: &Line) -> bool {
    ["Sound cards", "Other programs", "Sample rate", "Block size"].contains(&l.label.as_str())
}

#[cfg(test)]
#[path = "welcome_tests.rs"]
mod tests;

// SPDX-License-Identifier: GPL-3.0-or-later
//! How clips are stretched: a page beside the audio editor with every mode, a
//! line on what it suits, and the settings of the one in use. It is about the
//! chosen events, or about all selected clips. Here is also what waits until
//! stretched audio is ready. Drawn in `workspace/stretch.rs`.
use super::{
    commands::{Context as Place, Rows, Run},
    inspector::{self, agree, number, Change, Field},
    *,
};
use crate::audio::exact::Exact;
use crate::session::{
    elastic::{Edit, Warp},
    events::Op,
    stretch::{After, Cutting, Knob, Loop, Mode, Style},
    Clip as Audio,
};

#[path = "stretch/curved.rs"]
mod curved;

/// Where the curves of stretch settings are, which are not among those that
/// move settings of the track.
pub const AHEAD: &str = "Pitch, formants and stretch settings have curves of their own. Choose one under Edit in the audio editor";
/// Why a setting with a curve cannot be turned.
pub const CURVED: &str = "A curve moves this setting. Choose it under Edit and reset it first";
/// Whether somebody who looks for a setting means one of these.
pub fn looked_for(words: &str) -> bool {
    let modes = Mode::ALL.iter().map(|m| m.name());
    let mut names = Setting::ALL.iter().map(|s| s.name()).chain(modes);
    !words.trim().is_empty() && names.any(|n| envelope::matches(words, &format!("Stretch {n}")))
}

/// Something a mode can be told. Each has a pair of commands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setting {
    Formants,
    Formant,
    Gaps,
    Length,
    Note,
    Blend,
    Follow,
    After,
    Keep,
    Fade,
    Sense,
}
impl Setting {
    pub const ALL: [Self; 11] = [
        Self::Formants,
        Self::Formant,
        Self::Gaps,
        Self::Length,
        Self::Note,
        Self::Blend,
        Self::Follow,
        Self::After,
        Self::Keep,
        Self::Fade,
        Self::Sense,
    ];
    /// Those that change how a mode sounds, and no others.
    pub fn of(mode: Mode) -> &'static [Self] {
        match mode {
            Mode::Stretch | Mode::Mix => &[Self::Formants, Self::Formant, Self::Sense],
            Mode::Voice => &[Self::Formant, Self::Sense],
            Mode::Light => &[Self::Sense],
            Mode::Slice => &[Self::Gaps, Self::Fade, Self::Sense],
            Mode::Hits => &[Self::After, Self::Keep, Self::Fade, Self::Sense],
            Mode::Cycle => &[
                Self::Length,
                Self::Note,
                Self::Blend,
                Self::Follow,
                Self::Sense,
            ],
            Mode::Raw | Mode::Grain => &[],
        }
    }
    /// The one that a single key of the clip and event editors changes.
    pub fn main(mode: Mode) -> Option<Self> {
        match mode {
            Mode::Voice | Mode::Light => None,
            Mode::Cycle => Some(Self::Follow),
            _ => Self::of(mode).first().copied(),
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Formants => "Formants",
            Self::Formant => "Formant shift",
            Self::Gaps => "Gaps",
            Self::Length => "Cycle",
            Self::Note => "Tuned to",
            Self::Blend => "Crossfade",
            Self::Follow => "With pitch",
            Self::After => "Tail",
            Self::Keep => "Kept",
            Self::Fade => "Fade",
            Self::Sense => "Sensitivity",
        }
    }
    /// Its command. The other direction has `.lower` behind it.
    pub fn id(self) -> &'static str {
        match self {
            Self::Formants => "stretch.formants",
            Self::Formant => "stretch.formant",
            Self::Gaps => "stretch.gaps",
            Self::Length => "stretch.cycle",
            Self::Note => "stretch.cycle-note",
            Self::Blend => "stretch.cycle-blend",
            Self::Follow => "stretch.cycle-follow",
            Self::After => "stretch.tail",
            Self::Keep => "stretch.keep",
            Self::Fade => "stretch.fade",
            Self::Sense => "stretch.sensitivity",
        }
    }
    pub fn about(self) -> &'static str {
        match self {
            Self::Formants => "Whether formants stay in place or move when the pitch changes",
            Self::Formant => "Move the formants by themselves, in semitones",
            Self::Gaps => "What fills the time after a slice that has become too short",
            Self::Length => "Length of the window that repeats, in milliseconds",
            Self::Note => "The note that the repeating window hums, in place of a length",
            Self::Blend => "How much of the window is crossfaded with the next",
            Self::Follow => "Whether the window gets shorter as the pitch goes up",
            Self::After => "What a slice does after the part that is kept",
            Self::Keep => "How much of every slice plays before its tail begins",
            Self::Fade => "How long the end of a slice takes to fade out",
            Self::Sense => "How weak an attack may be and still be kept in place",
        }
    }
    /// Why it cannot change in a mode without it.
    pub fn needs(self) -> &'static str {
        match self {
            Self::Formants => "Only Stretch and Mix can hold formants. Choose one of them",
            Self::Formant => "Formants move in Stretch, Mix and Voice. Choose one of them",
            Self::Gaps => "Only Slice fills gaps. Choose it, or Hits for tails",
            Self::Length | Self::Note | Self::Blend | Self::Follow => {
                "Only Cycle repeats a window. Choose it first"
            }
            Self::After | Self::Keep => "Only Hits has tails. Choose it first",
            Self::Fade => "Only slices fade out. Choose Slice or Hits",
            Self::Sense => "Raw and Grain do not look for attacks. Choose another mode",
        }
    }
    pub fn value(self, w: &Warp) -> String {
        let style = w.style();
        if self.moved(w) {
            return "Curve".into();
        }
        let yes = |x, a: &str, b: &str| if x { a } else { b }.to_string();
        match self {
            Self::Formants => yes(style.formants, "Held", "Move"),
            Self::Formant => format!("{:+.2} st", f64::from(w.formant()) / 100.),
            Self::Gaps => style.tail.name().into(),
            Self::Length => match style.cycle.note {
                Some(_) => "By its note".into(),
                None => format!("{:.1} ms", f64::from(style.cycle.length) / 10.),
            },
            Self::Note => match style.cycle.note {
                Some(n) => session::key::note_name(n, None),
                None => "Off".into(),
            },
            Self::Blend => format!("{}%", style.cycle.blend),
            Self::Follow => yes(style.cycle.follow, "On", "Off"),
            Self::After => style.cutting.after.name().into(),
            Self::Keep => format!("{}%", style.cutting.keep),
            Self::Fade => format!("{} ms", style.fade),
            Self::Sense => format!("{}%", style.sense),
        }
    }
    /// It is not as it comes.
    pub fn lit(self, w: &Warp) -> bool {
        let (style, new) = (w.style(), Style::fresh());
        if self.moved(w) {
            return true;
        }
        match self {
            Self::Formants => style.formants,
            Self::Formant => w.formant() != 0,
            Self::Gaps => style.tail != new.tail,
            Self::Length => style.cycle.length != new.cycle.length && style.cycle.note.is_none(),
            Self::Note => style.cycle.note.is_some(),
            Self::Blend => style.cycle.blend != new.cycle.blend,
            Self::Follow => style.cycle.follow,
            Self::After => style.cutting.after != new.cutting.after,
            Self::Keep => style.cutting.keep != new.cutting.keep,
            Self::Fade => style.fade != new.fade,
            Self::Sense => style.sense != new.sense,
        }
    }
    /// Whether it has an amount that can be typed.
    pub fn typed(self) -> bool {
        !matches!(self, Self::Formants | Self::Gaps | Self::Follow | Self::After)
    }
    /// What can be typed for it.
    pub fn unit(self) -> &'static str {
        match self {
            Self::Formant => "Semitones such as -2.5",
            Self::Length => "Milliseconds. It takes the place of a note",
            Self::Note => "A key such as C2, or off",
            Self::Blend | Self::Keep | Self::Sense => "Percent",
            Self::Fade => "Milliseconds",
            Self::Formants | Self::Gaps | Self::Follow | Self::After => "",
        }
    }
    /// The edit that a typed value makes, or an amount on top of what is there.
    /// None where there is nothing that it could be added to.
    fn entered(self, w: &Warp, text: &str, add: bool) -> Result<Option<Edit>> {
        let style = w.style();
        let to = |now: f64, scale: f64, (a, b): (f64, f64)| -> Result<f64> {
            let x = number(text)?.0 * scale;
            Ok((if add { now + x } else { x }).round().clamp(a, b))
        };
        let within = |(a, b): (u8, u8)| (f64::from(a), f64::from(b));
        Ok(Some(match self {
            Self::Formant => {
                let most = f64::from(crate::session::elastic::MAX_FORMANT);
                Edit::Formant(to(w.formant().into(), 100., (-most, most))? as i32)
            }
            Self::Length if add && style.cycle.note.is_some() => return Ok(None),
            Self::Length => {
                let (a, b) = Loop::LENGTH;
                let x = to(style.cycle.length.into(), 10., (a.into(), b.into()))?;
                Edit::Knob(Knob::Length(x as u16))
            }
            Self::Note => match (style.cycle.note, add) {
                (Some(n), true) => {
                    let x = to(n.into(), 1., within(Loop::NOTE))?;
                    Edit::Knob(Knob::Note(Some(x as u8)))
                }
                (None, true) => return Ok(None),
                _ if text.trim().eq_ignore_ascii_case("off") => Edit::Knob(Knob::Note(None)),
                _ => {
                    let (a, b) = Loop::NOTE;
                    Edit::Knob(Knob::Note(Some(inspector::key(text)?.clamp(a, b))))
                }
            },
            Self::Blend => {
                let x = to(style.cycle.blend.into(), 1., within(Loop::BLEND))?;
                Edit::Knob(Knob::Blend(x as u8))
            }
            Self::Keep => {
                let x = to(style.cutting.keep.into(), 1., within(Cutting::KEEP))?;
                Edit::Knob(Knob::Keep(x as u8))
            }
            Self::Fade => Edit::Fade(to(style.fade.into(), 1., (0., 2000.))? as u16),
            Self::Sense => Edit::Sense(to(style.sense.into(), 1., (0., 100.))? as u8),
            Self::Formants | Self::Gaps | Self::Follow | Self::After => {
                anyhow::bail!("{} has a list of choices", self.name())
            }
        }))
    }
    /// The edit that takes it a step up, or down with less than zero.
    pub fn turned(self, w: &Warp, d: i32) -> Result<Edit> {
        let style = w.style();
        let to = |x: i32, by: i32, (a, b): (i32, i32)| (x + d.signum() * by).clamp(a, b);
        Ok(match self {
            Self::Formants => {
                Edit::Formants(choices::either(style.formants, ["Move", "Held"])?)
            }
            Self::Formant => {
                let most = crate::session::elastic::MAX_FORMANT;
                Edit::Formant(to(w.formant(), 100, (-most, most)))
            }
            Self::Gaps => {
                let all = session::stretch::Tail::ALL;
                Edit::Tail(choices::turn(&all, &style.tail, d, |t| t.name())?)
            }
            Self::Length => {
                // About a semitone, and at least a tenth of a millisecond.
                let now = i32::from(style.cycle.length);
                let (a, b) = Loop::LENGTH;
                let to = to(now, (now / 16).max(1), (a.into(), b.into()));
                Edit::Knob(Knob::Length(to as u16))
            }
            Self::Note => {
                let (a, b) = Loop::NOTE;
                let next = match style.cycle.note {
                    // Where the length has it now.
                    None => {
                        let hz = 10_000. / f64::from(style.cycle.length);
                        let key = 69. + 12. * (hz / 440.).xlog2();
                        Some((key.round() as i32).clamp(a.into(), b.into()) as u8)
                    }
                    Some(n) if d < 0 && n <= a => None,
                    Some(n) => Some(to(n.into(), 1, (a.into(), b.into())) as u8),
                };
                Edit::Knob(Knob::Note(next))
            }
            Self::Blend => {
                let (a, b) = Loop::BLEND;
                let now = i32::from(style.cycle.blend);
                Edit::Knob(Knob::Blend(to(now, 5, (a.into(), b.into())) as u8))
            }
            Self::Follow => Edit::Knob(Knob::Follow(!style.cycle.follow)),
            Self::After => {
                let all = After::ALL;
                Edit::Knob(Knob::After(choices::turn(&all, &style.cutting.after, d, |a| a.name())?))
            }
            Self::Keep => {
                let (a, b) = Cutting::KEEP;
                let now = i32::from(style.cutting.keep);
                Edit::Knob(Knob::Keep(to(now, 5, (a.into(), b.into())) as u8))
            }
            Self::Fade => Edit::Fade(to(style.fade.into(), 5, (0, 2000)) as u16),
            Self::Sense => Edit::Sense(to(style.sense.into(), 5, (0, 100)) as u8),
        })
    }
}
/// The command that gives all that is selected a mode.
pub fn mode_id(mode: Mode) -> &'static str {
    match mode {
        Mode::Stretch => "stretch.mode-stretch",
        Mode::Raw => "stretch.mode-raw",
        Mode::Slice => "stretch.mode-slice",
        Mode::Grain => "stretch.mode-grain",
        Mode::Mix => "stretch.mode-mix",
        Mode::Voice => "stretch.mode-voice",
        Mode::Light => "stretch.mode-light",
        Mode::Cycle => "stretch.mode-cycle",
        Mode::Hits => "stretch.mode-hits",
    }
}
/// Two letters that tell a mode where its name has no room.
pub fn sign(mode: Mode) -> &'static str {
    match mode {
        Mode::Stretch => "St",
        Mode::Raw => "Ra",
        Mode::Slice => "Sl",
        Mode::Grain => "Gr",
        Mode::Mix => "Mx",
        Mode::Voice => "Vo",
        Mode::Light => "Li",
        Mode::Cycle => "Cy",
        Mode::Hits => "Hi",
    }
}
/// The mode of a clip that is stretched: that of its events if all agree.
pub fn mode_of(c: &Audio) -> Option<Result<Mode, ()>> {
    let mut all = c.pieces().iter().filter_map(|e| e.elastic.as_ref());
    let first = all.next()?.style().mode;
    let same = all.all(|w| w.style().mode == first);
    Some(if same { Ok(first) } else { Err(()) })
}

/// What to expect of a mode, for the foot of the page.
fn more(mode: Mode) -> &'static str {
    match mode {
        Mode::Stretch => "Stretches between attacks. A chord held under hits is steadier in Mix",
        Mode::Raw => "Like tape: pitch follows the speed and the tempo, and cannot be set",
        Mode::Slice => "Cuts at attacks and moves the slices. Gaps are silent or repeat the end",
        Mode::Grain => "Repeats or skips short pieces. Only warp markers are kept in place",
        Mode::Mix => "Holds chords under drums and keeps the stereo image. Takes the most work",
        Mode::Voice => "Repeats or skips whole periods of the voice. Not meant for chords",
        Mode::Light => "Joins long pieces where they match. Mix is steadier on dense chords",
        Mode::Cycle => "The length of the cycle is heard as a hum, or as the note it is tuned to",
        Mode::Hits => "Cuts at attacks. Each slice is held, looped or faded out, or cut short",
    }
}

/// One line of the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    Mode(Mode),
    Setting(Setting),
    /// What new clips are stretched with.
    Usual,
}
impl Row {
    pub fn id(self) -> &'static str {
        match self {
            Self::Mode(m) => mode_id(m),
            Self::Setting(s) => s.id(),
            Self::Usual => "stretch.usual",
        }
    }
    pub fn about(self) -> &'static str {
        match self {
            Self::Mode(m) => more(m),
            Self::Setting(s) => s.about(),
            Self::Usual => "The mode of clips in this project that were never stretched",
        }
    }
}

type Later = Box<dyn FnOnce(&mut Studio) -> Result<()>>;
#[derive(Default)]
pub struct Page {
    pub open: bool,
    pub focus: bool,
    row: usize,
    /// Goes on once no stretched audio is awaited any more.
    later: Option<Later>,
    /// Clips that the next edit is about, if not the one on show.
    over: Option<Vec<(usize, Audio)>>,
}

impl Studio {
    pub fn stretch_page(&self) -> &Page {
        &self.shape
    }
    /// The page is on the screen, and has the keys.
    pub(super) fn stretch_focus(&self) -> bool {
        self.shape.open && self.shape.focus && self.stretch_shown()
    }
    /// The page is on the screen.
    pub fn stretch_shown(&self) -> bool {
        let help = match self.events_shown() {
            true => self.event_desk().help,
            false => self.wave.help,
        };
        self.shape.open && (self.events_shown() || self.wave_shown()) && !help
    }
    /// The map that the page shows: of the first of what it is about.
    pub fn stretch_map(&self) -> Option<Warp> {
        if self.events_shown() {
            return Some(self.events_map().ok()?.1);
        }
        let c = self.wave_clip()?;
        if c.reel.is_some() {
            return Some(self.events_map().ok()?.1);
        }
        self.wave.map(c)
    }
    /// Audio clips that are selected together, if there are several.
    fn stretch_clips(&self) -> Vec<(usize, usize)> {
        let mut all = self.picked();
        all.retain(|(i, k)| {
            let t = self.now.session.tracks.get(*i);
            t.is_some_and(|t| t.sound_at(*k))
        });
        let events = self.events_shown() && !self.event_desk().picks.is_empty();
        match all.len() > 1 && !events {
            true => all,
            false => vec![],
        }
    }
    /// What an edit here is about.
    pub fn stretch_scope(&self) -> String {
        let many = self.stretch_clips().len();
        let picks = self.event_desk().picks.len();
        match (many, self.events_shown(), picks) {
            (2.., ..) => format!("{many} clips"),
            (_, true, 0) => "All events".into(),
            (_, true, 1) => "1 event".into(),
            (_, true, n) => format!("{n} events"),
            _ => "This clip".into(),
        }
    }
    pub fn stretch_rows(&self) -> Vec<Row> {
        let mode = self.stretch_map().map(|w| w.style().mode);
        let own = mode.map_or(&[][..], Setting::of);
        let modes = Mode::ALL.into_iter().map(Row::Mode);
        let own = own.iter().map(|s| Row::Setting(*s));
        modes.chain(own).chain([Row::Usual]).collect()
    }
    pub fn stretch_row(&self) -> usize {
        self.shape.row.min(self.stretch_rows().len() - 1)
    }
    /// The page has the keys, at the row of a command.
    pub(super) fn stretch_go(&mut self, id: &str) -> Result<()> {
        let i = self.stretch_rows().iter().position(|r| r.id() == id);
        self.shape.row = i.context("This is no longer there")?;
        self.focus_panel();
        (self.arrange.focus, self.shape.focus) = (false, true);
        Ok(())
    }
    fn stretch_mark(&mut self, row: Row) {
        if let Some(i) = self.stretch_rows().iter().position(|r| *r == row) {
            self.shape.row = i;
        }
    }

    // ------------------------------------------------------------- commands

    /// Why the stretch of what is selected cannot change now.
    pub(super) fn stretch_refusal(&self) -> Option<&'static str> {
        if self.live.running {
            return Some(commands::LIVE);
        }
        if self.capturing() {
            return Some(commands::TAKING);
        }
        if self.carried_desk().learning() {
            return Some(AHEAD);
        }
        let none = self.wave_clip().is_none() && self.stretch_clips().is_empty();
        let slot = self.events_shown() && self.events_map().is_ok();
        (none && !slot).then_some("Select an audio clip first")
    }
    /// The same for one setting, which not every mode has.
    fn stretch_lacks(&self, what: Setting) -> Option<&'static str> {
        self.stretch_refusal().or_else(|| match self.stretch_map() {
            Some(w) if what.moved(&w) => Some(CURVED),
            Some(w) if Setting::of(w.style().mode).contains(&what) => None,
            Some(_) => Some(what.needs()),
            None => Some("Select an audio clip first"),
        })
    }
    /// Open the page and give it the keys, or give them back.
    fn stretch_toggle(&mut self) -> Result<()> {
        if self.stretch_shown() {
            self.shape.focus ^= true;
            return Ok(());
        }
        if !self.events_shown() && !self.wave_shown() || self.layout.mixing() {
            self.action(Tab(super::Tab::Notes))?;
        }
        ensure!(
            self.events_shown() || self.wave_shown(),
            "Select an audio clip first"
        );
        self.wave.help = false;
        self.events_help_off();
        self.arrange.focus = false;
        self.inspector.focus = false;
        // One page at a time, and only the page of curves draws them.
        if self.event_desk().panel == events::Side::Curves {
            self.events.panel = events::Side::Event;
            self.carried_turned();
        }
        (self.shape.open, self.shape.focus) = (true, true);
        if let Some(w) = self.stretch_map() {
            self.stretch_mark(Row::Mode(w.style().mode));
        }
        self.status = "Up and Down mark a row   •   Enter uses it   •   Esc closes".into();
        Ok(())
    }
    fn stretch_close(&mut self) -> Result<()> {
        self.stretch_leave();
        Ok(())
    }
    /// Another page takes its place.
    pub(super) fn stretch_leave(&mut self) {
        (self.shape.open, self.shape.focus) = (false, false);
    }
    fn stretch_move(&mut self, d: i32) -> Result<()> {
        let n = self.stretch_rows().len() as i32;
        self.shape.row = (self.stretch_row() as i32 + d).rem_euclid(n) as usize;
        Ok(())
    }
    /// Use the marked row, or turn it down.
    fn stretch_use(&mut self, d: i32) -> Result<()> {
        match self.stretch_rows()[self.stretch_row()] {
            Row::Mode(m) => self.stretch_mode(m),
            Row::Setting(s) => self.stretch_turn(s, d),
            Row::Usual => self.stretch_usual(d),
        }
    }
    /// Left and right, which only turn what has more and less.
    fn stretch_side(&mut self, d: i32) -> Result<()> {
        match self.stretch_rows()[self.stretch_row()] {
            Row::Mode(_) => Ok(()),
            _ => self.stretch_use(d),
        }
    }
    /// Give everything that is selected this mode.
    pub(super) fn stretch_mode(&mut self, mode: Mode) -> Result<()> {
        let done = format!("{}   •   {}", mode.name(), mode.about());
        self.stretch_all(Edit::Mode(mode), None, done)?;
        self.stretch_mark(Row::Mode(mode));
        Ok(())
    }
    fn stretch_turn(&mut self, what: Setting, d: i32) -> Result<()> {
        if let Some(why) = self.stretch_refusal() {
            anyhow::bail!(why);
        }
        let w = self.stretch_map().context("Select an audio clip first")?;
        ensure!(!what.moved(&w), CURVED);
        ensure!(Setting::of(w.style().mode).contains(&what), what.needs());
        let edit = what.turned(&w, d)?;
        let new = w.clone().styled(what.after(&w, &edit));
        let mut done = format!("{} {}", what.name(), what.value(&new));
        if let (Setting::Formant, Edit::Formant(to)) = (what, &edit) {
            done = format!("{} {:+.2} st", what.name(), f64::from(*to) / 100.);
        }
        self.stretch_all(edit, Some(what), done)?;
        self.stretch_mark(Row::Setting(what));
        Ok(())
    }
    /// The mode of clips that have not been stretched yet.
    fn stretch_usual(&mut self, d: i32) -> Result<()> {
        self.editable()?;
        self.finish_write();
        let base = self.now.clone();
        let now = self.now.session.usual_mode();
        let mode = choices::turn(&Mode::ALL, &now, d.signum(), |m| m.name())?;
        // The one it has anyway needs no word in the file.
        self.now.session.stretching = Some(mode).filter(|m| *m != Style::fresh().mode);
        self.wave.usual = self.now.session.stretching;
        self.saying = Some("Set the stretch mode of new clips".into());
        self.commit(base);
        self.saying = None;
        self.stretch_mark(Row::Usual);
        self.status = format!(
            "New clips stretch in {}   •   {}",
            mode.name(),
            mode.about()
        );
        Ok(())
    }
    /// One edit of all that is selected. With a setting, only of what has it.
    fn stretch_all(&mut self, edit: Edit, only: Option<Setting>, done: String) -> Result<()> {
        if let Some(why) = self.stretch_refusal() {
            anyhow::bail!(why);
        }
        let mut clips = self.stretch_clips();
        if clips.is_empty() {
            let done = format!("{done}   •   Ctrl+Z to undo");
            return self.wave_warp(edit, "Stretching", done);
        }
        let has = |e: &Audio| match only {
            None => true,
            Some(s) => {
                let w = self.now.session.warp_of(e);
                w.is_ok_and(|w| Setting::of(w.style().mode).contains(&s))
            }
        };
        let tracks = &self.now.session.tracks;
        clips.retain(|(i, k)| tracks[*i].lane.clips[*k].pieces().iter().any(has));
        let over = clips
            .iter()
            .map(|(i, k)| (*i, tracks[*i].lane.clips[*k].clone()));
        self.shape.over = Some(over.collect());
        let n = clips.len();
        let work = move |s: &Session, progress: &session::stretch::Progress| {
            let mut new = s.clone();
            for &(track, clip) in &clips {
                let c = new.tracks[track].lane.clips[clip].clone();
                if c.reel.is_none() {
                    let one = new.warped(track, clip, std::slice::from_ref(&edit), progress)?;
                    new.adopt(one)?;
                    continue;
                }
                let mut picks = vec![];
                for (k, e) in c.pieces().iter().enumerate() {
                    let w = new.warp_of(e)?;
                    if only.is_none_or(|s| Setting::of(w.style().mode).contains(&s)) {
                        picks.push(k);
                    }
                }
                let (place, op) = (
                    crate::session::takes::Place::Clip(clip),
                    Op::Warp(vec![edit.clone()]),
                );
                new.edit_events(track, place, &picks, &op, progress)?;
            }
            new.check_whole()?;
            let mut all: Vec<usize> = clips.iter().map(|c| c.0).collect();
            all.dedup();
            let pair = |i: usize| (i, s.tracks[i].clone(), new.tracks[i].clone());
            let all: Vec<_> = all.into_iter().map(pair).collect();
            let apply = move |r: &mut Revision| {
                for (i, old, _) in &all {
                    let now = r.session.tracks.get(*i);
                    let same = now.is_some_and(|t| {
                        t.lane.clips == old.lane.clips && t.same_audio(old)
                    });
                    ensure!(same, "The clips changed meanwhile. Repeat the edit");
                }
                for (i, _, new) in all {
                    r.session.tracks[i].take_sound(new);
                }
                Ok(())
            };
            Ok(Box::new(apply) as clip::Apply)
        };
        self.wave_submit(clip::Task {
            work: Box::new(work),
            doing: "Stretching",
            done: format!("{n} clips: {done}   •   Ctrl+Z to undo"),
            shown: None,
            tempo: None,
        })
    }

    // ----------------------------------------------------------- inspector

    /// The chosen events, by number, with the maps that they are stretched by.
    pub(super) fn stretch_chosen(&self) -> Vec<(usize, Warp)> {
        if !(self.events_shown() || self.events_focused()) || self.layout.mixing() {
            return vec![];
        }
        let Ok(s) = self.events_scene() else {
            return vec![];
        };
        let picks = self.event_desk().picks.iter();
        let map = |k: &usize| Some((*k, self.now.session.warp_of(s.events().get(*k)?).ok()?));
        picks.filter_map(map).collect()
    }
    /// Their mode and what it can be told, as rows of the inspector. Events in
    /// other modes only count for what theirs has too.
    pub(super) fn stretch_values(&self) -> Vec<(Field, &'static str, (String, bool), bool)> {
        let all = self.stretch_chosen();
        let Some(first) = all.first().map(|w| w.1.style().mode) else {
            return vec![];
        };
        let modes = all.iter().map(|w| w.1.style().mode);
        let mode = agree(modes, |m| m.name().into());
        let mut rows = vec![(Field::Stretch, "Mode", mode, false)];
        for s in Setting::of(first) {
            let own = all.iter().map(|w| &w.1);
            let own = own.filter(|w| Setting::of(w.style().mode).contains(s));
            let value = agree(own.map(|w| s.value(w)), String::clone);
            rows.push((Field::Shape(*s), s.name(), value, s.typed()));
        }
        rows
    }
    /// A setting of the chosen events, from the inspector.
    pub(super) fn stretch_inspect(&mut self, what: Setting, change: &Change) -> Result<()> {
        let (text, add) = match change {
            Change::Step(d, _) => return self.stretch_turn(what, *d),
            Change::Set(text) => (text, false),
            Change::Add(text) => (text, true),
        };
        if let Some(why) = self.stretch_refusal() {
            anyhow::bail!(why);
        }
        self.release()?;
        let mut all: Vec<(Edit, Vec<usize>)> = vec![];
        for (k, w) in self.stretch_chosen() {
            if !Setting::of(w.style().mode).contains(&what) {
                continue;
            }
            ensure!(!what.moved(&w), CURVED);
            let Some(edit) = what.entered(&w, text, add)? else {
                continue;
            };
            match all.iter_mut().find(|(e, _)| *e == edit) {
                Some((_, events)) => events.push(k),
                None => all.push((edit, vec![k])),
            }
        }
        ensure!(!all.is_empty(), "None of the chosen events has an amount here");
        let steps = all.into_iter().map(|(e, k)| (k, Op::Warp(vec![e])));
        let done = format!("{} changed", what.name());
        self.events_run(steps.collect(), "Stretching", done)
    }
    /// The next edit that is handed in is about these clips.
    pub(super) fn stretch_about(&mut self, clips: Vec<(usize, Audio)>) {
        self.shape.over = Some(clips);
    }
    /// Clips of the arrangement that the edit now handed in is about. One of
    /// the `tempo` is about all that follow it.
    pub(super) fn stretch_over(&mut self, tempo: bool) -> Vec<(usize, Audio)> {
        if let Some(over) = self.shape.over.take() {
            return over;
        }
        if tempo {
            let tracks = self.now.session.tracks.iter().enumerate();
            let clips = tracks.flat_map(|(i, t)| t.lane.clips.iter().map(move |c| (i, c)));
            let follows = |e: &Audio| e.elastic.as_ref().is_some_and(|w| w.beats().is_some());
            let all = clips.filter(|(_, c)| c.pieces().iter().any(follows));
            return all.map(|(i, c)| (i, c.clone())).collect();
        }
        match self.events_host() {
            Some((_, crate::session::takes::Place::Slot(_))) if self.events_shown() => vec![],
            _ => {
                let own = self.wave_clip().map(|c| (self.now.track, c.clone()));
                own.into_iter().collect()
            }
        }
    }

    // ---------------------------------------------------------------- waiting

    /// Audio that is still being stretched belongs into every file, so what
    /// writes one waits for it. True if `then` goes on later.
    pub(super) fn stretch_first(
        &mut self,
        then: impl FnOnce(&mut Studio) -> Result<()> + 'static,
    ) -> Result<bool> {
        if !self.wave.working() {
            return Ok(false);
        }
        ensure!(
            self.shape.later.is_none(),
            "Something waits for stretched audio already. Esc cancels both"
        );
        self.shape.later = Some(Box::new(then));
        self.status = "Goes on once the stretched audio is ready   •   Esc cancels".into();
        Ok(true)
    }
    /// Whatever waited goes on, unless its audio did not come.
    pub(super) fn stretch_tick(&mut self, well: bool) -> Result<()> {
        if self.shape.later.is_none() || self.wave.working() && well {
            return Ok(());
        }
        let Some(later) = self.shape.later.take().filter(|_| well) else {
            return Ok(());
        };
        later(self)
    }
    pub(super) fn stretch_drop(&mut self) {
        self.shape.later = None;
    }
    #[cfg(test)]
    pub(super) fn stretch_waits(&self) -> bool {
        self.shape.later.is_some()
    }
}
impl Setting {
    /// The style that an edit of this setting leads to.
    fn after(self, w: &Warp, edit: &Edit) -> Style {
        let mut style = w.style();
        match *edit {
            Edit::Formants(on) => style.formants = on,
            Edit::Tail(t) => style.tail = t,
            Edit::Fade(ms) => style.fade = ms,
            Edit::Sense(x) => style.sense = x,
            Edit::Knob(k) => style.turn(k),
            _ => {}
        }
        style
    }
}
/// What the one key for it does to a map, and the words for that.
pub(super) fn option_edit(w: &Warp, d: i32) -> Result<(Edit, &'static str)> {
    let style = w.style();
    let what = Setting::main(style.mode).context(NO_OPTION)?;
    let edit = what.turned(w, d)?;
    use session::stretch::Tail;
    let says = match edit {
        Edit::Tail(Tail::Silent) => "Gaps after slices stay silent",
        Edit::Tail(Tail::Loop) => "Gaps repeat the end of the slice",
        Edit::Tail(Tail::PingPong) => "Gaps play the end of the slice back and forth",
        Edit::Formants(true) => "Formants held   •   For one voice at a time",
        Edit::Formants(false) => "Formants move with the pitch",
        Edit::Knob(Knob::Follow(true)) => "Cycles get shorter as the pitch goes up",
        Edit::Knob(Knob::Follow(false)) => "Cycles keep their length at any pitch",
        Edit::Knob(Knob::After(After::Fade)) => "Slices fade out after what is kept",
        Edit::Knob(Knob::After(After::Hold)) => "Slices hold their last sound",
        Edit::Knob(Knob::After(After::Loop)) => "Slices repeat their end",
        Edit::Knob(Knob::After(After::PingPong)) => "Slices play their end back and forth",
        _ => "Option changed",
    };
    Ok((edit, says))
}
/// Why the one key for it does nothing in a mode.
pub(super) const NO_OPTION: &str = "This mode has no such option. See Stretch modes and settings";

// ------------------------------------------------------------------- registry

type Do = fn(&mut Studio) -> Result<()>;
type Why = fn(&Studio) -> Option<&'static str>;
#[rustfmt::skip]
const MODES: [(Mode, &str, Do); 9] = [
    (Mode::Stretch, "Set all selected to Stretch", |a| a.stretch_mode(Mode::Stretch)),
    (Mode::Raw, "Set all selected to Raw", |a| a.stretch_mode(Mode::Raw)),
    (Mode::Slice, "Set all selected to Slice", |a| a.stretch_mode(Mode::Slice)),
    (Mode::Grain, "Set all selected to Grain", |a| a.stretch_mode(Mode::Grain)),
    (Mode::Mix, "Set all selected to Mix", |a| a.stretch_mode(Mode::Mix)),
    (Mode::Voice, "Set all selected to Voice", |a| a.stretch_mode(Mode::Voice)),
    (Mode::Light, "Set all selected to Light", |a| a.stretch_mode(Mode::Light)),
    (Mode::Cycle, "Set all selected to Cycle", |a| a.stretch_mode(Mode::Cycle)),
    (Mode::Hits, "Set all selected to Hits", |a| a.stretch_mode(Mode::Hits)),
];
#[rustfmt::skip]
const SETTINGS: [(Setting, &str, &str, Do, Do, Why); 11] = [
    (Setting::Formants, "Stretch: formants", "Stretch: formants, back", |a| a.stretch_turn(Setting::Formants, 1), |a| a.stretch_turn(Setting::Formants, -1), |a| a.stretch_lacks(Setting::Formants)),
    (Setting::Formant, "Stretch: formants up", "Stretch: formants down", |a| a.stretch_turn(Setting::Formant, 1), |a| a.stretch_turn(Setting::Formant, -1), |a| a.stretch_lacks(Setting::Formant)),
    (Setting::Gaps, "Stretch: gaps", "Stretch: gaps, back", |a| a.stretch_turn(Setting::Gaps, 1), |a| a.stretch_turn(Setting::Gaps, -1), |a| a.stretch_lacks(Setting::Gaps)),
    (Setting::Length, "Stretch: longer cycle", "Stretch: shorter cycle", |a| a.stretch_turn(Setting::Length, 1), |a| a.stretch_turn(Setting::Length, -1), |a| a.stretch_lacks(Setting::Length)),
    (Setting::Note, "Stretch: cycle note up", "Stretch: cycle note down", |a| a.stretch_turn(Setting::Note, 1), |a| a.stretch_turn(Setting::Note, -1), |a| a.stretch_lacks(Setting::Note)),
    (Setting::Blend, "Stretch: more cycle crossfade", "Stretch: less cycle crossfade", |a| a.stretch_turn(Setting::Blend, 1), |a| a.stretch_turn(Setting::Blend, -1), |a| a.stretch_lacks(Setting::Blend)),
    (Setting::Follow, "Stretch: cycle with pitch", "Stretch: cycle with pitch, back", |a| a.stretch_turn(Setting::Follow, 1), |a| a.stretch_turn(Setting::Follow, -1), |a| a.stretch_lacks(Setting::Follow)),
    (Setting::After, "Stretch: tail of slices", "Stretch: tail of slices, back", |a| a.stretch_turn(Setting::After, 1), |a| a.stretch_turn(Setting::After, -1), |a| a.stretch_lacks(Setting::After)),
    (Setting::Keep, "Stretch: keep more of slices", "Stretch: keep less of slices", |a| a.stretch_turn(Setting::Keep, 1), |a| a.stretch_turn(Setting::Keep, -1), |a| a.stretch_lacks(Setting::Keep)),
    (Setting::Fade, "Stretch: longer slice fade", "Stretch: shorter slice fade", |a| a.stretch_turn(Setting::Fade, 1), |a| a.stretch_turn(Setting::Fade, -1), |a| a.stretch_lacks(Setting::Fade)),
    (Setting::Sense, "Stretch: more sensitive", "Stretch: less sensitive", |a| a.stretch_turn(Setting::Sense, 1), |a| a.stretch_turn(Setting::Sense, -1), |a| a.stretch_lacks(Setting::Sense)),
];
#[rustfmt::skip]
pub(super) fn register(r: &mut Rows) {
    use Run::Call;
    r.section("Stretch modes", Place::Global, 0);
    r.add("stretch.page", &[], "Stretch modes and settings", "Open the page with every stretch mode beside the clip and give it the keys, or give them back", Call(Studio::stretch_toggle)).when(Studio::stretch_refusal);
    for (mode, name, run) in MODES {
        r.add(mode_id(mode), &[], name, mode.about(), Call(run)).when(Studio::stretch_refusal);
    }
    for (what, up, down, raise, lower, why) in SETTINGS {
        r.add(what.id(), &[], up, what.about(), Call(raise)).when(why);
        let row = r.add("", &[], down, what.about(), Call(lower));
        row.when(why).id = format!("{}.lower", what.id()).into();
    }
    let usual = Row::Usual.about();
    let busy = |a: &Studio| a.capturing().then_some(commands::TAKING).or(a.live.running.then_some(commands::LIVE));
    r.add("stretch.usual", &[], "Next stretch mode for new clips", usual, Call(|a| a.stretch_usual(1))).when(busy);
    r.add("stretch.usual.lower", &[], "Previous stretch mode for new clips", usual, Call(|a| a.stretch_usual(-1))).when(busy);
    r.section("Stretch page", Place::Stretch, 0);
    r.add("stretch.down", &["Down"], "Next row", "Mark the row below", Call(|a| a.stretch_move(1))).repeats();
    r.add("stretch.up", &["Up"], "Previous row", "Mark the row above", Call(|a| a.stretch_move(-1))).repeats();
    r.add("stretch.raise", &["Right"], "Raise marked setting", "Raise the setting on the marked row, or take the next choice", Call(|a| a.stretch_side(1))).repeats();
    r.add("stretch.lower", &["Left"], "Lower marked setting", "Lower the setting on the marked row, or go back one choice", Call(|a| a.stretch_side(-1))).repeats();
    r.add("stretch.use", &["Enter", "Keypad Enter"], "Use marked row", "Stretch in the marked mode, or raise the marked setting", Call(|a| a.stretch_use(1)));
    r.add("stretch.curve", &["C"], "Draw curve of marked setting", "Show the curve that moves the marked setting while the clip plays, and give it the keys", Call(Studio::stretch_curve)).when(Studio::stretch_uncurved).loose(super::keymap::SHIFT);
    r.add("stretch.close", &["Esc"], "Close stretch page", "Show the values of the clip again", Call(Studio::stretch_close)).loose(super::keymap::SHIFT);
}

#[cfg(test)]
#[path = "stretch/tests.rs"]
mod tests;

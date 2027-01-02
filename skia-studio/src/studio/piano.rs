// SPDX-License-Identifier: GPL-3.0-or-later
//! Playing without a MIDI keyboard. Two rows of letter keys become a piano,
//! and a panel of drawn keys plays with the pointer. Both feed the same place
//! that MIDI ports feed, so the instrument of the selected track sounds, note
//! effects work and takes hear them like any other keyboard.
//!
//! The rows go by where a key is and not by what is printed on it, so the
//! fingering is the same on every layout:
//! ```text
//!    W E   T Y U   O P
//!   A S D F G H J K L ; '      Z X octave   C V velocity
//! ```
use super::*;
use sdl2::keyboard::Scancode as S;
use session::LiveMidi;

/// Stands for a port that every track listens to.
pub const SLOT: usize = usize::MAX;
const CHANNEL: u8 = 0;
/// Keys of the rows, from the C of the chosen octave up.
const ROWS: [S; 18] = [
    S::A,
    S::W,
    S::S,
    S::E,
    S::D,
    S::F,
    S::T,
    S::G,
    S::Y,
    S::H,
    S::U,
    S::J,
    S::K,
    S::O,
    S::L,
    S::P,
    S::Semicolon,
    S::Apostrophe,
];
const SOFTEST: u8 = 8;

/// Parts of the panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The keys themselves.
    Keys,
    /// Letters play, or do not.
    Letters,
    Latch,
    /// Moves the panel's range by octaves, and changes how many it shows.
    Low(i8),
    Wide(i8),
    /// The octave and velocity of the letters.
    Octave(i8),
    Loud(i8),
    Close,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Finger {
    Letter(S),
    Pointer,
    /// One of several on a touch screen.
    Touch(crate::touch::Id),
}
/// Where the drawn keys are, shared by drawing and by the pointer.
#[derive(Clone, Copy, Debug)]
pub struct Keys {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// Lowest C, and the number of octaves. One more C ends the row.
    pub low: u8,
    pub octaves: u8,
}
impl Keys {
    /// Black keys are this much of a white one, and of its length.
    const NARROW: f32 = 0.6;
    const SHORT: f32 = 0.62;

    pub fn last(&self) -> u8 {
        (self.low as u32 + self.octaves as u32 * 12).min(127) as u8
    }
    pub fn whites(&self) -> f32 {
        let all = (self.low..=self.last()).filter(|k| !black(*k)).count();
        all.max(1) as f32
    }
    /// Left edge, width and height of a key.
    pub fn place(&self, key: u8) -> (f32, f32, f32) {
        let each = self.w / self.whites();
        let before = (self.low..key).filter(|k| !black(*k)).count() as f32;
        match black(key) {
            false => (self.x + before * each, each, self.h),
            true => {
                let w = each * Self::NARROW;
                (self.x + before * each - w / 2., w, self.h * Self::SHORT)
            }
        }
    }
    /// The key at a point, with its velocity: soft at the top of a key, loud
    /// at its lower end.
    pub fn at(&self, x: f32, y: f32) -> Option<(u8, u8)> {
        if x < self.x || x >= self.x + self.w || y < self.y || y >= self.y + self.h {
            return None;
        }
        let over = |k: &u8| {
            let (kx, kw, kh) = self.place(*k);
            x >= kx && x < kx + kw && y < self.y + kh
        };
        let all = self.low..=self.last();
        let found = all.clone().filter(|k| black(*k)).find(over);
        let key = found.or_else(|| all.filter(|k| !black(*k)).find(over))?;
        let part = (y - self.y) / self.place(key).2;
        Some((key, (20. + part * 107.).round().clamp(1., 127.) as u8))
    }
}
pub fn black(key: u8) -> bool {
    matches!(key % 12, 1 | 3 | 6 | 8 | 10)
}

pub struct Piano {
    /// Letters play notes.
    pub on: bool,
    /// The panel with keys is shown.
    pub panel: bool,
    /// Notes go on after the key was let go.
    pub latch: bool,
    /// Octave of the leftmost letter. 4 begins at middle C.
    pub octave: u8,
    pub velocity: u8,
    down: Vec<(Finger, u8)>,
    latched: Vec<u8>,
    queue: Vec<(Instant, LiveMidi, usize)>,
    /// Keys that MIDI ports hold down, by channel.
    heard: Vec<(u8, u8)>,
    /// The output could not be opened. It is not tried for every note.
    mute: bool,
    /// How fast the key under the pointer would come up, from where the
    /// pointer is on it.
    rise: Option<u8>,
    /// Stands in for the time in tests.
    #[cfg(test)]
    pub(super) clock: Option<Instant>,
}
impl Default for Piano {
    fn default() -> Self {
        Self {
            on: false,
            panel: false,
            latch: false,
            octave: 4,
            velocity: 96,
            down: vec![],
            latched: vec![],
            queue: vec![],
            heard: vec![],
            mute: false,
            rise: None,
            #[cfg(test)]
            clock: None,
        }
    }
}
impl Piano {
    pub fn octave_name(&self) -> String {
        // The same names as in the piano roll: 60 is C4.
        told!("C{octave}", octave = self.octave)
    }
    fn base(&self) -> u8 {
        (self.octave + 1) * 12
    }
    /// The letter of a key, as far as the rows reach.
    pub fn letter(&self, key: u8) -> Option<&'static str> {
        let k = key.checked_sub(self.base())? as usize;
        const NAMES: [&str; 18] = [
            "A", "W", "S", "E", "D", "F", "T", "G", "Y", "H", "U", "J", "K", "O", "L", "P", ";",
            "'",
        ];
        NAMES.get(k).copied().filter(|_| self.on)
    }
    /// Whether a key is held or latched here, or held on a MIDI keyboard.
    pub fn lit(&self, key: u8) -> bool {
        self.holds(key) || self.heard.iter().any(|h| h.1 == key)
    }
    fn holds(&self, key: u8) -> bool {
        self.down.iter().any(|d| d.1 == key) || self.latched.contains(&key)
    }
    pub fn holding(&self) -> bool {
        !self.down.is_empty() || !self.latched.is_empty()
    }
    fn say(&mut self, message: LiveMidi) {
        #[cfg(test)]
        let now = self.clock.unwrap_or_else(Instant::now);
        #[cfg(not(test))]
        let now = Instant::now();
        self.queue.push((now, message, SLOT));
    }
    /// What was played since the last call, as if from a port.
    pub(super) fn drain(&mut self) -> impl Iterator<Item = (Instant, LiveMidi, usize)> {
        std::mem::take(&mut self.queue).into_iter()
    }
    pub(super) fn press(&mut self, finger: Finger, key: u8, velocity: u8) {
        self.lift(finger);
        if self.latch && self.latched.contains(&key) {
            // Playing a latched note again ends it.
            self.latched.retain(|k| *k != key);
            self.say(LiveMidi::Off {
                channel: CHANNEL,
                key,
            });
            return;
        }
        let sounds = self.holds(key);
        self.down.push((finger, key));
        if sounds {
            return;
        }
        self.say(LiveMidi::On {
            channel: CHANNEL,
            key,
            velocity,
        });
    }
    /// Whether this finger was the first on its key, and so has its note.
    pub(super) fn leads(&self, finger: Finger, key: u8) -> bool {
        self.down.iter().find(|d| d.1 == key).is_some_and(|d| d.0 == finger)
    }
    /// The pitch, timbre or pressure of one note that is held.
    pub(super) fn express(&mut self, key: u8, lane: session::expression::Lane, value: i16) {
        self.say(LiveMidi::Express {
            channel: CHANNEL,
            key,
            lane,
            value,
        });
    }
    pub(super) fn lift(&mut self, finger: Finger) {
        let Some(i) = self.down.iter().position(|d| d.0 == finger) else {
            return;
        };
        let key = self.down.remove(i).1;
        if self.latch && !self.latched.contains(&key) {
            self.latched.push(key);
        }
        let rise = self.rise.take().filter(|_| finger == Finger::Pointer);
        if !self.holds(key) {
            if let Some(m) = rise.and_then(|v| LiveMidi::lift(CHANNEL, key, v)) {
                self.say(m);
            }
            self.say(LiveMidi::Off {
                channel: CHANNEL,
                key,
            });
        }
    }
    /// Let go of everything.
    fn quiet(&mut self) {
        let mut keys: Vec<u8> = self.down.drain(..).map(|d| d.1).collect();
        keys.append(&mut self.latched);
        keys.sort_unstable();
        keys.dedup();
        for key in keys {
            self.say(LiveMidi::Off {
                channel: CHANNEL,
                key,
            });
        }
    }
    /// Keep in mind which keys of a MIDI keyboard are down.
    pub(super) fn watch(&mut self, message: LiveMidi, slot: usize) {
        if slot == SLOT {
            return;
        }
        match message {
            LiveMidi::On {
                channel,
                key,
                velocity: 1..,
            } => {
                if !self.heard.contains(&(channel, key)) {
                    self.heard.push((channel, key));
                }
            }
            LiveMidi::On { channel, key, .. } | LiveMidi::Off { channel, key } => {
                self.heard.retain(|h| *h != (channel, key));
            }
            LiveMidi::Control {
                channel,
                control: 120..,
                ..
            } => self.heard.retain(|h| h.0 != channel),
            _ => {}
        }
    }
    pub(super) fn unheard(&mut self) {
        self.heard.clear();
    }
}

impl Studio {
    /// Height the panel takes above the status line.
    pub fn piano_room(&self) -> f32 {
        let keys = match self.playing.panel && !self.windows.shared() {
            true => crate::workspace::PIANO,
            false => 0.,
        };
        // The bar of pinned commands goes round all panes as well.
        let pins = if self.windows.shared() { 0. } else { self.pins_room() };
        keys + pins + self.touch_strip()
    }
    /// Turn the letters into a piano, or back into shortcuts.
    pub fn piano_toggle(&mut self) -> Result<()> {
        self.playing.on = !self.playing.on;
        self.playing.mute = false;
        if self.playing.on {
            let track = self.now.session.tracks.get(self.now.track);
            let plays = track.is_some_and(|t| {
                let has = t.takes_notes() || t.lane.rigged().is_some_and(|r| r.plays());
                has && !t.lane.mute_keys()
            });
            self.status = match plays {
                true => say("Letters play notes   •   Z X octave, C V velocity, Esc ends").into(),
                false => say("Letters play a plain tone, as this track has no instrument").into(),
            };
        } else {
            self.playing.quiet();
            self.status = say("Letters are shortcuts again").into();
        }
        Ok(())
    }
    pub fn piano_panel(&mut self) -> Result<()> {
        self.playing.panel = !self.playing.panel;
        self.playing.mute = false;
        if !self.playing.panel {
            self.playing.lift(Finger::Pointer);
        }
        self.refresh_tools(self.desk.height);
        self.reveal_row(session::folders::Row::Track(self.now.track));
        self.status = match self.playing.panel {
            true => "Piano keys   •   Lower on a key is louder",
            false => "Piano keys hidden",
        }
        .into();
        Ok(())
    }
    pub fn piano_latch(&mut self) -> Result<()> {
        self.playing.latch = !self.playing.latch;
        if !self.playing.latch {
            for key in std::mem::take(&mut self.playing.latched) {
                if !self.playing.holds(key) {
                    self.playing.say(LiveMidi::Off {
                        channel: CHANNEL,
                        key,
                    });
                }
            }
        }
        self.status = match self.playing.latch {
            true => "Notes go on until they are played again",
            false => "Notes end with their keys",
        }
        .into();
        Ok(())
    }
    pub fn piano_octave(&mut self, d: i32) -> Result<()> {
        // Every letter stays within the keys that MIDI has.
        let next = (self.playing.octave as i32 + d).clamp(0, 8) as u8;
        self.playing.octave = next;
        self.status = said!("Letters begin at {octave_name}", octave_name = self.playing.octave_name());
        Ok(())
    }
    pub fn piano_velocity(&mut self, d: i32) -> Result<()> {
        let next = (self.playing.velocity as i32 + d).clamp(SOFTEST as i32, 127);
        self.playing.velocity = next as u8;
        self.status = said!("Letters play with velocity {next}", next);
        Ok(())
    }
    /// Move the range of the panel by octaves, or make it wider.
    pub fn piano_range(&mut self, low: i32, wide: i32) -> Result<()> {
        self.prefer(|s| {
            s.octaves = (s.octaves as i32 + wide).clamp(1, 7) as u8;
            let most = 10 - s.octaves as i32;
            s.low = (s.low as i32 + low).clamp(0, most) as u8;
        });
        let s = &self.prefs.set;
        self.status = said!(
            "Piano panel from C{what} over {with}",
            what = s.low as i32 - 1,
            with = arrange::count(s.octaves as usize, "octave")
        );
        Ok(())
    }
    /// A key as the keyboard has it, before any shortcut sees it. True if it
    /// played something and has no other meaning now. `held` says that Ctrl or
    /// Alt was down with it, which makes it a shortcut.
    pub fn piano_key(&mut self, code: Option<S>, down: bool, repeat: bool, held: bool) -> bool {
        let Some(code) = code else { return false };
        if !down {
            // Also when the letters were given back meanwhile.
            self.playing.lift(Finger::Letter(code));
            return false;
        }
        // Nothing behind the window of the browser is played, whatever lies on it.
        let taken = self.typing() || self.overlay() || self.browser_over();
        if !self.playing.on || taken || held {
            return false;
        }
        if code == S::Escape {
            use commands::Context::{Assigning, Help};
            if matches!(self.layers().first(), Some(Assigning | Help)) {
                // What was begun last ends first.
                return false;
            }
            let _ = self.piano_toggle();
            return true;
        }
        if let Some(n) = ROWS.iter().position(|s| *s == code) {
            if !repeat {
                let key = self.playing.base() as usize + n;
                let velocity = self.playing.velocity;
                if key < 128 {
                    self.piano_ready();
                    let finger = Finger::Letter(code);
                    self.playing.press(finger, key as u8, velocity);
                }
            }
            return true;
        }
        let _ = match code {
            S::Z => self.piano_octave(-1),
            S::X => self.piano_octave(1),
            S::C => self.piano_velocity(-8),
            S::V => self.piano_velocity(8),
            // Every other letter waits, so that nothing happens by a slip.
            S::Q | S::R | S::I | S::B | S::N | S::M => {
                self.status = say("Letters play notes now   •   Esc gives them back").into();
                Ok(())
            }
            _ => return false,
        };
        true
    }
    /// The window lost the keyboard, so no key will be seen to come up.
    pub fn piano_blur(&mut self) {
        while let Some((finger, _)) = self.playing.down.first().copied() {
            self.playing.lift(finger);
        }
    }
    /// Have an output ready for the notes.
    pub(super) fn piano_ready(&mut self) {
        // Tests must not open a sound card.
        #[cfg(test)]
        if self.silent_test() {
            return;
        }
        if self.playing.mute || self.hand_answers() || self.cue().is_some() {
            return;
        }
        match audio::audition::Cue::through(&self.rig(), self.now.session.chosen) {
            Ok(cue) => self.midi.idle_cue = Some(cue),
            Err(e) => {
                self.playing.mute = true;
                self.status = said!("No sound   •   {e:#}", e);
            }
        }
    }
    /// The monitor belongs to notes played here while there are any.
    pub(super) fn piano_tick(&mut self) {
        if (self.playing.on || self.playing.panel) && self.cue().is_some() {
            // An output that is in use is not closed for being idle.
            self.midi.listened();
        }
    }
    /// The key at a place, on the panel or on the page of keys.
    fn piano_at(&self, x: f32, y: f32) -> Option<(u8, u8)> {
        let all = [Action::Piano(Part::Keys), Action::Touch(touch::Part::Board)];
        all.into_iter().find_map(|a| self.board_of(a)?.at(x, y))
    }
    pub fn piano_shape(&self, x: f32, y: f32, w: f32, h: f32) -> Keys {
        shape(&self.prefs.set, x, y, w, h)
    }
    pub(super) fn piano_press(&mut self, part: Part, x: f32, y: f32) -> Result<()> {
        match part {
            Part::Keys => {
                let found = self.piano_at(x, y);
                if let Some((key, velocity)) = found {
                    self.piano_ready();
                    self.playing.press(Finger::Pointer, key, velocity);
                    self.playing.rise = Some(velocity);
                    self.say_key(key, velocity);
                }
                Ok(())
            }
            Part::Letters => self.piano_toggle(),
            Part::Latch => self.piano_latch(),
            Part::Low(d) => self.piano_range(d as i32, 0),
            Part::Wide(d) => self.piano_range(0, d as i32),
            Part::Octave(d) => self.piano_octave(d as i32),
            Part::Loud(d) => self.piano_velocity(d as i32 * 8),
            Part::Close => self.piano_panel(),
        }
    }
    pub(super) fn say_key(&mut self, key: u8, velocity: u8) {
        let name = name(key);
        self.status = said!("{name}   •   Velocity {velocity}", name, velocity);
    }
    /// Drag across the keys. True while the pointer plays.
    pub(super) fn piano_motion(&mut self, x: f32, y: f32) -> bool {
        let held = self.playing.down.iter().find(|d| d.0 == Finger::Pointer);
        let Some((_, now)) = held.copied() else {
            return false;
        };
        let found = self.piano_at(x, y);
        if let Some((_, velocity)) = found.filter(|f| f.0 == now) {
            self.playing.rise = Some(velocity);
        }
        if let Some((key, velocity)) = found.filter(|f| f.0 != now) {
            // Keys that are only passed over are not latched.
            let latch = std::mem::take(&mut self.playing.latch);
            self.playing.press(Finger::Pointer, key, velocity);
            self.playing.rise = Some(velocity);
            self.playing.latch = latch;
            self.say_key(key, velocity);
        }
        true
    }
    pub(super) fn piano_release(&mut self) {
        self.playing.lift(Finger::Pointer);
    }
    /// Silence everything, wherever it is held.
    pub(super) fn piano_quiet(&mut self) {
        self.playing.quiet();
        self.playing.unheard();
    }
}
/// C4 is middle C, as in the piano roll.
pub fn name(key: u8) -> String {
    const NAMES: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    told!("{what}{with}", what = NAMES[key as usize % 12], with = key as i32 / 12 - 1)
}
/// The keys the panel shows in this place.
pub fn shape(set: &settings::Settings, x: f32, y: f32, w: f32, h: f32) -> Keys {
    Keys {
        x,
        y,
        w,
        h,
        low: set.low * 12,
        octaves: set.octaves,
    }
}

#[cfg(test)]
#[path = "piano_tests.rs"]
pub(super) mod tests;

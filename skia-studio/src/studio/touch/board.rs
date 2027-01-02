// SPDX-License-Identifier: GPL-3.0-or-later
//! The page with keys and pads for ten fingers. Every finger has a note of its
//! own: where it lands on a key says how loud, and from there it bends the note
//! along the keys and changes its timbre up and down. What is played goes the
//! same way as the letters and the panel in `studio/piano.rs`, at once.
use super::super::settings::Turns;
use super::super::piano::{self, Finger, Keys};
use super::*;
use crate::audio::instruments::{Kind as Sound, PADS};
use crate::session::{expression::Lane, key::Key as Scale};

/// Movement below this leaves a note as it is, in millimetres.
const STILL: f32 = 1.3;
/// Way up or down to the end of the timbre.
const RISE: f32 = 16.;
/// Pads are at least so large, in units.
const PAD: (f32, f32) = (66., 46.);
/// Softest and loudest note by place.
const LOUD: (f32, f32) = (20., 127.);

/// What a key of the board is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cell {
    pub key: u8,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// It is the root of the key, or belongs to it.
    pub root: bool,
    pub inside: bool,
}
/// Where the keys of the page lie.
#[derive(Clone, Debug)]
pub enum Board {
    Piano(Keys),
    /// Pads in rows from below, and how many are in a row.
    Pads(Vec<Cell>, usize),
}
impl Board {
    fn cell(&self, x: f32, y: f32) -> Option<&Cell> {
        let Board::Pads(all, _) = self else {
            return None;
        };
        let on = |c: &&Cell| x >= c.x && x < c.x + c.w && y >= c.y && y < c.y + c.h;
        all.iter().find(on)
    }
    /// The key at a place, and how loud it is there: louder further down.
    pub fn at(&self, x: f32, y: f32) -> Option<(u8, u8)> {
        match self {
            Board::Piano(keys) => keys.at(x, y),
            Board::Pads(..) => self.cell(x, y).map(|c| {
                let share = (y - c.y) / c.h;
                let v = LOUD.0 + share * (LOUD.1 - LOUD.0);
                (c.key, v.round().clamp(1., 127.) as u8)
            }),
        }
    }
    /// Cents from a key to a place so far beside where it was touched. A whole
    /// key further on is in tune with that key.
    pub fn bend(&self, from: (f32, f32), dx: f32) -> f32 {
        match self {
            Board::Piano(keys) => dx / (keys.w * 7. / keys.whites()) * 1200.,
            Board::Pads(all, wide) => {
                let Some(n) = self
                    .cell(from.0, from.1)
                    .and_then(|c| all.iter().position(|o| o == c))
                else {
                    return 0.;
                };
                let row = &all[n / wide * wide..];
                let row = &row[..(*wide).min(row.len())];
                let (at, each) = (n % wide, all[n].w + GAP);
                let way = at as f32 + dx / each;
                // Beyond the ends of the row it goes on in the same steps.
                let (last, k) = (row.len() - 1, way.floor().max(0.) as usize);
                let k = k.min(last.saturating_sub(1));
                let key = |k: usize| f32::from(row[k.min(last)].key);
                let step = key(k + 1) - key(k);
                (key(k) + (way - k as f32) * step - key(at)) * 100.
            }
        }
    }
}
const GAP: f32 = 4.;
/// Its place among the tool pages.
pub const KEYS: usize = 4;

/// A finger that plays.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Play {
    pub key: u8,
    from: (f32, f32),
    /// The last values of its note, so that nothing is said twice.
    cents: i16,
    timbre: i16,
    press: i16,
}
/// The same for the page: where the finger is and how far its note is bent.
pub struct Mark {
    pub at: (f32, f32),
    pub from: (f32, f32),
    pub cents: i16,
    pub timbre: i16,
}
/// A way that begins without a leap once it is more than `still`.
fn way(d: f32, still: f32) -> f32 {
    let far = d.abs();
    let eased = match far {
        f if f <= still => 0.,
        f if f < 2. * still => 2. * (f - still),
        f => f,
    };
    eased.copysign(d)
}

/// Pads of a kit that are shown together.
const BANK: usize = 16;
pub const NO_KIT: &str = "Choose a track with a drum machine first";

impl Studio {
    /// The key that pads follow: that of the project, or C major.
    pub fn board_scale(&self) -> Scale {
        self.key_here().unwrap_or_default()
    }
    /// The drum kit on this track.
    fn board_kit(&self) -> Option<&audio::instruments::Patch> {
        let t = self.now.session.tracks.get(self.now.track)?;
        let p = t.lane.sequence.as_ref()?.patch.as_ref()?;
        Some(&**p).filter(|p| p.kind == Sound::Drums)
    }
    /// What a pad plays, for its label.
    pub fn board_name(&self, key: u8) -> Option<String> {
        let p = self.board_kit()?;
        p.pad_name(p.pad_of(key)?)
    }
    /// The bank of the kit here whose pads are played with fingers, on
    /// controllers and on the page of the pads, from the first one on.
    pub fn pad_bank(&self) -> Option<usize> {
        self.board_kit().map(|_| self.midi.inst.pad.min(PADS - 1) / BANK)
    }
    /// Go on by so many banks, around the end.
    pub(in crate::studio) fn pad_bank_step(&mut self, d: i32) -> Result<()> {
        let bank = self.pad_bank().context(NO_KIT)?;
        let kit = self.board_kit().context(NO_KIT)?;
        let row = |i: usize| {
            let (a, b) = (i * BANK, (i * BANK + BANK).min(PADS) - 1);
            let keys = [a, b].map(|pad| piano::name(kit.key_of(pad)));
            format!("{} to {}   •   {} to {}", a + 1, b + 1, keys[0], keys[1])
        };
        let next = choices::pick(bank, d, PADS / BANK, row)?;
        self.midi.inst.pad = next * BANK + self.midi.inst.pad % BANK;
        let kit = self.board_kit().context(NO_KIT)?;
        let from = next * BANK;
        let key = |pad: usize| piano::name(kit.key_of(pad));
        self.status = format!(
            "Pads {} to {}   •   {} to {}",
            from + 1,
            from + BANK,
            key(from),
            key(from + BANK - 1)
        );
        Ok(())
    }
    /// The keys of the page in this place.
    pub fn board(&self, x: f32, y: f32, w: f32, h: f32) -> Board {
        use settings::Board as Shape;
        let shape = self.prefs.set.board;
        let low = i32::from(self.prefs.set.low) * 12;
        if shape == Shape::Piano {
            return Board::Piano(piano::shape(&self.prefs.set, x, y, w, h));
        }
        let kit = self.board_kit().filter(|_| shape == Shape::Kit);
        let fits = |all: f32, least: f32| ((all + GAP) / (least + GAP)).floor().max(1.) as usize;
        let (cols, rows) = match shape {
            // Two rows of eight, or four of four where they are higher so.
            Shape::Kit if fits(h, PAD.1 * 1.6) >= 4 => (4, 4),
            Shape::Kit => (8, 2),
            _ => (fits(w, PAD.0).clamp(4, 16), fits(h, PAD.1).clamp(2, 6)),
        };
        let scale = self.board_scale();
        let from = self.pad_bank().unwrap_or(0) * BANK;
        let key = |col: usize, row: usize| -> i32 {
            let (col, row) = (col as i32, row as i32);
            match shape {
                // A row is a fourth above the one below it.
                Shape::Fourths => low + col + row * 5,
                Shape::Kit => {
                    let n = col + row * cols as i32;
                    kit.map_or(low + n, |k| k.key_of(from + n as usize).into())
                }
                _ => scale.nth(scale.index(low + i32::from(scale.root)) + col + row * 3),
            }
        };
        let each = |all: f32, n: usize| (all - GAP * (n as f32 - 1.)) / n as f32;
        let (pw, ph) = (each(w, cols), each(h, rows));
        let mut all = vec![];
        for row in 0..rows {
            for col in 0..cols {
                let key = key(col, row).clamp(0, 127);
                all.push(Cell {
                    key: key as u8,
                    x: x + col as f32 * (pw + GAP),
                    y: y + (rows - 1 - row) as f32 * (ph + GAP),
                    w: pw,
                    h: ph,
                    root: scale.is_root(key),
                    inside: scale.has(key),
                });
            }
        }
        Board::Pads(all, cols)
    }
    /// The keys under a hit: those of the page, or of the panel below.
    pub(in crate::studio) fn board_of(&self, a: Action) -> Option<Board> {
        let h = self.hits.iter().rfind(|h| h.action == a)?;
        match a {
            Action::Touch(Part::Board) => Some(self.board(h.x, h.y, h.w, h.h)),
            Action::Piano(piano::Part::Keys) => {
                Some(Board::Piano(self.piano_shape(h.x, h.y, h.w, h.h)))
            }
            _ => None,
        }
    }
    fn board_loud(&self, by_place: u8, c: &Contact) -> u8 {
        use settings::Strike;
        match (self.prefs.set.strike, self.ink_strike(c)) {
            (Strike::Pressure, Some(p)) => (LOUD.0 + p * (LOUD.1 - LOUD.0)).round() as u8,
            (Strike::Even, _) => self.playing.velocity,
            _ => by_place,
        }
    }
    /// A finger comes down on a key. None if there is none.
    pub(super) fn board_down(&mut self, a: Action, c: &Contact) -> Option<Play> {
        let (key, by_place) = self.board_of(a)?.at(c.x, c.y)?;
        let velocity = self.board_loud(by_place, c);
        self.piano_ready();
        self.playing.press(Finger::Touch(c.id), key, velocity);
        self.say_key(key, velocity);
        Some(Play {
            key,
            from: (c.x, c.y),
            cents: 0,
            timbre: 0,
            press: 0,
        })
    }
    /// It moves: it bends its note, or plays the keys that it comes to.
    pub(super) fn board_move(&mut self, a: Action, p: &mut Play, c: &Contact) {
        let Some(board) = self.board_of(a) else {
            return;
        };
        let finger = Finger::Touch(c.id);
        if !self.prefs.set.slides {
            let found = board.at(c.x, c.y).filter(|f| f.0 != p.key);
            if let Some((key, by_place)) = found {
                let velocity = self.board_loud(by_place, c);
                // Keys that are only passed over are not latched.
                let latch = std::mem::take(&mut self.playing.latch);
                self.playing.press(finger, key, velocity);
                self.playing.latch = latch;
                self.say_key(key, velocity);
                *p = Play {
                    key,
                    from: (c.x, c.y),
                    ..*p
                };
            }
            return;
        }
        if !self.playing.leads(finger, p.key) {
            // Another finger holds the same note already.
            return;
        }
        let still = self.touch.mm(STILL);
        let cents = board.bend(p.from, way(c.x - p.from.0, still));
        let timbre = way(p.from.1 - c.y, still) / self.touch.mm(RISE) * 1000.;
        let timbre = self.ink_timbre(c).map_or(timbre, |v| v * 1000.);
        let press = c.pressure.map_or(0., |p| p * 1000.);
        for (lane, was, now) in [
            (Lane::Pitch, &mut p.cents, cents),
            (Lane::Timbre, &mut p.timbre, timbre),
            (Lane::Pressure, &mut p.press, press),
        ] {
            let now = lane.fit(now);
            if now != *was {
                *was = now;
                self.playing.express(p.key, lane, now);
            }
        }
    }
    pub(super) fn board_up(&mut self, c: &Contact) {
        self.playing.lift(Finger::Touch(c.id));
    }
    /// Fingers that play now, for the page.
    pub fn board_marks(&self) -> impl Iterator<Item = Mark> + '_ {
        self.touch.grips.plays().map(|(p, c)| Mark {
            at: (c.x, c.y),
            from: p.from,
            cents: p.cents,
            timbre: p.timbre,
        })
    }

    // ------------------------------------------------------------- settings

    pub(in crate::studio) fn board_shape(&mut self, shape: settings::Board) -> Result<()> {
        self.prefer(|s| s.board = shape);
        self.status = match shape {
            settings::Board::Scale => {
                format!("Pads in {}   •   A row is three notes above the one below", self.board_scale().label())
            }
            _ => format!("Keys page   •   {}", shape.name()),
        };
        Ok(())
    }
    pub(in crate::studio) fn board_step(&mut self, d: i32) -> Result<()> {
        let now = self.prefs.set.board;
        let all = settings::Board::ALL;
        self.board_shape(choices::turn(all, &now, d.signum(), |b| b.name())?)
    }
    pub(in crate::studio) fn board_slides(&mut self) -> Result<()> {
        self.prefer(|s| s.slides = !s.slides);
        self.status = match self.prefs.set.slides {
            true => "A finger bends its note along the keys and changes its timbre up and down",
            false => "A finger plays every key that it slides to",
        }
        .into();
        Ok(())
    }
    pub(in crate::studio) fn board_strike(&mut self, d: i32) -> Result<()> {
        self.prefer(|s| s.strike.step(d));
        self.status = format!("Velocity   •   {}", self.prefs.set.strike.name());
        Ok(())
    }
}

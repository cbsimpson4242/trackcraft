// SPDX-License-Identifier: GPL-3.0-or-later
//! The protocol that most surfaces with motor faders speak: eight faders with
//! motors and touch, a ninth for the master, eight knobs with rings, a display
//! of two lines, meters, a time display and some eighty buttons with lights.
//!
//! This file knows bytes and nothing about the project. `Surface::hear` says
//! what a message asks for, and `Surface::show` sends what differs from what
//! the device shows already.
use crate::audio::exact::Exact;
use crate::session::LiveMidi;

/// The profile that is built in for them.
#[cfg(test)]
pub const NAME: &str = "Surface with 8 motor faders";
pub const STRIPS: usize = 8;
/// Characters of the display for one strip, in each line.
pub const CELL: usize = 7;
const LINE: usize = CELL * STRIPS;
const HEAD: [u8; 5] = [0xf0, 0, 0, 0x66, 0x14];

/// What a button is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Arm(u8),
    Solo(u8),
    Mute(u8),
    Select(u8),
    /// A knob was pressed.
    Knob(u8),
    Mode(Mode),
    /// Move the strips by so many tracks.
    Bank(i8),
    Flip,
    Time,
    /// F1 to F8.
    Function(u8),
    Shift,
    /// Read, touch, latch and write, in the order of the automation page.
    Automation(u8),
    Save,
    Undo,
    Redo,
    Loop,
    Click,
    Seek(i8),
    Stop,
    Play,
    Record,
    Up,
    Down,
    Left,
    Right,
    Zoom,
}
/// What the knobs do.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Pan,
    Send,
    /// Remote controls of the device in focus.
    Device,
}
/// What the surface asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ask {
    Press(Button),
    /// Strip, or 8 for the master, and 0 to 1 from bottom to top.
    Fader(u8, f32),
    Touch(u8, bool),
    /// A knob by so many steps.
    Turn(u8, i32),
    Jog(i32),
}

fn button(note: u8) -> Option<Button> {
    use Button::*;
    Some(match note {
        0..=7 => Arm(note),
        8..=15 => Solo(note - 8),
        16..=23 => Mute(note - 16),
        24..=31 => Select(note - 24),
        32..=39 => Knob(note - 32),
        41 => Mode(self::Mode::Send),
        40 | 42 => Mode(self::Mode::Pan),
        43..=45 => Mode(self::Mode::Device),
        46 => Bank(-8),
        47 => Bank(8),
        48 => Bank(-1),
        49 => Bank(1),
        50 => Flip,
        53 => Time,
        54..=61 => Function(note - 54),
        70 => Shift,
        74 => Automation(0),
        75 => Automation(3),
        77 => Automation(1),
        78 => Automation(2),
        80 => Save,
        81 => Undo,
        82 => Redo,
        86 => Loop,
        89 => Click,
        91 => Seek(-1),
        92 => Seek(1),
        93 => Stop,
        94 => Play,
        95 => Record,
        96 => Up,
        97 => Down,
        98 => Left,
        99 => Right,
        100 => Zoom,
        _ => return None,
    })
}
/// Knobs count up from 1 and down from 65.
fn steps(value: u8) -> i32 {
    let n = (value & 63) as i32;
    if value & 64 != 0 {
        -n
    } else {
        n
    }
}

/// A ring of eleven lights around a knob.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Ring {
    #[default]
    Off,
    /// One light at a place from 0 to 1.
    Dot(f32),
    /// Lights from the middle, and the small one below while it is there.
    Middle(f32),
    /// Lights from the left.
    Fill(f32),
}
impl Ring {
    pub fn byte(self) -> u8 {
        let place = |x: f32| 1 + (x.clamp(0., 1.) * 10.).round() as u8;
        match self {
            Ring::Off => 0,
            Ring::Dot(x) => place(x),
            Ring::Middle(x) => {
                let centre = if (x - 0.5).abs() < 0.005 { 0x40 } else { 0 };
                centre | 0x10 | place(x)
            }
            Ring::Fill(x) => 0x20 | place(x),
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Strip {
    /// Both lines of the display.
    pub top: String,
    pub bottom: String,
    pub fader: f32,
    pub ring: Ring,
    pub arm: bool,
    pub solo: bool,
    pub mute: bool,
    pub select: bool,
    /// Peak, 1 at full scale.
    pub level: f32,
}
/// Everything the surface can show.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Face {
    pub strips: [Strip; STRIPS],
    pub master: f32,
    /// Buttons with a light. Those that are missing are dark.
    pub lit: Vec<Button>,
    /// Two characters for what the knobs do.
    pub assignment: String,
    /// Up to ten digits, with a point after some.
    pub time: String,
    pub beats: bool,
    pub any_solo: bool,
    /// A text across the lower line, in place of what the strips have there.
    pub banner: Option<String>,
}

/// Fader positions with unity where the scale beside a fader has it, and twice
/// that at the top. The other side is 0 to 1 of the volume parameter.
const TAPER: f32 = 2.4094;
pub fn volume(position: f32) -> f32 {
    position.clamp(0., 1.).xpowf(TAPER)
}
pub fn position(volume: f32) -> f32 {
    volume.clamp(0., 1.).xpowf(1. / TAPER)
}

/// Lights that a note number stands for.
const LIGHTS: usize = 128;
pub struct Surface {
    touched: [bool; STRIPS + 1],
    /// What the device was told last. None makes sure it is told.
    faders: [Option<u16>; STRIPS + 1],
    rings: [Option<u8>; STRIPS],
    text: [u8; LINE * 2],
    /// The display was never written.
    blank: bool,
    lights: [Option<bool>; LIGHTS],
    digits: [Option<u8>; 12],
    levels: [u8; STRIPS],
    /// Counts pictures. A meter that stands is told again now and then.
    pictures: u32,
}
impl Default for Surface {
    fn default() -> Self {
        Self {
            touched: [false; STRIPS + 1],
            faders: [None; STRIPS + 1],
            rings: [None; STRIPS],
            text: [0; LINE * 2],
            blank: true,
            lights: [None; LIGHTS],
            digits: [None; 12],
            levels: [0; STRIPS],
            pictures: 0,
        }
    }
}
impl Surface {
    pub fn hear(&mut self, message: LiveMidi) -> Option<Ask> {
        Some(match message {
            LiveMidi::Bend { channel, value } if channel <= 8 => {
                let raw = (value as i32 + 8192).clamp(0, 16383);
                // It has moved by itself, so it has to be sent where it is.
                self.faders[channel as usize] = Some(raw as u16);
                // Many faders stop a little short of the end.
                Ask::Fader(channel, (raw as f32 / 16368.).min(1.))
            }
            LiveMidi::On {
                key: key @ 104..=112,
                velocity,
                ..
            } => {
                self.touched[key as usize - 104] = velocity > 0;
                Ask::Touch(key - 104, velocity > 0)
            }
            LiveMidi::Off {
                key: key @ 104..=112,
                ..
            } => {
                self.touched[key as usize - 104] = false;
                Ask::Touch(key - 104, false)
            }
            LiveMidi::On {
                key, velocity: 1.., ..
            } => Ask::Press(button(key)?),
            LiveMidi::Control {
                control: control @ 16..=23,
                value,
                ..
            } => Ask::Turn(control - 16, steps(value)),
            LiveMidi::Control {
                control: 60, value, ..
            } => Ask::Jog(steps(value)),
            _ => return None,
        })
    }
    /// Answer a device that asks who is there. Anything else needs none.
    pub fn answer(message: &[u8]) -> Option<Vec<u8>> {
        let [0xf0, 0, 0, 0x66, model, 0x01, rest @ ..] = message else {
            return None;
        };
        let (serial, code) = (rest.get(..7)?, rest.get(7..11)?);
        let [a, b, c, d] = *code else { return None };
        let [a, b, c, d] = [a, b, c, d].map(i32::from);
        let reply = [
            a + (b ^ 0xa) - d,
            (c >> d.min(31)) ^ (a + d),
            (d - (c << 2)) ^ (a | b),
            b - c + (0xf0 ^ (d << 4)),
        ];
        let mut out = vec![0xf0, 0, 0, 0x66, *model, 0x02];
        out.extend(serial);
        out.extend(reply.map(|x| (x & 0x7f) as u8));
        out.push(0xf7);
        Some(out)
    }
    /// Messages that bring the device from what it shows to this.
    pub fn show(&mut self, face: &Face) -> Vec<Vec<u8>> {
        let mut out = vec![];
        let places = face.strips.iter().map(|s| s.fader).chain([face.master]);
        for (i, x) in places.enumerate() {
            let raw = (x.clamp(0., 1.) * 16383.).round() as u16;
            // A motor must not pull at a finger.
            let near = |old: u16| old.abs_diff(raw) < 16;
            if !self.touched[i] && !self.faders[i].is_some_and(near) {
                self.faders[i] = Some(raw);
                out.push(vec![0xe0 | i as u8, (raw & 127) as u8, (raw >> 7) as u8]);
            }
        }
        for (i, s) in face.strips.iter().enumerate() {
            let ring = s.ring.byte();
            if self.rings[i].replace(ring) != Some(ring) {
                out.push(vec![0xb0, 48 + i as u8, ring]);
            }
        }
        self.write(face, &mut out);
        self.light(face, &mut out);
        self.count(face, &mut out);
        self.pictures = self.pictures.wrapping_add(1);
        for (i, s) in face.strips.iter().enumerate() {
            let level = level(s.level);
            // It falls by itself while there is still sound.
            let again = level > 0 && self.pictures.is_multiple_of(8);
            if level != self.levels[i] || again {
                self.levels[i] = level;
                out.push(vec![0xd0, (i as u8) << 4 | level]);
            }
        }
        out
    }
    fn write(&mut self, face: &Face, out: &mut Vec<Vec<u8>>) {
        let mut text = [b' '; LINE * 2];
        for (i, s) in face.strips.iter().enumerate() {
            for (line, words) in [&s.top, &s.bottom].into_iter().enumerate() {
                let at = line * LINE + i * CELL;
                // The last place keeps cells apart.
                for (to, c) in text[at..at + CELL - 1].iter_mut().zip(words.chars()) {
                    *to = plain(c);
                }
            }
        }
        if let Some(words) = &face.banner {
            text[LINE..].fill(b' ');
            for (to, c) in text[LINE..].iter_mut().zip(words.chars()) {
                *to = plain(c);
            }
        }
        // Whole cells, and neighbours together.
        let changed = |i: usize| {
            let part = i * CELL..(i + 1) * CELL;
            self.blank || text[part.clone()] != self.text[part]
        };
        let mut i = 0;
        while i < STRIPS * 2 {
            if !changed(i) {
                i += 1;
                continue;
            }
            let from = i;
            while i < STRIPS * 2 && changed(i) {
                i += 1;
            }
            let mut message = HEAD.to_vec();
            message.extend([0x12, (from * CELL) as u8]);
            message.extend(&text[from * CELL..i * CELL]);
            message.push(0xf7);
            out.push(message);
        }
        (self.text, self.blank) = (text, false);
    }
    fn light(&mut self, face: &Face, out: &mut Vec<Vec<u8>>) {
        let mut lit = [false; LIGHTS];
        for (i, s) in face.strips.iter().enumerate() {
            lit[i] = s.arm;
            lit[8 + i] = s.solo;
            lit[16 + i] = s.mute;
            lit[24 + i] = s.select;
        }
        for (note, on) in lit.iter_mut().enumerate().skip(40).take(61) {
            *on = match button(note as u8) {
                // Three buttons and two share a mode. One of each is lit.
                Some(Button::Mode(_)) if matches!(note, 40 | 44 | 45) => false,
                Some(b) => face.lit.contains(&b),
                None => false,
            };
        }
        (lit[113], lit[114], lit[115]) = (!face.beats, face.beats, face.any_solo);
        for (note, &on) in lit.iter().enumerate() {
            let known = note < 32 || matches!(note, 113..=115) || button(note as u8).is_some();
            let known = known && !(32..40).contains(&note);
            if known && self.lights[note].replace(on) != Some(on) {
                out.push(vec![0x90, note as u8, if on { 127 } else { 0 }]);
            }
        }
    }
    /// Seven segments for each digit, sent from the right.
    fn count(&mut self, face: &Face, out: &mut Vec<Vec<u8>>) {
        let digits = |text: &str, n: usize| -> Vec<u8> {
            let mut all: Vec<u8> = vec![];
            for c in text.chars() {
                match (c, all.last_mut()) {
                    ('.', Some(last)) => *last |= 0x40,
                    _ => all.push(segment(c)),
                }
            }
            all.truncate(n);
            let missing = n - all.len();
            let mut out = vec![0x20; missing];
            out.extend(all);
            out
        };
        let time = digits(&face.time, 10);
        let mode = digits(&face.assignment, 2);
        let all = time.iter().rev().chain(mode.iter().rev());
        for (i, &d) in all.enumerate() {
            if self.digits[i].replace(d) != Some(d) {
                out.push(vec![0xb0, 64 + i as u8, d]);
            }
        }
    }
    /// Leave the surface dark, with its faders down.
    pub fn dark(&mut self) -> Vec<Vec<u8>> {
        self.touched = [false; STRIPS + 1];
        let mut out = self.show(&Face {
            beats: true,
            ..Face::default()
        });
        out.push(vec![0x90, 114, 0]);
        out
    }
}
/// What the display can write.
pub(super) fn plain(c: char) -> u8 {
    match c {
        ' '..='~' => c as u8,
        '•' | '·' => b'-',
        '−' | '–' => b'-',
        '±' => b'~',
        'ä' | 'á' | 'à' | 'â' | 'ã' | 'å' => b'a',
        'ö' | 'ó' | 'ò' | 'ô' | 'õ' | 'ø' => b'o',
        'ü' | 'ú' | 'ù' | 'û' => b'u',
        'é' | 'è' | 'ê' | 'ë' => b'e',
        'í' | 'ì' | 'î' | 'ï' => b'i',
        'ñ' => b'n',
        'ç' => b'c',
        'ß' => b's',
        _ => b'?',
    }
}
fn segment(c: char) -> u8 {
    match c.to_ascii_uppercase() {
        c @ ' '..='?' => c as u8,
        c @ '@'..='_' => c as u8 - 0x40,
        _ => 0x20,
    }
}
/// Twelve steps over sixty decibels, and one for too much.
fn level(peak: f32) -> u8 {
    if peak >= 1. {
        return 14;
    }
    let db = 20. * peak.max(1e-6).log10();
    ((db + 60.) / 5.).ceil().clamp(0., 12.) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on(key: u8, velocity: u8) -> LiveMidi {
        LiveMidi::On {
            channel: 0,
            key,
            velocity,
        }
    }
    fn cc(control: u8, value: u8) -> LiveMidi {
        LiveMidi::Control {
            channel: 0,
            control,
            value,
        }
    }

    #[test]
    fn what_the_surface_sends_is_understood() {
        let mut s = Surface::default();
        assert_eq!(s.hear(on(0x68, 127)), Some(Ask::Touch(0, true)));
        let bend = |channel, value| LiveMidi::Bend { channel, value };
        assert_eq!(s.hear(bend(0, -8192)), Some(Ask::Fader(0, 0.)));
        assert_eq!(s.hear(bend(8, 8176)), Some(Ask::Fader(8, 1.)));
        // Some send a note-off, and others an attack of nothing.
        assert_eq!(s.hear(on(0x68, 0)), Some(Ask::Touch(0, false)));
        assert_eq!(s.hear(cc(0x10, 0x03)), Some(Ask::Turn(0, 3)));
        assert_eq!(s.hear(cc(0x17, 0x42)), Some(Ask::Turn(7, -2)));
        assert_eq!(s.hear(cc(0x3c, 0x41)), Some(Ask::Jog(-1)));
        for (note, b) in [
            (0x05, Button::Arm(5)),
            (0x08, Button::Solo(0)),
            (0x12, Button::Mute(2)),
            (0x1f, Button::Select(7)),
            (0x2e, Button::Bank(-8)),
            (0x2f, Button::Bank(8)),
            (0x30, Button::Bank(-1)),
            (0x31, Button::Bank(1)),
            (0x56, Button::Loop),
            (0x5d, Button::Stop),
            (0x5e, Button::Play),
            (0x5f, Button::Record),
        ] {
            assert_eq!(s.hear(on(note, 127)), Some(Ask::Press(b)));
            assert_eq!(s.hear(on(note, 0)), None);
        }
    }

    #[test]
    fn the_first_picture_is_complete_and_the_next_only_has_the_news() {
        let mut s = Surface::default();
        let mut face = Face {
            master: 1.,
            assignment: "PN".into(),
            time: "  1. 1. 1.000".into(),
            beats: true,
            ..Face::default()
        };
        face.strips[0].top = "Prism Arp".into();
        face.strips[0].bottom = "C".into();
        face.strips[0].fader = 0.5;
        face.strips[0].ring = Ring::Middle(0.5);
        let out = s.show(&face);
        assert_eq!(out[0], [0xe0, 0, 64]);
        assert_eq!(out[1], [0xe1, 0, 0]);
        assert_eq!(out[8], [0xe8, 127, 127]);
        assert_eq!(out[9], [0xb0, 0x30, 0x56]);
        assert_eq!(out[10], [0xb0, 0x31, 0]);
        let lcd = &out[17];
        assert_eq!(lcd[..7], [0xf0, 0, 0, 0x66, 0x14, 0x12, 0]);
        assert_eq!(lcd.len(), 7 + 112 + 1);
        assert_eq!(&lcd[7..14], b"Prism  ");
        assert_eq!(&lcd[7 + 56..7 + 63], b"C      ");
        assert_eq!(lcd.last(), Some(&0xf7));
        // Time from the right: 000, 1 with a point, and so on.
        let digits: Vec<_> = out
            .iter()
            .filter(|m| m[0] == 0xb0 && m[1] >= 0x40)
            .map(|m| (m[1], m[2]))
            .collect();
        let want = [
            (0x40, 0x30),
            (0x41, 0x30),
            (0x42, 0x30),
            (0x43, 0x71),
            (0x44, 0x20),
            (0x45, 0x71),
            (0x46, 0x20),
            (0x47, 0x71),
            (0x48, 0x20),
            (0x49, 0x20),
            (0x4a, 0x0e),
            (0x4b, 0x10),
        ];
        assert_eq!(digits, want);
        assert!(s.show(&face).is_empty());

        face.strips[1].bottom = "12 R".into();
        face.strips[1].mute = true;
        face.strips[2].bottom = "x".into();
        face.lit = vec![Button::Play];
        let out = s.show(&face);
        // Neighbours in one message.
        let mut text = vec![0xf0, 0, 0, 0x66, 0x14, 0x12, 56 + 7];
        text.extend(b"12 R   x      \xf7");
        assert_eq!(out, [text, vec![0x90, 17, 127], vec![0x90, 94, 127]]);
        face.lit.clear();
        assert_eq!(s.show(&face), [[0x90, 94, 0]]);
    }

    #[test]
    fn motors_wait_for_the_finger_to_leave() {
        let mut s = Surface::default();
        let mut face = Face::default();
        s.show(&face);
        s.hear(on(0x69, 127));
        s.hear(LiveMidi::Bend {
            channel: 1,
            value: 0,
        });
        face.strips[1].fader = 0.2;
        assert!(s.show(&face).is_empty());
        s.hear(on(0x69, 0));
        assert_eq!(s.show(&face), [[0xe1, 77, 25]]);
        // A fader that is where it should be is left alone.
        s.hear(LiveMidi::Bend {
            channel: 1,
            value: 4000,
        });
        face.strips[1].fader = (4000. + 8192.) / 16383.;
        assert!(s.show(&face).is_empty());
    }

    #[test]
    fn rings_meters_and_letters_have_their_codes() {
        assert_eq!(Ring::Off.byte(), 0);
        assert_eq!(Ring::Dot(0.).byte(), 0x01);
        assert_eq!(Ring::Dot(1.).byte(), 0x0b);
        assert_eq!(Ring::Middle(0.5).byte(), 0x56);
        assert_eq!(Ring::Middle(1.).byte(), 0x1b);
        assert_eq!(Ring::Fill(0.5).byte(), 0x26);
        let peak = |db: f32| level(10f32.powf(db / 20.));
        assert_eq!(
            [peak(-70.), peak(-58.), peak(-0.1), peak(1.)],
            [0, 1, 12, 14]
        );
        let mut s = Surface::default();
        let mut face = Face::default();
        s.show(&face);
        face.strips[3].level = 0.5;
        assert_eq!(s.show(&face), [[0xd0, 0x3b]]);
        face.strips[3].level = 0.;
        assert_eq!(s.show(&face), [[0xd0, 0x30]]);
        assert!(s.show(&face).is_empty());
        assert_eq!("Größe−1".chars().map(plain).collect::<Vec<_>>(), b"Grose-1");
        // Unity where the scale has it.
        assert!((volume(0.75) - 0.5).abs() < 1e-3);
        assert!((position(volume(0.3)) - 0.3).abs() < 1e-5);
        // All lights that were on go off when it is left.
        face.strips[0].arm = true;
        s.show(&face);
        let out = s.dark();
        assert!(out.contains(&vec![0x90, 0, 0]) && out.contains(&vec![0x90, 114, 0]));
    }

    #[test]
    fn a_device_that_asks_gets_its_answer() {
        let ask = [
            0xf0, 0, 0, 0x66, 0x14, 0x01, 1, 2, 3, 4, 5, 6, 7, 10, 20, 30, 2, 0xf7,
        ];
        let got = Surface::answer(&ask).unwrap();
        assert_eq!(
            got[..13],
            [0xf0, 0, 0, 0x66, 0x14, 0x02, 1, 2, 3, 4, 5, 6, 7]
        );
        // 10+(20^10)-2, (30>>2)^12, (2-120)^(10|20), 20-30+(240^32).
        let code = [38, 11, (-118i32 ^ 30) & 127, (-10 + 208) & 127];
        assert_eq!(got[13..17], code.map(|x: i32| x as u8));
        assert!(Surface::answer(&[0xf0, 0x7e, 0xf7]).is_none());
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! The device's side of a script: which message is which control, and what a
//! value is in bytes.
use crate::lang::{own, say};
use super::{
    super::{mapping, motors, profile::Send},
    lang::{Colors, Kind, Shade, Shows},
    Value,
};
use crate::session::{
    control::{Reading, Signal},
    LiveMidi,
};
use std::time::{Duration, Instant};

/// Part of a message that is put together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Piece {
    Byte(u8),
    Value,
    High,
    Low,
    Red,
    Green,
    Blue,
    Text,
    At,
    Index,
    /// Brings the sum of all bytes since the last F0 to zero.
    Sum,
}
/// Bytes with words in braces between them.
pub fn template(text: &str) -> Result<Vec<Piece>, String> {
    let one = |w: &str| {
        Ok(match w {
            "{value}" => Piece::Value,
            "{high}" => Piece::High,
            "{low}" => Piece::Low,
            "{r}" => Piece::Red,
            "{g}" => Piece::Green,
            "{b}" => Piece::Blue,
            "{text}" => Piece::Text,
            "{at}" => Piece::At,
            "{i}" => Piece::Index,
            "{sum}" => Piece::Sum,
            w if w.starts_with('{') => {
                return Err(told!("{w} is not something that can be filled in", w = own(w)))
            }
            w => Piece::Byte(
                u8::from_str_radix(w, 16)
                    .ok()
                    .filter(|_| w.len() <= 2)
                    .ok_or_else(|| told!("\"{w}\" is not a byte. Bytes are written 00 to ff", w = own(w)))?,
            ),
        })
    };
    let all: Vec<Piece> = text.split_whitespace().map(one).collect::<Result<_, _>>()?;
    match all.first() {
        Some(Piece::Byte(0x80..)) if all.len() <= 512 => {}
        Some(Piece::Byte(0x80..)) => return Err(say("This message is too long").into()),
        _ => return Err(say("A message begins with a byte from 80 to ff").into()),
    }
    let long = all[0] == Piece::Byte(0xf0);
    if long != (all.last() == Some(&Piece::Byte(0xf7))) {
        return Err(say("A message that begins with f0 ends with f7").into());
    }
    Ok(all)
}
/// Whether bytes are whole messages, so that they can go out between others.
pub fn whole(bytes: &[u8]) -> bool {
    let mut rest = bytes;
    while let Some(first) = rest.first() {
        let n = match first {
            0xf0 => match rest.iter().position(|b| *b == 0xf7) {
                Some(i) => i + 1,
                None => return false,
            },
            0xc0..=0xdf => 2,
            0x80..=0xef => 3,
            _ => return false,
        };
        let Some(one) = rest.get(..n) else {
            return false;
        };
        let end = if *first == 0xf0 { n - 1 } else { n };
        if one[1..end].iter().any(|b| *b > 127) {
            return false;
        }
        rest = &rest[n..];
    }
    !bytes.is_empty()
}

/// One element of a control as the device names it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub control: usize,
    pub at: usize,
    pub channel: Option<u8>,
    pub signal: Signal,
    pub kind: Kind,
    pub reading: Reading,
    pub accel: f32,
    pub pressure: bool,
}
/// What a control did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Move {
    /// It is there now, or went down so hard. Zero is up.
    At(f32),
    By(i32),
    Lean(f32),
}
/// Steps come at most this far apart when a knob is turned fast.
const FAST: Duration = Duration::from_millis(60);
impl Point {
    /// What a message means to it. `last` is when it was turned last.
    pub fn hear(&self, m: &mapping::Move, at: Instant, last: &mut Option<Instant>) -> Option<Move> {
        let mine = self.channel.is_none_or(|c| c == m.channel);
        if !mine {
            return None;
        }
        if self.pressure && m.signal == Signal::Pressure {
            let mapping::Value::At(x, _) = m.value else {
                return None;
            };
            return Some(Move::Lean(x));
        }
        if m.signal != self.signal {
            return None;
        }
        let steps = match m.value {
            mapping::Value::By(n) => Some(n),
            mapping::Value::At(_, Some(raw)) => self.reading.steps(raw),
            mapping::Value::At(..) => None,
        };
        if self.kind != Kind::Encoder {
            return match m.value {
                mapping::Value::At(x, _) => Some(Move::At(x)),
                mapping::Value::By(_) => None,
            };
        }
        let n = steps.filter(|n| *n != 0)?;
        // The time since the step before says how fast it is.
        let gap = last.replace(at).map(|t| at.saturating_duration_since(t));
        let fast = gap.map_or(0., |g| 1. - (g.as_secs_f32() / FAST.as_secs_f32()).min(1.));
        let more = 1. + (self.accel - 1.) * fast;
        Some(Move::By((n as f32 * more).round() as i32))
    }
    /// Pressure of its key alone.
    pub fn lean(&self, m: LiveMidi) -> Option<f32> {
        let LiveMidi::Pressure {
            channel,
            key: Some(key),
            value,
        } = m
        else {
            return None;
        };
        let mine = self.pressure
            && self.signal == Signal::Note(key)
            && self.channel.is_none_or(|c| c == channel);
        mine.then_some(value as f32 / 127.)
    }
}

/// Where and how one element of something shown is told.
#[derive(Clone, Debug, PartialEq)]
pub struct Outlet {
    pub kind: Shows,
    pub to: To,
    /// Bytes for 0 and 1, and for no value.
    pub low: f64,
    pub high: f64,
    pub rest: f64,
    pub at: u8,
    pub index: u8,
    pub width: usize,
}
#[derive(Clone, Debug, PartialEq)]
pub enum To {
    Signal(Send),
    Bytes(Vec<Piece>),
}
impl To {
    /// Its values have fourteen bits.
    pub fn wide(&self) -> bool {
        match self {
            Self::Signal(s) => {
                matches!(s.signal, Signal::Bend | Signal::Fine(_) | Signal::Nrpn(_))
            }
            Self::Bytes(all) => all.iter().any(|p| matches!(p, Piece::High)),
        }
    }
}
/// What is told, with the number behind it.
#[derive(Clone, Debug, PartialEq)]
pub struct Told {
    pub raw: u16,
    pub bytes: Vec<u8>,
}
/// How far two colors are apart, the way an eye weighs them.
fn apart(a: u32, b: u32) -> i32 {
    let part = |c: u32, s: u32| (c >> s & 255) as i32;
    let d = |s| part(a, s) - part(b, s);
    3 * d(16) * d(16) + 4 * d(8) * d(8) + 2 * d(0) * d(0)
}
pub fn nearest(colors: &Colors, rgb: u32) -> Option<&Shade> {
    let known = colors.list.iter().filter(|s| s.rgb.is_some());
    known.min_by_key(|s| apart(s.rgb.unwrap_or(0), rgb))
}
/// Letters as every display can show them.
pub fn codes(text: &str, width: usize) -> Vec<u8> {
    let mut out: Vec<u8> = text.chars().take(width).map(motors::plain).collect();
    out.resize(width, b' ');
    out
}
impl Outlet {
    fn spread(&self, x: f64) -> f64 {
        self.low + (self.high - self.low) * x.clamp(0., 1.)
    }
    /// The message for a value.
    pub fn tell(&self, v: &Value, colors: Option<&Colors>) -> Result<Told, String> {
        let mut channel = None;
        let mut rgb = 0;
        let mut shade = |s: &Shade| {
            channel = s.channel;
            rgb = s.rgb.unwrap_or(0);
            s.value as f64
        };
        let named = |n: &str| colors.and_then(|c| c.list.iter().find(|s| s.name == n));
        let mut text = vec![];
        let raw = match (self.kind, v) {
            (Shows::Display, v) => {
                let words = match v {
                    Value::None => String::new(),
                    v => v.show(),
                };
                text = codes(&words, self.width);
                0.
            }
            (Shows::Ring | Shows::Motor, Value::Num(n)) => self.spread(*n),
            (Shows::Ring | Shows::Motor, Value::Bool(b)) => self.spread((*b).into()),
            (Shows::Light, Value::Bool(b)) => match named(if *b { "on" } else { "off" }) {
                Some(s) => shade(s),
                None if *b => self.high,
                None => self.rest,
            },
            // A plain number is what the light is told as it is.
            (Shows::Light, Value::Num(n)) => *n,
            (Shows::Light, Value::Text(t)) => match super::lang::rgb(t) {
                Some(c) => {
                    let near = colors.and_then(|t| nearest(t, c)).map(&mut shade);
                    rgb = c;
                    near.unwrap_or(self.high)
                }
                None => match named(t) {
                    Some(s) => shade(s),
                    None => return Err(told!("This light has no color called {t}", t)),
                },
            },
            (_, Value::None) => match named("off") {
                Some(s) => shade(s),
                None => self.rest,
            },
            (_, v) => return Err(told!("A {kind} cannot be shown here", kind = v.kind())),
        };
        let most = if self.to.wide() { 16383. } else { 127. };
        let raw = raw.round().clamp(0., most) as u16;
        let bytes = match &self.to {
            To::Signal(s) if self.to.wide() => s.bytes(raw as f32 / 16383., None, channel),
            To::Signal(s) => s.bytes(0., Some(raw as u8), channel),
            To::Bytes(all) => {
                let mut out: Vec<u8> = vec![];
                let part = |s: u32| (rgb >> s & 255) as u8 / 2;
                for p in all {
                    match p {
                        Piece::Byte(b) => out.push(*b),
                        Piece::Value => out.push((raw & 127) as u8),
                        Piece::High => out.push((raw >> 7) as u8),
                        Piece::Low => out.push((raw & 127) as u8),
                        Piece::Red => out.push(part(16)),
                        Piece::Green => out.push(part(8)),
                        Piece::Blue => out.push(part(0)),
                        Piece::Text => out.extend(&text),
                        Piece::At => out.push(self.at),
                        Piece::Index => out.push(self.index),
                        Piece::Sum => {
                            let from = out.iter().rposition(|b| *b == 0xf0).map_or(0, |i| i + 1);
                            let sum: u32 = out[from..].iter().map(|b| *b as u32).sum();
                            out.push(((128 - sum % 128) % 128) as u8);
                        }
                    }
                }
                out
            }
        };
        Ok(Told { raw, bytes })
    }
}

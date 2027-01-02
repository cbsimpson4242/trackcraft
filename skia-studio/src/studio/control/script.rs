// SPDX-License-Identifier: GPL-3.0-or-later
//! Controller scripts: text files that say what a device has, what its controls
//! do and what it is told in return.
//!
//! `lang` reads a file, `run` carries it out, and `device` turns bytes into
//! moves of controls and values into bytes. None of them knows the program.
//! Whatever a script can reach goes through `World`, which `places` offers, so
//! a script has no way to a file, to another program or to the network.
//!
//! `tables` has every word of the language with what it does. The reader of
//! scripts and the help both go by it.
use crate::lang::own;
use std::rc::Rc;

#[path = "script/device.rs"]
pub mod device;
#[path = "script/lang.rs"]
pub mod lang;
#[path = "script/run.rs"]
pub mod run;
#[path = "script/tables.rs"]
pub mod tables;
#[cfg(test)]
#[path = "script/tests.rs"]
mod tests;

/// Items of a list, letters of a text, and lists within lists.
pub const LONGEST: usize = 4096;
pub const DEEPEST: u8 = 12;

/// What a variable holds. Lists are values as numbers are: changing one leaves
/// its copies alone, so nothing can ever hold itself.
#[derive(Clone, Debug, Default)]
pub enum Value {
    #[default]
    None,
    Bool(bool),
    Num(f64),
    Text(Rc<str>),
    List(Rc<List>),
}
#[derive(Clone, Debug, Default)]
pub struct List {
    pub items: Vec<Value>,
    /// Lists within, this one included.
    depth: u8,
}
impl Value {
    pub fn text(s: impl AsRef<str>) -> Self {
        Self::Text(s.as_ref().chars().take(LONGEST).collect::<String>().into())
    }
    /// None if it is too long or too deep.
    pub fn list(items: Vec<Value>) -> Option<Self> {
        let depth = items.iter().map(Value::depth).max().unwrap_or(0) + 1;
        (depth <= DEEPEST && items.len() <= LONGEST)
            .then(|| Self::List(Rc::new(List { items, depth })))
    }
    fn depth(&self) -> u8 {
        match self {
            Self::List(l) => l.depth,
            _ => 0,
        }
    }
    pub fn num(&self) -> Option<f64> {
        match self {
            Self::Num(n) => Some(*n),
            _ => None,
        }
    }
    /// Whether a condition holds. No value, zero, no text and no items do not.
    pub fn yes(&self) -> bool {
        match self {
            Self::None => false,
            Self::Bool(b) => *b,
            Self::Num(n) => *n != 0.,
            Self::Text(t) => !t.is_empty(),
            Self::List(l) => !l.items.is_empty(),
        }
    }
    pub fn kind(&self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Bool(_) => "switch",
            Self::Num(_) => "number",
            Self::Text(_) => "text",
            Self::List(_) => "list",
        }
    }
    /// Memory it takes, at most `room` and a little. Lists that are held twice
    /// count twice, which is why it has to stop somewhere.
    pub fn size(&self, room: usize) -> usize {
        match self {
            Self::Text(t) => 32 + t.len(),
            Self::List(l) => {
                let mut sum = 32;
                for v in &l.items {
                    if sum > room {
                        break;
                    }
                    sum += v.size(room - sum);
                }
                sum
            }
            _ => 16,
        }
    }
    /// As it reads, at most `LONGEST` letters.
    pub fn show(&self) -> String {
        let mut out = String::new();
        self.write(&mut out);
        if out.len() > LONGEST {
            out = out.chars().take(LONGEST).collect();
        }
        out
    }
    fn write(&self, out: &mut String) {
        use std::fmt::Write;
        if out.len() > LONGEST {
            return;
        }
        let _ = match self {
            Self::None => write!(out, "none"),
            Self::Bool(b) => write!(out, "{}", if *b { "on" } else { "off" }),
            // Without the tail that halves and thirds leave behind.
            Self::Num(n) if n.fract() == 0. && n.abs() < 1e15 => write!(out, "{}", *n as i64),
            Self::Num(n) => {
                let s = told!("{n:.6}", n);
                write!(out, "{}", s.trim_end_matches('0').trim_end_matches('.'))
            }
            Self::Text(t) => write!(out, "{t}"),
            Self::List(l) => {
                for (i, v) in l.items.iter().enumerate() {
                    if out.len() > LONGEST {
                        return;
                    }
                    if i > 0 {
                        out.push_str(", ");
                    }
                    v.write(out);
                }
                Ok(())
            }
        };
    }
    /// The same value. `left` bounds how many items are looked at.
    pub fn same(&self, other: &Value, left: &mut usize) -> bool {
        *left = left.saturating_sub(1);
        match (self, other) {
            (Self::None, Self::None) => true,
            (Self::Bool(a), Self::Bool(b)) => a == b,
            (Self::Num(a), Self::Num(b)) => a == b,
            (Self::Text(a), Self::Text(b)) => a == b,
            (Self::List(a), Self::List(b)) => {
                Rc::ptr_eq(a, b)
                    || a.items.len() == b.items.len()
                        && a.items
                            .iter()
                            .zip(&b.items)
                            .all(|(a, b)| *left > 0 && a.same(b, left))
            }
            _ => false,
        }
    }
}
impl PartialEq for Value {
    fn eq(&self, other: &Self) -> bool {
        self.same(other, &mut 100_000)
    }
}
impl From<bool> for Value {
    fn from(b: bool) -> Self {
        Self::Bool(b)
    }
}
impl From<f64> for Value {
    fn from(n: f64) -> Self {
        Self::Num(n)
    }
}
impl From<f32> for Value {
    fn from(n: f32) -> Self {
        // The shortest number that means the same, not its long tail.
        Self::Num((n as f64 * 1e7).round() / 1e7)
    }
}
impl From<usize> for Value {
    fn from(n: usize) -> Self {
        Self::Num(n as f64)
    }
}
impl From<&str> for Value {
    fn from(s: &str) -> Self {
        Self::text(s)
    }
}
impl From<String> for Value {
    fn from(s: String) -> Self {
        Self::text(s)
    }
}

/// What went wrong, and on which line of the script.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fault {
    pub line: u32,
    pub text: String,
    /// It did not come to an end, or took too much.
    pub runaway: bool,
}
impl Fault {
    pub fn new(line: u32, text: impl Into<crate::lang::Said>) -> Self {
        Self {
            line,
            text: text.into().into(),
            runaway: false,
        }
    }
}
impl std::fmt::Display for Fault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&told!("Line {n}: {what}", n = self.line, what = self.text))
    }
}
impl std::error::Error for Fault {}
shows!(Fault);

/// Bytes from a text such as `f0 7e ?? 06`. Two question marks fit any byte.
pub fn pattern(text: &str) -> Result<Vec<Option<u8>>, String> {
    let one = |w: &str| match w {
        "??" => Ok(None),
        w if w.len() <= 2 => u8::from_str_radix(w, 16)
            .map(Some)
            .map_err(|_| told!("\"{w}\" is not a byte. Bytes are written 00 to ff", w = own(w))),
        w => Err(told!("\"{w}\" is not a byte. Bytes are written 00 to ff", w = own(w))),
    };
    text.split_whitespace().map(one).collect()
}
/// Whether bytes begin with a pattern.
pub fn fits(pattern: &[Option<u8>], bytes: &[u8]) -> bool {
    bytes.len() >= pattern.len()
        && pattern
            .iter()
            .zip(bytes)
            .all(|(p, b)| p.is_none_or(|p| p == *b))
}

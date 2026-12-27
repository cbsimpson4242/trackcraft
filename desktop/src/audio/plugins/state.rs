// SPDX-License-Identifier: GPL-3.0-or-later
//! The opaque state of a plugin. It may be large, so copies of a session share
//! it. A project keeps it as base64 among its settings, or as it is behind them
//! once it is too long for that; see `Store`.
use super::*;
use serde::{Deserializer, Serializer};

/// Longer states go behind the settings of a project.
const INLINE: usize = 256 << 10;
/// Marks one that does, with its position. Not a letter of base64.
const MARK: char = '@';

#[derive(Clone, Default)]
pub struct State {
    bytes: Arc<[u8]>,
    /// Text that cannot be read, kept as it is, or the place of what follows.
    text: Option<Arc<str>>,
}
impl std::fmt::Debug for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "State of {} bytes", self.bytes.len())
    }
}
impl PartialEq for State {
    fn eq(&self, other: &Self) -> bool {
        self.text == other.text
            && (Arc::ptr_eq(&self.bytes, &other.bytes) || self.bytes == other.bytes)
    }
}
impl Serialize for State {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        match &self.text {
            Some(text) => s.serialize_str(text),
            None => s.serialize_str(&encode(&self.bytes)),
        }
    }
}
impl<'de> Deserialize<'de> for State {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        let text = String::deserialize(d)?;
        // A damaged state is no reason not to open the project around it.
        Ok(match decode(&text) {
            Ok(bytes) => Self::new(&bytes),
            Err(_) => Self {
                bytes: Arc::default(),
                text: Some(text.into()),
            },
        })
    }
}
impl State {
    pub fn new(bytes: &[u8]) -> Self {
        Self {
            bytes: bytes.into(),
            text: None,
        }
    }
    pub fn bytes(&self) -> Result<&[u8]> {
        ensure!(self.text.is_none(), "Damaged plugin state");
        Ok(&self.bytes)
    }
}

/// States that go behind the settings of a project file.
#[derive(Clone, Default)]
pub struct Store(Vec<Arc<[u8]>>);
impl Store {
    /// Leaves the place of a long state where it was.
    pub fn put(&mut self, state: &mut State) {
        if state.text.is_none() && state.bytes.len() > INLINE {
            let at = self.0.iter().position(|b| Arc::ptr_eq(b, &state.bytes));
            let at = at.unwrap_or_else(|| {
                self.0.push(state.bytes.clone());
                self.0.len() - 1
            });
            *state = State {
                bytes: Arc::default(),
                text: Some(format!("{MARK}{at}").into()),
            };
        }
    }
    pub fn sizes(&self) -> Vec<u64> {
        self.0.iter().map(|b| b.len() as u64).collect()
    }
    pub fn all(&self) -> impl Iterator<Item = &[u8]> {
        self.0.iter().map(|b| &b[..])
    }
    pub fn write(&self, out: &mut impl Write) -> std::io::Result<()> {
        self.0.iter().try_for_each(|b| out.write_all(b))
    }
    pub fn read(sizes: &[u64], from: &mut impl Read) -> Result<Self> {
        let mut all = vec![];
        for &size in sizes {
            ensure!(size <= MAX_STATE as u64, "Invalid plugin state");
            // Grows with what is there, not with what the file claims.
            let mut bytes = vec![];
            from.by_ref().take(size).read_to_end(&mut bytes)?;
            ensure!(bytes.len() as u64 == size, "Truncated plugin state");
            all.push(bytes.into());
        }
        Ok(Self(all))
    }
    /// Puts a state back in its place.
    pub fn take(&self, state: &mut State) {
        let at = state.text.as_ref().and_then(|t| t.strip_prefix(MARK));
        let found = at.and_then(|n| self.0.get(n.parse::<usize>().ok()?));
        if let Some(bytes) = found {
            *state = State {
                bytes: bytes.clone(),
                text: None,
            };
        }
    }
}

pub(super) fn encode(data: &[u8]) -> String {
    const SET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = c
            .iter()
            .enumerate()
            .fold(0, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));
        for i in 0..4 {
            out.push(if i <= c.len() {
                SET[(n >> (18 - 6 * i)) as usize & 63] as char
            } else {
                '='
            });
        }
    }
    out
}

pub(super) fn decode(text: &str) -> Result<Vec<u8>> {
    ensure!(text.len().is_multiple_of(4), "Damaged plugin state");
    let text = text.trim_end_matches('=');
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut bits, mut have) = (0u32, 0);
    for b in text.bytes() {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => bail!("Damaged plugin state"),
        };
        bits = (bits << 6 | u32::from(v)) & 0xffffff;
        have += 6;
        if have >= 8 {
            have -= 8;
            out.push((bits >> have) as u8);
        }
    }
    Ok(out)
}

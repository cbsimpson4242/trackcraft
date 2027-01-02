// SPDX-License-Identifier: GPL-3.0-or-later
//! A short recording that travels inside a patch, so that projects and preset
//! files need no other file. It is written as base64 text.
use super::many::{self, Many};
use crate::lang::Context;
use anyhow::Result;
use serde::{de::Error as _, Deserialize, Deserializer, Serialize, Serializer};
use std::sync::Arc;

/// Longest recording in seconds.
pub const MAX_SECONDS: u32 = 10;
/// Numbers in the longest one: two channels at 48 kHz.
const MAX_NUMBERS: usize = MAX_SECONDS as usize * crate::session::RATE as usize * 2;

#[derive(Clone, Debug, PartialEq)]
pub struct Sample {
    pub rate: u32,
    pub stereo: bool,
    /// Level of a full-scale number, in millionths.
    peak: u32,
    /// Interleaved where stereo.
    data: Arc<[i16]>,
    /// Stands for several, of which it is the first.
    many: Option<Arc<Many>>,
}
impl Sample {
    /// Takes interleaved stereo. Kept as mono where both sides are the same.
    pub fn new(pcm: &[f32], rate: u32) -> Result<Self> {
        Self::cut(pcm, rate, MAX_NUMBERS)
    }
    /// Several recordings laid over the keys.
    pub fn many(many: Many) -> Result<Self> {
        ensure!(many.valid(), "These recordings cannot be used");
        Ok(Self {
            many: Some(Arc::new(many.clone())),
            ..many.sounds[0].clone()
        })
    }
    pub fn zones(&self) -> Option<&Many> {
        self.many.as_deref()
    }
    /// Either side has a sound of its own.
    pub(super) fn sides(&self) -> bool {
        let any = |m: &Arc<Many>| m.sounds.iter().any(|s| s.stereo);
        self.stereo || self.many.as_ref().is_some_and(any)
    }
    pub(super) fn numbers(&self) -> usize {
        self.data.len()
    }
    /// Up to so many numbers of it.
    pub(super) fn cut(pcm: &[f32], rate: u32, most: usize) -> Result<Self> {
        ensure!(pcm.len() >= 4, "This recording is empty");
        let frames = (pcm.len() / 2).min(most / 2);
        let pcm = &pcm[..frames * 2];
        ensure!(pcm.iter().all(|x| x.is_finite()), "Damaged audio");
        let stereo = pcm.chunks_exact(2).any(|f| f[0] != f[1]);
        let peak = pcm.iter().fold(0f32, |a, x| a.max(x.abs()));
        let peak = ((peak as f64 * 1e6).ceil() as u32).clamp(1, 1 << 30);
        let scale = 32767e6 / peak as f64;
        let fit = |x: f32| (x as f64 * scale).round() as i16;
        let data = pcm
            .iter()
            .step_by(if stereo { 1 } else { 2 })
            .map(|x| fit(*x))
            .collect();
        let out = Self {
            rate,
            stereo,
            peak,
            data,
            many: None,
        };
        ensure!(out.valid(), "This recording cannot be used");
        Ok(out)
    }
    pub(super) fn valid(&self) -> bool {
        (8000..=192_000).contains(&self.rate)
            && (1..=1 << 30).contains(&self.peak)
            && (2..=many::MAX_NUMBERS).contains(&self.data.len())
            && (!self.stereo || self.data.len().is_multiple_of(2))
    }
    pub fn frames(&self) -> usize {
        self.data.len() / if self.stereo { 2 } else { 1 }
    }
    pub fn seconds(&self) -> f32 {
        self.frames() as f32 / self.rate as f32
    }
    pub(super) fn bytes(&self) -> usize {
        let more = |m: &Arc<Many>| m.sounds.iter().map(|s| s.data.len()).sum();
        (self.data.len() + self.many.as_ref().map_or(0, more)) * 2
    }
    /// Gain that turns stored numbers back into levels.
    pub(super) fn scale(&self) -> f32 {
        (self.peak as f64 / 32767e6) as f32
    }
    /// One stored number, silent past either end.
    pub(super) fn at(&self, frame: i64, ch: usize) -> f32 {
        let i = if self.stereo {
            frame * 2 + ch as i64
        } else {
            frame
        };
        match usize::try_from(i).ok().and_then(|i| self.data.get(i)) {
            Some(x) => *x as f32,
            None => 0.,
        }
    }
    /// Highest level in each of `n` equal parts, for drawing.
    pub fn outline(&self, n: usize) -> Vec<f32> {
        let step = (self.data.len() / n.max(1)).max(1);
        self.data
            .chunks(step)
            .take(n)
            .map(|c| c.iter().fold(0f32, |a, x| a.max((*x as f32).abs())) / 32767.)
            .collect()
    }
}

const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
fn encode(data: &[i16]) -> String {
    let bytes: Vec<u8> = data.iter().flat_map(|x| x.to_le_bytes()).collect();
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = c
            .iter()
            .chain([0, 0].iter())
            .take(3)
            .fold(0u32, |n, b| n << 8 | *b as u32);
        for i in 0..4 {
            if i <= c.len() {
                out.push(DIGITS[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}
fn decode(text: &str) -> Result<Vec<i16>> {
    ensure!(
        text.len() <= many::MAX_NUMBERS * 3 && text.len().is_multiple_of(4),
        "Damaged recording"
    );
    let text = text.trim_end_matches('=').as_bytes();
    let mut bytes = Vec::with_capacity(text.len() * 3 / 4);
    for c in text.chunks(4) {
        let mut n = 0u32;
        for b in c {
            let v = match b {
                b'A'..=b'Z' => b - b'A',
                b'a'..=b'z' => b - b'a' + 26,
                b'0'..=b'9' => b - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                _ => None.context("Damaged recording")?,
            };
            n = n << 6 | v as u32;
        }
        n <<= 6 * (4 - c.len());
        bytes.extend_from_slice(&n.to_be_bytes()[1..c.len().max(1)]);
    }
    ensure!(bytes.len().is_multiple_of(2), "Damaged recording");
    Ok(bytes
        .chunks_exact(2)
        .map(|b| i16::from_le_bytes([b[0], b[1]]))
        .collect())
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    rate: u32,
    stereo: bool,
    peak: u32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    data: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    many: Option<Many>,
}
impl Serialize for Sample {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        Written {
            rate: self.rate,
            stereo: self.stereo,
            peak: self.peak,
            // The first of many is written among them.
            data: match self.many {
                Some(_) => String::new(),
                None => encode(&self.data),
            },
            many: self.many.as_deref().cloned(),
        }
        .serialize(s)
    }
}
impl<'de> Deserialize<'de> for Sample {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let w = Written::deserialize(d)?;
        if let Some(many) = w.many {
            return Self::many(many).map_err(D::Error::custom);
        }
        let out = Self {
            rate: w.rate,
            stereo: w.stereo,
            peak: w.peak,
            data: decode(&w.data).map_err(D::Error::custom)?.into(),
            many: None,
        };
        if !out.valid() {
            return Err(D::Error::custom("Damaged recording"));
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recordings_survive_as_text() -> Result<()> {
        for n in 2..9 {
            let data: Vec<i16> = (0..n).map(|i| (i * 9973 - 20000) as i16).collect();
            assert_eq!(decode(&encode(&data))?, data);
        }
        assert!(decode("AA?A").is_err() && decode("AAA").is_err());
        let pcm: Vec<f32> = (0..1000).map(|i| (i as f32 * 0.1).sin() * 0.25).collect();
        let s = Sample::new(&pcm, 48000)?;
        assert!(s.stereo && s.frames() == 500);
        for (i, x) in pcm.iter().enumerate() {
            let y = s.at(i as i64 / 2, i % 2) * s.scale();
            assert!((x - y).abs() < 1e-5);
        }
        let back: Sample = serde_json::from_slice(&serde_json::to_vec(&s)?)?;
        assert_eq!(back, s);
        // Equal sides are kept once, and long recordings are cut.
        let pcm = vec![0.5; 48000 * 2 * 11];
        let s = Sample::new(&pcm, 48000)?;
        assert!(!s.stereo && s.frames() == 480_000);
        assert_eq!((s.at(-1, 0), s.at(480_000, 1)), (0., 0.));
        assert!(Sample::new(&[], 48000).is_err());
        assert!(Sample::new(&[0.; 8], 1).is_err());
        assert!(serde_json::from_str::<Sample>(
            r#"{"rate":48000,"stereo":true,"peak":1,"data":"AAAA"}"#
        )
        .is_err());
        Ok(())
    }
}

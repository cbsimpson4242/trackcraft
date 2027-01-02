// SPDX-License-Identifier: GPL-3.0-or-later
//! A complete FLAC reader after RFC 9639: every block size, rate, depth from 4
//! to 32 bits and channel assignment. Checksums of headers and frames, and the
//! one of the whole audio where the file has it, must all match.
use super::{Hint, Info, Input, Source};
use crate::audio::mastering::flac::{crc16_step, crc8, Md5};
use crate::lang::Context;
use anyhow::Result;
use std::io::SeekFrom;

const MAX_ORDER: usize = 32;
/// Metadata blocks looked at. Real files have a handful.
const MAX_BLOCKS: usize = 4096;

/// Takes single bytes only as they are needed, so nothing is read past the end
/// of a frame and its checksum covers exactly the bytes taken.
struct Bits {
    input: Box<dyn Input>,
    buf: Vec<u8>,
    at: usize,
    hold: u64,
    count: u32,
    crc: u16,
}
impl Bits {
    fn new(input: Box<dyn Input>) -> Self {
        Self {
            input,
            buf: vec![],
            at: 0,
            hold: 0,
            count: 0,
            crc: 0,
        }
    }
    /// The next byte, or None at the end of the file.
    fn next(&mut self) -> Result<Option<u8>> {
        if self.at == self.buf.len() {
            self.buf.resize(1 << 15, 0);
            let n = loop {
                match self.input.read(&mut self.buf) {
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                    other => break other?,
                }
            };
            self.buf.truncate(n);
            self.at = 0;
            if n == 0 {
                return Ok(None);
            }
        }
        let b = self.buf[self.at];
        self.at += 1;
        self.crc = crc16_step(self.crc, b);
        Ok(Some(b))
    }
    fn byte(&mut self) -> Result<u8> {
        self.next()?.context("The FLAC file is cut short")
    }
    /// Up to 40 bits.
    fn get(&mut self, n: u32) -> Result<u64> {
        while self.count < n {
            self.hold = self.hold << 8 | u64::from(self.byte()?);
            self.count += 8;
        }
        self.count -= n;
        Ok(self.hold >> self.count & ((1 << n) - 1))
    }
    fn signed(&mut self, n: u32) -> Result<i64> {
        if n == 0 {
            return Ok(0);
        }
        Ok((self.get(n)? as i64) << (64 - n) >> (64 - n))
    }
    /// Zeros before the next one. More than `most` cannot be right.
    fn unary(&mut self, most: u64) -> Result<u64> {
        let mut zeros = 0;
        loop {
            let left = self.hold & ((1 << self.count) - 1);
            if left != 0 {
                let lead = u64::from(self.count - (64 - left.leading_zeros()));
                self.count -= lead as u32 + 1;
                return Ok(zeros + lead);
            }
            zeros += u64::from(self.count);
            ensure!(zeros <= most, "Damaged FLAC audio");
            self.hold = u64::from(self.byte()?);
            self.count = 8;
        }
    }
    fn align(&mut self) {
        self.count = 0;
    }
}

pub(super) struct Flac {
    bits: Bits,
    info: Info,
    /// Frames the file says it has, or zero.
    total: u64,
    done: u64,
    sum: Option<(Md5, [u8; 16])>,
    raw: Vec<u8>,
    side: Vec<Vec<i64>>,
    over: bool,
}
impl Flac {
    /// `from` is where the FLAC mark stands.
    pub fn open(mut input: Box<dyn Input>, from: u64) -> Result<Self> {
        let size = input.seek(SeekFrom::End(0))?;
        let mut at = from + 4;
        let mut head = None;
        let mut hint = Hint::default();
        for n in 0.. {
            ensure!(n < MAX_BLOCKS, "Damaged FLAC description");
            input.seek(SeekFrom::Start(at))?;
            let mut b = [0; 4];
            input
                .read_exact(&mut b)
                .context("The FLAC file is cut short")?;
            let len = u64::from(u32::from_be_bytes([0, b[1], b[2], b[3]]));
            at += 4 + len;
            ensure!(at <= size, "The FLAC file is cut short");
            match b[0] & 127 {
                0 if len == 34 && n == 0 => {
                    let mut b = [0; 34];
                    input.read_exact(&mut b)?;
                    head = Some(b);
                }
                4 if len <= 1 << 20 => {
                    let mut b = vec![0; len as usize];
                    input.read_exact(&mut b)?;
                    hint = comments(&b);
                }
                127 => bail!("Damaged FLAC description"),
                _ => {}
            }
            if b[0] & 128 != 0 {
                break;
            }
        }
        let b = head.context("This FLAC file does not say what it holds")?;
        let word = u64::from_be_bytes([b[10], b[11], b[12], b[13], b[14], b[15], b[16], b[17]]);
        let rate = (word >> 44) as u32;
        let channels = (word >> 41 & 7) as usize + 1;
        let depth = (word >> 36 & 31) as u16 + 1;
        let total = word & ((1 << 36) - 1);
        ensure!(rate > 0 && depth >= 4, "Unsupported FLAC format");
        let mut md5 = [0; 16];
        md5.copy_from_slice(&b[18..]);
        input.seek(SeekFrom::Start(at))?;
        Ok(Self {
            bits: Bits::new(input),
            info: Info {
                kind: "FLAC",
                rate,
                channels,
                bits: depth,
                float: false,
                frames: (total > 0).then_some(total),
                mask: 0,
                hint: hint.checked(total),
            },
            total,
            done: 0,
            sum: (md5 != [0; 16]).then(|| (Md5::new(), md5)),
            raw: vec![],
            side: vec![vec![]; channels],
            over: false,
        })
    }
    /// Decode the next frame into `side`. False at the end.
    fn frame(&mut self) -> Result<bool> {
        let r = &mut self.bits;
        (r.crc, r.count, r.hold) = (0, 0, 0);
        let Some(first) = r.next()? else {
            return Ok(false);
        };
        let mut head = vec![first];
        let mut take = |r: &mut Bits| -> Result<u8> {
            let b = r.byte()?;
            head.push(b);
            Ok(b)
        };
        let second = take(r)?;
        ensure!(
            first == 0xFF && second & 0xFE == 0xF8,
            "Damaged FLAC audio: a frame is missing"
        );
        let sizes = take(r)?;
        let kinds = take(r)?;
        // The number of the frame, coded like a character.
        let lead = take(r)?;
        for _ in 1..lead.leading_ones() {
            take(r)?;
        }
        let n = match sizes >> 4 {
            0 => bail!("Damaged FLAC audio"),
            1 => 192,
            c @ 2..=5 => 576 << (c - 2),
            6 => usize::from(take(r)?) + 1,
            7 => usize::from(u16::from_be_bytes([take(r)?, take(r)?])) + 1,
            c => 256 << (c - 8),
        };
        let rate = match sizes & 15 {
            0 => self.info.rate,
            c @ 1..=11 => {
                const RATES: [u32; 11] = [
                    88_200, 176_400, 192_000, 8_000, 16_000, 22_050, 24_000, 32_000, 44_100,
                    48_000, 96_000,
                ];
                RATES[usize::from(c) - 1]
            }
            12 => u32::from(take(r)?) * 1000,
            c @ (13 | 14) => {
                let x = u32::from(u16::from_be_bytes([take(r)?, take(r)?]));
                x * if c == 13 { 1 } else { 10 }
            }
            _ => bail!("Damaged FLAC audio"),
        };
        let depth = match kinds >> 1 & 7 {
            0 => self.info.bits,
            1 => 8,
            2 => 12,
            4 => 16,
            5 => 20,
            6 => 24,
            7 => 32,
            _ => bail!("Damaged FLAC audio"),
        };
        let code = kinds >> 4;
        let channels = match code {
            0..=7 => usize::from(code) + 1,
            8..=10 => 2,
            _ => bail!("Damaged FLAC audio"),
        };
        ensure!(r.byte()? == crc8(&head), "Damaged FLAC audio: bad header");
        ensure!(
            (rate, depth, channels) == (self.info.rate, self.info.bits, self.info.channels),
            "This FLAC file changes its format on the way"
        );
        for (i, side) in self.side.iter_mut().enumerate() {
            // A difference of two channels needs one more bit.
            let wide = matches!((code, i), (8, 1) | (9, 0) | (10, 1));
            subframe(r, n, u32::from(depth) + u32::from(wide), side)?;
        }
        r.align();
        let sum = r.crc;
        let stored = u16::from_be_bytes([r.byte()?, r.byte()?]);
        ensure!(sum == stored, "Damaged FLAC audio: bad checksum");
        if code >= 8 {
            let (a, b) = self.side.split_at_mut(1);
            for (a, b) in a[0].iter_mut().zip(&mut b[0]) {
                (*a, *b) = match code {
                    8 => (*a, *a - *b),
                    9 => (*a + *b, *b),
                    _ => {
                        let sum = *a << 1 | *b & 1;
                        ((sum + *b) >> 1, (sum - *b) >> 1)
                    }
                };
            }
        }
        Ok(true)
    }
}
impl Source for Flac {
    fn info(&self) -> &Info {
        &self.info
    }
    fn read(&mut self, out: &mut Vec<f32>) -> Result<usize> {
        if self.over {
            return Ok(0);
        }
        let end = self.total > 0 && self.done >= self.total;
        if end || !self.frame()? {
            self.over = true;
            ensure!(
                self.done >= self.total,
                "The FLAC file is shorter than it says. It may be cut off"
            );
            if let Some((sum, want)) = self.sum.take() {
                ensure!(
                    sum.finish() == want,
                    "The checksum of this FLAC file does not match its audio"
                );
            }
            return Ok(0);
        }
        let n = self.side[0].len();
        let scale = 2f32.powi(i32::from(self.info.bits) - 1);
        let bytes = usize::from(self.info.bits).div_ceil(8);
        self.raw.clear();
        for i in 0..n {
            for side in &self.side {
                let x = side[i];
                out.push(x as f32 / scale);
                self.raw.extend_from_slice(&x.to_le_bytes()[..bytes]);
            }
        }
        if let Some((sum, _)) = &mut self.sum {
            sum.push(&self.raw);
        }
        self.done += n as u64;
        Ok(n)
    }
}

fn subframe(r: &mut Bits, n: usize, bits: u32, x: &mut Vec<i64>) -> Result<()> {
    x.clear();
    ensure!(r.get(1)? == 0, "Damaged FLAC audio");
    let kind = r.get(6)? as usize;
    // Low bits that are zero throughout are left out.
    let spare = match r.get(1)? {
        0 => 0,
        _ => r.unary(u64::from(bits))? as u32 + 1,
    };
    ensure!(spare < bits, "Damaged FLAC audio");
    let bits = bits - spare;
    match kind {
        0 => {
            let v = r.signed(bits)?;
            x.resize(n, v);
        }
        1 => {
            for _ in 0..n {
                x.push(r.signed(bits)?);
            }
        }
        8..=12 => {
            const FIXED: [&[i64]; 5] = [&[], &[1], &[2, -1], &[3, -3, 1], &[4, -6, 4, -1]];
            warm(r, n, bits, kind - 8, x)?;
            residual(r, n, bits, FIXED[kind - 8], 0, x)?;
        }
        32..=63 => {
            let order = kind - 31;
            warm(r, n, bits, order, x)?;
            let precision = r.get(4)? as u32 + 1;
            ensure!(precision < 16, "Damaged FLAC audio");
            let shift = r.signed(5)?;
            ensure!(shift >= 0, "Damaged FLAC audio");
            let mut coefs = [0; MAX_ORDER];
            for c in &mut coefs[..order] {
                *c = r.signed(precision)?;
            }
            residual(r, n, bits, &coefs[..order], shift as u32, x)?;
        }
        _ => bail!("Damaged FLAC audio"),
    }
    if spare > 0 {
        x.iter_mut().for_each(|x| *x <<= spare);
    }
    Ok(())
}
fn warm(r: &mut Bits, n: usize, bits: u32, order: usize, x: &mut Vec<i64>) -> Result<()> {
    ensure!(order <= n, "Damaged FLAC audio");
    for _ in 0..order {
        x.push(r.signed(bits)?);
    }
    Ok(())
}
fn residual(
    r: &mut Bits,
    n: usize,
    bits: u32,
    coefs: &[i64],
    shift: u32,
    x: &mut Vec<i64>,
) -> Result<()> {
    let width = match r.get(2)? {
        0 => 4,
        1 => 5,
        _ => bail!("Damaged FLAC audio"),
    };
    let parts = 1usize << r.get(4)?;
    ensure!(
        n.is_multiple_of(parts) && n / parts >= coefs.len(),
        "Damaged FLAC audio"
    );
    for i in 0..parts {
        let count = n / parts - if i == 0 { coefs.len() } else { 0 };
        let k = r.get(width)? as u32;
        let plain = k == (1 << width) - 1;
        let raw = if plain { r.get(5)? as u32 } else { 0 };
        for _ in 0..count {
            let e = if plain {
                r.signed(raw)?
            } else {
                let v = r.unary(1 << 33 >> k)? << k | r.get(k)?;
                (v >> 1) as i64 ^ -((v & 1) as i64)
            };
            let sum: i64 = coefs.iter().zip(x.iter().rev()).map(|(c, x)| c * x).sum();
            let v = (sum >> shift) + e;
            ensure!(v >> (bits - 1) == v >> 63, "Damaged FLAC audio");
            x.push(v);
        }
    }
    Ok(())
}

/// Tempo from the tags, which are lines of `NAME=value`.
fn comments(b: &[u8]) -> Hint {
    let mut hint = Hint::default();
    let mut at = 0;
    let mut next = |n: Option<usize>| -> Option<&[u8]> {
        let n = match n {
            Some(n) => n,
            None => {
                let w = b.get(at..at + 4)?;
                at += 4;
                u32::from_le_bytes([w[0], w[1], w[2], w[3]]) as usize
            }
        };
        let part = b.get(at..at.checked_add(n)?)?;
        at += n;
        Some(part)
    };
    if next(None).is_none() || next(Some(4)).is_none() {
        return hint;
    }
    while let Some(line) = next(None) {
        let line = String::from_utf8_lossy(line);
        if let Some((name, value)) = line.split_once('=') {
            if ["BPM", "TEMPO"]
                .iter()
                .any(|n| name.eq_ignore_ascii_case(n))
            {
                hint.bpm = value.trim().parse().ok();
            }
        }
    }
    hint
}

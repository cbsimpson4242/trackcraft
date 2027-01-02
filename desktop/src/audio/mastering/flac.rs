// SPDX-License-Identifier: GPL-3.0-or-later
//! Lossless stereo FLAC, written without external programs.
//!
//! Frames follow the streamable subset in RFC 9639. Every frame is decoded
//! again before it is written, so a file is only finished when it holds
//! exactly the samples it was given.
use crate::audio::exact::Exact;
use crate::lang::Context;
use anyhow::Result;
use std::{
    f64::consts::PI,
    io::{Seek, SeekFrom, Write},
};

const BLOCK: usize = 4096;
const MAX_ORDER: usize = 12;
const PRECISION: u32 = 14;

// ------------------------------------------------------------------ bits

#[derive(Default)]
struct Bits {
    bytes: Vec<u8>,
    hold: u64,
    count: u32,
}
impl Bits {
    /// Append the low `n` bits of `v`, most significant first.
    fn put(&mut self, v: u64, n: u32) {
        debug_assert!(n <= 32);
        self.hold = (self.hold << n) | (v & ((1 << n) - 1));
        self.count += n;
        while self.count >= 8 {
            self.count -= 8;
            self.bytes.push((self.hold >> self.count) as u8);
        }
    }
    fn signed(&mut self, v: i64, n: u32) {
        self.put(v as u64, n);
    }
    fn unary(&mut self, mut zeros: u64) {
        while zeros >= 32 {
            self.put(0, 32);
            zeros -= 32;
        }
        self.put(1, zeros as u32 + 1);
    }
    fn align(&mut self) {
        if self.count > 0 {
            self.put(0, 8 - self.count);
        }
    }
}
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}
impl Reader<'_> {
    fn bit(&mut self) -> Result<u64> {
        let byte = self.bytes.get(self.at / 8).context("Truncated FLAC")?;
        let bit = byte >> (7 - self.at % 8) & 1;
        self.at += 1;
        Ok(u64::from(bit))
    }
    fn get(&mut self, mut n: u32) -> Result<u64> {
        let mut v = 0;
        while n > 0 {
            let byte = *self.bytes.get(self.at / 8).context("Truncated FLAC")?;
            let free = 8 - (self.at % 8) as u32;
            let take = free.min(n);
            let part = u64::from(byte) >> (free - take) & ((1 << take) - 1);
            v = v << take | part;
            self.at += take as usize;
            n -= take;
        }
        Ok(v)
    }
    fn signed(&mut self, n: u32) -> Result<i64> {
        let v = self.get(n)? as i64;
        Ok(v << (64 - n) >> (64 - n))
    }
    fn unary(&mut self) -> Result<u64> {
        let mut n = 0;
        while self.bit()? == 0 {
            n += 1;
        }
        Ok(n)
    }
}
pub(crate) fn crc8(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0, |mut crc, b| {
        crc ^= b;
        for _ in 0..8 {
            crc = crc << 1 ^ if crc & 0x80 != 0 { 7 } else { 0 };
        }
        crc
    })
}
const fn crc_table() -> [u16; 256] {
    let mut table = [0; 256];
    let mut i = 0;
    while i < 256 {
        let mut crc = (i as u16) << 8;
        let mut bit = 0;
        while bit < 8 {
            crc = crc << 1 ^ if crc & 0x8000 != 0 { 0x8005 } else { 0 };
            bit += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
}
/// The frame checksum after one more byte.
pub(crate) fn crc16_step(crc: u16, byte: u8) -> u16 {
    static TABLE: [u16; 256] = crc_table();
    crc << 8 ^ TABLE[usize::from((crc >> 8) as u8 ^ byte)]
}
fn crc16(bytes: &[u8]) -> u16 {
    bytes.iter().fold(0, |crc, b| crc16_step(crc, *b))
}

// ------------------------------------------------------------------- md5

/// The checksum FLAC stores for the unencoded audio.
pub(crate) struct Md5 {
    state: [u32; 4],
    table: [u32; 64],
    hold: Vec<u8>,
    len: u64,
}
impl Md5 {
    pub(crate) fn new() -> Self {
        Self {
            state: [0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476],
            table: std::array::from_fn(|i| ((i as f64 + 1.).xsin().abs() * 4294967296.) as u32),
            hold: Vec::with_capacity(64),
            len: 0,
        }
    }
    fn chunk(&mut self, bytes: &[u8]) {
        const TURN: [[u32; 4]; 4] = [
            [7, 12, 17, 22],
            [5, 9, 14, 20],
            [4, 11, 16, 23],
            [6, 10, 15, 21],
        ];
        let mut words = [0u32; 16];
        for (w, b) in words.iter_mut().zip(bytes.chunks_exact(4)) {
            *w = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        }
        let [mut a, mut b, mut c, mut d] = self.state;
        for i in 0..64 {
            let (mix, word) = match i / 16 {
                0 => (b & c | !b & d, i),
                1 => (d & b | !d & c, 5 * i + 1),
                2 => (b ^ c ^ d, 3 * i + 5),
                _ => (c ^ (b | !d), 7 * i),
            };
            let sum = a
                .wrapping_add(mix)
                .wrapping_add(self.table[i])
                .wrapping_add(words[word % 16]);
            (a, d, c) = (d, c, b);
            b = b.wrapping_add(sum.rotate_left(TURN[i / 16][i % 4]));
        }
        for (s, v) in self.state.iter_mut().zip([a, b, c, d]) {
            *s = s.wrapping_add(v);
        }
    }
    pub(crate) fn push(&mut self, mut bytes: &[u8]) {
        self.len += bytes.len() as u64;
        if !self.hold.is_empty() {
            let n = bytes.len().min(64 - self.hold.len());
            self.hold.extend(&bytes[..n]);
            bytes = &bytes[n..];
            if self.hold.len() < 64 {
                return;
            }
            let full = std::mem::take(&mut self.hold);
            self.chunk(&full);
        }
        let mut chunks = bytes.chunks_exact(64);
        for c in &mut chunks {
            self.chunk(c);
        }
        self.hold.extend(chunks.remainder());
    }
    pub(crate) fn finish(mut self) -> [u8; 16] {
        let bits = self.len * 8;
        let pad = 1 + (119 - self.len % 64) % 64;
        let mut end = vec![0; pad as usize];
        end[0] = 0x80;
        end.extend(bits.to_le_bytes());
        self.push(&end);
        let mut out = [0; 16];
        for (o, s) in out.chunks_exact_mut(4).zip(self.state) {
            o.copy_from_slice(&s.to_le_bytes());
        }
        out
    }
}
/// Interleaved little-endian PCM, as stored in WAV and hashed by FLAC.
pub(super) fn pack(pcm: &[i32], bits: u16, out: &mut Vec<u8>) {
    let size = usize::from(bits / 8);
    for v in pcm {
        out.extend(&v.to_le_bytes()[..size]);
    }
}

// --------------------------------------------------------------- encoder

enum Kind {
    Constant,
    Verbatim,
    Fixed,
    Linear { coefs: Vec<i32>, shift: u32 },
}
struct Rice {
    order: u32,
    params: Vec<u32>,
    bits: u64,
}
struct Plan {
    kind: Kind,
    order: usize,
    residual: Vec<i32>,
    rice: Rice,
    bits: u64,
}
fn fold(v: i32) -> u32 {
    (v << 1 ^ v >> 31) as u32
}
/// The cheapest partitioning of a residual that starts after `order` samples.
fn rice(residual: &[i32], order: usize) -> Rice {
    let n = residual.len() + order;
    let most = n.trailing_zeros().min(8);
    let most = (0..=most).rev().find(|p| n >> p > order).unwrap_or(0);
    let mut sums: Vec<u64> = (0..1usize << most)
        .map(|i| {
            let size = n >> most;
            let from = (i * size).max(order) - order;
            residual[from..(i + 1) * size - order]
                .iter()
                .map(|v| u64::from(fold(*v)))
                .sum()
        })
        .collect();
    let mut best: Option<Rice> = None;
    for p in (0..=most).rev() {
        let size = n >> p;
        let (mut bits, mut params) = (6, Vec::with_capacity(sums.len()));
        for (i, sum) in sums.iter().enumerate() {
            let count = (size - if i == 0 { order } else { 0 }) as u64;
            let guess = (sum / count.max(1)).max(1).ilog2();
            let cost = |k: u32| count * u64::from(k + 1) + (sum >> k);
            let k = (guess.saturating_sub(1)..=(guess + 1).min(30))
                .min_by_key(|k| cost(*k))
                .unwrap_or(0);
            bits += cost(k);
            params.push(k);
        }
        let wide = params.iter().any(|k| *k > 14);
        bits += params.len() as u64 * if wide { 5 } else { 4 };
        if best.as_ref().is_none_or(|b| bits < b.bits) {
            best = Some(Rice {
                order: p,
                params,
                bits,
            });
        }
        sums = sums.chunks(2).map(|c| c.iter().sum()).collect();
    }
    best.unwrap()
}
fn fixed(order: usize, h: &[i64]) -> i64 {
    match order {
        0 => 0,
        1 => h[0],
        2 => 2 * h[0] - h[1],
        3 => 3 * (h[0] - h[1]) + h[2],
        _ => 4 * (h[0] + h[2]) - 6 * h[1] - h[3],
    }
}
/// Differences from a prediction that sees the newest sample first. `None`
/// when one does not fit, which the format does not allow.
fn residual(x: &[i64], order: usize, predict: impl Fn(&[i64]) -> i64) -> Option<Vec<i32>> {
    let mut history = [0i64; MAX_ORDER];
    for v in &x[..order] {
        history.copy_within(..MAX_ORDER - 1, 1);
        history[0] = *v;
    }
    x[order..]
        .iter()
        .map(|v| {
            let e = v - predict(&history);
            history.copy_within(..MAX_ORDER - 1, 1);
            history[0] = *v;
            i32::try_from(e).ok().filter(|e| e.abs() < 1 << 30)
        })
        .collect()
}
fn linear(coefs: &[i32], shift: u32, h: &[i64]) -> i64 {
    let sum: i64 = coefs.iter().zip(h).map(|(c, v)| i64::from(*c) * v).sum();
    sum >> shift
}
/// Predictor coefficients from the windowed autocorrelation of a block.
fn predictor(x: &[i64], bits: u32) -> Option<(Vec<i32>, u32)> {
    let n = x.len();
    let taper = (n / 4) as f64;
    let windowed: Vec<f64> = x
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let edge = (i.min(n - 1 - i) as f64 + 0.5) / taper;
            *v as f64
                * if edge < 1. {
                    0.5 - 0.5 * (PI * edge).xcos()
                } else {
                    1.
                }
        })
        .collect();
    let auto: Vec<f64> = (0..=MAX_ORDER)
        .map(|lag| {
            windowed[lag..]
                .iter()
                .zip(&windowed)
                .map(|(a, b)| a * b)
                .sum()
        })
        .collect();
    let mut error = auto[0];
    if error <= 0. {
        return None;
    }
    let mut a = [0f64; MAX_ORDER];
    let mut best = (f64::INFINITY, vec![]);
    for i in 0..MAX_ORDER {
        let sum: f64 = (0..i).map(|j| a[j] * auto[i - j]).sum();
        let k = (auto[i + 1] - sum) / error;
        let old = a;
        a[i] = k;
        for j in 0..i {
            a[j] = old[j] - k * old[i - 1 - j];
        }
        error *= 1. - k * k;
        if !error.is_finite() || error <= 0. {
            break;
        }
        // Expected size of the residual and of the coefficients.
        let each = (0.5 * (error / n as f64).xlog2() + 1.).max(1.);
        let cost = each * n as f64 + (i as u32 + 1) as f64 * f64::from(bits + PRECISION);
        if cost < best.0 {
            best = (cost, a[..=i].to_vec());
        }
    }
    let top = best.1.iter().fold(0f64, |m, v| m.max(v.abs()));
    if top <= 0. {
        return None;
    }
    let limit = (1 << (PRECISION - 1)) - 1;
    let shift = (PRECISION as i32 - 2 - top.xlog2().floor() as i32).clamp(0, 15) as u32;
    let mut carry = 0.;
    let coefs = best
        .1
        .iter()
        .map(|v| {
            carry += v * f64::from(1 << shift);
            let q = (carry.round() as i32).clamp(-limit - 1, limit);
            carry -= f64::from(q);
            q
        })
        .collect();
    Some((coefs, shift))
}
fn plan(x: &[i64], bits: u32) -> Plan {
    let n = x.len();
    let mut best = Plan {
        kind: Kind::Verbatim,
        order: 0,
        residual: vec![],
        rice: Rice {
            order: 0,
            params: vec![],
            bits: 0,
        },
        bits: 8 + n as u64 * u64::from(bits),
    };
    if x.iter().all(|v| *v == x[0]) {
        best.kind = Kind::Constant;
        best.bits = 8 + u64::from(bits);
        return best;
    }
    let mut offer = |kind: Kind, order: usize, extra: u64, residual: Option<Vec<i32>>| {
        let Some(residual) = residual else { return };
        let rice = rice(&residual, order);
        let bits = 8 + order as u64 * u64::from(bits) + extra + rice.bits;
        if bits < best.bits {
            best = Plan {
                kind,
                order,
                residual,
                rice,
                bits,
            };
        }
    };
    for order in 0..=4.min(n - 1) {
        offer(
            Kind::Fixed,
            order,
            0,
            residual(x, order, |h| fixed(order, h)),
        );
    }
    if n > 4 * MAX_ORDER {
        if let Some((coefs, shift)) = predictor(x, bits) {
            let order = coefs.len();
            let r = residual(x, order, |h| linear(&coefs, shift, h));
            let extra = 9 + order as u64 * u64::from(PRECISION);
            offer(Kind::Linear { coefs, shift }, order, extra, r);
        }
    }
    best
}
fn subframe(out: &mut Bits, x: &[i64], bits: u32, p: &Plan) {
    let code = match &p.kind {
        Kind::Constant => 0,
        Kind::Verbatim => 1,
        Kind::Fixed => 8 + p.order,
        Kind::Linear { .. } => 32 + p.order - 1,
    };
    out.put((code as u64) << 1, 8);
    let plain = match p.kind {
        Kind::Constant => 1,
        Kind::Verbatim => x.len(),
        _ => p.order,
    };
    for v in &x[..plain] {
        out.signed(*v, bits);
    }
    if let Kind::Linear { coefs, shift } = &p.kind {
        out.put(u64::from(PRECISION - 1), 4);
        out.put(u64::from(*shift), 5);
        for c in coefs {
            out.signed(i64::from(*c), PRECISION);
        }
    }
    if matches!(p.kind, Kind::Constant | Kind::Verbatim) {
        return;
    }
    let wide = p.rice.params.iter().any(|k| *k > 14);
    out.put(u64::from(wide), 2);
    out.put(u64::from(p.rice.order), 4);
    let size = x.len() >> p.rice.order;
    let mut rest = &p.residual[..];
    for (i, k) in p.rice.params.iter().enumerate() {
        out.put(u64::from(*k), if wide { 5 } else { 4 });
        let (part, next) = rest.split_at(size - if i == 0 { p.order } else { 0 });
        rest = next;
        for v in part {
            let v = fold(*v);
            out.unary(u64::from(v >> k));
            out.put(u64::from(v), *k);
        }
    }
}
/// Rates with a code of their own keep the stream inside the subset.
fn rate_code(rate: u32) -> u64 {
    match rate {
        88_200 => 1,
        176_400 => 2,
        192_000 => 3,
        32_000 => 8,
        44_100 => 9,
        48_000 => 10,
        96_000 => 11,
        _ => 0,
    }
}
fn encode(pcm: &[i32], bits: u32, rate: u32, number: u64) -> Vec<u8> {
    let left: Vec<i64> = pcm.iter().step_by(2).map(|v| i64::from(*v)).collect();
    let right: Vec<i64> = pcm
        .iter()
        .skip(1)
        .step_by(2)
        .map(|v| i64::from(*v))
        .collect();
    let side: Vec<i64> = left.iter().zip(&right).map(|(l, r)| l - r).collect();
    let mid: Vec<i64> = left.iter().zip(&right).map(|(l, r)| (l + r) >> 1).collect();
    let (l, r) = (plan(&left, bits), plan(&right, bits));
    let (s, m) = (plan(&side, bits + 1), plan(&mid, bits));
    let (code, _) = [
        (1, l.bits + r.bits),
        (8, l.bits + s.bits),
        (9, s.bits + r.bits),
        (10, m.bits + s.bits),
    ]
    .into_iter()
    .min_by_key(|c| c.1)
    .unwrap();
    let mut out = Bits::default();
    out.put(0b1111_1111_1111_1000, 16);
    out.put(if left.len() == BLOCK { 12 } else { 7 }, 4);
    out.put(rate_code(rate), 4);
    out.put(code, 4);
    out.put(if bits == 16 { 4 } else { 6 }, 3);
    out.put(0, 1);
    // The frame number uses the UTF-8 scheme, extended to 36 bits.
    if number < 0x80 {
        out.put(number, 8);
    } else {
        let more = (2..=7).find(|n| number < 1 << (5 * n + 1)).unwrap_or(7) - 1;
        let lead = 0xff << (7 - more) & 0xff;
        out.put(lead | number >> (6 * more), 8);
        for i in (0..more).rev() {
            out.put(0x80 | (number >> (6 * i) & 0x3f), 8);
        }
    }
    if left.len() != BLOCK {
        out.put(left.len() as u64 - 1, 16);
    }
    let check = crc8(&out.bytes);
    out.put(u64::from(check), 8);
    let first = if code == 9 {
        (&side, bits + 1, &s)
    } else if code == 10 {
        (&mid, bits, &m)
    } else {
        (&left, bits, &l)
    };
    let second = if code == 8 || code == 10 {
        (&side, bits + 1, &s)
    } else {
        (&right, bits, &r)
    };
    for (x, bits, plan) in [first, second] {
        subframe(&mut out, x, bits, plan);
    }
    out.align();
    let check = crc16(&out.bytes);
    out.put(u64::from(check), 16);
    out.bytes
}

// --------------------------------------------------------------- decoder

fn read_subframe(r: &mut Reader<'_>, n: usize, bits: u32) -> Result<Vec<i64>> {
    let code = r.get(8)?;
    ensure!(code & 0x81 == 0, "Unsupported FLAC subframe");
    let code = code as usize >> 1;
    let mut x = Vec::with_capacity(n);
    let order = match code {
        0 => {
            let v = r.signed(bits)?;
            return Ok(vec![v; n]);
        }
        1 => n,
        8..=12 => code - 8,
        32..=63 => code - 31,
        _ => bail!("Unsupported FLAC subframe"),
    };
    ensure!(
        order <= n && (code == 1 || order <= MAX_ORDER),
        "Bad FLAC order"
    );
    for _ in 0..order {
        x.push(r.signed(bits)?);
    }
    if code == 1 {
        return Ok(x);
    }
    let mut coefs = vec![];
    let mut shift = 0;
    if code >= 32 {
        let precision = r.get(4)? as u32 + 1;
        shift = r.get(5)? as u32;
        for _ in 0..order {
            coefs.push(r.signed(precision)? as i32);
        }
    }
    let width = match r.get(2)? {
        0 => 4,
        1 => 5,
        _ => bail!("Unsupported FLAC residual"),
    };
    let parts = 1usize << r.get(4)?;
    ensure!(
        n.is_multiple_of(parts) && n / parts >= order,
        "Bad FLAC partitions"
    );
    let mut history = [0i64; MAX_ORDER];
    for (h, v) in history.iter_mut().zip(x.iter().rev()) {
        *h = *v;
    }
    for i in 0..parts {
        let k = r.get(width)? as u32;
        ensure!(k < (1 << width) - 1, "Unsupported FLAC residual");
        for _ in 0..n / parts - if i == 0 { order } else { 0 } {
            let v = r.unary()? << k | r.get(k)?;
            let e = (v >> 1) as i64 ^ -((v & 1) as i64);
            let guess = if code >= 32 {
                linear(&coefs, shift, &history)
            } else {
                fixed(order, &history)
            };
            let v = e.wrapping_add(guess);
            // Damaged data must not run away through the predictor.
            ensure!(v >> (bits - 1) == v >> 63, "FLAC sample out of range");
            history.copy_within(..MAX_ORDER - 1, 1);
            history[0] = v;
            x.push(v);
        }
    }
    Ok(x)
}
/// Decode one frame made by `encode` and return its length in bytes.
fn decode(bytes: &[u8], bits: u32, rate: u32, number: u64, pcm: &mut Vec<i32>) -> Result<usize> {
    let mut r = Reader { bytes, at: 0 };
    ensure!(r.get(16)? == 0xfff8, "Lost FLAC frame sync");
    let size = r.get(4)?;
    ensure!(r.get(4)? == rate_code(rate), "Wrong FLAC rate");
    let code = r.get(4)?;
    ensure!(
        r.get(4)? == if bits == 16 { 8 } else { 12 },
        "Wrong FLAC depth"
    );
    let lead = r.get(8)?;
    let ones = (lead as u8).leading_ones();
    let mut index = if ones == 0 {
        lead
    } else {
        lead & (0x7f >> ones)
    };
    for _ in 1..ones {
        index = index << 6 | r.get(8)? & 0x3f;
    }
    ensure!(index == number, "Wrong FLAC frame number");
    let n = match size {
        12 => BLOCK,
        7 => r.get(16)? as usize + 1,
        _ => bail!("Unsupported FLAC block size"),
    };
    let head = r.at / 8;
    ensure!(
        r.get(8)? == u64::from(crc8(&bytes[..head])),
        "FLAC header check failed"
    );
    ensure!(matches!(code, 1 | 8 | 9 | 10), "Unsupported FLAC channels");
    let a = read_subframe(&mut r, n, bits + u32::from(code == 9))?;
    let b = read_subframe(&mut r, n, bits + u32::from(matches!(code, 8 | 10)))?;
    let end = r.at.div_ceil(8);
    r.at = end * 8;
    ensure!(
        r.get(16)? == u64::from(crc16(&bytes[..end])),
        "FLAC frame check failed"
    );
    for (a, b) in a.into_iter().zip(b) {
        let (left, right) = match code {
            1 => (a, b),
            8 => (a, a - b),
            9 => (a + b, b),
            _ => {
                let sum = a << 1 | b & 1;
                ((sum + b) >> 1, (sum - b) >> 1)
            }
        };
        pcm.extend([left as i32, right as i32]);
    }
    Ok(end + 2)
}

// ---------------------------------------------------------------- stream

pub(crate) struct Writer<W: Write + Seek> {
    out: W,
    bits: u16,
    rate: u32,
    hold: Vec<i32>,
    frame: u64,
    total: u64,
    sizes: (usize, usize),
    md5: Md5,
    /// No other block of metadata follows the first one.
    last: bool,
}
impl<W: Write + Seek> Writer<W> {
    #[cfg(test)]
    pub fn new(out: W, rate: u32, bits: u16) -> Result<Self> {
        Self::tagged(out, rate, bits, vec![])
    }
    /// With a block of comments, if there are any.
    pub fn tagged(out: W, rate: u32, bits: u16, more: Vec<u8>) -> Result<Self> {
        ensure!(matches!(bits, 16 | 24), "FLAC holds 16 or 24 bits");
        ensure!(rate > 0 && rate < 1 << 20, "Unsupported FLAC rate");
        let mut w = Self {
            out,
            bits,
            rate,
            hold: Vec::with_capacity(BLOCK * 4),
            frame: 0,
            total: 0,
            sizes: (usize::MAX, 0),
            md5: Md5::new(),
            last: more.is_empty(),
        };
        w.header([0; 16])?;
        if !w.last {
            ensure!(more.len() < 1 << 24, "These tags are too long");
            // The last block, with comments in it.
            w.out.write_all(&(0x8400_0000 | more.len() as u32).to_be_bytes())?;
            w.out.write_all(&more)?;
        }
        Ok(w)
    }
    fn header(&mut self, md5: [u8; 16]) -> Result<()> {
        let mut h = Bits::default();
        h.bytes.extend(b"fLaC");
        // 34 bytes of stream information. It says whether it is the only block.
        h.put(if self.last { 0x8000_0022 } else { 0x22 }, 32);
        h.put(BLOCK as u64, 16);
        h.put(BLOCK as u64, 16);
        let known = self.sizes.1 > 0;
        h.put(if known { self.sizes.0 as u64 } else { 0 }, 24);
        h.put(self.sizes.1 as u64, 24);
        h.put(u64::from(self.rate), 20);
        h.put(1, 3);
        h.put(u64::from(self.bits) - 1, 5);
        h.put(self.total >> 32, 4);
        h.put(self.total, 32);
        h.bytes.extend(md5);
        self.out.write_all(&h.bytes)?;
        Ok(())
    }
    /// Append interleaved stereo samples.
    pub fn write(&mut self, pcm: &[i32]) -> Result<()> {
        self.hold.extend(pcm);
        let whole = self.hold.len() / (BLOCK * 2) * BLOCK * 2;
        for at in (0..whole).step_by(BLOCK * 2) {
            self.block(at, at + BLOCK * 2)?;
        }
        self.hold.drain(..whole);
        Ok(())
    }
    fn block(&mut self, from: usize, to: usize) -> Result<()> {
        let pcm = &self.hold[from..to];
        let bits = u32::from(self.bits);
        let bytes = encode(pcm, bits, self.rate, self.frame);
        let mut back = Vec::with_capacity(pcm.len());
        let used = decode(&bytes, bits, self.rate, self.frame, &mut back)?;
        ensure!(
            used == bytes.len() && back == pcm,
            "FLAC verification failed at frame {frame}",
            frame = self.frame
        );
        let mut raw = Vec::with_capacity(pcm.len() * 3);
        pack(pcm, self.bits, &mut raw);
        self.md5.push(&raw);
        self.out.write_all(&bytes)?;
        self.sizes.0 = self.sizes.0.min(bytes.len());
        self.sizes.1 = self.sizes.1.max(bytes.len());
        self.total += pcm.len() as u64 / 2;
        self.frame += 1;
        Ok(())
    }
    pub fn finish(mut self) -> Result<W> {
        if !self.hold.is_empty() {
            self.block(0, self.hold.len())?;
        }
        ensure!(self.total < 1 << 36, "Too long for FLAC");
        let md5 = std::mem::replace(&mut self.md5, Md5::new()).finish();
        self.out.seek(SeekFrom::Start(0))?;
        self.header(md5)?;
        self.out.flush()?;
        Ok(self.out)
    }
}

/// Decode a whole file from this encoder: rate, bits and interleaved samples.
#[cfg(test)]
pub(super) fn read(bytes: &[u8]) -> Result<(u32, u16, Vec<i32>)> {
    ensure!(
        bytes.starts_with(b"fLaC\x80\0\0\x22"),
        "Not a plain FLAC file"
    );
    let mut r = Reader {
        bytes: &bytes[..42],
        at: 18 * 8,
    };
    let rate = r.get(20)? as u32;
    ensure!(r.get(3)? == 1, "Not stereo");
    let bits = r.get(5)? as u16 + 1;
    let total = r.get(4)? << 32 | r.get(32)?;
    let (mut at, mut frame, mut pcm) = (42, 0, vec![]);
    while at < bytes.len() {
        at += decode(&bytes[at..], bits.into(), rate, frame, &mut pcm)?;
        frame += 1;
    }
    ensure!(pcm.len() as u64 == total * 2, "Wrong FLAC length");
    let mut raw = vec![];
    pack(&pcm, bits, &mut raw);
    let mut md5 = Md5::new();
    md5.push(&raw);
    ensure!(md5.finish() == bytes[26..42], "Wrong FLAC checksum");
    Ok((rate, bits, pcm))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn noise(state: &mut u64) -> i32 {
        *state ^= *state << 13;
        *state ^= *state >> 7;
        *state ^= *state << 17;
        (*state >> 32) as i32
    }
    fn file(pcm: &[i32], rate: u32, bits: u16) -> Result<Vec<u8>> {
        let mut w = Writer::new(Cursor::new(vec![]), rate, bits)?;
        for part in pcm.chunks(2 * 777) {
            w.write(part)?;
        }
        Ok(w.finish()?.into_inner())
    }
    /// Easy, hard, silent, extreme and very short material.
    fn cases(bits: u16) -> Vec<Vec<i32>> {
        let top = (1i32 << (bits - 1)) - 1;
        let mut seed = 77;
        let mut out: Vec<Vec<i32>> = vec![
            vec![0; 20_000],
            vec![-top - 1; 9_000],
            (0..30_000)
                .map(|_| noise(&mut seed) >> (32 - bits))
                .collect(),
            (0..30_000).map(|_| noise(&mut seed) >> 30).collect(),
            // Full-scale alternation is the worst case for the side channel.
            (0..20_000)
                .map(|i| if (i / 2 + i) % 2 == 0 { top } else { -top - 1 })
                .collect(),
            (0..20_000)
                .map(|i| if i == 9_001 { top } else { 0 })
                .collect(),
            (0..60_000)
                .map(|i| {
                    let t = (i / 2) as f64 / 44_100. * 2. * PI;
                    let v = 0.5 * (t * 440.).sin() + 0.2 * (t * (3_000. + (i % 2) as f64)).cos();
                    (v * f64::from(top)) as i32 + (noise(&mut seed) >> 30)
                })
                .collect(),
        ];
        for frames in [1, 2, 3, 5, 15, 17, 4_095, 4_096, 4_097] {
            out.push((0..frames * 2).map(|_| noise(&mut seed) >> 25).collect());
        }
        out
    }

    #[test]
    fn checksum_matches_the_published_vectors() {
        for (text, want) in [
            ("", "d41d8cd98f00b204e9800998ecf8427e"),
            ("message digest", "f96b697d7cb7938d525a2f31aaf161d0"),
            (
                "12345678901234567890123456789012345678901234567890123456789012345678901234567890",
                "57edf4a22be3c955ac49da2e2107b67a",
            ),
        ] {
            let mut m = Md5::new();
            for part in text.as_bytes().chunks(7) {
                m.push(part);
            }
            let hex: String = m.finish().iter().map(|b| format!("{b:02x}")).collect();
            assert_eq!(hex, want);
        }
    }

    #[test]
    fn every_kind_of_material_returns_bit_for_bit() -> Result<()> {
        for bits in [16, 24] {
            for (i, pcm) in cases(bits).into_iter().enumerate() {
                let rate = [44_100, 88_200, 176_400, 192_000][i % 4];
                let bytes = file(&pcm, rate, bits)?;
                assert!(read(&bytes)? == (rate, bits, pcm.clone()), "{bits} {i}");
                // Never much larger than the raw samples, even for noise.
                let raw = pcm.len() * usize::from(bits / 8);
                assert!(bytes.len() < raw + raw / 100 + 64 + 42, "{bits} {i}");
            }
        }
        let tone = cases(16).swap_remove(6);
        assert!(file(&tone, 44_100, 16)?.len() < tone.len());
        assert!(Writer::new(Cursor::new(vec![]), 48_000, 32).is_err());
        Ok(())
    }

    #[test]
    fn damage_is_detected() -> Result<()> {
        let good = file(&cases(24).swap_remove(6), 48_000, 24)?;
        for at in [44, 60, 5_000, good.len() - 1] {
            let mut bad = good.clone();
            bad[at] ^= 4;
            assert!(read(&bad).is_err(), "{at}");
        }
        Ok(())
    }

    #[test]
    fn long_streams_number_their_frames() -> Result<()> {
        for number in [
            0,
            127,
            128,
            2_047,
            2_048,
            65_535,
            65_536,
            2_097_152,
            400_000_000,
        ] {
            let pcm = [5, -5, 7, 9];
            let bytes = encode(&pcm, 16, 192_000, number);
            let mut back = vec![];
            assert_eq!(decode(&bytes, 16, 192_000, number, &mut back)?, bytes.len());
            assert_eq!(back, pcm);
        }
        Ok(())
    }
}

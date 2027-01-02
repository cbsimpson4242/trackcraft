// SPDX-License-Identifier: GPL-3.0-or-later
//! DEFLATE after RFC 1951, and the gzip wrapper after RFC 1952.
//!
//! Reading streams: only a window of the last 32 KiB is kept, so what comes
//! out can be counted and stopped before it fills anything.
use crate::lang::Context;
use anyhow::Result;
use std::io::{self, Read};

const WINDOW: usize = 1 << 15;
/// Bits looked up at once. Longer codes take a second step.
const FAST: u32 = 10;
const LENGTHS: [(u16, u8); 29] = [
    (3, 0),
    (4, 0),
    (5, 0),
    (6, 0),
    (7, 0),
    (8, 0),
    (9, 0),
    (10, 0),
    (11, 1),
    (13, 1),
    (15, 1),
    (17, 1),
    (19, 2),
    (23, 2),
    (27, 2),
    (31, 2),
    (35, 3),
    (43, 3),
    (51, 3),
    (59, 3),
    (67, 4),
    (83, 4),
    (99, 4),
    (115, 4),
    (131, 5),
    (163, 5),
    (195, 5),
    (227, 5),
    (258, 0),
];
/// First distance and extra bits of distance code `i`.
fn distance(i: usize) -> (usize, u32) {
    match i {
        0..4 => (i + 1, 0),
        _ => {
            let extra = i as u32 / 2 - 1;
            (((2 + (i & 1)) << extra) + 1, extra)
        }
    }
}

// ------------------------------------------------------------------ crc

const fn table() -> [u32; 256] {
    let mut table = [0; 256];
    let mut i = 0;
    while i < 256 {
        let mut crc = i as u32;
        let mut bit = 0;
        while bit < 8 {
            crc = crc >> 1 ^ if crc & 1 != 0 { 0xEDB8_8320 } else { 0 };
            bit += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
}
/// The checksum of ZIP and gzip.
#[derive(Clone, Copy)]
pub struct Crc(u32);
impl Crc {
    pub fn new() -> Self {
        Self(!0)
    }
    pub fn push(&mut self, bytes: &[u8]) {
        static TABLE: [u32; 256] = table();
        for b in bytes {
            self.0 = self.0 >> 8 ^ TABLE[usize::from(self.0 as u8 ^ b)];
        }
    }
    pub fn value(self) -> u32 {
        !self.0
    }
}

// -------------------------------------------------------------- reading

/// Canonical codes: a table for short ones, and counts for the rest.
struct Codes {
    fast: Vec<u16>,
    count: [u16; 16],
    symbol: Vec<u16>,
}
impl Codes {
    /// `single` allows one code alone, as a block with one distance has.
    fn new(lengths: &[u8], single: bool) -> Result<Self> {
        let mut count = [0u16; 16];
        for &l in lengths {
            count[usize::from(l)] += 1;
        }
        let used = lengths.len() - usize::from(count[0]);
        count[0] = 0;
        let mut left = 1i32;
        for &n in &count[1..] {
            left = left * 2 - i32::from(n);
            ensure!(left >= 0, "Damaged compressed data");
        }
        ensure!(left == 0 || single && used <= 1, "Damaged compressed data");
        let mut offset = [0u16; 16];
        for i in 1..16 {
            offset[i] = offset[i - 1] + count[i - 1];
        }
        let mut symbol = vec![0; used];
        for (s, &l) in lengths.iter().enumerate() {
            if l > 0 {
                symbol[usize::from(offset[usize::from(l)])] = s as u16;
                offset[usize::from(l)] += 1;
            }
        }
        // Entries hold the symbol and its length. Codes arrive lowest bit first.
        let mut fast = vec![0; 1 << FAST];
        let (mut code, mut at) = (0u32, 0);
        for len in 1..=FAST {
            for _ in 0..count[len as usize] {
                let first = code.reverse_bits() >> (32 - len);
                for slot in (first as usize..1 << FAST).step_by(1 << len) {
                    fast[slot] = symbol[at] << 4 | len as u16;
                }
                code += 1;
                at += 1;
            }
            code <<= 1;
        }
        Ok(Self {
            fast,
            count,
            symbol,
        })
    }
}

enum Block {
    /// The next thing is the head of a block.
    Head,
    Stored(usize),
    Coded(Box<(Codes, Codes)>),
    /// The last block is done.
    Over,
}

/// Reads what was compressed. Errors, and never panics, on damaged input.
pub struct Inflate<R: Read> {
    input: R,
    buf: Vec<u8>,
    at: usize,
    hold: u64,
    bits: u32,
    /// The window, followed by bytes that have not been taken yet.
    out: Vec<u8>,
    taken: usize,
    block: Block,
    last: bool,
}
impl<R: Read> Inflate<R> {
    pub fn new(input: R) -> Self {
        Self {
            input,
            buf: vec![],
            at: 0,
            hold: 0,
            bits: 0,
            out: Vec::with_capacity(WINDOW * 3),
            taken: 0,
            block: Block::Head,
            last: false,
        }
    }
    fn next(&mut self) -> Result<Option<u8>> {
        if self.at == self.buf.len() {
            self.buf.resize(1 << 15, 0);
            let n = loop {
                match self.input.read(&mut self.buf) {
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                    other => break other?,
                }
            };
            self.buf.truncate(n);
            self.at = 0;
            if n == 0 {
                return Ok(None);
            }
        }
        self.at += 1;
        Ok(Some(self.buf[self.at - 1]))
    }
    /// Load bits for one symbol and its extra bits, as far as there are any.
    fn load(&mut self) -> Result<()> {
        while self.bits <= 56 {
            let Some(b) = self.next()? else { break };
            self.hold |= u64::from(b) << self.bits;
            self.bits += 8;
        }
        Ok(())
    }
    fn drop(&mut self, n: u32) -> Result<()> {
        ensure!(n <= self.bits, "The compressed data is cut short");
        self.hold = if n == 64 { 0 } else { self.hold >> n };
        self.bits -= n;
        Ok(())
    }
    fn get(&mut self, n: u32) -> Result<usize> {
        if self.bits < n {
            self.load()?;
        }
        let v = self.hold & ((1 << n) - 1);
        self.drop(n)?;
        Ok(v as usize)
    }
    fn symbol(&mut self, codes: &Codes) -> Result<usize> {
        let entry = codes.fast[self.hold as usize & ((1 << FAST) - 1)];
        if entry > 0 {
            self.drop(u32::from(entry & 15))?;
            return Ok(usize::from(entry >> 4));
        }
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for len in 1..16 {
            code |= (self.hold >> (len - 1) & 1) as i32;
            let count = i32::from(codes.count[len as usize]);
            if code - count < first {
                self.drop(len)?;
                return Ok(usize::from(codes.symbol[(index + code - first) as usize]));
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        bail!("Damaged compressed data")
    }
    fn head(&mut self) -> Result<Block> {
        if self.last {
            // What follows begins with a whole byte.
            self.drop(self.bits % 8)?;
            return Ok(Block::Over);
        }
        self.last = self.get(1)? == 1;
        match self.get(2)? {
            0 => {
                self.drop(self.bits % 8)?;
                let (n, check) = (self.get(16)?, self.get(16)?);
                ensure!(n == !check & 0xFFFF, "Damaged compressed data");
                Ok(Block::Stored(n))
            }
            1 => {
                let mut lengths = [8; 288];
                lengths[144..256].fill(9);
                lengths[256..280].fill(7);
                let codes = (Codes::new(&lengths, false)?, Codes::new(&[5; 32], false)?);
                Ok(Block::Coded(Box::new(codes)))
            }
            2 => {
                let (n, d, c) = (self.get(5)? + 257, self.get(5)? + 1, self.get(4)? + 4);
                ensure!(n <= 286 && d <= 30, "Damaged compressed data");
                const ORDER: [usize; 19] = [
                    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
                ];
                let mut lengths = [0; 19];
                for &i in &ORDER[..c] {
                    lengths[i] = self.get(3)? as u8;
                }
                let codes = Codes::new(&lengths, false)?;
                let mut lengths: Vec<u8> = Vec::with_capacity(n + d + 138);
                while lengths.len() < n + d {
                    self.load()?;
                    let (value, times) = match self.symbol(&codes)? {
                        16 => {
                            let last = lengths.last().context("Damaged compressed data")?;
                            (*last, 3 + self.get(2)?)
                        }
                        17 => (0, 3 + self.get(3)?),
                        18 => (0, 11 + self.get(7)?),
                        l => (l as u8, 1),
                    };
                    lengths.resize(lengths.len() + times, value);
                }
                ensure!(
                    lengths.len() == n + d && lengths[256] > 0,
                    "Damaged compressed data"
                );
                let codes = (
                    Codes::new(&lengths[..n], true)?,
                    Codes::new(&lengths[n..], true)?,
                );
                Ok(Block::Coded(Box::new(codes)))
            }
            _ => bail!("Damaged compressed data"),
        }
    }
    /// Make at least one more byte available, unless everything is.
    fn fill(&mut self) -> Result<()> {
        if self.taken >= WINDOW * 2 {
            // Everything before `taken` but the window has been handed out.
            let from = self.taken - WINDOW;
            self.out.drain(..from);
            self.taken -= from;
        }
        while self.out.len() == self.taken {
            match std::mem::replace(&mut self.block, Block::Head) {
                Block::Head => self.block = self.head()?,
                Block::Over => {
                    self.block = Block::Over;
                    return Ok(());
                }
                Block::Stored(n) => {
                    let now = n.min(WINDOW);
                    for _ in 0..now {
                        let b = self.get(8)? as u8;
                        self.out.push(b);
                    }
                    if n > now {
                        self.block = Block::Stored(n - now);
                    }
                }
                Block::Coded(codes) => {
                    if !self.run(&codes.0, &codes.1)? {
                        self.block = Block::Coded(codes);
                    }
                }
            }
        }
        Ok(())
    }
    /// Decode part of a block. True at its end.
    fn run(&mut self, literals: &Codes, distances: &Codes) -> Result<bool> {
        let enough = self.taken + WINDOW;
        while self.out.len() < enough {
            self.load()?;
            let symbol = self.symbol(literals)?;
            if symbol < 256 {
                self.out.push(symbol as u8);
                continue;
            }
            if symbol == 256 {
                return Ok(true);
            }
            let (base, extra) = *LENGTHS
                .get(symbol - 257)
                .context("Damaged compressed data")?;
            let len = usize::from(base) + self.get(u32::from(extra))?;
            self.load()?;
            let symbol = self.symbol(distances)?;
            ensure!(symbol < 30, "Damaged compressed data");
            let (base, extra) = distance(symbol);
            let back = base + self.get(extra)?;
            ensure!(back <= self.out.len(), "Damaged compressed data");
            let from = self.out.len() - back;
            if back >= len {
                self.out.extend_from_within(from..from + len);
            } else {
                for i in from..from + len {
                    let b = self.out[i];
                    self.out.push(b);
                }
            }
        }
        Ok(false)
    }
    /// The next byte after the compressed data.
    fn after(&mut self) -> Result<u8> {
        Ok(self.get(8)? as u8)
    }
}
impl<R: Read> Read for Inflate<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        self.fill().map_err(io::Error::other)?;
        let n = buf.len().min(self.out.len() - self.taken);
        buf[..n].copy_from_slice(&self.out[self.taken..self.taken + n]);
        self.taken += n;
        Ok(n)
    }
}

/// The contents of a gzip file, unless they are longer than `most` bytes.
pub fn gunzip(mut input: impl Read, most: u64) -> Result<Vec<u8>> {
    let short = "The gzip file is cut short";
    let mut head = [0; 10];
    input.read_exact(&mut head).context(short)?;
    ensure!(head[..3] == [0x1F, 0x8B, 8], "Not a gzip file");
    let flags = head[3];
    ensure!(flags & 0xE0 == 0, "Unknown gzip options");
    let mut byte = || -> Result<u8> {
        let mut b = [0];
        input.read_exact(&mut b).context(short)?;
        Ok(b[0])
    };
    if flags & 4 != 0 {
        let n = u16::from_le_bytes([byte()?, byte()?]);
        for _ in 0..n {
            byte()?;
        }
    }
    // The file's name and a comment, each ended by a zero.
    for flag in [8, 16] {
        if flags & flag != 0 {
            while byte()? != 0 {}
        }
    }
    if flags & 2 != 0 {
        byte()?;
        byte()?;
    }
    let mut body = Inflate::new(input);
    let mut out = vec![];
    body.by_ref().take(most + 1).read_to_end(&mut out)?;
    ensure!(
        out.len() as u64 <= most,
        "This file unpacks to more than {what} MiB",
        what = most >> 20
    );
    let mut word = || -> Result<u32> {
        let mut w = 0;
        for i in 0..4 {
            w |= u32::from(body.after()?) << (8 * i);
        }
        Ok(w)
    };
    let (sum, len) = (word()?, word()?);
    let mut crc = Crc::new();
    crc.push(&out);
    ensure!(
        sum == crc.value() && len == out.len() as u32,
        "The checksum of this gzip file does not match its contents"
    );
    Ok(out)
}

// -------------------------------------------------------------- writing

struct Writer {
    out: Vec<u8>,
    hold: u64,
    bits: u32,
}
impl Writer {
    fn put(&mut self, v: u32, n: u32) {
        self.hold |= u64::from(v) << self.bits;
        self.bits += n;
        while self.bits >= 8 {
            self.out.push(self.hold as u8);
            self.hold >>= 8;
            self.bits -= 8;
        }
    }
    /// A code, whose highest bit goes first.
    fn code(&mut self, v: u32, n: u32) {
        self.put(v.reverse_bits() >> (32 - n), n);
    }
    fn symbol(&mut self, s: u32) {
        match s {
            0..144 => self.code(0x30 + s, 8),
            144..256 => self.code(0x190 + s - 144, 9),
            256..280 => self.code(s - 256, 7),
            _ => self.code(0xC0 + s - 280, 8),
        }
    }
}
/// Compress with the fixed codes. Plenty for the text in project files.
pub fn deflate(data: &[u8]) -> Vec<u8> {
    const HASH: usize = 1 << 15;
    const TRIES: usize = 32;
    let mut w = Writer {
        out: Vec::with_capacity(data.len() / 4 + 16),
        hold: 0,
        bits: 0,
    };
    w.put(0b011, 3);
    // The last place of each hash, and the one before every place.
    let mut head = vec![usize::MAX; HASH];
    let mut before = vec![usize::MAX; WINDOW];
    let hash = |i: usize| {
        let x = u32::from_le_bytes([data[i], data[i + 1], data[i + 2], 0]);
        (x.wrapping_mul(0x9E37_79B1) >> 17) as usize
    };
    let mut i = 0;
    while i < data.len() {
        let most = (data.len() - i).min(258);
        let (mut best, mut back) = (2, 0);
        if most >= 3 {
            let mut at = head[hash(i)];
            for _ in 0..TRIES {
                if at == usize::MAX || i - at > WINDOW - 1 {
                    break;
                }
                let same = |k: &usize| data[at + k] == data[i + k];
                let len = (0..most).take_while(same).count();
                if len > best {
                    (best, back) = (len, i - at);
                    if len == most {
                        break;
                    }
                }
                let next = before[at % WINDOW];
                if next >= at {
                    break;
                }
                at = next;
            }
        }
        let step = if best >= 3 {
            let k = LENGTHS.partition_point(|l| usize::from(l.0) <= best) - 1;
            let (base, extra) = LENGTHS[k];
            w.symbol(257 + k as u32);
            w.put(best as u32 - u32::from(base), extra.into());
            let k = (0..30).rev().find(|&k| distance(k).0 <= back).unwrap_or(0);
            let (base, extra) = distance(k);
            w.code(k as u32, 5);
            w.put((back - base) as u32, extra);
            best
        } else {
            w.symbol(data[i].into());
            1
        };
        for k in i..i + step {
            if k + 3 <= data.len() {
                let h = hash(k);
                before[k % WINDOW] = head[h];
                head[h] = k;
            }
        }
        i += step;
    }
    w.symbol(256);
    let left = (8 - w.bits % 8) % 8;
    w.put(0, left);
    w.out
}
/// A gzip file, for tests and for programs that read such projects.
#[cfg(test)]
pub fn gzip(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x1F, 0x8B, 8, 0, 0, 0, 0, 0, 0, 255];
    out.extend(deflate(data));
    let mut crc = Crc::new();
    crc.push(data);
    out.extend(crc.value().to_le_bytes());
    out.extend((data.len() as u32).to_le_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unpack(data: &[u8]) -> Result<Vec<u8>> {
        let mut out = vec![];
        Inflate::new(data).take(1 << 24).read_to_end(&mut out)?;
        Ok(out)
    }
    fn dice(n: usize) -> Vec<u8> {
        let mut x = 7u32;
        (0..n)
            .map(|_| {
                x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                (x >> 16) as u8
            })
            .collect()
    }
    fn text() -> Vec<u8> {
        (0..4_000)
            .flat_map(|i| format!("<Note time=\"{}\" key=\"{}\"/>\n", i * 7, i % 12).into_bytes())
            .collect()
    }

    #[test]
    fn known_streams_unpack() -> Result<()> {
        // Stored, fixed and dynamic blocks as other programs write them.
        assert_eq!(unpack(&[1, 0, 0, 255, 255])?, b"");
        assert_eq!(unpack(&[1, 3, 0, 252, 255, b'a', b'b', b'c'])?, b"abc");
        assert_eq!(unpack(&[3, 0])?, b"");
        assert_eq!(unpack(&[0x4B, 0x4C, 0x84, 1, 0])?, b"aaaaaaaaaa");
        // Dynamic codes: the first sixty squares, compressed by zlib.
        let squares = [
            0x15, 0x8E, 0xC1, 0x01, 0xC0, 0x30, 0x08, 0x02, 0x17, 0xE2, 0xA1, 0xC6, 0x9A, 0xB8,
            0xFF, 0x62, 0x3D, 0x5E, 0x24, 0x0A, 0x78, 0xA1, 0x54, 0x6B, 0x95, 0xA3, 0xFA, 0x74,
            0x46, 0xBD, 0x9A, 0xD6, 0x4B, 0x65, 0x84, 0xB2, 0xD0, 0x6E, 0xB6, 0x38, 0x16, 0x0B,
            0x9E, 0xFA, 0xD0, 0xB7, 0x3A, 0xD5, 0xF8, 0x49, 0xE3, 0xEB, 0x46, 0x5F, 0xEB, 0xAB,
            0xD5, 0x77, 0x47, 0x83, 0x6F, 0xD0, 0xCB, 0xFF, 0x32, 0x7F, 0xEC, 0x17, 0xDF, 0x8E,
            0x7B, 0x09, 0x66, 0xD0, 0x90, 0x49, 0x55, 0xBA, 0x33, 0x8B, 0xF2, 0x3C, 0xBE, 0xD2,
            0x3E, 0xF7, 0xF9, 0xEE, 0x18, 0x60, 0x4C, 0x72, 0x21, 0xCA, 0xD7, 0x66, 0x80, 0xB0,
            0xC2, 0x14, 0x69, 0xE2, 0x8A, 0x55, 0x9D, 0x68, 0x55, 0x47, 0x42, 0x46, 0xA2, 0xC6,
            0xAF, 0xEB, 0xD9, 0xF3, 0x76, 0xF1, 0x1D, 0x27, 0x0E, 0xFD, 0x86, 0x86, 0xFC, 0xD0,
            0x77, 0x9A, 0xE6, 0x1F,
        ];
        let want: String = (0..60).map(|i| format!("{},", i * i)).collect();
        assert_eq!(unpack(&squares)?, want.into_bytes());
        let mut crc = Crc::new();
        crc.push(b"123456789");
        assert_eq!(crc.value(), 0xCBF4_3926);
        Ok(())
    }
    #[test]
    fn what_is_written_reads_back() -> Result<()> {
        let long = [text(), dice(70_000), vec![9; 100_000], text()].concat();
        for data in [
            vec![],
            b"a".to_vec(),
            b"abcabcabcabc".to_vec(),
            dice(999),
            long,
        ] {
            assert!(unpack(&deflate(&data))? == data);
            assert!(gunzip(&gzip(&data)[..], 1 << 20)? == data);
        }
        assert!(deflate(&text()).len() < text().len() / 4);
        Ok(())
    }
    #[test]
    fn system_tools_agree() -> Result<()> {
        use std::process::{Command, Stdio};
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("a");
        let data = [text(), dice(80_000), vec![0; 300_000]].concat();
        std::fs::write(&path, &data)?;
        for level in ["-1", "-6", "-9"] {
            let run = Command::new("gzip").args([level, "-c"]).arg(&path).output();
            let Ok(run) = run else {
                eprintln!("Skipped: gzip is not installed");
                return Ok(());
            };
            assert!(gunzip(&run.stdout[..], 1 << 20)? == data);
        }
        let packed = dir.path().join("b.gz");
        std::fs::write(&packed, gzip(&data))?;
        let run = Command::new("gzip")
            .args(["-d", "-c"])
            .arg(&packed)
            .stderr(Stdio::null())
            .output()?;
        assert!(run.stdout == data);
        Ok(())
    }
    #[test]
    fn damage_and_bombs_end_in_errors() {
        let good = gzip(&[text(), dice(3_000)].concat());
        for cut in (0..good.len()).step_by(11) {
            assert!(gunzip(&good[..cut], 1 << 20).is_err());
        }
        let noise = dice(4_000);
        for i in 0..1_500 {
            let mut bad = good.clone();
            for k in 0..2 {
                let at = usize::from(noise[i * 2 + k]) * 13 % bad.len();
                bad[at] = noise[i + 7];
            }
            let _ = gunzip(&bad[..], 1 << 20);
            let _ = unpack(&noise[i..]);
        }
        let bomb = gzip(&vec![0; 3 << 20]);
        assert!(bomb.len() < 40_000);
        let e = gunzip(&bomb[..], 1 << 20).unwrap_err();
        assert!(e.to_string().contains("more than 1 MiB"));
        // Codes that no tree has.
        assert!(Codes::new(&[1, 1, 1], false).is_err());
        assert!(Codes::new(&[2, 2], false).is_err());
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! ZIP archives, stored or deflated, including the 64-bit extension.
//!
//! An archive may come from anywhere. Names that lead outside it, encryption
//! and unknown methods are refused, sizes are only believed as far as the data
//! bears them out, and there is a limit to what one archive may unpack to.
use super::inflate::{deflate, Crc, Inflate};
use crate::lang::{own, Context};
use anyhow::Result;
use std::{
    collections::HashMap,
    io::{Read, Seek, SeekFrom, Write},
};

const LOCAL: u32 = 0x0403_4B50;
const CENTRAL: u32 = 0x0201_4B50;
const END: u32 = 0x0605_4B50;
const END64: u32 = 0x0606_4B50;
const LOCATOR: u32 = 0x0706_4B50;
const MAX_ENTRIES: u64 = 65_536;
const MAX_DIRECTORY: u64 = 64 << 20;
/// An archive may always unpack to this much, and beyond that to a multiple of
/// its own size. Silence shrinks a thousandfold, so sizes alone prove nothing.
const FREE: u64 = 1 << 30;
const RATIO: u64 = 50;
const WIDE: u64 = u32::MAX as u64;

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}
fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}
fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from(u32_at(b, at)) | u64::from(u32_at(b, at + 4)) << 32
}

/// A path that stays inside an archive or a folder, tidied up.
pub fn inside(name: &str) -> Result<String> {
    let drive = name.as_bytes().get(1) == Some(&b':');
    ensure!(
        !name.is_empty()
            && !name.starts_with('/')
            && !drive
            && !name.contains(['\\', '\0'])
            && name.len() <= 4096,
        "Unsafe path in the archive: {name:?}",
        name = own(name));
    let mut parts = vec![];
    for p in name.split('/') {
        match p {
            "" | "." => {}
            ".." => bail!("Unsafe path in the archive: {name:?}", name = own(name)),
            p => parts.push(p),
        }
    }
    ensure!(!parts.is_empty(), "Unsafe path in the archive: {name:?}", name = own(name));
    Ok(parts.join("/"))
}

#[derive(Clone, Copy, Debug)]
struct Entry {
    deflated: bool,
    crc: u32,
    packed: u64,
    size: u64,
    at: u64,
}

pub struct Archive<R> {
    input: R,
    entries: HashMap<String, Entry>,
    /// Bytes that may still be unpacked.
    budget: u64,
}
impl<R: Read + Seek> Archive<R> {
    pub fn open(mut input: R) -> Result<Self> {
        let size = input.seek(SeekFrom::End(0))?;
        // The end record is last, but for a comment.
        let tail = size.min(22 + 0xFFFF);
        input.seek(SeekFrom::Start(size - tail))?;
        let mut b = vec![0; tail as usize];
        input.read_exact(&mut b)?;
        let end = (0..b.len().saturating_sub(21))
            .rev()
            .find(|&i| u32_at(&b, i) == END && i + 22 + usize::from(u16_at(&b, i + 20)) == b.len())
            .context("This is not a ZIP archive, or it is cut off")?;
        let end_at = size - tail + end as u64;
        let b = &b[end..];
        ensure!(
            u16_at(b, 4) == u16_at(b, 6),
            "Archives in several parts cannot be read"
        );
        let mut count = u64::from(u16_at(b, 10));
        let mut len = u64::from(u32_at(b, 12));
        let mut at = u64::from(u32_at(b, 16));
        if count == 0xFFFF || len == WIDE || at == WIDE {
            // The real numbers may be in the 64-bit record.
            if let Some(from) = end_at.checked_sub(20) {
                let mut b = [0; 20];
                input.seek(SeekFrom::Start(from))?;
                input.read_exact(&mut b)?;
                if u32_at(&b, 0) == LOCATOR {
                    let from = u64_at(&b, 8);
                    ensure!(from <= size.saturating_sub(56), "Damaged ZIP archive");
                    let mut b = [0; 56];
                    input.seek(SeekFrom::Start(from))?;
                    input.read_exact(&mut b)?;
                    ensure!(u32_at(&b, 0) == END64, "Damaged ZIP archive");
                    (count, len, at) = (u64_at(&b, 32), u64_at(&b, 40), u64_at(&b, 48));
                }
            }
        }
        ensure!(
            count <= MAX_ENTRIES && len <= MAX_DIRECTORY,
            "This archive lists too many files"
        );
        ensure!(
            at.checked_add(len).is_some_and(|x| x <= end_at),
            "Damaged ZIP archive"
        );
        let mut list = vec![0; len as usize];
        input.seek(SeekFrom::Start(at))?;
        input.read_exact(&mut list)?;
        let mut entries = HashMap::new();
        let mut b = &list[..];
        for _ in 0..count {
            ensure!(
                b.len() >= 46 && u32_at(b, 0) == CENTRAL,
                "Damaged ZIP archive"
            );
            let (n, extra, note) = (u16_at(b, 28), u16_at(b, 30), u16_at(b, 32));
            let (n, extra, note) = (n as usize, extra as usize, note as usize);
            ensure!(b.len() >= 46 + n + extra + note, "Damaged ZIP archive");
            let name = std::str::from_utf8(&b[46..46 + n]).context("Unreadable name in ZIP")?;
            let folder = name.ends_with('/');
            let name = inside(name)?;
            ensure!(u16_at(b, 8) & 1 == 0, "{name} is encrypted", name);
            let method = u16_at(b, 10);
            let mut e = Entry {
                deflated: method == 8,
                crc: u32_at(b, 16),
                packed: u32_at(b, 20).into(),
                size: u32_at(b, 24).into(),
                at: u32_at(b, 42).into(),
            };
            wide(&b[46 + n..46 + n + extra], &mut e)?;
            b = &b[46 + n + extra + note..];
            if folder {
                continue;
            }
            ensure!(
                matches!(method, 0 | 8),
                "{name} is packed in a way that cannot be read",
                name);
            ensure!(
                method == 8 || e.packed == e.size,
                "Damaged ZIP archive: {name}",
                name);
            ensure!(
                e.at.checked_add(e.packed).is_some_and(|x| x <= size),
                "Damaged ZIP archive: {name}",
                name);
            ensure!(
                entries.insert(name.clone(), e).is_none(),
                "The archive holds {name} twice",
                name);
        }
        Ok(Self {
            input,
            entries,
            budget: FREE.saturating_add(size.saturating_mul(RATIO)),
        })
    }
    pub fn has(&self, name: &str) -> bool {
        inside(name).is_ok_and(|n| self.entries.contains_key(&n))
    }
    #[cfg(test)]
    pub fn names(&self) -> Vec<String> {
        let mut all: Vec<_> = self.entries.keys().cloned().collect();
        all.sort();
        all
    }
    /// Unpack an entry into `out`, and check it. `step` hears of every part.
    pub fn copy(
        &mut self,
        name: &str,
        out: &mut impl Write,
        mut step: impl FnMut(u64) -> Result<()>,
    ) -> Result<u64> {
        let name = inside(name)?;
        let e = *self
            .entries
            .get(&name)
            .with_context(|| told!("{name} is missing from the archive", name))?;
        ensure!(
            e.size <= self.budget,
            "This archive unpacks to an unreasonable size"
        );
        self.budget -= e.size;
        self.input.seek(SeekFrom::Start(e.at))?;
        let mut b = [0; 30];
        let short = || told!("{name} is cut short", name);
        self.input.read_exact(&mut b).with_context(short)?;
        ensure!(u32_at(&b, 0) == LOCAL, "Damaged ZIP archive: {name}", name);
        let skip = i64::from(u16_at(&b, 26)) + i64::from(u16_at(&b, 28));
        self.input.seek(SeekFrom::Current(skip))?;
        let packed = self.input.by_ref().take(e.packed);
        // One more than there should be shows that there is more.
        let mut data: Box<dyn Read + '_> = match e.deflated {
            true => Box::new(Inflate::new(packed).take(e.size + 1)),
            false => Box::new(packed),
        };
        let mut crc = Crc::new();
        let mut done = 0;
        let mut block = vec![0; 1 << 16];
        loop {
            let n = data.read(&mut block).with_context(short)?;
            if n == 0 {
                break;
            }
            done += n as u64;
            ensure!(done <= e.size, "Damaged ZIP archive: {name}", name);
            crc.push(&block[..n]);
            out.write_all(&block[..n])?;
            step(n as u64)?;
        }
        ensure!(
            done == e.size && crc.value() == e.crc,
            "The checksum of {name} does not match its contents",
            name);
        Ok(done)
    }
    /// A small entry in memory.
    pub fn read(&mut self, name: &str, most: u64) -> Result<Vec<u8>> {
        let size = self.entries.get(&inside(name)?).map_or(0, |e| e.size);
        ensure!(
            size <= most,
            "{name} is larger than {div_ceil} MiB",
            name = own(name),
            div_ceil = most.div_ceil(1 << 20)
        );
        let mut out = vec![];
        self.copy(name, &mut out, |_| Ok(()))?;
        Ok(out)
    }
}
/// Numbers too large for their fields stand in an extra one, in this order.
fn wide(mut b: &[u8], e: &mut Entry) -> Result<()> {
    while b.len() >= 4 {
        let len = usize::from(u16_at(b, 2));
        let body = b.get(4..4 + len).context("Damaged ZIP archive")?;
        if u16_at(b, 0) == 1 {
            let mut at = 0;
            for v in [&mut e.size, &mut e.packed, &mut e.at] {
                if *v == WIDE {
                    ensure!(body.len() >= at + 8, "Damaged ZIP archive");
                    *v = u64_at(body, at);
                    at += 8;
                }
            }
        }
        b = &b[4 + len..];
    }
    Ok(())
}

struct Made {
    name: String,
    entry: Entry,
}
/// Every file has the same early date, so nothing tells when it was made.
const DATE: [u8; 4] = [0, 0, 0x21, 0];

pub struct Builder<W: Write + Seek> {
    out: W,
    made: Vec<Made>,
}
impl<W: Write + Seek> Builder<W> {
    pub fn new(out: W) -> Self {
        Self { out, made: vec![] }
    }
    fn head(&mut self, name: &str, e: &Entry) -> Result<()> {
        let large = e.size >= WIDE;
        let mut b = LOCAL.to_le_bytes().to_vec();
        // Version, names in UTF-8, and the method.
        b.extend([if large { 45 } else { 20 }, 0, 0, 8]);
        b.extend([if e.deflated { 8 } else { 0 }, 0]);
        b.extend(DATE);
        b.extend(e.crc.to_le_bytes());
        for v in [e.packed, e.size] {
            b.extend((if large { WIDE } else { v } as u32).to_le_bytes());
        }
        b.extend((name.len() as u16).to_le_bytes());
        b.extend((if large { 20u16 } else { 0 }).to_le_bytes());
        b.extend(name.as_bytes());
        if large {
            b.extend([1, 0, 16, 0]);
            b.extend(e.size.to_le_bytes());
            b.extend(e.packed.to_le_bytes());
        }
        self.out.write_all(&b)?;
        Ok(())
    }
    /// Text, packed.
    pub fn text(&mut self, name: &str, data: &[u8]) -> Result<()> {
        let mut crc = Crc::new();
        crc.push(data);
        let packed = deflate(data);
        let entry = Entry {
            deflated: true,
            crc: crc.value(),
            packed: packed.len() as u64,
            size: data.len() as u64,
            at: self.out.stream_position()?,
        };
        self.head(name, &entry)?;
        self.out.write_all(&packed)?;
        self.add(name, entry)
    }
    /// `size` bytes as they are, which `write` hands over in parts.
    pub fn stored(
        &mut self,
        name: &str,
        size: u64,
        write: impl FnOnce(&mut dyn FnMut(&[u8]) -> Result<()>) -> Result<()>,
    ) -> Result<()> {
        let mut entry = Entry {
            deflated: false,
            crc: 0,
            packed: size,
            size,
            at: self.out.stream_position()?,
        };
        self.head(name, &entry)?;
        let mut crc = Crc::new();
        let mut done = 0;
        let out = &mut self.out;
        write(&mut |b| {
            crc.push(b);
            done += b.len() as u64;
            Ok(out.write_all(b)?)
        })?;
        ensure!(done == size, "{name} changed while it was being written", name = own(name));
        entry.crc = crc.value();
        let end = self.out.stream_position()?;
        self.out.seek(SeekFrom::Start(entry.at + 14))?;
        self.out.write_all(&entry.crc.to_le_bytes())?;
        self.out.seek(SeekFrom::Start(end))?;
        self.add(name, entry)
    }
    fn add(&mut self, name: &str, entry: Entry) -> Result<()> {
        ensure!(
            inside(name)? == name && self.made.iter().all(|m| m.name != name),
            "Bad file name for an archive: {name}",
            name = own(name));
        self.made.push(Made {
            name: name.into(),
            entry,
        });
        Ok(())
    }
    pub fn finish(mut self) -> Result<W> {
        let at = self.out.stream_position()?;
        let mut b = vec![];
        for m in &self.made {
            let e = &m.entry;
            let short = |v: u64| (v.min(WIDE) as u32).to_le_bytes();
            let large: Vec<u8> = [e.size, e.packed, e.at]
                .into_iter()
                .filter(|v| *v >= WIDE)
                .flat_map(u64::to_le_bytes)
                .collect();
            b.extend(CENTRAL.to_le_bytes());
            b.extend([45, 0, if large.is_empty() { 20 } else { 45 }, 0, 0, 8]);
            b.extend([if e.deflated { 8 } else { 0 }, 0]);
            b.extend(DATE);
            b.extend(e.crc.to_le_bytes());
            b.extend(short(e.packed));
            b.extend(short(e.size));
            b.extend((m.name.len() as u16).to_le_bytes());
            let extra = if large.is_empty() { 0 } else { large.len() + 4 };
            b.extend((extra as u16).to_le_bytes());
            b.extend([0; 10]);
            b.extend(short(e.at));
            b.extend(m.name.as_bytes());
            if extra > 0 {
                b.extend([1, 0, large.len() as u8, 0]);
                b.extend(large);
            }
        }
        let (count, len) = (self.made.len() as u64, b.len() as u64);
        if count >= 0xFFFF || at >= WIDE || len >= WIDE {
            b.extend(END64.to_le_bytes());
            b.extend(44u64.to_le_bytes());
            b.extend([45, 0, 45, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            for v in [count, count, len, at] {
                b.extend(v.to_le_bytes());
            }
            b.extend(LOCATOR.to_le_bytes());
            b.extend([0; 4]);
            b.extend((at + len).to_le_bytes());
            b.extend(1u32.to_le_bytes());
        }
        b.extend(END.to_le_bytes());
        b.extend([0; 4]);
        for _ in 0..2 {
            b.extend((count.min(0xFFFF) as u16).to_le_bytes());
        }
        b.extend((len.min(WIDE) as u32).to_le_bytes());
        b.extend((at.min(WIDE) as u32).to_le_bytes());
        b.extend([0; 2]);
        self.out.write_all(&b)?;
        self.out.flush()?;
        Ok(self.out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn build(files: &[(&str, &[u8], bool)]) -> Result<Vec<u8>> {
        let mut b = Builder::new(Cursor::new(vec![]));
        for (name, data, packed) in files {
            match packed {
                true => b.text(name, data)?,
                false => b.stored(name, data.len() as u64, |put| {
                    data.chunks(7).try_for_each(put)
                })?,
            }
        }
        Ok(b.finish()?.into_inner())
    }
    fn open(b: Vec<u8>) -> Result<Archive<Cursor<Vec<u8>>>> {
        Archive::open(Cursor::new(b))
    }
    /// The same archive with a name replaced by one of equal length.
    fn renamed(mut b: Vec<u8>, from: &str, to: &str) -> Vec<u8> {
        assert_eq!(from.len(), to.len());
        for i in 0..b.len() - from.len() {
            if b[i..].starts_with(from.as_bytes()) {
                b[i..i + to.len()].copy_from_slice(to.as_bytes());
            }
        }
        b
    }
    const LONG: &[u8] = &[b'x'; 5_000];

    #[test]
    fn archives_read_back() -> Result<()> {
        let file = build(&[
            ("project.xml", LONG, true),
            ("audio/Größe 1.wav", b"RIFF....", false),
            ("empty", b"", false),
        ])?;
        assert!(file.len() < 1_000);
        let mut a = open(file.clone())?;
        assert_eq!(a.names(), ["audio/Größe 1.wav", "empty", "project.xml"]);
        assert_eq!(a.read("project.xml", 1 << 20)?, LONG);
        assert_eq!(a.read("./audio//Größe 1.wav", 99)?, b"RIFF....");
        assert!(a.read("project.xml", 4_999).is_err());
        assert!(a.read("nothing", 99).is_err() && !a.has("nothing"));
        // A comment at the end is allowed.
        let mut noted = file.clone();
        let n = noted.len();
        noted[n - 2] = 5;
        noted.extend(b"hello");
        assert!(open(noted)?.has("empty"));
        Ok(())
    }
    #[test]
    fn other_programs_agree() -> Result<()> {
        use std::process::Command;
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("a.zip");
        std::fs::write(
            &path,
            build(&[("a.txt", LONG, true), ("b/c.txt", b"hey", false)])?,
        )?;
        let run = Command::new("unzip").arg("-tq").arg(&path).output();
        let Ok(run) = run else {
            eprintln!("Skipped: unzip is not installed");
            return Ok(());
        };
        assert!(run.status.success(), "{run:?}");
        let input = dir.path().join("in.txt");
        std::fs::write(&input, LONG)?;
        let other = dir.path().join("b.zip");
        let mut zip = Command::new("zip");
        let run = zip.arg("-qj").arg(&other).arg(&input).output();
        if run.is_ok_and(|r| r.status.success()) {
            let mut a = open(std::fs::read(&other)?)?;
            assert_eq!(a.read("in.txt", 1 << 20)?, LONG);
        } else {
            eprintln!("Skipped: zip is not installed");
        }
        Ok(())
    }
    #[test]
    #[cfg_attr(
        debug_assertions,
        ignore = "sums up four gigabytes, slow without optimization"
    )]
    fn archives_beyond_four_gigabytes() -> Result<()> {
        // A device that keeps only what is not silence.
        #[derive(Default)]
        struct Sparse {
            parts: std::collections::BTreeMap<u64, u8>,
            at: u64,
            len: u64,
        }
        impl Write for Sparse {
            fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
                if b.iter().any(|x| *x != 0) || self.at < self.len {
                    for (i, x) in b.iter().enumerate() {
                        self.parts.insert(self.at + i as u64, *x);
                    }
                }
                self.at += b.len() as u64;
                self.len = self.len.max(self.at);
                Ok(b.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        impl Read for Sparse {
            fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
                let n = (b.len() as u64).min(self.len - self.at.min(self.len)) as usize;
                b[..n].fill(0);
                for (at, x) in self.parts.range(self.at..self.at + n as u64) {
                    b[(at - self.at) as usize] = *x;
                }
                self.at += n as u64;
                Ok(n)
            }
        }
        impl Seek for Sparse {
            fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
                self.at = match to {
                    SeekFrom::Start(x) => x,
                    SeekFrom::End(x) => (self.len as i64 + x) as u64,
                    SeekFrom::Current(x) => (self.at as i64 + x) as u64,
                };
                Ok(self.at)
            }
        }
        let size = WIDE + 100_000;
        let mut b = Builder::new(Sparse::default());
        b.stored("large", size, |put| {
            let zeros = vec![0; 1 << 20];
            let mut left = size;
            while left > 0 {
                let n = left.min(1 << 20);
                put(&zeros[..n as usize])?;
                left -= n;
            }
            Ok(())
        })?;
        b.text("after", b"still here")?;
        let mut a = Archive::open(b.finish()?)?;
        assert_eq!(a.entries["large"].size, size);
        assert!(a.entries["after"].at > WIDE);
        assert_eq!(a.read("after", 99)?, b"still here");
        Ok(())
    }
    #[test]
    fn paths_that_lead_outside_are_refused() -> Result<()> {
        for bad in [
            "/etc/passwd",
            "../up",
            "a/../../b",
            "C:\\x",
            "a\\b",
            "",
            ".",
            "a\0b",
        ] {
            assert!(inside(bad).is_err(), "{bad:?}");
        }
        assert_eq!(inside("a/./b//c")?, "a/b/c");
        let file = build(&[("aa/bb/cc", b"x", false)])?;
        for bad in ["../bb/cc", "/a/bb/cc", "aa/../cc"] {
            let e = open(renamed(file.clone(), "aa/bb/cc", bad)).err();
            assert!(e.context("accepted")?.to_string().contains("Unsafe path"));
        }
        // The same name twice hides one of the files.
        let file = build(&[("a1", b"x", false), ("a2", b"y", false)])?;
        assert!(open(renamed(file, "a2", "a1")).is_err());
        assert!(build(&[("../x", b"", false)]).is_err());
        Ok(())
    }
    #[test]
    fn bombs_and_damage_are_refused() -> Result<()> {
        let good = build(&[("project.xml", LONG, true), ("a.wav", LONG, false)])?;
        // Smaller than it unpacks to, and the other way round.
        let central = good.windows(4).position(|w| w == CENTRAL.to_le_bytes());
        let central = central.context("no directory")?;
        for size in [10u32, 4_999, 5_001, 100_000] {
            let mut bad = good.clone();
            bad[central + 24..central + 28].copy_from_slice(&size.to_le_bytes());
            assert!(open(bad)?.read("project.xml", 1 << 30).is_err());
        }
        // One that says it holds more than any project could.
        let mut a = open(good.clone())?;
        a.entries.get_mut("project.xml").unwrap().size = FREE + (1 << 40);
        let e = a.copy("project.xml", &mut vec![], |_| Ok(())).unwrap_err();
        assert!(e.to_string().contains("unreasonable"));
        // Reading the same entry over and over uses the same allowance up.
        a.budget = 12_000;
        assert!(a.read("a.wav", 9_999).is_ok() && a.read("a.wav", 9_999).is_ok());
        assert!(a.read("a.wav", 9_999).is_err());

        for cut in 0..good.len() {
            assert!(open(good[..cut].to_vec()).is_err());
        }
        let mut x = 99u32;
        for _ in 0..6_000 {
            let mut bad = good.clone();
            for _ in 0..3 {
                x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                let at = (x >> 8) as usize % bad.len();
                bad[at] = x as u8;
            }
            if let Ok(mut a) = open(bad) {
                for name in a.names() {
                    let _ = a.read(&name, 1 << 20);
                }
            }
        }
        // Encrypted, and packed in some other way.
        for (at, v) in [(8, 1u8), (10, 12)] {
            let mut bad = good.clone();
            bad[central + at] = v;
            assert!(open(bad).is_err());
        }
        Ok(())
    }
}

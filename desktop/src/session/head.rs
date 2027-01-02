// SPDX-License-Identifier: GPL-3.0-or-later
//! What a project file says ahead of its audio, written and read without a
//! second copy in memory once it is long. It is the same text either way.
use super::*;

/// Longest one. A thousand tracks with a hundred clips each take some 30 MiB,
/// and long recordings of notes and drawn curves many times that. Builds that
/// knew 32 MiB refuse a longer one by its length.
pub(super) const MAX_HEADER: u64 = 1 << 30;
/// Up to here it is made and taken apart in memory, which is faster.
const SHORT: u64 = 32 << 20;

/// Keeps the beginning of what is written, and counts all of it.
struct Measure {
    text: Vec<u8>,
    len: u64,
    short: u64,
}
impl Write for Measure {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.len += data.len() as u64;
        if self.len <= self.short {
            self.text.extend_from_slice(data);
        } else {
            self.text = vec![];
            if self.len > MAX_HEADER {
                // No need to find out how much longer.
                return Err(io::Error::other("Edit list too large"));
            }
        }
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
/// The length of the text and the text itself.
pub(super) fn write(what: &impl Serialize, out: &mut impl Write) -> Result<()> {
    write_from(what, out, SHORT)
}
fn write_from(what: &impl Serialize, out: &mut impl Write, short: u64) -> Result<()> {
    let mut m = Measure {
        text: vec![],
        len: 0,
        short,
    };
    let made = serde_json::to_writer(&mut m, what);
    ensure!(
        m.len <= MAX_HEADER,
        "This project holds more than a file can say about it: up to {what} MiB beside the audio",
        what = MAX_HEADER >> 20
    );
    made?;
    out.write_all(&m.len.to_le_bytes())?;
    if m.len <= short {
        return Ok(out.write_all(&m.text)?);
    }
    let mut out = BufWriter::with_capacity(1 << 18, out);
    serde_json::to_writer(&mut out, what)?;
    Ok(out.flush()?)
}
/// Read what `write` has written. `left` bytes follow in the file, and a length
/// that goes beyond them is refused before there is any room for it.
pub(super) fn read<T: serde::de::DeserializeOwned>(input: &mut impl Read, left: u64) -> Result<T> {
    read_from(input, left, SHORT)
}
/// The text by itself, for a form that has to be looked at more closely.
pub(super) fn text(input: &mut impl Read, left: u64) -> Result<Vec<u8>> {
    let mut text = vec![0; length(input, left)? as usize];
    input.read_exact(&mut text)?;
    Ok(text)
}
fn length(input: &mut impl Read, left: u64) -> Result<u64> {
    let mut size = [0; 8];
    input.read_exact(&mut size)?;
    let size = u64::from_le_bytes(size);
    ensure!(size <= MAX_HEADER, "Manifest too large");
    ensure!(size <= left.saturating_sub(8), "The project file is cut short");
    Ok(size)
}
fn read_from<T: serde::de::DeserializeOwned>(
    input: &mut impl Read,
    left: u64,
    short: u64,
) -> Result<T> {
    let size = length(input, left)?;
    if size <= short {
        let mut text = vec![0; size as usize];
        input.read_exact(&mut text)?;
        return Ok(serde_json::from_slice(&text)?);
    }
    let mut text = BufReader::with_capacity(1 << 18, input.take(size));
    Ok(serde_json::from_reader(&mut text)?)
}

#[cfg(test)]
#[path = "head_tests.rs"]
mod tests;

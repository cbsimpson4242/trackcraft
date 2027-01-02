// SPDX-License-Identifier: GPL-3.0-or-later
//! AIFF and AIFF-C with uncompressed audio.
use super::{Hint, Info, Input, Pcm, Raw, MAX_CHANNELS};
use crate::audio::exact::Exact;
use crate::lang::Context;
use anyhow::Result;
use std::io::SeekFrom;

const MAX_CHUNKS: usize = 4096;

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_be_bytes([b[at], b[at + 1]])
}
fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}
/// The 80-bit number that holds the sample rate.
fn extended(b: &[u8]) -> f64 {
    let exponent = i32::from(u16_at(b, 0) & 0x7FFF) - 16383 - 63;
    let mantissa = u64::from(u32_at(b, 2)) << 32 | u64::from(u32_at(b, 6));
    mantissa as f64 * f64::from(exponent).xexp2()
}

struct Common {
    channels: usize,
    frames: u64,
    bits: u16,
    rate: u32,
    pcm: Pcm,
    little: bool,
}
fn common(b: &[u8], compressed: bool) -> Result<Option<Common>> {
    ensure!(b.len() >= 18, "The AIFF description is cut short");
    let channels = usize::from(u16_at(b, 0));
    let bits = u16_at(b, 6);
    let rate = extended(&b[8..18]);
    ensure!(
        (1..=MAX_CHANNELS).contains(&channels),
        "AIFF files with 1 to {MAX_CHANNELS} channels can be read",
        MAX_CHANNELS);
    ensure!(
        rate.is_finite() && (1. ..=1e7).contains(&rate),
        "The AIFF sample rate is damaged"
    );
    let codec: &[u8] = if compressed {
        b.get(18..22).context("The AIFF description is cut short")?
    } else {
        b"NONE"
    };
    let whole = || -> Result<Pcm> {
        ensure!(
            (1..=32).contains(&bits),
            "AIFF with {bits} bits per sample is not supported",
            bits);
        Ok(match bits.div_ceil(8) {
            1 => Pcm::S8,
            n => Pcm::Int(n.into()),
        })
    };
    let (pcm, little) = match codec {
        b"NONE" | b"twos" | b"in24" | b"in32" => (whole()?, false),
        b"sowt" => (whole()?, true),
        b"raw " => (Pcm::U8, false),
        b"fl32" | b"FL32" => (Pcm::F32, false),
        b"fl64" | b"FL64" => (Pcm::F64, false),
        b"alaw" | b"ALAW" => (Pcm::Alaw, false),
        b"ulaw" | b"ULAW" => (Pcm::Ulaw, false),
        _ => return Ok(None),
    };
    Ok(Some(Common {
        channels,
        frames: u32_at(b, 2).into(),
        bits,
        rate: rate.round() as u32,
        pcm,
        little,
    }))
}

pub(super) fn open(mut input: Box<dyn Input>) -> Result<Option<Raw>> {
    let size = input.seek(SeekFrom::End(0))?;
    input.rewind()?;
    let mut head = [0; 12];
    input.read_exact(&mut head)?;
    let compressed = &head[8..12] == b"AIFC";
    let (mut found, mut data) = (None, None);
    let mut hint = Hint::default();
    // Marker numbers and their frames, and the numbers of a sustain loop.
    let (mut marks, mut ends) = (vec![], None);
    let mut at = 12;
    for _ in 0..MAX_CHUNKS {
        if at + 8 > size {
            break;
        }
        input.seek(SeekFrom::Start(at))?;
        let mut head = [0; 8];
        input.read_exact(&mut head)?;
        let len = u64::from(u32_at(&head, 4));
        let body = at + 8;
        let mut bytes = |most: u64| -> Result<Vec<u8>> {
            let mut b = vec![0; len.min(most) as usize];
            input
                .read_exact(&mut b)
                .context("The AIFF file is cut short")?;
            Ok(b)
        };
        match &head[..4] {
            b"COMM" => match common(&bytes(64)?, compressed)? {
                Some(c) => found = Some(c),
                None => return Ok(None),
            },
            b"SSND" if data.is_none() => {
                let b = bytes(8)?;
                ensure!(b.len() == 8, "The AIFF audio is cut short");
                let skip = u64::from(u32_at(&b, 0)) + 8;
                ensure!(
                    skip <= len && body + len <= size,
                    "The AIFF file is shorter than it says. It may be cut off"
                );
                data = Some((body + skip, len - skip));
            }
            b"MARK" => marks = markers(&bytes(1 << 16)?),
            b"INST" => {
                let b = bytes(20)?;
                if b.len() == 20 {
                    hint.root = Some(b[0]);
                    if u16_at(&b, 8) != 0 {
                        ends = Some((u16_at(&b, 10), u16_at(&b, 12)));
                    }
                }
            }
            // Loop information of loops made for sequencers.
            b"basc" => {
                let b = bytes(20)?;
                if b.len() == 20 {
                    hint.beats = Some(u32_at(&b, 4).into());
                    hint.root = u8::try_from(u16_at(&b, 8)).ok();
                    hint.meter = u8::try_from(u16_at(&b, 12)).ok();
                    hint.oneshot = u16_at(&b, 16) == 2;
                }
            }
            _ => {}
        }
        at = body + len + (len & 1);
    }
    let c = found.context("This AIFF file does not say what it holds")?;
    let (from, len) = data.context("This AIFF file holds no audio")?;
    let len = len.min(c.frames * (c.pcm.size() * c.channels) as u64);
    let raw = Raw::new(input, from, len, c.pcm, !c.little, c.channels)?;
    let frames = raw.frames();
    ensure!(
        frames == c.frames,
        "The AIFF file is shorter than it says. It may be cut off"
    );
    let place = |id: u16| marks.iter().find(|m| m.0 == id).map(|m| m.1);
    hint.region = ends.and_then(|(a, b)| Some((place(a)?, place(b)?)));
    Ok(Some(raw.with(Info {
        kind: "AIFF",
        rate: c.rate,
        channels: c.channels,
        bits: c.bits,
        float: matches!(c.pcm, Pcm::F32 | Pcm::F64),
        frames: Some(frames),
        mask: 0,
        hint: hint.checked(frames),
    })))
}

fn markers(b: &[u8]) -> Vec<(u16, u64)> {
    let mut out = vec![];
    let mut at = 2;
    while at + 7 <= b.len() {
        out.push((u16_at(b, at), u32_at(b, at + 2).into()));
        // A name of counted length, filled up to an even number of bytes.
        at += 6 + (usize::from(b[at + 6]) + 2) / 2 * 2;
    }
    out
}

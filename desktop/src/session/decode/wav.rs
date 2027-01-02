// SPDX-License-Identifier: GPL-3.0-or-later
//! WAV in every common encoding, including the 64-bit RF64 and BW64 forms.
use super::{Hint, Info, Input, Pcm, Raw, MAX_CHANNELS};
use crate::lang::Context;
use anyhow::Result;
use std::io::SeekFrom;

/// Chunks looked at before the rest of a file is ignored.
const MAX_CHUNKS: usize = 4096;
/// Written by programs that cannot go back and fill in the length.
const UNKNOWN: u64 = u32::MAX as u64;

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}
fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}
fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from(u32_at(b, at)) | u64::from(u32_at(b, at + 4)) << 32
}

struct Format {
    pcm: Pcm,
    channels: usize,
    rate: u32,
    bits: u16,
    mask: u32,
}
/// None for a codec that has to be decoded elsewhere.
fn format(b: &[u8]) -> Result<Option<Format>> {
    ensure!(b.len() >= 16, "The WAV format description is cut short");
    let mut tag = u16_at(b, 0);
    let channels = usize::from(u16_at(b, 2));
    let rate = u32_at(b, 4);
    let block = usize::from(u16_at(b, 12));
    let mut bits = u16_at(b, 14);
    let mut mask = 0;
    if tag == 0xFFFE {
        ensure!(b.len() >= 40, "The WAV format description is cut short");
        const TAIL: [u8; 14] = [0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xAA, 0, 0x38, 0x9B, 0x71];
        if b[26..40] != TAIL {
            return Ok(None);
        }
        tag = u16_at(b, 24);
        mask = u32_at(b, 20);
        let valid = u16_at(b, 18);
        if valid > 0 && valid < bits {
            bits = valid;
        }
    }
    if !matches!(tag, 1 | 3 | 6 | 7) {
        return Ok(None);
    }
    ensure!(
        (1..=MAX_CHANNELS).contains(&channels),
        "WAV files with 1 to {MAX_CHANNELS} channels can be read",
        MAX_CHANNELS);
    ensure!(
        block > 0 && block.is_multiple_of(channels),
        "The WAV format description is damaged"
    );
    // Samples fill their container from the top, so its size sets the scale.
    let pcm = match (tag, block / channels) {
        (1, 1) => Pcm::U8,
        (1, n @ 2..=4) => Pcm::Int(n),
        (3, 4) => Pcm::F32,
        (3, 8) => Pcm::F64,
        (6, 1) => Pcm::Alaw,
        (7, 1) => Pcm::Ulaw,
        (_, n) => bail!("WAV with {n} bytes per sample is not supported", n),
    };
    Ok(Some(Format {
        pcm,
        channels,
        rate,
        bits,
        mask,
    }))
}

pub(super) fn open(mut input: Box<dyn Input>) -> Result<Option<Raw>> {
    let size = input.seek(SeekFrom::End(0))?;
    input.rewind()?;
    let mut head = [0; 12];
    input.read_exact(&mut head)?;
    let wide = &head[..4] != b"RIFF";
    let mut long = None;
    let mut found: Option<Format> = None;
    let mut data = None;
    let mut hint = Hint::default();
    let mut at = 12;
    for _ in 0..MAX_CHUNKS {
        if at + 8 > size {
            break;
        }
        input.seek(SeekFrom::Start(at))?;
        let mut head = [0; 8];
        input.read_exact(&mut head)?;
        let mut len = u64::from(u32_at(&head, 4));
        let body = at + 8;
        let mut bytes = |most: u64| -> Result<Vec<u8>> {
            let mut b = vec![0; len.min(most) as usize];
            input
                .read_exact(&mut b)
                .context("The WAV file is cut short")?;
            Ok(b)
        };
        match &head[..4] {
            b"ds64" if wide => {
                let b = bytes(28)?;
                ensure!(b.len() == 28, "The WAV size table is cut short");
                long = Some(u64_at(&b, 8));
            }
            b"fmt " => match format(&bytes(64)?)? {
                Some(f) => found = Some(f),
                None => return Ok(None),
            },
            b"acid" => loops(&bytes(24)?, &mut hint),
            b"smpl" => sampler(&bytes(60)?, &mut hint),
            b"data" if data.is_none() => {
                if len == UNKNOWN {
                    if let Some(long) = long {
                        len = long;
                    }
                }
                if len == UNKNOWN || len == 0 {
                    // Streamed. The audio goes on to the end.
                    len = size - body;
                }
                ensure!(
                    body.checked_add(len).is_some_and(|end| end <= size),
                    "The WAV file is shorter than it says. It may be cut off"
                );
                data = Some((body, len));
            }
            _ => {}
        }
        at = match body.checked_add(len).and_then(|x| x.checked_add(len & 1)) {
            Some(next) => next,
            None => break,
        };
    }
    let f = found.context("This WAV file does not say what it holds")?;
    let (from, len) = data.context("This WAV file holds no audio")?;
    let raw = Raw::new(input, from, len, f.pcm, false, f.channels)?;
    let frames = raw.frames();
    Ok(Some(raw.with(Info {
        kind: "WAV",
        rate: f.rate,
        channels: f.channels,
        bits: f.bits,
        float: matches!(f.pcm, Pcm::F32 | Pcm::F64),
        frames: Some(frames),
        mask: f.mask,
        hint: hint.checked(frames),
    })))
}

/// What loop libraries say about tempo.
fn loops(b: &[u8], hint: &mut Hint) {
    if b.len() < 24 {
        return;
    }
    let flags = u32_at(b, 0);
    hint.oneshot = flags & 1 != 0;
    if flags & 2 != 0 {
        hint.root = u8::try_from(u16_at(b, 4)).ok();
    }
    hint.beats = Some(f64::from(u32_at(b, 12)));
    hint.meter = u8::try_from(u16_at(b, 18)).ok();
    hint.bpm = Some(f64::from(f32::from_le_bytes([b[20], b[21], b[22], b[23]])));
}
/// The first loop of a sampler chunk. Its last frame is included.
fn sampler(b: &[u8], hint: &mut Hint) {
    if b.len() < 36 {
        return;
    }
    if hint.root.is_none() {
        hint.root = u8::try_from(u32_at(b, 12)).ok();
    }
    if u32_at(b, 28) > 0 && b.len() >= 60 {
        let (start, end) = (u32_at(b, 44), u32_at(b, 48));
        hint.region = Some((start.into(), u64::from(end) + 1));
    }
}

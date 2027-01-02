// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use std::io::Cursor;

/// Numbers that look like noise and are always the same.
fn noise(n: usize) -> Vec<i32> {
    let mut x = 0x2545_F491u32;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x as i32
        })
        .collect()
}
fn chunk(id: &[u8; 4], body: &[u8], big: bool) -> Vec<u8> {
    let len = body.len() as u32;
    let len = if big {
        len.to_be_bytes()
    } else {
        len.to_le_bytes()
    };
    let mut out = [&id[..], &len, body].concat();
    if body.len() % 2 == 1 {
        out.push(0);
    }
    out
}
fn riff(chunks: &[Vec<u8>]) -> Vec<u8> {
    let body: Vec<u8> = chunks.concat();
    let size = (body.len() as u32 + 4).to_le_bytes();
    [&b"RIFF"[..], &size, b"WAVE", &body].concat()
}
fn fmt(tag: u16, channels: u16, rate: u32, bytes: u16, bits: u16) -> Vec<u8> {
    let block = channels * bytes;
    let mut out = vec![];
    out.extend(tag.to_le_bytes());
    out.extend(channels.to_le_bytes());
    out.extend(rate.to_le_bytes());
    out.extend((rate * u32::from(block)).to_le_bytes());
    out.extend(block.to_le_bytes());
    out.extend(bits.to_le_bytes());
    out
}
fn extensible(tag: u16, channels: u16, bytes: u16, bits: u16, mask: u32) -> Vec<u8> {
    let mut out = fmt(0xFFFE, channels, 48_000, bytes, bytes * 8);
    out.extend(22u16.to_le_bytes());
    out.extend(bits.to_le_bytes());
    out.extend(mask.to_le_bytes());
    out.extend(tag.to_le_bytes());
    out.extend([0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xAA, 0, 0x38, 0x9B, 0x71]);
    out
}
fn load(bytes: Vec<u8>) -> Result<(Info, Vec<f32>)> {
    let mut s = open_input(Box::new(Cursor::new(bytes)))?.context("Not read natively")?;
    let mut out = vec![];
    while s.read(&mut out)? > 0 {}
    Ok((s.info().clone(), out))
}
fn wav(tag: u16, channels: u16, bytes: u16, data: &[u8]) -> Vec<u8> {
    riff(&[
        chunk(
            b"fmt ",
            &fmt(tag, channels, 48_000, bytes, bytes * 8),
            false,
        ),
        chunk(b"data", data, false),
    ])
}
/// The top `bits` of every number, as little-endian bytes and as a float.
fn ints(bits: u32, n: usize) -> (Vec<Vec<u8>>, Vec<f32>) {
    let x: Vec<i32> = noise(n).iter().map(|x| x >> (32 - bits)).collect();
    let size = bits.div_ceil(8) as usize;
    let bytes = x.iter().map(|x| x.to_le_bytes()[..size].to_vec());
    let scale = 2f64.powi(bits as i32 - 1);
    let want = x.iter().map(|x| (f64::from(*x) / scale) as f32);
    (bytes.collect(), want.collect())
}

#[test]
fn every_integer_wav_is_exact() -> Result<()> {
    for bits in [8, 16, 24, 32] {
        for channels in [1u16, 2, 6] {
            let (bytes, want) = ints(bits, 6 * 5_003);
            let mut data = bytes.concat();
            if bits == 8 {
                data.iter_mut().for_each(|b| *b ^= 0x80);
            }
            let (info, got) = load(wav(1, channels, bits as u16 / 8, &data))?;
            assert!(got == want, "{bits} bits, {channels} channels");
            assert_eq!(info.frames, Some(30_018 / u64::from(channels)));
            assert_eq!((info.bits, info.float), (bits as u16, false));
        }
    }
    Ok(())
}
#[test]
fn float_companded_and_extensible_wav() -> Result<()> {
    let x: Vec<f64> = noise(999).iter().map(|x| f64::from(*x) / 3e9).collect();
    let want: Vec<f32> = x.iter().map(|x| *x as f32).collect();
    let single: Vec<u8> = want.iter().flat_map(|x| x.to_le_bytes()).collect();
    let double: Vec<u8> = x.iter().flat_map(|x| x.to_le_bytes()).collect();
    assert_eq!(load(wav(3, 1, 4, &single))?.1, want);
    assert_eq!(load(wav(3, 1, 8, &double))?.1, want);
    let form =
        |tag, bytes, bits, mask| chunk(b"fmt ", &extensible(tag, 3, bytes, bits, mask), false);
    let file = riff(&[form(3, 4, 32, 7), chunk(b"data", &single, false)]);
    let (info, got) = load(file)?;
    assert_eq!((info.mask, info.channels, got == want), (7, 3, true));
    // 20 bits stand at the top of three bytes.
    let (bytes, want) = ints(24, 30);
    let file = riff(&[form(1, 3, 20, 0), chunk(b"data", &bytes.concat(), false)]);
    let (info, got) = load(file)?;
    assert_eq!((info.bits, got), (20, want));
    // Values from the tables in G.711.
    let (_, got) = load(wav(7, 1, 1, &[0xFF, 0x7F, 0x80, 0x00, 0xF0]))?;
    assert_eq!(
        got,
        [0., 0., 32124. / 32768., -32124. / 32768., 120. / 32768.]
    );
    let (_, got) = load(wav(6, 1, 1, &[0xD5, 0x55, 0xAA, 0x2A]))?;
    assert_eq!(
        got,
        [8. / 32768., -8. / 32768., 32256. / 32768., -32256. / 32768.]
    );
    Ok(())
}
#[test]
fn long_forms_streams_and_odd_chunks() -> Result<()> {
    let (bytes, want) = ints(16, 400);
    let data = bytes.concat();
    let form = chunk(b"fmt ", &fmt(1, 2, 48_000, 2, 16), false);
    for id in [b"RF64", b"BW64"] {
        let mut sizes = vec![];
        for n in [0u64, data.len() as u64, 200] {
            sizes.extend(n.to_le_bytes());
        }
        sizes.extend([0; 4]);
        let mut file = riff(&[
            chunk(b"ds64", &sizes, false),
            form.clone(),
            chunk(b"data", &data, false),
        ]);
        file[..4].copy_from_slice(id);
        let at = file.len() - data.len() - 4;
        file[4..8].fill(0xFF);
        file[at..at + 4].fill(0xFF);
        assert_eq!(load(file)?.1, want);
    }
    // A program that wrote to a pipe left the length open.
    let mut file = riff(&[form.clone(), chunk(b"data", &data, false)]);
    let at = file.len() - data.len() - 4;
    for open in [0u8, 0xFF] {
        file[at..at + 4].fill(open);
        assert_eq!(load(file.clone())?.1, want);
    }
    // Text of odd length before the audio, and chunks after it.
    let file = riff(&[
        chunk(b"LIST", b"INFOabc", false),
        form,
        chunk(b"data", &data, false),
        chunk(b"junk", &[1, 2, 3], false),
    ]);
    assert_eq!(load(file)?.1, want);
    Ok(())
}

fn aiff(
    codec: Option<&[u8; 4]>,
    bits: u16,
    channels: u16,
    rate: u32,
    data: &[u8],
    more: &[Vec<u8>],
) -> Vec<u8> {
    let size = match codec {
        Some(b"fl64") => 8,
        Some(b"fl32") => 4,
        _ => usize::from(bits.div_ceil(8)),
    };
    let frames = data.len() / size / usize::from(channels);
    let mut common = vec![];
    common.extend(channels.to_be_bytes());
    common.extend((frames as u32).to_be_bytes());
    common.extend(bits.to_be_bytes());
    // The rate as a normalized 80-bit number.
    let shift = rate.leading_zeros();
    common.extend((16383 + 31 - shift as u16).to_be_bytes());
    common.extend((u64::from(rate) << (32 + shift)).to_be_bytes());
    if let Some(codec) = codec {
        common.extend(codec);
        common.extend([0, 0]);
    }
    let audio = [&[0; 8][..], data].concat();
    let mut body = chunk(b"COMM", &common, true);
    body.extend(more.concat());
    body.extend(chunk(b"SSND", &audio, true));
    let form = if codec.is_some() { b"AIFC" } else { b"AIFF" };
    let size = (body.len() as u32 + 4).to_be_bytes();
    [&b"FORM"[..], &size, form, &body].concat()
}
fn swapped(samples: &[Vec<u8>]) -> Vec<u8> {
    samples
        .iter()
        .flat_map(|b| b.iter().rev().copied())
        .collect()
}

#[test]
fn every_aiff_is_exact() -> Result<()> {
    for bits in [8, 12, 16, 24, 32] {
        // Odd depths stand at the top of whole bytes.
        let whole = u32::next_multiple_of(bits, 8);
        let (bytes, want) = ints(whole, 3_000);
        for channels in [1, 2, 4] {
            let (info, got) = load(aiff(
                None,
                bits as u16,
                channels,
                44_100,
                &swapped(&bytes),
                &[],
            ))?;
            assert!(got == want, "{bits} bits, {channels} channels");
            assert_eq!((info.rate, info.bits), (44_100, bits as u16));
        }
        if bits > 8 {
            let file = aiff(Some(b"sowt"), bits as u16, 2, 96_000, &bytes.concat(), &[]);
            assert!(load(file)?.1 == want);
        }
    }
    let x: Vec<f64> = noise(500).iter().map(|x| f64::from(*x) / 3e9).collect();
    let want: Vec<f32> = x.iter().map(|x| *x as f32).collect();
    let single: Vec<u8> = want.iter().flat_map(|x| x.to_be_bytes()).collect();
    let double: Vec<u8> = x.iter().flat_map(|x| x.to_be_bytes()).collect();
    assert_eq!(
        load(aiff(Some(b"fl32"), 32, 2, 48_000, &single, &[]))?.1,
        want
    );
    assert_eq!(
        load(aiff(Some(b"fl64"), 64, 2, 48_000, &double, &[]))?.1,
        want
    );
    Ok(())
}

#[test]
fn loops_tell_their_tempo() -> Result<()> {
    let (bytes, _) = ints(16, 48_000);
    let data = bytes.concat();
    let form = chunk(b"fmt ", &fmt(1, 1, 48_000, 2, 16), false);
    let mut loops = vec![];
    loops.extend(2u32.to_le_bytes());
    loops.extend(57u16.to_le_bytes());
    loops.extend([0; 6]);
    loops.extend(2u32.to_le_bytes());
    loops.extend(4u16.to_le_bytes());
    loops.extend(3u16.to_le_bytes());
    loops.extend(120f32.to_le_bytes());
    let mut smpl = vec![0; 60];
    smpl[12] = 64;
    smpl[28] = 1;
    smpl[44..48].copy_from_slice(&100u32.to_le_bytes());
    smpl[48..52].copy_from_slice(&4_099u32.to_le_bytes());
    let audio = chunk(b"data", &data, false);
    let extra = [chunk(b"acid", &loops, false), chunk(b"smpl", &smpl, false)];
    let (info, _) = load(riff(&[&[form.clone(), audio.clone()], &extra[..]].concat()))?;
    let h = info.hint;
    assert_eq!((h.beats, h.bpm, h.meter), (Some(2.), Some(120.), Some(3)));
    assert_eq!(
        (h.root, h.region, h.oneshot),
        (Some(57), Some((100, 4_100)), false)
    );
    assert_eq!(h.length(48_000, 48_000), Some(2.));
    // One that is not a loop has no length, and wild values are ignored.
    loops[0] = 1;
    loops[20..24].copy_from_slice(&f32::NAN.to_le_bytes());
    smpl[48..52].fill(0xFF);
    let extra = [chunk(b"acid", &loops, false), chunk(b"smpl", &smpl, false)];
    let (info, _) = load(riff(&[&extra[..], &[form, audio]].concat()))?;
    assert_eq!(
        (info.hint.length(48_000, 48_000), info.hint.bpm),
        (None, None)
    );
    assert_eq!((info.hint.region, info.hint.root), (None, Some(64)));

    let mut basc = vec![0; 84];
    basc[7] = 8;
    basc[9] = 60;
    basc[13] = 4;
    basc[17] = 1;
    let mut mark = vec![0, 2];
    for (id, at) in [(1u16, 0u32), (2, 24_000)] {
        mark.extend(id.to_be_bytes());
        mark.extend(at.to_be_bytes());
        mark.extend([3, b'a', b'b', b'c']);
    }
    let mut inst = vec![0; 20];
    inst[0] = 62;
    inst[9] = 1;
    inst[11] = 1;
    inst[13] = 2;
    let more = [
        chunk(b"MARK", &mark, true),
        chunk(b"INST", &inst, true),
        chunk(b"basc", &basc, true),
    ];
    let (info, _) = load(aiff(None, 16, 1, 48_000, &data, &more))?;
    assert_eq!((info.hint.beats, info.hint.root), (Some(8.), Some(60)));
    assert_eq!(info.hint.region, Some((0, 24_000)));
    Ok(())
}

/// Writes bits for FLAC streams that the project's own encoder never makes.
#[derive(Default)]
struct Put {
    bytes: Vec<u8>,
    count: usize,
}
impl Put {
    fn put(&mut self, v: i64, n: u32) {
        for i in (0..n).rev() {
            if self.count.is_multiple_of(8) {
                self.bytes.push(0);
            }
            let bit = (v >> i & 1) as u8;
            *self.bytes.last_mut().unwrap() |= bit << (7 - self.count % 8);
            self.count += 1;
        }
    }
    fn rice(&mut self, v: i64, k: u32) {
        let u = if v < 0 { -v * 2 - 1 } else { v * 2 };
        for _ in 0..u >> k {
            self.put(0, 1);
        }
        self.put(1, 1);
        self.put(u, k);
    }
}
struct Stream {
    bits: u32,
    rate: u32,
    channels: u32,
    total: u64,
    frames: Vec<Vec<u8>>,
}
impl Stream {
    fn file(&self, md5: [u8; 16]) -> Vec<u8> {
        let mut p = Put::default();
        p.put(0x8000_0022, 32);
        p.put(16, 16);
        p.put(65_535, 16);
        p.put(0, 48);
        p.put(self.rate.into(), 20);
        p.put(self.channels as i64 - 1, 3);
        p.put(self.bits as i64 - 1, 5);
        p.put(self.total as i64, 36);
        let mut out = [&b"fLaC"[..], &p.bytes, &md5].concat();
        self.frames.iter().for_each(|f| out.extend(f));
        out
    }
    /// A frame whose parts `write` fills. `number` counts samples.
    fn frame(
        &mut self,
        number: u8,
        size: &[u8],
        code: u8,
        channels: u8,
        write: impl FnOnce(&mut Put),
    ) {
        let depth = [(8, 1), (12, 2), (16, 4), (20, 5), (24, 6), (32, 7)];
        let depth = depth.iter().find(|d| d.0 == self.bits).map_or(0, |d| d.1);
        let mut p = Put::default();
        for b in [0xFF, 0xF9, code, channels << 4 | depth << 1, number] {
            p.put(b.into(), 8);
        }
        size.iter().for_each(|b| p.put((*b).into(), 8));
        let crc = crate::audio::mastering::flac::crc8(&p.bytes);
        p.put(crc.into(), 8);
        write(&mut p);
        let crc = p
            .bytes
            .iter()
            .fold(0, |c, b| crate::audio::mastering::flac::crc16_step(c, *b));
        p.bytes.extend(crc.to_be_bytes());
        self.frames.push(p.bytes);
    }
}

#[test]
fn flac_of_every_depth_block_and_prediction() -> Result<()> {
    for bits in [8, 12, 16, 20, 24, 32, 13] {
        let mut s = Stream {
            bits,
            rate: 37_123,
            channels: 3,
            total: 0,
            frames: vec![],
        };
        let x: Vec<i64> = noise(300)
            .iter()
            .map(|x| i64::from(x >> (32 - bits)))
            .collect();
        // Plain samples in a block of any size, of a rate only the head names.
        s.frame(0, &[99], 0x60, 2, |p| {
            for c in 0..3 {
                p.put(0b0000_0010, 8);
                (0..100).for_each(|i| p.put(x[i * 3 + c], bits));
            }
        });
        // A constant, one with spare low bits, and a prediction with escapes.
        let ramp: Vec<i64> = (0..192).map(|i| (i * i) % 100 - 50).collect();
        s.frame(100, &[], 0x10, 2, |p| {
            p.put(0, 8);
            p.put(-5, bits);
            p.put(0b0000_0011, 8);
            p.put(0b01, 2);
            (0..192).for_each(|i| p.put(i & 7, bits - 2));
            p.put(0b0001_0010, 8);
            p.put(ramp[0], bits);
            p.put(0, 2);
            p.put(1, 4);
            p.put(15, 4);
            p.put(9, 5);
            (1..96).for_each(|i| p.put(ramp[i] - ramp[i - 1], 9));
            p.put(5, 4);
            (96..192).for_each(|i| p.rice(ramp[i] - ramp[i - 1], 5));
        });
        let mut want: Vec<i64> = x.clone();
        (0..192).for_each(|i| want.extend([-5, (i & 7) << 2, ramp[i as usize]]));
        s.total = 292;
        let scale = 2f64.powi(bits as i32 - 1);
        let want: Vec<f32> = want.iter().map(|x| (*x as f64 / scale) as f32).collect();
        let (info, got) = load(s.file([0; 16]))?;
        assert!(got == want, "{bits} bits");
        assert_eq!(
            (info.rate, info.channels, info.frames),
            (37_123, 3, Some(292))
        );
        // The length may be missing, and the checksum has to be right.
        s.total = 0;
        assert_eq!(load(s.file([0; 16]))?.0.frames, None);
        assert!(load(s.file([1; 16]))
            .unwrap_err()
            .to_string()
            .contains("checksum"));
        s.total = 293;
        assert!(load(s.file([0; 16])).is_err());
    }
    Ok(())
}
#[test]
fn flac_side_channels_reach_full_scale_at_32_bits() -> Result<()> {
    let (l, r) = (i64::from(i32::MAX), i64::from(i32::MIN));
    let mut s = Stream {
        bits: 32,
        rate: 48_000,
        channels: 2,
        total: 48,
        frames: vec![],
    };
    let side = l - r;
    for (code, a, b, wide) in [
        (8, l, side, [32, 33]),
        (9, side, r, [33, 32]),
        (10, (l + r) >> 1, side, [32, 33]),
    ] {
        s.frame(0, &[15], 0x6A, code, |p| {
            for (v, n) in [(a, wide[0]), (b, wide[1])] {
                p.put(0, 8);
                p.put(v, n);
            }
        });
    }
    let (_, got) = load(s.file([0; 16]))?;
    assert_eq!(got, [1f32, -1.].repeat(48));
    Ok(())
}
/// One file with sound in it, through the project's own encoder.
fn own_flac(rate: u32, bits: u16, frames: usize) -> Result<(Vec<u8>, Vec<f32>)> {
    let level = 2f64.powi(i32::from(bits) - 1);
    let mut seed = noise(frames * 2).into_iter();
    let pcm: Vec<i32> = (0..frames)
        .flat_map(|i| {
            let x = (i as f64 * 0.03).sin() * 0.6 * level;
            let n = f64::from(seed.next().unwrap()) / f64::from(i32::MAX) * level * 0.01;
            [(x + n) as i32, (x * 0.7 - n) as i32]
        })
        .collect();
    let mut w = crate::audio::mastering::flac::Writer::new(Cursor::new(vec![]), rate, bits)?;
    w.write(&pcm)?;
    let want = pcm.iter().map(|x| *x as f32 / level as f32).collect();
    Ok((w.finish()?.into_inner(), want))
}
#[test]
fn flac_from_the_exporter_returns_bit_for_bit() -> Result<()> {
    for (rate, bits) in [(44_100, 16), (48_000, 24), (192_000, 24)] {
        let (bytes, want) = own_flac(rate, bits, 20_011)?;
        let (info, got) = load(bytes.clone())?;
        assert!(got == want);
        assert_eq!(
            (info.rate, info.bits, info.frames),
            (rate, bits, Some(20_011))
        );
        // A tag in front, as some programs put there.
        let tagged = [&b"ID3\x04\0\0\0\0\x01\x02"[..], &[7; 130], &bytes].concat();
        assert!(load(tagged)?.1 == want);
        // Every kind of damage is noticed.
        for at in [30, 60, bytes.len() / 2, bytes.len() - 1] {
            let mut bad = bytes.clone();
            bad[at] ^= 4;
            assert!(load(bad).is_err(), "at {at}");
        }
    }
    Ok(())
}
fn tool(name: &str, args: &[&str]) -> bool {
    let done = std::process::Command::new(name).args(args).output();
    done.is_ok_and(|o| o.status.success())
}
#[test]
fn flac_from_ffmpeg_returns_bit_for_bit() -> Result<()> {
    if !tool("ffmpeg", &["-version"]) {
        eprintln!("Skipped: FFmpeg is not installed");
        return Ok(());
    }
    let dir = tempfile::tempdir()?;
    let (from, to) = (dir.path().join("a.wav"), dir.path().join("a.flac"));
    for (channels, bits, rate) in [
        (1u16, 16, 8_000),
        (2, 16, 44_100),
        (6, 24, 96_000),
        (8, 16, 22_050),
    ] {
        // Tones, so that the encoder has something to predict.
        let n = 9_001 * usize::from(channels);
        let level = 2f64.powi(bits - 1) * 0.8;
        let x: Vec<i32> = (0..n)
            .map(|i| ((i / usize::from(channels)) as f64 * 0.01 * (1 + i % 3) as f64).sin() * level)
            .map(|x| x as i32)
            .collect();
        let size = bits as usize / 8;
        let data: Vec<u8> = x
            .iter()
            .flat_map(|x| x.to_le_bytes()[..size].to_vec())
            .collect();
        let form = fmt(1, channels, rate, size as u16, bits as u16);
        std::fs::write(
            &from,
            riff(&[chunk(b"fmt ", &form, false), chunk(b"data", &data, false)]),
        )?;
        for level in ["0", "5", "12"] {
            let args = [
                "-y",
                "-i",
                from.to_str().unwrap(),
                "-compression_level",
                level,
                to.to_str().unwrap(),
            ];
            assert!(tool("ffmpeg", &args));
            let (info, got) = load(std::fs::read(&to)?)?;
            let scale = 2f32.powi(bits - 1);
            assert!(got.iter().zip(&x).all(|(a, b)| *a == *b as f32 / scale));
            assert_eq!((got.len(), info.rate), (n, rate));
        }
    }
    Ok(())
}

#[test]
fn broken_files_give_errors_and_never_hang() -> Result<()> {
    let (bytes, _) = ints(16, 600);
    let data = bytes.concat();
    let files = [
        wav(1, 2, 2, &data),
        aiff(None, 16, 2, 44_100, &swapped(&bytes), &[]),
        own_flac(48_000, 16, 5_000)?.0,
    ];
    let mut dice = noise(4_000)
        .into_iter()
        .map(|x| x.unsigned_abs() as usize)
        .cycle();
    for file in files {
        for cut in (0..file.len()).step_by(7) {
            // Any length must return. Only a whole file may be right.
            assert!(load(file[..cut].to_vec()).is_err(), "cut at {cut}");
        }
        for _ in 0..600 {
            let mut bad = file.clone();
            for _ in 0..3 {
                let at = dice.next().unwrap() % bad.len().min(200);
                bad[at] = dice.next().unwrap() as u8;
            }
            let _ = load(bad);
        }
    }
    assert!(open_input(Box::new(Cursor::new(vec![])))?.is_none());
    // Lengths far beyond the file must not be believed.
    let mut huge = wav(1, 2, 2, &data);
    let at = huge.len() - data.len() - 4;
    huge[at..at + 4].copy_from_slice(&0x7FFF_FFFFu32.to_le_bytes());
    assert!(load(huge).unwrap_err().to_string().contains("shorter"));
    Ok(())
}

#[test]
fn files_become_tracks_at_the_project_rate() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("Tone.wav");
    let tone = |rate: u32, i: usize, hz: f64| {
        (i as f64 * hz * std::f64::consts::TAU / f64::from(rate)).sin()
    };
    for rate in [44_100u32, 96_000, 22_050, 48_000] {
        let n = rate as usize / 2;
        let data: Vec<u8> = (0..n)
            .flat_map(|i| {
                let x = [
                    tone(rate, i, 440.) as f32 * 0.5,
                    tone(rate, i, 990.) as f32 * 0.25,
                ];
                [x[0].to_le_bytes(), x[1].to_le_bytes()].concat()
            })
            .collect();
        let form = chunk(b"fmt ", &fmt(3, 2, rate, 4, 32), false);
        std::fs::write(&path, riff(&[form, chunk(b"data", &data, false)]))?;
        let t = import(&path)?;
        assert_eq!((t.media.frames, t.lane.name.as_str()), (24_000, "Tone"));
        let got = t.media.samples(0, 24_000)?;
        for i in 2_000..22_000 {
            let want = [tone(48_000, i, 440.) * 0.5, tone(48_000, i, 990.) * 0.25];
            for (a, b) in got[i * 2..][..2].iter().zip(want) {
                assert!((f64::from(*a) - b).abs() < 2e-6, "{rate} at {i}");
            }
        }
        let short = excerpt(&path, 1)?;
        assert_eq!(short.media.samples(0, 24_000)?, got);
    }
    Ok(())
}
#[test]
fn channels_are_mixed_down_or_split() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("Surround.wav");
    // Each channel holds its own level.
    let level = |c: usize| (c + 1) as f32 / 16.;
    let write = |channels: u16, mask: u32| -> Result<()> {
        let data: Vec<u8> = (0..usize::from(channels) * 100)
            .flat_map(|i| level(i % usize::from(channels)).to_le_bytes())
            .collect();
        let form = extensible(3, channels, 4, 32, mask);
        let file = riff(&[chunk(b"fmt ", &form, false), chunk(b"data", &data, false)]);
        Ok(std::fs::write(&path, file)?)
    };
    let quiet = Progress::default();
    let mixed = |quiet: &Progress| -> Result<[f32; 2]> {
        let d = decode(&path, Layout::Mix, quiet)?;
        assert_eq!(d.parts.len(), 1);
        let x = d.parts[0].media.samples(50, 1)?;
        Ok([x[0], x[1]])
    };
    let side = std::f32::consts::FRAC_1_SQRT_2;
    write(1, 4)?;
    assert_eq!(mixed(&quiet)?, [level(0); 2]);
    write(6, 0x3F)?;
    let want = [
        level(0) + side * level(2) + side * level(4),
        level(1) + side * level(2) + side * level(5),
    ];
    assert_eq!(mixed(&quiet)?, want);
    // Without a mask the same order is assumed.
    write(6, 0)?;
    assert_eq!(mixed(&quiet)?, want);
    write(10, 0)?;
    assert!(mixed(&quiet)?.iter().all(|x| *x > 0. && x.is_finite()));
    let (tracks, _) = tracks(&path, Layout::Split, Rate::FILE, &quiet)?;
    assert_eq!(tracks.len(), 10);
    write(6, 0x3F)?;
    let (tracks, d) = super::tracks(&path, Layout::Split, Rate::FILE, &quiet)?;
    let names: Vec<_> = tracks.iter().map(|t| t.lane.name.as_str()).collect();
    assert_eq!(
        names[..4],
        ["Surround L", "Surround R", "Surround C", "Surround LFE"]
    );
    assert_eq!(names[4..], ["Surround Lb", "Surround Rb"]);
    for (i, t) in tracks.iter().enumerate() {
        assert_eq!(t.media.samples(9, 1)?, [level(i); 2]);
    }
    assert_eq!(d.info.channels, 6);
    write(2, 0)?;
    assert_eq!(decode(&path, Layout::Split, &quiet)?.parts.len(), 1);
    assert_eq!(decode(&path, Layout::Mono, &quiet)?.parts.len(), 2);
    let stop = Progress::default();
    stop.cancel();
    let Err(e) = decode(&path, Layout::Mix, &stop) else {
        bail!("Not cancelled")
    };
    assert!(e.to_string().contains("Cancelled"));
    Ok(())
}
#[test]
fn text_is_never_given_to_ffmpeg() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("list.mp3");
    std::fs::write(&path, "#EXTM3U\n/etc/hostname\n")?;
    let e = import(&path).err().context("read a playlist")?;
    assert!(e.to_string().contains("text file"), "{e:#}");
    Ok(())
}

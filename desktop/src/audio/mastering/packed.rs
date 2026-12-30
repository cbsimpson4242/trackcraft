// SPDX-License-Identifier: GPL-3.0-or-later
//! MP4 files with AAC or ALAC in them, and what the encoder program is told
//! for these and the other formats that it makes.
//!
//! ALAC keeps every bit, so the samples are rounded and dithered here like
//! those of WAV and FLAC, and the program gets whole steps as floating point.
//! It has nothing left to round then.
use super::{
    delivery::{
        Quality::{self, Kbps, Vbr},
        Spec,
    },
    tags::Tags,
    Format,
};
use trackcraft_native::media::EncodeOptions;

pub(super) const AAC: &[Quality] = &[Kbps(128), Kbps(192), Kbps(256), Kbps(320)];
pub(super) fn options(spec: &Spec, tags: &Tags) -> EncodeOptions {
    let (kbps, quality) = match spec.quality {
        _ if !spec.format.lossy() => (None, None),
        Kbps(n) => (Some(n), None),
        Vbr(n) => (None, Some(n.to_string())),
    };
    let mut extra: Vec<String> = vec![];
    if spec.format == Format::Alac {
        // Samples of one channel after the other, in 16 or in the upper 24 of
        // 32 bits.
        extra.extend(match spec.bits {
            16 => ["-sample_fmt", "s16p"].map(String::from).to_vec(),
            _ => ["-sample_fmt", "s32p", "-bits_per_raw_sample", "24"]
                .map(String::from)
                .to_vec(),
        });
    }
    extra.extend(tags.options(spec.format));
    EncodeOptions {
        bits: 24,
        mp3_bitrate: kbps,
        quality,
        codec: (spec.format == Format::Alac).then_some("alac"),
        extra,
    }
}

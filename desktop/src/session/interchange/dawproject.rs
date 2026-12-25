// SPDX-License-Identifier: GPL-3.0-or-later
//! The open DAWproject format, version 1.0: a ZIP archive with `project.xml`,
//! `metadata.xml`, audio and the states of plug-ins.
//!
//! Element and attribute names, their order and their units follow the public
//! schema. What it has no words for is kept in `trackcraft.json`, which only
//! TrackCraft reads and only as far as the project still says the same.
use super::{
    super::*,
    rack::{self, Unit},
    song::{Clock, Exact, Extra},
    xml::{Document, Writer},
    zip::{Archive, Builder as Zip},
    Report,
};
use crate::audio::{
    automation::{self, Curve, Owner, Param, Point, Shape},
    plugins,
    routing::{self, Output},
};
use std::io::{Seek, SeekFrom};

mod read;
#[cfg(test)]
mod schema;
#[cfg(test)]
mod tests;
mod write;

pub use read::read;
#[cfg(test)]
pub use tests::rich;
pub use write::write;

const EXTRA: &str = "trackcraft.json";
const MASTER: &str = "master";

/// VST 3 presets hold the state of the component and that of the controller.
mod preset {
    use super::*;
    const CHUNKS: [(&[u8; 4], usize); 2] = [(b"Comp", 0), (b"Cont", 1)];

    /// `state` as TrackCraft keeps it: a length, that much, and the rest.
    pub fn pack(id: &str, state: &[u8]) -> Vec<u8> {
        let size = state
            .get(..4)
            .map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
        let rest = state.get(4..).unwrap_or_default();
        let (component, controller) = rest.split_at(size.min(rest.len()));
        let mut out = b"VST3".to_vec();
        out.extend(1u32.to_le_bytes());
        out.extend(format!("{id:0<32.32}").to_ascii_uppercase().bytes());
        out.extend(((48 + rest.len()) as u64).to_le_bytes());
        out.extend(rest);
        out.extend(b"List");
        out.extend(2u32.to_le_bytes());
        let mut at = 48u64;
        for ((name, _), part) in CHUNKS.iter().zip([component, controller]) {
            out.extend(*name);
            out.extend(at.to_le_bytes());
            out.extend((part.len() as u64).to_le_bytes());
            at += part.len() as u64;
        }
        out
    }
    pub fn unpack(data: &[u8]) -> Result<Vec<u8>> {
        let word = |at: usize| -> Result<u64> {
            let b = at.checked_add(8).and_then(|end| data.get(at..end));
            let b = b.context("Damaged VST 3 preset")?;
            Ok(b.iter().rev().fold(0, |n, b| n << 8 | u64::from(*b)))
        };
        ensure!(data.starts_with(b"VST3"), "Damaged VST 3 preset");
        let list = usize::try_from(word(40)?)?;
        let head = list.checked_add(8).and_then(|end| data.get(list..end));
        let head = head.context("Damaged VST 3 preset")?;
        ensure!(&head[..4] == b"List", "Damaged VST 3 preset");
        let count = u32::from_le_bytes([head[4], head[5], head[6], head[7]]).min(64) as usize;
        let mut parts: [&[u8]; 2] = [&[], &[]];
        for i in 0..count {
            let at = list + 8 + i * 20;
            let name = data.get(at..at + 4).context("Damaged VST 3 preset")?;
            let (from, len) = (
                usize::try_from(word(at + 4)?)?,
                usize::try_from(word(at + 12)?)?,
            );
            if let Some((_, k)) = CHUNKS.iter().find(|c| &c.0[..] == name) {
                let part = from.checked_add(len).and_then(|end| data.get(from..end));
                parts[*k] = part.context("Damaged VST 3 preset")?;
            }
        }
        let mut out = (parts[0].len() as u32).to_le_bytes().to_vec();
        out.extend(parts[0]);
        out.extend(parts[1]);
        Ok(out)
    }
}

/// Paths below the home folder without the name of who it belongs to.
fn short(path: &Path) -> String {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let below = home.as_ref().and_then(|h| path.strip_prefix(h).ok());
    match below {
        Some(p) => format!("~/{}", p.display()),
        None => path.display().to_string(),
    }
}
fn long(path: &str) -> PathBuf {
    match (path.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(rest), Some(home)) => PathBuf::from(home).join(rest),
        _ => path.into(),
    }
}

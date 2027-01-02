// SPDX-License-Identifier: GPL-3.0-or-later
//! The audio of media in parts that can be told apart without reading them.
//! Media never change. So what a part holds is known by where its frames lie,
//! for as long as the files are there, and a part that an edit has left alone
//! has the same mark in the media before and after.
use super::{
    fine::{around, Fine, Sheet},
    *,
};
use std::{fs, io::Seek, sync::Weak};

/// Where the frames of a part lie. Two with the same mark hold the same bytes.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(in crate::session) struct Mark {
    /// The media whose file holds what lies in no other, by its place in memory.
    base: usize,
    /// Number of the file, first frame there, and how many.
    places: Vec<(u64, i64, u64)>,
}
/// Keeps a mark true: as long as somebody has this, no other media can come to
/// lie where its own did.
pub(in crate::session) type Anchor = Option<Weak<Media>>;

/// Stereo float frames in a row.
pub(in crate::session) enum Run {
    Media {
        media: Arc<Media>,
        base: Arc<Media>,
        reader: Box<Reader>,
    },
    /// Originals, as `fine::store` writes them: where each begins and ends in
    /// its sheet.
    Fine(Vec<(Sheet, i64, i64)>),
}
/// What a file has around its frames, which a project keeps as it is.
pub(in crate::session) struct Edges {
    pub head: Vec<u8>,
    pub tail: Vec<u8>,
}

impl Run {
    /// The frames of media, and what stands around them in the file that a
    /// project stores. Waits for whatever is still being written.
    pub fn of(media: &Arc<Media>) -> Result<(Self, Edges)> {
        media.settle()?;
        let reader = Box::new(media.reader()?);
        let edges = match media.pieced() {
            true => Edges {
                head: header(media.frames)?,
                tail: vec![],
            },
            false => media.edges()?,
        };
        let run = Self::Media {
            media: media.clone(),
            base: media.layout.base.clone().unwrap_or_else(|| media.clone()),
            reader,
        };
        Ok((run, edges))
    }
    pub fn fine(all: &[Fine]) -> Self {
        let place = |f: &Fine| {
            let (from, to) = around(f);
            (f.sheet.clone(), from, to)
        };
        Self::Fine(all.iter().map(place).collect())
    }
    pub fn frames(&self) -> u64 {
        match self {
            Self::Media { media, .. } => media.frames,
            Self::Fine(all) => all.iter().map(|(_, a, b)| (b - a) as u64).sum(),
        }
    }
    /// What is read of each sheet between two frames.
    fn sheets(&self, from: u64, to: u64) -> Vec<(&Sheet, i64, u64)> {
        let Self::Fine(all) = self else {
            return vec![];
        };
        let (mut at, mut out) = (0, vec![]);
        for (sheet, a, b) in all {
            let end = at + (b - a) as u64;
            let (x, y) = (from.max(at), to.min(end));
            if x < y {
                out.push((sheet, a + (x - at) as i64, y - x));
            }
            at = end;
        }
        out
    }
    pub fn mark(&self, from: u64, to: u64) -> (Mark, Anchor) {
        match self {
            Self::Media { media, base, .. } => {
                let places = media.places(from, to).into_iter();
                let mark = Mark {
                    base: Arc::as_ptr(base) as usize,
                    places: places.map(|(id, at, n)| (id, at as i64, n)).collect(),
                };
                (mark, Some(Arc::downgrade(base)))
            }
            Self::Fine(_) => {
                let all = self.sheets(from, to).into_iter();
                let mark = Mark {
                    // Numbers of files are never used twice.
                    base: 0,
                    places: all.map(|(s, at, n)| (s.number(), at, n)).collect(),
                };
                (mark, None)
            }
        }
    }
    /// The bytes between two frames, as a project stores them.
    pub fn read(&mut self, from: u64, to: u64, out: &mut Vec<u8>) -> Result<()> {
        let mut block = vec![0f32; (to - from) as usize * 2];
        match self {
            Self::Media { reader, .. } => reader.read(from, &mut block)?,
            Self::Fine(_) => {
                let mut rest = &mut block[..];
                for (sheet, at, n) in self.sheets(from, to) {
                    let (part, more) = rest.split_at_mut(n as usize * 2);
                    sheet.read(at, part)?;
                    rest = more;
                }
            }
        }
        out.clear();
        out.reserve(block.len() * 4);
        block.iter().for_each(|x| out.extend_from_slice(&x.to_le_bytes()));
        Ok(())
    }
}
impl Media {
    /// What stands around the frames of a file that is stored as it is.
    fn edges(&self) -> Result<Edges> {
        /// Nothing that the program writes has more there.
        const MOST: u64 = 16 << 20;
        let mut found = wave::open(&self.path)?;
        let (from, len) = (found.data + self.frames * 8, fs::metadata(&self.path)?.len());
        ensure!(len == self.bytes && from <= len, "Source audio changed on disk");
        ensure!(found.data <= MOST && len - from <= MOST, "Too much beside the audio");
        let mut edges = Edges {
            head: vec![0; found.data as usize],
            tail: vec![0; (len - from) as usize],
        };
        found.file.rewind()?;
        io::Read::read_exact(&mut found.file, &mut edges.head)?;
        found.file.read_exact_at(&mut edges.tail, from)?;
        Ok(edges)
    }
}

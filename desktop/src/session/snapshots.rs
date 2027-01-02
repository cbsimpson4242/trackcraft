// SPDX-License-Identifier: GPL-3.0-or-later
//! Snapshots of a project that share their audio. A snapshot holds what a
//! project file says ahead of its audio, and in place of the audio the sums of
//! the pieces that it is made of. Each piece is kept once, in a folder beside
//! the snapshots (`store.rs`). Put together they are the project file that
//! `Session::save` would have written at that moment, to the byte, and that is
//! also how a snapshot is opened. The project's own file is not needed for it.
//!
//! Nothing here runs where anybody waits: a snapshot is written by a thread of
//! its own. First all pieces reach the disk, then the snapshot, and only then
//! it gets its name. So a snapshot that is there has all it needs, and whatever
//! breaks off before leaves the earlier ones as they were.
//!
//! The file: `MARK`, what is no piece in one run, the list of parts as text, the
//! length of that text in eight bytes, and the sum of everything before.
use super::{
    media::{
        fine::Fine,
        runs::{Edges, Run},
    },
    *,
};
use std::{collections::HashSet, io::Read};

mod store;
mod sum;
pub use store::{sweep, Memory, Store, Swept};
use sum::Hasher;
pub use sum::Sum;

/// What the name of a snapshot ends with.
pub const ENDING: &str = "tcsnap";
const MARK: &[u8; 8] = b"TCSNAP01";
/// A snapshot on its way.
const WRITING: &str = ".snapshot-";
/// Most bytes of a piece: eleven seconds of stereo. An edit of a note writes one
/// or two of them.
pub const SIZE: u64 = 4 << 20;
/// Less than this is not worth a file of its own.
const SMALL: usize = 64 << 10;
/// Behind the list: its length, and the sum.
const END: u64 = 8 + 32;

/// Moments at which writing can fail or break off. Tests make it do so.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Before audio is read that no earlier snapshot is known to have, with the
    /// bytes read so far.
    Look(u64),
    /// Before a piece, with its number.
    Piece(u64),
    /// Half of it is written.
    Half(u64),
    /// It is on the disk, but has no name yet.
    Whole(u64),
    Named(u64),
    /// All pieces are there.
    List,
    /// The snapshot is on the disk, but has no name yet.
    Swap,
    Done,
    /// Before a piece that nobody needs is taken away.
    Gone(u64),
}
pub type Watch<'a> = &'a dyn Fn(Step) -> io::Result<()>;

/// Whether a file is a snapshot of this kind, going by its name.
pub fn is(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case(ENDING))
}

/// Why a snapshot cannot be used.
#[derive(Debug)]
pub enum Trouble {
    Damaged(&'static str),
    /// A later build wrote it.
    Newer,
    Unread(anyhow::Error),
}
impl std::fmt::Display for Trouble {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Damaged(why) => write!(f, "This snapshot is damaged: {why}"),
            Self::Newer => write!(f, "A newer version of TrackCraft wrote this snapshot"),
            Self::Unread(e) => write!(f, "{e:#}"),
        }
    }
}
impl std::error::Error for Trouble {}
impl From<io::Error> for Trouble {
    fn from(e: io::Error) -> Self {
        Self::Unread(e.into())
    }
}

/// One part of the project file, in its order.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Part {
    bytes: u64,
    /// Which of the names says what it is.
    of: u32,
    /// None for what stands in the snapshot itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sum: Option<Sum>,
}
/// What a snapshot is made of.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct List {
    /// What the pieces are, in words: "the audio of Bass".
    names: Vec<String>,
    parts: Vec<Part>,
}
impl List {
    /// The length of the project file that it stands for.
    pub fn whole(&self) -> u64 {
        self.parts.iter().map(|p| p.bytes).sum()
    }
    /// Pieces in the store, with their bytes. One may come up more than once.
    pub fn pieces(&self) -> impl Iterator<Item = (Sum, u64)> + '_ {
        self.parts.iter().filter_map(|p| Some((p.sum?, p.bytes)))
    }
    /// What the pieces are that do not fit, each said once.
    fn without(&self, fits: impl Fn(&Sum, u64) -> bool) -> Vec<String> {
        let mut lost = vec![];
        let mut seen = std::collections::HashMap::new();
        for p in &self.parts {
            let Some(sum) = p.sum else { continue };
            let fit = *seen.entry(sum).or_insert_with(|| fits(&sum, p.bytes));
            if !fit && !lost.contains(&p.of) {
                lost.push(p.of);
            }
        }
        lost.into_iter().map(|k| self.names[k as usize].clone()).collect()
    }
    /// Whether one of its pieces is not among those of the store.
    pub fn lacks(&self, there: &HashSet<Sum>) -> bool {
        self.pieces().any(|p| !there.contains(&p.0))
    }
    /// What has no file in the store any more, or one that is too short.
    pub fn missing(&self, folder: &Path) -> Vec<String> {
        let store = Store::of(folder);
        self.without(|sum, bytes| store.has(sum, bytes))
    }
    /// The same after every piece was read and compared with its sum.
    fn spoilt(&self, folder: &Path) -> Vec<String> {
        let store = Store::of(folder);
        self.without(|sum, bytes| store.read(sum, bytes).is_some())
    }
    /// Read a snapshot's list, and how many bytes stand ahead of it.
    fn read(path: &Path) -> std::result::Result<(Self, u64), Trouble> {
        let bad = Trouble::Damaged;
        // Never wait for a pipe or a device that has such a name.
        if !path.is_file() {
            return Err(Trouble::Unread(anyhow::anyhow!("There is no such snapshot")));
        }
        let mut file = File::open(path)?;
        let len = file.metadata()?.len();
        let mut mark = [0; 8];
        if len < MARK.len() as u64 + END {
            return Err(bad("it is cut short"));
        }
        file.read_exact(&mut mark)?;
        if mark != *MARK {
            return Err(match mark.starts_with(&MARK[..6]) {
                true => Trouble::Newer,
                false => bad("it does not begin like one"),
            });
        }
        // All of it is read once, so that nothing in it is taken on trust.
        let mut h = Hasher::new();
        h.push(&mark);
        let mut left = len - 8 - 32;
        let mut block = vec![0; 1 << 16];
        while left > 0 {
            let block = &mut block[..left.min(1 << 16) as usize];
            file.read_exact(block)?;
            h.push(block);
            left -= block.len() as u64;
        }
        let mut sum = [0; 32];
        file.read_exact(&mut sum)?;
        if h.finish().bytes() != &sum {
            return Err(bad("it is not what was written"));
        }
        use std::os::unix::fs::FileExt;
        let mut size = [0; 8];
        file.read_exact_at(&mut size, len - END)?;
        let size = u64::from_le_bytes(size);
        let Some(here) = (len - END - 8).checked_sub(size) else {
            return Err(bad("its list is cut short"));
        };
        let mut text = vec![0; size as usize];
        file.read_exact_at(&mut text, 8 + here)?;
        let list: Self = serde_json::from_slice(&text).map_err(|_| Trouble::Newer)?;
        let parts = || list.parts.iter();
        let mut own = parts().filter(|p| p.sum.is_none());
        let own = own.try_fold(0u64, |n, p| n.checked_add(p.bytes));
        let fine = own == Some(here)
            && parts().all(|p| (p.of as usize) < list.names.len())
            && parts().all(|p| p.sum.is_none() || (1..=SIZE).contains(&p.bytes));
        match fine {
            true => Ok((list, here)),
            false => Err(bad("its list makes no sense")),
        }
    }
}

/// Where the parts of a project file go when it is written.
pub(super) trait Sink: Write {
    /// Audio of media. `of` says what it is, for whoever has to tell that it is
    /// missing. Returns its bytes.
    fn media(&mut self, of: &dyn Fn() -> String, m: &Arc<Media>) -> Result<u64>;
    fn fine(&mut self, of: &dyn Fn() -> String, all: &[Fine]) -> Result<()>;
    /// Settings that are long enough to stand for themselves.
    fn state(&mut self, of: &dyn Fn() -> String, bytes: &[u8]) -> Result<()>;
}
/// One file with everything in it.
pub(super) struct Whole<'a, W>(pub &'a mut W);
impl<W: Write> Write for Whole<'_, W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.write(bytes)
    }
    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.0.write_all(bytes)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}
impl<W: Write> Sink for Whole<'_, W> {
    fn media(&mut self, _: &dyn Fn() -> String, m: &Arc<Media>) -> Result<u64> {
        m.store(self.0)
    }
    fn fine(&mut self, _: &dyn Fn() -> String, all: &[Fine]) -> Result<()> {
        media::fine::store(all, self.0)
    }
    fn state(&mut self, _: &dyn Fn() -> String, bytes: &[u8]) -> Result<()> {
        Ok(self.0.write_all(bytes)?)
    }
}

/// A snapshot as it is written.
struct Out<'a> {
    file: BufWriter<File>,
    sum: Hasher,
    list: List,
    store: &'a Store,
    memory: &'a Memory,
    watch: Watch<'a>,
    /// Pieces that were looked at, and what was new of them.
    count: u64,
    done: Wrote,
}
/// What writing a snapshot has cost.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Wrote {
    /// Bytes of the snapshot itself.
    pub own: u64,
    /// Pieces that were not there before, and their bytes.
    pub pieces: u64,
    pub bytes: u64,
    /// Bytes of audio that had to be read for it.
    pub read: u64,
}
impl Out<'_> {
    fn raw(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.sum.push(bytes);
        self.done.own += bytes.len() as u64;
        self.file.write_all(bytes)
    }
    fn name(&mut self, of: String) -> u32 {
        let names = &mut self.list.names;
        // The pieces of one thing come one after the other.
        if names.last() != Some(&of) {
            names.push(of);
        }
        names.len() as u32 - 1
    }
    /// Something that is not worth a piece.
    fn here(&mut self, bytes: &[u8]) -> io::Result<()> {
        if bytes.is_empty() {
            return Ok(());
        }
        match self.list.parts.last_mut() {
            Some(p) if p.sum.is_none() => p.bytes += bytes.len() as u64,
            _ => {
                let of = self.name("the edit list".into());
                self.list.parts.push(Part {
                    bytes: bytes.len() as u64,
                    of,
                    sum: None,
                });
            }
        }
        self.raw(bytes)
    }
    fn part(&mut self, of: u32, bytes: u64, sum: Sum) {
        let sum = Some(sum);
        self.list.parts.push(Part { bytes, of, sum });
    }
    fn piece(&mut self, of: u32, bytes: &[u8]) -> Result<Sum> {
        let (sum, new) = self.store.put(bytes, self.count, self.memory, self.watch)?;
        self.count += 1;
        if new {
            self.done.pieces += 1;
            self.done.bytes += bytes.len() as u64;
        }
        self.part(of, bytes.len() as u64, sum);
        Ok(sum)
    }
    fn run(&mut self, of: String, run: &mut Run) -> Result<()> {
        /// Cut by their place in the audio, so that more of it at the end, or
        /// other sound in between, leaves the rest as it was.
        const FRAMES: u64 = SIZE / 8;
        let (of, frames, mut block) = (self.name(of), run.frames(), vec![]);
        for from in (0..frames).step_by(FRAMES as usize) {
            let to = (from + FRAMES).min(frames);
            let mark = run.mark(from, to);
            let known = self.memory.sum(&mark.0);
            if let Some(sum) = known.filter(|s| self.store.kept(s, self.memory)) {
                self.part(of, (to - from) * 8, sum);
                continue;
            }
            (self.watch)(Step::Look(self.done.read))?;
            run.read(from, to, &mut block)?;
            self.done.read += block.len() as u64;
            let sum = self.piece(of, &block)?;
            self.memory.learn(mark, sum);
        }
        Ok(())
    }
}
impl Write for Out<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.here(bytes)?;
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
impl Sink for Out<'_> {
    fn media(&mut self, of: &dyn Fn() -> String, m: &Arc<Media>) -> Result<u64> {
        let (mut run, Edges { head, tail }) = Run::of(m)?;
        self.here(&head)?;
        self.run(of(), &mut run)?;
        self.here(&tail)?;
        Ok((head.len() + tail.len()) as u64 + run.frames() * 8)
    }
    fn fine(&mut self, of: &dyn Fn() -> String, all: &[Fine]) -> Result<()> {
        self.run(of(), &mut Run::fine(all))
    }
    fn state(&mut self, of: &dyn Fn() -> String, bytes: &[u8]) -> Result<()> {
        if bytes.len() < SMALL {
            return Ok(self.here(bytes)?);
        }
        let of = self.name(of());
        for part in bytes.chunks(SIZE as usize) {
            self.piece(of, part)?;
        }
        Ok(())
    }
}

/// Write a snapshot of a project to a file with the ending `ENDING`, and what it
/// needs to the store beside it.
pub fn write(s: &Session, path: &Path, memory: &Memory, watch: Watch<'_>) -> Result<Wrote> {
    ensure!(is(path), "Use a .{ENDING} filename for a snapshot");
    let folder = path.parent().context("Missing folder for snapshots")?;
    let store = Store::of(folder);
    // One after the other, so that none reads what another is just writing.
    let _turn = memory.turn();
    let _held = store.share()?;
    memory.clean();
    let tmp = tempfile::Builder::new().prefix(WRITING).tempfile_in(folder)?;
    let mut out = Out {
        file: BufWriter::with_capacity(1 << 16, tmp.reopen()?),
        sum: Hasher::new(),
        list: List::default(),
        store: &store,
        memory,
        watch,
        count: 0,
        done: Wrote::default(),
    };
    out.raw(MARK)?;
    s.pour(&mut out)?;
    watch(Step::List)?;
    let text = serde_json::to_vec(&out.list)?;
    out.raw(&text)?;
    out.raw(&(text.len() as u64).to_le_bytes())?;
    let sum = std::mem::replace(&mut out.sum, Hasher::new()).finish();
    out.file.write_all(sum.bytes())?;
    out.done.own += 32;
    let (file, done) = (out.file, out.done);
    file.into_inner().map_err(|e| e.into_error())?.sync_all()?;
    // The names of the pieces have to be there before that of the snapshot.
    store.sync()?;
    watch(Step::Swap)?;
    tmp.persist(path)?;
    File::open(folder)?.sync_all()?;
    watch(Step::Done)?;
    Ok(done)
}

/// Give a snapshot another name. Waits while somebody looks at what the pieces
/// are needed for, who could miss it otherwise.
pub fn rename(from: &Path, to: &Path) -> Result<()> {
    let folder = from.parent().context("Missing folder for snapshots")?;
    let _held = Store::of(folder).share()?;
    ensure!(to.symlink_metadata().is_err(), "There is one of this name");
    Ok(std::fs::rename(from, to)?)
}

/// Reads the project file that a snapshot stands for.
struct Joined<'a> {
    list: &'a List,
    /// What stands in the snapshot itself, from the next byte on.
    file: io::Take<BufReader<File>>,
    store: Store,
    /// The part that comes next.
    next: usize,
    /// What is left of the one before, if that stands in the snapshot.
    here: u64,
    piece: io::Cursor<Vec<u8>>,
}
impl Read for Joined<'_> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        loop {
            if self.here > 0 {
                let most = out.len().min(self.here.min(usize::MAX as u64) as usize);
                let n = self.file.read(&mut out[..most])?;
                self.here -= n as u64;
                return Ok(n);
            }
            let n = self.piece.read(out)?;
            if n > 0 || out.is_empty() {
                return Ok(n);
            }
            let Some(p) = self.list.parts.get(self.next) else {
                return Ok(0);
            };
            self.next += 1;
            match p.sum {
                None => self.here = p.bytes,
                // Nothing of it is handed on before all of it was looked at.
                Some(sum) => {
                    let piece = self.store.read(&sum, p.bytes);
                    let lost = || io::Error::new(io::ErrorKind::InvalidData, "A piece is damaged");
                    self.piece = io::Cursor::new(piece.ok_or_else(lost)?);
                }
            }
        }
    }
}
fn listed(lost: &[String]) -> String {
    const MOST: usize = 6;
    let more = lost.len().saturating_sub(MOST);
    let mut all = lost.iter().take(MOST).cloned().collect::<Vec<_>>().join(", ");
    if more > 0 {
        all += &format!(" and {more} more");
    }
    all
}
/// Open a snapshot as the project that it was at that moment. Where something is
/// missing or damaged it says what that is, and nothing is opened.
pub fn open(path: &Path) -> Result<Session> {
    let (list, here) = List::read(path)?;
    let folder = path.parent().unwrap_or(Path::new("."));
    let gone = list.missing(folder);
    ensure!(
        gone.is_empty(),
        "This snapshot cannot be opened, as the folder {} lacks {}",
        Store::of(folder).dir().display(),
        listed(&gone)
    );
    let mut file = File::open(path)?;
    io::Seek::seek(&mut file, io::SeekFrom::Start(MARK.len() as u64))?;
    let mut input = Joined {
        list: &list,
        file: BufReader::new(file).take(here),
        store: Store::of(folder),
        next: 0,
        here: 0,
        piece: Default::default(),
    };
    let left = list.whole().saturating_sub(8);
    let read = Session::head(&mut input, left).and_then(|m| Session::tracks_of(m, input));
    read.map_err(|e| match list.spoilt(folder) {
        lost if lost.is_empty() => e,
        lost => anyhow::anyhow!("This snapshot cannot be opened: {} is damaged", listed(&lost)),
    })
}

#[cfg(test)]
mod tests;

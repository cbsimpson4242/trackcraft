// SPDX-License-Identifier: GPL-3.0-or-later
//! Files for the callback of the device, which must not read any.
//!
//! A live track may hold clips of audio. Which frames of which file those need,
//! and when, is known to its deck alone: clips loop, are launched, stretched,
//! and played by events of their own. So the rest has a *scout* for each such
//! track: the same deck with the same clips, without anything that sounds. It
//! goes along with the rest, ahead of the callback, and reads what its track
//! will read at the same frame of the performance. Nobody hears that. But the
//! pages of files that it comes across go to the callback in a queue, and there
//! a file is looked up in them.
//!
//! Stretched sound may still have to be written when it is played. The scout
//! then makes it, as the engine does elsewhere, and hands over the very frames
//! that it got, as pages of a file that only the two of them know (`made`).
//! Nothing is stretched in the callback, and nothing there waits for a writer.
//!
//! What is not there is silent and is counted. That does not happen as long as
//! both do the same, which the tests see to.
use crate::audio::BLOCK;
use std::{
    cell::Cell,
    collections::HashMap,
    fs::File,
    io::Result,
    os::unix::fs::FileExt,
    sync::{
        atomic::{AtomicU64, Ordering::Relaxed},
        Arc,
    },
};

/// Bytes of a page.
const PAGE: usize = 1 << 14;
/// Frames for which a page stays after it was last asked for.
const KEEP: u64 = BLOCK as u64 * 16;

/// A file, by a number that is never used twice.
pub(crate) fn number() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Relaxed)
}
/// The number of a file, and which page of it.
type Place = (u64, u64);
/// Bytes of a file. Its last page is shorter.
pub(in crate::audio) struct Page {
    place: Place,
    /// Only this is in it, and comes to what is there already.
    part: Option<(usize, usize)>,
    len: usize,
    data: [u8; PAGE],
}
impl Page {
    /// With these bytes from `at` on and nothing else.
    fn of(place: Place, at: usize, bytes: impl Iterator<Item = u8>) -> Arc<Self> {
        let mut page = Arc::new(Self {
            place,
            part: None,
            len: PAGE,
            data: [0; PAGE],
        });
        if let Some(page) = Arc::get_mut(&mut page) {
            let mut end = at;
            for (to, b) in page.data[at..].iter_mut().zip(bytes) {
                *to = b;
                end += 1;
            }
            page.part = Some((at, end));
        }
        page
    }
    fn read(file: &File, place: Place) -> Result<Arc<Self>> {
        let mut page = Arc::new(Self {
            place,
            part: None,
            len: 0,
            data: [0; PAGE],
        });
        if let Some(page) = Arc::get_mut(&mut page) {
            while page.len < PAGE {
                let at = place.1 * PAGE as u64 + page.len as u64;
                match file.read_at(&mut page.data[page.len..], at)? {
                    0 => break,
                    n => page.len += n,
                }
            }
        }
        Ok(page)
    }
}
/// A page, and the last frame of the performance at which it has to be there.
pub(in crate::audio) type Sheet = (Arc<Page>, u64);

/// What the callback has.
#[derive(Default)]
pub(in crate::audio) struct Shelf {
    all: HashMap<Place, Sheet>,
    /// How often something was not there.
    missed: u64,
}
impl Shelf {
    pub fn new() -> Self {
        Self {
            all: HashMap::with_capacity(4096),
            missed: 0,
        }
    }
    pub fn put(&mut self, (page, until): Sheet) {
        if let Some((from, to)) = page.part {
            if let Some((old, last)) = self.all.get_mut(&page.place) {
                // Nobody else has it.
                if let Some(old) = Arc::get_mut(old) {
                    old.data[from..to].copy_from_slice(&page.data[from..to]);
                    *last = until.max(*last);
                    return;
                }
            }
        }
        self.all.insert(page.place, (page, until));
    }
    /// Let go of what nobody needs from this frame on.
    pub fn clear(&mut self, now: u64) {
        self.all.retain(|_, s| s.1 >= now);
    }
    #[cfg(test)]
    pub fn missed(&self) -> u64 {
        self.missed
    }
    fn page(&mut self, place: Place) -> Option<&Page> {
        let found = self.all.get(&place).map(|s| &*s.0);
        self.missed += u64::from(found.is_none());
        found
    }
}
/// The pages that a scout has come across.
#[derive(Default)]
pub(in crate::audio) struct Trail {
    /// With the frame at which they were told last.
    seen: HashMap<Place, Sheet>,
    /// Those to be told.
    pub news: Vec<Sheet>,
    /// The frame that is read for.
    now: u64,
}
impl Trail {
    /// From here on it reads what is needed at this frame.
    pub fn at(&mut self, now: u64) {
        if now / KEEP != self.now / KEEP {
            self.seen.retain(|_, s| s.1 + KEEP >= now);
        }
        self.now = now;
    }
    fn page(&mut self, file: &File, place: Place, end: usize) -> Result<&Page> {
        let now = self.now;
        // One that is being written may have got longer.
        let known = self.seen.get(&place).filter(|s| s.0.len >= end.min(PAGE));
        let due = known.is_none_or(|s| s.1 + KEEP / 2 <= now);
        if due {
            let page = match known {
                Some(s) => s.0.clone(),
                None => Page::read(file, place)?,
            };
            self.news.push((page.clone(), now + KEEP));
            self.seen.insert(place, (page, now));
        }
        Ok(&self.seen[&place].0)
    }
}

/// Where this thread reads files.
#[derive(Clone, Copy)]
enum From {
    Shelf(*mut Shelf),
    Trail(*mut Trail),
}
thread_local! {
    static FROM: Cell<Option<From>> = const { Cell::new(None) };
}
/// As long as this lives, this thread reads files in a way of its own.
pub(in crate::audio) struct Reading<'a> {
    before: Option<From>,
    _it: std::marker::PhantomData<&'a mut ()>,
}
impl<'a> Reading<'a> {
    fn begin(from: From) -> Self {
        Self {
            before: FROM.replace(Some(from)),
            _it: Default::default(),
        }
    }
    pub fn of(shelf: &'a mut Shelf) -> Self {
        Self::begin(From::Shelf(shelf))
    }
    pub fn along(trail: &'a mut Trail) -> Self {
        Self::begin(From::Trail(trail))
    }
}
impl Drop for Reading<'_> {
    fn drop(&mut self) {
        FROM.set(self.before);
    }
}
/// Whether this thread reads files in such a way, so that nothing is to be read
/// ahead.
pub(crate) fn aside() -> bool {
    FROM.get().is_some()
}
/// Whether it notes down what it reads for somebody else.
pub(crate) fn scouts() -> bool {
    matches!(FROM.get(), Some(From::Trail(_)))
}
/// Do something that reads files as everybody does.
pub(crate) fn openly<T>(f: impl FnOnce() -> T) -> T {
    let _back = Reading {
        before: FROM.replace(None),
        _it: Default::default(),
    };
    f()
}
/// The number for what a scout makes in the place of a file.
pub(crate) fn made(number: u64) -> u64 {
    number | 1 << 63
}
/// Hand over what would be read from there.
pub(crate) fn tell(number: u64, byte: u64, all: &[f32]) {
    let Some(From::Trail(trail)) = FROM.get() else {
        return;
    };
    // SAFETY: as in `read_at`.
    let trail = unsafe { &mut *trail };
    let (mut done, total) = (0, all.len() * 4);
    while done < total {
        let at = byte + done as u64;
        let (page, first) = (at / PAGE as u64, at as usize % PAGE);
        let n = (PAGE - first).min(total - done);
        let bytes = (done..done + n).map(|k| all[k / 4].to_le_bytes()[k % 4]);
        let page = Page::of((number, page), first, bytes);
        trail.news.push((page, trail.now + KEEP));
        done += n;
    }
}
/// Read from a file, which has this number, as `FileExt::read_at` does.
pub(crate) fn read_at(file: &File, number: u64, out: &mut [u8], byte: u64) -> Result<usize> {
    let Some(from) = FROM.get() else {
        return file.read_at(out, byte);
    };
    let mut done = 0;
    while done < out.len() {
        let at = byte + done as u64;
        let (place, first) = ((number, at / PAGE as u64), at as usize % PAGE);
        let n = (PAGE - first).min(out.len() - done);
        // SAFETY: whoever made these pointers has lent them to this thread for
        // as long as they stand here, and nothing here calls itself.
        let page = match from {
            From::Shelf(shelf) => unsafe { (*shelf).page(place) },
            From::Trail(trail) => Some(unsafe { (*trail).page(file, place, first + n)? }),
        };
        let to = &mut out[done..done + n];
        let Some(page) = page else {
            to.fill(0);
            done += n;
            continue;
        };
        let there = page.len.saturating_sub(first).min(n);
        to[..there].copy_from_slice(&page.data[first..first + there]);
        done += there;
        if there < n {
            break;
        }
    }
    Ok(done)
}
/// The same where all of it has to be there.
pub(crate) fn read_exact_at(file: &File, number: u64, out: &mut [u8], byte: u64) -> Result<()> {
    if !aside() {
        return file.read_exact_at(out, byte);
    }
    match read_at(file, number, out, byte)? {
        n if n == out.len() => Ok(()),
        _ => Err(std::io::ErrorKind::UnexpectedEof.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn a_callback_reads_what_a_scout_has_come_across() -> Result<()> {
        let data: Vec<u8> = (0..PAGE * 3 + 100).map(|i| (i * 7 / 3) as u8).collect();
        let file = tempfile::tempfile()?;
        (&file).write_all(&data)?;
        let (mut trail, mut shelf) = (Trail::default(), Shelf::new());
        let id = number();
        let read = |out: &mut [u8], at: usize| read_at(&file, id, out, at as u64);
        let mut buf = vec![0; 3000];
        for now in (0..40_000u64).step_by(BLOCK) {
            // The same few places again and again, one of them across two pages.
            let at = [PAGE - 1000, PAGE * 2 + 5][now as usize / BLOCK % 2];
            trail.at(now);
            {
                let _on = Reading::along(&mut trail);
                assert_eq!(read(&mut buf, at)?, buf.len());
            }
            trail.news.drain(..).for_each(|s| shelf.put(s));
            shelf.clear(now);
            buf.fill(0);
            let _on = Reading::of(&mut shelf);
            assert_eq!(read(&mut buf, at)?, buf.len());
            assert_eq!(buf, data[at..at + buf.len()]);
        }
        assert_eq!(shelf.missed(), 0);
        // The end of a file, and what is added to it later.
        for more in [0usize, 50, 60_000] {
            (&file).write_all(&vec![9; more])?;
            let there = (100 + more).min(200);
            trail.at(40_000);
            let _on = Reading::along(&mut trail);
            assert_eq!(read(&mut buf[..200], PAGE * 3)?, there);
        }
        // Nobody has asked for anything of this file.
        let _on = Reading::of(&mut shelf);
        assert_eq!(read_at(&file, number(), &mut buf[..10], 0)?, 10);
        assert!(buf[..10].iter().all(|x| *x == 0));
        drop(_on);
        assert_eq!(shelf.missed(), 1);
        Ok(())
    }
}

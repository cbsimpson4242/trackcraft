// SPDX-License-Identifier: GPL-3.0-or-later
//! Snapshots as the editor writes them, compared with the project file that
//! would have been written at the same moment.
use super::{store::Swept, *};
use crate::{
    audio::pace,
    session::{media::Build, saving::Stamp},
};
use std::{cell::Cell, collections::BTreeSet, fs, process::Command};

const FRAMES: u64 = SIZE / 8;
fn quiet(_: Step) -> io::Result<()> {
    Ok(())
}
/// Interleaved frames of a tone that is nowhere the same.
fn tone(hz: u32, frames: u64) -> Vec<f32> {
    let one = |i: u64| ((i * u64::from(hz) + i * i % 977) % 48_000) as f32 / 96_000. - 0.25;
    (0..frames).flat_map(|i| [one(i), -one(i)]).collect()
}
fn track(name: &str, pcm: &[f32]) -> Result<Track> {
    create(name.into(), |w| Ok(pcm.iter().try_for_each(|x| w.write_sample(*x))?))
}
/// Two tracks of audio, one of them longer than two pieces.
fn song() -> Result<Session> {
    Ok(Session {
        tracks: vec![
            track("Bass", &tone(55, FRAMES * 2 + 5000))?,
            track("Lead", &tone(440, 30_000))?,
        ],
        ..Session::default()
    })
}
/// Other sound in the audio of a track between two frames, as an edit makes it.
fn redo(t: &mut Track, from: u64, hz: u32, len: u64) -> Result<()> {
    let mut b = Build::new(&t.media, from);
    b.reserve(len)?.write(0, &tone(hz, len))?;
    b.reuse(from + len, t.media.frames.saturating_sub(from + len));
    t.media = Arc::new(b.finish()?);
    Ok(())
}
/// The bytes of the project file.
fn file(s: &Session) -> Result<Vec<u8>> {
    let mut out = vec![];
    s.write_to(&mut out)?;
    Ok(out)
}
struct Shelf {
    dir: tempfile::TempDir,
    memory: Memory,
    count: Cell<u32>,
}
impl Shelf {
    fn new() -> Result<Self> {
        Ok(Self {
            dir: tempfile::tempdir()?,
            memory: Memory::default(),
            count: Cell::new(0),
        })
    }
    fn path(&self) -> PathBuf {
        self.count.set(self.count.get() + 1);
        self.dir.path().join(format!("{}.{ENDING}", self.count.get()))
    }
    fn write(&self, s: &Session) -> Result<(PathBuf, Wrote)> {
        let path = self.path();
        let done = write(s, &path, &self.memory, &quiet)?;
        assert_eq!(path.metadata()?.len(), done.own);
        Ok((path, done))
    }
    fn sweep(&self) -> Result<Swept> {
        sweep(self.dir.path(), &self.memory, &quiet)
    }
    /// Names of all files in the store.
    fn store(&self) -> Result<BTreeSet<String>> {
        names(&self.dir.path().join(store::FOLDER))
    }
}
fn names(dir: &Path) -> Result<BTreeSet<String>> {
    let all = fs::read_dir(dir)?.map(|e| Ok(e?.file_name().to_string_lossy().into_owned()));
    all.collect()
}
/// The pieces that snapshots need, as names of files.
fn needed<'a>(all: impl IntoIterator<Item = &'a PathBuf>) -> Result<BTreeSet<String>> {
    let mut out = BTreeSet::new();
    for path in all {
        let list = List::read(path)?.0;
        out.extend(list.pieces().map(|p| format!("{}.{}", p.0, store::PIECE)));
    }
    Ok(out)
}
fn says(e: Result<Session>) -> String {
    format!("{:#}", e.err().expect("it was opened"))
}

#[test]
fn snapshots_share_their_audio_and_open_as_the_project_was() -> Result<()> {
    let shelf = Shelf::new()?;
    let mut s = song()?;
    let mut all = vec![];
    let mut keep = |s: &Session| -> Result<Wrote> {
        let (path, done) = shelf.write(s)?;
        all.push((path, file(s)?));
        Ok(done)
    };
    let first = keep(&s)?;
    assert_eq!(first.pieces, 4);
    assert_eq!(first.bytes, (FRAMES * 2 + 35_000) * 8);
    // A turned knob costs the edit list, and no audio is even read.
    s.tracks[0].lane.volume = 0.5;
    let second = keep(&s)?;
    assert_eq!((second.pieces, second.bytes, second.read), (0, 0, 0));
    assert!(second.own < 16 << 10, "{second:?}");
    // Other sound in one place costs the piece around it.
    redo(&mut s.tracks[0], FRAMES + 100, 77, 900)?;
    let third = keep(&s)?;
    assert_eq!((third.pieces, third.read), (1, SIZE), "{third:?}");
    // More at the end costs what is behind the last whole piece.
    let end = s.tracks[0].media.frames;
    redo(&mut s.tracks[0], end, 99, 700)?;
    let fourth = keep(&s)?;
    assert_eq!((fourth.pieces, fourth.bytes), (1, 5700 * 8), "{fourth:?}");
    // The same sound in another track, or moved elsewhere, is there already.
    let again = s.tracks[0].clone();
    s.tracks.insert(0, again);
    let fifth = keep(&s)?;
    assert_eq!((fifth.pieces, fifth.read), (0, 0));
    for (path, was) in &all {
        let back = Session::open(path)?;
        assert!(file(&back)? == *was, "{}", path.display());
        assert_eq!(List::read(path)?.0.whole(), was.len() as u64);
    }
    // After a new start nothing is known, and nothing is written again either:
    // not for the same project, and not for one that was opened from its file.
    let paths: Vec<_> = all.iter().map(|a| a.0.clone()).collect();
    let back = Session::open(&paths[4])?;
    let before = shelf.store()?;
    for s in [&s, &back] {
        let done = write(s, &shelf.path(), &Memory::default(), &quiet)?;
        assert!(done.pieces == 0 && done.read > 0, "{done:?}");
    }
    assert_eq!(shelf.store()?, before);
    assert_eq!(before, needed(&paths)?);
    Ok(())
}

/// Everything that a project can hold beside plain tracks: samples, audio on
/// tracks with notes, originals at other rates, long states of plug-ins.
#[test]
fn whole_projects_come_back_from_a_snapshot_to_the_byte() -> Result<()> {
    use crate::audio::graph_tests::union::{whole, SONGS};
    let _config = crate::audio::plugins::tests::setup();
    let shelf = Shelf::new()?;
    let some = if cfg!(debug_assertions) { 1 } else { SONGS };
    let mut all: Vec<(PathBuf, Vec<u8>)> = vec![];
    for n in 0..some {
        let s = whole(n)?;
        all.push((shelf.write(&s)?.0, file(&s)?));
    }
    // Originals of another rate, of a part that does not begin with the first.
    let mut s = song()?;
    let sheet = crate::session::media::fine::Sheet::new(Rate::try_from(96_000).map_err(anyhow::Error::msg)?)?;
    let bytes: Vec<u8> = tone(3, 90_000).iter().flat_map(|x| x.to_le_bytes()).collect();
    sheet.file()?.write_all(&bytes)?;
    Arc::get_mut(&mut s.tracks[1].media).context("shared")?.set_original(sheet);
    all.push((shelf.write(&s)?.0, file(&s)?));
    // And samples of an instrument that several tracks share.
    let sample = bank::keep(&tone(9, 20_000))?;
    s.tracks.iter_mut().for_each(|t| t.bank = vec![sample.clone()]);
    all.push((shelf.write(&s)?.0, file(&s)?));
    for (path, was) in &all {
        let back = Session::open(path)?;
        let now = file(&back)?;
        assert!(now == *was, "{}: {} and {} bytes", path.display(), now.len(), was.len());
    }
    // Pieces that are long states are kept once as well.
    let before = shelf.store()?;
    let back = Session::open(&all[0].0)?;
    shelf.write(&back)?;
    assert_eq!(shelf.store()?, before);
    Ok(())
}

#[test]
fn removing_snapshots_in_any_order_leaves_just_what_the_others_need() -> Result<()> {
    for order in [[0, 1, 2, 3], [3, 2, 1, 0], [2, 0, 3, 1], [1, 3, 0, 2]] {
        let shelf = Shelf::new()?;
        let mut s = Session {
            tracks: vec![track("Bass", &tone(55, 30_000))?, track("Lead", &tone(440, 9_000))?],
            ..Session::default()
        };
        let mut all = vec![];
        for n in 0..4 {
            redo(&mut s.tracks[n % 2], 1000, 100 + n as u32, 500)?;
            all.push((shelf.write(&s)?.0, file(&s)?));
        }
        assert_eq!(shelf.sweep()?, Swept::default());
        let mut left: Vec<_> = (0..4).collect();
        for k in order {
            fs::remove_file(&all[k].0)?;
            left.retain(|x| *x != k);
            let before = shelf.store()?;
            // The first time nothing is known of the files, as after a start.
            let memory = if k == order[0] { Memory::default() } else { shelf.memory.clone() };
            let gone = sweep(shelf.dir.path(), &memory, &quiet)?;
            let paths = left.iter().map(|k| &all[*k].0);
            assert_eq!(shelf.store()?, needed(paths)?, "{order:?} without {k}");
            assert_eq!(gone.pieces, before.len() - shelf.store()?.len());
            for k in &left {
                assert!(file(&Session::open(&all[*k].0)?)? == all[*k].1);
            }
        }
        assert!(shelf.store()?.is_empty());
    }
    Ok(())
}

#[test]
fn only_what_the_program_wrote_and_nobody_changed_is_deleted() -> Result<()> {
    let shelf = Shelf::new()?;
    let (one, _) = shelf.write(&song()?)?;
    let store = Store::of(shelf.dir.path());
    let pieces: Vec<_> = List::read(&one)?.0.pieces().collect();
    // Somebody writes into one, puts files of their own there, and makes one
    // look like a piece that it is not.
    fs::write(store.file(&pieces[0].0), b"mine now")?;
    fs::write(store.dir().join("notes.txt"), b"mine")?;
    let other = Sum::of(b"something else");
    fs::write(store.file(&other), b"mine as well")?;
    fs::create_dir(store.dir().join("folder"))?;
    fs::remove_file(&one)?;
    for memory in [shelf.memory.clone(), Memory::default()] {
        sweep(shelf.dir.path(), &memory, &quiet)?;
        let name = |s: &Sum| format!("{s}.{}", store::PIECE);
        let want = [name(&pieces[0].0), name(&other), "notes.txt".into(), "folder".into()];
        assert_eq!(shelf.store()?, want.into());
    }
    // A snapshot of a later build keeps everything, as nobody knows its needs.
    let (two, _) = shelf.write(&song()?)?;
    let before = shelf.store()?;
    let mut later = fs::read(&two)?;
    later[..8].copy_from_slice(b"TCSNAP02");
    fs::write(&two, later)?;
    assert!(shelf.sweep().is_err());
    assert_eq!(shelf.store()?, before);
    assert!(says(Session::open(&two)).contains("newer version"));
    Ok(())
}

#[test]
fn what_is_damaged_or_missing_is_told_and_nothing_wrong_is_opened() -> Result<()> {
    let shelf = Shelf::new()?;
    let s = song()?;
    let (one, _) = shelf.write(&s)?;
    let store = Store::of(shelf.dir.path());
    let pieces: Vec<_> = List::read(&one)?.0.pieces().map(|p| store.file(&p.0)).collect();
    let whole = fs::read(&pieces[1])?;
    let list = List::read(&one)?.0;
    // One bit is another, which its length does not show.
    let mut bad = whole.clone();
    bad[whole.len() / 3] ^= 4;
    fs::write(&pieces[1], &bad)?;
    assert!(list.missing(shelf.dir.path()).is_empty());
    let e = says(Session::open(&one));
    assert!(e.contains("the audio of Bass is damaged") && !e.contains("Lead"), "{e}");
    // Cut short, as by a disk that lost power.
    fs::write(&pieces[1], &whole[..1000])?;
    assert_eq!(list.missing(shelf.dir.path()), ["the audio of Bass"]);
    let e = says(Session::open(&one));
    assert!(e.contains("lacks the audio of Bass"), "{e}");
    // Gone, together with that of another track.
    fs::remove_file(&pieces[1])?;
    fs::remove_file(&pieces[3])?;
    let e = says(Session::open(&one));
    assert!(e.contains("lacks the audio of Bass, the audio of Lead"), "{e}");
    // The next snapshot of the same project mends that, also where a damaged
    // file is in the way, which stays.
    fs::write(&pieces[1], &bad)?;
    let (two, done) = shelf.write(&s)?;
    assert_eq!(done.pieces, 2);
    for path in [&one, &two] {
        assert!(file(&Session::open(path)?)? == file(&s)?);
    }
    let aside = shelf.store()?.into_iter().find(|n| n.contains("damaged"));
    assert!(fs::read(store.dir().join(aside.context("it was not kept")?))? == bad);
    // The snapshot itself is damaged or cut short.
    let good = fs::read(&two)?;
    for at in [0, 7, 9, 500, good.len() / 2, good.len() - 45, good.len() - 1] {
        let mut bad = good.clone();
        bad[at] ^= 1;
        fs::write(&two, &bad)?;
        assert!(Session::open(&two).is_err(), "byte {at}");
        fs::write(&two, &good[..at])?;
        assert!(Session::open(&two).is_err(), "{at} bytes");
    }
    fs::write(&two, &good)?;
    Session::open(&two)?;
    // One that will never open again needs nothing, and the others stay whole.
    fs::write(&two, &good[..100])?;
    shelf.sweep()?;
    assert!(file(&Session::open(&one)?)? == file(&s)?);
    Ok(())
}

/// Writing goes wrong without the program ending, as on a full disk.
#[test]
fn a_full_disk_leaves_the_earlier_snapshots_and_no_rubbish() -> Result<()> {
    let shelf = Shelf::new()?;
    let mut s = song()?;
    let (one, _) = shelf.write(&s)?;
    let was = file(&s)?;
    let before = names(shelf.dir.path())?;
    redo(&mut s.tracks[0], 50, 31, FRAMES)?;
    for fail in 0.. {
        let count = Cell::new(0);
        let watch = |_: Step| {
            count.set(count.get() + 1);
            match count.get() > fail {
                true => Err(io::Error::from_raw_os_error(28)),
                false => Ok(()),
            }
        };
        let path = shelf.path();
        let done = write(&s, &path, &shelf.memory, &watch);
        if done.is_ok() {
            // Two pieces with five steps, and three of the snapshot.
            assert_eq!(fail, 2 * 5 + 3);
            break;
        }
        if !path.exists() {
            assert_eq!(names(shelf.dir.path())?, before, "step {fail}");
        }
        assert!(shelf.store()?.iter().all(|n| n.ends_with(store::PIECE)));
        let _ = fs::remove_file(path);
        assert!(file(&Session::open(&one)?)? == was);
        // What was written of it would be taken up again by the next one.
        shelf.sweep()?;
    }
    Ok(())
}

/// Folder, and the step at which the writer ends.
const KILL: &str = "TRACKCRAFT_TEST_SNAPSHOT";
fn small() -> Result<Session> {
    Ok(Session {
        tracks: vec![track("Bass", &tone(55, 30_000))?, track("Lead", &tone(440, 9_000))?],
        ..Session::default()
    })
}
/// The process that is ended in the middle of its work.
fn doomed(text: &str) -> Result<()> {
    let (step, dir) = text.split_once(' ').context("no folder")?;
    let (step, dir) = (step.parse::<u32>()?, Path::new(dir));
    let count = Cell::new(0);
    let watch = |_: Step| {
        if count.get() == step {
            // Nothing is tidied up behind it.
            std::process::abort();
        }
        count.set(count.get() + 1);
        Ok(())
    };
    let mut s = small()?;
    redo(&mut s.tracks[0], 100, 300, 50)?;
    redo(&mut s.tracks[1], 100, 301, 50)?;
    let memory = Memory::default();
    write(&s, &dir.join(format!("new.{ENDING}")), &memory, &watch)?;
    fs::remove_file(dir.join(format!("old.{ENDING}")))?;
    sweep(dir, &memory, &watch)?;
    Ok(fs::write(dir.join("ended"), b"")?)
}
#[test]
fn a_writer_that_is_killed_at_any_step_leaves_whole_snapshots() -> Result<()> {
    if let Some(text) = std::env::var_os(KILL) {
        return doomed(&text.to_string_lossy());
    }
    let shelf = Shelf::new()?;
    let (folder, memory) = (shelf.dir.path(), &shelf.memory);
    let (one, _) = shelf.write(&small()?)?;
    let was = file(&small()?)?;
    let mut old = small()?;
    redo(&mut old.tracks[0], 5000, 400, 50)?;
    redo(&mut old.tracks[1], 5000, 401, 50)?;
    let gone = folder.join(format!("old.{ENDING}"));
    let mut later = small()?;
    redo(&mut later.tracks[0], 100, 300, 50)?;
    redo(&mut later.tracks[1], 100, 301, 50)?;
    let want = file(&later)?;
    let name = std::thread::current().name().unwrap_or_default().to_owned();
    let (mut written, mut steps) = (0, 0);
    for step in 0.. {
        write(&old, &gone, memory, &quiet)?;
        let out = Command::new(std::env::current_exe()?)
            .args(["--exact", &name, "--nocapture"])
            .env(KILL, format!("{step} {}", folder.display()))
            .output()?;
        let ended = folder.join("ended").exists();
        assert_eq!(out.status.success(), ended, "{}", String::from_utf8_lossy(&out.stderr));
        // What was there is there, and what is there can be opened.
        assert!(file(&Session::open(&one)?)? == was, "step {step}");
        let new = folder.join(format!("new.{ENDING}"));
        if new.exists() {
            written += 1;
            assert!(file(&Session::open(&new)?)? == want, "step {step}");
        }
        if gone.exists() {
            assert!(file(&Session::open(&gone)?)? == file(&old)?, "step {step}");
        }
        // The next one tidies up, and leaves no more than is needed.
        let _ = fs::remove_file(&new);
        let _ = fs::remove_file(&gone);
        sweep(folder, memory, &quiet)?;
        assert_eq!(shelf.store()?, needed([&one])?, "step {step}");
        let here = [one.file_name().unwrap().to_string_lossy().into_owned(), store::FOLDER.into()];
        let mut all = names(folder)?;
        all.remove("ended");
        assert_eq!(all, here.into(), "step {step}");
        steps = step;
        if ended {
            break;
        }
    }
    // Two pieces with five steps, three of the snapshot, and two taken away.
    assert_eq!((steps, written), (2 * 5 + 3 + 2, 4));
    Ok(())
}

#[test]
fn several_writers_and_a_sweeper_do_not_disturb_each_other() -> Result<()> {
    let shelf = Shelf::new()?;
    let s = small()?;
    let folder = shelf.dir.path();
    std::thread::scope(|scope| {
        for n in 0..4u32 {
            let mut s = s.clone();
            // Every other one is a program of its own, as far as they know.
            let memory = if n % 2 == 0 { shelf.memory.clone() } else { Memory::default() };
            scope.spawn(move || {
                for k in 0..12 {
                    redo(&mut s.tracks[0], 200, k % 3 + n / 2 * 10 + 1, 60).unwrap();
                    let path = folder.join(format!("w{n}.{ENDING}"));
                    write(&s, &path, &memory, &quiet).unwrap();
                    let back = Session::open(&path).unwrap();
                    assert!(file(&back).unwrap() == file(&s).unwrap());
                    sweep(folder, &memory, &quiet).unwrap();
                }
            });
        }
    });
    shelf.sweep()?;
    let all: Vec<_> = (0..4).map(|n| folder.join(format!("w{n}.{ENDING}"))).collect();
    assert_eq!(shelf.store()?, needed(&all)?);
    Ok(())
}

/// What a snapshot costs for a project with 2 GB of audio, against a whole copy
/// as earlier builds wrote one every time.
#[test]
#[cfg_attr(debug_assertions, ignore = "takes minutes without optimization")]
fn a_snapshot_of_two_gigabytes_costs_next_to_nothing() -> Result<()> {
    const TRACKS: u64 = 8;
    const WHOLE: u64 = 2 << 30;
    let frames = WHOLE / TRACKS / 8;
    let dir = tempfile::tempdir()?;
    let mut s = Session::default();
    for n in 0..TRACKS {
        // A tone that differs from track to track, and half of each is silent.
        let mut file = NamedTempFile::new_in(dir.path())?;
        file.write_all(&media::header(frames)?)?;
        let none = vec![0; SIZE as usize];
        for at in (0..frames).step_by(FRAMES as usize) {
            let n = (at / FRAMES) as u32 * TRACKS as u32 + n as u32;
            let len = (frames - at).min(FRAMES);
            match at < frames / 2 {
                true => {
                    let all = tone(20 + n, 4096).into_iter().cycle().take(len as usize * 2);
                    let bytes: Vec<u8> = all.flat_map(f32::to_le_bytes).collect();
                    file.write_all(&bytes)?;
                }
                false => file.write_all(&none[..len as usize * 8])?,
            }
        }
        let path = file.path().to_owned();
        let media = inspect(&path, Some(file.into_temp_path()))?;
        s.tracks.push(Track::new(format!("Track {n}"), media, 0));
    }
    let clock = |work: &mut dyn FnMut() -> Result<()>| -> Result<_> {
        let (cpu, all) = (pace::worked(), std::time::Instant::now());
        work()?;
        Ok((pace::worked() - cpu, all.elapsed()))
    };
    let full = dir.path().join("full.tcs");
    let before = clock(&mut || s.save(&full, true))?;
    let size = full.metadata()?.len();
    fs::remove_file(&full)?;
    let shelf = Shelf {
        dir,
        memory: Memory::default(),
        count: Cell::new(0),
    };
    let mut first = Wrote::default();
    let took = clock(&mut || {
        first = shelf.write(&s)?.1;
        Ok(())
    })?;
    let stored = |shelf: &Shelf| -> Result<u64> {
        let dir = shelf.dir.path().join(store::FOLDER);
        let all = fs::read_dir(dir)?.map(|e| Ok(e?.metadata()?.len()));
        all.sum()
    };
    // The silent halves are the same piece over and over.
    assert!(first.bytes < WHOLE * 11 / 20 && first.bytes > WHOLE * 9 / 20);
    s.tracks[3].lane.volume = 0.4;
    let mut next = Wrote::default();
    let again = clock(&mut || {
        next = shelf.write(&s)?.1;
        Ok(())
    })?;
    assert_eq!((next.pieces, next.read), (0, 0));
    redo(&mut s.tracks[3], 48_000 * 60, 500, 48_000)?;
    let mut edit = Wrote::default();
    let edited = clock(&mut || {
        edit = shelf.write(&s)?.1;
        Ok(())
    })?;
    println!("a whole copy, as before: {size} bytes, processor {:?}, in {:?}", before.0, before.1);
    println!("the first snapshot: {first:?}, processor {:?}, in {:?}", took.0, took.1);
    println!("after a turned knob: {next:?}, processor {:?}, in {:?}", again.0, again.1);
    println!("after other sound for a second: {edit:?}, processor {:?}, in {:?}", edited.0, edited.1);
    assert!(next.own < 128 << 10, "{next:?}");
    assert!(edit.bytes <= 2 * SIZE && edit.read <= 2 * SIZE, "{edit:?}");
    assert!(again.0 * 20 < before.0 && edited.0 * 5 < before.0);
    // What the store takes does not grow with the number of snapshots.
    for n in 0..30 {
        s.tracks[1].lane.volume = f64::from(n) / 50.;
        shelf.write(&s)?;
    }
    assert_eq!(stored(&shelf)?, first.bytes + edit.bytes);
    assert!(Stamp::of(&shelf.dir.path().join(store::FOLDER)).is_some());
    Ok(())
}

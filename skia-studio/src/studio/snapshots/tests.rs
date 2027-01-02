// SPDX-License-Identifier: GPL-3.0-or-later
//! Snapshots as a person meets them: written beside the work, listed, thinned,
//! opened in every way there is, and told where something is missing.
use super::*;
use crate::studio::shell_tests::*;
use std::time::Duration;

fn home(root: &Path) -> Result<Studio> {
    let mut a = Studio::new(None)?;
    a.shelf.root = Some(root.into());
    a.title = "Tide".into();
    Ok(a)
}
fn settle(a: &mut Studio) -> Result<()> {
    let limit = Instant::now() + Duration::from_secs(60);
    loop {
        a.tick()?;
        if a.job.is_none() && !a.backing_up() && !a.exchange_pending() {
            return Ok(());
        }
        ensure!(Instant::now() < limit, "Timed out");
        std::thread::sleep(Duration::from_millis(2));
    }
}
fn turn(a: &mut Studio, bpm: u32) -> Result<()> {
    a.change(|s, _, _| {
        s.bpm = bpm.into();
        Ok(())
    })
}
fn pieces(root: &Path) -> usize {
    Store::of(&root.join("Recovery")).sums().len()
}
/// A project file as it is at this moment.
fn whole(s: &Session) -> Result<Vec<u8>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("x.tcs");
    s.save(&path, false)?;
    Ok(fs::read(path)?)
}

/// Made from sizes alone: so many pieces of a megabyte, of which the last
/// `own` are not in any other.
fn made(n: u64, age: u64, pieces: u64, own: u64) -> Result<Version> {
    let part = |k: u64| {
        let of = if k < pieces - own { k } else { k + n * 1_000_000 };
        serde_json::json!({"bytes": 1 << 20, "of": 0, "sum": format!("{of:064x}")})
    };
    let parts: Vec<_> = (0..pieces).map(part).collect();
    let list = serde_json::json!({"names": ["the audio of Bass"], "parts": parts});
    Ok(Version {
        path: format!("/x/Skia-{n}-Tide.{}", shared::ENDING).into(),
        title: "Tide".into(),
        time: UNIX_EPOCH + Duration::from_secs(1_000_000 - age),
        bytes: 1 << 20,
        list: Some(Arc::new(serde_json::from_value(list)?)),
    })
}
fn kept(all: &[Version]) -> usize {
    all.len() - stale(all, "Tide").len()
}

#[test]
fn the_cap_counts_what_is_on_the_disk() -> Result<()> {
    // Far enough apart that only number and size matter.
    let row = |count: u64, pieces: u64, own: u64| -> Result<Vec<Version>> {
        (0..count).map(|k| made(100 - k, k * 400, pieces, own)).collect()
    };
    let gb = 1024;
    // As many as the number allows, where two whole copies were too much.
    assert_eq!(kept(&row(40, 2 * gb, 2)?), VERSIONS);
    let mut old = row(40, 2 * gb, 2)?;
    for v in &mut old {
        (v.path, v.bytes) = (v.path.with_extension(WHOLE), (2 * gb + 1) << 20);
        v.list = None;
    }
    assert_eq!(kept(&old), 1);
    // Each adds 1 MB of its own and 301 of audio: 1,326, then 302 for each.
    let all = row(40, gb + 301, 301)?;
    assert_eq!(kept(&all), 1 + ((4 * gb - 1326) / 302) as usize);
    // A project beyond the cap keeps its latest, and older ones that add little.
    assert_eq!(kept(&row(40, 6 * gb, 2)?), VERSIONS);
    assert_eq!(kept(&row(40, 6 * gb, 200)?), 1 + gb as usize / 201);
    assert_eq!(kept(&row(40, 6 * gb, 6 * gb)?), 1);
    // Old and new beside each other: a whole copy counts whole.
    let mut mixed = row(3, 2 * gb, 2)?;
    mixed.extend(old.iter().skip(3).take(2).cloned());
    assert_eq!(kept(&mixed), 3);
    // What cannot be read is never taken away, and takes no place of another.
    let mut odd = row(40, 2 * gb, 2)?;
    (0..5).for_each(|k| odd[k].list = None);
    let gone = stale(&odd, "Tide");
    assert!(odd[..5].iter().all(|v| v.is_odd() && !gone.contains(&v.path)));
    assert_eq!(kept(&odd), VERSIONS + 5);
    Ok(())
}

#[test]
fn a_program_that_stands_idle_makes_no_folder() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = home(dir.path())?;
    settle(&mut a)?;
    for _ in 0..3 {
        a.tick()?;
    }
    assert!(!dir.path().join("Recovery").exists());
    Ok(())
}

#[test]
fn snapshots_are_written_beside_the_work_and_open_in_every_way() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let mut a = home(root)?;
    turn(&mut a, 90)?;
    let first = whole(&a.now.session)?;
    keys(&mut a, "Alt+Shift+V")?;
    // Nobody waits: editing, saving and another snapshot go on at once.
    assert!(a.status.starts_with("Writing a snapshot") && !a.busy());
    turn(&mut a, 91)?;
    a.snapshot()?;
    settle(&mut a)?;
    assert!(a.status.starts_with("Snapshot written"), "{}", a.status);
    let all = a.versions();
    assert_eq!(all.len(), 2);
    assert!(all.iter().all(|v| v.title == "Tide" && shared::is(&v.path)));
    let audio = pieces(root);
    assert!(audio > 0);
    // The list says what each has by itself, and what it shares.
    let told = a.versions_told();
    assert!(told.iter().all(|t| t.1.contains("of shared audio")), "{}", told[0].1);
    assert!(told.iter().all(|t| t.0.bytes < 64 << 10 && t.0.shared() > 1 << 20));
    let old = all[1].path.clone();
    let is_first = |a: &Studio| -> Result<()> {
        assert_eq!((a.title.as_str(), a.dirty(), &a.file), ("Tide", true, &None));
        assert!(whole(&a.now.session)? == first);
        Ok(())
    };
    // From the list, as a file that is dropped or chosen, and from a command line.
    keys(&mut a, "Alt+V Down Enter")?;
    is_first(&a)?;
    a.drop_file(&old)?;
    settle(&mut a)?;
    is_first(&a)?;
    assert_eq!(a.tab_count(), 3, "{}", a.status);
    is_first(&Studio::new(Some(&old))?)?;
    assert!(interchange::offered(&old));
    // None of this is a recent project, as it has no file.
    assert!(a.shelf.settings.recent.is_empty());
    Ok(())
}

#[test]
fn snapshots_of_earlier_versions_open_and_are_thinned_with_the_others() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let mut a = home(root)?;
    turn(&mut a, 77)?;
    let folder = a.place("Recovery")?;
    let first = whole(&a.now.session)?;
    // One that lies apart, and a heap of them that does not.
    let ago = |secs: u64| SystemTime::now() - Duration::from_secs(secs);
    let put = |n: u64, secs: u64, title: &str| -> Result<PathBuf> {
        let path = folder.join(format!("Skia-{n}-{title}.tcs"));
        fs::write(&path, &first)?;
        fs::File::options().write(true).open(&path)?.set_modified(ago(secs))?;
        Ok(path)
    };
    let apart = put(1, 4000, "Tide")?;
    let heap = (0..8).map(|n| put(10 - n, 100 + n, "Tide"));
    let heap = heap.collect::<Result<Vec<_>>>()?;
    let other = put(3, 9000, "Other")?;
    turn(&mut a, 78)?;
    a.snapshot()?;
    settle(&mut a)?;
    let left: Vec<_> = a.versions().into_iter().map(|v| v.path).collect();
    assert!(left.contains(&apart) && left.contains(&other) && shared::is(&left[0]));
    // Of the heap the latest stay, and nothing else of it.
    assert_eq!(left[1..LATEST], heap[..LATEST - 1]);
    assert_eq!(left.len(), LATEST + 2);
    a.restore(&apart)?;
    assert_eq!((a.title.as_str(), a.dirty()), ("Tide", true));
    assert!(whole(&a.now.session)? == first);
    Ok(())
}

#[test]
fn audio_goes_with_the_last_snapshot_that_needs_it_and_names_follow_the_file() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let mut a = home(root)?;
    turn(&mut a, 90)?;
    a.snapshot()?;
    settle(&mut a)?;
    let all = pieces(root);
    // Without its tracks the project needs none of it.
    a.change(|s, _, _| {
        s.tracks.truncate(1);
        Ok(())
    })?;
    let want = whole(&a.now.session)?;
    a.snapshot()?;
    settle(&mut a)?;
    assert_eq!(pieces(root), all);
    fs::remove_file(&a.versions()[1].path)?;
    a.prune_versions();
    settle(&mut a)?;
    let few = pieces(root);
    assert!(few > 0 && few < all, "{few} of {all}");
    // Saved under a name, its snapshots are of that name, and open as before.
    keys(&mut a, "Ctrl+S")?;
    a.type_text(root.join("Harbour.tcs").to_str().unwrap())?;
    keys(&mut a, "Enter")?;
    settle(&mut a)?;
    let v = a.versions();
    assert_eq!((v.len(), v[0].title.as_str()), (1, "Harbour"), "{}", a.status);
    assert!(a.keep.copies.is_empty() && whole(&Session::open(&v[0].path)?)? == want);
    Ok(())
}

#[test]
fn what_is_missing_or_damaged_is_told_in_the_list_and_opens_nothing() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let mut a = home(root)?;
    for bpm in [90, 91] {
        turn(&mut a, bpm)?;
        a.snapshot()?;
        settle(&mut a)?;
    }
    let all = a.versions();
    let mut bytes = fs::read(&all[1].path)?;
    bytes[20] ^= 1;
    fs::write(&all[1].path, &bytes)?;
    fs::remove_dir_all(root.join("Recovery/Audio"))?;
    let of = |p: &Path, a: &Studio| -> String {
        let all = a.versions_told();
        all.into_iter().find(|v| v.0.path == p).unwrap().1
    };
    assert!(of(&all[0].path, &a).ends_with("Lacks some of its audio"));
    assert!(of(&all[1].path, &a).ends_with("Cannot be read"));
    let (tabs, title) = (a.tab_count(), a.now.session.tracks[0].lane.name.clone());
    let e = format!("{:#}", a.restore(&all[0].path).unwrap_err());
    assert!(e.contains("lacks the audio of") && e.contains(&title), "{e}");
    let e = format!("{:#}", a.restore(&all[1].path).unwrap_err());
    assert!(e.contains("damaged"), "{e}");
    assert_eq!(a.tab_count(), tabs);
    // The next one brings all audio back, and with it the earlier snapshot.
    turn(&mut a, 92)?;
    a.snapshot()?;
    settle(&mut a)?;
    a.restore(&all[0].path)?;
    // The damaged one is not as it was written, so nobody takes it away.
    assert!(fs::read(&all[1].path)? == bytes);
    Ok(())
}

#[test]
fn a_snapshot_that_fails_is_told_and_tried_again() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let mut a = home(root)?;
    turn(&mut a, 90)?;
    // A file stands where the folder for the audio has to be.
    let place = a.place("Recovery")?.join("Audio");
    fs::write(&place, "mine")?;
    a.panel.hurry();
    a.panel_tick()?;
    assert!(a.snapshots());
    let e = a.backups_tick(true).unwrap_err();
    assert!(format!("{e:#}").starts_with("No snapshot of Tide"), "{e:#}");
    assert!(!a.panel.is_copied(a.now.id) && a.versions().is_empty());
    assert_eq!(fs::read(&place)?, b"mine");
    fs::remove_file(&place)?;
    a.panel.hurry();
    a.panel_tick()?;
    settle(&mut a)?;
    assert_eq!(a.versions().len(), 1);
    Ok(())
}

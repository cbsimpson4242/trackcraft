// SPDX-License-Identifier: GPL-3.0-or-later
//! Saving over a project while things go wrong.
use super::*;
use std::{cell::Cell, fs, os::unix::fs::PermissionsExt, process::Command};

const CRASH: &str = "TRACKCRAFT_TEST_CRASH";

fn fine(_: Step) -> io::Result<()> {
    Ok(())
}
fn song(bpm: u32) -> Result<Session> {
    let mut s = Session::demo()?;
    s.bpm = bpm.into();
    Ok(s)
}
fn names(dir: &Path) -> Vec<String> {
    let all = fs::read_dir(dir).unwrap().flatten();
    let mut all: Vec<_> = all
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    all.sort();
    all
}

#[test]
fn a_new_version_replaces_the_old_one_and_keeps_it_as_a_backup() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("Song.tcs");
    let first = song(100)?.save_over(&path, Expect::Nothing, &fine)?;
    assert_eq!(Stamp::of(&path), Some(first));
    assert_eq!(names(dir.path()), ["Song.tcs"]);
    // The same bytes that every other way of saving writes.
    let plain = dir.path().join("Plain.tcs");
    song(100)?.save(&plain, false)?;
    assert!(fs::read(&plain)? == fs::read(&path)?);
    fs::remove_file(&plain)?;

    fs::set_permissions(&path, fs::Permissions::from_mode(0o640))?;
    let first = Stamp::of(&path).unwrap();
    let old = fs::read(&path)?;
    let second = song(110)?.save_over(&path, Expect::Version(first), &fine)?;
    assert_ne!(first, second);
    assert_eq!(Session::open(&path)?.bpm, 110);
    assert_eq!(fs::metadata(&path)?.permissions().mode() & 0o777, 0o640);
    assert!(fs::read(backup_of(&path))? == old);
    // There is one backup, of the version before.
    song(120)?.save_over(&path, Expect::Version(second), &fine)?;
    assert_eq!(Session::open(&backup_of(&path))?.bpm, 110);
    assert_eq!(names(dir.path()), ["Song.tcs", "Song.tcs.bak"]);
    Ok(())
}

#[test]
fn every_failure_leaves_the_project_as_it_was() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("Song.tcs");
    song(90)?.save_over(&path, Expect::Nothing, &fine)?;
    let now = song(100)?.save_over(&path, Expect::Anything, &fine)?;
    let (kept, before) = (fs::read(&path)?, fs::read(backup_of(&path))?);
    let full = io::Error::from_raw_os_error(28); // No space left on device.
    assert!(full.to_string().contains("space"));
    let half = kept.len() as u64 / 2;
    let steps = [
        Step::Write(0),
        Step::Write(half),
        Step::Flush,
        Step::Check,
        Step::Backup,
        Step::Swap,
    ];
    for bad in steps {
        let hit = Cell::new(false);
        let fail = |s: Step| {
            let here = match (s, bad) {
                (Step::Write(done), Step::Write(room)) => done >= room,
                _ => s == bad,
            };
            hit.set(hit.get() || here);
            match here {
                true => Err(io::Error::from_raw_os_error(28)),
                false => Ok(()),
            }
        };
        let e = song(110)?.save_over(&path, Expect::Version(now), &fail);
        let text = format!("{:#}", e.unwrap_err());
        assert!(hit.get(), "{bad:?} never came");
        assert!(text.starts_with("Not saved"), "{bad:?}: {text}");
        assert!(text.contains("space"), "{bad:?}: {text}");
        assert!(fs::read(&path)? == kept, "{bad:?} changed the project");
        assert_eq!(Stamp::of(&path).unwrap().len(), kept.len() as u64);
        let backup = fs::read(backup_of(&path))?;
        // Only the last step comes after the backup was renewed.
        assert!(backup == if bad == Step::Swap { &kept } else { &before }[..]);
        assert_eq!(names(dir.path()), ["Song.tcs", "Song.tcs.bak"], "{bad:?}");
    }
    // What the disk gives back has to be what was written.
    let spoil = |s: Step| {
        if s == Step::Check {
            for f in fs::read_dir(dir.path())?.flatten() {
                if f.file_name().to_string_lossy().contains(".saving-") {
                    let mut data = fs::read(f.path())?;
                    let n = data.len() - 9;
                    data[n] ^= 1;
                    fs::write(f.path(), data)?;
                }
            }
        }
        Ok(())
    };
    let e = song(110)?.save_over(&path, Expect::Anything, &spoil);
    assert!(format!("{:#}", e.unwrap_err()).contains("reading it back"));
    assert!(fs::read(&path)? == kept);
    // A folder that is gone is an error too, and creates nothing.
    let lost = dir.path().join("gone/Song.tcs");
    assert!(song(1)?.save_over(&lost, Expect::Nothing, &fine).is_err());
    Ok(())
}

#[test]
fn files_changed_by_others_are_never_replaced_unasked() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("Song.tcs");
    let mine = song(100)?.save_over(&path, Expect::Nothing, &fine)?;
    song(70)?.save(&path, true)?;
    let theirs = fs::read(&path)?;
    for expect in [Expect::Version(mine), Expect::Nothing] {
        assert!(song(110)?.save_over(&path, expect, &fine).is_err());
        assert!(fs::read(&path)? == theirs);
    }
    // Also when it happens while the new version is being written.
    let now = Stamp::of(&path).unwrap();
    let meddle = |s: Step| {
        if s == Step::Check {
            fs::write(&path, b"other")?;
        }
        Ok(())
    };
    let e = song(110)?.save_over(&path, Expect::Version(now), &meddle);
    assert!(format!("{:#}", e.unwrap_err()).contains("something else"));
    assert_eq!(fs::read(&path)?, b"other");
    assert_eq!(names(dir.path()), ["Song.tcs"]);
    // With consent it is replaced, and kept as the backup.
    song(110)?.save_over(&path, Expect::Anything, &fine)?;
    assert_eq!(fs::read(backup_of(&path))?, b"other");
    // One that was moved away is simply written again.
    let now = Stamp::of(&path).unwrap();
    fs::remove_file(&path)?;
    song(111)?.save_over(&path, Expect::Version(now), &fine)?;
    assert_eq!(Session::open(&path)?.bpm, 111);
    Ok(())
}

/// Runs itself again in a second process, which ends without any clean-up
/// after the new version was written and before it took the name.
#[test]
fn a_crash_between_writing_and_renaming_loses_nothing() -> Result<()> {
    if let Some(path) = std::env::var_os(CRASH) {
        let crash = |s: Step| match s {
            Step::Swap => std::process::abort(),
            _ => Ok(()),
        };
        song(200)?.save_over(Path::new(&path), Expect::Anything, &crash)?;
        unreachable!("it should have crashed");
    }
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("Song.tcs");
    let now = song(100)?.save_over(&path, Expect::Nothing, &fine)?;
    let kept = fs::read(&path)?;
    let name = std::thread::current().name().unwrap_or_default().to_owned();
    let run = Command::new(std::env::current_exe()?)
        .args(["--exact", &name, "--nocapture"])
        .env(CRASH, &path)
        .output()?;
    assert!(!run.status.success(), "it did not crash");
    assert!(fs::read(&path)? == kept && Session::open(&path)?.bpm == 100);
    let left = names(dir.path());
    let part = left.iter().find(|n| n.contains(".saving-"));
    let part = part.expect("the unfinished file is still there");
    // It is whole, but nobody mistakes it for a project.
    assert!(part.starts_with('.') && !part.ends_with(".tcs"));
    // The next save goes ahead and tidies up.
    song(130)?.save_over(&path, Expect::Version(now), &fine)?;
    assert_eq!(names(dir.path()), ["Song.tcs", "Song.tcs.bak"]);
    assert_eq!(Session::open(&path)?.bpm, 130);
    Ok(())
}

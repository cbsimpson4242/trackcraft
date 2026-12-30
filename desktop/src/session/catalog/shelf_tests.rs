// SPDX-License-Identifier: GPL-3.0-or-later
use super::{shelf::*, *};
use std::{fs, os::unix::fs::symlink};

fn put(dir: &Path, name: &str) -> Result<PathBuf> {
    let mut s = Session::demo()?;
    s.tracks[1].lane.clips[0].start = 48_000;
    s.fold_tracks(&[1, 2], "Band")?;
    s.routing.add("Echo")?;
    let path = dir.join(format!("{name}.tcs"));
    s.save(&path, false)?;
    Ok(path)
}
fn names(dir: &Path) -> Vec<String> {
    read(dir, &[]).iter().map(|t| t.name.clone()).collect()
}

#[test]
fn templates_say_what_they_are_and_are_drawn() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = put(dir.path(), "Live")?;
    let about = About {
        text: "For the stage\nwith a click ".into(),
        tags: About::tagged("live, Band , ,LIVE"),
        ..About::default()
    };
    about.write(&path)?;
    let all = read(dir.path(), &[]);
    assert_eq!(all[0].about.text, "For the stage with a click");
    assert_eq!(all[0].about.tags, ["live", "Band"]);
    assert!(all[0].fits(&words("stage band")) && !all[0].fits(&words("studio")));
    let s = all[0].sketch.as_ref().unwrap();
    let rows: Vec<_> = s
        .lines
        .iter()
        .map(|l| (l.sort, &*l.name, l.depth))
        .collect();
    assert_eq!(
        rows,
        [
            (Sort::Audio, "Kick", 0),
            (Sort::Folder, "Band", 0),
            (Sort::Audio, "Bass", 1),
            (Sort::Audio, "Chords", 1),
            (Sort::Audio, "Hi-hat", 0),
            (Sort::Bus, "Echo", 0),
        ]
    );
    let end = s.glance.frames as f32;
    assert_eq!(s.lines[2].clips, [(48_000. / end, 1.)]);
    // Read once, and again only if the file or the note changed.
    let again = read(dir.path(), &all);
    assert!(Arc::ptr_eq(&again[0], &all[0]));
    About::default().write(&path)?;
    let bare = read(dir.path(), &all);
    assert!(bare[0].about == About::default() && !path.with_extension("json").exists());
    // Damaged ones are listed with the reason, and a bad note is no trouble.
    fs::write(dir.path().join("Odd.tcs"), "TCSTUD03")?;
    fs::write(path.with_extension("json"), "{broken")?;
    let all = read(dir.path(), &bare);
    assert!(all[1].sketch.is_none() && !all[1].trouble.is_empty());
    assert_eq!(all[0].about, About::default());
    Ok(())
}

#[test]
fn templates_are_copied_renamed_and_brought_back_from_the_trash() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = put(dir.path(), "Live")?;
    let about = About {
        text: "Mine".into(),
        ..About::default()
    };
    about.write(&path)?;
    let bytes = fs::read(&path)?;
    let copy = duplicate(&path)?;
    assert_eq!(names(dir.path()), ["Live", "Live 2"]);
    assert!(fs::read(&copy)? == bytes && About::read(&copy) == about);
    // A name that is taken is refused, and both stay.
    assert!(rename(&copy, "Live").is_err() && rename(&copy, "").is_err());
    assert!(rename(&copy, "../Out").is_err());
    let studio = rename(&copy, "Studio")?;
    assert_eq!(names(dir.path()), ["Live", "Studio"]);
    assert!(About::read(&studio) == about && !copy.exists());

    let gone = discard(&path)?;
    let bin = dir.path().join(TRASH);
    assert_eq!(
        (names(dir.path()), names(&bin)),
        (vec!["Studio".into()], vec!["Live".to_string()])
    );
    // Another of that name in the meantime: nothing is written over.
    let new = put(dir.path(), "Live")?;
    let second = discard(&new)?;
    assert_eq!(names(&bin), ["Live", "Live 2"]);
    put(dir.path(), "Live")?;
    let back = restore(&gone)?;
    assert_eq!(names(dir.path()), ["Live", "Live 2", "Studio"]);
    assert!(fs::read(&back)? == bytes && About::read(&back) == about);

    // Only templates are deleted, and links go without what they lead to.
    let outside = tempfile::tempdir()?;
    let kept = put(outside.path(), "Kept")?;
    symlink(&kept, bin.join("Link.tcs"))?;
    fs::write(bin.join("letter.txt"), "text")?;
    fs::create_dir(bin.join("Folder.tcs"))?;
    assert_eq!(empty(dir.path())?, 2);
    assert!(kept.exists() && !second.exists());
    assert!(bin.join("letter.txt").exists() && bin.join("Folder.tcs").exists());
    // A trash that leads somewhere else is not used.
    let other = tempfile::tempdir()?;
    symlink(outside.path(), other.path().join(TRASH))?;
    let path = put(other.path(), "Live")?;
    assert!(discard(&path).is_err() && empty(other.path()).is_err());
    assert!(path.exists() && kept.exists());
    Ok(())
}

// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::session::{
    create,
    interchange::outgoing::{Piece, Shape},
    takes::Place,
    Session,
};

/// One clip of so many frames, all at this level.
fn sound(frames: u64, level: f32) -> Goods {
    let track = create("Voice".into(), |w| {
        (0..frames * 2).try_for_each(|_| Ok(w.write_sample(level)?))
    });
    let s = Session {
        tracks: vec![track.unwrap()],
        ..Session::default()
    };
    let shape = Shape {
        printed: false,
        effects: false,
    };
    s.goods(&Piece::Clip(0, Place::Clip(0)), shape).unwrap()
}
fn put(f: &Folder, goods: &Goods, scheme: &str, clip: &str, date: &str) -> PathBuf {
    let scheme = Scheme::read(scheme).unwrap();
    let facts = Facts {
        project: "Song".into(),
        track: "Voice".into(),
        marker: clip.into(),
        date: date.into(),
        ..Facts::default()
    };
    let called = Called {
        scheme: &scheme,
        facts,
    };
    f.put(goods, &called, &Progress::default()).unwrap()
}
fn plain(f: &Folder, goods: &Goods, clip: &str) -> PathBuf {
    put(f, goods, USUAL, clip, "2030-01-01")
}
fn name(p: &Path) -> &str {
    p.file_name().unwrap().to_str().unwrap()
}
fn there(f: &Folder) -> Vec<String> {
    let all = fs::read_dir(f.path()).into_iter().flatten().flatten();
    let mut all: Vec<_> = all.map(|e| e.file_name().into_string().unwrap()).collect();
    all.sort();
    all
}
fn inode(p: &Path) -> (u64, std::time::SystemTime) {
    use std::os::unix::fs::MetadataExt;
    let m = fs::metadata(p).unwrap();
    (m.ino(), m.modified().unwrap())
}

#[test]
fn the_same_thing_keeps_its_file_and_is_not_written_again() {
    let dir = tempfile::tempdir().unwrap();
    let f = Folder::new(dir.path().join("out"));
    let one = sound(4_800, 0.25);
    let a = plain(&f, &one, "Verse");
    assert_eq!(name(&a), "Song - Voice - Verse.wav");
    let before = inode(&a);
    assert_eq!(plain(&f, &one, "Verse"), a);
    // The same sound out of another session is the same thing as well.
    assert_eq!(plain(&f, &sound(4_800, 0.25), "Verse"), a);
    assert_eq!(inode(&a), before);
    assert_eq!(f.size(), (1, fs::metadata(&a).unwrap().len()));
    // Another sound of the same length, or another name, is not.
    let b = plain(&f, &sound(4_800, 0.5), "Verse");
    assert_eq!(name(&b), "Song - Voice - Verse 2.wav");
    let c = plain(&f, &one, "Chorus");
    assert_eq!(name(&c), "Song - Voice - Chorus.wav");
    // And all of them are still found, by another start of the program too.
    let again = Folder::new(f.path().into());
    assert_eq!(plain(&again, &sound(4_800, 0.5), "Verse"), b);
    assert_eq!(plain(&again, &one, "Verse"), a);
    assert_eq!(there(&f).len(), 4, "three files and the list");
}
#[test]
fn names_follow_the_scheme_and_a_date_makes_nothing_new() {
    let dir = tempfile::tempdir().unwrap();
    let f = Folder::new(dir.path().into());
    let one = sound(480, 0.25);
    let dated = "{date} {marker}";
    let a = put(&f, &one, dated, "Verse", "2030-01-01");
    assert_eq!(name(&a), "2030-01-01 Verse.wav");
    assert_eq!(put(&f, &one, dated, "Verse", "2030-01-02"), a);
    // The number of a take counts up where the scheme has it.
    let takes = "{marker} take {take}";
    let first = put(&f, &one, takes, "Verse", "");
    let second = put(&f, &sound(480, 0.5), takes, "Verse", "");
    assert_ne!(first, second);
    assert!(name(&second).contains('2'), "{second:?}");
    // What a name must not hold stays out of it, and out of other folders.
    let odd = plain(&f, &one, "../a/b");
    assert_eq!(odd.parent(), Some(dir.path()));
}
#[test]
fn files_that_others_changed_or_put_there_are_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let f = Folder::new(dir.path().into());
    let one = sound(480, 0.25);
    fs::write(dir.path().join("Song - Voice - Verse.wav"), "not ours").unwrap();
    let a = plain(&f, &one, "Verse");
    assert_eq!(name(&a), "Song - Voice - Verse 2.wav");
    // Somebody works on it in place.
    fs::write(&a, "worked on").unwrap();
    let b = plain(&f, &one, "Verse");
    assert_ne!(a, b);
    // One that was taken away is written anew.
    fs::remove_file(&b).unwrap();
    let c = plain(&f, &one, "Verse");
    assert!(c.is_file());
    assert_eq!(f.empty().unwrap(), 1);
    assert_eq!(
        there(&f),
        ["Song - Voice - Verse 2.wav", "Song - Voice - Verse.wav"]
    );
    assert_eq!(fs::read_to_string(&a).unwrap(), "worked on");
}
#[test]
fn beyond_the_limit_the_files_go_that_were_not_used_for_longest() {
    let dir = tempfile::tempdir().unwrap();
    let f = Folder::new(dir.path().join("out"));
    let all: Vec<_> = (1..=4).map(|k| sound(1_000, k as f32 / 8.)).collect();
    let paths: Vec<_> = all
        .iter()
        .enumerate()
        .map(|(k, g)| plain(&f, g, &format!("Part {k}")))
        .collect();
    let one = fs::metadata(&paths[0]).unwrap().len();
    assert_eq!(f.tidy(one * 4, &[]).unwrap(), 0);
    // The first is used once more, so the second is the oldest now.
    plain(&f, &all[0], "Part 0");
    assert_eq!(f.tidy(one * 4 - 1, &[]).unwrap(), 1);
    let left = |k: usize| paths[k].is_file();
    assert_eq!([0, 1, 2, 3].map(left), [true, false, true, true]);
    // What is still wanted by somebody stays, whatever the limit.
    assert_eq!(f.tidy(one, &paths[2..3]).unwrap(), 2);
    assert_eq!([0, 1, 2, 3].map(left), [false, false, true, false]);
    assert_eq!(f.size(), (1, one));
    // The folder goes with the last of them.
    assert_eq!(f.empty().unwrap(), 1);
    assert!(!f.path().exists());
    assert_eq!((f.empty().unwrap(), f.size()), (0, (0, 0)));
}
#[test]
fn a_list_that_somebody_wrote_leads_nowhere_else() {
    let dir = tempfile::tempdir().unwrap();
    let f = Folder::new(dir.path().join("out"));
    let a = plain(&f, &sound(480, 0.25), "Verse");
    let outside = dir.path().join("dear.wav");
    fs::rename(&a, &outside).unwrap();
    let list = f.path().join(LIST);
    let text = fs::read_to_string(&list).unwrap();
    let text = text.replace("Song - Voice - Verse.wav", "../dear.wav");
    assert!(text.contains("../dear.wav"));
    fs::write(&list, text).unwrap();
    assert_eq!(f.empty().unwrap(), 0);
    assert!(outside.is_file());
    // Nor does one that is no list at all stop anything.
    fs::create_dir_all(f.path()).unwrap();
    fs::write(&list, "nothing of the kind").unwrap();
    assert!(plain(&f, &sound(480, 0.25), "Verse").is_file());
}
#[test]
fn a_stop_leaves_nothing_half_done_and_the_next_place_is_taken() {
    let dir = tempfile::tempdir().unwrap();
    let f = Folder::new(dir.path().join("out"));
    let scheme = Scheme::read(USUAL).unwrap();
    let called = Called {
        scheme: &scheme,
        facts: Facts::default(),
    };
    let stopped = Progress::default();
    stopped.cancel();
    assert!(f.put(&sound(96_000, 0.25), &called, &stopped).is_err());
    assert!(there(&f).is_empty(), "{:?}", there(&f));
    // A file stands where the first folder would be.
    let wall = dir.path().join("wall");
    fs::write(&wall, "").unwrap();
    let dirs = [wall.join("out"), dir.path().join("cache")];
    assert_eq!(Folder::first(&dirs).unwrap().path(), dirs[1]);
    assert!(Folder::first(&dirs[..1]).is_err());
}

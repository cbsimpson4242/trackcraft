// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use std::{
    fs,
    os::unix::fs::{symlink, PermissionsExt},
    time::{Duration, Instant},
};

/// A project with a name, so many tracks and a tempo.
fn made(title: &str, tracks: usize, bpm: f64) -> Session {
    let mut s = Session::default();
    for i in 0..tracks {
        let mut t = synth(120, vec![(0, 60, 100), (4, 64, 90)], Voice::Sine, 12).unwrap();
        t.lane.name = format!("Track {i}");
        s.tracks.push(t);
    }
    s.bpm = Bpm::near(bpm);
    s.info.title = title.into();
    s.info.comments = format!("About {title}");
    s
}
fn wait(i: &Index) -> Arc<List> {
    let begun = Instant::now();
    while i.busy() {
        assert!(begun.elapsed() < Duration::from_secs(60), "It never ends");
        std::thread::sleep(Duration::from_millis(5));
    }
    i.list()
}
fn wish(folder: &Path) -> Wish {
    Wish {
        folders: vec![folder.into()],
        ..Wish::default()
    }
}
fn named(l: &List, name: &str) -> Arc<Found> {
    let f = l.all.iter().find(|f| f.name() == name);
    f.unwrap_or_else(|| panic!("no {name}")).clone()
}

#[test]
fn a_glance_says_what_opening_it_says() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut s = made("Evening", 3, 97.25);
    s.tracks[1].lane.clips[0].start = 3 * RATE as u64;
    let path = dir.path().join("a.tcs");
    s.save(&path, false)?;
    let (g, t) = (glance(&path)?, Session::open(&path)?);
    assert_eq!((g.frames, g.tracks), (t.end(), 3));
    assert_eq!((g.bpm(), g.moves), (t.bpm, false));
    assert_eq!((&*g.title, &*g.comment), ("Evening", "About Evening"));
    s.markers = vec![Marker {
        frame: RATE as u64,
        bpm: Bpm::whole(140),
        meter: 4,
    }];
    s.save(&path, true)?;
    assert!(glance(&path)?.moves);
    assert_eq!((g.rate, g.rate_name()), (Rate::FILE, None));
    s.run_at(Rate::ALL[3]);
    s.save(&path, true)?;
    let told = glance(&path)?;
    assert_eq!(told.rate_name().as_deref(), Some("96 kHz"));
    // What the index keeps says so too, and nothing of the usual one.
    let kept = |g: &Glance| serde_json::to_string(g);
    assert!(!kept(&g)?.contains("rate"));
    assert_eq!(serde_json::from_str::<Glance>(&kept(&told)?)?, told);
    // The demo has everything that a project usually has.
    let demo = Session::demo()?;
    demo.save(&path, true)?;
    let g = glance(&path)?;
    assert_eq!((g.frames, g.tracks), (demo.end(), demo.tracks.len()));
    Ok(())
}
#[test]
fn what_cannot_be_opened_is_told_and_never_waited_for() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("whole.tcs");
    made("Whole", 1, 120.).save(&path, false)?;
    let bytes = fs::read(&path)?;
    let put = |name: &str, b: &[u8]| fs::write(dir.path().join(name), b);
    // Written in part, at every place where it can stop.
    put("audio.tcs", &bytes[..bytes.len() - 1])?;
    put("header.tcs", &bytes[..40])?;
    put("mark.tcs", &bytes[..5])?;
    put("empty.tcs", b"")?;
    put("other.tcs", b"This is a text about something else.")?;
    let mut newer = bytes.clone();
    newer[7] = b'9';
    put("newer.tcs", &newer)?;
    let mut huge = bytes.clone();
    huge[8..16].fill(0xff);
    put("huge.tcs", &huge)?;
    // A folder, a pipe and links of that name are no projects.
    fs::create_dir(dir.path().join("folder.tcs"))?;
    let pipe = std::process::Command::new("mkfifo")
        .arg(dir.path().join("pipe.tcs"))
        .status()?;
    assert!(pipe.success());
    symlink(&path, dir.path().join("link.tcs"))?;
    let locked = dir.path().join("locked.tcs");
    fs::write(&locked, &bytes)?;
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o0))?;
    let closed = dir.path().join("closed");
    fs::create_dir(&closed)?;
    fs::write(closed.join("inside.tcs"), &bytes)?;
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o0))?;
    // Whoever may read everything can read these, too.
    let all_powerful = fs::read(&locked).is_ok();

    let index = Index::open(None);
    index.ask(wish(dir.path()));
    let l = wait(&index);
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o700))?;
    let mut names: Vec<String> = l.all.iter().map(|f| f.name()).collect();
    names.sort();
    let mut want = vec![
        "audio", "empty", "header", "huge", "locked", "mark", "newer", "other", "whole",
    ];
    if all_powerful {
        want.insert(4, "inside");
    }
    assert_eq!(names, want);
    for f in &l.all {
        let fine =
            ["whole", "inside"].contains(&&*f.name()) || all_powerful && f.name() == "locked";
        assert_eq!(f.seen.is_some(), fine, "{}", f.name());
        assert_eq!(f.trouble.is_empty(), fine, "{}", f.name());
    }
    assert!(named(&l, "newer").trouble.contains("newer version"));
    assert!(named(&l, "audio").trouble.contains("Truncated"));
    assert_eq!(l.trouble.len(), usize::from(!all_powerful));
    assert!(l.done && !l.full);
    Ok(())
}
#[test]
fn hundreds_of_projects_are_found_without_waiting() -> Result<()> {
    const MANY: usize = 600;
    let dir = tempfile::tempdir()?;
    let cache = tempfile::tempdir()?;
    let kept = cache.path().join("deep/projects");
    let source = dir.path().join("song 0.tcs");
    made("Many", 2, 120.).save(&source, false)?;
    for i in 1..MANY {
        let at = dir.path().join(format!("{}/{}", i % 7, i % 31));
        fs::create_dir_all(&at)?;
        fs::copy(&source, at.join(format!("song {i}.tcs")))?;
    }
    // Links into the tree and around it lead nowhere.
    symlink(dir.path(), dir.path().join("1/round"))?;

    let (begun, watch) = (Instant::now(), crate::audio::pace::Watch::start());
    let index = Index::open(Some(kept.clone()));
    index.ask(wish(dir.path()));
    let (list, number) = (index.list(), index.number());
    let asked = watch.elapsed();
    assert!(asked < Duration::from_millis(100), "{asked:?}");
    assert!(list.all.len() < MANY && number < 100);
    let l = wait(&index);
    let took = begun.elapsed();
    println!("{MANY} projects read in {took:?}");
    assert!(took < Duration::from_secs(20), "{took:?}");
    assert_eq!((l.all.len(), index.read()), (MANY, MANY as u64));
    assert!(l.all.iter().all(|f| f.seen.as_ref().unwrap().tracks == 2));
    // Nothing is read twice.
    index.ask(wish(dir.path()));
    assert_eq!((wait(&index).all.len(), index.read()), (MANY, MANY as u64));
    drop(index);

    // The next start knows all of them, and only looks into those that changed.
    let changed = dir.path().join("3/3/song 3.tcs");
    made("Other", 1, 90.).save(&changed, true)?;
    fs::remove_file(dir.path().join("4/4/song 4.tcs"))?;
    let index = Index::open(Some(kept.clone()));
    index.ask(wish(dir.path()));
    let l = wait(&index);
    assert_eq!((l.all.len(), index.read()), (MANY - 1, 1));
    assert_eq!(named(&l, "song 3").seen.as_ref().unwrap().title, "Other");
    drop(index);

    // One that is damaged or of another form is made anew.
    let text = fs::read_to_string(&kept)?;
    assert_eq!(text.lines().count(), MANY + 1);
    for (broken, read) in [
        (text[..text.len() / 2].to_string(), 1..MANY as u64),
        (text.replacen('2', "1", 1), MANY as u64 - 1..MANY as u64),
        (String::new(), MANY as u64 - 1..MANY as u64),
    ] {
        fs::write(&kept, broken)?;
        let index = Index::open(Some(kept.clone()));
        index.ask(wish(dir.path()));
        assert_eq!(wait(&index).all.len(), MANY - 1);
        assert!(read.contains(&index.read()), "{} {read:?}", index.read());
    }
    Ok(())
}
#[test]
fn files_outside_and_files_that_are_gone_are_listed_once() -> Result<()> {
    let (dir, other) = (tempfile::tempdir()?, tempfile::tempdir()?);
    let [a, b, c] = [
        dir.path().join("a.tcs"),
        other.path().join("b.tcs"),
        dir.path().join("Old/c.tcs"),
    ];
    fs::create_dir(dir.path().join("Old"))?;
    for p in [&a, &b, &c] {
        made(&stem(p), 1, 120.).save(p, false)?;
    }
    let mut w = Wish {
        folders: vec![
            dir.path().into(),
            dir.path().into(),
            other.path().join("no"),
        ],
        skip: vec![dir.path().join("Old")],
        files: vec![a.clone(), b.clone(), b.clone()],
    };
    let index = Index::open(None);
    index.ask(w.clone());
    let l = wait(&index);
    assert_eq!(l.all.len(), 2);
    assert_eq!(l.trouble.len(), 1, "a folder that is not there is told");
    // Once it is gone, it is still known for what it was.
    fs::remove_file(&b)?;
    w.files.push(other.path().join("never.tcs"));
    index.ask(w);
    let l = wait(&index);
    let gone = named(&l, "b");
    assert!(gone.gone && gone.seen.as_ref().unwrap().title == "b");
    let never = named(&l, "never");
    assert!(never.gone && never.seen.is_none());
    assert!(!named(&l, "a").gone);
    Ok(())
}
fn stem(p: &Path) -> String {
    p.file_stem().unwrap().to_string_lossy().into_owned()
}
#[test]
fn searching_and_sorting() {
    let one = |path: &str, at: u64, comment: &str| Found {
        path: path.into(),
        stamp: (at, 1),
        seen: Some(Glance {
            comment: comment.into(),
            ..Glance::default()
        }),
        trouble: String::new(),
        gone: false,
    };
    let mut all = vec![
        one("/music/Live/beta.tcs", 5, "for the Winter show"),
        one("/music/Alpha.tcs", 9, ""),
        one("/music/old/gamma.tcs", 7, "Too slow"),
        one("/music/old/Alpha.tcs", 5, ""),
    ];
    let paths = |all: &[Found]| -> Vec<String> {
        let path = |f: &Found| f.path.to_string_lossy()[7..].to_string();
        all.iter().map(path).collect()
    };
    Order::Date.sort(&mut all);
    let date = [
        "Alpha.tcs",
        "old/gamma.tcs",
        "old/Alpha.tcs",
        "Live/beta.tcs",
    ];
    assert_eq!(paths(&all), date);
    Order::Name.sort(&mut all);
    let name = [
        "Alpha.tcs",
        "old/Alpha.tcs",
        "Live/beta.tcs",
        "old/gamma.tcs",
    ];
    assert_eq!(paths(&all), name);
    let find = |text: &str| -> Vec<String> {
        let w = words(text);
        let fits = all.iter().filter(|f| f.fits(&w)).cloned();
        paths(&fits.collect::<Vec<_>>())
    };
    assert_eq!(find(""), name);
    assert_eq!(find("  ALPHA "), ["Alpha.tcs", "old/Alpha.tcs"]);
    assert_eq!(find("alpha old"), ["old/Alpha.tcs"]);
    assert_eq!(find("winter live"), ["Live/beta.tcs"]);
    assert!(find("alpha winter").is_empty());
}

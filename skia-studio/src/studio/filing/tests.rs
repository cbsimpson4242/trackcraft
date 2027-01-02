// SPDX-License-Identifier: GPL-3.0-or-later
//! Folders and names of new files, in a home that is made up for each test.
use super::{
    super::{commands::Step, control::net::host::allowed, entry},
    *,
};
use crate::session::{sequence_track, Note, Sequence, Voice};
use std::time::Duration;

struct Home {
    a: Studio,
    dir: tempfile::TempDir,
}
impl Home {
    /// A short song with a track of audio and one of notes. `desktop` is the
    /// desktop's file about user folders.
    fn new(desktop: Option<&str>) -> Result<Self> {
        let dir = tempfile::tempdir()?;
        let mut a = Studio::from_session(song()?, "Evening".into());
        a.shelf.root = Some(dir.path().join("Music/TrackCraft"));
        let mut h = Self { a, dir };
        if let Some(text) = desktop {
            fs::create_dir_all(h.at(".config"))?;
            fs::write(h.at(".config/user-dirs.dirs"), text)?;
        }
        h.start();
        Ok(h)
    }
    fn at(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }
    fn start(&mut self) {
        let (config, home) = (self.at(".config"), self.at(""));
        self.a.find_music(Some(&config), Some(&home));
    }
    /// Names in a folder, in order.
    fn names(&self, folder: &str) -> Vec<String> {
        let all = fs::read_dir(self.at(folder)).into_iter().flatten().flatten();
        let mut all: Vec<_> = all.map(|e| saving::short(&e.path())).collect();
        all.sort();
        all
    }
    fn wait(&mut self) -> Result<()> {
        let began = Instant::now();
        while self.a.mastering_busy() || self.a.exchange_pending() || self.a.bounce.is_some() {
            assert!(began.elapsed() < Duration::from_secs(60), "{}", self.a.status);
            std::thread::sleep(Duration::from_millis(2));
            self.a.tick()?;
        }
        Ok(())
    }
    /// Run a command to its end, and give what the export pages list as made.
    fn run(&mut self, id: &str) -> Result<PathBuf> {
        self.a.perform(commands::index(id))?;
        self.done(id)
    }
    fn done(&mut self, id: &str) -> Result<PathBuf> {
        assert!(self.a.desk.ask.is_none(), "{id} asks");
        self.wait()?;
        let made = self.a.newest_made().with_context(|| format!("{id}: {}", self.a.status))?;
        assert!(made.exists(), "{id}: {}", made.display());
        Ok(made)
    }
    fn answer(&mut self, choice: &str) -> Result<()> {
        let q = self.a.desk.ask.as_mut().context("Nothing was asked")?;
        q.at = q.choices.iter().position(|c| *c == choice).context("No such choice")?;
        self.a.ask_step(Step::Accept)
    }
}
fn song() -> Result<Session> {
    let mut seq = Sequence::new(120, 1);
    seq.notes = vec![Note {
        tick: 0,
        key: 48,
        len: 200,
        velocity: 90,
        expression: Default::default(),
        ops: Default::default(),
    }];
    let keys = sequence_track("Keys".into(), seq, Voice::Saw, 0, &[])?;
    let tone = session::create("Lead".into(), |w| {
        for i in 0..9_600 {
            let x = (i % 100) as f32 * 0.004;
            w.write_sample(x)?;
            w.write_sample(-x)?;
        }
        Ok(())
    })?;
    Ok(Session {
        tracks: vec![tone, keys],
        master: 1.,
        ..Session::default()
    })
}
const MUSIC: &str = "XDG_MUSIC_DIR=\"$HOME/Tunes\"\n";

#[test]
fn the_desktops_file_is_read_as_it_is_written() {
    use std::os::unix::ffi::OsStringExt;
    let home = Path::new("/home-folder");
    let of = |text: &[u8]| music_of(text, home);
    let some = |p: &str| Some(PathBuf::from(p));
    for (text, want) in [
        ("XDG_MUSIC_DIR=\"$HOME/Music\"", some("/home-folder/Music")),
        ("# XDG_MUSIC_DIR=\"$HOME/No\"\nXDG_MUSIC_DIR=\"$HOME/Musik\"\n", some("/home-folder/Musik")),
        ("  XDG_MUSIC_DIR = \"/big disk/Sound\"  ", some("/big disk/Sound")),
        ("XDG_MUSIC_DIR=\"$HOME/A \\\"b\\\" \\$c \\\\d\"", some("/home-folder/A \"b\" $c \\d")),
        ("XDG_MUSIC_DIR=\"$HOME/Über/音楽\"", some("/home-folder/Über/音楽")),
        ("XDG_MUSIC_DIR=\"$HOME//Twice\"", some("/home-folder/Twice")),
        ("XDG_MUSIC_DIR=\"/a\"\nXDG_MUSIC_DIR=\"/b\"", some("/b")),
        // The home folder itself stands for none.
        ("XDG_MUSIC_DIR=\"$HOME/\"", None),
        ("XDG_MUSIC_DIR=\"$HOME\"", None),
        ("XDG_MUSIC_DIR=\"/home-folder/\"", None),
        ("XDG_MUSIC_DIR=\"Music\"", None),
        ("XDG_MUSIC_DIR=\"$HOMEWARD/x\"", None),
        ("XDG_MUSIC_DIR=\"/not closed", None),
        ("XDG_MUSIC_DIR=/plain", None),
        ("XDG_MUSIC_DIR_2=\"/other\"", None),
        ("XDG_PICTURES_DIR=\"$HOME/Pictures\"", None),
        ("", None),
    ] {
        assert_eq!(of(text.as_bytes()), want, "{text}");
    }
    let odd = PathBuf::from(std::ffi::OsString::from_vec(b"/home-folder/\xff\xfe".to_vec()));
    assert_eq!(of(b"XDG_MUSIC_DIR=\"$HOME/\xff\xfe\""), Some(odd));
}

#[test]
fn files_start_in_the_music_folder_and_old_ones_stay_where_they_were() -> Result<()> {
    // Somebody new, whose desktop has a folder for music.
    let mut h = Home::new(Some(MUSIC))?;
    for sort in Sort::ALL {
        assert_eq!(h.a.folder_for(sort)?, h.at("Tunes"), "{sort:?}");
    }
    h.run("file.export")?;
    assert_eq!(h.names("Tunes"), ["Evening 01.wav"]);
    assert!(h.a.status.contains("/Tunes/Evening 01.wav"), "{}", h.a.status);
    // Without the file, or with one that says nothing, as it ever was.
    for text in [None, Some("XDG_MUSIC_DIR=\"$HOME\"\n"), Some("XDG_MUSIC_DIR=\"/no/such/disk\"\n")] {
        let h = Home::new(text)?;
        assert_eq!(h.a.folder_for(Sort::Songs)?, h.at("Music/TrackCraft/Skia"), "{text:?}");
        assert_eq!(h.a.folder_for(Sort::Bounces)?, h.at("Music/TrackCraft/Bounces"));
    }
    // Whoever has exports in the old folder keeps it, and only that one. Saved
    // projects alone are no exports.
    for (file, old) in [("Skia/Mix.wav", true), ("Skia/song.tcs", false), ("Bounces/x.flac", false)] {
        let mut h = Home::new(None)?;
        let file = h.at("Music/TrackCraft").join(file);
        fs::create_dir_all(file.parent().context("no folder")?)?;
        fs::write(&file, b"x")?;
        fs::create_dir_all(h.at(".config"))?;
        fs::write(h.at(".config/user-dirs.dirs"), MUSIC)?;
        h.a.shelf.settings.targets = Folders::default();
        h.start();
        let songs = if old { "Music/TrackCraft/Skia" } else { "Tunes" };
        for sort in [Sort::Songs, Sort::Stems, Sort::Exchange, Sort::Midi] {
            assert_eq!(h.a.folder_for(sort)?, h.at(songs), "{file:?}");
        }
        let bounces = h.a.folder_for(Sort::Bounces)?;
        assert_eq!(bounces.ends_with("Bounces"), file.ends_with("Bounces/x.flac"));
        // That is decided once. It is no choice of theirs, so one goes first.
        fs::remove_file(&file)?;
        h.start();
        assert_eq!(h.a.folder_for(Sort::Songs)?, h.at(songs));
        fs::create_dir(h.at("Own"))?;
        h.a.folder_typed(None, &h.at("Own").display().to_string())?;
        assert!(Sort::ALL.iter().all(|s| h.a.folder_for(*s).is_ok_and(|d| d == h.at("Own"))));
    }
    Ok(())
}

#[test]
fn every_kind_of_file_lands_where_it_was_told_to() -> Result<()> {
    let mut h = Home::new(Some(MUSIC))?;
    let all = [
        ("file.export", Sort::Songs, "Evening 01.wav"),
        ("file.export-click", Sort::Songs, "Evening 01.click.wav"),
        ("file.export-types", Sort::Stems, "Evening 01.types"),
        ("file.export-parts", Sort::Stems, "Evening 01.parts"),
        ("file.export-dawproject", Sort::Exchange, "Evening 01.dawproject"),
        ("file.export-folder", Sort::Exchange, "Evening 01.project"),
        ("file.export-clips", Sort::Exchange, "Evening Keys 01.clips"),
        ("file.export-midi", Sort::Midi, "Evening 01.mid"),
        ("clips.export-track", Sort::Midi, "Evening Keys 01.mid"),
        ("clips.export", Sort::Midi, "Evening Keys 01.clips"),
        ("bounce.files", Sort::Bounces, "Evening Keys 1.wav"),
        ("help.write-keys", Sort::Exchange, "Shortcuts 1.md"),
    ];
    let known = commands::registry();
    for round in 0..3 {
        for sort in Sort::ALL {
            let dir = h.at(&format!("{round}/{}", if round == 1 { "all" } else { sort.id() }));
            fs::create_dir_all(&dir)?;
            match round {
                0 => {}
                1 => h.a.folder_set(None, Some(dir))?,
                _ => h.a.folder_set(Some(sort), Some(dir))?,
            }
        }
        for (id, sort, name) in all {
            assert!(known.find(id).is_some(), "{id}");
            h.a.now.track = 1;
            h.a.pick_clips(vec![(1, 0)]);
            let made = h.run(id)?;
            let want = match round {
                0 => h.at("Tunes"),
                1 => h.at("1/all"),
                _ => h.at("2").join(sort.id()),
            };
            // The clips as audio are in there already, unless each has its own.
            let name = match id == "clips.export" && round < 2 {
                true => "Evening Keys 02.clips",
                false => name,
            };
            assert!(made.starts_with(want.join(name)), "{round} {id}: {}", made.display());
            assert!(h.a.status.contains(name) || sort == Sort::Bounces, "{id}: {}", h.a.status);
        }
    }
    // The notes of the open clip, by the button of the notes page.
    h.a.midi_tool(15, 1)?;
    assert_eq!(h.done("notes")?, h.at("2/midi/Evening Keys 02.mid"));
    // The choice that was made last counts: one for all takes the others away.
    h.a.folder_set(None, None)?;
    assert!(Sort::ALL.iter().all(|s| h.a.folder_for(*s).is_ok_and(|d| d == h.at("Tunes"))));
    // They come back with the next start, and a file of before has none.
    h.a.folder_set(Some(Sort::Midi), Some(h.at("2/midi")))?;
    let text = serde_json::to_string(&h.a.shelf.settings.targets)?;
    assert_eq!(serde_json::from_str::<Folders>(&text)?, h.a.shelf.settings.targets);
    assert_eq!(serde_json::from_str::<Folders>("{}")?, Folders::default());
    Ok(())
}

#[test]
fn nothing_is_written_over_without_a_question() -> Result<()> {
    let mut h = Home::new(Some(MUSIC))?;
    h.a.shelf.settings.export.files = "{project}".into();
    h.run("file.export")?;
    let file = h.at("Tunes/Evening.wav");
    fs::write(&file, b"precious")?;
    // Cancel, by the answer and by Escape.
    for escape in [false, true] {
        h.a.perform(commands::index("file.export"))?;
        let q = h.a.desk.ask.as_ref().context("Nothing was asked")?;
        assert_eq!((q.title.as_str(), q.at), ("Evening.wav is there already", 1));
        assert!(!h.a.mastering_busy());
        match escape {
            true => h.a.ask_step(Step::Close)?,
            false => h.answer("Cancel")?,
        }
        assert_eq!(h.names("Tunes"), ["Evening.wav"]);
        assert!(h.a.shelf.filing.again.is_none() && h.a.shelf.filing.answer.is_none());
    }
    h.a.perform(commands::index("file.export"))?;
    h.answer("Add a number")?;
    assert_eq!(h.done("number")?, h.at("Tunes/Evening 2.wav"));
    assert_eq!(fs::read(&file)?, b"precious");
    // Each time anew: no answer stays behind.
    h.a.perform(commands::index("file.export"))?;
    h.answer("Replace")?;
    assert_eq!(fs::read(&file)?, b"precious", "only once the new one is whole");
    assert_eq!(h.done("replace")?, file);
    assert!(fs::read(&file)?.starts_with(b"RIFF"));
    assert_eq!(h.names("Tunes"), ["Evening 2.wav", "Evening.wav"]);
    // One that is cancelled leaves the old file as it was.
    fs::write(&file, b"precious")?;
    h.a.perform(commands::index("file.export"))?;
    h.answer("Replace")?;
    h.a.mastering_tool(3, 1)?;
    h.wait()?;
    if h.a.status.starts_with("Cancelled") {
        assert_eq!(fs::read(&file)?, b"precious");
        assert_eq!(h.names("Tunes").len(), 2);
    }
    // Somebody else writes there meanwhile, so theirs is not the one meant.
    fs::write(&file, b"precious")?;
    h.a.perform(commands::index("file.export"))?;
    h.answer("Replace")?;
    fs::write(&file, b"of somebody else")?;
    let made = h.done("meanwhile")?;
    assert_eq!(made, h.at("Tunes/Evening 3.wav"));
    assert!(h.a.status.contains("changed meanwhile"), "{}", h.a.status);
    assert_eq!(fs::read(&file)?, b"of somebody else");
    // A folder is never replaced, as it may hold more than the program knows.
    h.a.stems()?;
    h.done("stems")?;
    fs::write(h.at("Tunes/Evening.stems/notes.txt"), b"mine")?;
    h.a.stems()?;
    let q = h.a.desk.ask.as_ref().context("Nothing was asked")?;
    assert_eq!(q.choices, ["Add a number", "Cancel"]);
    h.answer("Add a number")?;
    h.done("stems")?;
    assert!(h.at("Tunes/Evening 2.stems").is_dir());
    assert_eq!(fs::read(h.at("Tunes/Evening.stems/notes.txt"))?, b"mine");
    // The other writers go the same way.
    for (id, name) in [
        ("file.export-dawproject", "Evening.dawproject"),
        ("file.export-midi", "Evening.mid"),
        ("file.export-click", "Evening.click.wav"),
    ] {
        fs::write(h.at("Tunes").join(name), b"precious")?;
        h.a.perform(commands::index(id))?;
        h.answer("Add a number")?;
        h.done(id)?;
        assert_eq!(fs::read(h.at("Tunes").join(name))?, b"precious", "{id}");
        h.a.perform(commands::index(id))?;
        h.answer("Replace")?;
        assert_eq!(h.done(id)?, h.at("Tunes").join(name));
        assert_ne!(fs::read(h.at("Tunes").join(name))?, b"precious", "{id}");
    }
    // Bounces get a number by themselves.
    fs::write(h.at("Tunes/Evening.wav"), b"precious")?;
    h.a.pick_clips(vec![(0, 0)]);
    h.run("bounce.files")?;
    assert_eq!(fs::read(&file)?, b"precious");
    Ok(())
}

#[test]
fn names_with_every_field_and_odd_signs() -> Result<()> {
    let mut h = Home::new(Some(MUSIC))?;
    h.a.title = "Even/ing: one".into();
    h.a.now.track = 1;
    let date = h.a.project_facts().date;
    let set = |h: &mut Home, text: &str| h.a.shelf.settings.export.files = text.into();
    set(&mut h, "{project} {track} {date} {take} ({depth}, {rate})");
    let name = saving::short(&h.run("file.export")?);
    assert_eq!(name, format!("Even_ing_ one {date} 01 (24-bit, 48 kHz).wav"));
    assert!(h.a.status.contains("disks do not take all of it"), "{}", h.a.status);
    // There is no depth in notes, and the track says which.
    let name = saving::short(&h.run("clips.export-track")?);
    assert_eq!(name, format!("Even_ing_ one Keys {date} 01.mid"));
    h.a.pick_clips(vec![(1, 0)]);
    let name = saving::short(&h.run("bounce.files")?);
    assert_eq!(name, format!("Even_ing_ one Keys {date} 01 (24-bit, 48 kHz).wav"));
    // Nothing to mend, nothing to say.
    h.a.title = "Evening".into();
    h.run("file.export")?;
    assert!(!h.a.status.contains("disks"), "{}", h.a.status);
    // Two tracks with one name for both get a number each.
    set(&mut h, "{project}");
    h.a.pick_clips(vec![(0, 0), (1, 0)]);
    h.run("bounce.files")?;
    let all = h.names("Tunes");
    assert!(all.contains(&"Evening.wav".into()) && all.contains(&"Evening 2.wav".into()), "{all:?}");
    Ok(())
}

#[test]
fn a_folder_is_chosen_by_keys() -> Result<()> {
    let mut h = Home::new(Some(MUSIC))?;
    fs::create_dir_all(h.at("Tunes/Mixes/Old"))?;
    fs::create_dir_all(h.at("Tunes/.hidden"))?;
    let rows = |h: &Home| -> Vec<String> {
        let p = h.a.desk.palette.as_ref().expect("the list is open");
        p.rows.iter().map(|r| r.name.clone()).collect()
    };
    let pick = |h: &mut Home, name: &str| -> Result<()> {
        let at = rows(h).iter().position(|r| r == name).with_context(|| format!("no {name}"))?;
        h.a.desk.palette.as_mut().context("no list")?.at = at;
        h.a.overlay_step(Step::Accept)
    };
    h.a.perform(commands::index("file.folder-stems"))?;
    let first = ["Use this folder", "Go up", "Type a path", "Back to usual"];
    assert_eq!(rows(&h), [&first[..], &["Mixes"]].concat());
    pick(&mut h, "Mixes")?;
    assert_eq!(rows(&h)[4..], ["Old"]);
    pick(&mut h, "Old")?;
    pick(&mut h, "Go up")?;
    pick(&mut h, "Use this folder")?;
    assert!(h.a.desk.palette.is_none());
    assert_eq!(h.a.folder_for(Sort::Stems)?, h.at("Tunes/Mixes"));
    assert_eq!(h.a.folder_for(Sort::Songs)?, h.at("Tunes"));
    // It opens there again, and lets go of it.
    h.a.perform(commands::index("file.folder-stems"))?;
    assert_eq!(rows(&h)[4..], ["Old"]);
    pick(&mut h, "Back to usual")?;
    assert_eq!(h.a.folder_for(Sort::Stems)?, h.at("Tunes"));
    // By its path.
    h.a.perform(commands::index("file.folder"))?;
    pick(&mut h, "Type a path")?;
    assert_eq!(h.a.desk.entry.as_ref().map(|e| e.what.clone()), Some(entry::What::FolderFor(None)));
    h.a.desk.entry = None;
    let typed = |h: &mut Home, name: &str| {
        let text = h.at(name).display().to_string();
        h.a.folder_typed(None, &text)
    };
    fs::create_dir(h.at("Tunes/New"))?;
    typed(&mut h, "Tunes/New")?;
    assert!(h.a.folder_for(Sort::Midi)?.ends_with("Tunes/New"));
    for (bad, why) in [
        ("here", "full path"),
        ("/no/such/folder", "There is no folder"),
        ("/proc", "No file can be written"),
    ] {
        let e = h.a.folder_typed(None, bad).unwrap_err();
        assert!(format!("{e:#}").contains(why), "{bad}: {e:#}");
        assert!(h.a.folder_for(Sort::Midi)?.ends_with("Tunes/New"));
    }
    // One that is gone is said, and nothing goes anywhere else.
    fs::remove_dir(h.at("Tunes/New"))?;
    let e = h.a.perform(commands::index("file.export")).unwrap_err().to_string();
    assert!(e.contains("is not there any more"), "{e}");
    Ok(())
}

#[test]
fn nobody_on_the_network_chooses_or_writes_files() {
    let all = &commands::registry().list;
    let of = |c: &&commands::Command| c.id.starts_with("file.");
    let all: Vec<_> = all.iter().filter(of).collect();
    let mine = all.iter().filter(|c| c.id.starts_with("file.folder")).count();
    assert_eq!(mine, 1 + Sort::ALL.len());
    for c in all {
        assert!(!allowed(&c.id), "{}", c.id);
    }
}

#[test]
fn long_paths_lose_their_middle() {
    assert_eq!(middle("short", 9), "short");
    let long = "/path/to/a/very/long/folder/Mixes";
    for most in 5..40 {
        let m = middle(long, most);
        assert!(m.chars().count() <= most, "{m}");
        if most < long.len() {
            assert!(m.starts_with('/') && m.contains('…') && m.ends_with('s'), "{m}");
        }
    }
    assert!(middle("ünïcödé/音楽/音楽", 8).ends_with("音楽"));
}

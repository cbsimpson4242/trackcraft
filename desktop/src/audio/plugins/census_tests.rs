// SPDX-License-Identifier: GPL-3.0-or-later
//! The search for plugins, among files that crash, hang, refuse or are no plugin
//! at all.
use super::{
    census::{Census, Entry, Kind, Look},
    guest_tests::with_views,
    tests::{compile_with, setup},
    *,
};
use std::{cell::RefCell, collections::BTreeMap};

/// Folders to look into, with a list of all that is opened there.
struct Shop {
    dir: tempfile::TempDir,
    folder: PathBuf,
    /// How much of each list has been read.
    read: RefCell<BTreeMap<String, usize>>,
}
impl Shop {
    fn new() -> Result<Self> {
        let dir = setup();
        let folder = fs::canonicalize(dir.path())?.join("plugins");
        fs::create_dir_all(&folder)?;
        Census::add_folder(&folder)?;
        Ok(Self {
            dir,
            folder,
            read: RefCell::default(),
        })
    }
    fn agreed() -> Result<Self> {
        let new = Self::new()?;
        Census::change(|c| {
            c.agreed = true;
            Ok(())
        })?;
        Ok(new)
    }
    fn stock(&self, name: &str, source: &str, flag: &str) -> PathBuf {
        let path = compile_with(&self.folder, source, name, flag);
        fs::write(self.folder.join(format!("{name}.log")), "").unwrap();
        self.read.borrow_mut().remove(name);
        path
    }
    /// What was opened since the last time. The list itself is left alone: a
    /// plugin may write to it at this very moment, and to empty it after it was
    /// read would take away a line that nobody has seen.
    fn opened(&self, name: &str) -> Vec<String> {
        let path = self.folder.join(format!("{name}.log"));
        let text = fs::read_to_string(path).unwrap();
        let mut read = self.read.borrow_mut();
        let from = read.insert(name.into(), text.len()).unwrap_or(0);
        text[from..].lines().map(String::from).collect()
    }
}
fn done(again: Option<&Path>) -> Result<Census> {
    let look = Look::start(again.map(Into::into))?;
    let end = Instant::now() + Duration::from_secs(120);
    while !look.is_over() {
        assert!(Instant::now() < end, "{:?}", look.progress());
        thread::sleep(Duration::from_millis(5));
    }
    let (done, all) = look.progress();
    assert_eq!(done, all);
    look.end()
}
fn of<'a>(c: &'a Census, path: &Path) -> &'a Entry {
    c.files
        .iter()
        .find(|f| f.path() == path)
        .expect("not there")
}

/// Everything that can be used is listed with its maker and kind. What crashes
/// or hangs is blocked with the reason and takes nothing else along.
#[test]
fn a_search_blocks_what_crashes_or_hangs() -> Result<()> {
    let shop = Shop::agreed()?;
    let mixed = shop.stock("Mixed.clap", "census_clap.c", "-DPLAIN");
    let dead = shop.stock("Dead file.clap", "census_clap.c", "-DDEAD");
    let stuck = shop.stock("Stuck file.vst3", "census_vst3.c", "-DSTUCK");
    let crash = shop.stock("Crash file.vst3", "census_vst3.c", "-DPLAIN");
    let text = shop.folder.join("Text.clap");
    fs::write(&text, "no plugin")?;
    let c = done(None)?;
    assert_eq!(c.files.len(), 5);

    let names: Vec<_> = of(&c, &mixed)
        .found
        .iter()
        .map(|f| f.name.clone())
        .collect();
    assert_eq!(names, ["Good", "Dead", "Stuck", "Shy"]);
    let [good, broken, late, shy] = &of(&c, &mixed).found[..] else {
        panic!("{c:?}");
    };
    assert_eq!((&*good.maker, good.kind), ("Honest works", Kind::Effect));
    assert!(good.problem.is_empty() && !good.blocked && !good.editor);
    assert!(
        broken.blocked && broken.problem.contains("crashed"),
        "{broken:?}"
    );
    assert!(late.blocked && late.problem.contains("in time"), "{late:?}");
    // One that says no is no danger.
    assert!(!shy.blocked && !shy.problem.is_empty(), "{shy:?}");
    for (path, why) in [(&dead, "crashed"), (&crash, "crashed"), (&stuck, "in time")] {
        let all = &of(&c, path).found;
        assert_eq!((all.len(), &*all[0].id), (1, ""), "{all:?}");
        assert!(all[0].blocked && all[0].problem.contains(why), "{all:?}");
    }
    assert_eq!(of(&c, &dead).found[0].name, "Dead file");
    let no = &of(&c, &text).found[0];
    assert!(!no.blocked && !no.problem.is_empty(), "{no:?}");
    let usable: Vec<_> = c.usable().map(|x| (x.0.format(), &*x.1.name)).collect();
    assert_eq!(usable, [("CLAP", "Good")]);
    assert_eq!(c.troubled().count(), 7);
    // Nothing has been approved by being looked at.
    assert!(approvals()?.is_empty());

    // Nothing is run again as long as its file is the same.
    assert_eq!(shop.opened("Mixed.clap").len(), 1 + 4 * 2);
    let start = Instant::now();
    assert_eq!(done(None)?, c);
    assert!(start.elapsed() < OPEN_TIMEOUT);
    assert_eq!(shop.opened("Mixed.clap"), [""; 0]);
    // Another try runs that file alone, whatever became of it.
    assert_eq!(done(Some(&dead))?.files.len(), 5);
    assert_eq!(shop.opened("Dead file.clap").len(), 2);
    assert_eq!(shop.opened("Mixed.clap"), [""; 0]);
    // A new version is looked at by itself, and works now.
    let new = shop.stock("Dead file.clap", "census_clap.c", "-DPLAIN");
    let c = done(None)?;
    assert_eq!(of(&c, &new).found.len(), 4);
    assert_eq!(shop.opened("Mixed.clap"), [""; 0]);
    // What is gone is forgotten.
    fs::remove_file(&mixed)?;
    assert!(done(None)?.files.iter().all(|f| f.path() != mixed));
    Ok(())
}

/// Kinds and windows of the plugins, and the folders that somebody adds.
#[test]
fn a_search_knows_kinds_and_windows() -> Result<()> {
    let shop = Shop::agreed()?;
    let (clap, vst3) = with_views();
    let folder = clap.parent().context("no folder")?;
    let c = Census::add_folder(folder)?;
    assert_eq!(c.folders, [shop.folder.clone(), folder.into()]);
    assert!(Census::add_folder(folder).is_err());
    assert!(Census::add_folder(&shop.dir.path().join("none")).is_err());
    let c = done(None)?;
    let find = |path: &Path, name: &str| {
        let all = &of(&c, path).found;
        let found = all.iter().find(|f| f.name == name);
        let found = found.unwrap_or_else(|| panic!("no {name} in {all:?}"));
        assert_eq!(found.problem, "");
        (found.kind, found.editor)
    };
    assert_eq!(find(&clap, "Purpose"), (Kind::Effect, true));
    assert_eq!(find(&clap, "Kit"), (Kind::Instrument, false));
    // This format only shows by making one whether there is a window.
    assert_eq!(find(&vst3, "Place"), (Kind::Effect, true));
    assert_eq!(find(&vst3, "Asks"), (Kind::Effect, false));
    // The old way to find files knows them as well.
    let files = candidates()?;
    assert!(files.contains(&clap) && files.contains(&vst3));
    // One of them is approved because somebody chose it, and only that one.
    let id = &of(&c, &clap).found.iter().find(|f| f.name == "Kit");
    let all = Plugin::approve_one(&clap, &id.context("gone")?.id)?;
    assert_eq!((all.len(), &*all[0].name()), (1, "Kit"));
    let c = Census::remove_folder(folder)?;
    assert!(c.files.is_empty() && c.folders.len() == 1);
    Ok(())
}

/// Nothing is run unless the user has agreed, and a search can be given up in
/// the middle of a plugin that hangs, which is not held against it.
#[test]
fn a_search_asks_first_and_ends_at_once() -> Result<()> {
    let shop = Shop::new()?;
    shop.stock("Stuck file.clap", "census_clap.c", "-DSTUCK");
    assert!(Look::start(None).is_err());
    assert_eq!(shop.opened("Stuck file.clap"), [""; 0]);
    Census::change(|c| {
        c.agreed = true;
        Ok(())
    })?;
    let look = Look::start(None)?;
    let end = Instant::now() + Duration::from_secs(20);
    while shop.opened("Stuck file.clap").is_empty() {
        assert!(Instant::now() < end);
        thread::sleep(Duration::from_millis(2));
    }
    let start = crate::audio::pace::Watch::start();
    drop(look);
    let took = start.elapsed();
    assert!(took < Duration::from_secs(2), "{took:?}");
    assert!(Census::load().files.is_empty());
    // A damaged list is as good as none, and is written anew.
    fs::write(config()?.join("plugin-census.json"), "{")?;
    assert_eq!(Census::load(), Census::default());
    Ok(())
}

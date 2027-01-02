// SPDX-License-Identifier: GPL-3.0-or-later
//! The browser as a person uses it: by keys and pointer, on frames that were
//! drawn, with a library in a folder of the test's own.
use super::{super::shell_tests::*, slots::Shelf, *};
use crate::{
    audio::{
        automation::Owner,
        instruments, modulation,
        sound::{self, presets, Module},
    },
    workspace,
};
use session::{hosted, preset::rack::Which};

#[path = "tests/clips.rs"]
mod clips;
#[path = "tests/nested.rs"]
mod nested;
#[path = "tests/parade.rs"]
mod parade;
#[path = "tests/words.rs"]
mod words;
#[path = "tests/tempo.rs"]
mod tempo;
#[path = "tests/whole.rs"]
mod whole;

/// One with settings of the factory.
const REVERB: sound::Kind = sound::Kind::ReverbPlus;

/// A project beside a library in `dir`. Nothing outside of it is read.
fn open(dir: &Path) -> Result<Studio> {
    let mut a = Studio::new(None)?;
    begin(&mut a, dir);
    Ok(a)
}
pub(in crate::studio) fn begin(a: &mut Studio, dir: &Path) {
    a.open_browser(
        Some(dir.join("config")),
        Some(dir.join("data")),
        Some(dir.join("cache")),
        Some(dir.join("old")),
    );
    // What is installed here is no part of a test.
    a.browser.plugins = false;
    a.prefs.set.browser.hear = false;
    a.browser_moved();
}
fn library(dir: &Path) -> PathBuf {
    dir.join("data/trackcraft/library")
}
fn until(a: &mut Studio, what: &str, ok: impl Fn(&Studio) -> bool) -> Result<()> {
    let begun = Instant::now();
    loop {
        a.tick()?;
        if ok(a) {
            return Ok(());
        }
        assert!(
            begun.elapsed() < Duration::from_secs(60),
            "never {what}: {}",
            a.status
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}
/// The last question is answered and everything asked for has been done.
pub(in crate::studio) fn settle(a: &mut Studio) -> Result<()> {
    until(a, "at rest", |a| {
        let b = &a.browser;
        // First whether the library went through all orders. The answers after
        // that are those of the list that came out of it.
        let here = b.library.as_ref().is_none_or(|l| l.caught_up() && !l.catalogue().busy);
        let asked = b.shown.is_none() || b.found.as_ref().is_some_and(|f| f.number == b.asked);
        let seen = b.shown.is_none() || b.library.as_ref().is_none_or(|l| l.number() == b.listed);
        here && asked && seen && !b.active() && b.settled.is_none()
    })
}
/// The library knows of everything that was changed in it.
pub(in crate::studio) fn library_read(a: &Studio) {
    if let Some(l) = &a.browser.library {
        crate::audio::tests::wait("the library", || l.caught_up() && !l.catalogue().busy);
    }
}
/// The program as it is before the library was read.
pub(in crate::studio) fn without_library(a: &mut Studio) -> impl FnOnce(&mut Studio) {
    let library = a.browser.library.take();
    |a| a.browser.library = library
}
/// Find something by typing, as the first result.
pub(in crate::studio) fn search(a: &mut Studio, text: &str) -> Result<()> {
    key(a, "Ctrl+Backspace")?;
    a.type_text(text)?;
    settle(a)
}
fn first(a: &Studio) -> String {
    a.browser
        .item()
        .map_or(String::new(), |i| i.about.name.clone())
}
/// A project as it would be saved, bit for bit.
fn whole(s: &Session) -> Result<Vec<u8>> {
    let dir = tempfile::tempdir()?;
    let p = dir.path().join("a.tcs");
    s.save(&p, false)?;
    Ok(std::fs::read(p)?)
}
#[track_caller]
fn same(a: &Session, b: &Session, what: &str) {
    assert!(
        whole(a).unwrap() == whole(b).unwrap(),
        "another project: {what}"
    );
}
/// The sound page of the first track, with one device on it.
fn device(a: &mut Studio, kind: sound::Kind) -> Result<u16> {
    a.now.track = 0;
    let p = &mut a.now.session.tracks[0].lane.sound;
    *p = Default::default();
    p.enabled = true;
    p.insert(None, Module::new(kind))?;
    let id = p.modules[0].id;
    a.action(Tab(Tab::Tools(6)))?;
    a.refresh_tools(740.);
    Ok(id)
}
fn params(a: &Studio) -> Vec<f32> {
    a.now.session.tracks[0].lane.sound.modules[0].params.clone()
}

#[test]
fn a_device_is_found_tried_and_put_back_with_keys_alone() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path())?;
    let id = device(&mut a, REVERB)?;
    a.now.session.tracks[0].lane.sound.modules[0].params[0] = 0.123;
    let before = a.now.session.clone();
    key(&mut a, "Ctrl+Shift+J")?;
    assert!(a.browser_over() && a.typing());
    settle(&mut a)?;
    let b = &a.browser;
    assert!(b.count() > 1, "factory settings of devices");
    for k in 0..b.count() {
        let i = b.found.as_ref().unwrap().item(k).unwrap();
        let sort = i.sort().unwrap();
        assert!(
            matches!(sort, Kind::Device | Kind::Chain | Kind::Plugin),
            "{}",
            i.id
        );
    }
    // Filters by device, with the keys: over to that column, and down.
    let names: Vec<_> = presets::list(REVERB).iter().map(|p| p.0).collect();
    let device = Facet::ALL
        .iter()
        .position(|f| f.name() == "Device")
        .unwrap();
    key(&mut a, "Tab")?;
    while a.browser.focus != device {
        let way = if a.browser.focus < device {
            "Right"
        } else {
            "Left"
        };
        key(&mut a, way)?;
    }
    let title = REVERB.name();
    let at = a.browser.column(device).iter().position(|v| v.0 == title);
    for _ in 0..at.context("The device is a filter")? {
        key(&mut a, "Down")?;
    }
    key(&mut a, "Enter")?;
    settle(&mut a)?;
    key(&mut a, "Tab")?;
    assert_eq!(a.browser.focus, RESULTS);
    assert!(a.browser.count() >= names.len());
    // Each one is in the track as soon as it is chosen.
    // Chains that have the device somewhere in them are found as well, and they
    // put others beside it.
    let mut heard = vec![];
    while heard.len() < 3 {
        key(&mut a, "Down")?;
        settle(&mut a)?;
        assert!(a.trial_on(), "{}", a.status);
        if a.browser.item().and_then(|i| i.sort()) == Some(Kind::Chain) {
            continue;
        }
        let m = &a.now.session.tracks[0].lane.sound.modules[0];
        assert_eq!((m.id, m.kind), (id, REVERB));
        heard.push(params(&a));
        assert_eq!(steps(&a), 0, "trying is no step");
        same(a.truth(), &before, "a save would write the old one");
    }
    assert!(heard[0] != heard[1] && heard[1] != heard[2]);
    key(&mut a, "Esc")?;
    assert!(!a.browser_over());
    same(&a.now.session, &before, "changed");
    // The same again, and this time it stays.
    key(&mut a, "Ctrl+Shift+J")?;
    settle(&mut a)?;
    search(&mut a, names[1])?;
    key(&mut a, "Down")?;
    key(&mut a, "Up")?;
    settle(&mut a)?;
    let tried = a.now.session.clone();
    key(&mut a, "Enter")?;
    settle(&mut a)?;
    assert!(!a.browser_over() && !a.trial_on());
    assert_eq!(
        a.now.session.tracks[0].lane.sound,
        tried.tracks[0].lane.sound
    );
    assert_eq!(steps(&a), 1);
    key(&mut a, "Ctrl+Z")?;
    same(&a.now.session, &before, "changed");
    Ok(())
}
#[test]
fn hearing_a_result_changes_nothing_and_is_in_no_export() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path())?;
    let (before, mix) = (a.now.session.clone(), render(&a.now.session)?);
    a.browser_panel()?;
    for name in ["Echo", "Drum machine", "Arpeggiator"] {
        search(&mut a, name)?;
        key(&mut a, "Ctrl+Space")?;
        settle(&mut a)?;
        same(&a.now.session, &before, "changed");
        assert_eq!(steps(&a), 0);
        let own = render(&a.now.session)?;
        assert_eq!(own, mix, "an export knows nothing of {name}");
    }
    // Its level is one of its own.
    key(&mut a, "Alt+Down")?;
    assert_eq!(a.prefs.set.browser.level, 75);
    assert_eq!(render(&a.now.session)?, mix);
    same(&a.now.session, &before, "changed");
    Ok(())
}
#[test]
fn a_device_is_saved_described_found_and_used_on_another_track() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path())?;
    a.prefs.set.browser.creator = "Somebody".into();
    device(&mut a, sound::Kind::Echo)?;
    a.now.session.tracks[0].lane.sound.modules[0].params[0] = 0.4321;
    let saved = params(&a);
    key(&mut a, "Ctrl+Shift+K")?;
    assert!(a.browser_over(), "{}", a.status);
    let form = a.browser.form.as_ref().unwrap();
    assert_eq!(form.field("Creator"), "Somebody");
    // Typing takes the place of what was suggested.
    a.type_text("Hall of mirrors")?;
    keys(&mut a, "Tab Right Tab")?;
    a.type_text("wet, long")?;
    keys(&mut a, "Tab Tab Tab Right Right Enter")?;
    settle(&mut a)?;
    let file = library(dir.path()).join("Sound device/Hall of mirrors.tcpreset");
    let about = preset::peek(&file).ok().context("Not written")?.about;
    assert_eq!(about.tags, ["wet", "long"]);
    assert_eq!((about.rating, about.creator.as_str()), (2, "Somebody"));
    assert!(!about.category.is_empty());
    // It is there without another look at the disk by hand.
    a.browser_panel()?;
    search(&mut a, "mirrors wet")?;
    assert_eq!(
        (a.browser.count(), first(&a).as_str()),
        (1, "Hall of mirrors")
    );
    // On another track, at once and as one step.
    a.now.track = 1;
    let devices = a.now.session.tracks[1].lane.sound.modules.len();
    key(&mut a, "Enter")?;
    settle(&mut a)?;
    let modules = &a.now.session.tracks[1].lane.sound.modules;
    assert_eq!(modules.len(), devices + 1);
    assert_eq!(modules.last().unwrap().params, saved);
    assert_eq!(steps(&a), 1);
    let item = a.browser.item().unwrap().clone();
    assert_eq!(a.browser.book.marks[&item.id].uses, 1);
    // The same name asks before it replaces.
    a.now.track = 0;
    a.browser_close()?;
    a.device_save(false)?;
    a.type_text("Hall of mirrors")?;
    key(&mut a, "Enter")?;
    assert!(a.browser.form.is_some(), "asked first");
    key(&mut a, "Enter")?;
    settle(&mut a)?;
    assert!(a.browser.form.is_none());
    Ok(())
}
#[test]
fn many_presets_get_words_together_and_collections_hold_them() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path())?;
    let own = library(dir.path());
    for (n, kind) in [sound::Kind::Echo, REVERB, sound::Kind::Gate]
        .into_iter()
        .enumerate()
    {
        let mut about = About::named(&format!("Mine {n}"));
        about.tags = vec!["old".into()];
        let rack = session::library::factory::Thing::Module(kind, None).content()?;
        let path = keep::path_for(&own, rack.kind(), &about.name);
        keep::write(&path, about, &rack, false)?;
    }
    a.browser.library.as_ref().unwrap().again();
    a.browser_panel()?;
    until(&mut a, "found", |a| {
        a.browser
            .catalogue()
            .items
            .iter()
            .filter(|i| i.about.name.starts_with("Mine"))
            .count()
            == 3
    })?;
    search(&mut a, "mine")?;
    assert_eq!(a.browser.count(), 3);
    keys(&mut a, "Insert Insert Alt+E")?;
    let form = a.browser.form.as_ref().context("No form")?;
    assert!(form.fields.iter().all(|f| f.name != "Name"));
    // Only tags and comment are touched.
    key(&mut a, "Tab")?;
    a.type_text("new, -old")?;
    keys(&mut a, "Tab Tab")?;
    a.type_text("Both of them")?;
    key(&mut a, "Enter")?;
    settle(&mut a)?;
    let of = |n: usize| -> Result<About> {
        let path = keep::path_for(&own, Kind::Device, &format!("Mine {n}"));
        Ok(preset::peek(&path).ok().context("Gone")?.about)
    };
    for n in 0..2 {
        assert_eq!(of(n)?.tags, ["new"]);
        assert_eq!(of(n)?.comment, "Both of them");
    }
    assert_eq!(
        (of(2)?.tags, of(2)?.comment),
        (vec!["old".to_string()], String::new())
    );
    // One made by hand.
    until(&mut a, "read again", |a| {
        let all = a.browser.catalogue();
        all.items
            .iter()
            .filter(|i| i.about.comment == "Both of them")
            .count()
            == 2
    })?;
    search(&mut a, "mine")?;
    keys(&mut a, "Insert Insert Alt+C")?;
    a.type_text("Favorite echoes")?;
    key(&mut a, "Enter")?;
    settle(&mut a)?;
    // And one that is a search.
    search(&mut a, "both of them")?;
    key(&mut a, "Alt+S")?;
    a.type_text("What belongs together")?;
    key(&mut a, "Enter")?;
    settle(&mut a)?;
    for name in ["Favorite echoes", "What belongs together"] {
        key(&mut a, "Ctrl+Backspace")?;
        a.browser.filter.toggle(Facet::Collection, name);
        a.browser_ask();
        settle(&mut a)?;
        assert_eq!(a.browser.count(), 2, "{name}");
    }
    // Another name for a preset is another name for its file, and it stays in
    // its collection.
    key(&mut a, "Ctrl+Backspace")?;
    a.browser
        .filter
        .toggle(Facet::Collection, "Favorite echoes");
    a.browser_ask();
    settle(&mut a)?;
    key(&mut a, "Alt+E")?;
    a.type_text("Renamed")?;
    key(&mut a, "Enter")?;
    until(&mut a, "renamed", |a| {
        first(a) == "Renamed"
            || a.browser
                .found
                .as_ref()
                .is_some_and(|f| (0..f.len()).any(|k| f.item(k).unwrap().about.name == "Renamed"))
    })?;
    settle(&mut a)?;
    assert_eq!(a.browser.count(), 2);
    assert!(keep::path_for(&own, Kind::Device, "Renamed").exists());
    // The notes are on disk once the program ends.
    drop(a);
    let book = Book::load(&dir.path().join("config/library-notes.json"))?;
    assert_eq!(book.collections.len(), 2);
    Ok(())
}
/// Slot files as earlier versions wrote them.
fn old_slots(old: &Path) -> Result<()> {
    let dir = |name: &str| -> Result<PathBuf> {
        let d = old.join(name);
        std::fs::create_dir_all(&d)?;
        Ok(d)
    };
    let one = sound::Patch {
        enabled: true,
        modules: vec![Module::new(sound::Kind::Echo)],
        ..Default::default()
    };
    let sounds = dir("Sounds")?;
    std::fs::write(sounds.join("Sound-01.json"), one.to_json()?)?;
    std::fs::write(
        sounds.join("Sound-03.json"),
        sound::Patch::preset(1).to_json()?,
    )?;
    std::fs::write(sounds.join("Sound-04.json"), "{ no sound")?;
    let mut bell = instruments::factory(instruments::Kind::Fm).swap_remove(1);
    bell.name = "My bell".into();
    let voices = dir("Instruments")?;
    std::fs::write(
        voices.join("Instrument-02.json"),
        serde_json::to_vec(&bell)?,
    )?;
    let notes = session::notefx::Chain::factory(1);
    std::fs::write(dir("NoteEffects")?.join("Notes-01.json"), notes.to_json()?)?;
    let patch = crate::audio::modular::Patch::preset(0);
    std::fs::write(dir("Patches")?.join("Drone.json"), patch.to_json()?)?;
    Ok(())
}
#[test]
fn old_slots_become_presets_once_and_their_controls_go_on_working() -> Result<()> {
    let dir = tempfile::tempdir()?;
    old_slots(&dir.path().join("old"))?;
    let more = dir.path().join("more");
    std::fs::create_dir_all(&more)?;
    std::fs::create_dir_all(dir.path().join("config"))?;
    std::fs::write(more.join("Kick.wav"), "")?;
    let listed = serde_json::json!({"folders": [more], "favorites": [more.join("Kick.wav")]});
    std::fs::write(
        dir.path().join("config/library.json"),
        serde_json::to_vec(&listed)?,
    )?;
    let files = |d: PathBuf| -> Vec<(PathBuf, Vec<u8>)> {
        let mut out = vec![];
        let mut todo = vec![d];
        while let Some(d) = todo.pop() {
            for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
                match e.path().is_dir() {
                    true => todo.push(e.path()),
                    false => out.push((e.path(), std::fs::read(e.path()).unwrap())),
                }
            }
        }
        out.sort();
        out
    };
    let old = files(dir.path().join("old"));
    let mut a = open(dir.path())?;
    until(&mut a, "taken over", |a| {
        !a.browser.book.imported.is_empty()
    })?;
    assert!(a.status.contains("1 could not be read"), "{}", a.status);
    settle(&mut a)?;
    let made = files(library(dir.path()));
    let names: Vec<_> = made.iter().map(|f| lib::stem(&f.0)).collect();
    for name in [
        "My bell",
        "Drone",
        "Note effects slot 1",
        "Sound slot 3",
        "Echo slot 1",
    ] {
        assert!(names.contains(&name.to_string()), "{name} in {names:?}");
    }
    assert_eq!(names.len(), 5);
    assert_eq!(
        files(dir.path().join("old")),
        old,
        "old files are left alone"
    );
    assert_eq!(a.prefs.set.browser.folders, std::slice::from_ref(&more));
    let kick = more.join("Kick.wav");
    assert!(a.browser.book.marks[&session::library::scan::id_of(None, &kick)].favourite);
    // Not again with the next start, even if a preset was deleted meanwhile.
    let bell = keep::path_for(&library(dir.path()), Kind::Instrument, "My bell");
    std::fs::remove_file(&bell)?;
    drop(a);
    let mut a = open(dir.path())?;
    settle(&mut a)?;
    assert!(!bell.exists());
    assert_eq!(files(library(dir.path())).len(), 4);

    // The old controls mean presets now.
    device(&mut a, sound::Kind::Gate)?;
    let press = |a: &mut Studio, group: &str, label: &str| -> Result<()> {
        a.refresh_tools(740.);
        let k = a
            .panel
            .tools
            .iter()
            .position(|t| t.group == group && t.label == label);
        let k = k.with_context(|| format!("No {group}, {label}"))?;
        a.adjust(k, 1)
    };
    let tool = |a: &Studio, i: usize| {
        let all = a.sound_tools();
        (all[i].group, all[i].label.clone())
    };
    a.sound.page = 2;
    let (group, load) = tool(&a, 14);
    a.sound.slot = 0;
    press(&mut a, group, &load)?;
    let m = &a.now.session.tracks[0].lane.sound.modules[0];
    assert_eq!(
        (m.kind, &m.params),
        (sound::Kind::Echo, &Module::new(sound::Kind::Echo).params)
    );
    // A whole sound does not fit in the place of one device.
    let before = a.now.session.clone();
    a.sound.slot = 2;
    press(&mut a, group, &load).unwrap_err();
    same(&a.now.session, &before, "changed");
    a.sound.page = 1;
    let (group, load) = tool(&a, 10);
    press(&mut a, group, &load)?;
    let first = (sound::Patch::preset(1), Default::default());
    let (sound, movers) = super::super::sound::of_today(first);
    let lane = |a: &Studio| a.now.session.tracks[0].lane.clone();
    assert_eq!((&lane(&a).sound, &lane(&a).modulation), (&sound, &movers));
    // Saving takes the next free slot, and writes a preset with a name.
    a.sound.slot = 0;
    let (_, save) = tool(&a, 9);
    press(&mut a, group, &save).unwrap_err();
    let (_, next) = tool(&a, 11);
    press(&mut a, group, &next)?;
    assert_eq!(a.sound.slot, 1);
    press(&mut a, group, &save)?;
    assert!(a.slot_used(Shelf::Sound, 1));
    assert_eq!(files(library(dir.path())).len(), 5);
    let kept = a.slot_load(Shelf::Sound, 1)?;
    assert_eq!((kept.sound, kept.modulation), (sound, movers));
    // One that stands for something else by now is refused.
    let id = a.browser.book.slots["Notes-01"].clone();
    a.browser.note(|b| b.slots.insert("Sound-06".into(), id));
    let e = a.slot_load(Shelf::Sound, 5).map(|_| ()).unwrap_err();
    assert!(format!("{e:#}").contains("another kind"), "{e:#}");
    assert_eq!(files(dir.path().join("old")), old);
    Ok(())
}
#[test]
fn new_devices_begin_with_the_defaults_of_the_user() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path())?;
    device(&mut a, sound::Kind::Gain)?;
    let kind = sound::Kind::Gain;
    let own = {
        let m = &mut a.now.session.tracks[0].lane.sound.modules[0];
        m.params[0] = kind.specs()[0].step(m.params[0], 1, false);
        m.params.clone()
    };
    a.perform(commands::index("preset.default"))?;
    settle(&mut a)?;
    // Another device of the kind, from the page and from the browser.
    a.sound.page = 0;
    a.sound_tool(7, 1)?;
    let p = &a.now.session.tracks[0].lane.sound;
    assert_eq!((p.modules.len(), &p.modules[1].params), (2, &own));
    a.now.track = 1;
    a.browser_panel()?;
    let gain = sound::catalog::title(kind);
    search(&mut a, gain)?;
    while a
        .browser
        .item()
        .is_some_and(|i| i.id != "factory:device/gain" && i.about.name != gain)
    {
        key(&mut a, "Down")?;
    }
    key(&mut a, "Enter")?;
    settle(&mut a)?;
    let last = a.now.session.tracks[1].lane.sound.modules.last().unwrap();
    assert_eq!((last.kind, &last.params), (kind, &own));
    a.browser_close()?;
    // It is known with the next start, until it is forgotten.
    drop(a);
    let mut a = open(dir.path())?;
    until(&mut a, "read", |a| !a.browser.keep.reads())?;
    settle(&mut a)?;
    device(&mut a, kind)?;
    a.sound.page = 0;
    a.sound_tool(7, 1)?;
    assert_eq!(a.now.session.tracks[0].lane.sound.modules[1].params, own);
    a.perform(commands::index("preset.default-forget"))?;
    a.sound_tool(7, 1)?;
    let p = &a.now.session.tracks[0].lane.sound;
    assert!(p
        .modules
        .iter()
        .any(|m| m.params == Module::new(kind).params));
    Ok(())
}
#[test]
fn the_next_preset_is_one_key_away() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path())?;
    device(&mut a, REVERB)?;
    settle(&mut a)?;
    let mut seen = vec![params(&a)];
    for _ in 0..3 {
        key(&mut a, "Ctrl+Alt+7")?;
        settle(&mut a)?;
        assert!(!seen.contains(&params(&a)), "{}", a.status);
        seen.push(params(&a));
    }
    key(&mut a, "Ctrl+Alt+6")?;
    settle(&mut a)?;
    assert_eq!(params(&a), seen[2]);
    Ok(())
}
#[test]
fn results_are_dragged_to_tracks_slots_devices_and_below_them() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path())?;
    a.action(Tab(Tab::Devices))?;
    a.browser_panel()?;
    let carry = |a: &mut Studio, to: (f32, f32)| -> Result<()> {
        settle(a)?;
        see(a);
        let row = a.browser.at - a.browser.top;
        let from = middle(find(a, Action::Library(Part::Row(row as u16))));
        a.press(from.0, from.1)?;
        a.motion(from.0 - 20., from.1);
        a.motion(to.0, to.1);
        see(a);
        assert!(
            a.browser.carry.as_ref().unwrap().goal.is_some(),
            "a goal at {to:?}"
        );
        a.release()?;
        settle(a)
    };
    let reverb = presets::list(REVERB)[1].0;
    search(&mut a, reverb)?;
    see(&mut a);
    let before = a.now.session.tracks[2].lane.sound.modules.len();
    let to = at(&a, 24_000, 2);
    carry(&mut a, to)?;
    assert_eq!(a.now.session.tracks[2].lane.sound.modules.len(), before + 1);
    // Below the last track it makes a new one.
    let n = a.now.session.tracks.len();
    search(&mut a, "Drum machine")?;
    see(&mut a);
    let field = find(&a, Action::Arrange(arrange::Part::Field));
    // With low rows there is room below the last one.
    while a.arrange.above(n) + 40. > field.h {
        a.zoom_rows(-1);
        see(&mut a);
    }
    let used = a.arrange.above(n);
    assert!(used + 6. < field.h, "room below the tracks");
    carry(&mut a, (field.x + 200., field.y + (used + field.h) / 2.))?;
    assert_eq!(a.now.session.tracks.len(), n + 1, "{}", a.status);
    // Onto a device of the row at the bottom, whose place it takes.
    a.now.track = 0;
    device(&mut a, REVERB)?;
    let old = params(&a);
    search(&mut a, reverb)?;
    see(&mut a);
    let on = a
        .hits
        .iter()
        .rfind(|h| matches!(h.action, Tool(_)))
        .copied();
    carry(&mut a, middle(on.context("No controls")?))?;
    let p = &a.now.session.tracks[0].lane.sound;
    assert_eq!(p.modules.len(), 1, "in place of the old one");
    assert_ne!(params(&a), old);
    // Into a slot of the launcher.
    let clip = session::preset::content::ClipSound::of(
        &a.now.session,
        0,
        &a.now.session.tracks[0].lane.clips[0].clone(),
    )?;
    let path = keep::path_for(&library(dir.path()), Kind::Clip, "Part one");
    let content = session::preset::content::Content::Clip(Box::new(clip));
    keep::write(&path, About::named("Part one"), &content, false)?;
    a.library_look(vec![path]);
    a.action(Tab(Tab::Tools(9)))?;
    until(&mut a, "seen", |a| {
        a.browser
            .catalogue()
            .items
            .iter()
            .any(|i| i.about.name == "Part one")
    })?;
    search(&mut a, "Part one")?;
    see(&mut a);
    let slot = a.hits.iter().rfind(|h| {
        matches!(h.action, Grid(launch::Part::Cell(0, j)) if a.now.session.tracks[0].lane.slot(j).is_none())
    });
    let slot = *slot.context("No free slot")?;
    let Grid(launch::Part::Cell(_, j)) = slot.action else {
        unreachable!()
    };
    carry(&mut a, middle(slot))?;
    assert!(
        a.now.session.tracks[0].lane.slot(j).is_some(),
        "{}",
        a.status
    );
    // On a track of its own it is called like the preset.
    settle(&mut a)?;
    key(&mut a, "Shift+Enter")?;
    settle(&mut a)?;
    let new = a.now.session.tracks.last().unwrap();
    assert_eq!(
        (new.lane.name.as_str(), new.lane.clips.len()),
        ("Part one", 1)
    );
    search(&mut a, "Part one")?;
    // Back over the browser nothing happens.
    let whole = a.now.session.clone();
    settle(&mut a)?;
    see(&mut a);
    let from = middle(find(&a, Action::Library(Part::Row(0))));
    a.press(from.0, from.1)?;
    a.motion(from.0 - 20., from.1);
    a.motion(from.0, from.1 + 40.);
    a.release().unwrap_err();
    same(&a.now.session, &whole, "changed");
    Ok(())
}
#[test]
fn mappings_and_modulation_go_on_with_a_new_device_if_wanted() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path())?;
    let id = device(&mut a, REVERB)?;
    let param = crate::audio::automation::Param::Module {
        module: id,
        kind: REVERB,
        param: 0,
    };
    let curve = vec![crate::audio::automation::Point::new(
        0,
        0.5,
        Default::default(),
    )];
    crate::audio::automation::store(&mut a.now.session, Owner::Track(0), &param, curve.clone())?;
    let reverb = presets::list(REVERB)[2].0;
    for keep in [true, false] {
        a.prefs.set.browser.keep = keep;
        key(&mut a, "Ctrl+Shift+J")?;
        settle(&mut a)?;
        search(&mut a, reverb)?;
        key(&mut a, "Enter")?;
        settle(&mut a)?;
        let there = crate::audio::automation::points(&a.now.session, Owner::Track(0), &param);
        assert_eq!(there.is_some_and(|p| !p.is_empty()), keep);
        key(&mut a, "Ctrl+Z")?;
    }
    Ok(())
}
#[test]
fn folders_and_the_creator_are_chosen_in_the_settings() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (own, more) = (dir.path().join("Mine"), dir.path().join("Samples"));
    std::fs::create_dir_all(&more)?;
    let file = dir.path().join("settings.json");
    let mut a = Studio::new(None)?;
    a.load_settings(Some(file.clone()));
    begin(&mut a, dir.path());
    keys(&mut a, "Ctrl+F12")?;
    see(&mut a);
    // With the keys alone: over to the control, open it, type.
    let ask = |a: &mut Studio, label: &str, text: Option<&str>| -> Result<()> {
        see(a);
        let k = a.panel.tools.iter().position(|t| t.label == label);
        let k = k.with_context(|| format!("No {label}"))?;
        while a.panel.focus != Some(k) {
            keys(a, "Tab")?;
        }
        keys(a, "Enter")?;
        if let Some(text) = text {
            assert!(a.typing(), "{label}");
            // The first character takes the place of what was there.
            a.type_text(text)?;
            keys(a, "Enter")?;
        }
        Ok(())
    };
    ask(&mut a, "Library folder", Some("not/whole")).unwrap_err();
    keys(&mut a, "Esc")?;
    assert_eq!(a.library_folder(), Some(library(dir.path())));
    ask(&mut a, "Library folder", own.to_str())?;
    assert_eq!(a.library_folder().as_ref(), Some(&own));
    assert!(own.is_dir(), "it is made");
    ask(&mut a, "Other folders", more.to_str())?;
    ask(&mut a, "Other folders", more.to_str()).unwrap_err();
    keys(&mut a, "Esc")?;
    ask(&mut a, "Creator", Some("Somebody"))?;
    // All of it is there with the next start.
    let mut b = Studio::new(None)?;
    b.load_settings(Some(file));
    let set = &b.prefs.set.browser;
    assert_eq!(
        (&set.library, set.creator.as_str()),
        (&Some(own), "Somebody")
    );
    assert_eq!(set.folders, std::slice::from_ref(&more));
    ask(&mut a, "Remove folder", None)?;
    assert!(a.prefs.set.browser.folders.is_empty() && more.is_dir());
    ask(&mut a, "Remove folder", None).unwrap_err();
    // Backwards is the usual folder again.
    a.library_wish("Library folder", -1)?;
    assert_eq!(a.library_folder(), Some(library(dir.path())));
    Ok(())
}
#[test]
fn a_running_plug_in_goes_through_the_library_with_what_it_knows() -> Result<()> {
    let _approved = crate::audio::plugins::tests::setup();
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path())?;
    let plugin = crate::audio::plugins::studio_tests::studio("big");
    let s = &mut a.now.session;
    hosted::insert(s, Owner::Track(0), plugin, None)?;
    s.settle_plugins();
    a.now.track = 0;
    a.open_plugins()?;
    // It is turned while it runs, and has not told the project about it yet.
    let (seat, _, p) = a.now.session.seats()[0];
    let old = p.state().clone();
    let hosted::Spot::Module(module) = seat.spot else {
        anyhow::bail!("It is no device of the chain");
    };
    let knob = crate::audio::automation::Param::Hosted { module, id: 1000 };
    let running = a.hosted_instance(p.uid())?;
    a.param_moved(seat.owner, knob, 0.25)?;
    assert!(running.ready(Instant::now() + Duration::from_secs(20)));
    drop(running);
    key(&mut a, "Ctrl+Shift+K")?;
    a.type_text("Turned")?;
    key(&mut a, "Enter")?;
    settle(&mut a)?;
    let was = a.now.session.seats()[0].2.clone();
    assert!(*was.state() != old, "the state of now, not of before");
    a.now.track = 1;
    a.browser_panel()?;
    search(&mut a, "Turned")?;
    assert_eq!(a.browser.item().unwrap().sort(), Some(Kind::Plugin));
    key(&mut a, "Enter")?;
    settle(&mut a)?;
    let seats = a.now.session.seats();
    let new = seats.iter().find(|s| s.0.owner == Owner::Track(1));
    let new = new.context("It is not there")?.2;
    assert_eq!((new.state(), new.params()), (was.state(), was.params()));
    assert!(new.uid() != was.uid() && !new.held && new.approved());
    a.hosted_rest();
    Ok(())
}
#[test]
fn a_preset_without_its_plug_in_says_so_and_starts_nothing() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path())?;
    // A preset as it comes from another machine, for something not here.
    let thing = session::library::factory::Thing::Module(sound::Kind::Echo, None);
    let path = keep::path_for(&library(dir.path()), Kind::Plugin, "From elsewhere");
    keep::write(
        &path,
        About::named("From elsewhere"),
        &thing.content()?,
        false,
    )?;
    let text = std::fs::read_to_string(&path)?;
    let (head, body) = text.split_once('\n').unwrap();
    let mut head: serde_json::Value = serde_json::from_str(head)?;
    head["kind"] = "plugin".into();
    head["needs"] =
        serde_json::json!([{"id": "none.such", "name": "Missing thing", "file": "Missing.clap"}]);
    std::fs::write(&path, format!("{head}\n{body}"))?;
    a.browser.plugins = true;
    a.browser_moved();
    a.library_look(vec![path]);
    a.browser_panel()?;
    until(&mut a, "seen", |a| {
        a.browser
            .catalogue()
            .items
            .iter()
            .any(|i| i.about.name == "From elsewhere")
    })?;
    search(&mut a, "elsewhere")?;
    let i = a.browser.item().context("Not in the list")?.clone();
    let why = i.trouble.clone().context("It says nothing")?;
    assert!(why.contains("Missing thing"), "{why}");
    let picture = look(&mut a, SIZES[1]);
    assert!(picture.width() > 0);
    Ok(())
}
#[test]
fn a_modulator_and_an_instrument_come_from_the_browser() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path())?;
    device(&mut a, sound::Kind::Echo)?;
    let kind = modulation::Kind::ALL[1];
    a.browser_panel()?;
    search(&mut a, kind.name())?;
    let want = |a: &Studio| {
        a.browser
            .item()
            .is_some_and(|i| i.about.name == kind.name())
    };
    while !want(&a) {
        let at = a.browser.at;
        key(&mut a, "Down")?;
        assert_ne!(a.browser.at, at, "{} is a result", kind.name());
    }
    let n = a
        .now
        .session
        .rack(Owner::Track(0), Which::All)?
        .modulation
        .list
        .len();
    key(&mut a, "Enter")?;
    settle(&mut a)?;
    let all = a.now.session.rack(Owner::Track(0), Which::All)?.modulation;
    assert_eq!(all.list.len(), n + 1, "{}", a.status);
    // An instrument on a track of its own.
    let tracks = a.now.session.tracks.len();
    search(&mut a, &instruments::factory(instruments::Kind::Fm)[2].name)?;
    key(&mut a, "Shift+Enter")?;
    settle(&mut a)?;
    assert_eq!(a.now.session.tracks.len(), tracks + 1, "{}", a.status);
    let seq = a.now.session.tracks[a.now.track].sequence()?;
    assert_eq!(seq.patch.unwrap().kind, instruments::Kind::Fm);
    Ok(())
}
#[test]
fn the_window_and_the_panel_fit_every_size_and_theme() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path())?;
    device(&mut a, sound::Kind::Echo)?;
    for theme in crate::theme::Theme::ALL {
        a.dress(theme, 0);
        for size in [(1024, 640), (1160, 740), (1440, 900), (1920, 1080)] {
            let inside = |a: &Studio, from: usize| {
                for h in &a.hits[from..] {
                    assert!(h.x >= -0.1 && h.y >= -0.1, "{size:?} {h:?}");
                    assert!(h.x + h.w <= size.0 as f32 + 0.1, "{size:?} {h:?}");
                    assert!(h.y + h.h <= size.1 as f32 + 0.1, "{size:?} {h:?}");
                }
            };
            a.browser_popup()?;
            settle(&mut a)?;
            look(&mut a, size);
            let rows = a
                .hits
                .iter()
                .filter(|h| matches!(h.action, Action::Library(Part::Row(_))));
            assert_eq!(
                rows.count(),
                workspace::browser::popup_rows(size.1 as f32),
                "{size:?}"
            );
            let last = a
                .hits
                .iter()
                .rposition(|h| h.action == Action::Library(Part::Backdrop));
            inside(&a, last.unwrap());
            // Nothing behind it can be hit.
            for x in (4..size.0).step_by(24) {
                for y in (4..size.1).step_by(24) {
                    let hit = a.hit(x as f32, y as f32).map(|h| h.action);
                    assert!(matches!(hit, Some(Action::Library(_))), "{hit:?}");
                }
            }
            a.browser_key(Key::Describe)?;
            look(&mut a, size);
            inside(&a, 0);
            keys(&mut a, "Esc Esc")?;
            a.browser_panel()?;
            settle(&mut a)?;
            look(&mut a, size);
            inside(&a, 0);
            let rows = a
                .hits
                .iter()
                .filter(|h| matches!(h.action, Action::Library(Part::Row(_))));
            assert_eq!(
                rows.count(),
                workspace::browser::panel_rows(a.panel_height())
            );
            a.browser_close()?;
        }
    }
    Ok(())
}
#[test]
fn tabs_and_the_other_pages_keep_the_browser_and_drop_a_try() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path())?;
    device(&mut a, REVERB)?;
    // A project without edits would make way for a new one.
    let base = a.now.clone();
    a.now.session.tracks[0].lane.sound.modules[0].params[0] = 0.3;
    a.commit(base);
    let before = a.now.session.clone();
    a.browser_replace()?;
    settle(&mut a)?;
    key(&mut a, "Down")?;
    settle(&mut a)?;
    assert!(a.trial_on());
    a.action(New)?;
    assert!(!a.browser_over() && a.browser.library.is_some());
    a.browser_panel()?;
    settle(&mut a)?;
    a.tab_show(0)?;
    same(&a.now.session, &before, "changed");
    assert_eq!(a.browser.shown, Some(Place::Panel), "the panel stays");
    // Leaving the panel with Esc gives letters back to the project.
    assert!(a.typing());
    key(&mut a, "Esc")?;
    assert!(!a.typing() && a.browser.shown.is_some());
    // The next letter begins a new search, and an arrow goes on with the old.
    let typed = |a: &Studio| a.browser.filter.text.clone();
    a.browser_panel()?;
    a.type_text("ab")?;
    key(&mut a, "Esc")?;
    a.browser_panel()?;
    a.type_text("cd")?;
    assert_eq!(typed(&a), "cd");
    key(&mut a, "Esc")?;
    a.browser_panel()?;
    key(&mut a, "Down")?;
    a.type_text("e")?;
    assert_eq!(typed(&a), "cde");
    a.browser_popup()?;
    assert_eq!(typed(&a), "", "the window begins with everything");
    key(&mut a, "Esc")?;
    a.browser_panel()?;
    a.browser_panel()?;
    assert!(a.browser.shown.is_none(), "the same key closes it");
    Ok(())
}
#[test]
fn a_big_library_never_holds_up_a_frame() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let own = library(dir.path());
    for k in 0..40 {
        let d = own.join(format!("Folder {k}"));
        std::fs::create_dir_all(&d)?;
        for n in 0..500 {
            std::fs::write(d.join(format!("Sound {k} {n}.wav")), "")?;
        }
    }
    let mut a = open(dir.path())?;
    a.browser_panel()?;
    let (mut worst, begun) = (Duration::ZERO, Instant::now());
    let mut n = 0;
    loop {
        let t = crate::audio::pace::Watch::start();
        a.tick()?;
        if n % 7 == 0 {
            a.type_text(if n % 2 == 0 { "s" } else { "o" })?;
        }
        if n % 40 == 39 {
            key(&mut a, "Ctrl+Backspace")?;
        }
        worst = worst.max(t.elapsed());
        n += 1;
        if n > 100 && !a.browser.catalogue().busy {
            break;
        }
        assert!(begun.elapsed() < Duration::from_secs(60), "never read");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(a.browser.catalogue().items.len() > 20_000);
    println!(
        "20000 files read in {:?}, longest step {worst:?}",
        begun.elapsed()
    );
    assert!(worst < Duration::from_millis(60), "a step took {worst:?}");
    Ok(())
}
#[test]
fn every_way_to_save_writes_a_preset() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path())?;
    device(&mut a, sound::Kind::Echo)?;
    // The last track plays a drum machine.
    let drums = a.now.session.tracks.len() - 1;
    let mut seq = a.now.session.tracks[drums].sequence()?;
    seq.play_with(instruments::factory(instruments::Kind::Drums).swap_remove(0));
    a.now.session.reinstrument(drums, seq, vec![])?;
    let ways = [
        ("preset.save", Kind::Device, 0),
        ("preset.save-chain", Kind::Chain, 0),
        ("preset.save-track", Kind::Track, 0),
        ("preset.save-clip", Kind::Clip, 0),
        ("preset.save-pattern", Kind::Pattern, drums),
    ];
    for (n, (id, kind, track)) in ways.into_iter().enumerate() {
        a.now.track = track;
        a.now.clip = 0;
        assert_eq!(a.blocked_in(commands::index(id), &a.layers()), None, "{id}");
        a.perform(commands::index(id))?;
        a.type_text(&format!("Kept {n}"))?;
        key(&mut a, "Enter")?;
        settle(&mut a)?;
        let path = keep::path_for(&library(dir.path()), kind, &format!("Kept {n}"));
        let head = preset::peek(&path)
            .ok()
            .with_context(|| format!("{id}: {}", a.status))?;
        assert_eq!(head.kind, kind);
    }
    // A curve, drawn over the same stretch again.
    a.now.track = 0;
    a.action(Tab(Tab::Tools(10)))?;
    for (at, up) in [(0, 1), (24_000, 3), (48_000, 1)] {
        a.cursor = at;
        a.curve_key(envelope::Key::Insert, false)?;
        a.curve_key(envelope::Key::Raise(up), false)?;
    }
    let drawn = a.curve_drawn()?;
    a.curve_save()?;
    a.type_text("Hill")?;
    key(&mut a, "Enter")?;
    settle(&mut a)?;
    a.browser_panel()?;
    until(&mut a, "seen", |a| {
        a.browser
            .catalogue()
            .items
            .iter()
            .any(|i| i.about.name == "Hill")
    })?;
    search(&mut a, "Hill")?;
    a.cursor = 96_000;
    a.curve_key(envelope::Key::Escape, false)?;
    key(&mut a, "Enter")?;
    settle(&mut a)?;
    let again = a.curve_drawn()?;
    assert_eq!(again.points.len(), drawn.points.len(), "{}", a.status);
    // Nothing in the files tells where they were made.
    let home = dir.path().to_string_lossy().to_string();
    let mut todo = vec![library(dir.path())];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(d)?.flatten() {
            if e.path().is_dir() {
                todo.push(e.path());
                continue;
            }
            let data = std::fs::read(e.path())?;
            let has = |s: &str| data.windows(s.len()).any(|w| w == s.as_bytes());
            assert!(
                !has(&home) && !has("/tmp") && !has("/home"),
                "{:?}",
                e.path()
            );
        }
    }
    Ok(())
}

/// The help beside the panel, or over the window: one of them has the keys.
#[test]
fn the_help_and_the_browser_share_the_keyboard() -> Result<()> {
    use commands::Context::{Browser, Global, Help};
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path())?;
    let field = Action::Library(Part::Field);
    let help = |a: &Studio| {
        let p = a.desk.help.panel.as_ref().expect("no help");
        p.reader.place.topic.clone()
    };
    let hears = |a: &Studio, k: &str| {
        let i = a.resolve(keymap::Chord::parse(k).unwrap());
        i.map(|i| commands::registry().list[i].id.to_string())
    };
    key(&mut a, "Ctrl+B")?;
    settle(&mut a)?;
    assert_eq!(a.layers(), [Browser, Global]);
    assert_eq!(hears(&a, "Alt+F").as_deref(), Some("browse.favorite"));
    // The help tells about it and takes the keys, and both can be seen.
    key(&mut a, "Shift+F1")?;
    assert_eq!(help(&a), "page.browser");
    assert_eq!(a.layers(), [Help, Global]);
    assert!(!a.browser_keyed());
    for size in SIZES {
        look(&mut a, size);
        let p = find(&a, Action::Help(crate::studio::help::Part::Panel));
        let b = find(&a, Action::Library(Part::Panel));
        assert!(p.x >= 0. && p.x + p.w <= b.x + 0.1, "{p:?} over {b:?}");
    }
    let before = a.browser.filter.clone();
    for k in ["Alt+Left", "Alt+Right", "Alt+Home", "Alt+Enter", "Down"] {
        let id = hears(&a, k).with_context(|| k.to_string())?;
        assert!(!id.starts_with("browse."), "{k} is {id}");
    }
    assert_eq!(a.browser.filter, before);
    // Esc closes the one with the keys, and the other has them again.
    a.help_open(help::Place::topic("page.browser"));
    key(&mut a, "Esc")?;
    assert!(a.desk.help.panel.is_none());
    assert_eq!(a.browser.shown, Some(Place::Panel));
    assert_eq!(a.layers(), [Browser, Global]);
    // A click on the browser, or its own key, takes the keys from the help.
    for way in [true, false] {
        a.help_open(help::Place::topic("page.browser"));
        assert_eq!(a.layers(), [Help, Global]);
        see(&mut a);
        match way {
            true => click(&mut a, field)?,
            false => key(&mut a, "Ctrl+B")?,
        }
        assert!(a.desk.help.panel.is_some());
        assert_eq!(a.browser.shown, Some(Place::Panel));
        assert_eq!(a.layers(), [Browser, Global]);
        a.type_text("echo")?;
        assert_eq!(a.browser.filter.text, "echo");
        key(&mut a, "Ctrl+Backspace")?;
        a.desk.help.panel = None;
    }
    key(&mut a, "Ctrl+B")?;
    assert_eq!(a.browser.shown, None);

    // Over the window the help is all there is besides.
    key(&mut a, "Ctrl+Shift+W")?;
    settle(&mut a)?;
    assert_eq!(a.layers(), [Browser]);
    assert_eq!(hears(&a, "Ctrl+S"), None);
    assert_eq!(hears(&a, "Alt+Shift+Q").as_deref(), Some("help.keys"));
    key(&mut a, "Shift+F1")?;
    assert_eq!(help(&a), "panel.browser-window");
    assert_eq!(a.layers(), [Help]);
    assert_eq!((hears(&a, "Space"), hears(&a, "Ctrl+Z")), (None, None));
    for size in SIZES {
        look(&mut a, size);
        let p = find(&a, Action::Help(crate::studio::help::Part::Panel));
        let f = find(&a, field);
        assert!(f.x + f.w <= p.x + 0.1 || p.x + p.w <= f.x + 0.1, "{size:?}");
    }
    key(&mut a, "Esc")?;
    assert_eq!(a.browser.shown, Some(Place::Popup));
    assert_eq!(a.layers(), [Browser]);
    key(&mut a, "Esc")?;
    assert_eq!(a.browser.shown, None);
    // The card of the tour does not lie on the window that was opened.
    a.perform(commands::index("help.tour"))?;
    let card = |a: &mut Studio| {
        see(a);
        let part = Action::Help(crate::studio::help::Part::Card);
        a.hits.iter().any(|h| h.action == part)
    };
    assert!(card(&mut a));
    key(&mut a, "Ctrl+Shift+W")?;
    assert!(!card(&mut a));
    key(&mut a, "Esc")?;
    assert!(card(&mut a));
    Ok(())
}
/// A field takes letters before the piano on the computer keyboard does.
#[test]
fn letters_are_text_for_the_browser_while_the_piano_is_on() -> Result<()> {
    use sdl2::keyboard::Scancode as S;
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path())?;
    let struck = [S::A, S::Semicolon, S::Apostrophe];
    let play = |a: &mut Studio| {
        struck.map(|c| {
            let took = a.piano_key(Some(c), true, false, false);
            a.piano_key(Some(c), false, false, false);
            took
        })
    };
    a.piano_toggle()?;
    assert_eq!(play(&mut a), [true; 3]);
    for open in [Studio::browser_panel, Studio::browser_popup] {
        open(&mut a)?;
        settle(&mut a)?;
        assert!(a.typing());
        assert_eq!(play(&mut a), [false; 3]);
        a.type_text("a;'")?;
        assert_eq!(a.browser.filter.text, "a;'");
        // Esc is the browser's as well, and the piano stays on.
        assert!(!a.piano_key(Some(S::Escape), true, false, false));
        key(&mut a, "Esc")?;
        assert_eq!(play(&mut a), [true; 3], "the keys are back");
    }
    // The panel is still there. Its field takes letters after a click.
    a.browser_panel()?;
    see(&mut a);
    key(&mut a, "Esc")?;
    assert_eq!(a.browser.shown, Some(Place::Panel));
    assert_eq!(play(&mut a), [true; 3]);
    click(&mut a, Action::Library(Part::Field))?;
    assert_eq!(play(&mut a), [false; 3]);
    // A form of the browser is a field too.
    device(&mut a, REVERB)?;
    a.device_save(false)?;
    assert_eq!(play(&mut a), [false; 3]);
    key(&mut a, "Esc")?;
    // Beside the panel the help leaves the letters to the piano. Over the
    // window nothing is played.
    a.help_open(help::Place::topic("page.browser"));
    assert_eq!(play(&mut a), [true; 3]);
    a.browser_popup()?;
    a.help_open(help::Place::topic("page.browser"));
    assert_eq!(play(&mut a), [false; 3]);
    Ok(())
}
/// Every part of it leads to a text, and "Show me" finds the way back.
#[test]
fn the_help_knows_every_part_of_the_browser() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path())?;
    device(&mut a, REVERB)?;
    let mut seen = BTreeSet::new();
    let mut look_at = |a: &mut Studio, want: &str| -> Result<()> {
        settle(a)?;
        see(a);
        for h in a.hits.clone() {
            if let Action::Library(_) = h.action {
                let place = a.help_of(h.action);
                let known = help::article::english().topic(&place.topic);
                assert!(known.is_some(), "{:?}: {place:?}", h.action);
                seen.insert(place.topic);
            }
        }
        key(a, "Shift+F1")?;
        let p = a.desk.help.panel.take().context("no help")?;
        assert_eq!(p.reader.place.topic, want);
        Ok(())
    };
    a.browser_panel()?;
    look_at(&mut a, "page.browser")?;
    key(&mut a, "Tab")?;
    look_at(&mut a, "panel.browser-filters")?;
    a.browser_close()?;
    a.browser_popup()?;
    look_at(&mut a, "panel.browser-window")?;
    a.browser_close()?;
    a.browser_replace()?;
    look_at(&mut a, "page.presets")?;
    a.browser_close()?;
    a.device_save(false)?;
    look_at(&mut a, "panel.preset-form")?;
    key(&mut a, "Esc")?;
    println!("{seen:?}");
    assert!(seen.contains("page.previews") && seen.contains("page.collections"));

    for (topic, place) in [
        ("page.browser", Some(Place::Panel)),
        ("panel.browser-window", Some(Place::Popup)),
        ("page.presets", Some(Place::Popup)),
        ("page.previews", Some(Place::Panel)),
    ] {
        for twice in 0..2 {
            a.help_open(help::Place::topic(topic));
            key(&mut a, "Ctrl+Enter").with_context(|| topic.to_string())?;
            assert_eq!(a.browser.shown, place, "{topic} {twice}");
        }
    }
    a.browser_close()?;
    // A note tells about a button, but not about results or the window itself.
    a.desk.help.live = true;
    a.browser_panel()?;
    settle(&mut a)?;
    for (part, told) in [
        (Part::Do(Key::Auto), true),
        (Part::Row(1), false),
        (Part::Field, false),
    ] {
        see(&mut a);
        let (x, y) = middle(find(&a, Action::Library(part)));
        a.motion(x, y);
        see(&mut a);
        a.hint_wait_over();
        see(&mut a);
        let shown = a.desk.help.hint.shown == Some(Action::Library(part));
        assert_eq!(shown, told, "{part:?}");
    }
    // Nor does one lie on a form while somebody writes in it.
    a.device_save(false)?;
    see(&mut a);
    let (x, y) = middle(find(&a, Action::Library(Part::Input(1))));
    a.motion(x, y);
    see(&mut a);
    a.hint_wait_over();
    see(&mut a);
    assert_eq!(a.desk.help.hint.shown, None);
    Ok(())
}
/// Files beyond those that the library lists are spoken of.
#[test]
fn a_library_that_is_full_says_so() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path())?;
    key(&mut a, "Ctrl+Shift+J")?;
    settle(&mut a)?;
    let before = a.browser.total();
    assert!(a.browser.count() > 0 && !before.contains("not listed"));
    let mut found = a.browser.found.take().context("Nothing was found")?;
    let from = lib::Catalogue {
        items: found.from.items.clone(),
        limited: true,
        ..Default::default()
    };
    found.from = Arc::new(from);
    a.browser.found = Some(found);
    let text = format!("{before}, more files are not listed");
    assert_eq!(a.browser.total(), text);
    Ok(())
}
/// A folder of the user's that is gone, as when a disk is not plugged in.
#[test]
fn a_folder_that_cannot_be_read_is_spoken_of() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path())?;
    key(&mut a, "Ctrl+Shift+J")?;
    settle(&mut a)?;
    assert!(!a.browser.total().contains("left out"));
    let more = dir.path().join("Disk");
    std::fs::create_dir(&more)?;
    a.folder_add(more.to_str().context("no name")?)?;
    settle(&mut a)?;
    assert!(!a.browser.total().contains("left out"));
    std::fs::remove_dir(&more)?;
    a.browser.library.as_ref().context("closed")?.again();
    // The folders are read again behind the window.
    until(&mut a, "told", |a| {
        a.browser.total().ends_with(", 1 folder was left out")
    })
}

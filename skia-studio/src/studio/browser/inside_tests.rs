// SPDX-License-Identifier: GPL-3.0-or-later
//! Projects that are not open, looked into from the browser and by hand.
use super::{
    super::{dialog::Purpose, shell_tests::*},
    inside::{Inside, Row, Want},
    tests::*,
    *,
};
use crate::session::catalog::{
    inside::{Goal as Aim, Part as Thing},
    Sort,
};
use session::folders::Place as At;

/// A library with one project in it, and the bytes of its file.
struct Shelf {
    _dir: tempfile::TempDir,
    path: PathBuf,
    bytes: Vec<u8>,
}
impl Shelf {
    fn untouched(&self) {
        assert!(std::fs::read(&self.path).unwrap() == self.bytes);
        let dir = self.path.parent().unwrap();
        assert_eq!(std::fs::read_dir(dir).unwrap().count(), 1);
    }
}
fn song() -> Result<Session> {
    let mut s = Session::demo()?;
    s.tracks.truncate(3);
    let room = s.routing.add("Great room")?;
    for (t, name) in s.tracks.iter_mut().zip(["Voice", "Strings", "Low"]) {
        t.lane.name = name.into();
        t.lane.routing.sends.clear();
    }
    s.tracks[0].lane.routing.sends.push(audio::routing::Send {
        bus: room,
        level: 0.5,
        pre: false,
    });
    s.fold_tracks(&[0, 1], "Choir")?;
    let c = s.tracks[2].lane.clips[0].clone();
    s.put_slot(2, 1, Some(c))?;
    s.scenes_mut()[1].name = "Refrain".into();
    Ok(s)
}
/// The browser at the results, with the project found.
fn open() -> Result<(Shelf, Studio)> {
    let dir = tempfile::tempdir()?;
    let own = dir.path().join("data/trackcraft/library/Songs");
    std::fs::create_dir_all(&own)?;
    let path = own.join("Evening.tcs");
    song()?.save(&path, false)?;
    let bytes = std::fs::read(&path)?;
    let mut a = Studio::new(None)?;
    begin(&mut a, dir.path());
    a.browser_panel()?;
    settle(&mut a)?;
    search(&mut a, "Evening")?;
    let shelf = Shelf {
        _dir: dir,
        path,
        bytes,
    };
    Ok((shelf, a))
}
fn run(a: &mut Studio, id: &str) -> Result<()> {
    a.perform(commands::index(id))
}
fn inside(a: &Studio) -> &Inside {
    a.browser.inside.as_ref().unwrap()
}
/// The chosen one, by name and by what it is.
fn here(a: &Studio) -> (String, Thing) {
    let e = inside(a).entry().unwrap();
    (e.name.clone(), e.part)
}
fn type_new(a: &mut Studio, text: &str) -> Result<()> {
    keys(a, "Ctrl+Backspace")?;
    a.type_text(text)
}

#[test]
fn a_project_opens_like_a_folder_and_a_track_comes_out() -> Result<()> {
    let (shelf, mut a) = open()?;
    // The button on its row looks into it, and Enter would open it.
    see(&mut a);
    click(&mut a, Action::Library(Part::Look(0)))?;
    settle(&mut a)?;
    see(&mut a);
    let i = inside(&a);
    assert_eq!((i.name.as_str(), &i.trouble), ("Evening", &None));
    let heads: Vec<&str> = i
        .rows
        .iter()
        .filter_map(|r| match r {
            Row::Head(name, _) => Some(*name),
            _ => None,
        })
        .collect();
    let all = [
        "Tracks and folders",
        "Buses",
        "Scenes",
        "Clips in the song",
        "Clips in the launcher",
    ];
    assert_eq!(heads, all);
    assert_eq!(here(&a).0, "Choir");
    assert_eq!(inside(&a).entry().unwrap().sort, Sort::Folder);
    // Tab goes from group to group, and the titles are passed over.
    keys(&mut a, "Tab")?;
    assert_eq!(here(&a).0, "Great room");
    keys(&mut a, "Up")?;
    assert_eq!(here(&a).0, "Low");
    keys(&mut a, "Shift+Tab Home")?;
    assert_eq!(here(&a).0, "Choir");
    type_new(&mut a, "low")?;
    assert!(matches!(here(&a).1, Thing::Track(2)));

    let (was, count) = (steps(&a), a.now.session.tracks.len());
    keys(&mut a, "Enter")?;
    settle(&mut a)?;
    assert_eq!(
        (steps(&a), a.now.session.tracks.len()),
        (was + 1, count + 1),
        "{}",
        a.status
    );
    let l = &a.now.session.tracks[a.now.track].lane;
    assert_eq!(l.name, "Low");
    shelf.untouched();
    // What was brought in no longer needs the file.
    a.action(Undo)?;
    assert_eq!(a.now.session.tracks.len(), count);
    a.action(Redo)?;
    keys(&mut a, "Esc")?;
    assert!(a.browser.inside.is_none() && a.browser.shown.is_some());
    assert_eq!(a.browser.item().unwrap().about.name, "Evening");
    drop(a);
    Ok(())
}

#[test]
fn missing_buses_are_brought_along_or_left_out() -> Result<()> {
    let (shelf, mut a) = open()?;
    run(&mut a, "browse.inside")?;
    settle(&mut a)?;
    let was = (steps(&a), a.now.session.routing.buses.len());
    // The folder feeds a bus that is not here.
    keys(&mut a, "Enter")?;
    settle(&mut a)?;
    assert_eq!(a.desk.dialog.as_ref().unwrap().purpose, Purpose::Bring);
    everywhere(&mut a, |_, _| {})?;
    keys(&mut a, "Esc")?;
    assert_eq!((steps(&a), a.now.session.routing.buses.len()), was);

    keys(&mut a, "Enter")?;
    keys(&mut a, "Right Enter")?;
    assert!(
        !a.overlay() && a.status.contains("Great room"),
        "{}",
        a.status
    );
    // Only the bus of the folder itself is new.
    assert_eq!(a.now.session.routing.buses.len(), was.1 + 1);
    assert_eq!(a.now.session.folders.last().unwrap().name, "Choir");
    a.action(Undo)?;
    assert_eq!(a.now.session.routing.buses.len(), was.1);

    keys(&mut a, "Enter Enter")?;
    assert_eq!(a.now.session.routing.buses.len(), was.1 + 2, "{}", a.status);
    let s = &a.now.session;
    let bus = s
        .routing
        .buses
        .iter()
        .find(|b| b.name == "Great room")
        .unwrap();
    let sends = s.tracks.iter().flat_map(|t| &t.lane.routing.sends);
    assert!(sends.map(|x| x.bus).any(|id| id == bus.id));
    // It is here now, so nobody asks again.
    keys(&mut a, "Enter")?;
    assert!(
        !a.overlay() && a.now.session.folders.len() == 2,
        "{}",
        a.status
    );
    shelf.untouched();
    Ok(())
}

#[test]
fn clips_and_scenes_go_where_they_are_dropped() -> Result<()> {
    let (shelf, mut a) = open()?;
    run(&mut a, "browse.inside")?;
    settle(&mut a)?;
    let carry = |a: &mut Studio, to: (f32, f32)| -> Result<()> {
        see(a);
        let row = inside(a).at - inside(a).top;
        let from = middle(find(a, Action::Library(Part::Row(row as u16))));
        a.press(from.0, from.1)?;
        a.motion(from.0 - 20., from.1);
        a.motion(to.0, to.1);
        see(a);
        a.release()?;
        settle(a)
    };
    a.now.session.tracks[1].lane.clips.truncate(1);
    type_new(&mut a, "low song")?;
    keys(&mut a, "Ctrl+Backspace")?;
    a.type_text("low at")?;
    assert!(matches!(here(&a).1, Thing::Clip(2, 0)), "{:?}", here(&a));
    see(&mut a);
    let to = at(&a, 48_000, 1);
    let (was, tracks) = (steps(&a), a.now.session.tracks.len());
    carry(&mut a, to)?;
    assert_eq!(
        (steps(&a), a.now.session.tracks.len()),
        (was + 1, tracks),
        "{}",
        a.status
    );
    assert_eq!(a.now.session.tracks[1].lane.clips.len(), 2);
    // Somewhere that takes nothing.
    see(&mut a);
    let title = find(&a, Action::Library(Part::Field));
    assert!(carry(&mut a, middle(title)).is_err());
    assert_eq!(steps(&a), was + 1);
    // Several that are marked go together.
    keys(&mut a, "Ctrl+Backspace")?;
    a.type_text("refrain")?;
    keys(&mut a, "Enter")?;
    settle(&mut a)?;
    let s = &a.now.session;
    let scene = (0..s.scene_count()).find(|j| s.scene(*j).name == "Refrain");
    let scene = scene.context("No scene")?;
    let low = s.tracks.iter().position(|t| t.lane.name == "Low").unwrap();
    assert!(s.tracks[low].lane.slot(scene).is_some());
    s.check_whole()?;
    shelf.untouched();
    Ok(())
}

#[test]
fn a_part_is_heard_as_it_is_there() -> Result<()> {
    let (shelf, mut a) = open()?;
    run(&mut a, "browse.inside")?;
    settle(&mut a)?;
    type_new(&mut a, "low")?;
    keys(&mut a, "Ctrl+Space")?;
    settle(&mut a)?;
    let show = a.browser.hear.made.take().context("Nothing made")??;
    let from = Session::open(&shelf.path)?;
    let mut alone = from.frame();
    let to = Aim {
        place: At {
            folder: 0,
            index: 0,
        },
        at: 0,
        track: None,
        slot: None,
        scene: 0,
    };
    alone.bring(&from, &[Thing::Track(2)], &[], to)?;
    assert!(render(&show.session)? == render(&alone)?);
    // A bus has nothing of its own.
    type_new(&mut a, "great")?;
    keys(&mut a, "Ctrl+Space")?;
    assert!(a.browser.hear.made.take().unwrap().is_err());
    shelf.untouched();
    Ok(())
}

#[test]
fn a_file_that_changes_or_goes_is_told() -> Result<()> {
    let (shelf, mut a) = open()?;
    run(&mut a, "browse.inside")?;
    settle(&mut a)?;
    let mut s = song()?;
    s.tracks[2].lane.name = "Lower".into();
    s.save(&shelf.path, true)?;
    type_new(&mut a, "low")?;
    let was = steps(&a);
    assert!(keys(&mut a, "Enter").is_err());
    settle(&mut a)?;
    assert_eq!((steps(&a), here(&a).0.as_str()), (was, "Lower"));
    std::fs::write(&shelf.path, b"TCSTUD01 but no more")?;
    assert!(keys(&mut a, "Enter").is_err());
    let _ = settle(&mut a);
    assert!(inside(&a).trouble.is_some());
    see(&mut a);
    std::fs::remove_file(&shelf.path)?;
    assert!(keys(&mut a, "Enter").is_err() && steps(&a) == was);
    keys(&mut a, "Esc")?;
    // Only projects have an inside.
    search(&mut a, "Drum machine")?;
    assert!(run(&mut a, "browse.inside").is_err());
    Ok(())
}

#[test]
fn it_is_drawn_at_every_size() -> Result<()> {
    let (_shelf, mut a) = open()?;
    see(&mut a);
    run(&mut a, "browse.inside")?;
    settle(&mut a)?;
    keys(&mut a, "Insert Insert")?;
    everywhere(&mut a, |hits, _| {
        let back = Action::Library(Part::Do(Key::Close));
        assert!(hits.iter().any(|h| h.action == back));
    })?;
    keys(&mut a, "Alt+W")?;
    assert!(a.browser_over() && a.browser.inside.is_some());
    everywhere(&mut a, |hits, _| {
        let use_ = Action::Library(Part::Do(Key::Use(false)));
        assert!(hits.iter().any(|h| h.action == use_));
    })?;
    // Somebody who is not here cannot have files opened.
    a.browser.far = true;
    assert!(a.inside_want(Want::Hear(Thing::Track(0))).is_err());
    Ok(())
}

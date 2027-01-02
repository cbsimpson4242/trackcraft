// SPDX-License-Identifier: GPL-3.0-or-later
//! Pages of remote controls for tracks, the project and kinds of devices, as
//! somebody at the program makes them, and the order that a controller follows.
use super::{
    pages::Kind,
    remote::{Level, Place},
    tests::Rig,
    *,
};
use crate::session::control::Strip;
use crate::studio::{controls::Sheet, lists, shell_tests::*};

/// Where a control of the Remotes page is.
fn spot(a: &mut Studio, label: &str) -> usize {
    a.refresh_tools(740.);
    let found = a.panel.tools.iter().position(|t| t.label == label);
    found.unwrap_or_else(|| panic!("no {label}"))
}
fn value(a: &mut Studio, label: &str) -> String {
    let i = spot(a, label);
    a.panel.tools[i].value.clone()
}
fn turn(a: &mut Studio, label: &str) -> Result<()> {
    let i = spot(a, label);
    click(a, Tool(i))?;
    go_on(a)
}
fn typed(a: &mut Studio, text: &str) -> Result<()> {
    a.type_text(text)?;
    key(a, "Enter")
}
fn names(a: &Studio, strip: Strip) -> Vec<String> {
    let pages = a.now.session.strip_pages(strip).iter();
    pages.map(|p| p.name.clone()).collect()
}
fn named(name: &str) -> session::control::Page {
    session::control::Page {
        name: name.into(),
        ..Default::default()
    }
}
/// A chain with three devices of sound on the first track, two of one kind.
fn song() -> Result<Studio> {
    use audio::sound::{Kind as K, Module};
    let mut a = Studio::new(None)?;
    let mut p = audio::sound::Patch {
        enabled: true,
        ..Default::default()
    };
    for (id, kind) in [K::ALL[0], K::ALL[0], K::ALL[1]].into_iter().enumerate() {
        let mut m = Module::new(kind);
        m.id = id as u16;
        p.modules.push(m);
    }
    a.now.session.tracks[0].lane.sound = p;
    Ok(a)
}
/// Put the knobs on a sound device by its number.
fn device(a: &mut Studio, id: u16) {
    let places = remote::places(&a.now.session.tracks[a.now.track].lane);
    let at = places.iter().position(|p| p.0 == Place::Module(id));
    a.control.focus = remote::Focus {
        device: at.expect("a device"),
        ..Default::default()
    };
}

#[test]
fn a_page_of_a_track_is_made_by_touching_controls() -> Result<()> {
    let mut a = song()?;
    let was = a.now.session.tracks[0].lane.volume;
    a.open_control(Kind::Remote)?;
    turn(&mut a, "Pages of")?;
    // A level without pages is shown all the same, and the knobs stay.
    while a.view_level() != Level::Strip {
        turn(&mut a, "Pages of")?;
    }
    assert_eq!(value(&mut a, "Knobs"), "None");
    assert_eq!(value(&mut a, "Made by"), "None yet");
    assert_eq!(a.remote_level(), Level::Device);
    let n = steps(&a);
    // The first knob, with the pointer: the fader does not move.
    turn(&mut a, "Touch")?;
    assert!(a.remote_catching().is_some());
    click(&mut a, Volume(0))?;
    assert!(a.remote_catching().is_none());
    assert_eq!(a.now.session.tracks[0].lane.volume, was);
    assert_eq!(steps(&a), n + 1, "one step");
    assert_eq!(a.sheet(), Some(Sheet::Remotes), "back on the page");
    assert_eq!(a.view_knob(0).unwrap().param, Param::Volume);
    assert_eq!(names(&a, Strip::Track(0)), ["Page 1"]);
    assert_eq!(a.remote_level(), Level::Strip, "the knobs follow");
    // The third one, with the keys, and a control of a device on another page.
    a.control.focus.slot = 2;
    key(&mut a, "Alt+C")?;
    a.open_device(1)?;
    a.refresh_tools(740.);
    let k = (0..a.panel.tools.len()).find(|&i| a.parameter(Tool(i)).is_some());
    a.panel.focus = k;
    let (owner, param) = a.focused_parameter().unwrap();
    assert!(
        matches!(param, Param::Module { module: 1, .. }),
        "{param:?}"
    );
    key(&mut a, "Ctrl+Shift+R")?;
    let r = a.view_knob(2).unwrap();
    assert_eq!((r.owner, r.param), (owner, param));
    assert_eq!(steps(&a), n + 2);
    // A control of another track does not belong there, and it goes on waiting.
    key(&mut a, "Alt+C")?;
    assert!(click(&mut a, Pan(1)).is_err());
    assert!(a.remote_catching().is_some());
    assert_eq!(steps(&a), n + 2);
    // The same key calls it off.
    a.open_control(Kind::Remote)?;
    see(&mut a);
    key(&mut a, "Alt+C")?;
    assert!(a.remote_catching().is_none());
    // Turning the knob moves the fader.
    let i = spot(&mut a, "1 Volume");
    a.adjust(i, 1)?;
    assert!(a.now.session.tracks[0].lane.volume > was);
    Ok(())
}

#[test]
fn everything_on_the_page_can_be_done_with_the_keys() -> Result<()> {
    let mut a = song()?;
    a.open_control(Kind::Remote)?;
    a.view_show(Level::Strip)?;
    let strip = Strip::Track(0);
    see(&mut a);
    key(&mut a, "Insert")?;
    // From the list with search.
    key(&mut a, "Alt+F")?;
    a.type_text("balance")?;
    let found = a.desk.palette.as_ref().unwrap().rows.len();
    a.type_text("\u{8}")?;
    key(&mut a, "Esc")?;
    key(&mut a, "Alt+F")?;
    a.type_text("volume")?;
    key(&mut a, "Enter")?;
    assert_eq!(a.view_knob(0).unwrap().param, Param::Volume, "{found}");
    key(&mut a, "Alt+Right")?;
    assert!(a.view_knob(0).is_none());
    assert_eq!(a.view_knob(1).unwrap().param, Param::Volume);
    assert_eq!(a.control.focus.slot, 1, "the choice goes along");
    key(&mut a, "Alt+Shift+R")?;
    typed(&mut a, "Loud")?;
    see(&mut a);
    assert_eq!(a.view_knob(1).unwrap().name, "Loud");
    key(&mut a, "Alt+R")?;
    typed(&mut a, "Mix")?;
    see(&mut a);
    key(&mut a, "Alt+G")?;
    typed(&mut a, "Mix, Perform , mix")?;
    let page = a.now.session.strip_pages(strip)[0].clone();
    assert_eq!((page.name.as_str(), page.tags.len()), ("Mix", 2));
    assert_eq!(page.tags, ["mix", "perform"]);
    // A second one, a copy, and another order.
    key(&mut a, "Insert")?;
    key(&mut a, "Alt+R")?;
    typed(&mut a, "Other")?;
    see(&mut a);
    key(&mut a, "Page Up")?;
    key(&mut a, "Shift+Insert")?;
    assert_eq!(names(&a, strip), ["Mix", "Mix 2", "Other"]);
    key(&mut a, "Alt+Page Down")?;
    assert_eq!(names(&a, strip), ["Mix", "Other", "Mix 2"]);
    assert!(key(&mut a, "Alt+Page Down").is_err() || names(&a, strip)[2] == "Mix 2");
    key(&mut a, "Alt+Page Up")?;
    key(&mut a, "Alt+Page Up")?;
    assert_eq!(names(&a, strip), ["Mix 2", "Mix", "Other"]);
    let n = steps(&a);
    key(&mut a, "Shift+Delete")?;
    assert_eq!(names(&a, strip), ["Mix", "Other"]);
    a.control.focus.slot = 1;
    key(&mut a, "Delete")?;
    assert!(a.view_knob(1).is_none());
    assert_eq!(steps(&a), n + 2);
    key(&mut a, "Ctrl+Z")?;
    key(&mut a, "Ctrl+Z")?;
    assert_eq!(names(&a, strip), ["Mix 2", "Mix", "Other"]);
    Ok(())
}

#[test]
fn the_letters_of_the_piano_take_none_of_these_keys() {
    let list = &commands::registry().list;
    let mine = list
        .iter()
        .filter(|c| c.context == commands::Context::Sheet(Sheet::Remotes));
    let mut n = 0;
    for c in mine {
        n += 1;
        assert!(
            !net::host::allowed(&c.id),
            "{}: pages can be kept in a file",
            c.id
        );
        for k in &c.defaults {
            let k = k.to_string();
            assert!(k.contains('+') || k.len() > 1, "{}: {k}", c.id);
        }
    }
    assert!(n >= 15);
    // Going from page to page is for controllers, wherever they are.
    for id in ["next-page", "previous-page", "next-level", "previous-level"] {
        assert!(net::host::allowed(&format!("remote.{id}")), "{id}");
    }
}

#[test]
fn a_project_has_any_number_of_pages_that_reach_everything() -> Result<()> {
    let mut a = song()?;
    a.open_control(Kind::Remote)?;
    a.view_show(Level::Project)?;
    // It begins with the page that makes itself, as the project always had one.
    let first = a.level_pages(Level::Project);
    assert!(!first.is_empty());
    assert_eq!(a.view_source(), "Automatic");
    let before = a.now.clone();
    a.remote_add()?;
    a.control.focus.slot = 0;
    a.remote_put(Owner::Track(1), Param::Volume)?;
    a.control.focus.slot = 1;
    let bus = a.now.session.routing.add("Echo")?;
    a.remote_put(Owner::Bus(bus), Param::Volume)?;
    let pages = a.now.session.strip_pages(Strip::Project).to_vec();
    assert_eq!(pages.len(), first.len() + 1);
    // A new page comes behind the one on show.
    assert_eq!((&pages[0], &pages[2..]), (&first[0], &first[1..]));
    let (x, y) = (a.view_knob(0).unwrap(), a.view_knob(1).unwrap());
    assert_eq!((x.owner, y.owner), (Owner::Track(1), Owner::Bus(bus)));
    // The page says whose they are.
    let whose = a.now.session.tracks[1].lane.name.clone();
    spot(&mut a, &format!("1 {whose} Volume"));
    spot(&mut a, "2 Echo Volume");
    // They are the same on every track, and follow the one that they name.
    a.action(Select(2))?;
    assert_eq!(a.remote(0).unwrap().owner, Owner::Track(1));
    a.control_set(Aim::Param(x.owner, x.param), 0.25, Duration::ZERO);
    assert!((a.remote(0).unwrap().value - 0.25).abs() < 1e-3);
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("x.tcs");
    a.now.session.save(&path, false)?;
    let back = Session::open(&path)?;
    assert_eq!(back.strip_pages(Strip::Project), pages);
    drop(before);
    Ok(())
}

#[test]
fn an_old_project_with_the_one_page_opens_and_saves_as_it_was() -> Result<()> {
    // Written as the program did when the project had one book for one place.
    let mut a = song()?;
    a.now.session.routing.master.remotes.0 = vec![session::control::Page {
        name: "Mine".into(),
        slots: std::array::from_fn(|i| {
            (i == 2).then(|| session::control::Slot {
                name: "Fade".into(),
                ..session::control::Slot::new(Param::Crossfade)
            })
        }),
        ..Default::default()
    }];
    let dir = tempfile::tempdir()?;
    let (one, two) = (dir.path().join("a.tcs"), dir.path().join("b.tcs"));
    a.now.session.save(&one, false)?;
    let bytes = std::fs::read(&one)?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let old = r#"{"name":"Fade","param":"Crossfade"}"#;
    assert!(
        text.contains(old),
        "the slot has the words that it always had"
    );
    let back = Session::open(&one)?;
    back.save(&two, false)?;
    assert!(std::fs::read(&two)? == bytes);
    // It is the first of the pages of the project, and in its old place too.
    a.now.session = back;
    a.view_show(Level::Project)?;
    assert_eq!(a.view_page().unwrap().0.name, "Mine");
    assert_eq!(a.view_knob(2).unwrap().name, "Fade");
    let places = remote::places(&a.now.session.tracks[0].lane);
    let at = places.iter().position(|p| p.0 == Place::Project).unwrap();
    a.control.focus = remote::Focus {
        device: at,
        ..Default::default()
    };
    assert_eq!(a.remote(2).unwrap().name, "Fade");
    a.remote_add()?;
    assert_eq!(names(&a, Strip::Project), ["Mine", "Page 2"]);
    Ok(())
}

#[test]
fn folders_and_buses_have_pages() -> Result<()> {
    let mut a = song()?;
    let bus = a.now.session.routing.add("Echo")?;
    a.pick_tracks(vec![1, 2]);
    a.group_tracks()?;
    let folder = a
        .arrange
        .folder
        .or(a.now.session.folders.first().map(|f| f.id));
    let folder = folder.context("no folder")?;
    a.pick_folder(folder);
    assert_eq!(a.remote_strip(), Strip::Folder(folder));
    a.view_show(Level::Strip)?;
    a.remote_put(Owner::Track(2), Param::Balance)?;
    assert!(a.remote_put(Owner::Track(0), Param::Balance).is_err());
    assert_eq!(a.remote(0).unwrap().owner, Owner::Track(2));
    // The inspector lists them, and opens the page.
    a.layout.show_side(true);
    see(&mut a);
    let row = a.inspector.rows.iter().position(|r| r.label == "Page 1");
    a.inspector.at = row.context("no row for the page")?;
    a.inspector.focus = true;
    a.inspect_open()?;
    assert_eq!(
        (a.sheet(), a.view_level()),
        (Some(Sheet::Remotes), Level::Strip)
    );
    // The track beside it has none, and a bus is chosen on the page.
    a.arrange.folder = None;
    a.action(Select(0))?;
    assert_eq!(a.remote_strip(), Strip::Track(0));
    for _ in 0..9 {
        if a.remote_strip() == Strip::Bus(bus) {
            break;
        }
        a.strip_step(1)?;
    }
    assert_eq!(a.remote_strip(), Strip::Bus(bus));
    a.remote_put(Owner::Bus(bus), Param::Volume)?;
    assert_eq!(a.now.session.strip_pages(Strip::Bus(bus)).len(), 1);
    assert_eq!(a.remote(0).unwrap().owner, Owner::Bus(bus));
    // Another selection lets go of it.
    a.action(Select(1))?;
    assert_eq!(a.remote_strip(), Strip::Track(1));
    Ok(())
}

#[test]
fn pages_for_a_kind_of_device_are_on_every_one_without_its_own() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = song()?;
    a.load_control(Some(dir.path().into()));
    let file = dir.path().join("remotes.json");
    device(&mut a, 0);
    let plain = a.device_pages(0, Place::Module(1));
    a.open_control(Kind::Remote)?;
    a.view_show(Level::Kind)?;
    assert!(!file.exists(), "looking makes nothing");
    let (n, id) = (steps(&a), a.now.id);
    a.remote_rename(false, "For all")?;
    a.control.focus.slot = 0;
    a.remote_choose(1)?;
    a.remote_rename(true, "Bite")?;
    a.remote_tag("envelope")?;
    assert_eq!((steps(&a), a.now.id), (n, id), "the project is as it was");
    assert!(file.exists());
    // The other one of the kind shows them with its own settings.
    let (pages, source) = a.device_pages(0, Place::Module(1));
    assert_eq!(source, remote::Source::Kind);
    assert_eq!(
        (pages[0].name.as_str(), pages.len()),
        ("For all", plain.0.len())
    );
    let slot = pages[0].slots[0].clone().unwrap();
    assert!(matches!(slot.param, Param::Module { module: 1, .. }));
    assert_eq!(slot.name, "Bite");
    assert_eq!(a.device_pages(0, Place::Module(2)).1, remote::Source::Made);
    // Which one applies is said.
    device(&mut a, 1);
    let kind = a.kind_of(0, Place::Module(1)).unwrap().name;
    assert_eq!(value(&mut a, "Made by"), format!("For every {kind}"));
    // Its own go first, and start from these.
    a.remote_rename(false, "Only mine")?;
    assert_eq!(value(&mut a, "Made by"), "This device's own");
    assert_eq!(a.remote_page().unwrap().0.name, "Only mine");
    assert_eq!(a.device_pages(0, Place::Module(0)).0[0].name, "For all");
    a.remote_reset()?;
    assert_eq!(a.remote_page().unwrap().0.name, "For all");
    // Another start of the program, and another project.
    let mut b = song()?;
    b.load_control(Some(dir.path().into()));
    device(&mut b, 0);
    assert_eq!(b.remote_page().unwrap().0.name, "For all");
    assert_eq!(b.remote(0).unwrap().name, "Bite");
    b.view_show(Level::Kind)?;
    b.remote_reset()?;
    assert_eq!(b.device_pages(0, Place::Module(1)), plain);
    // What another version wrote is kept, and a broken file stops nothing.
    std::fs::write(
        &file,
        r#"{"kinds":[{"kind":"sound:Later","pages":[],"new":1}]}"#,
    )?;
    b.kinds_load();
    b.remote_rename(false, "Again")?;
    let text = std::fs::read_to_string(&file)?;
    assert!(
        text.contains("sound:Later") && text.contains("Again"),
        "{text}"
    );
    std::fs::write(&file, "nonsense")?;
    b.kinds_load();
    assert!(b.status.contains("could not be read"), "{}", b.status);
    assert!(file.with_extension("json.old").exists());
    Ok(())
}

#[test]
fn there_are_pages_for_every_kind_that_can_have_them() -> Result<()> {
    let mut a = song()?;
    for (kind, id) in audio::sound::Kind::ALL.into_iter().zip(0..) {
        let mut m = audio::sound::Module::new(kind);
        m.id = id;
        a.now.session.tracks[0].lane.sound.modules = vec![m];
        let place = Place::Module(id);
        let made = a.device_pages(0, place).0;
        a.kind_store(0, place, made.clone())?;
        let (pages, source) = a.device_pages(0, place);
        assert_eq!(source, remote::Source::Kind, "{kind:?}");
        assert_eq!(pages, made, "{kind:?}");
    }
    for kind in audio::instruments::Kind::ALL {
        let mut seq = session::Sequence::new(120, 1);
        seq.play_with(audio::instruments::factory(kind).remove(0));
        let t = session::sequence::instrument_track("I".into(), seq, 0, vec![]);
        let Ok(t) = t else { continue };
        a.now.session.tracks[0] = t;
        let made = a.device_pages(0, Place::Instrument).0;
        a.kind_store(0, Place::Instrument, made.clone())?;
        assert_eq!(a.device_pages(0, Place::Instrument).0, made, "{kind:?}");
    }
    Ok(())
}

#[test]
fn knobs_go_from_device_to_kind_to_track_to_project() -> Result<()> {
    let mut a = song()?;
    device(&mut a, 0);
    let made = a.remote_pages().len();
    // Without any others the pages of the device go round, as they always did.
    for _ in 0..made {
        a.remote_turn(1)?;
    }
    assert_eq!(
        (a.remote_level(), a.remote_page().unwrap().1),
        (Level::Device, 0)
    );
    assert!(a.remote_level_step(1).is_err());
    let own = named("Own");
    a.now.session.tracks[0].lane.sound.remotes.0 = vec![own];
    let place = Place::Module(0);
    let kind = a.device_pages(0, Place::Module(1)).0[..1].to_vec();
    a.kind_store(0, place, kind)?;
    for (strip, all) in [
        (Strip::Track(0), ["T1", "T2"]),
        (Strip::Project, ["P1", "P2"]),
    ] {
        let pages = all.map(named).to_vec();
        a.now.session.with_pages(strip, |p| *p = pages);
    }
    let mut seen = vec![];
    for _ in 0..7 {
        seen.push((a.remote_level(), a.remote_page().unwrap().1));
        a.remote_turn(1)?;
    }
    use Level::{Device, Kind, Project, Strip as OfTrack};
    let order = [
        (Device, 0),
        (Kind, 0),
        (OfTrack, 0),
        (OfTrack, 1),
        (Project, 0),
        (Project, 1),
    ];
    assert_eq!(seen[..6], order);
    assert_eq!(seen[6], (Device, 0), "and round again");
    // The same way back.
    a.remote_turn(-1)?;
    a.remote_turn(-1)?;
    for want in order.iter().rev().cycle().take(8) {
        assert_eq!((a.remote_level(), a.remote_page().unwrap().1), *want);
        a.remote_turn(-1)?;
    }
    // Level by level.
    device(&mut a, 0);
    for want in [Kind, OfTrack, Project, Device] {
        a.remote_level_step(1)?;
        assert_eq!(a.remote_level(), want);
    }
    // A device whose pages are those for its kind has them once.
    device(&mut a, 1);
    a.remote_level_step(1)?;
    assert_eq!(a.remote_level(), OfTrack);
    // A track without pages gives the knobs back to its device.
    a.action(Select(1))?;
    assert_eq!(a.remote_level(), Device);
    Ok(())
}

#[test]
fn pages_are_found_by_their_tags() -> Result<()> {
    let mut a = song()?;
    let tagged = |name: &str, tags: &[&str]| session::control::Page {
        tags: tags.iter().map(|t| t.to_string()).collect(),
        ..named(name)
    };
    a.now.session.with_pages(Strip::Track(0), |p| {
        *p = vec![tagged("One", &["mix"]), tagged("Two", &["perform", "mix"])]
    });
    a.now
        .session
        .with_pages(Strip::Project, |p| *p = vec![tagged("Three", &["perform"])]);
    let name = |a: &Studio| a.remote_page().unwrap().0.name;
    a.remote_tagged("Mix")?;
    assert_eq!(name(&a), "One");
    a.remote_tagged("mix")?;
    assert_eq!(name(&a), "Two", "the next one that has it");
    a.remote_tagged("mix")?;
    assert_eq!(name(&a), "One");
    a.remote_tagged("perform")?;
    assert_eq!(name(&a), "Two");
    a.remote_tagged("perform")?;
    assert_eq!(
        (name(&a), a.remote_level()),
        ("Three".into(), Level::Project)
    );
    assert!(a.remote_tagged("envelope").is_err());
    assert_eq!(name(&a), "Three", "nothing moves then");
    // The list of pages, all and by a tag.
    let shown = |a: &Studio| {
        let all = a.list_entries(lists::Scope::Remotes);
        all.into_iter().map(|e| e.name).collect::<Vec<_>>()
    };
    let all = shown(&a).len();
    assert!(all > 3);
    a.open_control(Kind::Remote)?;
    turn(&mut a, "Only tag")?;
    assert_eq!(value(&mut a, "Only tag"), "mix");
    assert_eq!(shown(&a), ["One", "Two"]);
    turn(&mut a, "Only tag")?;
    assert_eq!(shown(&a), ["Two", "Three"]);
    a.show_list(lists::Scope::Remotes)?;
    key(&mut a, "Enter")?;
    assert_eq!(name(&a), "Two");
    turn(&mut a, "Only tag")?;
    assert_eq!(shown(&a).len(), all);
    // Typing a tag finds its pages, too.
    a.show_list(lists::Scope::Remotes)?;
    a.type_text("perform")?;
    assert_eq!(a.desk.palette.as_ref().unwrap().rows.len(), 2);
    Ok(())
}

#[test]
fn learned_knobs_turn_what_the_page_is_on() -> Result<()> {
    let mut r = Rig::new(song()?, &[("keys", "Keys")])?;
    r.control.ports.setup_mut("keys").roles.surface = true;
    r.tick()?;
    r.view_show(Level::Project)?;
    r.remote_add()?;
    r.control.focus.slot = 0;
    r.remote_put(Owner::Track(2), Param::Balance)?;
    r.open_control(Kind::Remote)?;
    turn(&mut r.a, "Learn knob")?;
    r.send_from("keys", &[0xb0, 20, 60])?;
    r.control.fresh = None;
    let before = r.now.session.tracks[2].lane.pan;
    // It waits for the knob to come by, like any that was learned.
    r.send_from("keys", &[0xb0, 20, 0])?;
    r.send_from("keys", &[0xb0, 20, 127])?;
    assert!(r.now.session.tracks[2].lane.pan > before);
    Ok(())
}

#[test]
fn the_page_has_room_at_every_size_and_scale() -> Result<()> {
    for size in [(1160, 740), (1440, 900), (928, 592)] {
        let mut a = song()?;
        a.open_control(Kind::Remote)?;
        a.view_show(Level::Strip)?;
        a.remote_put(Owner::Track(0), Param::Volume)?;
        a.remote_tag("mix, perform")?;
        look(&mut a, size);
        let n = a.panel.tools.len();
        let all: Vec<Hit> = (0..n)
            .filter_map(|i| a.hits.iter().rfind(|h| h.action == Tool(i)).copied())
            .collect();
        assert_eq!(all.len(), n, "{size:?}");
        for (i, x) in all.iter().enumerate() {
            assert!(x.x >= 0. && x.x + x.w <= size.0 as f32 && x.y + x.h <= size.1 as f32);
            for y in &all[i + 1..] {
                let apart = x.x + x.w <= y.x + 0.1
                    || y.x + y.w <= x.x + 0.1
                    || x.y + x.h <= y.y + 0.1
                    || y.y + y.h <= x.y + 0.1;
                assert!(apart, "{size:?}: {x:?} covers {y:?}");
            }
        }
    }
    Ok(())
}
/// As the help says.
#[test]
fn alt_and_a_click_show_the_curve_of_a_knob() -> Result<()> {
    let mut a = song()?;
    a.open_control(Kind::Remote)?;
    a.view_show(Level::Strip)?;
    a.remote_put(Owner::Track(0), Param::Volume)?;
    see(&mut a);
    let knob = (0..a.panel.tools.len()).map(Tool).find(|t| a.parameter(*t).is_some());
    let knob = knob.context("a knob")?;
    hold(&mut a, "Alt");
    click(&mut a, knob)?;
    hold(&mut a, "");
    assert_eq!(a.tab, Tab::Tools(10), "{}", a.status);
    assert_eq!((a.curve_owner(), a.curve_param()), (Owner::Track(0), Some(Param::Volume)));
    Ok(())
}

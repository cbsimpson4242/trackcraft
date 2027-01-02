// SPDX-License-Identifier: GPL-3.0-or-later
//! Pages of remote controls of tracks, folders, buses and the project: what
//! their knobs are on goes along with whatever is done to it.
use super::*;
use crate::session::{
    control::{Page, Strip, Whose, SLOTS},
    folders::Place,
    rig,
};

/// Pages with every setting that they can hold.
fn fill(s: &mut Session, strip: Strip) {
    let all: Vec<(Owner, Param)> = s
        .strip_owners(strip)
        .into_iter()
        .flat_map(|o| auto::list(s, o).into_iter().map(move |p| (o, p)))
        .collect();
    let slots: Vec<_> = all
        .iter()
        .map(|(o, p)| s.slot_for(strip, *o, p).unwrap())
        .collect();
    let page = |(n, some): (usize, &[_])| Page {
        name: format!("Page {n}"),
        slots: std::array::from_fn(|i| some.get(i).cloned()),
        tags: vec!["all".into()],
        ..Page::default()
    };
    let pages = slots.chunks(SLOTS).enumerate().map(page).collect();
    s.with_pages(strip, |all| *all = pages).unwrap();
}
/// What each place is on: the name of the setting, and where it stands.
fn knobs(s: &Session, strip: Strip) -> Vec<Option<(String, f32)>> {
    let slots = s.strip_pages(strip).iter().flat_map(|p| p.slots.iter());
    slots
        .map(|slot| {
            let slot = slot.as_ref()?;
            let owner = s.slot_owner(strip, slot)?;
            let name = auto::info(s, owner, &slot.param)?.name;
            Some((name, auto::read(s, owner, &slot.param)?))
        })
        .collect()
}
fn some(all: &[Option<(String, f32)>]) -> usize {
    all.iter().flatten().count()
}
/// The file as text.
fn text(s: &Session) -> String {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("x.tcs");
    s.save(&path, false).unwrap();
    String::from_utf8_lossy(&std::fs::read(path).unwrap()).into_owned()
}
fn reopened(s: &Session) -> Session {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("x.tcs");
    s.save(&path, false).unwrap();
    let back = Session::open(&path).unwrap();
    // It writes the same once more.
    let again = dir.path().join("y.tcs");
    back.save(&again, false).unwrap();
    assert!(std::fs::read(path).unwrap() == std::fs::read(again).unwrap());
    back
}
/// Two tracks in a folder and one outside, with a return beside them.
fn song() -> Session {
    let mut s = everything();
    s.tracks.push(keys());
    s.tracks.push(tone(0.1));
    s.tracks[1].lane.name = "Second".into();
    s.fold_tracks(&[0, 1], "Both").unwrap();
    s
}
const END: Place = Place {
    folder: 0,
    index: 0,
};

#[test]
fn pages_of_everything_are_saved_and_leave_no_trace_when_they_go() {
    let mut s = song();
    let folder = Strip::Folder(s.folders[0].id);
    let hall = Strip::Bus(
        s.routing
            .buses
            .iter()
            .find(|b| b.name == "Hall")
            .unwrap()
            .id,
    );
    let bare = text(&s);
    for word in ["\"tags\"", "\"of\"", "\"guests\""] {
        assert!(!bare.contains(word), "{word}");
    }
    let all = [Strip::Track(0), folder, hall, Strip::Project];
    for strip in all {
        assert!(s.strip_pages(strip).is_empty());
        fill(&mut s, strip);
        let now = knobs(&s, strip);
        assert!(some(&now) > 4, "{strip:?}");
        assert_eq!(
            some(&now),
            s.strip_pages(strip)
                .iter()
                .flat_map(|p| p.slots.iter().flatten())
                .count()
        );
    }
    // The bus of a folder has no pages beside those of the folder.
    let bus = Strip::Bus(s.folders[0].bus);
    assert_eq!(s.strip_pages(bus), s.strip_pages(folder));
    let back = reopened(&s);
    for strip in all {
        assert_eq!(back.strip_pages(strip), s.strip_pages(strip), "{strip:?}");
        assert_eq!(knobs(&back, strip), knobs(&s, strip), "{strip:?}");
        let text = text(&back);
        assert!(!text.contains("guests"));
    }
    // The song sounds as before, and is the same again without them. A page of
    // the strip alone gives nothing a number.
    let mut plain = song();
    same_sound(&plain, &s, "pages");
    let slot = plain.slot_for(Strip::Track(0), T, &Param::Volume).unwrap();
    assert_eq!(slot.of, None);
    let mut page = Page::default();
    page.slots[2] = Some(slot);
    plain.with_pages(Strip::Track(0), |p| p.push(page.clone()));
    plain.with_pages(hall, |p| p.push(page));
    assert_ne!(text(&plain), bare);
    plain.with_pages(Strip::Track(0), |p| p.clear());
    plain.with_pages(hall, |p| p.clear());
    assert_eq!(text(&plain), bare);
}

#[test]
fn a_page_says_what_is_out_of_its_reach() {
    let mut s = song();
    let folder = Strip::Folder(s.folders[0].id);
    let hall = s
        .routing
        .buses
        .iter()
        .find(|b| b.name == "Hall")
        .unwrap()
        .id;
    let volume = |s: &mut Session, strip, owner| s.slot_for(strip, owner, &Param::Volume);
    assert!(volume(&mut s, Strip::Track(0), Owner::Track(1)).is_err());
    assert!(volume(&mut s, folder, Owner::Track(2)).is_err());
    assert!(volume(&mut s, Strip::Bus(hall), Owner::Track(0)).is_err());
    let slot = volume(&mut s, folder, Owner::Track(1)).unwrap();
    assert!(matches!(slot.of, Some(Whose::Track(id)) if id != 0));
    assert_eq!(s.slot_owner(folder, &slot), Some(Owner::Track(1)));
    // It stays on this track, wherever that goes.
    s.move_tracks(
        &[1],
        Place {
            folder: 0,
            index: 3,
        },
    )
    .unwrap();
    let at = s.tracks.iter().position(|t| t.lane.name == "Second");
    assert_eq!(s.slot_owner(folder, &slot), at.map(Owner::Track));
    s.remove_rows(&[at.unwrap()], &[]).unwrap();
    assert_eq!(s.slot_owner(folder, &slot), None);
}

#[test]
fn knobs_follow_devices_that_move() {
    let mut s = song();
    let folder = Strip::Folder(s.folders[0].id);
    let all = [Strip::Track(0), folder, Strip::Project];
    for strip in all {
        fill(&mut s, strip);
    }
    let before = all.map(|x| knobs(&s, x));
    // The instrument goes into a container, and everything about it goes along.
    let mut deep = s.clone();
    assert!(deep.lend_slots(0));
    assert!(!deep.lend_slots(0), "nobody lends them twice");
    let cell = deep.tracks[0].enclose(rig::Kind::Layers);
    let cell = cell.unwrap();
    deep.return_slots(0);
    assert!(deep.tracks[0].lane.rigged().unwrap().cell(cell).is_some());
    for (strip, before) in all.iter().zip(&before) {
        let after = knobs(&deep, *strip);
        // The names of what is in there can say where it is.
        assert_eq!(some(&after), some(before), "{strip:?}");
        for (a, b) in after.iter().flatten().zip(before.iter().flatten()) {
            assert_eq!(a.1, b.1, "{strip:?}: {} and {}", a.0, b.0);
        }
        assert_eq!(knobs(&reopened(&deep), *strip), after);
    }
    // And out of it again.
    deep.lend_slots(0);
    deep.tracks[0].disclose().unwrap();
    deep.return_slots(0);
    assert_eq!(all.map(|x| knobs(&deep, x)), before);
}

#[test]
fn knobs_of_a_device_that_goes_are_empty() {
    let mut s = song();
    for strip in [Strip::Track(0), Strip::Project] {
        fill(&mut s, strip);
    }
    let count = |s: &Session, f: &dyn Fn(&Param) -> bool| {
        [Strip::Track(0), Strip::Project].map(|x| {
            let pages = s
                .strip_pages(x)
                .iter()
                .flat_map(|p| p.slots.iter().flatten());
            pages.filter(|x| f(&x.param)).count()
        })
    };
    let drive = |p: &Param| matches!(p, Param::Insert { fx: Fx::Drive, .. });
    let delay = |p: &Param| matches!(p, Param::Insert { fx: Fx::Delay, .. });
    let (d, e) = (count(&s, &drive), count(&s, &delay));
    assert!(d[0] > 0 && d[1] >= d[0] && e[0] > 0);
    // Another delay in the place of the old one takes over its knobs, and one of
    // another kind only what it has as well.
    let rack = s.rack(T, Which::Insert(1)).unwrap();
    let old = Which::Insert(1);
    let mut same = s.clone();
    same.put_rack(T, &rack, Put::Instead { old, keep: true })
        .unwrap();
    assert_eq!(count(&same, &delay), e);
    assert_eq!(count(&same, &drive), d);
    assert_eq!(
        some(&knobs(&same, Strip::Project)),
        some(&knobs(&s, Strip::Project))
    );
    let mut none = s.clone();
    none.put_rack(
        T,
        &rack,
        Put::Instead {
            old: Which::Insert(0),
            keep: false,
        },
    )
    .unwrap();
    assert_eq!(count(&none, &drive), [0, 0]);
    let now = none.strip_pages(Strip::Track(0));
    assert_eq!(now.len(), s.strip_pages(Strip::Track(0)).len());
    assert!(reopened(&none).strip_pages(Strip::Track(0)) == now);
}

#[test]
fn copies_of_tracks_and_folders_have_knobs_on_their_own_settings() {
    let mut s = song();
    let id = s.folders[0].id;
    for strip in [Strip::Track(0), Strip::Folder(id), Strip::Project] {
        fill(&mut s, strip);
    }
    let whole = knobs(&s, Strip::Folder(id));
    let track = knobs(&s, Strip::Track(0));
    let project = knobs(&s, Strip::Project);
    // In the same project.
    let mut twice = s.clone();
    twice.duplicate_rows(&[], Some(id)).unwrap();
    let copy = twice.folders.iter().find(|f| f.id != id).unwrap().id;
    assert_eq!(knobs(&twice, Strip::Folder(copy)), whole);
    assert_eq!(knobs(&twice, Strip::Project), project);
    let first = twice.folder_tracks(copy).start;
    assert_eq!(knobs(&twice, Strip::Track(first)), track);
    twice.tracks[first].lane.volume = 0.125;
    let there = |s: &Session, strip| {
        let all = s
            .strip_pages(strip)
            .iter()
            .flat_map(|p| p.slots.iter().flatten());
        let mut owners: Vec<_> = all.map(|x| s.slot_owner(strip, x).unwrap()).collect();
        owners.dedup();
        owners
    };
    let own = there(&twice, Strip::Folder(copy));
    assert!(
        own.contains(&Owner::Track(first)) && !own.contains(&Owner::Track(0)),
        "{own:?}"
    );
    assert_eq!(knobs(&twice, Strip::Folder(id)), whole);
    // In another one, where the numbers are taken by others.
    let what = s.lift_tracks(&[], &[id]).unwrap();
    let mut other = Session::default();
    for name in ["A", "B", "C"] {
        other.routing.add(name).unwrap();
        other.tracks.push(keys());
        let at = other.tracks.len() - 1;
        audio::routing::track_key(&mut other, at).unwrap();
    }
    let (at, _) = other.drop_tracks(&what, END, false).unwrap();
    let there_id = other.folders[0].id;
    let (now, then) = (knobs(&other, Strip::Folder(there_id)), &whole);
    // There is no hall in there, so sends to it are the only thing missing,
    // with the one route that moves them.
    let amounts =
        |all: &[Option<(String, f32)>]| all.iter().flatten().filter(|x| x.0 == "There").count();
    let hall = |all: &[Option<(String, f32)>]| {
        let there = |x: &&(String, f32)| !x.0.contains("Hall") && x.0 != "There";
        all.iter()
            .flatten()
            .filter(there)
            .cloned()
            .collect::<Vec<_>>()
    };
    assert_eq!(amounts(&now) + 1, amounts(then));
    assert_eq!(hall(&now), hall(then));
    assert!(there(&other, Strip::Folder(there_id)).contains(&Owner::Track(at)));
    assert_eq!(hall(&knobs(&other, Strip::Track(at))), hall(&track));
    assert_eq!(knobs(&reopened(&other), Strip::Folder(there_id)), now);
}

#[test]
fn a_preset_of_a_track_brings_its_pages() {
    let mut s = song();
    fill(&mut s, Strip::Track(0));
    let track = knobs(&s, Strip::Track(0));
    let content = Content::Track(Box::new(TrackSound::of(&s, 0).unwrap()));
    let Content::Track(t) = through(&content) else {
        panic!("no track");
    };
    let mut new = Session::default();
    new.routing.add("Other").unwrap();
    new.routing.add("Hall").unwrap();
    let (at, _) = new.put_track(&t, END).unwrap();
    let pages = new.strip_pages(Strip::Track(at));
    assert_eq!(pages.len(), s.strip_pages(Strip::Track(0)).len());
    assert_eq!(pages[0].tags, ["all"]);
    let now = knobs(&new, Strip::Track(at));
    // The macros of an older sound are modulators with their names there.
    let today = |x: &Option<(String, f32)>| {
        let x = x.clone()?;
        Some(if x.0.starts_with("Macro ") { ("Value".into(), x.1) } else { x })
    };
    for (i, (a, b)) in now.iter().zip(&track).enumerate() {
        assert_eq!(*a, today(b), "place {i}");
    }
    let named = &new.tracks[at].lane.modulation.list;
    assert!(named.iter().any(|m| m.name == "Macro 1"));
    assert_eq!(knobs(&reopened(&new), Strip::Track(at)), now);
    // One without pages is written as it always was.
    let bare = Content::Track(Box::new(TrackSound::of(&song(), 0).unwrap()));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.tcpreset");
    let p = Preset::new(About::named("One"), &bare).unwrap();
    p.write(&path, false).unwrap();
    let text = String::from_utf8_lossy(&std::fs::read(&path).unwrap()).into_owned();
    assert!(!text.contains("strands"), "{text}");
}

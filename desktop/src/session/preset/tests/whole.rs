// SPDX-License-Identifier: GPL-3.0-or-later
//! Track presets that keep their clips, and folders with everything in them.
use super::*;
use crate::session::{folders::Place, piece::Keep, preset::whole::Whole};

const HERE: Place = Place {
    folder: 0,
    index: 0,
};
/// Audio in three clips of a long recording with a curve, a line of notes, and
/// a folder around both, which a track by itself follows.
fn song() -> Session {
    let mut s = with(tone(4.));
    s.tracks.push(keys());
    s.tracks.push(tone(0.5));
    for (t, name) in s.tracks.iter_mut().zip(["Voice", "Line", "Low"]) {
        t.lane.name = name.into();
    }
    let whole = s.tracks[0].lane.clips[0].clone();
    let cut = |start, offset, len| Clip {
        start,
        offset,
        len,
        ..whole.clone()
    };
    s.tracks[0].lane.clips = vec![
        cut(0, 90_000, 9_000),
        cut(12_000, 20_000, 7_000),
        cut(24_000, 95_000, 9_000),
    ];
    let line = vec![
        Point::new(0, 0.1, Shape::Linear),
        Point::new(30_000, 0.6, Shape::Hold),
    ];
    auto::store(&mut s, T, &Param::Gain, line).unwrap();
    s.fold_tracks(&[0, 1], "Choir").unwrap();
    s
}
fn all_of(s: &Session, tracks: &[usize], folders: &[u16], keep: Keep) -> Whole {
    Whole::of(s, tracks, folders, keep).unwrap()
}
fn back(w: Whole) -> Whole {
    match through(&Content::Whole(Box::new(w))) {
        Content::Whole(w) => *w,
        _ => panic!("no tracks"),
    }
}
/// The song with nothing in it, at its tempo.
fn bare(s: &Session) -> Session {
    s.frame()
}

#[test]
fn a_folder_comes_back_with_its_tracks_and_what_they_play() {
    let s = song();
    let id = s.folders[0].id;
    let w = back(all_of(&s, &[], &[id], Keep::ALL));
    // Only what the clips play is in the file, once.
    assert_eq!(w.piece.tracks[0].media.frames, 7_000 + 14_000);
    let mut there = bare(&s);
    let new = w.put(&mut there, HERE).unwrap();
    assert_eq!((new.tracks.len(), new.lost.len()), (2, 0));
    assert_eq!(there.folder(new.folder.unwrap()).unwrap().name, "Choir");
    let mut alone = s.clone();
    alone.remove_rows(&[2], &[]).unwrap();
    same_sound(&alone, &there, "the folder");
    // A second time it lands beside the first one.
    let again = w.put(&mut there, HERE).unwrap();
    assert_ne!(again.folder, new.folder);
    assert_eq!((there.tracks.len(), there.folders.len()), (4, 2));
}

#[test]
fn a_track_keeps_what_it_is_told_to() {
    let s = song();
    let clips = |w: &Whole| {
        let all = w.piece.tracks[0].lane.clips.iter();
        all.filter(|c| !c.is_blank()).count()
    };
    let curves = |w: &Whole| {
        let l = &w.piece.tracks[0].lane;
        l.automation.len() + l.curves.len()
    };
    let w = back(all_of(&s, &[0], &[], Keep::ALL));
    assert!(clips(&w) == 3 && curves(&w) > 0);
    let w = back(all_of(
        &s,
        &[0],
        &[],
        Keep {
            automation: false,
            ..Keep::ALL
        },
    ));
    assert!(clips(&w) == 3 && curves(&w) == 0);
    let w = back(all_of(
        &s,
        &[0],
        &[],
        Keep {
            automation: true,
            ..Keep::NOTHING
        },
    ));
    assert!(clips(&w) == 0 && curves(&w) > 0);
    // Its audio stays behind as well.
    assert!(w.piece.tracks[0].media.frames < 9_000);
    // A folder by itself.
    let mut w = all_of(&s, &[], &[s.folders[0].id], Keep::NOTHING);
    w.alone().unwrap();
    let w = back(w);
    assert_eq!((w.piece.tracks.len(), w.piece.folders.len()), (0, 1));
    let mut there = Session::default();
    let new = w.put(&mut there, HERE).unwrap();
    assert!(new.folder.is_some() && there.tracks.is_empty());
}

#[test]
fn the_file_says_that_it_is_new_and_nothing_about_this_machine() {
    let mut s = song();
    s.tracks[0].lane.record.input = takes::Input::Pair(6);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("One.tcpreset");
    let w = all_of(&s, &[0], &[], Keep::ALL);
    let p = Preset::new(About::named("One"), &Content::Whole(Box::new(w))).unwrap();
    p.write(&path, false).unwrap();
    let head = peek(&path).unwrap();
    assert_eq!((head.format, head.kind), (3, Kind::Track));
    assert!(
        head.facts.seconds > 0.6 && head.facts.samples == 1,
        "{:?}",
        head.facts
    );
    let bytes = std::fs::read(&path).unwrap();
    let place = dir.path().to_string_lossy().into_owned();
    let has = |x: &[u8]| bytes.windows(x.len()).any(|w| w == x);
    assert!(!has(place.as_bytes()) && !has(std::env::temp_dir().to_string_lossy().as_bytes()));
    let (c, _) = Preset::read(&path).unwrap().content().unwrap();
    let Content::Whole(w) = c else { panic!() };
    assert_eq!(w.piece.tracks[0].lane.record.input, takes::Input::default());
    // Another description leaves the rest as it was.
    describe(&path, |a| a.name = "A longer name than before".into()).unwrap();
    let after = std::fs::read(&path).unwrap();
    let rest = |b: &[u8]| b[b.iter().position(|x| *x == b'\n').unwrap()..].to_vec();
    assert!(rest(&bytes) == rest(&after));
    assert!(Preset::read(&path).unwrap().content().is_ok());
    // One that is cut short is refused.
    std::fs::write(&path, &after[..after.len() - 100]).unwrap();
    assert!(Preset::read(&path).is_err());
    // Without anything on its timeline a track is what it always was.
    let plain = Content::Track(Box::new(TrackSound::of(&s, 0).unwrap()));
    let p = Preset::new(About::named("Plain"), &plain).unwrap();
    assert_eq!(p.head.format, 1);
}

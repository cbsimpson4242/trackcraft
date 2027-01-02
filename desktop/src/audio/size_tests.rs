// SPDX-License-Identifier: GPL-3.0-or-later
//! Projects as large as they may be, and one step beyond. Whatever goes past
//! what earlier builds could hold is refused by them, which `earlier` stands
//! for: it follows the rules that they read a project with.
use super::device_tests::{allocations, listen, noise, track};
use super::*;
use crate::session::{
    folders::{Folder, Line, Place, Row, MAX_FOLDERS, MAX_NESTED},
    MAX_FRAMES, MAX_GROUPS, MAX_TRACKS,
};
use routing::{Output, Send, MAX_BUSES, MAX_SENDS};
use serde_json::Value;
use std::{fs, time::Instant};
use tempfile::tempdir;

/// Tracks that feed buses in turn and send to `sends` of them. Eight sources
/// are enough, as every track places and mixes them in its own way.
pub(crate) fn vast(tracks: usize, buses: usize, sends: usize) -> Result<Session> {
    let mut s = Session {
        master: 0.9,
        ..Session::default()
    };
    for b in 0..buses {
        s.routing.add(&format!("Bus {}", b + 1))?;
        // The last ones collect what the others hold.
        if b < buses.saturating_sub(4) {
            s.routing.buses[b].gain = 0.5 + (b % 50) as f32 / 100.;
        }
    }
    let ids: Vec<u16> = s.routing.buses.iter().map(|b| b.id).collect();
    for b in 0..buses.saturating_sub(4) {
        s.routing.buses[b].output = Output::Bus(ids[buses - 4 + b % 4]);
    }
    let sources = (0..8u64).map(|i| track(1_500, |n| noise(n * 7 + i) / 256.));
    let sources = sources.collect::<Result<Vec<_>>>()?;
    for i in 0..tracks {
        let mut t = sources[i % 8].clone();
        let l = &mut t.lane;
        l.name = format!("Track {}", i + 1);
        l.clips[0].start = (i % 500) as u64 * 3;
        l.volume = 0.5 + (i % 256) as f64 / 512.;
        l.pan = (i % 200) as f64 / 100. - 1.;
        if buses > 0 {
            l.routing.output = Output::Bus(ids[i % buses]);
        }
        l.routing.sends = (0..sends)
            .map(|k| Send {
                bus: ids[(i + k + 1) % buses],
                level: 0.05 + k as f32 / 200.,
                pre: k % 5 == 4,
            })
            .collect();
        s.tracks.push(t);
    }
    Ok(s)
}

/// What is made for each track must not look through all tracks again. Each one
/// asked every clip of the song twice for its end, so that a large song took
/// the better part of a second before it played, and as long again for each
/// edit while it did.
#[test]
fn a_song_is_ready_to_play_without_asking_all_clips_for_each_track() -> Result<()> {
    const TRACKS: usize = 1_000;
    let mut s = vast(TRACKS, 0, 0)?;
    for t in &mut s.tracks {
        let c = t.lane.clips[0].clone();
        let one = |k: u64| {
            let mut c = c.clone();
            c.start += k * 3_000;
            c
        };
        t.lane.clips = (0..100).map(one).collect();
    }
    let least = |times: usize, f: &mut dyn FnMut() -> Result<()>| -> Result<f64> {
        let mut all = vec![];
        for _ in 0..times {
            let from = pace::worked();
            f()?;
            all.push((pace::worked() - from).as_secs_f64());
        }
        Ok(all.into_iter().fold(f64::MAX, f64::min))
    };
    let look = least(9, &mut || {
        std::hint::black_box(std::hint::black_box(&s).end());
        Ok(())
    })?;
    let open = least(3, &mut || Graph::new(&s, 0, true).map(drop))?;
    println!("All clips {:.3} ms, a graph {:.1} ms", look * 1e3, open * 1e3);
    assert!(open < look * TRACKS as f64, "{open} s, {look} s for each look");
    Ok(())
}

/// What a project file says ahead of its audio.
fn header(file: &Path) -> Result<Value> {
    let bytes = fs::read(file)?;
    let size = u64::from_le_bytes(bytes[8..16].try_into()?) as usize;
    Ok(serde_json::from_slice(&bytes[16..16 + size])?)
}
/// Put another header in front of the audio of a project.
fn with_header(file: &Path, edit: impl FnOnce(&mut Value)) -> Result<PathBuf> {
    let bytes = fs::read(file)?;
    let size = u64::from_le_bytes(bytes[8..16].try_into()?) as usize;
    let mut head: Value = serde_json::from_slice(&bytes[16..16 + size])?;
    edit(&mut head);
    let head = serde_json::to_vec(&head)?;
    let mut out = bytes[..8].to_vec();
    out.extend((head.len() as u64).to_le_bytes());
    out.extend(&head);
    out.extend(&bytes[16 + size..]);
    let path = file.with_extension("edited.tcs");
    fs::write(&path, out)?;
    Ok(path)
}
/// How the builds before this one read a project, as far as sizes go: 32 MiB of
/// header, 256 tracks, 32 buses, 16 sends, one byte for the number of a group
/// and 256 of them, three hours for a source and twelve for the timeline.
fn earlier(file: &Path) -> Result<(), &'static str> {
    let bytes = fs::read(file).map_err(|_| "no file")?;
    if u64::from_le_bytes(bytes[8..16].try_into().unwrap()) > 32 << 20 {
        return Err("Manifest too large");
    }
    let head = header(file).map_err(|_| "no JSON")?;
    let list = |v: &Value, name: &str| v[name].as_array().cloned().unwrap_or_default();
    let tracks = list(&head, "tracks");
    let most = |v: &Value| list(v, "sends").len() <= 16;
    for t in &tracks {
        // A field of one byte takes no more.
        if t[0]["group"].as_u64().unwrap_or(0) > 255 {
            return Err("invalid value");
        }
    }
    let buses = list(&head["routing"], "buses");
    if buses.len() > 32
        || !buses.iter().all(most)
        || list(&head, "extra_groups").len() >= 256
        || tracks.len() > 256
    {
        return Err("Bad project settings");
    }
    for t in &tracks {
        if t[1].as_u64().unwrap() > 48_000 * 3600 * 3 * 8 + 4096 || !most(&t[0]["routing"]) {
            return Err("Invalid track settings");
        }
        let far = |c: &Value| {
            c["start"].as_u64().unwrap() + c["len"].as_u64().unwrap() > 48_000 * 3600 * 12
        };
        if list(&t[0], "clips").iter().any(far) {
            return Err("Invalid clip placement");
        }
    }
    Ok(())
}
fn saved(s: &Session, dir: &Path, name: &str) -> Result<PathBuf> {
    let path = dir.join(name).with_extension("tcs");
    s.save(&path, true)?;
    Ok(path)
}
fn refusal(path: &Path) -> String {
    let e = Session::open(path).err().expect("refused");
    format!("{e:#}")
}

#[test]
fn a_channel_has_64_sends_and_no_more() -> Result<()> {
    assert_eq!(MAX_SENDS, 64);
    let dir = tempdir()?;
    let mut s = vast(3, 70, 64)?;
    // A bus has as many, to those behind it.
    let to: Vec<Send> = (3..67)
        .map(|b| Send {
            bus: s.routing.buses[b].id,
            level: 0.02,
            pre: false,
        })
        .collect();
    s.routing.buses[0].sends = to;
    s.routing.buses[0].output = Output::Master;
    routing::check(&s)?;
    let path = saved(&s, dir.path(), "full")?;
    let open = Session::open(&path)?;
    assert!(open
        .tracks
        .iter()
        .zip(&s.tracks)
        .all(|(a, b)| a.lane == b.lane));
    assert_eq!(open.routing, s.routing);
    let mix = super::tests::render(&s)?;
    assert!(super::tests::render(&open)? == mix);
    // Every one of them is heard, the last as well.
    let mut less = s.clone();
    less.tracks[2].lane.routing.sends.pop();
    assert!(super::tests::render(&less)? != mix);
    // One more is refused, on a track and on a bus.
    let extra = |sends: &mut Vec<Send>, bus: u16| {
        sends.push(Send {
            bus,
            level: 0.,
            pre: false,
        })
    };
    let mut over = s.clone();
    let spare = over.routing.buses[68].id;
    extra(&mut over.tracks[0].lane.routing.sends, spare);
    assert!(!over.tracks[0].lane.routing.valid());
    let path = saved(&over, dir.path(), "over")?;
    assert!(refusal(&path).contains("Invalid track settings"));
    let mut over = s.clone();
    extra(&mut over.routing.buses[0].sends, spare);
    let path = saved(&over, dir.path(), "over")?;
    assert!(refusal(&path).contains("Bad project settings"));
    // Up to 16 an earlier build reads it, and with 17 it says no.
    let mut s = vast(3, 20, 16)?;
    assert_eq!(earlier(&saved(&s, dir.path(), "old")?), Ok(()));
    let spare = s.routing.buses[18].id;
    extra(&mut s.tracks[0].lane.routing.sends, spare);
    let path = saved(&s, dir.path(), "new")?;
    assert!(Session::open(&path).is_ok());
    assert_eq!(earlier(&path), Err("Invalid track settings"));
    Ok(())
}

#[test]
fn levels_of_all_64_sends_move_along_their_lanes() -> Result<()> {
    use automation::{Curve, Owner, Param, Point, Shape};
    let mut s = vast(1, 66, 64)?;
    s.tracks[0].lane.clips[0].start = 0;
    let level = |s: &Session| -> Result<Vec<f32>> {
        let mut g = Graph::new(s, 0, false)?;
        let mut out = [[0.; 2]; BLOCK];
        for _ in 0..3 {
            g.block(&mut out)?;
        }
        let r = g.router.as_ref().unwrap();
        Ok((0..r.len()).map(|i| r.level(i)[0]).collect())
    };
    let before = level(&s)?;
    let last = s.tracks[0].lane.routing.sends[63].bus;
    let param = Param::Send(last);
    assert!(automation::info(&s, Owner::Track(0), &param).is_some());
    let line = [0, 1].map(|at| Point::new(at, 0., Shape::Linear));
    s.tracks[0].lane.curves.push(Curve {
        param,
        label: String::new(),
        points: line.to_vec(),
    });
    let after = level(&s)?;
    // Tracks come before the buses.
    let at = s.tracks.len() + s.routing.index(last).unwrap();
    let apart: Vec<usize> = (0..before.len())
        .filter(|i| before[*i] != after[*i])
        .collect();
    // Only that bus and what it feeds.
    assert!(apart.contains(&at) && after[at] < before[at], "{apart:?}");
    assert!(apart.iter().all(|i| *i == at || *i >= 62), "{apart:?}");
    Ok(())
}

#[test]
fn a_project_has_1024_buses_and_no_more() -> Result<()> {
    assert_eq!(MAX_BUSES, 1024);
    let dir = tempdir()?;
    let mut s = vast(1_030, MAX_BUSES, 1)?;
    // A chain as long as can be: each one waits for the one ahead of it.
    for b in 0..500 {
        let next = s.routing.buses[b + 1].id;
        s.routing.buses[b].output = Output::Bus(next);
    }
    routing::check(&s)?;
    let e = s.routing.add("One more").unwrap_err();
    assert_eq!(e.to_string(), "Up to 1024 buses");
    let path = saved(&s, dir.path(), "full")?;
    let open = Session::open(&path)?;
    assert_eq!(open.routing, s.routing);
    let mix = super::tests::render(&open)?;
    assert!(mix.iter().any(|x| x.abs() > 1e-3) && mix.iter().all(|x| x.is_finite()));
    // The last one is part of it.
    let mut quiet = open.clone();
    quiet.routing.buses[MAX_BUSES - 1].gain = 0.;
    assert!(super::tests::render(&quiet)? != mix);
    let more = with_header(&path, |h| {
        let all = h["routing"]["buses"].as_array_mut().unwrap();
        let mut one = all[MAX_BUSES - 1].clone();
        one["id"] = 5_000.into();
        all.push(one);
    })?;
    assert!(refusal(&more).contains("Bad project settings"));
    // Earlier builds take 32.
    let path = saved(&vast(4, 32, 2)?, dir.path(), "old")?;
    assert_eq!(earlier(&path), Ok(()));
    let path = saved(&vast(4, 33, 2)?, dir.path(), "new")?;
    assert_eq!(earlier(&path), Err("Bad project settings"));
    Ok(())
}

#[test]
fn a_project_has_4096_tracks_and_no_more() -> Result<()> {
    assert_eq!(MAX_TRACKS, 4096);
    let dir = tempdir()?;
    let mut s = vast(MAX_TRACKS, 4, 1)?;
    let path = saved(&s, dir.path(), "full")?;
    let open = Session::open(&path)?;
    assert_eq!(open.tracks.len(), MAX_TRACKS);
    assert!(open
        .tracks
        .iter()
        .zip(&s.tracks)
        .all(|(a, b)| a.lane == b.lane));
    let mix = super::tests::render(&open)?;
    let mut quiet = open.clone();
    quiet.tracks[MAX_TRACKS - 1].lane.mute = true;
    assert!(super::tests::render(&quiet)? != mix);
    let more = with_header(&path, |h| {
        let all = h["tracks"].as_array_mut().unwrap();
        all.push(all[0].clone());
    })?;
    assert!(refusal(&more).contains("Bad project settings"));
    // One more is refused wherever it comes from, and nothing is written.
    let e = s.duplicate_rows(&[0], None).unwrap_err();
    assert!(e.to_string().contains("Track limit reached"), "{e:#}");
    s.tracks.push(s.tracks[0].clone());
    let over = dir.path().join("over.tcs");
    let e = s.save(&over, false).unwrap_err();
    assert_eq!(e.to_string(), "A project holds up to 4096 tracks");
    assert!(!over.exists());
    let path = saved(&vast(256, 1, 0)?, dir.path(), "old")?;
    assert_eq!(earlier(&path), Ok(()));
    let path = saved(&vast(257, 1, 0)?, dir.path(), "new")?;
    assert_eq!(earlier(&path), Err("Bad project settings"));
    Ok(())
}

/// A group is a number from 0. Old projects have at most 255 there, which is
/// written as it always was.
#[test]
fn a_project_has_4096_numbered_groups_and_no_more() -> Result<()> {
    assert_eq!(MAX_GROUPS, 4096);
    let dir = tempdir()?;
    let mut s = vast(4, 0, 0)?;
    for (t, g) in s.tracks.iter_mut().zip([0, 255, 256, 4095]) {
        (t.lane.group, t.lane.bus) = (g, true);
    }
    s.extra_groups = vec![1.; MAX_GROUPS - 1];
    s.extra_groups[4094] = 0.25;
    assert_eq!((s.group_gain(4095), s.group_gain(4094)), (0.25, 1.));
    let path = saved(&s, dir.path(), "full")?;
    let open = Session::open(&path)?;
    let groups: Vec<u16> = open.tracks.iter().map(|t| t.lane.group).collect();
    assert_eq!(groups, [0, 255, 256, 4095]);
    let mix = super::tests::render(&open)?;
    let mut quiet = open.clone();
    quiet.extra_groups[4094] = 0.;
    assert!(super::tests::render(&quiet)? != mix);
    let over = with_header(&path, |h| h["tracks"][0][0]["group"] = 4096.into())?;
    assert!(refusal(&over).contains("Invalid track settings"));
    let over = with_header(&path, |h| {
        h["extra_groups"].as_array_mut().unwrap().push(1.into())
    })?;
    assert!(refusal(&over).contains("Bad project settings"));
    // One of two things tells an earlier build.
    assert_eq!(earlier(&path), Err("invalid value"));
    s.tracks.truncate(2);
    s.extra_groups.truncate(256);
    let path = saved(&s, dir.path(), "levels")?;
    assert_eq!(earlier(&path), Err("Bad project settings"));
    s.extra_groups.truncate(255);
    let path = saved(&s, dir.path(), "old")?;
    assert_eq!(earlier(&path), Ok(()));
    assert_eq!(header(&path)?["tracks"][1][0]["group"], 255);
    Ok(())
}

/// A track may lie in a folder of its own, and as long as there are buses, each
/// folder has one.
fn filed(tracks: usize) -> Result<Session> {
    let mut s = vast(tracks, 0, 0)?;
    for i in 0..tracks {
        let bus = match i < MAX_BUSES {
            true => s.routing.add(&format!("Folder {}", i + 1))?,
            false => 0,
        };
        let id = i as u16 + 1;
        s.folders.push(Folder {
            id,
            name: format!("Folder {}", i + 1),
            bus,
            at: i,
            ..Folder::default()
        });
        let l = &mut s.tracks[i].lane;
        l.folder = id;
        if bus != 0 {
            l.routing.output = Output::Bus(bus);
        }
    }
    Ok(s)
}

/// One for every track, which is saved, opened, moved, copied and heard.
#[test]
fn a_project_has_4096_folders_and_no_more() -> Result<()> {
    assert_eq!((MAX_FOLDERS, MAX_NESTED), (4096, 128));
    assert_eq!(MAX_FOLDERS, MAX_TRACKS);
    let dir = tempdir()?;
    let mut s = filed(MAX_FOLDERS)?;
    let path = saved(&s, dir.path(), "full")?;
    let mut open = Session::open(&path)?;
    assert!(open.folders == s.folders);
    let rows = open.outline(true);
    assert_eq!(rows.len(), 2 * MAX_FOLDERS);
    for (i, l) in rows.chunks(2).enumerate() {
        assert_eq!((l[0].row, l[0].depth), (Row::Folder(i), 0));
        assert_eq!((l[1].row, l[1].depth), (Row::Track(i), 1));
    }
    open.settle_folders();
    assert!(open.folders == s.folders);
    let again = saved(&open, dir.path(), "again")?;
    assert!(fs::read(&path)? == fs::read(&again)?);
    // The last one is as good as the first one.
    let before = super::tests::render(&open)?;
    let last = MAX_TRACKS - 1;
    open.tracks[last].lane.mute = true;
    assert!(super::tests::render(&open)? != before);
    open.tracks[last].lane.mute = false;
    open.move_folder(4096, Place { folder: 7, index: 7 })?;
    assert_eq!(open.folder_tracks(7), 6..8);
    assert_eq!(open.folder_path(4096), [7, 4096]);
    assert_eq!(open.tracks[7].lane.name, "Track 4096");
    assert_eq!(open.folder_output(4096), open.folder_output(7));
    // One more is refused wherever it comes from, and nothing is written.
    let place = Place { folder: 0, index: 0 };
    let clip = s.lift_tracks(&[], &[3])?;
    for e in [
        s.clone().fold_tracks(&[0], "More").map(drop),
        s.clone().add_folder("More", place).map(drop),
        s.clone().duplicate_rows(&[], Some(3)).map(drop),
        s.clone().drop_tracks(&clip, place, true).map(drop),
    ] {
        let e = e.unwrap_err().to_string();
        assert!(e == "Up to 4096 folders" || e == "Track limit reached", "{e}");
    }
    let more = with_header(&path, |h| {
        let all = h["folders"].as_array_mut().unwrap();
        let mut one = all[0].clone();
        (one["id"], one["bus"]) = (5000.into(), 0.into());
        all.push(one);
    })?;
    let why = refusal(&more);
    assert!(why.contains("Invalid project"), "{why}");
    // All but the last one go at once, with what is in them.
    let most: Vec<u16> = (1..4096).collect();
    s.remove_rows(&[], &most)?;
    assert_eq!((s.tracks.len(), s.folders.len(), s.folders[0].at), (1, 1, 0));
    assert!(s.routing.buses.is_empty());
    Ok(())
}

/// A hundred and twenty-eight in each other were possible before, and no more
/// are now.
#[test]
fn folders_lie_in_each_other_128_deep_and_no_deeper() -> Result<()> {
    let dir = tempdir()?;
    let mut s = vast(2, 0, 0)?;
    let mut at = Place { folder: 0, index: 0 };
    for n in 0..MAX_NESTED {
        at.folder = s.add_folder(&format!("Level {}", n + 1), at)?;
    }
    s.move_tracks(&[0], at)?;
    let path = saved(&s, dir.path(), "deep")?;
    let open = Session::open(&path)?;
    assert!(open.folders == s.folders);
    assert_eq!(open.outline(true)[128], Line { row: Row::Track(0), depth: 128 });
    assert!(super::tests::render(&open)?.iter().any(|x| *x != 0.));
    let one = s.add_folder("One", Place { folder: 0, index: 2 })?;
    let clip = s.lift_tracks(&[], &[one])?;
    let most = "Up to 128 folders can lie in each other";
    for e in [
        s.clone().fold_tracks(&[0], "More").map(drop),
        s.clone().add_folder("More", at).map(drop),
        s.clone().move_folder(one, at).map(drop),
        s.clone().move_folder(s.folders[0].id, Place { folder: one, index: 2 }).map(drop),
        s.clone().drop_tracks(&clip, at, true).map(drop),
    ] {
        assert_eq!(e.unwrap_err().to_string(), most);
    }
    // One step further out there is room for it.
    let out = s.folder(at.folder).unwrap().parent;
    s.move_folder(one, Place { folder: out, index: 1 })?;
    assert_eq!(s.folder_path(one).len(), 128);
    for (name, change) in [("deeper", at.folder), ("round", s.folders[0].id)] {
        let over = with_header(&path, |h| {
            let all = h["folders"].as_array_mut().unwrap();
            if name == "round" {
                all[0]["parent"] = at.folder.into();
            } else {
                let mut one = all[0].clone();
                (one["id"], one["bus"]) = (999.into(), 0.into());
                one["parent"] = change.into();
                all.push(one);
            }
        })?;
        let why = refusal(&over);
        assert!(why.contains("Invalid project"), "{name}: {why}");
    }
    Ok(())
}

/// Eight times as many take about eight times as long, and not the square.
#[test]
fn what_folders_take_grows_with_their_number() -> Result<()> {
    let (mut few, mut many) = (filed(MAX_FOLDERS / 8)?, filed(MAX_FOLDERS)?);
    let least = |s: &mut Session, f: &mut dyn FnMut(&mut Session)| {
        let once = |_| {
            let from = pace::worked();
            f(s);
            (pace::worked() - from).as_secs_f64()
        };
        (0..5).map(once).fold(f64::MAX, f64::min)
    };
    let mut slow = vec![];
    for (what, f) in [
        ("rows", &mut (|s: &mut Session| drop(s.outline(true))) as &mut dyn FnMut(&mut Session)),
        ("settling", &mut |s| s.settle_folders()),
        ("checking", &mut |s| assert!(s.check_folders())),
        ("moving", &mut |s| {
            s.move_tracks(&[9], Place { folder: 1, index: 0 }).unwrap();
        }),
        ("lanes", &mut |s| {
            let all: Vec<usize> = (0..s.tracks.len()).collect();
            std::hint::black_box(s.folder_lanes(&all));
        }),
    ] {
        let (a, b) = (least(&mut few, f), least(&mut many, f));
        println!("{what}: {:.3} ms for 512 folders, {:.3} ms for 4,096", a * 1e3, b * 1e3);
        // The square would be 64 times as long.
        if b > a * 32. {
            slow.push(what);
        }
    }
    assert!(slow.is_empty(), "{slow:?}");
    Ok(())
}

/// Past twelve hours a place on the timeline tells an earlier build.
#[test]
fn the_second_half_of_a_day_is_refused_by_earlier_builds() -> Result<()> {
    let dir = tempdir()?;
    let mut s = vast(1, 0, 0)?;
    s.tracks[0].lane.clips[0].start = MAX_FRAMES / 2 - 1_500;
    assert_eq!(earlier(&saved(&s, dir.path(), "old")?), Ok(()));
    s.tracks[0].lane.clips[0].start += 1;
    let path = saved(&s, dir.path(), "new")?;
    assert_eq!(earlier(&path), Err("Invalid clip placement"));
    assert!(Session::open(&path).is_ok());
    Ok(())
}

/// Files of 1,000 tracks, in the largest form that is compared as a whole.
#[test]
fn a_thousand_tracks_play_save_reopen_and_export_the_same() -> Result<()> {
    let dir = tempdir()?;
    let s = vast(1_000, 100, 32)?;
    let path = saved(&s, dir.path(), "big")?;
    let open = Session::open(&path)?;
    assert!(open
        .tracks
        .iter()
        .zip(&s.tracks)
        .all(|(a, b)| a.lane == b.lane));
    let again = saved(&open, dir.path(), "again")?;
    assert!(fs::read(&path)? == fs::read(&again)?);
    // Offline on any number of threads, and in an export on one and on eight.
    let end = s.end() as usize;
    let one = super::tests::render(&s)?;
    assert_eq!(one.len(), end * 2);
    for threads in [2, 3, 4, 8] {
        let mut g = Graph::new(&open, 0, false)?;
        g.pool = pool::Pool::offline(threads);
        let (mut all, mut out) = (vec![], [[0.; 2]; BLOCK]);
        while all.len() < one.len() {
            let n = g.block(&mut out)?;
            all.extend_from_slice(out[..n].as_flattened());
        }
        assert!(all == one, "{threads} threads");
    }
    let mut files = vec![];
    for threads in [1, 8] {
        pool::FORCED.set(threads);
        let mix = dir.path().join(format!("{threads}.wav"));
        let made = mastering::render(&s, &mix, Default::default(), &Default::default());
        pool::FORCED.set(0);
        made?;
        files.push(fs::read(&mix)?);
    }
    assert!(files[0] == files[1]);
    let wav = WavReader::new(&files[0][..])?;
    let wav: Vec<f32> = wav.into_samples().collect::<hound::Result<_>>()?;
    assert!(wav == one);
    // Live it is the same again.
    let (mut p, mut speaker) = Playback::prepare(&open, 0, false, RATE, 0)?;
    let heard = listen(&p, &mut speaker, usize::MAX);
    p.stop()?;
    assert!(heard.as_flattened() == one);
    Ok(())
}

/// Neither the thread that renders nor those that help take anything from the
/// heap, however many tracks, buses and sends there are.
#[test]
fn large_projects_render_without_allocating() -> Result<()> {
    let s = vast(1_000, 200, 32)?;
    let mut g = Graph::new(&s, 0, true)?;
    let mut out = [[0.; 2]; BLOCK];
    for _ in 0..16 {
        g.block(&mut out)?;
    }
    let taken = allocations(|| {
        for _ in 0..8 {
            g.block(&mut out).unwrap();
        }
    });
    assert_eq!(taken, 0);
    g.pool = pool::Pool::offline(4);
    for _ in 0..16 {
        g.block(&mut out)?;
    }
    *g.plan.allocated.get_mut() = 0;
    for _ in 0..8 {
        g.block(&mut out)?;
    }
    assert_eq!(*g.plan.allocated.get_mut(), 0);
    Ok(())
}

/// A song without an end to its noise, and the same with `new` buses more.
fn grown(tracks: usize, new: usize) -> Result<[Session; 2]> {
    let mut s = vast(tracks, 4, 2)?;
    for t in &mut s.tracks {
        t.media = track(RATE as u64 * 3, |n| noise(n) / 256.)?.media;
        (t.lane.clips[0].start, t.lane.clips[0].len) = (0, t.media.frames);
    }
    let mut more = s.clone();
    for b in 0..new {
        more.routing.add(&format!("New {b}"))?;
    }
    Ok([s, more])
}
/// Which block the new graph takes over in depends on another thread, so it may
/// be any of them: every one gives the same bits.
#[test]
fn buses_come_and_go_at_any_block_without_another_bit() -> Result<()> {
    let both = grown(4, 62)?;
    let (mut plain, mut g) = (Graph::new(&both[0], 0, false)?, Graph::new(&both[0], 0, false)?);
    let (mut want, mut got) = ([[0.; 2]; BLOCK], [[0.; 2]; BLOCK]);
    let mut wait = 1;
    for at in 0..400 {
        wait -= 1;
        if wait == 0 {
            // After one block, or after a few.
            wait = 1 + at % 4;
            let mut next = Graph::leading(&both[1 - at % 2], 0, false, (g.lead(), 0))?;
            assert!(next.marks.against(&g.marks).is_empty() && !g.finish(&mut next));
            next.succeed(&mut g, true)?;
            g = next;
        }
        assert_eq!(plain.block(&mut want)?, g.block(&mut got)?);
        assert!(want == got, "block {at} sounds otherwise");
    }
    Ok(())
}

/// While a project plays, 300 buses are added to its four. The levels get room
/// for that before the new graph takes over. The sound does not show where, and
/// no block is late. Without optimization 300 buses alone take twice the time
/// that there is, so there it is fewer, and still more than the first room holds.
#[test]
fn a_playing_project_gets_room_for_more_buses_without_a_gap() -> Result<()> {
    let slow = cfg!(debug_assertions);
    let (tracks, new) = if slow { (4, 62) } else { (40, 300) };
    let [s, more] = grown(tracks, new)?;
    let play = |swap: bool| -> Result<(Vec<Frame>, u64, f32)> {
        let (mut p, mut speaker) = Playback::prepare(&s, 0, false, RATE, 512)?;
        // As a device asks for it: 512 frames whenever they are due.
        let begun = Instant::now();
        let (mut heard, mut data) = (vec![], [0f32; 1024]);
        for k in 0..200u32 {
            if swap {
                let due = begun + Duration::from_secs_f64(f64::from(k * 512) / f64::from(RATE));
                thread::sleep(due.saturating_duration_since(Instant::now()));
            } else {
                // What it is compared with has no clock to keep up with. A gap in
                // there would make all behind it later, and look like another sound.
                speaker.until_there(512);
            }
            if swap && k == 60 {
                assert!(p.replace_graph(&more, false)?);
                // There is room at once, whatever plays by now.
                assert_eq!(p.routing().bus(3 + new), [0.; 3]);
            }
            assert_eq!(allocations(|| speaker.fill(&mut data)), 0);
            heard.extend(data.as_chunks::<2>().0);
        }
        let late = p.meter().1;
        let level = p.routing().bus(3)[0];
        p.stop()?;
        Ok((heard, late, level))
    };
    let (plain, late, _) = play(false)?;
    assert_eq!(late, 0, "what it is compared with has a gap");
    let (swapped, late, level) = play(true)?;
    assert_eq!(late, 0, "blocks came late");
    assert!(level > 0.);
    let apart = plain.iter().zip(&swapped).position(|(a, b)| a != b);
    assert_eq!(apart, None);
    Ok(())
}

/// Tracks with a kit that has a sound for every note, and some with a chain for
/// every second one. They play a few notes each, all over the kit.
pub(crate) fn kits(tracks: usize) -> Result<Session> {
    use super::rig::tests::many::full;
    use session::{notefx, rig, sequence::Sequence, Note};
    let mut s = Session::default();
    for i in 0..tracks {
        let mut seq = Sequence::new(120, 1);
        seq.notes = (0..4)
            .map(|n| Note {
                tick: n * 24,
                key: ((i as u32 * 7 + n * 37) % 128) as u8,
                len: 12,
                velocity: 90,
                expression: Default::default(),
                ops: Default::default(),
            })
            .collect();
        seq.tidy();
        // A note effect has the notes played while mixing, not ahead of it.
        let fx = notefx::Device::new(notefx::Kind::Humanize);
        seq.fx = notefx::Chain(vec![fx]);
        seq.play_with(full(36));
        let mut t = session::sequence::instrument_track(format!("Kit {i}"), seq, 0, vec![])?;
        t.lane.volume = 0.05;
        if i % 50 == 7 {
            let mut r = rig::Rig::new(rig::Kind::Pads);
            for pad in (0..128).step_by(2) {
                r.add(session::Lane::cell(format!("Chain {pad}")));
                r.cells.last_mut().context("no chain")?.pad = Some(pad);
            }
            ensure!(r.valid(), "a container that cannot be");
            t.lane.rig = Some(Box::new(r));
        }
        s.tracks.push(t);
    }
    Ok(s)
}
#[test]
fn kits_of_128_pads_on_many_tracks_play_save_and_reopen_the_same() -> Result<()> {
    let s = kits(100)?;
    let dir = tempdir()?;
    let path = saved(&s, dir.path(), "kits")?;
    let open = Session::open(&path)?;
    assert!((open.tracks.iter().zip(&s.tracks)).all(|(a, b)| a.lane == b.lane));
    let again = saved(&open, dir.path(), "again")?;
    assert!(fs::read(&path)? == fs::read(&again)?);
    let frames = 24_000;
    let play = |threads: usize| -> Result<Vec<f32>> {
        let mut g = Graph::new(&open, 0, false)?;
        g.pool = pool::Pool::offline(threads);
        let (mut all, mut out) = (vec![], [[0.; 2]; BLOCK]);
        while all.len() < frames * 2 {
            let n = g.block(&mut out)?;
            all.extend_from_slice(out[..n].as_flattened());
        }
        Ok(all)
    };
    let one = play(1)?;
    assert!(one.iter().any(|x| x.abs() > 0.01));
    for threads in [2, 3, 4, 8] {
        assert!(play(threads)? == one, "{threads} threads");
    }
    Ok(())
}
/// `cargo test --release kits_take -- --include-ignored --nocapture`
#[test]
#[ignore = "measures the memory and the speed of a thousand kits"]
fn what_a_thousand_kits_take() -> Result<()> {
    use instruments::{Kind, KNOWN, PADS};
    for pads in [16, KNOWN, PADS] {
        let mut s = kits(1_000)?;
        for t in &mut s.tracks {
            t.lane.rig = None;
            let kit = t.lane.sequence.as_mut().and_then(|q| q.patch.as_mut());
            let kit = kit.context("no kit")?;
            let whole = std::mem::replace(&mut **kit, instruments::Patch::new(Kind::Drums));
            for i in (0..pads).flat_map(|p| (0..instruments::PAD_SIZE).map(move |k| (p, k))) {
                let at = instruments::pad_place(i.0, i.1);
                kit.put(at, whole.at(at));
            }
        }
        let before = memory();
        let graph = Graph::new(&s, 0, true)?;
        let engine = memory().saturating_sub(before);
        drop(graph);
        let (usual, slow) = load(&s, 1, 300)?;
        println!("1000 kits of {pads} pads: engine {engine} MiB, {usual:.2} ms a block and {slow:.2} ms for one in a hundred");
    }
    Ok(())
}

/// Memory of this process in MiB, now.
fn memory() -> u64 {
    let text = fs::read_to_string("/proc/self/statm").unwrap_or_default();
    let pages = text.split(' ').nth(1).and_then(|x| x.parse::<u64>().ok());
    pages.unwrap_or(0) * 4 / 1024
}
/// The slowest of the usual blocks, and the usual one, in milliseconds.
fn load(s: &Session, threads: usize, blocks: usize) -> Result<(f64, f64)> {
    let mut graph = Graph::new(s, 0, true)?;
    graph.pool = pool::Pool::offline(threads);
    let mut block = [[0.; 2]; BLOCK];
    let mut all = vec![];
    for _ in 0..blocks {
        let at = Instant::now();
        graph.block(&mut block)?;
        all.push(at.elapsed().as_secs_f64() * 1e3);
    }
    all.sort_by(f64::total_cmp);
    Ok((all[blocks / 2], all[blocks * 99 / 100]))
}
/// `cargo test --release thousand_tracks_take -- --include-ignored --nocapture`
#[test]
#[ignore = "measures the speed of very large sessions"]
fn what_a_thousand_tracks_take() -> Result<()> {
    let sources = (0..8u64).map(|i| track(RATE as u64 * 5, |n| noise(n * 7 + i) / 256.));
    let sources = sources.collect::<Result<Vec<_>>>()?;
    let mut per_track = vec![];
    for (tracks, buses, sends) in [
        (250, 50, 8),
        (500, 100, 16),
        (1_000, 200, 0),
        (1_000, 200, 32),
    ] {
        let mut s = vast(tracks, buses, sends)?;
        // Long clips, so this is streaming rather than constant seeking.
        for (i, t) in s.tracks.iter_mut().enumerate() {
            t.media = sources[i % 8].media.clone();
            t.lane.clips[0].start = 0;
            t.lane.clips[0].len = t.media.frames;
        }
        let (usual, slow) = load(&s, 1, 700)?;
        let (usual_4, slow_4) = load(&s, 4, 700)?;
        println!(
            "{tracks} tracks, {buses} buses, {sends} sends: {usual:.2} ms a block and {slow:.2} ms for one in a hundred, on 4 threads {usual_4:.2} and {slow_4:.2}, of {:.1} ms",
            BLOCK as f64 / RATE as f64 * 1e3
        );
        let ways = tracks * (1 + sends);
        per_track.push(usual / ways as f64);
        let before = memory();
        let at = Instant::now();
        let graph = Graph::new(&s, 0, true)?;
        println!(
            "    engine built in {:.0} ms with {} MiB",
            at.elapsed().as_secs_f64() * 1e3,
            memory().saturating_sub(before)
        );
        drop(graph);
        let dir = tempdir()?;
        let file = dir.path().join("a.tcs");
        for t in &mut s.tracks {
            t.media = sources[0].media.clone();
        }
        let at = Instant::now();
        s.save(&file, false)?;
        let save = at.elapsed();
        let at = Instant::now();
        let back = Session::open(&file)?;
        println!(
            "    saved in {:.0} ms, opened in {:.0} ms, {} MiB in the file",
            save.as_secs_f64() * 1e3,
            at.elapsed().as_secs_f64() * 1e3,
            fs::metadata(&file)?.len() >> 20
        );
        assert_eq!(back.tracks.len(), tracks);
        let at = Instant::now();
        let copy = s.clone();
        let cloned = at.elapsed();
        let at = Instant::now();
        routing::check(&copy)?;
        println!(
            "    copied in {:.2} ms, routing looked over in {:.2} ms",
            cloned.as_secs_f64() * 1e3,
            at.elapsed().as_secs_f64() * 1e3
        );
    }
    // A way into a bus costs no more in a project four times as large.
    println!("ms for each way: {per_track:?}");
    Ok(())
}

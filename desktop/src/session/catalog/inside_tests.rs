// SPDX-License-Identifier: GPL-3.0-or-later
//! Parts of a project in a file, brought into another one: they sound as they
//! did, the file stays as it was, and nothing is left behind unsaid.
use super::{
    inside::{contents, Goal, Part},
    *,
};
use crate::{
    audio::{self, routing::Send, sound},
    session::{
        folders::Place,
        sequence::{sequence_track, Note, Sequence},
    },
};
use std::fs;

fn tone(name: &str, hz: f32) -> Track {
    let mut t = create(name.into(), |w| {
        for k in 0..96_000 {
            let x = (k as f32 * hz / 48_000. * std::f32::consts::TAU).sin() * 0.2;
            w.write_sample(x)?;
            w.write_sample(x * 0.5)?;
        }
        Ok(())
    })
    .unwrap();
    t.lane.name = name.into();
    t.lane.clips[0].len = 48_000;
    t
}
fn keys(name: &str) -> Track {
    let mut seq = Sequence::new(120, 1);
    for (k, key) in [60, 64, 67].into_iter().enumerate() {
        seq.notes.push(Note {
            tick: k as u32 * 480,
            key,
            len: 240,
            velocity: 100,
            expression: Default::default(),
            ops: Default::default(),
        });
    }
    sequence_track(name.into(), seq, Voice::Saw, 0, &[]).unwrap()
}
/// Voice and Keys in a folder, both on their way to a return; Low by itself,
/// with a scene of two clips.
fn song() -> Result<Session> {
    let mut s = Session {
        tracks: vec![tone("Voice", 440.), keys("Keys"), tone("Low", 110.)],
        ..Session::default()
    };
    let room = s.routing.add("Room")?;
    let echo = s.routing.add("Echo")?;
    for (id, kind) in [(room, sound::Kind::Echo), (echo, sound::Kind::Echo)] {
        let k = s.routing.index(id).unwrap();
        s.routing.buses[k]
            .effects
            .modules
            .push(sound::Module::new(kind));
    }
    let k = s.routing.index(echo).unwrap();
    // One return feeds the other.
    s.routing.buses[k].sends.push(Send {
        bus: room,
        level: 0.3,
        pre: false,
    });
    for t in &mut s.tracks[..2] {
        t.lane.routing.sends.push(Send {
            bus: echo,
            level: 0.5,
            pre: false,
        });
    }
    s.tracks[0].lane.look.color = 3;
    s.fold_tracks(&[0, 1], "Synths")?;
    for i in [1, 2] {
        let c = s.tracks[i].lane.clips[0].clone();
        s.put_slot(i, 1, Some(c))?;
    }
    s.scenes_mut()[1].name = "Chorus".into();
    Ok(s)
}
fn wave(s: &Session) -> Vec<f32> {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("x.wav");
    audio::export(s, &p).unwrap();
    let mut r = WavReader::open(p).unwrap();
    r.samples::<f32>().map(|x| x.unwrap()).collect()
}
struct Source {
    dir: tempfile::TempDir,
    path: PathBuf,
    bytes: Vec<u8>,
    s: Session,
}
impl Source {
    fn new(s: &Session) -> Result<Self> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("Song.tcs");
        s.save(&path, false)?;
        let bytes = fs::read(&path)?;
        Ok(Self {
            s: Session::open(&path)?,
            dir,
            path,
            bytes,
        })
    }
    fn part(&self, name: &str) -> Result<Part> {
        let all = contents(&self.path)?.entries;
        let e = all.iter().find(|e| e.name == name);
        Ok(e.with_context(|| format!("No {name}"))?.part)
    }
    /// The file is as it was, and nothing was put beside it.
    fn untouched(&self) {
        assert!(fs::read(&self.path).unwrap() == self.bytes);
        assert_eq!(fs::read_dir(self.dir.path()).unwrap().count(), 1);
    }
}
fn goal(s: &Session) -> Goal {
    Goal {
        place: Place {
            folder: 0,
            index: s.tracks.len(),
        },
        at: 0,
        track: None,
        slot: None,
        scene: 0,
    }
}
/// Saved and read again, as media that is only borrowed would show then.
fn again(s: &Session) -> Result<Session> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("Mine.tcs");
    s.save(&path, false)?;
    Session::open(&path)
}

#[test]
fn a_file_says_what_is_in_it() -> Result<()> {
    let from = Source::new(&song()?)?;
    let all = contents(&from.path)?;
    let names: Vec<(&str, usize)> = all.entries.iter().map(|e| (&*e.name, e.depth)).collect();
    assert_eq!(
        names,
        [
            ("Synths", 0),
            ("Voice", 1),
            ("Keys", 1),
            ("Low", 0),
            ("Room", 0),
            ("Echo", 0),
            ("Scene 1", 0),
            ("Chorus", 0),
            ("Voice", 0),
            ("Keys", 0),
            ("Keys", 0),
            ("Keys", 0),
            ("Low", 0),
            ("Low", 0),
            ("Low", 0),
        ]
    );
    let e = &all.entries;
    assert_eq!(
        (e[0].part, e[0].sort),
        (Part::Folder(from.s.folders[0].id), Sort::Folder)
    );
    assert_eq!(
        (e[1].sort, e[2].sort, e[4].sort),
        (Sort::Audio, Sort::Notes, Sort::Bus)
    );
    assert_eq!(
        (e[7].part, e[7].about.as_str()),
        (Part::Scene(1), "2 clips")
    );
    assert_eq!(
        (e[8].part, e[11].part),
        (Part::Clip(0, 0), Part::Slot(1, 1))
    );
    assert!(e[1].audio > 0 && e[0].audio > e[1].audio);
    from.untouched();
    // A file that ends too early is refused, whole or listed.
    let half = from.dir.path().join("half.tcs");
    fs::write(&half, &from.bytes[..from.bytes.len() / 3])?;
    assert!(contents(&half).is_err());
    Ok(())
}

#[test]
fn a_folder_brought_along_sounds_as_in_its_own_project() -> Result<()> {
    let from = Source::new(&song()?)?;
    let folder = from.part("Synths")?;
    let mut to = Session::default();
    // Both returns are missing, the second as the first one feeds it.
    let gaps = from.s.bus_gaps(&[folder], &to)?;
    let names: Vec<&str> = gaps.iter().map(|g| &*g.1).collect();
    assert_eq!(names, ["Echo", "Room"]);
    let ids: Vec<u16> = gaps.iter().map(|g| g.0).collect();
    let g = goal(&to);
    let new = to.bring(&from.s, &[folder], &ids, g)?;
    assert_eq!(
        (new.tracks.len(), new.folders.len(), new.lost.len()),
        (2, 1, 0)
    );
    let mut alone = from.s.clone();
    alone.remove_rows(&[2], &[])?;
    assert!(wave(&alone) == wave(&again(&to)?));
    from.untouched();

    // Without them the sends are left out, and it is said.
    let mut dry = Session::default();
    let new = dry.bring(&from.s, &[folder], &[], g)?;
    assert_eq!(new.lost, ["the send to Echo"]);
    assert!(dry.tracks.iter().all(|t| t.lane.routing.sends.is_empty()));
    // One of the same name is used, whatever is on it.
    let mut other = Session::default();
    let id = other.routing.add("echo")?;
    assert!(from.s.bus_gaps(&[folder], &other)?.is_empty());
    let new = other.bring(&from.s, &[folder], &[], g)?;
    assert!(new.lost.is_empty() && other.tracks[0].lane.routing.sends[0].bus == id);
    Ok(())
}

#[test]
fn a_track_and_a_bus_come_alone_and_twice() -> Result<()> {
    let from = Source::new(&song()?)?;
    let mut to = Session::default();
    let g = goal(&to);
    to.bring(&from.s, &[from.part("Low")?], &[], g)?;
    let mut alone = from.s.clone();
    alone.remove_rows(&[0, 1], &[alone.folders[0].id])?;
    assert!(wave(&alone) == wave(&again(&to)?));
    let bus = from.part("Echo")?;
    for name in ["Echo", "Echo 2"] {
        let g = goal(&to);
        let new = to.bring(&from.s, &[bus], &[], g)?;
        assert_eq!(new.buses.len(), 1);
        let b = to.routing.bus(new.buses[0]).unwrap();
        assert_eq!((b.name.as_str(), b.effects.modules.len()), (name, 1));
    }
    from.untouched();
    Ok(())
}

#[test]
fn a_scene_finds_its_tracks_or_brings_them() -> Result<()> {
    let from = Source::new(&song()?)?;
    let scene = from.part("Chorus")?;
    // What the scene is, played on its own tracks.
    let lay = |s: &mut Session, tracks: &[usize], slot: usize| -> Result<Vec<f32>> {
        for t in &mut s.tracks {
            t.lane.clips = vec![Clip::blank()];
        }
        for i in tracks {
            s.arrange_slot(*i, slot, 0)?;
        }
        Ok(wave(s))
    };
    let mut own = from.s.clone();
    let mut to = Session::default();
    // A track that leaves its folder still goes through the bus of it.
    let gaps = from.s.bus_gaps(&[scene], &to)?;
    let mut names: Vec<&str> = gaps.iter().map(|g| &*g.1).collect();
    names.sort_unstable();
    assert_eq!(names, ["Echo", "Room", "Synths"]);
    let along: Vec<u16> = gaps.iter().map(|g| g.0).collect();
    let g = goal(&to);
    let new = to.bring(&from.s, &[scene], &along, g)?;
    assert_eq!(
        (new.scenes.as_slice(), new.tracks.as_slice()),
        (&[0][..], &[0, 1][..])
    );
    assert_eq!(
        (to.scene(0).name.as_str(), to.tracks[0].lane.name.as_str()),
        ("Chorus", "Keys")
    );
    assert!(to
        .tracks
        .iter()
        .all(|t| t.lane.clips.iter().all(Clip::is_blank)));
    // Once more: the tracks are there by now.
    let g = goal(&to);
    let new = to.bring(&from.s, &[scene], &[], g)?;
    let names: Vec<&str> = to.tracks.iter().map(|t| &*t.lane.name).collect();
    assert_eq!((names, new.tracks.len()), (vec!["Keys", "Low"], 0));
    let mut to = again(&to)?;
    assert!(lay(&mut own, &[1, 2], 1)? == lay(&mut to, &[0, 1], 0)?);
    from.untouched();
    Ok(())
}

#[test]
fn a_clip_goes_to_a_track_a_slot_or_one_of_its_own() -> Result<()> {
    let from = Source::new(&song()?)?;
    let mut to = Session::default();
    let g = goal(&to);
    let new = to.bring(&from.s, &[Part::Clip(2, 0)], &[], g)?;
    assert_eq!(new.clips, [(0, Some(0))]);
    assert_eq!(to.tracks[0].lane.name, "Low");
    let mut alone = from.s.clone();
    alone.remove_rows(&[0, 1], &[alone.folders[0].id])?;
    alone.tracks[0].lane.slots = Some(vec![]);
    assert!(wave(&alone) == wave(&again(&to)?));
    // On a track that can play it, later in the song.
    let g = Goal {
        at: 96_000,
        track: Some(0),
        ..goal(&to)
    };
    let new = to.bring(&from.s, &[Part::Clip(2, 0)], &[], g)?;
    assert_eq!((new.clips[0].0, to.tracks[0].lane.clips.len()), (0, 2));
    // One with notes finds none here, so it brings a track.
    let new = to.bring(&from.s, &[Part::Clip(1, 0)], &[], g)?;
    assert_eq!(
        (new.clips[0].0, to.tracks[1].lane.name.as_str()),
        (1, "Keys")
    );
    let g = Goal {
        track: Some(1),
        slot: Some(10),
        ..g
    };
    to.bring(&from.s, &[Part::Slot(1, 1)], &[], g)?;
    assert!(to.tracks[1].lane.slot(10).is_some());
    from.untouched();
    Ok(())
}

#[test]
fn a_file_of_the_first_format_is_read_by_the_same_loader() -> Result<()> {
    let from = Source::new(&Session::demo()?)?;
    assert!(from.bytes.starts_with(b"TCSTUD01"));
    let all = contents(&from.path)?;
    assert_eq!(all.glance.tracks, from.s.tracks.len());
    let parts: Vec<Part> = (0..from.s.tracks.len()).map(Part::Track).collect();
    let mut to = Session {
        master: from.s.master,
        bus_gain: from.s.bus_gain,
        extra_groups: from.s.extra_groups.clone(),
        ..from.s.frame()
    };
    let g = goal(&to);
    to.bring(&from.s, &parts, &[], g)?;
    assert!(wave(&from.s) == wave(&again(&to)?));
    from.untouched();
    Ok(())
}

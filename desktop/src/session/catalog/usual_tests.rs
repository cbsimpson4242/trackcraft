// SPDX-License-Identifier: GPL-3.0-or-later
use super::{usual::Kind, *};
use crate::session::{
    folders::Place,
    piece::Keep,
    sequence::{sequence_track, Note, Sequence},
};

fn end(s: &Session) -> Place {
    Place {
        folder: 0,
        index: s.tracks.len(),
    }
}

#[test]
fn plain_ones_have_names_of_their_own() -> Result<()> {
    let mut s = Session::demo()?;
    for kind in Kind::ALL.into_iter().chain(Kind::ALL) {
        let to = end(&s);
        let new = s.begin(kind, None, to)?;
        assert_eq!(
            new.tracks.len(),
            usize::from(matches!(kind, Kind::Instrument | Kind::Audio))
        );
        assert_eq!(new.folder.is_some(), kind == Kind::Folder);
        for t in &s.tracks[new.tracks] {
            assert_eq!(Kind::of(t), kind);
        }
        s.check_whole()?;
    }
    let names: Vec<&str> = s
        .tracks
        .iter()
        .rev()
        .take(4)
        .map(|t| &*t.lane.name)
        .collect();
    assert_eq!(
        names,
        ["Audio 2", "Instrument 2", "Audio 1", "Instrument 1"]
    );
    let buses: Vec<&str> = s.routing.buses.iter().map(|b| &*b.name).collect();
    assert!(
        buses.ends_with(&["Folder 1", "Bus 1", "Folder 2", "Bus 2"]),
        "{buses:?}"
    );
    Ok(())
}

#[test]
fn others_begin_like_a_piece() -> Result<()> {
    let mut from = Session::demo()?;
    let verb = from.routing.add("Echo")?;
    from.routing.buses.last_mut().unwrap().gain = 0.5;
    from.tracks[0].lane.look.color = 3;
    from.tracks[0].lane.volume = 0.25;
    let (folder, _) = from.fold_tracks(&[1, 2], "Strings")?;
    let mut to = Session::default();
    for (kind, piece) in [
        (Kind::of(&from.tracks[0]), from.piece(&[0], &[], &[])?),
        (Kind::Folder, from.piece(&[], &[folder], &[])?),
        (Kind::Bus, from.piece(&[], &[], &[verb])?),
    ] {
        let mut piece = piece;
        piece.thin(Keep::NOTHING)?;
        assert!(kind.fits(&piece), "{kind:?}");
        for other in Kind::ALL.into_iter().filter(|k| *k != kind) {
            assert!(!other.fits(&piece), "{kind:?} passes for {other:?}");
        }
        for _ in 0..2 {
            let at = end(&to);
            to.begin(kind, Some(&piece), at)?;
            to.check_whole()?;
        }
    }
    let first = from.tracks[0].lane.name.clone();
    assert_eq!(to.tracks[0].lane.name, first);
    assert_eq!(to.tracks[1].lane.name, format!("{first} 2"));
    for t in &to.tracks[..2] {
        assert_eq!((t.lane.volume, t.lane.look.color), (0.25, 3));
        assert_eq!(t.lane.sound, from.tracks[0].lane.sound);
        assert!(t.lane.clips.iter().all(Clip::is_blank));
    }
    assert_eq!(to.tracks.len(), 6);
    let names: Vec<&str> = to.folders.iter().map(|f| &*f.name).collect();
    assert_eq!(names, ["Strings", "Strings 2"]);
    let buses: Vec<(&str, f64)> = to
        .routing
        .buses
        .iter()
        .map(|b| (&*b.name, f64::from(b.gain)))
        .collect();
    assert_eq!(
        buses.iter().map(|b| b.0).collect::<Vec<_>>(),
        ["Strings", "Strings 2", "Echo", "Echo 2"]
    );
    assert_eq!(buses[3].1, 0.5);
    // One that was filled with something else is refused, and nothing changes.
    let was = to.tracks.len();
    let at = end(&to);
    assert!(to.begin(Kind::Bus, Some(&from), at).is_err() && to.tracks.len() == was);
    Ok(())
}

#[test]
fn notes_are_played_by_the_same_instrument() -> Result<()> {
    let mut seq = Sequence::new(120, 1);
    seq.notes = [60, 64, 67]
        .map(|key| Note {
            tick: u32::from(key) * 10,
            key,
            len: 240,
            velocity: 100,
            expression: Default::default(),
            ops: Default::default(),
        })
        .to_vec();
    let t = &sequence_track("Lead".into(), seq, Voice::Saw, 0, &[])?;
    let mut notes = t.sequence()?;
    notes.notes.truncate(2);
    let new = t.playing(notes.clone())?;
    assert_eq!(new.sequence()?.notes, notes.notes);
    assert_eq!(
        (&new.lane.sound, new.lane.voice),
        (&t.lane.sound, t.lane.voice)
    );
    assert!(!new.lane.clips.is_empty() && !new.lane.clips[0].is_blank());
    let audio = import_rest()?;
    assert!(audio.playing(notes).is_err() && audio.emptied()?.lane.clips[0].is_blank());
    Ok(())
}

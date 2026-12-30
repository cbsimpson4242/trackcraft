// SPDX-License-Identifier: GPL-3.0-or-later
use super::{sequence::instrument_track, *};
use crate::audio::{
    self,
    automation::{self as auto, Owner, Point, Shape},
    instruments,
    routing::Send,
    sound,
};

fn tone(name: &str, hz: f32) -> Track {
    let mut t = create(name.into(), |w| {
        for k in 0..48_000 {
            let x = (k as f32 * hz / 48_000. * std::f32::consts::TAU).sin() * 0.2;
            w.write_sample(x)?;
            w.write_sample(x)?;
        }
        Ok(())
    })
    .unwrap();
    t.lane.name = name.into();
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
    seq.play_with(instruments::factory(instruments::Kind::ALL[0]).swap_remove(0));
    instrument_track(name.into(), seq, 0, vec![]).unwrap()
}
/// Two tracks in a folder, one on its own, and a return that they feed.
fn song() -> Result<Session> {
    let mut s = Session {
        tracks: vec![tone("Voice", 440.), keys("Keys"), tone("Low", 110.)],
        ..Session::default()
    };
    let echo = s.routing.add("Echo")?;
    s.routing.buses[0]
        .effects
        .modules
        .push(sound::Module::new(sound::Kind::Echo));
    for t in &mut s.tracks[..2] {
        t.lane.routing.sends.push(Send {
            bus: echo,
            level: 0.5,
            pre: false,
        });
    }
    let line = vec![
        Point::new(0, 0.1, Shape::Linear),
        Point::new(40_000, 0.6, Shape::Hold),
    ];
    auto::store(&mut s, Owner::Track(0), &Param::Gain, line)?;
    s.tracks[0].lane.look.color = 3;
    s.fold_tracks(&[0, 1], "Synths")?;
    Ok(s)
}
fn wave(s: &Session) -> Vec<f32> {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("x.wav");
    audio::export(s, &p).unwrap();
    let mut r = WavReader::open(p).unwrap();
    r.samples::<f32>().map(|x| x.unwrap()).collect()
}
fn through_a_file(s: &Session) -> Result<Session> {
    let dir = tempfile::tempdir()?;
    let p = dir.path().join("piece.tcs");
    s.save(&p, false)?;
    Session::open(&p)
}

#[test]
fn a_piece_sounds_like_the_part_that_it_is_of() -> Result<()> {
    let s = song()?;
    let folder = s.folders[0].id;
    let echo = s
        .routing
        .buses
        .iter()
        .find(|b| b.name == "Echo")
        .unwrap()
        .id;
    // The folder and the bus that it feeds, through a file and into another
    // project.
    let piece = through_a_file(&s.piece(&[], &[folder], &[echo])?)?;
    assert_eq!((piece.tracks.len(), piece.folders.len()), (2, 1));
    let mut other = Session::default();
    let all: Vec<u16> = piece.routing.buses.iter().map(|b| b.id).collect();
    let mut what = piece.lift_all()?;
    assert_eq!(what.missing(&piece, &other).len(), 1);
    what.along(&piece, &all);
    let (at, lost) = other.drop_tracks(
        &what,
        Place {
            folder: 0,
            index: 0,
        },
        false,
    )?;
    assert_eq!((at, lost.len()), (0, 0));
    let mut alone = s.clone();
    alone.remove_rows(&[2], &[])?;
    assert!(wave(&alone) == wave(&other));
    // Without the bus, its name is still known, and the send finds one here.
    let piece = through_a_file(&s.piece(&[], &[folder], &[])?)?;
    let stub = piece
        .routing
        .buses
        .iter()
        .find(|b| b.name == "Echo")
        .unwrap();
    assert!(stub.effects.is_empty());
    let mut other = Session::default();
    other.routing.add("ECHO")?;
    let what = piece.lift_all()?;
    assert!(what.missing(&piece, &other).is_empty());
    let (_, lost) = other.drop_tracks(
        &what,
        Place {
            folder: 0,
            index: 0,
        },
        false,
    )?;
    assert!(lost.is_empty() && other.tracks[0].lane.routing.sends.len() == 1);
    // A bus by itself.
    let piece = through_a_file(&s.piece(&[], &[], &[echo])?)?;
    let mut other = Session::default();
    let what = piece.lift_all()?;
    assert_eq!(what.counts(), (0, 0, 1));
    other.drop_tracks(
        &what,
        Place {
            folder: 0,
            index: 0,
        },
        false,
    )?;
    assert_eq!(other.routing.buses[0].name, "Echo");
    assert_eq!(other.routing.buses[0].effects.modules.len(), 1);
    Ok(())
}

#[test]
fn what_is_not_kept_leaves_the_devices_alone() -> Result<()> {
    let s = song()?;
    let devices = |s: &Session| -> Vec<_> {
        let all = s.tracks.iter().map(|t| {
            let q = t.lane.sequence.as_ref().map(|q| q.patch.clone());
            (q, t.lane.sound.clone(), t.lane.routing.clone(), t.lane.look)
        });
        all.collect()
    };
    let heard = |s: &Session| {
        let own = |t: &Track| t.lane.clips.iter().filter(|c| !c.is_blank()).count();
        s.tracks.iter().map(own).collect::<Vec<_>>()
    };
    for (clips, audio, automation) in [
        (true, true, true),
        (true, false, true),
        (false, true, false),
        (false, false, false),
    ] {
        let mut p = s.clone();
        p.thin(Keep {
            clips,
            audio,
            automation,
        })?;
        let p = through_a_file(&p)?;
        let count = |on: bool| usize::from(on);
        assert_eq!(heard(&p), [count(audio), count(clips), count(audio)]);
        assert!(devices(&p) == devices(&s));
        assert_eq!(p.tracks[1].takes_notes(), true);
        assert_eq!(p.tracks[0].media.frames < 100, !audio);
        let moves = !p.tracks[0].lane.curves.is_empty() || !p.tracks[0].lane.automation.is_empty();
        assert_eq!(moves, automation);
        // Notes can be written on it at once.
        let mut p = p;
        let n = Note {
            tick: 0,
            key: 60,
            len: 480,
            velocity: 90,
            expression: Default::default(),
            ops: Default::default(),
        };
        p.tracks[1].append_notes(vec![n], 48_000)?;
    }
    Ok(())
}

#[test]
fn nothing_of_the_machine_stays_in_it() -> Result<()> {
    let side = |jack: Jack, name: &str| -> Side {
        let port = serde_json::json!([{ "jack": jack, "name": name }]);
        serde_json::from_value(port).unwrap()
    };
    let (inputs, outputs) = (side(Jack::Mono(3), "Singer"), side(Jack::Pair(4), "Phones"));
    let mut s = song()?;
    s.tracks[0].lane.record.input = takes::Input::Mono(3);
    s.tracks[2].lane.record.input = takes::Input::Pair(6);
    s.tracks[2].lane.routing.output = Output::Port(Jack::Pair(4));
    s.tracks[1].lane.midi.input.port = Some("Some keyboard".into());
    let mut p = s.clone();
    let names = p.uproot(&inputs, &outputs);
    let text = serde_json::to_string(&p.manifest().0)?;
    assert!(!text.contains("Some keyboard"));
    assert_eq!(p.tracks[0].lane.record.input, takes::Input::default());
    assert_eq!(p.tracks[2].lane.routing.output, Output::Master);
    let mut p = through_a_file(&p)?;
    // The same names stand for other channels elsewhere, or for none.
    let (inputs, none) = (side(Jack::Mono(1), "singer"), Side::default());
    let lost = p.replant(&names, (&inputs, &none), (&[], &[]));
    assert_eq!(p.tracks[0].lane.record.input, takes::Input::Mono(1));
    assert_eq!(p.tracks[2].lane.routing.output, Output::Master);
    assert_eq!(lost, ["Phones"]);
    Ok(())
}

// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::audio::automation::Point;

fn note(tick: u32, key: u8, len: u32, velocity: u8) -> Note {
    Note {
        tick,
        key,
        len,
        velocity,
        expression: Default::default(),
        ops: Default::default(),
    }
}
fn song() -> Result<Session> {
    let mut s = Session {
        bpm: 97,
        meter: 3,
        ..Session::default()
    };
    s.timing(Marker {
        frame: 200_001,
        bpm: 140,
        meter: 4,
    })?;
    s.timing(Marker {
        frame: 200_001 + 82_286,
        bpm: 140,
        meter: 4,
    })?;
    s.timing(Marker {
        frame: 500_000,
        bpm: 61,
        meter: 7,
    })?;
    let mut q = Sequence::new(97, 9);
    q.notes = vec![
        note(0, 48, 700, 31),
        note(0, 60, 5, 127),
        note(481, 64, 1_111, 64),
        note(481, 65, 1_111, 65),
        note(9_000, 72, 1_760, 1),
        note(16_000, 72, 960, 80),
    ];
    q.program = Some(18);
    let mut t = sequence_track("Lead — Größe".into(), q, Voice::Saw, 0, &[])?;
    t.lane.volume = 0.5;
    t.lane.pan = -1.;
    let mut q = Sequence::new(140, 2);
    q.notes = vec![
        note(0, 36, 120, 120),
        note(480, 38, 120, 90),
        note(1_920, 36, 240, 70),
    ];
    q.instrument = Instrument::Drums;
    let mut k = sequence_track("Kit".into(), q, Voice::Sine, 0, &[])?;
    k.lane.clips[0].start = 200_001;
    k.lane.curves = vec![Curve {
        param: Param::Volume,
        label: String::new(),
        points: vec![
            Point::new(210_000, 0.1, Shape::Hold),
            Point::new(260_000, 0.5, Shape::Hold),
        ],
    }];
    s.tracks = vec![t, k];
    Ok(s)
}
type Plain = Vec<(u64, u64, u8, u8)>;
fn all(s: &Session) -> Result<Vec<Plain>> {
    s.tracks.iter().map(|t| heard(s, t, true)).collect()
}

#[test]
fn a_song_with_tempo_changes_returns() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("a.mid");
    let s = song()?;
    let mut report = Report::default();
    assert_eq!(write(&s, "Title", &path, true, &mut report)?, 2);
    assert!(write(&s, "Title", &path, true, &mut report).is_err());
    let m = read(
        &path,
        &Session::default(),
        true,
        Split::Channels,
        &Progress::default(),
    )?;
    let (bpm, meter, markers) = m.time.context("no tempo map")?;
    // The tempo, meter and sections come back to the frame.
    assert_eq!((bpm, meter), (97, 3));
    for (a, b) in markers.iter().zip(&s.markers) {
        assert!(a.frame.abs_diff(b.frame) <= 16, "{a:?} {b:?}");
        assert_eq!((a.bpm, a.meter), (b.bpm, b.meter));
    }
    assert_eq!(markers.len(), 3);
    let back = Session {
        bpm,
        meter,
        markers,
        tracks: m.tracks,
        ..Session::default()
    };
    let names: Vec<_> = back.tracks.iter().map(|t| t.lane.name.as_str()).collect();
    assert_eq!(names, ["Lead — Größe", "Kit"]);
    let lead = back.tracks[0].lane.sequence.as_ref().unwrap();
    assert_eq!(lead.program, Some(18));
    assert_eq!(
        lead.patch.as_ref().map(|p| p.name.as_str()),
        Some("Full drawbars")
    );
    assert_eq!(
        back.tracks[1].lane.sequence.as_ref().unwrap().instrument,
        Instrument::Drums
    );
    assert!((back.tracks[0].lane.volume - 0.5).abs() < 0.01);
    assert_eq!(back.tracks[0].lane.pan, -1.);
    let volume = &back.tracks[1].lane.curves[0];
    assert_eq!(volume.param, Param::Volume);
    let at = |f| automation::value(&volume.points, f).unwrap();
    assert!((at(220_000) - 0.1).abs() < 0.01 && (at(300_000) - 0.5).abs() < 0.01);
    // Every note is where it was, within a tick.
    for (a, b) in all(&s)?.iter().zip(all(&back)?) {
        assert_eq!(a.len(), b.len());
        for (x, y) in a.iter().zip(b) {
            assert_eq!((x.2, x.3), (y.2, y.3));
            assert!(
                x.0.abs_diff(y.0) <= 50 && x.1.abs_diff(y.1) <= 80,
                "{x:?} {y:?}"
            );
        }
    }
    // And a second trip changes nothing more.
    let again = dir.path().join("b.mid");
    write(&back, "Title", &again, true, &mut report)?;
    let m = read(
        &again,
        &Session::default(),
        true,
        Split::Channels,
        &Progress::default(),
    )?;
    assert_eq!(m.tracks[0].lane.sequence, back.tracks[0].lane.sequence);
    Ok(())
}
#[test]
fn the_projects_tempo_can_be_kept() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("a.mid");
    let s = song()?;
    write(&s, "T", &path, true, &mut Report::default())?;
    let project = Session {
        bpm: 200,
        ..Session::default()
    };
    let m = read(
        &path,
        &project,
        false,
        Split::Channels,
        &Progress::default(),
    )?;
    assert!(m.time.is_none());
    assert!(m.report.to_string().contains("Notes follow the project"));
    let q = m.tracks[0].lane.sequence.as_ref().unwrap();
    // The same beats at another tempo.
    assert_eq!((q.bpm, q.notes[0].tick, q.notes[0].len), (200, 0, 700));
    assert_eq!((q.notes[2].tick, q.notes[2].len), (481, 1_111));
    Ok(())
}
#[test]
fn what_plays_is_what_is_written() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut s = Session::default();
    let mut q = Sequence::new(120, 2);
    q.notes = vec![
        note(0, 60, 1_920, 100),
        note(1_920, 67, 480, 100),
        note(2_400, 50, 240, 70),
    ];
    q.notes[1].ops.repeats = 4;
    q.notes[2].ops.mute = true;
    q.fx = notefx::Chain::factory(0);
    let mut t = sequence_track("Arp".into(), q, Voice::Saw, 0, &[])?;
    let mut again = t.lane.clips[0].clone();
    again.start = again.len;
    again.len /= 2;
    t.lane.clips.push(again);
    s.tracks.push(t);
    let quiet = Progress::default();
    let count = |effects: bool, name: &str| -> Result<Vec<Note>> {
        let path = dir.path().join(name);
        write(&s, "T", &path, effects, &mut Report::default())?;
        let m = read(&path, &s, false, Split::Channels, &quiet)?;
        Ok(m.tracks[0].lane.sequence.clone().unwrap().notes)
    };
    let plain = count(false, "plain.mid")?;
    let plain: Vec<_> = plain.iter().map(|n| (n.tick, n.key, n.len)).collect();
    // Notes that never play stay out of both.
    let twice = [(0, 60, 1_920), (1_920, 67, 480), (3_840, 60, 1_920)];
    assert_eq!(plain, twice);
    let played = count(true, "played.mid")?;
    assert!(played.len() > 12, "{}", played.len());
    let heard = heard(&s, &s.tracks[0], true)?;
    assert_eq!(heard.len(), played.len());
    for (a, b) in heard.iter().zip(&played) {
        assert!((a.0 as f64 / 50. - f64::from(b.tick)).abs() <= 1.);
        assert_eq!((a.2, a.3), (b.key, b.velocity));
    }
    Ok(())
}

/// A file from single events: a delta, then the bytes of the message.
fn file(format: u8, ppq: u16, tracks: &[&[(u32, &[u8])]]) -> Vec<u8> {
    let mut out = b"MThd\0\0\0\x06\0".to_vec();
    out.push(format);
    out.extend((tracks.len() as u16).to_be_bytes());
    out.extend(ppq.to_be_bytes());
    for t in tracks {
        let mut body = vec![];
        for (delta, message) in *t {
            let mut parts = vec![(*delta & 127) as u8];
            let mut rest = delta >> 7;
            while rest > 0 {
                parts.push((rest & 127) as u8 | 128);
                rest >>= 7;
            }
            body.extend(parts.iter().rev());
            body.extend(*message);
        }
        body.extend([0, 0xFF, 0x2F, 0]);
        out.extend(b"MTrk");
        out.extend((body.len() as u32).to_be_bytes());
        out.extend(body);
    }
    out
}
fn load(data: Vec<u8>, split: Split) -> Result<Music> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("Tune.mid");
    std::fs::write(&path, data)?;
    read(
        &path,
        &Session::default(),
        true,
        split,
        &Progress::default(),
    )
}

#[test]
fn channels_controllers_and_bends_find_their_place() -> Result<()> {
    let data = file(
        0,
        96,
        &[&[
            (0, b"\xFF\x03\x04Song"),
            (0, b"\xFF\x51\x03\x07\xA1\x20"),
            (0, b"\xFF\x58\x04\x06\x03\x18\x08"),
            (0, &[0xC0, 38]),
            (0, &[0xB0, 7, 127]),
            (0, &[0xB0, 101, 0]),
            (0, &[0xB0, 100, 0]),
            (0, &[0xB0, 6, 12]),
            (0, &[0xE0, 0, 72]),
            (0, &[0x90, 40, 100]),
            (0, &[0x99, 36, 90]),
            (48, &[0xE0, 0, 96]),
            (48, &[0x80, 40, 90]),
            (0, &[0x89, 36, 0]),
            (0, &[0xE0, 0, 64]),
            (0, &[0xB0, 11, 64]),
            (0, &[0xB0, 1, 99]),
            (0, &[0xB0, 64, 127]),
            (0, &[0x90, 41, 100]),
            (24, &[0x90, 41, 0]),
            (72, &[0xD0, 127]),
            (96, &[0xB0, 64, 0]),
            (0, &[0xC0, 5]),
        ]],
    );
    let m = load(data, Split::Channels)?;
    let (bpm, meter, _) = m.time.clone().unwrap();
    assert_eq!((bpm, meter), (120, 3));
    let names: Vec<_> = m.tracks.iter().map(|t| t.lane.name.as_str()).collect();
    assert_eq!(names, ["Song 1", "Song 10"]);
    let l = &m.tracks[0].lane;
    let q = l.sequence.as_ref().unwrap();
    assert_eq!(q.program, Some(38));
    // A range of an octave: bent an eighth of it up at first, half at the end.
    let x = q.notes[0].expression;
    assert_eq!((x.cents, x.slide), (150, 450));
    // The pedal holds the second note for two and a half beats more.
    assert_eq!((q.notes[1].tick, q.notes[1].len), (480, 960));
    assert_eq!(q.notes[1].expression.touch, 100);
    assert_eq!(l.volume, 1.);
    assert_eq!(
        (l.curves[0].param.clone(), l.curves[0].points.len()),
        (Param::Gain, 1)
    );
    let text = m.report.to_string();
    for word in ["modulation wheel", "Program changes", "Release velocities"] {
        assert!(text.contains(word), "{word} in {text}");
    }
    Ok(())
}
#[test]
fn tracks_stay_whole_on_request() -> Result<()> {
    let a: &[(u32, &[u8])] = &[
        (0, b"\xFF\x03\x01A"),
        (0, &[0x90, 60, 100]),
        (0, &[0x91, 64, 100]),
        (96, &[0x80, 60, 0]),
        (0, &[0x81, 64, 0]),
    ];
    let b: &[(u32, &[u8])] = &[(0, &[0x92, 50, 100]), (96, &[0x82, 50, 0])];
    let data = file(1, 96, &[a, b]);
    let by = |split| -> Result<Vec<String>> {
        let m = load(data.clone(), split)?;
        Ok(m.tracks.iter().map(|t| t.lane.name.clone()).collect())
    };
    assert_eq!(by(Split::Channels)?, ["A 1", "A 2", "Channel 3"]);
    assert_eq!(by(Split::Tracks)?, ["A", "Channel 3"]);
    Ok(())
}
#[test]
fn damaged_files_are_errors() -> Result<()> {
    let good = file(1, 96, &[&[(0, &[0x90, 60, 100]), (96, &[0x80, 60, 0])]]);
    assert!(load(good.clone(), Split::Channels).is_ok());
    for cut in 0..14 {
        assert!(load(good[..cut].to_vec(), Split::Channels).is_err());
    }
    let mut x = 5u32;
    for _ in 0..400 {
        let mut bad = good.clone();
        x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        let at = (x >> 9) as usize % bad.len();
        bad[at] = x as u8;
        let _ = load(bad, Split::Channels);
    }
    let mut songs = good.clone();
    songs[9] = 2;
    assert!(load(songs, Split::Channels).is_err());
    let empty = file(1, 96, &[&[]]);
    assert!(load(empty, Split::Channels).is_err());
    // Counted in film frames instead of beats: 25 a second, 40 parts each.
    let mut film = good;
    film[12] = 0xE7;
    film[13] = 40;
    let m = load(film, Split::Channels)?;
    assert_eq!(m.tracks[0].lane.sequence.as_ref().unwrap().notes[0].len, 92);
    Ok(())
}

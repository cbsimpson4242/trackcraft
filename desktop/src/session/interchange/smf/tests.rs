// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::{audio::automation::Point, session::expression::LIFE};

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
        bpm: 97.into(),
        meter: 3,
        ..Session::default()
    };
    s.timing(Marker {
        frame: 200_001,
        bpm: 140.into(),
        meter: 4,
    })?;
    s.timing(Marker {
        frame: 200_001 + 82_286,
        bpm: 140.into(),
        meter: 4,
    })?;
    s.timing(Marker {
        frame: 500_000,
        bpm: 61.into(),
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
    let Tempos {
        bpm,
        meter,
        markers,
        ..
    } = m.time.context("no tempo map")?;
    // The tempo, meter and sections come back to the frame.
    assert_eq!((bpm, meter), (97.into(), 3));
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
/// A file has no ramps. Its steps take as long as they do, so nothing drifts.
#[test]
fn a_tempo_curve_returns_as_steps_that_take_as_long() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("a.mid");
    let mut s = song()?;
    let point = |beat, bpm: f64, ramp| tempo::Point {
        at: tempo::parts(beat),
        bpm: bpm.into(),
        ramp,
    };
    let meter = |beat, over, under| tempo::Meter {
        at: tempo::parts(beat),
        over,
        under,
    };
    s.retime(
        &[
            point(0., 88.25, true),
            point(7., 163.4, true),
            point(9.5, 71.07, false),
        ],
        &[meter(0., 7, 8), meter(7., 5, 16)],
    )?;
    let mut report = Report::default();
    write(&s, "Title", &path, true, &mut report)?;
    let own = Session::default();
    let m = read(&path, &own, true, Split::Channels, &Progress::default())?;
    let mut back = Session {
        tracks: m.tracks,
        ..Session::default()
    };
    m.time.context("no tempo map")?.give(&mut back);
    assert_eq!(back.meters(), s.meters());
    let last = back.points().last().copied().context("no points")?;
    assert_eq!((last.at, last.bpm), (tempo::parts(9.5), 71.07.into()));
    let (a, b) = (s.sections(), back.sections());
    for i in 0..120 {
        let beat = i as f64 / 4.;
        let (x, y) = (tempo::frame(&a, beat), tempo::frame(&b, beat));
        assert!(x.abs_diff(y) <= 3, "beat {beat}: {x} {y}");
    }
    for (a, b) in all(&s)?.iter().zip(all(&back)?) {
        assert_eq!(a.len(), b.len());
        for (x, y) in a.iter().zip(b) {
            assert_eq!((x.2, x.3), (y.2, y.3));
            // A tick at the slowest tempo is 85 frames, and a step bends less.
            assert!(x.0.abs_diff(y.0) <= 170, "{x:?} {y:?}");
        }
    }
    Ok(())
}
#[test]
fn the_projects_tempo_can_be_kept() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("a.mid");
    let s = song()?;
    write(&s, "T", &path, true, &mut Report::default())?;
    let project = Session {
        bpm: 200.into(),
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
    assert_eq!(
        (q.bpm, q.notes[0].tick, q.notes[0].len),
        (200.into(), 0, 700)
    );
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
#[test]
fn notes_that_a_plugin_changes_are_told() -> Result<()> {
    let mut s = Session::default();
    let mut q = Sequence::new(120, 2);
    q.notes = vec![note(0, 60, 480, 100)];
    s.tracks
        .push(sequence_track("Up".into(), q, Voice::Saw, 0, &[])?);
    let told = |s: &Session, effects: bool| -> Result<usize> {
        let mut report = Report::default();
        bytes(s, "T", None, effects, &mut report)?;
        Ok(report.0.iter().filter(|l| l.1.contains("plug-ins")).count())
    };
    assert_eq!(told(&s, true)?, 0);
    s.tracks[0].lane.players.push(player()?);
    assert_eq!(told(&s, true)?, 1);
    assert_eq!(told(&s, false)?, 0, "they are as written then");
    s.tracks[0].lane.players[0].on = false;
    assert_eq!(told(&s, true)?, 0, "it changes nothing");
    Ok(())
}
/// A plug-in that is not there, ahead of an instrument.
fn player() -> Result<crate::session::hosted::Player> {
    let plugin = crate::audio::plugins::Plugin::received(
        "/path/to/octave.clap".into(),
        "org.example.octave".into(),
        "Octave".into(),
        vec![],
        &[],
        true,
    )?;
    Ok(crate::session::hosted::Player {
        plugin,
        on: true,
        off: false,
    })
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
    let time = m.time.clone().unwrap();
    assert_eq!((time.bpm, time.meter, time.tempo.under), (120.into(), 6, 8));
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
    for word in ["modulation wheel", "Program changes"] {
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

/// What a note does in a lane, at shares of its life.
fn moves_of(n: &Note, lane: Move, at: &[f64]) -> Vec<f32> {
    at.iter().map(|t| n.expression.at(lane, *t)).collect()
}
fn close(a: &[f32], b: &[f32], by: f32) {
    let near = a.iter().zip(b).all(|(a, b)| (a - b).abs() <= by);
    assert!(a.len() == b.len() && near, "{a:?} {b:?}");
}
#[test]
fn single_notes_keep_their_movements() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut s = song()?;
    let q = s.tracks[0].lane.sequence.as_mut().unwrap();
    let e = &mut q.notes[0].expression;
    e.draw(Move::Pitch, vec![(0, 0), (30_000, 700), (LIFE, -2_400)]);
    e.draw(Move::Pressure, vec![(0, 0), (LIFE, 1_000)]);
    // Two notes of one chord go their own ways.
    let e = &mut q.notes[2].expression;
    e.draw(Move::Timbre, vec![(0, -500), (40_000, 900)]);
    e.draw(Move::Pan, vec![(0, 300)]);
    let e = &mut q.notes[3].expression;
    e.draw(Move::Pitch, vec![(0, -200), (LIFE, -100)]);
    let q = s.tracks[1].lane.sequence.as_mut().unwrap();
    let e = &mut q.notes[2].expression;
    e.draw(Move::Pressure, vec![(0, 1_000), (LIFE, 0)]);
    let mut report = Report::default();
    let path = dir.path().join("a.mid");
    assert_eq!(write(&s, "T", &path, true, &mut report)?, 2);
    let text = report.to_string();
    assert!(text.contains("The pan of single notes") && text.contains("as MPE"));
    let quiet = Progress::default();
    let m = read(&path, &Session::default(), true, Split::Channels, &quiet)?;
    let names: Vec<_> = m.tracks.iter().map(|t| t.lane.name.as_str()).collect();
    assert_eq!(names, ["Lead — Größe", "Kit"]);
    let (a, b) = (&s.tracks[0].lane, &m.tracks[0].lane);
    let (x, y) = (a.sequence.as_ref().unwrap(), b.sequence.as_ref().unwrap());
    assert_eq!(y.program, Some(18));
    assert!((a.volume - b.volume).abs() < 0.01 && b.pan == -1.);
    let at = [0., 0.1, 0.3, 0.45, 0.6, 0.8, 0.95];
    assert_eq!(x.notes.len(), y.notes.len());
    for (m, n) in x.notes.iter().zip(&y.notes) {
        assert_eq!((m.key, m.velocity), (n.key, n.velocity));
        for (lane, by) in [
            (Move::Pitch, 25.),
            (Move::Pressure, 25.),
            (Move::Timbre, 25.),
        ] {
            let (a, b) = (moves_of(m, lane, &at), moves_of(n, lane, &at));
            close(&a, &b, by);
        }
    }
    // Drums keep channel 10 and their own pressure for each key.
    let q = m.tracks[1].lane.sequence.as_ref().unwrap();
    assert_eq!(q.instrument, Instrument::Drums);
    let got = moves_of(&q.notes[2], Move::Pressure, &[0.1, 0.5, 0.9]);
    close(&got, &[900., 500., 100.], 60.);
    assert!(q.notes[..2]
        .iter()
        .all(|n| n.expression == Default::default()));
    // Written again, it says the same.
    let mut back = Session {
        tracks: m.tracks,
        ..Session::default()
    };
    m.time.unwrap().give(&mut back);
    let again = dir.path().join("b.mid");
    write(&back, "T", &again, true, &mut Report::default())?;
    let n = read(&again, &Session::default(), true, Split::Channels, &quiet)?;
    // Every note is where it was.
    for (x, y) in all(&s)?.iter().flatten().zip(all(&back)?.iter().flatten()) {
        assert!(
            x.0.abs_diff(y.0) <= 50 && x.1.abs_diff(y.1) <= 80,
            "{x:?} {y:?}"
        );
    }
    let last = n.tracks[0].lane.sequence.as_ref().unwrap();
    let y = back.tracks[0].lane.sequence.as_ref().unwrap();
    for (m, n) in y.notes.iter().zip(&last.notes) {
        for lane in LANES {
            close(&moves_of(m, lane, &at), &moves_of(n, lane, &at), 30.);
        }
    }
    Ok(())
}
#[test]
fn channels_for_single_notes_are_known_with_and_without_a_word() -> Result<()> {
    // Three notes on channels 2 to 4, each with movements of its own.
    let on = |c: u8, key: u8| [0x90 | c, key, 100];
    let off = |c: u8, key: u8| [0x80 | c, key, 0];
    let bend = |c: u8, high: u8| [0xE0 | c, 0, high];
    let body: Vec<(u32, Vec<u8>)> = vec![
        (0, bend(1, 64).into()),
        (0, vec![0xB1, 74, 64]),
        (0, on(1, 60).into()),
        (0, on(2, 64).into()),
        (24, bend(1, 72).into()),
        (0, vec![0xD2, 127]),
        (24, vec![0xB1, 74, 127]),
        (48, off(1, 60).into()),
        (0, off(2, 64).into()),
        (0, bend(3, 60).into()),
        (0, on(3, 67).into()),
        (96, off(3, 67).into()),
    ];
    let with = |head: &[(u32, Vec<u8>)], split: bool| {
        let own: Vec<_> = match split {
            true => body.clone(),
            false => [head, &body[..]].concat(),
        };
        fn slices(all: &[(u32, Vec<u8>)]) -> Vec<(u32, &[u8])> {
            all.iter().map(|e| (e.0, &e.1[..])).collect()
        }
        match split {
            true => file(1, 96, &[&slices(head), &slices(&own)]),
            false => file(1, 96, &[&slices(&own)]),
        }
    };
    let rpn = |c: u8, n: u8, v: u8| {
        vec![
            (0, vec![0xB0 | c, 101, 0]),
            (0, vec![0xB0 | c, 100, n]),
            (0, vec![0xB0 | c, 6, v]),
        ]
    };
    let said = [rpn(0, 6, 15), rpn(1, 0, 24)].concat();
    let check = |m: &Music, range: f32| {
        assert_eq!(m.tracks.len(), 1, "{:?}", m.report);
        let q = m.tracks[0].lane.sequence.as_ref().unwrap();
        assert_ne!(q.instrument, Instrument::Drums);
        let keys: Vec<_> = q.notes.iter().map(|n| n.key).collect();
        assert_eq!(keys, [60, 64, 67]);
        // An eighth of the range up from the second quarter on.
        let e = &q.notes[0].expression;
        let up = range * 100. / 8.;
        assert!(e.at(Move::Pitch, 0.2).abs() < 3.);
        assert!((e.at(Move::Pitch, 0.3) - up).abs() < 3., "{e:?}");
        assert!(e.at(Move::Timbre, 0.4) < 10. && e.at(Move::Timbre, 0.6) > 990.);
        assert_eq!(e.at(Move::Pressure, 0.9), 0.);
        let e = &q.notes[1].expression;
        assert!(e.at(Move::Pitch, 0.9) == 0. && e.at(Move::Pressure, 0.3) > 990.);
        // The third begins bent and stays there.
        let e = &q.notes[2].expression;
        assert!((e.at(Move::Pitch, 0.5) + up / 2.).abs() < 3., "{e:?}");
    };
    check(&load(with(&said, false), Split::Channels)?, 24.);
    check(&load(with(&said, true), Split::Channels)?, 24.);
    check(&load(with(&said, true), Split::Tracks)?, 24.);
    let quiet = load(with(&[], false), Split::Channels)?;
    check(&quiet, 48.);
    assert!(quiet.report.to_string().contains("MPE"));
    // Unless the user knows better.
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("a.mid");
    std::fs::write(&path, with(&said, false))?;
    let base = Session::default();
    let by = |zones| {
        let done = Progress::default();
        read_as(&path, &base, true, Split::Channels, zones, &done)
    };
    assert_eq!(by(Some(Zones::default()))?.tracks.len(), 3);
    check(&by(Some(Zones::mpe()))?, 24.);
    // An ordinary song on several channels is not taken for one.
    let plain = [(0, vec![0xC1, 5]), (0, vec![0xC2, 9])];
    assert_eq!(load(with(&plain, false), Split::Channels)?.tracks.len(), 3);
    Ok(())
}
#[test]
fn pressure_of_keys_and_channels_becomes_curves() -> Result<()> {
    let data = file(
        0,
        96,
        &[&[
            (0, &[0x90, 60, 100]),
            (0, &[0x90, 64, 100]),
            (24, &[0xA0, 60, 127]),
            (24, &[0xA0, 60, 0]),
            (24, &[0xD0, 64]),
            (24, &[0x80, 60, 0]),
            (0, &[0x80, 64, 0]),
        ]],
    );
    let m = load(data, Split::Channels)?;
    let q = m.tracks[0].lane.sequence.as_ref().unwrap();
    let at = [0.2, 0.3, 0.45, 0.6, 0.8];
    let first = moves_of(&q.notes[0], Move::Pressure, &at);
    let second = moves_of(&q.notes[1], Move::Pressure, &at);
    close(&first, &[0., 1000., 1000., 0., 503.], 6.);
    close(&second, &[0., 0., 0., 0., 503.], 6.);
    Ok(())
}
#[test]
fn markers_have_names_and_sections_stay_sections() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("a.mid");
    let mut s = song()?;
    s.add_flag(0, "Intro")?;
    s.add_flag(230_000, "Größe")?;
    s.add_flag(3_000_000, "Section 9")?;
    write(&s, "T", &path, true, &mut Report::default())?;
    let quiet = Progress::default();
    let m = read(&path, &Session::default(), true, Split::Channels, &quiet)?;
    assert_eq!(m.time.as_ref().unwrap().markers.len(), 3);
    let names: Vec<_> = m.cues.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["Intro", "Größe", "Section 9"]);
    for (a, b) in m.cues.iter().zip(&s.cues) {
        assert!(a.frame.abs_diff(b.frame) <= 32, "{a:?} {b:?}");
    }
    // On the beats of a project that keeps its own tempo.
    let project = Session {
        bpm: 194.into(),
        ..Session::default()
    };
    let m = read(&path, &project, false, Split::Channels, &quiet)?;
    assert!(m.time.is_none());
    let beats = s.sections()[1].beats + (230_000. - 200_001.) * 140. / 2_880_000.;
    let at = (beats * 2_880_000. / 194.) as u64;
    assert!(m.cues[1].frame.abs_diff(at) <= 32, "{:?} {at}", m.cues[1]);
    Ok(())
}
/// How fast keys come up goes through a file and back, on one channel and in a
/// zone. What everybody writes who does not know is left out.
#[test]
fn speeds_of_releases_come_back() -> Result<()> {
    let speeds = [Some(127), None, Some(1), Some(63)];
    for zone in [false, true] {
        let mut seq = Sequence::new(120, 2);
        let keys = [48, 60, 60, 64];
        seq.notes = (0..4)
            .map(|i| note(i * 480, keys[i as usize], 240, 90))
            .collect();
        for (n, lift) in seq.notes.iter_mut().zip(speeds) {
            n.expression.lift = lift;
        }
        if zone {
            let bend = vec![(0, 0), (LIFE, 200)];
            seq.notes[0].expression.draw(Move::Pitch, bend);
        }
        let t = sequence::sequence_track("Keys".into(), seq.clone(), Voice::Saw, 0, &[])?;
        let s = Session {
            tracks: vec![t],
            ..Session::default()
        };
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("a.mid");
        let mut report = Report::default();
        write(&s, "A", &path, true, &mut report)?;
        let m = load(std::fs::read(&path)?, Split::Channels)?;
        let report = m.report.to_string();
        assert!(!report.contains("elease"), "{report}");
        let back = m.tracks[0].lane.sequence.as_ref().context("no notes")?;
        let found = back.notes.iter().map(|n| n.expression.lift);
        assert_eq!(found.collect::<Vec<_>>(), speeds, "zone {zone}");
        // The file for one track, written from the piano roll.
        let path = dir.path().join("b.mid");
        midi::write_sequence_as(&path, &seq, zone.then(Zone::default))?;
        let back = midi::read_sequence(&path, seq.bpm)?;
        let found = back.parts[0].notes.iter().map(|n| n.expression.lift);
        assert_eq!(found.collect::<Vec<_>>(), speeds, "alone, zone {zone}");
    }
    Ok(())
}

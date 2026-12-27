// SPDX-License-Identifier: GPL-3.0-or-later
//! The tempo map by itself, and what an edit of it moves and keeps.
use super::tempo::{self, parts, Bpm, Meter, Point};
use super::*;

fn point(beat: f64, bpm: f64, ramp: bool) -> Point {
    Point {
        at: parts(beat),
        bpm: bpm.into(),
        ramp,
    }
}
fn meter(beat: f64, over: u8, under: u8) -> Meter {
    Meter {
        at: parts(beat),
        over,
        under,
    }
}
const FOUR: Meter = Meter {
    at: 0,
    over: 4,
    under: 4,
};
/// Numbers that look random and are the same in every run.
fn dice(x: &mut u64, n: u64) -> u64 {
    *x ^= *x << 13;
    *x ^= *x >> 7;
    *x ^= *x << 17;
    (*x >> 16) % n
}

#[test]
fn tempos_keep_what_was_typed() {
    for (text, want) in [
        ("120", Some(120.)),
        ("127.35", Some(127.35)),
        ("127,35", Some(127.35)),
        (" 20 ", Some(20.)),
        ("666", Some(666.)),
        ("", None),
        ("fast", None),
    ] {
        assert_eq!(Bpm::parse(text).map(Bpm::f64), want, "{text:?}");
    }
    for bad in ["19.99", "666.01", "-3"] {
        assert!(Bpm::parse(bad).is_none_or(|b| !b.valid()), "{bad}");
    }
    assert_eq!(Bpm::from(127.35).to_string(), "127.35");
    assert_eq!(Bpm::from(120.).to_string(), "120");
    // Whole numbers are written as they always were.
    assert_eq!(serde_json::to_string(&Bpm::whole(97)).unwrap(), "97");
    let odd = serde_json::to_string(&Bpm::from(97.25)).unwrap();
    assert_eq!(serde_json::from_str::<Bpm>(&odd).unwrap(), 97.25);
}

/// Every beat has a frame that has the same beat again, on ramps of any slope.
#[test]
fn beats_and_frames_go_both_ways_to_the_sample() -> Result<()> {
    let mut x = 0x5EED_u64;
    for _ in 0..60 {
        let mut s = Session::default();
        let mut points = vec![];
        let mut beat = 0.;
        for _ in 0..1 + dice(&mut x, 12) {
            let bpm = 20. + dice(&mut x, 64_600) as f64 / 100.;
            points.push(point(beat, bpm, dice(&mut x, 4) > 0));
            beat += 0.01 + dice(&mut x, 4_000) as f64 / 100.;
        }
        s.set_tempo_map(&points, &[FOUR])?;
        let map = s.sections();
        let mut last = 0;
        for i in 0..2_000u64 {
            let b = beat * 1.2 * i as f64 / 2_000.;
            let exact = tempo::place(&map, b);
            assert!(
                (tempo::beat(&map, exact) - b).abs() < 1e-7,
                "{points:?} at {b}"
            );
            let f = tempo::frame(&map, b);
            assert!(f >= last && (f as f64 - exact).abs() <= 0.5);
            // A whole frame comes back as itself, through beats and as text.
            assert_eq!(tempo::frame(&map, tempo::beat(&map, f as f64)), f);
            let kept = tempo::beat_of(parts(tempo::beat(&map, f as f64)));
            assert_eq!(tempo::frame(&map, kept), f, "{points:?} at {b}");
            last = f;
        }
        // Sections meet, so nothing is counted twice or left out.
        for w in map.windows(2) {
            assert_eq!(w[0].end, w[1].frame);
            assert!((w[0].after(w[0].span) - w[1].exact).abs() < 1e-6);
            assert!((w[0].beats + w[0].span - w[1].beats).abs() < 1e-9);
        }
    }
    Ok(())
}

#[test]
fn every_meter_counts_its_own_bars() -> Result<()> {
    for over in 1..=32u8 {
        for under in tempo::UNDER {
            let mut s = Session::default();
            s.set_tempo_map(&[point(0., 132.7, false)], &[meter(0., over, under)])?;
            let map = s.sections();
            let bar = over as f64 * 4. / under as f64;
            for n in [0u64, 1, 2, 17, 100] {
                let at = tempo::frame(&map, n as f64 * bar);
                assert_eq!(tempo::bar(&map, n + 1), at, "{over}/{under}");
                assert_eq!(map[0].count(at), (n + 1, 0, 0), "{over}/{under}");
                if n > 0 {
                    let (number, beat, _) = map[0].count(at - 1);
                    assert_eq!((number, beat), (n, over as u64 - 1), "{over}/{under}");
                }
            }
        }
    }
    let mut s = Session::default();
    for bad in [(0, 4), (33, 4), (4, 3), (4, 64), (4, 0)] {
        let m = meter(0., bad.0, bad.1);
        assert!(s.set_tempo_map(&[point(0., 120., false)], &[m]).is_err());
    }
    Ok(())
}

#[test]
fn lines_of_bars_and_grids_cross_meters_and_ramps() -> Result<()> {
    let mut s = Session::default();
    let points = [point(0., 100., true), point(10., 160., false)];
    // Two bars of four, a bar of seven eighths cut short after three quarters
    // of a bar, and waltz from there.
    let meters = [FOUR, meter(8., 7, 8), meter(10.5, 3, 4)];
    s.set_tempo_map(&points, &meters)?;
    let map = s.sections();
    let lines: Vec<_> = [0., 4., 8., 10.5, 13.5, 16.5]
        .iter()
        .enumerate()
        .map(|(i, b)| (tempo::frame(&map, *b), i as u64 + 1))
        .collect();
    assert_eq!(tempo::bars(&map, 0, lines[5].0 + 1), lines);
    // The next line, the last and the nearest are taken from the same ones.
    let bar = Section::measure;
    for w in lines.windows(2) {
        let (a, b) = (w[0].0, w[1].0);
        assert_eq!(tempo::next_line(&map, a, bar), b);
        assert_eq!(tempo::last_line(&map, b - 1, bar), a);
        assert_eq!(tempo::last_line(&map, b, bar), b);
        assert_eq!(tempo::nearest_line(&map, a + 5, bar), a);
        assert_eq!(tempo::nearest_line(&map, b - 5, bar), b);
    }
    assert_eq!(s.section(tempo::frame(&map, 14.)).bar, 4);
    Ok(())
}

/// A second of audio, a bar of notes, and one of everything that has a place.
fn full() -> Result<Session> {
    let mut s = Session::default();
    let audio = create("Audio".into(), |w| {
        for n in 0..96_000 {
            w.write_sample((n % 100) as f32 / 200.)?;
            w.write_sample(0.)?;
        }
        Ok(())
    })?;
    s.tracks.push(audio);
    let mut seq = Sequence::new(120, 2);
    seq.toggle(0, 60, 480, 100)?;
    seq.toggle(1_920, 64, 480, 100)?;
    s.tracks
        .push(sequence_track("Notes".into(), seq, Voice::Saw, 0, &[])?);
    s.tracks[0].lane.clips[0].start = 48_000;
    s.tracks[1].lane.clips[0].start = 96_000;
    s.add_flag(72_000, "Here")?;
    s.cycle = Some((96_000, 192_000));
    s.tracks[0].lane.automation = vec![(0, 0.5), (48_000, 1.)];
    Ok(s)
}

#[test]
fn everything_stays_on_its_beats_and_audio_keeps_its_length() -> Result<()> {
    let mut s = full()?;
    let key = |root| Some(crate::session::key::Key::new(root, 0));
    s.tonal.change(72_000, key(2))?;
    s.tonal.change(144_000, key(5))?;
    use crate::audio::automation;
    s.globals.curves = vec![automation::Curve {
        param: automation::Param::Global(3),
        label: String::new(),
        points: [0, 72_000, 120_000]
            .map(|at| automation::Point::new(at, 0.5, automation::Shape::Linear))
            .into(),
    }];
    let (keys, knobs) = (s.tonal.clone(), s.globals.curves.clone());
    let old = s.sections();
    let beats = |map: &[Section], f: u64| tempo::beat(map, f as f64);
    let ramp = [point(0., 90., true), point(6., 180., false)];
    let moved = s.retime(&ramp, &[meter(0., 3, 4)])?;
    s.refit_audio()?;
    let map = s.sections();
    let there = |was: u64| tempo::frame(&map, beats(&old, was));
    assert_eq!(moved.to(48_000), there(48_000));
    let (audio, notes) = (&s.tracks[0].lane, &s.tracks[1].lane);
    assert_eq!(audio.clips[0].start, there(48_000));
    assert_eq!(audio.clips[0].len, 96_000, "seconds stay seconds");
    assert_eq!(notes.clips[0].start, there(96_000));
    assert_eq!(notes.clips[0].end(), there(96_000 + 192_000));
    assert_eq!(audio.automation[1].0, there(48_000));
    assert_eq!(s.cues[0].frame, there(72_000));
    assert_eq!(s.cycle, Some((there(96_000), there(192_000))));
    let at: Vec<u64> = s.tonal.marks.iter().map(|m| m.frame).collect();
    assert_eq!(at, [there(72_000), there(144_000)]);
    let at: Vec<u64> = s.globals.curves[0].points.iter().map(|p| p.at).collect();
    assert_eq!(at, [0, there(72_000), there(120_000)]);
    // And back again it is the project that it was.
    s.retime(&[point(0., 120., false)], &[FOUR])?;
    s.refit_audio()?;
    let first = full()?;
    assert_eq!(s.sections(), first.sections());
    for (t, u) in s.tracks.iter().zip(&first.tracks) {
        assert_eq!(t.lane.clips[0].start, u.lane.clips[0].start);
        assert_eq!(t.lane.clips[0].len, u.lane.clips[0].len);
        assert!(t.lane.clips[0].flow.is_none());
    }
    assert_eq!(
        s.tracks[1].sequence()?.notes,
        first.tracks[1].sequence()?.notes
    );
    assert_eq!((&s.tonal, &s.globals.curves), (&keys, &knobs));
    Ok(())
}

#[test]
fn a_clip_moved_along_a_ramp_lies_on_the_beats_there() -> Result<()> {
    let mut s = full()?;
    s.retime(&[point(0., 60., true), point(32., 240., false)], &[FOUR])?;
    let map = s.sections();
    let (bar, sixteen) = (tempo::frame(&map, 4.), tempo::frame(&map, 16.));
    assert_eq!(s.tracks[1].lane.clips[0].start, bar);
    let long = s.tracks[1].lane.clips[0].len;
    s.tracks[1].lane.clips[0].start = sixteen;
    s.conform()?;
    let c = &s.tracks[1].lane.clips[0];
    // The same eight beats, faster by now.
    assert_eq!(c.start, sixteen);
    assert_eq!(c.end(), tempo::frame(&map, 24.));
    assert!(c.len < long);
    let f = c.flow.as_ref().context("no flow")?;
    assert_eq!(
        c.start + f.frame(1_920.) - c.offset,
        tempo::frame(&map, 20.)
    );
    // Saved and opened again nothing has changed, not even the bytes.
    let dir = tempfile::tempdir()?;
    let (one, two) = (dir.path().join("1.tcs"), dir.path().join("2.tcs"));
    s.save(&one, false)?;
    let back = Session::open(&one)?;
    assert_eq!(back.sections(), map);
    assert_eq!(back.tracks[1].lane.clips, s.tracks[1].lane.clips);
    back.save(&two, false)?;
    assert!(std::fs::read(&one)? == std::fs::read(&two)?);
    Ok(())
}

#[test]
fn a_project_in_one_whole_tempo_is_written_as_it_always_was() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let head = |s: &Session, name: &str| -> Result<String> {
        let path = dir.path().join(name);
        s.save(&path, false)?;
        let data = std::fs::read(&path)?;
        let n = u64::from_le_bytes(data[8..16].try_into()?) as usize;
        Ok(String::from_utf8(data[16..16 + n].to_vec())?)
    };
    let mut s = full()?;
    let text = head(&s, "a.tcs")?;
    assert!(
        text.contains("\"bpm\":120") && !text.contains("\"tempo\""),
        "{text}"
    );
    s.set_bpm(0, 97.into())?;
    s.refit_audio()?;
    let text = head(&s, "b.tcs")?;
    assert!(
        text.contains("\"bpm\":97") && !text.contains("\"tempo\""),
        "{text}"
    );
    s.set_bpm(0, 97.25.into())?;
    s.add_meter(0, 7, 8)?;
    s.refit_audio()?;
    let path = dir.path().join("c.tcs");
    s.save(&path, false)?;
    let back = Session::open(&path)?;
    assert_eq!(back.bpm, 97.25);
    assert_eq!(back.section(0).signature(), "7/8");
    Ok(())
}

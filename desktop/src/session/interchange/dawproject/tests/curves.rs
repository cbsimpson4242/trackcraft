// SPDX-License-Identifier: GPL-3.0-or-later
//! Tempo curves and meters on their way through the format. `round` checks
//! every file against the published schema.
use super::*;
use crate::session::tempo::{parts, Meter as Signature, Point as Turn};

fn wind(s: &mut Session) -> Result<()> {
    let turn = |beat, bpm: f64, ramp| Turn {
        at: parts(beat),
        bpm: bpm.into(),
        ramp,
    };
    let sign = |beat, over, under| Signature {
        at: parts(beat),
        over,
        under,
    };
    s.retime(
        &[
            turn(0., 104.37, true),
            turn(2.5, 151.2, false),
            turn(5., 90., true),
            turn(5.75, 171.01, true),
            turn(14., 66.6, false),
        ],
        &[sign(0., 7, 8), sign(3.5, 3, 4), sign(9.5, 13, 16)],
    )?;
    s.refit_audio()
}

#[test]
fn a_project_on_a_tempo_curve_returns_exactly() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut s = rich()?;
    wind(&mut s)?;
    let back = round(&s, dir.path(), |_| {})?;
    let b = &back.session;
    assert_eq!((&s.tempo, s.sections()), (&b.tempo, b.sections()));
    same(&s, b);
    assert!(part(&s)? == part(b)?);
    // The file says it in the words of the format.
    let xml = String::from_utf8(unpack(&dir.path().join("a.dawproject"))?[0].1.clone())?;
    for word in [
        "<TempoAutomation",
        "<TimeSignatureAutomation",
        "value=\"104.37\"",
        "interpolation=\"linear\"",
        "numerator=\"13\"",
        "denominator=\"16\"",
    ] {
        assert!(xml.contains(word), "{word}");
    }
    Ok(())
}

#[test]
fn another_program_sees_the_same_curve_and_the_same_music() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut s = Session::demo()?;
    let mut q = Sequence::new(120, 4);
    q.notes = vec![
        note(0, 48, 700, 31),
        note(1_930, 60, 90, 127),
        note(3_700, 62, 400, 99),
        note(6_000, 64, 1_500, 80),
    ];
    let mut t = sequence_track("Notes".into(), q, Voice::Square, 0, &[])?;
    t.lane.clips[0].start = 24_000;
    t.lane.curves = vec![Curve {
        param: Param::Volume,
        label: String::new(),
        points: vec![
            Point::new(0, 0.2, Shape::Linear),
            Point::new(90_001, 0.7, Shape::Hold),
        ],
    }];
    s.tracks.push(t);
    s.add_flag(48_000, "Here")?;
    wind(&mut s)?;
    let back = round(&s, dir.path(), |files| files.retain(|f| f.0 != EXTRA))?;
    let b = &back.session;
    assert_eq!((s.points(), s.meters()), (b.points(), b.meters()));
    assert_eq!(s.sections(), b.sections());
    assert_eq!(b.cues[0].frame, s.cues[0].frame);
    // Every note is on its tick, and every clip on its frame.
    for (x, y) in s.tracks.iter().zip(&b.tracks) {
        for (c, d) in x.lane.clips.iter().zip(&y.lane.clips) {
            assert_eq!((c.start, c.len), (d.start, d.len), "{}", x.lane.name);
        }
        let notes = |t: &Track| t.sequence().map(|q| q.notes).unwrap_or_default();
        assert_eq!(notes(x), notes(y), "{}", x.lane.name);
    }
    let (a, c) = (
        heard(&s, dir.path(), "a.wav")?,
        heard(b, dir.path(), "b.wav")?,
    );
    assert_eq!(a.len(), c.len());
    let far = a.iter().zip(&c).map(|(a, b)| (a - b).abs());
    let far = far.fold(0., f32::max);
    assert!(far < 1e-5, "{far}");
    Ok(())
}

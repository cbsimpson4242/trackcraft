// SPDX-License-Identifier: GPL-3.0-or-later
use super::super::tempo::{parts, Meter, Point};
use super::super::*;
use super::{Step, MOST_CUTS};

const BEAT: u64 = 24_000;

fn clip(start: u64, len: u64) -> Clip {
    Clip {
        start,
        offset: 0,
        len,
        ..Clip::default()
    }
}
/// A track of notes with clips at some places.
fn keys(clips: &[(u64, u64)]) -> Result<Track> {
    let mut seq = Sequence::new(120, 4);
    seq.notes = (0..16)
        .map(|k| Note {
            tick: k * PPQ,
            key: 48 + k as u8,
            len: 240,
            velocity: 100,
            expression: Default::default(),
            ops: Default::default(),
        })
        .collect();
    let mut t = sequence_track("Keys".into(), seq, Voice::Saw, 0, &[])?;
    t.lane.clips = clips.iter().map(|c| clip(c.0, c.1)).collect();
    Ok(t)
}
fn song(tracks: Vec<Track>) -> Result<Session> {
    let mut s = Session {
        tracks,
        bpm: 120.into(),
        master: 1.,
        ..Session::default()
    };
    s.use_phrases_everywhere()?;
    Ok(s)
}
fn spans(s: &Session, i: usize) -> Vec<(u64, u64)> {
    let clips = &s.tracks[i].lane.clips;
    clips.iter().map(|c| (c.start, c.end())).collect()
}

#[test]
fn lines_of_every_step_lie_where_they_should() {
    let s = Session {
        bpm: 120.into(),
        ..Session::default()
    };
    // A sixteenth is 6,000 frames, and every step finds its nearest line.
    for (beats, at, want) in [
        (0.25, 8_000., 6_000),
        (0.25, 9_001., 12_000),
        (1. / 3., 7_000., 8_000),
        (0.375, 10_000., 9_000),
        // Five in the time of four sixteenths.
        (0.2, 5_000., 4_800),
        (0.8, 20_000., 19_200),
        (2., 30_000., 48_000),
    ] {
        assert_eq!(s.step_line(at, Step::Beats(beats)), want, "{beats} at {at}");
    }
    assert_eq!(s.step_line(50_000., Step::Bar), 96_000);
    assert_eq!(s.step_line(47_000., Step::Bar), 0);
    // Steps that do not fill the bar begin again with it: after 0, 1.5 and 3
    // beats comes the next bar.
    let lines = s.step_lines((0, 5 * BEAT + 1), Step::Beats(1.5));
    assert_eq!(lines, [36_000, 72_000, 96_000]);
    let lines = s.step_lines((1_000, 2 * 96_000), Step::Bar);
    assert_eq!(lines, [96_000]);
}

#[test]
fn lines_follow_a_ramp_and_a_change_of_meter() -> Result<()> {
    let mut s = Session {
        bpm: 120.into(),
        ..Session::default()
    };
    let at = |beat: f64, bpm: f64, ramp| Point {
        at: parts(beat),
        bpm: bpm.into(),
        ramp,
    };
    let meter = |beat: f64, over, under| Meter {
        at: parts(beat),
        over,
        under,
    };
    // Four beats at 120, a ramp to 60 over four more, and three-eight time
    // from there on.
    let points = [at(0., 120., false), at(4., 120., true), at(8., 60., false)];
    s.set_tempo_map(&points, &[meter(0., 4, 4), meter(8., 3, 8)])?;
    let map = s.sections();
    let place = |b: f64| tempo::frame(&map, b);
    for beat in [4.25, 5.5, 6.75, 7.25] {
        let line = place(beat);
        assert_eq!(s.step_line(line as f64 + 700., Step::Beats(0.25)), line);
    }
    // Bars are three quavers long now.
    let bars = s.step_lines((place(7.9), place(12.6)), Step::Bar);
    assert_eq!(bars, [place(8.), place(9.5), place(11.), place(12.5)]);
    // Quarter notes do not fill such a bar.
    let some = s.step_lines((place(8.) - 1, place(11.) + 1), Step::Beats(1.));
    assert_eq!(
        some,
        [place(8.), place(9.), place(9.5), place(10.5), place(11.)]
    );
    // As far beside the grid as before, counted in beats through the ramp.
    let from = place(4.) + 777;
    let beside = tempo::beat(&map, from as f64) - 4.;
    let to = s.step_from(from, place(6.1) as f64, Step::Beats(0.5));
    assert_eq!(to, tempo::frame(&map, 6. + beside));
    // Going back stops at the first whole step in the song.
    let first = s.step_from(from, 0., Step::Beats(1.));
    assert_eq!(first, tempo::frame(&map, beside));
    assert_eq!(s.step_from(from, from as f64 + 10., Step::Bar), from);
    Ok(())
}

#[test]
fn a_cut_goes_through_every_track_at_every_line() -> Result<()> {
    let mut s = song(vec![
        keys(&[(0, 4 * BEAT)])?,
        keys(&[(BEAT, BEAT), (2 * BEAT, 2 * BEAT)])?,
        keys(&[(0, 4 * BEAT)])?,
    ])?;
    let before = s.clone();
    let (parts, cut) = s.cut_tracks(&[0, 1], &[BEAT, 2 * BEAT, 3 * BEAT])?;
    // Nothing is cut where a clip begins, and the third track was not asked.
    assert_eq!(cut, 4);
    let beats = |a: u64, b: u64| (a * BEAT, b * BEAT);
    assert_eq!(
        spans(&s, 0),
        [beats(0, 1), beats(1, 2), beats(2, 3), beats(3, 4)]
    );
    assert_eq!(spans(&s, 1), [beats(1, 2), beats(2, 3), beats(3, 4)]);
    assert_eq!(s.tracks[2].lane, before.tracks[2].lane);
    // The clip that no line went through is not among the parts.
    assert_eq!(parts, [(0, 0), (0, 1), (0, 2), (0, 3), (1, 1), (1, 2)]);
    // What is heard stays: every note, at its place.
    for i in 0..2 {
        let notes = |s: &Session| {
            let all = s.tracks[i].notes_between((0, 10 * BEAT));
            all.iter()
                .map(|(_, x)| (x.start, x.note.key))
                .collect::<Vec<_>>()
        };
        assert_eq!(notes(&s), notes(&before));
    }
    let many = vec![1; MOST_CUTS + 1];
    assert!(s.cut_tracks(&[0], &many).is_err());
    Ok(())
}

#[test]
fn a_clip_under_another_is_not_cut_there() -> Result<()> {
    let mut s = song(vec![keys(&[(0, 4 * BEAT), (BEAT, BEAT)])?])?;
    // Clips of older projects sound together, and either is cut.
    assert_eq!(s.tracks[0].clip_inside(BEAT), Some(0));
    for c in &mut s.tracks[0].lane.clips {
        c.notes.as_mut().unwrap().over = false;
    }
    assert_eq!(s.tracks[0].clip_inside(BEAT / 2), Some(0));
    assert_eq!(s.tracks[0].clip_inside(BEAT), None);
    assert_eq!(s.tracks[0].clip_inside(BEAT + 5), Some(1));
    let (_, cut) = s.cut_tracks(&[0], &[BEAT + BEAT / 2])?;
    assert_eq!(cut, 1);
    assert!(spans(&s, 0).contains(&(0, 4 * BEAT)));
    Ok(())
}

fn sounds(s: &Session, i: usize) -> Vec<(f64, u8, u32)> {
    let all = s.tracks[i].notes_between((0, MAX_FRAMES));
    let beat = |x: u64| (x as f64 / BEAT as f64 * 1000.).round() / 1000.;
    let mut all: Vec<_> = all
        .iter()
        .map(|(_, x)| (beat(x.start), x.note.key, x.note.len))
        .collect();
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    all
}

#[test]
fn time_repeats_and_the_rest_moves_back() -> Result<()> {
    let mut s = song(vec![
        keys(&[(0, 4 * BEAT)])?,
        keys(&[(0, 2 * BEAT), (3 * BEAT, BEAT)])?,
    ])?;
    s.add_flag(3 * BEAT, "Later")?;
    let one = s.clone();
    let beats = |a: u64, b: u64| (a * BEAT, b * BEAT);
    // On one track only, so markers and the other track stay.
    s.repeat_range(beats(1, 2), 3, Some(&[0]))?;
    let keys: Vec<_> = sounds(&s, 0).iter().map(|n| (n.0, n.1)).collect();
    let want = [48, 49, 49, 49, 49, 50, 51];
    assert_eq!(keys, (0..).map(f64::from).zip(want).collect::<Vec<_>>());
    assert_eq!((spans(&s, 1), s.cues[0].frame), (spans(&one, 1), 3 * BEAT));
    // On all of them, with everything that follows.
    let mut s = one.clone();
    s.repeat_range(beats(1, 3), 2, None)?;
    assert_eq!(s.cues[0].frame, 7 * BEAT);
    assert_eq!(sounds(&s, 0).len(), 8);
    assert_eq!(spans(&s, 1).into_iter().max(), Some(beats(7, 8)));
    for times in [0, super::time::MOST_ROUNDS + 1] {
        assert!(s.clone().repeat_range(beats(1, 3), times, None).is_err());
    }
    assert!(s.clone().repeat_range((5, 5), 1, None).is_err());
    let far = s.clone().repeat_range((0, MAX_FRAMES / 4), 8, None);
    assert!(far.unwrap_err().to_string().contains("limit"));
    Ok(())
}

#[test]
fn time_turns_around_and_what_is_shared_stays() -> Result<()> {
    let go = |s: &mut Session, range, scope: Option<&[usize]>| -> Result<()> {
        let done = s.turned_range(range, scope, &Default::default())?;
        s.place_turned(done)
    };
    let beats = |a: u64, b: u64| (a * BEAT, b * BEAT);
    // Two clips of the same notes, one after the other, and one below them.
    let mut s = song(vec![keys(&[(0, 4 * BEAT)])?, keys(&[(0, 4 * BEAT)])?])?;
    s.duplicate_clips(&[(0, 0)], true)?;
    let one = s.clone();
    let linked = |s: &Session| {
        let c = &s.tracks[0].lane.clips;
        c[0].notes.as_ref().unwrap().phrase == c[c.len() - 1].notes.as_ref().unwrap().phrase
    };
    assert!(linked(&s));
    go(&mut s, beats(1, 4), Some(&[0]))?;
    // Half a beat long, so they begin half a beat later when they run back.
    let keys: Vec<_> = sounds(&s, 0).iter().map(|n| (n.0, n.1)).collect();
    let want = [
        (0., 48),
        (1.5, 51),
        (2.5, 50),
        (3.5, 49),
        (4., 48),
        (5., 49),
        (6., 50),
        (7., 51),
    ];
    assert_eq!(keys, want);
    assert_eq!(s.tracks[1].lane, one.tracks[1].lane);
    // Twice is as it was.
    go(&mut s, beats(1, 4), Some(&[0]))?;
    assert_eq!(sounds(&s, 0), sounds(&one, 0));
    // Clips change places, and a loop is turned with every round it shows.
    let mut s = one.clone();
    s.delete_clips(&[(0, 1)])?;
    s.crop_clips(&[(0, 0)], Some(beats(0, 2)))?;
    s.loop_clips(&[(0, 0)], super::super::clips::Looping::Shown)?;
    s.resize_clips(&[(0, 0)], false, BEAT as i64)?;
    let keys = |s: &Session| -> Vec<_> { sounds(s, 0).iter().map(|n| (n.0, n.1)).collect() };
    assert_eq!(keys(&s), [(0., 48), (1., 49), (2., 48)]);
    go(&mut s, beats(0, 4), None)?;
    assert_eq!(keys(&s), [(1.5, 48), (2.5, 49), (3.5, 48)]);
    assert_eq!(spans(&s, 0), [beats(1, 4)]);
    // Nothing there, and a track that has changed since.
    assert!(s
        .turned_range(beats(40, 44), None, &Default::default())
        .is_err());
    let done = s.turned_range(beats(0, 4), Some(&[1]), &Default::default())?;
    s.delete_clips(&[(1, 0)])?;
    assert!(s.place_turned(done).is_err());
    Ok(())
}

#[test]
fn time_turns_around_by_beats_in_a_ramp() -> Result<()> {
    let mut s = song(vec![keys(&[(0, 4 * BEAT)])?])?;
    let at = |beat: f64, bpm: f64, ramp| Point {
        at: parts(beat),
        bpm: bpm.into(),
        ramp,
    };
    let four = Meter {
        at: parts(0.),
        over: 4,
        under: 4,
    };
    s.retime(&[at(0., 120., true), at(4., 60., false)], &[four])?;
    let map = s.sections();
    let place = |b: f64| tempo::frame(&map, b);
    let done = s.turned_range((0, place(4.)), None, &Default::default())?;
    s.place_turned(done)?;
    let all = s.tracks[0].notes_between((0, MAX_FRAMES));
    let mut all: Vec<_> = all.iter().map(|(_, x)| (x.start, x.note.key)).collect();
    all.sort_unstable();
    for ((at, key), (beat, want)) in all.iter().zip([(0.5, 51), (1.5, 50), (2.5, 49), (3.5, 48)]) {
        assert!(at.abs_diff(place(beat)) <= 2, "{key} at {at}");
        assert_eq!(*key, want);
    }
    assert_eq!(all.len(), 4);
    Ok(())
}

#[test]
fn a_folder_is_seen_as_blocks_of_its_clips() -> Result<()> {
    use super::super::folders::Place;
    use super::groups::covered;
    assert_eq!(
        covered([(4, 6), (0, 2), (1, 3), (3, 4)]),
        [(0, 3), (3, 4), (4, 6)]
    );
    assert!(covered([(2, 2)]).is_empty());
    let mut s = song(vec![
        keys(&[(0, 100)])?,
        keys(&[(0, 100), (300, 100)])?,
        keys(&[(50, 100), (500, 100)])?,
    ])?;
    let all = |folder| Place { folder, index: 1 };
    let outer = s.add_folder("Outer", all(0))?;
    let inner = s.add_folder("Inner", all(outer))?;
    s.move_tracks(&[1], all(outer))?;
    let at = |folder| Place { folder, index: 2 };
    s.move_tracks(&[2], at(inner))?;
    let spans = |s: &Session, id| s.folder_blocks(id);
    assert_eq!(spans(&s, outer), [(0, 150), (300, 400), (500, 600)]);
    assert_eq!(spans(&s, inner), [(50, 150), (500, 600)]);
    let own = s.folder_tracks(inner).start;
    assert_eq!(s.folder_clips(inner, (0, 150)), [(own, 0)]);
    assert_eq!(s.folder_clips(outer, (0, 150)).len(), 2);
    // An empty folder has none.
    let bare = s.add_folder("Bare", all(0))?;
    assert!(s.folder_blocks(bare).is_empty());
    Ok(())
}

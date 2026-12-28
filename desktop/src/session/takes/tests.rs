// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::audio;

const L: u64 = 48_000;

/// A track whose audio is one level throughout.
fn level(frames: u64, x: f32) -> Track {
    create("Level".into(), |w| {
        (0..frames * 2).try_for_each(|_| Ok(w.write_sample(x)?))
    })
    .unwrap()
}
fn empty() -> Session {
    let mut t = level(1, 0.);
    t.lane.clips = vec![Clip::blank()];
    t.lane.volume = 1.;
    Session {
        tracks: vec![t],
        master: 1.,
        ..Session::default()
    }
}
/// Record a level over some time, as the recorder does.
fn record(s: &mut Session, start: u64, len: u64, x: f32) -> Vec<usize> {
    let from = s.tracks[0]
        .append_audio(len, |_, out| {
            out.fill(x);
            Ok(())
        })
        .unwrap();
    let take = Take {
        from: Some(from),
        file: "take.wav".into(),
        ..Take::default()
    };
    let pass = Pass {
        start,
        len,
        take,
        over: false,
    };
    s.lay_passes(0, &[pass]).unwrap()
}
/// What the first track's clips play, one channel, by timeline frame.
fn heard(s: &Session) -> Vec<f32> {
    let t = &s.tracks[0];
    let mut out = vec![0f32; s.end() as usize * 2];
    let mut media = t.media.reader().unwrap();
    for c in t.lane.clips.iter().filter(|c| !c.silent) {
        let part = &mut out[c.start as usize * 2..c.end() as usize * 2];
        let mut scratch = vec![0.; part.len()];
        c.mix(&mut media, c.offset, part, &mut scratch).unwrap();
    }
    out.chunks_exact(2).map(|f| f[0]).collect()
}
fn takes(s: &Session, j: usize) -> &Takes {
    s.takes(0, Place::Clip(j)).unwrap()
}

#[test]
fn every_pass_over_a_stretch_is_a_take_of_one_clip() -> Result<()> {
    let mut s = empty();
    assert_eq!(record(&mut s, L, L, 0.1), [0]);
    assert_eq!(s.tracks[0].lane.clips.len(), 1);
    assert_eq!(takes(&s, 0).takes.len(), 1);
    record(&mut s, L, L, 0.2);
    record(&mut s, L, L, 0.3);
    let c = &s.tracks[0].lane.clips[..];
    assert_eq!((c.len(), c[0].start, c[0].len), (1, L, L));
    let t = takes(&s, 0);
    let names: Vec<_> = t.takes.iter().map(|t| &t.name[..]).collect();
    assert_eq!(names, ["Take 1", "Take 2", "Take 3"]);
    assert_eq!(t.whole(), Some(2));
    let x = heard(&s);
    assert!(x[..L as usize].iter().all(|x| *x == 0.));
    assert!(x[L as usize..].iter().all(|x| *x == 0.3));
    // Nothing but the takes themselves is in the project.
    assert_eq!(s.tracks[0].media.frames, 1 + 3 * L);
    Ok(())
}

/// Gains of the event that comes and the one that goes.
fn join(i: u64, len: u64) -> (f32, f32) {
    let x = i as f32 / (len - 1) as f32;
    (level::Fade::Power.at(x), level::Fade::Power.at(1. - x))
}
#[test]
fn a_comp_joins_takes_with_equal_power_and_stays_in_its_place() -> Result<()> {
    let mut s = empty();
    record(&mut s, 0, L, 0.1);
    record(&mut s, 0, L, 0.2);
    let p = Place::Clip(0);
    let swipe = |s: &mut Session, a: u64, b: u64, k: usize| {
        s.edit_takes(0, p, |t| {
            t.choose(a, b, Some(k))?;
            Ok(vec![(a, b)])
        })
    };
    swipe(&mut s, 10_000, 20_000, 0)?;
    let t = takes(&s, 0);
    assert_eq!(t.comp.len(), 3);
    // Its regions are events that play the takes, so nothing is written.
    let size = s.tracks[0].media.frames;
    assert_eq!(size, 1 + 2 * L);
    let c = &s.tracks[0].lane.clips[0];
    let from: Vec<_> = c.events().unwrap().iter().map(|e| e.offset).collect();
    assert_eq!(from, [1 + L, 1 + 9_760, 1 + L + 19_760]);
    let x = heard(&s);
    for (i, x) in x.iter().enumerate() {
        let i = i as i64;
        let near = |mid: i64| (i - mid + 240).clamp(-1, 480);
        let want = match (near(10_000), near(20_000)) {
            (k @ 0..480, _) => {
                let (up, down) = join(k as u64, 480);
                assert!((up * up + down * down - 1.).abs() < 1e-6);
                0.2 * down + 0.1 * up
            }
            (_, k @ 0..480) => {
                let (up, down) = join(k as u64, 480);
                0.1 * down + 0.2 * up
            }
            (480, -1) => 0.1,
            _ => 0.2,
        };
        assert!((x - want).abs() < 1e-6, "{i}: {x} for {want}");
    }
    // Another edit takes no more room, and earlier states are untouched.
    let before = s.clone();
    let was = heard(&s);
    swipe(&mut s, 30_000, 35_000, 0)?;
    s.edit_takes(0, p, |t| {
        t.fade = 0;
        Ok(vec![])
    })?;
    assert_eq!(s.tracks[0].media.frames, size);
    let x = heard(&s);
    assert_eq!((x[29_999], x[30_000], x[34_999]), (0.2, 0.1, 0.1));
    assert_eq!(heard(&before), was);
    // A boundary moves, and a region goes to another take.
    s.edit_takes(0, p, |t| Ok(vec![t.shift(1, 12_000)?]))?;
    let x = heard(&s);
    assert_eq!((x[11_999], x[12_000]), (0.2, 0.1));
    // One take throughout needs no copy any more.
    swipe(&mut s, 0, L, 1)?;
    assert_eq!(s.tracks[0].media.frames, 1 + 2 * L);
    assert_eq!(takes(&s, 0).comp.len(), 1);
    assert!(heard(&s).iter().all(|x| *x == 0.2));
    Ok(())
}

#[test]
fn a_recording_grows_its_clip_and_leaves_its_neighbours_their_part() -> Result<()> {
    let mut s = empty();
    record(&mut s, 10_000, 10_000, 0.1);
    s.tracks[0].lane.clips[0].fade_in = Some((1, 2_001));
    record(&mut s, 5_000, 20_000, 0.2);
    let c = &s.tracks[0].lane.clips;
    assert_eq!((c.len(), c[0].start, c[0].len), (1, 5_000, 20_000));
    assert_eq!(c[0].fade_in, None);
    let t = takes(&s, 0);
    assert_eq!((t.takes[0].start, t.takes[1].start), (5_000, 0));
    // The old take lies where it was played.
    s.edit_takes(0, Place::Clip(0), |t| {
        t.fade = 0;
        t.choose(0, t.len, Some(0))?;
        Ok(vec![])
    })?;
    let x = heard(&s);
    assert_eq!(
        (x[9_999], x[10_000], x[19_999], x[20_000]),
        (0., 0.1, 0.1, 0.)
    );
    // Over two clips, each gets what was recorded on its own time.
    record(&mut s, 40_000, 10_000, 0.4);
    let hit = record(&mut s, 20_000, 40_000, 0.5);
    assert_eq!(hit, [0, 1]);
    let c = &s.tracks[0].lane.clips;
    assert_eq!((c[0].start, c[0].end()), (5_000, 40_000));
    assert_eq!((c[1].start, c[1].end()), (40_000, 60_000));
    let x = heard(&s);
    assert!(x[20_000..60_000].iter().all(|x| *x == 0.5));
    assert_eq!((x[10_000], x[19_999]), (0.1, 0.1));
    // Halves of a clip share the takes, and each has a comp of its own.
    record(&mut s, 100_000, L, 0.1);
    record(&mut s, 100_000, L, 0.2);
    let at = |t: &mut Takes, k| {
        t.fade = 0;
        t.choose(1_000, 2_000, Some(k))?;
        Ok(vec![(1_000, 2_000)])
    };
    s.edit_takes(0, Place::Clip(2), |t| at(t, 0))?;
    assert!(s.tracks[0].split(2, 120_000));
    s.edit_takes(0, Place::Clip(3), |t| {
        t.choose(30_000, 31_000, Some(0))?;
        Ok(vec![])
    })?;
    s.edit_takes(0, Place::Clip(2), |t| at(t, 1))?;
    let x = heard(&s);
    assert_eq!((x[101_500], x[130_500], x[131_500]), (0.2, 0.1, 0.2));
    Ok(())
}

#[test]
fn takes_go_when_they_are_removed_and_stay_when_written_out() -> Result<()> {
    let mut s = empty();
    for x in [0.1, 0.2, 0.3] {
        record(&mut s, 0, L, x);
    }
    let p = Place::Clip(0);
    s.edit_takes(0, p, |t| {
        t.fade = 0;
        t.choose(0, 1_000, Some(0))?;
        Ok(vec![])
    })?;
    let was = heard(&s);
    let mut flat = s.clone();
    flat.flatten_takes(0, p)?;
    assert_eq!(heard(&flat), was);
    // The events stay, and the takes are gone with what nobody chose.
    assert!(flat.takes(0, p).is_err() && flat.flatten_takes(0, p).is_err());
    let events = flat.tracks[0].lane.clips[0].events().unwrap();
    assert!(events.len() == 2 && events.iter().all(|e| e.tag.as_ref().unwrap().take.is_none()));
    assert_eq!(flat.tracks[0].media.frames, s.tracks[0].media.frames - L);
    // Takes that an older version kept below a written comp come back when
    // that is edited.
    let mut flat = s.clone();
    let c = &mut flat.tracks[0].lane.clips[0];
    c.takes.as_mut().unwrap().flat = true;
    assert!(flat.flatten_takes(0, p).is_err());
    flat.edit_takes(0, p, |t| {
        t.choose(2_000, 3_000, Some(1))?;
        Ok(vec![])
    })?;
    assert_eq!(takes(&flat, 0).takes.len(), 4);
    let x = heard(&flat);
    assert_eq!((x[500], x[2_500], x[4_000]), (0.1, 0.2, 0.3));
    flat.drop_takes(0, p)?;
    assert_eq!(heard(&flat), x);
    assert!(flat.takes(0, p).is_err());
    // Without the middle take its audio is gone, and the rest is as it was.
    let size = s.tracks[0].media.frames;
    s.remove_take(0, p, 1)?;
    assert_eq!(heard(&s), was);
    assert_eq!(s.tracks[0].media.frames, size - L);
    // The one that sounds gives way to the take below.
    s.remove_take(0, p, 1)?;
    assert!(heard(&s).iter().all(|x| *x == 0.1));
    assert_eq!(s.tracks[0].media.frames, 1 + L);
    assert!(s.remove_take(0, p, 0).is_err());
    Ok(())
}

#[test]
fn a_comp_and_its_events_are_the_same_thing() -> Result<()> {
    use crate::session::events::{Cross, Op};
    let none = Progress::default();
    let mut s = empty();
    for x in [0.1, 0.2, 0.3] {
        record(&mut s, 0, L, x);
    }
    let p = Place::Clip(0);
    let swipe = |s: &mut Session, a: u64, b: u64, k: usize| {
        s.edit_takes(0, p, |t| {
            t.choose(a, b, Some(k))?;
            Ok(vec![(a, b)])
        })
        .unwrap()
    };
    let regions = |s: &Session| takes(s, 0).regions().collect::<Vec<_>>();
    let events = |s: &Session| s.tracks[0].lane.clips[0].events().unwrap().to_vec();
    swipe(&mut s, 10_000, 20_000, 0);
    // What is done to an event stays when the comp changes elsewhere, and goes
    // along when its own region does.
    s.edit_events(0, p, &[1], &Op::Gain(0.5), &none)?;
    s.edit_events(0, p, &[1], &Op::Name("Best".into()), &none)?;
    assert_eq!(regions(&s).len(), 3);
    let before = events(&s);
    swipe(&mut s, 30_000, 35_000, 1);
    assert_eq!(events(&s)[..2], before[..2]);
    s.edit_takes(0, p, |t| Ok(vec![t.shift(2, 25_000)?]))?;
    let e = &events(&s)[1];
    assert_eq!((e.level.gain, &e.tag.as_ref().unwrap().name[..]), (0.5, "Best"));
    assert_eq!((e.start - takes(&s, 0).at, e.len), (9_760, 15_480));
    assert_eq!(heard(&s)[22_000], 0.05);
    // Its pitch does as well, over more of the take.
    s.edit_events(0, p, &[1], &Op::Warp(vec![elastic::Edit::Pitch(300)]), &none)?;
    let size = s.tracks[0].media.frames;
    s.edit_takes(0, p, |t| Ok(vec![t.shift(2, 28_000)?]))?;
    let e = &events(&s)[1];
    assert_eq!((e.elastic.as_ref().unwrap().cents(), e.len), (300, 18_480));
    assert_eq!(s.tracks[0].media.frames, size + 3_000);
    assert_eq!(e.offset + e.len, s.tracks[0].media.frames);
    // Events that are cut, moved or removed change the regions.
    let at = takes(&s, 0).at;
    s.edit_events(0, p, &[0], &Op::Split(vec![at + 5_000], None), &none)?;
    assert_eq!(regions(&s)[..2], [(0, 5_000, Some(2)), (5_000, 10_000, Some(2))]);
    let mut gone = s.clone();
    gone.edit_events(0, p, &[0], &Op::Delete { close: false }, &none)?;
    assert_eq!(regions(&gone)[0], (0, 5_000, None));
    assert_eq!(regions(&gone)[1..], regions(&s)[1..]);
    // Choosing something for a gap leaves everything else as it was.
    let was = events(&gone);
    swipe(&mut gone, 0, 5_000, 1);
    assert_eq!(events(&gone)[2..], was[1..]);
    assert_eq!(heard(&gone)[1_000], 0.2);
    let split = Op::Split(vec![at + 2_000], Some(Cross::default()));
    s.edit_events(0, p, &[0], &split, &none)?;
    assert_eq!(regions(&s)[..2], [(0, 2_000, Some(2)), (2_000, 5_000, Some(2))]);
    // Saved and opened, it is the same, and linked copies share all of it.
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("a.tcs");
    s.save(&path, false)?;
    assert_eq!(Session::open(&path)?.tracks[0].lane, s.tracks[0].lane);
    s.duplicate_clips(&[(0, 0)], true)?;
    swipe(&mut s, 40_000, 41_000, 0);
    let c = &s.tracks[0].lane.clips;
    assert_eq!((c[0].events(), &c[0].takes), (c[1].events(), &c[1].takes));
    // The others give way when a take is removed.
    s.remove_take(0, p, 2)?;
    assert!(events(&s).iter().all(|e| e.tag.as_ref().unwrap().take < Some(2)));
    assert_eq!(heard(&s)[1_000], 0.2);
    Ok(())
}

#[test]
fn recording_over_events_keeps_them_beside_the_new_take() -> Result<()> {
    use crate::session::events::Op;
    let mut s = empty();
    record(&mut s, 0, L, 0.1);
    let p = Place::Clip(0);
    s.drop_takes(0, p)?;
    let at = s.tracks[0].lane.clips[0].opened().offset;
    let none = Progress::default();
    s.edit_events(0, p, &[0], &Op::Split(vec![at + 10_000, at + 30_000], None), &none)?;
    s.edit_events(0, p, &[1], &Op::Gain(3.), &none)?;
    s.loop_clips(&[(0, 0)], clips::Looping::Shown)?;
    s.resize_clips(&[(0, 0)], false, L as i64)?;
    let was = heard(&s);
    // The repeat was written out, and only the new part sounds different.
    record(&mut s, 60_000, 4_000, 0.5);
    let x = heard(&s);
    for (i, (x, was)) in x.iter().zip(&was).enumerate() {
        match i {
            60_240..63_760 => assert_eq!(*x, 0.5),
            59_760..64_240 => {}
            _ => assert_eq!(x, was, "{i}"),
        }
    }
    let t = takes(&s, 0);
    assert_eq!((t.takes.len(), t.regions().count()), (2, 3));
    // What was there before is a take as well.
    s.edit_takes(0, p, |t| {
        t.fade = 0;
        t.choose(0, t.len, Some(0))?;
        Ok(vec![])
    })?;
    let back = heard(&s);
    assert!(back.iter().zip(&was).all(|(a, b)| (a - b).abs() < 1e-6));
    // A pass that starts long before the clip goes in as well.
    record(&mut s, 200_000, 1_000, 0.2);
    record(&mut s, 150_000, 60_000, 0.3);
    s.edit_takes(0, Place::Clip(1), |t| {
        t.choose(50_200, 50_800, Some(0))?;
        Ok(vec![])
    })?;
    record(&mut s, 140_000, 12_000, 0.4);
    let x = heard(&s);
    assert_eq!((x[141_000], x[200_500], x[205_000]), (0.4, 0.2, 0.3));
    Ok(())
}

#[test]
fn stretching_a_comp_keeps_its_takes_for_later() -> Result<()> {
    let mut s = empty();
    record(&mut s, 0, L, 0.1);
    record(&mut s, 0, L, 0.2);
    s.edit_takes(0, Place::Clip(0), |t| {
        t.choose(0, 5_000, Some(0))?;
        Ok(vec![])
    })?;
    let was = heard(&s);
    s.elastic(0, 0, elastic::Edit::Length(L * 2))?;
    assert!(s.takes(0, Place::Clip(0)).is_err());
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("a.tcs");
    s.save(&path, false)?;
    let mut s = Session::open(&path)?;
    s.elastic(0, 0, elastic::Edit::Reset)?;
    assert_eq!(heard(&s), was);
    assert_eq!(takes(&s, 0).takes.len(), 2);
    // Recorded over while it is stretched, it is a take as it sounds.
    s.elastic(0, 0, elastic::Edit::Length(L * 2))?;
    let long = heard(&s);
    record(&mut s, 90_000, 6_000, 0.5);
    let x = heard(&s);
    assert_eq!(x[..80_000], long[..80_000]);
    assert!(x[90_300..96_000].iter().all(|x| *x == 0.5));
    Ok(())
}

fn sample(s: &Session) -> Vec<f32> {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("x.wav");
    audio::export(s, &p).unwrap();
    let mut r = WavReader::open(p).unwrap();
    r.samples::<f32>().map(|x| x.unwrap()).step_by(2).collect()
}
fn comped() -> Session {
    let mut s = empty();
    record(&mut s, 4_000, L, 0.1);
    record(&mut s, 4_000, L, 0.2);
    record(&mut s, 4_000, L, 0.3);
    s.edit_takes(0, Place::Clip(0), |t| {
        t.choose(9_000, 18_000, Some(1))?;
        Ok(vec![])
    })
    .unwrap();
    let c = s.tracks[0].lane.clips[0].clone();
    s.put_slot(0, 2, Some(c)).unwrap();
    s
}

#[test]
fn takes_are_saved_exported_and_taken_to_other_projects() -> Result<()> {
    let s = comped();
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("a.tcs");
    s.save(&path, false)?;
    let back = Session::open(&path)?;
    assert_eq!(back.tracks[0].lane, s.tracks[0].lane);
    assert_eq!(heard(&back), heard(&s));
    // An export plays the comp.
    let x = sample(&s);
    let y = heard(&s);
    assert!(x.iter().zip(&y).all(|(a, b)| (a - b).abs() < 1e-5));
    // Another project gets every take with its audio.
    let lifted = s.lift_clips(&[(0, 0)])?;
    let mut other = Session {
        tracks: vec![level(30_000, 0.05)],
        ..Session::default()
    };
    let at = other.drop_clips(&lifted, 40_000, 0)?;
    drop(s);
    assert_eq!(at, [(0, 1)]);
    let p = Place::Clip(1);
    let y = heard(&other);
    assert_eq!((y[40_100], y[52_000], y[70_000]), (0.3, 0.2, 0.3));
    other.edit_takes(0, p, |t| {
        t.fade = 0;
        t.choose(0, t.len, Some(0))?;
        Ok(vec![])
    })?;
    assert!(heard(&other)[40_000..].iter().all(|x| *x == 0.1));
    // Back on its own track nothing is copied.
    let mut same = back.clone();
    let lifted = back.lift_clips(&[(0, 0)])?;
    same.drop_clips(&lifted, 200_000, 0)?;
    assert_eq!(same.tracks[0].media.frames, back.tracks[0].media.frames);
    assert_eq!(same.takes(0, Place::Clip(1))?.takes.len(), 3);
    Ok(())
}

#[test]
fn takes_survive_the_ways_out_and_back_in() -> Result<()> {
    use interchange::{open, write_dawproject, write_folder, Fate, Report};
    let mut s = comped();
    s.tracks[0].lane.record.input = Input::Mono(3);
    s.tracks[0].lane.record.monitor = Monitor::On;
    s.tracks.push(keys());
    s.lay_passes(1, &[struck(0, 96_000, &[(0, 60)], false)])?;
    let dir = tempfile::tempdir()?;
    let mut report = Report::default();
    let path = dir.path().join("a.dawproject");
    write_dawproject(&s, "A", &path, &Progress::default(), &mut report)?;
    let said = report
        .0
        .iter()
        .any(|l| l.0 == Fate::Approximated && l.1.contains("takes"));
    assert!(said, "{report}");
    let folder = dir.path().join("folder");
    write_folder(&s, "A", &folder, &Progress::default())?;
    for path in [path, folder] {
        let back = open(&path, &Progress::default())?;
        for i in 0..2 {
            let (a, b) = (&back.session.tracks[i].lane, &s.tracks[i].lane);
            assert_eq!(a.record, b.record);
            assert_eq!(a.clips, b.clips, "{}", path.display());
            assert_eq!(a.slot(2), b.slot(2));
        }
        assert_eq!(heard(&back.session), heard(&s));
        let mut s = back.session;
        s.edit_takes(0, Place::Slot(2), |t| {
            t.choose(0, t.len, Some(0))?;
            Ok(vec![])
        })?;
    }
    Ok(())
}

// --------------------------------------------------------------------- notes

fn keys() -> Track {
    let mut t = sequence_track("Keys".into(), Sequence::new(120, 1), Voice::Saw, 0, &[]).unwrap();
    t.lane.clips = vec![Clip::blank()];
    t
}
/// A pass with notes a sixteenth long, by the step they are struck on.
fn struck(start: u64, len: u64, notes: &[(u32, u8)], over: bool) -> Pass {
    let note = |&(step, key): &(u32, u8)| Note {
        tick: step * STEP,
        key,
        len: STEP,
        velocity: 90,
        expression: Default::default(),
        ops: Default::default(),
    };
    Pass {
        start,
        len,
        take: Take {
            notes: notes.iter().map(note).collect(),
            ..Take::default()
        },
        over,
    }
}
/// Keys by the frame where a clip strikes them on the timeline.
fn played(s: &Session, track: usize) -> Vec<(u64, u8)> {
    let t = &s.tracks[track];
    let seq = t.sequence().unwrap();
    let mut out = vec![];
    for c in &t.lane.clips {
        for n in &seq.notes {
            let at = seq.frame(n.tick, t.lane.swing);
            if (c.offset..c.offset + c.len).contains(&at) {
                out.push((c.start + at - c.offset, n.key));
            }
        }
    }
    out.sort_unstable();
    out
}

#[test]
fn takes_of_notes_are_comped_like_audio() -> Result<()> {
    let mut s = Session {
        tracks: vec![keys()],
        ..Session::default()
    };
    let p = Place::Clip(0);
    // Half a bar into bar two. The clip begins on the bar and fills it.
    s.lay_passes(0, &[struck(144_000, 40_000, &[(0, 60), (4, 62)], false)])?;
    let c = &s.tracks[0].lane.clips[0];
    assert_eq!((c.start, c.len), (96_000, 96_000));
    assert_eq!(played(&s, 0), [(144_000, 60), (168_000, 62)]);
    s.lay_passes(
        0,
        &[struck(96_000, 96_000, &[(0, 50), (8, 51), (12, 52)], false)],
    )?;
    assert_eq!(s.tracks[0].lane.clips.len(), 1);
    assert_eq!(played(&s, 0), [(96_000, 50), (144_000, 51), (168_000, 52)]);
    s.edit_takes(0, p, |t| {
        t.choose(48_000, 60_000, Some(0))?;
        Ok(vec![(48_000, 60_000)])
    })?;
    assert_eq!(played(&s, 0), [(96_000, 50), (144_000, 60), (168_000, 52)]);
    // What was edited in the piano roll stays, except where another take comes.
    let mut seq = s.tracks[0].sequence()?;
    let base = seq.tick_at(s.tracks[0].lane.clips[0].offset, 0).round() as u32;
    seq.toggle(base + STEP * 2, 70, STEP, 100)?;
    s.resequence(0, seq, Voice::Saw, 0)?;
    s.edit_takes(0, p, |t| {
        t.choose(72_000, 96_000, Some(0))?;
        Ok(vec![(72_000, 96_000)])
    })?;
    assert_eq!(
        played(&s, 0),
        [(96_000, 50), (108_000, 70), (144_000, 60), (168_000, 62)]
    );
    // An overdub adds to what is there, as another take.
    s.lay_passes(0, &[struck(108_000, 12_000, &[(0, 80), (1, 81)], true)])?;
    assert_eq!(
        played(&s, 0),
        [
            (96_000, 50),
            (108_000, 70),
            (108_000, 80),
            (114_000, 81),
            (144_000, 60),
            (168_000, 62)
        ]
    );
    assert_eq!(s.takes(0, p)?.takes.len(), 3);
    // Recorded on past its end and before its start, the clip grows.
    s.lay_passes(0, &[struck(84_000, 24_000, &[(0, 90)], false)])?;
    s.lay_passes(0, &[struck(180_000, 60_000, &[(4, 91)], false)])?;
    let c = &s.tracks[0].lane.clips;
    assert_eq!((c.len(), c[0].start, c[0].end()), (1, 84_000, 240_000));
    let now = played(&s, 0);
    assert_eq!((now[0], now[1]), ((84_000, 90), (108_000, 70)));
    assert_eq!(now.last(), Some(&(204_000, 91)));
    // The bars it had are used again. It has not left copies behind.
    assert!(
        s.tracks[0].sequence()?.bars <= 5,
        "{}",
        s.tracks[0].sequence()?.bars
    );
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("a.tcs");
    s.save(&path, false)?;
    let back = Session::open(&path)?;
    assert_eq!(back.tracks[0].lane, s.tracks[0].lane);
    Ok(())
}

#[test]
fn swing_moves_recorded_notes_in_every_comp_alike() -> Result<()> {
    let mut t = keys();
    t.lane.swing = 40;
    let mut s = Session {
        tracks: vec![t],
        ..Session::default()
    };
    // A clip that was cut off in the middle of a pair of sixteenths.
    let notes = [(0, 60), (1, 61), (2, 62), (3, 63)];
    s.lay_passes(0, &[struck(0, 96_000, &notes, false)])?;
    let late = played(&s, 0);
    assert_eq!(late, [(0, 60), (8_400, 61), (12_000, 62), (20_400, 63)]);
    s.lay_passes(0, &[struck(0, 192_000, &notes, false)])?;
    assert_eq!(played(&s, 0), late);
    Ok(())
}

#[test]
fn notes_are_carried_to_a_track_of_another_tempo() -> Result<()> {
    let mut s = Session {
        tracks: vec![keys()],
        ..Session::default()
    };
    s.lay_passes(0, &[struck(0, 96_000, &[(0, 60), (8, 61)], false)])?;
    s.lay_passes(0, &[struck(0, 96_000, &[(4, 70)], false)])?;
    let lifted = s.lift_clips(&[(0, 0)])?;
    let mut slow = keys();
    slow.lane.sequence.as_mut().unwrap().bpm = 60.into();
    let slow = sequence_track("Slow".into(), slow.sequence()?, Voice::Saw, 0, &[])?;
    let mut o = Session {
        tracks: vec![slow],
        bpm: 60.into(),
        ..Session::default()
    };
    let at = o.drop_clips(&lifted, 192_000, 0)?;
    let p = Place::Clip(at[0].1);
    assert_eq!(o.tracks[0].lane.clips[at[0].1].len, 192_000);
    assert_eq!(played(&o, 0).last(), Some(&(240_000, 70)));
    o.edit_takes(0, p, |t| {
        t.choose(0, t.len, Some(0))?;
        Ok(vec![(0, t.len)])
    })?;
    assert_eq!(played(&o, 0)[..], [(192_000, 60), (288_000, 61)]);
    Ok(())
}

#[test]
fn slots_keep_takes_too() -> Result<()> {
    let mut s = empty();
    let from = s.tracks[0].append_audio(3 * L, |at, out| {
        for (i, f) in out.chunks_exact_mut(2).enumerate() {
            f.fill([0.1, 0.2, 0.3][((at + i as u64) / L) as usize]);
        }
        Ok(())
    })?;
    let pass = |k: u64| Pass {
        start: 0,
        len: L,
        take: Take {
            from: Some(from + k * L),
            file: "a.wav".into(),
            ..Take::default()
        },
        over: false,
    };
    s.lay_in_slot(0, 4, &[pass(0)], true)?;
    s.lay_in_slot(0, 4, &[pass(1), pass(2)], false)?;
    let p = Place::Slot(4);
    assert_eq!(s.takes(0, p)?.takes.len(), 3);
    s.edit_takes(0, p, |t| {
        t.fade = 0;
        t.choose(0, 1_000, Some(0))?;
        Ok(vec![])
    })?;
    let c = s.tracks[0].lane.slot(4).unwrap();
    let mut media = s.tracks[0].media.reader()?;
    let mut x = vec![0.; c.len as usize * 2];
    let mut scratch = x.clone();
    c.mix(&mut media, c.offset, &mut x, &mut scratch)?;
    assert_eq!((x[0], x[2_000], x[90_000]), (0.1, 0.3, 0.3));
    // Notes last exactly as long as they were recorded.
    s.tracks.push(keys());
    s.lay_in_slot(1, 0, &[struck(0, 90_000, &[(0, 60)], false)], true)?;
    s.lay_in_slot(1, 0, &[struck(0, 90_000, &[(4, 61)], true)], true)?;
    let c = s.tracks[1].lane.slot(0).unwrap();
    assert_eq!(
        (c.len, s.takes(1, Place::Slot(0))?.takes.len()),
        (90_000, 2)
    );
    let seq = s.tracks[1].sequence()?;
    let base = seq.tick_at(c.offset, 0).round() as u32;
    let at: Vec<_> = seq.notes.iter().map(|n| (n.tick - base, n.key)).collect();
    assert_eq!(at, [(0, 60), (480, 61)]);
    Ok(())
}

#[test]
fn takes_split_at_bars_and_onsets() -> Result<()> {
    let mut s = empty();
    record(&mut s, 48_000, 200_000, 0.1);
    let p = Place::Clip(0);
    let none = Progress::default();
    let bars = s.comp_cuts(0, p, None, Cut::Grid(0.), &none)?;
    assert_eq!(bars, [48_000, 144_000]);
    let beats = s.comp_cuts(0, p, None, Cut::Grid(1.), &none)?;
    assert_eq!(beats.len(), 8);
    s.edit_takes(0, p, |t| {
        assert_eq!(t.cut(bars), 2);
        Ok(vec![])
    })?;
    let t = takes(&s, 0);
    assert_eq!((t.comp.len(), t.whole()), (3, Some(0)));
    // Bursts of sound are found in the take that is asked about.
    let from = s.tracks[0].append_audio(200_000, |at, out| {
        for (i, f) in out.chunks_exact_mut(2).enumerate() {
            let at = (at + i as u64) % 40_000;
            let x = (at as f32 * 0.2).sin() * 0.5 * (-(at as f32) / 3_000.).exp();
            f.fill(x);
        }
        Ok(())
    })?;
    let take = Take {
        from: Some(from),
        ..Take::default()
    };
    let pass = Pass {
        start: 48_000,
        len: 200_000,
        take,
        over: false,
    };
    s.lay_passes(0, &[pass])?;
    let found = s.comp_cuts(0, p, Some(1), Cut::Onsets, &none)?;
    for k in 1..5u64 {
        assert!(
            found.iter().any(|f| f.abs_diff(k * 40_000) < 1_000),
            "{found:?}"
        );
    }
    Ok(())
}

#[test]
fn a_project_without_takes_is_stored_as_before() -> Result<()> {
    let mut s = empty();
    s.tracks.push(keys());
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("a.tcs");
    s.save(&path, false)?;
    let bytes = std::fs::read(&path)?;
    let text = String::from_utf8_lossy(&bytes[..20_000]).into_owned();
    assert!(!text.contains("\"takes\"") && !text.contains("\"record\""));
    let again = dir.path().join("b.tcs");
    Session::open(&path)?.save(&again, false)?;
    assert!(bytes == std::fs::read(&again)?);
    Ok(())
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! A bounce leaves a modulator that follows the song where it was, however long
//! the song is after it.
use super::*;
use crate::audio::{
    graph_tests::assert_same,
    mastering,
    modulation::{Kind as Mover, Modulator},
    pool, Playback,
};

fn place(s: &mut Session, track: usize, kind: Mover, output: u8, to: Param) -> Result<u16> {
    let all = &mut s.tracks[track].lane.modulation;
    let id = all.add(Modulator::new(kind, Home::Track))?;
    all.connect(id, output, to, 0.5, String::new())?;
    Ok(id)
}
fn whole(i: usize, point: Point, tail: Tail) -> Order {
    order(What::Spots(vec![Spot::Track(i)], None), point, tail)
}
/// The song of the other tests, and a track for everything that a modulator can
/// say, which moves its balance. Returns how many of those there are.
fn followed() -> Result<(Session, usize)> {
    let mut s = song()?;
    let first = s.tracks.len();
    for kind in Mover::ALL {
        for output in 0..kind.outputs().len() {
            let mut t = tone(&format!("{kind:?} {output}"), 0.02)?;
            t.lane.clips = vec![clip(0, 0, 60_000), clip(61_000, 0, 20_000)];
            t.lane.volume = 0.2;
            s.tracks.push(t);
            let i = s.tracks.len() - 1;
            place(&mut s, i, kind, output as u8, Param::Balance)?;
        }
    }
    let count = s.tracks.len() - first;
    Ok((s, count))
}

#[test]
fn nothing_that_follows_the_song_moves_otherwise_after_a_bounce() -> Result<()> {
    let (s, count) = followed()?;
    let was = render(&s)?;
    let only = |s: &Session| -> Result<Vec<f32>> {
        let mut s = s.clone();
        let from = s.tracks.len() - count;
        s.tracks[..from].iter_mut().for_each(|t| t.lane.mute = true);
        render(&s)
    };
    let alone = only(&s)?;
    for (inside_, tail) in [
        (false, Tail::Silent),
        (false, Tail::Bars(2)),
        (true, Tail::Silent),
        (true, Tail::Bars(2)),
    ] {
        let what = format!("in place {inside_}, {tail:?}");
        let o = whole(0, Point::Devices, tail);
        let new = match inside_ {
            true => inside(&s, &o)?,
            false => beside(&s, &o)?,
        };
        assert!(new.end() > s.end(), "{what}: no tail");
        assert_eq!(new.course(), s.end(), "{what}");
        near(&render(&new)?, &was, 1e-5, &what);
        // To the bit, without the rounding of what was printed.
        assert!(only(&new)?[..alone.len()] == alone, "{what}");
        // It would not be so if the tail counted.
        let mut long = new.clone();
        let clips = long.tracks.iter_mut().flat_map(|t| &mut t.lane.clips);
        clips.for_each(|c| c.tail = None);
        assert!(only(&long)?[..alone.len()] != alone, "{what}");
    }
    Ok(())
}

/// The same in an engine at another rate.
#[test]
fn what_follows_the_song_stays_at_other_rates_as_well() -> Result<()> {
    let (mut s, count) = followed()?;
    for rate in [Rate::ALL[0], Rate::ALL[3]] {
        s.run_at(rate);
        let only = |s: &Session| -> Result<Vec<f32>> {
            let mut s = s.clone();
            let from = s.tracks.len() - count;
            s.tracks[..from].iter_mut().for_each(|t| t.lane.mute = true);
            render(&s.at_own())
        };
        let (was, alone) = (render(&s.at_own())?, only(&s)?);
        let o = whole(0, Point::Devices, Tail::Silent);
        for new in [inside(&s, &o)?, beside(&s, &o)?] {
            assert!(new.end() > s.end(), "{rate:?}: no tail");
            assert_eq!(new.course(), s.end(), "{rate:?}");
            near(&render(&new.at_own())?, &was, 1e-5, &format!("{rate:?}"));
            assert!(only(&new)?[..alone.len()] == alone, "{rate:?}");
        }
    }
    Ok(())
}

/// What is rendered is a part of the song, and has less of it. Whoever follows
/// the song is where that is all the same.
#[test]
fn a_part_of_the_song_is_printed_as_if_all_of_it_was_there() -> Result<()> {
    let mut s = song()?;
    place(&mut s, 0, Mover::Song, 0, Param::Gain)?;
    let was = render(&s)?;
    // The last clip is on this very track, and the marked time ends ahead of it.
    let range = What::Spots(vec![Spot::Track(0)], Some((2_000, 40_000)));
    for tail in [Tail::None, Tail::Silent] {
        let takes = print(&s, &order(range.clone(), Point::Raw, tail), false)?;
        let mut pcm = vec![];
        let printed = &takes[0].printed;
        printed.each(&printed.prints[0], |x| {
            pcm.extend_from_slice(x);
            Ok(())
        })?;
        let all = print(&s, &whole(0, Point::Raw, Tail::None), false)?;
        let mut long = vec![];
        let printed = &all[0].printed;
        printed.each(&printed.prints[0], |x| {
            long.extend_from_slice(x);
            Ok(())
        })?;
        assert!(pcm[..76_000] == long[4_000..80_000], "{tail:?}");
    }
    let mut last = What::Clips(vec![(0, 0)]);
    for _ in 0..2 {
        for point in [Point::Raw, Point::Devices] {
            let o = order(last.clone(), point, Tail::Silent);
            near(&render(&inside(&s, &o)?)?, &was, 1e-5, &format!("{last:?} {point:?}"));
        }
        last = What::Clips(vec![(0, 2)]);
    }
    Ok(())
}

/// A long clip of notes with a short one on its end: the song ends with what is
/// hidden of the long one, and goes on to when either is printed.
#[test]
fn what_lies_hidden_at_the_end_of_the_song_still_counts() -> Result<()> {
    let mut s = song()?;
    let mut t = keys("Keys")?;
    t.adopt()?;
    let c = t.lane.clips[0].clone();
    t.lane.clips = vec![
        Clip {
            start: 48_000,
            len: 96_000,
            ..c.clone()
        },
        Clip {
            start: 90_000,
            len: 12_000,
            ..c
        },
    ];
    t.lane.routing.dynamics = Default::default();
    s.tracks[1] = t;
    place(&mut s, 2, Mover::Song, 0, Param::Balance)?;
    assert_eq!((s.end(), s.course()), (144_000, 144_000));
    let was = render(&s)?;
    let both = [
        What::Clips(vec![(1, 0)]),
        What::Clips(vec![(1, 1)]),
        What::Clips(vec![(1, 0), (1, 1)]),
        What::Spots(vec![Spot::Track(1)], None),
        What::Spots(vec![Spot::Track(1)], Some((80_000, 100_000))),
    ];
    for what in both {
        for tail in [Tail::None, Tail::Silent] {
            for place in [false, true] {
                let o = order(what.clone(), Point::Devices, tail);
                let text = format!("{o:?}, in place {place}");
                let new = match place {
                    true => inside(&s, &o)?,
                    false => beside(&s, &o)?,
                };
                assert_eq!(new.course(), 144_000, "{text}");
                // Without a tail it ends there, as it was asked to.
                if tail == Tail::Silent {
                    near(&render(&new)?, &was, 1e-5, &text);
                }
            }
        }
    }
    Ok(())
}

#[test]
fn a_tail_stays_one_when_its_clip_is_edited() -> Result<()> {
    let mut s = song()?;
    let plain = beside(&s, &whole(0, Point::Devices, Tail::Silent))?;
    assert!(plain.end() > s.end() && plain.course() == plain.end());
    let text = |s: &Session| -> Result<Vec<u8>> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("song.tcs");
        s.save(&path, false)?;
        assert!(Session::open(&path)?.course() == s.course());
        Ok(std::fs::read(path)?)
    };
    let says = |s: &Session| -> Result<bool> {
        Ok(text(s)?.windows(7).any(|w| w == b"\"tail\":"))
    };
    // Without anything that asks for it, nothing says so.
    assert!(!says(&plain)?);
    place(&mut s, 2, Mover::Song, 0, Param::Balance)?;
    assert!(!says(&s)?);
    let end = s.end();
    let new = beside(&s, &whole(0, Point::Devices, Tail::Silent))?;
    assert!(says(&new)? && new.course() == end);
    let j = new.tracks[1].lane.clips.iter().position(|c| c.tail.is_some());
    let j = j.context("no tail")?;
    // The song goes on to where the tail begins, wherever that is moved to.
    let mut moved = new.clone();
    moved.tracks[1].lane.clips[j].start += 50_000;
    assert_eq!(moved.course(), end + 50_000);
    // Cut in the tail or ahead of it, and shortened.
    let c = new.tracks[1].lane.clips[j].clone();
    for at in [end - 5_000, end, end + 5_000] {
        let mut cut = new.clone();
        cut.slice(1, j, &[at])?;
        assert_eq!(cut.course(), end, "{at}");
        // Others end with the song as well, so this one has to be by itself.
        cut.tracks[1].lane.clips.remove(j + 1);
        cut.tracks.retain(|t| t.lane.name == new.tracks[1].lane.name);
        assert_eq!(cut.course(), end.min(at), "{at}");
    }
    // At another length it counts as much more or less of it.
    let mut long = new.clone();
    let edit = elastic::Edit::Length(c.len * 2);
    long.elastic(1, j, edit)?;
    let (was, is) = (end - c.start, long.course() - c.start);
    assert!(is.abs_diff(was * 2) < 4, "{is} for {was}");
    // A tail by itself is all there is of this song.
    let mut rest = new.clone();
    rest.tracks.iter_mut().enumerate().for_each(|(i, t)| match i {
        1 => t.lane.clips = c.slice(end + 1_000, MAX_FRAMES).into_iter().collect(),
        _ => t.lane.clips = vec![clip(0, 0, 100)],
    });
    assert_eq!(rest.course(), 100);
    Ok(())
}

#[test]
fn a_song_with_a_tail_is_exported_as_it_plays_at_every_rate() -> Result<()> {
    let mut s = song()?;
    place(&mut s, 2, Mover::Song, 0, Param::Balance)?;
    let end = s.end();
    let new = beside(&s, &whole(0, Point::Devices, Tail::Bars(1)))?;
    for rate in Rate::ALL {
        let cast = new.at_rate(rate);
        assert_eq!(cast.course(), rate.long(end), "{rate:?}");
    }
    for seed in 1..4 {
        assert!(assert_same(&new, seed, 60_000, 1)?);
    }
    let dir = tempfile::tempdir()?;
    let mut files = vec![];
    for threads in [1, 2, 3, 4, 8] {
        let path = dir.path().join(format!("{threads}.wav"));
        pool::FORCED.set(threads);
        let made = mastering::render(&new, &path, Default::default(), &Progress::default());
        pool::FORCED.set(0);
        made?;
        let file = hound::WavReader::open(path)?.into_samples::<f32>();
        files.push(file.collect::<Result<Vec<f32>, _>>()?);
    }
    assert!(files.iter().all(|f| *f == files[0]));
    let (mut p, mut out) = Playback::simulated_mix(&new, 0, false)?;
    let mut live: Vec<f32> = vec![];
    while live.len() < files[0].len() {
        out.waits(500);
        live.extend(out.frames(500).as_flattened());
    }
    p.stop()?;
    let apart = files[0].iter().zip(&live).position(|(a, b)| a != b);
    assert_eq!(apart, None);
    Ok(())
}

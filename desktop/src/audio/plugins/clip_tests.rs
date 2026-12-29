// SPDX-License-Identifier: GPL-3.0-or-later
//! Plug-ins on tracks whose clips repeat, are linked and hold several events:
//! they get the notes that are heard, know the place in the song and not the
//! one in the clip, and may get later in the middle of a round.
use super::{
    guest_tests::guest_vst3,
    live::{self, Status},
    live_tests::{hear, left, plugin, LONG},
    studio_tests::{close, put, set, song, studio, track},
    tests::setup,
    *,
};
use crate::{
    audio::{
        automation::{Curve, Param as Auto, Point, Shape},
        pool::FORCED,
        tests::render,
        Graph, Playback, BLOCK, RATE,
    },
    session::{
        self,
        clips::Looping,
        events::{Op, LEAD},
        stretch::Progress,
        takes::Place,
        Session, BAR, PPQ,
    },
};

const FULL: u64 = 96_000;

fn note(tick: u32, key: u8, len: u32, velocity: u8) -> session::Note {
    session::Note {
        tick,
        key,
        len,
        velocity,
        expression: Default::default(),
        ops: Default::default(),
    }
}
fn keys(bars: u32, notes: Vec<session::Note>) -> Result<Session> {
    let mut seq = session::Sequence::new(120, bars);
    seq.notes = notes;
    let mut t = session::sequence_track("Keys".into(), seq, session::Voice::Sine, 0, &[])?;
    t.lane.volume = 1.;
    Ok(Session {
        tracks: vec![t],
        master: 1.,
        ..Session::default()
    })
}
/// One bar three times, and the same again as a linked copy.
pub(super) fn turning() -> Result<Session> {
    let bar = vec![
        note(0, 60, PPQ, 100),
        note(PPQ + 60, 64, PPQ / 2, 70),
        note(PPQ * 5 / 2, 60, PPQ, 120),
    ];
    let mut s = keys(1, bar)?;
    s.use_phrases(0)?;
    s.loop_clips(&[(0, 0)], Looping::Ticks(0, BAR))?;
    s.resize_clips(&[(0, 0)], false, 2 * FULL as i64)?;
    s.copy_clips(&[(0, 0)], 3 * FULL as i64, Some, true)?;
    let clips = &s.tracks[0].lane.clips;
    assert_eq!((clips.len(), clips[1].end()), (2, 6 * FULL));
    Ok(s)
}
/// The same notes in one clip that does nothing.
pub(super) fn written() -> Result<Session> {
    let one = turning()?.tracks[0].lane.sequence.clone().unwrap();
    let bar: Vec<_> = one.notes.iter().filter(|n| n.tick < BAR).cloned().collect();
    assert_eq!(bar.len(), 3);
    let shifted = (0..6).flat_map(|k| {
        bar.iter().cloned().map(move |mut n| {
            n.tick += k * BAR;
            n
        })
    });
    keys(6, shifted.collect())
}

#[test]
fn instruments_play_repeats_and_links_like_notes_written_out() -> Result<()> {
    let _dir = setup();
    for new in [guest_vst3(1), studio("midi")] {
        let (mut a, mut b) = (turning()?, written()?);
        put(&mut a, track(0), &new)?;
        put(&mut b, track(0), &new)?;
        let want = render(&b)?;
        assert!(want.iter().any(|x| x.abs() > 1e-3), "silent");
        for threads in [1, 8] {
            FORCED.set(threads);
            let got = render(&a);
            FORCED.set(0);
            close(&want, &got?, 0.);
        }
        // A start in the middle of the second round hears the same notes.
        let from = FULL + 9_000;
        let (mut g, mut h) = (Graph::new(&a, from, false)?, Graph::new(&b, from, false)?);
        for _ in 0..200 {
            let (mut x, mut y) = ([[0.; 2]; BLOCK], [[0.; 2]; BLOCK]);
            g.block(&mut x)?;
            h.block(&mut y)?;
            assert_eq!(x, y);
        }
    }
    Ok(())
}

/// Two events that go round for as long as the song does, with a curve of the
/// clip that goes round with them.
fn round_and_round(s: &mut Session) -> Result<()> {
    let none = Progress::default();
    let c = &mut s.tracks[0].lane.clips[0];
    (c.offset, c.len) = (3_000, 24_000);
    let cut = Op::Split(vec![LEAD + 12_000], None);
    s.edit_events(0, Place::Clip(0), &[0], &cut, &none)?;
    s.edit_events(0, Place::Clip(0), &[1], &Op::Gain(0.4), &none)?;
    s.loop_clips(&[(0, 0)], Looping::Shown)?;
    s.resize_clips(&[(0, 0)], false, 340_000)?;
    let c = &mut s.tracks[0].lane.clips[0];
    let line = |at: u64, v: f32, shape| Point::new(c.offset + at, v, shape);
    let points = vec![
        line(0, 0.3, Shape::smooth(0.5)),
        line(15_000, 0.5, Shape::Linear),
        line(23_999, 0.3, Shape::Linear),
    ];
    c.curves = vec![Curve {
        param: Auto::Gain,
        label: "Gain".into(),
        points,
    }];
    s.check_whole()
}

#[test]
fn plugins_know_the_place_in_the_song_and_not_the_one_in_a_loop() -> Result<()> {
    let _dir = setup();
    let mut s = song(1, 60_000)?;
    round_and_round(&mut s)?;
    let seat = put(&mut s, track(0), &studio("place"))?;
    let mut ask = |what: f64, cycle: Option<(u64, u64)>, at: u64| -> Result<f32> {
        set(&mut s, seat, 0, what);
        s.cycle = cycle;
        let mut g = Graph::new(&s, at, cycle.is_some())?;
        let mut out = [[0.; 2]; BLOCK];
        g.block(&mut out)?;
        Ok(out[0][0] * 1000.)
    };
    let near = |x: f32, y: f32| assert!((x - y).abs() < 1e-2, "{x} and {y}");
    // Beats, the beat that its bar begins with, bars and seconds, in the ninth
    // round of the clip.
    let at = 8 * 24_000 + 6_000;
    near(ask(2., None, at)?, 8.25);
    near(ask(3., None, at)?, 8.);
    near(ask(9., None, at)?, at as f32 / RATE as f32);
    // What repeats is the range of the song, and only when that does.
    near(ask(6., None, at)?, 0.);
    near(ask(6., Some((FULL, 3 * FULL)), at)?, 1.);
    near(ask(7., Some((FULL, 3 * FULL)), at)?, 4.);
    near(ask(8., Some((FULL, 3 * FULL)), at)?, 12.);
    Ok(())
}

#[test]
fn a_plugin_may_get_later_in_the_middle_of_a_loop() -> Result<()> {
    let _dir = setup();
    let mut s = song(2, 400_000)?;
    round_and_round(&mut s)?;
    let mut more = turning()?;
    s.tracks.push(more.tracks.remove(0));
    let plain = left(&render(&s)?);
    for on in [0, 2] {
        let mut s = s.clone();
        let seat = put(&mut s, track(on), &studio("late"))?;
        let (play, mut out) = Playback::simulated(&s, 0, false, RATE)?;
        let i = live::find(plugin(&s, seat).uid()).context("not running")?;
        assert!(i.ready(Instant::now() + LONG), "{:?}", i.status());
        i.hurry(2000);
        close(&plain[..5120], &hear(&mut out, 10), 1e-5);
        let mut at = 5120;
        for frames in [3_000, 200] {
            set(&mut s, seat, 0, frames.into());
            i.follow(plugin(&s, seat));
            let end = Instant::now() + LONG;
            while i.latency() != frames {
                hear(&mut out, 1);
                at += 512;
                assert_eq!(i.status(), Status::Running);
                assert!(Instant::now() < end && at < 200_000, "{frames}");
                thread::sleep(Duration::from_millis(1));
            }
            s.plugin_mut(seat).unwrap().note(i.has());
            assert!(play.replace_graph(&s, false)?);
            out.settle();
            // The queue still holds the old mix, and delays fill up once.
            hear(&mut out, 32);
            at += 512 * 32;
            // More than a round of the clip, with its curve and both events.
            close(&plain[at..at + 512 * 60], &hear(&mut out, 60), 1e-5);
            at += 512 * 60;
        }
    }
    Ok(())
}

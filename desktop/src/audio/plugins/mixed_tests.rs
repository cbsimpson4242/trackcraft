// SPDX-License-Identifier: GPL-3.0-or-later
//! Clips of audio beside notes that a plug-in plays, around effects that take
//! their time, and while the song goes on with other settings.
use super::{
    live_tests::{hear, left},
    studio_tests::{notes, put, set, song, studio, track},
    tests::setup,
    *,
};
use crate::{
    audio::{mixed_tests::joined, tests::render, Playback, RATE},
    session::{self, Session},
};

/// Notes of a plug-in and a clip of audio on one track and on two.
fn pair() -> Result<(Session, Session)> {
    let list = [(240, 40, 240, 127), (960, 52, 480, 90)];
    let mut two = song(0, 0)?;
    two.tracks.push(notes(&list)?);
    two.tracks.extend(song(1, 60_000)?.tracks);
    let mut one = song(0, 0)?;
    one.tracks.push(joined(notes(&list)?, two.tracks[1].clone())?);
    for s in [&mut one, &mut two] {
        s.tracks.iter_mut().for_each(|t| t.lane.pan = 0.);
        put(s, track(0), &studio("midi"))?;
    }
    Ok((one, two))
}
/// The same to the bit, up to the end of the shorter one.
#[track_caller]
fn same(a: &[f32], b: &[f32]) {
    assert!(a.iter().any(|x| x.abs() > 0.1), "silent");
    let apart = a.iter().zip(b).position(|(a, b)| a != b);
    assert_eq!(apart.map(|i| (i / 2, a[i], b[i])), None);
    let n = a.len().min(b.len());
    assert!(a[n..].iter().chain(&b[n..]).all(|x| *x == 0.));
}

#[test]
fn audio_comes_in_behind_an_instrument_that_is_a_plugin() -> Result<()> {
    let _dir = setup();
    let (mut one, mut two) = pair()?;
    same(&render(&one)?, &render(&two)?);
    // An effect that takes its time holds up both alike.
    let late = put(&mut one, track(0), &studio("late"))?;
    set(&mut one, late, 0, 700.);
    for i in 0..2 {
        let late = put(&mut two, track(i), &studio("late"))?;
        set(&mut two, late, 0, 700.);
    }
    for s in [&mut one, &mut two] {
        s.hosted_mut(&mut |p| p.renew());
        s.settle_plugins();
    }
    let want = render(&two)?;
    same(&render(&one)?, &want);
    // What skips the effect waits as long as the effect takes.
    let clips = &mut one.tracks[0].lane.clips;
    clips.iter_mut().filter(|c| c.audio).for_each(|c| c.past = true);
    same(&render(&one)?, &want);
    Ok(())
}

#[test]
fn a_clip_changes_its_way_while_the_song_plays() -> Result<()> {
    let _dir = setup();
    let (mut s, _) = pair()?;
    put(&mut s, track(0), &studio("late"))?;
    s.tracks[0].lane.fx = session::Fx::Drive;
    let through = left(&render(&s)?);
    let (play, mut out) = Playback::simulated(&s, 0, false, RATE)?;
    let mut all = vec![];
    s.hosted_mut(&mut |p| all.push(p.uid()));
    assert_eq!(all.len(), 2);
    for uid in all {
        let i = live::find(uid).context("not running")?;
        assert!(i.ready(Instant::now() + live_tests::LONG));
        i.hurry(2000);
    }
    let mut at = 0;
    let mut check = |blocks: usize, want: &[f32], out: &mut _| {
        let got = hear(out, blocks);
        let part = &want[at..at + got.len()];
        at += got.len();
        got.iter().zip(part).all(|(a, b)| (a - b).abs() < 1e-5)
    };
    assert!(check(20, &through, &mut out));
    let clips = &mut s.tracks[0].lane.clips;
    clips.iter_mut().filter(|c| c.audio).for_each(|c| c.past = true);
    let around = left(&render(&s)?);
    assert!(play.replace_graph(&s, false)?);
    out.settle();
    // The two are faded into each other first.
    check(24, &around, &mut out);
    assert!(check(24, &around, &mut out));
    assert!(through != around);
    Ok(())
}

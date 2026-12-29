// SPDX-License-Identifier: GPL-3.0-or-later
//! Everything that is done with marked time, as clips and as sound.
use super::super::{arrange::On, shell_tests::*, *};
use super::tests::*;
use crate::session::{
    clips::Looping,
    tempo::{parts, Meter, Point as Speed},
};
use std::time::Duration;

/// Mark time with its tool, and give the pointer back its own.
fn mark(a: &mut Studio, beats: (u64, u64), rows: (usize, usize)) -> Result<()> {
    key(a, "5")?;
    drawn(a, "", (beats.0 * BEAT, rows.0), (beats.1 * BEAT, rows.1))?;
    hold(a, "");
    key(a, "4")?;
    see(a);
    let want = Some((beats.0 * BEAT, beats.1 * BEAT));
    ensure!(a.arrange.range == want, "{:?} is marked", a.arrange.range);
    Ok(())
}
/// A button of the bar for marked time.
fn press(a: &mut Studio, id: &str) -> Result<()> {
    see(a);
    click(a, Action::Command(commands::index(id) as u16))
}
fn beats(all: &[(u64, u64)]) -> Vec<(u64, u64)> {
    all.iter().map(|x| (x.0 * BEAT, x.1 * BEAT)).collect()
}
/// Some beats of a render, without the softened ends.
fn part(sound: &[f32], from: u64, to: u64) -> Vec<f32> {
    const EDGE: u64 = 480;
    let range = (from * BEAT + EDGE) as usize..(to * BEAT - EDGE) as usize;
    let at = |k: usize| sound.get(k).copied().unwrap_or(0.);
    range.map(at).collect()
}
/// Only one track, as sound.
fn alone(a: &Studio, track: usize) -> Result<Vec<f32>> {
    let mut s = a.now.session.clone();
    let muted = s.tracks.iter_mut().enumerate();
    muted.for_each(|(i, t)| t.lane.mute = i != track);
    render(&s)
}

#[test]
fn marked_time_is_cut_copied_and_filled() -> Result<()> {
    let mut a = studio()?;
    let was = alone(&a, SOUND)?;
    mark(&mut a, (1, 3), (BASS, SOUND))?;
    nothing(&mut a, "copy", |a| press(a, "arrange.copy"))?;
    once(&mut a, "delete, with a gap", |a| press(a, "edit.delete"))?;
    assert_eq!(spans(&a, BASS), beats(&[(0, 1), (3, 4)]));
    assert_eq!(spans(&a, SOUND), beats(&[(0, 1), (3, 8)]));
    assert_eq!(spans(&a, KEYS), beats(&[(0, 4), (8, 12)]));
    assert!(part(&alone(&a, SOUND)?, 1, 3)
        .iter()
        .all(|x| x.abs() < 1e-4));
    // What was copied comes back at the playhead, on the same two tracks.
    a.now.track = BASS;
    a.cursor = 12 * BEAT;
    once(&mut a, "paste", |a| key(a, "Ctrl+V"))?;
    assert_eq!(*spans(&a, BASS).last().unwrap(), (12 * BEAT, 14 * BEAT));
    assert_eq!(*spans(&a, SOUND).last().unwrap(), (12 * BEAT, 14 * BEAT));
    near(&part(&alone(&a, SOUND)?, 12, 14), &part(&was, 1, 3), 2e-3);
    // Cut does both.
    mark(&mut a, (12, 14), (SOUND, SOUND))?;
    once(&mut a, "cut", |a| press(a, "arrange.cut"))?;
    assert_eq!(spans(&a, SOUND), beats(&[(0, 1), (3, 8)]));
    Ok(())
}

#[test]
fn marked_time_goes_and_comes_with_what_follows() -> Result<()> {
    let mut a = studio()?;
    let was = alone(&a, HITS)?;
    mark(&mut a, (1, 3), (KEYS, HITS))?;
    once(&mut a, "close the gap", |a| press(a, "arrange.delete-time"))?;
    assert_eq!(heard(&a, KEYS), [(0., 60), (1., 65), (6., 72), (7., 74)]);
    assert_eq!(*spans(&a, HITS).last().unwrap(), (BEAT, 6 * BEAT));
    near(&part(&alone(&a, HITS)?, 1, 6), &part(&was, 3, 8), 2e-3);

    let mut a = studio()?;
    mark(&mut a, (1, 3), (KEYS, HITS))?;
    once(&mut a, "silence", |a| press(a, "arrange.insert-time"))?;
    assert_eq!(
        heard(&a, KEYS),
        [(0., 60), (3., 62), (4., 64), (5., 65), (10., 72), (11., 74)]
    );
    let now = alone(&a, HITS)?;
    assert!(part(&now, 1, 3).iter().all(|x| x.abs() < 1e-4));
    near(&part(&now, 3, 10), &part(&was, 1, 8), 2e-3);

    let mut a = studio()?;
    mark(&mut a, (1, 3), (KEYS, HITS))?;
    once(&mut a, "duplicate", |a| press(a, "arrange.duplicate-time"))?;
    let want = [
        (0., 60),
        (1., 62),
        (2., 64),
        (3., 62),
        (4., 64),
        (5., 65),
        (10., 72),
        (11., 74),
    ];
    assert_eq!(heard(&a, KEYS), want);
    let now = alone(&a, HITS)?;
    near(&part(&now, 3, 5), &part(&was, 1, 3), 2e-3);
    near(&part(&now, 5, 10), &part(&was, 3, 8), 2e-3);
    Ok(())
}

#[test]
fn marked_time_repeats_as_often_as_is_typed() -> Result<()> {
    let mut a = studio()?;
    let was = alone(&a, HITS)?;
    mark(&mut a, (1, 2), (KEYS, HITS))?;
    once(&mut a, "three more", |a| {
        key(a, "Shift+7")?;
        a.type_text("3")?;
        key(a, "Enter")
    })?;
    let want = [60, 62, 62, 62, 62, 64, 65].map(|k| k as u8);
    let keys: Vec<u8> = heard(&a, KEYS).iter().map(|x| x.1).collect();
    assert_eq!(keys[..7], want);
    let now = alone(&a, HITS)?;
    for k in 1..5 {
        near(&part(&now, k, k + 1), &part(&was, 1, 2), 2e-3);
    }
    near(&part(&now, 5, 11), &part(&was, 2, 8), 2e-3);
    // The mark stays, so it can go on from there. Nonsense does nothing.
    assert_eq!(
        (a.arrange.on, a.arrange.range),
        (On::Time, Some((BEAT, 2 * BEAT)))
    );
    for text in ["0", "some", "1000"] {
        nothing(&mut a, text, |a| {
            press(a, "range.repeat")?;
            a.type_text(text)?;
            ensure!(key(a, "Enter").is_err(), "{text} is taken");
            Ok(())
        })?;
        a.desk.entry = None;
    }
    // Without a mark there is nothing to repeat.
    key(&mut a, "Esc")?;
    a.arrange.range = None;
    assert!(a.marked_ask().is_err() && a.marked_turn().is_err());
    Ok(())
}

#[test]
fn marked_time_runs_backwards() -> Result<()> {
    let mut a = studio()?;
    let was = [SOUND, HITS].map(|i| alone(&a, i).unwrap());
    let keys = heard(&a, KEYS);
    mark(&mut a, (1, 3), (KEYS, HITS))?;
    once(&mut a, "backwards", |a| press(a, "range.reverse"))?;
    assert_eq!(
        heard(&a, KEYS)[..4],
        [(0., 60), (1., 64), (2., 62), (3., 65)]
    );
    assert_eq!(heard(&a, BASS), [(0., 36), (1., 40), (2., 38)]);
    for (i, was) in [SOUND, HITS].into_iter().zip(&was) {
        let now = alone(&a, i)?;
        let mut back = part(&now, 1, 3);
        back.reverse();
        // Turned around, a frame lies one place further.
        let next = part(was, 1, 3);
        let off = |d: usize| -> f32 {
            let both = back[d..].iter().zip(&next);
            both.map(|(x, y)| (x - y).abs()).fold(0., f32::max)
        };
        let least = off(0).min(off(1)).min(off(2));
        assert!(least < 0.02, "track {i}: {least}");
        near(&part(&now, 3, 8), &part(was, 3, 8), 2e-3);
        near(&part(&now, 0, 1), &part(was, 0, 1), 2e-3);
    }
    // Twice is as it was, and keys do the same as the button.
    once(&mut a, "and back", |a| key(a, "Shift+8"))?;
    assert_eq!(heard(&a, KEYS), keys);
    // Empty time has nothing to turn, and the button says so.
    mark(&mut a, (5, 7), (KEYS, BASS))?;
    assert!(!a.marked_ready("range.reverse"));
    assert!(a.marked_ready("range.repeat"));
    Ok(())
}

#[test]
fn stretched_sound_is_turned_split_and_repeated_in_its_mode() -> Result<()> {
    use crate::session::stretch::Mode;
    fn ready(a: &mut Studio) -> Result<()> {
        while a.wave_active() {
            a.tick()?;
            std::thread::sleep(Duration::from_millis(1));
        }
        Ok(())
    }
    let mut a = studio()?;
    a.now.track = SOUND;
    a.arrange.clips.clear();
    let modes = |a: &Studio| -> Vec<Option<Mode>> {
        let clips = a.now.session.tracks[SOUND].lane.clips.iter();
        let mode = |c: &crate::session::Clip| c.elastic.as_ref().map(|w| w.style().mode);
        clips.map(mode).collect()
    };
    a.perform(commands::index("stretch.mode-mix"))?;
    ready(&mut a)?;
    let whole = modes(&a);
    assert!(whole.contains(&Some(Mode::Mix)), "{whole:?}");
    mark(&mut a, (1, 3), (SOUND, SOUND))?;
    // While it is turned the old sound stays, and its clips are marked.
    a.wave.patience = Duration::ZERO;
    let old = a.now.session.tracks[SOUND].lane.clips.clone();
    a.marked_turn()?;
    if a.wave.working() {
        assert_eq!(a.now.session.tracks[SOUND].lane.clips, old);
        assert!(old.iter().any(|c| a.wave.waits(SOUND, c)));
        let other = &a.now.session.tracks[HITS].lane.clips[0];
        assert!(!a.wave.waits(HITS, other));
    }
    ready(&mut a)?;
    a.wave.patience = Duration::from_secs(60);
    let parts = modes(&a);
    assert!(parts.len() > whole.len());
    assert!(parts.iter().all(|m| *m == Some(Mode::Mix)), "{parts:?}");
    // What comes again and what is cut keeps it as well.
    let count = parts.len();
    a.marked_repeat("2")?;
    let again = modes(&a);
    assert!(again.len() > count);
    assert!(again.iter().all(|m| *m == Some(Mode::Mix)), "{again:?}");
    Ok(())
}

#[test]
fn marked_time_is_split_looped_joined_and_selected() -> Result<()> {
    let mut a = studio()?;
    mark(&mut a, (1, 3), (KEYS, SOUND))?;
    once(&mut a, "both ends", |a| press(a, "edit.split"))?;
    let thirds = beats(&[(0, 1), (1, 3), (3, 4)]);
    assert_eq!(spans(&a, BASS), thirds);
    assert_eq!(spans(&a, HITS), beats(&[(0, 8)]));
    nothing(&mut a, "all inside", |a| press(a, "arrange.in-range"))?;
    let inside: Vec<_> = a.picked().iter().map(|c| c.0).collect();
    assert_eq!(inside, [KEYS, BASS, SOUND]);
    // One clip on every track of what is in there.
    a.action(Undo)?;
    mark(&mut a, (1, 3), (KEYS, SOUND))?;
    let was = heard(&a, KEYS);
    let sound: Vec<_> = (0..=HITS).map(|i| alone(&a, i)).collect::<Result<_>>()?;
    let count = steps(&a);
    press(&mut a, "bounce.join")?;
    let done = Instant::now() + Duration::from_secs(120);
    while steps(&a) == count && Instant::now() < done {
        a.tick()?;
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(steps(&a), count + 1, "{}", a.status);
    for i in [KEYS, BASS] {
        assert_eq!(spans(&a, i)[..3], thirds, "track {i}");
    }
    assert_eq!(heard(&a, KEYS), was);
    // Sound is the same to the sample. A voice of the synthesizer starts its
    // wave by where the note is stored, so notes are only as loud as before.
    for (i, was) in sound.iter().enumerate() {
        let now = alone(&a, i)?;
        if i >= SOUND {
            near(&now, was, 1e-4);
            continue;
        }
        for beat in 0..12 {
            let loud = |x: &[f32]| {
                let own = part(x, beat, beat + 1);
                (own.iter().map(|x| x * x).sum::<f32>() / own.len() as f32).sqrt()
            };
            let (now, was) = (loud(&now), loud(was));
            assert!(
                (now - was).abs() < 0.01,
                "track {i}, beat {beat}: {now} for {was}"
            );
        }
    }
    // The mark is what plays again and again.
    mark(&mut a, (1, 3), (KEYS, SOUND))?;
    press(&mut a, "arrange.loop")?;
    assert_eq!(a.arrange.cycle, Some((BEAT, 3 * BEAT)));
    Ok(())
}

#[test]
fn marked_time_grows_from_the_keys() -> Result<()> {
    let mut a = studio()?;
    a.hands.snap.value = 4;
    a.cursor = BEAT;
    a.now.track = KEYS;
    for k in ["Shift+Right", "Shift+Right", "Shift+Down"] {
        nothing(&mut a, k, |a| key(a, k))?;
    }
    assert_eq!(a.arrange.range, Some((BEAT, 3 * BEAT)));
    assert_eq!(a.arrange.lanes, Some(vec![KEYS, BASS]));
    once(&mut a, "backwards", |a| key(a, "Shift+8"))?;
    assert_eq!(heard(&a, BASS), [(0., 36), (1., 40), (2., 38)]);
    Ok(())
}

#[test]
fn loops_links_and_ramps_keep_their_rules_in_marked_time() -> Result<()> {
    let mut a = studio()?;
    // The first bar once more as a linked clip, and the third repeats.
    a.arrange_change("test", |s| {
        s.duplicate_clips(&[(BASS, 0)], true)?;
        s.loop_clips(&[(KEYS, 1)], Looping::Shown)?;
        s.resize_clips(&[(KEYS, 1)], false, 4 * BEAT as i64)
            .map(|_| ())
    })?;
    let bass = heard(&a, BASS);
    assert_eq!(
        heard(&a, KEYS)[4..],
        [(8., 72), (9., 74), (12., 72), (13., 74)]
    );
    mark(&mut a, (0, 4), (BASS, BASS))?;
    once(&mut a, "one of the linked", |a| key(a, "Shift+8"))?;
    // The other plays what it did.
    let later =
        |all: &[(f64, u8)]| -> Vec<_> { all.iter().filter(|x| x.0 >= 4.).copied().collect() };
    assert_eq!(later(&heard(&a, BASS)), later(&bass));
    assert_eq!(heard(&a, BASS)[..3], [(1., 40), (2., 38), (3., 36)]);
    a.span = 16 * BAR;
    mark(&mut a, (8, 16), (KEYS, KEYS))?;
    once(&mut a, "a loop", |a| key(a, "Shift+8"))?;
    assert_eq!(
        heard(&a, KEYS)[4..],
        [(10., 74), (11., 72), (14., 74), (15., 72)]
    );
    // Beats stay beats where the tempo rises.
    let ramp = |beat: f64, bpm: f64, ramp| Speed {
        at: parts(beat),
        bpm: bpm.into(),
        ramp,
    };
    let four = Meter {
        at: parts(0.),
        over: 4,
        under: 4,
    };
    let mut a = studio()?;
    let points = [ramp(0., 90., true), ramp(4., 150., false)];
    a.arrange_change("test", |s| s.retime(&points, &[four]).map(|_| ()))?;
    let map = a.now.session.sections();
    let place = |b: f64| session::tempo::frame(&map, b);
    a.arrange.range = Some((place(1.), place(3.)));
    (a.arrange.on, a.arrange.lanes) = (On::Time, Some(vec![KEYS]));
    once(&mut a, "in a ramp", |a| key(a, "Shift+8"))?;
    let all = a.now.session.tracks[KEYS].notes_between((0, place(4.)));
    let mut all: Vec<_> = all.iter().map(|(_, x)| (x.start, x.note.key)).collect();
    all.sort_unstable();
    for ((at, key), (beat, want)) in all.iter().zip([(0., 60), (1., 64), (2., 62), (3., 65)]) {
        assert!(
            *key == want && at.abs_diff(place(beat)) <= 2,
            "{key} at {at}"
        );
    }
    Ok(())
}

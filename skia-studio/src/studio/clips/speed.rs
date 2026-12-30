// SPDX-License-Identifier: GPL-3.0-or-later
//! How long the parts of everyday work take in a large song: 2,000 clips and
//! 200,000 notes, beside the same notes as one clip on every track.
use super::super::{shell_tests::*, *};
use crate::audio::mastering;
use crate::session::{sequence_track, Clip as Piece, Note, Sequence, Track, BAR as TICKS, STEP};

const TRACKS: u32 = 20;
const BARS: u32 = 100;
const NOTES: u32 = 100;

/// Milliseconds, the best of a few times.
fn best(times: usize, mut f: impl FnMut() -> Result<()>) -> Result<f64> {
    let mut best = f64::MAX;
    for _ in 0..times {
        let t = Instant::now();
        f()?;
        best = best.min(t.elapsed().as_secs_f64() * 1000.);
    }
    Ok(best)
}
/// Tracks of an older project, each with all of its notes in one sequence.
fn song(clips: u32) -> Result<Session> {
    let mut s = Session {
        master: 1.,
        bpm: 480.into(),
        ..Session::default()
    };
    for i in 0..TRACKS {
        let mut q = Sequence::new(480, BARS);
        q.notes = (0..BARS * NOTES)
            .map(|k| Note {
                tick: k / NOTES * TICKS + k % NOTES * 18,
                key: 30 + (k * 7 + i) as u8 % 60,
                len: 60,
                velocity: 90,
                expression: Default::default(),
                ops: Default::default(),
            })
            .collect();
        let mut t: Track = sequence_track(format!("Keys {i}"), q, Voice::Saw, 0, &[])?;
        let len = t.lane.clips[0].len / u64::from(clips);
        t.lane.clips = (0..u64::from(clips))
            .map(|k| Piece {
                start: k * len,
                offset: k * len,
                len,
                ..Piece::default()
            })
            .collect();
        t.lane.volume = 0.02;
        s.tracks.push(t);
    }
    Ok(s)
}
/// What the CPU does for a frame that the GPU then draws.
fn frame(a: &mut Studio, fonts: &crate::paint::Fonts) -> Result<()> {
    let mut recorder = skia_safe::PictureRecorder::new();
    let canvas = recorder.begin_recording(skia_safe::Rect::from_wh(1920., 1080.), false);
    a.tick()?;
    a.refresh_tools(1080.);
    let mut hits = vec![];
    let mut d = crate::paint::Draw {
        canvas,
        fonts,
        hits: &mut hits,
        sx: 1.,
        sy: 1.,
    };
    crate::workspace::draw(&mut d, &a.view(), 1920., 1080.);
    a.hits = hits;
    Ok(())
}
/// Every part in milliseconds, in the order that `PARTS` names.
const PARTS: [&str; 8] = [
    "save",
    "open",
    "arranger, whole song",
    "arranger, close",
    "arranger, scrolled each frame",
    "piano roll",
    "draw a note",
    "undo it",
];
fn measured(s: Session, what: &str) -> Result<Vec<f64>> {
    let fonts = fonts();
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("x.tcs");
    let mut all = vec![best(1, || s.save(&path, false))?];
    all.push(best(2, || Session::open(&path).map(|_| ()))?);
    let mut a = Studio::from_session(s, "Large".into());
    a.midi.roll.audition = false;
    a.layout_show(layout::Kind::Arrange)?;
    look(&mut a, (1920, 1080));
    all.insert(2, best(12, || frame(&mut a, &fonts))?);
    a.span = 200_000;
    look(&mut a, (1920, 1080));
    all.insert(3, best(12, || frame(&mut a, &fonts))?);
    let mut at = 0;
    all.insert(
        4,
        best(12, || {
            at += 30_000;
            a.start = at;
            frame(&mut a, &fonts)
        })?,
    );
    a.now.track = 0;
    a.action(Action::Tab(Tab::Notes))?;
    look(&mut a, (1920, 1080));
    all.insert(5, best(12, || frame(&mut a, &fonts))?);
    a.roll_command(roll::Key::Escape)?;
    let (mut insert, mut undo) = (f64::MAX, f64::MAX);
    for k in 0..4 {
        a.midi.roll.cursor = (STEP * k, 100);
        insert = insert.min(best(1, || a.roll_command(roll::Key::Insert))?);
        undo = undo.min(best(1, || a.action(Action::Undo))?);
    }
    all.insert(6, insert);
    all.insert(7, undo);
    for (name, x) in PARTS.iter().zip(&all) {
        println!("{what}: {name}: {x:.2} ms");
    }
    Ok(all)
}

/// Milliseconds for a second of each song. They take turns, as other programs
/// and the disk are not equally busy all the time.
fn playback(songs: [&Session; 3], threads: usize) -> Result<[f64; 3]> {
    let dir = tempfile::tempdir()?;
    let part = mastering::Options {
        range: Some((480_000, 480_000 * 2)),
        ..Default::default()
    };
    let mut all = [f64::MAX; 3];
    for n in 0..8 {
        for (k, s) in songs.iter().enumerate() {
            let to = dir.path().join(format!("{n}-{k}.wav"));
            audio::pool::FORCED.set(threads);
            let took = best(1, || {
                mastering::render(s, &to, part, &Default::default()).map(|_| ())
            });
            audio::pool::FORCED.set(0);
            all[k] = all[k].min(took? / 10.);
            std::fs::remove_file(&to)?;
        }
    }
    Ok(all)
}

/// Run it on its own:
/// `cargo test --release how_fast -- --ignored --nocapture --test-threads=1`
#[test]
#[ignore = "measures the machine"]
fn how_fast_songs_of_many_clips_are() -> Result<()> {
    let whole = song(1)?;
    let one = measured(whole.clone(), "one sequence")?;
    let windows = song(BARS)?;
    measured(windows.clone(), "one sequence behind many clips")?;
    let clips = windows.phrased()?;
    let count: usize = clips.tracks.iter().map(|t| t.lane.clips.len()).sum();
    let lanes = || {
        clips
            .tracks
            .iter()
            .map(|t| t.lane.sequence.as_ref().unwrap())
    };
    let notes: usize = lanes().map(|q| q.notes.len()).sum();
    let phrases: usize = lanes().map(|q| q.phrases.len()).sum();
    assert_eq!((count, notes, phrases), (2_000, 200_000, 2_000));
    for threads in [1, 2, 4, 8] {
        let [a, b, c] = playback([&whole, &windows, &clips], threads)?;
        println!("a second on {threads} threads: {a:.2} ms, behind clips {b:.2}, in clips {c:.2}");
    }
    let many = measured(clips, "clips with their own notes")?;
    for (name, (a, b)) in PARTS.iter().zip(one.iter().zip(&many)) {
        println!("{name}: {a:.2} ms before, {b:.2} ms in clips");
    }
    Ok(())
}

/// The roll with one clip, and with sixteen of as many tracks together. Run it
/// like the one above.
#[test]
#[ignore = "measures the machine"]
fn how_fast_sixteen_layers_are() -> Result<()> {
    let fonts = fonts();
    let mut a = Studio::from_session(song(BARS)?.phrased()?, "Large".into());
    a.midi.roll.audition = false;
    look(&mut a, (1920, 1080));
    let mut took = vec![];
    for layers in [1, 16] {
        a.now.track = 0;
        a.now.clip = 0;
        a.pick_clips((0..layers).map(|i| (i, 0)).collect());
        match layers {
            1 => a.action(Action::Tab(Tab::Notes))?,
            _ => a.layers_turn()?,
        }
        look(&mut a, (1920, 1080));
        assert_eq!(a.midi.roll.notes().len(), layers * NOTES as usize);
        let still = best(12, || frame(&mut a, &fonts))?;
        // Each frame of these has to find the clips again.
        let fresh = best(4, || {
            a.now.id += 1;
            frame(&mut a, &fonts)
        })?;
        a.roll_command(roll::Key::All)?;
        let mut undo = f64::MAX;
        let mut edit = f64::MAX;
        for _ in 0..4 {
            edit = edit.min(best(1, || a.roll_command(roll::Key::Velocity(1)))?);
            undo = undo.min(best(1, || a.action(Action::Undo))?);
        }
        println!("{layers} on the roll: a frame {still:.2} ms, after a change {fresh:.2}, louder {edit:.2}, undo {undo:.2}");
        took.push(still);
    }
    assert!(took[1] < 16., "{took:?}");
    Ok(())
}

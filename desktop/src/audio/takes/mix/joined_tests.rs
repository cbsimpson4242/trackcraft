// SPDX-License-Identifier: GPL-3.0-or-later
//! Several runs of the transport in one file: their order, the silence between
//! them, where the file begins and what it is called.
use super::*;
use crate::audio::{graph_tests::noise, tests::render, Playback};

const LEN: u64 = 20_000;

/// One track of noise that begins at this frame.
fn song(seed: u64, start: u64) -> Result<Session> {
    let mut s = Session {
        tracks: vec![noise(LEN, seed)?],
        ..Session::default()
    };
    s.tracks[0].lane.clips[0].start = start;
    Ok(s)
}
/// Play `n` frames from `from` on and record them.
fn run(s: &Session, dir: &Path, (from, n): (u64, u64), wait: u64) -> Result<Run> {
    let (tap, mix) = Mix::new(s, dir, &std::env::temp_dir())?;
    let roll = Roll {
        mix: Some(tap),
        ..Roll::default()
    };
    let (mut p, mut out) = Playback::simulated_roll(s, from, false, RATE, None, roll)?;
    // Performance frames count on from where it began.
    let end = from + n;
    while p.performed() < end {
        out.play(512, Instant::now());
    }
    p.stop()?;
    mix.close();
    Ok(Run { mix, end, wait })
}
fn read(path: &Path) -> Result<Vec<f32>> {
    let mut file = session::decode::open(path)?.context("not audio")?;
    let mut pcm = vec![];
    while file.read(&mut pcm)? > 0 {}
    Ok(pcm)
}
/// What the project would get.
fn taped(done: &Done) -> Result<Vec<f32>> {
    use std::io::{Read, Seek, SeekFrom};
    let (mut file, mut all) = (done.tape.file()?, vec![]);
    file.seek(SeekFrom::Start(0))?;
    file.read_to_end(&mut all)?;
    let all = all.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    Ok(all.collect())
}
fn same(a: &[f32], b: &[f32]) {
    assert_eq!(a.len(), b.len());
    if let Some(n) = a.iter().zip(b).position(|(x, y)| x != y) {
        panic!("{} is not {} at frame {}", a[n], b[n], n / 2);
    }
}
fn files(dir: &Path) -> Result<usize> {
    Ok(fs::read_dir(dir)?.count())
}
fn title() -> Name {
    Name::Title("Evening master".into())
}

/// The project may go on at another rate between two runs. One file cannot have
/// both, so it is made of what the project got.
#[test]
fn runs_at_two_rates_become_one_file() -> Result<()> {
    let double = Rate::ALL[3];
    for (first, second, rate) in [(double, double, 96_000), (double, Rate::FILE, 48_000)] {
        let dir = tempfile::tempdir()?;
        let (mut one, mut two) = (song(1, 0)?, song(2, 0)?);
        one.run_at(first);
        two.run_at(second);
        let plain = render(&two)?;
        let runs = vec![
            run(&one, dir.path(), (0, 6_000), 0)?,
            run(&two, dir.path(), (3_000, 5_001), 1_234)?,
        ];
        let spec = Spec {
            rate,
            ..Spec::default()
        };
        let done = join(runs, &title(), false, spec, &Progress::default())?;
        let done = done.context("Nothing was recorded")?;
        let long = (6_000 + 1_234 + 5_001) as usize;
        assert_eq!(done.frames, long as u64);
        let got = read(&done.path)?;
        let file = session::decode::open(&done.path)?.context("not audio")?;
        assert_eq!(file.info().rate, rate);
        assert_eq!(got.len(), long * 2 * rate as usize / 48_000);
        let tape = taped(&done)?;
        assert_eq!(tape.len(), long * 2);
        if rate == 48_000 {
            let last = (6_000 + 1_234) * 2;
            same(&plain[3_000 * 2..8_001 * 2], &tape[last..]);
            same(&tape, &got);
        }
    }
    Ok(())
}

#[test]
fn runs_are_put_behind_each_other_with_the_silence_between_them() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (one, two) = (song(1, 0)?, song(2, 0)?);
    let (a, b) = (render(&one)?, render(&two)?);
    let part = |x: &[f32], from: usize, n: usize| x[from * 2..(from + n) * 2].to_vec();
    let runs = vec![
        // What was before the first one does not count.
        run(&one, dir.path(), (0, 6_000), 9_999)?,
        run(&two, dir.path(), (3_000, 5_001), 1_234)?,
        // Stopped before anything was heard: a part of the pause.
        run(&one, dir.path(), (0, 0), 100)?,
        run(&one, dir.path(), (500, 4_096), 11)?,
    ];
    assert_eq!(files(dir.path())?, 4);
    let done = join(runs, &title(), false, Spec::default(), &Progress::default())?;
    let done = done.context("Nothing was recorded")?;
    let mut want = part(&a, 0, 6_000);
    want.extend(vec![0.; 1_234 * 2]);
    want.extend(part(&b, 3_000, 5_001));
    want.extend(vec![0.; 111 * 2]);
    want.extend(part(&a, 500, 4_096));
    same(&read(&done.path)?, &want);
    same(&taped(&done)?, &want);
    assert_eq!((done.frames, done.skipped), (want.len() as u64 / 2, 0));
    assert_eq!((done.runs, done.holes.len()), (3, 0));
    // One file is left of all of them.
    assert_eq!(files(dir.path())?, 1);
    assert!(done.path.ends_with("Evening master 1.wav"));
    // The project takes it like one run.
    let mut s = song(1, 0)?;
    let k = s.add_recording("Evening", &done.tape, (0, done.frames), &done.holes)?;
    assert_eq!(s.tracks[k].lane.clips[0].len, done.frames);
    Ok(())
}

#[test]
fn the_first_sound_may_come_in_a_later_run() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let quiet = {
        let mut s = song(1, 0)?;
        s.tracks[0].lane.mute = true;
        s
    };
    let loud = song(3, 2_000)?;
    let runs = |wait| -> Result<Vec<Run>> {
        Ok(vec![
            run(&quiet, dir.path(), (0, 3_000), 0)?,
            run(&loud, dir.path(), (0, 8_000), wait)?,
        ])
    };
    let free = Progress::default();
    let done = join(runs(700)?, &title(), true, Spec::default(), &free)?;
    let done = done.context("Nothing was recorded")?;
    // Noise may begin with a frame or two that nobody hears.
    let want = 3_000 + 700 + 2_000;
    assert!((want..want + 4).contains(&done.skipped), "{}", done.skipped);
    assert_eq!(done.frames, 3_000 + 700 + 8_000);
    let (file, tape) = (read(&done.path)?, taped(&done)?);
    assert!(file[..] == tape[done.skipped as usize * 2..]);
    // Silence alone makes no file, and leaves none.
    let before = files(dir.path())?;
    let still = vec![
        run(&quiet, dir.path(), (0, 3_000), 0)?,
        run(&quiet, dir.path(), (0, 1_000), 50)?,
    ];
    assert!(join(still, &title(), true, Spec::default(), &free)?.is_none());
    assert_eq!(files(dir.path())?, before);
    // Cancelled, every run is still there.
    let stop = Progress::default();
    stop.cancel();
    assert!(join(runs(0)?, &title(), false, Spec::default(), &stop).is_err());
    assert_eq!(files(dir.path())?, before + 2);
    Ok(())
}

#[test]
fn a_recording_is_called_like_an_export_and_never_replaces_a_file() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let s = song(4, 0)?;
    let facts = Facts {
        project: "Evening".into(),
        date: "2026-01-31".into(),
        ..Facts::default()
    };
    let named = |text: &str| -> Result<String> {
        let name = Name::Export(Scheme::read(text)?, Box::new(facts.clone()));
        let runs = vec![run(&s, dir.path(), (0, 2_000), 0)?];
        let done = join(runs, &name, false, Spec::default(), &Progress::default())?;
        let path = done.context("Nothing was recorded")?.path;
        Ok(path.file_name().context("no name")?.to_string_lossy().into())
    };
    assert_eq!(named("{date} {project} {take}")?, "2026-01-31 Evening 01.wav");
    assert_eq!(named("{date} {project} {take}")?, "2026-01-31 Evening 02.wav");
    // Without a take in the name there is a number behind it.
    assert_eq!(named("{project}")?, "Evening.wav");
    assert_eq!(named("{project}")?, "Evening 2.wav");
    assert_eq!(named("{project}")?, "Evening 3.wav");
    assert_eq!(files(dir.path())?, 5);
    Ok(())
}

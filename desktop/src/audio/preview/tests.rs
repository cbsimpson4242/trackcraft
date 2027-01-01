// SPDX-License-Identifier: GPL-3.0-or-later
use super::{super::device_tests::allocations, *};
use crate::{audio::instruments, session::bank};
use std::time::Instant;

fn track(seconds: u64, x: impl Fn(u64) -> f32) -> session::Track {
    let frames = 0..seconds * RATE as u64;
    let data: Vec<f32> = frames.flat_map(|n| [x(n), -x(n)]).collect();
    session::Track::whole("Source".into(), bank::keep(&data).unwrap())
}
fn session(t: session::Track) -> Session {
    let mut s = Session {
        tracks: vec![t],
        master: 1.,
        bpm: 120.into(),
        ..Session::default()
    };
    s.tracks[0].lane.volume = 1.;
    s
}
/// Two seconds that do not repeat.
fn song() -> Session {
    session(track(3, |n| ((n * n) % 1009) as f32 / 4000.))
}
fn steady(level: f32) -> impl FnOnce() -> Result<Show> + Send {
    move || {
        Ok(Show {
            session: session(track(1, |_| level)),
            from: 0,
            frames: RATE as u64 / 2,
        })
    }
}
fn wait(b: &Booth, what: &str, ok: impl Fn(&Phase) -> bool) {
    let begun = Instant::now();
    while !ok(&b.phase()) {
        assert!(
            begun.elapsed() < Duration::from_secs(20),
            "never {what}: {:?}",
            b.phase()
        );
        thread::sleep(Duration::from_millis(1));
    }
}
const HALL: usize = 480;

#[test]
fn a_preview_joins_the_output_on_a_beat_and_nothing_else() -> Result<()> {
    let s = song();
    let play = |hear: bool| -> Result<Vec<Frame>> {
        let (mut p, mut out) = Playback::simulated(&s, 0, false, RATE)?;
        let mut all = vec![];
        for block in 0..200 {
            if hear && block == 3 {
                p.preview.level(0.5);
                p.preview.hear(steady(0.25), Some(p.clock()));
                wait(&p.preview, "ready", |x| *x == Phase::Sounding);
            }
            out.waits(HALL);
            all.extend(out.frames(HALL));
        }
        if hear {
            assert_eq!(p.preview.phase(), Phase::Ended);
            assert!((p.preview.heard() - 0.5).abs() < 0.001);
        }
        Ok(all)
    };
    let (dry, wet) = (play(false)?, play(true)?);
    let beat = RATE as usize / 2;
    assert_eq!(dry[..beat], wet[..beat], "too early");
    let added = |i: usize| wet[i][0] - dry[i][0];
    assert!((added(beat) - 0.125).abs() < 1e-3, "{}", added(beat));
    assert!((added(beat + 9000) - 0.125).abs() < 1e-3);
    assert_eq!(dry[beat * 2 + 1..], wet[beat * 2 + 1..], "too long");
    Ok(())
}

#[test]
fn a_preview_is_in_no_export_and_leaves_the_session_alone() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let s = song();
    let quiet = dir.path().join("quiet.wav");
    export(&s, &quiet)?;
    let before = serde_json::to_string(&s.tracks[0].lane)?;
    let (mut p, mut out) = Playback::simulated(&s, 0, false, RATE)?;
    p.preview.hear(steady(0.5), None);
    wait(&p.preview, "ready", |x| *x == Phase::Sounding);
    out.waits(HALL);
    out.frames(HALL);
    out.waits(HALL);
    let loud = out.frames(HALL);
    assert!(loud.iter().any(|f| f[0] > 0.45), "it sounds");
    let during = dir.path().join("during.wav");
    export(&s, &during)?;
    assert_eq!(std::fs::read(&quiet)?, std::fs::read(&during)?);
    assert_eq!(before, serde_json::to_string(&s.tracks[0].lane)?);
    Ok(())
}

#[test]
fn previews_replace_each_other_and_cost_the_callback_nothing() -> Result<()> {
    let (mut booth, mut port) = Booth::pair(RATE);
    let mut at = 0;
    let most = std::cell::Cell::new(0);
    let mut pull = |port: &mut Port, n: usize| {
        let mut out = vec![[0.; 2]; n];
        port.waits(n);
        let used = allocations(|| {
            port.drain(at);
            for (i, f) in out.iter_mut().enumerate() {
                *f = port.frame(at + i as u64);
            }
        });
        most.set(used.max(most.get()));
        at += n as u64;
        out
    };
    assert_eq!(booth.phase(), Phase::Idle);
    booth.hear(steady(0.5), None);
    wait(&booth, "ready", |x| *x == Phase::Sounding);
    assert!((pull(&mut port, 512)[300][0] - 0.5).abs() < 1e-3);
    booth.hear(steady(-0.5), None);
    wait(&booth, "ready", |x| *x == Phase::Sounding);
    // The first falls silent without a click, then the second begins.
    let mut all = vec![];
    (0..4).for_each(|_| all.extend(pull(&mut port, 512)));
    let leap = |w: &[Frame]| (w[1][0] - w[0][0]).abs();
    assert!(all[..512].windows(2).all(|w| leap(w) < 0.01));
    assert!((all[1000][0] + 0.5).abs() < 1e-3);
    booth.stop();
    assert_eq!(booth.phase(), Phase::Idle);
    let rest: Vec<_> = (0..4).flat_map(|_| pull(&mut port, 512)).collect();
    assert!(rest[512..].iter().all(|f| *f == [0.; 2]));
    assert_eq!(most.get(), 0, "the callback allocated");

    // What cannot be made says so, and one that ends is over.
    booth.hear(|| bail!("nothing there"), None);
    wait(&booth, "told", |x| {
        *x == Phase::Failed("nothing there".into())
    });
    booth.hear(steady(0.1), None);
    wait(&booth, "ready", |x| *x == Phase::Sounding);
    let begun = Instant::now();
    while booth.phase() != Phase::Ended {
        pull(&mut port, 512);
        assert!(begun.elapsed() < Duration::from_secs(20));
        thread::sleep(Duration::from_micros(200));
    }
    Ok(())
}

#[test]
fn notes_are_heard_through_an_instrument_at_any_rate() -> Result<()> {
    let make = || {
        let mut seq = session::Sequence::new(120, 4);
        seq.instrument = session::Instrument::Patch;
        seq.patch = Some(Box::new(instruments::Patch::new(
            instruments::Kind::Polysynth,
        )));
        seq.notes = vec![session::sequence::Note {
            tick: 0,
            key: 60,
            len: 480,
            velocity: 100,
            expression: Default::default(),
            ops: Default::default(),
        }];
        let t = session::sequence::instrument_track("Keys".into(), seq, 0, vec![])?;
        Ok(Show {
            session: session(t),
            from: 0,
            frames: RATE as u64,
        })
    };
    for rate in [44_100, 96_000] {
        let (mut booth, mut port) = Booth::pair(rate);
        booth.hear(make, None);
        wait(&booth, "ready", |x| *x == Phase::Sounding);
        let (mut loudest, mut at) = (0f32, 0);
        while booth.phase() != Phase::Ended {
            port.drain(at);
            for i in 0..256 {
                loudest = loudest.max(port.frame(at + i)[0].abs());
            }
            at += 256;
            thread::sleep(Duration::from_micros(100));
        }
        assert!(loudest > 0.02, "{rate}: {loudest}");
        assert!((booth.heard() - 1.).abs() < 0.01, "{}", booth.heard());
    }
    Ok(())
}

/// Where the beats are not evenly apart, the next one is where the song has it,
/// and so are those behind it that a late preview waits for.
#[test]
fn previews_begin_on_the_beats_of_a_song_that_winds() -> Result<()> {
    use session::tempo::{self, parts, Meter, Point};
    let mut s = session(track(12, |_| 0.));
    let point = |beat, bpm: f64, ramp| Point {
        at: parts(beat),
        bpm: bpm.into(),
        ramp,
    };
    let meter = |beat, over, under| Meter {
        at: parts(beat),
        over,
        under,
    };
    let points = [
        point(0., 200., true),
        point(4., 60., true),
        point(8., 170., false),
    ];
    s.retime(&points, &[meter(0., 4, 4), meter(4., 3, 8)])?;
    let map = s.sections();
    let (mut p, mut out) = Playback::simulated(&s, 0, false, RATE)?;
    let mut at = 0;
    for beats in [1., 3., 5.] {
        // Half a beat ahead of it.
        let goal = tempo::frame(&map, beats - 0.5);
        while at + HALL as u64 <= goal {
            out.waits(HALL);
            assert!(out.frames(HALL).iter().all(|f| *f == [0.; 2]), "{beats}");
            at += HALL as u64;
        }
        let (first, later, _) = beat(&p.clock());
        let want: Vec<u64> = (0..=BEATS)
            .map(|i| tempo::frame(&map, beats + i as f64))
            .collect();
        assert_eq!(first, want[0]);
        for (a, b) in later.iter().zip(&want[1..]) {
            assert!(a.abs_diff(*b) <= 1, "{later:?} {want:?}");
        }
        p.preview.hear(steady(0.25), Some(p.clock()));
        wait(&p.preview, "ready", |x| *x == Phase::Sounding);
        let mut heard = vec![];
        while p.preview.phase() != Phase::Ended {
            out.waits(HALL);
            heard.extend(out.frames(HALL));
            assert!(heard.len() < 3 * RATE as usize);
        }
        let begun = heard.iter().position(|f| f[0].abs() > 0.1).unwrap() as u64;
        assert!(
            (at + begun).abs_diff(want[0]) < 200,
            "{} {want:?}",
            at + begun
        );
        at += heard.len() as u64;
    }
    Ok(())
}

/// What is stretched to the tempo is heard before it is written, and it is what
/// will be written.
#[test]
fn a_stretched_preview_is_made_as_it_plays() -> Result<()> {
    use session::{
        elastic::Edit,
        stretch::{Hold, Mode, Progress},
    };
    let _hold = Hold::new();
    let source = || {
        let tone = |n: u64| ((n * 440 % u64::from(RATE)) as f32 / RATE as f32 - 0.5) * 0.3;
        let hit = |n: u64| (-((n % 24_000) as f32) / 900.).exp() * 0.5;
        session(track(3, move |n| tone(n) + hit(n) * if n % 3 == 0 { 1. } else { -1. }))
    };
    for mode in Mode::ALL {
        if mode == Mode::Mix {
            // It is heard as another mode until it is written.
            continue;
        }
        let made = |progress: &Progress| -> Result<Session> {
            let mut s = source();
            let edits = [Edit::Mode(mode), Edit::Fit(4.5)];
            s.adopt(s.warped(0, 0, &edits, progress)?)?;
            Ok(s)
        };
        let (now, later) = (made(&Progress::default())?, made(&Progress::later())?);
        let media = later.tracks[0].media.clone();
        assert!(media.pending());
        let frames = later.tracks[0].lane.clips[0].len;
        assert_eq!(frames, 108_000);
        let mut graph = Graph::new(&now, 0, false)?;
        let (mut want, mut buf) = (vec![], [[0.; 2]; BLOCK]);
        while want.len() < frames as usize {
            let n = graph.step(&mut buf)?;
            want.extend_from_slice(&buf[..n]);
        }
        let (mut booth, mut port) = Booth::pair(RATE);
        booth.hear(
            move || {
                Ok(Show {
                    session: later,
                    from: 0,
                    frames,
                })
            },
            None,
        );
        wait(&booth, "ready", |x| *x == Phase::Sounding);
        let mut heard = vec![];
        while heard.len() < frames as usize {
            port.waits(64);
            port.drain(heard.len() as u64);
            let at = heard.len() as u64;
            heard.extend((0..64).map(|i| port.frame(at + i)));
        }
        assert!(media.pending(), "{mode:?} waited until it was written");
        // The last twentieth of a second fades.
        let end = frames as usize - 2_400;
        assert!(heard[..end] == want[..end], "{mode:?}");
        assert!(heard[..end].iter().any(|f| f[0].abs() > 0.1), "{mode:?}");
    }
    Ok(())
}

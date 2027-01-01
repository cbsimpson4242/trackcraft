// SPDX-License-Identifier: GPL-3.0-or-later
//! What a split makes of a project. How well the parts are told apart is in
//! `tests`.
use super::{
    hook::Hook,
    place::{Order, Plan, What},
    tests::{rounded, track},
    *,
};
use crate::{
    audio::{
        automation::{Curve, Param, Point, Shape},
        routing::Send,
        sound::{Kind, Module},
        tests::render,
    },
    session::{elastic::Edit, folders::Row, stretch::Progress, Clip, Session, Track, RATE},
};
use anyhow::Result;
use std::{path::Path, sync::Arc};

/// A little music with a hit in it, in 24 bits.
fn music(frames: usize) -> Vec<[f32; 2]> {
    let mut seed = 9u32;
    let x: Vec<[f32; 2]> = (0..frames)
        .map(|i| {
            let t = i as f64 / f64::from(RATE);
            let tone = |hz: f64| (std::f64::consts::TAU * hz * t).sin();
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let noise = f64::from(seed as i32) / f64::from(i32::MAX);
            let hit = noise * (-(t % 0.2) * 60.).exp() * 0.3;
            let y = tone(55.) * 0.2 + tone(330.) * 0.1 + hit;
            [y as f32, (y * 0.7 + tone(495.) * 0.05) as f32]
        })
        .collect();
    rounded(&x)
}
fn song(tracks: Vec<Track>) -> Session {
    Session {
        tracks,
        master: 1.,
        ..Session::default()
    }
}
pub(super) fn plain() -> Result<Session> {
    let mut s = song(vec![
        track("Loop", &music(24_000))?,
        track("Other", &music(12_000))?,
    ]);
    s.tracks[0].lane.volume = 1.;
    s.tracks[1].lane.mute = true;
    Ok(s)
}
fn order(what: What) -> Order {
    Order {
        what,
        ways: Ways::Four,
        quality: Quality::Fast,
    }
}
pub(super) fn run(s: &Session, what: What) -> Result<Session> {
    run_with(s, order(what), None)
}
pub(super) fn run_with(s: &Session, order: Order, hook: Option<&Hook>) -> Result<Session> {
    let dir = tempfile::tempdir()?;
    let plan: Arc<Plan> = Arc::new(s.split_plan(&order)?);
    let progress = Progress::default();
    let split = plan.run(hook, dir.path(), &progress)?;
    assert!(
        (95..=100).contains(&progress.percent()),
        "{}",
        progress.percent()
    );
    let mut new = s.clone();
    new.place_stems(&split)?;
    Ok(new)
}
pub(super) fn names(s: &Session) -> String {
    let all = s.outline(true).into_iter().map(|l| match l.row {
        Row::Track(i) => s.tracks[i].lane.name.clone(),
        Row::Folder(i) => format!("[{}]", s.folders[i].name),
    });
    all.collect::<Vec<_>>().join(" ")
}
fn file(s: &Session) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.tcs");
    s.save(&path, false).unwrap();
    std::fs::read(path).unwrap()
}
#[track_caller]
pub(super) fn near(a: &[f32], b: &[f32], most: f32) {
    assert_eq!(a.len(), b.len());
    let far = a.iter().zip(b).map(|(a, b)| (a - b).abs());
    let (at, far) = far
        .enumerate()
        .fold((0, 0f32), |x, y| if y.1 > x.1 { y } else { x });
    assert!(far <= most, "{far} at frame {}", at / 2);
}
/// What the clips of some tracks play of their media, added up.
fn added(s: &Session, tracks: std::ops::Range<usize>) -> Vec<f32> {
    let mut out = vec![0f32; s.tracks[0].media.frames as usize * 2];
    for t in &s.tracks[tracks] {
        for c in &t.lane.clips {
            let x = t.media.samples(c.offset, c.len).unwrap();
            let at = c.start as usize * 2;
            out[at..at + x.len()]
                .iter_mut()
                .zip(x)
                .for_each(|(a, b)| *a += b);
        }
    }
    out
}

#[test]
fn automation_in_slots_is_handed_over() -> Result<()> {
    use crate::session::launcher::{Rail, Sweep};
    let clip = |params: &[Param]| {
        let mut x = Sweep::new(4);
        let curve = |p: &Param| Curve {
            param: p.clone(),
            label: String::new(),
            points: vec![Point::new(0, 0.3, Shape::Linear)],
        };
        x.curves = params.iter().map(curve).collect();
        x
    };
    let mut old = plain()?;
    old.put_sweep(Rail::Track(0), 2, Some(clip(&[Param::Gain, Param::Volume])))?;
    let new = run(&old, What::Clips(vec![(0, 0)]))?;
    // What acts on all of them together is the folder's now, and the rest is
    // with each of them.
    let bus = Rail::Bus(new.folders[0].bus);
    assert_eq!(new.sweep(bus, 2), Some(&clip(&[Param::Volume])));
    for i in 1..5 {
        assert_eq!(new.sweep(Rail::Track(i), 2), Some(&clip(&[Param::Gain])));
    }
    assert_eq!(new.sweeps(Rail::Track(0)), old.sweeps(Rail::Track(0)));
    Ok(())
}

/// A delay with devices in its loop acts on all stems together, so that it
/// repeats and limits them as it did.
#[test]
fn a_loop_with_devices_goes_to_the_folder_whole() -> Result<()> {
    let mut old = plain()?;
    let mut delay = Module::new(Kind::PingPong);
    (delay.params[1], delay.params[2]) = (90., 0.);
    *delay.room(0).unwrap() = vec![Module::new(Kind::Saturator), Module::new(Kind::Eq)];
    let l = &mut old.tracks[0].lane;
    l.sound.enabled = true;
    l.sound.insert(None, delay)?;
    let new = run(&old, What::Clips(vec![(0, 0)]))?;
    let bus = new.routing.bus(new.folders[0].bus).unwrap();
    let have = &bus.effects.modules;
    let want = &old.tracks[0].lane.sound.modules[0];
    assert_eq!(have.len(), 1);
    assert_eq!((&have[0].params, have[0].chains[0].len()), (&want.params, 2));
    assert!(new.tracks[1..5].iter().all(|t| t.lane.sound.is_empty()));
    near(&render(&new)?, &render(&old)?, 2e-5);
    Ok(())
}

#[test]
fn stems_go_below_their_source_in_a_folder_of_its_name() -> Result<()> {
    let old = plain()?;
    let before = file(&old);
    let new = run(&old, What::Clips(vec![(0, 0)]))?;
    assert_eq!(names(&new), "Loop [Loop] Drums Bass Voice Rest Other");
    // Each says what it is.
    let marks: Vec<_> = new
        .types()
        .tracks
        .iter()
        .map(|t| t.as_ref().map(|t| t.sign()))
        .collect();
    let want = [None, Some("Dr"), Some("Ba"), Some("Vo"), Some("Ot"), None];
    assert_eq!(marks, want.map(|t| t.map(String::from)));
    // Only what is new and the clip that is silent now has changed.
    assert!(new.tracks[0].lane.clips[0].silent && !new.tracks[0].lane.mute);
    let mut source = new.tracks[0].lane.clone();
    source.clips[0].silent = false;
    source.look = old.tracks[0].lane.look;
    assert_eq!(source, old.tracks[0].lane);
    for t in &new.tracks[1..5] {
        assert_eq!(t.lane.clips.len(), 1);
        let (a, b) = (&t.lane.clips[0], &old.tracks[0].lane.clips[0]);
        assert_eq!((a.start, a.len, a.silent), (b.start, b.len, false));
    }
    // To the sample, and heard as it was.
    let source = old.tracks[0].media.samples(0, 24_000)?;
    assert!(added(&new, 1..5) == source);
    near(&render(&new)?, &render(&old)?, 2e-6);
    // The project it was is still that one, and the new one survives a file.
    assert!(file(&old) == before);
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("new.tcs");
    new.save(&path, false)?;
    let again = Session::open(&path)?;
    assert!(render(&again)? == render(&new)?);
    assert_eq!(names(&again), names(&new));
    Ok(())
}
#[test]
fn a_folder_does_what_the_source_track_did() -> Result<()> {
    let mut old = plain()?;
    let bus = old.routing.add("Echo")?;
    let l = &mut old.tracks[0].lane;
    (l.volume, l.pan) = (0.6, -0.4);
    l.routing.sends = vec![Send {
        bus,
        level: 0.5,
        pre: false,
    }];
    l.automation = vec![(0, 1.), (12_000, 0.2), (24_000, 1.)];
    let line = |a: f32, b: f32| {
        vec![
            Point::new(0, a, Shape::Linear),
            Point::new(20_000, b, Shape::Linear),
        ]
    };
    l.curves = vec![Curve {
        param: Param::Volume,
        label: String::new(),
        points: line(0.5, 0.1),
    }];
    let new = run(&old, What::Clips(vec![(0, 0)]))?;
    near(&render(&new)?, &render(&old)?, 2e-6);
    let bus = new.routing.bus(new.folders[0].bus).unwrap();
    assert_eq!((bus.gain, bus.pan, bus.sends.len()), (0.6, -0.4, 1));
    assert!(new.tracks[1..5].iter().all(|t| t.lane.volume == 1.));
    // Devices that a folder cannot have go to each of the tracks.
    old.tracks[0].lane.send = 0.3;
    let new = run(&old, What::Clips(vec![(0, 0)]))?;
    near(&render(&new)?, &render(&old)?, 1e-5);
    assert!(new.tracks[1..5]
        .iter()
        .all(|t| t.lane.volume == 0.6 && t.lane.send == 0.3));
    Ok(())
}
#[test]
fn fades_events_and_stretch_come_along() -> Result<()> {
    let mut old = plain()?;
    let c = &mut old.tracks[0].lane.clips[0];
    (c.start, c.offset, c.len) = (5_000, 2_000, 18_000);
    c.fade_in = Some((2_000, 4_000));
    c.fade_out = Some((16_000, 20_000));
    c.level.gain = 0.5;
    let new = run(&old, What::Clips(vec![(0, 0)]))?;
    near(&render(&new)?, &render(&old)?, 2e-6);
    // Its ends can still be pulled out.
    assert!(new.tracks[1].lane.clips[0].offset >= 2_000);

    // A clip that is stretched and turned is so in each of the stems.
    old.elastic(0, 0, Edit::Pitch(300))?;
    old.elastic(0, 0, Edit::Reverse)?;
    let source = old.tracks[0].lane.clips[0].clone();
    let new = run(&old, What::Clips(vec![(0, 0)]))?;
    for t in &new.tracks[1..5] {
        let c = &t.lane.clips[0];
        assert_eq!((c.start, c.len), (source.start, source.len));
        let (a, b) = (
            c.elastic.as_ref().unwrap(),
            source.elastic.as_ref().unwrap(),
        );
        assert_eq!(
            (a.cents(), a.reversed(), a.len()),
            (b.cents(), b.reversed(), b.len())
        );
        // It goes on being edited from the sound behind it.
        assert!(a.region().1 <= t.media.frames);
    }
    // The bass still leads, and nothing is empty.
    let (a, b) = (render(&new)?, render(&old)?);
    let level = |x: &[f32]| x.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>().sqrt();
    let off = level(&a.iter().zip(&b).map(|(a, b)| a - b).collect::<Vec<_>>());
    assert!(off < level(&b) * 0.35, "{} of {}", off, level(&b));
    let mut again = new.clone();
    again.elastic(1, 0, Edit::Reset)?;
    assert!(again.tracks[1].lane.clips[0]
        .elastic
        .as_ref()
        .is_none_or(|w| w.cents() == 0));
    Ok(())
}
#[test]
fn clips_with_events_keep_them() -> Result<()> {
    let old = crate::session::events::sample::busy()?;
    let i = old.tracks.iter().position(|t| t.lane.has_events()).unwrap();
    let clips: Vec<_> = (0..old.tracks[i].lane.clips.len())
        .filter(|&j| old.tracks[i].lane.clips[j].heard())
        .map(|j| (i, j))
        .collect();
    let new = run(&old, What::Clips(clips.clone()))?;
    for t in &new.tracks[i + 1..i + 5] {
        assert_eq!(t.lane.clips.len(), clips.len());
        for (c, &(_, j)) in t.lane.clips.iter().zip(&clips) {
            let b = &old.tracks[i].lane.clips[j];
            assert_eq!((c.start, c.offset, c.len), (b.start, b.offset, b.len));
            let (a, b) = (c.events().unwrap_or(&[]), b.events().unwrap_or(&[]));
            assert_eq!(a.len(), b.len());
            for (a, b) in a.iter().zip(b) {
                assert_eq!(
                    (a.start, a.len, &a.level.gain),
                    (b.start, b.len, &b.level.gain)
                );
            }
        }
    }
    let dir = tempfile::tempdir()?;
    new.save(&dir.path().join("a.tcs"), false)?;
    Session::open(&dir.path().join("a.tcs"))?;
    Ok(())
}
#[test]
fn marked_time_takes_only_what_is_in_it() -> Result<()> {
    let mut old = plain()?;
    old.tracks[1].lane.mute = false;
    let new = run(&old, What::Range(vec![0, 1], (6_000, 9_000)))?;
    assert_eq!(
        names(&new),
        "Loop [Loop] Drums Bass Voice Rest Other [Other] Drums Bass Voice Rest"
    );
    let parts: Vec<_> = new.tracks[0]
        .lane
        .clips
        .iter()
        .map(|c| (c.start, c.len, c.silent))
        .collect();
    assert_eq!(
        parts,
        [
            (0, 6_000, false),
            (6_000, 3_000, true),
            (9_000, 15_000, false)
        ]
    );
    assert_eq!(new.tracks[1].lane.clips[0].start, 6_000);
    near(&render(&new)?, &render(&old)?, 4e-6);
    // Nothing is there, or nothing that can be taken apart.
    assert!(old
        .split_plan(&order(What::Range(vec![0], (50_000, 60_000))))
        .is_err());
    let notes = crate::session::pattern(120., vec![(0, 60, 100)])?;
    let s = song(vec![notes]);
    let e = s
        .split_plan(&order(What::Clips(vec![(0, 0)])))
        .err()
        .unwrap();
    assert!(e.to_string().contains("Bounce it first"), "{e}");
    Ok(())
}
#[test]
fn a_split_finds_its_clips_again_or_changes_nothing() -> Result<()> {
    let old = plain()?;
    let dir = tempfile::tempdir()?;
    let plan = Arc::new(old.split_plan(&order(What::Clips(vec![(0, 0)])))?);
    let split = plan.run(None, dir.path(), &Progress::default())?;
    // The track went down, and the clip further on.
    let mut moved = old.clone();
    moved.tracks.swap(0, 1);
    moved.tracks[1].lane.clips[0].start = 7_000;
    assert_eq!(moved.split_again(&plan)?.what, What::Clips(vec![(1, 0)]));
    moved.place_stems(&split)?;
    assert_eq!(names(&moved), "Other Loop [Loop] Drums Bass Voice Rest");
    assert!(moved.tracks[2..]
        .iter()
        .all(|t| t.lane.clips[0].start == 7_000));
    // The clip was trimmed, or is gone.
    let mut other = old.clone();
    other.tracks[0].lane.clips[0].len -= 1;
    let before = file(&other);
    assert!(other
        .place_stems(&split)
        .unwrap_err()
        .to_string()
        .contains("changed meanwhile"));
    assert!(file(&other) == before);
    // What a file says about it is an order that this project understands.
    let waiting = vec![old.split_again(&plan)?];
    let mut kept = old.clone();
    kept.stems.waiting = waiting.clone();
    let path = dir.path().join("a.tcs");
    kept.save(&path, false)?;
    assert_eq!(Session::open(&path)?.stems.waiting, waiting);
    assert!(file(&old).len() < file(&kept).len());
    Ok(())
}

/// A program for the tests, as somebody might write it.
fn program(dir: &Path, body: &str) -> Result<Hook> {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join("split");
    let text = format!("#!/bin/sh\n{body}\n");
    crate::audio::tests::write_program(&path, text.as_bytes())?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))?;
    Ok(Hook::new(path))
}
#[test]
fn a_program_of_the_users_own_can_do_it() -> Result<()> {
    let old = plain()?;
    let dir = tempfile::tempdir()?;
    let what = || order(What::Clips(vec![(0, 0)]));
    // It hands the source on as each of the parts.
    let copies = "in=$1; out=$2; shift 2; for n; do cp \"$in\" \"$out/$n.wav\"; done";
    let hook = program(dir.path(), copies)?;
    let new = run_with(&old, what(), Some(&hook))?;
    let source = old.tracks[0].media.samples(0, 24_000)?;
    for t in &new.tracks[1..5] {
        assert!(t.media.samples(t.lane.clips[0].offset, 24_000)? == source);
    }
    let fails = |body: &str, says: &str| -> Result<()> {
        let mut hook = program(dir.path(), body)?;
        hook.least = std::time::Duration::from_millis(400);
        hook.per_second = Default::default();
        let e = run_with(&old, what(), Some(&hook)).err().unwrap();
        assert!(format!("{e:#}").contains(says), "{e:#}");
        Ok(())
    };
    fails("echo no memory left >&2; exit 3", "no memory left")?;
    fails("exit 1", "It did not say why")?;
    fails("true", "left no file drums.wav")?;
    fails(
        &format!("{copies}; rm \"$out/voice.wav\""),
        "left no file voice.wav",
    )?;
    fails(&format!("{copies}; echo x > \"$out/bass.wav\""), "bass.wav")?;
    fails(
        &format!("{copies}; ln -sf \"$in\" \"$out/rest.wav\""),
        "left no file rest.wav",
    )?;
    let began = std::time::Instant::now();
    fails("sleep 30 & sleep 30", "was not done after")?;
    assert!(began.elapsed().as_secs() < 10);
    // Another length and another rate.
    let wrong = |name: &str, rate: u32, frames: u32| -> Result<String> {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: rate,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let path = dir.path().join(name);
        let mut w = hound::WavWriter::create(&path, spec)?;
        (0..frames).try_for_each(|_| w.write_sample(0i16))?;
        w.finalize()?;
        Ok(format!(
            "{copies}; cp {} \"$out/drums.wav\"",
            path.display()
        ))
    };
    fails(
        &wrong("short.wav", RATE, 23_999)?,
        "has 23999 frames instead of 24000",
    )?;
    fails(
        &wrong("slow.wav", 44_100, 24_000)?,
        "has 44100 Hz instead of 48000 Hz",
    )?;
    // One channel in whole numbers is fine.
    let hook = program(dir.path(), &wrong("mono.wav", RATE, 24_000)?)?;
    let new = run_with(&old, what(), Some(&hook))?;
    assert!(new.tracks[1].media.peaks.iter().all(|p| *p == 0.));
    // Nothing is left behind.
    let rest = std::fs::read_dir(dir.path())?.flatten();
    assert!(rest
        .into_iter()
        .all(|f| !f.file_name().to_string_lossy().starts_with(".split")));
    assert!(super::hook::check(Path::new("split")).is_err());
    assert!(super::hook::check(&dir.path().join("mono.wav")).is_err());
    Ok(())
}
#[test]
fn a_program_stops_with_the_split() -> Result<()> {
    let old = plain()?;
    let dir = tempfile::tempdir()?;
    let begun = dir.path().join("begun");
    let hook = program(dir.path(), &format!("touch {}; sleep 30", begun.display()))?;
    let plan = Arc::new(old.split_plan(&order(What::Clips(vec![(0, 0)])))?);
    let progress = Progress::default();
    std::thread::scope(|s| {
        let work = s.spawn(|| plan.run(Some(&hook), dir.path(), &progress).map(drop));
        crate::audio::tests::wait("it never began", || begun.exists());
        progress.cancel();
        let e = work.join().unwrap().unwrap_err();
        assert!(e.to_string().contains("Cancelled"));
    });
    Ok(())
}
#[test]
fn unused_clips_and_clips_shorter_than_a_window_work() -> Result<()> {
    let mut old = plain()?;
    old.tracks[0].lane.clips[0].len = 3;
    let one = old.tracks[0].lane.clips[0].clone();
    old.tracks[0].lane.clips.push(Clip {
        start: 9_000,
        offset: 23_990,
        len: 10,
        ..one
    });
    let new = run(&old, What::Clips(vec![(0, 0), (0, 1)]))?;
    near(&render(&new)?, &render(&old)?, 2e-6);
    Ok(())
}
/// A track with notes hands over its audio alone, and the notes stay.
#[test]
fn audio_beside_notes_is_split_and_the_notes_stay() -> Result<()> {
    let notes = (0..4).map(|i| (i * 4, 48 + i * 3, 90)).collect();
    let mut keys = crate::session::synth(120, notes, crate::session::Voice::Saw, 0)?;
    keys.adopt()?;
    for past in [false, true] {
        let mut old = plain()?;
        let mut t = crate::audio::mixed_tests::joined(keys.clone(), old.tracks[0].clone())?;
        t.lane.name = "Loop".into();
        (t.lane.volume, t.lane.pan) = (0.6, -0.4);
        let mut quiet = Module::new(Kind::Gain);
        (quiet.id, quiet.on, quiet.params[0]) = (1, true, -9.);
        t.lane.sound.enabled = true;
        t.lane.sound.modules.push(quiet);
        let find = |t: &Track, keys| t.lane.clips.iter().position(|c| t.keys(c) == keys);
        let audio = find(&t, false).unwrap();
        t.lane.clips[audio].past = past;
        old.tracks[0] = t;
        let first = &old.tracks[0];
        let played = find(first, true).unwrap();
        let why = old.split_plan(&order(What::Clips(vec![(0, played)])));
        assert!(why.err().unwrap().to_string().contains("Bounce it first"));
        // The same for the clip and for the time that it lies in.
        let c = &first.lane.clips[audio];
        let time = What::Range(vec![0], (c.start, c.end()));
        for what in [What::Clips(vec![(0, audio)]), time] {
            let new = run(&old, what)?;
            assert_eq!(names(&new), "Loop [Loop] Drums Bass Voice Rest Other");
            near(&render(&new)?, &render(&old)?, 1e-5);
            let source = &new.tracks[0];
            for c in &source.lane.clips {
                assert_eq!(c.silent, !source.keys(c));
            }
            assert_eq!(source.lane.sequence, first.lane.sequence);
            // What they are made of is audio, and has no notes with it.
            for t in &new.tracks[1..5] {
                assert!(!t.takes_notes() && t.tape.is_none());
                let c = &t.lane.clips[0];
                assert!(!c.audio && c.past == past);
            }
            let file = saved(&new)?;
            assert!(render(&Session::open(&file.1)?)? == render(&new)?);
        }
    }
    Ok(())
}
/// The project as a file, which lasts as long as its folder.
fn saved(s: &Session) -> Result<(tempfile::TempDir, std::path::PathBuf)> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("new.tcs");
    s.save(&path, false)?;
    Ok((dir, path))
}

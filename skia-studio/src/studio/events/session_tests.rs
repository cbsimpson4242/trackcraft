// SPDX-License-Identifier: GPL-3.0-or-later
//! A whole session with events, in a second process that is killed: two takes
//! are recorded from a simulated input, comped, sliced and quantized with keys,
//! and saved. What is opened afterwards is the same, and is exported the same.
use super::*;
use crate::studio::shell_tests::{key, see};
use std::process::{Command, Stdio};

const ROOM: &str = "TRACKCRAFT_TEST_SESSION";

fn work(dir: &Path) -> Result<()> {
    let mut r = Rig::new(vec![track("Voice", 1, |_| 0.)])?;
    r.now.session.tracks[0].lane.clips = vec![Clip::blank()];
    r.arm(&[0])?;
    for _ in 0..2 {
        r.cursor = 0;
        r.toggle_record()?;
        r.until(192_000)?;
        r.finish()?;
    }
    assert_eq!(takes(&r, 0, 0), 2);
    let settle = |r: &mut Rig| -> Result<()> {
        let until = Instant::now() + Duration::from_secs(60);
        loop {
            r.app.tick()?;
            if !r.app.wave_active() && !r.app.events_active() {
                see(&mut r.app);
                return Ok(());
            }
            assert!(Instant::now() < until, "{}", r.status);
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    let tap = |r: &mut Rig, k: &str| -> Result<()> {
        key(&mut r.app, k).with_context(|| k.to_owned())?;
        r.app.key_up(None)?;
        settle(r).with_context(|| k.to_owned())
    };
    let count = |r: &Rig| r.now.session.tracks[0].lane.clips[0].events().map_or(0, <[_]>::len);
    // The first take plays in the second bar.
    let p = Place::Clip(0);
    r.now.session.edit_takes(0, p, |t| {
        t.choose(48_000, 96_000, Some(0))?;
        Ok(vec![(48_000, 96_000)])
    })?;
    assert_eq!(count(&r), 3);
    r.action(Tab(Tab::Notes))?;
    settle(&mut r)?;
    assert!(r.events_shown());
    tap(&mut r, "Ctrl+A")?;
    let steps = r.undo.len();
    tap(&mut r, "C")?;
    assert!(count(&r) > 10, "{} events: {}", count(&r), r.status);
    tap(&mut r, "Ctrl+A")?;
    let starts = |r: &Rig| -> Vec<u64> {
        let c = &r.now.session.tracks[0].lane.clips[0];
        c.events().unwrap().iter().map(|e| e.start - c.offset + c.start).collect()
    };
    let before = starts(&r);
    tap(&mut r, "Q")?;
    assert_eq!(r.undo.len(), steps + 2);
    let grid = (r.wave.grid_beats() * BEAT as f64) as u64;
    assert!(starts(&r) != before && starts(&r).iter().all(|s| s % grid == 0));
    // Pieces of both takes are still known as such.
    let t = r.now.session.takes(0, p)?;
    assert!(t.regions().any(|r| r.2 == Some(0)) && t.regions().any(|r| r.2 == Some(1)));
    let path = dir.join("Song.tcs");
    r.save_named(path.to_str().unwrap())?;
    let until = Instant::now() + Duration::from_secs(60);
    while r.dirty() {
        assert!(Instant::now() < until, "{}", r.status);
        r.app.tick()?;
    }
    audio::export(&r.now.session, &dir.join("before.wav"))?;
    r.now.session.save(&dir.join("before.tcs"), false)?;
    // Whatever was done last is not saved. Then the lights go out.
    tap(&mut r, "V")?;
    std::fs::write(dir.join("ready"), b"")?;
    std::thread::sleep(Duration::from_secs(600));
    Ok(())
}

#[test]
fn a_session_with_events_survives_a_kill_and_exports_the_same() -> Result<()> {
    killed(work)
}
/// Do this in a second process, kill it, and look at what is left. For a test
/// that does nothing else.
pub(super) fn killed(work: fn(&Path) -> Result<()>) -> Result<()> {
    if let Some(dir) = std::env::var_os(ROOM) {
        return work(Path::new(&dir));
    }
    let dir = tempfile::tempdir()?;
    let at = |name: &str| dir.path().join(name);
    let name = std::thread::current().name().unwrap_or_default().to_owned();
    let mut child = Command::new(std::env::current_exe()?)
        .args(["--exact", &name, "--nocapture"])
        .env(ROOM, dir.path())
        .stdout(Stdio::null())
        .spawn()?;
    let until = Instant::now() + Duration::from_secs(240);
    while !at("ready").exists() {
        let ended = child.try_wait()?;
        if ended.is_some() || Instant::now() > until {
            let _ = child.kill();
            let _ = child.wait();
            anyhow::bail!("the session did not get to its end: {ended:?}");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    child.kill()?;
    child.wait()?;
    let read = |name: &str| std::fs::read(at(name));
    assert!(read("Song.tcs")? == read("before.tcs")?);
    let s = Session::open(&at("Song.tcs"))?;
    s.check_whole()?;
    s.save(&at("again.tcs"), false)?;
    assert!(read("again.tcs")? == read("before.tcs")?);
    for threads in [1, 8] {
        audio::pool::FORCED.set(threads);
        let done = audio::export(&s, &at("after.wav"));
        audio::pool::FORCED.set(0);
        done?;
        assert!(read("after.wav")? == read("before.wav")?, "{threads} threads");
        std::fs::remove_file(at("after.wav"))?;
    }
    Ok(())
}

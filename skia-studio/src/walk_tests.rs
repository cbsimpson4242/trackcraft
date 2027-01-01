// SPDX-License-Identifier: GPL-3.0-or-later
//! The shortest walks through the program as somebody uses it: the whole of it,
//! in an empty home, with keys alone and a sound card that is not there.
use super::tests::PROGRAM;
use crate::{
    audio::io::card_tests::card,
    display::outgoing::desk_tests::{Run, Sway, Xvfb},
    session::{Session, RATE},
};
use std::{
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

const MOST: Duration = Duration::from_secs(60);

/// The program in this home, with nothing to open.
fn program(home: &Path) -> Command {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args(["--exact", "--nocapture", "carry::tests::the_program_itself"])
        .env(PROGRAM, "1")
        .env("HOME", home)
        .env("LIBGL_ALWAYS_SOFTWARE", "1");
    for name in [
        "XDG_CONFIG_HOME",
        "XDG_CACHE_HOME",
        "XDG_DATA_HOME",
        "SDL_VIDEODRIVER",
        "ALSA_CONFIG_PATH",
    ] {
        command.env_remove(name);
    }
    command
}
/// A steady tone that the input of the card hears.
fn room(dir: &Path) {
    let one = |i: u32| (i as f32 * std::f32::consts::TAU / 100.).sin() / 4.;
    let all = (0..RATE).flat_map(|i| [one(i), one(i)]);
    let bytes: Vec<u8> = all.flat_map(f32::to_le_bytes).collect();
    std::fs::write(dir.join("room"), bytes).unwrap();
}
/// Wait until so many bytes have been recorded since.
fn recorded(takes: &Path, before: u64) {
    let end = Instant::now() + MOST;
    while size(takes) < before + 400_000 {
        assert!(Instant::now() < end, "nothing is recorded");
        std::thread::sleep(Duration::from_millis(20));
    }
}
fn size(takes: &Path) -> u64 {
    let all = std::fs::read_dir(takes).into_iter().flatten().flatten();
    all.map(|f| f.metadata().map_or(0, |m| m.len())).sum()
}
/// What `press` takes: names of keys as the X11 tool has them.
fn a_first_song(home: &Path, start: impl Fn() -> Run, mut press: impl FnMut(&[&str])) {
    let takes = home.join("Music/TrackCraft/Takes");
    let song = home.join("Music/TrackCraft/Skia/song.tcs");
    let mut app = start();
    app.until("STATUS Type to search");
    // The first card is an empty project.
    press(&["Return"]);
    app.until("STATUS Empty");
    press(&["r"]);
    app.until("STATUS Recording");
    recorded(&takes, 0);
    press(&["r"]);
    app.until("STATUS 1 take kept");
    press(&["ctrl+s", "s", "o", "n", "g", "Return"]);
    app.until("STATUS Saved");
    let first = Session::open(&song).unwrap();
    assert_eq!(first.tracks.len(), 1);
    let before = size(&takes);
    press(&["r"]);
    app.until("STATUS Recording");
    recorded(&takes, before);
    app.kill();
    drop(app);

    let mut app = start();
    app.until("STATUS Type to search");
    press(&["Return"]);
    let said = app.until("STATUS Recovered");
    assert!(said.contains("1 recording"), "{said}");
    press(&["ctrl+s"]);
    app.until("STATUS Saved");
    let both = Session::open(&song).unwrap();
    assert_eq!(both.tracks.len(), 2);
    for t in &both.tracks {
        // Heard, and as long as it was recorded for.
        let c = &t.lane.clips[0];
        assert!(c.len > RATE as u64 / 4, "{}", c.len);
        let sound = t.media.samples(c.offset, c.len).unwrap();
        let loudest = sound.iter().fold(0f32, |m, x| m.max(x.abs()));
        assert!((loudest - 0.25).abs() < 0.01, "{loudest}");
    }
}
fn home() -> Option<(tempfile::TempDir, PathBuf)> {
    let home = tempfile::tempdir().unwrap();
    let dir = card(home.path())?;
    room(&dir);
    Some((home, dir))
}

#[test]
fn a_first_song_is_recorded_saved_and_recovered_on_x11() {
    let (Some(x), Some((home, _))) = (Xvfb::open("1500x950x24"), home()) else {
        return;
    };
    let start = || {
        let mut command = program(home.path());
        command
            .env("DISPLAY", &x.name)
            .env("TRACKCRAFT_DISPLAY", "x11");
        let app = Run::start(&mut command).unwrap();
        x.tool("search --sync --onlyvisible --name TrackCraft windowfocus");
        app
    };
    a_first_song(home.path(), start, |keys| {
        for key in keys {
            x.tool(&format!("key {key} sleep 0.2"));
        }
    });
}
#[test]
fn a_first_song_is_recorded_saved_and_recovered_on_wayland() {
    let (Some(mut w), Some((home, _))) = (Sway::sized(1500, 950), home()) else {
        return;
    };
    let mut hand = std::mem::replace(
        &mut w.hand,
        Run::start(&mut Command::new("true")).unwrap(),
    );
    let start = || {
        let mut command = program(home.path());
        command
            .env("TRACKCRAFT_DISPLAY", "wayland")
            .env_remove("DISPLAY");
        w.run(&mut command)
    };
    a_first_song(home.path(), start, |keys| {
        for key in keys {
            let (ctrl, key) = match key.strip_prefix("ctrl+") {
                Some(key) => (true, key),
                None => (false, *key),
            };
            let code = match key {
                "Escape" => 1,
                "Return" => 28,
                "r" => 19,
                "s" => 31,
                "o" => 24,
                "n" => 49,
                "g" => 34,
                _ => unreachable!("{key}"),
            };
            if ctrl {
                hand.says("press 29");
                hand.says("mods 4");
            }
            hand.says(&format!("key {code}"));
            if ctrl {
                hand.says("release 29");
                hand.says("mods 0");
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    });
}

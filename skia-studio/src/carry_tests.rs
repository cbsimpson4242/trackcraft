// SPDX-License-Identifier: GPL-3.0-or-later
//! The whole program, on display systems of its own: a clip is dragged with the
//! pointer into another program, which reads the file that it gets.
use super::*;
use crate::{
    bridge::Action,
    display::outgoing::desk_tests::{Run, Sway, Xvfb},
    session::{create, Clip, Session},
    studio::Studio,
};
use std::{cell::RefCell, process::Command};

pub const PROGRAM: &str = "TRACKCRAFT_TEST_PROGRAM";
const LEN: u64 = 480_000;

fn ramp(i: u64) -> [f32; 2] {
    [(i + 1) as f32 / 1e6, -((i + 1) as f32) / 2e6]
}
/// Two clips in a row that show parts of one recording.
fn project(dir: &Path) -> PathBuf {
    let track = create("Voice".into(), |w| {
        (0..LEN).try_for_each(|i| ramp(i).iter().try_for_each(|x| Ok(w.write_sample(*x)?)))
    });
    let mut track = track.unwrap();
    let clip = |start, offset, len| Clip {
        start,
        offset,
        len,
        ..Clip::default()
    };
    track.lane.clips = vec![clip(0, 1_000, 200_000), clip(240_000, 250_000, 100_000)];
    let s = Session {
        tracks: vec![track],
        bpm: 120.into(),
        master: 1.,
        ..Session::default()
    };
    let path = dir.join("Song.tcs");
    s.save(&path, false).unwrap();
    path
}
/// The program with a home of its own. This is the test program once more.
fn program(dir: &Path) -> Command {
    let path = std::any::type_name::<Said>();
    let path = path
        .split_once("::")
        .unwrap()
        .1
        .rsplit_once("::")
        .unwrap()
        .0;
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .arg(project(dir))
        .arg(format!("{path}::the_program_itself"))
        .args(["--exact", "--nocapture"])
        .env(PROGRAM, "1")
        .env("HOME", dir)
        .env("LIBGL_ALWAYS_SOFTWARE", "1");
    for name in [
        "XDG_CONFIG_HOME",
        "XDG_CACHE_HOME",
        "XDG_DATA_HOME",
        "SDL_VIDEODRIVER",
    ] {
        command.env_remove(name);
    }
    command
}
/// Where plug-ins that are approved are noted down, below the home.
pub const APPROVED: &str = ".config/trackcraft";
/// Not a test by itself.
#[test]
fn the_program_itself() {
    if std::env::var_os(PROGRAM).is_some() {
        println!();
        let path = std::env::args_os().nth(1).map(PathBuf::from);
        // Started with nothing, as from a menu.
        let path = path.filter(|p| p != Path::new("--exact"));
        // What is approved stands in the home of this run.
        if let Some(home) = std::env::var_os("HOME") {
            crate::audio::plugins::use_config_everywhere(Path::new(&home).join(APPROVED));
        }
        crate::run(path).unwrap();
    }
}

#[derive(Default)]
struct Said {
    status: String,
    clip: Option<(i32, i32)>,
    event: Option<(i32, i32)>,
    steps: usize,
    half: u64,
    tour: Option<&'static str>,
}
thread_local!(static SAID: RefCell<Said> = RefCell::default());

/// The program says what is on show, wherever it changes.
pub fn tell(app: &Studio, screens: &Screens) {
    if std::env::var_os(PROGRAM).is_none() {
        return;
    }
    SAID.with_borrow_mut(|said| {
        if said.status != app.status {
            said.status.clone_from(&app.status);
            println!("STATUS {}", app.status);
        }
        let steps = app.undo_steps();
        if said.steps != steps {
            said.steps = steps;
            println!("STEPS {steps}");
        }
        if said.tour != app.tour_at() {
            said.tour = app.tour_at();
            println!("TOUR {}", said.tour.unwrap_or("is over"));
        }
        if said.half != app.half() {
            said.half = app.half();
            println!("HALF {}", said.half);
        }
        let clip = app
            .hits
            .iter()
            .find(|h| matches!(h.action, Action::Clip(0, 0)));
        let id = app.window_focus();
        let unit = screens.point(id);
        let (left, top) = match screens.wayland() {
            true => (0, 0),
            false => screens.window_of(id).unwrap().position(),
        };
        let place = |x: f32, y: f32| (left + (x * unit) as i32, top + (y * unit) as i32);
        // Below its name, and away from its edges.
        let clip = clip.map(|h| place(h.x + 60., h.y + h.h * 0.6));
        let event = app.second_event().map(|(x, y)| place(x, y));
        for (name, at, old) in [
            ("CLIP", clip, &mut said.clip),
            ("EVENT", event, &mut said.event),
        ] {
            if let Some((x, y)) = at.filter(|at| *old != Some(*at)) {
                *old = at;
                println!("{name} {x} {y}");
            }
        }
    });
}
fn clip(app: &mut Run) -> (i32, i32) {
    spot(app, "CLIP ")
}
/// Where the program said last that something is.
pub fn spot(app: &mut Run, name: &str) -> (i32, i32) {
    let all = app.all();
    let last = all.iter().rev().find_map(|l| l.strip_prefix(name));
    let (x, y) = last.expect("its place").split_once(' ').unwrap();
    (x.parse().unwrap(), y.parse().unwrap())
}
/// Nothing moves any more.
fn rest(app: &mut Run) {
    loop {
        let n = app.all().len();
        std::thread::sleep(Duration::from_millis(700));
        if app.all().len() == n {
            return;
        }
    }
}
fn file(to: &mut Run) -> Vec<PathBuf> {
    let got = to.got();
    let plain = |l: &String| l.strip_prefix("file://").unwrap().replace("%20", " ");
    got.iter().map(|l| plain(l).into()).collect()
}
fn heard(path: &Path) -> Vec<[f32; 2]> {
    let wav = hound::WavReader::open(path).unwrap();
    let all: Vec<f32> = wav.into_samples().map(|x| x.unwrap()).collect();
    all.as_chunks::<2>().0.to_vec()
}
fn is_part(path: &Path, from: u64, to: u64) {
    let want: Vec<_> = (from..to).map(ramp).collect();
    assert!(heard(path) == want, "{}", path.display());
}

#[test]
fn a_clip_is_dragged_out_of_the_program_on_x11() {
    let Some(x) = Xvfb::open("1900x900x24") else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let mut command = program(dir.path());
    command
        .env("DISPLAY", &x.name)
        .env("TRACKCRAFT_DISPLAY", "x11");
    let mut app = Run::start(&mut command).unwrap();
    app.until("CLIP");
    // Without a window manager somebody has to say who gets the keys. The window
    // stands in the middle and is 1440 wide.
    x.tool("search --onlyvisible --name TrackCraft windowfocus");
    let mut to = x.receiver("accept", &["1690", "300"]);
    rest(&mut app);
    let (cx, cy) = clip(&mut app);
    let press = format!("mousemove {cx} {cy} mousedown 1 sleep 0.1");
    let leave = |app: &mut Run| {
        // Two presses in a row would be a double click.
        rest(app);
        x.tool(&press);
        x.tool(&format!(
            "mousemove {} {cy} sleep 0.1 mousemove 1660 {cy}",
            cx + 40
        ));
        x.tool("mousemove 1750 350 sleep 0.1 mousemove 1760 360");
        app.until("STATUS Let go");
    };
    leave(&mut app);
    x.tool("mouseup 1");
    app.until("STATUS Handed over 1 file");
    to.until("DONE");
    let all = file(&mut to);
    let own = dir.path().join("Song dragged out");
    assert_eq!(all, [own.join("Song - Voice.wav")]);
    is_part(&all[0], 1_000, 201_000);
    // Escape, with the button still down.
    to.heard.clear();
    leave(&mut app);
    x.tool("key Escape");
    app.until("STATUS Cancelled");
    x.tool("mouseup 1");
    to.until("LEAVE");
    // Let go over nothing, some time later.
    rest(&mut app);
    x.tool(&press);
    x.tool("mousemove 1750 100 sleep 0.3 mousemove 1755 100 sleep 0.3 mouseup 1");
    app.until("STATUS Not handed over");
    rest(&mut app);
    assert!(
        !app.heard.iter().any(|l| l.starts_with("STEPS")),
        "{:?}",
        app.heard
    );
    // Out and in again, and let go there: the clip has moved, and that is all.
    rest(&mut app);
    x.tool(&press);
    x.tool("mousemove 1750 350 sleep 0.2");
    x.tool(&format!("mousemove {} {cy} sleep 0.1", cx + 90));
    x.tool(&format!("mousemove {} {cy} sleep 0.1 mouseup 1", cx + 100));
    app.until("STEPS 1");
    rest(&mut app);
    // As far as the pointer, give or take a line of the grid.
    let by = clip(&mut app).0 - cx;
    assert!((80..120).contains(&by), "by {by}: {:?}", app.heard);
    x.tool("key ctrl+z");
    app.until("STEPS 0");
    rest(&mut app);
    assert_eq!(clip(&mut app), (cx, cy));
    assert_eq!(to.got(), [""; 0]);
    // Both clips at once, and the first is the file that is there already.
    x.tool("key ctrl+a");
    leave(&mut app);
    x.tool("mouseup 1");
    app.until("STATUS Handed over 2 files");
    to.until("DONE");
    let both = file(&mut to);
    assert_eq!((both.len(), &both[0]), (2, &all[0]));
    is_part(&both[1], 250_000, 350_000);
    // By keyboard, over the clipboard.
    rest(&mut app);
    app.heard.retain(|l| l.starts_with("CLIP"));
    x.tool("key ctrl+k sleep 0.3 type copy as files");
    x.tool("sleep 0.3 key Return");
    app.until("STATUS 2 files on the clipboard");
    let mut r = x.receiver("clipboard", &["text/uri-list"]);
    r.until("DONE");
    assert_eq!(file(&mut r), both);
}
#[test]
fn a_clip_is_dragged_out_of_the_program_on_wayland() {
    let Some(mut w) = Sway::sized(2400, 900) else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let mut command = program(dir.path());
    command
        .env("TRACKCRAFT_DISPLAY", "wayland")
        .env_remove("DISPLAY");
    let mut app = w.run(&mut command);
    app.until("CLIP");
    let mut to = w.receiver(&["accept"]);
    rest(&mut app);
    let (cx, cy) = clip(&mut app);
    let step = Duration::from_millis(80);
    let mut hand = |all: &[&str]| {
        for line in all {
            w.hand.says(line);
            std::thread::sleep(step);
        }
    };
    let over = format!("move {cx} {cy}");
    let near = format!("move {} {cy}", cx + 40);
    let out = [
        over.as_str(),
        "down",
        &near,
        "move 1190 400",
        "move 1210 400",
        "move 1800 400",
        "move 1810 410",
    ];
    hand(&out);
    app.until("STATUS Let go");
    hand(&["up"]);
    app.until("STATUS Handed over 1 file");
    to.until("DONE");
    let all = file(&mut to);
    let own = dir.path().join("Song dragged out");
    assert_eq!(all, [own.join("Song - Voice.wav")]);
    is_part(&all[0], 1_000, 201_000);
    // The next press is heard at once. Out and in again it moves the clip.
    to.heard.clear();
    hand(&out);
    let (a, b) = (
        format!("move {} {cy}", cx + 90),
        format!("move {} {cy}", cx + 100),
    );
    hand(&[&a, &b, "up"]);
    app.until("STEPS 1");
    rest(&mut app);
    assert!(clip(&mut app).0 > cx + 50, "{:?}", app.heard);
    let tracks = app.heard.iter().any(|l| l.starts_with("STEPS 2"));
    assert!(
        !tracks,
        "its own file came back into the project: {:?}",
        app.heard
    );
    // And inside alone it is what it always was.
    let (cx, _) = clip(&mut app);
    let (from, to_) = (format!("move {cx} {cy}"), format!("move {} {cy}", cx + 100));
    let mid = format!("move {} {cy}", cx + 50);
    hand(&[&from, "down", &mid, &to_, "up"]);
    app.until("STEPS 2");
    assert_eq!(to.got(), [""; 0]);
}

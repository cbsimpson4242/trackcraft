// SPDX-License-Identifier: GPL-3.0-or-later
//! Files that go to other programs, on real display systems of their own: a
//! private X server, and a compositor without a screen. The programs that take
//! them are `tests/drops/x11.c` and `tests/drops/wayland.c`.
use super::{xcb::Ask, *};
use std::{
    io::{BufRead, BufReader, ErrorKind},
    process::{Child, ChildStdin, Command, Stdio},
};

const MOST: Duration = Duration::from_secs(20);
const SHORT: Patience = Patience {
    answer: Duration::from_millis(600),
    taking: Duration::from_millis(900),
};

/// Says that a test could not run, which is not the same as passing.
pub fn missing(what: &str) {
    eprintln!("NOT RUN: {what} is not installed, so nothing was dragged to another program");
}
/// Build one of the programs into a folder.
pub fn build(dir: &Path, name: &str) -> Option<PathBuf> {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/drops");
    let out = dir.join(name);
    let mut cc = Command::new("cc");
    cc.arg("-O1").arg("-o").arg(&out).arg("-I").arg(dir);
    cc.arg(source.join(format!("{name}.c")));
    if name == "wayland" {
        let all = "/usr/share/wayland-protocols/stable/xdg-shell/xdg-shell.xml";
        for (kind, file) in [
            ("client-header", "xdg-shell.h"),
            ("private-code", "xdg-shell.c"),
        ] {
            let made = Command::new("wayland-scanner")
                .args([kind, all])
                .arg(dir.join(file))
                .stderr(Stdio::null())
                .status();
            if !made.is_ok_and(|s| s.success()) {
                missing("wayland-scanner or wayland-protocols");
                return None;
            }
        }
        cc.arg(dir.join("xdg-shell.c")).arg("-lwayland-client");
    } else {
        cc.arg("-lX11");
    }
    assert!(cc.status().unwrap().success(), "{name}.c does not build");
    Some(out)
}
/// A program that ends with the test, and what it prints.
pub struct Run {
    child: Child,
    pub input: Option<ChildStdin>,
    lines: mpsc::Receiver<String>,
    pub heard: Vec<String>,
}
impl Run {
    pub fn start(command: &mut Command) -> std::io::Result<Self> {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let (tell, lines) = mpsc::channel();
        let out = BufReader::new(child.stdout.take().unwrap());
        std::thread::spawn(move || {
            for line in out.lines().map_while(Result::ok) {
                if tell.send(line).is_err() {
                    return;
                }
            }
        });
        Ok(Self {
            input: child.stdin.take(),
            child,
            lines,
            heard: vec![],
        })
    }
    /// Wait for a line that begins like this.
    pub fn until(&mut self, what: &str) -> String {
        self.told(what, |line| line.starts_with(what))
    }
    /// The same for a line that only ends with this.
    pub fn until_end(&mut self, what: &str) -> String {
        self.told(what, |line| line.ends_with(what))
    }
    fn told(&mut self, what: &str, is: impl Fn(&str) -> bool) -> String {
        let end = Instant::now() + MOST;
        loop {
            let rest = end.saturating_duration_since(Instant::now());
            match self.lines.recv_timeout(rest) {
                Ok(line) => {
                    self.heard.push(line.clone());
                    if is(&line) {
                        return line;
                    }
                }
                Err(e) => panic!("no {what} ({e}) after {:?}", self.heard),
            }
        }
    }
    /// The same, if it comes within this time.
    fn soon(&mut self, what: &str, most: Duration) -> bool {
        let end = Instant::now() + most;
        loop {
            let rest = end.saturating_duration_since(Instant::now());
            let Ok(line) = self.lines.recv_timeout(rest) else {
                return false;
            };
            self.heard.push(line.clone());
            if line.starts_with(what) {
                return true;
            }
        }
    }
    /// Everything that it printed so far.
    pub fn all(&mut self) -> Vec<String> {
        self.heard.extend(self.lines.try_iter());
        self.heard.clone()
    }
    /// The lines of what it got.
    pub fn got(&mut self) -> Vec<String> {
        let all = self.all();
        let got = all.iter().filter_map(|l| l.strip_prefix("LINE "));
        got.map(str::to_owned).collect()
    }
    pub fn says(&mut self, line: &str) {
        let input = self.input.as_mut().unwrap();
        writeln!(input, "{line}").unwrap();
        self.until("OK");
    }
    /// Holds the program still, as if it were busy, or lets it go on.
    pub fn hold(&self, still: bool) {
        let id = self.child.id().to_string();
        let how = if still { "-STOP" } else { "-CONT" };
        assert!(Command::new("kill").args([how, &id]).status().unwrap().success());
    }
    /// Without a word, as a crash or a power cut does it.
    pub fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
    pub fn ended(&mut self) -> bool {
        self.child.try_wait().unwrap().is_some()
    }
}
impl Drop for Run {
    fn drop(&mut self) {
        // Asked politely, a server removes its socket and lock file.
        let id = self.child.id().to_string();
        let _ = Command::new("kill").args(["-TERM", &id]).status();
        for _ in 0..100 {
            if self.ended() {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A private X server, and the programs on it.
pub struct Xvfb {
    _server: Run,
    pub name: String,
    _dir: tempfile::TempDir,
    receiver: PathBuf,
}
impl Xvfb {
    pub fn open(size: &str) -> Option<Self> {
        for tool in ["Xvfb", "xdotool"] {
            let there = Command::new(tool)
                .arg("version")
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            if there.is_err_and(|e| e.kind() == ErrorKind::NotFound) {
                missing(tool);
                return None;
            }
        }
        let mut server = Run::start(
            Command::new("Xvfb")
                .args(["-displayfd", "1", "-screen", "0", size])
                .args(["-nolisten", "tcp", "-noreset"])
                .stderr(Stdio::null()),
        )
        .unwrap();
        let name = format!(":{}", server.until("").trim());
        let dir = tempfile::tempdir().unwrap();
        let receiver = build(dir.path(), "x11")?;
        Some(Self {
            _server: server,
            name,
            _dir: dir,
            receiver,
        })
    }
    pub fn receiver(&self, mode: &str, more: &[&str]) -> Run {
        let mut command = Command::new(&self.receiver);
        command.arg(mode).args(more).env("DISPLAY", &self.name);
        let mut run = Run::start(&mut command).unwrap();
        if mode != "clipboard" {
            run.until("READY");
        }
        run
    }
    /// Move the pointer, press a button or a key.
    pub fn tool(&self, args: &str) {
        let done = Command::new("xdotool")
            .args(args.split(' '))
            .env("DISPLAY", &self.name)
            .status();
        assert!(done.unwrap().success(), "xdotool {args}");
    }
}
/// A way out of a display, with a window of its own at the upper left.
struct Source {
    out: Outgoing,
    own: Window,
    window: xcb::Xcb,
    heard: Vec<News>,
}
fn quiet() -> Wake {
    Arc::new(|| {})
}
impl Source {
    fn new(x: &Xvfb) -> Self {
        let window = xcb::Xcb::open(Some(&x.name)).unwrap();
        let (id, root) = (window.id(), word(&window));
        let ask = Ask::new(1, 0).words(&[id, root]).half(0).half(0);
        let ask = ask.half(200).half(200).half(0).half(1).word(0);
        window.tell(ask.word(1 << 1 | 1 << 9).words(&[0x203040, 1]));
        window.tell(Ask::new(8, 0).word(id));
        window.ask(Ask::new(43, 0));
        Self {
            out: Outgoing::x11(Some(&x.name), SHORT, quiet()).unwrap(),
            own: Window { number: id.into() },
            window,
            heard: vec![],
        }
    }
    fn until(&mut self, what: impl Fn(&News) -> bool) -> News {
        let end = Instant::now() + MOST;
        while Instant::now() < end {
            while let Some(n) = self.out.news() {
                self.heard.push(n.clone());
                if what(&n) {
                    return n;
                }
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        panic!("only heard {:?}", self.heard)
    }
    fn end(&mut self) -> End {
        match self.until(|n| matches!(n, News::End(_))) {
            News::End(e) => e,
            _ => unreachable!(),
        }
    }
    /// Press in the window and go out of it.
    fn leave(&mut self, x: &Xvfb) {
        x.tool("mousemove 100 100 mousedown 1");
        self.out.watch(vec![self.own]);
        x.tool("mousemove 150 100");
        x.tool("mousemove 250 300");
        self.until(|n| *n == News::Left);
        self.out.begin(picture(), None, false);
    }
}
/// The root window, from what the server said at the start.
fn word(x: &xcb::Xcb) -> u32 {
    let s = &x.setup;
    let vendor = usize::from(xcb::half(s, 24)).next_multiple_of(4);
    xcb::word(s, 40 + vendor + usize::from(s[29]) * 8)
}
fn picture() -> Option<Picture> {
    let pixels = [0x20, 0xc0, 0xf0, 0xff].repeat(40 * 20);
    Some(Picture {
        width: 40,
        height: 20,
        scale: 1.,
        pixels,
    })
}
fn two() -> Vec<PathBuf> {
    vec!["/tmp/a b.wav".into(), "/tmp/ü.mid".into()]
}
const WIDE: &str = "800x600x24";

#[test]
fn files_go_to_another_program_on_x11() {
    let Some(x) = Xvfb::open(WIDE) else { return };
    for mode in ["accept", "tall"] {
        let mut to = x.receiver(mode, &["400", "300"]);
        let mut s = Source::new(&x);
        s.leave(&x);
        s.out.files(two());
        x.tool("mousemove 480 380");
        s.until(|n| *n == News::Over(true));
        x.tool("mousemove 500 400");
        x.tool("mouseup 1");
        assert_eq!(s.end(), End::Taken, "{:?}", s.heard);
        to.until("DONE");
        assert_eq!(
            to.got(),
            ["file:///tmp/a%20b.wav", "file:///tmp/%C3%BC.mid"]
        );
        let all = to.all();
        assert_eq!(all[1], "ENTER 5");
        assert!(all.contains(&"TYPE text/uri-list".into()), "{all:?}");
        assert!(all.contains(&"TYPE text/plain".into()), "{all:?}");
        assert!(all.contains(&"OVER XdndActionCopy".into()), "{all:?}");
        // The picture is gone with the drag, and the next one finds all well.
        assert!(s.out.news().is_none());
    }
}
#[test]
fn a_drop_waits_for_files_that_are_still_written() {
    let Some(x) = Xvfb::open(WIDE) else { return };
    let mut to = x.receiver("accept", &["400", "300"]);
    let mut s = Source::new(&x);
    s.leave(&x);
    x.tool("mousemove 480 380 mouseup 1");
    // It is let go already, and the pointer goes elsewhere.
    s.out.look_around();
    x.tool("mousemove 700 100");
    // For as long as it would wait for the other program.
    std::thread::sleep(SHORT.taking);
    assert_eq!(s.out.news(), None);
    s.out.files(two());
    assert_eq!(s.end(), End::Taken);
    to.until("DONE");
    assert_eq!(to.got().len(), 2);
}
#[test]
fn a_flick_out_of_the_window_still_arrives() {
    let Some(x) = Xvfb::open(WIDE) else { return };
    let mut to = x.receiver("accept", &["400", "300"]);
    let mut s = Source::new(&x);
    x.tool("mousemove 100 100 mousedown 1");
    // Everything has happened before anybody looks.
    x.tool("mousemove 480 380 mouseup 1");
    s.out.watch(vec![s.own]);
    assert!(s.out.settle());
    s.until(|n| *n == News::Left);
    s.out.begin(picture(), None, false);
    s.out.files(two());
    assert_eq!(s.end(), End::Taken);
    to.until("DONE");
    // Nobody is there, and it is all over before SDL tells of the button.
    s.leave(&x);
    s.out.files(two());
    x.tool("mousemove 700 100 mouseup 1");
    assert_eq!(s.end(), End::Refused);
    assert!(s.out.settle(), "it was outside all the same");
    s.out.watch(vec![s.own]);
    x.tool("mousemove 100 100");
    assert!(!s.out.settle(), "the next one is another");
}
#[test]
fn refusal_silence_and_a_program_that_goes_away_end_a_drag_on_x11() {
    let Some(x) = Xvfb::open(WIDE) else { return };
    for (mode, want) in [
        ("refuse", End::Refused),
        ("mute", End::Silent),
        ("vanish", End::Vanished),
        ("lazy", End::Silent),
    ] {
        let mut to = x.receiver(mode, &["400", "300"]);
        let mut s = Source::new(&x);
        s.leave(&x);
        s.out.files(two());
        x.tool("mousemove 480 380");
        // What it says to that is on its way before the button comes up.
        to.until(if mode == "mute" { "OVER" } else { "SAID" });
        let since = Instant::now();
        x.tool("mouseup 1");
        assert_eq!(s.end(), want, "{mode}: {:?}", s.heard);
        assert!(since.elapsed() < Duration::from_secs(5));
        assert_eq!(to.got(), [""; 0]);
        // The next drag works.
        let mut good = x.receiver("accept", &["400", "300"]);
        s.leave(&x);
        s.out.files(two());
        x.tool("mousemove 480 380");
        s.until(|n| *n == News::Over(true));
        x.tool("mouseup 1");
        assert_eq!(s.end(), End::Taken, "after {mode}");
        good.until("DONE");
    }
    // Over nothing at all.
    let mut s = Source::new(&x);
    s.leave(&x);
    s.out.files(two());
    x.tool("mousemove 700 100 mouseup 1");
    assert_eq!(s.end(), End::Refused);
}
#[test]
fn a_program_that_goes_away_below_the_pointer_is_forgotten() {
    let Some(x) = Xvfb::open(WIDE) else { return };
    let to = x.receiver("accept", &["400", "300"]);
    let mut s = Source::new(&x);
    s.leave(&x);
    s.out.files(two());
    x.tool("mousemove 480 380");
    s.until(|n| *n == News::Over(true));
    drop(to);
    s.until(|n| *n == News::Over(false));
    // Another one in its place gets the files.
    let mut to = x.receiver("accept", &["400", "300"]);
    s.until(|n| *n == News::Over(true));
    x.tool("mouseup 1");
    assert_eq!(s.end(), End::Taken);
    to.until("DONE");
}
#[test]
fn escape_cancels_and_a_drag_can_come_home_on_x11() {
    let Some(x) = Xvfb::open(WIDE) else { return };
    let mut to = x.receiver("accept", &["400", "300"]);
    let mut s = Source::new(&x);
    s.leave(&x);
    s.out.files(two());
    x.tool("mousemove 480 380");
    s.until(|n| *n == News::Over(true));
    x.tool("keydown Escape");
    assert_eq!(s.end(), End::Cancelled);
    x.tool("keyup Escape mouseup 1");
    to.until("LEAVE");
    assert_eq!(to.got(), [""; 0]);
    // The program itself can cancel too.
    s.leave(&x);
    s.out.files(two());
    s.out.cancel();
    assert_eq!(s.end(), End::Cancelled);
    x.tool("mouseup 1");
    // Back over the own window it is none of others, and goes on outside.
    s.leave(&x);
    s.out.files(two());
    x.tool("mousemove 480 380");
    s.until(|n| *n == News::Over(true));
    x.tool("mousemove 50 60");
    let own = s.own.number;
    s.until(|n| *n == News::Back(Some((own, 50., 60.))));
    x.tool("mousemove 480 380");
    s.until(|n| *n == News::Left);
    s.until(|n| *n == News::Over(true));
    x.tool("mousemove 50 60");
    s.until(|n| matches!(n, News::Back(_)));
    x.tool("mouseup 1");
    assert_eq!(s.end(), End::Home);
    // With the key it is an outgoing one from the start, over its own window
    // too, where nothing takes it.
    x.tool("mousemove 100 100 mousedown 1");
    s.out.watch(vec![s.own]);
    s.out.begin(None, None, true);
    s.out.files(two());
    s.out.look_around();
    assert_eq!(s.out.news(), None);
    x.tool("mouseup 1");
    assert_eq!(s.end(), End::Refused);
}
#[test]
fn copied_files_have_the_form_of_file_managers_on_x11() {
    let Some(x) = Xvfb::open(WIDE) else { return };
    let mut s = Source::new(&x);
    assert!(s.out.copy(two()));
    let ask = |kind| {
        let mut r = x.receiver("clipboard", &[kind]);
        r.until("DONE");
        r.all()
    };
    let kinds = ask("TARGETS");
    for k in [
        "text/uri-list",
        "x-special/gnome-copied-files",
        "UTF8_STRING",
    ] {
        assert!(kinds.contains(&format!("TYPE {k}")), "{kinds:?}");
    }
    let (a, b) = ("LINE file:///tmp/a%20b.wav", "LINE file:///tmp/%C3%BC.mid");
    assert_eq!(ask("text/uri-list")[..2], [a, b]);
    assert_eq!(
        ask("x-special/gnome-copied-files")[..3],
        ["LINE copy", a, b]
    );
    assert_eq!(ask("application/x-kde-cutselection")[0], "LINE 0");
    assert_eq!(
        ask("UTF8_STRING")[..2],
        ["LINE /tmp/a b.wav", "LINE /tmp/ü.mid"]
    );
    // A type that nobody offered.
    x.receiver("clipboard", &["image/png"]).until("NOTHING");
    // What is copied later counts.
    assert!(s.out.copy(vec!["/tmp/new.wav".into()]));
    assert_eq!(ask("text/uri-list")[0], "LINE file:///tmp/new.wav");
    let _ = &s.window;
}

// ------------------------------------------------------------------- Wayland

/// A compositor without a screen, and a hand that moves its pointer.
pub struct Sway {
    _server: Run,
    pub hand: Run,
    pub dir: tempfile::TempDir,
    pub socket: String,
    receiver: PathBuf,
}
impl Sway {
    /// 1000 by 600 points, in which windows stand side by side in the order
    /// that they come.
    pub fn open() -> Option<Self> {
        Self::sized(1000, 600)
    }
    pub fn sized(wide: u32, high: u32) -> Option<Self> {
        let dir = tempfile::tempdir().unwrap();
        let receiver = build(dir.path(), "wayland")?;
        let config = dir.path().join("config");
        let lines = format!(
            "xwayland disable\ndefault_border none\nseat seat0 fallback true\n\
             output HEADLESS-1 resolution {wide}x{high} position 0 0\n\
             exec echo SOCKET $WAYLAND_DISPLAY\n"
        );
        std::fs::write(&config, lines).unwrap();
        let mut command = Command::new("sway");
        command.arg("-c").arg(&config);
        command
            .env("XDG_RUNTIME_DIR", dir.path())
            .env("WLR_BACKENDS", "headless")
            .env("WLR_RENDERER", "pixman")
            .env("WLR_LIBINPUT_NO_DEVICES", "1")
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("DISPLAY")
            .stderr(Stdio::null());
        let mut server = match Run::start(&mut command) {
            Err(e) if e.kind() == ErrorKind::NotFound => {
                missing("sway");
                return None;
            }
            other => other.unwrap(),
        };
        let socket = server.until("SOCKET ")[7..].to_string();
        let mut all = Self {
            hand: Run::start(&mut Command::new("true")).unwrap(),
            _server: server,
            dir,
            socket,
            receiver,
        };
        let size = [wide, high].map(|n| n.to_string());
        let mut hand = all.run(Command::new(&all.receiver).arg("hand").args(size));
        hand.until("READY");
        all.hand = hand;
        Some(all)
    }
    pub fn run(&self, command: &mut Command) -> Run {
        command
            .env("XDG_RUNTIME_DIR", self.dir.path())
            .env("WAYLAND_DISPLAY", &self.socket);
        Run::start(command).unwrap()
    }
    pub fn receiver(&self, args: &[&str]) -> Run {
        let mut run = self.run(Command::new(&self.receiver).args(args));
        run.until("READY");
        run
    }
    /// This test program again, as a program with a window.
    fn source(&self) -> Run {
        let mut command = Command::new(std::env::current_exe().unwrap());
        let (path, _) = std::any::type_name::<Sway>().rsplit_once("::").unwrap();
        let path = path.split_once("::").unwrap().1;
        command
            .arg(format!("{path}::a_window_to_drag_out_of"))
            .args(["--exact", "--nocapture"])
            .env("TRACKCRAFT_TEST_SOURCE", "1")
            .env("SDL_VIDEODRIVER", "wayland");
        let mut run = self.run(&mut command);
        run.until("READY");
        run
    }
}
/// Not a test by itself: the window that the tests below drag out of, in a
/// process of its own, as it uses SDL.
#[test]
fn a_window_to_drag_out_of() {
    if std::env::var_os("TRACKCRAFT_TEST_SOURCE").is_none() {
        return;
    }
    println!();
    use sdl2::event::Event;
    let sdl = sdl2::init().unwrap();
    let video = sdl.video().unwrap();
    let window = video.window("Source", 400, 400).build().unwrap();
    let mut pump = sdl.event_pump().unwrap();
    let show = |pump: &sdl2::EventPump| {
        let mut s = window.surface(pump).unwrap();
        s.fill_rect(None, sdl2::pixels::Color::RGB(30, 60, 90))
            .unwrap();
        s.update_window().unwrap();
    };
    // The first picture may give the window another surface.
    show(&pump);
    let (display, surface) = wayland_window(&window).unwrap();
    // SAFETY: SDL closes the display at the end of this function.
    let mut out = unsafe { Outgoing::wayland(display, SHORT, quiet()) }.unwrap();
    let (tell, orders) = mpsc::channel();
    std::thread::spawn(move || {
        for line in std::io::stdin().lines().map_while(Result::ok) {
            tell.send(line).unwrap();
        }
    });
    let mut ready = false;
    loop {
        for e in pump.poll_iter() {
            match e {
                Event::MouseButtonDown { .. } => println!("PRESS"),
                Event::MouseButtonUp { .. } => {
                    out.up();
                    println!("RELEASE");
                }
                Event::MouseMotion { x, y, .. } => println!("MOTION {x} {y}"),
                Event::DropFile { filename, .. } => println!("OWN {filename}"),
                Event::Window { win_event, .. } => {
                    if !std::mem::replace(&mut ready, true) {
                        println!("READY");
                    }
                    if matches!(win_event, sdl2::event::WindowEvent::FocusGained) {
                        println!("FOCUS");
                    }
                }
                _ => {}
            }
        }
        while let Some(n) = out.news() {
            match n {
                News::Press => println!("PRESS"),
                n => println!("NEWS {n:?}"),
            }
        }
        let order = orders.try_recv();
        match order.as_deref() {
            Ok(held @ ("begin" | "held")) => {
                let own = Some(Window { number: surface });
                out.begin(picture(), own, held == "held");
            }
            Ok("files") => out.files(two()),
            Ok("failed") => out.failed(),
            Ok("cancel") => out.cancel(),
            Ok("copy") => println!("COPY {}", out.copy(two())),
            Ok("paste") => println!("PASTE {:?}", video.clipboard().clipboard_text()),
            Ok("quit") => return,
            _ => {}
        }
        if order.is_ok() {
            println!("OK");
        }
        show(&pump);
        std::thread::sleep(Duration::from_millis(5));
    }
}
/// Press in the window of `s`, on the left, and go towards its edge.
fn grab(w: &mut Sway, s: &mut Run) {
    w.hand.says("move 100 300");
    w.hand.says("down");
    s.until("PRESS");
    w.hand.says("move 160 300");
}
fn news(s: &mut Run) -> String {
    s.until("NEWS End")
}

#[test]
fn files_go_to_another_program_on_wayland() {
    let Some(mut w) = Sway::open() else { return };
    let mut s = w.source();
    let mut to = w.receiver(&["accept"]);
    for _ in 0..2 {
        // The second time shows that nothing is left of the first.
        to.heard.clear();
        grab(&mut w, &mut s);
        s.says("begin");
        s.says("files");
        w.hand.says("move 700 300");
        w.hand.says("move 720 310");
        s.until("NEWS Over(true)");
        w.hand.says("up");
        assert_eq!(news(&mut s), "NEWS End(Taken)");
        to.until("DONE");
        assert_eq!(
            to.got(),
            ["file:///tmp/a%20b.wav", "file:///tmp/%C3%BC.mid"]
        );
        for k in ["text/uri-list", "text/plain;charset=utf-8"] {
            assert!(to.heard.contains(&format!("TYPE {k}")), "{:?}", to.heard);
        }
    }
}
#[test]
fn refusal_silence_and_a_program_that_goes_away_end_a_drag_on_wayland() {
    let Some(mut w) = Sway::open() else { return };
    let mut s = w.source();
    for (mode, want) in [
        ("refuse", "Refused"),
        ("lazy", "Silent"),
        ("vanish", "Vanished"),
        ("accept", "Taken"),
    ] {
        let mut to = w.receiver(&[mode]);
        grab(&mut w, &mut s);
        s.says("begin");
        s.says("files");
        w.hand.says("move 700 300");
        w.hand.says("move 720 310");
        to.until("SAID");
        let since = Instant::now();
        w.hand.says("up");
        assert_eq!(news(&mut s), format!("NEWS End({want})"), "{mode}");
        assert!(since.elapsed() < Duration::from_secs(5));
        assert_eq!(to.got().len(), if mode == "accept" { 2 } else { 0 });
    }
}
#[test]
fn a_drop_on_wayland_waits_for_files_that_are_still_written() {
    let Some(mut w) = Sway::open() else { return };
    let mut s = w.source();
    let mut to = w.receiver(&["accept"]);
    grab(&mut w, &mut s);
    s.says("begin");
    w.hand.says("move 700 300");
    w.hand.says("move 720 310");
    s.until("NEWS Over(true)");
    w.hand.says("up");
    to.until("DROP");
    // For longer than it would wait for the other program.
    std::thread::sleep(SHORT.taking * 2);
    assert_eq!(to.got(), [""; 0]);
    s.says("files");
    assert_eq!(news(&mut s), "NEWS End(Taken)");
    to.until("DONE");
    assert_eq!(to.got().len(), 2);
    // They could not be written: the other program gets nothing, and an end.
    to.heard.clear();
    grab(&mut w, &mut s);
    s.says("begin");
    w.hand.says("move 700 300");
    w.hand.says("move 720 310");
    s.until("NEWS Over(true)");
    w.hand.says("up");
    s.says("failed");
    assert_eq!(news(&mut s), "NEWS End(Failed)");
    to.until("DONE");
    assert_eq!(to.got(), [""; 0]);
}
#[test]
fn a_drag_on_wayland_can_be_cancelled_and_can_come_home() {
    let Some(mut w) = Sway::open() else { return };
    let mut s = w.source();
    let mut to = w.receiver(&["accept"]);
    grab(&mut w, &mut s);
    s.says("begin");
    s.says("files");
    w.hand.says("move 700 300");
    w.hand.says("move 720 310");
    s.until("NEWS Over(true)");
    s.says("cancel");
    assert_eq!(news(&mut s), "NEWS End(Cancelled)");
    to.until("LEAVE");
    w.hand.says("up");
    // Back over its own window, it is what it was before.
    grab(&mut w, &mut s);
    s.says("begin");
    s.says("files");
    w.hand.says("move 700 300");
    s.until("NEWS Left");
    w.hand.says("move 200 250");
    w.hand.says("move 210 260");
    while !s.until("NEWS Back").ends_with(", 210.0, 260.0)))") {}
    // SDL has to say that it takes them. It has heard of the pointer with the
    // first answer, and with the second one its own word is out.
    s.says("look");
    s.says("look");
    w.hand.says("up");
    // SDL takes the files as it takes all that are dropped here. One comes
    // before the other.
    let mut next = || loop {
        // Only the clipboard asks who has the focus.
        let line = s.until("");
        if line != "FOCUS" {
            return line;
        }
    };
    let mut both = [next(), next(), next()];
    both.sort();
    let want = ["NEWS End(Home)", "OWN /tmp/a b.wav", "OWN /tmp/ü.mid"];
    assert_eq!(both, want);
    // A click works as always.
    w.hand.says("down");
    s.until("PRESS");
    w.hand.says("up");
    s.until("RELEASE");
    // With the key, its own window is no home, and takes nothing.
    grab(&mut w, &mut s);
    s.says("held");
    s.says("files");
    w.hand.says("move 170 300");
    w.hand.says("move 180 300");
    w.hand.says("up");
    assert_eq!(news(&mut s), "NEWS End(Refused)");
    // The button came up before the drag could begin.
    grab(&mut w, &mut s);
    w.hand.says("up");
    s.until("RELEASE");
    s.says("begin");
    assert_eq!(news(&mut s), "NEWS End(Cancelled)");
    assert_eq!(to.got(), [""; 0]);
}
#[test]
fn copied_files_have_the_form_of_file_managers_on_wayland() {
    let Some(mut w) = Sway::open() else { return };
    let mut s = w.source();
    // The last thing done in the window lets it have the clipboard.
    w.hand.says("move 100 300");
    w.hand.says("down");
    w.hand.says("up");
    s.until("RELEASE");
    s.says("copy");
    assert!(s.heard.contains(&"COPY true".into()), "{:?}", s.heard);
    let (a, b) = ("file:///tmp/a%20b.wav", "file:///tmp/%C3%BC.mid");
    for (kind, want) in [
        ("text/uri-list", vec![a, b]),
        ("x-special/gnome-copied-files", vec!["copy", a, b]),
        ("application/x-kde-cutselection", vec!["0"]),
        (
            "text/plain;charset=utf-8",
            vec!["/tmp/a b.wav", "/tmp/ü.mid"],
        ),
    ] {
        // It takes the focus for as long as it is there.
        s.all();
        let mut r = w.run(Command::new(&w.receiver).args(["clipboard", kind]));
        r.until("DONE");
        assert_eq!(r.got(), want, "{kind}");
        drop(r);
        s.until("FOCUS");
    }
    // The program can read its own clipboard without waiting for itself. SDL
    // drops clicks for a while after the focus came, so it is clicked until it
    // says so.
    w.hand.says("move 110 300");
    let end = Instant::now() + MOST;
    s.all();
    loop {
        w.hand.says("down");
        w.hand.says("up");
        if s.soon("RELEASE", Duration::from_millis(40)) {
            break;
        }
        assert!(Instant::now() < end, "no click is heard: {:?}", s.heard);
    }
    s.says("paste");
    let last = s.heard.iter().rfind(|l| l.starts_with("PASTE"));
    assert_eq!(last.unwrap(), r#"PASTE Ok("/tmp/a b.wav\n/tmp/ü.mid")"#);
}

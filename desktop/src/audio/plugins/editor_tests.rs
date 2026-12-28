// SPDX-License-Identifier: GPL-3.0-or-later
//! Windows of editors on a screen of their own, with a hand on the keyboard.
use super::super::{
    guest_tests::running,
    live::{Instance, Job, Word},
    live_tests::{hear, until},
    offers::Tell,
    studio_tests::{put, song, studio_of, track},
    tests::{compile_with, setup, Screen},
    window::Chord,
};
use super::*;
use crate::audio::{simulated::Output as Speakers, Playback, RATE};

/// What the desktop and the user do.
struct Hand {
    x: Xlib,
    test: Library,
    display: Dpy,
}
impl Hand {
    fn new() -> Option<Self> {
        let test = match Library::open(Path::new("libXtst.so.6")) {
            Ok(test) => test,
            Err(_) => {
                eprintln!("SKIPPED: libXtst is not installed");
                return None;
            }
        };
        let x = Xlib::load().unwrap();
        let name = DISPLAY.with(|d| d.borrow().clone()).unwrap();
        let name = CString::new(name).unwrap();
        let display = unsafe { (x.XOpenDisplay)(name.as_ptr()) };
        assert!(!display.is_null());
        Some(Self { x, test, display })
    }
    fn also<T: Copy>(&self, name: &CStr) -> T {
        let library = Library::open(Path::new("libX11.so.6")).unwrap();
        let call = library.symbol(name).unwrap();
        // SAFETY: every caller names the type that the headers have.
        unsafe { std::mem::transmute_copy(&call) }
    }
    fn sync(&self) {
        unsafe { (self.x.XSync)(self.display, 0) };
    }
    /// A window that nobody manages, in the place of the program's.
    fn window(&self) -> Window {
        let root = unsafe { (self.x.XDefaultRootWindow)(self.display) };
        let new =
            unsafe { (self.x.XCreateSimpleWindow)(self.display, root, 0, 0, 90, 90, 0, 0, 0) };
        unsafe { (self.x.XMapWindow)(self.display, new) };
        self.sync();
        new
    }
    fn children(&self, of: Window) -> Vec<Window> {
        let (mut root, mut parent, mut list, mut count) = (0, 0, null_mut(), 0);
        unsafe {
            (self.x.XQueryTree)(
                self.display,
                of,
                &mut root,
                &mut parent,
                &mut list,
                &mut count,
            );
            if list.is_null() {
                return vec![];
            }
            let found = std::slice::from_raw_parts(list, count as usize).to_vec();
            (self.x.XFree)(list.cast());
            found
        }
    }
    fn property(&self, window: Window, name: &CStr) -> Vec<c_long> {
        let (mut kind, mut format, mut count, mut rest) = (0, 0, 0, 0);
        let mut data = null_mut();
        unsafe {
            let name = (self.x.XInternAtom)(self.display, name.as_ptr(), 0);
            (self.x.XGetWindowProperty)(
                self.display,
                window,
                name,
                0,
                64,
                0,
                0,
                &mut kind,
                &mut format,
                &mut count,
                &mut rest,
                &mut data,
            );
            if data.is_null() {
                return vec![];
            }
            let found = match format {
                32 => std::slice::from_raw_parts(data.cast::<c_long>(), count as usize).to_vec(),
                _ => vec![],
            };
            (self.x.XFree)(data.cast());
            found
        }
    }
    /// The window of the editor, which is the only one here with a process.
    fn editor(&self) -> Window {
        let root = unsafe { (self.x.XDefaultRootWindow)(self.display) };
        let all = self.children(root).into_iter();
        let mut all = all.filter(|w| !self.property(*w, c"_NET_WM_PID").is_empty());
        let found = all.next().expect("no editor");
        assert_eq!(all.next(), None);
        found
    }
    fn size(&self, window: Window) -> (u32, u32) {
        type Geometry = unsafe extern "C" fn(
            Dpy,
            Window,
            *mut Window,
            *mut c_int,
            *mut c_int,
            *mut c_uint,
            *mut c_uint,
            *mut c_uint,
            *mut c_uint,
        ) -> c_int;
        let ask: Geometry = self.also(c"XGetGeometry");
        let (mut root, mut x, mut y, mut w, mut h, mut b, mut d) = (0, 0, 0, 0, 0, 0, 0);
        unsafe {
            ask(
                self.display,
                window,
                &mut root,
                &mut x,
                &mut y,
                &mut w,
                &mut h,
                &mut b,
                &mut d,
            )
        };
        (w, h)
    }
    fn focus(&self, window: Window) {
        type Set = unsafe extern "C" fn(Dpy, Window, c_int, c_ulong) -> c_int;
        let set: Set = self.also(c"XSetInputFocus");
        unsafe { set(self.display, window, 1, 0) };
        self.sync();
    }
    fn point(&self, x: c_int, y: c_int) {
        type Fake = unsafe extern "C" fn(Dpy, c_int, c_int, c_int, c_ulong) -> c_int;
        let fake = self.test.symbol(c"XTestFakeMotionEvent").unwrap();
        // SAFETY: as the header of the extension has it.
        let fake: Fake = unsafe { std::mem::transmute(fake) };
        unsafe { fake(self.display, -1, x, y, 0) };
        self.sync();
    }
    fn press(&self, chord: Chord) {
        type Fake = unsafe extern "C" fn(Dpy, c_uint, c_int, c_ulong) -> c_int;
        let fake = self.test.symbol(c"XTestFakeKeyEvent").unwrap();
        // SAFETY: as the header of the extension has it.
        let fake: Fake = unsafe { std::mem::transmute(fake) };
        let mut keys = vec![];
        for (bit, key) in [
            (Chord::SHIFT, 0xffe1),
            (Chord::CTRL, 0xffe3),
            (Chord::ALT, 0xffe9),
        ] {
            if chord.mods & bit != 0 {
                keys.push(key);
            }
        }
        keys.push(chord.key.into());
        let codes = keys
            .iter()
            .map(|k| unsafe { (self.x.XKeysymToKeycode)(self.display, *k) });
        let codes: Vec<_> = codes.collect();
        assert!(codes.iter().all(|c| *c != 0));
        let all = codes.iter().map(|c| (c, 1));
        for (code, down) in all.chain(codes.iter().rev().map(|c| (c, 0))) {
            unsafe { fake(self.display, u32::from(*code), down, 0) };
        }
        self.sync();
    }
}
impl Drop for Hand {
    fn drop(&mut self) {
        unsafe { (self.x.XCloseDisplay)(self.display) };
    }
}

/// The guests with editors, one of each format that lies in a window.
fn with_views() -> (PathBuf, PathBuf) {
    static BUILT: std::sync::OnceLock<(PathBuf, PathBuf)> = std::sync::OnceLock::new();
    let built = BUILT.get_or_init(|| {
        let exe = std::env::current_exe().unwrap();
        let dir = exe.with_file_name("guest-views");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let name = |ending: &str| format!("Views-{}.{ending}", std::process::id());
        (
            compile_with(&dir, "guest_clap.c", &name("clap"), "-DVIEW"),
            compile_with(&dir, "guest_vst3.c", &name("vst3"), "-DVIEW"),
        )
    });
    built.clone()
}
/// What was heard once everything that was asked for has been done.
fn done(i: &Instance) -> Vec<Word> {
    let mut all = vec![];
    // What the window was sent meanwhile is served ahead of the second one.
    for _ in 0..2 {
        i.order(Job::Params);
        all.extend(until(i, |w| w.iter().any(|w| matches!(w, Word::Params(_)))));
    }
    all
}
fn keys(all: &[Word]) -> Vec<u32> {
    let key = |w: &Word| match w {
        Word::News(News::Key(n)) => Some(*n),
        _ => None,
    };
    all.iter().filter_map(key).collect()
}
fn said(i: &Instance) -> Vec<String> {
    i.sayings().into_iter().map(|s| s.1).collect()
}

/// An editor stays in front of the program, opens with the size that it had,
/// and leaves the program the keys that are not typed into it.
#[test]
fn an_editor_leaves_the_program_its_keys() -> Result<()> {
    let Some(_screen) = Screen::open() else {
        return Ok(());
    };
    let Some(hand) = Hand::new() else {
        return Ok(());
    };
    let _dir = setup();
    let (clap, vst3) = with_views();
    let space = Chord { key: 0x20, mods: 0 };
    let letter = |c: char, mods| Chord {
        key: c.into(),
        mods,
    };
    let chords = vec![space, letter('r', 0), letter('l', Chord::CTRL)];
    for guest in [
        studio_of(&clap, "org.trackcraft.guest.purpose"),
        studio_of(&vst3, "545241434B4755455354000000000004"),
    ] {
        let name = guest.name();
        let is_clap = name == "Purpose";
        let mut s = song(1, 2_000_000)?;
        let seat = put(&mut s, track(0), &guest)?;
        assert!(guest.has().editor);
        let (_play, mut out) = Playback::simulated(&s, 0, false, RATE)?;
        let i = running(&s, seat);
        hear(&mut out, 2);
        let main = hand.window();
        let mut desk = Desk {
            above: Some(main),
            chords: chords.clone(),
            typing: Typing::Shared,
            size: Some((640, 480)),
        };
        let tell = |desk: &Desk| i.order(Job::Tell(Tell::Desk(desk.clone())));
        tell(&desk);
        i.order(Job::Editor(Place::default(), name.clone()));
        until(&i, |w| w.contains(&Word::Editor(Ok(()))));
        let window = hand.editor();
        assert_eq!(hand.size(window), (640, 480), "{name}");
        let front = |hand: &Hand| hand.property(window, c"WM_TRANSIENT_FOR");
        assert_eq!(front(&hand), [main as c_long]);

        // The keyboard is with the window. The pointer is outside of it, as keys
        // otherwise go right to what lies under the pointer.
        hand.point(1200, 900);
        hand.focus(window);
        done(&i);
        hand.press(space);
        hand.press(letter('l', Chord::CTRL));
        hand.press(letter('l', 0));
        let heard = done(&i);
        assert_eq!(keys(&heard), [0, 2], "{name}: {heard:?}");
        // A letter could be meant for the plug-in, which has no use for it.
        hand.press(letter('r', 0));
        let heard = done(&i);
        if is_clap {
            assert_eq!(keys(&heard), [0; 0]);
        } else {
            let last = |all: &[Word]| {
                let set = |w: &Word| match w {
                    Word::News(News::Set(1, v)) => Some((v * 131_072.).round() as u32),
                    _ => None,
                };
                all.iter().filter_map(set).next_back()
            };
            assert_eq!(last(&heard), Some('r' as u32), "{heard:?}");
            hand.press(letter('a', Chord::CTRL));
            assert_eq!(last(&done(&i)), Some('a' as u32 + 4 * 16_384));
            hand.press(space);
            let heard = done(&i);
            assert_eq!(last(&heard), Some(32 + 7 * 256));
            assert_eq!(keys(&heard), [0]);
        }

        // As soon as the plug-in takes the keyboard, everything is typed there.
        let child = hand.children(window)[0];
        hand.focus(child);
        done(&i);
        hand.press(space);
        assert_eq!(keys(&done(&i)), [0; 0], "{name}");
        // Unless somebody wants it otherwise, either way.
        desk.typing = Typing::Program;
        tell(&desk);
        done(&i);
        hand.press(space);
        hand.press(letter('r', 0));
        assert_eq!(keys(&done(&i)), [0, 1], "{name}");
        desk.typing = Typing::Plugin;
        desk.above = None;
        tell(&desk);
        hand.focus(window);
        done(&i);
        hand.press(space);
        assert_eq!(keys(&done(&i)), [0; 0], "{name}");
        assert!(front(&hand).is_empty());

        // The user makes it larger, and it says so in the end.
        unsafe { (hand.x.XResizeWindow)(hand.display, window, 803, 612) };
        hand.sync();
        let end = Instant::now() + Duration::from_secs(20);
        while hand.size(child) != (800, 610) {
            assert!(Instant::now() < end, "{name}: {:?}", hand.size(child));
            thread::sleep(Duration::from_millis(5));
        }
        i.order(Job::CloseEditor);
        let all = until(&i, |w| {
            w.iter().any(|w| matches!(w, Word::News(News::Closed(_))))
        });
        assert!(all.contains(&Word::News(News::Sized(803, 612))), "{all:?}");
        unsafe { (hand.x.XDestroyWindow)(hand.display, main) };
        hand.sync();
    }
    Ok(())
}

/// The desktop knows how an editor may be resized, also when that changes, and
/// its scale is that of its contents.
#[test]
fn an_editor_says_how_it_may_be_resized() -> Result<()> {
    let Some(_screen) = Screen::open() else {
        return Ok(());
    };
    let Some(hand) = Hand::new() else {
        return Ok(());
    };
    let _dir = setup();
    let guest = studio_of(&with_views().0, "org.trackcraft.guest.purpose");
    let mut s = song(1, 2_000_000)?;
    let seat = put(&mut s, track(0), &guest)?;
    let (_play, mut out) = Playback::simulated(&s, 0, false, RATE)?;
    let i = running(&s, seat);
    hear(&mut out, 2);
    let place = Place {
        at: Some((30, 40)),
        scale: Some(1.5),
    };
    i.order(Job::Editor(place, "Hints".into()));
    until(&i, |w| w.contains(&Word::Editor(Ok(()))));
    let window = hand.editor();
    assert_eq!(hand.size(window), (600, 450));
    // Flags, 4 old numbers, smallest, largest, steps, shapes, base, gravity.
    let hints = hand.property(window, c"WM_NORMAL_HINTS");
    assert_eq!(hints[0] & 0b1011_0000, 1 << 7, "{hints:?}");
    assert_eq!(hints[11..15], [4, 3, 4, 3]);
    unsafe { (hand.x.XResizeWindow)(hand.display, window, 700, 520) };
    hand.sync();
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        let hints = hand.property(window, c"WM_NORMAL_HINTS");
        if hints[0] & 0b1011_0000 == 0b11_0000 {
            assert_eq!(hints[5..9], [1, 520, i64::from(MAX_SIDE), 520]);
            break;
        }
        assert!(Instant::now() < end, "{hints:?}");
        thread::sleep(Duration::from_millis(5));
    }
    assert!(said(&i).contains(&"size 700 520".into()));
    i.order(Job::CloseEditor);
    let closed = |w: &[Word]| w.iter().any(|w| matches!(w, Word::News(News::Closed(_))));
    let all = until(&i, closed);
    assert!(all.contains(&Word::News(News::Closed(Some((30, 40))))));
    Ok(())
}

/// One with a window of its own is told what to stay in front of. Without an X
/// server it opens on Wayland, and one that cannot says what it needs.
#[test]
fn an_editor_brings_its_own_window_along() -> Result<()> {
    let _dir = setup();
    let screen = Screen::open();
    let (clap, vst3) = with_views();
    let open = |guest: &Plugin| -> Result<(Vec<Word>, Vec<String>, Speakers)> {
        let mut s = song(1, 2_000_000)?;
        let seat = put(&mut s, track(0), guest)?;
        let (_play, mut out) = Playback::simulated(&s, 0, false, RATE)?;
        let i = running(&s, seat);
        hear(&mut out, 2);
        i.order(Job::Tell(Tell::Desk(Desk {
            above: Some(4711),
            ..Desk::default()
        })));
        i.order(Job::Editor(Place::default(), "Own".into()));
        let mut all = until(&i, |w| w.iter().any(|w| matches!(w, Word::Editor(_))));
        if all.contains(&Word::Editor(Ok(()))) {
            // Asked for again, it is shown again.
            i.order(Job::Editor(Place::default(), "Own".into()));
            i.order(Job::CloseEditor);
            let closed = Word::News(News::Closed(None));
            all.extend(until(&i, |w| w.contains(&closed)));
        }
        done(&i);
        Ok((all, said(&i), out))
    };
    let own = studio_of(&clap, "org.trackcraft.guest.clock");
    if screen.is_some() {
        let (_, said, _out) = open(&own)?;
        let want = [
            "own window on x11",
            "above 4711",
            "called Own - TrackCraft",
            "shown",
            "shown",
            "destroyed",
        ];
        assert_eq!(said, want);
    }
    drop(screen);
    DISPLAY.with(|d| *d.borrow_mut() = Some("wayland-of-a-test".into()));
    let (_, heard, _out) = open(&own)?;
    let want = [
        "own window on wayland",
        "called Own - TrackCraft",
        "shown",
        "shown",
        "destroyed",
    ];
    assert_eq!(heard, want);
    for guest in [
        studio_of(&clap, "org.trackcraft.guest.purpose"),
        studio_of(&vst3, "545241434B4755455354000000000004"),
    ] {
        let (all, ..) = open(&guest)?;
        let why = all.iter().find_map(|w| match w {
            Word::Editor(Err(e)) => Some(e.clone()),
            _ => None,
        });
        let why = why.context("it opened")?;
        assert!(why.contains("Wayland") && why.contains("X11"), "{why}");
    }
    DISPLAY.with(|d| *d.borrow_mut() = None);
    Ok(())
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! The window around a plugin's own editor, inside the plugin's child process.
//!
//! libX11 is loaded at run time and only for editing, so playback and scanning
//! work without a display. The loop serves the window, the timers and descriptors
//! the plugin registers, and silent audio blocks that carry edits to the sound.
use super::{
    helper::{Effect, Library, News, Player},
    window::{cleaned, Chord, Desk, Give, Press, Typing},
    *,
};
use std::{
    ffi::{c_char, c_int, c_long, c_uchar, c_uint, c_ulong, c_void, CStr, CString},
    os::fd::RawFd,
    ptr::null_mut,
};

#[cfg(test)]
#[path = "editor_tests.rs"]
mod tests;

/// Largest editor side, below the X11 limit of 32767.
const MAX_SIDE: u32 = 16384;
/// Quick enough for meters and callbacks, at a quarter of real time.
const TICK: Duration = Duration::from_millis(20);
pub const POLL_IN: i16 = 1;
pub const POLL_OUT: i16 = 4;
/// Error or hang-up.
pub const POLL_FAILED: i16 = 8 | 16;
const POLL_NVAL: i16 = 32;

/// The editor half of a plugin. Called on the plugin's main thread only.
pub trait View {
    /// Creates the editor, at this scale if it takes one, and returns its first
    /// size. None if it has a window of its own.
    fn prepare(&self, scale: Option<f64>) -> Result<Option<(u32, u32)>>;
    /// Shows the prepared editor inside an X11 window.
    fn embed(&self, window: c_ulong) -> Result<()>;
    /// Shows one with a window of its own, in front of this X11 window.
    fn float(&self, title: &CStr, above: Option<c_ulong>) -> Result<()>;
    /// Creates an editor that opens a window of its own on Wayland.
    fn prepare_wayland(&self) -> Result<()> {
        bail!("On Wayland, the plugin's editor needs XWayland")
    }
    /// Brings a window of its own to the front, as far as that can be done.
    fn lift(&self) {}
    fn size(&self) -> Option<(u32, u32)>;
    fn resizable(&self) -> bool;
    /// In which way, once it is resizable at all.
    fn give(&self) -> Give {
        Give::FREE
    }
    /// Offers it a key. True if it had a use for it.
    fn key(&self, _press: Press) -> bool {
        false
    }
    /// Gives it the size that it had, ahead of being shown. False if that has to
    /// wait until it is.
    fn regain(&self, _width: u32, _height: u32) -> bool {
        false
    }
    /// Fits the editor into a window the user resized.
    fn resize(&self, width: u32, height: u32);
    fn timer(&self, key: usize);
    fn ready(&self, key: usize, fd: RawFd, events: i16);
    /// Destroys the editor. Harmless when there is none.
    fn detach(&self);
}

// ---- Requests from the plugin ----------------------------------------------

struct Timer {
    key: usize,
    period: Duration,
    due: Instant,
}
/// Where an editor goes and how large its contents are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub at: Option<(i32, i32)>,
    /// None follows the screen.
    pub scale: Option<f64>,
    /// The program itself is on Wayland, where an editor may have a window of
    /// its own, and where the others need XWayland.
    #[serde(default)]
    pub wayland: bool,
    /// The window should stay above all others.
    #[serde(default)]
    pub above: bool,
}
#[derive(Clone, Copy)]
struct Watch {
    key: usize,
    fd: RawFd,
    events: i16,
}
/// What plugin callbacks leave for the loop. Never locked while calling a plugin.
#[derive(Default)]
pub struct Requests {
    timers: Vec<Timer>,
    watches: Vec<Watch>,
    size: Option<(u32, u32)>,
    pub closed: bool,
    /// It changes its size in other ways than before.
    pub hints: bool,
}
impl Requests {
    pub fn add_timer(&mut self, key: usize, milliseconds: u64) {
        // An hour is as good as never, and keeps the time arithmetic safe.
        let period = Duration::from_millis(milliseconds.clamp(1, 3_600_000));
        self.timers.push(Timer {
            key,
            period,
            due: Instant::now() + period,
        });
    }
    /// Returns the number of timers removed.
    pub fn remove_timer(&mut self, key: usize) -> usize {
        let before = self.timers.len();
        self.timers.retain(|t| t.key != key);
        before - self.timers.len()
    }
    pub fn add_watch(&mut self, key: usize, fd: RawFd, read: bool, write: bool) -> bool {
        if fd < 0 {
            return false;
        }
        let events = if read { POLL_IN } else { 0 } | if write { POLL_OUT } else { 0 };
        self.watches.push(Watch { key, fd, events });
        true
    }
    /// Returns the number of descriptors removed; `None` matches all of the key's.
    pub fn remove_watch(&mut self, key: usize, fd: Option<RawFd>) -> usize {
        let before = self.watches.len();
        self.watches
            .retain(|w| w.key != key || fd.is_some_and(|fd| fd != w.fd));
        before - self.watches.len()
    }
    /// Forgets everything registered and returns the keys, one per registration.
    pub fn clear(&mut self) -> Vec<usize> {
        let timers = std::mem::take(&mut self.timers);
        let watches = std::mem::take(&mut self.watches);
        let keys = timers.iter().map(|t| t.key);
        keys.chain(watches.iter().map(|w| w.key)).collect()
    }
    pub fn resize(&mut self, width: u32, height: u32) -> bool {
        let valid = valid(width, height);
        if valid {
            self.size = Some((width, height));
        }
        valid
    }
    /// When the first timer is due.
    pub fn first(&self) -> Option<Instant> {
        self.timers.iter().map(|t| t.due).min()
    }
}
pub fn valid(width: u32, height: u32) -> bool {
    (1..=MAX_SIDE).contains(&width) && (1..=MAX_SIDE).contains(&height)
}
/// Calls the timers that are due.
pub fn timers(effect: &dyn Effect) {
    let now = Instant::now();
    let requests = || effect.room().requests();
    let mut due = vec![];
    for t in requests().timers.iter_mut().filter(|t| t.due <= now) {
        t.due = now + t.period;
        due.push(t.key);
    }
    for key in due {
        // An earlier callback may have removed it.
        let live = requests().timers.iter().any(|t| t.key == key);
        if live {
            effect.timer(key);
        }
    }
}
/// Sleeps until something needs attention, at most until `tick`, and serves the
/// descriptors of these plugins. Tells which of the caller's own are ready.
/// `before` is called ahead of each plugin that is served.
pub fn wait(
    effects: &[&dyn Effect],
    tick: Instant,
    own: &[RawFd],
    before: &dyn Fn(usize),
) -> Vec<bool> {
    let mut until = tick;
    let entry = |fd, events| PollFd {
        fd,
        events,
        found: 0,
    };
    let mut list: Vec<_> = own.iter().map(|fd| entry(*fd, POLL_IN)).collect();
    let mut watches: Vec<(usize, Watch)> = vec![];
    for (i, effect) in effects.iter().enumerate() {
        let r = effect.room().requests();
        until = r.first().map_or(until, |t| t.min(until));
        watches.extend(r.watches.iter().map(|w| (i, *w)));
    }
    list.extend(watches.iter().map(|(_, w)| entry(w.fd, w.events)));
    let left = until.saturating_duration_since(Instant::now());
    // Rounded up, so that the last millisecond is not spent spinning.
    let left = left.as_micros().div_ceil(1000).min(60_000) as c_int;
    if unsafe { poll(list.as_mut_ptr(), list.len() as c_ulong, left) } <= 0 {
        return vec![false; own.len()];
    }
    let found = list[own.len()..].iter().map(|p| p.found);
    for (&(i, w), found) in watches.iter().zip(found) {
        let requests = || effects[i].room().requests();
        let same = |o: &Watch| (o.key, o.fd) == (w.key, w.fd);
        if found & POLL_NVAL != 0 {
            // Closed without being unregistered; polling it again would spin.
            requests().watches.retain(|o| !same(o));
        } else if found != 0 {
            let live = requests().watches.iter().any(same);
            if live {
                before(i);
                effects[i].ready(w.key, w.fd, found);
            }
        }
    }
    list[..own.len()].iter().map(|p| p.found != 0).collect()
}

// ---- Xlib -------------------------------------------------------------------

type Dpy = *mut c_void;
type Window = c_ulong;
type Atom = c_ulong;

#[repr(C)]
#[derive(Clone, Copy)]
struct Configure {
    kind: c_int,
    serial: c_ulong,
    sent: c_int,
    display: Dpy,
    event: Window,
    window: Window,
    x: c_int,
    y: c_int,
    width: c_int,
    height: c_int,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Focus {
    kind: c_int,
    serial: c_ulong,
    sent: c_int,
    display: Dpy,
    window: Window,
    mode: c_int,
    detail: c_int,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Client {
    kind: c_int,
    serial: c_ulong,
    sent: c_int,
    display: Dpy,
    window: Window,
    message: Atom,
    format: c_int,
    data: [c_long; 5],
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Key {
    kind: c_int,
    serial: c_ulong,
    sent: c_int,
    display: Dpy,
    window: Window,
    root: Window,
    child: Window,
    time: c_ulong,
    place: [c_int; 4],
    state: c_uint,
    code: c_uint,
    same_screen: c_int,
}
#[repr(C)]
union Event {
    kind: c_int,
    key: Key,
    configure: Configure,
    focus: Focus,
    client: Client,
    full: [c_long; 24],
}
const _: () = assert!(size_of::<Event>() == 24 * size_of::<c_long>());

#[repr(C)]
#[derive(Default)]
struct SizeHints {
    flags: c_long,
    position: [c_int; 2],
    size: [c_int; 2],
    min: [c_int; 2],
    max: [c_int; 2],
    increment: [c_int; 2],
    aspect: [c_int; 4],
    base: [c_int; 2],
    gravity: c_int,
}
#[repr(C)]
struct ClassHint {
    name: *const c_char,
    class: *const c_char,
}
#[repr(C)]
struct PollFd {
    fd: c_int,
    events: i16,
    found: i16,
}
extern "C" {
    fn poll(list: *mut PollFd, count: c_ulong, milliseconds: c_int) -> c_int;
    fn _exit(status: c_int) -> !;
}

macro_rules! xlib {
    ($($name:ident($($kind:ty),*) $(-> $out:ty)?;)*) => {
        #[allow(non_snake_case)]
        struct Xlib {
            $($name: unsafe extern "C" fn($($kind),*) $(-> $out)?,)*
        }
        impl Xlib {
            fn load() -> Result<Self> {
                let library = Library::open(Path::new("libX11.so.6"))
                    .context("Plugin editors need the libX11 library")?;
                Ok(Self {
                    $($name: {
                        let name = CString::new(stringify!($name))?;
                        // The signatures follow the public Xlib headers.
                        unsafe {
                            std::mem::transmute::<
                                *mut c_void,
                                unsafe extern "C" fn($($kind),*) $(-> $out)?,
                            >(library.symbol(&name)?)
                        }
                    },)*
                })
            }
        }
    };
}
xlib! {
    XInitThreads() -> c_int;
    XOpenDisplay(*const c_char) -> Dpy;
    XCloseDisplay(Dpy) -> c_int;
    XConnectionNumber(Dpy) -> c_int;
    XDefaultRootWindow(Dpy) -> Window;
    XSetErrorHandler(unsafe extern "C" fn(Dpy, *mut c_void) -> c_int) -> *mut c_void;
    XSetIOErrorHandler(unsafe extern "C" fn(Dpy) -> c_int) -> *mut c_void;
    XInternAtom(Dpy, *const c_char, c_int) -> Atom;
    XCreateSimpleWindow(Dpy, Window, c_int, c_int, c_uint, c_uint, c_uint, c_ulong, c_ulong) -> Window;
    XDestroyWindow(Dpy, Window) -> c_int;
    XSelectInput(Dpy, Window, c_long) -> c_int;
    XStoreName(Dpy, Window, *const c_char) -> c_int;
    XChangeProperty(Dpy, Window, Atom, Atom, c_int, c_int, *const c_uchar, c_int) -> c_int;
    XGetWindowProperty(Dpy, Window, Atom, c_long, c_long, c_int, Atom, *mut Atom, *mut c_int, *mut c_ulong, *mut c_ulong, *mut *mut c_uchar) -> c_int;
    XSetWMProtocols(Dpy, Window, *mut Atom, c_int) -> c_int;
    XSetWMProperties(Dpy, Window, *mut c_void, *mut c_void, *mut *mut c_char, c_int, *mut SizeHints, *mut c_void, *mut ClassHint);
    XSetWMNormalHints(Dpy, Window, *mut SizeHints);
    XMapRaised(Dpy, Window) -> c_int;
    XMapWindow(Dpy, Window) -> c_int;
    XResizeWindow(Dpy, Window, c_uint, c_uint) -> c_int;
    XMoveWindow(Dpy, Window, c_int, c_int) -> c_int;
    XTranslateCoordinates(Dpy, Window, Window, c_int, c_int, *mut c_int, *mut c_int, *mut Window) -> c_int;
    XGetDefault(Dpy, *const c_char, *const c_char) -> *const c_char;
    XQueryTree(Dpy, Window, *mut Window, *mut Window, *mut *mut Window, *mut c_uint) -> c_int;
    XFree(*mut c_void) -> c_int;
    XNextRequest(Dpy) -> c_ulong;
    XPending(Dpy) -> c_int;
    XNextEvent(Dpy, *mut Event) -> c_int;
    XSendEvent(Dpy, Window, c_int, c_long, *mut Event) -> c_int;
    XSync(Dpy, c_int) -> c_int;
    XFlush(Dpy) -> c_int;
    XSetTransientForHint(Dpy, Window, Window) -> c_int;
    XDeleteProperty(Dpy, Window, Atom) -> c_int;
    XKeysymToKeycode(Dpy, c_ulong) -> c_uchar;
    XLookupKeysym(*mut Event, c_int) -> c_ulong;
    XGrabKey(Dpy, c_int, c_uint, Window, c_int, c_int, c_int) -> c_int;
    XUngrabKey(Dpy, c_int, c_uint, Window) -> c_int;
    XGetInputFocus(Dpy, *mut Window, *mut c_int) -> c_int;
}

const KEY_DOWN: c_int = 2;
const KEY_UP: c_int = 3;
const KEY_MASK: c_long = 1 | 2;
/// Caps Lock and Num Lock, which mean nothing for a chord.
const LOCKS: [c_uint; 4] = [0, 1 << 1, 1 << 4, 1 << 1 | 1 << 4];

const FOCUS_IN: c_int = 9;
const FOCUS_OUT: c_int = 10;
const CREATE: c_int = 16;
const DESTROY: c_int = 17;
const MAP: c_int = 19;
const REPARENT: c_int = 21;
const CONFIGURE: c_int = 22;
const PROPERTY: c_int = 28;
const CLIENT: c_int = 33;
const STRUCTURE_MASK: c_long = 1 << 17;
const SUBSTRUCTURE_MASK: c_long = 1 << 19;
const REDIRECT_MASK: c_long = 1 << 20;
const FOCUS_MASK: c_long = 1 << 21;
const PROPERTY_MASK: c_long = 1 << 22;
// XEmbed messages.
const EMBEDDED: c_long = 0;
const ACTIVATE: c_long = 1;
const DEACTIVATE: c_long = 2;
const FOCUS_GAINED: c_long = 4;
const FOCUS_LOST: c_long = 5;
/// A window inside wants the keyboard.
const REQUEST_FOCUS: c_long = 3;

/// Plugin windows come and go on their own, so stale window errors are normal.
/// Xlib's default handler would end the process.
unsafe extern "C" fn ignore_error(_: Dpy, _: *mut c_void) -> c_int {
    0
}
/// The display is gone. Skip the exit handlers of foreign libraries.
unsafe extern "C" fn lost(_: Dpy) -> c_int {
    _exit(4)
}

struct Atoms {
    protocols: Atom,
    delete: Atom,
    ping: Atom,
    embed: Atom,
    embed_info: Atom,
}

/// Xlib has to know before anyone uses it that several threads will. A plugin
/// may use it on its own, so this comes ahead of loading one.
pub fn prepare_threads() {
    if let Ok(x) = Xlib::load() {
        unsafe { (x.XInitThreads)() };
    }
}
pub struct Editor {
    x: Xlib,
    display: Dpy,
    atoms: Atoms,
    window: Window,
    /// The plugin has a window of its own.
    floating: bool,
    /// Where the window's contents are on the screen.
    pub at: Option<(i32, i32)>,
    size: (u32, u32),
    /// Older geometry reports are out of date.
    since: c_ulong,
    /// Plugin windows that speak XEmbed.
    clients: Vec<Window>,
    /// The size that it opened with, if it can have another one.
    opened: Option<(u32, u32)>,
    desk: Desk,
    /// The plugin has taken the keyboard for one of its windows.
    taken: bool,
    /// Chords that are grabbed now.
    grabbed: Vec<Chord>,
    /// The key that went up last, and when. One that is held goes up and down
    /// again in the same moment.
    up: (c_uint, c_ulong),
}
impl Editor {
    /// Call before the plugin is loaded, so that Xlib is ready for threads.
    pub fn connect() -> Result<Self> {
        let x = Xlib::load()?;
        unsafe {
            (x.XInitThreads)();
            let display = (x.XOpenDisplay)(std::ptr::null());
            ensure!(
                !display.is_null(),
                "Plugin editors need an X11 display. On Wayland, enable XWayland"
            );
            (x.XSetErrorHandler)(ignore_error);
            (x.XSetIOErrorHandler)(lost);
            let atom = |name: &CStr| (x.XInternAtom)(display, name.as_ptr(), 0);
            let atoms = Atoms {
                protocols: atom(c"WM_PROTOCOLS"),
                delete: atom(c"WM_DELETE_WINDOW"),
                ping: atom(c"_NET_WM_PING"),
                embed: atom(c"_XEMBED"),
                embed_info: atom(c"_XEMBED_INFO"),
            };
            Ok(Self {
                x,
                display,
                atoms,
                window: 0,
                floating: false,
                at: None,
                size: (0, 0),
                since: 0,
                clients: vec![],
                opened: None,
                desk: Desk::default(),
                taken: false,
                grabbed: vec![],
                up: (0, 0),
            })
        }
    }

    /// Opens the window with the plugin's editor in it.
    pub fn show(&mut self, title: &str, place: Place, effect: &dyn Effect) -> Result<()> {
        ensure!(
            self.window == 0 && !self.floating,
            "The editor is already open"
        );
        {
            let mut r = effect.room().requests();
            (r.closed, r.size) = (false, None);
        }
        let shown = self.try_show(title, place, effect);
        if shown.is_err() {
            effect.detach();
        }
        shown
    }
    /// Pixels for one point, as the desktop has them set.
    fn scale(&self) -> Option<f64> {
        let dpi = unsafe {
            let text = (self.x.XGetDefault)(self.display, c"Xft".as_ptr(), c"dpi".as_ptr());
            (!text.is_null()).then(|| CStr::from_ptr(text).to_string_lossy().into_owned())
        };
        let scale = dpi?.trim().parse::<f64>().ok()? / 96.;
        (0.5..=8.).contains(&scale).then_some(scale)
    }
    /// Puts the window in front of others.
    pub fn raise(&self, effect: &dyn Effect) {
        if self.window != 0 {
            unsafe {
                (self.x.XMapRaised)(self.display, self.window);
                (self.x.XSync)(self.display, 0);
            }
        } else if self.floating {
            effect.lift();
        }
    }
    /// The size that the user or the plugin gave it, if it can have several.
    pub fn resized(&self) -> Option<(u32, u32)> {
        self.opened.filter(|s| *s != self.size).map(|_| self.size)
    }
    /// Takes up what is around the window now.
    pub fn follow(&mut self, effect: &dyn Effect) {
        self.desk = locked(&effect.room().desk).clone();
        if self.window != 0 {
            self.stay_above();
            self.grab(true);
        }
    }
    /// Desktops keep a window in front of the one that it belongs to.
    fn stay_above(&self) {
        let (x, d, w) = (&self.x, self.display, self.window);
        unsafe {
            match self.desk.above {
                Some(main) => {
                    (x.XSetTransientForHint)(d, w, main as Window);
                }
                None => {
                    let name = (x.XInternAtom)(d, c"WM_TRANSIENT_FOR".as_ptr(), 0);
                    (x.XDeleteProperty)(d, w, name);
                }
            }
            (x.XFlush)(d);
        }
    }
    /// Takes the keys that are the program's now, or gives them back.
    ///
    /// They are never held up for a look at them: that would stop the keyboard
    /// of the whole desktop for as long as a plugin is busy.
    fn grab(&mut self, anew: bool) {
        let typing = self.desk.typing;
        let mine = typing == Typing::Program || !self.taken;
        let all = self.desk.chords.iter().copied();
        let wanted: Vec<_> = all.filter(|c| mine && c.taken(typing)).collect();
        if wanted == self.grabbed && !anew {
            return;
        }
        let (x, d, w) = (&self.x, self.display, self.window);
        unsafe {
            // Any key with any others held.
            (x.XUngrabKey)(d, 0, 1 << 15, w);
            for c in &wanted {
                let code = (x.XKeysymToKeycode)(d, c.key.into());
                for locks in LOCKS.iter().filter(|_| code != 0) {
                    (x.XGrabKey)(d, code.into(), c.mods | locks, w, 0, 1, 1);
                }
            }
            (x.XFlush)(d);
        }
        self.grabbed = wanted;
    }
    /// Whether the keyboard is with a window of the plugin.
    fn inside(&self) -> bool {
        let (mut focus, mut revert) = (0, 0);
        unsafe { (self.x.XGetInputFocus)(self.display, &mut focus, &mut revert) };
        // Neither nobody nor whoever is under the pointer.
        let mut at = focus;
        while at > 1 && at != self.window {
            let (mut root, mut parent, mut list, mut count) = (0, 0, null_mut(), 0);
            let known = unsafe {
                (self.x.XQueryTree)(
                    self.display,
                    at,
                    &mut root,
                    &mut parent,
                    &mut list,
                    &mut count,
                )
            };
            if !list.is_null() {
                unsafe { (self.x.XFree)(list.cast()) };
            }
            if known == 0 || parent == root {
                return false;
            }
            at = parent;
        }
        focus != self.window && at == self.window
    }
    /// A key that came to the window itself, and not to one of the plugin's.
    fn pressed(&mut self, event: &mut Event, effect: &dyn Effect) {
        let k = unsafe { event.key };
        let down = k.kind == KEY_DOWN;
        let held = down && self.up == (k.code, k.time);
        if !down {
            self.up = (k.code, k.time);
        }
        let mut key = unsafe { (self.x.XLookupKeysym)(event, 0) } as u32;
        // With Shift, letters are offered as they are typed.
        let mods = k.state & (Chord::SHIFT | Chord::CTRL | Chord::ALT);
        let chord = Chord { key, mods };
        if mods & Chord::SHIFT != 0 {
            key = unsafe { (self.x.XLookupKeysym)(event, 1) } as u32;
        }
        let typing = self.desk.typing;
        let at = self.desk.chords.iter().position(|c| *c == chord);
        let at = at.filter(|_| chord.taken(typing));
        let first = typing == Typing::Program && at.is_some();
        let used = !first && effect.key(Press::new(Chord { key, mods }, down));
        if let Some(n) = at.filter(|_| !used) {
            if down && !held {
                effect.room().tell(News::Key(n as u32));
            }
        } else if !used {
            // Windows of the other kind rely on whoever has the keyboard.
            for &w in &self.clients {
                event.key.window = w;
                let mask = KEY_MASK;
                unsafe { (self.x.XSendEvent)(self.display, w, 0, mask, event) };
            }
        }
    }
    pub fn fd(&self) -> RawFd {
        unsafe { (self.x.XConnectionNumber)(self.display) }
    }
    /// Also flushes. Waiting events would not wake up the descriptor.
    pub fn pending(&self) -> bool {
        unsafe { (self.x.XPending)(self.display) > 0 }
    }
    fn try_show(&mut self, title: &str, place: Place, effect: &dyn Effect) -> Result<()> {
        self.desk = locked(&effect.room().desk).clone();
        (self.taken, self.opened) = (false, None);
        self.grabbed.clear();
        let title = CString::new(told!("{cleaned} - TrackCraft", cleaned = cleaned(title))).unwrap_or_default();
        let scale = place.scale.or_else(|| self.scale()).filter(|s| *s != 1.);
        let Some(mut size) = effect.prepare(scale)? else {
            effect.float(&title, self.desk.above.map(|w| w as Window))?;
            self.floating = true;
            return Ok(());
        };
        let had = self.desk.size.filter(|s| *s != size && valid(s.0, s.1));
        let mut had = had.filter(|_| effect.resizable());
        if had.take_if(|s| effect.regain(s.0, s.1)).is_some() {
            size = effect.size().unwrap_or(size);
        }
        ensure!(
            valid(size.0, size.1),
            "The plugin's editor has an invalid size"
        );
        self.create(&title, size, place, give(effect));
        self.stay_above();
        self.grab(true);
        effect.embed(self.window)?;
        self.find_clients();
        if let Some((width, height)) = had {
            effect.resize(width, height);
        }
        // Some editors know their size only now.
        let actual = effect.size().filter(|s| *s != self.size);
        if let Some((width, height)) = actual {
            let mut r = effect.room().requests();
            if r.size.is_none() {
                r.resize(width, height);
            }
        }
        self.apply_size(effect);
        self.opened = effect.resizable().then_some(self.size);
        unsafe { (self.x.XSync)(self.display, 0) };
        Ok(())
    }

    fn create(&mut self, title: &CStr, size: (u32, u32), place: Place, give: Give) {
        let (x, d, at) = (&self.x, self.display, place.at);
        self.size = size;
        unsafe {
            let root = (x.XDefaultRootWindow)(d);
            let (left, top) = at.unwrap_or_default();
            self.window = (x.XCreateSimpleWindow)(d, root, left, top, size.0, size.1, 0, 0, 0);
            let w = self.window;
            let mask = STRUCTURE_MASK | SUBSTRUCTURE_MASK | FOCUS_MASK | KEY_MASK;
            (x.XSelectInput)(d, w, mask);
            let mut class = ClassHint {
                name: c"trackcraft-plugin".as_ptr(),
                class: c"TrackCraft".as_ptr(),
            };
            // Also names this computer, which the process id below refers to.
            (x.XSetWMProperties)(
                d,
                w,
                null_mut(),
                null_mut(),
                null_mut(),
                0,
                &mut hints(size, at, give),
                null_mut(),
                &mut class,
            );
            (x.XStoreName)(d, w, title.as_ptr());
            let atom = |name: &CStr| (x.XInternAtom)(d, name.as_ptr(), 0);
            let text = title.to_bytes();
            (x.XChangeProperty)(
                d,
                w,
                atom(c"_NET_WM_NAME"),
                atom(c"UTF8_STRING"),
                8,
                0,
                text.as_ptr(),
                text.len() as c_int,
            );
            // With the ping, lets the desktop offer to end a frozen editor.
            let pid = std::process::id() as c_long;
            (x.XChangeProperty)(
                d,
                w,
                atom(c"_NET_WM_PID"),
                atom(c"CARDINAL"),
                32,
                0,
                (&raw const pid).cast(),
                1,
            );
            if place.above {
                let state = atom(c"_NET_WM_STATE_ABOVE") as c_long;
                (x.XChangeProperty)(
                    d,
                    w,
                    atom(c"_NET_WM_STATE"),
                    atom(c"ATOM"),
                    32,
                    0,
                    (&raw const state).cast(),
                    1,
                );
            }
            let mut protocols = [self.atoms.delete, self.atoms.ping];
            (x.XSetWMProtocols)(d, w, protocols.as_mut_ptr(), 2);
            (x.XMapRaised)(d, w);
            if at.is_some() {
                // Some window managers only follow a move of their own.
                (x.XMoveWindow)(d, w, left, top);
            }
            // The plugin has its own connection and must find the window.
            (x.XSync)(d, 0);
        }
    }

    /// Serves the window once. True when it should close.
    pub fn turn(&mut self, effect: &dyn Effect) -> bool {
        if self.events(effect) || effect.room().requests().closed {
            return true;
        }
        if !self.floating {
            if std::mem::take(&mut effect.room().requests().hints) {
                let mut new = hints(self.size, None, give(effect));
                unsafe { (self.x.XSetWMNormalHints)(self.display, self.window, &mut new) };
            }
            self.apply_size(effect);
        }
        false
    }
    /// Takes the plugin's editor down, and the window with it.
    pub fn close(&mut self, effect: &dyn Effect) {
        if self.window != 0 {
            self.place();
        }
        effect.detach();
        if self.window != 0 {
            unsafe {
                (self.x.XDestroyWindow)(self.display, self.window);
                (self.x.XSync)(self.display, 0);
            }
        }
        (self.window, self.floating) = (0, false);
        self.clients.clear();
    }
    /// Serves the editor until the user closes it. An error means that the
    /// connection to TrackCraft ended or the plugin failed.
    pub fn run(&mut self, effect: &dyn Effect, player: &mut Player, parent: RawFd) -> Result<()> {
        ensure!(self.window != 0 || self.floating, "No editor is open");
        let mut tick = Instant::now();
        loop {
            if self.turn(effect) {
                return Ok(());
            }
            if Instant::now() >= tick {
                // Moves edits from the editor to the sound, whose state is saved.
                effect.tend()?;
                player.idle(effect)?;
                tick = Instant::now() + TICK;
            }
            timers(effect);
            if !self.pending() {
                // TrackCraft sends nothing while it waits for the editor.
                let ready = wait(&[effect], tick, &[self.fd(), parent], &|_| {});
                ensure!(!ready[1], "TrackCraft closed the editor");
            }
        }
    }

    /// Handles waiting window events. True once the window should close.
    fn events(&mut self, effect: &dyn Effect) -> bool {
        let mut size = None;
        while unsafe { (self.x.XPending)(self.display) } > 0 {
            let mut event = Event { full: [0; 24] };
            unsafe { (self.x.XNextEvent)(self.display, &mut event) };
            match unsafe { event.kind } {
                CONFIGURE => {
                    let c = unsafe { event.configure };
                    if c.window == self.window {
                        self.place();
                    }
                    if c.window == self.window && c.serial >= self.since {
                        size = Some((c.width.max(1) as u32, c.height.max(1) as u32));
                    }
                }
                KEY_DOWN | KEY_UP => self.pressed(&mut event, effect),
                CLIENT => {
                    let c = unsafe { event.client };
                    if c.message == self.atoms.embed && c.data[1] == REQUEST_FOCUS {
                        // It is typed in from now on, until the window is left.
                        self.taken = true;
                        self.grab(false);
                        for &w in &self.clients {
                            self.tell(w, FOCUS_GAINED, 0);
                        }
                    }
                    if c.message == self.atoms.protocols && c.format == 32 {
                        if c.data[0] as Atom == self.atoms.delete {
                            return true;
                        }
                        if c.data[0] as Atom == self.atoms.ping {
                            unsafe {
                                let root = (self.x.XDefaultRootWindow)(self.display);
                                event.client.window = root;
                                let mask = SUBSTRUCTURE_MASK | REDIRECT_MASK;
                                (self.x.XSendEvent)(self.display, root, 0, mask, &mut event);
                            }
                        }
                    }
                }
                // Destroyed from outside, for example by the window manager.
                DESTROY if unsafe { event.configure.window } == self.window => return true,
                CREATE | DESTROY | MAP | REPARENT | PROPERTY => self.find_clients(),
                kind @ (FOCUS_IN | FOCUS_OUT) => {
                    let f = unsafe { event.focus };
                    if f.window == self.window {
                        self.taken = self.inside();
                        self.grab(false);
                    }
                    // Not when focus moves to the plugin's window or by pointer,
                    // or for as long as a key is held that somebody has grabbed.
                    let held = matches!(f.mode, 1 | 2);
                    if f.window == self.window && !held && !matches!(f.detail, 2 | 5) {
                        for &w in &self.clients {
                            if kind == FOCUS_IN {
                                self.tell(w, ACTIVATE, 0);
                                self.tell(w, FOCUS_GAINED, 0);
                            } else {
                                self.tell(w, FOCUS_LOST, 0);
                                self.tell(w, DEACTIVATE, 0);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        // Only the last of many sizes while dragging. A window kept larger than
        // the editor by the desktop shows its background; resizing it back
        // could fight a tiling window manager forever.
        if let Some((width, height)) = size.filter(|s| *s != self.size) {
            self.size = (width, height);
            if effect.resizable() {
                effect.resize(width, height);
            }
        }
        false
    }

    /// Remembers where the window is, which its own position inside a frame
    /// does not tell.
    fn place(&mut self) {
        let (mut x, mut y, mut child) = (0, 0, 0);
        let known = unsafe {
            let root = (self.x.XDefaultRootWindow)(self.display);
            (self.x.XTranslateCoordinates)(
                self.display,
                self.window,
                root,
                0,
                0,
                &mut x,
                &mut y,
                &mut child,
            )
        };
        if known != 0 {
            self.at = Some((x, y));
        }
    }
    /// Carries out the plugin's last size request.
    fn apply_size(&mut self, effect: &dyn Effect) {
        let wished = effect.room().requests().size.take();
        let Some(size) = wished.filter(|s| *s != self.size) else {
            return;
        };
        let give = give(effect);
        let (x, d, w) = (&self.x, self.display, self.window);
        unsafe {
            (x.XSetWMNormalHints)(d, w, &mut hints(size, None, give));
            self.since = (x.XNextRequest)(d);
            (x.XResizeWindow)(d, w, size.0, size.1);
        }
        self.size = size;
    }

    /// Greets new plugin windows that speak XEmbed, and shows those that wait
    /// for their host to do it. Others are plain child windows.
    fn find_clients(&mut self) {
        let (x, d) = (&self.x, self.display);
        let mut found = vec![];
        unsafe {
            let (mut root, mut parent, mut list, mut count) = (0, 0, null_mut(), 0);
            if (x.XQueryTree)(
                d,
                self.window,
                &mut root,
                &mut parent,
                &mut list,
                &mut count,
            ) != 0
                && !list.is_null()
            {
                found.extend_from_slice(std::slice::from_raw_parts(list, count as usize));
                (x.XFree)(list.cast());
            }
        }
        self.clients.retain(|w| found.contains(w));
        for w in found {
            if self.clients.contains(&w) {
                continue;
            }
            // Its description may still follow.
            unsafe { (self.x.XSelectInput)(self.display, w, PROPERTY_MASK) };
            let Some(mapped) = self.embed_info(w) else {
                continue;
            };
            self.clients.push(w);
            self.tell(w, EMBEDDED, self.window as c_long);
            if mapped {
                unsafe { (self.x.XMapWindow)(self.display, w) };
            }
            self.tell(w, ACTIVATE, 0);
            self.tell(w, FOCUS_GAINED, 0);
        }
    }

    /// Whether an XEmbed window wants to be visible.
    fn embed_info(&self, window: Window) -> Option<bool> {
        let (mut kind, mut format, mut count, mut rest) = (0, 0, 0, 0);
        let mut data = null_mut();
        unsafe {
            let code = (self.x.XGetWindowProperty)(
                self.display,
                window,
                self.atoms.embed_info,
                0,
                2,
                0,
                0,
                &mut kind,
                &mut format,
                &mut count,
                &mut rest,
                &mut data,
            );
            if code != 0 || data.is_null() {
                return None;
            }
            // Xlib hands out 32-bit items as C longs: version, flags.
            let mapped =
                (format == 32 && count >= 2).then(|| *data.cast::<c_long>().add(1) & 1 != 0);
            (self.x.XFree)(data.cast());
            mapped
        }
    }

    fn tell(&self, window: Window, message: c_long, embedder: c_long) {
        let mut event = Event { full: [0; 24] };
        event.client = Client {
            kind: CLIENT,
            serial: 0,
            sent: 0,
            display: self.display,
            window,
            message: self.atoms.embed,
            format: 32,
            data: [0, message, 0, embedder, 0],
        };
        unsafe { (self.x.XSendEvent)(self.display, window, 0, 0, &mut event) };
    }
}
impl Drop for Editor {
    /// The plugin's editor must be detached by now.
    fn drop(&mut self) {
        unsafe {
            if self.window != 0 {
                (self.x.XDestroyWindow)(self.display, self.window);
            }
            (self.x.XCloseDisplay)(self.display);
        }
    }
}

fn give(effect: &dyn Effect) -> Give {
    match effect.resizable() {
        true => effect.give(),
        false => Give::NONE,
    }
}
fn hints(size: (u32, u32), at: Option<(i32, i32)>, give: Give) -> SizeHints {
    let size = [size.0 as c_int, size.1 as c_int];
    let mut hints = SizeHints {
        // Program-chosen size.
        flags: 1 << 3,
        size,
        ..Default::default()
    };
    if let Some((x, y)) = at {
        // Where the user had it, by its contents and not by its frame.
        hints.flags |= 1 | 1 << 9;
        (hints.position, hints.gravity) = ([x, y], 10);
    }
    if !(give.wide && give.tall) {
        // Smallest and largest size.
        hints.flags |= 1 << 4 | 1 << 5;
        let side = |i: usize, free| {
            if free {
                (1, MAX_SIDE as c_int)
            } else {
                (size[i], size[i])
            }
        };
        let (wide, tall) = (side(0, give.wide), side(1, give.tall));
        (hints.min, hints.max) = ([wide.0, tall.0], [wide.1, tall.1]);
    } else if let Some((w, h)) = give.aspect.filter(|a| a.0 > 0 && a.1 > 0) {
        let side = |x: u32| x.min(c_int::MAX as u32) as c_int;
        hints.flags |= 1 << 7;
        hints.aspect = [side(w), side(h), side(w), side(h)];
    }
    hints
}

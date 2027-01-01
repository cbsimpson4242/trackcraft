// SPDX-License-Identifier: GPL-3.0-or-later
//! Dragging out: files go from a window of this program to other programs, by
//! the pointer or over the clipboard. SDL takes files in and gives none away,
//! so this speaks to the display system itself. It does so over a connection
//! (X11) or a queue (Wayland) of its own and on a thread of its own: another
//! program may ask for the list of files at any time, and must not wait for a
//! picture to be drawn here.
//!
//! What a drag is about and when it leaves the program is decided in
//! `studio/outgoing.rs`. Here are only addresses of files.
pub mod picture;
mod wayland;
mod wl;
pub mod x11;
mod xcb;

pub use picture::Picture;
use std::{
    ffi::c_int,
    io::{Read, Write},
    os::{
        fd::{AsRawFd, RawFd},
        unix::{ffi::OsStrExt, net::UnixStream},
    },
    path::{Path, PathBuf},
    sync::{mpsc, Arc},
    thread::JoinHandle,
    time::{Duration, Instant},
};
pub use wl::window as wayland_window;

/// How a drag ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum End {
    /// Another program has taken the files.
    Taken,
    /// It was let go over something that does not take them.
    Refused,
    /// By Escape, or by this program.
    Cancelled,
    /// The other program went away while it was taking them.
    Vanished,
    /// The other program never answered.
    Silent,
    /// It was let go over a window of this program.
    Home,
    /// The files could not be written, or the display system failed.
    Failed,
}
/// What the thread tells.
#[derive(Clone, Debug, PartialEq)]
pub enum News {
    /// The pointer is outside of every window of this program.
    Left,
    /// It is over one again: over which (as `Window::number` gives it) and
    /// where in it, if that is known.
    Back(Option<(u64, f32, f32)>),
    /// What is below the pointer takes files, or does not.
    Over(bool),
    End(End),
    /// On Wayland, SDL does not hear that the button came up at the end of a
    /// drag, and keeps the next press to itself. Here it is.
    Press,
}
/// A window of this program, in the numbers of its display system.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window {
    /// The number of a window on X11, the address of a surface on Wayland.
    pub number: u64,
}
enum Order {
    /// Something that can go out is dragged. Tell when it leaves.
    Watch(Vec<u64>),
    /// It is on its way out. The files follow. With `held` it stays so over
    /// the program's own windows.
    Begin {
        picture: Option<Picture>,
        from: Option<Window>,
        held: bool,
    },
    Files(Vec<PathBuf>),
    /// They will not come.
    Failed,
    Cancel,
    /// The drag inside of the program is over.
    Idle,
    /// The button is up. Says whether that was outside.
    Settle(mpsc::Sender<bool>),
    Clipboard(Vec<PathBuf>, mpsc::Sender<bool>),
    Quit,
}

/// After this long without an answer, another program is given up.
#[derive(Clone, Copy, Debug)]
pub struct Patience {
    /// To say whether it takes what is over it, once the button is up.
    pub answer: Duration,
    /// To ask for the files and to say that it has them.
    pub taking: Duration,
}
impl Default for Patience {
    fn default() -> Self {
        Self {
            answer: Duration::from_secs(2),
            taking: Duration::from_secs(8),
        }
    }
}
type Wake = Arc<dyn Fn() + Send + Sync>;

/// The way out. Dropping it ends the thread and what it still offers.
pub struct Outgoing {
    orders: mpsc::Sender<Order>,
    news: mpsc::Receiver<News>,
    bell: UnixStream,
    thread: Option<JoinHandle<()>>,
    wayland: bool,
    /// SDL takes the button to be down.
    stuck: bool,
    /// How often the thread has looked around.
    #[cfg(test)]
    rounds: Arc<std::sync::atomic::AtomicU64>,
}
impl Outgoing {
    /// On the X display that `name` tells, or the usual one.
    pub fn x11(name: Option<&str>, patience: Patience, wake: Wake) -> Option<Self> {
        let desk = x11::Desk::open(name)?;
        Self::start(false, move |line| x11::run(desk, line, patience), wake)
    }
    /// Over the connection that SDL has.
    ///
    /// # Safety
    /// `display` is an open `wl_display` that stays so until this is dropped.
    pub unsafe fn wayland(
        display: *mut std::ffi::c_void,
        patience: Patience,
        wake: Wake,
    ) -> Option<Self> {
        let desk = wayland::Desk::open(display)?;
        Self::start(true, move |line| wayland::run(desk, line, patience), wake)
    }
    fn start(wayland: bool, run: impl FnOnce(Line) + Send + 'static, wake: Wake) -> Option<Self> {
        let (bell, heard) = UnixStream::pair().ok()?;
        bell.set_nonblocking(true).ok()?;
        heard.set_nonblocking(true).ok()?;
        let (orders, taken) = mpsc::channel();
        let (tell, news) = mpsc::channel();
        let line = Line {
            orders: taken,
            bell: heard,
            news: tell,
            wake,
            #[cfg(test)]
            rounds: Default::default(),
        };
        #[cfg(test)]
        let rounds = line.rounds.clone();
        let thread = std::thread::Builder::new()
            .name("dragging out".into())
            .spawn(move || run(line))
            .ok()?;
        Some(Self {
            orders,
            news,
            bell,
            thread: Some(thread),
            wayland,
            stuck: false,
            #[cfg(test)]
            rounds,
        })
    }
    /// The display system says by itself where the pointer is, and this
    /// program only hears of it over its own windows.
    pub fn is_wayland(&self) -> bool {
        self.wayland
    }
    fn say(&mut self, order: Order) {
        let _ = self.orders.send(order);
        // A full line has rung already.
        let _ = self.bell.write(&[1]);
    }
    pub fn watch(&mut self, own: Vec<Window>) {
        self.say(Order::Watch(own.iter().map(|w| w.number).collect()));
    }
    pub fn begin(&mut self, picture: Option<Picture>, from: Option<Window>, held: bool) {
        self.stuck = self.wayland;
        self.say(Order::Begin {
            picture,
            from,
            held,
        });
    }
    pub fn files(&mut self, files: Vec<PathBuf>) {
        self.say(Order::Files(files));
    }
    pub fn failed(&mut self) {
        self.say(Order::Failed);
    }
    pub fn cancel(&mut self) {
        self.say(Order::Cancel);
    }
    pub fn idle(&mut self) {
        self.say(Order::Idle);
    }
    /// The button is up. True if that was outside, and the drag goes on
    /// without this program.
    pub fn settle(&mut self) -> bool {
        let (tell, told) = mpsc::channel();
        self.say(Order::Settle(tell));
        told.recv_timeout(Duration::from_millis(200))
            .unwrap_or_default()
    }
    /// Put files on the clipboard as file managers do.
    pub fn copy(&mut self, files: Vec<PathBuf>) -> bool {
        let (tell, told) = mpsc::channel();
        self.say(Order::Clipboard(files, tell));
        told.recv_timeout(Duration::from_secs(1)).unwrap_or(false)
    }
    /// Wait until the thread has looked around a few times from now on.
    #[cfg(test)]
    fn look_around(&self) {
        use std::sync::atomic::Ordering::SeqCst;
        let from = self.rounds.load(SeqCst);
        let gone = || self.rounds.load(SeqCst) >= from + 5;
        crate::audio::tests::wait("it does not look around", gone);
    }
    /// SDL says that the button is up. Other versions of it do.
    pub fn up(&mut self) {
        self.stuck = false;
    }
    pub fn news(&mut self) -> Option<News> {
        loop {
            match self.news.try_recv().ok()? {
                News::Press if !std::mem::take(&mut self.stuck) => {}
                other => return Some(other),
            }
        }
    }
}
impl Drop for Outgoing {
    fn drop(&mut self) {
        self.say(Order::Quit);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// The end of the thread.
struct Line {
    orders: mpsc::Receiver<Order>,
    bell: UnixStream,
    news: mpsc::Sender<News>,
    wake: Wake,
    #[cfg(test)]
    rounds: Arc<std::sync::atomic::AtomicU64>,
}
impl Line {
    fn tell(&self, news: News) {
        let _ = self.news.send(news);
        (self.wake)();
    }
    fn next(&mut self) -> Option<Order> {
        // The bell goes silent first, so that no order after it is missed.
        while matches!(self.bell.read(&mut [0; 64]), Ok(1..)) {}
        match self.orders.try_recv() {
            Ok(o) => Some(o),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(Order::Quit),
        }
    }
    /// Wait for an order, for something to read, or for `most`. True if there
    /// is something to read.
    fn wait(&self, fd: RawFd, most: Option<Duration>) -> bool {
        #[cfg(test)]
        self.rounds.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        #[repr(C)]
        struct Poll {
            fd: c_int,
            events: i16,
            revents: i16,
        }
        extern "C" {
            fn poll(list: *mut Poll, count: std::ffi::c_ulong, most: c_int) -> c_int;
        }
        const IN: i16 = 1;
        let one = |fd| Poll {
            fd,
            events: IN,
            revents: 0,
        };
        let mut both = [one(self.bell.as_raw_fd()), one(fd)];
        let most = most.map_or(-1, |d| d.as_millis().min(60_000) as c_int);
        // SAFETY: two entries, both of open files.
        unsafe { poll(both.as_mut_ptr(), 2, most) };
        both[1].revents != 0
    }
}

// ------------------------------------------------------- what is handed over

/// The types of a list of files, the best one first. The two in the middle say
/// that the files are to be copied and not moved; file managers look for them
/// on the clipboard.
pub const LIST: &str = "text/uri-list";
const COPIED: &str = "x-special/gnome-copied-files";
const CUT: &str = "application/x-kde-cutselection";
const PLAIN: [&str; 4] = [
    "text/plain;charset=utf-8",
    "UTF8_STRING",
    "text/plain",
    "STRING",
];
/// What a drag offers.
fn dragged() -> impl Iterator<Item = &'static str> {
    std::iter::once(LIST).chain(PLAIN)
}
/// What the clipboard offers.
fn copied() -> impl Iterator<Item = &'static str> {
    [LIST, COPIED, CUT].into_iter().chain(PLAIN)
}
/// The address of a file.
pub fn address(path: &Path) -> String {
    let mut out = String::from("file://");
    for b in path.as_os_str().as_bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*b as char)
            }
            b => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}
/// The files as one of the types above.
fn written(kind: &str, files: &[PathBuf]) -> Option<Vec<u8>> {
    let lines = |head: &str, end: &str| {
        let all: String = files.iter().map(|f| address(f) + end).collect();
        (head.to_owned() + &all).into_bytes()
    };
    Some(match kind {
        LIST => lines("", "\r\n"),
        COPIED => {
            let mut all = lines("copy\n", "\n");
            all.pop();
            all
        }
        CUT => b"0".to_vec(),
        k if PLAIN.contains(&k) => {
            let all: Vec<&[u8]> = files.iter().map(|f| f.as_os_str().as_bytes()).collect();
            all.join(&b'\n')
        }
        _ => return None,
    })
}
/// Time is up.
fn late(since: Instant, most: Duration) -> bool {
    since.elapsed() >= most
}

#[cfg(test)]
pub mod desk_tests;
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_written_as_every_type_wants_them() {
        let files = [PathBuf::from("/a b/1%.wav"), PathBuf::from("/ä/2.mid")];
        let text = |kind| String::from_utf8(written(kind, &files).unwrap()).unwrap();
        assert_eq!(
            text(LIST),
            "file:///a%20b/1%25.wav\r\nfile:///%C3%A4/2.mid\r\n"
        );
        assert_eq!(
            text(COPIED),
            "copy\nfile:///a%20b/1%25.wav\nfile:///%C3%A4/2.mid"
        );
        assert_eq!(text(CUT), "0");
        for kind in PLAIN {
            assert_eq!(text(kind), "/a b/1%.wav\n/ä/2.mid");
        }
        assert_eq!(written("image/png", &files), None);
        // Whatever is offered can be asked for.
        assert!(copied()
            .chain(dragged())
            .all(|k| written(k, &files).is_some()));
    }
}

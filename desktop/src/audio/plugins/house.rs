// SPDX-License-Identifier: GPL-3.0-or-later
//! The place where plugins live: a process for one of them or for several, or a
//! thread of the program itself.
//!
//! One thread is the main thread of all plugins that live here. It serves the
//! connections on which the program asks for things, the editors, and the timers
//! and descriptors that the plugins register. Each plugin that plays has a
//! thread of its own for blocks, or none if the program's mix calls it directly.
//!
//! A guest arrives through the door, with one connection for blocks and one for
//! everything else. A guest whose plugin fails leaves; the others stay. If the
//! process crashes, its last words are the number of the guest it was working
//! for, so that the program can tell which plugin took the others with it.
use super::{
    editor,
    helper::{self, answer, receive, Player, Served},
    room,
    stage::{self, Live, REST, TICK},
    *,
};
use std::os::fd::RawFd;

/// Sent back through the door ahead of the number of the guest to blame.
pub const LAST_WORDS: u8 = 3;

struct Guest {
    who: u64,
    /// Requests for the main thread. Blocks are among them until it is live.
    socket: UnixStream,
    /// The other connection, for when it goes live.
    second: Option<UnixStream>,
    served: Served,
    live: Option<Live>,
    data: Vec<u8>,
}
impl Guest {
    /// Serves one request. False when the guest leaves.
    fn serve(&mut self, home: Home) -> bool {
        let Some(op) = receive(&mut self.socket, &mut self.data) else {
            return false;
        };
        if let Some(live) = &mut self.live {
            return live.serve(op, &self.data, &mut self.socket);
        }
        if op != helper::LIVE {
            let reply = self.served.serve(op, &self.data);
            let opened = reply.is_ok() || op != helper::OPEN;
            return answer(&mut self.socket, reply).is_ok() && opened;
        }
        let effect = self.served.effect.clone();
        let (Some(effect), Some(second)) = (effect, self.second.take()) else {
            return false;
        };
        let player = std::mem::take(&mut self.served.player);
        let blocks = std::mem::replace(&mut self.socket, second);
        self.live = Live::start(effect, player, blocks, self.who, home);
        self.live.is_some()
    }
}

/// Where this is.
#[derive(Clone, Copy, PartialEq)]
pub enum Home {
    /// A process for one plugin, which ends with it.
    Own,
    /// A process that others may come to.
    Shared,
    /// The program itself.
    Inside,
}

/// Serves guests until the last one has left and nobody is at the door.
fn run(mut door: Option<UnixStream>, first: Option<Guest>, home: Home) {
    let Ok((mut woken, waker)) = UnixStream::pair() else {
        return;
    };
    let _ = woken.set_nonblocking(true);
    let _ = waker.set_nonblocking(true);
    room::listen(waker.as_raw_fd());
    let mut guests: Vec<Guest> = first.into_iter().collect();
    // Work for one guest, and note whose it is.
    let with = |g: &mut Guest, work: &mut dyn FnMut(&mut Guest) -> bool| {
        room::working_for(g.who);
        let stays = work(g);
        room::working_for(0);
        stays
    };
    let leave = |mut g: Guest| {
        room::working_for(g.who);
        if let Some(live) = g.live.take() {
            live.end(home);
        }
        drop(g);
        room::working_for(0);
    };
    loop {
        let mut i = 0;
        while i < guests.len() {
            let stays = with(&mut guests[i], &mut |g| {
                let Guest { live, socket, .. } = g;
                live.as_mut().is_none_or(|l| l.turn(socket, home))
            });
            if stays {
                i += 1;
            } else {
                leave(guests.remove(i));
            }
        }
        if guests.is_empty() && door.is_none() {
            break;
        }
        let live = || {
            guests
                .iter()
                .filter_map(|g| Some((g.who, g.live.as_ref()?)))
        };
        if live().any(|(_, l)| l.pending()) {
            continue;
        }
        let busy = live().any(|(_, l)| l.busy());
        let until = Instant::now() + if busy { TICK } else { REST };
        let mut own: Vec<RawFd> = vec![
            woken.as_raw_fd(),
            door.as_ref().map_or(-1, AsRawFd::as_raw_fd),
        ];
        own.extend(guests.iter().map(|g| g.socket.as_raw_fd()));
        own.extend(live().map(|(_, l)| l.window()));
        let effects: Vec<_> = live().map(|(_, l)| l.effect()).collect();
        let whose: Vec<_> = live().map(|(who, _)| who).collect();
        let before = |i: usize| room::working_for(whose[i]);
        let ready = editor::wait(&effects, until, &own, &before);
        room::working_for(0);
        if ready[0] {
            let mut bytes = [0; 256];
            while woken.read(&mut bytes).is_ok_and(|n| n == bytes.len()) {}
        }
        let count = guests.len();
        for i in (0..count).rev().filter(|i| ready[2 + i]) {
            if !with(&mut guests[i], &mut |g| g.serve(home)) {
                leave(guests.remove(i));
            }
        }
        if ready[1] {
            match door.as_ref().and_then(pass::receive) {
                Some((who, [socket, second])) => guests.push(Guest {
                    who,
                    socket,
                    second: Some(second),
                    served: Served::default(),
                    live: None,
                    data: vec![],
                }),
                None => door = None,
            }
        }
    }
    room::listen(-1);
}

/// Goes on with the only plugin of this process, which plays from now on.
pub fn alone(served: Served, blocks: UnixStream, second: UnixStream) {
    let mut guest = Guest {
        who: 0,
        socket: second,
        second: None,
        served,
        live: None,
        data: vec![],
    };
    let player = std::mem::take(&mut guest.served.player);
    if let Some(effect) = guest.served.effect.clone() {
        guest.live = Live::start(effect, player, blocks, 0, Home::Own);
        if guest.live.is_some() {
            run(None, Some(guest), Home::Own);
        }
    }
}
/// Opens this process to several plugins.
pub fn shared(door: UnixStream) {
    last_words(door.as_raw_fd());
    run(Some(door), None, Home::Shared);
}

// ---- The program itself -------------------------------------------------------

/// The door of the thread that plugins inside of the program live on. It is
/// started for the first of them and stays.
pub fn inside() -> Result<Arc<UnixStream>> {
    static DOOR: Mutex<Option<Arc<UnixStream>>> = Mutex::new(None);
    let mut door = locked(&DOOR);
    if let Some(door) = &*door {
        return Ok(door.clone());
    }
    let (mine, other) = UnixStream::pair()?;
    thread::Builder::new()
        .name("plugins".into())
        .spawn(move || run(Some(other), None, Home::Inside))?;
    let mine = Arc::new(mine);
    *door = Some(mine.clone());
    Ok(mine)
}

// ---- Last words -----------------------------------------------------------------

/// The C layout of `struct sigaction` where its handler comes first.
#[repr(C)]
struct Action {
    handler: unsafe extern "C" fn(i32),
    mask: [u64; 16],
    flags: i32,
    restorer: usize,
}
extern "C" {
    fn sigaction(signal: i32, action: *const Action, old: *mut Action) -> i32;
    fn signal(signal: i32, handler: usize) -> usize;
    fn raise(signal: i32) -> i32;
    fn write(fd: i32, data: *const std::ffi::c_void, size: usize) -> isize;
}
static LAST: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);

/// Tells whom this thread worked for, and lets the signal do what it does. Only
/// calls what a signal handler may call.
unsafe extern "C" fn crashed(number: i32) {
    let mut words = [LAST_WORDS; 9];
    words[1..].copy_from_slice(&room::who().to_ne_bytes());
    let fd = LAST.swap(-1, std::sync::atomic::Ordering::SeqCst);
    if fd >= 0 {
        write(fd, words.as_ptr().cast(), words.len());
    }
    signal(number, 0);
    // Blocked until this returns, and then the end.
    raise(number);
}
fn last_words(door: RawFd) {
    LAST.store(door, std::sync::atomic::Ordering::SeqCst);
    // On the stack that is kept for it, as the thread's own may be used up.
    const ON_STACK: i32 = 0x0800_0000;
    let action = Action {
        handler: crashed,
        mask: [0; 16],
        flags: ON_STACK,
        restorer: 0,
    };
    // Illegal instruction, trap, abort, bus error, arithmetic, bad memory.
    for number in [4, 5, 6, 7, 8, 11] {
        // SAFETY: the handler does nothing that is not allowed in one.
        unsafe { sigaction(number, &action, std::ptr::null_mut()) };
    }
}

/// Serves blocks of a guest that has a thread for them.
pub fn blocks(effect: &dyn helper::Effect, player: Player, socket: UnixStream, home: Home) {
    stage::serve(effect, player, socket, home);
    room::wake();
}

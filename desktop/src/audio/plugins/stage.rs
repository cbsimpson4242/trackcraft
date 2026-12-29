// SPDX-License-Identifier: GPL-3.0-or-later
//! The child process of an instance that plays and is edited at once.
//!
//! One thread waits for blocks on the first connection and does nothing else.
//! The other is the plugin's main thread. It serves the second connection, the
//! editor, and the timers and descriptors that the plugin registers, and passes
//! on whatever the plugin tells: turned knobs, another latency, a new state.
use super::{
    editor::{self, Editor, Place},
    helper::{self, answer, ask, receive, send, Effect, News, Player},
    *,
};
use std::{
    collections::HashSet,
    os::fd::{AsRawFd, FromRawFd, RawFd},
    sync::atomic::{AtomicBool, Ordering::SeqCst},
};

/// Opens the editor at a `Place`, titled by the text behind it. Brings one that
/// is open to the front.
pub const SHOW_EDITOR: u8 = 40;
pub const CLOSE_EDITOR: u8 = 41;
/// Status of what the child says unasked.
pub const TOLD: u8 = 2;
/// Quick enough for meters and callbacks, at a quarter of real time.
const TICK: Duration = Duration::from_millis(20);
/// Between two looks when nothing goes on.
const REST: Duration = Duration::from_millis(500);

/// Another thread should process silence while no blocks come.
static IDLE: AtomicBool = AtomicBool::new(false);

extern "C" {
    fn poll(list: *mut Poll, count: std::ffi::c_ulong, milliseconds: i32) -> i32;
    fn _exit(status: i32) -> !;
}
#[repr(C)]
struct Poll {
    fd: RawFd,
    events: i16,
    found: i16,
}

/// Serves blocks until TrackCraft closes the connection. The plugin's own
/// thread for audio: it never touches anything but the plugin's processing.
fn blocks(effect: &dyn Effect, player: Player, socket: UnixStream) {
    serve(effect, player, socket);
    helper::wake();
}
fn serve(effect: &dyn Effect, mut player: Player, mut socket: UnixStream) {
    let mut data = vec![];
    let mut last = Instant::now();
    loop {
        let mut one = Poll {
            fd: socket.as_raw_fd(),
            events: editor::POLL_IN,
            found: 0,
        };
        let found = unsafe { poll(&mut one, 1, TICK.as_millis() as i32) };
        if found == 0 {
            // Notes that were held when playback stopped must not go on.
            if IDLE.load(SeqCst) && last.elapsed() > TICK * 3 {
                player.keys.release();
                if let Err(e) = player.idle(effect) {
                    helper::tell(News::Failed(format!("{e:#}")));
                    return;
                }
            }
            continue;
        }
        let Some(op) = receive(&mut socket, &mut data) else {
            return;
        };
        last = Instant::now();
        let reply = match op {
            helper::SET => player.set(effect, &data),
            helper::LOCATE => player.locate(effect, &data).map(|_| vec![]),
            op => player.play(effect, op, &data),
        };
        let failed = reply.is_err();
        if answer(&mut socket, reply).is_err() {
            return;
        }
        if failed {
            fail();
        }
    }
}
/// The plugin cannot be used any more. Its error has been sent.
fn fail() -> ! {
    unsafe { _exit(5) }
}

/// Leaves only the last value of each parameter between two hands on it.
fn condense(news: Vec<News>, known: &HashSet<u32>) -> Vec<News> {
    let mut out: Vec<News> = vec![];
    for n in news {
        match n {
            News::Begin(id) | News::Set(id, _) | News::End(id) if !known.contains(&id) => {}
            News::Set(id, value) => {
                let mine = |n: &News| matches!(n, News::Begin(x) | News::Set(x, _) | News::End(x) if *x == id);
                match out.iter_mut().rev().find(|n| mine(n)) {
                    Some(News::Set(_, old)) => *old = value,
                    _ => out.push(News::Set(id, value)),
                }
            }
            n @ (News::Begin(_) | News::End(_)) => out.push(n),
            n if out.contains(&n) => {}
            n => out.push(n),
        }
    }
    out
}

pub fn run(effect: &Arc<dyn Effect>, player: Player, audio: UnixStream) {
    let second = std::env::var(helper::SECOND).ok();
    let Some(fd) = second.and_then(|n| n.parse::<RawFd>().ok()) else {
        return;
    };
    let mut control = unsafe { UnixStream::from_raw_fd(fd) };
    let Ok((mut woken, waker)) = UnixStream::pair() else {
        return;
    };
    let _ = woken.set_nonblocking(true);
    let _ = waker.set_nonblocking(true);
    helper::listen(waker.as_raw_fd());
    let voice = effect.clone();
    let thread = thread::Builder::new().name("audio".into());
    let Ok(thread) = thread.spawn(move || blocks(voice.as_ref(), player, audio)) else {
        return;
    };
    let effect = effect.as_ref();
    let ids = |effect: &dyn Effect| -> HashSet<u32> {
        let all = effect.params().unwrap_or_default();
        all.into_iter().map(|p| p.id).collect()
    };
    let mut known = ids(effect);
    let mut latency = effect.latency();
    let mut window: Option<Editor> = None;
    let mut data = vec![];
    loop {
        if let Err(e) = effect.tend() {
            // It could not start again, and has nothing more to play.
            let why = serde_json::to_vec(&News::Failed(format!("{e:#}")));
            let _ = send(&mut control, TOLD, &why.unwrap_or_default());
            fail();
        }
        let done = thread.is_finished();
        let mut news = helper::news();
        let now = effect.latency();
        if now != latency {
            latency = now;
            news.push(News::Latency(now));
        }
        if news.contains(&News::Rescan) {
            known = ids(effect);
        }
        if window.as_mut().is_some_and(|w| w.turn(effect)) {
            news.push(News::Closed(close(&mut window, effect)));
        }
        for n in condense(news, &known) {
            let Ok(text) = serde_json::to_vec(&n) else {
                continue;
            };
            if send(&mut control, TOLD, &text).is_err() {
                break;
            }
        }
        if done {
            break;
        }
        editor::timers(effect);
        IDLE.store(window.is_some() || effect.restless(), SeqCst);
        if window.as_ref().is_some_and(Editor::pending) {
            continue;
        }
        let busy = IDLE.load(SeqCst);
        let until = Instant::now() + if busy { TICK } else { REST };
        let x = window.as_ref().map_or(-1, Editor::fd);
        let own = [control.as_raw_fd(), woken.as_raw_fd(), x];
        let [asked, woke, _] = editor::wait(effect, until, own);
        if woke {
            let mut bytes = [0; 256];
            while woken.read(&mut bytes).is_ok_and(|n| n == bytes.len()) {}
        }
        if asked {
            let Some(op) = receive(&mut control, &mut data) else {
                break;
            };
            if matches!(op, helper::SNAPSHOT | helper::PARAMS | helper::LOAD) {
                // Only a block takes values in, and there may be none under way.
                IDLE.store(true, SeqCst);
                let end = Instant::now() + REST;
                while effect.restless() && Instant::now() < end && !thread.is_finished() {
                    thread::sleep(Duration::from_millis(1));
                }
                effect.tend().unwrap_or_else(|_| fail());
            }
            let reply = match op {
                SHOW_EDITOR => show(&mut window, effect, &data).map(|_| vec![]),
                CLOSE_EDITOR => {
                    if window.is_some() {
                        helper::tell(News::Closed(close(&mut window, effect)));
                    }
                    Ok(vec![])
                }
                op => ask(effect, op, &data),
            };
            if op == helper::PARAMS {
                known = ids(effect);
            }
            if answer(&mut control, reply).is_err() {
                break;
            }
        }
    }
    close(&mut window, effect);
    // The other thread ends with its connection, which closes along with this
    // one. A plugin that never comes back from a block is left behind.
    let end = Instant::now() + Duration::from_millis(500);
    while !thread.is_finished() && Instant::now() < end {
        thread::sleep(Duration::from_millis(1));
    }
    if !thread.is_finished() {
        unsafe { _exit(3) };
    }
}

fn show(window: &mut Option<Editor>, effect: &dyn Effect, data: &[u8]) -> Result<()> {
    if let Some(window) = window {
        window.raise();
        return Ok(());
    }
    let (place, title): (Place, _) = wire::read_state(data)?;
    let mut new = match place.wayland {
        true => Editor::reach()?,
        false => Editor::connect()?,
    };
    new.show(&String::from_utf8_lossy(title), place, effect)?;
    *window = Some(new);
    Ok(())
}
/// Takes the editor down and returns where it was.
fn close(window: &mut Option<Editor>, effect: &dyn Effect) -> Option<(i32, i32)> {
    let mut old = window.take()?;
    old.close(effect);
    old.at
}

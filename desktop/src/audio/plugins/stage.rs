// SPDX-License-Identifier: GPL-3.0-or-later
//! One plugin that plays and is edited at once, on the side that runs it.
//!
//! One thread waits for blocks on the first connection and does nothing else.
//! Inside of the program there is none, and the mix calls the plugin itself.
//! The plugin's main thread serves the second connection and passes on whatever
//! the plugin tells: turned knobs, another latency, a new state. It is shared by
//! all plugins of a process; see `house.rs`.
use super::{
    editor::{self, Place},
    helper::{self, answer, ask, receive, send, Effect, News, Player},
    house::{self, Home},
    offers::Tell,
    room::Room,
    window::Window,
    *,
};
use std::{collections::HashSet, os::fd::RawFd, sync::atomic::Ordering::SeqCst};

/// Opens the editor at a `Place`, titled by the text behind it. Brings one that
/// is open to the front.
pub const SHOW_EDITOR: u8 = 40;
pub const CLOSE_EDITOR: u8 = 41;
/// Status of what the child says unasked.
pub const TOLD: u8 = 2;
/// Quick enough for meters and callbacks, at a quarter of real time.
pub const TICK: Duration = Duration::from_millis(20);
/// Between two looks when nothing goes on.
pub const REST: Duration = Duration::from_millis(500);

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
pub fn serve(effect: &dyn Effect, mut player: Player, mut socket: UnixStream, home: Home) {
    let room = effect.room();
    let (mut data, mut out) = (vec![], vec![]);
    let mut last = Instant::now();
    loop {
        let mut one = Poll {
            fd: socket.as_raw_fd(),
            events: editor::POLL_IN,
            found: 0,
        };
        let found = unsafe { poll(&mut one, 1, TICK.as_millis() as i32) };
        if found == 0 {
            let idle = last.elapsed() > TICK * 3;
            if idle {
                let was = rank::relax();
                // A block that came just now may have found it urgent still.
                if unsafe { poll(&mut one, 1, 0) } != 0 {
                    rank::resume(was);
                    continue;
                }
            }
            // Notes that were held when playback stopped must not go on.
            if room.idle.load(SeqCst) && idle {
                player.keys.release();
                let _turn = room.turn();
                if let Err(e) = player.idle(effect) {
                    room.tell(News::Failed(format!("{e:#}")));
                    return;
                }
            }
            continue;
        }
        let Some(op) = receive(&mut socket, &mut data) else {
            return;
        };
        last = Instant::now();
        // One vector for all replies, with the head in front of each.
        out.clear();
        let turn = room.turn();
        let reply = match op {
            helper::SET => player.set(effect, &data),
            helper::LOCATE => player.locate(effect, &data),
            op => player.play(effect, op, &data, &mut out),
        };
        drop(turn);
        let failed = reply.is_err();
        if answer(&mut socket, reply.map(|_| std::mem::take(&mut out))).is_err() {
            return;
        }
        if failed {
            fail(home);
            return;
        }
    }
}
/// How a process ends that has told the mix why.
pub(super) const GAVE_UP: i32 = 5;
/// The plugin cannot be used any more. Its error has been sent. A process of its
/// own ends at once, without another call to a plugin in such a state.
fn fail(home: Home) {
    if home == Home::Own {
        unsafe { _exit(GAVE_UP) }
    }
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
            n @ (News::Said(..) | News::Exclusive(..)) => out.push(n),
            n if out.contains(&n) => {}
            n => out.push(n),
        }
    }
    out
}

/// A plugin inside of the program, as its mix calls it.
pub struct Here {
    pub effect: Arc<dyn Effect>,
    pub turn: Mutex<Turn>,
}
pub struct Turn {
    pub player: Player,
    pub reply: Vec<u8>,
    last: Instant,
}
/// Those that wait to be picked up by who asked for them.
static HERE: Mutex<Vec<(u64, Arc<Here>)>> = Mutex::new(vec![]);
pub fn pick_up(who: u64) -> Option<Arc<Here>> {
    let mut all = locked(&HERE);
    let at = all.iter().position(|h| h.0 == who)?;
    Some(all.remove(at).1)
}
impl Here {
    /// One block on the thread that mixes, which waits only so long for its
    /// turn. None if there is none in time.
    pub fn block(
        &self,
        message: &[u8],
        patience: Duration,
    ) -> Option<(Result<()>, MutexGuard<'_, Turn>)> {
        let began = Instant::now();
        let room = self.effect.room();
        loop {
            if let Some(_playing) = room.play() {
                if let Ok(mut turn) = self.turn.try_lock() {
                    let Turn {
                        player,
                        reply,
                        last,
                    } = &mut *turn;
                    *last = began;
                    let done = room::mixing(|| {
                        player.play(self.effect.as_ref(), helper::MORE, message, reply)
                    });
                    return Some((done, turn));
                }
            }
            if began.elapsed() > patience {
                return None;
            }
            std::hint::spin_loop();
        }
    }
    /// Silence while no blocks come, on the main thread.
    fn idle(&self) -> Result<()> {
        let Ok(mut turn) = self.turn.try_lock() else {
            return Ok(());
        };
        if turn.last.elapsed() > TICK * 3 {
            turn.player.keys.release();
            turn.player.idle(self.effect.as_ref())?;
        }
        Ok(())
    }
}

/// A plugin that plays, for the main thread.
pub struct Live {
    effect: Arc<dyn Effect>,
    room: Arc<Room>,
    thread: Option<thread::JoinHandle<()>>,
    here: Option<Arc<Here>>,
    known: HashSet<u32>,
    latency: u32,
    window: Option<Window>,
}
fn ids(effect: &dyn Effect) -> HashSet<u32> {
    let all = effect.params().unwrap_or_default();
    all.into_iter().map(|p| p.id).collect()
}
impl Live {
    /// Answers the request to go live and begins to serve blocks.
    pub fn start(
        effect: Arc<dyn Effect>,
        mut player: Player,
        mut blocks: UnixStream,
        who: u64,
        home: Home,
    ) -> Option<Self> {
        let (mut thread, mut here) = (None, None);
        if home == Home::Inside {
            player.prepare();
            let new = Arc::new(Here {
                effect: effect.clone(),
                turn: Mutex::new(Turn {
                    player,
                    reply: Vec::with_capacity(1 << 17),
                    last: Instant::now(),
                }),
            });
            locked(&HERE).push((who, new.clone()));
            here = Some(new);
            answer(&mut blocks, Ok(vec![])).ok()?;
        } else {
            let voice = effect.clone();
            let run = move || {
                room::working_for(who);
                // The program decides how urgent this thread is; see `rank.rs`.
                let number = rank::number().to_ne_bytes();
                if answer(&mut blocks, Ok(number.to_vec())).is_err() {
                    return;
                }
                house::blocks(voice.as_ref(), player, blocks, home);
            };
            let named = thread::Builder::new().name("audio".into());
            thread = Some(named.spawn(run).ok()?);
        }
        Some(Self {
            known: ids(effect.as_ref()),
            latency: effect.latency(),
            room: effect.room().clone(),
            effect,
            thread,
            here,
            window: None,
        })
    }
    pub fn effect(&self) -> &dyn Effect {
        self.effect.as_ref()
    }
    /// The connection of its editor's window to the screen, or -1.
    pub fn window(&self) -> RawFd {
        self.window.as_ref().map_or(-1, Window::fd)
    }
    pub fn pending(&self) -> bool {
        self.window.as_ref().is_some_and(Window::pending)
    }
    /// Has to be looked at again soon. News from inside of the mix come without
    /// a call.
    pub fn busy(&self) -> bool {
        let recent = |h: &Here| h.turn.try_lock().map_or(true, |t| t.last.elapsed() < REST);
        self.room.idle.load(SeqCst) || self.here.as_deref().is_some_and(recent)
    }
    /// The main thread's share, whenever it comes by. False when it is over.
    pub fn turn(&mut self, control: &mut UnixStream, home: Home) -> bool {
        let effect = self.effect.as_ref();
        let mut wrong = effect.tend().err();
        let idle = self.here.as_ref().filter(|_| self.room.idle.load(SeqCst));
        if let Some(here) = idle.filter(|_| wrong.is_none()) {
            wrong = here.idle().err();
        }
        if let Some(e) = wrong {
            // It could not start again, and has nothing more to play.
            let why = serde_json::to_vec(&News::Failed(format!("{e:#}")));
            let _ = send(control, TOLD, &why.unwrap_or_default());
            fail(home);
            return false;
        }
        let done = self.thread.as_ref().is_some_and(|t| t.is_finished());
        let mut news = self.room.news();
        let now = effect.latency();
        if now != self.latency {
            self.latency = now;
            news.push(News::Latency(now));
        }
        if news.contains(&News::Rescan) {
            self.known = ids(effect);
        }
        if self.window.as_mut().is_some_and(|w| w.turn(effect)) {
            news.extend(close(&mut self.window, effect));
        }
        for n in condense(news, &self.known) {
            let Ok(text) = serde_json::to_vec(&n) else {
                continue;
            };
            if send(control, TOLD, &text).is_err() {
                break;
            }
        }
        if done {
            return false;
        }
        editor::timers(effect);
        let restless = self.window.is_some() || effect.restless();
        self.room.idle.store(restless, SeqCst);
        true
    }
    /// One request on the second connection. False when it is over.
    pub fn serve(&mut self, op: u8, data: &[u8], control: &mut UnixStream) -> bool {
        let effect = self.effect.as_ref();
        if matches!(op, helper::SNAPSHOT | helper::PARAMS | helper::LOAD) {
            // Only a block takes values in, and there may be none under way.
            self.room.idle.store(true, SeqCst);
            let end = Instant::now() + REST;
            let over = || self.thread.as_ref().is_some_and(|t| t.is_finished());
            while effect.restless() && Instant::now() < end && !over() {
                if let Some(here) = &self.here {
                    let _ = here.idle();
                }
                thread::sleep(Duration::from_millis(1));
            }
            if effect.tend().is_err() {
                // The next look finds the same, and says so.
                self.room.restart.store(true, SeqCst);
            }
        }
        let reply = match op {
            SHOW_EDITOR => show(&mut self.window, effect, data).map(|_| vec![]),
            CLOSE_EDITOR => {
                let news = close(&mut self.window, effect);
                news.into_iter().for_each(|n| self.room.tell(n));
                Ok(vec![])
            }
            helper::TELL => match serde_json::from_slice(data) {
                Ok(Tell::Desk(desk)) => {
                    *locked(&self.room.desk) = desk;
                    if let Some(w) = &mut self.window {
                        w.follow(effect);
                    }
                    Ok(vec![])
                }
                _ => ask(effect, op, data),
            },
            op => ask(effect, op, data),
        };
        if op == helper::PARAMS {
            self.known = ids(effect);
        }
        answer(control, reply).is_ok()
    }
    /// Takes the editor down and waits for the thread that plays, which ends
    /// with its connection. A plugin that never comes back from a block is left
    /// behind.
    pub fn end(mut self, home: Home) {
        close(&mut self.window, self.effect.as_ref());
        let end = Instant::now() + Duration::from_millis(500);
        let busy = |l: &Self| match (&l.thread, &l.here) {
            (Some(t), _) => !t.is_finished(),
            // The mix still holds on to it.
            (_, Some(h)) => Arc::strong_count(h) > 1,
            _ => false,
        };
        while busy(&self) && Instant::now() < end {
            thread::sleep(Duration::from_millis(1));
        }
        if busy(&self) {
            if home == Home::Own {
                unsafe { _exit(3) };
            }
            std::mem::forget(self.effect.clone());
        }
    }
}

fn show(window: &mut Option<Window>, effect: &dyn Effect, data: &[u8]) -> Result<()> {
    if let Some(window) = window {
        window.raise(effect);
        return Ok(());
    }
    let (place, title): (Place, _) = wire::read_state(data)?;
    *window = Some(Window::open(
        &String::from_utf8_lossy(title),
        place,
        effect,
    )?);
    Ok(())
}
/// Takes the editor down, and tells where it was and how large.
fn close(window: &mut Option<Window>, effect: &dyn Effect) -> Vec<News> {
    let Some(old) = window.take() else {
        return vec![];
    };
    let (at, size) = old.close(effect);
    let size = size.map(|s| News::Sized(s.0, s.1));
    size.into_iter().chain([News::Closed(at)]).collect()
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! Instances that play. Each has a process of its own, which outlives the mix
//! that uses it: an edit prepares another mix, and that one goes on with the
//! same instances, their tails and their open editors.
//!
//! The mixing thread talks to the process on one connection, and only through
//! [`Lease::block`]. It sends a block and waits for the answer for at most
//! [`PATIENCE`]. A plugin that needs longer is left alone until its answer
//! arrives, and the track goes on without it; after [`HANG`] it is ended. The
//! lock around the connection is never waited for.
//!
//! While it waits the thread sleeps in the system, with a limit, and so does the
//! one that hands out the work of a block if only threads that wait like this
//! still have some; see `pool.rs`. The core is free for the plugin all the time.
//! Its thread is one step less urgent than the one that waits; see `rank.rs`.
//!
//! Everything else goes over a second connection, by a thread of the instance
//! that takes [`Job`]s, so whoever asks never waits either. What the plugin says
//! comes back as [`Word`]s.
use super::{
    helper::News,
    offers::{Item, Offers, Purpose, Tell},
    process::Process,
    rank::Rank,
    stage,
    wire::Received,
    *,
};
use crate::audio::pool::Away;
use std::{
    cell::Cell,
    collections::{HashMap, VecDeque},
    sync::{
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::*},
        mpsc, Condvar, Weak,
    },
};

/// How long the mix waits for a block that is late.
const PATIENCE: u32 = if cfg!(test) { 1000 } else { 20 };
/// However late the callback of the device is, a plugin gets so long in it.
const LEAST: Duration = Duration::from_millis(1);
thread_local! {
    /// When this thread has to be done, if it is the callback.
    static DUE: Cell<Option<Instant>> = const { Cell::new(None) };
}
/// While this lives, no plugin is waited for after that moment. The mix far
/// ahead has more time than the callback, where all that is played has to be
/// done before the device is out of sound.
pub(in crate::audio) struct Due(Option<Instant>);
impl Due {
    pub fn by(at: Instant) -> Self {
        Self(DUE.replace(Some(at)))
    }
    fn within(patience: u32) -> Duration {
        let all = Duration::from_millis(patience.into());
        // Most tests let a loaded machine take its time.
        match DUE.get().filter(|_| !cfg!(test) || patience != PATIENCE) {
            Some(at) => all.min(at.saturating_duration_since(Instant::now()).max(LEAST)),
            None => all,
        }
    }
}
impl Drop for Due {
    fn drop(&mut self) {
        DUE.set(self.0);
    }
}
/// After so long without an answer a plugin is ended.
pub const HANG: Duration = Duration::from_secs(2);
/// How long playback waits at its start for plugins that are still loading.
/// The others join in once they are ready.
pub const WAIT: Duration = Duration::from_secs(5);
/// How often the settings of a plugin that has changed are taken down, for when
/// it crashes. One that needs long for it is asked less often.
const TAKE_DOWN: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 5 });
/// So many times as long as the last one took.
const TAKE_DOWN_REST: u32 = 50;
/// Words of a plugin that are kept.
const SAYINGS: usize = 100;
/// Texts of values kept for one instance.
const TEXTS: usize = 8192;

/// How an instance is doing.
#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    Loading,
    Running,
    /// Its process ended, and why.
    Failed(String),
}
/// Something to do away from both the mix and the screen.
#[derive(Clone, Debug)]
pub enum Job {
    /// Take over these settings.
    Load(State, Vec<(u32, f64)>),
    /// Report the settings.
    Save,
    Params,
    Text(u32, f64),
    /// Set a parameter to what these words mean.
    Say(u32, String),
    /// Only tell what they mean.
    Mean(u32, String),
    Editor(Place, String),
    CloseEditor,
    Presets,
    Preset(presets::Preset),
    Arrange(Wanted, bool),
    /// What it is and has, now that this may be something else.
    Describe,
    /// What it offers besides, and something for it to know or to do.
    Offers,
    Tell(Tell),
    /// The plugin's entries for the menu of a parameter, or its own.
    Menu(Option<u32>),
    /// An exclusive message for the next block.
    Exclusive(Vec<u8>),
    /// The settings as a preset, and settings that came as one.
    Keep,
    Take(Vec<u8>),
    /// Hand over values that were set, as no mix does it now.
    Deliver,
}
/// What an instance has to say.
#[derive(Clone, Debug, PartialEq)]
pub enum Word {
    Opened(Opened),
    News(News),
    /// The settings as they are now, with the number of the last change that is
    /// in them.
    Saved(Vec<Param>, State),
    Params(Vec<Param>),
    Presets(Vec<presets::Preset>),
    /// The editor is open, or could not be opened.
    Editor(Result<(), String>),
    /// Something could not be done, but the plugin goes on.
    Problem(String),
    Failed(String),
    /// Another set of things that it offers, or a menu for this parameter.
    Offers,
    Menu(Option<u32>, Vec<Item>),
    /// The state for a preset file.
    Kept(State),
    /// What some words mean for a parameter, if they mean anything.
    Meant(u32, String, Option<f64>),
}

/// Settings that an instance was last told or has reported.
#[derive(Default)]
struct Synced {
    state: State,
    values: HashMap<u32, f64>,
}
struct Audio {
    way: Way,
    rank: Rank,
    /// An answer is still to come, since then.
    owed: Option<Instant>,
}
/// How blocks reach the plugin.
enum Way {
    /// Over a connection, to whichever process it is in.
    Line(Link),
    /// By a call, as it is inside of the program.
    Here(Arc<stage::Here>),
}
/// Reply and progress of the second connection.
struct Talk {
    socket: UnixStream,
    replies: mpsc::Receiver<(u8, Vec<u8>)>,
}
impl Drop for Talk {
    /// The listening thread holds on to the same connection.
    fn drop(&mut self) {
        let _ = self.socket.shutdown(std::net::Shutdown::Both);
    }
}
pub struct Instance {
    uid: u64,
    path: PathBuf,
    id: String,
    pub label: String,
    status: Mutex<Status>,
    /// Told whenever the status changes.
    changed: Condvar,
    audio: Mutex<Option<Audio>>,
    /// The process it is in, and the number it has there.
    home: Mutex<Option<(Arc<Process>, u64)>>,
    has: Mutex<Opened>,
    words: Mutex<Vec<Word>>,
    jobs: Mutex<mpsc::Sender<Job>>,
    synced: Mutex<Synced>,
    offers: Mutex<Offers>,
    /// What it was last told about its track and its parameters.
    told: Mutex<(Option<offers::Track>, Vec<offers::Mark>)>,
    /// What it says in words, how bad each is, the last ones last.
    said: Mutex<VecDeque<(i32, String)>>,
    /// Exclusive messages from it that nobody has fetched yet, how many there
    /// were, and how many were lost either way.
    long: Mutex<long::Long>,
    pub longs: AtomicU64,
    pub dropped: AtomicU64,
    /// The settings that it last reported, for when it has crashed.
    last: Mutex<Option<(Vec<Param>, State)>>,
    /// Something changed since then.
    stirred: AtomicBool,
    /// Values for the next block.
    wishes: Mutex<Vec<(u32, f64)>>,
    wished: AtomicBool,
    texts: Mutex<HashMap<(u32, u64), Option<String>>>,
    /// Which playback uses it, and for how many mixes.
    tenant: Mutex<(u64, usize)>,
    /// When that playback went on in place of another one, counted over all.
    turn: AtomicU64,
    wanted: Mutex<Wanted>,
    pub editing: AtomicBool,
    /// Another one is to take its place.
    retired: AtomicBool,
    /// How long the mix waits for a late block, in milliseconds.
    patience: AtomicU32,
    latency: AtomicU32,
    tail: AtomicU32,
    /// Share of a processor, smoothed, and blocks that came too late.
    load: AtomicU32,
    pub misses: AtomicU64,
    /// Bytes read from the second connection.
    progress: AtomicU64,
    /// The longest that the mix was held up by one block, in microseconds, and
    /// the real-time priority that the plugin's thread had after the last one.
    #[cfg(test)]
    pub held: (AtomicU64, AtomicU32),
    /// How often it was prepared for another rate.
    #[cfg(test)]
    pub turns: AtomicU32,
}

/// Instances that something still holds on to.
static ALL: Mutex<Vec<Weak<Instance>>> = Mutex::new(vec![]);
thread_local! {
    /// The playback whose mix is being prepared on this thread.
    static TENANT: Cell<u64> = const { Cell::new(0) };
}

/// A number that no other instance has.
pub fn fresh() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    let keys = std::collections::hash_map::RandomState::new();
    keys.build_hasher().finish().max(1)
}
/// The instance with this number, if it runs. While one playback goes over into
/// another both have one of their own, and the later one is meant.
pub fn find(uid: u64) -> Option<Arc<Instance>> {
    let all: Vec<_> = locked(&ALL).iter().filter_map(Weak::upgrade).collect();
    let mine = |i: &Arc<Instance>| uid != 0 && i.uid == uid && !i.retired.load(Relaxed);
    last(all.into_iter().filter(mine))
}
/// The one of the playback that went on last, or else the first one.
fn last(all: impl Iterator<Item = Arc<Instance>>) -> Option<Arc<Instance>> {
    all.reduce(|a, b| {
        let later = b.turn.load(Relaxed) > a.turn.load(Relaxed);
        if later {
            b
        } else {
            a
        }
    })
}
/// This playback goes on in place of another one on the same device. What it
/// uses is meant from now on, also while the other one can still be heard.
pub fn lead(tenant: u64) {
    static TURNS: AtomicU64 = AtomicU64::new(1);
    let turn = TURNS.fetch_add(1, Relaxed);
    for i in locked(&ALL).iter().filter_map(Weak::upgrade) {
        if locked(&i.tenant).0 == tenant {
            i.turn.store(turn, Relaxed);
        }
    }
}
/// Let another process take the place of this one, from the settings that the
/// session has. It begins with the next mix that wants it.
pub fn retire(uid: u64) {
    while let Some(old) = find(uid) {
        old.retired.store(true, Relaxed);
    }
}

/// While this lives, mixes made on this thread play, and share instances with
/// others of the same playback.
pub struct Stage(u64);
impl Stage {
    pub fn enter(tenant: u64) -> Self {
        Self(TENANT.replace(tenant))
    }
}
impl Drop for Stage {
    fn drop(&mut self) {
        TENANT.set(self.0);
    }
}

/// The right of one mix to use an instance.
pub(super) struct Lease {
    of: Arc<Instance>,
    /// The first one of this playback.
    pub fresh: bool,
}
impl Lease {
    /// Whether another one has the same instance.
    pub fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.of, &other.of)
    }
}
impl Drop for Lease {
    fn drop(&mut self) {
        let mut tenant = locked(&self.of.tenant);
        tenant.1 = tenant.1.saturating_sub(1);
    }
}
/// The mix that is being prepared plays.
pub(super) fn on_stage() -> bool {
    TENANT.get() != 0
}
/// None if the mix that is being prepared does not play.
pub(super) fn lease(plugin: &Plugin, wanted: Wanted) -> Option<Lease> {
    let tenant = TENANT.get();
    if tenant == 0 {
        return None;
    }
    let found = {
        let mut all = locked(&ALL);
        all.retain(|i| i.strong_count() > 0);
        let mine: Vec<_> = all
            .iter()
            .filter_map(Weak::upgrade)
            .filter(|i| i.is_for(plugin, wanted.rate))
            .collect();
        drop(all);
        let has = |i: &Arc<Instance>, same: bool| {
            let now = locked(&i.tenant);
            (now.0 == tenant) == same && (same || now.1 == 0)
        };
        // This playback goes on with its own one, whoever has left another.
        let own = last(mine.iter().filter(|i| has(i, true)).cloned());
        let free = || last(mine.iter().filter(|i| has(i, false)).cloned());
        own.map(|i| (i, true))
            .or_else(|| free().map(|i| (i, false)))
            .and_then(|(i, same)| {
                let mut now = locked(&i.tenant);
                if now.0 != tenant && now.1 > 0 {
                    // Somebody was faster.
                    return None;
                }
                *now = (tenant, now.1 + 1);
                drop(now);
                Some((i, !same))
            })
    };
    let (instance, fresh) = found.unwrap_or_else(|| {
        let new = Instance::start(plugin, wanted);
        *locked(&new.tenant) = (tenant, 1);
        (new, true)
    });
    instance.follow(plugin);
    instance.want(wanted);
    Some(Lease {
        of: instance,
        fresh,
    })
}
/// Load what these plugins need, all at once, and wait for them for a while.
/// The instances live for as long as what is returned.
pub fn prepare<'a>(plugins: impl Iterator<Item = (&'a Plugin, Wanted)>) -> Vec<Arc<Instance>> {
    let tenant = TENANT.get();
    // One that another playback still has is of no use to this one, which starts
    // its own then. That is what has to be waited for.
    let known = |p: &Plugin, rate| {
        let all: Vec<_> = locked(&ALL).iter().filter_map(Weak::upgrade).collect();
        last(all.into_iter().filter(|i| {
            let now = locked(&i.tenant);
            i.is_for(p, rate) && (tenant == 0 || now.0 == tenant || now.1 == 0)
        }))
    };
    let all: Vec<_> = plugins
        .filter(|(p, _)| p.uid() != 0)
        .map(|(p, wanted)| match known(p, wanted.rate) {
            Some(i) => {
                // It is prepared for another rate now, and not by the mix.
                if tenant != 0 && i.rate() != wanted.rate {
                    i.want(wanted);
                }
                i
            }
            None => Instance::start(p, wanted),
        })
        .collect();
    let end = Instant::now() + WAIT;
    for i in &all {
        i.ready(end);
    }
    all
}

impl Lease {
    /// What the plugin has, as far as anyone knows by now.
    pub fn has(&self, plugin: &Plugin) -> Opened {
        match *locked(&self.of.status) {
            Status::Running => self.of.has(),
            _ => plugin.has.clone(),
        }
        .with(plugin.instrument)
    }
    /// Adds values that were set by hand. True if there were any.
    pub fn wishes(&self, sets: &mut Vec<(u32, f64)>) -> bool {
        if !self.of.wished.load(Acquire) {
            return false;
        }
        let Ok(mut all) = self.of.wishes.try_lock() else {
            return false;
        };
        self.of.wished.store(false, Release);
        sets.extend(all.drain(..));
        true
    }
    /// One block. False if the plugin has nothing for it, for whatever reason.
    pub fn block(&self, message: &[u8], outs: usize, pcm: &mut [f32], to: &mut Received) -> bool {
        let i = &self.of;
        // Only held while the process is being opened or ended.
        let Ok(mut audio) = i.audio.try_lock() else {
            return false;
        };
        let Some(a) = audio.as_mut() else {
            return false;
        };
        let patience = Due::within(i.patience.load(Relaxed));
        #[cfg(test)]
        let began = Instant::now();
        let done = a.block(message, outs, pcm, to, patience);
        #[cfg(test)]
        {
            let held = began.elapsed().as_micros() as u64;
            i.held.0.fetch_max(held, Relaxed);
            i.held.1.store(a.rank.now().unwrap_or(0) as u32, Relaxed);
        }
        match done {
            Ok(true) => {
                i.latency.store(to.latency, Relaxed);
                i.tail.store(to.tail, Relaxed);
                if !to.said.is_empty() {
                    i.heard_long(&to.said);
                }
                let old = f32::from_bits(i.load.load(Relaxed));
                let load = old + (to.load - old) * 0.02;
                i.load.store(load.to_bits(), Relaxed);
                true
            }
            Ok(false) => {
                i.misses.fetch_add(1, Relaxed);
                false
            }
            Err(e) => {
                let mut why = format!("{e:#}");
                if let Way::Line(link) = &mut a.way {
                    link.failed = true;
                    // The farewell takes longer than the mix has. A process that
                    // others are in only ends if it does not answer.
                    if !(link.told && link.process.is_shared()) {
                        if why == late().to_string() {
                            why = link.process.give_up(link.who).unwrap_or(why);
                        }
                        bury(&link.process, link.who);
                    }
                }
                i.fail(why);
                false
            }
        }
    }
}
impl Audio {
    fn block(
        &mut self,
        message: &[u8],
        outs: usize,
        pcm: &mut [f32],
        to: &mut Received,
        patience: Duration,
    ) -> Result<bool> {
        let link = match &mut self.way {
            Way::Line(link) => link,
            Way::Here(here) => {
                let Some((done, turn)) = here.block(message, patience) else {
                    return Ok(false);
                };
                done?;
                to.read_more(&turn.reply, outs, pcm)?;
                return Ok(true);
            }
        };
        if link.failed {
            return Ok(false);
        }
        // Nobody has to keep a core busy until this thread is back.
        let _away = Away::begin();
        if let Some(since) = self.owed {
            // Not worth waiting for. A look is enough.
            if !link.look()? {
                ensure!(since.elapsed() < HANG, late());
                return Ok(false);
            }
            link.finish()?;
            self.owed = None;
        }
        let began = Instant::now();
        link.ask(helper::MORE, message, HANG)?;
        self.rank.raise();
        loop {
            let left = patience.saturating_sub(began.elapsed());
            if left.is_zero() {
                self.rank.lower();
                self.owed = Some(began);
                return Ok(false);
            }
            if link.answer(Some(left))? {
                break;
            }
        }
        link.finish()?;
        to.read_more(&link.reply, outs, pcm)?;
        Ok(true)
    }
}
/// Ends a process, on a thread that has the time to wait for it.
fn bury(process: &Arc<Process>, who: u64) {
    let _ = locked(grave()).send((process.clone(), who));
}
type Grave = Mutex<mpsc::Sender<(Arc<Process>, u64)>>;
/// The way to that thread. It is started along with the first instance.
fn grave() -> &'static Grave {
    static GRAVE: std::sync::OnceLock<Grave> = std::sync::OnceLock::new();
    GRAVE.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<(Arc<Process>, u64)>();
        let _ = thread::Builder::new()
            .name("plugin-end".into())
            .spawn(move || {
                for (process, who) in rx {
                    // One that crashed says how, if it gets a moment.
                    thread::sleep(Duration::from_millis(50));
                    process.end(who);
                }
            });
        Mutex::new(tx)
    })
}
trait With {
    fn with(self, instrument: bool) -> Self;
}
impl With for Opened {
    /// A document decides what a plugin is used for.
    fn with(self, instrument: bool) -> Self {
        Self { instrument, ..self }
    }
}

impl Instance {
    /// Begin to load a plugin with its settings.
    pub fn start(plugin: &Plugin, wanted: Wanted) -> Arc<Self> {
        grave();
        let (tx, rx) = mpsc::channel();
        let new = Arc::new(Self {
            uid: plugin.uid(),
            path: plugin.path.clone(),
            id: plugin.id.clone(),
            label: plugin.label.clone(),
            status: Mutex::new(Status::Loading),
            changed: Condvar::new(),
            audio: Mutex::new(None),
            home: Mutex::new(None),
            has: Mutex::new(plugin.has.clone()),
            words: Mutex::default(),
            jobs: Mutex::new(tx),
            synced: Mutex::new(Synced {
                state: plugin.state.clone(),
                values: plugin.params.iter().map(|p| (p.id, p.value)).collect(),
            }),
            offers: Mutex::default(),
            told: Mutex::default(),
            said: Mutex::default(),
            long: Mutex::default(),
            longs: AtomicU64::new(0),
            dropped: AtomicU64::new(0),
            last: Mutex::default(),
            stirred: AtomicBool::new(false),
            wishes: Mutex::default(),
            wished: AtomicBool::new(false),
            texts: Mutex::default(),
            tenant: Mutex::new((0, 0)),
            turn: AtomicU64::new(0),
            wanted: Mutex::new(wanted),
            editing: AtomicBool::new(false),
            retired: AtomicBool::new(false),
            patience: AtomicU32::new(PATIENCE),
            latency: AtomicU32::new(plugin.latency(wanted.rate)),
            tail: AtomicU32::new(plugin.tail(wanted.rate)),
            load: AtomicU32::new(0),
            misses: AtomicU64::new(0),
            progress: AtomicU64::new(0),
            #[cfg(test)]
            held: Default::default(),
            #[cfg(test)]
            turns: Default::default(),
        });
        locked(&ALL).push(Arc::downgrade(&new));
        let (weak, plugin) = (Arc::downgrade(&new), plugin.clone());
        #[cfg(test)]
        let (config, display) = (config(), DISPLAY.with(|d| d.borrow().clone()));
        let run = move || {
            #[cfg(test)]
            {
                if let Ok(dir) = config {
                    use_config(&dir);
                }
                DISPLAY.with(|d| *d.borrow_mut() = display);
            }
            desk(&weak, &plugin, wanted, &rx);
        };
        let thread = thread::Builder::new().name("plugin".into());
        if let Err(e) = thread.spawn(run) {
            new.fail(told!("Cannot start a thread for the plugin: {e}", e));
        }
        new
    }
    /// The same for a mix at some rate. One that stopped at another rate, which
    /// it may not have been made for, gets a new start.
    fn is_for(&self, p: &Plugin, rate: Rate) -> bool {
        if self.is(p) && self.rate() != rate && matches!(self.status(), Status::Failed(_)) {
            self.retired.store(true, Relaxed);
        }
        self.is(p)
    }
    fn is(&self, p: &Plugin) -> bool {
        !self.retired.load(Relaxed)
            && p.uid() != 0
            && self.uid == p.uid()
            && self.path == p.path
            && self.id == p.id
    }
    pub fn uid(&self) -> u64 {
        self.uid
    }
    pub fn status(&self) -> Status {
        locked(&self.status).clone()
    }
    /// Whether it runs by then, or has failed.
    pub fn ready(&self, end: Instant) -> bool {
        let mut now = locked(&self.status);
        while *now == Status::Loading {
            let Some(left) = end.checked_duration_since(Instant::now()) else {
                return false;
            };
            let woken = self.changed.wait_timeout(now, left);
            now = woken.unwrap_or_else(|e| e.into_inner()).0;
        }
        *now == Status::Running
    }
    pub fn has(&self) -> Opened {
        // Blocks tell these two before the news of them comes.
        Opened {
            latency: self.latency.load(Relaxed),
            tail: self.tail.load(Relaxed),
            ..locked(&self.has).clone()
        }
    }
    /// Frames of delay as of the last block.
    #[cfg(test)]
    pub fn latency(&self) -> u32 {
        self.latency.load(Relaxed)
    }
    /// Share of one processor core that it needs, 0 to 1 and beyond.
    pub fn load(&self) -> f32 {
        f32::from_bits(self.load.load(Relaxed))
    }
    /// Changes its status only if it is this one.
    fn pass(&self, from: &Status, to: Status) {
        let mut now = locked(&self.status);
        if *now == *from {
            *now = to;
            self.changed.notify_all();
        }
    }
    fn set_status(&self, to: Status) {
        *locked(&self.status) = to;
        self.changed.notify_all();
    }
    /// The first reason is the one that counts.
    fn fail(&self, why: String) {
        let mut now = locked(&self.status);
        if matches!(*now, Status::Failed(_)) {
            return;
        }
        *now = Status::Failed(why.clone());
        self.changed.notify_all();
        drop(now);
        self.editing.store(false, Relaxed);
        locked(&self.words).push(Word::Failed(why));
    }
    /// Waits until it is known why it has failed.
    fn failing(&self, end: Instant) {
        let mut now = locked(&self.status);
        while !matches!(*now, Status::Failed(_)) {
            let Some(left) = end.checked_duration_since(Instant::now()) else {
                return;
            };
            let woken = self.changed.wait_timeout(now, left);
            now = woken.unwrap_or_else(|e| e.into_inner()).0;
        }
    }
    /// Everything it has said since the last time.
    pub fn listen(&self) -> Vec<Word> {
        std::mem::take(&mut *locked(&self.words))
    }
    fn say(&self, word: Word) {
        locked(&self.words).push(word);
    }
    /// Ask for something. The answer comes with `listen`.
    pub fn order(&self, job: Job) {
        let _ = locked(&self.jobs).send(job);
    }
    /// How long a block may wait for it.
    #[cfg(test)]
    pub fn hurry(&self, milliseconds: u32) {
        self.patience.store(milliseconds, Relaxed);
    }
    /// Move a parameter from the next block on.
    pub fn set(&self, id: u32, value: f64) {
        self.stirred.store(true, Relaxed);
        locked(&self.synced).values.insert(id, value);
        let mut all = locked(&self.wishes);
        all.retain(|w| w.0 != id);
        all.push((id, value));
        self.wished.store(true, Release);
        drop(all);
        if locked(&self.tenant).1 == 0 {
            self.order(Job::Deliver);
        }
    }
    /// Without a mix there are no blocks to go along with.
    fn deliver(&self) -> Result<()> {
        if locked(&self.tenant).1 > 0 || !self.wished.load(Acquire) {
            return Ok(());
        }
        let mut audio = locked(&self.audio);
        let Some(a) = audio.as_mut().filter(|a| a.owed.is_none()) else {
            return Ok(());
        };
        let all = std::mem::take(&mut *locked(&self.wishes));
        self.wished.store(false, Release);
        for (id, value) in all {
            let data = [&id.to_ne_bytes()[..], &value.to_ne_bytes()].concat();
            match &mut a.way {
                Way::Line(link) => drop(link.request(helper::SET, &data, OPEN_TIMEOUT)?),
                Way::Here(here) => here.effect.set(id, value),
            }
        }
        Ok(())
    }
    /// The plugin itself has moved a parameter, so it need not be told.
    pub fn heard(&self, id: u32, value: f64) {
        locked(&self.synced).values.insert(id, value);
    }
    /// What it offers besides its sound, as far as it has told.
    pub fn offers(&self) -> Offers {
        locked(&self.offers).clone()
    }
    /// A look at it without a copy.
    pub fn offered<T>(&self, look: impl FnOnce(&Offers) -> T) -> T {
        look(&locked(&self.offers))
    }
    /// Tells the plugin what is around it, if that is news to it.
    pub fn introduce(&self, track: offers::Track, marks: Vec<offers::Mark>) {
        let (shows, wants) = self.offered(|o| (o.marks, o.track));
        let mut told = locked(&self.told);
        if wants && told.0.as_ref() != Some(&track) {
            told.0 = Some(track.clone());
            self.order(Job::Tell(Tell::Track(track)));
        }
        if shows && told.1 != marks {
            told.1.clone_from(&marks);
            self.order(Job::Tell(Tell::Marks(marks)));
        }
    }
    /// What it has said in words, the last ones last.
    pub fn sayings(&self) -> Vec<(i32, String)> {
        locked(&self.said).iter().cloned().collect()
    }
    /// Exclusive messages that it sent since the last time.
    pub fn exclusive(&self) -> Vec<Vec<u8>> {
        let mut all = locked(&self.long);
        let out = all.iter().map(|m| m.1.to_vec()).collect();
        all.clear();
        out
    }
    /// Called by the mix, which does not wait.
    fn heard_long(&self, said: &long::Long) {
        self.longs.fetch_add(said.iter().count() as u64, Relaxed);
        self.dropped.fetch_add(said.dropped.into(), Relaxed);
        if let Ok(mut all) = self.long.try_lock() {
            // Once nobody listens, the last ones are not worth more.
            all.add(said, Some(0));
        }
    }
    /// The settings that the plugin had last, as far as it told, for after a
    /// crash. None if nothing is known that `plugin` does not say already.
    pub fn last(&self, plugin: &Plugin) -> Option<Plugin> {
        let (params, state) = locked(&self.last).clone()?;
        let mut new = plugin.clone();
        new.absorb(params, state);
        // Whatever moved since is known by its value.
        let synced = locked(&self.synced);
        for p in &mut new.params {
            if let Some(value) = synced.values.get(&p.id).filter(|v| v.is_finite()) {
                p.value = value.clamp(p.min, p.max);
            }
        }
        (new.valid() && new != *plugin).then_some(new)
    }
    fn take_down(&self, params: Vec<Param>, state: State) {
        *locked(&self.last) = Some((params, state));
    }
    /// What each parameter was last told to be, or told to be itself.
    pub fn values(&self) -> HashMap<u32, f64> {
        locked(&self.synced).values.clone()
    }
    /// The settings that it has reported have been taken over.
    pub fn agree(&self, plugin: &Plugin) {
        let mut synced = locked(&self.synced);
        synced.state = plugin.state.clone();
        synced.values = plugin.params.iter().map(|p| (p.id, p.value)).collect();
    }
    /// Bring it to the settings that the session has, wherever they differ.
    pub fn follow(&self, plugin: &Plugin) {
        let mut synced = locked(&self.synced);
        if synced.state != plugin.state {
            synced.state = plugin.state.clone();
            synced.values = plugin.params.iter().map(|p| (p.id, p.value)).collect();
            drop(synced);
            self.order(Job::Load(plugin.state.clone(), plugin.moved()));
            return;
        }
        let other = |p: &&Param| synced.values.get(&p.id) != Some(&p.value);
        let moved: Vec<_> = plugin.params.iter().filter(other).collect();
        let moved: Vec<_> = moved.iter().map(|p| (p.id, p.value)).collect();
        drop(synced);
        for (id, value) in moved {
            self.set(id, value);
        }
    }
    /// The rate that it runs at, or will in a moment.
    pub fn rate(&self) -> Rate {
        locked(&self.wanted).rate
    }
    fn want(&self, wanted: Wanted) {
        let old = std::mem::replace(&mut *locked(&self.wanted), wanted);
        if old != wanted {
            let again = old.rate != wanted.rate;
            if again {
                #[cfg(test)]
                self.turns.fetch_add(1, Relaxed);
                self.pass(&Status::Running, Status::Loading);
            }
            self.order(Job::Arrange(wanted, again));
        }
    }
    /// A value in the plugin's own words, once it has been asked for them.
    pub fn text(&self, id: u32, value: f64) -> Option<String> {
        let mut all = locked(&self.texts);
        if all.len() > TEXTS {
            all.clear();
        }
        match all.get(&(id, value.to_bits())) {
            Some(known) => known.clone(),
            None => {
                all.insert((id, value.to_bits()), None);
                drop(all);
                self.order(Job::Text(id, value));
                None
            }
        }
    }
    /// End the process at once.
    fn end(&self) {
        let home = locked(&self.home).clone();
        if let Some((process, who)) = home {
            process.end(who);
        }
    }
    /// Whether it runs inside of the program.
    #[cfg(test)]
    pub fn inside(&self) -> bool {
        locked(&self.home).as_ref().is_some_and(|h| h.0.is_inside())
    }
    /// It stopped because another plugin in its process did.
    pub fn taken_along(&self) -> bool {
        let home = locked(&self.home).clone();
        home.is_some_and(|(process, who)| process.blames_another(who))
    }
    /// The others in its process, or those that were in it when it ended.
    pub fn others(&self) -> Vec<(u64, String)> {
        let home = locked(&self.home).clone();
        home.map_or(vec![], |(process, who)| process.others(who))
    }
}
impl Drop for Instance {
    /// The process is asked to unload in peace, and ended if it does not. That
    /// takes a moment, which nobody here has to wait for.
    fn drop(&mut self) {
        let audio = self.audio.get_mut().unwrap_or_else(|e| e.into_inner());
        if let Some((process, who)) = locked(&self.home).as_ref().filter(|h| h.0.is_shared()) {
            process.leave(*who);
        }
        if let Some(mut audio) = audio.take() {
            // One that stopped by itself, and was told of, unloads nothing.
            if let (Way::Line(link), Status::Failed(_)) = (&mut audio.way, self.status()) {
                link.failed |= link.process.wait(Duration::ZERO).is_some();
            }
            let close = move || drop(audio);
            // Tests notice a child that ends in the wrong way.
            if cfg!(test) {
                close();
            } else {
                let _ = thread::Builder::new().spawn(close);
            }
        } else {
            self.end();
        }
    }
}
/// A value of a running instance in its own words.
pub fn text(uid: u64, id: u32, value: f64) -> Option<String> {
    find(uid)?.text(id, value)
}

// ---- The instance's own threads ------------------------------------------------

/// Opens the plugin and then does what it is asked to, one thing at a time.
fn desk(to: &Weak<Instance>, plugin: &Plugin, wanted: Wanted, jobs: &mpsc::Receiver<Job>) {
    let talk = match open(to, plugin, wanted) {
        Ok(talk) => talk,
        Err(e) => {
            if let Some(i) = to.upgrade() {
                i.fail(format!("{e:#}"));
            }
            return;
        }
    };
    let mut waiting = VecDeque::from([Job::Offers]);
    let mut due = Instant::now() + TAKE_DOWN;
    // Ends with the instance, which holds the other end.
    loop {
        let job = match waiting.pop_front() {
            Some(job) => job,
            None => match jobs.recv_timeout(TAKE_DOWN) {
                Ok(job) => job,
                Err(mpsc::RecvTimeoutError::Timeout) => Job::Deliver,
                Err(_) => return,
            },
        };
        waiting.extend(jobs.try_iter());
        let Some(i) = to.upgrade() else { return };
        if matches!(job, Job::Save) && waiting.iter().any(|j| matches!(j, Job::Save)) {
            continue;
        }
        if let Err(e) = i.work(&talk, job) {
            if !matches!(i.status(), Status::Failed(_)) {
                i.say(Word::Problem(format!("{e:#}")));
            }
        }
        if Instant::now() >= due && i.status() == Status::Running {
            let began = Instant::now();
            // Only once it has something else to say than the last time.
            if i.stirred.swap(false, Relaxed) {
                let _ = i
                    .snapshot(&talk)
                    .map(|(params, state)| i.take_down(params, state));
            }
            due = Instant::now() + TAKE_DOWN.max(began.elapsed() * TAKE_DOWN_REST);
        }
    }
}
fn open(to: &Weak<Instance>, plugin: &Plugin, wanted: Wanted) -> Result<Talk> {
    // Refused before there is even a process, if nobody approved the file.
    let request = plugin.request(false, true, wanted)?;
    let (mut link, socket) = Link::place(plugin, false)?;
    if let Some(i) = to.upgrade() {
        *locked(&i.home) = Some((link.process.clone(), link.who));
    }
    let has = link
        .open(&request, plugin.state.bytes()?)
        .with_context(|| told!("Cannot open {label}", label = plugin.label))?;
    ensure!(
        has.instrument || !plugin.instrument,
        "{label} is not an instrument",
        label = plugin.label
    );
    ensure!(
        has.latency <= wanted.rate.hz() * 2,
        "Plugin latency exceeds two seconds"
    );
    let rank = Rank::new(link.request(helper::LIVE, &[], OPEN_TIMEOUT)?);
    let way = match stage::pick_up(link.who).filter(|_| link.process.is_inside()) {
        Some(here) => {
            // Its connection has done its part. The place in the list stays.
            link.who = 0;
            Way::Here(here)
        }
        None => Way::Line(link),
    };
    let i = to.upgrade().context("No longer needed")?;
    let (tx, replies) = mpsc::channel();
    let ear = socket.try_clone()?;
    let weak = to.clone();
    let thread = thread::Builder::new().name("plugin-ear".into());
    thread.spawn(move || hear(&weak, ear, &tx))?;
    i.latency.store(has.latency, Relaxed);
    i.tail.store(has.tail, Relaxed);
    *locked(&i.has) = has.clone();
    *locked(&i.audio) = Some(Audio {
        way,
        rank,
        owed: None,
    });
    i.say(Word::Opened(has));
    // Another rate that was asked for since then comes first.
    if i.rate() == wanted.rate {
        i.set_status(Status::Running);
    }
    Ok(Talk { socket, replies })
}
/// Reads the second connection for as long as there is one.
fn hear(to: &Weak<Instance>, mut socket: UnixStream, replies: &mpsc::Sender<(u8, Vec<u8>)>) {
    let mut one = || -> std::io::Result<(u8, Vec<u8>)> {
        let mut head = [0; 5];
        socket.read_exact(&mut head)?;
        let size = u32::from_ne_bytes([head[1], head[2], head[3], head[4]]) as usize;
        if size > MAX_MESSAGE {
            return Err(ErrorKind::InvalidData.into());
        }
        let mut data = vec![];
        while data.len() < size {
            let at = data.len();
            data.resize(size.min(at + (1 << 20)), 0);
            socket.read_exact(&mut data[at..])?;
            if let Some(i) = to.upgrade() {
                i.progress.fetch_add(1, Relaxed);
            }
        }
        Ok((head[0], data))
    };
    while let Ok((status, data)) = one() {
        if status != stage::TOLD {
            if replies.send((status, data)).is_err() {
                return;
            }
            continue;
        }
        let Some(i) = to.upgrade() else { return };
        match serde_json::from_slice(&data) {
            Ok(News::Failed(why)) => i.fail(why),
            Ok(news) => {
                if matches!(
                    news,
                    News::Set(..) | News::Dirty | News::Values | News::End(_)
                ) {
                    i.stirred.store(true, Relaxed);
                }
                match &news {
                    News::Set(id, value) => i.heard(*id, *value),
                    News::Latency(frames) => {
                        i.latency.store(*frames, Relaxed);
                        locked(&i.has).latency = *frames;
                    }
                    News::Closed(_) => i.editing.store(false, Relaxed),
                    News::Rescan | News::Texts => locked(&i.texts).clear(),
                    News::Tail(frames) => {
                        i.tail.store(*frames, Relaxed);
                        locked(&i.has).tail = *frames;
                    }
                    News::Offers => i.order(Job::Offers),
                    News::Shape => i.order(Job::Describe),
                    News::Menu(param) => i.order(Job::Menu(*param)),
                    News::Said(how, words) => {
                        let mut all = locked(&i.said);
                        if all.len() >= SAYINGS {
                            all.pop_front();
                        }
                        all.push_back((*how, words.clone()));
                    }
                    News::Exclusive(all, dropped) => {
                        let mut list = long::Long::default();
                        all.iter().for_each(|m| {
                            list.push(0, m);
                        });
                        list.dropped = *dropped;
                        i.heard_long(&list);
                    }
                    _ => {}
                }
                i.say(Word::News(news));
            }
            Err(_) => {}
        }
    }
    // The process is gone. How it ended says more than that it did.
    let Some(i) = to.upgrade() else { return };
    let home = locked(&i.home).clone();
    let Some((process, who)) = home else { return };
    let why = process.explain(who, Duration::from_millis(500));
    let code = process.wait(Duration::ZERO).and_then(|s| s.code());
    if code == Some(super::stage::GAVE_UP) {
        // The reason is on its way to the mix, and says more than this.
        i.failing(Instant::now() + Duration::from_millis(500));
    }
    i.fail(why);
}

impl Instance {
    /// One request on the second connection. The limit is for each stretch
    /// without any progress.
    fn ask(&self, talk: &Talk, op: u8, data: &[u8]) -> Result<Vec<u8>> {
        let mut socket = &talk.socket;
        let mut message = Vec::with_capacity(5 + data.len());
        message.push(op);
        message.extend((data.len() as u32).to_ne_bytes());
        message.extend(data);
        socket.set_write_timeout(Some(OPEN_TIMEOUT))?;
        // Whatever ended the process says why.
        let gone = || match self.status() {
            Status::Failed(why) => anyhow!("{why}", why),
            _ => anyhow!("The plugin process closed its connection"),
        };
        socket.write_all(&message).map_err(|_| gone())?;
        let mut last = (self.progress.load(Relaxed), Instant::now());
        loop {
            match talk.replies.recv_timeout(Duration::from_millis(100)) {
                Ok((0, reply)) => return Ok(reply),
                Ok((_, why)) => bail!("{what}", what = String::from_utf8_lossy(&why).into_owned()),
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err(gone()),
                Err(_) => {
                    let now = self.progress.load(Relaxed);
                    if now != last.0 {
                        last = (now, Instant::now());
                    }
                    if last.1.elapsed() > OPEN_TIMEOUT {
                        self.fail(late().to_string());
                        self.end();
                        return Err(late());
                    }
                }
            }
        }
    }
    fn snapshot(&self, talk: &Talk) -> Result<(Vec<Param>, State)> {
        let reply = self.ask(talk, helper::SNAPSHOT, &[])?;
        let (params, state) = wire::read_state(&reply)?;
        Ok((params, State::new(state)))
    }
    /// Asks what it offers now.
    fn look(&self, talk: &Talk) -> Result<()> {
        let reply = self.ask(talk, helper::OFFERS, &[])?;
        let new: Offers = serde_json::from_slice(&reply)?;
        let mut now = locked(&self.offers);
        if *now != new {
            *now = new;
            drop(now);
            self.say(Word::Offers);
        }
        Ok(())
    }
    fn work(&self, talk: &Talk, job: Job) -> Result<()> {
        let with = |id: u32, rest: &[u8]| [&id.to_ne_bytes()[..], rest].concat();
        match job {
            Job::Load(state, moved) => {
                if !state.bytes()?.is_empty() {
                    self.ask(talk, helper::LOAD, state.bytes()?)?;
                }
                // The block that comes next brings the parameters beside it.
                let mut all = locked(&self.wishes);
                all.splice(0..0, moved);
                self.wished.store(true, Release);
                drop(all);
                locked(&self.texts).clear();
                self.deliver()?;
            }
            Job::Deliver => self.deliver()?,
            Job::Save => {
                self.deliver()?;
                self.stirred.store(false, Relaxed);
                let (params, state) = self.snapshot(talk)?;
                self.take_down(params.clone(), state.clone());
                self.say(Word::Saved(params, state));
            }
            Job::Params => {
                let reply = self.ask(talk, helper::PARAMS, &[])?;
                self.say(Word::Params(serde_json::from_slice(&reply)?));
            }
            Job::Text(id, value) => {
                let reply = self.ask(talk, helper::SHOW, &with(id, &value.to_ne_bytes()))?;
                let text = String::from_utf8(reply).ok().filter(|t| !t.is_empty());
                locked(&self.texts).insert((id, value.to_bits()), text);
            }
            Job::Say(id, words) => {
                let reply = self.ask(talk, helper::READ, &with(id, words.as_bytes()))?;
                let value = f64::from_ne_bytes(reply[..].try_into()?);
                self.set(id, value);
                self.say(Word::News(News::Set(id, value)));
            }
            Job::Mean(id, words) => {
                let reply = self.ask(talk, helper::READ, &with(id, words.as_bytes()));
                let value = reply.ok().and_then(|r| r[..].try_into().ok());
                let value = value.map(f64::from_ne_bytes).filter(|v| v.is_finite());
                self.say(Word::Meant(id, words, value));
            }
            Job::Editor(place, title) => {
                let data = wire::with_state(&place, title.as_bytes())?;
                let done = self.ask(talk, stage::SHOW_EDITOR, &data).map(drop);
                self.editing.store(done.is_ok(), Relaxed);
                self.say(Word::Editor(done.map_err(|e| format!("{e:#}"))));
            }
            Job::CloseEditor => {
                self.ask(talk, stage::CLOSE_EDITOR, &[])?;
            }
            Job::Presets => {
                let reply = self.ask(talk, helper::PRESETS, &[])?;
                self.say(Word::Presets(serde_json::from_slice(&reply)?));
            }
            Job::Preset(preset) => {
                self.ask(talk, helper::PRESET, &serde_json::to_vec(&preset)?)?;
                locked(&self.texts).clear();
                self.say(Word::News(News::Dirty));
            }
            Job::Arrange(wanted, again) => {
                let asked = self.ask(talk, helper::ARRANGE, &serde_json::to_vec(&wanted)?);
                if !again {
                    asked?;
                    return self.look(talk);
                }
                // As many frames as before are another latency at another rate,
                // and it says nothing by itself of a number that stays.
                let done = asked.and_then(|_| self.work(talk, Job::Describe));
                match done {
                    Err(e) => self.fail(format!("{e:#}")),
                    Ok(()) if self.rate() == wanted.rate => {
                        self.pass(&Status::Loading, Status::Running);
                    }
                    Ok(()) => {}
                }
            }
            Job::Describe => {
                let has = self.ask(talk, helper::DESCRIBE, &[])?;
                let has: Opened = serde_json::from_slice(&has)?;
                self.latency.store(has.latency, Relaxed);
                self.tail.store(has.tail, Relaxed);
                *locked(&self.has) = has.clone();
                self.say(Word::Opened(has));
                self.look(talk)?;
            }
            Job::Offers => self.look(talk)?,
            Job::Tell(what) => {
                self.ask(talk, helper::TELL, &serde_json::to_vec(&what)?)?;
                if matches!(what, Tell::Layout(_) | Tell::Program(..)) {
                    self.look(talk)?;
                }
            }
            Job::Menu(param) => {
                let reply = self.ask(talk, helper::MENU, &serde_json::to_vec(&param)?)?;
                self.say(Word::Menu(param, serde_json::from_slice(&reply)?));
            }
            Job::Exclusive(message) => {
                let sent = self.ask(talk, helper::MESSAGE, &message);
                if sent.is_err() {
                    self.dropped.fetch_add(1, Relaxed);
                }
                sent?;
            }
            Job::Keep => {
                self.deliver()?;
                let state = self.ask(talk, helper::KEEP, &[Purpose::Preset as u8])?;
                self.say(Word::Kept(State::new(&state)));
            }
            Job::Take(state) => {
                let data = [&[Purpose::Preset as u8][..], &state].concat();
                self.ask(talk, helper::TAKE, &data)?;
                locked(&self.texts).clear();
                self.say(Word::News(News::Dirty));
            }
        }
        Ok(())
    }
}

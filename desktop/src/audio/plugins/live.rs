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
//! Everything else goes over a second connection, by a thread of the instance
//! that takes [`Job`]s, so whoever asks never waits either. What the plugin says
//! comes back as [`Word`]s.
use super::{helper::News, stage, wire::Received, *};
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
/// After so long without an answer a plugin is ended.
const HANG: Duration = Duration::from_secs(2);
/// How long playback waits at its start for plugins that are still loading.
/// The others join in once they are ready.
pub const WAIT: Duration = Duration::from_secs(5);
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
    Editor(Place, String),
    CloseEditor,
    Presets,
    Preset(presets::Preset),
    Arrange(Wanted),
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
}

/// Settings that an instance was last told or has reported.
#[derive(Default)]
struct Synced {
    state: State,
    values: HashMap<u32, f64>,
}
struct Audio {
    link: Link,
    /// An answer is still to come, since then.
    owed: Option<Instant>,
}
/// Reply and progress of the second connection.
struct Talk {
    socket: UnixStream,
    replies: mpsc::Receiver<(u8, Vec<u8>)>,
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
    child: Mutex<Option<Arc<Mutex<Child>>>>,
    has: Mutex<Opened>,
    words: Mutex<Vec<Word>>,
    jobs: Mutex<mpsc::Sender<Job>>,
    synced: Mutex<Synced>,
    /// Values for the next block.
    wishes: Mutex<Vec<(u32, f64)>>,
    wished: AtomicBool,
    texts: Mutex<HashMap<(u32, u64), Option<String>>>,
    /// Which playback uses it, and for how many mixes.
    tenant: Mutex<(u64, usize)>,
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
/// The instance with this number, if it runs.
pub fn find(uid: u64) -> Option<Arc<Instance>> {
    let all = locked(&ALL);
    let mut found = all.iter().filter_map(Weak::upgrade);
    found.find(|i| uid != 0 && i.uid == uid && !i.retired.load(Relaxed))
}
/// Let another process take the place of this one, from the settings that the
/// session has. It begins with the next mix that wants it.
pub fn retire(uid: u64) {
    if let Some(old) = find(uid) {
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
impl Drop for Lease {
    fn drop(&mut self) {
        let mut tenant = locked(&self.of.tenant);
        tenant.1 = tenant.1.saturating_sub(1);
    }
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
        let mut mine = all
            .iter()
            .filter_map(Weak::upgrade)
            .filter(|i| i.is(plugin));
        mine.find_map(|i| {
            let mut now = locked(&i.tenant);
            let (same, free) = (now.0 == tenant, now.1 == 0);
            if !free && !same {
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
    let known = |p: &Plugin| find(p.uid()).filter(|i| i.is(p));
    let all: Vec<_> = plugins
        .filter(|(p, _)| p.uid() != 0)
        .map(|(p, wanted)| known(p).unwrap_or_else(|| Instance::start(p, wanted)))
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
            Status::Running => locked(&self.of.has).clone(),
            _ => plugin.has.clone(),
        }
        .with(plugin.instrument)
    }
    pub fn tail(&self) -> u32 {
        self.of.tail.load(Relaxed)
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
        let patience = Duration::from_millis(i.patience.load(Relaxed).into());
        match a.block(message, outs, pcm, to, patience) {
            Ok(true) => {
                i.latency.store(to.latency, Relaxed);
                i.tail.store(to.tail, Relaxed);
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
                // The farewell takes longer than the mix has.
                a.link.failed = true;
                bury(&a.link.child);
                i.fail(format!("{e:#}"));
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
        if self.link.failed {
            return Ok(false);
        }
        if let Some(since) = self.owed {
            // Not worth waiting for. A look is enough.
            if !self.link.answer(Some(Duration::from_micros(1)))? {
                ensure!(since.elapsed() < HANG, late());
                return Ok(false);
            }
            self.link.finish()?;
            self.owed = None;
        }
        let began = Instant::now();
        self.link.ask(helper::ALSO, message, HANG)?;
        loop {
            let left = patience.saturating_sub(began.elapsed());
            if left.is_zero() {
                self.owed = Some(began);
                return Ok(false);
            }
            if self.link.answer(Some(left))? {
                break;
            }
        }
        self.link.finish()?;
        to.read(&self.link.reply, outs, pcm)?;
        Ok(true)
    }
}
/// Ends a process, on a thread that has the time to wait for it.
fn bury(child: &Arc<Mutex<Child>>) {
    let _ = locked(grave()).send(child.clone());
}
/// The way to that thread. It is started along with the first instance.
fn grave() -> &'static Mutex<mpsc::Sender<Arc<Mutex<Child>>>> {
    static GRAVE: std::sync::OnceLock<Mutex<mpsc::Sender<Arc<Mutex<Child>>>>> =
        std::sync::OnceLock::new();
    GRAVE.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Arc<Mutex<Child>>>();
        let _ = thread::Builder::new()
            .name("plugin-end".into())
            .spawn(move || {
                for child in rx {
                    // One that crashed says how, if it gets a moment.
                    thread::sleep(Duration::from_millis(50));
                    super::end(&mut locked(&child));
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
            child: Mutex::new(None),
            has: Mutex::new(plugin.has.clone()),
            words: Mutex::default(),
            jobs: Mutex::new(tx),
            synced: Mutex::new(Synced {
                state: plugin.state.clone(),
                values: plugin.params.iter().map(|p| (p.id, p.value)).collect(),
            }),
            wishes: Mutex::default(),
            wished: AtomicBool::new(false),
            texts: Mutex::default(),
            tenant: Mutex::new((0, 0)),
            wanted: Mutex::new(wanted),
            editing: AtomicBool::new(false),
            retired: AtomicBool::new(false),
            patience: AtomicU32::new(PATIENCE),
            latency: AtomicU32::new(plugin.has.latency),
            tail: AtomicU32::new(plugin.has.tail),
            load: AtomicU32::new(0),
            misses: AtomicU64::new(0),
            progress: AtomicU64::new(0),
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
            new.fail(format!("Cannot start a thread for the plugin: {e}"));
        }
        new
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
        locked(&self.has).clone()
    }
    /// Frames of delay as of the last block.
    pub fn latency(&self) -> u32 {
        self.latency.load(Relaxed)
    }
    /// Share of one processor core that it needs, 0 to 1 and beyond.
    pub fn load(&self) -> f32 {
        f32::from_bits(self.load.load(Relaxed))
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
    /// Move a parameter from the next block on.
    #[cfg(test)]
    pub fn hurry(&self, milliseconds: u32) {
        self.patience.store(milliseconds, Relaxed);
    }
    pub fn set(&self, id: u32, value: f64) {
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
            a.link.request(helper::SET, &data, OPEN_TIMEOUT)?;
        }
        Ok(())
    }
    /// The plugin itself has moved a parameter, so it need not be told.
    pub fn heard(&self, id: u32, value: f64) {
        locked(&self.synced).values.insert(id, value);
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
    fn want(&self, wanted: Wanted) {
        if std::mem::replace(&mut *locked(&self.wanted), wanted) != wanted {
            self.order(Job::Arrange(wanted));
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
        let child = locked(&self.child).clone();
        if let Some(child) = child {
            super::end(&mut locked(&child));
        }
    }
}
impl Drop for Instance {
    /// The process is asked to unload in peace, and ended if it does not. That
    /// takes a moment, which nobody here has to wait for.
    fn drop(&mut self) {
        let audio = self.audio.get_mut().unwrap_or_else(|e| e.into_inner());
        if let Some(audio) = audio.take() {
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
    let mut waiting = VecDeque::new();
    // Ends with the instance, which holds the other end.
    while let Some(job) = waiting.pop_front().or_else(|| jobs.recv().ok()) {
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
    }
}
fn open(to: &Weak<Instance>, plugin: &Plugin, wanted: Wanted) -> Result<Talk> {
    // Refused before there is even a process, if nobody approved the file.
    let request = plugin.request(false, true, wanted)?;
    let (socket, other) = UnixStream::pair()?;
    let mut link = Link::spawn(Some(&other))?;
    drop(other);
    if let Some(i) = to.upgrade() {
        *locked(&i.child) = Some(link.child.clone());
    }
    let has = link
        .open(&request, plugin.state.bytes()?)
        .with_context(|| format!("Cannot open {}", plugin.label))?;
    ensure!(
        has.instrument || !plugin.instrument,
        "{} is not an instrument",
        plugin.label
    );
    ensure!(
        has.latency <= crate::session::RATE * 2,
        "Plugin latency exceeds two seconds"
    );
    link.request(helper::LIVE, &[], OPEN_TIMEOUT)?;
    let i = to.upgrade().context("No longer needed")?;
    let (tx, replies) = mpsc::channel();
    let ear = socket.try_clone()?;
    let weak = to.clone();
    let thread = thread::Builder::new().name("plugin-ear".into());
    thread.spawn(move || hear(&weak, ear, &tx))?;
    i.latency.store(has.latency, Relaxed);
    i.tail.store(has.tail, Relaxed);
    *locked(&i.has) = has.clone();
    *locked(&i.audio) = Some(Audio { link, owed: None });
    i.say(Word::Opened(has));
    i.set_status(Status::Running);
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
                match &news {
                    News::Set(id, value) => i.heard(*id, *value),
                    News::Latency(frames) => {
                        i.latency.store(*frames, Relaxed);
                        locked(&i.has).latency = *frames;
                    }
                    News::Closed(_) => i.editing.store(false, Relaxed),
                    News::Rescan => locked(&i.texts).clear(),
                    _ => {}
                }
                i.say(Word::News(news));
            }
            Err(_) => {}
        }
    }
    // The process is gone. How it ended says more than that it did.
    let Some(i) = to.upgrade() else { return };
    let child = locked(&i.child).clone();
    let end = Instant::now() + Duration::from_millis(500);
    while let Some(child) = &child {
        let status = locked(child).try_wait();
        match status {
            Ok(Some(status)) => {
                i.fail(format!("The plugin process crashed ({status})"));
                break;
            }
            Ok(None) if Instant::now() < end => thread::sleep(Duration::from_millis(2)),
            _ => break,
        }
    }
    i.fail("The plugin process closed its connection".into());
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
            Status::Failed(why) => anyhow!("{why}"),
            _ => anyhow!("The plugin process closed its connection"),
        };
        socket.write_all(&message).map_err(|_| gone())?;
        let mut last = (self.progress.load(Relaxed), Instant::now());
        loop {
            match talk.replies.recv_timeout(Duration::from_millis(100)) {
                Ok((0, reply)) => return Ok(reply),
                Ok((_, why)) => bail!("{}", String::from_utf8_lossy(&why)),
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
                let reply = self.ask(talk, helper::SNAPSHOT, &[])?;
                let (params, state) = wire::read_state(&reply)?;
                self.say(Word::Saved(params, State::new(state)));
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
            Job::Arrange(wanted) => {
                self.ask(talk, helper::ARRANGE, &serde_json::to_vec(&wanted)?)?;
            }
        }
        Ok(())
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! CLAP 1.x host. Declarations follow the ABI of the public CLAP headers.
use super::{
    editor::{self, View},
    helper::{fits, text, Bus, Clock, Effect, Library, Note, EDITING, LAYOUT, MAX_BUSES},
    spread::Spread,
    *,
};
use std::{
    cell::Cell,
    ffi::{c_char, c_int, c_ulong, c_void, CStr, CString},
    os::{fd::RawFd, unix::ffi::OsStrExt},
    ptr::{null, null_mut},
    sync::atomic::{AtomicBool, AtomicU32, Ordering::SeqCst},
};

/// C `bool`, read as a byte so that no plugin value is invalid in Rust.
type Bool = u8;

#[repr(C)]
struct Version(u32, u32, u32);

#[repr(C)]
struct Entry {
    version: Version,
    init: unsafe extern "C" fn(*const c_char) -> Bool,
    deinit: unsafe extern "C" fn(),
    get_factory: unsafe extern "C" fn(*const c_char) -> *const Factory,
}
#[repr(C)]
struct Factory {
    count: unsafe extern "C" fn(*const Factory) -> u32,
    descriptor: unsafe extern "C" fn(*const Factory, u32) -> *const Descriptor,
    create: unsafe extern "C" fn(*const Factory, *const ClapHost, *const c_char) -> *const Raw,
}
/// Leading fields only; the struct is always read through a plugin's pointer.
#[repr(C)]
struct Descriptor {
    version: Version,
    id: *const c_char,
    name: *const c_char,
    vendor: *const c_char,
    url: *const c_char,
    manual_url: *const c_char,
    support_url: *const c_char,
    revision: *const c_char,
    description: *const c_char,
    features: *const *const c_char,
}
#[repr(C)]
struct Raw {
    desc: *const Descriptor,
    data: *mut c_void,
    init: unsafe extern "C" fn(*const Raw) -> Bool,
    destroy: unsafe extern "C" fn(*const Raw),
    activate: unsafe extern "C" fn(*const Raw, f64, u32, u32) -> Bool,
    deactivate: unsafe extern "C" fn(*const Raw),
    start: unsafe extern "C" fn(*const Raw) -> Bool,
    stop: unsafe extern "C" fn(*const Raw),
    reset: unsafe extern "C" fn(*const Raw),
    process: unsafe extern "C" fn(*const Raw, *const Process) -> i32,
    extension: unsafe extern "C" fn(*const Raw, *const c_char) -> *const c_void,
    on_main_thread: unsafe extern "C" fn(*const Raw),
}
#[repr(C)]
struct Buffer {
    data32: *mut *mut f32,
    data64: *mut *mut f64,
    channels: u32,
    latency: u32,
    constant_mask: u64,
}
#[repr(C)]
struct Process {
    steady_time: i64,
    frames: u32,
    transport: *const Transport,
    inputs: *const Buffer,
    outputs: *mut Buffer,
    input_count: u32,
    output_count: u32,
    in_events: *const InputEvents,
    out_events: *const OutputEvents,
}
#[repr(C)]
struct Header {
    size: u32,
    time: u32,
    space: u16,
    kind: u16,
    flags: u32,
}
#[repr(C)]
struct ParamValue {
    header: Header,
    id: u32,
    cookie: *mut c_void,
    note_id: i32,
    port: i16,
    channel: i16,
    key: i16,
    value: f64,
}
#[repr(C)]
struct NoteEvent {
    header: Header,
    note_id: i32,
    port: i16,
    channel: i16,
    key: i16,
    velocity: f64,
}
#[repr(C)]
struct MidiEvent {
    header: Header,
    port: u16,
    data: [u8; 3],
}
#[repr(C)]
struct ExpressionEvent {
    header: Header,
    what: i32,
    note_id: i32,
    port: i16,
    channel: i16,
    key: i16,
    value: f64,
}
enum Played {
    Note(NoteEvent),
    Midi(MidiEvent),
    Expression(ExpressionEvent),
}
impl Played {
    fn header(&self) -> &Header {
        match self {
            Self::Note(e) => &e.header,
            Self::Midi(e) => &e.header,
            Self::Expression(e) => &e.header,
        }
    }
}
/// One block's events, each kind in time order.
#[derive(Default)]
struct Events {
    params: Vec<ParamValue>,
    notes: Vec<Played>,
    /// Both together in time order: whether it is a note, and its position.
    order: Vec<(bool, usize)>,
}
impl Events {
    /// Prepares `order`. A parameter goes ahead of a note on the same frame.
    fn arrange(&mut self) {
        self.order.clear();
        let mut param = 0;
        for (i, note) in self.notes.iter().enumerate() {
            let time = note.header().time;
            while self
                .params
                .get(param)
                .is_some_and(|p| p.header.time <= time)
            {
                self.order.push((false, param));
                param += 1;
            }
            self.order.push((true, i));
        }
        self.order
            .extend((param..self.params.len()).map(|p| (false, p)));
    }
    fn clear(&mut self) {
        self.params.clear();
        self.notes.clear();
        self.order.clear();
    }
}
#[repr(C)]
struct Transport {
    header: Header,
    flags: u32,
    beats: i64,
    seconds: i64,
    tempo: f64,
    tempo_inc: f64,
    loop_start_beats: i64,
    loop_end_beats: i64,
    loop_start_seconds: i64,
    loop_end_seconds: i64,
    bar_start: i64,
    bar_number: i32,
    numerator: u16,
    denominator: u16,
}
#[repr(C)]
struct InputEvents {
    list: *const Events,
    size: unsafe extern "C" fn(*const InputEvents) -> u32,
    get: unsafe extern "C" fn(*const InputEvents, u32) -> *const Header,
}
#[repr(C)]
struct OutputEvents {
    context: *mut c_void,
    push: unsafe extern "C" fn(*const OutputEvents, *const Header) -> Bool,
}
#[repr(C)]
struct Ports {
    count: unsafe extern "C" fn(*const Raw, Bool) -> u32,
    get: unsafe extern "C" fn(*const Raw, u32, Bool, *mut PortInfo) -> Bool,
}
#[repr(C)]
struct PortInfo {
    id: u32,
    name: [c_char; 256],
    flags: u32,
    channels: u32,
    kind: *const c_char,
    pair: u32,
}
#[repr(C)]
struct NotePorts {
    count: unsafe extern "C" fn(*const Raw, Bool) -> u32,
    get: unsafe extern "C" fn(*const Raw, u32, Bool, *mut NotePortInfo) -> Bool,
}
#[repr(C)]
struct NotePortInfo {
    id: u32,
    dialects: u32,
    preferred: u32,
    name: [c_char; 256],
}
const CLAP_NOTES: u32 = 1;
const MIDI_NOTES: u32 = 2;
#[repr(C)]
struct Params {
    count: unsafe extern "C" fn(*const Raw) -> u32,
    info: unsafe extern "C" fn(*const Raw, u32, *mut ParamInfo) -> Bool,
    value: unsafe extern "C" fn(*const Raw, u32, *mut f64) -> Bool,
    to_text: unsafe extern "C" fn(*const Raw, u32, f64, *mut c_char, u32) -> Bool,
    from_text: unsafe extern "C" fn(*const Raw, u32, *const c_char, *mut f64) -> Bool,
    flush: unsafe extern "C" fn(*const Raw, *const InputEvents, *const OutputEvents),
}
#[repr(C)]
struct ParamInfo {
    id: u32,
    flags: u32,
    cookie: *mut c_void,
    name: [c_char; 256],
    module: [c_char; 1024],
    min: f64,
    max: f64,
    default: f64,
}
#[repr(C)]
struct SavedState {
    save: unsafe extern "C" fn(*const Raw, *const OutputStream) -> Bool,
    load: unsafe extern "C" fn(*const Raw, *const InputStream) -> Bool,
}
#[repr(C)]
struct InputStream {
    rest: *mut &'static [u8],
    read: unsafe extern "C" fn(*const InputStream, *mut u8, u64) -> i64,
}
#[repr(C)]
struct OutputStream {
    data: *mut Vec<u8>,
    write: unsafe extern "C" fn(*const OutputStream, *const u8, u64) -> i64,
}
#[repr(C)]
struct Latency {
    get: unsafe extern "C" fn(*const Raw) -> u32,
}

#[repr(C)]
struct Gui {
    supported: unsafe extern "C" fn(*const Raw, *const c_char, Bool) -> Bool,
    preferred: unsafe extern "C" fn(*const Raw, *mut *const c_char, *mut Bool) -> Bool,
    create: unsafe extern "C" fn(*const Raw, *const c_char, Bool) -> Bool,
    destroy: unsafe extern "C" fn(*const Raw),
    set_scale: unsafe extern "C" fn(*const Raw, f64) -> Bool,
    get_size: unsafe extern "C" fn(*const Raw, *mut u32, *mut u32) -> Bool,
    can_resize: unsafe extern "C" fn(*const Raw) -> Bool,
    resize_hints: unsafe extern "C" fn(*const Raw, *mut c_void) -> Bool,
    adjust_size: unsafe extern "C" fn(*const Raw, *mut u32, *mut u32) -> Bool,
    set_size: unsafe extern "C" fn(*const Raw, u32, u32) -> Bool,
    set_parent: unsafe extern "C" fn(*const Raw, *const GuiWindow) -> Bool,
    set_transient: unsafe extern "C" fn(*const Raw, *const GuiWindow) -> Bool,
    suggest_title: unsafe extern "C" fn(*const Raw, *const c_char),
    show: unsafe extern "C" fn(*const Raw) -> Bool,
    hide: unsafe extern "C" fn(*const Raw) -> Bool,
}
/// The union of native handles is one pointer wide, as is an X11 window.
#[repr(C)]
struct GuiWindow {
    api: *const c_char,
    x11: c_ulong,
}
const X11: &CStr = c"x11";
#[repr(C)]
struct TimerSupport {
    on_timer: unsafe extern "C" fn(*const Raw, u32),
}
#[repr(C)]
struct FdSupport {
    on_fd: unsafe extern "C" fn(*const Raw, c_int, u32),
}
const FD_READ: u32 = 1;
const FD_WRITE: u32 = 2;
const FD_ERROR: u32 = 4;

// Host side. One plugin per process, so plain statics are enough.
#[repr(C)]
struct ClapHost {
    version: Version,
    data: *mut c_void,
    name: *const c_char,
    vendor: *const c_char,
    url: *const c_char,
    revision: *const c_char,
    extension: unsafe extern "C" fn(*const ClapHost, *const c_char) -> *const c_void,
    restart: unsafe extern "C" fn(*const ClapHost),
    process: unsafe extern "C" fn(*const ClapHost),
    callback: unsafe extern "C" fn(*const ClapHost),
}
unsafe impl Sync for ClapHost {}
type Notify = unsafe extern "C" fn(*const ClapHost);
#[repr(C)]
struct HostThreads {
    main: unsafe extern "C" fn(*const ClapHost) -> Bool,
    audio: unsafe extern "C" fn(*const ClapHost) -> Bool,
}
#[repr(C)]
struct HostParams {
    rescan: unsafe extern "C" fn(*const ClapHost, u32),
    clear: unsafe extern "C" fn(*const ClapHost, u32, u32),
    flush: Notify,
}
#[repr(C)]
struct HostPorts {
    supported: unsafe extern "C" fn(*const ClapHost, u32) -> Bool,
    rescan: unsafe extern "C" fn(*const ClapHost, u32),
}
#[repr(C)]
struct HostNotePorts {
    dialects: unsafe extern "C" fn(*const ClapHost) -> u32,
    rescan: unsafe extern "C" fn(*const ClapHost, u32),
}
#[repr(C)]
struct HostLog(unsafe extern "C" fn(*const ClapHost, i32, *const c_char));
#[repr(C)]
struct HostNotify(Notify);

#[repr(C)]
struct HostGui {
    hints_changed: Notify,
    request_resize: unsafe extern "C" fn(*const ClapHost, u32, u32) -> Bool,
    request_show: unsafe extern "C" fn(*const ClapHost) -> Bool,
    request_hide: unsafe extern "C" fn(*const ClapHost) -> Bool,
    closed: unsafe extern "C" fn(*const ClapHost, Bool),
}
#[repr(C)]
struct HostTimers {
    register: unsafe extern "C" fn(*const ClapHost, u32, *mut u32) -> Bool,
    unregister: unsafe extern "C" fn(*const ClapHost, u32) -> Bool,
}
#[repr(C)]
struct HostFds {
    register: unsafe extern "C" fn(*const ClapHost, c_int, u32) -> Bool,
    modify: unsafe extern "C" fn(*const ClapHost, c_int, u32) -> Bool,
    unregister: unsafe extern "C" fn(*const ClapHost, c_int) -> Bool,
}

static RESTART: AtomicBool = AtomicBool::new(false);
static CALLBACK: AtomicBool = AtomicBool::new(false);
static AUDIO: AtomicBool = AtomicBool::new(false);
thread_local!(static OWNER: Cell<bool> = const { Cell::new(false) });

unsafe extern "C" fn ignore(_: *const ClapHost) {}
unsafe extern "C" fn ignore_flags(_: *const ClapHost, _: u32) {}
unsafe extern "C" fn ignore_clear(_: *const ClapHost, _: u32, _: u32) {}
unsafe extern "C" fn ignore_log(_: *const ClapHost, _: i32, _: *const c_char) {}
unsafe extern "C" fn unsupported(_: *const ClapHost, _: u32) -> Bool {
    0
}
unsafe extern "C" fn dialects(_: *const ClapHost) -> u32 {
    CLAP_NOTES | MIDI_NOTES
}
unsafe extern "C" fn restart(_: *const ClapHost) {
    RESTART.store(true, SeqCst);
}
unsafe extern "C" fn callback(_: *const ClapHost) {
    CALLBACK.store(true, SeqCst);
}
unsafe extern "C" fn is_main(_: *const ClapHost) -> Bool {
    (OWNER.get() && !AUDIO.load(SeqCst)).into()
}
unsafe extern "C" fn is_audio(_: *const ClapHost) -> Bool {
    (OWNER.get() && AUDIO.load(SeqCst)).into()
}
unsafe extern "C" fn gui_resize(_: *const ClapHost, width: u32, height: u32) -> Bool {
    editor::request_size(width, height).into()
}
unsafe extern "C" fn gui_show(_: *const ClapHost) -> Bool {
    1
}
/// An editor that hides itself is done.
unsafe extern "C" fn gui_hide(_: *const ClapHost) -> Bool {
    editor::request_close();
    1
}
unsafe extern "C" fn gui_closed(_: *const ClapHost, _: Bool) {
    editor::request_close();
}
unsafe extern "C" fn timer_register(_: *const ClapHost, period: u32, id: *mut u32) -> Bool {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    *id = NEXT.fetch_add(1, SeqCst);
    editor::add_timer(*id as usize, period.into());
    1
}
unsafe extern "C" fn timer_unregister(_: *const ClapHost, id: u32) -> Bool {
    (editor::remove_timer(id as usize) > 0).into()
}
unsafe extern "C" fn fd_register(_: *const ClapHost, fd: c_int, flags: u32) -> Bool {
    editor::add_watch(0, fd, flags & FD_READ != 0, flags & FD_WRITE != 0).into()
}
unsafe extern "C" fn fd_modify(host: *const ClapHost, fd: c_int, flags: u32) -> Bool {
    (fd_unregister(host, fd) != 0 && fd_register(host, fd, flags) != 0).into()
}
unsafe extern "C" fn fd_unregister(_: *const ClapHost, fd: c_int) -> Bool {
    (editor::remove_watch(0, Some(fd)) > 0).into()
}
static GUI: HostGui = HostGui {
    hints_changed: ignore,
    request_resize: gui_resize,
    request_show: gui_show,
    request_hide: gui_hide,
    closed: gui_closed,
};
static TIMERS: HostTimers = HostTimers {
    register: timer_register,
    unregister: timer_unregister,
};
static FDS: HostFds = HostFds {
    register: fd_register,
    modify: fd_modify,
    unregister: fd_unregister,
};
static THREADS: HostThreads = HostThreads {
    main: is_main,
    audio: is_audio,
};
static PARAMS: HostParams = HostParams {
    rescan: ignore_flags,
    clear: ignore_clear,
    flush: ignore,
};
static PORTS: HostPorts = HostPorts {
    supported: unsupported,
    rescan: ignore_flags,
};
static NOTE_PORTS: HostNotePorts = HostNotePorts {
    dialects,
    rescan: ignore_flags,
};
static LOG: HostLog = HostLog(ignore_log);
static NOTIFY: HostNotify = HostNotify(ignore);
static HOST: ClapHost = ClapHost {
    version: Version(1, 2, 2),
    data: null_mut(),
    name: c"TrackCraft".as_ptr(),
    vendor: c"TrackCraft contributors".as_ptr(),
    url: c"".as_ptr(),
    revision: c"0.3".as_ptr(),
    extension: host_extension,
    restart,
    process: ignore,
    callback,
};
unsafe extern "C" fn host_extension(_: *const ClapHost, id: *const c_char) -> *const c_void {
    if id.is_null() {
        return null();
    }
    match CStr::from_ptr(id).to_bytes() {
        b"clap.thread-check" => (&raw const THREADS).cast(),
        b"clap.params" => (&raw const PARAMS).cast(),
        b"clap.audio-ports" => (&raw const PORTS).cast(),
        b"clap.note-ports" => (&raw const NOTE_PORTS).cast(),
        b"clap.log" => (&raw const LOG).cast(),
        b"clap.state" | b"clap.latency" => (&raw const NOTIFY).cast(),
        b"clap.gui" if EDITING.load(SeqCst) => (&raw const GUI).cast(),
        b"clap.timer-support" if EDITING.load(SeqCst) => (&raw const TIMERS).cast(),
        b"clap.posix-fd-support" if EDITING.load(SeqCst) => (&raw const FDS).cast(),
        _ => null(),
    }
}

unsafe extern "C" fn event_count(list: *const InputEvents) -> u32 {
    (*(*list).list).order.len() as u32
}
unsafe extern "C" fn event_at(list: *const InputEvents, i: u32) -> *const Header {
    let events = &*(*list).list;
    match events.order.get(i as usize) {
        None => null(),
        Some(&(false, p)) => (&raw const events.params[p]).cast(),
        Some(&(true, n)) => events.notes[n].header(),
    }
}
unsafe extern "C" fn discard(_: *const OutputEvents, _: *const Header) -> Bool {
    1
}
unsafe extern "C" fn read(stream: *const InputStream, out: *mut u8, size: u64) -> i64 {
    let rest = &mut *(*stream).rest;
    let n = rest.len().min(size as usize);
    std::ptr::copy_nonoverlapping(rest.as_ptr(), out, n);
    *rest = &rest[n..];
    n as i64
}
unsafe extern "C" fn write(stream: *const OutputStream, data: *const u8, size: u64) -> i64 {
    let out = &mut *(*stream).data;
    if size > (MAX_STATE - out.len()) as u64 {
        return -1;
    }
    if size > 0 {
        out.extend_from_slice(std::slice::from_raw_parts(data, size as usize));
    }
    size as i64
}

pub struct Module {
    entry: *const Entry,
    factory: *const Factory,
}
impl Module {
    fn open(mark: &Mark) -> Result<Self> {
        OWNER.set(true);
        let entry: *const Entry = Library::open(&mark.binary)?
            .symbol(c"clap_entry")?
            .cast_const()
            .cast();
        let path = CString::new(mark.path.as_os_str().as_bytes())?;
        unsafe {
            ensure!((*entry).version.0 >= 1, "Unsupported CLAP version");
            ensure!(
                ((*entry).init)(path.as_ptr()) != 0,
                "The plugin refused to start"
            );
            let module = Self {
                entry,
                factory: ((*entry).get_factory)(c"clap.plugin-factory".as_ptr()),
            };
            ensure!(!module.factory.is_null(), "The file contains no plugins");
            Ok(module)
        }
    }
}
impl Drop for Module {
    fn drop(&mut self) {
        unsafe { ((*self.entry).deinit)() }
    }
}

pub fn scan(mark: &Mark) -> Result<(Vec<Class>, Module)> {
    let module = Module::open(mark)?;
    let f = module.factory;
    let list = unsafe {
        (0..((*f).count)(f).min(MAX_CLASSES as u32))
            .filter_map(|i| ((*f).descriptor)(f, i).as_ref())
            .map(|d| Class {
                id: text(d.id),
                name: text(d.name),
            })
            .filter(|c| !c.id.is_empty())
            .collect()
    };
    Ok((list, module))
}

// Field order is not enough for teardown, see `Drop`.
pub struct Clap {
    fx: *const Raw,
    inputs: Vec<Bus>,
    outputs: Vec<Bus>,
    events: Events,
    instrument: bool,
    /// Index and dialect of the first usable note input.
    notes: Option<(u16, u32)>,
    touches: Vec<Touch>,
    /// Channels of notes that move, for a plugin that only takes MIDI.
    spread: Spread,
    active: bool,
    running: bool,
    /// Set while the plugin's editor exists.
    gui: Option<*const Gui>,
    _module: Module,
}
impl Clap {
    pub fn open(mark: &Mark, id: &str, saved: &[u8], changes: &[(u32, f64)]) -> Result<Self> {
        let module = Module::open(mark)?;
        let id = CString::new(id)?;
        let fx = unsafe { ((*module.factory).create)(module.factory, &HOST, id.as_ptr()) };
        ensure!(!fx.is_null(), "The file no longer contains this plugin");
        let mut p = Self {
            fx,
            inputs: vec![],
            outputs: vec![],
            events: Events::default(),
            instrument: false,
            notes: None,
            touches: vec![],
            spread: Spread::default(),
            active: false,
            running: false,
            gui: None,
            _module: module,
        };
        ensure!(
            unsafe { ((*fx).init)(fx) } != 0,
            "The plugin failed to initialize"
        );
        p.notes = p.note_port();
        p.instrument = p.notes.is_some() && (p.featured(b"instrument") || p.port_count(true) == 0);
        p.inputs = p.buses(true)?;
        p.outputs = p.buses(false)?;
        if !saved.is_empty() {
            let state = p
                .extension::<SavedState>(c"clap.state")
                .context("The plugin cannot load its saved state")?;
            // The stream does not outlive this call.
            let mut rest: &'static [u8] =
                unsafe { std::slice::from_raw_parts(saved.as_ptr(), saved.len()) };
            let stream = InputStream {
                rest: &mut rest,
                read,
            };
            ensure!(
                unsafe { ((*state).load)(fx, &stream) } != 0,
                "The plugin rejected its saved state"
            );
        }
        for &(id, value) in changes {
            p.set(id, value);
        }
        if let (false, Some(params)) = (
            p.events.params.is_empty(),
            p.extension::<Params>(c"clap.params"),
        ) {
            p.events.arrange();
            let (input, output) = events(&p.events);
            unsafe { ((*params).flush)(fx, &input, &output) };
            p.events.clear();
        }
        p.start()?;
        Ok(p)
    }

    fn extension<T>(&self, id: &CStr) -> Option<*const T> {
        let p: *const T = unsafe { ((*self.fx).extension)(self.fx, id.as_ptr()) }.cast();
        (!p.is_null()).then_some(p)
    }

    fn featured(&self, wanted: &[u8]) -> bool {
        unsafe {
            let Some(d) = (*self.fx).desc.as_ref().filter(|d| !d.features.is_null()) else {
                return false;
            };
            (0..64)
                .map(|i| *d.features.add(i))
                .take_while(|p| !p.is_null())
                .any(|p| CStr::from_ptr(p).to_bytes() == wanted)
        }
    }

    fn note_port(&self) -> Option<(u16, u32)> {
        let ports = self.extension::<NotePorts>(c"clap.note-ports")?;
        let count = unsafe { ((*ports).count)(self.fx, 1) }.min(64);
        (0..count).find_map(|i| {
            let mut info: NotePortInfo = unsafe { std::mem::zeroed() };
            if unsafe { ((*ports).get)(self.fx, i, 1, &mut info) } == 0 {
                return None;
            }
            [CLAP_NOTES, MIDI_NOTES]
                .into_iter()
                .find(|d| info.dialects & d != 0)
                .map(|d| (i as u16, d))
        })
    }

    fn port_count(&self, input: bool) -> u32 {
        self.extension::<Ports>(c"clap.audio-ports")
            .map_or(0, |p| unsafe { ((*p).count)(self.fx, input.into()) })
    }

    fn buses(&self, input: bool) -> Result<Vec<Bus>> {
        if self.instrument && input && self.port_count(true) == 0 {
            return Ok(vec![]);
        }
        let ports = self
            .extension::<Ports>(c"clap.audio-ports")
            .context("The plugin has no audio ports")?;
        let count = unsafe { ((*ports).count)(self.fx, input.into()) };
        ensure!((1..=MAX_BUSES).contains(&(count as usize)), LAYOUT);
        (0..count)
            .map(|i| {
                let mut info: PortInfo = unsafe { std::mem::zeroed() };
                ensure!(
                    unsafe { ((*ports).get)(self.fx, i, input.into(), &mut info) } != 0,
                    "The plugin's audio ports are unreadable"
                );
                ensure!(
                    i > 0 || fits(self.instrument, input, info.channels as usize),
                    LAYOUT
                );
                Bus::new(info.channels as usize)
            })
            .collect()
    }

    fn start(&mut self) -> Result<()> {
        unsafe {
            RESTART.store(false, SeqCst);
            self.active = ((*self.fx).activate)(self.fx, 48000., 1, MAX_FRAMES as u32) != 0;
            ensure!(self.active, "The plugin cannot run at 48 kHz");
            AUDIO.store(true, SeqCst);
            self.running = ((*self.fx).start)(self.fx) != 0;
            AUDIO.store(false, SeqCst);
        }
        ensure!(self.running, "The plugin refused to process audio");
        Ok(())
    }
    fn stop(&mut self) {
        unsafe {
            if std::mem::take(&mut self.running) {
                AUDIO.store(true, SeqCst);
                ((*self.fx).stop)(self.fx);
                AUDIO.store(false, SeqCst);
            }
            if std::mem::take(&mut self.active) {
                ((*self.fx).deactivate)(self.fx);
            }
        }
    }
}

fn events(list: &Events) -> (InputEvents, OutputEvents) {
    (
        InputEvents {
            list,
            size: event_count,
            get: event_at,
        },
        OutputEvents {
            context: null_mut(),
            push: discard,
        },
    )
}

fn buffers(buses: &mut [Bus]) -> Vec<Buffer> {
    buses
        .iter_mut()
        .map(|b| Buffer {
            data32: b.pointers(),
            data64: null_mut(),
            channels: b.data.len() as u32,
            latency: 0,
            constant_mask: 0,
        })
        .collect()
}

fn played(note: &Note, port: u16, dialect: u32) -> Played {
    let header = |size: usize, kind| Header {
        size: size as u32,
        time: note.at.into(),
        space: 0,
        kind,
        flags: 0,
    };
    let on = note.velocity > 0;
    if dialect == CLAP_NOTES {
        Played::Note(NoteEvent {
            header: header(size_of::<NoteEvent>(), if on { 0 } else { 1 }),
            note_id: -1,
            port: port as i16,
            channel: 0,
            key: note.key.into(),
            velocity: f64::from(note.velocity) / 127.,
        })
    } else {
        let status = if on { 0x90 } else { 0x80 };
        Played::Midi(midi(note.at, port, [status, note.key, note.velocity]))
    }
}
fn midi(at: u16, port: u16, data: [u8; 3]) -> MidiEvent {
    MidiEvent {
        header: Header {
            size: size_of::<MidiEvent>() as u32,
            time: at.into(),
            space: 0,
            kind: 10,
            flags: 0,
        },
        port,
        data,
    }
}
fn expressed(t: &Touch, port: u16) -> Played {
    let value = t.value as f64;
    let (what, value) = match t.lane {
        Lane::Gain => (0, value.clamp(1e-6, 4.)),
        Lane::Pan => (1, (value + 1.) / 2.),
        Lane::Pitch => (2, value.clamp(-120., 120.)),
        Lane::Timbre => (5, (value + 1.) / 2.),
        Lane::Pressure => (6, value.clamp(0., 1.)),
    };
    Played::Expression(ExpressionEvent {
        header: Header {
            size: size_of::<ExpressionEvent>() as u32,
            time: t.at.into(),
            space: 0,
            kind: 4,
            flags: 0,
        },
        what,
        note_id: -1,
        port: port as i16,
        channel: 0,
        key: t.key.into(),
        value,
    })
}

impl Effect for Clap {
    fn express(&mut self, touches: &[Touch]) {
        self.touches.extend_from_slice(touches);
    }

    fn instrument(&self) -> bool {
        self.instrument
    }

    fn process(&mut self, pcm: &mut [f32], notes: &[Note], clock: &Clock) -> Result<()> {
        if CALLBACK.swap(false, SeqCst) {
            unsafe { ((*self.fx).on_main_thread)(self.fx) };
        }
        if RESTART.swap(false, SeqCst) {
            self.stop();
            self.start()?;
        }
        self.inputs.iter_mut().for_each(Bus::clear);
        self.outputs.iter_mut().for_each(Bus::clear);
        if let Some(main) = self.inputs.first_mut() {
            main.load(pcm);
        }
        if let Some((port, dialect)) = self.notes {
            let list = &mut self.events.notes;
            list.clear();
            let touches = std::mem::take(&mut self.touches);
            if dialect == MIDI_NOTES && (self.spread.on() || !touches.is_empty()) {
                self.spread.run(notes, &touches, |at, data| {
                    let mut e = midi(at, port, [0; 3]);
                    e.data[..data.len()].copy_from_slice(data);
                    list.push(Played::Midi(e));
                });
            } else {
                // An attack comes ahead of what its note starts with.
                let mut touches = touches.iter().peekable();
                for n in notes {
                    while let Some(t) = touches.next_if(|t| t.at < n.at) {
                        list.push(expressed(t, port));
                    }
                    list.push(played(n, port, dialect));
                }
                list.extend(touches.map(|t| expressed(t, port)));
            }
        }
        let fixed = (1i64 << 31) as f64;

        let transport = Transport {
            header: Header {
                size: size_of::<Transport>() as u32,
                time: 0,
                space: 0,
                kind: 9,
                flags: 0,
            },
            // Tempo, beats, seconds, time signature, playing.
            flags: 0b11111,
            beats: (clock.beats() * fixed).round() as i64,
            seconds: (clock.frame as f64 / 48000. * fixed).round() as i64,
            tempo: clock.bpm,
            tempo_inc: 0.,
            loop_start_beats: 0,
            loop_end_beats: 0,
            loop_start_seconds: 0,
            loop_end_seconds: 0,
            bar_start: (clock.bar_start() * fixed) as i64,
            bar_number: clock.first_bar as i32 + clock.bar() as i32,
            numerator: clock.meter.into(),
            denominator: 4,
        };
        let inputs = buffers(&mut self.inputs);
        let mut outputs = buffers(&mut self.outputs);
        self.events.arrange();
        let (in_events, out_events) = events(&self.events);
        let process = Process {
            steady_time: clock.steady,
            frames: (pcm.len() / 2) as u32,
            transport: &transport,
            inputs: if inputs.is_empty() {
                null()
            } else {
                inputs.as_ptr()
            },
            outputs: outputs.as_mut_ptr(),
            input_count: inputs.len() as u32,
            output_count: outputs.len() as u32,
            in_events: &in_events,
            out_events: &out_events,
        };
        AUDIO.store(true, SeqCst);
        let status = unsafe { ((*self.fx).process)(self.fx, &process) };
        AUDIO.store(false, SeqCst);
        self.events.clear();
        ensure!(status != 0, "The plugin reported a processing error");
        self.outputs[0].store(pcm);
        Ok(())
    }

    fn set(&mut self, id: u32, value: f64) {
        self.events.params.retain(|e| e.id != id);
        self.change(0, id, value);
    }

    fn change(&mut self, at: u16, id: u32, value: f64) {
        self.events.params.push(ParamValue {
            header: Header {
                size: size_of::<ParamValue>() as u32,
                time: at.into(),
                space: 0,
                kind: 5,
                flags: 0,
            },
            id,
            cookie: null_mut(),
            note_id: -1,
            port: -1,
            channel: -1,
            key: -1,
            value,
        });
    }

    fn reset(&mut self) -> Result<()> {
        AUDIO.store(true, SeqCst);
        unsafe { ((*self.fx).reset)(self.fx) };
        AUDIO.store(false, SeqCst);
        Ok(())
    }

    fn latency(&mut self) -> u32 {
        self.extension::<Latency>(c"clap.latency")
            .map_or(0, |l| unsafe { ((*l).get)(self.fx) })
    }

    fn params(&mut self) -> Result<Vec<Param>> {
        const HIDDEN: u32 = 1 << 2;
        const READONLY: u32 = 1 << 3;
        let Some(params) = self.extension::<Params>(c"clap.params") else {
            return Ok(vec![]);
        };
        let mut out = vec![];
        for i in 0..unsafe { ((*params).count)(self.fx) } {
            let mut info: ParamInfo = unsafe { std::mem::zeroed() };
            if unsafe { ((*params).info)(self.fx, i, &mut info) } == 0
                || info.flags & (HIDDEN | READONLY) != 0
            {
                continue;
            }
            let mut value = info.default;
            unsafe { ((*params).value)(self.fx, info.id, &mut value) };
            if ![info.min, info.max, value].iter().all(|x| x.is_finite()) || info.min > info.max {
                continue;
            }
            info.name[255] = 0;
            out.push(Param {
                id: info.id,
                name: unsafe { text(info.name.as_ptr()) },
                min: info.min,
                max: info.max,
                steps: if info.flags & 1 != 0 {
                    (info.max - info.min) as u32
                } else {
                    0
                },
                base: value,
                value,
            });
            if out.len() == MAX_PARAMS {
                break;
            }
        }
        Ok(out)
    }

    fn save(&mut self) -> Result<Vec<u8>> {
        let mut data = vec![];
        if let Some(state) = self.extension::<SavedState>(c"clap.state") {
            let stream = OutputStream {
                data: &mut data,
                write,
            };
            ensure!(
                unsafe { ((*state).save)(self.fx, &stream) } != 0,
                "The plugin cannot save its state, or it exceeds one mebibyte"
            );
        }
        Ok(data)
    }
}

impl View for Clap {
    fn prepare(&mut self) -> Result<(u32, u32)> {
        let gui = self
            .extension::<Gui>(c"clap.gui")
            .context("The plugin has no editor")?;
        unsafe {
            ensure!(
                ((*gui).supported)(self.fx, X11.as_ptr(), 0) != 0,
                "The plugin's editor cannot be embedded in an X11 window"
            );
            ensure!(
                ((*gui).create)(self.fx, X11.as_ptr(), 0) != 0,
                "The plugin cannot create its editor"
            );
        }
        self.gui = Some(gui);
        self.size().context("The plugin's editor has no size")
    }

    fn embed(&mut self, window: c_ulong) -> Result<()> {
        let gui = self.gui.context("The plugin has no editor")?;
        let window = GuiWindow {
            api: X11.as_ptr(),
            x11: window,
        };
        ensure!(
            unsafe { ((*gui).set_parent)(self.fx, &window) != 0 && ((*gui).show)(self.fx) != 0 },
            "The plugin cannot show its editor"
        );
        Ok(())
    }

    fn size(&self) -> Option<(u32, u32)> {
        let (mut width, mut height) = (0, 0);
        let code = unsafe { ((*self.gui?).get_size)(self.fx, &mut width, &mut height) };
        (code != 0).then_some((width, height))
    }

    fn resizable(&self) -> bool {
        self.gui
            .is_some_and(|g| unsafe { ((*g).can_resize)(self.fx) } != 0)
    }

    fn resize(&mut self, width: u32, height: u32) {
        let Some(gui) = self.gui else {
            return;
        };
        let (mut w, mut h) = (width, height);
        unsafe {
            if ((*gui).adjust_size)(self.fx, &mut w, &mut h) == 0 {
                (w, h) = (width, height);
            }
            ((*gui).set_size)(self.fx, w, h);
        }
    }

    fn timer(&mut self, key: usize) {
        if let Some(t) = self.extension::<TimerSupport>(c"clap.timer-support") {
            unsafe { ((*t).on_timer)(self.fx, key as u32) };
        }
    }

    fn ready(&mut self, _: usize, fd: RawFd, events: i16) {
        let mut flags = 0;
        for (event, flag) in [
            (editor::POLL_IN, FD_READ),
            (editor::POLL_OUT, FD_WRITE),
            (editor::POLL_FAILED, FD_ERROR),
        ] {
            if events & event != 0 {
                flags |= flag;
            }
        }
        if let Some(s) = self.extension::<FdSupport>(c"clap.posix-fd-support") {
            unsafe { ((*s).on_fd)(self.fx, fd, flags) };
        }
    }

    fn detach(&mut self) {
        if let Some(gui) = self.gui.take() {
            unsafe { ((*gui).destroy)(self.fx) };
        }
    }
}

impl Drop for Clap {
    fn drop(&mut self) {
        self.detach();
        self.stop();
        unsafe { ((*self.fx).destroy)(self.fx) };
        // `_module` runs the entry's deinit afterwards.
    }
}

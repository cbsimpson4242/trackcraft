// SPDX-License-Identifier: GPL-3.0-or-later
//! CLAP 1.x host. Declarations follow the ABI of the public CLAP headers.
use super::{
    editor::{self, View},
    helper::{
        fits, in_order, text, Block, Bus, Clock, Effect, Library, Midi, News, Note, Nudge, Opened,
        Output, Wanted, LAYOUT, MAX_BUSES,
    },
    long::Long,
    offers::{Item, Mark as Shown, Offers, Purpose, Tell},
    room::{self, Room},
    spread::Spread,
    window::Give,
    *,
};
use std::{
    cell::{Cell, RefCell},
    ffi::{c_char, c_int, c_ulong, c_void, CStr, CString},
    os::{fd::RawFd, unix::ffi::OsStrExt},
    ptr::{null, null_mut},
    rc::{Rc, Weak},
    sync::atomic::{AtomicU32, Ordering::SeqCst},
};

#[path = "clap_more.rs"]
mod more;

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
struct GestureEvent {
    header: Header,
    id: u32,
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
/// An exclusive message. The bytes belong to the block.
#[repr(C)]
struct LongEvent {
    header: Header,
    port: u16,
    data: *const u8,
    size: u32,
}
enum Played {
    Long(LongEvent),
    Note(NoteEvent),
    Midi(MidiEvent),
    Expression(ExpressionEvent),
    /// How far a parameter is moved for a note. It looks like a value.
    Nudge(ParamValue),
}
impl Played {
    fn header(&self) -> &Header {
        match self {
            Self::Long(e) => &e.header,
            Self::Note(e) => &e.header,
            Self::Midi(e) => &e.header,
            Self::Expression(e) => &e.header,
            Self::Nudge(e) => &e.header,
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
    /// Behind what the format knows of.
    room: *const Room,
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
/// MIDI where each note that moves has a channel to itself.
const MPE_NOTES: u32 = 4;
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
/// The latency, and the tail as well: both are one number.
#[repr(C)]
struct Frames {
    get: unsafe extern "C" fn(*const Raw) -> u32,
}
/// How many voices it has, and whether notes on one key overlap.
#[repr(C)]
struct Voices {
    get: unsafe extern "C" fn(*const Raw, *mut VoiceInfo) -> Bool,
}
#[repr(C)]
struct VoiceInfo {
    count: u32,
    capacity: u32,
    flags: u64,
}
/// It plays a key again while it sounds, and tells both apart by number.
const OVERLAPS: u64 = 1;
/// What may move a parameter: anything, a note with a number, or a key.
const MOVABLE: u32 = 1 << 10;
const BY_NOTE: u32 = 1 << 11;
const BY_KEY: u32 = 1 << 12;
/// Offline work may take as long as it likes.
#[repr(C)]
struct RenderMode {
    hard: unsafe extern "C" fn(*const Raw) -> Bool,
    set: unsafe extern "C" fn(*const Raw, i32) -> Bool,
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
    resize_hints: unsafe extern "C" fn(*const Raw, *mut ResizeHints) -> Bool,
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
const WAYLAND: &CStr = c"wayland";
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

// Host side. What belongs to one plugin is in its `Room`, behind `data`.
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
#[derive(Default)]
struct ResizeHints {
    wide: Bool,
    tall: Bool,
    keeps: Bool,
    width: u32,
    height: u32,
}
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

thread_local!(static AUDIO: Cell<bool> = const { Cell::new(false) });
thread_local!(static OWNER: Cell<bool> = const { Cell::new(false) });

/// The room of the plugin that calls.
pub(super) unsafe fn room<'a>(host: *const c_void) -> &'a Room {
    &*(*host.cast::<ClapHost>()).data.cast::<Room>()
}
unsafe fn of<'a>(host: *const ClapHost) -> &'a Room {
    room(host.cast())
}
unsafe extern "C" fn ignore(_: *const ClapHost) {}
/// Values, their words, or anything else about the parameters.
unsafe extern "C" fn rescan(host: *const ClapHost, flags: u32) {
    let room = of(host);
    if flags & !0b11 != 0 {
        room.tell(News::Rescan);
        return;
    }
    if flags & 0b10 != 0 {
        room.tell(News::Texts);
    }
    if flags & 1 != 0 {
        room.tell(News::Values);
    }
}
unsafe extern "C" fn dirty(host: *const ClapHost) {
    of(host).tell(News::Dirty);
}
/// The latency is read again whenever the main thread has been at work.
unsafe extern "C" fn look_again(host: *const ClapHost) {
    of(host).ask(&of(host).relook);
}
unsafe extern "C" fn flush(host: *const ClapHost) {
    of(host).ask(&of(host).flush);
}
unsafe extern "C" fn rescan_ports(host: *const ClapHost, _: u32) {
    of(host).ask(&of(host).restart);
}
unsafe extern "C" fn unsupported(_: *const ClapHost, _: u32) -> Bool {
    0
}
unsafe extern "C" fn dialects(_: *const ClapHost) -> u32 {
    CLAP_NOTES | MIDI_NOTES | MPE_NOTES
}
unsafe extern "C" fn rescan_notes(host: *const ClapHost, flags: u32) {
    // Names are only looked at. Other ports need a new start.
    if flags & 1 != 0 {
        of(host).ask(&of(host).restart);
    }
    of(host).tell(News::Offers);
}
unsafe extern "C" fn restart(host: *const ClapHost) {
    of(host).ask(&of(host).restart);
}
unsafe extern "C" fn callback(host: *const ClapHost) {
    of(host).ask(&of(host).callback);
}
unsafe extern "C" fn is_main(_: *const ClapHost) -> Bool {
    (OWNER.get() && !AUDIO.get()).into()
}
/// Whichever thread is lending itself to audio at the moment.
unsafe extern "C" fn is_audio(_: *const ClapHost) -> Bool {
    AUDIO.get().into()
}
unsafe extern "C" fn gui_resize(host: *const ClapHost, width: u32, height: u32) -> Bool {
    of(host).requests().resize(width, height).into()
}
unsafe extern "C" fn gui_show(_: *const ClapHost) -> Bool {
    1
}
/// An editor that hides itself is done.
unsafe extern "C" fn gui_hide(host: *const ClapHost) -> Bool {
    of(host).requests().closed = true;
    1
}
unsafe extern "C" fn gui_hints(host: *const ClapHost) {
    of(host).requests().hints = true;
    super::room::wake();
}
unsafe extern "C" fn gui_closed(host: *const ClapHost, _: Bool) {
    of(host).requests().closed = true;
}
unsafe extern "C" fn timer_register(host: *const ClapHost, period: u32, id: *mut u32) -> Bool {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    *id = NEXT.fetch_add(1, SeqCst);
    of(host).requests().add_timer(*id as usize, period.into());
    1
}
unsafe extern "C" fn timer_unregister(host: *const ClapHost, id: u32) -> Bool {
    (of(host).requests().remove_timer(id as usize) > 0).into()
}
unsafe extern "C" fn fd_register(host: *const ClapHost, fd: c_int, flags: u32) -> Bool {
    let (read, write) = (flags & FD_READ != 0, flags & FD_WRITE != 0);
    of(host).requests().add_watch(0, fd, read, write).into()
}
unsafe extern "C" fn fd_modify(host: *const ClapHost, fd: c_int, flags: u32) -> Bool {
    (fd_unregister(host, fd) != 0 && fd_register(host, fd, flags) != 0).into()
}
unsafe extern "C" fn fd_unregister(host: *const ClapHost, fd: c_int) -> Bool {
    (of(host).requests().remove_watch(0, Some(fd)) > 0).into()
}
static GUI: HostGui = HostGui {
    hints_changed: gui_hints,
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
    rescan,
    clear: more::clear,
    flush,
};
static PORTS: HostPorts = HostPorts {
    supported: unsupported,
    rescan: rescan_ports,
};
static NOTE_PORTS: HostNotePorts = HostNotePorts {
    dialects,
    rescan: rescan_notes,
};
static LOG: HostLog = HostLog(more::log);
static STATE: HostNotify = HostNotify(dirty);
static LATENCY: HostNotify = HostNotify(look_again);
static TAIL: HostNotify = HostNotify(look_again);
/// The host as one plugin sees it. The room has to outlive the plugin.
fn host(room: &Arc<Room>) -> Box<ClapHost> {
    Box::new(ClapHost {
        version: Version(1, 2, 2),
        data: Arc::as_ptr(room).cast_mut().cast(),
        name: c"TrackCraft".as_ptr(),
        vendor: c"TrackCraft contributors".as_ptr(),
        url: c"".as_ptr(),
        revision: c"0.3".as_ptr(),
        extension: host_extension,
        restart,
        process: ignore,
        callback,
    })
}
unsafe extern "C" fn host_extension(host: *const ClapHost, id: *const c_char) -> *const c_void {
    if id.is_null() {
        return null();
    }
    let editing = of(host).editing.load(SeqCst);
    match CStr::from_ptr(id).to_bytes() {
        b"clap.thread-check" => (&raw const THREADS).cast(),
        b"clap.params" => (&raw const PARAMS).cast(),
        b"clap.audio-ports" => (&raw const PORTS).cast(),
        b"clap.note-ports" => (&raw const NOTE_PORTS).cast(),
        b"clap.log" => (&raw const LOG).cast(),
        b"clap.state" => (&raw const STATE).cast(),
        b"clap.latency" => (&raw const LATENCY).cast(),
        b"clap.tail" => (&raw const TAIL).cast(),
        b"clap.preset-load/2" | b"clap.preset-load.draft/2" => super::presets::host_load(),
        b"clap.gui" if editing => (&raw const GUI).cast(),
        b"clap.timer-support" => (&raw const TIMERS).cast(),
        b"clap.posix-fd-support" => (&raw const FDS).cast(),
        id => more::host_part(id),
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
/// Where events of the plugin go.
struct Taken {
    heard: *mut Vec<Midi>,
    ended: *mut Vec<i32>,
    said: *mut Long,
}
/// Takes notes and controllers for the reply, and tells what moved a parameter.
unsafe extern "C" fn take(list: *const OutputEvents, event: *const Header) -> Bool {
    let Some(h) = event.as_ref().filter(|h| h.space == 0) else {
        return 0;
    };
    let to = (*list).context.cast::<Taken>().as_ref();
    let out = to.and_then(|t| t.heard.as_mut());
    let room = &*(*list).room;
    let send = |data| {
        if let Some(out) = out {
            if out.len() < MAX_NOTES {
                out.push(Midi {
                    at: h.time.min(MAX_FRAMES as u32 - 1) as u16,
                    data,
                });
            }
        }
    };
    match h.kind {
        kind @ (0 | 1) => {
            let e = &*event.cast::<NoteEvent>();
            let (Ok(key), channel) = (u8::try_from(e.key), e.channel.clamp(0, 15) as u8) else {
                return 0;
            };
            let velocity = (e.velocity.clamp(0., 1.) * 127.).round() as u8;
            send(match kind {
                0 => [0x90 | channel, key & 127, velocity.max(1)],
                _ => [0x80 | channel, key & 127, velocity],
            });
        }
        10 => send((*event.cast::<MidiEvent>()).data),
        11 => {
            let e = &*event.cast::<LongEvent>();
            let Some(said) = to.and_then(|t| t.said.as_mut()) else {
                return 0;
            };
            let data = match e.data.is_null() {
                true => &[][..],
                false => std::slice::from_raw_parts(e.data, e.size as usize),
            };
            let at = h.time.min(MAX_FRAMES as u32 - 1) as u16;
            return said.push(at, data).into();
        }
        5 => {
            let e = &*event.cast::<ParamValue>();
            room.tell(News::Set(e.id, e.value));
        }
        3 => {
            let id = (*event.cast::<NoteEvent>()).note_id;
            if let Some(ended) = to.and_then(|t| t.ended.as_mut()).filter(|_| id >= 0) {
                if ended.len() < MAX_NOTES {
                    ended.push(id);
                }
            }
        }
        7 => room.tell(News::Begin((*event.cast::<GestureEvent>()).id)),
        8 => room.tell(News::End((*event.cast::<GestureEvent>()).id)),
        _ => return 0,
    }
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
    if size > MAX_STATE.saturating_sub(out.len()) as u64 {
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
thread_local! {
    /// Files that are open. Each is to be started once, however many of its
    /// plugins live here.
    static OPEN: RefCell<Vec<(Mark, Weak<Module>)>> = const { RefCell::new(vec![]) };
}
impl Module {
    fn shared(mark: &Mark) -> Result<Rc<Self>> {
        let known = OPEN.with_borrow_mut(|all| {
            all.retain(|m| m.1.strong_count() > 0);
            all.iter().find(|m| m.0 == *mark)?.1.upgrade()
        });
        if let Some(known) = known {
            return Ok(known);
        }
        let new = Rc::new(Self::open(mark)?);
        OPEN.with_borrow_mut(|all| all.push((mark.clone(), Rc::downgrade(&new))));
        Ok(new)
    }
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
impl Module {
    fn factory(&self, id: &CStr) -> *const c_void {
        unsafe { ((*self.entry).get_factory)(id.as_ptr()) }.cast()
    }
    fn lists_presets(&self) -> bool {
        !self.discovery().is_null()
    }
    fn discovery(&self) -> *const c_void {
        let now = self.factory(c"clap.preset-discovery-factory/2");
        if now.is_null() {
            self.factory(c"clap.preset-discovery-factory/draft-2")
        } else {
            now
        }
    }
    fn presets(&self, id: &str) -> Result<Vec<super::presets::Preset>> {
        super::presets::clap_list(self.discovery(), id)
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
                maker: text(d.vendor),
            })
            .filter(|c| !c.id.is_empty())
            .collect()
    };
    Ok((list, module))
}

/// What the thread that processes audio works with.
#[derive(Default)]
struct Voice {
    inputs: Vec<Bus>,
    outputs: Vec<Bus>,
    /// What the format wants to know of them, written anew for each block.
    buffers: [Vec<Buffer>; 2],
    events: Events,
    touches: Vec<Touch>,
    nudges: Vec<Nudge>,
    /// Channels of notes that move, for a plugin that only takes MIDI.
    spread: Spread,
    active: bool,
    running: bool,
}
impl Voice {
    /// For what a block usually brings, as the thread for audio may not make it.
    fn make_room(&mut self) {
        let [a, b] = &mut self.buffers;
        a.reserve(self.inputs.len());
        b.reserve(self.outputs.len());
        self.events.params.reserve(1024);
        self.events.notes.reserve(1024);
        self.events.order.reserve(2048);
        self.touches.reserve(1024);
    }
}
// Field order is not enough for teardown, see `Drop`.
pub struct Clap {
    fx: *const Raw,
    voice: Mutex<Voice>,
    instrument: bool,
    /// Index and dialect of the first usable note input.
    notes: Option<(u16, u32)>,
    /// It takes MIDI beside its own kind of notes.
    midi: Cell<bool>,
    /// It only takes notes that have a channel to themselves.
    mpe: Cell<bool>,
    /// Names of the further outputs, and whether another input can listen.
    shape: RefCell<(Vec<Output>, Vec<Output>)>,
    /// Input ports ahead of the side inputs, one or none.
    mains: Cell<usize>,
    /// The layout of channels that was chosen, the ports that are switched off,
    /// and the buses in use.
    layout: Cell<Option<u32>>,
    can: RefCell<Vec<usize>>,
    shut: RefCell<Vec<(bool, u32)>>,
    wanted: Cell<Wanted>,
    /// What was last shown on its parameters.
    marked: RefCell<Vec<Shown>>,
    sends_notes: bool,
    /// The latency, which only the main thread may ask for.
    late: AtomicU32,
    /// Set while the plugin's editor exists, with whether it floats.
    gui: Cell<Option<(*const Gui, bool)>>,
    module: Rc<Module>,
    room: Arc<Room>,
    _host: Box<ClapHost>,
}
// The plugin sees to it that its audio thread and its main thread do not
// disturb each other. Whatever is kept here for both is behind the lock, and
// the rest belongs to the main thread.
unsafe impl Send for Clap {}
unsafe impl Sync for Clap {}
impl Clap {
    pub fn open(request: &OpenRequest, saved: &[u8], room: Arc<Room>) -> Result<Self> {
        let module = Module::shared(&request.mark)?;
        let id = CString::new(request.id.as_str())?;
        let host = host(&room);
        let fx = unsafe { ((*module.factory).create)(module.factory, &*host, id.as_ptr()) };
        ensure!(!fx.is_null(), "The file no longer contains this plugin");
        let mut p = Self {
            fx,
            voice: Mutex::default(),
            instrument: false,
            notes: None,
            midi: Cell::new(false),
            mpe: Cell::new(false),
            shape: RefCell::default(),
            mains: Cell::new(1),
            layout: Cell::new(None),
            can: RefCell::default(),
            shut: RefCell::default(),
            wanted: Cell::new(request.wanted),
            marked: RefCell::default(),
            sends_notes: false,
            late: AtomicU32::new(0),
            gui: Cell::new(None),
            module,
            room,
            _host: host,
        };
        ensure!(
            unsafe { ((*fx).init)(fx) } != 0,
            "The plugin failed to initialize"
        );
        p.notes = p.note_port();
        p.instrument = p.notes.is_some()
            && (p.featured(b"instrument") || p.featured(b"note-effect") || p.port_count(true) == 0);
        p.sends_notes = p.note_out();
        if let Some(id) = request.layout {
            // One that is not there any more is no reason to be silent.
            let _ = p.select(id);
        }
        p.layout(&mut p.voice())?;
        p.hire();
        if !saved.is_empty() {
            p.load_for(Purpose::Project, saved)?;
        }
        for &(id, value) in &request.changes {
            p.set(id, value);
        }
        p.flush();
        if p.room.restart.swap(false, SeqCst) {
            // Its settings have given it other ports.
            p.layout(&mut p.voice())?;
        }
        p.activate_ports(request.wanted, true);
        p.start(&mut p.voice())?;
        Ok(p)
    }
    fn voice(&self) -> MutexGuard<'_, Voice> {
        self.voice.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn restore(&self, saved: &[u8]) -> Result<()> {
        let state = self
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
            unsafe { ((*state).load)(self.fx, &stream) } != 0,
            "The plugin rejected its saved state"
        );
        Ok(())
    }
    fn plain_state(&self) -> Result<Vec<u8>> {
        let mut data = vec![];
        if let Some(state) = self.extension::<SavedState>(c"clap.state") {
            let stream = OutputStream {
                data: &mut data,
                write,
            };
            ensure!(
                unsafe { ((*state).save)(self.fx, &stream) } != 0,
                "The plugin cannot save its state"
            );
        }
        Ok(data)
    }
    /// Hand over parameters while nothing is processed.
    fn flush(&self) {
        let mut voice = self.voice();
        let Some(params) = self.extension::<Params>(c"clap.params") else {
            return;
        };
        if voice.events.params.is_empty() && !self.room.flush.swap(false, SeqCst) {
            return;
        }
        voice.events.arrange();
        let (input, output) = events(&voice.events, null(), &self.room);
        unsafe { ((*params).flush)(self.fx, &input, &output) };
        voice.events.clear();
    }
    /// Read the audio ports, at first and whenever they change.
    fn layout(&self, voice: &mut Voice) -> Result<()> {
        let (inputs, outputs) = (self.buses(true)?, self.buses(false)?);
        let side = |i: usize| Output {
            name: self.port(true, i as u32).map_or(String::new(), |p| p.0),
            channels: inputs[i].data.len() as u8,
        };
        let flags = self.port_info(true, 0).map_or(1, |p| p.flags);
        let aside = self.instrument && flags & 1 == 0;
        self.mains.set(usize::from(!aside));
        let sides = sides::told((self.mains.get()..inputs.len()).map(side));
        let outs = (1..outputs.len())
            .map(|i| Output {
                name: self.port(false, i as u32).map_or(String::new(), |p| p.0),
                channels: outputs[i].data.len() as u8,
            })
            .collect();
        *self.shape.borrow_mut() = (outs, sides);
        (voice.inputs, voice.outputs) = (inputs, outputs);
        voice.make_room();
        Ok(())
    }
    fn port(&self, input: bool, i: u32) -> Option<(String, usize)> {
        let mut info = self.port_info(input, i)?;
        info.name[255] = 0;
        let name = unsafe { text(info.name.as_ptr()) };
        Some((name, info.channels as usize))
    }
    fn port_info(&self, input: bool, i: u32) -> Option<PortInfo> {
        let ports = self.extension::<Ports>(c"clap.audio-ports")?;
        let mut info: PortInfo = unsafe { std::mem::zeroed() };
        if unsafe { ((*ports).get)(self.fx, i, input.into(), &mut info) } == 0 {
            return None;
        }
        Some(info)
    }
    fn note_out(&self) -> bool {
        let ports = self.extension::<NotePorts>(c"clap.note-ports");
        ports.is_some_and(|p| unsafe { ((*p).count)(self.fx, 0) } > 0)
    }

    fn extension<T>(&self, id: &CStr) -> Option<*const T> {
        unsafe { extension(self.fx, id) }
    }
    /// Does something while the plugin is deactivated, and brings it back with
    /// whatever ports it has then. What is heard fades out and in again.
    fn rested(&self, work: impl FnOnce() -> Result<()>) -> Result<()> {
        let _change = self.room.change();
        // Held all along: a block in between would find the plugin at rest.
        let mut voice = self.voice();
        self.stop(&mut voice);
        let done = work();
        let before = self.shape.borrow().clone();
        self.layout(&mut voice)?;
        self.activate_ports(self.wanted.get(), true);
        self.start(&mut voice)?;
        self.room.reopen(self.latency());
        drop(voice);
        if *self.shape.borrow() != before {
            self.room.tell(News::Shape);
        }
        done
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
            self.midi.set(info.dialects & (MIDI_NOTES | MPE_NOTES) != 0);
            self.mpe.set(info.dialects & (CLAP_NOTES | MIDI_NOTES) == 0);
            [CLAP_NOTES, MIDI_NOTES, MPE_NOTES]
                .into_iter()
                .find(|d| info.dialects & d != 0)
                // The last two are both MIDI.
                .map(|d| (i as u16, d.min(MIDI_NOTES)))
        })
    }

    fn port_count(&self, input: bool) -> u32 {
        self.extension::<Ports>(c"clap.audio-ports")
            .map_or(0, |p| unsafe { ((*p).count)(self.fx, input.into()) })
    }

    fn buses(&self, input: bool) -> Result<Vec<Bus>> {
        let count = self.port_count(input);
        // An instrument needs no input, and whatever only makes notes no sound.
        if count == 0 && self.instrument && (input || self.sends_notes) {
            return Ok(vec![]);
        }
        ensure!((1..=MAX_BUSES).contains(&(count as usize)), LAYOUT);
        (0..count)
            .map(|i| {
                let (_, channels) = self
                    .port(input, i)
                    .context("The plugin's audio ports are unreadable")?;
                ensure!(i > 0 || fits(self.instrument, input, channels), LAYOUT);
                Bus::new(channels)
            })
            .collect()
    }

    fn start(&self, voice: &mut Voice) -> Result<()> {
        unsafe {
            self.room.restart.store(false, SeqCst);
            self.try_ports();
            let rate = self.wanted.get().rate;
            voice.active = ((*self.fx).activate)(self.fx, rate.f64(), 1, MAX_FRAMES as u32) != 0;
            ensure!(voice.active, "The plugin cannot run at {rate}", rate = rate.name());
            AUDIO.set(true);
            voice.running = ((*self.fx).start)(self.fx) != 0;
            AUDIO.set(false);
        }
        ensure!(voice.running, "The plugin refused to process audio");
        self.late.store(self.frames(c"clap.latency"), SeqCst);
        Ok(())
    }
    fn stop(&self, voice: &mut Voice) {
        unsafe {
            if std::mem::take(&mut voice.running) {
                AUDIO.set(true);
                ((*self.fx).stop)(self.fx);
                AUDIO.set(false);
            }
            if std::mem::take(&mut voice.active) {
                ((*self.fx).deactivate)(self.fx);
            }
        }
    }
    fn frames(&self, what: &CStr) -> u32 {
        self.extension::<Frames>(what)
            .map_or(0, |l| unsafe { ((*l).get)(self.fx) })
    }
}

unsafe fn extension<T>(fx: *const Raw, id: &CStr) -> Option<*const T> {
    let p: *const T = ((*fx).extension)(fx, id.as_ptr()).cast();
    (!p.is_null()).then_some(p)
}
/// `to` takes what the plugin sends, unless it is null.
fn events(list: &Events, to: *const Taken, room: &Room) -> (InputEvents, OutputEvents) {
    (
        InputEvents {
            list,
            size: event_count,
            get: event_at,
        },
        OutputEvents {
            context: to.cast_mut().cast(),
            push: take,
            room,
        },
    )
}

fn buffers(buses: &mut [Bus], frames: usize, out: &mut Vec<Buffer>) {
    out.clear();
    out.extend(buses.iter_mut().map(|b| {
        // Channels that are silent all through say so.
        let quiet = |c: &Vec<f32>| c[..frames].iter().all(|x| *x == 0.);
        let quiet = b.data.iter().enumerate().filter(|(_, c)| quiet(c));
        let mask = quiet.fold(0, |mask, (i, _)| mask | 1 << i);
        Buffer {
            data32: b.pointers(),
            data64: null_mut(),
            channels: b.data.len() as u32,
            latency: 0,
            constant_mask: mask,
        }
    }));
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
            note_id: note.id,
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
/// A MIDI message for a port that takes the format's own notes, MIDI or both.
/// Without MIDI, the parts of it that notes can express are left.
fn spoken(m: &Midi, port: u16, own: bool, also_midi: bool) -> Option<Played> {
    let [status, a, b] = m.data;
    let channel = (status & 15).into();
    let part = |v: u8| f64::from(v) / 127.;
    if !own {
        return Some(Played::Midi(midi(m.at, port, m.data)));
    }
    let feel = |what, key, value| {
        let touch = Touch {
            at: m.at,
            key: 0,
            lane: Lane::Pressure,
            value: 0.,
        };
        let Played::Expression(mut e) = expressed(&touch, port) else {
            return None;
        };
        (e.what, e.key, e.channel, e.value) = (what, key, channel, value);
        Some(Played::Expression(e))
    };
    match status >> 4 {
        8 | 9 => {
            let on = status >> 4 == 9 && b > 0;
            let note = Note {
                at: m.at,
                key: a,
                velocity: if on { b } else { 0 },
                id: -1,
            };
            let Played::Note(mut e) = played(&note, port, CLAP_NOTES) else {
                return None;
            };
            e.channel = channel;
            Some(Played::Note(e))
        }
        _ if also_midi => Some(Played::Midi(midi(m.at, port, m.data))),
        0xa => feel(6, a.into(), part(b)),
        0xd => feel(6, -1, part(a)),
        // Two semitones, as MIDI has it unless told otherwise.
        0xe => {
            let bend = f64::from(u16::from(b) << 7 | u16::from(a)) / 8192. - 1.;
            feel(2, -1, bend * 2.)
        }
        0xb if a == 74 => feel(5, -1, part(b)),
        _ => None,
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

fn changed(at: u16, id: u32, value: f64) -> ParamValue {
    ParamValue {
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
    }
}

/// The value of the parameter stays, and the note hears this much more.
fn nudged(n: &Nudge, port: u16) -> Played {
    let mut e = changed(n.at, n.id, n.amount);
    e.header.kind = 6;
    e.note_id = n.note;
    e.port = port as i16;
    e.channel = n.channel.into();
    e.key = n.key.into();
    Played::Nudge(e)
}

impl Clap {
    /// Parameters that can be moved for a note, those for a key only, and the
    /// voices if one key can have several.
    fn voiced(&self) -> (Vec<u32>, Vec<u32>, u32) {
        let (mut noted, mut keyed) = (vec![], vec![]);
        // Numbers and movements are part of the format's own kind of notes.
        if !self.instrument || self.notes.is_none_or(|n| n.1 != CLAP_NOTES) {
            return (noted, keyed, 0);
        }
        if let Some(params) = self.extension::<Params>(c"clap.params") {
            for i in 0..unsafe { ((*params).count)(self.fx) }.min(MAX_PARAMS as u32) {
                let mut info: ParamInfo = unsafe { std::mem::zeroed() };
                if unsafe { ((*params).info)(self.fx, i, &mut info) } == 0
                    || info.flags & MOVABLE == 0
                {
                    continue;
                }
                if info.flags & BY_NOTE != 0 {
                    noted.push(info.id);
                } else if info.flags & BY_KEY != 0 {
                    keyed.push(info.id);
                }
            }
        }
        let mut info = VoiceInfo {
            count: 0,
            capacity: 0,
            flags: 0,
        };
        let known = self
            .extension::<Voices>(c"clap.voice-info")
            .is_some_and(|v| unsafe { ((*v).get)(self.fx, &mut info) } != 0);
        let overlaps = known && info.flags & OVERLAPS != 0;
        (noted, keyed, if overlaps { info.count } else { 0 })
    }
}

impl Effect for Clap {
    fn room(&self) -> &Arc<Room> {
        &self.room
    }
    fn describe(&self) -> Opened {
        let (noted, keyed, voices) = self.voiced();
        Opened {
            latency: self.latency(),
            tail: self.tail(),
            instrument: self.instrument,
            side: self.shape.borrow().1.first().is_some_and(|b| b.channels > 0),
            sides: wire::Known(self.shape.borrow().1.clone()),
            hears: self.notes.is_some(),
            sends: self.sends_notes,
            silent: self.voice().outputs.is_empty(),
            editor: self.extension::<Gui>(c"clap.gui").is_some(),
            presets: self.module.lists_presets(),
            outs: self.shape.borrow().0.clone(),
            noted,
            keyed,
            voices,
        }
    }

    fn express(&self, touches: &[Touch]) {
        self.voice().touches.extend_from_slice(touches);
    }
    fn nudge(&self, nudges: &[Nudge]) {
        self.voice().nudges.extend_from_slice(nudges);
    }

    fn instrument(&self) -> bool {
        self.instrument
    }

    fn tend(&self) -> Result<()> {
        if self.room.relook.swap(false, SeqCst) {
            self.late.store(self.frames(c"clap.latency"), SeqCst);
            self.room.tell(News::Tail(self.tail()));
        }
        if self.room.callback.swap(false, SeqCst) {
            unsafe { ((*self.fx).on_main_thread)(self.fx) };
        }
        if self.room.restart.swap(false, SeqCst) {
            // The plugin may have new ports by now.
            self.rested(|| Ok(()))?;
        }
        Ok(())
    }
    fn restless(&self) -> bool {
        self.room.longs.load(SeqCst)
            || self.room.flush.load(SeqCst)
            || !self.voice().events.params.is_empty()
    }

    fn arrange(&self, wanted: Wanted) -> Result<()> {
        if let Some(mode) = self.extension::<RenderMode>(c"clap.render") {
            unsafe { ((*mode).set)(self.fx, wanted.offline.into()) };
        }
        let was = self.wanted.replace(wanted);
        if was.rate != wanted.rate {
            return self.rested(|| Ok(()));
        }
        match self.ports_differ(wanted) {
            Some(true) => self.rested(|| Ok(()))?,
            Some(false) => {
                let _change = self.room.change();
                let voice = self.voice();
                self.activate_ports(wanted, false);
                self.room.reopen(self.latency());
                drop(voice);
            }
            None => {}
        }
        Ok(())
    }

    fn process(&self, b: &mut Block<'_>, clock: &Clock) -> Result<()> {
        let mut voice = self.voice();
        let voice = &mut *voice;
        ensure!(voice.running, "The plugin is not running");
        voice.inputs.iter_mut().for_each(Bus::clear);
        voice.outputs.iter_mut().for_each(Bus::clear);
        // What an instrument does with a single channel is its own business.
        let mains = self.mains.get();
        let usable = |b: &&mut Bus| !self.instrument || b.data.len() == 2;
        if let Some(main) = voice.inputs.iter_mut().take(mains).find(usable) {
            main.load(b.pcm);
        }
        for (i, bus) in voice.inputs.iter_mut().skip(mains).enumerate() {
            if let Some(side) = b.sides.get(i, b.pcm.len()) {
                bus.load(side);
            }
        }
        voice.events.notes.clear();
        if let Some((port, dialect)) = self.notes {
            let list = &mut voice.events.notes;
            let mut touches = std::mem::take(&mut voice.touches);
            let moves = self.mpe.get() || voice.spread.on() || !touches.is_empty();
            if dialect == MIDI_NOTES && moves {
                voice.spread.run(b.notes, &touches, |at, data| {
                    let mut e = midi(at, port, [0; 3]);
                    e.data[..data.len()].copy_from_slice(data);
                    list.push(Played::Midi(e));
                });
            } else {
                // An attack comes ahead of what its note starts with.
                let mut rest = touches.iter().peekable();
                for n in b.notes {
                    while let Some(t) = rest.next_if(|t| t.at < n.at) {
                        list.push(expressed(t, port));
                    }
                    list.push(played(n, port, dialect));
                }
                list.extend(rest.map(|t| expressed(t, port)));
            }
            // The list keeps its room for the next block.
            touches.clear();
            voice.touches = touches;
            if !b.midi.is_empty() {
                // Ahead of the notes on their frame, as they were meant for them.
                let own = dialect == CLAP_NOTES;
                let from = list.len();
                list.extend(
                    b.midi
                        .iter()
                        .filter_map(|m| spoken(m, port, own, self.midi.get())),
                );
                // Stable, so whatever was in order stays so.
                if from > 0 {
                    list.rotate_left(from);
                }
                in_order(list, |p| p.header().time);
            }
            if self.midi.get() {
                let from = list.len();
                list.extend(b.long.iter().map(|(at, data)| {
                    Played::Long(LongEvent {
                        header: Header {
                            size: size_of::<LongEvent>() as u32,
                            time: at.into(),
                            space: 0,
                            kind: 11,
                            flags: 0,
                        },
                        port,
                        data: data.as_ptr(),
                        size: data.len() as u32,
                    })
                }));
                if from > 0 && list.len() > from {
                    list.rotate_left(from);
                    in_order(list, |p| p.header().time);
                }
            } else {
                b.said.dropped += b.long.iter().count() as u32;
            }
            if !voice.nudges.is_empty() {
                // Behind the attacks on their frame, which they are about.
                let all = voice.nudges.drain(..).filter(|_| dialect == CLAP_NOTES);
                list.extend(all.map(|n| nudged(&n, port)));
                list.sort_by_key(|p| p.header().time);
            }
        }
        let fixed = (1i64 << 31) as f64;
        let time = |beats: f64| (beats * fixed).round() as i64;
        let (from, to) = clock.cycle.unwrap_or_default();
        let transport = Transport {
            header: Header {
                size: size_of::<Transport>() as u32,
                time: 0,
                space: 0,
                kind: 9,
                flags: 0,
            },
            // Tempo, beats, seconds, time signature, playing, recording, loop.
            flags: 0b1111
                | u32::from(clock.playing) << 4
                | u32::from(clock.recording) << 5
                | u32::from(clock.cycle.is_some()) << 6,
            beats: time(clock.beats()),
            seconds: time(clock.frame as f64 / clock.rate.f64()),
            tempo: clock.bpm,
            tempo_inc: clock.rise,
            loop_start_beats: time(from.0),
            loop_end_beats: time(to.0),
            loop_start_seconds: time(from.1),
            loop_end_seconds: time(to.1),
            bar_start: (clock.bar_start() * fixed) as i64,
            bar_number: clock.first_bar as i32 + clock.bar() as i32,
            numerator: clock.meter.into(),
            denominator: clock.under.into(),
        };
        let [inputs, outputs] = &mut voice.buffers;
        let frames = b.pcm.len() / 2;
        buffers(&mut voice.inputs, frames, inputs);
        buffers(&mut voice.outputs, 0, outputs);
        // What an output is to be is up to the plugin.
        outputs.iter_mut().for_each(|b| b.constant_mask = 0);
        voice.events.arrange();
        let taken = Taken {
            heard: &mut *b.heard,
            ended: &mut *b.ended,
            said: &mut *b.said,
        };
        let (in_events, out_events) = events(&voice.events, &taken, &self.room);
        let process = Process {
            steady_time: clock.steady,
            frames: (b.pcm.len() / 2) as u32,
            transport: &transport,
            inputs: if inputs.is_empty() {
                null()
            } else {
                inputs.as_ptr()
            },
            outputs: if outputs.is_empty() {
                null_mut()
            } else {
                outputs.as_mut_ptr()
            },
            input_count: inputs.len() as u32,
            output_count: outputs.len() as u32,
            in_events: &in_events,
            out_events: &out_events,
        };
        self.room.flush.store(false, SeqCst);
        AUDIO.set(true);
        let status = unsafe { ((*self.fx).process)(self.fx, &process) };
        AUDIO.set(false);
        voice.events.clear();
        ensure!(status != 0, "The plugin reported a processing error");
        b.collect(&voice.outputs);
        Ok(())
    }

    fn set(&self, id: u32, value: f64) {
        let mut voice = self.voice();
        voice.events.params.retain(|e| e.id != id);
        voice.events.params.push(changed(0, id, value));
    }

    fn change(&self, at: u16, id: u32, value: f64) {
        self.voice().events.params.push(changed(at, id, value));
    }

    fn reset(&self) -> Result<()> {
        // Nothing may process meanwhile.
        let _voice = self.voice();
        AUDIO.set(true);
        unsafe { ((*self.fx).reset)(self.fx) };
        AUDIO.set(false);
        Ok(())
    }

    fn latency(&self) -> u32 {
        self.late.load(SeqCst)
    }
    fn tail(&self) -> u32 {
        self.frames(c"clap.tail")
    }

    fn params(&self) -> Result<Vec<Param>> {
        const STEPPED: u32 = 1;
        const HIDDEN: u32 = 1 << 2;
        const READONLY: u32 = 1 << 3;
        const BYPASS: u32 = 1 << 4;
        let Some(params) = self.extension::<Params>(c"clap.params") else {
            return Ok(vec![]);
        };
        let mut out = vec![];
        for i in 0..unsafe { ((*params).count)(self.fx) }.min(MAX_PARAMS as u32) {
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
            (info.name[255], info.module[1023]) = (0, 0);
            let value = value.clamp(info.min, info.max);
            out.push(Param {
                id: info.id,
                name: unsafe { text(info.name.as_ptr()) },
                min: info.min,
                max: info.max,
                steps: if info.flags & (STEPPED | BYPASS) != 0 {
                    (info.max - info.min) as u32
                } else {
                    0
                },
                base: value,
                value,
                bypass: info.flags & BYPASS != 0,
                group: unsafe { text(info.module.as_ptr()) },
            });
        }
        Ok(out)
    }
    fn show(&self, id: u32, value: f64) -> Option<String> {
        let params = self.extension::<Params>(c"clap.params")?;
        let mut out = [0 as c_char; 256];
        let code = unsafe { ((*params).to_text)(self.fx, id, value, out.as_mut_ptr(), 256) };
        out[255] = 0;
        (code != 0).then(|| unsafe { text(out.as_ptr()) })
    }
    fn read(&self, id: u32, words: &str) -> Option<f64> {
        let params = self.extension::<Params>(c"clap.params")?;
        let words = CString::new(words).ok()?;
        let mut value = 0.;
        let code = unsafe { ((*params).from_text)(self.fx, id, words.as_ptr(), &mut value) };
        (code != 0 && value.is_finite()).then_some(value)
    }

    fn save(&self) -> Result<Vec<u8>> {
        Self::save_for(self, Purpose::Project)
    }
    fn load(&self, state: &[u8]) -> Result<()> {
        Self::load_for(self, Purpose::Project, state)
    }
    fn presets(&self) -> Result<Vec<super::presets::Preset>> {
        let id = unsafe { text((*(*self.fx).desc).id) };
        self.module.presets(&id)
    }
    fn preset(&self, p: &super::presets::Preset) -> Result<()> {
        let load = self
            .extension::<super::presets::Load>(c"clap.preset-load/2")
            .or_else(|| self.extension(c"clap.preset-load.draft/2"))
            .context("The plugin loads no presets of its own")?;
        super::presets::clap_load(load, self.fx.cast(), p)
    }
    fn offers(&self) -> Offers {
        self.offered()
    }
    fn told(&self, what: &Tell) -> Result<()> {
        Self::told(self, what)
    }
    fn menu(&self, param: Option<u32>) -> Result<Vec<Item>> {
        self.entries(param)
    }
    fn save_for(&self, what: Purpose) -> Result<Vec<u8>> {
        Self::save_for(self, what)
    }
    fn load_for(&self, what: Purpose, state: &[u8]) -> Result<()> {
        Self::load_for(self, what, state)
    }
}

impl Clap {
    fn gui(&self) -> Option<*const Gui> {
        self.gui.get().map(|g| g.0)
    }
}
impl View for Clap {
    fn prepare(&self, scale: Option<f64>) -> Result<Option<(u32, u32)>> {
        let gui = self
            .extension::<Gui>(c"clap.gui")
            .context("The plugin has no editor")?;
        let floating = unsafe {
            let fits = |floating: u8| ((*gui).supported)(self.fx, X11.as_ptr(), floating) != 0;
            let floating = !fits(0);
            ensure!(
                !floating || fits(1),
                "The plugin's editor cannot be shown on X11"
            );
            ensure!(
                ((*gui).create)(self.fx, X11.as_ptr(), floating.into()) != 0,
                "The plugin cannot create its editor"
            );
            if let Some(scale) = scale {
                // It may know the scale of the screen on its own.
                ((*gui).set_scale)(self.fx, scale);
            }
            floating
        };
        self.gui.set(Some((gui, floating)));
        if floating {
            return Ok(None);
        }
        self.size()
            .map(Some)
            .context("The plugin's editor has no size")
    }
    fn prepare_wayland(&self) -> Result<()> {
        let gui = self.extension::<Gui>(c"clap.gui");
        let gui = gui.context("The plugin has no editor")?;
        unsafe {
            // The format has no way to put one inside of a Wayland window.
            ensure!(
                ((*gui).supported)(self.fx, WAYLAND.as_ptr(), 1) != 0,
                "The plugin's editor cannot be shown on Wayland"
            );
            ensure!(
                ((*gui).create)(self.fx, WAYLAND.as_ptr(), 1) != 0,
                "The plugin cannot create its editor"
            );
        }
        self.gui.set(Some((gui, true)));
        Ok(())
    }
    fn lift(&self) {
        if let Some(gui) = self.gui.get().filter(|g| g.1).map(|g| g.0) {
            unsafe { ((*gui).show)(self.fx) };
        }
    }
    fn give(&self) -> Give {
        let mut h = ResizeHints::default();
        let gui = self.gui();
        let known = gui.is_some_and(|g| unsafe { ((*g).resize_hints)(self.fx, &mut h) } != 0);
        if !known {
            return Give::FREE;
        }
        let (wide, tall) = (h.wide != 0, h.tall != 0);
        let keeps = wide && tall && h.keeps != 0;
        Give {
            wide,
            tall,
            aspect: keeps.then_some((h.width, h.height)),
        }
    }
    fn float(&self, title: &CStr, above: Option<c_ulong>) -> Result<()> {
        let gui = self.gui().context("The plugin has no editor")?;
        ensure!(
            unsafe {
                if let Some(x11) = above {
                    let window = GuiWindow {
                        api: X11.as_ptr(),
                        x11,
                    };
                    // One that cannot do it is shown all the same.
                    ((*gui).set_transient)(self.fx, &window);
                }
                ((*gui).suggest_title)(self.fx, title.as_ptr());
                ((*gui).show)(self.fx) != 0
            },
            "The plugin cannot show its editor"
        );
        Ok(())
    }

    fn embed(&self, window: c_ulong) -> Result<()> {
        let gui = self.gui().context("The plugin has no editor")?;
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
        let code = unsafe { ((*self.gui()?).get_size)(self.fx, &mut width, &mut height) };
        (code != 0).then_some((width, height))
    }

    fn resizable(&self) -> bool {
        self.gui()
            .is_some_and(|g| unsafe { ((*g).can_resize)(self.fx) } != 0)
    }

    fn regain(&self, width: u32, height: u32) -> bool {
        self.resize(width, height);
        true
    }
    fn resize(&self, width: u32, height: u32) {
        let Some(gui) = self.gui() else {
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

    fn timer(&self, key: usize) {
        if let Some(t) = self.extension::<TimerSupport>(c"clap.timer-support") {
            unsafe { ((*t).on_timer)(self.fx, key as u32) };
        }
    }

    fn ready(&self, _: usize, fd: RawFd, events: i16) {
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

    fn detach(&self) {
        if let Some((gui, _)) = self.gui.take() {
            unsafe { ((*gui).destroy)(self.fx) };
        }
    }
}

impl Drop for Clap {
    fn drop(&mut self) {
        self.detach();
        self.stop(&mut self.voice());
        // Its threads must be gone before it is.
        if let Some(pool) = self.room.pool.get() {
            pool.end();
        }
        unsafe { ((*self.fx).destroy)(self.fx) };
        // `module` runs the entry's deinit afterwards.
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! VST3 host for Linux. Interface layouts follow Steinberg's public C API; on
//! Linux they are plain C vtables with big-endian interface ids.
use super::{
    editor::{self, View},
    helper::{fits, Bus, Clock, Effect, Library, Note, LAYOUT, MAX_BUSES},
    spread::Spread,
    *,
};
use std::{
    cell::Cell,
    collections::BTreeMap,
    ffi::{c_char, c_int, c_ulong, c_void, CStr, CString},
    marker::PhantomData,
    os::fd::RawFd,
    ptr::{null, null_mut},
    sync::{
        atomic::{fence, AtomicBool, AtomicU32, Ordering::*},
        Mutex,
    },
};

type Code = i32;
type This = *mut c_void;
type Uid = [u8; 16];
const OK: Code = 0;
const FALSE: Code = 1;
const INVALID: Code = 2;
const UNIMPLEMENTED: Code = 3;
const NO_INTERFACE: Code = -1;
const STEREO: u64 = 3;
const AUDIO: i32 = 0;
const EVENT: i32 = 1;

const fn uid(a: u32, b: u32, c: u32, d: u32) -> Uid {
    ((a as u128) << 96 | (b as u128) << 64 | (c as u128) << 32 | d as u128).to_be_bytes()
}
const UNKNOWN: Uid = uid(0, 0, 0xC0000000, 0x46);
const FACTORY2: Uid = uid(0x0007B650, 0xF24B4C0B, 0xA464EDB9, 0xF00B2ABB);
const EVENT_LIST: Uid = uid(0x3A2C4214, 0x346349FE, 0xB2C4F397, 0xB9695A44);
const STREAM: Uid = uid(0xC3BF6EA2, 0x30994752, 0x9B6BF990, 0x1EE33E9B);
const COMPONENT: Uid = uid(0xE831FF31, 0xF2D54301, 0x928EBBEE, 0x25697802);
const PROCESSOR: Uid = uid(0x42043F99, 0xB7DA453C, 0xA569E79D, 0x9AAEC33D);
const CONTROLLER: Uid = uid(0xDCD7BBE3, 0x7742448D, 0xA874AACC, 0x979C759E);
const CONNECTION: Uid = uid(0x70A4156F, 0x6E6E4026, 0x989148BF, 0xAA60D8D1);
const HOST_APPLICATION: Uid = uid(0x58E595CC, 0xDB2D4969, 0x8B6AAF8C, 0x36A664E5);
const COMPONENT_HANDLER: Uid = uid(0x93A0BEA3, 0x0BD045DB, 0x8E890B0C, 0xC1E46AC6);
const PARAMETER_CHANGES: Uid = uid(0xA4779663, 0x0BB64A56, 0xB44384A8, 0x466FEB9D);
const VALUE_QUEUE: Uid = uid(0x01263A18, 0xED074F6F, 0x98C9D356, 0x4686F9BA);
const MESSAGE: Uid = uid(0x936F033B, 0xC6C047DB, 0xBB0882F8, 0x13C1E613);
const ATTRIBUTES: Uid = uid(0x1E5F0AEB, 0xCC7F4533, 0xA2544011, 0x38AD5EE4);
const PLUG_VIEW: Uid = uid(0x5BC32507, 0xD06049EA, 0xA6151B52, 0x2B755B29);
const PLUG_FRAME: Uid = uid(0x367FAF01, 0xAFA94693, 0x8D4DA2A0, 0xED0882A3);
const RUN_LOOP: Uid = uid(0x18C35366, 0x97764F1A, 0x9C5B8385, 0x7A871389);
const NOTE_EXPRESSION: Uid = uid(0xB7F8F859, 0x41234872, 0x91169581, 0x4F3721A3);
const MIDI_MAPPING: Uid = uid(0xDF0FF9F7, 0x49B74669, 0xB63AB732, 0x7ADBF5E5);
const X11: &CStr = c"X11EmbedWindowID";
/// Numbers of channel pressure and pitch bend among the MIDI controllers.
const AFTERTOUCH: i16 = 128;
const BEND: i16 = 129;

#[repr(C)]
struct Unknown {
    query: unsafe extern "C" fn(This, *const Uid, *mut This) -> Code,
    add: unsafe extern "C" fn(This) -> u32,
    release: unsafe extern "C" fn(This) -> u32,
}
#[repr(C)]
struct Factory {
    base: Unknown,
    info: unsafe extern "C" fn(This, *mut c_void) -> Code,
    count: unsafe extern "C" fn(This) -> i32,
    class: unsafe extern "C" fn(This, i32, *mut ClassInfo) -> Code,
    create: unsafe extern "C" fn(This, *const Uid, *const Uid, *mut This) -> Code,
}
#[repr(C)]
struct ClassInfo {
    cid: Uid,
    cardinality: i32,
    category: [u8; 32],
    name: [u8; 64],
}
#[repr(C)]
struct Factory2 {
    base: Factory,
    class: unsafe extern "C" fn(This, i32, *mut ClassInfo2) -> Code,
}
#[repr(C)]
struct ClassInfo2 {
    base: ClassInfo,
    flags: u32,
    /// Separated by vertical bars, for example `Instrument|Synth`.
    categories: [u8; 128],
    vendor: [u8; 64],
    version: [u8; 64],
    sdk: [u8; 64],
}
#[repr(C)]
struct Component {
    base: Unknown,
    initialize: unsafe extern "C" fn(This, This) -> Code,
    terminate: unsafe extern "C" fn(This) -> Code,
    controller: unsafe extern "C" fn(This, *mut Uid) -> Code,
    io_mode: unsafe extern "C" fn(This, i32) -> Code,
    bus_count: unsafe extern "C" fn(This, i32, i32) -> i32,
    bus: unsafe extern "C" fn(This, i32, i32, i32, *mut BusInfo) -> Code,
    routing: unsafe extern "C" fn(This, *mut c_void, *mut c_void) -> Code,
    activate_bus: unsafe extern "C" fn(This, i32, i32, i32, u8) -> Code,
    set_active: unsafe extern "C" fn(This, u8) -> Code,
    set_state: unsafe extern "C" fn(This, This) -> Code,
    get_state: unsafe extern "C" fn(This, This) -> Code,
}
#[repr(C)]
struct BusInfo {
    media: i32,
    direction: i32,
    channels: i32,
    name: [u16; 128],
    kind: i32,
    flags: u32,
}
#[repr(C)]
struct Processor {
    base: Unknown,
    set_arrangements: unsafe extern "C" fn(This, *mut u64, i32, *mut u64, i32) -> Code,
    arrangement: unsafe extern "C" fn(This, i32, i32, *mut u64) -> Code,
    can_process: unsafe extern "C" fn(This, i32) -> Code,
    latency: unsafe extern "C" fn(This) -> u32,
    setup: unsafe extern "C" fn(This, *mut Setup) -> Code,
    set_processing: unsafe extern "C" fn(This, u8) -> Code,
    process: unsafe extern "C" fn(This, *mut Data) -> Code,
    tail: unsafe extern "C" fn(This) -> u32,
}
#[repr(C)]
struct Setup {
    mode: i32,
    sample_size: i32,
    max_frames: i32,
    rate: f64,
}
#[repr(C)]
struct Buffers {
    channels: i32,
    silence: u64,
    data: *mut *mut f32,
}
#[repr(C)]
struct Data {
    mode: i32,
    sample_size: i32,
    frames: i32,
    input_count: i32,
    output_count: i32,
    inputs: *mut Buffers,
    outputs: *mut Buffers,
    changes: This,
    output_changes: This,
    events: This,
    output_events: This,
    context: *mut Context3,
}
#[repr(C)]
#[derive(Default)]
struct Context3 {
    state: u32,
    rate: f64,
    project_frame: i64,
    system_time: i64,
    steady_frame: i64,
    beats: f64,
    bar: f64,
    cycle_start: f64,
    cycle_end: f64,
    tempo: f64,
    numerator: i32,
    denominator: i32,
    chord: (u8, u8, i16),
    smpte: i32,
    frame_rate: [u32; 2],
    next_clock: i32,
}
#[repr(C)]
struct Controller {
    base: Unknown,
    initialize: unsafe extern "C" fn(This, This) -> Code,
    terminate: unsafe extern "C" fn(This) -> Code,
    set_component_state: unsafe extern "C" fn(This, This) -> Code,
    set_state: unsafe extern "C" fn(This, This) -> Code,
    get_state: unsafe extern "C" fn(This, This) -> Code,
    count: unsafe extern "C" fn(This) -> i32,
    info: unsafe extern "C" fn(This, i32, *mut ParameterInfo) -> Code,
    to_text: unsafe extern "C" fn(This, u32, f64, *mut u16) -> Code,
    from_text: unsafe extern "C" fn(This, u32, *mut u16, *mut f64) -> Code,
    to_plain: unsafe extern "C" fn(This, u32, f64) -> f64,
    to_normalized: unsafe extern "C" fn(This, u32, f64) -> f64,
    get: unsafe extern "C" fn(This, u32) -> f64,
    set: unsafe extern "C" fn(This, u32, f64) -> Code,
    set_handler: unsafe extern "C" fn(This, This) -> Code,
    create_view: unsafe extern "C" fn(This, *const c_char) -> This,
}
#[repr(C)]
struct ParameterInfo {
    id: u32,
    title: [u16; 128],
    short_title: [u16; 128],
    units: [u16; 128],
    steps: i32,
    default: f64,
    unit: i32,
    flags: i32,
}
#[repr(C)]
struct Connection {
    base: Unknown,
    connect: unsafe extern "C" fn(This, This) -> Code,
    disconnect: unsafe extern "C" fn(This, This) -> Code,
    notify: unsafe extern "C" fn(This, This) -> Code,
}
/// Kinds of note expression a plugin knows, by index.
#[repr(C)]
struct Expressions {
    base: Unknown,
    count: unsafe extern "C" fn(This, i32, i16) -> i32,
    info: unsafe extern "C" fn(This, i32, i16, i32, *mut ExpressionInfo) -> Code,
    to_text: unsafe extern "C" fn(This, i32, i16, u32, f64, *mut u16) -> Code,
    from_text: unsafe extern "C" fn(This, i32, i16, u32, *const u16, *mut f64) -> Code,
}
#[repr(C)]
struct ExpressionInfo {
    id: u32,
    title: [u16; 128],
    short: [u16; 128],
    units: [u16; 128],
    unit: i32,
    /// Default, minimum and maximum.
    values: [f64; 3],
    steps: i32,
    param: u32,
    flags: i32,
}
/// The parameter behind a MIDI controller of one channel.
#[repr(C)]
struct Mapping {
    base: Unknown,
    parameter: unsafe extern "C" fn(This, i32, i16, i16, *mut u32) -> Code,
}
/// How the movement of single notes reaches a plugin.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Feel {
    /// Note expressions of these kinds: volume, pan, tuning and brightness.
    Notes([bool; 4]),
    /// Every note on a channel of its own, each with its own parameters for
    /// bend, pressure and brightness.
    Channels,
    /// Only pressure, which every plugin may be told about.
    Pressure,
}

#[repr(C)]
struct PlugView {
    base: Unknown,
    supported: unsafe extern "C" fn(This, *const c_char) -> Code,
    attached: unsafe extern "C" fn(This, *mut c_void, *const c_char) -> Code,
    removed: unsafe extern "C" fn(This) -> Code,
    wheel: unsafe extern "C" fn(This, f32) -> Code,
    key_down: unsafe extern "C" fn(This, u16, i16, i16) -> Code,
    key_up: unsafe extern "C" fn(This, u16, i16, i16) -> Code,
    size: unsafe extern "C" fn(This, *mut Rect) -> Code,
    on_size: unsafe extern "C" fn(This, *mut Rect) -> Code,
    on_focus: unsafe extern "C" fn(This, u8) -> Code,
    set_frame: unsafe extern "C" fn(This, This) -> Code,
    can_resize: unsafe extern "C" fn(This) -> Code,
    constrain: unsafe extern "C" fn(This, *mut Rect) -> Code,
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}
impl Rect {
    fn new(width: u32, height: u32) -> Self {
        Self {
            right: width as i32,
            bottom: height as i32,
            ..Self::default()
        }
    }
    fn size(&self) -> Option<(u32, u32)> {
        let width = self.right.checked_sub(self.left)?.try_into().ok()?;
        let height = self.bottom.checked_sub(self.top)?.try_into().ok()?;
        editor::valid(width, height).then_some((width, height))
    }
}
#[repr(C)]
struct TimerHandler {
    base: Unknown,
    on_timer: unsafe extern "C" fn(This),
}
#[repr(C)]
struct EventHandler {
    base: Unknown,
    ready: unsafe extern "C" fn(This, c_int),
}

/// One owned reference to a plugin object whose vtable is `V`.
struct Com<V>(This, PhantomData<V>);
impl<V> Com<V> {
    /// Takes over the reference in `p`.
    unsafe fn own(p: This) -> Option<Self> {
        // Lazy: dropping a `Com` made from null would call through it.
        (!p.is_null()).then(|| Self(p, PhantomData))
    }
    /// Adds a reference to the one the plugin holds in `p`.
    unsafe fn share(p: This) -> Self {
        ((**p.cast::<*const Unknown>()).add)(p);
        Self(p, PhantomData)
    }
    fn v(&self) -> &V {
        unsafe { &**self.0.cast::<*const V>() }
    }
    fn query<W>(&self, id: &Uid) -> Option<Com<W>> {
        let mut p = null_mut();
        unsafe {
            let base = &**self.0.cast::<*const Unknown>();
            ((base.query)(self.0, id, &mut p) == OK)
                .then(|| Com::own(p))
                .flatten()
        }
    }
}
impl<V> Drop for Com<V> {
    fn drop(&mut self) {
        unsafe { ((**self.0.cast::<*const Unknown>()).release)(self.0) };
    }
}

// ---- Objects offered to the plugin ----------------------------------------

unsafe fn answer(this: This, id: *const Uid, out: *mut This, own: &Uid) -> Code {
    if *id == UNKNOWN || *id == *own {
        ((**this.cast::<*const Unknown>()).add)(this);
        *out = this;
        OK
    } else {
        *out = null_mut();
        NO_INTERFACE
    }
}
/// Reference counts of objects that outlive every plugin reference.
unsafe extern "C" fn fixed(_: This) -> u32 {
    1
}
macro_rules! query {
    ($name:ident, $id:expr) => {
        unsafe extern "C" fn $name(this: This, id: *const Uid, out: *mut This) -> Code {
            answer(this, id, out, &$id)
        }
    };
}
query!(query_app, HOST_APPLICATION);
query!(query_handler, COMPONENT_HANDLER);
query!(query_stream, STREAM);
query!(query_changes, PARAMETER_CHANGES);
query!(query_queue, VALUE_QUEUE);
query!(query_events, EVENT_LIST);
query!(query_message, MESSAGE);
query!(query_attributes, ATTRIBUTES);

#[repr(C)]
struct AppVtable {
    base: Unknown,
    name: unsafe extern "C" fn(This, *mut u16) -> Code,
    create: unsafe extern "C" fn(This, *const Uid, *const Uid, *mut This) -> Code,
}
static APP: &AppVtable = &AppVtable {
    base: Unknown {
        query: query_app,
        add: fixed,
        release: fixed,
    },
    name: app_name,
    create: app_create,
};
fn app() -> This {
    (&raw const APP).cast_mut().cast()
}
unsafe extern "C" fn app_name(_: This, out: *mut u16) -> Code {
    for (i, c) in "TrackCraft\0".encode_utf16().enumerate() {
        *out.add(i) = c;
    }
    OK
}
unsafe extern "C" fn app_create(
    _: This,
    class: *const Uid,
    id: *const Uid,
    out: *mut This,
) -> Code {
    *out = null_mut();
    let p = match *class {
        MESSAGE => Message::create(),
        ATTRIBUTES => Attributes::create(),
        _ => return NO_INTERFACE,
    };
    let base = &**p.cast::<*const Unknown>();
    let result = (base.query)(p, id, out);
    (base.release)(p);
    result
}

#[repr(C)]
struct HandlerVtable {
    base: Unknown,
    begin: unsafe extern "C" fn(This, u32) -> Code,
    perform: unsafe extern "C" fn(This, u32, f64) -> Code,
    end: unsafe extern "C" fn(This, u32) -> Code,
    restart: unsafe extern "C" fn(This, i32) -> Code,
}
static HANDLER: &HandlerVtable = &HandlerVtable {
    base: Unknown {
        query: query_handler,
        add: fixed,
        release: fixed,
    },
    begin: gesture,
    perform: perform_edit,
    end: gesture,
    restart: restart_component,
};
/// Parameter changes for the next block, at most one per id.
static EDITS: Mutex<Vec<(u32, f64)>> = Mutex::new(vec![]);
static RESTART: AtomicBool = AtomicBool::new(false);
fn edit(id: u32, value: f64) {
    if value.is_finite() {
        let mut list = EDITS.lock().unwrap_or_else(|e| e.into_inner());
        list.retain(|e| e.0 != id);
        list.push((id, value.clamp(0., 1.)));
    }
}
unsafe extern "C" fn gesture(_: This, _: u32) -> Code {
    OK
}
unsafe extern "C" fn perform_edit(_: This, id: u32, value: f64) -> Code {
    edit(id, value);
    OK
}
unsafe extern "C" fn restart_component(_: This, flags: i32) -> Code {
    // Reload, bus and latency changes take effect by reactivating.
    if flags & 0b1011 != 0 {
        RESTART.store(true, SeqCst);
    }
    OK
}

#[repr(C)]
struct FrameVtable {
    base: Unknown,
    resize: unsafe extern "C" fn(This, This, *mut Rect) -> Code,
}
static FRAME: &FrameVtable = &FrameVtable {
    base: Unknown {
        query: query_frame,
        add: fixed,
        release: fixed,
    },
    resize: frame_resize,
};
unsafe extern "C" fn query_frame(this: This, id: *const Uid, out: *mut This) -> Code {
    if *id == RUN_LOOP {
        *out = (&raw const LOOP).cast_mut().cast();
        return OK;
    }
    answer(this, id, out, &PLUG_FRAME)
}
thread_local!(static RESIZING: Cell<bool> = const { Cell::new(false) });
/// The window follows as soon as control returns to the editor's loop.
unsafe extern "C" fn frame_resize(_: This, view: This, rect: *mut Rect) -> Code {
    if view.is_null() || rect.is_null() {
        return INVALID;
    }
    let mut rect = *rect;
    let Some((width, height)) = rect.size() else {
        return INVALID;
    };
    editor::request_size(width, height);
    // Some views ask again from within `on_size`.
    if !RESIZING.replace(true) {
        let view = Com::<PlugView>::share(view);
        (view.v().on_size)(view.0, &mut rect);
        RESIZING.set(false);
    }
    OK
}

#[repr(C)]
struct LoopVtable {
    base: Unknown,
    add_handler: unsafe extern "C" fn(This, This, c_int) -> Code,
    remove_handler: unsafe extern "C" fn(This, This) -> Code,
    add_timer: unsafe extern "C" fn(This, This, u64) -> Code,
    remove_timer: unsafe extern "C" fn(This, This) -> Code,
}
query!(query_loop, RUN_LOOP);
static LOOP: &LoopVtable = &LoopVtable {
    base: Unknown {
        query: query_loop,
        add: fixed,
        release: fixed,
    },
    add_handler: loop_add_handler,
    remove_handler: loop_remove_handler,
    add_timer: loop_add_timer,
    remove_timer: loop_remove_timer,
};
/// Drops one reference per registration. The key is the handler's address.
unsafe fn forget(handler: This, registrations: usize) -> Code {
    for _ in 0..registrations {
        drop(Com::<Unknown>::own(handler));
    }
    if registrations > 0 {
        OK
    } else {
        FALSE
    }
}
unsafe extern "C" fn loop_add_handler(_: This, handler: This, fd: c_int) -> Code {
    if handler.is_null() || !editor::add_watch(handler as usize, fd, true, false) {
        return INVALID;
    }
    std::mem::forget(Com::<Unknown>::share(handler));
    OK
}
unsafe extern "C" fn loop_remove_handler(_: This, handler: This) -> Code {
    forget(handler, editor::remove_watch(handler as usize, None))
}
unsafe extern "C" fn loop_add_timer(_: This, handler: This, milliseconds: u64) -> Code {
    if handler.is_null() {
        return INVALID;
    }
    editor::add_timer(handler as usize, milliseconds);
    std::mem::forget(Com::<Unknown>::share(handler));
    OK
}
unsafe extern "C" fn loop_remove_timer(_: This, handler: This) -> Code {
    forget(handler, editor::remove_timer(handler as usize))
}

#[repr(C)]
struct StreamVtable {
    base: Unknown,
    read: unsafe extern "C" fn(This, *mut u8, i32, *mut i32) -> Code,
    write: unsafe extern "C" fn(This, *const u8, i32, *mut i32) -> Code,
    seek: unsafe extern "C" fn(This, i64, i32, *mut i64) -> Code,
    tell: unsafe extern "C" fn(This, *mut i64) -> Code,
}
#[repr(C)]
struct Stream {
    vtable: &'static StreamVtable,
    data: Vec<u8>,
    at: usize,
}
static STREAM_VTABLE: StreamVtable = StreamVtable {
    base: Unknown {
        query: query_stream,
        add: fixed,
        release: fixed,
    },
    read: stream_read,
    write: stream_write,
    seek: stream_seek,
    tell: stream_tell,
};
impl Stream {
    fn new(data: &[u8]) -> Self {
        Self {
            vtable: &STREAM_VTABLE,
            data: data.into(),
            at: 0,
        }
    }
    fn this(&mut self) -> This {
        (self as *mut Self).cast()
    }
}
unsafe extern "C" fn stream_read(this: This, out: *mut u8, size: i32, done: *mut i32) -> Code {
    let s = &mut *this.cast::<Stream>();
    let n = (s.data.len() - s.at).min(size.max(0) as usize);
    std::ptr::copy_nonoverlapping(s.data.as_ptr().add(s.at), out, n);
    s.at += n;
    if !done.is_null() {
        *done = n as i32;
    }
    OK
}
unsafe extern "C" fn stream_write(this: This, data: *const u8, size: i32, done: *mut i32) -> Code {
    let s = &mut *this.cast::<Stream>();
    let n = size.max(0) as usize;
    if !done.is_null() {
        *done = 0;
    }
    if n > MAX_STATE - s.at {
        return INVALID;
    }
    if s.data.len() < s.at + n {
        s.data.resize(s.at + n, 0);
    }
    std::ptr::copy_nonoverlapping(data, s.data.as_mut_ptr().add(s.at), n);
    s.at += n;
    if !done.is_null() {
        *done = n as i32;
    }
    OK
}
unsafe extern "C" fn stream_seek(this: This, to: i64, mode: i32, result: *mut i64) -> Code {
    let s = &mut *this.cast::<Stream>();
    let base = match mode {
        0 => 0,
        1 => s.at,
        2 => s.data.len(),
        _ => return INVALID,
    } as i64;
    s.at = base.saturating_add(to).clamp(0, s.data.len() as i64) as usize;
    stream_tell(this, result);
    OK
}
unsafe extern "C" fn stream_tell(this: This, at: *mut i64) -> Code {
    if !at.is_null() {
        *at = (*this.cast::<Stream>()).at as i64;
    }
    OK
}

#[repr(C)]
struct ChangesVtable {
    base: Unknown,
    count: unsafe extern "C" fn(This) -> i32,
    get: unsafe extern "C" fn(This, i32) -> This,
    add: unsafe extern "C" fn(This, *const u32, *mut i32) -> This,
}
#[repr(C)]
struct Changes {
    vtable: &'static ChangesVtable,
    queues: Vec<Queue>,
}
#[repr(C)]
struct QueueVtable {
    base: Unknown,
    id: unsafe extern "C" fn(This) -> u32,
    count: unsafe extern "C" fn(This) -> i32,
    get: unsafe extern "C" fn(This, i32, *mut i32, *mut f64) -> Code,
    add: unsafe extern "C" fn(This, i32, f64, *mut i32) -> Code,
}
#[repr(C)]
struct Queue {
    vtable: &'static QueueVtable,
    id: u32,
    /// Frame and value in time order. Plugins draw straight lines between.
    points: Vec<(i32, f64)>,
}
static CHANGES_VTABLE: ChangesVtable = ChangesVtable {
    base: Unknown {
        query: query_changes,
        add: fixed,
        release: fixed,
    },
    count: changes_count,
    get: changes_get,
    add: changes_add,
};
static QUEUE_VTABLE: QueueVtable = QueueVtable {
    base: Unknown {
        query: query_queue,
        add: fixed,
        release: fixed,
    },
    id: queue_id,
    count: queue_count,
    get: queue_get,
    add: queue_add,
};
unsafe extern "C" fn changes_count(this: This) -> i32 {
    let queues = &(*this.cast::<Changes>()).queues;
    queues.len() as i32
}
unsafe extern "C" fn changes_get(this: This, i: i32) -> This {
    let queues = &mut (*this.cast::<Changes>()).queues;
    queues
        .get_mut(i as usize)
        .map_or(null_mut(), |q| (q as *mut Queue).cast())
}
unsafe extern "C" fn changes_add(_: This, _: *const u32, _: *mut i32) -> This {
    null_mut()
}
unsafe extern "C" fn queue_id(this: This) -> u32 {
    (*this.cast::<Queue>()).id
}
unsafe extern "C" fn queue_count(this: This) -> i32 {
    let points = &(*this.cast::<Queue>()).points;
    points.len() as i32
}
unsafe extern "C" fn queue_get(this: This, i: i32, offset: *mut i32, value: *mut f64) -> Code {
    let points = &(*this.cast::<Queue>()).points;
    let Some(&(at, v)) = usize::try_from(i).ok().and_then(|i| points.get(i)) else {
        return INVALID;
    };
    *offset = at;
    *value = v;
    OK
}
unsafe extern "C" fn queue_add(_: This, _: i32, _: f64, _: *mut i32) -> Code {
    FALSE
}

#[repr(C)]
struct EventsVtable {
    base: Unknown,
    count: unsafe extern "C" fn(This) -> i32,
    get: unsafe extern "C" fn(This, i32, *mut Event) -> Code,
    add: unsafe extern "C" fn(This, *mut Event) -> Code,
}
#[repr(C)]
struct Events {
    vtable: &'static EventsVtable,
    list: Vec<Event>,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Event {
    bus: i32,
    offset: i32,
    beats: f64,
    flags: u16,
    kind: u16,
    data: EventData,
}
/// The kinds sent here. Padding gives it the size of the full C union.
#[repr(C)]
#[derive(Clone, Copy)]
union EventData {
    on: NoteOn,
    off: NoteOff,
    pressure: PolyPressure,
    expression: Expression,
    full: [u64; 3],
}
#[repr(C)]
#[derive(Clone, Copy)]
struct NoteOn {
    channel: i16,
    pitch: i16,
    tuning: f32,
    velocity: f32,
    length: i32,
    id: i32,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct NoteOff {
    channel: i16,
    pitch: i16,
    velocity: f32,
    id: i32,
    tuning: f32,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct PolyPressure {
    channel: i16,
    pitch: i16,
    pressure: f32,
    id: i32,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Expression {
    what: u32,
    id: i32,
    value: f64,
}
const _: () = assert!(size_of::<Event>() == 48);
static EVENTS_VTABLE: EventsVtable = EventsVtable {
    base: Unknown {
        query: query_events,
        add: fixed,
        release: fixed,
    },
    count: events_count,
    get: events_get,
    add: events_add,
};
unsafe extern "C" fn events_count(this: This) -> i32 {
    let list = &(*this.cast::<Events>()).list;
    list.len() as i32
}
unsafe extern "C" fn events_get(this: This, i: i32, out: *mut Event) -> Code {
    let list = &(*this.cast::<Events>()).list;
    let Some(event) = list.get(i as usize) else {
        return INVALID;
    };
    *out = *event;
    OK
}
unsafe extern "C" fn events_add(_: This, _: *mut Event) -> Code {
    FALSE
}
/// `id` ties expressions to their note, or is -1.
fn event(note: &Note, channel: i16, id: i32, clock: &Clock) -> Event {
    let pitch = note.key.into();
    // Zeroed first, so that the unused part of the union is defined.
    let mut data = EventData { full: [0; 3] };
    let on = note.velocity > 0;
    if on {
        data.on = NoteOn {
            channel,
            pitch,
            tuning: 0.,
            velocity: f32::from(note.velocity) / 127.,
            length: 0,
            id,
        };
    } else {
        data.off = NoteOff {
            channel,
            pitch,
            velocity: 0.,
            id,
            tuning: 0.,
        };
    }
    placed(note.at, if on { 0 } else { 1 }, data, clock)
}
fn placed(at: u16, kind: u16, data: EventData, clock: &Clock) -> Event {
    Event {
        bus: 0,
        offset: at.into(),
        beats: clock.beats() + f64::from(at) * clock.bpm / (60. * 48000.),
        flags: 0,
        kind,
        data,
    }
}
/// One movement of a note, if the plugin has a use for it.
fn expressed(t: &Touch, channel: i16, known: [bool; 4], clock: &Clock) -> Option<Event> {
    let value = t.value as f64;
    let mut data = EventData { full: [0; 3] };
    let id = t.key.into();
    let (what, value) = match t.lane {
        Lane::Pressure => {
            data.pressure = PolyPressure {
                channel,
                pitch: t.key.into(),
                pressure: t.value.clamp(0., 1.),
                id: if known == [false; 4] { -1 } else { id },
            };
            return Some(placed(t.at, 3, data, clock));
        }
        Lane::Gain => (0, value / 4.),
        Lane::Pan => (1, (value + 1.) / 2.),
        Lane::Pitch => (2, value / 240. + 0.5),
        Lane::Timbre => (5, (value + 1.) / 2.),
    };
    known[what.min(3)].then(|| {
        data.expression = Expression {
            what: what as u32,
            id,
            value: value.clamp(0., 1.),
        };
        placed(t.at, 4, data, clock)
    })
}

// Component and controller talk through messages allocated by the host.
#[repr(C)]
struct MessageVtable {
    base: Unknown,
    id: unsafe extern "C" fn(This) -> *const c_char,
    set_id: unsafe extern "C" fn(This, *const c_char),
    attributes: unsafe extern "C" fn(This) -> This,
}
#[repr(C)]
struct Message {
    vtable: &'static MessageVtable,
    references: AtomicU32,
    id: Option<CString>,
    attributes: This,
}
static MESSAGE_VTABLE: MessageVtable = MessageVtable {
    base: Unknown {
        query: query_message,
        add: message_add,
        release: message_release,
    },
    id: message_id,
    set_id: message_set_id,
    attributes: message_attributes,
};
impl Message {
    fn create() -> This {
        Box::into_raw(Box::new(Self {
            vtable: &MESSAGE_VTABLE,
            references: 1.into(),
            id: None,
            attributes: Attributes::create(),
        }))
        .cast()
    }
}
unsafe extern "C" fn message_add(this: This) -> u32 {
    (*this.cast::<Message>()).references.fetch_add(1, Relaxed) + 1
}
unsafe extern "C" fn message_release(this: This) -> u32 {
    let left = (*this.cast::<Message>()).references.fetch_sub(1, Release) - 1;
    if left == 0 {
        fence(Acquire);
        let message = Box::from_raw(this.cast::<Message>());
        attributes_release(message.attributes);
    }
    left
}
unsafe extern "C" fn message_id(this: This) -> *const c_char {
    let id = &(*this.cast::<Message>()).id;
    id.as_ref().map_or(null(), |s| s.as_ptr())
}
unsafe extern "C" fn message_set_id(this: This, id: *const c_char) {
    (*this.cast::<Message>()).id = (!id.is_null()).then(|| CStr::from_ptr(id).to_owned());
}
unsafe extern "C" fn message_attributes(this: This) -> This {
    (*this.cast::<Message>()).attributes
}

enum Value {
    Int(i64),
    Float(f64),
    Text(Vec<u16>),
    Binary(Vec<u8>),
}
#[repr(C)]
struct AttributesVtable {
    base: Unknown,
    set_int: unsafe extern "C" fn(This, *const c_char, i64) -> Code,
    get_int: unsafe extern "C" fn(This, *const c_char, *mut i64) -> Code,
    set_float: unsafe extern "C" fn(This, *const c_char, f64) -> Code,
    get_float: unsafe extern "C" fn(This, *const c_char, *mut f64) -> Code,
    set_text: unsafe extern "C" fn(This, *const c_char, *const u16) -> Code,
    get_text: unsafe extern "C" fn(This, *const c_char, *mut u16, u32) -> Code,
    set_binary: unsafe extern "C" fn(This, *const c_char, *const u8, u32) -> Code,
    get_binary: unsafe extern "C" fn(This, *const c_char, *mut *const u8, *mut u32) -> Code,
}
#[repr(C)]
struct Attributes {
    vtable: &'static AttributesVtable,
    references: AtomicU32,
    values: BTreeMap<CString, Value>,
}
static ATTRIBUTES_VTABLE: AttributesVtable = AttributesVtable {
    base: Unknown {
        query: query_attributes,
        add: attributes_add,
        release: attributes_release,
    },
    set_int,
    get_int,
    set_float,
    get_float,
    set_text,
    get_text,
    set_binary,
    get_binary,
};
impl Attributes {
    fn create() -> This {
        Box::into_raw(Box::new(Self {
            vtable: &ATTRIBUTES_VTABLE,
            references: 1.into(),
            values: BTreeMap::new(),
        }))
        .cast()
    }
}
unsafe extern "C" fn attributes_add(this: This) -> u32 {
    let list = &*this.cast::<Attributes>();
    list.references.fetch_add(1, Relaxed) + 1
}
unsafe extern "C" fn attributes_release(this: This) -> u32 {
    let left = (*this.cast::<Attributes>())
        .references
        .fetch_sub(1, Release)
        - 1;
    if left == 0 {
        fence(Acquire);
        drop(Box::from_raw(this.cast::<Attributes>()));
    }
    left
}
unsafe fn put(this: This, id: *const c_char, value: Value) -> Code {
    if id.is_null() {
        return INVALID;
    }
    let list = &mut *this.cast::<Attributes>();
    list.values.insert(CStr::from_ptr(id).to_owned(), value);
    OK
}
unsafe fn look<'a>(this: This, id: *const c_char) -> Option<&'a Value> {
    if id.is_null() {
        return None;
    }
    let list = &*this.cast::<Attributes>();
    list.values.get(CStr::from_ptr(id))
}
unsafe extern "C" fn set_int(this: This, id: *const c_char, value: i64) -> Code {
    put(this, id, Value::Int(value))
}
unsafe extern "C" fn get_int(this: This, id: *const c_char, out: *mut i64) -> Code {
    let Some(Value::Int(v)) = look(this, id) else {
        return FALSE;
    };
    *out = *v;
    OK
}
unsafe extern "C" fn set_float(this: This, id: *const c_char, value: f64) -> Code {
    put(this, id, Value::Float(value))
}
unsafe extern "C" fn get_float(this: This, id: *const c_char, out: *mut f64) -> Code {
    let Some(Value::Float(v)) = look(this, id) else {
        return FALSE;
    };
    *out = *v;
    OK
}
unsafe extern "C" fn set_text(this: This, id: *const c_char, text: *const u16) -> Code {
    if text.is_null() {
        return INVALID;
    }
    let mut n = 0;
    while *text.add(n) != 0 {
        n += 1;
    }
    let text = std::slice::from_raw_parts(text, n + 1).to_vec();
    put(this, id, Value::Text(text))
}
unsafe extern "C" fn get_text(this: This, id: *const c_char, out: *mut u16, bytes: u32) -> Code {
    let Some(Value::Text(v)) = look(this, id) else {
        return FALSE;
    };
    let n = v.len().min(bytes as usize / 2);
    if n > 0 {
        std::ptr::copy_nonoverlapping(v.as_ptr(), out, n);
        *out.add(n - 1) = 0;
    }
    OK
}
unsafe extern "C" fn set_binary(this: This, id: *const c_char, data: *const u8, size: u32) -> Code {
    let data = if size == 0 {
        vec![]
    } else if data.is_null() {
        return INVALID;
    } else {
        std::slice::from_raw_parts(data, size as usize).to_vec()
    };
    put(this, id, Value::Binary(data))
}
unsafe extern "C" fn get_binary(
    this: This,
    id: *const c_char,
    out: *mut *const u8,
    size: *mut u32,
) -> Code {
    let Some(Value::Binary(v)) = look(this, id) else {
        return FALSE;
    };
    *out = v.as_ptr();
    *size = v.len() as u32;
    OK
}

// ---- Loading and processing -----------------------------------------------

pub struct Module {
    library: Library,
    /// Always present once opened; taken before the module's exit function.
    factory: Option<Com<Factory>>,
}
impl Module {
    fn open(mark: &Mark) -> Result<Self> {
        let library = Library::open(&mark.binary)?;
        let get = library.symbol(c"GetPluginFactory")?;
        let entry = library.symbol(c"ModuleEntry")?;
        unsafe {
            let entry: unsafe extern "C" fn(*mut c_void) -> u8 = std::mem::transmute(entry);
            let get: unsafe extern "C" fn() -> This = std::mem::transmute(get);
            ensure!(entry(library.handle()) != 0, "The plugin refused to start");
            let module = Self {
                factory: Com::own(get()),
                library,
            };
            ensure!(module.factory.is_some(), "The file contains no plugins");
            Ok(module)
        }
    }
    fn create<V>(&self, class: &Uid, id: &Uid) -> Option<Com<V>> {
        let f = self.factory.as_ref()?;
        let mut p = null_mut();
        unsafe {
            ((f.v().create)(f.0, class, id, &mut p) == OK)
                .then(|| Com::own(p))
                .flatten()
        }
    }
}
impl Module {
    /// Whether the plugin calls itself an instrument.
    fn instrument(&self, id: &Uid) -> bool {
        let Some(f) = self
            .factory
            .as_ref()
            .and_then(|f| f.query::<Factory2>(&FACTORY2))
        else {
            return false;
        };
        (0..unsafe { (f.v().base.count)(f.0) }.clamp(0, 1024)).any(|i| {
            let mut info: ClassInfo2 = unsafe { std::mem::zeroed() };
            let code = unsafe { (f.v().class)(f.0, i, &mut info) };
            code == OK
                && info.base.cid == *id
                && ascii(&info.categories)
                    .split('|')
                    .any(|c| c == "Instrument")
        })
    }
}
impl Drop for Module {
    fn drop(&mut self) {
        self.factory.take();
        if let Ok(exit) = self.library.symbol(c"ModuleExit") {
            unsafe {
                let exit: unsafe extern "C" fn() -> u8 = std::mem::transmute(exit);
                exit();
            }
        }
    }
}

fn ascii(s: &[u8]) -> String {
    let end = s.iter().position(|b| *b == 0).unwrap_or(s.len());
    String::from_utf8_lossy(&s[..end]).into_owned()
}
fn wide(s: &[u16]) -> String {
    let end = s.iter().position(|b| *b == 0).unwrap_or(s.len());
    String::from_utf16_lossy(&s[..end])
}

pub fn scan(mark: &Mark) -> Result<(Vec<Class>, Module)> {
    let module = Module::open(mark)?;
    let f = module.factory.as_ref().unwrap();
    let mut out = vec![];
    for i in 0..unsafe { (f.v().count)(f.0) }.clamp(0, 1024) {
        let mut info: ClassInfo = unsafe { std::mem::zeroed() };
        if unsafe { (f.v().class)(f.0, i, &mut info) } == OK
            && ascii(&info.category) == "Audio Module Class"
        {
            out.push(Class {
                id: format!("{:032X}", u128::from_be_bytes(info.cid)),
                name: ascii(&info.name),
            });
        }
    }
    Ok((out, module))
}

pub struct Vst3 {
    component: Com<Component>,
    processor: Option<Com<Processor>>,
    controller: Option<Com<Controller>>,
    /// The controller is its own object with its own lifetime.
    separate: bool,
    links: Option<(Com<Connection>, Com<Connection>)>,
    inputs: Vec<Bus>,
    outputs: Vec<Bus>,
    instrument: bool,
    active: bool,
    /// Parameter changes within the next block: id, frame and value.
    changes: Vec<(u32, i32, f64)>,
    feel: Feel,
    touches: Vec<Touch>,
    spread: Spread,
    view: Option<Com<PlugView>>,
    /// The view was given a window.
    attached: bool,
    _module: Module,
}
impl Vst3 {
    pub fn open(mark: &Mark, id: &str, saved: &[u8], changes: &[(u32, f64)]) -> Result<Self> {
        let id = u128::from_str_radix(id, 16)
            .context("Invalid VST3 class")?
            .to_be_bytes();
        let module = Module::open(mark)?;
        let component: Com<Component> = module
            .create(&id, &COMPONENT)
            .context("The file no longer contains this plugin")?;
        ensure!(
            unsafe { (component.v().initialize)(component.0, app()) } == OK,
            "The plugin failed to initialize"
        );
        let mut p = Self {
            component,
            processor: None,
            controller: None,
            separate: false,
            links: None,
            inputs: vec![],
            outputs: vec![],
            instrument: false,
            active: false,
            changes: vec![],
            feel: Feel::Pressure,
            touches: vec![],
            spread: Spread::default(),
            view: None,
            attached: false,
            _module: module,
        };
        p.processor = p.component.query(&PROCESSOR);
        p.connect_controller()?;
        p.restore(saved)?;
        let count = |media| unsafe { (p.component.v().bus_count)(p.component.0, media, 0) };
        p.instrument = count(EVENT) > 0 && (count(AUDIO) == 0 || p._module.instrument(&id));
        p.arrange()?;
        p.feel = p.feeling();
        for &(id, value) in changes {
            p.set(id, value);
        }
        p.start()?;
        Ok(p)
    }

    /// What the plugin says about notes that move.
    fn feeling(&self) -> Feel {
        let Some(e) = self.controller.as_ref().filter(|_| self.instrument) else {
            return Feel::Pressure;
        };
        if let Some(x) = e.query::<Expressions>(&NOTE_EXPRESSION) {
            let mut known = [false; 4];
            let count = unsafe { (x.v().count)(x.0, 0, 0) }.clamp(0, 64);
            for i in 0..count {
                let mut info = ExpressionInfo {
                    id: u32::MAX,
                    title: [0; 128],
                    short: [0; 128],
                    units: [0; 128],
                    unit: -1,
                    values: [0.; 3],
                    steps: 0,
                    param: 0,
                    flags: 0,
                };
                if unsafe { (x.v().info)(x.0, 0, 0, i, &mut info) } == OK {
                    match info.id {
                        0..=2 => known[info.id as usize] = true,
                        5 => known[3] = true,
                        _ => {}
                    }
                }
            }
            if known != [false; 4] {
                return Feel::Notes(known);
            }
        }
        // One bend for all channels is that of a plugin with one sound. Its
        // notes would all move together.
        match (self.mapped(1, BEND), self.mapped(2, BEND)) {
            (Some(a), Some(b)) if a != b => Feel::Channels,
            _ => Feel::Pressure,
        }
    }
    fn mapped(&self, channel: i16, controller: i16) -> Option<u32> {
        let m = self.controller.as_ref()?.query::<Mapping>(&MIDI_MAPPING)?;
        let mut id = 0;
        let found = unsafe { (m.v().parameter)(m.0, 0, channel, controller, &mut id) };
        (found == OK).then_some(id)
    }

    fn processor(&self) -> Result<&Com<Processor>> {
        self.processor
            .as_ref()
            .context("The plugin does not process audio")
    }

    fn connect_controller(&mut self) -> Result<()> {
        let c = &self.component;
        self.controller = c.query(&CONTROLLER);
        if self.controller.is_none() {
            let mut class = [0; 16];
            if unsafe { (c.v().controller)(c.0, &mut class) } != OK {
                return Ok(());
            }
            let Some(e) = self._module.create::<Controller>(&class, &CONTROLLER) else {
                return Ok(());
            };
            ensure!(
                unsafe { (e.v().initialize)(e.0, app()) } == OK,
                "The plugin's controller failed to initialize"
            );
            self.links = c.query(&CONNECTION).zip(e.query(&CONNECTION));
            self.controller = Some(e);
            self.separate = true;
        }
        let e = self.controller.as_ref().unwrap();
        unsafe {
            (e.v().set_handler)(e.0, (&raw const HANDLER).cast_mut().cast());
            if let Some((a, b)) = &self.links {
                (a.v().connect)(a.0, b.0);
                (b.v().connect)(b.0, a.0);
            }
        }
        Ok(())
    }

    fn component_state(&self) -> Result<Option<Stream>> {
        let mut s = Stream::new(&[]);
        let code = unsafe { (self.component.v().get_state)(self.component.0, s.this()) };
        ensure!(
            matches!(code, OK | UNIMPLEMENTED),
            "The plugin cannot save its state, or it exceeds one mebibyte"
        );
        s.at = 0;
        Ok((code == OK).then_some(s))
    }

    /// Saved layout: component state length, component state, controller state.
    fn restore(&mut self, saved: &[u8]) -> Result<()> {
        let mut state = self.component_state()?;
        let mut own: &[u8] = &[];
        if !saved.is_empty() {
            let (size, rest) = saved.split_at_checked(4).context("Damaged plugin state")?;
            let size = u32::from_ne_bytes(size.try_into()?) as usize;
            let (component, controller) = rest
                .split_at_checked(size)
                .context("Damaged plugin state")?;
            own = controller;
            state = None;
            if !component.is_empty() {
                let mut s = Stream::new(component);
                ensure!(
                    unsafe { (self.component.v().set_state)(self.component.0, s.this()) } == OK,
                    "The plugin rejected its saved state"
                );
                s.at = 0;
                state = Some(s);
            }
        }
        let Some(e) = &self.controller else {
            return Ok(());
        };
        // Controllers may lack either call; the component holds the sound.
        unsafe {
            if let Some(s) = &mut state {
                (e.v().set_component_state)(e.0, s.this());
            }
            if !own.is_empty() {
                (e.v().set_state)(e.0, Stream::new(own).this());
            }
        }
        Ok(())
    }

    fn arrange(&mut self) -> Result<()> {
        let (c, p) = (&self.component, self.processor()?);
        let mut layouts = [vec![], vec![]];
        unsafe {
            for (direction, list) in layouts.iter_mut().enumerate() {
                let input = direction == 0;
                let count = (c.v().bus_count)(c.0, AUDIO, direction as i32);
                let least = if self.instrument && input { 0 } else { 1 };
                ensure!((least..=MAX_BUSES as i32).contains(&count), LAYOUT);
                for i in 0..count {
                    let mut speakers = 0;
                    (p.v().arrangement)(p.0, direction as i32, i, &mut speakers);
                    // An instrument's input is its own business.
                    let stereo = i == 0 && !(self.instrument && input);
                    list.push(if stereo { STEREO } else { speakers });
                }
            }
            let [a, b] = &mut layouts;
            // A refusal is fine as long as the main buses are stereo already.
            (p.v().set_arrangements)(
                p.0,
                a.as_mut_ptr(),
                a.len() as i32,
                b.as_mut_ptr(),
                b.len() as i32,
            );
            let mut buses = [vec![], vec![]];
            for (direction, list) in buses.iter_mut().enumerate() {
                for i in 0..layouts[direction].len() {
                    let mut info: BusInfo = std::mem::zeroed();
                    ensure!(
                        (c.v().bus)(c.0, AUDIO, direction as i32, i as i32, &mut info) == OK,
                        "The plugin's audio buses are unreadable"
                    );
                    let channels = info.channels.max(0) as usize;
                    ensure!(
                        i > 0 || fits(self.instrument, direction == 0, channels),
                        LAYOUT
                    );
                    list.push(Bus::new(channels)?);
                }
            }
            ensure!(
                (p.v().can_process)(p.0, 0) == OK,
                "The plugin cannot process 32-bit audio"
            );
            let mut setup = Setup {
                mode: 0,
                sample_size: 0,
                max_frames: MAX_FRAMES as i32,
                rate: 48000.,
            };
            ensure!(
                (p.v().setup)(p.0, &mut setup) == OK,
                "The plugin cannot run at 48 kHz"
            );
            for (direction, list) in buses.iter().enumerate() {
                for i in 0..list.len() as i32 {
                    (c.v().activate_bus)(c.0, AUDIO, direction as i32, i, (i == 0).into());
                }
            }
            if self.instrument {
                (c.v().activate_bus)(c.0, EVENT, 0, 0, 1);
            }
            [self.inputs, self.outputs] = buses;
        }
        Ok(())
    }

    fn start(&mut self) -> Result<()> {
        RESTART.store(false, SeqCst);
        unsafe {
            let code = (self.component.v().set_active)(self.component.0, 1);
            ensure!(
                matches!(code, OK | UNIMPLEMENTED),
                "The plugin refused to start"
            );
            self.active = true;
            // Often left unimplemented, which means nothing to prepare.
            let p = self.processor()?;
            (p.v().set_processing)(p.0, 1);
        }
        Ok(())
    }
    fn stop(&mut self) {
        if std::mem::take(&mut self.active) {
            unsafe {
                if let Some(p) = &self.processor {
                    (p.v().set_processing)(p.0, 0);
                }
                (self.component.v().set_active)(self.component.0, 0);
            }
        }
    }
}

fn buffers(buses: &mut [Bus]) -> Vec<Buffers> {
    buses
        .iter_mut()
        .map(|b| Buffers {
            channels: b.data.len() as i32,
            silence: 0,
            data: b.pointers(),
        })
        .collect()
}

impl Effect for Vst3 {
    fn express(&mut self, touches: &[Touch]) {
        self.touches.extend_from_slice(touches);
    }

    fn instrument(&self) -> bool {
        self.instrument
    }

    fn process(&mut self, pcm: &mut [f32], notes: &[Note], clock: &Clock) -> Result<()> {
        if RESTART.swap(false, SeqCst) {
            self.stop();
            self.start()?;
        }
        self.inputs.iter_mut().for_each(Bus::clear);
        self.outputs.iter_mut().for_each(Bus::clear);
        if let Some(main) = self.inputs.first_mut() {
            main.load(pcm);
        }
        let mut events = Events {
            vtable: &EVENTS_VTABLE,
            list: vec![],
        };
        let touches = std::mem::take(&mut self.touches);
        let moving = self.spread.on() || !touches.is_empty();
        if self.feel == Feel::Channels && moving {
            let mut all = vec![];
            self.spread.run(notes, &touches, |at, data| {
                all.push((at, [data[0], data[1], data.get(2).copied().unwrap_or(0)]));
            });
            for (at, [status, a, b]) in all {
                let channel = (status & 15).into();
                let (controller, value) = match status >> 4 {
                    0x8 | 0x9 => {
                        let velocity = if status >> 4 == 9 { b } else { 0 };
                        let note = Note {
                            at,
                            key: a,
                            velocity,
                        };
                        events.list.push(event(&note, channel, -1, clock));
                        continue;
                    }
                    0xb => (a.into(), b as f64 / 127.),
                    0xd => (AFTERTOUCH, a as f64 / 127.),
                    _ => (BEND, ((b as u16) << 7 | a as u16) as f64 / 16383.),
                };
                if let Some(id) = self.mapped(channel, controller) {
                    self.changes.push((id, at.into(), value));
                }
            }
        } else {
            let known = match self.feel {
                Feel::Notes(known) => known,
                _ => [false; 4],
            };
            let id = |key: u8| if known == [false; 4] { -1 } else { key.into() };
            let list = &mut events.list;
            // An attack comes ahead of what its note starts with.
            let mut touches = touches.iter().peekable();
            for n in notes {
                while let Some(t) = touches.next_if(|t| t.at < n.at) {
                    list.extend(expressed(t, 0, known, clock));
                }
                list.push(event(n, 0, id(n.key), clock));
            }
            list.extend(touches.filter_map(|t| expressed(t, 0, known, clock)));
        }
        let edits = std::mem::take(&mut *EDITS.lock().unwrap_or_else(|e| e.into_inner()));
        let edits = edits.into_iter().map(|(id, value)| (id, 0, value));
        let mut changes = Changes {
            vtable: &CHANGES_VTABLE,
            queues: vec![],
        };
        for (id, at, value) in edits.chain(self.changes.drain(..)) {
            let queues = &mut changes.queues;
            let found = queues.iter().position(|q| q.id == id);
            let i = found.unwrap_or_else(|| {
                queues.push(Queue {
                    vtable: &QUEUE_VTABLE,
                    id,
                    points: vec![],
                });
                queues.len() - 1
            });
            let points = &mut queues[i].points;
            // One point per frame. The curve is what counts.
            if points.last().is_some_and(|p| p.0 == at) {
                points.pop();
            }
            points.push((at, value));
        }
        let mut context = Context3 {
            // Playing; project beats, tempo, bar, time signature, steady time.
            state: 1 << 1 | 1 << 9 | 1 << 10 | 1 << 11 | 1 << 13 | 1 << 17,
            rate: 48000.,
            project_frame: clock.frame as i64,
            steady_frame: clock.steady,
            beats: clock.beats(),
            bar: clock.bar_start(),
            tempo: clock.bpm,
            numerator: clock.meter.into(),
            denominator: 4,
            ..Default::default()
        };
        let mut inputs = buffers(&mut self.inputs);
        let mut outputs = buffers(&mut self.outputs);
        let mut data = Data {
            mode: 0,
            sample_size: 0,
            frames: (pcm.len() / 2) as i32,
            input_count: inputs.len() as i32,
            output_count: outputs.len() as i32,
            inputs: if inputs.is_empty() {
                null_mut()
            } else {
                inputs.as_mut_ptr()
            },
            outputs: outputs.as_mut_ptr(),
            changes: (&raw mut changes).cast(),
            output_changes: null_mut(),
            events: if self.instrument {
                (&raw mut events).cast()
            } else {
                null_mut()
            },
            output_events: null_mut(),
            context: &mut context,
        };
        let p = self.processor()?;
        let code = unsafe { (p.v().process)(p.0, &mut data) };
        ensure!(code == OK, "The plugin reported a processing error");
        self.outputs[0].store(pcm);
        Ok(())
    }

    fn set(&mut self, id: u32, value: f64) {
        edit(id, value);
        if let Some(e) = &self.controller {
            unsafe { (e.v().set)(e.0, id, value.clamp(0., 1.)) };
        }
    }

    fn change(&mut self, at: u16, id: u32, value: f64) {
        self.changes.push((id, at.into(), value.clamp(0., 1.)));
    }

    fn reset(&mut self) -> Result<()> {
        self.stop();
        self.start()
    }

    fn latency(&mut self) -> u32 {
        self.processor
            .as_ref()
            .map_or(0, |p| unsafe { (p.v().latency)(p.0) })
    }

    fn params(&mut self) -> Result<Vec<Param>> {
        // Read only, hidden, program change.
        const SKIP: i32 = 1 << 1 | 1 << 4 | 1 << 15;
        let Some(e) = &self.controller else {
            return Ok(vec![]);
        };
        let mut out = vec![];
        for i in 0..unsafe { (e.v().count)(e.0) } {
            let mut info: ParameterInfo = unsafe { std::mem::zeroed() };
            if unsafe { (e.v().info)(e.0, i, &mut info) } != OK || info.flags & SKIP != 0 {
                continue;
            }
            let value = unsafe { (e.v().get)(e.0, info.id) };
            if !value.is_finite() {
                continue;
            }
            out.push(Param {
                id: info.id,
                name: wide(&info.title),
                min: 0.,
                max: 1.,
                steps: info.steps.max(0) as u32,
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
        let component = self.component_state()?.map_or(vec![], |s| s.data);
        let mut own = Stream::new(&[]);
        if let Some(e) = &self.controller {
            if unsafe { (e.v().get_state)(e.0, own.this()) } != OK {
                own.data.clear();
            }
        }
        if component.is_empty() && own.data.is_empty() {
            return Ok(vec![]);
        }
        let mut out = (component.len() as u32).to_ne_bytes().to_vec();
        out.extend(component);
        out.extend(own.data);
        Ok(out)
    }
}

impl View for Vst3 {
    fn prepare(&mut self) -> Result<(u32, u32)> {
        let e = self
            .controller
            .as_ref()
            .context("The plugin has no editor")?;
        let raw = unsafe { (e.v().create_view)(e.0, c"editor".as_ptr()) };
        let view: Com<Unknown> = unsafe { Com::own(raw) }.context("The plugin has no editor")?;
        // Some plugins return another interface of the view.
        let view = view
            .query::<PlugView>(&PLUG_VIEW)
            .unwrap_or_else(|| Com(std::mem::ManuallyDrop::new(view).0, PhantomData));
        ensure!(
            unsafe { (view.v().supported)(view.0, X11.as_ptr()) } == OK,
            "The plugin's editor cannot be embedded in an X11 window"
        );
        unsafe { (view.v().set_frame)(view.0, (&raw const FRAME).cast_mut().cast()) };
        self.view = Some(view);
        self.size().context("The plugin's editor has no size")
    }

    fn embed(&mut self, window: c_ulong) -> Result<()> {
        let view = self.view.as_ref().context("The plugin has no editor")?;
        // The window id itself travels in the pointer.
        let window = window as usize as *mut c_void;
        ensure!(
            unsafe { (view.v().attached)(view.0, window, X11.as_ptr()) } == OK,
            "The plugin cannot show its editor"
        );
        self.attached = true;
        Ok(())
    }

    fn size(&self) -> Option<(u32, u32)> {
        let view = self.view.as_ref()?;
        let mut rect = Rect::default();
        let code = unsafe { (view.v().size)(view.0, &mut rect) };
        (code == OK).then(|| rect.size()).flatten()
    }

    fn resizable(&self) -> bool {
        self.view
            .as_ref()
            .is_some_and(|v| unsafe { (v.v().can_resize)(v.0) } == OK)
    }

    fn resize(&mut self, width: u32, height: u32) {
        let Some(view) = &self.view else {
            return;
        };
        let mut rect = Rect::new(width, height);
        unsafe {
            let code = (view.v().constrain)(view.0, &mut rect);
            if code != OK || rect.size().is_none() {
                rect = Rect::new(width, height);
            }
            (view.v().on_size)(view.0, &mut rect);
        }
    }

    fn timer(&mut self, key: usize) {
        // Shared, because a handler may unregister itself.
        unsafe {
            let handler = Com::<TimerHandler>::share(key as This);
            (handler.v().on_timer)(handler.0);
        }
    }

    fn ready(&mut self, key: usize, fd: RawFd, _: i16) {
        unsafe {
            let handler = Com::<EventHandler>::share(key as This);
            (handler.v().ready)(handler.0, fd);
        }
    }

    fn detach(&mut self) {
        let Some(view) = self.view.take() else {
            return;
        };
        unsafe {
            // The frame stays until the end: views unregister through it.
            if std::mem::take(&mut self.attached) {
                (view.v().removed)(view.0);
            }
            (view.v().set_frame)(view.0, null_mut());
            drop(view);
            for key in editor::clear() {
                forget(key as This, 1);
            }
        }
    }
}

impl Drop for Vst3 {
    fn drop(&mut self) {
        self.detach();
        self.stop();
        unsafe {
            if let Some((a, b)) = self.links.take() {
                (a.v().disconnect)(a.0, b.0);
                (b.v().disconnect)(b.0, a.0);
            }
            if let Some(e) = self.controller.take() {
                (e.v().set_handler)(e.0, null_mut());
                if self.separate {
                    (e.v().terminate)(e.0);
                }
            }
            self.processor.take();
            (self.component.v().terminate)(self.component.0);
        }
        // The component is released before `_module`, by field order.
    }
}

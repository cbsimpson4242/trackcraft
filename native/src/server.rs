// SPDX-License-Identifier: GPL-3.0-or-later
//! A client of a JACK server that plays and records in the same callback, for
//! the editor. Built on the same run-time loading as `jack.rs`, so nothing has
//! to be there when the program is built or started.
//!
//! Everything goes through a table of the library's functions. A test can put
//! functions of its own in it and stand in for the server.

use crate::bail;
use crate::jack::{library, sym};
use crate::util::Result;
use std::ffi::{c_char, c_int, c_ulong, c_void, CStr, CString};
use std::sync::{
    atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed},
    Arc,
};

pub const NO_START_SERVER: c_int = 1;
pub const PORT_IS_INPUT: c_ulong = 1;
pub const PORT_IS_OUTPUT: c_ulong = 2;
pub const PORT_IS_PHYSICAL: c_ulong = 4;
/// `jack_latency_callback_mode_t`.
pub const CAPTURE: c_int = 0;
pub const PLAYBACK: c_int = 1;
/// `jack_transport_state_t`.
pub const ROLLING: c_int = 1;
pub const STARTING: c_int = 3;
const AUDIO: &CStr = c"32 bit float mono audio";

pub type Client = *mut c_void;
pub type Port = *mut c_void;
pub type OnFrames = extern "C" fn(u32, *mut c_void) -> c_int;
pub type OnXrun = extern "C" fn(*mut c_void) -> c_int;
pub type OnShutdown = extern "C" fn(*mut c_void);

/// `jack_latency_range_t`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Range {
    pub min: u32,
    pub max: u32,
}

/// The functions of the library that are used here.
#[derive(Clone, Copy)]
#[allow(clippy::type_complexity)]
pub struct Calls {
    pub client_open: unsafe extern "C" fn(*const c_char, c_int, *mut c_int, ...) -> Client,
    pub client_close: unsafe extern "C" fn(Client) -> c_int,
    pub set_process: unsafe extern "C" fn(Client, OnFrames, *mut c_void) -> c_int,
    pub set_buffer_size: unsafe extern "C" fn(Client, OnFrames, *mut c_void) -> c_int,
    pub set_sample_rate: unsafe extern "C" fn(Client, OnFrames, *mut c_void) -> c_int,
    pub set_xrun: unsafe extern "C" fn(Client, OnXrun, *mut c_void) -> c_int,
    pub on_shutdown: unsafe extern "C" fn(Client, OnShutdown, *mut c_void),
    pub port_register: unsafe extern "C" fn(Client, *const c_char, *const c_char, c_ulong, c_ulong) -> Port,
    pub port_get_buffer: unsafe extern "C" fn(Port, u32) -> *mut c_void,
    pub port_name: unsafe extern "C" fn(Port) -> *const c_char,
    pub port_latency: unsafe extern "C" fn(Port, c_int, *mut Range),
    /// Not every library has it.
    pub recompute: Option<unsafe extern "C" fn(Client) -> c_int>,
    pub activate: unsafe extern "C" fn(Client) -> c_int,
    pub deactivate: unsafe extern "C" fn(Client) -> c_int,
    pub sample_rate: unsafe extern "C" fn(Client) -> u32,
    pub buffer_size: unsafe extern "C" fn(Client) -> u32,
    pub get_ports: unsafe extern "C" fn(Client, *const c_char, *const c_char, c_ulong) -> *mut *const c_char,
    pub connect: unsafe extern "C" fn(Client, *const c_char, *const c_char) -> c_int,
    pub free: unsafe extern "C" fn(*mut c_void),
    /// With no place for the position, which nobody needs here.
    pub transport_query: unsafe extern "C" fn(Client, *mut c_void) -> c_int,
    pub transport_frame: unsafe extern "C" fn(Client) -> u32,
    pub transport_start: unsafe extern "C" fn(Client),
    pub transport_stop: unsafe extern "C" fn(Client),
    pub transport_locate: unsafe extern "C" fn(Client, u32) -> c_int,
}

impl Calls {
    /// From the library, if it is installed.
    pub fn load() -> Result<Self> {
        let lib = library()?;
        unsafe {
            Ok(Self {
                client_open: sym(lib, "jack_client_open")?,
                client_close: sym(lib, "jack_client_close")?,
                set_process: sym(lib, "jack_set_process_callback")?,
                set_buffer_size: sym(lib, "jack_set_buffer_size_callback")?,
                set_sample_rate: sym(lib, "jack_set_sample_rate_callback")?,
                set_xrun: sym(lib, "jack_set_xrun_callback")?,
                on_shutdown: sym(lib, "jack_on_shutdown")?,
                port_register: sym(lib, "jack_port_register")?,
                port_get_buffer: sym(lib, "jack_port_get_buffer")?,
                port_name: sym(lib, "jack_port_name")?,
                port_latency: sym(lib, "jack_port_get_latency_range")?,
                recompute: sym(lib, "jack_recompute_total_latencies").ok(),
                activate: sym(lib, "jack_activate")?,
                deactivate: sym(lib, "jack_deactivate")?,
                sample_rate: sym(lib, "jack_get_sample_rate")?,
                buffer_size: sym(lib, "jack_get_buffer_size")?,
                get_ports: sym(lib, "jack_get_ports")?,
                connect: sym(lib, "jack_connect")?,
                free: sym(lib, "jack_free")?,
                transport_query: sym(lib, "jack_transport_query")?,
                transport_frame: sym(lib, "jack_get_current_transport_frame")?,
                transport_start: sym(lib, "jack_transport_start")?,
                transport_stop: sym(lib, "jack_transport_stop")?,
                transport_locate: sym(lib, "jack_transport_locate")?,
            })
        }
    }
}

/// What the server tells, for whoever looks now and then.
#[derive(Default)]
pub struct News {
    /// The server has thrown the client out, or has ended.
    pub gone: AtomicBool,
    pub xruns: AtomicU64,
    pub buffer: AtomicU32,
    pub rate: AtomicU32,
}

/// Works on one block of the server. Nothing in it may wait or allocate.
pub trait Work: Send {
    /// Interleaved frames of every output, to be filled, and of every input.
    fn work(&mut self, out: &mut [f32], heard: &[f32]);
}

struct Shared<W> {
    calls: Calls,
    outs: Vec<Port>,
    ins: Vec<Port>,
    work: W,
    /// Room for `CHUNK` frames of every channel.
    played: Vec<f32>,
    heard: Vec<f32>,
}
/// Frames that are worked on at a time. A server may ask for any number.
const CHUNK: usize = 8192;

extern "C" fn process<W: Work>(frames: u32, arg: *mut c_void) -> c_int {
    // SAFETY: the server calls this between `activate` and `deactivate`, never
    // twice at once, and `Duplex` keeps what it points to for as long.
    let s = unsafe { &mut *(arg as *mut Shared<W>) };
    let total = frames as usize;
    let get = |p: Port| unsafe { (s.calls.port_get_buffer)(p, frames) as *mut f32 };
    let (outs, ins) = (s.outs.len(), s.ins.len());
    let mut at = 0;
    while at < total {
        let n = CHUNK.min(total - at);
        for (c, port) in s.ins.iter().enumerate() {
            let from = get(*port);
            for i in 0..n {
                // SAFETY: the buffer of a port has `frames` samples.
                s.heard[i * ins + c] = if from.is_null() { 0. } else { unsafe { *from.add(at + i) } };
            }
        }
        s.work.work(&mut s.played[..n * outs], &s.heard[..n * ins]);
        for (c, port) in s.outs.iter().enumerate() {
            let to = get(*port);
            if !to.is_null() {
                for i in 0..n {
                    unsafe { *to.add(at + i) = s.played[i * outs + c] };
                }
            }
        }
        at += n;
    }
    0
}
extern "C" fn on_buffer(frames: u32, arg: *mut c_void) -> c_int {
    // SAFETY: `Duplex` keeps the news until the client is closed.
    unsafe { &*(arg as *const News) }.buffer.store(frames, Relaxed);
    0
}
extern "C" fn on_rate(rate: u32, arg: *mut c_void) -> c_int {
    unsafe { &*(arg as *const News) }.rate.store(rate, Relaxed);
    0
}
extern "C" fn on_xrun(arg: *mut c_void) -> c_int {
    unsafe { &*(arg as *const News) }.xruns.fetch_add(1, Relaxed);
    0
}
extern "C" fn on_shutdown(arg: *mut c_void) {
    unsafe { &*(arg as *const News) }.gone.store(true, Relaxed);
}

/// A client with its ports, connected and running.
pub struct Duplex<W: Work> {
    client: Client,
    shared: *mut Shared<W>,
    pub news: Arc<News>,
    pub rate: u32,
    pub buffer: u32,
}
// SAFETY: the library's client functions may be called from any one thread, and
// `W` can be sent along.
unsafe impl<W: Work> Send for Duplex<W> {}

/// A connection that is not running yet, to ask what the server is like.
pub struct Visit {
    calls: Calls,
    client: Client,
    pub rate: u32,
    pub buffer: u32,
}
impl Drop for Visit {
    fn drop(&mut self) {
        if !self.client.is_null() {
            unsafe { (self.calls.client_close)(self.client) };
        }
    }
}
impl Visit {
    pub fn new(calls: Calls, name: &str) -> Result<Self> {
        let cname = CString::new(name).unwrap_or_default();
        let mut status: c_int = 0;
        let client = unsafe { (calls.client_open)(cname.as_ptr(), NO_START_SERVER, &mut status) };
        if client.is_null() {
            bail!("no JACK server is running (status 0x{status:x})");
        }
        let (rate, buffer) = unsafe { ((calls.sample_rate)(client), (calls.buffer_size)(client)) };
        Ok(Self { calls, client, rate, buffer })
    }
    /// Ports of the sound cards behind the server: those that play, and those
    /// that record.
    pub fn cards(&self) -> (Vec<String>, Vec<String>) {
        let list = |flags| self.ports(flags | PORT_IS_PHYSICAL);
        (list(PORT_IS_INPUT), list(PORT_IS_OUTPUT))
    }
    fn ports(&self, flags: c_ulong) -> Vec<String> {
        let mut out = vec![];
        unsafe {
            let list = (self.calls.get_ports)(self.client, std::ptr::null(), AUDIO.as_ptr(), flags);
            if list.is_null() {
                return out;
            }
            let mut i = 0;
            while !(*list.add(i)).is_null() {
                out.push(CStr::from_ptr(*list.add(i)).to_string_lossy().into_owned());
                i += 1;
            }
            (self.calls.free)(list as *mut c_void);
        }
        out
    }
    /// Register a port for each name, start to work, and connect the ports to
    /// those of the sound card one after the other.
    pub fn run<W: Work>(mut self, outs: &[String], ins: &[String], work: W) -> Result<Duplex<W>> {
        let (calls, client) = (self.calls, self.client);
        let register = |names: &[String], flags| -> Result<Vec<Port>> {
            let mut all = vec![];
            for name in names {
                let cname = CString::new(name.as_str()).unwrap_or_default();
                let port = unsafe { (calls.port_register)(client, cname.as_ptr(), AUDIO.as_ptr(), flags, 0) };
                if port.is_null() {
                    bail!("the JACK server refuses the port {name}");
                }
                all.push(port);
            }
            Ok(all)
        };
        let news = Arc::new(News::default());
        news.buffer.store(self.buffer, Relaxed);
        news.rate.store(self.rate, Relaxed);
        let shared = Box::new(Shared {
            calls,
            outs: register(outs, PORT_IS_OUTPUT)?,
            ins: register(ins, PORT_IS_INPUT)?,
            work,
            played: vec![0.; CHUNK * outs.len()],
            heard: vec![0.; CHUNK * ins.len()],
        });
        let to_card: Vec<_> = shared.outs.iter().copied().zip(self.cards().0).collect();
        let from_card: Vec<_> = shared.ins.iter().copied().zip(self.cards().1).collect();
        let shared = Box::into_raw(shared);
        let told = Arc::as_ptr(&news) as *mut c_void;
        let good = unsafe {
            (calls.set_buffer_size)(client, on_buffer, told);
            (calls.set_sample_rate)(client, on_rate, told);
            (calls.set_xrun)(client, on_xrun, told);
            (calls.on_shutdown)(client, on_shutdown, told);
            (calls.set_process)(client, process::<W>, shared as *mut c_void) == 0 && (calls.activate)(client) == 0
        };
        // Closed by the new owner from here on.
        self.client = std::ptr::null_mut();
        let done = Duplex { client, shared, news, rate: self.rate, buffer: self.buffer };
        if !good {
            bail!("the JACK server does not start the program's client");
        }
        for (mine, other) in to_card {
            done.join(mine, &other, true);
        }
        for (mine, other) in from_card {
            done.join(mine, &other, false);
        }
        Ok(done)
    }
}
impl<W: Work> Duplex<W> {
    fn calls(&self) -> Calls {
        // SAFETY: never changed after it was made.
        unsafe { (*self.shared).calls }
    }
    fn join(&self, mine: Port, other: &str, out: bool) -> bool {
        let Ok(other) = CString::new(other) else { return false };
        let calls = self.calls();
        unsafe {
            let mine = (calls.port_name)(mine);
            if mine.is_null() {
                return false;
            }
            let (from, to) = if out { (mine, other.as_ptr()) } else { (other.as_ptr(), mine) };
            (calls.connect)(self.client, from, to) == 0
        }
    }
    /// Frames between a block and the connector of the sound card, for what is
    /// played and for what is recorded: the longest of any port.
    pub fn latency(&self) -> (u32, u32) {
        if self.news.gone.load(Relaxed) {
            return (0, 0);
        }
        let calls = self.calls();
        let most = |ports: &[Port], mode| {
            let of = |p: &Port| {
                let mut r = Range::default();
                unsafe { (calls.port_latency)(*p, mode, &mut r) };
                r.max
            };
            ports.iter().map(of).max().unwrap_or(0)
        };
        // SAFETY: the lists of ports are never changed after they were made.
        let (outs, ins) = unsafe { (&(*self.shared).outs, &(*self.shared).ins) };
        (most(outs, PLAYBACK), most(ins, CAPTURE))
    }
    /// Ask the server to work the latencies out again. After a change of the
    /// buffer it goes on telling the old ones until someone does. They are there
    /// a moment later.
    pub fn remeasure(&self) {
        if let (Some(recompute), false) = (self.calls().recompute, self.news.gone.load(Relaxed)) {
            unsafe { recompute(self.client) };
        }
    }
    /// Whether the server's transport rolls, and the frame it is at.
    pub fn transport(&self) -> (bool, u32) {
        if self.news.gone.load(Relaxed) {
            return (false, 0);
        }
        let calls = self.calls();
        unsafe {
            let state = (calls.transport_query)(self.client, std::ptr::null_mut());
            (state == ROLLING || state == STARTING, (calls.transport_frame)(self.client))
        }
    }
    pub fn roll(&self, on: bool) {
        if !self.news.gone.load(Relaxed) {
            let calls = self.calls();
            unsafe {
                match on {
                    true => (calls.transport_start)(self.client),
                    false => (calls.transport_stop)(self.client),
                }
            }
        }
    }
    pub fn locate(&self, frame: u32) {
        if !self.news.gone.load(Relaxed) {
            unsafe { (self.calls().transport_locate)(self.client, frame) };
        }
    }
}
impl<W: Work> Drop for Duplex<W> {
    fn drop(&mut self) {
        let calls = self.calls();
        unsafe {
            // A server that is gone answers nothing, but the client's memory
            // still has to be given back.
            if !self.news.gone.load(Relaxed) {
                (calls.deactivate)(self.client);
            }
            (calls.client_close)(self.client);
            // No callback comes after the client is closed.
            drop(Box::from_raw(self.shared));
        }
    }
}

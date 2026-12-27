// SPDX-License-Identifier: GPL-3.0-or-later
//! Minimal JACK client loaded at run time with dlopen, so the binary builds
//! and runs without JACK development files. Audio moves through a lock-free
//! single-producer/single-consumer ring between the mixer and the process
//! callback; the callback never allocates or blocks.

use crate::bail;
use crate::util::{stop_requested, Result};
use std::cell::UnsafeCell;
use std::ffi::{c_char, c_int, c_ulong, c_void, CStr, CString};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

extern "C" {
    fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

const RTLD_NOW: c_int = 2;
const JACK_NO_START_SERVER: c_int = 1;
const PORT_IS_INPUT: c_ulong = 1;
const PORT_IS_OUTPUT: c_ulong = 2;
const PORT_IS_PHYSICAL: c_ulong = 4;
const AUDIO_TYPE: &[u8] = b"32 bit float mono audio\0";

type ProcessCb = extern "C" fn(u32, *mut c_void) -> c_int;
type MessageCb = extern "C" fn(*const c_char);

static LAST_ERROR: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

/// libjack prints diagnostics on stderr by default; keep the last one for
/// our own error message instead.
extern "C" fn on_jack_error(msg: *const c_char) {
    if msg.is_null() {
        return;
    }
    let text = unsafe { CStr::from_ptr(msg) }.to_string_lossy().into_owned();
    if text.starts_with("JackShm") {
        return;
    }
    if let Ok(mut last) = LAST_ERROR.try_lock() {
        *last = text;
    }
}

extern "C" fn on_jack_info(_: *const c_char) {}

#[allow(clippy::type_complexity)]
struct Api {
    client_open: unsafe extern "C" fn(*const c_char, c_int, *mut c_int, ...) -> *mut c_void,
    client_close: unsafe extern "C" fn(*mut c_void) -> c_int,
    set_process_callback: unsafe extern "C" fn(*mut c_void, ProcessCb, *mut c_void) -> c_int,
    port_register: unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char, c_ulong, c_ulong) -> *mut c_void,
    port_get_buffer: unsafe extern "C" fn(*mut c_void, u32) -> *mut c_void,
    port_name: unsafe extern "C" fn(*mut c_void) -> *const c_char,
    activate: unsafe extern "C" fn(*mut c_void) -> c_int,
    deactivate: unsafe extern "C" fn(*mut c_void) -> c_int,
    get_sample_rate: unsafe extern "C" fn(*mut c_void) -> u32,
    get_buffer_size: unsafe extern "C" fn(*mut c_void) -> u32,
    get_ports: unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char, c_ulong) -> *mut *const c_char,
    connect: unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char) -> c_int,
    free: unsafe extern "C" fn(*mut c_void),
}

pub(crate) unsafe fn sym<T>(lib: *mut c_void, name: &str) -> Result<T> {
    let c = CString::new(name).unwrap();
    let p = dlsym(lib, c.as_ptr());
    if p.is_null() {
        bail!("libjack is missing symbol {name}");
    }
    Ok(std::mem::transmute_copy(&p))
}

/// The client library, if it is installed. It stays loaded.
pub(crate) fn library() -> Result<*mut c_void> {
    first_of(&["libjack.so.0\0", "libjack.so\0"])
}
pub(crate) fn first_of(names: &[&str]) -> Result<*mut c_void> {
    unsafe {
        let mut lib = std::ptr::null_mut();
        for name in names {
            lib = dlopen(name.as_ptr() as *const c_char, RTLD_NOW);
            if !lib.is_null() {
                break;
            }
        }
        if lib.is_null() {
            bail!("JACK client library (libjack.so.0) is not installed");
        }
        if let Ok(f) = sym::<unsafe extern "C" fn(MessageCb)>(lib, "jack_set_error_function") {
            f(on_jack_error);
        }
        if let Ok(f) = sym::<unsafe extern "C" fn(MessageCb)>(lib, "jack_set_info_function") {
            f(on_jack_info);
        }
        Ok(lib)
    }
}

fn api() -> Result<Api> {
    let lib = library()?;
    unsafe {
        Ok(Api {
            client_open: sym(lib, "jack_client_open")?,
            client_close: sym(lib, "jack_client_close")?,
            set_process_callback: sym(lib, "jack_set_process_callback")?,
            port_register: sym(lib, "jack_port_register")?,
            port_get_buffer: sym(lib, "jack_port_get_buffer")?,
            port_name: sym(lib, "jack_port_name")?,
            activate: sym(lib, "jack_activate")?,
            deactivate: sym(lib, "jack_deactivate")?,
            get_sample_rate: sym(lib, "jack_get_sample_rate")?,
            get_buffer_size: sym(lib, "jack_get_buffer_size")?,
            get_ports: sym(lib, "jack_get_ports")?,
            connect: sym(lib, "jack_connect")?,
            free: sym(lib, "jack_free")?,
        })
    }
}

struct Ring {
    data: UnsafeCell<Vec<f32>>,
    read: AtomicU64,
    write: AtomicU64,
}

unsafe impl Sync for Ring {}

struct Shared {
    api: Api,
    ports: Vec<*mut c_void>,
    ring: Ring,
    playback: bool,
    xruns: AtomicU64,
    started: AtomicBool,
}

unsafe impl Send for Shared {}
unsafe impl Sync for Shared {}

extern "C" fn process(nframes: u32, arg: *mut c_void) -> c_int {
    let s = unsafe { &*(arg as *const Shared) };
    let ch = s.ports.len();
    let data = unsafe { &mut *s.ring.data.get() };
    let cap = data.len() as u64;
    let n = nframes as usize;
    if s.playback {
        let r = s.ring.read.load(Ordering::Relaxed);
        let w = s.ring.write.load(Ordering::Acquire);
        let avail = ((w - r) / ch as u64) as usize;
        let take = avail.min(n);
        if take < n && s.started.load(Ordering::Relaxed) {
            s.xruns.fetch_add(1, Ordering::Relaxed);
        }
        for (c, port) in s.ports.iter().enumerate() {
            let out = unsafe { std::slice::from_raw_parts_mut((s.api.port_get_buffer)(*port, nframes) as *mut f32, n) };
            for (i, o) in out.iter_mut().enumerate() {
                *o = if i < take { data[((r + (i * ch + c) as u64) % cap) as usize] } else { 0.0 };
            }
        }
        if take > 0 {
            s.started.store(true, Ordering::Relaxed);
        }
        s.ring.read.store(r + (take * ch) as u64, Ordering::Release);
    } else {
        let r = s.ring.read.load(Ordering::Acquire);
        let w = s.ring.write.load(Ordering::Relaxed);
        let space = ((cap - (w - r)) / ch as u64) as usize;
        let put = space.min(n);
        if put < n {
            s.xruns.fetch_add(1, Ordering::Relaxed);
        }
        for (c, port) in s.ports.iter().enumerate() {
            let inp = unsafe { std::slice::from_raw_parts((s.api.port_get_buffer)(*port, nframes) as *const f32, n) };
            for (i, v) in inp.iter().enumerate().take(put) {
                data[((w + (i * ch + c) as u64) % cap) as usize] = *v;
            }
        }
        s.ring.write.store(w + (put * ch) as u64, Ordering::Release);
    }
    0
}

pub struct JackClient {
    client: *mut c_void,
    shared: Arc<Shared>,
    pub rate: u32,
    pub buffer: u32,
    pub connected: Vec<String>,
}

fn open_client(api: &Api, name: &str) -> Result<*mut c_void> {
    let cname = CString::new(name).unwrap();
    let mut status: c_int = 0;
    let client = unsafe { (api.client_open)(cname.as_ptr(), JACK_NO_START_SERVER, &mut status) };
    if client.is_null() {
        let last = LAST_ERROR.lock().map(|l| l.clone()).unwrap_or_default();
        bail!("cannot connect to a JACK server (status 0x{status:x}{}{last}); is jackd or pipewire-jack running?", if last.is_empty() { "" } else { ": " });
    }
    Ok(client)
}

fn port_list(api: &Api, client: *mut c_void, pattern: Option<&str>, flags: c_ulong) -> Vec<String> {
    let pat = pattern.map(|p| CString::new(p).unwrap_or_default());
    let list = unsafe { (api.get_ports)(client, pat.as_ref().map(|p| p.as_ptr()).unwrap_or(std::ptr::null()), AUDIO_TYPE.as_ptr() as *const c_char, flags) };
    let mut out = Vec::new();
    if list.is_null() {
        return out;
    }
    unsafe {
        let mut i = 0;
        while !(*list.add(i)).is_null() {
            out.push(CStr::from_ptr(*list.add(i)).to_string_lossy().into_owned());
            i += 1;
        }
        (api.free)(list as *mut c_void);
    }
    out
}

/// (playback ports, capture ports) offered by the running JACK server.
pub fn list_ports() -> Result<(Vec<String>, Vec<String>, u32, u32)> {
    let api = api()?;
    let client = open_client(&api, "trackcraft-list")?;
    let sinks = port_list(&api, client, None, PORT_IS_INPUT);
    let sources = port_list(&api, client, None, PORT_IS_OUTPUT);
    let (rate, buf) = unsafe { ((api.get_sample_rate)(client), (api.get_buffer_size)(client)) };
    unsafe { (api.client_close)(client) };
    Ok((sinks, sources, rate, buf))
}

impl JackClient {
    /// Register `channels` ports and connect them to physical ports, or to the
    /// ports matching the `target` regular expression.
    pub fn open(playback: bool, channels: usize, target: Option<&str>, ring_frames: usize) -> Result<JackClient> {
        let api = api()?;
        let client = open_client(&api, "trackcraft")?;
        let mut ports = Vec::new();
        for c in 0..channels {
            let name = CString::new(format!("{}_{}", if playback { "out" } else { "in" }, c + 1)).unwrap();
            let flags = if playback { PORT_IS_OUTPUT } else { PORT_IS_INPUT };
            let port = unsafe { (api.port_register)(client, name.as_ptr(), AUDIO_TYPE.as_ptr() as *const c_char, flags, 0) };
            if port.is_null() {
                unsafe { (api.client_close)(client) };
                bail!("cannot register JACK port");
            }
            ports.push(port);
        }
        let (rate, buffer) = unsafe { ((api.get_sample_rate)(client), (api.get_buffer_size)(client)) };
        let cap = (ring_frames.max(buffer as usize * 4)) * channels;
        let shared = Arc::new(Shared {
            api,
            ports,
            ring: Ring { data: UnsafeCell::new(vec![0.0; cap]), read: AtomicU64::new(0), write: AtomicU64::new(0) },
            playback,
            xruns: AtomicU64::new(0),
            started: AtomicBool::new(false),
        });
        let s = &shared;
        unsafe {
            (s.api.set_process_callback)(client, process, Arc::as_ptr(s) as *mut c_void);
            if (s.api.activate)(client) != 0 {
                (s.api.client_close)(client);
                bail!("cannot activate JACK client");
            }
        }
        let flags = PORT_IS_PHYSICAL | if playback { PORT_IS_INPUT } else { PORT_IS_OUTPUT };
        let targets = match target {
            Some(t) => port_list(&s.api, client, Some(t), if playback { PORT_IS_INPUT } else { PORT_IS_OUTPUT }),
            None => port_list(&s.api, client, None, flags),
        };
        let mut connected = Vec::new();
        for (c, port) in s.ports.iter().enumerate() {
            let Some(other) = targets.get(c).or_else(|| targets.last()) else { break };
            let mine = unsafe { CStr::from_ptr((s.api.port_name)(*port)).to_owned() };
            let other_c = CString::new(other.as_str()).unwrap();
            let rc = unsafe {
                if playback {
                    (s.api.connect)(client, mine.as_ptr(), other_c.as_ptr())
                } else {
                    (s.api.connect)(client, other_c.as_ptr(), mine.as_ptr())
                }
            };
            if rc == 0 {
                connected.push(other.clone());
            }
        }
        Ok(JackClient { client, shared, rate, buffer, connected })
    }

    /// Queue interleaved audio for playback, waiting for space.
    pub fn write(&self, mut x: &[f32]) -> Result<()> {
        let s = &self.shared;
        let data = unsafe { &mut *s.ring.data.get() };
        let cap = data.len() as u64;
        let ch = s.ports.len();
        while !x.is_empty() {
            if stop_requested() {
                bail!("interrupted");
            }
            let r = s.ring.read.load(Ordering::Acquire);
            let w = s.ring.write.load(Ordering::Relaxed);
            let space = ((cap - (w - r)) as usize / ch) * ch;
            if space == 0 {
                std::thread::sleep(std::time::Duration::from_millis(2));
                continue;
            }
            let n = space.min(x.len());
            for (i, v) in x[..n].iter().enumerate() {
                data[((w + i as u64) % cap) as usize] = *v;
            }
            s.ring.write.store(w + n as u64, Ordering::Release);
            x = &x[n..];
        }
        Ok(())
    }

    /// Take captured interleaved audio, waiting until `out` is full.
    pub fn read(&self, out: &mut [f32]) -> Result<()> {
        let s = &self.shared;
        let data = unsafe { &*s.ring.data.get() };
        let cap = data.len() as u64;
        let mut done = 0;
        while done < out.len() {
            if stop_requested() {
                bail!("interrupted");
            }
            let w = s.ring.write.load(Ordering::Acquire);
            let r = s.ring.read.load(Ordering::Relaxed);
            let avail = (w - r) as usize;
            if avail == 0 {
                std::thread::sleep(std::time::Duration::from_millis(2));
                continue;
            }
            let n = avail.min(out.len() - done);
            for i in 0..n {
                out[done + i] = data[((r + i as u64) % cap) as usize];
            }
            s.ring.read.store(r + n as u64, Ordering::Release);
            done += n;
        }
        Ok(())
    }

    pub fn drain(&self) {
        let s = &self.shared;
        while s.ring.read.load(Ordering::Acquire) < s.ring.write.load(Ordering::Acquire) && !stop_requested() {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        std::thread::sleep(std::time::Duration::from_millis((self.buffer as u64 * 2000 / self.rate.max(1) as u64).max(10)));
    }

    pub fn xruns(&self) -> u64 {
        self.shared.xruns.load(Ordering::Relaxed)
    }
}

impl Drop for JackClient {
    fn drop(&mut self) {
        unsafe {
            (self.shared.api.deactivate)(self.client);
            (self.shared.api.client_close)(self.client);
        }
    }
}

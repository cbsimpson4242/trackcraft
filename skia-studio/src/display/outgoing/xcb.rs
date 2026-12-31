// SPDX-License-Identifier: GPL-3.0-or-later
//! The few functions of libxcb that are needed, which libX11 brings along.
//! Requests are written word by word as the X11 protocol has them. An error is
//! an answer here like any other, while Xlib would hand it to the one handler
//! that the whole program shares.
use sdl2::sys;
use std::{
    ffi::{c_char, c_int, c_uint, c_void, CStr, CString},
    os::fd::RawFd,
};

type Raw = *mut c_void;
#[repr(C)]
struct Part {
    base: *mut u8,
    len: usize,
}
#[repr(C)]
struct Kind {
    parts: usize,
    extension: Raw,
    code: u8,
    silent: u8,
}
const CHECKED: c_int = 1;

extern "C" {
    fn free(p: *mut c_void);
}
pub struct Xcb {
    raw: Raw,
    send: unsafe extern "C" fn(Raw, c_int, *mut Part, *const Kind) -> c_uint,
    reply: unsafe extern "C" fn(Raw, c_uint, *mut *mut u8) -> *mut u8,
    poll: unsafe extern "C" fn(Raw) -> *mut u8,
    queued: unsafe extern "C" fn(Raw) -> *mut u8,
    broken: unsafe extern "C" fn(Raw) -> c_int,
    flush: unsafe extern "C" fn(Raw) -> c_int,
    id: unsafe extern "C" fn(Raw) -> u32,
    end: unsafe extern "C" fn(Raw),
    pub fd: RawFd,
    /// What the server said about itself, and the screen in use.
    pub setup: Vec<u8>,
    pub screen: usize,
}
// SAFETY: a connection may be used from any thread, and one uses this one.
unsafe impl Send for Xcb {}

/// A request being written. The library fills in its length.
pub struct Ask(Vec<u8>);
impl Ask {
    /// `second` is the byte behind the code.
    pub fn new(code: u8, second: u8) -> Self {
        Self(vec![code, second, 0, 0])
    }
    pub fn word(mut self, n: u32) -> Self {
        self.0.extend(n.to_ne_bytes());
        self
    }
    pub fn words(self, all: &[u32]) -> Self {
        all.iter().fold(self, |a, n| a.word(*n))
    }
    pub fn half(mut self, n: u16) -> Self {
        self.0.extend(n.to_ne_bytes());
        self
    }
    pub fn bytes(mut self, all: &[u8]) -> Self {
        self.0.extend(all);
        self.0.resize(self.0.len().next_multiple_of(4), 0);
        self
    }
}
/// Halves and words of an answer or an event.
pub fn half(b: &[u8], at: usize) -> u16 {
    b.get(at..at + 2)
        .map_or(0, |b| u16::from_ne_bytes([b[0], b[1]]))
}
pub fn word(b: &[u8], at: usize) -> u32 {
    b.get(at..at + 4)
        .map_or(0, |b| u32::from_ne_bytes([b[0], b[1], b[2], b[3]]))
}

impl Xcb {
    pub fn open(name: Option<&str>) -> Option<Self> {
        let name = name.map(CString::new).transpose().ok()?;
        // SAFETY: the signatures follow the public headers of the library. It
        // stays loaded, as SDL uses it too.
        unsafe {
            let library = sys::SDL_LoadObject(c"libxcb.so.1".as_ptr());
            if library.is_null() {
                return None;
            }
            let find = |name: &CStr| {
                let f = sys::SDL_LoadFunction(library, name.as_ptr());
                (!f.is_null()).then_some(f)
            };
            use std::mem::transmute as to;
            type Open = unsafe extern "C" fn(*const c_char, *mut c_int) -> Raw;
            type One<T> = unsafe extern "C" fn(Raw) -> T;
            let open = to::<Raw, Open>(find(c"xcb_connect")?);
            let fd = to::<Raw, One<c_int>>(find(c"xcb_get_file_descriptor")?);
            let setup = to::<Raw, One<*const u8>>(find(c"xcb_get_setup")?);
            type Send = unsafe extern "C" fn(Raw, c_int, *mut Part, *const Kind) -> c_uint;
            type Reply = unsafe extern "C" fn(Raw, c_uint, *mut *mut u8) -> *mut u8;
            let send = to::<Raw, Send>(find(c"xcb_send_request")?);
            let reply = to::<Raw, Reply>(find(c"xcb_wait_for_reply")?);
            let poll = to::<Raw, One<*mut u8>>(find(c"xcb_poll_for_event")?);
            let queued = to::<Raw, One<*mut u8>>(find(c"xcb_poll_for_queued_event")?);
            let broken = to::<Raw, One<c_int>>(find(c"xcb_connection_has_error")?);
            let flush = to::<Raw, One<c_int>>(find(c"xcb_flush")?);
            let id = to::<Raw, One<u32>>(find(c"xcb_generate_id")?);
            let end = to::<Raw, One<()>>(find(c"xcb_disconnect")?);
            let mut screen = 0;
            let raw = open(
                name.as_ref().map_or(std::ptr::null(), |n| n.as_ptr()),
                &mut screen,
            );
            // Never null, but it may have failed.
            if broken(raw) != 0 {
                end(raw);
                return None;
            }
            let start = setup(raw);
            let len = 8 + usize::from(half(std::slice::from_raw_parts(start, 8), 6)) * 4;
            let setup = std::slice::from_raw_parts(start, len).to_vec();
            Some(Self {
                raw,
                send,
                reply,
                poll,
                queued,
                broken,
                flush,
                id,
                end,
                fd: fd(raw),
                setup,
                screen: screen.max(0) as usize,
            })
        }
    }
    pub fn id(&self) -> u32 {
        // SAFETY: the connection is open.
        unsafe { (self.id)(self.raw) }
    }
    pub fn flush(&self) {
        // SAFETY: the connection is open.
        unsafe { (self.flush)(self.raw) };
    }
    pub fn broken(&self) -> bool {
        // SAFETY: the connection is open.
        unsafe { (self.broken)(self.raw) != 0 }
    }
    fn put(&self, mut ask: Ask, silent: bool) -> c_uint {
        // The library writes into two entries in front of the first one.
        let empty = || Part {
            base: std::ptr::null_mut(),
            len: 0,
        };
        let mut parts = [empty(), empty(), empty()];
        parts[2] = Part {
            base: ask.0.as_mut_ptr(),
            len: ask.0.len(),
        };
        let kind = Kind {
            parts: 1,
            extension: std::ptr::null_mut(),
            code: ask.0[0],
            silent: silent.into(),
        };
        let flags = if silent { 0 } else { CHECKED };
        // SAFETY: the request is whole and outlives the call, which copies it
        // once it has written the length into it.
        unsafe { (self.send)(self.raw, flags, parts.as_mut_ptr().add(2), &kind) }
    }
    /// A request without an answer. What is wrong with it comes as an event.
    pub fn tell(&self, ask: Ask) {
        self.put(ask, true);
    }
    /// A request and its answer. `None` where the server says no.
    pub fn ask(&self, ask: Ask) -> Option<Vec<u8>> {
        let number = self.put(ask, false);
        let mut wrong = std::ptr::null_mut();
        // SAFETY: the answer is at least 32 bytes long, tells how much follows
        // and belongs to this program, as the error does.
        unsafe {
            let got = (self.reply)(self.raw, number, &mut wrong);
            if !wrong.is_null() {
                free(wrong.cast());
            }
            if got.is_null() {
                return None;
            }
            let more = word(std::slice::from_raw_parts(got, 32), 4) as usize * 4;
            let all = std::slice::from_raw_parts(got, 32 + more).to_vec();
            free(got.cast());
            Some(all)
        }
    }
    fn event(&self, get: unsafe extern "C" fn(Raw) -> *mut u8) -> Option<[u8; 32]> {
        // SAFETY: an event has at least 32 bytes and belongs to this program.
        unsafe {
            let e = get(self.raw);
            if e.is_null() {
                return None;
            }
            let all = *e.cast::<[u8; 32]>();
            free(e.cast());
            Some(all)
        }
    }
    pub fn next(&self) -> Option<[u8; 32]> {
        self.event(self.poll)
    }
    /// One that has been read already, together with an answer.
    pub fn read(&self) -> Option<[u8; 32]> {
        self.event(self.queued)
    }
}
impl Drop for Xcb {
    fn drop(&mut self) {
        // SAFETY: opened above, and closed once.
        unsafe { (self.end)(self.raw) };
    }
}

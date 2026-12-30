// SPDX-License-Identifier: GPL-3.0-or-later
//! The density that the desktop states on X11. It lies in a property of the
//! root window that every program can read, and that changes while programs
//! run. libX11 is there whenever SDL has opened a window with it.
use super::density;
use sdl2::sys;
use std::ffi::{c_char, c_int, c_long, c_uchar, c_ulong, c_void, CStr};

type Dpy = *mut c_void;
type Property = unsafe extern "C" fn(
    Dpy,
    c_ulong,
    c_ulong,
    c_long,
    c_long,
    c_int,
    c_ulong,
    *mut c_ulong,
    *mut c_int,
    *mut c_ulong,
    *mut c_ulong,
    *mut *mut c_uchar,
) -> c_int;
/// `RESOURCE_MANAGER` and `STRING`, which every server has under these numbers.
const RESOURCES: c_ulong = 23;
const STRING: c_ulong = 31;
const PROPERTY_CHANGES: c_long = 1 << 22;
const PROPERTY: c_int = 28;

pub struct Desk {
    display: Dpy,
    root: c_ulong,
    property: Property,
    free: unsafe extern "C" fn(*mut c_void) -> c_int,
    pending: unsafe extern "C" fn(Dpy) -> c_int,
    next: unsafe extern "C" fn(Dpy, *mut [c_long; 24]) -> c_int,
    close: unsafe extern "C" fn(Dpy) -> c_int,
    /// What it says now.
    pub stated: Option<f32>,
}
impl Desk {
    pub fn open() -> Option<Self> {
        // SAFETY: the signatures follow the public Xlib headers, and the
        // library stays loaded, as SDL uses it too.
        unsafe {
            let library = sys::SDL_LoadObject(c"libX11.so.6".as_ptr());
            if library.is_null() {
                return None;
            }
            let find = |name: &CStr| {
                let f = sys::SDL_LoadFunction(library, name.as_ptr());
                (!f.is_null()).then_some(f)
            };
            type Open = unsafe extern "C" fn(*const c_char) -> Dpy;
            type Root = unsafe extern "C" fn(Dpy) -> c_ulong;
            type Select = unsafe extern "C" fn(Dpy, c_ulong, c_long) -> c_int;
            type One = unsafe extern "C" fn(*mut c_void) -> c_int;
            type Next = unsafe extern "C" fn(Dpy, *mut [c_long; 24]) -> c_int;
            let open = std::mem::transmute::<*mut c_void, Open>(find(c"XOpenDisplay")?);
            let root = std::mem::transmute::<*mut c_void, Root>(find(c"XDefaultRootWindow")?);
            let select = std::mem::transmute::<*mut c_void, Select>(find(c"XSelectInput")?);
            let one = |name| Some(std::mem::transmute::<*mut c_void, One>(find(name)?));
            let property = find(c"XGetWindowProperty")?;
            let next = find(c"XNextEvent")?;
            let (free, pending, close) =
                (one(c"XFree")?, one(c"XPending")?, one(c"XCloseDisplay")?);
            let display = open(std::ptr::null());
            if display.is_null() {
                return None;
            }
            let mut desk = Self {
                display,
                root: root(display),
                property: std::mem::transmute::<*mut c_void, Property>(property),
                free,
                pending,
                next: std::mem::transmute::<*mut c_void, Next>(next),
                close,
                stated: None,
            };
            select(display, desk.root, PROPERTY_CHANGES);
            desk.stated = desk.read();
            Some(desk)
        }
    }
    fn read(&self) -> Option<f32> {
        let (mut kind, mut format, mut count, mut rest) = (0, 0, 0, 0);
        let mut data = std::ptr::null_mut();
        // SAFETY: the display is open. Text comes with a zero behind it, and
        // its length besides.
        unsafe {
            let code = (self.property)(
                self.display,
                self.root,
                RESOURCES,
                0,
                1 << 18,
                0,
                STRING,
                &mut kind,
                &mut format,
                &mut count,
                &mut rest,
                &mut data,
            );
            if data.is_null() {
                return None;
            }
            let text = match code == 0 && format == 8 {
                true => std::slice::from_raw_parts(data, count as usize).to_vec(),
                false => vec![],
            };
            (self.free)(data.cast());
            density::stated(&String::from_utf8_lossy(&text))
        }
    }
    /// True if the desktop says something else than before.
    pub fn news(&mut self) -> bool {
        let mut again = false;
        // SAFETY: an event is at most as large as Xlib reserves for any.
        unsafe {
            while (self.pending)(self.display) > 0 {
                let mut event = [0; 24];
                (self.next)(self.display, &mut event);
                again |= event[0] as c_int == PROPERTY;
            }
        }
        if !again {
            return false;
        }
        let now = self.read();
        std::mem::replace(&mut self.stated, now) != now
    }
}
impl Drop for Desk {
    fn drop(&mut self) {
        // SAFETY: opened above, and closed once.
        unsafe { (self.close)(self.display) };
    }
}

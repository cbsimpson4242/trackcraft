// SPDX-License-Identifier: GPL-3.0-or-later
//! The few functions of libwayland-client that are needed. SDL has loaded the
//! library whenever a window is on Wayland. Every event comes through one
//! function, which turns it into a value of `Heard`.
use sdl2::sys;
use std::{
    cell::RefCell,
    ffi::{c_char, c_int, c_void, CStr, CString},
    os::fd::{FromRawFd, OwnedFd, RawFd},
};

pub type Raw = *mut c_void;
/// An object of the protocol on this side.
pub type Proxy = Raw;

#[repr(C)]
#[derive(Clone, Copy)]
pub union Arg {
    pub i: i32,
    pub u: u32,
    pub s: *const c_char,
    pub o: Raw,
}
pub const NEW: Arg = Arg {
    o: std::ptr::null_mut(),
};
pub fn int(i: i32) -> Arg {
    // The other bytes are never read, but always written.
    let mut a = NEW;
    a.i = i;
    a
}
pub fn uint(u: u32) -> Arg {
    let mut a = NEW;
    a.u = u;
    a
}
pub fn object(o: Raw) -> Arg {
    Arg { o }
}

/// What an object is, to tell its events apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Registry,
    Seat,
    Pointer,
    Keyboard,
    Source,
    Device,
}
#[derive(Debug)]
pub enum Heard {
    Global(u32, String, u32),
    Abilities(u32),
    /// The pointer came over a window, or left it.
    Pointer(bool),
    Button {
        serial: u32,
        button: u32,
        down: bool,
    },
    /// Keys come here now.
    Focus(u32),
    Key {
        serial: u32,
        key: u32,
        down: bool,
    },
    /// What is below takes one of the types.
    Target(usize, bool),
    Send(usize, String, OwnedFd),
    Ended(usize),
    Dropped(usize),
    Finished(usize),
    Action(usize, u32),
    Offer(usize),
    /// Over a surface of this program, at a place in points.
    Enter {
        serial: u32,
        surface: u64,
        at: (f32, f32),
        offer: usize,
    },
    Leave,
    Motion(f32, f32),
    Drop,
}
type Ear = RefCell<Vec<Heard>>;
/// What the library gives back with every event.
struct Slot {
    ear: *const Ear,
    kind: Kind,
}
type Dispatch = unsafe extern "C" fn(*const c_void, Raw, u32, *const c_void, *const Arg) -> c_int;

macro_rules! library {
    ($($name:ident: fn($($arg:ty),*) $(-> $out:ty)?;)* | $($global:ident)*) => {
        #[allow(non_snake_case)]
        struct Library {
            $($name: unsafe extern "C" fn($($arg),*) $(-> $out)?,)*
            $($global: Raw,)*
        }
        impl Library {
            /// SAFETY: the signatures follow the public headers of the library.
            unsafe fn load() -> Option<Self> {
                let library = sys::SDL_LoadObject(c"libwayland-client.so.0".as_ptr());
                if library.is_null() {
                    return None;
                }
                let find = |name: &CStr| {
                    let f = sys::SDL_LoadFunction(library, name.as_ptr());
                    (!f.is_null()).then_some(f)
                };
                Some(Self {
                    $($name: std::mem::transmute::<
                        Raw, unsafe extern "C" fn($($arg),*) $(-> $out)?
                    >(find(CString::new(stringify!($name)).ok()?.as_c_str())?),)*
                    $($global: find(CString::new(stringify!($global)).ok()?.as_c_str())?,)*
                })
            }
        }
    };
}
library! {
    wl_display_create_queue: fn(Raw) -> Raw;
    wl_event_queue_destroy: fn(Raw);
    wl_proxy_create_wrapper: fn(Raw) -> Raw;
    wl_proxy_wrapper_destroy: fn(Raw);
    wl_proxy_set_queue: fn(Raw, Raw);
    wl_proxy_marshal_array_constructor_versioned: fn(Raw, u32, *mut Arg, Raw, u32) -> Raw;
    wl_proxy_marshal_array: fn(Raw, u32, *mut Arg);
    wl_proxy_add_dispatcher: fn(Raw, Dispatch, *const c_void, Raw) -> c_int;
    wl_proxy_destroy: fn(Raw);
    wl_display_roundtrip_queue: fn(Raw, Raw) -> c_int;
    wl_display_prepare_read_queue: fn(Raw, Raw) -> c_int;
    wl_display_cancel_read: fn(Raw);
    wl_display_read_events: fn(Raw) -> c_int;
    wl_display_dispatch_queue_pending: fn(Raw, Raw) -> c_int;
    wl_display_flush: fn(Raw) -> c_int;
    wl_display_get_fd: fn(Raw) -> c_int;
    wl_display_get_error: fn(Raw) -> c_int;
    |
    wl_registry_interface wl_compositor_interface wl_shm_interface wl_shm_pool_interface
    wl_buffer_interface wl_surface_interface wl_seat_interface wl_pointer_interface
    wl_keyboard_interface wl_data_device_manager_interface wl_data_source_interface
    wl_data_device_interface
}
/// The kinds of objects that can be made.
#[derive(Clone, Copy, Debug)]
pub enum Face {
    Registry,
    Compositor,
    Shm,
    Pool,
    Buffer,
    Surface,
    Seat,
    Pointer,
    Keyboard,
    Manager,
    Source,
    Device,
}

/// The connection of SDL, with a queue of events of its own.
pub struct Wire {
    library: Library,
    display: Raw,
    queue: Raw,
    ear: Box<Ear>,
    slots: Box<[Slot; 6]>,
    pub fd: RawFd,
}
// SAFETY: the library may be used from any thread. The queue and what it fills
// are only touched by the thread that has this.
unsafe impl Send for Wire {}
impl Wire {
    /// # Safety
    /// `display` is an open `wl_display` that outlives this.
    pub unsafe fn open(display: Raw) -> Option<Self> {
        let library = Library::load()?;
        let queue = (library.wl_display_create_queue)(display);
        if queue.is_null() {
            return None;
        }
        let fd = (library.wl_display_get_fd)(display);
        let ear: Box<Ear> = Box::default();
        use Kind::*;
        let slots = [Registry, Seat, Pointer, Keyboard, Source, Device];
        let slots = Box::new(slots.map(|kind| Slot { ear: &*ear, kind }));
        Some(Self {
            library,
            display,
            queue,
            ear,
            slots,
            fd,
        })
    }
    fn face(&self, face: Face) -> Raw {
        let l = &self.library;
        match face {
            Face::Registry => l.wl_registry_interface,
            Face::Compositor => l.wl_compositor_interface,
            Face::Shm => l.wl_shm_interface,
            Face::Pool => l.wl_shm_pool_interface,
            Face::Buffer => l.wl_buffer_interface,
            Face::Surface => l.wl_surface_interface,
            Face::Seat => l.wl_seat_interface,
            Face::Pointer => l.wl_pointer_interface,
            Face::Keyboard => l.wl_keyboard_interface,
            Face::Manager => l.wl_data_device_manager_interface,
            Face::Source => l.wl_data_source_interface,
            Face::Device => l.wl_data_device_interface,
        }
    }
    pub fn registry(&self) -> Option<Proxy> {
        let l = &self.library;
        // SAFETY: the display is open. The wrapper puts what comes of the
        // request into the queue of this, and is not needed after it.
        unsafe {
            let wrapped = (l.wl_proxy_create_wrapper)(self.display);
            if wrapped.is_null() {
                return None;
            }
            (l.wl_proxy_set_queue)(wrapped, self.queue);
            let made = self.make(wrapped, 1, &mut [NEW], Face::Registry, 1);
            (l.wl_proxy_wrapper_destroy)(wrapped);
            made
        }
    }
    /// A request that makes an object.
    ///
    /// # Safety
    /// `from` is alive, and `args` are what request `code` takes.
    pub unsafe fn make(
        &self,
        from: Proxy,
        code: u32,
        args: &mut [Arg],
        face: Face,
        version: u32,
    ) -> Option<Proxy> {
        let make = self.library.wl_proxy_marshal_array_constructor_versioned;
        let made = make(from, code, args.as_mut_ptr(), self.face(face), version);
        (!made.is_null()).then_some(made)
    }
    /// One of the globals.
    ///
    /// # Safety
    /// `registry` is alive and has announced `name` with at least `version`.
    pub unsafe fn bind(
        &self,
        registry: Proxy,
        name: u32,
        face: Face,
        version: u32,
    ) -> Option<Proxy> {
        // The first word of the description is the name of the interface.
        let kind = Arg {
            s: *self.face(face).cast::<*const c_char>(),
        };
        let mut args = [uint(name), kind, uint(version), NEW];
        self.make(registry, 0, &mut args, face, version)
    }
    /// A request that makes nothing.
    ///
    /// # Safety
    /// As for `make`.
    pub unsafe fn tell(&self, to: Proxy, code: u32, args: &mut [Arg]) {
        (self.library.wl_proxy_marshal_array)(to, code, args.as_mut_ptr());
    }
    /// Hear the events of an object from now on.
    ///
    /// # Safety
    /// `of` is alive, of this kind, and has no listener.
    pub unsafe fn hear(&self, of: Proxy, kind: Kind) {
        let slot: *const Slot = &self.slots[kind as usize];
        (self.library.wl_proxy_add_dispatcher)(of, heard, slot.cast(), std::ptr::null_mut());
    }
    /// Forget an object. If the protocol has a request for that, it goes first.
    ///
    /// # Safety
    /// `of` is alive, and is not used afterwards.
    pub unsafe fn forget(&self, of: Proxy, code: Option<u32>) {
        if let Some(code) = code {
            self.tell(of, code, &mut [NEW]);
        }
        (self.library.wl_proxy_destroy)(of);
    }
    /// Wait until the compositor has seen everything so far.
    pub fn roundtrip(&self) -> bool {
        // SAFETY: display and queue are open.
        unsafe { (self.library.wl_display_roundtrip_queue)(self.display, self.queue) >= 0 }
    }
    pub fn flush(&self) {
        // SAFETY: the display is open.
        unsafe { (self.library.wl_display_flush)(self.display) };
    }
    /// Read what comes while `wait` waits. It says whether there is something.
    /// SDL reads on another thread, and the library keeps the two apart.
    pub fn read(&self, wait: impl FnOnce() -> bool) -> bool {
        let l = &self.library;
        // SAFETY: as the documentation of the library has it. Every read that
        // is begun is ended or given up.
        unsafe {
            while (l.wl_display_prepare_read_queue)(self.display, self.queue) != 0 {
                if (l.wl_display_dispatch_queue_pending)(self.display, self.queue) < 0 {
                    return false;
                }
            }
            (l.wl_display_flush)(self.display);
            // What was put into the queue by the other reader waits already.
            match self.ear.borrow().is_empty() && wait() {
                true => {
                    (l.wl_display_read_events)(self.display);
                }
                false => (l.wl_display_cancel_read)(self.display),
            }
            (l.wl_display_dispatch_queue_pending)(self.display, self.queue);
            (l.wl_display_get_error)(self.display) == 0
        }
    }
    pub fn take(&self) -> Vec<Heard> {
        std::mem::take(&mut self.ear.borrow_mut())
    }
}
impl Drop for Wire {
    fn drop(&mut self) {
        // SAFETY: whoever has this has forgotten every object first.
        unsafe { (self.library.wl_event_queue_destroy)(self.queue) };
    }
}

/// SAFETY: `a` is a text of the library, or none.
unsafe fn text(a: Arg) -> String {
    match a.s.is_null() {
        true => String::new(),
        false => CStr::from_ptr(a.s).to_string_lossy().into_owned(),
    }
}
/// SAFETY: called by the library, on the thread that reads the queue, with the
/// arguments that the protocol gives event `code` of `from`.
unsafe extern "C" fn heard(
    slot: *const c_void,
    from: Raw,
    code: u32,
    _: *const c_void,
    args: *const Arg,
) -> c_int {
    let slot = &*slot.cast::<Slot>();
    let a = |k: usize| *args.add(k);
    let place = |k: usize| a(k).i as f32 / 256.;
    let me = from as usize;
    let said = match (slot.kind, code) {
        (Kind::Registry, 0) => Heard::Global(a(0).u, text(a(1)), a(2).u),
        (Kind::Seat, 0) => Heard::Abilities(a(0).u),
        (Kind::Pointer, 0) => Heard::Pointer(true),
        (Kind::Pointer, 1) => Heard::Pointer(false),
        (Kind::Pointer, 3) => Heard::Button {
            serial: a(0).u,
            button: a(2).u,
            down: a(3).u != 0,
        },
        (Kind::Keyboard, 0) => {
            // The layout of the keys comes as a file, which is not needed.
            drop(OwnedFd::from_raw_fd(a(1).i));
            return 0;
        }
        (Kind::Keyboard, 1) => Heard::Focus(a(0).u),
        (Kind::Keyboard, 3) => Heard::Key {
            serial: a(0).u,
            key: a(2).u,
            down: a(3).u != 0,
        },
        (Kind::Source, 0) => Heard::Target(me, !a(0).s.is_null()),
        (Kind::Source, 1) => Heard::Send(me, text(a(0)), OwnedFd::from_raw_fd(a(1).i)),
        (Kind::Source, 2) => Heard::Ended(me),
        (Kind::Source, 3) => Heard::Dropped(me),
        (Kind::Source, 4) => Heard::Finished(me),
        (Kind::Source, 5) => Heard::Action(me, a(0).u),
        (Kind::Device, 0) => Heard::Offer(a(0).o as usize),
        (Kind::Device, 1) => Heard::Enter {
            serial: a(0).u,
            surface: a(1).o as u64,
            at: (place(2), place(3)),
            offer: a(4).o as usize,
        },
        (Kind::Device, 2) => Heard::Leave,
        (Kind::Device, 3) => Heard::Motion(place(1), place(2)),
        (Kind::Device, 4) => Heard::Drop,
        _ => return 0,
    };
    (*slot.ear).borrow_mut().push(said);
    0
}

/// The connection of SDL and the surface of a window. There are none on X11.
pub fn window(window: &sdl2::video::Window) -> Option<(Raw, u64)> {
    // SAFETY: the structure is plain data. The version tells SDL which one it
    // is, and only the part for the system that it names is read.
    unsafe {
        let mut info: sys::SDL_SysWMinfo = std::mem::zeroed();
        sys::SDL_GetVersion(&mut info.version);
        let known = sys::SDL_GetWindowWMInfo(window.raw(), &mut info);
        let wayland = info.subsystem == sys::SDL_SYSWM_TYPE::SDL_SYSWM_WAYLAND;
        if known != sys::SDL_bool::SDL_TRUE || !wayland {
            return None;
        }
        let (display, surface) = (info.info.wl.display, info.info.wl.surface);
        let there = !display.is_null() && !surface.is_null();
        there.then_some((display.cast(), surface as u64))
    }
}

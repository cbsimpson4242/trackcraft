// SPDX-License-Identifier: GPL-3.0-or-later
//! Fingers as the windowing library reports them. This is the only place that
//! knows its events, and `place` the only one that turns their positions into
//! units of the interface, so another source of either has one thing to replace.
//!
//! What SDL 2 gives, from its source: a number for the device and the finger,
//! a place as a share of the window, and a pressure. Under X11 and Wayland the
//! pressure is always 1, whatever the glass can feel, so 1 means unknown here.
//! There is no size of the contact. For programs that only know a mouse the
//! library makes a mouse out of the first finger. Those events carry a mouse
//! number of their own and are dropped, or every finger would work twice.
use super::{Contact, Density, Id, Kind, Phase};
use sdl2::event::Event;
use std::{sync::Mutex, time::Duration};

/// The mouse that is made out of a finger, and the finger out of a mouse.
const FINGER_MOUSE: u32 = u32::MAX;
const MOUSE_FINGER: i64 = -1;

/// What an event is, as far as fingers go.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fed {
    Contact(Contact),
    /// It says again what a finger has said, or means a pad beside the screen.
    Nothing,
    /// It has nothing to do with fingers.
    Other,
}

/// From a share of the window to units of the interface.
pub fn place((x, y): (f32, f32), (width, height): (f32, f32)) -> (f32, f32) {
    (x * width, y * height)
}
/// Read an event. `size` is that of the window in units of the interface, and
/// `direct` tells a touch screen from a pad that only moves a pointer.
pub fn read(e: &Event, size: (f32, f32), direct: impl Fn(i64) -> bool) -> Fed {
    let (phase, touch, finger, x, y, pressure, at) = match *e {
        Event::MouseMotion { which, .. }
        | Event::MouseButtonDown { which, .. }
        | Event::MouseButtonUp { which, .. }
        | Event::MouseWheel { which, .. }
            if which == FINGER_MOUSE =>
        {
            return Fed::Nothing
        }
        // Two fingers on a screen are told apart below. A pad only has this.
        Event::MultiGesture { touch_id, .. } if direct(touch_id) => return Fed::Nothing,
        Event::FingerDown {
            timestamp,
            touch_id,
            finger_id,
            x,
            y,
            pressure,
            ..
        } => (Phase::Down, touch_id, finger_id, x, y, pressure, timestamp),
        Event::FingerMotion {
            timestamp,
            touch_id,
            finger_id,
            x,
            y,
            pressure,
            ..
        } => (Phase::Move, touch_id, finger_id, x, y, pressure, timestamp),
        Event::FingerUp {
            timestamp,
            touch_id,
            finger_id,
            x,
            y,
            pressure,
            ..
        } => (Phase::Up, touch_id, finger_id, x, y, pressure, timestamp),
        _ => return Fed::Other,
    };
    if touch == MOUSE_FINGER || !direct(touch) || !(x.is_finite() && y.is_finite()) {
        return Fed::Nothing;
    }
    let at = Duration::from_millis(at.into());
    let id = Id(touch, finger);
    let mut c = Contact::new(id, Kind::Finger, phase, place((x, y), size), at);
    c.pressure = Some(pressure).filter(|p| *p > 0. && *p < 1.);
    Fed::Contact(c)
}

/// Before the library starts: no mouse out of fingers. Where it does not
/// listen, `read` still drops what comes.
pub fn prepare() {
    sdl2::hint::set("SDL_TOUCH_MOUSE_EVENTS", "0");
}

/// Fingers with the window that each was in last. The binding of the library
/// leaves the window out of its events, so it is kept as they come in.
static WHERE: Mutex<Vec<(Id, u32)>> = Mutex::new(vec![]);
/// More than anybody has.
const FINGERS: usize = 32;

/// Once the library runs: listen for the window of every finger.
pub fn listen() {
    // SAFETY: the function stays, and takes no data of ours.
    unsafe { sdl2::sys::SDL_AddEventWatch(Some(heard), std::ptr::null_mut()) }
}
unsafe extern "C" fn heard(_: *mut std::ffi::c_void, e: *mut sdl2::sys::SDL_Event) -> std::ffi::c_int {
    use sdl2::sys::SDL_EventType as Type;
    const DOWN: u32 = Type::SDL_FINGERDOWN as u32;
    const MOVE: u32 = Type::SDL_FINGERMOTION as u32;
    const UP: u32 = Type::SDL_FINGERUP as u32;
    // SAFETY: the library hands over a whole event, whose kind says what it is.
    let found = unsafe {
        match (*e).type_ {
            DOWN | MOVE | UP => Some((*e).tfinger),
            _ => None,
        }
    };
    if let (Some(f), Ok(mut all)) = (found, WHERE.lock()) {
        let id = Id(f.touchId, f.fingerId);
        all.retain(|w| w.0 != id);
        let more = all.len().saturating_sub(FINGERS - 1);
        all.drain(..more);
        all.push((id, f.windowID));
    }
    1
}
/// The window that an event of a finger is about, as the library counts them.
pub fn window(e: &Event) -> Option<u32> {
    let id = match *e {
        Event::FingerDown {
            touch_id,
            finger_id,
            ..
        }
        | Event::FingerMotion {
            touch_id,
            finger_id,
            ..
        }
        | Event::FingerUp {
            touch_id,
            finger_id,
            ..
        } => Id(touch_id, finger_id),
        _ => return None,
    };
    let all = WHERE.lock().ok()?;
    let found = all.iter().find(|w| w.0 == id).map(|w| w.1);
    found.filter(|w| *w != 0)
}
/// The clock that events are stamped with.
pub fn now() -> Duration {
    // SAFETY: reads a clock.
    Duration::from_millis(unsafe { sdl2::sys::SDL_GetTicks() }.into())
}
/// Whether a device is the screen itself. One that has gone counts as such.
pub fn screen(touch: i64) -> bool {
    use sdl2::sys::{SDL_GetTouchDeviceType, SDL_TouchDeviceType as Type};
    // SAFETY: looks a number up in a list.
    let kind = unsafe { SDL_GetTouchDeviceType(touch) };
    !matches!(
        kind,
        Type::SDL_TOUCH_DEVICE_INDIRECT_ABSOLUTE | Type::SDL_TOUCH_DEVICE_INDIRECT_RELATIVE
    )
}
/// Units of the interface in a millimetre of the display that shows the
/// window. `chosen` is what the user says it has in an inch, or zero.
pub fn density(window: &sdl2::video::Window, chosen: u16, dots: f32) -> Density {
    let told = || {
        let (_, across, _) = window
            .subsystem()
            .display_dpi(window.display_index().ok()?)
            .ok()?;
        Some(across)
    };
    let dpi = match chosen {
        0 => told().unwrap_or(0.),
        n => n.into(),
    };
    Density::of(dpi, dots)
}

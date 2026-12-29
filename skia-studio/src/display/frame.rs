// SPDX-License-Identifier: GPL-3.0-or-later
//! A plain title bar for windows that get none. On Wayland the compositor may
//! leave it to the program, and the library that helps with it may be missing.
//! The desktop still moves and sizes the window: SDL tells it which parts are
//! meant for that.
use crate::{
    paint::Draw,
    theme::{BAR_EDGE, BAR_HIGH, BAR_LOW, MID, TEXT},
};
use sdl2::sys;
use std::{collections::BTreeMap, ffi::c_void, sync::Mutex};

/// Its height in points, and the width of each button.
pub const HIGH: f32 = 30.;
const WIDE: f32 = 40.;
/// What can be grabbed at the edges of the window, in units of SDL.
const RIM: i32 = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Minimise,
    Maximise,
    Close,
}
const BUTTONS: [Button; 3] = [Button::Minimise, Button::Maximise, Button::Close];

/// The bar of a window in units of SDL.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bar {
    pub size: (i32, i32),
    pub high: i32,
    pub button: i32,
    /// The window fills the display and has no rim.
    pub filled: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// The page below, which the program looks after.
    Page,
    Title,
    Button(Button),
    /// To the left, to the right, up and down.
    Edge([bool; 4]),
}
impl Bar {
    pub fn new(size: (u32, u32), points: f32, filled: bool) -> Self {
        Self {
            size: (size.0 as i32, size.1 as i32),
            high: (HIGH * points).round() as i32,
            button: (WIDE * points).round() as i32,
            filled,
        }
    }
    pub fn at(&self, x: i32, y: i32) -> Place {
        let (w, h) = self.size;
        let edges = [x < RIM, x >= w - RIM, y < RIM, y >= h - RIM];
        if !self.filled && edges.contains(&true) {
            return Place::Edge(edges);
        }
        if y >= self.high {
            return Place::Page;
        }
        let from = w - BUTTONS.len() as i32 * self.button;
        match x < from {
            true => Place::Title,
            false => {
                let k = (x - from) / self.button.max(1);
                Place::Button(BUTTONS[(k as usize).min(BUTTONS.len() - 1)])
            }
        }
    }
}

/// The button that is held down. It acts where it is let go, and what was
/// dragged there from the page does not press it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Press(Option<Button>);
impl Press {
    pub fn down(&mut self, at: Place) {
        self.0 = match at {
            Place::Button(b) => Some(b),
            _ => None,
        };
    }
    pub fn up(&mut self, at: Place) -> Option<Button> {
        self.0.take().filter(|b| at == Place::Button(*b))
    }
}

/// The bars by the number of their window, for the answer to the desktop.
static BARS: Mutex<BTreeMap<u32, Bar>> = Mutex::new(BTreeMap::new());
fn bars() -> std::sync::MutexGuard<'static, BTreeMap<u32, Bar>> {
    BARS.lock().unwrap_or_else(|e| e.into_inner())
}
unsafe extern "C" fn part(
    _: *mut sys::SDL_Window,
    at: *const sys::SDL_Point,
    id: *mut c_void,
) -> sys::SDL_HitTestResult {
    use sys::SDL_HitTestResult as R;
    let bar = bars().get(&(id as usize as u32)).copied();
    let (Some(bar), false) = (bar, at.is_null()) else {
        return R::SDL_HITTEST_NORMAL;
    };
    match bar.at((*at).x, (*at).y) {
        Place::Page | Place::Button(_) => R::SDL_HITTEST_NORMAL,
        Place::Title => R::SDL_HITTEST_DRAGGABLE,
        Place::Edge([left, right, up, down]) => match (left, right, up, down) {
            (true, _, true, _) => R::SDL_HITTEST_RESIZE_TOPLEFT,
            (_, true, true, _) => R::SDL_HITTEST_RESIZE_TOPRIGHT,
            (true, _, _, true) => R::SDL_HITTEST_RESIZE_BOTTOMLEFT,
            (_, true, _, true) => R::SDL_HITTEST_RESIZE_BOTTOMRIGHT,
            (true, ..) => R::SDL_HITTEST_RESIZE_LEFT,
            (_, true, ..) => R::SDL_HITTEST_RESIZE_RIGHT,
            (_, _, true, _) => R::SDL_HITTEST_RESIZE_TOP,
            _ => R::SDL_HITTEST_RESIZE_BOTTOM,
        },
    }
}
/// Let the desktop move and size a window by the bar that is drawn in it.
pub fn attach(window: &sdl2::video::Window) {
    let id = window.id() as usize as *mut c_void;
    // SAFETY: the window is there, and the number in the pointer is only read
    // as one.
    unsafe { sys::SDL_SetWindowHitTest(window.raw(), Some(part), id) };
}
pub fn set(id: u32, bar: Option<Bar>) {
    match bar {
        Some(bar) => bars().insert(id, bar),
        None => bars().remove(&id),
    };
}

/// Draw it above the page, with the pointer at `mouse` in units of SDL.
pub fn draw(d: &mut Draw<'_>, bar: &Bar, title: &str, w: f32, mouse: (i32, i32)) {
    let over = bar.at(mouse.0, mouse.1);
    d.shade(0., 0., w, HIGH, BAR_HIGH, BAR_LOW);
    let (_, line) = d.unit();
    d.rect(0., HIGH - line, w, line, 0., BAR_EDGE);
    let room = w - 2. * BUTTONS.len() as f32 * WIDE - 16.;
    let mut shown = title.to_string();
    while d.measure(&shown, 12.) > room && shown.pop().is_some() {}
    d.center(w / 2., HIGH / 2., 12., &shown, TEXT);
    for (k, b) in BUTTONS.iter().enumerate() {
        let x = w - (BUTTONS.len() - k) as f32 * WIDE;
        let hot = over == Place::Button(*b);
        if hot {
            d.wash(x, 0., WIDE, HIGH - line, TEXT, 40);
        }
        let ink = if hot { TEXT } else { MID };
        let (cx, cy) = (d.px(x + WIDE / 2.), d.py(HIGH / 2.));
        match b {
            Button::Minimise => d.rect(cx - 5., cy + 3., 10., 1., 0., ink),
            Button::Maximise => {
                d.elbow(
                    &[
                        (cx - 5., cy - 5.),
                        (cx + 5., cy - 5.),
                        (cx + 5., cy + 5.),
                        (cx - 5., cy + 5.),
                        (cx - 5., cy - 5.),
                    ],
                    1.,
                    ink,
                );
            }
            Button::Close => {
                d.line(cx - 4.5, cy - 4.5, cx + 4.5, cy + 4.5, 1.4, ink);
                d.line(cx - 4.5, cy + 4.5, cx + 4.5, cy - 4.5, 1.4, ink);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_part_of_the_bar_does_one_thing() {
        let bar = Bar::new((1000, 700), 1., false);
        assert_eq!(bar.at(300, 200), Place::Page);
        assert_eq!(bar.at(300, 15), Place::Title);
        assert_eq!(bar.at(990, 15), Place::Button(Button::Close));
        assert_eq!(bar.at(941, 15), Place::Button(Button::Maximise));
        assert_eq!(bar.at(881, 15), Place::Button(Button::Minimise));
        assert_eq!(bar.at(879, 15), Place::Title);
        assert_eq!(bar.at(0, 0), Place::Edge([true, false, true, false]));
        assert_eq!(bar.at(999, 400), Place::Edge([false, true, false, false]));
        assert_eq!(bar.at(400, 699), Place::Edge([false, false, false, true]));
        // A window that fills the display has nothing to be sized by.
        let bar = Bar::new((1000, 700), 1., true);
        assert_eq!(bar.at(999, 0), Place::Button(Button::Close));
        assert_eq!(bar.at(0, 400), Place::Page);
    }
    #[test]
    fn a_button_acts_only_where_it_was_pressed() {
        let (close, other) = (
            Place::Button(Button::Close),
            Place::Button(Button::Minimise),
        );
        let mut p = Press::default();
        // Something from the page is let go on it.
        p.down(Place::Page);
        assert_eq!(p.up(close), None);
        p.down(close);
        assert_eq!(p.up(close), Some(Button::Close));
        assert_eq!(p.up(close), None);
        for elsewhere in [Place::Page, Place::Title, other] {
            p.down(close);
            assert_eq!(p.up(elsewhere), None);
        }
    }
}

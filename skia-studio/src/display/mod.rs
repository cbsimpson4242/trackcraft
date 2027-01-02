// SPDX-License-Identifier: GPL-3.0-or-later
//! The display system the program runs on: which one it is and why, what it
//! can do, and how many pixels its displays have for one point. `screens.rs`
//! owns the windows; `studio/display_page.rs` shows what is known here.
pub mod choose;
pub mod density;
pub mod frame;
pub mod icon;
pub mod input;
pub mod outgoing;
pub mod wayland;
pub mod x11;

use choose::{Outcome, System};
use std::collections::BTreeMap;

/// The name that desktops group the windows by. The menu entry has it too.
pub const APP: &str = "trackcraft-skia";

/// Who draws the title bars.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Titles {
    #[default]
    Desktop,
    /// A library for programs that have to do it themselves.
    Library,
    /// This program, plainly.
    Own,
}
/// A display and its scale.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Seen {
    pub name: String,
    pub pixels: (i32, i32),
    pub scale: f32,
}
/// How a window is drawn: pixels for one point of its display, and what the
/// interface scale makes of a point.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Drawn {
    pub display: usize,
    pub dense: f32,
    pub scale: f32,
}
/// Everything there is to know about the display system. Empty in tests that
/// open no window, where everything is as on X11.
#[derive(Clone, Debug, Default)]
pub struct Known {
    pub open: bool,
    pub outcome: Outcome,
    pub sdl: (u8, u8, u8),
    /// What the compositor offers, on Wayland.
    pub found: wayland::Found,
    pub titles: Titles,
    /// An X server is there, for editors of plug-ins that need one.
    pub x_server: bool,
    /// Where the scale comes from on X11.
    pub source: &'static str,
    pub displays: Vec<Seen>,
    pub windows: BTreeMap<u32, Drawn>,
}
/// How well something works here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Works,
    Partly,
    Not,
}
/// One line about what the display system can do: its name, a few words, how
/// well it works, and a sentence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Trait(
    pub &'static str,
    pub &'static str,
    pub State,
    pub &'static str,
);

impl Known {
    pub fn wayland(&self) -> bool {
        self.outcome.system == System::Wayland
    }
    /// Programs know where their windows are, and can put them somewhere.
    pub fn positions(&self) -> bool {
        !self.wayland()
    }
    /// The windows of plug-ins cannot be shown, as most of them need X11.
    pub fn lacks_x(&self) -> bool {
        self.open && !self.x_server
    }
    /// What is told about this system, in the order of the page.
    pub fn traits(&self) -> Vec<Trait> {
        use State::*;
        let f = &self.found;
        if !self.wayland() {
            return vec![
                Trait("Window positions", "Restored", Works, "Windows come back where they were"),
                Trait("Title bars", "By the desktop", Works, "The desktop draws the title bars"),
                match self.source {
                    "" => Trait(crate::lang::twice::arm::DISPLAY_SCALE, "Not stated", Partly, "The desktop states no density, so everything is drawn at 100%. The interface scale makes it larger"),
                    from => Trait(crate::lang::twice::arm::DISPLAY_SCALE, from, Works, "The scale of the display comes from here. Displays that share one density cannot differ"),
                },
                Trait("Plug-in windows", "Direct", Works, "Plug-ins open their windows on the same display system"),
                Trait("Dragging out", "As files", Works, "What is dragged out of the window arrives in other programs as files. Escape cancels"),
            ];
        }
        vec![
            Trait("Window positions", "Not restored", Not, "Wayland does not tell a program where its windows are and does not let it move them. Sizes come back, and full screen returns to its display"),
            Trait("Plug-ins in front", "Not tied", Not, "The window of a plug-in cannot belong to one of TrackCraft. It does not move, hide or come forward with it, and can only ask to stay above all others"),
            Trait("Between windows", "No dragging", Not, "What is dragged stays in its window. Copy and paste, or bring both panels into one window"),
            match self.titles {
                Titles::Desktop => Trait("Title bars", "By the desktop", Works, "The desktop draws the title bars"),
                Titles::Library => Trait("Title bars", "By a library", Works, "The desktop leaves title bars to programs, and the library libdecor draws them"),
                Titles::Own => Trait("Title bars", "Plain", Partly, "The desktop draws no title bars and the library libdecor is missing, so TrackCraft draws a plain one"),
            },
            match f.fractions() {
                true => Trait(crate::lang::twice::arm::DISPLAY_SCALE, "Exact", Works, "Scales between whole numbers are drawn pixel by pixel"),
                false => Trait(crate::lang::twice::arm::DISPLAY_SCALE, "Whole numbers", Partly, "The desktop only tells whole scales. It makes the picture smaller for those between, which looks softer"),
            },
            match f.holds_pointer() {
                true => Trait("Holding the pointer", "Works", Works, "The pointer can stay where it is while a knob is turned"),
                false => Trait("Holding the pointer", "Not here", Partly, "The desktop does not let a program hold the pointer, so a knob ends at the edge of the screen"),
            },
            match f.input_method() {
                true => Trait("Input methods", "Work", Works, "Text that is put together from several keys goes into text fields"),
                false => Trait("Input methods", "Compose only", Partly, "The desktop offers no input method. Compose and dead keys work"),
            },
            match f.primary() {
                true => Trait("Middle-click paste", "Works", Works, "Marked words can be pasted into text with the middle button"),
                false => Trait("Middle-click paste", "Not here", Not, "The desktop does not share marked words. The clipboard works"),
            },
            match f.gives_keys() {
                true => Trait("Desktop shortcuts", "Can be taken", Works, "TrackCraft can ask for the keys that the desktop keeps for itself"),
                false => Trait("Desktop shortcuts", "Stay there", Partly, "Keys that the desktop uses never reach TrackCraft. Choose others on the shortcuts page"),
            },
            match f.raises() {
                true => Trait("To the front", "On request", Partly, "TrackCraft asks to bring a window to the front, and the desktop decides"),
                false => Trait("To the front", "Not possible", Not, "The desktop does not let a program bring a window to the front"),
            },
            Trait("Pinch to zoom", "Touch screens", Partly, "The SDL library passes no pinch of a touchpad on. Hold Ctrl and scroll with two fingers"),
            match f.hands_out() {
                true => Trait("Dragging out", "As files", Works, "What is dragged out of the window arrives in other programs as files. The desktop decides whether Escape cancels"),
                false => Trait("Dragging out", "Not here", Not, "The desktop passes nothing between programs. Open the folder on the page Files out instead"),
            },
            match self.x_server {
                true => Trait("Plug-in windows", "Via XWayland", Works, "Most plug-ins need X11 for their windows, and XWayland has it"),
                false => Trait("Plug-in windows", "No XWayland", Not, "Most plug-ins cannot open their window without XWayland. Their controls on the plug-ins page work"),
            },
        ]
    }
}

/// Is the library there that draws title bars, with something to draw them?
/// Without a plug-in of its own it opens windows and draws none.
fn decorator() -> bool {
    if std::env::var("SDL_VIDEO_WAYLAND_ALLOW_LIBDECOR").is_ok_and(|v| v == "0") {
        return false;
    }
    if !loads(c"libdecor-0.so.0") {
        return false;
    }
    let maps = std::fs::read_to_string("/proc/self/maps").unwrap_or_default();
    let path = maps.lines().find_map(|l| {
        let path = l.split_whitespace().last()?;
        path.contains("libdecor-0.so")
            .then(|| std::path::PathBuf::from(path))
    });
    let own = std::env::var_os("LIBDECOR_PLUGIN_DIR").map(std::path::PathBuf::from);
    let folder = own.or_else(|| Some(path?.parent()?.join("libdecor/plugins-1")));
    let Some(list) = folder.and_then(|f| std::fs::read_dir(f).ok()) else {
        return false;
    };
    list.flatten()
        .any(|e| e.path().extension().is_some_and(|x| x == "so"))
}
fn loads(name: &std::ffi::CStr) -> bool {
    // SAFETY: a library of the system, which SDL loads as well.
    unsafe { !sdl2::sys::SDL_LoadObject(name.as_ptr()).is_null() }
}
/// Look around before the first window.
pub fn look(setting: choose::Wish) -> (choose::Facts, Known) {
    let found = wayland::look();
    let egl = loads(c"libwayland-egl.so.1") && loads(c"libEGL.so.1");
    let mut facts = choose::facts(setting, found.is_ok(), egl);
    let found = found.unwrap_or_default();
    // Without this a program has no windows there.
    facts.wayland &= found.has("xdg_wm_base");
    let titles = match () {
        _ if found.draws_titles() => Titles::Desktop,
        _ if decorator() => Titles::Library,
        _ => Titles::Own,
    };
    let known = Known {
        sdl: facts.sdl,
        found,
        titles,
        x_server: choose::x_server(),
        ..Known::default()
    };
    (facts, known)
}
/// Desktops find the menu entry and the picture of the program by this name.
/// Called before there is a second thread, as it changes the environment.
pub fn introduce() {
    for name in ["SDL_VIDEO_WAYLAND_WMCLASS", "SDL_VIDEO_X11_WMCLASS"] {
        if std::env::var_os(name).is_none() {
            std::env::set_var(name, APP);
        }
    }
}
/// What SDL has to know before it opens the display.
pub fn prepare(system: &System, known: &Known) {
    sdl2::hint::set("SDL_IME_SHOW_UI", "1");
    if *system == System::Wayland {
        // Moving the pointer is not possible, and pretending to would hold it.
        sdl2::hint::set("SDL_VIDEO_WAYLAND_EMULATE_MOUSE_WARP", "0");
        if known.titles == Titles::Own {
            sdl2::hint::set("SDL_VIDEO_WAYLAND_ALLOW_LIBDECOR", "0");
        }
    }
    let first = sdl2::hint::Hint::Override;
    sdl2::hint::set_with_priority(choose::USUAL, system.driver(), &first);
}

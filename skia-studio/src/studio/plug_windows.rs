// SPDX-License-Identifier: GPL-3.0-or-later
//! The windows of plug-ins beside that of the program: what they are in front
//! of, which keys go on to the program, and the page of parameters for those
//! without one.
use super::{keymap, *};
use crate::{
    audio::plugins::{
        live,
        offers::Tell,
        window::{Chord, Desk, Habits, Typing},
        Plugin,
    },
    bridge::Tool,
};
use sdl2::keyboard::Keycode as K;

/// What can be done from within a plug-in's window by the keys of the program.
const TRANSPORT: [&str; 4] = [
    "transport.play",
    "transport.stop",
    "transport.record",
    "transport.loop",
];

/// What the program knows of these windows.
#[derive(Default)]
pub(super) struct Windows {
    /// The window of its own that is worked in, if that is on X11.
    main: Option<u64>,
    habits: std::cell::OnceCell<Habits>,
}

/// The number of a window on X11. There is none on Wayland.
pub fn x11_window(window: &sdl2::video::Window) -> Option<u64> {
    use sdl2::sys;
    // SAFETY: the structure is plain data. The version tells SDL which one it
    // is, and only the part for the system that it names is read.
    unsafe {
        let mut info: sys::SDL_SysWMinfo = std::mem::zeroed();
        sys::SDL_GetVersion(&mut info.version);
        let known = sys::SDL_GetWindowWMInfo(window.raw(), &mut info);
        let x11 = info.subsystem == sys::SDL_SYSWM_TYPE::SDL_SYSWM_X11;
        if known != sys::SDL_bool::SDL_TRUE || !x11 {
            return None;
        }
        Some(info.info.x11.window)
    }
}
/// A chord by the numbers of X11, which are the characters themselves for most.
fn on_x11(c: keymap::Chord) -> Option<Chord> {
    let near = |first: K| (i32::from(c.key) - i32::from(first)) as u32;
    let key = match c.key {
        K::HOME => 0xff50,
        K::LEFT => 0xff51,
        K::UP => 0xff52,
        K::RIGHT => 0xff53,
        K::DOWN => 0xff54,
        K::PAGEUP => 0xff55,
        K::PAGEDOWN => 0xff56,
        K::END => 0xff57,
        K::INSERT => 0xff63,
        K::DELETE => 0xffff,
        K::RETURN => 0xff0d,
        K::TAB => 0xff09,
        K::BACKSPACE => 0xff08,
        K::PAUSE => 0xff13,
        K::KP_ENTER => 0xff8d,
        K::KP_0 => 0xffb0,
        k if (i32::from(K::F1)..=i32::from(K::F12)).contains(&k.into()) => 0xffbe + near(K::F1),
        k if (i32::from(K::KP_1)..=i32::from(K::KP_9)).contains(&k.into()) => {
            0xffb1 + near(K::KP_1)
        }
        k => u32::try_from(i32::from(k))
            .ok()
            .filter(|k| (0x20..0x7f).contains(k))?,
    };
    let bit = |mask, to| if c.mods & mask != 0 { to } else { 0 };
    let mods = bit(keymap::SHIFT, Chord::SHIFT)
        | bit(keymap::CTRL, Chord::CTRL)
        | bit(keymap::ALT, Chord::ALT);
    Some(Chord { key, mods })
}

/// Whether a plug-in certainly has no window of its own. Projects of earlier
/// versions do not say so, but it does itself as soon as it runs.
fn no_window(p: &Plugin) -> bool {
    let running = live::find(p.uid()).filter(|i| i.status() == live::Status::Running);
    match running {
        Some(i) => !i.has().editor,
        None => p.has() != &Default::default() && !p.has().editor,
    }
}

/// How a plug-in opens where its parameters can be shown here instead.
fn opens(plain: bool) -> &'static str {
    match plain {
        true => "Controls here",
        false => "Its own window",
    }
}
fn typing(t: Typing) -> &'static str {
    match t {
        Typing::Shared => "Shared",
        Typing::Plugin => "All to the plug-in",
        Typing::Program => "Transport first",
    }
}

impl Studio {
    /// Tells which window of the program somebody works in. Those of plug-ins
    /// stay in front of that one.
    pub fn main_window(&mut self, window: Option<u64>) {
        if self.hosted.windows.main != window {
            self.hosted.windows.main = window;
            self.windows_follow();
        }
    }
    fn habits(&self) -> &Habits {
        self.hosted.windows.habits.get_or_init(Habits::load)
    }
    /// The keys that a plug-in's window leaves to the program, and what they do.
    fn window_keys(&self) -> Vec<(usize, Chord)> {
        let all = TRANSPORT.iter().map(|id| commands::index(id));
        let keys = all.flat_map(|i| self.desk.map.keys(i).iter().map(move |c| (i, *c)));
        keys.filter_map(|(i, c)| Some((i, on_x11(c)?))).collect()
    }
    pub(super) fn window_desk(&self, p: &Plugin) -> Desk {
        let habits = self.habits();
        Desk {
            above: self.hosted.windows.main.filter(|_| habits.above),
            chords: self.window_keys().into_iter().map(|k| k.1).collect(),
            typing: habits.of(p).typing,
            size: p.sized,
        }
    }
    /// Tells the windows that are open what is around them now.
    fn windows_follow(&mut self) {
        for (_, _, p) in self.now.session.seats() {
            let open = |i: &std::sync::Arc<live::Instance>| {
                i.editing.load(std::sync::atomic::Ordering::Relaxed)
            };
            if let Some(i) = live::find(p.uid()).filter(open) {
                i.order(live::Job::Tell(Tell::Desk(self.window_desk(p))));
            }
        }
    }
    /// One of those keys was pressed in the window of a plug-in.
    pub(super) fn guest_key(&mut self, n: usize) -> Result<()> {
        let all = self.window_keys();
        let (i, chord) = *all.get(n).context("This key has changed meanwhile")?;
        let letter = (0x21..0x7f).contains(&chord.key) && chord.mods == 0;
        if letter && self.playing.on {
            self.status = "Letters play notes now   •   Esc gives them back".into();
            return Ok(());
        }
        self.perform(i)
    }
    /// Whether the parameters are shown here instead of a window of its own.
    pub(super) fn window_plain(&self, p: &Plugin) -> bool {
        no_window(p) || self.habits().prefers_plain(p)
    }
    /// Why its own window cannot be shown, if it would be.
    pub(super) fn window_refusal(&self, p: &Plugin) -> Option<&'static str> {
        let own = !self.window_plain(p);
        own.then(|| self.plugin_window_refusal(p.path())).flatten()
    }
    /// Whether that is so because somebody wanted it.
    pub(super) fn habits_want(&self, uid: u64) -> bool {
        let p = self.now.session.seat_of(uid);
        let p = p.and_then(|s| self.now.session.plugin(s));
        p.is_some_and(|p| self.habits().prefers_plain(p))
    }
    /// The program's own page for the parameters of a plug-in.
    pub(super) fn plugin_controls(&mut self, uid: u64) -> Result<()> {
        self.show_plugin(uid)?;
        self.hosted.page = 1;
        self.refresh_tools(self.desk.height);
        self.panel.focus = Some(4);
        let shown = self.hosted_seat().map(|x| (x.2.name(), x.2.params().len()));
        let (name, n) = shown.context(hosted::NONE)?;
        self.status = match n {
            0 => format!("{name} has no parameters to show"),
            n => format!("{name}   •   {} here", arrange::count(n, "parameter")),
        };
        Ok(())
    }
    pub(super) fn plugin_controls_now(&mut self) -> Result<()> {
        ensure!(!self.live.running, commands::LIVE);
        ensure!(!self.capturing(), commands::TAKING);
        let uid = self.hosted_seat().context(hosted::NONE)?.2.uid();
        self.plugin_controls(uid)
    }

    pub(super) fn window_tools(&self, p: &Plugin, out: &mut Vec<Tool>) {
        let habits = self.habits();
        let one = habits.of(p);
        let name = opens;
        out.extend([
            tool(
                "Window",
                "Opens as",
                match one.plain {
                    _ if no_window(p) => "Controls, has no window".into(),
                    Some(plain) => name(plain).to_string(),
                    None => format!("{}, as all", name(habits.plain)),
                },
                one.plain.is_some(),
            ),
            tool("Window", "All open as", name(habits.plain), habits.plain),
            tool(
                "Window",
                "In front",
                match habits.above {
                    true if self.plugin_beside_x() => "Of TrackCraft, on X11",
                    true => "Of TrackCraft",
                    false => "As the desktop does",
                },
                habits.above,
            ),
            tool(
                "Window",
                "Keys",
                typing(one.typing),
                one.typing != Typing::Shared,
            ),
        ]);
    }
    pub(super) fn window_tool(&mut self, p: &Plugin, k: usize, d: i32) -> Result<()> {
        let edit: Box<dyn FnOnce(&mut Habits)> = match k {
            0 => {
                let now = self.habits().of(p).plain;
                let to = choices::maybe(&[false, true], &now, d, "As all", |x| opens(*x))?;
                Box::new(move |h| h.set(p, |x| x.plain = to))
            }
            1 => Box::new(|h| h.plain = !h.plain),
            2 => Box::new(|h| h.above = !h.above),
            _ => {
                let all = [Typing::Shared, Typing::Plugin, Typing::Program];
                let now = self.habits().of(p).typing;
                let to = choices::turn(&all, &now, d, |x| typing(*x))?;
                Box::new(move |h| h.set(p, |x| x.typing = to))
            }
        };
        let now = Habits::change(edit).context("The choice could not be kept")?;
        self.status = match k {
            0 | 1 if now.prefers_plain(p) => {
                format!("{} shows its parameters on this page", p.name())
            }
            0 | 1 => format!("{} opens a window of its own, if it has one", p.name()),
            2 if self.plugin_beside_x() => {
                "This is for X11. On Wayland see Plug-in windows on the Display system page".into()
            }
            2 if now.above => "Windows of plug-ins stay in front of TrackCraft".into(),
            2 => "Windows of plug-ins can go behind TrackCraft".into(),
            _ => match now.of(p).typing {
                Typing::Shared => {
                    "Play, stop and the like work in its window, but not while text is typed there"
                }
                Typing::Plugin => "Its window gets every key",
                Typing::Program => "Play, stop, record and loop always work, even over its text",
            }
            .into(),
        };
        self.hosted.windows.habits = now.into();
        self.windows_follow();
        Ok(())
    }
}

#[cfg(test)]
#[path = "plug_windows_tests.rs"]
mod tests;

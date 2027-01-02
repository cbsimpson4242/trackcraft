// SPDX-License-Identifier: GPL-3.0-or-later
//! The windows of the program on the displays. `Studio` says which there are,
//! where they go and what is drawn in them. They share one OpenGL context, so
//! fonts and pictures are uploaded once.
use crate::{
    display::{
        density::{self, Spot},
        frame, icon, x11, Known, Titles,
    },
    fit_window, paint, render_target,
    studio::{
        displays::{Place, Screen},
        plug_windows::x11_window,
        Studio,
    },
    Viewport,
};
use crate::lang::Context;
use anyhow::Result;
use sdl2::{
    event::{Event, WindowEvent},
    mouse::{MouseButton, MouseUtil},
    rect::Rect,
    sys,
    video::{FullscreenType, GLContext, Window, WindowPos},
    VideoSubsystem,
};
use skia_safe::{gpu, Surface};
use std::ffi::{c_char, c_int, c_long, c_ulong, c_void, CStr};

/// Lets another thread end the wait of the main loop for the next event.
pub fn waker(sdl: &sdl2::Sdl) -> Result<std::sync::Arc<dyn Fn() + Send + Sync>> {
    let events = sdl.event().map_err(|e| anyhow!(e))?;
    // SAFETY: only takes a number that nothing else uses.
    let type_ = unsafe { events.register_event() }.map_err(|e| anyhow!(e))?;
    let sender = events.event_sender();
    Ok(std::sync::Arc::new(move || {
        // With a full queue the loop is awake.
        let _ = sender.push_event(Event::User {
            timestamp: 0,
            window_id: 0,
            type_,
            code: 0,
            data1: std::ptr::null_mut(),
            data2: std::ptr::null_mut(),
        });
    }))
}

struct Glass {
    /// As `Studio` knows it.
    id: u32,
    /// Goes before the window it belongs to.
    surface: Option<Surface>,
    window: Window,
    size: (u32, u32),
    title: String,
    fixed: Option<f32>,
    least: (f32, f32),
    view: Viewport,
    spot: Spot,
    /// Units of SDL for one point, and pixels for one.
    unit: f32,
    dense: f32,
    /// A title bar that the program draws, and where the pointer was last.
    bar: Option<frame::Bar>,
    press: frame::Press,
    mouse: (i32, i32),
    /// Where it would be, on a system that does not tell where it is.
    home: Option<(i32, i32)>,
    /// Whether drawing it waits for the display.
    waits: Option<bool>,
    /// Another program covers it.
    covered: bool,
    /// Its place without being maximised, to go back to.
    plain: Option<Place>,
}
impl Glass {
    fn flags(&self, flag: sys::SDL_WindowFlags) -> bool {
        self.window.window_flags() & flag as u32 != 0
    }
    fn hidden(&self) -> bool {
        self.covered
            || self.flags(sys::SDL_WindowFlags::SDL_WINDOW_HIDDEN)
            // Wayland does not say when it is shown again.
            || self.home.is_none() && self.flags(sys::SDL_WindowFlags::SDL_WINDOW_MINIMIZED)
    }
    fn filled(&self) -> bool {
        self.flags(sys::SDL_WindowFlags::SDL_WINDOW_MAXIMIZED)
            || self.window.fullscreen_state() != FullscreenType::Off
    }
    /// The view for the size and scale that the window has now.
    fn look(&mut self, own: bool) {
        let size = self.window.size();
        let full = self.window.fullscreen_state() != FullscreenType::Off;
        self.bar = (own && !full).then(|| frame::Bar::new(size, self.unit, self.filled()));
        let id = self.window.id();
        frame::set(id, self.bar);
        let top = if self.bar.is_some() { frame::HIGH } else { 0. };
        let of = (size, self.size, self.unit, self.fixed, self.least);
        (self.view, self.spot, self.dense) = Viewport::on(of.0, of.1, of.2, of.3, of.4, top);
    }
    /// Keep the window as large as its page needs.
    fn fit(&mut self, room: Option<Rect>, own: bool) {
        let more = if own { frame::HIGH } else { 0. };
        let least = (self.least.0, self.least.1 + more);
        fit_window(&mut self.window, self.fixed, room, least, self.unit);
    }
    fn place(&self) -> Place {
        let (x, y) = self.home.unwrap_or_else(|| self.window.position());
        let (w, h) = self.window.size();
        Place {
            x,
            y,
            w,
            h,
            display: self.window.display_index().unwrap_or(0).max(0) as usize,
            maximised: self.flags(sys::SDL_WindowFlags::SDL_WINDOW_MAXIMIZED),
            full: self.window.fullscreen_state() != FullscreenType::Off,
        }
    }
    fn go(&mut self, mut p: Place) {
        let now = self.place();
        if self.home.is_some() {
            self.home = Some((p.x, p.y));
        }
        let fills = now.full && !p.full || now.maximised && !p.maximised;
        // The size cannot be set while the window fills a display.
        if now.full && !p.full {
            let _ = self.window.set_fullscreen(FullscreenType::Off);
        }
        if now.maximised && !p.maximised {
            self.window.restore();
        }
        if fills && (p.x, p.y, p.w, p.h) == (now.x, now.y, now.w, now.h) {
            // Only the state changes, so the size is that of before.
            let smaller = Place {
                x: p.x + p.w as i32 / 20,
                y: p.y + p.h as i32 / 20,
                w: p.w * 9 / 10,
                h: p.h * 9 / 10,
                ..p
            };
            let q = self.plain.unwrap_or(smaller);
            (p.x, p.y, p.w, p.h) = (q.x, q.y, q.w, q.h);
        }
        if self.window.position() != (p.x, p.y) || self.window.size() != (p.w, p.h) {
            let _ = self.window.set_size(p.w.max(200), p.h.max(200));
            if self.home.is_none() {
                self.window
                    .set_position(WindowPos::Positioned(p.x), WindowPos::Positioned(p.y));
            }
        }
        if p.maximised && !p.full {
            self.window.maximize();
        }
        if p.full && self.home.is_some() && now.display != p.display {
            // Of all places, only the display of a full screen can be chosen,
            // and only while the window is not on one.
            self.window.hide();
            self.window
                .set_position(WindowPos::Positioned(p.x), WindowPos::Positioned(p.y));
            let _ = self.window.set_fullscreen(FullscreenType::Desktop);
            self.window.show();
        } else if p.full {
            let _ = self.window.set_fullscreen(FullscreenType::Desktop);
        }
    }
}

pub struct Screens {
    /// What belongs to the context goes before it, and the windows last.
    ctx: gpu::DirectContext,
    gl: GLContext,
    list: Vec<Glass>,
    video: VideoSubsystem,
    sight: Option<Sight>,
    /// Native Wayland, where windows have no place that is known.
    wayland: bool,
    /// The program draws the title bars.
    own: bool,
    /// The density that a desktop on X11 states.
    desk: Option<x11::Desk>,
    /// What an input method puts together.
    draft: String,
    /// Marked words that other programs were told about.
    marked: Option<String>,
    /// The window whose surface is drawn to now.
    current: u32,
}
fn context(video: &VideoSubsystem, window: &Window) -> Result<(GLContext, gpu::DirectContext)> {
    let gl = window
        .gl_create_context()
        .map_err(|e| anyhow!("OpenGL 3.3 required: {e}", e))?;
    let _ = video.gl_set_swap_interval(1);
    let interface = gpu::gl::Interface::new_load_with(|name| {
        if name == "eglGetCurrentDisplay" {
            std::ptr::null()
        } else {
            video.gl_get_proc_address(name).cast()
        }
    })
    .context("No OpenGL interface")?;
    let ctx = gpu::direct_contexts::make_gl(interface, None)
        .context("Skia could not initialize OpenGL")?;
    Ok((gl, ctx))
}
fn room(video: &VideoSubsystem, window: &Window) -> Option<Rect> {
    let at = window.display_index().unwrap_or(0);
    video.display_usable_bounds(at).ok()
}
/// The displays there are, without the panels of the desktop.
fn displays(video: &VideoSubsystem) -> Vec<Screen> {
    let n = video.num_video_displays().unwrap_or(0);
    let all = (0..n).filter_map(|k| video.display_usable_bounds(k).ok());
    all.map(|r| Screen {
        x: r.x(),
        y: r.y(),
        w: r.width(),
        h: r.height(),
    })
    .collect()
}

/// Units of SDL for one point on a display. Wayland counts in points.
fn unit(video: &VideoSubsystem, desk: Option<&x11::Desk>, display: usize) -> f32 {
    let Some(desk) = desk else { return 1. };
    desk.stated.unwrap_or_else(|| {
        let k = display as i32;
        let known = video.display_dpi(k).ok().zip(video.display_bounds(k).ok());
        known.map_or(1., |((dpi, _, _), r)| {
            density::guessed(dpi, (r.width() as f32).hypot(r.height() as f32))
        })
    })
}

impl Screens {
    /// Opens the windows of the last time, or the first one.
    pub fn open(video: &VideoSubsystem, app: &mut Studio, known: &Known) -> Result<Self> {
        let driver = video.current_video_driver();
        let wayland = driver == "wayland";
        let desk = (driver == "x11").then(x11::Desk::open).flatten();
        let window = Self::window(video, unit(video, desk.as_ref(), 0))?;
        let (gl, ctx) = context(video, &window)?;
        let mut s = Self {
            list: vec![],
            ctx,
            gl,
            video: video.clone(),
            sight: Sight::open(video),
            wayland,
            own: wayland && known.titles == Titles::Own,
            desk,
            draft: String::new(),
            marked: None,
            current: 0,
        };
        app.display_known(known, wayland);
        s.survey(app);
        app.windows_start(displays(video));
        s.add(app, app.window_ids()[0], window)?;
        s.follow(app)?;
        s.tell(app);
        Ok(s)
    }
    fn window(video: &VideoSubsystem, unit: f32) -> Result<Window> {
        let most = |n: f32| (n * unit) as u32;
        let (w, h) = video
            .display_usable_bounds(0)
            .map(|b| {
                let h = b.height().saturating_sub(52).min(most(900.));
                (b.width().min(most(1440.)), h)
            })
            .unwrap_or((1280, 800));
        let mut window = video
            .window("TrackCraft • Skia Studio", w, h)
            .position_centered()
            .resizable()
            .allow_highdpi()
            .opengl()
            .build()?;
        icon::give(&mut window);
        Ok(window)
    }
    fn unit(&self, window: &Window) -> f32 {
        let display = window.display_index().unwrap_or(0).max(0) as usize;
        unit(&self.video, self.desk.as_ref(), display)
    }
    /// Tell the program about the displays and their scales.
    fn survey(&self, app: &mut Studio) {
        let n = self.video.num_video_displays().unwrap_or(0);
        let seen = (0..n).filter_map(|k| {
            let r = self.video.display_bounds(k).ok()?;
            let name = self.video.display_name(k).unwrap_or_default();
            let scale = unit(&self.video, self.desk.as_ref(), k as usize);
            Some((name, (r.x(), r.y()), (r.width(), r.height()), scale))
        });
        let stated = self.desk.as_ref().is_some_and(|d| d.stated.is_some());
        app.display_survey(seen.collect(), stated);
    }
    fn add(&mut self, app: &mut Studio, id: u32, window: Window) -> Result<()> {
        let size = window.drawable_size();
        window.gl_make_current(&self.gl).map_err(|e| anyhow!(e))?;
        self.current = window.id();
        self.ctx.reset(None);
        let mut surface = render_target(&mut self.ctx, size)?;
        if self.wayland {
            // It may grow before anything is drawn in it. What it has by now
            // would be shown as if it had the new size, for which a compositor
            // ends the program. So that goes first.
            surface.canvas().clear(skia_safe::Color::BLACK);
            self.ctx.flush_and_submit();
            let _ = self.video.gl_set_swap_interval(0);
            window.gl_swap_window();
        }
        if let Some(s) = &mut self.sight {
            s.watch(&window);
        }
        let least = app.window_least().unwrap_or(crate::LEAST);
        let unit = self.unit(&window);
        let fixed = app.fixed_scale();
        let (view, spot, dense) = Viewport::on(window.size(), size, unit, fixed, least, 0.);
        if self.own {
            frame::attach(&window);
        }
        let mut g = Glass {
            id,
            view,
            spot,
            unit,
            dense,
            bar: None,
            press: frame::Press::default(),
            mouse: (-1, -1),
            home: self.wayland.then(|| window.position()),
            surface: Some(surface),
            size,
            title: String::new(),
            fixed,
            least,
            waits: None,
            covered: false,
            plain: None,
            window,
        };
        let there = room(&self.video, &g.window);
        g.fit(there, self.own);
        g.look(self.own);
        self.list.push(g);
        Ok(())
    }
    fn at(&self, sdl: u32) -> Option<usize> {
        self.list.iter().position(|g| g.window.id() == sdl)
    }
    /// Open, close, move and name windows as the program wants them. True if
    /// something has changed.
    pub fn follow(&mut self, app: &mut Studio) -> Result<bool> {
        let mut changed = false;
        let want = app.window_ids();
        if self.list.iter().any(|g| !want.contains(&g.id)) {
            changed = true;
            // The first one stays, so it can hold the context meanwhile.
            self.enter(0);
            let gone = self.list.iter().filter(|g| !want.contains(&g.id));
            gone.for_each(|g| frame::set(g.window.id(), None));
            self.list.retain(|g| want.contains(&g.id));
        }
        for id in want {
            if self.list.iter().any(|g| g.id == id) {
                continue;
            }
            changed = true;
            let unit = unit(&self.video, self.desk.as_ref(), 0);
            let opened = Self::window(&self.video, unit).and_then(|w| self.add(app, id, w));
            if let Err(e) = opened {
                eprintln!("{e:#}");
                app.window_lost(id);
            }
        }
        if changed {
            // A click that goes to another window of the program also does what
            // it does there. With one window it is as it always was.
            let through = if self.list.len() > 1 { "1" } else { "0" };
            sdl2::hint::set("SDL_MOUSE_FOCUS_CLICKTHROUGH", through);
        }
        let fixed = app.fixed_scale();
        let least = app.window_least().unwrap_or(crate::LEAST);
        // The keys of the desktop come here only while a window has the focus.
        let grab = app.takes_desktop_keys();
        for g in &mut self.list {
            if g.window.keyboard_grab() != grab {
                g.window.set_keyboard_grab(grab);
            }
            if let Some(p) = app.window_go(g.id) {
                changed = true;
                g.go(p);
            }
            if g.fixed != fixed || g.least != least {
                (g.fixed, g.least) = (fixed, least);
                let there = room(&self.video, &g.window);
                g.fit(there, self.own);
                changed = true;
            }
            let title = app.window_label(g.id);
            if g.title != title {
                let _ = g.window.set_title(&title);
                g.title = title;
            }
        }
        if let Some(id) = app.window_raise() {
            if let Some(g) = self.list.iter_mut().find(|g| g.id == id) {
                g.window.raise();
            }
        }
        if changed {
            self.tell(app);
        }
        Ok(changed)
    }
    /// Say which window has the keys, as those of plug-ins go in front of it.
    fn tell(&self, app: &mut Studio) {
        let focus = app.window_focus();
        app.main_window(x11_window(&self.of(focus).window));
    }
    /// Sizes, places and scales as they are now. True if one has changed.
    pub fn measure(&mut self, app: &mut Studio) -> bool {
        let mut changed = false;
        if let Some(s) = &mut self.sight {
            for (xid, covered) in s.news() {
                if let Some(g) = self.list.iter_mut().find(|g| Sight::name(&g.window) == xid) {
                    changed |= g.covered && !covered;
                    g.covered = covered;
                }
            }
        }
        let mut again = self.desk.as_mut().is_some_and(x11::Desk::news);
        for g in &mut self.list {
            let next = g.window.drawable_size();
            if next.0 > 0 && next.1 > 0 && next != g.size {
                g.size = next;
                // Made again when it is drawn.
                g.surface = None;
                changed = true;
            }
            let at = g.window.display_index().unwrap_or(0).max(0) as usize;
            let unit = unit(&self.video, self.desk.as_ref(), at);
            if unit != g.unit {
                // On a display of another density, or the desktop has changed.
                g.unit = unit;
                let there = room(&self.video, &g.window);
                g.fit(there, self.own);
            }
            let before = (g.view.scale, g.dense);
            g.look(self.own);
            changed |= (g.view.scale, g.dense) != before;
            again |= g.dense != before.1;
            app.window_scaled(g.id, g.view.scale);
            app.window_drawn(g.id, (at, g.dense, g.spot.scale()));
            app.window_hidden(g.id, g.hidden());
            if let Some(home) = &mut g.home {
                // The place of before, as long as it is on this display.
                let bounds = self.video.display_bounds(at as i32);
                if let Ok(r) = bounds.as_ref().map(|r| (*r, *home)) {
                    if !r.0.contains_point(r.1) {
                        *home = (r.0.x(), r.0.y());
                    }
                }
            }
            let place = g.place();
            if !place.maximised && !place.full {
                g.plain = Some(place);
            }
            app.window_placed(g.id, place);
        }
        if again {
            self.survey(app);
        }
        changed
    }
    /// The window an event is about, with its scale and size. One that is
    /// clicked, typed into or dropped on gets the keys.
    pub fn aim(&mut self, app: &mut Studio, e: &Event) -> (u32, Spot, f32, f32) {
        let own = e.get_window_id().or_else(|| crate::touch::feed::window(e));
        let at = own.and_then(|id| self.at(id));
        let focus = app.window_focus();
        let g = match at {
            Some(k) => &self.list[k],
            None => {
                let own = self.list.iter().find(|g| g.id == focus);
                own.unwrap_or(&self.list[0])
            }
        };
        let enters = matches!(
            e,
            Event::KeyDown { .. }
                | Event::TextInput { .. }
                | Event::MouseButtonDown { .. }
                | Event::FingerDown { .. }
                | Event::DropFile { .. }
                | Event::Window {
                    win_event: WindowEvent::FocusGained,
                    ..
                }
        );
        if enters && at.is_some() {
            app.window_enter(g.id);
            self.tell(app);
        }
        if let Event::Display { .. } = e {
            app.windows_screens(displays(&self.video));
            self.survey(app);
        }
        (g.id, g.spot, g.view.width, g.view.height)
    }
    /// Tell how large the window is that fingers are on, and a millimetre of it.
    /// Returns its size in units of the interface.
    pub fn glass(&self, app: &mut Studio, id: u32) -> (f32, f32) {
        let g = self.of(id);
        app.touch_window(g.view.width, g.view.height);
        let dots = app.touch_dots();
        app.touch_density(crate::touch::feed::density(&g.window, dots, g.view.sx));
        (g.view.width, g.view.height)
    }
    fn of(&self, id: u32) -> &Glass {
        let g = self.list.iter().find(|g| g.id == id);
        g.unwrap_or(&self.list[0])
    }
    pub fn wayland(&self) -> bool {
        self.wayland
    }
    /// The windows that there are, by the numbers that `Studio` has for them.
    pub fn ids(&self) -> impl Iterator<Item = u32> + '_ {
        self.list.iter().map(|g| g.id)
    }
    pub fn window_of(&self, id: u32) -> Option<&Window> {
        let g = self.list.iter().find(|g| g.id == id)?;
        Some(&g.window)
    }
    /// Units of SDL for one of the page.
    #[cfg(test)]
    pub fn point(&self, id: u32) -> f32 {
        self.of(id).spot.scale()
    }
    pub fn driver(&self) -> &'static str {
        self.video.current_video_driver()
    }
    /// A place that SDL tells lies in the window.
    pub fn holds_point(&self, id: u32, (x, y): (f32, f32)) -> bool {
        let (w, h) = self.of(id).window.size();
        x >= 0. && y >= 0. && x < w as f32 && y < h as f32
    }
    /// Move the pointer to a place that SDL would tell.
    pub fn go(&self, app: &mut Studio, id: u32, (x, y): (f32, f32)) {
        let (x, y) = self.of(id).spot.at(x, y);
        app.window_motion(id, x, y);
    }
    /// Pixels for one point of a picture beside the pointer. Wayland shows only
    /// pictures of a whole scale.
    pub fn picture_scale(&self, id: u32) -> f32 {
        let g = self.of(id);
        match self.wayland {
            true => g.dense.max(1.).ceil(),
            false => g.view.sx.max(1.),
        }
    }
    /// The button is up, though SDL has not heard of it.
    pub fn let_go(&self) {
        self.video.sdl().mouse().capture(false);
    }
    /// The left button went down, and SDL has kept that to itself.
    pub fn press(&self) {
        let (mut x, mut y) = (0, 0);
        // SAFETY: writes two integers, and asks for a window that SDL has.
        let window_id = unsafe {
            sys::SDL_GetMouseState(&mut x, &mut y);
            sys::SDL_GetWindowID(sys::SDL_GetMouseFocus())
        };
        let down = Event::MouseButtonDown {
            timestamp: 0,
            window_id,
            which: 0,
            mouse_btn: MouseButton::Left,
            clicks: 1,
            x,
            y,
        };
        if let (true, Ok(events)) = (window_id != 0, self.video.sdl().event()) {
            let _ = events.push_event(down);
        }
    }
    /// Where the pointer is in the page, also during a drag from outside.
    pub fn pointer(&self, id: u32) -> (f32, f32) {
        let g = self.of(id);
        let (mut x, mut y) = (0, 0);
        // SAFETY: writes two integers. Video is running while a window exists.
        unsafe {
            if self.wayland {
                // Known for the window that it is over, and nowhere else.
                sys::SDL_GetMouseState(&mut x, &mut y);
            } else {
                sys::SDL_GetGlobalMouseState(&mut x, &mut y);
                let (left, top) = g.window.position();
                (x, y) = (x - left, y - top);
            }
        }
        g.spot.at(x as f32, y as f32)
    }
    /// Take what happens in a title bar that the program draws. True if the
    /// page has no part in it.
    pub fn title(&mut self, e: &Event) -> bool {
        let Some(k) = e.get_window_id().and_then(|id| self.at(id)) else {
            return false;
        };
        let g = &mut self.list[k];
        let Some(bar) = g.bar else { return false };
        match *e {
            Event::MouseMotion {
                x, y, mousestate, ..
            } => {
                g.mouse = (x, y);
                // A drag that began in the page goes on up here.
                let held = mousestate.left() || mousestate.middle();
                !held && !matches!(bar.at(x, y), frame::Place::Page)
            }
            Event::MouseButtonDown {
                mouse_btn, x, y, ..
            } => {
                g.mouse = (x, y);
                if mouse_btn == MouseButton::Left {
                    g.press.down(bar.at(x, y));
                }
                !matches!(bar.at(x, y), frame::Place::Page)
            }
            Event::MouseButtonUp {
                mouse_btn: MouseButton::Left,
                x,
                y,
                ..
            } => {
                let Some(b) = g.press.up(bar.at(x, y)) else {
                    return false;
                };
                match b {
                    frame::Button::Minimise => g.window.minimize(),
                    frame::Button::Maximise if g.filled() => g.window.restore(),
                    frame::Button::Maximise => g.window.maximize(),
                    frame::Button::Close => {
                        let close = Event::Window {
                            timestamp: 0,
                            window_id: g.window.id(),
                            win_event: WindowEvent::Close,
                        };
                        if let Ok(events) = self.video.sdl().event() {
                            let _ = events.push_event(close);
                        }
                    }
                }
                // The page may still hold what was pressed there.
                false
            }
            _ => false,
        }
    }
    /// Whether the pointer stays in place while a knob is turned.
    pub fn holds(&self, app: &Studio) -> bool {
        app.holds_pointer()
    }
    /// Hide the pointer and hold it. False where that is not possible.
    pub fn lock(&self, id: u32, mouse: &MouseUtil) -> bool {
        let focus = self.of(id).window.has_input_focus();
        if focus {
            mouse.set_relative_mouse_mode(true);
        }
        focus && mouse.relative_mouse_mode()
    }
    /// Show it again where it was.
    pub fn unlock(&self, id: u32, mouse: &MouseUtil, at: (f32, f32)) {
        mouse.set_relative_mouse_mode(false);
        if !self.wayland {
            let window = &self.of(id).window;
            mouse.warp_mouse_in_window(window, at.0 as i32, at.1 as i32);
        }
    }
    /// What an input method has so far, to be shown where it will go.
    pub fn compose(&mut self, text: &str) {
        self.draft = text.into();
    }
    /// Words that are marked in another program, or in this one.
    pub fn primary(&self) -> String {
        selection::get()
    }
    /// Words marked here, for the middle button in other programs.
    pub fn mark(&mut self, words: Option<String>) {
        if words.is_some() && words != self.marked {
            selection::set(words.as_deref().unwrap_or_default());
        }
        self.marked = words;
    }
    /// Make the window at `k` the one that is drawn to.
    fn enter(&mut self, k: usize) -> bool {
        let g = &self.list[k];
        if self.current == g.window.id() {
            return true;
        }
        if g.window.gl_make_current(&self.gl).is_err() {
            return false;
        }
        self.current = g.window.id();
        // Skia thinks that it still has the framebuffer of the other one.
        self.ctx.reset(None);
        true
    }
    /// One of the windows has the keyboard.
    pub fn active(&self) -> bool {
        let flag = sys::SDL_WindowFlags::SDL_WINDOW_INPUT_FOCUS;
        self.list.iter().any(|g| g.flags(flag))
    }
    /// Draw every window that can be seen.
    pub fn draw(&mut self, app: &mut Studio, fonts: &paint::Fonts) -> Result<()> {
        let seen: Vec<usize> = (0..self.list.len())
            .filter(|k| !self.list[*k].hidden())
            .collect();
        // All but one are shown at once. Otherwise every window would wait for
        // the display and three of them would run at a third of its rate.
        let last = seen.last().copied();
        let mut lost = vec![];
        for k in seen {
            if !self.paint(app, fonts, k, Some(k) == last) {
                lost.push(self.list[k].id);
            }
        }
        if self.ctx.is_device_lost() || self.ctx.abandoned() || lost.contains(&self.list[0].id) {
            return self.renew();
        }
        for id in lost {
            app.window_lost(id);
        }
        Ok(())
    }
    fn paint(&mut self, app: &mut Studio, fonts: &paint::Fonts, k: usize, wait: bool) -> bool {
        if !self.enter(k) {
            return false;
        }
        if self.list[k].surface.is_none() {
            self.list[k].surface = render_target(&mut self.ctx, self.list[k].size).ok();
        }
        let g = &mut self.list[k];
        let Some(surface) = &mut g.surface else {
            return false;
        };
        // A window that nobody sees would hold up the others. Wayland shows
        // whole pictures only, so none has to wait.
        let wait = wait && !self.wayland;
        if g.waits != Some(wait) {
            let _ = self.video.gl_set_swap_interval(i32::from(wait));
            g.waits = Some(wait);
        }
        let v = &g.view;
        let canvas = surface.canvas();
        canvas.clear(skia_safe::Color::BLACK);
        paint::forget_caret();
        let top = g.size.1 as f32 - (v.height * v.sy).round();
        canvas.save();
        canvas.translate((0., top));
        canvas.scale((v.sx, v.sy));
        app.window_paint(g.id, canvas, fonts, (v.sx, v.sy), (v.width, v.height));
        if app.window_focus() == g.id && app.typing() {
            if let Some(r) = paint::draft(canvas, fonts, (v.sx, v.sy), v.width, &self.draft) {
                let per = g.size.0 as f32 / g.window.size().0.max(1) as f32;
                let to = |n: f32| (n / per).round() as i32;
                let (w, h) = (to(r.width()).max(1), to(r.height()).max(1));
                let r = Rect::new(to(r.left), to(r.top), w as u32, h as u32);
                self.video.text_input().set_rect(r);
            }
        }
        canvas.restore();
        if let Some(bar) = &g.bar {
            canvas.save();
            canvas.scale((g.dense, g.dense));
            let mut d = paint::Draw {
                canvas,
                fonts,
                hits: &mut vec![],
                sx: g.dense,
                sy: g.dense,
            };
            let wide = g.size.0 as f32 / g.dense;
            frame::draw(&mut d, bar, &g.title, wide, g.mouse);
            canvas.restore();
        }
        self.ctx.flush_and_submit();
        g.window.gl_swap_window();
        true
    }
    /// The graphics driver has lost the context. Begin again with a new one.
    fn renew(&mut self) -> Result<()> {
        eprintln!("The OpenGL context was lost and is made again");
        for g in &mut self.list {
            g.surface = None;
            g.waits = None;
        }
        self.ctx.abandon();
        let (gl, ctx) = context(&self.video, &self.list[0].window)?;
        // The old one goes first, as it belongs to a context that is gone.
        self.ctx = ctx;
        self.gl = gl;
        self.current = self.list[0].window.id();
        Ok(())
    }
}

impl Drop for Screens {
    fn drop(&mut self) {
        self.enter(0);
        self.list.iter_mut().for_each(|g| g.surface = None);
    }
}

// ----------------------------------------------------------- marked words

/// Older SDL libraries do not have these, so they are looked up.
mod selection {
    use sdl2::sys;
    use std::ffi::{c_char, c_int, c_void, CStr, CString};

    extern "C" {
        fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
    }
    fn find(name: &CStr) -> Option<*mut c_void> {
        // SAFETY: looks among the libraries that are loaded, SDL being one.
        let f = unsafe { dlsym(std::ptr::null_mut(), name.as_ptr()) };
        (!f.is_null()).then_some(f)
    }
    pub fn get() -> String {
        let Some(f) = find(c"SDL_GetPrimarySelectionText") else {
            return String::new();
        };
        // SAFETY: the signature is that of SDL. The text is ours to free.
        unsafe {
            let f = std::mem::transmute::<*mut c_void, unsafe extern "C" fn() -> *mut c_char>(f);
            let text = f();
            if text.is_null() {
                return String::new();
            }
            let out = CStr::from_ptr(text).to_string_lossy().into_owned();
            sys::SDL_free(text.cast());
            out
        }
    }
    pub fn set(words: &str) {
        let Ok(words) = CString::new(words) else {
            return;
        };
        if let Some(f) = find(c"SDL_SetPrimarySelectionText") {
            type Set = unsafe extern "C" fn(*const c_char) -> c_int;
            // SAFETY: the signature is that of SDL, which copies the text.
            unsafe { std::mem::transmute::<*mut c_void, Set>(f)(words.as_ptr()) };
        }
    }
}

// --------------------------------------------------------- what can be seen

/// SDL does not say when a window is behind others. X11 does, where no
/// compositor keeps every window whole. Loaded at run time, and missed by
/// nobody where it is not there.
struct Sight {
    display: *mut c_void,
    select: Select,
    flush: Ask,
    pending: Ask,
    next: Next,
}
type Select = unsafe extern "C" fn(*mut c_void, c_ulong, c_long) -> c_int;
type Ask = unsafe extern "C" fn(*mut c_void) -> c_int;
type Next = unsafe extern "C" fn(*mut c_void, *mut [c_long; 24]) -> c_int;
const VISIBILITY: c_int = 15;
const VISIBILITY_MASK: c_long = 1 << 16;
const FULLY_COVERED: c_int = 2;

type Handler = unsafe extern "C" fn(*mut c_void, *mut c_void) -> c_int;
/// The connection whose errors are no harm, and who hears about the others.
static OWN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static BEFORE: std::sync::OnceLock<Option<Handler>> = std::sync::OnceLock::new();
/// A window may be gone before it could be asked about.
unsafe extern "C" fn stale(display: *mut c_void, error: *mut c_void) -> c_int {
    if display as usize == OWN.load(std::sync::atomic::Ordering::Relaxed) {
        return 0;
    }
    match BEFORE.get() {
        Some(Some(f)) => f(display, error),
        _ => 0,
    }
}
impl Sight {
    fn open(video: &VideoSubsystem) -> Option<Self> {
        if video.current_video_driver() != "x11" {
            return None;
        }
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
            let open: unsafe extern "C" fn(*const c_char) -> *mut c_void =
                std::mem::transmute(find(c"XOpenDisplay")?);
            let handle: unsafe extern "C" fn(Handler) -> Option<Handler> =
                std::mem::transmute(find(c"XSetErrorHandler")?);
            let s = Self {
                select: std::mem::transmute::<*mut c_void, Select>(find(c"XSelectInput")?),
                flush: std::mem::transmute::<*mut c_void, Ask>(find(c"XFlush")?),
                pending: std::mem::transmute::<*mut c_void, Ask>(find(c"XPending")?),
                next: std::mem::transmute::<*mut c_void, Next>(find(c"XNextEvent")?),
                display: open(std::ptr::null()),
            };
            if s.display.is_null() {
                return None;
            }
            OWN.store(s.display as usize, std::sync::atomic::Ordering::Relaxed);
            BEFORE.get_or_init(|| handle(stale));
            Some(s)
        }
    }
    /// The number X11 has for a window, or zero.
    fn name(window: &Window) -> c_ulong {
        x11_window(window).unwrap_or(0) as c_ulong
    }
    fn watch(&mut self, window: &Window) {
        let id = Self::name(window);
        if id != 0 {
            // SAFETY: the display is open. A window that is gone is no error.
            unsafe {
                (self.select)(self.display, id, VISIBILITY_MASK);
                (self.flush)(self.display);
            }
        }
    }
    /// Windows that were covered or uncovered since the last time.
    fn news(&mut self) -> Vec<(c_ulong, bool)> {
        #[repr(C)]
        struct Visibility {
            kind: c_int,
            serial: c_ulong,
            sent: c_int,
            display: *mut c_void,
            window: c_ulong,
            state: c_int,
        }
        let mut out = vec![];
        // SAFETY: an event of this kind has this layout, within the 24 longs
        // that Xlib reserves for any of them.
        unsafe {
            while (self.pending)(self.display) > 0 {
                let mut event = [0; 24];
                (self.next)(self.display, &mut event);
                let v = &*std::ptr::from_ref(&event).cast::<Visibility>();
                if v.kind == VISIBILITY {
                    out.push((v.window, v.state == FULLY_COVERED));
                }
            }
        }
        out
    }
}

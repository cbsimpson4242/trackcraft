// SPDX-License-Identifier: GPL-3.0-or-later
//! The windows of the program on the displays. `Studio` says which there are,
//! where they go and what is drawn in them. They share one OpenGL context, so
//! fonts and pictures are uploaded once.
use crate::{
    fit_window, paint, render_target,
    studio::{
        displays::{Place, Screen},
        plug_windows::x11_window,
        Studio,
    },
    Viewport,
};
use anyhow::{anyhow, Context, Result};
use sdl2::{
    event::{Event, WindowEvent},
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
            || self.flags(sys::SDL_WindowFlags::SDL_WINDOW_MINIMIZED)
    }
    fn place(&self) -> Place {
        let (x, y) = self.window.position();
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
            self.window
                .set_position(WindowPos::Positioned(p.x), WindowPos::Positioned(p.y));
        }
        if p.maximised && !p.full {
            self.window.maximize();
        }
        if p.full {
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
    /// The window whose surface is drawn to now.
    current: u32,
}
fn context(video: &VideoSubsystem, window: &Window) -> Result<(GLContext, gpu::DirectContext)> {
    let gl = window
        .gl_create_context()
        .map_err(|e| anyhow!("OpenGL 3.3 required: {e}"))?;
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

impl Screens {
    /// Opens the windows of the last time, or the first one.
    pub fn open(video: &VideoSubsystem, app: &mut Studio) -> Result<Self> {
        let window = Self::window(video)?;
        let (gl, ctx) = context(video, &window)?;
        let mut s = Self {
            list: vec![],
            ctx,
            gl,
            video: video.clone(),
            sight: Sight::open(video),
            current: 0,
        };
        app.windows_start(displays(video));
        s.add(app, app.window_ids()[0], window)?;
        s.follow(app)?;
        s.tell(app);
        Ok(s)
    }
    fn window(video: &VideoSubsystem) -> Result<Window> {
        let (w, h) = video
            .display_usable_bounds(0)
            .map(|b| (b.width().min(1440), b.height().saturating_sub(52).min(900)))
            .unwrap_or((1280, 800));
        Ok(video
            .window("TrackCraft • Skia Studio", w, h)
            .position_centered()
            .resizable()
            .allow_highdpi()
            .opengl()
            .build()?)
    }
    fn add(&mut self, app: &mut Studio, id: u32, window: Window) -> Result<()> {
        let size = window.drawable_size();
        window.gl_make_current(&self.gl).map_err(|e| anyhow!(e))?;
        self.current = window.id();
        self.ctx.reset(None);
        let surface = render_target(&mut self.ctx, size)?;
        if let Some(s) = &mut self.sight {
            s.watch(&window);
        }
        let least = app.window_least().unwrap_or(crate::LEAST);
        let mut g = Glass {
            id,
            view: Viewport::least(window.size(), size, app.fixed_scale(), least),
            surface: Some(surface),
            size,
            title: String::new(),
            fixed: None,
            least,
            waits: None,
            covered: false,
            plain: None,
            window,
        };
        let there = room(&self.video, &g.window);
        fit_window(&mut g.window, app.fixed_scale(), there, least);
        g.fixed = app.fixed_scale();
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
            self.list.retain(|g| want.contains(&g.id));
        }
        for id in want {
            if self.list.iter().any(|g| g.id == id) {
                continue;
            }
            changed = true;
            let opened = Self::window(&self.video).and_then(|w| self.add(app, id, w));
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
        for g in &mut self.list {
            if let Some(p) = app.window_go(g.id) {
                changed = true;
                g.go(p);
            }
            if g.fixed != fixed || g.least != least {
                (g.fixed, g.least) = (fixed, least);
                let there = room(&self.video, &g.window);
                fit_window(&mut g.window, fixed, there, least);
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
        app.main_window(x11_window(self.sdl(focus)));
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
        for g in &mut self.list {
            let next = g.window.drawable_size();
            if next.0 > 0 && next.1 > 0 && next != g.size {
                g.size = next;
                // Made again when it is drawn.
                g.surface = None;
                changed = true;
            }
            let view = Viewport::least(g.window.size(), g.size, g.fixed, g.least);
            changed |= view.scale != g.view.scale;
            g.view = view;
            app.window_scaled(g.id, g.view.scale);
            app.window_hidden(g.id, g.hidden());
            let place = g.place();
            if !place.maximised && !place.full {
                g.plain = Some(place);
            }
            app.window_placed(g.id, place);
        }
        changed
    }
    /// The window an event is about, with its scale and size. One that is
    /// clicked, typed into or dropped on gets the keys.
    pub fn aim(&mut self, app: &mut Studio, e: &Event) -> (u32, f32, f32, f32) {
        let at = e.get_window_id().and_then(|id| self.at(id));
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
        }
        (g.id, g.view.scale, g.view.width, g.view.height)
    }
    /// The window as SDL knows it.
    pub fn sdl(&self, id: u32) -> &Window {
        let g = self.list.iter().find(|g| g.id == id);
        &g.unwrap_or(&self.list[0]).window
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
        if g.waits != Some(wait) {
            let _ = self.video.gl_set_swap_interval(i32::from(wait));
            g.waits = Some(wait);
        }
        let v = &g.view;
        let canvas = surface.canvas();
        canvas.clear(skia_safe::Color::BLACK);
        canvas.save();
        canvas.scale((v.sx, v.sy));
        app.window_paint(g.id, canvas, fonts, (v.sx, v.sy), (v.width, v.height));
        canvas.restore();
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

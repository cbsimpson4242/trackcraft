// SPDX-License-Identifier: GPL-3.0-or-later
//! TrackCraft desktop, sharing session and audio modules with Classic.
mod audio;
#[path = "../../skia-studio/src/bridge.rs"]
mod bridge;
#[path = "../../skia-studio/src/carry.rs"]
mod carry;
#[path = "../../skia-studio/src/display/mod.rs"]
mod display;
#[path = "../../skia-studio/src/paint.rs"]
mod paint;
#[path = "../../skia-studio/src/screens.rs"]
mod screens;
mod session;
#[path = "../../skia-studio/src/stop.rs"]
mod stop;
#[path = "../../skia-studio/src/studio.rs"]
mod studio;
#[path = "../../skia-studio/src/theme.rs"]
mod theme;
#[path = "../../skia-studio/src/touch.rs"]
mod touch;
#[path = "../../skia-studio/src/workspace.rs"]
mod workspace;
use anyhow::{anyhow, Context, Result};
use bridge::Action;
use sdl2::{
    event::{Event, WindowEvent},
    keyboard::Mod,
    messagebox::{show_simple_message_box, MessageBoxFlag},
    mouse::{Cursor, MouseButton, SystemCursor},
    rect::Rect,
    video::{GLProfile, Window, WindowPos},
    VideoSubsystem,
};
use skia_safe::{gpu, ColorType, Surface};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use studio::{
    arrange, inspector,
    keymap::{Chord, Keymap},
    mixer, pace,
    roll::Pointer,
    Studio,
};

/// SDL reports window coordinates for input but framebuffer pixels for OpenGL.
/// Use the same per-axis scale for the canvas and all physical pixel alignment.
struct Viewport {
    width: f32,
    height: f32,
    scale: f32,
    sx: f32,
    sy: f32,
}

/// Smallest size of the interface at a scale of one.
const LEAST: (f32, f32) = (1160., 740.);
/// Smallest window without a fixed scale. Everything is drawn smaller then.
const SMALLEST: (u32, u32) = (860, 560);

impl Viewport {
    #[cfg(test)]
    fn new(window: (u32, u32), drawable: (u32, u32)) -> Self {
        Self::scaled(window, drawable, None)
    }
    #[cfg(test)]
    fn scaled(window: (u32, u32), drawable: (u32, u32), fixed: Option<f32>) -> Self {
        Self::least(window, drawable, fixed, LEAST)
    }
    /// `fixed` is the scale the user has chosen. It gives way where the window
    /// is too small for it, as nothing may fall off the edge. `least` is the
    /// smallest size of the interface at a scale of one.
    #[cfg(test)]
    fn least(
        window: (u32, u32),
        drawable: (u32, u32),
        fixed: Option<f32>,
        least: (f32, f32),
    ) -> Self {
        let (w, h) = (window.0.max(1) as f32, window.1.max(1) as f32);
        let scale = Self::room((w, h), fixed, least);
        let (width, height) = (w / scale, h / scale);
        Self {
            width,
            height,
            scale,
            sx: drawable.0 as f32 / width,
            sy: drawable.1 as f32 / height,
        }
    }
    /// The scale that a window with so many points has room for.
    fn room((w, h): (f32, f32), fixed: Option<f32>, least: (f32, f32)) -> f32 {
        let most = (w / least.0).min(h / least.1);
        match fixed {
            Some(s) => s.min(most).max(0.1),
            None => most.clamp(0.1, (w / 1440.).min(h / 900.).max(1.)),
        }
    }
}

fn render_target(ctx: &mut gpu::DirectContext, size: (u32, u32)) -> Result<Surface> {
    let info = gpu::gl::FramebufferInfo {
        fboid: 0,
        format: gpu::gl::Format::RGBA8.into(),
        ..Default::default()
    };
    let rt = gpu::backend_render_targets::make_gl((size.0 as i32, size.1 as i32), 0, 8, info);
    gpu::surfaces::wrap_backend_render_target(
        ctx,
        &rt,
        gpu::SurfaceOrigin::BottomLeft,
        ColorType::RGBA8888,
        None,
        None,
    )
    .context("No Skia OpenGL surface")
}
/// Keep the window as large as a fixed scale needs, as far as there is a screen
/// for it. It grows at once if it is smaller. `unit` is how many units of SDL
/// make a point.
fn fit_window(
    window: &mut Window,
    fixed: Option<f32>,
    room: Option<Rect>,
    all: (f32, f32),
    unit: f32,
) {
    let want = |least: f32, small: u32, most: Option<u32>| {
        let small = (small as f32 * unit).ceil() as u32;
        let n = fixed.map_or(small, |s| (least * s * unit).ceil() as u32);
        n.min(most.unwrap_or(n))
            .max(small.min(most.unwrap_or(small)))
    };
    let w = want(all.0, SMALLEST.0, room.map(|r| r.width()));
    let h = want(all.1, SMALLEST.1, room.map(|r| r.height()));
    // Only a window that a program refuses to shrink would fail here.
    let (now_w, now_h) = window.size();
    let _ = window.set_minimum_size(w, h);
    if now_w < w || now_h < h {
        let (w, h) = (now_w.max(w), now_h.max(h));
        let _ = window.set_size(w, h);
        if let Some(r) = room {
            // Grown at its lower right corner, it may reach past the screen.
            let back = |at: i32, len: u32, from: i32, most: u32| {
                at.min(from + most as i32 - len as i32).max(from)
            };
            let (x, y) = window.position();
            let x = back(x, w, r.x(), r.width());
            let y = back(y, h, r.y(), r.height());
            window.set_position(WindowPos::Positioned(x), WindowPos::Positioned(y));
        }
    }
}
fn report(app: &mut Studio, r: Result<()>) {
    if let Err(e) = r {
        eprintln!("{e:#}");
        app.status = format!("{e:#}");
        app.access_fail(&format!("{e:#}"));
    }
}
/// Open the windows on the display system that suits, or on the other one if
/// that fails.
fn open_display(sdl: &sdl2::Sdl, app: &mut Studio) -> Result<(VideoSubsystem, screens::Screens)> {
    let (facts, known) = display::look(app.display_wish());
    let plan = display::choose::plan(&facts);
    let (opened, outcome) = display::choose::first(plan, |system| {
        display::prepare(system, &known);
        let video = sdl.video().map_err(|e| anyhow!(e))?;
        let attrs = video.gl_attr();
        attrs.set_context_profile(GLProfile::Core);
        attrs.set_context_version(3, 3);
        attrs.set_alpha_size(8);
        attrs.set_stencil_size(8);
        attrs.set_double_buffer(true);
        let screens = screens::Screens::open(&video, app, &known)?;
        Ok((video, screens))
    })?;
    for (system, e) in &outcome.failed {
        eprintln!("Display: {} did not open a window: {e}", system.name());
    }
    eprintln!(
        "Display: {}, because {}",
        outcome.system.name(),
        outcome.why
    );
    app.display_opened(outcome);
    Ok(opened)
}
fn run(path: Option<PathBuf>) -> Result<()> {
    display::introduce();
    let mut app = Studio::new(path.as_deref())?;
    let folder = |name| std::env::var_os(name).map(PathBuf::from);
    let keys = Keymap::place(folder("XDG_CONFIG_HOME"), folder("HOME"));
    app.load_control(keys.as_ref().and_then(|p| Some(p.parent()?.to_owned())));
    app.load_settings(keys.as_ref().map(|p| p.with_file_name("settings.json")));
    let home = folder("HOME").filter(|p| p.is_absolute());
    let place = |name, usual: &str| {
        let own = folder(name).filter(|p| p.is_absolute());
        own.or_else(|| Some(home.as_ref()?.join(usual)))
    };
    app.open_browser(
        keys.as_ref().and_then(|p| Some(p.parent()?.to_owned())),
        place("XDG_DATA_HOME", ".local/share"),
        place("XDG_CACHE_HOME", ".cache"),
        home.as_ref().map(|h| h.join("Music/TrackCraft/Skia")),
    );
    app.load_start(place("XDG_CACHE_HOME", ".cache"));
    app.load_outgoing(place("XDG_CACHE_HOME", ".cache"));
    app.open_shelf(
        keys.as_ref().map(|p| p.with_file_name("projects.json")),
        path.is_none(),
    );
    let config = folder("XDG_CONFIG_HOME").filter(|p| p.is_absolute());
    let config = config.or_else(|| Some(home.as_ref()?.join(".config")));
    app.find_music(config.as_deref(), home.as_deref());
    app.load_engine(keys.as_ref().map(|p| p.with_file_name("engine.json")));
    app.load_audio(keys.as_ref().map(|p| p.with_file_name("audio.json")));
    app.load_listening(keys.as_ref().map(|p| p.with_file_name("listening.json")));
    app.load_sync(keys.as_ref().map(|p| p.with_file_name("sync.json")));
    app.open_journal(keys.as_ref().map(|p| p.with_file_name("running")));
    app.load_keys(keys);
    app.help_welcome();
    touch::feed::prepare();
    stop::listen();
    let sdl = sdl2::init().map_err(|e| anyhow!(e))?;
    let (video, mut screens) = open_display(&sdl, &mut app)?;
    app.look_for_plugins();
    let wake = screens::waker(&sdl)?;
    let mut carrier = carry::Carrier::open(&screens, wake.clone());
    app.access_start(studio::access::bus::session(), wake);
    let fonts = paint::Fonts::new()?;
    let cursors = [
        SystemCursor::Arrow,
        SystemCursor::Hand,
        SystemCursor::SizeWE,
        SystemCursor::SizeNS,
        SystemCursor::SizeAll,
        SystemCursor::Crosshair,
    ]
    .map(|k| Cursor::from_system(k).ok());
    let mut current = 0;
    let mut pump = sdl.event_pump().map_err(|e| anyhow!(e))?;
    touch::feed::listen();
    let mut redraw = true;
    let mut last = Instant::now();
    let mut script = touch::replay::Replay::wanted();
    let mut ending = false;
    let text_input = video.text_input();
    text_input.stop();
    // The last key was a shortcut, whatever is held by the time its text comes.
    let mut shortcut = false;
    let mut hold = display::input::Hold::default();
    let mut drops = display::input::Drops::default();
    loop {
        if app.typing() != text_input.is_active() {
            if app.typing() {
                text_input.start()
            } else {
                text_input.stop()
            }
        }
        // A field that opens from here on gets no text for the keys at hand.
        let deaf = !app.typing();
        redraw |= screens.follow(&mut app)?;
        let mut events = Vec::new();
        if !redraw && !app.animating() {
            let often = app.busy() || app.in_session();
            let most = match app.attends() {
                true => studio::control::stir::OFTEN,
                false if often => 50,
                false => 350,
            };
            let script = script.as_ref().map(|s| s.rest(touch::feed::now()).as_millis() as u32);
            if let Some(e) = pump.wait_event_timeout(script.unwrap_or(most).clamp(1, most)) {
                events.push(e)
            }
        }
        events.extend(pump.poll_iter());
        redraw |= screens.measure(&mut app);
        events.retain(|e| !screens.title(e));
        // The pointer is back from a drag that brought files.
        let back = |e: &Event| matches!(e, Event::MouseMotion { .. });
        for file in drops.take(events.iter().any(back), Instant::now()) {
            let (x, y) = screens.pointer(app.window_focus());
            let r = app.window_drop(x, y, &file);
            report(&mut app, r);
            redraw = true;
        }
        let focus = app.window_focus();
        let glass = screens.glass(&mut app, focus);
        if let Some(s) = &mut script {
            for c in s.due(touch::feed::now()) {
                redraw = true;
                if !touch::replay::push(&c, glass) {
                    let r = app.touch(c);
                    report(&mut app, r);
                }
            }
        }
        for e in events {
            redraw = true;
            let (id, spot, width, height) = screens.aim(&mut app, &e);
            let m = sdl.keyboard().mod_state();
            app.modifiers(
                m.intersects(Mod::LSHIFTMOD | Mod::RSHIFTMOD),
                m.intersects(Mod::LCTRLMOD | Mod::RCTRLMOD),
                m.intersects(Mod::LALTMOD | Mod::RALTMOD),
            );
            let fed = touch::feed::read(&e, (width, height), touch::feed::screen);
            if let sdl2::event::Event::FingerDown { .. } = e {
                screens.glass(&mut app, id);
            }
            app.touch_heard(&e, fed);
            let r = match e {
                // The panels of another window come back to the main one.
                Event::Window {
                    win_event: WindowEvent::Close,
                    ..
                } if id != app.window_ids()[0] => app.window_close(id),
                _ if fed == touch::feed::Fed::Nothing => Ok(()),
                _ if matches!(fed, touch::feed::Fed::Contact(_)) => app.touch_fed(fed),
                Event::Quit { .. }
                | Event::Window {
                    win_event: WindowEvent::Close,
                    ..
                } => {
                    // Asks about unsaved projects first.
                    app.window_enter(app.window_ids()[0]);
                    app.quit().map(|_| ())
                }
                // Alt with a key is a shortcut. AltGr, on the right, types.
                Event::TextInput { text, .. }
                    if app.typing() && !shortcut && !m.intersects(Mod::LALTMOD | Mod::LCTRLMOD) =>
                {
                    screens.compose("");
                    app.type_text(&text)
                }
                // Not yet text: an input method still puts it together.
                Event::TextEditing { text, .. } => {
                    screens.compose(if app.typing() { &text } else { "" });
                    Ok(())
                }
                // Our own files, let go over our own windows.
                Event::DropFile { ref filename, .. }
                    if carrier.swallows(&app, Path::new(filename)) =>
                {
                    Ok(())
                }
                Event::DropFile { filename, .. } if screens.wayland() => {
                    drops.add(filename.into(), Instant::now());
                    Ok(())
                }
                Event::DropFile { filename, .. } => {
                    // No motion is reported while something is dragged in.
                    let (x, y) = screens.pointer(id);
                    app.window_drop(x, y, Path::new(&filename))
                }
                // Every key goes through the registry in studio/commands.rs.
                // Letters that play notes are taken by their place instead.
                Event::KeyDown {
                    keycode,
                    scancode,
                    keymod: m,
                    repeat,
                    ..
                } => {
                    // As it was with this key, not as it is by now.
                    let held = Mod::LCTRLMOD | Mod::RCTRLMOD | Mod::LALTMOD | Mod::RALTMOD;
                    if app.commenting() {
                        // A paste may be about words from another program.
                        let there = video.clipboard().clipboard_text();
                        app.borrow_text(there.unwrap_or_default());
                    }
                    shortcut = m.intersects(Mod::LALTMOD | Mod::LCTRLMOD);
                    match keycode {
                        _ if app.piano_key(scancode, true, repeat, m.intersects(held)) => Ok(()),
                        Some(key) => {
                            let early = display::input::early(key, m);
                            let early = early.filter(|_| deaf && app.typing());
                            let r = app.window_key(Chord::of(key, m), repeat);
                            match early.filter(|_| r.is_ok() && app.typing()) {
                                Some(text) => app.type_text(&text),
                                None => r,
                            }
                        }
                        None => Ok(()),
                    }
                }
                Event::KeyUp {
                    keycode, scancode, ..
                } => {
                    shortcut = false;
                    app.piano_key(scancode, false, false, false);
                    app.window_key_up(keycode)
                }
                // Two fingers on a touch screen or pad that reports them.
                Event::MultiGesture { x, y, d_dist, .. } => {
                    app.window_pinch(x * width, y * height, (d_dist * 5.).exp())
                }
                Event::MouseButtonDown {
                    mouse_btn: MouseButton::Right,
                    x,
                    y,
                    ..
                } => {
                    let (x, y) = spot.at(x as f32, y as f32);
                    app.window_secondary(x, y)
                }
                // Marked words go into text, as in other programs.
                Event::MouseButtonDown {
                    mouse_btn: MouseButton::Middle,
                    ..
                } if app.typing() => {
                    let words = screens.primary();
                    app.type_words(&words)
                }
                Event::MouseButtonDown {
                    mouse_btn: MouseButton::Middle,
                    x,
                    y,
                    ..
                } if !app.overlay() && !app.browser_over() => {
                    sdl.mouse().capture(true);
                    let (x, y) = spot.at(x as f32, y as f32);
                    app.window_middle(x, y)
                }
                Event::MouseWheel { y, .. } if app.commenting() => {
                    app.comment_wheel(y as f32);
                    Ok(())
                }
                Event::MouseWheel {
                    x,
                    y,
                    precise_x,
                    precise_y,
                    mouse_x,
                    mouse_y,
                    ..
                } => {
                    let at = spot.at(mouse_x as f32, mouse_y as f32);
                    let smooth = app.wheel_smooth(id, at);
                    let exact = (precise_x, precise_y);
                    match display::input::wheel((x, y), exact, smooth) {
                        Some(by) => app.window_wheel(id, at, by),
                        None => Ok(()),
                    }
                }
                Event::MouseButtonDown {
                    mouse_btn: MouseButton::Left,
                    x,
                    y,
                    clicks,
                    ..
                } => {
                    sdl.mouse().capture(true);
                    app.wave_clicks(clicks);
                    let (px, py) = spot.at(x as f32, y as f32);
                    let r = app.window_press(px, py);
                    if app.turning() && screens.holds(&app) {
                        hold.ready((x as f32, y as f32));
                    }
                    r
                }
                Event::MouseMotion {
                    x, y, xrel, yrel, ..
                } => {
                    let by = (xrel as f32, yrel as f32);
                    let lock = || screens.lock(id, &sdl.mouse());
                    let (x, y) = hold.moved((x as f32, y as f32), by, lock);
                    let at = (x, y);
                    let (x, y) = spot.at(x, y);
                    if !app.out_away() {
                        app.window_motion(id, x, y);
                    }
                    carrier.moved(&mut app, &screens, id, at);
                    Ok(())
                }
                Event::Window {
                    win_event: WindowEvent::FocusLost,
                    ..
                } if app.window_held_beside(id) || app.out_holds() => {
                    app.piano_blur();
                    Ok(())
                }
                Event::MouseButtonUp {
                    mouse_btn: MouseButton::Left,
                    x,
                    y,
                    ..
                } if carrier.up(&mut app, &screens, id, (x as f32, y as f32)) => {
                    sdl.mouse().capture(false);
                    Ok(())
                }
                Event::MouseButtonUp {
                    mouse_btn: MouseButton::Left | MouseButton::Middle,
                    ..
                }
                | Event::Window {
                    win_event: WindowEvent::FocusLost,
                    ..
                } => {
                    if matches!(e, Event::Window { .. }) {
                        app.piano_blur();
                        let r = app.touch_lost();
                        report(&mut app, r);
                    }
                    sdl.mouse().capture(false);
                    let r = app.window_release();
                    if let Some(at) = hold.end() {
                        screens.unlock(id, &sdl.mouse(), at);
                        let (x, y) = spot.at(at.0, at.1);
                        app.window_motion(id, x, y);
                    }
                    screens.mark(app.marked_words());
                    r
                }
                _ => Ok(()),
            };
            report(&mut app, r)
        }
        if let Some(text) = app.lent() {
            // Without a clipboard the words stay in this program.
            let _ = video.clipboard().set_clipboard_text(&text);
        }
        // They wait a moment for the pointer, and not for the next event.
        redraw |= drops.waiting();
        ending |= stop::asked();
        if ending {
            match app.stop() {
                Ok(true) => break,
                // Something is being written, and will be done soon.
                Ok(false) => {}
                Err(e) => {
                    // The next signal ends it all the same.
                    ending = false;
                    report(&mut app, Err(e));
                    redraw = true;
                }
            }
        }
        if app.finished() {
            break;
        }
        app.window_under();
        let cursor = match app.hover {
            _ if app.any_pointer().is_some() => match app.any_pointer() {
                Some(Pointer::Hand) => 1,
                Some(Pointer::Resize) => 2,
                Some(Pointer::Level) => 3,
                Some(Pointer::Move) => 4,
                Some(Pointer::Draw) => 5,
                Some(Pointer::Arrow) | None => 0,
            },
            Some(
                Action::Left(..)
                | Action::Right(..)
                | Action::FadeIn(..)
                | Action::FadeOut(..)
                | Action::Pan(_),
            ) => 2,
            Some(
                Action::Resize
                | Action::Volume(_)
                | Action::Master
                | Action::Amount(_)
                | Action::Feedback(_)
                | Action::Mix(_),
            ) => 3,
            Some(Action::Clip(..)) => 4,
            Some(Action::Seek) => 5,
            Some(
                Action::Inspect(inspector::Part::Edge)
                | Action::Arrange(arrange::Part::Edge(_))
                | Action::Help(studio::help::Part::Edge),
            ) => 2,
            Some(
                Action::Arrange(arrange::Part::Height(_)) | Action::Strip(mixer::Part::Volume(_)),
            ) => 3,
            Some(Action::Arrange(arrange::Part::Time)) => 5,
            Some(Action::Tempo(pace::Part::Speed)) => 3,
            Some(Action::Tempo(pace::Part::Strip)) => 0,
            Some(
                Action::Arrange(arrange::Part::Field | arrange::Part::Flags)
                | Action::Inspect(inspector::Part::Panel)
                | Action::Strip(mixer::Part::Master),
            ) => 0,
            Some(Action::Grid(studio::launch::Part::Area)) => 0,
            Some(Action::Help(part)) => part.pointer(),
            Some(Action::Sampler(part)) => part.pointer(),
            Some(Action::Overlay(bridge::Spot::Backdrop | bridge::Spot::Panel)) => 0,
            Some(Action::Library(
                studio::browser::Part::Backdrop | studio::browser::Part::Panel,
            )) => 0,
            Some(_) => 1,
            None => 0,
        };
        app.window_back();
        if current != cursor {
            if let Some(c) = &cursors[cursor] {
                c.set()
            }
            current = cursor;
        }
        redraw |= app.animating() || app.busy() || app.in_session();
        redraw |= app.access_tick();
        let r = app.touch_tick(touch::feed::now());
        report(&mut app, r);
        let r = app.tick();
        report(&mut app, r);
        while let Some(r) = carrier.news(&mut app, &screens) {
            report(&mut app, r);
            redraw = true;
        }
        redraw |= carrier.turn(&mut app, &screens, &fonts);
        if !redraw {
            app.access_show(screens.active(), false);
            continue;
        }
        let remaining = Duration::from_millis(16).saturating_sub(last.elapsed());
        if !remaining.is_zero() {
            std::thread::sleep(remaining)
        }
        last = Instant::now();
        screens.draw(&mut app, &fonts)?;
        app.access_show(screens.active(), true);
        redraw = false;
    }
    // It uses the connection of the windows.
    carrier.close();
    Ok(())
}
fn main() {
    if audio::plugins::run_helper() {
        return;
    }
    if let Err(e) = run(std::env::args_os().nth(1).map(PathBuf::from)) {
        eprintln!("{e:#}");
        let _ = show_simple_message_box(
            MessageBoxFlag::ERROR,
            "TrackCraft Skia",
            &format!("{e:#}"),
            None,
        );
        std::process::exit(1)
    }
}

#[cfg(test)]
mod pixel_tests {
    use super::*;
    use sdl2::keyboard::Keycode as K;
    use skia_safe::{surfaces, Color};
    use studio::{
        clip,
        envelope::{Key as CurveKey, Part as CurvePart},
    };

    mod modulators;
    mod sampler;

    #[test]
    fn input_and_rendering_agree_across_display_densities() {
        for (window, drawable) in [
            ((1440, 900), (1440, 900)),
            ((1440, 900), (2880, 1800)),
            ((1024, 640), (1280, 800)),
            ((1537, 937), (1921, 1171)),
            ((1896, 1030), (1896, 1030)),
        ] {
            let v = Viewport::new(window, drawable);
            for (length, pixels, logical, density) in [
                (window.0, drawable.0, v.width, v.sx),
                (window.1, drawable.1, v.height, v.sy),
            ] {
                let physical = pixels as f32;
                assert!((logical * density - physical).abs() < 0.001);
                let input = length as f32 * 0.75;
                assert!((input / v.scale * density - physical * 0.75).abs() < 0.001);
            }
        }
    }

    /// A scale the user has chosen: honoured where there is room, and crisp.
    #[test]
    fn fixed_scales_fit_the_window_and_stay_sharp() -> Result<()> {
        let fonts = paint::Fonts::new()?;
        for percent in &studio::settings::SCALES[1..] {
            let s = *percent as f32 / 100.;
            let need = ((LEAST.0 * s).ceil() as u32, (LEAST.1 * s).ceil() as u32);
            for (window, density) in [(need, 1), ((need.0 + 333, need.1 + 71), 1), (need, 2)] {
                let v = Viewport::scaled(window, (window.0 * density, window.1 * density), Some(s));
                assert!((v.scale - s).abs() < 1e-3, "{percent}% is {}", v.scale);
                assert!(v.width >= LEAST.0 - 0.5 && v.height >= LEAST.1 - 0.5);
                assert!((v.sx - s * density as f32).abs() < 0.01);
            }
            // Too small a window shows it as large as nothing is lost.
            let v = Viewport::scaled((1160, 740), (1160, 740), Some(s));
            assert!(v.width >= LEAST.0 - 0.5 && v.scale <= 1.001);

            // Rules are whole pixels, and the stems of letters fill rows.
            let mut surface = surfaces::raster_n32_premul((160, 160)).unwrap();
            let canvas = surface.canvas();
            canvas.clear(Color::BLACK);
            canvas.scale((s, s));
            let mut hits = vec![];
            let mut draw = paint::Draw {
                canvas,
                fonts: &fonts,
                hits: &mut hits,
                sx: s,
                sy: s,
            };
            draw.rect(4.3, 0., 1., 9., 0., 0xffffff);
            draw.rect(20., 3.7, 20., 1., 0., 0xffffff);
            draw.text(2., 25.3, 11., "EEEEE", 0xffffff);
            let pixels = surface.peek_pixels().unwrap();
            let bright = |x: i32, y: i32| pixels.get_color((x, y)).r();
            let (mut across, mut down) = (0, 0);
            for i in 0..(9. * s) as i32 {
                let c = bright(i, (6. * s) as i32);
                assert!(c == 0 || c == 255, "{percent}%: a grey rule");
                across += u32::from(c == 255);
                let c = bright((30. * s) as i32, i);
                assert!(c == 0 || c == 255, "{percent}%: a grey rule");
                down += u32::from(c == 255);
            }
            let whole = (s - 0.501).ceil().max(1.) as u32;
            assert_eq!((across, down), (whole, whole), "{percent}%");
            // Letters stand on a row of pixels: their last one is bright, and
            // nothing of them bleeds into the next.
            let lit = |y: i32, least: u8| {
                let row = (0..(30. * s) as i32).filter(|x| bright(*x, y) > least);
                row.count() as f32
            };
            let rows = (17. * s) as i32..(33. * s) as i32;
            let last = rows.rev().find(|y| lit(*y, 24) > 0.).unwrap();
            assert!(
                lit(last, 140) > 12. * s,
                "{percent}%: {} bright",
                lit(last, 140)
            );
        }
        Ok(())
    }

    /// Every page in every theme inside the window, at the scales people use.
    #[test]
    fn pages_stay_inside_the_window_at_every_scale_and_theme() -> Result<()> {
        use studio::commands::index;
        for percent in [75u32, 100, 150, 200, 300] {
            let s = percent as f32 / 100.;
            let window = ((LEAST.0 * s).ceil() as u32, (LEAST.1 * s).ceil() as u32);
            let mut app = Studio::new(None)?;
            app.perform(index("keys.panel"))?;
            let pages = (0..12).map(bridge::Tab::Tools).chain([
                bridge::Tab::Devices,
                bridge::Tab::Mixer,
                bridge::Tab::Notes,
            ]);
            for tab in pages {
                app.action(Action::Tab(tab))?;
                app.theme_step(1)?;
                let v = Viewport::scaled(window, window, Some(s));
                app.scaled(v.scale);
                let mut surface =
                    surfaces::raster_n32_premul((window.0 as i32, window.1 as i32)).unwrap();
                for _ in 0..2 {
                    app.tick()?;
                    app.refresh_tools(v.height);
                    let mut hits = vec![];
                    let canvas = surface.canvas();
                    canvas.save();
                    canvas.scale((v.sx, v.sy));
                    workspace::draw(
                        &mut paint::Draw {
                            canvas,
                            fonts: &fonts()?,
                            hits: &mut hits,
                            sx: v.sx,
                            sy: v.sy,
                        },
                        &app.view(),
                        v.width,
                        v.height,
                    );
                    canvas.restore();
                    app.hits = hits;
                }
                for h in &app.hits {
                    let inside = h.x > -5. && h.y > -5.;
                    let right = h.x + h.w <= v.width + 5. && h.y + h.h <= v.height + 1.;
                    assert!(inside && right, "{percent}% {tab:?}: {h:?}");
                }
            }
        }
        Ok(())
    }
    fn fonts() -> Result<paint::Fonts> {
        paint::Fonts::new()
    }

    #[test]
    fn fractional_grid_edges_have_no_gray_fringe() -> Result<()> {
        let fonts = paint::Fonts::new()?;
        for (scale, expected) in [(0.74, 1), (0.86, 1), (1., 1), (1.25, 1), (1.5, 1), (2., 2)] {
            let mut surface = surfaces::raster_n32_premul((32, 32)).unwrap();
            let canvas = surface.canvas();
            canvas.clear(Color::BLACK);
            canvas.scale((scale, scale));
            let mut draw = paint::Draw {
                canvas,
                fonts: &fonts,
                hits: &mut Vec::new(),
                sx: scale,
                sy: scale,
            };
            draw.rect(4.3, 0., 1., 16., 0., 0xffffff);
            draw.rect(0., 10.2, 16., 1., 0., 0xffffff);
            let pixels = surface.peek_pixels().unwrap();
            for vertical in [true, false] {
                let mut lit = 0;
                for i in 0..32 {
                    let c = pixels.get_color(if vertical { (i, 2) } else { (2, i) });
                    assert!(
                        c == Color::WHITE || c == Color::BLACK,
                        "blended edge at {scale}x"
                    );
                    lit += usize::from(c == Color::WHITE);
                }
                assert_eq!(lit, expected, "incorrect rule width at {scale}x");
            }
        }
        Ok(())
    }

    /// Draws a whole frame, as the main loop does, on a CPU surface.
    fn frame(app: &mut Studio, window: (u32, u32), density: u32) -> Result<skia_safe::Bitmap> {
        let size = (window.0 * density, window.1 * density);
        let v = Viewport::new(window, size);
        let mut surface = surfaces::raster_n32_premul((size.0 as i32, size.1 as i32)).unwrap();
        app.tick()?;
        app.refresh_tools(v.height);
        let mut hits = vec![];
        let canvas = surface.canvas();
        canvas.scale((v.sx, v.sy));
        workspace::draw(
            &mut paint::Draw {
                canvas,
                fonts: &paint::Fonts::new()?,
                hits: &mut hits,
                sx: v.sx,
                sy: v.sy,
            },
            &app.view(),
            v.width,
            v.height,
        );
        app.hits = hits;
        let mut out = skia_safe::Bitmap::new();
        out.alloc_pixels_flags(&surface.image_info());
        assert!(surface.read_pixels_to_bitmap(&out, (0, 0)));
        Ok(out)
    }

    #[test]
    fn piano_roll_draws_sharp_and_takes_input_at_every_size() -> Result<()> {
        use studio::roll::{Key, Part};
        for (window, density) in [((1440, 900), 1), ((1440, 900), 2), ((860, 560), 1)] {
            let mut app = Studio::new(None)?;
            app.keyboard(Action::Tab(bridge::Tab::Notes))?;
            let plain = frame(&mut app, window, density)?;
            let find = |app: &Studio, part| {
                let found = app.hits.iter().find(|h| h.action == Action::Roll(part));
                *found.expect("missing part")
            };
            for part in [
                Part::Velocity,
                Part::Keys,
                Part::Ruler,
                Part::TimeBar,
                Part::PitchBar,
                Part::Do(Key::Tool),
                Part::Do(Key::Help),
            ] {
                let h = find(&app, part);
                let v = Viewport::new(window, window);
                assert!(h.w > 8. && h.h > 8. && h.x >= 0.);
                assert!(h.x + h.w <= v.width && h.y + h.h <= v.height);
            }
            let grid = find(&app, Part::Grid);
            let v = Viewport::new(window, (window.0 * density, window.1 * density));
            let place = |app: &Studio, tick: f64, key: i32| {
                let f = app.view().roll.frame(studio::roll::Area {
                    x: grid.x,
                    y: grid.y,
                    w: grid.w,
                    h: grid.h,
                });
                (f.x(tick), f.y(key), f.row)
            };
            // The note G4 on step three fills whole pixels: every column
            // inside it repeats the same colours from edge to edge.
            let (x, y, row) = place(&app, 240., 67);
            let end = place(&app, 360., 67).0;
            let row_at = ((y + row * 0.8) * v.sy) as i32;
            let (l, r) = ((x * v.sx).round() as i32, (end * v.sx).round() as i32);
            let inside = plain.get_color((l + 4, row_at));
            for px in l + 4..r - 4 {
                assert_eq!(plain.get_color((px, row_at)), inside);
            }
            let edge = plain.get_color((r + 1, row_at));
            assert_ne!(edge, inside);
            // A dark gap of whole pixels separates it from the next cell.
            assert_ne!(plain.get_color((r - 1, row_at)), inside);

            // A drag through the drawn hits writes a note where it was made.
            let (x, y, row) = place(&app, 130., 66);
            let to = place(&app, 460., 66).0;
            app.press(x, y + row / 2.)?;
            app.motion(to, y + row / 2.);
            app.release()?;
            let lane = &app.view().session.tracks[0].lane;
            let seq = lane.sequence.as_ref().expect("a sequence");
            assert!(seq
                .notes
                .iter()
                .any(|n| (n.tick, n.key, n.len) == (120, 66, 360)));
            let after = frame(&mut app, window, density)?;
            // Its selected frame is light all the way round.
            let (x, y, row) = place(&app, 120., 66);
            let light = |x: f32, y: f32| {
                let c = after.get_color(((x * v.sx).round() as i32, (y * v.sy).round() as i32));
                c.r() > 230 && c.g() > 230 && c.b() > 230
            };
            let mid = place(&app, 300., 66).0;
            assert!(light(mid, y));
            assert!(light(x, y + row / 2.));
            app.roll_key(Key::Escape, false)?;
            let cleared = frame(&mut app, window, density)?;
            let at = ((mid * v.sx).round() as i32, (y * v.sy).round() as i32);
            assert_ne!(cleared.get_color(at), after.get_color(at));

            // The key list replaces the roll, and closes again.
            app.roll_key(Key::Help, false)?;
            frame(&mut app, window, density)?;
            assert!(!app
                .hits
                .iter()
                .any(|h| h.action == Action::Roll(Part::Grid)));
            app.roll_key(Key::Escape, false)?;
            frame(&mut app, window, density)?;
            find(&app, Part::Grid);
        }
        Ok(())
    }

    /// Every state in view, at a large, a dense and the smallest window.
    #[test]
    fn launcher_grid_draws_sharp_and_takes_input_at_every_size() -> Result<()> {
        use studio::launch::{Key, Now, Part};
        for (window, density) in [((1440, 900), 1), ((1440, 900), 2), ((860, 560), 1)] {
            let (mut app, _device) = studio::launch_tests::stage()?;
            app.keyboard(Action::Tab(bridge::Tab::Tools(9)))?;
            let plain = frame(&mut app, window, density)?;
            let v = Viewport::new(window, (window.0 * density, window.1 * density));
            let find = |app: &Studio, part| {
                let found = app.hits.iter().find(|h| h.action == Action::Grid(part));
                *found.unwrap_or_else(|| panic!("missing {part:?}"))
            };
            // Everything that can be pointed at lies inside the window.
            for h in &app.hits {
                if let Action::Grid(part) = h.action {
                    assert!(h.x >= 0. && h.x + h.w <= v.width + 0.01, "{part:?}");
                    assert!(h.y + h.h <= v.height, "{part:?}");
                    let small = matches!(part, Part::Across | Part::Down);
                    assert!(small || h.w >= 14. && h.h >= 14., "{part:?}");
                }
            }
            for part in [Part::Across, Part::Down, Part::StopAll, Part::Chip(15)] {
                find(&app, part);
            }
            let live = &app.view().live;
            let states: Vec<_> = (0..5)
                .flat_map(|i| (0..9).map(move |j| (i, j)))
                .map(|(i, j)| live.state(i, j))
                .collect();
            for now in [Now::Playing, Now::Stopping, Now::Recording, Now::Idle] {
                assert!(states.contains(&now), "no slot is {now:?}");
            }
            // The focused slot has a rim of whole white pixels, and only it.
            let at = |b: &skia_safe::Bitmap, x: f32, y: f32| {
                b.get_color(((x * v.sx).round() as i32, (y * v.sy).round() as i32))
            };
            let rim = |b: &skia_safe::Bitmap, app: &Studio, part| {
                let h = find(app, part);
                let c = at(b, h.x + h.w / 2., h.y);
                c.r() > 230 && c.g() > 230 && c.b() > 230
            };
            assert!(rim(&plain, &app, Part::Cell(0, 0)));
            assert!(!rim(&plain, &app, Part::Cell(0, 1)));

            // Dragged slots follow the pointer without moving the view, and
            // land where they are dropped as one undo step.
            let (from, to) = (Part::Cell(3, 4), Part::Cell(3, 7));
            let (a, b) = (find(&app, from), find(&app, to));
            // The first edit gives the clips of this older song their notes.
            let own = app.view().session.phrased()?;
            let held = own.tracks[3].lane.slot(4).cloned();
            let there = own.tracks[3].lane.slot(7).cloned();
            app.press(a.x + a.w - 8., a.y + 8.)?;
            for k in 1..=8 {
                let t = k as f32 / 8.;
                let x = a.x + a.w - 8. + (b.x - a.x) * t;
                app.motion(x, a.y + 8. + 20. * (1. - t) * t);
                std::thread::sleep(Duration::from_millis(20));
                frame(&mut app, window, density)?;
                assert_eq!((app.view().live.top, app.view().live.left), (0, 0));
            }
            app.release()?;
            let lane = &app.view().session.tracks[3].lane;
            assert_eq!(lane.slot(7), held.as_ref());
            assert_eq!(lane.slot(4), there.as_ref());
            assert!(app.performing(), "editing does not stop the music");
            // Held at the edge, the grid scrolls towards the rest.
            app.press(b.x + b.w - 8., b.y + 8.)?;
            let area = find(&app, Part::Area);
            let end = Instant::now() + Duration::from_secs(20);
            while app.view().live.left == 0 {
                assert!(Instant::now() < end, "it does not scroll");
                app.motion(area.x + area.w - 1., b.y + 8.);
                std::thread::sleep(Duration::from_millis(5));
                frame(&mut app, window, density)?;
            }
            app.grid_key(Key::Escape, false)?;
            assert_eq!(app.view().session.tracks[3].lane.slot(7), held.as_ref());

            // Bars scroll by pointer, and focus brings itself back into view.
            let bar = find(&app, Part::Down);
            app.press(bar.x + 3., bar.y + bar.h - 1.)?;
            app.release()?;
            assert!(app.view().live.top > 0);
            frame(&mut app, window, density)?;
            app.grid_key(Key::Move(1, 0), false)?;
            let moved = frame(&mut app, window, density)?;
            assert!(rim(&moved, &app, Part::Cell(3, 8)));
            // A setting takes the focus and shows it.
            app.grid_key(Key::Tab(1), false)?;
            let tabbed = frame(&mut app, window, density)?;
            assert!(!rim(&tabbed, &app, Part::Cell(3, 8)));
            let chip = find(&app, Part::Chip(0));
            let ring = at(&tabbed, chip.x + chip.w / 2., chip.y - 1.6);
            assert!(ring.r() > 200, "{ring:?}");
            // The key list covers the grid, and any key gives it back.
            app.grid_key(Key::Help, false)?;
            frame(&mut app, window, density)?;
            assert!(!app
                .hits
                .iter()
                .any(|h| h.action == Action::Grid(Part::Area)));
            app.action(find(&app, Part::Help).action)?;
            frame(&mut app, window, density)?;
            find(&app, Part::Area);
        }
        Ok(())
    }

    #[test]
    fn grid_keys_leave_transport_file_and_page_keys_alone() {
        use studio::launch::Key;
        let none = Mod::NOMOD;
        let (ctrl, shift, alt) = (Mod::LCTRLMOD, Mod::LSHIFTMOD, Mod::LALTMOD);
        for (k, m) in [
            (K::SPACE, none),
            (K::HOME, none),
            (K::R, none),
            (K::L, none),
            (K::G, none),
            (K::F, none),
            (K::NUM_1, none),
            (K::NUM_3, none),
            (K::F1, none),
            (K::F10, none),
            (K::MINUS, none),
            (K::S, ctrl),
            (K::E, ctrl),
            (K::Z, ctrl),
            (K::Z, ctrl | shift),
            (K::Y, ctrl),
            (K::N, ctrl),
            (K::I, ctrl),
            (K::B, ctrl),
            (K::F2, ctrl),
        ] {
            assert_eq!(grid_key(k, m), None, "{k} with {m:?}");
        }
        for (k, m, want) in [
            (K::LEFT, none, Key::Move(-1, 0)),
            (K::DOWN, Mod::NUMMOD, Key::Move(0, 1)),
            (K::UP, alt, Key::Carry(0, -1)),
            (K::PAGEDOWN, none, Key::Page(0, 1)),
            (K::PAGEUP, shift, Key::Page(-1, 0)),
            (K::HOME, ctrl, Key::Edge(false)),
            (K::END, ctrl, Key::Edge(true)),
            (K::TAB, shift, Key::Tab(-1)),
            (K::RETURN, none, Key::Enter(false)),
            (K::RETURN, shift, Key::Enter(true)),
            (K::BACKSPACE, none, Key::Delete),
            (K::C, ctrl, Key::Copy),
            (K::X, ctrl, Key::Cut),
            (K::V, ctrl, Key::Paste),
            (K::D, ctrl, Key::Duplicate),
            (K::INSERT, none, Key::Insert(false)),
            (K::INSERT, shift, Key::Insert(true)),
            (K::X, none, Key::Stop(false)),
            (K::X, shift, Key::Stop(true)),
            (K::B, shift, Key::Back(true)),
            (K::C, shift, Key::Color(-1)),
            (K::H, none, Key::Help),
            (K::ESCAPE, none, Key::Escape),
        ] {
            assert_eq!(grid_key(k, m), Some(want));
        }
    }

    /// The piano roll and the launcher grid are never shown together, so they
    /// may share letters. What they take from the keys that work everywhere is
    /// meant to be taken.
    #[test]
    fn the_roll_and_the_grid_take_no_other_global_keys() {
        let (ctrl, shift, alt) = (Mod::LCTRLMOD, Mod::LSHIFTMOD, Mod::LALTMOD);
        let mut keys: Vec<K> = (b' '..=b'z')
            .filter_map(|c| K::from_i32(c as i32))
            .collect();
        keys.extend([
            K::TAB,
            K::RETURN,
            K::ESCAPE,
            K::BACKSPACE,
            K::DELETE,
            K::INSERT,
            K::HOME,
            K::END,
            K::PAGEUP,
            K::PAGEDOWN,
            K::LEFT,
            K::RIGHT,
            K::UP,
            K::DOWN,
        ]);
        let pages = [
            K::F1,
            K::F2,
            K::F3,
            K::F4,
            K::F5,
            K::F6,
            K::F7,
            K::F8,
            K::F9,
            K::F10,
            K::F11,
            K::F12,
        ];
        keys.extend(pages);
        let mods = [Mod::NOMOD, ctrl, shift, ctrl | shift, alt];
        let arrows = [K::LEFT, K::RIGHT, K::UP, K::DOWN];
        let moves = [K::TAB, K::RETURN, K::BACKSPACE, K::DELETE];
        for (k, m) in keys.iter().flat_map(|k| mods.map(|m| (*k, m))) {
            let held = m.intersects(ctrl);
            // Handled before the shortcuts: windows, library, bounce, render.
            let window = held && [K::B, K::S, K::E, K::F2, K::F4, K::F6].contains(&k);
            if shortcut(k, m).is_none() && !window {
                continue;
            }
            let own = arrows.contains(&k) || !held && moves.contains(&k) || held && k == K::D;
            let zoom = [K::MINUS, K::EQUALS, K::PLUS].contains(&k) || k == K::F && !held;
            // On the grid A arms a track. Its controls are not on a tool page.
            let arms = k == K::A && !held;
            assert!(roll_key(k, m).is_none() || own || zoom, "roll: {k} {m:?}");
            assert!(grid_key(k, m).is_none() || own || arms, "grid: {k} {m:?}");
            let patch = patch_key(k, m);
            let adds = k == K::A && !held;
            assert!(patch.is_none() || own || zoom || adds, "patch: {k} {m:?}");
        }
    }

    /// The patch canvas at a large, a dense and a small window: everything lies
    /// inside, edges are sharp, and what is drawn can be taken hold of.
    #[test]
    fn patch_canvas_draws_sharp_and_takes_input_at_every_size() -> Result<()> {
        use studio::patch::{Key, Part, Spot};
        for (window, density) in [
            ((1440, 900), 1),
            ((1160, 740), 1),
            ((1440, 900), 2),
            ((860, 560), 1),
        ] {
            let mut app = Studio::new(None)?;
            app.action(Action::Tab(bridge::Tab::Tools(11)))?;
            let empty = frame(&mut app, window, density)?;
            app.patch_key(Key::Load, false)?;
            app.type_text("ladder")?;
            let list = frame(&mut app, window, density)?;
            app.patch_key(Key::Accept(false), false)?;
            for _ in 0..3 {
                frame(&mut app, window, density)?;
            }
            let v = Viewport::new(window, (window.0 * density, window.1 * density));
            let find = |app: &Studio, part| {
                let found = app.hits.iter().find(|h| h.action == Action::Patch(part));
                *found.unwrap_or_else(|| panic!("missing {part:?}"))
            };
            for h in &app.hits {
                if let Action::Patch(part) = h.action {
                    assert!(h.x >= 0. && h.x + h.w <= v.width + 0.01, "{part:?}");
                    assert!(h.y >= 0. && h.y + h.h <= v.height, "{part:?}");
                    assert!(h.w >= 14. && h.h >= 14., "{part:?}");
                }
            }
            for part in [Part::Setting(6), Part::Do(Key::Add), Part::Do(Key::Help)] {
                find(&app, part);
            }
            let area = find(&app, Part::Canvas);
            assert!(area.w > v.width * 0.6 && area.h > 90.);
            // Every node came into view, and the first can be found by pixels:
            // its focus ring is light, all the way round.
            app.patch_key(Key::Tab(1), false)?;
            let focused = frame(&mut app, window, density)?;
            assert!(focused.compute_byte_size() == list.compute_byte_size());
            let at = |b: &skia_safe::Bitmap, x: f32, y: f32| {
                b.get_color(((x * v.sx).round() as i32, (y * v.sy).round() as i32))
            };
            let light = |c: Color| c.r() > 230 && c.g() > 230 && c.b() > 230;
            let c = app.view().patch;
            let (mut on, mut seen) = (None, 0);
            for i in 0..(area.w * area.h / 16.) as usize {
                let (x, y) = (
                    area.x + (i as f32 * 4.) % area.w,
                    area.y + (i as f32 * 4. / area.w).floor() * 4.,
                );
                let p = &app.view().session.tracks[0].lane.modular;
                match c.find(p, x, y) {
                    Spot::Node(id) if Some(id) == c.focus && on.is_none() => on = Some((x, y)),
                    Spot::Empty => {}
                    _ => seen += 1,
                }
            }
            assert!(seen > 100);
            let (x, mut y) = on.expect("the focused node is on show");
            while !light(at(&focused, x + 12., y)) {
                y -= 1. / v.sy;
                assert!(y > area.y - 1., "no ring above the node");
            }
            // The canvas, the list of patches and the patch all look different.
            let mut differs = [0; 2];
            for px in (0..window.0 * density).step_by(7) {
                for py in (0..window.1 * density).step_by(5) {
                    let at = (px as i32, py as i32);
                    differs[0] += usize::from(empty.get_color(at) != list.get_color(at));
                    differs[1] += usize::from(list.get_color(at) != focused.get_color(at));
                }
            }
            assert!(differs.iter().all(|n| *n > 200), "{differs:?}");

            // The whole window, where the arrangement gives way.
            app.patch_key(Key::Full, false)?;
            frame(&mut app, window, density)?;
            frame(&mut app, window, density)?;
            let full = find(&app, Part::Canvas);
            assert!(full.h > area.h + 100. && full.h > v.height * 0.7);
            assert!(!app.hits.iter().any(|h| h.action == Action::Seek));
            // The key list covers the canvas, and a click closes it.
            app.patch_key(Key::Help, false)?;
            frame(&mut app, window, density)?;
            let h = find(&app, Part::Do(Key::Help));
            app.press(h.x + 40., h.y + 40.)?;
            app.release()?;
            frame(&mut app, window, density)?;
            find(&app, Part::Canvas);
            // And the list of controls is an ordinary page.
            app.patch_key(Key::List, false)?;
            frame(&mut app, window, density)?;
            assert!(app.hits.iter().any(|h| h.action == Action::Tool(15)));
        }
        Ok(())
    }

    /// A patch with more nodes than anyone can read still draws quickly.
    #[test]
    fn two_hundred_nodes_stay_smooth() -> Result<()> {
        use crate::audio::modular::{Cable, Kind, Node, Patch};
        use studio::patch::Key;
        let mut app = Studio::new(None)?;
        app.action(Action::Tab(bridge::Tab::Tools(11)))?;
        let mut p = Patch::default();
        for i in 0..240u16 {
            let kind = [Kind::Saw, Kind::Ladder, Kind::Adsr, Kind::Vca][i as usize % 4];
            let mut n = Node::new(kind);
            n.at = Some([(i as i16 % 20) * 25, (i as i16 / 20) * 28]);
            p.add(n)?;
            if i > 0 {
                p.connect(Cable {
                    from: i - 1,
                    output: 0,
                    to: i,
                    input: 0,
                    amount: 1.,
                })?;
            }
        }
        app.patch_place(p)?;
        app.patch_key(Key::Full, false)?;
        let window = (1440, 900);
        for _ in 0..4 {
            frame(&mut app, window, 1)?;
        }
        // The CPU draws here, which is far slower than the window's OpenGL.
        let took = (0..5)
            .map(|_| {
                let now = audio::pace::Watch::start();
                frame(&mut app, window, 1).map(|_| now.elapsed())
            })
            .collect::<Result<Vec<_>>>()?;
        let best = took.into_iter().min().unwrap_or_default();
        println!("240 nodes drawn by the CPU in {best:.1?}");
        let limit = if cfg!(debug_assertions) { 4000 } else { 250 };
        assert!(best < Duration::from_millis(limit), "{best:?}");
        Ok(())
    }

    #[test]
    fn palette_and_shortcuts_page_draw_and_take_input_at_every_size() -> Result<()> {
        use bridge::Spot;
        use studio::keymap::Chord;
        let press = |app: &mut Studio, k: &str| app.key(Chord::parse(k).unwrap(), false);
        for (window, density) in [((1440, 900), 1), ((1160, 740), 1), ((860, 560), 2)] {
            let mut app = Studio::new(None)?;
            let v = Viewport::new(window, (window.0 * density, window.1 * density));
            let plain = frame(&mut app, window, density)?;
            let overlay = |app: &Studio| -> Vec<bridge::Hit> {
                let over = |h: &&bridge::Hit| matches!(h.action, Action::Overlay(_));
                app.hits.iter().filter(over).copied().collect()
            };
            let color = |b: &skia_safe::Bitmap, x: f32, y: f32| {
                b.get_color(((x * v.sx) as i32, (y * v.sy) as i32))
            };
            assert!(overlay(&app).is_empty());
            for (open, rows, floor) in [
                ("Ctrl+K", workspace::palette::palette_rows(v.height), 12),
                ("Ctrl+F8", workspace::palette::editor_rows(v.height), 14),
            ] {
                press(&mut app, open)?;
                let drawn = frame(&mut app, window, density)?;
                let hits = overlay(&app);
                // The rest is dimmed and covered, and nothing leaves the window.
                assert_eq!(hits[0].action, Action::Overlay(Spot::Backdrop));
                assert!(color(&drawn, 4., 400.) != color(&plain, 4., 400.));
                assert!(app.hit(4., 4.).unwrap().action == Action::Overlay(Spot::Backdrop));
                let row = |n: u16| {
                    hits.iter()
                        .find(|h| h.action == Action::Overlay(Spot::Row(n)))
                };
                assert!(rows >= floor, "{rows} rows at {window:?}");
                let panel = hits[1];
                for n in 0..rows as u16 {
                    let h = row(n).unwrap();
                    assert!(h.y + h.h <= panel.y + panel.h && h.h > 28.);
                }
                assert!(row(rows as u16).is_none());
                for h in &hits {
                    assert!(h.x >= 0. && h.y >= 0.);
                    assert!(h.x + h.w <= v.width + 0.1 && h.y + h.h <= v.height + 0.1);
                }
                // The selected row stands out and follows the keyboard.
                let (a, b) = (row(0).unwrap(), row(1).unwrap());
                let left =
                    |b: &skia_safe::Bitmap, h: &bridge::Hit| color(b, h.x + 2.5, h.y + h.h / 2.);
                assert!(left(&drawn, a).r() > 180 && left(&drawn, b).r() < 60);
                press(&mut app, "Down")?;
                let next = frame(&mut app, window, density)?;
                assert!(left(&next, a).r() < 60 && left(&next, b).r() > 180);
                press(&mut app, "Esc")?;
                let after = frame(&mut app, window, density)?;
                assert!(overlay(&app).is_empty());
                assert_eq!(color(&after, 4., 400.), color(&plain, 4., 400.));
            }
            // The button in the status line, then a row, both by pointer.
            let open = studio::commands::index("help.palette") as u16;
            let h = *app
                .hits
                .iter()
                .find(|h| h.action == Action::Command(open))
                .unwrap();
            assert!(h.x + h.w <= v.width && h.w > 60.);
            app.press(h.x + 5., h.y + 5.)?;
            app.type_text("go to mixer")?;
            frame(&mut app, window, density)?;
            let first = Action::Overlay(Spot::Row(0));
            let h = *app.hits.iter().find(|h| h.action == first).unwrap();
            app.press(h.x + 30., h.y + 9.)?;
            app.release()?;
            assert_eq!(app.view().tab, bridge::Tab::Mixer);

            // Each prompt of the shortcuts page draws its answers on top.
            press(&mut app, "Ctrl+F8")?;
            app.type_text("split clip")?;
            press(&mut app, "Enter")?;
            frame(&mut app, window, density)?;
            press(&mut app, "Ctrl+D")?;
            frame(&mut app, window, density)?;
            let swap = Action::Overlay(Spot::Choice(0));
            let h = *app.hits.iter().find(|h| h.action == swap).unwrap();
            assert_eq!(app.hit(h.x + 9., h.y + 9.).unwrap().action, swap);
            app.press(h.x + 9., h.y + 9.)?;
            assert_eq!(app.view().desk.map.label("edit.split"), "Ctrl+D");
            press(&mut app, "Esc")?;

            // The card explains the control under the pointer, inside the window.
            press(&mut app, "Ctrl+F1")?;
            app.action(Action::Tab(bridge::Tab::Tools(11)))?;
            press(&mut app, "V")?;
            let before = frame(&mut app, window, density)?;
            for i in [0, 3, 12, 15] {
                let tool = Action::Tool(i);
                let h = *app.hits.iter().find(|h| h.action == tool).unwrap();
                app.motion(h.x + 5., h.y + 5.);
                let card = frame(&mut app, window, density)?;
                let differs = |x: i32, y: i32| card.get_color((x, y)) != before.get_color((x, y));
                let (w, high) = (card.width(), card.height());
                let above = (0..(h.y * v.sy) as i32 - 9)
                    .step_by(5)
                    .any(|y| (0..w).step_by(5).any(|x| differs(x, y)));
                assert!(above, "no card for control {i}");
                assert!(!(0..high).any(|y| differs(0, y) || differs(w - 1, y)));
            }
        }
        Ok(())
    }

    #[test]
    fn marked_notes_and_groove_lines_show_at_every_size() -> Result<()> {
        use studio::{
            roll::{Area, Key, Part},
            Change,
        };
        for (window, density) in [((1440, 900), 1), ((1160, 740), 1), ((860, 560), 2)] {
            let mut app = Studio::new(None)?;
            app.keyboard(Action::Tab(bridge::Tab::Notes))?;
            app.roll_key(Key::Pick(1), false)?;
            let plain = frame(&mut app, window, density)?;
            app.roll_key(Key::Operate(Change::Mute), false)?;
            let muted = frame(&mut app, window, density)?;
            let v = Viewport::new(window, (window.0 * density, window.1 * density));
            let grid = |app: &Studio| {
                let part = Action::Roll(Part::Grid);
                let h = *app.hits.iter().find(|h| h.action == part).unwrap();
                app.view().roll.frame(Area {
                    x: h.x,
                    y: h.y,
                    w: h.w,
                    h: h.h,
                })
            };
            // G4 on step three, below its name and away from its edges.
            let f = grid(&app);
            let at = |tick: f64, down: f32| {
                let y = f.y(67) + f.row * down;
                ((f.x(tick) * v.sx) as i32, (y * v.sy) as i32)
            };
            let spot = at(330., 0.7);
            let (a, b) = (plain.get_color(spot), muted.get_color(spot));
            assert!(b.r() < 60 && a.r() > 120, "{a:?} {b:?}");
            // The groove adds dashed lines a third of a step late, and the
            // buttons beside the roll lead to both pages.
            app.keyboard(Action::Roll(Part::Do(Key::Effects)))?;
            for _ in 0..2 {
                frame(&mut app, window, density)?;
                app.keyboard(Action::Tool(0))?;
            }
            // Page is on Operators now, and Groove follows.
            frame(&mut app, window, density)?;
            app.keyboard(Action::Tool(0))?;
            frame(&mut app, window, density)?;
            app.keyboard(Action::Tool(1))?;
            app.keyboard(Action::Tab(bridge::Tab::Notes))?;
            let shifted = frame(&mut app, window, density)?;
            let f = grid(&app);
            let x = (f.x(120. + 39.6) * v.sx).round() as i32;
            let red = |b: &skia_safe::Bitmap| {
                let column = (f.area.y * v.sy) as i32..((f.area.y + f.area.h) * v.sy) as i32;
                let hot = |y: &i32| {
                    let c = b.get_color((x, *y));
                    c.r() > 120 && c.r() as i32 - c.b() as i32 > 50
                };
                column.filter(hot).count() as f32 / (f.area.h * v.sy)
            };
            assert!(red(&shifted) > 0.3 && red(&muted) < 0.1);
        }
        Ok(())
    }

    /// What a default key runs in one place.
    fn run_of(here: studio::commands::Context, k: K, m: Mod) -> Option<studio::commands::Run> {
        thread_local!(static MAP: Keymap = Keymap::default());
        let i = MAP.with(|map| map.find(&[here], Chord::of(k, m)))?;
        Some(studio::commands::registry().list[i].run)
    }
    /// Default key of the piano roll.
    fn roll_key(k: K, m: Mod) -> Option<studio::roll::Key> {
        match run_of(studio::commands::Context::Notes, k, m)? {
            studio::commands::Run::Note(key) => Some(key),
            _ => None,
        }
    }
    /// Default key of the clip launcher.
    fn grid_key(k: K, m: Mod) -> Option<studio::launch::Key> {
        match run_of(studio::commands::Context::Launcher, k, m)? {
            studio::commands::Run::Grid(key) => Some(key),
            _ => None,
        }
    }
    /// Default key of the automation page, or of its parameter list while
    /// something is typed there. Everything that list leaves alone is text.
    fn curve_key(k: K, m: Mod, typing: bool) -> Option<CurveKey> {
        use studio::commands::Context;
        let here = if typing {
            Context::Chooser
        } else {
            Context::Curve
        };
        match run_of(here, k, m) {
            Some(studio::commands::Run::Curve(key)) => Some(key),
            None if typing && !here.passes(Chord::of(k, m)) => Some(CurveKey::Typed),
            _ => None,
        }
    }
    /// Default key of the audio clip editor.
    fn wave_key(k: K, m: Mod) -> Option<studio::clip::Key> {
        match run_of(studio::commands::Context::Audio, k, m)? {
            studio::commands::Run::Wave(key) => Some(key),
            _ => None,
        }
    }
    /// Default key of the patch canvas.
    fn patch_key(k: K, m: Mod) -> Option<studio::patch::Key> {
        match run_of(studio::commands::Context::Canvas, k, m)? {
            studio::commands::Run::Patch(key) => Some(key),
            _ => None,
        }
    }
    /// Default key that works everywhere.
    fn shortcut(k: K, m: Mod) -> Option<studio::commands::Run> {
        run_of(studio::commands::Context::Global, k, m)
    }

    /// Every control that a page draws by itself has a row in the table of
    /// controls, and every row a control.
    fn described(app: &Studio, sheet: studio::controls::Sheet, hidden: &[&str]) {
        use studio::controls;
        let own = |h: &&bridge::Hit| {
            matches!(
                h.action,
                Action::Auto(CurvePart::Do(_))
                    | Action::Curve
                    | Action::Wave(clip::Part::Do(_) | clip::Part::Knob(_))
            )
        };
        let mut seen = vec![];
        for h in app.hits.iter().filter(own) {
            let row = controls::row_of(h.action);
            let row = row.unwrap_or_else(|| panic!("{:?} has no row", h.action));
            assert_eq!(row.sheet, sheet);
            // Its action is there, with a name and a way to run it.
            let i = studio::commands::index(row.alias().expect("an action"));
            assert!(!studio::commands::registry().list[i].about.is_empty());
            let help = studio::commands::explain(&app.view(), h.action);
            assert!(help.is_some_and(|h| !h.title.is_empty() && !h.about.is_empty()));
            seen.push(row.label);
        }
        for c in controls::all().filter(|c| c.sheet == sheet) {
            assert!(
                seen.contains(&c.label) || hidden.contains(&c.label),
                "{}",
                c.id()
            );
        }
    }

    #[test]
    fn automation_page_draws_and_takes_input_at_every_size() -> Result<()> {
        use studio::envelope::{Control, Part};
        for (window, density) in [((1440, 900), 1), ((1440, 900), 2), ((860, 560), 1)] {
            let mut app = Studio::new(None)?;
            app.keyboard(Action::Tab(bridge::Tab::Tools(10)))?;
            let v = Viewport::new(window, window);
            let inside = |app: &Studio| {
                for h in &app.hits {
                    assert!(h.x >= 0. && h.x + h.w <= v.width + 1., "{h:?}");
                    assert!(h.y >= 0. && h.y + h.h <= v.height + 1., "{h:?}");
                }
            };
            let find = |app: &Studio, action| {
                let found = app.hits.iter().rfind(|h| h.action == action);
                *found.unwrap_or_else(|| panic!("no {action:?}"))
            };
            let empty = frame(&mut app, window, density)?;
            inside(&app);
            // The list of curves shows its rows instead.
            described(&app, studio::controls::Sheet::Automation, &["Curve list"]);
            use Control::*;
            for c in [Owner, Add, Remove, Shape, Bend, Value, Scale, Mode, Learn] {
                let h = find(&app, Action::Auto(Part::Do(c)));
                assert!(h.w > 60. && h.h >= 18., "{h:?}");
                // Nothing lies over it.
                let hit = app.hit(h.x + h.w / 2., h.y + h.h / 2.);
                assert_eq!(hit.map(|h| h.action), Some(h.action));
            }
            // A click on the graph makes a point where it was made.
            let g = find(&app, Action::Curve);
            let (x, y) = (g.x + g.w * 0.4, g.y + g.h * 0.25);
            app.press(x, y)?;
            app.release()?;
            let lane = &app.view().session.tracks[0].lane;
            assert_eq!(lane.automation.len(), 1);
            assert!((lane.automation[0].1 - 1.5).abs() < 0.01);
            let after = frame(&mut app, window, density)?;
            let v2 = Viewport::new(window, (window.0 * density, window.1 * density));
            let at = |x: f32, y: f32| ((x * v2.sx) as i32, (y * v2.sy) as i32);
            // The selected point is light, and the line runs level from it.
            let c = after.get_color(at(x, y));
            assert!(c.r() > 220 && c.g() > 220 && c.b() > 220, "{c:?}");
            let far = at(g.x + g.w * 0.8, y);
            assert_ne!(after.get_color(far), empty.get_color(far));

            // The key list covers the graph until it is closed again.
            app.key(Chord::of(K::H, Mod::NOMOD), false)?;
            frame(&mut app, window, density)?;
            inside(&app);
            assert!(!app.hits.iter().any(|h| h.action == Action::Curve));
            app.key(Chord::of(K::ESCAPE, Mod::NOMOD), false)?;
            frame(&mut app, window, density)?;
            find(&app, Action::Curve);

            // The chooser covers the graph, filters, and adds what is picked.
            app.curve_key(CurveKey::Choose, false)?;
            frame(&mut app, window, density)?;
            inside(&app);
            assert!(!app.hits.iter().any(|h| h.action == Action::Curve));
            assert!(app
                .hits
                .iter()
                .any(|h| h.action == Action::Auto(Part::Pick(5))));
            app.choose_text("mixer volume")?;
            frame(&mut app, window, density)?;
            let pick = find(&app, Action::Auto(Part::Pick(0)));
            app.press(pick.x + 5., pick.y + 5.)?;
            frame(&mut app, window, density)?;
            assert!(!app.choosing());
            find(&app, Action::Auto(Part::Lane(2)));
            find(&app, Action::Curve);
            assert_eq!(app.view().session.tracks[0].lane.curves.len(), 1);
        }
        Ok(())
    }

    #[test]
    fn automation_keys_leave_transport_file_and_page_keys_alone() {
        let none = Mod::NOMOD;
        let (ctrl, shift, alt) = (Mod::LCTRLMOD, Mod::LSHIFTMOD, Mod::LALTMOD);
        for (k, m) in [
            (K::SPACE, none),
            (K::HOME, none),
            (K::R, none),
            (K::L, none),
            (K::G, none),
            (K::F, none),
            (K::NUM_2, none),
            (K::F6, none),
            (K::F11, none),
            (K::PLUS, none),
            (K::Z, ctrl),
            (K::Z, ctrl | shift),
            (K::S, ctrl),
            (K::E, ctrl),
            (K::D, ctrl),
            (K::F6, ctrl),
        ] {
            assert_eq!(curve_key(k, m, false), None, "{k} with {m:?}");
        }
        for (k, m, want) in [
            (K::TAB, shift, CurveKey::Focus(-1)),
            (K::RETURN, none, CurveKey::Adjust(1)),
            (K::LEFT, none, CurveKey::Step(-1)),
            (K::RIGHT, shift, CurveKey::Extend(1)),
            (K::RIGHT, ctrl, CurveKey::Shift(1)),
            (K::LEFT, ctrl | shift, CurveKey::ShiftFine(-1)),
            (K::UP, none, CurveKey::Raise(1)),
            (K::DOWN, shift, CurveKey::RaiseFine(-1)),
            (K::UP, ctrl, CurveKey::Grow(1)),
            (K::RIGHT, alt, CurveKey::Stretch(1)),
            (K::DOWN, alt, CurveKey::Bend(-1)),
            (K::PAGEDOWN, none, CurveKey::Lane(1)),
            (K::PAGEUP, ctrl, CurveKey::Owner(-1)),
            (K::N, none, CurveKey::Insert),
            (K::BACKSPACE, none, CurveKey::Delete),
            (K::A, none, CurveKey::Choose),
            (K::A, ctrl, CurveKey::All),
            (K::V, ctrl, CurveKey::Paste),
            (K::RIGHTBRACKET, none, CurveKey::Scroll(1)),
        ] {
            assert_eq!(curve_key(k, m, false), Some(want), "{k} with {m:?}");
        }
        // While typing, letters are text and only text.
        for (k, m, want) in [
            (K::SPACE, none, Some(CurveKey::Typed)),
            (K::R, none, Some(CurveKey::Typed)),
            (K::A, shift, Some(CurveKey::Typed)),
            (K::UP, none, Some(CurveKey::Lane(-1))),
            (K::PAGEDOWN, none, Some(CurveKey::Lane(8))),
            (K::BACKSPACE, none, Some(CurveKey::Erase)),
            (K::ESCAPE, none, Some(CurveKey::Escape)),
            (K::RETURN, none, Some(CurveKey::Adjust(1))),
            (K::F1, none, None),
            (K::S, ctrl, None),
        ] {
            assert_eq!(curve_key(k, m, true), want, "{k} with {m:?}");
        }
    }

    #[test]
    fn clip_editor_draws_sharp_and_takes_input_at_every_size() -> Result<()> {
        use clip::{Key, Knob, Part};
        for (window, density) in [((1440, 900), 1), ((1440, 900), 2), ((1160, 740), 1)] {
            let mut app = Studio::new(None)?;
            app.keyboard(Action::Select(1))?;
            app.keyboard(Action::Tab(bridge::Tab::Notes))?;
            // Onsets arrive from the background.
            for _ in 0..5000 {
                app.tick()?;
                if app.view().wave.listened() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            let plain = frame(&mut app, window, density)?;
            let v = Viewport::new(window, (window.0 * density, window.1 * density));
            let find = |app: &Studio, part| {
                let found = app.hits.iter().find(|h| h.action == Action::Wave(part));
                *found.expect("missing part")
            };
            for part in [
                Part::Ruler,
                Part::Markers,
                Part::Brace,
                Part::Wave,
                Part::Bar,
                Part::Knob(Knob::Gain),
                Part::Knob(Knob::Strength),
                Part::Do(Key::Mode(1)),
                Part::Do(Key::Loop),
                Part::Do(Key::Help),
            ] {
                let h = find(&app, part);
                assert!(h.w > 8. && h.h > 8. && h.x >= 0.);
                assert!(h.x + h.w <= v.width && h.y + h.h <= v.height, "{part:?}");
            }
            described(&app, studio::controls::Sheet::Audio, &[]);
            // Every row of the pane is reachable: none hides another.
            let rows: Vec<_> = app
                .hits
                .iter()
                .filter(|h| matches!(h.action, Action::Wave(Part::Do(_) | Part::Knob(_))))
                .collect();
            assert_eq!(rows.len(), 18);
            for (i, a) in rows.iter().enumerate() {
                for b in &rows[i + 1..] {
                    let apart = a.x + a.w <= b.x
                        || b.x + b.w <= a.x
                        || a.y + a.h <= b.y
                        || b.y + b.h <= a.y;
                    assert!(apart);
                }
            }
            // A double-click through the drawn hits sets a marker there. Its
            // line is whole pixels wide at every density.
            let area = find(&app, Part::Wave);
            let strip = find(&app, Part::Markers);
            let (x, y) = (area.x + area.w * 0.4, strip.y + strip.h / 2.);
            app.wave_clicks(2);
            app.press(x, y)?;
            app.release()?;
            let map = |app: &Studio| {
                let v = app.view();
                v.wave.map(&v.session.tracks[1].lane.clips[0]).unwrap()
            };
            assert_eq!(map(&app).markers().len(), 1);
            app.wave_key(Key::Escape, false)?;
            app.motion(5., 5.);
            let marked = frame(&mut app, window, density)?;
            let f = app.view().wave.frame(studio::roll::Area {
                x: area.x,
                y: area.y,
                w: area.w,
                h: area.h,
            });
            let at = f.x(map(&app).markers()[0].1 as f64);
            let row = ((area.y + area.h * 0.5) * v.sy) as i32;
            let col = (at * v.sx).round() as i32;
            let changed: Vec<i32> = (col - 6..col + 7)
                .filter(|c| marked.get_color((*c, row)) != plain.get_color((*c, row)))
                .collect();
            assert_eq!(changed.len() as u32, density, "{changed:?} around {col}");
            // The key list replaces the waveform, and closes again.
            app.wave_key(Key::Help, false)?;
            frame(&mut app, window, density)?;
            let wave = |h: &bridge::Hit| h.action == Action::Wave(Part::Wave);
            assert!(!app.hits.iter().any(wave));
            app.wave_key(Key::Escape, false)?;
            frame(&mut app, window, density)?;
            assert!(app.hits.iter().any(wave));
            // Fade handles sit on the selected clip.
            assert!(app.hits.iter().any(|h| h.action == Action::FadeIn(1, 0)));
        }
        Ok(())
    }

    #[test]
    fn only_the_editor_on_show_takes_keys() -> Result<()> {
        use bridge::Tab;
        let mut app = Studio::new(None)?;
        // A new sequence opens the piano roll on its own track.
        app.keyboard(Action::Tab(Tab::Tools(3)))?;
        frame(&mut app, (1440, 900), 1)?;
        app.keyboard(Action::Tool(0))?;
        app.tick()?;
        let notes = app.view().selected;
        use studio::commands::Context;
        // The registry looks at the same places, and never at two of them.
        let ready = |app: &Studio| {
            let now = (app.curve_ready(), app.roll_ready(), app.wave_ready());
            let layers = app.layers();
            let here = |c| layers.contains(&c);
            let looked = [Context::Curve, Context::Notes, Context::Audio].map(here);
            assert_eq!((looked[0], looked[1], looked[2]), now);
            now
        };
        for (track, own) in [(notes, (false, true, false)), (1, (false, false, true))] {
            app.keyboard(Action::Select(track))?;
            for tab in (0..12)
                .map(Tab::Tools)
                .chain([Tab::Devices, Tab::Mixer, Tab::Notes])
            {
                app.keyboard(Action::Tab(tab))?;
                let want = match tab {
                    Tab::Tools(10) => (true, false, false),
                    Tab::Notes => own,
                    _ => (false, false, false),
                };
                // Before and after the first frame of the page.
                assert_eq!(ready(&app), want, "{tab:?} of track {track}");
                app.tick()?;
                assert_eq!(ready(&app), want, "{tab:?} of track {track}");
            }
        }
        // Another track under an open page: one lets go at once, the other
        // takes over with the notes, before the next frame.
        app.keyboard(Action::Select(notes))?;
        assert_eq!(ready(&app), (false, false, false));
        app.tick()?;
        assert_eq!(ready(&app), (false, true, false));
        // What each of them leaves alone keeps one meaning everywhere.
        for (k, m) in [
            (K::SPACE, Mod::NOMOD),
            (K::HOME, Mod::NOMOD),
            (K::R, Mod::NOMOD),
            (K::L, Mod::NOMOD),
            (K::S, Mod::NOMOD),
            (K::G, Mod::NOMOD),
            (K::NUM_1, Mod::NOMOD),
            (K::NUM_3, Mod::NOMOD),
            (K::F4, Mod::NOMOD),
            (K::F11, Mod::NOMOD),
            (K::Z, Mod::LCTRLMOD),
            (K::Y, Mod::LCTRLMOD),
            (K::S, Mod::LCTRLMOD),
            (K::E, Mod::LCTRLMOD),
            (K::B, Mod::LCTRLMOD),
            (K::N, Mod::LCTRLMOD),
        ] {
            assert!(shortcut(k, m).is_some() || k == K::B);
            assert_eq!(curve_key(k, m, false), None, "{k}");
            assert_eq!(roll_key(k, m), None, "{k}");
            assert_eq!(wave_key(k, m), None, "{k}");
        }
        Ok(())
    }

    #[test]
    fn clip_keys_leave_transport_file_and_page_keys_alone() {
        use clip::{Key, Knob, Slices};
        let none = Mod::NOMOD;
        let (ctrl, shift, alt) = (Mod::LCTRLMOD, Mod::LSHIFTMOD, Mod::LALTMOD);
        for (k, m) in [
            (K::SPACE, none),
            (K::HOME, none),
            (K::R, none),
            (K::L, none),
            (K::S, none),
            (K::G, none),
            (K::NUM_1, none),
            (K::NUM_3, none),
            (K::F1, none),
            (K::F12, none),
            (K::S, ctrl),
            (K::S, ctrl | shift),
            (K::E, ctrl),
            (K::E, ctrl | shift),
            (K::Z, ctrl),
            (K::Z, ctrl | shift),
            (K::Y, ctrl),
            (K::N, ctrl),
            (K::O, ctrl),
            (K::I, ctrl),
            (K::B, ctrl),
            (K::B, ctrl | shift),
            (K::D, ctrl),
            (K::F2, ctrl),
            (K::F6, ctrl),
        ] {
            assert_eq!(wave_key(k, m), None, "{k} with {m:?}");
        }
        for (k, m, want) in [
            (K::RIGHT, none, Key::Cursor(1)),
            (K::LEFT, shift, Key::Extend(-1)),
            (K::RIGHT, ctrl, Key::Nudge(1, false)),
            (K::RIGHT, ctrl | shift, Key::Nudge(1, true)),
            (K::UP, none, Key::Level(1, false)),
            (K::UP, ctrl, Key::Knob(Knob::Pitch, 1, false)),
            (K::DOWN, alt | shift, Key::Knob(Knob::Gain, -1, true)),
            (K::LEFT, alt, Key::Trim(false, -1)),
            (K::LEFT, alt | shift, Key::Trim(true, -1)),
            (K::RETURN, none, Key::Add),
            (K::DELETE, none, Key::Remove),
            (K::TAB, shift, Key::Pick(-1)),
            (K::HOME, ctrl, Key::Edge(false)),
            (K::C, none, Key::Slice(Slices::Onsets)),
            (K::C, alt, Key::Slice(Slices::Grid)),
            (K::K, shift, Key::Kit(Slices::Markers)),
            (K::W, shift, Key::Fit),
            (K::Z, shift, Key::Normalize(true)),
            (K::X, none, Key::Consolidate),
            (K::F, Mod::NUMMOD, Key::Whole),
        ] {
            assert_eq!(wave_key(k, m), Some(want), "{k} with {m:?}");
        }
    }

    #[test]
    fn roll_keys_leave_transport_file_and_page_keys_alone() {
        use studio::roll::Key;
        let none = Mod::NOMOD;
        let (ctrl, shift, alt) = (Mod::LCTRLMOD, Mod::LSHIFTMOD, Mod::LALTMOD);
        for (k, m) in [
            (K::SPACE, none),
            (K::HOME, none),
            (K::R, none),
            (K::L, none),
            (K::S, none),
            (K::G, none),
            (K::NUM_1, none),
            (K::NUM_3, none),
            (K::F1, none),
            (K::F8, none),
            (K::F12, none),
            (K::S, ctrl),
            (K::S, ctrl | shift),
            (K::E, ctrl),
            (K::Z, ctrl),
            (K::Z, ctrl | shift),
            (K::Y, ctrl),
            (K::N, ctrl),
            (K::O, ctrl),
            (K::I, ctrl),
            (K::B, ctrl),
            (K::B, ctrl | shift),
            (K::F2, ctrl),
            (K::F6, ctrl),
        ] {
            assert_eq!(roll_key(k, m), None, "{k} with {m:?}");
        }
        // Lock keys do not disturb the map.
        assert_eq!(roll_key(K::RIGHT, Mod::NUMMOD), Some(Key::Cursor(1, 0)));
        for (k, m, want) in [
            (K::UP, none, Key::Cursor(0, 1)),
            (K::LEFT, shift, Key::Extend(-1, 0)),
            (K::PAGEDOWN, none, Key::Cursor(0, -12)),
            (K::LEFT, ctrl, Key::Nudge(-1)),
            (K::LEFT, ctrl | shift, Key::NudgeFine(-1)),
            (K::UP, ctrl, Key::Transpose(1)),
            (K::DOWN, ctrl | shift, Key::Transpose(-12)),
            (K::RIGHT, alt, Key::Length(1)),
            (K::RIGHT, alt | shift, Key::LengthFine(1)),
            (K::UP, alt, Key::Velocity(8)),
            (K::DOWN, alt | shift, Key::Velocity(-1)),
            (K::PAGEDOWN, ctrl, Key::Scroll(3, 0)),
            (K::PAGEUP, alt, Key::Scroll(0, 6)),
            (K::TAB, shift, Key::Pick(-1)),
            (K::N, none, Key::Join(1)),
            (K::RETURN, none, Key::Insert),
            (K::RETURN, shift, Key::Toggle),
            (K::BACKSPACE, none, Key::Delete),
            (K::A, ctrl, Key::All),
            (K::D, ctrl, Key::Duplicate),
            (K::C, ctrl, Key::Copy),
            (K::X, ctrl, Key::Cut),
            (K::V, ctrl, Key::Paste),
            (K::Q, none, Key::Quantize(true, false)),
            (K::Q, shift, Key::Quantize(false, true)),
            (K::Q, alt, Key::Quantize(true, true)),
            (K::HOME, ctrl, Key::Edge(false)),
            (K::END, ctrl, Key::Edge(true)),
            (K::M, none, Key::Operate(studio::Change::Mute)),
            (K::C, none, Key::Operate(studio::Change::Chance(-1))),
            (K::C, shift, Key::Operate(studio::Change::Chance(1))),
            (K::E, none, Key::Operate(studio::Change::Repeats(1))),
            (K::O, shift, Key::Operate(studio::Change::When(-1))),
            (K::I, none, Key::Operators),
            (K::I, shift, Key::Effects),
        ] {
            assert_eq!(roll_key(k, m), Some(want));
        }
    }
}

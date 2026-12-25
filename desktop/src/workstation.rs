// SPDX-License-Identifier: GPL-3.0-or-later
//! TrackCraft desktop, sharing session and audio modules with Classic.
#[allow(dead_code)]
mod audio;
#[path = "../../skia-studio/src/bridge.rs"]
mod bridge;
#[path = "../../skia-studio/src/paint.rs"]
mod paint;
#[allow(dead_code, unused_imports)]
mod session;
#[path = "../../skia-studio/src/studio.rs"]
mod studio;
#[path = "../../skia-studio/src/workspace.rs"]
mod workspace;
use anyhow::{anyhow, Context, Result};
use bridge::Action;
use sdl2::{
    event::{Event, WindowEvent},
    keyboard::{Keycode as K, Mod},
    messagebox::*,
    mouse::{Cursor, MouseButton, SystemCursor},
    video::{GLProfile, Window},
};
use skia_safe::{gpu, ColorType, Surface};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use studio::{
    launch::grid_key,
    roll::{Key, Pointer},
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

impl Viewport {
    fn new(window: (u32, u32), drawable: (u32, u32)) -> Self {
        let (w, h) = (window.0.max(1) as f32, window.1.max(1) as f32);
        let scale = (w / 1160.)
            .min(h / 740.)
            .clamp(0.1, (w / 1440.).min(h / 900.).max(1.));
        let (width, height) = (w / scale, h / scale);
        Self {
            width,
            height,
            scale,
            sx: drawable.0 as f32 / width,
            sy: drawable.1 as f32 / height,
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
fn shortcut(k: K, m: Mod) -> Option<Action> {
    use Action::*;
    let ctrl = m.intersects(Mod::LCTRLMOD | Mod::RCTRLMOD);
    let shift = m.intersects(Mod::LSHIFTMOD | Mod::RSHIFTMOD);
    Some(match (ctrl, k) {
        (true, K::N) => New,
        (true, K::I | K::O) => Browse,
        (false, K::R) => Record,
        (false, K::TAB) => Focus(if shift { -1 } else { 1 }),
        (false, K::RETURN | K::KP_ENTER) => Activate(if shift { -1 } else { 1 }),
        (false, K::F1) => Tab(crate::bridge::Tab::Tools(0)),
        (false, K::F2) => Tab(crate::bridge::Tab::Tools(1)),
        (false, K::F3) => Tab(crate::bridge::Tab::Tools(2)),
        (false, K::F4) => Tab(crate::bridge::Tab::Tools(3)),
        (false, K::F5) => Tab(crate::bridge::Tab::Tools(4)),
        (false, K::F6) => Tab(crate::bridge::Tab::Tools(5)),
        (false, K::F7) => Tab(crate::bridge::Tab::Tools(6)),
        (false, K::F8) => Tab(crate::bridge::Tab::Tools(7)),
        (false, K::F10) => Tab(crate::bridge::Tab::Tools(9)),
        (false, K::F11) => Tab(crate::bridge::Tab::Tools(10)),
        (false, K::F12) => Tab(crate::bridge::Tab::Tools(11)),
        (false, K::F9) => Tab(crate::bridge::Tab::Tools(8)),
        (true, K::S) => Save,
        (true, K::E) => Export,
        (true, K::Z) if shift => Redo,
        (true, K::Z) => Undo,
        (true, K::Y) => Redo,
        (true, K::D) => Duplicate,
        (false, K::SPACE) => Play,
        (false, K::HOME) => Stop,
        (false, K::L) => Loop,
        (false, K::S) => Split,
        (false, K::G) => Snap,
        (false, K::F) => Fit,
        (false, K::DELETE | K::BACKSPACE) => Delete,
        (false, K::NUM_1) => Tab(crate::bridge::Tab::Devices),
        (false, K::NUM_2) => Tab(crate::bridge::Tab::Mixer),
        (false, K::NUM_3) => Tab(crate::bridge::Tab::Notes),
        (_, K::MINUS) => ZoomOut,
        (_, K::EQUALS | K::PLUS) => ZoomIn,
        (_, K::LEFT) => Previous,
        (_, K::RIGHT) => Next,
        (_, K::UP) => ScrollUp,
        (_, K::DOWN) => ScrollDown,
        _ => return None,
    })
}
/// Piano roll keys, tried before the shortcuts above while notes are shown.
/// Transport, file, undo and page keys keep their usual meaning.
/// Plain arrows move the note cursor, Shift selects, Ctrl moves notes and Alt
/// shapes them. Adding Shift to Ctrl or Alt makes a fine step or an octave.
fn roll_key(k: K, m: Mod) -> Option<Key> {
    use studio::Change::*;
    use Key::*;
    let ctrl = m.intersects(Mod::LCTRLMOD | Mod::RCTRLMOD);
    let shift = m.intersects(Mod::LSHIFTMOD | Mod::RSHIFTMOD);
    let alt = m.intersects(Mod::LALTMOD | Mod::RALTMOD);
    let (dx, dy) = match k {
        K::LEFT => (-1, 0),
        K::RIGHT => (1, 0),
        K::UP => (0, 1),
        K::DOWN => (0, -1),
        K::PAGEUP => (0, 12),
        K::PAGEDOWN => (0, -12),
        _ => (0, 0),
    };
    let arrow = matches!(k, K::LEFT | K::RIGHT | K::UP | K::DOWN);
    let page = matches!(k, K::PAGEUP | K::PAGEDOWN);
    Some(match (ctrl, alt, shift) {
        (false, false, false) if arrow || page => Cursor(dx, dy),
        (false, false, true) if arrow || page => Extend(dx, dy),
        (true, false, false) if page => Scroll(-3 * dy.signum(), 0),
        (false, true, false) if page => Scroll(0, dy.signum() * 6),
        (true, false, _) if arrow && dx != 0 => {
            if shift {
                NudgeFine(dx)
            } else {
                Nudge(dx)
            }
        }
        (true, false, _) if arrow => Transpose(if shift { dy * 12 } else { dy }),
        (false, true, _) if arrow && dx != 0 => {
            if shift {
                LengthFine(dx)
            } else {
                Length(dx)
            }
        }
        (false, true, _) if arrow => Velocity(if shift { dy } else { dy * 8 }),
        (true, false, false) => match k {
            K::A => All,
            K::C => Copy,
            K::X => Cut,
            K::V => Paste,
            K::D => Duplicate,
            K::HOME => Edge(false),
            K::END => Edge(true),
            K::MINUS | K::KP_MINUS => Height(-1),
            K::EQUALS | K::PLUS | K::KP_PLUS => Height(1),
            _ => return None,
        },
        (true, false, true) => match k {
            K::EQUALS | K::PLUS => Height(1),
            _ => return None,
        },
        (false, false, _) => match k {
            K::TAB => Pick(if shift { -1 } else { 1 }),
            K::N => Join(if shift { -1 } else { 1 }),
            K::RETURN | K::KP_ENTER if shift => Toggle,
            K::RETURN | K::KP_ENTER => Insert,
            K::DELETE | K::BACKSPACE => Delete,
            K::ESCAPE => Escape,
            K::Q => Quantize(!shift, shift),
            K::V => Ramp,
            K::LEFTBRACKET => Grid(-1),
            K::RIGHTBRACKET => Grid(1),
            K::T => Tool,
            K::P if shift => Audition,
            K::P => Listen,
            K::J => Locate,
            K::H => Help,
            K::F => Fit,
            K::M if !shift => Operate(Mute),
            K::C => Operate(Chance(if shift { 1 } else { -1 })),
            K::E => Operate(Repeats(if shift { -1 } else { 1 })),
            K::O => Operate(When(if shift { -1 } else { 1 })),
            K::I if shift => Effects,
            K::I => Operators,
            K::MINUS | K::KP_MINUS => Zoom(-1),
            K::EQUALS | K::PLUS | K::KP_PLUS => Zoom(1),
            _ => return None,
        },
        (false, true, false) if k == K::Q => Quantize(true, true),
        _ => return None,
    })
}
fn can_close(app: &mut Studio, w: &Window) -> bool {
    if app.performing() {
        app.status = "Press Space to finish the performance before closing".into();
        return false;
    }
    if app.recording() || app.midi_recording() {
        app.status = "Stop recording with R before closing".into();
        return false;
    }
    if app.busy() {
        app.status = "Finishing output. Close when complete.".into();
        return false;
    }
    if !app.dirty() {
        return true;
    }
    let buttons = [
        ButtonData {
            flags: MessageBoxButtonFlag::ESCAPEKEY_DEFAULT
                | MessageBoxButtonFlag::RETURNKEY_DEFAULT,
            button_id: 0,
            text: "Keep editing",
        },
        ButtonData {
            flags: MessageBoxButtonFlag::NOTHING,
            button_id: 1,
            text: "Discard changes",
        },
    ];
    matches!(show_message_box(MessageBoxFlag::WARNING,&buttons,"TrackCraft","Unsaved changes. Keep editing and use Ctrl+S to save a copy, or discard?",w,None),Ok(ClickedButton::CustomButton(b)) if b.button_id==1)
}
fn report(app: &mut Studio, r: Result<()>) {
    if let Err(e) = r {
        eprintln!("{e:#}");
        app.status = format!("{e:#}");
    }
}
fn run() -> Result<()> {
    let path = std::env::args_os().nth(1).map(PathBuf::from);
    let mut app = Studio::new(path.as_deref())?;
    let sdl = sdl2::init().map_err(|e| anyhow!(e))?;
    let video = sdl.video().map_err(|e| anyhow!(e))?;
    let attrs = video.gl_attr();
    attrs.set_context_profile(GLProfile::Core);
    attrs.set_context_version(3, 3);
    attrs.set_alpha_size(8);
    attrs.set_stencil_size(8);
    attrs.set_double_buffer(true);
    let (w, h) = video
        .display_usable_bounds(0)
        .map(|b| (b.width().min(1440), b.height().saturating_sub(52).min(900)))
        .unwrap_or((1280, 800));
    let mut window = video
        .window("TrackCraft • Skia Studio", w, h)
        .position_centered()
        .resizable()
        .allow_highdpi()
        .opengl()
        .build()?;
    window.set_minimum_size(860, 560)?;
    let _gl = window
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
    let mut ctx = gpu::direct_contexts::make_gl(interface, None)
        .context("Skia could not initialize OpenGL")?;
    let mut size = window.drawable_size();
    let mut surface = render_target(&mut ctx, size)?;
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
    let mut redraw = true;
    let mut last = Instant::now();
    let text_input = video.text_input();
    text_input.stop();
    'running: loop {
        if app.library_typing() != text_input.is_active() {
            if app.library_typing() {
                text_input.start()
            } else {
                text_input.stop()
            }
        }
        let mut events = Vec::new();
        if !redraw && !app.animating() {
            if let Some(e) = pump.wait_event_timeout(if app.busy() { 50 } else { 350 }) {
                events.push(e)
            }
        }
        events.extend(pump.poll_iter());
        let window_size = window.size();
        let next = window.drawable_size();
        if next.0 > 0 && next.1 > 0 && next != size {
            size = next;
            surface = render_target(&mut ctx, size)?;
            redraw = true;
        }
        let Viewport {
            width,
            height,
            scale,
            sx,
            sy,
        } = Viewport::new(window_size, size);
        for e in events {
            redraw = true;
            let m = sdl.keyboard().mod_state();
            app.modifiers(
                m.intersects(Mod::LSHIFTMOD | Mod::RSHIFTMOD),
                m.intersects(Mod::LCTRLMOD | Mod::RCTRLMOD),
                m.intersects(Mod::LALTMOD | Mod::RALTMOD),
            );
            let r = match e {
                Event::Quit { .. }
                | Event::Window {
                    win_event: WindowEvent::Close,
                    ..
                } => {
                    let result = app.release();
                    report(&mut app, result);
                    if can_close(&mut app, &window) {
                        break 'running;
                    }
                    Ok(())
                }
                Event::TextInput { text, .. } if app.library_typing() => app.library_text(&text),
                Event::KeyDown {
                    keycode: Some(k),
                    keymod: m,
                    repeat,
                    ..
                } if app.patch_takes(k, m).is_some() => match app.patch_takes(k, m) {
                    Some(key) => app.patch_key(key, repeat),
                    None => Ok(()),
                },
                Event::KeyDown {
                    keycode: Some(K::ESCAPE),
                    ..
                } if app.library_active() => app.library_text("\u{1b}"),
                Event::KeyDown {
                    keycode: Some(k),
                    repeat,
                    ..
                } if app.library_typing() => match k {
                    K::BACKSPACE => app.library_text("\u{8}"),
                    K::RETURN | K::KP_ENTER if !repeat => app.library_text("\n"),
                    _ => Ok(()),
                },
                Event::DropFile { filename, .. } => app.drop_file(Path::new(&filename)),
                Event::KeyDown {
                    keycode: Some(k),
                    keymod: m,
                    repeat,
                    ..
                } if app.roll_ready() && roll_key(k, m).is_some() => match roll_key(k, m) {
                    Some(key) => app.roll_key(key, repeat),
                    None => Ok(()),
                },
                Event::KeyDown {
                    keycode: Some(k),
                    keymod: m,
                    repeat,
                    ..
                } if app.grid_ready() && grid_key(k, m).is_some() => match grid_key(k, m) {
                    Some(key) => app.grid_key(key, repeat),
                    None => Ok(()),
                },
                Event::KeyUp { keycode, .. } => {
                    let r = app.roll_key_up();
                    if matches!(keycode, Some(K::RETURN | K::KP_ENTER)) {
                        r.and(app.grid_key_up())
                    } else {
                        r
                    }
                }
                Event::KeyDown {
                    keycode: Some(k),
                    keymod: m,
                    repeat: false,
                    ..
                } => {
                    let ctrl = m.intersects(Mod::LCTRLMOD | Mod::RCTRLMOD);
                    let shift = m.intersects(Mod::LSHIFTMOD | Mod::RSHIFTMOD);
                    if ctrl && shift && k == K::B {
                        app.bounce_track()
                    } else if ctrl && shift && k == K::E {
                        app.open_mastering()
                    } else if ctrl && k == K::F4 {
                        app.open_note_effects()
                    } else if ctrl && k == K::F6 {
                        app.open_routing()
                    } else if ctrl && k == K::B {
                        app.library_open(0)
                    } else if ctrl && shift && k == K::S {
                        app.library_open(1)
                    } else if ctrl && k == K::F2 {
                        app.library_open(if shift { 3 } else { 2 })
                    } else if let Some(a) = shortcut(k, m) {
                        app.keyboard(a)
                    } else {
                        Ok(())
                    }
                }
                Event::MouseButtonDown {
                    mouse_btn: MouseButton::Right,
                    x,
                    y,
                    ..
                } => app.secondary(x as f32 / scale, y as f32 / scale),
                Event::MouseButtonDown {
                    mouse_btn: MouseButton::Middle,
                    x,
                    y,
                    ..
                } => {
                    sdl.mouse().capture(true);
                    app.patch_middle(x as f32 / scale, y as f32 / scale)
                }
                Event::MouseWheel {
                    x,
                    y,
                    mouse_x,
                    mouse_y,
                    ..
                } => app.wheel(
                    mouse_x as f32 / scale,
                    mouse_y as f32 / scale,
                    x as f32,
                    y as f32,
                ),
                Event::MouseButtonDown {
                    mouse_btn: MouseButton::Left,
                    x,
                    y,
                    ..
                } => {
                    sdl.mouse().capture(true);
                    app.press(x as f32 / scale, y as f32 / scale)
                }
                Event::MouseMotion { x, y, .. } => {
                    app.motion(x as f32 / scale, y as f32 / scale);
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
                    sdl.mouse().capture(false);
                    app.release()
                }
                _ => Ok(()),
            };
            report(&mut app, r)
        }
        let cursor = match app.hover {
            _ if app.roll_pointer().is_some() => match app.roll_pointer() {
                Some(Pointer::Hand) => 1,
                Some(Pointer::Resize) => 2,
                Some(Pointer::Level) => 3,
                Some(Pointer::Move) => 4,
                Some(Pointer::Draw) => 5,
                Some(Pointer::Arrow) | None => 0,
            },
            Some(Action::Left(..) | Action::Right(..) | Action::Pan(_)) => 2,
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
            Some(Action::Grid(studio::launch::Part::Area)) => 0,
            Some(_) => 1,
            None => 0,
        };
        if current != cursor {
            if let Some(c) = &cursors[cursor] {
                c.set()
            }
            current = cursor;
        }
        redraw |= app.animating() || app.busy();
        let r = app.tick();
        report(&mut app, r);
        if !redraw {
            continue;
        }
        let remaining = Duration::from_millis(16).saturating_sub(last.elapsed());
        if !remaining.is_zero() {
            std::thread::sleep(remaining)
        }
        last = Instant::now();
        app.refresh_tools(height);
        let canvas = surface.canvas();
        canvas.clear(skia_safe::Color::BLACK);
        canvas.save();
        canvas.scale((sx, sy));
        let mut hits = std::mem::take(&mut app.hits);
        hits.clear();
        workspace::draw(
            &mut paint::Draw {
                canvas,
                fonts: &fonts,
                hits: &mut hits,
                sx,
                sy,
            },
            &app.view(),
            width,
            height,
        );
        app.hits = hits;
        canvas.restore();
        ctx.flush_and_submit();
        window.gl_swap_window();
        redraw = false;
    }
    Ok(())
}
fn main() {
    if audio::plugins::run_helper() {
        return;
    }
    if let Err(e) = run() {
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
    use skia_safe::{surfaces, Color};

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
            let held = app.view().session.tracks[3].lane.slot(4).cloned();
            let there = app.view().session.tracks[3].lane.slot(7).cloned();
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
            for _ in 0..3 {
                app.motion(area.x + area.w - 1., b.y + 8.);
                std::thread::sleep(Duration::from_millis(130));
                frame(&mut app, window, density)?;
            }
            assert!(app.view().live.left > 0);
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
            assert!(roll_key(k, m).is_none() || own || zoom, "roll: {k} {m:?}");
            assert!(grid_key(k, m).is_none() || own, "grid: {k} {m:?}");
            let patch = studio::patch::patch_key(k, m, false);
            assert!(patch.is_none() || own || zoom, "patch: {k} {m:?}");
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
            app.keyboard(Action::Tab(bridge::Tab::Tools(11)))?;
            let empty = frame(&mut app, window, density)?;
            app.patch_key(Key::Load, false)?;
            app.library_text("ladder")?;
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
        app.keyboard(Action::Tab(bridge::Tab::Tools(11)))?;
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
                let now = Instant::now();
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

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
use studio::Studio;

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
                    repeat: false,
                    ..
                } => {
                    let ctrl = m.intersects(Mod::LCTRLMOD | Mod::RCTRLMOD);
                    let shift = m.intersects(Mod::LSHIFTMOD | Mod::RSHIFTMOD);
                    if ctrl && shift && k == K::B {
                        app.bounce_track()
                    } else if ctrl && shift && k == K::E {
                        app.open_mastering()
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
                } => app.adjust_at(x as f32 / scale, y as f32 / scale, -1),
                Event::MouseWheel { y, .. } if y != 0 => app.action(if y > 0 {
                    Action::ZoomIn
                } else {
                    Action::ZoomOut
                }),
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
                    mouse_btn: MouseButton::Left,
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
}

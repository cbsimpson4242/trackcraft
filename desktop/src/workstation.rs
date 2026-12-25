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
    clip,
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
            K::MINUS | K::KP_MINUS => Zoom(-1),
            K::EQUALS | K::PLUS | K::KP_PLUS => Zoom(1),
            _ => return None,
        },
        (false, true, false) if k == K::Q => Quantize(true, true),
        _ => return None,
    })
}
/// Keys for the audio clip editor, tried first while it is shown. Transport,
/// file, undo and page keys keep their usual meaning. Plain arrows move the
/// cursor, Shift marks a region, Ctrl moves what is selected and Alt trims.
fn wave_key(k: K, m: Mod) -> Option<clip::Key> {
    use clip::{Key::*, Knob, Slices};
    let ctrl = m.intersects(Mod::LCTRLMOD | Mod::RCTRLMOD);
    let shift = m.intersects(Mod::LSHIFTMOD | Mod::RSHIFTMOD);
    let alt = m.intersects(Mod::LALTMOD | Mod::RALTMOD);
    let (dx, dy) = match k {
        K::LEFT => (-1, 0),
        K::RIGHT => (1, 0),
        K::UP => (0, 1),
        K::DOWN => (0, -1),
        _ => (0, 0),
    };
    let back = if shift { -1 } else { 1 };
    let cut = match (shift, alt) {
        (true, _) => Slices::Markers,
        (_, true) => Slices::Grid,
        _ => Slices::Onsets,
    };
    Some(match (ctrl, alt) {
        (false, false) if dx != 0 && shift => Extend(dx),
        (false, false) if dx != 0 => Cursor(dx),
        (false, false) if dy != 0 => Level(dy, shift),
        (true, false) if dx != 0 => Nudge(dx, shift),
        (true, false) if dy != 0 => Knob(Knob::Pitch, dy, shift),
        (false, true) if dx != 0 => Trim(shift, dx),
        (false, true) if dy != 0 => Knob(Knob::Gain, dy, shift),
        (true, false) if !shift => match k {
            K::HOME => Edge(false),
            K::END => Edge(true),
            _ => return None,
        },
        (false, true) => match k {
            K::C => Slice(cut),
            K::K => Kit(cut),
            _ => return None,
        },
        (false, false) => match k {
            K::TAB => Pick(back),
            K::N => Onset(back),
            K::RETURN | K::KP_ENTER => Add,
            K::DELETE | K::BACKSPACE => Remove,
            K::ESCAPE => Escape,
            K::E => Lane(back),
            K::M => Mode(back),
            K::A => Option(back),
            K::O => Knob(Knob::Sense, back, false),
            K::COMMA => Knob(Knob::Pan, -1, false),
            K::PERIOD => Knob(Knob::Pan, 1, false),
            K::SEMICOLON => Knob(Knob::Strength, -1, false),
            K::QUOTE => Knob(Knob::Strength, 1, false),
            K::LEFTBRACKET => Grid(-1),
            K::RIGHTBRACKET => Grid(1),
            K::Q => Quantize,
            K::W if shift => Fit,
            K::W => Follow,
            K::C => Slice(cut),
            K::K => Kit(cut),
            K::V => Reverse,
            K::Z => Normalize(shift),
            K::P => Loop,
            K::J => Locate,
            K::X if shift => Next,
            K::X => Consolidate,
            K::U => Crop,
            K::PAGEUP => Scroll(-1),
            K::PAGEDOWN => Scroll(1),
            K::F => Whole,
            K::H => Help,
            K::MINUS | K::KP_MINUS => Zoom(-1),
            K::EQUALS | K::PLUS | K::KP_PLUS => Zoom(1),
            _ => return None,
        },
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
                } if app.wave_ready() && wave_key(k, m).is_some() => match wave_key(k, m) {
                    Some(key) => app.wave_key(key, repeat),
                    None => Ok(()),
                },
                Event::KeyUp { .. } => app.wave_key_up().and_then(|_| app.roll_key_up()),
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
                } => app.secondary(x as f32 / scale, y as f32 / scale),
                Event::MouseWheel {
                    x,
                    y,
                    mouse_x,
                    mouse_y,
                    ..
                } => {
                    let at = (mouse_x as f32 / scale, mouse_y as f32 / scale);
                    if app.wave_wheel(at.0, at.1, x as f32, y as f32) {
                        Ok(())
                    } else {
                        app.wheel(at.0, at.1, x as f32, y as f32)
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
            _ if app.roll_pointer().or(app.wave_pointer()).is_some() => {
                match app.roll_pointer().or(app.wave_pointer()) {
                    Some(Pointer::Hand) => 1,
                    Some(Pointer::Resize) => 2,
                    Some(Pointer::Level) => 3,
                    Some(Pointer::Move) => 4,
                    Some(Pointer::Draw) => 5,
                    Some(Pointer::Arrow) | None => 0,
                }
            }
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
        ] {
            assert_eq!(roll_key(k, m), Some(want));
        }
    }
}

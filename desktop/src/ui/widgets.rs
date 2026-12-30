// SPDX-License-Identifier: GPL-3.0-or-later
//! Compact workstation controls shared by the transport, headers and dock.
use super::*;
use crate::audio::exact::Exact;
use std::ops::RangeInclusive;

/// Slightly raised surface for cards, strips and the focused lane.
pub(super) const RAISED: Color32 = Color32::from_rgb(27, 27, 30);

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Icon {
    Home,
    Play,
    Pause,
    Stop,
    Record,
    Loop,
    Power,
    Left,
    Right,
    Up,
    Down,
    Close,
    Return,
}

pub(super) fn draw_icon(p: &Painter, icon: Icon, c: Pos2, r: f32, color: Color32) {
    let at = |x: f32, y: f32| c + vec2(x, y) * r;
    let line = Stroke::new(1.5, color);
    let solid = |points: Vec<Pos2>| {
        p.add(Shape::convex_polygon(points, color, Stroke::NONE));
    };
    match icon {
        Icon::Home => {
            p.vline(c.x - r * 0.8, c.y - r * 0.8..=c.y + r * 0.8, line);
            solid(vec![at(0.8, -0.85), at(0.8, 0.85), at(-0.45, 0.)]);
        }
        Icon::Play => solid(vec![at(-0.65, -0.95), at(0.95, 0.), at(-0.65, 0.95)]),
        Icon::Pause => {
            for x in [-0.45, 0.45] {
                p.rect_filled(
                    Rect::from_center_size(at(x, 0.), vec2(r * 0.5, r * 1.8)),
                    0,
                    color,
                );
            }
        }
        Icon::Stop => {
            p.rect_filled(Rect::from_center_size(c, Vec2::splat(r * 1.6)), 0, color);
        }
        Icon::Record => {
            p.circle_filled(c, r * 0.9, color);
        }
        Icon::Loop => {
            p.rect_stroke(
                Rect::from_center_size(c, vec2(r * 2.3, r * 1.4)),
                3,
                line,
                StrokeKind::Middle,
            );
            solid(vec![at(-0.2, -1.25), at(0.55, -0.7), at(-0.2, -0.15)]);
        }
        Icon::Power => {
            p.circle_stroke(c, r * 0.8, line);
            p.circle_filled(c, r * 0.35, color);
        }
        Icon::Left => solid(vec![at(0.5, -0.8), at(0.5, 0.8), at(-0.7, 0.)]),
        Icon::Right => solid(vec![at(-0.5, -0.8), at(0.7, 0.), at(-0.5, 0.8)]),
        Icon::Up => solid(vec![at(0., -0.6), at(0.85, 0.5), at(-0.85, 0.5)]),
        Icon::Down => solid(vec![at(-0.85, -0.5), at(0.85, -0.5), at(0., 0.6)]),
        Icon::Close => {
            p.line_segment([at(-0.65, -0.65), at(0.65, 0.65)], line);
            p.line_segment([at(-0.65, 0.65), at(0.65, -0.65)], line);
        }
        Icon::Return => {
            p.line_segment([at(-0.3, 0.), at(1., 0.)], line);
            p.vline(c.x + r, c.y - r * 0.7..=c.y, line);
            solid(vec![at(-0.2, -0.7), at(-0.2, 0.7), at(-1., 0.)]);
        }
    }
}

pub(super) fn icon_at(
    ui: &Ui,
    rect: Rect,
    id: Id,
    icon: Icon,
    fill: Color32,
    color: Color32,
    hint: &str,
) -> Response {
    let r = ui.interact(rect, id, Sense::click());
    let hot = r.hovered() || r.has_focus();
    ui.painter().rect(
        rect,
        2,
        if hot && fill == CELL {
            Color32::from_rgb(46, 46, 50)
        } else {
            fill
        },
        Stroke::new(1., if hot { Color32::from_gray(120) } else { RULE }),
        StrokeKind::Inside,
    );
    let size = (rect.height() * 0.22).clamp(3.5, 7.);
    draw_icon(ui.painter(), icon, rect.center(), size, color);
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), hint));
    r.on_hover_text(hint)
}
pub(super) fn icon_button(
    ui: &mut Ui,
    icon: Icon,
    size: Vec2,
    fill: Color32,
    color: Color32,
    hint: &str,
) -> Response {
    let (id, rect) = ui.allocate_space(size);
    icon_at(ui, rect, id, icon, fill, color, hint)
}

/// Lettered toggle (mute, solo) painted at a fixed position.
pub(super) fn chip_at(
    ui: &Ui,
    rect: Rect,
    id: Id,
    label: &str,
    on: bool,
    active: Color32,
    hint: &str,
) -> bool {
    let r = ui.interact(rect, id, Sense::click());
    let hot = r.hovered() || r.has_focus();
    ui.painter().rect(
        rect,
        2,
        if on { active } else { CELL },
        Stroke::new(1., if hot { Color32::from_gray(140) } else { RULE }),
        StrokeKind::Inside,
    );
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(11.5),
        if on { BG } else { TEXT },
    );
    r.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, ui.is_enabled(), on, hint));
    let clicked = r.clicked();
    r.on_hover_text(hint);
    clicked
}

/// One-line text truncated with an ellipsis.
pub(super) fn clipped(ui: &Ui, p: &Painter, pos: Pos2, width: f32, s: &str, size: f32, c: Color32) {
    let mut job = text::LayoutJob::single_section(
        s.to_owned(),
        TextFormat::simple(FontId::proportional(size), c),
    );
    job.wrap = text::TextWrapping::truncate_at_width(width.max(8.));
    let galley = ui.fonts(|f| f.layout_job(job));
    p.galley(pos, galley, c);
}

/// Level bar on a -60..0 dB scale. Anything at or above full scale turns red.
pub(super) fn meter(p: &Painter, rect: Rect, level: f32, vertical: bool) {
    p.rect_filled(rect, 0, Color32::from_rgb(38, 38, 42));
    if level <= 0.001 {
        return;
    }
    let t = ((20. * level.log10() + 60.) / 60.).clamp(0., 1.);
    let bar = if vertical {
        Rect::from_min_max(
            pos2(rect.left(), rect.bottom() - rect.height() * t),
            rect.max,
        )
    } else {
        Rect::from_min_size(rect.min, vec2(rect.width() * t, rect.height()))
    };
    let color = if level >= 1. {
        RED
    } else {
        Color32::from_gray(204)
    };
    p.rect_filled(bar, 0, color);
}

pub(super) fn db(v: f64) -> String {
    if v < 0.0005 {
        "-inf dB".into()
    } else {
        format!("{:+.1} dB", 20. * v.log10())
    }
}
/// Numeric gain entry in decibels over a linear 0..max value.
pub(super) fn gain_value(ui: &mut Ui, v: &mut f64, max: f64) -> Response {
    ui.add(
        DragValue::new(v)
            .range(0.0..=max)
            .speed(0.005)
            .update_while_editing(false)
            .custom_formatter(|v, _| db(v))
            .custom_parser(|s| {
                let s = s
                    .trim()
                    .trim_end_matches("dB")
                    .trim_end_matches("db")
                    .trim();
                if s.eq_ignore_ascii_case("-inf") {
                    return Some(0.);
                }
                s.parse::<f64>().ok().map(|d| 10f64.xpowf(d / 20.))
            }),
    )
    .on_hover_text("Drag, or click to type a level in dB")
}

/// Horizontal value bar filled from `origin`. Double-click restores `reset`,
/// Shift-drag is fine adjustment.
pub(super) fn bar_at(
    ui: &Ui,
    rect: Rect,
    id: Id,
    v: &mut f64,
    range: RangeInclusive<f64>,
    origin: f64,
    reset: f64,
) -> Response {
    let (lo, hi) = range.into_inner();
    let mut r = ui
        .interact(rect, id, Sense::click_and_drag())
        .on_hover_cursor(CursorIcon::ResizeHorizontal);
    if r.double_clicked() {
        *v = reset;
        r.mark_changed();
    } else if r.dragged_by(PointerButton::Primary) && r.drag_delta().x != 0. {
        let fine = if ui.input(|i| i.modifiers.shift) {
            0.2
        } else {
            1.
        };
        let step = (r.drag_delta().x * fine / rect.width()) as f64 * (hi - lo);
        *v = (*v + step).clamp(lo, hi);
        r.mark_changed();
    }
    let x = |v: f64| rect.left() + rect.width() * ((v - lo) / (hi - lo)).clamp(0., 1.) as f32;
    let y = rect.center().y;
    let p = ui.painter();
    let hot = r.hovered() || r.dragged();
    p.hline(
        rect.x_range(),
        y,
        Stroke::new(3., Color32::from_rgb(48, 48, 52)),
    );
    let (a, b) = (x(origin), x(*v));
    p.hline(a.min(b)..=a.max(b), y, Stroke::new(3., RED));
    if origin > lo {
        p.vline(a, y - 4.0..=y + 4., Stroke::new(1., DIM));
    }
    p.rect_filled(
        Rect::from_center_size(pos2(b, y), vec2(4., 12.)),
        1,
        if hot { HI } else { Color32::from_gray(204) },
    );
    r
}
pub(super) fn bar(
    ui: &mut Ui,
    size: Vec2,
    v: &mut f64,
    range: RangeInclusive<f64>,
    origin: f64,
    reset: f64,
) -> Response {
    let (id, rect) = ui.allocate_space(size);
    bar_at(ui, rect, id, v, range, origin, reset)
}

/// Vertical gain fader with a square-law taper and an integrated meter.
pub(super) fn fader(ui: &mut Ui, size: Vec2, v: &mut f64, max: f64, level: f32) -> Response {
    let (id, rect) = ui.allocate_space(size);
    let mut r = ui
        .interact(rect, id, Sense::click_and_drag())
        .on_hover_cursor(CursorIcon::ResizeVertical);
    let track = rect.shrink2(vec2(0., 7.));
    if r.double_clicked() {
        *v = 1f64.min(max);
        r.mark_changed();
    } else if r.dragged_by(PointerButton::Primary) && r.drag_delta().y != 0. {
        let fine = if ui.input(|i| i.modifiers.shift) {
            0.2
        } else {
            1.
        };
        let t = (*v / max).sqrt() - (r.drag_delta().y * fine / track.height().max(1.)) as f64;
        *v = t.clamp(0., 1.).powi(2) * max;
        r.mark_changed();
    }
    let y = |v: f64| track.bottom() - track.height() * (v / max).clamp(0., 1.).sqrt() as f32;
    let p = ui.painter();
    let x = rect.left() + 13.;
    for mark in [2., 1., 0.5, 0.25, 0.0625, 0.] {
        if mark <= max {
            p.hline(
                x - 8.0..=x + 8.,
                y(mark),
                Stroke::new(1., Color32::from_gray(if mark == 1. { 120 } else { 56 })),
            );
        }
    }
    p.vline(
        x,
        track.y_range(),
        Stroke::new(3., Color32::from_rgb(48, 48, 52)),
    );
    p.vline(x, y(*v)..=track.bottom(), Stroke::new(3., RED));
    let cap = Rect::from_center_size(pos2(x, y(*v)), vec2(22., 11.));
    p.rect(
        cap,
        2,
        if r.hovered() || r.dragged() {
            HI
        } else {
            Color32::from_gray(204)
        },
        Stroke::new(1., BG),
        StrokeKind::Outside,
    );
    p.hline(cap.x_range(), cap.center().y, Stroke::new(1., BG));
    meter(
        p,
        Rect::from_min_max(
            pos2(rect.right() - 6., track.top()),
            pos2(rect.right(), track.bottom()),
        ),
        level,
        true,
    );
    r
}

/// Label, slider and numeric entry on one row.
pub(super) fn param<N: emath::Numeric>(
    ui: &mut Ui,
    label: &str,
    v: &mut N,
    range: RangeInclusive<N>,
    suffix: &str,
    log: bool,
) -> bool {
    let span = range.end().to_f64() - range.start().to_f64();
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(62., 22.), Sense::hover());
        ui.painter().text(
            rect.left_center(),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(12.),
            TEXT,
        );
        ui.spacing_mut().slider_width = 92.;
        let slider = ui
            .add(
                Slider::new(v, range.clone())
                    .show_value(false)
                    .logarithmic(log),
            )
            .changed();
        let entry = ui
            .add(
                DragValue::new(v)
                    .range(range)
                    .speed(span / 400.)
                    .max_decimals(if N::INTEGRAL || span > 100. {
                        0
                    } else if span > 20. {
                        1
                    } else {
                        3
                    })
                    .suffix(suffix)
                    .update_while_editing(false),
            )
            .changed();
        slider || entry
    })
    .inner
}

/// Titled surface used across the dock editors.
pub(super) fn card(ui: &mut Ui, title: &str, width: f32, body: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(RAISED)
        .stroke(Stroke::new(1., RULE))
        .corner_radius(2)
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.set_width(width);
                if !title.is_empty() {
                    ui.label(RichText::new(title).size(13.).color(HI));
                    ui.add_space(2.);
                }
                body(ui);
            });
        });
}
/// Horizontally flowing cards that scroll when the dock is small.
pub(super) fn rail(ui: &mut Ui, id: &str, body: impl FnOnce(&mut Ui)) {
    ScrollArea::both()
        .id_salt(id)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 8.;
                body(ui);
            });
        });
}
/// White primary action.
pub(super) fn primary(label: &str) -> Button<'static> {
    Button::new(text(label, BG))
        .fill(HI)
        .stroke(Stroke::new(1., HI))
}
/// Segmented choice cell.
pub(super) fn choice(ui: &mut Ui, on: bool, label: &str, hint: &str) -> bool {
    ui.add(
        Button::new(text(label, if on { BG } else { TEXT }))
            .fill(if on { HI } else { CELL })
            .stroke(Stroke::new(1., if on { HI } else { RULE })),
    )
    .on_hover_text(hint)
    .clicked()
}

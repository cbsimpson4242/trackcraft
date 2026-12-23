// SPDX-License-Identifier: GPL-3.0-or-later
//! Workspace presentation. Reads a `View`, paints it and registers hits.
use crate::{
    bridge::{Action, Tab, View},
    paint::Draw,
    session::{Clip, Device, Fx, Track, PEAK, RATE},
};

const INK: u32 = 0x070708;
const WELL: u32 = 0x0C0C0E;
const BASE: u32 = 0x121214;
const PANEL: u32 = 0x18181B;
const RAISED: u32 = 0x232327;
const EDGE: u32 = 0x38383D;
const RULE: u32 = 0x2B2B2F;
const TEXT: u32 = 0xF2F2F0;
const MID: u32 = 0xB0B0B3;
const DIM: u32 = 0x8E8E94;
const FAINT: u32 = 0x55555B;
const RED: u32 = 0xEA423A;
const HOT: u32 = 0xFF7A68;
const TINT: u32 = 0x2A1311;
/// Track identity, shared by headers, clips, mixer and notes.
const COLORS: [u32; 6] = [0xE08A4A, 0x3FAE9E, 0x6595DE, 0xA583DB, 0xD16F98, 0x93AD4C];

const ROWS: usize = 6;
const TOP: f32 = 52.;
const TOOLS: f32 = 36.;
const RULER: f32 = 34.;
const SIDE: f32 = 184.;
const HEAD: f32 = 176.;
const FOOT: f32 = 24.;
const SCROLL: f32 = 16.;
const NAMES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

pub fn draw(d: &mut Draw<'_>, v: &View<'_>, w: f32, h: f32) {
    d.rect(0., 0., w, h, 0., INK);
    let low = (h * 0.33).clamp(268., 320.);
    let split = h - FOOT - low;
    arrangement(d, v, SIDE + 1., TOP, w - SIDE - 1., split - TOP);
    inspector(d, v, TOP, split - TOP);
    lower(d, v, w, split + 1., low - 1.);
    header(d, v, w);
    footer(d, v, w, h - FOOT);
}

// ---------------------------------------------------------------- helpers

fn mix(a: u32, b: u32, t: f32) -> u32 {
    let t = t.clamp(0., 1.);
    [16, 8, 0].iter().fold(0, |out, &s| {
        let (p, q) = ((a >> s & 255) as f32, (b >> s & 255) as f32);
        out | ((p + (q - p) * t).round() as u32) << s
    })
}
fn color(i: usize) -> u32 {
    COLORS[i % COLORS.len()]
}
fn polar(cx: f32, cy: f32, r: f32, deg: f32) -> (f32, f32) {
    let (s, c) = deg.to_radians().sin_cos();
    (cx + r * c, cy + r * s)
}
/// 0 idle, 0.5 hovered, 1 pressed.
fn heat(v: &View<'_>, a: Action) -> f32 {
    if v.active == Some(a) {
        1.
    } else if v.hover == Some(a) && v.active.is_none() {
        0.5
    } else {
        0.
    }
}
fn shade(d: &mut Draw<'_>, x: f32, y: f32, w: f32, h: f32, top: u32, bottom: u32) {
    let n = (h / 2.).ceil().max(1.) as usize;
    for i in 0..n {
        let yy = i as f32 * 2.;
        let c = mix(top, bottom, i as f32 / (n.max(2) - 1) as f32);
        d.rect(x, y + yy, w, (h - yy).min(2.), 0., c);
    }
}
fn fit(d: &mut Draw<'_>, label: &str, size: f32, max: f32) -> String {
    if d.measure(label, size) <= max {
        return label.into();
    }
    let mut chars: Vec<char> = label.chars().collect();
    while chars.pop().is_some() {
        let short: String = chars.iter().collect::<String>().trim_end().to_string() + "…";
        if d.measure(&short, size) <= max {
            return short;
        }
    }
    String::new()
}
fn beat(v: &View<'_>) -> f64 {
    RATE as f64 * 60. / v.session.bpm.max(1) as f64
}
fn bars(v: &View<'_>, frame: u64) -> String {
    let six = ((frame as f64 + 1.) / beat(v) * 4.) as u64;
    format!("{}.{}.{}", six / 16 + 1, six / 4 % 4 + 1, six % 4 + 1)
}
fn clock(frame: u64) -> String {
    let ms = frame * 1000 / RATE as u64;
    format!("{:02}:{:02}.{:03}", ms / 60000, ms / 1000 % 60, ms % 1000)
}
fn db(x: f64) -> String {
    if x < 0.001 {
        "-inf dB".into()
    } else {
        // Avoid printing negative zero at unity.
        format!("{:.1} dB", (200. * x.log10()).round() / 10. + 0.)
    }
}
fn pan_text(p: f64) -> String {
    let n = (p * 100.).round() as i32;
    match n {
        0 => "C".into(),
        n if n < 0 => format!("{} L", -n),
        n => format!("{n} R"),
    }
}
/// Meter position over -54..+6 dB.
fn meter_at(x: f32) -> f32 {
    ((20. * x.max(1e-6).log10() + 54.) / 60.).clamp(0., 1.)
}
fn audible(v: &View<'_>, t: &Track) -> bool {
    !t.lane.mute && (t.lane.solo || !v.session.tracks.iter().any(|t| t.lane.solo))
}
/// Clip gain at a source frame, following both fades.
fn fade(c: &Clip, src: f64) -> f32 {
    let ramp = |(a, b): (u64, u64)| {
        if b > a {
            ((src - a as f64) / (b - a) as f64).clamp(0., 1.) as f32
        } else {
            1.
        }
    };
    let out = c.fade_out.filter(|(a, b)| b > a).map_or(0., ramp);
    c.fade_in.map_or(1., ramp) * (1. - out)
}
/// Raised key cap. `lit` fills it with `accent`.
#[allow(clippy::too_many_arguments)]
fn key(d: &mut Draw<'_>, x: f32, y: f32, w: f32, h: f32, lit: bool, accent: u32, heat: f32) {
    d.rect(x, y, w, h + 1., 4., INK);
    let face = if lit { accent } else { 0x2C2C31 };
    let lift = mix(face, 0xFFFFFF, if lit { 0.22 } else { 0.14 });
    d.rect(x + 1., y + 1., w - 2., h - 2., 3., lift);
    let face = if heat >= 1. {
        mix(face, INK, 0.3)
    } else {
        mix(face, 0xFFFFFF, heat * 0.18)
    };
    d.rect(x + 1., y + 2., w - 2., h - 3., 3., face);
}
/// Icon key with optional label. Disabled keys stay visible but take no hits.
#[allow(clippy::too_many_arguments)]
fn button(
    d: &mut Draw<'_>,
    v: &View<'_>,
    a: Action,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    label: &str,
    lit: bool,
    enabled: bool,
) {
    let hot = if enabled { heat(v, a) } else { 0. };
    // Running transport is solid. Mode toggles stay quieter.
    let solid = a == Action::Play;
    key(d, x, y, w, h, lit, if solid { RED } else { 0x4A1F1B }, hot);
    let ink = match (enabled, lit) {
        (false, _) => FAINT,
        (true, true) if solid => 0x1A0806,
        (true, true) => HOT,
        (true, false) => TEXT,
    };
    let cx = if label.is_empty() {
        x + w / 2.
    } else {
        x + 15.
    };
    icon(d, a, cx, y + h / 2., ink);
    if !label.is_empty() {
        d.text(x + 27., y + h / 2., 11., label, ink);
    }
    if enabled {
        d.hit(a, x, y, w, h);
    }
}
fn icon(d: &mut Draw<'_>, a: Action, x: f32, y: f32, c: u32) {
    let tri = |d: &mut Draw<'_>, x: f32, y: f32, dx: f32, dy: f32| {
        // Tip along (dx, dy), base across it.
        d.poly(
            &[
                (x + dx, y + dy),
                (x - dx * 0.6 + dy, y - dy * 0.6 - dx),
                (x - dx * 0.6 - dy, y - dy * 0.6 + dx),
            ],
            c,
        )
    };
    match a {
        Action::Play => d.poly(&[(x - 4.5, y - 6.5), (x + 7., y), (x - 4.5, y + 6.5)], c),
        Action::Stop => d.rect(x - 5., y - 5., 10., 10., 1., c),
        Action::Loop => {
            d.path(
                &[(x - 7., y + 1.), (x - 7., y - 4.), (x + 4., y - 4.)],
                1.6,
                c,
            );
            d.path(
                &[(x + 7., y - 1.), (x + 7., y + 4.), (x - 4., y + 4.)],
                1.6,
                c,
            );
            tri(d, x + 4., y - 4., 3.4, 0.);
            tri(d, x - 4., y + 4., -3.4, 0.);
        }
        Action::Undo | Action::Redo => {
            let s = if a == Action::Undo { 1. } else { -1. };
            if s > 0. {
                d.arc(x, y + 1., 5., 190., 230., 1.6, c);
            } else {
                d.arc(x, y + 1., 5., -10., -230., 1.6, c);
            }
            tri(d, x - 5. * s, y, 0., 3.4);
        }
        Action::Save => {
            d.rect(x - 6., y - 6., 12., 12., 2., c);
            d.rect(x - 3., y - 6., 6., 4., 0., 0x2C2C31);
            d.rect(x - 4., y + 1., 8., 5., 0., 0x2C2C31);
            d.rect(x + 1., y - 5., 1., 2., 0., c);
        }
        Action::Export => {
            d.path(
                &[
                    (x - 6., y + 2.),
                    (x - 6., y + 6.),
                    (x + 6., y + 6.),
                    (x + 6., y + 2.),
                ],
                1.6,
                c,
            );
            d.line(x, y + 2., x, y - 3., 1.6, c);
            tri(d, x, y - 3., 0., -3.8);
        }
        Action::Snap => {
            d.arc(x, y + 1., 4.5, 0., 180., 2.6, c);
            d.rect(x - 5.8, y - 5., 2.6, 6., 0., c);
            d.rect(x + 3.2, y - 5., 2.6, 6., 0., c);
        }
        Action::ZoomIn | Action::ZoomOut => {
            d.arc(x - 1., y - 1., 4.6, 0., 360., 1.4, c);
            d.line(x + 2.6, y + 2.6, x + 6., y + 6., 2., c);
            d.rect(x - 3., y - 1.6, 4., 1.2, 0., c);
            if a == Action::ZoomIn {
                d.rect(x - 1.6, y - 3., 1.2, 4., 0., c);
            }
        }
        Action::Fit => {
            d.rect(x - 7., y - 5., 1.5, 10., 0., c);
            d.rect(x + 5.5, y - 5., 1.5, 10., 0., c);
            d.rect(x - 3., y - 0.7, 6., 1.4, 0., c);
            tri(d, x - 2.6, y, -2.6, 0.);
            tri(d, x + 2.6, y, 2.6, 0.);
        }
        Action::Split => {
            d.rect(x - 7., y - 3.5, 5., 7., 1., c);
            d.rect(x + 2., y - 3.5, 5., 7., 1., c);
            d.rect(x - 0.6, y - 6.5, 1.2, 13., 0., c);
        }
        Action::Duplicate => {
            d.path(
                &[
                    (x - 2., y + 4.),
                    (x - 6., y + 4.),
                    (x - 6., y - 5.5),
                    (x + 2., y - 5.5),
                    (x + 2., y - 3.),
                ],
                1.3,
                c,
            );
            d.rect(x - 2., y - 2., 8., 8., 1., c);
        }
        Action::Delete => {
            d.rect(x - 5.5, y - 4.5, 11., 1.5, 0., c);
            d.rect(x - 2., y - 6.5, 4., 1.5, 0., c);
            d.path(
                &[
                    (x - 4., y - 2.),
                    (x - 3.3, y + 6.),
                    (x + 3.3, y + 6.),
                    (x + 4., y - 2.),
                ],
                1.4,
                c,
            );
            d.line(x, y - 1., x, y + 4., 1.2, c);
        }
        Action::Previous => tri(d, x, y, -4., 0.),
        Action::Next => tri(d, x, y, 4., 0.),
        Action::ScrollUp => tri(d, x, y, 0., -4.),
        Action::ScrollDown => tri(d, x, y, 0., 4.),
        _ => {}
    }
}
/// Small mute or solo key.
fn latch(d: &mut Draw<'_>, v: &View<'_>, a: Action, x: f32, y: f32, w: f32, h: f32) {
    let (label, on, accent) = match a {
        Action::Mute(i) => ("M", v.session.tracks[i].lane.mute, RED),
        Action::Solo(i) => ("S", v.session.tracks[i].lane.solo, 0xF0C04A),
        _ => return,
    };
    let label = match (w > 40., label) {
        (true, "M") => "Mute",
        (true, _) => "Solo",
        _ => label,
    };
    key(d, x, y, w, h, on, accent, heat(v, a));
    let c = if on { 0x1A0E06 } else { MID };
    d.center(x + w / 2., y + h / 2., 10., label, c);
    d.hit(a, x, y, w, h);
}
/// Machined rotary control. `value` is 0..1, `origin` is where the arc starts.
#[allow(clippy::too_many_arguments)]
fn dial(
    d: &mut Draw<'_>,
    cx: f32,
    cy: f32,
    r: f32,
    value: f32,
    origin: f32,
    accent: u32,
    ticks: usize,
    heat: f32,
) {
    let (start, sweep, s) = (135., 270., r / 28.5);
    let value = value.clamp(0., 1.);
    let end = start + sweep * value;
    let hot = mix(accent, 0xFFFFFF, 0.3 + heat * 0.3);
    if ticks > 0 {
        for i in 0..=ticks {
            let major = i % 5 == 0;
            let a = start + sweep * i as f32 / ticks as f32;
            let (p, q) = (
                polar(cx, cy, 32.5 * s, a),
                polar(cx, cy, if major { 36.5 } else { 34.8 } * s, a),
            );
            d.line(
                p.0,
                p.1,
                q.0,
                q.1,
                1.,
                if major { 0x9A9AA0 } else { 0x5A5A60 },
            );
        }
    }
    let track = (3.5 * s).max(2.);
    d.arc(cx, cy, r, start, sweep, track + 2., INK);
    d.arc(cx, cy, r, start, sweep, track, EDGE);
    let from = start + sweep * origin;
    if (end - from).abs() > 0.5 {
        d.arc(cx, cy, r, from, end - from, track, accent);
    }
    let p = polar(cx, cy, r, end);
    d.circle(p.0, p.1, (2.8 * s).max(1.6), hot);
    // Cap: contact shadow, satin skirt, knurl, recessed face.
    d.circle(cx, cy + 2.5 * s, 24. * s, 0x0B0B0D);
    d.circle(cx, cy, 23.5 * s, 0x08080A);
    let n = if s < 0.6 { 3 } else { 8 };
    for i in 0..n {
        let t = i as f32 / (n - 1) as f32;
        let c = mix(mix(0x5B5B62, 0x7A7A82, heat), 0x2E2E33, t);
        d.circle(cx, cy + (-0.8 + 1.4 * t) * s, (22.5 - 2.8 * t) * s, c);
    }
    if s >= 0.6 {
        for i in 0..30 {
            let a = end + i as f32 * 12.;
            let (p, q) = (polar(cx, cy, 18.8 * s, a), polar(cx, cy, 21.4 * s, a));
            d.line(p.0, p.1, q.0, q.1, 1., 0x1A1A1D);
        }
        d.circle(cx, cy + 0.6 * s, 17. * s, 0x131315);
        for i in 0..8 {
            let t = i as f32 / 7.;
            d.circle(
                cx,
                cy + t * s,
                (16.4 - 6. * t) * s,
                mix(0x404046, 0x29292D, t),
            );
        }
        d.arc(cx, cy, 15.9 * s, 205., 130., 1., 0x74747B);
    }
    let (p, q) = (polar(cx, cy, 7. * s, end), polar(cx, cy, 18.5 * s, end));
    d.line(p.0, p.1, q.0, q.1, (4.5 * s).max(2.6), 0x131315);
    d.line(p.0, p.1, q.0, q.1, (2.5 * s).max(1.5), TEXT);
}
/// Labelled dial with end stops and a readout well.
#[allow(clippy::too_many_arguments)]
fn control(
    d: &mut Draw<'_>,
    v: &View<'_>,
    a: Action,
    cx: f32,
    cy: f32,
    r: f32,
    title: &str,
    value: f32,
    readout: &str,
    ends: (&str, &str),
    accent: u32,
) {
    let hot = heat(v, a);
    d.center(
        cx,
        cy - r * 1.28 - 12.,
        11.,
        title,
        if hot > 0. { TEXT } else { MID },
    );
    dial(d, cx, cy, r, value, 0., accent, 20, hot);
    d.center(cx - r * 0.98, cy + r * 1.2, 9., ends.0, DIM);
    d.center(cx + r * 0.98, cy + r * 1.2, 9., ends.1, DIM);
    let y = cy + r * 1.28 + 11.;
    d.rect(
        cx - 36.,
        y,
        72.,
        20.,
        4.,
        if hot > 0. { FAINT } else { RULE },
    );
    d.rect(cx - 35., y + 1., 70., 18., 3., WELL);
    d.center(cx, y + 10., 11., readout, TEXT);
    d.hit(
        a,
        cx - r * 1.35,
        cy - r * 1.28 - 20.,
        r * 2.7,
        r * 2.56 + 52.,
    );
}
/// Horizontal centre-detent pan slider.
fn pan(d: &mut Draw<'_>, v: &View<'_>, i: usize, x: f32, cy: f32, w: f32, accent: u32) {
    let a = Action::Pan(i);
    let hot = heat(v, a);
    let p = v.session.tracks[i].lane.pan.clamp(-1., 1.) as f32;
    let mid = x + w / 2.;
    let at = mid + p * (w / 2. - 4.);
    d.rect(x, cy - 2., w, 4., 2., INK);
    d.rect(x + 1., cy - 1., w - 2., 2., 1., EDGE);
    d.rect(mid.min(at), cy - 1., (at - mid).abs(), 2., 0., accent);
    d.rect(mid - 0.5, cy - 5., 1., 10., 0., FAINT);
    d.rect(at - 4., cy - 6., 8., 13., 2., INK);
    d.rect(at - 3., cy - 5., 6., 10., 1.5, mix(0x8A8A91, TEXT, hot));
    d.rect(at - 0.5, cy - 4., 1., 8., 0., 0x222226);
    d.hit(a, x - 4., cy - 9., w + 8., 18.);
}
#[allow(clippy::too_many_arguments)]
fn meter(d: &mut Draw<'_>, x: f32, y: f32, w: f32, h: f32, peak: f32, accent: u32) {
    d.rect(x - 2., y - 2., w + 4., h + 4., 2., INK);
    let n = (h / 4.).floor().max(1.);
    let at = meter_at(peak);
    let mut i = 0.;
    while i < n {
        let t = (n - i) / n;
        let on = at >= t - 0.5 / n && peak > 0.002;
        let c = match on {
            false => 0x232327,
            true if t > 0.9 => TEXT,
            true => mix(mix(accent, INK, 0.35), mix(accent, 0xFFFFFF, 0.25), t * t),
        };
        d.rect(x, y + i * 4., w, 3., 0., c);
        i += 1.;
    }
}
/// Linear channel fader. `max` is full-scale gain, matching the drag range.
#[allow(clippy::too_many_arguments)]
fn fader(
    d: &mut Draw<'_>,
    v: &View<'_>,
    a: Action,
    x: f32,
    y: f32,
    h: f32,
    value: f32,
    max: f32,
    accent: u32,
) {
    let hot = heat(v, a);
    for (label, gain) in [
        ("+6", 2.),
        ("+3", 1.4125),
        ("0", 1.),
        ("-6", 0.5012),
        ("-12", 0.2512),
        ("-inf", 0f32),
    ] {
        if gain > max {
            continue;
        }
        let ty = (y + h * (1. - gain / max)).round();
        let c = if gain == 1. { MID } else { 0x4E4E54 };
        d.rect(x - 16., ty, 32., 1., 0., c);
        d.right(
            x - 20.,
            ty + 0.5,
            9.,
            label,
            if gain == 1. { TEXT } else { DIM },
        );
    }
    d.rect(x - 3., y - 3., 6., h + 6., 3., INK);
    d.rect(x + 2., y - 1., 1., h + 2., 0., EDGE);
    let at = y + h * (1. - (value / max).clamp(0., 1.));
    d.rect(x - 1., at, 2., y + h - at, 0., accent);
    d.rect(x - 13., at - 9., 26., 22., 3., INK);
    d.rect(x - 12., at - 10., 24., 20., 3., 0x7E7E86);
    shade(
        d,
        x - 12.,
        at - 8.,
        24.,
        8.,
        mix(0x5C5C63, 0x85858D, hot),
        0x38383D,
    );
    shade(d, x - 12., at, 24., 8., 0x2E2E33, 0x4A4A50);
    for k in [-6., -4., 4., 6.] {
        d.rect(x - 9., at + k, 18., 1., 0., 0x222226);
    }
    d.rect(
        x - 12.,
        at - 1.,
        24.,
        2.,
        0.,
        mix(accent, 0xFFFFFF, 0.25 + hot * 0.4),
    );
    d.hit(a, x - 40., y - 12., 58., h + 24.);
}

// ---------------------------------------------------------------- top bar

fn header(d: &mut Draw<'_>, v: &View<'_>, w: f32) {
    shade(d, 0., 0., w, TOP - 1., 0x2A2A2E, 0x1B1B1E);
    d.rect(0., 0., w, 1., 0., 0x3E3E43);
    d.rect(0., TOP - 1., w, 1., 0., INK);
    d.rect(12., 14., 24., 24., 5., INK);
    d.rect(12., 13., 24., 24., 5., HOT);
    d.rect(12., 14., 24., 23., 5., RED);
    for (x, h) in [(17., 7.), (20., 14.), (23., 5.), (26., 11.), (29., 7.)] {
        d.rect(x, 25.5 - h / 2., 2., h, 1., 0xFFF1EE);
    }

    // Right group first, so the transport can yield to it.
    let right = w - 418.;
    button(
        d,
        v,
        Action::Undo,
        right,
        12.,
        30.,
        27.,
        "",
        false,
        v.can_undo,
    );
    button(
        d,
        v,
        Action::Redo,
        right + 33.,
        12.,
        30.,
        27.,
        "",
        false,
        v.can_redo,
    );
    button(
        d,
        v,
        Action::Save,
        right + 72.,
        12.,
        96.,
        27.,
        "Save copy",
        false,
        true,
    );
    button(
        d,
        v,
        Action::Export,
        right + 172.,
        12.,
        74.,
        27.,
        "Export",
        false,
        true,
    );
    master(d, v, right + 260.);

    let span = 3. * 38. + 8. + 262.;
    let x = ((w - span) / 2.).min(right - span - 14.);
    button(d, v, Action::Stop, x, 10., 35., 31., "", false, true);
    button(
        d,
        v,
        Action::Play,
        x + 38.,
        10.,
        35.,
        31.,
        "",
        v.playing,
        true,
    );
    button(
        d,
        v,
        Action::Loop,
        x + 76.,
        10.,
        35.,
        31.,
        "",
        v.looping,
        true,
    );
    let x = x + 122.;
    d.rect(x, 7., 262., 38., 5., 0x3A3A3F);
    d.rect(x, 6., 262., 38., 5., INK);
    d.rect(x + 1., 7., 260., 36., 4., WELL);
    d.bold(
        x + 12.,
        20.,
        17.,
        &bars(v, v.cursor),
        if v.playing { HOT } else { TEXT },
    );
    d.text(x + 12., 36., 9., "Bar", DIM);
    d.rect(x + 96., 13., 1., 24., 0., RULE);
    d.text(x + 106., 20., 13., &clock(v.cursor), TEXT);
    d.text(x + 106., 36., 9., "Time", DIM);
    d.rect(x + 188., 13., 1., 24., 0., RULE);
    d.text(x + 198., 20., 13., &v.session.bpm.to_string(), TEXT);
    d.text(x + 198., 36., 9., "BPM", DIM);
    d.right(x + 252., 20., 11., "4/4", MID);

    let room = x - 122. - 14. - 46.;
    d.bold(46., 19., 13., "TrackCraft", TEXT);
    let title = fit(d, v.title, 11., room - 14.);
    d.text(46., 35., 11., &title, MID);
    if v.dirty {
        let end = 46. + d.measure(&title, 11.);
        d.circle(end + 8., 35., 2.5, RED);
    }
}
fn master(d: &mut Draw<'_>, v: &View<'_>, x: f32) {
    let hot = heat(v, Action::Master);
    d.rect(x - 8., 10., 1., 31., 0., INK);
    d.rect(x - 7., 10., 1., 31., 0., EDGE);
    dial(
        d,
        x + 15.,
        26.,
        12.5,
        v.session.master / 1.5,
        0.,
        RED,
        0,
        hot,
    );
    d.text(
        x + 34.,
        13.,
        9.,
        "Master",
        if hot > 0. { TEXT } else { MID },
    );
    let peak = v.master_peak;
    let c = if peak > 1. { HOT } else { TEXT };
    d.right(x + 148., 13., 9., &db(peak as f64), c);
    d.rect(x + 33., 20., 116., 11., 2., INK);
    let at = meter_at(peak);
    for i in 0..28 {
        let t = (i + 1) as f32 / 28.;
        let on = peak > 0.002 && at >= t - 0.018;
        let c = match on {
            false => 0x242428,
            true if t > 0.9 => TEXT,
            true => mix(0xA7302A, HOT, t),
        };
        d.rect(x + 35. + i as f32 * 4., 22., 3., 7., 0., c);
    }
    for (label, g) in [("-36", -36f32), ("-18", -18.), ("-6", -6.), ("0", 0.)] {
        let tx = x + 35. + (g + 54.) / 60. * 112.;
        d.rect(tx, 32., 1., 3., 0., FAINT);
        d.center(tx, 40., 8., label, DIM);
    }
    d.hit(Action::Master, x - 2., 8., 34., 36.);
}

// ------------------------------------------------------------ arrangement

struct Axis {
    x: f32,
    w: f32,
    start: f64,
    span: f64,
}
impl Axis {
    fn at(&self, frame: f64) -> f32 {
        self.x + ((frame - self.start) / self.span * self.w as f64) as f32
    }
    fn frame(&self, x: f32) -> f64 {
        self.start + (x - self.x) as f64 / self.w as f64 * self.span
    }
    fn px(&self, frames: f64) -> f32 {
        (frames / self.span * self.w as f64) as f32
    }
}

fn arrangement(d: &mut Draw<'_>, v: &View<'_>, x: f32, y: f32, w: f32, h: f32) {
    let axis = Axis {
        x: x + HEAD,
        w: w - HEAD,
        start: v.start as f64,
        span: v.span.max(1) as f64,
    };
    toolbar(d, v, x, y, w);
    let top = y + TOOLS;
    let lanes = top + RULER;
    let row = (h - TOOLS - RULER - SCROLL) / ROWS as f32;
    ruler(d, v, &axis, x, top);

    let first = v.first.min(v.session.tracks.len().saturating_sub(1));
    d.rect(axis.x, lanes, axis.w, row * ROWS as f32, 0., WELL);
    // Lane washes, then grid, then clips.
    for r in 0..ROWS {
        let ry = lanes + r as f32 * row;
        if first + r == v.selected && v.selected < v.session.tracks.len() {
            let wash = mix(WELL, color(v.selected), 0.07);
            d.rect(axis.x, ry, axis.w, row - 1., 0., wash);
        }
    }
    d.clip(axis.x, top, axis.w, lanes - top + row * ROWS as f32);
    grid(d, v, &axis, lanes, row * ROWS as f32);
    d.restore();
    for r in 0..ROWS {
        d.rect(
            axis.x,
            lanes + (r + 1) as f32 * row - 1.,
            axis.w,
            1.,
            0.,
            INK,
        );
    }
    // Empty lane space and ruler share one horizontal scale.
    d.hit(Action::Seek, axis.x, lanes, axis.w, row * ROWS as f32);
    for r in 0..ROWS {
        let ry = lanes + r as f32 * row;
        let i = first + r;
        match v.session.tracks.get(i) {
            Some(t) => {
                track_head(d, v, i, t, x, ry, row);
                d.clip(axis.x, ry, axis.w, row);
                for (k, c) in t.lane.clips.iter().enumerate() {
                    clip(d, v, &axis, (i, k), t, c, ry + 2., row - 5.);
                }
                d.restore();
            }
            None => d.rect(x, ry, HEAD, row, 0., BASE),
        }
    }
    d.rect(axis.x - 1., top, 1., h - TOOLS, 0., INK);

    let bottom = lanes + row * ROWS as f32;
    let px = axis.at(v.cursor as f64).round();
    if px >= axis.x && px <= axis.x + axis.w {
        d.rect(px - 1., top + 10., 3., bottom - top - 10., 0., INK);
        d.rect(px, top + 10., 1., bottom - top - 10., 0., HOT);
        d.poly(
            &[
                (px - 5.5, top + 3.),
                (px + 6.5, top + 3.),
                (px + 6.5, top + 8.),
                (px + 0.5, top + 14.),
                (px - 5.5, top + 8.),
            ],
            INK,
        );
        d.poly(
            &[
                (px - 4.5, top + 4.),
                (px + 5.5, top + 4.),
                (px + 5.5, top + 7.5),
                (px + 0.5, top + 12.5),
                (px - 4.5, top + 7.5),
            ],
            HOT,
        );
    }
    d.hit(Action::Seek, axis.x, top, axis.w, RULER);
    overview(d, v, &axis, x, bottom, first);
}

fn toolbar(d: &mut Draw<'_>, v: &View<'_>, x: f32, y: f32, w: f32) {
    shade(d, x, y, w, TOOLS - 1., 0x1F1F23, PANEL);
    d.rect(x, y + TOOLS - 1., w, 1., 0., INK);
    let (cy, h) = (y + 6., 23.);
    let clip = v
        .session
        .tracks
        .get(v.selected)
        .and_then(|t| t.lane.clips.get(v.clip));
    let has = clip.is_some();
    // The engine splits inside a clip only.
    let inside = clip.is_some_and(|c| c.start < v.cursor && v.cursor < c.end());
    let mut at = x + 8.;
    for (a, label, bw, lit, on) in [
        (Action::Snap, "Snap", 64., v.snap, true),
        (Action::Split, "Split", 62., false, inside),
        (Action::Duplicate, "Duplicate", 92., false, has),
        (Action::Delete, "Delete", 72., false, has),
    ] {
        button(d, v, a, at, cy, bw, h, label, lit, on);
        at += bw + if a == Action::Snap { 12. } else { 4. };
    }
    let mut rx = x + w - 8. - 28. * 5. - 20.;
    if let Some(c) = clip {
        let info = format!(
            "Clip {}  {} to {}",
            v.clip + 1,
            bars(v, c.start),
            bars(v, c.end())
        );
        if d.measure(&info, 11.) < rx - at - 24. {
            d.text(at + 12., y + 17.5, 11., &info, MID);
        }
    }
    for a in [
        Action::Previous,
        Action::Next,
        Action::ZoomOut,
        Action::ZoomIn,
        Action::Fit,
    ] {
        button(d, v, a, rx, cy, 28., h, "", false, true);
        rx += if a == Action::Next { 40. } else { 30. };
    }
}

/// Grid steps in beats, thinned until each has room.
fn steps(axis: &Axis, bf: f64) -> (f64, f64) {
    let mut bar = 4.;
    while axis.px(bar * bf) < 52. && bar < 1e6 {
        bar *= 2.;
    }
    let fine = [0.25, 0.5, 1., 2., 4., 8., 16., 32., 64.]
        .into_iter()
        .find(|s| axis.px(s * bf) >= 9.)
        .unwrap_or(bar);
    (bar, fine.min(bar))
}
fn each(axis: &Axis, step: f64, mut f: impl FnMut(u64, f32)) {
    let first = (axis.start / step).floor().max(0.) as u64;
    // Bounded even if a session carries an extreme tempo.
    for n in first..first + 4000 {
        let x = axis.at(n as f64 * step);
        if x > axis.x + axis.w {
            break;
        }
        if x > axis.x - 80. {
            f(n, x.round());
        }
    }
}
fn grid(d: &mut Draw<'_>, v: &View<'_>, axis: &Axis, y: f32, h: f32) {
    let bf = beat(v);
    let (bar, fine) = steps(axis, bf);
    each(axis, fine * bf, |n, x| {
        let b = n as f64 * fine;
        let c = if b % bar == 0. {
            0x303035
        } else if b % 1. == 0. && fine < 1. {
            0x222226
        } else {
            0x18181B
        };
        d.rect(x, y, 1., h, 0., c);
    });
}
fn ruler(d: &mut Draw<'_>, v: &View<'_>, axis: &Axis, x: f32, y: f32) {
    d.rect(x, y, HEAD, RULER, 0., PANEL);
    let shown = v.session.tracks.len();
    let first = v.first.min(shown.saturating_sub(1));
    let last = (first + ROWS).min(shown);
    d.text(x + 12., y + 12., 11., "Tracks", TEXT);
    d.text(
        x + 12.,
        y + 25.,
        9.,
        &format!("{} to {last} of {shown}", first + 1),
        DIM,
    );
    button(
        d,
        v,
        Action::ScrollUp,
        x + HEAD - 58.,
        y + 6.,
        24.,
        21.,
        "",
        false,
        first > 0,
    );
    button(
        d,
        v,
        Action::ScrollDown,
        x + HEAD - 32.,
        y + 6.,
        24.,
        21.,
        "",
        false,
        last < shown,
    );

    let hot = heat(v, Action::Seek);
    shade(
        d,
        axis.x,
        y,
        axis.w,
        20.,
        mix(0x29292D, 0x36363B, hot),
        0x202024,
    );
    d.rect(axis.x, y + 20., axis.w, RULER - 20., 0., BASE);
    d.rect(axis.x, y + RULER - 1., axis.w, 1., 0., INK);
    d.clip(axis.x, y, axis.w, RULER);
    let bf = beat(v);
    let (bar, fine) = steps(axis, bf);
    each(axis, fine * bf, |n, x| {
        let b = n as f64 * fine;
        if b % bar == 0. {
            d.rect(x, y, 1., 20., 0., 0x85858C);
            d.text(
                x + 5.,
                y + 9.,
                10.,
                &format!("{}", (b / 4.) as u64 + 1),
                TEXT,
            );
        } else {
            let whole = b % 1. == 0.;
            let t = if whole { 6. } else { 3. };
            d.rect(x, y + 20. - t, 1., t, 0., 0x5C5C62);
            // Close zoom has no bar line in view, so name beats and sixteenths.
            let (bar, beat) = ((b / 4.) as u64 + 1, b as u64 % 4 + 1);
            if whole && axis.px(bf) >= 60. {
                d.text(x + 5., y + 9., 9., &format!("{bar}.{beat}"), MID);
            } else if !whole && axis.px(bf / 4.) >= 60. && fine == 0.25 {
                let six = (b.fract() * 4.) as u64 + 1;
                d.text(x + 5., y + 9., 9., &format!("{bar}.{beat}.{six}"), DIM);
            }
        }
    });
    let sec = RATE as f64;
    let step = [
        0.1, 0.25, 0.5, 1., 2., 5., 10., 15., 30., 60., 120., 300., 600., 1800.,
    ]
    .into_iter()
    .find(|s| axis.px(s * sec) >= 72.)
    .unwrap_or(3600.);
    each(axis, step * sec, |n, x| {
        let s = n as f64 * step;
        d.rect(x, y + 20., 1., 5., 0., FAINT);
        let (m, r) = ((s / 60.) as u64, s % 60.);
        let label = if step < 1. {
            format!("{m}:{r:05.2}")
        } else {
            format!("{m}:{r:02.0}")
        };
        d.text(x + 5., y + 27., 8.5, &label, DIM);
    });
    d.restore();
}
fn overview(d: &mut Draw<'_>, v: &View<'_>, axis: &Axis, x: f32, y: f32, first: usize) {
    d.rect(x, y, HEAD + axis.w, SCROLL, 0., BASE);
    d.text(x + 12., y + 8., 9., "Overview", DIM);
    let end = v.session.end().max(v.start + v.span).max(1) as f64;
    let at = |f: f64| axis.x + (f / end) as f32 * axis.w;
    let (a, b) = (at(axis.start), at(axis.start + axis.span));
    d.rect(a, y + 1., b - a, SCROLL - 2., 0., 0x26262A);
    for (r, t) in v.session.tracks.iter().skip(first).take(ROWS).enumerate() {
        let c = mix(BASE, color(first + r), 0.75);
        for k in &t.lane.clips {
            let (l, e) = (at(k.start as f64), at(k.end() as f64));
            d.rect(l, y + 2. + r as f32 * 2., (e - l - 0.5).max(0.5), 1., 0., c);
        }
    }
    d.rect(a, y + 1., 1., SCROLL - 2., 0., MID);
    d.rect(b - 1., y + 1., 1., SCROLL - 2., 0., MID);
    d.rect(
        at(v.cursor as f64).min(axis.x + axis.w - 1.),
        y,
        1.,
        SCROLL,
        0.,
        HOT,
    );
}

fn track_head(d: &mut Draw<'_>, v: &View<'_>, i: usize, t: &Track, x: f32, y: f32, h: f32) {
    let (c, on) = (color(i), i == v.selected);
    let base = if on { mix(RAISED, c, 0.14) } else { PANEL };
    let hot = heat(v, Action::Select(i));
    shade(
        d,
        x,
        y,
        HEAD,
        h - 1.,
        mix(base, 0xFFFFFF, 0.05 + hot * 0.06),
        base,
    );
    d.rect(x, y + h - 1., HEAD, 1., 0., INK);
    d.rect(x, y, if on { 6. } else { 4. }, h - 1., 0., c);
    d.hit(Action::Select(i), x, y, HEAD, h - 1.);
    let (a, b) = (y + h * 0.29, y + h * 0.71);
    let name = fit(d, &t.lane.name, 12., HEAD - 78.);
    let ink = if audible(v, t) { TEXT } else { DIM };
    if on {
        // Bold runs wider than its regular measure.
        let name = fit(d, &t.lane.name, 13.4, HEAD - 78.);
        d.bold(x + 14., a, 12., &name, ink);
    } else {
        d.text(x + 14., a, 12., &name, ink);
    }
    latch(d, v, Action::Mute(i), x + HEAD - 56., a - 9., 22., 18.);
    latch(d, v, Action::Solo(i), x + HEAD - 31., a - 9., 22., 18.);
    let vol = Action::Volume(i);
    dial(
        d,
        x + 23.,
        b,
        8.5,
        t.lane.volume as f32 / 2.,
        0.,
        c,
        0,
        heat(v, vol),
    );
    d.text(
        x + 38.,
        b,
        10.,
        &db(t.lane.volume),
        if heat(v, vol) > 0. { TEXT } else { MID },
    );
    d.hit(vol, x + 10., b - 12., 78., 24.);
    pan(d, v, i, x + 96., b, 40., c);
    d.right(x + HEAD - 8., b, 10., &pan_text(t.lane.pan), MID);
}

#[allow(clippy::too_many_arguments)]
fn clip(
    d: &mut Draw<'_>,
    v: &View<'_>,
    axis: &Axis,
    (i, k): (usize, usize),
    t: &Track,
    c: &Clip,
    y: f32,
    h: f32,
) {
    let (l, r) = (axis.at(c.start as f64), axis.at(c.end() as f64));
    let (vl, vr) = (l.max(axis.x), r.min(axis.x + axis.w));
    if vr <= vl {
        return;
    }
    let on = i == v.selected && k == v.clip;
    let live = audible(v, t) && !c.silent;
    let hue = if live {
        color(i)
    } else {
        mix(color(i), 0x4A4A4F, 0.72)
    };
    let hot = heat(v, Action::Clip(i, k));
    // Keep rounded corners off-screen only as far as needed for huge clips.
    let (sl, sr) = (l.max(axis.x - 8.), (r - 1.).min(axis.x + axis.w + 8.));
    let w = (sr - sl).max(1.);
    let rad = 3f32.min(w / 2.);
    let body = mix(WELL, hue, 0.2 + hot * 0.08);
    d.rect(sl, y, w, h, rad, if on { TEXT } else { mix(INK, hue, 0.5) });
    let b = if on { 1.5 } else { 1. };
    if w > 2. * b {
        d.rect(sl + b, y + b, w - 2. * b, h - 2. * b, rad - 1., body);
    }
    let bar = 15f32.min(h * 0.32);
    let cap = mix(hue, 0xFFFFFF, if on { 0.18 } else { hot * 0.12 });
    if w > 2. * b {
        d.rect(sl + b, y + b, w - 2. * b, bar, 1., cap);
    }
    let (wy, wh) = (y + bar + 3., h - bar - 6.);
    d.clip(vl, y, vr - vl, h);
    let notes = &t.lane.notes;
    let midi = !notes.is_empty() && !t.lane.has_appended_audio && t.media.frames > 0;
    let wave = mix(body, hue, if midi { 0.24 } else { 0.72 });
    waveform(
        d,
        axis,
        t,
        c,
        (vl.max(l + 1.), vr.min(r - 2.)),
        wy,
        wh,
        wave,
        midi,
    );
    if midi {
        let (lo, hi) = notes
            .iter()
            .fold((127, 0), |(a, b), n| (n.1.min(a), n.1.max(b)));
        let span = (hi - lo).max(11) as f32;
        let nh = (wh / (span + 1.)).clamp(2., 6.);
        let cell = t.media.frames as f64 / 16.;
        for &(s, p, vel) in notes {
            let swing = |s: u8| (s as f64 + (s % 2) as f64 * t.lane.swing as f64 / 100.) * cell;
            let from = swing(s).max(c.offset as f64);
            let to = swing(s + 1).min((c.offset + c.len) as f64);
            if to <= from {
                continue;
            }
            let at = |f: f64| axis.at(c.start as f64 + f - c.offset as f64);
            let ny = wy + (wh - nh) * (1. - (p - lo) as f32 / span);
            let ink = mix(hue, 0xFFFFFF, 0.1 + vel as f32 / 127. * 0.45);
            d.rect(at(from), ny, (at(to) - at(from) - 1.).max(1.), nh, 1., ink);
        }
    }
    for (span, rise) in [(c.fade_in, true), (c.fade_out, false)] {
        if let Some((a, b)) = span.filter(|(a, b)| b > a) {
            let at = |f: u64| axis.at(c.start as f64 + f as f64 - c.offset as f64);
            let (p, q) = if rise { (wy + wh, wy) } else { (wy, wy + wh) };
            d.line(at(a), p, at(b), q, 1.2, mix(hue, 0xFFFFFF, 0.55));
        }
    }
    if vr - vl > 26. {
        let max = vr - vl - 14.;
        let name = if c.silent {
            format!("{} (muted)", t.lane.name)
        } else {
            t.lane.name.clone()
        };
        let name = fit(d, &name, 9.5, max);
        d.text(vl + 8., y + b + bar / 2., 9.5, &name, 0x0D0D0F);
    }
    d.restore();
    d.hit(Action::Clip(i, k), vl, y, vr - vl, h);

    // Trim grips: only where the real edge is in view.
    let grip = 8f32.min((r - l) / 4.);
    if grip < 2. {
        return;
    }
    for (a, edge, x0) in [
        (Action::Left(i, k), l, l),
        (Action::Right(i, k), r - 1., r - 1. - grip),
    ] {
        if edge < axis.x || edge > axis.x + axis.w {
            continue;
        }
        let hot = heat(v, a);
        if hot > 0. {
            d.rect(x0, y, grip, h, 2., TEXT);
            d.rect(x0 + grip / 2. - 0.5, y + h / 2. - 6., 1., 12., 0., INK);
        } else if grip >= 6. {
            let c = if on { TEXT } else { mix(body, hue, 0.9) };
            d.rect(
                x0 + grip / 2. - 1.,
                y + bar + (h - bar) / 2. - 6.,
                2.,
                12.,
                1.,
                c,
            );
        }
        let a0 = x0.max(axis.x);
        d.hit(a, a0, y, (x0 + grip).min(axis.x + axis.w) - a0, h);
    }
}
/// One mirrored silhouette per clip, with a brighter core for depth.
#[allow(clippy::too_many_arguments)]
fn waveform(
    d: &mut Draw<'_>,
    axis: &Axis,
    t: &Track,
    c: &Clip,
    (l, r): (f32, f32),
    y: f32,
    h: f32,
    ink: u32,
    ghost: bool,
) {
    let peaks = &t.media.peaks;
    if peaks.is_empty() || r - l < 1. || h < 3. {
        return;
    }
    let src = |x: f32| (axis.frame(x) - c.start as f64 + c.offset as f64).max(0.);
    let bin = axis.px(PEAK as f64);
    let n = (r - l).ceil() as usize;
    let mid = y + h / 2.;
    let mut top = Vec::with_capacity(n * 2 + 2);
    let mut core = Vec::with_capacity(n * 2 + 2);
    for i in 0..=n {
        let x = (l + i as f32).min(r);
        let p = if bin > 1. {
            // Zoomed past the peak resolution: join bin centres.
            let f = (src(x) / PEAK as f64 - 0.5).max(0.);
            let a = (f as usize).min(peaks.len() - 1);
            let b = (a + 1).min(peaks.len() - 1);
            peaks[a] + (peaks[b] - peaks[a]) * f.fract() as f32
        } else {
            let a = ((src(x) / PEAK as f64) as usize).min(peaks.len() - 1);
            let b = ((src(x + 1.) / PEAK as f64) as usize).clamp(a + 1, peaks.len().max(a + 1));
            peaks[a..b].iter().copied().fold(0., f32::max)
        };
        // Soft curve keeps quiet material readable.
        let p = (p * fade(c, src(x))).clamp(0., 1.).powf(0.6);
        let a = (p * h / 2.).max(0.5);
        top.push((x, a));
        core.push((x, a * 0.5));
    }
    let shape = |half: &[(f32, f32)]| -> Vec<(f32, f32)> {
        let up = half.iter().map(|&(x, a)| (x, mid - a));
        up.chain(half.iter().rev().map(|&(x, a)| (x, mid + a)))
            .collect()
    };
    d.poly(&shape(&top), ink);
    if !ghost {
        d.poly(&shape(&core), mix(ink, 0xFFFFFF, 0.28));
    }
}

// -------------------------------------------------------------- inspector

fn inspector(d: &mut Draw<'_>, v: &View<'_>, y: f32, h: f32) {
    let i = v.selected.min(v.session.tracks.len() - 1);
    let t = &v.session.tracks[i];
    let c = color(i);
    shade(d, 0., y, SIDE, h, 0x1F1F23, 0x161618);
    d.rect(SIDE, y, 1., h, 0., INK);
    d.rect(0., y, SIDE, 3., 0., c);
    let name = fit(d, &t.lane.name, 15., SIDE - 28.);
    d.bold(12., y + 21., 13., &name, TEXT);
    let kind = if t.lane.notes.is_empty() {
        format!("Track {}, audio", i + 1)
    } else {
        format!("Track {}, {:?} synth", i + 1, t.lane.voice)
            .to_lowercase()
            .replacen('t', "T", 1)
    };
    d.text(12., y + 38., 10., &kind, MID);

    // Post-insert channel meter.
    let cy = y + 110.;
    let vol = Action::Volume(i);
    control(
        d,
        v,
        vol,
        74.,
        cy,
        31.,
        "Volume",
        t.lane.volume as f32 / 2.,
        &db(t.lane.volume),
        ("-inf", "+6"),
        c,
    );
    let l = v.peaks[i];
    meter(d, 148., cy - 40., 10., 96., l, c);
    d.center(153., cy + 66., 9., "Peak", DIM);

    let py = y + 200.;
    d.text(12., py, 10., "Pan", MID);
    pan(d, v, i, 44., py, 92., c);
    d.right(SIDE - 10., py, 10., &pan_text(t.lane.pan), TEXT);
    latch(d, v, Action::Mute(i), 12., py + 18., 77., 24.);
    latch(d, v, Action::Solo(i), 95., py + 18., 77., 24.);

    let mut at = py + 54.;
    let section = |d: &mut Draw<'_>, at: f32, label: &str, note: &str| {
        d.rect(0., at, SIDE, 1., 0., INK);
        d.rect(0., at + 1., SIDE, 1., 0., RULE);
        d.bold(12., at + 14., 10., label, TEXT);
        d.right(SIDE - 10., at + 14., 10., note, DIM);
    };
    if let Some(k) = t.lane.clips.get(v.clip) {
        section(
            d,
            at,
            "Clip",
            &format!("{} of {}", v.clip + 1, t.lane.clips.len()),
        );
        let secs = |f: u64| format!("{:.3} s", f as f64 / RATE as f64);
        for (n, (label, value)) in [
            ("Start", bars(v, k.start)),
            ("Length", secs(k.len)),
            ("Source in", secs(k.offset)),
        ]
        .iter()
        .enumerate()
        {
            let ry = at + 32. + n as f32 * 16.;
            d.text(12., ry, 10., label, DIM);
            d.right(SIDE - 10., ry, 10., value, TEXT);
        }
        at += 76.;
    }
    // Device chain gets whatever height remains.
    let room = ((y + h - at - 28.) / 24.).floor().max(0.) as usize;
    let shown = t.lane.chain.len().min(3);
    if shown > 0 && room >= shown {
        section(d, at, "Device chain", "");
        for (k, dev) in t.lane.chain.iter().take(3).enumerate() {
            let ry = at + 26. + k as f32 * 24.;
            let a = Action::ToggleFx(k);
            let hot = heat(v, a);
            d.rect(10., ry, SIDE - 20., 20., 3., mix(0x26262A, 0x3A3A40, hot));
            lamp(d, 22., ry + 10., dev.enabled);
            d.text(
                34.,
                ry + 10.,
                10.,
                fx_name(dev.fx),
                if dev.enabled { TEXT } else { DIM },
            );
            d.right(
                SIDE - 18.,
                ry + 10.,
                10.,
                &amount(dev).1,
                if dev.enabled { MID } else { DIM },
            );
            d.hit(a, 10., ry, SIDE - 20., 20.);
        }
    }
}
fn lamp(d: &mut Draw<'_>, x: f32, y: f32, on: bool) {
    d.circle(x, y, 5., INK);
    if on {
        d.circle(x, y, 4., 0x7A241F);
        d.circle(x, y, 3., RED);
        d.circle(x - 0.7, y - 0.8, 1.1, 0xFFC4B8);
    } else {
        d.circle(x, y, 3.2, 0x47474D);
    }
}

// ------------------------------------------------------------ lower panel

fn lower(d: &mut Draw<'_>, v: &View<'_>, w: f32, y: f32, h: f32) {
    d.rect(0., y, w, h, 0., BASE);
    shade(d, 0., y, w, 30., 0x222226, 0x1A1A1D);
    d.rect(0., y, w, 1., 0., 0x3A3A3F);
    d.rect(0., y + 30., w, 1., 0., INK);
    for (k, (tab, label)) in [
        (Tab::Devices, "Devices"),
        (Tab::Mixer, "Mixer"),
        (Tab::Notes, "Notes"),
    ]
    .into_iter()
    .enumerate()
    {
        let (x, on) = (12. + k as f32 * 88., v.tab == tab);
        let hot = heat(v, Action::Tab(tab));
        if on {
            d.rect(x, y + 4., 84., 28., 4., EDGE);
            d.rect(x + 1., y + 5., 82., 27., 3., BASE);
            d.rect(x + 1., y + 4., 82., 2., 1., RED);
        } else if hot > 0. {
            d.rect(x, y + 5., 84., 23., 4., 0x2E2E33);
        }
        d.center(
            x + 42.,
            y + 17.,
            11.,
            label,
            if on || hot > 0. { TEXT } else { MID },
        );
        d.hit(Action::Tab(tab), x, y + 2., 84., 28.);
    }
    if v.tab != Tab::Mixer {
        let i = v.selected.min(v.session.tracks.len() - 1);
        let name = fit(d, &v.session.tracks[i].lane.name, 11., 320.);
        let x = w - 14. - d.measure(&name, 11.);
        d.text(x, y + 16., 11., &name, TEXT);
        d.rect(x - 14., y + 12., 8., 8., 2., color(i));
    }
    let (y, h) = (y + 31., h - 31.);
    match v.tab {
        Tab::Devices => devices(d, v, w, y, h),
        Tab::Mixer => mixer(d, v, w, y, h),
        Tab::Notes => notes(d, v, w, y, h),
    }
}
fn empty(d: &mut Draw<'_>, w: f32, y: f32, h: f32, title: &str, body: &str) {
    d.center(w / 2., y + h / 2. - 9., 14., title, TEXT);
    d.center(w / 2., y + h / 2. + 12., 11., body, MID);
}
fn fx_name(fx: Fx) -> &'static str {
    match fx {
        Fx::Filter => "Filter",
        Fx::Drive => "Drive",
        Fx::Delay => "Delay",
        Fx::Dry => "Dry",
    }
}
/// Dial position and calibrated readout for a device's main parameter.
fn amount(dev: &Device) -> (f32, String) {
    let a = dev.amount;
    match dev.fx {
        Fx::Filter => (
            ((a.max(30.) / 30.).ln() / (20000f64 / 30.).ln()) as f32,
            if a >= 1000. {
                format!("{:.2} kHz", a / 1000.)
            } else {
                format!("{a:.0} Hz")
            },
        ),
        Fx::Drive => ((a / 24.) as f32, format!("{a:.1} dB")),
        Fx::Delay => (((a - 0.0625) / 1.9375) as f32, format!("{a:.2} beats")),
        Fx::Dry => (0., String::new()),
    }
}

fn devices(d: &mut Draw<'_>, v: &View<'_>, w: f32, y: f32, h: f32) {
    let i = v.selected.min(v.session.tracks.len() - 1);
    let chain = &v.session.tracks[i].lane.chain;
    if chain.is_empty() {
        empty(
            d,
            w,
            y,
            h,
            "No devices on this track",
            "Select a track with a device chain to shape its sound.",
        );
        return;
    }
    let weight = |fx| match fx {
        Fx::Filter => 3.3,
        Fx::Drive => 2.3,
        _ => 4.2f32,
    };
    let total: f32 = chain.iter().take(3).map(|x| weight(x.fx)).sum();
    let gaps = 24. + 12. * (chain.len().min(3) - 1) as f32;
    let unit = ((w - gaps) / total).min(190.);
    let mut x = 12.;
    for (k, dev) in chain.iter().take(3).enumerate() {
        let cw = unit * weight(dev.fx);
        if k > 0 {
            // Signal path between units.
            d.rect(x - 12., y + h / 2. - 1., 12., 2., 0., FAINT);
        }
        device(d, v, k, dev, x, y + 9., cw, h - 18.);
        x += cw + 12.;
    }
    if chain.len() > 3 {
        let label = format!("Showing 3 of {} devices", chain.len());
        d.text(290., y - 15., 10., &label, MID);
    }
}
#[allow(clippy::too_many_arguments)]
fn device(d: &mut Draw<'_>, v: &View<'_>, k: usize, dev: &Device, x: f32, y: f32, w: f32, h: f32) {
    d.rect(x, y + 1., w, h + 1., 6., INK);
    d.rect(x, y, w, h, 6., 0x47474D);
    d.rect(x + 1., y + 1., w - 2., h - 2., 5., 0x1B1B1E);
    shade(d, x + 1., y + 6., w - 2., h - 12., 0x27272B, 0x1B1B1E);
    d.rect(x + 1., y + 1., w - 2., 12., 5., 0x27272B);
    d.rect(x + 1., y + 29., w - 2., 1., 0., 0x111113);
    d.rect(x + 1., y + 30., w - 2., 1., 0., 0x333338);
    let a = Action::ToggleFx(k);
    key(d, x + 9., y + 6., 46., 18., false, RED, heat(v, a));
    lamp(d, x + 20., y + 15., dev.enabled);
    d.text(
        x + 30.,
        y + 15.,
        9.,
        if dev.enabled { "On" } else { "Off" },
        TEXT,
    );
    d.hit(a, x + 6., y + 3., 52., 24.);
    d.bold(
        x + 66.,
        y + 15.,
        12.,
        fx_name(dev.fx),
        if dev.enabled { TEXT } else { MID },
    );
    let kind = match dev.fx {
        Fx::Filter => "Low pass 12 dB/oct",
        Fx::Drive => "Soft saturation",
        Fx::Delay => "Tempo synced echo",
        Fx::Dry => "",
    };
    d.right(x + w - 12., y + 15., 10., kind, DIM);

    let accent = if dev.enabled { RED } else { 0x77777E };
    let r = ((h - 128.) / 2.5).clamp(26., 38.);
    let cy = y + 31. + (h - 31.) / 2. - 5.;
    let (value, readout) = amount(dev);
    let (gy, gh) = (y + 40., h - 50.);
    let act = Action::Amount(k);
    match dev.fx {
        Fx::Filter => {
            control(
                d,
                v,
                act,
                x + 60.,
                cy,
                r,
                "Cutoff",
                value,
                &readout,
                ("30", "20k"),
                accent,
            );
            response(d, dev, x + 122., gy, w - 134., gh, accent);
        }
        Fx::Drive => {
            control(
                d,
                v,
                act,
                x + 58.,
                cy,
                r,
                "Drive",
                value,
                &readout,
                ("0", "24"),
                accent,
            );
            transfer(d, dev, x + 116., gy, w - 128., gh, accent);
        }
        Fx::Delay => {
            let step = (r * 2.9).max(88.);
            control(
                d,
                v,
                act,
                x + 56.,
                cy,
                r,
                "Time",
                value,
                &readout,
                ("1/16", "2"),
                accent,
            );
            let fb = format!("{:.0} %", dev.feedback);
            let f = Action::Feedback(k);
            control(
                d,
                v,
                f,
                x + 56. + step,
                cy,
                r,
                "Feedback",
                dev.feedback as f32 / 85.,
                &fb,
                ("0", "85"),
                accent,
            );
            let m = format!("{:.0} %", dev.mix);
            let a = Action::Mix(k);
            control(
                d,
                v,
                a,
                x + 56. + step * 2.,
                cy,
                r,
                "Mix",
                dev.mix as f32 / 100.,
                &m,
                ("0", "100"),
                accent,
            );
            let gx = x + 56. + step * 2.5 + 8.;
            echoes(d, dev, gx, gy, x + w - 12. - gx, gh, accent);
        }
        Fx::Dry => {}
    }
}
fn screen(d: &mut Draw<'_>, x: f32, y: f32, w: f32, h: f32) {
    d.rect(x, y + 1., w, h, 4., 0x3E3E43);
    d.rect(x, y, w, h, 4., INK);
    d.rect(x + 1., y + 1., w - 2., h - 2., 3., WELL);
}
/// The engine's biquad low pass, evaluated at its own coefficients.
fn gain_db(cutoff: f64, freq: f64) -> f64 {
    let fs = RATE as f64;
    let tau = std::f64::consts::TAU;
    let w0 = tau * cutoff.min(fs * 0.49) / fs;
    let alpha = w0.sin() / (2. * 10f64.powf(1. / 20.));
    let c = w0.cos();
    let (b, a0) = ((1. - c) / 2., 1. + alpha);
    let w = tau * freq / fs;
    let (re, im) = (
        a0 - 2. * c * w.cos() + (1. - alpha) * (2. * w).cos(),
        2. * c * w.sin() - (1. - alpha) * (2. * w).sin(),
    );
    // |1 + 2z + z^2| = 2 + 2 cos w
    20. * (b * (2. + 2. * w.cos()) / re.hypot(im)).max(1e-9).log10()
}
fn response(d: &mut Draw<'_>, dev: &Device, x: f32, y: f32, w: f32, h: f32, accent: u32) {
    screen(d, x, y, w, h);
    let (l, t, r, b) = (x + 28., y + 7., x + w - 8., y + h - 18.);
    let fx = |f: f64| l + (r - l) * ((f / 20.).ln() / 1000f64.ln()) as f32;
    let dy = |g: f64| t + (b - t) * ((12. - g) / 48.) as f32;
    let mut curve = vec![];
    let n = (r - l) as usize;
    for i in 0..=n {
        let f = 20. * 1000f64.powf(i as f64 / n.max(1) as f64);
        let g = gain_db(dev.amount, f);
        curve.push((l + i as f32, dy(g.clamp(-36., 12.))));
        if g < -36. {
            break;
        }
    }
    let end = curve.last().map_or(l, |p| p.0);
    let mut fill = curve.clone();
    fill.extend([(end, b), (l, b)]);
    d.poly(&fill, if dev.enabled { TINT } else { 0x1A1A1D });
    for g in [12, 0, -12, -24, -36] {
        let yy = dy(g as f64).round();
        d.rect(
            l,
            yy,
            r - l,
            1.,
            0.,
            if g == 0 { 0x4A4A50 } else { 0x29292D },
        );
        let label = if g > 0 {
            format!("+{g}")
        } else {
            g.to_string()
        };
        d.right(l - 5., yy + 0.5, 8.5, &label, DIM);
    }
    for (f, label) in [
        (50., "50"),
        (100., "100"),
        (200., ""),
        (500., "500"),
        (1000., "1k"),
        (2000., ""),
        (5000., "5k"),
        (10000., "10k"),
    ] {
        let xx = fx(f).round();
        d.rect(xx, t, 1., b - t, 0., 0x232327);
        d.center(xx, b + 9., 8.5, label, DIM);
    }
    let cx = fx(dev.amount.clamp(20., 20000.));
    let mut yy = t;
    while yy < b {
        d.rect(cx.round(), yy, 1., 2., 0., mix(WELL, accent, 0.65));
        yy += 5.;
    }
    d.path(&curve, 5., mix(WELL, accent, 0.3));
    d.path(&curve, 2., accent);
    let cy = dy(gain_db(dev.amount, dev.amount.min(20000.)).clamp(-36., 12.));
    d.circle(cx, cy, 5.5, WELL);
    d.circle(cx, cy, 4.5, TEXT);
    d.circle(cx, cy, 2.5, accent);
}
/// Saturation curve as rendered: tanh over a clamped input, then -4 dB.
fn transfer(d: &mut Draw<'_>, dev: &Device, x: f32, y: f32, w: f32, h: f32, accent: u32) {
    screen(d, x, y, w, h);
    let (l, t, r, b) = (x + 8., y + 8., x + w - 8., y + h - 18.);
    let (cx, cy) = ((l + r) / 2., (t + b) / 2.);
    for i in 0..=4 {
        let k = i as f32 / 4.;
        let c = if i == 2 { 0x4A4A50 } else { 0x232327 };
        d.rect((l + (r - l) * k).round(), t, 1., b - t, 0., c);
        d.rect(l, (t + (b - t) * k).round(), r - l, 1., 0., c);
    }
    let pre = 10f32.powf(dev.amount as f32 / 20.);
    let post = 10f32.powf(-4. / 20.);
    let mut curve = vec![];
    let n = (r - l) as usize;
    for i in 0..=n {
        let q = i as f32 / n.max(1) as f32 * 2. - 1.;
        let o = (q * pre).clamp(-1., 1.).tanh() * post;
        curve.push((l + i as f32, cy - o / 0.55 * (b - t) / 2.));
    }
    let mut fill = curve.clone();
    fill.extend([(r, cy), (l, cy)]);
    d.poly(&fill, if dev.enabled { TINT } else { 0x1A1A1D });
    d.path(&curve, 5., mix(WELL, accent, 0.3));
    d.path(&curve, 2., accent);
    d.circle(cx, cy, 2., TEXT);
    d.center(cx, b + 9., 8.5, "Input to output", DIM);
}
/// Dry hit and its repeats, positioned in beats at their mixed levels.
fn echoes(d: &mut Draw<'_>, dev: &Device, x: f32, y: f32, w: f32, h: f32, accent: u32) {
    if w < 60. {
        return;
    }
    screen(d, x, y, w, h);
    let (l, t, r, b) = (x + 12., y + 10., x + w - 10., y + h - 18.);
    let beats = if dev.amount > 1. { 8. } else { 4. };
    let at = |k: f32| l + (r - l) * k / beats;
    for k in 0..=beats as usize {
        let xx = at(k as f32).round();
        d.rect(xx, t, 1., b - t, 0., 0x26262A);
        if beats < 5. || k % 2 == 0 {
            d.center(xx, b + 9., 8.5, &k.to_string(), DIM);
        }
    }
    d.rect(l, b, r - l, 1., 0., 0x4A4A50);
    let (mix_, fb) = (dev.mix as f32 / 100., dev.feedback as f32 / 100.);
    // Square root spread keeps the tail of a quiet mix legible.
    let tall = |g: f32| (b - t) * g.clamp(0., 1.).sqrt();
    let mut tips = vec![];
    let mut n = 1;
    while n <= 128 && n as f32 * dev.amount as f32 <= beats {
        let g = mix_ * fb.powi(n - 1);
        if g < 0.0005 {
            break;
        }
        tips.push((at(n as f32 * dev.amount as f32), tall(g)));
        n += 1;
    }
    if tips.len() > 1 {
        let line: Vec<_> = tips.iter().map(|&(x, g)| (x, b - g)).collect();
        d.path(&line, 1., mix(WELL, accent, 0.45));
    }
    let dry = tall(1. - mix_);
    d.rect(l - 1.5, b - dry, 3., dry, 1., MID);
    for (x, g) in tips {
        d.rect(x - 2.5, b - g, 5., g, 1., mix(WELL, accent, 0.4));
        d.rect(x - 1., b - g, 2., g, 1., accent);
        d.circle(x, b - g, 2.8, mix(accent, 0xFFFFFF, 0.3));
    }
}

fn mixer(d: &mut Draw<'_>, v: &View<'_>, w: f32, y: f32, h: f32) {
    let first = v.first.min(v.session.tracks.len().saturating_sub(1));
    let sw = ((w - 24. - 6. * 6. - 10.) / 7.).min(210.);
    let (y, h) = (y + 8., h - 16.);
    for (r, t) in v.session.tracks.iter().enumerate().skip(first).take(ROWS) {
        let x = 12. + (r - first) as f32 * (sw + 6.);
        let (c, on) = (color(r), r == v.selected);
        strip(d, x, y, sw, h, on, c);
        d.hit(Action::Select(r), x, y, sw, h);
        let ink = if audible(v, t) { TEXT } else { DIM };
        let name = fit(d, &t.lane.name, 11., sw - 38.);
        d.text(x + 28., y + 15., 11., &name, ink);
        d.text(
            x + 10.,
            y + 15.,
            10.,
            &(r + 1).to_string(),
            mix(c, 0xFFFFFF, 0.2),
        );
        let (fy, fh) = (y + 44., h - 64.);
        fader(
            d,
            v,
            Action::Volume(r),
            x + 50.,
            fy,
            fh,
            t.lane.volume as f32,
            2.,
            c,
        );
        meter(d, x + 75., fy - 4., 9., fh + 8., v.peaks[r], c);
        let rx = x + 98.;
        let rw = sw - 108.;
        d.text(rx, y + 42., 9., "Pan", DIM);
        d.right(rx + rw, y + 42., 9., &pan_text(t.lane.pan), TEXT);
        pan(d, v, r, rx, y + 58., rw, c);
        let kw = (rw - 4.) / 2.;
        latch(d, v, Action::Mute(r), rx, y + 76., kw, 22.);
        latch(d, v, Action::Solo(r), rx + kw + 4., y + 76., kw, 22.);
        readout(d, rx, y + h - 48., rw, "Volume", &db(t.lane.volume));
    }
    let x = w - 12. - sw;
    strip(d, x, y, sw, h, false, RED);
    d.bold(x + 10., y + 15., 11., "Master", TEXT);
    let (fy, fh) = (y + 44., h - 64.);
    let m = v.session.master;
    fader(d, v, Action::Master, x + 50., fy, fh, m, 1.5, RED);
    meter(d, x + 75., fy - 4., 13., fh + 8., v.master_peak, RED);
    let (rx, rw) = (x + 98., sw - 108.);
    readout(d, rx, y + 40., rw, "Peak", &db(v.master_peak as f64));
    readout(d, rx, y + h - 48., rw, "Volume", &db(m as f64));
}
fn strip(d: &mut Draw<'_>, x: f32, y: f32, w: f32, h: f32, on: bool, c: u32) {
    d.rect(x, y + 1., w, h + 1., 5., INK);
    d.rect(x, y, w, h, 5., if on { c } else { 0x3E3E43 });
    let top = if on { mix(0x27272B, c, 0.12) } else { 0x242428 };
    d.rect(x + 1., y + 1., w - 2., h - 2., 4., 0x18181B);
    d.rect(x + 1., y + 1., w - 2., 12., 4., top);
    shade(d, x + 1., y + 6., w - 2., h - 12., top, 0x18181B);
    d.rect(x + 4., y, w - 8., 3., 1., c);
    d.rect(x + 1., y + 27., w - 2., 1., 0., 0x111113);
}
fn readout(d: &mut Draw<'_>, x: f32, y: f32, w: f32, label: &str, value: &str) {
    d.text(x, y, 9., label, DIM);
    d.rect(x, y + 9., w, 20., 3., RULE);
    d.rect(x + 1., y + 10., w - 2., 18., 2., WELL);
    d.center(x + w / 2., y + 19., 9.5, value, TEXT);
}

fn notes(d: &mut Draw<'_>, v: &View<'_>, w: f32, y: f32, h: f32) {
    let i = v.selected.min(v.session.tracks.len() - 1);
    let t = &v.session.tracks[i];
    let lane = &t.lane;
    // Same preconditions the session enforces before re-rendering a synth bar.
    if lane.notes.is_empty() {
        empty(
            d,
            w,
            y,
            h,
            "This track plays audio",
            "Select a synth track to edit its steps.",
        );
        return;
    }
    if lane.has_appended_audio || lane.effect_print.is_some() || t.media.frames > RATE as u64 * 8 {
        empty(
            d,
            w,
            y,
            h,
            "These notes are printed to audio",
            "Select a synth track without added or printed audio.",
        );
        return;
    }
    let c = color(i);
    let side = 150.;
    let (gx, gy) = (12. + 46., y + 22.);
    let gw = w - gx - side - 24.;
    let (cw, rh) = (gw / 16., (h - 30.) / 12.);
    let playing = v.playing.then(|| {
        let clip = lane
            .clips
            .iter()
            .find(|k| k.start <= v.cursor && v.cursor < k.end())?;
        let pos = (clip.offset + v.cursor - clip.start) as f64 / t.media.frames.max(1) as f64 * 16.;
        let s = pos as u8;
        // Swing delays every odd step.
        let late = s % 2 == 1 && pos.fract() < lane.swing as f64 / 100.;
        Some(if late { s - 1 } else { s })
    });
    let now = playing.flatten();
    d.rect(11., gy - 1., gx - 11. + gw + 1., rh * 12. + 2., 0., INK);
    for s in 0..16u8 {
        let x = gx + s as f32 * cw;
        if now == Some(s) {
            d.rect(x, y + 4., cw - 1., 15., 3., mix(WELL, c, 0.5));
        }
        let strong = s % 4 == 0;
        d.center(
            x + cw / 2.,
            y + 12.,
            9.5,
            &(s + 1).to_string(),
            if strong || now == Some(s) { TEXT } else { DIM },
        );
    }
    for r in 0..12u8 {
        let pitch = 71 - r;
        let sharp = NAMES[pitch as usize % 12].contains('#');
        let ry = gy + r as f32 * rh;
        // Keyboard.
        d.rect(
            12.,
            ry,
            45.,
            rh - 1.,
            2.,
            if sharp { 0x1C1C1F } else { 0xD6D6D3 },
        );
        if sharp {
            d.rect(12., ry, 30., rh - 1., 2., 0x37373C);
        }
        let name = format!("{}4", NAMES[pitch as usize % 12]);
        d.right(
            if sharp { 37. } else { 52. },
            ry + rh / 2.,
            9.,
            &name,
            if sharp { MID } else { 0x1A1A1D },
        );
        for s in 0..16u8 {
            let a = Action::Note(s, pitch);
            let hot = heat(v, a);
            let x = gx + s as f32 * cw;
            let mut base = if sharp { 0x141416 } else { 0x1D1D20 };
            if s / 4 % 2 == 1 {
                base = mix(base, 0xFFFFFF, 0.035);
            }
            if now == Some(s) {
                base = mix(base, c, 0.16);
            }
            let gap = if s % 4 == 3 { 2. } else { 1. };
            d.rect(x, ry, cw - gap, rh - 1., 1., mix(base, c, hot * 0.4));
            if let Some(n) = lane.notes.iter().find(|n| n.0 == s && n.1 == pitch) {
                let vel = n.2 as f32 / 127.;
                let ink = mix(mix(WELL, c, 0.55), c, vel);
                d.rect(x, ry, cw - gap, rh - 1., 3., mix(ink, 0xFFFFFF, 0.35));
                d.rect(
                    x + 1.,
                    ry + 1.5,
                    cw - gap - 2.,
                    rh - 3.5,
                    2.,
                    mix(ink, 0xFFFFFF, hot * 0.3),
                );
                d.rect(
                    x + 5.,
                    ry + rh - 5.,
                    (cw - gap - 10.) * vel,
                    1.5,
                    0.,
                    0x1A1A1D,
                );
            }
            d.hit(a, x, ry, cw, rh);
        }
    }
    let sx = gx + gw + 18.;
    d.bold(sx, y + 32., 12., "Step pattern", TEXT);
    let outside = lane
        .notes
        .iter()
        .filter(|n| !(60..72).contains(&n.1))
        .count();
    let mut rows = vec![
        ("Voice", format!("{:?}", lane.voice)),
        ("Swing", format!("{} %", lane.swing)),
        ("Notes", lane.notes.len().to_string()),
        ("Range", "C4 to B4".into()),
    ];
    if outside > 0 {
        rows.push(("Off grid", outside.to_string()));
    }
    for (k, (label, value)) in rows.iter().enumerate() {
        let ry = y + 58. + k as f32 * 22.;
        d.text(sx, ry, 10., label, DIM);
        d.right(w - 14., ry, 10., value, TEXT);
        d.rect(sx, ry + 11., w - 14. - sx, 1., 0., RULE);
    }
    d.text(sx, y + h - 20., 10., "Click a step to toggle", MID);
}

// ------------------------------------------------------------ status line

fn hint(a: Action) -> &'static str {
    match a {
        Action::Play => "Play or pause",
        Action::Stop => "Stop playback",
        Action::Loop => "Loop the arrangement",
        Action::Save => "Save a new session file in Music/TrackCraft/Skia",
        Action::Export => "Export a new audio file to Music/TrackCraft/Skia",
        Action::Undo => "Undo the last edit",
        Action::Redo => "Redo the last undone edit",
        Action::Snap => "Snap edits to the grid",
        Action::ZoomIn => "Zoom in on the timeline",
        Action::ZoomOut => "Zoom out of the timeline",
        Action::Fit => "Fit the arrangement in view",
        Action::Split => "Split the selected clip at the playhead",
        Action::Duplicate => "Duplicate the selected clip",
        Action::Delete => "Delete the selected clip",
        Action::Tab(_) => "Show this panel",
        Action::Select(_) => "Select this track",
        Action::Mute(_) => "Mute this track",
        Action::Solo(_) => "Solo this track",
        Action::Volume(_) => "Drag up or down to set track volume",
        Action::Pan(_) => "Drag left or right to pan",
        Action::Master => "Drag up or down to set master volume",
        Action::ToggleFx(_) => "Turn this device on or off",
        Action::Amount(_) | Action::Feedback(_) | Action::Mix(_) => "Drag up or down to adjust",
        Action::Seek => "Click or drag to move the playhead",
        Action::Clip(..) => "Drag to move this clip",
        Action::Left(..) => "Drag to trim the start",
        Action::Right(..) => "Drag to trim the end",
        Action::Note(..) => "Add or remove this note",
        Action::ScrollUp => "Show earlier tracks",
        Action::ScrollDown => "Show later tracks",
        Action::Previous => "Scroll the timeline left",
        Action::Next => "Scroll the timeline right",
    }
}
fn footer(d: &mut Draw<'_>, v: &View<'_>, w: f32, y: f32) {
    d.rect(0., y, w, FOOT, 0., 0x101012);
    d.rect(0., y, w, 1., 0., 0x303034);
    let cy = y + FOOT / 2. + 0.5;
    d.circle(15., cy, 3., if v.playing { RED } else { FAINT });
    let status = fit(d, v.status, 10., w * 0.45);
    d.text(26., cy, 10., &status, TEXT);
    d.right(w - 12., cy, 10., "48 kHz stereo", DIM);
    if let Some(a) = v.active.or(v.hover) {
        d.right(w - 112., cy, 10., hint(a), MID);
    }
}

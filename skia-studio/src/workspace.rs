// SPDX-License-Identifier: GPL-3.0-or-later
//! Workspace presentation. Reads a `View`, paints it and registers hits.
use crate::{
    bridge::{Action, Tab, Tool, View},
    paint::Draw,
    session::{Clip, Device, Fx, Instrument, Note, Section, Track, BAR, PEAK, RATE, STEP},
};
use std::borrow::Cow;

#[path = "workspace/curve.rs"]
mod curve;
#[path = "workspace/launcher.rs"]
mod launcher;

const INK: u32 = 0x070708;
const WELL: u32 = 0x0C0C0E;
const BASE: u32 = 0x121214;
const PANEL: u32 = 0x18181B;
const RAISED: u32 = 0x232327;
const EDGE: u32 = 0x38383D;
const RULE: u32 = 0x2B2B2F;
const TEXT: u32 = 0xF2F2F0;
const MID: u32 = 0xC4C4C8;
const DIM: u32 = 0xA4A4AA;
const FAINT: u32 = 0x66666D;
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
/// Divider between the arrangement and the dock.
const GRIP: f32 = 6.;
/// Shortest dock that still holds every panel.
const DOCK_MIN: f32 = 216.;
/// Shortest arrangement that keeps six usable rows.
const ARRANGE_MIN: f32 = 326.;
/// Zero-based page opened by F4 and by F8.
const MIDI: usize = 3;
const HELP: usize = 7;
/// Graphical pages opened by F10 and F11.
const LAUNCHER: usize = 9;
const CURVE: usize = 10;
const START: &str = "Ctrl+I imports audio, R records, F4 opens MIDI, 3 shows notes.";
const NAMES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

pub fn draw(d: &mut Draw<'_>, v: &View<'_>, w: f32, h: f32) {
    d.rect(0., 0., w, h, 0., INK);
    let split = h - FOOT - dock(h, v.dock_height);
    arrangement(d, v, SIDE + 1., TOP, w - SIDE - 1., split - TOP);
    inspector(d, v, TOP, split - TOP);
    lower(d, v, w, split + GRIP, h - FOOT - split - GRIP);
    divider(d, v, w, split);
    header(d, v, w);
    footer(d, v, w, h - FOOT);
}
/// Dock height including its divider. Zero asks for the automatic size.
pub fn dock(h: f32, want: f32) -> f32 {
    let most = (h - FOOT - TOP - ARRANGE_MIN).max(DOCK_MIN);
    let want = if want > 0. {
        want
    } else {
        (h * 0.33).clamp(273., 325.)
    };
    want.clamp(DOCK_MIN, most)
}
fn divider(d: &mut Draw<'_>, v: &View<'_>, w: f32, y: f32) {
    let hot = heat(v, Action::Resize);
    d.rect(0., y, w, GRIP, 0., INK);
    d.rect(0., y + 1., w, GRIP - 2., 0., mix(RAISED, FAINT, hot));
    d.rect(w / 2. - 18., y + 2., 36., 2., 0., mix(FAINT, TEXT, hot));
    // Reaches past the visible bar, up to the tab hit area.
    d.hit(Action::Resize, 0., y - 2., w, GRIP + 4.);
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
/// Dark or light ink, whichever reads better on `bg`.
fn ink_on(bg: u32) -> u32 {
    let ch = |s: u32| (bg >> s & 255) as f32;
    if ch(16) * 0.299 + ch(8) * 0.587 + ch(0) * 0.114 > 118. {
        0x0D0D0F
    } else {
        TEXT
    }
}
fn trim(label: &str, max: f32, measure: impl Fn(&str) -> f32) -> String {
    if measure(label) <= max {
        return label.into();
    }
    let mut chars: Vec<char> = label.chars().collect();
    while chars.pop().is_some() {
        let short: String = chars.iter().collect::<String>().trim_end().to_string() + "…";
        if measure(&short) <= max {
            return short;
        }
    }
    String::new()
}
fn fit(d: &Draw<'_>, label: &str, size: f32, max: f32) -> String {
    trim(label, max, |s| d.measure(s, size))
}
fn fit_bold(d: &Draw<'_>, label: &str, size: f32, max: f32) -> String {
    trim(label, max, |s| d.measure_bold(s, size))
}
/// Frames in one quarter note.
fn beat(s: &Section) -> f64 {
    RATE as f64 * 60. / s.bpm.max(1) as f64
}
/// Bar, beat and sixteenth under the tempo and meter in force at `frame`.
fn bars(v: &View<'_>, frame: u64) -> String {
    let s = v.session.section(frame);
    let six = ((frame.saturating_sub(s.frame) as f64 + 1.) / beat(&s) * 4.) as u64;
    let meter = s.meter.max(1) as u64;
    format!(
        "{}.{}.{}",
        s.bar + six / (4 * meter),
        six / 4 % meter + 1,
        six % 4 + 1
    )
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
/// Selected track, or the nearest one. None in an empty session.
fn current<'a>(v: &View<'a>) -> Option<(usize, &'a Track)> {
    let tracks = &v.session.tracks;
    let i = v.selected.min(tracks.len().checked_sub(1)?);
    Some((i, &tracks[i]))
}
fn key_name(key: u8) -> String {
    format!("{}{}", NAMES[key as usize % 12], key as i32 / 12 - 1)
}
/// General MIDI percussion name, where the drum kit has one.
fn drum_name(key: u8) -> Option<&'static str> {
    Some(match key {
        35 | 36 => "Kick",
        37 => "Rim",
        38 | 40 => "Snare",
        39 => "Clap",
        41 | 43 | 45 | 47 | 48 | 50 => "Tom",
        42 => "Cl hat",
        44 => "Ped hat",
        46 => "Op hat",
        49 | 57 => "Crash",
        51 | 59 => "Ride",
        52 => "China",
        53 => "Bell",
        55 => "Splash",
        _ => return None,
    })
}
/// What plays this lane's notes. None for a plain audio lane.
fn instrument(t: &Track) -> Option<Instrument> {
    match &t.lane.sequence {
        Some(s) => Some(s.instrument),
        None => (!t.lane.notes.is_empty()).then_some(Instrument::Synth),
    }
}
fn peak(v: &View<'_>, i: usize) -> f32 {
    v.peaks.get(i).copied().unwrap_or(0.)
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
    let ((x, y, w, h), (ux, uy)) = (d.snap(x, y, w, h), d.unit());
    d.rect(x, y, w, h + uy, 4., INK);
    let face = if lit { accent } else { 0x2C2C31 };
    let lift = mix(face, 0xFFFFFF, if lit { 0.22 } else { 0.14 });
    d.rect(x + ux, y + uy, w - 2. * ux, h - 2. * uy, 3., lift);
    let face = if heat >= 1. {
        mix(face, INK, 0.3)
    } else {
        mix(face, 0xFFFFFF, heat * 0.18)
    };
    d.rect(x + ux, y + 2. * uy, w - 2. * ux, h - 3. * uy, 3., face);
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
    let solid = matches!(a, Action::Play | Action::Record);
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
    // The record dot stays red until the whole key turns red.
    let armed = a == Action::Record && enabled && !lit;
    icon(d, a, cx, y + h / 2., if armed { RED } else { ink });
    if !label.is_empty() {
        d.text(x + 27., y + h / 2., 11., label, ink);
    }
    if enabled {
        d.hit(a, x, y, w, h);
    }
}
fn icon(d: &mut Draw<'_>, a: Action, x: f32, y: f32, c: u32) {
    let (x, y) = (d.px(x), d.py(y));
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
        Action::Play => d.poly(&[(x - 5., y - 6.5), (x + 7., y), (x - 5., y + 6.5)], c),
        Action::Stop => d.rect(x - 5., y - 5., 10., 10., 1., c),
        Action::Record => d.circle(x, y, 5.5, c),
        Action::Loop => {
            d.elbow(
                &[(x - 7., y + 1.), (x - 7., y - 4.), (x + 4., y - 4.)],
                1.6,
                c,
            );
            d.elbow(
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
            d.elbow(
                &[
                    (x - 6., y + 2.),
                    (x - 6., y + 6.),
                    (x + 6., y + 6.),
                    (x + 6., y + 2.),
                ],
                1.6,
                c,
            );
            d.elbow(&[(x, y + 2.), (x, y - 3.)], 1.6, c);
            tri(d, x, y - 3., 0., -3.8);
        }
        Action::Snap => {
            d.arc(x, y + 1., 4.5, 0., 180., 3., c);
            d.rect(x - 6., y - 5., 3., 6., 0., c);
            d.rect(x + 3., y - 5., 3., 6., 0., c);
        }
        Action::ZoomIn | Action::ZoomOut => {
            // Lens centre sits mid-hairline, so the sign inside is symmetric.
            let (ux, uy) = d.unit();
            let (cx, cy) = (x - 1. + ux / 2., y - 1. + uy / 2.);
            d.arc(cx, cy, 4.8, 0., 360., 1.4, c);
            d.line(cx + 3.8, cy + 3.8, x + 6., y + 6., 2., c);
            d.rect(x - 3., y - 1., 4. + ux, uy, 0., c);
            if a == Action::ZoomIn {
                d.rect(x - 1., y - 3., ux, 4. + uy, 0., c);
            }
        }
        Action::Fit => {
            d.rect(x - 7., y - 5., 2., 10., 0., c);
            d.rect(x + 5., y - 5., 2., 10., 0., c);
            d.rect(x - 3., y - 1., 6., 2., 0., c);
            tri(d, x - 2.6, y, -2.6, 0.);
            tri(d, x + 2.6, y, 2.6, 0.);
        }
        Action::Split => {
            d.rect(x - 7., y - 4., 5., 8., 1., c);
            d.rect(x + 2., y - 4., 5., 8., 1., c);
            d.rect(x - 1., y - 7., 2., 14., 0., c);
        }
        Action::Duplicate => {
            d.elbow(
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
            d.rect(x - 6., y - 5., 12., 2., 0., c);
            d.rect(x - 2., y - 7., 4., 2., 0., c);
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
            d.rect(x - 1., y - 1., 2., 5., 0., c);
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
    d.center(x + w / 2., y + h / 2., 11., label, c);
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
    d.center(cx - r * 0.98, cy + r * 1.2, 10., ends.0, DIM);
    d.center(cx + r * 0.98, cy + r * 1.2, 10., ends.1, DIM);
    let y = cy + r * 1.28 + 11.;
    let rim = if hot > 0. { FAINT } else { RULE };
    d.bezel(cx - 36., y, 72., 20., 4., rim, WELL);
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
    d.hit(a, x - 4., cy - 9., w + 8., 18.);
    let (x, cy) = (d.px(x), d.py(cy));
    let mid = d.px(x + w / 2.);
    let at = d.px(mid + p * (w / 2. - 4.));
    let ux = d.unit().0;
    d.rect(x, cy - 2., w, 4., 2., INK);
    d.rect(x + 1., cy - 1., w - 2., 2., 0., EDGE);
    d.rect(mid.min(at), cy - 1., (at - mid).abs(), 2., 0., accent);
    d.rect(mid, cy - 5., ux, 10., 0., FAINT);
    // One hairline wider than even, so the groove is truly central.
    d.rect(at - 4., cy - 6., 8. + ux, 13., 2., INK);
    d.rect(
        at - 3.,
        cy - 5.,
        6. + ux,
        10.,
        1.5,
        mix(0x9A9AA1, TEXT, hot),
    );
    d.rect(at, cy - 4., ux, 8., 0., 0x222226);
}
#[allow(clippy::too_many_arguments)]
fn meter(d: &mut Draw<'_>, x: f32, y: f32, w: f32, h: f32, peak: f32, accent: u32) {
    let (x, y, w, h) = d.snap(x, y, w, h);
    d.rect(x - 2., y - 2., w + 4., h + 4., 2., INK);
    // Whole pixel pitch keeps every segment and gap identical.
    let (pitch, uy) = ((4. * d.sy).round().max(2.) / d.sy, d.unit().1);
    let n = (h / pitch + 0.01).floor().max(1.);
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
        d.rect(x, y + i * pitch, w, pitch - uy, 0., c);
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
    d.hit(a, x - 40., y - 12., 58., h + 24.);
    let x = d.px(x);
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
        let ty = d.py(y + h * (1. - gain / max));
        let c = if gain == 1. { MID } else { 0x4E4E54 };
        d.rect(x - 16., ty, 32., 1., 0., c);
        d.right(
            x - 20.,
            ty + 0.5,
            10.,
            label,
            if gain == 1. { TEXT } else { DIM },
        );
    }
    d.rect(x - 3., y - 3., 6., h + 6., 3., INK);
    d.rect(x + 2., y - 1., 1., h + 2., 0., EDGE);
    let at = d.py(y + h * (1. - (value / max).clamp(0., 1.)));
    d.rect(x - 1., at, 2., y + h - at, 0., accent);
    d.rect(x - 13., at - 9., 26., 22., 3., INK);
    d.rect(x - 12., at - 10., 24., 20., 3., 0x7E7E86);
    d.shade(
        x - 12.,
        at - 8.,
        24.,
        8.,
        mix(0x5C5C63, 0x85858D, hot),
        0x38383D,
    );
    d.shade(x - 12., at, 24., 8., 0x2E2E33, 0x4A4A50);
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
}

// ---------------------------------------------------------------- top bar

fn header(d: &mut Draw<'_>, v: &View<'_>, w: f32) {
    d.shade(0., 0., w, TOP - 1., 0x2A2A2E, 0x1B1B1E);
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
        !v.session.tracks.is_empty(),
    );
    master(d, v, right + 260.);

    let span = 3. * 38. + 8. + 164. + 262.;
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
        v.playing || !v.session.tracks.is_empty(),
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
    button(
        d,
        v,
        Action::Record,
        x + 114.,
        10.,
        78.,
        31.,
        "Record",
        v.recording,
        true,
    );
    let ix = x + 202.;
    d.text(ix, 17., 10., "In", if v.recording { TEXT } else { MID });
    let c = if v.input_peak > 1. { HOT } else { TEXT };
    d.right(ix + 68., 17., 10., &db(v.input_peak as f64), c);
    level(d, ix, 26., 16, v.input_peak);
    let left = x;
    let x = x + 286.;
    d.rect(x, 7., 262., 38., 5., 0x3A3A3F);
    d.bezel(
        x,
        6.,
        262.,
        38.,
        5.,
        if v.recording { RED } else { INK },
        WELL,
    );
    // High bar numbers and long meters step down in size to stay in their cell.
    let position = bars(v, v.cursor);
    let size = [17., 15., 13.]
        .into_iter()
        .find(|s| d.measure_bold(&position, *s) <= 80.)
        .unwrap_or(11.);
    d.bold(
        x + 12.,
        20.,
        size,
        &position,
        if v.playing { HOT } else { TEXT },
    );
    d.text(x + 12., 36., 10., "Bar", DIM);
    d.rect(x + 96., 13., 1., 24., 0., RULE);
    d.text(x + 106., 20., 13., &clock(v.cursor), TEXT);
    d.text(x + 106., 36., 10., "Time", DIM);
    d.rect(x + 188., 13., 1., 24., 0., RULE);
    let now = v.session.section(v.cursor);
    d.text(x + 198., 20., 13., &now.bpm.to_string(), TEXT);
    d.text(x + 198., 36., 10., "BPM", DIM);
    d.right(x + 252., 20., 11., &format!("{}/4", now.meter), MID);
    if v.recording {
        d.right(x + 252., 36., 10., "REC", HOT);
    }

    let room = left - 14. - 46.;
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
        10.,
        "Master",
        if hot > 0. { TEXT } else { MID },
    );
    let peak = v.master_peak;
    let c = if peak > 1. { HOT } else { TEXT };
    d.right(x + 148., 13., 10., &db(peak as f64), c);
    level(d, x + 33., 20., 28, peak);
    for (label, g) in [("-36", -36f32), ("-18", -18.), ("-6", -6.), ("0", 0.)] {
        let tx = x + 35. + (g + 54.) / 60. * 112.;
        d.rect(tx, 32., 1., 3., 0., FAINT);
        d.center(tx, 40., 9., label, DIM);
    }
    d.hit(Action::Master, x - 2., 8., 34., 36.);
}
/// Horizontal meter in a well, `4 * n + 4` wide.
fn level(d: &mut Draw<'_>, x: f32, y: f32, n: usize, peak: f32) {
    d.rect(x, y, n as f32 * 4. + 4., 11., 2., INK);
    let (at, gap) = (meter_at(peak), d.unit().0);
    for i in 0..n {
        let t = (i + 1) as f32 / n as f32;
        let on = peak > 0.002 && at >= t - 0.5 / n as f32;
        let c = match on {
            false => 0x242428,
            true if t > 0.9 => TEXT,
            true => mix(0xA7302A, HOT, t),
        };
        let from = x + 2. + i as f32 * 4.;
        let (l, r) = (d.px(from), d.px(from + 4.));
        d.rect(l, y + 2., r - l - gap, 7., 0., c);
    }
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
    let sections = v.session.sections();
    ruler(d, v, &axis, &sections, x, top);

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
    grid(d, &axis, &sections, lanes, row * ROWS as f32);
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
                let score = score(t);
                for (k, c) in t.lane.clips.iter().enumerate() {
                    clip(d, v, &axis, (i, k), t, c, score.as_ref(), ry + 2., row - 5.);
                }
                d.restore();
            }
            None => d.rect(x, ry, HEAD, row, 0., BASE),
        }
    }
    d.rect(axis.x - 1., top, 1., h - TOOLS, 0., INK);

    let bottom = lanes + row * ROWS as f32;
    if v.session.tracks.is_empty() {
        welcome(d, v, axis.x + axis.w / 2., (lanes + bottom) / 2.);
    }
    let at = axis.at(v.cursor as f64);
    if at >= axis.x && at <= axis.x + axis.w {
        let px = d.px(at);
        let ux = d.unit().0;
        d.rect(px - ux, top + 10., 3. * ux, bottom - top - 10., 0., INK);
        d.rect(px, top + 10., ux, bottom - top - 10., 0., HOT);
        // The marker is centred on the hairline.
        let m = px + ux / 2.;
        d.poly(
            &[
                (m - 6., top + 3.),
                (m + 6., top + 3.),
                (m + 6., top + 8.),
                (m, top + 14.),
                (m - 6., top + 8.),
            ],
            INK,
        );
        d.poly(
            &[
                (m - 5., top + 4.),
                (m + 5., top + 4.),
                (m + 5., top + 7.5),
                (m, top + 12.5),
                (m - 5., top + 7.5),
            ],
            HOT,
        );
    }
    d.hit(Action::Seek, axis.x, top, axis.w, RULER);
    overview(d, v, &axis, x, bottom, first);
}

/// First steps for an empty session, over the lanes.
fn welcome(d: &mut Draw<'_>, v: &View<'_>, cx: f32, cy: f32) {
    let (w, h) = (392., 164.);
    let (x, y) = (cx - w / 2., cy - h / 2.);
    d.bezel(x, y, w, h, 6., EDGE, PANEL);
    d.bold(x + 18., y + 24., 14., "Add your first track", TEXT);
    let midi = Action::Tab(Tab::Tools(MIDI));
    for (n, (keys, label, action)) in [
        ("Ctrl+I", "Import audio, or drop a file here", None),
        ("R", "Record from your input", Some(Action::Record)),
        (
            "F4",
            "Open MIDI tools, then 3 for the note grid",
            Some(midi),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let ry = y + 44. + n as f32 * 36.;
        if let Some(a) = action {
            let hot = heat(v, a);
            d.rect(x + 10., ry, w - 20., 32., 4., mix(RAISED, FAINT, hot * 0.6));
            icon(d, Action::Next, x + w - 24., ry + 16., MID);
            d.hit(a, x + 10., ry, w - 20., 32.);
        }
        d.bezel(x + 18., ry + 6., 52., 20., 3., FAINT, WELL);
        d.center(x + 44., ry + 16., 11., keys, TEXT);
        d.text(x + 84., ry + 16., 12., label, TEXT);
    }
}

fn toolbar(d: &mut Draw<'_>, v: &View<'_>, x: f32, y: f32, w: f32) {
    d.shade(x, y, w, TOOLS - 1., 0x1F1F23, PANEL);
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

/// Labelled and finest grid steps in beats, thinned until each has room.
fn steps(axis: &Axis, bf: f64, meter: f64) -> (f64, f64) {
    let grow = |least: f32| {
        let mut step = meter;
        while axis.px(step * bf) < least && step < 1e6 {
            step *= 2.;
        }
        step
    };
    let bar = grow(52.);
    // Half bars only divide an even meter.
    let half = if meter > 2. && meter % 2. == 0. {
        2.
    } else {
        1.
    };
    let fine = [0.25, 0.5, 1., half]
        .into_iter()
        .find(|s| *s <= meter && axis.px(s * bf) >= 9.)
        .unwrap_or_else(|| grow(9.));
    (bar, fine.min(bar))
}
/// One grid line, placed in beats from the start of its section.
struct Line {
    x: f32,
    beat: f64,
    /// Labelled and finest steps in beats.
    bar: f64,
    fine: f64,
}
/// Frame where a section's lines stop. The last tempo runs on past the music.
fn until(sections: &[Section], i: usize) -> f64 {
    if i + 1 < sections.len() {
        sections[i].end as f64
    } else {
        f64::INFINITY
    }
}
/// Visible grid lines, restarting at every tempo or meter change. Sections
/// too narrow to see share a line, so a dense map costs no more than a wide view.
fn lines(axis: &Axis, sections: &[Section], mut f: impl FnMut(usize, Line)) {
    // Labels start at their line, so lines just out of view still count.
    let from = axis.start - 160. / axis.w.max(1.) as f64 * axis.span;
    let first = sections
        .partition_point(|s| s.end as f64 <= axis.start)
        .min(sections.len().saturating_sub(1));
    let mut last = f32::NEG_INFINITY;
    for (i, s) in sections.iter().enumerate().skip(first) {
        let start = s.frame as f64;
        if start > axis.start + axis.span {
            break;
        }
        let bf = beat(s);
        let (bar, fine) = steps(axis, bf, s.meter.max(1) as f64);
        let stop = until(sections, i);
        let end = axis.at(stop);
        let skip = ((from - start) / (fine * bf)).floor().max(0.) as u64;
        for n in skip..skip + 4000 {
            let beat = n as f64 * fine;
            let at = start + beat * bf;
            let x = axis.at(at);
            // The next section's own first line wins over a near miss.
            let late = n > 0 && (at + 1. >= stop || end - x < 4.);
            if x > axis.x + axis.w || late {
                break;
            }
            if end - x >= 4. || x - last >= 4. {
                last = x;
                f(i, Line { x, beat, bar, fine });
            }
        }
    }
}
/// What a section changes. Empty when the whole session keeps one tempo.
fn change(sections: &[Section], i: usize) -> String {
    let s = &sections[i];
    let before = i.checked_sub(1).map(|k| &sections[k]);
    let tempo = before.map_or(sections.len() > 1, |b| b.bpm != s.bpm);
    let meter = before.map_or(sections.len() > 1, |b| b.meter != s.meter);
    match (tempo, meter) {
        (true, true) => format!("{} BPM  {}/4", s.bpm, s.meter),
        (true, false) => format!("{} BPM", s.bpm),
        (false, true) => format!("{}/4", s.meter),
        _ => String::new(),
    }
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
            f(n, x);
        }
    }
}
fn grid(d: &mut Draw<'_>, axis: &Axis, sections: &[Section], y: f32, h: f32) {
    lines(axis, sections, |i, l| {
        let c = if i > 0 && l.beat == 0. {
            // Tempo and meter changes stand out from ordinary bars.
            0x55555C
        } else if l.beat % l.bar == 0. {
            0x303035
        } else if l.beat % 1. == 0. && l.fine < 1. {
            0x222226
        } else {
            0x18181B
        };
        d.rect(l.x, y, 1., h, 0., c);
    });
}
fn ruler(d: &mut Draw<'_>, v: &View<'_>, axis: &Axis, sections: &[Section], x: f32, y: f32) {
    d.rect(x, y, HEAD, RULER, 0., PANEL);
    let shown = v.session.tracks.len();
    let first = v.first.min(shown.saturating_sub(1));
    let last = (first + ROWS).min(shown);
    d.text(x + 12., y + 12., 11., "Tracks", TEXT);
    let count = if shown == 0 {
        "None yet".into()
    } else {
        format!("{} to {last} of {shown}", first + 1)
    };
    d.text(x + 12., y + 25., 10., &count, DIM);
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
    d.shade(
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
    // Labels stay clear of the previous one and inside their own section.
    let mut clear = f32::NEG_INFINITY;
    lines(axis, sections, |i, l| {
        let (s, x) = (&sections[i], l.x);
        let limit = axis.at(until(sections, i));
        let (px, meter) = (axis.px(beat(s)), s.meter.max(1) as u64);
        let whole = l.beat % 1. == 0.;
        let bar = s.bar + l.beat as u64 / meter;
        let quarter = l.beat as u64 % meter + 1;
        let (label, size, c) = if l.beat % l.bar == 0. {
            d.rect(x, y, 1., 20., 0., 0x85858C);
            (bar.to_string(), 11., TEXT)
        } else {
            let t = if whole { 6. } else { 3. };
            d.rect(x, y + 20. - t, 1., t, 0., 0x5C5C62);
            // Close zoom has no bar line in view, so name beats and sixteenths.
            if whole && l.fine <= 1. && px >= 60. {
                (format!("{bar}.{quarter}"), 10., MID)
            } else if !whole && l.fine == 0.25 && px / 4. >= 60. {
                let six = (l.beat.fract() * 4.) as u64 + 1;
                (format!("{bar}.{quarter}.{six}"), 10., DIM)
            } else {
                return;
            }
        };
        let end = x + 5. + d.measure(&label, size);
        let tag = if l.beat == 0. {
            change(sections, i)
        } else {
            String::new()
        };
        if i > 0 && l.beat == 0. {
            // Flagged line, still visible where its label has no room.
            d.rect(x, y, 1., RULER - 1., 0., TEXT);
            d.rect(x, y, 4., 3., 0., TEXT);
        }
        if x + 5. < clear || end + 2. > limit {
            return;
        }
        d.text(x + 5., y + 9., size, &label, c);
        clear = end + 4.;
        if !tag.is_empty() {
            let w = d.measure(&tag, 10.) + 10.;
            if end + 6. + w + 3. <= limit {
                d.bezel(end + 6., y + 2., w, 15., 3., FAINT, WELL);
                d.text(end + 11., y + 9.5, 10., &tag, TEXT);
                clear = end + 6. + w + 4.;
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
        d.text(x + 5., y + 27., 10., &label, DIM);
    });
    d.restore();
}
fn overview(d: &mut Draw<'_>, v: &View<'_>, axis: &Axis, x: f32, y: f32, first: usize) {
    d.rect(x, y, HEAD + axis.w, SCROLL, 0., BASE);
    d.text(x + 12., y + 8., 10., "Overview", DIM);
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
    d.shade(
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
        let name = fit_bold(d, &t.lane.name, 12., HEAD - 78.);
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
        11.,
        &db(t.lane.volume),
        if heat(v, vol) > 0. { TEXT } else { MID },
    );
    d.hit(vol, x + 10., b - 12., 78., 24.);
    pan(d, v, i, x + 96., b, 40., c);
    d.right(x + HEAD - 8., b, 10., &pan_text(t.lane.pan), MID);
}

/// Notes of one lane, summarised once per frame and shared by all its clips.
struct Score<'a> {
    notes: Cow<'a, [Note]>,
    /// Notes too long for the short look-back each clip uses.
    long: Vec<usize>,
    low: u8,
    high: u8,
    /// Source frames per tick.
    scale: f64,
    swing: f64,
    kind: Instrument,
}
/// Longest note a clip finds by looking back from its first visible tick.
const REACH: u32 = BAR * 4;

fn score(t: &Track) -> Option<Score<'_>> {
    let kind = instrument(t)?;
    if t.lane.has_appended_audio || t.media.frames == 0 {
        return None;
    }
    let (notes, scale) = match &t.lane.sequence {
        Some(s) => (
            Cow::Borrowed(s.notes.as_slice()),
            s.frames() as f64 / s.ticks().max(1) as f64,
        ),
        None => {
            let mut notes: Vec<Note> = t
                .lane
                .notes
                .iter()
                .map(|&(step, key, velocity)| Note {
                    expression: Default::default(),
                    tick: step as u32 * STEP,
                    key,
                    len: STEP,
                    velocity,
                })
                .collect();
            notes.sort_unstable();
            (Cow::Owned(notes), t.media.frames as f64 / BAR as f64)
        }
    };
    let (mut low, mut high, mut long) = (127, 0, vec![]);
    for (i, n) in notes.iter().enumerate() {
        (low, high) = (low.min(n.key), high.max(n.key));
        if n.len > REACH {
            long.push(i);
        }
    }
    Some(Score {
        notes,
        long,
        low: low.min(high),
        high,
        scale,
        swing: t.lane.swing as f64 / 100.,
        kind,
    })
}
impl Score<'_> {
    /// Source frame of a tick, delayed by swing exactly as it is rendered.
    fn frame(&self, tick: u32) -> f64 {
        let (pair, half) = (STEP * 2, STEP as f64);
        let p = (tick % pair) as f64;
        let warped = if p < half {
            p * (1. + self.swing)
        } else {
            half * (1. + self.swing) + (p - half) * (1. - self.swing)
        };
        ((tick - tick % pair) as f64 + warped) * self.scale
    }
    /// At most about `budget` notes from each group that may sound between two
    /// source frames. Dense passages are thinned by a pick that stays put while
    /// scrolling.
    fn visible(&self, from: f64, to: f64, budget: usize) -> Vec<Note> {
        let first = ((from / self.scale).max(0.) as u32).saturating_sub(STEP + REACH);
        let last = (to / self.scale).max(0.) as u32 + STEP;
        let a = self.notes.partition_point(|n| n.tick < first);
        let b = a + self.notes[a..].partition_point(|n| n.tick < last);
        let mut out = vec![];
        let mut pick = |a: usize, b: usize, get: &dyn Fn(usize) -> Note| {
            let stride = (b - a).div_ceil(budget.max(1)).next_power_of_two();
            for block in a / stride..b.div_ceil(stride) {
                let i = block * stride + block * 7919 % stride;
                if (a..b).contains(&i) {
                    out.push(get(i));
                }
            }
        };
        pick(0, self.long.len(), &|i| self.notes[self.long[i]]);
        pick(a, b, &|i| self.notes[i]);
        out
    }
}

#[allow(clippy::too_many_arguments)]
fn clip(
    d: &mut Draw<'_>,
    v: &View<'_>,
    axis: &Axis,
    (i, k): (usize, usize),
    t: &Track,
    c: &Clip,
    score: Option<&Score<'_>>,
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
    // Even border on every side, one step heavier when selected.
    let (ux, uy) = d.unit();
    let edge = if on { 2. } else { 1. };
    let ((sl, sy, w, sh), (bx, by)) = (d.snap(sl, y, w, h), (ux * edge, uy * edge));
    if w > 2. * bx {
        d.rect(sl + bx, sy + by, w - 2. * bx, sh - 2. * by, rad - 1., body);
    }
    let bar = 15f32.min(h * 0.32);
    let cap = mix(hue, 0xFFFFFF, if on { 0.18 } else { hot * 0.12 });
    if w > 2. * bx {
        d.rect(sl + bx, sy + by, w - 2. * bx, bar, 1., cap);
    }
    let (wy, wh) = (y + bar + 3., h - bar - 6.);
    d.clip(vl, y, vr - vl, h);
    let midi = score.is_some();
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
    if let Some(score) = score {
        let span = (score.high - score.low).max(11) as f32;
        let nh = (wh / (span + 1.)).clamp(2., 6.);
        let at = |f: f64| axis.at(c.start as f64 + f - c.offset as f64);
        let source = |x: f32| axis.frame(x) - c.start as f64 + c.offset as f64;
        let (first, last) = (source(vl), source(vr));
        let budget = ((vr - vl) * 1.5) as usize + 16;
        for n in score.visible(first, last, budget) {
            let attack = score.frame(n.tick);
            let from = attack.max(first).max(c.offset as f64);
            let to = score
                .frame(n.tick + n.len)
                .min(last)
                .min((c.offset + c.len) as f64);
            let struck = attack >= from;
            if to <= from || (score.kind == Instrument::Drums && !struck) {
                continue;
            }
            let (x, nw) = (at(from), (at(to) - at(from) - 1.).max(1.));
            let ny = wy + (wh - nh) * (1. - (n.key - score.low) as f32 / span);
            let ink = mix(hue, 0xFFFFFF, 0.1 + n.velocity as f32 / 127. * 0.45);
            match score.kind {
                // Drums are struck, so only the attack carries meaning.
                Instrument::Drums => d.rect(x, ny, nw.min(3.), nh, 0., ink),
                Instrument::Synth => d.rect(x, ny, nw, nh, 1., ink),
                // Sampler notes show a bright trigger and a softer body.
                Instrument::Sampler => {
                    d.rect(x, ny, nw, nh, 1., mix(body, ink, 0.7));
                    if struck {
                        d.rect(x, ny, nw.min(2.), nh, 0., mix(ink, 0xFFFFFF, 0.5));
                    }
                }
            }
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
        let size = if bar >= 14. { 11. } else { 10. };
        let tag = match score.map(|s| s.kind) {
            Some(Instrument::Drums) => "Drums",
            Some(Instrument::Sampler) => "Sampler",
            Some(Instrument::Synth) => "Synth",
            None => "",
        };
        let name = fit(d, &name, size, max);
        d.text(vl + 8., y + 1. + bar / 2., size, &name, ink_on(cap));
        if !tag.is_empty() && d.measure(&name, size) + d.measure(tag, 10.) + 16. < max {
            d.right(vr - 8., y + 1. + bar / 2., 10., tag, ink_on(cap));
        }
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
            d.rect(x0 + grip / 2. - ux / 2., y + h / 2. - 6., 1., 12., 0., INK);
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
    // One sample per physical column, and a silent line of whole pixels.
    let step = 1. / d.sx;
    let from = (l * d.sx).floor();
    let n = (r * d.sx - from).ceil() as usize;
    let thin = d.unit().1 / 2.;
    let mid = d.py(y + h / 2. - thin) + thin;
    let mut top = Vec::with_capacity(n * 2 + 2);
    let mut core = Vec::with_capacity(n * 2 + 2);
    for i in 0..=n {
        let x = ((from + i as f32) * step).clamp(l, r);
        let p = if bin > step {
            // Zoomed past the peak resolution: join bin centres.
            let f = (src(x) / PEAK as f64 - 0.5).max(0.);
            let a = (f as usize).min(peaks.len() - 1);
            let b = (a + 1).min(peaks.len() - 1);
            peaks[a] + (peaks[b] - peaks[a]) * f.fract() as f32
        } else {
            let a = ((src(x) / PEAK as f64) as usize).min(peaks.len() - 1);
            let b = ((src(x + step) / PEAK as f64) as usize).clamp(a + 1, peaks.len().max(a + 1));
            peaks[a..b].iter().copied().fold(0., f32::max)
        };
        // Soft curve keeps quiet material readable.
        let p = (p * fade(c, src(x))).clamp(0., 1.).powf(0.6);
        let a = (p * h / 2.).max(thin);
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
    d.shade(0., y, SIDE, h, 0x1F1F23, 0x161618);
    d.rect(SIDE, y, 1., h, 0., INK);
    let Some((i, t)) = current(v) else {
        d.rect(0., y, SIDE, 3., 0., EDGE);
        d.bold(12., y + 21., 13., "No track selected", TEXT);
        for (n, line) in ["Volume, pan and clip", "details appear here."]
            .iter()
            .enumerate()
        {
            d.text(12., y + 42. + n as f32 * 16., 11., line, MID);
        }
        return;
    };
    let c = color(i);
    d.rect(0., y, SIDE, 3., 0., c);
    let name = fit_bold(d, &t.lane.name, 13., SIDE - 24.);
    d.bold(12., y + 21., 13., &name, TEXT);
    let mut kind = match instrument(t) {
        None => format!("Track {}, audio", i + 1),
        Some(Instrument::Drums) => format!("Track {}, drum kit", i + 1),
        Some(Instrument::Sampler) => format!("Track {}, sampler", i + 1),
        Some(Instrument::Synth) => {
            let voice = format!("{:?}", t.lane.voice).to_lowercase();
            format!("Track {}, {voice} synth", i + 1)
        }
    };
    if let Some(s) = &t.lane.sequence {
        kind += &format!(", {} bar{}", s.bars, if s.bars == 1 { "" } else { "s" });
    }
    let kind = fit(d, &kind, 11., SIDE - 24.);
    d.text(12., y + 38., 11., &kind, MID);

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
    meter(d, 148., cy - 40., 10., 96., peak(v, i), c);
    d.center(153., cy + 66., 10., "Peak", DIM);

    let py = y + 200.;
    d.text(12., py, 11., "Pan", MID);
    pan(d, v, i, 44., py, 92., c);
    d.right(SIDE - 10., py, 11., &pan_text(t.lane.pan), TEXT);
    latch(d, v, Action::Mute(i), 12., py + 18., 77., 24.);
    latch(d, v, Action::Solo(i), 95., py + 18., 77., 24.);

    let mut at = py + 54.;
    let section = |d: &mut Draw<'_>, at: f32, label: &str, note: &str| {
        let (y, uy) = (d.py(at), d.unit().1);
        d.rect(0., y, SIDE, uy, 0., INK);
        d.rect(0., y + uy, SIDE, uy, 0., RULE);
        d.bold(12., at + 14., 11., label, TEXT);
        d.right(SIDE - 10., at + 14., 11., note, DIM);
    };
    // A tall dock can leave too little height for clip details.
    let fits = at + 76. <= y + h;
    if let Some(k) = t.lane.clips.get(v.clip).filter(|_| fits) {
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
            d.text(12., ry, 11., label, MID);
            d.right(SIDE - 10., ry, 11., value, TEXT);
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
                11.,
                fx_name(dev.fx),
                if dev.enabled { TEXT } else { DIM },
            );
            d.right(
                SIDE - 18.,
                ry + 10.,
                11.,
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
    d.shade(0., y, w, 30., 0x222226, 0x1A1A1D);
    d.rect(0., y, w, 1., 0., 0x3A3A3F);
    d.rect(0., y + 30., w, 1., 0., INK);
    let end = tabs(d, v, w, y);
    if let Some((i, t)) = current(v).filter(|_| v.tab != Tab::Mixer && w - end > 88.) {
        let mut label = t.lane.name.clone();
        let count = t.lane.chain.len();
        if v.tab == Tab::Devices && count > 3 {
            label = format!("3 of {count} devices, {label}");
        }
        let name = fit(d, &label, 11., (w - end - 48.).min(320.));
        let x = w - 14. - d.measure(&name, 11.);
        d.text(x, y + 16., 11., &name, TEXT);
        d.rect(x - 14., y + 12., 8., 8., 2., color(i));
    }
    let (y, h) = (y + 31., h - 31.);
    match v.tab {
        Tab::Devices => devices(d, v, w, y, h),
        Tab::Mixer => mixer(d, v, w, y, h),
        Tab::Notes => notes(d, v, w, y, h),
        Tab::Tools(page) => tools(d, v, page, w, y, h),
    }
}
/// Panel tabs, each with its shortcut. Returns the right edge.
fn tabs(d: &mut Draw<'_>, v: &View<'_>, w: f32, y: f32) -> f32 {
    let mut all = vec![
        (Tab::Devices, "1".to_string(), "Devices"),
        (Tab::Mixer, "2".into(), "Mixer"),
        (Tab::Notes, "3".into(), "Notes"),
    ];
    for (i, page) in v.pages.iter().enumerate() {
        all.push((Tab::Tools(i), format!("F{}", i + 1), page));
    }
    // Key, gap and label.
    let widths: Vec<f32> = all
        .iter()
        .map(|(_, k, l)| d.measure(k, 9.) + 6. + d.measure(l, 11.))
        .collect();
    let count = all.len() as f32;
    let gaps = count * 3. + 14.;
    // Leave room for the track name. Padding gives way first, then labels.
    let room = w - 12. - 140. - gaps;
    let sum = widths.iter().sum::<f32>();
    let pad = ((room - sum) / count).clamp(8., 24.);
    let scale = (room / (sum + pad * count)).min(1.);
    let mut x = 12.;
    for (n, ((tab, key, label), natural)) in all.iter().zip(widths).enumerate() {
        if n == 3 {
            d.rect(x + 5., y + 9., 1., 14., 0., EDGE);
            x += 14.;
        }
        let (tab, tw) = (*tab, (natural + pad) * scale);
        let (on, hot) = (v.tab == tab, heat(v, Action::Tab(tab)));
        if on {
            let ((x, y, w, h), (ux, uy)) = (d.snap(x, y + 4., tw, 28.), d.unit());
            d.rect(x, y, w, h, 4., EDGE);
            d.rect(x + ux, y + uy, w - 2. * ux, h - uy, 3., BASE);
            d.rect(x + ux, y, w - 2. * ux, 2., 1., RED);
        } else if hot > 0. {
            d.rect(x, y + 5., tw, 23., 4., 0x2E2E33);
        }
        let kw = d.measure(key, 9.) + 6.;
        let label = fit(d, label, 11., tw - kw - 7.);
        let at = x + (tw - kw - d.measure(&label, 11.)) / 2.;
        let lit = on || hot > 0.;
        d.text(at, y + 17., 9., key, if lit { MID } else { DIM });
        d.text(at + kw, y + 17., 11., &label, if lit { TEXT } else { MID });
        d.hit(Action::Tab(tab), x, y + 2., tw, 28.);
        x += tw + 3.;
    }
    x
}
/// Titled group panel shared by tool pages and the shortcut list.
fn card(d: &mut Draw<'_>, x: f32, y: f32, w: f32, h: f32, title: &str) {
    d.bezel(x, y, w, h, 5., EDGE, PANEL);
    let title = fit_bold(d, title, 11., w - 20.);
    d.bold(x + 10., y + 13., 11., &title, TEXT);
}
fn tools(d: &mut Draw<'_>, v: &View<'_>, page: usize, w: f32, y: f32, h: f32) {
    match page {
        LAUNCHER => return launcher::draw(d, v, w, y, h),
        CURVE => return curve::draw(d, v, w, y, h),
        _ => {}
    }
    if v.tools.is_empty() {
        if page == HELP {
            shortcuts(d, w, y, h);
            return;
        }
        let name = v.pages.get(page).copied().unwrap_or("This page");
        let body = if v.session.tracks.is_empty() {
            START
        } else {
            "Select another track or clip to change what this page offers."
        };
        empty(d, w, y, h, &format!("{name} has no controls here"), body);
        return;
    }
    // Consecutive tools with one heading share a card, keeping their indices.
    let mut groups: Vec<Vec<(usize, &Tool)>> = vec![];
    for (i, tool) in v.tools.iter().enumerate() {
        match groups.last_mut() {
            Some(g) if g[0].1.group == tool.group => g.push((i, tool)),
            _ => groups.push(vec![(i, tool)]),
        }
    }
    let n = groups.len() as f32;
    let cw = ((w - 24. - 10. * (n - 1.)) / n).min(360.);
    let (y, h) = (y + 8., h - 16.);
    let rows = groups.iter().map(Vec::len).max().unwrap_or(4).max(4) as f32;
    let row = ((h - 32.) / rows).min(48.);
    let h = rows * row + 32.;
    for (g, group) in groups.iter().enumerate() {
        let x = 12. + g as f32 * (cw + 10.);
        card(d, x, y, cw, h, group[0].1.group);
        for (r, (i, t)) in group.iter().enumerate() {
            let ry = y + 26. + r as f32 * row;
            tool(d, v, *i, t, x + 8., ry, cw - 16., row - 5.);
        }
    }
}
#[allow(clippy::too_many_arguments)]
fn tool(d: &mut Draw<'_>, v: &View<'_>, i: usize, t: &Tool, x: f32, y: f32, w: f32, h: f32) {
    let a = Action::Tool(i);
    if v.focus == Some(i) {
        // Ring sits outside the key, clear of its own border.
        d.rect(x - 3., y - 2., w + 6., h + 5., 5., TEXT);
        d.rect(x - 1., y - 0.5, w + 2., h + 2., 4., INK);
    }
    key(d, x, y, w, h, t.active, 0x4A1F1B, heat(v, a));
    if t.active {
        // Shape as well as colour marks an active control.
        d.rect(x + 4., y + 6., 3., h - 11., 1., HOT);
    }
    let (left, inner, cy) = (x + 13., w - 23., y + h / 2.);
    // Short labels lend the value their spare room.
    let share = (inner - d.measure(&t.label, 11.) - 10.).max(inner * 0.45);
    let value = fit(d, &t.value, 11., share);
    let used = d.measure(&value, 11.);
    let room = inner - if used > 0. { used + 10. } else { 0. };
    let label = fit(d, &t.label, 11., room);
    d.text(left, cy, 11., &label, TEXT);
    d.right(
        left + inner,
        cy,
        11.,
        &value,
        if t.active { HOT } else { MID },
    );
    d.hit(a, x, y, w, h);
}
fn shortcuts(d: &mut Draw<'_>, w: f32, y: f32, h: f32) {
    let groups: [(&str, &[(&str, &str)]); 4] = [
        (
            "Transport",
            &[
                ("Space", "Play or pause"),
                ("Home", "Stop and rewind"),
                ("R", "Record"),
                ("L", "Loop"),
            ],
        ),
        (
            "Edit",
            &[
                ("S", "Split at playhead"),
                ("Ctrl+D", "Duplicate clip"),
                ("Delete", "Delete clip"),
                ("G", "Snap to grid"),
                ("Ctrl+Z", "Undo"),
                ("Ctrl+Shift+Z", "Redo"),
            ],
        ),
        (
            "View",
            &[
                ("+ / -", "Zoom"),
                ("F", "Fit arrangement"),
                ("1 to 3", "Main panels"),
                ("3", "Notes grid"),
                ("F4", "MIDI tools"),
                ("F1 to F12", "Tool pages"),
            ],
        ),
        (
            "Files",
            &[
                ("Ctrl+I", "Import audio"),
                ("Ctrl+S", "Save a copy"),
                ("Ctrl+E", "Export audio"),
            ],
        ),
    ];
    let cw = ((w - 54.) / 4.).min(360.);
    let (y, h) = (y + 8., h - 16.);
    let row = ((h - 32.) / 6.).min(26.);
    let h = 6. * row + 32.;
    for (g, (title, rows)) in groups.iter().enumerate() {
        let x = 12. + g as f32 * (cw + 10.);
        card(d, x, y, cw, h, title);
        for (r, (keys, label)) in rows.iter().enumerate() {
            let cy = y + 26. + (r as f32 + 0.5) * row;
            d.text(x + 10., cy, 11., keys, TEXT);
            d.text(x + 98., cy, 11., label, MID);
        }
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
    let Some((_, t)) = current(v) else {
        empty(d, w, y, h, "No track to shape yet", START);
        return;
    };
    let chain = &t.lane.chain;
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
}
#[allow(clippy::too_many_arguments)]
fn device(d: &mut Draw<'_>, v: &View<'_>, k: usize, dev: &Device, x: f32, y: f32, w: f32, h: f32) {
    let ((sx, sy, sw, sh), (ux, uy)) = (d.snap(x, y, w, h), d.unit());
    let (ix, iw) = (sx + ux, sw - 2. * ux);
    d.rect(sx, sy + uy, sw, sh + uy, 6., INK);
    d.bezel(x, y, w, h, 6., 0x47474D, 0x1B1B1E);
    d.rect(ix, sy + uy, iw, 12., 5., 0x27272B);
    d.shade(ix, sy + 6., iw, sh - 12., 0x27272B, 0x1B1B1E);
    let ry = d.py(y + 29.);
    d.rect(ix, ry, iw, uy, 0., 0x111113);
    d.rect(ix, ry + uy, iw, uy, 0., 0x333338);
    let a = Action::ToggleFx(k);
    key(d, x + 9., y + 6., 46., 18., false, RED, heat(v, a));
    lamp(d, x + 20., y + 15., dev.enabled);
    d.text(
        x + 30.,
        y + 15.,
        10.,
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
    d.right(x + w - 12., y + 15., 11., kind, DIM);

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
    let ((x, y, w, h), uy) = (d.snap(x, y, w, h), d.unit().1);
    d.rect(x, y + uy, w, h, 4., 0x3E3E43);
    d.bezel(x, y, w, h, 4., INK, WELL);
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
        let yy = d.py(dy(g as f64));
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
        d.right(l - 5., yy + 0.5, 9., &label, DIM);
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
        let xx = d.px(fx(f));
        d.rect(xx, t, 1., b - t, 0., 0x232327);
        d.center(xx, b + 9., 9., label, DIM);
    }
    let cx = fx(dev.amount.clamp(20., 20000.));
    let left = cx - d.unit().0 / 2.;
    let mut yy = t;
    while yy < b {
        d.rect(left, yy, 1., 2., 0., mix(WELL, accent, 0.65));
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
        d.rect(l + (r - l) * k, t, 1., b - t, 0., c);
        d.rect(l, t + (b - t) * k, r - l, 1., 0., c);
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
    d.center(cx, b + 9., 10., "Input to output", DIM);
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
        let xx = d.px(at(k as f32));
        d.rect(xx, t, 1., b - t, 0., 0x26262A);
        if beats < 5. || k % 2 == 0 {
            d.center(xx, b + 9., 10., &k.to_string(), DIM);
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
        let x = d.px(x);
        d.rect(x - 3., b - g, 6., g, 1., mix(WELL, accent, 0.4));
        d.rect(x - 1., b - g, 2., g, 1., accent);
        d.circle(x, b - g, 2.8, mix(accent, 0xFFFFFF, 0.3));
    }
}

fn mixer(d: &mut Draw<'_>, v: &View<'_>, w: f32, y: f32, h: f32) {
    let first = v.first.min(v.session.tracks.len().saturating_sub(1));
    let sw = ((w - 24. - 6. * 6. - 10.) / 7.).min(210.);
    if v.session.tracks.is_empty() {
        empty(d, w - sw - 24., y, h, "No channels to mix yet", START);
    }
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
        meter(d, x + 75., fy - 4., 9., fh + 8., peak(v, r), c);
        let rx = x + 98.;
        let rw = sw - 108.;
        let value = pan_text(t.lane.pan);
        // The value wins when a narrow strip cannot hold both.
        if d.measure("Pan", 10.) + d.measure(&value, 10.) + 4. <= rw {
            d.text(rx, y + 42., 10., "Pan", DIM);
        }
        d.right(rx + rw, y + 42., 10., &value, TEXT);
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
    let ((x, y, w, h), (ux, uy)) = (d.snap(x, y, w, h), d.unit());
    let (ix, iw) = (x + ux, w - 2. * ux);
    d.rect(x, y + uy, w, h + uy, 5., INK);
    let top = if on { mix(0x27272B, c, 0.12) } else { 0x242428 };
    d.bezel(x, y, w, h, 5., if on { c } else { 0x3E3E43 }, 0x18181B);
    d.rect(ix, y + uy, iw, 12., 4., top);
    d.shade(ix, y + 6., iw, h - 12., top, 0x18181B);
    d.rect(x + 4., y, w - 8., 3., 1., c);
    d.rect(ix, y + 27., iw, 1., 0., 0x111113);
}
fn readout(d: &mut Draw<'_>, x: f32, y: f32, w: f32, label: &str, value: &str) {
    d.text(x, y, 10., label, DIM);
    d.bezel(x, y + 9., w, 20., 3., RULE, WELL);
    let size = [11., 10.]
        .into_iter()
        .find(|&s| d.measure(value, s) <= w - 6.)
        .unwrap_or(9.);
    d.center(x + w / 2., y + 19., size, value, TEXT);
}

fn notes(d: &mut Draw<'_>, v: &View<'_>, w: f32, y: f32, h: f32) {
    let Some((i, t)) = current(v) else {
        empty(d, w, y, h, "No notes to edit yet", START);
        return;
    };
    let lane = &t.lane;
    let seq = lane.sequence.as_ref();
    let Some(kind) = instrument(t) else {
        let body = "Select a synth, drum or sampler track, or press F4 for MIDI tools.";
        empty(d, w, y, h, "This track plays audio", body);
        return;
    };
    // Same preconditions the session enforces before rendering notes again.
    let long = seq.is_none() && t.media.frames > RATE as u64 * 8;
    if lane.has_appended_audio || lane.effect_print.is_some() || long {
        let body = "Select a track without added or printed audio, or press F4 for MIDI tools.";
        empty(d, w, y, h, "These notes are printed to audio", body);
        return;
    }
    let (bar, low) = v.midi_window;
    let count = seq.map_or(1, |s| s.bars.max(1));
    let (bar, low) = (bar.min(count - 1), low.min(116));
    let shown = low..low + 12;
    let drums = kind == Instrument::Drums;
    let root = seq
        .filter(|_| kind == Instrument::Sampler)
        .and_then(|s| s.sample)
        .map(|s| s.root);

    // The bar's notes, then flags for keys held across either edge of it.
    let mut cells: Vec<(f32, f32, u8, u8)> = match seq {
        Some(s) => s.cells(bar).collect(),
        None => lane
            .notes
            .iter()
            .map(|n| (n.0 as f32, 1., n.1, n.2))
            .collect(),
    };
    let total = seq.map_or(lane.notes.len(), |s| s.notes.len());
    let inside = cells.len();
    cells.retain(|n| shown.contains(&n.2));
    let outside = inside - cells.len();
    let (mut before, mut after) = ([false; 12], [false; 12]);
    if let Some(s) = seq {
        let (from, to) = (bar * BAR, (bar + 1) * BAR);
        for n in s.notes.iter().filter(|n| shown.contains(&n.key)) {
            let (k, end) = ((n.key - low) as usize, n.tick + n.len);
            before[k] |= n.tick < from && end > from;
            after[k] |= n.tick < to && end > to;
        }
    }

    // Playhead as (bar, step), whether or not the transport is running.
    let frames = seq.map_or(t.media.frames, |s| s.frames()).max(1);
    let playhead = lane
        .clips
        .iter()
        .find(|k| k.start <= v.cursor && v.cursor < k.end())
        .map(|k| {
            let pos = (k.offset + v.cursor - k.start) as f64 / frames as f64;
            let pos = (pos * count as f64 * 16.).min(count as f64 * 16. - 0.001);
            let s = pos as u32;
            // Swing delays every odd step.
            let late = s % 2 == 1 && pos.fract() < lane.swing as f64 / 100.;
            let s = if late { s - 1 } else { s };
            (s / 16, (s % 16) as u8)
        });
    let now = playhead
        .filter(|p| v.playing && p.0 == bar)
        .map(|(_, step)| step);

    let c = color(i);
    let side = 150.;
    let (gx, gy) = (12. + 46., y + 22.);
    let gw = w - gx - side - 24.;
    let (cw, rh) = (gw / 16., (h - 30.) / 12.);
    let (ux, uy) = d.unit();
    d.rect(11., gy - 1., gx - 11. + gw + 1., rh * 12. + 2., 0., INK);
    d.text(12., y + 12., 10., &format!("Bar {}", bar + 1), TEXT);
    for s in 0..16u8 {
        let x = gx + s as f32 * cw;
        if now == Some(s) {
            d.rect(x, y + 4., cw - 1., 15., 3., mix(WELL, c, 0.5));
        }
        let strong = s % 4 == 0;
        d.center(
            x + cw / 2.,
            y + 12.,
            10.,
            &(s + 1).to_string(),
            if strong || now == Some(s) { TEXT } else { DIM },
        );
    }
    // Cells end one hairline before the next snapped edge.
    let line = |d: &Draw<'_>, pitch: u8| {
        let ry = gy + (low + 11 - pitch) as f32 * rh;
        let top = d.py(ry);
        (ry, top, d.py(ry + rh) - uy - top)
    };
    for pitch in shown.clone().rev() {
        let (ry, top, ch) = line(d, pitch);
        let mid = ry + (rh - 1.) / 2.;
        let sharp = NAMES[pitch as usize % 12].contains('#');
        if drums {
            // Pads rather than piano keys.
            d.rect(12., top, 45., ch, 2., 0x2E2E33);
            d.rect(12., top, 3., ch, 1., c);
            let label = drum_name(pitch).map_or_else(|| key_name(pitch), String::from);
            let ink = if drum_name(pitch).is_some() {
                TEXT
            } else {
                DIM
            };
            let label = fit(d, &label, 10., 38.);
            d.right(54., mid, 10., &label, ink);
        } else {
            let at_root = root == Some(pitch);
            let face = match (at_root, sharp) {
                (true, _) => c,
                (_, true) => 0x1C1C1F,
                _ => 0xD6D6D3,
            };
            d.rect(12., top, 45., ch, 2., face);
            if sharp && !at_root {
                d.rect(12., top, 30., ch, 2., 0x37373C);
            }
            d.right(
                if sharp { 38. } else { 52. },
                mid,
                10.,
                &key_name(pitch),
                match (at_root, sharp) {
                    (true, _) => ink_on(c),
                    (_, true) => MID,
                    _ => 0x1A1A1D,
                },
            );
        }
        for s in 0..16u8 {
            let a = Action::Note(s, pitch);
            let x = gx + s as f32 * cw;
            let mut base = if sharp && !drums { 0x141416 } else { 0x1D1D20 };
            if s / 4 % 2 == 1 {
                base = mix(base, 0xFFFFFF, 0.035);
            }
            if root == Some(pitch) {
                base = mix(base, c, 0.1);
            }
            if now == Some(s) {
                base = mix(base, c, 0.16);
            }
            let left = d.px(x);
            let gap = if s % 4 == 3 { 2. * ux } else { ux };
            let ww = d.px(x + cw) - gap - left;
            d.rect(left, top, ww, ch, 1., mix(base, c, heat(v, a) * 0.4));
            d.hit(a, x, ry, cw, rh);
        }
    }
    // Notes sit over the grid at their real position and length.
    for &(start, len, pitch, velocity) in &cells {
        let (_, top, ch) = line(d, pitch);
        let end = start + len;
        let left = d.px(gx + start * cw);
        let ww = (d.px(gx + end * cw) - ux - left).max(3. * ux);
        let hot = (start as u8..end.ceil() as u8)
            .map(|s| heat(v, Action::Note(s, pitch)))
            .fold(0., f32::max);
        let vel = velocity as f32 / 127.;
        let ink = mix(mix(WELL, c, 0.55), c, vel);
        let face = mix(ink, 0xFFFFFF, hot * 0.3);
        let rad = if drums { 1. } else { 3f32.min(ww / 2.) };
        d.rect(left, top, ww, ch, rad, mix(ink, 0xFFFFFF, 0.35));
        d.rect(
            left + ux,
            top + uy,
            ww - 2. * ux,
            ch - 2. * uy,
            (rad - 1.).max(0.),
            face,
        );
        if drums {
            // The strike matters; length does not change a drum's sound.
            d.rect(left, top, 3f32.min(ww), ch, 0., mix(ink, 0xFFFFFF, 0.7));
        }
        // One scale for every length, so velocities compare at a glance.
        let mark = ((cw - 10.) * vel).min(ww - 10.);
        if mark > 0. {
            d.rect(left + 5., top + ch - 4., mark, 2., 0., ink_on(face));
        }
        let k = (pitch - low) as usize;
        let (held, runs) = (start == 0. && before[k], end >= 16. && after[k]);
        if ww > 40. && ch >= 14. {
            let x = left + if held { 13. } else { 6. };
            d.text(
                x,
                top + ch / 2. - 1.5,
                9.,
                &velocity.to_string(),
                ink_on(face),
            );
        }
        // Arrows mark notes held from the last bar or into the next.
        let cy = top + ch / 2.;
        let mut arrow = |x: f32, dir: f32| {
            let pts = [(x, cy - 3.5), (x + dir * 5., cy), (x, cy + 3.5)];
            d.poly(&pts, ink_on(face));
        };
        if held && ww > 14. {
            arrow(left + 8., -1.);
        }
        if runs && ww > 14. {
            arrow(left + ww - 8., 1.);
        }
    }

    let sx = gx + gw + 18.;
    let sw = w - 14. - sx;
    let title = if seq.is_some() {
        "Sequence"
    } else {
        "Step pattern"
    };
    d.bold(sx, y + 12., 12., title, TEXT);
    let mut rows = vec![(
        "Plays",
        match kind {
            Instrument::Synth => format!("{:?} synth", lane.voice),
            Instrument::Drums => "Drum kit".into(),
            Instrument::Sampler => "Sampler".into(),
        },
    )];
    if count > 1 {
        rows.push(("Bar", format!("{} of {count}", bar + 1)));
        let at = playhead.map_or("Outside".into(), |p| format!("Bar {}", p.0 + 1));
        rows.push(("Playhead", at));
        rows.push(("Notes", format!("{inside} of {total}")));
    } else {
        rows.push(("Notes", total.to_string()));
    }
    if outside > 0 {
        rows.push(("Out of view", outside.to_string()));
    }
    if let Some(root) = root {
        rows.push(("Root key", key_name(root)));
    }
    rows.push(("Swing", format!("{} %", lane.swing)));
    rows.push((
        "Range",
        format!("{} to {}", key_name(low), key_name(low + 11)),
    ));
    // The way to the MIDI tools always stays; a short dock drops late rows.
    let foot = y + h - 32.;
    let step = ((foot - y - 24.) / rows.len() as f32).clamp(17., 22.);
    let mut ry = y + 24. + step / 2.;
    for (label, value) in &rows {
        if ry + step / 2. > foot {
            break;
        }
        let value = fit(d, value, 11., sw - d.measure(label, 11.) - 8.);
        d.text(sx, ry, 11., label, MID);
        d.right(w - 14., ry, 11., &value, TEXT);
        d.rect(sx, ry + step / 2., sw, 1., 0., RULE);
        ry += step;
    }
    if ry + 8. < foot {
        d.text(sx, foot - 8., 11., "Click a step to toggle", MID);
    }
    let a = Action::Tab(Tab::Tools(MIDI));
    key(d, sx, foot + 4., sw, 22., false, c, heat(v, a));
    d.center(sx + sw / 2., foot + 15., 11., "F4  MIDI tools", TEXT);
    d.hit(a, sx, foot + 4., sw, 22.);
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
        Action::Record => "Start or stop recording (R)",
        Action::Resize => "Drag up or down to resize the panels",
        Action::Tool(_) | Action::Activate(_) => "Use this control",
        Action::Focus(_) => "Move focus",
        Action::New => "New project",
        Action::Browse => "Open files",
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
        Action::Scene(_) => "Launch this scene on every track",
        Action::Return(_) => "Return this track to the arrangement",
        Action::Bank(_) => "Choose another scene",
        Action::Curve => "Click to add a point, drag to move it, right-click to delete it",
        Action::AutoPan => "Switch between the gain and pan curves",
        Action::WriteMode => "Change how fader moves are written: read, touch, latch or write",
        Action::AutoShape => "Switch between linear and held points",
        Action::AutoClear => "Remove every point from this curve",
        _ => "Use this control",
    }
}
fn footer(d: &mut Draw<'_>, v: &View<'_>, w: f32, y: f32) {
    d.rect(0., y, w, FOOT, 0., 0x101012);
    d.rect(0., y, w, 1., 0., 0x303034);
    let cy = y + FOOT / 2. + 0.5;
    let live = v.playing || v.recording;
    d.circle(15., cy, 3., if live { RED } else { FAINT });
    let status = fit(d, v.status, 11., w * 0.45);
    d.text(26., cy, 11., &status, TEXT);
    d.right(w - 12., cy, 11., "48 kHz stereo", DIM);
    // Focus speaks up only while its page is showing.
    let page = matches!(v.tab, Tab::Tools(_));
    let focus = v.focus.filter(|_| page).map(Action::Tool);
    if let Some(a) = v.active.or(v.hover).or(focus) {
        // Spell out tool text in full, since a narrow key may shorten it.
        let text = match a {
            Action::Tool(i) => match v.tools.get(i) {
                Some(t) if t.value.is_empty() => format!("{}, {}", t.group, t.label),
                Some(t) => format!("{}, {}: {}", t.group, t.label, t.value),
                None => String::new(),
            },
            Action::Note(step, key) => {
                let drums =
                    current(v).is_some_and(|(_, t)| instrument(t) == Some(Instrument::Drums));
                let drum = drum_name(key).filter(|_| drums);
                let drum = drum.map_or(String::new(), |n| format!(" {n}"));
                format!(
                    "Bar {}, step {}, {}{drum}: add or remove",
                    v.midi_window.0 + 1,
                    step + 1,
                    key_name(key)
                )
            }
            Action::Matrix(i, s) => launcher::describe(v, i, s),
            a => hint(a).into(),
        };
        let text = fit(d, &text, 11., w * 0.55 - 150.);
        d.right(w - 112., cy, 11., &text, MID);
    }
}

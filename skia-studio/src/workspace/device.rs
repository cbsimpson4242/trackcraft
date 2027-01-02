// SPDX-License-Identifier: GPL-3.0-or-later
//! The device page and the row of devices. Every graph is drawn from
//! `sound::picture`, which works it out from the parameters in use, and shows
//! the live signal with it while something plays.
use super::*;

#[path = "tuning.rs"]
mod tuning;
use crate::{
    audio::sound::{
        catalog, contour, dynamics, eq,
        picture::{idle, sets, telling, Handle, Picture, RANGE},
        tools, view, Kind, Module, Routing,
    },
    studio::device::{Part, Shown, FIXED},
};

/// Second curve, second channel, and the signal before a device.
const COOL: u32 = COOL_BLUE;
const BEFORE: u32 = BEFORE_LINE;
const REFERENCE: u32 = GREEN;
const GRID: u32 = SCREEN_GRID;
const ZERO: u32 = ZERO_LINE;
/// Floor of the live spectrum behind a response.
const FLOOR: f32 = -90.;

fn put(d: &mut Draw<'_>, part: Part, x: f32, y: f32, w: f32, h: f32) {
    d.hit(Action::Device(part), x, y, w, h);
}

/// What the status line says about a part.
pub(super) fn describe(v: &View<'_>, part: Part) -> String {
    let name = |i: usize| {
        let shown = v.device.module(i);
        shown.map_or(say("this device").into(), |s| device_name(&s.module))
    };
    match part {
        Part::Plot => match v.device.shown.first().map(|s| s.module.kind) {
            Some(Kind::EqPlus) => say("Click to add a band there, and drag any point").into(),
            Some(Kind::Contour) => {
                say("Drag to draw the curve. Ctrl+arrows choose a point, up and down move it").into()
            }
            _ => say("Shows what this device does to the signal").into(),
        },
        Part::Handle(i) => {
            let shown = v.device.shown.first();
            let Some((s, h)) = shown.and_then(|s| Some((s, s.handles.get(i)?))) else {
                return String::new();
            };
            let specs = s.module.kind.specs();
            let all = [h.across, h.up, h.wide].into_iter().flatten();
            let text: Vec<_> = all
                .map(|n| told!("{name} {show}", name = specs[n].name, show = specs[n].show(s.module.params[n])))
                .collect();
            told!("{text}. Right click resets", text = text.join(", "))
        }
        Part::Open(i) => told!("Open {what}", what = name(i)),
        Part::Power(i) => told!("Turn {what} on or off", what = name(i)),
        Part::Scroll(d) if d < 0 => say("Earlier devices").into(),
        Part::Scroll(_) => say("Later devices").into(),
        Part::Row => say("Scroll the wheel for more devices").into(),
    }
}

// --------------------------------------------------------------------- page

pub(super) fn draw(d: &mut Draw<'_>, v: &View<'_>, w: f32, y: f32, h: f32) {
    let (top, high) = (y + 7., h - 14.);
    // Two columns of controls that are the same for every device.
    let side = (w * 0.24).clamp(262., 330.);
    let row = (high / 8.).min(30.);
    let key = |d: &mut Draw<'_>, i: usize, x: f32, y: f32, w: f32, h: f32| {
        if let Some(t) = v.tools.get(i) {
            tool(d, v, i, t, x, y, w, h);
        }
    };
    let column = (side - 6.) / 2.;
    for i in 0..FIXED {
        let (c, r) = (i / 8, i % 8);
        // A gap between cards of four, as on the other pages.
        let gap = if r >= 4 { 4. } else { 0. };
        let x = 12. + c as f32 * (column + 6.);
        key(
            d,
            i,
            x,
            top + r as f32 * (row - 0.5) + gap,
            column,
            row - 4.,
        );
    }
    let left = 12. + side + 12.;
    let Some(shown) = v.device.shown.first() else {
        let title = "No devices on this track yet";
        let body = "Raise Add or remove to put an equalizer here, then choose its type.";
        d.center((left + w) / 2., y + h / 2. - 9., 14., title, TEXT);
        d.center((left + w) / 2., y + h / 2. + 12., 11., body, MID);
        return;
    };

    // Parameters on the right, as many columns as they need.
    let count = v.tools.len().saturating_sub(FIXED);
    let rows = ((high / 22.) as usize).clamp(4, 12);
    let columns = count.div_ceil(rows).max(1);
    let room = w - left - 12.;
    let wide = 168f32.min((room * 0.62) / columns as f32);
    let params = columns as f32 * wide;
    let per = count.div_ceil(columns).max(1);
    let each = (high / per as f32).min(30.);
    let start = w - 12. - params;
    let m = &shown.module;
    let first = sets(m).is_some();
    for n in 0..count {
        let (c, r) = (n / per, n % per);
        let (px, py) = (start + c as f32 * wide + 6., top + r as f32 * each);
        key(d, FIXED + n, px, py, wide - 6., each - 4.);
        // What has no effect now steps back, but can still be set.
        let param = v.device.param(n, first);
        if param.is_some_and(|p| idle(m, p)) && v.focus != Some(FIXED + n) {
            d.haze(px, py, wide - 6., each - 4., 0.25);
        }
    }

    let gw = start - left - 8.;
    let mut name = title(shown);
    let track = told!("Track {number}", number = crate::lang::own(""));
    if let Some(t) = v.tools.get(3).filter(|t| !t.value.starts_with(track.trim())) {
        name = told!("{name}, {value}", name, value = t.value);
    }
    card(d, left, top, gw, high, &name);
    let tx = left + gw - 10.;
    let mut end = tx;
    if m.kind == Kind::Contour {
        end = curves::opener(d, v, tx, top + 3.) - 8.;
    }
    if let Some(text) = reduction(shown).filter(|_| v.playing) {
        d.right(tx, top + 13., 11., &text, HOT);
        end -= d.measure(&text, 11.) + 12.;
    }
    if shown.about.contains(',') {
        let late = shown.about.split_once(", ").map_or("", |x| x.1);
        let late = known(late);
        let used = d.measure_bold(&name, 11.) + 24.;
        let late = fit(d, late, 11., (end - left - used).max(0.));
        d.right(end, top + 13., 11., &late, DIM);
    }
    if !v.studio.strips().is_empty() {
        let area = (left + 8., top + 24., gw - 16., high - 31.);
        return nest::mixer(d, v, area, hue(v, v.selected));
    }
    let mut deep = high - 31.;
    if let Some((note, wrong)) = shown.note.as_ref().filter(|_| deep > 80.) {
        deep -= 20.;
        let text = fit(d, note, 11., gw - 24.);
        let c = if *wrong { HOT } else { MID };
        d.text(left + 12., top + 24. + deep + 11., 11., &text, c);
    }
    graph(d, v, shown, left + 8., top + 24., gw - 16., deep, false);
}
/// A plug-in has a name of its own.
fn device_name(m: &Module) -> String {
    match &m.hosted {
        Some(p) => p.name(),
        None => say(catalog::title(m.kind)).into(),
    }
}
fn title(s: &Shown) -> String {
    let name = device_name(&s.module);
    if s.module.on {
        name
    } else {
        told!("{name} (off)", name)
    }
}
/// Gain reduction in words, for the devices that have any.
fn reduction(s: &Shown) -> Option<String> {
    let kinds = [
        Kind::CompPlus,
        Kind::UpDown,
        Kind::Expander,
        Kind::DeEsser,
        Kind::TruePeak,
        Kind::Multiband,
        Kind::Compressor,
        Kind::Limiter,
        Kind::Gate,
    ];
    let deep = kinds.contains(&s.module.kind).then(|| {
        let bands = if s.module.kind == Kind::Multiband {
            4
        } else {
            1
        };
        let all = s.levels[..bands].iter();
        all.fold(0f32, |a, v| if v.abs() > a.abs() { *v } else { a })
    })?;
    Some(if deep.abs() < 0.05 {
        say("0.0 dB").into()
    } else {
        told!("{deep:+.1} dB", deep)
    })
}

// ------------------------------------------------------------------- graphs

/// The inner area of a graph and its scales.
#[derive(Clone, Copy)]
struct Plot {
    l: f32,
    t: f32,
    r: f32,
    b: f32,
}
impl Plot {
    fn new(x: f32, y: f32, w: f32, h: f32, labels: bool) -> Self {
        let (side, foot) = if labels { (28., 17.) } else { (7., 6.) };
        Self {
            l: x + side,
            t: y + 6.,
            r: x + w - 7.,
            b: y + h - foot,
        }
    }
    fn x(&self, t: f32) -> f32 {
        self.l + (self.r - self.l) * t
    }
    /// From zero at the bottom to one at the top.
    fn y(&self, t: f32) -> f32 {
        self.b + (self.t - self.b) * t.clamp(0., 1.)
    }
    fn hz(&self, hz: f32) -> f32 {
        self.x((hz / RANGE.0).ln() / (RANGE.1 / RANGE.0).ln())
    }
    fn curve(&self, values: &[f32], range: (f32, f32)) -> Vec<(f32, f32)> {
        let last = (values.len().max(2) - 1) as f32;
        let place = |v: f32| self.y((v - range.0) / (range.1 - range.0));
        let all = values.iter().enumerate();
        all.map(|(i, v)| (self.x(i as f32 / last), place(*v)))
            .collect()
    }
    fn fill(&self, d: &mut Draw<'_>, curve: &[(f32, f32)], base: f32, c: u32) {
        let mut all = curve.to_vec();
        all.extend([(self.r, base), (self.l, base)]);
        d.poly(&all, c);
    }
}
fn trace(d: &mut Draw<'_>, curve: &[(f32, f32)], c: u32, bold: bool) {
    // Where the curve has left the plot, nothing is drawn along its edge.
    let floor = curve.iter().fold(0f32, |a, p| a.max(p.1));
    let gone = |i: usize| {
        let at = |i: usize| curve.get(i).is_none_or(|p| p.1 >= floor - 0.01);
        floor > 0. && at(i) && at(i + 1) && (i == 0 || at(i - 1))
    };
    let level = curve.iter().all(|p| p.1 >= floor - 0.01);
    let mut i = 0;
    while i < curve.len() {
        if gone(i) && !level {
            i += 1;
            continue;
        }
        let from = i;
        while i < curve.len() && (level || !gone(i)) {
            i += 1;
        }
        let part = &curve[from..i];
        let mut line = |w: f32, c: u32| {
            let (part, w) = d.level(part.to_vec(), w);
            d.path(&part, w, c);
        };
        if bold {
            line(5., mix(WELL, c, 0.3));
        }
        line(if bold { 2. } else { 1.4 }, c);
    }
}

/// Draw one module's graph. Small ones leave out scales and handles.
#[allow(clippy::too_many_arguments)]
pub(super) fn graph(
    d: &mut Draw<'_>,
    v: &View<'_>,
    s: &Shown,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    small: bool,
) {
    if w < 40. || h < 30. {
        return;
    }
    screen(d, x, y, w, h);
    let labels = !small && w > 160. && h > 90.;
    let p = Plot::new(x, y, w, h, labels);
    let on = s.module.on;
    let accent = if on { RED } else { IDLE };
    if !small {
        put(d, Part::Plot, p.l, p.t, p.r - p.l, p.b - p.t);
    }
    d.clip(x + 1., y + 1., w - 2., h - 2.);
    match &s.picture {
        Picture::Response {
            curves,
            range,
            lines,
        } => response(d, v, s, &p, curves, *range, lines, accent, labels),
        Picture::Levels { curve, low } => levels(d, v, s, &p, curve, *low, accent, labels),
        Picture::Shape { curve, other, top } => {
            shape(d, &p, curve, other.as_deref(), *top, accent, on, labels)
        }
        Picture::Echoes { taps, span } => echoes(d, v, &p, taps, *span, accent, labels),
        Picture::Decay { curves, seconds } => {
            decay(d, &p, curves, *seconds, accent, on, labels);
        }
        Picture::Wave { curves, seconds } => waves(d, &p, curves, *seconds, accent, labels),
        Picture::Shift { from, to } => shift(d, &p, from, to, accent, labels),
        Picture::Field(f) => field(d, s, &p, f, accent),
        Picture::Offset {
            moved,
            wanted,
            room,
        } => tuning::offset(d, &p, (*moved, *wanted, *room), accent, labels),
        Picture::Pad { x, y } => pad(d, &p, (*x, *y), &s.module, accent, small),
        Picture::Parts(parts) if s.module.kind == Kind::TransientSplit => {
            tuning::hits(d, &p, parts, s, accent, small)
        }
        Picture::Parts(parts) => part_list(d, &p, parts, &s.module, accent, small),
        Picture::Bars(all) => bars(d, &p, all, accent, small),
        Picture::Live => match s.module.kind {
            Kind::Scope => scope(d, s, &p, accent, labels),
            Kind::Vector => vector(d, s, &p, accent, labels),
            Kind::Tuner => tuning::tuner(d, v, s, &p, accent, labels),
            _ => spectrum(d, s, &p, accent, labels),
        },
    }
    if v.playing {
        match s.module.kind {
            Kind::PitchFollower => tuning::follower(d, s, &p, labels),
            Kind::Ladder | Kind::FilterPair => tuning::cutoffs(d, s, &p),
            _ => {}
        }
    }
    d.restore();
    if small {
        return;
    }
    if s.module.kind == Kind::Contour {
        return tuning::points(d, v, s, &p, accent);
    }
    // The chosen point lies on top, where it can be reached.
    let chosen = |i: usize| s.module.kind == Kind::EqPlus && i == v.device.set;
    let mut order: Vec<usize> = (0..s.handles.len()).collect();
    order.sort_by_key(|i| chosen(*i));
    let places: Vec<_> = s.handles.iter().map(|h| place(d, s, &p, h)).collect();
    for (k, i) in order.iter().copied().enumerate() {
        let Some(at) = places[i] else { continue };
        // The number of one that lies below another would look out beside it.
        let over = |j: &usize| {
            let far = |(x, y): (f32, f32)| (x - at.0).hypot(y - at.1);
            (s.handles[*j].on || chosen(*j)) && places[*j].is_some_and(|q| far(q) < 15.)
        };
        let below = order[k + 1..].iter().any(over);
        handle(d, v, s, at, i, &s.handles[i], accent, below);
    }
}

fn hertz(hz: f32) -> String {
    if hz >= 1000. {
        told!("{hz}k", hz = hz / 1000.)
    } else {
        told!("{hz}", hz)
    }
}
fn frequencies(d: &mut Draw<'_>, p: &Plot, labels: bool) {
    for hz in [50., 100., 200., 500., 1000., 2000., 5000., 10000.] {
        let x = d.px(p.hz(hz));
        d.rect(x, p.t, 1., p.b - p.t, 0., GRID);
        if labels && (p.r - p.l > 330. || matches!(hz as u32, 100 | 1000 | 10000)) {
            d.center(x, p.b + 9., 9., hertz(hz), DIM);
        }
    }
}
fn decibels(d: &mut Draw<'_>, p: &Plot, range: (f32, f32), step: i32, labels: bool) {
    let mut g = (range.0 as i32).div_euclid(step) * step;
    while g as f32 <= range.1 {
        if g as f32 >= range.0 {
            let y = d.py(p.y((g as f32 - range.0) / (range.1 - range.0)));
            let c = if g == 0 { ZERO } else { GRID };
            d.rect(p.l, y, p.r - p.l, 1., 0., c);
            if labels {
                let text = if g > 0 {
                    told!("+{g}", g)
                } else {
                    g.to_string()
                };
                d.right(p.l - 5., y + 0.5, 9., &text, DIM);
            }
        }
        g += step;
    }
}

/// The spectrum of one side as an outline over the plot, highest bin of each
/// column.
fn outline(
    p: &Plot,
    s: &view::Spectrum,
    side: usize,
    peak: bool,
    value: impl Fn(f32, f32) -> f32,
) -> Vec<(f32, f32)> {
    let columns = ((p.r - p.l) / 2.).max(8.) as usize;
    let ratio = (RANGE.1 / RANGE.0).powf(0.5 / columns as f32);
    (0..=columns)
        .map(|i| {
            let hz = RANGE.0 * (RANGE.1 / RANGE.0).powf(i as f32 / columns as f32);
            let level = s.level(side, hz / ratio, hz * ratio, peak);
            (p.x(i as f32 / columns as f32), p.y(value(hz, level)))
        })
        .collect()
}
/// Height of a level in a live spectrum. Tilted, so music lies level as the ear
/// hears it.
fn level(hz: f32, db: f32) -> f32 {
    let db = db + 3. * (hz / 1000.).log2();
    (db - FLOOR) / -FLOOR
}
/// Signal before and after the device, behind its curve.
fn behind(d: &mut Draw<'_>, s: &Shown, p: &Plot, accent: u32) {
    let Some(spectrum) = &s.spectrum else { return };
    let before = outline(p, spectrum, 0, false, level);
    p.fill(d, &before, p.b, GHOST);
    d.path(&before, 1., BEFORE);
    let after = outline(p, spectrum, 1, false, level);
    d.path(&after, 1.2, mix(WELL, mix(accent, LIFT, 0.35), 0.55));
}

#[allow(clippy::too_many_arguments)]
fn response(
    d: &mut Draw<'_>,
    v: &View<'_>,
    s: &Shown,
    p: &Plot,
    curves: &[Vec<f32>],
    range: (f32, f32),
    lines: &[f32],
    accent: u32,
    labels: bool,
) {
    frequencies(d, p, labels);
    decibels(
        d,
        p,
        range,
        if range.1 - range.0 > 50. { 12 } else { 6 },
        labels,
    );
    let kind = s.module.kind;
    if v.playing || s.peaks[1] > 0. {
        behind(d, s, p, accent);
    }
    if let Some(o) = v
        .device
        .other
        .as_ref()
        .filter(|_| labels && kind == Kind::EqPlus)
    {
        let line = outline(p, &o.spectrum, 0, false, level);
        d.path(&line, 1.4, REFERENCE);
        d.right(
            p.r - 8.,
            p.t + 9.,
            9.,
            &told!("Reference: {name}", name = o.name),
            REFERENCE,
        );
    }
    let zero = p.y((0. - range.0) / (range.1 - range.0));
    let single = matches!(
        kind,
        Kind::EqPlus
            | Kind::Eq
            | Kind::DeEsser
            | Kind::Tilt
            | Kind::Emphasis
            | Kind::Contour
            | Kind::Passive
            | Kind::Mids
    );
    for (i, curve) in curves.iter().enumerate().rev() {
        if kind == Kind::Isolator && curve.iter().all(|v| *v <= range.0) {
            continue; // A band that is shut off has nothing to show.
        }
        let points = p.curve(curve, range);
        let c = match (kind, i) {
            // Bands of a split each have a colour of their own.
            (Kind::Multiband | Kind::FreqSplit | Kind::Split, i) => {
                // The other four are lighter ones of the same.
                let c = [accent, ORANGE, GREEN, COOL][i % 4];
                if i < 4 {
                    c
                } else {
                    mix(c, LIFT, 0.45)
                }
            }
            (Kind::Isolator | Kind::BandSplit | Kind::Clipper, i) => {
                [accent, COLORS[0], COOL][i % 3]
            }
            // Both drawn curves behind the one that is heard.
            (Kind::Contour, 1) => mix(WELL, COOL, 0.6),
            (Kind::Contour, 2) => mix(WELL, COLORS[0], 0.6),
            (_, 0) => accent,
            _ => COOL,
        };
        if i == 0 && s.module.on {
            let base = d.py(if single { zero } else { p.b });
            // Where the curve is level its shade ends on a whole pixel too.
            let mut all = points.clone();
            for i in 1..all.len() {
                if (points[i - 1].1 - points[i].1).abs() < 0.01 {
                    (all[i - 1].1, all[i].1) = (d.py(points[i].1), d.py(points[i].1));
                }
            }
            all.extend([(p.r, base), (p.l, base)]);
            d.glaze(&all, RED, 0.13);
        }
        let bold = i == 0 || curves.len() > 2 && kind != Kind::Contour;
        trace(d, &points, c, bold);
    }
    if matches!(kind, Kind::Multiband | Kind::Clipper) {
        bands(d, s, p, range, lines);
    }
    for (i, hz) in lines.iter().enumerate() {
        let x = d.px(p.hz(hz.clamp(RANGE.0, RANGE.1)));
        if kind == Kind::Resonator {
            // One line for each voice, as loud as it is set.
            let at = (0..6).filter(|n| s.module.params[9 + n * 2] > -59.9).nth(i);
            let level = at.map_or(0., |n| s.module.params[9 + n * 2]);
            let top = p.y((level - range.0) / (range.1 - range.0));
            d.rect(x - 1., top, 3., p.b - top, 1., mix(WELL, accent, 0.5));
            d.circle(x + 0.5, top, 3.5, accent);
        } else if kind == Kind::Vocoder {
            d.rect(
                x,
                p.b - (p.b - p.t) * 0.22,
                1.,
                (p.b - p.t) * 0.22,
                0.,
                accent,
            );
        } else {
            let mut y = p.t;
            while y < p.b {
                d.rect(x, y, 1., 3., 0., FAINT);
                y += 6.;
            }
        }
    }
}
/// Thresholds and gain reduction of each band, between its crossovers.
fn bands(d: &mut Draw<'_>, s: &Shown, p: &Plot, range: (f32, f32), lines: &[f32]) {
    for b in 0..=lines.len() {
        let from = b.checked_sub(1).map_or(RANGE.0, |i| lines[i]);
        let to = lines.get(b).copied().unwrap_or(RANGE.1);
        let (l, r) = (d.px(p.hz(from) + 5.), d.px(p.hz(to) - 5.));
        let gr = s.levels[b].clamp(-24., 0.);
        let zero = p.y((0. - range.0) / (range.1 - range.0));
        let low = p.y((gr - range.0) / (range.1 - range.0));
        d.rect(
            l,
            zero,
            r - l,
            (low - zero).max(1.),
            0.,
            mix(WELL, HOT, 0.55),
        );
        let threshold = match s.module.kind {
            Kind::Clipper => s.module.params[4 + b],
            _ => s.module.params[dynamics::FIRST + b * dynamics::STEP],
        };
        d.center(
            (l + r) / 2.,
            p.t + 7.,
            9.,
            &told!("{threshold:.0} dB", threshold),
            MID,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn levels(
    d: &mut Draw<'_>,
    v: &View<'_>,
    s: &Shown,
    p: &Plot,
    curve: &[f32],
    low: f32,
    accent: u32,
    labels: bool,
) {
    // Room for the meter that shows how far the device turns down or up.
    let p = &Plot {
        r: p.r - if labels { 26. } else { 12. },
        ..*p
    };
    let range = (low, 0.);
    decibels(d, p, range, 12, labels);
    let mut g = 0;
    while g as f32 >= low {
        let x = d.px(p.x(1. - g as f32 / low));
        d.rect(x, p.t, 1., p.b - p.t, 0., GRID);
        if labels && g % 24 == 0 {
            d.center(x, p.b + 9., 9., g.to_string(), DIM);
        }
        g -= 12;
    }
    d.line(p.l, p.b, p.r, p.t, 1., ZERO);
    let points = p.curve(curve, range);
    if s.module.on {
        p.fill(d, &points, p.b, TINT);
    }
    trace(d, &points, accent, true);
    let (mx, mw) = (d.px(p.r + 6.), if labels { 8. } else { 6. });
    d.rect(mx, p.t, mw, p.b - p.t, 1., PANEL);
    if !v.playing {
        return;
    }
    // Where the signal is on the curve at the moment.
    let level = 20. * s.peaks[0].max(1e-6).log10();
    if level > low {
        let t = 1. - level.min(0.) / low;
        let i = (t * (curve.len() - 1) as f32) as usize;
        let at = (p.x(t), p.y(1. - curve[i.min(curve.len() - 1)] / low));
        d.circle(at.0, at.1, 4.5, WELL);
        d.circle(at.0, at.1, 3.5, TEXT);
    }
    let gr = s.levels[0].clamp(-24., 24.);
    // From the middle where a device can raise the level as well.
    let both = s.module.kind == Kind::UpDown || gr > 0.;
    let middle = if both { p.y(0.5) } else { p.t };
    let share = if both { 0.5 } else { 1. };
    let far = (p.b - p.t) * share * gr.abs() / 24.;
    let top = if gr > 0. { middle - far } else { middle };
    d.rect(mx, top, mw, far.max(1.), 1., HOT);
}

#[allow(clippy::too_many_arguments)]
fn shape(
    d: &mut Draw<'_>,
    p: &Plot,
    curve: &[f32],
    other: Option<&[f32]>,
    top: f32,
    accent: u32,
    on: bool,
    labels: bool,
) {
    for i in 0..=4 {
        let t = i as f32 / 4.;
        let c = if i == 2 { ZERO } else { GRID };
        d.rect(p.x(t), p.t, 1., p.b - p.t, 0., c);
        d.rect(p.l, p.y(t), p.r - p.l, 1., 0., c);
    }
    let points = p.curve(curve, (-top, top));
    if on {
        p.fill(d, &points, p.y(0.5), TINT);
    }
    if let Some(other) = other {
        trace(d, &p.curve(other, (-top, top)), COOL, false);
    }
    trace(d, &points, accent, true);
    if labels {
        d.center((p.l + p.r) / 2., p.b + 9., 9., "Input to output", DIM);
        d.right(p.l - 5., p.t + 4., 9., &told!("{top:.1}", top), DIM);
        d.right(p.l - 5., p.y(0.5), 9., "0", DIM);
    }
}

fn echoes(
    d: &mut Draw<'_>,
    v: &View<'_>,
    p: &Plot,
    taps: &[(f32, f32, f32)],
    span: f32,
    accent: u32,
    labels: bool,
) {
    // Lines on the beats of the tempo at the cursor.
    let beat = 60_000. / v.session.bpm_at(v.cursor).f32();
    let every = [0.25, 0.5, 1., 2., 4., 8., 16., 32.]
        .into_iter()
        .find(|b| span / (beat * b) <= (p.r - p.l) / 34.)
        .unwrap_or(64.);
    let mut n = 0;
    while n as f32 * every * beat <= span {
        let x = d.px(p.x(n as f32 * every * beat / span));
        d.rect(x, p.t, 1., p.b - p.t, 0., LINE_LOW);
        if labels {
            d.center(x, p.b + 9., 9., &told!("{what}", what = n as f32 * every), DIM);
        }
        n += 1;
    }
    let middle = p.y(0.5);
    d.rect(p.l, middle, p.r - p.l, 1., 0., ZERO);
    // Left goes up and right goes down. Square roots keep quiet ones legible.
    let tall = |g: f32| (p.b - p.t) * 0.48 * g.clamp(0., 1.).sqrt();
    let bar = |d: &mut Draw<'_>, x: f32, level: f32, side: f32, c: u32| {
        let up = tall(level * (1. - side).min(1.));
        let down = tall(level * (1. + side).min(1.));
        let x = d.px(x);
        d.rect(x - 3., middle - up, 7., up + down, 1., mix(WELL, c, 0.4));
        d.rect(x, middle - up, 1., up + down, 0., c);
    };
    bar(d, p.l + 3., 1., 0., MID);
    for &(ms, level, side) in taps.iter().rev() {
        if ms <= span {
            bar(d, p.x(ms / span), level, side, accent);
        }
    }
    if labels {
        d.right(p.l - 5., p.t + 5., 9., "L", DIM);
        d.right(p.l - 5., p.b - 5., 9., "R", DIM);
    }
}

fn seconds_grid(d: &mut Draw<'_>, p: &Plot, seconds: f32, labels: bool) {
    let step = [0.0001f32, 0.0002, 0.0005]
        .into_iter()
        .chain((-3..3).flat_map(|e| [1., 2., 5.].map(|m| m * 10f32.powi(e))))
        .find(|s| seconds / s <= (p.r - p.l) / 44.)
        .unwrap_or(1000.);
    let mut n = 0;
    while n as f32 * step <= seconds * 1.001 {
        let t = n as f32 * step;
        let x = d.px(p.x(t / seconds));
        d.rect(x, p.t, 1., p.b - p.t, 0., GRID);
        if labels {
            let text = if seconds < 1. {
                let ms = t * 1000.;
                told!("{what}ms", what = (ms * 100.).round() / 100.)
            } else {
                told!("{what}s", what = (t * 100.).round() / 100.)
            };
            // The last one must not run out of the frame.
            let x = x.min(p.r + 5. - d.measure(&text, 9.) / 2.);
            d.center(x, p.b + 9., 9., &text, DIM);
        }
        n += 1;
    }
}
fn decay(
    d: &mut Draw<'_>,
    p: &Plot,
    curves: &[Vec<f32>],
    seconds: f32,
    accent: u32,
    on: bool,
    labels: bool,
) {
    seconds_grid(d, p, seconds, labels);
    decibels(d, p, (-66., 0.), 12, labels);
    if let Some(first) = curves.first().filter(|_| on) {
        p.fill(d, &p.curve(first, (-66., 0.)), p.b, TINT);
    }
    for (i, curve) in curves.iter().enumerate().rev() {
        // Middle, treble, then bass.
        let c = [accent, COOL, ORANGE][i % 3];
        trace(
            d,
            &p.curve(curve, (-66., 0.)),
            c,
            i == 0 && curves.len() > 1,
        );
    }
    if labels && curves.len() == 3 {
        let y = p.t + 7.;
        // The curves pass behind the names.
        let wide = d.measure("Middle", 9.).max(d.measure("Treble", 9.)) + 8.;
        d.rect(p.r - wide, p.t, wide, 38., 3., WELL);
        d.right(p.r - 4., y, 9., "Middle", written(accent));
        d.right(p.r - 4., y + 12., 9., "Treble", COOL);
        d.right(p.r - 4., y + 24., 9., "Bass", ORANGE);
    }
}
fn waves(d: &mut Draw<'_>, p: &Plot, curves: &[Vec<f32>], seconds: f32, accent: u32, labels: bool) {
    seconds_grid(d, p, seconds, labels);
    d.rect(p.l, p.y(0.5), p.r - p.l, 1., 0., ZERO);
    for (i, curve) in curves.iter().enumerate().rev() {
        let points = p.curve(curve, (-1.08, 1.08));
        trace(d, &points, if i == 0 { accent } else { COOL }, i == 0);
    }
}
fn shift(d: &mut Draw<'_>, p: &Plot, from: &[f32], to: &[f32], accent: u32, labels: bool) {
    frequencies(d, p, labels);
    let middle = d.py(p.y(0.5));
    d.rect(p.l, middle, p.r - p.l, 1., 0., ZERO);
    for (i, (a, b)) in from.iter().zip(to).enumerate() {
        let tall = (p.b - p.t) * 0.42 / (1. + i as f32 * 0.35);
        let (x, z) = (d.px(p.hz(a.max(20.))), d.px(p.hz(b.clamp(20., 20000.))));
        d.rect(x, middle - tall, 2., tall, 0., MID);
        d.line(x + 1., middle, z + 1., middle + 1., 1., FAINT);
        d.rect(z, middle + 1., 2., tall, 0., accent);
    }
    if labels {
        d.right(p.l - 5., p.y(0.75), 9., "In", DIM);
        d.right(p.l - 5., p.y(0.25), 9., "Out", DIM);
    }
}

/// Where left, right, middle and side of the input end up.
fn field(d: &mut Draw<'_>, s: &Shown, p: &Plot, f: &[f32; 4], accent: u32) {
    let (cx, cy) = ((p.l + p.r) / 2., (p.t + p.b) / 2.);
    let r = ((p.b - p.t) / 2. - 6.).min((p.r - p.l) / 2. - 14.);
    diamond(d, cx, cy, r);
    let place = |l: f32, rr: f32| {
        let (x, y) = ((rr - l) * 0.5, (l + rr) * 0.5);
        (cx + x * r, cy - y * r)
    };
    // The square of all balanced input, as the device turns and bends it.
    let corner = |l: f32, r: f32| {
        let (a, b) = (f[0] * l + f[1] * r, f[2] * l + f[3] * r);
        let top = a.abs().max(b.abs()).max(1.);
        place(a / top, b / top)
    };
    let pts = [
        corner(1., 0.),
        corner(1., 1.),
        corner(0., 1.),
        corner(-1., 0.),
        corner(-1., -1.),
        corner(0., -1.),
    ];
    if s.module.on {
        d.poly(&pts, TINT);
    }
    let mut closed = pts.to_vec();
    closed.push(pts[0]);
    d.path(&closed, 1.4, mix(WELL, accent, 0.6));
    for ((l, rr), name) in [((1., 0.), "L"), ((0., 1.), "R")] {
        let (x, y) = corner(l, rr);
        d.line(cx, cy, x, y, 2., accent);
        d.circle(x, y, 6.5, WELL);
        d.circle(x, y, 5.5, accent);
        d.center(x, y, 9., name, ink_on(accent));
    }
}
/// The colour of a curve, for its name: a red to draw with is too pale to read.
fn written(accent: u32) -> u32 {
    match accent {
        RED => HOT,
        c => c,
    }
}
fn diamond(d: &mut Draw<'_>, cx: f32, cy: f32, r: f32) {
    let pts = [
        (cx, cy - r),
        (cx + r, cy),
        (cx, cy + r),
        (cx - r, cy),
        (cx, cy - r),
    ];
    d.path(&pts, 1., ZERO);
    d.line(cx - r / 2., cy - r / 2., cx + r / 2., cy + r / 2., 1., GRID);
    d.line(cx + r / 2., cy - r / 2., cx - r / 2., cy + r / 2., 1., GRID);
}
/// A pad with a chain in each corner.
fn pad(d: &mut Draw<'_>, p: &Plot, at: (f32, f32), m: &Module, accent: u32, small: bool) {
    for i in 1..4 {
        let t = i as f32 / 4.;
        d.rect(p.x(t), p.t, 1., p.b - p.t, 0., FAINT);
        d.rect(p.l, p.y(t), p.r - p.l, 1., 0., FAINT);
    }
    let (x, y) = (p.x(at.0), p.y(at.1));
    d.rect(d.px(x), p.t, 1., p.b - p.t, 0., accent);
    d.rect(p.l, d.py(y), p.r - p.l, 1., 0., accent);
    if small {
        return d.circle(x, y, 4., accent);
    }
    for (i, name) in m.kind.parts().iter().enumerate() {
        let n = m.chains.get(i).map_or(0, Vec::len);
        let text = match n {
            0 => say(name).to_string(),
            n => told!("{name}, {n}", name, n),
        };
        let y = if i < 2 { p.b - 10. } else { p.t + 10. };
        let c = if n > 0 { TEXT } else { DIM };
        if i % 2 == 0 {
            d.text(p.l + 6., y, 11., &text, c);
        } else {
            d.right(p.r - 6., y, 11., &text, c);
        }
    }
}
fn part_list(
    d: &mut Draw<'_>,
    p: &Plot,
    parts: &[(String, usize)],
    m: &Module,
    accent: u32,
    small: bool,
) {
    let row = ((p.b - p.t) / parts.len().max(1) as f32).min(34.);
    if parts.is_empty() {
        let text = "No layers yet";
        return d.center((p.l + p.r) / 2., (p.t + p.b) / 2., 11., text, DIM);
    }
    let trunk = d.px(p.l + 8.);
    let top = (p.t + p.b - row * parts.len() as f32) / 2.;
    let at = |i: usize| top + (i as f32 + 0.5) * row;
    d.rect(trunk, at(0), 1., at(parts.len() - 1) - at(0), 0., FAINT);
    // Layers are devices that can be deactivated, chains are not.
    let mut layers = m.chains.iter().flatten().filter(|_| m.kind.layered());
    for (i, (name, count)) in parts.iter().enumerate() {
        let rests = layers.next().is_some_and(|l| l.off);
        let lit = *count > 0 && !rests;
        let y = d.py(at(i));
        d.rect(trunk, y, 14., 1., 0., FAINT);
        d.circle(trunk + 18., y + 0.5, 3., if lit { accent } else { FAINT });
        d.text(trunk + 28., y, 11., name, if rests { MID } else { TEXT });
        if rests {
            let long = d.measure(name, 11.);
            rows::struck(d, trunk + 28., y, long);
        }
        let text = match count {
            _ if rests => say("Deactivated").into(),
            0 => say("Untouched").into(),
            1 => say("1 device").into(),
            n => told!("{n} devices", n),
        };
        let room = p.r - trunk - 36. - d.measure(name, 11.);
        let size = if small { 9. } else { 11. };
        if d.measure(&text, size) < room {
            d.right(p.r - 4., y, size, &text, if lit { MID } else { DIM });
        }
    }
}

/// Knobs side by side, each as high as it stands.
fn bars(d: &mut Draw<'_>, p: &Plot, all: &[Option<f32>], accent: u32, small: bool) {
    let foot = if small { 0. } else { 14. };
    let step = (p.r - p.l) / all.len().max(1) as f32;
    let (top, bottom) = (d.py(p.t), d.py(p.b - foot));
    for (i, x) in all.iter().enumerate() {
        let middle = p.l + (i as f32 + 0.5) * step;
        let (left, wide) = (d.px(middle - step * 0.3), d.px(step * 0.6).max(2.));
        d.rect(left, top, wide, bottom - top, 2., WELL);
        if let Some(x) = x {
            let high = ((bottom - top) * x.clamp(0., 1.)).max(1.);
            d.rect(left, bottom - high, wide, high, 2., accent);
        }
        if !small {
            let ink = if x.is_some() { TEXT } else { DIM };
            d.center(middle, p.b - 5., 10., (i + 1).to_string(), ink);
        }
    }
}

// -------------------------------------------------------------- live signal

fn waiting(d: &mut Draw<'_>, p: &Plot) {
    let (x, y) = ((p.l + p.r) / 2., (p.t + p.b) / 2.);
    if p.r - p.l > 150. {
        let label = "Play to see the signal";
        let w = d.measure(label, 11.) + 12.;
        // No line of the grid goes through it.
        d.rect(x - w / 2., y - 9., w, 18., 3., WELL);
        d.center(x, y, 11., label, DIM);
    }
}
fn scope(d: &mut Draw<'_>, s: &Shown, p: &Plot, accent: u32, labels: bool) {
    let q = &s.module.params;
    let span = ((q[0] * 48.) as usize).max(16);
    seconds_grid(d, p, q[0] / 1000., labels);
    for i in 1..4 {
        let c = if i == 2 { ZERO } else { GRID };
        d.rect(p.l, p.y(i as f32 / 4.), p.r - p.l, 1., 0., c);
    }
    if !s.fresh || s.frames.len() < span + 2 {
        waiting(d, p);
        return;
    }
    let gain = 10f32.powf(q[1] / 20.);
    let pick = |f: &[f32; 4], side: usize| {
        gain * match (q[4].round() as usize, side) {
            (1, _) | (0, 0) => f[2],
            (2, _) | (0, _) => f[3],
            (3, _) => (f[2] + f[3]) * 0.5,
            _ => (f[2] - f[3]) * 0.5,
        }
    };
    let count = s.frames.len();
    let first = match q[2].round() as usize {
        0 => None,
        n => view::trigger(|i| pick(&s.frames[i], 0), count, span, q[3], n == 1),
    };
    let first = first.unwrap_or(count - span - 1);
    let columns = (p.r - p.l) as usize;
    let place = |v: f32| p.y(0.5 + v.clamp(-1.05, 1.05) * 0.5);
    for side in (0..if q[4] < 0.5 { 2 } else { 1 }).rev() {
        let c = if side == 0 { accent } else { COOL };
        let part = &s.frames[first..=first + span];
        let points: Vec<(f32, f32)> = if span <= columns {
            let all = part.iter().enumerate();
            all.map(|(i, f)| (p.x(i as f32 / span as f32), place(pick(f, side))))
                .collect()
        } else {
            // Highest and lowest of every column, so no peak is lost.
            (0..columns)
                .flat_map(|i| {
                    let a = i * span / columns;
                    let b = ((i + 1) * span / columns).max(a + 1);
                    let (low, high) = part[a..b].iter().fold((f32::MAX, f32::MIN), |m, f| {
                        let v = pick(f, side);
                        (m.0.min(v), m.1.max(v))
                    });
                    let x = p.l + i as f32;
                    [(x, place(high)), (x, place(low))]
                })
                .collect()
        };
        d.path(&points, 1.4, c);
    }
    if q[2] >= 0.5 {
        let y = d.py(place(q[3]));
        d.poly(&[(p.l, y - 4.), (p.l + 6., y), (p.l, y + 4.)], HOT);
    }
    if labels && q[4] < 0.5 {
        d.right(p.r - 4., p.t + 7., 9., "Left", written(accent));
        d.right(p.r - 4., p.t + 19., 9., "Right", COOL);
    }
}
fn spectrum(d: &mut Draw<'_>, s: &Shown, p: &Plot, accent: u32, labels: bool) {
    let own = s.module.kind == Kind::Spectrum;
    let q = &s.module.params;
    let floor = if own {
        [-60., -90., -120.][(q[0].round() as usize).min(2)]
    } else {
        FLOOR
    };
    frequencies(d, p, labels);
    decibels(
        d,
        p,
        (floor, 0.),
        if floor < -100. { 24 } else { 12 },
        labels,
    );
    let Some(data) = &s.spectrum else { return };
    let tilt = if own { q[2] } else { 3. };
    let place = |hz: f32, db: f32| (db + tilt * (hz / 1000.).log2() - floor) / -floor;
    let sides = if own && q[4] > 1.5 { 1 } else { 2 };
    for side in (0..sides).rev() {
        // Elsewhere the first side is the signal before the device.
        let c = match (own, side) {
            (true, 0) => accent,
            (true, _) => COOL,
            (false, 0) => FAINT,
            _ => accent,
        };
        let points = outline(p, data, side, false, place);
        if side == 0 {
            p.fill(d, &points, p.b, if own { TINT } else { GHOST });
        }
        d.path(&points, 1.4, c);
        if own && q[3] >= 0.5 {
            let points = outline(p, data, side, true, place);
            d.path(&points, 1., mix(WELL, c, 0.55));
        }
    }
    if labels {
        let names = match (own, q.get(4).map_or(0, |v| v.round() as usize)) {
            (false, _) => ["Before", "After"],
            (_, 0) => ["Left", "Right"],
            (_, 1) => ["Middle", "Side"],
            _ => ["Both", ""],
        };
        d.right(
            p.r - 4.,
            p.t + 7.,
            9.,
            names[0],
            if own { written(accent) } else { DIM },
        );
        d.right(
            p.r - 4.,
            p.t + 19.,
            9.,
            names[1],
            if own { COOL } else { written(accent) },
        );
    }
}
fn vector(d: &mut Draw<'_>, s: &Shown, p: &Plot, accent: u32, labels: bool) {
    let q = &s.module.params;
    // Correlation below the picture, from opposite to the same.
    let foot = if labels { 0. } else { 10. };
    let (cx, cy) = ((p.l + p.r) / 2., (p.t + p.b - foot) / 2.);
    let r = (p.b - p.t - foot) / 2. - 4.;
    let r = r.min((p.r - p.l) / 2. - 12.);
    diamond(d, cx, cy, r);
    if labels {
        d.center(cx - r / 2. - 9., cy - r / 2. - 5., 9., "L", DIM);
        d.center(cx + r / 2. + 9., cy - r / 2. - 5., 9., "R", DIM);
    }
    if s.fresh {
        let gain = 10f32.powf(q[0] / 20.);
        let place = |f: &[f32; 4]| {
            let (x, y) = ((f[3] - f[2]) * 0.5 * gain, (f[2] + f[3]) * 0.5 * gain);
            let size = (x.abs() + y.abs()).max(1.);
            (cx + x / size * r, cy - y / size * r)
        };
        let step = (s.frames.len() / 1800).max(1);
        let points: Vec<_> = s.frames.iter().step_by(step).map(place).collect();
        if q[2] >= 0.5 {
            d.path(&points, 1., mix(WELL, accent, 0.85));
        } else {
            let old = points.len() / 3;
            for (i, (x, y)) in points.into_iter().enumerate() {
                let c = if i < old { 0.45 } else { 0.9 };
                d.rect(x, y, 1., 1., 0., mix(WELL, accent, c));
            }
        }
    } else {
        waiting(d, p);
    }
    let (bl, br) = (d.px(p.l + 8.), d.px(p.r - 8.));
    let y = d.py(p.b + if labels { 5. } else { -5. });
    d.rect(bl, y, br - bl, 5., 1., GHOST);
    let middle = d.px((bl + br) / 2.);
    let at = middle + s.correlation.clamp(-1., 1.) * (br - bl) / 2.;
    let c = if s.correlation < 0. { HOT } else { GREEN };
    d.rect(middle.min(at), y, (at - middle).abs().max(1.), 5., 1., c);
    d.rect(middle, y - 2., 1., 9., 0., MID);
    if labels {
        d.text(p.l, p.t + 6., 9., "Correlation", DIM);
        d.text(p.l, p.t + 19., 11., &told!("{correlation:+.2}", correlation = s.correlation), TEXT);
    }
}

// ------------------------------------------------------------------ handles

/// Where a point of a graph lies.
fn place(d: &Draw<'_>, s: &Shown, p: &Plot, h: &Handle) -> Option<(f32, f32)> {
    let (x, y) = match &s.picture {
        Picture::Response { range, .. } => {
            let y = if h.up.is_some() || s.module.kind == Kind::DeEsser {
                h.y
            } else if h.y != 0. {
                h.y.clamp(range.0, range.1)
            } else {
                0.
            };
            (
                p.hz(h.x.clamp(RANGE.0, RANGE.1)),
                p.y((y - range.0) / (range.1 - range.0)),
            )
        }
        Picture::Levels { low, .. } => {
            // As the curve, which leaves room for its meter.
            let right = p.r
                - if p.l - 28. > 0. && p.b - p.t > 60. {
                    26.
                } else {
                    12.
                };
            let q = Plot { r: right, ..*p };
            (q.x(1. - h.x / low), q.y(1. - h.y.min(0.) / low))
        }
        Picture::Pad { .. } => (p.x(h.x), p.y(h.y)),
        _ => return None,
    };
    Some((d.px(x), d.py(y)))
}
#[allow(clippy::too_many_arguments)]
fn handle(
    d: &mut Draw<'_>,
    v: &View<'_>,
    s: &Shown,
    (x, y): (f32, f32),
    i: usize,
    h: &Handle,
    accent: u32,
    below: bool,
) {
    let part = Part::Handle(i);
    let held = v.device.grabbed() == Some(i);
    let hot = held || v.hover == Some(Action::Device(part));
    let eq = s.module.kind == Kind::EqPlus;
    if eq && !h.on && !hot {
        // Bands that are off wait small on the zero line. Those above the
        // eighth come with a click, or once they are chosen.
        if v.device.set != i {
            if i >= eq::BANDS {
                return;
            }
            d.circle(x, y, 2.5, FAINT);
            put(d, part, x - 8., y - 8., 16., 16.);
            return;
        }
    }
    let chosen = eq && v.device.set == i;
    let r = if hot || chosen { 9. } else { 7.5 };
    if chosen {
        d.circle(x, y, r + 2., TEXT);
    }
    d.circle(x, y, r + 1., INK);
    let face = if h.on { accent } else { FAINT };
    let face = if hot { mix(face, LIFT, 0.25) } else { face };
    d.circle(x, y, r, face);
    let many = s.handles.len() > 1;
    if many && !below {
        let size = if i >= 9 { 9. } else { 10. };
        d.center(x, y, size, (i + 1).to_string(), ink_on(face));
    } else if !many {
        d.circle(x, y, 2.5, TEXT);
    }
    put(d, part, x - 12., y - 12., 24., 24.);
}

// ------------------------------------------------------------------ the row

/// A module as a card on the Devices tab.
#[allow(clippy::too_many_arguments)]
pub(super) fn module_card(
    d: &mut Draw<'_>,
    v: &View<'_>,
    index: usize,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
) {
    let track = shown_lane(v);
    let Some(m) = track.sound.module(index) else {
        return;
    };
    let top = &v.session.tracks[v.selected].lane;
    // With what it is in, as the list of devices has it.
    let rests = track.module_rests(m.id) || top.chain_rests(v.studio.way());
    let on = m.on && !rests && track.sound.enabled;
    let open = Action::Device(Part::Open(index));
    frame(d, x, y, w, h, heat(v, open));
    let a = Action::Device(Part::Power(index));
    // A long name gets smaller, and then the room of the word on the switch.
    let title = device_name(m);
    let ways = [(66., 12.), (66., 11.), (66., 10.), (36., 11.), (36., 10.)];
    let way = ways.iter().find(|(left, size)| left + d.measure_bold(&title, *size) + 12. <= w);
    let (left, size) = *way.unwrap_or(&ways[0]);
    key(d, x + 9., y + 6., left - 20., 18., false, RED, heat(v, a));
    lamp(d, x + if left < 66. { 17. } else { 20. }, y + 15., on);
    if left == 66. {
        d.text(x + 30., y + 15., 10., if m.on { "On" } else { "Off" }, TEXT);
    }
    d.hit(open, x, y, w, h);
    d.hit(a, x + 6., y + 3., left - 14., 24.);
    let shown = v.device.module(index);
    let preset = shown.and_then(|s| {
        let all = crate::audio::sound::presets::list(s.module.kind);
        Some(all.get(s.preset?)?.0)
    });
    let name = fit_bold(d, &title, size, w - left - 12.);
    d.bold(x + left, y + 15., size, &name, if on { TEXT } else { MID });
    let long = d.measure_bold(&name, size);
    let used = left + 12. + long;
    if m.off {
        rows::struck(d, x + left, y + 15., long);
    }
    let note = match (&track.sound.enabled, preset, m.routing) {
        _ if rests => say("Deactivated"),
        (false, ..) => say("Track sound is off"),
        (_, Some(name), _) => name,
        (_, _, Routing::Parallel) => "",
        (_, _, r) => r.name(),
    };
    let note = fit(d, note, 11., w - used - 14.);
    if note.chars().count() > 3 {
        d.right(x + w - 12., y + 15., 11., &note, DIM);
    }
    if let Some(p) = &m.hosted {
        return hosted::card(d, v, p, m.id, x + 14., y + 38., w - 28., h - 46.);
    }
    // The three settings that say most about it, below the graph.
    let foot = if h > 150. { 34. } else { 0. };
    if let Some(s) = shown {
        graph(d, v, s, x + 10., y + 38., w - 20., h - 48. - foot, true);
        if !v.playing && s.module.kind == Kind::Tone {
            let name = tools::SIGNALS[(m.params[1].round() as usize).min(7)];
            d.text(x + 18., y + 48., 9., name, DIM);
        }
    }
    if foot > 0. {
        let specs = m.kind.specs();
        let each = (w - 20.) / 3.;
        for (i, n) in telling(m, 3).into_iter().enumerate() {
            let cx = x + 10. + each * (i as f32 + 0.5);
            let label = fit(d, specs[n].name, 9., each - 6.);
            d.center(cx, y + h - 32., 9., &label, DIM);
            let value = fit(d, specs[n].show(m.params[n]), 11., each - 6.);
            d.center(cx, y + h - 19., 11., &value, if on { TEXT } else { MID });
            let place = (x + 10. + each * i as f32 + 2., y + h - 40., each - 4., 32.);
            modulation::card_marks(d, v, (index, n), place);
        }
    }
}
/// Case shared by all devices of the row.
fn frame(d: &mut Draw<'_>, x: f32, y: f32, w: f32, h: f32, heat: f32) {
    let ((sx, sy, sw, sh), (ux, uy)) = (d.snap(x, y, w, h), d.unit());
    let (ix, iw) = (sx + ux, sw - 2. * ux);
    d.rect(sx, sy + uy, sw, sh + uy, 6., INK);
    d.bezel(x, y, w, h, 6., mix(PLATE_RIM, MID, heat * 0.5), PLATE);
    d.rect(ix, sy + uy, iw, 12., 5., PLATE_TOP);
    d.shade(ix, sy + 6., iw, sh - 12., PLATE_TOP, PLATE);
    let ry = d.py(y + 29.);
    d.rect(ix, ry, iw, uy, 0., SEAM);
    d.rect(ix, ry + uy, iw, uy, 0., GLINT);
}

/// Widths of all devices of a track, and the first and last whole ones in
/// view: the modules of its sound, then the inserts, as the signal goes.
struct Row {
    widths: Vec<f32>,
    /// Left edge of the first device and right edge of the view.
    from: f32,
    to: f32,
    first: usize,
    last: usize,
    scrolls: bool,
}
const GAP: f32 = 12.;
impl Row {
    fn new(v: &View<'_>, left: f32, w: f32) -> Self {
        let lane = shown_lane(v);
        let inserts = lane.chain.iter().map(|x| match x.fx {
            Fx::Filter => 3.3f32,
            Fx::Drive => 2.3,
            _ => 4.2,
        });
        let sound = (0..lane.sound.len()).map(|_| 2.5);
        let weights: Vec<f32> = sound.chain(inserts).collect();
        let count = weights.len();
        let gaps = left + 24. + GAP * count.saturating_sub(1) as f32;
        let unit = ((w - gaps) / weights.iter().sum::<f32>()).min(190.);
        let scrolls = count > 0 && unit < 84.;
        let unit = if scrolls { 108. } else { unit };
        let (from, to) = if scrolls {
            (left + 40., w - 40.)
        } else {
            (left + 12., w - 12.)
        };
        // The widest one is in view as a whole in a narrow pane, too.
        let most = (to - from).max(200.);
        let widths = weights.iter().map(|x| (x * unit).min(most));
        let widths: Vec<f32> = widths.collect();
        let fits = |first: usize| {
            let mut x = from;
            let mut n = 0;
            for w in &widths[first..] {
                x += w;
                if x > to + 0.5 {
                    break;
                }
                x += GAP;
                n += 1;
            }
            n
        };
        let limit = (0..count).find(|&i| i + fits(i) >= count).unwrap_or(0);
        v.device.limit.set(limit);
        let first = v.device.scroll.min(limit);
        let last = first + fits(first).max(1);
        v.device.room.set(last - first);
        Self {
            widths,
            from,
            to,
            first,
            last,
            scrolls,
        }
    }
}
/// "Devices 2 to 4 of 9" once there are more than fit.
pub(super) fn range(v: &View<'_>, w: f32) -> Option<[String; 2]> {
    let r = Row::new(v, nest::width(w), w);
    let count = r.widths.len();
    let (first, last) = (r.first + 1, r.last.min(count));
    let whole = || told!("Devices {first} to {last} of {count}", first, last, count);
    r.scrolls.then(|| [whole(), told!("{first} to {last} of {count}", first, last, count)])
}
/// The chain whose devices are in the row: that of the track, or of a layer.
fn shown_lane<'a>(v: &View<'a>) -> &'a crate::session::Lane {
    let top = &v.session.tracks[v.selected].lane;
    v.studio.lane().unwrap_or(top)
}
/// The device behind the last one that there is room for. Half its dials would
/// only be in the way, so it says its name and comes into view with a click.
fn ahead(d: &mut Draw<'_>, v: &View<'_>, name: &str, (x, y, w, h): (f32, f32, f32, f32)) {
    if w < 40. {
        return;
    }
    let a = Action::Device(Part::Scroll(1));
    let hot = heat(v, a);
    d.bezel(x, y, w, h, 6., PLATE_RIM, PLATE);
    d.hit(a, x, y, w, h);
    let lines = palette::wrap(d, lang::known(name), 11., w - 12.);
    let top = y + h / 2. - (lines.len() as f32 - 1.) * 7.;
    for (n, line) in lines.iter().enumerate() {
        let ink = if hot > 0. { TEXT } else { MID };
        d.center(x + w / 2., top + n as f32 * 14., 11., line, ink);
    }
}
/// The devices of the chain on show, between two edges.
pub(super) fn row(d: &mut Draw<'_>, v: &View<'_>, left: f32, w: f32, y: f32, h: f32) {
    let lane = shown_lane(v);
    // Dials follow their curves.
    let own = v
        .auto
        .chain
        .as_ref()
        .filter(|_| v.studio.way().path().is_empty());
    let chain = own.unwrap_or(&lane.chain);
    // What stands at a place of the row, if it is one of the inserts.
    let insert = |i: usize| {
        let n = i.checked_sub(lane.sound.len())?;
        Some((n, chain.get(n)?))
    };
    let r = Row::new(v, left, w);
    let count = r.widths.len();
    if count == 0 {
        let (title, body) = match v.studio.way().path().is_empty() {
            true => (
                "No devices on this track",
                "“Add” at the left puts one here. Ctrl+B looks for sounds and effects.",
            ),
            false => (
                "No sound devices in this layer",
                "Add puts one behind its instrument.",
            ),
        };
        let x = (left + w) / 2.;
        d.center(x, y + h / 2. - 9., 14., title, TEXT);
        d.center(x, y + h / 2. + 12., 11., body, MID);
        return;
    }
    let chosen = v.studio.chosen_card();
    put(d, Part::Row, left, y, w - left, h);
    if r.scrolls {
        d.clip(r.from - 2., y, r.to - r.from + 4., h);
    }
    let mut x = r.from;
    for i in r.first..count {
        if x >= r.to {
            break;
        }
        if i > r.first {
            // Signal path between units.
            d.rect(x - GAP, y + h / 2. - 1., GAP, 2., 0., FAINT);
        }
        let mut cw = r.widths[i];
        let room = r.to - x;
        // The last one draws in a little before it gives up its dials. In a
        // window below the smallest display it is cut, or they would be far.
        if i > r.first && room < cw && room > cw * 0.6 {
            cw = room;
        }
        if i > r.first && w > 1000. && x + cw > r.to + 0.5 {
            let name = match insert(i) {
                Some((_, dev)) => say(fx_name(dev.fx)).to_string(),
                None => lane.sound.module(i).map(device_name).unwrap_or_default(),
            };
            ahead(d, v, &name, (x, y + 9., r.to - x, h - 18.));
            break;
        }
        let hits = d.hits.len();
        match insert(i) {
            Some((n, dev)) => device(d, v, n, dev, x, y + 9., cw, h - 18.),
            None => module_card(d, v, i, x, y + 9., cw, h - 18.),
        }
        if chosen == Some(i) {
            d.rect(x + 2., y + 4., cw - 4., 2., 1., hue(v, v.selected));
        }
        // Nothing beyond the edge can be touched.
        for hit in &mut d.hits[hits..] {
            hit.w = hit.w.min(r.to - hit.x).max(0.);
        }
        let mut at = 0;
        d.hits.retain(|hit| {
            at += 1;
            at <= hits || hit.w > 0.
        });
        x += cw + GAP;
    }
    if !r.scrolls {
        return;
    }
    d.restore();
    for (step, x, more) in [
        (-1, left + 10., r.first > 0),
        (1, w - 34., r.first < v.device.limit.get()),
    ] {
        let a = Action::Device(Part::Scroll(step));
        let (top, tall) = (y + 9., h - 18.);
        key(
            d,
            x,
            top,
            24.,
            tall,
            false,
            RED,
            if more { heat(v, a) } else { 0. },
        );
        let (cx, cy, s) = (x + 12., top + tall / 2., step as f32);
        let c = if more { TEXT } else { FAINT };
        d.poly(
            &[
                (cx - 3. * s, cy - 6.),
                (cx + 4. * s, cy),
                (cx - 3. * s, cy + 6.),
            ],
            c,
        );
        d.hit(a, x, top, 24., tall);
    }
}

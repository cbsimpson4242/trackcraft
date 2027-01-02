// SPDX-License-Identifier: GPL-3.0-or-later
//! Drawing of the audio clip editor. The model lives in `studio/clip.rs` and
//! shares its `Frame` with this module, so what is drawn is exactly what can be
//! grabbed.
use super::*;
use crate::{
    session::{
        elastic::Warp,
        level::Fade,
        stretch::Mode,
    },
    studio::{
        clip::{decibels, height, pan_name, Frame, Key, Knob, Lane, Part, Slices, Wave},
        roll::Area,
    },
};

const HEADING: f32 = 18.;
const STRIP: f32 = 13.;
const BRACE: f32 = 9.;
const THUMB: f32 = 9.;
const PANE: f32 = 268.;

/// Key list, shown over the waveform. Keys come from the registry.
const KEYS: [roll::Line; 48] = [
    (
        &["audio.left", "audio.right"],
        "Move the cursor by the grid",
    ),
    (
        &["audio.extend-left", "audio.extend-right"],
        "Mark a region",
    ),
    (&["audio.start", "audio.end"], "Cursor to start or end"),
    (
        &["audio.next-onset", "audio.previous-onset"],
        "Next or previous onset",
    ),
    (&["audio.next", "audio.previous"], "Next or previous marker"),
    (&["audio.add"], "Add a marker or point"),
    (&["audio.remove"], "Remove the marker or point"),
    (
        &["audio.nudge-left", "audio.nudge-right"],
        "Move it by 5 ms",
    ),
    (&["audio.fine-left", "audio.fine-right"], "Move it by 1 ms"),
    (
        &["audio.point-up", "audio.point-down"],
        "Raise or lower a point",
    ),
    (
        &["audio.point-up-fine", "audio.point-down-fine"],
        "By a small step",
    ),
    (
        &["audio.lane-next", "audio.lane-previous"],
        "Edit warp, gain or pitch",
    ),
    (&["audio.mode-next", "audio.mode-previous"], "Stretch mode"),
    (
        &["audio.option-next", "audio.option-previous"],
        "Formants, or gap filling",
    ),
    (&["audio.gain-up", "audio.gain-down"], "Clip gain by 1 dB"),
    (
        &["audio.gain-up-fine", "audio.gain-down-fine"],
        "Clip gain by 0.1 dB",
    ),
    (
        &["audio.pitch-up", "audio.pitch-down"],
        "Pitch by a semitone",
    ),
    (
        &["audio.pitch-up-fine", "audio.pitch-down-fine"],
        "Pitch by 10 cents",
    ),
    (&["audio.pan-left", "audio.pan-right"], "Pan left or right"),
    (&["audio.end-left", "audio.end-right"], "Trim the end"),
    (&["audio.start-left", "audio.start-right"], "Trim the start"),
    (
        &["audio.onsets-more", "audio.onsets-fewer"],
        "More or fewer onsets",
    ),
    (
        &["audio.grid-coarser", "audio.grid-finer"],
        "Coarser or finer grid",
    ),
    (&["audio.quantize"], "Quantize onsets"),
    (
        &["audio.strength-down", "audio.strength-up"],
        "Quantize strength",
    ),
    (&["audio.follow"], "Follow the tempo it was played in"),
    (&["audio.fit"], "Fit its length to the tempo"),
    (
        &["audio.slice", "audio.slice-grid"],
        "Clips at onsets or on the grid",
    ),
    (&["audio.slice-markers"], "Clips at markers"),
    (
        &["audio.kit", "audio.kit-grid"],
        "Drum kit at onsets or on the grid",
    ),
    (&["audio.kit-markers"], "Drum kit at markers"),
    (
        &["audio.sampler", "audio.sampler-grid"],
        "Sampler at onsets or on the grid",
    ),
    (&["audio.sampler-markers"], "Sampler at markers"),
    (&["audio.waves"], "Wavetable from it"),
    (&["audio.events"], "Edit the events in the clip"),
    (&["audio.reverse"], "Reverse"),
    (
        &["audio.normalize", "audio.normalize-loudness"],
        "Normalize peak or loudness",
    ),
    (&["audio.loop"], "Loop the region"),
    (&["audio.consolidate"], "Consolidate region or clips"),
    (&["audio.next-clip"], "Select the next clip too"),
    (&["audio.crop"], "Crop to the region"),
    (&["audio.locate"], "Playhead to cursor"),
    (&["audio.zoom-in", "audio.zoom-out"], "Zoom"),
    (&["audio.scroll-left", "audio.scroll-right"], "Scroll"),
    (&["audio.whole"], "Show the whole clip"),
    (&["edit.snap"], "Snap to grid"),
    (&["audio.clear"], "Cancel, or select nothing"),
    (&[], "Shift or Alt while dragging ignores the grid"),
];

fn put(d: &mut Draw<'_>, part: Part, a: Area) {
    d.hit(Action::Wave(part), a.x, a.y, a.w, a.h);
}
/// Whether the Notes tab shows this editor for the selected track.
pub(super) fn shown(v: &View<'_>) -> bool {
    current(v).is_some_and(|(_, t)| t.sound_at(v.clip))
}

pub(super) fn draw(d: &mut Draw<'_>, v: &View<'_>, w: f32, y: f32, h: f32) {
    let Some((i, t)) = current(v) else {
        return empty(d, w, y, h, "No clip to edit yet", START);
    };
    let Some(c) = t.lane.clips.get(v.clip) else {
        return empty(
            d,
            w,
            y,
            h,
            "No clip selected",
            "Click a clip to edit it here.",
        );
    };
    if v.wave.help {
        return help(d, v, w, y, h);
    }
    let Some(map) = v.wave.map(c) else {
        let body = "Trim it back, or reset the stretch on the F3 page.";
        return empty(
            d,
            w,
            y,
            h,
            "This clip extends past its stretched audio",
            body,
        );
    };
    let hue = hue(v, i);
    let x = 12.;
    let pane_w = stretch::width(v, PANE, h);
    let gw = w - x - pane_w - 26.;
    let foot = y + h - 6. - THUMB;
    let top = y + 3.;
    let ruler = Area {
        x,
        y: top,
        w: gw,
        h: HEADING,
    };
    let strip = Area {
        y: top + HEADING,
        h: STRIP,
        ..ruler
    };
    let brace = Area {
        y: strip.y + STRIP,
        h: BRACE,
        ..ruler
    };
    let area = Area {
        y: brace.y + BRACE,
        h: (foot - 3. - brace.y - BRACE).max(20.),
        ..ruler
    };
    d.rect(x - 1., top - 1., gw + 2., foot + THUMB - top + 2., 0., INK);
    let f = v.wave.frame(area);
    let axis = Axis {
        x,
        w: gw,
        start: c.start as f64 + f.start,
        span: f.span,
    };
    let sections = v.session.sections();
    let part = Action::Wave(Part::Ruler);
    heading(d, v, &axis, &sections, ruler, part);
    wave(d, v, &f, &axis, &sections, t, c, &map, hue);
    markers(d, v, &f, strip, c, &map);
    region(d, v, &f, brace, c, hue);
    if v.wave.lane != Lane::Warp {
        envelope(d, v, &f, c, &map, hue);
    }
    let own = (area.x, area.y, area.w, area.h);
    if let Some((a, b)) = v
        .arrange
        .range
        .filter(|_| v.arrange.on == arrange::On::Time)
    {
        hands::marked(d, (axis.at(a as f64), axis.at(b as f64)), own);
    }
    if let Some((all, knife)) = v.studio.wave_mark() {
        let all: Vec<f32> = all.into_iter().map(|t| f.x(t)).collect();
        hands::plan(d, &all, knife, own);
    }
    cursors(d, v, &f, ruler, c);
    working(d, v, ruler);
    put(d, Part::Ruler, ruler);
    put(d, Part::Markers, strip);
    put(d, Part::Brace, brace);
    put(d, Part::Wave, area);
    let bar = Area {
        y: foot,
        h: THUMB,
        ..ruler
    };
    let limits = Wave::limits(c, &map, t.frames_of(c));
    thumb(d, v, v.wave.thumb(limits), bar, Action::Wave(Part::Bar));
    put(d, Part::Bar, bar);
    let side = (w - 14. - pane_w, y, pane_w, h);
    if v.studio.stretch_shown() {
        return stretch::page(d, v, side);
    }
    pane(d, v, c, &map, side);
}
/// The scroll bar, with the part that is in view.
pub(super) fn thumb(d: &mut Draw<'_>, v: &View<'_>, (a, b): (f64, f64), bar: Area, part: Action) {
    let hot = heat(v, part);
    d.rect(bar.x, bar.y, bar.w, bar.h, 0., BASE);
    let bw = ((b - a) as f32 * bar.w).max(16.).min(bar.w);
    let bx = (bar.x + a as f32 * bar.w).min(bar.x + bar.w - bw);
    let ink = mix(EDGE, TEXT, 0.12 + hot * 0.5);
    d.rect(bx, bar.y + 2., bw, bar.h - 4., 2., ink);
}

pub(super) fn heading(
    d: &mut Draw<'_>,
    v: &View<'_>,
    axis: &Axis,
    sections: &[Section],
    a: Area,
    part: Action,
) {
    let hot = heat(v, part);
    d.rect(a.x, a.y, a.w, a.h, 0., mix(PANEL, LIFT, hot * 0.06));
    d.clip(a.x, a.y, a.w, a.h);
    let mut clear = f32::NEG_INFINITY;
    // What is being worked on stands in the corner, and no number under it.
    let last = a.x + a.w - progress(d, v).map_or(0., |p| p.2);
    lines(axis, sections, |i, l| {
        let s = &sections[i];
        let meter = s.meter.max(1) as u64;
        let whole = l.beat % 1. == 0.;
        let bar = s.bar + l.beat as u64 / meter;
        let quarter = l.beat as u64 % meter + 1;
        let strong = l.beat % l.bar == 0.;
        let tall = if strong {
            a.h
        } else if whole {
            6.
        } else {
            3.
        };
        d.rect(
            l.x,
            a.y + a.h - tall,
            1.,
            tall,
            0.,
            if strong { LINE_BAR } else { LINE_BEAT },
        );
        let label = if strong {
            bar.to_string()
        } else if whole && l.fine < 1. {
            format!("{bar}.{quarter}")
        } else if l.fine == 0.25 {
            format!("{bar}.{quarter}.{}", (l.beat.fract() * 4.) as u64 + 1)
        } else {
            return;
        };
        let end = l.x + 4. + d.measure(&label, 10.);
        let room = axis.px(l.fine.max(0.25) * beat(s));
        if l.x + 4. < clear || end > last || (!strong && room < 34.) {
            return;
        }
        d.text(
            l.x + 4.,
            a.y + 8.,
            10.,
            &label,
            if strong { TEXT } else { DIM },
        );
        clear = end + 5.;
    });
    d.restore();
}

/// Both channels, the grid behind them and the clip's edges.
#[allow(clippy::too_many_arguments)]
fn wave(
    d: &mut Draw<'_>,
    v: &View<'_>,
    f: &Frame,
    axis: &Axis,
    sections: &[Section],
    t: &Track,
    c: &Clip,
    map: &Warp,
    hue: u32,
) {
    let a = f.area;
    let (ux, uy) = d.unit();
    d.clip(a.x, a.y, a.w, a.h);
    d.rect(a.x, a.y, a.w, a.h, 0., VOID);
    let draft = v.wave.drafted(c).is_some();
    let len = if draft { map.len() } else { c.len } as f64;
    let (l, r) = (f.x(0.), f.x(len));
    let (vl, vr) = (l.max(a.x), r.min(a.x + a.w));
    d.rect(vl, a.y, vr - vl, a.h, 0., mix(LANE, hue, 0.05));
    lines(axis, sections, |_, l| {
        let ink = if l.beat % l.bar == 0. {
            GRID_STRONG
        } else if l.beat % 1. == 0. {
            GRID_MIDDLE
        } else {
            GRID_FINE
        };
        d.rect(l.x, a.y, 1., a.h, 0., ink);
    });
    // While a change is on its way the source is drawn through its new map.
    let n = (a.w * d.sx).round().max(1.) as usize;
    let time = |i: usize| f.start + i as f64 / n as f64 * f.span;
    let columns = if draft {
        v.wave
            .columns(t.media_of(c), n, |i| map.media_frame(map.source_at(time(i))))
    } else {
        v.wave.columns(t.media_of(c), n, |i| time(i) + c.offset as f64)
    };
    let limits = Wave::limits(c, map, t.frames_of(c));
    let split = a.h >= 84.;
    let half = if split { a.h / 2. } else { a.h };
    let lit = !c.silent && !c.off;
    let ink = if lit { mix(hue, LIFT, 0.12) } else { FAINT };
    let core = mix(ink, LIFT, 0.3);
    let still = mix(VOID, hue, 0.3);
    for (ch, mid) in [(0, a.y + half / 2.), (2, a.y + a.h - half / 2.)] {
        if ch == 2 && !split {
            break;
        }
        let mid = d.py(mid);
        d.rect(vl, mid, vr - vl, uy, 0., mix(LANE, hue, 0.3));
        let room = half / 2. - 2.;
        let mut strips: Vec<(f32, f32, f32, bool)> = Vec::with_capacity(n);
        for (i, y) in columns.iter().enumerate() {
            let t0 = time(i);
            if t0 < limits.0 || t0 > limits.1 {
                continue;
            }
            let inside = (0. ..len).contains(&t0);
            let gain = if inside {
                c.shade((c.offset as f64 + t0.min(c.len as f64)) as u64)
            } else {
                1.
            };
            let (mut low, mut high) = (y[ch], y[ch + 1]);
            if !split {
                (low, high) = (low.min(y[2]), high.max(y[3]));
            }
            // Quiet material stays visible, as in the arrangement.
            let shape = |x: f32| (x * gain).abs().min(1.).powf(0.7).copysign(x);
            strips.push((
                a.x + i as f32 / d.sx,
                shape(high) * room,
                shape(low) * room,
                inside,
            ));
        }
        for part in strips.chunk_by(|p, q| p.3 == q.3) {
            let out = |scale: f32| -> Vec<(f32, f32)> {
                let up = part
                    .iter()
                    .map(|s| (s.0, mid - (s.1 * scale).max(uy * 0.5)));
                let down = part.iter().rev();
                up.chain(down.map(|s| (s.0, mid + uy - (s.2 * scale).min(-uy * 0.5))))
                    .collect()
            };
            if part.len() < 2 {
                continue;
            }
            let on = part[0].3;
            d.poly(&out(1.), if on { ink } else { still });
            if on && lit {
                d.poly(&out(0.45), core);
            }
        }
    }
    if v.wave.lane == Lane::Warp {
        fades(d, f, c, hue);
    }
    for (x, side) in [(l, 1.), (r, -1.)] {
        if x >= a.x - 1. && x <= a.x + a.w + 1. {
            let x = d.px(x);
            d.rect(
                x - if side < 0. { 2. * ux } else { 0. },
                a.y,
                2. * ux,
                a.h,
                0.,
                MID,
            );
            // A tab on the inside says the edge can be dragged.
            let grip = a.y + a.h / 2. - 9.;
            d.rect(if side > 0. { x } else { x - 5. }, grip, 5., 18., 1., MID);
        }
    }
    d.restore();
}
/// Outline of both fades in their shapes.
fn fades(d: &mut Draw<'_>, f: &Frame, c: &Clip, hue: u32) {
    let a = f.area;
    for (span, rise, shape) in [
        (c.fade_in, true, c.level.shape.0),
        (c.fade_out, false, c.level.shape.1),
    ] {
        if let Some((p, q)) = span.filter(|(p, q)| q > p) {
            let at = |s: u64| f.x(s as f64 - c.offset as f64);
            curve(
                d,
                (at(p), at(q)),
                (a.y, a.h),
                rise,
                shape,
                mix(hue, LIFT, 0.6),
            );
        }
    }
}
/// A fade drawn as the gain it applies.
pub(super) fn curve(
    d: &mut Draw<'_>,
    (l, r): (f32, f32),
    (y, h): (f32, f32),
    rise: bool,
    shape: Fade,
    ink: u32,
) {
    let n = if shape == Fade::Linear { 1 } else { 24 };
    let points: Vec<_> = (0..=n)
        .map(|i| {
            let p = i as f32 / n as f32;
            let g = shape.at(if rise { p } else { 1. - p });
            (l + (r - l) * p, y + h * (1. - g))
        })
        .collect();
    d.path(&points, 1.3, ink);
}

/// Onsets of the selected clip in the arrangement.
pub(super) fn ticks(
    d: &mut Draw<'_>,
    v: &View<'_>,
    c: &Clip,
    (l, r): (f32, f32),
    (y, h): (f32, f32),
    at: &dyn Fn(u64) -> f32,
) {
    let Some(map) = v.wave.map(c).filter(|_| v.wave.listened()) else {
        return;
    };
    let ux = d.unit().0;
    let mut last = l;
    for o in v.wave.onsets(&map) {
        let t = map.time_of(o as f64);
        if t < 0. {
            continue;
        }
        let x = d.px(at(c.offset + t as u64));
        if x > r {
            break;
        }
        // Too dense to tell apart is too dense to show.
        if x - last >= 5. {
            d.rect(x, y + h - 5., ux, 5., 0., TEXT);
            last = x;
        }
    }
}
/// Handles that set the fades of a clip, in the corners below its title.
pub(super) fn handles(
    d: &mut Draw<'_>,
    v: &View<'_>,
    axis: &Axis,
    (i, k): (usize, usize),
    c: &Clip,
    (y, h): (f32, f32),
    on: bool,
) {
    let (l, r) = (axis.at(c.start as f64), axis.at(c.end() as f64));
    let (fade_in, fade_out) = (Action::FadeIn(i, k), Action::FadeOut(i, k));
    let used = [
        Action::Clip(i, k),
        Action::Left(i, k),
        Action::Right(i, k),
        fade_in,
        fade_out,
    ];
    let near = used
        .iter()
        .any(|a| v.hover == Some(*a) || v.active == Some(*a));
    if !(on || near) || r - l < 44. || h < 18. {
        return;
    }
    let at = |f: u64| axis.at(c.start as f64 + f as f64 - c.offset as f64);
    let a = c.fade_in.map_or(l, |f| at(f.1)).clamp(l, r);
    let b = c.fade_out.map_or(r, |f| at(f.0)).clamp(l, r);
    for (action, x) in [(fade_in, a.max(l + 6.)), (fade_out, b.min(r - 7.))] {
        if x < axis.x + 4. || x > axis.x + axis.w - 4. {
            continue;
        }
        let hot = heat(v, action);
        let y = y + 1.;
        d.rect(x - 4., y, 9., 9., 1.5, INK);
        d.rect(x - 3., y + 1., 7., 7., 1., mix(MID, LIFT, hot));
        d.hit(action, x - 6., y - 1., 13., 12.);
    }
}
/// Bracket around clips that are selected together.
pub(super) fn extent(d: &mut Draw<'_>, v: &View<'_>, axis: &Axis, i: usize, (y, h): (f32, f32)) {
    let Some((_, a, b)) = v.wave.extent.filter(|e| e.0 == i) else {
        return;
    };
    let (ux, uy) = d.unit();
    let (l, r) = (d.px(axis.at(a as f64)), d.px(axis.at(b as f64)));
    let (l, r) = (l.max(axis.x - 4.), r.min(axis.x + axis.w + 4.));
    d.rect(l, y, r - l, 2. * uy, 0., TEXT);
    d.rect(l, y + h - 2. * uy, r - l, 2. * uy, 0., TEXT);
    d.rect(l, y, 2. * ux, h, 0., TEXT);
    d.rect(r - 2. * ux, y, 2. * ux, h, 0., TEXT);
}

/// Warp markers as flags, onsets as ticks.
fn markers(d: &mut Draw<'_>, v: &View<'_>, f: &Frame, a: Area, c: &Clip, map: &Warp) {
    let (ux, uy) = d.unit();
    let hot = heat(v, Action::Wave(Part::Markers));
    d.rect(a.x, a.y, a.w, a.h, 0., mix(STRIP_FACE, LIFT, hot * 0.04));
    d.rect(a.x, a.y + a.h - uy, a.w, uy, 0., INK);
    let below = f.area;
    d.clip(a.x, a.y, a.w, below.y + below.h - a.y);
    let len = c.len.max(map.len()) as f64;
    let pointed = v.wave.hover.map(|t| f.x(t));
    let warping = v.wave.lane == Lane::Warp;
    let mut last = f32::NEG_INFINITY;
    for o in v.wave.onsets(map) {
        let t = map.time_of(o as f64);
        let x = d.px(f.x(t));
        // One tick per few pixels is as many as can be told apart.
        if t < 0. || t > len || x < a.x || x > a.x + a.w || x - last < 3. * ux {
            continue;
        }
        last = x;
        let near = hot > 0. && pointed.is_some_and(|p| (p - x).abs() <= 6.);
        let ink = if near { TEXT } else { ONSET_NOTE };
        d.rect(x, a.y + 4., ux, a.h - 5., 0., ink);
        d.rect(x - ux, a.y + a.h - 4., 3. * ux, 3. * uy, 0., ink);
        if warping {
            d.rect(
                x,
                below.y,
                ux,
                below.h,
                0.,
                if near { ONSET_NEAR } else { ONSET },
            );
        }
    }
    let mut last = f32::NEG_INFINITY;
    for m in map.markers() {
        let x = d.px(f.x(m.1 as f64));
        let on = v.wave.marker == Some(m.0);
        if x < a.x - 8. || x > a.x + a.w + 8. || (!on && x - last < 2. * ux) {
            continue;
        }
        last = x;
        let near = hot > 0. && pointed.is_some_and(|p| (p - x).abs() <= 6.);
        let ink = if on || near { TEXT } else { HOT };
        if warping || on {
            d.rect(
                x,
                below.y,
                ux,
                below.h,
                0.,
                mix(LANE, ink, if on { 1. } else { 0.7 }),
            );
        }
        let m = x + ux / 2.;
        let flag = |g: f32| {
            [
                (m - 5. - g, a.y + 1. - g),
                (m + 5. + g, a.y + 1. - g),
                (m + 5. + g, a.y + 6. + g * 0.5),
                (m, a.y + 12. + g),
                (m - 5. - g, a.y + 6. + g * 0.5),
            ]
        };
        d.poly(&flag(1.), INK);
        d.poly(&flag(0.), ink);
    }
    d.restore();
}

/// The marked region with a brace at each end.
fn region(d: &mut Draw<'_>, v: &View<'_>, f: &Frame, a: Area, c: &Clip, hue: u32) {
    let (ux, uy) = d.unit();
    let hot = heat(v, Action::Wave(Part::Brace));
    d.rect(a.x, a.y, a.w, a.h, 0., TROUGH);
    let Some((p, q)) = c.brace else {
        return;
    };
    let at = |s: u64| f.x(s as f64 - c.offset as f64);
    let below = f.area;
    d.clip(a.x, a.y, a.w, below.y + below.h - a.y);
    let (l, r) = (d.px(at(p)), d.px(at(q)));
    let ink = if v.wave.looping {
        HOT
    } else {
        mix(hue, LIFT, 0.35)
    };
    let ink = mix(ink, LIFT, hot * 0.4);
    let y = d.py(a.y + a.h) - 4. * uy;
    d.rect(l, y, r - l, 3. * uy, 0., ink);
    for (x, dir) in [(l, 1.), (r, -1.)] {
        d.rect(
            if dir > 0. { x } else { x - 3. * ux },
            a.y + uy,
            3. * ux,
            a.h - 2. * uy,
            0.,
            ink,
        );
        d.rect(
            if dir > 0. { x } else { x - ux },
            below.y,
            ux,
            below.h,
            0.,
            mix(LANE, ink, 0.7),
        );
    }
    d.restore();
}

fn envelope(d: &mut Draw<'_>, v: &View<'_>, f: &Frame, c: &Clip, map: &Warp, hue: u32) {
    let a = f.area;
    let uy = d.unit().1;
    let lane = v.wave.lane;
    d.clip(a.x, a.y, a.w, a.h);
    let at = |value: f32| a.y + a.h * (1. - height(lane, value).clamp(0., 1.));
    let marks: &[(f32, &str)] = match lane {
        Lane::Pitch => &[(1200., "+12"), (0., "0"), (-1200., "-12")],
        _ => &[(2., "+6"), (1., "0 dB"), (0.5, "-6"), (0.25, "-12")],
    };
    for (value, label) in marks {
        let y = d.py(at(*value));
        let zero = matches!(*label, "0" | "0 dB");
        d.rect(a.x, y, a.w, uy, 0., if zero { LINE_BAR } else { LINE_HIGH });
        let w = d.measure(label, 9.) + 6.;
        d.rect(a.x + a.w - w, y - 12., w, 12., 0., LANE);
        d.right(a.x + a.w - 3., y - 6., 9., label, MID);
    }
    let points = v.wave.points(c, map);
    let ink = mix(hue, LIFT, 0.7);
    let rest = if lane == Lane::Gain { 1. } else { 0. };
    let (first, last) = match (points.first(), points.last()) {
        (Some(p), Some(q)) => (p.1, q.1),
        _ => (rest, rest),
    };
    let len = map.len() as f64;
    let mut line = vec![(f.x(0.), at(first))];
    line.extend(points.iter().map(|p| (f.x(p.0), at(p.1))));
    line.push((f.x(len), at(last)));
    d.path(&line, 3.5, INK);
    d.path(&line, 1.6, ink);
    for (i, p) in points.iter().enumerate() {
        let (x, y) = (f.x(p.0), at(p.1));
        if x < a.x - 8. || x > a.x + a.w + 8. {
            continue;
        }
        let on = v.wave.point == Some(i);
        d.circle(x, y, if on { 6. } else { 4.5 }, INK);
        d.circle(x, y, if on { 5. } else { 3.5 }, if on { TEXT } else { ink });
        if on {
            d.circle(x, y, 2., INK);
            let label = match lane {
                Lane::Pitch => told!("{number:+.2} st", number = p.1 / 100.),
                _ => decibels(p.1),
            };
            let w = d.measure(&label, 10.) + 10.;
            let x = (x + 9.).min(a.x + a.w - w - 2.);
            let y = (y - 20.).max(a.y + 2.);
            d.bezel(x, y, w, 16., 3., FAINT, WELL);
            d.text(x + 5., y + 8., 10., &label, TEXT);
        }
    }
    d.restore();
}

/// Edit cursor and playhead.
fn cursors(d: &mut Draw<'_>, v: &View<'_>, f: &Frame, ruler: Area, c: &Clip) {
    let a = f.area;
    let ux = d.unit().0;
    d.clip(a.x, ruler.y, a.w, a.y + a.h - ruler.y);
    let x = d.px(f.x(v.wave.cursor));
    // Dashed, so it is not taken for a marker or the playhead.
    let mut y = d.py(a.y);
    while y < a.y + a.h {
        d.rect(x, y, ux, 4., 0., TEXT);
        y += 8.;
    }
    d.poly(
        &[
            (x, ruler.y + ruler.h - 7.),
            (x + 6., ruler.y + ruler.h - 7.),
            (x, ruler.y + ruler.h - 1.),
        ],
        TEXT,
    );
    let t = v.cursor as f64 - c.start as f64;
    let x = d.px(f.x(t));
    let ink = if v.playing { HOT } else { mix(WELL, HOT, 0.65) };
    d.rect(x - ux, a.y, 3. * ux, a.h, 0., INK);
    d.rect(x, ruler.y + 9., ux, a.y + a.h - ruler.y - 9., 0., ink);
    let m = x + ux / 2.;
    d.poly(
        &[
            (m - 5., ruler.y + 1.),
            (m + 5., ruler.y + 1.),
            (m, ruler.y + 9.),
        ],
        ink,
    );
    d.restore();
}
/// What is being rendered or analyzed, how far it is, and the room it takes.
fn progress(d: &Draw<'_>, v: &View<'_>) -> Option<(String, u64, f32)> {
    let (doing, percent) = v.wave.progress()?;
    let label = if v.wave.working() {
        told!("{doing}  {percent}%   Esc cancels", doing, percent)
    } else {
        told!("{doing}  {percent}%", doing, percent)
    };
    let w = d.measure(&label, 10.) + 16.;
    Some((label, percent, w))
}
/// That, in the corner of the ruler.
pub(super) fn working(d: &mut Draw<'_>, v: &View<'_>, a: Area) {
    let Some((label, percent, w)) = progress(d, v) else {
        return;
    };
    let x = a.x + a.w - w;
    d.rect(x, a.y, w, a.h, 0., PANEL);
    d.text(x + 8., a.y + 8., 10., &label, TEXT);
    d.rect(x + 8., a.y + a.h - 3., w - 16., 2., 0., EDGE);
    d.rect(
        x + 8.,
        a.y + a.h - 3.,
        (w - 16.) * percent as f32 / 100.,
        2.,
        0.,
        HOT,
    );
}

/// Values and commands: what they do, what they are called, what is said beside
/// that, and whether they are lit.
pub fn rows(v: &View<'_>, c: &Clip, map: &Warp) -> [(Part, &'static str, String, bool); 18] {
    let style = map.style();
    let raw = style.mode == Mode::Raw;
    let pitch = if raw {
        // What the speed makes of it.
        let speed = map.source_len() as f64 / map.len().max(1) as f64;
        told!("{pitch:+.2} st", pitch = 12. * speed.log2())
    } else {
        told!("{map:+.2} st", map = map.cents() as f64 / 100.)
    };
    let onsets = if v.wave.listened() {
        told!("{sense}%  {onsets}", sense = style.sense, onsets = v.wave.onsets(map).len())
    } else {
        told!("{sense}%", sense = style.sense)
    };
    let tempo = match v.wave.tempo() {
        Some(t) => told!("{bpm:.1}", bpm = t.bpm),
        None if v.wave.listened() => say("None").into(),
        None => "…".into(),
    };
    let (option, filled, lit) = stretch::option(Some(map));
    let lane = match v.wave.lane {
        Lane::Warp => "Warp",
        Lane::Gain => "Gain",
        Lane::Pitch => "Pitch",
    };
    let go = |k: Key| Part::Do(k);
    let at = |k: Key| key_of(v, Action::Wave(Part::Do(k)));
    [
        (
            go(Key::Lane(1)),
            "Edit",
            say(lane).into(),
            v.wave.lane != Lane::Warp,
        ),
        (go(Key::Mode(1)), "Mode", say(style.mode.name()).into(), false),
        (
            Part::Knob(Knob::Gain),
            "Gain",
            decibels(c.level.gain),
            c.level.gain != 1.,
        ),
        (go(Key::Option(1)), option, filled, lit),
        (
            Part::Knob(Knob::Pan),
            "Pan",
            pan_name(c.level.pan),
            c.level.pan != 0.,
        ),
        (
            Part::Knob(Knob::Pitch),
            "Pitch",
            pitch,
            map.cents() != 0 && !raw,
        ),
        (Part::Knob(Knob::Sense), "Onsets", onsets, false),
        (go(Key::Grid(1)), "Grid", v.wave.grid_name(), false),
        (
            Part::Knob(Knob::Strength),
            "Strength",
            told!("{strength}%", strength = v.wave.strength),
            false,
        ),
        (go(Key::Quantize), "Quantize", at(Key::Quantize), false),
        (go(Key::Follow), "Follow", tempo, map.beats().is_some()),
        (
            go(Key::Slice(Slices::Onsets)),
            "Slice",
            at(Key::Slice(Slices::Onsets)),
            false,
        ),
        (
            go(Key::Reverse),
            "Reverse",
            at(Key::Reverse),
            map.reversed(),
        ),
        (
            go(Key::Kit(Slices::Onsets)),
            "Make kit",
            at(Key::Kit(Slices::Onsets)),
            false,
        ),
        (
            go(Key::Normalize(false)),
            "Normalize",
            at(Key::Normalize(false)),
            false,
        ),
        (
            go(Key::Consolidate),
            "Consolidate",
            at(Key::Consolidate),
            false,
        ),
        (go(Key::Loop), "Loop region", at(Key::Loop), v.wave.looping),
        (go(Key::Help), "Keys", at(Key::Help), false),
    ]
}
/// Two columns share the height there is.
fn pane(d: &mut Draw<'_>, v: &View<'_>, c: &Clip, map: &Warp, (x, y, w, h): (f32, f32, f32, f32)) {
    let rows = rows(v, c, map);
    let gap = 4.;
    let count = rows.len().div_ceil(2) as f32;
    let row = ((h - 10.) / count).min(30.);
    let cw = (w - gap) / 2.;
    for (n, (part, label, value, on)) in rows.into_iter().enumerate() {
        let cx = x + (n % 2) as f32 * (cw + gap);
        let cy = y + 5. + (n / 2) as f32 * row;
        let ch = row - 3.;
        let cw = match part == Part::Do(Key::Mode(1)) {
            true => cw - stretch::opener(d, v, (cx + cw, cy, ch)),
            false => cw,
        };
        let a = Action::Wave(part);
        if let Part::Knob(_) = part {
            // Values sit in a well, commands on a key.
            let hot = heat(v, a);
            let rim = if hot > 0. { FAINT } else { EDGE };
            d.bezel(cx, cy, cw, ch, 3., rim, mix(WELL, RAISED, hot));
        } else {
            key(d, cx, cy, cw, ch, on, LIT, heat(v, a));
        }
        let mid = cy + ch / 2.;
        let part = share(d, label, &value, (11., 11.), cw - 16., 6.);
        let most = if crate::lang::now().is_some() { cw - 22. - part } else { cw * 0.56 };
        let value = fit(d, &value, 11., most);
        let room = cw - 22. - d.measure(&value, 11.).min(most);
        let label = fit(d, label, 11., room);
        d.text(cx + 8., mid, 11., &label, TEXT);
        d.right(cx + cw - 8., mid, 11., &value, if on { HOT } else { MID });
        d.hit(a, cx, cy, cw, ch);
    }
}

fn help(d: &mut Draw<'_>, v: &View<'_>, w: f32, y: f32, h: f32) {
    let close = (
        Action::Wave(Part::Do(Key::Help)),
        ["audio.help", "audio.clear"],
    );
    roll::key_list(d, v, "Keys for audio clips", &KEYS, close, (0., w, y, h));
}

/// Status line text for the part under the pointer or in use.
pub(super) fn describe(v: &View<'_>, part: Part) -> String {
    let at = v
        .wave
        .hover
        .map_or(String::new(), |t| told!("{number:.3} s: ", number = t / RATE as f64));
    match part {
        Part::Ruler => say("Click or drag to move the playhead").into(),
        Part::Markers => at
            + lang::say("double-click adds a marker, drag a marker or onset to move it, right-click removes"),
        Part::Brace => {
            say("Drag to mark a region, its ends or middle to change it, right-click clears").into()
        }
        Part::Wave => match v.wave.lane {
            Lane::Warp => {
                at + lang::say("drag marks a region, double-click adds a marker, drag an edge to trim")
            }
            _ => at + lang::say("click adds a point, drag moves it, right-click removes it"),
        },
        Part::Bar => say("Drag to scroll").into(),
        Part::Keyboard => String::new(),
        Part::Knob(k) => lang::say(match k {
            Knob::Gain => "Clip gain: drag up or down",
            Knob::Pan => "Clip pan: drag up or down",
            Knob::Pitch => "Pitch: drag up or down",
            Knob::Sense => "Onset sensitivity: drag up or down",
            Knob::Strength => "How far quantizing moves onsets: drag up or down",
        })
        .into(),
        // The registry says what they do.
        Part::Do(_) => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::studio::commands;
    #[test]
    fn the_key_list_names_real_actions_and_leaves_none_out() {
        let map = crate::studio::keymap::Keymap::default();
        for (ids, label) in KEYS.iter().filter(|k| !k.0.is_empty()) {
            assert!(ids.iter().all(|id| !map.label(id).is_empty()), "{label}");
        }
        for c in &commands::registry().list {
            let here = c.context == commands::Context::Audio;
            let shown = KEYS.iter().any(|k| k.0.contains(&c.id.as_ref()));
            assert!(!here || shown || c.id == "audio.help", "{}", c.id);
        }
    }
}

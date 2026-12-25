// SPDX-License-Identifier: GPL-3.0-or-later
//! Gain and pan envelope editor. Shares the arrangement's time axis, so points
//! line up with the clips above.
use super::*;

/// Bar numbers above the graph, and clearance for points on its lower edge.
const HEADING: f32 = 20.;
const MARGIN: f32 = 9.;
const MODES: [&str; 4] = ["Read", "Touch", "Latch", "Write"];

/// One lane's envelope with the graph's vertical scale.
struct Envelope<'a> {
    points: &'a [(u64, f32)],
    hold: bool,
    pan: bool,
    y: f32,
    h: f32,
}
impl Envelope<'_> {
    /// Value at a frame, matching the audio engine.
    fn value(&self, frame: u64) -> f32 {
        let i = self.points.partition_point(|p| p.0 <= frame);
        let before = i.checked_sub(1).map(|k| self.points[k]);
        match (before, self.points.get(i)) {
            (Some((_, a)), _) if self.hold => a,
            (Some((x, a)), Some(&(z, b))) => a + (b - a) * ((frame - x) as f32 / (z - x) as f32),
            (Some((_, a)), _) => a,
            (_, Some(&(_, b))) => b,
            _ => self.rest(),
        }
    }
    /// What an empty lane does: unity gain, centre pan.
    fn rest(&self) -> f32 {
        if self.pan {
            0.
        } else {
            1.
        }
    }
    fn at(&self, value: f32) -> f32 {
        let t = if self.pan {
            (value + 1.) / 2.
        } else {
            value / 2.
        };
        self.y + self.h * (1. - t.clamp(0., 1.))
    }
    fn text(&self, value: f32) -> String {
        if self.pan {
            pan_text(value as f64)
        } else {
            db(value as f64)
        }
    }
    /// Points in view.
    fn seen(&self, axis: &Axis) -> &[(u64, f32)] {
        let end = axis.start + axis.span;
        let a = self.points.partition_point(|p| (p.0 as f64) < axis.start);
        let b = self.points.partition_point(|p| p.0 as f64 <= end);
        &self.points[a..b.max(a)]
    }
    /// Visible outline. Dense writes keep each column's extremes, so the cost
    /// follows the width of the graph and no peak is lost.
    fn trace(&self, axis: &Axis, density: f32) -> Vec<(f32, f32)> {
        let mut out = vec![(axis.x, self.at(self.value(axis.start as u64)))];
        let mut add = |x: f32, y: f32| {
            let last = out[out.len() - 1];
            if last != (x, y) {
                if self.hold {
                    out.push((x, last.1));
                }
                out.push((x, y));
            }
        };
        let place = |p: &(u64, f32)| (axis.at(p.0 as f64), self.at(p.1));
        let column = |x: f32| (x * density).floor();
        let mut rest = self.seen(axis);
        while let Some(p) = rest.first() {
            let (x, y) = place(p);
            let n = rest.partition_point(|q| column(place(q).0) <= column(x));
            let (group, more) = rest.split_at(n.max(1));
            add(x, y);
            if group.len() > 1 {
                let ys = group.iter().map(|q| place(q).1);
                let (low, high) = ys.fold((y, y), |(a, b), y| (a.min(y), b.max(y)));
                let (end, last) = place(&group[group.len() - 1]);
                add(x, low);
                add(x, high);
                add(end, last);
            }
            rest = more;
        }
        let end = (axis.start + axis.span) as u64;
        add(axis.x + axis.w, self.at(self.value(end)));
        out
    }
}

pub(super) fn draw(d: &mut Draw<'_>, v: &View<'_>, w: f32, y: f32, h: f32) {
    let Some((i, t)) = current(v) else {
        empty(d, w, y, h, "No track to automate yet", START);
        return;
    };
    let lane = &t.lane;
    let e = Envelope {
        points: if v.auto_pan {
            &lane.pan_curve
        } else {
            &lane.automation
        },
        hold: lane.stepped,
        pan: v.auto_pan,
        y: y + HEADING + MARGIN,
        h: h - HEADING - 2. * MARGIN,
    };
    let x = SIDE + 1. + HEAD;
    let axis = Axis {
        x,
        w: w - x,
        start: v.start as f64,
        span: v.span.max(1) as f64,
    };
    panel(d, v, &e, y, x - 58., h);
    graph(d, v, &e, &axis, (i, t), y, h);
}

// ---------------------------------------------------------------- controls

fn panel(d: &mut Draw<'_>, v: &View<'_>, e: &Envelope<'_>, y: f32, right: f32, h: f32) {
    let row = ((h - 14.) / 5.).min(38.);
    let kh = (row - 6.).min(27.);
    let (x, kx) = (14., 84.);
    let kw = right - kx;
    let at = |r: usize| y + 8. + r as f32 * row;
    for (r, title) in ["Curve", "Shape", "Mode", "Playhead", "Points"]
        .into_iter()
        .enumerate()
    {
        d.text(x, at(r) + kh / 2., 11., title, MID);
    }
    let box_ = (kx, kw, kh);
    choice(d, v, Action::AutoPan, ["Gain", "Pan"], e.pan, at(0), box_);
    let shape = ["Linear", "Hold"];
    choice(d, v, Action::AutoShape, shape, e.hold, at(1), box_);

    let mode = v.write_mode.min(MODES.len() - 1);
    let a = Action::WriteMode;
    key(d, kx, at(2), kw, kh, mode > 0, 0x4A1F1B, heat(v, a));
    let (cy, ink) = (at(2) + kh / 2., if mode > 0 { HOT } else { TEXT });
    d.text(kx + 12., cy, 11., MODES[mode], ink);
    // One lamp per mode shows how far the cycle has gone.
    for n in 0..MODES.len() {
        let c = if n == mode { ink } else { FAINT };
        let r = if n == mode { 3.5 } else { 2. };
        d.circle(right - 48. + n as f32 * 12., cy, r, c);
    }
    d.hit(a, kx, at(2), kw, kh);

    d.bezel(kx, at(3), kw, kh, 3., RULE, WELL);
    let cy = at(3) + kh / 2.;
    d.text(kx + 12., cy, 11., &e.text(e.value(v.cursor)), TEXT);
    d.right(right - 10., cy, 10., &bars(v, v.cursor), DIM);

    let (some, cy) = (!e.points.is_empty(), at(4) + kh / 2.);
    d.text(kx + 12., cy, 11., &e.points.len().to_string(), TEXT);
    let (a, cw) = (Action::AutoClear, kw / 2. - 2.);
    let cx = right - cw;
    let hot = if some { heat(v, a) } else { 0. };
    key(d, cx, at(4), cw, kh, false, RED, hot);
    let ink = if some { TEXT } else { FAINT };
    d.center(cx + cw / 2., cy, 11., "Clear all", ink);
    if some {
        d.hit(a, cx, at(4), cw, kh);
    }
}
/// Two-way switch. Only the other side takes a click, so it never flips back.
fn choice(
    d: &mut Draw<'_>,
    v: &View<'_>,
    a: Action,
    names: [&str; 2],
    second: bool,
    y: f32,
    (x, w, h): (f32, f32, f32),
) {
    let kw = w / 2. - 2.;
    for (n, name) in names.into_iter().enumerate() {
        let (on, kx) = ((n == 1) == second, x + n as f32 * (kw + 4.));
        let hot = if on { 0. } else { heat(v, a) };
        key(d, kx, y, kw, h, on, 0x4A1F1B, hot);
        if on {
            d.rect(kx + 5., y + 6., 3., h - 11., 1., HOT);
        } else {
            d.hit(a, kx, y, kw, h);
        }
        let ink = if on { HOT } else { TEXT };
        d.center(kx + kw / 2., y + h / 2., 11., name, ink);
    }
}

// ------------------------------------------------------------------- graph

fn graph(
    d: &mut Draw<'_>,
    v: &View<'_>,
    e: &Envelope<'_>,
    axis: &Axis,
    (i, t): (usize, &Track),
    y: f32,
    h: f32,
) {
    let (x, w, hue) = (axis.x, axis.w, color(i));
    let (top, tall) = (y + HEADING, h - HEADING);
    let hot = heat(v, Action::Curve);
    d.rect(x, y, w, HEADING, 0., PANEL);
    d.rect(x, top, w, tall, 0., WELL);

    // The lane's own clips sit behind the curve for timing.
    d.clip(x, top, w, tall);
    for c in &t.lane.clips {
        let (l, r) = (axis.at(c.start as f64), axis.at(c.end() as f64));
        let (l, r) = (l.max(x), r.min(x + w));
        if r <= l {
            continue;
        }
        let body = mix(WELL, hue, 0.09);
        d.rect(l, top, r - l, tall, 0., body);
        let ink = mix(body, hue, 0.13);
        waveform(d, axis, t, c, (l, r), e.y, e.h, ink, true);
    }
    let sections = v.session.sections();
    grid(d, axis, &sections, top, tall);
    d.restore();

    let scale = if e.pan {
        [1., 0.5, 0., -0.5, -1.]
    } else {
        [2., 1.5, 1., 0.5, 0.]
    };
    for value in scale {
        let (ly, rest) = (d.py(e.at(value)), value == e.rest());
        d.rect(x, ly, w, 1., 0., if rest { 0x5A5A61 } else { 0x2C2C31 });
        d.rect(x - 5., ly, 5., 1., 0., FAINT);
        let ink = if rest { TEXT } else { DIM };
        d.right(x - 8., ly + 0.5, 10., &e.text(value), ink);
    }
    heading(d, axis, &sections, y);
    d.rect(x - 1., y, 1., h, 0., INK);

    d.clip(x, top, w, tall);
    let at = axis.at(v.cursor as f64);
    if at >= x && at <= x + w {
        d.rect(d.px(at), top, 1., tall, 0., HOT);
    }
    let bright = mix(hue, 0xFFFFFF, 0.25 + hot * 0.25);
    let line = e.trace(axis, d.sx);
    d.path(&line, 4.5, INK);
    d.path(&line, 2., if e.points.is_empty() { MID } else { bright });
    // Dense writes read as a plain line. Handles return on zooming in.
    let seen = e.seen(axis);
    let near = |a: usize, b: usize| axis.px((seen[b].0 - seen[a].0) as f64) < 8.;
    for (n, p) in seen.iter().enumerate() {
        let (px, here) = (axis.at(p.0 as f64), p.0 == v.cursor);
        let crowded = n > 0 && near(n - 1, n) && (n + 1 == seen.len() || near(n, n + 1));
        if crowded && !here {
            continue;
        }
        let py = e.at(p.1);
        d.circle(px, py, 6.5, INK);
        d.circle(px, py, 5., if here { TEXT } else { bright });
        d.circle(px, py, 2.5, INK);
    }
    d.restore();
    if e.points.is_empty() {
        let text = "Click to add a point, then drag to shape the curve";
        let tw = d.measure(text, 11.) + 20.;
        let (cx, cy) = (x + w / 2., d.py(e.y + e.h * 0.75));
        d.bezel(cx - tw / 2., cy - 11., tw, 22., 4., EDGE, PANEL);
        d.center(cx, cy, 11., text, TEXT);
    }
    d.hit(Action::Curve, x, e.y, w, e.h);
}
/// Bar numbers, clear of each other and of the next section.
fn heading(d: &mut Draw<'_>, axis: &Axis, sections: &[Section], y: f32) {
    d.clip(axis.x, y, axis.w, HEADING);
    let mut clear = f32::NEG_INFINITY;
    lines(axis, sections, |i, l| {
        let whole = l.beat % l.bar == 0.;
        let t = if whole { HEADING } else { 4. };
        d.rect(l.x, y + HEADING - t, 1., t, 0., FAINT);
        if whole && l.x + 5. >= clear {
            let s = &sections[i];
            let bar = (s.bar + l.beat as u64 / s.meter.max(1) as u64).to_string();
            let end = l.x + 5. + d.measure(&bar, 10.);
            if end + 2. <= axis.at(until(sections, i)) {
                d.text(l.x + 5., y + 9., 10., &bar, MID);
                clear = end + 6.;
            }
        }
    });
    d.restore();
}

#[cfg(test)]
mod tests {
    use super::*;
    fn lane(points: &[(u64, f32)], hold: bool, pan: bool) -> Envelope<'_> {
        Envelope {
            points,
            hold,
            pan,
            y: 10.,
            h: 100.,
        }
    }
    const AXIS: Axis = Axis {
        x: 0.,
        w: 100.,
        start: 0.,
        span: 1000.,
    };
    #[test]
    fn values_follow_the_engine_and_the_scale_puts_the_maximum_on_top() {
        let points = [(100, 0.5), (300, 1.5)];
        let e = lane(&points, false, false);
        assert_eq!([0, 200, 900].map(|f| e.value(f)), [0.5, 1., 1.5]);
        assert_eq!([2., 1., 0.].map(|g| e.at(g)), [10., 60., 110.]);
        let e = lane(&points, true, false);
        assert_eq!([0, 299, 300].map(|f| e.value(f)), [0.5, 0.5, 1.5]);
        assert_eq!(lane(&[], false, false).value(5), 1.);
        let e = lane(&[], false, true);
        assert_eq!(e.value(5), 0.);
        assert_eq!([1., 0., -1.].map(|p| e.at(p)), [10., 60., 110.]);
    }
    #[test]
    fn outline_spans_the_view_holds_steps_and_keeps_dense_peaks() {
        let points = [(500, 2.), (600, 0.)];
        let line = lane(&points, true, false).trace(&AXIS, 1.);
        assert_eq!(line.first(), Some(&(0., 10.)));
        assert!(line.contains(&(60., 10.)) && line.contains(&(60., 110.)));
        assert_eq!(line.last(), Some(&(100., 110.)));
        let mut dense: Vec<_> = (0..1000).map(|n| (n, 1.)).collect();
        dense[555].1 = 2.;
        let line = lane(&dense, false, false).trace(&AXIS, 1.);
        assert!(line.len() <= 402);
        assert!(line.iter().any(|p| p.1 == 10.));
    }
}

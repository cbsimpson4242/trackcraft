// SPDX-License-Identifier: GPL-3.0-or-later
//! Pictures of the devices that measure and move: the tuner's needle and
//! strobe, what a pitch follower hears, a move in time, and the points of a
//! curve drawn by hand.
use super::*;

const NAMES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];
/// In tune, for the eye.
const TRUE_CENTS: f32 = 2.;

/// The note in the middle, a needle over fifty cents to either side, and the
/// strobe below, which stands still when the string is right.
pub(super) fn tuner(
    d: &mut Draw<'_>,
    v: &View<'_>,
    s: &Shown,
    p: &Plot,
    accent: u32,
    labels: bool,
) {
    let q = &s.module.params;
    let heard = s.tuning.as_ref().and_then(|t| t.now);
    let (w, h) = (p.r - p.l, p.b - p.t);
    let cx = (p.l + p.r) / 2.;
    let strobe = if labels { (h * 0.2).min(52.) } else { h * 0.18 };
    let bottom = p.b - strobe - 6.;
    // The scale lies on part of a wide circle.
    let r = (w * 0.62).min((bottom - p.t) * 1.35);
    let cy = p.t + r + if labels { 20. } else { 8. };
    let at = |cents: f32, r: f32| {
        let a = (cents.clamp(-50., 50.) / 50. * 42.).to_radians();
        (cx + r * a.sin(), cy - r * a.cos())
    };
    d.clip(p.l, p.t, w, bottom - p.t);
    for c in (-50..=50).step_by(if labels { 5 } else { 10 }) {
        let long = c % 25 == 0;
        let deep = if long { 12. } else { 6. };
        let (a, b) = (at(c as f32, r), at(c as f32, r - deep));
        let ink = if c == 0 {
            TEXT
        } else if long {
            MID
        } else {
            FAINT
        };
        d.line(a.0, a.1, b.0, b.1, if long { 2. } else { 1. }, ink);
        if long && labels {
            let t = at(c as f32, r + 10.);
            let text = if c == 0 { "0".into() } else { told!("{c:+}", c) };
            d.center(t.0, t.1, 9., &text, DIM);
        }
    }
    // The name of the note, as large as there is room below the needle.
    let size = ((bottom - p.t) * 0.3).clamp(14., 44.);
    let cents = heard.map_or(0., |x| x.cents);
    let good = heard.is_some() && cents.abs() <= TRUE_CENTS;
    let tone = if good { COLORS[5] } else { accent };
    if heard.is_some() {
        let inner = (cy - bottom + size * 1.35).min(r - 24.);
        let (a, b) = (at(cents, r - 14.), at(cents, inner));
        d.line(a.0, a.1, b.0, b.1, 3., tone);
        d.circle(a.0, a.1, 3.5, tone);
    }
    d.restore();
    let y = bottom - size * 0.75;
    match heard {
        Some(x) => {
            let name = NAMES[x.key.rem_euclid(12) as usize];
            let octave = (x.key.div_euclid(12) - 1).to_string();
            let wide = d.measure(name, size) + d.measure(&octave, size * 0.5);
            d.text(cx - wide / 2., y, size, name, TEXT);
            let at = cx - wide / 2. + d.measure(name, size) + 2.;
            d.text(at, y + size * 0.25, size * 0.5, &octave, MID);
            if labels {
                d.text(p.l, p.t + 7., 11., &told!("{hz:.2} Hz", hz = x.hz), TEXT);
                let off = told!("{cents:+.1} cents", cents);
                d.right(p.r - 4., p.t + 7., 11., &off, if good { tone } else { HOT });
                let word = match cents {
                    _ if good => "In tune",
                    c if c < 0. => "Too low",
                    _ => "Too high",
                };
                d.right(
                    p.r - 4.,
                    p.t + 22.,
                    10.,
                    word,
                    if good { tone } else { MID },
                );
            }
        }
        None => {
            let text = if v.playing {
                "Play one note"
            } else {
                "Play to tune"
            };
            d.center(cx, y, if labels { 14. } else { 10. }, text, DIM);
        }
    }
    if labels {
        let text = told!("A4 = {what:.1} Hz", what = q[0]);
        d.text(
            p.l,
            p.t + if heard.is_some() { 22. } else { 7. },
            10.,
            &text,
            DIM,
        );
        if q[1] >= 0.5 {
            d.center(cx, p.t + 7., 10., "Muted while tuning", HOT);
        }
    }
    // Three rows turn once, twice and four times with each cycle of the note.
    let top = d.py(p.b - strobe);
    let rows = if labels { 3 } else { 1 };
    let row = strobe / rows as f32;
    d.rect(p.l, top, w, strobe, 0., INK);
    d.clip(p.l, top, w, strobe);
    for k in 0..rows {
        let bars = 6. * (1 << k) as f32;
        let each = w / bars;
        let shift = heard.map_or(0., |x| x.phase * (1 << k) as f32).fract();
        let c = if heard.is_some() { tone } else { RAISED };
        let y = top + k as f32 * row;
        for i in -1..=bars as i32 {
            let x = p.l + (i as f32 + shift) * each;
            d.rect(x, y, each / 2., row - 1., 0., mix(INK, c, 0.8));
        }
    }
    d.restore();
}

/// What is heard, and what is played to it.
pub(super) fn follower(d: &mut Draw<'_>, s: &Shown, p: &Plot, labels: bool) {
    if !labels {
        return;
    }
    let name = |hz: f32| {
        let (key, cents) = crate::audio::sound::pitch::note(hz, 440.);
        let note = NAMES[key.rem_euclid(12) as usize];
        told!("{note}{key} {cents:+.0} c, {hz:.1} Hz", note, key = key.div_euclid(12) - 1, cents, hz)
    };
    let [heard, plays] = [s.levels[0], s.levels[1]];
    let text = if heard > 1. {
        told!("Hears {what}", what = name(heard))
    } else {
        say("Hears no pitch").into()
    };
    d.text(
        p.l + 4.,
        p.t + 8.,
        11.,
        &text,
        if heard > 1. { TEXT } else { DIM },
    );
    if plays > 1. {
        d.text(
            p.l + 4.,
            p.t + 23.,
            11.,
            &told!("Plays {what}", what = name(plays)),
            MID,
        );
    }
}

/// The chains of the split of hits and tones, each with a meter of the bass,
/// the middle and the treble that it gets.
pub(super) fn hits(
    d: &mut Draw<'_>,
    p: &Plot,
    parts: &[(String, usize)],
    s: &Shown,
    accent: u32,
    small: bool,
) {
    let (w, h) = (p.r - p.l, p.b - p.t);
    // The list needs a line for each chain, and the meter three more.
    let line = if h > 150. { 20. } else { 14. };
    let row = line * 4.;
    if small || h < row * 2. + 8. || w < 160. {
        return part_list(d, p, parts, &s.module, accent, small);
    }
    let top = d.py((p.t + p.b - row * 2. - 8.) / 2.);
    for (i, (name, count)) in parts.iter().enumerate().take(2) {
        let y = top + i as f32 * (row + 8.);
        let c = if i == 0 { accent } else { COOL };
        let middle = d.py(y + line / 2.);
        d.circle(p.l + 12., middle + 0.5, 3., c);
        d.text(p.l + 22., middle, 11., name, TEXT);
        let text = match count {
            0 => say("Untouched").into(),
            1 => say("1 device").into(),
            n => told!("{n} devices", n),
        };
        d.right(p.r - 4., middle, 11., &text, if *count > 0 { MID } else { DIM });
        for (k, name) in ["Low", "Mid", "High"].into_iter().enumerate() {
            let y = d.py(y + line * (k as f32 + 1.5));
            d.text(p.l + 22., y, 9., name, DIM);
            let (l, r) = (d.px(p.l + 52.), d.px(p.r - 4.));
            d.rect(l, y - 3., r - l, 6., 0., GRID);
            let part = (s.levels[i * 3 + k] / -crate::audio::sound::parted::FLOOR).clamp(0., 1.);
            d.rect(l, y - 3., d.px((r - l) * part), 6., 0., c);
        }
    }
}

/// Where envelopes, waves and keys have moved the cutoffs.
pub(super) fn cutoffs(d: &mut Draw<'_>, s: &Shown, p: &Plot) {
    let pair = s.module.kind == Kind::FilterPair;
    let mut mark = |hz: f32, c: u32| {
        if hz > 1. {
            let x = p.hz(hz.clamp(RANGE.0, RANGE.1));
            d.poly(&[(x - 5., p.b), (x, p.b - 8.), (x + 5., p.b)], c);
        }
    };
    if !pair {
        return mark(s.levels[1], HOT);
    }
    let on = |i: usize| s.handles.get(i).is_some_and(|h| h.on);
    for (i, c) in [(1, COOL), (0, HOT)] {
        if on(i) {
            mark(s.levels[i + 1], c);
        }
    }
}

/// A move in time: where the signal comes in, and where it goes out.
pub(super) fn offset(
    d: &mut Draw<'_>,
    p: &Plot,
    (moved, wanted, room): (f32, f32, f32),
    accent: u32,
    labels: bool,
) {
    let most = moved.abs().max(wanted.abs()).max(room).max(10.) * 1.15;
    let x = |ms: f32| p.x(0.5 + ms / most * 0.5);
    let step = [1f32, 2., 5., 10., 20., 50., 100., 200., 500., 1000., 2000.]
        .into_iter()
        .find(|s| most / s <= (p.r - p.l) / 2. / 44.)
        .unwrap_or(5000.);
    let count = (most / step) as i32;
    // What the look-ahead reaches.
    let (from, to) = (d.px(x(-room)), d.px(x(0.)));
    d.rect(from, p.t, to - from, p.b - p.t, 0., RAISED);
    for n in -count..=count {
        let at = d.px(x(n as f32 * step));
        d.rect(at, p.t, 1., p.b - p.t, 0., if n == 0 { ZERO } else { GRID });
        if labels {
            let text = match n {
                0 => say("0 ms").into(),
                n => told!("{what:+.0}", what = n as f32 * step),
            };
            d.center(at, p.b + 9., 9., &text, DIM);
        }
    }
    let half = (p.b - p.t) / 2.;
    // The same hit twice: as it came, and as it leaves.
    let mut hit = |y: f32, ms: f32, c: u32| {
        let tall = half * 0.62;
        let points: Vec<_> = (0..=60)
            .map(|i| {
                let t = i as f32 / 60.;
                let wave = (t * 38.).cos() * (-t * 5.).exp();
                (x(ms) + t * (p.r - p.l) * 0.16, y - wave * tall * 0.5)
            })
            .collect();
        let foot = d.px(x(ms));
        d.rect(foot, y - tall / 2., 1., tall, 0., c);
        d.path(&points, 1.6, c);
    };
    hit(p.t + half * 0.55, 0., MID);
    hit(p.t + half * 1.5, moved, accent);
    if !labels {
        return;
    }
    d.text(p.l + 4., p.t + 8., 10., "In", DIM);
    let words = match moved {
        m if m.abs() < 0.001 => say("Out, on time").into(),
        m if m < 0. => told!("Out, {what:.2} ms early", what = -m),
        m => told!("Out, {m:.2} ms late", m),
    };
    d.text(p.l + 4., p.b - 9., 10., &words, TEXT);
    if (wanted - moved).abs() > 0.01 {
        let why = if wanted < moved {
            "Raise Look-ahead to go further"
        } else {
            "As late as it can be"
        };
        d.right(p.r - 4., p.b - 9., 10., why, HOT);
    }
}

/// Points of the curve that is being drawn, each a small handle.
pub(super) fn points(d: &mut Draw<'_>, v: &View<'_>, s: &Shown, p: &Plot, accent: u32) {
    let second = usize::from(v.device.set >= contour::POINTS / contour::EACH);
    let first = second * contour::POINTS;
    let Picture::Response { range, .. } = &s.picture else {
        return;
    };
    let ink = if second == 1 { COLORS[0] } else { COOL };
    let gap = (p.r - p.l) / (contour::POINTS - 1) as f32;
    for (i, h) in s
        .handles
        .iter()
        .enumerate()
        .skip(first)
        .take(contour::POINTS)
    {
        let (x, y) = (
            d.px(p.hz(h.x)),
            d.py(p.y((h.y - range.0) / (range.1 - range.0))),
        );
        let part = Part::Handle(i);
        let held = v.device.grabbed() == Some(i);
        let hot = held || v.hover == Some(Action::Device(part));
        let chosen = v.device.param == contour::HEAD + i;
        let r = if hot || chosen { 5. } else { 3. };
        if chosen {
            d.circle(x, y, r + 2., TEXT);
        }
        d.circle(x, y, r + 1., INK);
        d.circle(x, y, r, if chosen { accent } else { ink });
        if chosen {
            let below = y < p.t + 26.;
            let place = match h.x {
                hz if hz >= 1000. => told!("{hz:.1}k", hz = hz / 1000.),
                hz => told!("{hz:.0}", hz),
            };
            let text = told!("{place} {what:+.1} dB", place, what = h.y);
            let wide = d.measure(&text, 9.) / 2. + 2.;
            let tx = x.clamp(p.l + wide, (p.r - wide).max(p.l + wide));
            d.center(tx, if below { y + 15. } else { y - 15. }, 9., &text, TEXT);
        }
        let wide = gap.min(16.);
        put(d, part, x - wide / 2., y - 9., wide, 18.);
    }
    let name = ["Curve A", "Curve B"][second];
    d.right(p.r - 4., p.t + 8., 10., name, ink);
}

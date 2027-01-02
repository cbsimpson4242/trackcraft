// SPDX-License-Identifier: GPL-3.0-or-later
//! What modules show beyond traces and knobs, and what is written around them.
use super::*;
use crate::{
    session::Rate,
    audio::modular::{key_name, rough, sixteen, spectrum, spoken, tuned, Picture, POINT},
    studio::patch::{frame_area, lines, text_area, Mark, BAR, CORNER, LINE_H},
};

/// Frames lie under everything else.
pub(super) fn frames(d: &mut Draw<'_>, c: &Canvas, p: &Patch, here: &Place) {
    for (i, f) in p.regions.iter().enumerate() {
        let a = frame_area(f);
        let (x, y) = here.at((a.x, a.y));
        let (w, h) = (a.w * here.z, a.h * here.z);
        let hue = color(f.colour as usize);
        let on = c.mark == Some(Mark::Frame(i));
        let warm = matches!(c.hover, Some(Spot::Frame(k) | Spot::Corner(k)) if k == i);
        d.wash(x, y, w, h, hue, 16);
        d.wash(
            x,
            y,
            w,
            BAR * here.z,
            hue,
            if on || warm { 110 } else { 70 },
        );
        frame(d, x, y, w, h, if on { TEXT } else { mix(hue, INK, 0.25) });
        // The corner that sizes it.
        let s = CORNER * here.z;
        let ink = if on || warm { TEXT } else { hue };
        for k in 1..=2 {
            let off = s * k as f32 / 2.8;
            d.line(x + w - off, y + h - 2., x + w - 2., y + h - off, 1., ink);
        }
        if here.z >= PLAIN && !f.title.is_empty() {
            let size = print(12., here.z);
            let title = fit_bold(d, &f.title, size, w - 14. * here.z);
            d.bold(x + 7. * here.z, y + BAR / 2. * here.z, size, &title, TEXT);
        }
    }
}
pub(super) fn texts(d: &mut Draw<'_>, c: &Canvas, p: &Patch, here: &Place) {
    for (i, r) in p.remarks.iter().enumerate() {
        let a = text_area(r);
        let (x, y) = here.at((a.x, a.y));
        let on = c.mark == Some(Mark::Text(i));
        let warm = c.hover == Some(Spot::Text(i));
        if on || warm {
            d.rect(
                x,
                y,
                a.w * here.z,
                a.h * here.z,
                4.,
                if on { MID } else { FAINT },
            );
            d.rect(
                x + 1.,
                y + 1.,
                a.w * here.z - 2.,
                a.h * here.z - 2.,
                3.,
                INK,
            );
        }
        if here.z < PLAIN && !r.large {
            // Too small to read: a line for each line.
            for (k, l) in lines(&r.text, r.large).iter().enumerate() {
                let w = (l.chars().count() as f32 * 6.4 * here.z).max(1.);
                let y = y + (5. + (k as f32 + 0.5) * LINE_H) * here.z;
                d.rect(x + 7. * here.z, d.py(y), w, 1., 0., FAINT);
            }
            continue;
        }
        let times = if r.large { 2.2 } else { 1. };
        let size = 12. * times * here.z;
        for (k, l) in lines(&r.text, r.large).iter().enumerate() {
            let y = y + (5. + (k as f32 + 0.5) * LINE_H * times) * here.z;
            if r.large {
                d.bold(x + 7. * here.z, y, size, l, TEXT);
            } else {
                d.text(x + 7. * here.z, y, size, l, MID);
            }
        }
    }
}

/// A drawn curve with its points, or a pad with its one.
#[allow(clippy::too_many_arguments)]
pub(super) fn curve(
    d: &mut Draw<'_>,
    n: &Node,
    (x, y, w, h): (f32, f32, f32, f32),
    z: f32,
    hue: u32,
    focus: Option<usize>,
    hover: Option<usize>,
) {
    d.bezel(x - 1., y - 1., w + 2., h + 2., 2., INK, WELL);
    let grey = mix(WELL, MID, 0.2);
    d.rect(x, d.py(y + h / 2.), w, 1., 0., grey);
    let Some(curve) = n.curve() else {
        // A pad.
        d.rect(d.px(x + w / 2.), y, 1., h, 0., grey);
        let (px, py) = (x + w * n.params[0], y + h * (1. - n.params[1]));
        d.rect(d.px(px), y, 1., h, 0., mix(hue, INK, 0.4));
        d.rect(x, d.py(py), w, 1., 0., mix(hue, INK, 0.4));
        let lit = focus.is_some() || hover.is_some();
        if lit {
            d.circle(px, py, 7. * z.max(0.6), TEXT);
        }
        d.circle(px, py, 5. * z.max(0.6), hue);
        return;
    };
    for k in 1..4 {
        d.rect(d.px(x + w * k as f32 / 4.), y, 1., h, 0., grey);
    }
    let count = ((w / 2.) as usize).clamp(24, 240);
    let at = |t: f32, level: f32| (x + w * t, y + h * (0.5 - level * 0.48));
    let mut line: Vec<(f32, f32)> = vec![];
    for k in 0..curve.count() - 1 {
        // Edges stay edges: each line begins and ends at its points.
        let (a, b) = (curve.place(k), curve.place(k + 1));
        line.push(at(a.0, a.1));
        let steps = (((b.0 - a.0) * count as f32) as usize).max(1);
        let inner = (1..steps).map(|i| a.0 + (b.0 - a.0) * i as f32 / steps as f32);
        line.extend(inner.map(|t| at(t, curve.read(t))));
        if curve.holds(k) {
            line.push(at(b.0, a.1));
        }
    }
    let end = curve.place(curve.count() - 1);
    line.push(at(end.0, end.1));
    d.path(&line, (1.6 * z).max(1.), mix(hue, TEXT, 0.25));
    // Where the points hold and loop, on an envelope.
    if n.kind == Kind::DrawnEnv && n.params[3] > 0. {
        let mark = |d: &mut Draw<'_>, k: f32| {
            let k = (k as usize).clamp(1, curve.count()) - 1;
            let px = at(curve.place(k).0, 0.).0;
            d.rect(d.px(px), y, 2., h, 0., HOT);
        };
        let later = [1, 2].map(|i| n.params[n.params.len() - i]);
        let (hold, from) = (n.params[4] + later[1], n.params[5] + later[0]);
        mark(d, hold);
        if n.params[3] > 1. {
            mark(d, from.min(hold));
        }
    }
    for k in 0..curve.count() {
        let q = curve.place(k);
        let (px, py) = at(q.0, q.1);
        let r = 3.2 * z.max(0.6);
        let on = focus.map(|i| i / POINT) == Some(k);
        if on || hover == Some(k) {
            d.circle(px, py, r + 3., TEXT);
            d.circle(px, py, r + 1.6, INK);
        }
        d.circle(px, py, r, hue);
    }
}

/// Two signals over each other, or the frequencies of up to four.
pub(super) fn picture(
    d: &mut Draw<'_>,
    n: &Node,
    shown: Option<&Picture>,
    (x, y, w, h): (f32, f32, f32, f32),
    z: f32,
) {
    let grey = mix(WELL, MID, 0.2);
    let small = z >= READ;
    let size = print(8., z);
    let inks = [0, 2, 3, 5].map(|k| mix(color(k), TEXT, 0.2));
    if n.kind == Kind::Tuner {
        return needle(d, n, shown, (x, y, w, h), z);
    }
    if n.kind == Kind::TwinScope {
        let (high, up) = (n.params[1], n.params[2] > 0.);
        d.rect(
            x,
            d.py(if up { y + h - 2. } else { y + h / 2. }),
            w,
            1.,
            0.,
            grey,
        );
        for k in 1..4 {
            d.rect(d.px(x + w * k as f32 / 4.), y, 1., h, 0., grey);
        }
        for (points, ink) in shown
            .iter()
            .flat_map(|p| p.points[..2].iter().zip(inks))
            .rev()
        {
            if points.iter().all(|v| *v == 0.) {
                continue;
            }
            // As many points as there are places for them.
            let step = (points.len() as f32 / w.max(1.)).max(1.);
            let count = (points.len() as f32 / step) as usize;
            let line: Vec<_> = (0..count)
                .map(|i| {
                    let v = points[(i as f32 * step) as usize] / high;
                    let v = v.clamp(-1., 1.);
                    let py = if up {
                        y + h - 2. - v.max(0.) * (h - 4.)
                    } else {
                        y + h / 2. - v * (h / 2. - 2.)
                    };
                    (x + (w - 1.) * i as f32 / (count.max(2) - 1) as f32, py)
                })
                .collect();
            d.path(&line, 1.3, ink);
        }
        if small {
            let time = n.kind.info().params[0].show(n.params[0]);
            d.right(x + w - 4., y + h - 7. * z, size, &time, DIM);
        }
        return;
    }
    // From 20 Hz to 20 kHz, an octave as wide as any other.
    let floor = n.params[0];
    let at = |hz: f32| x + w * (hz / 20.).log2() / 1000f32.log2();
    for (hz, name) in [(100., "100"), (1000., "1k"), (10000., "10k")] {
        d.rect(d.px(at(hz)), y, 1., h, 0., grey);
        if small {
            d.text(at(hz) + 3. * z, y + h - 7. * z, size, name, DIM);
        }
    }
    for (points, ink) in shown.iter().flat_map(|p| p.points.iter().zip(inks)).rev() {
        if points.iter().all(|v| *v == 0.) {
            continue;
        }
        let bins = spectrum(points);
        let per = crate::session::RATE as f32 / 2. / bins.len() as f32;
        let mut line: Vec<(f32, f32)> = vec![];
        let mut last = f32::MIN;
        for (k, level) in bins.iter().enumerate().skip(1) {
            let hz = k as f32 * per;
            if !(20. ..=20000.).contains(&hz) {
                continue;
            }
            let level = level + n.params[1] * (hz / 1000.).log2();
            let q = (at(hz), y + 2. + (h - 4.) * (level / floor).clamp(0., 1.));
            // Many bins fall on one column at the top. The highest shows.
            match line.last_mut() {
                Some(p) if q.0 - last < 1. => p.1 = p.1.min(q.1),
                _ => {
                    last = q.0;
                    line.push(q);
                }
            }
        }
        d.path(&line, 1.3, ink);
    }
}

/// A value in the unit that it is meant in.
pub(super) fn in_unit(unit: f32, v: f32) -> String {
    match unit as u8 {
        0 => told!("{v:.3}", v),
        1 => told!("{number:.1}%", number = v * 100.),
        2 if v == 0. => say("-inf dB").into(),
        2 => told!("{level:.1} dB", level = 20. * v.abs().log10()),
        // One is a kilohertz, as the pitch tools have it.
        3 => told!("{number:.1} Hz", number = v * 1000.),
        4 => {
            let key = v * 12. + 60.;
            let cents = ((key - key.round()) * 100.).round();
            told!("{key_name} {cents:+.0}", key_name = key_name(key.round()), cents)
        }
        5 => told!("{number:+.2} st", number = v * 12.),
        _ if v > 0.5 => say(crate::lang::twice::arm::IS_OPEN).into(),
        _ => say("Closed").into(),
    }
}

/// The note, a needle over fifty cents to either side, and how many it is off.
fn needle(
    d: &mut Draw<'_>,
    n: &Node,
    shown: Option<&Picture>,
    (x, y, w, h): (f32, f32, f32, f32),
    z: f32,
) {
    let heard = shown.and_then(|p| {
        let get = |c: usize| p.points[c].first().copied().unwrap_or(0.);
        // Nothing has been heard at all, or a note that is over by now.
        (get(0) != 0. || get(2) > 0.).then(|| (get(0), get(2) > 0.))
    });
    let grey = mix(WELL, MID, 0.35);
    let line = y + h * 0.56;
    let at = |cents: f32| x + w / 2. + cents.clamp(-50., 50.) / 50. * (w / 2. - 10. * z);
    for c in (-50..=50).step_by(10) {
        let tall = if c % 50 == 0 { 9. * z } else { 5. * z };
        let ink = if c == 0 { MID } else { grey };
        d.rect(d.px(at(c as f32)), line, 1., tall, 0., ink);
    }
    d.rect(at(-50.), d.py(line), at(50.) - at(-50.), 1., 0., grey);
    if z < READ {
        return;
    }
    let Some((pitch, now)) = heard else {
        d.center(
            x + w / 2.,
            y + h * 0.28,
            print(10., z),
            "Play one note",
            DIM,
        );
        return;
    };
    let (key, cents) = tuned(pitch, n.params[0]);
    let good = cents.abs() <= 2.;
    let ink = match (now, good) {
        (false, _) => DIM,
        (_, true) => mix(color(5), TEXT, 0.2),
        _ => HOT,
    };
    d.center(
        x + w / 2.,
        y + h * 0.28,
        print(20., z),
        key_name(key as f32),
        ink,
    );
    let hz = 261.625_58 * 2f32.powf(pitch);
    d.text(
        x + 6. * z,
        y + 9. * z,
        print(8.5, z),
        &told!("{hz:.1} Hz", hz),
        DIM,
    );
    let off = told!("{cents:+.1} cents", cents);
    d.right(x + w - 6. * z, y + 9. * z, print(8.5, z), &off, ink);
    let px = at(cents);
    d.poly(
        &[
            (px, line + 1.),
            (px - 5. * z, line + 13. * z),
            (px + 5. * z, line + 13. * z),
        ],
        ink,
    );
}
/// How loud a filter lets every frequency through, from 20 Hz to 20 kHz and 24
/// dB either way.
pub(super) fn response(
    d: &mut Draw<'_>,
    n: &Node,
    (x, y, w, h): (f32, f32, f32, f32),
    z: f32,
    hue: u32,
    own: Rate,
) {
    const MOST: f32 = 24.;
    let grey = mix(WELL, MID, 0.2);
    let small = z >= READ;
    let at = |hz: f32| x + w * (hz / 20.).log2() / 1000f32.log2();
    for (hz, name) in [(100., "100"), (1000., "1k"), (10000., "10k")] {
        d.rect(d.px(at(hz)), y, 1., h, 0., grey);
        if small {
            d.text(at(hz) + 3. * z, y + h - 7. * z, print(8., z), name, DIM);
        }
    }
    let up = |db: f32| y + h / 2. - db.clamp(-MOST, MOST) / MOST * (h / 2. - 2.);
    d.rect(x, d.py(up(0.)), w, 1., 0., mix(WELL, MID, 0.4));
    let p = &n.params;
    let set = [p[0], p[1], p[2]];
    let mouth = (n.kind == Kind::Vowel).then(|| spoken::Drawn::new(p, own.f32()));
    let count = (w / 2.).clamp(16., 200.) as usize;
    let line: Vec<_> = (0..=count)
        .map(|i| {
            let t = i as f32 / count as f32;
            let hz = 20. * 1000f32.powf(t);
            let gain = match (n.kind.rough(), &mouth) {
                (Some(model), _) => {
                    let [re, im] = rough::response(model, hz, [p[0], p[1], p[3]], own);
                    re.hypot(im)
                }
                (_, Some(mouth)) => mouth.gain(hz),
                _ => sixteen::response(p[3] as usize, hz, set, own.f32()),
            };
            (x + (w - 1.) * t, up(20. * gain.max(1e-6).log10()))
        })
        .collect();
    d.path(&line, 1.6, mix(hue, LIFT, 0.25));
}

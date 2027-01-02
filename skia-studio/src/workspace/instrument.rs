// SPDX-License-Identifier: GPL-3.0-or-later
//! Instrument pages: the usual cards of controls, and beside them pictures
//! made from the same settings that the engine plays.
use super::*;
use crate::{
    session::Rate,
    audio::instruments::{
        dsp::{response, Adsr, Slow},
        parts_picture, pictures, Kind, Patch, PADS,
    },
    studio::{InstrumentPage as Page, Shown},
};

const BANK: usize = 16;
const GAP: f32 = 10.;

/// Which picture goes with a card.
#[derive(Clone, Copy, PartialEq)]
enum Picture {
    Wave(usize),
    Filter,
    Envelope(&'static str),
    Lfo(&'static str),
    Matrix,
    Drawbars,
    Motion,
    Cloud,
    Window,
    Hit,
}
fn pictures_of(p: &Patch, groups: &'static [&'static str]) -> Vec<Picture> {
    let mut out = vec![];
    for g in groups {
        let next = match *g {
            "osc" | "osc1" | "more" => Picture::Wave(1),
            "osc2" => Picture::Wave(2),
            "op1_bend" => Picture::Wave(1),
            "op2_bend" => Picture::Wave(2),
            "op3_bend" => Picture::Wave(3),
            "op4_bend" => Picture::Wave(4),
            "filter" => Picture::Filter,
            "lfo1" | "lfo2" => Picture::Lfo(g),
            "low" => Picture::Drawbars,
            "to1" | "to2" | "to3" | "to4" if p.kind == Kind::Fm => Picture::Matrix,
            "motion" => Picture::Motion,
            "grains" => Picture::Cloud,
            "spray" => Picture::Window,
            "hit" => Picture::Hit,
            g if g.ends_with("_env") && !g.starts_with("group") => Picture::Envelope(g),
            _ => continue,
        };
        if !out.contains(&next) {
            out.push(next);
        }
    }
    out
}

pub(super) fn draw(d: &mut Draw<'_>, v: &View<'_>, s: &Shown<'_>, w: f32, y: f32, h: f32) {
    let accent = hue(v, v.selected);
    let pictures = pictures_of(s.patch, s.groups);
    let whole = !matches!(s.page, Page::Settings(_) | Page::Presets);
    let share = match s.page {
        Page::Pads | Page::PadStretch => 0.27,
        Page::Zones | Page::ZoneStretch => 0.32,
        Page::Mixer => 0.76,
        Page::Map => 0.62,
        Page::Wave => 0.62,
        Page::Slices => 0.42,
        Page::Setup => 0.,
        // Two oscillators have one more card beside the picture.
        Page::Waves if s.patch.kind == Kind::Wavetable => 0.3,
        Page::Waves => 0.42,
        _ if pictures.is_empty() => 0.,
        _ => 0.26,
    };
    let side = ((w - 24.) * share).round();
    let left = if side > 0. { w - side - GAP } else { w };
    cards(d, v, left, y, h);
    if side <= 0. {
        return;
    }
    let (x, y, h) = (
        left - 2.,
        y + 8.,
        if whole { h - 16. } else { row_height(v, h).1 },
    );
    if whole {
        match s.page {
            Page::Pads | Page::PadStretch => pads(d, v, s, x, y, side, h, accent),
            Page::Map => sampler::map(d, v, s, (x, y, side, h), accent),
            Page::Wave => sampler::wave(d, v, s, (x, y, side, h), accent, true),
            Page::Slices => slices::page(d, v, s, (x, y, side, h), accent),
            Page::Mixer => sampler::mixer(d, v, s, (x, y, side, h), accent),
            Page::Waves => waves::stack(d, v, s, (x, y, side, h), accent),
            _ => zones(d, v, s, x, y, side, h, accent),
        }
        return;
    }
    let n = pictures.len() as f32;
    let each = (h - 6. * (n - 1.)) / n;
    for (i, picture) in pictures.iter().enumerate() {
        let y = y + i as f32 * (each + 6.);
        let area = (x, y, side, each);
        match picture {
            Picture::Motion => sampler::motion_of(d, s, area, accent),
            Picture::Cloud => sampler::cloud(d, s, area, accent),
            Picture::Window => sampler::window(d, s.patch, area, accent),
            Picture::Hit => sampler::hit(d, s, area, accent),
            picture => {
                paint(d, s.patch, *picture, area, (accent, v.session.chosen));
                if matches!(picture, Picture::Wave(_)) && s.patch.draws() {
                    curves::opener(d, v, x + side - 3., y + 1.);
                }
            }
        }
    }
}

pub(super) type Area = (f32, f32, f32, f32);
/// Framed picture with a title and a note on the right. Returns the inside.
pub(super) fn frame(d: &mut Draw<'_>, (x, y, w, h): Area, title: impl Show, note: &str) -> Area {
    let title = &title.said();
    screen(d, x, y, w, h);
    d.bold(x + 8., y + 10., 10., title, MID);
    let room = w - 24. - d.measure_bold(title, 10.);
    let note = fit(d, known(note), 10., room);
    d.right(x + w - 8., y + 10., 10., &note, DIM);
    (x + 8., y + 20., w - 16., h - 26.)
}
/// A curve over the width of an area, with values from 0 to 1.
pub(super) fn trace(
    d: &mut Draw<'_>,
    (x, y, w, h): Area,
    accent: u32,
    fill: bool,
    f: impl Fn(f32) -> f32,
) {
    let n = w.max(2.) as usize;
    let mut line: Vec<_> = (0..=n)
        .map(|i| {
            let t = i as f32 / n as f32;
            (x + w * t, y + h * (1. - f(t).clamp(0., 1.)))
        })
        .collect();
    if fill {
        let mut body = line.clone();
        body.extend([(x + w, y + h), (x, y + h)]);
        d.poly(&body, mix(WELL, accent, 0.16));
    }
    d.path(&line, 1.8, accent);
    line.clear();
}
/// The parts synth, as its own modules show it.
fn part(d: &mut Draw<'_>, p: &Patch, picture: Picture, area: Area, accent: u32) {
    let show = |id: &str| {
        let layout = p.kind.layout();
        let at = layout.find(id).unwrap_or(0);
        layout.param(at).show(p.at(at))
    };
    // Between two of the points that are there.
    let along = |all: &[f32], t: f32| {
        let at = t.clamp(0., 1.) * (all.len() - 1) as f32;
        let i = (at as usize).min(all.len() - 2);
        all[i] + (all[i + 1] - all[i]) * (at - i as f32)
    };
    match picture {
        Picture::Wave(_) => {
            let further = p.get("more.type").unwrap_or(0.) > 0.;
            let id = if further { "more.type" } else { "osc.type" };
            let name = show(id);
            // The button for the curve window stands at the other end.
            let area = match p.draws() {
                true => frame(d, area, &name, ""),
                false => frame(d, area, "Oscillator", &name),
            };
            let (x, y, w, h) = area;
            d.rect(x, y + h / 2., w, 1., 0., LINE_ZERO);
            let wave = parts_picture::cycle(p);
            let top = wave.iter().fold(1f32, |a, x| a.max(x.abs()));
            let line = |t| 0.5 + 0.46 * along(&wave, t) / top;
            trace(d, area, accent, false, line);
        }
        Picture::Filter => {
            let area = frame(d, area, show("filter.type"), "Before envelope and keys");
            let all = parts_picture::response(p);
            let gain = |f: f32| along(&all, f / parts_picture::HERTZ / (all.len() - 1) as f32);
            let cutoff = p.get("filter.cutoff").unwrap_or(0.);
            curve(d, area, accent, cutoff, gain);
        }
        Picture::Envelope(g) => {
            let filter = g == "filter_env";
            let title = ["Amp envelope", "Filter envelope"][usize::from(filter)];
            let all = parts_picture::outline(p, filter);
            let area = frame(d, area, title, &told!("{seconds:.2} s", seconds = all.seconds));
            if let Some(up) = all.up {
                let (x, y, w, h) = area;
                d.rect(x + w * up, y, 1., h, 0., LINE_MID);
            }
            trace(d, area, accent, true, |t| along(&all.levels, t));
        }
        _ => {}
    }
}
/// How loud a note is from its start to its end, without words.
pub(super) fn small(d: &mut Draw<'_>, l: &crate::session::Lane, area: Area, accent: u32) {
    let Some(q) = &l.sequence else { return };
    let (adsr, held) = match &q.patch {
        Some(p) if p.kind == Kind::Parts => {
            let all = parts_picture::outline(p, false).levels;
            let last = all.len() - 1;
            return trace(d, area, accent, true, |t| {
                all[((t * last as f32).round() as usize).min(last)]
            });
        }
        Some(p) => (pictures::envelope(p, "amp_env"), 0.25),
        None => {
            let ms = |v: u16| f32::from(v).max(1.) / 1000.;
            let fs = crate::session::RATE as f32;
            let adsr = Adsr {
                attack: ms(q.attack) * fs,
                sustain: 1.,
                release: ms(q.release) * fs,
                ..Adsr::default()
            };
            (adsr, 0.4)
        }
    };
    let on = adsr.attack + adsr.hold + adsr.decay;
    let all = (on + adsr.release) / (1. - held);
    let up = all * held + on;
    trace(d, area, accent, true, |t| {
        let at = t * all;
        if at < up {
            adsr.level(at)
        } else {
            adsr.sustain * crate::audio::instruments::dsp::fall((at - up) / adsr.release)
        }
    });
}
fn paint(d: &mut Draw<'_>, p: &Patch, picture: Picture, area: Area, (accent, own): (u32, Rate)) {
    if p.kind == Kind::Parts {
        return part(d, p, picture, area, accent);
    }
    let get = |id: String| p.get(&id).unwrap_or(0.);
    match picture {
        Picture::Wave(i) => {
            let title = match p.kind {
                Kind::Phase => told!("Operator {i}", i),
                _ => told!("Oscillator {i}", i),
            };
            let note = match p.kind {
                Kind::Wavetable if p.waves[i - 1].is_some() => p.waves[i - 1]
                    .as_ref()
                    .map_or(String::new(), |w| w.name.clone()),
                Kind::Wavetable => {
                    let id = format!("osc{i}.table");
                    let layout = p.kind.layout();
                    let at = layout.find(&id).unwrap_or(0);
                    layout.param(at).show(p.at(at))
                }
                _ => say("One cycle").into(),
            };
            let area = frame(d, area, &title, &note);
            let (x, y, w, h) = area;
            d.rect(x, y + h / 2., w, 1., 0., LINE_ZERO);
            if p.waves.get(i - 1).is_some_and(Option::is_some) {
                let place = p.get(&format!("osc{i}.position")).unwrap_or(0.) / 100.;
                let wave = pictures::stack(p, i, &[place], 257).swap_remove(0);
                let at = |t: f32| wave[(t * 256.) as usize % wave.len()];
                trace(d, area, accent, false, |t| 0.5 + 0.46 * at(t));
                return;
            }
            trace(d, area, accent, false, |t| {
                0.5 + 0.46 * pictures::cycle(p, i, t)
            });
        }
        Picture::Filter => filter(d, p, area, accent, own),
        Picture::Envelope(g) => {
            let ms = |id: &str| get(format!("{g}.{id}"));
            let title = match g {
                "amp_env" => "Amp envelope",
                "filter_env" => "Filter envelope",
                "bend_env" => "Bend envelope",
                "pitch_env" => "Pitch envelope",
                _ => "Envelope",
            };
            let adsr = pictures::envelope(p, g);
            // A held stretch in the middle, a quarter of all.
            let on = adsr.attack + adsr.hold + adsr.decay;
            let all = (on + adsr.release) / 0.75;
            let up = all * 0.25 + on;
            let long = (ms("attack") + ms("decay") + ms("release")) / 1000.;
            let area = frame(d, area, title, &told!("{long:.2} s", long));
            let (x, y, w, h) = area;
            for at in [adsr.attack, on, up] {
                d.rect(x + w * at / all, y, 1., h, 0., LINE_MID);
            }
            trace(d, area, accent, true, |t| {
                let at = t * all;
                if at < up {
                    adsr.level(at)
                } else {
                    adsr.sustain * crate::audio::instruments::dsp::fall((at - up) / adsr.release)
                }
            });
            // Where each part ends.
            for (at, level) in [(adsr.attack, 1.), (on, adsr.sustain), (up, adsr.sustain)] {
                d.circle(x + w * at / all, y + h * (1. - level), 3., TEXT);
            }
        }
        Picture::Lfo(g) => {
            let slow = Slow {
                shape: get(format!("{g}.shape")) as usize,
                rate: 1. / 1000.,
                restart: true,
                fade: 0.,
                beats: 0.,
            };
            let layout = p.kind.layout();
            let show = |id: &str| {
                let at = layout.find(&format!("{g}.{id}")).unwrap_or(0);
                layout.param(at).show(p.at(at))
            };
            let note = match get(format!("{g}.clock")) {
                0. => show("rate"),
                _ => show("clock"),
            };
            let title = if g == "lfo1" { "LFO 1" } else { "LFO 2" };
            let area = frame(d, area, title, &note);
            let (x, y, w, h) = area;
            d.rect(x, y + h / 2., w, 1., 0., LINE_ZERO);
            trace(d, area, accent, false, |t| 0.5 + 0.44 * slow.at(t * 3.));
        }
        Picture::Matrix => matrix(d, p, area, accent),
        Picture::Drawbars => drawbars(d, p, area, accent),
        // These need more than the settings.
        Picture::Motion | Picture::Cloud | Picture::Window | Picture::Hit => {}
    }
}
fn filter(d: &mut Draw<'_>, p: &Patch, area: Area, accent: u32, own: Rate) {
    let get = |id: &str| p.get(id).unwrap_or(0.);
    let (mode, cutoff) = (get("filter.mode") as usize, get("filter.cutoff"));
    let resonance = get("filter.resonance") / 100.;
    let area = frame(d, area, "Filter", "Before envelope and keys");
    let open = mode <= 1 && cutoff >= 20_000.;
    let gain = |f: f32| {
        if open {
            1.
        } else {
            response(mode, cutoff, resonance, f, own)
        }
    };
    curve(d, area, accent, cutoff, gain);
}
/// Gain over frequency, with a dot at the cutoff.
fn curve(
    d: &mut Draw<'_>,
    (x, y, w, h): Area,
    accent: u32,
    cutoff: f32,
    gain: impl Fn(f32) -> f32,
) {
    let h = h - 10.;
    let place = |f: f32| x + w * (f / 20.).ln() / 1000f32.ln();
    // From +24 dB at the top to -48 dB.
    let level = |g: f32| ((20. * g.max(1e-6).log10() + 48.) / 72.).clamp(0., 1.);
    for (f, label) in [(100., "100"), (1_000., "1k"), (10_000., "10k")] {
        d.rect(place(f), y, 1., h, 0., LINE_LOW);
        d.center(place(f), y + h + 6., 9., label, DIM);
    }
    d.rect(x, y + h * (1. - 48. / 72.), w, 1., 0., GROOVE);
    trace(d, (x, y, w, h), accent, true, |t| {
        level(gain(20. * 1000f32.powf(t)))
    });
    let at = place(cutoff.clamp(20., 20_000.));
    let top = y + h * (1. - level(gain(cutoff)));
    d.circle(at, top, 4.5, WELL);
    d.circle(at, top, 3.5, TEXT);
}
/// Who moves whom. Columns are sources, rows are targets.
fn matrix(d: &mut Draw<'_>, p: &Patch, area: Area, accent: u32) {
    let (x, y, w, h) = frame(d, area, "Modulation", "Column into row");
    let (cw, rh) = ((w - 16.) / 4., (h - 14.) / 4.);
    for i in 0..4 {
        let (cx, ry) = (x + 16. + i as f32 * cw, y + 14. + i as f32 * rh);
        d.center(cx + cw / 2., y + 6., 9., (i + 1).to_string(), DIM);
        d.center(x + 6., ry + rh / 2., 9., (i + 1).to_string(), DIM);
        for j in 0..4 {
            let depth = p.get(&format!("to{}.from{}", i + 1, j + 1)).unwrap_or(0.);
            let cx = x + 16. + j as f32 * cw;
            let face = mix(POPUP, accent, depth / 100.);
            d.bezel(cx + 1., ry + 1., cw - 3., rh - 3., 2., EDGE, face);
            if depth > 0. && rh >= 14. {
                let ink = ink_on(face);
                d.center(cx + cw / 2., ry + rh / 2., 9., &told!("{depth:.0}", depth), ink);
            }
        }
    }
}
fn drawbars(d: &mut Draw<'_>, p: &Patch, area: Area, accent: u32) {
    let (x, y, w, h) = frame(d, area, "Drawbars", "3 dB each step");
    let cw = w / 9.;
    // The colours that these bars have on the instrument.
    const CAPS: [u32; 9] = [WOOD, WOOD, IVORY, IVORY, EBONY, IVORY, EBONY, EBONY, IVORY];
    for (i, cap) in CAPS.into_iter().enumerate() {
        let value = p.at(i);
        let cx = x + (i as f32 + 0.5) * cw;
        let len = (h - 22.) * value / 8.;
        d.rect(cx - 1.5, y, 3., h - 14., 1., ROD);
        d.rect(cx - 3., y, 6., len + 1., 1., mix(WELL, accent, 0.7));
        d.rect(cx - cw * 0.35, y + len, cw * 0.7, 9., 2., cap);
        d.center(cx, y + h - 4., 10., &told!("{value}", value), TEXT);
    }
}
#[allow(clippy::too_many_arguments)]
fn pads(d: &mut Draw<'_>, v: &View<'_>, s: &Shown<'_>, x: f32, y: f32, w: f32, h: f32, c: u32) {
    let first = s.pad / BANK * BANK;
    let (gw, gh) = (w / 4., h / 4.);
    for i in 0..BANK {
        let pad = first + i;
        if pad >= PADS {
            break;
        }
        // The first pad is at the bottom left, as on the hardware.
        let (px, py) = (x + (i % 4) as f32 * gw, y + (3 - i / 4) as f32 * gh);
        let a = Action::Cell(pad);
        let (on, hot) = (pad == s.pad, heat(v, a));
        let name = s.patch.pad_name(pad);
        let resting = s.patch.pad_off(pad);
        let base = if name.is_some() && !resting {
            mix(PANEL, c, 0.3)
        } else {
            WELL
        };
        let rim = if on { TEXT } else { EDGE };
        let face = mix(base, LIFT, hot * 0.16 + if on { 0.08 } else { 0. });
        let (bw, bh) = (gw - 4., gh - 4.);
        d.bezel(px, py, bw, bh, 4., rim, face);
        let ink = if name.is_some() && !resting {
            TEXT
        } else {
            DIM
        };
        // The smallest pads only show their key. Names that somebody gave may
        // be cut, those of the sounds only get smaller.
        let room = bw - 12.;
        let label = name.as_deref().unwrap_or(say("Empty"));
        let given = s.patch.pads.get(pad).is_some_and(|p| !p.name.is_empty());
        let (label, size) = if given && room >= d.measure(own("Wm…"), 11.) {
            (fit(d, own(label), 11., room), 11.)
        } else {
            let size = largest(11., |s| d.measure(own(label), s) <= room);
            let whole = d.measure(own(label), size) <= room;
            (if whole { label.into() } else { String::new() }, size)
        };
        d.text(px + 7., py + bh / 2. - 5., size, &label, ink);
        let key = key_name(s.patch.key_of(pad));
        d.text(
            px + 7.,
            py + bh / 2. + 9.,
            9.,
            &key,
            match (on, name.is_some()) {
                (true, _) => TEXT,
                (_, true) => MID,
                _ => DIM,
            },
        );
        let choke = s
            .patch
            .get(&format!("pad{:02}.choke", pad + 1))
            .unwrap_or(0.);
        if resting {
            d.right(px + bw - 6., py + bh / 2. + 9., 9., "Off", MID);
        } else if choke > 0. && bw > 74. {
            d.right(
                px + bw - 6.,
                py + bh / 2. + 9.,
                9.,
                &told!("Choke {choke}", choke),
                MID,
            );
        }
        d.hit(a, px, py, bw, bh);
    }
}
#[allow(clippy::too_many_arguments)]
fn zones(d: &mut Draw<'_>, v: &View<'_>, s: &Shown<'_>, x: f32, y: f32, w: f32, h: f32, c: u32) {
    let p = s.patch;
    let upper = (h * 0.55).round();
    let count = p.zones.len();
    let note = match count {
        0 => say("Drop samples or a folder here").into(),
        1 => say("1 zone").into(),
        n => told!("{n} zones", n),
    };
    let map = frame(d, (x, y, w, upper), "Keys and velocities", &note);
    let (mx, my, mw, mh) = (map.0, map.1, map.2, map.3 - 10.);
    let (kw, vh) = (mw / 128., mh / 127.);
    for octave in 0..11 {
        let kx = mx + octave as f32 * 12. * kw;
        d.rect(kx, my, 1., mh, 0., LINE_LOW);
        if octave % 2 == 1 {
            d.text(kx + 2., my + mh + 6., 9., key_name(octave * 12), DIM);
        }
    }
    let order = (0..count).filter(|i| *i != s.zone).chain([s.zone]);
    for i in order {
        let Some(z) = p.zones.get(i) else { continue };
        let on = i == s.zone;
        let a = Action::Cell(i);
        let (zx, zw) = (mx + z.low as f32 * kw, (z.high - z.low + 1) as f32 * kw);
        let top = my + (127 - z.loud) as f32 * vh;
        let zh = (z.loud - z.soft + 1) as f32 * vh;
        let base = mix(WELL, c, if on { 0.6 } else { 0.28 });
        let face = mix(base, LIFT, heat(v, a) * 0.2);
        d.bezel(
            zx,
            top,
            zw.max(2.),
            zh.max(2.),
            0.,
            if on { TEXT } else { mix(WELL, c, 0.7) },
            face,
        );
        if on {
            let root = mx + (z.root as f32 + 0.5) * kw;
            d.rect(root, top, 1., zh, 0., HOT);
        }
        d.hit(a, zx, top, zw.max(3.), zh.max(3.));
    }
    let lower = (x, y + upper + 6., w, h - upper - 6.);
    let Some((z, media)) = p
        .zones
        .get(s.zone)
        .and_then(|z| Some((z, s.bank.get(z.sample as usize)?)))
    else {
        let area = frame(d, lower, "Sample", "");
        d.center(
            area.0 + area.2 / 2.,
            area.1 + area.3 / 2.,
            11.,
            "No sample yet",
            DIM,
        );
        return;
    };
    let (wx, wy, ww, wh) = frame(d, lower, "Sample", &z.name);
    let all = media.frames.max(1) as f32;
    let at = |f: u64| wx + ww * f as f32 / all;
    if let Some((a, b)) = z.repeat {
        d.rect(at(a), wy, at(b) - at(a), wh, 0., mix(WELL, c, 0.2));
        let fade = at(b) - at(b - z.fade);
        d.poly(
            &[(at(b) - fade, wy + wh), (at(b), wy), (at(b), wy + wh)],
            mix(WELL, c, 0.4),
        );
    }
    let columns = ww.max(1.) as usize;
    let peaks = &media.peaks;
    // Quiet samples fill the picture too.
    let top = peaks.iter().fold(0.01f32, |x, y| x.max(*y));
    for i in 0..columns {
        let span = |k: usize| k * peaks.len() / columns;
        let (a, b) = (span(i), span(i + 1).max(span(i) + 1).min(peaks.len()));
        let peak = peaks
            .get(a..b)
            .unwrap_or(&[])
            .iter()
            .fold(0f32, |x, y| x.max(*y));
        let tall = (peak / top * wh).max(1.);
        let place = wx + i as f32;
        let inside = (at(z.start)..=at(z.end)).contains(&place);
        let ink = if inside { c } else { GROOVE };
        d.rect(place, wy + (wh - tall) / 2., 1., tall, 0., ink);
    }
    for f in [z.start, z.end] {
        d.rect(at(f).min(wx + ww - 1.), wy, 1., wh, 0., TEXT);
    }
    for f in z.repeat.into_iter().flat_map(|r| [r.0, r.1]) {
        d.rect(at(f).min(wx + ww - 1.), wy, 1., wh, 0., HOT);
    }
}
/// Footer text for a pad or zone under the pointer.
pub(super) fn describe(v: &View<'_>, i: usize) -> String {
    let Some(s) = &v.instrument else {
        return String::new();
    };
    match s.page {
        Page::Pads | Page::Mixer | Page::PadStretch => {
            let key = key_name(s.patch.key_of(i));
            let name = s.patch.pad_name(i).unwrap_or(say("Empty").into());
            told!(
                "Pad {number} on {key}: {name}. Click to hear, drop a sample to use it",
                number = i + 1,
                key,
                name
            )
        }
        _ => s.patch.zones.get(i).map_or(String::new(), |z| {
            let keys = told!("{key_name} to {key_name2}", key_name = key_name(z.low), key_name2 = key_name(z.high));
            told!(
                "{name}, keys {keys}, velocities {soft} to {loud}",
                name = z.name,
                keys,
                soft = z.soft,
                loud = z.loud
            )
        }),
    }
}

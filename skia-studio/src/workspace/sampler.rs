// SPDX-License-Identifier: GPL-3.0-or-later
//! Pictures of the sampler and the drums: zones over keys and velocities, a
//! waveform with its markers, grains around the playhead, the shape of a drum
//! hit, and the strips of the pad mixer. All are made from the settings that
//! the engine plays.
use super::{
    instrument::{frame, trace, Area},
    *,
};
use crate::{
    audio::instruments::{motion, pad_place, pictures, Patch, Way, Zone, MUTE, PADS, SOLO},
    session::stretch::Mode,
    studio::{
        sampler::{Fader, Mark, Part, Side},
        Shown,
    },
};

/// Pads of one bank, as many strips as there is room for.
const BANK: usize = 16;

fn act(part: Part) -> Action {
    Action::Sampler(part)
}
fn black(key: u8) -> bool {
    matches!(key % 12, 1 | 3 | 6 | 8 | 10)
}

// -------------------------------------------------------------------- map

/// Zones with handles on their edges, and a keyboard below them.
pub(super) fn map(d: &mut Draw<'_>, v: &View<'_>, s: &Shown<'_>, area: Area, c: u32) {
    let p = s.patch;
    let note = match p.zones.get(s.zone) {
        None => say("Drop samples or a folder here").to_string(),
        Some(z) => {
            let keys = told!("{key_name} to {key_name2}", key_name = key_name(z.low), key_name2 = key_name(z.high));
            let root = key_name(z.root);
            told!(
                "{keys}  •  Root {root}  •  Velocity {soft} to {loud}",
                keys,
                root,
                soft = z.soft,
                loud = z.loud
            )
        }
    };
    let (x, y, w, h) = frame(d, area, "Zones", &note);
    let keys = 26f32.min(h * 0.2);
    let side = 26.;
    let (mx, my, mw, mh) = (x + side, y, w - side, h - keys - 4.);
    let (kw, vh) = (mw / 128., mh / 127.);
    d.hit(act(Part::Map), mx, my, mw, mh);
    for octave in 0..11 {
        let kx = mx + octave as f32 * 12. * kw;
        d.rect(kx, my, 1., mh, 0., RULE);
    }
    for velocity in [1, 32, 64, 96, 127] {
        let vy = my + (127 - velocity) as f32 * vh;
        d.rect(mx, vy, mw, 1., 0., RULE);
        d.right(
            mx - 5.,
            vy.clamp(my + 5., my + mh - 4.),
            9.,
            velocity.to_string(),
            DIM,
        );
    }
    let count = p.zones.len();
    for i in (0..count).filter(|i| *i != s.zone).chain([s.zone]) {
        let Some(z) = p.zones.get(i) else { continue };
        zone(d, v, z, i, i == s.zone, (mx, my, kw, vh), c);
        // Those that are worked on together have a frame inside.
        if s.sight.chosen.contains(&i) {
            let (zx, zw) = (mx + z.low as f32 * kw, (z.high - z.low + 1) as f32 * kw);
            let zy = my + (127 - z.loud) as f32 * vh;
            let zh = (z.loud - z.soft + 1) as f32 * vh;
            if zw > 6. && zh > 6. {
                let (l, t, r, b) = (zx + 2., zy + 2., zx + zw - 3., zy + zh - 3.);
                d.elbow(&[(l, t), (r, t), (r, b), (l, b), (l, t)], 1., HOT);
            }
        }
    }
    // The key that plays each sample as it was recorded, on the keyboard.
    let ky = my + mh + 4.;
    let chosen = p.zones.get(s.zone);
    for key in 0..128u8 {
        let kx = mx + key as f32 * kw;
        let held = chosen.is_some_and(|z| (z.low..=z.high).contains(&key));
        let base = if black(key) { BLACK_KEY } else { WHITE_KEY };
        let face = if held { mix(base, c, 0.45) } else { base };
        let tall = if black(key) { keys * 0.62 } else { keys };
        d.rect(kx, ky, kw, tall, 0., face);
        if black(key) {
            d.rect(kx, ky + tall, kw, keys - tall, 0., WHITE_KEY);
        }
    }
    for key in (0..128u8).step_by(12).filter(|_| kw * 12. > 30.) {
        let kx = mx + key as f32 * kw;
        d.text(kx + 2., ky + keys - 6., 9., key_name(key), INK_KEY);
    }
    d.hit(act(Part::Keys), mx, ky, mw, keys);
    if let Some(z) = chosen {
        let rx = mx + (z.root as f32 + 0.5) * kw;
        d.poly(
            &[(rx - 5., ky + 1.), (rx + 5., ky + 1.), (rx, ky + 9.)],
            HOT,
        );
        d.hit(act(Part::Root(s.zone as u16)), rx - 6., ky - 5., 12., 15.);
    }
    if let Some((since, key)) = s.sight.heard.filter(|h| h.0 < 0.6) {
        let kx = mx + key as f32 * kw;
        d.wash(kx, my, kw, mh, c, (110. * (1. - since / 0.6)) as u8);
    }
}
fn zone(
    d: &mut Draw<'_>,
    v: &View<'_>,
    z: &Zone,
    i: usize,
    on: bool,
    (mx, my, kw, vh): (f32, f32, f32, f32),
    c: u32,
) {
    let n = i as u16;
    let a = act(Part::Zone(n));
    let (x, w) = (mx + z.low as f32 * kw, (z.high - z.low + 1) as f32 * kw);
    let y = my + (127 - z.loud) as f32 * vh;
    let h = ((z.loud - z.soft + 1) as f32 * vh).max(2.);
    let face = mix(WELL, c, if on { 0.43 } else { 0.24 });
    let face = mix(face, TEXT, heat(v, a) * 0.16);
    let rim = if on { TEXT } else { mix(WELL, c, 0.7) };
    d.bezel(x, y, w.max(2.), h, 0., rim, face);
    // Edges that fade are cut off at a slant.
    let [low, high, soft, loud] = z.fades.map(f32::from);
    let shade = mix(WELL, c, 0.12);
    for (from, wide) in [(x, low * kw), (x + w, -high * kw)] {
        if wide != 0. {
            d.glaze(&[(from, y), (from + wide, y), (from, y + h)], shade, 0.8);
        }
    }
    for (from, tall) in [(y + h, -soft * vh), (y, loud * vh)] {
        if tall != 0. {
            d.glaze(&[(x, from), (x, from + tall), (x + w, from)], shade, 0.8);
        }
    }
    if h > 14. && w > 34. {
        let name = fit(d, &z.name, 10., w - 10.);
        d.text(x + 5., y + 9., 10., &name, if on { TEXT } else { MID });
    }
    d.hit(a, x, y, w.max(3.), h.max(3.));
    if !on {
        return;
    }
    let root = mx + (z.root as f32 + 0.5) * kw;
    d.rect(root, y, 1., h, 0., HOT);
    // Handles reach a little beyond the edge, so that thin zones have them.
    let (side, cap) = ((w * 0.25).clamp(2., 6.), (h * 0.25).clamp(2., 6.));
    for (part, hx, hy, hw, hh) in [
        (Side::Low, x - 4., y + cap, 4. + side, h - 2. * cap),
        (Side::High, x + w - side, y + cap, 4. + side, h - 2. * cap),
        (Side::Loud, x + side, y - 4., w - 2. * side, 4. + cap),
        (Side::Soft, x + side, y + h - cap, w - 2. * side, 4. + cap),
    ] {
        let a = act(Part::Edge(n, part));
        let lit = mix(TEXT, HOT, heat(v, a) * 2.);
        let (cx, cy) = (hx + hw / 2., hy + hh / 2.);
        match part {
            Side::Low => d.rect(x - 1., cy - 8., 3., 16., 1., lit),
            Side::High => d.rect(x + w - 2., cy - 8., 3., 16., 1., lit),
            Side::Loud => d.rect(cx - 8., y - 1., 16., 3., 1., lit),
            Side::Soft => d.rect(cx - 8., y + h - 2., 16., 3., 1., lit),
        }
        d.hit(a, hx, hy, hw.max(4.), hh.max(4.));
    }
}

// --------------------------------------------------------------- waveform

struct Marker {
    mark: Mark,
    at: u64,
    label: String,
    color: u32,
    /// Where along its line the handle is, from the top.
    low: bool,
}
fn markers(z: &Zone) -> Vec<Marker> {
    let mut out = vec![];
    let mut add = |mark: Mark, label: &str, color: u32, low: bool| {
        if let Some(at) = mark.at(z) {
            out.push(Marker {
                mark,
                at,
                label: label.into(),
                color,
                low,
            });
        }
    };
    for i in 0..z.marks.len() {
        add(Mark::Slice(i as u16), &(i + 2).to_string(), MID, true);
    }
    if !z.bounce {
        add(Mark::Fade, say("Fade"), RED, true);
    }
    add(Mark::LoopStart, say("Loop"), HOT, true);
    add(Mark::LoopEnd, say("Loop end"), HOT, true);
    add(Mark::Start, say("Start"), TEXT, false);
    add(Mark::End, say("End"), TEXT, false);
    out
}
/// The part of a sample that is on show with every marker of its zone. `whole`
/// is what lies above it for getting around. Without handles it is a picture
/// for another page.
pub(super) fn wave(
    d: &mut Draw<'_>,
    v: &View<'_>,
    s: &Shown<'_>,
    area: Area,
    c: u32,
    handles: bool,
) {
    let z = s.patch.zones.get(s.zone);
    let media = z.and_then(|z| s.bank.get(z.sample as usize));
    let (Some(z), Some(media)) = (z, media) else {
        let (x, y, w, h) = frame(d, area, "Sample", "");
        let text = "Drop samples or a folder here";
        d.center(x + w / 2., y + h / 2., 11., text, DIM);
        return;
    };
    let all = media.frames.max(1);
    let (from, len) = if handles { s.sight.view } else { (0, all) };
    let shown = len as f64 / RATE as f64;
    let note = match handles {
        true => told!("{name}  •  {shown:.3} s on show", name = z.name, shown),
        false => z.name.clone(),
    };
    let (x, mut y, w, mut h) = frame(d, area, "Sample", &note);
    if handles {
        let tall = 12.;
        overview(d, media, (x, y, w, tall), (from, len), all, c);
        (y, h) = (y + tall + 5., h - tall - 5.);
        d.hit(act(Part::Wave), x, y, w, h);
    }
    let at = |f: u64| x + (f as f64 - from as f64) as f32 / len as f32 * w;
    let inside = |f: u64| (from..=from + len).contains(&f);
    let middle = y + h / 2.;
    // The part that repeats, and where it blends into its beginning.
    if let Some((a, b)) = z.repeat {
        let (l, r) = (at(a).max(x), at(b).min(x + w));
        d.rect(l, y, r - l, h, 0., mix(WELL, c, 0.16));
        if z.fade > 0 && inside(b) {
            let l = at(b - z.fade).max(x);
            d.poly(&[(l, y + h), (r, y), (r, y + h)], mix(WELL, c, 0.32));
        }
    }
    if !handles {
        slices::on_wave(d, v, s, (x, y, w, h), &at, c);
    }
    d.clip(x, y, w, h);
    let (cx, columns) = (w.max(1.) as usize, s.sight.columns);
    // Quiet samples fill the picture as well.
    let own = |f: &mut dyn FnMut(usize, f32, f32)| {
        let fine = handles || s.sight.view == (0, all);
        if fine && !columns.is_empty() {
            for i in 0..cx {
                let k = |i: usize| i * columns.len() / cx;
                let part = &columns
                    [k(i).min(columns.len() - 1)..k(i + 1).max(k(i) + 1).min(columns.len())];
                let ends = part
                    .iter()
                    .fold((0f32, 0f32), |(l, h), p| (l.min(p.0), h.max(p.1)));
                f(i, ends.0, ends.1);
            }
        } else {
            let peaks = &media.peaks;
            for i in 0..cx {
                let k = |i: usize| i * peaks.len() / cx;
                let part = peaks.get(k(i)..k(i + 1).max(k(i) + 1).min(peaks.len()));
                let top = part.unwrap_or(&[]).iter().fold(0f32, |a, b| a.max(*b));
                f(i, -top, top);
            }
        }
    };
    let mut top = 0.02f32;
    own(&mut |_, l, r| top = top.max(-l).max(r));
    let live = mix(c, TEXT, 0.12);
    let mut bars = vec![];
    own(&mut |i, l, r| bars.push((i, l / top, r / top)));
    for (i, low, high) in bars {
        let px = x + i as f32;
        let f = from + (len as f64 * i as f64 / w as f64) as u64;
        let ink = match (z.start..=z.end).contains(&f) {
            true => live,
            false => FAINT,
        };
        let (a, b) = (middle - high * h * 0.47, middle - low * h * 0.47);
        d.rect(px, a, 1., (b - a).max(1.), 0., ink);
    }
    d.restore();
    d.rect(x, middle, w, 1., 0., RULE);
    for m in markers(z).iter().filter(|m| inside(m.at)) {
        let px = at(m.at).min(x + w - 1.);
        let a = act(Part::Mark(m.mark));
        let chosen = handles && s.sight.mark == m.mark;
        let ink = if chosen {
            m.color
        } else {
            mix(WELL, m.color, 0.75)
        };
        d.rect(px, y, if chosen { 2. } else { 1. }, h, 0., ink);
        if !handles {
            continue;
        }
        let wide = d.measure(&m.label, 9.) + 8.;
        let left = if px + wide > x + w { px - wide } else { px };
        let ty = if m.low { y + h - 13. } else { y };
        let face = mix(ink, TEXT, heat(v, a) * 0.4);
        d.rect(left, ty, wide, 13., 2., face);
        d.text(left + 4., ty + 6.5, 9., &m.label, ink_on(face));
        d.hit(a, px - 4., y + 13., 9., h - 26.);
        d.hit(a, left, ty, wide, 13.);
    }
    // The pitch of each slice, where one was found.
    let mut free = x;
    for (a, b) in z.slices() {
        let Some(cents) = z.tone(a, b) else { continue };
        let (l, r) = (at(a).max(x), at(b).min(x + w));
        let root = ((cents + 50) / 100).min(127);
        let off = cents as i32 - root as i32 * 100;
        let long = match off {
            0 => key_name(root as u8),
            n => told!("{key_name} {n:+}", key_name = key_name(root as u8), n),
        };
        let fits = |t: &String| d.measure(t, 9.) + 6. <= r - l;
        let text = [long, key_name(root as u8)].into_iter().find(|t| fits(t));
        if let Some(text) = text.filter(|_| l >= free) {
            let wide = d.measure(&text, 9.);
            let ty = if handles { y + 22. } else { y + 8. };
            d.rect(l + 2., ty - 6., wide + 4., 12., 2., WELL);
            d.text(l + 4., ty, 9., &text, HOT);
            free = l + wide + 6.;
        }
    }
    if handles && inside(s.sight.cursor) {
        let px = at(s.sight.cursor).min(x + w - 1.);
        d.rect(px, y, 1., h, 0., RED);
        d.poly(&[(px - 4., y), (px + 5., y), (px + 0.5, y + 6.)], RED);
    }
    // Where the sound that was started here is by now.
    if let Some((since, key)) = s.sight.heard {
        if let Some(f) = playhead(s.patch, z, since, key, v) {
            if inside(f) && f <= z.end {
                d.rect(at(f), y, 1., h, 0., TEXT);
            }
        }
    }
}
/// The frame that is heard some seconds after a key, by the settings that the
/// engine uses. Bends and modulators may take it elsewhere.
fn playhead(p: &Patch, z: &Zone, since: f32, key: u8, v: &View<'_>) -> Option<u64> {
    // Slices play one at a time, and which of them only the engine knows.
    if z.pick != Default::default() && !z.marks.is_empty() {
        return None;
    }
    let get = |id: &str| p.get(id).unwrap_or(0.) as f64;
    let len = (z.end - z.start) as f64;
    let rate = match z.way {
        Way::Repitch => {
            let up = key as f64 - z.root as f64 + z.cents as f64 / 100. + get("play.tune");
            (up / 12.).exp2()
        }
        _ => {
            let speed = match z.way {
                Way::Stretched if z.style().mode == Mode::Raw => {
                    let up = key as f64 - z.root as f64 + z.cents as f64 / 100. + get("play.tune");
                    (up / 12.).exp2()
                }
                Way::Stretched => 1.,
                _ => get("motion.speed") / 100.,
            };
            let song = v.session.bpm_at(v.cursor).f64();
            match z.beats > 0. && get("motion.tempo") > 0. {
                true => speed * len / (z.beats as f64 * 60. / song * RATE as f64),
                false => speed,
            }
        }
    };
    let first = if rate < 0. { len } else { 0. };
    let mut at = first + rate * since as f64 * RATE as f64;
    if !matches!(z.way, Way::Repitch | Way::Stretched) {
        at += get("motion.position") / 100. * len;
    }
    if let Some((a, b)) = z.repeat {
        let (a, b) = ((a - z.start) as f64, (b - z.start) as f64);
        if at >= b {
            at = a + (at - a) % (b - a);
        }
    }
    if !(0. ..len).contains(&at) {
        return None;
    }
    Some(match z.turned {
        true => z.end - at as u64,
        false => z.start + at as u64,
    })
}
/// All of the sample, with the part that is shown below.
fn overview(
    d: &mut Draw<'_>,
    media: &crate::session::Media,
    (x, y, w, h): Area,
    (from, len): (u64, u64),
    all: u64,
    c: u32,
) {
    d.rect(x, y, w, h, 0., PANEL);
    let peaks = &media.peaks;
    let top = peaks.iter().fold(0.01f32, |a, b| a.max(*b));
    for i in 0..w.max(1.) as usize {
        let k = (i as f32 / w * peaks.len() as f32) as usize;
        let tall = peaks.get(k).copied().unwrap_or(0.) / top * h;
        d.rect(
            x + i as f32,
            y + (h - tall) / 2.,
            1.,
            tall.max(1.),
            0.,
            mix(PANEL, c, 0.55),
        );
    }
    let (l, wide) = (from as f32 / all as f32 * w, len as f32 / all as f32 * w);
    if len < all {
        d.veil(x, y, l, h, 130);
        d.veil(x + l + wide, y, w - l - wide, h, 130);
    }
    d.elbow(
        &[
            (x + l, y),
            (x + l + wide - 1., y),
            (x + l + wide - 1., y + h),
            (x + l, y + h),
            (x + l, y),
        ],
        1.,
        DIM,
    );
    d.hit(act(Part::Whole), x, y, w, h);
}

// ----------------------------------------------------------------- motion

/// Where the playhead starts, and how far it gets in a second.
pub(super) fn motion_of(d: &mut Draw<'_>, s: &Shown<'_>, area: Area, c: u32) {
    let get = |id: &str| s.patch.get(id).unwrap_or(0.);
    let z = s.patch.zones.get(s.zone);
    let way = z.map_or("No zone yet", |z| match z.way {
        Way::Repitch => "Zone plays as Repitch",
        Way::Stretched => "Zone is stretched",
        _ => z.way.name(),
    });
    let (x, y, w, h) = frame(d, area, "Playhead", way);
    let Some((z, media)) = z.and_then(|z| Some((z, s.bank.get(z.sample as usize)?))) else {
        return;
    };
    silhouette(d, media, z, (x, y, w, h), c);
    // What is stretched as clips are begins where the zone does.
    let (place, speed) = match z.way {
        Way::Stretched => (0., 1.),
        _ => (get("motion.position") / 100., get("motion.speed") / 100.),
    };
    let len = (z.end - z.start) as f32 / RATE as f32;
    let reach = speed / len.max(1e-3);
    let start = if reach < 0. { 1. } else { 0. };
    let from = x + w * (start + place).clamp(0., 1.);
    let to = x + w * (start + place + reach * 0.25).clamp(0., 1.);
    let cy = y + h / 2.;
    d.rect(from.min(x + w - 1.), y, 1., h, 0., TEXT);
    if (to - from).abs() > 6. {
        let tip = if to > from { -6. } else { 6. };
        d.line(from, cy, to, cy, 1.5, TEXT);
        d.poly(&[(to, cy), (to + tip, cy - 4.), (to + tip, cy + 4.)], TEXT);
    } else {
        d.circle(from.clamp(x + 4., x + w - 4.), cy, 4., TEXT);
    }
}
/// Grains around the playhead: their places, lengths, levels and sides.
pub(super) fn cloud(d: &mut Draw<'_>, s: &Shown<'_>, area: Area, c: u32) {
    let get = |id: &str| s.patch.get(id).unwrap_or(0.);
    let over = get("grains.size") * get("grains.density") / 1_000.;
    let note = told!("{over:.1} at once", over);
    let (x, y, w, h) = frame(d, area, "Grains", &note);
    let z = s.patch.zones.get(s.zone);
    let media = z.and_then(|z| s.bank.get(z.sample as usize));
    let frames = z.map_or(RATE as u64, |z| z.end - z.start);
    if let (Some(z), Some(media)) = (z, media) {
        silhouette(d, media, z, (x, y, w, h), c);
    }
    let place = get("motion.position") / 100.;
    d.rect(x + w * place.min(0.998), y, 1., h, 0., DIM);
    for g in pictures::cloud(s.patch, frames, place) {
        let gx = x + w * g.at;
        let gw = (w * g.len).clamp(3., w);
        let gx = gx.min(x + w - 3.);
        let gw = gw.min(x + w - gx);
        // Left is above, right below.
        let gy = y + h / 2. + g.side * h * 0.42;
        let ink = mix(c, TEXT, 0.2 + 0.6 * g.level);
        d.rect(gx, gy - 1.5, gw, 3., 1., ink);
        let tip = if g.back { gx } else { gx + gw };
        d.circle(tip, gy, 2., ink);
    }
}
fn silhouette(
    d: &mut Draw<'_>,
    media: &crate::session::Media,
    z: &Zone,
    (x, y, w, h): Area,
    c: u32,
) {
    let peaks = &media.peaks;
    let top = peaks.iter().fold(0.01f32, |a, b| a.max(*b));
    let ink = mix(WELL, c, 0.35);
    for i in 0..w.max(1.) as usize {
        let share = i as f32 / w;
        let share = if z.turned { 1. - share } else { share };
        let f = z.start as f32 + share * (z.end - z.start) as f32;
        let k = (f / media.frames.max(1) as f32 * peaks.len() as f32) as usize;
        let tall = peaks.get(k).copied().unwrap_or(0.) / top * h;
        d.rect(x + i as f32, y + (h - tall) / 2., 1., tall.max(1.), 0., ink);
    }
}
/// The window of a grain.
pub(super) fn window(d: &mut Draw<'_>, p: &Patch, area: Area, c: u32) {
    let kind = p.get("grains.window").unwrap_or(0.) as usize;
    let name = motion::WINDOWS.get(kind).copied().unwrap_or("-");
    let area = frame(d, area, "Grain", name);
    trace(d, area, c, true, |t| motion::shape(kind, t));
}
/// How loud a drum hit is until it is over.
pub(super) fn hit(d: &mut Draw<'_>, s: &Shown<'_>, area: Area, c: u32) {
    let decay = s.patch.get("hit.decay").unwrap_or(0.);
    let name = crate::audio::instruments::percussion::NAMES[s.patch.alone()];
    let (x, y, w, h) = frame(d, area, name, &told!("{decay:.0} ms", decay));
    let hit = s.sight.hit;
    let top = hit.iter().fold(0.05f32, |a, b| a.max(*b));
    let n = w.max(1.) as usize;
    for i in 0..n {
        let k = i * hit.len() / n;
        let tall = hit.get(k).copied().unwrap_or(0.) / top * h;
        d.rect(x + i as f32, y + (h - tall) / 2., 1., tall.max(1.), 0., c);
    }
}

// -------------------------------------------------------------- pad mixer

/// A strip for every pad of the bank on show.
pub(super) fn mixer(d: &mut Draw<'_>, v: &View<'_>, s: &Shown<'_>, area: Area, c: u32) {
    let (x, y, mut w, h) = area;
    // Beside the strips is what plays the chosen pad.
    let list = (w * 0.24).clamp(150., 250.);
    w -= list + 6.;
    super::nest::pad(d, v, s.pad, (x + w + 6., y, list, h), c);
    screen(d, x, y, w, h);
    let first = s.pad / BANK * BANK;
    let (sx, sy) = (x + 6., y + 6.);
    let sw = (w - 12.) / BANK as f32;
    let sh = h - 12.;
    let layout = s.patch.kind.layout();
    for i in 0..BANK {
        let pad = first + i;
        if pad >= PADS {
            break;
        }
        let px = sx + i as f32 * sw;
        let at = |k: usize| s.patch.at(pad_place(pad, k));
        let part = |f: Fader| act(Part::Strip(pad as u8, f));
        let chain = v.studio.pad_chain_name(pad);
        let chained = chain.is_some();
        let name = chain.or(s.patch.pad_name(pad));
        let on = pad == s.pad;
        let (cx, cw) = (px + 2., sw - 4.);
        let rim = if on { TEXT } else { EDGE };
        d.bezel(cx, sy, cw, sh, 3., rim, PANEL);
        let a = part(Fader::Name);
        let ink = if name.is_some() { TEXT } else { DIM };
        let label = fit(d, own(name.as_deref().unwrap_or("-")), 9., cw - 6.);
        d.center(cx + cw / 2., sy + 9., 9., &label, mix(ink, HOT, heat(v, a)));
        d.hit(a, cx, sy, cw, 17.);
        if chained {
            // A chain plays it.
            d.rect(cx + 3., sy + 16., cw - 6., 1.5, 0., c);
        }
        // Pan above, level below, then both buttons.
        let pan = at(8) / 100.;
        let (bar, by) = (cw - 10., sy + 23.);
        let middle = cx + 5. + bar / 2.;
        d.rect(cx + 5., by, bar, 3., 1., EDGE);
        let dot = middle + pan * bar / 2.;
        d.rect(dot.min(middle), by, (dot - middle).abs(), 3., 0., c);
        let a = part(Fader::Pan);
        d.circle(dot, by + 1.5, 3.5, mix(TEXT, HOT, heat(v, a)));
        d.hit(a, cx + 1., by - 6., cw - 2., 15.);
        let (ly, lh) = (sy + 36., sh - 36. - 40.);
        let k = pad_place(pad, 7);
        let share = layout.param(k).norm(s.patch.at(k));
        let zero = layout.param(k).norm(0.);
        let lx = d.px(cx + cw / 2.);
        d.rect(lx - 1.5, ly, 3., lh, 1., EDGE);
        d.rect(lx - 6., ly + lh * (1. - zero), 12., 1., 0., DIM);
        let ky = ly + lh * (1. - share);
        d.rect(lx - 1.5, ky, 3., ly + lh - ky, 1., mix(WELL, c, 0.8));
        let a = part(Fader::Level);
        let wide = (cw - 8.).min(22.);
        d.rect(
            lx - wide / 2.,
            ky - 3.5,
            wide,
            7.,
            2.,
            mix(TEXT, HOT, heat(v, a)),
        );
        d.hit(a, cx + 1., ly - 4., cw - 2., lh + 8.);
        let gain = s.patch.at(k);
        let text = if gain <= -60. {
            "-inf".into()
        } else {
            told!("{gain:.1}", gain)
        };
        d.center(cx + cw / 2., sy + sh - 31., 9., &text, MID);
        let bw = (cw - 9.) / 2.;
        for (n, (fader, k, letter)) in [(Fader::Mute, MUTE, "M"), (Fader::Solo, SOLO, "S")]
            .into_iter()
            .enumerate()
        {
            let (a, lit) = (part(fader), at(k) > 0.);
            let bx = cx + 3. + n as f32 * (bw + 3.);
            let accent = if fader == Fader::Mute { RED } else { c };
            key(d, bx, sy + sh - 22., bw, 17., lit, accent, heat(v, a));
            let ink = if lit { ink_on(accent) } else { TEXT };
            d.center(bx + bw / 2., sy + sh - 13., 10., letter, ink);
            d.hit(a, bx, sy + sh - 23., bw, 19.);
        }
    }
}

/// Footer text for a part of these pictures.
pub(super) fn describe(v: &View<'_>, part: Part) -> String {
    let Some(s) = &v.instrument else {
        return String::new();
    };
    let zone = |i: u16| {
        let z = s.patch.zones.get(i as usize);
        z.map_or(String::new(), |z| z.name.clone())
    };
    match part {
        Part::Map => say("Zones over keys and velocities. Arrows move the chosen one").into(),
        Part::Zone(i) => told!(
            "{zone}: click to hear, drag to move, Ctrl-click chooses several",
            zone = zone(i)
        ),
        Part::Edge(i, side) => {
            let what = match side {
                Side::Low => "lowest key",
                Side::High => "highest key",
                Side::Soft => "softest velocity",
                Side::Loud => "loudest velocity",
            };
            told!("Drag the {what} of {zone}", what, zone = zone(i))
        }
        Part::Root(_) => say("Drag the root key, which plays the sample at its own pitch").into(),
        Part::Keys => say("Click to hear a key").into(),
        Part::Wave => say("Click to place the cursor. The wheel zooms, with Shift it scrolls").into(),
        Part::Mark(Mark::Slice(i)) => told!("Drag cut {number}, right-click removes it", number = i + 2),
        Part::Mark(Mark::Start) => say("Drag where the zone starts to play").into(),
        Part::Mark(Mark::End) => say("Drag where the zone ends").into(),
        Part::Mark(Mark::Fade) => say("Drag where the end of the loop starts to blend").into(),
        Part::Mark(_) => say("Drag the loop, right-click removes it").into(),
        Part::Whole => say("Click or drag to look elsewhere in the sample").into(),
        Part::Cut(i) => told!(
            "Slice {number}: drag up or down to set the value that is shown",
            number = i + 1
        ),
        Part::Worth(i, which) => told!(
            "Value {which} of slice {number}: drag across, right-click sets 0",
            which = which + 1,
            number = i + 1
        ),
        Part::Strip(pad, fader) => {
            let name = s.patch.pad_name(pad as usize);
            let name = name.unwrap_or(told!("Pad {pad}", pad = pad + 1));
            let what = match fader {
                Fader::Name => "click to hear",
                Fader::Level => "drag the level, right-click sets 0 dB",
                Fader::Pan => "drag the place, right-click centres it",
                Fader::Mute => "mute",
                Fader::Solo => "solo",
            };
            told!("{name}: {what}", name, what)
        }
    }
}

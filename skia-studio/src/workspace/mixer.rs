// SPDX-License-Identifier: GPL-3.0-or-later
//! The mixer, in the lower panel or in the whole window. It shows as much of a
//! strip as its height allows: inserts and sends appear once the fader has
//! room to spare. The strips are made in `studio/mixer.rs`.
use super::*;
use crate::studio::mixer::{Lane, Level, Part, Spot, Strip};
#[path = "stemview.rs"]
mod stemview;

fn strip_w() -> f32 {
    room::or(96., 160.)
}
const GAP: f32 = 4.;
const MASTER: f32 = 168.;
fn line_h() -> f32 {
    room::or(17., 34.)
}
/// Height of the keys at the foot of a strip.
fn key_h() -> f32 {
    room::or(19., 33.)
}

pub(super) fn describe(part: Part) -> &'static str {
    match part {
        Part::Select(_) => "Select this strip, double-click renames it",
        Part::Volume(_) | Part::Master => "Drag up or down, right-click sets 0 dB",
        Part::Pan(_) => "Drag left or right, right-click centres it",
        Part::Mute(_) => "Silence this strip. Shift+click deactivates it",
        Part::Solo(_) => "Hear only this strip and other solos",
        Part::Cue(_) => "Hear this strip on the cue. Right-click clears every cue",
        Part::Side(_) => "Side of the crossfader. Right-click goes back one",
        Part::Desk(0) => "Crossfader. Drag, right-click centres it. Alt+click automates",
        Part::Desk(1) => "Level of the cue. Drag, right-click sets 0 dB",
        Part::Desk(_) => "From the mix alone to the cue alone, where they share an output",
        Part::Law => "Curve of the crossfader. Right-click goes back one",
        Part::Arm(_) => "Let empty launcher slots of this track record",
        Part::Output(_) => "Where this strip goes. Right-click goes back one",
        Part::Group(_) => "Numbered group of this track. Right-click goes back one",
        Part::Send(..) => {
            "Drag for the level, right-click takes it before or after the fader. Alt+click automates"
        }
        Part::More(..) => "Out of sight here. Click shows the next ones",
        Part::AddSend(_) => "Send this strip to another bus",
        Part::Insert(..) => "Click opens it, drag moves it, right-click switches it",
        Part::Power(..) => "Turn this insert on or off. Shift+click deactivates it",
        Part::Fold(_) => "Fold or unfold this folder",
        Part::Clip(_) => "Highest peak. Red once it went over 0 dB. Click clears the marks",
        Part::Loud => "Loudness of the mix since playback began. Click begins again",
        Part::Device(false) => "Audio output device. Click takes the next one",
        Part::Device(true) => "Audio input device of every track. Click takes the next one",
        Part::Bar => "Scroll through the strips",
        Part::Stems => "One strip for each stem type, or one for each track again",
    }
}

/// The same for a strip while something plays, with what it costs.
pub(super) fn spoken(v: &View<'_>, part: Part) -> String {
    let about = stemview::describe(v, part).unwrap_or_else(|| describe(part));
    let load = match part {
        Part::Select(n) => v.mixer.strips.get(n as usize),
        _ => None,
    };
    let load = load.map_or(0., |s| v.mixer.level(s.lane).load);
    if load <= 0. {
        return about.into();
    }
    format!("{:.1}% of the time of a block   •   {about}", load * 100.)
}
/// Processor time as a thin line under the name of a strip, up to a whole
/// block. Most strips take little, so the line grows quickly at first.
fn cost(d: &mut Draw<'_>, x: f32, y: f32, w: f32, load: f32) {
    if load <= 0. {
        return;
    }
    let (x, y, w, _) = d.snap(x, y, w, 2.);
    d.rect(x, y, w, 2., 0., COST_WELL);
    let c = if load >= 1. { HOT } else { COST };
    d.rect(x, y, load.min(1.).sqrt() * w, 2., 0., c);
}

/// What a list of `all` rows shows on pages of `size`: the first row, how many,
/// and how many are out of sight. Its pages turn with the focus.
fn page(all: usize, size: usize, focus: Option<usize>) -> (usize, usize, usize) {
    if all <= size {
        return (0, all, 0);
    }
    if size == 0 {
        // There is only room to say so. A click still goes through them.
        return (focus.map_or(0, |k| (k + 1) % all), 0, all);
    }
    let first = focus.unwrap_or(0).min(all - 1) / size * size;
    let count = size.min(all - first);
    (first, count, all - count)
}
/// The row at the end of a list that is too long. A click turns to its next
/// page, and from the last one to the first.
fn more(d: &mut Draw<'_>, v: &View<'_>, a: Action, (x, y, w): (f32, f32, f32), hidden: usize) {
    let ink = mix(DIM, TEXT, heat(v, a) * 2.);
    d.text(x + 4., y + 7.5, 10., &format!("{hidden} more"), ink);
    d.hit(a, x, y - 1., w, line_h());
}
fn pan_h() -> f32 {
    room::or(24., 34.)
}
/// How the height of the strips is shared out.
struct Plan {
    y: f32,
    h: f32,
    inserts: usize,
    sends: usize,
    /// Output and group rows have room.
    routes: bool,
}
impl Plan {
    fn new(y: f32, h: f32, strips: &[&Strip]) -> Self {
        // Name, pan, peak and keys, which every strip has.
        let fixed = 26. + pan_h() + 20. + key_h() + 9.;
        let mut room = h - fixed - 104.;
        let routes = room >= 2. * line_h();
        if routes {
            room -= 2. * line_h() + 4.;
        }
        // A taller window gives a part of its height to the faders.
        let lines = ((room * 0.62) / line_h()).floor().max(0.) as usize;
        let most = |f: fn(&Strip) -> usize| strips.iter().map(|s| f(s)).max().unwrap_or(0);
        let want = (
            most(|s| s.inserts.len()).max(1),
            most(|s| s.sends.len()) + 1,
        );
        let (inserts, sends) = match lines {
            0..=3 => (0, 0),
            n => {
                let sends = want.1.min(n / 2);
                (want.0.min(n - sends), sends)
            }
        };
        Self {
            y,
            h,
            inserts,
            sends,
            routes,
        }
    }
}

pub(super) fn draw(d: &mut Draw<'_>, v: &View<'_>, x: f32, y: f32, w: f32, h: f32) {
    d.rect(x, y, w, h, 0., BASE);
    let m = v.mixer;
    if v.session.tracks.is_empty() && m.strips.is_empty() {
        let (cx, cy) = (x + (w - MASTER) / 2., y + h / 2.);
        d.center(cx, cy - 9., 14., "No channels to mix yet", TEXT);
        d.center(cx, cy + 12., 11., START, MID);
    }
    let left = x + 8.;
    let room = w - MASTER - 24.;
    let fit = ((room + GAP) / (strip_w() + GAP)).floor().max(1.) as usize;
    let count = m.count();
    let bar = count > fit;
    if m.stems.on && !v.session.typed() {
        let (cx, cy) = (x + (w - MASTER) / 2. + strip_w() / 2., y + h / 2.);
        d.center(cx, cy, 11., stemview::EMPTY, MID);
    }
    let (sy, sh) = (y + 8., h - 16. - if bar { 10. } else { 0. });
    let first = m.left.min(count.saturating_sub(fit));
    let places = first..count.min(first + fit);
    let shown: Vec<(usize, &Strip)> = places
        .map(|k| m.strip_at(k))
        .filter_map(|n| Some((n, m.strips.get(n)?)))
        .collect();
    let plan = Plan::new(sy, sh, &shown.iter().map(|s| s.1).collect::<Vec<_>>());
    let mut at = left;
    let mut of = None;
    for (n, s) in shown {
        match m.group(n) {
            Some(g) => {
                of = g.open.then(|| stemview::accent(g));
                stemview::strip(d, v, &plan, n, s, at);
            }
            None => strip(d, v, &plan, n, s, at),
        }
        // An open type and all of its strips are under one line.
        if let Some(c) = of {
            d.rect(at, sy - 5., strip_w() + GAP, 2., 0., c);
        }
        at += strip_w() + GAP;
    }
    if bar {
        let (by, bw) = (y + h - 14., room - GAP);
        let all = count as f32;
        let a = Action::Strip(Part::Bar);
        d.rect(left, by, bw, 8., 4., WELL);
        let (from, size) = (first as f32 / all * bw, (fit as f32 / all * bw).max(24.));
        let from = from.min(bw - size);
        d.rect(
            left + from,
            by + 1.,
            size,
            6.,
            3.,
            mix(FAINT, TEXT, heat(v, a)),
        );
        d.hit(a, left, by - 3., bw, 14.);
    }
    master(d, v, x + w - MASTER - 8., sy, h - 16.);
}
#[allow(clippy::too_many_arguments)]
fn plate(d: &mut Draw<'_>, x: f32, y: f32, w: f32, h: f32, on: bool, keys: bool, c: u32) {
    let ((x, y, w, h), (ux, uy)) = (d.snap(x, y, w, h), d.unit());
    let (ix, iw) = (x + ux, w - 2. * ux);
    let top = if on {
        mix(PLATE_TOP, c, 0.14)
    } else {
        PLATE_IDLE
    };
    let rim = match (on, keys) {
        (true, true) => TEXT,
        (true, false) => c,
        _ => RIM_LOW,
    };
    d.bezel(x, y, w, h, 5., rim, PANEL);
    d.shade(ix, y + 6., iw, h - 12., top, PANEL);
    d.rect(x + 3., y + uy, w - 6., 3., 1., c);
}
/// One line of a strip with a name and, maybe, a level behind it.
#[allow(clippy::too_many_arguments)]
fn line(
    d: &mut Draw<'_>,
    v: &View<'_>,
    a: Action,
    (x, y, w): (f32, f32, f32),
    label: &str,
    level: Option<f32>,
    focus: bool,
    ink: u32,
) {
    let hot = heat(v, a);
    let rim = if focus { TEXT } else { mix(RULE, FAINT, hot) };
    d.bezel(x, y, w, line_h() - 2., 2., rim, WELL);
    if let Some(l) = level {
        d.rect(
            x + 1.,
            y + 1.,
            (w - 2.) * l.clamp(0., 1.),
            line_h() - 4.,
            1.,
            SEND_BAR,
        );
    }
    let text = fit(d, label, 10., w - 8.);
    d.text(x + 4., y + (line_h() - 2.) / 2., 10., &text, ink);
    d.hit(a, x, y - 1., w, line_h());
}
/// Peak and average side by side, with the held peak as a line.
fn bars(d: &mut Draw<'_>, x: f32, y: f32, h: f32, l: Level, accent: u32) {
    let (x, y, _, h) = d.snap(x, y, 16., h);
    d.rect(x - 1., y - 1., 16., h + 2., 2., INK);
    for (bx, bw, level, c) in [
        (x, 8., l.peak, accent),
        (x + 9., 5., l.rms, mix(accent, LIFT, 0.45)),
    ] {
        d.rect(bx, y, bw, h, 0., METER_WELL);
        let tall = meter_at(level) * h;
        if level > 0.002 {
            d.rect(bx, y + h - tall, bw, tall, 0., mix(c, INK, 0.2));
            // The last six decibels stand out.
            let red = (meter_at(level) - meter_at(0.501)).max(0.) * h;
            d.rect(bx, y + h - tall, bw, red, 0., mix(c, TEXT, 0.55));
        }
    }
    let zero = y + h * (1. - meter_at(1.));
    d.rect(x, zero, 14., 1., 0., FAINT);
    if l.hold > 0.002 {
        let at = y + h * (1. - meter_at(l.hold));
        let c = if l.hold > 1. { RED } else { TEXT };
        d.rect(x, at, 8., 1., 0., c);
    }
}
/// The highest peak in decibels. It turns red once it was too high.
fn held(d: &mut Draw<'_>, v: &View<'_>, n: usize, (x, y, w): (f32, f32, f32), l: Level) {
    let a = Action::Strip(Part::Clip(n as u16));
    let hot = heat(v, a);
    let face = if l.clip {
        RED
    } else {
        mix(WELL, FAINT, hot * 0.4)
    };
    d.bezel(x, y, w, 16., 2., if l.clip { RED } else { RULE }, face);
    let text = match l.hold {
        x if x < 0.002 => "-inf".to_string(),
        x => format!("{:.1}", 20. * x.log10() + 0.),
    };
    let ink = if l.clip { ON_RED } else { MID };
    d.center(x + w / 2., y + 8., 10., &text, ink);
    d.hit(a, x, y, w, 16.);
}
fn strip(d: &mut Draw<'_>, v: &View<'_>, p: &Plan, n: usize, s: &Strip, x: f32) {
    let id = n as u16;
    let part = Action::Strip;
    let m = v.mixer;
    let keys = !v.arrange.focus && !v.inspector.focus;
    let main = m.at == n;
    let on = main || matches!(s.lane, Lane::Track(i) if v.arrange.tracks.contains(&i));
    let c = match s.lane {
        Lane::Track(i) => hue(v, i),
        Lane::Folder(k, _) => rows::folder_hue(v, k),
        Lane::Bus(_) | Lane::Stem(_) => SLATE,
    };
    let (y, w, h) = (p.y, strip_w(), p.h);
    plate(d, x, y, w, h, on, main && keys, c);
    if s.depth > 0 {
        // Strips inside a folder carry its band along the top.
        for k in 0..s.depth.min(4) {
            d.rect(x, y - 6. + k as f32 * 2., w + GAP, 1., 0., NEUTRAL_HUE);
        }
    }
    d.hit(part(Part::Select(id)), x, y, w, h);
    let focus = |spot: Spot| main && keys && m.spot == spot;
    let (ix, iw) = (x + 6., w - 12.);
    // Name.
    let track = match s.lane {
        Lane::Track(i) => Some(i),
        _ => None,
    };
    let mut nx = x + 8.;
    if let Some(folded) = s.folded {
        let a = part(Part::Fold(id));
        let ink = mix(MID, TEXT, heat(v, a) * 2.);
        let (tx, ty) = (d.px(x + 13.), d.py(y + 15.));
        if folded {
            d.poly(
                &[(tx - 3., ty - 5.), (tx + 5., ty), (tx - 3., ty + 5.)],
                ink,
            );
        } else {
            d.poly(
                &[(tx - 5., ty - 3.), (tx + 5., ty - 3.), (tx, ty + 5.)],
                ink,
            );
        }
        d.hit(a, x + 3., y + 5., 19., 20.);
        nx += 14.;
    }
    let heard = match track {
        Some(i) => audible(v, &v.session.tracks[i]),
        None => !s.mute,
    };
    let ink = if heard && !s.off { TEXT } else { DIM };
    let mark = if s.stem.is_some() { stems::SIGN + 3. } else { 0. };
    let room = x + w - 6. - nx - mark;
    stems::sign(d, s.stem.as_ref(), x + w - 6. - stems::SIGN, y + 15.);
    let name = if on { fit_bold } else { fit }(d, &s.name, 11., room);
    let long = if on {
        d.bold(nx, y + 15., 11., &name, ink);
        d.measure_bold(&name, 11.)
    } else {
        d.text(nx, y + 15., 11., &name, ink);
        d.measure(&name, 11.)
    };
    if s.off {
        rows::struck(d, nx, y + 15., long);
    }
    comment::corner(d, &s.comment, x + w - 2., y + 5., MID);
    cost(d, ix, y + 24., iw, m.level(s.lane).load);
    let mut at = y + 27.;
    if !s.sounds() {
        let count = v.session.folder_tracks(match s.lane {
            Lane::Folder(k, _) => v.session.folders[k].id,
            _ => 0,
        });
        d.center(
            x + w / 2.,
            y + h / 2. - 8.,
            10.,
            &format!("{} tracks", count.len()),
            MID,
        );
        d.center(x + w / 2., y + h / 2. + 8., 10., "No bus", DIM);
        return;
    }
    // Inserts and sends.
    let chosen = |f: fn(Spot) -> Option<usize>| main.then_some(m.spot).and_then(f);
    let there = chosen(|s| match s {
        Spot::Insert(k) => Some(k),
        _ => None,
    });
    // A list that is too long keeps its last row to say so.
    let long = s.inserts.len() > p.inserts;
    let size = p.inserts.saturating_sub(long as usize);
    let (first, count, hidden) = page(s.inserts.len(), size, there);
    if hidden > 0 && p.inserts > 0 {
        let next = (first + count) % s.inserts.len();
        let a = part(Part::More(id, false, next as u16));
        let ly = at + (p.inserts - 1) as f32 * line_h();
        more(d, v, a, (ix, ly, iw), hidden);
    } else if count == 0 && p.inserts > 0 {
        d.text(ix + 4., at + 7.5, 10., "No inserts", DIM);
    }
    let shown = s.inserts.iter().enumerate().skip(first).take(count);
    for (k, i) in shown.filter(|_| p.inserts > 0) {
        let ly = at + (k - first) as f32 * line_h();
        let a = part(Part::Insert(id, k as u16));
        // Names inside of others step to the right, as far as there is room.
        let step = (i.depth as f32 * 6.).min(iw * 0.3);
        let ink = if i.on && !i.off { TEXT } else { DIM };
        let carried = m.carried().filter(|c| c.0 == id);
        let faded = carried.is_some_and(|c| c.1 as usize == k);
        let ink = if faded { FAINT } else { ink };
        line(
            d,
            v,
            a,
            (ix + 14. + step, ly, iw - 14. - step),
            &i.name,
            None,
            focus(Spot::Insert(k)),
            ink,
        );
        if i.off {
            let long = d.measure(&i.name, 10.).min(iw - 24.);
            rows::struck(d, ix + 18., ly + 7.5, long);
        }
        if carried.is_some_and(|c| c.2 as usize == k) {
            let low = carried.is_some_and(|c| c.2 > c.1);
            let my = if low { ly + line_h() - 2. } else { ly - 1. };
            d.rect(ix, my, iw, 2., 0., HOT);
        }
        let power = part(Part::Power(id, k as u16));
        let hot = heat(v, power);
        d.circle(ix + 6., ly + 7.5, 4.5, INK);
        d.circle(
            ix + 6.,
            ly + 7.5,
            3.5,
            if i.on && !i.off {
                RED
            } else {
                mix(INSERT_RIM, TEXT, hot)
            },
        );
        d.hit(power, ix - 2., ly - 1., 15., line_h());
    }
    at += p.inserts as f32 * line_h();
    if p.sends > 0 {
        d.rect(ix, at, iw, 1., 0., RULE);
        at += 3.;
    }
    let there = chosen(|s| match s {
        Spot::Send(k) => Some(k),
        _ => None,
    });
    // The row that adds one comes last. Beside too many it is a small button.
    let all = s.sends.len();
    let long = all + 1 > p.sends;
    let (first, count, hidden) = page(all, p.sends.saturating_sub(1), there);
    if p.sends > 0 {
        let row = if long { p.sends - 1 } else { all };
        let ly = at + row as f32 * line_h();
        let a = part(Part::AddSend(id));
        let (text, wide) = if long { ("+", room::or(18., room::LEAST)) } else { ("+ Send", iw) };
        let ink = mix(DIM, TEXT, heat(v, a) * 2.);
        if long {
            let next = (first + count) % all;
            let a = part(Part::More(id, true, next as u16));
            more(d, v, a, (ix, ly, iw - wide), hidden);
        }
        let left = ix + iw - wide;
        d.text(left + 4., ly + 7.5, 10., text, ink);
        d.hit(a, left, ly - 1., wide, line_h());
    }
    for (k, (_, name, level, pre)) in s.sends.iter().enumerate().skip(first).take(count) {
        if p.sends == 0 {
            break;
        }
        let ly = at + (k - first) as f32 * line_h();
        let a = part(Part::Send(id, k as u16));
        let label = match pre {
            true => format!("{name} (pre)"),
            false => name.clone(),
        };
        // The bar is as long as the parameter goes, up to +6 dB.
        let level = Some(level / 2.);
        line(
            d,
            v,
            a,
            (ix, ly, iw),
            &label,
            level,
            focus(Spot::Send(k)),
            TEXT,
        );
    }
    at += p.sends as f32 * line_h();
    if p.routes {
        d.rect(ix, at, iw, 1., 0., RULE);
        at += 3.;
        let out = format!("> {}", s.output);
        let a = part(Part::Output(id));
        let rest = iw - 21.;
        line(
            d,
            v,
            a,
            (ix, at, rest),
            &out,
            None,
            focus(Spot::Output),
            MID,
        );
        // Side of the crossfader.
        let a = part(Part::Side(id));
        let (kx, hot) = (ix + iw - 18., heat(v, a));
        let (label, ink, rim) = match s.side {
            Some(side) => (side.name(), HOT, HOT),
            None => ("–", mix(DIM, TEXT, hot * 2.), mix(RULE, FAINT, hot)),
        };
        d.bezel(kx, at, 18., line_h() - 2., 2., rim, WELL);
        d.center(kx + 9., at + (line_h() - 2.) / 2., 10., label, ink);
        d.hit(a, kx, at - 1., 18., line_h());
        at += line_h();
        if track.is_some() {
            let label = if s.group.is_empty() {
                "No group"
            } else {
                &s.group
            };
            let ink = if s.group.is_empty() { DIM } else { MID };
            let a = part(Part::Group(id));
            line(d, v, a, (ix, at, iw), label, None, focus(Spot::Group), ink);
        }
        at += line_h() + 1.;
    }
    // Pan, with its value.
    let gain = match track {
        Some(i) => level_of(v, i),
        None => [s.gain, s.pan],
    };
    let py = at + pan_h() / 2. - 1.;
    if focus(Spot::Pan) {
        d.bezel(ix - 2., py - 11., iw + 4., 22., 3., TEXT, PANEL);
    }
    let act = track.map_or(part(Part::Pan(id)), Action::Pan);
    slider(d, v, act, ix + 4., py, room::or(50., 100.), gain[1] as f32, c);
    d.right(x + w - 8., py, 10., &pan_text(gain[1]), MID);
    at += pan_h();
    // Fader and meters fill what is left, down to the keys.
    let keys_y = y + h - key_h() - 7.;
    let (fy, fh) = (at + 29., (keys_y - at - 43.).max(24.));
    let level = m.level(s.lane);
    held(d, v, n, (x + w - 34., at, 28.), level);
    let value = db(gain[0]);
    d.text(ix, at + 8., 10., &value, TEXT);
    let act = track.map_or(part(Part::Volume(id)), Action::Volume);
    if focus(Spot::Volume) {
        d.bezel(x + 27., fy - 12., 34., fh + 26., 4., TEXT, PANEL);
    }
    fader(d, v, act, x + 44., fy, fh, gain[0] as f32, 2., c);
    bars(d, x + w - 26., at + 18., fh + 22., level, c);
    // Mute, solo, cue and arm.
    let kw = (iw - 9.) / 4.;
    let armed = track.is_some_and(|i| v.live.armed(i));
    let (mute, solo) = match track {
        Some(i) => (Action::Mute(i), Action::Solo(i)),
        None => (part(Part::Mute(id)), part(Part::Solo(id))),
    };
    for (k, (a, label, lit, accent)) in [
        (mute, "M", s.mute, RED),
        (solo, "S", v.studio.solo_lit(s.solo, s.cue), AMBER),
        (part(Part::Cue(id)), "C", s.cue, AMBER),
        (part(Part::Arm(id)), "A", armed, RED),
    ]
    .into_iter()
    .enumerate()
    {
        if k == 3 && track.is_none() {
            continue;
        }
        let kx = ix + k as f32 * (kw + 3.);
        key(d, kx, keys_y, kw, key_h(), lit, accent, heat(v, a));
        let ink = if lit { ON_AMBER } else { MID };
        d.center(kx + kw / 2., keys_y + key_h() / 2., 11., label, ink);
        if k == 1 && s.safe {
            safe(d, kx, keys_y, kw, lit);
        }
        d.hit(a, kx, keys_y - 1., kw, key_h() + 2.);
    }
}
/// The pan slider of a strip. As `pan`, for any action.
#[allow(clippy::too_many_arguments)]
fn slider(d: &mut Draw<'_>, v: &View<'_>, a: Action, x: f32, cy: f32, w: f32, p: f32, accent: u32) {
    let hot = heat(v, a);
    let p = p.clamp(-1., 1.);
    d.hit(a, x - 4., cy - 9., w + 8., 18.);
    let (x, cy) = (d.px(x), d.py(cy));
    let mid = d.px(x + w / 2.);
    let at = d.px(mid + p * (w / 2. - 4.));
    let ux = d.unit().0;
    d.rect(x, cy - 2., w, 4., 2., INK);
    d.rect(x + 1., cy - 1., w - 2., 2., 0., EDGE);
    d.rect(mid.min(at), cy - 1., (at - mid).abs(), 2., 0., accent);
    d.rect(mid, cy - 5., ux, 10., 0., FAINT);
    d.rect(at - 4., cy - 6., 8. + ux, 13., 2., INK);
    d.rect(
        at - 3.,
        cy - 5.,
        6. + ux,
        10.,
        1.5,
        mix(PAN_THUMB, TEXT, hot),
    );
    d.rect(at, cy - 4., ux, 8., 0., SLOT);
}
/// The crossfader, and what is heard of the cue, over the foot of the master.
/// Returns the height that they take.
fn desk(d: &mut Draw<'_>, v: &View<'_>, (x, foot, w): (f32, f32, f32), h: f32, keys: bool) -> f32 {
    let lines = match h {
        ..150. => return 0.,
        ..230. => 2.,
        _ => 3.,
    };
    let m = &v.session.routing.master;
    let tall = 22. + (lines - 1.) * line_h() + 3.;
    let y = foot - tall - 4.;
    let focus = |spot: Spot| keys && v.mixer.spot == spot;
    // The fader, with a letter at each end.
    let a = Action::Strip(Part::Desk(0));
    if focus(Spot::Desk(0)) {
        d.bezel(x - 2., y - 1., w + 4., 21., 3., TEXT, PANEL);
    }
    let at = v.studio.value_now(a).unwrap_or(m.fade);
    let lit = |on: bool| if on { HOT } else { MID };
    d.center(x + 7., y + 9.5, 11., "A", lit(at < 0.5));
    d.center(x + w - 7., y + 9.5, 11., "B", lit(at > 0.5));
    slider(d, v, a, x + 18., y + 9.5, w - 36., at * 2. - 1., RED);
    let y = y + 22.;
    let half = (w - 4.) / 2.;
    let cue = v.studio.value_now(Action::Strip(Part::Desk(1)));
    let cue = cue.unwrap_or(m.cue / 2.);
    let mix = v.studio.value_now(Action::Strip(Part::Desk(2)));
    let mix = mix.unwrap_or(m.blend);
    let text = format!("Cue {}", crate::studio::cue::level(cue * 2.));
    let a = Action::Strip(Part::Desk(1));
    let on = focus(Spot::Desk(1));
    line(d, v, a, (x, y, half), &text, Some(cue), on, TEXT);
    let a = Action::Strip(Part::Desk(2));
    let (at, on) = (x + half + 4., focus(Spot::Desk(2)));
    let text = format!("Mix {:.0}%", mix * 100.);
    line(d, v, a, (at, y, half), &text, Some(mix), on, TEXT);
    if lines > 2. {
        let a = Action::Strip(Part::Law);
        let text = format!("Curve: {}", m.law.name());
        let at = (x, y + line_h(), w);
        line(d, v, a, at, &text, None, focus(Spot::Law), MID);
    }
    tall + 4.
}
fn master(d: &mut Draw<'_>, v: &View<'_>, x: f32, y: f32, h: f32) {
    let m = v.mixer;
    let n = m.strips.len();
    let keys = !v.arrange.focus && !v.inspector.focus;
    let on = m.at == n;
    plate(d, x, y, MASTER, h, on, on && keys, RED);
    d.hit(Action::Strip(Part::Master), x, y, MASTER, h);
    d.bold(x + 10., y + 15., 11., "Master", TEXT);
    // The corner is for the button that gives the panel a window of its own.
    stemview::switch(d, v, x + MASTER - 90., y + 6.);
    let gain = v.session.master;
    // The devices behind it all, where there is room for them.
    let devices = h > 300.;
    let below = if devices { 2. * line_h() + 8. } else { 0. };
    let place = (x + 8., y + h - below, MASTER - 16.);
    let foot = below + desk(d, v, place, h, on && keys);
    if devices {
        for (n, (input, label)) in [(true, "In"), (false, "Out")].into_iter().enumerate() {
            let name = v.devices[usize::from(input)].unwrap_or("Default");
            let a = Action::Strip(Part::Device(input));
            let ly = y + h - below + n as f32 * line_h();
            let text = format!("{label}: {name}");
            line(d, v, a, (x + 8., ly, MASTER - 16.), &text, None, false, MID);
        }
    }
    let (fy, fh) = (y + 58., (h - 78. - foot).max(24.));
    d.text(x + 10., y + 35., 10., &db(gain as f64), TEXT);
    held(d, v, n, (x + 62., y + 27., 34.), m.master);
    if on && keys {
        d.bezel(x + 31., fy - 12., 34., fh + 26., 4., TEXT, PANEL);
    }
    fader(d, v, Action::Master, x + 48., fy, fh, gain, 1.5, RED);
    bars(d, x + 74., fy - 6., fh + 12., m.master, RED);
    // Loudness beside the meters, or as much of it as fits.
    let a = Action::Strip(Part::Loud);
    let (lx, lw) = (x + 98., MASTER - 106.);
    let show = |x: f32| match x {
        x if x < -99. => "-inf".to_string(),
        x => format!("{x:.1}"),
    };
    let l = m.loud;
    let hot = heat(v, a);
    // Larger rows leave less height, which not all of them have room in.
    let fits = ((fh + 12.) / room::LEAST).floor().clamp(1., 3.);
    let rows = if room::on() { fits } else { 3. };
    let each = (fh / rows).min(46.);
    for (k, (label, value, bad)) in [
        ("Short LUFS", l.short, false),
        ("Integrated", l.integrated, false),
        ("True peak", l.peak, l.peak > 0.),
    ]
    .into_iter()
    .take(rows as usize)
    .enumerate()
    {
        let ly = fy - 6. + k as f32 * each;
        let label = fit(d, label, 10., lw);
        d.text(lx, ly + 5., 10., &label, DIM);
        // As high as the next name leaves room for.
        let box_h = (each - 13.).clamp(13., 20.);
        d.bezel(lx, ly + 12., lw, box_h, 3., mix(RULE, TEXT, hot * 0.4), WELL);
        let ink = if bad { RED } else { TEXT };
        d.center(lx + lw / 2., ly + 12. + box_h / 2., 12., &show(value), ink);
    }
    d.hit(a, lx, fy - 8., lw, each * rows);
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! Automation clips in the grid: a slot shows the lines of its curves where one
//! with music shows its notes, and everything else as those do. Buses that
//! belong to no folder have rows of their own below the others.
use super::*;
use crate::session::launcher::sweeps::{Rail, Sweep};
use crate::studio::launch::sweeps::about;

/// Curves that one slot draws. More of them would only be a tangle.
const LINES: usize = 3;

/// The colour of a row.
pub(super) fn tint(v: &View<'_>, rail: Rail) -> u32 {
    match rail {
        Rail::Track(i) => hue(v, i),
        Rail::Bus(id) => {
            let mut all = v.session.folders.iter();
            let folder = all.position(|f| f.bus == id);
            let c = folder.map(|k| rows::folder_hue(v, k));
            c.filter(|c| *c != rows::NEUTRAL).unwrap_or(COOL_BLUE)
        }
    }
}
pub(super) fn hue_in(v: &View<'_>, rail: Rail, x: &Sweep) -> u32 {
    match x.cue().color {
        0 => tint(v, rail),
        n => swatch(n),
    }
}
/// Whether what lies in a row can be heard now, and whether it is switched off.
fn quiet(v: &View<'_>, rail: Rail, x: &Sweep) -> (bool, bool) {
    match rail {
        Rail::Track(i) => {
            let t = &v.session.tracks[i];
            (!audible(v, t), x.off || t.lane.rest.track)
        }
        Rail::Bus(_) => (false, x.off),
    }
}

/// One slot with an automation clip. `play` is the target that launches it, if
/// the slot itself does something else.
pub(super) fn cell(
    d: &mut Draw<'_>,
    v: &View<'_>,
    (rail, j): (Rail, usize),
    x: &Sweep,
    (part, play): (Part, Option<Part>),
    (px, y, w, h): (f32, f32, f32, f32),
) {
    let (s, live) = (v.session, v.live);
    let row = rail.number();
    let hot = warm(v, part).max(play.map_or(0., |p| warm(v, p)));
    let (sx, sy, sw, sh) = d.snap(px, y, w, h);
    let (ux, uy) = d.unit();
    let now = live.state(row, j);
    let base = hue_in(v, rail, x);
    let (mute, off) = quiet(v, rail, x);
    let hue = if mute || off { mix(base, ASH, 0.72) } else { base };
    let hue = if off { mix(hue, WELL, 0.45) } else { hue };
    let lit = matches!(now, Now::Playing | Now::Stopping);
    let face = match lit {
        true => mix(hue, LIFT, hot * 0.2),
        false => mix(WELL, hue, 0.14 + hot * 0.16),
    };
    let rim = mix(INK, hue, if lit { 1. } else { 0.6 });
    d.rect(sx, sy, sw, sh, 3., rim);
    d.rect(sx + ux, sy + uy, sw - 2. * ux, sh - 2. * uy, 2., face);
    let ink = match (lit, off) {
        (true, _) => ink_on(face),
        (_, true) => DIM,
        _ => TEXT,
    };
    comment::corner(d, &x.comment, sx + sw - ux, sy + uy, mix(face, ink, 0.8));
    let zone = 20f32.min(w * 0.4);
    if let Some(p) = play {
        if warm(v, p) > 0. {
            let lifted = mix(face, LIFT, 0.16);
            d.rect(sx + ux, sy + uy, zone - ux, sh - 2. * uy, 2., lifted);
        }
        put(d, p, px, y, zone, h);
    }
    mark(d, now, px + 10., y + h / 2., ink);

    let (l, r) = (px + zone + 1., px + w - 5.);
    let tall = h >= 24.;
    let (wy, wh) = match tall {
        true => (y + 15., h - 21.),
        false => (y + 4., h - 9.),
    };
    let axis = Axis {
        x: l,
        w: (r - l).max(1.),
        start: 0.,
        span: x.len.max(1) as f64,
    };
    let line = mix(
        face,
        if lit { ink } else { hue },
        if lit { 0.55 } else { 0.85 },
    );
    let drawn = x.curves.iter().filter(|c| !c.points.is_empty());
    for (k, c) in drawn.take(LINES).enumerate() {
        let e = curve::Envelope {
            points: &c.points,
            rest: 0.,
            y: wy,
            h: wh,
            range: (0., 1.),
            map: None,
        };
        // The first one is the strongest.
        let line = mix(face, line, 1. - k as f32 * 0.3);
        d.path(&e.trace(&axis, d.sx), 1.4, line);
    }

    let rail_y = y + h - 4.;
    let at = |p: u64| axis.at(p as f64);
    let (a, b) = x.loop_range();
    let looped = x.cue().looped;
    d.rect(l, rail_y, r - l, 2., 0., mix(face, INK, 0.45));
    if looped && (a, b) != (0, x.len) {
        d.rect(at(a), rail_y, at(b) - at(a), 2., 0., mix(face, ink, 0.55));
    }
    if live.sounding(row) == Some(j) {
        if let Some(pos) = live.progress(row) {
            let whole = x.frames((s.bpm, s.rate)) as f64;
            let pos = (pos as f64 / whole * x.len as f64) as u64;
            let from = if looped && pos >= a { a } else { 0 };
            d.rect(at(from), rail_y, at(pos) - at(from), 2., 0., ink);
            let line = d.px(at(pos)).min(r - ux);
            d.rect(line, y + 3., ux, h - 5., 0., ink);
        }
    }
    if tall {
        let r = r - turn(d, live.told(row, j), l, r, y + 8.5, ink);
        let how = live.how(row, j);
        let r = r - super::signs(d, how, l, r, y + 8.5, ink);
        if super::taken_up(how, r - l) {
            return;
        }
        let word = match now {
            Now::Queued => "Queued",
            Now::Stopping => "Stopping",
            _ if x.off => "Inactive",
            _ => "",
        };
        let name = &x.cue().name;
        let texts = match (word, name.is_empty()) {
            ("", false) => [name.clone(), name.clone()],
            ("", true) => {
                let long = about(s, rail, x);
                [long.clone(), long]
            }
            _ => [word.to_string(), word[..4].to_string()],
        };
        // A sloping line tells it from music, whatever the colours.
        let own = sign(d, l, y + 8.5, ink);
        say(d, &texts, l + own, y + 8.5, r - l - own, ink);
    }
}
/// The mark of automation. Returns the room that it takes.
pub(super) fn sign(d: &mut Draw<'_>, x: f32, y: f32, c: u32) -> f32 {
    let (x, y) = (d.px(x), d.py(y));
    d.path(&[(x + 1., y + 3.), (x + 4., y - 3.), (x + 8., y + 1.)], 1.3, c);
    d.circle(x + 1., y + 3., 1.5, c);
    d.circle(x + 8., y + 1., 1.5, c);
    12.
}

/// What a row does, in words, where it holds nothing but automation.
fn doing(v: &View<'_>, id: u16) -> (String, bool) {
    let (live, row) = (v.live, Rail::Bus(id).number());
    match live.sounding(row) {
        Some(j) => match live.count(row).and_then(|c| Some((c.round, c.of?))) {
            Some((round, of)) => (format!("Scene {}, {round} of {of}", j + 1), true),
            None => (format!("Scene {}", j + 1), true),
        },
        None if live.owns(row) => ("Stopped".into(), false),
        None => ("Lanes".into(), false),
    }
}
/// The name of a bus, with the keys that stop its automation or hand it back.
pub(super) fn label(d: &mut Draw<'_>, v: &View<'_>, id: u16, (x, y, h): (f32, f32, f32)) {
    let Some(bus) = v.session.routing.bus(id) else {
        return;
    };
    let (live, rail) = (v.live, Rail::Bus(id));
    let w = Layout::LABEL - 6.;
    let (part, c) = (Part::RailLabel(id), tint(v, rail));
    let on = live.bus == Some(id);
    let base = if on { mix(RAISED, c, 0.16) } else { PANEL };
    let face = mix(base, LIFT, warm(v, part) * 0.1);
    d.bezel(x, y, w, h, 3., if on { c } else { EDGE }, face);
    d.rect(x + 1., y + 1., if on { 6. } else { 4. }, h - 2., 0., c);
    put(d, part, x, y, w, h);
    let cy = y + h / 2.;
    let owned = live.owns(rail.number());
    let waits = live.queued(rail.number());
    let mut kx = x + w - 3.;
    for (part, enabled) in [
        (Part::RailBack(id), owned),
        (Part::RailStop(id), owned || waits),
    ] {
        kx -= 22.;
        let kh = (h - 5.).min(24.);
        let ky = cy - kh / 2.;
        if enabled {
            key(d, kx, ky, 20., kh, false, RED, warm(v, part));
            put(d, part, kx, ky, 20., kh);
        }
        let ink = if enabled { MID } else { OFF_ICON };
        match part {
            Part::RailBack(_) => icon(d, Action::Previous, kx + 10., cy, ink),
            _ => d.rect(kx + 6.5, cy - 3.5, 7., 7., 0., ink),
        }
    }
    let two = h >= 34.;
    let ny = if two { cy - 7. } else { cy };
    let room = kx - x - 18.;
    let name = if on { fit_bold } else { fit }(d, &bus.name, 11., room);
    match on {
        true => d.bold(x + 13., ny, 11., &name, TEXT),
        false => d.text(x + 13., ny, 11., &name, TEXT),
    }
    if two {
        let (text, sounds) = doing(v, id);
        let text = fit(d, &text, 9., room);
        let ink = if sounds { HOT } else { DIM };
        d.text(x + 13., cy + 8., 9., &text, ink);
    }
}
/// A slot in the row of a bus.
pub(super) fn slot(
    d: &mut Draw<'_>,
    v: &View<'_>,
    (id, j): (u16, usize),
    at: (f32, f32, f32, f32),
) {
    let (live, rail) = (v.live, Rail::Bus(id));
    let part = Part::Rail(id, j);
    put(d, part, at.0, at.1, at.2, at.3);
    let bounds = d.snap(at.0, at.1, at.2, at.3);
    match v.session.sweep(rail, j) {
        Some(x) => cell(d, v, (rail, j), x, (part, None), at),
        None => {
            let (ux, uy) = d.unit();
            let (sx, sy, sw, sh) = bounds;
            let face = mix(WELL, FAINT, warm(v, part) * 0.1);
            d.rect(sx, sy, sw, sh, 3., RULE);
            d.rect(sx + ux, sy + uy, sw - 2. * ux, sh - 2. * uy, 2., face);
        }
    }
    let over = match v.hover {
        Some(Action::Grid(Part::Rail(k, l))) => (k, l) == (id, j),
        _ => false,
    };
    let landing = over && live.grab.is_some_and(|g| g.moved);
    let focus = live.bus == Some(id) && live.slot == j;
    if landing || focus {
        match landing || live.chip.is_none() {
            true => outline(d, bounds, TEXT),
            false => corners(d, bounds, FAINT),
        }
    }
}

/// What a slot with automation is, for the status line.
pub(super) fn told(v: &View<'_>, (rail, j): (Rail, usize), x: &Sweep) -> String {
    let (s, live) = (v.session, v.live);
    let row = rail.number();
    let mode = match x.cue().mode {
        crate::session::launcher::Mode::Trigger => "click to launch",
        crate::session::launcher::Mode::Gate => "hold to play",
        crate::session::launcher::Mode::Toggle => "click to start or stop",
    };
    let is = match live.state(row, j) {
        Now::Idle => String::new(),
        now => format!("{now:?}, ").to_lowercase(),
    };
    let is = match live.told_fully(row, j) {
        Some(turn) => format!("{is}{turn}, "),
        None => is,
    };
    let what = about(s, rail, x);
    let more = super::secondary(v, rail, j);
    let hold = super::hold(v, x.cue(), row, j).unwrap_or_default();
    let hold = hold.replace("drag to move, ", "");
    format!("automation of {what}, {is}{mode}, {hold}{more}")
}
pub(super) fn describe(v: &View<'_>, part: Part) -> String {
    let (Part::Rail(id, _) | Part::RailLabel(id) | Part::RailStop(id) | Part::RailBack(id)) = part
    else {
        return String::new();
    };
    let Some(bus) = v.session.routing.bus(id) else {
        return String::new();
    };
    let name = &bus.name;
    match part {
        Part::Rail(_, j) => match v.session.sweep(Rail::Bus(id), j) {
            Some(x) => {
                let does = told(v, (Rail::Bus(id), j), x);
                format!("Scene {}, {name}: {does}", j + 1)
            }
            None => format!(
                "Scene {}, {name}: empty, Automation below adds a clip",
                j + 1
            ),
        },
        Part::RailLabel(_) => format!("Select the automation of {name}"),
        Part::RailStop(_) => format!("Stop the launched automation of {name}"),
        _ => format!("Return {name} to its lanes"),
    }
}

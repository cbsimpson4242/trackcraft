// SPDX-License-Identifier: GPL-3.0-or-later
//! The row of modulators, their marks on knobs, and their page.
use super::*;
use crate::{
    audio::modulation::{kernel, kinds, Kind, Modulator},
    studio::{
        mixer::Part as Lane,
        modulation::{forecast, formed, hue, stacked, Chip, Mark, Part, Way, STRIP},
        nest::{page::Knob, Part as Nested},
        sampler::{Fader, Part as Picture},
    },
};

#[path = "modulation_more.rs"]
mod more;

fn put(d: &mut Draw<'_>, part: Part, x: f32, y: f32, w: f32, h: f32) {
    d.hit(Action::Sway(part), x, y, w, h);
}
fn percent(v: f32) -> String {
    told!("{what:+.0}%", what = v * 100. + 0.)
}

/// What the status line says about a part.
pub(super) fn describe(v: &View<'_>, part: Part) -> String {
    let s = v.studio;
    let title = |id: u16| {
        let chips = s.sway_chips().into_iter();
        let mut found = chips.filter(|c| c.id == id).map(|c| c.title);
        found.next().unwrap_or_default()
    };
    let line = |id: u16| s.sway_lines().into_iter().find(|l| l.id == id);
    match part {
        Part::Home => told!("Modulators of {sway_name}. Click for the next device", sway_name = s.sway_name()),
        Part::Chip(id) => told!("Choose {what}. Right click turns it on or off", what = title(id)),
        Part::Handle(id) => told!("Assign {what} to knobs on this page", what = title(id)),
        Part::Scroll(d) if d < 0 => say("Earlier modulators").into(),
        Part::Scroll(_) => say("Later modulators").into(),
        Part::Add => say("Add a modulator to this device").into(),
        Part::Kind => match s.sway_chosen() {
            Some(m) => told!("{kind}: {about}", kind = m.kind.name(), about = m.kind.about()),
            None => String::new(),
        },
        Part::Open => say("Settings and routes of this modulator").into(),
        Part::Picture if s.sway_chosen().is_some_and(more::shows) => {
            say(more::describe(s.sway_chosen())).into()
        }
        Part::Picture => match s.sway_chosen().map(|m| m.kind) {
            Some(Kind::Pad) => say("Drag the point. Right click puts it back").into(),
            Some(Kind::Macro | Kind::Midi) => say("Drag up or down to turn it").into(),
            Some(Kind::Button) => say("Click to switch it").into(),
            Some(Kind::Steps) => say("Draw the steps. Right click puts one back").into(),
            Some(Kind::Stages | Kind::Path) => say("Drag each stage to its level").into(),
            Some(Kind::Blend) => {
                say("Drag the point between the corners. Right click puts it back").into()
            }
            Some(Kind::Select) => say("Drag left or right to choose").into(),
            Some(Kind::Fader) => {
                say("Drag left or right to fade. Right click puts it back in the middle").into()
            }
            Some(Kind::Formula) => say("What comes out at the top for what goes in from the left").into(),
            Some(Kind::Global) => say("Drag up or down to turn the knob for all tracks").into(),
            Some(kind) if kind.drawn() => {
                say("Click for a point and drag it, right click removes it, Ctrl bends the line").into()
            }
            Some(kind) if kind.rows().is_some() => {
                say("Draw the values. Right click puts one back").into()
            }
            Some(_) => say("What this modulator gives over time").into(),
            None => String::new(),
        },
        Part::Line(id) => line(id).map_or(String::new(), |l| match l.quick {
            Some(true) => told!("{name} follows the sound on every frame", name = l.name),
            Some(false) => told!("{name} looks at the sound every 16 frames", name = l.name),
            None => l.name,
        }),
        Part::Amount(id) => line(id).map_or(String::new(), |l| {
            told!(
                "{name} {percent}. Drag to change, right click for none",
                name = l.name,
                percent = percent(l.amount)
            )
        }),
        Part::Switch(_) => say("Turn this route on or off").into(),
        Part::Drop(_) => say("Remove this route").into(),
        Part::Cell(route, step) => {
            let all = s.sway_cells();
            let cell = all.iter().find(|c| c.route == route);
            cell.map_or(String::new(), |c| {
                let amount = c.amounts.get(step as usize).copied().unwrap_or(0.);
                told!("{name} at step {step}: {percent}", name = c.name, step = step + 1, percent = percent(amount))
            })
        }
        Part::Card(..) => say("Drag to let the modulator move this setting").into(),
    }
}

// ---------------------------------------------------------------------- row

/// Three quarters of a ring with a dot: the sign of a handle.
fn handle(d: &mut Draw<'_>, x: f32, y: f32, c: u32) {
    d.arc(x, y, 5., 135., 270., 1.6, c);
    d.circle(x, y, 1.8, c);
}
/// A level in a slot of 26 by 4 points, from its middle or its left end.
fn level(d: &mut Draw<'_>, x: f32, y: f32, live: f32, both: bool, c: u32) {
    let w = 26.;
    d.rect(x, y, w, 4., 1., WELL);
    let live = live.clamp(-1., 1.);
    let (from, to) = if both {
        (w / 2., w / 2. * (1. + live))
    } else {
        (0., w * live.max(0.))
    };
    let (a, b) = (from.min(to), from.max(to));
    if b - a > 0.2 {
        d.rect(x + a, y, b - a, 4., 0., c);
    }
    if both {
        d.rect(x + w / 2., y - 1., 1., 6., 0., FAINT);
    }
}
fn text_key(d: &mut Draw<'_>, v: &View<'_>, part: Part, x: f32, y: f32, label: impl Show) -> f32 {
    let label = &label.said();
    let w = d.measure(label, 11.) + 18.;
    let a = Action::Sway(part);
    key(d, x, y, w, 20., false, RED, heat(v, a));
    d.center(x + w / 2., y + 10., 11., label, TEXT);
    put(d, part, x, y, w, 20.);
    w
}

/// The row of modulators along the bottom of the panel or of the mixer, which
/// begins at `from`.
pub(super) fn strip(d: &mut Draw<'_>, v: &View<'_>, from: f32, w: f32, y: f32) {
    let s = v.studio;
    d.rect(from, y, w, STRIP, 0., SWAY_ROW);
    d.rect(from, y, w, 1., 0., INK);
    d.rect(from, y + 1., w, 1., 0., SWAY_RULE);
    let top = y + 6.;
    if s.sway_name().is_empty() {
        let text = "Only tracks and buses have modulators. A folder needs a bus first";
        let text = fit(d, text, 11., w - 24.);
        d.text(from + 12., top + 10., 11., &text, DIM);
        return;
    }
    // Whose they are.
    let name = fit(d, s.sway_name(), 11., 150.);
    let title = "Modulators of";
    let lead = d.measure(title, 10.) + 6.;
    let home = lead + d.measure(&name, 11.) + 20.;
    let a = Action::Sway(Part::Home);
    key(d, from + 12., top, home, 20., false, RED, heat(v, a));
    d.text(from + 20., top + 10., 10., title, DIM);
    d.text(from + 20. + lead, top + 10., 11., &name, TEXT);
    put(d, Part::Home, from + 12., top, home, 20.);
    let chips = s.sway_chips();
    let assigning = chips.iter().find(|c| c.assigning);
    // What can be done stands on the right.
    let mut right = from + w - 12.;
    if let Some(c) = assigning {
        let leave = v.desk.map.label("modulator.leave");
        let text = told!("Drag knobs to let {title} move them. {leave} ends", title = c.title, leave);
        let text = fit(d, &text, 11., (w - home) * 0.45);
        d.right(right, top + 10., 11., &text, hue(c.id));
        right -= d.measure(&text, 11.) + 10.;
    } else if let Some(m) = s.sway_chosen() {
        let open = "Edit";
        right -= d.measure(open, 11.) + 18.;
        text_key(d, v, Part::Open, right, top, open);
        let kind = m.kind.name();
        right -= d.measure(kind, 11.) + 18. + 5.;
        text_key(d, v, Part::Kind, right, top, kind);
        right -= 6.;
        d.right(right, top + 10., 10., "Kind", DIM);
        right -= d.measure("Kind", 10.) + 10.;
    }
    let mut x = from + 12. + home + 8.;
    let add = "Add";
    let room = right - x - d.measure(add, 11.) - 26.;
    if chips.is_empty() {
        x += text_key(d, v, Part::Add, x, top, add) + 10.;
        let text = match s.sway_older() {
            true => "An older kind of modulation moves this sound. “Bring project up to date” shows it",
            false => "Nothing moves by itself here yet",
        };
        d.text(
            x,
            top + 10.,
            11.,
            fit(d, text, 11., (right - x).max(0.)),
            DIM,
        );
        return;
    }
    // As many as fit, from the first one on show.
    let widths: Vec<f32> = chips.iter().map(|c| chip_width(d, c)).collect();
    let fits = |from: usize, room: f32| {
        let mut used = 0.;
        widths[from..]
            .iter()
            .take_while(|w| {
                used += *w + 5.;
                used <= room
            })
            .count()
            .max(1)
    };
    let all = fits(0, room) >= chips.len();
    let room = if all { room } else { room - 44. };
    let mut first = s.sway_first().unwrap_or(0).min(chips.len() - 1);
    if all {
        first = 0;
    }
    if s.sway_first().is_none() {
        // The chosen one stays in view.
        let at = chips.iter().position(|c| c.chosen).unwrap_or(0);
        while first < at && at >= first + fits(first, room) {
            first += 1;
        }
    }
    s.sway_begins(first);
    if !all {
        arrow(d, v, -1, x, top, first > 0);
        x += 22.;
    }
    let count = fits(first, room).min(chips.len() - first);
    for (c, cw) in chips.iter().zip(&widths).skip(first).take(count) {
        chip(d, v, c, x, top, *cw);
        x += cw + 5.;
    }
    if !all {
        arrow(d, v, 1, x, top, first + count < chips.len());
        x += 22.;
    }
    text_key(d, v, Part::Add, x + 3., top, add);
}
fn arrow(d: &mut Draw<'_>, v: &View<'_>, way: i32, x: f32, y: f32, more: bool) {
    let a = Action::Sway(Part::Scroll(way));
    key(
        d,
        x,
        y,
        17.,
        20.,
        false,
        RED,
        if more { heat(v, a) } else { 0. },
    );
    let (cx, cy, s) = (x + 8.5, y + 10., way as f32);
    let c = if more { TEXT } else { FAINT };
    d.poly(
        &[
            (cx - 2. * s, cy - 4.),
            (cx + 3. * s, cy),
            (cx - 2. * s, cy + 4.),
        ],
        c,
    );
    if more {
        put(d, Part::Scroll(way), x, y, 17., 20.);
    }
}
fn chip_width(d: &Draw<'_>, c: &Chip) -> f32 {
    12. + d.measure(fit(d, &c.title, 11., 110.), 11.) + 8. + 26. + 8. + 20.
}
fn chip(d: &mut Draw<'_>, v: &View<'_>, c: &Chip, x: f32, y: f32, w: f32) {
    let color = if c.on { hue(c.id) } else { FAINT };
    let a = Action::Sway(Part::Chip(c.id));
    let hot = heat(v, a);
    let face = mix(if c.chosen { ROW_ON } else { SLOT }, LIFT, hot * 0.1);
    d.bezel(x, y, w, 20., 3., if c.chosen { color } else { EDGE }, face);
    d.rect(x + 1., y + 1., 3., 18., 0., color);
    let title = fit(d, &c.title, 11., 110.);
    d.text(x + 11., y + 10., 11., &title, if c.on { TEXT } else { DIM });
    let mut at = x + 11. + d.measure(&title, 11.) + 8.;
    level(d, at, y + 8., c.live, c.both, color);
    at += 26. + 4.;
    put(d, Part::Chip(c.id), x, y, at - x, 20.);
    let a = Action::Sway(Part::Handle(c.id));
    if c.assigning {
        d.rect(at + 1., y + 1., x + w - at - 2., 18., 2., color);
    } else if heat(v, a) > 0. {
        d.rect(at + 1., y + 1., x + w - at - 2., 18., 2., SWAY_HOT);
    }
    let ink = if c.assigning { ink_on(color) } else { color };
    handle(d, (at + x + w) / 2., y + 10.5, ink);
    put(d, Part::Handle(c.id), at, y, x + w - at, 20.);
}

// -------------------------------------------------------------------- marks

/// Both ends of what a route does to a knob, with the nearer one first.
fn reach(value: f32, w: &Way) -> (f32, f32) {
    let low = if w.both { value - w.amount } else { value };
    (low.clamp(0., 1.), (value + w.amount).clamp(0., 1.))
}
fn tone(w: &Way) -> u32 {
    if w.on {
        w.hue
    } else {
        FAINT
    }
}
/// Arcs around a dial, beyond its own.
pub(super) fn dial_marks(d: &mut Draw<'_>, v: &View<'_>, a: Action, cx: f32, cy: f32, r: f32) {
    let Some(m) = v.studio.sway_mark(a) else {
        return;
    };
    let (start, sweep) = (135., 270.);
    if m.focus {
        d.arc(cx, cy, r + 9., 0., 360., 1.5, TEXT);
    }
    if let Some(c) = m.open {
        d.arc(cx, cy, r + 6.5, start, sweep, 1., mix(WELL, c, 0.65));
    }
    if let Some(to) = m.lands {
        let r = r + 2.5;
        let (a, b) = (start + sweep * m.value, start + sweep * to);
        d.arc(cx, cy, r, a.min(b), (b - a).abs(), 1.5, LANDS);
        let p = polar(cx, cy, r, b);
        d.circle(p.0, p.1, 3.6, INK);
        d.circle(p.0, p.1, 2.6, LANDS);
    }
    for (i, w) in m.ways.iter().take(3).enumerate() {
        let r = r + 4. + i as f32 * 3.;
        let (from, to) = reach(m.from(), w);
        let wide = if w.chosen { 3. } else { 2. };
        d.arc(
            cx,
            cy,
            r,
            start + sweep * from,
            sweep * (to - from),
            wide,
            tone(w),
        );
    }
    if v.playing && !m.ways.is_empty() {
        let live: f32 = m.ways.iter().map(|w| w.live).sum();
        let at = start + sweep * (m.from() + live).clamp(0., 1.);
        let p = polar(cx, cy, r, at);
        d.circle(p.0, p.1, 2.2, TEXT);
    }
}
/// The same for a setting on the patch canvas, on its knob or its key.
pub(super) fn node_marks(
    d: &mut Draw<'_>,
    v: &View<'_>,
    node: u16,
    param: usize,
    (x, y, w, h): (f32, f32, f32, f32),
    round: bool,
) {
    let Some(m) = v.studio.sway_node(node, param) else {
        return;
    };
    let (cx, cy, r) = (x + w / 2., y + h / 2., w / 2.);
    let ring = if m.focus { Some(TEXT) } else { m.open };
    if let (Some(c), false) = (ring, round) {
        d.path(
            &[(x, y), (x + w, y), (x + w, y + h), (x, y + h), (x, y)],
            1.2,
            c,
        );
    }
    if !round {
        if !m.ways.is_empty() || m.lands.is_some() {
            bar_marks(d, &m, v.playing, x + 2., y + h - 2., w - 4.);
        }
        return;
    }
    if let Some(c) = ring {
        let wide = if m.focus { 1.6 } else { 0.8 };
        d.arc(cx, cy, r * 1.42, 0., 360., wide, c);
    }
    if let Some(to) = m.lands {
        let r = r * 1.1;
        let (a, b) = (135. + 270. * m.value, 135. + 270. * to);
        d.arc(
            cx,
            cy,
            r,
            a.min(b),
            (b - a).abs(),
            (r * 0.12).max(1.),
            LANDS,
        );
        let p = polar(cx, cy, r, b);
        d.circle(p.0, p.1, (r * 0.2).max(1.6), LANDS);
    }
    for (i, w) in m.ways.iter().take(2).enumerate() {
        let r = r * (1.18 + 0.2 * i as f32);
        let (from, to) = reach(m.from(), w);
        let wide = (r * 0.2).max(1.2);
        d.arc(
            cx,
            cy,
            r,
            135. + 270. * from,
            270. * (to - from),
            wide,
            tone(w),
        );
    }
}
/// The same along a line from `x` to `x + w`, upwards from `y`.
pub(super) fn bar_marks(d: &mut Draw<'_>, m: &Mark, playing: bool, x: f32, y: f32, w: f32) {
    let place = |t: f32| x + w * t;
    for (i, way) in m.ways.iter().take(3).enumerate() {
        let (a, b) = reach(m.from(), way);
        let (a, b) = (place(a.min(b)), place(a.max(b)));
        let tall = if way.chosen { 3. } else { 2. };
        let y = y - i as f32 * 3.;
        d.rect(a, y, (b - a).max(1.), tall, 0., tone(way));
    }
    if m.ways.is_empty() && m.open.is_none() && m.lands.is_none() {
        return;
    }
    if let Some(to) = m.lands {
        let (a, b) = (place(m.value.min(to)), place(m.value.max(to)));
        d.rect(a, y, b - a, 1., 0., LANDS);
        d.rect(place(to) - 1., y - 3., 3., 7., 0., LANDS);
    }
    d.rect(place(m.value), y - 2., 1., 5., 0., TEXT);
    if playing && !m.ways.is_empty() {
        let live: f32 = m.ways.iter().map(|w| w.live).sum();
        let at = place((m.from() + live).clamp(0., 1.));
        d.rect(at - 1., y - 1., 3., 4., 0., TEXT);
    }
}
/// Up a fader: `x` is where its bars begin.
fn fader_marks(d: &mut Draw<'_>, m: &Mark, playing: bool, x: f32, y: f32, h: f32) {
    let place = |t: f32| y + h * (1. - t);
    if let Some(c) = m.open {
        d.rect(x - 1., y, 1., h, 0., mix(WELL, c, 0.65));
    }
    if let Some(to) = m.lands {
        let (a, b) = (place(m.value.max(to)), place(m.value.min(to)));
        d.rect(x - 1., a, 1., b - a, 0., LANDS);
        d.rect(x - 3., place(to) - 1., 8., 3., 0., LANDS);
    }
    for (i, way) in m.ways.iter().take(2).enumerate() {
        let (a, b) = reach(m.from(), way);
        let (a, b) = (place(a.max(b)), place(a.min(b)));
        let wide = if way.chosen { 3. } else { 2. };
        d.rect(x + i as f32 * 3., a, wide, (b - a).max(1.), 0., tone(way));
    }
    if playing && !m.ways.is_empty() {
        let live: f32 = m.ways.iter().map(|w| w.live).sum();
        let at = place((m.from() + live).clamp(0., 1.));
        d.rect(x - 2., at - 1., 7., 2., 0., TEXT);
    }
}
/// Mark a control of a tool page.
pub(super) fn tool_marks(d: &mut Draw<'_>, v: &View<'_>, i: usize, x: f32, y: f32, w: f32, h: f32) {
    let Some(m) = v.studio.sway_mark(Action::Tool(i)) else {
        return;
    };
    if let Some(c) = m.open {
        let c = mix(INK, c, 0.8);
        d.rect(x, y, w, 1., 0., c);
        d.rect(x, y + h - 1., w, 1., 0., c);
        d.rect(x, y, 1., h, 0., c);
        d.rect(x + w - 1., y, 1., h, 0., c);
    }
    bar_marks(d, &m, v.playing, x + 13., y + h - 4., w - 23.);
}
/// What modulators do to a setting on the card of a sound device. While one is
/// being assigned, it can be dragged there.
pub(super) fn card_marks(
    d: &mut Draw<'_>,
    v: &View<'_>,
    (index, param): (usize, usize),
    (x, y, w, h): (f32, f32, f32, f32),
) {
    let part = Part::Card(index as u8, param as u8);
    let Some(m) = v.studio.sway_mark(Action::Sway(part)) else {
        return;
    };
    bar_marks(d, &m, v.playing, x + 4., y + h - 4., w - 8.);
    if let Some(c) = m.open {
        let c = if m.focus { TEXT } else { mix(INK, c, 0.8) };
        for (x, y, w, h) in [
            (x, y, w, 1.),
            (x, y + h - 1., w, 1.),
            (x, y, 1., h),
            (x + w - 1., y, 1., h),
        ] {
            d.rect(x, y, w, h, 0., c);
        }
        put(d, part, x, y, w, h);
    }
}
/// Marks for everything on a page that has not drawn its own.
pub(super) fn page_marks(d: &mut Draw<'_>, v: &View<'_>, first: usize) {
    let hits: Vec<_> = d.hits[first..].to_vec();
    let mut done = vec![];
    for h in hits {
        // Dials and controls of tool pages have drawn theirs.
        let own = matches!(
            h.action,
            Action::Tool(_)
                | Action::Amount(_)
                | Action::Feedback(_)
                | Action::Mix(_)
                | Action::Sway(_)
        );
        if own || done.contains(&h.action) || h.w <= 0. {
            continue;
        }
        done.push(h.action);
        let Some(m) = v.studio.sway_mark(h.action) else {
            continue;
        };
        if m.focus {
            let (x, y, w, h) = (h.x - 1., h.y - 1., h.w + 2., h.h + 2.);
            for (x, y, w, h) in [
                (x, y, w, 1.),
                (x, y + h - 1., w, 1.),
                (x, y, 1., h),
                (x + w - 1., y, 1., h),
            ] {
                d.rect(x, y, w, h, 0., TEXT);
            }
        }
        match h.action {
            // As these are laid out in `fader` and `pan`.
            Action::Volume(_) | Action::Strip(Lane::Volume(_)) => {
                fader_marks(d, &m, v.playing, h.x + 55., h.y + 12., h.h - 24.)
            }
            Action::Pan(_) | Action::Strip(Lane::Pan(_)) => {
                if let Some(c) = m.open {
                    d.rect(h.x + 4., h.y + h.h, h.w - 8., 1., 0., mix(WELL, c, 0.65));
                }
                bar_marks(d, &m, v.playing, h.x + 4., h.y + h.h - 1., h.w - 8.);
            }
            Action::Mute(_) | Action::Strip(Lane::Mute(_)) => {}
            // The same on the strip of a pad or a layer, as `mixer` lays it out.
            Action::Sampler(Picture::Strip(_, Fader::Level))
            | Action::Nest(Nested::Strip(_, Knob::Level)) => {
                let x = h.x + h.w - 8.;
                fader_marks(d, &m, v.playing, x, h.y + 4., h.h - 8.)
            }
            Action::Sampler(Picture::Strip(_, Fader::Pan))
            | Action::Nest(Nested::Strip(_, Knob::Pan)) => {
                if let Some(c) = m.open {
                    d.rect(h.x + 4., h.y + h.h, h.w - 8., 1., 0., mix(WELL, c, 0.65));
                }
                bar_marks(d, &m, v.playing, h.x + 4., h.y + h.h - 1., h.w - 8.);
            }
            Action::Sampler(Picture::Strip(..)) | Action::Nest(Nested::Strip(..)) => {}
            _ => {
                if let Some(c) = m.open {
                    let c = mix(WELL, c, 0.8);
                    for (x, y, w, h) in [
                        (h.x, h.y, h.w, 1.),
                        (h.x, h.y + h.h - 1., h.w, 1.),
                        (h.x, h.y, 1., h.h),
                        (h.x + h.w - 1., h.y, 1., h.h),
                    ] {
                        d.rect(x, y, w, h, 0., c);
                    }
                }
                if h.w > 16. {
                    bar_marks(d, &m, v.playing, h.x + 3., h.y + h.h - 4., h.w - 6.);
                }
            }
        }
    }
}

// --------------------------------------------------------------------- page

pub(super) fn draw(d: &mut Draw<'_>, v: &View<'_>, w: f32, y: f32, h: f32) {
    let s = v.studio;
    let side = (w * 0.34).clamp(320., 480.).round();
    cards(d, v, w - side - 2., y, h);
    let (x, top, high) = (w - side - 4., y + 8., h - 16.);
    let Some(m) = s.sway_chosen() else {
        screen(d, x, top, side - 8., high);
        let cx = x + side / 2. - 4.;
        d.center(
            cx,
            top + high / 2. - 9.,
            13.,
            "No modulators here yet",
            TEXT,
        );
        let add = v.desk.map.label("modulator.add");
        let text = told!("Raise Add or remove, or press {add}.", add);
        d.center(cx, top + high / 2. + 10., 11., &text, MID);
        return;
    };
    let w = side - 8.;
    let upper = (high * 0.5).round();
    picture(d, v, m, x, top, w, upper);
    routes(d, v, m, x, top + upper + 6., w, high - upper - 6.);
}
fn picture(d: &mut Draw<'_>, v: &View<'_>, m: &Modulator, x: f32, y: f32, w: f32, h: f32) {
    let s = v.studio;
    screen(d, x, y, w, h);
    let c = if m.on { hue(m.id) } else { FAINT };
    let title = s.sway_chips().into_iter().find(|c| c.id == m.id);
    let title = title.map_or(String::new(), |c| c.title);
    d.bold(x + 9., y + 11., 11., &title, c);
    let used = d.measure_bold(&title, 11.) + 24.;
    let mut end = x + w - 9.;
    if crate::audio::curves::places::modulator_limits(m).is_some() {
        end = curves::opener(d, v, end, y + 2.) - 8.;
    }
    if m.kind == Kind::Scan {
        end = tables::opener(d, v, end, y + 2.) - 8.;
    }
    // Beside the name, or in a line of its own below it.
    let (note, beside) = (m.kind.about(), end - x - used - 1.);
    let below = d.measure(note, 9.) > beside;
    if below {
        let (note, size) = snug(d, note, 10., w - 18.);
        d.text(x + 9., y + 26., size, &note, DIM);
    } else {
        let (note, size) = snug(d, note, 10., beside);
        d.right(end, y + 11., size, &note, DIM);
    }
    let top = if below { 37. } else { 24. };
    let (l, t, r, b) = (x + 10., y + top, x + w - 10., y + h - 9.);
    // A follower has a meter of what it hears beside its trail.
    let l = l + more::meter(d, v, m, (l, t, r - l, b - t), c);
    let (pw, ph) = (r - l, b - t);
    let now = s.sway_now();
    let both = m.both();
    let up = |v: f32| {
        let v = if both { (v + 1.) / 2. } else { v };
        b - ph * v.clamp(0., 1.)
    };
    let rows = m.kind.rows().is_some() || m.kind.points().is_some();
    let hand = m.kind.played().is_some() || rows || m.kind == Kind::Global;
    if hand {
        put(d, Part::Picture, l, t, pw, ph);
    }
    d.clip(x + 1., y + 1., w - 2., h - 2.);
    let plane = matches!(m.kind, Kind::Pad | Kind::Blend);
    if both && !plane {
        d.rect(l, d.py(up(0.)), pw, 1., 0., LINE_HIGH);
    }
    let area = mix(WELL, c, 0.22);
    match m.kind {
        Kind::Pad => {
            for i in 1..4 {
                let k = i as f32 / 4.;
                let rule = if i == 2 { BEFORE_LINE } else { GRID_BEAT };
                d.rect(d.px(l + pw * k), t, 1., ph, 0., rule);
                d.rect(l, d.py(t + ph * k), pw, 1., 0., rule);
            }
            let (px, py) = (l + pw * m.param(0), b - ph * m.param(1));
            d.rect(d.px(px), t, 1., ph, 0., mix(WELL, c, 0.4));
            d.rect(l, d.py(py), pw, 1., 0., mix(WELL, c, 0.4));
            d.circle(px, py, 6., INK);
            d.circle(px, py, 5., c);
        }
        Kind::Button => {
            let on = m.param(0) >= 0.5;
            let size = (ph / 2. - 6.).min(26.);
            let (cx, cy) = ((l + r) / 2., (t + b) / 2.);
            d.circle(cx, cy, size + 3., INK);
            d.circle(cx, cy, size, if on { c } else { ROW_ON });
            d.center(
                cx,
                cy,
                11.,
                if on { "On" } else { "Off" },
                if on { ink_on(c) } else { MID },
            );
        }
        Kind::Stages | Kind::Path => stages(d, m, s.sway_at(), (l, t, pw, ph), c),
        Kind::Blend => blend(d, v, m, (l, t, pw, ph), c),
        Kind::Fader => more::fader(d, m, (l, t, pw, ph), c),
        Kind::Formula => more::formula(d, m, (l, t, pw, ph), c),
        _ if m.drawn() => curve(d, v, m, (l, t, pw, ph), c),
        _ if more::shows(m) => more::picture(d, v, m, (l, t, pw, ph), c),
        kind if kind.rows().is_some() => bars(d, v, m, (l, t, pw, ph), c),
        _ => {
            let line: Option<Vec<f32>> = forecast(m, (pw as usize).max(2));
            match line {
                Some(line) => {
                    let last = (line.len() - 1) as f32;
                    let place = |(i, v): (usize, &f32)| (l + pw * i as f32 / last, up(*v));
                    let points: Vec<_> = line.iter().enumerate().map(place).collect();
                    let base = if both { up(0.) } else { b };
                    let mut body = points.clone();
                    body.extend([(r, base), (l, base)]);
                    d.poly(&body, area);
                    d.path(&points, 1.8, c);
                }
                // What it did a moment ago says more than a guess.
                None => {
                    let past: Vec<f32> = s.sway_trail().collect();
                    let n = past.len();
                    if n < 2 {
                        let text = match m.kind {
                            Kind::Macro | Kind::Global | Kind::Select => String::new(),
                            _ => say("Play to see it move").to_string(),
                        };
                        // Above the line in the middle, if there is one.
                        let y = if both {
                            (t + up(0.)) / 2.
                        } else {
                            (t + b) / 2.
                        };
                        d.center((l + r) / 2., y, 11., &text, DIM);
                    } else {
                        let step = pw / 239.;
                        let place = |(i, v): (usize, &f32)| (r - (n - 1 - i) as f32 * step, up(*v));
                        let points: Vec<_> = past.iter().enumerate().map(place).collect();
                        d.path(&points, 1.6, c);
                    }
                }
            }
            let knob = match m.kind {
                Kind::Select => {
                    choices(d, m, (l, t, pw, ph), c);
                    None
                }
                Kind::Global => Some(s.sway_project_knob(m)),
                kind => kind.played().map(|i| m.param(i)),
            };
            if let Some(v) = knob {
                // The knob itself, where it stands.
                let at = b - ph * v;
                d.rect(l, at - 1., pw, 2., 0., mix(WELL, c, 0.6));
                d.rect(l + pw / 2. - 14., at - 4., 28., 8., 2., c);
            }
        }
    }
    let across = matches!(m.kind, Kind::Reshape | Kind::Formula | Kind::Fader);
    if v.playing && !plane && !across {
        let at = up(now[0]);
        d.rect(r - 7., at - 1., 7., 2., 0., TEXT);
    }
    d.restore();
}
/// The long envelope, each stage as wide as the others.
fn stages(
    d: &mut Draw<'_>,
    m: &Modulator,
    chosen: usize,
    (l, t, w, h): (f32, f32, f32, f32),
    c: u32,
) {
    use crate::audio::automation::{value, Point, Shape};
    let n = m.used();
    let each = w / n as f32;
    let Some(rows) = m.kind.rows() else { return };
    let part = |i: usize, k: usize| m.param(rows.head + i * rows.each + k);
    // Where the loop is set.
    let (mode, first, last) = match m.kind {
        Kind::Path => (4, 6, 7),
        _ => (2, 3, 4),
    };
    let up = |v: f32| t + h * (1. - v);
    // The loop lies behind it.
    let (from, to) = (m.param(first) as usize, (m.param(last) as usize).min(n - 1));
    if m.param(mode) > 0. && from <= to {
        let (a, b) = (l + from as f32 * each, l + (to + 1) as f32 * each);
        d.rect(a, t, b - a, h, 0., STAGE_LOOP);
        d.rect(a, t, b - a, 2., 0., mix(WELL, c, 0.6));
    }
    let mut points = vec![(l, up(m.param(1)))];
    let mut start = m.param(1);
    for i in 0..n {
        let line = [
            Point::new(0, start, Shape::bent(part(i, 2))),
            Point::new(24, part(i, 1), Shape::Linear),
        ];
        for k in 1..=24u64 {
            let at = l + each * (i as f32 + k as f32 / 24.);
            points.push((at, up(value(&line, k).unwrap_or(0.))));
        }
        start = part(i, 1);
        d.rect(
            d.px(l + each * (i + 1) as f32) - 1.,
            t,
            1.,
            h,
            0.,
            STAGE_LINE,
        );
    }
    let mut body = points.clone();
    body.extend([(l + w, t + h), (l, t + h)]);
    d.poly(&body, mix(WELL, c, 0.2));
    d.path(&points, 1.8, c);
    for i in 0..n {
        let on = i == chosen;
        let (x, y) = (l + each * (i + 1) as f32 - 2., up(part(i, 1)));
        d.circle(x, y, if on { 5. } else { 3.5 }, INK);
        d.circle(x, y, if on { 4. } else { 2.5 }, if on { TEXT } else { c });
        let ms = part(i, 0);
        let text = if ms >= 1000. {
            told!("{ms:.1} s", ms = ms / 1000.)
        } else {
            told!("{ms:.0} ms", ms)
        };
        if each > 34. {
            plated(d, l + each * (i as f32 + 0.5), t + h - 6., 9., &text, DIM);
        }
    }
}
/// Values side by side, one of which is chosen: steps, notes, channels or
/// voices.
fn bars(d: &mut Draw<'_>, v: &View<'_>, m: &Modulator, (l, t, w, h): (f32, f32, f32, f32), c: u32) {
    let Some(rows) = m.rows() else { return };
    let (n, chosen) = (m.used(), v.studio.sway_at());
    let each = w / n as f32;
    let specs = m.kind.specs();
    let up = |t_: f32| t + h * (1. - t_);
    // Some lie around a middle by themselves, and steps do if they are asked to.
    let middle = specs[rows.head].min < 0. || m.kind == Kind::Steps && m.both();
    let base = up(if middle { 0.5 } else { 0. });
    let outs = v.studio.sway_outs();
    let named = matches!(
        m.kind,
        Kind::Pitches | Kind::Channel | Kind::Voice | Kind::Stack | Kind::Sets
    );
    for i in 0..n {
        let at = rows.head + i * rows.each + rows.level;
        let level = up(specs[at].norm(m.param(at)));
        let gap = if each > 6. { 1. } else { 0. };
        let (x, wide) = (l + i as f32 * each, each - gap);
        if i % 4 == 0 && !named {
            d.rect(x, t, wide, h, 0., STEP_BAR);
        }
        let fill = if i == chosen { c } else { mix(WELL, c, 0.55) };
        let top = base.min(level);
        d.rect(x, top, wide, (base - level).abs().max(2.), 0., fill);
        if !named {
            continue;
        }
        // Those with a value of their own show it when it counts.
        let k = if m.kind == Kind::Sets { i } else { i + 1 };
        let live = outs.get(k).copied().unwrap_or(0.);
        if v.playing && live != 0. {
            d.rect(x, t, wide, 3., 0., mix(WELL, TEXT, live.abs().min(1.)));
        }
        if each > 13. {
            let text = match m.kind {
                Kind::Pitches => say(kinds::NOTES[i % 12]).to_string(),
                _ => (i + 1).to_string(),
            };
            let ink = if i == chosen { TEXT } else { DIM };
            plated(d, x + wide / 2., t + h - 7., 9., &text, ink);
        }
    }
}
/// A drawn curve with its points.
fn curve(
    d: &mut Draw<'_>,
    v: &View<'_>,
    m: &Modulator,
    (l, t, w, h): (f32, f32, f32, f32),
    c: u32,
) {
    let (n, chosen) = (m.used(), v.studio.sway_at());
    let keys = m.kind == Kind::Key;
    if keys {
        more::octaves(d, (l, t, w, h));
    }
    for i in 1..4 {
        let k = i as f32 / 4.;
        if !keys {
            d.rect(d.px(l + w * k), t, 1., h, 0., RAISED);
        }
        d.rect(l, d.py(t + h * k), w, 1., 0., RAISED);
    }
    let place = |x: f32, y: f32| (l + w * x, t + h * (1. - y));
    let steps = (w as usize).max(2);
    let mut line = Vec::with_capacity(steps + 1 + n);
    for i in 0..=steps {
        let x = i as f32 / steps as f32;
        line.push(place(x, m.traced(x)));
    }
    let mut body = line.clone();
    let base = t + h * if m.both() { 0.5 } else { 1. };
    body.extend([(l + w, base), (l, base)]);
    d.poly(&body, mix(WELL, c, 0.2));
    d.path(&line, 1.8, c);
    for i in 0..n {
        let [x, y, _] = m.point(i);
        let ((x, y), on) = (place(x, y), i == chosen);
        d.circle(x, y, if on { 6. } else { 4.5 }, INK);
        d.circle(x, y, if on { 5. } else { 3.5 }, if on { TEXT } else { c });
    }
}
/// A text on a plate, where bars may lie behind it.
pub(super) fn plated(d: &mut Draw<'_>, x: f32, y: f32, size: f32, text: &str, ink: u32) {
    let text = lang::own(text);
    let w = d.measure(text, size) + 4.;
    d.rect(x - w / 2., y - size * 0.6, w, size * 1.2, 2., WELL);
    d.center(x, y, size, text, ink);
}
/// The corners of a blend and the point between them.
fn blend(
    d: &mut Draw<'_>,
    v: &View<'_>,
    m: &Modulator,
    (l, t, w, h): (f32, f32, f32, f32),
    c: u32,
) {
    let line = m.param(1) < 0.5;
    let (px, py) = (m.param(2), if line { 0.5 } else { m.param(3) });
    let place = |x: f32, y: f32| (l + w * x, t + h * (1. - y));
    let (x, y) = place(px, py);
    d.rect(d.px(x), t, 1., h, 0., mix(WELL, c, 0.4));
    if !line {
        d.rect(l, d.py(y), w, 1., 0., mix(WELL, c, 0.4));
    }
    let outs = v.studio.sway_outs();
    for i in 0..m.used() {
        let [a, b] = kernel::corner(&m.params, i);
        // Inside the edge, so that its number can be read.
        let (cx, cy) = place(0.05 + a * 0.9, 0.12 + b * 0.76);
        let value = m.param(kinds::BLEND_HEAD + i);
        let on = i == v.studio.sway_at();
        let r = 9. + 5. * value.abs();
        d.circle(cx, cy, r + 1., if on { TEXT } else { INK });
        let live = if v.playing {
            outs[i + 1].abs().min(1.)
        } else {
            0.
        };
        let face = mix(EDGE, c, 0.25 + 0.75 * live);
        d.circle(cx, cy, r, face);
        d.center(cx, cy, 10., (i + 1).to_string(), ink_on(face));
    }
    d.circle(x, y, 6., INK);
    d.circle(x, y, 5., c);
}
/// Where a choice stands between those it can make.
fn choices(d: &mut Draw<'_>, m: &Modulator, (l, t, w, h): (f32, f32, f32, f32), c: u32) {
    let last = m.param(1) as usize + 1;
    for i in 0..=last {
        let x = l + w * i as f32 / last as f32;
        // It ends above its number.
        d.rect(d.px(x).min(l + w - 1.), t, 1., h - 14., 0., EDGE);
        let at = x.clamp(l + 7., l + w - 7.);
        d.center(at, t + h - 7., 10., (i + 1).to_string(), MID);
    }
    let x = l + w * m.param(0);
    d.rect(x - 1., t, 2., h, 0., mix(WELL, c, 0.6));
    d.rect(x - 4., t + h / 2. - 14., 8., 28., 2., c);
}
/// Every setting that step amounts move, with a cell for each step.
fn cells(d: &mut Draw<'_>, v: &View<'_>, m: &Modulator, x: f32, y: f32, w: f32, h: f32) -> bool {
    let all = v.studio.sway_cells();
    if m.kind != Kind::Sets || all.is_empty() {
        return false;
    }
    let c = hue(m.id);
    let (n, row, step) = (m.used(), 21., v.studio.sway_at());
    let rows = (((h - 26.) / row).floor() as usize).max(1);
    let at = all.iter().position(|x| x.chosen).unwrap_or(0);
    let first = (at + 1)
        .saturating_sub(rows)
        .min(all.len().saturating_sub(rows));
    let count = told!("{at} of {all}", at = at + 1, all = all.len());
    d.right(x + w - 10., y + 12., 10., &count, DIM);
    let name = (w * 0.34).round();
    let each = (w - name - 18.) / n as f32;
    for (k, target) in all.iter().skip(first).take(rows).enumerate() {
        let ry = y + 23. + k as f32 * row;
        if target.chosen {
            d.rect(x + 4., ry - 1., w - 8., row - 1., 3., RULE);
        }
        let label = fit(d, &target.name, 11., name - 12.);
        d.text(x + 10., ry + 9., 11., &label, TEXT);
        put(
            d,
            Part::Line(target.route),
            x + 4.,
            ry - 1.,
            name - 2.,
            row - 1.,
        );
        for (i, amount) in target.amounts.iter().enumerate() {
            let cx = x + name + 8. + i as f32 * each;
            let (wide, tall) = ((each - 2.).max(2.), row - 4.);
            let on = target.chosen && i == step;
            d.rect(cx, ry, wide, tall, 1., if on { EDGE } else { WELL });
            let middle = d.py(ry + tall / 2.);
            // Small amounts can be seen as well.
            let least = if *amount == 0. { 0. } else { 2. };
            let far = ((tall / 2. - 1.) * amount.abs().min(1.)).max(least) * amount.signum();
            let fill = mix(WELL, c, if i == step { 1. } else { 0.7 });
            d.rect(cx, middle.min(middle - far), wide, far.abs(), 0., fill);
            d.rect(cx, middle, wide, 1., 0., FAINT);
            put(d, Part::Cell(target.route, i as u8), cx, ry, wide, tall);
        }
    }
    true
}
/// The routes of the chosen modulator, with their amounts.
fn routes(d: &mut Draw<'_>, v: &View<'_>, m: &Modulator, x: f32, y: f32, w: f32, h: f32) {
    d.bezel(x, y, w, h, 5., EDGE, PANEL);
    let lines = v.studio.sway_lines();
    d.bold(x + 10., y + 12., 11., "Moves", TEXT);
    let c = hue(m.id);
    if cells(d, v, m, x, y, w, h) {
        return;
    }
    if lines.is_empty() {
        let key = v.desk.map.label("modulator.assign");
        let text = told!("Nothing yet. Press {key} on a device page and drag its knobs.", key);
        let text = fit(d, &text, 11., w - 24.);
        d.center(x + w / 2., y + h / 2. + 6., 11., &text, DIM);
        return;
    }
    let row = 21.;
    let rows = (((h - 26.) / row).floor() as usize).max(1);
    let at = lines.iter().position(|l| l.chosen).unwrap_or(0);
    let first = (at + 1)
        .saturating_sub(rows)
        .min(lines.len().saturating_sub(rows));
    let count = told!("{at} of {lines}", at = at + 1, lines = lines.len());
    d.right(x + w - 10., y + 12., 10., &count, DIM);
    for (k, l) in lines.iter().skip(first).take(rows).enumerate() {
        let ry = y + 23. + k as f32 * row;
        if l.chosen {
            d.rect(x + 4., ry - 1., w - 8., row - 1., 3., ROUTE_ON);
        }
        let cy = ry + 9.;
        let bar = (w * 0.3).round();
        let end = x + w - 8.;
        let (drop, switch) = (end - 18., end - 18. - 32.);
        let from = switch - 6. - bar;
        let ink = match (l.stale, l.on) {
            (true, _) => FAINT,
            (_, true) => TEXT,
            _ => DIM,
        };
        let mut name = l.name.clone();
        if let Some(o) = l.output {
            name = told!("{o}: {name}", o, name);
        }
        if let Some(quick) = l.quick {
            let how = if quick {
                "every frame"
            } else {
                "every 16 frames"
            };
            name = told!("{name}, {how}", name, how);
        }
        if l.around == Some(true) {
            name = told!("{name}, comes round", name);
        }
        let name = fit(d, &name, 11., from - x - 18.);
        d.text(x + 10., cy, 11., &name, ink);
        put(
            d,
            Part::Line(l.id),
            x + 4.,
            ry - 1.,
            from - x - 6.,
            row - 1.,
        );
        // From the middle, either way.
        d.rect(from, ry + 3., bar, 12., 2., WELL);
        let middle = d.px(from + bar / 2.);
        let to = middle + (bar / 2. - 2.) * l.amount;
        let fill = if l.on && !l.stale {
            mix(WELL, c, 0.75)
        } else {
            CHOICE_HOT
        };
        d.rect(middle.min(to), ry + 4., (to - middle).abs(), 10., 0., fill);
        d.rect(middle, ry + 2., 1., 14., 0., FAINT);
        // In the half that is left free.
        let side = if l.amount < 0. { 0.75 } else { 0.25 };
        d.center(from + bar * side, cy, 10., percent(l.amount), TEXT);
        put(d, Part::Amount(l.id), from, ry, bar, row - 3.);
        let a = Action::Sway(Part::Switch(l.id));
        key(d, switch, ry + 1., 28., 16., l.on, LIT, heat(v, a));
        let text = if l.on { "On" } else { "Off" };
        d.center(switch + 14., cy, 10., text, if l.on { HOT } else { MID });
        put(d, Part::Switch(l.id), switch, ry, 28., row - 3.);
        let a = Action::Sway(Part::Drop(l.id));
        let ink = mix(MID, HOT, heat(v, a) * 2.);
        let (cx, s) = (drop + 9., 3.5);
        d.line(cx - s, cy - s, cx + s, cy + s, 1.5, ink);
        d.line(cx - s, cy + s, cx + s, cy - s, 1.5, ink);
        put(d, Part::Drop(l.id), drop, ry, 18., row - 3.);
    }
}

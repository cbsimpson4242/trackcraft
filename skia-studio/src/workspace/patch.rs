// SPDX-License-Identifier: GPL-3.0-or-later
//! The patch canvas: nodes, cables, live traces and the column beside them.
//! Everything on the canvas is placed by `studio::patch`, which also finds what
//! lies under the pointer, so the two cannot disagree.
use super::*;
use crate::{
    audio::modular::{
        Cable, Family, Kind, Node, Normal, Patch, Signal, Unit, POINT, STEP_HEAD, TRACE,
    },
    studio::patch::{
        along, answers, curve, describe as tell, given, has_meter, knob_text, lit, macros, mark_text,
        places, setting, shape, shown_of, Area, At, Canvas, End, Grab, Home, Key, Loose, Mark, Part,
        Popup, Spot, GRID, HEAD as TITLE, SETTINGS,
    },
};

#[path = "patch/marks.rs"]
mod marks;

const SIDE_W: f32 = 152.;
const STRIP: f32 = 26.;
/// Zoom below which small print is left out, and below which only boxes and
/// cables remain.
const READ: f32 = 0.55;
const PLAIN: f32 = 0.34;

/// Key list, shown over the canvas. Gestures of the pointer come last.
const KEYS: [roll::Line; 56] = [
    (&["patch.add"], "Add a module"),
    (
        &["patch.left", "patch.right", "patch.up", "patch.down"],
        "Focus the next node",
    ),
    (
        &["patch.next", "patch.previous"],
        "Ports and settings of it",
    ),
    (&["patch.enter"], "Connect a port, next choice"),
    (&["patch.raise", "patch.lower"], "Turn a setting or cable"),
    (&["patch.raise-fine", "patch.lower-fine"], "In fine steps"),
    (&["patch.reset"], "Setting back to normal"),
    (&["patch.automate"], "Automate this setting"),
    (&["patch.next-cable"], "Next cable here"),
    (&["patch.follow-cable"], "To its other end"),
    (&["patch.unplug"], "Unplug port or cable"),
    (
        &[
            "patch.extend-left",
            "patch.extend-right",
            "patch.extend-up",
            "patch.extend-down",
        ],
        "Choose more nodes",
    ),
    (&["patch.toggle"], "Choose or skip this node"),
    (&["patch.all"], "Choose all"),
    (
        &[
            "patch.nudge-left",
            "patch.nudge-right",
            "patch.nudge-up",
            "patch.nudge-down",
        ],
        "Move nodes",
    ),
    (
        &[
            "patch.push-left",
            "patch.push-right",
            "patch.push-up",
            "patch.push-down",
        ],
        "In larger steps",
    ),
    (
        &["patch.copy", "patch.cut", "patch.paste"],
        "Copy, cut, paste",
    ),
    (&["patch.duplicate"], "Duplicate"),
    (&["patch.delete"], "Remove nodes or cable"),
    (&["patch.power"], "Bypass nodes, or not"),
    (&["patch.name"], "Name the node"),
    (&["patch.record"], "Recording or wavetable"),
    (&["patch.insert"], "Put a module into a cable"),
    (&["patch.swap"], "Another module, same cables"),
    (&["patch.follow-key"], "Scale from the project's key"),
    (&["patch.text"], "Write a text"),
    (&["patch.frame"], "Frame the chosen nodes"),
    (
        &["patch.next-mark", "patch.previous-mark"],
        "Texts and frames",
    ),
    (&["patch.home"], "Note patch, or the track's"),
    (&["patch.whole"], "Voices, stack and macros"),
    (&["patch.load"], "Load a patch"),
    (&["modules.beside"], "There: add it beside this one"),
    (&["patch.save"], "Save the patch"),
    (&["patch.full"], "Whole window, or not"),
    (&["patch.list"], "Controls as a list"),
    (&["patch.fit"], "Fit into view"),
    (&["patch.zoom-in", "patch.zoom-out"], "Zoom"),
    (&["patch.scroll-up", "patch.scroll-down"], "Scroll"),
    (
        &["patch.scroll-left", "patch.scroll-right"],
        "Scroll sideways",
    ),
    (&["patch.escape"], "Drop cable, close, clear"),
    (&["patch.help"], "This list"),
    (&[], "Drag from port to port to connect"),
    (&[], "Drag a cable's end to move or remove it"),
    (&[], "Drop a cable on empty to add a module"),
    (&[], "Drag a cable to set its amount"),
    (&[], "Drag a setting to turn it, Shift finely"),
    (&[], "Double-click a curve to add a point"),
    (&[], "Double-click a node to swap it"),
    (&[], "Double-click a cable to put a module in"),
    (&[], "Alt+click a setting to automate it"),
    (&[], "Drag on empty to choose, Shift adds"),
    (&[], "Alt or middle drag, or the wheel, scrolls"),
    (&[], "Ctrl+wheel zooms at the pointer"),
    (&[], "Double-click on empty adds a module"),
    (&[], "Right-click a node bypasses it"),
    (&[], "Right-click unplugs, resets or adds"),
];

/// Small print shrinks with the canvas, but never below what can be read.
fn print(size: f32, z: f32) -> f32 {
    (size * z).max(7.5)
}
/// A word of the program is never cut: it gets smaller with the canvas, and on
/// the smallest, or across the edge of it, it is not there at all.
fn word(
    d: &Draw<'_>,
    text: &'static str,
    y: f32,
    size: f32,
    room: f32,
) -> (&'static str, f32) {
    let all = [size, 7.5, 7., 6.5];
    let seen = d.whole(y, size);
    let fits = |s: &f32| seen && *s <= size && d.measure(text, *s) <= room;
    match all.into_iter().find(fits) {
        Some(s) => (text, s),
        None => ("", size),
    }
}
pub(super) fn tint(s: Signal) -> u32 {
    match s {
        Signal::Audio => WIRE_AUDIO,
        Signal::Control => WIRE_CONTROL,
        Signal::Gate => WIRE_GATE,
        Signal::Pitch => WIRE_PITCH,
        Signal::Phase => WIRE_PHASE,
    }
}
fn accent(k: Kind) -> u32 {
    color(k.family() as usize)
}
fn put(d: &mut Draw<'_>, part: Part, x: f32, y: f32, w: f32, h: f32) {
    d.hit(Action::Patch(part), x, y, w, h);
}

pub(super) fn draw(d: &mut Draw<'_>, v: &View<'_>, w: f32, y: f32, h: f32) {
    let Some(t) = v.studio.lane() else { return };
    let c = v.patch;
    if c.help {
        let close = Action::Patch(Part::Do(Key::Help));
        let close = (close, ["patch.help", "patch.escape"]);
        roll::key_list(d, v, "Keys for patches", &KEYS, close, (0., w, y, h));
        return;
    }
    let p = c.drawn(shown_of(t, c.home));
    side(d, v, p, 12., y + 6., SIDE_W, h - 12.);
    let (x, w) = (12. + SIDE_W + 8., w - SIDE_W - 32.);
    strip(d, v, p, x, y + 6., w);
    let (y, h) = (y + 6. + STRIP, h - 12. - STRIP);
    d.bezel(x - 1., y - 1., w + 2., h + 2., 3., EDGE, CANVAS);
    d.clip(x, y, w, h);
    canvas(d, v, c, p, (x, y, w, h));
    put(d, Part::Canvas, x, y, w, h);
    d.restore();
    if let Some(popup) = &c.popup {
        list(d, &popup.on(c.area, Area { x, y, w, h }));
    }
}

// ------------------------------------------------------- strip and column

fn strip(d: &mut Draw<'_>, v: &View<'_>, p: &Patch, x: f32, y: f32, w: f32) {
    let mut at = x;
    // Only while the focus is on a module that has a scale.
    let focus = v.patch.focus.and_then(|id| p.node(id));
    let tonal = focus.filter(|n| n.kind.tonal());
    let follows = tonal.is_some_and(|n| n.tonal);
    for (key, label, lit) in [
        (Key::Add, "Add module", false),
        (Key::Load, "Patches", false),
        (Key::Save, "Save", false),
        (Key::Write, "Text", false),
        (Key::Frame, "Frame", false),
        (Key::Tonal, "Project key", follows),
        (Key::Fit, "Fit", false),
        (Key::Full, "Whole window", v.patch.full),
        (Key::List, "List", false),
        (Key::Help, "Keys", false),
        (
            Key::Home,
            match v.patch.home {
                Home::Track => "Track patch",
                Home::Notes(_) => "Note patch",
            },
            v.patch.home != Home::Track,
        ),
    ] {
        if key == Key::Tonal && tonal.is_none() {
            continue;
        }
        let a = Action::Patch(Part::Do(key));
        // Room for the letter that it has now. Longer keys are in the hint.
        let letter = commands::key_of(v, a);
        let letter = if letter.len() == 1 {
            letter
        } else {
            String::new()
        };
        let lead = if letter.is_empty() {
            0.
        } else {
            d.measure(&letter, 9.) + 6.
        };
        let bw = lead + d.measure(label, 11.) + 18.;
        super::key(d, at, y, bw, 20., lit, LIT, heat(v, a));
        if lead > 0. {
            d.text(at + 9., y + 10., 9., &letter, if lit { HOT } else { DIM });
        }
        let ink = if lit { HOT } else { TEXT };
        d.text(at + 9. + lead, y + 10., 11., label, ink);
        d.hit(a, at, y, bw, 20.);
        at += bw + 5.;
    }
    if focus.is_some_and(|n| crate::audio::curves::places::node_limits(n).is_some()) {
        let wide = d.measure("Edit curve", 10.) + 16.;
        let right = (at + wide).min(x + w);
        curves::opener(d, v, right, y + 1.);
        at = right + 5.;
    }
    if focus.is_some_and(|n| n.kind.tabled().is_some()) {
        let wide = d.measure("Edit table", 10.) + 16.;
        let right = (at + wide).min(x + w);
        tables::opener(d, v, right, y + 1.);
        at = right + 5.;
    }
    let (nodes, cables) = (lang::count(p.nodes.len(), "node"), lang::count(p.cables.len(), "cable"));
    let text = format!("{nodes}, {cables}");
    if x + w - at > d.measure(&text, 11.) + 16. {
        d.right(x + w, y + 10., 11., &text, DIM);
    }
}
/// Settings of the whole patch, then its macro knobs.
fn side(d: &mut Draw<'_>, v: &View<'_>, p: &Patch, x: f32, y: f32, w: f32, h: f32) {
    d.bezel(x, y, w, h, 5., EDGE, PANEL);
    let count = macros(p).count();
    let line = ((h - 14.) / (SETTINGS.len() as f32 + 1.)).clamp(16., 23.);
    let ring = |d: &mut Draw<'_>, k: usize, y: f32| {
        if v.patch.panel == Some(k) {
            d.rect(x + 3., y - 1., w - 6., line, 4., TEXT);
            d.rect(x + 5., y + 1., w - 10., line - 4., 3., INK);
        }
    };
    for (k, label) in SETTINGS.iter().enumerate() {
        let ry = y + 6. + k as f32 * line;
        let a = Action::Patch(Part::Setting(k));
        ring(d, k, ry);
        let lit = k == 0 && p.enabled;
        super::key(d, x + 6., ry + 1., w - 12., line - 4., lit, LIT, heat(v, a));
        let cy = ry + (line - 2.) / 2.;
        d.text(x + 14., cy, 11., label, if lit { HOT } else { TEXT });
        d.right(
            x + w - 14.,
            cy,
            11.,
            setting(p, k, v.patch.own),
            if lit { HOT } else { MID },
        );
        d.hit(a, x + 6., ry, w - 12., line - 1.);
    }
    let top = y + 10. + SETTINGS.len() as f32 * line;
    let rows = ((y + h - top - 6.) / 36.).floor().max(0.) as usize;
    if rows == 0 {
        return;
    }
    if count == 0 {
        d.text(x + 10., top + 10., 10., "Macro and Toggle in", DIM);
        d.text(x + 10., top + 23., 10., "show knobs here", DIM);
        return;
    }
    // Two columns once one is not enough.
    let columns = if count > rows { 2 } else { 1 };
    let cw = (w - 12.) / columns as f32;
    for (k, n) in macros(p).enumerate().take(rows * columns) {
        let (cx, cy) = (
            x + 6. + (k % columns) as f32 * cw,
            top + (k / columns) as f32 * 36.,
        );
        let a = Action::Patch(Part::Macro(k));
        if v.patch.panel == Some(SETTINGS.len() + k) {
            d.rect(cx, cy, cw - 2., 34., 4., TEXT);
            d.rect(cx + 2., cy + 2., cw - 6., 30., 3., INK);
        }
        if n.kind != Kind::Macro {
            let on = lit(v.patch, p, n);
            let (bx, by) = (cx + 6., cy + 6.);
            if n.kind == Kind::ToggleIn {
                super::key(d, bx, by, 24., 22., on, LIT, heat(v, a));
                let ink = if on { HOT } else { DIM };
                d.circle(bx + 12., by + 11., 4., ink);
            } else {
                // A lamp has no edge to press.
                d.circle(bx + 12., by + 11., 6., INK);
                d.circle(bx + 12., by + 11., 4.5, if on { HOT } else { FAINT });
            }
            let name = fit(d, n.title(), 11., cw - 40.);
            d.text(cx + 36., cy + 11., 11., &name, TEXT);
            if columns == 1 {
                let text = if on { "On" } else { "Off" };
                d.text(cx + 36., cy + 24., 10., text, if on { HOT } else { MID });
            }
            d.hit(a, cx, cy, cw - 2., 34.);
            continue;
        }
        let origin = if n.params[1] > 0. { 0.5 } else { 0. };
        dial(
            d,
            cx + 18.,
            cy + 17.,
            11.,
            n.params[0],
            origin,
            RED,
            0,
            heat(v, a),
        );
        let room = cw - 40.;
        let name = fit(d, n.title(), 11., room);
        d.text(cx + 36., cy + 11., 11., &name, TEXT);
        if columns == 1 {
            d.text(cx + 36., cy + 24., 10., knob_text(n, 0), MID);
        }
        d.hit(a, cx, cy, cw - 2., 34.);
    }
}

// ----------------------------------------------------------------- canvas

fn canvas(
    d: &mut Draw<'_>,
    v: &View<'_>,
    c: &Canvas,
    p: &Patch,
    (x, y, w, h): (f32, f32, f32, f32),
) {
    // Drawn before the first click tells the model where the canvas is.
    let mut here = Place {
        x: c.view.x,
        y: c.view.y,
        z: c.view.zoom,
        ax: x,
        ay: y,
    };
    here.z = here.z.max(0.05);
    dots(d, &here, w, h);
    marks::frames(d, c, p, &here);
    marks::texts(d, c, p, &here);
    let all = places(p);
    let index: std::collections::HashMap<u16, usize> = (p.nodes.iter().enumerate())
        .map(|(i, n)| (n.id, i))
        .collect();
    let end = |e: End| -> Option<(f32, f32)> {
        let (End::In(id, k) | End::Out(id, k)) = e;
        let i = *index.get(&id)?;
        let s = shape(p.nodes[i].kind);
        let q = match e {
            End::In(..) => s.input(k as usize),
            End::Out(..) => s.output(k as usize),
        };
        Some((all[i][0] as f32 * GRID + q.0, all[i][1] as f32 * GRID + q.1))
    };
    let carries = |c: &Cable| {
        let outs = p.nodes.get(*index.get(&c.from)?)?.kind.info().outs;
        outs.get(c.output as usize).map(|o| o.signal)
    };
    let hovered = match c.hover {
        Some(Spot::Cable(k)) if c.grab().is_none() && over(v) => Some(k),
        _ => None,
    };
    let near_focus = |k: &Cable| match (c.focus, c.at) {
        (Some(id), At::In(i)) => (k.to, k.input) == (id, i),
        (Some(id), At::Out(i)) => (k.from, k.output) == (id, i),
        _ => false,
    };
    let mut last = vec![];
    for k in &p.cables {
        let (Some(a), Some(b)) = (end(End::Out(k.from, k.output)), end(End::In(k.to, k.input)))
        else {
            continue;
        };
        let line = curve(here.at(a), here.at(b));
        let (l, r) = (
            line[0].0.min(line[3].0) - 80.,
            line[0].0.max(line[3].0) + 80.,
        );
        let (t, u) = (line[0].1.min(line[3].1), line[0].1.max(line[3].1));
        if r < x || l > x + w || u < y || t > y + h {
            continue;
        }
        let ink = carries(k).map_or(MID, tint);
        let picked = c.cable.is_some_and(|q| q.parallel(k));
        let warm = hovered.is_some_and(|q| q.parallel(k)) || near_focus(k);
        if picked || warm {
            last.push((line, *k, ink, picked));
        } else {
            wire(d, &line, here.z, k.amount, mix(ink, INK, 0.25));
        }
    }
    let voiced = p.voiced();
    for (i, n) in p.nodes.iter().enumerate() {
        node(
            d,
            v,
            c,
            p,
            i,
            n,
            &here.node(all[i], n.kind),
            voiced[i],
            (x, y, w, h),
        );
    }
    for (line, k, ink, picked) in last {
        if picked {
            wire(d, &line, here.z * 2.2, 1., TEXT);
        }
        wire(d, &line, here.z * 1.3, k.amount, mix(ink, LIFT, 0.25));
        let m = along(&line, 0.5);
        tag(d, m.0, m.1, &told!("{amount:+.2}", amount = k.amount), picked);
    }
    // The value in full, over the setting that is turned or pointed at.
    let told = match (c.grab(), c.hover) {
        (Some(Grab::Knob(id, k, _)), _) => Some((*id, At::Knob(*k))),
        (Some(Grab::Steps(id) | Grab::Point(id, _)), _) => Some((*id, c.at)),
        (None, Some(Spot::Knob(id, k))) if over(v) => Some((id, At::Knob(k))),
        (None, Some(Spot::Step(id, k))) if over(v) => Some((id, At::Step(k))),
        (None, _) if c.panel.is_none() => c.focus.map(|id| (id, c.at)),
        _ => None,
    };
    if let Some((id, part)) = told.filter(|_| c.popup.is_none() && here.z >= PLAIN) {
        if let Some(&i) = index.get(&id) {
            let (n, s) = (&p.nodes[i], shape(p.nodes[i].kind));
            let spot = match part {
                At::Knob(k) => {
                    let a = s.knobs[k as usize];
                    Some((k as usize, a.x + a.w / 2., a.y + a.h))
                }
                At::Param(k) => s.curve.zip(n.curve()).map(|(a, curve)| {
                    let from = n.kind.drawn().unwrap_or(0);
                    let point = (k as usize - from - 1) / POINT;
                    let q = curve.place(point);
                    let y = a.y + a.h * (0.5 - q.1 * 0.48);
                    (k as usize, a.x + a.w * q.0, y.max(a.y + 14.))
                }),
                At::Step(k) => s.bars.map(|b| {
                    let cell = b.w / n.params[0].max(1.);
                    (STEP_HEAD + k as usize, b.x + cell * (k as f32 + 0.5), b.y)
                }),
                _ => None,
            };
            if let Some((k, x, y)) = spot {
                let at = here.at((all[i][0] as f32 * GRID + x, all[i][1] as f32 * GRID + y));
                let text = match part {
                    // Three settings share one point.
                    At::Param(_) => told!("{name} {value}", name = n.kind.info().params[k].name, value = value(v, n, k)),
                    _ => value(v, n, k),
                };
                let drop = if matches!(part, At::Knob(_)) {
                    9.
                } else {
                    -12.
                };
                tag(d, at.0, at.1 + drop, &text, true);
            }
        }
    }
    // A cable on its way to another port.
    let loose = match c.grab() {
        Some(Grab::Wire(w)) => Some((*w, c.pointer)),
        _ => c.wire.map(|w| (w, None)),
    };
    if let Some((w, pointer)) = loose {
        let from = end(w.end).map(|q| here.at(q));
        let to = pointer.or_else(|| {
            // Led by the keys: to the focused port, or just off the node.
            let id = c.focus?;
            match c.at {
                At::In(i) => end(End::In(id, i)),
                At::Out(i) => end(End::Out(id, i)),
                _ => None,
            }
            .map(|q| here.at(q))
        });
        if let Some(a) = from {
            let b = to.filter(|b| (b.0 - a.0).hypot(b.1 - a.1) > 2.);
            let b = b.unwrap_or((a.0 + 40. * here.z, a.1 + 24. * here.z));
            loose_end(d, p, w, a, b, here.z);
        }
    }
    if let (Some(Grab::Band(a, _)), Some(b)) = (c.grab(), c.pointer) {
        let a = here.at(*a);
        let (l, t) = (a.0.min(b.0), a.1.min(b.1));
        let (r, u) = (a.0.max(b.0), a.1.max(b.1));
        frame(d, l, t, r - l, u - t, HOT);
    }
    if p.nodes.is_empty() && p.remarks.is_empty() {
        let (cx, cy) = (x + w / 2., y + h / 2.);
        d.center(cx, cy - 12., 14., "An empty patch", TEXT);
        d.center(
            cx,
            cy + 10.,
            11.,
            "Press A or double-click to add a module, or P to start from a finished patch.",
            MID,
        );
    }
}
fn over(v: &View<'_>) -> bool {
    v.hover == Some(Action::Patch(Part::Canvas))
}

/// From canvas units to the window.
struct Place {
    x: f32,
    y: f32,
    z: f32,
    ax: f32,
    ay: f32,
}
impl Place {
    fn at(&self, q: (f32, f32)) -> (f32, f32) {
        (
            (q.0 - self.x) * self.z + self.ax,
            (q.1 - self.y) * self.z + self.ay,
        )
    }
    fn node(&self, at: [i16; 2], kind: Kind) -> Boxed {
        let (x, y) = self.at((at[0] as f32 * GRID, at[1] as f32 * GRID));
        let s = shape(kind);
        Boxed {
            x,
            y,
            w: s.w * self.z,
            h: s.h * self.z,
            z: self.z,
        }
    }
}
/// A node's box in the window.
struct Boxed {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    z: f32,
}
fn dots(d: &mut Draw<'_>, here: &Place, w: f32, h: f32) {
    let mut step = GRID * 4.;
    while step * here.z < 18. {
        step *= 2.;
    }
    let (fx, fy) = ((here.x / step).floor(), (here.y / step).floor());
    let (nx, ny) = (w / here.z / step + 2., h / here.z / step + 2.);
    for i in 0..nx as i32 {
        for j in 0..ny as i32 {
            let q = here.at(((fx + i as f32) * step, (fy + j as f32) * step));
            d.rect(q.0, q.1, 1., 1., 0., DOT);
        }
    }
}
fn wire(d: &mut Draw<'_>, line: &[(f32, f32); 4], z: f32, amount: f32, c: u32) {
    let far = (line[3].0 - line[0].0).hypot(line[3].1 - line[0].1);
    let n = ((far / 14.) as usize).clamp(8, 28);
    let points: Vec<_> = (0..=n).map(|i| along(line, i as f32 / n as f32)).collect();
    // Weak cables are thinner. Nothing gets lost altogether.
    let wide = 1. + 1.4 * amount.abs().min(1.5);
    d.path(&points, (wide * z).max(1.), c);
}
fn tag(d: &mut Draw<'_>, x: f32, y: f32, text: impl Show, on: bool) {
    let text = &text.said();
    let w = d.measure(text, 10.) + 10.;
    let rim = if on { TEXT } else { FAINT };
    d.bezel(x - w / 2., y - 8., w, 16., 4., rim, WELL);
    d.center(x, y, 10., text, TEXT);
}
fn loose_end(d: &mut Draw<'_>, p: &Patch, w: Loose, a: (f32, f32), b: (f32, f32), z: f32) {
    let node = |id| p.node(id).map(|n| n.kind.info());
    let (line, s) = match w.end {
        End::Out(id, i) => (
            curve(a, b),
            node(id).and_then(|k| Some(k.outs.get(i as usize)?.signal)),
        ),
        End::In(id, i) => (
            curve(b, a),
            node(id).and_then(|k| Some(k.ins.get(i as usize)?.signal)),
        ),
    };
    let ink = s.map_or(MID, tint);
    wire(d, &line, z.max(0.7) * 1.3, 1., mix(ink, LIFT, 0.3));
    d.circle(b.0, b.1, 4., ink);
}
/// Hairline frame of whole pixels.
fn frame(d: &mut Draw<'_>, x: f32, y: f32, w: f32, h: f32, c: u32) {
    let ((x, y, w, h), (ux, uy)) = (d.snap(x, y, w, h), d.unit());
    d.rect(x, y, w, uy, 0., c);
    d.rect(x, y + h - uy, w, uy, 0., c);
    d.rect(x, y, ux, h, 0., c);
    d.rect(x + w - ux, y, ux, h, 0., c);
}
/// Each kind of signal has a shape as well as a colour.
fn port(d: &mut Draw<'_>, s: Signal, x: f32, y: f32, r: f32, on: bool, ring: bool) {
    let c = tint(s);
    let face = if on { c } else { WELL };
    let draw = |d: &mut Draw<'_>, r: f32, c: u32| match s {
        Signal::Audio => d.circle(x, y, r, c),
        Signal::Gate => d.rect(x - r * 0.85, y - r * 0.85, r * 1.7, r * 1.7, 0., c),
        Signal::Control => d.poly(
            &[
                (x, y - r * 1.15),
                (x + r * 1.15, y),
                (x, y + r * 1.15),
                (x - r * 1.15, y),
            ],
            c,
        ),
        Signal::Pitch => d.poly(
            &[
                (x - r, y + r * 0.8),
                (x, y - r * 1.05),
                (x + r, y + r * 0.8),
            ],
            c,
        ),
        Signal::Phase => d.poly(
            &[(x - r * 0.8, y - r), (x + r * 1.1, y), (x - r * 0.8, y + r)],
            c,
        ),
    };
    if ring {
        d.circle(x, y, r + 4.5, TEXT);
        d.circle(x, y, r + 2.8, INK);
    }
    draw(d, r + 1.2, INK);
    draw(d, r, c);
    if !on {
        draw(d, r * 0.52, face);
    }
}

#[allow(clippy::too_many_arguments)]
fn node(
    d: &mut Draw<'_>,
    v: &View<'_>,
    c: &Canvas,
    p: &Patch,
    i: usize,
    n: &Node,
    b: &Boxed,
    voiced: bool,
    (vx, vy, vw, vh): (f32, f32, f32, f32),
) {
    let z = b.z;
    if b.x > vx + vw + 12. || b.x + b.w < vx - 12. || b.y > vy + vh || b.y + b.h < vy {
        return;
    }
    let (info, s, hue) = (n.kind.info(), shape(n.kind), accent(n.kind));
    let focus = c.focus == Some(n.id) && c.panel.is_none();
    let chosen = c.chosen.contains(&n.id);
    let hover = c.hover.filter(|_| over(v) && c.popup.is_none());
    let rim = if focus && c.at == At::Body {
        TEXT
    } else if chosen {
        HOT
    } else if focus {
        MID
    } else {
        NODE_RIM
    };
    if focus || chosen {
        d.rect(b.x - 2., b.y - 2., b.w + 4., b.h + 4., 6. * z, rim);
        d.rect(b.x - 1., b.y - 1., b.w + 2., b.h + 2., 5. * z, INK);
    }
    let face = if n.on { NODE } else { NODE_OFF };
    d.bezel(b.x, b.y, b.w, b.h, 5. * z, rim, face);
    let warm = hover == Some(Spot::Node(n.id));
    let top = mix(face, hue, if n.on { 0.3 } else { 0.1 });
    let top = if warm { mix(top, LIFT, 0.08) } else { top };
    d.rect(b.x + 1., b.y + 1., b.w - 2., (TITLE - 2.) * z, 4. * z, top);
    d.rect(b.x + 1., b.y + 1., 3. * z, (TITLE - 2.) * z, 1., hue);
    let ink = if n.on { TEXT } else { DIM };
    let plain = z < PLAIN;
    let title = if n.on {
        n.title().to_string()
    } else {
        told!("{n} (off)", n = n.title())
    };
    let size = print(11., z);
    let room = b.w - 12. * z - if voiced { 16. * z } else { 0. };
    let title = fit_bold(d, &title, size, room);
    d.bold(b.x + 8. * z, b.y + TITLE / 2. * z, size, &title, ink);
    if voiced && !plain {
        // Stacked cards: it runs once for every voice.
        for k in 0..3 {
            let (x, y) = (
                b.x + b.w - (14. - k as f32 * 3.) * z,
                b.y + (6. + k as f32 * 2.5) * z,
            );
            d.rect(
                x,
                y,
                4.5 * z,
                3.5 * z,
                0.,
                mix(top, TEXT, 0.35 + k as f32 * 0.2),
            );
        }
    }
    if plain {
        return;
    }
    if let Some(a) = s.screen {
        let (x, y) = (b.x + a.x * z, b.y + a.y * z);
        d.bezel(x, y, a.w * z, a.h * z, 2., INK, WELL);
        if has_meter(n.kind) {
            let level = c.levels.get(i).copied().unwrap_or(0.);
            let to = meter_at(level) * (a.w * z - 4.);
            if level > 0.002 {
                let ink = if level > 1. { HOT } else { hue };
                d.rect(x + 2., y + 2., to, a.h * z - 4., 0., ink);
            }
        } else {
            let quiet = !matches!(c.traces.get(i), Some(Some(t)) if t.peak > 0.);
            let here = (x, y, a.w * z, a.h * z);
            if n.kind.records() && (quiet || n.sample.is_none()) {
                recording(d, n, here, z, hue);
            } else if answers(n.kind) {
                marks::response(d, n, here, z, hue, v.patch.own);
            } else if n.kind.pictured() > 0 {
                let k = p.picture(n.id);
                let shown = k.and_then(|k| c.pictures.get(k)?.as_ref());
                marks::picture(d, n, shown, here, z);
            } else if n.kind == Kind::Readout {
                let now = c.traces.get(i).and_then(|t| Some(t.as_ref()?.now));
                let text = now.map_or("-".into(), |v| marks::in_unit(n.params[0], v));
                let (cx, cy) = (x + a.w * z / 2., y + a.h * z / 2.);
                d.center(cx, cy, print(17., z), &text, mix(hue, TEXT, 0.5));
            } else {
                trace(d, c, i, (x, y, a.w * z, a.h * z), hue);
            }
        }
    }
    let small = z >= READ;
    let feeds = |k: usize| {
        p.cables
            .iter()
            .any(|q| (q.to, q.input as usize) == (n.id, k))
    };
    let used = |k: usize| {
        p.cables
            .iter()
            .any(|q| (q.from, q.output as usize) == (n.id, k))
    };
    // Longer names win where only one side has a port in this row.
    let both = |k: usize| k < info.ins.len() && k < info.outs.len();
    for (k, q) in info.ins.iter().enumerate() {
        let (px, py) = (b.x, b.y + s.input(k).1 * z);
        let on = feeds(k);
        let ring = focus && c.at == At::In(k as u8) || hover == Some(Spot::In(n.id, k as u8));
        port(d, q.signal, px, py, 3.6 * z.max(0.6), on, ring);
        if small {
            let room = if both(k) { 0.48 } else { 0.9 } * b.w - 10. * z;
            let (name, size) = word(d, q.name, py, print(9.5, z), room);
            let follows = matches!(q.normal, Normal::Pitch | Normal::Gate) && !on;
            // Played by the note until something else is connected.
            d.text(
                px + 9. * z,
                py,
                size,
                name,
                if on || follows { MID } else { DIM },
            );
        }
    }
    for (k, q) in info.outs.iter().enumerate() {
        let (px, py) = (b.x + b.w, b.y + s.output(k).1 * z);
        let ring = focus && c.at == At::Out(k as u8) || hover == Some(Spot::Out(n.id, k as u8));
        port(d, q.signal, px, py, 3.6 * z.max(0.6), used(k), ring);
        if small {
            let room = if both(k) { 0.48 } else { 0.9 } * b.w - 10. * z;
            let (name, size) = word(d, q.name, py, print(9.5, z), room);
            d.right(px - 9. * z, py, size, name, MID);
        }
    }
    let busy = match c.grab() {
        Some(Grab::Knob(id, k, _)) if *id == n.id => Some(*k as usize),
        _ => None,
    };
    for (k, a) in s.knobs.iter().enumerate() {
        let (x, y) = (b.x + a.x * z, b.y + a.y * z);
        let on = focus && c.at == At::Knob(k as u8);
        let warm = hover == Some(Spot::Knob(n.id, k as u8));
        let lit = on || warm || busy == Some(k);
        knob(d, v, n, k, (x, y, a.w * z, a.h * z), z, lit, on);
    }
    if let Some(a) = s.curve {
        let at = (b.x + a.x * z, b.y + a.y * z, a.w * z, a.h * z);
        let on = match (focus, c.at, n.kind.drawn()) {
            (true, At::Param(k), Some(from)) => Some(k as usize - from - 1),
            (true, At::Knob(0 | 1), None) => Some(0),
            _ => None,
        };
        let warm = match hover {
            Some(Spot::Point(id, k)) if id == n.id => Some(k as usize),
            Some(Spot::Pad(id)) if id == n.id => Some(0),
            _ => None,
        };
        marks::curve(d, n, at, z, hue, on, warm);
    }
    if let Some(a) = s.bars {
        let at = (b.x + a.x * z, b.y + a.y * z, a.w * z, a.h * z);
        let on = match (focus, c.at) {
            (true, At::Step(k)) => Some(k as usize),
            _ => None,
        };
        bars(d, v, n, at, hue, on);
    }
}
/// What a Sample module holds, or how to give it something.
fn recording(d: &mut Draw<'_>, n: &Node, (x, y, w, h): (f32, f32, f32, f32), z: f32, hue: u32) {
    let mid = y + h / 2.;
    let Some(s) = &n.sample else {
        if z >= READ {
            d.center(
                x + w / 2.,
                mid,
                print(9.5, z),
                "W takes a clip's audio",
                MID,
            );
        }
        return;
    };
    let bars = ((w - 6.) / 3.).max(1.) as usize;
    for (k, level) in s.outline(bars).into_iter().enumerate() {
        let tall = (level * (h - 6.)).max(1.);
        d.rect(x + 3. + k as f32 * 3., mid - tall / 2., 2., tall, 0., hue);
    }
}
/// A setting in words. A sidechain names its track.
fn value(v: &View<'_>, n: &Node, k: usize) -> String {
    if given(n, k) {
        // Short, as the keys are narrow.
        return say("Key").into();
    }
    if n.kind == Kind::Sidechain && k == 0 && n.params[0] > 0. {
        let mut all = v.session.tracks.iter();
        let heard = all.find(|t| t.lane.routing.id as f32 == n.params[0]);
        return heard.map_or(say("Gone").into(), |t| t.lane.name.clone());
    }
    knob_text(n, k)
}
/// What a node did lately. Quiet ones show their middle line.
fn trace(d: &mut Draw<'_>, c: &Canvas, i: usize, (x, y, w, h): (f32, f32, f32, f32), hue: u32) {
    let mid = d.py(y + h / 2.);
    d.rect(x + 2., mid, w - 4., 1., 0., LINE_THIN);
    let Some(Some(t)) = c.traces.get(i) else {
        return;
    };
    let most = t.points.iter().fold(0f32, |a, v| a.max(v.abs()));
    let least = t.points.iter().fold(0f32, |a, v| a.min(*v));
    if most < 1e-4 {
        return;
    }
    // Signals that never go below zero use the whole height.
    let up = least >= -1e-3;
    let gain = 1. / most.max(1.);
    let points: Vec<_> = t
        .points
        .iter()
        .enumerate()
        .map(|(k, v)| {
            let px = x + 3. + (w - 6.) * k as f32 / (TRACE - 1) as f32;
            let v = v * gain;
            let py = if up {
                y + h - 4. - v * (h - 8.)
            } else {
                y + h / 2. - v * (h / 2. - 3.)
            };
            (px, py)
        })
        .collect();
    d.path(&points, 1.4, mix(hue, LIFT, 0.25));
}
#[allow(clippy::too_many_arguments)]
fn knob(
    d: &mut Draw<'_>,
    v: &View<'_>,
    n: &Node,
    k: usize,
    (x, y, w, h): (f32, f32, f32, f32),
    z: f32,
    lit: bool,
    focus: bool,
) {
    let spec = &n.kind.info().params[k];
    let value = n.params[k];
    let (cx, cy) = (x + w / 2., y + 14. * z);
    if focus {
        d.rect(x, y, w, h - 1., 4., TEXT);
        d.rect(x + 1.5, y + 1.5, w - 3., h - 4., 3., INK);
    }
    let on = if n.on { RED } else { FAINT };
    if matches!(spec.unit, Unit::Choice(_) | Unit::Port) || n.kind == Kind::Sidechain && k == 0 {
        // A choice shows its name on a key.
        let face = if lit { CHOICE_HOT } else { CHOICE };
        d.bezel(
            x + 1.5 * z,
            cy - 8. * z,
            w - 3. * z,
            16. * z,
            3. * z,
            CHOICE_EDGE,
            face,
        );
        if z >= READ {
            let text = fit(d, self::value(v, n, k), print(9., z), w - 5. * z);
            d.center(cx, cy, print(9., z), &text, TEXT);
        }
        let area = (x + 1.5 * z, cy - 8. * z, w - 3. * z, 16. * z);
        modulation::node_marks(d, v, n.id, k, area, false);
    } else {
        let r = 10. * z;
        let (from, sweep) = (135., 270.);
        let at = spec.norm(value);
        // Settings with a middle turn both ways from it.
        let zero = if spec.min < 0. && !spec.log {
            spec.norm(0.)
        } else {
            0.
        };
        let wide = (2.6 * z).max(1.2);
        d.arc(cx, cy, r, from, sweep, wide, GROOVE);
        if (at - zero).abs() > 0.002 {
            d.arc(
                cx,
                cy,
                r,
                from + sweep * zero,
                sweep * (at - zero),
                wide,
                on,
            );
        }
        d.circle(cx, cy, r * 0.62, if lit { CAP_HOT } else { CAP });
        let (a, b) = (
            polar(cx, cy, r * 0.12, from + sweep * at),
            polar(cx, cy, r * 0.62, from + sweep * at),
        );
        d.line(a.0, a.1, b.0, b.1, (1.8 * z).max(1.), TEXT);
        modulation::node_marks(d, v, n.id, k, (cx - r, cy - r, 2. * r, 2. * r), true);
    }
    if z >= READ {
        let (text, size) = word(d, spec.name, y + 32. * z, print(8.5, z), w - 1.);
        d.center(
            cx,
            y + 32. * z,
            size,
            text,
            if lit { TEXT } else { DIM },
        );
    }
}
/// The steps of a sequence. The one that plays now is marked while the module
/// follows the song.
fn bars(
    d: &mut Draw<'_>,
    v: &View<'_>,
    n: &Node,
    (x, y, w, h): (f32, f32, f32, f32),
    hue: u32,
    focus: Option<usize>,
) {
    d.bezel(x - 1., y - 1., w + 2., h + 2., 2., INK, WELL);
    let count = n.params[0].max(1.) as usize;
    let cell = w / count as f32;
    let spec = &n.kind.info().params[STEP_HEAD];
    let zero = if spec.min < 0. { 0.5 } else { 0. };
    let now = v.playing.then(|| {
        let s = v.session.section(v.cursor);
        let beats = s.beats + (v.cursor - s.frame.min(v.cursor)) as f64 / super::beat(&s);
        (beats / n.params[1] as f64).floor() as i64
    });
    let now = now.map(|k| k.rem_euclid(count as i64) as usize);
    for k in 0..count {
        let bx = x + k as f32 * cell;
        if k % 4 == 0 && k > 0 {
            d.rect(bx, y, 1., h, 0., LINE_HIGH);
        }
        let value = n.params[STEP_HEAD + k];
        let ink = if now == Some(k) {
            mix(hue, LIFT, 0.45)
        } else {
            hue
        };
        let gap = (cell * 0.12).clamp(0.5, 2.);
        let (l, bw) = (bx + gap, (cell - 2. * gap).max(1.));
        if matches!(n.kind, Kind::GateSteps | Kind::AccentSteps) {
            match value as u8 {
                0 => d.rect(l, y + h - 3., bw, 2., 0., GROOVE),
                1 => d.rect(l, y + h * 0.3, bw, h * 0.7 - 1., 1., ink),
                2 if n.kind == Kind::AccentSteps => {
                    // Taller and brighter than a plain one.
                    let ink = mix(ink, HOT, 0.6);
                    d.rect(l, y + 1., bw, h - 2., 1., ink);
                }
                // Tied to the next: no gap on the right.
                _ => d.rect(
                    l,
                    y + h * 0.3,
                    cell - gap,
                    h * 0.7 - 1.,
                    0.,
                    mix(ink, INK, 0.25),
                ),
            }
        } else {
            let at = spec.norm(value);
            let (a, b) = (at.max(zero), at.min(zero));
            let top = y + 1. + (h - 2.) * (1. - a);
            let tall = ((h - 2.) * (a - b)).max(1.5);
            d.rect(l, top.min(y + h - 2.5), bw, tall, 0., ink);
        }
        if focus == Some(k) {
            frame(d, bx, y, cell, h, TEXT);
        }
    }
}

// ------------------------------------------------------------------ lists

fn list(d: &mut Draw<'_>, p: &Popup) {
    let a = p.area;
    d.rect(a.x - 3., a.y - 1., a.w + 6., a.h + 6., 7., INK);
    d.bezel(a.x, a.y, a.w, a.h, 6., MID, POPUP);
    put(d, Part::Popup, a.x, a.y, a.w, a.h);
    d.bold(a.x + 12., a.y + 13., 11., p.title, TEXT);
    let found = match p.rows.len() {
        0 => say("Nothing found").into(),
        1 => say("1 match").into(),
        n => told!("{n} matches", n),
    };
    d.right(a.x + a.w - 12., a.y + 13., 10., &found, DIM);
    d.bezel(a.x + 8., a.y + 25., a.w - 16., 24., 4., FAINT, WELL);
    let ink = if p.text.is_empty() { DIM } else { TEXT };
    // Of a long text the end, where the typing is.
    let line = p.text.replace('\n', " / ");
    let mut text = if line.is_empty() {
        fit(d, p.hint(), 12., a.w - 40.)
    } else {
        line
    };
    while !p.text.is_empty() && d.measure(&text, 12.) > a.w - 40. {
        let cut = text.char_indices().nth(4).map_or(text.len(), |c| c.0);
        text.drain(..cut);
    }
    d.text(a.x + 16., a.y + 37., 12., &text, ink);
    let caret = if p.text.is_empty() {
        0.
    } else {
        d.measure(&text, 12.) + 1.
    };
    d.caret(a.x + 16. + caret, a.y + 30., 14.);
    if let Some(text) = p.about().filter(|_| p.tells()) {
        d.text(a.x + 12., a.y + 62., 10., text, MID);
    }
    // Families of modules stand beside them.
    let a = match p.families() {
        None => a,
        Some(n) => {
            let shown = p.shown();
            for k in (0..=n).skip(p.side).take(shown) {
                let y = a.y + p.head() + (k - p.side) as f32 * Popup::LINE;
                let on = p.family == k.checked_sub(1);
                if on {
                    d.rect(a.x + 6., y, Popup::SIDE - 10., Popup::LINE - 1., 3., ROW_ON);
                }
                let name = match k.checked_sub(1) {
                    None => "All modules",
                    Some(f) => Family::ALL[f].name(),
                };
                let cy = y + Popup::LINE / 2. - 0.5;
                if let Some(f) = k.checked_sub(1) {
                    d.rect(a.x + 9., y + 6., 3., Popup::LINE - 13., 1., color(f));
                }
                let name = fit(d, name, 11., Popup::SIDE - 26.);
                d.text(a.x + 17., cy, 11., &name, if on { TEXT } else { MID });
            }
            further(d, (a.x + Popup::SIDE - 4., a.y + p.head()), p.side, shown, n + 1);
            let line = d.px(a.x + Popup::SIDE);
            d.rect(
                line,
                a.y + p.head(),
                1.,
                a.h - p.head() - 6.,
                0.,
                EDGE,
            );
            crate::studio::patch::Area {
                x: a.x + Popup::SIDE,
                w: a.w - Popup::SIDE,
                ..a
            }
        }
    };
    for i in 0..p.shown() {
        let k = p.top + i;
        let Some(r) = p.row(k) else { break };
        let y = a.y + p.head() + i as f32 * Popup::LINE;
        let on = k == p.pick;
        if on {
            d.rect(a.x + 6., y, a.w - 12., Popup::LINE - 1., 3., LIT);
            d.rect(a.x + 6., y + 3., 3., Popup::LINE - 7., 1., HOT);
        }
        let cy = y + Popup::LINE / 2. - 0.5;
        let side = fit(d, &r.side, 10., a.w * 0.42);
        d.right(a.x + a.w - 14., cy, 10., &side, if on { MID } else { DIM });
        let room = a.w - 40. - d.measure(&side, 10.);
        let label = fit(d, &r.label, 12., room);
        d.text(a.x + 16., cy, 12., &label, TEXT);
    }
    let at = (a.x + a.w - 5., a.y + p.head());
    further(d, at, p.top, p.shown(), p.rows.len());
}
/// How far down a list that has more lines than are shown this is.
fn further(d: &mut Draw<'_>, (x, y): (f32, f32), top: usize, shown: usize, all: usize) {
    if all > shown {
        let tall = shown as f32 * Popup::LINE;
        let part = tall / all as f32;
        d.rect(x, y + part * top as f32, 2., part * shown as f32, 1., FAINT);
    }
}

/// Status line text for whatever is under the pointer.
pub(super) fn describe(v: &View<'_>, part: Part) -> String {
    let Some(t) = v.studio.lane() else {
        return String::new();
    };
    let c = v.patch;
    let p = c.shown(shown_of(t, c.home));
    match part {
        Part::Setting(k) => match SETTINGS.get(k) {
            Some(name) => told!("{name}: {setting}", name, setting = setting(p, k, c.own)),
            None => String::new(),
        },
        Part::Macro(k) => macros(p).nth(k).map_or(String::new(), |n| {
            let state = || if lit(c, p, n) { "on" } else { "off" };
            match n.kind {
                Kind::ToggleIn => told!("{n}: {state} • click to turn it over", n = n.title(), state = state()),
                Kind::ToggleOut => told!("{n}: {state}", n = n.title(), state = state()),
                _ => told!("{n}: {knob_text} • drag up or down", n = n.title(), knob_text = knob_text(n, 0)),
            }
        }),
        Part::Popup => match c.popup.as_ref().and_then(|p| p.about()) {
            Some(text) => text.into(),
            None => say("Enter takes the marked line, Esc closes the list").into(),
        },
        // Registered actions, which say it better.
        Part::Do(_) => String::new(),
        Part::Canvas if c.popup.is_some() => describe(v, Part::Popup),
        Part::Canvas => {
            let spot = |id: u16, at: At| p.node(id).map_or(String::new(), |n| tell(p, n, at));
            match c.hover {
                Some(Spot::Node(id)) => spot(id, At::Body),
                Some(Spot::In(id, i)) => spot(id, At::In(i)),
                Some(Spot::Out(id, i)) => spot(id, At::Out(i)),
                Some(Spot::Knob(id, i)) => spot(id, At::Knob(i)),
                Some(Spot::Step(id, i)) => spot(id, At::Step(i)),
                Some(Spot::Point(id, k)) => {
                    let from = p.node(id).and_then(|n| n.kind.drawn()).unwrap_or(0);
                    let at = At::Param((from + 2 + k as usize * POINT) as u8);
                    told!("{spot} • drag to move, right-click removes", spot = spot(id, at))
                }
                Some(Spot::Curve(_)) => say("Double-click adds a point to the curve").into(),
                Some(Spot::Pad(_)) => say("Drag to set both values").into(),
                Some(Spot::Text(i)) => told!(
                    "{mark_text} • drag to move, double-click to edit",
                    mark_text = mark_text(p, Mark::Text(i))
                ),
                Some(Spot::Frame(i)) => told!(
                    "{mark_text} • drag moves all in it, double-click names it",
                    mark_text = mark_text(p, Mark::Frame(i))
                ),
                Some(Spot::Corner(_)) => say("Drag to size the frame").into(),
                Some(Spot::Cable(k)) => {
                    told!(
                        "{cable_text} • drag to change, right-click removes",
                        cable_text = c.cable_text(p, &k)
                    )
                }
                _ => say("Drag to choose nodes • double-click adds a module").into(),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// The list names every action of the canvas that has a key.
    #[test]
    fn the_key_list_covers_the_canvas() {
        let map = crate::studio::keymap::Keymap::default();
        for (ids, label) in KEYS.iter().filter(|k| !k.0.is_empty()) {
            assert!(ids.iter().all(|id| !map.label(id).is_empty()), "{label}");
        }
        for (i, c) in commands::registry().list.iter().enumerate() {
            let here = c.context == commands::Context::Canvas;
            let shown = KEYS.iter().any(|k| k.0.contains(&c.id.as_ref()));
            assert!(!here || shown || map.keys(i).is_empty(), "{}", c.id);
        }
    }
}

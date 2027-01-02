// SPDX-License-Identifier: GPL-3.0-or-later
//! What a window has around its panels when there are several of them, and the
//! large buttons of the touch layout. What the parts do is in
//! `studio/windows.rs`.
use super::*;
use crate::bridge::Hit;
use crate::paint::fitting;
use crate::studio::{
    keymap::Chord,
    touch::held::Mod,
    windows::{Part, Rect, BAR, DECK, GAP, LATCHES, LISTS, PADS},
};

/// Where the panels of the touch layout begin.
pub(super) const ABOVE: f32 = DECK;

/// The button on a panel that says where else it can go.
pub(super) fn button(d: &mut Draw<'_>, v: &View<'_>, x: f32, y: f32) {
    let a = Action::Window(Part::Panel);
    let (w, h) = (26., 23.);
    key(d, x, y, w, h, false, RED, heat(v, a));
    let (x, y) = (d.px(x + 7.), d.py(y + 6.));
    let (ux, uy) = d.unit();
    // Two windows, one before the other.
    d.rect(x + 3., y, 9., 7., 0., MID);
    d.rect(
        x + 3. + ux,
        y + 2. * uy,
        9. - 2. * ux,
        7. - 3. * uy,
        0.,
        KEY,
    );
    d.rect(x, y + 3., 9., 8., 0., TEXT);
    d.rect(
        x + ux,
        y + 3. + 2. * uy,
        9. - 2. * ux,
        8. - 3. * uy,
        0.,
        KEY,
    );
    d.hit(a, x - 7., y - 6., w, h);
}
/// One pane of several. It believes to be alone in a window of this size.
pub fn pane(d: &mut Draw<'_>, v: &View<'_>, w: f32, h: f32) {
    wear(v.look);
    d.rect(0., 0., w, h, 0., INK);
    fitting::within(d, |d| {
        panels(d, v, w, h);
        browser::carried(d, v);
        hands::mark(d, v, w, h);
    });
}
/// Behind everything.
pub fn ground(d: &mut Draw<'_>, v: &View<'_>, w: f32, h: f32) {
    fitting::begin();
    wear(v.look);
    room::set(v.studio.touch_mode());
    d.rect(0., 0., w, h, 0., INK);
}
/// Everything around the panes, and lists and questions above them. `end` is
/// where the panes end, and `seen` what can be pointed at in them.
pub fn frame(
    d: &mut Draw<'_>,
    v: &View<'_>,
    panes: &[(Rect, String)],
    seen: &[Hit],
    (w, h): (f32, f32),
    end: f32,
) {
    fitting::within(d, |d| around(d, v, panes, seen, (w, h), end));
}
fn around(
    d: &mut Draw<'_>,
    v: &View<'_>,
    panes: &[(Rect, String)],
    seen: &[Hit],
    (w, h): (f32, f32),
    end: f32,
) {
    wear(v.look);
    let here = v.studio.pane_at();
    for (k, (r, name)) in panes.iter().enumerate() {
        if r.folded {
            folded(d, v, k, name, w, r.y);
        } else if panes.len() > 1 && k == here {
            // Which panel has the keys shows in a line at its top.
            d.rect(0., r.y, w, 2., 0., HOT);
        }
        let open = k > 0 && !r.folded && !panes[k - 1].0.folded;
        if k > 0 {
            divider(d, v, w, r.y - GAP, open.then_some(k));
        }
    }
    let touch = v.studio.touch_layout();
    if touch {
        above(d, v, w);
    } else {
        tabs::draw(d, v, w);
        below(d, PROJECTS, |d| header(d, v, w));
    }
    if v.piano.panel {
        piano::draw(d, v, 0., end, w, PIANO);
    }
    if v.studio.pins_room() > 0. {
        let piano = if v.piano.panel { PIANO } else { 0. };
        pins::draw(d, v, w, end + piano);
    }
    if touch {
        let y = h - 2. * DECK;
        pads(d, v, w, y);
        pages(d, v, w, y + DECK);
    } else {
        footer(d, v, w, h - FOOT);
    }
    let whole = h;
    let h = if touch { h - 2. * DECK } else { h };
    let strip = v.studio.touch_strip();
    d.over();
    curves::draw(d, v, w, h - strip);
    tables::draw(d, v, w, h - strip);
    d.over();
    browser::over(d, v, w, h - v.studio.touch_floor());
    // The help points at things in the panes, which are found by their hits.
    d.hits.splice(0..0, seen.iter().copied());
    d.over();
    help::draw(d, v, w, h);
    d.hits.drain(..seen.len());
    // A key for the other hand stays within reach over all of these.
    if strip > 0. {
        radial::strip(d, v, w, h - FOOT - strip);
    }
    // Lists are larger under a finger, and leave the keys on the screen free.
    let zoom = if touch { LISTS } else { 1. };
    let first = d.hits.len();
    d.canvas.save();
    d.canvas.scale((zoom, zoom));
    let (sx, sy) = (d.sx, d.sy);
    (d.sx, d.sy) = (sx * zoom, sy * zoom);
    fitting::apart(d, |d| {
        d.over();
        entry::draw(d, v, w / zoom, h / zoom);
        d.over();
        dialog::draw(d, v, w / zoom, h / zoom);
        d.over();
        comment::draw(d, v, w / zoom, h / zoom);
        d.over();
        palette::draw(d, v, w / zoom, h / zoom);
    });
    (d.sx, d.sy) = (sx, sy);
    d.canvas.restore();
    for h in &mut d.hits[first..] {
        (h.x, h.y, h.w, h.h) = (h.x * zoom, h.y * zoom, h.w * zoom, h.h * zoom);
    }
    d.over();
    notice::draw(d, v, w, end);
    // Fingers are above everything, in this layout as in the others.
    d.over();
    radial::ring(d, v, w, whole);
}
fn divider(d: &mut Draw<'_>, v: &View<'_>, w: f32, y: f32, k: Option<usize>) {
    d.rect(0., y, w, GAP, 0., INK);
    let Some(k) = k else { return };
    let a = Action::Window(Part::Divider(k as u8));
    let hot = heat(v, a);
    d.rect(0., y + 1., w, GAP - 2., 0., mix(RAISED, FAINT, hot));
    d.rect(w / 2. - 18., y + 2., 36., 2., 0., mix(FAINT, TEXT, hot));
    d.hit(a, 0., y - 2., w, GAP + 4.);
}
fn folded(d: &mut Draw<'_>, v: &View<'_>, k: usize, name: impl Show, w: f32, y: f32) {
    let name = &name.said();
    let a = Action::Window(Part::Pane(k as u8));
    let hot = heat(v, a);
    d.shade(0., y, w, BAR, mix(BAR_HIGH, LIFT, hot * 0.1), BAR_LOW);
    d.rect(0., y, w, 1., 0., BAR_EDGE);
    let (cx, cy) = (d.px(16.), d.py(y + BAR / 2.));
    let ink = mix(MID, TEXT, hot * 2.);
    d.poly(
        &[(cx - 3., cy - 5.), (cx + 4., cy), (cx - 3., cy + 5.)],
        ink,
    );
    d.text(30., y + BAR / 2., 11., name, TEXT);
    d.hit(a, 0., y, w, BAR);
}

// ------------------------------------------------------------ touch layout

/// A large button with a word, or a sign and a word.
#[allow(clippy::too_many_arguments)]
fn plate(
    d: &mut Draw<'_>,
    v: &View<'_>,
    a: Action,
    x: f32,
    y: f32,
    w: f32,
    label: impl Show,
    lit: bool,
    sign: bool,
) {
    let label = &label.said();
    let h = DECK - 5.;
    let solid = matches!(a, Action::Play | Action::Record);
    key(
        d,
        x,
        y,
        w,
        h,
        lit,
        if solid { RED } else { LIT },
        heat(v, a),
    );
    let ink = match lit {
        true if solid => ON_RED,
        true => HOT,
        _ => TEXT,
    };
    let (cx, cy) = (x + w / 2., y + h / 2.);
    if sign {
        let red = a == Action::Record && !lit;
        icon(d, a, cx, cy - 6., if red { RED } else { ink });
        d.center(cx, cy + 13., 10., label, ink);
    } else {
        let label = fit(d, label, 11., w - 6.);
        d.center(cx, cy, 11., &label, ink);
    }
    d.hit(a, x, y, w, h);
}
/// Transport, files and lists.
fn above(d: &mut Draw<'_>, v: &View<'_>, w: f32) {
    d.shade(0., 0., w, DECK - 1., STRIP_TOP, PANEL);
    d.rect(0., DECK - 1., w, 1., 0., INK);
    let named = |id: &str| Action::Command(commands::index(id) as u16);
    let left = [
        (Action::Stop, "Stop", false, true),
        (Action::Play, "Play", v.playing, true),
        (Action::Loop, "Loop", v.looping, true),
        (Action::Record, "Record", v.recording, true),
        (Action::Undo, "Undo", false, true),
        (Action::Redo, "Redo", false, true),
        (Action::Save, "Save", false, true),
    ];
    let right = [
        (named("help.palette"), "Actions", false),
        (named("project.recent"), "Projects", false),
        (named("go.settings"), "Settings", false),
        (named("display.choose"), "Displays", false),
    ];
    let bw = 64.;
    let mut x = 6.;
    for (a, label, lit, sign) in left {
        plate(d, v, a, x, 2., bw, label, lit, sign);
        x += bw + 4.;
    }
    let mut end = w - 2.;
    for (a, label, lit) in right.into_iter().rev() {
        end -= bw + 4.;
        plate(d, v, a, end, 2., bw, label, lit, false);
    }
    // Where the song is, and what the program says.
    let room = end - x - 16.;
    if room > 90. {
        let text = if v.status.is_empty() {
            v.title
        } else {
            v.status
        };
        let at = bars(v, v.cursor);
        if d.measure(own(text), 10.) <= room {
            d.bold(x + 8., 17., 15., &at, TEXT);
            let (text, size) = snug(d, own(text), 11., room);
            d.text(x + 8., 37., size, &text, MID);
        } else {
            // In two lines, and what is left over goes as ever.
            d.bold(x + 8., 13., 13., &at, TEXT);
            let lines = palette::wrap(d, own(text), 10., room);
            d.text(x + 8., 29., 10., &lines[0], MID);
            let rest = fit(d, lines[1..].join(" "), 10., room);
            d.text(x + 8., 41., 10., &rest, MID);
        }
    }
}
/// Keys, for everything that needs an exact pointer or a second button.
fn pads(d: &mut Draw<'_>, v: &View<'_>, w: f32, y: f32) {
    d.shade(0., y, w, DECK, STRIP_TOP, PANEL);
    d.rect(0., y, w, 1., 0., INK);
    // Fingers hold modifiers as they do in the strip of the other layouts,
    // where a mouse has them for one click.
    let fingers = v.studio.touch_mode();
    let latches = if fingers { &LATCHES[..1] } else { &LATCHES[..] };
    let held = if fingers { Mod::ALL.len() } else { 0 };
    let n = (latches.len() + held + PADS.len()) as f32;
    let each = (w - 8.) / n;
    let latched = v.studio.latched();
    let mut x = 6.;
    for (k, label) in latches.iter().enumerate() {
        let a = Action::Window(Part::Latch(k as u8));
        plate(d, v, a, x, y + 2., each - 4., label, latched[k], false);
        x += each;
    }
    for m in &Mod::ALL[..held] {
        let (on, stays) = v.studio.touch_held(*m);
        let a = Action::Touch(crate::studio::touch::Part::Mod(*m));
        plate(d, v, a, x, y + 2., each - 4., m.name(), on, false);
        radial::stays(d, stays, x + each / 2. - 2., y + DECK - 9.);
        x += each;
    }
    for (k, (label, chord)) in PADS.iter().enumerate() {
        debug_assert!(Chord::parse(chord).is_some());
        let a = Action::Window(Part::Key(k as u8));
        plate(d, v, a, x, y + 2., each - 4., label, false, false);
        x += each;
    }
}
fn pages(d: &mut Draw<'_>, v: &View<'_>, w: f32, y: f32) {
    d.shade(0., y, w, DECK, BAR_HIGH, BAR_LOW);
    let all = v.studio.touch_pages();
    let each = (w - 8.) / all.len() as f32;
    for (k, (label, on)) in all.iter().enumerate() {
        let a = Action::Window(Part::Page(k as u8));
        let x = 6. + k as f32 * each;
        plate(d, v, a, x, y + 2., each - 4., label, *on, false);
    }
}

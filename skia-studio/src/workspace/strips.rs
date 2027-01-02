// SPDX-License-Identifier: GPL-3.0-or-later
//! What the mixer shows beside faders, sends and inserts: how a strip follows
//! its automation, the lanes below the strips, and the list that says what is
//! on show. What it means is in `studio/strips.rs`.
use super::*;
use crate::{
    audio::automation::{Owner, Param},
    studio::{
        mixer::Part,
        strands::{self as lanes, Part as Lane, BAR},
        strips::{
            row::{self, Of},
            Piece, Sign, View as Whole,
        },
    },
};

#[path = "strips/knobs.rs"]
pub(super) mod knobs;
#[path = "strips/pictures.rs"]
pub(super) mod pictures;
#[path = "strips/tall.rs"]
pub(super) mod tall;

fn part(p: Part) -> Action {
    Action::Strip(p)
}
fn whole(p: Whole) -> Action {
    part(Part::View(p))
}

pub(super) fn describe(p: Part) -> Option<&'static str> {
    Some(match p {
        Part::Auto(_, Piece::Mode) => {
            "How moves of this strip are written to its curves: off, touch, latch or write. Right-click goes back one"
        }
        Part::Auto(_, Piece::Read) => "Let this strip follow its curves, or leave it as it is set",
        Part::Auto(_, Piece::Back) => {
            "Settings of this strip were moved by hand. Hand them back to their curves"
        }
        Part::View(Whole::Menu) => "What the mixer of this window shows",
        Part::View(Whole::Lanes) => "One lane below every strip, for the same setting of all",
        Part::View(Whole::Tall) => {
            "Meters that take most of each strip, with loudness, true peak and gain reduction"
        }
        Part::View(Whole::Pictures) => {
            "Small pictures of what the devices of each strip do, in place of their names alone"
        }
        Part::View(Whole::Knobs) => "Eight remote controls on each strip, with an arrow for each way to turn their page",
        Part::Knob(..) => "Drag for the value, right-click goes back to the usual one. Alt+click automates",
        Part::Page(_, leaf) => knobs::describe(leaf),
        Part::View(Whole::Row(of)) => of.about(),
        Part::View(Whole::Edge) => "Drag up or down for the height of the lanes",
        _ => return None,
    })
}

// ------------------------------------------------------------- on each strip

/// A lamp says how a setting stands to its curve. The shapes differ, so that
/// it does not rest on colour.
pub(super) fn lamp(d: &mut Draw<'_>, x: f32, y: f32, sign: Sign) {
    let (x, y) = (d.px(x), d.py(y));
    match sign {
        Sign::Reads => d.circle(x, y, 3., HOT),
        Sign::Writes => {
            d.circle(x, y, 4., RED);
            d.circle(x, y, 1.5, TEXT);
        }
        Sign::Held => {
            d.circle(x, y, 4., AMBER);
            d.circle(x, y, 2., PANEL);
        }
        Sign::Off => {
            d.circle(x, y, 3., FAINT);
            d.rect(x - 4., y, 9., 1., 0., MID);
        }
    }
}
/// Where the curve of a fader is, beside its groove.
pub(super) fn fader_mark(d: &mut Draw<'_>, x: f32, y: f32, h: f32, wants: f32) {
    let (x, y) = (d.px(x), d.py(y + h * (1. - wants.clamp(0., 1.))));
    d.poly(&[(x, y), (x + 5., y - 4.), (x + 5., y + 4.)], HOT);
}
/// The same below a pan.
pub(super) fn pan_mark(d: &mut Draw<'_>, x: f32, y: f32, w: f32, wants: f32) {
    let mid = d.px(x + w / 2.);
    let (at, y) = (d.px(mid + (wants * 2. - 1.) * (w / 2. - 4.)), d.py(y));
    d.poly(&[(at, y), (at - 3., y + 4.), (at + 4., y + 4.)], HOT);
}
/// And in the bar of a send.
pub(super) fn bar_mark(d: &mut Draw<'_>, x: f32, y: f32, w: f32, h: f32, wants: f32) {
    let at = d.px(x + w * wants.clamp(0., 1.));
    d.rect(at - 1., y, 2., h, 0., HOT);
}
/// How moves of a strip are written, whether it follows its curves, and the way
/// back to them.
pub(super) fn autos(
    d: &mut Draw<'_>,
    v: &View<'_>,
    n: usize,
    owner: Owner,
    (x, y, w, h): (f32, f32, f32, f32),
) {
    let (shelf, id) = (v.session.shelf(owner), n as u16);
    let mode = v.studio.strand_own_mode(owner);
    let back = !shelf.held.is_empty();
    // The way back takes room only while something is held.
    let third = ((w - 6.) / 3.).floor();
    // A narrow strip then has a letter for the way that moves are written.
    let low = back && third < 34.;
    let (a, b) = match back {
        true if low => (w - 6. - 2. * 30., 30.),
        true => (third, third),
        // Wide enough for the longer of its two words.
        false => (w - 3. - 34f32.max(third), 34f32.max(third)),
    };
    let word = match (mode, back) {
        (0, _) if a < 48. => "–",
        (0, _) => "Write –",
        (m, _) if low => &curve::MODES[m][..1],
        (m, _) => curve::MODES[m],
    };
    let mut at = x;
    let mut put = |d: &mut Draw<'_>, p: Piece, w: f32, label: &str, lit: bool, accent: u32| {
        let a = part(Part::Auto(id, p));
        key(d, at, y, w, h, lit, accent, heat(v, a));
        let ink = match (lit, accent) {
            (true, LIT) => HOT,
            (true, _) => ON_AMBER,
            _ => MID,
        };
        let label = fit(d, known(label), 10., w - 2.);
        d.center(at + w / 2., y + h / 2., 10., &label, ink);
        d.hit(a, at, y - 1., w, h + 2.);
        at += w + 3.;
    };
    put(d, Piece::Mode, a, word, mode > 0, RED);
    put(d, Piece::Read, b, "Read", !shelf.deaf, LIT);
    if back {
        put(d, Piece::Back, w - 6. - a - b, "Back", true, AMBER);
    }
}
/// The same as one key beside the name, where the strips are low.
pub(super) fn letter(d: &mut Draw<'_>, v: &View<'_>, n: usize, owner: Owner, x: f32, y: f32) {
    let shelf = v.session.shelf(owner);
    let mode = v.studio.strand_own_mode(owner);
    let held = !shelf.held.is_empty();
    let (piece, letter, accent, lit) = match mode {
        0 if held => (Piece::Back, "A", AMBER, true),
        0 => (Piece::Mode, "A", LIT, !shelf.deaf),
        1 => (Piece::Mode, "T", RED, true),
        2 => (Piece::Mode, "L", RED, true),
        _ => (Piece::Mode, "W", RED, true),
    };
    let a = part(Part::Auto(n as u16, piece));
    key(d, x, y, 14., 16., lit, accent, heat(v, a));
    let ink = match (lit, accent) {
        (true, LIT) => HOT,
        (true, _) => ON_AMBER,
        _ => MID,
    };
    d.center(x + 7., y + 8., 10., letter, ink);
    if shelf.deaf {
        rows::struck(d, x + 2., y + 8., 10.);
    }
    d.hit(a, x, y - 1., 15., 19.);
}
/// There is something to say about the curves of a strip.
pub(super) fn told(v: &View<'_>, owner: Owner) -> bool {
    let shelf = v.session.shelf(owner);
    let some = shelf.deaf || !shelf.held.is_empty();
    some || v.studio.strand_own_mode(owner) > 0 || !v.session.drawn(owner).is_empty()
}

// ---------------------------------------------------------- below the strips

/// The height that the lanes get. A strip keeps enough for its fader.
pub(super) fn row_room(v: &View<'_>, h: f32) -> f32 {
    let wanted = f32::from(v.studio.strips_look().lanes);
    if wanted == 0. {
        return 0.;
    }
    let least = row::bar() + row::HEAD + 30.;
    let left = (h - 190.).max(least);
    wanted.min(left).min((h * 0.6).max(least)).round()
}
/// Lanes of one setting for the strips at these places.
pub(super) fn row(
    d: &mut Draw<'_>,
    v: &View<'_>,
    (x, y, w, h): (f32, f32, f32, f32),
    cells: &[(usize, f32, f32)],
) {
    let y = d.py(y);
    let tall = row::bar();
    bar(d, v, (x, y, w, tall));
    let sections = v.session.sections();
    let (top, below) = (y + tall, h - tall);
    for (n, x, w) in cells {
        cell(d, v, &sections, *n, (*x, top, *w, below));
    }
    if let Some((a, b)) = v.arrange.strands.band() {
        let own = v.arrange.strands.at.as_ref().filter(|p| p.cell);
        let own = own.and_then(|p| v.studio.strip_with(p));
        if let Some((_, x, w)) = own.and_then(|n| cells.iter().find(|c| c.0 == n)) {
            let axis = axis(v, *x, *w);
            let (l, r) = (axis.at(a.0).max(*x), axis.at(b.0).min(x + w));
            if r > l {
                d.wash(l, a.1, r - l, b.1 - a.1, LIFT, 22);
                rows::frame(d, l, a.1, r - l, b.1 - a.1, TEXT);
            }
        }
    }
}
fn axis(v: &View<'_>, x: f32, w: f32) -> Axis {
    Axis {
        x,
        w,
        start: v.start as f64,
        span: v.span.max(1) as f64,
    }
}
/// What the lanes are about, and the tools for the one with the focus.
fn bar(d: &mut Draw<'_>, v: &View<'_>, (x, y, w, h): (f32, f32, f32, f32)) {
    let edge = whole(Whole::Edge);
    d.rect(x, y, w, h - 1., 0., BAR_LOW);
    d.rect(x, y + h - 1., w, 1., 0., INK);
    let hot = heat(v, edge);
    d.rect(x, y, w, 2., 0., mix(EDGE, TEXT, hot));
    d.hit(edge, x, y - 4., w, 8.);
    let (ky, kh, end) = (y + 3., h - 6., x + w - 6.);
    let now = &v.mixer.own.row.0;
    let mut at = x + 6.;
    for of in Of::ALL {
        let label = of.name();
        let kw = (d.measure(label, 10.) + 12.).round();
        if at + kw > end {
            break;
        }
        let (a, lit) = (whole(Whole::Row(of)), of.is(now));
        key(d, at, ky, kw, kh, lit, LIT, heat(v, a));
        let ink = if lit { HOT } else { MID };
        d.center(at + kw / 2., ky + kh / 2. + 0.5, 10., label, ink);
        d.hit(a, at, ky - 1., kw, kh + 2.);
        at += kw + 3.;
    }
    // Its whole name, as a send or a setting of a device needs one.
    let plain = matches!(now, Param::Volume | Param::Balance | Param::Mute);
    if !plain {
        let name = fit(d, v.studio.row_name(), 10., 150f32.min(end - at - 8.));
        d.text(at + 6., y + h / 2. + 0.5, 10., &name, TEXT);
        at += d.measure(&name, 10.) + 8.;
    }
    at += 10.;
    let own = v.arrange.strands.at.as_ref().filter(|p| p.cell);
    match own.filter(|p| v.studio.strip_with(p).is_some()) {
        Some(p) => {
            strands::tools(d, v, p.owner, (at, end, y + (h - BAR) / 2. + 2.));
        }
        None => {
            let text = "Click a lane to give it the keys. Its tools appear here";
            let text = fit(d, text, 10., (end - at).max(0.));
            d.text(at, y + h / 2. + 0.5, 10., &text, DIM);
        }
    }
}
/// The lane below one strip.
fn cell(
    d: &mut Draw<'_>,
    v: &View<'_>,
    sections: &[Section],
    n: usize,
    (x, y, w, h): (f32, f32, f32, f32),
) {
    let (x, _, w, _) = d.snap(x, y, w, h);
    let axis = axis(v, x, w);
    let (top, tall) = (y + row::HEAD, (h - row::HEAD - 1.).max(1.));
    d.rect(x, y, w, h, 0., PANEL);
    let there = v.studio.row_cell(n);
    let Some(seen) = there.map(|k| (k, &v.arrange.strands.seen[k])) else {
        // Nothing here has the setting.
        d.rect(x, top, w, tall, 0., mix(WELL, PANEL, 0.6));
        d.center(x + w / 2., top + tall / 2., 10., "–", DIM);
        return;
    };
    let (k, s) = seen;
    let s = &lanes::Seen {
        h: tall,
        ..s.clone()
    };
    let (owner, param) = (s.place.owner, &s.place.param);
    let on = v.arrange.strands.at.as_ref() == Some(&s.place);
    let keys = on && v.studio.strands_ready();
    let c = strands::ink_of(v, owner);
    // Its name is the strip above. Here are the value, and that of the curve
    // where a hand has taken it elsewhere.
    let me = strands::action(Lane::Name(k as u16));
    let base = if on { mix(PANEL, c, 0.25) } else { PANEL };
    d.rect(
        x,
        y,
        w,
        row::HEAD - 1.,
        0.,
        mix(base, LIFT, heat(v, me) * 0.06),
    );
    d.rect(
        x,
        y,
        if on { 4. } else { 2. },
        row::HEAD - 1.,
        0.,
        if keys { TEXT } else { c },
    );
    d.hit(me, x, y, w, row::HEAD);
    let cy = y + row::HEAD / 2.;
    let shelf = v.session.shelf(owner);
    let sign = v.studio.strand_sign(owner, param);
    let held = shelf.held.contains(param);
    let off = shelf.off.contains(param);
    let mut right = x + w - 2.;
    if sign.is_some() || off {
        let word = match (held, off) {
            (true, _) => "Back",
            (_, true) => "Off",
            _ => "On",
        };
        let kw = (d.measure(word, 10.) + 8.).round();
        right -= kw;
        let a = strands::action(Lane::Power(k as u16));
        let accent = if held { AMBER } else { LIT };
        key(d, right, y + 1., kw, 13., held || !off, accent, heat(v, a));
        let ink = match (held, off) {
            (true, _) => ON_AMBER,
            (_, true) => MID,
            _ => HOT,
        };
        d.center(right + kw / 2., cy - 0.5, 10., word, ink);
        d.hit(a, right, y, kw, row::HEAD);
        right -= 3.;
    }
    let mut left = x + 7.;
    if let Some(sign) = sign {
        lamp(d, left + 3., cy - 0.5, sign);
        left += 11.;
    }
    let say = |value: f32| v.studio.strand_value(owner, param, value);
    let now = say(v.studio.strand_now(owner, param));
    let wants = sign.filter(|s| matches!(s, Sign::Held | Sign::Off));
    let wants = wants.and_then(|_| v.studio.strand_wants(owner, param));
    // What a fader has is in decibels anyway, and a longer word on the switch
    // leaves no room to say so.
    let short = now.split_once(' ').filter(|_| d.measure(&now, 10.) > right - left);
    let now = short.map_or(&*now, |s| s.0);
    let text = fit(d, own(now), 10., (right - left).max(0.));
    d.text(left, cy, 10., &text, if held { AMBER_INK } else { TEXT });
    left += d.measure(&text, 10.) + 6.;
    if let Some(wants) = wants {
        let text = say(wants);
        if left + d.measure(&text, 10.) <= right {
            d.text(left, cy, 10., &text, DIM);
        }
    } else if let Some(slot) = v.live.covered_by(owner, param) {
        // Why it is not where the curve is.
        if left + d.measure(&slot, 10.) <= right {
            d.text(left, cy, 10., &slot, AMBER_INK);
        }
    }
    strands::field(d, v, &axis, sections, (k, s), top);
    let at = axis.at(v.cursor as f64);
    if at >= x && at < x + w {
        let (px, ux) = (d.px(at), d.unit().0);
        d.rect((px - ux).max(x), top, ux, tall, 0., INK);
        d.rect(px, top, ux, tall, 0., HOT);
    }
    if keys {
        rows::frame(d, x, y, w, h - 1., TEXT);
    }
}
/// The list of everything that can have a lane, over the strips.
pub(super) fn chooser(d: &mut Draw<'_>, v: &View<'_>, x: f32, y: f32, w: f32, h: f32) {
    if v.arrange.strands.finder.as_ref().is_some_and(|f| f.cell) {
        strands::chooser(d, v, x, y, w, h);
    }
}

// ----------------------------------------------------------- what is on show

/// The key on the master strip that opens the list of what is on show.
pub(super) fn switch(d: &mut Draw<'_>, v: &View<'_>, x: f32, y: f32) {
    let a = whole(Whole::Menu);
    let lit = v.mixer.own.menu;
    let hot = heat(v, a);
    key(d, x, y, 62., 18., lit, LIT, hot);
    let ink = if lit { HOT } else { mix(MID, TEXT, hot) };
    d.center(x + 26., y + 9., 10., "Show", ink);
    let (tx, ty) = (d.px(x + 50.), d.py(y + 9.));
    d.poly(
        &[(tx - 4., ty - 2.), (tx + 4., ty - 2.), (tx, ty + 3.)],
        ink,
    );
    d.hit(a, x, y, 62., 20.);
}
/// The list itself, beside the master strip.
pub(super) fn menu(d: &mut Draw<'_>, v: &View<'_>, right: f32, y: f32) {
    if !v.mixer.own.menu {
        return;
    }
    let tall = room::or(24., 34.);
    let list = v.studio.strips_list();
    let (w, h) = (250., list.len() as f32 * tall + 10.);
    let (x, y) = (d.px(right - w), d.py(y));
    d.rect(x - 1., y - 1., w + 2., h + 2., 6., INK);
    d.bezel(x, y, w, h, 5., FRAME, PANEL);
    // Clicks between the rows do not reach what lies below.
    d.hit(whole(Whole::List), x, y, w, h);
    for (k, (what, name, on)) in list.into_iter().enumerate() {
        let a = whole(what);
        let ry = y + 5. + k as f32 * tall;
        if heat(v, a) > 0. {
            d.rect(x + 4., ry, w - 8., tall, 3., RAISED);
        }
        let cy = ry + tall / 2.;
        d.bezel(
            x + 12.,
            cy - 6.,
            12.,
            12.,
            2.,
            if on { HOT } else { FAINT },
            WELL,
        );
        if on {
            d.rect(x + 15., cy - 3., 6., 6., 1., HOT);
        }
        d.text(x + 32., cy, 11., name, TEXT);
        d.right(x + w - 12., cy, 10., key_of(v, a), DIM);
        d.hit(a, x + 4., ry, w - 8., tall);
    }
}

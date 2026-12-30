// SPDX-License-Identifier: GPL-3.0-or-later
//! The row of open projects along the top, and the choice of layouts.
use super::*;
use crate::studio::projects::Part;

pub(super) fn describe(part: Part) -> &'static str {
    match part {
        Part::Tab(_) => "Show this project, drag moves its tab, right-click closes it",
        Part::Close(_) => "Close this project",
        Part::New => "New project in a tab of its own",
        Part::Recent => "Projects that were open lately",
    }
}
/// Names on the buttons at the right, with the action of each.
const LAYOUTS: [(&str, &str); 3] = [
    ("Arrange", "view.arrange"),
    ("Mix", "view.mix"),
    ("Edit", "view.edit"),
];

pub(super) fn draw(d: &mut Draw<'_>, v: &View<'_>, w: f32) {
    let h = PROJECTS;
    d.rect(0., 0., w, h, 0., TABS);
    d.rect(0., h - 1., w, 1., 0., INK);
    // Layouts at the right.
    let mut x = w - 8.;
    for (n, (label, id)) in LAYOUTS.iter().enumerate().rev() {
        let bw = d.measure(label, 11.) + 20.;
        x -= bw;
        let a = Action::Command(commands::index(id) as u16);
        let on = v.layout.kind as usize == n;
        let hot = heat(v, a);
        let face = if on {
            LIT
        } else {
            mix(TAB_LOW, LIFT, hot * 0.14)
        };
        d.bezel(x, 4., bw, h - 8., 3., if on { RED } else { RULE }, face);
        d.center(x + bw / 2., h / 2., 11., label, if on { TEXT } else { MID });
        d.hit(a, x, 0., bw, h);
        x -= 3.;
    }
    let count = v.tabs.len() as f32;
    let wide = room::or(28., 36.);
    let room = x - 8. - 8. - 2. - 2. * wide - home_w();
    let each = (room / count).min(190.);
    home(d, v, h);
    let mut x = 8. + home_w();
    for (k, t) in v.tabs.iter().enumerate() {
        let (me, close) = (
            Action::Project(Part::Tab(k)),
            Action::Project(Part::Close(k)),
        );
        let hot = heat(v, me);
        let tw = each - 3.;
        if t.shown {
            d.rect(x, 3., tw, h - 3., 4., EDGE);
            d.rect(x + 1., 4., tw - 2., h - 4., 3., TAB_ON);
            d.rect(x + 4., 3., tw - 8., 2., 1., RED);
        } else {
            d.rect(x, 5., tw, h - 6., 4., mix(TAB, LIFT, hot * 0.12));
        }
        d.hit(me, x, 0., tw, h);
        let cy = h / 2. + 1.;
        let mut left = x + 10.;
        if t.dirty {
            // A dot, as beside the title below.
            d.circle(left + 2., cy, 2.5, RED);
            left += 10.;
        }
        let end = x + tw - 20.;
        let title = fit(d, &t.title, 11., end - left - 2.);
        d.text(left, cy, 11., &title, if t.shown { TEXT } else { MID });
        let cross = room::or(19., 34.);
        if tw > room::or(48., 90.) {
            let lit = heat(v, close);
            if lit > 0. {
                d.rect(x + tw - 19., cy - 8., 16., 16., 3., TAB_CLOSE);
            }
            let ink = if lit > 0. { TEXT } else { DIM };
            rows::cross(d, x + tw - 11., cy, ink);
            d.hit(close, x + tw - cross - 1., 0., cross, h);
        }
        x += each;
    }
    for (part, label) in [(Part::New, "+"), (Part::Recent, "")] {
        let a = Action::Project(part);
        let hot = heat(v, a);
        d.rect(
            x + 2.,
            5.,
            wide - 4.,
            h - 9.,
            4.,
            mix(TAB, LIFT, 0.04 + hot * 0.16),
        );
        let ink = if hot > 0. { TEXT } else { MID };
        let (cx, cy) = (d.px(x + wide / 2.), d.py(h / 2. + 0.5));
        if label.is_empty() {
            d.poly(
                &[(cx - 4., cy - 2.), (cx + 4., cy - 2.), (cx, cy + 3.)],
                ink,
            );
        } else {
            let (ux, uy) = d.unit();
            d.rect(cx - 4., cy, 8. + ux, uy, 0., ink);
            d.rect(cx, cy - 4., ux, 8. + uy, 0., ink);
        }
        d.hit(a, x + 1., 0., wide - 2., h);
        x += wide;
    }
}

/// Room for the way to all projects, before the first tab.
fn home_w() -> f32 {
    room::or(28., 40.)
}
/// A small house, on the button that opens the start page.
fn home(d: &mut Draw<'_>, v: &View<'_>, h: f32) {
    let a = Action::Command(commands::index("go.start") as u16);
    let (on, hot) = (v.studio.start_shown(), heat(v, a));
    let face = if on {
        LIT
    } else {
        mix(TAB, LIFT, 0.04 + hot * 0.16)
    };
    let wide = home_w() - 4.;
    d.rect(8., 5., wide, h - 9., 4., face);
    let ink = if on || hot > 0. { TEXT } else { MID };
    let (cx, cy) = (d.px(8. + wide / 2.), d.py(h / 2. + 0.5));
    d.poly(&[(cx - 6., cy), (cx + 6., cy), (cx, cy - 6.)], ink);
    d.rect(cx - 4., cy, 8., 5., 0., ink);
    d.rect(cx - 1., cy + 2., 2., 3., 0., face);
    d.hit(a, 7., 0., wide + 2., h);
}

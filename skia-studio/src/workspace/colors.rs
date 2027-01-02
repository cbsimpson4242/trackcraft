// SPDX-License-Identifier: GPL-3.0-or-later
//! The window for a colour of one's own. Its state is in `studio/colors.rs`.
use super::*;
use crate::{
    session::colors::{Shade, NAMES},
    studio::colors::{Mixing, Part, Row},
};

const WIDE: f32 = 572.;
/// The field of hue and lightness, in cells.
const FIELD_AT: (f32, f32, f32, f32) = (16., 40., 300., 160.);
const CELLS: (usize, usize) = (60, 32);

fn put(d: &mut Draw<'_>, part: Part, (x, y, w, h): (f32, f32, f32, f32)) {
    d.hit(Action::Mixing(part), x, y, w, h);
}
/// What something looks like in this theme that has chosen no colour, by what it
/// gets in place of one: that of its row or its track, or that of the theme.
pub(crate) fn unchosen(plain: u32) -> u32 {
    if [folder_plain(), marker_plain()].contains(&plain) {
        return plain;
    }
    let same = |c: &u32| crate::session::interchange::hue_rgb(*c, 0) == plain;
    let c = (1..=u32::from(MAX_COLOR + HUES)).find(same);
    tint(c.unwrap_or(crate::session::colors::own(plain)), 0)
}
pub(super) fn describe(v: &View<'_>, part: Part) -> String {
    let now = v.desk.mixing.as_ref().map_or(String::new(), Mixing::says);
    match part {
        Part::Field => format!("Hue to the right, lightness upwards   •   {now}"),
        Part::Bar => format!("Strength to the right   •   {now}"),
        Part::Less(row) => format!("{} down by one   •   {now}", row.name()),
        Part::More(row) => format!("{} up by one   •   {now}", row.name()),
        Part::Fixed(n) => crate::session::colors::name(n.into()),
    }
}
/// A frame that says which row the keys change.
fn focus(d: &mut Draw<'_>, (x, y, w, h): (f32, f32, f32, f32)) {
    d.rect(x - 3., y - 3., w + 6., h + 6., 5., TEXT);
    d.rect(x - 1.5, y - 1.5, w + 3., h + 3., 4., INK);
}
/// What a place of the field or the bar holds, seen on any colour.
fn spot(d: &mut Draw<'_>, x: f32, y: f32, c: u32) {
    let (x, y) = (d.px(x), d.py(y));
    d.rect(x - 7., y - 7., 14., 14., 3., ink_on(ink_on(c)));
    d.rect(x - 6., y - 6., 12., 12., 2., ink_on(c));
    d.rect(x - 4., y - 4., 8., 8., 1., c);
}
/// A picture out of cells. Their edges lie on whole pixels.
fn cells(
    d: &mut Draw<'_>,
    (x, y, w, h): (f32, f32, f32, f32),
    (across, up): (usize, usize),
    shade: impl Fn(f32, f32) -> Shade,
) {
    for r in 0..up {
        let (t, b) = (r as f32 / up as f32, (r + 1) as f32 / up as f32);
        let (t, b) = (d.py(y + t * h), d.py(y + b * h));
        for c in 0..across {
            let (l, e) = (c as f32 / across as f32, (c + 1) as f32 / across as f32);
            let (l, e) = (d.px(x + l * w), d.px(x + e * w));
            // The first and the last one show the ends themselves.
            let part = |n: usize, all: usize| n as f32 / (all - 1).max(1) as f32;
            let c = shade(part(c, across), 1. - part(r, up)).rgb();
            d.rect(l, t, e - l, b - t, 0., c);
        }
    }
}
pub(super) fn draw(d: &mut Draw<'_>, v: &View<'_>, w: f32, h: f32) {
    let Some(m) = &v.desk.mixing else {
        return;
    };
    entry::cover(d, w, h, 60);
    let (tall, gap) = (room::or(28., 40.), room::or(8., 6.));
    let low: f32 = 40. + 3. * (tall + gap) + 46.;
    let under = low.max(242.);
    let ph = under + tall + 12. + 38.;
    let (x, y) = (d.px((w - WIDE) / 2.), d.py(((h - ph) / 2.).max(4.)));
    entry::panel(d, x, y, WIDE, ph);
    let title = fit_bold(d, &m.title, 13., WIDE - 32.);
    d.bold(x + 16., y + 21., 13., &title, TEXT);

    let (fx, fy, fw, fh) = FIELD_AT;
    let field = (d.px(x + fx), d.py(y + fy), fw, fh);
    if matches!(m.row, Row::Hue | Row::Light) {
        focus(d, field);
    }
    let now = m.shade;
    cells(d, field, CELLS, |a, b| Shade {
        hue: a * 359.,
        light: b * 100.,
        ..now
    });
    let c = now.rgb();
    let (sx, sy) = (now.hue / 359. * fw, (1. - now.light / 100.) * fh);
    // The way that the keys of this row go, dark and light beside each other.
    for (k, ink) in [(-1., INK), (0., TEXT), (1., INK)] {
        match m.row {
            Row::Hue => d.rect(field.0, d.py(field.1 + sy) + k, fw, 1., 0., ink),
            Row::Light => d.rect(d.px(field.0 + sx.min(fw - 1.)) + k, field.1, 1., fh, 0., ink),
            _ => {}
        }
    }
    d.clip(field.0 - 8., field.1 - 8., fw + 16., fh + 16.);
    spot(d, field.0 + sx.min(fw), field.1 + sy, c);
    d.restore();
    put(d, Part::Field, field);

    let bar = (field.0, d.py(field.1 + fh + 12.), fw, 18.);
    if m.row == Row::Strength {
        focus(d, bar);
    }
    cells(d, bar, (CELLS.0, 1), |a, _| Shade {
        strength: a * 100.,
        ..now
    });
    spot(d, bar.0 + now.strength / 100. * fw, bar.1 + 9., c);
    put(d, Part::Bar, bar);

    // The numbers, with a button on either side.
    let (nx, nw) = (x + fx + fw + 20., WIDE - fw - fx - 36.);
    let mut ny = d.py(y + fy);
    for row in [Row::Hue, Row::Light, Row::Strength] {
        let on = m.row == row;
        if on {
            focus(d, (nx, ny, nw, tall));
            d.rect(nx, ny, nw, tall, 3., PANEL);
        }
        let side = room::or(28., 40.);
        d.text(nx + 6., ny + tall / 2., 11., row.name(), if on { TEXT } else { MID });
        let end = nx + nw - side;
        let begin = end - side - 48.;
        for (at, part, sign) in [(begin, Part::Less(row), "-"), (end, Part::More(row), "+")] {
            let a = Action::Mixing(part);
            key(d, at, ny, side, tall, false, LIT, heat(v, a));
            d.center(at + side / 2., ny + tall / 2., 13., sign, TEXT);
            put(d, part, (at, ny, side, tall));
        }
        let mid = begin + side + 24.;
        d.center(mid, ny + tall / 2., 12., &m.value(row), TEXT);
        ny += tall + gap;
    }
    // A clip as it will look.
    let shown = match m.choice {
        0 => unchosen(m.plain),
        c => tint(c, 0),
    };
    d.rect(nx, ny + 2., nw, 40., 4., shown);
    let ink = ink_on(shown);
    let name = crate::session::colors::short(m.choice);
    d.bold(nx + 10., ny + 15., 12., &name, ink);
    let near = match m.choice {
        0 => "As it is without one",
        _ => now.near(),
    };
    d.text(nx + 10., ny + 31., 11., near, ink);

    // The fixed ones.
    let (ry, auto) = (d.py(y + under), 84.);
    let step = (WIDE - 32. - auto - 8.) / NAMES.len() as f32;
    for n in 0..=NAMES.len() {
        let (at, wide) = match n {
            0 => (x + 16., auto),
            n => (d.px(x + 16. + auto + 8. + (n - 1) as f32 * step), step - 4.),
        };
        let (part, place) = (Part::Fixed(n as u8), (at, ry, wide, tall));
        let on = m.choice == n as u32;
        if on && m.row == Row::Fixed {
            focus(d, place);
        }
        match n {
            0 => {
                key(d, at, ry, wide, tall, on, LIT, heat(v, Action::Mixing(part)));
                let ink = if on { HOT } else { TEXT };
                d.center(at + wide / 2., ry + tall / 2., 11., "Automatic", ink);
            }
            n => {
                let c = tint(n as u32, 0);
                let c = mix(c, TEXT, heat(v, Action::Mixing(part)) * 0.3);
                d.rect(at, ry, wide, tall, 4., c);
                if on {
                    let (cx, cy) = (at + wide / 2., ry + tall / 2.);
                    d.circle(cx, cy, 5., ink_on(c));
                    d.circle(cx, cy, 3., c);
                }
            }
        }
        put(d, part, place);
    }
    if m.row == Row::Fixed && m.choice as usize > NAMES.len() {
        // None of them is chosen, and the keys are here.
        corners(d, (x + 11., ry - 5., WIDE - 22., tall + 10.), TEXT);
    }
    let by = ry + tall + 11.;
    d.text(x + 16., by + 13., 11., "Arrows choose a row and change it", MID);
    let right = x + WIDE - 16.;
    entry::press(d, v, 0, right - 202., by, 110., "Keep  Enter", false);
    entry::press(d, v, 1, right - 82., by, 82., "Esc", false);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::interchange::hue_rgb;

    /// Without a choice the sample has the colour that the song is drawn in.
    #[test]
    fn the_sample_is_what_the_theme_shows() {
        for theme in [Theme::Dark, Theme::Light, Theme::HighContrast] {
            wear(Look { theme, contrast: 0 });
            for i in 0..HUES as usize {
                assert_eq!(unchosen(hue_rgb(0, i)), tint(0, i));
            }
            let mine = crate::session::colors::own(0x10_2030);
            for c in (1..=u32::from(MAX_COLOR)).chain([mine]) {
                assert_eq!(unchosen(hue_rgb(c, 0)), tint(c, 0));
            }
            assert_eq!(unchosen(folder_plain()), folder_plain());
        }
        wear(Look::default());
    }
}

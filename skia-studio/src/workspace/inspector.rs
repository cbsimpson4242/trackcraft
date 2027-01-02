// SPDX-License-Identifier: GPL-3.0-or-later
//! The panel at the left with the properties of the selection. Its rows are
//! made in `studio/inspector.rs`.
use super::*;
use crate::studio::inspector::{Field, Part, Row, Tint};
#[path = "inspector/spread.rs"]
mod spread;

fn line_h() -> f32 {
    room::or(20., 34.)
}
const TITLE: f32 = 22.;
const ABOVE: f32 = 58.;

pub(super) fn describe(part: Part) -> &'static str {
    match part {
        Part::Row(_) => {
            "Drag or right-click changes it, double-click types a value. Shift makes small steps"
        }
        Part::Dial(_, dial) => spread::describe(dial),
        Part::Panel => "Properties of what is selected. The wheel scrolls",
        Part::Fold => "Hide or show this panel",
        Part::Edge => "Drag to change the width of this panel",
    }
}
/// Height of a row. One with a histogram is taller.
fn high(r: &Row) -> f32 {
    match r.field {
        Field::Spread(..) => line_h() + spread::MORE,
        _ => line_h(),
    }
}
/// A small arrow that hides the panel, or brings it back.
fn arrow(d: &mut Draw<'_>, v: &View<'_>, x: f32, y: f32, open: bool) {
    let a = Action::Inspect(Part::Fold);
    let ink = mix(MID, TEXT, heat(v, a) * 2.);
    let (x, y) = (d.px(x), d.py(y));
    let s = if open { -1. } else { 1. };
    d.poly(
        &[(x - 3. * s, y - 5.), (x + 4. * s, y), (x - 3. * s, y + 5.)],
        ink,
    );
}

pub(super) fn draw(d: &mut Draw<'_>, v: &View<'_>, y: f32, h: f32) {
    let w = v.layout.left();
    let fold = Action::Inspect(Part::Fold);
    if !v.layout.side_open() {
        let hot = heat(v, fold);
        d.shade(0., y, w, h, mix(STRIP_TOP, LIFT, hot * 0.1), STRIP_LOW);
        d.rect(w, y, 1., h, 0., INK);
        arrow(d, v, w / 2., y + 18., false);
        d.hit(fold, 0., y, w, h);
        return;
    }
    d.shade(0., y, w, h, STRIP_TOP, STRIP_LOW);
    d.rect(w, y, 1., h, 0., INK);
    d.hit(Action::Inspect(Part::Panel), 0., y, w, h);
    let i = v.inspector;
    if i.focus {
        // Which panel has the keys shows in a line at its top.
        d.rect(0., y, w, 2., 0., HOT);
    }
    title(d, v, w, y);
    arrow(d, v, w - 14., y + 20., true);
    d.hit(fold, w - 26., y + 8., 24., 24.);
    let edge = Action::Inspect(Part::Edge);
    if heat(v, edge) > 0. {
        d.rect(w - 2., y, 3., h, 0., MID);
    }
    let top = y + ABOVE;
    let room = h - ABOVE - 4.;
    if i.rows.is_empty() {
        for (n, line) in ["Volume, pan and clip", "details appear here."]
            .iter()
            .enumerate()
        {
            d.text(12., top + 12. + n as f32 * 16., 11., line, MID);
        }
        d.hit(edge, w - 3., y, 6., h);
        return;
    }
    // Rows with a title above the first one of every section.
    let height = |k: usize| {
        let first = k == 0 || i.rows[k - 1].section != i.rows[k].section;
        high(&i.rows[k]) + if first { TITLE } else { 0. }
    };
    let all: f32 = (0..i.rows.len()).map(height).sum();
    // The row with the focus is always in view, unless the wheel says else.
    let mut first = i.top.min(i.rows.len() - 1);
    if i.focus {
        first = first.min(i.at);
        while first < i.at && TITLE + (first..=i.at).map(height).sum::<f32>() > room {
            first += 1;
        }
    }
    // The first row in view has a title too, wherever its section began.
    let from = |k: usize| {
        let begins = k == 0 || i.rows[k - 1].section != i.rows[k].section;
        let rest: f32 = (k..i.rows.len()).map(height).sum();
        rest + if begins { 0. } else { TITLE }
    };
    while first > 0 && from(first - 1) <= room {
        first -= 1;
    }
    d.clip(0., top, w, room);
    let mut at = top;
    for k in first..i.rows.len() {
        let r = &i.rows[k];
        let begins = k == 0 || i.rows[k - 1].section != r.section || k == first;
        let title = if begins { TITLE } else { 0. };
        if at + title + high(r) > top + room + 0.5 && (k > first || high(r) == line_h()) {
            break;
        }
        if begins {
            let (ly, uy) = (d.py(at), d.unit().1);
            d.rect(0., ly, w, uy, 0., INK);
            d.rect(0., ly + uy, w, uy, 0., RULE);
            d.bold(12., at + 12., 11., r.section, TEXT);
            at += TITLE;
        }
        row(d, v, k, at, w);
        if let Field::Spread(of, value) = r.field {
            spread::draw(d, v, k, (of, value), at + line_h(), w);
        }
        at += high(r);
    }
    d.restore();
    if all > room {
        let shown = room / all;
        let from = (0..first).map(height).sum::<f32>() / all;
        // Up to the edge: a gap between them would be another line.
        d.rect(w - 3., top, 3., room, 1., WELL);
        d.rect(w - 3., top + from * room, 3., shown * room, 1., FAINT);
    }
    // For a finger it leaves the way free to what lies above.
    let (wide, above) = (room::or(6., 34.), room::or(0., 40.));
    d.hit(edge, w - wide / 2., y + above, wide, h - above);
}
/// Name, kind and level of the track or folder with the focus.
fn title(d: &mut Draw<'_>, v: &View<'_>, w: f32, y: f32) {
    let folder = v.arrange.folder.and_then(|id| v.session.folder(id));
    let (name, kind, c, level) = if let Some(f) = folder {
        let n = v.session.folder_tracks(f.id).len();
        let strip = v.mixer.strips.iter().find(
            |s| matches!(s.lane, strips::Lane::Folder(k, _) if v.session.folders[k].id == f.id),
        );
        let level = strip.map_or(0., |s| v.mixer.level(s.lane).peak);
        let c = match f.look.color {
            0 => rows::NEUTRAL,
            n => tint(n, 0),
        };
        let kind = counted!(n, "Folder, {n} track", "Folder, {n} tracks");
        (f.name.clone(), kind, c, level)
    } else if let Some((i, t)) = current(v) {
        let mut kind = match instrument(t) {
            _ if t.lane.mute_keys() => say("no instrument").into(),
            _ if collected(t).is_some() => {
                let name = collected(t).unwrap_or_default();
                // Abbreviations and names of the user stay as they are.
                let own = t.lane.rigged().map_or(t.lane.instrument().is_some(), |r| !r.name.is_empty());
                match own || name.starts_with("FM") || name.starts_with("XY") {
                    true => name,
                    false => {
                        let low = lang::lower(&name);
                        if let Some(short) = lang::shorter(&name) {
                            lang::could_be(&low, || lang::lower(&short));
                        }
                        low
                    }
                }
            }
            Some(Instrument::Patch) | None => say("audio").into(),
            Some(Instrument::Drums) => say("drum kit").into(),
            Some(Instrument::Sampler) => say("sampler").into(),
            Some(Instrument::Synth) => told!("{voice} synth", voice = lang::small(&t.lane.voice)),
        };
        if let Some(s) = &t.lane.sequence {
            let (n, what) = match t.lane.phrased() {
                // Bars of the tape are in no order that anyone knows.
                true => (
                    t.lane.clips.iter().filter(|c| !c.is_blank()).count(),
                    "clip",
                ),
                false => (s.bars as usize, "bar"),
            };
            kind = told!("{kind}, {count}", kind, count = own(&lang::count(n, what)));
        }
        let whole = told!("Track {number}, {kind}", number = i + 1, kind);
        // The number stands on the track as well, so it is the first to go
        // where longer words need the room.
        let kind = match d.measure(own(&whole), 9.) > w - 24. {
            true => {
                let less = capital(&kind);
                if let Some(short) = lang::shorter(&kind) {
                    lang::could_be(&less, || capital(&short));
                }
                shortened(whole, less)
            }
            false => whole,
        };
        (t.lane.name.clone(), kind, hue(v, i), peak(v, i))
    } else {
        d.rect(0., y, w, 3., 0., EDGE);
        // The arrow that folds the inspector stands at the end of the line.
        let none = fit_bold(d, "No track selected", 13., w - 36.);
        d.bold(12., y + 21., 13., &none, TEXT);
        return;
    };
    d.rect(0., y + 2., w, 2., 0., c);
    let name = fit_bold(d, &name, 13., w - 44.);
    d.bold(12., y + 20., 13., &name, TEXT);
    let kind = fit(d, &kind, 11., w - 24.);
    d.text(12., y + 37., 11., &kind, MID);
    // Level of the channel, over the whole width.
    let (mx, mw) = (12., w - 24.);
    d.rect(mx, y + 47., mw, 4., 1., INK);
    d.rect(
        mx,
        y + 47.,
        mw * v.studio.law().gain(level),
        4.,
        1.,
        mix(c, LIFT, 0.15),
    );
}
fn row(d: &mut Draw<'_>, v: &View<'_>, k: usize, y: f32, w: f32) {
    let r = &v.inspector.rows[k];
    let a = Action::Inspect(Part::Row(k));
    let hot = heat(v, a);
    let on = v.inspector.focus && v.inspector.at == k;
    if on {
        d.bezel(5., y, w - 12., line_h(), 3., TEXT, FIELD_ON);
    } else if hot > 0. {
        d.rect(5., y, w - 12., line_h(), 3., FIELD);
    }
    let cy = y + line_h() / 2.;
    let right = w - 14.;
    let value = if r.mixed { say("Mixed") } else { &r.value };
    let part = share(d, &r.label, value, (11., 11.), right - 12. - if r.color.is_some() { 20. } else { 0. }, 10.);
    let label = fit(d, &r.label, 11., part);
    d.text(12., cy, 11., &label, MID);
    let left = 12. + d.measure(&label, 11.).min(part) + 10.;
    let mut end = right;
    if let Some(t) = r.color {
        let c = match t {
            Tint::Track(c, place) => tint(c, place),
            Tint::Folder(0) => rows::NEUTRAL,
            Tint::Folder(c) => tint(c, 0),
            Tint::Clip(0, track, place) => tint(track, place),
            Tint::Clip(c, ..) => launcher::swatch(c),
        };
        d.rect(
            right - 14.,
            cy - 5.,
            14.,
            11.,
            2.,
            if r.mixed { FAINT } else { c },
        );
        end -= 20.;
    }
    let ink = match (r.mixed, r.on) {
        (true, _) => HOT,
        (_, true) => HOT,
        _ => TEXT,
    };
    let text = fit(d, own(value), 11., (end - left).max(20.));
    d.right(end, cy, 11., &text, ink);
    d.hit(a, 4., y, w - 10., line_h());
}

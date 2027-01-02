// SPDX-License-Identifier: GPL-3.0-or-later
//! The tools on show: the bar with their buttons and the grid, the mark at the
//! pointer, and what a knife or an eraser is about to do. The model lives in
//! `studio/tools.rs`.
use super::*;
use crate::{
    session::ranges::Step,
    studio::tools::{hint, Editor, Part, Tool as Hand},
};

/// Height of the bar over the pages below. The arrangement has a wider one.
fn bar_h() -> f32 {
    room::or(23., 37.)
}
/// A page keeps at least this much below its bar, or goes without it.
const ROOM: f32 = 190.;
/// Buttons of the grid, the space between groups, and closest lines.
const GAP: f32 = 10.;
const CLOSE: f64 = 9.;

fn small_w() -> f32 {
    room::or(24., 34.)
}
pub(super) fn command(id: &str) -> Action {
    Action::Command(commands::index(id) as u16)
}
/// The picture of a tool. Shapes differ, so colour never has to tell.
pub(super) fn glyph(d: &mut Draw<'_>, tool: Hand, x: f32, y: f32, c: u32) {
    let (x, y) = (d.px(x), d.py(y));
    match tool {
        Hand::Pointer => {
            let all = [
                (x - 4., y - 7.),
                (x + 5., y + 2.),
                (x + 1., y + 2.),
                (x + 3., y + 6.),
                (x + 0.8, y + 7.),
                (x - 1.2, y + 3.),
                (x - 4., y + 5.5),
            ];
            d.poly(&all, c);
        }
        Hand::Time => {
            d.rect(x - 6., y - 6., 2., 12., 0., c);
            d.rect(x + 4., y - 6., 2., 12., 0., c);
            d.wash(x - 4., y - 4., 8., 8., c, 110);
        }
        Hand::Pencil => {
            d.poly(
                &[
                    (x + 2.5, y - 6.5),
                    (x + 6.5, y - 2.5),
                    (x - 1.5, y + 5.5),
                    (x - 5.5, y + 1.5),
                ],
                c,
            );
            d.poly(&[(x - 6., y + 2.8), (x - 2.8, y + 6.), (x - 7., y + 7.)], c);
        }
        Hand::Knife => {
            d.poly(
                &[(x - 6.5, y + 6.5), (x - 3., y - 1.5), (x + 1.5, y + 2.5)],
                c,
            );
            d.line(x - 0.5, y + 0.5, x + 5.5, y - 5.5, 3., c);
        }
        Hand::Eraser => {
            d.poly(
                &[
                    (x - 1., y - 6.),
                    (x + 6.5, y - 1.5),
                    (x + 1., y + 5.),
                    (x - 6.5, y + 0.5),
                ],
                c,
            );
            d.rect(x - 6., y + 6., 12., 1., 0., c);
        }
        Hand::Audition => {
            // A loudspeaker and what comes out of it.
            d.rect(x - 7., y - 2.5, 3., 5., 0., c);
            d.poly(
                &[
                    (x - 4.5, y - 2.5),
                    (x, y - 6.5),
                    (x, y + 6.5),
                    (x - 4.5, y + 2.5),
                ],
                c,
            );
            for (at, h) in [(2.5, 3.), (5.5, 5.5)] {
                d.path(
                    &[(x + at - 1., y - h), (x + at, y), (x + at - 1., y + h)],
                    1.5,
                    c,
                );
            }
        }
        Hand::Spray => {
            // A can, and dots that get farther apart.
            d.rect(x - 7., y - 2., 6., 9., 1., c);
            d.rect(x - 5.5, y - 5., 3., 2., 0., c);
            for (dx, dy) in [
                (1., -5.),
                (3.5, -7.),
                (3.5, -3.),
                (6., -5.),
                (6., -1.),
                (6., -8.),
            ] {
                d.rect(x + dx - 0.5, y + dy, 1.5, 1.5, 0., c);
            }
        }
    }
}
pub(super) fn small(
    d: &mut Draw<'_>,
    v: &View<'_>,
    a: Action,
    (x, y, w, h): (f32, f32, f32, f32),
    lit: bool,
) -> u32 {
    key(d, x, y, w, h, lit, LIT, heat(v, a));
    d.hit(a, x, y, w, h);
    if lit {
        HOT
    } else {
        TEXT
    }
}
/// The tools of an editor. Returns the right edge.
fn picks(d: &mut Draw<'_>, v: &View<'_>, editor: Editor, x: f32, y: f32, h: f32) -> f32 {
    let own = v.studio.tool_of(editor);
    let all = Hand::of(editor);
    for (n, &tool) in all.iter().enumerate() {
        let at = x + n as f32 * (small_w() + 1.);
        let a = Action::Hand(Part::Pick(editor, tool));
        let on = own == Some(tool);
        let ink = small(d, v, a, (at, y, small_w(), h), on);
        glyph(d, tool, at + small_w() / 2., y + h / 2., ink);
        if on {
            // Lit, and underlined for whoever does not see the colour.
            d.rect(at + 5., y + h - 3., small_w() - 10., 2., 0., HOT);
        }
    }
    x + all.len() as f32 * (small_w() + 1.) - 1.
}
/// The grid that all editors share. Returns the right edge.
fn grid_keys(d: &mut Draw<'_>, v: &View<'_>, x: f32, y: f32, h: f32) -> f32 {
    let snap = v.studio.snap_settings();
    let (cy, wide) = (y + h / 2., 62.);
    let coarser = command("snap.coarser");
    let arrow = room::or(17., 34.);
    let ink = small(d, v, coarser, (x, y, arrow, h), false);
    let mx = x + arrow / 2. - 2.5;
    d.poly(&[(mx + 5., cy - 4.), (mx + 5., cy + 4.), (mx, cy)], ink);
    // The value itself turns to the next division.
    let at = x + arrow + 1.;
    let name = fit(d, v.studio.snap_name(), 11., wide - 6.);
    let ink = small(d, v, command("snap.division"), (at, y, wide, h), false);
    d.center(
        at + wide / 2.,
        cy,
        11.,
        &name,
        if v.snap { ink } else { DIM },
    );
    let at = at + wide + 1.;
    let ink = small(d, v, command("snap.finer"), (at, y, arrow, h), false);
    let mx = at + arrow / 2. - 2.5;
    d.poly(
        &[(mx, cy - 4.), (mx, cy + 4.), (mx + 5., cy)],
        ink,
    );
    let mut at = at + arrow + 4.;
    let all = [
        ("snap.relative", snap.relative),
        ("snap.edges", snap.edges),
        ("snap.marks", snap.marks),
    ];
    for (n, (id, on)) in all.into_iter().enumerate() {
        let c = small(d, v, command(id), (at, y, small_w(), h), on);
        let (mx, my) = (d.px(at + small_w() / 2.), d.py(cy));
        match n {
            0 => {
                // Lines of a grid, and a clip that keeps beside them.
                d.rect(mx - 7., my - 6., 1., 12., 0., c);
                d.rect(mx + 2., my - 6., 1., 12., 0., c);
                d.rect(mx - 4., my - 2., 4., 5., 0., c);
                d.rect(mx + 5., my - 2., 4., 5., 0., c);
            }
            1 => {
                // Two clips that meet at an edge.
                d.rect(mx - 7., my - 4., 6., 8., 1., c);
                d.rect(mx + 1., my - 4., 6., 8., 1., c);
                d.rect(mx - 0.5, my - 7., 1., 14., 0., c);
            }
            _ => {
                d.rect(mx - 4., my - 6., 1.5, 12., 0., c);
                d.poly(
                    &[(mx - 2.5, my - 6.), (mx + 5., my - 3.), (mx - 2.5, my)],
                    c,
                );
            }
        }
        if on {
            d.rect(at + 5., y + h - 3., small_w() - 10., 2., 0., HOT);
        }
        at += small_w() + 1.;
    }
    at - 1.
}
/// Tools and grid at the left of the arrangement's own bar.
pub(super) fn arrange(d: &mut Draw<'_>, v: &View<'_>, x: f32, y: f32, h: f32) -> f32 {
    let mut x = picks(d, v, Editor::Arrange, x, y, h) + GAP;
    if v.studio.strands_ready() {
        x = drawing(d, v, x, y, h) + GAP;
    }
    let wide = room::or(28., 34.);
    button(d, v, Action::Snap, x, y, wide, h, "", v.snap, true);
    grid_keys(d, v, x + wide + 1., y, h) + GAP
}
/// How the pencil draws in the lane that has the keys: freely, straight, or
/// one shape after another. Returns the right edge.
fn drawing(d: &mut Draw<'_>, v: &View<'_>, x: f32, y: f32, h: f32) -> f32 {
    use crate::studio::{arrange::Part as Spot, strands};
    let hand = v.studio.strand_hand_tool();
    let mut at = x;
    for tool in [
        strands::Tool::Pencil,
        strands::Tool::Line,
        strands::Tool::Shape,
    ] {
        let a = Action::Arrange(Spot::Strand(strands::Part::Tool(tool)));
        let on = hand == tool;
        let c = small(d, v, a, (at, y, small_w(), h), on);
        let (mx, my) = (d.px(at + small_w() / 2.), d.py(y + h / 2.));
        let way: Vec<(f32, f32)> = match tool {
            strands::Tool::Line => vec![(mx - 7., my + 5.), (mx + 7., my - 5.)],
            strands::Tool::Shape => (0..=6)
                .map(|k| {
                    let up = if k % 2 == 0 { 4. } else { -4. };
                    (mx - 7.5 + k as f32 * 2.5, my + up)
                })
                .collect(),
            _ => (0..=14)
                .map(|k| {
                    let t = k as f32 / 14.;
                    let up = (t * std::f32::consts::TAU).sin() * (5. - 3. * t);
                    (mx - 7. + 14. * t, my - up)
                })
                .collect(),
        };
        d.path(&way, 1.6, c);
        if on {
            d.rect(at + 5., y + h - 3., small_w() - 10., 2., 0., HOT);
        }
        at += small_w() + 1.;
    }
    at - 1.
}

/// What can be done with marked time, in groups. The keys are in the hints.
const RANGE: [&[&str]; 5] = [
    &[
        "arrange.cut",
        "arrange.copy",
        "arrange.paste",
        "edit.delete",
    ],
    &[
        "arrange.delete-time",
        "arrange.insert-time",
        "arrange.duplicate-time",
        "range.repeat",
    ],
    &["edit.split", "arrange.loop", "range.reverse"],
    &["bounce.join", "bounce.new-track"],
    &["arrange.in-range"],
];
/// Buttons for marked time, as many as there is room for. Returns the right
/// edge. All of them are commands, so keys and the palette have the rest.
pub(super) fn range(d: &mut Draw<'_>, v: &View<'_>, x: f32, y: f32, h: f32, end: f32) -> f32 {
    let mut x = x;
    for group in RANGE {
        for id in group {
            if x + small_w() > end {
                return x;
            }
            let a = command(id);
            let on = v.studio.marked_ready(id);
            let hot = if on { heat(v, a) } else { 0. };
            key(d, x, y, small_w(), h, false, LIT, hot);
            sign(
                d,
                id,
                x + small_w() / 2.,
                y + h / 2.,
                if on { TEXT } else { FAINT },
            );
            if on {
                d.hit(a, x, y, small_w(), h);
            }
            x += small_w() + 1.;
        }
        x += 5.;
    }
    x
}
/// The picture of an edit of marked time.
fn sign(d: &mut Draw<'_>, id: &str, x: f32, y: f32, c: u32) {
    let (x, y) = (d.px(x), d.py(y));
    // Arrow heads that point left and right.
    let left = |d: &mut Draw<'_>, x: f32, y: f32| {
        d.poly(&[(x - 3.5, y), (x + 1.5, y - 4.), (x + 1.5, y + 4.)], c)
    };
    let right = |d: &mut Draw<'_>, x: f32, y: f32| {
        d.poly(&[(x + 3.5, y), (x - 1.5, y - 4.), (x - 1.5, y + 4.)], c)
    };
    match id {
        "edit.delete" => icon(d, Action::Delete, x, y, c),
        "edit.split" => {
            // Cut at both ends.
            d.rect(x - 4., y - 7., 1.5, 14., 0., c);
            d.rect(x + 3., y - 7., 1.5, 14., 0., c);
            d.rect(x - 1.5, y - 3., 3.5, 6., 0., c);
            d.rect(x - 8., y - 3., 3., 6., 0., c);
            d.rect(x + 5.5, y - 3., 3., 6., 0., c);
        }
        "arrange.cut" => {
            d.line(x - 3.5, y + 2.5, x + 3., y - 6.5, 1.6, c);
            d.line(x + 3.5, y + 2.5, x - 3., y - 6.5, 1.6, c);
            d.arc(x - 3.5, y + 4., 2.2, 0., 360., 1.4, c);
            d.arc(x + 3.5, y + 4., 2.2, 0., 360., 1.4, c);
        }
        "arrange.copy" => icon(d, Action::Duplicate, x, y, c),
        "arrange.paste" => {
            // A board with a sheet on it.
            let round = [
                (x + 4., y - 5.),
                (x + 6., y - 5.),
                (x + 6., y + 6.),
                (x - 6., y + 6.),
                (x - 6., y - 5.),
                (x - 4., y - 5.),
            ];
            d.elbow(&round, 1.3, c);
            d.rect(x - 3., y - 7., 6., 4., 1., c);
            d.rect(x - 3., y - 0.5, 6., 1., 0., c);
            d.rect(x - 3., y + 2.5, 6., 1., 0., c);
        }
        "arrange.delete-time" => {
            // Both sides come together.
            d.rect(x - 0.5, y - 7., 1., 14., 0., c);
            right(d, x - 5., y);
            left(d, x + 5., y);
        }
        "arrange.insert-time" => {
            // Both sides go apart.
            d.rect(x - 1.5, y - 7., 1., 14., 0., c);
            d.rect(x + 1.5, y - 7., 1., 14., 0., c);
            left(d, x - 5., y);
            right(d, x + 5.5, y);
        }
        "arrange.duplicate-time" => {
            d.rect(x - 7., y - 4., 6., 8., 1., c);
            d.wash(x + 1., y - 4., 6., 8., c, 120);
        }
        "range.repeat" => {
            for n in 0..3 {
                let at = x - 7. + n as f32 * 5.;
                d.rect(at, y - 4., 4., 8., 1., c);
            }
        }
        "arrange.loop" => icon(d, Action::Loop, x, y, c),
        "range.reverse" => {
            left(d, x - 4., y);
            d.rect(x - 2.5, y - 1., 9., 2., 0., c);
        }
        "bounce.join" => {
            // One clip where there were some.
            d.rect(x - 7., y - 5., 4., 4., 0., c);
            d.rect(x - 2., y - 5., 4., 4., 0., c);
            d.rect(x + 3., y - 5., 4., 4., 0., c);
            d.rect(x - 7., y + 1., 14., 5., 1., c);
        }
        "bounce.new-track" => {
            // Sound that goes to a new row.
            for (n, tall) in [3., 7., 5., 8., 4.].into_iter().enumerate() {
                let at = x - 7. + n as f32 * 3.;
                d.rect(at, y - tall / 2., 1.5, tall, 0., c);
            }
            d.rect(x - 7., y + 6., 14., 1., 0., c);
        }
        _ => {
            // Clips in a frame.
            let all = [
                (x - 7., y - 6.),
                (x + 7., y - 6.),
                (x + 7., y + 6.),
                (x - 7., y + 6.),
                (x - 7., y - 6.),
            ];
            d.path(&all, 1.2, c);
            d.rect(x - 4., y - 3., 8., 2.5, 0., c);
            d.rect(x - 4., y + 1., 5., 2.5, 0., c);
        }
    }
}

/// The editor on the page below, if tools work on what it shows now.
fn paged(v: &View<'_>) -> Option<Editor> {
    let (_, t) = current(v)?;
    match v.tab {
        Tab::Notes if v.studio.events_shown() => {
            let own = v.studio.event_desk();
            (!own.help && v.studio.events_scene().is_ok()).then_some(Editor::Audio)
        }
        Tab::Notes if audio::shown(v) => {
            let c = t.lane.clips.get(v.clip)?;
            (!v.wave.help && v.wave.map(c).is_some()).then_some(Editor::Audio)
        }
        Tab::Notes => {
            let on = instrument(t).is_some() && v.roll.ready() && !v.roll.help;
            on.then_some(Editor::Notes)
        }
        Tab::Tools(CURVE) => {
            let p = v.auto;
            let on = p.chooser.is_none() && !p.help && !p.name.is_empty();
            on.then_some(Editor::Curve)
        }
        _ => None,
    }
}
/// The bar over a page. Returns the height that it takes.
pub(super) fn strip(d: &mut Draw<'_>, v: &View<'_>, w: f32, y: f32, h: f32) -> f32 {
    let Some(editor) = paged(v).filter(|_| h >= ROOM + bar_h()) else {
        return 0.;
    };
    d.rect(0., y, w, bar_h(), 0., PANEL);
    d.rect(0., y + bar_h() - 1., w, 1., 0., INK);
    let (cy, kh) = (y + 2., bar_h() - 5.);
    let x = picks(d, v, editor, 12., cy, kh) + GAP;
    let wide = room::or(28., 34.);
    button(d, v, Action::Snap, x, cy, wide, kh, "", v.snap, true);
    let x = grid_keys(d, v, x + wide + 1., cy, kh) + GAP + 4.;
    let said = match v.studio.tool_of(editor) {
        Some(tool) => told!("{tool}   •   {hint}", tool = tool.name(), hint = hint(editor, tool)),
        None => say("A note tool of its own is in hand").into(),
    };
    let said = fit(d, &said, 11., w - x - 14.);
    d.text(x, y + bar_h() / 2., 11., &said, MID);
    bar_h()
}

/// What the pointer holds, beside it.
pub(super) fn mark(d: &mut Draw<'_>, v: &View<'_>, w: f32, h: f32) {
    let Some((tool, x, y)) = v.studio.tool_mark() else {
        return;
    };
    let (x, y) = ((x + 11.).min(w - 20.), (y + 13.).min(h - 20.));
    d.bezel(x, y, 19., 19., 4., EDGE, PANEL);
    glyph(d, tool, x + 9.5, y + 9.5, HOT);
}

/// The grid behind the lanes. Values that the ordinary lines have no place for
/// get lines of their own.
pub(super) fn grid(d: &mut Draw<'_>, v: &View<'_>, axis: &Axis, all: &[Section], y: f32, h: f32) {
    let step = v.studio.snap_step();
    let own = match step {
        Step::Beats(b) => ![0.25, 0.5, 1., 2.].contains(&b) && b < 4.,
        Step::Bar => false,
    };
    let from = axis.start.max(0.);
    let near = tempo_of(all, from).beat() * step.quarters_or(4.);
    if !own || axis.px(near) < CLOSE as f32 {
        return super::grid(d, axis, all, y, h);
    }
    let range = (
        (from as u64).saturating_sub(1),
        (axis.start + axis.span) as u64 + 1,
    );
    for at in v.session.step_lines(range, step) {
        d.rect(axis.at(at as f64), y, 1., h, 0., GRID_LOW);
    }
    lines(axis, all, |i, l| {
        let c = match l.beat {
            0. if i > 0 => GRID_CHANGE,
            b if b % l.bar == 0. => GRID_BAR,
            b if b % 1. == 0. && l.fine < 1. => GRID_BEAT,
            _ => return,
        };
        d.rect(l.x, y, 1., h, 0., c);
    });
}
/// The slowest tempo of the section at a frame, in which lines lie widest.
fn tempo_of(all: &[Section], frame: f64) -> Bpm {
    let i = all.partition_point(|s| s.frame as f64 <= frame).max(1) - 1;
    all[i].bpm.max(all[i].to)
}

/// Lines where the knife cuts, and what the eraser takes, over the clips.
pub(super) fn lanes(d: &mut Draw<'_>, v: &View<'_>, axis: &Axis, places: &[(usize, f32, f32)]) {
    let (ux, end) = (d.unit().0, axis.x + axis.w);
    if let Some((cuts, first, last)) = v.studio.knife_lines() {
        let held = v.studio.lanes_shown().is_some();
        let rows = places.iter().filter(|p| (first..=last).contains(&p.0));
        for &(r, ry, rh) in rows {
            let rh = v.arrange.own.get(r).map_or(rh, |h| h.min(rh));
            for at in &cuts {
                let x = axis.at(*at as f64);
                if x < axis.x || x > end {
                    continue;
                }
                let (x, y) = (d.px(x), d.py(ry + 1.));
                let ink = if held { HOT } else { TEXT };
                d.rect(x - ux, y, 3. * ux, rh - 3., 0., INK);
                d.rect(x, y, ux, rh - 3., 0., ink);
                d.poly(&[(x - 4., y), (x + 4. + ux, y), (x + ux / 2., y + 5.)], ink);
            }
        }
    }
    let place = |track: usize| {
        let row = |p: &&(usize, f32, f32)| v.arrange.rows[p.0].row == Row::Track(track);
        let &(n, ry, rh) = places.iter().find(row)?;
        Some((ry, v.arrange.own.get(n).map_or(rh, |h| h.min(rh))))
    };
    // What the audition tool plays, and copies that are on their way.
    if let Some((track, at)) = v.studio.listen_clip_line() {
        let x = axis.at(at as f64);
        if let Some((ry, rh)) = place(track).filter(|_| x >= axis.x && x < end) {
            line(d, x, (ry + 1., rh - 3.));
        }
    }
    let stretched = v.studio.clips_stretching();
    for &(track, start, last) in stretched.iter().flat_map(|s| &s.later) {
        let Some((ry, rh)) = place(track) else {
            continue;
        };
        let l = d.px(axis.at(start as f64).max(axis.x));
        let r = d.px(axis.at(last as f64).min(end));
        if r > l {
            let (y, h) = (d.py(ry + 1.), rh - 3.);
            d.wash(l, y, r - l, h, LIFT, 60);
            for x in [l, r - ux] {
                d.rect(x, y, ux, h, 0., TEXT);
            }
            for y in [y, y + h - ux] {
                d.rect(l, y, r - l, ux, 0., TEXT);
            }
        }
    }
    if let Some(s) = &stretched {
        let x = axis.at(s.edge.1 as f64);
        if let Some((ry, _)) = place(s.edge.0).filter(|_| x >= axis.x && x < end) {
            let w = d.measure(&s.label, 11.) + 12.;
            let x = d.px((x + 6.).min(end - w).max(axis.x));
            let y = d.py(ry + 3.);
            d.bezel(x, y, w, 17., 4., EDGE, PANEL);
            d.text(x + 6., y + 8.5, 11., &s.label, TEXT);
        }
    }
    let drops = v.studio.spray_drops();
    for p in drops {
        let Some((ry, rh)) = place(p.track) else {
            continue;
        };
        let l = axis.at(p.start as f64).max(axis.x);
        let r = axis.at((p.start + p.len) as f64).min(end);
        if r > l {
            let (x, y) = (d.px(l), d.py(ry + 2.));
            let (w, h) = ((r - l).max(2. * ux), rh - 5.);
            // Shaded as far as the next one, so that many do not get dark.
            let after = drops
                .iter()
                .filter(|o| o.track == p.track && o.start > p.start);
            let next = after.map(|o| d.px(axis.at(o.start as f64)));
            let next = next.fold(x + w, f32::min);
            d.wash(x, y, (next - x).max(0.), h, LIFT, 60);
            d.rect(x, y, ux, h, 0., HOT);
            d.rect(x, y, w, ux, 0., TEXT);
            d.rect(x, y + h - ux, w, ux, 0., TEXT);
        }
    }
    let Some(s) = v.studio.lanes_shown().filter(|s| s.tool == Hand::Eraser) else {
        return;
    };
    let part = s.second.then(|| v.studio.lanes_part(s));
    for &(i, j) in &s.hit {
        let row = |p: &&(usize, f32, f32)| v.arrange.rows[p.0].row == Row::Track(i);
        let Some(&(n, ry, rh)) = places.iter().find(row) else {
            continue;
        };
        let rh = v.arrange.own.get(n).map_or(rh, |h| h.min(rh));
        let Some(c) = v.session.tracks[i].lane.clips.get(j) else {
            continue;
        };
        let (a, b) = part.unwrap_or((c.start, c.end()));
        let l = axis.at(a.max(c.start) as f64).max(axis.x);
        let r = axis.at(b.min(c.end()) as f64).min(end);
        if r > l {
            gone(d, (l, ry + 2., r - l, rh - 5.));
        }
    }
}
/// Where the audition tool is: a line with a dark edge to either side.
fn line(d: &mut Draw<'_>, x: f32, (y, h): (f32, f32)) {
    let ux = d.unit().0;
    let x = d.px(x);
    d.rect(x - ux, y, 3. * ux, h, 0., INK);
    d.rect(x, y, ux, h, 0., HOT);
}
/// Its line over the notes, in ticks of the roll.
pub(super) fn swept(d: &mut Draw<'_>, v: &View<'_>, at: impl Fn(f64) -> f32, a: [f32; 4]) {
    let x = v.studio.listen_roll_line().map(at);
    if let Some(x) = x.filter(|x| (a[0]..a[0] + a[2]).contains(x)) {
        line(d, x, (a[1], a[3]));
    }
}
/// Something that is about to go: darker, and struck through.
pub(super) fn gone(d: &mut Draw<'_>, (x, y, w, h): (f32, f32, f32, f32)) {
    d.wash(x, y, w, h, INK, 170);
    d.line(x, y + h / 2., x + w, y + h / 2., 1.5, HOT);
}
/// Lines of a knife in one of the editors below, or the part that goes.
pub(super) fn plan(d: &mut Draw<'_>, all: &[f32], knife: bool, (x, y, w, h): (f32, f32, f32, f32)) {
    let ux = d.unit().0;
    d.clip(x, y, w, h);
    match (knife, all) {
        (false, [a, b]) if b > a => gone(d, (*a, y, b - a, h)),
        (true, all) => {
            for at in all {
                d.rect(d.px(*at) - ux, y, 3. * ux, h, 0., INK);
                d.rect(d.px(*at), y, ux, h, 0., HOT);
            }
        }
        _ => {}
    }
    d.restore();
}
/// Time that is marked in the arrangement, in an editor of one clip.
pub(super) fn marked(d: &mut Draw<'_>, (a, b): (f32, f32), (x, y, w, h): (f32, f32, f32, f32)) {
    let ux = d.unit().0;
    let (l, r) = (a.max(x), b.min(x + w));
    if r <= l {
        return;
    }
    d.wash(l, y, r - l, h, LIFT, 22);
    for (at, side) in [(a, 0.), (b, -ux)] {
        if (x..=x + w).contains(&at) {
            d.rect(d.px(at) + side, y, ux, h, 0., MID);
        }
    }
}
/// The same in the piano roll, and the time that is marked.
pub(super) fn notes(d: &mut Draw<'_>, v: &View<'_>, f: &crate::studio::roll::Frame) {
    let (roll, a) = (v.roll, f.area);
    let ux = d.unit().0;
    let held = roll.marked().map(|(a, b)| (a as f64, b as f64));
    if let Some((p, q)) = held.or(roll.range) {
        marked(d, (f.x(p), f.x(q)), (a.x, a.y, a.w, a.h));
    }
    d.clip(a.x, a.y, a.w, a.h);
    for (i, cuts) in roll.slicing().unwrap_or_default() {
        let y = f.y(roll.notes()[i].key.into());
        for tick in cuts {
            d.rect(d.px(f.x(tick as f64)) - ux, y, 3. * ux, f.row, 0., HOT);
        }
    }
    if let Some((all, (p, q))) = roll.rubbing() {
        for i in all {
            let n = roll.shown(i);
            let l = f.x((n.tick.max(p)) as f64);
            let r = f.x((n.tick + n.len).min(q) as f64);
            gone(d, (l, f.y(n.key.into()), (r - l).max(1.), f.row));
        }
    }
    d.restore();
}
/// What the tool in hand would do with something. The pointer leaves that to
/// the thing itself.
pub(super) fn use_of(v: &View<'_>, a: Action) -> Option<&'static str> {
    let (editor, tool) = v.studio.tool_over(a)?;
    let own = || v.studio.lane_about(a).unwrap_or(hint(editor, tool));
    (tool != Hand::Pointer && editor != Editor::Notes).then(own)
}
pub(super) fn describe(part: Part) -> &'static str {
    use crate::studio::clips::Switch;
    match part {
        Part::Pick(editor, tool) => hint(editor, tool),
        Part::Layer(_, Switch::Active) => "Draw new notes in this clip",
        Part::Layer(_, Switch::Eye) => "Hide this clip, or show it",
        Part::Strip => overview::ABOUT,
        Part::Back => "Show what the arrangement showed before the last zoom",
        Part::Layer(_, Switch::Lock) => "Lock the notes of this clip, or free them",
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! Piano roll drawing. The editing model lives in `studio/roll.rs` and shares
//! its `Frame` with this module, so what is drawn is exactly what can be grabbed.
use super::*;
use crate::{
    session::{expression::Lane, key::note_name, PPQ},
    studio::{
        clips::Title,
        roll::{deck::LANES, level, plural,
            tools::{Act, Tool as Pick},
            Area, Frame, Key, Part, Roll, Way, Zone},
    },
};

const GUTTER: f32 = 52.;
const HEADING: f32 = 22.;
const PANE: f32 = 150.;
const THUMB: f32 = 9.;
/// Closest spacing of grid lines that still reads as a grid.
const CLOSE: f64 = 6.;

/// Key list, shown over the notes. Keys come from the registry.
const KEYS: [Line; 58] = [
    (&["notes.tools"], "Note tools"),
    (
        &["notes.left", "notes.right", "notes.up", "notes.down"],
        "Move the note cursor",
    ),
    (
        &["notes.octave-up", "notes.octave-down"],
        "Cursor by octaves",
    ),
    (&["notes.start", "notes.end"], "Cursor to start or end"),
    (&["notes.next", "notes.previous"], "Next or previous note"),
    (
        &["notes.join-next", "notes.join-previous"],
        "Add next or previous",
    ),
    (
        &[
            "notes.extend-left",
            "notes.extend-right",
            "notes.extend-up",
            "notes.extend-down",
        ],
        "Select an area",
    ),
    (&["notes.toggle"], "Select or skip this note"),
    (&["notes.all", "notes.clear"], "Select all, or none"),
    (
        &["notes.same-pitch", "notes.same-octaves"],
        "Select same pitch, in all octaves",
    ),
    (&["notes.insert"], "Add a note"),
    (&["notes.delete"], "Delete notes"),
    (
        &["notes.nudge-left", "notes.nudge-right"],
        "Move by the grid",
    ),
    (&["notes.fine-left", "notes.fine-right"], "Move finely"),
    (
        &["notes.transpose-up", "notes.transpose-down"],
        "Transpose a semitone",
    ),
    (
        &["notes.transpose-octave-up", "notes.transpose-octave-down"],
        "Transpose an octave",
    ),
    (&["notes.shorten", "notes.lengthen"], "Shorten or lengthen"),
    (
        &["notes.shorten-fine", "notes.lengthen-fine"],
        "Change length finely",
    ),
    (&["notes.louder", "notes.softer"], "Velocity by 8"),
    (&["notes.louder-fine", "notes.softer-fine"], "Velocity by 1"),
    (&["notes.ramp"], "Velocity ramp"),
    (&["notes.mute"], "Mute notes"),
    (
        &["notes.chance-down", "notes.chance-up"],
        "Less or more chance",
    ),
    (
        &["notes.repeats-up", "notes.repeats-down"],
        "More or fewer repeats",
    ),
    (
        &["notes.condition-next", "notes.condition-previous"],
        "Condition for playing",
    ),
    (
        &["notes.operators", "notes.effects"],
        "Operators, note effects",
    ),
    (&["notes.duplicate"], "Duplicate after"),
    (
        &["notes.previous-clip", "notes.next-clip"],
        "Clip before or after",
    ),
    (&["notes.all-clips"], "All clips, or one"),
    (&["layers.show"], "Selected clips together"),
    (
        &["layers.next", "layers.previous"],
        "Next or previous layer",
    ),
    (
        &["layers.hide", "layers.lock", "layers.others"],
        "Hide, lock, lock others",
    ),
    (&["layers.keep"], "Keep the active layer"),
    (&["layers.sound"], "Sound above the notes"),
    (
        &["notes.copy", "notes.cut", "notes.paste"],
        "Copy, cut, paste",
    ),
    (
        &["notes.quantize", "notes.quantize-lengths"],
        "Quantize starts, lengths",
    ),
    (&["notes.quantize-both"], "Quantize both"),
    (
        &["notes.grid-coarser", "notes.grid-finer"],
        "Coarser or finer grid",
    ),
    (&["edit.snap"], "Snap to grid"),
    (
        &["notes.lane-next", "notes.lane-previous"],
        "Expression lanes",
    ),
    (
        &["notes.point-next", "notes.point-previous"],
        "Next or previous point",
    ),
    (
        &["notes.point-join-next", "notes.point-join-previous"],
        "Add next or previous point",
    ),
    (
        &["notes.point-add", "notes.point-remove", "notes.curve-clear"],
        "Add, remove, clear points",
    ),
    (
        &[
            "notes.point-raise",
            "notes.point-lower",
            "notes.point-earlier",
            "notes.point-later",
        ],
        "Move points",
    ),
    (
        &[
            "notes.point-raise-fine",
            "notes.point-lower-fine",
            "notes.point-earlier-fine",
            "notes.point-later-fine",
        ],
        "Move points finely",
    ),
    (
        &["notes.curve-larger", "notes.curve-smaller"],
        "Scale the curve",
    ),
    (
        &["notes.pitch-wider", "notes.pitch-closer"],
        "Range of the pitch lane",
    ),
    (&["notes.zoom-in", "notes.zoom-out"], "Zoom time"),
    (&["notes.taller", "notes.shorter"], "Zoom keys"),
    (&["notes.scroll-left", "notes.scroll-right"], "Scroll time"),
    (&["notes.scroll-up", "notes.scroll-down"], "Scroll keys"),
    (&["notes.fit"], "Show everything"),
    (&["notes.locate"], "Playhead to cursor"),
    (&["notes.listen", "notes.preview"], "Hear cursor, preview"),
    (&["notes.tool"], "Draw or select tool"),
    (&["notes.steps"], "Step input"),
    // Drags are not keys, so these two are always as written.
    (&[], "Shift or Alt drag ignores the grid"),
    (&[], "Ctrl+drag selects an area"),
];

fn put(d: &mut Draw<'_>, part: Part, a: Area) {
    d.hit(Action::Roll(part), a.x, a.y, a.w, a.h);
}
pub(crate) fn note_face(c: u32, velocity: u8) -> u32 {
    let v = velocity as f32 / 127.;
    mix(mix(WELL, c, note_floor()), mix(c, LIFT, 0.22), v)
}
fn length(ticks: u32) -> String {
    let steps = (ticks as f64 / STEP as f64 * 100.).round() / 100.;
    format!("{steps}/16")
}

pub(super) fn draw(d: &mut Draw<'_>, v: &View<'_>, w: f32, y: f32, h: f32) {
    let Some((i, t)) = current(v) else {
        empty(d, w, y, h, "No notes to edit yet", START);
        return;
    };
    let roll = v.roll;
    let Some(kind) = instrument(t) else {
        let body = "Draw a clip on this track to write some, or press F4 for MIDI tools.";
        empty(d, w, y, h, "There are no notes on this track", body);
        return;
    };
    if !roll.ready() {
        let body = "Select a track without added or printed audio, or press F4 for MIDI tools.";
        empty(d, w, y, h, "These notes are printed to audio", body);
        return;
    }
    if roll.help {
        help(d, v, w, y, h);
        return;
    }
    let c = hue(v, i);
    let x = 12. + GUTTER;
    let curves = v.studio.carried_shown();
    let side = if roll.tools.open || curves {
        notetools::WIDTH
    } else {
        PANE
    };
    let gw = (w - x - THUMB - side - 34.).max(60.);
    let foot = y + h - 6. - THUMB;
    let lifts = roll.tools.release;
    let lane_h = (h * if lifts { 0.16 } else { 0.21 }).clamp(30., 72.);
    // The expression lane takes its room from the notes.
    let feel = (curves || roll.feel.lane.is_some()).then(|| {
        let h = match curves {
            true => (h * if lifts { 0.26 } else { 0.34 }).clamp(56., 170.),
            false => (h * 0.27).clamp(40., 110.),
        };
        Area {
            x,
            y: foot - 3. - h,
            w: gw,
            h,
        }
    });
    let release = lifts.then(|| Area {
        x,
        y: feel.map_or(foot, |a| a.y) - 3. - lane_h,
        w: gw,
        h: lane_h,
    });
    let lane = Area {
        x,
        y: release.or(feel).map_or(foot, |a| a.y) - 3. - lane_h,
        w: gw,
        h: lane_h,
    };
    let top = y + 3. + HEADING;
    let words = Area {
        x,
        y: top,
        w: gw,
        h: legend::HEIGHT,
    };
    let look = v.studio.note_look();
    let named = look.legend && look.tint != Tint::Clip && lane.y - top > 5. * words.h;
    let top = if named { top + words.h + 1. } else { top };
    let wave = Area {
        x,
        y: top,
        w: gw,
        h: layers::SOUND,
    };
    let heard = !v.studio.layer_sounds().is_empty() && lane.y - top > 3. * layers::SOUND;
    let top = if heard { top + wave.h + 2. } else { top };
    let grid = Area {
        x,
        y: top,
        w: gw,
        h: (lane.y - 4. - top).max(20.),
    };
    let f = roll.frame(grid);
    d.rect(
        11.,
        y + 2.,
        x - 11. + gw + THUMB + 4.,
        foot + THUMB + 1. - y - 2.,
        0.,
        INK,
    );
    let drums = kind == Instrument::Drums;
    let root = t.lane.sequence.as_ref().and_then(|s| s.sample);
    let root = root.filter(|_| kind == Instrument::Sampler).map(|s| s.root);

    rows(d, roll, &f, c, drums, root);
    behind::draw(d, v, &f);
    notetools::ghosts(d, v, &f, &roll.tools.ghosts);
    notetools::ghosts(d, v, &f, &roll.around);
    loops(d, roll, &f, c);
    notes(d, v, &f, c, drums);
    if heard {
        layers::sounds(d, v, &f, wave);
    }
    notetools::key_names(d, roll, &f);
    notetools::plans(d, roll, &f, c);
    hands::notes(d, v, &f);
    velocities(d, v, &f, lane, c);
    if let Some(a) = release {
        notetools::releases(d, roll, &f, a, c);
        put(d, Part::Release, a);
    }
    match feel {
        Some(a) if curves => carried::lane(d, v, roll, &f, a, c),
        Some(a) => expression(d, roll, &f, a, c, v.playing),
        None => {}
    }
    overlay(d, roll, &f);
    playhead(d, roll, &f, grid, v.playing);
    hands::swept(d, v, |t| f.x(t), [grid.x, grid.y, grid.w, grid.h]);
    if named {
        legend::draw(d, v, words, c);
    }
    keyboard(d, v, &f, c, drums, root);
    let head = Area {
        x,
        y: y + 3.,
        w: gw,
        h: HEADING - 1.,
    };
    heading(d, v, &f, head, c);

    put(d, Part::Grid, grid);
    put(d, Part::Velocity, lane);
    // The way to the expression lane, below the word for the velocities.
    let more = Area {
        x: 12.,
        y: lane.y + lane.h - 15.,
        w: GUTTER - 4.,
        h: 15.,
    };
    let action = Action::Roll(Part::Do(Key::Feel(Way::Lane(1))));
    let on = feel.is_some() && !curves;
    key(d, more.x, more.y, more.w, more.h, on, LIT, heat(v, action));
    let ink = if on { HOT } else { TEXT };
    d.center(
        more.x + more.w / 2.,
        more.y + more.h / 2.,
        9.,
        "Curves",
        ink,
    );
    d.hit(action, more.x, more.y, more.w, more.h);
    // And one to the curves for settings of the track, above it or beside the
    // lane for how fast keys come up.
    let host = release.map_or(more.y, |a| a.y + a.h);
    let more = Area {
        y: host - 16.,
        ..more
    };
    let action = Action::Carried(carried::OPEN);
    key(d, more.x, more.y, more.w, more.h, curves, LIT, heat(v, action));
    let ink = if curves { HOT } else { TEXT };
    d.center(more.x + more.w / 2., more.y + more.h / 2., 9., "Settings", ink);
    d.hit(action, more.x, more.y, more.w, more.h);
    if let Some(a) = feel.filter(|_| !curves) {
        put(d, Part::Feel, a);
        let label = Area {
            x: 12.,
            w: GUTTER - 2.,
            ..a
        };
        put(d, Part::Do(Key::Feel(Way::Lane(1))), label);
    }
    put(d, Part::Ruler, head);
    let time = Area {
        x,
        y: foot,
        w: gw,
        h: THUMB,
    };
    let pitch = Area {
        x: x + gw + 2.,
        y: grid.y,
        w: THUMB,
        h: grid.h,
    };
    let (a, b) = roll.time_thumb();
    thumb(d, v, Part::TimeBar, time, (a as f32, b as f32));
    thumb(d, v, Part::PitchBar, pitch, roll.pitch_thumb(grid));
    if curves {
        carried::page(d, v, (w - 14. - side, y, side, h));
        return carried::chooser(d, v, w - 10. - side, y, h);
    }
    if roll.tools.open {
        notetools::page(d, v, (w - 14. - side, y, side, h));
        return;
    }
    pane(d, v, t, kind, root, (w - 14. - PANE, y, PANE, h));
}

/// Spacing of grid lines in ticks: the snap grid, or coarser when zoomed out.
fn spacing(roll: &Roll, f: &Frame) -> u32 {
    let per = f.area.w as f64 / f.span;
    let mut step = roll.grid;
    let (bar, beat) = roll.meters.sizes(f.start.max(0.) as u32);
    for next in [beat, bar] {
        if step as f64 * per < CLOSE {
            step = step.max(next);
        }
    }
    while step as f64 * per < CLOSE && step < roll.ticks() {
        step *= 2;
    }
    step
}
pub(super) fn each_line(roll: &Roll, f: &Frame, mut draw: impl FnMut(u32, f32)) {
    let end = (f.start + f.span).min(roll.ticks() as f64 - 1.);
    roll.meters.lines(spacing(roll, f), f.start, end, |tick| {
        if tick as f64 >= f.start {
            draw(tick, f.x(tick as f64));
        }
    });
}
/// Where the groove puts every second step, as dashed lines.
fn guides(d: &mut Draw<'_>, roll: &Roll, f: &Frame) {
    let Some(g) = &roll.groove else {
        return;
    };
    let a = f.area;
    let (ux, uy) = d.unit();
    let ink = mix(WELL, HOT, 0.62);
    let end = (f.start + f.span).min(roll.ticks() as f64);
    // The size of the steps can change with every pair of the largest ones.
    let far = |step: f64| step * a.w as f64 / f.span < CLOSE;
    if far(480.) {
        return;
    }
    let mut base = (f.start.max(0.) / 960.).floor() * 960.;
    while base < end {
        let (step, share) = g.pair(base);
        let (late, own) = (base + step * (1. + share), base);
        base += if far(step) { 960. } else { step * 2. };
        if share <= 0. || far(step) || late < f.start || late > end || own + step >= end {
            continue;
        }
        let x = d.px(f.x(late));
        let (mut y, dash) = (d.py(a.y), 6. * uy);
        while y < a.y + a.h {
            d.rect(x, y, ux, dash, 0., ink);
            y += dash + 4. * uy;
        }
    }
}
pub(super) fn line_ink(roll: &Roll, tick: u32) -> u32 {
    if roll.meters.is_bar(tick) {
        LINE_BAR
    } else if roll.meters.is_beat(tick) {
        GROOVE
    } else {
        LINE_MID
    }
}
fn rows(d: &mut Draw<'_>, roll: &Roll, f: &Frame, c: u32, drums: bool, root: Option<u8>) {
    let a = f.area;
    let (ux, uy) = d.unit();
    d.clip(a.x, a.y, a.w, a.h);
    d.rect(a.x, a.y, a.w, a.h, 0., VOID);
    // What the selected clip plays is lit. The rest of the sequence is dimmer.
    let end = f.x(roll.ticks() as f64).min(a.x + a.w);
    // Ahead of the first bar there is only room for the clip before.
    let first = f.x(0.).clamp(a.x, end);
    let place = |(p, q): (f64, f64)| (f.x(p).clamp(first, end), f.x(q).clamp(first, end));
    let lit: Vec<(f32, f32)> = match &roll.parts[..] {
        [] => vec![roll.window.map_or((first, end), place)],
        all => all
            .iter()
            .copied()
            .map(place)
            .filter(|p| p.1 > p.0)
            .collect(),
    };
    let mut spots = vec![];
    let mut at = first;
    for (l, r) in lit {
        spots.push((at, l, false));
        spots.push((l.max(at), r, true));
        at = r.max(at);
    }
    spots.push((at, end, false));
    let pointed = roll.point.map(|p| p.1 as i32);
    let spans = notetools::spans(roll, f, end);
    for key in f.lines() {
        let sharp = NAMES[key as usize % 12].contains('#');
        let mut base = if sharp && !drums {
            ROLL_SHARP
        } else {
            ROLL_ROW
        };
        if root == Some(key as u8) {
            base = mix(base, c, 0.12);
        }
        if pointed == Some(key) {
            base = mix(base, LIFT, 0.03);
        }
        let y = f.y(key);
        let laned = layers::lane(roll, key).is_some();
        if laned {
            base = mix(ROLL_ROW, SHADE, f32::from(key % 2 == 0) * 0.3);
        }
        for &(l, r, lit) in &spots {
            for (p, q, tonal) in &spans {
                let (l, r) = (l.max(*p), r.min(*q));
                let tonal = tonal.filter(|_| !laned);
                let base = tonal.map_or(base, |k| notetools::face(k, key));
                let base = if lit { base } else { mix(base, SHADE, 0.42) };
                if r > l {
                    d.rect(l, y, r - l, f.row, 0., base);
                }
            }
        }
        // Octaves are always marked. Other rows need room for a rule.
        let octave = key % 12 == 0 && !laned;
        if octave || f.row >= 10. {
            let ink = if octave { OCTAVE } else { ROLL_LINE };
            let y = d.py(y + f.row) - uy;
            d.rect(first, y, end - first, uy, 0., ink);
        }
    }
    each_line(roll, f, |tick, x| {
        d.rect(x, a.y, 1., a.h, 0., line_ink(roll, tick));
    });
    guides(d, roll, f);
    notetools::changes(d, roll, f);
    let close = f.x(roll.ticks() as f64);
    if close <= a.x + a.w {
        d.rect(close, a.y, 2. * ux, a.h, 0., MID);
    }
    d.restore();
}

/// Where the clip starts over, and the edges of clips if all are shown.
fn loops(d: &mut Draw<'_>, roll: &Roll, f: &Frame, c: u32) {
    let a = f.area;
    let ux = d.unit().0;
    d.clip(a.x, a.y, a.w, a.h);
    if let Some((from, to)) = roll.turn {
        for (tick, side) in [(from, 1.), (to, -1.)] {
            let x = d.px(f.x(tick));
            let ink = mix(WELL, mix(c, LIFT, 0.25), 0.8);
            d.rect(x, a.y, 2. * ux, a.h, 0., ink);
            let x = if side > 0. { x } else { x + 2. * ux };
            d.poly(&[(x, a.y), (x + side * 7., a.y), (x, a.y + 7.)], ink);
        }
    }
    for &(from, to) in &roll.parts {
        for tick in [from, to] {
            let x = d.px(f.x(tick));
            d.rect(x, a.y, ux, a.h, 0., mix(WELL, c, 0.7));
        }
    }
    d.restore();
}
fn notes(d: &mut Draw<'_>, v: &View<'_>, f: &Frame, c: u32, drums: bool) {
    let roll = v.roll;
    let inks = layers::Inks::new(v, c);
    let own = roll.deck().own;
    let a = f.area;
    d.clip(a.x, a.y, a.w, a.h);
    let keys = f.keys();
    let (left, right) = (f.start, f.start + f.span);
    let seen = |n: &Note| {
        let (from, to) = (n.tick as f64, (n.tick + n.len) as f64);
        from < right && to > left && keys.contains(&(n.key as i32))
    };
    let hover = roll.hover.filter(|_| !roll.holding());
    // Selected notes go on top, in the same order hits are found.
    // The active layer lies over the others.
    let layered = roll.layered();
    let turns = [(false, false), (false, true), (true, true)];
    for (on, mine) in turns.into_iter().filter(|t| layered || t.1) {
        for i in 0..roll.notes().len() {
            let active = !layered || on || roll.notes()[i].ops.layer == own;
            if roll.picked(i) != on || active != mine {
                continue;
            }
            let n = roll.shown(i);
            if seen(&n) {
                let c = inks.of(&n);
                let zone = hover.filter(|h| h.0 == i).map(|h| h.1);
                match f.is_hit(&n) {
                    true => notetools::hit(d, f, &n, c, on, zone.is_some()),
                    false => note(d, f, &n, notetools::named(roll, &n), c, drums, on, zone),
                }
                notetools::touched(d, roll, f, i, &n);
            }
        }
    }
    if let Some(n) = roll.ghost() {
        let c = inks.of(&n);
        match f.is_hit(&n) && !f.drums {
            true => notetools::hit(d, f, &n, c, true, false),
            false => note(d, f, &n, notetools::named(roll, &n), c, drums, true, None),
        }
    }
    let hand = roll.pen_notes();
    if (f.row >= 8. || !hand.is_empty()) && !f.drums {
        for i in 0..roll.notes().len() {
            let n = roll.shown(i);
            if seen(&n) && !f.is_hit(&n) {
                pitch::bend(d, roll, f, i, &n, hand.contains(&i));
            }
        }
    }
    pitch::points(d, roll, f, &hand);
    d.restore();
}
/// The curves of the selected notes in the lane that is shown.
fn expression(d: &mut Draw<'_>, roll: &Roll, f: &Frame, a: Area, c: u32, playing: bool) {
    let Some(lane) = roll.feel.lane else { return };
    let (ux, uy) = d.unit();
    d.text(14., a.y + 8., 10., lane.name(), TEXT);
    let (low, high) = roll.feel_range();
    let brief = |v: i16| match lane {
        Lane::Pitch => told!("{number:+}", number = v / 100),
        Lane::Pan if v < 0 => "L".into(),
        Lane::Pan => "R".into(),
        _ => told!("{number}%", number = v / 10),
    };
    if a.h >= 56. {
        d.right(a.x - 4., a.y + 22., 9., brief(high), MID);
        d.right(a.x - 4., a.y + a.h - 6., 9., brief(low), MID);
    }
    d.clip(a.x, a.y, a.w, a.h);
    d.rect(a.x, a.y, a.w, a.h, 0., VOID);
    let end = f.x(roll.ticks() as f64).min(a.x + a.w);
    d.rect(a.x, a.y, end - a.x, a.h, 0., LANE);
    each_line(roll, f, |tick, x| {
        if roll.meters.is_beat(tick) {
            d.rect(x, a.y, 1., a.h, 0., mix(line_ink(roll, tick), WELL, 0.35));
        }
    });
    let shown = roll.feel_notes();
    // Where the notes are, so it is plain what a line belongs to.
    for &i in &shown {
        let n = roll.shown(i);
        let (x, w) = f.bar(&n);
        let (l, r) = (d.px(x), d.px(x + w));
        d.rect(l, a.y, r - l, a.h, 0., mix(LANE, c, 0.14));
        d.rect(l, a.y, ux, a.h, 0., mix(LANE, c, 0.5));
        d.rect(r - ux, a.y, ux, a.h, 0., mix(LANE, c, 0.3));
    }
    let rest = d.py(roll.feel_y(&a, lane.rest()));
    d.rect(a.x, rest, end - a.x, uy, 0., LINE_BEAT_ROLL);
    playhead(d, roll, f, a, playing);
    if shown.is_empty() {
        let middle = a.x + a.w / 2.;
        d.center(
            middle,
            a.y + a.h / 2.,
            11.,
            "Select notes to see and draw what they do",
            MID,
        );
    }
    for &i in &shown {
        let points = roll.lane_curve(i);
        let Some((first, last)) = points.first().zip(points.last()) else {
            continue;
        };
        let place = |p: (u16, i16)| (f.x(roll.feel_tick(i, p.0)), roll.feel_y(&a, p.1));
        let ends = [(0, first.1), (u16::MAX, last.1)].map(place);
        let chosen = |t| roll.lane_chosen((i, t));
        spread(d, roll, lane, (i, &points), c, chosen, place);
        let mut from = ends[0];
        let way = points.iter().map(|p| place(*p)).chain([ends[1]]);
        for to in way {
            d.line(from.0, from.1, to.0, to.1, 1.5, mix(c, LIFT, 0.45));
            from = to;
        }
        // Crowded points of a recording stay a line until there is room.
        let room = (ends[1].0 - ends[0].0) / points.len() as f32;
        for p in &points {
            let on = roll.lane_chosen((i, p.0));
            if room < 5. && !on {
                continue;
            }
            let (x, y) = place(*p);
            pitch::point(d, x, y, on);
        }
    }
    if let Some(corners) = roll.feel.frame() {
        pitch::frame(d, corners);
    }
    d.restore();
}
/// The random ranges of the points of a note, as a band around its curve in a
/// lane or on the note, wherever `place` puts them.
pub(super) fn spread(
    d: &mut Draw<'_>,
    roll: &Roll,
    lane: Lane,
    (i, points): (usize, &[(u16, i16)]),
    c: u32,
    chosen: impl Fn(u16) -> bool,
    place: impl Fn((u16, i16)) -> (f32, f32),
) {
    let (low, high) = lane.range();
    let wide: Vec<i16> = points.iter().map(|p| roll.wide_in(lane, i, p.0)).collect();
    if wide.iter().all(|w| *w == 0) {
        return;
    }
    let edge = |up: bool| {
        let at = |(p, w): (&(u16, i16), &i16)| {
            let to = p.1.saturating_add(if up { *w } else { -*w });
            (p.0, to.clamp(low, high))
        };
        let mut all: Vec<(u16, i16)> = points.iter().zip(&wide).map(at).collect();
        // Before the first point and after the last one it stays level.
        let (first, last) = (all[0].1, all[all.len() - 1].1);
        all.insert(0, (0, first));
        all.push((u16::MAX, last));
        all.iter().map(|p| place(*p)).collect::<Vec<_>>()
    };
    let mut area = edge(true);
    let mut under = edge(false);
    let ink = mix(c, LIFT, 0.45);
    let ends: Vec<_> = area.iter().zip(&under).map(|(t, b)| (t.0, t.1, b.1)).collect();
    under.reverse();
    area.extend(under);
    d.glaze(&area, ink, 0.26);
    let unit = d.unit();
    let ends = &ends[1..ends.len() - 1];
    for ((x, t, b), p) in ends.iter().zip(points) {
        if roll.wide_in(lane, i, p.0) == 0 {
            continue;
        }
        let on = chosen(p.0);
        let at = (d.px(*x), d.py(*t), d.py(*b));
        curve::whisker(d, at, if on { HOT } else { mix(LANE, ink, 0.7) }, on, unit);
    }
}
#[allow(clippy::too_many_arguments)]
fn note(
    d: &mut Draw<'_>,
    f: &Frame,
    n: &Note,
    mut name: String,
    c: u32,
    drums: bool,
    on: bool,
    zone: Option<Zone>,
) {
    let (ux, uy) = d.unit();
    let (x, w) = f.bar(n);
    let left = d.px(x);
    // Neighbours keep one dark pixel between them.
    let w = (d.px(x + w) - ux - left).max(2. * ux);
    let y = f.y(n.key as i32);
    let top = d.py(y);
    let h = (d.py(y + f.row) - uy - top).max(2. * uy);
    let mut face = note_face(c, n.velocity);
    if zone.is_some() {
        face = mix(face, LIFT, 0.16);
    }
    let marked = !n.ops.is_default();
    let carries = !n.expression.carry.is_empty();
    if w < 6. || h < 6. {
        d.rect(left, top, w, h, 0., if on { TEXT } else { face });
        if carries {
            d.rect(left, top + h - uy, w, uy, 0., CARRIED);
        }
        if marked {
            d.rect(left, top, 2. * ux, h, 0., HOT);
        }
        return;
    }
    let rim = mix(face, LIFT, 0.34);
    if n.ops.mute {
        // A muted note is an empty frame.
        face = mix(WELL, face, 0.14);
    }
    // A selected note has a heavy light frame, with a dark inner line where
    // there is room, so it stands out by shape at any velocity.
    let edge = if on {
        d.rect(left, top, w, h, 0., TEXT);
        let (ex, ey) = (2. * ux, if h >= 9. { 2. * uy } else { uy });
        if h >= 16. {
            d.rect(left + ex, top + ey, w - 2. * ex, h - 2. * ey, 0., INK);
            (ex + ux, ey + uy)
        } else {
            (ex, ey)
        }
    } else {
        d.rect(left, top, w, h, 0., rim);
        (ux, uy)
    };
    let (iw, ih) = (w - 2. * edge.0, h - 2. * edge.1);
    d.rect(left + edge.0, top + edge.1, iw, ih, 0., face);
    if drums {
        // A drum's attack matters more than its length.
        d.rect(left, top, 3. * ux, h, 0., mix(face, LIFT, 0.7));
    }
    if zone.is_some() && w >= 14. {
        let grip = (h - 6.).max(3.);
        for (x, z) in [
            (left + 3. * ux, Zone::Start),
            (left + w - 5. * ux, Zone::End),
        ] {
            let ink = if zone == Some(z) {
                INK
            } else {
                mix(face, INK, 0.5)
            };
            d.rect(x, top + (h - grip) / 2., 2. * ux, grip, 0., ink);
        }
    }
    if n.ops.repeats > 1 && w / n.ops.repeats as f32 >= 3. {
        for i in 1..n.ops.repeats {
            let x = d.px(left + w * n.ops.share(i) as f32);
            d.rect(x, top + edge.1, ux, ih, 0., mix(face, INK, 0.75));
        }
    }
    let mut room = w - 12.;
    if carries {
        // A line at its lower right end, clear of the name, with a dark rim.
        let named = h >= 11. && w >= 34.;
        let long = d.px(if named { (w * 0.4).min(16.) } else { iw.min(16.) });
        let (r, foot) = (left + w - edge.0, top + h - edge.1);
        d.rect(r - long, foot - 3. * uy, long, 3. * uy, 0., INK);
        d.rect(r - long + ux, foot - 2. * uy, long - ux, 2. * uy, 0., CARRIED);
    }
    if marked {
        // A light badge with a dark rim, so it shows on any colour.
        let size = if h >= 10. && w >= 12. { 4. } else { 2. };
        let (x, y) = (left + w - edge.0, top + edge.1);
        d.rect(
            x - (size + 1.) * ux,
            y,
            (size + 1.) * ux,
            (size + 1.) * uy,
            0.,
            INK,
        );
        d.rect(x - size * ux, y, size * ux, size * uy, 0., TEXT);
        room -= size + 3.;
    }
    if h >= 11. && w >= 34. {
        if marked {
            let full = told!("{name}  {summary}", name, summary = n.ops.summary());
            if d.measure(&full, 9.) <= room {
                name = full;
            }
        }
        d.text(left + 7., top + h / 2., 9., &name, ink_on(face));
    }
}

fn velocities(d: &mut Draw<'_>, v: &View<'_>, f: &Frame, a: Area, c: u32) {
    let (roll, playing) = (v.roll, v.playing);
    let inks = layers::Inks::new(v, c);
    let (ux, uy) = d.unit();
    // The strip for fingers takes some height, and then the buttons need this.
    if !room::on() || a.h >= 46. {
        d.text(14., a.y + 8., 10., "Velocity", MID);
    }
    let value = roll.focus().filter(|_| roll.holding());
    if let Some(n) = value {
        d.text(14., a.y + 22., 11., n.velocity.to_string(), TEXT);
    }
    d.clip(a.x, a.y, a.w, a.h);
    d.rect(a.x, a.y, a.w, a.h, 0., VOID);
    let end = f.x(roll.ticks() as f64).min(a.x + a.w);
    d.rect(a.x, a.y, end - a.x, a.h, 0., LANE);
    each_line(roll, f, |tick, x| {
        if roll.meters.is_beat(tick) {
            d.rect(x, a.y, 1., a.h, 0., mix(line_ink(roll, tick), WELL, 0.35));
        }
    });
    d.rect(a.x, a.y + a.h - level(&a, 64), end - a.x, 1., 0., NOTCH);
    playhead(d, roll, f, a, playing);
    let base = d.py(a.y + a.h);
    let bar = |d: &Draw<'_>, n: &Note| {
        let x = d.px(f.x(n.tick as f64));
        let top = d.py(base - level(&a, n.velocity));
        (x, top)
    };
    let seen = |n: &Note| {
        let x = f.x(n.tick as f64);
        x > a.x - 8. && x < a.x + a.w
    };
    // Stems first, so every head in a chord stays visible.
    for i in 0..roll.notes().len() {
        let n = roll.shown(i);
        if seen(&n) {
            let (x, top) = bar(d, &n);
            let ink = note_face(inks.of(&n), n.velocity);
            let ink = if roll.picked(i) { TEXT } else { ink };
            d.rect(x, top, 2. * ux, base - top, 0., ink);
        }
    }
    let flag = |d: &mut Draw<'_>, (x, top): (f32, f32)| {
        d.rect(x, top, 8. * ux, 5. * uy, 0., TEXT);
        d.rect(x + ux, top + uy, 6. * ux, 3. * uy, 0., INK);
    };
    if let Some(n) = roll.ghost() {
        let (x, top) = bar(d, &n);
        d.rect(x, top, 2. * ux, base - top, 0., TEXT);
        flag(d, (x, top));
    }
    for on in [false, true] {
        for i in 0..roll.notes().len() {
            let n = roll.shown(i);
            if roll.picked(i) != on || !seen(&n) {
                continue;
            }
            let (x, top) = bar(d, &n);
            if on {
                flag(d, (x, top));
            } else {
                let ink = mix(note_face(inks.of(&n), n.velocity), LIFT, 0.3);
                d.rect(x, top, 6. * ux, 3. * uy, 0., ink);
            }
        }
    }
    if let Some((p, q)) = roll.line() {
        let at = |(tick, v): (f64, i32)| {
            let v = v.clamp(1, 127) as u8;
            (f.x(tick), base - level(&a, v))
        };
        let (p, q) = (at(p), at(q));
        d.line(p.0, p.1, q.0, q.1, 1.5, HOT);
    }
    d.restore();
}

/// Note cursor and selection rectangle.
fn overlay(d: &mut Draw<'_>, roll: &Roll, f: &Frame) {
    let a = f.area;
    let (ux, uy) = d.unit();
    d.clip(a.x, a.y, a.w, a.h);
    let (tick, key) = roll.cursor;
    let (l, r) = (
        d.px(f.x(tick as f64)),
        d.px(f.x((tick + roll.grid).min(roll.ticks()) as f64)),
    );
    let (t, b) = (d.py(f.y(key as i32)), d.py(f.y(key as i32) + f.row));
    // Corner brackets, so the cursor is never mistaken for a selected note.
    let (cw, ch) = (((r - l) / 3.).clamp(2., 6.), ((b - t) / 3.).clamp(2., 5.));
    for (x, dx) in [(l, 0.), (r - cw, cw - 2. * ux)] {
        for (y, dy) in [(t, 0.), (b - ch, ch - 2. * uy)] {
            d.rect(x, y + dy, cw, 2. * uy, 0., HOT);
            d.rect(x + dx, y, 2. * ux, ch, 0., HOT);
        }
    }
    if let Some(((p, q), (low, high))) = roll.band() {
        let (l, r) = (d.px(f.x(p)), d.px(f.x(q)));
        let (t, b) = (d.py(f.y(high)), d.py(f.y(low) + f.row));
        for (x, y, w, h) in [
            (l, t, r - l, uy),
            (l, b - uy, r - l, uy),
            (l, t, ux, b - t),
            (r - ux, t, ux, b - t),
        ] {
            d.rect(x, y, w, h, 0., TEXT);
        }
    }
    d.restore();
}
pub(super) fn playhead(d: &mut Draw<'_>, roll: &Roll, f: &Frame, a: Area, playing: bool) {
    let Some(x) = roll.playhead.map(|p| f.x(p)) else {
        return;
    };
    if x < a.x || x >= a.x + a.w {
        return;
    }
    let (x, ux) = (d.px(x), d.unit().0);
    // The dark edge stops at the note that starts here.
    d.rect((x - ux).max(a.x), a.y, ux, a.h, 0., INK);
    d.rect(
        x,
        a.y,
        ux,
        a.h,
        0.,
        mix(WELL, HOT, if playing { 1. } else { 0.65 }),
    );
}

fn keyboard(d: &mut Draw<'_>, v: &View<'_>, f: &Frame, c: u32, drums: bool, root: Option<u8>) {
    let a = f.area;
    let uy = d.unit().1;
    let w = GUTTER - 2.;
    d.clip(12., a.y, w, a.h);
    let hits = v.roll.lane_sounding().is_some();
    let sounding = v.roll.sounding().filter(|_| !hits).map(i32::from);
    let pointed = v.roll.point.map(|p| p.1 as i32);
    let tonal = v.roll.key_in_view().filter(|_| !drums);
    for key in f.lines().filter(|k| *k < 128) {
        let y = f.y(key);
        let top = d.py(y);
        let h = (d.py(y + f.row) - top - if f.row >= 8. { uy } else { 0. }).max(uy);
        let sharp = NAMES[key as usize % 12].contains('#');
        let lit = sounding == Some(key);
        let mut face = match (root == Some(key as u8), drums, sharp) {
            (true, ..) => c,
            (_, true, _) => DRUM_KEY,
            (_, _, true) => BLACK_KEY,
            _ => WHITE_KEY,
        };
        if v.roll.tools.shade && tonal.is_some_and(|k| k.is_root(key)) {
            face = mix(face, HOT, 0.75);
        }
        if lit {
            face = mix(c, LIFT, 0.35);
        } else if pointed == Some(key) {
            face = mix(face, c, 0.45);
        }
        if sharp && !drums {
            // A black key is short, with the white keys' joint behind its tip.
            d.rect(12., top, w, h, 0., WHITE_KEY_LOW);
            d.rect(12. + w * 0.62, top + h / 2., w * 0.38, uy, 0., KEY_JOINT);
            d.rect(12., top, w * 0.62, h, 0., face);
        } else {
            d.rect(12., top, w, h, 0., face);
        }
        // Small rows only name each C.
        if f.row < 10. && (key % 12 != 0 || drums) {
            continue;
        }
        let mid = y + f.row / 2.;
        if !d.whole(mid, 9.) {
            continue;
        }
        let track = current(v).map(|x| x.1);
        let named = match drums {
            true => track.and_then(|t| hit_name(t, key as u8)),
            false => track.and_then(|t| crate::studio::guests::key_called(t, key as u8)),
        };
        let label = named.map_or_else(|| note_name(key as u8, tonal), String::from);
        if sharp && !drums {
            d.text(15., mid, 9., &label, ink_on(face));
        } else {
            let spare = if f.drums { 18. } else { 6. };
            // The names in a kit are told apart by their first words, which
            // would be all that is left of them.
            let short = drums.then(|| brief(d, &label, w - spare));
            let (short, size) = short.filter(|s| !s.0.is_empty()).unwrap_or_default();
            let own = track.is_some_and(|t| drums && of_a_sound(t, key as u8));
            let (label, size) = match (short.is_empty(), own) {
                (false, _) => (short, size),
                (_, true) => (note_name(key as u8, tonal), 9.),
                _ => (fit(d, &label, 9., w - spare), 9.),
            };
            d.right(12. + w - spare + 3., mid, size, &label, ink_on(face));
        }
    }
    layers::names(d, v, f, (12., w));
    let area = Area { x: 12., w, ..a };
    put(d, Part::Keys, area);
    if f.drums {
        for key in f.lines() {
            notetools::row_mute(d, v, f, key as u8, 12. + w);
        }
    }
    d.restore();
}

/// Whether the name of a row is that of the sound on its pad, which nobody has
/// given it.
fn of_a_sound(t: &Track, key: u8) -> bool {
    let patch = t.lane.sequence.as_ref().and_then(|s| s.patch.as_ref());
    let pad = patch.and_then(|p| Some((p, p.pad_of(key)?)));
    pad.is_some_and(|(p, i)| p.pads.get(i).is_none_or(|p| p.name.is_empty()))
}
/// The name of a sound beside its row: whole, or with the first letters of all
/// words but the last. Empty if there is no room for that either.
fn brief(d: &Draw<'_>, name: &str, room: f32) -> (String, f32) {
    let mut words: Vec<&str> = name.split(' ').collect();
    let last = words.pop().unwrap_or_default();
    let mut short = String::new();
    for w in words {
        let all = w.chars().count() < 3;
        short.extend(w.chars().take(if all { 2 } else { 1 }));
        short.push(' ');
    }
    short += last;
    for text in [name, &short] {
        for size in [9., 8.5, 8., 7.5] {
            if d.measure(own(text), size) <= room {
                return (text.into(), size);
            }
        }
    }
    (String::new(), 9.)
}

fn heading(d: &mut Draw<'_>, v: &View<'_>, f: &Frame, a: Area, c: u32) {
    let roll = v.roll;
    let (ux, uy) = d.unit();
    d.text(14., a.y + a.h / 2., 10., "Bar", MID);
    d.clip(a.x, a.y, a.w, a.h);
    let hot = heat(v, Action::Roll(Part::Ruler));
    d.rect(a.x, a.y, a.w, a.h, 0., mix(PANEL, LIFT, hot * 0.06));
    let per = a.w as f64 / f.span;
    // Number bars, thinned when they crowd, and beats when there is room.
    let (bar, beat) = roll.meters.sizes(f.start.max(0.) as u32);
    let mut step = if beat as f64 * per >= 42. { beat } else { bar };
    while step as f64 * per < 30. {
        step *= 2;
    }
    let last = (f.start + f.span).min(roll.ticks() as f64 - 1.);
    roll.meters.lines(step, f.start, last, |tick| {
        let x = d.px(f.x(tick as f64));
        let bar = roll.meters.is_bar(tick);
        d.rect(x, a.y, ux, a.h - 5., 0., line_ink(roll, tick));
        let label = if bar {
            roll.meters.count(tick).0.to_string()
        } else {
            let (bar, beat, _) = roll.meters.count(tick);
            format!("{bar}.{beat}")
        };
        let ink = if bar { TEXT } else { DIM };
        d.text(x + 4., a.y + 8., 10., &label, ink);
    });
    // The part of its content the clip plays, with solid ends, or all clips.
    let one = roll.window.into_iter().filter(|_| roll.parts.is_empty());
    for (p, q) in one.chain(roll.parts.iter().copied()) {
        let (l, r) = (d.px(f.x(p)), d.px(f.x(q)));
        let y = d.py(a.y + a.h) - 3. * uy;
        d.rect(l, y, r - l, 3. * uy, 0., mix(PANEL, c, 0.75));
        for x in [l, r - 3. * ux] {
            d.rect(x, y - 4. * uy, 3. * ux, 7. * uy, 0., mix(c, LIFT, 0.3));
        }
    }
    if let Some((p, q)) = roll.turn {
        // What repeats, as a bracket at the top.
        let (l, r) = (d.px(f.x(p)), d.px(f.x(q)));
        let ink = mix(c, LIFT, 0.4);
        d.rect(l, a.y, r - l, 2. * uy, 0., ink);
        for x in [l, r - 2. * ux] {
            d.rect(x, a.y, 2. * ux, 6. * uy, 0., ink);
        }
    }
    let zero = f.x(0.);
    d.rect(a.x, a.y, zero - a.x, a.h, 0., INK);
    let end = f.x(roll.ticks() as f64);
    d.rect(end, a.y, a.x + a.w - end, a.h, 0., INK);
    d.rect(end, a.y, 2. * ux, a.h, 0., MID);
    let x = d.px(f.x(roll.cursor.0 as f64));
    d.poly(
        &[
            (x, a.y + a.h - 9.),
            (x + 6., a.y + a.h - 9.),
            (x, a.y + a.h - 3.),
        ],
        HOT,
    );
    if let Some(x) = roll.playhead.map(|p| d.px(f.x(p))) {
        let m = x + ux / 2.;
        let y = a.y + a.h;
        d.poly(&[(m - 5., y - 8.), (m + 5., y - 8.), (m, y - 1.)], TEXT);
    }
    d.restore();
}
/// Scroll bar. `share` is the visible part, from 0 to 1.
fn thumb(d: &mut Draw<'_>, v: &View<'_>, part: Part, a: Area, share: (f32, f32)) {
    let hot = heat(v, Action::Roll(part));
    d.rect(a.x, a.y, a.w, a.h, 0., BASE);
    let ink = mix(EDGE, TEXT, 0.12 + hot * 0.5);
    let (p, q) = share;
    if part == Part::TimeBar {
        let w = ((q - p) * a.w).max(16.).min(a.w);
        let x = (a.x + p * a.w).min(a.x + a.w - w);
        d.rect(x, a.y + 2., w, a.h - 4., 2., ink);
    } else {
        let h = ((q - p) * a.h).max(16.).min(a.h);
        let y = (a.y + p * a.h).min(a.y + a.h - h);
        d.rect(a.x + 2., y, a.w - 4., h, 2., ink);
    }
    put(d, part, a);
}

/// Selection details and the main controls.
fn pane(
    d: &mut Draw<'_>,
    v: &View<'_>,
    t: &Track,
    kind: Instrument,
    root: Option<u8>,
    (x, y, w, h): (f32, f32, f32, f32),
) {
    let roll = v.roll;
    let bars = roll.ticks() / BAR;
    let sheet = v.studio.sheet_title();
    // Steps to the clips beside this one, and to all of them.
    let mut at = x + w;
    let all = sheet == Title::All;
    for (id, label, on, bw) in [
        ("notes.all-clips", "All", all, room::or(26., 34.).max((d.measure("All", 10.) + 6.).ceil())),
        ("notes.next-clip", ">", false, room::or(18., 34.)),
        ("notes.previous-clip", "<", false, room::or(18., 34.)),
    ] {
        at -= bw;
        let a = Action::Command(commands::index(id) as u16);
        key(d, at, y + 3., bw - 2., 18., on, LIT, heat(v, a));
        let ink = if on { HOT } else { TEXT };
        d.center(at + bw / 2. - 1., y + 12., 10., label, ink);
        d.hit(a, at, y + 3., bw - 2., 18.);
    }
    at -= again::keys(d, v, at, y + 3., 18.);
    let (title, linked) = match &sheet {
        Title::All => (say("All clips").to_string(), false),
        Title::Layers(n) => (told!("{n} clips", n), false),
        Title::New => (say("No clip").to_string(), false),
        Title::Clip(name, linked) => match name.is_empty() {
            true => (say("Clip").to_string(), *linked),
            false => (name.clone(), *linked),
        },
    };
    let mut from = x;
    if linked {
        from += clips::link(d, x, y + 12., 11., TEXT, PANEL);
    }
    let title = fit(d, &title, 12., at - from - 6.);
    d.bold(from, y + 12., 12., &title, TEXT);
    let long = if roll.meters != Default::default() {
        // Its length is in whole notes, whatever its bars are.
        told!("{ticks} quarters", ticks = roll.ticks() / PPQ)
    } else if bars == 1 {
        say("1 bar").into()
    } else {
        told!("{bars} bars", bars)
    };

    let mut lines: Vec<(&str, String)> = vec![("Content", long)];
    let count = roll.count();
    let total = roll.notes().len();
    lines.push(("Selected", told!("{count} of {total}", count, total)));
    if let Some(i) = roll.first() {
        let n = roll.shown(i);
        lines.push(("Key", notetools::named(roll, &n)));
        if let Some(chord) = roll.chord_name(v.playing).filter(|_| count > 1) {
            lines.push(("Chord", chord));
        }
        if !n.ops.is_default() {
            lines.push(("Plays", n.ops.summary()));
        }
        lines.push(("Start", roll.meters.place(n.tick)));
        lines.push(("Length", length(n.len)));
        let (mut low, mut high) = (127, 0);
        for k in (0..total).filter(|k| roll.picked(*k)) {
            let v = roll.shown(k).velocity;
            (low, high) = (low.min(v), high.max(v));
        }
        let loud = if low == high {
            low.to_string()
        } else {
            told!("{low} to {high}", low, high)
        };
        lines.push(("Velocity", loud));
    } else {
        let (tick, key) = roll.cursor;
        let name = roll.row_name(key, tick);
        lines.push(("Cursor", told!("{name} {place}", name, place = roll.meters.place(tick))));
        if let Some(chord) = roll.chord_name(v.playing) {
            lines.push(("Chord", chord));
        }
        if let Some(k) = roll.tools.here {
            lines.push((crate::lang::twice::arm::TONALITY, k.told()));
        }
        lines.push((
            "Plays",
            match kind {
                _ if t.lane.mute_keys() => say("No instrument").into(),
                _ if collected(t).is_some() => collected(t).unwrap_or_default(),
                Instrument::Synth | Instrument::Patch => told!("{voice} synth", voice = lang::choice(&t.lane.voice)),
                Instrument::Drums => say("Drum kit").into(),
                Instrument::Sampler => say("Sampler").into(),
            },
        ));
        if let Some(root) = root {
            lines.push(("Root key", key_name(root)));
        }
        lines.push(("Swing", told!("{swing} %", swing = t.lane.swing)));
        if let Some(g) = &roll.groove {
            // Where it stands at the playhead, if it moves.
            let (_, share) = g.pair(roll.playhead.unwrap_or(0.).max(0.));
            lines.push(("Groove", told!("{share:.0} %", share = share * 100.)));
        }
        if let Some(s) = t.lane.sequence.as_ref().filter(|s| s.fx.active()) {
            let on = s.fx.0.iter().filter(|d| d.on);
            let names: Vec<_> = on.map(|d| d.title()).collect();
            lines.push(("Effects", names.iter().map(|n| n.text()).collect::<Vec<_>>().join(", ")));
        }
    }
    // Controls always stay. A short panel drops the last details.
    let (kh, gap) = if h < 240. { (18., 3.) } else { (22., 4.) };
    let foot = y + h - 6. - 5. * kh - 4. * gap;
    let step = 17.;
    let mut ry = y + 22. + step / 2.;
    if let Title::Layers(_) = sheet {
        layers::list(d, v, (x, y + 24., w), foot - 3.);
        lines.clear();
    }
    for (label, value) in &lines {
        if ry + step / 2. > foot - 3. {
            break;
        }
        let value = fit(d, value, 11., w - d.measure(label, 11.) - 8.);
        d.text(x, ry, 11., label, MID);
        d.right(x + w, ry, 11., &value, TEXT);
        d.rect(x, ry + step / 2., w, 1., 0., RULE);
        ry += step;
    }
    let half = (w - gap) / 2.;
    let right = x + half + gap;
    use lang::Name::{Own, Word};
    let mut control = |k: Key, x: f32, row: f32, label: lang::Name<'_>, on: bool| {
        let (a, y) = (Action::Roll(Part::Do(k)), foot + row * (kh + gap));
        key(d, x, y, half, kh, on, LIT, heat(v, a));
        let label = fit(d, label, 11., half - 8.);
        let ink = if on { HOT } else { TEXT };
        d.center(x + half / 2., y + kh / 2., 11., &label, ink);
        d.hit(a, x, y, half, kh);
    };
    // With another tool in hand, which the button below names, this one goes
    // back to what it says.
    let plain = roll.tools.tool == Pick::Plain;
    let tool = match (plain, roll.select) {
        (true, true) => "Tool Select",
        (true, false) => "Tool Draw",
        (false, true) => "To select",
        (false, false) => "To draw",
    };
    control(Key::Tool, x, 0., Word(tool), plain && roll.select);
    let step = crate::session::ranges::Step::Beats(roll.grid as f64 / PPQ as f64);
    let grid = match roll.grid {
        BAR => say("Bar").into(),
        _ => crate::studio::tools::grid::step_name(step),
    };
    let label = told!("{grid} {what}", grid, what = if roll.snap { "snap" } else { "free" });
    control(Key::Grid(1), right, 0., Own(&label), false);
    control(Key::Quantize(true, false), x, 1., Word("Quantize"), false);
    let label = if roll.audition {
        "Preview on"
    } else {
        "Preview off"
    };
    control(Key::Audition, right, 1., Word(label), roll.audition);
    let marked = roll
        .first()
        .is_some_and(|i| !roll.shown(i).ops.is_default());
    control(Key::Operators, x, 2., Word("Operators"), marked);
    let effects = t.lane.sequence.as_ref().is_some_and(|s| s.fx.active());
    control(Key::Effects, right, 2., Word("Effects"), effects);
    let help = Action::Roll(Part::Do(Key::Help));
    let label = told!("Keys  {key_of}", key_of = key_of(v, help));
    control(Key::Help, x, 3., Own(label.trim_end()), false);
    // The page of note tools, across both columns.
    let tools = Action::Roll(Part::Do(Key::Desk(Act::Open, 1)));
    let on = notetools::state(roll);
    let ty = foot + 4. * (kh + gap);
    let lit = mix(TINT, RED, 0.17);
    key(d, x, ty, w, kh, on.is_some(), lit, heat(v, tools));
    let label = told!("{name}  {key_of}", name = on.unwrap_or("Note tools"), key_of = key_of(v, tools));
    let label = fit(d, own(label.trim_end()), 11., w - 8.);
    let ink = if on.is_some() { HOT } else { TEXT };
    d.center(x + w / 2., ty + kh / 2., 11., &label, ink);
    d.hit(tools, x, ty, w, kh);
    let (a, y) = (Action::Tab(Tab::Tools(MIDI)), foot + 3. * (kh + gap));
    key(d, right, y, half, kh, false, 0, heat(v, a));
    let label = told!("MIDI  {key_of}", key_of = key_of(v, a));
    let label = fit(d, own(label.trim_end()), 11., half - 8.);
    d.center(right + half / 2., y + kh / 2., 11., &label, TEXT);
    d.hit(a, right, y, half, kh);
}

fn help(d: &mut Draw<'_>, v: &View<'_>, w: f32, y: f32, h: f32) {
    let close = (
        Action::Roll(Part::Do(Key::Help)),
        ["notes.help", "notes.clear"],
    );
    key_list(d, v, "Keys for notes", &KEYS, close, (0., w, y, h));
}
/// Actions that share a line of a key list, and what the line says. Drags are
/// not actions, so a line without any stands as it is.
pub(super) type Line = (&'static [&'static str], &'static str);
/// A list of keys in place of a panel. A click anywhere closes it, and so do
/// the two actions that come with it.
pub(super) fn key_list(
    d: &mut Draw<'_>,
    v: &View<'_>,
    title: impl Show,
    all: &[Line],
    (close, ids): (Action, [&str; 2]),
    (x, w, y, h): (f32, f32, f32, f32),
) {
    d.bezel(x + 12., y + 6., w - 24., h - 12., 5., EDGE, PANEL);
    d.bold(x + 24., y + 18., 11., title, TEXT);
    let map = &v.desk.map;
    let leave = match map.labels(&ids) {
        k if k.is_empty() => say("Click to close").into(),
        k => told!("{replace} closes this list", replace = k.replace(", ", " or ")),
    };
    d.right(x + w - 24., y + 18., 11., &leave, MID);
    let keys: Vec<_> = all.iter().map(|(ids, _)| map.labels(ids)).collect();
    let room = w - 48.;
    // So many columns: how many lines each has, how high those are, how large
    // the text, and what the keys and what the words of each need, with a gap
    // after both. A line without keys has all of its column.
    let plan = |columns: usize| {
        let count = all.len().div_ceil(columns);
        let row = ((h - 40.) / count as f32).min(22.);
        let size = if row >= 14. { 11. } else { 10. };
        let wide = |t: &str| d.measure(own(t), size) + 10.;
        let columns = keys.chunks(count).zip(all.chunks(count));
        let needs = columns.map(|(keys, rows)| {
            let lead = keys.iter().map(|k| wide(k)).fold(70., f32::max);
            let need = |(ids, label): &Line| match ids.is_empty() {
                true => wide(say(label)) - lead,
                false => wide(say(label)),
            };
            (lead, rows.iter().map(need).fold(0., f32::max))
        });
        (count, row, size, needs.collect::<Vec<(f32, f32)>>())
    };
    let sum = |needs: &[(f32, f32)]| needs.iter().map(|(a, b)| a + b).sum::<f32>();
    // As many as there is room for, unless the lines get too low.
    let most = if w >= 1150. { 4 } else { 3 };
    let fewer = (1..=most).rev().map(plan);
    let best = fewer.take_while(|p| p.1 >= 12.).find(|p| sum(&p.3) <= room);
    let (count, row, size, needs) = best.unwrap_or_else(|| plan(most));
    let columns = needs.len() as f32;
    let even = room / columns;
    // Columns are as wide as each other if everything fits into them, and else
    // as wide as they need to be.
    let spare = match needs.iter().all(|(a, b)| a + b <= even) {
        true => None,
        false => Some((room - sum(&needs)) / columns),
    };
    let mut left = x + 24.;
    for ((keys, rows), (lead, words)) in keys.chunks(count).zip(all.chunks(count)).zip(needs) {
        // Keys that somebody chose can be longer than there is room for.
        let cw = spare.map_or(even, |s| match s >= 0. {
            true => lead + words + s,
            false => even,
        });
        let lead = lead.min((cw - words).max(cw * 0.55));
        let x = left;
        for (n, (keys, (ids, label))) in keys.iter().zip(rows).enumerate() {
            let cy = y + 30. + (n as f32 + 0.5) * row;
            if ids.is_empty() {
                let label = fit(d, label, size, cw - 10.);
                d.text(x, cy, size, &label, MID);
                continue;
            }
            let (keys, ink) = match keys.as_str() {
                "" => (say("No key").into(), FAINT),
                k => (fit(d, own(k), size, lead - 8.), TEXT),
            };
            d.text(x, cy, size, &keys, ink);
            let label = fit(d, label, size, cw - lead - 8.);
            d.text(x + lead, cy, size, &label, MID);
        }
        left += cw;
    }
    d.hit(close, x + 12., y + 6., w - 24., h - 12.);
}

/// Status line text for the part under the pointer or in use.
pub(super) fn describe(v: &View<'_>, part: Part) -> String {
    let roll = v.roll;
    let name = |key: u8, tick: u32| match current(v).and_then(|(_, t)| hit_name(t, key)) {
        _ if key >= LANES => roll.row_name(key, tick),
        Some(n) => told!("{note_name} {n}", note_name = note_name(key, roll.key_at(tick)), n),
        None => note_name(key, roll.key_at(tick)),
    };
    let tell = |n: Note| {
        let ops = match n.ops.summary() {
            s if s.is_empty() => s,
            s => told!(", {s}", s),
        };
        told!(
            "{what} at {place}, length {length}, velocity {velocity}{ops}",
            what = name(n.key, n.tick),
            place = roll.meters.place(n.tick),
            length = length(n.len),
            velocity = n.velocity,
            ops
        )
    };
    match part {
        Part::Grid if roll.pen_in_hand() => {
            let says = roll.feel_says().filter(|_| roll.feel.holding());
            says.unwrap_or_else(|| notetools::hand(roll).into())
        }
        Part::Grid | Part::Keyboard | Part::Velocity | Part::Release if roll.holding() => {
            match roll.focus() {
                Some(n) => tell(n),
                None => told!("{plural} selected", plural = plural(roll.count())),
            }
        }
        Part::Grid => match (roll.focus(), roll.point) {
            (Some(n), _) => told!("{tell}: drag, or right-click to delete", tell = tell(n)),
            // The line above the notes says what another tool does.
            (_, Some((tick, key))) if roll.tools.tool != Pick::Plain && !roll.mods.ctrl => {
                told!("{note} at {place}", note = name(key, tick), place = roll.meters.place(tick))
            }
            (_, Some((tick, key))) => {
                let verb = if roll.select { "select" } else { "draw" };
                told!(
                    "{what} at {place}: drag to {verb}",
                    what = name(key, tick),
                    place = roll.meters.place(tick),
                    verb
                )
            }
            _ => String::new(),
        },
        Part::Velocity if roll.count() > 1 => {
            told!("Drag for the {n} selected notes, or Esc for all", n = roll.count())
        }
        Part::Velocity => say("Drag a bar, or drag across bars for a ramp").into(),
        Part::Release => say("How fast keys come up. Drag a bar, or drag across bars").into(),
        Part::Panel => say("Note tools").into(),
        Part::Tools(_) => say("Show this page of tools").into(),
        Part::RowMute(key) => told!("Mute {what}, or bring it back", what = name(key, 0)),
        Part::Feel => match roll.feel_says().filter(|_| roll.holding()) {
            Some(says) => says,
            None => {
                say("Draw a curve, drag points, Ctrl+drag to choose several, right-click removes").into()
            }
        },
        Part::Keys => match roll.point {
            Some((tick, key)) => told!("Hear {what}", what = name(key, tick)),
            None => say("Hear this key").into(),
        },
        Part::Ruler if roll.layered() => say("Selected clips. Each note stays in its own").into(),
        Part::Ruler if !roll.parts.is_empty() => {
            say("All clips of the track. Edits go to the clip under each note").into()
        }
        Part::Ruler if roll.turn.is_some() => {
            say("The bracket repeats. Click or drag to move the playhead").into()
        }
        Part::Ruler => say("Click or drag to move the playhead").into(),
        Part::TimeBar => say("Drag to scroll through time").into(),
        Part::PitchBar => say("Drag to scroll through keys").into(),
        Part::Keyboard => String::new(),
        Part::Do(k) => lang::say(match k {
            Key::Tool => "Switch between drawing and selecting",
            Key::Grid(_) => "Finer grid, right-click for coarser",
            Key::Quantize(..) => "Move selected starts to the grid, or all of them",
            Key::Audition => "Hear the track's instrument while editing notes",
            Key::Help => "Show or hide the key list",
            Key::Operators => "Chance, repeats and conditions of the selected notes",
            Key::Effects => "Arpeggiator, chords, echo and other note effects",
            Key::Feel(_) => "Next expression lane, right-click for the one before",
            Key::Desk(act, way) => return notetools::describe(roll, act, way),
            _ => "Use this control",
        })
        .into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_key_list_names_real_actions_and_leaves_none_out() {
        let map = crate::studio::keymap::Keymap::default();
        for (ids, label) in KEYS.iter().filter(|k| !k.0.is_empty()) {
            assert!(ids.iter().all(|id| !map.label(id).is_empty()), "{label}");
        }
        for c in &commands::registry().list {
            let here = c.context == commands::Context::Notes;
            let shown = KEYS.iter().any(|k| k.0.contains(&c.id.as_ref()));
            // Octave steps of an area and the list itself go without a line.
            let minor = c.id.starts_with("notes.extend-octave") || c.id == "notes.help";
            // It is a list of keys. The palette has the others.
            let keyless = map.label(&c.id).is_empty();
            assert!(!here || shown || minor || keyless, "{}", c.id);
        }
    }
}

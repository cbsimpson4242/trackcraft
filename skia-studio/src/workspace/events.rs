// SPDX-License-Identifier: GPL-3.0-or-later
//! Drawing of the events inside a clip of audio: the editor on the Notes tab,
//! and the strip in tall clips of the arrangement. The model is in
//! `studio/events.rs`. Its `Stage` says where things are, here and for the hand.
use super::*;
use crate::{
    audio::automation::{self, Point},
    session::{
        elastic::Warp,
        takes::Place,
    },
    studio::{
        clip::{decibels, pan_name, Slices},
        events::{
            inside, on_slices, points, rate_name, Act, Dial, Events, Key, Lane, Part, Scene, Side, Stage,
            Zone, GRIP,
        },
        roll::Area,
    },
};

#[path = "events/signs.rs"]
mod signs;

const HEADING: f32 = 18.;
const MARKS: f32 = 14.;
const THUMB: f32 = 9.;
const PANE: f32 = 372.;
/// A clip this tall below its title shows its events for the hand.
const TALL: f32 = 34.;
/// Most stretches that a strip draws one by one.
const MOST: usize = 4_000;

/// Key list, shown over the events. Keys come from the registry.
const KEYS: [roll::Line; 76] = [
    (&["events.left", "events.right"], "Cursor by the grid"),
    (&["events.start", "events.end"], "Cursor to start or end"),
    (&["events.locate"], "Playhead to the cursor"),
    (&["events.next", "events.previous"], "Next event or point"),
    (&["events.extend-next", "events.extend-previous"], "Choose one more"),
    (
        &["events.all", "events.same-name", "events.same-color"],
        "Choose all, same name or color",
    ),
    (&["events.next-onset", "events.previous-onset"], "Next onset"),
    (&["events.lane-next", "events.lane-previous"], "Events, curves or onsets"),
    (&["events.later", "events.earlier"], "Move by the grid"),
    (&["events.later-fine", "events.earlier-fine"], "Move by 1 ms"),
    (&["events.end-later", "events.end-earlier"], "Trim the end"),
    (&["events.start-later", "events.start-earlier"], "Trim the start"),
    (&["events.slide-later", "events.slide-earlier"], "Slide the audio inside"),
    (&["events.split"], "Split at the cursor"),
    (&["events.slice", "events.slice-grid"], "Slice at onsets or grid"),
    (&["events.slice-markers"], "Slice at warp markers"),
    (&["events.join"], "Join"),
    (&["events.print"], "Print as one event"),
    (&["events.duplicate"], "Duplicate"),
    (&["events.delete", "events.delete-close"], "Delete, or close the gap"),
    (&["events.copy", "events.cut"], "Copy or cut"),
    (&["events.paste"], "Paste at the cursor"),
    (&["events.mute"], "Mute"),
    (&["events.reverse"], "Reverse"),
    (&["events.swap"], "Swap two events"),
    (&["events.shuffle"], "Shuffle"),
    (&["events.order-earlier", "events.order-later"], "Earlier or later in order"),
    (&["events.even"], "Make all one length"),
    (&["events.quantize"], "Quantize starts"),
    (&["events.strength-down", "events.strength-up"], "Quantize strength"),
    (&["events.stretch-longer", "events.stretch-shorter"], "Stretch the end"),
    (&["events.stretch-start-later", "events.stretch-start-earlier"], "Stretch the start"),
    (&["events.cross"], "Crossfade"),
    (&["events.cross-shorter", "events.cross-longer"], "Length of crossfades"),
    (&["events.cross-shape"], "Shape of crossfades"),
    (&["events.cross-auto"], "Crossfade on every split"),
    (&["events.fade-in-longer", "events.fade-in-shorter"], "Fade in"),
    (&["events.fade-out-longer", "events.fade-out-shorter"], "Fade out"),
    (&["events.fade-in-shape", "events.fade-out-shape"], "Shape of the fades"),
    (&["events.gain-up", "events.gain-down"], "Gain by 1 dB"),
    (&["events.gain-up-fine", "events.gain-down-fine"], "Gain by 0.1 dB"),
    (&["events.normalize", "events.normalize-loudness"], "Normalize peak or loudness"),
    (&["events.pitch-up", "events.pitch-down"], "Pitch by a semitone"),
    (&["events.pitch-up-fine", "events.pitch-down-fine"], "Pitch by 10 cents"),
    (&["events.formant-up", "events.formant-down"], "Formants by a semitone"),
    (&["events.pan-left", "events.pan-right"], "Pan"),
    (&["events.mode-next", "events.mode-previous"], "Stretch mode"),
    (&["events.option"], "Formants or gap filling"),
    (&["events.onsets-more", "events.onsets-fewer"], "More or fewer onsets"),
    (&["events.add", "events.bend"], "Add a point, bend behind it"),
    (&["events.point-up", "events.point-down"], "Raise or lower a point"),
    (&["events.point-up-fine", "events.point-down-fine"], "By a small step"),
    (&["events.panel"], "Values, operators or curves"),
    (&["events.curves"], "Curves for settings of the track"),
    (&["events.chance-up", "events.chance-down"], "Chance"),
    (&["events.when-next", "events.when-previous"], "Condition"),
    (&["events.passes-more", "events.passes-fewer"], "Passes in the pattern"),
    (&["events.pass", "events.pass-switch"], "Mark a pass, switch it"),
    (&["events.repeats-more", "events.repeats-fewer"], "Repeats"),
    (&["events.rate-up", "events.rate-down"], "Repeat at a rate"),
    (&["events.timing-up", "events.timing-down"], "Repeats speed up"),
    (&["events.louder", "events.softer"], "Repeats grow louder"),
    (&["events.plain"], "Remove operators"),
    (&["events.seed"], "New seed"),
    (&["events.write-out", "events.write-stretch"], "Write out all, or marked time"),
    (&["events.slice-operators"], "Operators for slices"),
    (&["events.fills"], "When fills play"),
    (&["events.name", "events.color"], "Name or colour"),
    (&["events.reset"], "Undo stretch or curve"),
    (&["events.loop", "events.bounce"], "Loop, or bounce to one file"),
    (&["events.kit", "events.sampler"], "Drum kit or sampler of events"),
    (&["events.grid-coarser", "events.grid-finer"], "Grid"),
    (&["events.zoom-in", "events.zoom-out", "events.whole"], "Zoom, show all"),
    (&["events.page"], "Back to the clip page"),
    (&["events.clear"], "Cancel, or choose nothing"),
    (&[], "Here these come before the keys of the song"),
];

fn put(d: &mut Draw<'_>, part: Part, a: Area) {
    d.hit(Action::Event(part), a.x, a.y, a.w, a.h);
}
fn heat_of(v: &View<'_>, part: Part) -> f32 {
    heat(v, Action::Event(part))
}

pub(super) fn draw(d: &mut Draw<'_>, v: &View<'_>, w: f32, y: f32, h: f32) {
    let own = v.studio.event_desk();
    if own.help {
        let close = (
            Action::Event(Part::Do(Key::Help)),
            ["events.help", "events.clear"],
        );
        return roll::key_list(d, v, "Keys for events", &KEYS, close, (0., w, y, h));
    }
    let Ok(s) = v.studio.events_scene() else {
        let body = "Click a clip of sound to edit its events here.";
        return empty(d, w, y, h, "No clip selected", body);
    };
    let t = &v.session.tracks[s.track];
    let hue = clip_hue(v, s.track, &s.c);
    let x = 12.;
    let pane_w = stretch::width(v, PANE, h - signs::PAGES);
    let gw = w - x - pane_w - 26.;
    let (top, foot) = (y + 3., y + h - 6. - THUMB);
    let ruler = Area {
        x,
        y: top,
        w: gw,
        h: HEADING,
    };
    let marks = Area {
        y: top + HEADING,
        h: MARKS,
        ..ruler
    };
    let area = Area {
        y: marks.y + MARKS,
        h: (foot - 3. - marks.y - MARKS).max(20.),
        ..ruler
    };
    d.rect(x - 1., top - 1., gw + 2., foot + THUMB - top + 2., 0., INK);
    let stage = Stage {
        area,
        start: s.c.offset as f64 + v.wave.start,
        span: v.wave.span.max(256.),
    };
    let axis = Axis {
        x,
        w: gw,
        start: s.zero() as f64 + stage.start,
        span: stage.span,
    };
    let sections = v.session.sections();
    audio::heading(d, v, &axis, &sections, ruler, Action::Event(Part::Ruler));
    again::keys(d, v, ruler.x + ruler.w - 2., ruler.y, ruler.h);
    back(d, &stage, &s, &axis, &sections, hue);
    d.clip(area.x, area.y, area.w, area.h);
    boxes(d, own, &stage, &s, hue);
    waves(d, v, &stage, &s, t, hue);
    signs::attacks(d, v, &stage, &s, &sections);
    tops(d, own, &stage, &s, hue);
    let carried = own.panel == Side::Curves;
    if own.lane.curved() && !carried {
        curves(d, v, own, &stage, &s, hue);
    }
    outside(d, &stage, &s);
    if own.lane.curved() && !carried {
        scale(d, own.lane, &stage);
    }
    ghost(d, own, &stage);
    d.restore();
    onsets(d, v, own, &stage, &s, marks);
    let spot = (area.x, area.y, area.w, area.h);
    if let Some((a, b)) = v.arrange.range.filter(|_| v.arrange.on == arrange::On::Time) {
        hands::marked(d, (axis.at(a as f64), axis.at(b as f64)), spot);
    }
    if let Some((all, knife)) = v.studio.events_mark() {
        let all: Vec<f32> = all.into_iter().map(|t| stage.x(t as f64)).collect();
        hands::plan(d, &all, knife, spot);
    }
    d.clip(area.x, area.y, area.w, area.h);
    for e in v.studio.events_gone().iter().filter_map(|k| s.events().get(*k)) {
        let (l, r) = (stage.x(e.start as f64), stage.x(e.end() as f64));
        hands::gone(d, (l, area.y, r - l, area.h));
    }
    d.restore();
    cursors(d, v, &stage, &s, ruler);
    audio::working(d, v, ruler);
    put(d, Part::Ruler, ruler);
    put(d, Part::Marks, marks);
    put(d, Part::Area, area);
    if carried {
        d.clip(area.x, area.y, area.w, area.h);
        super::carried::over(d, v, area);
        d.restore();
        super::carried::focus(d, v, area);
    }
    let bar = Area {
        y: foot,
        h: THUMB,
        ..ruler
    };
    let thumb = v.wave.thumb(s.limits());
    audio::thumb(d, v, thumb, bar, Action::Event(Part::Bar));
    put(d, Part::Bar, bar);
    let side = (w - 14. - pane_w, y, pane_w, h);
    pane(d, v, own, &s, side);
    super::carried::chooser(d, v, w - 10. - pane_w, y, h);
}

/// The ground with the grid, lighter where the clip plays.
fn back(
    d: &mut Draw<'_>,
    g: &Stage,
    s: &Scene,
    axis: &Axis,
    sections: &[Section],
    hue: u32,
) {
    let a = g.area;
    d.clip(a.x, a.y, a.w, a.h);
    d.rect(a.x, a.y, a.w, a.h, 0., VOID);
    let l = g.x(s.c.offset as f64).max(a.x);
    let r = g.x((s.c.offset + s.c.len) as f64).min(a.x + a.w);
    d.rect(l, a.y, r - l, a.h, 0., mix(LANE, hue, 0.03));
    lines(axis, sections, |_, l| {
        let ink = if l.beat % l.bar == 0. {
            GRID_STRONG
        } else if l.beat % 1. == 0. {
            GRID_MIDDLE
        } else {
            GRID_FINE
        };
        d.rect(l.x, a.y, 1., a.h, 0., ink);
    });
    d.restore();
}
/// The colour of an event: its own, or that of its clip.
fn ink_of(e: &Clip, hue: u32) -> u32 {
    let own = e.tag.as_ref().map_or(0, |t| t.color);
    let hue = if own == 0 { hue } else { launcher::swatch(own) };
    if e.silent {
        mix(hue, ASH, 0.8)
    } else {
        hue
    }
}
/// Events between the edges of the view.
fn near<'a>(g: &'a Stage, events: &'a [Clip]) -> impl Iterator<Item = (usize, &'a Clip)> {
    let (a, b) = (g.start, g.start + g.span);
    let seen = move |e: &Clip| (e.start as f64) < b && e.end() as f64 > a;
    events.iter().enumerate().filter(move |e| seen(e.1))
}
/// One box, with a border that says whether it is chosen.
fn frame(d: &mut Draw<'_>, (l, r): (f32, f32), a: Area, face: u32, edge: u32, on: bool) {
    let (ux, uy) = d.unit();
    let (l, r) = (d.px(l), d.px(r).max(d.px(l) + ux));
    let n = if on && r - l > 6. * ux { 2. } else { 1. };
    if r - l <= 2. * ux {
        return d.rect(l, a.y, r - l, a.h, 0., edge);
    }
    d.rect(l, a.y, r - l, a.h, 0., edge);
    d.rect(l + n * ux, a.y + n * uy, r - l - 2. * n * ux, a.h - 2. * n * uy, 0., face);
}
fn boxes(d: &mut Draw<'_>, own: &Events, g: &Stage, s: &Scene, hue: u32) {
    let a = g.area;
    let edges = (a.x - 8., a.x + a.w + 8.);
    for (k, e) in near(g, s.events()) {
        let (l, r) = (g.x(e.start as f64).max(edges.0), g.x(e.end() as f64).min(edges.1));
        let (on, ink) = (own.is_picked(k), ink_of(e, hue));
        let face = mix(VOID, ink, if on { 0.26 } else { 0.15 });
        let edge = if on { TEXT } else { mix(VOID, ink, 0.6) };
        frame(d, (l, r), a, face, edge, on);
    }
}
/// The sound of every event with its own levels, or one outline for all of them
/// where they are too small to tell apart.
fn waves(d: &mut Draw<'_>, v: &View<'_>, g: &Stage, s: &Scene, t: &Track, hue: u32) {
    let a = g.area;
    let uy = d.unit().1;
    let mid = d.py(a.y + a.h / 2.);
    let room = a.h / 2. - 5.;
    // Quiet material stays visible, as in the arrangement.
    let soft = |x: f32| x.abs().min(1.).powf(0.7).copysign(x);
    let n = (a.w * d.sx).round().max(1.) as usize;
    let step = g.span / n as f64;
    if step >= PEAK as f64 / 2. {
        let at = |i: usize| (g.start + i as f64 * step).max(0.) as u64;
        let all: Vec<(f32, f32)> = (0..n)
            .map(|i| {
                let p = s.c.crest(t.media_of(&s.c), (at(i), at(i + 1)));
                (a.x + i as f32 / d.sx, (soft(p) * room).max(uy * 0.5))
            })
            .collect();
        let up = all.iter().map(|p| (p.0, mid - p.1));
        let down = all.iter().rev().map(|p| (p.0, mid + uy + p.1));
        d.poly(&up.chain(down).collect::<Vec<_>>(), mix(hue, LIFT, 0.12));
        return;
    }
    for (_, e) in near(g, s.events()) {
        let from = ((g.x(e.start as f64) - a.x) * d.sx).ceil().max(0.) as usize;
        let to = ((g.x(e.end() as f64) - a.x) * d.sx).floor().max(0.) as usize;
        let to = to.min(n);
        if to < from + 2 {
            continue;
        }
        let zero = e.offset as f64 - e.start as f64;
        let time = |i: usize| g.start + (from + i) as f64 * step + zero;
        let columns = v.wave.columns(t.media_of(&s.c), to - from, time);
        let strips: Vec<(f32, f32, f32)> = columns
            .iter()
            .enumerate()
            .map(|(i, y)| {
                let gain = e.shade(time(i).max(0.) as u64);
                let (low, high) = (y[0].min(y[2]) * gain, y[1].max(y[3]) * gain);
                (a.x + (from + i) as f32 / d.sx, soft(high) * room, soft(low) * room)
            })
            .collect();
        let ink = ink_of(e, hue);
        let ink = if e.silent { FAINT } else { mix(ink, LIFT, 0.12) };
        for (scale, ink) in [(1., ink), (0.45, mix(ink, LIFT, 0.3))] {
            let up = strips.iter().map(|s| (s.0, mid - (s.1 * scale).max(uy * 0.5)));
            let down = strips.iter().rev();
            let down = down.map(|s| (s.0, mid + uy - (s.2 * scale).min(-uy * 0.5)));
            d.poly(&up.chain(down).collect::<Vec<_>>(), ink);
            if e.silent {
                break;
            }
        }
    }
}
/// What an event says about itself in a few words.
fn words(k: usize, e: &Clip) -> String {
    let tag = e.tag.as_ref();
    let mut all = match tag.map_or("", |t| t.name.as_str()) {
        "" => vec![told!("{number}", number = k + 1)],
        name => vec![name.to_string()],
    };
    if let Some(take) = tag.and_then(|t| t.take) {
        all.push(told!("Take {take}", take = take + 1));
    }
    if e.silent {
        all.push(say("muted").into());
    }
    let acts = e.acts();
    if !acts.is_default() {
        all.push(acts.summary());
    }
    if e.level.gain != 1. {
        all.push(decibels(e.level.gain));
    }
    if e.level.pan != 0. {
        all.push(pan_name(e.level.pan));
    }
    if let Some(w) = &e.elastic {
        all.push(say(w.style().mode.name()).into());
        if w.cents() != 0 {
            all.push(told!("{what:+.2} st", what = f64::from(w.cents()) / 100.));
        }
        if w.reversed() {
            all.push(say("reversed").into());
        }
        if w.source_len() != w.len() {
            let speed = w.source_len() as f64 * 100. / w.len().max(1) as f64;
            all.push(told!("{speed:.0}%", speed));
        }
    }
    all.join("  ")
}
/// Fades, the squares that set them, the edge for the gain, and names.
fn tops(d: &mut Draw<'_>, own: &Events, g: &Stage, s: &Scene, hue: u32) {
    let a = g.area;
    let here = Some((s.track, s.place));
    let hover = own.hover.filter(|h| Some((h.0, h.1)) == here).map(|h| h.2);
    for (k, e) in near(g, s.events()) {
        let (l, r) = (g.x(e.start as f64), g.x(e.end() as f64));
        if r - l < 3. {
            continue;
        }
        let (on, ink) = (own.is_picked(k), ink_of(e, hue));
        fades(d, g, e, mix(ink, LIFT, 0.6));
        let whole = own.lane == Lane::Events && own.panel != Side::Curves;
        if whole {
            handles(d, g, k, e, on, hover);
        }
        if !e.carry().is_empty() && r - l > 16. {
            super::carried::sign(d, r.min(a.x + a.w) - 3., a.y + a.h - 3.);
        }
        let (vl, vr) = (l.max(a.x), r.min(a.x + a.w));
        if vr - vl > 18. {
            let label = fit(d, words(k, e), 10., vr - vl - 10.);
            let w = d.measure(&label, 10.);
            if w > 0. {
                let y = a.y + a.h - 9.;
                let ground = mix(VOID, ink, if on { 0.26 } else { 0.15 });
                d.rect(vl + 3., y - 6., w + 4., 12., 1., ground);
                d.text(vl + 5., y, 10., &label, if on { TEXT } else { MID });
            }
        }
        // Below the squares for the fades of a chosen event, or beside them.
        let held = whole && on;
        signs::row(d, e, (vl, vr), a.y + if held { GRIP + 2. } else { 0. });
    }
}
fn fades(d: &mut Draw<'_>, g: &Stage, e: &Clip, ink: u32) {
    let a = g.area;
    let at = |f: u64| g.x(e.start as f64 + f as f64 - e.offset as f64);
    for (span, rise, shape) in [
        (e.fade_in, true, e.level.shape.0),
        (e.fade_out, false, e.level.shape.1),
    ] {
        if let Some((p, q)) = span.filter(|(p, q)| q > p) {
            audio::curve(d, (at(p), at(q)), (a.y, a.h), rise, shape, ink);
        }
    }
}
fn handles(d: &mut Draw<'_>, g: &Stage, k: usize, e: &Clip, on: bool, hover: Option<Zone>) {
    let a = g.area;
    let (l, r) = (g.x(e.start as f64), g.x(e.end() as f64));
    let (ux, uy) = d.unit();
    if hover == Some(Zone::Top(k)) {
        d.rect(l, a.y, r - l, 3. * uy, 0., HOT);
    }
    for left in [true, false] {
        if hover == Some(Zone::Edge(k, left)) {
            let x = d.px(if left { l } else { r - 3. * ux });
            d.rect(x, a.y, 3. * ux, a.h, 0., HOT);
        }
    }
    if !on || r - l < 30. {
        return;
    }
    for out in [false, true] {
        let hot = hover == Some(Zone::Fade(k, out));
        let (x, y) = (d.px(g.grip(e, out) - GRIP / 2.), d.py(a.y + 2.));
        d.rect(x, y, GRIP, GRIP, 1.5, INK);
        let face = if hot { TEXT } else { MID };
        d.rect(x + ux, y + uy, GRIP - 2. * ux, GRIP - 2. * uy, 1., face);
    }
}
/// Values that a lane has lines for.
fn steps_of(lane: Lane) -> &'static [f32] {
    match lane {
        Lane::Pitch => &[1., 0.75, 0.5, 0.25, 0.],
        Lane::Gain => &[1., 0.5, 0.25],
        Lane::Setting(s) => s.lines(),
        _ => &[1., 0.5, 0.],
    }
}
/// What those lines stand for.
fn scale(d: &mut Draw<'_>, lane: Lane, g: &Stage) {
    let a = g.area;
    for m in steps_of(lane) {
        let label = lane.text(*m);
        let w = d.measure(&label, 9.) + 6.;
        let y = (d.py(g.y(*m)) - 6.).clamp(a.y + 6., a.y + a.h - 6.);
        d.rect(a.x + a.w - w, y - 6., w, 12., 0., LANE);
        d.right(a.x + a.w - 3., y, 9., &label, MID);
    }
}
/// The curves of one kind. Chosen events show their points.
fn curves(d: &mut Draw<'_>, v: &View<'_>, own: &Events, g: &Stage, s: &Scene, hue: u32) {
    let a = g.area;
    let uy = d.unit().1;
    let lane = own.lane;
    for m in steps_of(lane) {
        let middle = *m == 0.5 && !matches!(lane, Lane::Setting(_));
        let ink = if middle { LINE_BAR } else { LINE_HIGH };
        d.rect(a.x, d.py(g.y(*m)), a.w, uy, 0., ink);
    }
    for (k, e) in near(g, s.events()) {
        let on = own.is_picked(k);
        let draft = own.draft.as_ref();
        let draft = draft.filter(|d| d.event == k && d.lane == lane);
        let all = match draft {
            // As it will be, on the time that the event has now.
            Some(d) => {
                let mut e = e.clone();
                place(&mut e, lane, &d.points)
            }
            None => points(e, lane),
        };
        // A setting that the mode of this event does not have.
        let Ok(w) = v.session.warp_of(e) else { continue };
        if !lane.is_in(&w) {
            continue;
        }
        if all.is_empty() && !on {
            continue;
        }
        let ink = mix(ink_of(e, hue), LIFT, if on { 0.7 } else { 0.35 });
        curve(d, g, e, lane, &all, draft.map(|d| &d.points[..]), (ink, lane.rest(&w)), on);
        if !on {
            continue;
        }
        for (i, (at, p)) in all.iter().enumerate() {
            let (x, y) = (g.x(*at), g.y(p.value));
            let seen = (a.x - 8. ..a.x + a.w + 8.).contains(&x) && inside(e, *at);
            if !seen {
                continue;
            }
            let on = own.point == Some(i) && own.picks.first() == Some(&k);
            d.circle(x, y, if on { 6. } else { 4.5 }, INK);
            d.circle(x, y, if on { 5. } else { 3.5 }, if on { TEXT } else { ink });
            if on {
                d.circle(x, y, 2., INK);
                let label = lane.text(p.value);
                let w = d.measure(&label, 10.) + 10.;
                let x = (x + 9.).min(a.x + a.w - w - 2.);
                let y = (y - 20.).max(a.y + 2.);
                d.bezel(x, y, w, 16., 3., FAINT, WELL);
                d.text(x + 5., y + 8., 10., &label, TEXT);
            }
        }
    }
}
/// Points that are still being drawn, where they will be.
fn place(e: &mut Clip, lane: Lane, all: &[Point]) -> Vec<(f64, Point)> {
    let zero = e.start as f64 - e.offset as f64;
    match (lane, Warp::of(e)) {
        (Lane::Pitch | Lane::Formant | Lane::Setting(_), Ok(w)) => {
            let at = |p: &Point| {
                let seen = w.seen([p.at].into_iter())[0];
                (e.start as f64 + w.time_of(seen as f64), *p)
            };
            all.iter().map(at).collect()
        }
        _ => all.iter().map(|p| (zero + p.at as f64, *p)).collect(),
    }
}
/// A curve as the engine reads it, across the event.
#[allow(clippy::too_many_arguments)]
fn curve(
    d: &mut Draw<'_>,
    g: &Stage,
    e: &Clip,
    lane: Lane,
    all: &[(f64, Point)],
    draft: Option<&[Point]>,
    (ink, rest): (u32, f32),
    on: bool,
) {
    let a = g.area;
    let l = g.x(e.start as f64).max(a.x);
    let r = g.x(e.end() as f64).min(a.x + a.w);
    if r <= l {
        return;
    }
    let mut points: Vec<Point> = match draft {
        Some(p) => p.to_vec(),
        None => all.iter().map(|p| p.1).collect(),
    };
    points.sort_by_key(|p| p.at);
    let deep = matches!(lane, Lane::Pitch | Lane::Formant | Lane::Setting(_));
    let w = deep.then(|| Warp::of(e).ok()).flatten();
    let value = |x: f32| {
        let at = g.at(x).clamp(e.start as f64, (e.end() - 1) as f64);
        let frame = match &w {
            Some(w) => w.source_at(at - e.start as f64).max(0.) as u64,
            None => (e.offset as f64 + at - e.start as f64) as u64,
        };
        lane.heard(automation::value(&points, frame).unwrap_or(rest))
    };
    // Steps of two pixels, and every point where it is.
    let mut xs: Vec<f32> = match points.len() {
        0 | 1 => vec![l, r],
        _ => (0..=((r - l) / 2.) as usize).map(|i| l + i as f32 * 2.).chain([r]).collect(),
    };
    let own = all.iter().filter(|p| inside(e, p.0));
    xs.extend(own.map(|p| g.x(p.0)).filter(|x| (l..r).contains(x)));
    xs.sort_by(f32::total_cmp);
    let line: Vec<(f32, f32)> = xs.into_iter().map(|x| (x, g.y(value(x)))).collect();
    if on {
        return d.rimmed(line, 1.6, 0.95, ink);
    }
    let (line, wide) = d.level(line, 1.);
    d.path(&line, wide, ink);
}
/// What the clip does not play is dimmed, and a loop has a bracket.
fn outside(d: &mut Draw<'_>, g: &Stage, s: &Scene) {
    let a = g.area;
    let (ux, uy) = d.unit();
    let (l, r) = (g.x(s.c.offset as f64), g.x((s.c.offset + s.c.len) as f64));
    if l > a.x {
        d.veil(a.x, a.y, (l - a.x).min(a.w), a.h, 150);
    }
    if r < a.x + a.w {
        let r = r.max(a.x);
        d.veil(r, a.y, a.x + a.w - r, a.h, 150);
    }
    for x in [l, r - ux] {
        if x >= a.x && x < a.x + a.w {
            d.rect(d.px(x), a.y, ux, a.h, 0., MID);
        }
    }
    if let Some(t) = s.c.reel.as_ref().and_then(|r| r.repeat) {
        let (l, r) = (d.px(g.x(t.from as f64)), d.px(g.x(t.end() as f64)));
        d.rect(l, a.y, r - l, 2. * uy, 0., HOT);
        for x in [l, r - 2. * ux] {
            d.rect(x, a.y, 2. * ux, a.h, 0., HOT);
        }
    }
}
/// Where the edge of an event will be, and what is being marked.
fn ghost(d: &mut Draw<'_>, own: &Events, g: &Stage) {
    let a = g.area;
    let (ux, uy) = d.unit();
    if let Some((p, q)) = own.ghost {
        let (l, r) = (d.px(g.x(p as f64)), d.px(g.x(q as f64)));
        d.wash(l, a.y, r - l, a.h, HOT, 40);
        for x in [l, r - 2. * ux] {
            d.rect(x, a.y, 2. * ux, a.h, 0., HOT);
        }
    }
    if let Some((p, q)) = own.band {
        let (l, r) = (d.px(g.x(p)), d.px(g.x(q)));
        d.wash(l, a.y, r - l, a.h, TEXT, 30);
        d.rect(l, a.y, r - l, uy, 0., TEXT);
        d.rect(l, a.y + a.h - uy, r - l, uy, 0., TEXT);
    }
}
/// Onsets of the chosen events as ticks, their warp markers as flags.
fn onsets(d: &mut Draw<'_>, v: &View<'_>, own: &Events, g: &Stage, s: &Scene, a: Area) {
    let (ux, uy) = d.unit();
    let hot = heat_of(v, Part::Marks);
    d.rect(a.x, a.y, a.w, a.h, 0., mix(STRIP_FACE, LIFT, hot * 0.04));
    d.rect(a.x, a.y + a.h - uy, a.w, uy, 0., INK);
    let below = g.area;
    let lane = own.lane == Lane::Onsets;
    d.clip(a.x, a.y, a.w, below.y + below.h - a.y);
    let mut last = f32::NEG_INFINITY;
    for (k, all) in own.onsets() {
        let Some(e) = s.events().get(k) else { continue };
        for o in all {
            let x = d.px(g.x((e.start + o.at) as f64));
            // One tick per few pixels is as many as can be told apart.
            if x < a.x || x > a.x + a.w || (x - last).abs() < 3. * ux {
                continue;
            }
            last = x;
            let ink = if o.own { TEXT } else { ONSET_NOTE };
            d.rect(x, a.y + 5., ux, a.h - 6., 0., ink);
            d.rect(x - ux, a.y + a.h - 4., 3. * ux, 3. * uy, 0., ink);
            if lane {
                let high = below.h * (0.25 + 0.75 * o.strength.clamp(0., 1.));
                let ink = if o.own { TEXT } else { ONSET_NEAR };
                d.rect(x, below.y + below.h - high, ux, high, 0., ink);
            }
        }
    }
    if let Some(m) = own.mark {
        let x = d.px(g.x(m as f64));
        d.rect(x - ux, a.y, 3. * ux, below.y + below.h - a.y, 0., INK);
        d.rect(x, a.y, ux, below.y + below.h - a.y, 0., HOT);
    }
    for &k in &own.picks {
        let Some(e) = s.events().get(k) else { continue };
        for m in e.elastic.iter().flat_map(|w| w.markers()) {
            let x = d.px(g.x((e.start + m.1) as f64)) + ux / 2.;
            if x < a.x - 8. || x > a.x + a.w + 8. {
                continue;
            }
            let flag = |g: f32| {
                [
                    (x - 5. - g, a.y + 1. - g),
                    (x + 5. + g, a.y + 1. - g),
                    (x + 5. + g, a.y + 6. + g * 0.5),
                    (x, a.y + 12. + g),
                    (x - 5. - g, a.y + 6. + g * 0.5),
                ]
            };
            d.poly(&flag(1.), INK);
            d.poly(&flag(0.), HOT);
            d.rect(x - ux / 2., below.y, ux, below.h, 0., mix(LANE, HOT, 0.6));
        }
    }
    d.restore();
}
/// Edit cursor and playhead. In a loop the playhead shows in its first round.
fn cursors(d: &mut Draw<'_>, v: &View<'_>, g: &Stage, s: &Scene, ruler: Area) {
    let a = g.area;
    let ux = d.unit().0;
    d.clip(a.x, ruler.y, a.w, a.y + a.h - ruler.y);
    let x = d.px(g.x(s.c.offset as f64 + v.wave.cursor));
    let mut y = d.py(a.y);
    while y < a.y + a.h {
        d.rect(x, y, ux, 4., 0., TEXT);
        y += 8.;
    }
    let low = ruler.y + ruler.h;
    d.poly(&[(x, low - 7.), (x + 6., low - 7.), (x, low - 1.)], TEXT);
    let (from, end) = (s.c.start, s.c.start + s.c.len);
    if matches!(s.place, Place::Clip(_)) && (from..end).contains(&v.cursor) {
        let at = s.c.offset + v.cursor - from;
        let at = s.c.reel.as_ref().map_or(at, |r| r.fold(at));
        let x = d.px(g.x(at as f64));
        let ink = if v.playing { HOT } else { mix(WELL, HOT, 0.65) };
        d.rect(x - ux, a.y, 3. * ux, a.h, 0., INK);
        d.rect(x, ruler.y + 9., ux, a.y + a.h - ruler.y - 9., 0., ink);
        let m = x + ux / 2.;
        let top = ruler.y;
        d.poly(&[(m - 5., top + 1.), (m + 5., top + 1.), (m, top + 9.)], ink);
    }
    d.restore();
}

/// Values and commands in three columns, below the names of the pages.
fn pane(d: &mut Draw<'_>, v: &View<'_>, own: &Events, s: &Scene, (x, y, w, h): (f32, f32, f32, f32)) {
    let (y, h) = signs::pages(d, v, own, (x, y, w, h));
    if v.studio.stretch_shown() {
        return stretch::page(d, v, (x, y, w, h));
    }
    if own.panel == Side::Operators {
        return signs::pane(d, v, own, s, (x, y, w, h));
    }
    if own.panel == Side::Curves {
        return super::carried::page(d, v, (x, y, w, h));
    }
    let e = own.picks.first().and_then(|k| s.events().get(*k));
    let map = e.and_then(|e| e.elastic.as_ref());
    // What it plays with once it is stretched or tuned, if it is not yet.
    let seen = e.and_then(|e| v.session.warp_of(e).ok());
    let style = seen.as_ref().map(|w| w.style());
    let (option, filled, lit) = stretch::option(seen.as_ref());
    let sense = e.and_then(|e| {
        let own = e.tag.as_ref().and_then(|t| t.onsets.as_ref()).map(|o| o.sense);
        own.or(style.map(|s| s.sense))
    });
    let found: usize = own.onsets().map(|o| o.1.len()).sum();
    let semitones = |c: i32| told!("{what:+.2}", what = f64::from(c) / 100.);
    let gain = e.map_or(1., |e| e.level.gain);
    let pan = e.map_or(0., |e| e.level.pan);
    let (cents, formant) = map.map_or((0, 0), |w| (w.cents(), w.formant()));
    let go = Part::Do;
    let at = |k: Key| key_of(v, Action::Event(Part::Do(k)));
    let run = |k: Key, name: &'static str, on: bool| (go(k), name, at(k), on);
    let knob = |k: Dial, name: &'static str, value: String, on: bool| (Part::Knob(k), name, value, on);
    let cross = match own.cross.len {
        0 => say("Overlap").into(),
        n => told!("{what} ms", what = n as f64 * 1000. / f64::from(RATE)),
    };
    let rows: [(Part, &str, String, bool); 27] = [
        (go(Key::Lane(1)), "Edit", say(own.lane.name()).into(), own.lane != Lane::Events),
        (go(Key::Mode(1)), "Mode", say(style.map_or("-", |s| s.mode.name())).into(), map.is_some()),
        (go(Key::Option(1)), option, filled, lit),
        knob(Dial::Gain, "Gain", decibels(gain), gain != 1.),
        knob(Dial::Pan, "Pan", pan_name(pan), pan != 0.),
        knob(Dial::Pitch, "Pitch", semitones(cents), cents != 0),
        knob(Dial::Formant, "Formant", semitones(formant), formant != 0),
        knob(Dial::Sense, "Onsets", told!("{amount}%  {found}", amount = sense.unwrap_or(50), found), false),
        (go(Key::Grid(1)), "Grid", v.wave.grid_name(), false),
        knob(Dial::Strength, "Strength", told!("{strength}%", strength = v.wave.strength), false),
        run(Key::Quantize, "Quantize", false),
        run(Key::Even, "One length", false),
        knob(Dial::Cross, "Cross", cross, false),
        (go(Key::Shape(1)), "Shape", say(own.cross.shape.name()).into(), false),
        (go(Key::Auto), "On split", lang::say(if own.auto { "On" } else { "Off" }).into(), own.auto),
        run(Key::Cross, "Crossfade", false),
        run(Key::Split, crate::lang::twice::arm::SPLIT_CLIP, false),
        run(Key::Slice(Slices::Onsets), "Slice", false),
        run(Key::Join, "Join", false),
        run(Key::Duplicate, "Duplicate", false),
        run(Key::Delete(false), "Delete", false),
        run(Key::Mute, "Mute", e.is_some_and(|e| e.silent)),
        run(Key::Reverse, "Reverse", map.is_some_and(Warp::reversed)),
        run(Key::Normalize(false), "Normalize", false),
        run(Key::Swap, "Swap", false),
        run(Key::Shuffle, "Shuffle", false),
        run(Key::Help, "Keys", false),
    ];
    cells(d, v, rows, (x, y, w, h));
}
fn cells<const N: usize>(
    d: &mut Draw<'_>,
    v: &View<'_>,
    rows: [(Part, &str, String, bool); N],
    (x, y, w, h): (f32, f32, f32, f32),
) {
    const COLUMNS: usize = 3;
    let gap = 4.;
    let count = rows.len().div_ceil(COLUMNS) as f32;
    let row = ((h - 10.) / count).min(30.);
    let cw = (w - gap * (COLUMNS - 1) as f32) / COLUMNS as f32;
    for (n, (part, label, value, on)) in rows.into_iter().enumerate() {
        let cx = x + (n % COLUMNS) as f32 * (cw + gap);
        let (cy, ch) = (y + 5. + (n / COLUMNS) as f32 * row, row - 3.);
        let cw = match part == Part::Do(Key::Mode(1)) {
            true => cw - stretch::opener(d, v, (cx + cw, cy, ch)),
            false => cw,
        };
        let hot = heat_of(v, part);
        if let Part::Knob(_) = part {
            // Values sit in a well, commands on a key.
            let rim = if hot > 0. { FAINT } else { EDGE };
            d.bezel(cx, cy, cw, ch, 3., rim, mix(WELL, RAISED, hot));
        } else {
            key(d, cx, cy, cw, ch, on, LIT, hot);
        }
        let mid = cy + ch / 2.;
        let label_room = share(d, known(label), &value, (11., 10.), cw - 16., 6.);
        let most = if crate::lang::now().is_some() { cw - 22. - label_room } else { cw * 0.55 };
        let value = fit(d, &value, 10., most);
        let room = cw - 18. - d.measure(&value, 10.);
        let label = fit(d, known(label), 11., room);
        d.text(cx + 7., mid, 11., &label, TEXT);
        d.right(cx + cw - 7., mid, 10., &value, if on { HOT } else { MID });
        d.hit(Action::Event(part), cx, cy, cw, ch);
    }
}

/// Whether a clip of the arrangement shows its events for the hand.
pub(super) fn tall(v: &View<'_>, (i, k): (usize, usize), c: &Clip, h: f32) -> bool {
    let own = v.studio.event_desk();
    let here = own.focus && (i, k) == (v.selected, v.clip);
    c.reel.is_some() && (h >= TALL || here && h >= 12.)
}
/// The events of a clip in the arrangement, over its wave. `y` and `h` are what
/// its title leaves.
pub(super) fn strip(
    d: &mut Draw<'_>,
    v: &View<'_>,
    axis: &Axis,
    (i, k): (usize, usize),
    c: &Clip,
    b: &clips::Body,
) {
    let Some(reel) = &c.reel else { return };
    let own = v.studio.event_desk();
    let here = (i, k) == (v.selected, v.clip);
    let keys = here && own.focus;
    let area = Area {
        x: axis.x,
        y: b.y,
        w: axis.w,
        h: b.h,
    };
    let zero = c.offset as f64 - c.start as f64;
    let first = Stage {
        area,
        start: axis.start + zero,
        span: axis.span,
    };
    let place = |x: f32| first.at(x).max(c.offset as f64) as u64;
    let seen = (place(b.l), (place(b.r) + 1).min(c.offset + c.len));
    let mut all = vec![];
    let _ = reel.each(seen, |p| {
        all.push(p);
        if all.len() > MOST { Err(()) } else { Ok(()) }
    });
    let hover = own.hover.filter(|h| (h.0, h.1) == (i, Place::Clip(k))).map(|h| h.2);
    let (ux, uy) = d.unit();
    d.clip(b.l, b.y, b.r - b.l, b.h);
    let many = all.len() > MOST;
    let heard = signs::heard(v, (i, k), c, seen);
    let mut last = f32::NEG_INFINITY;
    for p in all.iter().filter(|_| !many) {
        let e = &reel.list()[p.event];
        let on = keys && own.is_picked(p.event);
        let (l, r) = (first.x(p.at as f64), first.x((p.at + p.len) as f64));
        // Edges that share a pixel are drawn once.
        if !on && r - last < 1.5 {
            continue;
        }
        last = r;
        let ink = ink_of(e, b.hue);
        let (l, r) = (d.px(l), d.px(r).max(d.px(l) + ux));
        if e.silent {
            d.wash(l, b.y, r - l, b.h, WELL, 120);
        }
        if on {
            d.wash(l, b.y, r - l, b.h, LIFT, 34);
        }
        if let Some(heard) = &heard {
            heard.draw(d, &first, p, (b.y, b.h));
        }
        let edge = if on { TEXT } else { mix(b.body, ink, 0.9) };
        let n = if on { 2. } else { 1. };
        for x in [l, r - n * ux] {
            d.rect(x, b.y, n * ux, b.h, 0., edge);
        }
        if on {
            d.rect(l, b.y, r - l, n * uy, 0., edge);
            d.rect(l, b.y + b.h - n * uy, r - l, n * uy, 0., edge);
        }
        // Where this round puts the whole event.
        let by = p.at as i64 - (e.start + p.offset - e.offset) as i64;
        let g = Stage {
            start: first.start - by as f64,
            ..first
        };
        if r - l > 5. {
            fades(d, &g, e, mix(ink, LIFT, 0.6));
        }
        if p.round == 0 && own.lane == Lane::Events {
            handles(d, &g, p.event, e, on, hover);
        }
        if r - l > 40. && b.h >= 44. {
            let label = fit(d, words(p.event, e), 9., r - l - 10.);
            d.text(l + 5., b.y + b.h - 7., 9., &label, if on { TEXT } else { MID });
        }
        let held = on && own.lane == Lane::Events;
        let r = r.min(b.r) - if held { GRIP + 4. } else { 0. };
        signs::row(d, e, (l.max(b.l), r), b.y);
    }
    if keys {
        let s = Scene {
            track: i,
            place: Place::Clip(k),
            c: c.clone(),
            own: true,
        };
        if own.lane.curved() {
            curves(d, v, own, &first, &s, b.hue);
        }
        ghost(d, own, &first);
    }
    d.restore();
    let part = Action::Event(Part::Clip(i, k));
    d.hit(part, b.l, b.y, b.r - b.l, b.h);
}

/// Status line text for the part under the pointer or in use.
pub(super) fn describe(v: &View<'_>, part: Part) -> String {
    let own = v.studio.event_desk();
    let text = match part {
        Part::Ruler => "Click or drag to move the playhead",
        Part::Marks => "Double-click adds or removes a warp marker, drag a marker or an onset to stretch",
        Part::Bar => "Drag to scroll",
        Part::Keyboard | Part::Do(_) => "",
        Part::Knob(k) => match k {
            Dial::Gain => "Gain of the chosen events: drag up or down",
            Dial::Pan => "Pan of the chosen events: drag up or down",
            Dial::Pitch => "Pitch of the chosen events in semitones: drag up or down",
            Dial::Formant => "Formants of the chosen events in semitones: drag up or down",
            Dial::Sense => "Onset sensitivity of the chosen events: drag up or down",
            Dial::Strength => "How far quantizing moves starts: drag up or down",
            Dial::Cross => "Length of new crossfades: drag up or down",
            Dial::Act(a) => signs::describe(a),
        },
        Part::Area | Part::Clip(..) => match (own.lane, own.hover.map(|h| h.2)) {
            (_, Some(Zone::Point(..))) => "Drag the point, right-click removes it",
            (Lane::Onsets, Some(Zone::Body(_))) => {
                "Drag an onset to move it, double-click adds one, Delete removes it"
            }
            (lane, Some(Zone::Body(_))) if lane.curved() => "Click adds a point, drag moves it",
            (_, Some(Zone::Edge(..))) => "Drag to trim, Ctrl+drag stretches against the neighbour",
            (_, Some(Zone::Top(_))) => "Drag up or down for the gain, Shift for small steps",
            (_, Some(Zone::Fade(..))) => "Drag to set the fade, right-click changes its shape",
            (_, Some(Zone::Body(_))) if part == Part::Area => {
                "Drag moves, Ctrl+Alt+drag slides the audio, double-click splits, right-click mutes"
            }
            (_, Some(Zone::Body(_))) => {
                "Drag moves the event, double-click opens the editor, right-click mutes"
            }
            _ => "Drag marks events, click chooses none",
        },
    };
    say(text).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        session::stretch::{GLIDE, THROAT},
        studio::commands,
    };
    #[test]
    fn the_key_list_names_real_actions_and_leaves_none_out() {
        let map = crate::studio::keymap::Keymap::default();
        for (ids, label) in KEYS.iter() {
            assert!(ids.iter().all(|id| !map.label(id).is_empty()), "{label}");
        }
        // The other direction of the same step, and what the pane shows.
        let known = ["events.help", "events.scroll-left", "events.scroll-right"];
        for c in &commands::registry().list {
            let here = c.context == commands::Context::Events;
            let shown = KEYS.iter().any(|k| k.0.contains(&c.id.as_ref()));
            let keyless = c.defaults.is_empty();
            let known = keyless || known.contains(&c.id.as_ref());
            assert!(!here || shown || known, "{}", c.id);
        }
    }
    #[test]
    fn scales_are_those_of_the_renderer() {
        assert_eq!(Lane::Pitch.text(1.), format!("{:+.2} st", GLIDE / 100.));
        assert_eq!(Lane::Formant.text(0.), format!("{:+.2} st", -THROAT / 100.));
        assert_eq!(Lane::Gain.text(0.5), "+0.0 dB");
    }
}

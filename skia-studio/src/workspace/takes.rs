// SPDX-License-Identifier: GPL-3.0-or-later
//! Take lanes below a track, the arm switch beside its name, and what shows
//! that something is being recorded.
use super::*;
use crate::session::{
    level::Level,
    takes::{rounds::MARKS, Take, Takes},
    PPQ,
};
use crate::studio::{
    arrange::Part as Row,
    takes::{zero, Lanes, Part, LANE, SHOWN},
};

pub(super) fn describe(part: Part) -> &'static str {
    match part {
        Part::Open(..) => "Show or hide the takes of this clip",
        Part::Arm(_) => "Arm this track for recording, right-click changes what it records",
        Part::Take(..) => {
            "Swipe to use this take, click to use it in one region, drag a boundary to move it, \
             right-click to hear it alone"
        }
        Part::Alone(..) => "Hear this take alone, or the comp again",
        Part::Mark(..) => "How good this take is. A click adds a mark, a right click takes one away",
    }
}
fn action(p: Part) -> Action {
    Action::Arrange(Row::Takes(p))
}
/// The switch that arms a track.
pub(super) fn arm(d: &mut Draw<'_>, v: &View<'_>, i: usize, x: f32, y: f32, w: f32, h: f32) {
    let (a, on) = (action(Part::Arm(i)), v.live.armed(i));
    key(d, x, y, w, h, on, RED, heat(v, a));
    let ink = if on { ON_AMBER } else { MID };
    d.center(x + w / 2., y + h / 2., 11., "R", ink);
    d.hit(a, x, y, w, h);
}
/// How many takes a clip has, on the clip. Opens the lanes.
pub(super) fn badge(
    d: &mut Draw<'_>,
    v: &View<'_>,
    axis: &Axis,
    (i, j): (usize, usize),
    c: &Clip,
    (y, h): (f32, f32),
) {
    let Some(t) = &c.takes else { return };
    let r = axis.at(c.end() as f64).min(axis.x + axis.w);
    let l = axis.at(c.start as f64).max(axis.x);
    let n = t.takes.len();
    let open = v.arrange.lanes_of.is_open(i);
    let text = format!("{n} take{}", if n == 1 { "" } else { "s" });
    let w = d.measure(&text, 10.) + 22.;
    if r - l < w + 14. || h < 32. {
        return;
    }
    let a = action(Part::Open(i, j));
    let hot = heat(v, a);
    let (x, y) = (r - w - 5., y + h - 17.);
    let face = mix(BAR_LOW, clip_hue(v, i, c), 0.25 + hot * 0.2);
    d.rect(x, y, w, 14., 3., face);
    let (tx, ty) = (d.px(x + 9.), d.py(y + 7.));
    let ink = mix(MID, TEXT, 0.5 + hot * 0.5);
    match open {
        true => d.poly(
            &[(tx - 4., ty - 2.), (tx + 4., ty - 2.), (tx, ty + 4.)],
            ink,
        ),
        false => d.poly(
            &[(tx - 2., ty - 4.), (tx + 4., ty), (tx - 2., ty + 4.)],
            ink,
        ),
    }
    d.text(x + 16., y + 7., 10., &text, ink);
    d.hit(a, x, y - 2., w, 17.);
}
/// Every take of the clips on a track, one lane for each.
pub(super) fn lanes(
    d: &mut Draw<'_>,
    v: &View<'_>,
    axis: &Axis,
    i: usize,
    (x0, top, h): (f32, f32, f32),
) {
    let s = &v.arrange.lanes_of;
    let track = &v.session.tracks[i];
    let clips = &track.lane.clips;
    let some = |j: usize| clips.get(j).and_then(|c| c.takes.as_ref());
    let here = i == v.selected && some(v.clip).is_some();
    // Names are those of the selected clip, or of the first with takes.
    let named = match here {
        true => Some(v.clip),
        false => (0..clips.len()).find(|j| some(*j).is_some()),
    };
    let first = if here { s.top } else { 0 };
    let count = (h / LANE).round() as usize;
    let ours = here && s.focus && v.arrange.focus;
    let of = |j: usize, c: &Clip, t: &Takes| Stage {
        lanes: s,
        action,
        at: (i, j),
        zero: zero(c, t),
        ends: (c.start, c.end()),
        focus: (i, j) == (v.selected, v.clip) && s.focus && v.arrange.focus,
    };
    let ux = d.unit().0;
    for n in 0..count.min(SHOWN) {
        let (k, y) = (first + n, top + n as f32 * LANE);
        let on = here && k == s.take;
        let c = hue(v, i);
        // The name of the take, beside its lane.
        let one = named.and_then(|j| Some((j, some(j)?)));
        let one = one.map(|(j, t)| (of(j, &clips[j], t), &**t));
        name(d, v, one.as_ref(), k, c, (on, ours), (x0, y, HEAD));
        d.rect(axis.x, y, axis.w, LANE - 1., 0., mix(WELL, INK, 0.45));
        d.rect(axis.x, y + LANE - 1., axis.w, 1., 0., INK);
        d.clip(axis.x, y, axis.w, LANE);
        for (j, c) in clips.iter().enumerate() {
            let Some(t) = c.takes.as_deref() else {
                continue;
            };
            if let Some(one) = t.takes.get(k) {
                lane(d, v, axis, &of(j, c, t), k, (track, c, t, one), y);
            }
        }
        d.restore();
    }
    // Boundaries go through all lanes of a clip.
    d.clip(axis.x, top, axis.w, h);
    for (j, c) in clips.iter().enumerate() {
        let Some(t) = c.takes.as_deref() else {
            continue;
        };
        let at = |f: u64| axis.at((zero(c, t) + f as i64) as f64);
        for r in &t.comp[1..] {
            let x = d.px(at(r.from));
            d.rect(x, top, ux, h - 1., 0., mix(MID, TEXT, 0.4));
        }
        if let Some(((ci, cj), _, to)) = s.seam().filter(|s| s.0 == (i, j)) {
            debug_assert_eq!((ci, cj), (i, j));
            let x = d.px(at(to));
            d.rect(x - ux, top, 3. * ux, h - 1., 0., HOT);
        }
    }
    d.restore();
}
/// The clip or slot whose takes are drawn, and where its comp begins and ends
/// on the axis.
pub(super) struct Stage<'a> {
    pub lanes: &'a Lanes,
    pub action: fn(Part) -> Action,
    pub at: (usize, usize),
    pub zero: i64,
    pub ends: (u64, u64),
    /// It has the keys.
    pub focus: bool,
}
/// The head of a lane: name of the take, its marks, and a key to hear it.
pub(super) fn name(
    d: &mut Draw<'_>,
    v: &View<'_>,
    of: Option<&(Stage<'_>, &Takes)>,
    k: usize,
    c: u32,
    (on, ours): (bool, bool),
    (x0, y, w): (f32, f32, f32),
) {
    let base = if on {
        mix(PANEL, c, 0.22)
    } else {
        mix(PANEL, INK, 0.25)
    };
    d.rect(x0, y, w, LANE - 1., 0., base);
    d.rect(x0, y + LANE - 1., w, 1., 0., INK);
    if on && ours {
        d.rect(x0, y, 4., LANE - 1., 0., TEXT);
    }
    let Some((of, t)) = of else { return };
    let Some(take) = t.takes.get(k) else { return };
    let mid = y + (LANE - 1.) / 2.;
    let (i, j) = of.at;
    let name = fit(d, &take.name, 11., w - 106.);
    let playing = t.regions().any(|r| r.2 == Some(k));
    d.text(x0 + 20., mid, 11., &name, if playing { TEXT } else { MID });
    let a = (of.action)(Part::Mark(i, j, k));
    let x = x0 + w - 80.;
    let hot = heat(v, a);
    for n in 0..MARKS {
        let (cx, cy) = (d.px(x + 7. + n as f32 * 10.), d.py(mid));
        match n < take.mark {
            true => d.circle(cx, cy, 3.5, mix(YELLOW, LIFT, hot * 0.4)),
            false => d.circle(cx, cy, 1.5, mix(FAINT, TEXT, hot * 0.6)),
        }
    }
    d.hit(a, x, mid - 8., 34., 16.);
    let a = (of.action)(Part::Alone(i, j, k));
    let lit = of.lanes.alone == Some((i, j, k));
    let x = x0 + w - 42.;
    key(d, x, mid - 8., 30., 16., lit, AMBER, heat(v, a));
    let ink = if lit { ON_AMBER } else { MID };
    d.center(x + 15., mid, 10., "Hear", ink);
    d.hit(a, x, mid - 8., 30., 16.);
}
/// One take of one clip.
pub(super) fn lane(
    d: &mut Draw<'_>,
    v: &View<'_>,
    axis: &Axis,
    of: &Stage<'_>,
    k: usize,
    (track, c, t, take): (&Track, &Clip, &Takes, &Take),
    y: f32,
) {
    let ((i, j), s, zero) = (of.at, of.lanes, of.zero);
    let at = |f: u64| axis.at((zero + f as i64) as f64);
    // No more than the clip shows of its comp.
    let (cl, cr) = (axis.at(of.ends.0 as f64), axis.at(of.ends.1 as f64));
    let (cl, cr) = (cl.max(axis.x), cr.min(axis.x + axis.w));
    let (l, r) = (at(take.start).max(cl), at(take.end()).min(cr));
    if r <= l {
        return;
    }
    let hue = clip_hue(v, i, c);
    let a = (of.action)(Part::Take(i, j, k));
    let hot = heat(v, a);
    let h = LANE - 3.;
    let dim = mix(WELL, hue, 0.1 + hot * 0.05);
    d.rect(l, y + 1., r - l, h, 2., dim);
    picture(
        d,
        axis,
        track,
        c,
        take,
        zero,
        (l, r),
        (y + 3., h - 4.),
        mix(dim, hue, 0.4),
        (v.studio.note_look().tint, dim, 0.4),
    );
    let alone = s.alone == Some((i, j, k));
    for (n, (from, to, used)) in t.regions().enumerate() {
        let mine = used == Some(k) && s.alone.is_none_or(|x| (x.0, x.1) != (i, j)) || alone;
        let (a, b) = (at(from).max(l), at(to).min(r));
        if mine && b > a {
            let face = mix(WELL, hue, 0.42);
            d.clip(a, y, b - a, LANE);
            d.rect(l, y + 1., r - l, h, 2., face);
            let ink = mix(hue, LIFT, 0.45);
            let by = (v.studio.note_look().tint, face, 0.9);
            let high = (y + 3., h - 4.);
            picture(d, axis, track, c, take, zero, (a, b), high, ink, by);
            d.restore();
        }
        // The region that keys are about.
        if of.focus && n == s.region && k == s.take {
            let (a, b) = (at(from).max(cl), at(to).min(cr));
            if b > a {
                let ((x, y, w, h), (ux, uy)) = (d.snap(a, y + 1., b - a, h), d.unit());
                d.rect(x, y, w, 2. * uy, 0., TEXT);
                d.rect(x, y + h - 2. * uy, w, 2. * uy, 0., TEXT);
                d.rect(x, y, 2. * ux, h, 0., TEXT);
                d.rect(x + w - 2. * ux, y, 2. * ux, h, 0., TEXT);
            }
        }
    }
    if let Some((clip, one, from, to)) = s.swipe() {
        if (clip, one) == ((i, j), k) {
            let (a, b) = (at(from).max(cl), at(to).min(cr));
            d.wash(a, y + 1., (b - a).max(1.), h, HOT, 110);
        }
    }
    d.hit(a, l, y, r - l, LANE - 1.);
}
/// What a take sounds like, between two places on the screen.
#[allow(clippy::too_many_arguments)]
fn picture(
    d: &mut Draw<'_>,
    axis: &Axis,
    track: &Track,
    c: &Clip,
    take: &Take,
    zero: i64,
    (l, r): (f32, f32),
    (y, h): (f32, f32),
    ink: u32,
    // What colours notes, the ground, and how far they stand out from it.
    (tint, ground, share): (Tint, u32, f32),
) {
    if let Some(from) = take.from {
        // The take as if it were a clip of its own.
        let start = zero + take.start as i64;
        let skip = (-start).max(0) as u64;
        if skip >= take.len {
            return;
        }
        let own = Clip {
            start: start.max(0) as u64,
            offset: from + skip,
            len: take.len - skip,
            audio: c.audio,
            level: Level {
                gain: c.level.gain,
                ..Default::default()
            },
            ..Clip::default()
        };
        waveform(d, axis, track, &own, (l, r), y, h, ink, false);
        return;
    }
    let Some(seq) = track.lane.sequence.as_ref() else {
        return;
    };
    let (low, high) = take
        .notes
        .iter()
        .fold((127, 0), |(a, b), n| (n.key.min(a), n.key.max(b)));
    let span = (high.max(low) - low).max(7) as f32;
    let first = c.takes.as_ref().map_or(0, |t| t.at);
    let frame = |tick: u32| match c.flow {
        Some(_) => c.comp_frame(seq.bpm, 0, first, tick) as f64,
        None => tick as f64 * 60. * RATE as f64 / (seq.bpm.f64() * PPQ as f64),
    };
    let by = Ink::new(tint, Some(track), ink);
    // A pixel shows one note, however many there are.
    let mut last = f32::MIN;
    for n in &take.notes {
        let x = axis.at(zero as f64 + frame(n.tick));
        let end = axis.at(zero as f64 + frame(n.tick + n.len));
        if end < l || x > r || end - last < 0.5 {
            continue;
        }
        last = end;
        let ny = y + (h - 2.) * (1. - (n.key - low) as f32 / span);
        let x = x.max(l);
        let ink = match by.plain() {
            true => ink,
            false => mix(ground, by.of(n), share),
        };
        d.rect(x, ny, (end.min(r) - x).max(1.), 2., 0., ink);
    }
}
/// Time that is being recorded, over the armed tracks.
pub(super) fn taping(d: &mut Draw<'_>, v: &View<'_>, axis: &Axis, i: usize, y: f32, h: f32) {
    let Some((tracks, from, to)) = &v.arrange.lanes_of.taping else {
        return;
    };
    if !tracks.contains(&i) {
        return;
    }
    let (l, r) = (axis.at(*from as f64), axis.at(*to as f64));
    let (l, r) = (l.max(axis.x), r.min(axis.x + axis.w));
    if r > l {
        d.wash(l, y, r - l, h, RED, 90);
        d.rect(l, y, r - l, 2., 0., RED);
    }
}
/// The punch points on the ruler.
pub(super) fn punch(d: &mut Draw<'_>, v: &View<'_>, axis: &Axis, y: f32, h: f32) {
    let Some((a, b)) = v.arrange.lanes_of.punch else {
        return;
    };
    let (ux, _) = d.unit();
    for (f, side) in [(a, 1.), (b, -1.)] {
        let x = d.px(axis.at(f as f64));
        if x < axis.x || x > axis.x + axis.w {
            continue;
        }
        d.rect(x, y, 2. * ux, h, 0., RED);
        let x = if side > 0. { x } else { x + 2. * ux };
        d.poly(&[(x, y), (x + side * 6., y), (x, y + 6.)], RED);
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! Pictures of the note effects that have one: what a note goes through, from
//! the same lists that the engine plays.
use super::*;
#[path = "notefx/early.rs"]
mod early;
#[path = "notefx/rows.rs"]
pub(super) mod rows;
use crate::{
    session::notefx::{
        self, arp, bend_of, echoes, hits, pitch_from, root_of, steps, strokes, struck, Hit, Kind, Step, LONG,
        PPQ_TIME, RATES, STEPS, SUB,
    },
    studio::{lane_name, NoteDevice},
};

/// Whether a device has a picture beside its settings.
pub(super) fn draws(n: &NoteDevice<'_>) -> bool {
    match n.device.kind {
        Kind::StepPlayer | Kind::Rows => true,
        Kind::Strum => n.rows.is_some() || n.device.get(strokes::strum::PATTERN) != 0,
        Kind::Arpeggiator => n.part.is_some(),
        _ if n.part.is_some() => false,
        Kind::Bend
        | Kind::Bounce
        | Kind::Reflect
        | Kind::Quantize
        | Kind::Humanize
        | Kind::NoteMap
        | Kind::Retune
        | Kind::Echo
        | Kind::Repeats
        | Kind::Delay
        | Kind::Layers
        | Kind::Selector
        | Kind::Layer => true,
        _ => false,
    }
}
type Area = (f32, f32, f32, f32);

pub(super) fn draw(d: &mut Draw<'_>, v: &View<'_>, n: &NoteDevice<'_>, w: f32, y: f32, h: f32) {
    if let Some(sight) = n.rows {
        return rows::page(d, v, n.device, sight, (w, y, h));
    }
    let share = if n.part.is_some() { 0.28 } else { 0.27 };
    let side = ((w - 24.) * share).round();
    let left = w - side - 10.;
    cards(d, v, left, y, h);
    let (x, y, h) = (left - 2., y + 8., row_height(v, h).1);
    if matches!(n.device.kind, Kind::Layers | Kind::Selector | Kind::Layer) {
        return nest::mixer(d, v, (x, y, side, h), hue(v, v.selected));
    }
    screen(d, x, y, side, h);
    d.bold(x + 10., y + 13., 11., title(n), TEXT);
    if n.part.is_some() {
        let lane = lane_name(Some(n.device), n.lane);
        d.right(x + side - 10., y + 13., 11., lane, MID);
    }
    let accent = if n.device.on {
        hue(v, v.selected)
    } else {
        FAINT
    };
    let area = (x + 10., y + 28., side - 20., h - 38.);
    d.clip(x + 1., y + 1., side - 2., h - 2.);
    match n.device.kind {
        Kind::Bend => bend(d, n, area, accent),
        Kind::Bounce => strikes(d, n, &hits(n.device, n.bpm), area, accent),
        Kind::Reflect => room(d, n, area, accent),
        Kind::Quantize => grid(d, n, area, accent),
        Kind::StepPlayer | Kind::Arpeggiator => pattern(d, n, area, accent),
        Kind::Rows => rows::draw(d, v, n.device, None, area, accent),
        Kind::Strum => rows::strokes(d, v, n.device, None, area, accent),
        Kind::Humanize => early::draw(d, n, area, accent),
        Kind::Echo => strikes(d, n, &echoes(n.device, n.bpm), area, accent),
        Kind::Repeats => strikes(d, n, &struck(n.device, n.bpm), area, accent),
        Kind::NoteMap => map(d, n, area, accent),
        Kind::Retune => tuning(d, n, area, accent),
        _ => copies(d, n, area, accent),
    }
    d.restore();
}
fn title(n: &NoteDevice<'_>) -> &'static str {
    match n.device.kind {
        Kind::Bend => "Pitch after the attack",
        Kind::Bounce => "Strikes of one note",
        Kind::Reflect => "The room, and when it sounds",
        Kind::Quantize => "Where notes go",
        Kind::StepPlayer | Kind::Arpeggiator => "Steps",
        Kind::Rows => "Rows of steps",
        Kind::Strum => "Strokes",
        Kind::Humanize => "Where notes land",
        Kind::Repeats => "Sixteen steps of a held note",
        Kind::NoteMap => "From below, to above",
        Kind::Retune => "Cents from equal steps",
        _ => "One note and its copies",
    }
}
/// Milliseconds in readable steps under a time axis.
fn axis(d: &mut Draw<'_>, (x, y, w, h): Area, ms: f32) {
    let step = [
        10f32, 20., 50., 100., 200., 500., 1000., 2000., 5000., 10_000., 20_000.,
    ]
    .into_iter()
    .find(|s| ms / s <= w / 42.)
    .unwrap_or(60_000.);
    let mut t = 0.;
    while t <= ms {
        let at = d.px(x + w * t / ms);
        d.rect(at, y, 1., h - 14., 0., RULE);
        let text = if step >= 1000. {
            told!("{number} s", number = t / 1000.)
        } else {
            told!("{t}", t)
        };
        // The first one stays inside, the last one may not fit.
        let half = d.measure(&text, 9.) / 2.;
        if at + half <= x + w + 8. {
            d.center(at.max(x + half), y + h - 5., 9., &text, DIM);
        }
        t += step;
    }
}
fn ms_of(time: f64, bpm: crate::session::Bpm) -> f32 {
    (time * 60_000. / (bpm.f64() * PPQ_TIME as f64)) as f32
}

fn bend(d: &mut Draw<'_>, n: &NoteDevice<'_>, (x, y, w, h): Area, accent: u32) {
    let s = bend_of(n.device, n.bpm);
    let whole = (s.wait as f64 + s.time as f64) * 1.35;
    let ms = ms_of(whole, n.bpm).max(1.);
    axis(d, (x, y, w, h), ms);
    let tall = h - 18.;
    let most = (s.from as f32).abs().max(100.) * 1.1;
    let mid = d.py(y + tall / 2.);
    d.rect(x, mid, w, 1., 0., FAINT);
    let place = |cents: f32| y + tall / 2. - cents / most * tall / 2.;
    let points: Vec<_> = (0..=120)
        .map(|i| {
            let t = i as f32 / 120.;
            (x + w * t, place(s.at(whole * t as f64)))
        })
        .collect();
    d.path(&points, 2., accent);
    d.right(x + w, mid - 8., 9., "Played pitch", DIM);
    let from = told!("{what:+.2} st", what = s.from as f32 / 100.);
    // Beside the start, on the side that the line leaves free.
    let ty = place(s.from as f32) + if s.from >= 0 { -2. } else { 2. };
    d.text(x + w * 0.16, ty, 10., &from, TEXT);
}

/// Strikes along the time as bars of their velocity.
fn strikes(d: &mut Draw<'_>, n: &NoteDevice<'_>, list: &[Hit], (x, y, w, h): Area, accent: u32) {
    let Some(last) = list.last() else { return };
    let whole = (last.at + last.gap).max(1.);
    axis(d, (x, y, w, h), ms_of(whole, n.bpm).max(1.));
    let tall = h - 18.;
    let at = |t: f64| x + (t / whole) as f32 * w;
    if n.device.kind == Kind::Bounce {
        // The way of the ball between its strikes.
        for hit in list {
            let (from, wide) = (at(hit.at), (hit.gap / whole) as f32 * w);
            let high = (hit.gap / list[0].gap).powi(2) as f32 * tall * 0.9;
            let arc: Vec<_> = (0..=16)
                .map(|i| {
                    let t = i as f32 / 16.;
                    (from + wide * t, y + tall - 4. * t * (1. - t) * high)
                })
                .collect();
            d.path(&arc, 1., FAINT);
        }
    }
    for hit in list {
        let high = (hit.level * tall * 0.75).max(2.);
        let left = d.px(at(hit.at));
        d.rect(left, y + tall - high, 3., high, 0., accent);
    }
    d.rect(x, y + tall, w, 1., 0., FAINT);
    // Where a held note is struck, the first strike is one of them.
    let own = usize::from(n.device.kind == Kind::Repeats);
    let count = list.len() - 1 + own;
    let time = told!("{ms:.0} ms", ms = ms_of(whole, n.bpm));
    let text = counted!(count, "{n} strike, {time}", "{n} strikes, {time}", time);
    d.right(x + w, y + 4., 10., &text, MID);
}

/// The room from above with the way of the ball, and the strikes below.
fn room(d: &mut Draw<'_>, n: &NoteDevice<'_>, (x, y, w, h): Area, accent: u32) {
    let meets = n.device.get(notefx::MEETS) != 0;
    // Where balls meet, a second note shows what becomes of both.
    let (list, other) = match meets {
        true => {
            let [a, b] = notefx::meeting(n.device, n.bpm);
            (a, b)
        }
        false => (hits(n.device, n.bpm), vec![]),
    };
    let foot = (h * 0.34).clamp(40., 90.);
    let top = h - foot - 6.;
    let deep = n.device.get(5) as f32 / 100.;
    let half = ((w - 24.) / 2.).min((top - 10.) / 2. / deep);
    let (rw, rh) = (half, half * deep);
    let (cx, cy) = (x + w / 2., y + top / 2.);
    let (l, t) = (d.px(cx - rw), d.py(cy - rh));
    d.bezel(l, t, rw * 2., rh * 2., 2., MID, PANEL);
    let place = |h: &Hit| (cx + h.place.0 * rw, cy - h.place.1 * rh);
    let size = n.device.get(notefx::MEETS + 1) as f32 / 100. * rw;
    for (list, ink) in [(&other, HOT), (&list, accent)] {
        let way: Vec<_> = list.iter().map(place).collect();
        d.path(&way, 1., mix(PANEL, ink, 0.55));
        for (i, (hit, p)) in list.iter().zip(&way).enumerate().rev() {
            // Away from the walls it has met the other one.
            let free = hit.place.0.abs().max(hit.place.1.abs()) < 0.999;
            if meets && i > 0 && free {
                d.circle(p.0, p.1, size, mix(PANEL, ink, 0.3));
            }
            let r = 2. + 3. * hit.level;
            d.circle(p.0, p.1, r + 1., INK);
            d.circle(p.0, p.1, r, if i == 0 { TEXT } else { ink });
        }
    }
    d.text(x, y + 4., 9., "L", DIM);
    d.right(x + w, y + 4., 9., "R", DIM);
    strikes(d, n, &list, (x, y + top + 6., w, foot), accent);
}

/// Four steps of the grid, and where notes between them end up.
fn grid(d: &mut Draw<'_>, n: &NoteDevice<'_>, (x, y, w, h): Area, accent: u32) {
    let q = |i: usize| n.device.get(i) as f32;
    let (strength, swing) = (q(1) / 100., q(2) / 100.);
    let line = |k: i32| k as f32 + swing * (k.rem_euclid(2)) as f32;
    let at = |t: f32| x + 6. + t / 4. * (w - 12.);
    let (top, low) = (y + 18., y + h - 30.);
    for k in 0..=4 {
        let gx = d.px(at(line(k)).min(x + w - 1.));
        d.rect(
            gx,
            top - 6.,
            1.,
            low - top + 12.,
            0.,
            if k % 2 == 0 { FAINT } else { RULE },
        );
    }
    d.text(x, y + 4., 9., "Played", DIM);
    let next = n.device.get(3) != 0;
    for i in 0..13 {
        let t = 0.12 + i as f32 * 0.29;
        let before = (0..4).rev().find(|k| line(*k) <= t).unwrap_or(0);
        let (a, b) = (line(before), line(before + 1));
        let early = if next {
            t - a <= q(4) / 100.
        } else {
            t - a <= b - t
        };
        let aim = if early { a } else { b };
        let far = if next { (aim - t).max(0.) } else { aim - t };
        let (from, to) = (at(t), at(t + far * strength));
        d.line(from, top, to, low, 1., mix(WELL, accent, 0.6));
        d.circle(from, top, 2.5, MID);
        d.circle(to, low, 3., accent);
    }
    d.text(x, low + 16., 9., "Heard", DIM);
    let wait = crate::session::notefx::Chain(vec![n.device.clone()]).wait_ms(n.bpm);
    let text = if wait > 0. {
        told!("Live keys wait {wait:.0} ms", wait)
    } else {
        say("Live keys never wait").into()
    };
    d.right(x + w, low + 16., 10., &text, MID);
}

/// The steps as bars: as high as they are loud, moved by their pitch, as wide
/// as they last and dim where they play only now and then.
fn pattern(d: &mut Draw<'_>, n: &NoteDevice<'_>, (x, y, w, h): Area, accent: u32) {
    let place = match n.device.kind {
        Kind::Arpeggiator => arp::LENGTH,
        _ => steps::LENGTH,
    };
    let length = (n.device.get(place) as usize).min(LONG);
    // Up to thirty-two in a row.
    let rows = if length > 32 { 2 } else { 1 };
    let per = if length > 16 { 32 } else { 16 };
    let tall = (h - 6. * (rows - 1) as f32) / rows as f32;
    let each = w / per as f32;
    let shown = n.part.map(|p| p * STEPS..(p + 1) * STEPS);
    for row in 0..rows {
        let top = y + row as f32 * (tall + 6.);
        let mid = d.py(top + tall / 2.);
        for c in 0..per {
            let i = row * per + c;
            let left = d.px(x + c as f32 * each);
            let on_page = shown.as_ref().is_some_and(|r| r.contains(&i));
            let back = match (i < length, on_page) {
                (false, _) => WELL,
                (_, true) => RAISED,
                _ if i / 4 % 2 == 0 => PANEL,
                _ => BASE,
            };
            d.rect(left, top, each, tall, 0., back);
            if i >= length {
                continue;
            }
            let s: Step = n.device.step(i);
            let middle = mid - s.pitch as f32 / 24. * tall * 0.36;
            let half = (s.velocity as f32 / 200. * tall * 0.3).max(1.);
            let wide = ((each - 2.) * (s.gate as f32 / 100.).min(1.)).max(1.5);
            let c = if s.velocity == 0 {
                FAINT
            } else {
                mix(BASE, accent, 0.25 + 0.75 * s.chance as f32 / 100.)
            };
            if s.skip {
                // Only its place is there.
                d.rect(left + 1., mid - 1., each - 2., 3., 0., HOT);
            } else {
                d.rect(left + 1., middle - half, wide, half * 2., 0., c);
            }
            // On the pattern page a step here is the control beside it.
            if on_page {
                d.hit(Action::Tool(4 + i % STEPS), left, top, each, tall);
            }
        }
        d.rect(x, mid, w, 1., 0., RULE);
    }
}

const NAMES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];
fn map(d: &mut Draw<'_>, n: &NoteDevice<'_>, (x, y, w, h): Area, accent: u32) {
    let (root, n) = (root_of(n.device, n.key).unwrap_or(0), n.device);
    let each = w / 12.;
    let at = |i: usize| x + each * (i as f32 + 0.5);
    let (top, low) = (y + 10., y + h - 12.);
    for i in 0..12 {
        let name = NAMES[(i + root as usize) % 12];
        let to = n.get(i) as usize;
        if to < 12 {
            let own = to == i;
            let c = if own { FAINT } else { accent };
            d.line(
                at(i),
                low - 10.,
                at(to),
                top + 10.,
                if own { 1. } else { 2. },
                c,
            );
        }
        d.center(at(i), top, 10., name, MID);
        d.center(at(i), low, 10., name, if to < 12 { TEXT } else { FAINT });
        if to == 12 {
            d.rect(at(i) - 5., low - 18., 10., 2., 0., HOT);
        }
    }
}

/// How far each key of an octave is from its equal place.
fn tuning(d: &mut Draw<'_>, n: &NoteDevice<'_>, (x, y, w, h): Area, accent: u32) {
    let (own, n) = (root_of(n.device, n.key), n.device);
    let root = own.map_or(n.get(1) as i32, i32::from);
    let root = 60 + root - if root > 6 { 12 } else { 0 };
    let off = |i: i32| {
        let key = (root + i).clamp(0, 127) as u8;
        (pitch_from(n, key, own) - key as i64 * 100_000) as f32 / 1000.
    };
    let all: Vec<f32> = (0..=12).map(off).collect();
    let most = all.iter().fold(20f32, |a, c| a.max(c.abs())) * 1.15;
    let mid = d.py(y + (h - 16.) / 2.);
    let half = (h - 16.) / 2. - 8.;
    let each = w / 13.;
    d.rect(x, mid, w, 1., 0., FAINT);
    for (i, cents) in all.iter().enumerate() {
        let left = d.px(x + each * i as f32 + 2.);
        let high = cents / most * half;
        let (top, tall) = if high >= 0. {
            (mid - high, high)
        } else {
            (mid, -high)
        };
        d.rect(left, top, each - 4., tall.max(1.), 0., accent);
        let class = (root + i as i32).rem_euclid(12) as usize;
        d.center(
            x + each * (i as f32 + 0.5),
            y + h - 6.,
            9.,
            NAMES[class],
            MID,
        );
        if each > 22. {
            let ty = if high >= 0. {
                mid - high - 7.
            } else {
                mid - high + 8.
            };
            let text = match cents.round() {
                0. => "0".into(),
                c => told!("{c:+}", c),
            };
            d.center(x + each * (i as f32 + 0.5), ty, 9., &text, TEXT);
        }
    }
    if let Some(s) = n.scale.as_ref().filter(|_| n.get(0) == 7) {
        let text = told!("{steps} notes", steps = s.steps.len());
        d.right(x + w, y + 2., 10., &text, MID);
    }
}

/// A delayed note with its repeats.
fn copies(d: &mut Draw<'_>, n: &NoteDevice<'_>, area: Area, accent: u32) {
    let q = |i: usize| n.device.get(i);
    let one = if q(0) == 0 {
        (RATES[q(1) as usize].0 as i64 * SUB) as f64
    } else {
        q(2) as f64 * n.bpm.f64() * PPQ_TIME as f64 / 60_000.
    };
    let hit = |at: f64, level: f32| Hit {
        at,
        gap: one,
        level,
        pan: 0.,
        pitch: 0,
        place: (0., 0.),
    };
    let mut list = vec![hit(0., if q(6) != 0 { 1. } else { 0.02 })];
    let fall = q(4) as f32 / 100.;
    list.extend((0..=q(3)).map(|k| hit(one * (k as f64 + 1.), fall.powi(k as i32))));
    strikes(d, n, &list, area, accent);
}

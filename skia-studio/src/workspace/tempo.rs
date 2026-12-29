// SPDX-License-Identifier: GPL-3.0-or-later
//! Tempo and meter: the lane between the ruler and the tracks, and the two
//! values in the transport.
use super::{curve::Envelope, *};
use crate::studio::{
    pace::{Part, STRIP},
    strands::{self as lanes, Part as Strand},
};

pub(super) fn describe(part: Part) -> &'static str {
    match part {
        Part::Graph => {
            "Click adds a tempo point, drag moves it, Ctrl+drag by hundredths, right-click removes it"
        }
        Part::Strip => "Double-click adds a meter change at this bar",
        Part::Meter(_) => "Click changes this meter, dragging moves it to another bar, right-click removes it",
        Part::Head => "Show the tempo curve with all of its keys, right-click hides this lane",
        Part::Speed => "Click taps the tempo, drag or wheel changes it, right-click types it",
        Part::Signature => "Click changes the meter, right-click changes it from this bar on",
    }
}

/// Clearance for points at the edges of the graph.
const EDGE_ROOM: f32 = 6.;

/// The lane: meters at their bar lines, and the tempo curve below them.
pub(super) fn lane(d: &mut Draw<'_>, v: &View<'_>, axis: &Axis, sections: &[Section], y: f32) {
    let t = v.tempo;
    let x = axis.x - HEAD;
    head(d, v, x, y);
    let end = axis.x + axis.w;
    // Meters.
    let strip = Action::Tempo(Part::Strip);
    let hot = heat(v, strip);
    d.rect(
        axis.x,
        y,
        axis.w,
        STRIP,
        0.,
        mix(HEAD_CORNER, LIFT, hot * 0.04),
    );
    d.rect(axis.x, y + STRIP - 1., axis.w, 1., 0., INK);
    d.hit(strip, axis.x, y, axis.w, STRIP);
    d.clip(axis.x, y, axis.w, STRIP);
    let first = t
        .meters
        .iter()
        .rposition(|m| m.0 as f64 <= axis.start)
        .unwrap_or(0);
    for (i, (at, name)) in t.meters.iter().enumerate().skip(first) {
        let place = d.px(axis.at(*at as f64));
        if place > end {
            break;
        }
        let next = t.meters.get(i + 1).map_or(end, |n| axis.at(n.0 as f64));
        // The one that began out of view stays readable at the edge.
        let x = place.max(axis.x);
        let label = fit(d, name, 10., (next - x - 12.).max(0.));
        let w = match label.is_empty() {
            true => 7.,
            false => d.measure(&label, 10.) + 12.,
        };
        let a = Action::Tempo(Part::Meter(i as u16));
        let hot = heat(v, a);
        let on = v.cursor >= *at && t.meters.get(i + 1).is_none_or(|n| v.cursor < n.0);
        let face = mix(if on { FIELD_ON } else { FIELD }, LIFT, hot * 0.2);
        d.rect(x, y + 1., w, STRIP - 3., 2., face);
        if place >= axis.x {
            d.rect(x, y + 1., 2., STRIP - 1., 0., if on { TEXT } else { MID });
        }
        d.text(x + 6., y + 7., 10., &label, if on { TEXT } else { MID });
        d.hit(a, x, y, w, STRIP - 1.);
    }
    d.restore();

    // Tempo.
    let (top, tall) = (y + STRIP, t.height() - STRIP);
    if tall < 8. {
        return;
    }
    let graph = Action::Tempo(Part::Graph);
    let hot = heat(v, graph);
    d.rect(axis.x, top, axis.w, tall, 0., WELL);
    d.clip(axis.x, top, axis.w, tall);
    grid(d, axis, sections, top, tall);
    let e = Envelope {
        points: &t.points,
        rest: 0.,
        y: top + EDGE_ROOM,
        h: (tall - 2. * EDGE_ROOM).max(1.),
        range: t.range,
        map: Some(sections),
    };
    let line = e.trace(axis, d.sx);
    let bright = mix(COOL_BLUE, LIFT, hot * 0.25);
    d.path(&line, 4., INK);
    d.path(&line, 1.8, bright);
    let mut clear = axis.x + 4.;
    let seen = e.seen(axis);
    let near = |a: usize, b: usize| axis.px((seen[b].at - seen[a].at) as f64) < 7.;
    for (n, p) in seen.iter().enumerate() {
        let (px, py) = (axis.at(p.at as f64), e.at(p.value));
        let chosen = t.selected.contains(&p.at);
        let crowded = n > 0 && near(n - 1, n) && (n + 1 == seen.len() || near(n, n + 1));
        if crowded && !chosen {
            continue;
        }
        d.circle(px, py, if chosen { 6. } else { 5. }, INK);
        d.circle(
            px,
            py,
            if chosen { 5. } else { 3.8 },
            if chosen { TEXT } else { bright },
        );
        if !chosen {
            d.circle(px, py, 1.8, INK);
        }
        // The tempo beside the point, on the side of it that has more room.
        let name = Bpm::neat(auto::song::plain(p.value)).to_string();
        let w = d.measure(&name, 10.);
        let left = px + 8.;
        let last = seen.get(n + 1).map_or(end, |q| axis.at(q.at as f64) - 6.);
        if left >= clear && left + w <= last {
            let above = py - top > tall / 2.;
            let ty = if above { py - 8. } else { py + 9. };
            d.text(left, ty.clamp(top + 7., top + tall - 7.), 10., &name, TEXT);
            clear = left + w + 6.;
        }
    }
    let mut all = v.arrange.strands.seen.iter().enumerate();
    if let Some(s) = all.find(|s| s.1.place.param == auto::Param::Tempo) {
        strands::working(d, v, axis, &e, s, top);
    }
    d.restore();
    d.rect(axis.x, top + tall - 1., axis.w, 1., 0., INK);
    d.hit(graph, axis.x, e.y - EDGE_ROOM + 1., axis.w, tall - 2.);
}
/// Beside the lane: what it is, and the tempo at the playhead.
fn head(d: &mut Draw<'_>, v: &View<'_>, x: f32, y: f32) {
    let a = Action::Tempo(Part::Head);
    let hot = heat(v, a);
    let all = v.tempo.height();
    d.rect(x, y, HEAD, all, 0., mix(PANEL, LIFT, hot * 0.05));
    d.rect(x, y + all - 1., HEAD, 1., 0., INK);
    d.hit(a, x, y, HEAD, all);
    let l = &v.arrange.strands;
    let seen = l
        .seen
        .iter()
        .position(|s| s.place.param == auto::Param::Tempo);
    if l.at.as_ref().is_some_and(|p| p.param == auto::Param::Tempo) && v.studio.strands_ready() {
        d.rect(x, y, 6., all - 1., 0., TEXT);
    }
    let s = v.session.section(v.cursor);
    if let Some(n) = seen {
        // Folded, the meters are left.
        let fold = Action::Arrange(crate::studio::arrange::Part::Strand(Strand::Fold(n as u16)));
        let ink = mix(MID, TEXT, heat(v, fold) * 2.);
        strands::triangle(d, x + 15., y + 8., l.seen[n].folded, ink);
        d.hit(fold, x + 6., y, 18., 16.);
    }
    d.text(x + 25., y + 8., 10., "Meter", DIM);
    d.right(x + HEAD - 10., y + 8., 10., &s.signature(), MID);
    if let Some(n) = seen {
        let edge = Action::Arrange(crate::studio::arrange::Part::Strand(Strand::Edge(n as u16)));
        let hot = heat(v, edge);
        if hot > 0. {
            d.rect(x, y + all - 3., HEAD, 3., 0., mix(FAINT, TEXT, hot));
        }
        d.hit(edge, x, y + all - 4., HEAD, 5.);
    }
    if all < STRIP + 8. {
        return;
    }
    let mid = y + STRIP + (all - STRIP).min(lanes::TEMPO) / 2.;
    d.text(x + 12., mid - 7., 11., "Tempo", TEXT);
    let now = Bpm::neat(s.speed(v.cursor as f64));
    let moves = match s.steady() {
        true => "Steady",
        false if s.to > s.bpm => "Speeds up",
        false => "Slows down",
    };
    d.text(x + 12., mid + 8., 10., moves, DIM);
    d.right(x + HEAD - 10., mid - 7., 12., &now.to_string(), TEXT);
    d.right(x + HEAD - 10., mid + 8., 10., "BPM", DIM);
}

/// Tempo and meter in the transport, from `x` on.
pub(super) fn values(d: &mut Draw<'_>, v: &View<'_>, x: f32) {
    let now = v.session.section(v.cursor);
    let (speed, meter) = (Action::Tempo(Part::Speed), Action::Tempo(Part::Signature));
    let (hot, near) = (heat(v, speed), heat(v, meter));
    if hot > 0. {
        d.rect(x + 3., 9., 66., 19., 3., mix(WELL, FAINT, hot));
    }
    if near > 0. {
        d.rect(x + 32., 29., 37., 14., 3., mix(WELL, FAINT, near));
    }
    let bpm = match (v.tempo.speed, v.tempo.followed) {
        (Some(held), _) => held,
        (None, Some(other)) => Bpm::neat(other),
        _ => Bpm::neat(now.speed(v.cursor as f64)),
    };
    // Six digits still fit beside the edge.
    let bpm = bpm.to_string();
    let size = if bpm.len() > 5 { 12. } else { 13. };
    let ink = if v.tempo.followed.is_some() {
        HOT
    } else {
        TEXT
    };
    d.text(x + 9., 19., size, &bpm, ink);
    let name = match (v.tempo.followed.is_some(), hot > 0.) {
        (true, _) => "Ext",
        (_, true) => "Tap",
        _ => "BPM",
    };
    d.text(x + 9., 36., 10., name, DIM);
    d.right(
        x + 66.,
        36.,
        11.,
        &now.signature(),
        if near > 0. { TEXT } else { MID },
    );
    d.hit(speed, x, 29., 32., 14.);
    d.hit(speed, x, 7., 72., 22.);
    d.hit(meter, x + 32., 29., 40., 14.);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::{
        tempo::{frame, parts, Meter, Point},
        Session,
    };
    /// Sections begin on whole frames, their bars mostly between two.
    #[test]
    fn every_bar_has_its_line_wherever_tempo_and_meter_change() {
        let mut s = Session::default();
        let point = |beat, bpm: f64, ramp| Point {
            at: parts(beat),
            bpm: bpm.into(),
            ramp,
        };
        let meter = |beat, over, under| Meter {
            at: parts(beat),
            over,
            under,
        };
        s.retime(
            &[
                point(0., 96.5, true),
                point(8., 140.25, false),
                point(17., 61.3, true),
            ],
            &[meter(0., 4, 4), meter(16., 7, 8), meter(33.5, 5, 4)],
        )
        .unwrap();
        let map = s.sections();
        let axis = Axis {
            x: 0.,
            w: 1_000.,
            start: 0.,
            span: frame(&map, 40.) as f64,
        };
        let mut bars = vec![];
        lines(&axis, &map, |i, l| {
            if l.beat % l.bar == 0. {
                bars.push((map[i].bar + l.beat as u64 / map[i].meter as u64, l.x));
            }
        });
        let own = [0., 4., 8., 12., 16., 19.5, 23., 26.5, 30., 33.5, 38.5];
        let numbers: Vec<_> = bars.iter().map(|b| b.0).collect();
        assert_eq!(numbers, (1..=own.len() as u64).collect::<Vec<_>>());
        for (bar, beat) in bars.iter().zip(own) {
            let x = axis.at(frame(&map, beat) as f64);
            assert!((bar.1 - x).abs() < 0.1, "bar {} {x}", bar.0);
        }
    }
}

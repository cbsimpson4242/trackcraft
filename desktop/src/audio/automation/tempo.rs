// SPDX-License-Identifier: GPL-3.0-or-later
//! The tempo of the whole project as a parameter. Its address is `SONG` with
//! `Param::Tempo`. What it moves is the tempo map: the points of the curve are
//! the points of the map, so there is no line that would be read while playing.
use super::*;
use crate::session::tempo::{self, beat_of, parts, snapped, Bpm};

/// The project itself. No bus has this identifier.
pub const SONG: Owner = Owner::Bus(0);
const MIN: f64 = 20.;
const MAX: f64 = 666.;
/// Even steps sound even, and slow tempos are not all at the bottom.
pub(super) const SCALE: Scale = range(MIN, MAX, Taper::Log, Unit::Tempo);

pub(super) fn info() -> Info {
    Info {
        group: "Song".into(),
        name: "Tempo".into(),
        scale: SCALE,
    }
}
pub fn norm(bpm: f64) -> f32 {
    SCALE.norm(bpm)
}
pub fn plain(norm: f32) -> f64 {
    SCALE.plain(norm)
}
/// Every point of the map. A ramp that ends in a jump has two at its end, of
/// which the first is shown a frame early.
pub(super) fn points(s: &Session) -> Vec<Point> {
    let map = s.sections();
    let all = s.points();
    let mut out: Vec<Point> = Vec::with_capacity(all.len());
    for (i, p) in all.iter().enumerate() {
        let mut at = tempo::frame(&map, beat_of(p.at));
        if all.get(i + 1).is_some_and(|q| q.at == p.at) {
            at = at.saturating_sub(1);
        }
        if let Some(last) = out.last() {
            at = at.max(last.at + 1);
        }
        let shape = if p.ramp { Shape::Linear } else { Shape::Hold };
        out.push(Point::new(at, norm(p.bpm.f64()), shape));
    }
    out
}
/// The points of the map for a curve as it is edited, over the time of `s`.
/// Those that have not moved keep their exact place and tempo.
pub fn mapped(s: &Session, curve: &[Point]) -> Vec<tempo::Point> {
    let (shown, own) = (points(s), s.points());
    let map = s.sections();
    let place = |at: u64| match shown.iter().position(|p| p.at == at) {
        Some(i) => own[i].at,
        None => parts(snapped(&map, at as i64)),
    };
    let speed = |p: &Point| {
        let same = |q: &Point| q.value == p.value;
        let here = shown.iter().position(|q| q.at == p.at && same(q));
        match here.or_else(|| shown.iter().position(same)) {
            Some(i) => own[i].bpm,
            None => Bpm::neat(plain(p.value)),
        }
    };
    let mut out: Vec<_> = curve
        .iter()
        .map(|p| tempo::Point {
            at: place(p.at),
            bpm: speed(p),
            ramp: p.shape != Shape::Hold,
        })
        .collect();
    match out.first().copied() {
        // The tempo before the first point is that of the point.
        Some(p) if p.at > 0 => out.insert(
            0,
            tempo::Point {
                at: 0,
                ramp: false,
                ..p
            },
        ),
        None => out.push(tempo::Point {
            at: 0,
            bpm: s.bpm,
            ramp: false,
        }),
        _ => {}
    }
    out
}
pub(super) fn store(s: &mut Session, curve: &[Point]) -> Result<()> {
    let points = mapped(s, curve);
    s.retime(&points, &s.meters())?;
    Ok(())
}
pub(super) fn read(s: &Session) -> f32 {
    norm(s.bpm.f64())
}
/// The knob is the tempo at the start.
pub(super) fn write(s: &mut Session, value: f32) -> Result<()> {
    s.set_bpm(0, Bpm::neat(plain(value)))?;
    Ok(())
}
/// Its value at a frame, along the map.
pub fn at(s: &Session, frame: u64) -> f32 {
    norm(s.section(frame).speed(frame as f64))
}

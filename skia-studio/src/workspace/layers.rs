// SPDX-License-Identifier: GPL-3.0-or-later
//! The clips that lie on the piano roll together: their list beside the notes,
//! the lanes of their drums, and the sound of audio clips above the notes.
use super::*;
use crate::studio::{
    clips::{Layer, Switch},
    roll::{
        deck::{Lane, LANES},
        Area, Frame, Roll,
    },
    tools::Part,
};

const LINE: f32 = 17.;
/// Height of the sound above the notes.
pub(super) const SOUND: f32 = 28.;

/// The colours of the notes on the roll, with what stands for each track.
pub(super) struct Inks<'a> {
    roll: &'a Roll,
    own: Ink<'a>,
    /// By the numbers of the clips less one.
    layers: Vec<Ink<'a>>,
}
impl<'a> Inks<'a> {
    pub fn new(v: &View<'a>, c: u32) -> Self {
        let tint = v.studio.note_look().tint;
        let track = |i: usize| v.session.tracks.get(i);
        let cards = v.roll.deck().cards.iter();
        Self {
            roll: v.roll,
            own: Ink::new(tint, track(v.selected), c),
            layers: cards
                .map(|k| Ink::new(tint, track(k.track), hue(v, k.track)))
                .collect(),
        }
    }
    /// What colours a note, and the note with the key that it has there.
    pub fn at(&self, n: &Note) -> (&Ink<'a>, Note) {
        let card = usize::from(n.ops.layer).checked_sub(1);
        let ink = card.and_then(|i| self.layers.get(i));
        let key = self.roll.deck().real(n.key);
        (ink.unwrap_or(&self.own), Note { key, ..*n })
    }
    /// The colour of a note. That of its track, if there are several.
    pub fn of(&self, n: &Note) -> u32 {
        let (ink, n) = self.at(n);
        ink.of(&n)
    }
}
/// The lane at a row, if it is one.
pub(super) fn lane(roll: &Roll, row: i32) -> Option<&Lane> {
    roll.deck().lane(u8::try_from(row).ok()?)
}
/// The names of the lanes in place of keys.
pub(super) fn names(d: &mut Draw<'_>, v: &View<'_>, f: &Frame, (x, w): (f32, f32)) {
    let uy = d.unit().1;
    let sounding = v.roll.lane_sounding();
    let pointed = v.roll.point.map(|p| p.1);
    let mut before = None;
    for row in f.lines() {
        let Some(l) = lane(v.roll, row) else { continue };
        let (y, c) = (f.y(row), hue(v, l.track));
        let top = d.py(y);
        let h = (d.py(y + f.row) - top - if f.row >= 8. { uy } else { 0. }).max(uy);
        let mut face = mix(DRUM_KEY, c, 0.25);
        if sounding == Some(row as u8) {
            face = mix(c, LIFT, 0.35);
        } else if pointed == Some(row as u8) {
            face = mix(face, c, 0.45);
        }
        d.rect(x, top, w, h, 0., face);
        d.rect(x, top, 3., h, 0., c);
        if f.row >= 9. {
            let label = fit(d, &l.name, 9., w - 10.);
            d.right(x + w - 3., y + f.row / 2., 9., &label, ink_on(face));
        }
        // A line where the drums of another track, or the keys, begin.
        if before.is_some_and(|t| t != l.track) || row == i32::from(LANES) {
            d.rect(x, d.py(y + f.row) - uy, w, uy, 0., MID);
        }
        before = Some(l.track);
    }
}
fn eye(d: &mut Draw<'_>, x: f32, y: f32, open: bool, c: u32) {
    if open {
        let top = [
            (x - 5.5, y),
            (x - 2.5, y - 3.),
            (x + 2.5, y - 3.),
            (x + 5.5, y),
        ];
        let low = [
            (x - 5.5, y),
            (x - 2.5, y + 3.),
            (x + 2.5, y + 3.),
            (x + 5.5, y),
        ];
        d.path(&top, 1.3, c);
        d.path(&low, 1.3, c);
        d.circle(x, y, 1.6, c);
    } else {
        d.path(&[(x - 5.5, y), (x, y + 2.5), (x + 5.5, y)], 1.3, c);
    }
}
fn lock(d: &mut Draw<'_>, x: f32, y: f32, shut: bool, c: u32) {
    let side = if shut { 0. } else { 3. };
    d.path(
        &[
            (x - 2.5 + side, y),
            (x - 2.5 + side, y - 4.),
            (x + 2.5 + side, y - 4.),
            (x + 2.5 + side, y),
        ],
        1.3,
        c,
    );
    d.rect(x - 4., y - 0.5, 8., 5., 1., c);
}
/// The list of layers. `foot` is where the room for it ends.
pub(super) fn list(d: &mut Draw<'_>, v: &View<'_>, (x, y, w): (f32, f32, f32), foot: f32) {
    let all = v.studio.layer_list();
    let own = v.studio.layer_active().unwrap_or(0);
    let fits = (((foot - y) / LINE).floor() as usize).max(1);
    let last = all.len().saturating_sub(fits);
    let first = own.saturating_sub(fits / 2).min(last);
    for (n, (i, l)) in all.iter().enumerate().skip(first).take(fits).enumerate() {
        row(d, v, (i, l, i == own), (x, y + n as f32 * LINE, w));
    }
}
fn row(
    d: &mut Draw<'_>,
    v: &View<'_>,
    (i, l, own): (usize, &Layer, bool),
    (x, y, w): (f32, f32, f32),
) {
    let hit = |s| Action::Hand(Part::Layer(i as u8, s));
    let whole = hit(Switch::Active);
    let mid = y + LINE / 2.;
    let hot = heat(v, whole);
    if own || hot > 0. {
        let back = mix(PANEL, ROW_ON, if own { 1. } else { hot });
        d.rect(x - 3., y, w + 6., LINE - 1., 2., back);
    }
    if own {
        d.rect(x - 3., y + 2., 2., LINE - 5., 0., HOT);
    }
    let c = hue(v, l.track);
    let faint = l.hidden || l.locked;
    d.rect(
        x + 2.,
        mid - 4.,
        8.,
        8.,
        2.,
        if faint { mix(PANEL, c, 0.45) } else { c },
    );
    let name = v.studio.layer_name(i);
    let name = fit(d, &name, 11., w - 50.);
    let ink = match (own, faint) {
        (_, true) => FAINT,
        (true, _) => TEXT,
        _ => MID,
    };
    if own {
        d.bold(x + 14., mid, 11., &name, ink);
    } else {
        d.text(x + 14., mid, 11., &name, ink);
    }
    d.hit(whole, x - 3., y, w - 32., LINE);
    let (a, at) = (hit(Switch::Eye), x + w - 25.);
    let ink = |on: bool, a: Action| mix(if on { TEXT } else { FAINT }, HOT, heat(v, a));
    eye(d, at, mid, !l.hidden, ink(!l.hidden, a));
    d.hit(a, at - 8., y, 16., LINE);
    if l.sound {
        return;
    }
    let (a, at) = (hit(Switch::Lock), x + w - 8.);
    let c = if l.locked { HOT } else { ink(false, a) };
    lock(d, at, mid, l.locked, c);
    d.hit(a, at - 8., y, 16., LINE);
}
/// What selected audio clips sound like, along the notes. Beats lie where the
/// roll has them, so the wave bends with the tempo.
pub(super) fn sounds(d: &mut Draw<'_>, v: &View<'_>, f: &Frame, a: Area) {
    let map = v.session.sections();
    let all = v.studio.layer_sounds();
    d.clip(a.x, a.y, a.w, a.h);
    d.rect(a.x, a.y, a.w, a.h, 0., LANE);
    let frame =
        |x: f32| crate::session::tempo::frame(&map, f.tick(x).max(0.) / crate::session::PPQ as f64);
    // Straight pieces are enough: short ones where the tempo moves.
    let piece = if map.len() > 1 { 24. } else { a.w };
    let mut l = a.x.max(f.x(0.));
    while l < a.x + a.w {
        let r = (l + piece).min(a.x + a.w);
        let (from, to) = (frame(l), frame(r));
        let axis = Axis {
            x: l,
            w: r - l,
            start: from as f64,
            span: (to.max(from + 1) - from) as f64,
        };
        for &(i, j) in &all {
            let t = &v.session.tracks[i];
            let c = &t.lane.clips[j];
            let (p, q) = (
                axis.at(c.start as f64).max(l),
                axis.at(c.end() as f64).min(r),
            );
            if q > p {
                let ink = clip_hue(v, i, c);
                d.wash(p, a.y, q - p, a.h, ink, 26);
                waveform(d, &axis, t, c, (p, q), a.y + 2., a.h - 4., ink, false);
            }
        }
        l = r;
    }
    d.restore();
    let names = all.iter().map(|c| v.session.tracks[c.0].lane.name.as_str());
    let mut names: Vec<_> = names.collect();
    names.dedup();
    let label = fit(d, &names.join(", "), 9., 48.);
    d.text(14., a.y + a.h / 2., 9., &label, MID);
}

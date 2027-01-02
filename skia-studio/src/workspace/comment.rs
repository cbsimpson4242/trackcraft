// SPDX-License-Identifier: GPL-3.0-or-later
//! The field that comments are written in, and the card that shows one beside
//! whatever the pointer is on. The text itself is in `studio/comment.rs`.
use super::*;
use crate::session::launcher::sweeps::Rail;
use crate::{
    bridge::Spot,
    studio::comment::{brief, Writing, LINE, PAD},
};

const SIZE: f32 = 12.;

pub(super) fn draw(d: &mut Draw<'_>, v: &View<'_>, w: f32, h: f32) {
    let Some(text) = &v.desk.comment else {
        tip(d, v, w, h);
        return;
    };
    entry::cover(d, w, h, 60);
    let pw = (w - 80.).min(620.);
    let ph = (h - 2. * TOP - 40.).clamp(180., 380.);
    let (x, y) = (d.px((w - pw) / 2.), d.py(TOP + 40.));
    entry::panel(d, x, y, pw, ph);
    let title = fit_bold(d, &text.title, 13., pw - 32.);
    d.bold(x + 16., y + 22., 13., &title, TEXT);
    let (fx, fy, fw) = (d.px(x + 14.), d.py(y + 38.), pw - 28.);
    // Whole lines only.
    let shown = ((ph - 38. - 50. - 2. * PAD) / LINE).floor().max(1.);
    let fh = shown * LINE + 2. * PAD;
    d.bezel(fx, fy, fw, fh, 4., MID, WELL);
    field(d, text, fx, fy, fw, shown as usize);
    d.hit(Action::Overlay(Spot::Field), fx, fy, fw, fh);
    let by = y + ph - 38.;
    let left = crate::session::range::Info::LONGEST.saturating_sub(text.text.chars().count());
    let note = match left {
        ..=200 => told!("Room for {left} more characters", left),
        _ => say("Enter begins a new line, Ctrl+Enter keeps the comment").into(),
    };
    let note = fit(d, &note, 11., pw - 14. - 226. - 26.);
    d.text(x + 16., by + 13., 11., &note, MID);
    let right = x + pw - 14.;
    entry::press(d, v, 0, right - 216., by, 124., "Keep  Ctrl+Enter", false);
    entry::press(d, v, 1, right - 82., by, 82., "Esc", false);
}
fn field(d: &mut Draw<'_>, t: &Writing, x: f32, y: f32, w: f32, shown: usize) {
    let room = w - 2. * PAD - 8.;
    // The lines are measured before anything is drawn with them.
    let lines = {
        let d: &Draw<'_> = d;
        t.lines(room, &|s| d.measure(own(s), SIZE))
    };
    let here = Writing::line_of(&lines, t.at);
    let last = lines.len().saturating_sub(shown);
    let mut top = t.top.get().min(last);
    if t.follow.get() {
        top = top.min(here).max((here + 1).saturating_sub(shown));
    }
    t.top.set(top);
    let (a, b) = t.selection();
    let (tx, ty) = (x + PAD, y + PAD);
    for (n, line) in lines.iter().enumerate().skip(top).take(shown) {
        let ly = d.py(ty + (n - top) as f32 * LINE);
        let at = |place: usize| {
            let k = line.marks.partition_point(|m| m.0 < place);
            line.marks.get(k).or(line.marks.last()).map_or(0., |m| m.1)
        };
        // A selection that goes on shows a little of the break as well.
        let ends = lines.get(n + 1).map_or(line.to + 1, |next| next.from);
        if a < b && a < ends && b > line.from {
            let from = at(a.max(line.from));
            let more = if b >= ends && b > line.to { 5. } else { 0. };
            let to = at(b.min(line.to)) + more;
            let (sx, ex) = (d.px(tx + from), d.px(tx + to));
            d.rect(sx, ly, ex - sx, LINE, 0., PICKED);
        }
        let text = &t.text[line.from..line.to];
        d.text(tx, ly + LINE / 2., SIZE, own(text), TEXT);
        if n == here {
            let cx = d.px(tx + at(t.at));
            d.caret(cx, ly + 1., LINE - 2.);
        }
    }
    if lines.len() > shown {
        let (all, h) = (lines.len() as f32, shown as f32 * LINE);
        let (bx, size) = (x + w - 8., (shown as f32 / all * h).max(16.));
        let from = top as f32 / last.max(1) as f32 * (h - size);
        d.rect(bx, ty, 4., h, 2., RULE);
        d.rect(bx, ty + from, 4., size, 2., FAINT);
    }
}

/// The comment of whatever this part draws.
fn about(v: &View<'_>, a: Action) -> Option<String> {
    use crate::studio::{arrange, inspector, launch, mixer as desk};
    let s = v.session;
    let track = |i: usize| Some(&s.tracks.get(i)?.lane.comment);
    let folder = |k: usize| Some(&s.routing.bus(s.folders.get(k)?.bus)?.comment);
    let strip = |n: u16| match v.mixer.strips.get(n as usize)?.lane {
        desk::Lane::Track(i) => track(i),
        desk::Lane::Folder(_, id) | desk::Lane::Bus(id) => Some(&s.routing.bus(id)?.comment),
        _ => None,
    };
    let found = match a {
        Action::Select(i) => track(i),
        Action::Clip(i, j) => Some(&s.tracks.get(i)?.lane.clips.get(j)?.comment),
        Action::Arrange(arrange::Part::Folder(k)) => folder(k),
        Action::Arrange(arrange::Part::Flag(k)) => Some(&s.cues.get(k)?.comment),
        Action::Strip(desk::Part::Select(n)) => strip(n),
        Action::Strip(desk::Part::Master) => Some(&s.info.comments),
        Action::Grid(launch::Part::Label(i)) => track(i),
        Action::Grid(launch::Part::Cell(i, j) | launch::Part::Play(i, j)) => {
            match s.sweep(Rail::Track(i), j) {
                Some(x) => Some(&x.comment),
                None => Some(&s.tracks.get(i)?.lane.slot(j)?.comment),
            }
        }
        Action::Grid(launch::Part::Rail(id, j)) => Some(&s.sweep(Rail::Bus(id), j)?.comment),
        Action::Grid(launch::Part::Scene(j)) => Some(&s.launcher.scenes.get(j)?.comment),
        Action::Inspect(inspector::Part::Row(k)) => {
            let row = v.inspector.rows.get(k)?;
            let own = row.field == inspector::Field::Comment;
            let text = v.studio.comment_shown(row.section).filter(|_| own)?;
            return Some(text.to_string()).filter(|c| !brief(c).is_empty());
        }
        _ => None,
    };
    found.filter(|c| !brief(c).is_empty()).cloned()
}
/// A card with the comment under the pointer, below what it is about, or above
/// it where there is no room.
fn tip(d: &mut Draw<'_>, v: &View<'_>, w: f32, h: f32) {
    let covered = v.studio.overlay() || v.desk.entry.is_some() || v.active.is_some();
    let Some(a) = v.hover.filter(|_| !covered) else {
        return;
    };
    let Some(text) = about(v, a) else { return };
    let Some(hit) = d.hits.iter().rev().find(|x| x.action == a).copied() else {
        return;
    };
    const MOST: usize = 9;
    let probe = Writing::plain(text);
    let lines = {
        let d: &Draw<'_> = d;
        probe.lines(320., &|s| d.measure(own(s), 11.))
    };
    let count = lines.len().min(MOST);
    let ends = |l: &crate::studio::comment::Line| l.marks.last().map_or(0., |m| m.1);
    let tw = lines[..count].iter().map(ends).fold(40., f32::max);
    let (pw, ph) = (tw.ceil() + 18., count as f32 * 15. + 12.);
    let x = d.px((hit.x + 6.).min(w - pw - 6.).max(4.));
    let below = hit.y + hit.h + 4.;
    let y = if below + ph < h - FOOT {
        below
    } else {
        hit.y - ph - 4.
    };
    let y = d.py(y.max(4.));
    d.bezel(x - 1., y - 1., pw + 2., ph + 2., 5., INK, INK);
    d.bezel(x, y, pw, ph, 4., FRAME, PANEL);
    for (n, line) in lines[..count].iter().enumerate() {
        let more = n + 1 == count && lines.len() > count;
        let text = &probe.text[line.from..line.to];
        let text = if more { "…" } else { text };
        d.text(x + 9., y + 13.5 + n as f32 * 15., 11., own(text), TEXT);
    }
}
/// A comment beside a name, as far as there is room.
pub(super) fn beside(d: &mut Draw<'_>, text: &str, x: f32, cy: f32, room: f32, ink: u32) {
    let text = brief(text);
    if text.is_empty() || room < 40. {
        return;
    }
    let text = fit(d, own(text), 10., room);
    d.text(x, cy, 10., &text, ink);
}
/// The mark of something that has a comment, in its upper right corner.
pub(super) fn corner(d: &mut Draw<'_>, text: &str, right: f32, y: f32, ink: u32) {
    if !brief(text).is_empty() {
        let (x, y) = (d.px(right), d.py(y));
        d.poly(&[(x - 7., y), (x, y), (x, y + 7.)], ink);
    }
}

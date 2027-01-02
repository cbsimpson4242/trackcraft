// SPDX-License-Identifier: GPL-3.0-or-later
//! Strips of the stems view. Each has the place of a usual strip, with the
//! names of its members where that has inserts and sends. What they show is
//! made in `studio/stemview.rs`.
use super::*;
use crate::studio::stemview::{told, Group, REST};

pub(super) const EMPTY: &str = "Mark tracks, folders or buses with a stem type first";

/// What a part of such a strip does.
pub(super) fn describe(v: &View<'_>, part: Part) -> Option<&'static str> {
    let n = match part {
        Part::Select(n) | Part::Volume(n) | Part::Mute(n) => n,
        Part::Solo(n) | Part::Cue(n) | Part::Fold(n) | Part::Clip(n) => n,
        _ => return None,
    };
    v.mixer.group(n as usize)?;
    Some(match part {
        Part::Select(_) => "Select this stem type. Double-click opens or closes it",
        Part::Volume(_) => {
            "Trim of this type, behind the faders in it, which stay as they are. Right-click sets 0 dB. Alt+click automates"
        }
        Part::Mute(_) => "Mute everything of this type",
        Part::Solo(_) => "Hear only this type and other solos",
        Part::Cue(_) => "Hear everything of this type on the cue",
        Part::Fold(_) => "Show or hide the strips of this type",
        _ => "Highest peak of the whole type. Click clears the marks",
    })
}
/// The color of a type, which the lines above its strips have, too.
pub(super) fn accent(g: &Group) -> u32 {
    use crate::session::stemtypes::Type;
    match &g.of {
        None => SLATE,
        Some(t) => {
            let at = Type::ALL.iter().position(|x| x == t);
            tint(at.unwrap_or(Type::ALL.len()) as u32 + 1, 0)
        }
    }
}
fn triangle(d: &mut Draw<'_>, x: f32, y: f32, open: bool, ink: u32) {
    let (x, y) = (d.px(x), d.py(y));
    let points = match open {
        true => [(x - 5., y - 3.), (x + 5., y - 3.), (x, y + 5.)],
        false => [(x - 3., y - 5.), (x + 5., y), (x - 3., y + 5.)],
    };
    d.poly(&points, ink);
}

pub(super) fn strip(d: &mut Draw<'_>, v: &View<'_>, p: &Plan, n: usize, s: &Strip, x: f32) {
    let Some(g) = v.mixer.group(n) else { return };
    let (id, part, m) = (n as u16, Action::Strip, v.mixer);
    let on = m.at == n;
    let keys = on && v.studio.strips_keys();
    let (y, w, h, c) = (p.y, p.w, p.h, accent(g));
    plate(d, x, y, w, h, on, keys, c);
    d.hit(part(Part::Select(id)), x, y, w, h);
    let fold = part(Part::Fold(id));
    let ink = mix(MID, TEXT, heat(v, fold) * 2.);
    triangle(d, x + 13., y + 15., g.open, ink);
    // The whole of it is written below, where the fader of others is.
    let rest = s.lane == Lane::Stem(REST);
    let name = if rest { "No type" } else { &s.name };
    let name = fit_bold(d, name, 11., w - 28.);
    d.bold(x + 22., y + 15., 11., &name, TEXT);
    d.hit(fold, x + 3., y + 5., 19., 20.);
    let (ix, iw) = (x + 6., w - 12.);
    cost(d, ix, y + 24., iw, m.level(s.lane).load);
    let mut at = y + 27.;
    // The members, as many as fit. All of it opens the type.
    let lines = p.inserts + p.sends + p.knobs + usize::from(p.routes) + usize::from(p.groups) + usize::from(p.autos);
    let more = [(p.sends > 0, 3.), (p.knobs > 0, 3.), (p.routes, 4.), (p.autos, 1.)];
    let more: f32 = more.iter().filter(|m| m.0).map(|m| m.1).sum();
    let tall = lines as f32 * line_h() + more;
    let count = g.strips.len();
    if lines > 0 {
        let hidden = (count + 1).saturating_sub(lines);
        let label = format!("{count} strip{}", if count == 1 { "" } else { "s" });
        let hot = heat(v, fold);
        d.text(ix + 4., at + 7.5, 10., &label, mix(DIM, TEXT, hot));
        for k in 1..lines {
            let ly = at + k as f32 * line_h();
            // The last line has all that are left, as far as they fit.
            if hidden > 0 && k + 1 == lines {
                let left = g.strips[k - 1..].iter().filter_map(|i| m.strips.get(*i));
                let names: Vec<&str> = left.map(|s| &*s.name).collect();
                let text = fit(d, &names.join(", "), 10., iw - 8.);
                d.text(ix + 4., ly + 7.5, 10., &text, MID);
                break;
            }
            let Some(own) = g.strips.get(k - 1).and_then(|i| m.strips.get(*i)) else {
                break;
            };
            let ink = if own.off || own.mute { DIM } else { MID };
            let name = fit(d, &own.name, 10., iw - 8.);
            d.text(ix + 4., ly + 7.5, 10., &name, ink);
        }
        d.hit(fold, ix, at, iw, tall.max(line_h()));
    }
    at += tall;
    if s.lane == Lane::Stem(REST) {
        let mid = (at + y + h) / 2.;
        d.center(x + w / 2., mid - 8., 10., "Without a type", MID);
        d.center(x + w / 2., mid + 8., 10., "No group fader", DIM);
        return;
    }
    // Here is the pan of other strips. This one says that its fader is a trim.
    let py = at + pan_h() / 2. - 1.;
    d.text(ix + 4., py, 10., "Trim", DIM);
    let a = part(Part::Volume(id));
    let gain = v.studio.value_now(a).map_or(s.gain as f32, |x| x * 2.);
    d.right(x + w - 8., py, 10., &told(gain), TEXT);
    at += pan_h();
    let keys_y = y + h - key_h() - 7.;
    let level = m.level(s.lane);
    let (fy, fh) = match p.tall {
        true => more_of::tall::draw(d, v, n, &level, c, (x, at, w, keys_y - 4.)),
        false => {
            held(d, v, n, (x + w - 34., at, 28.), level);
            let (fy, fh) = (at + 29., (keys_y - at - 43.).max(24.));
            bars(d, v, x + w - 26., at + 18., fh + 22., level, c);
            (fy, fh)
        }
    };
    if keys {
        d.bezel(x + 27., fy - 12., 34., fh + 26., 4., TEXT, PANEL);
    }
    fader(d, v, a, x + 44., fy, fh, gain, 2., c);
    if let Some((sign, wants)) = v.studio.strip_sign(a) {
        more_of::fader_mark(d, x + 61., fy, fh, wants);
        more_of::lamp(d, x + 55., at + 8., sign);
    }
    let kw = (iw - 6.) / 3.;
    let solo = v.studio.solo_lit(s.solo, s.cue);
    for (k, (a, label, lit, accent)) in [
        (Part::Mute(id), "M", s.mute, RED),
        (Part::Solo(id), "S", solo, AMBER),
        (Part::Cue(id), "C", s.cue, AMBER),
    ]
    .into_iter()
    .enumerate()
    {
        let (a, kx) = (part(a), ix + k as f32 * (kw + 3.));
        key(d, kx, keys_y, kw, key_h(), lit, accent, heat(v, a));
        let ink = if lit { ON_AMBER } else { MID };
        d.center(kx + kw / 2., keys_y + key_h() / 2., 11., label, ink);
        d.hit(a, kx, keys_y - 1., kw, key_h() + 2.);
    }
}
/// The button on the master strip that changes over between the views.
pub(super) fn switch(d: &mut Draw<'_>, v: &View<'_>, x: f32, y: f32) {
    let a = Action::Strip(Part::Stems);
    let lit = v.mixer.stems.on;
    let hot = heat(v, a);
    key(d, x, y, 50., 18., lit, AMBER, hot);
    let ink = if lit { ON_AMBER } else { mix(MID, TEXT, hot) };
    d.center(x + 25., y + 9., 10., "Stems", ink);
    d.hit(a, x, y - 2., 50., 22.);
}

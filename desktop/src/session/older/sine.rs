// SPDX-License-Identifier: GPL-3.0-or-later
//! Tremolo and auto pan of a track: one slow sine that turns it down and moves
//! it aside, by amounts with automation. An LFO that is worked out for every
//! frame does the same to the gain and the pan of the track.
use super::*;
use crate::audio::{
    automation,
    modulation::{fine, Home, Kind, Modulator, Route, MAX_MODULATORS},
};

const PARTS: [Param; 2] = [Param::Tremolo, Param::AutoPan];

pub(super) fn uses(s: &Session, i: usize) -> bool {
    let l = &s.tracks[i].lane;
    l.depth != 0. || l.pan_depth != 0. || PARTS.iter().any(|p| named(s, i, p))
}
fn refusal(s: &Session, i: usize) -> Option<&'static str> {
    let l = &s.tracks[i].lane;
    let part = 0. ..=1.;
    if !part.contains(&l.depth) || !part.contains(&l.pan_depth) || l.period.is_nan() || l.period <= 0. {
        return Some("its amount is out of the usual range");
    }
    let aside = l.pan_depth != 0. || named(s, i, &Param::AutoPan);
    let list = &l.modulation.list;
    if list.len() >= MAX_MODULATORS {
        return Some("the track has as many modulators as fit");
    }
    let pans = |p: &Param| *p == Param::Pan;
    let moved = list.iter().flat_map(|m| &m.routes).any(|r| pans(&r.to));
    if aside && (moved || l.carried().iter().any(|p| pans(p.base()))) {
        return Some("another modulator moves the pan of the track as well");
    }
    PARTS.iter().find_map(|p| stuck(s, i, p))
}
/// The place of a length among those that an LFO can choose from.
pub(super) fn length(beats: f32) -> Option<f32> {
    let mut all = notefx::RATES.iter();
    let at = all.position(|r| r.0 as f32 / sequence::PPQ as f32 == beats)?;
    Some(at as f32)
}

pub(super) fn renew(s: &mut Session, i: usize, out: &mut Report) {
    if !uses(s, i) {
        return;
    }
    let name = s.tracks[i].lane.name.clone();
    let what = told!("Tremolo and auto pan of {name}", name);
    if let Some(why) = refusal(s, i) {
        return out.keep(what, say(why));
    }
    let turns = [0, 1].map(|k| {
        let l = &s.tracks[i].lane;
        [l.depth, l.pan_depth][k] != 0. || named(s, i, &PARTS[k])
    });
    let l = &mut s.tracks[i].lane;
    let mut m = Modulator::new(Kind::Lfo, Home::Track);
    m.name = match turns {
        [true, false] => "Tremolo",
        [false, _] => "Auto pan",
        _ => "Tremolo and pan",
    }
    .into();
    let mut set = |name: &str, v: f32| {
        if let Some(k) = m.kind.specs().iter().position(|x| x.name == name) {
            m.params[k] = v;
        }
    };
    set("Clock", 1.);
    match length(l.period) {
        Some(at) => set("Length", at),
        None => m.params[fine::OWN] = l.period,
    }
    m.params[fine::EVERY] = 1.;
    let route = |id, to, amount, down| Route {
        id,
        to,
        amount,
        on: true,
        output: 0,
        label: String::new(),
        around: false,
        down,
        eased: false,
    };
    if turns[0] {
        m.routes.push(route(1, Param::Gain, l.depth, true));
    }
    if turns[1] {
        // From one side to the other is twice as far as from the middle.
        m.routes.push(route(2, Param::Pan, l.pan_depth / 2., false));
    }
    let Ok(id) = l.modulation.add(m) else {
        return out.keep(what, say("the track has as many modulators as fit"));
    };
    (l.depth, l.pan_depth, l.period) = (0., 0., 1.);
    for (k, from) in PARTS.into_iter().enumerate().filter(|x| turns[x.0]) {
        let to = Param::Route {
            modulator: id,
            route: k as u16 + 1,
        };
        // An amount reaches from -100 % to 100 %.
        let part = [0.5, 0.25][k];
        shift(s, i, &Move { from, to, low: 0.5, part });
    }
    debug_assert!(automation::info(s, Owner::Track(i), &Param::Gain).is_some());
    let called = &s.tracks[i].lane.modulation.title(id);
    out.done.push(told!("{what}: the LFO “{called}” of the track", what, called));
}
/// The route that stands in for one of them.
pub(super) fn route(l: &Lane, down: bool) -> Option<Param> {
    let to = if down { Param::Gain } else { Param::Pan };
    let mut all = l.modulation.list.iter().filter(|m| m.kind == Kind::Lfo && m.param(fine::EVERY) >= 0.5);
    all.find_map(|m| {
        let r = m.routes.iter().find(|r| r.to == to && r.down == down)?;
        Some(Param::Route {
            modulator: m.id,
            route: r.id,
        })
    })
}

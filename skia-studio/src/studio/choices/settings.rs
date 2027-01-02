// SPDX-License-Identifier: GPL-3.0-or-later
//! Settings of devices, instruments and modulators that are one of a few named
//! things, and the other choices that several pages have in common.
use super::*;
use crate::session::{
    layers::{kind_name, KINDS},
    level::Fade,
};
use crate::session::notefx;
use crate::audio::{
    automation::{Layer, Scale},
    instruments, modular,
    sound::{catalog, Kind, Patch, Spec},
};

/// More steps than this are a number, whatever it is called.
const MOST: u32 = 400;

/// What a setting can be by name. None for numbers and for what is on or off.
pub(in crate::studio) fn names(scale: &Scale) -> Option<Vec<String>> {
    let n = scale.steps();
    if !(1..=MOST).contains(&n) || !scale.named() {
        return None;
    }
    let name = |i: u32| scale.show(i as f32 / n as f32);
    let all: Vec<String> = (0..=n).map(name).collect();
    let texts: Vec<&str> = all.iter().map(String::as_str).collect();
    (!switch(&texts)).then_some(all)
}
/// The value that is taken from the list of such a setting, from 0 to 1. None
/// where no list is asked for, and the setting goes on by its own steps.
pub(in crate::studio) fn asked(scale: &Scale, now: f32) -> Option<Result<f32>> {
    if !listing() {
        return None;
    }
    let all = names(scale)?;
    let n = all.len() - 1;
    let at = (now * n as f32).round() as usize;
    let to = choose(Some(at), n + 1, |i| all[i].as_str(), || Ok(at));
    Some(to.map(|i| i as f32 / n as f32))
}
/// One step of a setting of a device, or what is taken from its list.
pub(in crate::studio) fn setting(
    spec: &'static Spec,
    now: f32,
    d: i32,
    fine: bool,
) -> Result<f32> {
    match asked(&Scale::Sound(spec), spec.norm(now)) {
        Some(to) => to.map(|n| spec.land(n)),
        None => Ok(spec.step(now, d, fine)),
    }
}
/// Another kind of device, by families.
pub(in crate::studio) fn device(now: Kind, d: i32) -> Result<Kind> {
    let all = Kind::ALL;
    let mut order: Vec<usize> = (0..all.len()).collect();
    order.sort_by_key(|i| catalog::family(all[*i]));
    let place = |k: usize| order.iter().position(|i| *i == k);
    let at = all.iter().position(|k| *k == now).unwrap_or(0);
    let row = |i: usize| {
        let kind = all[order[i]];
        Row::new(catalog::title(kind)).within(catalog::FAMILIES[catalog::family(kind)].0)
    };
    let next = || {
        let to = (at as i64 + i64::from(d)).rem_euclid(all.len() as i64) as usize;
        place(to).context("This kind is gone")
    };
    Ok(all[order[choose(place(at), all.len(), row, next)?]])
}
/// Another kind of curve for a setting that takes several.
pub(in crate::studio) fn curve(
    now: Option<Layer>,
    why: impl Fn(Option<Layer>) -> Option<String>,
    step: impl FnOnce() -> Result<Option<Layer>>,
) -> Result<Option<Layer>> {
    let place = |k| KINDS.iter().position(|x| *x == k).unwrap_or(0);
    let row = |i: usize| {
        let k = KINDS[i];
        Row::new(kind_name(k)).refused(if k == now { None } else { why(k) })
    };
    let at = place(now);
    Ok(KINDS[choose(Some(at), KINDS.len(), row, || Ok(place(step()?)))?])
}
/// Another shape of a fade.
pub(in crate::studio) fn fade(now: Fade, d: i32) -> Result<Fade> {
    turn(&Fade::ALL, &now, d, |s| s.name())
}
/// Another device of a chain, by its place.
pub(in crate::studio) fn module(p: &Patch, now: usize, d: i32) -> Result<usize> {
    let name = |i: usize| {
        let m = p.module(i);
        m.map_or_else(String::new, |m| format!("{} {}", i + 1, m.title()))
    };
    pick(now, d, p.len(), name)
}
/// The same for an instrument.
pub(in crate::studio) fn voice(
    param: &'static instruments::Param,
    now: f32,
    d: i32,
    fine: bool,
) -> Result<f32> {
    let scale = Scale::Patch(param);
    match asked(&scale, param.norm(now)) {
        Some(to) => to.map(|n| param.plain(n)),
        None => Ok(param.turn(now, d, fine)),
    }
}
/// The same for a module of a patch.
pub(in crate::studio) fn node(spec: &'static modular::Spec, now: f32) -> Option<Result<f32>> {
    let to = asked(&Scale::Node(spec), spec.norm(now))?;
    Some(to.map(|n| spec.value(n)))
}
/// The same for a note effect.
pub(in crate::studio) fn notes(spec: &'static notefx::Spec, now: i16, d: i32) -> Result<i16> {
    if !listing() || !spec.named() {
        return Ok(spec.turn(now, d));
    }
    let all: Vec<i16> = (spec.min..=spec.max).step_by(spec.step.max(1) as usize).collect();
    let names: Vec<String> = all.iter().map(|v| spec.show(*v)).collect();
    let texts: Vec<&str> = names.iter().map(String::as_str).collect();
    if switch(&texts) {
        return Ok(spec.turn(now, d));
    }
    let at = all.iter().position(|v| *v == now);
    let to = choose(at, all.len(), |i| texts[i], || Ok(at.unwrap_or(0)))?;
    Ok(all[to])
}

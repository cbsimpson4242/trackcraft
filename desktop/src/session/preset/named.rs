// SPDX-License-Identifier: GPL-3.0-or-later
//! Projects keep the settings of most devices as a row of numbers in the order
//! of the kind's table. A preset names each of them instead, so that it still
//! finds its settings when a kind has gained some, and so that people can read
//! it. Everything here comes from the tables of the kinds.
use super::wire;
use crate::{
    audio::{instruments, modular, modulation, sound},
    session::{notefx, rig::Kind as Rigs},
};
use crate::lang::Context;
use anyhow::Result;
use serde_json::{Map, Value};

/// Settings that are called something else now: the family, the kind, the name
/// in older files and the one in use. Whoever renames a setting adds it here.
const RENAMED: &[(&str, &str, &str, &str)] = &[];

/// One setting of a kind.
pub struct Slot {
    pub name: String,
    pub default: f32,
    fit: Box<dyn Fn(f32) -> f32>,
}

/// Names for a row of settings. Some kinds use a name twice, and then the
/// later ones are numbered.
fn told_apart<'a>(all: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for name in all {
        let mut own = name.to_string();
        let mut n = 2;
        while out.contains(&own) {
            own = format!("{name} #{n}");
            n += 1;
        }
        out.push(own);
    }
    out
}
pub fn sound(kind: sound::Kind) -> Vec<Slot> {
    let all = kind.specs();
    let names = told_apart(all.iter().map(|s| s.name));
    let one = |(name, s): (String, &'static sound::Spec)| Slot {
        name,
        default: s.default,
        fit: Box::new(|v| v.clamp(s.min, s.max)),
    };
    names.into_iter().zip(all).map(one).collect()
}
/// Settings of an instrument container.
pub fn rig(kind: Rigs) -> Vec<Slot> {
    let all = crate::audio::rig::specs(kind);
    let names = told_apart(all.iter().map(|s| s.name));
    let one = |(name, s): (String, &'static sound::Spec)| Slot {
        name,
        default: s.default,
        fit: Box::new(|v| v.clamp(s.min, s.max)),
    };
    names.into_iter().zip(all).map(one).collect()
}
pub fn modulator(kind: modulation::Kind) -> Vec<Slot> {
    let all = kind.specs();
    let names = told_apart(all.iter().map(|s| s.name));
    let one = |(name, s): (String, &'static sound::Spec)| Slot {
        name,
        default: s.default,
        fit: Box::new(|v| {
            let v = v.clamp(s.min, s.max);
            if s.steps() == 0 || s.unit == sound::Unit::Switch {
                v
            } else {
                v.round()
            }
        }),
    };
    names.into_iter().zip(all).map(one).collect()
}
pub fn node(kind: modular::Kind) -> Vec<Slot> {
    let all = kind.info().params;
    let names = told_apart(all.iter().map(|s| s.name));
    let one = |(name, s): (String, &'static modular::Spec)| Slot {
        name,
        default: s.default,
        fit: Box::new(|v| {
            let v = v.clamp(s.min, s.max);
            let near = [v, v.round(), v.trunc()];
            near.into_iter()
                .find(|v| s.accepts(*v))
                .unwrap_or(s.default)
        }),
    };
    names.into_iter().zip(all).map(one).collect()
}
pub fn notes(kind: notefx::Kind) -> Vec<Slot> {
    let all = kind.specs();
    let names = told_apart(all.iter().map(|s| s.name));
    let one = |(name, s): (String, &'static notefx::Spec)| Slot {
        name,
        default: s.default.into(),
        fit: Box::new(|v| v.round().clamp(s.min.into(), s.max.into())),
    };
    names.into_iter().zip(all).map(one).collect()
}

/// The shortest number that stands for this value.
pub fn number(v: f32) -> Value {
    let short = v.to_string().parse::<f64>().ok();
    let short = short.filter(|x| *x as f32 == v).unwrap_or(v.into());
    if short.fract() == 0. && short.abs() < 1e9 {
        return Value::from(short as i64);
    }
    Value::from(short)
}

fn kind_of(map: &Map<String, Value>) -> &str {
    map.get("kind").and_then(Value::as_str).unwrap_or_default()
}
/// The kind that a part of a preset names, or why it cannot be used here.
pub fn known<K: serde::de::DeserializeOwned>(name: &str, what: &str) -> Result<K> {
    let kind = wire::read(Value::String(name.into()), &mut vec![]);
    kind.ok()
        .with_context(|| told!("This version has no {what} called {name}", what = crate::lang::known(what), name = crate::lang::known(name)))
}

/// Name the numbers that a device keeps under `row`.
pub fn open(map: &mut Map<String, Value>, row: &str, all: &[Slot]) {
    let values = map.remove(row);
    let values = values.as_ref().and_then(Value::as_array);
    let at = |i: usize| values.and_then(|v| v.get(i)?.as_f64());
    let named = all.iter().enumerate().map(|(i, s)| {
        let value = at(i).map_or(s.default, |v| v as f32);
        (s.name.clone(), number(value))
    });
    map.insert("settings".into(), Value::Object(named.collect()));
}
/// The way back. Settings that the file does not have stand at their default,
/// and those that are not known here are reported.
pub fn close(
    map: &mut Map<String, Value>,
    row: &str,
    all: &[Slot],
    family: &str,
    unknown: &mut Vec<String>,
) {
    let mut named = match map.remove("settings") {
        Some(Value::Object(map)) => map,
        _ => Map::new(),
    };
    let kind = kind_of(map).to_string();
    for (_, _, old, new) in RENAMED.iter().filter(|r| (r.0, r.1) == (family, &*kind)) {
        if let Some(value) = named.remove(*old) {
            named.entry(*new).or_insert(value);
        }
    }
    let row_of = all.iter().map(|s| {
        let value = named.remove(&s.name).and_then(|v| v.as_f64());
        let value = value.map(|v| (s.fit)(v as f32));
        number(value.filter(|v| v.is_finite()).unwrap_or(s.default))
    });
    let row_of = Value::Array(row_of.collect());
    map.insert(row.into(), row_of);
    unknown.extend(named.into_iter().map(|(name, _)| format!("{kind}: {name}")));
}

/// Every module of a patch, wherever that patch is.
pub fn open_nodes(patch: &mut Map<String, Value>) {
    for n in nodes_mut(patch) {
        if let Ok(kind) = known::<modular::Kind>(kind_of(n), "module") {
            open(n, "params", &node(kind));
        }
    }
}
pub fn close_nodes(patch: &mut Map<String, Value>, unknown: &mut Vec<String>) -> Result<()> {
    for n in nodes_mut(patch) {
        let kind: modular::Kind = known(kind_of(n), "module")?;
        close(n, "params", &node(kind), "patch", unknown);
    }
    Ok(())
}
fn nodes_mut(patch: &mut Map<String, Value>) -> impl Iterator<Item = &mut Map<String, Value>> {
    let nodes = patch.get_mut("nodes").and_then(Value::as_array_mut);
    nodes.into_iter().flatten().filter_map(Value::as_object_mut)
}

/// Settings of an instrument by their ids, where they are not at rest. This is
/// how projects keep them, too.
pub fn close_instrument(
    map: &mut Map<String, Value>,
    prefix: &str,
    unknown: &mut Vec<String>,
) -> Result<()> {
    let name = kind_of(map).to_string();
    let kind: instruments::Kind = known(&name, "instrument")?;
    let layout = kind.layout();
    let mut out = Map::new();
    if let Some(Value::Object(named)) = map.remove("settings") {
        for (id, value) in named {
            let old = format!("{prefix}{id}");
            let mut all = RENAMED.iter();
            let new = all.find(|r| (r.0, r.1, r.2) == ("instrument", &*name, &*old));
            let id = new.map_or(old, |r| r.3.into());
            match (layout.find(&id), value.as_f64()) {
                (Some(i), Some(v)) => {
                    let value = layout.param(i).fit(v as f32);
                    out.insert(id, number(value));
                }
                _ => unknown.push(format!("{name}: {id}")),
            }
        }
    }
    map.insert("values".into(), Value::Object(out));
    Ok(())
}

/// The setting of another kind that is called the same.
pub fn alike(old: &[Slot], at: usize, new: &[Slot]) -> Option<usize> {
    let name = &old.get(at)?.name;
    new.iter().position(|s| s.name == *name)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_setting_of_every_kind_has_a_name_of_its_own() {
        let check = |what: String, all: Vec<Slot>, n: usize| {
            assert_eq!(all.len(), n, "{what}");
            for (i, s) in all.iter().enumerate() {
                assert!(!s.name.is_empty(), "{what} {i}");
                assert!(
                    all[..i].iter().all(|x| x.name != s.name),
                    "{what} {}",
                    s.name
                );
                assert_eq!((s.fit)(s.default), s.default, "{what} {}", s.name);
            }
        };
        for k in sound::Kind::ALL {
            check(format!("{k:?}"), sound(k), k.specs().len());
        }
        for k in modulation::Kind::ALL {
            check(format!("{k:?}"), modulator(k), k.specs().len());
        }
        for &k in modular::Kind::ALL {
            check(format!("{k:?}"), node(k), k.info().params.len());
        }
        for k in Rigs::ALL {
            check(format!("{k:?}"), rig(k), crate::audio::rig::specs(k).len());
        }
        for k in notefx::Kind::ALL {
            check(format!("{k:?}"), notes(k), k.specs().len());
        }
    }
    #[test]
    fn short_numbers_come_back_as_the_same_value() {
        let mut x = 1u32;
        for _ in 0..200_000 {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let v = f32::from_bits(x);
            if v.is_finite() {
                let text = number(v).to_string();
                let back: Value = serde_json::from_str(&text).unwrap();
                assert_eq!(back.as_f64().unwrap() as f32, v, "{text}");
            }
        }
        assert_eq!(number(0.3).to_string(), "0.3");
        assert_eq!(number(-12.).to_string(), "-12");
    }
}

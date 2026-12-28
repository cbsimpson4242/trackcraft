// SPDX-License-Identifier: GPL-3.0-or-later
//! What a kind got later is only in a file when it is used.
use super::*;

fn written(m: &Module) -> (usize, usize) {
    let v = serde_json::to_value(m).unwrap();
    let count = |name: &str| v[name].as_array().map_or(0, Vec::len);
    (count("params"), count("chains"))
}
fn again(m: &Module) -> Module {
    serde_json::from_str(&serde_json::to_string(m).unwrap()).unwrap()
}

#[test]
fn settings_that_came_later_are_only_written_when_they_are_used() {
    let mut deeper = 0;
    for kind in Kind::ALL {
        let (first, specs) = (kind.first(), kind.specs());
        // They all stand at the end, so that no older address moves.
        assert!(specs[first..].iter().all(|s| s.later), "{kind:?}");
        let mut m = Module::new(kind);
        assert_eq!(written(&m).0, first, "{kind:?}");
        assert_eq!(again(&m), m);
        for n in first..specs.len() {
            deeper += 1;
            m = Module::new(kind);
            let s = &specs[n];
            m.params[n] = if s.default == s.max { s.min } else { s.max };
            assert_eq!(written(&m).0, n + 1, "{kind:?} {}", s.name);
            assert_eq!(again(&m), m, "{kind:?} {}", s.name);
        }
    }
    assert!(deeper > 60, "{deeper}");
}

#[test]
fn parts_that_came_later_are_only_written_when_they_are_used() {
    for kind in [Kind::HarmonicSplit, Kind::LoudSplit] {
        let mut m = Module::new(kind);
        assert_eq!((m.chains.len(), written(&m).1), (3, 2));
        m.chains[0].push(Module::new(Kind::Gain));
        assert_eq!(written(&m).1, 2);
        assert_eq!(again(&m), m);
        m.chains[2].push(Module::new(Kind::Gain));
        assert_eq!(written(&m).1, 3);
        assert_eq!(again(&m), m);
    }
    // Empty chains of the plain split are the user's own.
    let m = Module::new(Kind::Split);
    assert_eq!(written(&m).1, m.chains.len());
}

#[test]
fn files_with_too_few_or_too_many_settings_are_refused() {
    for kind in Kind::ALL.into_iter().filter(|k| k.first() > 0) {
        for count in [kind.first() - 1, kind.specs().len() + 1] {
            let mut v = serde_json::to_value(Module::new(kind)).unwrap();
            v["params"] = vec![0.; count].into();
            let m: Module = serde_json::from_value(v).unwrap();
            let p = Patch {
                enabled: true,
                modules: vec![m],
                ..Patch::default()
            };
            assert!(!p.valid(), "{kind:?} with {count}");
        }
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! Presets that were written before there were synths of chosen parts, stacks
//! of voices and wavetables of one's own. Beside each stands what that build
//! showed for every setting, and every 151st sample of what it played.
use super::*;

macro_rules! file {
    ($name:literal) => {
        (
            $name,
            &include_bytes!(concat!("before/", $name, ".tcpreset"))[..],
            include_str!(concat!("before/", $name, ".json")),
        )
    };
}
/// The preset in a project of its own.
fn placed(c: &Content) -> Session {
    let mut s = with(keys());
    match c {
        Content::Track(t) => {
            let to = folders::Place {
                folder: 0,
                index: 1,
            };
            let (at, _) = s.put_track(t, to).unwrap();
            let mut q = s.tracks[at].sequence().unwrap();
            let some = [0, 1, 2, 3].map(|i| note(i * 400, 36 + i as u8, 200));
            q.notes = some.to_vec();
            s.resequence(at, q, Default::default(), 0).unwrap();
            // By itself, as long as the other one.
            s.tracks[at].lane.clips = s.tracks[0].lane.clips.clone();
            s.tracks[0].lane.mute = true;
        }
        Content::Rack(_, r) => {
            let to = match r.voice.is_some() || r.rig.is_some() {
                true => Put::Instead {
                    old: Which::Voice,
                    keep: false,
                },
                false => Put::After(None),
            };
            s.put_rack(T, r, to).unwrap();
        }
        _ => panic!("another kind of preset"),
    }
    s
}
/// Every setting with what it shows.
fn told(s: &Session) -> Vec<(String, String)> {
    let at = Owner::Track(s.tracks.len() - 1);
    let all = auto::every(s, at);
    let one = |p: &Param| {
        let i = auto::info(s, at, p)?;
        Some((i.label(), i.scale.show(auto::read(s, at, p)?)))
    };
    all.iter().filter_map(one).collect()
}

#[test]
fn presets_from_before_the_parts_synth_are_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    for (name, file, was) in [
        file!("instruments"),
        file!("canvas"),
        file!("modulators"),
        file!("track"),
    ] {
        let path = dir.path().join(format!("{name}.tcpreset"));
        std::fs::write(&path, file).unwrap();
        let (c, unknown) = Preset::read(&path).unwrap().content().unwrap();
        assert_eq!(unknown, Vec::<String>::new(), "{name}");
        let s = placed(&c);
        let was: Value = serde_json::from_str(was).unwrap();
        // All that there was shows the same, in the same order. What came
        // since stands between them, and is at rest.
        let old: Vec<(String, String)> = serde_json::from_value(was["settings"].clone()).unwrap();
        let now = told(&s);
        let mut left = now.iter();
        for one in &old {
            assert!(left.any(|n| n == one), "{name}: {one:?}");
        }
        assert!(now.len() >= old.len());
        assert!(s.waves().is_empty());
        let mix: Vec<f32> = serde_json::from_value(was["mix"].clone()).unwrap();
        let plays: Vec<f32> = heard(&s).into_iter().step_by(151).collect();
        assert_eq!(plays.len(), mix.len());
        let far = plays.iter().zip(&mix).map(|(a, b)| (a - b).abs());
        let far = far.fold(0., f32::max);
        assert!(far <= 1e-6, "{name} sounds different by {far}");
        // Saved again by this build, it is still the same sound.
        same_sound(&s, &placed(&through(&c)), name);
    }
}
/// The stack and what the polysynth has learned stand in a file by their
/// names. Without them, a file means what it meant before.
#[test]
fn new_settings_of_instruments_are_kept_by_name() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("One.tcpreset");
    // The settings that the build before the parts synth did not have.
    let new = [
        "pair.", "filter2.", "paths.", "curves.", "env3.", "env3_to.", "play.", "stack.",
    ];
    let layout = Inst::Polysynth.layout();
    let is_new = |id: &String| new.iter().any(|n| id.starts_with(n));
    let some: Vec<String> = (0..layout.len())
        .map(|i| layout.id(i))
        .filter(is_new)
        .collect();
    for n in new {
        assert!(some.iter().any(|id| id.starts_with(n)), "{n}");
    }
    let rest = instruments::Patch::new(Inst::Polysynth);
    let mut p = rest.clone();
    for id in &some {
        let i = layout.find(id).unwrap();
        assert!(p.set(id, layout.param(i).plain(0.7)), "{id}");
        assert_ne!(p.get(id), rest.get(id), "{id}");
    }
    let rack = Rack {
        voice: Some(Voice::Collected(Box::new(p.clone()), vec![])),
        ..Rack::default()
    };
    let c = Content::Rack(Kind::Instrument, Box::new(rack));
    let file = Preset::new(About::named("One"), &c).unwrap();
    file.write(&path, false).unwrap();
    let (head, mut body) = lines(&path);
    let read = |path: &Path| {
        let (c, unknown) = Preset::read(path).unwrap().content().unwrap();
        assert!(unknown.is_empty(), "{unknown:?}");
        match rack_of(c).voice {
            Some(Voice::Collected(p, _)) => *p,
            _ => panic!("no instrument"),
        }
    };
    assert_eq!(read(&path), p);
    let named = body["devices"][0]["settings"].as_object_mut().unwrap();
    for id in &some {
        let v = named.remove(id).and_then(|v| v.as_f64());
        assert_eq!(v.map(|v| v as f32), p.get(id), "{id}");
    }
    write(&path, head, &body);
    assert_eq!(read(&path), rest);
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! Wavetables of the user's own in presets: whatever plays one brings it
//! along, and a project has it once.
use super::*;
use crate::{
    audio::wavetable::Own,
    session::{
        notefx::{self, Kind as Note},
        rig::{Kind as Box_, Rig, Way as Chain},
    },
};

/// So many cycles that turn from one shape into another. Many of them go
/// behind the text of a file.
fn table(name: &str, count: usize, rich: usize) -> Own {
    let mut pcm = vec![];
    for k in 0..count {
        let x = k as f32 / count as f32;
        pcm.extend((0..1024).map(|i| {
            let t = i as f32 / 1024. * TAU;
            t.sin() * (1. - x) + (t * rich as f32).sin() * x
        }));
    }
    Own::new(name, &pcm, 1024).unwrap()
}
const FEW: usize = 6;
const MANY: usize = 150;
fn synth(kind: Inst, waves: [Option<Own>; 2]) -> instruments::Patch {
    let mut p = instruments::Patch::new(kind);
    if kind == Inst::Parts {
        p.set("osc.type", instruments::TABLED);
        assert!(p.set("wave.position", 40.));
    } else {
        assert!(p.set("osc1.position", 60.));
        p.set("osc2.level", 70.);
    }
    p.set("stack.voices", 3.);
    p.waves = waves;
    p
}
fn canvas(waves: &Own) -> modular::Patch {
    let mut p = modular::Patch {
        enabled: true,
        ..Default::default()
    };
    let mut osc = modular::Node::new(modular::Kind::Wavetable);
    osc.waves = Some(waves.clone());
    let from = p.add(osc).unwrap();
    let to = p.add(modular::Node::new(modular::Kind::Output)).unwrap();
    let (from, to) = (p.nodes[from].id, p.nodes[to].id);
    let cable = modular::Cable {
        from,
        output: 0,
        to,
        input: 0,
        amount: 0.4,
    };
    p.connect(cable).unwrap();
    p
}
fn scan(waves: &Own, home: Home) -> Modulator {
    let mut m = Modulator::new(modulation::Kind::Scan, home);
    m.waves = Some(waves.clone());
    m
}
/// Everything that can have a table, each with one of its own: by itself, in
/// chains of a container, and in a patch that makes notes.
fn all_of_them() -> Vec<(&'static str, Which, Session)> {
    let long = table("Long", MANY, 5);
    let short = table("Short", FEW, 3);
    let bare = || with(keys());
    let mut out = vec![];
    out.push((
        "parts",
        Which::Voice,
        plays(synth(Inst::Parts, [Some(short.clone()), None]), vec![]),
    ));
    let both = [Some(long.clone()), Some(short.clone())];
    let two = plays(synth(Inst::Wavetable, both), vec![]);
    out.push(("wavetable", Which::Voice, two));
    let mut s = bare();
    s.tracks[0].lane.modular = canvas(&long);
    out.push(("module", Which::Patch, s));
    let mut s = plays(instruments::Patch::new(Inst::Polysynth), vec![]);
    let all = &mut s.tracks[0].lane.modulation;
    let id = all.add(scan(&long, Home::Instrument)).unwrap();
    let to = Param::Patch {
        kind: Inst::Polysynth,
        id: "filter.cutoff".into(),
    };
    all.connect(id, 0, to, 0.4, "Cutoff".into()).unwrap();
    out.push(("modulator", Which::Voice, s));
    let mut s = bare();
    let mut notes = modular::Patch::notes();
    let mut slow = modular::Node::new(modular::Kind::TableLfo);
    slow.waves = Some(short.clone());
    notes.add(slow).unwrap();
    let mut d = notefx::Device::new(Note::Patch);
    d.patch = Some(notefx::Program::new(notes).unwrap());
    let mut group = notefx::Device::new(Note::Group);
    group.chains = vec![notefx::Chain(vec![d])];
    s.tracks[0].lane.sequence.as_mut().unwrap().fx.0.push(group);
    out.push(("notes", Which::Notes(0), s));
    // One of each in the chains of a container.
    let mut s = bare();
    let mut r = Rig::new(Box_::Layers);
    r.cells.clear();
    let mut l = Lane::cell("Parts".into());
    let p = synth(Inst::Parts, [Some(long.clone()), None]);
    l.sequence.as_mut().unwrap().play_with(p);
    l.modulation.add(scan(&short, Home::Instrument)).unwrap();
    r.add(l);
    let mut l = Lane::cell("Canvas".into());
    l.modular = canvas(&long);
    r.add(l);
    s.tracks[0].lane.rig = Some(Box::new(r));
    out.push(("container", Which::Rig, s));
    out
}
/// Tables that a project file has behind its text.
fn behind(s: &Session) -> usize {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Song.tcs");
    s.save(&path, false).unwrap();
    assert_eq!(Session::open(&path).unwrap().waves(), s.waves());
    let file = std::fs::read(&path).unwrap();
    let len = u64::from_le_bytes(file[8..16].try_into().unwrap());
    let head: Value = serde_json::from_slice(&file[16..16 + len as usize]).unwrap();
    head["states"].as_array().map_or(0, Vec::len)
}

#[test]
fn whatever_plays_a_wavetable_brings_it_along() {
    for (name, what, s) in all_of_them() {
        let had: Vec<Own> = s.waves().into_iter().cloned().collect();
        assert!(!had.is_empty());
        let bare = match what {
            Which::Voice => silent_like(&s),
            _ => with(keys()),
        };
        assert!(bare.waves().is_empty());
        let new = moved(&s, what, bare, name);
        assert_eq!(new.waves(), had.iter().collect::<Vec<_>>(), "{name}");
        assert!(new.waves().iter().all(|w| w.cycles() > 0), "{name}");
        same_settings(&s, &new, name);
        same_sound(&s, &new, name);
    }
}
#[test]
fn a_wavetable_of_several_presets_is_in_a_project_once() {
    let mut s = with(keys());
    s.tracks.push(keys());
    for (name, what, from) in all_of_them() {
        // A file for each of them, from which nothing is shared.
        for i in 0..2 {
            let rack = from.rack(T, what).unwrap();
            let content = Content::Rack(kind_of(&rack, what), Box::new(rack));
            let rack = rack_of(through(&content));
            let to = match what {
                Which::Voice | Which::Rig => Put::Instead {
                    old: Which::Voice,
                    keep: false,
                },
                _ => Put::After(None),
            };
            if what == Which::Patch {
                s.tracks[i].lane.modular = Default::default();
            }
            s.put_rack(Owner::Track(i), &rack, to).unwrap();
        }
        assert!(s.waves().len() <= 2, "{name}");
        assert!(behind(&s) <= 1, "{name}");
    }
    assert_eq!((s.waves().len(), behind(&s)), (2, 1));
    // Into a chain of the container, it is still the same one.
    let long = table("Long", MANY, 5);
    let own = plays(synth(Inst::Wavetable, [Some(long), None]), vec![]);
    let rack = own.rack(T, Which::Voice).unwrap();
    let rack = rack_of(through(&Content::Rack(Kind::Instrument, Box::new(rack))));
    let id = s.tracks[0].lane.rig.as_ref().unwrap().cells[1].id;
    let to = Put::Instead {
        old: Which::Voice,
        keep: false,
    };
    s.put_rack((T, Chain::new(&[id])), &rack, to).unwrap();
    assert_eq!((s.waves().len(), behind(&s)), (2, 1));
    // Nothing keeps a table that nothing plays any more.
    s.tracks.iter_mut().for_each(|t| *t = keys());
    assert_eq!((s.waves().len(), behind(&s)), (0, 0));
}
/// A preset without its table is refused in words, instead of playing another.
#[test]
fn a_preset_says_that_its_wavetable_is_missing() {
    let s = plays(
        synth(Inst::Wavetable, [Some(table("A", FEW, 2)), None]),
        vec![],
    );
    let rack = s.rack(T, Which::Voice).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("One.tcpreset");
    let content = Content::Rack(Kind::Instrument, Box::new(rack));
    let p = Preset::new(About::named("One"), &content).unwrap();
    p.write(&path, false).unwrap();
    let (head, mut body) = lines(&path);
    let waves = "/devices/0/parts/waves/0";
    assert_eq!(body.pointer(waves).unwrap()["name"], "A");
    for broken in ["", "@7", "not one", "AAA"] {
        body.pointer_mut(waves).unwrap()["data"] = broken.into();
        write(&path, head.clone(), &body);
        let e = Preset::read(&path).unwrap().content().err();
        let e = e.expect("a table is missing").to_string();
        assert!(e.contains("wavetable"), "{broken}: {e}");
    }
}

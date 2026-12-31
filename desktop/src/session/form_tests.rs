// SPDX-License-Identifier: GPL-3.0-or-later
//! Which form a project file has, for everything that a project can hold, and
//! that no build passes over a word that it does not know.
use super::*;
use crate::audio::{
    automation::{self as auto, Layer, Owner, Param, Point, Shape},
    stage_tests,
};
use carried::{Change, Trace};
use events::{Op, LEAD};
use serde_json::Value;
use stretch::{Mode, Progress};
use takes::Place;

fn bytes(s: &Session) -> Vec<u8> {
    let mut out = vec![];
    s.write_to(&mut out).unwrap();
    out
}
fn mark(s: &Session) -> String {
    String::from_utf8(bytes(s)[..8].to_vec()).unwrap()
}
fn reopened(all: &[u8]) -> Result<Session> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("a.tcs");
    std::fs::write(&path, all)?;
    Session::open(&path)
}
fn stage(name: &str) -> Result<Session> {
    let all = stage_tests::files()?;
    reopened(&all.iter().find(|x| x.0 == name).context("no such stage")?.1)
}
type Step = (&'static str, fn(&mut Session) -> Result<()>);
/// Everything that needs the fifth form, one thing at a time.
const LATER: [Step; 9] = [
    ("a mode for new clips", |s| {
        s.stretching = Some(Mode::Light);
        Ok(())
    }),
    ("a clip that is stretched in a later way", |s| {
        let warp = Op::Warp(vec![elastic::Edit::Mode(Mode::Hits)]);
        s.edit_events(2, Place::Clip(0), &[0], &warp, &Progress::default())?;
        Ok(())
    }),
    ("an event with operators", |s| {
        let acts = notefx::Operators { chance: 50, ..Default::default() };
        s.edit_events(2, Place::Clip(0), &[0], &Op::Act(acts), &Progress::default())?;
        Ok(())
    }),
    ("an event with a curve", |s| {
        let put = Op::Carry(Change::Put(Trace::new(Param::Volume, "Volume".into())));
        s.edit_events(2, Place::Clip(0), &[0], &put, &Progress::default())?;
        Ok(())
    }),
    ("a note with a curve", |s| {
        let put = Change::Put(Trace::new(Param::Pan, "Pan".into()));
        let q = s.tracks[0].lane.sequence.as_mut().context("no notes")?;
        q.notes[0].expression.carry = put.on(Default::default())?;
        Ok(())
    }),
    ("a relative curve", |s| {
        let p = Param::Volume.kind(Some(Layer::Scale));
        auto::store(s, Owner::Track(1), &p, vec![Point::new(0, 0.5, Shape::Linear)])
    }),
    ("a lane for a relative curve that is not drawn yet", |s| {
        let p = Param::Volume.kind(Some(Layer::Add));
        s.with_shelf(Owner::Track(1), |f| f.open(&p));
        Ok(())
    }),
    ("an automation clip", |s| {
        s.make_block(Owner::Track(1), &Param::Volume, (0, 24_000))?;
        Ok(())
    }),
    ("an automation clip in a slot", |s| {
        s.put_sweep(launcher::Rail::Track(1), 3, Some(launcher::Sweep::new(4)))
    }),
];

/// A drawn curve, a route that comes round, later drums and later settings
/// change nothing about the form. Each thing of the other line makes it the
/// fifth, alone and beside them, and without it the file is what it was.
#[test]
fn every_mix_of_features_has_the_form_that_says_so() -> Result<()> {
    let mut plain = stage("clips")?;
    let mut drawn = stage("drawn")?;
    for s in [&mut plain, &mut drawn] {
        let t = create("Audio".into(), |w| {
            (0..96_000).try_for_each(|i| Ok(w.write_sample((i as f32 * 0.02).sin() * 0.2)?))
        })?;
        s.tracks.truncate(2);
        s.tracks.push(t);
    }
    for (what, s) in [("plain", plain), ("drawn", drawn)] {
        assert_eq!(mark(&s), "TCSTUD02", "{what}");
        let mut cut = s.clone();
        let split = Op::Split(vec![LEAD + 12_000], None);
        cut.edit_events(2, Place::Clip(0), &[0], &split, &Progress::default())?;
        assert_eq!(mark(&cut), "TCSTUD03", "{what}, with events");
        for s in [&s, &cut] {
            let before = bytes(s);
            assert!(bytes(&reopened(&before)?) == before, "{what}");
            for (new, change) in LATER {
                let mut with = s.clone();
                change(&mut with).with_context(|| format!("{what}: {new}"))?;
                assert_eq!(mark(&with), "TCSTUD05", "{what}: {new}");
                let after = bytes(&with);
                assert!(bytes(&reopened(&after)?) == after, "{what}: {new}");
            }
            assert!(bytes(s) == before);
        }
    }
    // Notes alone, as the first builds wrote them.
    let s = stage("launcher")?;
    assert_eq!(mark(&s), "TCSTUD01");
    Ok(())
}

/// Every place of an edit list, down to the last one: a word that is not known
/// there is refused, so that nothing a later build says can be left out
/// without a word. These are the projects with the most in them.
#[test]
fn a_word_that_is_not_known_is_refused_wherever_it_stands() -> Result<()> {
    fn places(v: &Value, at: String, out: &mut Vec<String>) {
        match v {
            Value::Object(map) => {
                out.push(at.clone());
                for (k, v) in map {
                    let k = k.replace('~', "~0").replace('/', "~1");
                    places(v, format!("{at}/{k}"), out);
                }
            }
            Value::Array(all) => {
                for (i, v) in all.iter().enumerate() {
                    places(v, format!("{at}/{i}"), out);
                }
            }
            _ => {}
        }
    }
    let mut passed = vec![];
    let mut tried = 0;
    for name in ["tools", "drawn", "layers", "acts", "containers"] {
        let whole = stage_tests::files()?;
        let whole = &whole.iter().find(|x| x.0 == name).context("no such stage")?.1;
        let size = u64::from_le_bytes(whole[8..16].try_into()?) as usize;
        let list: Value = serde_json::from_slice(&whole[16..16 + size])?;
        assert!(serde_json::from_value::<Manifest>(list.clone()).is_ok());
        let mut all = vec![];
        places(&list, String::new(), &mut all);
        for at in all {
            let mut new = list.clone();
            let there = new.pointer_mut(&at).and_then(Value::as_object_mut);
            there.context("no place")?.insert("unheard".into(), 1.into());
            tried += 1;
            if serde_json::from_value::<Manifest>(new).is_ok() {
                passed.push(format!("{name}: {at}"));
            }
        }
    }
    assert!(passed.is_empty(), "{} of {tried}\n{}", passed.len(), passed.join("\n"));
    assert!(tried > 200, "{tried}");
    Ok(())
}

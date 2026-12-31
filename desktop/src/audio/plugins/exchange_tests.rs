// SPDX-License-Identifier: GPL-3.0-or-later
//! A plug-in that is installed in two formats, in a project that has the one,
//! or that has the one which is missing here.
use super::{
    census::{Census, Found, Kind as Sort},
    studio_tests::{notes, put, song, studio, track},
    tests::{compile, setup},
    *,
};
use crate::{
    audio::{
        automation::{self, Owner, Param as Auto, Point, Shape},
        modulation::{self, Home, Kind as Mover, Modulator},
        plugins::Tap,
        routing::{track_key, Key},
        tests::render,
    },
    session::{
        control::{Goal, Mapping},
        hosted::{Seat, Spot},
        launcher::{sweeps::Rail, Sweep},
        Session,
    },
};

fn both(dir: &Path) -> Result<[Plugin; 2]> {
    let file = compile(dir, "studio_vst3.c", "Studio.vst3");
    let mut all = Plugin::approve_all(&file)?;
    let at = all.iter().position(|p| p.name() == "Sides");
    let vst3 = all.remove(at.context("not in there")?);
    Ok([studio("sides"), vst3])
}
fn id(p: &Plugin, name: &str) -> u32 {
    p.params().iter().find(|x| x.name == name).unwrap().id
}
fn share(p: &Plugin, name: &str) -> f64 {
    let x = p.params().iter().find(|x| x.name == name).unwrap();
    (x.value - x.min) / (x.max - x.min)
}
fn address(seat: Seat, p: &Plugin, name: &str) -> Auto {
    let id = id(p, name);
    match seat.spot {
        Spot::Module(module) => Auto::Hosted { module, id },
        Spot::Player(at) => Auto::Player { at: at as u8, id },
        Spot::Own => Auto::Plugin {
            plugin: p.id().into(),
            id,
        },
    }
}

#[test]
fn a_plugin_goes_over_to_its_other_format_with_all_around_it() -> Result<()> {
    let dir = setup();
    let [clap, vst3] = both(dir.path())?;
    for owner in [track(0), Owner::Bus(1)] {
        for [from, to] in [[&clap, &vst3], [&vst3, &clap]] {
            let mut s = song(3, 6000)?;
            assert_eq!(s.routing.add("Group")?, 1);
            for i in [1, 2] {
                track_key(&mut s, i)?;
            }
            let seat = put(&mut s, owner, from)?;
            let [amount, order] = ["Amount", "Order"].map(|n| address(seat, from, n));
            let p = s.plugin_mut(seat).unwrap();
            let x = p.params().iter().find(|x| x.name == "Amount").unwrap();
            let (at, half) = (x.id, x.min + (x.max - x.min) * 0.5);
            p.set(at, half)?;
            let heard = Tap::at(Key::Track(s.tracks[1].lane.routing.id));
            let other = Tap::at(Key::Track(s.tracks[2].lane.routing.id));
            let p = s.plugin_mut(seat).unwrap();
            p.listen_to(0, heard);
            p.listen_to(2, other);
            p.ring = 7;
            let line = vec![
                Point::new(0, 0.2, Shape::Linear),
                Point::new(5000, 0.9, Shape::Hold),
            ];
            automation::store(&mut s, owner, &amount, line.clone())?;
            // An automation clip in a slot moves it as well.
            let curve = automation::curves(&s, owner)[0].clone();
            let rail = Rail::of(owner);
            let mut sweep = Sweep::new(4);
            sweep.curves.push(curve);
            s.put_sweep(rail, 0, Some(sweep))?;
            let mut lfo = Modulator::new(Mover::Lfo, Home::Track);
            lfo.name = "Slow".into();
            let lfo = modulation::all_mut(&mut s, owner).unwrap().add(lfo)?;
            modulation::assign(&mut s, owner, lfo, 0, &order, 0.4)?;
            let goal = |s: &Session, p: &Auto| match owner {
                Owner::Track(i) => Goal::Track(s.tracks[i].lane.routing.id, p.clone()),
                Owner::Bus(id) => Goal::Bus(id, p.clone()),
                _ => unreachable!(),
            };
            track_key(&mut s, 0)?;
            let map: Mapping = serde_json::from_value(serde_json::json!({
                "from": {"signal": {"cc": 7}},
                "to": goal(&s, &amount),
            }))?;
            s.mappings.push(map);
            let before = s.clone();

            let lost = s.exchange_plugin(seat, to.clone())?;
            assert_eq!(lost, Vec::<String>::new());
            let p = s.plugin(seat).context("gone")?.clone();
            assert_eq!((p.id(), p.path()), (to.id(), to.path()));
            assert!(p.uid() != 0 && p.uid() != before.plugin(seat).unwrap().uid());
            assert!((share(&p, "Amount") - 0.5).abs() < 1e-6);
            assert_eq!((p.tap(0), p.tap(1), p.tap(2), p.ring), (heard, None, other, 7));
            let [amount, order] = ["Amount", "Order"].map(|n| address(seat, &p, n));
            let curve = automation::points(&s, owner, &amount);
            assert_eq!(curve.map(|c| c.len()), Some(line.len()));
            let swept = &s.sweep(rail, 0).context("the slot is empty")?.curves;
            assert_eq!((swept.len(), &swept[0].param), (1, &amount));
            let all = modulation::all_mut(&mut s, owner).unwrap();
            assert_eq!(all.list[0].routes[0].to, order);
            assert_eq!(s.mappings[0].to, goal(&s, &amount));
            s.conform()?;
            render(&s)?;
            // There and back again it is the same sound.
            s.exchange_plugin(seat, from.clone())?;
            assert_eq!(render(&s)?, render(&before)?);
        }
    }
    Ok(())
}

#[test]
fn what_the_other_format_does_not_have_is_named_and_leaves_nothing_behind() -> Result<()> {
    let _dir = setup();
    let mut s = Session::default();
    s.tracks.push(notes(&[(0, 60, 240, 100)])?);
    let seat = put(&mut s, track(0), &studio("choir"))?;
    // The number of its second setting means something else in the other one.
    let step = address(seat, &studio("choir"), "Step");
    let line = vec![Point::new(0, 0.7, Shape::Hold)];
    automation::store(&mut s, track(0), &step, line)?;
    let mut new = studio("choir");
    new.learn(new.params().iter().filter(|p| p.name != "Step").cloned().collect());
    let lost = s.exchange_plugin(seat, new)?;
    assert_eq!(lost, ["Step"]);
    assert_eq!(automation::points(&s, track(0), &step), None);
    let refused = s.exchange_plugin(seat, studio("wide"));
    assert!(refused.is_err(), "an effect in place of an instrument");
    Ok(())
}

/// What the list knows, without any file.
fn census(all: &[(&str, &str, &str, Sort)]) -> Result<Census> {
    let entry = |(path, name, maker, kind): &(&str, &str, &str, Sort)| {
        let found = Found {
            id: format!("id of {path}"),
            name: name.to_string(),
            maker: maker.to_string(),
            kind: *kind,
            ..Found::default()
        };
        let mark = serde_json::json!({
            "path": path, "binary": path, "inode": 1, "size": 1,
            "modified": [1, 0], "changed": [1, 0],
        });
        let one = serde_json::json!({ "mark": mark, "found": [found] });
        Ok(serde_json::from_value(one)?)
    };
    Ok(Census {
        files: all.iter().map(entry).collect::<Result<_>>()?,
        ..Census::default()
    })
}
#[test]
fn the_other_format_is_known_by_name_maker_and_kind() -> Result<()> {
    let _dir = setup();
    let mut p = studio("wide");
    let twin = |c: &Census, p: &Plugin| c.twin(p).map(|t| (t.path, t.format));
    let (label, fx) = (p.name(), Sort::Effect);
    let there = Some((PathBuf::from("/none/a.vst3"), "VST3"));
    // The file of the project is not here, so its maker is not known.
    p.relocate("/none/missing.clap".into());
    let one = census(&[("/none/a.vst3", &label, "Ann", fx)])?;
    assert_eq!(twin(&one, &p), there);
    let kinds = [
        ("/none/a.vst3", label.as_str(), "Ann", Sort::Instrument),
        ("/none/b.clap", &label, "Ann", fx),
        ("/none/c.vst3", "Another", "Ann", fx),
    ];
    assert_eq!(twin(&census(&kinds)?, &p), None);
    // Two makers use the name. Without the file nobody can tell.
    let two = [
        ("/none/a.vst3", label.as_str(), "Ann", fx),
        ("/none/b.vst3", &label, "Bob", fx),
    ];
    assert_eq!(twin(&census(&two)?, &p), None);
    // With it, the maker decides.
    let mut all = two.to_vec();
    all.push(("/none/missing.clap", &label, "Ann", fx));
    let mut c = census(&all)?;
    c.files[2].found[0].id = p.id().into();
    assert_eq!(twin(&c, &p), there);
    // One that does not work is no way out.
    c.files[0].found[0].problem = "It crashed".into();
    assert_eq!(twin(&c, &p), None);
    Ok(())
}

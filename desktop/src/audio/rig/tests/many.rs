// SPDX-License-Identifier: GPL-3.0-or-later
//! Kits with a sound or a chain for every one of the 128 notes.
use super::{beside::kit, *};
use instruments::{pad_place, percussion, Patch, CHOKING, KNOWN, PADS};

/// A kit with a sound for every key, which is the same wherever its pads begin.
pub(crate) fn full(base: u8) -> Patch {
    let mut p = Patch::new(instruments::Kind::Drums);
    p.set("kit.base", base.into());
    for key in 0..PADS {
        let pad = p.pad_of(key as u8).unwrap();
        assert_eq!(p.key_of(pad), key as u8);
        p.dress(pad, 1 + key % (percussion::NAMES.len() - 1));
        p.put(pad_place(pad, 1), (key % 13) as f32 - 6.);
        p.put(pad_place(pad, 2), 60. + key as f32);
        p.pad_mut(pad).name = format!("Sound {key}");
    }
    p
}
/// A note for each of these keys, in steps of a sixteenth.
fn song(p: Patch, keys: impl Iterator<Item = u8>) -> Result<Session> {
    let list: Vec<_> = keys.map(|k| (k, 100)).collect();
    let mut t = super::keys(&list, Voice::Saw)?;
    t.lane.sequence.as_mut().unwrap().play_with(p);
    live(&mut t);
    Ok(of(vec![t]))
}

#[test]
fn every_note_has_a_pad_and_plays_its_sound_wherever_the_kit_begins() -> Result<()> {
    let frames = PADS * 6_000;
    let all = mix(&song(full(0), 0..128)?, frames)?;
    for step in all.chunks(12_000).take(PADS) {
        assert!(loud(step) > 1e-3);
    }
    for base in [1, 36, 64] {
        assert!(mix(&song(full(base), 0..128)?, frames)? == all, "{base}");
    }
    Ok(())
}
#[test]
fn far_pads_take_room_only_while_they_hold_something() -> Result<()> {
    let mut p = Patch::new(instruments::Kind::Drums);
    let small = p.values().len();
    assert_eq!(small, pad_place(KNOWN, 0));
    let plain = p.clone();
    p.set("pad128.gain", 0.);
    assert_eq!(p, plain);
    p.set("pad70.decay", 500.);
    assert_eq!(p.values().len(), pad_place(70, 0));
    p.set("pad128.solo", 1.);
    assert_eq!(p.values().len(), pad_place(127, 0) + instruments::PAD_SIZE);
    assert_eq!(p.get("pad70.decay"), Some(500.));
    assert_eq!(p.get("pad99.decay"), Some(400.));
    p.set("pad128.solo", 0.);
    assert_eq!(p.values().len(), pad_place(70, 0));
    p.set("pad70.decay", 400.);
    assert_eq!(p, plain);
    // A player takes as much as the kit, and more where something moves.
    let mut a = instruments::Program::new(&plain, vec![], 0, 120)?;
    assert_eq!(a.settings().len(), small);
    let far = instruments::Spot::Value(pad_place(99, 2));
    a.make_room(&[far]);
    assert_eq!(a.settings().len(), pad_place(100, 0));
    a.turn(std::iter::once((far, 1.)));
    assert_eq!(a.at(far), 10_000.);
    Ok(())
}
#[test]
fn a_kit_of_64_pads_is_written_as_before_and_a_larger_one_says_so() -> Result<()> {
    let words = |p: &Patch| serde_json::to_value(p).unwrap();
    for mut p in instruments::factory(instruments::Kind::Drums) {
        let text = words(&p);
        let far = |id: &String| id[3..].split('.').next().is_some_and(|n| n.len() > 2);
        let values = text["values"].as_object().unwrap();
        assert!(!values.keys().any(|k| k.starts_with("pad") && far(k)));
        assert!(text["pads"].as_array().is_none_or(|x| x.len() <= KNOWN));
        // An earlier build knows no setting of this name.
        p.dress(64, 1);
        let text = words(&p);
        assert!(text["values"]["pad65.model"].is_number());
        assert_eq!(serde_json::from_value::<Patch>(text)?, p);
    }
    Ok(())
}
#[test]
fn pads_choke_each_other_across_the_whole_kit() -> Result<()> {
    // Keys 8 and 39 are pads 101 and 4 of a kit that begins at key 36.
    for (long, short) in [(8u8, 39u8), (39, 8)] {
        let sound = |group: f32| -> Result<Vec<f32>> {
            let mut p = Patch::new(instruments::Kind::Drums);
            for key in [8, 39] {
                let pad = p.pad_of(key).unwrap();
                p.put(pad_place(pad, 0), if key == long { 8. } else { 9. });
                p.put(pad_place(pad, 2), if key == long { 5_000. } else { 20. });
            }
            p.put(pad_place(p.pad_of(long).unwrap(), CHOKING), 7.);
            p.put(pad_place(p.pad_of(short).unwrap(), CHOKING), group);
            mix(&song(p, [long, short].into_iter())?, 40_000)
        };
        let (free, shut) = (sound(6.)?, sound(7.)?);
        assert_eq!(free[..12_000], shut[..12_000]);
        assert!(loud(&free[40_000..]) > 1e-3);
        assert_eq!(loud(&shut[40_000..]), 0., "{long} {short}");
    }
    Ok(())
}
#[test]
fn a_setting_of_a_far_pad_moves_as_one_of_a_near_pad_does() -> Result<()> {
    // Key 86 is pad 51 of one kit and pad 87 of the other.
    let sound = |base: u8| -> Result<Vec<f32>> {
        let mut p = Patch::new(instruments::Kind::Drums);
        p.set("kit.base", base.into());
        let pad = p.pad_of(86).unwrap();
        let mut s = song(p, [86, 86, 86, 86].into_iter())?;
        let id = |x: &str| automation::Param::Patch {
            kind: instruments::Kind::Drums,
            id: format!("pad{:02}.{x}", pad + 1),
        };
        let q = s.tracks[0].lane.sequence.as_mut().unwrap();
        q.patch.as_mut().unwrap().put(pad_place(pad, 0), 6.);
        for (x, to) in [("tune", 0.9), ("gain", 0.4)] {
            let points = [(0, 0.2), (20_000, to)];
            let points = points.map(|(at, v)| Point::new(at, v, Shape::Linear));
            automation::store(&mut s, Owner::Track(0), &id(x), points.to_vec())?;
        }
        mix(&s, 40_000)
    };
    let (near, far) = (sound(36)?, sound(0)?);
    assert!(loud(&near) > 1e-3);
    assert!(near == far);
    Ok(())
}
#[test]
fn all_128_pads_can_have_chains_that_play_choke_and_are_saved() -> Result<()> {
    let lane = |pad: u8| Lane {
        volume: 0.2 + f64::from(pad) / 200.,
        ..layer("Saw", Voice::Saw)
    };
    let list = [(36, 100), (99, 90), (100, 80), (35, 127), (0, 100), (127, 70)];
    let strip = [("pad65.gain", -6.), ("pad128.pan", 40.), ("pad93.mute", 1.)];
    let many = kit(&list, (0..128).map(|p| (p, lane(p))).collect(), &strip)?;
    let pads = [0, 63, 64, 127, 92, 91];
    let few = kit(&list, pads.map(|p| (p, lane(p))).to_vec(), &strip)?;
    let want = mix(&few, 40_000)?;
    assert!(loud(&want) > 0.02);
    close(&mix(&many, 40_000)?, &want, 1e-6);
    // On any number of threads, and after a file.
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("a.tcs");
    many.save(&path, false)?;
    let open = Session::open(&path)?;
    assert_eq!(open.tracks[0].lane, many.tracks[0].lane);
    let one = mix(&many, 40_000)?;
    for threads in [1, 2, 3, 4, 8] {
        let mut g = Graph::new(&open, 0, false)?;
        g.pool = pool::Pool::offline(threads);
        assert!(run(&mut g, 40_000)? == one, "{threads} threads");
    }
    // There is no room for one more, and a file says that it has far pads.
    let mut t = many.tracks[0].clone();
    let why = t.add_cell(Default::default(), None, lane(0)).unwrap_err();
    assert_eq!(why.to_string(), "Every pad has a chain");
    let word = |s: &Session| {
        let rig = s.tracks[0].lane.rig.as_ref().unwrap();
        serde_json::to_value(rig).unwrap().get("every_note").is_some()
    };
    assert!(word(&many) && word(&few));
    assert!(!word(&kit(&list, vec![(0, lane(0)), (63, lane(63))], &[])?));
    // A far pad is choked by a near one.
    let choked = |group: f32| -> Result<Vec<f32>> {
        let set = [("pad100.choke", 3.), ("pad04.choke", group), ("pad04.engine", 0.), ("pad04.model", 0.)];
        let mut s = kit(&[(7, 100), (39, 100)], vec![(99, lane(99))], &set)?;
        let q = s.tracks[0].lane.sequence.as_mut().unwrap();
        q.notes[0].len = STEP * 3;
        mix(&s, 20_000)
    };
    let (free, shut) = (choked(0.)?, choked(3.)?);
    assert!(loud(&free[26_000..36_000]) > 0.02);
    assert_eq!(loud(&shut[26_000..36_000]), 0.);
    Ok(())
}

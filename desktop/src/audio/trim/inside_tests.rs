// SPDX-License-Identifier: GPL-3.0-or-later
//! Whoever listens behind the fader of a member hears it with the trim of its
//! type: in the song, in what is printed of a folder with both in it, in what
//! plays after that, and in the files of an export by stem type.
use super::*;
use crate::{
    audio::{
        mastering::Progress,
        modulation::{Home, Kind as Mover, Modulator},
        plugins::Tap,
        pool,
        sound::Patch,
        typed,
    },
    session::{
        bounce::{Order, Point as At, Source, Spot, Tail, Take, What},
        listening::Who,
        rig::Way,
    },
};

/// Whoever listens in here.
const EARS: [&str; 6] = [
    "sidechain",
    "device",
    "follower",
    "on the bus",
    "to the bus",
    "without a bus",
];

fn wave(frames: u32, k: u32) -> Result<session::Track> {
    let mut t = session::create("Source".into(), |w| {
        for i in 0..frames {
            let hit = if i / 3_000 % (k + 2) == 0 { 0.5 } else { 0.1 };
            let x = (i as f32 * 0.021 * (k + 1) as f32).sin() * hit;
            w.write_sample(x)?;
            w.write_sample(x * 0.7)?;
        }
        Ok(())
    })?;
    (t.lane.volume, t.lane.pan) = (0.7, 0.1 * k as f64);
    Ok(t)
}
fn press(s: &mut Session, owner: Owner, tap: Option<Tap>) -> Result<()> {
    let mut m = Module::new(Kind::CompPlus);
    let at = m.kind.specs().iter().position(|s| s.name == "Threshold");
    m.params[at.unwrap()] = -40.;
    m.id = 1;
    let p = Patch {
        enabled: true,
        modules: vec![m],
        ..Patch::default()
    };
    match owner {
        Owner::Bus(id) => {
            let k = s.routing.index(id).unwrap();
            s.routing.buses[k].effects = p;
        }
        Owner::Track(i) => s.tracks[i].lane.sound = p,
        _ => unreachable!(),
    }
    match tap {
        Some(_) => s.listen(Who::Device(owner, Way::default(), 1), tap),
        None => Ok(()),
    }
}
/// Two drums in a folder with a bus, and a voice beside it. The first of them
/// listens to the second in one of several ways.
fn kit(ear: &str) -> Result<(Session, u16)> {
    let mut s = Session {
        master: 0.8,
        ..Session::default()
    };
    for k in 0..3 {
        s.tracks.push(wave(40_000, k)?);
    }
    let kit = s.fold_tracks(&[0, 1], "Kit")?.0;
    let bus = s.folder(kit).unwrap().bus;
    assert!(bus != 0);
    s.set_type(Row::Folder(0), Some(Type::Drums));
    s.set_type(Row::Track(2), Some(Type::Voice));
    let (own, hat) = (Owner::Track(0), s.source_of(Owner::Track(1))?);
    assert!(!hat.pre);
    match ear {
        "sidechain" | "without a bus" => {
            if ear != "sidechain" {
                s.take_bus(kit)?;
            }
            s.listen(Who::Channel(own), Some(hat))?;
            s.tracks[0].lane.routing.dynamics.threshold_db = -40.;
        }
        "device" => press(&mut s, own, Some(hat))?,
        "follower" => {
            let all = &mut s.tracks[0].lane.modulation;
            let id = all.add(Modulator::new(Mover::Follower, Home::Track))?;
            all.connect(id, 0, Param::Balance, 0.8, String::new())?;
            s.listen(Who::Modulator(own, Way::default(), id), Some(hat))?;
        }
        // It hears all of the folder, as loud as its members are.
        "on the bus" => press(&mut s, Owner::Bus(bus), None)?,
        "to the bus" => {
            let tap = s.source_of(Owner::Bus(bus))?;
            press(&mut s, Owner::Track(2), Some(tap))?;
        }
        _ => unreachable!(),
    }
    Ok((s, kit))
}
/// The ways a trim can stand.
fn stands() -> Vec<(&'static str, f32, Vec<Curve>)> {
    let line = [(4_000, 0.45, Shape::Linear), (30_000, 0.1, Shape::Linear)];
    vec![
        ("down", 0.4, vec![]),
        ("up", 1.7, vec![]),
        ("moving", 1., vec![curve(Param::Trim(Type::Drums), &line)]),
    ]
}
fn print(s: &Session, spot: Spot, point: At, returns: bool) -> Result<Vec<Take>> {
    let o = Order {
        what: What::Spots(vec![spot], None),
        point,
        tail: Tail::Silent,
        returns,
    };
    s.moves_along(&o)?;
    let dir = tempfile::tempdir()?;
    s.print(&o, false, dir.path(), &Progress::default())
}
fn beside(s: &Session, spot: Spot, point: At, returns: bool) -> Result<Session> {
    let mut new = s.clone();
    new.onto_tracks(&print(s, spot, point, returns)?, Source::Mute)?;
    Ok(new)
}
fn far(a: &[f32], b: &[f32]) -> f32 {
    let apart = a.iter().zip(b).map(|(a, b)| (a - b).abs());
    apart.fold(0., f32::max)
}

#[test]
fn who_listens_inside_of_a_printed_folder_hears_the_trim() -> Result<()> {
    for ear in EARS {
        let (base, kit) = kit(ear)?;
        // The bus of a folder that is printed is mute, and so is who hears it.
        let spot = match ear {
            "to the bus" => Spot::Track(2),
            _ => Spot::Folder(kit),
        };
        for (how, gain, curves) in stands() {
            let mut s = base.clone();
            trim(&mut s, Type::Drums, gain);
            s.routing.master.curves = curves;
            let was = render(&s)?;
            // The one who listens would do something else without the trim.
            let mut loud = s.clone();
            trim(&mut loud, Type::Drums, 1.);
            loud.routing.master.curves.clear();
            assert!(far(&render(&loud)?, &was) > 0.01, "{ear}, {how}");
            for (point, returns) in [(At::Devices, false), (At::Strip, false), (At::Strip, true)] {
                let text = format!("{ear}, {how}, {point:?}, {returns}");
                let new = beside(&s, spot, point, returns)?;
                let off = far(&render(&new)?, &was);
                assert!(off < 2e-5, "{text}: {off}");
                if point == At::Devices {
                    assert!(assert_same(&new, 3, 30_000, 1)?, "{text}");
                }
            }
            assert!(assert_same(&s, 2, 30_000, 1)?);
        }
    }
    Ok(())
}
#[test]
fn a_trim_is_taken_out_again_at_other_rates_as_well() -> Result<()> {
    for rate in [Rate::ALL[0], Rate::ALL[3]] {
        for ear in ["sidechain", "follower"] {
            let (mut s, kit) = kit(ear)?;
            s.run_at(rate);
            for (how, gain, curves) in stands() {
                trim(&mut s, Type::Drums, gain);
                s.routing.master.curves = curves;
                let was = render(&s.at_own())?;
                for (spot, point) in [
                    (Spot::Folder(kit), At::Devices),
                    (Spot::Folder(kit), At::Strip),
                    (Spot::Track(0), At::Strip),
                ] {
                    let new = beside(&s, spot, point, false)?;
                    let off = far(&render(&new.at_own())?, &was);
                    assert!(off < 2e-5, "{ear}, {how}, {spot:?}, {point:?}, {rate:?}: {off}");
                }
            }
        }
    }
    Ok(())
}
#[test]
fn what_is_printed_of_a_track_is_what_its_trim_had_to_the_bit() -> Result<()> {
    for ear in ["sidechain", "device", "follower"] {
        let (mut s, _) = kit(ear)?;
        trim(&mut s, Type::Drums, 0.3);
        let was = render(&s)?;
        for point in [At::Devices, At::Strip] {
            let all: Vec<Vec<u8>> = [1, 2, 3, 4, 8]
                .into_iter()
                .map(|threads| -> Result<_> {
                    pool::FORCED.set(threads);
                    let takes = print(&s, Spot::Track(0), point, false);
                    pool::FORCED.set(0);
                    let printed = &takes?[0].printed;
                    let mut pcm = vec![];
                    printed.each(&printed.prints[0], |x| {
                        pcm.extend(x.iter().flat_map(|x| x.to_le_bytes()));
                        Ok(())
                    })?;
                    Ok(pcm)
                })
                .collect::<Result<_>>()?;
            assert!(all.iter().all(|x| *x == all[0]), "{ear}, {point:?}");
            let new = beside(&s, Spot::Track(0), point, false)?;
            assert!(far(&render(&new)?, &was) < 2e-6, "{ear}, {point:?}");
        }
    }
    Ok(())
}
/// A folder with something of another type in it, which the trim of the folder
/// leaves alone. The new track has that trim ahead of all of it.
#[test]
fn other_types_in_a_printed_folder_are_not_turned_down() -> Result<()> {
    let (mut s, kit) = kit("sidechain")?;
    s.set_type(Row::Track(1), Some(Type::Bass));
    trim(&mut s, Type::Bass, 0.6);
    for gain in [0.5, 1.5] {
        trim(&mut s, Type::Drums, gain);
        let was = render(&s)?;
        for point in [At::Devices, At::Strip] {
            let off = far(&render(&beside(&s, Spot::Folder(kit), point, false)?)?, &was);
            assert!(off < 2e-5, "{gain}, {point:?}: {off}");
        }
    }
    // All the way down, the new track could not play it at all.
    trim(&mut s, Type::Drums, 0.);
    let Err(why) = beside(&s, Spot::Folder(kit), At::Devices, false) else {
        panic!("this sounds different");
    };
    let why = why.to_string();
    assert!(why.starts_with("Kit is heard while the trim"), "{why}");
    // It is as the message says without the type.
    s.set_type(Row::Folder(0), None);
    s.set_type(Row::Track(0), Some(Type::Drums));
    let was = render(&s)?;
    let off = far(&render(&beside(&s, Spot::Folder(kit), At::Devices, false)?)?, &was);
    assert!(off < 2e-5, "{off}");
    Ok(())
}
/// What a trim silences is in the print all the same, like what is mute.
#[test]
fn a_trim_all_the_way_down_leaves_something_to_turn_up() -> Result<()> {
    let (mut s, kit) = kit("follower")?;
    let open = render(&s)?;
    trim(&mut s, Type::Drums, 0.);
    let was = render(&s)?;
    for (spot, point) in [
        (Spot::Folder(kit), At::Devices),
        (Spot::Folder(kit), At::Strip),
        (Spot::Track(1), At::Strip),
    ] {
        let mut new = beside(&s, spot, point, false)?;
        assert!(far(&render(&new)?, &was) < 1e-5, "{spot:?} {point:?}");
        trim(&mut new, Type::Drums, 1.);
        // Who follows the other one has heard it at -80 dB, so only the sum of
        // both sides is the same.
        let now = render(&new)?;
        let level = |x: &[f32]| x.iter().map(|x| x * x).sum::<f32>();
        let (now, open) = (level(&now), level(&open));
        assert!((now / open - 1.).abs() < 0.2, "{spot:?} {point:?}: {now} for {open}");
    }
    Ok(())
}
#[test]
fn a_send_ahead_of_the_fader_of_a_trimmed_folder_is_told() -> Result<()> {
    let (mut s, kit) = kit("device")?;
    let room = s.routing.add("Room")?;
    let bus = s.folder(kit).unwrap().bus;
    let k = s.routing.index(bus).unwrap();
    s.routing.buses[k].sends = vec![Send {
        bus: room,
        level: 0.5,
        pre: true,
    }];
    assert!(beside(&s, Spot::Folder(kit), At::Devices, false).is_ok());
    trim(&mut s, Type::Drums, 0.5);
    let why = print(&s, Spot::Folder(kit), At::Devices, false).err().unwrap();
    assert!(why.to_string().contains("leaves ahead of its fader"), "{why}");
    let was = render(&s)?;
    let off = far(&render(&beside(&s, Spot::Folder(kit), At::Strip, true)?)?, &was);
    assert!(off < 2e-5, "{off}");
    Ok(())
}
/// Every part of a shared bus hears the same key as the whole of it: the member
/// with its trim. What is said about files that do not add up stays true.
#[test]
fn an_export_by_type_hears_the_trim_as_the_song_does() -> Result<()> {
    for ear in EARS {
        let (base, _) = kit(ear)?;
        for (how, gain, curves) in stands() {
            let mut s = base.clone();
            s.set_type(Row::Track(1), Some(Type::Bass));
            s.routing.master.curves = curves;
            trim(&mut s, Type::Drums, gain);
            trim(&mut s, Type::Bass, 0.5);
            let (files, told, off) = typed::tests::parts(&s, typed::tests::float())?;
            assert_eq!(files.len(), 3, "{ear}, {how}");
            // Only a compressor on what the types share is uneven.
            let shared = ear == "on the bus";
            assert_eq!(!typed::uneven(&s).is_empty(), shared, "{ear}, {how}");
            assert_eq!(told.adds_up(), !shared, "{ear}, {how}: {}", told.apart);
            assert!(shared || off < 3e-6, "{ear}, {how}: {off}");
            if s.folders[0].bus == 0 {
                continue;
            }
            // And one with the other as its key does the same to each part.
            let hat = s.source_of(Owner::Track(1))?;
            let bus = s.folders[0].bus;
            press(&mut s, Owner::Bus(bus), Some(hat))?;
            let (_, told, _) = typed::tests::parts(&s, typed::tests::float())?;
            assert!(!typed::uneven(&s).is_empty() && told.adds_up(), "{ear}, {how}");
        }
    }
    Ok(())
}

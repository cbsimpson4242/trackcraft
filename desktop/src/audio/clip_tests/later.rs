// SPDX-License-Identifier: GPL-3.0-or-later
//! What came later, on tracks of clips: modules that follow the key of the
//! project, routes that go around the ends of a setting that also has a curve,
//! and the drums of the second round.
use super::{
    super::graph_tests::union::{export_and_return, heard_live, quiet},
    readers::{clips, plain},
    *,
};
use crate::audio::{
    automation::{self as auto, Owner, Param, Point as At, Shape},
    instruments::{factory, percussion, Kind as Sort},
    modular::{Cable, Kind as Module, Node, Patch},
    modulation::{self, assign, Home, Kind as Mover, Modulator},
};
use session::{key::Key, rig::Kind as Rig};

#[path = "meeting.rs"]
mod meeting;

const TRACK: Owner = Owner::Track(0);
/// Frames after a change in which a level may still be on its way.
const SOFT: u64 = 200;

/// One module after the other, and then the output.
fn chain(kinds: &[Module], output: u8, amount: f32) -> Result<Patch> {
    let mut p = Patch {
        enabled: true,
        ..Patch::default()
    };
    for kind in kinds.iter().chain([&Module::Output]) {
        p.add(Node::new(*kind))?;
    }
    let last = kinds.len() as u16;
    for to in 1..=last {
        let ends = to == last;
        p.connect(Cable {
            from: to - 1,
            output: if ends { output } else { 0 },
            to,
            input: 0,
            amount: if ends { amount } else { 1. },
        })?;
    }
    Ok(p)
}
/// The left side, as the patch made it.
fn heard(s: &Session) -> Result<Vec<f32>> {
    let mut one = s.clone();
    let mut p = chain(&[Module::Constant], 0, 1.)?;
    p.nodes[0].params[0] = 0.5;
    place(&mut one, p);
    let one = tests::render(&one)?;
    let gain = one[one.len() / 4 * 2] / 0.5;
    assert!(gain > 0.1, "{gain}");
    let all = tests::render(s)?;
    Ok(all.iter().step_by(2).map(|x| x / gain).collect())
}
/// Into the track, or into the chain that its instrument is in.
fn place(s: &mut Session, p: Patch) {
    let l = &mut s.tracks[0].lane;
    match l.rig.as_mut() {
        Some(r) => r.cells[0].lane.modular = p,
        None => l.modular = p,
    }
}

/// Keys that change in the middle of the rounds of a clip, on a steady tempo
/// and on one that winds.
fn keyed(winds: bool, inside: bool) -> Result<Session> {
    let mut s = clips(false)?;
    if winds {
        winding(&mut s)?;
    }
    let map = s.sections();
    let at = |beat: f64| session::tempo::frame(&map, beat);
    let (a, b, c) = (at(6.5), at(9.), at(18.25));
    s.tonal.set(0, Some(Key::new(0, 0)));
    s.tonal.change(a, Some(Key::new(3, 1)))?;
    s.tonal.change(b, None)?;
    s.tonal.change(c, Some(Key::new(9, 4)))?;
    if inside {
        s.tracks[0].enclose(Rig::Layers)?;
    }
    s.check_whole()?;
    Ok(s)
}
fn root(k: Option<Key>) -> f32 {
    k.map_or(0., |k| k.root as f32 / 12.)
}
#[test]
fn the_key_of_the_project_is_followed_through_the_rounds_of_a_clip() -> Result<()> {
    for (winds, inside) in [(false, false), (true, false), (true, true)] {
        let what = format!("winds: {winds}, inside: {inside}");
        let s = keyed(winds, inside)?;
        let marks: Vec<u64> = s.tonal.marks.iter().map(|m| m.frame).collect();
        let steady = |f: u64| marks.iter().all(|m| f < *m || f > m + SOFT);
        // The root itself, at every frame of every round, for all voices at once.
        let mut one = s.clone();
        place(&mut one, chain(&[Module::Constant, Module::RootKey], 0, 1.)?);
        let y = heard(&one)?;
        let mut seen = std::collections::BTreeSet::new();
        for f in (0..y.len() as u64).filter(|f| steady(*f)) {
            let want = root(s.tonal.at(f));
            assert!((y[f as usize] - want).abs() < 1e-4, "{what}, {f}: {} {want}", y[f as usize]);
            seen.insert((want * 12.).round() as i32);
        }
        assert_eq!(seen.into_iter().collect::<Vec<_>>(), [0, 3, 9], "{what}");
        // The third step of its scale.
        let mut p = chain(&[Module::Constant, Module::ScaleSteps], 0, 0.5)?;
        p.nodes[0].params[0] = 1.;
        p.nodes[1].params[2] = 2.;
        p.nodes[1].params[4] = 1.;
        p.nodes[1].tonal = true;
        // Its own scale has all notes, and is what it plays without a key.
        let third = |k: Option<Key>| {
            let steps = k.map_or(0xFFF, |k| k.scale().steps);
            let at = (0..12).filter(|n| steps >> n & 1 != 0).nth(2);
            root(k) + at.map_or(0., |n| n as f32 / 12.)
        };
        let mut two = s.clone();
        place(&mut two, p);
        let y = heard(&two)?;
        for f in (0..y.len() as u64).filter(|f| steady(*f)) {
            let want = third(s.tonal.at(f)) / 2.;
            assert!((y[f as usize] - want).abs() < 1e-4, "{what}, {f}: {} {want}", y[f as usize]);
        }
        // The same note of a round is in one key and not in the next one.
        let mut three = s.clone();
        place(&mut three, chain(&[Module::RootKey], 3, 0.5)?);
        let y = heard(&three)?;
        let mut told = told(&s.tracks[0]);
        told.sort_unstable();
        let mut ways = std::collections::BTreeMap::<u8, [usize; 2]>::new();
        for (i, (from, to, key)) in told.iter().enumerate() {
            let next = told.get(i + 1).map_or(*to, |n| n.0.min(*to));
            for f in (from + SOFT..next).step_by(97).filter(|f| steady(*f)) {
                let is = s.tonal.at(f).is_none_or(|k| k.has(i32::from(*key)));
                let y = y[f as usize];
                assert!((y - if is { 0.5 } else { 0. }).abs() < 1e-3, "{what}, {f}: {key} {y}");
                ways.entry(*key).or_default()[usize::from(is)] += 1;
            }
        }
        assert!(ways.values().any(|w| w[0] > 0 && w[1] > 0), "{what}: {ways:?}");
        // On any number of threads, exported and live.
        for (n, s) in [one, two, three].iter().enumerate() {
            assert!(assert_same(s, 7, if SLOW { 9_000 } else { 60_000 }, 1)?, "{what}, {n}");
            if !SLOW {
                heard_live(&export_and_return(s, n)?, n)?;
                quiet(s, n)?;
            }
        }
    }
    Ok(())
}
/// The keys stay with their beats when the tempo is changed under them.
#[test]
fn keys_stay_with_the_music_under_another_tempo() -> Result<()> {
    let mut s = clips(false)?;
    s.tonal.set(0, Some(Key::new(0, 0)));
    s.tonal.change(FULL + BEAT * 2, Some(Key::new(3, 1)))?;
    winding(&mut s)?;
    let at = session::tempo::frame(&s.sections(), 6.);
    assert!(s.tonal.marks[0].frame.abs_diff(at) <= 1, "{:?} {at}", s.tonal.marks);
    Ok(())
}

const PLACE: Param = Param::Node {
    node: 0,
    kind: Module::SharedPhase,
    param: 2,
};
/// A track of clips that says where a phase of one turn a second stands.
fn phase(inside: bool) -> Result<(Session, Param)> {
    let mut s = clips(false)?;
    let mut to = PLACE;
    if inside {
        s.tracks[0].enclose(Rig::Layers)?;
        let cell = s.tracks[0].lane.rig.as_ref().context("no chain")?.cells[0].id;
        to = Param::Within {
            cell,
            param: Box::new(PLACE),
        };
    }
    let mut p = chain(&[Module::SharedPhase], 0, 1.)?;
    p.nodes[0].params[0] = 2.;
    place(&mut s, p);
    s.check_whole()?;
    Ok((s, to))
}
/// A steady push of this much, that goes around the ends or stops there.
fn push(s: &mut Session, to: &Param, by: f32, round: bool) -> Result<()> {
    let m = Modulator::new(Mover::Macro, Home::Track).with(&[("Value", 1.)]);
    let all = modulation::all_mut(s, TRACK).context("no modulators")?;
    let id = all.add(m)?;
    assign(s, TRACK, id, 0, to, by)?;
    let all = modulation::all_mut(s, TRACK).context("no modulators")?;
    let routes = &mut all.get_mut(id).context("none")?.routes;
    routes.iter_mut().for_each(|r| r.around = round);
    Ok(())
}
/// How far two phases are from each other, whichever way is shorter.
fn off(a: f32, b: f32) -> f32 {
    let d = (a - b).rem_euclid(1.);
    d.min(1. - d)
}
/// Automation says where a setting stands, and never leaves its range. A route
/// that goes around does so from there, whether the curve is the track's or that
/// of a clip which repeats.
#[test]
fn a_route_goes_around_from_where_the_curve_stands() -> Result<()> {
    let line = |points: &[(u64, f32)]| -> Vec<At> {
        let all = points.iter().map(|&(at, v)| At::new(at, v, Shape::Hold));
        all.collect()
    };
    for inside in [false, true] {
        for of_clip in [false, true] {
            for (by, round) in [(0., false), (0.5, false), (0.5, true), (-0.5, true)] {
                let what = format!("inside: {inside}, of a clip: {of_clip}, {by} {round}");
                let (mut s, to) = phase(inside)?;
                // Two levels in each round of the first clip, or along the song.
                let (owner, round_of) = match of_clip {
                    true => (Owner::Clip(0, 0), FULL),
                    false => (TRACK, FULL * 3),
                };
                let points = [(0, 0.25), (round_of / 2, 0.75)];
                auto::store(&mut s, owner, &to, line(&points))?;
                if by != 0. {
                    push(&mut s, &to, by, round)?;
                }
                s.check_whole()?;
                let y = heard(&s)?;
                let end = s.tracks[0].clip_ends()[0];
                let mut met = [0; 2];
                for f in (SOFT..end).step_by(31) {
                    let at = f % round_of;
                    if at < SOFT || at.abs_diff(round_of / 2) < SOFT {
                        continue;
                    }
                    let late = at > round_of / 2;
                    let stands = points[usize::from(late)].1;
                    let want = match round {
                        true => (stands + by).rem_euclid(1.),
                        false => (stands + by).clamp(0., 1.),
                    };
                    let turned = f as f32 / 48_000. + want;
                    let y = y[f as usize];
                    assert!(off(y, turned) < 2e-3, "{what}, {f}: {y} for {}", turned.fract());
                    met[usize::from(late)] += 1;
                }
                assert!(met.iter().all(|n| *n > 100), "{what}: {met:?}");
                assert!(assert_same(&s, 3, if SLOW { 9_000 } else { 60_000 }, 1)?, "{what}");
                if !SLOW && round {
                    heard_live(&export_and_return(&s, 1)?, 1)?;
                    quiet(&s, 1)?;
                }
            }
        }
    }
    Ok(())
}

/// Every drum of the second round and each of its kits, played by clips that
/// repeat, are linked, or stand alone.
#[test]
fn later_drums_play_what_their_clips_say() -> Result<()> {
    let mut all = vec![];
    for (sort, first) in [(Sort::Drum, 10), (Sort::Drums, 0)] {
        for p in factory(sort).into_iter().skip(first) {
            all.push(p);
        }
    }
    let later = |p: &instruments::Patch| match p.kind {
        Sort::Drum => p.alone() >= percussion::EARLY,
        _ => (0..instruments::PADS).any(|i| p.pad_model(i) >= percussion::EARLY),
    };
    all.retain(later);
    assert!(all.len() >= 15, "{}", all.len());
    let step = if SLOW { 5 } else { 1 };
    for (n, p) in all.into_iter().enumerate().step_by(step) {
        let name = p.name.clone();
        let mut both = [clips(true)?, plain(true)?];
        for s in &mut both {
            let q = s.tracks[0].lane.sequence.as_mut().context("no notes")?;
            q.fx = Default::default();
            // Onto the pads of a kit, and near to them for a drum with pitch.
            q.notes.iter_mut().for_each(|n| n.key -= 12);
            q.play_with(p.clone());
            s.tidy_phrases()?;
            s.check_whole()?;
        }
        let linked = both[0].tracks[0].lane.clips.iter().filter(|c| c.linked());
        assert!(linked.count() > 1);
        assert_eq!(told(&both[0].tracks[0]), told(&both[1].tracks[0]), "{name}");
        // Each stroke has its own noise, so it is as loud and not the same.
        let sounds = [tests::render(&both[0])?, tests::render(&both[1])?];
        let mut struck = 0;
        for (from, _, key) in told(&both[0].tracks[0]) {
            let loud = sounds.each_ref().map(|x| {
                let some = x.get(from as usize * 2..).unwrap_or(&[]);
                let some = &some[..some.len().min(BEAT as usize)];
                some.iter().map(|x| x * x).sum::<f32>().sqrt()
            });
            let near = loud[0] < loud[1] * 1.6 + 0.02 && loud[1] < loud[0] * 1.6 + 0.02;
            assert!(near, "{name}, {key} at {from}: {loud:?}");
            struck += usize::from(loud[0] > 0.1);
        }
        assert!(struck > 10, "{name}: {struck}");
        assert!(assert_same(&both[0], n as u64, if SLOW { 9_000 } else { 60_000 }, 1)?, "{name}");
        if !SLOW && n % 3 == 0 {
            heard_live(&export_and_return(&both[0], n)?, n)?;
            quiet(&both[0], n)?;
        }
    }
    Ok(())
}

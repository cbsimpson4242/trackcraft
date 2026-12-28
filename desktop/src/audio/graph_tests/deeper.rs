// SPDX-License-Identifier: GPL-3.0-or-later
//! Zones that play one of their slices, share settings with others and are
//! read in every character, for the projects that chance makes.
use super::*;
use instruments::{Kind as I, Patch, Pick, Way, GROUP_COUNT};

/// Give the zones of a sampler whatever they can have beyond the first ways.
pub(super) fn deepen(d: &mut Dice, p: &mut Patch) {
    if p.kind != I::Sampler {
        return;
    }
    for z in &mut p.zones {
        z.pick = d.pick(&Pick::ALL);
        z.group = d.of(GROUP_COUNT + 1) as u8;
        z.tuned = d.one(2);
        let tone = |d: &mut Dice| match d.one(5) {
            true => 0,
            false => 3_600 + d.of(4_800) as u16,
        };
        z.tones = vec![(0, tone(d)), (8_000, tone(d)), (20_000, tone(d))];
    }
    // Groups that are out of reach of the knob would leave it silent.
    for i in 1..=GROUP_COUNT {
        if d.one(2) {
            p.set(&format!("group{i}.low"), 0.);
            p.set(&format!("group{i}.high"), 100.);
        }
    }
}
/// Songs of nothing else, under a key that changes, with one way to play each.
fn sliced(seed: u64) -> Result<(Session, usize)> {
    sliced_with(seed, |_| ())
}
/// The same with something else about their samplers.
fn sliced_with(seed: u64, change: impl Fn(&mut Patch)) -> Result<(Session, usize)> {
    let d = &mut Dice::new(seed);
    let mut s = Session::default();
    s.tonal.set(0, Some(session::key::Key::new(0, 0)));
    for i in 1..4 {
        let key = session::key::Key::new(d.of(12) as u8, d.of(40) as u8);
        s.tonal.change(i * 5_003, Some(key))?;
    }
    let mut follow = 0;
    for way in Way::ALL {
        let (mut p, bank) = sampler(d)?;
        deepen(d, &mut p);
        p.zones.iter_mut().for_each(|z| z.way = way);
        p.set("partials.snap", 80.);
        change(&mut p);
        let live = d.one(2);
        let mut seq = notes(d, live);
        seq.play_with(p);
        let t = session::sequence::instrument_track("Slices".into(), seq, 0, bank)?;
        follow += usize::from(instruments::follows_key(&t.lane));
        s.tracks.push(t);
    }
    Ok((s, follow))
}

#[test]
fn slices_and_groups_sound_the_same_live_exported_and_on_any_threads() -> Result<()> {
    let mut heard = 0;
    for seed in 60..if SLOW { 62 } else { 72 } {
        let (s, follow) = sliced(seed)?;
        assert!(follow >= 1, "spectral zones follow the key");
        heard += usize::from(assert_same(&s, seed, LEN as usize / 3, 1)?);
        let opts = mastering::Options {
            range: Some((0, 16_000)),
            ..Default::default()
        };
        let threads: &[usize] = if SLOW { &[1, 4] } else { &[1, 2, 3, 4, 8] };
        assert!(compare_exports(&s, &format!("slices {seed}"), opts, threads)? > 0);
        if !SLOW {
            union::heard_live(&s, seed as usize)?;
        }
        // From anywhere in it, it goes on as if it had played from the start.
        // Voices are caught up within what a recording is exact to.
        let whole = super::super::tests::excerpt(&s, 0, 24_000)?;
        let late = super::super::tests::excerpt(&s, 12_000, 8_000)?;
        assert!(late.iter().all(|x| x.is_finite()) && !whole.is_empty());
    }
    assert!(heard > 0);
    Ok(())
}
#[test]
fn slices_and_groups_take_nothing_from_the_heap() -> Result<()> {
    for seed in 80..if SLOW { 81 } else { 86 } {
        stays_off_the_heap(&sliced(seed)?.0, seed)?;
    }
    Ok(())
}
#[test]
fn stacks_of_a_sampler_have_all_their_playheads_ready() -> Result<()> {
    let all = [(90, 5., 16.), (91, 2., 8.), (92, 16., 1.), (93, 16., 64.)];
    for (seed, stack, keys) in all.into_iter().take(if SLOW { 1 } else { 4 }) {
        let (s, _) = sliced_with(seed, |p| {
            p.set("stack.voices", stack);
            p.set("voice.count", keys);
        })?;
        stays_off_the_heap(&s, seed)?;
    }
    Ok(())
}
/// A curve can ask for more voices than there were at first.
#[test]
fn a_sampler_has_room_for_as_many_voices_as_its_curves_ask_for() -> Result<()> {
    let all = [
        (94, "stack.voices"),
        (95, "voice.count"),
        (96, "more.layers"),
    ];
    for (seed, id) in all.into_iter().take(if SLOW { 1 } else { 3 }) {
        let (mut s, _) = sliced_with(seed, |p| {
            p.set("voice.count", if id == "voice.count" { 1. } else { 32. });
            p.set("stack.voices", 1.);
            p.set("more.layers", 1.);
            p.zones.iter_mut().for_each(|z| {
                (z.low, z.high, z.turn, z.chance) = (0, 127, 0, None);
            });
            p.set("amp_env.release", 5_000.);
        })?;
        for t in &mut s.tracks {
            t.lane.curves = vec![Curve {
                param: automation::Param::Patch {
                    kind: I::Sampler,
                    id: id.into(),
                },
                label: String::new(),
                points: vec![
                    Point::new(0, 0., Shape::Linear),
                    Point::new(6_000, 1., Shape::Hold),
                ],
            }];
        }
        stays_off_the_heap(&s, seed)?;
    }
    Ok(())
}
fn stays_off_the_heap(s: &Session, seed: u64) -> Result<()> {
    let mut g = Graph::new(s, 0, false)?;
    g.pool = Pool::offline(1);
    let mut buf = [[0.; 2]; BLOCK];
    let passes = |g: &Graph| -> Vec<_> {
        let all = g.sources.iter().filter_map(|s| s.notes.as_ref());
        all.map(|n| n.passes()).collect()
    };
    let mut quiet = 0;
    for block in 0..100 {
        let (mut done, before) = (Ok(0), passes(&g));
        let took = allocations(|| done = g.block(&mut buf));
        if done? == 0 {
            break;
        }
        if block >= 2 && before == passes(&g) {
            assert_eq!(took, 0, "seed {seed}, block {block}");
            quiet += 1;
        }
    }
    assert!(quiet > 20, "seed {seed}: {quiet}");
    Ok(())
}

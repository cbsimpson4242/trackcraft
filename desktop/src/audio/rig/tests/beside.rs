// SPDX-License-Identifier: GPL-3.0-or-later
//! Chains beside what the track plays itself: those that its sound strikes,
//! and those in the place of the pads of its drum machine.
use super::*;

/// A track with sound of its own.
fn sound_of(frames: u64, x: impl Fn(u64) -> f32) -> Result<session::Track> {
    let mut t = session::create("Hits".into(), |w| {
        for n in 0..frames {
            w.write_sample(x(n))?;
            w.write_sample(x(n))?;
        }
        Ok(())
    })?;
    t.lane.volume = 1.;
    Ok(t)
}
/// Set a control by its name.
fn put(r: &mut Rig, name: &str, value: f32) {
    let k = r.specs().iter().position(|s| s.name == name).unwrap();
    r.params[k] = value;
}
/// Strokes of one frame each into a chain with a saw.
pub(super) fn struck(at: &[(u64, f32)], cells: Vec<Lane>) -> Result<Session> {
    let hit = |n: u64| at.iter().find(|x| x.0 == n).map_or(0., |x| x.1);
    let mut s = of(vec![with(sound_of(60_000, hit)?, Kind::Replacer, cells)]);
    let r = rig(&mut s);
    put(r, "Hold", 62.5);
    put(r, "Level to velocity", 0.);
    Ok(s)
}

#[test]
fn a_replacer_strikes_on_the_very_frame() -> Result<()> {
    let _dir = setup();
    // As if notes were written where the strokes are.
    let mut t = keys(&[(60, 100); 8], Voice::Saw)?;
    let q = t.lane.sequence.as_mut().unwrap();
    q.notes
        .retain(|n| [STEP, 3 * STEP, 5 * STEP].contains(&n.tick));
    live(&mut t);
    let want = mix(&of(vec![t]), 45_000)?;
    assert!(loud(&want) > 0.05);
    let hits = [(6_000, 0.5), (18_000, 0.9), (30_000, -0.3)];
    let s = struck(&hits, vec![layer("A", Voice::Saw)])?;
    let got = mix(&s, 45_000)?;
    close(&want[..90_000], &got[..90_000], 1e-6);
    // Wherever in a block a stroke lies, its note begins there.
    for off in [1, 137, 255, 256, 3_333] {
        let s = struck(&[(6_000 + off, 0.5)], vec![layer("A", Voice::Saw)])?;
        let got = mix(&s, 20_000)?;
        let first = (6_000 + off) as usize * 2;
        assert_eq!(loud(&got[..first]), 0., "{off}");
        close(&want[12_000..20_000], &got[first..first + 8_000], 1e-5);
    }
    // Devices that are late do not move it, by themselves or one level down.
    let mut a = layer("A", Voice::Saw);
    a.sound.enabled = true;
    a.sound.insert(None, Module::host(studio("late")))?;
    let mut b = layer("B", Voice::Saw);
    b.mute = true;
    let s = struck(&hits, vec![a.clone(), b.clone()])?;
    close(&want[..90_000], &mix(&s, 45_000)?[..90_000], 1e-6);
    let mut inner = Rig::new(Kind::Layers);
    inner.cells.clear();
    inner.add(b);
    inner.add(a);
    let mut group = layer("Group", Voice::Sine);
    group.rig = Some(Box::new(inner));
    let s = struck(&hits, vec![group])?;
    close(&want[..90_000], &mix(&s, 45_000)?[..90_000], 1e-6);
    Ok(())
}
#[test]
fn a_replacer_keeps_what_struck_it_in_its_place() -> Result<()> {
    let wave = |n: u64| ((n % 601) as f32 / 601. - 0.5) * 0.5;
    let plain = of(vec![sound_of(60_000, wave)?]);
    let mut s = plain.clone();
    let t = s.tracks.remove(0);
    s.tracks
        .push(with(t, Kind::Replacer, vec![layer("A", Voice::Saw)]));
    let want = mix(&plain, 50_000)?;
    // Without a mix, the sound itself comes back.
    put(rig(&mut s), "Mix", 0.);
    assert_eq!(want, mix(&s, 50_000)?);
    // Half of it, beside chains that say nothing.
    put(rig(&mut s), "Mix", 0.5);
    rig(&mut s).cells[0].lane.mute = true;
    let half: Vec<_> = want.iter().map(|x| x * 0.5).collect();
    close(&half, &mix(&s, 50_000)?, 1e-7);
    // On a track with devices behind it, everything stays in time as well.
    let tone = Module::new(sound::Kind::Lowpass);
    let mut plain = plain;
    for t in [&mut plain.tracks[0], &mut s.tracks[0]] {
        t.lane.sound.enabled = true;
        t.lane.sound.insert(None, tone.clone())?;
    }
    let half: Vec<_> = mix(&plain, 50_000)?.iter().map(|x| x * 0.5).collect();
    close(&half, &mix(&s, 50_000)?, 1e-6);
    Ok(())
}
#[test]
fn a_replacer_among_layers_stays_in_step() -> Result<()> {
    let song = |replacer: bool| -> Result<Session> {
        let mut a = layer("A", Voice::Square);
        if replacer {
            let mut r = Rig::new(Kind::Replacer);
            r.add(layer("Struck", Voice::Saw));
            put(&mut r, "Mix", 0.);
            a.rig = Some(Box::new(r));
        }
        let lanes = vec![a, layer("B", Voice::Saw)];
        Ok(of(vec![with(
            keys(SOME, Voice::Sine)?,
            Kind::Layers,
            lanes,
        )]))
    };
    let want = mix(&song(false)?, 60_000)?;
    close(&want, &mix(&song(true)?, 60_000)?, 1e-6);
    Ok(())
}
#[test]
fn a_replacer_hears_how_loud_and_how_high_a_stroke_is() -> Result<()> {
    let peak = |s: &Session, from: usize| -> Result<f32> {
        let all = mix(s, 45_000)?;
        Ok(loud(&all[from * 2..(from + 4_000) * 2]))
    };
    let mut s = struck(
        &[(6_000, 0.9), (18_000, 0.08)],
        vec![layer("A", Voice::Saw)],
    )?;
    let same = [peak(&s, 6_000)?, peak(&s, 18_000)?];
    assert!((same[0] - same[1]).abs() < 1e-3 * same[0], "{same:?}");
    put(rig(&mut s), "Level to velocity", 1.);
    let own = [peak(&s, 6_000)?, peak(&s, 18_000)?];
    assert!(own[0] > own[1] * 1.3 && own[1] > 0., "{own:?}");
    // Below the threshold nothing happens.
    put(rig(&mut s), "Threshold", -12.);
    assert_eq!(peak(&s, 18_000)?, 0.);
    // A bass does not strike what listens to high sounds only.
    let bass = |n: u64| (n as f32 * 60. / RATE as f32 * std::f32::consts::TAU).sin() * 0.7;
    let hit = |n: u64| if n == 24_000 { 0.9 } else { 0. };
    let t = sound_of(60_000, |n| (bass(n) + hit(n)).clamp(-1., 1.))?;
    let mut s = of(vec![with(t, Kind::Replacer, vec![layer("A", Voice::Saw)])]);
    assert!(peak(&s, 2_000)? > 0.);
    put(rig(&mut s), "Low cut", 5_000.);
    assert_eq!(peak(&s, 2_000)?, 0.);
    assert_eq!(peak(&s, 19_000)?, 0.);
    assert!(peak(&s, 24_000)? > 0.);
    Ok(())
}
#[test]
fn nothing_is_allocated_while_a_sound_strikes() -> Result<()> {
    let hits: Vec<_> = (0..50).map(|i| (500 + i * 1_100, 0.5)).collect();
    let mut s = struck(&hits, vec![layer("A", Voice::Saw), layer("B", Voice::Sine)])?;
    put(rig(&mut s), "Hold", 10.);
    let mut g = Graph::new(&s, 0, false)?;
    let mut out = [[0.; 2]; BLOCK];
    g.block(&mut out)?;
    for i in 0..200 {
        let taken = allocations(|| {
            g.block(&mut out).unwrap();
        });
        assert_eq!(taken, 0, "block {i}");
    }
    Ok(())
}

/// A drum machine that plays these pads, with chains on some of them.
pub(super) fn kit(
    list: &[(u8, u8)],
    pads: Vec<(u8, Lane)>,
    set: &[(&str, f32)],
) -> Result<Session> {
    let mut t = keys(list, Voice::Saw)?;
    let mut patch = instruments::factory(instruments::Kind::Drums).swap_remove(0);
    for (id, value) in set {
        assert!(patch.set(id, *value), "{id}");
    }
    t.lane.sequence.as_mut().unwrap().play_with(patch);
    if pads.is_empty() {
        live(&mut t);
        return Ok(of(vec![t]));
    }
    let (at, lanes): (Vec<_>, Vec<_>) = pads.into_iter().unzip();
    let mut s = of(vec![with(t, Kind::Pads, vec![])]);
    let r = rig(&mut s);
    for (pad, lane) in at.into_iter().zip(lanes) {
        r.add(lane);
        r.cells.last_mut().unwrap().pad = Some(pad);
    }
    assert!(r.valid());
    Ok(s)
}
#[test]
fn chains_of_pads_go_on_beside_an_instrument_that_has_none() -> Result<()> {
    let list = [(39, 90), (45, 100)];
    let mut s = kit(&list, vec![(3, layer("Saw", Voice::Saw))], &[])?;
    let patch = instruments::Patch::new(instruments::Kind::Polysynth);
    let q = s.tracks[0].lane.sequence.as_mut().unwrap();
    q.play_with(patch);
    let got = mix(&s, 60_000)?;
    s.tracks[0].lane.rig = None;
    live(&mut s.tracks[0]);
    let plain = mix(&s, 60_000)?;
    assert!(got.iter().all(|x| x.is_finite()));
    assert!(loud(&got) > 0.05 && loud(&plain) > 0.05 && got != plain);
    Ok(())
}
#[test]
fn a_pad_with_a_chain_plays_that_through_its_own_strip() -> Result<()> {
    let list = [
        (36, 100),
        (39, 90),
        (38, 127),
        (39, 40),
        (42, 100),
        (36, 70),
    ];
    // Pads 3 and 4 are keys 38 and 39.
    let strip = [("pad04.gain", -6.), ("pad04.pan", 40.)];
    let mut group = Rig::new(Kind::Layers);
    group.cells.clear();
    group.add(layer("Saw", Voice::Saw));
    group.add(layer("Square", Voice::Square));
    let mut own = layer("Layers", Voice::Sine);
    own.rig = Some(Box::new(group));
    let got = mix(&kit(&list, vec![(3, own.clone())], &strip)?, 60_000)?;
    let empty = [("pad04.engine", 0.), ("pad04.model", 0.)];
    let rest = mix(&kit(&list, vec![], &empty)?, 60_000)?;
    let alone: Vec<_> = list
        .iter()
        .map(|&(k, v)| (if k == 39 { 60 } else { 1 }, v))
        .collect();
    let mut t = keys(&alone, Voice::Saw)?;
    t.lane
        .sequence
        .as_mut()
        .unwrap()
        .notes
        .retain(|n| n.key == 60);
    let mut s = of(vec![with(t, Kind::Layers, vec![])]);
    s.tracks[0].lane.rig = own.rig.clone();
    let chain = mix(&s, 60_000)?;
    let level = 10f32.powf(-6. / 20.);
    let sum = rest.iter().zip(&chain).enumerate();
    let want: Vec<_> = sum
        .map(|(i, (a, b))| a + b * level * if i % 2 == 0 { 0.6 } else { 1. })
        .collect();
    assert!(loud(&chain) > 0.05 && loud(&rest) > 0.05);
    close(&want, &got, 1e-5);
    // Its solo leaves out the pads of the kit, its mute only itself.
    let solo = [strip[0], strip[1], ("pad04.solo", 1.)];
    let got = mix(&kit(&list, vec![(3, own.clone())], &solo)?, 60_000)?;
    let only: Vec<_> = want.iter().zip(&rest).map(|(a, b)| a - b).collect();
    close(&only, &got, 1e-5);
    let mute = [("pad04.mute", 1.)];
    let got = mix(&kit(&list, vec![(3, own)], &mute)?, 60_000)?;
    close(&rest, &got, 1e-5);
    Ok(())
}
#[test]
fn pads_choke_each_other_with_and_without_chains() -> Result<()> {
    let list = [(39, 100), (1, 1), (41, 100), (1, 1), (39, 100)];
    let song = |group: f32, engine: f32, saw: bool| -> Result<Vec<f32>> {
        let set = [
            ("pad04.choke", 3.),
            ("pad06.choke", group),
            ("pad06.engine", engine),
            ("pad06.model", 0.),
            ("pad06.decay", 4_000.),
        ];
        let mut own = layer("Long", Voice::Saw);
        own.mute = !saw;
        let mut s = kit(&list, vec![(3, own)], &set)?;
        let q = s.tracks[0].lane.sequence.as_mut().unwrap();
        q.notes.retain(|n| n.key > 1);
        q.notes[0].len = STEP * 3;
        mix(&s, 50_000)
    };
    let part = |x: &[f32], from: usize, to: usize| loud(&x[from * 2..to * 2]);
    // The empty pad 6 chokes the chain on pad 4, which then plays again.
    let free = song(0., 0., true)?;
    let shut = song(3., 0., true)?;
    assert!(part(&free, 12_200, 17_000) > 0.02);
    assert_eq!(part(&shut, 12_097, 24_000), 0.);
    assert_eq!(free[..24_000], shut[..24_000]);
    assert!(part(&shut, 24_000, 27_000) > 0.02);
    // The chain chokes the pad without one.
    let free = song(0., 8., false)?;
    let shut = song(3., 8., false)?;
    assert!(part(&free, 26_000, 40_000) > 1e-3);
    assert!(part(&shut, 13_000, 24_000) > 1e-3);
    assert_eq!(part(&shut, 26_000, 40_000), 0.);
    Ok(())
}

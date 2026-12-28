// SPDX-License-Identifier: GPL-3.0-or-later
//! The cue, the crossfader and what is deactivated, as they are heard.
use super::{
    automation::{Curve, Param, Point, Shape},
    device_tests::allocations,
    graph_tests::assert_same,
    master::{Law, Side},
    phones::{Beat, Setup},
    pool::Pool,
    routing::{Output as Way, Send},
    simulated::Output,
    sound::{Kind, Module},
    tests::render,
    *,
};
use std::time::Instant;
use tempfile::tempdir;

/// A track with the same value in every frame, or whatever `x` says.
fn track(frames: u64, x: impl Fn(u64) -> f32) -> Result<session::Track> {
    let mut t = session::create("Source".into(), |w| {
        for n in 0..frames {
            w.write_sample(x(n))?;
            w.write_sample(-x(n) / 2.)?;
        }
        Ok(())
    })?;
    (t.lane.volume, t.lane.pan) = (1., 0.);
    Ok(t)
}
fn noise(n: u64) -> f32 {
    ((n * 7919 + 13) % 601) as f32 / 1200. - 0.25
}
/// Three tracks: noise, and two with a level of their own.
fn song(frames: u64) -> Result<Session> {
    let mut s = Session {
        master: 1.,
        ..Session::default()
    };
    s.tracks.push(track(frames, noise)?);
    s.tracks.push(track(frames, |_| 0.25)?);
    s.tracks.push(track(frames, |_| 0.125)?);
    Ok(s)
}
pub(super) fn listen(s: &Session, apart: bool) -> Result<(Playback, Output)> {
    let roll = takes::Roll {
        phones: Setup {
            apart,
            preview: false,
        },
        ..Default::default()
    };
    Playback::simulated_roll(s, 0, false, RATE, None, roll)
}
/// Blocks of a device with so many outputs, one list for each output.
pub(super) fn hear(out: &mut Output, outputs: usize, blocks: usize) -> Vec<Vec<f32>> {
    let mut all = vec![vec![]; outputs];
    for _ in 0..blocks {
        for frame in out.wide(512, outputs).chunks_exact(outputs) {
            all.iter_mut().zip(frame).for_each(|(o, x)| o.push(*x));
        }
    }
    all
}
fn step(x: &[f32]) -> f32 {
    let steps = x.windows(2).map(|w| (w[1] - w[0]).abs());
    steps.fold(0., f32::max)
}

#[test]
fn a_cue_with_outputs_of_its_own_leaves_the_mix_alone() -> Result<()> {
    let mut s = song(60_000)?;
    let bus = s.routing.add("Bus")?;
    s.tracks[2].lane.routing.output = Way::Bus(bus);
    s.routing.buses[0].gain = 0.5;
    let (_p, mut out) = listen(&s, true)?;
    let plain = hear(&mut out, 4, 20);
    assert!(plain[2..].iter().flatten().all(|x| *x == 0.));
    // Behind the inserts and ahead of the fader, whatever the mix has of it.
    s.tracks[0].lane.routing.cue = true;
    s.tracks[1].lane.routing.cue = true;
    s.routing.buses[0].cue = true;
    s.routing.master.cue = 0.5;
    let mut quiet = s.clone();
    let (_p, mut out) = listen(&s, true)?;
    let cued = hear(&mut out, 4, 20);
    assert!(cued[..2] == plain[..2], "the mix has changed");
    for (n, x) in cued[2].iter().enumerate().skip(BLOCK) {
        let want = (noise(n as u64) + 0.25 + 0.125) / 2.;
        assert!((x - want).abs() < 1e-6, "{n}: {x} {want}");
    }
    // Tracks that the mix does without are still heard here.
    quiet.tracks[0].lane.mute = true;
    quiet.tracks[1].lane.volume = 0.;
    quiet.routing.buses[0].mute = true;
    let (_p, mut out) = listen(&quiet, true)?;
    let all = hear(&mut out, 4, 20);
    assert!(all[..2].iter().flatten().all(|x| *x == 0.));
    assert!(all[2] == cued[2] && all[3] == cued[3]);
    Ok(())
}
#[test]
fn the_cue_goes_to_the_pair_that_was_chosen() {
    use io::{Feed, Jack, Section};
    // The first two belong to the mix, and a pair has to be there.
    for (cue, outputs, want) in [
        (None, 8, None),
        (Some(0), 8, None),
        (Some(2), 2, None),
        (Some(2), 4, Some(2)),
        (Some(3), 4, None),
        (Some(6), 8, Some(6)),
        (Some(8), 8, None),
    ] {
        let section = Section {
            cue: cue.map(Jack::Pair),
            ..Default::default()
        };
        let own = !section.blends(outputs);
        assert_eq!(own.then_some(cue).flatten(), want, "{cue:?} {outputs}");
        let ways = io::wiring::ways(&section, &[Feed::Master, Feed::Cue], outputs);
        let first = want.unwrap_or(0) as usize;
        let heard = ways.iter().filter(|w| w.gain > 0.);
        let to: Vec<_> = heard.map(|w| (w.strand, w.channels)).collect();
        assert_eq!(to, [(0, [0, 1]), (1, [first, first + 1])], "{cue:?}");
    }
}
#[test]
fn a_shared_output_blends_the_mix_and_the_cue() -> Result<()> {
    let mut s = song(60_000)?;
    s.tracks[0].lane.mute = true;
    s.tracks[1].lane.routing.cue = true;
    s.tracks[1].lane.mute = true;
    // The mix is an eighth, and the cue a quarter.
    let at = |s: &Session| -> Result<f32> {
        let (_p, mut out) = listen(s, false)?;
        Ok(hear(&mut out, 2, 4)[0][1500])
    };
    for (blend, want) in [(0., 0.125), (0.25, 0.25), (0.5, 0.375), (1., 0.25)] {
        s.routing.master.blend = blend;
        assert!((at(&s)? - want).abs() < 1e-6, "{blend}");
    }
    // While it plays the knob moves without a click.
    let (p, mut out) = listen(&s, false)?;
    let mut all = hear(&mut out, 2, 8)[0].split_off(BLOCK);
    for blend in [0., 0.7, 0.3] {
        s.routing.master.blend = blend;
        p.update_desk(&s);
        all.extend(hear(&mut out, 2, 16).remove(0));
    }
    s.tracks[1].lane.routing.cue = false;
    s.tracks[2].lane.routing.cue = true;
    p.update_desk(&s);
    all.extend(hear(&mut out, 2, 16).remove(0));
    assert!(step(&all) < 0.002, "a step of {}", step(&all));
    // The mix alone and then the cue, which is another track by now.
    let last = all.last().unwrap();
    assert!((last - 0.125 - 0.6 * 0.125).abs() < 1e-4, "{last}");
    Ok(())
}
#[test]
fn the_metronome_goes_where_it_is_sent() -> Result<()> {
    let mut s = song(200_000)?;
    for t in &mut s.tracks {
        t.lane.mute = true;
    }
    let peak = |x: &[f32]| x.iter().fold(0f32, |a, x| a.max(x.abs()));
    for (beat, main, cue) in [
        (Beat::Main, true, false),
        (Beat::Cue, false, true),
        (Beat::Both, true, true),
    ] {
        let (p, mut out) = listen(&s, true)?;
        p.click_to(beat);
        p.click(true);
        hear(&mut out, 4, 20);
        // The next two beats.
        let all = hear(&mut out, 4, 96);
        let found = (peak(&all[0]) > 0.01, peak(&all[2]) > 0.01);
        assert_eq!(found, (main, cue), "{beat:?}");
    }
    Ok(())
}
#[test]
fn previews_go_where_the_cue_goes() -> Result<()> {
    let s = song(60_000)?;
    let preview = |apart| -> Result<_> {
        let phones = Setup {
            apart,
            preview: true,
        };
        let roll = takes::Roll {
            phones,
            ..Default::default()
        };
        let (_p, mut out) = Playback::simulated_roll(&s, 0, false, RATE, None, roll)?;
        Ok(hear(&mut out, if apart { 4 } else { 2 }, 4))
    };
    let (own, shared) = (preview(true)?, preview(false)?);
    assert!(own[..2].iter().flatten().all(|x| *x == 0.));
    assert!(own[2] == shared[0] && own[3] == shared[1]);
    assert!(own[2][600..].iter().any(|x| x.abs() > 0.1));
    Ok(())
}
#[test]
fn no_export_ever_has_the_cue() -> Result<()> {
    let mut s = song(20_000)?;
    let bus = s.routing.add("Bus")?;
    s.tracks[2].lane.routing.output = Way::Bus(bus);
    let dir = tempdir()?;
    let written = |s: &Session, name: &str| -> Result<Vec<Vec<u8>>> {
        let mix = dir.path().join(format!("{name}.wav"));
        let stems = dir.path().join(format!("{name}.stems"));
        export(s, &mix)?;
        export(s, &stems)?;
        // Everything in the folder and in the one for the buses.
        let (mut files, mut folders) = (vec![mix], vec![stems]);
        while let Some(folder) = folders.pop() {
            for f in std::fs::read_dir(folder)? {
                let f = f?.path();
                if f.is_dir() { &mut folders } else { &mut files }.push(f);
            }
        }
        files.sort_by_key(|f| {
            f.strip_prefix(dir.path().join(format!("{name}.stems")))
                .map(Path::to_owned)
                .ok()
        });
        files.iter().map(|f| Ok(std::fs::read(f)?)).collect()
    };
    let plain = written(&s, "plain")?;
    s.tracks[0].lane.routing.cue = true;
    s.routing.buses[0].cue = true;
    s.routing.master.blend = 1.;
    s.routing.master.cue = 2.;
    assert!(written(&s, "cued")? == plain);
    assert!(plain.len() > 4);
    Ok(())
}

/// One curve of the crossfader over the song.
fn slide(s: &mut Session, points: &[(u64, f32)]) {
    let points = points.iter();
    s.routing.master.curves = vec![Curve {
        param: Param::Crossfade,
        label: String::new(),
        points: points
            .map(|(at, v)| Point::new(*at, *v, Shape::Linear))
            .collect(),
    }];
}
#[test]
fn the_crossfader_is_exact_at_its_ends_and_in_the_middle() -> Result<()> {
    let mut s = song(4_000)?;
    s.tracks.remove(0);
    s.tracks[0].lane.routing.side = Some(Side::A);
    s.tracks[1].lane.routing.side = Some(Side::B);
    let half = std::f32::consts::FRAC_1_SQRT_2;
    for (law, at, [a, b]) in [
        (Law::Power, 0., [1., 0.]),
        (Law::Power, 0.5, [half, half]),
        (Law::Power, 1., [0., 1.]),
        (Law::Linear, 0., [1., 0.]),
        (Law::Linear, 0.5, [0.5, 0.5]),
        (Law::Linear, 1., [0., 1.]),
        (Law::Cut, 0., [1., 0.]),
        (Law::Cut, 0.5, [1., 1.]),
        (Law::Cut, 1., [0., 1.]),
    ] {
        (s.routing.master.law, s.routing.master.fade) = (law, at);
        let mix = render(&s)?;
        let want = 0.25 * a + 0.125 * b;
        for x in mix.iter().step_by(2) {
            assert!((x - want).abs() < 1e-6, "{law:?} at {at}: {x} for {want}");
        }
    }
    Ok(())
}
#[test]
fn late_tracks_meet_the_crossfader_where_it_was_for_them() -> Result<()> {
    let mut s = song(30_000)?;
    s.tracks.truncate(1);
    s.tracks.push(s.tracks[0].clone());
    s.tracks[1].lane.routing.id = 0;
    let mut one = s.clone();
    one.tracks.truncate(1);
    // Late by the length of a window, and the same sound otherwise.
    s.tracks[0].lane.sound.enabled = true;
    s.tracks[0].lane.sound.insert(None, {
        let mut m = Module::new(Kind::PitchPlus);
        let at = m.kind.specs().iter().position(|s| s.name == "Pitch");
        m.params[at.unwrap()] = 0.;
        m
    })?;
    s.tracks[0].lane.routing.side = Some(Side::A);
    s.tracks[1].lane.routing.side = Some(Side::B);
    s.routing.master.law = Law::Linear;
    slide(
        &mut s,
        &[(0, 0.), (9_000, 1.), (15_000, 0.2), (29_000, 0.9)],
    );
    assert!(Graph::new(&s, 0, false)?.delay() > 0);
    // Both sides have the same noise, and their gains add up to one.
    let (mix, plain) = (render(&s)?, render(&one)?);
    for (n, (x, y)) in mix.iter().zip(&plain).enumerate() {
        assert!((x - y).abs() < 1e-4, "sample {n}: {x} {y}");
    }
    assert!(assert_same(&s, 1, 30_000, 1)?);
    Ok(())
}
#[test]
fn the_crossfader_moves_without_clicks_while_it_plays() -> Result<()> {
    let mut s = song(400_000)?;
    s.tracks.remove(0);
    s.tracks[0].lane.routing.side = Some(Side::A);
    s.routing.master.fade = 0.;
    let (p, mut out) = listen(&s, false)?;
    let mut all = hear(&mut out, 2, 4).remove(0);
    for (at, law, side) in [
        (1., Law::Power, Side::A),
        (0.5, Law::Power, Side::A),
        (0.5, Law::Cut, Side::A),
        (0.5, Law::Linear, Side::A),
    ] {
        (s.routing.master.fade, s.routing.master.law) = (at, law);
        s.tracks[0].lane.routing.side = Some(side);
        p.update(&s);
        all.extend(hear(&mut out, 2, 24).remove(0));
    }
    assert!((all[all.len() - 1] - 0.25).abs() < 1e-4);
    assert!(step(&all) < 0.002, "a step of {}", step(&all));
    Ok(())
}

fn plan(s: &Session) -> Result<Vec<bool>> {
    let g = Graph::new(s, 0, false)?;
    Ok((0..s.tracks.len()).map(|i| g.plan.holds(i)).collect())
}
#[test]
fn a_deactivated_track_costs_nothing_and_comes_back_as_it_was() -> Result<()> {
    let mut s = song(20_000)?;
    let bus = s.routing.add("Bus")?;
    s.routing.buses[0].effects.enabled = true;
    s.routing.buses[0]
        .effects
        .insert(None, Module::new(Kind::Eq))?;
    s.tracks[1].lane.routing.sends = vec![Send {
        bus,
        level: 1.,
        pre: true,
    }];
    s.tracks[0].lane.sound.enabled = true;
    s.tracks[0]
        .lane
        .sound
        .insert(None, Module::new(Kind::PitchPlus))?;
    let delay = |s: &Session| Graph::new(s, 0, false).map(|g| g.delay());
    assert!(delay(&s)? > 0 && plan(&s)? == [true; 3]);
    let (whole, all) = (render(&s)?, s.clone());
    // Without its latency, and as if it had never been there.
    s.tracks[0].lane.rest.track = true;
    let mut without = s.clone();
    without.tracks[0] = track(20_000, |_| 0.)?;
    assert_eq!(plan(&s)?, [false, true, true]);
    assert_eq!(delay(&s)?, 0);
    assert!(render(&s)? == render(&without)?);
    // The send of a deactivated track is silent too.
    s.tracks[1].lane.rest.track = true;
    without.tracks[1] = track(20_000, |_| 0.)?;
    assert!(render(&s)? == render(&without)?);
    // And so is one to a bus that is deactivated.
    s.tracks[1].lane.rest.track = false;
    s.routing.buses[0].off = true;
    let mut none = s.clone();
    none.tracks[1].lane.routing.sends.clear();
    assert!(render(&s)? == render(&none)?);
    assert!(assert_same(&s, 2, 20_000, 1)?);
    // A file in between changes nothing about it.
    let dir = tempdir()?;
    let path = dir.path().join("resting.tcs");
    s.save(&path, false)?;
    let mut s = Session::open(&path)?;
    assert!(s.tracks[0].lane.rest.track && s.routing.buses[0].off);
    s.tracks[0].lane.rest.track = false;
    s.routing.buses[0].off = false;
    assert!(s.tracks[0].lane == all.tracks[0].lane && s.routing == all.routing);
    assert!(render(&s)? == whole);
    Ok(())
}
/// A gate and a follower that listen to a deactivated bus ahead of its fader
/// hear nothing, whatever is still sent there, on any number of threads.
#[test]
fn nothing_is_heard_of_a_bus_that_is_deactivated() -> Result<()> {
    use modulation::{Home, Kind as Mover, Modulator};
    let mut s = song(20_000)?;
    let bus = s.routing.add("Off")?;
    let send = |level| Send {
        bus,
        level,
        pre: true,
    };
    s.tracks[1].lane.routing.sends = vec![send(1.)];
    s.tracks[0].lane.routing.dynamics = routing::Dynamics {
        key: routing::Key::Bus(bus),
        pre: true,
        mode: routing::Mode::Gate,
        ..Default::default()
    };
    let other = s.routing.add("Moved")?;
    s.tracks[2].lane.routing.output = Way::Bus(other);
    let key = routing::track_key(&mut s, 1)?;
    let b = &mut s.routing.buses[1];
    let mut m = Modulator::new(Mover::Follower, Home::Track);
    m.key = bus;
    let id = b.modulation.add(m)?;
    b.modulation
        .connect(id, 0, Param::Volume, -1., String::new())?;
    b.dynamics.key = key;
    let whole = render(&s)?;
    s.routing.buses[0].off = true;
    let mut none = s.clone();
    none.tracks[1].lane.routing.sends.clear();
    let quiet = render(&s)?;
    assert!(quiet != whole && quiet == render(&none)?);
    assert!(assert_same(&s, 3, 20_000, 1)?);
    Ok(())
}
#[test]
fn deactivated_devices_and_clips_are_as_good_as_gone() -> Result<()> {
    let mut s = song(20_000)?;
    let plain = render(&s)?;
    let l = &mut s.tracks[0].lane;
    l.sound.enabled = true;
    let at = l.sound.insert(None, Module::new(Kind::PitchPlus))?;
    l.chain = vec![session::Device::new(Fx::Drive)];
    let whole = render(&s)?;
    assert!(whole != plain);
    s.tracks[0].lane.sound.modules[at].off = true;
    s.tracks[0].lane.chain[0].off = true;
    assert_eq!(Graph::new(&s, 0, false)?.delay(), 0);
    assert!(render(&s)? == plain);
    s.tracks[0].lane.sound.modules[at].off = false;
    s.tracks[0].lane.chain[0].off = false;
    assert!(render(&s)? == whole);
    // A clip that is deactivated does not play, wherever it is.
    let mut s = song(20_000)?;
    s.tracks[0].lane.clips[0].off = true;
    let mut without = s.clone();
    without.tracks[0].lane.clips[0].off = false;
    without.tracks[0].lane.clips[0].silent = true;
    assert!(render(&s)? == render(&without)?);
    s.tracks[0].lane.slots = Some(vec![Some(s.tracks[0].lane.clips[0].clone())]);
    assert!(s.awake().tracks[0].lane.slot(0).is_none());
    Ok(())
}
/// Without optimization there is only time for some of them.
const SOME: usize = if cfg!(debug_assertions) { 4 } else { 1 };

/// Turn something off and on again: off it is as good as `without`, and on it
/// is what it was, also after a file has been in between.
pub(super) fn rests(
    s: &mut Session,
    without: &Session,
    what: &str,
    f: impl Fn(&mut Session, bool),
) -> Result<bool> {
    let (whole, was) = (render(s)?, s.clone());
    f(s, true);
    let dir = tempdir()?;
    let path = dir.path().join("resting.tcs");
    s.save(&path, false)?;
    let mut again = Session::open(&path)?;
    assert!(render(s)? == render(without)?, "{what} is still there");
    assert!(render(&again)? == render(without)?, "{what} in a file");
    f(&mut again, false);
    f(s, false);
    for (now, was) in s.tracks.iter().zip(&was.tracks) {
        assert!(now.lane == was.lane, "{what} is not what it was");
    }
    assert!(render(&again)? == whole, "{what} is not back");
    Ok(whole != render(without)?)
}
#[test]
fn every_sound_device_can_be_deactivated() -> Result<()> {
    let mut heard = 0;
    let kinds = Kind::ALL.into_iter().filter(|k| *k != Kind::Plugin);
    for kind in kinds {
        let plain = song(12_000)?;
        let mut s = plain.clone();
        let l = &mut s.tracks[0].lane;
        l.sound.enabled = true;
        l.sound.insert(None, Module::new(kind))?;
        let other = rests(&mut s, &plain, kind.name(), |s, off| {
            s.tracks[0].lane.sound.modules[0].off = off;
        })?;
        heard += usize::from(other);
    }
    assert!(heard > 40, "{heard}");
    Ok(())
}
/// A second of keys that everything has something to do with.
fn tune() -> session::Sequence {
    let mut seq = session::Sequence::new(120, 1);
    let hit = |i: u32| session::Note {
        tick: i * 120,
        key: 36 + (i * 5 % 16) as u8,
        len: 90,
        velocity: 60 + i as u8,
        expression: Default::default(),
        ops: Default::default(),
    };
    seq.notes = (0..12).map(hit).collect();
    seq.seed = 7;
    seq
}
fn keyed(seq: session::Sequence) -> Result<Session> {
    let mut s = Session {
        master: 1.,
        ..Session::default()
    };
    let t = match seq.patch.is_some() {
        true => session::sequence::instrument_track("Keys".into(), seq, 0, vec![])?,
        false => session::sequence_track("Keys".into(), seq, session::Voice::Saw, 0, &[])?,
    };
    s.tracks.push(t);
    Ok(s)
}
fn rewrite(s: &mut Session, f: impl FnOnce(&mut session::Sequence)) {
    let (voice, swing) = (s.tracks[0].lane.voice, s.tracks[0].lane.swing);
    let mut seq = s.tracks[0].sequence().unwrap();
    f(&mut seq);
    s.resequence(0, seq, voice, swing).unwrap();
}
#[test]
fn every_note_effect_can_be_deactivated() -> Result<()> {
    use session::notefx::{Device, Kind, Program};
    let plain = keyed(tune())?;
    let mut heard = 0;
    for kind in Kind::ALL {
        let mut seq = tune();
        let mut d = Device::new(kind);
        if kind == Kind::Patch {
            d.patch = Some(Program::new(modular::Patch::preset(38))?);
        }
        seq.fx.0.push(d);
        let other = rests(&mut keyed(seq)?, &plain, kind.name(), |s, off| {
            rewrite(s, |q| q.fx.0[0].off = off);
        })?;
        heard += usize::from(other);
    }
    // The others leave notes as they are until they are set to something.
    assert!(heard > 11, "{heard}");
    Ok(())
}
#[test]
fn instruments_pads_and_patches_can_be_deactivated() -> Result<()> {
    use instruments::{percussion, Kind as Player, Patch};
    let mut none = keyed(tune())?;
    rewrite(&mut none, |q| q.notes.clear());
    for kind in Player::ALL.into_iter().step_by(SOME) {
        let mut seq = tune();
        match kind {
            // That one needs samples, and has a test of its own below.
            Player::Sampler => continue,
            Player::Drums => {
                let mut p = Patch::new(kind);
                (0..16).for_each(|i| p.dress(i, 1 + i % (percussion::NAMES.len() - 1)));
                seq.play_with(p);
            }
            _ => seq.play_with(instruments::factory(kind).swap_remove(0)),
        }
        let name = format!("{kind:?}");
        let other = rests(&mut keyed(seq)?, &none, &name, |s, off| {
            s.tracks[0].lane.rest.instrument = off;
        })?;
        assert!(other, "{name} is silent");
    }
    let mut s = none.clone();
    s.tracks[0] = graph_tests::sampled()?;
    assert!(rests(&mut s, &none, "the sampler", |s, off| {
        s.tracks[0].lane.rest.instrument = off;
    })?);
    // A pad that is off is a pad that nobody plays.
    let mut p = Patch::new(Player::Drums);
    (0..16).for_each(|i| p.dress(i, 1 + i));
    let mut seq = tune();
    seq.play_with(p);
    let mut s = keyed(seq)?;
    let base = 36;
    let mut without = s.clone();
    rewrite(&mut without, |q| q.notes.retain(|n| n.key != base + 5));
    assert!(rests(&mut s, &without, "a pad", |s, off| {
        rewrite(s, |q| q.patch.as_mut().unwrap().rest_pad(5, off));
    })?);
    // The patch of a track, with what it offers to modulators.
    let mut s = song(12_000)?;
    let mut plain = s.clone();
    s.tracks[0].lane.modular = modular::Patch::preset(0);
    s.tracks[0].lane.modular.enabled = true;
    plain.tracks[0].lane.modular = Default::default();
    rests(&mut s, &plain, "a patch", |s, off| {
        s.tracks[0].lane.rest.patch = off;
    })?;
    Ok(())
}
/// A modulator in a deactivated device moves nothing. One that listens to a
/// deactivated track hears silence.
#[test]
fn modulators_of_deactivated_parts_rest() -> Result<()> {
    use modulation::{Home, Kind as Mover, Modulator};
    let owner = automation::Owner::Track(1);
    let plain = {
        let mut s = song(20_000)?;
        s.tracks[1].lane.sound.enabled = true;
        s.tracks[1]
            .lane
            .sound
            .insert(None, Module::new(Kind::Gain))?;
        s
    };
    let mut s = plain.clone();
    let id = s.tracks[1].lane.sound.modules[0].id;
    let list = modulation::all_mut(&mut s, owner).unwrap();
    let m = list.add(Modulator::new(Mover::ALL[0], Home::Module(id)))?;
    modulation::assign(&mut s, owner, m, 0, &Param::Volume, -0.5)?;
    assert!(
        rests(&mut s, &plain, "a modulator", |s, off| {
            s.tracks[1].lane.sound.modules[0].off = off;
        })? || Mover::ALL[0].listens()
    );
    // The follower of another track.
    let mut s = plain.clone();
    let key = routing::track_key(&mut s, 0)?;
    let routing::Key::Track(from) = key else {
        anyhow::bail!("no key");
    };
    let kind = Mover::ALL.into_iter().find(|k| k.listens()).unwrap();
    let mut follower = Modulator::new(kind, Home::Track);
    follower.key = from;
    let m = modulation::all_mut(&mut s, owner).unwrap().add(follower)?;
    modulation::assign(&mut s, owner, m, 0, &Param::Volume, -0.5)?;
    let mut silent = s.clone();
    silent.tracks[0] = track(20_000, |_| 0.)?;
    silent.tracks[0].lane.routing.id = from;
    rests(&mut s, &silent, "what a follower hears", |s, off| {
        s.tracks[0].lane.rest.track = off;
    })?;
    assert!(assert_same(&s, 3, 20_000, 1)?);
    Ok(())
}
#[test]
fn whatever_is_deactivated_while_it_plays_fades_out_and_in() -> Result<()> {
    let mut s = song(900_000)?;
    s.tracks.remove(0);
    let bus = s.routing.add("Bus")?;
    s.tracks[1].lane.routing.output = Way::Bus(bus);
    s.tracks[1].lane.chain = vec![session::Device::new(Fx::Drive)];
    let (p, mut out) = listen(&s, false)?;
    let mut all = hear(&mut out, 2, 8).remove(0);
    let level = all[all.len() - 1];
    let mut levels = vec![];
    type Turn = fn(&mut Session, bool);
    let turns: [Turn; 4] = [
        |s, off| s.tracks[0].lane.rest.track = off,
        |s, off| s.routing.buses[0].off = off,
        |s, off| s.tracks[1].lane.chain[0].off = off,
        |s, off| s.tracks[0].lane.clips[0].off = off,
    ];
    for turn in turns {
        for off in [true, false] {
            turn(&mut s, off);
            assert!(p.replace_graph(&s, false)?);
            out.settle();
            all.extend(hear(&mut out, 2, 40).remove(0));
            levels.push(all[all.len() - 1]);
        }
    }
    for pair in levels.as_chunks::<2>().0 {
        assert!((pair[0] - level).abs() > 0.001, "{levels:?}");
        assert!((pair[1] - level).abs() < 1e-4, "{levels:?} {level}");
    }
    assert!(step(&all) < 0.003, "a step of {}", step(&all));
    Ok(())
}

/// All of it at once, with nothing taken from the heap.
#[test]
fn blocks_with_all_of_it_do_not_allocate() -> Result<()> {
    let mut s = song(300_000)?;
    let bus = s.routing.add("Bus")?;
    s.tracks[0].lane.routing.output = Way::Bus(bus);
    s.tracks[0].lane.routing.cue = true;
    s.tracks[0].lane.routing.side = Some(Side::A);
    s.routing.buses[0].side = Some(Side::B);
    s.routing.buses[0].cue = true;
    s.tracks[2].lane.rest.track = true;
    slide(&mut s, &[(0, 0.), (250_000, 1.)]);
    s.launcher.scenes = vec![Default::default(); 2];
    for scene in &mut s.launcher.scenes {
        scene.follow = Some(session::follow::Follow {
            then: session::follow::Then::Random,
            bars: 1,
        });
    }
    let mut slot = s.tracks[0].lane.clips[0].clone();
    slot.len = 30_000;
    slot.set_cue(|c| {
        c.beats = 1;
        c.chance = 50;
        c.then(Some(session::launcher::After::Random));
        c.second = Some(session::launcher::After::Again);
    });
    s.tracks[0].lane.slots = Some(vec![Some(slot.clone()), Some(slot)]);
    for threads in [1, 4] {
        let mut g = Graph::new(&s, 0, false)?;
        g.pool = Pool::offline(threads);
        let (tx, _rx) = mpsc::channel();
        g.command(performance::Command::Launch(None, Some(0)), &tx);
        let mut out = [[0.; 2]; BLOCK];
        let mut some = 0;
        for block in 0..900 {
            let tracks = [block % 40 < 20, false, false];
            let count = allocations(|| {
                g.listen_to(&tracks, &[(bus, block % 30 < 15)]);
                g.desk.rest(([0.5, 0.5, 0.5], Law::ALL[block / 100 % 3]));
                g.block(&mut out).unwrap();
            });
            // Files are read into memory that is there from the first time
            // on, and what was launched is told over a channel.
            some += (count > 0 && block > 2) as usize;
            assert!(count < 8, "{count} in block {block}");
        }
        assert!(some < 40, "{some} of 900 blocks");
    }
    Ok(())
}
/// How long a device has to wait makes no difference to what it gets.
#[test]
fn the_cue_keeps_step_at_other_rates() -> Result<()> {
    let mut s = song(30_000)?;
    s.tracks.truncate(1);
    s.tracks[0].lane.routing.cue = true;
    let phones = Setup {
        apart: true,
        preview: false,
    };
    let roll = takes::Roll {
        phones,
        ..Default::default()
    };
    let (_p, mut out) = Playback::simulated_roll(&s, 0, false, 96_000, None, roll)?;
    let began = Instant::now();
    let all = hear(&mut out, 4, 60);
    assert!(began.elapsed() < Duration::from_secs(60));
    // The tap opens within the first block.
    let both = all[0].iter().zip(&all[2]).enumerate();
    for (n, (mix, cue)) in both.skip(BLOCK * 4) {
        assert!((mix - cue).abs() < 1e-6, "{n}");
    }
    Ok(())
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! The mix has to be the same bit by bit for any number of threads. Projects
//! are made up at random from everything that a mix can contain.
use super::{
    automation::{self, Curve, Owner, Point, Shape},
    device_tests::allocations,
    exact::Exact,
    instruments, modular,
    modulation::{self, Home, Input, Kind as Mover, Modulator},
    performance::Command,
    pool::Pool,
    routing::{self, Key, Output, Send},
    sound, trim, typed, *,
};
use session::{
    control,
    elastic::Edit,
    expression::{Curves as Bends, Lane, LIFE},
    launcher::{After, Quantum},
    notefx::{Chain, Device as Effector, Kind as Note},
    stretch::Mode,
    takes::{self, Input as Source_},
    Clip, Device, Marker, Sequence, Voice,
};
use std::time::Instant;

#[path = "graph_tests/chosen.rs"]
pub(super) mod chosen;
#[path = "graph_tests/deeper.rs"]
mod deeper;
#[path = "graph_tests/marks.rs"]
mod marks;
pub(super) use marks::{known, throws};
#[path = "graph_tests/steps.rs"]
mod steps;
#[path = "graph_tests/union.rs"]
pub(crate) mod union;

/// Numbers that look random and are the same in every run.
struct Dice(u64);
impl Dice {
    fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 >> 16
    }
    /// Below `n`.
    fn of(&mut self, n: usize) -> usize {
        self.next() as usize % n.max(1)
    }
    /// True once in `n` times.
    fn one(&mut self, n: usize) -> bool {
        self.of(n) == 0
    }
    fn real(&mut self) -> f32 {
        (self.next() % 10_001) as f32 / 10_000.
    }
    fn pick<T: Clone>(&mut self, all: &[T]) -> T {
        all[self.of(all.len())].clone()
    }
}

/// Without optimization there is only time for a few of them.
const SLOW: bool = cfg!(debug_assertions);
/// Songs last about this long.
const LEN: u64 = if SLOW { 20_000 } else { 70_000 };

pub(super) fn noise(frames: u64, seed: u64) -> Result<session::Track> {
    session::create("Noise".into(), |w| {
        let mut dice = Dice::new(seed);
        for n in 0..frames {
            // Bursts, so that gates and followers have something to do.
            let level = (-((n % 12_000) as f32) / 3_000.).xexp() * 0.5;
            w.write_sample((dice.real() - 0.5) * level)?;
            w.write_sample((dice.real() - 0.5) * level)?;
        }
        Ok(())
    })
}
fn notes(d: &mut Dice, live: bool) -> Sequence {
    let mut seq = Sequence::new(120, 1);
    seq.notes = (0..3 + d.of(6) as u32)
        .map(|i| session::Note {
            tick: i * 210,
            key: 36 + d.of(40) as u8,
            len: 100 + d.of(140) as u32,
            velocity: 40 + d.of(80) as u8,
            expression: Default::default(),
            ops: Default::default(),
        })
        .collect();
    seq.seed = d.next() as u32;
    // Some notes bend, swell and wander while they sound.
    for n in seq.notes.iter_mut() {
        for lane in Lane::ALL {
            if d.one(6) {
                let (low, high) = lane.range();
                let some = |d: &mut Dice| {
                    let v = low as f32 + d.real() * (high - low) as f32;
                    // Eight octaves up would only be silent.
                    lane.fit(if lane == Lane::Pitch { v / 8. } else { v })
                };
                let points = vec![(0, some(d)), (d.of(LIFE as usize) as u16, some(d))];
                n.expression.curves = Bends::with(&n.expression.curves, lane, points);
            }
        }
    }
    if live {
        // Played by the mix itself instead of ahead of it.
        let kinds = [Note::Humanize, Note::Echo, Note::Chord, Note::Arpeggiator];
        seq.fx = Chain(vec![Effector::new(d.pick(&kinds))]);
        seq.notes[0].ops.chance = 70;
    }
    seq
}
/// Instruments take turns, so that a few songs have all of them.
fn played(d: &mut Dice, live: bool, turn: &mut usize) -> Result<session::Track> {
    let mut seq = notes(d, live);
    if d.one(3) {
        return session::sequence_track("Voice".into(), seq, Voice::Saw, 0, &[]);
    }
    *turn += 1;
    let kind = instruments::Kind::ALL[*turn % instruments::Kind::ALL.len()];
    if kind == instruments::Kind::Sampler {
        let (patch, bank) = sampler(d)?;
        seq.play_with(patch);
        return session::sequence::instrument_track("Notes".into(), seq, 0, bank);
    }
    let all = instruments::factory(kind);
    let mut patch = d.pick(&all);
    if kind == instruments::Kind::Drum {
        patch.dress_alone(1 + d.of(instruments::percussion::NAMES.len() - 1));
    }
    seq.play_with(patch);
    session::sequence::instrument_track("Notes".into(), seq, 0, vec![])
}
/// Zones that play in any way, over each other, by chance, when keys come up
/// and with envelopes of their own.
fn sampler(d: &mut Dice) -> Result<(instruments::Patch, Vec<Arc<session::Media>>)> {
    use instruments::{Kind, Own, Patch, Way, Zone};
    let mut bank = vec![];
    for _ in 0..2 {
        let step = 0.01 + d.real() * 0.05;
        let mut sound = vec![0f32; 80_000];
        for (i, x) in sound.iter_mut().enumerate() {
            let beat = 1. - (i / 2 % 8_000) as f32 / 8_000.;
            *x = ((i / 2) as f32 * step).xsin() * 0.3 * beat + (d.real() - 0.5) * 0.02;
        }
        bank.push(session::bank::keep(&sound)?);
    }
    let mut p = Patch::new(Kind::Sampler);
    let layout = Kind::Sampler.layout();
    for i in (0..layout.len()).filter(|i| layout.id(*i) != "filter.cutoff") {
        // The settings of the playheads and loops, somewhere else.
        if Kind::Sampler.added(&layout.id(i)) && d.one(3) {
            p.put(i, layout.param(i).plain(d.real()));
        }
    }
    p.set("more.layers", 1. + d.of(7) as f32);
    for i in 0..2 + d.of(6) {
        let mut z = Zone::new(format!("{i}"), d.of(2) as u16, 40_000, 40 + d.of(30) as u8);
        // Zones that stretch as clips do come from `marks`.
        z.way = d.pick(&Way::ALL[..5]);
        z.low = d.of(50) as u8;
        z.high = z.low.max(60 + d.of(60) as u8);
        z.repeat = d.one(2).then_some((8_000, 30_000));
        (z.turned, z.bounce, z.leave) = (d.one(3), d.one(3), d.one(3));
        z.late = i > 0 && d.one(5);
        z.once = d.one(4);
        z.turn = d.of(3) as u8;
        (z.choke, z.chance) = (d.of(3) as u8, d.one(5).then_some((0., 0.7)));
        z.marks = (1..5).map(|k| k * 8_000).collect();
        z.beats = d.of(5) as f32;
        z.own = d.one(4).then(|| Own {
            attack: 20.,
            ..Own::default()
        });
        ensure!(z.valid(), "a zone that cannot be");
        p.zones.push(z);
    }
    marks::stretches(&mut p);
    Ok((p, bank))
}
fn devices(d: &mut Dice, count: usize) -> Result<sound::Patch> {
    let mut p = sound::Patch {
        enabled: true,
        ..Default::default()
    };
    // Hardware is silent here, and has projects of its own in `io::tests`.
    let mut kinds = sound::Kind::ALL.to_vec();
    kinds.retain(|k| !io::bay::hardware(*k));
    for _ in 0..count {
        let mut m = sound::Module::new(d.pick(&kinds));
        if d.one(2) {
            sound::presets::apply(&mut m, d.of(20));
        }
        // Devices that take a sidechain key do so half of the time.
        let known = marks::known(m.kind);
        for (v, spec) in m.params.iter_mut().zip(m.kind.specs()).take(known) {
            if let sound::Unit::Choice(names) = spec.unit {
                let key = names.iter().position(|n| n.contains("idechain"));
                if let Some(key) = key.filter(|_| d.one(2)) {
                    *v = key as f32;
                }
            }
        }
        p.insert(p.len().checked_sub(1), m)?;
    }
    Ok(p)
}
fn curves(d: &mut Dice, s: &Session, owner: Owner, count: usize) -> Vec<Curve> {
    let all = marks::list(s, owner);
    let mut out: Vec<Curve> = vec![];
    for _ in 0..count {
        if all.is_empty() {
            break;
        }
        let param = d.pick(&all);
        if out.iter().any(|c| c.param == param) {
            continue;
        }
        let shapes = [Shape::Hold, Shape::Linear, Shape::Curve(0.5)];
        let mut at = 0;
        let points = (0..2 + d.of(5))
            .map(|_| {
                at += 1 + d.of(20_000) as u64;
                Point::new(at, d.real(), d.pick(&shapes))
            })
            .collect();
        out.push(Curve {
            param,
            label: String::new(),
            points,
        });
    }
    out.retain(|c| !session::older::is_old(&c.param));
    out
}

/// Modulators of any kind on one track or bus, with anything as their target.
/// `heard` are the tracks that followers can listen to. The kinds take turns
/// from `turn` on, so that a few songs have all of them.
fn movers(
    d: &mut Dice,
    s: &mut Session,
    owner: Owner,
    heard: &[Key],
    turn: &mut usize,
) -> Result<()> {
    let homes = modulation::homes(s, owner);
    for _ in 0..1 + d.of(5) {
        let home = d.pick(&homes).0;
        modulation::settle(s, owner, home);
        // Where note effects have only been given a name just now.
        let known = modulation::homes(s, owner);
        let home = match known.iter().any(|h| h.0 == home) {
            true => home,
            false => Home::Track,
        };
        *turn += 1;
        let mut m = Modulator::new(Mover::ALL[*turn % Mover::ALL.len()], home);
        let had = marks::had(m.kind);
        for (v, spec) in m.params.iter_mut().zip(m.kind.specs()).take(had) {
            if d.one(2) {
                *v = spec.land(d.real());
            }
        }
        if m.kind == Mover::VoltIn {
            m.params[modulation::volts::INPUT] = 0.;
        }
        if m.kind.listens() && m.kind != Mover::Cue && d.one(2) {
            m.params[0] = 1.;
        }
        if let (true, Key::Track(id)) = (m.kind.listens(), d.pick(heard)) {
            m.key = id;
        }
        let kind = m.kind;
        let all = modulation::all_mut(s, owner).context("No place")?;
        let id = all.add(m)?;
        // Sums of others, and sums of those.
        for k in 0..kind.feeds().len() {
            let others: Vec<_> = all.list.iter().map(|m| (m.id, m.kind)).collect();
            let (modulator, other) = d.pick(&others);
            let from = Input {
                modulator,
                output: d.of(other.outputs().len()) as u8,
            };
            let _ = all.wire(id, k, Some(from));
        }
        let mut targets = marks::list(s, owner);
        targets.extend(automation::Place::ALL.map(automation::Param::Voice));
        for _ in 0..1 + d.of(3) {
            // Whatever cannot be moved, or would go round in a circle, is
            // refused.
            let by = (d.real() - 0.5) * 0.6;
            let output = d.of(kind.outputs().len()) as u8;
            let to = d.pick(&targets);
            if !session::older::is_old(&to) {
                let _ = modulation::assign(s, owner, id, output, &to, by);
            }
        }
    }
    Ok(())
}

/// Any project at all.
pub(super) fn song(seed: u64) -> Result<Session> {
    let (mut s, plain) = early(seed)?;
    marks::last(seed, plain, &mut s)?;
    Ok(s)
}
/// The same without what came in the last round, and whether it does without
/// buses, keys and curves. Whoever goes on from it adds `marks::last` at the
/// end, so that the dice fall as they did before.
fn early(seed: u64) -> Result<(Session, bool)> {
    let d = &mut Dice::new(seed);
    let mut s = Session {
        master: 0.5 + d.real() * 0.5,
        ..Session::default()
    };
    if d.one(2) {
        s.timing(Marker {
            frame: 20_000 + d.of(30_000) as u64,
            bpm: (60 + d.of(120) as u32).into(),
            meter: 3,
        })?;
    }
    let count = 3 + d.of(9);
    let mut hand = seed as usize;
    // Some projects do without buses, keys and curves.
    let plain = d.one(3);
    for i in 0..count {
        let mut t = match d.of(6) {
            0 => {
                let (frames, seed) = (20_000 + d.of(40_000) as u64, d.next());
                let mut one = Session {
                    tracks: vec![noise(frames, seed)?],
                    ..Session::default()
                };
                // Warped clips read audio that was stretched before.
                let modes: Vec<_> = Mode::ALL.into();
                one.elastic(0, 0, Edit::Mode(d.pick(&modes)))?;
                one.elastic(0, 0, Edit::Length(30_000 + d.of(50_000) as u64))?;
                one.tracks.remove(0)
            }
            1 | 2 => noise(20_000 + d.of(50_000) as u64, d.next())?,
            3 => played(d, false, &mut hand)?,
            _ => played(d, true, &mut hand)?,
        };
        let l = &mut t.lane;
        let clip = l.clips[0].clone();
        let len = clip.len.min(20_000 + d.of(40_000) as u64);
        l.clips = (0..1 + d.of(3) as u64)
            .map(|k| Clip {
                start: k * (len + 500 * d.of(4) as u64) + d.of(3_000) as u64,
                len,
                ..clip.clone()
            })
            .collect();
        l.volume = d.real() as f64 * 1.4;
        l.pan = d.real() as f64 * 2. - 1.;
        l.mute = d.one(9);
        l.solo = d.one(40);
        // The parts of older projects are played from files of theirs, see
        // `older_tests.rs`. Their dice still fall, so that the rest of each
        // song stays as it was.
        let _ = (d.of(3), d.one(5), d.one(5));
        for (seldom, more) in [(3, 1), (4, 2)] {
            if d.one(seldom) {
                (0..more).for_each(|_| _ = d.real());
            }
        }
        l.fx = d.pick(&[Fx::Dry, Fx::Dry, Fx::Filter, Fx::Drive, Fx::Delay]);
        if d.one(3) {
            l.chain = vec![Device::new(d.pick(&[Fx::Filter, Fx::Drive, Fx::Delay]))];
        }
        let devices_here = d.of(4);
        l.sound = devices(d, devices_here)?;
        if d.one(3) {
            l.modular = modular::Patch::preset(d.of(modular::PRESETS.len()));
        }
        if d.one(2) {
            let slot = |d: &mut Dice| {
                let mut c = Clip {
                    start: 0,
                    // Never longer than what there is to play.
                    len: (5_000 + d.of(30_000) as u64).min(clip.len),
                    ..clip.clone()
                };
                c.set_cue(|q| q.next = d.one(2).then_some(After::Next));
                (!d.one(4)).then_some(c)
            };
            l.slots = Some((0..3).map(|_| slot(d)).collect());
        }
        if l.sequence.is_some() && d.one(6) {
            // An instrument outside plays it.
            l.midi.output = Some(control::Output {
                members: d.of(3) as u8 * 4,
                bend: 48,
                controls: vec![(1, 20), (74, 100)],
                ..Default::default()
            });
        }
        l.name = format!("Track {i}");
        s.tracks.push(t);
    }
    // Folders with a bus of their own, some of them inside others.
    if !plain {
        for i in 0..d.of(3) {
            let some: Vec<_> = (0..count).filter(|_| d.one(2)).collect();
            if !some.is_empty() {
                s.fold_tracks(&some, &format!("Folder {i}"))?;
            }
        }
    }
    // Buses that feed each other, with sends and keys from everywhere. What
    // would make a circle is left out.
    let buses = if plain { 0 } else { d.of(6) };
    for i in 0..buses {
        s.routing.add(&format!("Bus {i}"))?;
    }
    let buses: Vec<u16> = s.routing.buses.iter().map(|b| b.id).collect();
    let rest = if plain { 0 } else { count };
    let keys: Vec<_> = (0..rest)
        .map(|i| routing::track_key(&mut s, i))
        .collect::<Result<_>>()?;
    for i in 0..rest + buses.len() {
        for _ in 0..3 {
            let before = s.clone();
            let output = match d.of(6) {
                0 => Output::Off,
                1 | 2 => Output::Master,
                _ if buses.is_empty() => Output::Master,
                // Whatever is in a folder mostly stays there.
                _ if i < count && s.tracks[i].lane.folder != 0 && d.one(2) => {
                    s.folder_output(s.tracks[i].lane.folder)
                }
                _ => Output::Bus(d.pick(&buses)),
            };
            let mut sends: Vec<Send> = vec![];
            for _ in 0..d.of(3) {
                if !buses.is_empty() {
                    let bus = d.pick(&buses);
                    if sends.iter().all(|s| s.bus != bus) {
                        sends.push(Send {
                            bus,
                            level: d.real(),
                            pre: d.one(2),
                        });
                    }
                }
            }
            let mut dynamics = routing::Dynamics::default();
            if d.one(3) {
                dynamics.key = match buses.is_empty() || d.one(2) {
                    true => d.pick(&keys),
                    false => Key::Bus(d.pick(&buses)),
                };
                dynamics.pre = d.one(2);
                dynamics.mode = d.pick(&[routing::Mode::Compress, routing::Mode::Gate]);
            }
            let effects = d.of(3);
            let effects = devices(d, effects)?;
            if i < count {
                let c = &mut s.tracks[i].lane.routing;
                (c.output, c.sends, c.dynamics) = (output, sends, dynamics);
            } else {
                let b = &mut s.routing.buses[i - count];
                (b.output, b.sends, b.dynamics) = (output, sends, dynamics);
                (b.gain, b.pan) = (d.real() * 1.5, d.real() - 0.5);
                (b.mute, b.solo) = (d.one(12), d.one(40));
                b.effects = effects;
            }
            if s.routing.valid() && routing::check(&s).is_ok() {
                break;
            }
            s = before;
        }
    }
    // Some patches listen to another track.
    for i in 0..rest {
        if d.one(4) {
            let Key::Track(id) = d.pick(&keys) else {
                continue;
            };
            let mut p = modular::Patch::preset(4 + d.of(4));
            let mut n = modular::Node::new(modular::Kind::Sidechain);
            n.params[0] = id as f32;
            let from = p.add(n)? as u8;
            let to = p.nodes.iter().position(|n| n.kind == modular::Kind::Output);
            p.connect(modular::Cable {
                from: from as _,
                output: 0,
                to: to.context("No output")? as _,
                input: 0,
                amount: 0.5,
            })?;
            s.tracks[i].lane.modular = p;
        }
    }
    for i in 0..rest {
        if d.one(2) {
            let count = 1 + d.of(6);
            s.tracks[i].lane.curves = curves(d, &s, Owner::Track(i), count);
        }
    }
    for (i, id) in buses.into_iter().enumerate() {
        if d.one(2) {
            let count = 1 + d.of(4);
            s.routing.buses[i].curves = curves(d, &s, Owner::Bus(id), count);
        }
    }
    for k in 0..modulation::kinds::KNOBS as u8 {
        let knob = automation::Param::Global(k);
        automation::write(&mut s, Owner::PROJECT, &knob, d.real())?;
    }
    if d.one(2) {
        s.globals.curves = curves(d, &s, Owner::PROJECT, 3);
    }
    let mut turn = seed as usize * 17;
    for i in 0..rest {
        if d.one(2) {
            movers(d, &mut s, Owner::Track(i), &keys, &mut turn)?;
        }
    }
    for i in 0..s.routing.buses.len() {
        if d.one(2) {
            let owner = Owner::Bus(s.routing.buses[i].id);
            movers(d, &mut s, owner, &keys, &mut turn)?;
        }
    }
    s.set_launch_quantum(d.pick(&[Quantum::Off, Quantum::Quarter]));
    // Drawn last, so that everything before is as it was without it.
    if !plain && d.one(2) {
        for t in &mut s.tracks {
            t.lane.routing.safe = d.one(4);
        }
        for b in &mut s.routing.buses {
            b.safe = d.one(4);
        }
        let i = d.of(s.tracks.len());
        s.tracks[i].lane.solo = true;
    }
    for i in 0..count {
        if d.one(3) {
            comped(d, &mut s, i)?;
        }
    }
    if d.one(2) {
        desk(d, &mut s, plain);
    }
    // With numbers of their own, so that all of the rest is as it was.
    if !plain && !seed.is_multiple_of(3) {
        marks::types(&mut Dice::new(seed + 11_000), &mut s)?;
        if seed % 2 == 1 {
            marks::lilts(&mut Dice::new(seed + 17_000), &mut s)?;
        }
        marks::ranges(&mut Dice::new(seed + 14_000), &mut s)?;
    }
    if !plain && seed.is_multiple_of(2) {
        marks::keys(&mut Dice::new(seed + 14_000), &mut s)?;
    }
    if seed % 4 == 1 {
        marks::kinds(&mut Dice::new(seed + 12_000), &mut s)?;
    }
    Ok((s, plain))
}
/// Sides of the crossfader, what is cued, what is deactivated, and actions
/// that follow.
fn desk(d: &mut Dice, s: &mut Session, plain: bool) {
    use master::{Law, Side};
    // Without sides, a plain project does without a router.
    let sides = [None, Some(Side::A), Some(Side::B)];
    let side = |d: &mut Dice| d.pick(&sides[..if plain { 1 } else { 3 }]);
    for i in 0..s.tracks.len() {
        let l = &mut s.tracks[i].lane;
        (l.routing.cue, l.routing.side) = (d.one(3), side(d));
        l.rest.track = d.one(8);
        // Only what is there has a switch.
        l.rest.instrument = d.one(8) && l.sequence.is_some();
        l.rest.patch = d.one(8) && !l.modular.nodes.is_empty();
        l.sound.modules.iter_mut().for_each(|m| m.off = d.one(6));
        l.chain.iter_mut().for_each(|c| c.off = d.one(4));
        let effects = l.sequence.iter_mut().flat_map(|q| &mut q.fx.0);
        effects.for_each(|e| e.off = d.one(6));
        l.clips.iter_mut().for_each(|c| c.off = d.one(6));
        for c in l.slots.iter_mut().flatten().flatten() {
            c.set_cue(|q| {
                q.beats = d.of(3) as u8;
                q.chance = d.pick(&[100, 50]);
                q.second = d.pick(&[None, Some(After::Again), Some(After::Other)]);
                q.then(Some(d.pick(&After::ALL)));
            });
        }
    }
    for b in &mut s.routing.buses {
        (b.cue, b.side, b.off) = (d.one(3), side(d), d.one(8));
    }
    let m = &mut s.routing.master;
    (m.fade, m.cue, m.blend) = (d.real(), d.real(), d.real());
    m.law = d.pick(&Law::ALL);
    if d.one(2) {
        s.routing.master.curves = curves(d, s, Owner::PROJECT, 3);
    }
    s.launcher.scenes = vec![Default::default(); 3];
    for scene in &mut s.launcher.scenes {
        scene.follow = Some(session::follow::Follow {
            then: d.pick(&session::follow::Then::ALL),
            bars: 1,
        });
    }
}
/// Record a few takes over a track, and make a comp of them.
fn comped(d: &mut Dice, s: &mut Session, i: usize) -> Result<()> {
    let t = &s.tracks[i];
    let (keys, frames) = (t.takes_notes(), t.media.frames);
    let len = 6_000 + d.of(12_000) as u64;
    if !keys && frames <= len || t.lane.midi.output.is_some() {
        return Ok(());
    }
    let start = d.of(20_000) as u64;
    let passes: Vec<_> = (0..2 + d.of(2))
        .map(|k| takes::Pass {
            start,
            len,
            take: takes::Take {
                from: (!keys).then(|| d.of((frames - len) as usize) as u64),
                notes: match keys {
                    true => vec![session::Note {
                        tick: 0,
                        key: 50 + k as u8,
                        len: 100,
                        velocity: 90,
                        expression: Default::default(),
                        ops: Default::default(),
                    }],
                    false => vec![],
                },
                ..Default::default()
            },
            over: false,
        })
        .collect();
    let hit = s.lay_passes(i, &passes)?;
    let j = *hit.first().context("No clip")?;
    let (a, k) = (d.of(3_000) as u64, d.of(2));
    s.edit_takes(i, takes::Place::Clip(j), |t| {
        t.choose(a, a + 2_500, Some(k))?;
        Ok(vec![(a, a + 2_500)])
    })
}
/// A sampler with zones of every kind.
pub(super) fn sampled() -> Result<session::Track> {
    union::sampled(0)
}
/// A patch of a few modules in a row, whatever they are, with a gate and a
/// pitch here and there.
fn wired(d: &mut Dice) -> Result<modular::Patch> {
    use modular::{Cable, Kind, Node, Patch};
    let mut p = Patch {
        enabled: true,
        voices: 1 + d.of(4) as u8,
        ..Default::default()
    };
    p.add(Node::new(d.pick(&[Kind::Oscillator, Kind::Input])))?;
    for _ in 0..2 + d.of(6) {
        let mut n = Node::new(d.pick(Kind::ALL));
        for (k, spec) in n.kind.info().params.iter().enumerate() {
            if d.one(3) && !n.kind.settled(k) {
                n.params[k] = spec.value(d.real());
            }
        }
        if n.kind.gear() {
            n.params[modular::gear::PORT] = 0.;
        }
        n.tonal = n.kind.tonal() && d.one(2);
        p.add(n)?;
    }
    let out = p.add(Node::new(Kind::Output))?;
    let mut wire = |p: &mut Patch, from: usize, to: usize, input: usize, amount| {
        let outs = p.nodes[from].kind.info().outs.len();
        let c = Cable {
            from: p.nodes[from].id,
            output: d.of(outs) as u8,
            to: p.nodes[to].id,
            input: input as u8,
            amount,
        };
        // Whatever has no such port, or would need a delay, is left out.
        let _ = p.connect(c);
    };
    for i in 1..out {
        wire(&mut p, i - 1, i, 0, 1.);
        wire(&mut p, i / 2, i, 1, 0.3);
        wire(&mut p, i, out, 0, 0.3);
    }
    p.check()?;
    Ok(p)
}
/// The same projects with a key that changes, chains of any note effects among
/// which some follow another track or are patches, and modules and devices of
/// every kind.
pub(crate) fn newer(seed: u64) -> Result<Session> {
    let (mut s, plain) = new(seed)?;
    marks::last(seed, plain, &mut s)?;
    Ok(s)
}
/// The same as `early` is.
fn new(seed: u64) -> Result<(Session, bool)> {
    use session::{key::Key as Tonic, notefx::Program};
    let (mut s, plain) = early(seed)?;
    let d = &mut Dice::new(seed + 7_000);
    s.tonal.set(0, Some(Tonic::new(d.of(12) as u8, 0)));
    for i in 1..1 + d.of(4) as u64 {
        let key = Tonic::new(d.of(12) as u8, d.of(40) as u8);
        let key = (!d.one(5)).then_some(key);
        s.tonal.change(i * 7_001 + d.of(3_000) as u64, key)?;
    }
    let count = s.tracks.len();
    let tracks: Vec<_> = (0..count)
        .map(|i| routing::track_key(&mut s, i))
        .collect::<Result<_>>()?;
    for i in 0..count {
        let l = &mut s.tracks[i].lane;
        if let Some(q) = &mut l.sequence {
            if let Some(p) = q.patch.as_deref_mut() {
                deeper::deepen(&mut Dice::new(seed + 90 + i as u64), p);
            }
            q.fx.0.clear();
            for _ in 0..1 + d.of(3) {
                let mut fx = Effector::new(d.pick(&Note::ALL));
                for (v, spec) in fx.values.iter_mut().zip(fx.kind.specs()) {
                    if d.one(3) {
                        let wide = (spec.max as i32 - spec.min as i32 + 1).min(200);
                        *v = (spec.min as i32 + d.of(wide as usize) as i32) as i16;
                    }
                }
                if let (Note::ChordFit, Key::Track(id)) = (fx.kind, d.pick(&tracks)) {
                    fx.values[1] = id as i16;
                }
                steps::stir(d, &mut fx);
                if fx.kind == Note::Patch && d.one(3) {
                    fx.patch = Some(Program::new(modular::Patch::preset(38 + d.of(3)))?);
                }
                q.fx.0.push(fx);
            }
        }
        if d.one(2) {
            l.modular = wired(d)?;
        }
        if d.one(2) {
            let new = sound::Kind::Tuner as usize..=sound::Kind::BandSplit as usize;
            let mut kinds = sound::Kind::ALL.to_vec();
            kinds.retain(|k| new.contains(&(*k as usize)));
            let mut m = sound::Module::new(d.pick(&kinds));
            let known = marks::known(m.kind);
            for (v, spec) in m.params.iter_mut().zip(m.kind.specs()).take(known) {
                if d.one(2) {
                    *v = spec.land(d.real());
                }
            }
            l.sound.enabled = true;
            l.sound.insert(l.sound.len().checked_sub(1), m)?;
        }
    }
    // Curves and modulators for settings that are gone do nothing.
    Ok((s, plain))
}
/// Any project whose tracks also have the devices of the collection's second
/// part, and older ones with whatever was added to them.
pub(super) fn deepened(seed: u64, turn: &mut usize) -> Result<Session> {
    let mut s = song(seed)?;
    let d = &mut Dice::new(seed + 9_000);
    let mut kinds = sound::Kind::ALL.to_vec();
    kinds.retain(|k| later(*k) || *k as usize >= sound::Kind::Blur as usize);
    for t in &mut s.tracks {
        let l = &mut t.lane;
        for _ in 0..2 {
            *turn += 1;
            let mut m = sound::Module::new(kinds[*turn % kinds.len()]);
            let first = m.kind.first();
            // The newest ones come from dice of their own, below.
            let count = marks::known(m.kind);
            let known = m.params.iter_mut().zip(m.kind.specs()).take(count);
            for (n, (v, spec)) in known.enumerate() {
                if d.one(if n < first { 4 } else { 2 }) {
                    *v = spec.land(d.real());
                }
            }
            // Nothing is connected, as for the devices of any project.
            for (n, _) in io::claims::sockets(m.kind) {
                m.params[n] = 0.;
            }
            let parts = m.chains.len();
            l.sound.enabled = true;
            let at = l.sound.insert(l.sound.len().checked_sub(1), m)?;
            for c in 0..parts {
                let gain = sound::Module::new(sound::Kind::Gain);
                l.sound.nest(at, c, gain)?;
            }
        }
    }
    marks::sweeps(&mut Dice::new(seed + 22_000), &mut s)?;
    marks::pads(&mut Dice::new(seed + 23_000), &mut s)?;
    Ok(s)
}
/// Whether a kind got settings after its first build and before the last round.
fn later(k: sound::Kind) -> bool {
    marks::known(k) > k.first()
}
/// Which kinds of modulator a project has, and whether one of its followers
/// listens to another track.
fn moved(s: &Session) -> (Vec<Mover>, bool) {
    let tracks = s.tracks.iter().map(|t| &t.lane.modulation);
    let buses = s.routing.buses.iter().map(|b| &b.modulation);
    let all: Vec<_> = tracks.chain(buses).flat_map(|m| &m.list).collect();
    let far = |m: &&Modulator| {
        m.kind == Mover::Cue && m.key != 0 || m.kind.listens() && m.param(0) > 0. && m.key != 0
    };
    let far = all.iter().any(|m| far(m) && !m.routes.is_empty());
    let moving = all.iter().filter(|m| !m.routes.is_empty());
    (moving.map(|m| m.kind).collect(), far)
}

/// Everything that can be told about a mix from outside: the mix, the stems,
/// the meters, what was launched and what went to instruments outside, all as
/// bits.
#[derive(PartialEq)]
struct Take {
    mix: Vec<u32>,
    rest: Vec<u32>,
    events: Vec<Launch>,
    sent: Vec<midiout::Pulse>,
}
fn bits(x: &[f32]) -> impl Iterator<Item = u32> + '_ {
    x.iter().map(|x| x.to_bits())
}
/// Play about `frames` with a pool for each stretch of blocks. The seed also
/// says where to start, what to launch and which settings to move.
fn play(s: &Session, seed: u64, crews: &[usize], frames: usize) -> Result<Take> {
    let d = &mut Dice::new(seed);
    let cycle = d.one(3);
    let start = if d.one(2) { 0 } else { d.of(30_000) as u64 };
    let mut g = Graph::new(s, start, cycle)?;
    g.seed(seed);
    let (tx, rx) = mpsc::channel();
    let mut take = Take {
        mix: vec![],
        rest: vec![],
        events: vec![],
        sent: vec![],
    };
    let board = performance::Board::default();
    let mut click = click::Click::new(s, cycle);
    click.on = d.one(2);
    let heard = Arc::new(levels::Levels::new(s.tracks.len(), s.routing.buses.len(), s.chosen));
    let mut tap = levels::Tap::new(heard.clone(), s.chosen);
    let mut out = [[0.; 2]; BLOCK];
    // Parts of the mix are recorded on the way, as resampling does it.
    let dir = tempfile::tempdir()?;
    let keep = super::takes::Keep {
        dir: dir.path().into(),
        depth: Default::default(),
        scratch: None,
    };
    let some = &s.tracks[seed as usize % s.tracks.len()].lane.routing;
    let mut inputs = vec![Source_::Master];
    inputs.extend((some.id > 0).then_some(Source_::Track(some.id)));
    inputs.extend(s.routing.buses.last().map(|b| Source_::Bus(b.id)));
    let made = inputs
        .iter()
        .map(|x| super::takes::Tap::new(s, *x, &keep, "Print"));
    let made = made.collect::<Result<Vec<_>>>()?;
    let (mut taps, mut reels): (Vec<_>, Vec<_>) = made.into_iter().unzip();
    let mut block = 0;
    while take.mix.len() < frames * 2 {
        if block % 7 == 0 {
            g.pool = Pool::offline(crews[block / 7 % crews.len()]);
        }
        block += 1;
        if d.one(12) {
            let (track, slot) = (d.of(s.tracks.len()), d.of(3));
            g.command(
                match d.of(4) {
                    0 => Command::Return(None),
                    1 => Command::Launch(None, Some(slot)),
                    _ => Command::Launch(Some(track), Some(slot)),
                },
                &tx,
            );
        }
        if d.one(20) {
            let i = d.of(s.tracks.len());
            let l = &s.tracks[i].lane;
            let c = Controls {
                volume: d.real() as f64,
                pan: l.pan,
                mute: d.one(4),
                solo: d.one(10),
            };
            g.set_controls(i, c);
        }
        if d.one(6) {
            // A hand on a macro, or on whatever else modulators have.
            let owner = Owner::Track(d.of(s.tracks.len()));
            let all = modulation::all(s, owner).unwrap();
            if !all.list.is_empty() {
                let m = d.pick(&all.list);
                let k = d.of(m.params.len());
                g.tweak(owner, &m.address(k), d.real());
            }
        }
        if d.one(9) {
            let knob = automation::Param::Global(d.of(8) as u8);
            g.tweak(Owner::PROJECT, &knob, d.real());
        }
        let began = g.now;
        let n = g.block(&mut out)?;
        board.collect(&mut g);
        take.sent.extend(board.pulses());
        for tap in &mut taps {
            tap.hear(&g, (s.chosen.back(began), began), &out[..n]);
        }
        click.add(began, &mut out[..n]);
        tap.hear(&g.mixer, g.router.as_ref(), &out[..n]);
        let loud = heard.loud();
        take.rest
            .extend(bits(&[loud.short, loud.integrated, loud.peak]));
        take.mix.extend(bits(out[..n].as_flattened()));
        take.rest.extend(bits(g.cue[..n].as_flattened()));
        for i in 0..s.tracks.len() {
            take.rest.push(g.track_peak(i).to_bits());
            take.rest.extend(bits(g.mixer.stem(i).unwrap()).step_by(17));
        }
        if let Some(r) = &g.router {
            for i in 0..r.len() {
                take.rest.extend(bits(r.stem(i)).step_by(13));
                take.rest.extend(bits(&r.level(i)));
                take.rest.push(r.reduction(i).to_bits());
            }
        }
        // Tracks announce at once what they do in the same block.
        let mut events: Vec<_> = rx.try_iter().collect();
        events.sort_by_key(|e: &Launch| e.track);
        take.events.extend(events);
        if n < BLOCK {
            break;
        }
    }
    drop(taps);
    for reel in &mut reels {
        reel.stop()?;
        assert_eq!(reel.lost().0, 0);
        let mut file = reel.files[0].tape.file()?;
        file.seek(SeekFrom::Start(0))?;
        let mut data = vec![];
        std::io::Read::read_to_end(&mut file, &mut data)?;
        let words = data.as_chunks::<4>().0.iter();
        take.rest.extend(words.map(|b| u32::from_le_bytes(*b)));
    }
    Ok(take)
}
/// The mix of a song, and all else that is told about it.
pub(super) fn played_once(s: &Session, seed: u64, frames: usize) -> Result<[Vec<f32>; 2]> {
    let take = play(s, seed, &[1], frames)?;
    Ok([take.mix, take.rest].map(|x| x.into_iter().map(f32::from_bits).collect()))
}
/// The number of threads makes no difference, and neither does changing it on
/// the way.
/// Tells whether there was anything to hear.
pub(crate) fn assert_same(s: &Session, seed: u64, frames: usize, rounds: usize) -> Result<bool> {
    let one = play(s, seed, &[1], frames)?;
    let crews: [&[usize]; 4] = [&[2], &[4], &[8], &[3, 1, 8, 2]];
    for round in 0..rounds {
        for crew in crews {
            let other = play(s, seed, crew, frames)?;
            assert_eq!(one.mix.len(), other.mix.len());
            let apart = one.mix.iter().zip(&other.mix).position(|(a, b)| a != b);
            assert_eq!(apart, None, "seed {seed}, {crew:?} threads, round {round}");
            let apart = one.rest.iter().zip(&other.rest).position(|(a, b)| a != b);
            assert_eq!(apart, None, "seed {seed}, {crew:?} threads, beside the mix");
            assert_eq!(one.events, other.events, "seed {seed}, {crew:?} threads");
            assert!(one == other, "seed {seed}, {crew:?} threads, round {round}");
        }
    }
    Ok(one.mix.iter().any(|x| f32::from_bits(*x).abs() > 1e-4))
}
/// Two songs that do the same in every respect, with the same moves of a hand.
pub(super) fn assert_alike(a: &Session, b: &Session, seed: u64, frames: usize) -> Result<()> {
    let (a, b) = (play(a, seed, &[1], frames)?, play(b, seed, &[1], frames)?);
    let apart = a.mix.iter().zip(&b.mix).position(|(a, b)| a != b);
    assert_eq!(apart, None, "seed {seed}");
    let apart = a.rest.iter().zip(&b.rest).position(|(a, b)| a != b);
    assert_eq!(apart, None, "seed {seed}, beside the mix");
    // Launches name their clips, which look at their notes in another way.
    let bare = |mut e: Launch| {
        if let Some(c) = e.clip.as_mut().map(Arc::make_mut) {
            c.notes = None;
        }
        e
    };
    let events = |t: &Take| t.events.iter().cloned().map(bare).collect::<Vec<_>>();
    assert_eq!(events(&a), events(&b), "seed {seed}");
    assert!(a.sent == b.sent, "seed {seed}");
    Ok(())
}

#[test]
fn any_project_sounds_the_same_on_any_number_of_threads() -> Result<()> {
    // Without a router, with one, and with one that holds signals back.
    let mut ways = [0; 3];
    let mut keys = [0; 19];
    let mut playing = std::collections::HashSet::new();
    let mut kinds = std::collections::HashSet::new();
    for seed in 1..=if SLOW { 4 } else { 32 } {
        let s = song(seed)?;
        let g = Graph::new(&s, 0, false)?;
        let way = g.router.as_ref().map_or(0, |r| 1 + (r.lead > 0) as usize);
        ways[way] += 1;
        // What older projects had is played in `older_tests.rs`.
        keys[0] += !g.routed as usize;
        keys[1] += g.sources.iter().any(|s| !s.synth.found().is_empty()) as usize;
        keys[2] += g.sources.iter().any(|s| s.rack.listens()) as usize;
        keys[3] += assert_same(&s, seed, LEN as usize / 3, 1)? as usize;
        keys[4] += g.sources.iter().any(|s| s.external.is_some()) as usize;
        keys[5] += s.folders.iter().any(|f| f.bus != 0) as usize;
        let sequences = s.tracks.iter().filter_map(|t| t.lane.sequence.as_ref());
        let patches = sequences.clone().filter_map(|q| q.patch.as_ref());
        for p in patches {
            keys[8] += (p.kind == instruments::Kind::Sampler) as usize;
            let drums = p.kind == instruments::Kind::Drums;
            let voices = drums && (0..instruments::PADS).any(|i| p.pad_model(i) > 0);
            keys[9] += (voices || p.kind == instruments::Kind::Drum) as usize;
            playing.insert(format!("{:?}", p.kind));
            playing.extend(p.zones.iter().map(|z| z.way.name().to_string()));
        }
        let mut notes = sequences.flat_map(|q| &q.notes);
        keys[6] += notes.any(|n| !n.expression.curves.is_empty()) as usize;
        let (some, far) = moved(&s);
        kinds.extend(some);
        keys[7] += far as usize;
        let solo = s.tracks.iter().any(|t| t.lane.solo);
        keys[11] += s
            .tracks
            .iter()
            .any(|t| t.lane.clips.iter().any(|c| c.takes.is_some())) as usize;
        keys[10] += (solo && s.tracks.iter().any(|t| t.lane.routing.safe)) as usize;
        keys[12] += !s.routing.master.curves.is_empty() as usize;
        keys[13] += s.tracks.iter().any(|t| t.lane.routing.side.is_some()) as usize;
        keys[14] += s.tracks.iter().any(|t| t.lane.rest.track) as usize;
        keys[15] += s.routing.buses.iter().any(|b| b.cue && b.side.is_some()) as usize;
        let trims = &s.routing.master;
        keys[16] += (s.typed() && trims.trims.types().next().is_some()) as usize;
        let moves = |c: &Curve| matches!(c.param, automation::Param::Trim(_));
        keys[17] += trims.curves.iter().any(moves) as usize;
        let own = s.listeners().into_iter().filter(|l| !l.shared);
        let own = own.filter(|l| matches!(l.who, session::listening::Who::Device(..)));
        let mut own: Vec<_> = own.map(|l| format!("{:?}", l.tap)).collect();
        own.sort();
        own.dedup();
        keys[18] += (own.len() > 1) as usize;
    }
    assert!(
        SLOW || ways.iter().chain(&keys).all(|n| *n > 1),
        "{ways:?} {keys:?}"
    );
    assert!(SLOW || kinds.len() == Mover::ALL.len(), "{kinds:?}");
    let all = instruments::Kind::ALL.len() + instruments::Way::ALL.len();
    assert!(SLOW || playing.len() == all, "{playing:?}");
    Ok(())
}
/// The same with the key of the project, note effects of every kind, note
/// patches and random patches of all modules.
#[test]
fn projects_with_everything_newer_sound_the_same_on_any_number_of_threads() -> Result<()> {
    let mut heard = 0;
    let mut effects = std::collections::HashSet::new();
    let mut modules = std::collections::HashSet::new();
    let mut guided = 0;
    let mut seen = steps::Seen::default();
    for seed in 300..if SLOW { 303 } else { 330 } {
        let s = newer(seed)?;
        heard += usize::from(assert_same(&s, seed, LEN as usize / 4, 1)?);
        let lanes = s.tracks.iter().map(|t| &t.lane);
        for l in lanes {
            modules.extend(l.modular.nodes.iter().map(|n| n.kind));
            for fx in l.sequence.iter().flat_map(|q| &q.fx.0) {
                effects.insert(fx.kind.name());
                guided += usize::from(session::notefx::source(fx).is_some());
                seen.note(fx);
            }
        }
    }
    assert!(heard > 0);
    println!("{} effects, {} modules", effects.len(), modules.len());
    assert!(SLOW || effects.len() == Note::ALL.len() && guided > 1);
    assert!(SLOW || modules.len() > 150);
    assert!(SLOW || seen.all());
    Ok(())
}
/// The same with every device that is new or got more settings.
#[test]
fn projects_with_deeper_devices_sound_the_same_on_any_number_of_threads() -> Result<()> {
    let (mut heard, mut turn) = (0, 0);
    let mut used = std::collections::HashSet::new();
    for seed in 500..if SLOW { 503 } else { 530 } {
        let s = deepened(seed, &mut turn)?;
        heard += usize::from(assert_same(&s, seed, LEN as usize / 4, 1)?);
        for t in &s.tracks {
            let all = (0..t.lane.sound.len()).filter_map(|i| t.lane.sound.module(i));
            used.extend(all.map(|m| m.kind.name()));
        }
    }
    let new = |k: &&sound::Kind| later(**k) || **k as usize >= sound::Kind::Blur as usize;
    let mut new = sound::Kind::ALL.iter().filter(new);
    assert!(heard > 0 && (SLOW || new.all(|k| used.contains(k.name()))));
    Ok(())
}
/// They are saved, opened again, played live and exported.
#[test]
fn projects_with_deeper_devices_play_as_they_are_exported() -> Result<()> {
    let mut turn = 0;
    let dir = tempfile::tempdir()?;
    for seed in 540..if SLOW { 541 } else { 546 } {
        let mut s = deepened(seed, &mut turn)?;
        // The clips there may be longer than their audio, which no file takes.
        s.tracks.iter_mut().for_each(|t| t.lane.slots = None);
        let path = dir.path().join(format!("{seed}.tcs"));
        s.save(&path, false)?;
        let bytes = std::fs::read(&path)?;
        let s = Session::open(&path)?;
        s.save(&path, true)?;
        assert!(std::fs::read(&path)? == bytes, "seed {seed} is saved anew");
        if !SLOW {
            union::heard_live(&s, seed as usize)?;
        }
        let opts = mastering::Options {
            range: Some((0, if SLOW { 4_000 } else { 24_000 })),
            ..Default::default()
        };
        let threads: &[usize] = if SLOW { &[1, 4] } else { &[1, 2, 3, 4, 8] };
        assert!(compare_exports(&s, &format!("seed {seed}"), opts, threads)? > 0);
    }
    Ok(())
}
/// Fewer projects, but over and over, to catch threads in each other's way.
#[test]
#[ignore = "takes a minute"]
fn threads_never_get_in_each_others_way() -> Result<()> {
    for seed in 100..112 {
        assert_same(&song(seed)?, seed, LEN as usize / 6, 12)?;
    }
    for seed in 200..260 {
        assert_same(&song(seed)?, seed, LEN as usize / 4, 1)?;
    }
    for seed in 400..440 {
        assert_same(&newer(seed)?, seed, LEN as usize / 4, 1)?;
    }
    Ok(())
}

fn tone(bpm: u32, voice: Voice) -> Result<session::Track> {
    let notes = (0..16).map(|i| (i, 48 + i, 100)).collect();
    session::synth(bpm, notes, voice, 0)
}
/// Tracks into groups into a group, with two keys on the way.
#[test]
fn units_wait_for_what_they_listen_to_and_for_nothing_else() -> Result<()> {
    let mut s = Session::default();
    for _ in 0..5 {
        s.tracks.push(tone(120, Voice::Saw)?);
    }
    let plan = |s: &Session| Graph::new(s, 0, false).map(|g| g.plan);
    // Without any routing every track is on its own.
    assert_eq!(plan(&s)?.needs(), vec![Vec::<usize>::new(); 5]);
    // A numbered group stands between its tracks and what they turn into.
    s.tracks[0].lane.bus = true;
    s.tracks[1].lane.duck = true;
    assert_eq!(plan(&s)?.needs()[5], [0, 1]);
    assert_eq!(plan(&s)?.needs().len(), 6);
    (s.tracks[0].lane.bus, s.tracks[1].lane.duck) = (false, false);
    let (a, b) = (s.routing.add("A")?, s.routing.add("B")?);
    s.tracks[0].lane.routing.output = Output::Bus(a);
    s.tracks[1].lane.routing.output = Output::Bus(a);
    s.tracks[2].lane.routing.sends = vec![Send {
        bus: b,
        level: 0.5,
        pre: false,
    }];
    s.routing.buses[0].output = Output::Bus(b);
    s.tracks[4].lane.routing.dynamics.key = Key::Bus(a);
    s.routing.buses[1].dynamics.key = routing::track_key(&mut s, 4)?;
    // Five tracks, what is left of the last, and the buses.
    let needs = plan(&s)?.needs();
    assert_eq!(needs[..5], vec![Vec::<usize>::new(); 5]);
    assert_eq!(needs[5], [4, 6]);
    assert_eq!(needs[6], [0, 1]);
    assert_eq!(needs[7], [2, 5, 6]);
    assert_eq!(needs.len(), 8);
    assert!(assert_same(&s, 3, 20_000, 4)?);
    Ok(())
}

/// The bus of a folder waits for all that is in it, and an outer folder for
/// the inner one.
#[test]
fn folders_wait_for_what_they_hold() -> Result<()> {
    let mut s = Session::default();
    for _ in 0..4 {
        s.tracks.push(tone(120, Voice::Saw)?);
    }
    let (outer, _) = s.fold_tracks(&[1, 2, 3], "Outer")?;
    let (inner, _) = s.fold_tracks(&[1, 2], "Inner")?;
    let unit = |id: u16| 4 + s.routing.index(s.folder(id).unwrap().bus).unwrap();
    let needs = Graph::new(&s, 0, false)?.plan.needs();
    assert_eq!(needs[..4], vec![Vec::<usize>::new(); 4]);
    assert_eq!(needs[unit(inner)], [1, 2]);
    assert_eq!(needs[unit(outer)], [3, unit(inner)]);
    assert!(assert_same(&s, 5, 20_000, 2)?);
    Ok(())
}

/// What the audio thread does to share a block does not allocate, and neither
/// do the units that it takes itself.
#[test]
fn blocks_are_shared_without_allocating() -> Result<()> {
    let mut s = Session::default();
    for i in 0..24 {
        let mut t = tone(120, Voice::Saw)?;
        t.lane.sound = devices(&mut Dice::new(5), 0)?;
        t.lane.group = i % 3;
        (t.lane.bus, t.lane.duck) = (i % 5 == 0, i % 5 == 1);
        t.lane
            .sound
            .insert(None, sound::Module::new(sound::Kind::Eq))?;
        s.tracks.push(t);
    }
    let bus = s.routing.add("Bus")?;
    for t in &mut s.tracks[..12] {
        t.lane.routing.output = Output::Bus(bus);
    }
    s.tracks[20].lane.routing.dynamics.key = routing::track_key(&mut s, 3)?;
    let mut g = Graph::new(&s, 0, true)?;
    pool::FORCED.set(3);
    let (_crew, mut meter, _) = crew::Crew::hire(&mut g);
    let mut out = [[0.; 2]; BLOCK];
    let mut others: Vec<_> = (0..4).map(|n| Pool::live(n + 1)).collect();
    for round in 0..400 {
        let next = (round % 100 == 99).then(|| others.pop().unwrap());
        let count = allocations(|| {
            if let Some(next) = next {
                meter.swap(&mut g, next);
            }
            meter.block(&mut g, &mut out, true).unwrap();
        });
        // Files are read into memory that is there from the first time on.
        assert!(count == 0 || round < 2, "{count} in block {round}");
    }
    pool::FORCED.set(0);
    Ok(())
}

/// Through the speakers, with the number of threads changed again and again,
/// while notes sound and the loop goes round.
#[test]
fn playback_goes_on_untouched_while_threads_come_and_go() -> Result<()> {
    let mut s = song(17)?;
    for t in &mut s.tracks {
        (t.lane.mute, t.lane.solo) = (false, false);
        if SLOW {
            // Playback has to start in time, also on one busy thread.
            t.lane.sound = Default::default();
            t.lane.modular = Default::default();
            t.lane.modulation = Default::default();
            t.lane.curves.clear();
        }
    }
    if SLOW {
        s.routing.buses.iter_mut().for_each(|b| {
            b.effects = Default::default();
            b.modulation = Default::default();
            b.curves.clear();
        });
    }
    let hear = |change: bool| -> Result<Vec<f32>> {
        pool::FORCED.set(1);
        let (p, mut out) = Playback::simulated(&s, 0, true, RATE)?;
        let mut all = vec![];
        for i in 0..if SLOW { 60 } else { 300 } {
            all.extend(out.play(512, Instant::now()));
            if change && i % 9 == 0 {
                pool::FORCED.set([4, 8, 1, 2, 3][i / 9 % 5]);
                p.recrew();
            }
        }
        let load = p.load().read();
        assert!(load.now > 0. && load.peak >= load.now, "{load:?}");
        assert!((0..s.tracks.len()).any(|i| p.load().track(i) > 0.));
        Ok(all)
    };
    let (calm, busy) = (hear(false)?, hear(true)?);
    pool::FORCED.set(0);
    assert!(calm.iter().any(|x| x.abs() > 0.001));
    assert!(calm == busy, "threads can be heard");
    Ok(())
}

/// Export a song as a mix and as stems with each number of threads, and compare
/// every byte with what the first one wrote. Returns how many were made. Mixes
/// that are not finite are refused, whoever makes them.
pub(super) fn compare_exports(
    s: &Session,
    what: &str,
    opts: mastering::Options,
    threads: &[usize],
) -> Result<usize> {
    use mastering::Progress;
    let read = |path: &Path| -> Result<Vec<(PathBuf, Vec<u8>)>> {
        let mut all = vec![];
        let mut open = vec![path.to_owned()];
        while let Some(p) = open.pop() {
            if p.is_dir() {
                for e in std::fs::read_dir(&p)? {
                    open.push(e?.path());
                }
            } else {
                all.push((p.strip_prefix(path)?.to_owned(), std::fs::read(&p)?));
            }
        }
        all.sort();
        Ok(all)
    };
    let dir = tempfile::tempdir()?;
    let (mut first, mut done) = (None, 0);
    for (n, &threads) in threads.iter().enumerate() {
        pool::FORCED.set(threads);
        let ext = opts.spec.format.extension();
        let mix = dir.path().join(format!("{n}.{ext}"));
        let stems = dir.path().join(format!("{n}.stems"));
        let made = mastering::render(s, &mix, opts, &Progress::default());
        let apart = mastering::render_stems(s, &stems, opts, &Progress::default());
        // Files of stem types are there as well, unless too many buses would be.
        let types = dir.path().join(format!("{n}.types"));
        let typed = typed::render(s, &types, opts, &Progress::default());
        pool::FORCED.set(0);
        let typed = match typed {
            Ok(_) => read(&types)?,
            Err(e) => vec![(PathBuf::from(format!("{e:#}")), vec![])],
        };
        let files = match (made, apart) {
            (Ok(_), Ok(_)) => Ok([read(&mix)?, read(&stems)?, typed].concat()),
            (Err(e), _) | (_, Err(e)) => Err(format!("{e:#}")),
        };
        done += files.is_ok() as usize;
        let first = first.get_or_insert_with(|| files.clone());
        match (&*first, &files) {
            (Ok(a), Ok(b)) => {
                assert_eq!(a.len(), b.len(), "{what}, {threads} threads");
                for (a, b) in a.iter().zip(b) {
                    let name = a.0.display();
                    let which = format!("{what}, {threads} threads, {name}");
                    assert_eq!((&a.0, a.1.len()), (&b.0, b.1.len()), "{which}");
                    let apart = a.1.iter().zip(&b.1).position(|(a, b)| a != b);
                    assert_eq!(apart, None, "{which}");
                }
            }
            (a, b) => {
                assert_eq!(a.as_ref().err(), b.as_ref().err(), "{what}");
                println!("{what} cannot be exported: {:?}", a.as_ref().err());
            }
        }
        // Many stems take a lot of room.
        let _ = std::fs::remove_file(&mix);
        let _ = std::fs::remove_dir_all(&stems);
        let _ = std::fs::remove_dir_all(&types);
    }
    Ok(done)
}
fn dithered() -> mastering::Spec {
    use mastering::{Dither, Format, Spec};
    Spec {
        format: Format::Flac,
        bits: 16,
        rate: 44_100,
        dither: Dither::Tpdf,
        ..Spec::default()
    }
}
/// Master and stems in every format that needs no other program.
#[test]
fn exports_are_the_same_files_for_any_number_of_threads() -> Result<()> {
    let mut done = 0;
    let threads: &[usize] = if SLOW { &[1, 4] } else { &[1, 2, 4, 8] };
    for seed in 40..if SLOW { 41 } else { 43 } {
        let s = song(seed)?;
        for spec in [mastering::Spec::default(), dithered()] {
            let opts = mastering::Options {
                spec,
                tail: !SLOW as u32,
                range: SLOW.then_some((3_000, 12_000)),
                ..Default::default()
            };
            done += compare_exports(&s, &format!("seed {seed}"), opts, threads)?;
        }
    }
    assert!(SLOW || done > 15, "only {done} exports were made");
    Ok(())
}
/// The same with short pieces of many songs, for as long as somebody wants to
/// wait: `ROUNDS=500 cargo test --release over_and_over -- --ignored`
#[test]
#[ignore = "takes a while"]
fn exports_stay_the_same_over_and_over() -> Result<()> {
    let rounds = std::env::var("ROUNDS").ok().and_then(|n| n.parse().ok());
    let rounds: u64 = rounds.unwrap_or(12);
    let first = std::env::var("FIRST").ok().and_then(|n| n.parse().ok());
    let first: u64 = first.unwrap_or(5_000);
    let mut done = 0;
    for k in 0..rounds {
        // Each song comes several times, as chance has a part in threads.
        let seed = first + k / 4;
        let s = song(seed)?;
        let from = (k * 1_777) % 9_000;
        let opts = mastering::Options {
            spec: if k % 3 == 2 {
                dithered()
            } else {
                Default::default()
            },
            range: Some((from, from + 5_000)),
            ..Default::default()
        };
        let what = format!("round {k}, seed {seed}");
        done += compare_exports(&s, &what, opts, &[1, 2, 4, 8, 3])?;
    }
    println!("{rounds} comparisons of {done} exports");
    assert!(done as u64 > rounds);
    Ok(())
}

/// 64 instruments with three devices each in eight groups, and four sends.
fn heavy() -> Result<Session> {
    let mut s = Session::default();
    let groups: Vec<_> = (0..8)
        .map(|i| s.routing.add(&format!("Group {i}")))
        .collect::<Result<_>>()?;
    let rooms: Vec<_> = (0..4)
        .map(|i| s.routing.add(&format!("Send {i}")))
        .collect::<Result<_>>()?;
    let d = &mut Dice::new(9);
    let with = |kinds: &[sound::Kind]| -> Result<sound::Patch> {
        let mut p = devices(&mut Dice::new(1), 0)?;
        for k in kinds {
            p.insert(p.len().checked_sub(1), sound::Module::new(*k))?;
        }
        Ok(p)
    };
    use instruments::Kind as I;
    use sound::Kind as K;
    let kinds = [I::Polysynth, I::Fm, I::Organ, I::Drums];
    for i in 0..64usize {
        let mut seq = Sequence::new(120, 2);
        seq.notes = (0..32)
            .map(|n| session::Note {
                tick: n / 4 * 480,
                key: 40 + ((n * 5 + i as u32) % 36) as u8,
                len: 440,
                velocity: 90,
                expression: Default::default(),
                ops: Default::default(),
            })
            .collect();
        seq.tidy();
        // A note effect has the notes played while mixing, not ahead of it.
        seq.fx = Chain(vec![Effector::new(Note::Humanize)]);
        seq.play_with(instruments::factory(kinds[i % 4]).swap_remove(0));
        let mut t = session::sequence::instrument_track(format!("{i}"), seq, 0, vec![])?;
        let clip = t.lane.clips[0].clone();
        t.lane.clips = (0..4)
            .map(|n| Clip {
                start: n * clip.len,
                ..clip.clone()
            })
            .collect();
        t.lane.volume = 0.2;
        t.lane.sound = with(&[K::EqPlus, K::CompPlus, K::Chorus])?;
        t.lane.routing.output = Output::Bus(groups[i % 8]);
        t.lane.routing.sends = vec![Send {
            bus: rooms[d.of(4)],
            level: 0.2,
            pre: false,
        }];
        s.tracks.push(t);
    }
    for i in 0..8 {
        s.routing.buses[i].effects = with(&[K::Eq, K::Compressor])?;
    }
    for i in 8..12 {
        s.routing.buses[i].effects = with(&[K::ReverbPlus])?;
    }
    Ok(s)
}
/// Frames per second of offline rendering. Run it on its own:
/// `cargo test --release how_fast -- --ignored --nocapture --test-threads=1`
#[test]
#[ignore = "measures the machine"]
fn how_fast_threads_render_a_large_project() -> Result<()> {
    let s = heavy()?;
    let units = Graph::new(&s, 0, false)?.plan.needs().len();
    println!("64 instruments, 192 devices, 8 groups, 4 sends: {units} units");
    let (mut alone, mut mix) = (0., None);
    for threads in [1, 2, 4, 8] {
        let mut best = 0f64;
        // Time in units, of all the time that the threads have. The rest goes
        // to waiting for the last ones and to adding up the mix.
        let mut busy = 0f64;
        for _ in 0..3 {
            let mut g = Graph::new(&s, 0, false)?;
            g.pool = Pool::offline(threads);
            let mut out = [[0.; 2]; BLOCK];
            let (mut frames, mut sum, mut work) = (0, 0u64, 0);
            let began = Instant::now();
            while frames < RATE as usize * 6 {
                frames += g.block(&mut out)?;
                work += g.plan.work();
                for x in bits(out.as_flattened()) {
                    sum = sum.rotate_left(5) ^ u64::from(x);
                }
            }
            let took = began.elapsed().as_secs_f64();
            if frames as f64 / took > best {
                best = frames as f64 / took;
                busy = work as f64 / 1e9 / took / threads as f64;
            }
            assert_eq!(*mix.get_or_insert(sum), sum);
        }
        if threads == 1 {
            alone = best;
        }
        println!(
            "{threads} threads: {best:>9.0} frames per second, {:.2} times real time, {:.2} times one thread",
            best / RATE as f64,
            best / alone
        );
        if threads > 1 {
            println!(
                "           {:.0}% of their time spent on units",
                busy * 100.
            );
        }
    }
    Ok(())
}
/// A patch of 300 modules and sixteen voices on one track, which is one unit of
/// work, and on eight. Run it on its own, as above.
#[test]
#[ignore = "measures the machine"]
fn how_fast_threads_render_patches_of_300_modules() -> Result<()> {
    let mut seq = Sequence::new(120, 4);
    seq.notes = (0..16)
        .map(|i| session::Note {
            tick: 0,
            key: 40 + i * 2,
            len: 4 * session::BAR,
            velocity: 100,
            expression: Default::default(),
            ops: Default::default(),
        })
        .collect();
    let mut t = session::sequence_track("Patch".into(), seq, Voice::Saw, 0, &[])?;
    t.lane.modular = modular::tests::quality::serious(40);
    t.lane.volume = 0.2;
    for tracks in [1, 8] {
        let s = Session {
            tracks: vec![t.clone(); tracks],
            ..Session::default()
        };
        let mut alone = 0.;
        for threads in [1, 2, 4, 8] {
            let mut g = Graph::new(&s, 0, false)?;
            g.pool = Pool::offline(threads);
            let mut out = [[0.; 2]; BLOCK];
            g.block(&mut out)?;
            let began = Instant::now();
            let mut frames = 0;
            while frames < RATE as usize {
                frames += g.block(&mut out)?;
            }
            let times = frames as f64 / RATE as f64 / began.elapsed().as_secs_f64();
            alone = if threads == 1 { times } else { alone };
            println!(
                "{tracks} tracks, {threads} threads: {times:.2} times real time, {:.2} times one thread",
                times / alone
            );
        }
    }
    Ok(())
}

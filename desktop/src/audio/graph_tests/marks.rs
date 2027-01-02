// SPDX-License-Identifier: GPL-3.0-or-later
//! Stem types with their trims, routes that go around the ends of a setting,
//! drawn curves with all the points there can be and points with random ranges,
//! for songs made up at random.
//! Each takes numbers of its own, so that the rest of a song is the same with
//! and without it.
use super::*;
use crate::audio::curves::{places, Dot, Drawing, Line, MOST};
use session::{
    folders::Row,
    stemtypes::Type,
    stretch::{Mode, Style},
};

/// Dice of its own for whoever makes up something else.
pub(in crate::audio) fn throws(seed: u64) -> impl FnMut(usize) -> usize {
    let mut d = Dice::new(seed);
    move |n| d.of(n)
}

/// Some zones of a sampler stretch as clips do, in one mode or another.
pub(super) fn stretches(p: &mut instruments::Patch) {
    for (i, z) in p.zones.iter_mut().enumerate() {
        let d = &mut Dice::new(18_000 + 8 * u64::from(z.root) + i as u64);
        if d.one(4) {
            z.way = instruments::Way::Stretched;
            z.stretch = Some(mode(d.of(Mode::VOICES.len())));
        }
    }
}
/// One more zone that does, above the others of a track with a sampler.
pub(super) fn stretched_zone(n: usize, t: &mut session::Track) {
    let patch = t.lane.sequence.as_mut().and_then(|q| q.patch.as_mut());
    let p = patch.filter(|p| p.kind == instruments::Kind::Sampler).expect("a sampler");
    let mut z = p.zones[0].clone();
    z.name = instruments::Way::Stretched.name().into();
    (z.low, z.high) = (84, 95);
    z.way = instruments::Way::Stretched;
    z.stretch = Some(mode(n % Mode::VOICES.len()));
    p.zones.push(z);
}
fn mode(at: usize) -> Style {
    Style {
        mode: Mode::VOICES[at],
        ..Style::fresh()
    }
}

/// Stem types on some tracks, folders and buses, and trims of them, some of
/// which move or are moved.
pub(super) fn types(d: &mut Dice, s: &mut Session) -> Result<()> {
    let mut all = Type::ALL.to_vec();
    all.push(Type::Named("Own".into()));
    for i in 0..s.tracks.len() {
        if !d.one(3) {
            s.set_type(Row::Track(i), Some(d.pick(&all)));
        }
    }
    for k in 0..s.folders.len() {
        if d.one(3) {
            s.set_type(Row::Folder(k), Some(d.pick(&all)));
        }
    }
    let ids: Vec<u16> = s.routing.buses.iter().map(|b| b.id).collect();
    for id in ids {
        if d.one(3) {
            s.set_bus_type(id, Some(d.pick(&all)))?;
        }
    }
    // The first type has a trim and the second a lane, and the others may.
    for (k, of) in s.types().used().into_iter().enumerate() {
        let param = automation::Param::Trim(of.clone());
        if k == 0 || d.one(2) {
            *s.routing.master.trims.gain_mut(&of) = d.real() * trim::MOST;
        }
        if k == 1 || d.one(2) {
            let points = (0..3)
                .map(|k| Point::new(k * 9_001, d.real(), Shape::Linear))
                .collect();
            automation::store(s, Owner::PROJECT, &param, points)?;
        }
    }
    Ok(())
}

/// How many settings of a device came in the last round. Songs that turn those
/// of every round leave them to dice of their own.
pub(super) fn newest(k: sound::Kind) -> usize {
    use sound::{rounds, Kind::*};
    match k {
        Chorus | Flanger => 3,
        Phaser | Tremolo | Convolver => 1,
        Compressor | Gate => 2,
        CompPlus | UpDown | Expander | DeEsser => 1,
        k => usize::from(rounds::loops(k)),
    }
}
/// The devices that random songs draw from. What gives a channel its key came
/// later and has dice of its own, in `sidechains`.
pub(in crate::audio) fn drawn() -> Vec<sound::Kind> {
    let all = sound::Kind::ALL.into_iter();
    all.filter(|k| *k != sound::Kind::ChannelKey).collect()
}
/// How many settings it had before.
pub(in crate::audio) fn known(k: sound::Kind) -> usize {
    k.specs().len() - newest(k)
}
/// The same for a modulator.
pub(super) fn had(k: Mover) -> usize {
    k.specs().len() - if matches!(k, Mover::Lfo | Mover::Random) { 2 } else { 0 }
}
/// Something that only older projects have.
pub(super) fn old(p: &automation::Param) -> bool {
    session::older::is_old(p) || matches!(p.base(), automation::Param::Macro(_))
}
/// What can be moved there, without what came in the last round. The parts of
/// older projects are still drawn, so that the rest of each song stays as it
/// was, and whoever draws one leaves it out.
pub(super) fn list(s: &Session, owner: Owner) -> Vec<automation::Param> {
    let mut all = automation::every(s, owner);
    all.retain(|p| match p.inmost() {
        automation::Param::Module { kind, param, .. } => (*param as usize) < known(*kind),
        automation::Param::Modulator { kind, param, .. } => (*param as usize) < had(*kind),
        _ => true,
    });
    all
}
/// What came in the last round, for most songs with buses.
pub(super) fn last(seed: u64, plain: bool, s: &mut Session) -> Result<()> {
    if plain || seed % 3 == 2 {
        return Ok(());
    }
    loops(&mut Dice::new(seed + 21_000), s)?;
    waves(&mut Dice::new(seed + 22_000), s);
    rooms(&mut Dice::new(seed + 23_000), s)?;
    sidechains(&mut Dice::new(seed + 24_000), s)?;
    nears(&mut Dice::new(seed + 25_000), s);
    Ok(())
}
/// Notes on channels of their own, some of which go by the notes before them.
fn nears(d: &mut Dice, s: &mut Session) {
    use session::notefx::Occurrence;
    let all: Vec<_> = Occurrence::ALL.into_iter().filter(|o| o.of_notes()).collect();
    for q in s.tracks.iter_mut().filter_map(|t| t.lane.sequence.as_mut()) {
        for n in &mut q.notes {
            if d.one(4) {
                n.ops.channel = d.of(3) as u8;
            }
            if d.one(5) {
                n.ops.occurrence = d.pick(&all);
            }
        }
    }
}
/// Waves that are worked out for every frame, have a length of their own or only
/// turn down, rows of values with a number, devices that ease towards what moves
/// them, and spaces that are added to the sound.
fn waves(d: &mut Dice, s: &mut Session) {
    use modulation::{eased, fine};
    let tracks = s.tracks.iter_mut().map(|t| (&mut t.lane.modulation, &mut t.lane.sound));
    let buses = s.routing.buses.iter_mut().map(|b| (&mut b.modulation, &mut b.effects));
    for (all, sound) in tracks.chain(buses) {
        for m in all.list.iter_mut().filter(|m| m.kind == Mover::Lfo) {
            m.params[fine::EVERY] = f32::from(d.one(2));
            m.params[fine::OWN] = if d.one(3) { 0.1 + d.real() } else { 0. };
            for r in m.routes.iter_mut().filter(|r| fine::meets(Mover::Lfo, &r.to)) {
                r.down = d.one(2);
            }
        }
        for m in all.list.iter_mut().filter(|m| m.kind == Mover::Random) {
            m.params[eased::FIXED] = if d.one(2) { (1 + d.of(3)) as f32 } else { 0. };
            m.params[eased::LENGTH] = if d.one(3) { 0.1 + d.real() } else { 0. };
        }
        for r in all.list.iter_mut().flat_map(|m| &mut m.routes) {
            r.eased = eased::meets(&r.to) && !r.around && d.one(2);
        }
        for m in sound.modules.iter_mut().filter(|m| m.kind == sound::Kind::Convolver) {
            m.params[sound::impulse::KEEP] = f32::from(d.one(2));
        }
    }
}
/// Sweeps that go by the song, by its bars or by themselves, wherever there is
/// one, and in one more device that comes last on some track.
pub(super) fn sweeps(d: &mut Dice, s: &mut Session) -> Result<()> {
    use sound::{rounds, Kind, Module};
    let own = |k: Kind| k.specs().iter().any(|s| s.name == "Sync");
    let sweeps = |k: Kind| newest(k) > 0 && !rounds::loops(k) && own(k);
    let kinds: Vec<_> = Kind::ALL.into_iter().filter(|k| sweeps(*k)).collect();
    let i = d.of(s.tracks.len());
    let own = &mut s.tracks[i].lane.sound;
    own.enabled = true;
    own.insert(own.len().checked_sub(1), Module::new(d.pick(&kinds)))?;
    let tracks = s.tracks.iter_mut().map(|t| &mut t.lane.sound);
    let buses = s.routing.buses.iter_mut().map(|b| &mut b.effects);
    for m in tracks.chain(buses).flat_map(|p| &mut p.modules) {
        let count = known(m.kind);
        if sweeps(m.kind) {
            for (v, spec) in m.params.iter_mut().zip(m.kind.specs()).skip(count) {
                *v = spec.land(d.real());
            }
            let sync = m.kind.specs().iter().position(|s| s.name == "Sync");
            m.params[sync.context("no Sync")?] = f32::from(!d.one(3));
        }
    }
    // One of them moves as well.
    let owner = Owner::Track(i);
    let mut all = automation::list(s, owner);
    all.retain(|p| match p {
        automation::Param::Module { kind, param, .. } => {
            sweeps(*kind) && *param as usize >= known(*kind)
        }
        _ => false,
    });
    let param = d.pick(&all);
    let points = (0..4)
        .map(|k| Point::new(k * 7_001, d.real(), Shape::Linear))
        .collect();
    automation::store(s, owner, &param, points)
}

/// One more track: a kit with sounds behind its first 64 pads, some of which
/// choke each other or have chains.
pub(super) fn pads(d: &mut Dice, s: &mut Session) -> Result<()> {
    use instruments::{percussion::NAMES, KNOWN, PADS};
    use session::{notefx, rig};
    let mut kit = instruments::factory(instruments::Kind::Drums).swap_remove(d.of(2));
    kit.set("kit.base", d.of(65) as f32);
    let some = (0..8).map(|i| match i {
        0..5 => KNOWN + d.of(PADS - KNOWN),
        _ => d.of(16),
    });
    let some: Vec<usize> = some.collect();
    for pad in &some {
        kit.dress(*pad, 1 + d.of(NAMES.len() - 1));
        kit.put(instruments::pad_place(*pad, 2), 30. + d.real() * 400.);
        kit.put(instruments::pad_place(*pad, instruments::CHOKING), d.of(3) as f32);
    }
    let mut seq = Sequence::new(120, 1);
    seq.notes = (0..24)
        .map(|i| super::union::hit(i, kit.key_of(d.pick(&some))))
        .collect();
    seq.tidy();
    // A note effect has the notes played while mixing, not ahead of it.
    let fx = notefx::Device::new(notefx::Kind::Humanize);
    seq.fx = notefx::Chain(vec![fx]);
    seq.play_with(kit);
    let mut t = session::sequence::instrument_track("All pads".into(), seq, 0, vec![])?;
    t.lane.volume = 0.3;
    if d.one(2) {
        let mut r = rig::Rig::new(rig::Kind::Pads);
        for pad in [some[0], some[7]] {
            r.add(session::Lane::cell("Chain".into()));
            r.cells.last_mut().context("no chain")?.pad = Some(pad as u8);
        }
        ensure!(r.valid(), "a container that cannot be");
        t.lane.rig = Some(Box::new(r));
    }
    s.tracks.push(t);
    Ok(())
}

/// Devices in the loops of all delays of a song, and of one that comes last on
/// some track, in case there is none.
pub(super) fn loops(d: &mut Dice, s: &mut Session) -> Result<()> {
    use sound::{rounds, Kind, Module};
    let kinds: Vec<_> = Kind::ALL.into_iter().filter(|k| rounds::loops(*k)).collect();
    let i = d.of(s.tracks.len());
    let own = &mut s.tracks[i].lane.sound;
    own.enabled = true;
    own.insert(own.len().checked_sub(1), Module::new(d.pick(&kinds)))?;
    let tracks = s.tracks.iter_mut().map(|t| &mut t.lane.sound);
    let buses = s.routing.buses.iter_mut().map(|b| &mut b.effects);
    for p in tracks.chain(buses) {
        for i in 0..p.modules.len() {
            let at = p.index_of(p.modules[i].id).context("lost")?;
            if !rounds::loops(p.modules[i].kind) {
                continue;
            }
            for _ in 0..1 + d.of(2) {
                let inside = [Kind::Lowpass, Kind::TwoWay, Kind::CompPlus, Kind::PingPong];
                let mut m = Module::new(d.pick(&inside));
                for (v, spec) in m.params.iter_mut().zip(m.kind.specs()) {
                    // No key from elsewhere, which could make a ring.
                    if d.one(3) && !matches!(spec.unit, sound::Unit::Choice(_)) {
                        *v = spec.land(d.real());
                    }
                }
                p.nest(at, 0, m)?;
            }
            let last = p.modules[i].params.len() - 1;
            p.modules[i].params[last] = f32::from(!d.one(4));
        }
    }
    Ok(())
}

/// Devices in the loops of most reverbs of a song, and of one that comes last
/// on some track, in case there is none.
fn rooms(d: &mut Dice, s: &mut Session) -> Result<()> {
    use sound::{rounds, Kind, Module};
    let kinds: Vec<_> = Kind::ALL.into_iter().filter(|k| rounds::roams(*k)).collect();
    let i = d.of(s.tracks.len());
    let own = &mut s.tracks[i].lane.sound;
    own.enabled = true;
    own.insert(own.len().checked_sub(1), Module::new(d.pick(&kinds)))?;
    let tracks = s.tracks.iter_mut().map(|t| &mut t.lane.sound);
    let buses = s.routing.buses.iter_mut().map(|b| &mut b.effects);
    for p in tracks.chain(buses) {
        for i in 0..p.modules.len() {
            let (kind, id) = (p.modules[i].kind, p.modules[i].id);
            let Some(place) = rounds::place(kind).filter(|_| rounds::roams(kind)) else {
                continue;
            };
            let at = p.index_of(id).context("lost")?;
            for _ in 0..d.of(3) {
                let inside = [Kind::Lowpass, Kind::TwoWay, Kind::TruePeak, Kind::CompPlus];
                p.nest(at, place, Module::new(d.pick(&inside)))?;
            }
        }
    }
    Ok(())
}

/// Devices in the key of dynamics, for those that are there, one more on some
/// track, and the strip of a channel that goes by a key.
fn sidechains(d: &mut Dice, s: &mut Session) -> Result<()> {
    use routing::Key;
    use sound::{Kind, Module};
    let i = d.of(s.tracks.len());
    let holds = [Kind::Compressor, Kind::CompPlus, Kind::UpDown, Kind::Expander, Kind::DeEsser, Kind::Gate];
    let own = &mut s.tracks[i].lane.sound;
    own.enabled = true;
    own.insert(own.len().checked_sub(1), Module::new(d.pick(&holds)))?;
    let mut before = s.clone();
    let from = s.tracks[d.of(s.tracks.len())].lane.routing.id;
    let (sound, dynamics) = match (s.routing.buses.len(), d.one(2)) {
        (n @ 1.., true) => {
            let b = &mut s.routing.buses[d.of(n)];
            (&mut b.effects, &mut b.dynamics)
        }
        _ => {
            let n = d.of(s.tracks.len());
            let l = &mut s.tracks[n].lane;
            (&mut l.sound, &mut l.routing.dynamics)
        }
    };
    sound.enabled = true;
    sound.insert(sound.len().checked_sub(1), Module::new(Kind::ChannelKey))?;
    if dynamics.key == Key::None && from != 0 {
        (dynamics.key, dynamics.threshold_db) = (Key::Track(from), -40.);
    }
    if routing::net(s).is_err() {
        // It would hear itself.
        std::mem::swap(s, &mut before);
    }
    let tracks = s.tracks.iter_mut().map(|t| &mut t.lane.sound);
    let buses = s.routing.buses.iter_mut().map(|b| &mut b.effects);
    for p in tracks.chain(buses) {
        for i in 0..p.modules.len() {
            let (kind, id) = (p.modules[i].kind, p.modules[i].id);
            if !p.modules[i].minds_key() {
                continue;
            }
            for name in ["SC listen", "Line up"] {
                let at = kind.specs().iter().position(|s| s.name == name);
                let at = at.context("no such setting")?;
                if kind == Kind::ChannelKey || at >= known(kind) {
                    p.modules[i].params[at] = f32::from(d.one(3));
                }
            }
            let at = p.index_of(id).context("lost")?;
            for _ in 0..d.of(3) {
                let inside = [Kind::Highpass, Kind::Drive, Kind::TruePeak, Kind::CompPlus];
                p.nest(at, 0, Module::new(d.pick(&inside)))?;
            }
        }
    }
    Ok(())
}

/// Clips of audio on tracks with notes and clips of notes among audio, in the
/// arrangement and in slots. Some have been through the devices already, and
/// some tracks have nothing to play their notes with.
pub(super) fn kinds(d: &mut Dice, s: &mut Session) -> Result<()> {
    let keys = |t: &session::Track| t.takes_notes() && t.lane.midi.output.is_none();
    let from = s.tracks.iter().find(|t| keys(t)).cloned();
    for i in 0..s.tracks.len() {
        if d.one(3) || s.tracks[i].lane.midi.output.is_some() {
            continue;
        }
        let (other, c) = match (keys(&s.tracks[i]), &from) {
            (false, None) => continue,
            (false, Some(t)) => (t.clone(), t.lane.clips[0].clone()),
            (true, _) => {
                let t = noise(20_000 + d.of(30_000) as u64, d.next())?;
                let c = t.lane.clips[0].clone();
                (t, c)
            }
        };
        let old = s.tracks[i].takes_notes();
        for _ in 0..1 + d.of(2) {
            let mut c = Clip {
                start: d.of(40_000) as u64,
                ..s.graft(i, &other, &c)?
            };
            c.past = c.audio && d.one(3);
            s.tracks[i].lane.clips.push(c);
        }
        let slot = d.of(4).min(s.scene_count().max(1) - 1);
        s.paste_slot(&other, &c, i, slot)?;
        if !old && d.one(2) {
            s.tracks[i].lane.rest.instrument = false;
        }
        for c in s.tracks[i].lane.clips.iter_mut() {
            c.past |= c.audio && d.one(5);
        }
    }
    Ok(())
}

/// Lead a route around the ends of some setting on every track and bus that has
/// one whose ends meet, and draw what the drawn modulators repeat.
pub(super) fn circles(d: &mut Dice, s: &mut Session) -> Result<()> {
    let mut owners: Vec<Owner> = (0..s.tracks.len()).map(Owner::Track).collect();
    owners.extend(s.routing.buses.iter().map(|b| Owner::Bus(b.id)));
    for owner in owners {
        let mut round = list(s, owner);
        round.retain(|p| !old(p));
        round.retain(|p| {
            modulation::round::meets(p) && modulation::refusal(s, owner, p).is_none()
        });
        let all = modulation::all_mut(s, owner).context("no place")?;
        for m in all.list.iter_mut().filter(|m| m.kind == Mover::Drawn) {
            places::to_modulator(m, &hills(d))?;
        }
        let from = all.list.iter().map(|m| m.id).collect::<Vec<_>>();
        if !from.is_empty() && !round.is_empty() {
            let (from, to) = (d.pick(&from), d.pick(&round));
            // A modulator that would move itself is refused.
            let _ = modulation::assign(s, owner, from, 0, &to, 0.3 + d.real() * 0.7);
        }
        let all = modulation::all_mut(s, owner).context("no place")?;
        for r in all.list.iter_mut().flat_map(|m| &mut m.routes) {
            r.around = modulation::round::meets(&r.to);
        }
    }
    Ok(())
}
/// Random ranges for half of the points of all curves and of all notes, and a
/// seed for them.
pub(super) fn ranges(d: &mut Dice, s: &mut Session) -> Result<()> {
    s.play.seed = d.next() as u32;
    let mut owners: Vec<Owner> = (0..s.tracks.len()).map(Owner::Track).collect();
    owners.extend(s.routing.buses.iter().map(|b| Owner::Bus(b.id)));
    owners.push(Owner::PROJECT);
    let roll = |d: &mut Dice, points: &mut Vec<Point>| {
        for p in points.iter_mut() {
            if d.one(2) {
                *p = p.ranged(0.01 + d.real() * 0.4, d.next() as u32);
            }
        }
    };
    for owner in owners {
        let all: Vec<_> = automation::curves(s, owner).iter().map(|c| c.param.clone()).collect();
        for param in all {
            // Automation clips keep curves of their own.
            if param == automation::Param::Tempo || s.held(owner, &param).is_some() {
                continue;
            }
            let mut points = automation::points(s, owner, &param).unwrap_or_default();
            roll(d, &mut points);
            automation::store(s, owner, &param, points)?;
        }
    }
    let bend = |d: &mut Dice, n: &mut session::Note| {
        for lane in Lane::ALL {
            let points = n.expression.points(lane);
            if points.is_empty() {
                continue;
            }
            // A little of the pitch goes a long way.
            let most = lane.widest() as usize / if lane == Lane::Pitch { 40 } else { 2 };
            let points = points.into_iter().map(|p| (p, d.of(most) as i16)).collect();
            n.expression.curves = n.expression.curves.with_ranges(lane, points);
        }
    };
    for t in &mut s.tracks {
        for c in t.lane.all_clips_mut() {
            c.curves.iter_mut().for_each(|c| roll(d, &mut c.points));
        }
        let notes = t.lane.sequence.iter_mut().flat_map(|q| &mut q.notes);
        notes.for_each(|n| bend(d, n));
    }
    Ok(())
}
/// A groove whose settings move, some of them under a relative curve as well.
pub(super) fn lilts(d: &mut Dice, s: &mut Session) -> Result<()> {
    use automation::{lilt::Beat, Layer, Param};
    s.play.groove.on = true;
    for b in Beat::ALL {
        for layer in [None, Some(Layer::Add)] {
            if !d.one(if layer.is_none() { 2 } else { 4 }) {
                continue;
            }
            let shapes = [Shape::Hold, Shape::Linear, Shape::Curve(0.4)];
            let points = (0..4u64).map(|k| {
                let at = k * 11_003 + d.of(9_000) as u64;
                let p = Point::new(at, d.real(), d.pick(&shapes));
                match d.one(2) {
                    true => p.ranged(0.05 + d.real() * 0.3, d.next() as u32),
                    false => p,
                }
            });
            let points = points.collect();
            automation::store(s, Owner::PROJECT, &Param::Groove(b).kind(layer), points)?;
        }
    }
    Ok(())
}
fn hills(d: &mut Dice) -> Drawing {
    let lines = [
        Line::Hold,
        Line::Straight,
        Line::Curved,
        Line::Smooth,
        Line::Bent,
    ];
    let dots = (0..MOST).map(|i| Dot {
        at: i as f64 / (MOST - 1) as f64,
        level: f64::from(d.real()),
        line: d.pick(&lines),
        bend: 0.25,
    });
    Drawing::new(false, dots.collect())
}

/// Sources of their own for devices, modules of patches and modulators, and
/// for keys of channels: tracks and buses behind and ahead of their faders,
/// and the chain of the device. What would feed back stays as it was. A song
/// that hears an input plays in real time only, see `io/tests/keys.rs`.
/// Tells how many devices of the song listen to something of their own.
pub(super) fn keys(d: &mut Dice, s: &mut Session) -> Result<usize> {
    use crate::audio::{modular, plugins::Tap, routing::Key, sound};
    use session::listening::Who;
    let mut owners: Vec<Owner> = (0..s.tracks.len()).map(Owner::Track).collect();
    owners.extend(s.routing.buses.iter().map(|b| Owner::Bus(b.id)));
    // Two compressors in a row on one channel, each to go by another key.
    let on = d.pick(&owners);
    let rack = match on {
        Owner::Track(i) => &mut s.tracks[i].lane.sound,
        Owner::Bus(id) => {
            let at = s.routing.index(id).context("no bus")?;
            &mut s.routing.buses[at].effects
        }
        _ => unreachable!(),
    };
    rack.enabled = true;
    for kind in [sound::Kind::CompPlus, sound::Kind::Gate] {
        rack.insert(rack.len().checked_sub(1), sound::Module::new(kind))?;
    }
    let mut all: Vec<Who> = vec![];
    for owner in &owners {
        all.push(Who::Channel(*owner));
        let (rack, movers, track) = match *owner {
            Owner::Track(i) => (&s.tracks[i].lane.sound, &s.tracks[i].lane.modulation, Some(i)),
            Owner::Bus(id) => {
                let b = s.routing.bus(id).context("no bus")?;
                (&b.effects, &b.modulation, None)
            }
            _ => unreachable!(),
        };
        let way = Default::default();
        let devices = (0..rack.len()).filter_map(|i| rack.module(i));
        let keyed = devices.filter(|m| m.kind.takes_key());
        all.extend(keyed.map(|m| Who::Device(*owner, way, m.id)));
        let hears = movers.list.iter().filter(|m| m.kind.hears_sound());
        all.extend(hears.map(|m| Who::Modulator(*owner, way, m.id)));
        if let Some(i) = track {
            let nodes = s.tracks[i].lane.modular.nodes.iter();
            let nodes = nodes.filter(|n| n.kind == modular::Kind::Sidechain);
            all.extend(nodes.map(|n| Who::Module(i, way, n.id)));
        }
    }
    for who in all {
        let new = matches!(who, Who::Device(owner, ..) if owner == on);
        if !new && !d.one(3) {
            continue;
        }
        let tap = match d.of(8) {
            0 if who.takes_own() => Tap::OWN,
            _ => {
                let from = d.pick(&owners);
                let tap = s.source_of(from)?;
                let pre = d.one(2);
                let ahead = pre && who.takes_all() && matches!(tap.key, Key::Track(_));
                Tap {
                    pre,
                    first: ahead && d.one(3),
                    ..tap
                }
            }
        };
        let old = s.clone();
        s.listen(who, Some(tap))?;
        if routing::check(s).is_err() {
            *s = old;
        }
    }
    let own = s.listeners();
    let own = own.iter().filter(|l| !l.shared);
    Ok(own.filter(|l| matches!(l.who, Who::Device(..))).count())
}

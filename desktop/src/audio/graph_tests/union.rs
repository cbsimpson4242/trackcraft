// SPDX-License-Identifier: GPL-3.0-or-later
//! Songs that between them use everything the program has: every device, note
//! effect, module, modulator, instrument, way of the sampler and drum voice,
//! with hosted plug-ins among them, under a key that changes.
use super::*;
use crate::audio::plugins::{studio_tests::studio, tests::setup};
use session::{hosted, notefx::Program};
use std::collections::HashSet;

pub(crate) const SONGS: usize = 5;
/// Tracks that every song gets beside those that chance gives it.
const MORE: usize = 5;

/// Takes everything in a list in turn, over all songs and tracks.
fn turns<T: Copy>(all: &[T], each: usize, song: usize, track: usize) -> Vec<T> {
    let from = (song * MORE + track) * each;
    let some = (from..from + each).map(|i| all[i % all.len()]);
    some.collect()
}
fn drums(model: usize) -> instruments::Patch {
    let mut p = instruments::Patch::new(instruments::Kind::Drums);
    for m in 1..instruments::percussion::NAMES.len() {
        p.dress((m + model) % 40, m);
    }
    p
}
pub(super) fn sampled(way: usize) -> Result<session::Track> {
    use instruments::{Kind as I, Patch, Way, Zone};
    let mut p = Patch::new(I::Sampler);
    // The last way of all is added by `marks`.
    p.zones = Way::ALL[..5]
        .iter()
        .enumerate()
        .map(|(i, w)| {
            let mut z = Zone::new(w.name().into(), 0, 24_000, 60);
            (z.low, z.high) = (12 * i as u8 + 24, 12 * i as u8 + 35);
            (z.way, z.beats) = (*w, 1.);
            z.marks = vec![6_000, 12_000];
            z
        })
        .collect();
    p.zones.rotate_left(way % 5);
    let tone = |i: usize| (i as f32 * 0.031).xsin() * 0.4 * (1. - (i % 12_000) as f32 / 12_000.);
    let bank = vec![session::bank::keep(
        &(0..48_000).map(tone).collect::<Vec<_>>(),
    )?];
    let mut seq = Sequence::new(120, 1);
    seq.notes = (0..10).map(|i| hit(i, 24 + i as u8 * 6)).collect();
    seq.play_with(p);
    session::sequence::instrument_track("Sampler".into(), seq, 0, bank)
}
pub(super) fn hit(i: u32, key: u8) -> session::Note {
    session::Note {
        tick: i * 24,
        key,
        len: 40 + i * 7 % 90,
        velocity: 60 + (i * 11 % 60) as u8,
        expression: Default::default(),
        ops: Default::default(),
    }
}

/// One of the songs. Together they have everything.
pub(crate) fn whole(n: usize) -> Result<Session> {
    let (mut s, plain) = new(700 + n as u64)?;
    let d = &mut Dice::new(9_000 + n as u64);
    for t in &mut s.tracks {
        t.lane.solo = false;
    }
    for b in &mut s.routing.buses {
        b.solo = false;
    }
    // What a curve names is stored first, as the pages do.
    for i in 0..s.tracks.len() {
        let mut curves = std::mem::take(&mut s.tracks[i].lane.curves);
        // The song had other note effects at first. Formats leave out curves for
        // what is gone, with a warning.
        curves.retain(|c| automation::info(&s, Owner::Track(i), &c.param).is_some());
        for c in &curves {
            automation::settle(&mut s, Owner::Track(i), &c.param);
        }
        s.tracks[i].lane.curves = curves;
    }
    let first = s.tracks.len();
    let guide = routing::track_key(&mut s, 0)?;
    for k in 0..MORE {
        let mut t = match k {
            0 => sampled(n)?,
            1 => {
                let mut seq = Sequence::new(120, 1);
                let count = instruments::percussion::NAMES.len() as u32;
                // Every pad once, so that all voices are heard.
                seq.notes = (0..count)
                    .map(|i| hit(i % 13, 36 + (i as usize + n) as u8 % 40))
                    .collect();
                seq.notes.sort();
                seq.play_with(drums(n));
                session::sequence::instrument_track("Pads".into(), seq, 0, vec![])?
            }
            _ => {
                let all: Vec<_> = instruments::Kind::ALL
                    .into_iter()
                    .filter(|k| *k != instruments::Kind::Sampler)
                    .collect();
                let kind = turns(&all, 1, n, k)[0];
                let mut seq = notes(d, true);
                let mut p = instruments::factory(kind).swap_remove(0);
                if kind == instruments::Kind::Drum {
                    p.dress_alone(1 + (n * 7 + k) % (instruments::percussion::NAMES.len() - 1));
                }
                seq.play_with(p);
                session::sequence::instrument_track("Notes".into(), seq, 0, vec![])?
            }
        };
        t.lane.volume = 0.5;
        let l = &mut t.lane;
        // Devices, four at a time, and a patch of its own.
        let mut p = sound::Patch {
            enabled: true,
            ..Default::default()
        };
        for kind in turns(&sound::Kind::ALL, 4, n, k) {
            p.insert(p.len().checked_sub(1), sound::Module::new(kind))?;
        }
        for m in p
            .modules
            .iter_mut()
            .filter(|m| m.kind == sound::Kind::Receiver)
        {
            m.tap = Some(plugins::Tap {
                key: guide,
                pre: false,
                first: true,
            });
        }
        l.sound = p;
        l.modular = modules(d, &turns(modular::Kind::ALL, 11, n, k))?;
        let seq = l.sequence.as_mut().context("no notes")?;
        seq.fx = Chain(
            turns(&Note::ALL, 2, n, k)
                .into_iter()
                .map(|kind| {
                    let mut fx = Effector::new(kind);
                    if let (Note::ChordFit, Key::Track(id)) = (kind, guide) {
                        fx.values[1] = id as i16;
                    }
                    if let (Note::Receiver, Key::Track(id)) = (kind, guide) {
                        fx.values[0] = id as i16;
                    }
                    if kind == Note::Patch {
                        fx.patch = Program::new(modular::Patch::notes()).ok();
                    }
                    steps::stir(d, &mut fx);
                    fx
                })
                .collect(),
        );
        s.tracks.push(t);
    }
    // And one with containers in containers, of every kind over all songs.
    let kinds = session::rig::Kind::ALL;
    let kind = Some(kinds[n % kinds.len()]);
    let mut nested = crate::audio::rig::tests::nest(&mut |k| d.of(k), n == 1, kind)?;
    nested.lane.volume = 0.5;
    s.tracks.push(nested);
    for track in [first, first + 2] {
        hosted::insert(&mut s, Owner::Track(track), studio("octave"), None)?;
    }
    hosted::insert(&mut s, Owner::Track(first + 1), studio("late"), None)?;
    let seat = hosted::insert(&mut s, Owner::Track(first), studio("listen"), None)?;
    s.settle_plugins();
    s.plugin_mut(seat).context("no plug-in")?.key = Some(plugins::Tap {
        key: guide,
        pre: true,
        first: false,
    });
    // A group that nobody has touched is written as the 1 that it stands for.
    let groups = s.tracks.iter().map(|t| usize::from(t.lane.group)).max();
    let groups = groups.unwrap_or(0).max(s.extra_groups.len());
    s.extra_groups.resize(groups, 1.);
    // Curves and modulators on all of it, with values of patches among them.
    let keys = [guide];
    for k in 0..=MORE {
        let owner = Owner::Track(first + k);
        let mut some = curves(d, &s, owner, 9);
        some.retain(|c| modulation::refusal(&s, owner, &c.param).is_none());
        for c in &some {
            automation::settle(&mut s, owner, &c.param);
        }
        s.tracks[first + k].lane.curves = some;
        for (i, kind) in turns(&Mover::ALL, 2, n, k).into_iter().enumerate() {
            let mut m = Modulator::new(kind, Home::Track);
            if let (true, Key::Track(id)) = (kind.listens(), keys[0]) {
                m.key = id;
            }
            mover(d, &mut s, owner, m, i)?;
        }
        mover(
            d,
            &mut s,
            owner,
            Modulator::new(Mover::Offered, Home::Track),
            3,
        )?;
    }
    // A cue, sides, parts that are deactivated, and a map that winds.
    let mut rest = s.tracks.split_off(first);
    desk(d, &mut s, false);
    for t in &mut rest {
        let l = &mut t.lane;
        l.routing.cue = d.one(2);
        l.routing.side = d.pick(&[None, Some(master::Side::A), Some(master::Side::B)]);
        // The one with containers may have no note effects.
        if let Some(q) = l.sequence.as_mut().filter(|_| d.one(3)) {
            q.fx.0.iter_mut().take(1).for_each(|fx| fx.off = true);
        }
        if let Some(p) = l.sequence.as_mut().and_then(|q| q.patch.as_mut()) {
            if p.kind == instruments::Kind::Drums {
                // The others came later, see `marks::pads`.
                (0..instruments::KNOWN)
                    .filter(|_| d.one(9))
                    .for_each(|i| p.rest_pad(i, true));
            }
        }
        let last = l
            .sound
            .modules
            .iter_mut()
            .rev()
            .find(|m| m.hosted.is_none());
        last.into_iter().for_each(|m| m.off = d.one(3));
    }
    s.tracks.extend(rest);
    // Those that came later have types as well.
    marks::types(&mut Dice::new(12_000 + n as u64), &mut s)?;
    marks::circles(&mut Dice::new(13_000 + n as u64), &mut s)?;
    marks::lilts(&mut Dice::new(16_000 + n as u64), &mut s)?;
    marks::ranges(&mut Dice::new(15_000 + n as u64), &mut s)?;
    marks::keys(&mut Dice::new(17_000 + n as u64), &mut s)?;
    marks::stretched_zone(n, &mut s.tracks[first]);
    if n > 0 {
        winds(d, &mut s)?;
    }
    marks::last(700 + n as u64, plain, &mut s)?;
    Ok(s)
}
/// Ramps and jumps of the tempo, and other meters on the way.
fn winds(d: &mut Dice, s: &mut Session) -> Result<()> {
    use session::tempo::{parts, Meter, Point};
    let mut beat = 0.;
    let points: Vec<_> = (0..5)
        .map(|_| {
            let at = parts(beat);
            beat += 0.2 + f64::from(d.real());
            Point {
                at,
                bpm: (70. + f64::from(d.real()) * 120.).into(),
                ramp: !d.one(3),
            }
        })
        .collect();
    let meter = |at: f64, over, under| Meter {
        at: parts(at),
        over,
        under,
    };
    s.retime(
        &points,
        &[meter(0., 3, 8), meter(1.5, 5, 16), meter(4., 4, 4)],
    )?;
    s.refit_audio()?;
    s.check_whole()
}
pub(super) fn mover(
    d: &mut Dice,
    s: &mut Session,
    owner: Owner,
    m: Modulator,
    n: usize,
) -> Result<()> {
    let outs = m.kind.outputs().len();
    let id = modulation::all_mut(s, owner).context("no place")?.add(m)?;
    let mut all = marks::list(s, owner);
    all.retain(|p| modulation::refusal(s, owner, p).is_none());
    // One of the notes, one of the hosted plug-ins, and two of all.
    use automation::Param as P;
    let some =
        |f: &dyn Fn(&P) -> bool| -> Vec<P> { all.iter().filter(|p| f(p)).cloned().collect() };
    let notes = some(&|p| matches!(p, P::Notes { .. } | P::NoteNode { .. }));
    let hosted = some(&|p| matches!(p, P::Hosted { .. } | P::Player { .. }));
    for list in [&notes, &hosted, &all, &all] {
        if list.is_empty() {
            continue;
        }
        let by = (d.real() - 0.5) * 0.5;
        let _ = modulation::assign(s, owner, id, (n % outs) as u8, &d.pick(list), by);
    }
    Ok(())
}
/// Modules in a row, with a value that is offered at the end.
fn modules(d: &mut Dice, kinds: &[modular::Kind]) -> Result<modular::Patch> {
    use modular::{Cable, Kind, Node, Patch};
    let mut p = Patch {
        enabled: true,
        voices: 2,
        ..Default::default()
    };
    p.add(Node::new(Kind::Input))?;
    p.add(Node::new(Kind::Oscillator))?;
    for kind in kinds {
        let mut n = Node::new(*kind);
        n.tonal = kind.tonal() && d.one(2);
        p.add(n)?;
    }
    let last = p.nodes.len() - 1;
    let out = p.add(Node::new(Kind::Output))?;
    let value = p.add(Node::new(Kind::ValueOut))?;
    let mut wire = |from: usize, to: usize, input: usize, amount| {
        let cable = Cable {
            from: p.nodes[from].id,
            output: 0,
            to: p.nodes[to].id,
            input: input as u8,
            amount,
        };
        // Whatever has no such port, or would need a delay, is left out.
        let _ = p.connect(cable);
    };
    wire(0, out, 0, 0.6);
    for i in 2..=last {
        wire(i % 2, i, 0, 1.);
        wire(i - 1, i, 1, 0.3);
        wire(i, out, 0, 0.1);
        wire(i, value, 0, 0.5);
    }
    p.check()?;
    Ok(p)
}

/// Everything there is comes up in one of the songs.
fn complete(songs: &[Session]) {
    let lanes = || songs.iter().flat_map(|s| &s.tracks).map(|t| &t.lane);
    let modules: HashSet<_> = lanes()
        .flat_map(|l| l.modular.nodes.iter().map(|n| n.kind.name()))
        .collect();
    let missing = modular::Kind::ALL
        .iter()
        .filter(|k| !modules.contains(k.name()));
    assert_eq!(missing.map(|k| k.name()).collect::<Vec<_>>(), [""; 0]);
    let devices: HashSet<_> = lanes()
        .flat_map(|l| l.sound.modules.iter().map(|m| m.kind.name()))
        .collect();
    let missing = sound::Kind::ALL
        .iter()
        .filter(|k| !devices.contains(k.name()));
    assert_eq!(missing.map(|k| k.name()).collect::<Vec<_>>(), [""; 0]);
    let chains = || lanes().filter_map(|l| l.sequence.as_ref());
    let effects: HashSet<_> = chains()
        .flat_map(|q| &q.fx.0)
        .map(|d| d.kind.name())
        .collect();
    assert_eq!(effects.len(), Note::ALL.len());
    let players: HashSet<_> = chains()
        .filter_map(|q| q.patch.as_ref())
        .map(|p| format!("{:?}", p.kind))
        .collect();
    assert_eq!(players.len(), instruments::Kind::ALL.len(), "{players:?}");
    let ways: HashSet<_> = chains()
        .filter_map(|q| q.patch.as_ref())
        .flat_map(|p| p.zones.iter().map(|z| z.way.name()))
        .collect();
    assert_eq!(ways.len(), instruments::Way::ALL.len());
    let voices: HashSet<_> = chains()
        .filter_map(|q| q.patch.as_ref())
        .filter(|p| p.kind == instruments::Kind::Drums)
        .flat_map(|p| (0..instruments::PADS).map(|i| p.pad_model(i)))
        .collect();
    assert!(voices.len() >= instruments::percussion::NAMES.len() - 1);
    let movers: HashSet<_> = songs.iter().flat_map(|s| moved(s).0).collect();
    let missing = Mover::ALL.iter().filter(|k| !movers.contains(k));
    assert_eq!(missing.map(|k| k.name()).collect::<Vec<_>>(), [""; 0]);
    assert!(songs.iter().filter(|s| !s.one_tempo()).count() >= songs.len() - 1);
    let drawn = lanes().flat_map(|l| &l.modulation.list);
    let mut drawn = drawn.filter_map(crate::audio::curves::places::of_modulator);
    assert!(drawn.any(|p| p.points.len() == crate::audio::curves::MOST));
    let mut chains = lanes().filter_map(|l| l.sequence.as_ref());
    assert!(chains.any(|q| q.fx.0.iter().any(|d| d.off)));
    for s in songs {
        assert!(!s.tonal.is_default() && s.seats().len() >= 4);
        // Things of several types, a trim that is moved and one with a lane.
        let trims = &s.routing.master;
        assert!(s.types().used().len() >= 3 && trims.trims.types().next().is_some());
        let trim = |c: &Curve| matches!(c.param, automation::Param::Trim(_));
        assert!(trims.curves.iter().any(trim));
        let all = s.tracks.iter().flat_map(|t| &t.lane.modulation.list);
        assert!(all.flat_map(|m| &m.routes).any(|r| r.around));
        let lanes = || s.tracks.iter().map(|t| &t.lane);
        assert!(lanes().any(|l| l.routing.cue) && lanes().any(|l| l.routing.side.is_some()));
        assert!(matches!(s.awake(), std::borrow::Cow::Owned(_)));
        let moves = |p: &automation::Param| {
            use automation::Param as P;
            matches!(p, P::Notes { .. } | P::NoteNode { .. })
        };
        let routes = s.tracks.iter().flat_map(|t| &t.lane.modulation.list);
        assert!(routes.flat_map(|m| &m.routes).any(|r| moves(&r.to)));
    }
}

#[test]
fn everything_together_is_the_same_on_any_number_of_threads() -> Result<()> {
    let _dir = setup();
    let songs: Vec<_> = (0..SONGS).map(whole).collect::<Result<_>>()?;
    complete(&songs);
    let mut heard = 0;
    for (n, s) in songs.iter().enumerate().take(if SLOW { 1 } else { SONGS }) {
        routing::check(s)?;
        let frames = if SLOW { 4_000 } else { 16_000 };
        heard += usize::from(assert_same(s, n as u64 * 3, frames, 1)?);
    }
    assert!(heard > 0);
    Ok(())
}

/// The song without what moves the one parameter of the plug-in "late", which is
/// its latency. A plug-in starts again for a new one, and live it does so when it
/// gets to it. Exports wait for it, and are compared with all of it.
fn at_one_latency(s: &Session) -> Session {
    let mut s = s.clone();
    for t in &mut s.tracks {
        let l = &mut t.lane;
        let late = l.sound.modules.iter().filter(|m| {
            let own = m.hosted.as_ref().map_or(0, |p| p.latency(Rate::FILE));
            own > 0
        });
        let late: Vec<u16> = late.map(|m| m.id).collect();
        let other = |p: &automation::Param| match p {
            automation::Param::Hosted { module, .. } => !late.contains(module),
            _ => true,
        };
        l.curves.retain(|c| other(&c.param));
        for m in &mut l.modulation.list {
            m.routes.retain(|r| other(&r.to));
        }
    }
    s
}
/// What is played live is what the graph makes, on one thread and on eight.
pub(in crate::audio) fn heard_live(s: &Session, n: usize) -> Result<()> {
    let s = &at_one_latency(s);
    let blocks = 60;
    let once = |threads: usize| -> Result<Option<Vec<f32>>> {
        pool::FORCED.set(threads);
        let begun = Instant::now();
        let made = Playback::simulated_mix(s, 0, false);
        pool::FORCED.set(0);
        let (mut p, mut out) = made?;
        // Live, a plug-in that starts or answers too late is played without. A
        // machine that is busy with other things is not what is tested here.
        let seats = s.seats();
        let mut hosts = seats.iter().map(|x| plugins::live::find(x.2.uid()));
        let hosts: Vec<_> = hosts.by_ref().flatten().collect();
        let running =
            |h: &Arc<plugins::live::Instance>| h.status() == plugins::live::Status::Running;
        let there = begun.elapsed() < plugins::live::WAIT
            && hosts.len() == seats.len()
            && hosts.iter().all(running);
        let mut all: Vec<f32> = vec![];
        for _ in 0..blocks {
            all.extend(out.play(512, Instant::now()));
        }
        let kept = |h: &Arc<plugins::live::Instance>| {
            running(h) && h.misses.load(std::sync::atomic::Ordering::Relaxed) == 0
        };
        let there = there && hosts.iter().all(kept);
        p.stop()?;
        Ok(there.then_some(all))
    };
    let live = |threads: usize| -> Result<Vec<f32>> {
        for _ in 0..10 {
            if let Some(all) = once(threads)? {
                return Ok(all);
            }
        }
        bail!("song {n}: no run in which every plug-in was there in time")
    };
    let (one, eight) = (live(1)?, live(8)?);
    let apart = |a: &[f32], b: &[f32]| {
        a.iter()
            .zip(b)
            .position(|(a, b)| a.to_bits() != b.to_bits())
    };
    assert_eq!(apart(&one, &eight), None, "song {n}");
    let mut g = Graph::new(&s.at_own(), 0, false)?;
    let (mut mix, mut buf) = (vec![], [[0.; 2]; BLOCK]);
    while mix.len() < one.len() {
        let k = g.block(&mut buf)?;
        mix.extend(buf[..k].iter().map(|f| f[0].clamp(-1., 1.)));
        if k < BLOCK {
            break;
        }
    }
    let some = one.len().min(mix.len());
    let far = one[..some].iter().zip(&mix[..some]);
    let far = far.fold(0f32, |m, (a, b)| m.max((a - b).abs()));
    assert!(far < 1e-6, "song {n}: {far}");
    Ok(())
}

/// What is played live is what an export writes, on one thread and on eight,
/// and a file that was opened again has it all.
#[test]
fn everything_together_plays_as_it_is_exported() -> Result<()> {
    let _dir = setup();
    for n in 0..if SLOW { 1 } else { SONGS } {
        let s = export_and_return(&whole(n)?, n)?;
        // Without optimization no song like this keeps up with the clock.
        if !SLOW {
            heard_live(&s, n)?;
        }
    }
    Ok(())
}
/// Save a song twice and export it on any number of threads. Gives back what was
/// opened again.
pub(in crate::audio) fn export_and_return(s: &Session, n: usize) -> Result<Session> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("one.tcs");
    s.save(&path, false)?;
    let bytes = std::fs::read(&path)?;
    let s = Session::open(&path)?;
    let again = dir.path().join("again.tcs");
    s.save(&again, false)?;
    assert!(std::fs::read(&again)? == bytes, "song {n} is saved anew");
    let opts = mastering::Options {
        range: Some((0, if SLOW { 4_000 } else { 24_000 })),
        ..Default::default()
    };
    let threads: &[usize] = if SLOW { &[1, 4] } else { &[1, 2, 3, 4, 8] };
    assert!(compare_exports(&s, &format!("song {n}"), opts, threads)? > 0);
    Ok(s)
}

/// Passes over the notes of a track, those in its containers and those that it
/// receives.
fn passes_of(s: &Source, all: &mut Vec<Option<(u32, usize)>>) {
    all.extend(s.notes.as_ref().map(|n| n.passes()));
    // A track that nothing else hears the notes of plays them by itself.
    all.push(s.reel.opened().map(|n| (0, n)));
    s.guests.iter().for_each(|g| passes_of(&g.source, all));
    let cells = s.rig.iter().flat_map(|r| &r.cells);
    cells.for_each(|c| passes_of(&c.source, all));
}

/// The thread that makes the sound takes nothing from the heap, whatever is in
/// a song.
#[test]
fn everything_together_takes_nothing_from_the_heap() -> Result<()> {
    let _dir = setup();
    for n in 0..if SLOW { 1 } else { SONGS } {
        quiet(&whole(n)?, n)?;
    }
    Ok(())
}
pub(in crate::audio) fn quiet(s: &Session, n: usize) -> Result<()> {
    let mut g = Graph::new(s, 0, false)?;
    g.pool = pool::Pool::offline(1);
    let mut buf = [[0.; 2]; BLOCK];
    let passes = |g: &Graph| -> Vec<_> {
        let mut all = vec![];
        g.sources.iter().for_each(|s| passes_of(s, &mut all));
        all
    };
    let mut quiet = 0;
    for block in 0..if SLOW { 60 } else { 300 } {
        let (mut done, before) = (Ok(0), passes(&g));
        let took = allocations(|| done = g.block(&mut buf));
        if done? == 0 {
            break;
        }
        // Nobody takes what is meant for instruments outside.
        for tap in g.sources.iter_mut().filter_map(|s| s.external.as_mut()) {
            tap.empty();
        }
        // The mix is made ahead of the sound, and makes the notes of a clip
        // where that begins. Plug-ins come up with the first blocks.
        if block >= 16 && before == passes(&g) {
            assert!(took == 0, "song {n}, block {block}: {took}");
            quiet += 1;
        }
    }
    assert!(quiet > 30, "song {n}: {quiet}");
    Ok(())
}

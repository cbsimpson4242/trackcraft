// SPDX-License-Identifier: GPL-3.0-or-later
//! The sampler's ways to play and the drum voices under modulators: moved for
//! each note, and on every frame.
use super::*;
use crate::{
    audio::{
        device_tests::allocations,
        instruments::{self, percussion, Kind as I, Patch, Way, Zone},
        modulation::{self, assign, rush, Home, Kind, Modulator},
    },
    session::bank,
};

/// Tick, key, length and velocity of notes at 120 beats a minute.
type Part<'a> = &'a [(u32, u8, u32, u8)];
/// Two seconds with four beats and a tone that takes a while to come around.
fn beats() -> Vec<f32> {
    (0..192_000)
        .map(|i| {
            let i = i / 2;
            let beat = 1. - (i % 12_000) as f32 / 12_000.;
            ((i as f32 * 0.03).sin() + (i as f32 * 0.171).sin() * 0.5) * 0.3 * beat
        })
        .collect()
}
fn keys(patch: Patch, notes: Part) -> Result<Session> {
    let mut seq = Sequence::new(120, 1);
    seq.notes = notes
        .iter()
        .map(|&(tick, key, len, velocity)| Note {
            tick,
            key,
            len,
            velocity,
            expression: Default::default(),
            ops: Default::default(),
        })
        .collect();
    let samples = match patch.kind {
        I::Sampler => vec![bank::keep(&beats())?],
        _ => vec![],
    };
    seq.play_with(patch);
    let mut t = session::sequence::instrument_track("Keys".into(), seq, 0, samples)?;
    t.lane.volume = 1.;
    Ok(Session {
        master: 1.,
        tracks: vec![t],
        ..Session::default()
    })
}
/// A sampler with one zone that plays in one way.
fn sampler(way: Way) -> Patch {
    let mut p = Patch::new(I::Sampler).with(&[
        ("motion.speed", 60.),
        ("grains.scatter", 0.),
        ("spray.position", 0.),
        ("spectral.follow", 100.),
        ("fragments.tail", 1.),
        ("amp_env.velocity", 0.),
        ("voice.count", 64.),
    ]);
    let mut z = Zone::new("x".into(), 0, 96_000, 57);
    z.way = way;
    z.repeat = Some((24_000, 72_000));
    z.marks = (1..8).map(|k| k * 12_000).collect();
    z.beats = 4.;
    p.zones = vec![z];
    p
}
fn alone(model: usize) -> Patch {
    let mut p = Patch::new(I::Drum).with(&[("filter.cutoff", 6_000.)]);
    p.dress_alone(model);
    p
}
fn on_pad(model: usize) -> Patch {
    let mut p = Patch::new(I::Drums);
    p.dress(0, model);
    p
}
fn setting(kind: I, id: &str) -> Param {
    Param::Patch {
        kind,
        id: id.into(),
    }
}
fn at_home(kind: Kind, set: &[(&str, f32)]) -> Modulator {
    Modulator::new(kind, Home::Instrument).with(set)
}
fn moved(s: &Session, m: Modulator, to: &Param, by: f32) -> Result<Session> {
    let mut s = s.clone();
    let id = modulation::all_mut(&mut s, TRACK)
        .context("no track")?
        .add(m)?;
    assign(&mut s, TRACK, id, 0, to, by)?;
    Ok(s)
}
/// Moved by a sound that nobody hears itself.
fn with_sound(s: &Session, to: &Param, by: f32, f: impl Fn(u64) -> f32) -> Result<Session> {
    let mut s = s.clone();
    let mut t = sound(96_000, |i| [f(i); 2])?;
    t.lane.routing.output = routing::Output::Off;
    s.tracks.push(t);
    let mut m = at_home(Kind::Signal, &[("Listen to", 1.)]);
    m.key = match routing::track_key(&mut s, 1)? {
        routing::Key::Track(id) => id,
        _ => 0,
    };
    moved(&s, m, to, by)
}
fn energy(x: &[f32]) -> f32 {
    x.iter().map(|x| x * x).sum::<f32>().sqrt()
}
fn gap(a: &[f32], b: &[f32]) -> f32 {
    let all: Vec<f32> = a.iter().zip(b).map(|(a, b)| a - b).collect();
    energy(&all)
}
/// Every way of the sampler and every drum voice, by itself and on a pad, with
/// the key that plays it.
fn players() -> Vec<(String, Patch, u8)> {
    let ways = Way::ALL.map(|w| (w.name().to_string(), sampler(w), 57));
    let drums = (1..percussion::NAMES.len()).flat_map(|m| {
        let name = percussion::NAMES[m];
        [
            (name.to_string(), alone(m), 60),
            (format!("{name} on a pad"), on_pad(m), 36),
        ]
    });
    ways.into_iter().chain(drums).collect()
}

#[test]
fn every_setting_of_every_drum_voice_moves_for_each_note_by_itself() -> Result<()> {
    for (n, (name, p, key)) in players().into_iter().enumerate().skip(Way::ALL.len()) {
        if cfg!(debug_assertions) && n % 9 != 0 {
            continue;
        }
        let kind = p.kind;
        let used: Vec<String> = match kind {
            I::Drum => {
                let knobs = percussion::knobs(p.alone());
                let mine = ["a", "b", "c", "d", "e", "f"].into_iter().zip(knobs);
                let mine = mine.filter(|k| k.1 != "-").map(|k| format!("knob.{}", k.0));
                let more = ["hit.tune", "hit.decay", "out.pan", "filter.cutoff"];
                mine.chain(more.map(String::from)).collect()
            }
            _ => {
                let mine = ["a", "b", "c", "d", "e", "f"].into_iter();
                let mine = mine.zip(p.pad_knobs(0)).filter(|k| k.1 != "-").map(|k| k.0);
                let more = ["tune", "decay", "gain", "pan"];
                mine.chain(more).map(|k| format!("pad01.{k}")).collect()
            }
        };
        // Two hits that are as hard as each other, and one that is softer.
        let part = [(0, key, 300, 127), (400, key, 300, 127)];
        let plain = keys(p.clone(), &part)?;
        let dry = render(&plain)?;
        assert!(energy(&dry) > 0.1, "{name}");
        for id in used {
            let to = setting(kind, &id);
            assert!(modulation::per_voice(&to), "{name} {id}");
            let layout = kind.layout();
            let i = layout.find(&id).context("no setting")?;
            let by = if layout.param(i).norm(p.at(i)) > 0.5 {
                -0.6
            } else {
                0.6
            };
            // Velocity is worked out by each voice, a macro by the track.
            let own = render(&moved(&plain, at_home(Kind::Velocity, &[]), &to, by)?)?;
            let knob = at_home(Kind::Macro, &[("Value", 1.)]);
            let all = render(&moved(&plain, knob, &to, by)?)?;
            let d = apart(&own, &all);
            // A voice that can be made longer goes on below what is heard, where
            // a short one ends.
            let near = if id.ends_with("decay") { 3e-3 } else { 3e-4 };
            assert!(d < near, "{name} {id}: {d}");
            let far = gap(&own, &dry) / energy(&dry);
            assert!(far > 1e-3, "{name} {id} is not heard: {far}");
        }
        // An envelope of its own on the tune of each hit.
        let mixed = [(0, key, 300, 127), (200, key, 300, 50), (500, key, 300, 90)];
        let tune = setting(
            kind,
            if kind == I::Drum {
                "hit.tune"
            } else {
                "pad01.tune"
            },
        );
        let build = |notes: Part| -> Result<Vec<f32>> {
            let s = keys(p.clone(), notes)?;
            let fall = at_home(Kind::Adsr, &[("Decay", 90.), ("Sustain", 0.)]);
            let s = moved(&s, fall, &tune, 0.3)?;
            let s = moved(&s, at_home(Kind::Velocity, &[]), &tune, -0.2)?;
            render(&s)
        };
        let whole = build(&mixed)?;
        // What is made of noise draws it anew for each note.
        let mut sum = vec![0f32; whole.len()];
        for n in mixed {
            for (y, x) in sum.iter_mut().zip(build(&[n])?) {
                *y += x;
            }
        }
        let first = 200 * 50 * 2;
        assert_eq!(whole[..first], sum[..first], "{name}");
        let far = energy(&whole) / energy(&sum);
        assert!((0.7..1.4).contains(&far), "{name}: {far}");
    }
    Ok(())
}
/// A sound that stands still moves a voice as far as a knob would. What a voice
/// does on every frame is therefore what it does on ticks, only more often.
#[test]
fn single_frames_lead_where_ticks_do() -> Result<()> {
    const STILL: f32 = 0.5;
    // The two synths that read tables move their places in them as well.
    let tables = [
        (I::Wavetable, vec![("osc1.position", 20.)]),
        (I::Parts, vec![("osc.type", 6.), ("wave.position", 20.)]),
    ];
    let tables = tables.map(|(kind, set)| {
        let p = Patch::new(kind)
            .with(&set)
            .with(&[("filter.cutoff", 8_000.)]);
        (format!("{kind:?}"), p, 45)
    });
    for (n, (name, p, key)) in players().into_iter().chain(tables).enumerate() {
        if cfg!(debug_assertions) && n % 11 != 2 {
            continue;
        }
        let kind = p.kind;
        // The other track is heard a block later, so the note comes after that.
        let s = keys(p, &[(100, key, 900, 100)])?;
        let mut targets = vec![
            (Param::Voice(Place::Tune), 0.1),
            (Param::Voice(Place::Gain), -0.4),
            (Param::Voice(Place::Pan), 0.4),
        ];
        if kind != I::Drums {
            targets.push((setting(kind, "filter.cutoff"), -0.3));
        }
        match kind {
            I::Wavetable => targets.push((setting(kind, "osc1.position"), 0.6)),
            I::Parts => targets.push((setting(kind, "wave.position"), 0.6)),
            _ => {}
        }
        for (to, by) in targets {
            assert!(rush::reach(Some(&s.tracks[0].lane), &to).is_some());
            let dry = render(&s)?;
            let fast = render(&with_sound(&s, &to, by, |_| STILL)?)?;
            let knob = at_home(Kind::Macro, &[("Value", STILL)]);
            let slow = render(&moved(&s, knob, &to, by)?)?;
            let (off, far) = (gap(&fast, &slow), gap(&dry, &slow));
            assert!(far > 0.01 * energy(&dry), "{name} {to:?} does nothing");
            if name == "Spectral" && to == Param::Voice(Place::Tune) {
                // Windows that are read faster lie elsewhere, and so do their
                // phases. The pitch is the same.
                let key = |x: &[f32]| session::analysis::pitch(&x[60_000..110_000]);
                let all = [&dry, &fast, &slow].map(|x| key(x).map_or(0., |p| p.key));
                assert!((all[1] - all[2]).abs() < 0.05, "{all:?}");
                assert!((all[1] - all[0]).abs() > 2., "{all:?}");
            } else {
                assert!(off < 0.35 * far, "{name} {to:?}: {off} of {far}");
            }
            // One that goes round between two ticks is only seen by frames.
            let wave = |i: u64| (i as f32 / 16. * std::f32::consts::TAU).sin() * 0.9;
            let quick = render(&with_sound(&s, &to, by, wave)?)?;
            assert!(quick.iter().all(|x| x.is_finite()));
            let far = gap(&quick, &dry) / energy(&dry);
            assert!(far > 1e-4, "{name} {to:?} misses frames: {far}");
        }
    }
    Ok(())
}
#[test]
fn single_frames_reach_every_voice_wherever_it_is_cut() -> Result<()> {
    let mixed = [
        (0, 50, 700, 100),
        (233, 57, 600, 80),
        (601, 62, 500, 120),
        (877, 55, 300, 70),
    ];
    let wave = |i: u64| (i as f32 * 0.21).sin() * 0.8;
    for way in Way::ALL {
        if cfg!(debug_assertions) && !matches!(way, Way::Texture | Way::Spectral) {
            continue;
        }
        let build = |notes: Part| -> Result<Vec<f32>> {
            let s = keys(sampler(way), notes)?;
            let s = with_sound(&s, &Param::Voice(Place::Tune), 0.2, wave)?;
            let to = setting(I::Sampler, "motion.position");
            let s = moved(&s, at_home(Kind::Drawn, &[("Start", 1.)]), &to, 0.2)?;
            render(&s)
        };
        let whole = build(&mixed)?;
        let mut sum = vec![0f32; whole.len()];
        for n in mixed {
            for (y, x) in sum.iter_mut().zip(build(&[n])?) {
                *y += x;
            }
        }
        // Notes cut the others into pieces of any length, which nobody hears.
        // Each is the first of its own then, so chance is not drawn here.
        let d = apart(&whole, &sum);
        assert!(d < 5e-4, "{way:?}: {d}");
    }
    Ok(())
}
#[test]
fn voice_control_reaches_the_sampler_and_the_drum_voice() -> Result<()> {
    let glides = sampler(Way::Cycle);
    let falls = alone(25).with(&[("hit.track", 100.), ("hit.decay", 3_000.)]);
    let part = [(0, 52, 500, 100), (300, 64, 700, 100)];
    for p in [glides, falls] {
        let kind = p.kind;
        let plain = keys(p.clone(), &part)?;
        for (output, id) in [(0u8, "voice.mode"), (1, "voice.glide")] {
            let mut s = plain.clone();
            let mut m = at_home(Kind::Voicing, &[]);
            m.params[output as usize] = 0.5;
            let at = modulation::all_mut(&mut s, TRACK).unwrap().add(m)?;
            assign(&mut s, TRACK, at, output, &setting(kind, id), 1.)?;
            // The same as the knob, turned as far.
            let i = kind.layout().find(id).unwrap();
            let spec = kind.layout().param(i);
            let mut knob = p.clone();
            knob.put(i, spec.plain((spec.norm(p.at(i)) + 0.5).min(1.)));
            let mut turned = keys(knob, &part)?;
            // Played live as well.
            let still = modulation::all_mut(&mut turned, TRACK)
                .unwrap()
                .add(at_home(Kind::Macro, &[]))?;
            let level = if kind == I::Sampler {
                "play.level"
            } else {
                "out.level"
            };
            assign(&mut turned, TRACK, still, 0, &setting(kind, level), 0.)?;
            let (a, b) = (render(&s)?, render(&turned)?);
            let (d, far) = (gap(&a, &b), gap(&a, &render(&plain)?));
            assert!(d * 10. < far, "{kind:?} {id}: {d} of {far}");
        }
    }
    Ok(())
}
/// Notes that play to their end last as long as the slowest speed that a
/// modulator can bring them to.
#[test]
fn a_playhead_that_is_slowed_down_is_heard_to_its_end() -> Result<()> {
    for (id, by) in [("motion.speed", -0.1), ("motion.speed", -0.2)] {
        let mut p = sampler(Way::Texture).with(&[("motion.speed", 200.)]);
        (p.zones[0].repeat, p.zones[0].once) = (None, true);
        let to = setting(I::Sampler, id);
        let s = keys(p, &[(0, 57, 100, 127)])?;
        let last = |s: &Session| -> Result<usize> {
            let x = left(&render(s)?);
            Ok(x.iter().rposition(|x| x.abs() > 1e-3).unwrap_or(0))
        };
        let short = last(&s)?;
        let long = last(&moved(&s, at_home(Kind::Velocity, &[]), &to, by)?)?;
        // Two hundred percent of eight hundred in all.
        let times = 200. / (200. + by * 800.);
        let want = (short as f32 * times).min(95_000.);
        assert!(long as f32 > want * 0.9, "{by}: {short} to {long}");
    }
    Ok(())
}
/// Every kind of modulator there is, on each way of the sampler and on drum
/// voices: the same on any number of threads and in an export, with nothing
/// taken from the heap.
#[test]
fn new_instruments_with_every_modulator_are_the_same_everywhere() -> Result<()> {
    let part = [
        (0, 48, 500, 120),
        (250, 55, 700, 60),
        (490, 64, 900, 90),
        (1000, 48, 200, 99),
    ];
    let ways = Way::ALL.map(|w| (sampler(w), "motion.position"));
    let mut all = ways.to_vec();
    let kit = instruments::factory(I::Drums)
        .swap_remove(3)
        .with(&[("kit.base", 45.)]);
    all.extend([(alone(2), "hit.tune"), (kit, "pad04.tune")]);
    for (n, (p, id)) in all.into_iter().enumerate() {
        if cfg!(debug_assertions) && n % 4 != 1 {
            continue;
        }
        let (kind, name) = (p.kind, format!("{:?} {id} {n}", p.kind));
        let mut s = later::everything_on(keys(p, &part)?, &setting(kind, id))?;
        s.globals.knob_mut(1).context("no knob")?.name = "Air".into();
        let line = pts(&[(0, 0.2, LINE), (60_000, 0.9, LINE)]);
        store(&mut s, Owner::PROJECT, &Param::Global(1), line)?;
        let live = render(&s)?;
        assert!(
            live.iter().all(|x| x.is_finite()) && energy(&live) > 0.1,
            "{name}"
        );
        assert!(
            crate::audio::graph_tests::assert_same(&s, 5, 20_000, 1)?,
            "{name}"
        );
        let dir = tempdir()?;
        let path = dir.path().join("a.wav");
        let opts = mastering::Options {
            spec: mastering::Spec {
                bits: 32,
                ..Default::default()
            },
            tail: 0,
            ..Default::default()
        };
        mastering::render(&s, &path, opts, &mastering::Progress::default())?;
        let file: Vec<f32> = WavReader::open(&path)?
            .samples::<f32>()
            .collect::<Result<_, _>>()?;
        let bits = |x: &[f32]| x.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
        assert!(
            bits(&file) == bits(&live[..file.len()]),
            "{name}: the export differs"
        );
        // Saved, and given to other programs, it comes back as it was.
        use session::{
            interchange::{self, Report},
            stretch::Progress,
        };
        let own = dir.path().join("a.tcs");
        s.save(&own, false)?;
        let (folder, file) = (dir.path().join("Folder"), dir.path().join("a.dawproject"));
        let (progress, mut report) = (Progress::default(), Report::default());
        interchange::write_folder(&s, "A song", &folder, &progress)?;
        interchange::write_dawproject(&s, "A song", &file, &progress, &mut report)?;
        for back in [
            Session::open(&own)?,
            interchange::open(&folder, &progress)?.session,
            interchange::open(&file, &progress)?.session,
        ] {
            let (a, b) = (&s.tracks[0].lane, &back.tracks[0].lane);
            assert_eq!(a.sequence, b.sequence, "{name}");
            assert_eq!(a.modulation, b.modulation, "{name}");
            assert_eq!(s.globals, back.globals, "{name}");
            assert!(
                bits(&render(&back)?) == bits(&live),
                "{name} sounds different"
            );
        }
        // Notes begin, end and are struck again. What was before the loop
        // began again is made ready with it.
        let mut g = Graph::new(&s, 0, true)?;
        let mut buf = [[0.; 2]; BLOCK];
        for round in 0..180 {
            let count = allocations(|| {
                g.block(&mut buf).unwrap();
            });
            assert!(count == 0 || round < 3, "{name}: {count} in block {round}");
        }
    }
    Ok(())
}
/// How much slower sixteen voices are with a route that moves them on every
/// frame: `cargo test --release what_single_frames_cost -- --ignored
/// --nocapture`
#[test]
#[ignore = "measures the machine"]
fn what_single_frames_cost() -> Result<()> {
    let mut all: Vec<(String, Patch)> = vec![];
    for kind in I::ALL {
        if kind == I::Sampler {
            all.extend(Way::ALL.map(|w| (format!("Sampler, {}", w.name()), sampler(w))));
            continue;
        }
        let p = instruments::factory(kind).swap_remove(0);
        all.push((kind.name().into(), p));
    }
    for m in [1, 10, 25] {
        let name = format!("Drum voice, {}", percussion::NAMES[m]);
        all.push((name, alone(m).with(&[("hit.decay", 9_000.)])));
    }
    let notes: Vec<_> = (0..16).map(|i| (0, 36 + i, 1900, 100)).collect();
    println!("times real time, on one thread of processor time");
    println!(
        "{:28} {:>7} {:>7} {:>7} {:>7} {:>7}",
        "16 voices", "still", "tick", "pitch", "cutoff", "level"
    );
    for (name, p) in all {
        let kind = p.kind;
        let mut p = p;
        p.set("voice.count", 64.);
        p.set("keys.count", 64.);
        let s = keys(p, &notes)?;
        // Played live, but moved by nothing.
        let level = Param::Voice(Place::Gain);
        let layout = kind.layout();
        let mut all = 0..layout.len();
        let whole = all.find(|i| layout.param(*i).name == "Output");
        let whole = setting(kind, &layout.id(whole.context("no level")?));
        let still = moved(&s, at_home(Kind::Macro, &[]), &whole, 0.1)?;
        let tick = moved(&s, at_home(Kind::Adsr, &[]), &level, 0.1)?;
        let wave = |i: u64| (i as f32 * 0.21).sin() * 0.5;
        let fast = |to: &Param| with_sound(&s, to, 0.1, wave);
        let mut row = vec![still, tick, fast(&Param::Voice(Place::Tune))?];
        if kind.layout().find("filter.cutoff").is_some() {
            row.push(fast(&setting(kind, "filter.cutoff"))?);
        }
        let at = row.len();
        row.push(fast(&level)?);
        let mut speeds = vec![];
        for s in &row {
            let mut best = 0f64;
            for _ in 0..12 {
                let mut g = Graph::new(s, 0, false)?;
                g.pool = crate::audio::pool::Pool::offline(1);
                let mut out = [[0.; 2]; BLOCK];
                g.block(&mut out)?;
                let (begun, mut frames) = (modulated::worked(), 0);
                while frames < RATE as usize {
                    frames += g.block(&mut out)?;
                }
                let spent = modulated::worked() - begun;
                best = best.max(frames as f64 / RATE as f64 / spent);
            }
            speeds.push(format!("{best:7.1}"));
        }
        if at == 3 {
            speeds.insert(3, format!("{:>7}", "-"));
        }
        println!("{name:28} {}", speeds.join(" "));
    }
    Ok(())
}

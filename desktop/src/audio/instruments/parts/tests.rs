// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::{
    audio::{
        instruments::{voices::still, Act, Event, Host, Kind, Lane, Patch},
        modular::{Engine, Touch as Feel},
    },
    session::{rig::Way, sequence::Expression},
};

pub(super) type Audio = Vec<[f32; 2]>;
/// Frame, key, velocity and what the note says. Velocity zero lets it go.
pub(super) type Notes = [(u64, u8, u8, Expression)];

pub(super) fn plain(kind: &[(&str, f32)]) -> Patch {
    // Nothing here is drawn by chance.
    let first = [("wave.drift", 0.), ("voice.count", 32.)];
    Patch::new(Kind::Parts).with(&first).with(kind)
}
pub(super) fn instrument(p: &Patch, notes: &Notes, frames: usize) -> Audio {
    let mut host = Host::new(Program::new(p, vec![], 7, 120).unwrap());
    let mut events: Vec<Event> = vec![];
    for (i, &(at, key, velocity, says)) in notes.iter().enumerate() {
        let on = |x: &(usize, &(u64, u8, u8, Expression))| x.1 .1 == key && x.1 .2 > 0;
        let id = match velocity {
            0 => notes[..i].iter().enumerate().rfind(on).unwrap().0,
            _ => i,
        };
        let mut curves = still();
        curves[Lane::Pitch as usize].from = says.cents as f32 / 100.;
        curves[Lane::Pitch as usize].to = says.cents as f32 / 100.;
        for (lane, x) in [
            (Lane::Pressure, says.touch as f32 / 100.),
            (Lane::Timbre, says.timbre as f32 / 100.),
            (Lane::Gain, 1. + says.pressure as f32 / 100.),
            (Lane::Pan, says.pan as f32 / 100.),
        ] {
            (curves[lane as usize].from, curves[lane as usize].to) = (x, x);
        }
        let act = match velocity {
            0 => Act::Off,
            _ => Act::On {
                key,
                velocity,
                time: at,
                curves,
                carry: Default::default(),
            },
        };
        events.push(Event {
            at,
            act,
            channel: 0,
            tag: 0,
            id: id as u64,
        });
    }
    let mut out = vec![[0.; 2]; frames];
    let mut events = events.iter().peekable();
    let mut at = 0;
    while at < frames {
        while let Some(e) = events.next_if(|e| e.at as usize <= at) {
            host.event(e);
        }
        let next = events.peek().map_or(frames, |e| e.at as usize);
        // Blocks of an odd size, as they change nothing.
        let to = next.min(at + 113).min(frames);
        host.render(&mut out[at..to], None);
        at = to;
    }
    out
}
pub(super) fn canvas(p: &Patch, notes: &Notes, frames: usize) -> Audio {
    let made = convert(p, |_| false).unwrap();
    let mut engine = Engine::new(&made.patch, 120).unwrap();
    let mut pcm = vec![0f32; frames * 2];
    const BLOCK: usize = 256;
    for (b, pcm) in pcm.chunks_mut(BLOCK * 2).enumerate() {
        let base = (b * BLOCK) as u64;
        let here = |at: u64| (base..base + BLOCK as u64).contains(&at);
        let mut events = vec![];
        for &(at, key, velocity, says) in notes.iter().filter(|n| here(n.0)) {
            if velocity > 0 {
                engine.touch(key, Feel::of(says, 1));
            }
            events.push(((at - base) as u16, key, velocity));
        }
        engine.process(pcm, &events, base);
    }
    pcm.chunks_exact(2).map(|f| [f[0], f[1]]).collect()
}
pub(super) fn peak(x: &Audio) -> f32 {
    x.iter().flatten().fold(0f32, |a, x| a.max(x.abs()))
}
/// The largest difference, in decibels below the loudest sample.
pub(super) fn apart(a: &Audio, b: &Audio) -> f32 {
    let off = a.iter().flatten().zip(b.iter().flatten());
    let off = off.fold(0f32, |m, (a, b)| m.max((a - b).abs()));
    20. * (off.max(1e-12) / peak(a)).log10()
}
pub(super) fn rms(x: &[[f32; 2]]) -> f64 {
    let sum: f64 = x.iter().flatten().map(|x| (*x as f64).powi(2)).sum();
    (sum / (x.len() * 2) as f64).sqrt()
}
/// A note that says nothing.
pub(super) fn bare() -> Expression {
    Expression::default()
}

/// A chord, a melody over its end, and a last note that rings out.
pub(super) fn song() -> Vec<(u64, u8, u8, Expression)> {
    vec![
        (0, 48, 100, bare()),
        (0, 55, 80, bare()),
        (37, 64, 127, bare()),
        (9_001, 55, 0, bare()),
        (9_001, 72, 30, bare()),
        (12_000, 48, 0, bare()),
        (12_010, 64, 0, bare()),
        (15_555, 72, 0, bare()),
        (16_001, 41, 90, bare()),
        (20_000, 41, 0, bare()),
    ]
}
/// Every type at least once with every other sort of part.
fn combinations() -> Vec<Patch> {
    let mut all = vec![];
    for i in 0..28 {
        let f = |n: usize| n as f32;
        let mut p = plain(&[
            ("osc.type", f(i % 7)),
            ("filter.type", f((i * 3 + i / 7) % 7)),
            ("filter_form.type", f(i % 4)),
            ("amp_form.type", f((i / 4 + i) % 4)),
            ("osc.tune", f(i % 5) - 2.),
            ("osc.fine", f(i % 7) * 3.),
            ("wave.width", 20. + f(i)),
            ("wave.triangle", 30.),
            ("wave.way", f(i / 2 % 6)),
            ("wave.table", f(i / 7 * 2)),
            ("wave.position", f(i * 3)),
            ("unison.voices", f(1 + i % 3 * 3)),
            ("filter.cutoff", 400. * (1. + f(i % 6))),
            ("filter.resonance", f(i * 2)),
            ("filter.drive", f(i % 9)),
            ("tone.pass", f(i % 4)),
            ("tone.slope", f(i / 7 % 2)),
            ("tone.ladder", f(i % 4)),
            ("tone.poles", f(i % 15)),
            ("tone.model", f(i % 6)),
            ("tone.clips", f(i % 3)),
            ("tone.bright", f(i)),
            ("tone.moves", f(i % 3)),
            ("filter_env.attack", f(i)),
            ("filter_env.decay", 60.),
            ("filter_form.fall", f(i * 3) - 40.),
            ("amp_form.rise", f(i * 3) - 40.),
            ("amp_form.repeat", f(i / 14)),
            ("amp_env.attack", f(i % 4)),
            ("amp_env.release", 5. + f(i) * 4.),
        ]);
        if i % 3 == 0 {
            p.set("sub.level", 40.);
            p.set("sub.shape", f(i / 3 % 3));
            p.set("sub.octave", f(i / 9 % 3));
        }
        all.push(p);
    }
    all
}

#[test]
fn it_sounds_like_the_patch_it_becomes() {
    let mut worst = f32::MIN;
    for (i, p) in combinations().iter().enumerate() {
        let a = instrument(p, &song(), 30_000);
        let b = canvas(p, &song(), 30_000);
        assert!(peak(&a) > 0.01, "{i} is silent");
        let off = apart(&a, &b);
        assert!(off < -90., "{i}: {off} dB\n{p:?}");
        worst = worst.max(off);
    }
    println!("The parts synth and its patch differ by at most {worst:.1} dB");
}
#[test]
fn glides_and_single_voices_become_a_patch_too() {
    let run = [
        (100, 50, 100, bare()),
        (3_000, 57, 60, bare()),
        (6_000, 62, 110, bare()),
        (8_000, 62, 0, bare()),
        (10_000, 57, 0, bare()),
        (12_000, 50, 0, bare()),
        (13_000, 45, 90, bare()),
        (16_000, 45, 0, bare()),
        (26_000, 69, 90, bare()),
        (28_000, 69, 0, bare()),
    ];
    for mode in 0..3 {
        for glide in [0., 90.] {
            let p = plain(&[
                ("voice.mode", mode as f32),
                ("voice.glide", glide),
                ("amp_env.release", 60.),
                ("filter.type", 1.),
            ]);
            let off = apart(&instrument(&p, &run, 34_000), &canvas(&p, &run, 34_000));
            assert!(off < -80., "mode {mode}, glide {glide}: {off} dB");
        }
    }
}
#[test]
fn what_notes_say_reaches_the_patch() {
    let says = [
        Expression {
            cents: 37,
            ..bare()
        },
        Expression { pan: -60, ..bare() },
        Expression {
            pressure: -40,
            ..bare()
        },
        Expression {
            touch: 70,
            ..bare()
        },
        Expression {
            timbre: -50,
            ..bare()
        },
    ];
    for (i, says) in says.into_iter().enumerate() {
        let p = plain(&[
            ("osc.type", 3.),
            ("touch.timbre_shape", 40.),
            ("touch.pressure_cutoff", -2.),
        ]);
        let notes = [(5, 57, 90, says), (9_000, 57, 0, says)];
        let a = instrument(&p, &notes, 20_000);
        let off = apart(&a, &canvas(&p, &notes, 20_000));
        assert!(off < -60., "{i}: {off} dB");
        let other = instrument(&p, &[(5, 57, 90, bare()), (9_000, 57, 0, bare())], 20_000);
        assert!(apart(&a, &other) > -40., "{i} does nothing");
    }
}
#[test]
fn a_tuning_between_two_cents_is_kept() {
    let p = plain(&[("osc.tune", 2.5), ("osc.fine", 0.3)]);
    let notes = [(0, 60, 100, bare())];
    let off = apart(&instrument(&p, &notes, 24_000), &canvas(&p, &notes, 24_000));
    assert!(off < -50., "{off} dB");
}
#[test]
fn what_is_drawn_by_chance_is_as_loud_in_the_patch() {
    for set in [
        &[("noise.level", 80.), ("osc.level", 0.)][..],
        &[
            ("noise.level", 50.),
            ("noise.colour", 1.),
            ("filter.type", 1.),
        ],
        &[("osc.type", 4.), ("wave.drift", 60.)],
    ] {
        let p = plain(set);
        let notes = [(0, 57, 100, bare())];
        let a = instrument(&p, &notes, 96_000);
        let b = canvas(&p, &notes, 96_000);
        let off = 20. * (rms(&a[48_000..]) / rms(&b[48_000..])).log10();
        assert!(off.abs() < 0.7, "{set:?}: {off} dB");
    }
}

#[test]
fn every_type_sounds_and_none_like_another() {
    let notes = [(0, 57, 100, bare()), (12_000, 57, 0, bare())];
    for id in [
        "osc.type",
        "filter.type",
        "filter_form.type",
        "amp_form.type",
        "more.type",
    ] {
        let layout = Kind::Parts.layout();
        let most = layout.param(layout.find(id).unwrap()).max as usize;
        let all: Vec<Audio> = (0..=most)
            .map(|n| {
                let p = plain(&[
                    (id, n as f32),
                    ("wave.position", 80.),
                    ("filter.cutoff", 900.),
                    ("filter.resonance", 40.),
                    ("filter.drive", 6.),
                    ("filter_env.decay", 150.),
                    ("filter_env.hold", 60.),
                    ("amp_env.decay", 150.),
                    ("amp_env.hold", 60.),
                    ("amp_env.release", 80.),
                ]);
                instrument(&p, &notes, 40_000)
            })
            .collect();
        for (i, a) in all.iter().enumerate() {
            assert!(peak(a) > 0.02 && peak(a) < 4., "{id} {i}: {}", peak(a));
            assert!(peak(&a[36_000..].to_vec()) < 1e-6, "{id} {i} never ends");
            for (k, b) in all[..i].iter().enumerate() {
                assert!(apart(a, b) > -30., "{id}: {i} is like {k}");
            }
        }
    }
}
#[test]
fn another_type_keeps_what_both_have() {
    let mut p = plain(&[("wave.width", 23.), ("filter.cutoff", 777.)]);
    let before = p.values().to_vec();
    for (id, n) in [
        ("osc.type", 3.),
        ("osc.type", 4.),
        ("filter.type", 5.),
        ("amp_form.type", 1.),
    ] {
        p.set(id, n);
    }
    let layout = Kind::Parts.layout();
    for (i, (a, b)) in before.iter().zip(p.values()).enumerate() {
        assert!(
            a == b || layout.id(i).ends_with(".type"),
            "{}",
            layout.id(i)
        );
    }
    // Those of a type are on the page only with it.
    assert!(shows(&p, "wave.width") && !shows(&p, "wave.warp"));
    // A voice goes on from where it was, without a jump to nothing.
    let mut host = Host::new(Program::new(&plain(&[]), vec![], 7, 120).unwrap());
    let act = Act::On {
        key: 60,
        velocity: 100,
        time: 0,
        curves: still(),
        carry: Default::default(),
    };
    host.event(&Event {
        at: 0,
        act,
        channel: 0,
        tag: 0,
        id: 1,
    });
    let mut out = vec![[0.; 2]; 4_800];
    host.render(&mut out, None);
    for (id, most) in [
        ("osc.type", 6),
        ("filter.type", 6),
        ("amp_form.type", 1),
        ("more.type", 3),
    ] {
        for n in 0..=most {
            let i = layout.find(id).unwrap();
            host.program.set(i, n as f32);
            let mut out = vec![[0.; 2]; 4_800];
            host.render(&mut out, None);
            assert!(rms(&out[2_400..]) > 0.005, "{id} {n}");
            assert!(peak(&out) < 4., "{id} {n}");
        }
    }
}
#[test]
fn every_setting_reaches_the_canvas() {
    // Those that are about how notes share voices belong to the whole patch,
    // and a type is a module of its own.
    // With a stack nothing is converted at all.
    let rest = [
        "voice.mode",
        "voice.count",
        "voice.glide",
        "voice.bend",
        "stack.voices",
    ];
    let layout = Kind::Parts.layout();
    let mut found = std::collections::HashSet::new();
    for p in combinations().into_iter().chain(further_tests::further()) {
        let made = convert(&p, |_| true).unwrap();
        for h in &made.heirs {
            let node = made.patch.node(h.node).unwrap();
            let spec = &h.kind.info().params[h.param as usize];
            let i = layout.find(&h.id).unwrap();
            assert_eq!(node.kind, h.kind);
            // The canvas has the value that the instrument had.
            let at = spec.norm(node.params[h.param as usize]);
            let was = h.norm(layout.param(i).norm(p.at(i)));
            assert!((at - was).abs() < 2e-3, "{}: {at} {was}", h.id);
            found.insert(h.id.clone());
        }
    }
    for i in 0..layout.len() {
        let id = layout.id(i);
        // The way out of a filter is a cable.
        let wired = id == "tone.pass" || id.ends_with(".type");
        assert!(
            found.contains(&id) || wired || rest.contains(&&*id),
            "{id} is lost"
        );
    }
}
#[test]
fn pictures_show_what_is_played() {
    let p = plain(&[
        ("osc.type", 0.),
        ("filter.cutoff", 1_000.),
        ("filter.resonance", 0.),
    ]);
    let wave = draw::cycle(&p);
    for (i, x) in wave.iter().enumerate() {
        let want = (std::f32::consts::TAU * i as f32 / wave.len() as f32).sin();
        assert!((x - want).abs() < 0.02, "{i}: {x} {want}");
    }
    let all = draw::response(&p);
    let at = |f: f32| all[(f / draw::HERTZ) as usize];
    assert!(
        (at(100.) - 1.).abs() < 0.05 && at(8_000.) < 0.01,
        "{}",
        at(8_000.)
    );
    let p = p.with(&[("amp_env.attack", 40.)]);
    let e = draw::outline(&p, false);
    assert!(e.levels[0] < 0.5 && e.levels.iter().any(|x| *x > 0.99));
    assert!(e.levels[1023] < 0.02 && (e.seconds - 0.54).abs() < 1e-3);
}

/// A track with this instrument and the song from above.
fn project(p: &Patch) -> crate::session::Session {
    use crate::session::{self, sequence::Note, Session};
    let mut s = Session::demo().unwrap();
    s.tracks.truncate(1);
    s.tracks[0].lane.mute = true;
    let t = session::synth(120, vec![(0, 60, 100)], session::Voice::Sine, 0).unwrap();
    let mut q = t.sequence().unwrap();
    q.notes = (0..12u32)
        .map(|i| Note {
            tick: i * 120,
            len: 90 + i % 5 * 60,
            key: 40 + (i * 7 % 31) as u8,
            velocity: 50 + (i * 23 % 70) as u8,
            ..q.notes[0]
        })
        .collect();
    q.play_with(p.clone());
    s.tracks.push(t);
    s.reinstrument(1, q, Default::default()).unwrap();
    s
}
fn mix(s: &crate::session::Session) -> Audio {
    let all = crate::audio::tests::render(s).unwrap();
    all.chunks_exact(2).map(|f| [f[0], f[1]]).collect()
}
#[test]
fn a_track_sounds_the_same_as_a_patch() {
    let p = plain(&[
        ("unison.voices", 3.),
        ("sub.level", 40.),
        ("voice.count", 16.),
    ]);
    let mut s = project(&p);
    let before = mix(&s);
    assert!(peak(&before) > 0.05);
    let told = super::unfold(&mut s, 1, Way::default()).unwrap();
    assert_eq!(told, super::Unfolded::default());
    assert!(s.tracks[1].lane.modular.active());
    let off = apart(&before, &mix(&s));
    println!("a whole track differs by {off:.1} dB");
    assert!(off < -90., "{off}");
    // Twice is once too often, and another instrument is none.
    assert!(super::unfold(&mut s, 1, Way::default()).is_err());
    let mut other = project(&Patch::new(Kind::Polysynth));
    assert!(super::unfold(&mut other, 1, Way::default()).is_err());
    assert!(super::unfold(&mut other, 9, Way::default()).is_err());
}
#[test]
fn what_moved_the_instrument_moves_the_patch() {
    use crate::{
        audio::{
            automation::{self as auto, Curve, Owner, Param, Point, Shape},
            modulation::{Home, Kind as Mover, Modulator},
        },
        session::control::{Goal, Mapping, Signal, Source},
    };
    let p = plain(&[("amp_env.sustain", 100.), ("voice.count", 16.)]);
    let mut s = project(&p);
    let at = |id: &str| Param::Patch {
        kind: Kind::Parts,
        id: id.into(),
    };
    let owner = Owner::Track(1);
    let slope = |a: f32, b: f32, shape| {
        vec![
            Point::new(0, a, shape),
            Point::new(60_000, b, Shape::Linear),
        ]
    };
    for (id, points) in [
        ("filter.cutoff", slope(0.3, 0.9, Shape::Curve(0.4))),
        ("filter_env.decay", slope(0.2, 0.6, Shape::Linear)),
        ("filter.track", slope(0.1, 1., Shape::Linear)),
        ("voice.glide", slope(0., 0., Shape::Hold)),
        // Of a type that is not chosen.
        ("wave.warp", slope(0.1, 0.2, Shape::Linear)),
    ] {
        s.tracks[1].lane.curves.push(Curve {
            param: at(id),
            label: String::new(),
            points,
        });
    }
    let all = &mut s.tracks[1].lane.modulation;
    let id = all
        .add(Modulator::new(Mover::Lfo, Home::Instrument))
        .unwrap();
    all.connect(id, 0, at("filter.resonance"), 0.4, String::new())
        .unwrap();
    all.connect(id, 0, at("touch.pressure_cutoff"), 0.1, String::new())
        .unwrap();
    s.tracks[1].lane.routing.id = 77;
    let from = Source {
        port: String::new(),
        channel: None,
        signal: Signal::Cc(20),
    };
    s.mappings
        .push(Mapping::new(from, Goal::Track(77, at("filter.track"))));
    let before = mix(&s);
    let told = super::unfold(&mut s, 1, Way::default()).unwrap();
    assert_eq!(told.left, 2, "{told:?}");
    let l = &s.tracks[1].lane;
    for c in &l.curves[..3] {
        assert!(matches!(c.param, Param::Node { .. }), "{:?}", c.param);
        assert!(auto::info(&s, owner, &c.param).is_some());
    }
    assert!(auto::valid(&l.curves) && l.curves[1].points.len() > 10);
    let m = &l.modulation.list[0];
    assert!(m.home == Home::Patch && m.routes.iter().all(|r| !r.to.played()));
    let Goal::Track(77, Param::Node { .. }) = s.mappings[0].to else {
        panic!("{:?}", s.mappings[0].to);
    };
    assert!((s.mappings[0].high - 0.75).abs() < 1e-6, "one of -2 to 2");
    // Both read what moves them at places of their own, so this is close, but
    // not to the last digit.
    let after = mix(&s);
    let off = apart(&before, &after);
    println!("moved, it differs by {off:.1} dB");
    assert!(off < -40., "{off}");
    let (a, b) = (rms(&before), rms(&after));
    assert!((a / b - 1.).abs() < 0.02, "{a} {b}");
}
/// What the other tests have as one curve lies here in several: an automation
/// clip, a curve that adds, and an automation clip for the amount of a route.
#[test]
fn what_lies_over_the_instrument_goes_along_into_the_patch() {
    use crate::audio::{
        automation::{self as auto, Layer, Owner, Param, Point, Shape},
        modulation::{Home, Kind as Mover, Modulator},
    };
    let mut s = project(&plain(&[("amp_env.sustain", 100.), ("voice.count", 16.)]));
    let at = |id: &str| Param::Patch {
        kind: Kind::Parts,
        id: id.into(),
    };
    let owner = Owner::Track(1);
    let slope = |a: f32, b: f32| {
        vec![
            Point::new(0, a, Shape::Linear),
            Point::new(60_000, b, Shape::Linear),
        ]
    };
    let cutoff = at("filter.cutoff");
    let more = cutoff.kind(Some(Layer::Add));
    auto::store(&mut s, owner, &cutoff, slope(0.4, 0.8)).unwrap();
    s.make_block(owner, &cutoff, (0, 48_000)).unwrap();
    auto::store(&mut s, owner, &more, slope(0.45, 0.6)).unwrap();
    let all = &mut s.tracks[1].lane.modulation;
    let id = all
        .add(Modulator::new(Mover::Lfo, Home::Instrument))
        .unwrap();
    let route = all
        .connect(id, 0, at("filter.resonance"), 0.4, String::new())
        .unwrap();
    let amount = Param::Route {
        modulator: id,
        route,
    };
    auto::store(&mut s, owner, &amount, slope(0.5, 0.8)).unwrap();
    s.make_block(owner, &amount, (0, 48_000)).unwrap();
    s.check_whole().unwrap();
    let before = mix(&s);
    let told = super::unfold(&mut s, 1, Way::default()).unwrap();
    assert_eq!(told, super::Unfolded::default());
    s.check_whole().unwrap();
    let curves = &s.tracks[1].lane.curves;
    let node = |l: Option<Layer>| {
        let mut all = curves.iter().map(|c| &c.param).filter(|p| p.layer() == l);
        all.find(|p| matches!(p.base(), Param::Node { .. })).cloned()
    };
    let new = node(None).expect("the curve went along");
    assert_eq!(node(Some(Layer::Add)), Some(new.kind(Some(Layer::Add))));
    assert_eq!(s.blocks(owner, &new).len(), 1);
    assert_eq!(s.blocks(owner, &cutoff).len(), 0);
    assert_eq!(s.blocks(owner, &amount).len(), 1);
    // The curve is still what its automation clip says.
    let again = s.clone();
    s.bake_all(&[owner]).unwrap();
    for p in [&new, &amount] {
        let of = |s| auto::points(s, owner, p).unwrap();
        let far = of(&s).iter().zip(&of(&again)).map(|(a, b)| (a.value - b.value).abs()).fold(0f32, f32::max);
        assert!(far < 1e-5, "{p:?}: {far}");
    }
    let after = mix(&s);
    let off = apart(&before, &after);
    println!("moved in layers, it differs by {off:.1} dB");
    assert!(off < -30., "{off}");
}
/// Event curves go along as well. An instrument moves its one note, down to the
/// end of its tail, and a patch all of its notes while the key is down. So both
/// are the same for a single key that is held, and the program says that they
/// are not in general.
#[test]
fn event_curves_go_along_and_then_move_all_notes_alike() {
    use crate::{
        audio::automation::{Param, Point, Shape},
        session::carried::{Change, Trace},
    };
    let mut s = project(&plain(&[("amp_env.sustain", 100.), ("voice.count", 16.)]));
    let at = |id: &str| Param::Patch {
        kind: Kind::Parts,
        id: id.into(),
    };
    let put = |to: Param, from| {
        let point = |at, v| Point::new(at, v, Shape::Linear);
        Change::Put(Trace {
            amount: 0.2,
            points: vec![point(0, from), point(80, 1.)],
            ..Trace::new(to, String::new())
        })
    };
    const HELD: u32 = 480;
    let q = s.tracks[1].lane.sequence.as_mut().unwrap();
    q.notes.truncate(1);
    q.notes[0].len = HELD;
    s.tidy_phrases().unwrap();
    let bare = mix(&s);
    let q = s.tracks[1].lane.sequence.as_mut().unwrap();
    let one = put(at("filter.cutoff"), 0.1).on(Default::default()).unwrap();
    // It stands still, and a patch has no such setting.
    let still = put(at("voice.glide"), 1.).on(one).unwrap();
    q.notes[0].expression.carry = still;
    s.tidy_phrases().unwrap();
    s.check_whole().unwrap();
    let before = mix(&s);
    let told = super::unfold(&mut s, 1, Way::default()).unwrap();
    assert_eq!((told.left, told.together), (1, 1), "{told:?}");
    s.check_whole().unwrap();
    let notes = s.tracks[1].sequence().unwrap().notes;
    let to = notes[0].expression.carry.traces().iter().map(|t| &t.to);
    assert_eq!(to.filter(|p| matches!(p, Param::Node { .. })).count(), 1);
    let after = mix(&s);
    let held = |a: &Audio| a[..HELD as usize * 50].to_vec();
    let (bare, before, after) = (held(&bare), held(&before), held(&after));
    let (moved, off) = (apart(&bare, &before), apart(&before, &after));
    println!("moved by an event curve ({moved:.1} dB), it differs by {off:.1} dB");
    assert!(moved > -10. && off < -30., "{moved} {off}");
}

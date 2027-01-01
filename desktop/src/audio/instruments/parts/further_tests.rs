// SPDX-License-Identifier: GPL-3.0-or-later
//! The swarm, the cross pair and the drawn wave: what they play here is what
//! the modules of those names play on the canvas.
use super::{tests::*, *};
use crate::audio::{
    curves::{Dot, Drawing, Line},
    instruments::{Kind, Patch},
    modular::{self, Cable, Engine, Node},
};

fn drawing() -> Drawing {
    let points = [
        Dot::new(0., -1., Line::Straight),
        Dot::new(0.2, 0.7, Line::Smooth),
        Dot::new(0.45, -0.2, Line::Hold),
        Dot::bent(0.6, 0.9, -0.6),
        Dot::new(1., 0.1, Line::Straight),
    ];
    Drawing::new(true, points.into())
}
/// One of each, with everything set to something else.
pub(super) fn further() -> Vec<Patch> {
    let f = |n: usize| n as f32;
    let pair = |i: usize| {
        plain(&[
            ("more.type", 2.),
            ("osc.tune", f(i) - 2.),
            ("cross.a_shape", f(i % 4)),
            ("cross.b_shape", f((i / 4 + i * 3 + 1) % 4)),
            ("cross.offset", f(i * 5) - 12.),
            ("cross.sync", f(i % 2)),
            ("cross.bend", f(i % 3) * 0.7),
            ("cross.widen", f(i % 4) * 30.),
            ("levels.a_level", 60.),
            ("levels.b_level", 20. + f(i) * 5.),
            ("levels.times", f(i % 3) * 40.),
            ("filter.type", f(i % 7)),
            ("amp_form.type", f(i % 4)),
            ("filter.cutoff", 3_000.),
        ])
    };
    let mut all: Vec<Patch> = (0..8).map(pair).collect();
    for i in 0..4 {
        let mut p = plain(&[
            ("more.type", 3.),
            ("osc.fine", f(i) * 7.),
            ("filter.type", f(i)),
            ("unison.voices", 5.),
        ]);
        p.drawn = (i > 0).then(drawing);
        all.push(p);
    }
    all.push(plain(&[
        ("more.type", 1.),
        ("more.saws", 5.),
        ("more.detune", 60.),
        ("more.spread", 30.),
        ("sub.level", 20.),
    ]));
    all
}

#[test]
fn the_cross_pair_and_the_drawn_wave_sound_like_their_patches() {
    let mut worst = f32::MIN;
    for (i, p) in further().iter().enumerate() {
        if source(p) == Module::Swarm {
            continue;
        }
        let a = instrument(p, &song(), 30_000);
        let b = canvas(p, &song(), 30_000);
        assert!(peak(&a) > 0.01, "{i} is silent");
        let off = apart(&a, &b);
        assert!(off < -90., "{i}: {off} dB\n{p:?}");
        worst = worst.max(off);
    }
    println!("They and their patches differ by at most {worst:.1} dB");
}
/// The saws of a swarm start at places drawn by chance, for each voice. With the
/// same chance the module gives the same bits, and without it as much sound.
#[test]
fn each_of_them_gives_the_bits_of_its_module() {
    const LONG: usize = 4_096;
    for rate in [44_100, 48_000, 96_000].map(|hz| Rate::try_from(hz).unwrap()) {
        for p in further() {
            let mut set = Set::default();
            set.read(&mut Reader::new(p.values(), 120., rate));
            // The module alone, with a cable to the output.
            let made = convert(&p, |_| false).unwrap().patch;
            let mut osc = made
                .nodes
                .iter()
                .find(|n| n.name == "Oscillator")
                .unwrap()
                .clone();
            osc.id = 1;
            let own = if osc.kind == Module::DrawnWave { 4 } else { 16 };
            for (to, v) in osc.params.iter_mut().zip(set.osc.values()).take(own) {
                *to = *v;
            }
            let mut alone = modular::Patch {
                enabled: true,
                nodes: vec![osc.clone(), Node::new(Module::Output)],
                ..Default::default()
            };
            alone.nodes[1].id = 2;
            alone.nodes[1].params[0] = 0.;
            alone.cables.push(Cable {
                from: 1,
                output: 0,
                to: 2,
                input: 0,
                amount: 1.,
            });
            alone.check().unwrap();
            let mut engine = Engine::wide(&alone, 120, rate, false).unwrap();
            let mut pcm = vec![0f32; LONG * 2];
            for (b, pcm) in pcm.chunks_mut(512).enumerate() {
                let on = [(0, 60, 127)];
                engine.process(pcm, if b == 0 { &on } else { &[] }, b as u64 * 256);
            }
            // The same as a part, with the chance of that module.
            let mut x: Ins = part::SILENT;
            x[4] = [[1.; FRAMES]; 2];
            if set.osc.kind == Module::Swarm {
                x[2] = x[4];
            }
            let drawn = p.drawn_wave(rate).unwrap();
            let (mut cell, mut fast) = (Cell::NEW, [part::rates(), part::rates()]);
            let mut out = vec![];
            for at in (0..LONG).step_by(FRAMES) {
                let mut y = [[0.; FRAMES]; 2];
                let state = State {
                    cell: &mut cell,
                    more: &mut [],
                    fast: &mut fast,
                    table: None,
                    drawn: &drawn,
                };
                let span = Span {
                    at: at as u64,
                    frames: FRAMES,
                    on: 0,
                    used: 1,
                    sides: if set.osc.kind == Module::Swarm { 2 } else { 1 },
                    seed: 1,
                };
                part::play(&set.osc, state, span, &x, &mut y);
                let right = if span.sides == 2 { 1 } else { 0 };
                out.extend((0..FRAMES).flat_map(|i| [y[0][i], y[right][i]]));
            }
            // The output of a patch fades its voices in and has a safety behind
            // it, so the sound is compared once both have settled.
            let loud = out.iter().fold(0f32, |a, x| a.max(x.abs()));
            assert!(loud > 0.05, "{:?} is silent", set.osc.kind);
            let same = pcm.iter().zip(&out).skip(1_024);
            let off = same.fold(0f32, |m, (a, b)| m.max((a - b).abs()));
            assert!(off <= loud * 1e-6, "{:?} at {rate:?}: {off}", set.osc.kind);
        }
    }
    let p = further().pop().unwrap();
    let notes = [(0, 45, 100, bare())];
    let loud =
        [instrument(&p, &notes, 96_000), canvas(&p, &notes, 96_000)].map(|y| rms(&y[9_600..]));
    let off = 20. * (loud[0] / loud[1]).log10();
    assert!(off.abs() < 0.7, "{off} dB");
}
#[test]
fn only_what_is_used_is_written_and_old_ones_are_as_they_were() {
    let p = Patch::new(Kind::Parts);
    let text = serde_json::to_string(&p).unwrap();
    assert_eq!(text, r#"{"kind":"Parts"}"#);
    let mut p = p.with(&[("more.type", 3.)]);
    p.drawn = Some(drawing());
    let text = serde_json::to_string(&p).unwrap();
    assert_eq!(serde_json::from_str::<Patch>(&text).unwrap(), p);
    // No other instrument draws, and points have to lie where points can.
    assert!(serde_json::from_str::<Patch>(&text.replace("\"Parts\"", "\"Organ\"")).is_err());
    let bad = |from: &str, to: &str| {
        let broken = text.replacen(from, to, 1);
        assert_ne!(broken, text, "{from}");
        assert!(serde_json::from_str::<Patch>(&broken).is_err(), "{to}");
    };
    bad("\"both\"", "\"moth\"");
    bad("-1.0", "-7.0");
}
#[test]
fn the_page_shows_what_the_chosen_one_has() {
    let layout = Kind::Parts.layout();
    let shown = |n: f32| -> Vec<String> {
        let p = plain(&[("more.type", n)]);
        let all = (0..layout.len()).map(|i| layout.id(i));
        all.filter(|id| shows(&p, id)).collect()
    };
    let has = |n: f32, id: &str| shown(n).iter().any(|i| i == id);
    for (n, mine) in [(0., "osc.type"), (1., "more.saws"), (2., "cross.bend")] {
        for other in 0..4 {
            assert_eq!(has(other as f32, mine), other as f32 == n, "{mine} {other}");
        }
    }
    assert!(has(0., "unison.voices") && !has(1., "unison.voices") && !has(3., "unison.voices"));
    for id in ["osc.tune", "osc.level", "more.type", "sub.level"] {
        assert!((0..4).all(|n| has(n as f32, id)), "{id}");
    }
    for n in 1..4 {
        let p = plain(&[("more.type", n as f32)]);
        let wave = draw::cycle(&p);
        let loud = wave.iter().fold(0f32, |a, x| a.max(x.abs()));
        assert!(loud > 0.1, "{n} has no picture");
    }
}

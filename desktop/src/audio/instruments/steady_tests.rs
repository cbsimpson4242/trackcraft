// SPDX-License-Identifier: GPL-3.0-or-later
//! What the sampler gave before it learned more, for each way to play: new
//! settings that nobody has touched must not change any of it.
use super::{voices::still, *};
use crate::audio::exact::Exact;

const FRAMES: usize = 24_000;
/// Mean level of each stretch of a render, left and right.
type Levels = [[f32; 2]; 6];

fn event(at: u64, id: u64, act: Act) -> Event {
    Event {
        at,
        act,
        channel: 0,
        tag: 0,
        id,
    }
}
fn notes() -> Vec<Event> {
    let on = |at, id, key, velocity| {
        let act = Act::On {
            key,
            velocity,
            time: at,
            curves: still(),
            carry: Default::default(),
        };
        event(at, id, act)
    };
    vec![
        on(0, 1, 60, 100),
        on(1_003, 2, 67, 60),
        on(5_000, 3, 48, 127),
        event(9_000, 1, Act::Off),
        event(12_001, 2, Act::Off),
        on(12_001, 4, 79, 90),
        event(16_000, 3, Act::Off),
        event(20_000, 4, Act::Off),
    ]
}
/// A tone with a few partials that swells and has some noise in it.
fn recording(frames: usize) -> Vec<f32> {
    let mut noise = dsp::Noise::new(11);
    let mut out = vec![];
    for i in 0..frames {
        let t = i as f64 / RATE as f64;
        let turn = |n: f64| (std::f64::consts::TAU * 261.6256 * n * t).xsin() as f32;
        let swell = 0.6 + 0.4 * (t * 7.).xcos() as f32;
        let hiss = noise.white() * 0.03;
        let body = turn(1.) * 0.3 + turn(2.) * 0.2 + turn(5.) * 0.08;
        out.extend([body * swell + hiss, body * (1.2 - swell) - hiss]);
    }
    out
}
fn cases() -> Vec<(String, Patch)> {
    let base = |way: Way| Zone {
        way,
        marks: vec![4_000, 9_500, 15_000],
        ..Zone::new("tone".into(), 0, 30_000, 60)
    };
    let mut out = vec![];
    for way in Way::ALL {
        let looped = Zone {
            repeat: Some((8_000, 20_000)),
            fade: 1_000,
            ..base(way)
        };
        let back = Zone {
            turned: true,
            bounce: true,
            leave: true,
            fade: 0,
            cents: 35,
            ..looped.clone()
        };
        let split = [
            Zone {
                high: 66,
                fades: [0, 8, 0, 0],
                pan: -0.4,
                own: Some(Own {
                    release: 300.,
                    cutoff: Some(4_000.),
                    ..Own::default()
                }),
                ..base(way)
            },
            Zone {
                low: 58,
                fades: [8, 0, 0, 0],
                gain: -6.,
                once: true,
                ..base(way)
            },
            Zone {
                late: true,
                turn: 2,
                ..base(way)
            },
        ];
        let moved: &[(&str, f32)] = match way {
            Way::Repitch => &[("lfo1_to.pitch", 2.), ("pitch_env.depth", 7.)],
            Way::Cycle => &[("cycle.formant", 5.), ("motion.speed", 60.)],
            Way::Texture => &[("grains.window", 2.), ("spray.pitch", 3.)],
            Way::Fragments => &[("fragments.every", 6.), ("fragments.tail", 2.)],
            Way::Spectral => &[("spectral.formant", -5.), ("motion.speed", 40.)],
            // It came after these were written down.
            Way::Stretched => continue,
        };
        let usual = Patch::new(Kind::Sampler);
        for (name, zones, set) in [
            ("as it is", vec![base(way)], &[][..]),
            ("looped", vec![looped], &[("filter.cutoff", 3_000.)]),
            ("backwards", vec![back], &[("cycle.between", 0.)]),
            ("split", split.to_vec(), &[("more.layers", 6.)]),
            ("moved", vec![base(way)], moved),
        ] {
            let mut p = usual.clone().with(set);
            p.zones = zones;
            out.push((format!("{} {name}", way.name()), p));
        }
    }
    out
}
fn render(p: &Patch) -> Vec<[f32; 2]> {
    let wave = Wave::Memory(recording(30_000).into());
    let p = Program::new(p, vec![wave], 7, 120).unwrap();
    let score = Score::new(&p, &notes(), FRAMES as u64);
    let mut out = vec![];
    let write = |x: &[[f32; 2]]| {
        out.extend_from_slice(x);
        Ok(())
    };
    score.render(&p, (0, FRAMES as u64), write).unwrap();
    out
}
fn levels(x: &[[f32; 2]]) -> Levels {
    std::array::from_fn(|k| {
        let part = &x[k * FRAMES / 6..(k + 1) * FRAMES / 6];
        [0, 1].map(|c| {
            let sum: f64 = part.iter().map(|y| y[c].abs() as f64).sum();
            (sum / part.len() as f64) as f32
        })
    })
}

#[test]
fn every_way_sounds_as_it_did_before_it_had_more_settings() {
    let all = cases();
    assert_eq!(all.len(), BEFORE.len());
    for ((name, p), before) in all.iter().zip(BEFORE) {
        let x = render(p);
        for (a, b) in levels(&x).iter().flatten().zip(before.iter().flatten()) {
            assert!(a.to_bits() == b.to_bits(), "{name}: {a} was {b}");
        }
    }
}
/// Prints the levels, and a number that any other bit would change.
#[test]
#[ignore = "only for writing the list below"]
fn write_down_how_every_way_sounds() {
    for (name, p) in cases() {
        let x = render(&p);
        let bits = x.iter().flatten().fold(0xCBF2_9CE4_8422_2325u64, |h, x| {
            (h ^ x.to_bits() as u64).wrapping_mul(0x100_0000_01B3)
        });
        println!("// {name}: {bits:016x}");
        println!("{:?},", levels(&x));
    }
}
#[rustfmt::skip]
const BEFORE: &[Levels] = &[
    // Repitch as it is
    [[0.20370625, 0.048150733], [0.24593402, 0.08597382], [0.21921211, 0.11118294], [0.23604432, 0.09246945], [0.07190888, 0.14818244], [0.011365688, 0.034646664]],
    // Repitch looped
    [[0.2037098, 0.046604313], [0.24519663, 0.084094934], [0.21871383, 0.109964386], [0.23493108, 0.09075261], [0.094840035, 0.11405104], [0.017609283, 0.03180579]],
    // Repitch backwards
    [[0.075624235, 0.17163593], [0.087193444, 0.23888512], [0.08620025, 0.23148412], [0.07657712, 0.25201386], [0.08914753, 0.12760998], [0.033185784, 0.018836167]],
    // Repitch split
    [[0.20683561, 0.03446216], [0.25137883, 0.059414867], [0.32054847, 0.10635978], [0.33343887, 0.14073476], [0.38768643, 0.21112001], [0.28152564, 0.22284926]],
    // Repitch moved
    [[0.19857484, 0.050235227], [0.25161257, 0.09905047], [0.22377492, 0.12582198], [0.22952697, 0.11214736], [0.07187315, 0.15896116], [0.011339751, 0.027759312]],
    // Cycle as it is
    [[0.20377432, 0.046911303], [0.2455311, 0.08033104], [0.20774893, 0.09791857], [0.20843522, 0.11882216], [0.14132464, 0.07587915], [0.03057872, 0.022344345]],
    // Cycle looped
    [[0.20392741, 0.046255197], [0.24496795, 0.079424486], [0.20790829, 0.09720042], [0.20611972, 0.11811688], [0.13548592, 0.07410811], [0.028850073, 0.020987399]],
    // Cycle backwards
    [[0.07853914, 0.17073959], [0.09761744, 0.28682375], [0.07200735, 0.2925897], [0.073312886, 0.25112703], [0.04220724, 0.17557807], [0.009143299, 0.04387823]],
    // Cycle split
    [[0.20650753, 0.034340523], [0.24917696, 0.05801024], [0.30753526, 0.10416166], [0.31040207, 0.14130422], [0.36884356, 0.20122853], [0.2602207, 0.22938377]],
    // Cycle moved
    [[0.14970395, 0.03232511], [0.2010024, 0.049719043], [0.19499214, 0.05916372], [0.20144574, 0.06482778], [0.1254187, 0.04043302], [0.029050788, 0.010957534]],
    // Texture as it is
    [[0.15595217, 0.037341934], [0.23981228, 0.0766451], [0.19993442, 0.09009266], [0.15873706, 0.08505065], [0.10855375, 0.09290022], [0.016342001, 0.022254733]],
    // Texture looped
    [[0.15545782, 0.036286], [0.23907183, 0.07598002], [0.1996603, 0.08920133], [0.15698387, 0.083716296], [0.10609234, 0.090438955], [0.015967246, 0.021673515]],
    // Texture backwards
    [[0.05427008, 0.12956011], [0.0631217, 0.17562462], [0.05191515, 0.17984809], [0.048185423, 0.20197771], [0.028977696, 0.12847404], [0.010568618, 0.0276755]],
    // Texture split
    [[0.14782873, 0.024466215], [0.25063258, 0.055172686], [0.2522871, 0.07723374], [0.2015505, 0.08248993], [0.19868545, 0.11853567], [0.20401423, 0.15223825]],
    // Texture moved
    [[0.11869034, 0.024752548], [0.15717553, 0.046582926], [0.12749165, 0.059093174], [0.13591585, 0.06794353], [0.084090985, 0.05365624], [0.014293966, 0.013769886]],
    // Fragments as it is
    [[0.19650127, 0.046261474], [0.25294697, 0.082506485], [0.21038966, 0.087158136], [0.18395488, 0.100384325], [0.06657474, 0.04490485], [0.005300673, 0.006324634]],
    // Fragments looped
    [[0.19639327, 0.04455828], [0.2522736, 0.08052632], [0.21444143, 0.09036729], [0.17268392, 0.10606875], [0.06470174, 0.044335954], [0.0104515385, 0.009283731]],
    // Fragments backwards
    [[0.075624235, 0.17163593], [0.087193444, 0.23888512], [0.0806874, 0.22772701], [0.07413403, 0.2562794], [0.017309083, 0.064798824], [0.001614006, 0.005584893]],
    // Fragments split
    [[0.20444342, 0.033728287], [0.25575626, 0.058698982], [0.24371785, 0.08960502], [0.22549315, 0.10915188], [0.33471587, 0.17817765], [0.21047564, 0.18086258]],
    // Fragments moved
    [[0.20558394, 0.047820576], [0.2535797, 0.08128376], [0.24398096, 0.11098459], [0.21336876, 0.10753394], [0.1417729, 0.07855218], [0.03025579, 0.02230418]],
    // Spectral as it is
    [[0.20643063, 0.047266755], [0.26873654, 0.085207015], [0.2214315, 0.10189472], [0.16330242, 0.12215913], [0.0643763, 0.05220797], [0.010545874, 0.0074708853]],
    // Spectral looped
    [[0.20633516, 0.04591898], [0.26818144, 0.08378684], [0.22151034, 0.10116489], [0.16286422, 0.12170412], [0.06394349, 0.05177302], [0.010339198, 0.007284561]],
    // Spectral backwards
    [[0.08521591, 0.18777505], [0.09880866, 0.26522157], [0.07986081, 0.28369355], [0.065141745, 0.27232185], [0.02610666, 0.09778261], [0.0035091578, 0.016228057]],
    // Spectral split
    [[0.20762537, 0.03410971], [0.25924546, 0.059514366], [0.25991458, 0.09575564], [0.2597984, 0.12814698], [0.32340324, 0.17996487], [0.21781933, 0.19925813]],
    // Spectral moved
    [[0.1952631, 0.04091063], [0.30386287, 0.06841207], [0.23140323, 0.059235204], [0.1740136, 0.05361763], [0.05353553, 0.01880362], [0.0042808563, 0.0015008362]],
];

// SPDX-License-Identifier: GPL-3.0-or-later
//! Every mode makes what it made before its work was cut into steps, to the
//! bit. The marks are of the samples themselves, found with the last version
//! that rendered whole parts at once.
use super::*;
use crate::audio::exact::Exact;
use crate::{
    audio::automation::Shape,
    session::{elastic::Edit, onsets::analyze},
};

pub(super) const FRAMES: u64 = 300_000;
/// A sung line with hits, a chord under it and a pause: something for every
/// mode to find.
pub(super) fn sound(i: u64) -> [f32; 2] {
    let t = i as f64 / 48_000.;
    let hit = [
        9_000, 31_000, 44_500, 70_250, 96_000, 99_000, 180_000, 240_500,
    ];
    let last = hit.iter().rev().find(|h| **h <= i);
    let click = last.map_or(0., |h| {
        let t = (i - h) as f64;
        0.5 * (-t / 400.).xexp() * (t * 0.31).xsin()
    });
    let mut x = i.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    x = (x ^ x >> 31).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let noise = (x >> 40) as f64 / (1 << 23) as f64 - 1.;
    let breath = if (120_000..135_000).contains(&i) {
        0.1
    } else {
        0.002
    };
    let f = TAU * (150. * t + 1.2 * (t * 5.).xsin());
    let sung: f64 = (1..9)
        .map(|k| (f * k as f64).xsin() / (k as f64 + 1.))
        .sum();
    let sung = if (135_000..150_000).contains(&i) {
        0.
    } else {
        sung * 0.16
    };
    let chord: f64 = [220., 277.2, 329.6]
        .iter()
        .map(|h| (TAU * h * t).xsin() * 0.06)
        .sum();
    let (a, b) = (
        click + noise * breath + sung + chord,
        click * 0.7 + noise * breath + sung - chord,
    );
    [a as f32, b as f32]
}
pub(super) fn source() -> Result<Session> {
    let mut s = Session::default();
    s.tracks.push(create("Signal".into(), |w| {
        for i in 0..FRAMES {
            for x in sound(i) {
                w.write_sample(x)?;
            }
        }
        Ok(())
    })?);
    Ok(s)
}
/// A number for samples in which every bit counts.
pub(super) fn mark(x: &[f32]) -> u64 {
    x.iter().fold(0xcbf2_9ce4_8422_2325, |h, v| {
        (h ^ v.to_bits() as u64).wrapping_mul(0x0000_0100_0000_01b3)
    })
}
fn line(all: &[(u64, f32)]) -> Vec<Point> {
    all.iter()
        .map(|p| Point::new(p.0, p.1, Shape::Linear))
        .collect()
}
/// What is done to the clip, in every mode.
pub(super) fn cases() -> Vec<Vec<Edit>> {
    let knobs = |all: &[Knob]| all.iter().map(|k| Edit::Knob(*k)).collect::<Vec<_>>();
    let mut out = vec![
        vec![Edit::Length(420_000)],
        vec![Edit::Length(201_111)],
        vec![
            Edit::Length(600_000),
            Edit::Pitch(-700),
            Edit::Tail(Tail::Loop),
        ],
        vec![
            Edit::Length(330_000),
            Edit::Pitch(1_900),
            Edit::Tail(Tail::PingPong),
        ],
        vec![
            Edit::Length(FRAMES),
            Edit::Pitch(300),
            Edit::Formants(true),
            Edit::Formant(-400),
        ],
        vec![
            Edit::Add(50_000),
            Edit::Move(0, 61_000),
            Edit::Add(200_000),
            Edit::Move(1, 190_000),
            Edit::Bend(vec![(20_000, 0), (90_000, 250), (260_000, -300)]),
        ],
        vec![
            Edit::Length(350_000),
            Edit::Glide(line(&[(0, 0.5), (120_000, 0.6), (200_000, 0.45)])),
            Edit::Throat(line(&[(0, 0.5), (150_000, 0.7), (250_000, 0.5)])),
        ],
        vec![Edit::Length(400_000), Edit::Reverse, Edit::Pitch(-150)],
    ];
    let more = [
        knobs(&[Knob::After(After::Hold), Knob::Keep(60), Knob::Length(90)]),
        knobs(&[
            Knob::After(After::Loop),
            Knob::Keep(100),
            Knob::Note(Some(45)),
            Knob::Blend(80),
        ]),
        knobs(&[
            Knob::After(After::PingPong),
            Knob::Keep(35),
            Knob::Follow(true),
            Knob::Length(1_500),
        ]),
    ];
    for (i, mut knobs) in more.into_iter().enumerate() {
        knobs.extend([
            Edit::Length(390_000 + i as u64),
            Edit::Pitch(i as i32 * 170),
        ]);
        knobs.extend([Edit::Fade(30), Edit::Sense(70)]);
        out.push(knobs);
    }
    out
}
/// What a mode makes of a part of the signal at another rate.
pub(super) fn recipe(s: &Session, mode: Mode, rate: Rate, cents: i32) -> Result<Score> {
    let media = &s.tracks[0].media;
    let region = (1_000, 250_000);
    let mut r = Recipe {
        rate,
        region,
        mirror: None,
        style: Style {
            mode,
            ..Style::default()
        },
        cents,
        bend: vec![],
        formant: 0,
        glide: vec![],
        throat: vec![],
        curves: vec![],
        cells: vec![],
        voice: None,
    };
    let none = Progress::default();
    if mode == Mode::Voice {
        r.voice = Some(tracker::listen(media, region, &none)?);
    }
    let heard = analyze(media, region, &none)?;
    let anchors = [(1_000, 0), (120_000, 150_000), (250_000, 260_000)];
    let parts = r.settle(&anchors, &[], |sense| heard.strong(sense));
    Ok(Score::new(r, parts, &anchors))
}
fn marks() -> Result<Vec<(Mode, Vec<u64>)>> {
    let source = source()?;
    let mut out = vec![];
    for mode in Mode::ALL {
        let mut own = vec![];
        for edits in cases() {
            let mut s = source.clone();
            s.elastic(0, 0, Edit::Mode(mode))?;
            for e in edits {
                // A mode refuses what it has no use for.
                let before = s.clone();
                if s.elastic(0, 0, e).is_err() {
                    s = before;
                }
            }
            let c = &s.tracks[0].lane.clips[0];
            own.push(mark(&s.tracks[0].media.samples(c.offset, c.len)?));
        }
        for hz in [44_100, 96_000] {
            if mode == Mode::Grain {
                continue;
            }
            let rate = Rate::try_from(hz).map_err(anyhow::Error::msg)?;
            let score = recipe(&source, mode, rate, 250)?;
            let feed = Feed::new(&source.tracks[0].media, score.recipe.region, None)?;
            let mut all = vec![];
            let mut renderer = Renderer::new(feed, &score);
            for i in 0..score.parts.len() {
                renderer.render(&score, i, &Progress::default(), |x| {
                    all.extend_from_slice(x);
                    Ok(())
                })?;
            }
            own.push(mark(&all));
        }
        out.push((mode, own));
    }
    Ok(out)
}

#[test]
fn every_mode_makes_the_bits_it_always_made() -> Result<()> {
    if cfg!(debug_assertions) {
        return Ok(());
    }
    let found = marks()?;
    if std::env::var_os("AGAIN").is_some() {
        for (mode, all) in &found {
            println!("    (Mode::{mode:?}, &{all:#x?}),");
        }
        return Ok(());
    }
    for ((mode, got), (also, want)) in found.iter().zip(KEPT) {
        assert_eq!(mode, also);
        for (i, (a, b)) in got.iter().zip(*want).enumerate() {
            assert_eq!(a, b, "{mode:?}, case {i}");
        }
        assert_eq!(got.len(), want.len());
    }
    assert_eq!(found.len(), KEPT.len());
    Ok(())
}
#[rustfmt::skip]
const KEPT: &[(Mode, &[u64])] = &[
    (Mode::Stretch, &[
        0xc979b747636f8a78, 0x0c83016872880eaa, 0x4d85914168878a79, 0x756af3ae3307244b,
        0x1769303d1230f745, 0xe4dedda5673cea3c, 0x72dc74b7469f7984, 0x96db49e0feb00d32,
        0x841309dbb177767a, 0x6b33973bed23c0e0, 0x6788c9f3ee0f916a, 0x1a94eb360f4c6fe1,
        0x96ed900818257104,
    ]),
    (Mode::Raw, &[
        0xe168be931d5d9792, 0x8e72d40069178c69, 0x761f4b62042efdd8, 0x2aaffaf7934eacce,
        0x159c0354bd97ca0f, 0x3c694ead9618cd1b, 0xb358c355c3aa30cf, 0xe96c2528f42de5ab,
        0x1fae9d1c2e553725, 0x91fcb0c189b87f76, 0x378fe40fe480972f, 0xa68ea9868eae6f01,
        0xa68ea9868eae6f01,
    ]),
    (Mode::Slice, &[
        0xc5748db728ce663b, 0x9cf3d07f374b7696, 0xe96c16d74c866c65, 0xaa07cf45dd088e6d,
        0x4bcce584f6a96133, 0xbe7bdaef6e78123d, 0x4b58d60d06f56520, 0xdd1440d6ce7d7e41,
        0x16b0a28e4ecc9465, 0x72acd7298d51133b, 0x84111d24d55daf44, 0x98bb2ebb0fe8bec2,
        0xcb895e21fdf95115,
    ]),
    (Mode::Grain, &[
        0xf957729649f046d5, 0x818ffb039dd5ee4d, 0x0f92312f9be6c830, 0x27066bf984ede39f,
        0xb714298ba6374047, 0x17ed346d4dd27bd6, 0x403bcf573356015a, 0x5e45a4d269cd9dc7,
        0x6258a0d7fe3bac92, 0xf464136d04c49d6b, 0x5358409ac709634c,
    ]),
    (Mode::Mix, &[
        0xcc11f19b993129f8, 0x07e0c7f44edda82b, 0x3928eb6a8b1795be, 0xfc0b6b7814418120,
        0x10c15f07d326304f, 0x5175ca764fb360e2, 0xdd3db5bc0c2a6965, 0x6a531ca482cd6624,
        0x3a04943a552a7c41, 0x82684fa443e99d08, 0xb1c1fc111a837379, 0x0f898095ed84e121,
        0xbda1a20460c52387,
    ]),
    (Mode::Voice, &[
        0x89bd6db6f898d669, 0xbe20a0a4b6522b5a, 0xfc67663aa652c43a, 0xacdf99eec495e2f2,
        0x77a213f200ec4e07, 0xb7783e5c391e1ce2, 0x65bc47c8df806807, 0xb5f8b70d55a84fcd,
        0x046ad6bdf3c55f61, 0x525c1dba91f8fb13, 0xe448fe414077b4fa, 0xeb03deba95fa9d42,
        0xa4862e18eb3c1505,
    ]),
    (Mode::Light, &[
        0x39a4e6692e0db08d, 0x32f1012f14a6d98f, 0x5f01e988e238af2a, 0xb2882a42e09ebbbd,
        0x6de8f8817d15ec12, 0x29b55613a23badb7, 0xfb70453a27049a94, 0x6b928e0a97231860,
        0x5049fb70fce56ab6, 0x78596b7729989f1a, 0xeae7304f7deafec5, 0x6fb8cbd2d11525f2,
        0x99f581732ae79e0e,
    ]),
    (Mode::Cycle, &[
        0xccdb7726a731eb57, 0xd79c0c26d0f4eb20, 0x62cf84f002b2ff35, 0xe00774115667090a,
        0xc5c96a8e3728d9c1, 0xcac70b7882d91f59, 0x6d9a7e93ba14c479, 0x888753a75e84cfc3,
        0x27c4726f42f70ac2, 0xb13fe38a65518e94, 0x4be9bd791aae5225, 0xa2d176151b9ee5dc,
        0x67f01f22a1d60b71,
    ]),
    (Mode::Hits, &[
        0x5034d99828ce663b, 0x9cf3d07f374b7696, 0xd9fe3c022858f541, 0x2017aa481e3587e9,
        0xf9ce5dda76a96133, 0x802219e66e78123d, 0x1f84cc8c06f56520, 0x2c06cfffce7d7e41,
        0xb3598cc0005e2418, 0x0f98c2ff33b2cceb, 0x47369841b23c7c99, 0x03acbebc793037cd,
        0x5390aeb400eae1c0,
    ]),
];

/// The transform goes through two stages at once. This is the same one stage
/// after the other, as plainly as it can be written.
#[test]
fn the_transform_gives_the_bits_of_a_plain_one() {
    use crate::audio::exact::Exact;
    let mut x = 0x9E37_79B9_7F4A_7C15u64;
    let mut dice = || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        match x % 11 {
            0 => 0.,
            1 => -0.,
            _ => ((x >> 40) as f32 / (1 << 23) as f32 - 1.) * 2f32.powi((x % 40) as i32 - 30),
        }
    };
    for bits in 2..15 {
        let n = 1usize << bits;
        let mut re: Vec<f32> = (0..n).map(|_| dice()).collect();
        let mut im: Vec<f32> = (0..n).map(|_| dice()).collect();
        let (mut a, mut b) = (re.clone(), im.clone());
        Fft::new(n).run(&mut a, &mut b);
        for i in 0..n {
            let j = (i as u32).reverse_bits() as usize >> (32 - bits);
            if i < j {
                re.swap(i, j);
                im.swap(i, j);
            }
        }
        let mut half = 1;
        while half < n {
            for i in (0..n).filter(|i| i & half == 0) {
                let angle = -std::f64::consts::PI * (i % half) as f64 / half as f64;
                let (c, s) = (angle.xcos() as f32, angle.xsin() as f32);
                let j = i + half;
                let (r, k) = (re[j] * c - im[j] * s, re[j] * s + im[j] * c);
                (re[j], im[j]) = (re[i] - r, im[i] - k);
                (re[i], im[i]) = (re[i] + r, im[i] + k);
            }
            half *= 2;
        }
        let same = |x: &[f32], y: &[f32]| x.iter().zip(y).all(|(x, y)| x.to_bits() == y.to_bits());
        assert!(same(&a, &re) && same(&b, &im), "{n} numbers");
    }
}

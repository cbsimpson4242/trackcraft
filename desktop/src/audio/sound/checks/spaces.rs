// SPDX-License-Identifier: GPL-3.0-or-later
//! The further spaces of the convolution reverb, against what their sizes and
//! the speed of sound say by hand.
use super::{
    super::{
        impulse::{self, Impulse, FILE, SPACE, SPACES},
        picture,
    },
    space::{decay, halls},
    *,
};

fn space(name: &str) -> f32 {
    SPACES.iter().position(|s| *s == name).unwrap() as f32
}
fn shape(name: &str) -> Vec<f32> {
    impulse::shape(&halls(&[("Space", space(name))]))
}
/// Every further space, for the comparison of machines.
pub(in crate::audio) fn all() -> impl Iterator<Item = crate::audio::same_tests::Later> {
    SPACES.iter().map(|s| {
        let play = move || shape(s);
        (format!("space {s}"), Box::new(play) as _)
    })
}
fn side(h: &[f32], ch: usize) -> Vec<f32> {
    h.iter().skip(ch).step_by(2).copied().collect()
}

#[test]
fn further_spaces_are_each_their_own() {
    // How long each may take to fall by 60 dB at 1 kHz.
    let times = [
        ("Glass box", 0.3..0.8),
        ("Cellar", 0.15..0.7),
        ("Stairwell", 1.2..2.4),
        ("Tunnel", 0.8..2.4),
        ("Cistern", 6.5..9.),
        // Trunks that far away are heard for 2 * 170 / 343 = 1 s.
        ("Forest", 1.0..2.2),
        // Each round of 0.898 s leaves 0.74 * 0.74 of it, or 5.2 dB less, and
        // the way takes another 3.8 dB of the first ones: 60 dB in 6 s or so.
        ("Canyon", 4.5..7.),
        ("Cut hall", 0.2..3.),
    ];
    // The last one keeps the level that it had in older projects, where
    // `older_tests` compares it.
    assert_eq!(times.len() + 2, SPACES.len());
    let mut all: Vec<Vec<f32>> = vec![];
    for (name, want) in times {
        let from = std::time::Instant::now();
        let h = shape(name);
        let took = from.elapsed().as_secs_f64();
        let left = side(&h, 0);
        let time = decay(&left, 1000.);
        let constant = db(left.iter().map(|v| *v as f64).sum::<f64>().abs());
        measure!(
            "space {name}: {:.2} s long, decays in {time:.2} s, gain at DC {constant:.1} dB, made in {took:.2} s",
            left.len() as f64 / 48_000.
        );
        assert!(h.iter().all(|v| v.is_finite()), "{name}");
        assert!(want.contains(&time), "{name} {time}");
        assert!(constant < -20., "{name} {constant}");
        // Unit energy, so noise keeps its level.
        let energy = rms(&h).powi(2) * h.len() as f64 / 2.;
        assert!((energy - 1.).abs() < 1e-3, "{name} {energy}");
        assert!(h.chunks(2).any(|f| (f[0] - f[1]).abs() > 1e-3), "{name}");
        // Made anew it is the same to the last bit, and no two are alike.
        assert_eq!(shape(name), h, "{name}");
        assert!(all.iter().all(|other| *other != h), "{name}");
        // The other place in it differs, and is in no other way than this.
        let four = [("Space", space(name)), ("Paths", 2.)];
        let (own, cross) = impulse::shapes(&halls(&four));
        let cross = cross.unwrap();
        assert!(own.len() == cross.len() && own != cross, "{name}");
        // The end is not cut off, but for the one that is meant to be.
        let last = &h[h.len() - 960..];
        let floor = if name == "Cut hall" { 0.2 } else { 0.05 };
        assert!(peak(last) < floor * peak(&h), "{name}");
        all.push(h);
    }
}

#[test]
fn walls_answer_when_sound_gets_back_from_them() {
    // In the glass box the source is 1.9164 m from the left ear. By way of the
    // ceiling it is 2.6967 m, so 0.7803 / 343 * 48000 = 109.2 frames later; by
    // the near wall 2.8832 m, 135.3 frames later; by the floor 3.4745 m, 218.1
    // frames later.
    let left = side(&shape("Glass box"), 0);
    let loud = |from: usize, to: usize| peak(&left[from..to]);
    for at in [109usize, 135, 218] {
        let here = loud(at - 2, at + 6);
        assert!(here > 2. * loud(at - 14, at - 6), "{at} {here}");
        assert!(here > 0.2 * loud(0, 8), "{at} {here}");
    }
    // The first one has nothing after it until the ceiling answers.
    assert!(loud(40, 105) < 0.1 * loud(0, 8));

    // The walls of the canyon are 58 and 96 m away. What comes from the far one
    // is 2 * 38 / 343 = 0.2216 s behind the near one, what was at both
    // 2 * 96 / 343 = 0.5598 s, and the next round 2 * 154 / 343 = 0.8980 s.
    let h = shape("Canyon");
    let level = |s: f64, ch: usize| {
        let at = (s * 48_000.) as usize;
        rms(&side(&h, ch)[at..at + 960])
    };
    for at in [0.2216, 0.5598, 0.8980] {
        let (before, here) = (level(at - 0.021, 0), level(at + 0.002, 0));
        assert!(here > 2. * before, "{at}: {before} {here}");
    }
    // The near one stands on the right, the far one on the left.
    assert!(level(0.002, 1) > 1.8 * level(0.002, 0));
    assert!(level(0.2236, 0) > 1.8 * level(0.2236, 1));
}

#[test]
fn a_cut_hall_stands_and_ends() {
    let h = side(&shape("Cut hall"), 0);
    assert_eq!(h.len(), 20_160);
    // It would take 2.5 s to fall by 60 dB, so between 0.05 and 0.35 s it loses
    // 7.2 dB in the middle, and somewhat more where the treble is.
    let level = |s: f64| rms(&h[(s * 48_000.) as usize..][..2400]);
    let lost = db(level(0.05) / level(0.345));
    assert!((6.0..11.).contains(&lost), "{lost}");
    assert!(rms(&h[20_160 - 48..]) < 0.05 * level(0.345));
}

#[test]
fn a_space_takes_the_place_of_the_impulse() {
    let plain = halls(&[]);
    let mut m = halls(&[("Space", space("Forest"))]);
    let forest = impulse::shape(&m);
    assert!(picture::idle(&m, 1) && !picture::idle(&plain, 1));
    // Neither another impulse nor a loaded one is heard instead.
    m.params[1] = 5.;
    assert_eq!(impulse::shape(&m), forest);
    let x = noise(4800);
    let y = render(&patch(vec![m.clone()]), &x);
    m.params[1] = FILE as f32;
    assert_eq!(render(&patch(vec![m.clone()]), &x), y);
    m.impulse = Some(Impulse::new("Box", &noise(4800)).unwrap());
    assert_eq!(render(&patch(vec![m.clone()]), &x), y);
    m.params[SPACE] = 0.;
    assert_ne!(render(&patch(vec![m]), &x), y);
    // It is shaped like the others.
    let long = halls(&[("Space", space("Forest")), ("Stretch", 2.)]);
    assert_eq!(impulse::shape(&long).len(), forest.len() * 2);
}

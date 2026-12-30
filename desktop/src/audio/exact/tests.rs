// SPDX-License-Identifier: GPL-3.0-or-later
//! The bits of every function. If one of these fails, this machine or this
//! compiler calculates differently, and every test that compares sound will
//! fail as well: begin here.
use super::{Base, Exact};

/// Numbers that a table can be read for, from all over what sounds need.
#[allow(clippy::approx_constant)]
const SOME: [f64; 12] = [
    0.001, 0.1, 0.4, 0.7071, 0.9999, 1.0001, 1.5, 2.5, 3.1, 10., 47.3, 700.5,
];
type One = (&'static str, fn(f64) -> f64, fn(f32) -> f32);
#[rustfmt::skip]
const ALL: [One; 24] = [
    ("sin", |x| x.xsin(), |x| x.xsin()),
    ("sin, below zero", |x| (-x).xsin(), |x| (-x).xsin()),
    ("cos", |x| x.xcos(), |x| x.xcos()),
    ("sin_cos", |x| x.xsin_cos().0 - x.xsin_cos().1, |x| x.xsin_cos().0 - x.xsin_cos().1),
    ("sin, far away", |x| (x * 1e9).xsin(), |x| (x * 1e9).xsin()),
    ("tan", |x| x.xtan(), |x| x.xtan()),
    ("atan", |x| x.xatan(), |x| x.xatan()),
    ("atan2", |x| x.xatan2(-0.8), |x| x.xatan2(-0.8)),
    ("exp", |x| x.xexp(), |x| (x * 0.1).xexp()),
    ("exp, below zero", |x| (-x).xexp(), |x| (-x * 0.1).xexp()),
    ("exp2", |x| x.xexp2(), |x| (x * 0.1).xexp2()),
    ("exp_m1", |x| (x * 0.1).xexp_m1(), |x| (x * 0.1).xexp_m1()),
    ("exp_m1, below zero", |x| (-x).xexp_m1(), |x| (-x).xexp_m1()),
    ("ln", |x| x.xln(), |x| x.xln()),
    ("ln_1p", |x| x.xln_1p(), |x| x.xln_1p()),
    ("log2", |x| x.xlog2(), |x| x.xlog2()),
    ("log10", |x| x.xlog10(), |x| x.xlog10()),
    ("log", |x| x.xlog(3.), |x| x.xlog(3.)),
    ("powf", |x| x.xpowf(0.7), |x| x.xpowf(0.7)),
    ("powf, of ten", |x| 10f64.xpowf(x * -0.05), |x| 10f32.xpowf(x * -0.05)),
    ("tanh", |x| x.xtanh(), |x| x.xtanh()),
    ("asinh", |x| x.xasinh(), |x| x.xasinh()),
    ("cbrt", |x| x.xcbrt(), |x| x.xcbrt()),
    ("hypot", |x| x.xhypot(0.3), |x| x.xhypot(0.3)),
];
/// One number for the bits of 20 000 results.
fn sums(f: &One) -> (u64, u64) {
    let add = |h: u64, bits: u64| (h ^ bits).wrapping_mul(0x100_0000_01b3).rotate_left(29);
    let at = |i: u32| {
        // Close to zero more often than far away.
        let x = std::hint::black_box(i as f64 / 20_000.);
        x * x * x * 700. + x * 0.01
    };
    let double = (1..=20_000).fold(1, |h, i| add(h, f.1(at(i)).to_bits()));
    let single = (1..=20_000).fold(1, |h, i| add(h, f.2(at(i) as f32).to_bits() as u64));
    (double, single)
}

/// Prints `known.rs` again. Only for a change of the functions that is meant
/// to change how every project sounds.
#[test]
#[ignore = "writes the reference"]
fn write_the_bits_of_every_function() {
    let Ok(path) = std::env::var("EXACT_FILE") else {
        return;
    };
    let mut text = String::from(
        "// SPDX-License-Identifier: GPL-3.0-or-later\n\
         //! Written by the test beside it. See there.\n\
         /// Name, what `SOME` gives in double and in single precision, and the sums\n\
         /// over many more.\n\
         pub type Known = (&'static str, [u64; 12], [u32; 12], u64, u64);\n\
         #[rustfmt::skip]\n\
         pub const KNOWN: &[Known] = &[\n",
    );
    for f in &ALL {
        let double = SOME.map(|x| format!("{:#x}", f.1(x).to_bits())).join(", ");
        let single = SOME.map(|x| format!("{:#x}", f.2(x as f32).to_bits()));
        let (a, b) = sums(f);
        text += &format!(
            "    ({:?},\n        [{double}],\n        [{}],\n        {a:#x}, {b:#x}),\n",
            f.0,
            single.join(", ")
        );
    }
    std::fs::write(path, text + "];\n").unwrap();
}
#[test]
fn every_function_gives_the_same_bits_everywhere() {
    assert_eq!(ALL.len(), known::KNOWN.len());
    for (f, (name, double, single, a, b)) in ALL.iter().zip(known::KNOWN) {
        assert_eq!(f.0, *name);
        for (x, (d, s)) in SOME.iter().zip(double.iter().zip(single)) {
            let (y, z) = (f.1(std::hint::black_box(*x)), f.2(*x as f32));
            let (d, s) = (f64::from_bits(*d), f32::from_bits(*s));
            assert_eq!(y.to_bits(), d.to_bits(), "{name} of {x}: {y:?} {d:?}");
            assert_eq!(z.to_bits(), s.to_bits(), "{name} of {x}: {z:?} {s:?}");
        }
        assert_eq!(sums(f), (*a, *b), "{name}, somewhere in 20 000");
    }
}
/// Whole powers are left to the compiler, which has none of its own to choose
/// from: it squares and multiplies, on every machine in the same order.
#[test]
fn whole_powers_are_plain_products() {
    let plain = |x: f64, n: i32| {
        let (mut y, mut by, mut left) = (1., x, n.unsigned_abs());
        while left > 0 {
            if left & 1 == 1 {
                y *= by;
            }
            by *= by;
            left >>= 1;
        }
        if n < 0 {
            1. / y
        } else {
            y
        }
    };
    for x in SOME.map(std::hint::black_box) {
        for n in [-7, -3, -2, 2, 3, 4, 5, 6, 7, 10, 12].map(std::hint::black_box) {
            assert_eq!(x.powi(n).to_bits(), plain(x, n).to_bits(), "{x}^{n}");
        }
        let fixed = [x.powi(2), x.powi(3), x.powi(4), x.powi(7), x.powi(10)];
        for (y, n) in fixed.into_iter().zip([2, 3, 4, 7, 10]) {
            assert_eq!(y.to_bits(), plain(x, n).to_bits(), "{x}^{n}");
        }
    }
}

/// The library of the system rounds differently, but it is never far away.
#[test]
fn every_function_is_close_to_that_of_the_system() {
    let near = |name: &str, x: f64, own: f64, other: f64, most: f64| {
        let unit = f64::from_bits(other.abs().max(1e-300).to_bits() + 1) - other.abs().max(1e-300);
        let off = (own - other).abs() / unit;
        assert!(off <= most, "{name} of {x}: {own} {other}, {off} units");
    };
    for i in 1..40_000 {
        let x = i as f64 * 0.000_61;
        for x in [x, -x] {
            near("sin", x, x.xsin(), x.sin(), 2.);
            near("cos", x, x.xcos(), x.cos(), 2.);
            near("tan", x, x.xtan(), x.tan(), 4.);
            near("atan", x, x.xatan(), x.atan(), 2.);
            near("exp", x, x.xexp(), x.exp(), 2.);
            near("exp2", x, x.xexp2(), x.exp2(), 2.);
            near("exp_m1", x, x.xexp_m1(), x.exp_m1(), 4.);
            near("tanh", x, x.xtanh(), x.tanh(), 6.);
            near("asinh", x, x.xasinh(), x.asinh(), 6.);
            near("cbrt", x, x.xcbrt(), x.cbrt(), 2.);
            near("atan2", x, x.xatan2(1.7), x.atan2(1.7), 4.);
            near("hypot", x, x.xhypot(1.7), x.hypot(1.7), 2.);
        }
        near("ln", x, x.xln(), x.ln(), 2.);
        near("ln_1p", x, x.xln_1p(), x.ln_1p(), 3.);
        near("log2", x, x.xlog2(), x.log2(), 3.);
        near("log10", x, x.xlog10(), x.log10(), 4.);
        near("powf", x, x.xpowf(1.3), x.powf(1.3), 2.);
        // What is single is the double one, rounded.
        let s = x as f32;
        let y = s as f64;
        for (name, single, double) in [
            ("sin", s.xsin(), y.xsin()),
            ("cos", s.xcos(), y.xcos()),
            ("tan", s.xtan(), y.xtan()),
            ("exp", s.xexp(), y.xexp()),
            ("exp2", s.xexp2(), y.xexp2()),
            ("exp_m1", s.xexp_m1(), y.xexp_m1()),
            ("ln", s.xln(), y.xln()),
            ("ln_1p", s.xln_1p(), y.xln_1p()),
            ("log2", s.xlog2(), y.xlog2()),
            ("log10", s.xlog10(), y.xlog10()),
            ("powf", s.xpowf(0.3), y.xpowf(0.3f32 as f64)),
            ("tanh", s.xtanh(), y.xtanh()),
            ("asinh", s.xasinh(), y.xasinh()),
            ("hypot", s.xhypot(0.3), y.xhypot(0.3f32 as f64)),
        ] {
            let steps = single.to_bits().abs_diff((double as f32).to_bits());
            assert!(steps <= 1, "{name} of {s}: {single} {double}");
        }
    }
}

/// Zeros, numbers without end, and none at all.
#[test]
fn the_ends_of_every_function_are_what_they_should_be() {
    #[rustfmt::skip]
    let odd = [
        0., -0., 1., -1., 0.5, 2., 3., -3., 2.5, 1024., 1e300, 1e-310, 5e-324, 710., -746.,
        f64::INFINITY, f64::NEG_INFINITY, f64::NAN,
    ];
    let same = |name: &str, x: f64, y: f64, own: f64, other: f64| {
        let alike = own.is_nan() && other.is_nan()
            || own == other && own.is_sign_negative() == other.is_sign_negative()
            || (own - other).abs() <= other.abs() * 1e-15;
        assert!(alike, "{name} of {x:?} and {y:?}: {own:?} {other:?}");
    };
    for x in odd {
        #[rustfmt::skip]
        let all = [
            ("sin", x.xsin(), x.sin()), ("cos", x.xcos(), x.cos()),
            ("tan", x.xtan(), x.tan()), ("atan", x.xatan(), x.atan()),
            ("exp", x.xexp(), x.exp()), ("exp2", x.xexp2(), x.exp2()),
            ("exp_m1", x.xexp_m1(), x.exp_m1()), ("ln", x.xln(), x.ln()),
            ("ln_1p", x.xln_1p(), x.ln_1p()), ("log2", x.xlog2(), x.log2()),
            ("log10", x.xlog10(), x.log10()), ("tanh", x.xtanh(), x.tanh()),
            ("cbrt", x.xcbrt(), x.cbrt()),
        ];
        for (name, own, other) in all {
            same(name, x, 0., own, other);
        }
        for y in odd {
            same("powf", x, y, x.xpowf(y), x.powf(y));
            same("atan2", x, y, x.xatan2(y), x.atan2(y));
            same("hypot", x, y, x.xhypot(y), x.hypot(y));
            let (s, t) = (x as f32, y as f32);
            let single = (s.xpowf(t), s.powf(t));
            assert!(
                single.0 == single.1 || single.0.is_nan() && single.1.is_nan(),
                "powf of {s:?} and {t:?}: {single:?}"
            );
        }
    }
    // Octaves and decades are whole.
    for n in -30..=30 {
        assert_eq!((n as f64).xexp2(), 2f64.powi(n));
        assert_eq!((n as f32).xexp2(), 2f32.powi(n));
        assert_eq!(2f64.powi(n).xlog2(), n as f64);
        assert_eq!(2f32.powi(n).xlog2(), n as f32);
        assert_eq!(2f32.xpowf(n as f32), 2f32.powi(n));
    }
    for n in 0..=20u32 {
        assert_eq!(10f64.powi(n as i32).xlog10(), n as f64);
        assert_eq!(10f64.xpowf(n as f64), 10f64.powi(n as i32));
    }
}

/// Working out the logarithm once is the same as each time.
#[test]
fn a_kept_base_has_the_bits_of_a_power() {
    let powers = (0..4000).map(|n| (n - 2000) as f64 * 0.173);
    let odd = [0., -0., 1., f64::INFINITY, f64::NEG_INFINITY, f64::NAN];
    let powers: Vec<f64> = powers.chain(odd).chain([1e300, -1e300, 5e-324]).collect();
    for base in [2., 10., 0.16, 1., 1e-300, 5e-324, 0., f64::INFINITY] {
        let kept = Base::new(base);
        for y in &powers {
            let (a, b) = (kept.to(*y), base.xpowf(*y));
            assert!(
                a.to_bits() == b.to_bits() || a.is_nan() && b.is_nan(),
                "{base:?} to {y:?}"
            );
        }
    }
}

#[allow(clippy::excessive_precision, clippy::approx_constant)]
mod far;
mod known;
#[allow(clippy::excessive_precision, clippy::approx_constant)]
mod proof;

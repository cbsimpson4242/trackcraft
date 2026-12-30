// SPDX-License-Identifier: GPL-3.0-or-later
//! How far the functions are from the true values, worked out here to twice
//! the digits, so that no library is needed and nothing is taken on trust.
//!
//! The double functions are tried against that at many places. The single ones
//! are tried against the double ones, which are as good as true for them: at
//! many places in every run, and at every number there is where
//! `EXACT_EVERY=1` is set, which takes minutes:
//!
//! ```text
//! EXACT_EVERY=1 cargo test --release every_single_number -- --ignored --nocapture
//! ```
use super::Exact;
use std::ops::{Add, Div, Mul, Neg, Sub};

/// A number as the sum of two, the second below half a unit of the first. Good
/// to about a hundred bits.
#[derive(Clone, Copy, Debug)]
struct Two(f64, f64);
fn sum(a: f64, b: f64) -> Two {
    let s = a + b;
    let t = s - a;
    Two(s, (a - (s - t)) + (b - t))
}
fn product(a: f64, b: f64) -> Two {
    let halves = |x: f64| {
        let c = x * 134_217_729.;
        let high = c - (c - x);
        (high, x - high)
    };
    let p = a * b;
    let ((ah, al), (bh, bl)) = (halves(a), halves(b));
    Two(p, ((ah * bh - p) + ah * bl + al * bh) + al * bl)
}
impl From<f64> for Two {
    fn from(x: f64) -> Self {
        Two(x, 0.)
    }
}
impl Add for Two {
    type Output = Two;
    fn add(self, y: Two) -> Two {
        let (s, t) = (sum(self.0, y.0), sum(self.1, y.1));
        let s = sum(s.0, s.1 + t.0);
        sum(s.0, s.1 + t.1)
    }
}
impl Neg for Two {
    type Output = Two;
    fn neg(self) -> Two {
        Two(-self.0, -self.1)
    }
}
impl Sub for Two {
    type Output = Two;
    fn sub(self, y: Two) -> Two {
        self + -y
    }
}
impl Mul for Two {
    type Output = Two;
    fn mul(self, y: Two) -> Two {
        let p = product(self.0, y.0);
        sum(p.0, p.1 + (self.0 * y.1 + self.1 * y.0))
    }
}
impl Div for Two {
    type Output = Two;
    fn div(self, y: Two) -> Two {
        let a = self.0 / y.0;
        let left = self - y * a.into();
        let b = left.0 / y.0;
        let left = left - y * b.into();
        let q = sum(a, b);
        q + (left.0 / y.0).into()
    }
}
impl Two {
    fn times(self, x: f64) -> Two {
        self * x.into()
    }
    /// Times a power of two, without rounding.
    fn scaled(self, k: i32) -> Two {
        let by = 2f64.powi(k);
        Two(self.0 * by, self.1 * by)
    }
}

const HALF_PI: [f64; 4] = [
    1.5707963267948966,
    6.123233995736766e-17,
    -1.4973849048591698e-33,
    5.562271104316826e-50,
];
const LN2: [f64; 3] = [
    0.6931471805599453,
    2.3190468138462996e-17,
    5.707708438416212e-34,
];
const PER_LN2: Two = Two(1.4426950408889634, 2.0355273740931033e-17);
const PER_LN10: Two = Two(0.4342944819032518, 1.098319650216765e-17);

/// What is left of x without `k` times a constant given in parts.
fn without(x: Two, k: f64, parts: &[f64]) -> Two {
    parts.iter().fold(x, |x, p| x - product(k, *p))
}
/// e to x, less one, for x below one half.
fn grown(x: Two) -> Two {
    // From the smallest term on: x (1 + x/2 (1 + x/3 (1 + ...
    let mut y = Two(1., 0.);
    for n in (2..=26).rev() {
        y = Two(1., 0.) + y * x / Two(n as f64, 0.);
    }
    y * x
}
/// e to x is the first times two to the second.
fn exp(x: Two) -> (Two, i32) {
    let k = (x.0 / LN2[0]).round();
    (Two(1., 0.) + grown(without(x, k, &LN2)), k as i32)
}
fn exp_m1(x: Two) -> Two {
    if x.0.abs() < 0.5 {
        return grown(x);
    }
    let (y, k) = exp(x);
    y.scaled(k) - Two(1., 0.)
}
/// Logarithm of x, which is worked out as a correction of a guess. A bad guess
/// makes a bad result, never one that looks right.
fn ln(x: Two, guess: f64) -> Two {
    let (y, k) = exp(-Two(guess, 0.));
    // In two steps, so that nothing leaves the range of numbers.
    let half = k / 2;
    let left = (x.scaled(half) * y).scaled(k - half) - Two(1., 0.);
    Two(guess, 0.) + (left - (left * left).scaled(-1))
}
/// Sine and cosine.
fn turned(x: Two) -> (Two, Two) {
    let k = (x.0 / HALF_PI[0]).round();
    let r = without(x, k, &HALF_PI);
    let z = r * r;
    let series = |first: u32| {
        let mut y = Two(1., 0.);
        for n in (0..13u32).rev() {
            let a = (2 * n + first) as f64;
            y = Two(1., 0.) - y * z / Two(a * (a + 1.), 0.);
        }
        y
    };
    let (s, c) = (series(2) * r, series(1));
    match (k as i64) & 3 {
        0 => (s, c),
        1 => (c, -s),
        2 => (-s, -c),
        _ => (-c, s),
    }
}
/// Angle of a slope, as a correction of a guess.
fn atan(x: Two, guess: f64) -> Two {
    let (s, c) = turned(guess.into());
    // The tangent of the difference, which is its own angle down there.
    Two(guess, 0.) + (x * c - s) / (c + x * s)
}

/// How many units in the last place a result is away from the true one.
fn units(got: f64, truth: Two) -> f64 {
    let a = truth.0.abs();
    let unit = f64::from_bits(a.to_bits() + 1) - a;
    ((Two(got, 0.) - truth).0 / unit).abs()
}
/// Numbers that look random, and are the same in every run.
struct Dice(u64);
impl Dice {
    fn roll(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / 9_007_199_254_740_992.
    }
    fn between(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.roll()
    }
    /// As many close to zero as far away, on both sides.
    fn wide(&mut self, a: f64, b: f64) -> f64 {
        let x = 2f64.xpowf(self.between(a.xlog2(), b.xlog2()));
        x.copysign(self.roll() - 0.5)
    }
}

/// The bounds that the module promises.
#[test]
fn double_functions_are_within_their_bounds_of_the_true_values() {
    let count = if cfg!(debug_assertions) {
        2_000
    } else {
        60_000
    };
    let mut dice = Dice(0x9e37_79b9_7f4a_7c15);
    let d = &mut dice;
    let mut worst: Vec<(&str, f64, f64, f64)> = vec![];
    let mut near = |name: &'static str, most: f64, x: f64, got: f64, truth: Two| {
        let off = units(got, truth);
        assert!(off <= most, "{name} of {x:?}: {got:?} is {off} units off");
        match worst.iter_mut().find(|w| w.0 == name) {
            Some(w) if w.1 >= off => {}
            Some(w) => (w.1, w.2) = (off, x),
            None => worst.push((name, off, x, most)),
        }
    };
    for n in 0..count {
        // Where sounds are, close to zero, and close to quarter turns.
        let x = match n % 4 {
            0 => d.between(-40., 40.),
            1 => d.wide(1e-9, 1e6),
            2 => d.between(-0.8, 0.8),
            _ => {
                let turns = (d.between(-600_000., 600_000.)).round();
                f64::from_bits((turns * HALF_PI[0]).to_bits() + n as u64 % 5)
            }
        };
        if x != 0. {
            let (s, c) = turned(x.into());
            near("sin", 1., x, x.xsin(), s);
            near("cos", 1., x, x.xcos(), c);
            near("sin of sin_cos", 1., x, x.xsin_cos().0, s);
            near("cos of sin_cos", 1., x, x.xsin_cos().1, c);
            near("tan", 3., x, x.xtan(), s / c);
        }
        let x = match n % 3 {
            0 => d.between(-700., 700.),
            1 => d.wide(1e-9, 700.),
            _ => d.between(-3., 3.),
        };
        let one = Two(1., 0.);
        // Moved to where no power of two is lost.
        let (y, k) = exp(x.into());
        near("exp", 1., x, x.xexp() * 2f64.powi(-k), y);
        near("exp_m1", 3., x, x.xexp_m1(), exp_m1(x.into()));
        let (y, k) = exp(without((x * 1.4).into(), 0., &[]) * Two(LN2[0], LN2[1]));
        near("exp2", 1., x * 1.4, (x * 1.4).xexp2() * 2f64.powi(-k), y);
        let half = d.wide(1e-9, 20.);
        let y = exp_m1(Two(half, 0.).scaled(1));
        near("tanh", 3., half, half.xtanh(), y / (y + one.scaled(1)));
        let x = match n % 3 {
            0 => d.wide(1e-290, 1e290).abs(),
            1 => d.between(0.5, 2.),
            _ => d.between(0.99, 1.01),
        };
        if x != 1. {
            let y = ln(x.into(), x.xln());
            near("ln", 1., x, x.xln(), y);
            near("log2", 1., x, x.xlog2(), y * PER_LN2);
            near("log10", 1., x, x.xlog10(), y * PER_LN10);
        }
        let x = match n % 3 {
            0 => d.wide(1e-9, 1e6),
            1 => d.between(-0.9, 3.),
            _ => d.between(-0.5, 0.5),
        };
        let y = Two(x, 0.);
        if x > -1. {
            near("ln_1p", 1., x, x.xln_1p(), ln(sum(1., x), x.xln_1p()));
        }
        // sinh and cosh of the guess, and the difference between them and x.
        let guess = x.xasinh();
        let up = exp_m1(guess.into());
        let down = -up / (up + one);
        let (sinh, cosh) = ((up - down).scaled(-1), (up + down).scaled(-1) + one);
        let truth = Two(guess, 0.) + (y - sinh) / cosh;
        near("asinh", 3., x, guess, truth);
        near("atan", 1., x, x.xatan(), atan(y, x.xatan()));
        let (a, b) = (d.wide(1e-3, 1e3), d.wide(1e-3, 1e3));
        let angle = a.xatan2(b);
        // Along the other axis where the slope is steep, or backwards.
        let (s, c) = turned(angle.into());
        let (p, q) = (product(a, 1.) * c, product(b, 1.) * s);
        let along = product(a, 1.) * s + product(b, 1.) * c;
        near("atan2", 3., angle, angle, Two(angle, 0.) + (p - q) / along);
        assert!(along.0 > 0., "atan2 of {a:?} and {b:?} points away");
        let long = a.xhypot(b);
        let left = product(a, a) + product(b, b) - product(long, long);
        near(
            "hypot",
            1.,
            a,
            long,
            Two(long, 0.) + left / Two(2. * long, 0.),
        );
        let x = d.wide(1e-280, 1e280);
        let root = x.xcbrt();
        // Scaled by eight to the k, so that the cube stays among the numbers.
        let k = (x.abs().xlog2() / 3.).round() as i32;
        let (small, r) = (
            Two(x, 0.).scaled(-k).scaled(-k).scaled(-k),
            Two(root, 0.).scaled(-k),
        );
        let left = small - r * r * r;
        near("cbrt", 1., x, r.0, r + left / (r * r).times(3.));
        let (x, y) = match n % 4 {
            0 => (d.wide(1e-6, 1e6).abs(), d.between(-3., 3.)),
            1 => (d.wide(1e-90, 1e90).abs(), d.between(-3., 3.)),
            2 => (d.between(0.9, 1.1), d.between(-5000., 5000.)),
            _ => (10., d.between(-6., 6.)),
        };
        if x != 1. {
            let (truth, k) = exp(ln(x.into(), x.xln()).times(y));
            near("powf", 1., x, x.xpowf(y) * 2f64.powi(-k), truth);
        }
    }
    for (name, off, x, most) in worst {
        println!("{name}: at most {off:.4} units off, at {x:?}; {most} are allowed");
    }
}

type Single = (&'static str, fn(f32) -> f32, fn(f64) -> f64);
#[rustfmt::skip]
const SINGLE: [Single; 16] = [
    ("sin", |x| x.xsin(), |x| x.xsin()),
    ("cos", |x| x.xcos(), |x| x.xcos()),
    ("sin of sin_cos", |x| x.xsin_cos().0, |x| x.xsin()),
    ("cos of sin_cos", |x| x.xsin_cos().1, |x| x.xcos()),
    ("tan", |x| x.xtan(), |x| x.xtan()),
    ("atan", |x| x.xatan(), |x| x.xatan()),
    ("exp", |x| x.xexp(), |x| x.xexp()),
    ("exp2", |x| x.xexp2(), |x| x.xexp2()),
    ("exp_m1", |x| x.xexp_m1(), |x| x.xexp_m1()),
    ("ln", |x| x.xln(), |x| x.xln()),
    ("ln_1p", |x| x.xln_1p(), |x| x.xln_1p()),
    ("log2", |x| x.xlog2(), |x| x.xlog2()),
    ("log10", |x| x.xlog10(), |x| x.xlog10()),
    ("tanh", |x| x.xtanh(), |x| x.xtanh()),
    ("asinh", |x| x.xasinh(), |x| x.xasinh()),
    ("cbrt", |x| x.xcbrt(), |x| x.xcbrt()),
];
/// How many units a single result is away from the double one, which itself is
/// off by less than a hundred millionth of them.
#[inline(always)]
fn off(got: f32, truth: f64) -> f64 {
    if got as f64 == truth {
        // The nearest, zeros and what has no end. The sign counts as well.
        return if got.is_sign_negative() == truth.is_sign_negative() {
            0.
        } else {
            9.
        };
    }
    if !truth.is_finite() || !got.is_finite() {
        // Beyond half a step after the last one there is nothing.
        let last = f32::MAX as f64 + 2f64.powi(103);
        let over = got.is_infinite() && truth.abs() >= last && (got > 0.) == (truth > 0.);
        let none = got.is_nan() && truth.is_nan();
        return if over || none { 0. } else { 9. };
    }
    let e = (truth.abs().to_bits() >> 52) as i64 - 1023;
    let unit = f64::from_bits(((e.max(-126) - 23 + 1023) as u64) << 52);
    ((got as f64 - truth) / unit).abs()
}
/// The furthest from the truth among every so many bits.
fn furthest(f: &Single, from: u32, step: u32) -> (f64, f32) {
    let mut worst = (0., 0.);
    let mut bits = Some(from);
    while let Some(b) = bits {
        let x = f32::from_bits(b);
        let far = off((f.1)(x), (f.2)(x as f64));
        if far > worst.0 {
            worst = (far, x);
        }
        bits = b.checked_add(step);
    }
    worst
}
#[test]
fn single_functions_are_nearly_always_the_nearest_number() {
    let step = if cfg!(debug_assertions) {
        400_009
    } else {
        10_007
    };
    for f in &SINGLE {
        let (far, x) = furthest(f, 1, step);
        assert!(far <= 0.501, "{} of {x:?} is {far} units off", f.0);
    }
    // Two numbers are too many to try them all.
    let d = &mut Dice(77);
    let count = if cfg!(debug_assertions) {
        20_000
    } else {
        1_000_000
    };
    let mut worst = [(0., 0., 0.); 3];
    for n in 0..count {
        let (x, y) = match n % 5 {
            0 => (d.wide(1e-6, 1e6).abs(), d.between(-3., 3.)),
            1 => (d.wide(1e-30, 1e30).abs(), d.between(-3., 3.)),
            2 => (d.between(0.9, 1.1), d.between(-900., 900.)),
            3 => (10., d.between(-6., 6.)),
            _ => (2., d.between(-140., 128.)),
        };
        let (a, b) = (x as f32, y as f32);
        let (x, y) = (a as f64, b as f64);
        let (c, e) = (b.copysign(a - 1.), a * 0.01);
        let all = [
            (off(a.xpowf(b), x.xpowf(y)), a, b),
            (off(c.xatan2(e), (c as f64).xatan2(e as f64)), c, e),
            (off(a.xhypot(b), x.xhypot(y)), a, b),
        ];
        for (w, n) in worst.iter_mut().zip(all) {
            if n.0 > w.0 {
                *w = n;
            }
        }
    }
    for (name, (far, x, y)) in ["powf", "atan2", "hypot"].iter().zip(worst) {
        println!("{name}: at most {far:.6} units off, at {x:?} and {y:?}");
        assert!(far <= 0.501, "{name} of {x:?} and {y:?} is {far} units off");
    }
}
/// Four thousand million numbers for each function.
#[test]
#[ignore = "takes minutes where EXACT_EVERY is set"]
fn every_single_number_is_within_its_bound() {
    let every = std::env::var_os("EXACT_EVERY").is_some();
    // Odd steps, so that each of them sees other numbers.
    let (step, hands) = if every { (4, 4) } else { (4 * 251, 1) };
    for f in &SINGLE {
        let parts: Vec<_> = std::thread::scope(|s| {
            let all: Vec<_> = (0..hands)
                .map(|i| s.spawn(move || furthest(f, i, step)))
                .collect();
            all.into_iter().map(|h| h.join().unwrap()).collect()
        });
        let (far, x) = parts
            .into_iter()
            .fold((0., 0.), |a, b| if b.0 > a.0 { b } else { a });
        println!("{}: at most {far:.6} units off, at {x:?}", f.0);
        assert!(far <= 0.501, "{} of {x:?} is {far} units off", f.0);
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! Sines, powers, logarithms and the like that give the same bits everywhere.
//!
//! `f64::sin` and its relatives ask the maths library of the system. Its last
//! bit differs from one version to the next, and from one processor to another
//! where the library picks other code for it, so a project would not sound the
//! same on two machines. These are worked out here from nothing but adding,
//! subtracting, multiplying, dividing, square roots and moving bits. All of
//! that is rounded alike on every processor, and the compiler neither reorders
//! nor fuses it.
//!
//! Every method has the name of the one it replaces with an `x` before it.
//! Those for `f64` are within one unit in the last place of the true value, but
//! `xtan`, `xtanh`, `xexp_m1`, `xasinh` and `xatan2`, which are within three.
//! Those for `f32` are within 0.501 units, so nearly always the nearest number
//! there is. `tests/proof.rs` tries that against true values it works out
//! itself, and every single `f32` where it is asked to; `tests/far.rs` holds
//! the hardest cases.
//!
//! Zeros, numbers without end and NaN are treated as the system does.
//!
//! Do not change a result here. `tests.rs` holds the bits of each function,
//! and `calls.rs` finds the calls that still go to the system.
#[cfg(test)]
mod calls;
// Written by a tool, to the bit, with the names that its formulas have.
#[allow(clippy::excessive_precision, clippy::approx_constant)]
mod tables;
#[cfg(test)]
mod tests;
use tables::*;

/// The functions of this module as methods.
#[allow(dead_code)] // The set is whole, though only the tests ask for some.
pub trait Exact: Sized {
    fn xsin(self) -> Self;
    fn xcos(self) -> Self;
    fn xsin_cos(self) -> (Self, Self);
    fn xtan(self) -> Self;
    fn xatan(self) -> Self;
    fn xatan2(self, x: Self) -> Self;
    fn xexp(self) -> Self;
    fn xexp2(self) -> Self;
    fn xexp_m1(self) -> Self;
    fn xln(self) -> Self;
    fn xln_1p(self) -> Self;
    fn xlog2(self) -> Self;
    fn xlog10(self) -> Self;
    fn xlog(self, base: Self) -> Self;
    fn xpowf(self, y: Self) -> Self;
    fn xtanh(self) -> Self;
    fn xasinh(self) -> Self;
    fn xcbrt(self) -> Self;
    fn xhypot(self, y: Self) -> Self;
}

// ---------------------------------------------------------------- small parts

/// Added and taken away again, it leaves the nearest whole number.
const WHOLE: f64 = 6755399441055744.;
/// Two to `k`, for exponents of normal numbers.
#[inline(always)]
fn two_to(k: i64) -> f64 {
    f64::from_bits(((k + 1023) as u64) << 52)
}
/// The nearest whole number, for anything below 2^51.
#[inline(always)]
fn whole(x: f64) -> (f64, i64) {
    let moved = x + WHOLE;
    let low = moved.to_bits().wrapping_sub(WHOLE.to_bits()) as i64;
    (moved - WHOLE, low)
}
/// A sum and what it lacks.
#[inline(always)]
fn sum(a: f64, b: f64) -> (f64, f64) {
    let s = a + b;
    let t = s - a;
    (s, (a - (s - t)) + (b - t))
}
/// A product and what it lacks.
#[inline(always)]
fn product(a: f64, b: f64) -> (f64, f64) {
    let halves = |x: f64| {
        let c = x * 134217729.;
        let high = c - (c - x);
        (high, x - high)
    };
    let p = a * b;
    let ((ah, al), (bh, bl)) = (halves(a), halves(b));
    (p, ((ah * bh - p) + ah * bl + al * bh) + al * bl)
}

// ---------------------------------------------------------------- powers

/// e to x + more is a power of two times (one + the second number). The first
/// is without its whole exponent, which comes last.
#[inline(always)]
fn split(x: f64, more: f64) -> (f64, f64, i64) {
    let (kd, k) = whole(x * STEPS_PER_E);
    let r = (x - kd * STEP_HIGH) - kd * STEP_LOW + more;
    let (high, low) = power(k);
    (high, low + grown(r), k >> 7)
}
#[inline(always)]
fn power(k: i64) -> (f64, f64) {
    let [high, low] = POWERS[(k & 127) as usize];
    (high, low)
}
/// e to r, less one, for r up to 1/256.
#[inline(always)]
fn grown(r: f64) -> f64 {
    let z = r * r;
    r + z * ((0.5 + r * (1. / 6.)) + z * (1. / 24. + r * (1. / 120.)))
}
/// The same for results in single precision.
#[inline(always)]
fn grown_short(r: f64) -> f64 {
    r + r * r * ((0.5 + r * (1. / 6.)) + r * r * (1. / 24.))
}
/// `high * (1 + more) * 2^k`, also where that is hardly a number any more.
#[inline(always)]
fn scaled(high: f64, more: f64, k: i64) -> f64 {
    if (-1000..=1000).contains(&k) {
        let high = high * two_to(k);
        return high + high * more;
    }
    let half = k >> 1;
    (high + high * more) * two_to(half) * two_to(k - half)
}
#[inline]
fn exp(x: f64) -> f64 {
    exp_sum(x, 0.)
}
/// e to the sum of both.
#[inline(always)]
fn exp_sum(x: f64, more: f64) -> f64 {
    if x.abs() < 746. {
        let (high, more, k) = split(x, more);
        scaled(high, more, k)
    } else if x.is_nan() {
        x
    } else if x > 0. {
        f64::INFINITY
    } else {
        0.
    }
}
#[inline]
fn exp2(x: f64) -> f64 {
    if x.abs() < 1100. {
        let (kd, k) = whole(x * 128.);
        let r = (x - kd * (1. / 128.)) * std::f64::consts::LN_2;
        let (high, low) = power(k);
        scaled(high, low + grown(r), k >> 7)
    } else if x.is_nan() {
        x
    } else if x > 0. {
        f64::INFINITY
    } else {
        0.
    }
}
#[inline]
fn exp_m1(x: f64) -> f64 {
    if x.abs() < 1e-17 {
        x
    } else if x.abs() < 38. {
        let (high, more, k) = split(x, 0.);
        let high = high * two_to(k);
        (high - 1.) + high * more
    } else if x < 0. {
        -1.
    } else {
        exp(x)
    }
}
#[inline]
fn tanh(x: f64) -> f64 {
    let a = x.abs();
    let y = if a < 22. {
        let t = exp_m1(2. * a);
        t / (t + 2.)
    } else if x.is_nan() {
        x
    } else {
        1.
    };
    y.copysign(x)
}

// ---------------------------------------------------------------- logarithms

/// The whole exponent of a normal number, its place in `LOGS`, and what is left
/// of it: 0.6875 to 1.375.
#[inline(always)]
fn taken_apart(bits: u64) -> (i64, usize, u64) {
    let moved = bits.wrapping_sub(0x3fe6 << 48);
    let k = (moved as i64) >> 52;
    let left = bits.wrapping_sub((k as u64) << 52);
    (k, (moved >> 45) as usize & 127, left)
}
/// Logarithm of a positive normal number, times 2^-k, in two parts. Good to 66
/// bits.
#[inline(always)]
fn ln_parts(x: f64, k: i64) -> (f64, f64) {
    let (e, place, bits) = taken_apart(x.to_bits());
    let kd = (e + k) as f64;
    let z = f64::from_bits(bits);
    // Cut in two so that both products, and the square of the first, are exact.
    let near = f64::from_bits(bits.wrapping_add(1 << 31) & !0xffff_ffff);
    let [by, high, low] = LOGS[place];
    let rh = near * by - 1.;
    let rl = (z - near) * by;
    let r = rh + rl;
    let whole = kd * LN2_HIGH + high;
    let first = whole + r;
    let a = kd * LN2_LOW + low;
    let b = whole - first + r + (rh - r + rl);
    let half = 0.5 * rh * rh;
    let second = first - half;
    let c = first - second - half - 0.5 * rl * (r + rh);
    let z = r * r;
    let rest = (1. / 3. - r * 0.25)
        + z * ((0.2 - r * (1. / 6.)) + z * ((1. / 7. - r * 0.125) + z * (1. / 9.)));
    let lows = a + b + c + r * z * rest;
    let y = second + lows;
    (y, second - y + lows)
}
/// What the logarithm of a number is that has none that is worked out.
#[cold]
fn no_logarithm(x: f64) -> f64 {
    if x == 0. {
        f64::NEG_INFINITY
    } else if x < 0. {
        f64::NAN
    } else {
        x
    }
}
/// `ln_parts` for any positive number, or its only result.
#[inline(always)]
fn ln_any(x: f64) -> Result<(f64, f64), f64> {
    if (f64::MIN_POSITIVE..f64::INFINITY).contains(&x) {
        Ok(ln_parts(x, 0))
    } else if x > 0. && x < 1. {
        Ok(ln_parts(x * two_to(54), -54))
    } else {
        Err(no_logarithm(x))
    }
}
#[inline]
fn ln(x: f64) -> f64 {
    ln_any(x).map_or_else(|y| y, |y| y.0)
}
/// Logarithm to another base, given one over the logarithm of that.
#[inline(always)]
fn ln_times(x: f64, high: f64, low: f64) -> f64 {
    match ln_any(x) {
        Ok((a, b)) => {
            let (p, q) = product(a, high);
            p + (q + (a * low + b * high))
        }
        Err(y) => y,
    }
}
#[inline]
fn log2(x: f64) -> f64 {
    ln_times(x, PER_LN2_HIGH, PER_LN2_LOW)
}
#[inline]
fn log10(x: f64) -> f64 {
    ln_times(x, PER_LN10_HIGH, PER_LN10_LOW)
}
#[inline]
fn ln_1p(x: f64) -> f64 {
    if x.abs() < 1e-17 {
        return x;
    }
    let u = 1. + x;
    match ln_any(u) {
        Ok((a, b)) if x < 1e17 => {
            // What the sum has lost.
            let c = if x < 1. { x - (u - 1.) } else { 1. - (u - x) };
            a + (b + c / u)
        }
        Ok((a, _)) => a,
        Err(y) => y,
    }
}
#[inline]
fn asinh(x: f64) -> f64 {
    let a = x.abs();
    let y = if a == 0. || !a.is_finite() {
        a
    } else if a > 1e17 {
        ln(a) + std::f64::consts::LN_2
    } else {
        ln_1p(a + a * a / (1. + (1. + a * a).sqrt()))
    };
    y.copysign(x)
}

/// Powers with a zero, a number without end or none at all.
#[cold]
fn odd_power(x: f64, y: f64) -> f64 {
    if y == 0. || x == 1. {
        return 1.;
    }
    if x.is_nan() || y.is_nan() {
        return f64::NAN;
    }
    let a = x.abs();
    if y.is_infinite() {
        return match (a == 1., (a > 1.) == (y > 0.)) {
            (true, _) => 1.,
            (_, true) => f64::INFINITY,
            _ => 0.,
        };
    }
    let size = if (a == 0.) == (y > 0.) {
        0.
    } else {
        f64::INFINITY
    };
    if x.is_sign_negative() && whole_power(y) == Some(true) {
        -size
    } else {
        size
    }
}
/// Whether a power is odd. None if it is not a whole number.
fn whole_power(y: f64) -> Option<bool> {
    let a = y.abs();
    if a >= 9007199254740992. {
        return Some(false);
    }
    let n = a as u64;
    (n as f64 == a).then_some(n & 1 == 1)
}
/// The size a power is worked out from and its sign, or its only result.
#[inline(always)]
fn power_of(x: f64, y: f64) -> Result<(f64, bool), f64> {
    if x > 0. && x < f64::INFINITY && y.is_finite() && y != 0. {
        return Ok((x, false));
    }
    if x < 0. && x.is_finite() && y.is_finite() && y != 0. {
        return whole_power(y).map(|odd| (-x, odd)).ok_or(f64::NAN);
    }
    Err(odd_power(x, y))
}
#[inline]
fn powf(x: f64, y: f64) -> f64 {
    let (x, minus) = match power_of(x, y) {
        Ok(v) => v,
        Err(v) => return v,
    };
    let size = raised(ln_any(x).unwrap_or_else(|v| (v, 0.)), y);
    if minus {
        -size
    } else {
        size
    }
}
/// The power of a number whose logarithm is known in two parts.
#[inline(always)]
fn raised((a, b): (f64, f64), y: f64) -> f64 {
    // Beyond that, every number but one gives zero or no end, and closer to
    // zero gives one. The products below stay within bounds.
    let y = y.clamp(-1e20, 1e20);
    let (p, q) = product(a, y);
    exp_sum(p, q + b * y)
}
/// A positive number for many powers, whose logarithm is worked out once.
pub struct Base(f64, (f64, f64));
impl Base {
    pub fn new(base: f64) -> Self {
        Self(base, ln_any(base).unwrap_or_else(|v| (v, 0.)))
    }
    /// The bits of `base.xpowf(y)`.
    #[inline]
    pub fn to(&self, y: f64) -> f64 {
        match power_of(self.0, y) {
            Ok(_) => raised(self.1, y),
            Err(v) => v,
        }
    }
}

// ---------------------------------------------------------------- angles

/// x less quarter turns: how many (the last two bits count), and what is left
/// in two parts, up to an eighth of a turn either way.
#[inline(always)]
fn turned(x: f64) -> (i64, f64, f64) {
    if x.abs() <= std::f64::consts::FRAC_PI_4 {
        return (0, x, 0.);
    }
    if x.abs() < 1e6 {
        let (kd, k) = whole(x * PER_HALF_PI);
        let [a, b, c, d] = HALF_PIS;
        let (r, e) = sum(x - kd * a, -kd * b);
        let (r, f) = sum(r, -kd * c);
        let low = e + f - kd * d;
        let y = r + low;
        return (k, y, r - y + low);
    }
    turned_far(x)
}
/// The same for angles of thousands of turns, with as many digits of pi as it
/// takes.
#[cold]
fn turned_far(x: f64) -> (i64, f64, f64) {
    if !x.is_finite() {
        return (0, f64::NAN, 0.);
    }
    let bits = x.to_bits();
    let m = bits & ((1 << 52) - 1) | 1 << 52;
    let e = (bits >> 52 & 0x7ff) as i64 - 1075;
    // Digits before this one stand for whole turns.
    let first = e - 2;
    let digit = |word: i64| match usize::try_from(word) {
        Ok(w) => TWO_PER_PI.get(w).copied().unwrap_or(0),
        Err(_) => 0,
    };
    let (word, by) = (first.div_euclid(64), first.rem_euclid(64) as u32);
    let window = |i: i64| {
        let two = (digit(word + i) as u128) << 64 | digit(word + i + 1) as u128;
        (two << by >> 64) as u64
    };
    // m times three words, without what goes over.
    let low = m as u128 * window(2) as u128;
    let mid = m as u128 * window(1) as u128 + (low >> 64);
    let high = m.wrapping_mul(window(0)).wrapping_add((mid >> 64) as u64);
    let all = [high, mid as u64, low as u64];
    let mut k = (high >> 62) as i64;
    // The part behind the point, 128 bits of it.
    let part = (all[0] as u128) << 66 | (all[1] as u128) << 2 | (all[2] >> 62) as u128;
    let over = part >> 127 == 1;
    let part = if over { part.wrapping_neg() } else { part };
    k += i64::from(over);
    let a = part as f64;
    let b = part.wrapping_sub(a as u128) as i128 as f64;
    let (a, b) = (a * two_to(-128), b * two_to(-128));
    let (p, q) = product(a, HALF_PI_HIGH);
    let q = q + (a * HALF_PI_LOW + b * HALF_PI_HIGH);
    let y = p + q;
    let left = p - y + q;
    match (over, x < 0.) {
        (false, false) => (k, y, left),
        (true, false) => (k, -y, -left),
        (false, true) => (-k, -y, -left),
        (true, true) => (-k, y, left),
    }
}
/// Sine of x + y, up to an eighth of a turn.
#[inline(always)]
fn sin_near(x: f64, y: f64) -> f64 {
    let z = x * x;
    let w = z * z;
    let v = z * x;
    let [a, b, c, d, e, f, g] = SINE;
    let r = (b + z * c) + w * ((d + z * e) + w * (f + z * g));
    x - ((z * (0.5 * y - v * r) - y) - v * a)
}
/// Cosine of x + y, up to an eighth of a turn.
#[inline(always)]
fn cos_near(x: f64, y: f64) -> f64 {
    let z = x * x;
    let w = z * z;
    let [a, b, c, d, e, f, g] = COSINE;
    let r = (a + z * b) + w * ((c + z * d) + w * ((e + z * f) + w * g));
    let half = 0.5 * z;
    let v = 1. - half;
    v + (((1. - v) - half) + (w * r - x * y))
}
/// Puts sine and cosine into the quarter where they belong.
#[inline(always)]
fn quarter(k: i64, s: f64, c: f64) -> (f64, f64) {
    match k & 3 {
        0 => (s, c),
        1 => (c, -s),
        2 => (-s, -c),
        _ => (-c, s),
    }
}
#[inline]
fn sin(x: f64) -> f64 {
    let (k, a, b) = turned(x);
    let y = if k & 1 == 0 {
        sin_near(a, b)
    } else {
        cos_near(a, b)
    };
    if k & 2 == 0 {
        y
    } else {
        -y
    }
}
#[inline]
fn cos(x: f64) -> f64 {
    let (k, a, b) = turned(x);
    let y = if k & 1 == 0 {
        cos_near(a, b)
    } else {
        sin_near(a, b)
    };
    if (k + 1) & 2 == 0 {
        y
    } else {
        -y
    }
}
#[inline]
fn sin_cos(x: f64) -> (f64, f64) {
    let (k, a, b) = turned(x);
    quarter(k, sin_near(a, b), cos_near(a, b))
}
#[inline]
fn tan(x: f64) -> f64 {
    let (k, a, b) = turned(x);
    let (s, c) = (sin_near(a, b), cos_near(a, b));
    if k & 1 == 0 {
        s / c
    } else {
        -c / s
    }
}
/// Angle and what it lacks, for any x from zero up.
#[inline(always)]
fn atan_parts(x: f64) -> (f64, f64) {
    let (corner, x) = if x < 0.4375 {
        ([0., 0.], x)
    } else if x < 0.6875 {
        (CORNERS[0], (2. * x - 1.) / (2. + x))
    } else if x < 1.1875 {
        (CORNERS[1], (x - 1.) / (x + 1.))
    } else if x < 2.4375 {
        (CORNERS[2], (x - 1.5) / (1. + 1.5 * x))
    } else {
        (CORNERS[3], -1. / x)
    };
    let z = x * x;
    let w = z * z;
    let q = w * w;
    let [a, b, c, d, e, f, g, h, i, j, k, l] = ARCTAN;
    let r = ((a + z * b) + w * (c + z * d))
        + q * (((e + z * f) + w * (g + z * h)) + q * ((i + z * j) + w * (k + z * l)));
    let (high, low) = sum(corner[0], x);
    (high, low + (corner[1] + x * z * r))
}
#[inline]
fn atan(x: f64) -> f64 {
    let (a, b) = atan_parts(x.abs());
    (a + b).copysign(x)
}
#[inline]
fn atan2(y: f64, x: f64) -> f64 {
    let (a, b) = (y.abs(), x.abs());
    if a.is_nan() || b.is_nan() {
        return f64::NAN;
    }
    // Zero over zero, and no end over no end, have an answer too.
    let ratio = if a == b && (a == 0. || a.is_infinite()) {
        f64::from(u8::from(a > 0.))
    } else {
        a / b
    };
    let (high, low) = atan_parts(ratio);
    let angle = if x.is_sign_negative() {
        2. * HALF_PI_HIGH - (high + (low - 2. * HALF_PI_LOW))
    } else {
        high + low
    };
    angle.copysign(y)
}

// ---------------------------------------------------------------- roots

#[inline]
fn hypot(x: f64, y: f64) -> f64 {
    let (x, y) = (x.abs(), y.abs());
    if x.is_infinite() || y.is_infinite() {
        return f64::INFINITY;
    }
    let (a, b) = if x < y { (y, x) } else { (x, y) };
    if b == 0. || a * 1e-17 > b {
        return a + b;
    }
    let by = if a > 1e150 {
        two_to(-600)
    } else if b < 1e-130 {
        two_to(600)
    } else {
        1.
    };
    let ((p, q), (r, s)) = (product(a * by, a * by), product(b * by, b * by));
    (p + (r + (q + s))).sqrt() / by
}
#[inline]
fn cbrt(x: f64) -> f64 {
    if x == 0. || !x.is_finite() {
        return x;
    }
    let (a, by) = if x.abs() < 1e-290 {
        (x.abs() * two_to(300), two_to(-100))
    } else {
        (x.abs(), 1.)
    };
    let y = exp(ln(a) / 3.);
    // One step of Newton's, with the cube to twice the digits.
    let (s, t) = product(y, y);
    let (p, q) = product(s, y);
    let y = y - ((p - a) + (q + t * y)) / (3. * s);
    (y * by).copysign(x)
}

// ---------------------------------------------------------------- single

/// Less a power of two and a place in `LOGS`, a single number is known without
/// rounding, so these need no second part. Good to 44 bits.
#[inline(always)]
fn ln_short(x: f64) -> f64 {
    let (k, place, bits) = taken_apart(x.to_bits());
    let [by, high, low] = LOGS[place];
    let r = f64::from_bits(bits) * by - 1.;
    let z = r * r;
    let rest = z * ((r * (1. / 3.) - 0.5) + z * ((r * 0.2 - 0.25) - z * (1. / 6.)));
    (k as f64 * std::f64::consts::LN_2 + (high + low)) + (r + rest)
}
#[inline(always)]
fn ln_of(x: f32) -> f64 {
    if x > 0. && x < f32::INFINITY {
        ln_short(x as f64)
    } else {
        no_logarithm(x as f64)
    }
}
/// Two to t/128, for single precision.
#[inline(always)]
fn steps(t: f64) -> f64 {
    let (kd, k) = whole(t);
    let r = (t - kd) * (std::f64::consts::LN_2 / 128.);
    let more = r + r * r * (0.5 + r * (1. / 6.));
    let high = POWERS[(k & 127) as usize][0] * two_to(k >> 7);
    high + high * more
}
/// Beyond that many steps, single numbers have ended.
const STEPS_SHORT: f64 = 128. * 160.;
/// `steps` for whatever comes.
#[inline(always)]
fn steps_any(t: f64) -> f32 {
    if t.abs() < STEPS_SHORT {
        steps(t) as f32
    } else if t.is_nan() {
        f32::NAN
    } else if t > 0. {
        f32::INFINITY
    } else {
        0.
    }
}
/// Logarithm to the base of two for `xpowf`, good to 37 bits.
#[inline(always)]
fn octaves(x: f64) -> f64 {
    const PER: f64 = std::f64::consts::LOG2_E;
    let (k, place, bits) = taken_apart(x.to_bits());
    let [by, whole] = OCTAVES[place];
    let r = f64::from_bits(bits) * by - 1.;
    let z = r * r;
    let rest = (r * (PER / 3.) - PER / 2.) + z * (r * (PER / 5.) - PER / 4.);
    (k as f64 + whole) + (r * PER + z * rest)
}
/// Two to t.
#[inline(always)]
fn octaves_up(t: f64) -> f64 {
    const LN: f64 = std::f64::consts::LN_2;
    const SHIFT: f64 = WHOLE / 128.;
    let moved = t + SHIFT;
    let r = t - (moved - SHIFT);
    let k = moved.to_bits().wrapping_sub(SHIFT.to_bits()) as i64;
    let more = r * (LN + r * (LN * LN / 2. + r * (LN * LN * LN / 6.)));
    let high = POWERS[(k & 127) as usize][0] * two_to(k >> 7);
    high + high * more
}
/// Powers of what is not above zero, and those that have no end.
#[cold]
fn powf_odd(x: f32, y: f32) -> f32 {
    match power_of(x as f64, y as f64) {
        Ok((x, minus)) => {
            let t = octaves(x) * y as f64;
            let size = if t.abs() < 160. {
                octaves_up(t) as f32
            } else if t > 0. {
                f32::INFINITY
            } else {
                0.
            };
            if minus {
                -size
            } else {
                size
            }
        }
        Err(v) => v as f32,
    }
}
#[inline(always)]
fn exp_m1_short(x: f64) -> f64 {
    let (kd, k) = whole(x * STEPS_PER_E);
    let more = grown_short((x - kd * STEP_HIGH) - kd * STEP_LOW);
    let high = POWERS[(k & 127) as usize][0] * two_to(k >> 7);
    (high - 1.) + high * more
}
#[inline(always)]
fn turned_short(x: f64) -> (i64, f64) {
    if x.abs() < 1e6 {
        let (kd, k) = whole(x * PER_HALF_PI);
        let [a, b, ..] = HALF_PIS;
        (k, (x - kd * a) - kd * b)
    } else {
        let (k, a, b) = turned_far(x);
        (k, a + b)
    }
}
#[inline(always)]
fn sin_short(x: f64) -> f64 {
    let z = x * x;
    let w = z * z;
    let [a, b, c, d, e] = SINE_SHORT;
    x * (1. + z * ((a + z * b) + w * ((c + z * d) + w * e)))
}
#[inline(always)]
fn cos_short(x: f64) -> f64 {
    let z = x * x;
    let w = z * z;
    let [a, b, c, d, e] = COSINE_SHORT;
    (1. - 0.5 * z) + w * ((a + z * b) + w * ((c + z * d) + w * e))
}

impl Exact for f32 {
    #[inline]
    fn xsin(self) -> f32 {
        let (k, x) = turned_short(self as f64);
        let y = if k & 1 == 0 {
            sin_short(x)
        } else {
            cos_short(x)
        };
        (if k & 2 == 0 { y } else { -y }) as f32
    }
    #[inline]
    fn xcos(self) -> f32 {
        let (k, x) = turned_short(self as f64);
        let y = if k & 1 == 0 {
            cos_short(x)
        } else {
            sin_short(x)
        };
        (if (k + 1) & 2 == 0 { y } else { -y }) as f32
    }
    #[inline]
    fn xsin_cos(self) -> (f32, f32) {
        let (k, x) = turned_short(self as f64);
        let (s, c) = quarter(k, sin_short(x), cos_short(x));
        (s as f32, c as f32)
    }
    #[inline]
    fn xtan(self) -> f32 {
        let (k, x) = turned_short(self as f64);
        let (s, c) = (sin_short(x), cos_short(x));
        (if k & 1 == 0 { s / c } else { -c / s }) as f32
    }
    #[inline]
    fn xatan(self) -> f32 {
        atan(self as f64) as f32
    }
    #[inline]
    fn xatan2(self, x: f32) -> f32 {
        atan2(self as f64, x as f64) as f32
    }
    #[inline]
    fn xexp(self) -> f32 {
        steps_any(self as f64 * STEPS_PER_E)
    }
    #[inline]
    fn xexp2(self) -> f32 {
        steps_any(self as f64 * 128.)
    }
    #[inline]
    fn xexp_m1(self) -> f32 {
        if self.abs() > 1e-9 && self.abs() < 80. {
            exp_m1_short(self as f64) as f32
        } else {
            exp_m1(self as f64) as f32
        }
    }
    #[inline]
    fn xln(self) -> f32 {
        ln_of(self) as f32
    }
    #[inline]
    fn xln_1p(self) -> f32 {
        // One more than it is known without rounding there.
        if self.abs() > 1e-4 && self > -1. && self < 1e9 {
            return ln_short(1. + self as f64) as f32;
        }
        ln_1p(self as f64) as f32
    }
    #[inline]
    fn xlog2(self) -> f32 {
        (ln_of(self) * PER_LN2_HIGH) as f32
    }
    #[inline]
    fn xlog10(self) -> f32 {
        (ln_of(self) * PER_LN10_HIGH) as f32
    }
    #[inline]
    fn xlog(self, base: f32) -> f32 {
        self.xln() / base.xln()
    }
    #[inline]
    fn xpowf(self, y: f32) -> f32 {
        // Positive, normal and with an end, by one look at the bits.
        if self.to_bits().wrapping_sub(0x0080_0000) < 0x7f00_0000 {
            let t = octaves(self as f64) * y as f64;
            if t.abs() < 160. {
                return octaves_up(t) as f32;
            }
        }
        powf_odd(self, y)
    }
    #[inline]
    fn xtanh(self) -> f32 {
        // Saturators spend most of their time here, so no division.
        let a = self.abs() as f64;
        if a >= 9.1 {
            return 1f32.copysign(self);
        }
        if self.is_nan() {
            return self;
        }
        let (kd, k) = whole(a * 16.);
        let x = a - kd * (1. / 16.);
        let [c, d, e, f, g, h, i] = BENDS[k as usize];
        let z = x * x;
        let y = (c + x * d) + z * ((e + x * f) + z * ((g + x * h) + z * i));
        (y as f32).copysign(self)
    }
    #[inline]
    fn xasinh(self) -> f32 {
        let a = self.abs() as f64;
        let y = if a < 0.01 {
            let z = a * a;
            a * (1. - z * (1. / 6. - z * (3. / 40. - z * (15. / 336.))))
        } else if a < 1e18 {
            ln_short(a + (a * a + 1.).sqrt())
        } else {
            asinh(a)
        };
        (y as f32).copysign(self)
    }
    #[inline]
    fn xcbrt(self) -> f32 {
        if self == 0. || !self.is_finite() {
            return self;
        }
        let a = self.abs() as f64;
        // One over the root to a thirtieth, from a third of the exponent. Each
        // step takes its error to the fifth and the fourth power. No division.
        let y = f64::from_bits(0x553e_f0ff_289d_d796 - a.to_bits() / 3);
        let h = 1. - a * y * y * y;
        let series = 1. / 3. + h * (2. / 9. + h * (14. / 81. + h * (35. / 243.)));
        let y = y + y * h * series;
        let h = 1. - a * y * y * y;
        let y = y + y * h * (1. / 3. + h * (2. / 9. + h * (14. / 81.)));
        ((a * y * y) as f32).copysign(self)
    }
    #[inline]
    fn xhypot(self, y: f32) -> f32 {
        if self.is_infinite() || y.is_infinite() {
            return f32::INFINITY;
        }
        let (x, y) = (self as f64, y as f64);
        (x * x + y * y).sqrt() as f32
    }
}
impl Exact for f64 {
    #[inline]
    fn xsin(self) -> f64 {
        sin(self)
    }
    #[inline]
    fn xcos(self) -> f64 {
        cos(self)
    }
    #[inline]
    fn xsin_cos(self) -> (f64, f64) {
        sin_cos(self)
    }
    #[inline]
    fn xtan(self) -> f64 {
        tan(self)
    }
    #[inline]
    fn xatan(self) -> f64 {
        atan(self)
    }
    #[inline]
    fn xatan2(self, x: f64) -> f64 {
        atan2(self, x)
    }
    #[inline]
    fn xexp(self) -> f64 {
        exp(self)
    }
    #[inline]
    fn xexp2(self) -> f64 {
        exp2(self)
    }
    #[inline]
    fn xexp_m1(self) -> f64 {
        exp_m1(self)
    }
    #[inline]
    fn xln(self) -> f64 {
        ln(self)
    }
    #[inline]
    fn xln_1p(self) -> f64 {
        ln_1p(self)
    }
    #[inline]
    fn xlog2(self) -> f64 {
        log2(self)
    }
    #[inline]
    fn xlog10(self) -> f64 {
        log10(self)
    }
    #[inline]
    fn xlog(self, base: f64) -> f64 {
        ln(self) / ln(base)
    }
    #[inline]
    fn xpowf(self, y: f64) -> f64 {
        powf(self, y)
    }
    #[inline]
    fn xtanh(self) -> f64 {
        tanh(self)
    }
    #[inline]
    fn xasinh(self) -> f64 {
        asinh(self)
    }
    #[inline]
    fn xcbrt(self) -> f64 {
        cbrt(self)
    }
    #[inline]
    fn xhypot(self, y: f64) -> f64 {
        hypot(self, y)
    }
}

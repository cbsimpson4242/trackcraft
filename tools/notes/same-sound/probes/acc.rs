// Largest and usual error of the exact functions against MPFR, and time against the system library.
#[allow(dead_code)]
mod exact;
use exact::Exact;
use std::ffi::c_int;
use std::hint::black_box as bb;
#[repr(C)] struct M { prec: i64, sign: c_int, exp: i64, d: *mut u64 }
type F1 = unsafe extern "C" fn(*mut M, *const M, c_int) -> c_int;
type F2 = unsafe extern "C" fn(*mut M, *const M, *const M, c_int) -> c_int;
#[link(name = "mpfr")]
extern "C" {
    fn mpfr_init2(x: *mut M, p: i64);
    fn mpfr_set_d(x: *mut M, d: f64, r: c_int) -> c_int;
    fn mpfr_get_d(x: *const M, r: c_int) -> f64;
    fn mpfr_sub_d(x: *mut M, a: *const M, d: f64, r: c_int) -> c_int;
    fn mpfr_sin(a: *mut M, b: *const M, r: c_int) -> c_int; fn mpfr_cos(a: *mut M, b: *const M, r: c_int) -> c_int;
    fn mpfr_tan(a: *mut M, b: *const M, r: c_int) -> c_int; fn mpfr_atan(a: *mut M, b: *const M, r: c_int) -> c_int;
    fn mpfr_exp(a: *mut M, b: *const M, r: c_int) -> c_int; fn mpfr_exp2(a: *mut M, b: *const M, r: c_int) -> c_int;
    fn mpfr_expm1(a: *mut M, b: *const M, r: c_int) -> c_int; fn mpfr_log(a: *mut M, b: *const M, r: c_int) -> c_int;
    fn mpfr_log1p(a: *mut M, b: *const M, r: c_int) -> c_int; fn mpfr_log2(a: *mut M, b: *const M, r: c_int) -> c_int;
    fn mpfr_log10(a: *mut M, b: *const M, r: c_int) -> c_int; fn mpfr_tanh(a: *mut M, b: *const M, r: c_int) -> c_int;
    fn mpfr_asinh(a: *mut M, b: *const M, r: c_int) -> c_int; fn mpfr_cbrt(a: *mut M, b: *const M, r: c_int) -> c_int;
    fn mpfr_pow(a: *mut M, b: *const M, c: *const M, r: c_int) -> c_int; fn mpfr_atan2(a: *mut M, b: *const M, c: *const M, r: c_int) -> c_int;
    fn mpfr_hypot(a: *mut M, b: *const M, c: *const M, r: c_int) -> c_int;
}
struct Dice(u64);
impl Dice { fn u(&mut self) -> f64 { self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (self.0 >> 11) as f64 / 9007199254740992. } }
fn ulp64(y: f64) -> f64 { let a = y.abs().max(f64::MIN_POSITIVE); f64::from_bits(a.to_bits() + 1) - a }
fn ulp32(y: f64) -> f64 { let a = (y.abs() as f32).max(f32::MIN_POSITIVE); (f32::from_bits(a.to_bits() + 1) - a) as f64 }
unsafe fn m(p: i64) -> M { let mut x = std::mem::zeroed(); mpfr_init2(&mut x, p); x }
enum R { A(F1), B(F2) }
fn main() { unsafe {
    let n: usize = std::env::args().nth(1).map_or(300_000, |x| x.parse().unwrap());
    let (mut a, mut b, mut r) = (m(60), m(60), m(200));
    let wide = |d: &mut Dice, lo: f64, hi: f64| lo + (hi - lo) * d.u();
    let logw = |d: &mut Dice, lo: f64, hi: f64| { let s = if d.u() < 0.5 { -1. } else { 1. }; s * (lo.ln() + (hi.ln() - lo.ln()) * d.u()).exp() };
    println!("{:<30}{:>10}{:>10} | {:>10}{:>10}   not nearest: own, library", "function and range", "f64 own", "library", "f32 own", "library");
    macro_rules! go { ($name:expr, $r:expr, $x:expr, $y:expr, $own:ident, $lib:ident) => {{
        let mut d = Dice(7); let (mut e, mut n64, mut n32) = ([0f64; 4], [0u32; 2], [0u32; 2]);
        for _ in 0..n {
            let x: f64 = $x(&mut d); let y: f64 = $y(&mut d);
            for single in [false, true] {
                let (x, y) = if single { (x as f32 as f64, y as f32 as f64) } else { (x, y) };
                mpfr_set_d(&mut a, x, 0); mpfr_set_d(&mut b, y, 0);
                match $r { R::A(f) => { f(&mut r, &a, 0); } R::B(f) => { f(&mut r, &a, &b, 0); } }
                let near = mpfr_get_d(&r, 0);
                if !near.is_finite() || near == 0. { continue }
                let got = if single { [$own(x as f32, y as f32) as f64, $lib(x as f32, y as f32) as f64] } else { [$own(x, y), $lib(x, y)] };
                if single && (near.abs() > 3.4e38 || near.abs() < 1.2e-38) { continue }
                for (i, g) in got.into_iter().enumerate() {
                    let mut t = m2(); mpfr_sub_d(&mut t, &r, g, 0);
                    let off = (mpfr_get_d(&t, 0) / if single { ulp32(near) } else { ulp64(near) }).abs();
                    let k = i + 2 * single as usize; if !(off <= e[k]) { e[k] = off }
                    if off > 0.5 { if single { n32[i] += 1 } else { n64[i] += 1 } }
                }
            }
        }
        println!("{:<30}{:>10.4}{:>10.4} | {:>10.4}{:>10.4}   {:?} {:?}", $name, e[0], e[1], e[2], e[3], n64, n32);
    }}; }
    let zero = |_: &mut Dice| 0.;
    trait Lib: Exact { fn ln_(self)->Self; }
    macro_rules! f { ($n:ident, $o:ident, $l:ident) => { #[allow(non_camel_case_types)] trait $n { fn own(self, y: Self) -> Self; fn lib(self, y: Self) -> Self; }
        impl $n for f32 { fn own(self, _: f32) -> f32 { self.$o() } fn lib(self, _: f32) -> f32 { self.$l() } }
        impl $n for f64 { fn own(self, _: f64) -> f64 { self.$o() } fn lib(self, _: f64) -> f64 { self.$l() } } } }
    macro_rules! g { ($n:ident, $o:ident, $l:ident) => { #[allow(non_camel_case_types)] trait $n { fn own(self, y: Self) -> Self; fn lib(self, y: Self) -> Self; }
        impl $n for f32 { fn own(self, y: f32) -> f32 { self.$o(y) } fn lib(self, y: f32) -> f32 { self.$l(y) } }
        impl $n for f64 { fn own(self, y: f64) -> f64 { self.$o(y) } fn lib(self, y: f64) -> f64 { self.$l(y) } } } }
    f!(S, xsin, sin); f!(C, xcos, cos); f!(T, xtan, tan); f!(AT, xatan, atan); f!(E, xexp, exp); f!(E2, xexp2, exp2); f!(EM, xexp_m1, exp_m1);
    f!(L, xln, ln); f!(L1, xln_1p, ln_1p); f!(LT, xlog2, log2); f!(LD, xlog10, log10); f!(TH, xtanh, tanh); f!(AS, xasinh, asinh); f!(CB, xcbrt, cbrt);
    g!(P, xpowf, powf); g!(A2, xatan2, atan2); g!(H, xhypot, hypot);
    let only = std::env::args().nth(2); macro_rules! run { ($t:ident, $mp:ident, $label:expr, $x:expr, $y:expr, $k:ident) => { if only.as_ref().map_or(true, |o| o.split(',').any(|o| $label.starts_with(o))) {
        trait D { fn o(self, y: Self) -> Self; fn l(self, y: Self) -> Self; }
        impl D for f32 { fn o(self, y: f32) -> f32 { $t::own(self, y) } fn l(self, y: f32) -> f32 { $t::lib(self, y) } }
        impl D for f64 { fn o(self, y: f64) -> f64 { $t::own(self, y) } fn l(self, y: f64) -> f64 { $t::lib(self, y) } }
        fn o<X: D>(x: X, y: X) -> X { x.o(y) } fn l<X: D>(x: X, y: X) -> X { x.l(y) }
        go!($label, R::$k($mp), $x, $y, o, l);
        // Time, one after the other.
        let mut d = Dice(3); let xs: Vec<(f64, f64)> = (0..4096).map(|_| ($x(&mut d), $y(&mut d))).collect();
        let xf: Vec<(f32, f32)> = xs.iter().map(|v| (v.0 as f32, v.1 as f32)).collect();
        macro_rules! time { ($v:expr, $f:ident) => {{ let mut best = f64::MAX; for _ in 0..60 { let t = std::time::Instant::now(); for v in $v.iter() { bb($f(bb(v.0), bb(v.1))); } best = best.min(t.elapsed().as_secs_f64()); } best * 1e9 / 4096. }} }
        println!("{:<30}{:>10.1}{:>10.1} | {:>10.1}{:>10.1}   ns", "", time!(xs, o), time!(xs, l), time!(xf, o), time!(xf, l));
    }} }
    run!(S, mpfr_sin, "sin -40..40", |d: &mut Dice| wide(d, -40., 40.), zero, A);
    run!(S, mpfr_sin, "sin to 1e6", |d: &mut Dice| logw(d, 1e-9, 1e6), zero, A);
    run!(S, mpfr_sin, "sin 1e6 to 1e300", |d: &mut Dice| logw(d, 1e6, 1e300), zero, A);
    run!(C, mpfr_cos, "cos -40..40", |d: &mut Dice| wide(d, -40., 40.), zero, A);
    run!(C, mpfr_cos, "cos to 1e6", |d: &mut Dice| logw(d, 1e-9, 1e6), zero, A);
    run!(T, mpfr_tan, "tan 0..1.57", |d: &mut Dice| wide(d, 0., 1.57), zero, A);
    run!(T, mpfr_tan, "tan to 1e6", |d: &mut Dice| logw(d, 1e-9, 1e6), zero, A);
    run!(AT, mpfr_atan, "atan to 1e6", |d: &mut Dice| logw(d, 1e-6, 1e6), zero, A);
    run!(E, mpfr_exp, "exp -700..700", |d: &mut Dice| wide(d, -700., 700.), zero, A);
    run!(E, mpfr_exp, "exp -20..5", |d: &mut Dice| wide(d, -20., 5.), zero, A);
    run!(E2, mpfr_exp2, "exp2 -1000..1000", |d: &mut Dice| wide(d, -1000., 1000.), zero, A);
    run!(E2, mpfr_exp2, "exp2 -10..10", |d: &mut Dice| wide(d, -10., 10.), zero, A);
    run!(EM, mpfr_expm1, "exp_m1 to 700", |d: &mut Dice| logw(d, 1e-9, 700.), zero, A);
    run!(EM, mpfr_expm1, "exp_m1 -3..3", |d: &mut Dice| wide(d, -3., 3.), zero, A);
    run!(L, mpfr_log, "ln 1e-300..1e300", |d: &mut Dice| logw(d, 1e-300, 1e300).abs(), zero, A);
    run!(L, mpfr_log, "ln 0.5..2", |d: &mut Dice| wide(d, 0.5, 2.), zero, A);
    run!(L, mpfr_log, "ln 0.99..1.01", |d: &mut Dice| wide(d, 0.99, 1.01), zero, A);
    run!(L1, mpfr_log1p, "ln_1p to 1e6", |d: &mut Dice| logw(d, 1e-12, 1e6).max(-0.99), zero, A);
    run!(L1, mpfr_log1p, "ln_1p -0.9..3", |d: &mut Dice| wide(d, -0.9, 3.), zero, A);
    run!(LT, mpfr_log2, "log2 1e-300..1e300", |d: &mut Dice| logw(d, 1e-300, 1e300).abs(), zero, A);
    run!(LT, mpfr_log2, "log2 0.5..2", |d: &mut Dice| wide(d, 0.5, 2.), zero, A);
    run!(LD, mpfr_log10, "log10 1e-300..1e300", |d: &mut Dice| logw(d, 1e-300, 1e300).abs(), zero, A);
    run!(LD, mpfr_log10, "log10 0.5..2", |d: &mut Dice| wide(d, 0.5, 2.), zero, A);
    run!(TH, mpfr_tanh, "tanh -25..25", |d: &mut Dice| wide(d, -25., 25.), zero, A);
    run!(TH, mpfr_tanh, "tanh to 1", |d: &mut Dice| logw(d, 1e-9, 1.), zero, A);
    run!(AS, mpfr_asinh, "asinh to 1e6", |d: &mut Dice| logw(d, 1e-9, 1e6), zero, A);
    run!(CB, mpfr_cbrt, "cbrt to 1e300", |d: &mut Dice| logw(d, 1e-300, 1e300), zero, A);
    run!(P, mpfr_pow, "powf 1e-6..1e6, -3..3", |d: &mut Dice| logw(d, 1e-6, 1e6).abs(), |d: &mut Dice| wide(d, -3., 3.), B);
    run!(P, mpfr_pow, "powf wide", |d: &mut Dice| logw(d, 1e-100, 1e100).abs(), |d: &mut Dice| wide(d, -3., 3.), B);
    run!(P, mpfr_pow, "powf 0.9..1.1, to 5000", |d: &mut Dice| wide(d, 0.9, 1.1), |d: &mut Dice| wide(d, -5000., 5000.), B);
    run!(P, mpfr_pow, "powf 10, -6..6", |_: &mut Dice| 10., |d: &mut Dice| wide(d, -6., 6.), B);
    run!(A2, mpfr_atan2, "atan2", |d: &mut Dice| logw(d, 1e-3, 1e3), |d: &mut Dice| logw(d, 1e-3, 1e3), B);
    run!(H, mpfr_hypot, "hypot", |d: &mut Dice| logw(d, 1e-3, 1e3), |d: &mut Dice| logw(d, 1e-3, 1e3), B);
    // Corners.
    let odd = [0., -0., 1., -1., 0.5, 2., 3., -3., 2.5, 1e300, 1e-310, f64::INFINITY, f64::NEG_INFINITY, f64::NAN, 1024., -1080., 5e-324, 710., -746.];
    let same = |n: &str, a: f64, b: f64, x: f64, y: f64| if a.to_bits() != b.to_bits() && !(a.is_nan() && b.is_nan()) && !((a - b).abs() <= b.abs() * 1e-15) { println!("corner {n}({x:?},{y:?}): {a:?} library {b:?}") };
    for x in odd {
        same("sin", x.xsin(), x.sin(), x, 0.); same("cos", x.xcos(), x.cos(), x, 0.); same("tan", x.xtan(), x.tan(), x, 0.); same("atan", x.xatan(), x.atan(), x, 0.);
        same("exp", x.xexp(), x.exp(), x, 0.); same("exp2", x.xexp2(), x.exp2(), x, 0.); same("exp_m1", x.xexp_m1(), x.exp_m1(), x, 0.); same("ln", x.xln(), x.ln(), x, 0.);
        same("ln_1p", x.xln_1p(), x.ln_1p(), x, 0.); same("log2", x.xlog2(), x.log2(), x, 0.); same("log10", x.xlog10(), x.log10(), x, 0.); same("tanh", x.xtanh(), x.tanh(), x, 0.);
        same("asinh", x.xasinh(), x.asinh(), x, 0.); same("cbrt", x.xcbrt(), x.cbrt(), x, 0.);
        let s = x as f32; let t = |n: &str, a: f32, b: f32| if a.to_bits() != b.to_bits() && !(a.is_nan() && b.is_nan()) && !((a - b).abs() <= b.abs() * 1e-7) { println!("corner f32 {n}({s:?}): {a:?} library {b:?}") };
        t("sin", s.xsin(), s.sin()); t("cos", s.xcos(), s.cos()); t("tan", s.xtan(), s.tan()); t("atan", s.xatan(), s.atan()); t("exp", s.xexp(), s.exp()); t("exp2", s.xexp2(), s.exp2());
        t("exp_m1", s.xexp_m1(), s.exp_m1()); t("ln", s.xln(), s.ln()); t("ln_1p", s.xln_1p(), s.ln_1p()); t("log2", s.xlog2(), s.log2()); t("log10", s.xlog10(), s.log10()); t("tanh", s.xtanh(), s.tanh()); t("asinh", s.xasinh(), s.asinh()); t("cbrt", s.xcbrt(), s.cbrt());
        for y in odd { same("powf", x.xpowf(y), x.powf(y), x, y); same("atan2", x.xatan2(y), x.atan2(y), x, y); same("hypot", x.xhypot(y), x.hypot(y), x, y);
            let q = y as f32; t("powf", s.xpowf(q), s.powf(q)); t("atan2", s.xatan2(q), s.atan2(q)); t("hypot", s.xhypot(q), s.hypot(q)); }
    }
    let _ = (&a, &b);
} }
unsafe fn m2() -> M { thread_local!(static T: std::cell::Cell<[u64; 4]> = const { std::cell::Cell::new([0; 4]) }); let mut x: M = std::mem::zeroed(); x.prec = 200; x.sign = 1; x.exp = 0; x.d = T.with(|t| t.as_ptr() as *mut u64); x }

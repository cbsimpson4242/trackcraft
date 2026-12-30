// SPDX-License-Identifier: GPL-3.0-or-later
//! Spoken vowels of two languages by men, women and children, and the way
//! from any one to any other.
//!
//! The first three formants are means over all speakers and takes of
//! published measurements, worked out for this program and rounded to hertz:
//!
//! - English: G. E. Peterson and H. L. Barney, "Control methods used in a
//!   study of the vowels", Journal of the Acoustical Society of America 24
//!   (1952), 175-184. 33 men, 28 women and 15 children, two takes each.
//! - Dutch, men: L. C. W. Pols, H. R. C. Tromp and R. Plomp, "Frequency
//!   analysis of Dutch vowels from 50 male speakers", Journal of the
//!   Acoustical Society of America 53 (1973), 1093-1101.
//! - Dutch, women: D. J. P. J. van Nierop, L. C. W. Pols and R. Plomp,
//!   "Frequency analysis of Dutch vowels from 25 female speakers", Acustica
//!   29 (1973), 110-118.
//! - Dutch, children: D. J. M. Weenink, "Formant analysis of Dutch vowels
//!   from 10 children", Proceedings of the Institute of Phonetic Sciences of
//!   the University of Amsterdam 9 (1985), 45-52.
//!
//! None of them has a fourth formant for all speakers. Here it stands where it
//! would be in a mouth of the usual length without any narrow place.
use super::{
    dsp::{amp, exp2, warp},
    simper, voices,
};
use crate::audio::exact::Exact;

/// What the settings call them: the English words that were read out, and the
/// Dutch vowels as they are spelt.
#[rustfmt::skip]
pub const NAMES: [&str; 22] = [
    "Eng. heed", "Eng. hid", "Eng. head", "Eng. had",
    "Eng. hod", "Eng. hawed", "Eng. hood", "Eng. who",
    "Eng. hud", "Eng. heard",
    "Dutch ie", "Dutch i", "Dutch ee", "Dutch e", "Dutch aa", "Dutch a",
    "Dutch o", "Dutch oo", "Dutch oe", "Dutch uu", "Dutch u", "Dutch eu",
];
/// The same behind the entry that leaves the filter as it was before.
pub const FROM: [&str; 23] = {
    let mut out = ["Off"; 23];
    let mut i = 0;
    while i < NAMES.len() {
        out[i + 1] = NAMES[i];
        i += 1;
    }
    out
};
pub const SPEAKERS: [&str; 3] = ["Men", "Women", "Children"];
/// The settings of the vowel filter begin here.
pub const HEAD: usize = 5;
const FOURTH: [f32; 3] = [3400., 4000., 4600.];
#[rustfmt::skip]
const FORMANTS: [[[f32; 3]; 22]; 3] = [
    // Men
    [
        [267., 2294., 2937.], [392., 1993., 2569.], [526., 1854., 2481.], [664., 1727., 2420.],
        [718., 1091., 2442.], [568., 836., 2403.], [437., 1023., 2245.], [307., 876., 2239.],
        [631., 1192., 2377.], [489., 1360., 1709.],
        [294., 2208., 2766.], [388., 2003., 2571.], [407., 2017., 2554.], [583., 1725., 2471.],
        [795., 1301., 2565.], [679., 1051., 2619.], [523., 866., 2692.], [487., 911., 2481.],
        [339., 810., 2323.], [305., 1730., 2208.], [438., 1498., 2354.], [443., 1497., 2260.],
    ],
    // Women
    [
        [310., 2783., 3312.], [441., 2474., 3063.], [608., 2334., 2999.], [863., 2049., 2832.],
        [864., 1229., 2783.], [587., 915., 2736.], [469., 1162., 2685.], [378., 961., 2666.],
        [758., 1409., 2768.], [503., 1641., 1977.],
        [276., 2510., 3046.], [465., 2262., 2840.], [472., 2352., 2896.], [669., 1905., 2788.],
        [986., 1443., 2778.], [762., 1117., 2860.], [578., 934., 2852.], [506., 961., 2608.],
        [320., 842., 2746.], [288., 1832., 2520.], [490., 1688., 2568.], [476., 1690., 2512.],
    ],
    // Children
    [
        [360., 3178., 3763.], [534., 2744., 3604.], [700., 2616., 3564.], [1017., 2334., 3366.],
        [1030., 1383., 3188.], [694., 1064., 3263.], [560., 1402., 3332.], [432., 1193., 3250.],
        [855., 1592., 3328.], [569., 1806., 2194.],
        [337., 3039., 3735.], [548., 2819., 3598.], [612., 2685., 3447.], [728., 2550., 3580.],
        [1084., 2006., 3168.], [934., 1473., 2974.], [614., 942., 3259.], [699., 1175., 3212.],
        [365., 882., 3307.], [353., 2210., 3061.], [582., 2123., 3180.], [616., 2013., 3218.],
    ],
];

/// Frequency, level in dB and width of the four peaks of a vowel.
pub fn peaks(speaker: usize, vowel: usize) -> [[f32; 3]; 4] {
    let [a, b, c] = FORMANTS[speaker][vowel];
    let hz = [a, b, c, FOURTH[speaker]];
    // Close to a line through the widths of the singers.
    let width = |hz: f32| 60. + hz / 45.;
    // The levels follow from the frequencies: each peak stands on the slopes
    // of all others, and the voice itself falls by 3 dB an octave beside a
    // bright wave. For the Dutch men this comes close to what was measured.
    let level = |at: f32| {
        let stands = hz.iter().map(|f| {
            let (up, across) = (f * f - at * at, width(*f) * at);
            20. * (f * f / (up * up + across * across).sqrt()).xlog10()
        });
        stands.sum::<f32>() - 3. * at.xlog2()
    };
    hz.map(|f| [f, (level(f) - level(hz[0])).max(-40.), width(f)])
}
/// The peaks on the way from one vowel to another: in even steps of pitch, of
/// level and of width.
pub fn between(a: &[[f32; 3]; 4], b: &[[f32; 3]; 4], part: f32) -> [[f32; 3]; 4] {
    std::array::from_fn(|f| {
        let ([hz, db, wide], [to, to_db, to_wide]) = (a[f], b[f]);
        let line = |a: f32, b: f32| a + (b - a) * part;
        [
            hz * exp2((to / hz).xlog2() * part),
            line(db, to_db),
            line(wide, to_wide),
        ]
    })
}

/// The mouth that the settings of a vowel filter ask for.
pub struct Mouth {
    ends: Option<[[[f32; 3]; 4]; 2]>,
    /// Another number for every pair of spoken vowels, and zero for sung ones.
    pub code: i32,
}
impl Mouth {
    pub fn new(p: &[f32]) -> Self {
        let q = &p[HEAD..];
        if q[0] < 1. {
            return Self {
                ends: None,
                code: 0,
            };
        }
        let one = peaks(q[1] as usize, q[0] as usize - 1);
        Self {
            ends: Some([one, peaks(q[3] as usize, q[2] as usize)]),
            code: q[..4].iter().fold(0, |n, v| n * 32 + *v as i32),
        }
    }
    /// Which sung vowel it is, or how far it is from one spoken to the other.
    pub fn place(&self, p: &[f32], push: f32) -> f32 {
        match self.ends {
            Some(_) => (p[HEAD + 4] + push).clamp(0., 1.),
            None => (p[0] + push).clamp(0., 4.),
        }
    }
    /// Numbers for the four filters: three for each, and its weight.
    pub fn tune(&self, p: &[f32], vowel: f32, shift: f32, rate: f32, out: &mut [f32; 16]) {
        let vowels = &voices::VOICES[p[3] as usize];
        let n = (vowel as usize).min(3);
        let t = vowel - n as f32;
        let way = self.ends.map(|[a, b]| between(&a, &b, vowel));
        for f in 0..4 {
            let [hz, db, wide] = [0, 1, 2].map(|k| {
                let (a, b) = (vowels[n][f][k], vowels[n + 1][f][k]);
                a + (b - a) * t
            });
            let [hz, db, wide] = way.map_or([hz, db, wide], |w| w[f]);
            let g = warp((hz * exp2(shift)).clamp(20., 20000.) / rate);
            let k = wide / hz * exp2(2. - 4. * p[2]);
            out[f * 4..f * 4 + 3].copy_from_slice(&simper(g, k));
            out[f * 4 + 3] = match p[4] as u8 {
                0 => k * amp(db),
                // Each lifts its own part of what the last one left.
                1 => k * (amp((18. + db * 0.5).max(0.)) - 1.),
                _ if f % 2 == 1 => -k * amp(db),
                _ => k * amp(db),
            };
        }
    }
}
/// How loud the filter lets a frequency through while nothing moves it, for
/// its picture.
pub struct Drawn {
    k: [f32; 16],
    row: bool,
    rate: f32,
}
impl Drawn {
    pub fn new(p: &[f32], rate: f32) -> Self {
        let (mouth, mut k) = (Mouth::new(p), [0.; 16]);
        mouth.tune(p, mouth.place(p, 0.), p[1] / 12., rate, &mut k);
        Self {
            k,
            row: p[4] == 1.,
            rate,
        }
    }
    pub fn gain(&self, hz: f32) -> f32 {
        let at = warp(hz / self.rate);
        let (mut re, mut im) = if self.row { (0.25, 0.) } else { (0f32, 0f32) };
        for a in self.k.chunks_exact(4) {
            // A band-pass by its frequency and its damping.
            let g = a[1] / a[0];
            let t = at / g;
            let (c, d) = (1. - t * t, t * ((1. / a[0] - 1.) / g - g));
            let by = a[3] * t / (c * c + d * d).max(1e-12);
            let (x, y) = (by * d, by * c);
            if self.row {
                (re, im) = (re + re * x - im * y, im + re * y + im * x);
            } else {
                (re, im) = (re + x, im + y);
            }
        }
        let size = (re * re + im * im).sqrt();
        if self.row {
            size
        } else {
            size * 1.6
        }
    }
}

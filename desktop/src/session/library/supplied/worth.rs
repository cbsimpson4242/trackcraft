// SPDX-License-Identifier: GPL-3.0-or-later
//! What effects do to a sound, what note effects do to notes and how a
//! modulator moves, in numbers. The tags of a sound say what it is for, and
//! some of their words are promises that are held to: `brighter` has to move the
//! weight of the spectrum up, `echoes` has to answer a click more than once.
use super::{
    aims::{Span, EVER, HARD, KIT_BRIGHT, KIT_RINGS},
    manner::*,
    measure::*,
    sheet::Sheet,
    *,
};
use crate::{
    audio::{
        automation::{Owner, Param},
        exact::Exact,
        modular, pace,
        tests::until_still,
    },
    session::{self, expression::Lane, rate::Rate, Note, Session, RATE},
};
use preset::rack::{Put, Voice};
use std::f64::consts::TAU;

const HZ: f64 = RATE as f64;
const SIZE: usize = 256;

/// Seconds that something plays and how long it is listened to after that.
const PLAYS: f64 = 2.;
const QUIET: f64 = 2.;
pub const LATER: f64 = 60.;

fn noise(seed: &mut u32) -> f64 {
    *seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
    *seed as f64 / u32::MAX as f64 * 2. - 1.
}
/// A bar of a small song, all calculated: a low drum, a noisy one, a bass and
/// a chord that leans to both sides, over a faint hiss. Then a single stroke that
/// dies away into the hiss, two seconds of both, and then nothing.
pub fn song() -> Vec<f32> {
    let n = (PLAYS * HZ) as usize;
    let rest = (QUIET * HZ) as usize;
    let mut out = vec![0f32; (n + rest) * 2];
    let (mut dice, mut low) = (7u32, 0.);
    let chord = [(220., -0.6), (277.18, 0.), (329.63, 0.6)];
    for i in 0..n + rest {
        let t = i as f64 / HZ;
        let (mut l, mut r) = (noise(&mut dice) * 0.0004, noise(&mut dice) * 0.0004);
        if i < n {
            let beat = t % 0.5;
            let count = (t / 0.5) as usize;
            let kick = (TAU * (48. * beat + 6. * (1. - (-beat * 30.).xexp()))).xsin();
            let kick = kick * (-beat * 9.).xexp() * 0.34;
            let hiss = noise(&mut dice);
            low += (hiss - low) * 0.5;
            let hit = match count % 2 {
                1 => low * (-beat * 16.).xexp() * 0.3,
                _ => 0.,
            };
            let late = (t + 0.25) % 0.5;
            let hat = (hiss - low) * (-late * 60.).xexp() * 0.12;
            let held = t % 1.;
            let bell =
                ((held / 0.01).min(1.) * (-held * 1.6).xexp()).min((0.98 - held).max(0.) * 50.);
            let saw = |f: f64| {
                let each = (1..=24).map(|k| (TAU * f * k as f64 * t + k as f64).xsin() / k as f64);
                each.sum::<f64>()
            };
            let bass = saw(55.) * bell * 0.06;
            for (f, side) in chord {
                let x = saw(f) * bell * 0.035;
                l += x * (1. - side);
                r += x * (1. + side);
            }
            l += kick + hit + bass * 1.2 + hat * 0.6;
            r += kick + hit + bass * 0.8 + hat;
        } else {
            let gone = t - PLAYS;
            let stroke = (TAU * 190. * gone).xsin() + noise(&mut dice) * 0.4;
            let stroke = stroke * (-gone * 8.).xexp() * 0.16;
            (l, r) = (l + stroke, r + stroke);
        }
        (out[i * 2], out[i * 2 + 1]) = (l as f32, r as f32);
    }
    out
}
/// Three steady tones, which tell movement and new partials.
fn steady(seconds: f64) -> Vec<f32> {
    let n = (seconds * HZ) as usize;
    let at = |i: usize| {
        let t = i as f64 / HZ;
        let x = [200., 1000., 3000.].map(|f| (TAU * f * t).xsin());
        ((x[0] * 0.12 + x[1] * 0.06 + x[2] * 0.03) * (t * 50.).min(1.)) as f32
    };
    (0..n).flat_map(|i| [at(i); 2]).collect()
}
fn click() -> Vec<f32> {
    let n = (0.002 * HZ) as usize;
    let at = |i: usize| (0.5 * (TAU * 1500. * i as f64 / HZ).xsin()) as f32;
    (0..n).flat_map(|i| [at(i); 2]).collect()
}
/// The least distance of two of one sort. Every one is the mean over all that is
/// compared. For effects and kits that are decibels, so half a decibel in every
/// third of an octave or ten in one of them. For chains of note effects it is
/// about five units over all, of which twice as many notes in one place make two. For
/// modulators it is the share of the whole way, at every moment.
pub const EFFECTS_APART: f64 = 0.5;
pub const KITS_APART: f64 = 2.;
pub const NOTES_APART: f64 = 0.06;
pub const MOVES_APART: f64 = 0.1;
/// What devices make of a sound, without what they are late by, and how long
/// they worked for each second. It goes on until nothing has sounded for a
/// second, or for so many seconds.
pub fn treated(rack: &Rack, sound: &[f32], most: f64) -> Result<(Vec<f32>, f64)> {
    if !rack.modulation.list.is_empty() {
        return on_a_track(rack, sound, most);
    }
    let mut devices = sound::Rack::at(&rack.sound, 120, Rate::FILE)?;
    let mut patch = modular::Engine::new(&rack.modular, 120)?;
    let begun = pace::worked();
    let late = rack.sound.latency_at(Rate::FILE) * 2;
    let (mut out, mut still) = (vec![], 0);
    let most = (most * HZ) as usize * 2 + late;
    while out.len() < most && (out.len() < sound.len() + late || still < RATE as usize * 2) {
        let at = out.len();
        let mut buf = vec![0f32; SIZE * 2];
        let from = at.min(sound.len());
        let part = &sound[from..(at + SIZE * 2).min(sound.len())];
        buf[..part.len()].copy_from_slice(part);
        patch.process(&mut buf, &[], at as u64 / 2);
        devices.process(&mut buf, at as u64 / 2);
        still = match buf.iter().all(|x| *x == 0.) {
            true => still + buf.len(),
            false => 0,
        };
        out.extend(buf);
    }
    let took = (pace::worked() - begun).as_secs_f64();
    let cost = took / (out.len() as f64 / 2. / HZ);
    out.drain(..late.min(out.len()));
    Ok((out, cost))
}

/// The same for devices that have modulators with them, which only the whole
/// engine plays: they are put on a track that holds the sound.
fn on_a_track(rack: &Rack, sound: &[f32], most: f64) -> Result<(Vec<f32>, f64)> {
    let late = rack.sound.latency_at(Rate::FILE) * 2;
    let long = ((most * HZ) as usize * 2 + late).next_multiple_of(SIZE * 2) - late;
    let mut track = session::create("Measured".into(), |w| {
        let rest = std::iter::repeat(&0f32);
        let mut all = sound.iter().chain(rest).take(long);
        Ok(all.try_for_each(|x| w.write_sample(*x))?)
    })?;
    track.lane.volume = 1.;
    let mut s = Session {
        master: 1.,
        tracks: vec![track],
        ..Session::default()
    };
    s.put_rack(Owner::Track(0), rack, Put::After(None))?;
    let begun = pace::worked();
    let out = until_still(&s, sound.len() / 2, long / 2)?;
    let cost = (pace::worked() - begun).as_secs_f64() / (out.len() as f64 / 2. / HZ);
    Ok((out, cost))
}

/// What was found of an effect, against the sound without it.
#[derive(Clone, Debug, Default)]
pub struct Worth {
    pub more: f64,
    pub peak: f64,
    /// Of everything that is heard, in dB.
    pub change: f64,
    /// Octaves that the weight of the spectrum moves.
    pub weight: f64,
    /// Decibels: the low end and the middle against the whole, how uneven the
    /// spectrum gets, the sides against the middle, peaks against loudness, the
    /// range of levels, and the hiss behind the song.
    pub low: f64,
    pub middle: f64,
    pub comb: f64,
    pub wide: f64,
    pub crest: f64,
    pub range: f64,
    pub hiss: f64,
    /// Seconds until what is left of a click has sunk by 50 dB.
    pub tail: f64,
    pub answers: usize,
    pub motion: f64,
    /// How far what it does to each part of the spectrum changes during the
    /// song, in dB.
    pub stir: f64,
    /// New partials of a steady tone at whole multiples and elsewhere, in dB.
    pub driven: f64,
    pub shifted: f64,
    /// The sides against the middle below 150 Hz, how much louder the right side
    /// gets than the left one, and milliseconds that it is later.
    pub wide_low: f64,
    pub lean: f64,
    pub parted: f64,
    /// Seconds until the lone stroke at the end has sunk by 30 dB, and until the
    /// first answer to a click.
    pub lasts: f64,
    pub first: f64,
    pub cost: f64,
    /// For the distance between two.
    pub shape: Vec<f64>,
}
fn stirred(a: &[Bands], b: &[Bands]) -> f64 {
    let all = a.iter().zip(b).map(|(a, b)| {
        let some = (0..BANDS).filter(|i| a[*i] > -70.);
        let d: Vec<(usize, f64)> = some.map(|i| (i, (b[i] - a[i]).clamp(-40., 40.))).collect();
        let even = d.iter().map(|x| x.1).sum::<f64>() / d.len().max(1) as f64;
        d.into_iter().map(move |(i, x)| (i, x - even))
    });
    let mut each = vec![(0., 0., 0.); BANDS];
    for (i, x) in all.flatten() {
        let e = &mut each[i];
        *e = (e.0 + 1., e.1 + x, e.2 + x * x);
    }
    let each = each.into_iter().filter(|e| e.0 > 4.);
    let each: Vec<f64> = each
        .map(|(n, sum, all)| (all / n - (sum / n).powi(2)).max(0.).sqrt())
        .collect();
    each.iter().sum::<f64>() / each.len().max(1) as f64
}
fn share(b: &Bands, from: f64, to: f64) -> f64 {
    let power = |x: f64| (x / 10. * 10f64.xlog2()).xexp2();
    let all: f64 = b.iter().map(|x| power(*x)).sum();
    let some = (0..BANDS).filter(|i| (from..to).contains(&middle(*i)));
    10. * (some.map(|i| power(b[i])).sum::<f64>() / all.max(1e-18))
        .max(1e-9)
        .xlog10()
}
fn sides(pcm: &[f32]) -> f64 {
    let (mut m, mut s) = (0f64, 0f64);
    for f in pcm.chunks_exact(2) {
        m += ((f[0] + f[1]) as f64).powi(2);
        s += ((f[0] - f[1]) as f64).powi(2);
    }
    10. * (s / m.max(1e-12)).max(1e-6).xlog10()
}
fn spread(env: &[f64]) -> f64 {
    let mut all = env.to_vec();
    all.sort_by(f64::total_cmp);
    all[all.len() * 95 / 100] - all[all.len() * 25 / 100]
}
struct Look {
    pcm: Vec<f32>,
    bands: Bands,
    pictures: Vec<Bands>,
    env: Vec<f64>,
    loud: (f64, f64),
}
fn look(pcm: Vec<f32>) -> Look {
    let part = &pcm[..(PLAYS * HZ) as usize * 2];
    let pictures = pictures(part);
    Look {
        bands: mean(&pictures),
        pictures,
        env: envelope(&pcm),
        loud: loud(part),
        pcm,
    }
}
/// How much of a tone of these partials lies at new multiples of the lowest,
/// and how much at other places.
fn partials(pcm: &[f32]) -> (f64, f64) {
    const N: usize = 1 << 15;
    let p = power(pcm, 4096, N, N);
    let step = HZ / N as f64;
    let (mut own, mut whole, mut other) = (1e-15, 1e-15, 1e-15);
    for (i, x) in p.iter().enumerate().skip((40. / step) as usize) {
        let f = i as f64 * step;
        let near = |to: f64| (f - to).abs() < step * 4.;
        if [200., 1000., 3000.].into_iter().any(near) {
            own += x;
        } else if near((f / 200.).round() * 200.) {
            whole += x;
        } else {
            other += x;
        }
    }
    (10. * (whole / own).xlog10(), 10. * (other / own).xlog10())
}
/// What lies below 150 Hz.
fn low_end(pcm: &[f32]) -> Vec<f32> {
    let g = 1. - (-TAU * 150. / HZ).xexp();
    let mut at = [[0f64; 2]; 2];
    let one = |(i, x): (usize, &f32)| {
        let [a, b] = &mut at[i % 2];
        *a += (*x as f64 - *a) * g;
        *b += (*a - *b) * g;
        *b as f32
    };
    pcm.iter().enumerate().map(one).collect()
}
/// How much louder the right side is than the left one, in dB.
fn lean(pcm: &[f32]) -> f64 {
    let all = pcm.chunks_exact(2).fold([1e-9f64; 2], |a, f| {
        [a[0] + (f[0] as f64).powi(2), a[1] + (f[1] as f64).powi(2)]
    });
    10. * (all[1] / all[0]).xlog10()
}
/// When a side is loudest first, in seconds.
fn begins(pcm: &[f32], side: usize) -> f64 {
    let one = pcm.iter().skip(side).step_by(2);
    let most = one.clone().fold(0f32, |m, x| m.max(x.abs()));
    let mut one = one;
    one.position(|x| x.abs() >= most * 0.9).unwrap_or(0) as f64 / HZ
}
fn lasts(env: &[f64]) -> f64 {
    let most = env.iter().fold(-180f64, |m, x| m.max(*x));
    env.iter().rposition(|x| *x > most - 30.).unwrap_or(0) as f64 / 100.
}
/// When something comes back from a click for the first time, later than a
/// fiftieth of a second. Nothing is nought.
fn first(pcm: &[f32]) -> f64 {
    let env = envelope(pcm);
    let most = env.iter().fold(-180f64, |m, x| m.max(*x));
    let mut after = env.iter().enumerate().skip(3);
    let found = after.find(|(i, x)| **x > most - 35. && **x > env[i - 1] + 3.);
    found.map_or(0., |x| x.0 as f64 / 100.)
}
/// Strokes after the first one that stand out by themselves.
fn answers(pcm: &[f32]) -> usize {
    let step = RATE as usize / 200 * 2;
    let level = |c: &[f32]| c.iter().fold(0f32, |m, x| m.max(x.abs())) as f64;
    let env: Vec<f64> = pcm.chunks(step).map(|c| db(level(c))).collect();
    let most = env.iter().fold(-180f64, |m, x| m.max(*x));
    let (mut low, mut n) = (most, 0);
    for (i, x) in env.iter().enumerate().skip(3) {
        low = low.min(*x);
        let after = env.get(i + 1).copied().unwrap_or(-180.);
        if *x > low + 5. && *x >= after && *x > most - 45. {
            n += 1;
            low = *x;
        }
    }
    n
}
pub fn worth(p: &Rack) -> Result<Worth> {
    let plain = song();
    let (wet, cost) = treated(p, &plain, PLAYS + QUIET + LATER)?;
    let mut dry = plain;
    dry.resize(wet.len().max(dry.len()), 0.);
    rest(&wet)?;
    let (a, b) = (look(dry), look(wet));
    let after = (PLAYS * 100.) as usize;
    let hiss = |l: &Look| {
        let part = &l.env[after + 160..after + 200];
        part.iter().sum::<f64>() / part.len() as f64
    };
    let (still, _) = treated(p, &steady(2.5), 2.5)?;
    let pics = pictures(&still);
    let (driven, shifted) = partials(&still);
    let (struck, _) = treated(p, &click(), 10.)?;
    let env = envelope(&struck);
    let most = env.iter().fold(-180f64, |m, x| m.max(*x));
    let tail = env.iter().rposition(|x| *x > most - 50.).unwrap_or(0) as f64 / 100.;
    let gap = b.loud.0 - a.loud.0;
    let differs: Vec<f64> = (0..BANDS)
        .filter(|i| a.bands[*i] > -75.)
        .map(|i| b.bands[i] - a.bands[i])
        .collect();
    let even = differs.iter().sum::<f64>() / differs.len() as f64;
    let comb = differs.iter().map(|x| (x - even).powi(2)).sum::<f64>() / differs.len() as f64;
    let part = |pcm: &[f32]| sides(&pcm[..(PLAYS * HZ) as usize * 2]);
    let mut w = Worth {
        more: gap,
        peak: b.loud.1,
        change: change(&a.pictures, &b.pictures),
        weight: (weight(&b.bands) / weight(&a.bands)).xlog2(),
        low: share(&b.bands, 20., 160.) - share(&a.bands, 20., 160.),
        middle: share(&b.bands, 500., 3_500.) - share(&a.bands, 500., 3_500.),
        comb: comb.sqrt(),
        wide: part(&b.pcm) - part(&a.pcm),
        crest: (b.loud.1 - b.loud.0) - (a.loud.1 - a.loud.0),
        range: spread(&b.env[..after]) - spread(&a.env[..after]),
        hiss: hiss(&b) - hiss(&a) - gap,
        tail,
        answers: answers(&struck[..struck.len().min(6 * RATE as usize)]),
        motion: motion(&pics[4..pics.len() - 2]),
        stir: stirred(&a.pictures, &b.pictures),
        driven,
        shifted,
        wide_low: part(&low_end(&b.pcm)) - part(&low_end(&a.pcm)),
        lean: lean(&b.pcm) - lean(&a.pcm),
        parted: (begins(&struck, 1) - begins(&struck, 0)) * 1000.,
        lasts: lasts(&b.env[after..]),
        first: first(&struck),
        cost,
        shape: vec![],
    };
    let third = differs
        .chunks(3)
        .map(|c| c.iter().sum::<f64>() / c.len() as f64);
    w.shape = third.map(|x| x.clamp(-30., 30.)).collect();
    let more = [
        w.wide * 0.7,
        w.crest * 1.5,
        w.range,
        w.hiss * 0.3,
        (1. + w.tail * 10.).xlog2() * 3.,
        w.answers.min(12) as f64,
        w.motion * 3.,
        w.stir,
        w.driven.max(-70.) * 0.2,
        w.shifted.max(-70.) * 0.2,
        w.more * 0.5,
        w.wide_low.clamp(-20., 20.) * 0.5,
        w.lean.clamp(-20., 20.),
        w.parted.clamp(-50., 50.) * 0.5,
        (0.05 + w.lasts).xlog2() * 4.,
        (0.05 + w.first).xlog2() * 4.,
    ];
    w.shape.extend(more);
    Ok(w)
}
/// Words that promise something, how far it is beyond what
/// they need, where one is plenty, and what was measured.
pub fn kept(w: &Worth, word: &str) -> Option<(f64, f64)> {
    let least = |x: f64, least: f64| Some(((x - least) / least.abs(), x));
    let most = |x: f64, most: f64| Some(((most - x) / most.abs(), x));
    let either = |a: Option<(f64, f64)>, b: Option<(f64, f64)>| match (a, b) {
        (Some(a), Some(b)) => Some(if a.0 >= b.0 { a } else { b }),
        (a, b) => a.or(b),
    };
    match word {
        "brighter" | "bright" => least(w.weight, 0.1),
        "darker" | "dark" => most(w.weight, -0.1),
        "fuller" => least(w.low, 0.5),
        "thinner" => most(w.low, -1.),
        "forward" => least(w.middle, 1.),
        "hollow" => either(most(w.middle, -1.), least(w.comb, 2.5)),
        "wider" => least(w.wide.max(w.wide_low), 1.),
        "narrower" => most(w.wide.min(w.wide_low), -1.),
        "even" => either(most(w.crest, -0.7), most(w.range, -1.)),
        "punchy" => either(least(w.crest, 0.7), least(w.range, 1.)),
        "softer" => most(w.crest, -0.7),
        "louder" => least(w.more, 2.),
        "quieter" => either(most(w.hiss, -4.), most(w.more, -4.)),
        "tail" => least(w.tail, 0.15),
        "echoes" => least(w.answers as f64, 1.),
        "moving" => either(least(w.motion, 0.5), least(w.stir, STIRS)),
        "driven" => least(w.driven.max(w.shifted), -45.),
        "shifted" => least(w.driven.max(w.shifted), -35.),
        _ => None,
    }
}
/// What every effect keeps to: its loudness against the sound without it, its
/// highest peak, the least that it changes, when it rests and what it costs.
pub const MORE: Span = (-14., 9.);
/// What it does is the most of what changes in the spectrum, in the width and in
/// the quiet parts, in dB.
pub const LEAST: f64 = 0.5;
pub const STIRS: f64 = 2.;
pub const HEAVY: f64 = 0.16;

pub fn judged(s: &Sound, w: &Worth) -> Sheet {
    let mut out = Sheet::default();
    out.inside(w.more, MORE, 3., format!("louder by {:.1}", w.more));
    out.most(w.peak, 0., 0.5, format!("peak {:.1}", w.peak));
    let felt = w
        .change
        .max(w.wide.abs() * 0.3)
        .max(w.wide_low.abs() * 0.3)
        .max(w.hiss.abs() * 0.15);
    out.least(felt, LEAST, 1., format!("changes {felt:.1}"));
    out.want(w.cost <= HEAVY, format!("costs {:.3}", w.cost));
    let words = s.tags.iter().filter_map(|t| Some((t, kept(w, t)?)));
    let words: Vec<_> = words.collect();
    out.want(!words.is_empty(), "promises nothing".into());
    for (word, (left, x)) in words {
        out.least(left, 0., 1., format!("{word} {x:.2}"));
    }
    for word in owed(w) {
        out.want(s.tags.contains(&word), format!("is {word} and does not say so"));
    }
    out
}

/// The notes that a few plain ones become, in ticks.
pub fn played(chain: &crate::session::notefx::Chain) -> Result<Vec<Note>> {
    let rack = Rack {
        notes: chain.clone(),
        ..Rack::default()
    };
    let s = stage(&rack, &phrase(), 6.)?;
    let last = chain.0.len().checked_sub(1).context("no note effects")?;
    s.made_notes(0, last, (0, RATE as u64 * 8))
}
/// A chord for a bar, then single notes as somebody plays them: not quite on
/// the grid, some of them tied, and two that are in no common scale. Behind them
/// a low key that is struck again and again, and a short high one after a gap.
pub fn phrase() -> Vec<Key> {
    let key = |at: f64, long: f64, key: u8, velocity: u8| Key {
        at,
        long,
        ..keys(&[key], velocity, 1.)[0]
    };
    let mut all: Vec<Key> = [(48, 90), (60, 84), (64, 76), (67, 92)]
        .map(|k| key(0., 1.9, k.0, k.1))
        .into();
    all.extend([
        key(2.02, 0.37, 72, 100),
        key(2.49, 0.3, 70, 64),
        key(2.76, 0.34, 66, 82),
        key(3.03, 0.52, 65, 110),
        key(3.51, 0.12, 64, 50),
        key(3.74, 0.2, 61, 96),
        key(4.02, 0.12, 43, 90),
        key(4.26, 0.12, 43, 88),
        key(4.5, 0.12, 43, 91),
        key(4.76, 0.12, 43, 90),
        key(5.5, 0.15, 79, 84),
    ]);
    all
}
/// Numbers of some notes: how many there are, their mean key, length and
/// velocity, how uneven the velocities are, and when they begin.
#[derive(Clone, Debug, Default)]
pub struct Notes {
    pub count: f64,
    pub key: f64,
    pub long: f64,
    pub velocity: f64,
    pub uneven: f64,
    /// The mean beat at which they begin, and how far from a sixteenth, as a
    /// share of one.
    pub late: f64,
    pub off: f64,
    pub sliding: f64,
    /// How far they bend away from their keys, in semitones, at six places of
    /// each note.
    pub bent: [f64; 6],
    pub shape: Vec<f64>,
}
/// Semitones that a note is away from its key, at a part of its length.
pub fn bent(n: &Note, at: f64) -> f64 {
    f64::from(n.expression.at(Lane::Pitch, at)) / 100.
}
pub fn counted(all: &[Note]) -> Notes {
    let n = all.len().max(1) as f64;
    let mean = |f: &dyn Fn(&Note) -> f64| all.iter().map(f).sum::<f64>() / n;
    let velocity = mean(&|n| n.velocity as f64);
    let beat = crate::session::PPQ as f64;
    let mut out = Notes {
        count: all.len() as f64,
        key: mean(&|n| n.key as f64),
        long: mean(&|n| n.len as f64 / beat),
        velocity,
        uneven: mean(&|n| (n.velocity as f64 - velocity).abs()),
        late: mean(&|n| n.tick as f64 / beat),
        off: mean(&|n| {
            let x = n.tick as f64 / beat * 4.;
            (x - x.round()).abs()
        }),
        sliding: mean(&|n| (n.expression != Default::default()) as u8 as f64),
        bent: [0., 0.1, 0.25, 0.5, 0.75, 1.].map(|at| mean(&|n| bent(n, at))),
        shape: vec![],
    };
    // What sounds when: the notes of each half beat and each octave, and their
    // names.
    let mut when = vec![0.; 32];
    let mut octaves = vec![0.; 11];
    let mut names = vec![0.; 12];
    for n in all {
        if let Some(x) = when.get_mut((n.tick as f64 / beat * 2.) as usize) {
            *x += 1.;
        }
        octaves[n.key as usize / 12] += 1.;
        names[n.key as usize % 12] += 1.;
    }
    // And the steps from each to the next, which tell one order from another.
    let mut steps = vec![0.; 7];
    for pair in all.windows(2) {
        let by = pair[1].key as i32 - pair[0].key as i32;
        let ends = [-11, -4, 0, 1, 5, 12];
        steps[ends.iter().filter(|e| by >= **e).count()] += 1.;
    }
    let (soft, hard) = all
        .iter()
        .fold((127, 0), |(a, b), n| (n.velocity.min(a), n.velocity.max(b)));
    let all = when.iter().chain(&octaves).chain(&names).chain(&steps);
    out.shape = all.map(|x: &f64| (1. + x).xlog2() * 2.).collect();
    out.shape.extend([
        out.key / 3.,
        (0.02 + out.long).xlog2() * 2.,
        // The short ones, which the mean does not show.
        mean(&|n| (0.02 + n.len as f64 / beat).xlog2()) * 3.,
        velocity / 8.,
        soft as f64 / 10.,
        hard as f64 / 10.,
        out.uneven / 4.,
        out.late * 4.,
        out.off * 30.,
        out.sliding * 6.,
    ]);
    // Small bends count for more, as in tunings.
    let bends = out.bent.map(|x| x * 30. / (1. + x.abs() * 3.));
    out.shape.extend(bends);
    out
}
pub fn noted(s: &Sound, plain: &Notes, n: &Notes) -> Sheet {
    let mut out = Sheet::default();
    out.want(
        (1. ..=900.).contains(&n.count),
        format!("{} notes", n.count),
    );
    let gap = n
        .shape
        .iter()
        .zip(&plain.shape)
        .map(|(a, b)| (a - b).abs())
        .sum::<f64>();
    out.least(gap, 1., 4., format!("changes {gap:.1}"));
    for word in &s.tags {
        let (ok, x) = match *word {
            "more" => (n.count > plain.count, n.count),
            "fewer" => (n.count < plain.count, n.count),
            "higher" => (n.key > plain.key + 2., n.key),
            "lower" => (n.key < plain.key - 1.5, n.key),
            "longer" => (n.long > plain.long * 1.1, n.long),
            "shorter" => (n.long < plain.long * 0.6, n.long),
            "louder" => (n.velocity > plain.velocity + 3., n.velocity),
            "softer" => (n.velocity < plain.velocity - 5., n.velocity),
            "uneven" => (n.uneven > 12., n.uneven),
            "late" => (n.late > plain.late + 0.01, n.late),
            "sliding" => (n.sliding > 0.9, n.sliding),
            _ => continue,
        };
        out.want(ok, format!("{word} {x:.2}"));
    }
    out
}

/// How a modulator moves. It turns the level of a tone, and what it does is the
/// difference, in decibels, to the same tone without it, for every hundredth of a
/// second: first while one key is held for twelve seconds, then under notes of
/// several keys and velocities.
#[derive(Clone, Debug, Default)]
pub struct Moved {
    pub held: Vec<f64>,
    pub notes: Vec<f64>,
}
/// A tone, and the same with the modulator on its level.
pub fn under(rack: &Rack) -> Result<[Rack; 2]> {
    let mut tone = Rack {
        voice: Some(Voice::Collected(
            Box::new(instruments::Patch::new(instruments::Kind::Organ)),
            vec![],
        )),
        ..Rack::default()
    };
    let mut gain = sound::Module::new(sound::Kind::Gain);
    gain.params[0] = -20.;
    tone.sound.enabled = true;
    tone.sound.insert(None, gain)?;
    let to = Param::Module {
        module: tone.sound.modules[0].id,
        kind: sound::Kind::Gain,
        param: 0,
    };
    let mut one = rack
        .modulation
        .list
        .first()
        .context("no modulator")?
        .clone();
    one.routes = vec![modulation::Route {
        id: 1,
        to,
        amount: 0.35,
        on: true,
        output: 0,
        label: String::new(),
        around: false,
        down: false,
        eased: false,
    }];
    let mut with = tone.clone();
    hold(&mut with, vec![one]);
    Ok([tone, with])
}
pub fn moved(rack: &Rack) -> Result<Moved> {
    let [tone, with] = under(rack)?;
    let key = |at: f64, long: f64, key: u8, velocity: u8| Key {
        at,
        long,
        ..keys(&[key], velocity, 1.)[0]
    };
    let held = [key(0., 12., 60, 100)];
    let all = [
        (36, 30),
        (48, 60),
        (60, 90),
        (72, 127),
        (84, 50),
        (60, 80),
        (55, 110),
        (67, 100),
    ];
    let each = all.iter().enumerate();
    let notes: Vec<Key> = each
        .map(|(i, k)| key(i as f64 * 0.75, 0.5, k.0, k.1))
        .collect();
    let run = |keys: &[Key], long: f64| -> Result<Vec<f64>> {
        let level = |r: &Rack| Ok(envelope(&hear(&stage(r, keys, long)?, long, long)?.0));
        let (a, b): (Vec<f64>, Result<Vec<f64>>) = (level(&tone)?, level(&with));
        // Where the tone is silent between two notes, the last value stands.
        let mut last = 0.;
        let pair = a.iter().zip(b?);
        Ok(pair
            .map(|(a, b)| {
                if *a > -70. {
                    last = b - a;
                }
                last
            })
            .collect())
    };
    Ok(Moved {
        held: run(&held, 12.)?,
        notes: run(&notes, 6.)?,
    })
}
fn range(all: &[f64]) -> f64 {
    let top = all.iter().fold(f64::MIN, |m, x| m.max(*x));
    top - all.iter().fold(f64::MAX, |m, x| m.min(*x))
}
/// How often a movement turns round by a fifth of its range.
fn turns(all: &[f64], range: f64) -> usize {
    let (mut low, mut high, mut up, mut n) = (f64::MAX, f64::MIN, None, 0);
    for x in all {
        (low, high) = (low.min(*x), high.max(*x));
        if *x > low + range / 5. && up != Some(true) {
            (up, high, n) = (Some(true), *x, n + 1);
        } else if *x < high - range / 5. && up != Some(false) {
            (up, low, n) = (Some(false), *x, n + 1);
        }
        match up {
            Some(true) => low = high,
            Some(false) => high = low,
            None => {}
        }
    }
    n
}
/// The share of a movement that happens in jumps.
fn jumps(all: &[f64], range: f64) -> f64 {
    let (mut sum, mut big) = (1e-9, 0.);
    for w in all.windows(2) {
        let x = (w[1] - w[0]).abs();
        sum += x;
        if x > range * 0.3 {
            big += x;
        }
    }
    big / sum
}
/// The range, how often it turns in a second, the share of jumps, and how far
/// it is from what it did four seconds before.
pub fn moves(m: &Moved) -> [f64; 6] {
    let span = range(&m.held).max(range(&m.notes)).max(1e-6);
    let fast = (turns(&m.held, span) as f64 / 12.).max(turns(&m.notes, span) as f64 / 6.);
    // What a held note shows, if it shows anything.
    let jumped = match range(&m.held) > span / 2. {
        true => jumps(&m.held, span),
        false => jumps(&m.notes, span),
    };
    // How much of the time it stands where it is.
    let way = match range(&m.held) > span / 2. {
        true => &m.held,
        false => &m.notes,
    };
    let still = way.windows(2).filter(|x| (x[1] - x[0]).abs() < span * 0.01);
    let still = still.count() as f64 / way.len() as f64;
    let again = m
        .held
        .iter()
        .zip(&m.held[400..])
        .map(|(a, b)| (a - b).abs());
    let again = again.sum::<f64>() / (m.held.len() - 400) as f64 / span;
    let end = range(&m.held[900..m.held.len() - 2]) / span;
    [span, fast, jumped, again, end, still]
}
pub fn led(s: &Sound, m: &Moved) -> Sheet {
    let [span, fast, jumped, again, end, still] = moves(m);
    let mut out = Sheet::default();
    out.least(span, 6., 6., format!("range {span:.1}"));
    for word in &s.tags {
        let (ok, x) = match *word {
            "fast" => (fast >= 1.5, fast),
            "slow" => (turns(&m.held, span) as f64 / 12. <= 1.3, fast),
            "stepped" => (jumped >= 0.5 || still >= 0.6, still),
            "smooth" => (jumped <= 0.25, jumped),
            "random" => (again >= 0.1, again),
            "once" => (end <= 0.05, end),
            _ => continue,
        };
        out.want(ok, format!("{word} {x:.2}"));
    }
    out
}
/// How far two movements are apart, as a share of the larger range.
pub fn moved_apart(a: &Moved, b: &Moved) -> f64 {
    let span = [&a.held, &a.notes, &b.held, &b.notes].map(|x| range(x));
    let span = span.into_iter().fold(1e-6, f64::max);
    let far = |a: &[f64], b: &[f64]| {
        a.iter().zip(b).map(|(a, b)| (a - b).abs()).sum::<f64>() / a.len().min(b.len()) as f64
    };
    (far(&a.held, &b.held) + far(&a.notes, &b.notes)) / span
}

/// What is found of a drum kit: of each pad its level, peak, where its weight
/// lies and how long it rings, and of a bar that all of them play together.
#[derive(Clone, Debug, Default)]
pub struct Kitted {
    pub pads: Vec<(String, f64, f64, f64, f64)>,
    pub loud: f64,
    pub peak: f64,
    pub weight: f64,
    pub ring: f64,
    pub wide: f64,
    /// Peaks against loudness.
    pub crest: f64,
    pub rest: f64,
    pub cost: f64,
    pub chokes: bool,
    pub shape: Vec<f64>,
}
pub fn groove() -> [(f64, usize, u8); 22] {
    let beat = |x: f64, pad: usize, v: u8| (x * 0.125, pad, v);
    [
        beat(0., 0, 110),
        beat(0., 6, 90),
        beat(2., 6, 60),
        beat(4., 1, 110),
        beat(4., 6, 90),
        beat(6., 6, 60),
        beat(7., 0, 80),
        beat(8., 6, 90),
        beat(10., 0, 110),
        beat(10., 6, 60),
        beat(12., 1, 110),
        beat(12., 6, 90),
        beat(14., 8, 90),
        beat(16., 0, 110),
        beat(16., 6, 90),
        beat(18., 6, 60),
        beat(20., 1, 110),
        beat(20., 6, 90),
        beat(22., 0, 90),
        beat(24., 4, 100),
        beat(26., 5, 100),
        beat(28., 7, 105),
    ]
}
pub fn kitted(rack: &Rack) -> Result<Kitted> {
    let Some(Voice::Collected(patch, _)) = &rack.voice else {
        bail!("no kit");
    };
    let count = (0..128)
        .filter(|i| patch.pad_model(*i) != 0 || patch.pad_name(*i).is_some())
        .count();
    let mut out = Kitted::default();
    let key = |at: f64, pad: usize, v: u8| Key {
        at,
        long: 0.1,
        ..keys(&[patch.key_of(pad)], v, 1.)[0]
    };
    for pad in 0..count {
        let s = stage(rack, &[key(0., pad, HARD)], 10.)?;
        let (pcm, _) = hear(&s, 0.5, 10.)?;
        let env = envelope(&pcm);
        let top = env.iter().fold(-180f64, |m, x| m.max(*x));
        let ring = env
            .iter()
            .rposition(|x| *x > top - 40.)
            .map_or(0, |i| i + 1) as f64
            * 10.;
        let bands = mean(&pictures(&pcm[..pcm.len().min(RATE as usize * 2)]));
        out.rest = out.rest.max(rest(&pcm)?);
        let (loud, peak) = loud(&pcm);
        let name = patch.pad_name(pad).unwrap_or_default();
        let most = bands.iter().fold(-180f64, |m, x| m.max(*x));
        out.shape.extend(bands.chunks(4).map(|c| {
            let x = c.iter().fold(-180f64, |m, x| m.max(*x));
            (x - most).max(-40.)
        }));
        out.shape.push((ring + 20.).xlog2() * 6.);
        out.pads.push((name, loud, peak, weight(&bands), ring));
    }
    let n = out.pads.len().max(1) as f64;
    out.weight = (out.pads.iter().map(|p| p.3.xlog2()).sum::<f64>() / n).xexp2();
    out.ring = (out.pads.iter().map(|p| (p.4 + 10.).xlog2()).sum::<f64>() / n).xexp2();
    let bar: Vec<Key> = groove()
        .iter()
        .map(|g| key(g.0, g.1 % count.max(1), g.2))
        .collect();
    let (pcm, took) = hear(&stage(rack, &bar, 12.)?, 4., 12.)?;
    (out.loud, out.peak) = loud(&pcm);
    out.crest = out.peak - out.loud;
    out.wide = width(&pcm).0;
    out.cost = took.as_secs_f64() / (pcm.len() as f64 / 2. / HZ);
    let group = |i: usize| patch.get(&format!("pad{:02}.choke", i + 1)).unwrap_or(0.);
    out.chokes = (0..count).any(|i| group(i) > 0. && (0..i).any(|j| group(j) == group(i)));
    Ok(out)
}
/// What a kit keeps to.
pub const KIT_LOUD: Span = (-21., -15.);
pub const KIT_PEAK: f64 = -0.3;
pub const KIT_COST: f64 = 0.2;
pub fn beaten(s: &Sound, k: &Kitted) -> Sheet {
    let mut out = Sheet::default();
    out.want(k.pads.len() == 16, format!("{} pads", k.pads.len()));
    for (name, loud, peak, _, _) in &k.pads {
        out.want(!name.is_empty(), "a pad without a name".into());
        out.want(
            *peak >= -30. && *loud > -60.,
            format!("[{name}] soft {loud:.0} {peak:.1}"),
        );
        out.want(*peak <= KIT_PEAK, format!("[{name}] peak {peak:.1}"));
    }
    out.inside(k.loud, KIT_LOUD, 2., format!("loud {:.1}", k.loud));
    out.most(k.peak, KIT_PEAK, 0.3, format!("peak {:.1}", k.peak));
    out.want(k.chokes, "nothing chokes".into());
    out.want(k.rest <= 8., format!("rest {:.1}", k.rest));
    out.want(k.cost <= KIT_COST, format!("cost {:.3}", k.cost));
    for word in &s.tags {
        let (x, span) = match *word {
            "dry" => (k.ring, (0., KIT_RINGS)),
            "roomy" | "ringing" => (k.ring, (KIT_RINGS, EVER)),
            _ => continue,
        };
        out.ratio(x, span, format!("{word} {x:.0}"));
    }
    says(&mut out, &s.tags, &BRIGHTNESS, brightness(k.weight, KIT_BRIGHT));
    let told = ["dry", "roomy", "ringing"].into_iter();
    let told = told.filter(|t| s.tags.contains(t)).count();
    out.want(told == 1, "does not say how long it rings".into());
    out
}

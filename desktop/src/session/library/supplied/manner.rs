// SPDX-License-Identifier: GPL-3.0-or-later
//! How bright a sound is and how it moves, in the words that its tags have for
//! it. Every sound has one of each list, and it is the one that was measured.
use super::{aims::*, measure::*, sheet::Sheet, worth::Worth};

pub const BRIGHTNESS: [&str; 3] = ["dark", "mellow", "bright"];
pub const MOVEMENT: [&str; 4] = ["short", "fading", "moving", "still"];

pub fn brightness(weight: f64, edges: Span) -> &'static str {
    match weight {
        w if w < edges.0 => "dark",
        w if w < edges.1 => "mellow",
        _ => "bright",
    }
}
/// Milliseconds after the strike from which movement counts, and the frames over
/// which a level is taken: two turns of the lowest notes, so that these do not
/// tremble by themselves.
const FROM: f64 = 500.;
const LEVEL: usize = 1440;
/// How much it moves until it has died away, in dB: what goes up and down in the
/// spectrum, what trembles faster than the pictures of it can show, and for what
/// does not die away by itself how far some parts rise against others.
pub fn stirs(pcm: &[f32], all: &[Bands], fall: f64, ring: f64) -> f64 {
    let frames = |ms: f64| (ms / 1000. * crate::session::RATE as f64) as usize;
    let to = frames(ring).min(pcm.len() / 2);
    let Some(heard) = pcm.get(frames(FROM) * 2..to * 2) else {
        return 0.;
    };
    let part = &all[(frames(FROM) / HOP).min(all.len())..(to / HOP).min(all.len())];
    if part.len() < 8 {
        return 0.;
    }
    let levels: Vec<f64> = heard.chunks_exact(LEVEL * 2).map(level).collect();
    let trembles = level_moves(&levels);
    let drifts = match ring >= EVER && fall > FADES {
        true => drift(part),
        false => 0.,
    };
    motion(part).max(trembles).max(drifts)
}
fn level(c: &[f32]) -> f64 {
    db((c.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / c.len() as f64).sqrt())
}
/// How far levels are from the straight line through them.
fn level_moves(all: &[f64]) -> f64 {
    let (mean, slope) = line(all);
    let middle = (all.len() as f64 - 1.) / 2.;
    let each = all.iter().enumerate();
    let off = each.map(|(i, y)| (y - mean - slope * (i as f64 - middle)).powi(2));
    (off.sum::<f64>() / all.len() as f64).sqrt()
}
fn line(all: &[f64]) -> (f64, f64) {
    let n = all.len() as f64;
    let x = |i: usize| i as f64 - (n - 1.) / 2.;
    let each = || all.iter().enumerate();
    let slope = each().map(|(i, y)| x(i) * y).sum::<f64>();
    let all_x = each().map(|(i, _)| x(i) * x(i)).sum::<f64>();
    (all.iter().sum::<f64>() / n, slope / all_x.max(1e-9))
}
/// How far the bands that are heard go apart while the whole goes one way, told
/// as the same wave up and down would be.
fn drift(all: &[Bands]) -> f64 {
    let m = mean(all);
    let floor = m.iter().fold(-180f64, |a, x| a.max(*x)) - 35.;
    let one = |b: usize| {
        let y: Vec<f64> = all.iter().map(|p| p[b].max(floor - 15.)).collect();
        (m[b] - floor, line(&y).1)
    };
    let each: Vec<(f64, f64)> = (0..BANDS).filter(|b| m[*b] > floor).map(one).collect();
    let weight = each.iter().map(|x| x.0).sum::<f64>().max(1e-9);
    let whole = each.iter().map(|x| x.0 * x.1).sum::<f64>() / weight;
    let apart = each.iter().map(|x| x.0 * (x.1 - whole).abs()).sum::<f64>() / weight;
    apart * all.len() as f64 / 12f64.sqrt()
}
pub fn movement(stirs: f64, fall: f64, ring: f64) -> &'static str {
    match () {
        () if ring < BRIEFLY => "short",
        () if stirs >= MOVES => "moving",
        () if ring < EVER || fall <= FADES => "fading",
        () => "still",
    }
}
/// What has to be said about an effect, as it is too plain to be left out.
pub fn owed(w: &Worth) -> Vec<&'static str> {
    let twice = |word| super::worth::kept(w, word).is_some_and(|x| x.0 >= 1.);
    let all = [
        ("brighter", w.weight >= OWED),
        ("darker", w.weight <= -OWED),
        ("moving", twice("moving")),
    ];
    all.into_iter().filter(|x| x.1).map(|x| x.0).collect()
}
/// The word of a list that is true has to be there, and no other one of it.
pub fn says(out: &mut Sheet, tags: &[&str], list: &[&str], is: &str) {
    for word in list {
        match (tags.contains(word), *word == is) {
            (true, false) => out.want(false, format!("it is {is}, not {word}")),
            (false, true) => out.want(false, format!("does not say that it is {is}")),
            _ => {}
        }
    }
}

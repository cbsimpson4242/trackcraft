// SPDX-License-Identifier: GPL-3.0-or-later
//! What a split does to sound. Everything here is synthesized, so the numbers
//! tell how these mixes come apart, and nothing about any other music. Nobody
//! has listened to them.
use super::{
    job, mixes,
    mixes::Mix,
    spectrum::{add, without, Sizes, Sound},
    split::Chain,
    *,
};
use crate::session::{create, stretch::Progress, Track, RATE};
use anyhow::Result;

pub(super) fn track(name: &str, x: &[[f32; 2]]) -> Result<Track> {
    create(name.into(), |w| {
        for x in x.iter().flatten() {
            w.write_sample(*x)?;
        }
        Ok(())
    })
}
/// As a file with 24 bits has it.
pub(super) fn rounded(x: &[[f32; 2]]) -> Sound {
    let one = (1 << 23) as f32;
    let round = |x: &[f32; 2]| x.map(|x| (x * one).round() / one);
    x.iter().map(round).collect()
}
fn seconds(s: f64) -> usize {
    (s * f64::from(RATE)) as usize
}
/// The first one of `mixes::all`, which has everything in it.
fn full(length: f64) -> Mix {
    mixes::all(f64::from(RATE), length).remove(0)
}
/// Sizes that need only a moment, for what does not depend on them.
fn small() -> Sizes {
    Sizes {
        core: seconds(0.8),
        margin: seconds(0.3),
        ..Sizes::of(RATE, Quality::Fast)
    }
}
fn stretches(x: &[[f32; 2]], ways: Ways, sizes: &Sizes, threads: usize) -> Result<Vec<Sound>> {
    let t = track("Mix", x)?;
    let mut out = vec![vec![]; ways.stems().len()];
    let mut take = |stem: usize, at: u64, x: &[f32]| {
        assert_eq!(out[stem].len(), at as usize, "every stem comes in order");
        out[stem].extend_from_slice(x.as_chunks::<2>().0);
        Ok(())
    };
    let progress = Progress::default();
    progress.begin(x.len() as u64 * (sizes.rounds as u64 * 2 + 2));
    let all = (0, x.len() as u64);
    job::in_stretches(&t.media, all, ways, sizes, threads, &progress, &mut take)?;
    assert_eq!(progress.percent(), 100);
    Ok(out)
}
fn split(x: &[[f32; 2]], ways: Ways, quality: Quality) -> Result<Vec<Sound>> {
    stretches(x, ways, &Sizes::of(RATE, quality), 2)
}
fn total(stems: &[Sound]) -> Sound {
    let mut out = vec![[0f32; 2]; stems[0].len()];
    stems.iter().for_each(|s| add(&mut out, s));
    out
}
fn energy(x: &[[f32; 2]]) -> f64 {
    x.iter().flatten().map(|x| f64::from(*x).powi(2)).sum()
}
fn db(a: f64, b: f64) -> f64 {
    10. * (a.max(1e-30) / b.max(1e-30)).log10()
}

#[test]
fn stems_add_up_to_the_source_to_the_sample() -> Result<()> {
    let some = match cfg!(debug_assertions) {
        true => &Quality::ALL[..1],
        false => &Quality::ALL[..],
    };
    let x = full(if cfg!(debug_assertions) { 0.8 } else { 3. }).sum();
    for &quality in some {
        for ways in Ways::ALL {
            // Not one bit is lost of what a file with 24 bits holds.
            let exact = rounded(&x);
            let stems = split(&exact, ways, quality)?;
            assert_eq!(stems.len(), ways.stems().len());
            assert!(total(&stems) == exact, "{quality:?} {ways:?}");
            // Finer samples come back to within the last bit of full scale.
            let stems = split(&x, ways, quality)?;
            for (a, b) in total(&stems).iter().zip(&x) {
                for c in 0..2 {
                    assert!((a[c] - b[c]).abs() <= 1. / (1 << 24) as f32);
                }
            }
        }
    }
    Ok(())
}
#[test]
fn any_number_of_threads_and_every_run_give_the_same_samples() -> Result<()> {
    let x = full(if cfg!(debug_assertions) { 1.7 } else { 6. }).sum();
    let one = stretches(&x, Ways::Five, &small(), 1)?;
    for threads in [1, 2, 3, 8] {
        assert!(
            stretches(&x, Ways::Five, &small(), threads)? == one,
            "{threads}"
        );
    }
    // A stretch goes over into the next one without a step.
    let sizes = small();
    let whole = Sizes {
        core: x.len(),
        ..sizes
    };
    let whole = stretches(&x, Ways::Four, &whole, 1)?;
    let parts = stretches(&x, Ways::Four, &sizes, 2)?;
    let count = ((x.len() + sizes.core / 2) / sizes.core).max(1);
    assert!(count > 1);
    for (stem, (a, b)) in parts.iter().zip(&whole).enumerate() {
        let steps = |x: &Sound, at: usize| {
            let near = &x[at - 40..at + 40];
            let all = near.windows(2).map(|w| (w[1][0] - w[0][0]).abs());
            all.fold(0f32, f32::max)
        };
        for k in 1..count {
            let at = x.len() * k / count;
            assert!(
                steps(a, at) < steps(b, at) * 2. + 0.01,
                "stem {stem} at {at}"
            );
        }
    }
    Ok(())
}
#[test]
fn silence_stays_silent_and_the_shortest_sounds_work() -> Result<()> {
    for ways in Ways::ALL {
        let stems = split(&vec![[0.; 2]; seconds(1.)], ways, Quality::Normal)?;
        assert!(stems.iter().flatten().all(|x| *x == [0.; 2]));
    }
    for len in [1, 2, 7, 100, 1023, 5000] {
        let x: Sound = (0..len)
            .map(|i| {
                [
                    ((i * i) as f32 * 0.37).sin() * 0.5,
                    (i as f32 * 0.11).cos() * 0.25,
                ]
            })
            .collect();
        let x = rounded(&x);
        for quality in Quality::ALL {
            let stems = split(&x, Ways::Five, quality)?;
            assert!(stems.iter().all(|s| s.len() == len));
            assert!(total(&stems) == x, "{len} {quality:?}");
        }
    }
    Ok(())
}
#[test]
fn every_stem_keeps_its_place_between_the_sides() -> Result<()> {
    let m = full(if cfg!(debug_assertions) { 1. } else { 3. });
    // One side alone: nothing may leak to the other.
    let left: Sound = m.sum().iter().map(|x| [x[0], 0.]).collect();
    for s in split(&left, Ways::Five, Quality::Fast)? {
        assert!(s.iter().all(|x| x[1].abs() < 1e-6));
    }
    // Drums that are twice as loud on the left are so in every stem.
    let drums: Sound = m.sources[0].iter().map(|x| [x[0], x[0] / 2.]).collect();
    for s in split(&drums, Ways::Four, Quality::Fast)? {
        assert!(s.iter().all(|x| (x[0] / 2. - x[1]).abs() < 1e-5));
    }
    Ok(())
}
#[test]
fn a_hit_stays_where_it_was() -> Result<()> {
    // A click of a few samples, and a noise that dies away, on a chord.
    let mut x: Sound = (0..seconds(1.5))
        .map(|i| {
            let t = i as f64 / f64::from(RATE);
            let tone = |hz: f64| (std::f64::consts::TAU * hz * t).sin() * 0.05;
            [(tone(220.) + tone(277.2)) as f32; 2]
        })
        .collect();
    let mut seed = 5u32;
    let hits = [seconds(0.5), seconds(1.)];
    let mut tops = vec![];
    for (n, &at) in hits.iter().enumerate() {
        for i in 0..seconds(0.04) {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let noise = seed as i32 as f32 / i32::MAX as f32;
            let fade = (-(i as f32) / if n == 0 { 40. } else { 400. }).exp();
            let y = noise * fade * 0.6 + if i == 0 { 0.8 } else { 0. };
            x[at + i] = x[at + i].map(|x| x + y);
        }
        let near = at..at + seconds(0.03);
        tops.extend(near.max_by(|a, b| x[*a][0].total_cmp(&x[*b][0])));
    }
    for quality in Quality::ALL {
        let drums = &split(&x, Ways::Four, quality)?[0];
        for (at, top) in hits.into_iter().zip(tops.iter().copied()) {
            let near = at - seconds(0.03)..at + seconds(0.03);
            let peak = near
                .clone()
                .max_by(|a, b| drums[*a][0].total_cmp(&drums[*b][0]));
            let off = peak.unwrap().abs_diff(top);
            assert!(off <= 1, "{quality:?}: {off} samples off");
            // What sounds ahead of it is far below it.
            let ahead = &drums[at - seconds(0.03)..at - 24];
            let loud = ahead.iter().fold(0f32, |a, x| a.max(x[0].abs()));
            assert!(
                loud < drums[top][0] * 0.1,
                "{quality:?}: {loud} ahead of it"
            );
        }
    }
    Ok(())
}
#[test]
fn a_split_stops_when_it_is_told_to() -> Result<()> {
    let t = track("Mix", &full(0.5).sum())?;
    let progress = Progress::default();
    progress.cancel();
    let all = (0, t.media.frames);
    let what = (Ways::Four, Quality::Fast);
    let done = job::separate(&t.media, all, what, 2, &progress, &mut |_, _, _| Ok(()));
    assert!(done.unwrap_err().to_string().contains("Cancelled"));
    Ok(())
}
#[test]
fn both_sides_alike_are_mono() -> Result<()> {
    let m = full(0.5).sum();
    let one: Sound = m.iter().map(|x| [x[0]; 2]).collect();
    let (wide, mono) = (track("Wide", &m)?, track("Mono", &one)?);
    assert!(!job::mono(&wide.media, (0, wide.media.frames))?);
    assert!(job::mono(&mono.media, (0, mono.media.frames))?);
    Ok(())
}

/// Shares in percent of the energy of a source that arrive in drums, bass,
/// voice and the rest, and how far each stem is from its source in decibels.
/// Of a source that is not there, the level of the stem against the mix.
struct Table {
    name: &'static str,
    there: [bool; 4],
    shares: [[f64; 4]; 4],
    off: [f64; 4],
}
fn measure(m: &Mix, quality: Quality) -> Table {
    let sizes = Sizes::of(RATE, quality);
    let x = m.sum();
    let chain = Chain::new(&x, &sizes, &mut || true).unwrap();
    let four = |x: &[[f32; 2]]| {
        let [drums, bass, voice, mut rest, loose] = chain.part(x);
        add(&mut rest, &loose);
        [drums, bass, voice, rest]
    };
    let stems = four(&x);
    let all = energy(&x);
    let mut t = Table {
        name: m.name,
        there: [false; 4],
        shares: [[0.; 4]; 4],
        off: [0.; 4],
    };
    for (i, source) in m.sources.iter().enumerate() {
        let own = energy(source);
        t.there[i] = own > 0.;
        if t.there[i] {
            let parts = four(source);
            t.shares[i] = [0, 1, 2, 3].map(|k| energy(&parts[k]) / own * 100.);
            t.off[i] = db(own, energy(&without(&stems[i], source)));
        } else {
            t.off[i] = db(energy(&stems[i]), all);
        }
    }
    t
}
impl std::fmt::Display for Table {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let names = ["drums", "bass", "voice", "chords"];
        writeln!(f, "{}", self.name)?;
        for (i, name) in names.iter().enumerate() {
            if self.there[i] {
                let [a, b, c, d] = self.shares[i];
                let off = self.off[i];
                writeln!(f, "  {name:7}{a:7.1}{b:7.1}{c:7.1}{d:7.1}   {off:5.1} dB")?;
            } else {
                writeln!(f, "  no {name:32}  {:5.1} dB", self.off[i])?;
            }
        }
        Ok(())
    }
}
/// The bounds that hold are a little below what was measured when the method
/// was settled. A change that makes a mix worse shows here.
#[test]
#[cfg_attr(debug_assertions, ignore = "takes minutes unless optimized")]
fn sources_arrive_in_their_own_stems() -> Result<()> {
    let mixes = mixes::all(f64::from(RATE), 12.);
    let mut found = vec![];
    for quality in Quality::ALL {
        let next = std::sync::atomic::AtomicUsize::new(0);
        let done = std::sync::Mutex::new(vec![]);
        std::thread::scope(|s| {
            for _ in 0..job::threads() {
                s.spawn(|| loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(m) = mixes.get(i) else { break };
                    let t = measure(m, quality);
                    done.lock().unwrap().push((i, t));
                });
            }
        });
        let mut done = done.into_inner()?;
        done.sort_by_key(|d| d.0);
        println!("{quality:?}: % of each source in drums, bass, voice, rest; stem against source");
        done.iter().for_each(|d| print!("{}", d.1));
        found.push(done.into_iter().map(|d| d.1).collect::<Vec<_>>());
    }
    for ((quality, tables), held) in Quality::ALL.iter().zip(&found).zip(&HELD) {
        assert_eq!(tables.len(), held.len());
        for (t, held) in tables.iter().zip(held) {
            for i in 0..4 {
                let (own, off) = held[i];
                let says = format!("{quality:?}, {}, stem {i}", t.name);
                if t.there[i] {
                    assert!(t.shares[i][i] >= own, "{says}: {:.1} %", t.shares[i][i]);
                    assert!(t.off[i] >= off, "{says}: {:.1} dB", t.off[i]);
                } else {
                    assert!(t.off[i] <= off, "{says}: {:.1} dB", t.off[i]);
                }
            }
        }
    }
    Ok(())
}
/// For each quality, mix and stem: of a source that is there, how many percent
/// of its energy arrive in its own stem at least, and how many decibels lie
/// between it and what is wrong in that stem. Of one that is not there, how
/// loud its stem may be at most, in decibels against the mix.
#[rustfmt::skip]
const HELD: [[[(f64, f64); 4]; 9]; 3] = [
    // Fast
    [
        [(57., 5.5), (71., 9.5), (47., 6.), (46., 4.5)], // full, wide chords
        [(57., 6.), (73., 9.5), (57., 4.5), (45., 3.5)], // full, mono
        [(57., 6.5), (76., 10.5), (0., -34.), (0., -24.)], // drums and bass
        [(0., -17.), (0., -13.), (52., 6.5), (69., 6.)], // voice and chords
        [(57., 6.), (72., 9.5), (0., -23.), (47., 5.5)], // no voice
        [(0., -15.), (0., -20.), (74., 13.), (0., -25.)], // voice alone
        [(85., 15.), (0., -16.), (0., -28.), (0., -20.)], // drums alone
        [(0., -18.), (86., 18.), (0., -41.), (0., -30.)], // bass alone
        [(0., -31.), (0., -10.), (0., -12.), (72., 8.5)], // chords alone
    ],
    // Normal
    [
        [(55., 6.5), (77., 10.), (57., 6.), (58., 5.)], // full, wide chords
        [(55., 6.5), (78., 10.), (68., 4.), (51., 3.5)], // full, mono
        [(54., 6.5), (79., 10.5), (0., -27.), (0., -24.)], // drums and bass
        [(0., -21.), (0., -25.), (61., 7.), (79., 7.5)], // voice and chords
        [(55., 6.5), (78., 10.), (0., -20.), (57., 6.5)], // no voice
        [(0., -18.), (0., -22.), (84., 16.), (0., -26.)], // voice alone
        [(83., 15.), (0., -17.), (0., -23.), (0., -20.)], // drums alone
        [(0., -16.), (86., 16.), (0., -33.), (0., -31.)], // bass alone
        [(0., -31.), (0., -23.), (0., -12.), (78., 12.)], // chords alone
    ],
    // Careful
    [
        [(58., 6.5), (79., 10.), (60., 6.5), (59., 5.5)], // full, wide chords
        [(58., 6.5), (79., 10.5), (74., 4.5), (50., 3.5)], // full, mono
        [(58., 6.5), (80., 11.), (0., -26.), (0., -24.)], // drums and bass
        [(0., -22.), (0., -26.), (63., 7.), (78., 7.5)], // voice and chords
        [(58., 6.5), (79., 10.), (0., -20.), (57., 6.5)], // no voice
        [(0., -20.), (0., -23.), (86., 17.), (0., -26.)], // voice alone
        [(85., 14.5), (0., -17.), (0., -22.), (0., -20.)], // drums alone
        [(0., -17.), (87., 16.5), (0., -32.), (0., -33.)], // bass alone
        [(0., -30.), (0., -23.), (0., -11.), (77., 11.)], // chords alone
    ],
];

/// Set in a copy of the test program that only splits one long clip.
const LONG: &str = "TRACKCRAFT_TEST_LONG_SPLIT";
/// Peak of the memory of a program that makes and splits a clip, in MiB, and
/// how long the split took.
fn room(seconds: usize, quality: usize) -> Result<(f64, f64)> {
    let name = std::thread::current().name().unwrap_or_default().to_owned();
    let run = std::process::Command::new(std::env::current_exe()?)
        .args(["--exact", &name, "--nocapture", "--include-ignored"])
        .env(LONG, format!("{seconds} {quality}"))
        .output()?;
    let said = String::from_utf8(run.stdout)?;
    let at = said.find("room ").expect(&said) + 5;
    let mut n = said[at..].split_whitespace().map(|n| n.parse::<f64>());
    Ok((n.next().unwrap()?, n.next().unwrap()?))
}
/// Ten minutes of audio alone are 220 MiB, and four stems of it 880.
#[test]
#[cfg_attr(debug_assertions, ignore = "takes minutes unless optimized")]
fn ten_minutes_need_no_more_room_than_one() -> Result<()> {
    if let Ok(told) = std::env::var(LONG) {
        let (length, quality) = told.split_once(' ').unwrap();
        let x = full(10.).sum();
        let t = create("Long".into(), |w| {
            let whole = x.iter().cycle().take(seconds(length.parse()?));
            for x in whole.flatten() {
                w.write_sample(*x)?;
            }
            Ok(())
        })?;
        let mut s = crate::session::Session::default();
        s.tracks.push(t);
        let plan = std::sync::Arc::new(s.split_plan(&place::Order {
            what: place::What::Clips(vec![(0, 0)]),
            ways: Ways::Four,
            quality: Quality::ALL[quality.parse::<usize>()?],
        })?);
        let dir = tempfile::tempdir()?;
        let begun = std::time::Instant::now();
        plan.run(None, dir.path(), &Progress::default())?;
        let took = begun.elapsed().as_secs_f64();
        let status = std::fs::read_to_string("/proc/self/status")?;
        let peak = status.lines().find_map(|l| l.strip_prefix("VmHWM:"));
        let peak = peak
            .unwrap()
            .trim()
            .trim_end_matches(" kB")
            .parse::<f64>()?;
        println!("room {:.1} {took:.2}", peak / 1024.);
        return Ok(());
    }
    let (one, took) = room(60, 0)?;
    let (ten, longer) = room(600, 0)?;
    println!("Fast: a minute takes {one} MiB, {took} s; ten take {ten} MiB, {longer} s");
    for (i, quality) in Quality::ALL.iter().enumerate().skip(1) {
        let (peak, took) = room(60, i)?;
        println!("{quality:?}: a minute takes {peak} MiB, {took} s");
        assert!(peak < 1_200., "{quality:?}: {peak} MiB");
    }
    assert!(ten < one + 60. && ten < 800., "{one} and {ten} MiB");
    Ok(())
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! How clean tables play at every rate, what the largest one takes, files that
//! lie, and tables that are made in the program.
use super::*;
use crate::{
    audio::{
        instruments::{still, Act, Event, Host, Kind as Instrument, Patch, Program},
        modular::{self, dsp::fft, Cable, Engine, Kind, Node},
        pace,
    },
    session::{rate::Rate, RATE},
};
use std::path::Path;

const RATES: [u32; 3] = [44_100, 48_000, 96_000];

fn hertz(key: u8) -> f64 {
    440. * ((key as f64 - 69.) / 12.).exp2()
}
/// Everything below `most` hertz that belongs to no harmonic, in decibels below
/// the whole.
fn strays(x: &[f32], rate: f64, f: f64, most: f64) -> f64 {
    const N: usize = 1 << 15;
    let turn = |k: f64, i: usize| (TAU * k * i as f64 / N as f64).cos();
    let window =
        |i| 0.35875 - 0.48829 * turn(1., i) + 0.14128 * turn(2., i) - 0.01168 * turn(3., i);
    let mut re: Vec<f64> = (0..N).map(|i| x[i] as f64 * window(i)).collect();
    let mut im = vec![0.; N];
    fft(&mut re, &mut im, -1.);
    let bin = rate / N as f64;
    let (mut all, mut stray) = (0., 0.);
    for k in 8..N / 2 {
        let power = re[k].powi(2) + im[k].powi(2);
        let at = k as f64 * bin;
        let near = (at / f).round().max(1.) * f;
        all += power;
        if (at - near).abs() > 8. * bin && at < most {
            stray += power;
        }
    }
    10. * (stray.max(1e-30) / all).log10()
}
fn on(key: u8, id: u64) -> Event {
    Event {
        at: 0,
        act: Act::On {
            key,
            velocity: 127,
            time: 0,
            curves: still(),
            carry: Default::default(),
        },
        channel: 0,
        tag: 0,
        id,
    }
}
fn hold(p: &Patch, rate: Rate, key: u8, frames: usize) -> Vec<f32> {
    let mut host = Host::new(Program::at_rate(p, vec![], 3, 120, rate).unwrap());
    host.event(&on(key, 1));
    let mut out = vec![[0.; 2]; frames];
    out.chunks_mut(200).for_each(|b| host.render(b, None));
    out.iter().map(|y| y[0]).collect()
}
fn bare(own: Option<&Own>, set: &[(&str, f32)]) -> Patch {
    let mut p = Patch::new(Instrument::Wavetable).with(&[
        ("filter.cutoff", 20_000.),
        ("filter.mode", 0.),
        ("filter.resonance", 0.),
        ("filter.envelope", 0.),
        ("filter.track", 0.),
        ("amp_env.sustain", 100.),
        ("amp_env.attack", 0.),
        ("osc1.level", 100.),
    ]);
    p = p.with(set);
    p.waves[0] = own.cloned();
    p
}
fn module(own: Option<&Own>, rate: Rate, key: u8, frames: usize, table: f32) -> Vec<f32> {
    let mut p = modular::Patch {
        enabled: true,
        ..Default::default()
    };
    let mut osc = Node::new(Kind::Wavetable);
    osc.waves = own.cloned();
    osc.params[4] = table;
    let osc = p.add(osc).unwrap();
    let out = p.add(Node::new(Kind::Output)).unwrap();
    let (from, to) = (p.nodes[osc].id, p.nodes[out].id);
    p.cables.push(Cable {
        from,
        output: 0,
        to,
        input: 0,
        amount: 1.,
    });
    let mut engine = Engine::wide(&p, 120, rate, false).unwrap();
    let mut pcm = vec![0f32; frames * 2];
    for (b, pcm) in pcm.chunks_mut(512).enumerate() {
        let on = [(0, key, 127)];
        engine.process(pcm, if b == 0 { &on } else { &[] }, b as u64 * 256);
    }
    pcm.chunks_exact(2).map(|f| f[0]).collect()
}
fn row(count: usize, size: usize, f: impl Fn(usize, f64) -> f64) -> Vec<f32> {
    let all = (0..count * size).map(|i| f(i / size, (i % size) as f64 / size as f64) as f32);
    all.collect()
}
fn wav(path: &Path, pcm: &[f32]) -> Result<()> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 44_100,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut out = hound::WavWriter::create(path, spec)?;
    pcm.iter().try_for_each(|x| out.write_sample(*x))?;
    out.finalize()?;
    Ok(())
}

/// A saw is the worst that a cycle can hold, and the highest octaves are the
/// worst that can be asked of it. At each rate what folds back stays below what
/// is said in the help, and the fixed tables are measured the same way.
#[test]
fn tables_stay_clean_at_every_rate_in_the_highest_octaves() {
    let saw = Own::new("saw", &row(2, 2048, |_, t| 1. - 2. * t), 2048).unwrap();
    let comb = supply::find("Saw over saw, far").unwrap();
    for hz in RATES {
        let rate = Rate::try_from(hz).unwrap();
        let mut worst = [f64::MIN; 4];
        for key in [81, 93, 101, 105, 109, 113, 117, 120, 124, 127] {
            let mut look = |i: usize, y: Vec<f32>| {
                let stray = strays(&y[4_000..], f64::from(hz), hertz(key), 18_000.);
                worst[i] = worst[i].max(stray);
            };
            look(0, hold(&bare(Some(&saw), &[]), rate, key, 40_000));
            look(0, hold(&bare(Some(comb), &[]), rate, key, 40_000));
            look(1, module(Some(&saw), rate, key, 40_000, 0.));
            // The last cycle of "Classic" is a saw in both places.
            let fixed = bare(None, &[("osc1.position", 100.)]);
            look(2, hold(&fixed, rate, key, 40_000));
            look(3, module(None, rate, key, 40_000, 0.));
        }
        println!(
            "{hz} Hz, below the whole up to 18 kHz: own tables {:.1} dB in the instrument and \
             {:.1} dB in a patch, fixed tables {:.1} dB and {:.1} dB",
            worst[0], worst[1], worst[2], worst[3]
        );
        assert!(worst[0] < -80. && worst[1] < -80., "{hz}: {worst:?}");
    }
}

/// The place in the table goes from one end to the other thirty times a second.
/// A click would be a corner in the sound that no cycle has by itself.
#[test]
fn a_fast_change_of_the_place_makes_no_click() {
    let two = |k: usize, t: f64| match k % 2 {
        0 => (TAU * t).sin(),
        _ => -(TAU * t).sin() * 0.5,
    };
    let own = Own::new("two", &row(8, 2048, two), 2048).unwrap();
    // How far each sample is from the line through its neighbours.
    let corner = |y: &[f32]| {
        let all = y[4_800..]
            .windows(3)
            .map(|w| (w[0] + w[2] - 2. * w[1]).abs());
        let loud = y[4_800..].iter().fold(0f32, |a, x| a.max(x.abs()));
        all.fold(0f32, f32::max) / loud
    };
    for (blend, how) in modular::dsp::BLENDS.iter().enumerate() {
        let set = |deep: f32, moves: f32| {
            [
                ("waves.moves", moves),
                ("osc1.position", 50.),
                ("waves.blend", blend as f32),
                ("lfo1.rate", 30.),
                ("lfo1_to.shape", deep),
            ]
        };
        let play = |deep, moves| {
            let p = bare(Some(&own), &set(deep, moves));
            corner(&hold(&p, Rate::FILE, 57, 48_000))
        };
        let (still, steps, fast) = (play(0., 1.), play(50., 0.), play(50., 1.));
        println!(
            "{how}: corners of {still:.5} at rest, and at 30 turns a second of {steps:.5} in \
             steps and {fast:.5} smoothly"
        );
        // A click from full scale to full scale would have 2. A change over in
        // a sixteenth of the way is quicker than the rest.
        let most = if blend == 1 { 0.2 } else { 0.04 };
        assert!(fast < most, "{how}: {fast}");
    }
}

fn largest() -> Own {
    // Phases of their own in each cycle, so that the blend by harmonics needs
    // a second set of waves.
    let one = |k: usize, t: f64| {
        let turn = k as f64 * 0.37;
        1. - 2. * (t + turn).fract() + 0.3 * (TAU * (3. * t + turn * 2.)).sin()
    };
    Own::new("largest", &row(MOST, 2048, one), 2048).unwrap()
}
#[test]
fn the_largest_table_takes_what_is_said_and_plays_fast_enough() {
    let own = largest();
    assert_eq!((own.cycles(), own.size()), (MOST, 2048));
    let start = pace::worked();
    let table = own.table().unwrap();
    let took = pace::worked() - start;
    let bytes = table.size() * 4;
    println!(
        "{} MB to play, made in {:.2} s",
        bytes >> 20,
        took.as_secs_f64()
    );
    assert!(bytes <= HEAVY, "{bytes}");
    // Longer cycles are fewer, so nothing is larger.
    let long = Own::new("long", &row(MOST, LONGEST, |_, t| 1. - 2. * t), LONGEST).unwrap();
    assert_eq!(long.cycles(), MOST * 2048 / LONGEST);
    for how in 0..3 {
        let mut p = bare(
            Some(&own),
            &[("waves.blend", how as f32), ("osc2.level", 80.)],
        );
        p.waves[1] = Some(own.clone());
        p.set("voice.count", 64.);
        p.set("lfo1_to.shape", 50.);
        p.set("waves.moves", f32::from(how == 2));
        let mut best = 0f64;
        for _ in 0..4 {
            let mut host = Host::new(Program::new(&p, vec![], 3, 120).unwrap());
            let start = pace::worked();
            for i in 0..64 {
                host.event(&on(30 + i as u8, i + 1));
            }
            let mut out = vec![[0f32; 2]; RATE as usize];
            out.chunks_mut(256).for_each(|b| host.render(b, None));
            assert!(out.iter().flatten().all(|x| x.is_finite()));
            best = best.max(1. / (pace::worked() - start).as_secs_f64());
        }
        println!("blend {how}: 64 voices at {best:.1} times realtime");
        if !cfg!(debug_assertions) {
            assert!(best > 2., "only {best:.1} times realtime");
        }
    }
}

#[test]
fn files_that_lie_about_their_length_are_refused_first() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("liar.wav");
    let head = |channels: u16, bits: u16, data: u32| {
        let mut b = b"RIFF".to_vec();
        b.extend(data.saturating_add(36).to_le_bytes());
        b.extend(b"WAVEfmt ");
        b.extend(16u32.to_le_bytes());
        b.extend(1u16.to_le_bytes());
        b.extend(channels.to_le_bytes());
        b.extend(44_100u32.to_le_bytes());
        let block = channels.wrapping_mul(bits / 8);
        b.extend((44_100u32.wrapping_mul(u32::from(block))).to_le_bytes());
        b.extend(block.to_le_bytes());
        b.extend(bits.to_le_bytes());
        b.extend(b"data");
        b.extend(data.to_le_bytes());
        b
    };
    let refused = |bytes: &[u8]| -> Result<String> {
        std::fs::write(&path, bytes)?;
        let said = import(&path, None).err().context("it was taken")?;
        // Nobody wants to read the inside of a program.
        let said = said.to_string();
        assert!(!said.is_empty() && !said.contains("panicked"));
        Ok(said)
    };
    // Broken ones: nothing, half a header, no channels, no sound, no layout.
    refused(b"")?;
    refused(b"RIFF\xff\xff\xff\xffWAVE")?;
    refused(&head(1, 16, 0))?;
    refused(&head(0, 16, 4_096))?;
    refused(&head(65_535, 32, 4_096))?;
    refused(&head(1, 0, 4_096))?;
    refused(b"FORM\xff\xff\xff\xffAIFFCOMM\xff\xff\xff\xff")?;
    refused(b"fLaC\x00\xff\xff\xff\xff\xff\xff\xff\xff")?;
    // A file that says, and has, more than there is room for takes no memory.
    // It has holes instead of sound.
    let bytes = (files::LONG as u32 + 1) * 2;
    std::fs::write(&path, head(1, 16, bytes))?;
    let f = std::fs::OpenOptions::new().write(true).open(&path)?;
    f.set_len(44 + u64::from(bytes))?;
    let start = pace::worked();
    let said = import(&path, None).err().context("it was taken")?;
    assert!(said.to_string().contains("too long"), "{said}");
    assert!(
        (pace::worked() - start).as_millis() < 20,
        "it was read first"
    );
    // One that says more than it has does not get memory for it either.
    let mut short = head(1, 16, bytes - 2);
    short.extend([1; 100]);
    std::fs::write(&path, &short)?;
    let _ = import(&path, None);
    Ok(())
}
#[test]
fn the_length_of_a_cycle_is_found() {
    let voice = |k: usize, t: f64| {
        let all = (1..20).map(|h| {
            let level = (-((h as f64 - 3. - k as f64 * 0.2) / 3.).powi(2)).exp();
            level * (TAU * h as f64 * t).sin() + 0.3 * level * (TAU * h as f64 * t).cos()
        });
        all.sum::<f64>() * 0.3
    };
    for (count, size) in [
        (40, 600),
        (20, 1024),
        (9, 512),
        (64, 337),
        (129, 128),
        (12, 2000),
    ] {
        let pcm = row(count, size, voice);
        assert_eq!(Layout::guess(&pcm), Layout::Row(size), "{count} of {size}");
        // A rest at the end is no cycle, and hides nothing.
        let mut more = pcm.clone();
        more.extend(&pcm[..size / 3]);
        let size = match Layout::guess(&more) {
            Layout::Row(n) => n,
            Layout::Single => 0,
        };
        assert_eq!(size, pcm.len() / count, "{count} of {size} and a rest");
    }
    // Rows of the usual lengths are never split further: an octave too high is
    // worse than two cycles in one.
    assert_eq!(Layout::guess(&row(128, 128, voice)), Layout::Row(256));
    // One cycle, noise and silence are nothing in a row.
    assert_eq!(Layout::guess(&row(1, 1200, voice)), Layout::Single);
    let noise = |n: usize| -> Vec<f32> { (0..n).map(|i| dsp::random(5, i as u64)).collect() };
    assert_eq!(Layout::guess(&noise(5_001)), Layout::Single);
    assert_eq!(Layout::guess(&noise(50_001)), Layout::Row(2048));
    assert_eq!(Layout::guess(&vec![0.; 50_001]), Layout::Row(2048));
    assert_eq!(Layout::guess(&vec![f32::NAN; 50_001]), Layout::Row(2048));
}
#[test]
fn a_folder_of_cycles_is_a_table_in_the_order_of_the_names() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let put = |name: &str, size: usize, h: usize| {
        let one = row(1, size, |_, t| 0.5 * (TAU * h as f64 * t).sin());
        wav(&dir.path().join(name), &one)
    };
    assert!(load(dir.path(), None).is_err(), "nothing in it");
    // As people count, 10 comes after 9.
    for h in [1usize, 2, 9, 10, 11] {
        put(&format!("Wave {h}.wav"), [600, 256, 2048][h % 3], h)?;
    }
    wav(&dir.path().join("Wave 12.wav"), &vec![0.1; LONGEST + 1])?;
    std::fs::write(dir.path().join("Wave 13.wav"), "no sound")?;
    std::fs::write(dir.path().join("Read me.txt"), "no sound")?;
    std::fs::create_dir(dir.path().join("More.wav"))?;
    let (own, found) = load(dir.path(), None)?;
    let found = found.context("a folder")?;
    assert_eq!((found.used, found.refused, found.left), (5, 2, 0));
    assert_eq!((own.cycles(), own.size()), (5, 2048));
    for (i, want) in [1usize, 2, 9, 10, 11].into_iter().enumerate() {
        let h = own.parts(i);
        for k in 1..20 {
            let level = sheet::polar(&h, k).0;
            let want = if k == want { 1. } else { 0. };
            assert!((level - want).abs() < 2e-3, "{i}, {k}: {level}");
        }
    }
    // More than fit are left out evenly, the first and the last stay.
    let many = tempfile::tempdir()?;
    for i in 0..300 {
        let one = row(1, 64, |_, t| (i as f64 + 1.) / 300. * (TAU * t).sin());
        wav(&many.path().join(format!("{i}.wav")), &one)?;
    }
    let (own, found) = load(many.path(), None)?;
    assert_eq!((own.cycles(), found.context("a folder")?.left), (MOST, 44));
    let loud = |i: usize| sheet::polar(&own.parts(i), 1).0;
    assert!(loud(0) < 0.005 && loud(MOST - 1) > 0.999);
    Ok(())
}

fn level(own: &Own, i: usize, h: usize) -> f64 {
    sheet::polar(&own.parts(i), h).0
}
#[test]
fn every_change_of_a_table_does_what_it_says() -> Result<()> {
    use sheet::Fill;
    let near = |a: f64, b: f64| assert!((a - b).abs() < 2e-3, "{a} instead of {b}");
    let one = Own::sine("  ")?;
    assert_eq!(
        (&*one.name, one.cycles(), one.size()),
        ("Wavetable", 1, 2048)
    );
    near(level(&one, 0, 1), 1.);
    // Bars set the level and the phase and leave the rest.
    let two = one
        .doubled(0, 4)?
        .barred(4, &[(1, 0.2, 0.25), (3, 0.6, 0.5)])?;
    assert_eq!(two.cycles(), 5);
    let h = two.parts(4);
    for (k, level, phase) in [(1, 0.2, 0.25), (3, 0.6, 0.5)] {
        let (l, p) = sheet::polar(&h, k);
        near(l, level);
        near(p, phase);
    }
    near(level(&two, 0, 1), 1.);
    // Two ways to fill what lies between.
    let straight = two.filled(4, 0, Fill::Crossfade)?;
    let (a, b, m) = (two.cycle(0), two.cycle(4), straight.cycle(2));
    for i in 0..2048 {
        assert!((m[i] - (a[i] + b[i]) / 2.).abs() < 1e-3);
    }
    let levels = two.filled(0, 4, Fill::Spectrum)?;
    for i in 0..5 {
        near(level(&levels, i, 1), 1. - 0.2 * i as f64);
        near(level(&levels, i, 3), 0.15 * i as f64);
    }
    assert!(two.filled(1, 2, Fill::Spectrum).is_err(), "nothing between");
    // The ends stay to the bit.
    for x in [&straight, &levels] {
        assert!(x.cycle(0) == two.cycle(0) && x.cycle(4) == two.cycle(4));
    }
    // A drawing of any length.
    let drawn = two.redrawn(1, &row(1, 100, |_, t| 0.5 * (TAU * 2. * t).sin()))?;
    near(level(&drawn, 1, 2), 0.5);
    let less = two.without(0)?;
    assert!(less.cycles() == 4 && less.cycle(3) == two.cycle(4));
    assert!(one.without(0).is_err() && one.without(1).is_err());
    // Each at full scale, without what stands still.
    let aside = row(3, 256, |k, t| 0.1 * (k + 1) as f64 * (TAU * t).sin() + 0.2);
    let aside = Own::new("x", &aside, 256)?;
    let mean = |own: &Own, i: usize| own.cycle(i).iter().sum::<f32>() / own.size() as f32;
    assert!(mean(&aside, 0) > 0.3);
    let even = aside.centred()?.evened()?;
    for i in 0..3 {
        assert!(mean(&even, i).abs() < 1e-4);
        near(level(&even, i, 1), 1.);
    }
    // Shapes that begin somewhere else are turned to the same place.
    let shape = |t: f64| 0.5 * (TAU * t).sin() + 0.3 * (TAU * 2. * t + 0.4).sin();
    let late = row(6, 256, |k, t| shape(t + k as f64 * 0.13));
    let late = Own::new("late", &late, 256)?;
    let there = late.started()?;
    for i in 1..6 {
        for (a, b) in there.cycle(0).iter().zip(there.cycle(i)) {
            assert!((a - b).abs() < 3e-3, "{a} {b}");
        }
    }
    // Phases that agree keep every level and never cancel.
    let agreed = late.agreed()?;
    for i in 0..6 {
        for h in [1, 2] {
            let ratio = level(&agreed, i, h) / level(&agreed, 0, h);
            near(ratio, level(&late, i, h) / level(&late, 0, h));
        }
        near(
            sheet::polar(&agreed.parts(i), 2).1,
            sheet::polar(&agreed.parts(0), 2).1,
        );
    }
    // Limits.
    assert!(one.doubled(0, MOST).is_err() && one.doubled(0, MOST - 1).is_ok());
    let long = Own::new("l", &row(2, LONGEST, |_, t| t - 0.5), LONGEST)?;
    assert_eq!(long.room(), 64);
    assert!(long.doubled(0, 63).is_err() && long.doubled(0, 62).is_ok());
    for bad in [
        (0, 0.5, 0.),
        (5_000, 0.5, 0.),
        (1, f64::NAN, 0.),
        (1, 0.5, f64::INFINITY),
    ] {
        assert!(one.barred(0, &[bad]).is_err(), "{bad:?}");
    }
    assert!(one.barred(0, &[(1, 0., 0.)]).is_err(), "all silent");
    assert!(one.redrawn(0, &[f32::NAN; 64]).is_err());
    assert!(one.redrawn(3, &[0.5; 64]).is_err());
    Ok(())
}
#[test]
fn an_expression_makes_a_table() -> Result<()> {
    use formula::Formula;
    let at = |text: &str, x: f64, y: f64| Formula::read(text).map(|f| f.at(x, y));
    for (text, want) in [
        ("1+2*3", 7.),
        ("(1+2)*3", 9.),
        ("2^3^2", 512.),
        ("-2^2", -4.),
        ("2^-1", 0.5),
        ("7%3 + -1%3", 3.),
        ("10-4-3", 3.),
        ("x*4 + y", 1.5),
        ("(x<y) + (x>y)*10", 1.),
        (" MIN(3, max(1,2)) ", 2.),
        ("clamp(5, 0, 1) + mix(2, 4, y)", 4.),
        ("square(0.1) + square(0.6) + saw(0)", 1.),
        ("tri(0.25) - tri(0.75)", 2.),
        ("sin(tau*x) + cos(pi)", 0.),
        ("mod(-1, 4) + fract(2.25)", 3.25),
        (
            "abs(-2) + sign(-3) + floor(1.5) + ceil(1.5) + round(1.6)",
            6.,
        ),
        ("sqrt(16) + pow(2,3) + ln(exp(2))", 14.),
        ("tanh(0) + atan(0) + tan(0)", 0.),
    ] {
        let got = at(text, 0.25, 0.5)?;
        assert!((got - want).abs() < 1e-9, "{text}: {got} instead of {want}");
    }
    assert_eq!(at("rand(3)", 0., 0.)?, at("rand(3.9)", 0., 0.)?);
    let own = Formula::read("sin(tau*x)*(1-y) + sin(tau*3*x)*y")?.table("Mine", 5)?;
    assert_eq!((own.cycles(), own.size(), &*own.name), (5, 2048, "Mine"));
    assert!((level(&own, 1, 1) - 0.75).abs() < 1e-3 && (level(&own, 1, 3) - 0.25).abs() < 1e-3);
    Ok(())
}
#[test]
fn an_expression_that_means_harm_is_refused() {
    use formula::{Formula, FUNCTIONS, STEPS, TEXT};
    let long = |n: usize| vec!["x"; n].join("+");
    let bad = [
        "".into(),
        "   ".into(),
        "1+".into(),
        "(x".into(),
        "x)".into(),
        "sin".into(),
        "sin x".into(),
        "sin(x,y)".into(),
        "min(x)".into(),
        "mix(x,y".into(),
        "1..2".into(),
        "1.2.3".into(),
        "x x".into(),
        "x = 1".into(),
        "z".into(),
        "system(1)".into(),
        "x; y".into(),
        "\"text\"".into(),
        "x\u{0}".into(),
        "x\n+y".into(),
        "\u{202e}x".into(),
        "²".into(),
        "@".into(),
        "(".repeat(TEXT),
        "-".repeat(TEXT),
        "sin(".repeat(100),
        format!("{}x{}", "(".repeat(40), ")".repeat(40)),
        format!("{}2", "2^".repeat(60)),
        long(STEPS),
        "x".repeat(TEXT * 1_000),
        "9".repeat(400),
    ];
    for text in &bad {
        let said = Formula::read(text).expect_err(text).to_string();
        assert!(!said.is_empty() && said.len() < 900, "{said}");
    }
    assert!(Formula::read(&long(STEPS / 2)).is_ok());
    // What can be read and gives nothing to hear.
    for text in [
        "1/0*x",
        "0/x",
        "ln(x-1)",
        "sqrt(-1)",
        "exp(1000*x)",
        "x/(x-0.5)",
        "0",
        "x-x",
        "10^308*10^308*x",
        "pow(0-1, x)",
    ] {
        let formula = Formula::read(text).unwrap();
        assert!(formula.table("bad", 3).is_err(), "{text}");
    }
    // Anything that is made up of the right words is refused or answered.
    let words: Vec<String> = [
        "x", "y", "+", "-", "*", "/", "%", "^", "(", ")", ",", "<", ">", "0", "99", ".5",
    ]
    .into_iter()
    .map(String::from)
    .chain(FUNCTIONS.iter().map(|f| format!("{}(", f.0)))
    .collect();
    let mut good = 0;
    for seed in 0..20_000u64 {
        let pick = |i: u64| (dsp::random(seed, i) * 0.5 + 0.5) as f64;
        let n = 1 + (pick(0) * 12.) as usize;
        let word = |i: usize| &*words[(pick(i as u64 + 1) * words.len() as f64) as usize];
        let text: String = (0..n).map(word).collect();
        if let Ok(f) = Formula::read(&text) {
            good += 1;
            for x in [0., 0.3, 1.] {
                f.at(x, x);
            }
        }
    }
    assert!(good > 100, "{good}");
    // The longest one takes a known time.
    let text = format!("sin({})", vec!["tan(x)"; 42].join("+"));
    let formula = Formula::read(&text).unwrap();
    let start = pace::worked();
    let _ = formula.table("slow", MOST);
    println!("the slowest expression took {:?}", pace::worked() - start);
}
#[test]
fn a_sound_without_a_pitch_becomes_a_table_of_its_spectra() -> Result<()> {
    // Noise in a band that climbs from 400 to 3200 hertz.
    let n = RATE as usize * 2;
    let mut low = [0f64; 2];
    let sound: Vec<f32> = (0..n)
        .flat_map(|i| {
            let f = 400. * (3. * i as f64 / n as f64).exp2();
            let k = 2. * (std::f64::consts::PI * f / RATE as f64).sin();
            low[0] += k * low[1];
            low[1] += k * (f64::from(dsp::random(9, i as u64)) - low[0] - low[1] * 0.03);
            [low[1] as f32 * 0.2; 2]
        })
        .collect();
    let own = cut::spectra("Climb", &sound, 16)?;
    assert_eq!((own.cycles(), own.size()), (16, 2048));
    let centre = |i: usize| {
        let h = own.parts(i);
        let all = (1..200).map(|k| (k as f64, sheet::polar(&h, k).0.powi(2)));
        let (a, b) = all.fold((0., 0.), |s, (k, p)| (s.0 + k * p, s.1 + p));
        a / b * LOWEST
    };
    for i in 0..16 {
        let want = 400. * (3. * (i as f64 + 0.5) / 16.).exp2();
        let got = centre(i);
        assert!((got / want).log2().abs() < 0.35, "{i}: {got} near {want}");
    }
    assert!(cut::spectra("x", &vec![0.; 40_000], 4).is_err());
    assert!(cut::spectra("x", &[0.5; 1_000], 4).is_err());
    assert!(cut::spectra("x", &vec![f32::NAN; 40_000], 4).is_err());
    Ok(())
}

/// Every table that is supplied, as sounds for the comparison of machines.
pub(crate) fn all() -> impl Iterator<Item = (String, Box<dyn FnOnce() -> Vec<f32>>)> {
    (0..supply::ALL.len()).map(|i| {
        let name = format!("table {}", supply::ALL[i].name);
        let play = move || {
            let own = supply::own(i).expect("each of them can be made");
            (0..own.cycles()).flat_map(|k| own.cycle(k)).collect()
        };
        (name, Box::new(play) as Box<dyn FnOnce() -> Vec<f32>>)
    })
}
#[test]
fn every_supplied_table_is_there_and_says_something_of_its_own() {
    let names: Vec<_> = supply::ALL.iter().map(|s| s.name).collect();
    assert!(names.len() >= 64, "{}", names.len());
    let mut sorted = names.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(sorted.len(), names.len(), "a name is there twice");
    for f in supply::FAMILIES {
        let n = supply::ALL.iter().filter(|s| s.family() == f).count();
        assert!(n >= 8, "{f}: {n}");
    }
    let mut seen: Vec<&Own> = vec![];
    let mut sum = 0xcbf2_9ce4_8422_2325u64;
    for (i, s) in supply::ALL.iter().enumerate() {
        let own = supply::own(i).unwrap_or_else(|| panic!("{}", s.name));
        assert!(
            own.valid() && own.name == s.name && !s.tags.is_empty(),
            "{}",
            s.name
        );
        assert_eq!((own.cycles(), own.size()), (supply::CYCLES, 2048));
        assert_eq!(supply::find(s.name), Some(own));
        // It moves from its first cycle to its last, without a leap.
        let off = |a: &[f32], b: &[f32]| {
            let all = a.iter().zip(b).map(|(a, b)| (a - b).powi(2));
            (all.sum::<f32>() / a.len() as f32).sqrt()
        };
        let most = (1..own.cycles()).map(|k| off(&own.cycle(0), &own.cycle(k)));
        assert!(most.fold(0f32, f32::max) > 0.1, "{} stands still", s.name);
        for k in 0..own.cycles() {
            let c = own.cycle(k);
            assert!(c.iter().any(|x| x.abs() > 0.99), "{} {k} is soft", s.name);
        }
        assert!(
            !seen.iter().any(|o| o.cycle(20) == own.cycle(20)),
            "{}",
            s.name
        );
        seen.push(own);
        for x in (0..own.cycles()).flat_map(|k| own.cycle(k)) {
            sum = (sum ^ u64::from(x.to_bits())).wrapping_mul(0x100_0000_01b3);
        }
    }
    // They are what they were on every machine and in every later version. New
    // ones go behind the last, and this changes with them alone.
    println!("{} tables, {sum:#x}", names.len());
    assert_eq!((names.len(), sum), (74, SUM));
}
const SUM: u64 = 0x9ba2_b410_6ec6_7a51;
/// Bars that are too loud together turn down their own cycle and no other, and
/// what is filled in leaves both ends as they were.
#[test]
fn a_cycle_that_is_too_loud_leaves_the_others_alone() -> Result<()> {
    let wave = |k: usize| -> Vec<f32> {
        let x = |i: usize| (TAU * i as f64 / 2048.).sin() as f32;
        (0..2048).map(|i| x(i) * (k + 1) as f32 / 6.).collect()
    };
    let own = Own::of("Steps", 2048, &(0..6).map(wave).collect::<Vec<_>>())?;
    let same = |new: &Own, left: &[usize]| {
        for i in (0..6).filter(|i| !left.contains(i)) {
            let (a, b) = (own.cycle(i), new.cycle(i));
            let far = a.iter().zip(&b).map(|(a, b)| (a - b).abs());
            assert!(far.fold(0f32, f32::max) < 1e-4, "{i}");
        }
    };
    let loud: Vec<_> = (1..=100).map(|h| (h, 0.9, 0.)).collect();
    let barred = own.barred(1, &loud)?;
    same(&barred, &[1]);
    let peak = |c: Vec<f32>| c.iter().fold(0f32, |a, x| a.max(x.abs()));
    assert!((peak(barred.cycle(1)) - 1.).abs() < 1e-3);
    same(&own.redrawn(2, &[3., -3., 1.])?, &[2]);
    for how in [sheet::Fill::Crossfade, sheet::Fill::Spectrum] {
        let filled = barred.filled(1, 5, how)?;
        same(&filled, &[1, 2, 3, 4]);
        let (a, b) = (barred.cycle(1), filled.cycle(1));
        assert!(a.iter().zip(&b).all(|(a, b)| (a - b).abs() < 1e-4));
    }
    Ok(())
}

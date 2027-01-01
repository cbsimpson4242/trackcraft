// SPDX-License-Identifier: GPL-3.0-or-later
//! Zones and pads that are stretched as clips are, against the same stretch of
//! a clip.
use super::{voices::still, *};
use crate::audio::{device_tests::allocations, pace};
use crate::session::{
    create,
    elastic::{Edit, Warp},
    stretch::{self, Mode, Progress},
    Session,
};
use std::f64::consts::TAU;

type Audio = Vec<[f32; 2]>;
const LONG: u64 = 48_000;
const ROOT: u8 = 60;

fn event(at: u64, id: u64, act: Act) -> Event {
    Event {
        at,
        act,
        channel: 0,
        tag: 0,
        id,
    }
}
fn on(at: u64, id: u64, key: u8) -> Event {
    let act = Act::On {
        key,
        velocity: 100,
        time: at,
        curves: still(),
        carry: Default::default(),
    };
    event(at, id, act)
}
fn off(at: u64, id: u64) -> Event {
    event(at, id, Act::Off)
}
fn program(p: &Patch, wave: &[f32], bpm: u32, rate: Rate) -> Program {
    let waves = vec![Wave::Memory(wave.to_vec().into())];
    Program::at_rate(p, waves, 7, bpm, rate).unwrap()
}
fn live(p: Program, events: &[Event], frames: usize, block: usize) -> Audio {
    let mut host = Host::new(p);
    let mut out = vec![[0f32; 2]; frames];
    let mut next = events.iter().peekable();
    let mut at = 0;
    while at < frames {
        while let Some(e) = next.next_if(|e| e.at <= at as u64) {
            host.event(e);
        }
        let to = next.peek().map_or(frames, |e| e.at as usize);
        let end = (at + block).min(to).min(frames);
        host.render(&mut out[at..end], None);
        at = end;
    }
    out
}
/// A voice with a few hits over it, with two different sides.
fn recording(frames: u64) -> Vec<f32> {
    let at = |i: u64| {
        let t = i as f64 / RATE as f64;
        let tone: f64 = (1..12)
            .map(|k| (TAU * 131. * k as f64 * t).xsin() / k as f64)
            .sum();
        let since = (i % 11_000) as f64;
        tone * 0.15 + 0.5 * (-since / 90.).xexp() * (since * 0.4).xcos()
    };
    (0..frames)
        .flat_map(|i| [at(i) as f32, at(i + 700) as f32 * 0.5])
        .collect()
}
/// What a clip makes of it.
fn clip(wave: &[f32], style: Style, len: u64, cents: i32) -> Result<Vec<f32>> {
    let mut s = Session::default();
    s.tracks.push(create("Signal".into(), |w| {
        for x in wave {
            w.write_sample(*x)?;
        }
        Ok(())
    })?);
    let mut edits = vec![Edit::Mode(style.mode), Edit::Length(len)];
    if cents != 0 {
        edits.push(Edit::Pitch(cents));
    }
    let done = s.warped(0, 0, &edits, &Progress::default())?;
    s.adopt(done)?;
    let c = &s.tracks[0].lane.clips[0];
    assert_eq!(Warp::of(c)?.style(), style);
    s.tracks[0].media.samples(c.offset, c.len)
}
fn styles() -> impl Iterator<Item = Style> {
    let style = |mode| Style {
        mode,
        ..Style::fresh()
    };
    Mode::VOICES.into_iter().map(style)
}
fn sampler(z: Zone) -> Patch {
    let mut p = Patch::new(Kind::Sampler).with(&[
        ("amp_env.velocity", 0.),
        ("amp_env.release", 300.),
        ("motion.tempo", 1.),
    ]);
    p.zones = vec![z];
    p
}
fn zone(style: Style) -> Zone {
    Zone {
        way: Way::Stretched,
        stretch: Some(style),
        low: 48,
        high: 72,
        ..Zone::new("x".into(), 0, LONG, ROOT)
    }
}
fn plain(frames: u64, key: u8) -> Zone {
    Zone::new("x".into(), 0, frames, key)
}
/// What leaves a recording as it is, to the bit. The usual way reads between
/// its frames, and adds some -400 dB to them where they are silent.
fn untouched() -> Style {
    Style {
        mode: Mode::Raw,
        ..Style::fresh()
    }
}
fn same(a: &[[f32; 2]], b: &[[f32; 2]], name: &str) {
    assert_eq!(a.len(), b.len());
    let first = a.iter().zip(b).position(|(a, b)| a != b);
    assert!(
        first.is_none(),
        "{name}: {first:?}, {:?}",
        first.map(|i| (a[i], b[i]))
    );
    assert!(
        a.iter().flatten().any(|x| x.abs() > 0.05),
        "{name} is silent"
    );
}
fn level(x: &[[f32; 2]]) -> f64 {
    let sum: f64 = x.iter().flatten().map(|v| (*v as f64).powi(2)).sum();
    (sum / (x.len().max(1) * 2) as f64).sqrt()
}

/// Two beats at 90 and at 150, and its own length at other keys.
#[test]
fn a_zone_makes_the_bits_of_a_clip() -> Result<()> {
    let wave = recording(LONG);
    for style in styles() {
        for (key, beats, bpm) in [
            (60, 0., 120),
            (67, 0., 120),
            (49, 0., 90),
            (60, 2., 90),
            (55, 2., 150),
        ] {
            let len = match beats > 0. {
                true => (beats as f64 * 60. / bpm as f64 * RATE as f64).round() as u64,
                false => LONG,
            };
            let name = format!("{:?} {key} {beats} at {bpm}", style.mode);
            if style.mode == Mode::Raw && key != ROOT {
                // A clip cannot do that: the key moves the speed.
                continue;
            }
            let want = clip(&wave, style, len, (key as i32 - ROOT as i32) * 100)?;
            let z = Zone {
                beats,
                ..zone(style)
            };
            let n = len as usize;
            let made = |p: &Patch, wave: &[f32], block| {
                live(
                    program(p, wave, bpm, Rate::FILE),
                    &[on(0, 1, key)],
                    n,
                    block,
                )
            };
            let is = made(&sampler(z), &wave, 256);
            // Played from the file that the clip gives, as it is.
            let file = Zone {
                end: len,
                root: key,
                ..zone(untouched())
            };
            same(&is, &made(&sampler(file), &want, 256), &name);
            for block in [1, 16, 64, 1_024, 77] {
                let p = sampler(Zone {
                    beats,
                    ..zone(style)
                });
                assert!(made(&p, &wave, block) == is, "{name}: blocks of {block}");
            }
        }
    }
    Ok(())
}
#[test]
fn a_pad_makes_the_bits_of_a_clip() -> Result<()> {
    let wave = recording(LONG);
    let kit = |stretch, beats, tune: f32| {
        let mut p = Patch::new(Kind::Drums);
        *p.pad_mut(3) = Pad {
            sample: Some(0),
            stretch,
            beats,
            ..Pad::default()
        };
        let all = [
            ("engine", 1.),
            ("decay", 10_000.),
            ("a", 100.),
            ("b", 0.),
            ("velocity", 0.),
        ];
        for (id, x) in all.into_iter().chain([("tune", tune)]) {
            p.set(&format!("pad04.{id}"), x);
        }
        p
    };
    for style in styles() {
        for (tune, beats, bpm) in [(0., 0., 120), (5., 0., 120), (-7., 3., 140)] {
            let len = match beats > 0. {
                true => (beats as f64 * 60. / bpm as f64 * RATE as f64).round() as u64,
                false => LONG,
            };
            if style.mode == Mode::Raw && tune != 0. {
                continue;
            }
            let want = clip(&wave, style, len, tune as i32 * 100)?;
            let made = |p: &Patch, wave: &[f32]| {
                let p = program(p, wave, bpm, Rate::FILE);
                live(p, &[on(0, 1, 39)], len as usize, 256)
            };
            let is = made(&kit(Some(style), beats, tune), &wave);
            let name = format!("{:?} {tune} {beats}", style.mode);
            same(&is, &made(&kit(Some(untouched()), 0., 0.), &want), &name);
        }
    }
    Ok(())
}

fn busy() -> Vec<Event> {
    let mut all = vec![on(0, 1, 60), on(3_001, 2, 67), on(9_000, 3, 52)];
    all.extend([
        off(30_000, 1),
        on(30_500, 4, 71),
        off(41_000, 2),
        off(52_000, 4),
    ]);
    all
}
/// Loops of every kind: blocks change nothing, a render that begins in the
/// middle joins in, and the loop goes on without a seam.
#[test]
fn loops_go_on_and_do_not_depend_on_blocks() -> Result<()> {
    let wave = recording(LONG);
    for style in styles() {
        for (turned, bounce, leave) in [
            (false, false, false),
            (false, true, true),
            (true, false, true),
        ] {
            let name = format!("{:?} {turned} {bounce} {leave}", style.mode);
            let z = Zone {
                repeat: Some((9_000, 21_000)),
                fade: if bounce { 0 } else { 1_500 },
                turned,
                bounce,
                leave,
                ..zone(style)
            };
            let p = sampler(z).with(&[("lfo1_to.pitch", 0.5), ("amp_env.release", 900.)]);
            let (events, len) = (busy(), 90_000);
            let make = || program(&p, &wave, 120, Rate::FILE);
            let small = live(make(), &events, len, 37);
            same(&small, &live(make(), &events, len, 1_024), &name);
            assert!(small.iter().flatten().all(|x| x.abs() < 6.), "{name}");
            let (p, mut whole, mut late) = (make(), vec![], vec![]);
            let score = Score::new(&p, &events, len as u64);
            score.render(&p, (0, len as u64), |x| {
                whole.extend_from_slice(x);
                Ok(())
            })?;
            same(&whole[..len - 480], &small[..len - 480], &name);
            score.render(&p, (32_768, 65_536), |x| {
                late.extend_from_slice(x);
                Ok(())
            })?;
            same(&late, &whole[32_768..65_536], &name);
        }
    }
    Ok(())
}
/// A tone that fits into its loop: a seam between two rounds, or behind the
/// last one, would stand out.
#[test]
fn rounds_meet_without_a_step() {
    let at = |i: u64| (TAU * 200. * i as f64 / RATE as f64).xsin() as f32 * 0.5;
    let wave: Vec<f32> = (0..LONG).flat_map(|i| [at(i); 2]).collect();
    for style in styles() {
        for key in [60, 55] {
            let z = Zone {
                repeat: Some((9_600, 19_200)),
                leave: true,
                ..zone(style)
            };
            let events = [on(0, 1, key), off(100_000, 1)];
            let p = sampler(z).with(&[("amp_env.release", 5_000.)]);
            let x = live(program(&p, &wave, 120, Rate::FILE), &events, 190_000, 256);
            let steps = |x: &[[f32; 2]]| {
                x.windows(2)
                    .fold(0f32, |m, w| m.max((w[1][0] - w[0][0]).abs()))
            };
            let steady = level(&x[1_000..9_000]);
            let most = steps(&x[1_000..130_000]) / steady as f32;
            println!(
                "{:?} {key}: steepest step {most:.4} of the level",
                style.mode
            );
            let pure = std::f64::consts::SQRT_2 * TAU * 200. / RATE as f64;
            assert!((most as f64) < pure * 3., "{:?} {key}: {most}", style.mode);
            let on = level(&x[80_000..99_000]);
            assert!(
                (on / steady - 1.).abs() < 0.2,
                "{:?} {key}: {on}",
                style.mode
            );
            assert_eq!(level(&x[185_000..]), 0., "{:?} {key} ends", style.mode);
        }
    }
}
/// The length holds while the pitch moves with a wheel or an envelope, as far
/// as the pitch is not taken from the key.
#[test]
fn a_bend_goes_by_the_machine_of_its_key() {
    let at = |i: u64| (TAU * 200. * i as f64 / RATE as f64).xsin() as f32 * 0.5;
    let wave: Vec<f32> = (0..LONG).flat_map(|i| [at(i); 2]).collect();
    let crossings = |x: &[[f32; 2]]| {
        x.windows(2)
            .filter(|w| w[0][0] < 0. && w[1][0] >= 0.)
            .count()
    };
    for style in styles().filter(|s| s.mode != Mode::Grain) {
        for (key, tune) in [(60, 0.), (64, 0.), (60, 0.37)] {
            let p = sampler(zone(style)).with(&[("play.tune", tune)]);
            let x = live(
                program(&p, &wave, 120, Rate::FILE),
                &[on(0, 1, key)],
                40_000,
                256,
            );
            let want = 200. * ((key as f64 - 60. + tune as f64) / 12.).xexp2();
            let is = crossings(&x[4_000..36_000]) as f64 * RATE as f64 / 32_000.;
            // Cycle loses a part of a wave where a window comes round.
            let most = if style.mode == Mode::Cycle {
                0.02
            } else {
                0.01
            };
            assert!(
                (is / want - 1.).abs() < most,
                "{:?} {key}: {is} for {want}",
                style.mode
            );
        }
    }
}
/// At other rates the same is heard, as all that plays files is.
#[test]
fn other_rates_hear_the_same_length() {
    let wave = recording(LONG);
    for hertz in [44_100u32, 96_000] {
        let rate = Rate::try_from(hertz).unwrap();
        for style in styles() {
            let n = hertz as usize * 3 / 2;
            let p = program(&sampler(zone(style)), &wave, 120, rate);
            // In Raw a key moves the length, too.
            let key = if style.mode == Mode::Raw { ROOT } else { 64 };
            let x = live(p, &[on(0, 1, key)], n, 256);
            assert!(level(&x[hertz as usize * 9 / 10..hertz as usize * 99 / 100]) > 0.02);
            assert_eq!(
                level(&x[hertz as usize * 11 / 10..]),
                0.,
                "{:?} {hertz}",
                style.mode
            );
        }
    }
}
/// No more of them sound than the limit says, and all of them go silent.
#[test]
fn there_are_no_more_voices_than_stated() {
    let wave = recording(LONG);
    let z = Zone {
        repeat: Some((9_000, 21_000)),
        low: 0,
        high: 127,
        ..zone(untouched())
    };
    let p = sampler(z).with(&[("voice.count", 64.)]);
    let mut host = Host::new(program(&p, &wave, 120, Rate::FILE));
    let mut out = [[0f32; 2]; 256];
    for k in 0..30 {
        host.event(&on(0, k, 40 + k as u8));
    }
    for _ in 0..20 {
        host.render(&mut out, None);
    }
    assert_eq!(host.sounding(), stretched::VOICES);
    for k in 0..30 {
        host.event(&off(5_120, k));
    }
    for _ in 0..200 {
        out.fill([0.; 2]);
        host.render(&mut out, None);
    }
    assert_eq!(host.sounding(), 0);
    assert_eq!(level(&out), 0.);
}
/// However many notes come at once, and however many voices each of them has,
/// none of them waits for memory.
#[test]
fn any_number_of_notes_at_once_has_its_players_ready() {
    let wave = recording(LONG);
    for style in [Style::fresh(), untouched()] {
        let z = Zone {
            low: 0,
            high: 127,
            ..zone(style)
        };
        let most = 2 * stretched::VOICES / style.weight() as usize;
        for (stack, apart) in [(1., 0), (1., 1), (16., 0), (5., 7), (1., 40)] {
            let p = sampler(z.clone()).with(&[("voice.count", 64.), ("stack.voices", stack)]);
            let mut host = Host::new(program(&p, &wave, 120, Rate::FILE));
            let mut out = vec![[0f32; 2]; 64];
            let (mut now, mut heard) = (0, 0);
            let took = allocations(|| {
                for k in 0..60 {
                    host.event(&on(now, k, 30 + k as u8));
                    heard = heard.max(host.sounding());
                    host.render(&mut out[..apart], None);
                    now += apart as u64;
                }
                for _ in 0..40 {
                    host.render(&mut out, None);
                }
            });
            let what = format!("{:?}, {stack} voices, {apart} frames apart", style.mode);
            assert_eq!(took, 0, "{what}");
            assert!(heard <= most, "{what}: {heard} of {most}");
            assert_eq!(host.sounding(), most / 2, "{what}");
        }
    }
}
/// What is not stretched at all is what the usual way plays.
#[test]
fn a_recording_as_it_is_sounds_as_the_usual_way_does() {
    let wave = recording(LONG);
    let made = |z: Zone| {
        let p = program(&sampler(z), &wave, 120, Rate::FILE);
        live(p, &[on(0, 1, 60)], LONG as usize, 256)
    };
    let usual = made(plain(LONG, ROOT));
    for style in styles().chain([untouched()]) {
        let all = made(zone(style)).into_iter().zip(&usual);
        let most = all.fold(0f32, |m, (a, b)| {
            m.max((a[0] - b[0]).abs()).max((a[1] - b[1]).abs())
        });
        assert!(
            most < 1e-7 || style.mode == Mode::Slice,
            "{:?}: {most}",
            style.mode
        );
    }
}
/// A patch that says nothing of this is saved as before, and one that asks for
/// what voices cannot do is refused.
#[test]
fn only_what_is_set_is_saved() -> Result<()> {
    let mut p = sampler(plain(LONG, ROOT));
    assert!(!serde_json::to_string(&p)?.contains("stretch"));
    assert!(!serde_json::to_string(&Pad::default())?.contains("stretch"));
    p.zones = vec![zone(styles().last().context("a mode")?)];
    let back: Patch = serde_json::from_str(&serde_json::to_string(&p)?)?;
    assert_eq!(back.zones[0].stretch, p.zones[0].stretch);
    assert!(back.zones[0].valid());
    p.zones[0].stretch = Some(Style {
        mode: Mode::Mix,
        ..Style::fresh()
    });
    assert!(!p.zones[0].valid());
    Ok(())
}
/// What a voice costs, and the longest that it holds up one block.
#[test]
#[ignore = "only for measuring"]
fn what_a_voice_costs() {
    let wave = recording(LONG * 8);
    for style in styles() {
        let z = Zone {
            end: LONG * 8,
            ..zone(style)
        };
        let begun = pace::worked();
        let watch = pace::Watch::start();
        let p = program(&sampler(z), &wave, 120, Rate::FILE);
        stretch::wait_for_notes(std::time::Duration::from_secs(60));
        let ready = (watch.elapsed(), pace::worked() - begun);
        let mut host = Host::new(p);
        let count = stretched::VOICES as u64 / style.weight() as u64;
        for k in 0..count {
            host.event(&on(0, k, 50 + k as u8));
        }
        let (mut out, mut worst) = ([[0f32; 2]; 256], 0f64);
        let begun = pace::worked();
        for _ in 0..1_400 {
            let begun = pace::worked();
            host.render(&mut out, None);
            let took = (pace::worked() - begun).as_secs_f64() * 1_000.;
            worst = worst.max(took);
        }
        let spent = (pace::worked() - begun).as_secs_f64();
        let voice = spent / (1_400. * 256. / RATE as f64) / count as f64;
        println!(
            "{:?}: {:.3} % of a core a voice, worst block of {} voices {worst:.2} ms of 5.33, \
             25 keys of 8 s ready in {:.0} ms",
            style.mode,
            voice * 100.,
            count,
            ready.0.as_secs_f64() * 1_000.,
        );
    }
}

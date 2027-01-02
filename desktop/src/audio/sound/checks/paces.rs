// SPDX-License-Identifier: GPL-3.0-or-later
//! Sweeps against the position in the song: at steady tempos, along a tempo
//! curve, started again at bar lines, and left to themselves.
use super::*;
use crate::session::{tempo, Section, Session};

const SWEEPS: [Kind; 4] = [Kind::Chorus, Kind::Flanger, Kind::Phaser, Kind::Tremolo];
impl Rack {
    fn sweep(&self) -> f64 {
        match &self.modules[0].dsp {
            Dsp::Fx(fx) => fx.turn(),
            _ => f64::NAN,
        }
    }
}

fn phase(m: &mut Module, to: f32) {
    let at = fx::pace::places(m.kind).unwrap();
    m.params[at[2]] = to;
}
/// Sweeps once in so many beats.
fn paced(kind: Kind, beats: f32, way: f32) -> Module {
    let mut m = with(kind, &[]);
    let at = fx::pace::places(kind).unwrap();
    (m.params[at[0]], m.params[at[1]]) = (1., beats);
    phase(&mut m, way);
    m
}
fn section(bpm: f64) -> Section {
    Section {
        bpm: bpm.into(),
        to: bpm.into(),
        ..Section::begin(Rate::FILE)
    }
}
/// Where the sweep is, from 0 to 1 of a turn, at every look: every block is a
/// tick long, so the place after it is that of the next one.
fn places(m: &Module, at: impl Fn(u64) -> Section, from: u64, len: usize) -> Vec<(u64, f64)> {
    let mut rack = Rack::new(&patch(vec![m.clone()]), 120).unwrap();
    let mut out = vec![];
    for i in 0..(len / TICK) as u64 {
        let frame = from + i * TICK as u64;
        rack.section(at(frame));
        rack.process(&mut [0.1; TICK * 2], frame);
        out.push((frame + TICK as u64, rack.sweep()));
    }
    out
}
/// How far apart two places on a circle are.
fn apart(a: f64, b: f64) -> f64 {
    ((a - b + 0.5).rem_euclid(1.) - 0.5).abs()
}

/// At any tempo, for plain, dotted and triplet values, a sweep that goes by the
/// song is where the position says, to a part in a hundred thousand of a turn.
#[test]
fn a_sweep_in_time_is_where_the_song_says() {
    let mut worst = 0f64;
    for kind in SWEEPS {
        for bpm in [40., 97.3, 120., 174., 260.] {
            for beats in [0.25f32, 0.75, 1. / 3., 1., 1.5, 4. / 3., 4., 16.] {
                let mut m = paced(kind, beats, 0.);
                // Every second one in another of its characters.
                if kind != Kind::Tremolo && bpm > 100. {
                    m.params[kind.first()] = 1. + (bpm as usize % 3) as f32;
                }
                let value = f64::from(fx::pace::length(kind, &m.params).unwrap());
                for from in [0, 1_234_567] {
                    for (frame, place) in places(&m, |_| section(bpm), from, 48_000) {
                        let want = frame as f64 * bpm / (60. * 48_000.) / value;
                        let off = apart(place, want);
                        worst = worst.max(off);
                        assert!(off < 1e-5, "{kind:?} {bpm} {beats} {frame} {place} {off}");
                    }
                }
            }
        }
    }
    measure!("a sweep in time is off by {worst:.1e} of a turn at most");
}

/// While the tempo climbs and falls it follows the song as well, and in bars of
/// three and of seven eighths it begins again on every bar line.
#[test]
fn a_sweep_in_time_follows_a_tempo_curve() {
    let point = |beats: u64, bpm: i32| tempo::Point {
        at: beats * tempo::QUARTER,
        bpm: bpm.into(),
        ramp: true,
    };
    let meter = |beats: u64, over, under| tempo::Meter {
        at: beats * tempo::QUARTER,
        over,
        under,
    };
    let tempo = tempo::Tempo {
        points: vec![point(0, 70), point(6, 190), point(13, 60), point(20, 100)],
        meters: vec![meter(4, 3, 4), meter(10, 7, 8)],
        ..Default::default()
    };
    let s = Session {
        tempo,
        ..Session::default()
    };
    let map = s.sections();
    let at = |f: u64| *tempo::at(&map, f);
    let len = tempo::frame(&map, 20.) as usize;
    let lines = [0., 4., 7., 10., 13.5, 17.];
    for kind in SWEEPS {
        for (way, beats) in [(0., 4f32), (0., 0.75), (1., 1.), (1., 0.5), (1., 4.)] {
            let m = paced(kind, beats, way);
            let (mut worst, mut seen) = (0f64, 0);
            for (frame, place) in places(&m, at, 0, len) {
                let now = tempo::beat(&map, frame as f64);
                let line = lines.iter().rev().find(|l| now >= **l - 1e-9).unwrap();
                let from = if way == 1. { *line } else { 0. };
                // A bar that began with half a cycle left is there a little later.
                if way == 1. && now - from < 0.15 {
                    continue;
                }
                seen += 1;
                let off = apart(place, (now - from) / f64::from(beats));
                assert!(off < 1e-3, "{kind:?} {way} {beats} {now} {place} {off}");
                worst = worst.max(off);
            }
            assert!(seen > len / TICK / 2);
            measure!("{kind:?} {beats} {way}: {worst:.1e} of a turn off on a tempo curve");
        }
    }
}

/// One that starts again with the bar is at the same place in every bar, also
/// where a bar is no whole number of cycles, and gets there without a leap.
#[test]
fn a_sweep_begins_again_with_every_bar() {
    let bar = 48_000 * 2;
    for kind in SWEEPS {
        for (beats, whole) in [(1f32, true), (3., false), (1.5, false), (16., false)] {
            let m = paced(kind, beats, 1.);
            let all = places(&m, |_| section(120.), 0, bar * 3);
            let most = 2. * TICK as f64 / (0.06 * 48_000.);
            let mut last = 0.;
            for (frame, place) in all {
                let since = frame as usize % bar;
                let want = since as f64 / 24_000. / f64::from(beats);
                let step = TICK as f64 / 24_000. / f64::from(beats);
                // Half a turn is made up for in 30 ms.
                if whole || since > 1_500 {
                    assert!(apart(place, want) < 1e-5, "{kind:?} {beats} {frame} {place} {want}");
                }
                assert!(apart(place, last) < step + most, "{kind:?} {beats} {frame}");
                last = place;
            }
        }
        // A start in the middle of a bar is where that bar would be.
        let m = paced(kind, 3., 1.);
        let from = bar as u64 + 30_000;
        let (_, place) = places(&m, |_| section(120.), from, TICK)[0];
        assert!(apart(place, (30_000. + TICK as f64) / 72_000.) < 1e-6);
    }
}

/// One that runs free keeps its place when the tempo or the note value changes,
/// while one that goes by the song goes where that says.
#[test]
fn a_free_sweep_is_never_moved() {
    for kind in SWEEPS {
        let beats_at = fx::pace::places(kind).unwrap()[1];
        for (way, leaps) in [(2., false), (0., true)] {
            let m = paced(kind, 4., way);
            let mut rack = Rack::new(&patch(vec![m]), 120).unwrap();
            let (mut last, mut most) = (None, 0f64);
            for i in 0..6000u64 {
                if i == 2000 {
                    rack.set(0, beats_at, 3.);
                }
                // A change of the tempo that the song position knows of.
                let s = if i < 4000 { section(120.) } else {
                    Section { frame: 4000 * 16, exact: 64_000., beats: 64_000. / 24_000., ..section(75.) }
                };
                rack.section(s);
                rack.process(&mut [0.1; TICK * 2], i * 16);
                let now = rack.sweep();
                most = most.max(last.map_or(0., |l| apart(l, now)));
                last = Some(now);
            }
            assert_eq!(most > 0.01, leaps, "{kind:?} {most}");
        }
        // It starts where the song is, so a song played twice sounds the same.
        let m = paced(kind, 4., 2.);
        let (_, place) = places(&m, |_| section(120.), 36_000, TICK)[0];
        assert!(apart(place, 36_016. / 96_000.) < 1e-6, "{kind:?} {place}");
    }
}

/// What an older project or preset holds has no word of this, sounds as it did
/// and is written as it was.
#[test]
fn older_sweeps_know_nothing_of_the_song() {
    for kind in SWEEPS {
        let m = with(kind, &[]);
        let text = serde_json::to_string(&m).unwrap();
        let at = fx::pace::places(kind).unwrap();
        let count = serde_json::from_str::<serde_json::Value>(&text).unwrap()["params"]
            .as_array()
            .unwrap()
            .len();
        assert!(count <= at[2], "{kind:?} {text}");
        let back: Module = serde_json::from_str(&text).unwrap();
        assert_eq!(back, m);
        assert_eq!(m.params[at[2]], 0.);
        assert_eq!(fx::pace::length(kind, &m.params).is_some(), kind == Kind::Tremolo && m.params[2] >= 0.5);
        let mut new = m.clone();
        new.params[at[2]] = 2.;
        let text = serde_json::to_string(&new).unwrap();
        assert_eq!(serde_json::from_str::<Module>(&text).unwrap(), new);
    }
}

/// An edit that makes the mix again while it plays moves no free sweep.
#[test]
fn a_free_sweep_goes_on_in_a_new_mix() {
    for kind in SWEEPS {
        for change in [false, true] {
            let m = paced(kind, 3., 2.);
            let make = |gain: f32| {
                let mut p = patch(vec![m.clone(), named(Kind::Gain, &[("Gain", gain)])]);
                (p.modules[0].id, p.modules[1].id) = (1, 2);
                Rack::new(&p, 120).unwrap()
            };
            let mut old = make(0.);
            let run = |r: &mut Rack, from: u64, to: u64, bpm: f64| {
                for i in from..to {
                    r.section(section(bpm));
                    r.process(&mut [0.1; TICK * 2], i * 16);
                }
            };
            // Off the place that the song has, since the tempo was another one.
            run(&mut old, 0, 1000, 90.);
            run(&mut old, 1000, 2000, 133.);
            let before = old.sweep();
            let mut new = make(if change { -3. } else { 0. });
            new.section(section(133.));
            // A rack is only resumed by one like it.
            match change {
                true => new.keep_devices(&mut old, true),
                false => assert!(new.resume(&mut old)),
            }
            run(&mut new, 2000, 2001, 133.);
            let step = 16. * 133. / (60. * 48_000. * 3.);
            let off = apart(new.sweep(), before + step);
            assert!(off < 1e-6, "{kind:?} {change} {off}");
        }
    }
}

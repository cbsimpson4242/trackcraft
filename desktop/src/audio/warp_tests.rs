// SPDX-License-Identifier: GPL-3.0-or-later
//! Clip editing as the engine plays, exports, saves and reopens it.
use super::{tests::render, *};
use crate::session::{
    edits::Cut,
    elastic::{Edit, Warp},
    level::Fade,
    stretch::{Mode, Progress, Style, Tail},
    Marker,
};
use tempfile::tempdir;

/// Hits every half second over a chord, so each mode has something to do.
fn drums(seconds: u64) -> Result<Session> {
    let mut s = Session {
        master: 1.,
        ..Session::default()
    };
    let mut t = session::create("Loop".into(), |w| {
        for i in 0..seconds * RATE as u64 {
            let beat = i % 24_000;
            let t = beat as f32 / RATE as f32;
            let mut x = beat.wrapping_mul(0x9E37_79B9_7F4A_7C15);
            x = (x ^ x >> 29).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            let noise = (x >> 40) as f32 / (1 << 23) as f32 - 1.;
            let hit = noise * (-50. * t).exp() * 0.4 * (beat as f32 / 10.).min(1.);
            let hum = (i as f64 * 220. * std::f64::consts::TAU / RATE as f64).sin() as f32;
            w.write_sample(hit + hum * 0.1)?;
            w.write_sample(hit * 0.7 - hum * 0.1)?;
        }
        Ok(())
    })?;
    t.lane.volume = 1.;
    s.tracks.push(t);
    Ok(s)
}
fn wav(path: &Path) -> Result<Vec<f32>> {
    Ok(WavReader::open(path)?
        .into_samples::<f32>()
        .collect::<hound::Result<_>>()?)
}
fn live(s: &Session, frames: usize) -> Result<Vec<f32>> {
    let (mut p, mut speaker) = Playback::prepare(s, 0, false, RATE, 0)?;
    let mut out = vec![0f32; frames * 2];
    for part in out.chunks_mut(512) {
        // The queue is filled by the engine thread as it would be for a device.
        while speaker.rx.slots() < part.len() / 2 && !speaker.rx.is_abandoned() {
            thread::sleep(Duration::from_millis(1));
        }
        speaker.fill(part);
    }
    drop(speaker);
    p.stop()?;
    Ok(out)
}

#[test]
fn every_mode_exports_what_it_plays_and_reopens_the_same() -> Result<()> {
    let dir = tempdir()?;
    for (k, mode) in Mode::ALL.into_iter().enumerate() {
        let mut s = drums(4)?;
        s.elastic(0, 0, Edit::Mode(mode))?;
        s.elastic(0, 0, Edit::Tail(Tail::PingPong))?;
        s.elastic(0, 0, Edit::Length(230_000))?;
        if mode != Mode::Raw {
            s.elastic(0, 0, Edit::Pitch(-300))?;
        }
        if matches!(mode, Mode::Stretch | Mode::Slice) {
            s.elastic(0, 0, Edit::Bend(vec![(10_000, 0), (90_000, 400)]))?;
        }
        s.elastic(0, 0, Edit::Reverse)?;
        let c = &mut s.tracks[0].lane.clips[0];
        c.start = 1234;
        c.level.gain = 0.8;
        c.level.pan = -0.4;
        c.level.envelope = vec![(c.offset, 1.), (c.offset + 100_000, 0.3)];
        c.level.shape = (Fade::Smooth, Fade::Exponential);
        s.edit(0, 0, "Fade in", 9000)?;
        s.edit(0, 0, "Fade out", 20_000)?;
        let mix = render(&s)?;
        assert_eq!(mix.len(), (1234 + 230_000) * 2);
        let path = dir.path().join(format!("{k}.wav"));
        export(&s, &path)?;
        assert!(wav(&path)? == mix, "{mode:?}");
        let played = live(&s, mix.len() / 2)?;
        let clipped: Vec<f32> = mix.iter().map(|x| x.clamp(-1., 1.)).collect();
        assert!(played == clipped, "{mode:?}");
        let project = dir.path().join(format!("{k}.tcs"));
        s.save(&project, false)?;
        let mut again = Session::open(&project)?;
        assert_eq!(again.tracks[0].lane, s.tracks[0].lane);
        assert!(render(&again)? == mix);
        // Reopened, the clip is still edited from its source.
        again.elastic(0, 0, Edit::Reset)?;
        let c = &again.tracks[0].lane.clips[0];
        assert_eq!(
            (c.start, c.offset, c.len, &c.elastic),
            (1234, 0, 192_000, &None)
        );
    }
    Ok(())
}

#[test]
fn a_marked_region_loops_without_a_seam() -> Result<()> {
    let mut s = drums(2)?;
    s.cycle = Some((30_000, 40_001));
    let straight = {
        let mut s = s.clone();
        s.cycle = None;
        render(&s)?
    };
    let mut graph = Graph::new(&s, 29_000, true)?;
    let mut at = 29_000;
    let mut buf = [[0.; 2]; BLOCK];
    for _ in 0..200 {
        assert_eq!(graph.block(&mut buf)?, BLOCK);
        for f in buf {
            assert_eq!(f, straight[at * 2..at * 2 + 2]);
            at = if at == 40_000 { 30_000 } else { at + 1 };
        }
    }
    let (mut p, mut speaker) = Playback::prepare(&s, 29_000, true, RATE, 0)?;
    let mut out = vec![0f32; 512];
    let mut n = 0u64;
    while n < 25_000 {
        while speaker.rx.slots() < 256 {
            thread::sleep(Duration::from_millis(1));
        }
        speaker.fill(&mut out);
        n += 256;
        let want = 29_000 + n;
        let want = if want < 40_001 {
            want
        } else {
            30_000 + (want - 30_000) % 10_001
        };
        assert_eq!(p.position(), want);
    }
    // Same range: the graph is swapped. Another range: playback starts again.
    assert!(p.replace_graph(&s, true)?);
    s.cycle = Some((10_000, 20_000));
    assert!(!p.replace_graph(&s, true)?);
    drop(speaker);
    p.stop()?;
    // Too short or outside the song: the whole song repeats.
    for cycle in [(5, 100), (96_000, 97_000)] {
        s.cycle = Some(cycle);
        assert_eq!(s.cycle_range(), (0, 96_000));
    }
    Ok(())
}

#[test]
fn slices_in_place_sound_exactly_like_the_clip() -> Result<()> {
    let dir = tempdir()?;
    for warp in [false, true] {
        let mut s = drums(4)?;
        s.tracks[0].lane.clips[0].start = 777;
        if warp {
            s.elastic(0, 0, Edit::Length(210_000))?;
            for at in [60_000, 100_000, 160_000] {
                s.elastic(0, 0, Edit::Add(at))?;
            }
        }
        s.edit(0, 0, "Fade in", 30_000)?;
        s.edit(0, 0, "Fade out", 50_000)?;
        s.tracks[0].lane.clips[0].level.gain = 0.5;
        let before = render(&s)?;
        let len = s.tracks[0].lane.clips[0].len;
        for cut in [Cut::Onsets, Cut::Grid(0.5), Cut::Markers] {
            let mut s = s.clone();
            let cuts = s.cuts(0, 0, cut, &Progress::default());
            if cut == Cut::Markers && !warp {
                assert!(cuts.is_err());
                continue;
            }
            let cuts = cuts?;
            match cut {
                // One at each hit but the first, which starts the clip.
                Cut::Onsets => assert_eq!(cuts.len(), 7),
                Cut::Markers => assert_eq!(cuts, [60_000, 100_000, 160_000]),
                Cut::Grid(_) => {
                    let lines = (777 + len) / 12_000;
                    assert_eq!(cuts.len() as u64, lines);
                    assert!(cuts.iter().all(|c| c % 12_000 == 0));
                }
            }
            s.slice(0, 0, &cuts)?;
            assert_eq!(s.tracks[0].lane.clips.len(), cuts.len() + 1);
            assert!(render(&s)? == before);
            let path = dir.path().join(format!("{warp}-{cut:?}.tcs"));
            s.save(&path, false)?;
            assert!(render(&Session::open(&path)?)? == before);
            // Every slice can be edited on its own from here.
            s.elastic(0, 2, Edit::Pitch(200))?;
            let after = render(&s)?;
            let c = &s.tracks[0].lane.clips[2];
            let (a, b) = (c.start as usize * 2, c.end() as usize * 2);
            assert!(after[..a] == before[..a] && after[b..] == before[b..]);
            assert!(after[a..b] != before[a..b]);
        }
    }
    Ok(())
}

#[test]
fn a_sliced_kit_replays_the_recording() -> Result<()> {
    let mut s = drums(6)?;
    s.bpm = 113;
    s.tracks[0].lane.clips[0].start = 5000;
    let before = render(&s)?;
    let cuts = s.cuts(0, 0, Cut::Onsets, &Progress::default())?;
    let kit = s.slice_kit(0, 0, &cuts)?;
    let seq = kit.lane.sequence.clone().unwrap();
    assert_eq!((seq.pads.len(), seq.notes.len()), (12, 12));
    assert!(seq.notes.windows(2).all(|w| w[0].key + 1 == w[1].key));
    s.tracks[0].lane.mute = true;
    s.tracks.push(kit);
    let after = render(&s)?;
    let left = |x: &[f32], at: usize| {
        x.iter()
            .skip(at * 2)
            .step_by(2)
            .copied()
            .collect::<Vec<_>>()
    };
    let (a, b) = (left(&before, 0), left(&after, 0));
    // Each hit within half a tick, which is 27 frames here, at full level.
    for cut in cuts {
        let from = cut as usize + 100;
        let x = &a[from..from + 4000];
        let score = |by: i64| {
            let y = &b[(from as i64 + by) as usize..][..4000];
            let dot = |p: &[f32], q: &[f32]| p.iter().zip(q).map(|(p, q)| p * q).sum::<f32>();
            dot(x, y) / (dot(x, x) * dot(y, y)).sqrt()
        };
        let best = (-28..=28).map(score).fold(0f32, f32::max);
        assert!(best > 0.999, "{cut}: {best}");
    }
    let power = |x: &[f32]| x.iter().map(|x| x * x).sum::<f32>();
    assert!((power(&b) / power(&a) - 1.).abs() < 0.01);
    // It is an ordinary sequence: it saves, and its notes can be edited.
    let dir = tempdir()?;
    let path = dir.path().join("kit.tcs");
    s.save(&path, false)?;
    let mut s = Session::open(&path)?;
    assert!(render(&s)? == after);
    let mut seq = s.tracks[1].sequence()?;
    seq.notes.remove(3);
    s.resequence(1, seq, session::Voice::Sine, 0)?;
    assert!(render(&s)? != after);
    // More slices than pads are refused with a reason.
    let many: Vec<u64> = (1..200).map(|k| 5000 + k * 1000).collect();
    let error = s.slice_kit(0, 0, &many).err().unwrap().to_string();
    assert!(error.contains("128 pads"), "{error}");
    Ok(())
}

#[test]
fn normalizing_reaches_its_target() -> Result<()> {
    let mut s = drums(4)?;
    s.tracks[0].lane.clips[0].level.gain = 0.1;
    let go = |s: &mut Session, loud: Option<f64>, target| -> Result<Vec<f32>> {
        let g = s.normal_gain(0, 0, loud, target, &Progress::default())?;
        s.tracks[0].lane.clips[0].level.gain = g;
        render(s)
    };
    let x = go(&mut s, None, -3.)?;
    let peak = x.iter().fold(0f32, |m, v| m.max(v.abs()));
    assert!((20. * peak.log10() + 3.).abs() < 0.01, "{peak}");
    let x = go(&mut s, Some(0.), -20.)?;
    let mut meter = trackcraft_native::dsp::Meter::new(RATE, 2, false);
    meter.push(&x);
    let loud = meter.result().integrated;
    assert!((loud + 20.).abs() < 0.05, "{loud}");
    // Silence, and too little sound to measure.
    s.tracks[0].lane.clips[0].len = 5000;
    assert!(s
        .normal_gain(0, 0, Some(0.), -20., &Progress::default())
        .is_err());
    s.tracks[0].lane.clips[0].silent = true;
    assert!(s.normal_gain(0, 0, None, 0., &Progress::default()).is_err());
    Ok(())
}

#[test]
fn consolidating_prints_what_was_heard() -> Result<()> {
    let mut s = drums(4)?;
    s.tracks[0].lane.pan = 0.3;
    s.elastic(0, 0, Edit::Length(200_000))?;
    s.slice(0, 0, &[50_000, 120_000])?;
    let clips = &mut s.tracks[0].lane.clips;
    clips[1].start += 7000;
    clips[1].level.gain = 1.7;
    clips[1].level.pan = 0.5;
    clips[2].start -= 9000;
    s.edit(0, 1, "Crossfade", 0)?;
    let before = render(&s)?;
    let old = s.clone();
    let printed = s.consolidate(0, (30_000, 150_000), &Progress::default())?;
    let k = printed.clip;
    s.place(printed)?;
    let clips = &s.tracks[0].lane.clips;
    assert_eq!((clips.len(), k), (3, 1));
    assert_eq!((clips[1].start, clips[1].len), (30_000, 120_000));
    let after = render(&s)?;
    assert_eq!(after.len(), before.len());
    for (a, b) in after.iter().zip(&before) {
        assert!((a - b).abs() < 1e-6);
    }
    // The clip before it, and the originals, are as they were.
    let was = &old.tracks[0].media;
    let now = &s.tracks[0].media;
    assert!(now.samples(0, was.frames)? == was.samples(0, was.frames)?);
    assert!(render(&old)? == before);
    // The new clip is a source like any other.
    s.elastic(0, 1, Edit::Length(130_000))?;
    assert_eq!(Warp::of(&s.tracks[0].lane.clips[1])?.source_len(), 120_000);
    let dir = tempdir()?;
    let path = dir.path().join("printed.tcs");
    s.save(&path, false)?;
    assert!(render(&Session::open(&path)?)? == render(&s)?);
    // Not from a stale start.
    let printed = old.consolidate(0, (0, 100_000), &Progress::default())?;
    assert!(s.place(printed).is_err());
    let stop = Progress::default();
    stop.cancel();
    assert!(s.consolidate(0, (0, 100_000), &stop).is_err());
    Ok(())
}

/// Loudest frame within some distance of a place.
fn peak_near(x: &[f32], at: u64, reach: usize) -> u64 {
    let from = (at as usize).saturating_sub(reach);
    let part = x[from * 2..].chunks_exact(2).take(2 * reach);
    let level = |f: &[f32]| f[0].abs() + f[1].abs();
    let best = part
        .enumerate()
        .max_by(|a, b| level(a.1).total_cmp(&level(b.1)).then(b.0.cmp(&a.0)));
    (from + best.map_or(0, |b| b.0)) as u64
}
fn clicks(at: &[u64], len: u64) -> Result<Session> {
    let mut s = Session {
        master: 1.,
        ..Session::default()
    };
    let mut t = session::create("Clicks".into(), |w| {
        for i in 0..len {
            let x = if at.binary_search(&i).is_ok() {
                0.9
            } else {
                0.
            };
            w.write_sample(x)?;
            w.write_sample(x)?;
        }
        Ok(())
    })?;
    t.lane.volume = 1.;
    s.tracks.push(t);
    Ok(s)
}

#[test]
fn quantizing_moves_onsets_by_its_strength() -> Result<()> {
    // Sixteenths at 120 BPM, each off by up to 12 ms.
    let off = |k: u64| (k * 7919 % 1200) as i64 - 600;
    let at: Vec<u64> = (1..64)
        .map(|k| (k * 6000u64).saturating_add_signed(off(k)))
        .collect();
    for (mode, strength) in [
        (Mode::Stretch, 100),
        (Mode::Slice, 100),
        (Mode::Raw, 100),
        (Mode::Stretch, 50),
        (Mode::Stretch, 0),
    ] {
        let mut s = clicks(&at, 64 * 6000)?;
        s.elastic(0, 0, Edit::Mode(mode))?;
        s.elastic(
            0,
            0,
            Edit::Quantize {
                grid: 0.25,
                strength,
            },
        )?;
        let x = render(&s)?;
        assert_eq!(x.len(), 64 * 6000 * 2);
        for (k, a) in (1..64).zip(&at) {
            let left = off(k) as f64 * (100 - strength) as f64 / 100.;
            let want = k as f64 * 6000. + left;
            let got = peak_near(&x, want as u64, 700) as f64;
            // Three frames, a sixteenth of a millisecond.
            assert!(
                (got - want).abs() <= 3.,
                "{mode:?} {strength}: {a} to {got}, not {want}"
            );
        }
    }
    Ok(())
}

#[test]
fn following_the_tempo_puts_beats_on_the_grid_and_keeps_them_there() -> Result<()> {
    // 96 BPM with a quarter second before the first beat.
    let beat = 30_000;
    let at: Vec<u64> = (0..32).map(|k| 12_000 + k * beat).collect();
    let mut s = clicks(&at, 12_000 + 32 * beat)?;
    s.tracks[0].lane.clips[0].start = 100_000;
    s.elastic(0, 0, Edit::Follow)?;
    let c = &s.tracks[0].lane.clips[0];
    // The nearest bar line at 120 BPM. The lead-in keeps its speed.
    assert_eq!(c.start, 96_000 - 12_000);
    let x = render(&s)?;
    for k in 0..32u64 {
        let want = 96_000 + k * 24_000;
        assert!(peak_near(&x, want, 500).abs_diff(want) <= 2, "beat {k}");
    }
    // A later tempo change moves them along with the grid.
    s.timing(Marker {
        frame: 288_000,
        bpm: 90,
        meter: 3,
    })?;
    s.timing(Marker {
        frame: 288_000 + 6 * 32_000,
        bpm: 150,
        meter: 4,
    })?;
    s.refit_audio()?;
    let x = render(&s)?;
    for k in 0..32u64 {
        let want = match k {
            0..=8 => 96_000 + k * 24_000,
            9..=14 => 288_000 + (k - 8) * 32_000,
            _ => 480_000 + (k - 14) * 19_200,
        };
        assert!(peak_near(&x, want, 500).abs_diff(want) <= 2, "beat {k}");
    }
    // Playing that drifts gets a marker on every beat.
    let mut now = 5000f64;
    let at: Vec<u64> = (0..64)
        .map(|k| {
            let here = now;
            now += 25_000. + 1500. * (k as f64 / 9.).sin();
            here as u64
        })
        .collect();
    let mut s = clicks(&at, now as u64)?;
    s.elastic(0, 0, Edit::Follow)?;
    let c = &s.tracks[0].lane.clips[0];
    assert!(Warp::of(c)?.markers().len() >= 60);
    let first = c.start + 5000;
    assert_eq!(first % 96_000, 0);
    let x = render(&s)?;
    for k in 0..64u64 {
        let want = first + k * 24_000;
        assert!(peak_near(&x, want, 500).abs_diff(want) <= 240, "beat {k}");
    }
    // No pulse, no change.
    let mut s = clicks(&[], 480_000)?;
    let lane = s.tracks[0].lane.clone();
    let error = s.elastic(0, 0, Edit::Follow).err().unwrap().to_string();
    assert!(error.contains("No steady beat"), "{error}");
    assert_eq!(s.tracks[0].lane, lane);
    Ok(())
}

#[test]
fn thousands_of_markers_work_and_survive_a_project() -> Result<()> {
    // Ten minutes at eight onsets a second, all of them late. Three minutes
    // without optimization, which would take several more to test.
    let count = if cfg!(debug_assertions) { 1440 } else { 4800 };
    let at: Vec<u64> = (1..count).map(|k| k * 6000 + 200 + k % 3 * 90).collect();
    let mut s = clicks(&at, count * 6000)?;
    s.elastic(
        0,
        0,
        Edit::Quantize {
            grid: 0.25,
            strength: 100,
        },
    )?;
    let w = Warp::of(&s.tracks[0].lane.clips[0])?;
    assert!(
        w.markers().len() as u64 > count - 100,
        "{}",
        w.markers().len()
    );
    // One more edit renders two steps, not ten minutes.
    let (_, t) = w.markers()[count as usize / 2];
    let start = std::time::Instant::now();
    let done = s.warped(
        0,
        0,
        &[Edit::Move(count as usize / 2, t + 700)],
        &Progress::default(),
    )?;
    assert_eq!(done.rendered, 12_000);
    s.adopt(done)?;
    println!("one marker of thousands: {:?}", start.elapsed());
    let dir = tempdir()?;
    let path = dir.path().join("many.tcs");
    s.save(&path, false)?;
    let opened = Session::open(&path)?;
    assert_eq!(opened.tracks[0].lane, s.tracks[0].lane);
    let x = opened.tracks[0]
        .media
        .samples(0, opened.tracks[0].media.frames)?;
    assert!(x == s.tracks[0].media.samples(0, s.tracks[0].media.frames)?);
    Ok(())
}

/// A project file written the way builds before stretch modes wrote it.
#[test]
fn an_earlier_warped_project_opens_unchanged_and_edits_as_before() -> Result<()> {
    let dir = tempdir()?;
    let mut s = drums(2)?;
    s.elastic(0, 0, Edit::Mode(Mode::Grain))?;
    s.elastic(0, 0, Edit::Length(120_000))?;
    s.elastic(0, 0, Edit::Add(50_000))?;
    s.elastic(0, 0, Edit::Pitch(-200))?;
    let path = dir.path().join("new.tcs");
    s.save(&path, false)?;
    let sound = render(&s)?;
    // Take away everything those builds did not know, by name.
    let bytes = std::fs::read(&path)?;
    let size = u64::from_le_bytes(bytes[8..16].try_into()?) as usize;
    let mut manifest: serde_json::Value = serde_json::from_slice(&bytes[16..16 + size])?;
    let clip = &mut manifest["tracks"][0][0]["clips"][0];
    let warp = clip["elastic"].as_object_mut().unwrap();
    warp.retain(|k, _| ["cache", "anchors", "cents", "beats"].contains(&k.as_str()));
    let known = [
        "elastic", "start", "offset", "len", "fade_in", "fade_out", "silent",
    ];
    assert!(clip
        .as_object()
        .unwrap()
        .keys()
        .all(|k| known.contains(&k.as_str())));
    let header = serde_json::to_vec(&manifest)?;
    let mut old = bytes[..8].to_vec();
    old.extend((header.len() as u64).to_le_bytes());
    old.extend(&header);
    old.extend(&bytes[16 + size..]);
    let path = dir.path().join("old.tcs");
    std::fs::write(&path, old)?;
    let mut opened = Session::open(&path)?;
    assert!(render(&opened)? == sound);
    let w = Warp::of(&opened.tracks[0].lane.clips[0])?;
    assert_eq!(w.style(), Style::default());
    assert_eq!(w.style().mode, Mode::Grain);
    // The same edits give the same sound as before modes existed.
    opened.elastic(0, 0, Edit::Pitch(0))?;
    opened.elastic(0, 0, Edit::Pitch(-200))?;
    assert!(render(&opened)? == sound);
    // A project that never used any of this stores nothing new.
    let plain = drums(1)?;
    let text = serde_json::to_string(&plain.tracks[0].lane)?;
    assert!(!text.contains("level") && !text.contains("brace") && !text.contains("elastic"));
    Ok(())
}

#[test]
#[ignore = "measures analysis and stretching of an hour of audio"]
fn an_hour_of_audio() -> Result<()> {
    let mut s = drums(3600)?;
    let clock = std::time::Instant::now;
    let start = clock();
    let media = s.tracks[0].media.clone();
    let heard = crate::session::onsets::analyze(&media, (0, media.frames), &Progress::default())?;
    println!(
        "onsets: {} in {:?}",
        heard.onsets(50).len(),
        start.elapsed()
    );
    let start = clock();
    let tempo = heard.tempo(4).context("No tempo")?;
    println!("tempo: {:.3} in {:?}", tempo.bpm, start.elapsed());
    for mode in [Mode::Raw, Mode::Slice, Mode::Stretch] {
        let start = clock();
        s.elastic(0, 0, Edit::Mode(mode))?;
        s.elastic(0, 0, Edit::Length(media.frames / 10 * 11))?;
        println!("{mode:?}: {:?}", start.elapsed());
    }
    let mut mark = |at: u64| -> Result<()> {
        let start = clock();
        let done = s.warped(0, 0, &[Edit::Add(at)], &Progress::default())?;
        let n = done.rendered / RATE as u64;
        s.adopt(done)?;
        println!("marker: {n} s of audio in {:?}", start.elapsed());
        Ok(())
    };
    for at in [1800, 1790, 1810] {
        mark(at * RATE as u64)?;
    }
    let start = clock();
    let done = s.warped(
        0,
        0,
        &[Edit::Move(1, 1801 * RATE as u64)],
        &Progress::default(),
    )?;
    println!("rendered {} s", done.rendered / RATE as u64);
    s.adopt(done)?;
    println!("moved between near neighbours in {:?}", start.elapsed());
    Ok(())
}

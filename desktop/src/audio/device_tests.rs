// SPDX-License-Identifier: GPL-3.0-or-later
//! The device side without a device: these drive the same state that the
//! output and input callbacks own, at every rate a device may run at.
use super::{live::memory::Stock, *};
use std::{alloc::*, cell::Cell, fs, time::Instant};
use tempfile::tempdir;

/// Counts what the current thread allocates, to hold callbacks to none.
struct Counted;
thread_local!(static ALLOCATIONS: Cell<u64> = const { Cell::new(0) });
thread_local!(static LARGEST: Cell<usize> = const { Cell::new(0) });
fn count() {
    let _ = ALLOCATIONS.try_with(|n| n.set(n.get() + 1));
}
fn weigh(size: usize) {
    let _ = LARGEST.try_with(|n| n.set(n.get().max(size)));
}
// SAFETY: every call goes to the program's own allocator unchanged.
unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        weigh(layout.size());
        Stock.alloc(layout)
    }
    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        count();
        Stock.dealloc(p, layout)
    }
    unsafe fn realloc(&self, p: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count();
        weigh(size);
        Stock.realloc(p, layout, size)
    }
}
#[global_allocator]
static COUNTED: Counted = Counted;
pub(crate) fn allocations(f: impl FnOnce()) -> u64 {
    let before = allocated();
    f();
    allocated() - before
}
/// The largest block that this thread asks for in the meantime.
pub(crate) fn largest(f: impl FnOnce()) -> usize {
    LARGEST.set(0);
    f();
    LARGEST.get()
}
/// What this thread has allocated so far.
pub(super) fn allocated() -> u64 {
    ALLOCATIONS.with(Cell::get)
}

pub(super) fn track(frames: u64, mut x: impl FnMut(u64) -> f32) -> Result<session::Track> {
    session::create("Source".into(), |w| {
        for n in 0..frames {
            let x = x(n);
            w.write_sample(x)?;
            w.write_sample(-x / 2.)?;
        }
        Ok(())
    })
}
fn song(frames: u64, x: impl FnMut(u64) -> f32) -> Result<Session> {
    Ok(Session {
        tracks: vec![track(frames, x)?],
        master: 1.,
        ..Session::default()
    })
}
/// Unrelated values on every frame, below full scale after the fader.
pub(super) fn noise(n: u64) -> f32 {
    let x = (n as u32 ^ 0x5bd1).wrapping_mul(0x9e37_79b1);
    (x ^ (x >> 15)).wrapping_mul(0x85eb_ca6b) as i32 as f32 / i32::MAX as f32 * 0.5
}
fn resampled(pcm: &[Frame], from: u32, to: u32) -> Vec<Frame> {
    let Some(mut r) = Resampler::new(from, to) else {
        return pcm.to_vec();
    };
    let mut out = vec![];
    for &f in pcm {
        r.push(f);
        while let Some(f) = r.pull() {
            out.push(f);
        }
    }
    while let Some(f) = r.flush() {
        out.push(f);
    }
    out
}
fn loudest(x: &[Frame]) -> usize {
    let level = |f: &Frame| f[0].abs().max(f[1].abs());
    (0..x.len())
        .max_by(|&a, &b| level(&x[a]).total_cmp(&level(&x[b])))
        .unwrap()
}
/// Run callbacks until the song has drained, or for `most` device frames.
pub(super) fn listen(p: &Playback, speaker: &mut Speaker, most: usize) -> Vec<Frame> {
    let mut heard = vec![];
    for size in [64, 441, 512, 1024].into_iter().cycle() {
        speaker.until_there(size);
        let mut data = vec![0f32; size * 2];
        let before = p.stats.frames.load(Relaxed);
        assert_eq!(allocations(|| speaker.fill(&mut data)), 0);
        let n = (p.stats.frames.load(Relaxed) - before) as usize;
        heard.extend(data[..n * 2].chunks_exact(2).map(|f| [f[0], f[1]]));
        assert!(data[n * 2..].iter().all(|x| *x == 0.));
        let at = p.start + elapsed(heard.len() as u64, p.rate(), RATE);
        let at = if p.cycle { at % p.end.get() } else { at.min(p.end.get()) };
        assert_eq!(p.position(), at);
        if p.done() || heard.len() >= most {
            return heard;
        }
    }
    unreachable!()
}

#[test]
fn playback_at_every_rate_is_the_exact_mix_and_ends_on_time() -> Result<()> {
    let mut s = song(50_001, noise)?;
    s.tracks[0].lane.fx = Fx::Filter;
    let mix = super::tests::render(&s)?;
    let mix: Vec<Frame> = mix.chunks_exact(2).map(|f| [f[0], f[1]]).collect();
    for rate in resample::RATES {
        let (mut p, mut speaker) = Playback::prepare(&s, 0, false, rate, 512)?;
        let heard = listen(&p, &mut speaker, usize::MAX);
        let expected = resampled(&mix, RATE, rate);
        assert_eq!(heard.len() as u64, (50_001 * rate as u64).div_ceil(48_000));
        assert!(heard == expected, "{rate} Hz differs from the mix");
        assert_eq!(p.position(), s.end());
        assert_eq!(p.meter().1, 0, "{rate} Hz counted a false underrun");
        p.stop()?;
        // Starting inside the song counts from there.
        let (mut p, mut speaker) = Playback::prepare(&s, 48_000, false, rate, 0)?;
        assert_eq!(p.position(), 48_000);
        listen(&p, &mut speaker, usize::MAX);
        assert_eq!(p.position(), s.end());
        p.stop()?;
    }
    Ok(())
}

/// Devices always run at the rate of the timeline, and the device gets the
/// same mix whatever its own rate is.
#[test]
fn moving_filters_and_followers_sound_the_same_at_every_rate() -> Result<()> {
    use sound::{Kind, Module, Patch};
    let mut s = song(24_000, |n| (n % 400) as f32 / 800. - 0.25)?;
    let modules = [
        Kind::Ladder,
        Kind::FilterPair,
        Kind::Comb,
        Kind::Isolator,
        Kind::Tilt,
        Kind::Emphasis,
        Kind::PitchFollower,
        Kind::Contour,
        Kind::Places,
        Kind::Nudge,
        Kind::Tuner,
    ];
    let modules = modules.iter().enumerate().map(|(i, kind)| {
        let mut m = Module {
            id: i as u16,
            ..Module::new(*kind)
        };
        if *kind == Kind::Ladder {
            (m.params[2], m.params[7]) = (1., 3.);
        }
        m
    });
    s.tracks[0].lane.sound = Patch {
        enabled: true,
        modules: modules.collect(),
        ..Patch::default()
    };
    let mix = super::tests::render(&s)?;
    assert!(mix.iter().all(|x| x.is_finite()) && mix.iter().any(|x| x.abs() > 0.05));
    let mix: Vec<Frame> = mix.chunks_exact(2).map(|f| [f[0], f[1]]).collect();
    for rate in resample::RATES {
        let (mut p, mut speaker) = Playback::prepare(&s, 0, false, rate, 512)?;
        let heard = listen(&p, &mut speaker, usize::MAX);
        assert!(
            heard == resampled(&mix, RATE, rate),
            "{rate} Hz differs from the mix"
        );
        p.stop()?;
    }
    Ok(())
}

#[test]
fn a_click_is_heard_when_the_clock_reaches_it() -> Result<()> {
    let click = 24_000;
    let s = song(48_000, |n| if n == click { 0.9 } else { 0. })?;
    for rate in resample::RATES {
        let (mut p, mut speaker) = Playback::prepare(&s, 0, false, rate, 0)?;
        let heard = listen(&p, &mut speaker, usize::MAX);
        let at = loudest(&heard) as u64;
        assert_eq!(at * RATE as u64, click * rate as u64, "{rate} Hz");
        assert_eq!(elapsed(at, rate, RATE), click);
        p.stop()?;
    }
    Ok(())
}

#[test]
fn loops_run_on_without_a_seam_or_drift() -> Result<()> {
    let s = song(7_001, noise)?;
    let mix = super::tests::render(&s)?;
    let lap: Vec<Frame> = mix.chunks_exact(2).map(|f| [f[0], f[1]]).collect();
    for rate in [44_100, 48_000, 96_000] {
        let (mut p, mut speaker) = Playback::prepare(&s, 3_000, true, rate, 0)?;
        let heard = listen(&p, &mut speaker, 200_000);
        let timeline: Vec<Frame> = (0..heard.len() * 48_000 / rate as usize + 600)
            .map(|n| lap[(3_000 + n) % lap.len()])
            .collect();
        assert!(heard[..] == resampled(&timeline, RATE, rate)[..heard.len()]);
        assert!(!p.done());
        drop(speaker);
        p.stop()?;
    }
    Ok(())
}

#[test]
fn underruns_and_draining_are_told_apart() {
    for from in [44_100, 48_000] {
        let (mut tx, rx) = RingBuffer::<Frame>::new(4096);
        let mut speaker = Speaker::new(rx, Default::default(), 1);
        speaker.convert = Resampler::new(from, RATE);
        let stats = speaker.stats.clone();
        let state = || {
            (
                stats.underruns.load(Relaxed),
                stats.finished.load(Relaxed),
                stats.frames.load(Relaxed),
            )
        };
        let mut data = [0i16; 128];
        for _ in 0..1000 {
            tx.push([0.5; 2]).unwrap();
        }
        while state().0 == 0 {
            speaker.fill(&mut data);
        }
        let frames = state().2;
        assert_eq!(*data.last().unwrap(), 0);
        speaker.fill(&mut data);
        assert_eq!(state(), (2, false, frames), "the clock waits for audio");
        // Audio resumes where it stopped.
        for _ in 0..600 {
            tx.push([0.5; 2]).unwrap();
        }
        speaker.fill(&mut data);
        assert_eq!(state(), (2, false, frames + 64));
        assert!(data.iter().all(|x| (*x as i32 - 16_384).abs() < 4));
        drop(tx);
        while !state().1 {
            speaker.fill(&mut data);
        }
        assert_eq!(state().0, 2, "an empty queue at the end is no underrun");
    }
}

/// A take without a device, fed by the returned input callback.
fn recording(dir: &Path, rate: u32, split: u16, channels: usize) -> Result<(Recording, Capture)> {
    let (capture, receivers) = Recording::capture(rate, split, channels, None);
    let stats = capture.stats.clone();
    let (paths, workers) = Recording::write(dir, receivers, (rate, Rate::FILE), &stats)?;
    let take = Recording {
        rate,
        own: Rate::FILE,
        monitor: None,
        start: 1_000,
        path: paths[0].clone(),
        paths,
        stream: None,
        workers,
        stats,
    };
    Ok((take, capture))
}
fn read(path: &Path) -> Result<Vec<Frame>> {
    let mut wav = WavReader::open(path)?;
    assert_eq!(wav.spec(), session::spec());
    let x = wav.samples::<f32>().collect::<hound::Result<Vec<_>>>()?;
    Ok(x.chunks_exact(2).map(|f| [f[0], f[1]]).collect())
}

#[test]
fn takes_at_every_rate_land_where_they_were_played() -> Result<()> {
    let dir = tempdir()?;
    for rate in resample::RATES {
        // A click exactly 100 ms in, on the third of four discrete inputs,
        // and another on the first.
        let (frames, click) = (rate as usize / 2 + 1, rate as usize / 10);
        let (mut take, mut capture) = recording(dir.path(), rate, 4, 4)?;
        let mut pcm = vec![0i32; frames * 4];
        pcm[click * 4 + 2] = 1 << 30;
        pcm[2 * click * 4] = 1 << 29;
        for block in pcm.chunks(500 * 4) {
            assert_eq!(allocations(|| capture.take(block)), 0);
        }
        let length = (frames as u64 * 48_000).div_ceil(rate as u64);
        let heard = elapsed(frames as u64, rate, RATE);
        assert_eq!(take.position(), 1_000 + heard);
        assert!((take.peak() - 0.5).abs() < 1e-6);
        drop(capture);
        take.stop()?;
        assert_eq!(take.paths.len(), 4);
        for (i, path) in take.paths.iter().enumerate() {
            let x = read(path)?;
            assert_eq!(x.len() as u64, length, "{rate} Hz");
            assert!(x.iter().all(|f| f[0] == f[1]));
            match i {
                0 => assert_eq!(loudest(&x), 9_600),
                2 => {
                    // No conversion delay is left for compensation to undo.
                    assert_eq!(loudest(&x), 4_800);
                    let t = session::Track::punch(path, 1_000, 480, None)?;
                    let c = &t.lane.clips[0];
                    let at = c.start + 4_800 - c.offset;
                    assert_eq!(at, 1_000 + 4_800 - 480);
                }
                _ => assert!(x.iter().flatten().all(|x| *x == 0.)),
            }
        }
    }
    Ok(())
}

#[test]
fn stereo_and_mono_inputs_fill_one_stereo_take() -> Result<()> {
    let dir = tempdir()?;
    for (rate, channels) in [(44_100, 1), (44_100, 2), (48_000, 1), (192_000, 2)] {
        let (mut take, mut capture) = recording(dir.path(), rate, 0, channels)?;
        let mut pcm = vec![0.25f32; rate as usize / 4 * channels];
        if channels == 2 {
            pcm.iter_mut().skip(1).step_by(2).for_each(|x| *x = -0.5);
        }
        capture.take(&pcm);
        drop(capture);
        take.stop()?;
        let x = read(&take.path)?;
        assert_eq!(x.len(), 12_000);
        let right = if channels == 2 { -0.5 } else { 0.25 };
        assert!(x[1_000..11_000]
            .iter()
            .all(|f| (f[0] - 0.25).abs() < 1e-5 && (f[1] - right).abs() < 1e-5));
    }
    Ok(())
}

#[test]
fn an_overrun_fails_and_a_full_file_does_not() -> Result<()> {
    let (mut capture, receivers) = Recording::capture(44_100, 0, 2, None);
    capture.take(&vec![0f32; 44_100 * 4]);
    assert!(!capture.stats.failed.load(Relaxed));
    capture.take(&[0f32; 2]);
    assert!(capture.stats.failed.load(Relaxed));
    drop(receivers);

    let dir = tempdir()?;
    let path = dir.path().join("full.wav");
    let (mut tx, rx) = RingBuffer::new(8_000);
    for _ in 0..8_000 {
        tx.push([0.5; 2]).unwrap();
    }
    drop(tx);
    let stats = Stats::default();
    write_take(
        File::create(&path)?,
        rx,
        &stats,
        Resampler::new(96_000, RATE),
        1_500,
        Rate::FILE,
    )?;
    assert!(stats.full.load(Relaxed) && !stats.failed.load(Relaxed));
    assert_eq!(read(&path)?.len(), 1_500);
    Ok(())
}

#[test]
fn monitoring_crosses_device_rates_with_the_reported_delay() {
    for from in resample::RATES {
        for to in resample::RATES {
            let (mut tx, mut speaker, delay) = monitor(from, to, Rate::FILE);
            let click = from as u64 / 20;
            let (mut sent, mut out) = (0, vec![]);
            // Both devices keep time. Each output frame sees the input so far.
            for n in 0..to as u64 / 8 {
                while sent * to as u64 <= n * from as u64 {
                    tx.push([if sent == click { 0.4 } else { 0. }; 2]).unwrap();
                    sent += 1;
                }
                let mut pair = [0f32; 2];
                assert_eq!(allocations(|| speaker.fill(&mut pair)), 0);
                out.push(pair);
            }
            let heard = loudest(&out) as f64 / to as f64 - click as f64 / from as f64;
            let frames = heard * RATE as f64;
            // Within one frame of either device.
            let slack = 1. + RATE as f64 / from.min(to) as f64;
            assert!(
                (frames - delay as f64).abs() <= slack,
                "{from} to {to}: heard after {frames}, reported {delay}"
            );
            assert_eq!(delay == 0, from == to);
        }
    }
}

#[test]
fn live_note_effects_run_in_the_callback_without_allocating() -> Result<()> {
    use session::notefx::{Chain, Device, Kind};
    // The largest chain, and the most notes it can be asked for.
    let every: Vec<_> = Kind::ALL.into_iter().map(Device::new).collect();
    let crowd = vec![
        Device::new(Kind::Chord).with(5, 90).with(7, 90),
        Device::new(Kind::Echo).with(0, 16).with(1, 0),
        Device::new(Kind::Chord),
        Device::new(Kind::Humanize),
        Device::new(Kind::Repeats).with(0, 0),
    ];
    let (mut cue, keys) = audition::Cue::pair(RATE, Rate::FILE);
    let (_tx, rx) = RingBuffer::new(8);
    let mut speaker = Speaker::new(rx, Default::default(), 1);
    speaker.keys = Some(keys);
    let mut data = [0f32; 1024];
    let mut loudest = 0f32;
    for (round, chain) in [every, crowd, vec![]]
        .into_iter()
        .cycle()
        .take(6)
        .enumerate()
    {
        cue.effects(&Chain(chain), round as u64, 120);
        for step in 0..60u8 {
            let (channel, key) = (step % 3, 30 + step);
            cue.play(session::LiveMidi::On {
                channel,
                key,
                velocity: 90,
            })?;
            if step > 20 {
                let key = key - 20;
                let channel = (step - 20) % 3;
                cue.play(session::LiveMidi::Off { channel, key })?;
            }
            assert_eq!(allocations(|| speaker.fill(&mut data)), 0);
            loudest = data.iter().fold(loudest, |x, v| x.max(v.abs()));
        }
    }
    assert!(loudest > 0.05);
    Ok(())
}

#[test]
fn the_cue_keeps_pitch_level_and_release_at_every_rate() -> Result<()> {
    let on = |velocity| session::LiveMidi::On {
        channel: 0,
        key: 69,
        velocity,
    };
    for rate in resample::RATES {
        let (mut cue, mut keys) = audition::Cue::pair(rate, Rate::FILE);
        cue.send(on(100))?;
        keys.drain();
        let mut second = || (0..rate).map(|_| keys.sample()).collect::<Vec<_>>();
        second();
        let x = second();
        let turns = x.windows(2).filter(|w| w[0] < 0. && w[1] >= 0.).count();
        assert!((439..=441).contains(&turns), "{rate} Hz: {turns}");
        let rms = (x.iter().map(|x| x * x).sum::<f32>() / rate as f32).sqrt();
        let full = 0.085 * 100. / 127. / 2f32.sqrt();
        assert!((rms / full - 1.).abs() < 0.001, "{rate} Hz: {rms}");
        cue.send(on(0))?;
        keys.drain();
        // The same time constant: 250 timeline frames.
        for _ in 0..rate as usize * 575 / 48_000 {
            keys.sample();
        }
        let x: f32 = (0..rate / 440)
            .map(|_| keys.sample().abs())
            .fold(0., f32::max);
        assert!((0.04..0.11).contains(&(x / 0.0669)), "{rate} Hz: {x}");
    }
    Ok(())
}

#[test]
fn device_rates_are_negotiated() -> Result<()> {
    let range = |channels, low, high, format| {
        SupportedStreamConfigRange::new(
            channels,
            cpal::SampleRate(low),
            cpal::SampleRate(high),
            cpal::SupportedBufferSize::Unknown,
            format,
        )
    };
    let fixed = |rates: &[u32]| -> Vec<_> {
        rates
            .iter()
            .map(|&r| range(2, r, r, SampleFormat::I32))
            .collect()
    };
    let pick = |rates: &[u32], want| negotiate(false, &fixed(rates), (want, Rate::FILE)).map(|x| x.0);
    assert_eq!(pick(&resample::RATES, 0)?, 48_000);
    assert_eq!(pick(&[44_100, 88_200, 96_000, 192_000], 0)?, 96_000);
    assert_eq!(pick(&[44_100, 88_200, 176_400], 0)?, 88_200);
    assert_eq!(pick(&[44_100], 0)?, 44_100);
    for rate in resample::RATES {
        assert_eq!(pick(&resample::RATES, rate)?, rate);
    }
    let e = pick(&[44_100], 96_000).unwrap_err().to_string();
    assert!(e.contains("output") && e.contains("96 kHz"), "{e}");
    assert!(pick(&[22_050], 0).is_err() && pick(&[], 0).is_err());
    // Wide ranges, then the most channels, then float.
    let mixed = [
        range(1, 8_000, 192_000, SampleFormat::F32),
        range(2, 44_100, 96_000, SampleFormat::F32),
        range(2, 44_100, 96_000, SampleFormat::I16),
    ];
    let (rate, best) = negotiate(true, &mixed, (0, Rate::FILE))?;
    assert_eq!((rate, best.channels()), (48_000, 2));
    assert_eq!(best.sample_format(), SampleFormat::F32);
    assert_eq!(negotiate(true, &mixed, (192_000, Rate::FILE))?.1.channels(), 1);
    // A project at another rate asks for its own first.
    let near = |rates: &[u32], own| negotiate(false, &fixed(rates), (0, own)).map(|x| x.0);
    for own in Rate::ALL {
        assert_eq!(near(&resample::RATES, own)?, own.hz());
        assert_eq!(near(&[48_000], own)?, 48_000);
    }
    let all = Rate::ALL.map(|own| near(&[48_000, 176_400, 192_000], own));
    let all = all.into_iter().collect::<Result<Vec<_>>>()?;
    assert_eq!(all, [176_400, 48_000, 176_400, 192_000, 176_400, 192_000]);
    let offer = Offer {
        near: Rate::FILE,
        input: true,
        options: mixed.to_vec(),
    };
    assert_eq!(offer.rates(), resample::RATES);
    assert_eq!(offer.negotiate(176_400)?, 176_400);
    assert_eq!([44_100, 48_000, 96_000, 176_400].map(speed), [1, 1, 2, 4]);
    // Settings from before there was a rate.
    let old = r#"{"input":null,"output":"Interface","buffer":256,"channels":2}"#;
    let old: AudioConfig = serde_json::from_str(old)?;
    assert_eq!((old.rate, old.buffer), (0, 256));
    assert!(old.valid_rate());
    assert!(!AudioConfig {
        rate: 47_999,
        ..old
    }
    .valid_rate());
    Ok(())
}

/// Tracks and groups of what these tests call a large session, which was the
/// largest one for long. `size_tests` goes up to where the limits are now.
const LARGE: usize = 256;
/// Every track differs, 256 groups are in use, and part of the session goes
/// through flexible routing when `buses` is set.
fn large(count: usize, buses: bool) -> Result<Session> {
    let mut s = song(700, noise)?;
    s.tracks.clear();
    for i in 0..count {
        let mut t = track(700, |n| noise(n * 7 + i as u64) / 64.)?;
        let l = &mut t.lane;
        l.name = format!("Track {}", i + 1);
        l.clips[0].start = i as u64 * 3;
        l.volume = 0.5 + (i % LARGE) as f64 / 512.;
        l.pan = (i % LARGE) as f64 / 128. - 1.;
        // Pairs: the even track feeds a group that ducks the odd one.
        l.group = (LARGE - 1 - (i / 2) % LARGE) as u16;
        l.bus = i % 2 == 0;
        l.duck = i % 2 == 1;
        s.tracks.push(t);
    }
    s.extra_groups = (1..LARGE).map(|g| 0.5 + g as f32 / 512.).collect();
    if buses {
        let id = s.routing.add("Everything")?;
        s.routing.buses[0].gain = 0.7;
        for t in s.tracks.iter_mut().skip(1).step_by(3) {
            t.lane.routing.output = routing::Output::Bus(id);
        }
        let key = routing::track_key(&mut s, count - 1)?;
        s.tracks[2].lane.routing.dynamics.key = key;
    }
    Ok(s)
}

#[test]
fn a_large_session_renders_saves_and_reopens_identically() -> Result<()> {
    let dir = tempdir()?;
    for buses in [false, true] {
        let s = large(LARGE, buses)?;
        let mix = super::tests::render(&s)?;
        assert_eq!(mix.len() as u64, s.end() * 2);
        assert!(mix.iter().all(|x| x.is_finite()));
        let path = dir.path().join(format!("large-{buses}.tcs"));
        s.save(&path, false)?;
        let mut open = Session::open(&path)?;
        assert_eq!(open.tracks.len(), LARGE);
        assert!(open
            .tracks
            .iter()
            .zip(&s.tracks)
            .all(|(a, b)| a.lane == b.lane));
        assert!(super::tests::render(&open)? == mix);
        // The last track and the last group are really part of it.
        open.tracks.last_mut().unwrap().lane.mute = true;
        assert!(super::tests::render(&open)? != mix);
        let mut open = Session::open(&path)?;
        assert_eq!(open.tracks[0].lane.group, 255);
        *open.extra_groups.last_mut().unwrap() = 0.;
        assert!(super::tests::render(&open)? != mix);
        // Steady rendering takes nothing from the heap.
        let mut graph = Graph::new(&s, 0, true)?;
        let mut block = [[0.; 2]; BLOCK];
        for _ in 0..12 {
            graph.block(&mut block)?;
        }
        let taken = allocations(|| {
            for _ in 0..12 {
                graph.block(&mut block).unwrap();
            }
        });
        assert_eq!(taken, 0);
        // Edits replace the graph while the old one still plays.
        let (mut p, mut speaker) = Playback::prepare(&s, 0, true, 44_100, 0)?;
        assert!(p.replace_graph(&s, true)? && p.replace_graph(&s, true)?);
        listen(&p, &mut speaker, 30_000);
        assert_eq!(p.routing().track(LARGE - 1), 0.);
        drop(speaker);
        p.stop()?;
        if buses {
            export(&s, &dir.path().join("large.stems"))?;
        }
    }
    Ok(())
}

#[test]
fn a_project_from_the_64_track_build_opens_and_sounds_the_same() -> Result<()> {
    // Its edit list exactly as alpha 7 wrote it, followed by the same media.
    let header = include_bytes!("fixtures/alpha7-header.json");
    let mut file = b"TCSTUD01".to_vec();
    file.extend((header.len() as u64).to_le_bytes());
    file.extend(header);
    for i in 0..3u32 {
        let mut wav = std::io::Cursor::new(vec![]);
        let mut w = WavWriter::new(&mut wav, session::spec())?;
        for n in 0..300u32 {
            let v = ((n * (i + 3)) % 32) as f32 / 64. - 0.25;
            w.write_sample(v)?;
            w.write_sample(-v / 2.)?;
        }
        w.finalize()?;
        file.extend(wav.into_inner());
    }
    let dir = tempdir()?;
    let path = dir.path().join("alpha7.tcs");
    fs::write(&path, &file)?;
    let s = Session::open(&path)?;
    assert_eq!((s.tracks.len(), s.bpm, s.markers.len()), (3, 127.into(), 1));
    assert_eq!((s.tracks[0].lane.group, s.group_gain(63)), (63, 0.75));
    // What alpha 7 itself rendered from this project.
    let old: Vec<f32> = serde_json::from_slice(include_bytes!("fixtures/alpha7-mix.json"))?;
    let same = |pcm: &[f32]| {
        pcm.len() == old.len()
            && pcm
                .iter()
                .zip(&old)
                .all(|(a, b)| a.to_bits() == b.to_bits())
    };
    assert!(same(&super::tests::render(&s)?));
    // Saving keeps the format, byte for byte.
    let again = dir.path().join("again.tcs");
    s.save(&again, false)?;
    assert!(fs::read(&again)? == file);
    let mix = dir.path().join("mix.wav");
    export(&s, &mix)?;
    assert!(same(read(&mix)?.as_flattened()));
    Ok(())
}

#[test]
fn a_whole_day_is_playable_to_the_last_frame() -> Result<()> {
    let end = session::MAX_FRAMES;
    assert_eq!(end, RATE as u64 * 3600 * 24);
    let mut s = song(5_000, noise)?;
    s.timing(session::Marker {
        frame: end - 9_000,
        bpm: 97.into(),
        meter: 5,
    })?;
    s.tracks[0].lane.clips[0].start = end - 5_000;
    s.tracks[0].lane.automation = vec![(0, 0.5), (end - 2_500, 1.), (end, 0.25)];
    s.tracks[0].lane.pan_depth = 0.5;
    let dir = tempdir()?;
    let path = dir.path().join("long.tcs");
    s.save(&path, false)?;
    let s = Session::open(&path)?;
    assert_eq!(s.end(), end);
    let run = |s: &Session, from: u64| -> Result<Vec<Frame>> {
        let mut graph = Graph::new(s, from, false)?;
        let (mut out, mut block) = (vec![], [[0.; 2]; BLOCK]);
        loop {
            let n = graph.block(&mut block)?;
            if n == 0 {
                return Ok(out);
            }
            out.extend(&block[..n]);
        }
    };
    let whole = run(&s, end - 6_000)?;
    assert_eq!(whole.len(), 6_000);
    assert!(whole[..1_000].iter().flatten().all(|x| *x == 0.));
    assert!(whole[1_000..].iter().any(|f| f[0].abs() > 0.1));
    // A later start reads the same frames: positions stay exact out here.
    assert_eq!(run(&s, end - 1_234)?, whole[6_000 - 1_234..]);
    let (mut p, mut speaker) = Playback::prepare(&s, end - 3_000, false, 44_100, 0)?;
    let heard = listen(&p, &mut speaker, usize::MAX);
    assert_eq!(heard.len() as u64, (3_000 * 44_100u64).div_ceil(48_000));
    assert_eq!(p.position(), end);
    p.stop()?;
    // One frame further is not a valid project.
    let mut s = s;
    s.tracks[0].lane.clips[0].start += 1;
    let over = dir.path().join("over.tcs");
    s.save(&over, false)?;
    assert!(Session::open(&over).is_err());
    // A mix and its stems may last as long as the arrangement. So may a bounce,
    // as a source holds as much.
    s.tracks[0].lane.clips[0].start = end - 5_000;
    let stop = mastering::Progress::default();
    stop.cancel();
    for name in ["long.wav", "long.stems"] {
        let path = dir.path().join(name);
        let opts = mastering::Options::default();
        let e = if name.ends_with("wav") {
            mastering::render(&s, &path, opts, &stop).map(drop)
        } else {
            mastering::render_stems(&s, &path, opts, &stop).map(drop)
        };
        assert_eq!(e.unwrap_err().to_string(), "Export cancelled");
        let opts = mastering::Options { tail: 1, ..opts };
        let e = mastering::render_stems(&s, &path, opts, &stop).unwrap_err();
        assert!(e.to_string().contains("length limit"), "{e:#}");
    }
    const { assert!(session::MAX_MEDIA >= session::MAX_FRAMES) };
    Ok(())
}

#[test]
#[ignore = "renders a whole day twice"]
fn the_end_of_a_whole_day_exports_as_it_plays() -> Result<()> {
    let end = session::MAX_FRAMES;
    let mut s = song(5_000, noise)?;
    s.tracks[0].lane.clips[0].start = end - 5_000;
    let dir = tempdir()?;
    let opts = mastering::Options {
        range: Some((end - 6_000, end)),
        ..Default::default()
    };
    let (mut p, mut speaker) = Playback::prepare(&s, end - 6_000, false, RATE, 0)?;
    let heard = listen(&p, &mut speaker, usize::MAX);
    p.stop()?;
    let idle = mastering::Progress::default();
    let mix = dir.path().join("end.wav");
    assert_eq!(mastering::render(&s, &mix, opts, &idle)?.frames, 6_000);
    assert!(floats(&mix)? == heard.as_flattened());
    let folder = dir.path().join("end.stems");
    mastering::render_stems(&s, &folder, opts, &idle)?;
    assert!(floats(&folder.join("01 Source.wav"))? == heard.as_flattened());
    Ok(())
}

fn floats(path: &Path) -> Result<Vec<f32>> {
    let wav = WavReader::open(path)?;
    Ok(wav.into_samples().collect::<hound::Result<_>>()?)
}

#[test]
fn edited_sequences_export_as_they_play() -> Result<()> {
    let note = |tick, key, velocity| session::Note {
        tick,
        key,
        len: session::STEP * 2,
        velocity,
        expression: Default::default(),
        ops: Default::default(),
    };
    let mut seq = session::Sequence::new(97, 24);
    seq.notes = (0..24 * 8)
        .map(|i| note(i * session::STEP * 2, 48 + (i * 7 % 24) as u8, 90))
        .collect();
    let voice = session::Voice::Saw;
    let new = |seq: &session::Sequence| {
        session::sequence_track("Lead".into(), seq.clone(), voice, 20, &[])
    };
    let mut s = Session {
        tracks: vec![new(&seq)?, new(&seq)?],
        master: 0.8,
        bpm: 97.into(),
        ..Default::default()
    };
    // Change, remove and add a few notes, as the piano roll does. Only the
    // parts around them render again.
    seq.notes[40] = note(40 * session::STEP * 2, 90, 127);
    seq.notes.remove(100);
    seq.notes
        .push(note(24 * session::BAR - session::STEP * 2 - 7, 30, 60));
    seq.tidy();
    let before = super::tests::render(&s)?;
    s.resequence(0, seq.clone(), voice, 20)?;
    let mut fresh = s.clone();
    fresh.tracks[0].media = new(&seq)?.media;
    let (mut p, mut speaker) = Playback::prepare(&s, 0, false, RATE, 0)?;
    let heard = listen(&p, &mut speaker, usize::MAX);
    p.stop()?;
    let heard = heard.as_flattened();
    assert!(heard != before && heard == super::tests::render(&fresh)?);
    let dir = tempdir()?;
    let mix = dir.path().join("mix.wav");
    export(&s, &mix)?;
    assert!(floats(&mix)? == heard);
    let folder = dir.path().join("mix.stems");
    export(&s, &folder)?;
    let (a, b) = (
        floats(&folder.join("01 Lead.wav"))?,
        floats(&folder.join("02 Lead.wav"))?,
    );
    assert!(a != b && a.len() == heard.len() && b.len() == heard.len());
    let sums = a.iter().zip(&b).map(|(a, b)| a + b);
    assert!(sums.zip(heard).all(|(a, b)| (a - b).abs() < 1e-6));
    Ok(())
}

/// Every stem of a large session, in track order.
fn large_stems(spec: mastering::Spec, dir: &Path) -> Result<(Session, Vec<PathBuf>)> {
    let s = large(LARGE, false)?;
    let opts = mastering::Options {
        spec,
        ..Default::default()
    };
    let folder = dir.join("all.stems");
    let sum = mastering::render_stems(&s, &folder, opts, &Default::default())?;
    let frames = (s.end() * u64::from(spec.rate) + 24_000) / 48_000;
    assert_eq!((sum.files, sum.frames), (LARGE, frames));
    let mut paths = fs::read_dir(&folder)?
        .map(|e| Ok(e?.path()))
        .collect::<Result<Vec<_>>>()?;
    paths.sort();
    for (i, path) in paths.iter().enumerate() {
        let name = format!("{:03} Track {}", i + 1, i + 1);
        assert_eq!(path.file_stem().unwrap(), name.as_str());
    }
    assert_eq!(paths.len(), LARGE);
    Ok((s, paths))
}

#[test]
fn stems_of_a_large_session_add_up_at_another_rate() -> Result<()> {
    let dir = tempdir()?;
    let spec = mastering::Spec {
        rate: 96_000,
        ..Default::default()
    };
    let (s, paths) = large_stems(spec, dir.path())?;
    let opts = mastering::Options {
        spec,
        ..Default::default()
    };
    let mix = dir.path().join("mix.wav");
    mastering::render(&s, &mix, opts, &Default::default())?;
    let mix = floats(&mix)?;
    let mut sum = vec![0f64; mix.len()];
    for path in paths {
        let stem = floats(&path)?;
        assert_eq!(stem.len(), sum.len());
        for (sum, x) in sum.iter_mut().zip(stem) {
            *sum += f64::from(x);
        }
    }
    assert!(mix.iter().any(|x| x.abs() > 0.01));
    let same = |(a, b): (&f64, &f32)| (a - f64::from(*b)).abs() < 1e-5;
    assert!(sum.iter().zip(&mix).all(same));
    Ok(())
}

#[test]
#[ignore = "runs 256 FFmpeg encoders at once"]
fn a_large_session_exports_lossy_stems() -> Result<()> {
    let spec = mastering::Spec {
        format: mastering::Format::Mp3,
        ..Default::default()
    };
    if let Err(e) = mastering::Codecs::find().check(spec.format) {
        eprintln!("SKIPPED: {e}");
        return Ok(());
    }
    let dir = tempdir()?;
    let began = Instant::now();
    large_stems(spec, dir.path())?;
    println!("256 MP3 stems in {:.1} s", began.elapsed().as_secs_f64());
    Ok(())
}

#[test]
#[ignore = "measures the speed of a full session"]
fn full_session_speed() -> Result<()> {
    let mut s = large(LARGE, true)?;
    // Long clips, so this is streaming rather than constant seeking.
    for t in &mut s.tracks {
        t.media = track(RATE as u64 * 5, |n| noise(n) / 64.)?.media;
        t.lane.clips[0].len = t.media.frames;
    }
    let mut graph = Graph::new(&s, 0, true)?;
    let mut block = [[0.; 2]; BLOCK];
    let (mut worst, began) = (Duration::ZERO, Instant::now());
    let blocks = 60 * RATE as usize / BLOCK;
    for _ in 0..blocks {
        let at = Instant::now();
        graph.block(&mut block)?;
        worst = worst.max(at.elapsed());
    }
    println!(
        "{:.1}x real time, slowest block {worst:?} of 5.3 ms",
        60. / began.elapsed().as_secs_f64()
    );
    for (from, to) in [(48_000, 44_100), (192_000, 44_100), (192_000, 48_000)] {
        let mut r = Resampler::new(from, to).unwrap();
        let began = Instant::now();
        for _ in 0..from * 10 {
            r.push([0.25; 2]);
            while std::hint::black_box(r.pull()).is_some() {}
        }
        println!(
            "{from} to {to}: {:.0}x real time",
            10. / began.elapsed().as_secs_f64()
        );
    }
    Ok(())
}

#[test]
fn listening_passes_on_one_input_or_the_first_pair() {
    for (only, want) in [
        (None, [0.1, 0.2]),
        (Some(2), [0.3; 2]),
        (Some(9), [0.1, 0.2]),
    ] {
        let (tx, mut speaker, _) = monitor(RATE, RATE, Rate::FILE);
        let (mut capture, _) = Recording::capture(RATE, 0, 4, Some(tx));
        capture.tx.clear();
        capture.only = only;
        capture.take(&[0.1f32, 0.2, 0.3, 0.4].repeat(64));
        let mut heard = [0f32; 128];
        speaker.fill(&mut heard);
        // Monitoring is half as loud, as it is while recording.
        for pair in heard.chunks(2) {
            assert!((pair[0] - want[0] / 2.).abs() < 1e-6, "{only:?}");
            assert!((pair[1] - want[1] / 2.).abs() < 1e-6, "{only:?}");
        }
    }
}

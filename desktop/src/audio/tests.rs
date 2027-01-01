// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use std::{fs, io::Read};
use tempfile::tempdir;

pub(super) fn fixture(dir: &Path) -> Result<Session> {
    let mut s = Session::default();
    for i in 0..2 {
        let path = dir.join(format!("source-{i}.wav"));
        let mut writer = WavWriter::create(&path, session::spec())?;
        for n in 0..1103 {
            let value = if n == 0 { 0.5 } else { (n % 8) as f32 / 128. };
            writer.write_sample(value)?;
            writer.write_sample(-value / 2.)?;
        }
        writer.finalize()?;
        let mut track = session::import(&path)?;
        fs::remove_file(path)?;
        track.lane.clips[0].start = 7 + 32 * i;
        s.tracks.push(track);
    }
    Ok(s)
}

/// Look until something is so. It sleeps in between: a test that spins while it
/// waits takes a processor from the very threads that it waits for, and one
/// without an end keeps it for ever when they have stopped.
pub(crate) fn wait(what: &str, mut done: impl FnMut() -> bool) {
    let until = std::time::Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(std::time::Instant::now() < until, "{what}");
        thread::sleep(Duration::from_micros(50));
    }
}
/// Write a program that a test starts. Another process does it: while this one
/// has the file open, a test beside this one may start a program, which takes
/// the open file along for a moment, and what is open for writing cannot run.
pub(crate) fn write_program(path: &Path, from: impl Read) -> Result<()> {
    let mut child = std::process::Command::new("sh")
        .args(["-c", "cat > \"$0\""])
        .arg(path)
        .stdin(std::process::Stdio::piped())
        .spawn()?;
    std::io::copy(&mut { from }, &mut child.stdin.take().context("no input")?)?;
    ensure!(child.wait()?.success(), "the program was not written");
    Ok(())
}
/// How many frames of audio lie in a WAV file by now, whatever its head says.
/// Some of the last ones may be on their way.
pub(crate) fn frames_in(path: &Path) -> u64 {
    let mut head = [0; 44];
    let mut file = File::open(path).unwrap();
    if file.read_exact(&mut head).is_err() {
        return 0;
    }
    let one = u16::from_le_bytes([head[32], head[33]]).max(1);
    file.metadata().unwrap().len().saturating_sub(4_096) / u64::from(one)
}
impl Speaker {
    /// Until so many frames are in the queue, or no more come.
    pub(crate) fn until_there(&self, frames: usize) {
        let there = || self.rx.slots() >= frames || self.rx.is_abandoned();
        wait("the queue never filled", there);
    }
}

/// The device's side of a playback that has no device.
pub struct Listener(Speaker);
impl Listener {
    /// Play up to this many frames, as fast as they are rendered.
    pub fn hear(&mut self, frames: usize) -> Vec<Frame> {
        let mut out: Vec<Frame> = vec![];
        while out.len() < frames && !self.0.stats.finished.load(Relaxed) {
            let want = (frames - out.len()).min(256);
            self.0.until_there(want);
            let n = self.0.rx.slots().min(want);
            let mut data = vec![0f32; want * 2];
            self.0.fill(&mut data);
            out.extend(data[..n * 2].chunks_exact(2).map(|f| [f[0], f[1]]));
        }
        out
    }
}
impl Playback {
    /// Playback for tests. Drop the listener before stopping it.
    pub fn silent(s: &Session, start: u64, cycle: bool) -> Result<(Self, Listener)> {
        Self::silent_at(s, start, cycle, RATE)
    }
    /// The same on a device that runs at this rate.
    pub fn silent_at(s: &Session, start: u64, cycle: bool, rate: u32) -> Result<(Self, Listener)> {
        let (p, speaker) = Self::prepare(s, start, cycle, rate, 0)?;
        Ok((p, Listener(speaker)))
    }
}

pub(crate) fn render(s: &Session) -> Result<Vec<f32>> {
    excerpt(s, 0, usize::MAX)
}
/// So many frames from the start, or fewer if behind the frame `from` nothing
/// has sounded for half a second.
pub(crate) fn until_still(s: &Session, from: usize, most: usize) -> Result<Vec<f32>> {
    let mut graph = Graph::new(s, 0, false)?;
    let mut pcm = Vec::with_capacity(most * 2);
    let mut buf = [[0.; 2]; BLOCK];
    let mut still = 0;
    while pcm.len() / 2 < most {
        let n = graph.block(&mut buf)?;
        if n == 0 {
            break;
        }
        pcm.extend(buf[..n].as_flattened());
        let silent = buf[..n].iter().all(|f| *f == [0.; 2]);
        still = if silent { still + n } else { 0 };
        if still > RATE as usize / 2 && pcm.len() / 2 > from + RATE as usize / 2 {
            break;
        }
    }
    Ok(pcm)
}
/// So many frames from a place on, or what there is.
pub(crate) fn excerpt(s: &Session, from: u64, most: usize) -> Result<Vec<f32>> {
    let mut graph = Graph::new(s, from, false)?;
    let mut pcm = vec![];
    let mut buf = [[0.; 2]; BLOCK];
    loop {
        let frames = graph.block(&mut buf)?;
        if frames == 0 || pcm.len() / 2 >= most {
            return Ok(pcm);
        }
        pcm.extend(buf[..frames].iter().flatten().copied());
    }
}

#[test]
fn reopened_mix_matches_pre_device_graph_including_partial_block() -> Result<()> {
    let tmp = tempdir()?;
    let mut s = fixture(tmp.path())?;
    let baseline = render(&s)?;
    assert_eq!(baseline.len(), 1142 * 2);
    assert_eq!(baseline.iter().position(|x| *x != 0.), Some(14));
    assert!(!s.tracks[0].split(0, 7));
    assert!(s.tracks[0].split(0, 259));
    assert_eq!(baseline, render(&s)?);
    s.tracks[0].lane.clips[1].start += 11;
    s.tracks[0].lane.pan = 0.6;
    s.tracks[1].lane.fx = Fx::Filter;
    s.tracks[1].lane.cutoff = 830.;
    s.master = 0.51;
    let expected = render(&s)?;
    assert_ne!(expected, baseline);
    let path = tmp.path().join("test.tcs");
    s.save(&path, false)?;
    drop(s);
    let saved = Session::open(&path)?;
    let target = tmp.path().join("mix.wav");
    export(&saved, &target)?;
    assert!(export(&saved, &target).is_err());
    let mut reader = WavReader::open(&target)?;
    assert_eq!(reader.spec(), session::spec());
    assert_eq!(
        expected,
        reader.samples::<f32>().collect::<hound::Result<Vec<_>>>()?
    );
    Ok(())
}

#[test]
fn arranged_fill_returns_in_phase_and_preserves_the_backing_track() -> Result<()> {
    // Reference output for a future launcher, not a simulation of its UI.
    // At 127 BPM, these absolute beat boundaries fall inside 256-frame blocks.
    let (bar, fill, release, stop, resume, end) =
        (90_709, 113_386, 136_063, 158_740, 181_417, 204_094);
    let tmp = tempdir()?;
    let mut s = Session {
        bpm: 127.into(),
        master: 1.,
        ..Session::default()
    };
    // Each source frame has a unique, exactly representable phase marker.
    let marker = |n: u64| (n + 1) as f32 / 524_288.;
    for backing in [false, true] {
        let path = tmp.path().join("input.wav");
        let mut wav = WavWriter::create(&path, session::spec())?;
        for n in 0..end {
            wav.write_sample(if backing { 0. } else { marker(n) })?;
            wav.write_sample(if backing { -marker(n) } else { 0. })?;
        }
        wav.finalize()?;
        let mut track = session::import(&path)?;
        fs::remove_file(path)?;
        track.lane.volume = 1.;
        if backing {
            track.lane.pan = 1.;
        }
        s.tracks.push(track);
    }
    let place = |start, until, offset| session::Clip {
        start,
        offset,
        len: until - start,
        ..Default::default()
    };
    s.tracks[0].lane.clips = vec![
        place(0, fill, 0),
        place(fill, release, fill - bar),
        place(release, stop, release),
        place(resume, end, resume),
    ];
    let pcm = render(&s)?;
    assert_eq!(pcm.len() as u64, end * 2);
    for (n, frame) in pcm.chunks_exact(2).enumerate() {
        let n = n as u64;
        let lead = if (fill..release).contains(&n) {
            marker(n - bar)
        } else if (stop..resume).contains(&n) {
            0.
        } else {
            marker(n)
        };
        assert_eq!(frame, [lead, -marker(n)], "frame {n}");
    }
    let project = tmp.path().join("fill.tcs");
    s.save(&project, false)?;
    drop(s);
    let wav = tmp.path().join("fill.wav");
    export(&Session::open(&project)?, &wav)?;
    let written = WavReader::open(wav)?.into_samples::<f32>();
    assert!(written.collect::<hound::Result<Vec<_>>>()? == pcm);
    Ok(())
}

#[test]
fn loop_reads_partial_and_wrapped_segments_without_stale_samples() -> Result<()> {
    let tmp = tempdir()?;
    let mut s = fixture(tmp.path())?;
    s.tracks[1].lane.solo = true;
    let expected = render(&s)?;
    let mut graph = Graph::new(&s, s.end() - 23, true)?;
    let mut block = [[0.; 2]; BLOCK];
    for round in 0..15 {
        assert_eq!(graph.block(&mut block)?, BLOCK);
        for (index, pair) in block.iter().enumerate() {
            let pos = 2 * ((round * BLOCK + index + s.end() as usize - 23) % s.end() as usize);
            assert_eq!(pair, &expected[pos..pos + 2]);
        }
    }
    Ok(())
}

#[test]
fn failed_writes_and_bad_documents_preserve_last_good_session() -> Result<()> {
    let tmp = tempdir()?;
    let s = fixture(tmp.path())?;
    let path = tmp.path().join("good.tcs");
    s.save(&path, false)?;
    let original = fs::read(&path)?;
    assert!(s.save(&path, false).is_err());
    fs::write(&s.tracks[0].media.path, b"truncated")?;
    assert!(s.save(&path, true).is_err());
    fs::remove_file(&s.tracks[0].media.path)?;
    assert!(s.save(&path, true).is_err());
    assert!(session::atomic_file(&path, true, |_| bail!("write interrupted")).is_err());
    assert_eq!(fs::read(&path)?, original);
    let bad = tmp.path().join("bad.tcs");
    for bytes in [&original[..original.len() - 1], &original[..7], b"TRKCRF01"] {
        fs::write(&bad, bytes)?;
        assert!(Session::open(&bad).is_err());
        assert_eq!(fs::read(&bad)?, bytes);
    }
    Ok(())
}

#[test]
fn capture_drains_final_frames_and_freezes_take() -> Result<()> {
    let tmp = tempdir()?;
    let path = tmp.path().join("take.wav");
    let (mut tx, rx) = RingBuffer::new(RATE as usize + 3);
    for _ in 0..RATE + 3 {
        tx.push([0.25, -0.5]).unwrap();
    }
    drop(tx);
    write_take(
        File::create(&path)?,
        rx,
        &Stats::default(),
        None,
        session::MAX_MEDIA,
        Rate::FILE,
    )?;
    let take = session::Track::take(&path, 375)?;
    fs::write(&path, b"external modification")?;
    assert_eq!(take.lane.clips[0].start, 375);
    let mut wav = WavReader::open(&take.media.path)?;
    assert_eq!(wav.duration(), RATE + 3);
    assert_eq!(wav.samples::<f32>().last().unwrap()?, -0.5);
    Ok(())
}

#[test]
#[ignore = "writes four 601-second stereo sources and a full mix"]
fn stream_four_long_tracks_and_seek() -> Result<()> {
    let tmp = tempdir()?;
    let frames = RATE * 601;
    let mut s = Session::default();
    for i in 0..4 {
        let path = tmp.path().join(format!("long-{i}.wav"));
        let mut writer = WavWriter::create(&path, session::spec())?;
        for n in 0..frames {
            let x = if n % RATE < 600 { 0.125 } else { 0. };
            writer.write_sample(x)?;
            writer.write_sample(-x)?;
        }
        writer.finalize()?;
        s.tracks.push(session::import(&path)?);
        fs::remove_file(path)?;
    }
    for n in 0..200 {
        let start = (n * 137 % 601) * RATE;
        let mut graph = Graph::new(&s, start as u64, false)?;
        let mut block = [[0.; 2]; BLOCK];
        assert_eq!(graph.block(&mut block)?, BLOCK);
        assert!(block[0][0] > 0.);
    }
    let out = tmp.path().join("mix.wav");
    export(&s, &out)?;
    assert_eq!(WavReader::open(out)?.duration(), frames);
    println!(
        "{} stereo frames per lane, 200 seeks, {}",
        frames,
        fs::read_to_string("/proc/self/status")?
            .lines()
            .find(|line| line.starts_with("VmHWM:"))
            .unwrap()
    );
    Ok(())
}

#[test]
fn live_scene_and_return_print_exactly_as_heard() -> Result<()> {
    let tmp = tempdir()?;
    let mut s = Session {
        bpm: 127.into(),
        ..Default::default()
    };
    for pitch in [60, 64] {
        let mut t = session::pattern(
            127,
            vec![(0, pitch, 110), (3, pitch + 2, 90), (8, pitch + 4, 95)],
        )?;
        t.split(0, 7071);
        s.tracks.push(t);
    }
    s.tracks[0].lane.bus = true;
    s.tracks[1].lane.duck = true;
    s.tracks[0].lane.send = 0.15;
    s.tracks[1].lane.automation = vec![(0, 0.2), (40000, 1.5)];
    let mut graph = Graph::new(&s, 0, false)?;
    let (tx, rx) = mpsc::channel();
    graph.queue(None, Some(1), &tx);
    graph.queue(Some(0), Some(0), &tx);
    let mut live = vec![];
    let mut buf = [[0.; 2]; BLOCK];
    for n in 0.. {
        if n == 100 {
            graph.queue(None, None, &tx);
        }
        let count = graph.block(&mut buf)?;
        live.extend(buf[..count].iter().flatten().copied());
        if count < BLOCK {
            break;
        }
    }
    let events: Vec<_> = rx.try_iter().collect();
    assert_eq!(events.len(), 5);
    assert_eq!((events[0].frame, events[4].frame), (22677, 45354));
    assert_ne!(live, render(&s)?);
    s.capture(&events, s.end())?;
    assert_eq!(render(&s)?, live);
    let path = tmp.path().join("performance.tcs");
    s.save(&path, false)?;
    let reopened = Session::open(&path)?;
    assert_eq!(reopened.tracks[0].lane, s.tracks[0].lane);
    assert_eq!(render(&reopened)?, live);
    Ok(())
}

#[test]
fn punch_compensates_and_keeps_the_original() -> Result<()> {
    let tmp = tempdir()?;
    let s = fixture(tmp.path())?;
    let path = &s.tracks[0].media.path;
    let original = fs::read(path)?;
    let t = session::Track::punch(path, 50, 100, Some((25, 320)))?;
    let c = &t.lane.clips[0];
    assert_eq!((c.start, c.offset, c.len), (25, 75, 295));
    assert!(session::Track::punch(path, 0, 0, Some((1200, 1300))).is_err());
    assert_eq!(fs::read(path)?, original);
    Ok(())
}

#[test]
fn fades_survive_splits_and_comp_preserves_other_regions() -> Result<()> {
    let tmp = tempdir()?;
    let mut s = fixture(tmp.path())?;
    s.edit(0, 0, "Fade in", 100)?;
    let before = render(&s)?;
    s.edit(0, 0, "Group split", 70)?;
    assert_eq!(before, render(&s)?);
    assert!(s.edit(0, 0, "Comp", 0).is_err());
    s.tracks.push(s.tracks[1].clone());
    let backing = s.tracks[2].lane.clone();
    s.tracks[0].lane.comp_group = 1;
    s.tracks[1].lane.comp_group = 1;
    s.edit(0, 0, "Comp", 0)?;
    assert_eq!(s.tracks.pop().unwrap().lane, backing);
    assert!(s.tracks[1].lane.clips[0].silent);
    assert_eq!(render(&s)?[140..], before[140..]);
    let mut c = s.tracks[0].lane.clips[1].clone();
    c.start = c.end() - 40;
    s.tracks[0].lane.clips.push(c);
    s.edit(0, 1, "Crossfade", 0)?;
    let clips = &s.tracks[0].lane.clips;
    assert_eq!(clips[1].gain(1102), 0.);
    assert_eq!(clips[2].gain(clips[2].offset), 0.);
    Ok(())
}

/// A clip that was moved onto the one before it is the one that is chosen then.
#[test]
fn a_crossfade_goes_to_every_clip_that_the_chosen_one_overlaps() -> Result<()> {
    let mut s = Session::default();
    s.tracks.push(session::create("Three".into(), |w| {
        (0..20_000).try_for_each(|_| Ok(w.write_sample(0.5f32)?))
    })?);
    let clip = |start, len| session::Clip { start, len, ..Default::default() };
    s.tracks[0].lane.clips = vec![clip(0, 4_000), clip(3_000, 4_000), clip(6_500, 3_000)];
    let fades = |s: &Session| -> Vec<_> {
        s.tracks[0].lane.clips.iter().map(|c| (c.fade_in, c.fade_out)).collect()
    };
    let (ab, bc) = ((Some((0, 1_000)), Some((3_000, 4_000))), (Some((0, 500)), Some((3_500, 4_000))));
    let mut last = s.clone();
    last.edit(0, 2, "Crossfade", 0)?;
    assert_eq!(fades(&last), [(None, None), (None, bc.1), (bc.0, None)]);
    let mut first = s.clone();
    first.edit(0, 0, "Crossfade", 0)?;
    assert_eq!(fades(&first), [(None, ab.1), (ab.0, None), (None, None)]);
    s.edit(0, 1, "Crossfade", 0)?;
    assert_eq!(fades(&s), [(None, ab.1), (ab.0, bc.1), (bc.0, None)]);
    s.tracks[0].lane.clips.remove(1);
    assert!(s.edit(0, 1, "Crossfade", 0).is_err());
    Ok(())
}

#[test]
fn routing_and_automation_change_the_render() -> Result<()> {
    let tmp = tempdir()?;
    let mut s = fixture(tmp.path())?;
    let original = render(&s)?;
    s.tracks[0].lane.bus = true;
    s.tracks[1].lane.duck = true;
    assert_ne!(original, render(&s)?);
    s.bus_gain = 0.;
    s.tracks[1].lane.automation = vec![(0, 0.)];
    assert!(render(&s)?.iter().all(|x| *x == 0.));
    assert!(s
        .print_effect(0, "amp,volume=1", "amp_stereo", "1")
        .is_err());
    Ok(())
}

#[test]
#[ignore = "requires FFmpeg with LADSPA and SDK amp plugin"]
fn offline_processors_are_undoable_and_recall_without_plugins() -> Result<()> {
    let tmp = tempdir()?;
    let mut s = Session::default();
    s.tracks
        .push(session::pattern(120, vec![(0, 64, 127), (12, 60, 120)])?);
    let old = s.clone();
    let original = render(&old)?;
    s.print_effect(0, "amp", "amp_stereo", "0.5")?;
    let printed = render(&s)?;
    assert!(printed
        .iter()
        .zip(&original)
        .all(|(a, b)| (a - b * 0.5).abs() < 0.00001));
    s.edit(0, 0, "Stretch", 72000)?;
    let stretched = render(&s)?;
    assert_eq!(stretched.len(), 144000);
    assert!(stretched.iter().any(|x| x.abs() > 0.01));
    let path = tmp.path().join("printed.tcs");
    s.save(&path, false)?;
    assert_eq!(render(&Session::open(&path)?)?, stretched);
    assert_eq!(render(&old)?, original);
    Ok(())
}

#[test]
fn pinned_slots_survive_arrangement_edits_and_capture() -> Result<()> {
    let tmp = tempdir()?;
    let mut s = fixture(tmp.path())?;
    s.quantum = 0;
    s.set_slot(0, 4, Some(0))?;
    s.set_slot(0, 0, None)?;
    s.tracks[0].lane.clips[0].len = 100;
    s.tracks[0].lane.clips[0].offset = 300;
    let pinned = s.tracks[0].lane.slot(4).unwrap().clone();
    assert_eq!(pinned.len, 1103);
    assert!(s.tracks[0].lane.slot(0).is_none());
    assert!(s.set_slot(0, 16, Some(0)).is_err());
    let mut graph = Graph::new(&s, 0, false)?;
    let (tx, rx) = mpsc::channel();
    graph.queue(None, Some(4), &tx);
    let mut live = vec![];
    let mut buf = [[0.; 2]; BLOCK];
    for n in 0.. {
        if n == 3 {
            graph.queue(Some(0), None, &tx);
        }
        let count = graph.block(&mut buf)?;
        live.extend(buf[..count].iter().flatten().copied());
        if count < BLOCK {
            break;
        }
    }
    let events: Vec<_> = rx.try_iter().collect();
    assert_eq!(events.len(), 2);
    assert_eq!((events[0].frame, events[1].frame), (0, 768));
    assert_eq!(events[0].track, 0);
    assert_ne!(render(&s)?, live);
    s.capture(&events, s.end())?;
    assert_eq!(render(&s)?, live);
    let path = tmp.path().join("slots.tcs");
    s.save(&path, false)?;
    let restored = Session::open(&path)?;
    assert_eq!(restored.quantum, 0);
    assert_eq!(restored.tracks[0].lane.slot(4), Some(&pinned));
    assert_eq!(render(&restored)?, live);
    Ok(())
}

#[test]
fn launch_quantization_across_fractional_beats() -> Result<()> {
    let mut s = Session {
        bpm: 127.into(),
        ..Default::default()
    };
    let mut lane = session::pattern(127, vec![(0, 60, 127)])?;
    let mut c = lane.lane.clips[0].clone();
    c.start = c.len;
    lane.lane.clips.push(c);
    s.tracks.push(lane);
    for (q, frame) in [(0, 100), (1, 22677), (2, 45354), (4, 90709)] {
        s.quantum = q;
        let mut graph = Graph::new(&s, 100, false)?;
        let (tx, rx) = mpsc::channel();
        graph.queue(None, Some(0), &tx);
        assert_eq!(rx.try_recv()?.frame, frame);
    }
    Ok(())
}

#[test]
fn rack_order_bypass_modulation_and_recall() -> Result<()> {
    use session::Device;
    let tmp = tempdir()?;
    let mut s = fixture(tmp.path())?;
    let dry = render(&s)?;
    s.tracks[0].lane.chain = vec![Device::new(Fx::Filter), Device::new(Fx::Drive)];
    let filtered = render(&s)?;
    assert_ne!(filtered, dry);
    s.tracks[0].lane.chain.reverse();
    assert_ne!(render(&s)?, filtered);
    for d in &mut s.tracks[0].lane.chain {
        d.enabled = false;
    }
    assert_eq!(render(&s)?, dry);
    s.tracks[0].lane.depth = 0.8;
    s.tracks[0].lane.pan_depth = 0.7;
    s.tracks[0].lane.period = 0.125;
    let wet = render(&s)?;
    assert_ne!(wet, dry);
    let mut seek = Graph::new(&s, 211, false)?;
    let mut block = [[0.; 2]; BLOCK];
    seek.block(&mut block)?;
    assert!(block.iter().flatten().eq(wet[422..422 + BLOCK * 2].iter()));
    let path = tmp.path().join("rack.tcs");
    s.save(&path, false)?;
    assert_eq!(render(&Session::open(&path)?)?, wet);
    Ok(())
}

#[test]
fn synth_swing_and_revoice_preserve_source_length_and_edits() -> Result<()> {
    use session::Voice;
    let notes = vec![(1, 66, 127), (12, 61, 95)];
    let mut s = Session::default();
    s.tracks
        .push(session::synth(120, notes.clone(), Voice::Sine, 0)?);
    let original = render(&s)?;
    let old = s.clone();
    s.bpm = 137.into();
    s.set_slot(0, 3, Some(0))?;
    let mut prior = original.clone();
    for voice in [Voice::Saw, Voice::Triangle, Voice::Square, Voice::Sine] {
        s.revoice(0, notes.clone(), voice, 40)?;
        let rendered = render(&s)?;
        assert!(rendered[..16800].iter().all(|v| *v == 0.));
        assert_eq!(rendered.len(), original.len());
        assert_ne!(rendered, prior);
        prior = rendered;
    }
    assert_eq!(render(&old)?, original);
    assert_eq!(s.tracks[0].lane.slot(3).unwrap().len, 96000);
    assert!(s.revoice(0, notes, Voice::Sine, 61).is_err());
    Ok(())
}

#[test]
fn stems_sum_to_master_with_sidechain_and_keep_existing_outputs() -> Result<()> {
    let tmp = tempdir()?;
    let mut s = fixture(tmp.path())?;
    s.tracks[0].lane.bus = true;
    s.tracks[0].lane.name = "../Drums".into();
    s.tracks[1].lane.duck = true;
    s.tracks[1].lane.chain.push(session::Device::new(Fx::Drive));
    s.bus_gain = 0.64;
    let folder = tmp.path().join("print.stems");
    export(&s, &folder)?;
    assert!(export(&s, &folder).is_err());
    let master = render(&s)?;
    let mut sum = vec![0f32; master.len()];
    let mut count = 0;
    for entry in fs::read_dir(folder)? {
        let mut reader = WavReader::open(entry?.path())?;
        assert_eq!(reader.duration() as u64, s.end());
        for (output, x) in sum.iter_mut().zip(reader.samples::<f32>()) {
            *output += x?;
        }
        count += 1;
    }
    assert_eq!(count, 2);
    assert!(master.iter().zip(sum).all(|(x, y)| (x - y).abs() < 1e-6));
    Ok(())
}

#[test]
fn legacy_sessions_default_to_follow_mode_and_invalid_slots_are_rejected() -> Result<()> {
    let tmp = tempdir()?;
    let mut s = fixture(tmp.path())?;
    let path = tmp.path().join("legacy.tcs");
    let mix = render(&s)?;
    s.save(&path, false)?;
    let bytes = fs::read(&path)?;
    let end = 16 + u64::from_le_bytes(bytes[8..16].try_into()?) as usize;
    let mut header: serde_json::Value = serde_json::from_slice(&bytes[16..end])?;
    for key in ["meter", "markers", "quantum", "extra_groups"] {
        header.as_object_mut().unwrap().remove(key);
    }
    for lane in header["tracks"].as_array_mut().unwrap() {
        for key in [
            "slots",
            "chain",
            "depth",
            "pan_depth",
            "period",
            "voice",
            "swing",
            "has_appended_audio",
            "sound",
            "group",
            "plugin",
            "bypass",
            "follow",
            "pan_curve",
            "stepped",
            "sequence",
        ] {
            lane[0].as_object_mut().unwrap().remove(key);
        }
    }
    let mut old = bytes[..8].to_vec();
    let data = serde_json::to_vec(&header)?;
    old.extend((data.len() as u64).to_le_bytes());
    old.extend(data);
    old.extend(&bytes[end..]);
    fs::write(&path, &old)?;
    let restored = Session::open(&path)?;
    assert_eq!(restored.quantum, 1);
    assert_eq!(
        restored.tracks[0].lane.slot(0),
        Some(&s.tracks[0].lane.clips[0])
    );
    assert_eq!(mix, render(&restored)?);
    s.set_slot(0, 3, Some(0))?;
    s.tracks[0].lane.slots.as_mut().unwrap()[3]
        .as_mut()
        .unwrap()
        .len = 0;
    let bad = tmp.path().join("broken.tcs");
    s.save(&bad, false)?;
    assert!(Session::open(&bad).is_err());
    Ok(())
}

#[test]
fn follow_actions_run_at_exact_clip_ends() -> Result<()> {
    let mut s = Session::demo()?;
    s.tracks.truncate(1);
    s.quantum = 0;
    s.tracks[0].split(0, 999);
    s.tracks[0].split(1, 1576);
    s.tracks[0].lane.follow = 2;
    let mut g = Graph::new(&s, 0, false)?;
    let (tx, rx) = mpsc::channel();
    g.queue(None, Some(0), &tx);
    for _ in 0..8 {
        g.block(&mut [[0.; 2]; BLOCK])?;
    }
    assert_eq!(
        rx.try_iter().map(|e| (e.slot, e.frame)).collect::<Vec<_>>(),
        vec![(Some(0), 0), (Some(1), 999), (Some(2), 1576)]
    );
    Ok(())
}

#[test]
fn mapped_launch_uses_section_grid_and_next_marker() -> Result<()> {
    let tmp = tempdir()?;
    let mut s = fixture(tmp.path())?;
    s.timing(session::Marker {
        frame: 221,
        bpm: 90.into(),
        meter: 3,
    })?;
    s.tracks[0].lane.clips[0].start = 48000;
    let (tx, rx) = mpsc::channel();
    let mut g = Graph::new(&s, 0, false)?;
    g.queue(None, Some(0), &tx);
    assert_eq!(
        rx.try_iter().map(|e| e.frame).collect::<Vec<_>>(),
        vec![221, 221]
    );
    g.block(&mut [[0.; 2]; BLOCK])?;
    g.queue(Some(0), None, &tx);
    assert_eq!(rx.try_recv()?.frame, 32221);
    Ok(())
}

#[test]
fn invalid_maps_or_automation_cannot_reach_playback() -> Result<()> {
    let tmp = tempdir()?;
    let mut s = fixture(tmp.path())?;
    let path = tmp.path().join("broken.tcs");
    s.markers.push(session::Marker {
        frame: 50,
        bpm: 0.into(),
        meter: 4,
    });
    s.save(&path, false)?;
    assert!(Session::open(&path).is_err());
    s.markers.clear();
    s.tracks[0].lane.pan_curve = vec![(3, 0.), (3, 1.)];
    s.save(&path, true)?;
    assert!(Session::open(&path).is_err());
    Ok(())
}

#[test]
#[ignore = "accelerated one-hour engine endurance run"]
fn hour_of_audio_with_repeated_edits_and_seeks() -> Result<()> {
    let tmp = tempdir()?;
    let mut s = fixture(tmp.path())?;
    s.tracks[0].lane.bus = true;
    s.tracks[1].lane.duck = true;
    s.tracks[1].lane.pan_curve = vec![(0, -0.5), (900, 0.3)];
    let mut out = [[0.; 2]; BLOCK];
    let mut rendered = 0;
    let began = std::time::Instant::now();
    for minute in 0..60 {
        s.tracks[0].lane.volume = 0.4 + (minute % 5) as f64 / 10.;
        s.tracks[1].lane.automation = vec![(0, 0.5), (800, 0.9)];
        let mut g = Graph::new(&s, (minute * 187) % s.end(), true)?;
        for _ in 0..RATE as usize * 60 / BLOCK {
            assert_eq!(g.block(&mut out)?, BLOCK);
            assert!(out.iter().flatten().all(|x| x.is_finite()));
            rendered += BLOCK;
        }
        if minute % 10 == 0 {
            let path = tmp.path().join("recovery.tcs");
            s.save(&path, true)?;
            s = Session::open(&path)?;
        }
    }
    assert_eq!(rendered, RATE as usize * 3600);
    println!(
        "{} frames in {:.2}s, 60 render graphs, six project round trips",
        rendered,
        began.elapsed().as_secs_f64()
    );
    Ok(())
}

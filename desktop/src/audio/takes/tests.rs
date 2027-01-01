// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::session::{takes::Monitor, Track};
use std::time::Instant;
use tempfile::tempdir;

const N: usize = 512;

fn keep(dir: &Path, depth: Depth) -> Keep {
    Keep {
        dir: dir.into(),
        depth,
        scratch: None,
    }
}
fn lane(name: &str, picks: &[usize]) -> Lane {
    Lane {
        name: name.into(),
        picks: picks.to_vec(),
    }
}
fn wait(what: &str, done: impl Fn() -> bool) {
    let until = Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(Instant::now() < until, "{what}");
        thread::sleep(Duration::from_micros(50));
    }
}
fn tape(f: &Files) -> Vec<Frame> {
    let mut bytes = vec![];
    use std::io::{Read, Seek};
    let mut file = f.tape.file().unwrap();
    file.seek(SeekFrom::Start(0)).unwrap();
    file.read_to_end(&mut bytes).unwrap();
    let all = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b));
    let all: Vec<f32> = all.collect();
    all.as_chunks::<2>().0.to_vec()
}
fn noise(i: usize) -> f32 {
    let x = (i as u32).wrapping_mul(0x9E37_79B9);
    ((x ^ x >> 15).wrapping_mul(0x85EB_CA77) >> 8) as f32 / (1 << 24) as f32 - 0.5
}
fn track(frames: u32, f: impl Fn(u32) -> f32) -> Track {
    let mut t = session::create("Tone".into(), |w| {
        (0..frames).try_for_each(|n| {
            w.write_sample(f(n))?;
            Ok(w.write_sample(-f(n) / 2.)?)
        })
    })
    .unwrap();
    t.lane.volume = 1.;
    t
}

/// In a project at another rate a take has the frames that the device gave as
/// well as those of the timeline.
#[test]
fn a_take_keeps_the_frames_of_the_engine() -> Result<()> {
    let dir = tempdir()?;
    for own in [Rate::ALL[0], Rate::ALL[3], Rate::ALL[5]] {
        let (mut line, mut mouth) = Line::simulated(own.hz(), 2);
        let lanes = [lane("Voice", &[0, 1])];
        let mut reel = line.record(&keep(dir.path(), Depth::Float), &lanes, own)?;
        let frames = own.usize() / 2;
        let data: Vec<f32> = (0..frames * 2).map(noise).collect();
        for block in data.chunks(N * 2) {
            mouth.hear(block, 2, 0, Instant::now());
        }
        wait("the writer is behind", || {
            reel.received() >= 24_000 && reel.written() > 20_000
        });
        line.finish();
        mouth.hear(&[0.; 2], 2, 0, Instant::now());
        reel.stop()?;
        let tape_of = &reel.files[0].tape;
        assert_eq!(tape_of.rate(), own);
        let mut file = tape_of.original()?.context("no frames of its own")?;
        use std::io::{Read, Seek};
        file.seek(SeekFrom::Start(0))?;
        let mut bytes = vec![];
        file.read_to_end(&mut bytes)?;
        let all = bytes.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b));
        assert!(all.eq(data.iter().copied()), "{}", own.name());
        assert_eq!(tape(&reel.files[0]).len(), 24_000);
    }
    Ok(())
}
#[test]
fn every_track_gets_its_own_channels_at_the_rate_of_the_device() -> Result<()> {
    let dir = tempdir()?;
    for (rate, depth) in [
        (48_000, Depth::Float),
        (96_000, Depth::Bits24),
        (44_100, Depth::Float),
    ] {
        let (mut line, mut mouth) = Line::simulated(rate, 4);
        let lanes = [lane("Voice", &[2]), lane("Keys / 2", &[0, 1])];
        assert!(line
            .record(&keep(dir.path(), depth), &[lane("X", &[4])], Rate::FILE)
            .is_err());
        let mut reel = line.record(&keep(dir.path(), depth), &lanes, Rate::FILE)?;
        let frames = rate as usize / 2;
        let data: Vec<f32> = (0..frames * 4).map(noise).collect();
        for block in data.chunks(N * 4) {
            mouth.hear(block, 4, 0, Instant::now());
        }
        wait("the writer is behind", || {
            reel.received() >= 24_000 && reel.written() > 20_000
        });
        line.finish();
        mouth.hear(&[0.; 4], 4, 0, Instant::now());
        reel.stop()?;
        assert_eq!((reel.began(), reel.lost()), (Some(0), (0, 0)));
        // The originals are what the device gave, to its last frame.
        let step = 1. / 8_388_608.;
        for (f, lane) in reel.files.iter().zip(&lanes) {
            let mut wav = WavReader::open(&f.original)?;
            let spec = wav.spec();
            assert_eq!(
                (spec.sample_rate, spec.channels as usize),
                (rate, lane.picks.len())
            );
            let read: Vec<f32> = match depth {
                Depth::Float => wav.samples::<f32>().map(|x| x.unwrap()).collect(),
                Depth::Bits24 => {
                    assert_eq!(spec.bits_per_sample, 24);
                    let all = wav.samples::<i32>().map(|x| x.unwrap() as f32 * step);
                    all.collect()
                }
            };
            assert_eq!(read.len(), frames * lane.picks.len());
            for (i, x) in read.iter().enumerate() {
                let c = lane.picks[i % lane.picks.len()];
                let want = data[i / lane.picks.len() * 4 + c];
                assert!((x - want).abs() <= if depth == Depth::Float { 0. } else { step });
            }
        }
        let name = reel.files[1]
            .original
            .file_name()
            .unwrap()
            .to_string_lossy();
        assert!(name.starts_with("Take-Keys---2-"), "{name}");
        // The other copy runs at the rate of the timeline.
        let voice = tape(&reel.files[0]);
        assert_eq!(voice.len(), 24_000);
        assert!(voice.iter().all(|f| f[0] == f[1]));
        if rate == RATE {
            let keys = tape(&reel.files[1]);
            assert!(keys
                .iter()
                .enumerate()
                .all(|(i, f)| *f == [data[i * 4], data[i * 4 + 1]]));
        }
    }
    Ok(())
}

#[test]
fn frames_without_room_are_counted_and_leave_everything_else_in_its_place() {
    let (mut pipe, mut drain) = Pipe::new(vec![0], 1_000);
    let mut out = vec![];
    let mut all: Vec<f32> = vec![];
    let put = |pipe: &mut Pipe, from: usize, n: usize| {
        pipe.put(77 + from as u64, n, |i, _| (from + i) as f32 + 1.);
    };
    // Two blocks fit. The next two do not, and then there is room again.
    for k in 0..4 {
        put(&mut pipe, k * 400, 400);
    }
    let h = pipe.health.clone();
    assert_eq!((h.lost.load(Relaxed), h.gaps.load(Relaxed)), (800, 1));
    while drain.take(300, &mut out) {
        all.extend(&out);
    }
    assert_eq!(all.len(), 800);
    put(&mut pipe, 1_600, 400);
    while drain.take(300, &mut out) {
        all.extend(&out);
    }
    assert_eq!(all.len(), 2_000);
    for (i, x) in all.iter().enumerate() {
        let want = if (800..1_600).contains(&i) {
            0.
        } else {
            i as f32 + 1.
        };
        assert_eq!(*x, want, "frame {i}");
    }
    assert_eq!(h.began.load(Relaxed), 77);
    // The end is not cut short by what was lost last.
    put(&mut pipe, 2_000, 900);
    put(&mut pipe, 2_900, 900);
    assert_eq!(h.offered.load(Relaxed), 3_800);
}

/// Play a session on a simulated output whose sound comes back at the input.
struct Room {
    play: Playback,
    out: simulated::Output,
    line: Line,
    mouth: simulated::Mouth,
    rate: u32,
    late: (u32, u32),
    air: Vec<f32>,
    base: Instant,
    blocks: u32,
    watch: Watch,
}
impl Room {
    fn new(s: &Session, start: u64, roll: Roll, rate: u32, late: (u32, u32)) -> Result<Self> {
        let (play, out) = Playback::simulated_roll(s, start, false, rate, None, roll)?;
        let (line, mouth) = Line::simulated(rate, 2);
        out.delay(late.0);
        Ok(Self {
            play,
            out,
            line,
            mouth,
            rate,
            late,
            air: vec![0.; (late.0 + late.1) as usize],
            base: Instant::now(),
            blocks: 0,
            watch: Watch::default(),
        })
    }
    /// One callback of each device. The input was opened a little earlier.
    fn turn(&mut self) {
        let at = |k: u32| Duration::from_secs_f64(k as f64 * N as f64 / self.rate as f64);
        let t = self.base + at(self.blocks);
        let heard = self.out.play(N, t);
        self.air.extend(heard);
        // What came until now, up to where the input is by this moment.
        let block: Vec<f32> = self.air.drain(..N.min(self.air.len())).collect();
        let mut block: Vec<f32> = block.iter().flat_map(|x| [*x, *x]).collect();
        block.resize(N * 2, 0.);
        self.mouth.hear(&block, 2, self.late.1 as u64, t + at(1));
        self.blocks += 1;
        self.watch.look(&self.play.clock(), &self.line, t);
    }
}

#[test]
fn a_click_played_out_and_back_in_lands_on_the_grid_to_the_sample() -> Result<()> {
    let dir = tempdir()?;
    // Silence with a click on it, as the metronome plays it.
    let s = Session {
        tracks: vec![track(48_000 * 3, |_| 0.)],
        master: 1.,
        ..Session::default()
    };
    let mut want = vec![[0f32; 2]; 48_000 * 3];
    let mut click = click::Click::new(&s, false);
    click.on = true;
    click.add(0, &mut want);
    for (rate, late, offset) in [
        (48_000, (0, 0), 0),
        (48_000, (1_024, 300), 0),
        (48_000, (777, 0), 25),
        (96_000, (2_048, 512), 0),
        (44_100, (333, 1_111), 0),
    ] {
        let mut room = Room::new(&s, 0, Roll::default(), rate, late)?;
        room.play.click(true);
        // The way back takes longer than both devices know of.
        let more = offset * rate as i64 / 48_000;
        room.air.resize(room.air.len() + more as usize, 0.);
        for _ in 0..7 {
            room.turn();
        }
        let mut reel = room
            .line
            .record(&keep(dir.path(), Depth::Float), &[lane("A", &[0])], Rate::FILE)?;
        while room.play.performed() < 100_000 {
            room.turn();
        }
        let began = reel.began().context("nothing came")?;
        let out = room.play.latency();
        let place = room.watch.place(&room.line, out, offset, began).unwrap();
        reel.stop()?;
        let take = tape(&reel.files[0]);
        if rate == RATE {
            // The first blocks went by before the click was turned on.
            for at in 24_000..90_000i64 {
                let x = take[(at - place) as usize][0];
                assert_eq!(x, want[at as usize][0], "{rate} {late:?} at {at}");
            }
            continue;
        }
        // Converted twice, the click is a little softer, but still in place.
        let score = |shift: i64| -> f64 {
            let part = 47_000..52_000i64;
            part.map(|at| {
                let x = take[(at + shift - place) as usize][0];
                f64::from(x) * f64::from(want[at as usize][0])
            })
            .sum()
        };
        let best = (-20..=20).max_by(|a, b| score(*a).total_cmp(&score(*b)));
        assert_eq!(best, Some(0), "{rate} {late:?}");
    }
    Ok(())
}

#[test]
fn tracks_buses_and_the_master_are_recorded_as_they_are_heard() -> Result<()> {
    let dir = tempdir()?;
    let mut s = Session {
        tracks: vec![
            track(96_000, |n| noise(n as usize) * 0.3),
            track(96_000, |n| (n as f32 * 0.05).sin() * 0.3),
        ],
        master: 0.5,
        ..Session::default()
    };
    s.tracks[0].lane.volume = 0.5;
    let master = super::super::tests::render(&s)?;
    let id = s.track_id(0)?;
    for buses in [false, true] {
        if buses {
            let bus = s.routing.add("Group")?;
            s.tracks[1].lane.routing.output = routing::Output::Bus(bus);
        }
        let k = keep(dir.path(), Depth::Float);
        let mut inputs = vec![Input::Master, Input::Track(id)];
        inputs.extend(buses.then_some(Input::Bus(1)));
        let mut taps = vec![];
        let mut reels = vec![];
        for i in inputs {
            let (tap, reel) = Tap::new(&s, i, &k, "Mix")?;
            taps.push(tap);
            reels.push(reel);
        }
        assert!(Tap::new(&s, Input::Track(99), &k, "Mix").is_err());
        // A count-in is heard and never recorded.
        let roll = Roll {
            intro: 48_000,
            taps,
            mix: None,
            notes: false,
            ..Roll::default()
        };
        let (mut p, mut out) = Playback::simulated_roll(&s, 5_000, false, RATE, None, roll)?;
        let mut heard = vec![];
        while !p.done() {
            assert!(heard.len() >= 48_000 || p.counting() > 0 && p.position() == 5_000);
            heard.extend(out.play(N, Instant::now()));
        }
        assert!(heard[..48_000].iter().any(|x| x.abs() > 0.1));
        p.stop()?;
        reels.iter_mut().try_for_each(Reel::stop)?;
        let own = |i: usize| -> Vec<Frame> {
            let t = &s.tracks[i];
            let all = t.media.samples(0, 96_000).unwrap();
            let all = all.as_chunks::<2>().0.iter();
            all.map(|f| f.map(|x| x * t.lane.volume as f32)).collect()
        };
        let near = |reel: &Reel, want: &[Frame]| {
            assert_eq!(reel.began(), Some(5_000));
            let got = tape(&reel.files[0]);
            assert_eq!(got.len(), 91_000);
            for (i, (a, b)) in got.iter().zip(&want[5_000..]).enumerate() {
                let off = (a[0] - b[0]).abs().max((a[1] - b[1]).abs());
                assert!(off < 1e-5, "frame {i}: {a:?} for {b:?}");
            }
        };
        near(&reels[0], master.as_chunks::<2>().0);
        near(&reels[1], &own(0));
        if buses {
            near(&reels[2], &own(1));
        }
    }
    Ok(())
}

#[test]
fn the_monitor_goes_through_the_devices_and_never_into_the_take() -> Result<()> {
    let dir = tempdir()?;
    let mut s = Session {
        tracks: vec![track(4_800, |_| 0.7), track(4_800, |_| 0.9)],
        master: 1.,
        ..Session::default()
    };
    s.tracks[1].lane.volume = 0.5;
    s.tracks[1].lane.pan = 1.;
    s.tracks[1].lane.record.monitor = Monitor::On;
    let (mut line, mut mouth) = Line::simulated(RATE, 2);
    let voices = vec![thru::Voice {
        track: 1,
        picks: vec![1],
    }];
    let (mut thru, speaker) = thru::Thru::new(&mut line, &s, voices, RATE)?;
    let mut out = simulated::Output::of(speaker);
    let mut reel = line.record(&keep(dir.path(), Depth::Float), &[lane("A", &[1])], Rate::FILE)?;
    let hear = |out: &mut simulated::Output, mouth: &mut simulated::Mouth, blocks: usize| {
        let mut heard = vec![];
        for _ in 0..blocks {
            let block: Vec<f32> = (0..N).flat_map(|_| [0.9, 0.2]).collect();
            mouth.hear(&block, 2, 0, Instant::now());
            out.waits(N);
            heard.extend(out.frames(N));
        }
        heard
    };
    // Closed, open, and closed again, each without a click.
    let x = hear(&mut out, &mut mouth, 4);
    assert!(x.iter().all(|f| *f == [0.; 2]));
    thru.gate(0, true);
    let x = hear(&mut out, &mut mouth, 8);
    let last = x[x.len() - 1];
    assert!(last[0].abs() < 1e-6 && last[1] > 0.05, "{last:?}");
    assert!(x.windows(2).all(|w| (w[1][1] - w[0][1]).abs() < 0.002));
    // It follows the devices of the track while it is open.
    let mut filter = session::Device::new(session::Fx::Filter);
    filter.amount = 30.;
    s.tracks[1].lane.chain.push(filter);
    s.tracks[1].lane.volume = 1.;
    thru.follow(&s)?;
    let y = hear(&mut out, &mut mouth, 40);
    assert!(y[y.len() - 1][1] > last[1] * 1.5);
    thru.gate(0, false);
    hear(&mut out, &mut mouth, 40);
    let rest = hear(&mut out, &mut mouth, 1)[N - 1];
    assert!(rest[0].abs() + rest[1].abs() < 1e-9);
    line.finish();
    mouth.hear(&[0.; 2], 2, 0, Instant::now());
    reel.stop()?;
    assert!(tape(&reel.files[0]).iter().all(|f| *f == [0.2; 2]));
    Ok(())
}

/// A delay in beats is as long as the tempo of the moment makes it, and what
/// rings goes on when that changes.
#[test]
fn the_monitor_goes_along_with_the_tempo() -> Result<()> {
    let mut s = Session {
        tracks: vec![track(4_800, |_| 0.)],
        master: 1.,
        ..Session::default()
    };
    s.tracks[0].lane.volume = 1.;
    let mut echo = sound::Module::new(sound::Kind::Echo);
    for (v, spec) in echo.params.iter_mut().zip(sound::Kind::Echo.specs()) {
        *v = match spec.name {
            "Sync" | "Mix" => 1.,
            "Beats" => 0.25,
            "Feedback" => 0.,
            _ => *v,
        };
    }
    s.tracks[0].lane.sound.enabled = true;
    s.tracks[0].lane.sound.insert(None, echo)?;
    let (mut line, mut mouth) = Line::simulated(RATE, 1);
    let voices = vec![thru::Voice {
        track: 0,
        picks: vec![0],
    }];
    let (mut thru, speaker) = thru::Thru::new(&mut line, &s, voices, RATE)?;
    thru.gate(0, true);
    let mut out = simulated::Output::of(speaker);
    let mut hear = |thru: &mut thru::Thru, bpm: f64| -> usize {
        thru.pace(bpm.into());
        let mut heard = vec![];
        for k in 0..60 {
            let mut block = [0f32; N];
            block[0] = if k == 30 { 0.9 } else { 0. };
            mouth.hear(&block, 1, 0, Instant::now());
            out.waits(N);
            heard.extend(out.frames(N).iter().map(|f| f[0].abs()));
        }
        let loud = |from: usize| {
            let all = heard.iter().enumerate().skip(from);
            all.max_by(|a, b| a.1.total_cmp(b.1)).map_or(0, |x| x.0)
        };
        loud(0) - 30 * N
    };
    let first = hear(&mut thru, 120.);
    let slower = hear(&mut thru, 96.5);
    let faster = hear(&mut thru, 171.25);
    // A quarter of a beat, wherever the way through the monitor adds a little.
    let quarter = |bpm: f64| 15. / bpm * RATE as f64;
    for (d, bpm) in [(slower, 96.5), (faster, 171.25)] {
        let by = d as f64 - first as f64 - (quarter(bpm) - quarter(120.));
        assert!(by.abs() < 40., "{first} {slower} {faster}");
    }
    Ok(())
}

/// A plug-in on the way to the ears is heard as late as it is, which is said
/// nowhere in the take. Its process goes on when the track around it changes.
#[test]
fn the_monitor_hears_plugins_as_late_as_they_are() -> Result<()> {
    use plugins::{live, studio_tests::studio, tests::setup};
    let _plugins = setup();
    let dir = tempdir()?;
    let mut s = Session {
        tracks: vec![track(4_800, |_| 0.)],
        master: 1.,
        ..Session::default()
    };
    s.tracks[0].lane.volume = 1.;
    let late = |s: &Session, id: Option<u64>| -> Result<usize> {
        let (mut line, mut mouth) = Line::simulated(RATE, 1);
        let voices = vec![thru::Voice {
            track: 0,
            picks: vec![0],
        }];
        let (mut thru, speaker) = thru::Thru::new(&mut line, s, voices, RATE)?;
        thru.gate(0, true);
        let mut out = simulated::Output::of(speaker);
        let mut reel = line.record(&keep(dir.path(), Depth::Float), &[lane("A", &[0])], Rate::FILE)?;
        let (mut sung, mut heard) = (vec![], vec![]);
        let mut turn = |out: &mut simulated::Output, heard: &mut Vec<f32>| {
            let block: Vec<f32> = (0..N).map(|i| noise(sung.len() + i)).collect();
            mouth.hear(&block, 1, 0, Instant::now());
            sung.extend(block);
            out.waits(N);
            heard.extend(out.frames(N).iter().map(|f| f[0]));
        };
        for k in 0..24 {
            turn(&mut out, &mut heard);
            let Some(id) = id else { continue };
            // It joins in once it is there.
            let i = live::find(id).context("no instance")?;
            assert!(i.ready(Instant::now() + Duration::from_secs(20)));
            if k == 8 {
                let mut other = s.clone();
                other.tracks[0].lane.name = "Another".into();
                other.tracks[0].lane.send = 0.;
                other.tracks[0].lane.cutoff = 300.;
                thru.follow(&other)?;
                assert!(Arc::ptr_eq(&i, &live::find(id).context("gone")?));
            }
        }
        line.finish();
        turn(&mut out, &mut heard);
        reel.stop()?;
        let kept = tape(&reel.files[0]);
        assert!(kept.len() >= 24 * N);
        assert!(kept.iter().zip(&sung).all(|(a, b)| *a == [*b; 2]));
        let from = 18 * N;
        let near = |d: &usize| (from..from + 2_000).all(|i| (heard[i] - sung[i - d]).abs() < 1e-5);
        (0..6 * N).find(near).context("never the same")
    };
    let plain = late(&s, None)?;
    let owner = automation::Owner::Track(0);
    let seat = session::hosted::insert(&mut s, owner, studio("late"), None)?;
    let id = s.plugin(seat).context("gone")?.uid();
    // A hundred frames, in ticks of sixteen.
    assert_eq!(late(&s, Some(id))? - plain, 112);
    Ok(())
}

#[test]
fn what_a_program_that_died_has_written_is_found() -> Result<()> {
    let dir = tempdir()?;
    let k = keep(dir.path(), Depth::Bits24);
    let (mut line, mut mouth) = Line::simulated(96_000, 1);
    let reel = line.record(&k, &[lane("Voice", &[0])], Rate::FILE)?;
    for i in 0..60 {
        let block: Vec<f32> = (0..N).map(|j| noise(i * N + j)).collect();
        mouth.hear(&block, 1, 0, Instant::now());
    }
    let size = || std::fs::metadata(&reel.files[0].original).map_or(0, |m| m.len());
    wait("nothing was written", || size() > 60_000);
    // As it is on the disk before the header was ever put right.
    let left = dir.path().join("left.wav");
    std::fs::copy(&reel.files[0].original, &left)?;
    let mut now = journal::Journal {
        title: "Song".into(),
        start: 48_000,
        ..Default::default()
    };
    now.lanes.push(journal::Entry {
        name: "Voice".into(),
        file: left.clone(),
        place: 47_000,
    });
    let open = journal::Open::new(dir.path(), now)?;
    // This program is still here, so it is no business of anybody else.
    assert!(journal::left(dir.path()).is_empty());
    let path = std::fs::read_dir(dir.path())?
        .flatten()
        .map(|f| f.path())
        .find(|p| p.extension().is_some_and(|x| x == "journal"))
        .context("no journal")?;
    let text = std::fs::read_to_string(&path)?;
    let pid = format!("\"pid\": {}", std::process::id());
    std::fs::write(&path, text.replace(&pid, "\"pid\": 4294967290"))?;
    let found = journal::left(dir.path());
    assert_eq!((found.len(), &found[0].1.title[..]), (1, "Song"));
    let t = journal::read(&found[0].1.lanes[0])?;
    let bytes = std::fs::metadata(&left)?.len() - 80;
    assert_eq!(t.media.frames, (bytes / 3).div_ceil(2));
    open.close();
    assert!(journal::left(dir.path()).is_empty());
    // Not every WAV file is ours to change.
    let other = track(100, |_| 0.);
    assert!(file::mend(other.media.origin()).is_err());
    Ok(())
}

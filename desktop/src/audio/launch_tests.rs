// SPDX-License-Identifier: GPL-3.0-or-later
//! The launcher against known samples: every frame that is heard is checked
//! against where it must come from.
use super::{performance::Command, tests::render, *};
use session::{
    launcher::{boundary, After, Cue, Mode, Quantum, BLEND, MAX_SCENES},
    Clip, Marker,
};
use tempfile::tempdir;

/// A value that names its frame, exactly representable at unity gain.
fn mark(n: u64) -> f32 {
    ((n % 60_000) + 1) as f32 / 131_072.
}
fn track(frames: u64, x: impl Fn(u64) -> f32) -> Result<session::Track> {
    let mut t = session::create("Source".into(), |w| {
        for n in 0..frames {
            w.write_sample(x(n))?;
            w.write_sample(-x(n))?;
        }
        Ok(())
    })?;
    t.lane.volume = 1.;
    Ok(t)
}
fn clip(offset: u64, len: u64) -> Clip {
    Clip {
        offset,
        len,
        ..Clip::default()
    }
}
/// One track with a silent arrangement of `song` frames in front of the audio
/// its slots play.
fn session(bpm: u32, song: u64, audio: u64, slots: Vec<Option<Clip>>) -> Result<Session> {
    let mut t = track(song + audio, |n| if n < song { 0. } else { mark(n - song) })?;
    t.lane.clips[0].len = song;
    let shifted = |c: Clip| Clip {
        offset: c.offset + song,
        ..c
    };
    t.lane.slots = Some(slots.into_iter().map(|c| c.map(shifted)).collect());
    Ok(Session {
        bpm: bpm.into(),
        master: 1.,
        tracks: vec![t],
        ..Session::default()
    })
}
pub(super) struct Rig {
    pub graph: Graph,
    tx: mpsc::Sender<Launch>,
    rx: mpsc::Receiver<Launch>,
    /// Left channel, from the first frame rendered.
    pub heard: Vec<f32>,
    start: u64,
}
impl Rig {
    pub fn new(s: &Session, start: u64, cycle: bool) -> Result<Self> {
        let (tx, rx) = mpsc::channel();
        let mut graph = Graph::new(s, start, cycle)?;
        graph.seed(7);
        Ok(Self {
            graph,
            tx,
            rx,
            heard: vec![],
            start,
        })
    }
    pub fn send(&mut self, c: Command) {
        self.graph.command(c, &self.tx);
    }
    /// Render past performance frame `to`. False once the transport ended.
    pub fn run(&mut self, to: u64) -> Result<bool> {
        let mut out = [[0.; 2]; BLOCK];
        while self.start + (self.heard.len() as u64) < to {
            let n = self.graph.block(&mut out)?;
            for f in &out[..n] {
                self.heard.push(f[0]);
            }
            if n < BLOCK {
                return Ok(false);
            }
        }
        Ok(true)
    }
    fn at(&self, frame: u64) -> f32 {
        self.heard[(frame - self.start) as usize]
    }
    /// What remains after replaced and cancelled announcements.
    pub fn events(&self) -> Vec<Launch> {
        let mut all = performance::Waiting::default();
        self.rx.try_iter().for_each(|e| all.push(e));
        all.take(u64::MAX).collect()
    }
    fn steps(&self) -> Vec<(Option<usize>, bool, u64)> {
        let short = |e: Launch| (e.slot, e.stop, e.frame);
        self.events().into_iter().map(short).collect()
    }
}
fn with(c: Clip, change: impl FnOnce(&mut Cue)) -> Clip {
    let mut c = c;
    c.set_cue(change);
    c
}
/// The rising half of a hand-over, `k` frames after it began.
fn rise(k: u64) -> f32 {
    session::launcher::Edge::new(0, false).gain(k)
}

#[test]
fn every_quantization_lands_on_its_exact_frame_also_across_tempo_changes() -> Result<()> {
    // Bars that are not whole frames, a new tempo and meter inside a bar, and
    // a third section after it.
    for bpm in [120, 127, 143] {
        let mut s = session(bpm, 2_000_000, 30_000, vec![Some(clip(0, 30_000))])?;
        for (frame, bpm, meter) in [(500_003, 97, 3), (1_100_001, 171, 4)] {
            s.timing(Marker {
                frame,
                bpm: bpm.into(),
                meter,
            })?;
        }
        let map = s.sections();
        for q in Quantum::ALL {
            for start in [0, 77, 499_000, 600_000, 1_300_123] {
                s.set_launch_quantum(q);
                let mut rig = Rig::new(&s, start, false)?;
                rig.run(start + 700)?;
                let asked = start + 768;
                rig.send(Command::Press(0, 0));
                let event = &rig.events()[0];
                let f = event.frame;
                // The first grid line after the request, counted from the
                // section start, unless the next section comes first.
                let sec = map[map.partition_point(|s| s.frame <= asked) - 1];
                let step = q.sixteenths(sec.meter) as f64 * 720_000. / sec.bpm.f64();
                let want = if q == Quantum::Off {
                    asked
                } else {
                    let k = ((asked - sec.frame) as f64 / step).floor() + 1.;
                    let mut line = sec.frame + (k * step).round() as u64;
                    if line <= asked {
                        line = sec.frame + ((k + 1.) * step).round() as u64;
                    }
                    line.min(sec.end)
                };
                assert_eq!(f, want, "{bpm} {q:?} from {start}");
                if f - start > 300_000 {
                    continue;
                }
                rig.run(f + 2 * BLEND)?;
                assert_eq!(rig.at(f - 1), 0.);
                for k in 0..2 * BLEND {
                    let want = mark(k) * rise(k);
                    assert_eq!(rig.at(f + k), want, "{bpm} {q:?} {start} +{k}");
                }
            }
        }
    }
    Ok(())
}

#[test]
fn clips_choose_their_own_quantization_and_scenes_launch_them_all() -> Result<()> {
    let own = |q| with(clip(0, 24_000), |c| c.quantum = Some(q));
    let mut s = session(120, 400_000, 24_000, vec![Some(clip(0, 24_000))])?;
    for q in [Quantum::Sixteenth, Quantum::Bars2, Quantum::Off] {
        let mut t = s.tracks[0].clone();
        let mut c = own(q);
        c.offset = 400_000;
        t.lane.slots = Some(vec![Some(c)]);
        s.tracks.push(t);
    }
    s.set_launch_quantum(Quantum::Half);
    let mut rig = Rig::new(&s, 0, false)?;
    rig.run(1_000)?;
    rig.send(Command::Launch(None, Some(0)));
    let mut frames: Vec<_> = rig.events().iter().map(|e| (e.track, e.frame)).collect();
    frames.sort_unstable();
    assert_eq!(frames, [(0, 48_000), (1, 6_000), (2, 192_000), (3, 1_024)]);
    // The project's setting reaches a running graph.
    rig.send(Command::Quantum(Quantum::Bar));
    rig.send(Command::Press(0, 0));
    assert_eq!(rig.steps(), [(Some(0), false, 96_000)]);
    Ok(())
}

#[test]
fn trigger_toggle_and_gate_answer_presses_and_releases() -> Result<()> {
    let slot = |mode| {
        Some(with(clip(0, 20_000), |c| {
            c.mode = mode;
            c.quantum = Some(Quantum::Quarter);
        }))
    };
    let slots = vec![slot(Mode::Trigger), slot(Mode::Toggle), slot(Mode::Gate)];
    let s = session(120, 1_000_000, 20_000, slots)?;
    let beat = 24_000;
    let mut rig = Rig::new(&s, 0, false)?;
    // Trigger starts, and starts over when pressed again.
    rig.run(256)?;
    rig.send(Command::Press(0, 0));
    rig.send(Command::Release(0, 0));
    rig.run(beat + 9_000)?;
    rig.send(Command::Press(0, 0));
    rig.run(2 * beat + 1_000)?;
    let steps = rig.steps();
    assert_eq!(steps, [(Some(0), false, beat), (Some(0), false, 2 * beat)]);
    assert_eq!(rig.at(2 * beat + 500), mark(500));
    // Toggle starts, stops on the next press, and may be pressed while queued.
    rig.send(Command::Press(0, 1));
    rig.run(3 * beat + 1_000)?;
    rig.send(Command::Press(0, 1));
    rig.run(4 * beat + 1_000)?;
    assert_eq!(
        rig.steps(),
        [(Some(1), false, 3 * beat), (None, true, 4 * beat)]
    );
    assert_eq!(rig.at(4 * beat + BLEND), 0.);
    // Gate plays until it is let go.
    rig.send(Command::Press(0, 2));
    rig.run(5 * beat + 1_000)?;
    assert_eq!(rig.at(5 * beat + 900), mark(900));
    rig.run(6 * beat + 1_000)?;
    rig.send(Command::Release(0, 2));
    rig.run(7 * beat + 1_000)?;
    assert_eq!(
        rig.steps(),
        [(Some(2), false, 5 * beat), (None, true, 7 * beat)]
    );
    assert_eq!(rig.at(7 * beat + BLEND), 0.);
    // Let go before its launch point, it never starts.
    rig.send(Command::Press(0, 2));
    rig.send(Command::Release(0, 2));
    assert!(rig.steps().is_empty());
    rig.run(8 * beat + 1_000)?;
    assert_eq!(rig.at(8 * beat + 500), 0.);
    Ok(())
}

#[test]
fn legato_takes_over_the_position_and_folds_it_into_the_loop() -> Result<()> {
    let q = |c: &mut Cue| c.quantum = Some(Quantum::Sixteenth);
    let long = with(clip(0, 48_000), q);
    // The same audio one offset further, so its frames can be told apart.
    let same = with(clip(50_000, 48_000), |c| {
        q(c);
        c.legato = true;
    });
    let short = with(clip(10_000, 9_000), |c| {
        q(c);
        c.legato = true;
        c.loop_start = 1_000;
        c.loop_len = 6_000;
    });
    let s = session(
        120,
        500_000,
        98_000,
        vec![Some(long), Some(same), Some(short)],
    )?;
    let mut rig = Rig::new(&s, 0, false)?;
    rig.send(Command::Press(0, 0));
    rig.run(18_100)?;
    rig.send(Command::Press(0, 1));
    rig.run(41_000)?;
    rig.send(Command::Press(0, 2));
    rig.run(60_000)?;
    let events = rig.events();
    let from: Vec<_> = events.iter().map(|e| (e.frame, e.from)).collect();
    // Launched on 6000, so it has played 18000 frames when it is replaced.
    // The third starts 36000 frames in: 1000 + (36000 - 1000) % 6000.
    assert_eq!(from, [(6_000, 0), (24_000, 18_000), (42_000, 6_000)]);
    assert_eq!(rig.at(24_000 + 500), mark(50_000 + 18_500));
    assert_eq!(rig.at(42_000 + 500), mark(10_000 + 6_500));
    assert_eq!(rig.at(42_000 + 1_500), mark(10_000 + 1_500));
    // Without a clip to follow it starts at its own start.
    let mut rig = Rig::new(&s, 0, false)?;
    rig.send(Command::Press(0, 1));
    assert_eq!(rig.events()[0].from, 0);
    Ok(())
}

#[test]
fn loops_start_offsets_and_single_passes_play_the_marked_part() -> Result<()> {
    let slots = vec![
        // A way in, then a loop inside the clip.
        Some(with(clip(100, 20_000), |c| {
            c.loop_start = 12_000;
            c.loop_len = 5_000;
            c.entry = 3_000;
        })),
        // Starts in the middle and plays to the end once.
        Some(with(clip(100, 20_000), |c| {
            c.looped = false;
            c.entry = 15_000;
        })),
    ];
    let mut s = session(120, 300_000, 21_000, slots)?;
    s.set_launch_quantum(Quantum::Quarter);
    let mut rig = Rig::new(&s, 0, false)?;
    rig.send(Command::Press(0, 0));
    rig.run(70_000)?;
    rig.send(Command::Press(0, 1));
    rig.run(110_000)?;
    for n in 24_000 + BLEND..72_000 {
        let p = n - 24_000 + 3_000;
        let p = if p < 17_000 {
            p
        } else {
            12_000 + (p - 12_000) % 5_000
        };
        assert_eq!(rig.at(n), mark(100 + p), "frame {n}");
    }
    for n in 72_000 + BLEND..110_000 {
        let p = n - 72_000 + 15_000;
        let want = if p < 20_000 { mark(100 + p) } else { 0. };
        assert_eq!(rig.at(n), want, "frame {n}");
    }
    Ok(())
}

#[test]
fn every_next_action_runs_after_its_plays_on_the_exact_frame() -> Result<()> {
    // Two blocks: slots 1 to 4, and slot 6 on its own.
    let session = |from: usize, next, plays| {
        let mut slots: Vec<_> = (0..6).map(|_| Some(clip(0, 6_000))).collect();
        slots[4] = None;
        slots[from] = Some(with(clip(0, 6_000), |c| {
            c.next = Some(next);
            c.plays = plays;
        }));
        session(120, 200_000, 6_000, slots)
    };
    let run = |from: usize, next, plays: u16| -> Result<Vec<_>> {
        let mut s = session(from, next, plays)?;
        s.set_launch_quantum(Quantum::Quarter);
        let mut rig = Rig::new(&s, 0, false)?;
        rig.send(Command::Press(0, from));
        rig.run(24_000 + 6_000 * plays as u64 + 3_000)?;
        Ok(rig.steps())
    };
    for plays in [1, 3] {
        let end = 24_000 + 6_000 * plays as u64;
        let first = (Some(1), false, 24_000);
        let to = |slot| vec![first, (Some(slot), false, end)];
        assert_eq!(run(1, After::Next, plays)?, to(2));
        assert_eq!(run(1, After::Previous, plays)?, to(0));
        assert_eq!(run(1, After::First, plays)?, to(0));
        assert_eq!(run(1, After::Last, plays)?, to(3));
        assert_eq!(run(1, After::RoundRobin, plays)?, to(2));
        assert_eq!(run(1, After::Stop, plays)?, [first, (None, true, end)]);
        assert_eq!(run(1, After::Return, plays)?, [first, (None, false, end)]);
    }
    // The ends of a block hold, or go round.
    let start = |j| (Some(j), false, 24_000);
    assert_eq!(run(3, After::Next, 1)?, [start(3)]);
    assert_eq!(run(0, After::Previous, 1)?, [start(0)]);
    assert_eq!(
        run(3, After::RoundRobin, 1)?,
        [start(3), (Some(0), false, 30_000)]
    );
    // Alone in its block, there is no other clip.
    assert_eq!(run(5, After::Other, 1)?, [start(5)]);

    // Random choices come from the seed, reach every clip of the block and
    // never leave it. Other never repeats.
    for next in [After::Random, After::Other] {
        let mut s = session(0, next, 1)?;
        for c in s.tracks[0]
            .lane
            .slots
            .as_mut()
            .unwrap()
            .iter_mut()
            .flatten()
        {
            c.set_cue(|c| c.next = Some(next));
        }
        s.set_launch_quantum(Quantum::Off);
        let play = |seed| -> Result<Vec<usize>> {
            let mut rig = Rig::new(&s, 0, false)?;
            rig.graph.seed(seed);
            rig.send(Command::Press(0, 0));
            rig.run(6_000 * 100)?;
            let steps = rig.steps();
            for (k, e) in steps.iter().enumerate() {
                assert_eq!(e.2, 6_000 * k as u64);
            }
            Ok(steps.iter().map(|e| e.0.unwrap()).collect())
        };
        let picks = play(1)?;
        assert_eq!(picks, play(1)?);
        assert_ne!(picks, play(2)?);
        assert!((0..4).all(|j| picks.contains(&j)) && !picks.contains(&5));
        let repeats = picks.windows(2).any(|w| w[0] == w[1]);
        assert_eq!(repeats, next == After::Random);
    }
    Ok(())
}

#[test]
fn a_chain_of_next_actions_stays_on_the_grid() -> Result<()> {
    // One bar at 127 BPM is 90708.66 frames. Rounded lengths would drift by a
    // third of a frame with every link.
    let bar = 90_709;
    let slot = || {
        Some(with(clip(0, bar), |c| {
            c.next = Some(After::RoundRobin);
            c.looped = false;
        }))
    };
    let mut s = session(127, 91_000, bar, vec![slot(), slot()])?;
    s.set_launch_quantum(Quantum::Bar);
    s.tracks[0].lane.mute = true;
    let mut rig = Rig::new(&s, 0, false)?;
    rig.send(Command::Press(0, 0));
    rig.run(bar * 400)?;
    let steps = rig.steps();
    assert!(steps.len() >= 399);
    for (k, e) in steps.iter().enumerate() {
        let exact = (k + 1) as f64 * 240. * 48_000. / 127.;
        assert!((e.2 as f64 - exact).abs() <= 0.5, "link {k}: {}", e.2);
        assert_eq!(e.0, Some(k % 2));
    }
    Ok(())
}

#[test]
fn the_transport_runs_on_for_hours_while_clips_play_and_ends_when_they_return() -> Result<()> {
    // Loops of one and of four bars at a tempo without whole frames.
    let (bar, four) = (90_709, 362_835);
    let mut s = session(127, 200_000, four, vec![Some(clip(0, bar))])?;
    let mut other = s.tracks[0].clone();
    other.lane.slots = Some(vec![Some(clip(200_000, four))]);
    // The arrangement track follows its clips and is silent after them.
    let mut plain = track(50_000, |_| 0.25)?;
    plain.lane.clips[0].start = 100_000;
    plain.lane.slots = Some(vec![None]);
    s.tracks.extend([other, plain]);
    s.set_launch_quantum(Quantum::Bar);
    let mut rig = Rig::new(&s, 0, false)?;
    rig.send(Command::Launch(None, Some(0)));
    // Classic runs these tests without optimization.
    let hour = 48_000 * if cfg!(debug_assertions) { 300 } else { 3_600 };
    let mut out = [[0.; 2]; BLOCK];
    let exact = 240. * 48_000. / 127.;
    let mut at = 0u64;
    while at < hour {
        assert_eq!(rig.graph.block(&mut out)?, BLOCK);
        for (i, f) in out.iter().enumerate() {
            let n = at + i as u64;
            if n < bar + BLEND {
                continue;
            }
            // Both loops stay within a frame of the exact bars for the whole
            // hour, so they never drift apart.
            let k = (n as f64 / exact).floor();
            let into = n as f64 - k * exact;
            if into < BLEND as f64 && k < 2. || into < 2. || exact - into < 2. {
                continue;
            }
            let short = n - (k * exact).round() as u64;
            let k = ((n as f64 / exact - 1.) / 4.).floor() * 4. + 1.;
            let long = n - (k * exact).round() as u64;
            let song = if (100_000..150_000).contains(&n) {
                0.25
            } else {
                0.
            };
            let off = f[0] - (mark(short) + mark(long) + song);
            // Marks repeat every 60000 frames.
            let off = ((off * 131_072.) as i64 + 2).rem_euclid(60_000);
            assert!(off <= 4, "frame {n}: {off}");
        }
        at += BLOCK as u64;
    }
    assert_eq!(rig.graph.cursor.position() as u64, at);
    // Two more hours without rendering keep the same clock.
    for t in &mut s.tracks {
        t.lane.mute = true;
    }
    let mut silent = Rig::new(&s, 0, false)?;
    silent.send(Command::Launch(None, Some(0)));
    while silent.start < 2 * hour {
        silent.start += silent.graph.block(&mut out)? as u64;
    }
    let start = silent.start;
    silent.send(Command::Return(Some(0)));
    assert!(silent.run(start + 2 * bar)?, "another clip still plays");
    silent.send(Command::Return(None));
    let last = silent.events().last().unwrap().frame;
    assert!(!silent.run(u64::MAX)?);
    // It ends exactly where the last track went back.
    assert_eq!(start + silent.heard.len() as u64, last);
    let end = 240. * 48_000. / 127.;
    assert!((last as f64 / end).round() * end - last as f64 <= 0.5);
    Ok(())
}

#[test]
fn stopped_tracks_keep_the_transport_and_queued_launches_hold_it_open() -> Result<()> {
    let mut s = session(120, 30_000, 6_000, vec![Some(clip(0, 6_000))])?;
    s.set_launch_quantum(Quantum::Bar);
    let mut rig = Rig::new(&s, 0, false)?;
    // The launch point lies beyond the end.
    rig.send(Command::Press(0, 0));
    assert!(rig.run(100_000)?);
    assert_eq!(rig.at(96_000 + 500), mark(500));
    rig.send(Command::Halt(None));
    assert!(rig.run(400_000)?);
    assert_eq!(rig.at(192_000 + 500), 0.);
    // Stop leaves tracks alone that follow the arrangement.
    let mut rig = Rig::new(&s, 0, false)?;
    rig.send(Command::Halt(None));
    rig.send(Command::Return(None));
    assert!(rig.steps().is_empty() && !rig.run(100_000)?);
    assert_eq!(rig.heard.len(), 30_000);
    Ok(())
}

#[test]
fn clips_opened_with_the_transport_play_from_its_first_frame() -> Result<()> {
    let mut s = session(120, 200_000, 24_000, vec![Some(clip(0, 24_000))])?;
    s.tracks.push(s.tracks[0].clone());
    s.set_launch_quantum(Quantum::Bars4);
    let mut rig = Rig::new(&s, 7_001, false)?;
    let tx = rig.tx.clone();
    rig.graph.open_with(Some((Some(0), 0)), &tx);
    rig.run(20_000)?;
    // At full level from the start: there is nothing to fade from.
    for n in 7_001..20_000 {
        assert_eq!(rig.at(n), mark(n - 7_001));
    }
    let events = rig.events();
    assert_eq!((events.len(), events[0].hard), (1, true));
    s.capture(&events, 20_000)?;
    let left: Vec<f32> = render(&s)?.into_iter().step_by(2).collect();
    assert!(left[7_001..20_000] == rig.heard[..12_999]);
    Ok(())
}

#[test]
fn a_looping_arrangement_repeats_below_clips_that_run_on() -> Result<()> {
    // The loop is a beat and a half, the clip half a beat.
    let mut s = session(120, 36_000, 12_000, vec![Some(clip(0, 12_000))])?;
    let mut song = track(36_000, |n| if n < 200 { 0.5 } else { 0. })?;
    song.lane.slots = Some(vec![None]);
    s.tracks.push(song);
    s.set_launch_quantum(Quantum::Quarter);
    let mut rig = Rig::new(&s, 0, true)?;
    rig.send(Command::Press(0, 0));
    assert!(rig.run(200_000)?);
    let beat = |n: u64| if n % 36_000 < 200 { 0.5 } else { 0. };
    for n in 24_000 + BLEND..200_000 {
        assert_eq!(rig.at(n), beat(n) + mark((n - 24_000) % 12_000), "{n}");
    }
    // Launch points follow the bars of the loop. The loop point is one too.
    let now = rig.heard.len() as u64;
    assert_eq!(now % 36_000, 20_192);
    rig.send(Command::Press(0, 0));
    assert_eq!(rig.steps().last().unwrap().2, 180_000 + 24_000);
    rig.run(180_000 + 30_000)?;
    rig.send(Command::Press(0, 0));
    assert_eq!(rig.steps().last().unwrap().2, 216_000);
    Ok(())
}

/// A sustained low tone, so that any step at a switch stands out.
fn tones() -> Result<Session> {
    let wave = |n: u64| (n as f32 * 0.013).sin() * 0.5 + (n as f32 * 0.0077).cos() * 0.3;
    let mut t = track(96_000 * 3, wave)?;
    t.lane.clips[0].len = 96_000;
    let cut = |at, len| Some(clip(at, len));
    t.lane.slots = Some(vec![
        cut(96_000 + 111, 35_001),
        cut(150_000 + 77, 41_003),
        cut(222_222, 9_001),
    ]);
    Ok(Session {
        master: 1.,
        tracks: vec![t],
        ..Session::default()
    })
}
fn steepest(x: &[f32]) -> f32 {
    x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0., f32::max)
}

#[test]
fn switches_and_stops_make_no_step_above_the_bound() -> Result<()> {
    let mut s = tones()?;
    s.set_launch_quantum(Quantum::Off);
    // The steepest the tones get by themselves, plus what an equal-power ramp
    // adds per frame at their full level on both sides.
    let own = 0.5 * 0.013 + 0.3 * 0.0077;
    let bound = 2. * (own + 0.8 * std::f32::consts::FRAC_PI_2 / BLEND as f32);
    assert!(bound < 0.04);
    let mut rig = Rig::new(&s, 0, false)?;
    let mut at = 5_000;
    // Cut in mid-cycle: into every clip, off, on again and back.
    let plan = [Some(0), Some(1), None, Some(2), Some(0), Some(0), Some(2)];
    for (i, slot) in plan.into_iter().cycle().take(34).enumerate() {
        rig.run(at)?;
        match slot {
            Some(j) => rig.send(Command::Press(0, j)),
            None if i % 2 == 0 => rig.send(Command::Halt(None)),
            None => rig.send(Command::Return(None)),
        }
        // Never at a loop point, where the clip itself has a seam.
        at = rig.heard.len() as u64 + 1_000 + 337 * (i as u64 % 9);
    }
    rig.run(at)?;
    let steep = steepest(&rig.heard);
    assert!(steep <= bound, "a step of {steep}, bound {bound}");
    let switches = rig.events();
    assert!(switches.len() >= 30);
    // The bound means something: a hard cut is far above it.
    let hard = switches[1..].iter().map(|e| {
        let i = e.frame as usize;
        (rig.heard[i + BLEND as usize] - rig.heard[i - 1]).abs()
    });
    assert!(hard.fold(0., f32::max) > 10. * bound);
    Ok(())
}

#[test]
fn a_performance_past_the_end_prints_exactly_as_heard() -> Result<()> {
    let mut s = tones()?;
    let mut keys = session::pattern(120, vec![(0, 60, 110), (5, 64, 90), (11, 67, 95)])?;
    keys.lane.follow = 0;
    keys.split(0, 41_003);
    s.tracks.push(keys);
    let bent = with(clip(96_500, 24_000), |c| {
        c.entry = 5_000;
        c.loop_start = 7_000;
        c.loop_len = 6_000;
        c.legato = true;
    });
    s.tracks[0].lane.slots.as_mut().unwrap().push(Some(bent));
    s.tracks[0]
        .lane
        .slots
        .as_mut()
        .unwrap()
        .push(Some(with(clip(100_000, 13_001), |c| {
            c.looped = false;
            c.next = Some(After::Previous);
            c.plays = 2;
        })));
    let scenario = |s: &Session, cycle: bool| -> Result<(Vec<f32>, Vec<Launch>)> {
        let mut rig = Rig::new(s, 0, cycle)?;
        for (at, c) in [
            (3_000, Command::Launch(None, Some(0))),
            (40_000, Command::Press(0, 3)),
            (90_000, Command::Press(0, 4)),
            (200_000, Command::Press(1, 1)),
            (250_000, Command::Halt(Some(0))),
            (300_000, Command::Press(0, 1)),
            (420_000, Command::Return(Some(1))),
        ] {
            rig.run(at)?;
            rig.send(c);
        }
        rig.run(500_000)?;
        rig.heard.truncate(500_000);
        Ok((rig.heard.clone(), rig.events()))
    };
    for cycle in [false, true] {
        for q in [Quantum::Off, Quantum::Sixteenth, Quantum::Half] {
            let mut s = s.clone();
            s.set_launch_quantum(q);
            let old = s.clone();
            let (heard, events) = scenario(&s, cycle)?;
            assert!(events.len() >= 8, "{events:#?}");
            assert_eq!(s.end(), 96_000);
            s.capture_laps(&events, 500_000, cycle)?;
            let mix = render(&s)?;
            let left: Vec<f32> = mix.iter().step_by(2).copied().collect();
            // Up to rounding in the order of addition where three clips meet.
            for (n, x) in heard.iter().enumerate() {
                let y = left.get(n).copied().unwrap_or(0.);
                assert!((x - y).abs() < 1e-6, "{cycle} {q:?} frame {n}: {x} {y}");
            }
            // The slots stay, and the project opens again with the same sound.
            assert_eq!(s.tracks[0].lane.slots, old.tracks[0].lane.slots);
            let dir = tempdir()?;
            let path = dir.path().join("printed.tcs");
            s.save(&path, false)?;
            let open = Session::open(&path)?;
            assert_eq!(open.tracks[0].lane, s.tracks[0].lane);
            assert!(render(&open)? == mix);
        }
    }
    // The limit of the timeline is the limit of a capture.
    let long = session::MAX_FRAMES + 1;
    assert!(s.clone().capture(&[], long).is_err());
    Ok(())
}

#[test]
fn a_captured_loop_keeps_its_tempo_map() -> Result<()> {
    let mut s = session(120, 96_000 + 24_000, 12_000, vec![Some(clip(0, 12_000))])?;
    let event = |frame| Launch {
        frame,
        slot: Some(0),
        bpm: 120.into(),
        ..Launch::default()
    };
    // Five beats in 4/4 do not line up with bars, so sections restart them.
    s.capture_laps(&[event(24_000)], 300_000, true)?;
    let frames: Vec<_> = s.markers.iter().map(|m| (m.frame, m.bpm)).collect();
    assert_eq!(frames, [(120_000, 120.into()), (240_000, 120.into())]);
    assert_eq!(s.section(130_000).bar, 3);
    assert_eq!(s.end(), 300_000);
    // Whole bars need none.
    let mut s = session(120, 96_000, 12_000, vec![Some(clip(0, 12_000))])?;
    s.capture_laps(&[event(24_000)], 300_000, true)?;
    assert!(s.markers.is_empty());
    Ok(())
}

#[test]
fn slots_change_under_a_playing_clip_without_a_step() -> Result<()> {
    let mut s = tones()?;
    s.set_launch_quantum(Quantum::Off);
    let (mut p, mut out) = (Rig::new(&s, 0, false)?, Rig::new(&s, 0, false)?);
    // The track after a recording, which leaves everything else in place.
    let grown = |s: &Session| -> Result<Command> {
        let old = &s.tracks[0];
        let new = old.append_take(&old.media.path, 0, 5_000)?;
        let bank = performance::Bank::new(0, Some(old), &new, s)?;
        Ok(Command::Bank(Box::new(bank)))
    };
    let same = |s: &Session| -> Result<Command> {
        let t = &s.tracks[0];
        let bank = performance::Bank::new(0, Some(t), t, s)?;
        Ok(Command::Bank(Box::new(bank)))
    };
    for rig in [&mut p, &mut out] {
        rig.send(Command::Press(0, 0));
        rig.run(20_000)?;
    }
    // The same sound in a longer file cannot be heard at all.
    p.send(grown(&s)?);
    for rig in [&mut p, &mut out] {
        rig.run(30_000)?;
    }
    assert!(p.heard == out.heard);
    // A new name or launch setting does not touch the sound either.
    s.edit_slot(0, 0, |c| c.set_cue(|c| c.name = "Verse".into()))?;
    p.send(same(&s)?);
    // A shorter loop goes on from the same place.
    p.run(31_000)?;
    out.run(31_000)?;
    assert!(p.heard == out.heard);
    s.edit_slot(0, 0, |c| c.len = 20_000)?;
    p.send(same(&s)?);
    p.run(60_000)?;
    let last = p.events().last().unwrap().clone();
    let changed = last.frame;
    assert_eq!(last.from, changed % 35_001 % 20_000);
    // An emptied slot stops, and what was queued from it is forgotten.
    p.send(Command::Press(0, 1));
    s.put_slot(0, 0, None)?;
    s.put_slot(0, 1, None)?;
    p.send(same(&s)?);
    p.run(90_000)?;
    assert!(p.events().iter().all(|e| e.slot.is_none()));
    assert_eq!(*p.heard.last().unwrap(), 0.);
    let seams = |from: u64, to: u64| steepest(&p.heard[from as usize..to as usize]);
    assert!(seams(changed - 100, changed + 300) < 0.04);
    assert!(seams(60_000, 90_000) < 0.04);
    Ok(())
}

#[test]
fn next_actions_changed_while_playing_come_with_the_end_of_a_round() -> Result<()> {
    let mut s = session(120, 900_000, 24_000, vec![Some(clip(0, 24_000)); 2])?;
    s.set_launch_quantum(Quantum::Quarter);
    let mut rig = Rig::new(&s, 0, false)?;
    let edit = |s: &mut Session, change: &dyn Fn(&mut Cue)| -> Result<Command> {
        s.edit_slot(0, 0, |c| c.set_cue(change))?;
        let t = &s.tracks[0];
        let bank = performance::Bank::new(0, Some(t), t, s)?;
        Ok(Command::Bank(Box::new(bank)))
    };
    rig.send(Command::Press(0, 0));
    // In the third round a next action after one play is long overdue.
    rig.run(24_000 + 2 * 24_000 + 5_000)?;
    let late = edit(&mut s, &|c| c.next = Some(After::Next))?;
    rig.send(late);
    rig.run(110_000)?;
    let begin = (Some(0), false, 24_000);
    assert_eq!(rig.steps(), [begin, (Some(1), false, 96_000)]);
    // One that is still ahead keeps counting from the launch, and a change of
    // the loop goes on in the same place.
    rig.send(Command::Press(0, 0));
    let ahead = edit(&mut s, &|c| c.plays = 3)?;
    rig.send(ahead);
    rig.run(250_000)?;
    assert_eq!(
        rig.steps(),
        [(Some(0), false, 120_000), (Some(1), false, 192_000)]
    );
    Ok(())
}

#[test]
fn launched_rendering_takes_nothing_from_the_heap() -> Result<()> {
    let mut s = tones()?;
    s.set_launch_quantum(Quantum::Off);
    let chain = |c: &mut Cue| c.next = Some(After::RoundRobin);
    for c in s.tracks[0]
        .lane
        .slots
        .as_mut()
        .unwrap()
        .iter_mut()
        .flatten()
    {
        c.set_cue(chain);
    }
    let mut rig = Rig::new(&s, 0, false)?;
    rig.send(Command::Press(0, 0));
    rig.run(3_000)?;
    let mut out = [[0.; 2]; BLOCK];
    let taken = device_tests::allocations(|| {
        // Inside one clip, over its loop point and past the end.
        for _ in 0..100 {
            rig.graph.block(&mut out).unwrap();
        }
    });
    assert_eq!(taken, 0);
    Ok(())
}

#[test]
fn a_grid_of_every_size_opens_and_older_projects_keep_their_meaning() -> Result<()> {
    let mut s = session(120, 30_000, 6_000, vec![Some(clip(0, 6_000))])?;
    for _ in s.scene_count()..MAX_SCENES {
        s.insert_scene(s.scene_count())?;
    }
    assert!(s.insert_scene(0).is_err());
    s.put_slot(0, MAX_SCENES - 1, s.tracks[0].lane.slot(0).cloned())?;
    let dir = tempdir()?;
    let path = dir.path().join("wide.tcs");
    s.save(&path, false)?;
    let s = Session::open(&path)?;
    assert_eq!(s.scene_count(), MAX_SCENES);
    let mut rig = Rig::new(&s, 0, false)?;
    rig.send(Command::Press(0, MAX_SCENES - 1));
    assert_eq!(rig.steps(), [(Some(MAX_SCENES - 1), false, 24_000)]);
    // The older setting counts beats in any meter.
    let old = Session {
        quantum: 4,
        meter: 3,
        ..Session::default()
    };
    assert_eq!(old.launch_quantum(), Quantum::Beats4);
    assert_eq!(boundary(&old.sections(), 0, Quantum::Beats4), 96_000);
    assert_eq!(boundary(&old.sections(), 0, Quantum::Bar), 72_000);
    Ok(())
}

mod again;
mod curves;
mod hand;
mod latent;
mod nodes;
mod notes;
mod patches;
mod ranges;
mod sweeps;

/// Along a tempo that changes a clip of the arrangement is bent, and it stands
/// in for a slot until the track has its own. Slots are at the tempo of the
/// notes, so it is launched as long as they are.
#[test]
fn a_clip_that_stands_in_for_a_slot_leaves_the_arrangements_tempo_behind() -> Result<()> {
    use session::{
        tempo::{Meter, Point},
        Sequence, Voice,
    };
    let mut seq = Sequence::new(120, 2);
    for i in 0..8 {
        seq.toggle(i * 480, 48 + i as u8, 240, 90)?;
    }
    let whole = seq.frames();
    let t = session::sequence_track("Keys".into(), seq, Voice::Saw, 0, &[])?;
    let was = t.lane.clips[0].clone();
    let mut s = Session {
        master: 1.,
        tracks: vec![t],
        ..Session::default()
    };
    let point = |beats: u64, bpm: u32, ramp| Point {
        at: beats * session::tempo::QUARTER,
        bpm: bpm.into(),
        ramp,
    };
    let meter = Meter {
        at: 0,
        over: 4,
        under: 4,
    };
    s.retime(&[point(0, 120, true), point(6, 180, false)], &[meter])?;
    let lane = &s.tracks[0].lane;
    assert!(lane.slots.is_none() && lane.clips[0].flow.is_some());
    assert!(lane.clips[0].len < whole);
    let clip = lane.launched(0).context("slot")?.into_owned();
    assert!(clip.flow.is_none());
    assert_eq!((clip.len, clip.offset), (whole, was.offset));

    let mut own = s.clone();
    own.tracks[0].lane.slots = Some(vec![Some(was)]);
    let hear = |s: &Session| -> Result<(Vec<f32>, Vec<Launch>)> {
        let mut rig = Rig::new(s, 0, false)?;
        rig.run(700)?;
        rig.send(Command::Press(0, 0));
        rig.run(5 * whole / 2)?;
        Ok((rig.heard.clone(), rig.events()))
    };
    let ((a, launches), (b, _)) = (hear(&s)?, hear(&own)?);
    assert!(a[whole as usize..].iter().any(|x| x.abs() > 1e-3));
    assert!(a == b, "it is not what a slot of its own plays");
    // What was played is written as it was heard, and the slot stays what it is.
    let heard = |s: &Session| -> Result<Session> {
        let mut s = s.clone();
        s.capture(&launches, 2 * whole)?;
        Ok(s)
    };
    let (x, y) = (heard(&s)?, heard(&own)?);
    assert_eq!(x.tracks[0].lane.clips, y.tracks[0].lane.clips);
    // The same by hand, and when its settings are changed.
    for change in [
        |s: &mut Session| s.arrange_slot(0, 0, 0).map(|_| ()),
        |s: &mut Session| s.edit_slot(0, 0, |c| c.set_cue(|q| q.name = "Riff".into())),
    ] {
        let (mut x, mut y) = (s.clone(), own.clone());
        change(&mut x)?;
        change(&mut y)?;
        let slot = |s: &Session| s.tracks[0].lane.slot(0).cloned().context("slot");
        let (mut c, d) = (slot(&x)?, slot(&y)?);
        assert_eq!((c.flow.is_none(), c.len), (true, whole));
        c.start = d.start;
        assert_eq!(c, d);
        assert_eq!(x.tracks[0].lane.clips, y.tracks[0].lane.clips);
    }
    Ok(())
}

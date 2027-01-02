// SPDX-License-Identifier: GPL-3.0-or-later
//! Recording as it is used, against devices that exist only here. Both have a
//! delay that they tell, and a player who follows what is heard.
use super::*;
use crate::session::{takes::Place, MidiInput, Sequence};
use audio::simulated::{Mouth, Output};

#[path = "events/session_tests.rs"]
mod events;
#[path = "record/heard_tests.rs"]
mod heard;
#[path = "record/joint_session_tests.rs"]
mod joint;
#[path = "access/song_tests.rs"]
mod by_ear;
#[path = "record/mixed_tests.rs"]
mod mixed;

const N: u64 = 512;
const BEAT: u64 = 24_000;

fn track(name: &str, frames: u64, x: impl Fn(u64) -> f32) -> Track {
    let mut t = session::create(name.into(), |w| {
        for n in 0..frames {
            w.write_sample(x(n))?;
            w.write_sample(x(n))?;
        }
        Ok(())
    })
    .unwrap();
    t.lane.volume = 1.;
    t
}
fn keys() -> Track {
    let seq = Sequence::new(120, 1);
    let mut t = session::sequence_track("Keys".into(), seq, Voice::Saw, 0, &[]).unwrap();
    t.lane.clips = vec![Clip::blank()];
    t
}
/// What the player plays when frame `n` of the performance is heard.
fn sung(n: i64) -> f32 {
    ((n * 7).rem_euclid(50_000) + 1) as f32 / 131_072.
}
/// A studio with devices, whose time runs only when it is told to.
struct Rig {
    app: Studio,
    base: Instant,
    /// Blocks since the beginning of time.
    turns: u64,
    /// When the running playback began, in frames, and with which frame of the
    /// performance.
    since: Option<(u64, i64)>,
    /// The same of the last playback. Its sound is still in the air when it
    /// has stopped.
    air: Option<(u64, i64)>,
    outputs: usize,
    mouth: Option<Mouth>,
    late: (u64, u64),
    /// Nobody sings ahead of this frame of the performance.
    rest: i64,
    heard: Vec<f32>,
    _dir: tempfile::TempDir,
}
impl std::ops::Deref for Rig {
    type Target = Studio;
    fn deref(&self) -> &Studio {
        &self.app
    }
}
impl std::ops::DerefMut for Rig {
    fn deref_mut(&mut self) -> &mut Studio {
        &mut self.app
    }
}
impl Rig {
    fn new(tracks: Vec<Track>) -> Result<Self> {
        let s = Session {
            tracks,
            master: 1.,
            ..Session::default()
        };
        let mut app = Studio::from_session(s, "Test".into());
        let dir = tempfile::tempdir()?;
        app.shelf.root = Some(dir.path().into());
        app.live.desk = Some(vec![]);
        app.tape.room = Some((RATE, 4, vec![]));
        app.set_midi_input(MidiInput::start(std::io::empty())?);
        app.looping = false;
        let base = Instant::now();
        app.live.moment = Some(base);
        Ok(Self {
            app,
            base,
            turns: 0,
            since: None,
            air: None,
            outputs: 0,
            mouth: None,
            late: (700, 300),
            rest: i64::MIN,
            heard: vec![],
            _dir: dir,
        })
    }
    fn time(&self, frame: u64) -> Instant {
        self.base + Duration::from_nanos(frame * 1_000_000_000 / RATE as u64)
    }
    fn out(&mut self) -> Option<&mut Output> {
        self.app.play.as_ref()?;
        self.app.live.desk.as_mut()?.last_mut()
    }
    /// One callback of each device, and a refresh of the editor.
    fn turn(&mut self) -> Result<()> {
        let now = self.turns * N;
        let at = self.time(now);
        let late = self.late;
        if let Some(mouth) = self.app.tape.room.as_mut().and_then(|r| r.2.pop()) {
            self.mouth = Some(mouth);
        }
        let outputs = self.app.live.desk.as_ref().map_or(0, Vec::len);
        if self.app.play.is_none() || outputs != self.outputs {
            (self.since, self.outputs) = (None, outputs);
        }
        // What was played during the last block, as far as it has got.
        if let Some(mouth) = &mut self.mouth {
            let (since, rest) = (self.since.or(self.air), self.rest);
            let frame = |t: i64| {
                let song = |(began, first)| t - (began + late.0) as i64 + first;
                since.map(song).filter(|n| *n >= rest).map_or(0., sung)
            };
            let from = now as i64 - (N + late.1) as i64;
            let data: Vec<f32> = (from..from + N as i64)
                .flat_map(|t| {
                    let x = frame(t);
                    [x, -x, x / 2., 0.25]
                })
                .collect();
            mouth.hear(&data, 4, late.1, at);
        }
        // Here time runs faster than any disk.
        let until = Instant::now() + Duration::from_secs(20);
        while self.app.tape_waits() > 0 {
            assert!(Instant::now() < until, "the take writer never caught up");
            std::thread::yield_now();
        }
        let fresh = self.app.play.is_some() && self.since.is_none();
        if fresh {
            let p = self.app.play.as_ref().unwrap();
            self.since = Some((now, p.performed() as i64 - p.counting() as i64));
            self.air = self.since;
        }
        if let Some(out) = self.out() {
            out.delay(late.0 as u32);
            let heard = out.play(N as usize, at);
            self.heard.extend(heard);
        }
        self.turns += 1;
        self.app.live.moment = Some(at);
        self.app.tick()
    }
    /// Go on until so much of the performance has been played.
    fn until(&mut self, frame: u64) -> Result<()> {
        for _ in 0..10_000 {
            let Some(p) = &self.app.play else { break };
            if p.performed() >= frame && p.counting() == 0 {
                break;
            }
            self.turn()?;
        }
        Ok(())
    }
    /// End the recording and wait for its last frames.
    fn finish(&mut self) -> Result<()> {
        self.app.toggle_record()?;
        for _ in 0..100 {
            if !self.app.recording() {
                return Ok(());
            }
            self.turn()?;
        }
        panic!("the recording never ended");
    }
    fn arm(&mut self, tracks: &[usize]) -> Result<()> {
        self.app.grid_tidy();
        tracks.iter().try_for_each(|i| self.app.arm(*i))
    }
    /// What the clips of a track play between two frames, on the left.
    fn plays(&self, i: usize, from: u64, to: u64) -> Vec<f32> {
        let t = &self.app.now.session.tracks[i];
        let mut out = vec![0f32; (to - from) as usize * 2];
        let mut media = t.media.reader().unwrap();
        for c in t.lane.clips.iter().filter_map(|c| c.slice(from, to)) {
            let part = (c.start - from) as usize * 2..(c.end() - from) as usize * 2;
            let part = &mut out[part];
            let mut scratch = vec![0.; part.len()];
            c.mix(&mut media, c.offset, part, &mut scratch).unwrap();
        }
        out.chunks_exact(2).map(|f| f[0]).collect()
    }
    /// A key, struck when a frame of the performance is heard.
    fn key(&mut self, frame: u64, key: u8, velocity: u8) {
        let at = self.when(frame);
        let message = match velocity {
            0 => LiveMidi::Off { channel: 0, key },
            _ => LiveMidi::On {
                channel: 0,
                key,
                velocity,
            },
        };
        match self.app.live.running {
            true => self.app.live_midi(at, message, 0),
            false => self.app.tape_midi(at, message, 0),
        }
    }
    fn when(&self, frame: u64) -> Instant {
        let (began, first) = self.since.unwrap();
        self.time((began as i64 + frame as i64 - first) as u64 + self.late.0)
    }
    /// Keys by the timeline frame that they are written at.
    fn notes(&self, i: usize) -> Vec<(u64, u8)> {
        let t = &self.app.now.session.tracks[i];
        let seq = t.sequence().unwrap();
        let mut out = vec![];
        for c in t.lane.clips.iter().filter(|c| !c.is_blank()) {
            for n in &seq.notes {
                let at = match &c.flow {
                    Some(f) => f.frame(f.tick_of(n.tick, t.lane.swing)),
                    None => seq.frame(n.tick, t.lane.swing),
                };
                if (c.offset..c.offset + c.len).contains(&at) {
                    out.push((c.start + at - c.offset, n.key));
                }
            }
        }
        out.sort_unstable();
        out
    }
}
fn takes(a: &Studio, i: usize, j: usize) -> usize {
    a.now
        .session
        .takes(i, Place::Clip(j))
        .map_or(0, |t| t.takes.len())
}

#[test]
fn armed_tracks_record_their_own_inputs_where_they_were_played() -> Result<()> {
    let old = |_| 0.4;
    let mut r = Rig::new(vec![
        track("Voice", 192_000, old),
        track("Keys", 192_000, old),
        track("Beat", 192_000, |_| 0.),
    ])?;
    r.now.session.tracks[1].lane.record.input = Input::Pair(1);
    r.now.session.tracks[0].lane.record.input = Input::Mono(0);
    r.arm(&[0, 1])?;
    r.cursor = 48_000;
    r.toggle_record()?;
    assert!(r.recording() && r.undo.is_empty());
    r.until(120_000)?;
    // Another key does not start a second one, and edits wait.
    assert!(r.action(Split).is_err());
    let end = r.play.as_ref().unwrap().performed();
    r.finish()?;
    assert!(r.play.is_none());
    // What was on these tracks was silent meanwhile.
    assert!(r.heard[2_000..70_000].iter().all(|x| *x == 0.));
    let tracks = &r.now.session.tracks;
    assert_eq!((tracks.len(), tracks[0].lane.clips.len()), (3, 1));
    assert_eq!(
        (takes(&r, 0, 0), takes(&r, 1, 0), takes(&r, 2, 0)),
        (2, 2, 0)
    );
    let x = r.plays(0, 0, 192_000);
    let y = r.plays(1, 0, 192_000);
    // Away from the joins, to the sample.
    for at in 48_300..end - 300 {
        let i = at as usize;
        assert_eq!((x[i], y[i]), (sung(at as i64), -sung(at as i64)), "at {at}");
    }
    assert_eq!((x[47_000], x[end as usize + 300]), (0.4, 0.4));
    assert_eq!(r.undo.len(), 1);
    // The original is in the folder. A note says so for as long as no file of
    // the project has the takes, and nothing is left to recover once it does.
    let files = |r: &Rig, end: &str| -> usize {
        let all = std::fs::read_dir(r._dir.path().join("Takes")).unwrap();
        let all = all.flatten().map(|f| f.file_name());
        all.filter(|f| f.to_string_lossy().ends_with(end)).count()
    };
    assert_eq!((files(&r, ".wav"), files(&r, ".journal")), (2, 1));
    let path = r._dir.path().join("Song.tcs");
    r.save_named(path.to_str().unwrap())?;
    let until = Instant::now() + Duration::from_secs(60);
    while r.dirty() {
        assert!(Instant::now() < until, "{}", r.status);
        r.app.tick()?;
    }
    r.app.tick()?;
    assert_eq!((files(&r, ".wav"), files(&r, ".journal")), (2, 0));
    r.action(Undo)?;
    assert!(r.plays(0, 0, 192_000).iter().all(|x| *x == 0.4));
    // Moved by hand, a take lies that much earlier.
    r.recorder_set(|s| s.offset = 100);
    r.cursor = 48_000;
    r.toggle_record()?;
    r.until(100_000)?;
    r.finish()?;
    assert_eq!(r.plays(0, 60_000, 60_001), [sung(60_100)]);
    Ok(())
}

/// A window that closes, is lost or changes its panels is no reason to stop.
#[test]
fn windows_come_and_go_while_a_take_is_recorded() -> Result<()> {
    let mut r = Rig::new(vec![track("Voice", 192_000, |_| 0.4)])?;
    r.now.session.tracks[0].lane.record.input = Input::Mono(0);
    r.window_open(3)?;
    let ids = r.window_ids();
    r.window_enter(ids[0]);
    r.arm(&[0])?;
    r.toggle_record()?;
    r.until(30_000)?;
    r.window_close(ids[2])?;
    r.until(60_000)?;
    r.window_enter(ids[1]);
    r.window_lost(ids[1]);
    assert!(r.recording() && r.window_ids().len() == 1);
    r.until(90_000)?;
    r.window_open(2)?;
    r.windows_use("triple")?;
    r.until(120_000)?;
    assert!(r.recording());
    let end = r.play.as_ref().unwrap().performed();
    r.finish()?;
    let x = r.plays(0, 0, 192_000);
    for at in 300..end - 300 {
        assert_eq!(x[at as usize], sung(at as i64), "at {at}");
    }
    assert_eq!(r.undo.len(), 1);
    Ok(())
}

#[test]
fn nobody_armed_makes_a_new_track_and_the_song_goes_on_past_its_end() -> Result<()> {
    let mut r = Rig::new(vec![])?;
    r.toggle_record()?;
    r.until(150_000)?;
    assert_eq!(r.cursor, r.play.as_ref().unwrap().position());
    r.finish()?;
    // The meter of the input rests once nothing listens to it any more.
    r.app.tick()?;
    assert_eq!((r.tape.line.is_none(), r.panel.peak), (true, 0.));
    let t = &r.now.session.tracks[0];
    assert_eq!(
        (r.now.session.tracks.len(), &t.lane.name[..]),
        (1, "Recorded take")
    );
    let c = &t.lane.clips[0];
    assert!((150_000..160_000).contains(&c.len) && c.start == 0);
    let x = r.plays(0, 0, 150_000);
    assert!(x.iter().enumerate().all(|(i, x)| *x == sung(i as i64)));
    // The whole song repeats by default. A recording goes on over its end.
    r.looping = true;
    r.cursor = 100_000;
    r.arm(&[0])?;
    r.toggle_record()?;
    r.until(200_000)?;
    r.finish()?;
    assert_eq!((r.now.session.tracks.len(), takes(&r, 0, 0)), (1, 2));
    assert!(r.now.session.end() > 199_000);
    assert_eq!(r.plays(0, 180_000, 180_001), [sung(180_000)]);
    // Several inputs at once make as many tracks.
    r.arm(&[0])?;
    r.panel.io.channels = 3;
    r.cursor = 0;
    r.toggle_record()?;
    r.until(20_000)?;
    r.finish()?;
    let names: Vec<_> = r
        .now
        .session
        .tracks
        .iter()
        .map(|t| &t.lane.name[..])
        .collect();
    assert_eq!(names, ["Recorded take", "Input 1", "Input 2", "Input 3"]);
    assert_eq!(r.plays(3, 9_000, 9_001), [sung(9_000) / 2.]);
    Ok(())
}

#[test]
fn punch_points_pre_roll_and_count_in_are_exact() -> Result<()> {
    let mut r = Rig::new(vec![track("Voice", 480_000, |_| 0.3)])?;
    r.arm(&[0])?;
    (r.panel.punch_in, r.panel.punch_out) = (Some(192_010), Some(240_003));
    r.recorder_set(|s| (s.pre_roll, s.count_in) = (1, 1));
    r.cursor = 10_000;
    r.toggle_record()?;
    let p = r.play.as_ref().unwrap();
    assert_eq!((p.position(), p.counting()), (96_010, 96_000));
    r.until(300_000)?;
    // One bar is counted. Then the song plays around the punch.
    let count = &r.heard[..96_000];
    let loud = |at: usize| count[at..at + 500].iter().fold(0f32, |m, x| m.max(x.abs()));
    assert!((0..4).all(|k| loud(k * 24_000) > 0.1 && loud(k * 24_000 + 12_000) == 0.));
    let song = |at: usize| r.heard[96_000 + at - 96_010];
    assert_eq!((song(150_000), song(192_200), song(239_800)), (0.3, 0., 0.));
    assert_eq!(song(240_300), 0.3);
    r.finish()?;
    let t = r.now.session.takes(0, Place::Clip(0))?;
    assert_eq!((t.takes[1].start, t.takes[1].len), (192_010, 47_993));
    r.now.session.edit_takes(0, Place::Clip(0), |t| {
        t.fade = 0;
        Ok(vec![])
    })?;
    let x = r.plays(0, 0, 480_000);
    for (i, x) in x.iter().enumerate() {
        let want = if (192_010..240_003).contains(&i) {
            sung(i as i64)
        } else {
            0.3
        };
        assert_eq!(*x, want, "at {i}");
    }
    // From inside the punch, the pre-roll is not recorded either.
    r.action(Undo)?;
    r.cursor = 200_000;
    r.toggle_record()?;
    r.until(250_000)?;
    r.finish()?;
    let t = r.now.session.takes(0, Place::Clip(0))?;
    assert_eq!((t.takes[1].start, t.takes[1].len), (200_000, 40_003));
    // Out before In, or already behind it, is refused.
    r.cursor = 300_000;
    assert!(r.toggle_record().is_err());
    Ok(())
}

#[test]
fn every_round_of_a_loop_is_a_take_of_one_clip() -> Result<()> {
    let mut r = Rig::new(vec![track("Voice", 480_000, |_| 0.)])?;
    r.now.session.tracks[0].lane.clips = vec![Clip::blank()];
    r.arm(&[0])?;
    r.arrange.cycle = Some((96_000, 144_000));
    r.looping = true;
    r.cursor = 72_000;
    r.toggle_record()?;
    // In from before the loop, three times round, and a little of a fourth.
    r.until(96_000 + 3 * 48_000 + 10_000)?;
    let end = r.play.as_ref().unwrap().performed();
    r.finish()?;
    let clips = &r.now.session.tracks[0].lane.clips;
    assert_eq!(
        (clips.len(), clips[0].start, clips[0].len),
        (1, 96_000, 48_000)
    );
    let t = r.now.session.takes(0, Place::Clip(0))?;
    assert_eq!(t.takes.len(), 4);
    assert_eq!(t.takes[3].len, end - 240_000);
    for (k, take) in t.takes.iter().enumerate() {
        let from = take.from.unwrap();
        let x = r.now.session.tracks[0].media.samples(from, take.len)?;
        for (i, f) in x.chunks_exact(2).enumerate() {
            assert_eq!(
                f[0],
                sung((96_000 + k * 48_000 + i) as i64),
                "take {k} at {i}"
            );
        }
    }
    // The last whole one plays, up to where the short one lies over it.
    assert_eq!(
        t.regions().map(|r| r.2).collect::<Vec<_>>(),
        [Some(3), Some(2)]
    );
    Ok(())
}

#[test]
fn recording_joins_running_playback_and_leaves_it_running() -> Result<()> {
    let mut r = Rig::new(vec![track("Voice", 480_000, |_| 0.3)])?;
    r.arm(&[0])?;
    r.action(Play)?;
    r.until(60_000)?;
    r.toggle_record()?;
    r.until(150_000)?;
    r.toggle_record()?;
    while r.recording() {
        r.turn()?;
    }
    assert!(r.play.is_some());
    let t = r.now.session.takes(0, Place::Clip(0))?;
    let take = &t.takes[1];
    assert!((59_000..64_000).contains(&take.start), "{}", take.start);
    let x = r.plays(0, 0, 480_000);
    for at in take.start + 300..take.start + take.len - 300 {
        assert_eq!(x[at as usize], sung(at as i64), "at {at}");
    }
    // Playback goes on with the take in it.
    r.until(200_000)?;
    assert!(r.play.is_some());
    r.action(Play)?;
    assert!(r.play.is_none());
    Ok(())
}

#[test]
fn the_mix_can_be_recorded_in_place_of_an_input() -> Result<()> {
    let mut r = Rig::new(vec![
        track("Lead", 240_000, |n| (n % 1_000) as f32 / 2_000.),
        track("Print", 240_000, |_| 0.),
        track("All", 240_000, |_| 0.),
    ])?;
    r.now.session.master = 0.5;
    let id = r.now.session.track_id(0)?;
    r.now.session.tracks[1].lane.record.input = Input::Track(id);
    r.now.session.tracks[2].lane.record.input = Input::Master;
    r.arm(&[1, 2])?;
    r.cursor = 24_000;
    r.toggle_record()?;
    // No device is opened for this.
    assert!(r.tape.line.is_none());
    r.until(100_000)?;
    r.finish()?;
    let (x, y) = (r.plays(1, 0, 90_000), r.plays(2, 0, 90_000));
    for at in 25_000..90_000 {
        let want = (at % 1_000) as f32 / 2_000.;
        assert_eq!((x[at], y[at]), (want, want / 2.), "at {at}");
    }
    // The track is gone, so there is nothing to record.
    r.now.session.tracks.remove(0);
    r.grid_tidy();
    r.arm(&[0])?;
    assert!(r.toggle_record().is_err() && !r.recording());
    Ok(())
}

#[test]
fn notes_join_what_is_there_or_take_its_place() -> Result<()> {
    let mut r = Rig::new(vec![keys()])?;
    r.arm(&[0])?;
    let play = |r: &mut Rig, notes: &[(u64, u8)]| -> Result<()> {
        r.cursor = 0;
        r.toggle_record()?;
        for &(at, key) in notes {
            r.until(at + 2_048)?;
            r.key(at, key, 90);
            r.key(at + 6_000, key, 0);
        }
        r.until(94_000)?;
        r.finish()
    };
    play(&mut r, &[(0, 60), (BEAT, 62)])?;
    assert_eq!(r.notes(0), [(0, 60), (BEAT, 62)]);
    let c = &r.now.session.tracks[0].lane.clips;
    assert_eq!((c.len(), c[0].start, c[0].len), (1, 0, 96_000));
    // Overdubbed, both are there, and the earlier take is as it was.
    play(&mut r, &[(2 * BEAT, 64)])?;
    assert_eq!(r.notes(0), [(0, 60), (BEAT, 62), (2 * BEAT, 64)]);
    assert_eq!(takes(&r, 0, 0), 2);
    r.recorder_set(|s| s.replace = true);
    play(&mut r, &[(3 * BEAT, 65)])?;
    assert_eq!(r.notes(0), [(3 * BEAT, 65)]);
    assert_eq!(takes(&r, 0, 0), 3);
    // Played late, moved to the grid, and as it was played after one undo.
    r.recorder_set(|s| s.grid = 4);
    play(&mut r, &[(BEAT + 1_000, 70)])?;
    assert_eq!(r.notes(0), [(BEAT, 70)]);
    r.action(Undo)?;
    let was = r.notes(0);
    assert!(was[0].0.abs_diff(BEAT + 1_000) <= 50, "{was:?}");
    r.action(Undo)?;
    assert_eq!(r.notes(0), [(3 * BEAT, 65)]);
    Ok(())
}

#[test]
fn loops_of_notes_are_takes_or_one_and_are_heard_from_the_next_round() -> Result<()> {
    for merge in [false, true] {
        let mut r = Rig::new(vec![keys(), track("Long", 480_000, |_| 0.)])?;
        r.arm(&[0])?;
        r.recorder_set(|s| s.merge = merge);
        r.arrange.cycle = Some((0, 96_000));
        r.looping = true;
        r.toggle_record()?;
        for (round, key) in [(0, 60), (1, 62), (2, 64)] {
            let at = round * 96_000 + round * BEAT;
            r.until(at + 2_048)?;
            r.key(at, key, 100);
            r.key(at + 9_000, key, 0);
        }
        r.until(3 * 96_000 + 50_000)?;
        let second = &r.heard[2 * 96_000 - 90_000..2 * 96_000 - 80_000];
        assert_eq!(second.iter().any(|x| x.abs() > 0.02), merge);
        r.finish()?;
        let t = r.now.session.takes(0, Place::Clip(0))?;
        if merge {
            assert_eq!(t.takes.len(), 1);
            assert_eq!(r.notes(0), [(0, 60), (BEAT, 62), (2 * BEAT, 64)]);
        } else {
            assert_eq!(t.takes.len(), 3);
            assert_eq!(r.notes(0), [(2 * BEAT, 64)]);
        }
    }
    Ok(())
}

/// The letters and the drawn keys of this program are recorded like the keys
/// of any keyboard, without one: with a count-in, in rounds of a loop, with how
/// fast a key comes up, and also when nobody had armed anything.
#[test]
fn letters_and_drawn_keys_are_recorded_onto_armed_tracks() -> Result<()> {
    use crate::studio::{piano::Part as Panel, shell_tests as shell};
    use sdl2::keyboard::Scancode as S;
    let mut r = Rig::new(vec![keys(), track("Long", 480_000, |_| 0.)])?;
    r.arm(&[0])?;
    r.recorder_set(|s| s.count_in = 1);
    r.arrange.cycle = Some((0, 96_000));
    r.looping = true;
    r.now.track = 0;
    r.piano_toggle()?;
    let letter = |r: &mut Rig, at: u64, code: S| -> Result<()> {
        r.until(at + 2_048)?;
        r.app.playing.clock = Some(r.when(at));
        assert!(r.app.piano_key(Some(code), true, false, false));
        r.app.playing.clock = Some(r.when(at + 9_000));
        r.app.piano_key(Some(code), false, false, false);
        Ok(())
    };
    r.toggle_record()?;
    assert!(r.play.as_ref().unwrap().counting() > 0);
    for (round, code) in [(0, S::A), (1, S::D), (2, S::G)] {
        letter(&mut r, round * 96_000 + round * BEAT, code)?;
    }
    r.until(3 * 96_000 + 50_000)?;
    r.finish()?;
    let t = r.now.session.takes(0, Place::Clip(0))?;
    assert_eq!(t.takes.len(), 3);
    assert_eq!(r.notes(0), [(2 * BEAT, 67)]);
    // By pointer, on the panel. Nobody is armed: the selected track is meant.
    r.arm(&[0])?;
    r.recorder_set(|s| s.count_in = 0);
    r.arrange.cycle = None;
    r.looping = false;
    r.cursor = 0;
    r.piano_toggle()?;
    r.piano_panel()?;
    shell::see(&mut r.app);
    r.perform(commands::index("keys.record"))?;
    assert!(r.recording(), "{}", r.status);
    r.until(20_000)?;
    let h = shell::find(&r.app, Action::Piano(Panel::Keys));
    let (x, w, tall) = r.piano_shape(h.x, h.y, h.w, h.h).place(60);
    r.app.playing.clock = Some(r.when(12_000));
    r.press(x + w / 2., h.y + tall * 0.9)?;
    r.motion(x + w / 2., h.y + tall * 0.7);
    r.app.playing.clock = Some(r.when(18_000));
    r.release()?;
    r.until(60_000)?;
    r.perform(commands::index("keys.record"))?;
    while r.recording() {
        r.turn()?;
    }
    let t = r.now.session.takes(0, Place::Clip(0))?;
    let take = t.takes.last().context("no take")?;
    let n = take.notes.iter().find(|n| n.key == 60).context("no note")?;
    assert!(n.velocity > 100 && n.expression.lift.is_some(), "{n:?}");
    // What was played while nothing recorded can be kept, too.
    r.piano_toggle()?;
    let now = r.time(r.turns * N);
    r.app.playing.clock = Some(now);
    r.app.piano_key(Some(S::K), true, false, false);
    r.app.piano_key(Some(S::K), false, false, false);
    r.turn()?;
    r.capture_phrase()?;
    let seq = r.now.session.tracks[0].sequence()?;
    assert!(seq.notes.iter().any(|n| n.key == 72));
    // Without a port and without the letters there is nobody to play.
    r.control.ports = Default::default();
    r.piano_toggle()?;
    r.piano_panel()?;
    r.arm(&[0])?;
    let e = r
        .toggle_record()
        .map_or_else(|e| format!("{e:#}"), |()| r.status.clone());
    assert!(e.contains("letters") || e.contains("MIDI"), "{e}");
    Ok(())
}

/// What a note effect makes of the notes of its track is recorded on another
/// one, as takes like those of a keyboard, on the very frame.
#[test]
fn notes_of_plugins_become_takes_of_an_armed_track() -> Result<()> {
    use crate::audio::plugins::{studio_tests::studio as plugin, tests::setup};
    let _dir = setup();
    let mut played = session::synth(120, vec![(4, 40, 100)], Voice::Sine, 0)?;
    played.lane.name = "Arp".into();
    let mut r = Rig::new(vec![played, keys(), track("Long", 480_000, |_| 0.)])?;
    for name in ["octave", "multi"] {
        let to = Owner::Track(0);
        session::hosted::insert(&mut r.now.session, to, plugin(name), None)?;
    }
    r.now.session.settle_plugins();
    // Behind all the ports, and back to them.
    r.source_step(1, -1)?;
    assert_eq!(
        (r.notes_from(1), r.source_name(1)),
        (Some(0), "Plug-ins of Arp".into())
    );
    r.source_step(1, 1)?;
    assert_eq!(r.notes_from(1), None);
    r.source_step(1, -1)?;
    r.arm(&[1])?;
    r.recorder_set(|s| s.count_in = 1);
    r.arrange.cycle = Some((0, 96_000));
    r.looping = true;
    // It needs no keyboard.
    r.control.ports = Default::default();
    r.toggle_record()?;
    r.until(96_000 + 70_000)?;
    r.finish()?;
    let t = r.now.session.takes(1, Place::Clip(0))?;
    assert_eq!(t.takes.len(), 2, "{}", r.status);
    for take in &t.takes {
        let notes: Vec<_> = take
            .notes
            .iter()
            .map(|n| (n.tick, n.key, n.velocity))
            .collect();
        assert_eq!(notes, [(session::BAR / 4, 52, 100)]);
    }
    // The track keeps what it records from when others move, and in its file.
    let path = r._dir.path().join("a.tcs");
    r.now.session.save(&path, false)?;
    assert!(Session::open(&path)?.tracks[1].lane.record.input.inside());
    Ok(())
}

/// How many threads mix makes no difference to what is heard and kept: with a
/// count-in, a punch, a comp, a monitor and the mix itself as an input.
#[test]
fn recording_is_the_same_on_any_number_of_threads() -> Result<()> {
    let run = |threads: usize| -> Result<(Vec<u32>, Vec<Vec<u32>>)> {
        audio::pool::FORCED.set(threads);
        let mut r = Rig::new(vec![
            track("Voice", 480_000, |n| (n % 777) as f32 / 3_000.),
            track("Print", 480_000, |_| 0.),
            track("Bus", 480_000, |_| 0.),
            track("All", 480_000, |_| 0.),
            keys(),
        ])?;
        let s = &mut r.now.session;
        let bus = s.routing.add("Room")?;
        s.tracks[0].lane.routing.output = audio::routing::Output::Bus(bus);
        let id = s.track_id(0)?;
        s.tracks[1].lane.record.input = Input::Track(id);
        s.tracks[2].lane.record.input = Input::Bus(bus);
        s.tracks[3].lane.record.input = Input::Master;
        s.tracks[0].lane.record.monitor = Monitor::On;
        s.tracks[0].lane.sound.enabled = true;
        let drive = audio::sound::Module::new(audio::sound::Kind::ALL[0]);
        s.tracks[0].lane.sound.insert(None, drive)?;
        // A comp of two takes to play beside it all.
        let pass = |at: u64| Shot {
            start: 30_000,
            len: 90_000,
            take: Take {
                from: Some(at),
                ..Take::default()
            },
            over: false,
        };
        s.lay_passes(0, &[pass(5_000), pass(200_000)])?;
        s.edit_takes(0, Place::Clip(0), |t| {
            t.choose(50_000, 80_000, Some(0))?;
            Ok(vec![])
        })?;
        r.arm(&[1, 2, 3])?;
        r.listen_toggle();
        (r.panel.punch_in, r.panel.punch_out) = (Some(40_010), Some(90_003));
        r.recorder_set(|s| (s.pre_roll, s.count_in) = (1, 1));
        r.cursor = 10_000;
        r.toggle_record()?;
        r.until(120_000)?;
        r.finish()?;
        let bits = |x: &[f32]| x.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
        let kept = (1..4).map(|i| bits(&r.plays(i, 40_010, 90_003))).collect();
        Ok((bits(&r.heard[..200_000]), kept))
    };
    let one = run(1)?;
    assert!(one
        .1
        .iter()
        .all(|t| t.iter().any(|x| f32::from_bits(*x) != 0.)));
    for threads in [2, 4, 8] {
        assert!(run(threads)? == one, "{threads} threads");
    }
    audio::pool::FORCED.set(0);
    Ok(())
}

#[test]
fn bends_pressure_pedal_and_controllers_are_recorded() -> Result<()> {
    let mut r = Rig::new(vec![keys()])?;
    r.now.session.tracks[0].lane.midi.output = Some(session::control::Output::default());
    r.arm(&[0])?;
    r.toggle_record()?;
    r.until(20_000)?;
    let channel = 0;
    let press = |r: &mut Rig, at: u64, m: LiveMidi| {
        let at = r.when(at);
        r.app.tape_midi(at, m, 0);
    };
    let pedal = |value| LiveMidi::Control {
        channel,
        control: 64,
        value,
    };
    press(&mut r, 1_000, pedal(127));
    r.key(2_000, 60, 100);
    r.key(4_000, 60, 0);
    for k in 1..=10u64 {
        let value = (k * 800) as i16;
        press(&mut r, 3_000 + k * 500, LiveMidi::Bend { channel, value });
        let value = k as u8 * 12;
        let key = None;
        let m = LiveMidi::Pressure {
            channel,
            key,
            value,
        };
        press(&mut r, 3_000 + k * 500, m);
        let m = LiveMidi::Control {
            channel,
            control: 1,
            value,
        };
        press(&mut r, 3_000 + k * 500, m);
    }
    press(&mut r, 14_000, pedal(0));
    r.until(90_000)?;
    r.finish()?;
    let t = &r.now.session.tracks[0];
    let n = t.sequence()?.notes[0];
    // The pedal holds the note, and it bends and swells.
    assert!((n.len as i64 - 240).abs() <= 3, "{n:?}");
    let curves = &n.expression.curves;
    assert!(curves.line(session::expression::Lane::Pitch).is_some());
    assert!(curves.line(session::expression::Lane::Pressure).is_some());
    let c = &t.lane.clips[0];
    let wheel = c.curves.iter().find(|c| c.param == Param::Control(1));
    let points = &wheel.context("no curve for the controller")?.points;
    assert_eq!(points.len(), 10);
    assert!(points[0].at.abs_diff(c.offset + 3_500) <= 2);
    assert!((points[9].value - 120. / 127.).abs() < 1e-6);
    assert_eq!(t.lane.midi.output.as_ref().unwrap().controls, [(1, 12)]);
    Ok(())
}

#[test]
fn the_last_phrase_can_be_kept_after_it_was_played() -> Result<()> {
    let mut r = Rig::new(vec![keys(), track("Long", 480_000, |_| 0.)])?;
    assert!(r.capture_phrase().is_err());
    // While nothing plays, a phrase begins with the bar of the playhead.
    let base = r.base;
    let at = |ms: u64| base + Duration::from_millis(ms);
    let play = |r: &mut Rig, ms: u64, key: u8| {
        r.app.tape_midi(
            at(ms),
            LiveMidi::On {
                channel: 0,
                key,
                velocity: 80,
            },
            0,
        );
        r.app
            .tape_midi(at(ms + 200), LiveMidi::Off { channel: 0, key }, 0);
    };
    // Something else, long before.
    play(&mut r, 0, 40);
    play(&mut r, 10_000, 60);
    play(&mut r, 10_500, 62);
    play(&mut r, 11_250, 64);
    r.cursor = 100_000;
    r.capture_phrase()?;
    assert_eq!(r.notes(0), [(96_000, 60), (120_000, 62), (156_000, 64)]);
    assert_eq!((r.undo.len(), r.now.track), (1, 0));
    assert!(r.capture_phrase().is_err(), "it was used");
    // Along with the song, it lies where it was heard, in the same clip.
    r.cursor = 0;
    r.action(Play)?;
    r.until(130_000)?;
    r.key(108_000, 70, 90);
    r.key(110_000, 70, 0);
    r.capture_phrase()?;
    let notes = r.notes(0);
    assert_eq!(notes.len(), 4);
    assert!(
        notes[1].1 == 70 && notes[1].0.abs_diff(108_000) <= 50,
        "{notes:?}"
    );
    assert_eq!(r.now.session.tracks[0].lane.clips.len(), 1);
    Ok(())
}

#[test]
fn inputs_are_heard_when_they_should_be() -> Result<()> {
    let mut r = Rig::new(vec![
        track("Auto", 96_000, |_| 0.1),
        track("On", 96_000, |_| 0.1),
        track("Off", 96_000, |_| 0.1),
        track("Long", 480_000, |_| 0.),
    ])?;
    r.now.session.tracks[1].lane.record.monitor = Monitor::On;
    r.now.session.tracks[2].lane.record.monitor = Monitor::Off;
    r.arm(&[0, 2])?;
    r.turn()?;
    assert!(r.monitored().is_empty(), "monitoring is off at first");
    r.listen_toggle();
    r.turn()?;
    assert_eq!(r.monitored(), [(0, true), (1, true)]);
    // Not over what the track plays, but over empty time and while recording.
    r.action(Play)?;
    r.until(20_000)?;
    assert_eq!(r.monitored(), [(0, false), (1, true)]);
    r.until(110_000)?;
    assert_eq!(r.monitored(), [(0, true), (1, true)]);
    r.action(Play)?;
    r.arm(&[2])?;
    r.cursor = 10_000;
    (r.panel.punch_in, r.panel.punch_out) = (Some(40_000), Some(60_000));
    r.toggle_record()?;
    r.until(30_000)?;
    assert_eq!(r.monitored()[0], (0, false));
    r.until(50_000)?;
    assert_eq!(r.monitored()[0], (0, true));
    r.until(70_000)?;
    assert_eq!(r.monitored()[0], (0, false));
    r.finish()?;
    // Nothing of the monitor is in the take, and the input stays open for it.
    assert_eq!(r.plays(0, 50_000, 50_001), [sung(50_000)]);
    r.arm(&[0])?;
    r.monitor_step(1, -1)?;
    r.monitor_step(1, -1)?;
    r.turn()?;
    assert!(r.monitored().is_empty() && r.tape.line.is_none());
    Ok(())
}

#[test]
fn takes_of_a_program_that_died_come_back_as_they_were_recorded() -> Result<()> {
    let mut r = Rig::new(vec![track("Voice", 96_000, |_| 0.)])?;
    r.now.session.tracks[0].lane.clips = vec![Clip::blank()];
    r.arm(&[0])?;
    r.arrange.cycle = Some((0, 48_000));
    r.looping = true;
    r.toggle_record()?;
    r.until(110_000)?;
    // Two rounds are in the file. The program goes away here. Its number belongs
    // to nobody now.
    let dir = r._dir.path().join("Takes");
    let all = || std::fs::read_dir(&dir).unwrap().flatten().map(|f| f.path());
    audio::tests::wait("the take does not grow", || {
        let mut sound = all().filter(|p| p.extension().is_some_and(|x| x == "wav"));
        sound.any(|p| audio::tests::frames_in(&p) >= 96_000)
    });
    let pid = std::process::id().to_string();
    for f in std::fs::read_dir(&dir)?.flatten() {
        if f.path().extension().is_some_and(|x| x == "journal") {
            let text = std::fs::read_to_string(f.path())?;
            std::fs::write(f.path(), text.replace(&pid, "4294967290"))?;
        }
    }
    let mut next = Rig::new(vec![track("Other", 96_000, |_| 0.2)])?;
    next.shelf.root = Some(r._dir.path().into());
    next.takes_left();
    assert!(next.status.contains("1 take left"), "{}", next.status);
    next.takes_recover()?;
    let t = &next.now.session.tracks[1];
    assert_eq!((&t.lane.name[..], t.lane.clips.len()), ("Voice", 1));
    let s = next.now.session.takes(1, Place::Clip(0))?;
    assert!(s.takes.len() >= 2);
    let x = t.media.samples(s.takes[0].from.unwrap(), 48_000)?;
    assert!(x
        .chunks_exact(2)
        .enumerate()
        .all(|(i, f)| f[0] == sung(i as i64)));
    assert!(next.tape.left.is_empty() && next.takes_recover().is_err());
    next.takes_left();
    assert!(next.tape.left.is_empty());
    Ok(())
}

#[test]
fn takes_go_into_the_slots_of_every_armed_track() -> Result<()> {
    let mut r = Rig::new(vec![
        track("Voice", 480_000, |_| 0.),
        keys(),
        track("Bass", 480_000, |_| 0.),
    ])?;
    for t in &mut r.now.session.tracks {
        t.lane.slots = Some(vec![None; 8]);
    }
    r.now
        .session
        .set_launch_quantum(session::launcher::Quantum::Bar);
    r.now.session.launcher.take_bars = 1;
    r.now.session.tracks[2].lane.record.input = Input::Mono(1);
    r.now.session.put_slot(
        2,
        1,
        Some(Clip {
            len: 96_000,
            ..Clip::default()
        }),
    )?;
    r.tab = Tab::Tools(9);
    r.arm(&[0, 1, 2])?;
    r.live.slot = 1;
    let round = |r: &mut Rig, over: bool| -> Result<(u64, u64)> {
        r.app.take_all(over)?;
        let start = r.app.live.take.as_ref().unwrap().start;
        r.until(start + 30_000)?;
        // The second time a little late, which the grid makes up for.
        r.recorder_set(|s| s.grid = if over { 4 } else { 0 });
        let late = if over { 700 } else { 0 };
        r.key(start + BEAT + late, 60 + u8::from(over), 100);
        r.key(start + BEAT + 9_000, 60 + u8::from(over), 0);
        while r.app.live.take.is_some() {
            r.turn()?;
        }
        Ok((start, start + 96_000))
    };
    let (from, to) = round(&mut r, false)?;
    // Each went to the focused scene, or the next one that was free.
    let filled = |r: &Rig, i: usize| {
        let l = &r.now.session.tracks[i].lane;
        (0..8).filter(|j| l.slot(*j).is_some()).collect::<Vec<_>>()
    };
    assert_eq!(
        (filled(&r, 0), filled(&r, 1), filled(&r, 2)),
        (vec![1], vec![1], vec![1, 2])
    );
    let slot = |r: &Rig, i: usize, j: usize| {
        let t = &r.now.session.tracks[i];
        let c = t.lane.slot(j).unwrap();
        let x = t.media.samples(c.offset, c.len).unwrap();
        x.chunks_exact(2).map(|f| f[0]).collect::<Vec<_>>()
    };
    let x = slot(&r, 0, 1);
    let y = slot(&r, 2, 2);
    assert!(x.len() == 96_000 && (0..96_000).all(|i| x[i] == sung((from + i as u64) as i64)));
    assert!((0..96_000).all(|i| y[i] == -x[i]));
    // They loop on from the bar where they ended.
    r.until(to + 96_000 + 50_000)?;
    let s = &r.now.session;
    let c = s.tracks[1].lane.slot(1).unwrap();
    let seq = s.tracks[1].sequence()?;
    let base = seq.tick_at(c.offset, 0).round() as u32;
    assert_eq!(
        seq.notes
            .iter()
            .map(|n| (n.tick - base, n.key))
            .collect::<Vec<_>>(),
        [(480, 60)]
    );
    // Again over the same slots: another take of each, and all of it plays.
    r.arm(&[2])?;
    let (from, _) = round(&mut r, true)?;
    for i in 0..2 {
        assert_eq!(r.now.session.takes(i, Place::Slot(1))?.takes.len(), 2);
    }
    let x = slot(&r, 0, 1);
    assert!((0..96_000).all(|i| x[i] == sung((from + i as u64) as i64)));
    let s = &r.now.session;
    let c = s.tracks[1].lane.slot(1).unwrap();
    let seq = s.tracks[1].sequence()?;
    let base = seq.tick_at(c.offset, 0).round() as u32;
    let got: Vec<_> = seq
        .notes
        .iter()
        .filter(|n| n.tick >= base)
        .map(|n| (n.tick - base, n.key))
        .collect();
    assert_eq!(got, [(480, 60), (480, 61)]);
    r.action(Play)?;
    Ok(())
}

/// Notes that are brought into the key as they are played are so for each track
/// by itself: drums that are armed beside a melody keep the pads that were hit.
/// Takes on the later instruments, played through each of the later note
/// effects, with a hosted plug-in before one of the later devices and another
/// one behind it. The takes have what was played, and a file has it all.
#[test]
fn takes_go_through_later_note_effects_into_later_instruments() -> Result<()> {
    use crate::audio::{
        instruments::{Kind as Player, Patch, Way, Zone},
        plugins::{studio_tests::studio as plugin, tests::setup},
        sound,
    };
    use session::notefx::{Chain, Device, Kind, Program};
    let _config = setup();
    let first = Kind::ALL.iter().position(|k| *k == Kind::Bend).unwrap();
    let count = Kind::ALL.len() - first;
    assert!(count >= 11);
    for (n, kind) in Kind::ALL[first..].iter().enumerate() {
        if cfg!(debug_assertions) && n % 5 != 0 {
            continue;
        }
        let mut seq = Sequence::new(120, 1);
        let mut bank = vec![];
        let (mut patch, key) = match n % 3 {
            0 => (Patch::new(Player::Sampler), 60),
            1 => (Patch::new(Player::Drum), 60),
            _ => (Patch::new(Player::Drums), 36),
        };
        match patch.kind {
            Player::Sampler => {
                let sound: Vec<f32> = (0..96_000).map(|i| (i as f32 * 0.03).sin() * 0.4).collect();
                bank.push(session::bank::keep(&sound)?);
                let mut z = Zone::new("Tone".into(), 0, 48_000, 60);
                z.way = Way::ALL[n % Way::ALL.len()];
                patch.zones = vec![z];
            }
            Player::Drum => patch.dress_alone(1 + n),
            _ => patch.dress(0, 1 + n),
        }
        seq.play_with(patch);
        let mut fx = Device::new(*kind);
        if *kind == Kind::Patch {
            fx.patch = Some(Program::new(crate::audio::modular::Patch::notes())?);
        }
        seq.fx = Chain(vec![fx]);
        let mut t = session::sequence::instrument_track("New".into(), seq, 0, bank)?;
        t.lane.volume = 1.;
        t.lane.clips = vec![Clip::blank()];
        let mut r = Rig::new(vec![t, track("Long", 480_000, |_| 0.)])?;
        let to = Owner::Track(0);
        let s = &mut r.now.session;
        session::hosted::insert(s, to, plugin("late"), None)?;
        let rack = &mut s.tracks[0].lane.sound;
        let last = rack.modules.len() - 1;
        rack.insert(Some(last), sound::Module::new(sound::Kind::Ladder))?;
        session::hosted::insert(s, to, plugin("late"), Some(last + 1))?;
        s.settle_plugins();
        let order: Vec<_> = s.tracks[0]
            .lane
            .sound
            .modules
            .iter()
            .map(|m| m.kind)
            .collect();
        let hosted = sound::Kind::Plugin;
        assert_eq!(order, [hosted, sound::Kind::Ladder, hosted]);
        r.arm(&[0])?;
        r.recorder_set(|s| s.count_in = 1);
        r.arrange.cycle = Some((0, 96_000));
        r.looping = true;
        r.toggle_record()?;
        for round in 0..2 {
            let at = round * 96_000 + BEAT;
            r.until(at + 2_048)?;
            r.key(at, key, 100);
            r.key(at + 20_000, key, 0);
        }
        r.until(2 * 96_000 + 40_000)?;
        r.finish()?;
        let loud = r.heard.iter().fold(0f32, |m, x| m.max(x.abs()));
        assert!(loud > 0.01, "{kind:?} is silent: {loud}");
        let t = r.now.session.takes(0, Place::Clip(0))?;
        assert!(t.takes.len() >= 2, "{kind:?}: {}", t.takes.len());
        for take in &t.takes[..2] {
            let keys: Vec<_> = take.notes.iter().map(|n| (n.key, n.velocity)).collect();
            assert_eq!(keys, [(key, 100)], "{kind:?}");
        }
        let path = r._dir.path().join("a.tcs");
        r.now.session.save(&path, false)?;
        let again = Session::open(&path)?;
        assert!(
            again.tracks[0].lane == r.now.session.tracks[0].lane,
            "{kind:?}"
        );
        assert_eq!(again.tracks[0].bank.len(), usize::from(n % 3 == 0));
    }
    Ok(())
}

#[test]
fn played_notes_come_into_the_key_on_each_armed_track_by_itself() -> Result<()> {
    use crate::session::key::{Key, Pull};
    let mut drums = keys();
    let seq = drums.lane.sequence.as_mut().unwrap();
    seq.instrument = session::Instrument::Drums;
    let mut r = Rig::new(vec![drums, keys(), track("Long", 480_000, |_| 0.)])?;
    r.now.session.tonal.set(0, Some(Key::new(0, 0)));
    r.now.session.tonal.change(2 * BEAT, Some(Key::new(1, 0)))?;
    r.midi.roll.tools.correct = Some(Pull::Down);
    // Whichever of them is selected.
    for (round, chosen) in [(0u8, 0), (1, 1)] {
        r.arm(&[0, 1])?;
        r.now.track = chosen;
        r.cursor = 0;
        r.recorder_set(|s| s.replace = true);
        r.toggle_record()?;
        for (at, key) in [(0, 61), (BEAT, 63 + round), (2 * BEAT, 62)] {
            r.until(at + 2_048)?;
            r.key(at, key, 90);
            r.key(at + 6_000, key, 0);
        }
        r.until(94_000)?;
        r.finish()?;
        let mid = 63 + round;
        assert_eq!(r.notes(0), [(0, 61), (BEAT, mid), (2 * BEAT, 62)]);
        let near = if round == 0 { 62 } else { 64 };
        assert_eq!(r.notes(1), [(0, 60), (BEAT, near), (2 * BEAT, 61)]);
        r.arm(&[0, 1])?;
    }
    Ok(())
}

/// Waltz that speeds up, jumps, and slows down again.
fn wind(r: &mut Rig) -> Result<Vec<session::Section>> {
    use session::tempo::{parts, Meter, Point};
    let point = |beat, bpm: f64, ramp| Point {
        at: parts(beat),
        bpm: bpm.into(),
        ramp,
    };
    let s = &mut r.now.session;
    s.retime(
        &[
            point(0., 90.5, true),
            point(6., 155.25, false),
            point(9., 100., true),
            point(15., 70., false),
        ],
        &[Meter {
            at: 0,
            over: 3,
            under: 4,
        }],
    )?;
    Ok(s.sections())
}
/// The beats of the notes on a track, to a tick.
fn beats(r: &Rig, i: usize, map: &[session::Section]) -> Vec<(f64, u8)> {
    let beat = |f| (session::tempo::beat(map, f as f64) * 480.).round() / 480.;
    r.notes(i).into_iter().map(|(f, k)| (beat(f), k)).collect()
}

#[test]
fn takes_across_a_tempo_curve_land_on_its_beats() -> Result<()> {
    let mut r = Rig::new(vec![track("Voice", 480_000, |_| 0.), keys()])?;
    let map = wind(&mut r)?;
    r.arm(&[0, 1])?;
    r.recorder_set(|s| s.count_in = 1);
    let at = |b: f64| session::tempo::frame(&map, b);
    r.cursor = at(3.);
    r.toggle_record()?;
    // Counted for one bar of three, as fast as the song is there.
    let bar = 3. * 60. * RATE as f64 / map[0].speed(at(3.) as f64);
    let counting = r.play.as_ref().unwrap().counting() as f64;
    assert!((counting - bar).abs() <= 1., "{counting} for {bar}");
    let mut want = vec![];
    for b in 3..12u8 {
        let beat = f64::from(b);
        r.until(at(beat) + 2_048)?;
        r.key(at(beat), 48 + b, 90);
        r.key(at(beat + 0.5), 48 + b, 0);
        want.push((beat, 48 + b));
    }
    r.until(at(13.))?;
    let end = r.play.as_ref().unwrap().performed();
    r.finish()?;
    assert_eq!(beats(&r, 1, &map), want);
    let seq = r.now.session.tracks[1].sequence()?;
    assert!(
        seq.notes.iter().all(|n| n.len.abs_diff(240) <= 1),
        "{:?}",
        seq.notes
    );
    // Sound is where it was sung, whatever the tempo did meanwhile.
    let x = r.plays(0, 0, 480_000);
    for n in at(3.) + 300..end - 300 {
        assert_eq!(x[n as usize], sung(n as i64), "at {n}");
    }
    Ok(())
}

#[test]
fn rounds_of_a_loop_over_a_tempo_change_are_takes_on_their_beats() -> Result<()> {
    for merge in [false, true] {
        let mut r = Rig::new(vec![keys(), track("Long", 480_000, |_| 0.)])?;
        let map = wind(&mut r)?;
        let at = |b: f64| session::tempo::frame(&map, b);
        r.arm(&[0])?;
        r.recorder_set(|s| s.merge = merge);
        // From the ramp over the jump into the next one.
        let (a, b) = (at(3.), at(12.));
        r.arrange.cycle = Some((a, b));
        r.looping = true;
        r.cursor = a;
        r.toggle_record()?;
        for (round, beat, key) in [(0, 4., 60), (1, 7., 62), (2, 10.5, 64)] {
            let there = |b: f64| round * (at(12.) - a) + at(b);
            r.until(there(beat) + 2_048)?;
            r.key(there(beat), key, 100);
            r.key(there(beat + 0.25), key, 0);
        }
        r.until(3 * (b - a) + a + 5_000)?;
        r.finish()?;
        let want = [(4., 60), (7., 62), (10.5, 64)];
        match merge {
            true => assert_eq!(beats(&r, 0, &map), want),
            false => assert_eq!(beats(&r, 0, &map), want[2..]),
        }
    }
    Ok(())
}

/// Playback is made ahead of what is heard, so the metronome has to be there
/// from the start: on the first beat, and never where it was turned away from.
#[test]
fn the_metronome_begins_with_the_first_beat_and_in_the_right_place() -> Result<()> {
    use audio::phones::Beat;
    for (beat, counting) in [
        (Beat::Main, false),
        (Beat::Cue, false),
        (Beat::Main, true),
        (Beat::Cue, true),
    ] {
        let mut r = Rig::new(vec![track("Voice", 480_000, |_| 0.)])?;
        r.now.session.routing.master.blend = 0.;
        r.phones.beat = beat;
        r.toggle_click()?;
        if counting {
            r.arm(&[0])?;
            r.recorder_set(|s| s.count_in = 1);
            r.toggle_record()?;
        } else {
            r.start_playing()?;
        }
        r.until(BEAT + 2_048)?;
        let loud = |at: u64| r.heard[at as usize..][..500].iter().any(|x| x.abs() > 0.1);
        let main = beat == Beat::Main;
        assert!(loud(0) == main && loud(BEAT) == main, "{beat:?} {counting}");
        assert!(
            main || r.heard.iter().all(|x| *x == 0.),
            "{beat:?} {counting}"
        );
    }
    Ok(())
}
/// Hits at every quarter for two seconds.
fn hits() -> Track {
    track("Loop", 96_000, |n| {
        let x = (n % BEAT) as f32;
        (x * 0.21).sin() * 0.5 * (-x / 1_500.).exp()
    })
}
/// The frames at which something begins after a silence.
fn onsets(x: &[f32], rest: usize) -> Vec<usize> {
    let mut quiet = rest;
    let mut out = vec![];
    for (i, x) in x.iter().enumerate() {
        if x.abs() < 1e-4 {
            quiet += 1;
            continue;
        }
        if quiet >= rest {
            out.push(i);
        }
        quiet = 0;
    }
    out
}
/// From an empty song to the files that leave it: a tempo that rises into 6/8,
/// a sampler, drum voices behind note effects and a modulator in tempo, scenes
/// that follow each other, a deactivated track, comments and a crossfader that
/// moves. A take goes across all of it, the program dies after a save, and what
/// was in the file is exported on one thread and on eight.
#[test]
fn a_song_with_everything_is_recorded_saved_reopened_and_exported() -> Result<()> {
    use audio::{
        automation::{self, Owner, Param, Shape},
        instruments::{factory, Kind as Voiced},
        master::Side,
        modulation::{Home, Kind as Mover, Modulator},
    };
    use session::{
        follow::{Follow, Then},
        notefx::{Chain, Device as Effect, Kind as Effector},
        tempo::{parts, Meter, Point},
    };
    use std::fs;
    let mut r = Rig::new(vec![track("Voice", 960_000, |_| 0.), keys(), hits()])?;
    // Three bars of 4/4 that speed up, then 6/8.
    let point = |beat, bpm: f64, ramp| Point {
        at: parts(beat),
        bpm: bpm.into(),
        ramp,
    };
    let meter = |beat, over, under| Meter {
        at: parts(beat),
        over,
        under,
    };
    r.now.session.retime(
        &[
            point(0., 96., false),
            point(4., 96., true),
            point(12., 140., false),
        ],
        &[meter(0., 4, 4), meter(12., 6, 8)],
    )?;
    let map = r.now.session.sections();
    let at = |b: f64| session::tempo::frame(&map, b);

    // The loop becomes a sampler with a zone for each hit.
    (r.now.track, r.now.clip) = (2, 0);
    r.slice_to_sampler(clip::Slices::Onsets)?;
    let until = Instant::now() + Duration::from_secs(60);
    while r.wave_active() {
        assert!(Instant::now() < until, "{}", r.status);
        std::thread::sleep(Duration::from_millis(2));
        r.tick()?;
    }
    let seq = r.now.session.tracks[3].sequence()?;
    let patch = seq.patch.as_ref().context("no patch")?;
    assert_eq!((patch.kind, patch.zones.len()), (Voiced::Sampler, 4));

    // Drum voices, repeated by an arpeggiator and moved by a wave in beats.
    let mut seq = Sequence::new(96, 4);
    seq.notes = (0..4)
        .map(|k| session::Note {
            tick: k * 1_920,
            key: 36,
            len: 900,
            velocity: 100,
            expression: Default::default(),
            ops: Default::default(),
        })
        .collect();
    let mut drums = factory(Voiced::Drums).swap_remove(0);
    drums.dress(0, 3);
    seq.play_with(drums);
    let mut echo = Effect::new(Effector::Arpeggiator);
    let rate = echo.kind.specs().iter().position(|s| s.name == "Rate");
    let quarter = session::notefx::RATES.iter().position(|r| r.0 == 480);
    echo.values[rate.context("no rate")?] = quarter.context("no quarter")? as i16;
    seq.fx = Chain(vec![echo]);
    let mut t = session::sequence::instrument_track("Drums".into(), seq, 0, vec![])?;
    t.lane.volume = 0.8;
    let mut wave = Modulator::new(Mover::Lfo, Home::Instrument);
    let clock = wave.kind.specs().iter().position(|s| s.name == "Clock");
    wave.params[clock.context("no clock")?] = 1.;
    let id = t.lane.modulation.add(wave)?;
    t.lane
        .modulation
        .connect(id, 0, Param::Pan, 0.4, String::new())?;
    let s = &mut r.app.now.session;
    s.tracks.push(t);
    // One that is there and takes no part.
    let mut off = hits();
    off.lane.name = "Later".into();
    off.lane.rest.track = true;
    s.tracks.push(off);
    s.conform()?;
    let line = |b: f64, v| automation::Point::new(at(b), v, Shape::Linear);
    automation::store(
        s,
        Owner::PROJECT,
        &Param::Crossfade,
        vec![line(2., 0.2), line(14., 0.8)],
    )?;
    s.tracks[3].lane.routing.side = Some(Side::A);
    s.tracks[4].lane.routing.side = Some(Side::B);
    s.tracks[0].lane.comment = "Sing closer".into();
    s.tracks[4].lane.clips[0].comment = "Fill at the end".into();
    // Two scenes, the first for a bar and then the other.
    (r.now.track, r.now.clip) = (3, 0);
    for j in 0..2 {
        r.live.slot = j;
        r.grid_command(launch::Key::Pin)?;
        r.now
            .session
            .edit_slot(3, j, |c| c.set_cue(|q| q.looped = true))?;
    }
    let s = &mut r.app.now.session;
    s.scenes_mut()[0].follow = Some(Follow {
        then: Then::Next,
        bars: 1,
    });
    s.check_whole()?;
    r.app.arrange_refresh();

    // Count one bar, and record a voice and keys over the ramp into 6/8.
    r.arm(&[0, 1])?;
    r.recorder_set(|s| s.count_in = 1);
    r.cursor = at(4.);
    r.toggle_record()?;
    let bar = 4. * 60. * RATE as f64 / 96.;
    let counting = r.play.as_ref().context("no playback")?.counting();
    assert!((counting as f64 - bar).abs() <= 1., "{counting} for {bar}");
    let mut want = vec![];
    for (k, beat) in [5., 6.5, 9., 11.75, 12., 13.5, 15.].into_iter().enumerate() {
        let key = 60 + k as u8;
        r.until(at(beat) + 2_048)?;
        r.key(at(beat), key, 90);
        r.key(at(beat + 0.2), key, 0);
        want.push((beat, key));
    }
    r.until(at(16.5))?;
    let end = r.play.as_ref().context("no playback")?.performed();
    r.finish()?;
    assert_eq!(beats(&r, 1, &map), want);
    let sang = r.plays(0, 0, at(17.));
    let there = at(4.) + 300..end - 300;
    assert!(there.clone().all(|n| sang[n as usize] == sung(n as i64)));

    // Scenes follow each other on the bars of the map.
    r.cursor = 0;
    r.app.launch(None, Some(0))?;
    r.until(at(4.) + 4_096)?;
    assert_eq!(r.live.heard[&3].slot, Some(1), "{:?}", r.live.heard);
    r.pause()?;

    // The metronome alone, on the lines of the map.
    let song = r.now.session.clone();
    r.now
        .session
        .tracks
        .iter_mut()
        .for_each(|t| t.lane.mute = true);
    r.toggle_click()?;
    r.cursor = 0;
    r.heard.clear();
    r.start_playing()?;
    r.until(at(16.) + 4_800)?;
    r.pause()?;
    r.toggle_click()?;
    let first = r.heard.iter().position(|x| *x != 0.).context("no click")?;
    let clicks = onsets(&r.heard[first..], 3_000);
    // Quarters of 4/4, then the eighths of 6/8.
    let lines = (0..12)
        .map(f64::from)
        .chain((0..=8).map(|k| 12. + f64::from(k) / 2.));
    for (n, line) in lines.enumerate() {
        let is = clicks.get(n).copied().unwrap_or(0) as u64;
        assert!(
            is.abs_diff(at(line)) <= 2,
            "click {n}: {is} for {}",
            at(line)
        );
    }
    r.app.now.session = song;

    // Saved, and the program is gone.
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("Everything.tcs");
    r.app.file = Some(path.clone());
    r.app.now.session.save(&path, false)?;
    let was = r.app.now.session.clone();
    drop(r);
    let s = Session::open(&path)?;
    assert!(s
        .tracks
        .iter()
        .zip(&was.tracks)
        .all(|(a, b)| a.lane == b.lane));
    assert_eq!((s.points(), s.meters()), (was.points(), was.meters()));
    assert!(s.routing == was.routing && s.globals == was.globals);
    assert_eq!(s.scene(0).follow, was.scene(0).follow);
    let again = dir.path().join("again.tcs");
    s.save(&again, false)?;
    assert!(fs::read(&path)? == fs::read(&again)?);

    // The same files on any number of threads, and stems that are the mix.
    let mut all = vec![];
    for threads in [1, 8] {
        audio::pool::FORCED.set(threads);
        let to = dir.path().join(format!("on {threads}"));
        fs::create_dir(&to)?;
        audio::export(&s, &to.join("mix.wav"))?;
        audio::export(&s, &to.join("all.stems"))?;
        let mut files = vec![("mix.wav".to_string(), fs::read(to.join("mix.wav"))?)];
        for f in fs::read_dir(to.join("all.stems"))? {
            let f = f?;
            let name = f.file_name().to_string_lossy().into_owned();
            files.push((name, fs::read(f.path())?));
        }
        files[1..].sort();
        all.push(files);
    }
    audio::pool::FORCED.set(0);
    assert!(all[0].len() > 4 && all[0] == all[1]);
    let to = dir.path().join("on 8");
    let pcm = |p: &Path| -> Result<Vec<f32>> {
        let t = session::import(p)?;
        t.media.samples(0, t.media.frames)
    };
    let mix = pcm(&to.join("mix.wav"))?;
    let mut sum = vec![0f32; mix.len()];
    let mut drums = vec![];
    for (name, _) in all[0][1..].iter().filter(|f| f.0.ends_with(".wav")) {
        let x = pcm(&to.join("all.stems").join(name))?;
        sum.iter_mut().zip(&x).for_each(|(a, b)| *a += b);
        assert!(!name.contains("Later") || x.iter().all(|x| *x == 0.));
        if name.contains("Drums") {
            drums = x;
        }
    }
    let worst = sum.iter().zip(&mix).map(|(a, b)| (a - b).abs());
    let worst = worst.fold(0f32, f32::max);
    assert!(
        worst < 2e-5 && mix.iter().any(|x| x.abs() > 0.05),
        "{worst}"
    );
    // The arpeggiator strikes on the quarters of the map.
    let left: Vec<f32> = drums.iter().step_by(2).copied().collect();
    for beat in [0., 1., 4., 5., 8., 9., 12., 13.] {
        let from = at(beat) as usize;
        let level = |a: usize, b: usize| left[a..b].iter().fold(0f32, |m, x| m.max(x.abs()));
        let before = level(from.saturating_sub(200), from.max(1) - 1);
        let after = level(from, from + 400);
        assert!(
            after > before * 2. && after > 1e-3,
            "{beat}: {before} {after}"
        );
    }
    Ok(())
}

/// A pass becomes a clip of whole bars with notes of its own. One over a clip
/// goes into that clip, and into those linked to it, but not into its copies.
#[test]
fn passes_become_clips_and_go_into_those_that_are_there() -> Result<()> {
    const BAR: u64 = 4 * BEAT;
    let mut r = Rig::new(vec![keys(), track("Long", 12 * BAR, |_| 0.)])?;
    r.arm(&[0])?;
    let pass = |r: &mut Rig, from: u64, to: u64, notes: &[(u64, u8)]| -> Result<()> {
        (r.cursor, r.app.now.track) = (from, 0);
        r.toggle_record()?;
        ensure!(r.recording(), "{}", r.status);
        for (at, key) in notes {
            r.until(at + 2_048)?;
            r.key(*at, *key, 100);
            r.key(at + 9_000, *key, 0);
        }
        r.until(to)?;
        r.finish()
    };
    let places = |r: &Rig| -> Vec<_> {
        let clips = &r.now.session.tracks[0].lane.clips;
        clips.iter().map(|c| (c.start, c.len)).collect()
    };
    let heard = |r: &Rig, from: u64| -> Vec<(u64, u8)> {
        let t = &r.now.session.tracks[0];
        let all = t.notes_between((from, from + 2 * BAR));
        let beat = |x: u64| (x - from + BEAT / 2) / BEAT;
        let mut all: Vec<_> = all
            .iter()
            .map(|n| (beat(n.1.start), n.1.note.key))
            .collect();
        all.sort_unstable();
        all
    };
    // From the middle of the first bar to the middle of the second.
    pass(
        &mut r,
        2 * BEAT,
        6 * BEAT,
        &[(3 * BEAT, 60), (5 * BEAT, 62)],
    )?;
    assert_eq!(places(&r), [(0, 2 * BAR)]);
    assert_eq!(heard(&r, 0), [(3, 60), (5, 62)]);
    assert!(r.now.session.tracks[0].lane.clips[0].notes.is_some());
    r.now
        .session
        .copy_clips(&[(0, 0)], 3 * BAR as i64, Some, true)?;
    r.now
        .session
        .copy_clips(&[(0, 0)], 6 * BAR as i64, Some, false)?;
    let save = |r: &Rig, name: &str| -> Result<Vec<u8>> {
        let path = r._dir.path().join(name);
        r.now.session.save(&path, false)?;
        Ok(std::fs::read(path)?)
    };
    let before = save(&r, "before.tcs")?;
    pass(&mut r, BEAT, 3 * BEAT, &[(2 * BEAT, 70)])?;
    assert_eq!(places(&r), [0, 3, 6].map(|k| (k * BAR, 2 * BAR)));
    let both = [(2, 70), (3, 60), (5, 62)];
    assert_eq!(heard(&r, 0), both);
    assert_eq!(heard(&r, 3 * BAR), both);
    assert_eq!(heard(&r, 6 * BAR), [(3, 60), (5, 62)]);
    let after = save(&r, "after.tcs")?;
    let back = Session::open(&r._dir.path().join("after.tcs"))?;
    back.save(&r._dir.path().join("again.tcs"), false)?;
    assert!(std::fs::read(r._dir.path().join("again.tcs"))? == after);
    r.app.action(Action::Undo)?;
    assert!(save(&r, "undone.tcs")? == before);
    // Rounds of a loop over a copy are takes of that copy, in its own notes.
    r.arrange.cycle = Some((6 * BAR, 7 * BAR));
    r.looping = true;
    let from = 6 * BAR;
    pass(
        &mut r,
        from,
        from + BAR + 3 * BEAT,
        &[(from, 80), (from + BAR + BEAT, 81)],
    )?;
    assert_eq!(takes(&r, 0, 2), 3, "{}", r.status);
    assert_eq!(heard(&r, 3 * BAR), [(3, 60), (5, 62)]);
    assert!(heard(&r, from).contains(&(1, 81)), "{:?}", heard(&r, from));
    Ok(())
}
/// Two passes, one repeated, one with a linked copy, and an edit of the first
/// that both have. Saved, the program is gone, and what comes back is the same
/// file, the same clips and the same sound on one thread and on eight.
#[test]
fn recorded_clips_are_looped_linked_edited_saved_and_exported() -> Result<()> {
    use clips::Key;
    const BAR: u64 = 4 * BEAT;
    let mut r = Rig::new(vec![keys()])?;
    r.arm(&[0])?;
    for (bar, notes) in [(0, [(0, 60), (2, 64)]), (2, [(0, 72), (1, 74)])] {
        (r.cursor, r.app.now.track) = (bar * BAR, 0);
        r.toggle_record()?;
        for (beat, key) in notes {
            let at = bar * BAR + beat * BEAT;
            r.until(at + 2_048)?;
            r.key(at, key, 100);
            r.key(at + 9_000, key, 0);
        }
        r.until((bar + 1) * BAR - 2_000)?;
        r.finish()?;
    }
    let places = |s: &Session| -> Vec<_> {
        let clips = &s.tracks[0].lane.clips;
        clips.iter().map(|c| (c.start, c.len)).collect()
    };
    let heard = |s: &Session| -> Vec<(u64, u8)> {
        let all = s.tracks[0].notes_between((0, 8 * BAR));
        let beat = |x: u64| (x + BEAT / 2) / BEAT;
        let mut all: Vec<_> = all
            .iter()
            .map(|n| (beat(n.1.start), n.1.note.key))
            .collect();
        all.sort_unstable();
        all
    };
    assert_eq!(places(&r.now.session), [(0, BAR), (2 * BAR, BAR)]);

    // The second goes round three times, and the first has a copy behind it.
    r.arrange.focus = true;
    r.pick_clips(vec![(0, 1)]);
    let mut n = 0;
    while places(&r.now.session)[1].1 < 3 * BAR {
        r.clip_do(Key::LoopOut(1))?;
        n += 1;
        assert!(n < 100, "{}", r.status);
    }
    r.pick_clips(vec![(0, 0)]);
    r.clip_do(Key::Link)?;
    r.pick_clips(vec![(0, 0)]);
    r.action(Action::Tab(Tab::Notes))?;
    r.roll_sync();
    // The roll begins with the first bar that was recorded.
    let roll: Vec<_> = r.midi.roll.notes().iter().map(|n| n.key).collect();
    assert_eq!((roll, r.midi.roll.ticks()), (vec![60, 64], session::BAR));
    r.midi.roll.cursor = (3 * session::PPQ, 67);
    r.roll_command(roll::Key::Insert)?;
    let mut want = vec![];
    for bar in [0, 1] {
        want.extend([(bar * 4, 60), (bar * 4 + 2, 64), (bar * 4 + 3, 67)]);
    }
    for bar in [2, 3, 4] {
        want.extend([(bar * 4, 72), (bar * 4 + 1, 74)]);
    }
    assert_eq!(heard(&r.now.session), want);

    let dir = tempfile::tempdir()?;
    let path = dir.path().join("Clips.tcs");
    r.now.session.save(&path, false)?;
    let was = r.now.session.clone();
    // What came after the save is lost with the program.
    r.clip_do(Key::Transpose(1))?;
    drop(r);
    let s = Session::open(&path)?;
    assert!(s.tracks[0].lane == was.tracks[0].lane);
    assert_eq!(heard(&s), want);
    let lane = &s.tracks[0].lane;
    assert!(lane.clips.iter().filter(|c| c.linked()).count() == 2);
    let again = dir.path().join("again.tcs");
    s.save(&again, false)?;
    assert!(std::fs::read(&path)? == std::fs::read(&again)?);

    let mut files = vec![];
    for (threads, s) in [(1, &s), (8, &s), (8, &was)] {
        audio::pool::FORCED.set(threads);
        let to = dir.path().join(format!("{}.wav", files.len()));
        audio::export(s, &to)?;
        files.push(std::fs::read(&to)?);
    }
    audio::pool::FORCED.set(0);
    assert!(files[0] == files[1] && files[1] == files[2]);
    let t = session::import(&dir.path().join("0.wav"))?;
    let loud = |beat: u64| -> Result<bool> {
        let x = t.media.samples(beat * BEAT + 1_000, 4_000)?;
        Ok(x.iter().any(|x| x.abs() > 0.01))
    };
    for beat in 0..20 {
        let there = want.iter().any(|n| n.0 == beat);
        // An instrument rings on for a moment, so only notes are asked for.
        assert!(!there || loud(beat)?, "beat {beat} is silent");
    }
    Ok(())
}

/// A track that writes its curves writes them while its notes are recorded,
/// and the clip that is made of these has no curves of its own. On a track
/// that only reads, what a controller moves goes into the take.
#[test]
fn curves_are_written_while_notes_are_recorded() -> Result<()> {
    use audio::automation::{self as auto, Owner};
    const FIRST: Owner = Owner::Track(0);
    for mode in 0..4 {
        let mut r = Rig::new(vec![keys()])?;
        r.now.session.strands.follow = true;
        let was = auto::read(&r.now.session, FIRST, &Param::Volume);
        r.arm(&[0])?;
        r.app.envelope.mode = mode;
        r.toggle_record()?;
        r.until(20_000)?;
        r.key(22_000, 60, 100);
        r.key(40_000, 60, 0);
        for (cc, at) in [(100, 30_000), (30, 90_000)] {
            match mode {
                0 => r.app.param_moved(FIRST, Param::Gain, cc as f32 / 254.)?,
                _ => r.app.midi_control(7, cc, Duration::ZERO)?,
            }
            r.until(at)?;
        }
        r.finish()?;
        let s = &r.now.session;
        assert_eq!(r.notes(0).len(), 1, "{mode}");
        assert_eq!(auto::read(s, FIRST, &Param::Volume), was, "{mode}");
        let own = &s.tracks[0].lane.clips[0].curves;
        let curve = auto::points(s, FIRST, &Param::Volume).unwrap_or_default();
        if mode == 0 {
            assert!(own.len() == 1 && curve.is_empty(), "{own:?}");
            assert!(own[0].param == Param::Gain && own[0].points.len() >= 2);
            continue;
        }
        assert!(own.is_empty(), "{mode}: {own:?}");
        let near = |v: u8| {
            let v = v as f32 / 254.;
            curve.iter().any(|p| (p.value - v).abs() < 1e-3)
        };
        assert!(near(100) && near(30), "{mode}: {curve:?}");
        // The take is a step of its own, and the curve is another one.
        r.action(Undo)?;
        let mut n = 0;
        while !r.notes(0).is_empty() {
            r.action(Undo)?;
            n += 1;
            assert!(n < 3);
        }
        assert!(auto::points(&r.now.session, FIRST, &Param::Volume).is_some_and(|p| !p.is_empty()));
        r.action(Undo)?;
        assert!(auto::points(&r.now.session, FIRST, &Param::Volume)
            .is_none_or(|p| p.is_empty()));
    }
    Ok(())
}
/// Rounds of a loop are takes of one clip, and the last round that was written
/// counts for the lane.
#[test]
fn rounds_of_a_loop_are_takes_beside_one_curve() -> Result<()> {
    use audio::automation::{self as auto, Owner};
    const FIRST: Owner = Owner::Track(0);
    let mut r = Rig::new(vec![track("Long", 480_000, |_| 0.), keys()])?;
    r.arm(&[1])?;
    r.app.now.track = 1;
    r.arrange.cycle = Some((0, 48_000));
    r.app.looping = true;
    r.app.recorder_set(|s| s.merge = false);
    r.app.strand_step_mode(Owner::Track(1), 2)?;
    r.toggle_record()?;
    for round in 0..3u64 {
        let at = round * 48_000;
        r.until(at + 6_000)?;
        r.key(at + 8_000, 60 + round as u8, 100);
        r.key(at + 16_000, 60 + round as u8, 0);
        r.app.midi_control(7, 40 * (round as u8 + 1), Duration::ZERO)?;
        r.until(at + 40_000)?;
    }
    r.finish()?;
    let s = &r.now.session;
    let c = &s.tracks[1].lane.clips[0];
    assert_eq!(takes(&r, 1, 0), 3, "{}", r.status);
    assert!(c.curves.is_empty());
    let curve = auto::points(s, Owner::Track(1), &Param::Volume).unwrap_or_default();
    let v = auto::value(&curve, 20_000).context("no curve")?;
    assert!((v - 120. / 254.).abs() < 1e-3, "{v}: {curve:?}");
    assert!(auto::points(s, FIRST, &Param::Volume).is_none_or(|p| p.is_empty()));
    Ok(())
}
/// A fader is moved while a clip is recorded. The clip goes round, moves with
/// what was written above it, and is saved. The program is gone, and what comes
/// back is the same file and the same sound on one thread and on eight.
#[test]
fn a_clip_recorded_with_automation_is_looped_moved_saved_and_exported() -> Result<()> {
    use audio::automation::{self as auto, Owner, Point, Shape};
    use clips::Key;
    const BAR: u64 = 4 * BEAT;
    const FIRST: Owner = Owner::Track(0);
    let mut r = Rig::new(vec![keys()])?;
    r.now.session.strands.follow = true;
    r.arm(&[0])?;
    r.app.envelope.mode = 2;
    r.toggle_record()?;
    for (beat, key, fader) in [(0, 60, 100), (1, 64, 40), (2, 67, 80), (3, 72, 20)] {
        let at = beat * BEAT;
        r.until(at + 2_048)?;
        r.key(at, key, 100);
        r.key(at + 9_000, key, 0);
        r.app.midi_control(7, fader, Duration::ZERO)?;
    }
    r.until(BAR - 2_000)?;
    r.finish()?;
    r.app.envelope.mode = 0;
    let curve = |s: &Session| auto::points(s, FIRST, &Param::Volume).unwrap_or_default();
    let value = |s: &Session, at: u64| auto::value(&curve(s), at).unwrap_or(f32::NAN);
    let levels = |s: &Session, from: u64| -> Vec<f32> {
        (0..4).map(|b| value(s, from + b * BEAT + 20_000)).collect()
    };
    let written = levels(&r.now.session, 0);
    for (v, cc) in written.iter().zip([100., 40., 80., 20.]) {
        assert!((v - cc / 254.).abs() < 2e-3, "{written:?}");
    }
    // A curve of the clip itself beside it.
    let own = vec![
        Point::new(0, 0.2, Shape::smooth(0.5)),
        Point::new(3 * BEAT, 0.8, Shape::Linear),
    ];
    auto::store(&mut r.now.session, Owner::Clip(0, 0), &Param::Pan, own)?;

    // Three rounds, each with the fader as it was moved in the first one.
    r.arrange.focus = true;
    r.pick_clips(vec![(0, 0)]);
    let clip = |r: &Rig| r.now.session.tracks[0].lane.clips[0].clone();
    let mut n = 0;
    while clip(&r).len < 3 * BAR {
        r.clip_do(Key::LoopOut(1))?;
        n += 1;
        assert!(n < 100, "{}", r.status);
    }
    let same = |s: &Session, from: u64| {
        let now = levels(s, from);
        now.iter().zip(&written).all(|(a, b)| (a - b).abs() < 2e-3)
    };
    for round in 0..3 {
        let now = levels(&r.now.session, round * BAR);
        assert!(same(&r.now.session, round * BAR), "round {round}: {now:?}");
    }
    // Four bars later, with everything that is above it, as one step.
    let steps = r.undo.len();
    r.arrange_change("Move", |s| {
        s.move_clips_along(&[(0, 0)], 4 * BAR as i64, Some, false)
            .map(|_| ())
    })?;
    assert_eq!(r.undo.len(), steps + 1);
    for round in 4..7 {
        assert!(same(&r.now.session, round * BAR), "round {round}");
    }
    let c = clip(&r);
    assert_eq!((c.start, c.len, c.curves.len()), (4 * BAR, 3 * BAR, 1));
    r.now.session.check_whole()?;

    let dir = tempfile::tempdir()?;
    let path = dir.path().join("Written.tcs");
    r.now.session.save(&path, false)?;
    let was = r.now.session.clone();
    // What came after the save is lost with the program.
    r.clip_do(Key::Transpose(1))?;
    drop(r);
    let s = Session::open(&path)?;
    assert!(s.tracks[0].lane == was.tracks[0].lane && s.strands == was.strands);
    let again = dir.path().join("again.tcs");
    s.save(&again, false)?;
    assert!(std::fs::read(&path)? == std::fs::read(&again)?);
    let mut files = vec![];
    for (threads, s) in [(1, &s), (8, &s), (8, &was)] {
        audio::pool::FORCED.set(threads);
        let to = dir.path().join(format!("{}.wav", files.len()));
        let done = audio::export(s, &to);
        audio::pool::FORCED.set(0);
        done?;
        files.push(std::fs::read(&to)?);
    }
    assert!(files[0] == files[1] && files[1] == files[2]);
    // Every round sounds like the first one, fader and all.
    let t = session::import(&dir.path().join("0.wav"))?;
    let loud = |at: u64| -> Result<f32> {
        let x = t.media.samples(at + 1_000, 8_000)?;
        Ok(x.iter().fold(0f32, |m, x| m.max(x.abs())))
    };
    for beat in 0..4 {
        let first = loud(4 * BAR + beat * BEAT)?;
        assert!(first > 1e-3, "beat {beat} is silent");
        for round in 5..7 {
            let now = loud(round * BAR + beat * BEAT)?;
            assert!((now / first - 1.).abs() < 0.05, "{round}, {beat}: {now} for {first}");
        }
    }
    Ok(())
}

/// The bottom line says that it counts for as long as it does, and not longer.
#[test]
fn the_bottom_line_says_when_counting_ends() -> Result<()> {
    for punch in [None, Some((96_000, 192_000))] {
        let mut r = Rig::new(vec![track("Voice", 480_000, |_| 0.3)])?;
        r.arm(&[0])?;
        (r.panel.punch_in, r.panel.punch_out) = punch.unzip();
        r.recorder_set(|s| s.count_in = 1);
        r.toggle_record()?;
        while r.play.as_ref().unwrap().counting() > 0 {
            assert!(r.status.starts_with("Counting in"), "{}", r.status);
            r.turn()?;
        }
        r.turn()?;
        assert!(r.status.starts_with("Recording"), "{}", r.status);
        assert_eq!(r.status.contains("punch"), punch.is_some());
        r.finish()?;
    }
    Ok(())
}
/// Nothing was to be recorded yet, so nothing is missing and nothing is left.
#[test]
fn a_recording_can_end_while_it_counts_in() -> Result<()> {
    for turns in [0, 1, 20] {
        let mut r = Rig::new(vec![track("Voice", 480_000, |_| 0.3)])?;
        r.arm(&[0])?;
        r.recorder_set(|s| s.count_in = 1);
        let before = format!("{:?}", r.now.session.tracks[0].lane.clips);
        r.toggle_record()?;
        for _ in 0..turns {
            r.turn()?;
        }
        assert!(r.play.as_ref().unwrap().counting() > 0);
        r.finish()?;
        assert_eq!(r.status, "Nothing was recorded in this time", "{turns}");
        assert_eq!(
            format!("{:?}", r.now.session.tracks[0].lane.clips),
            before
        );
        // The next start of the program has nothing to ask about.
        r.takes_settled(None);
        let dir = r.place("Takes")?;
        let left = std::fs::read_dir(dir)?.flatten();
        let notes = left.filter(|f| f.path().extension().is_some_and(|x| x == "journal"));
        assert_eq!(notes.count(), 0, "{turns}");
    }
    Ok(())
}

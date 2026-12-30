// SPDX-License-Identifier: GPL-3.0-or-later
//! Songs made of clips that repeat, share notes, lie on each other and go to
//! slots and back: what they play is what a plain reading of them says, live
//! and exported, on any number of threads.
use super::{
    graph_tests::{assert_alike, assert_same, newer, song},
    *,
};
use session::{
    clips::Looping,
    launcher::After,
    stretch::Progress,
    takes::Place,
    tempo::{parts, Meter, Point},
    Clip, Note, Sequence, Track, Voice, BAR, PPQ,
};

pub(crate) mod joint;
mod later;
pub(super) mod readers;

/// Without optimization there is only time for a few of them.
const SLOW: bool = cfg!(debug_assertions);
/// Everything here is at 480 BPM, where a tick is 12.5 frames.
const BPM: u32 = 480;
const BEAT: u64 = 6_000;
const FULL: u64 = BEAT * 4;
/// The grid that edits are on: 32 ticks and 400 frames.
const GRID: u64 = BEAT / 15;

struct Dice(u64);
impl Dice {
    fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    /// Below `n`.
    fn of(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) % n.max(1)
    }
}

fn note(tick: u32, key: u8, len: u32) -> Note {
    Note {
        tick,
        key,
        len,
        velocity: 100,
        expression: Default::default(),
        ops: Default::default(),
    }
}
/// Notes on the grid, some of them longer than what comes after them.
fn notes(d: &mut Dice, bars: u32) -> Vec<Note> {
    let mut all: Vec<Note> = (0..bars * 5)
        .map(|_| {
            let tick = d.of(u64::from(bars * BAR / 32)) as u32 * 32;
            let len = (1 + d.of(24) as u32) * 32;
            note(tick, 40 + d.of(32) as u8, len.min(bars * BAR - tick))
        })
        .collect();
    all.sort_by_key(|n| (n.tick, n.key));
    all.dedup_by_key(|n| (n.tick, n.key));
    // One key does not start again while it is held.
    let mut held = [0u32; 128];
    all.retain(|n| {
        let free = held[n.key as usize] <= n.tick;
        if free {
            held[n.key as usize] = n.tick + n.len;
        }
        free
    });
    all
}
/// One track that is rendered ahead and others that play live.
fn band(d: &mut Dice, count: u64) -> Result<Session> {
    let mut s = Session {
        bpm: BPM.into(),
        master: 1.,
        ..Session::default()
    };
    for i in 0..count {
        let mut seq = Sequence::new(BPM, 2);
        seq.notes = notes(d, 2);
        let mut t = match i {
            0 => session::sequence_track("Saw".into(), seq, Voice::Saw, 0, &[])?,
            _ => {
                let all = instruments::factory(instruments::Kind::ALL[i as usize % 3]);
                seq.play_with(all[d.of(all.len() as u64) as usize].clone());
                if i % 2 == 0 {
                    let some = [
                        session::notefx::Kind::Echo,
                        session::notefx::Kind::Arpeggiator,
                    ];
                    let kind = some[d.of(2) as usize];
                    seq.fx = session::notefx::Chain(vec![session::notefx::Device::new(kind)]);
                }
                session::sequence::instrument_track("Live".into(), seq, 0, vec![])?
            }
        };
        t.lane.volume = 0.04;
        s.tracks.push(t);
    }
    s.use_phrases_everywhere()?;
    Ok(s)
}
/// What may be done to a song, by number.
pub(super) const EDITS: u64 = 24;
fn edit(s: &mut Session, d: &mut Dice, what: u64) -> Result<()> {
    let i = d.of(s.tracks.len() as u64) as usize;
    let count = s.tracks[i].lane.clips.len() as u64;
    let one = [(i, d.of(count) as usize)];
    let c = s.tracks[i].lane.clips[one[0].1].clone();
    ensure!(what == 0 || !c.is_blank(), "nothing here");
    let some = |d: &mut Dice, most: u64| (1 + d.of(most)) * GRID;
    let either = |d: &mut Dice, x: u64| if d.of(2) == 0 { x as i64 } else { -(x as i64) };
    let inside = c.start + d.of(c.len / GRID) * GRID;
    match what {
        0 => {
            let from = d.of(60) * GRID * 5;
            let bars = 1 + d.of(2) as u32;
            let all = notes(d, bars);
            s.lay_notes(i, from, from + bars as u64 * FULL, all)?;
        }
        1 | 2 => {
            let by = some(d, 90);
            let by = either(d, by);
            s.copy_clips(&one, by.max(-(c.start as i64)), Some, what == 1)?;
        }
        3 => s.loop_out(&one, some(d, 90) as i64)?,
        4 => {
            let from = d.of(3) as u32 * PPQ;
            s.loop_clips(
                &one,
                Looping::Ticks(from, from + PPQ * (1 + d.of(4) as u32)),
            )?;
        }
        5 | 6 => {
            let by = some(d, 20);
            let by = either(d, by);
            s.resize_clips(&one, what == 5, by)?;
        }
        7 => {
            let by = some(d, 30) / GRID * 32;
            let by = either(d, by);
            s.slip_clips(&one, by)?;
        }
        8 => s.transpose_clips(&one, d.of(9) as i32 - 4)?,
        9 => s.reverse_clips(&one)?,
        10 => match d.of(2) {
            0 => s.scale_clips(&one, 2, 1)?,
            _ => s.scale_clips(&one, 1, 2)?,
        },
        11 => s.quantize_clips(&one, 480)?,
        12 => {
            s.split_clips(&one, inside)?;
        }
        13 => s.each_clip(&one, |c| c.silent = !c.silent)?,
        14 => s.each_clip(&one, |c| {
            if let Some(v) = &mut c.notes {
                v.ring = !v.ring;
            }
        })?,
        15 => {
            s.unlink_clips(&one)?;
        }
        16 => {
            let slot = d.of(3) as usize;
            s.slot_clip(one[0], i, slot)?;
            s.tracks[i].lane.slots.as_mut().context("no slots")?[slot]
                .as_mut()
                .context("no clip")?
                .set_cue(|q| {
                    q.next = Some([After::Next, After::Return, After::Again][d.of(3) as usize]);
                    q.plays = 1 + d.of(3) as u16;
                });
        }
        17 => {
            let at = some(d, 200);
            s.arrange_scene(d.of(3) as usize, at)?;
        }
        18 => {
            let from = d.of(100) * GRID;
            let to = from + some(d, 120);
            s.scene_from((from, to), None, &Progress::default())?;
        }
        19 => s.fit_clips(&one)?,
        20 => s.crop_clips(&one, Some((inside, c.end())))?,
        21 => {
            let to = c.end() + some(d, 60);
            let what = session::join::Pieces::Range(inside, to);
            let joined = s.join(i, &what, &Progress::default())?;
            s.place_joined(joined)?;
        }
        22 => {
            let by = some(d, 60);
            let by = either(d, by);
            s.move_clips(&one, by.max(-(c.start as i64)), Some, false)?;
        }
        _ => {
            let until = c.end() + some(d, 120);
            s.repeat_clips(&one, until, d.of(2) == 0)?;
        }
    }
    Ok(())
}
/// A song after many edits. Counts those of each kind that could be made.
pub(super) fn made(seed: u64, steps: usize, done: &mut [usize]) -> Result<Session> {
    let d = &mut Dice::new(seed);
    let count = 2 + d.of(3);
    let mut s = band(d, count)?;
    for _ in 0..steps {
        let what = d.of(EDITS);
        let mut next = s.clone();
        if edit(&mut next, d, what).is_err() || next.end() > FULL * 10 {
            continue;
        }
        next.tidy_phrases()?;
        next.conform()?;
        next.check_whole()
            .with_context(|| format!("seed {seed}, edit {what}"))?;
        done[what as usize] += 1;
        s = next;
    }
    Ok(s)
}

/// A note as it is heard: where it starts and ends, and its key.
type Heard = (u64, u64, u8);
/// What clips play, read off with nothing but the rules: a clip goes on through
/// its content and starts over at the end of its loop, and the clip that starts
/// later wins. It counts in halves of a frame, of which a tick has 25.
fn by_hand(t: &Track) -> Vec<Heard> {
    let seq = t.lane.sequence.as_ref().unwrap();
    let halves = |frames: u64| frames as i64 * 2;
    let ticks = |ticks: u32| i64::from(ticks) * 25;
    let frames = |halves: i64| halves as u64 / 2;
    let clips = &t.lane.clips;
    let mut out = vec![];
    for (i, c) in clips.iter().enumerate() {
        if c.silent || c.is_blank() {
            continue;
        }
        let view = c.notes.as_ref().unwrap();
        let p = seq.phrase(view.phrase).unwrap();
        let later = |(k, x): &(usize, &Clip)| {
            let wins = !x.silent && !x.is_blank() && !x.notes.as_ref().unwrap().over;
            wins && (x.start, *k) > (c.start, i)
        };
        let next = clips.iter().enumerate().filter(later).map(|x| x.1.start);
        let end = next.min().unwrap_or(u64::MAX).min(c.end());
        let own: Vec<&Note> = seq
            .notes
            .iter()
            .filter(|n| (p.start()..p.end()).contains(&n.tick))
            .collect();
        let around = view.repeat.map(|r| {
            let from = ticks(p.start() + r.from);
            (from, from + ticks(r.len))
        });
        // How long it goes on before it starts over or ends.
        let mut at = halves(c.offset);
        while let Some((from, to)) = around.filter(|x| at >= x.1) {
            at -= to - from;
        }
        let (mut now, last) = (halves(c.start), halves(end));
        while now < last {
            let stop = around.map_or(i64::MAX, |x| x.1);
            let run = (stop - at).min(last - now);
            // Where the clip would have gone on without the one that covers it,
            // its notes ring until its loop is over.
            let whole = (stop - at).min(halves(c.end()) - now);
            let rings = view.ring && now + whole >= halves(c.end());
            for n in &own {
                let (a, b) = (ticks(n.tick), ticks(n.tick + n.len));
                if b > at && a < at + run {
                    let off = match rings || view.ring && now + run >= last {
                        true => b,
                        false => b.min(at + run),
                    };
                    let on = a.max(at);
                    out.push((frames(now + on - at), frames(now + off - at), n.key));
                }
            }
            now += run;
            at += run;
            if at >= stop {
                at = around.unwrap().0;
            }
        }
    }
    out.sort_unstable();
    out
}
pub(super) fn told(t: &Track) -> Vec<Heard> {
    let all = t.notes_between((0, session::MAX_FRAMES));
    let mut all: Vec<Heard> = all
        .iter()
        .map(|(_, x)| (x.start, x.end, x.note.key))
        .collect();
    all.sort_unstable();
    all
}

#[test]
fn any_song_of_clips_plays_what_its_clips_say() -> Result<()> {
    let mut done = [0; EDITS as usize];
    let (mut rounds, mut covered, mut linked) = (0, 0, 0);
    for seed in 1..=if SLOW { 24 } else { 200 } {
        let s = made(seed, 40, &mut done)?;
        for (i, t) in s.tracks.iter().enumerate() {
            let (a, mut b) = (told(t), by_hand(t));
            for x in &a {
                // Notes that were halved often start between two frames.
                let same =
                    |y: &Heard| x.0.abs_diff(y.0) <= 1 && x.1.abs_diff(y.1) <= 1 && x.2 == y.2;
                let Some(k) = b.iter().position(same) else {
                    let clips = &t.lane.clips;
                    panic!("seed {seed}, track {i}, {x:?} is not in {b:?}: {clips:#?}");
                };
                b.remove(k);
            }
            assert!(b.is_empty(), "seed {seed}, track {i}: {b:?} is missing");
            // The plain stretches that the engine plays have the same.
            let mut laid = t.clone();
            laid.lane.clips = t.laid().into_owned();
            assert!(told(&laid) == a, "seed {seed}, track {i}, laid out");
            let l = &t.lane;
            rounds += l.clips.iter().filter(|c| c.repeat().is_some()).count();
            linked += l.clips.iter().filter(|c| c.linked()).count();
            let ends = t.clip_ends();
            covered += l
                .clips
                .iter()
                .zip(ends)
                .filter(|(c, end)| c.end() > *end)
                .count();
        }
        let dir = tempfile::tempdir()?;
        let (a, b) = (dir.path().join("a.tcs"), dir.path().join("b.tcs"));
        s.save(&a, false)?;
        let back = Session::open(&a)?;
        back.save(&b, false)?;
        assert!(std::fs::read(&a)? == std::fs::read(&b)?, "seed {seed}");
        assert!(s
            .tracks
            .iter()
            .zip(&back.tracks)
            .all(|(a, b)| told(a) == told(b)));
    }
    assert!(done.iter().all(|n| *n > 2), "{done:?}");
    assert!(
        rounds > 9 && covered > 9 && linked > 9,
        "{rounds} {covered} {linked}"
    );
    Ok(())
}

/// As the tempo tests have it, with a change of meter.
pub(super) fn winding(s: &mut Session) -> Result<()> {
    let point = |beat: f64, bpm: f64, ramp| Point {
        at: parts(beat),
        bpm: bpm.into(),
        ramp,
    };
    let meter = |beat: f64, over, under| Meter {
        at: parts(beat),
        over,
        under,
    };
    s.retime(
        &[
            point(0., 260.5, true),
            point(5.5, 471.25, true),
            point(8., 190.75, false),
            point(13., 390.33, true),
            point(21., 480., false),
        ],
        &[meter(0., 3, 4), meter(9., 7, 8)],
    )?;
    s.refit_audio()?;
    s.check_whole()
}

#[test]
fn songs_of_clips_sound_the_same_on_any_number_of_threads() -> Result<()> {
    let mut heard = 0;
    for seed in 1..=if SLOW { 2 } else { 24 } {
        let mut s = made(seed, 30, &mut [0; EDITS as usize])?;
        // Whoever listens in advance does so on the cue.
        s.tracks[1].lane.routing.cue = true;
        if seed % 2 == 0 {
            winding(&mut s)?;
        }
        heard += usize::from(assert_same(&s, seed, if SLOW { 9_000 } else { 60_000 }, 1)?);
    }
    assert!(heard > 1);
    Ok(())
}

#[test]
fn songs_of_clips_sound_the_same_live_and_exported() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut heard = 0;
    for seed in 41..if SLOW { 43 } else { 57 } {
        let mut s = made(seed, 30, &mut [0; EDITS as usize])?;
        if seed % 2 == 0 {
            winding(&mut s)?;
        }
        let path = |n: usize| dir.path().join(format!("{seed}-{n}.wav"));
        let mut files = vec![];
        for threads in [1, 8] {
            pool::FORCED.set(threads);
            let all = mastering::Options::default();
            let made = mastering::render(&s, &path(threads), all, &mastering::Progress::default());
            pool::FORCED.set(0);
            made?;
            files.push(std::fs::read(path(threads))?);
        }
        assert!(files[0] == files[1], "seed {seed}");
        let file = hound::WavReader::open(path(1))?.into_samples::<f32>();
        let file: Vec<f32> = file.collect::<Result<_, _>>()?;
        for threads in [1, 3] {
            pool::FORCED.set(threads);
            let (mut p, mut out) = Playback::simulated_mix(&s, 0, false)?;
            let mut live: Vec<f32> = vec![];
            while live.len() < file.len() {
                out.waits(500);
                live.extend(out.frames(500).as_flattened());
            }
            pool::FORCED.set(0);
            p.stop()?;
            let loud = file.iter().fold(0f32, |m, x| m.max(x.abs()));
            assert!(loud < 1., "seed {seed} is limited");
            heard += usize::from(loud > 1e-3);
            let apart = file.iter().zip(&live).position(|(a, b)| a != b);
            assert_eq!(apart, None, "seed {seed}, {threads} threads");
        }
    }
    assert!(heard > 3);
    Ok(())
}

/// The first edit of an older song gives its clips their notes. Nobody hears
/// it, whatever is launched, moved and followed meanwhile.
#[test]
fn older_songs_sound_the_same_once_their_clips_have_notes() -> Result<()> {
    for seed in 1..=if SLOW { 3 } else { 24 } {
        let s = if seed % 2 == 0 {
            newer(seed)?
        } else {
            song(seed)?
        };
        let own = s.phrased()?;
        own.check_whole()?;
        assert_alike(&s, &own, seed, if SLOW { 7_000 } else { 70_000 })?;
    }
    Ok(())
}
#[test]
fn projects_of_every_stage_sound_the_same_in_the_new_form() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut count = 0;
    for (name, file) in stage_tests::files()? {
        let path = |x: &str| dir.path().join(format!("{name}-{x}.tcs"));
        std::fs::write(path("old"), &file)?;
        let s = Session::open(&path("old"))?;
        let own = s.phrased()?;
        own.check_whole()?;
        let any = s.tracks.iter().any(Track::takes_notes);
        for (i, t) in own.tracks.iter().enumerate() {
            assert_eq!(t.lane.phrased(), t.takes_notes(), "{name}");
            let old = &s.tracks[i];
            if !t.takes_notes() {
                continue;
            }
            // Every clip is where it was, and no note has gone.
            let places = |t: &Track| -> Vec<_> {
                t.lane
                    .all_clips()
                    .map(|c| (c.start, c.offset, c.len))
                    .collect()
            };
            assert!(places(t) == places(old) || old.lane.is_blank(), "{name}");
            let kept = |t: &Track| t.sequence().map(|q| q.notes);
            assert!(kept(t)? == kept(old)?, "{name}");
            assert!(t
                .lane
                .all_clips()
                .all(|c| c.is_blank() || c.notes.is_some()));
        }
        assert!(tests::render(&own)? == tests::render(&s)?, "{name}");
        own.save(&path("new"), false)?;
        let new = std::fs::read(path("new"))?;
        // Clips of audio with several events have a form of their own.
        let events = s.tracks.iter().flat_map(|t| t.lane.all_clips()).any(|c| c.reel.is_some());
        let several = matches!(name, "events" | "rounds" | "joint" | "acts" | "layers" | "tools");
        assert_eq!(events, several);
        let mark = match (events, any) {
            _ if matches!(name, "acts" | "layers" | "tools") => b"TCSTUD05",
            (true, _) => b"TCSTUD03",
            (_, true) => b"TCSTUD02",
            _ => b"TCSTUD01",
        };
        assert_eq!(&new[..8], mark);
        Session::open(&path("new"))?.save(&path("again"), false)?;
        assert!(std::fs::read(path("again"))? == new, "{name}");
        count += usize::from(any);
    }
    assert!(count > 12, "{count}");
    Ok(())
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! Rows of steps in whole songs: the same on every number of threads, live and
//! exported, over changes of tempo, loops and jumps, and without a single
//! allocation while they run.
use super::{device_tests::allocations, graph_tests::assert_same, tests::render, *};
use session::{
    notefx::{
        rows::{all, at, own, Cell, ROWS},
        Chain, Device, Kind,
    },
    sequence_track,
    tempo::{Point, Tempo, QUARTER},
    Note, Sequence, Voice,
};

fn notes(all: &[(u32, u32, u8)]) -> Vec<Note> {
    let note = |&(tick, len, key): &(u32, u32, u8)| Note {
        tick,
        key,
        len,
        velocity: 100,
        expression: Default::default(),
        ops: Default::default(),
    };
    all.iter().map(note).collect()
}
/// Rows of seven lengths and rates with chance, repeats and ties in them.
fn busy(seed: u64) -> Device {
    let mut d = Device::new(Kind::Rows).with(all::SEED, seed as i16);
    for r in 0..ROWS {
        d.shake_row(r, seed * 10 + r as u64);
        d.values[at(r, own::STEPS)] = 5 + 2 * r as i16;
        d.values[at(r, own::RATE)] = 3 + r as i16;
        d.values[at(r, own::WAY)] = (r % 4) as i16;
        d.values[at(r, own::SWING)] = 10 * (r % 3) as i16;
        d.values[at(r, own::KEY)] = 48 + 3 * r as i16;
        d.values[at(r, own::PLAYS)] = [0, 1, 2, 3, 4][r % 5];
    }
    d
}
/// Three tracks: with the song, from every key on, and without any notes.
fn song(bends: bool) -> Result<Session> {
    with(bends, |i, tune| {
        let start = [0, 2, 0][i];
        let free = i16::from(tune.is_empty());
        busy(i as u64 + 1)
            .with(all::START, start)
            .with(all::PLAYS, free)
    })
}
/// The same with any effect on each of its tracks.
pub(super) fn with(
    bends: bool,
    device: impl Fn(usize, &[(u32, u32, u8)]) -> Device,
) -> Result<Session> {
    let mut s = Session {
        bpm: 120.into(),
        master: 0.3,
        ..Session::default()
    };
    if bends {
        let point = |at: u64, bpm: u32, ramp| Point {
            at: at * QUARTER,
            bpm: bpm.into(),
            ramp,
        };
        s.tempo = Tempo {
            points: vec![
                point(0, 120, false),
                point(2, 90, true),
                point(5, 160, false),
            ],
            ..Tempo::default()
        };
    }
    let tune = [
        (0, 900, 60),
        (240, 700, 64),
        (1300, 500, 67),
        (1920, 1900, 57),
    ];
    for (i, tune) in [&tune[..], &tune[1..], &[]].into_iter().enumerate() {
        let empty = Sequence::new(120, 2);
        let t = sequence_track(format!("Rows {i}"), empty, Voice::Saw, 0, &[])?;
        s.tracks.push(t);
        s.tracks[i].lane.clips.clear();
        let to = session::tempo::frame(&s.sections(), 8.);
        s.lay_notes(i, 0, to, notes(tune))?;
        let q = s.tracks[i].lane.sequence.as_mut().unwrap();
        (q.fx, q.seed) = (Chain(vec![device(i, tune)]), 3 + i as u32);
        s.tracks[i].lane.volume = 0.5;
    }
    // Every edit ends with this.
    s.conform()?;
    Ok(s)
}

#[test]
fn rows_are_the_same_on_any_number_of_threads() -> Result<()> {
    for (seed, bends) in [(1, false), (2, true)] {
        let s = song(bends)?;
        let out = render(&s)?;
        let loud = out.iter().fold(0f32, |m, x| m.max(x.abs()));
        assert!((0.01..1.).contains(&loud), "{loud}");
        // Graphs with 1, 2, 3, 4 and 8 threads in blocks of any size, with
        // jumps and loops on the way.
        assert_same(&s, seed, 60_000, 1)?;
    }
    Ok(())
}

/// A song is the same file on 1, 2, 3, 4 and 8 threads, and live from its first
/// frame on.
pub(super) fn one_file(s: &Session) -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut files = vec![];
    for threads in [1, 2, 3, 4, 8] {
        let path = dir.path().join(format!("{threads}.wav"));
        pool::FORCED.set(threads);
        let options = mastering::Options::default();
        let made = mastering::render(s, &path, options, &mastering::Progress::default());
        pool::FORCED.set(0);
        made?;
        files.push(std::fs::read(&path)?);
    }
    assert!(files.iter().all(|f| *f == files[0]));
    let path = dir.path().join("1.wav");
    let file = hound::WavReader::open(path)?.into_samples::<f32>();
    let file: Vec<f32> = file.collect::<std::result::Result<_, _>>()?;
    let (mut p, mut out) = Playback::simulated_mix(s, 0, false)?;
    let mut live: Vec<f32> = vec![];
    while live.len() < file.len() {
        out.waits(500);
        live.extend(out.frames(500).as_flattened());
    }
    p.stop()?;
    let apart = file.iter().zip(&live).position(|(a, b)| a != b);
    assert_eq!(apart, None);
    Ok(())
}
/// The same. From `from` on it goes on as if it had always played: what was
/// struck before is missing, and is over a second later.
pub(super) fn live_is_exported(s: &Session, from: u64) -> Result<()> {
    one_file(s)?;
    let whole = render(s)?;
    let (mut p, mut out) = Playback::simulated_mix(s, from, false)?;
    let mut late: Vec<Frame> = vec![];
    while late.len() < 60_000 {
        out.waits(500);
        late.extend(out.frames(500));
    }
    p.stop()?;
    let (a, b) = (
        &whole[(from as usize + 48_000) * 2..],
        late[48_000..].as_flattened(),
    );
    assert!(a.iter().zip(b).all(|(a, b)| a == b));
    Ok(())
}

#[test]
fn rows_play_live_as_they_are_exported() -> Result<()> {
    for bends in [false, true] {
        // From the middle of a step.
        live_is_exported(&song(bends)?, 77_777)?;
    }
    Ok(())
}

#[test]
fn rows_take_no_memory_while_they_run() -> Result<()> {
    let sections: Arc<[session::Section]> = Session::default().sections().into();
    let s = song(false)?;
    for (i, t) in s.tracks.iter().enumerate() {
        let plan = session::notefx::Plan::always(&s, t, sections.clone())?;
        let part = &session::notefx::Plan::parts(&t.laid(), Rate::FILE)[0];
        let mut pass = plan.pass_over(part.span(0), part.flow(), part.rings());
        let mut count = 0;
        for block in 1..800u64 {
            let own = allocations(|| pass.advance(block * 256, |c| count += u64::from(c.on)));
            assert_eq!(own, 0, "block {block}");
        }
        println!("track {i} plays {count} notes");
        assert!(count > 15, "{count}");
    }
    // Under live keys as well, whatever is held.
    let mut d = busy(3);
    for r in 0..ROWS {
        d.values[at(r, own::PLAYS)] = 1;
        for i in 0..16 {
            *d.cell_mut(r, i) = Cell {
                on: true,
                repeats: 8,
                ..Cell::default()
            };
        }
    }
    let mut engine = session::notefx::Engine::live(&Chain(vec![d]), 1, 120.into(), Rate::FILE);
    use session::notefx::Event;
    let keys: Vec<Event> = (0..40)
        .map(|k| Event::on(k * 60, k as u64, 30 + k as u8, 90, 0))
        .collect();
    let offs: Vec<Event> = (0..40).map(|k| Event::off(40 * PIECE, k as u64)).collect();
    // The largest blocks there are, 2048 frames.
    const PIECE: i64 = 2622;
    let mut some = 0;
    for block in 0..80 {
        let input = match block {
            0 => &keys[..],
            40 => &offs[..],
            _ => &[],
        };
        let own = allocations(|| some += engine.run(input, (block + 1) * PIECE).len());
        assert_eq!(own, 0, "block {block}");
    }
    assert!(some > 1000, "{some}");
    Ok(())
}

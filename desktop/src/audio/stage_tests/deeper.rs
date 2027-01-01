// SPDX-License-Identifier: GPL-3.0-or-later
//! A project with every note effect and every way of the sampler that came with
//! their second round of settings, none of which is where it usually is.
use super::*;
use instruments::{Kind as I, Patch, Pick, Way, Zone};
use session::{
    key::Key,
    notefx::{Chain, Device, Kind as Note},
    Sequence,
};

pub(super) const TRACKS: [u32; 8] = [0, 1, 2, 3, 4, 5, 7, 8];
const SOUNDS: [u32; 2] = [5, 6];
/// The effects that got more settings, two on each of the first tracks.
const ROUND: [Note; 10] = [
    Note::Arpeggiator,
    Note::Transpose,
    Note::Chord,
    Note::Random,
    Note::Echo,
    Note::Scale,
    Note::Repeats,
    Note::Length,
    Note::Latch,
    Note::Reflect,
];

#[test]
fn a_project_with_deeper_note_effects_and_slices_is_unchanged() -> Result<()> {
    let s = check(
        include_bytes!("../fixtures/deeper-header.json"),
        include_bytes!("../fixtures/deeper-mix.json"),
        &[&TRACKS[..], &SOUNDS].concat(),
        0.,
    )?;
    let chains = s.tracks.iter().flat_map(|t| &t.lane.sequence);
    for fx in chains.clone().flat_map(|q| &q.fx.0) {
        let rest = Device::new(fx.kind);
        let moved = fx.values.iter().zip(&rest.values).filter(|(a, b)| a != b);
        assert!(moved.count() > 0, "{}", fx.kind.name());
    }
    let kinds: Vec<_> = chains
        .clone()
        .flat_map(|q| &q.fx.0)
        .map(|d| d.kind)
        .collect();
    assert!(ROUND.iter().all(|k| kinds.contains(k)));
    let patches = chains.flat_map(|q| &q.patch);
    let zones: Vec<_> = patches.flat_map(|p| &p.zones).collect();
    assert!(Pick::ALL.iter().all(|p| zones.iter().any(|z| z.pick == *p)));
    // All that there were then.
    assert_eq!(Way::ALL[5], Way::Stretched);
    let has = |w: &Way| zones.iter().any(|z| z.way == *w);
    assert!(Way::ALL[..5].iter().all(has));
    assert!(zones
        .iter()
        .any(|z| z.tuned && !z.tones.is_empty() && z.group > 0));
    let follow = |t: &&session::Track| instruments::follows_key(&t.lane);
    assert!(s.tracks.iter().any(|t| follow(&t)));
    assert!(graph_tests::assert_same(&s, 1, FRAMES as usize, 1)?);
    Ok(())
}

/// Audio of this test under a number, as a track or a sample has it.
fn stand_in(i: u32) -> Result<Arc<session::Media>> {
    let mut wav = WavReader::new(std::io::Cursor::new(media(i)?))?;
    let frames: Vec<f32> = wav.samples::<f32>().collect::<Result<_, _>>()?;
    session::bank::keep(&frames)
}
fn line(from: u8) -> Sequence {
    let mut seq = Sequence::new(300, 1);
    seq.notes = (0..5u32)
        .map(|i| session::Note {
            tick: i * 300,
            key: from + (i * 5 % 12) as u8,
            len: 250 + i * 60,
            velocity: 50 + (i * 31 % 70) as u8,
            expression: Default::default(),
            ops: Default::default(),
        })
        .collect();
    seq
}
/// An effect with every setting a third of the way on from where it rests,
/// short of what would silence it.
fn turned(kind: Note, by: usize) -> Device {
    let mut fx = Device::new(kind);
    for (i, (v, spec)) in fx.values.iter_mut().zip(kind.specs()).enumerate() {
        let wide = spec.max as i32 - spec.min as i32 + 1;
        let step = match wide {
            0..=2 => ((i + by) % 2) as i32,
            3..=12 => 1 + ((i + by) % (wide as usize - 1)) as i32,
            _ => wide / 7,
        };
        *v = (spec.min as i32 + (*v as i32 - spec.min as i32 + step) % wide) as i16;
    }
    fx
}
fn sliced(part: usize) -> Patch {
    let mut p = Patch::new(I::Sampler).with(&[
        ("slices.place", 60.),
        ("slices.seed", 11.),
        ("character.repitch", 1. + part as f32),
        ("character.cycle", 3. - part as f32),
        ("character.window", 1. + part as f32),
        ("partials.spread", 12.),
        ("partials.around", part as f32),
        ("partials.center", 330.),
        ("partials.snap", 70.),
        ("groups.select", 48.),
        ("groups.fade", 30.),
        ("groups.when", part as f32),
        ("group1.high", 60.),
        ("group1.level", -3.),
        ("group2.low", 40.),
        ("group2_env.own", 1.),
        ("group2_env.release", 300.),
        ("group2.tune", 7.),
        ("group8.pan", -40.),
        ("more.layers", 3.),
    ]);
    p.zones = (0..6)
        .map(|i| Zone {
            way: Way::ALL[(i + part) % 5],
            pick: Pick::ALL[i],
            tuned: i % 2 == 1,
            group: [1, 2, 0, 8, 1, 2][i],
            marks: vec![6_000, 14_000, 25_000],
            tones: vec![(0, 5_730), (6_000, 0), (14_000, 6_410)],
            low: 24 + 8 * i as u8,
            high: 56 + 8 * i as u8,
            beats: 2.,
            sample: (i % 2) as u16,
            ..Zone::new(format!("Zone {i}"), 0, FRAMES as u64, 60)
        })
        .collect();
    p
}
/// Writes the project of this stage: `FIXTURES=folder cargo test
/// write_the_deeper_project -- --ignored`. Without a folder it only shows that
/// the project can still be written and played.
#[test]
#[ignore = "only for writing the files of a new stage"]
fn write_the_deeper_project() -> Result<()> {
    let spare = tempdir()?;
    let given = std::env::var_os("FIXTURES").map(PathBuf::from);
    let dir = given.unwrap_or_else(|| spare.path().into());
    let bank: Vec<_> = SOUNDS.into_iter().map(stand_in).collect::<Result<_>>()?;
    let mut s = Session {
        bpm: 300.into(),
        ..Session::default()
    };
    s.tonal.set(0, Some(Key::new(2, 1)));
    s.tonal.change(17_000, Some(Key::new(7, 4)))?;
    for (n, number) in TRACKS.into_iter().enumerate() {
        let mut seq = line(40 + 3 * n as u8);
        seq.seed = 40 + n as u32;
        let (patch, bank) = match n {
            0..5 => {
                seq.fx = Chain(vec![turned(ROUND[2 * n], n), turned(ROUND[2 * n + 1], n)]);
                let kind = [I::Polysynth, I::Fm, I::Organ][n % 3];
                (instruments::factory(kind).swap_remove(0), vec![])
            }
            5..7 => (sliced(n - 5), bank.clone()),
            _ => {
                let mut some = turned(Note::Humanize, n);
                some.values[2] = 90;
                seq.fx = Chain(vec![turned(Note::Strum, n), some]);
                (sliced(1), bank.clone())
            }
        };
        seq.play_with(patch);
        let mut t = session::sequence::instrument_track(format!("Track {n}"), seq, 0, bank)?;
        t.lane.volume = 0.6;
        t.media = stand_in(number)?;
        // Every one of them can be heard.
        let mut alone = s.clone();
        alone.tracks = vec![t.clone()];
        let mix = super::super::tests::render(&alone)?;
        let top = mix.iter().fold(0f32, |a, x| a.max(x.abs()));
        println!("track {n}: {top}");
        ensure!(top > 0.003, "track {n} is silent");
        s.tracks.push(t);
    }
    let path = dir.join("deeper.tcs");
    s.save(&path, false)?;
    let bytes = fs::read(&path)?;
    let size = u64::from_le_bytes(bytes[8..16].try_into()?) as usize;
    let header = &bytes[16..16 + size];
    let whole = file(header, &[&TRACKS[..], &SOUNDS].concat())?;
    ensure!(whole == bytes, "the audio beside it is something else");
    fs::write(dir.join("deeper-header.json"), header)?;
    let mix = super::super::tests::render(&Session::open(&path)?)?;
    let some: Vec<f32> = mix.into_iter().step_by(151).collect();
    fs::write(dir.join("deeper-mix.json"), serde_json::to_vec(&some)?)?;
    Ok(())
}
/// A file of one sampler keeps its slices, pitches and groups as well.
#[test]
fn a_sampler_file_keeps_slices_pitches_and_groups() -> Result<()> {
    use session::interchange::{multisample, Fate};
    let bank: Vec<_> = SOUNDS.into_iter().map(stand_in).collect::<Result<_>>()?;
    let dir = tempdir()?;
    for part in 0..2 {
        let p = sliced(part);
        let path = dir
            .path()
            .join(format!("{part}.{}", multisample::EXTENSION));
        multisample::write(&path, &p, &bank, &Default::default())?;
        let back = multisample::read(&path, 0, &Default::default())?;
        assert_eq!(back.patch.zones, p.zones);
        assert!(back.patch.values() == p.values());
        assert_eq!(back.report.count(Fate::Dropped), 0, "{:?}", back.report);
    }
    Ok(())
}

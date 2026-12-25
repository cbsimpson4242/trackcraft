// SPDX-License-Identifier: GPL-3.0-or-later
//! Tracks that play the instrument collection: stored audio, live passes,
//! playback, export and project files.
use super::*;
use crate::audio::{
    instruments::{factory, zones, Kind, Patch, Zone},
    mastering, stems,
    tests::render,
    Graph, Playback,
};
use session::{
    bank,
    expression::Lane,
    notefx::{self, Chain, Device},
    sequence::instrument_track,
    Note, Sequence, BAR,
};

fn note(tick: u32, key: u8, len: u32, velocity: u8) -> Note {
    Note {
        tick,
        key,
        len,
        velocity,
        expression: Default::default(),
        ops: Default::default(),
    }
}
fn tone(frames: usize, step: f64) -> Vec<f32> {
    (0..frames)
        .flat_map(|i| [(i as f64 * step).sin() as f32 * 0.4; 2])
        .collect()
}
/// Two bars that use expression, chords and repeated keys.
fn phrase(kind: Kind) -> Sequence {
    let mut seq = Sequence::new(120, 2);
    let low = if kind == Kind::Drums { 36 } else { 45 };
    seq.notes = (0..24)
        .map(|i| {
            note(
                i * 150,
                low + (i * 5 % 13) as u8,
                100 + i % 5 * 90,
                50 + i as u8 * 3,
            )
        })
        .collect();
    seq.notes[3].expression.slide = 700;
    seq.notes[4].expression.pan = -60;
    seq.notes[5].expression.timbre = 80;
    seq.notes[6].expression.touch = 100;
    seq.notes[7].expression.pressure = -70;
    let wave = |high: i16| vec![(0, 0), (20_000, high), (30_000, high / 3), (60_000, -high)];
    for lane in Lane::ALL {
        seq.notes[8].expression.draw(lane, wave(600));
    }
    seq.notes[11].expression.draw(Lane::Pitch, wave(1200));
    seq.seed = 5;
    seq
}
fn track(kind: Kind, preset: usize) -> Result<session::Track> {
    let mut seq = phrase(kind);
    let mut patch = factory(kind).swap_remove(preset);
    let mut samples = vec![];
    if kind == Kind::Sampler {
        samples = vec![
            bank::keep(&tone(30_000, 0.03))?,
            bank::keep(&tone(9_000, 0.06))?,
        ];
        patch.zones = zones::map(&[("a A2".into(), 30_000), ("b A3".into(), 9_000)]);
        patch.zones[0].repeat = Some((8_000, 21_000));
        patch.zones[0].fade = 3_000;
    }
    seq.play_with(patch);
    instrument_track(format!("{kind:?}"), seq, 25, samples)
}
fn session(tracks: Vec<session::Track>) -> Session {
    Session {
        tracks,
        ..Default::default()
    }
}
fn apart(a: &[f32], b: &[f32]) -> f32 {
    assert_eq!(a.len(), b.len());
    let gaps = a.iter().zip(b).map(|(a, b)| (a - b).abs());
    gaps.fold(0., f32::max)
}
fn energy(x: &[f32]) -> f32 {
    x.iter().map(|v| v * v).sum()
}
fn floats(path: &Path) -> Result<Vec<f32>> {
    let wav = WavReader::open(path)?;
    Ok(wav.into_samples().collect::<hound::Result<_>>()?)
}
/// Something that makes the engine play the notes but changes none of them.
fn nothing() -> Chain {
    Chain(vec![Device::new(notefx::Kind::Transpose)])
}

#[test]
fn stored_audio_and_live_notes_are_the_same() -> Result<()> {
    for kind in Kind::ALL {
        for preset in 0..factory(kind).len() {
            let mut s = session(vec![track(kind, preset)?]);
            let name = s.tracks[0].sequence()?.patch.unwrap().name;
            let file = render(&s)?;
            assert!(energy(&file) > 1., "{name}");
            s.tracks[0].lane.sequence.as_mut().unwrap().fx = nothing();
            assert!(Notes::prepare(&s, &s.tracks[0], false, s.sections().into())?.is_some());
            let live = render(&s)?;
            // The file also fades over its last ten milliseconds.
            let end = file.len() - 960;
            let most = apart(&live[..end], &file[..end]);
            assert!(most < 1e-6, "{name}: {most}");
        }
    }
    Ok(())
}

#[test]
fn playback_export_stems_and_bounce_agree() -> Result<()> {
    let mut s = session(vec![track(Kind::Polysynth, 2)?, track(Kind::Drums, 0)?]);
    s.tracks[0].lane.sequence.as_mut().unwrap().fx = nothing();
    let first = render(&s)?;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("mix.wav");
    crate::audio::export(&s, &path)?;
    assert!(apart(&first, &floats(&path)?) < 1e-6);
    // What playback queues for the device.
    let (mut p, mut speaker) = Playback::prepare(&s, 0, false, RATE, 0)?;
    let mut heard = vec![0f32; first.len()];
    for block in heard.chunks_mut(512) {
        while speaker.rx.slots() < block.len() / 2 && !speaker.rx.is_abandoned() {
            thread::sleep(Duration::from_millis(1));
        }
        speaker.fill(block);
    }
    drop(speaker);
    p.stop()?;
    let limit = |x: f32| x.clamp(-1., 1.);
    let gap = heard.iter().zip(&first).map(|(a, b)| (a - limit(*b)).abs());
    assert!(gap.fold(0., f32::max) < 1e-6);
    // Stems add up to the mix before the master fader.
    let folder = dir.path().join("a.stems");
    stems::write(&s, &folder)?;
    let mut sum = vec![0f32; first.len()];
    let mut count = 0;
    for f in std::fs::read_dir(&folder)? {
        let path = f?.path();
        if path.extension().is_some_and(|x| x == "wav") {
            count += 1;
            sum.iter_mut()
                .zip(floats(&path)?)
                .for_each(|(a, b)| *a += b);
        }
    }
    assert!(count >= 2);
    let scale = energy(&first).sqrt() / energy(&sum).sqrt();
    sum.iter_mut().for_each(|x| *x *= scale);
    assert!(apart(&sum, &first) < 1e-3);
    let t = mastering::bounce(&s, 1)?;
    assert!(t.media.frames >= 96_000);
    Ok(())
}

#[test]
fn seeks_land_inside_ringing_notes() -> Result<()> {
    for (kind, preset) in [(Kind::Polysynth, 0), (Kind::Fm, 1), (Kind::Sampler, 0)] {
        let mut s = session(vec![track(kind, preset)?]);
        s.tracks[0].lane.sequence.as_mut().unwrap().fx = nothing();
        let all = render(&s)?;
        for start in [1u64, 5_000, 33_333, 95_999] {
            let mut graph = Graph::new(&s, start, false)?;
            let mut out = vec![];
            let mut buf = [[0.; 2]; BLOCK];
            while out.len() < 20_000 {
                let n = graph.block(&mut buf)?;
                out.extend(buf[..n].iter().flatten().copied());
            }
            let from = start as usize * 2;
            let most = apart(&out, &all[from..from + out.len()]);
            assert!(most < 1e-5, "{kind:?} from {start}: {most}");
        }
    }
    Ok(())
}

#[test]
fn clip_fades_apply_to_live_notes() -> Result<()> {
    let mut s = session(vec![track(Kind::Polysynth, 2)?]);
    let c = &mut s.tracks[0].lane.clips[0];
    (c.fade_in, c.fade_out) = (Some((0, 30_000)), Some((150_000, 190_000)));
    let file = render(&s)?;
    s.tracks[0].lane.sequence.as_mut().unwrap().fx = nothing();
    let live = render(&s)?;
    assert!(apart(&live[..190_000 * 2], &file[..190_000 * 2]) < 1e-5);
    Ok(())
}

#[test]
fn small_edits_render_like_a_full_render() -> Result<()> {
    let edits: [&dyn Fn(&mut Sequence); 5] = [
        &|s| s.notes[10].tick += 40,
        &|s| {
            s.notes.remove(5);
        },
        &|s| s.notes.push(note(BAR + 7, 50, 300, 90)),
        &|s| s.notes[2].velocity = 20,
        &|s| s.notes.push(note(BAR * 2 - 5, 41, 5, 99)),
    ];
    for kind in Kind::ALL {
        let mut s = session(vec![track(kind, 0)?]);
        let mut seq = s.tracks[0].sequence()?;
        for edit in &edits {
            edit(&mut seq);
            seq.tidy();
            let bank = s.tracks[0].bank.clone();
            s.resequence(0, seq.clone(), session::Voice::Sine, 25)?;
            let full = instrument_track("Full".into(), seq.clone(), 25, bank)?;
            let read = |t: &session::Track| std::fs::read(&t.media.path);
            assert!(read(&s.tracks[0])? == read(&full)?, "{kind:?}");
            assert_eq!(s.tracks[0].media.peaks, full.media.peaks);
        }
        // A turned knob renders it again.
        let before = std::fs::read(&s.tracks[0].media.path)?;
        let id = match kind {
            Kind::Drums => "kit.level",
            Kind::Fm | Kind::Phase => "feel.level",
            Kind::Sampler => "play.level",
            _ => "out.level",
        };
        assert!(seq.patch.as_mut().unwrap().set(id, -20.));
        s.resequence(0, seq, session::Voice::Sine, 25)?;
        assert!(std::fs::read(&s.tracks[0].media.path)? != before);
    }
    Ok(())
}

#[test]
fn projects_keep_instruments_and_their_samples() -> Result<()> {
    let mut s = session(vec![track(Kind::Sampler, 0)?, track(Kind::Drums, 1)?]);
    // A second track shares the samples, and one pad borrows the first.
    let twin = s.tracks[0].clone();
    s.tracks.push(twin);
    let mut seq = s.tracks[1].sequence()?;
    let patch = seq.patch.as_mut().unwrap();
    patch.pad_mut(0).sample = Some(1);
    patch.set("pad01.engine", 1.);
    let shared = s.tracks[0].bank.clone();
    s.reinstrument(1, seq, shared)?;
    // Only what is played stays in the bank.
    assert_eq!(s.tracks[1].bank.len(), 1);
    assert_eq!(
        s.tracks[1].sequence()?.patch.unwrap().pads[0].sample,
        Some(0)
    );
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("a.tcs");
    s.save(&path, false)?;
    let opened = Session::open(&path)?;
    assert_eq!(render(&opened)?, render(&s)?);
    for (a, b) in opened.tracks.iter().zip(&s.tracks) {
        assert_eq!(a.lane, b.lane);
        assert_eq!(a.bank.len(), b.bank.len());
        for (a, b) in a.bank.iter().zip(&b.bank) {
            assert!(*a.wave()? == *b.wave()?);
        }
    }
    // Shared samples are stored once and shared again.
    assert!(Arc::ptr_eq(
        &opened.tracks[0].bank[1],
        &opened.tracks[2].bank[1]
    ));
    assert!(Arc::ptr_eq(
        &opened.tracks[0].bank[1],
        &opened.tracks[1].bank[0]
    ));
    // A changed instrument still finds them after reopening.
    let mut again = opened.clone();
    let mut seq = again.tracks[0].sequence()?;
    seq.patch.as_mut().unwrap().set("play.tune", 5.);
    again.resequence(0, seq, session::Voice::Sine, 25)?;
    // Damage is refused: a sample cut off, missing, or out of range.
    let bytes = std::fs::read(&path)?;
    let bad = dir.path().join("bad.tcs");
    std::fs::write(&bad, &bytes[..bytes.len() - 100])?;
    assert!(Session::open(&bad).is_err());
    let damage: [fn(&mut Session); 4] = [
        |s| drop(s.tracks[0].bank.pop()),
        |s| {
            let q = s.tracks[0].lane.sequence.as_mut().unwrap();
            q.patch.as_mut().unwrap().zones[0].end = 30_001;
        },
        |s| {
            let q = s.tracks[0].lane.sequence.as_mut().unwrap();
            q.patch = None;
        },
        |s| {
            let q = s.tracks[0].lane.sequence.as_mut().unwrap();
            q.instrument = session::Instrument::Synth;
        },
    ];
    for (i, damage) in damage.into_iter().enumerate() {
        let mut bad = s.clone();
        damage(&mut bad);
        let path = dir.path().join(format!("bad{i}.tcs"));
        bad.save(&path, false)?;
        assert!(Session::open(&path).is_err(), "case {i}");
    }
    Ok(())
}

#[test]
fn long_samples_play_from_their_file() -> Result<()> {
    // Two minutes, past the length that is copied into memory.
    let frames = RATE as usize * 120;
    let data: Vec<f32> = (0..frames * 2)
        .map(|i| (i % 9_601) as f32 / 20_000.)
        .collect();
    let sample = bank::keep(&data)?;
    let wave = sample.wave()?;
    assert!(matches!(wave, crate::audio::instruments::Wave::File(_)));
    assert!(wave[..] == data[..]);
    assert!(sample.live()?[..] == data[..]);
    let mut seq = Sequence::new(120, 2);
    seq.notes = vec![note(0, 60, BAR * 2, 127)];
    let mut patch = Patch::new(Kind::Sampler);
    let mut zone = Zone::new("Long".into(), 0, frames as u64, 60);
    zone.start = RATE as u64 * 100;
    patch.zones = vec![zone];
    seq.play_with(patch);
    let t = instrument_track("Long".into(), seq, 0, vec![sample])?;
    let x = session::sequence::read_frames(&t.media.path, 2_000, 1_000)?;
    let from = (RATE as usize * 100 + 2_000) * 2;
    assert!(apart(&x, &data[from..from + 2_000]) < 1e-4);
    Ok(())
}

#[test]
fn older_instruments_change_into_new_ones_and_back() -> Result<()> {
    let mut s = Session::default();
    s.tracks.push(session::synth(
        120,
        vec![(0, 48, 90), (4, 60, 80)],
        session::Voice::Saw,
        0,
    )?);
    let old = render(&s)?;
    let first = s.clone();
    let mut seq = s.tracks[0].sequence()?;
    let plain = seq.clone();
    seq.play_with(factory(Kind::Organ).swap_remove(1));
    s.reinstrument(0, seq.clone(), vec![])?;
    assert_eq!(s.tracks[0].sequence()?, seq);
    assert!(render(&s)? != old);
    s.reinstrument(0, plain, vec![])?;
    let back = render(&s)?;
    assert!(apart(&back, &old) < 0.6 && s.tracks[0].bank.is_empty());
    assert_eq!(render(&first)?, old);
    // Too many long notes are refused before anything changes.
    let mut wall = Sequence::new(30, 1024);
    wall.play_with(factory(Kind::Polysynth).swap_remove(0));
    wall.notes = (0..64).map(|k| note(0, 30 + k, BAR * 1024, 90)).collect();
    let lane = s.tracks[0].lane.clone();
    assert!(s.reinstrument(0, wall, vec![]).is_err());
    assert_eq!(s.tracks[0].lane, lane);
    Ok(())
}

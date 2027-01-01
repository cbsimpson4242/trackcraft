// SPDX-License-Identifier: GPL-3.0-or-later
//! A project that changes its rate, and what comes into one from others.
use super::*;
use crate::session::{
    catalog::inside::{Goal, Part},
    folders::Place,
    sequence,
};
use std::fs;

/// A file with a tone at some rate, as a project at `own` takes it in.
fn file(hz: u32, own: Rate, pitch: f32) -> Result<Track> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("Tone.wav");
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: hz,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut to = hound::WavWriter::create(&path, spec)?;
    for i in 0..hz {
        to.write_sample((i as f32 * pitch / hz as f32 * std::f32::consts::TAU).xsin() * 0.3)?;
    }
    to.finalize()?;
    let (mut all, _) = session::decode::tracks(&path, Default::default(), own, &Default::default())?;
    all[0].lane.volume = 1.;
    Ok(all.remove(0))
}
/// Two tracks, one with a clip that begins later and one in the launcher.
fn piece(own: Rate) -> Result<Session> {
    let mut s = Session {
        tracks: vec![file(own.hz(), own, 440.)?, file(44_100, own, 300.)?],
        master: 1.,
        ..Session::default()
    };
    let c = &mut s.tracks[1].lane.clips[0];
    (c.start, c.offset, c.len) = (10_007, 1_003, 30_011);
    let c = s.tracks[0].lane.clips[0].clone();
    s.put_slot(0, 0, Some(c))?;
    s.run_at(own);
    Ok(s)
}

/// Whatever comes from a project at another rate sounds here as that project
/// would sound at this one.
#[test]
fn parts_of_a_project_at_another_rate_take_on_that_of_this_one() -> Result<()> {
    let dir = tempfile::tempdir()?;
    for (from, to) in [(0, 3), (3, 0), (1, 0), (5, 1), (0, 1)] {
        let (from, to) = (Rate::ALL[from], Rate::ALL[to]);
        // Out of its file, as parts are brought.
        let path = dir.path().join(format!("{}-{}.tcs", from.hz(), to.hz()));
        piece(from)?.save(&path, false)?;
        let other = Session::open(&path)?;
        assert_eq!(other.chosen, from);
        let want = excerpt(&at(other.clone(), to).at_own(), 0, usize::MAX)?;
        let mut s = Session {
            master: 1.,
            ..Session::default()
        };
        s.run_at(to);
        let goal = Goal {
            place: Place { folder: 0, index: 0 },
            at: 0,
            track: None,
            slot: None,
            scene: 0,
        };
        s.bring(&other, &[Part::Track(0), Part::Track(1)], &[], goal)?;
        assert_eq!(s.chosen, to);
        for (t, old) in s.tracks.iter().zip(&other.tracks) {
            assert_eq!(t.lane.clips, old.lane.clips);
            assert_eq!(t.lane.slots, old.lane.slots);
        }
        let got = excerpt(&s.at_own(), 0, usize::MAX)?;
        assert!(got == want, "{} into {}", from.name(), to.name());
        assert!(got.iter().any(|x| x.abs() > 0.1));
        // And it stays so in the file of this one.
        let path = dir.path().join("here.tcs");
        s.save(&path, true)?;
        assert!(excerpt(&Session::open(&path)?.at_own(), 0, usize::MAX)? == want);
    }
    Ok(())
}
/// Back at the first rate it is the same file and the same sound, wherever it
/// was in between, and every rate gives the same as it did the first time.
#[test]
fn any_way_through_the_rates_leads_back() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let read = |s: &Session| -> Result<Vec<u8>> {
        let path = dir.path().join("song.tcs");
        s.save(&path, true)?;
        Ok(fs::read(&path)?)
    };
    let first = Rate::ALL[0];
    let s = piece(first)?;
    let bytes = read(&s)?;
    let heard = |own: Rate| excerpt(&at(s.clone(), own).at_own(), 0, usize::MAX);
    let once = Rate::ALL.map(|r| heard(r).unwrap());
    let mut walks = s.clone();
    for i in [3, 1, 5, 2, 4, 1, 0, 5, 0] {
        walks.run_at(Rate::ALL[i]);
        assert!(excerpt(&walks.at_own(), 0, usize::MAX)? == once[i]);
        walks = {
            let path = dir.path().join("walk.tcs");
            walks.save(&path, true)?;
            Session::open(&path)?
        };
    }
    assert!(read(&walks)? == bytes);
    Ok(())
}
/// What has no frames of its own at a rate is counted for the footer.
#[test]
fn tracks_whose_audio_is_converted_are_counted() -> Result<()> {
    let mut s = piece(Rate::ALL[0])?;
    let mut count = |i: usize| {
        s.run_at(Rate::ALL[i]);
        s.converted()
    };
    // Both files have 44.1 kHz. Those of the timeline are there in any case.
    assert_eq!([0, 1, 2, 3].map(&mut count), [0, 0, 2, 2]);
    // Notes are worked out anew, and what is empty has nothing to convert.
    let mut s = piece(Rate::ALL[3])?;
    s.tracks.push(sequence::sequence_track("Keys".into(), sequence::Sequence::new(120, 1), session::Voice::Saw, 0, &[])?);
    assert_eq!(s.converted(), 1);
    s.tracks[1].lane.clips.clear();
    assert_eq!(s.converted(), 0);
    Ok(())
}
/// The files of a song's tracks have its rate, are as long as the mix and add
/// up to it.
#[test]
fn stems_have_the_rate_of_the_project_and_add_up() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let read = |path: &Path| -> Result<(u32, Vec<f32>)> {
        let mut file = session::decode::open(path)?.context("no audio")?;
        let mut got = vec![];
        while file.read(&mut got)? > 0 {}
        Ok((file.info().rate, got))
    };
    for own in Rate::ALL {
        let s = piece(own)?;
        let spec = mastering::Spec {
            format: mastering::Format::Wav,
            rate: own.hz(),
            bits: 32,
            ..Default::default()
        };
        let opts = mastering::Options { spec, ..Default::default() };
        let mix = dir.path().join(format!("{}.wav", own.hz()));
        mastering::render(&s, &mix, opts, &Default::default())?;
        let folder = dir.path().join(format!("{}.stems", own.hz()));
        stems::render(&s, &folder, opts, &Default::default())?;
        let (_, mix) = read(&mix)?;
        let mut sum = vec![0f32; mix.len()];
        let mut files = 0;
        for entry in fs::read_dir(&folder)? {
            let (rate, pcm) = read(&entry?.path())?;
            assert_eq!((rate, pcm.len()), (own.hz(), mix.len()));
            sum.iter_mut().zip(pcm).for_each(|(a, b)| *a += b);
            files += 1;
        }
        assert_eq!(files, 2);
        let far = sum.iter().zip(&mix).map(|(a, b)| (a - b).abs());
        assert!(far.fold(0., f32::max) < 1e-6, "{}", own.name());
    }
    Ok(())
}

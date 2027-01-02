// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::audio::exact::Exact;
use hound::{SampleFormat, WavSpec, WavWriter};
use std::{f64::consts::TAU, fs};

fn rate(hz: u32) -> Rate {
    Rate::ALL.into_iter().find(|r| r.hz() == hz).unwrap()
}
/// A tone in both channels, the right one half as loud.
fn tone(hz: f64, at: f64) -> [f32; 2] {
    let y = (TAU * hz * at).xsin() as f32 * 0.5;
    [y, y / 2.]
}
/// A file with that at some rate, as a project at `own` takes it in.
fn import(hz: u32, seconds: f64, own: Rate) -> Result<(Track, Vec<f32>)> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("tone.wav");
    let spec = WavSpec {
        channels: 2,
        sample_rate: hz,
        bits_per_sample: 32,
        sample_format: SampleFormat::Float,
    };
    let mut wav = WavWriter::create(&path, spec)?;
    let mut all = vec![];
    for i in 0..(f64::from(hz) * seconds) as usize {
        all.extend(tone(441., i as f64 / f64::from(hz)));
    }
    all.iter().try_for_each(|x| wav.write_sample(*x))?;
    wav.finalize()?;
    let (mut t, _) = decode::tracks(&path, Default::default(), own, &Default::default())?;
    Ok((t.remove(0), all))
}
fn all_of(m: &Media, own: Rate) -> Result<Vec<f32>> {
    let mut out = vec![0.; own.long(m.frames) as usize * 2];
    m.reader_at(own)?.read(0, &mut out)?;
    Ok(out)
}
/// The largest difference from the tone away from the ends of the audio.
fn off(all: &[f32], own: Rate) -> f32 {
    let n = all.len() / 2;
    let edge = own.of(2_000);
    let wrong = (edge..n - edge).map(|i| {
        let want = tone(441., i as f64 / own.f64());
        (all[i * 2] - want[0]).abs().max((all[i * 2 + 1] - want[1]).abs())
    });
    wrong.fold(0., f32::max)
}

#[test]
fn a_file_at_the_rate_of_the_project_is_heard_frame_for_frame() -> Result<()> {
    for hz in [44_100, 88_200, 96_000, 176_400, 192_000] {
        let own = rate(hz);
        let (t, want) = import(hz, 0.5, own)?;
        let got = all_of(&t.media, own)?;
        let n = want.len().min(got.len());
        assert!(want.len().abs_diff(got.len()) <= 4, "{hz}");
        assert!(got[..n] == want[..n], "{hz}");
        // A project at the rate of files has nothing beside its audio.
        assert!(import(hz, 0.1, Rate::FILE)?.0.media.layout.fine.is_empty());
    }
    Ok(())
}
#[test]
fn audio_of_any_rate_is_the_same_sound_at_every_other() -> Result<()> {
    for from in [22_050, 44_100, 48_000, 96_000, 192_000] {
        for own in Rate::ALL {
            let (t, _) = import(from, 0.5, own)?;
            let far = off(&all_of(&t.media, own)?, own);
            assert!(far < 2e-5, "{from} at {}: {far}", own.name());
        }
    }
    Ok(())
}
#[test]
fn what_is_converted_does_not_depend_on_who_reads() -> Result<()> {
    for (from, own) in [(48_000, rate(44_100)), (44_100, rate(96_000)), (96_000, rate(88_200))] {
        let (t, _) = import(from, 0.6, own)?;
        let whole = all_of(&t.media, own)?;
        let (t, _) = import(from, 0.6, own)?;
        // From behind, in pieces of no particular length, by two at once.
        let frames = whole.len() as u64 / 2;
        std::thread::scope(|s| {
            let work = |step: u64| {
                let (m, whole) = (&t.media, &whole);
                s.spawn(move || -> Result<()> {
                    let mut reader = m.reader_at(own)?;
                    let mut end = frames;
                    while end > 0 {
                        let at = end.saturating_sub(step);
                        let mut part = vec![0.; (end - at) as usize * 2];
                        reader.read(at, &mut part)?;
                        assert!(part == whole[at as usize * 2..end as usize * 2]);
                        end = at;
                    }
                    Ok(())
                })
            };
            let all = [work(997), work(5_003)];
            all.into_iter().try_for_each(|t| t.join().unwrap())
        })?;
        // Whatever is ready beforehand is the same as well.
        let (t, _) = import(from, 0.6, own)?;
        t.media.warm(own, (0, t.media.frames), &|| false)?;
        let cache = t.media.cache(own)?;
        assert!((0..frames.div_ceil(BLOCK)).all(|b| cache.at(b).is_some()));
        assert!(all_of(&t.media, own)? == whole);
    }
    Ok(())
}
#[test]
fn a_project_keeps_what_its_audio_was_made_of() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("song.tcs");
    let own = rate(96_000);
    let (mut t, _) = import(96_000, 0.7, own)?;
    // Only the middle of it is in the song, and some of another file.
    let more = import(44_100, 0.3, own)?.0;
    let joined = decode::join("Both".into(), &[t.media.clone(), more.media.clone()], &Default::default())?;
    t.lane.name = "One".into();
    let mut s = Session {
        tracks: vec![t, joined],
        ..Session::default()
    };
    s.run_at(own);
    let want = s.tracks.iter().map(|t| all_of(&t.media, own));
    let want = want.collect::<Result<Vec<_>>>()?;
    s.save(&path, false)?;
    let mut back = Session::open(&path)?;
    assert_eq!(back.chosen, own);
    for (t, want) in back.tracks.iter().zip(&want) {
        assert!(all_of(&t.media, own)? == *want);
    }
    // Saved again it is the same file.
    let other = dir.path().join("again.tcs");
    back.save(&other, false)?;
    assert!(fs::read(&path)? == fs::read(&other)?);
    // Without originals nothing is said of them, and nothing of the rate.
    for t in &mut back.tracks {
        Arc::get_mut(&mut t.media).context("shared")?.layout.fine.clear();
    }
    back.run_at(Rate::FILE);
    let plain = serde_json::to_string(&back.manifest().0)?;
    assert!(!plain.contains("originals") && !plain.contains("\"rate\":96000"));
    Ok(())
}
#[test]
fn audio_that_is_added_leaves_the_rest_converted() -> Result<()> {
    let own = rate(44_100);
    let (t, _) = import(48_000, 1., own)?;
    let whole = all_of(&t.media, own)?;
    let old = t.media.clone();
    let mut build = Build::new(&old, old.frames);
    build.reserve(10_000)?.rest()?;
    let new = build.finish()?;
    let kept = new.cache(own)?;
    let known = |c: &Cache| c.blocks.iter().filter(|b| b.load(Relaxed) > 0).count();
    let before = known(&*old.cache(own)?);
    assert!(known(&kept) + 2 >= before && known(&kept) > 0, "{} of {before}", known(&kept));
    let got = all_of(&new, own)?;
    let n = whole.len() - own.of(4_000) * 2;
    assert!(got[..n] == whole[..n]);
    assert!(got[whole.len() + own.of(4_000) * 2..].iter().all(|x| *x == 0.));
    Ok(())
}
/// Takes that lay on tracks of their own share one now. Each goes on being heard
/// from the frames that it was made of.
#[test]
fn takes_that_come_to_share_a_track_keep_what_they_were_made_of() -> Result<()> {
    use crate::audio::tests::render;
    for hz in [44_100, 96_000] {
        let own = rate(hz);
        let mut tracks = vec![import(hz, 0.7, own)?.0, import(hz, 0.71, own)?.0];
        for (k, t) in tracks.iter_mut().enumerate() {
            t.lane.name = format!("Take {k}");
            t.lane.comp_group = 1;
            let whole = t.lane.clips.remove(0);
            let cut = 12_345;
            let parts = [(0, cut), (cut, whole.len - cut)];
            t.lane.clips.extend(parts.iter().enumerate().map(|(j, (at, len))| Clip {
                start: whole.start + at,
                offset: whole.offset + at,
                len: *len,
                silent: j == k,
                ..whole.clone()
            }));
        }
        let mut s = Session { tracks, ..Session::default() };
        s.run_at(own);
        let want = render(&s.at_own())?;
        let said = s.bring_up_to_date();
        assert!(said.kept.is_empty() && s.tracks.len() == 1, "{said:?}");
        assert_eq!(s.tracks[0].media.layout.fine.len(), 2, "{hz}");
        let got = render(&s.at_own())?;
        assert!(got == want, "another sound at {hz}");
    }
    Ok(())
}

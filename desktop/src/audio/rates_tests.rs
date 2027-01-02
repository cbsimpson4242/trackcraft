// SPDX-License-Identifier: GPL-3.0-or-later
//! The engine at every rate that a project can have. What the tests for the rate
//! of files say of a song has to hold at the others as well.
use super::{
    exact::Exact,
    graph_tests::{assert_same, song, union},
    tests::excerpt,
    *,
};
use session::{Clip, Rate, Track};

mod change;
mod measure;

/// Without optimization there is only time for a few of them.
const SLOW: bool = cfg!(debug_assertions);
/// Those with another way of working things out than the rate of files.
const OTHERS: [usize; 5] = [0, 2, 3, 4, 5];

fn at(mut s: Session, own: Rate) -> Session {
    s.run_at(own);
    s
}
/// A track with this in both channels.
fn sound(frames: u32, f: impl Fn(u32) -> f32) -> Result<Track> {
    let mut t = session::create("Sound".into(), |w| {
        (0..frames).try_for_each(|n| {
            w.write_sample(f(n))?;
            Ok(w.write_sample(f(n))?)
        })
    })?;
    t.lane.volume = 1.;
    Ok(t)
}
fn alone(t: Track) -> Session {
    Session {
        tracks: vec![t],
        master: 1.,
        ..Session::default()
    }
}
fn left(pcm: &[f32]) -> Vec<f32> {
    pcm.chunks_exact(2).map(|f| f[0]).collect()
}

#[test]
fn random_songs_are_the_same_on_any_number_of_threads_at_every_rate() -> Result<()> {
    let mut heard = 0;
    for (i, own) in OTHERS.map(|i| Rate::ALL[i]).into_iter().enumerate() {
        for seed in 0..if SLOW { 1 } else { 6 } {
            let seed = 700 + i as u64 * 10 + seed;
            let s = at(song(seed)?, own);
            let frames = own.of(if SLOW { 6_000 } else { 40_000 });
            heard += usize::from(assert_same(&s.at_own(), seed, frames, 1)?);
        }
    }
    assert!(heard > 3, "only {heard} of them can be heard");
    Ok(())
}
#[test]
fn songs_with_everything_play_as_they_are_exported_at_every_rate() -> Result<()> {
    let _dir = plugins::tests::setup();
    for (i, own) in OTHERS.map(|i| Rate::ALL[i]).into_iter().enumerate() {
        if SLOW && i > 0 {
            break;
        }
        let s = at(union::whole(i)?, own);
        let s = union::export_and_return(&s, i)?;
        assert_eq!(s.chosen, own);
        if !SLOW {
            union::heard_live(&s, i)?;
        }
    }
    Ok(())
}
/// The frames of an export are those of the mix, with nothing in between.
#[test]
fn a_file_at_the_rate_of_the_project_is_not_converted() -> Result<()> {
    let dir = tempfile::tempdir()?;
    for own in Rate::ALL {
        let t = sound(30_000, |n| ((n as f32 * 0.05).xsin() + (n as f32 * 0.9).xsin()) * 0.3)?;
        let s = at(alone(t), own);
        let want = excerpt(&s.at_own(), 0, usize::MAX)?;
        let path = dir.path().join(format!("{}.wav", own.hz()));
        let spec = mastering::Spec {
            format: mastering::Format::Wav,
            rate: own.hz(),
            bits: 32,
            ..Default::default()
        };
        let opts = mastering::Options { spec, ..Default::default() };
        mastering::render(&s, &path, opts, &Default::default())?;
        let mut file = session::decode::open(&path)?.context("no audio")?;
        assert_eq!(file.info().rate, own.hz());
        let mut got = vec![];
        while file.read(&mut got)? > 0 {}
        assert_eq!(got.len(), own.long(30_000) as usize * 2, "{}", own.name());
        assert!(got[..] == want[..got.len()], "{}", own.name());
    }
    Ok(())
}
/// Every clip begins on the frame that is nearest to its place, however many
/// there are ahead of it.
#[test]
fn clips_begin_on_the_nearest_frame_and_never_drift() -> Result<()> {
    let mut t = sound(400, |n| if n == 100 { 0.8 } else { 0. })?;
    let starts: Vec<u64> = (0..200).map(|i| i * 1_237 + i % 7).collect();
    t.lane.clips = starts
        .iter()
        .map(|&start| Clip {
            start,
            len: 400,
            ..Clip::default()
        })
        .collect();
    let s = alone(t);
    for own in Rate::ALL {
        let s = at(s.clone(), own);
        let pcm = left(&excerpt(&s.at_own(), 0, usize::MAX)?);
        for &start in &starts {
            // A source is laid from the frame nearest to its first one.
            let place = (own.long(start) + own.long(100)) as usize;
            let around = place - 20..place + 20;
            let top = around.max_by(|a, b| pcm[*a].total_cmp(&pcm[*b])).unwrap();
            assert_eq!(top, place, "{start} at {}", own.name());
        }
    }
    Ok(())
}
/// Two halves of a clip are the clip, to the bit, and so are its rounds.
#[test]
fn a_cut_is_not_heard_at_any_rate() -> Result<()> {
    let t = sound(48_000, |n| (n as f32 * 0.031).xsin() * 0.5)?;
    let whole = alone(t);
    for own in Rate::ALL {
        let want = excerpt(&at(whole.clone(), own).at_own(), 0, usize::MAX)?;
        for cut in [1, 7_777, 12_001, 47_990] {
            let mut s = whole.clone();
            let c = s.tracks[0].lane.clips[0].clone();
            let two = Clip {
                start: cut,
                offset: cut,
                len: c.len - cut,
                ..c.clone()
            };
            s.tracks[0].lane.clips = vec![Clip { len: cut, ..c }, two];
            let got = excerpt(&at(s, own).at_own(), 0, usize::MAX)?;
            assert!(got == want, "cut at {cut} at {}", own.name());
        }
    }
    Ok(())
}
/// A curve is where it was drawn, at every rate, within a control tick.
#[test]
fn a_drawn_volume_is_the_same_at_every_rate() -> Result<()> {
    let mut t = sound(96_000, |_| 0.5)?;
    t.lane.automation = vec![(0, 0.), (24_000, 1.), (48_000, 0.25), (90_000, 0.75)];
    let s = alone(t);
    let base = left(&excerpt(&s, 0, usize::MAX)?);
    for own in Rate::ALL {
        let got = left(&excerpt(&at(s.clone(), own).at_own(), 0, usize::MAX)?);
        let far = (2_000..94_000).step_by(37).map(|i| {
            let there = own.long(i as u64) as usize;
            (got[there] - base[i]).abs()
        });
        let far = far.fold(0., f32::max);
        // The steepest part moves by so much within sixteen frames at 44.1 kHz.
        assert!(far < 0.5 * 18. / 24_000. + 1e-4, "{far} at {}", own.name());
    }
    Ok(())
}

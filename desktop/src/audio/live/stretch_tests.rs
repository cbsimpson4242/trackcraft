// SPDX-License-Identifier: GPL-3.0-or-later
//! Stretched sound in the live part while it is still being written: the scout
//! makes it, and the callback plays the very same frames.
use super::{memory, *};
use crate::{
    audio::{simulated::Output, takes::Roll, Frame, Playback, BLEND},
    session::{
        elastic::Edit,
        stretch::{Hold, Mode, Progress},
        tempo::{self, parts, Point},
        Rate,
    },
};
use anyhow::{Context, Result};

/// Two tracks of a falling tone with hits, in clips that follow the tempo.
fn song(mode: Mode) -> Result<Session> {
    use crate::audio::exact::Exact;
    let mut s = Session {
        master: 0.5,
        ..Session::default()
    };
    for k in 0..2 {
        let track = crate::session::create(format!("Hits {k}"), |w| {
            for n in 0..144_000u32 {
                let t = (n % 24_000) as f32;
                let hum = (n as f32 * (0.02 + k as f32 * 0.007)).xsin() * 0.1;
                let x = 0.5 * (-t / 400.).xexp() * (t * 0.31).xsin() + hum;
                w.write_sample(x)?;
                w.write_sample(x * 0.7)?;
            }
            Ok(())
        })?;
        s.tracks.push(track);
        s.elastic(k, 0, Edit::Mode(mode))?;
        s.elastic(k, 0, Edit::Fit(6.))?;
    }
    Ok(s)
}
/// The same at a tempo that jumps and glides, written at once or later.
fn faster(s: &Session, progress: &Progress) -> Result<Session> {
    let mut s = s.clone();
    let point = |beat: f64, bpm: f64, ramp| Point {
        at: parts(beat),
        bpm: bpm.into(),
        ramp,
    };
    let all = [point(0., 104., true), point(3., 133., false), point(4.5, 96., false)];
    let meters = s.meters();
    s.retime(&all, &meters)?;
    s.refit(progress)?;
    Ok(s)
}
fn modes() -> impl Iterator<Item = Mode> {
    let few = |m: &Mode| *m != Mode::Mix && (!cfg!(debug_assertions) || *m == Mode::Stretch);
    Mode::ALL.into_iter().filter(few)
}
/// So many frames from a device with blocks of this length, which asks for no
/// memory and finds all that it reads.
fn hear(out: &mut Output, block: usize, frames: usize) -> Vec<Frame> {
    let mut all = vec![];
    while all.len() < frames {
        // However busy the machine is, it has its usual time.
        out.settle();
        let asked = memory::asked();
        all.extend(out.frames(block));
        assert_eq!(memory::asked(), asked, "the callback asked for memory");
    }
    assert_eq!(out.front().map_or(0, |f| f.missed()), 0, "a page was not there");
    all
}
fn same(what: &str, a: &[Frame], b: &[Frame]) {
    let bits = |f: &Frame| f.map(f32::to_bits);
    let at = (0..a.len().min(b.len())).find(|i| bits(&a[*i]) != bits(&b[*i]));
    if let Some(at) = at {
        let apart = |i: &usize| (a[*i][0] - b[*i][0]).abs();
        let most = (0..a.len().min(b.len())).map(|i| apart(&i)).fold(0., f32::max);
        let last = (at..a.len().min(b.len())).rfind(|i| bits(&a[*i]) != bits(&b[*i]));
        panic!("{what}: another sound from frame {at} to {last:?}, {most} apart");
    }
    assert!(a.iter().any(|x| x[0].abs() > 0.05), "{what} is silent");
}
fn live(tracks: &[usize]) -> Roll {
    Roll {
        live: tracks.to_vec(),
        ..Roll::default()
    }
}

#[test]
fn a_live_track_plays_stretched_sound_that_is_not_written_yet() -> Result<()> {
    modes().try_for_each(|mode| plays_stretched(mode, Rate::FILE))
}
/// At another rate the scout converts it as well.
#[test]
fn it_plays_stretched_sound_at_other_rates() -> Result<()> {
    let all = OTHERS.into_iter().flat_map(|rate| modes().take(2).map(move |m| (m, rate)));
    all.into_iter().try_for_each(|(mode, rate)| plays_stretched(mode, rate))
}
fn plays_stretched(mode: Mode, chosen: Rate) -> Result<()> {
    let _hold = Hold::new();
    let mut s = song(mode)?;
    s.chosen = chosen;
    let now = faster(&s, &Progress::default())?;
    let later = faster(&s, &Progress::later())?;
    let hz = chosen.hz();
    for (block, from) in [(256, 0), (192, 30_000)] {
        let run = |s: &Session, roll: Roll| -> Result<Vec<Frame>> {
            let (_p, mut out) = Playback::simulated_roll(s, from, false, hz, None, roll)?;
            Ok(hear(&mut out, block, 90_000))
        };
        let want = run(&now, Roll::default())?;
        same(&format!("{mode:?} whole from {from}"), &want, &run(&later, Roll::default())?);
        for tracks in [&[0][..], &[1], &[0, 1]] {
            let what = format!("{mode:?}, {tracks:?} from {from}");
            same(&format!("{what}, written"), &want, &run(&now, live(tracks))?);
            same(&what, &want, &run(&later, live(tracks))?);
        }
        assert!(later.tracks.iter().all(|t| t.media.pending()), "{mode:?}");
    }
    Ok(())
}

/// A track gets live while its clip plays, and stays so over an edit.
#[test]
fn the_scout_takes_over_what_makes_stretched_sound() -> Result<()> {
    modes().try_for_each(|mode| takes_over(mode, Rate::FILE))
}
#[test]
fn it_takes_over_what_converts_it_at_another_rate() -> Result<()> {
    modes().take(2).try_for_each(|mode| takes_over(mode, Rate::ALL[0]))
}
fn takes_over(mode: Mode, chosen: Rate) -> Result<()> {
    let _hold = Hold::new();
    let mut s = song(mode)?;
    s.chosen = chosen;
    let now = faster(&s, &Progress::default())?;
    let later = faster(&s, &Progress::later())?;
    let hz = chosen.hz();
    let run = |s: &Session, played: [&[usize]; 2]| -> Result<Vec<Frame>> {
        let (p, mut out) = Playback::simulated_roll(s, 0, false, hz, None, Roll::default())?;
        let mut all = hear(&mut out, 256, 20_000);
        for played in played {
            assert!(p.replace_live(s, false, played)?);
            all.extend(hear(&mut out, 256, 30_000));
        }
        Ok(all)
    };
    let want = run(&now, [&[], &[]])?;
    same(&format!("{mode:?} whole"), &want, &run(&later, [&[], &[]])?);
    same(&format!("{mode:?}, written"), &want, &run(&now, [&[0], &[0]])?);
    same(&format!("{mode:?}"), &want, &run(&later, [&[0], &[0]])?);
    same(&format!("{mode:?}, both"), &want, &run(&later, [&[1], &[0, 1]])?);
    Ok(())
}

/// Another tempo while a clip of a live track plays that was launched. It goes
/// on in the new song, and the windows hear of it once.
#[test]
fn what_was_launched_on_a_live_track_goes_on_at_another_tempo() -> Result<()> {
    let _hold = Hold::new();
    for mode in modes().take(2) {
        let mut s = song(mode)?;
        for t in &mut s.tracks {
            let mut clip = t.lane.clips[0].clone();
            clip.set_cue(|c| c.looped = true);
            t.lane.slots = Some(vec![Some(clip)]);
            t.lane.clips[0].silent = true;
        }
        let now = faster(&s, &Progress::default())?;
        let later = faster(&s, &Progress::later())?;
        let (hz, count) = (s.rate.hz(), 30_208);
        let to = tempo::frame(&later.sections(), count as f64 / 24_000.);
        let run = |next: &Session, tracks: &[usize]| -> Result<(Vec<Frame>, usize)> {
            let opening = Some((None, 0));
            let (mut p, mut out) =
                Playback::simulated_roll(&s, 0, false, hz, opening, live(tracks))?;
            let mut all = hear(&mut out, 256, 20_224);
            let at = (count - BLEND) as f64;
            let b = p.hand_over(next, to - BLEND, false, None, live(tracks), at)?;
            let b = b.context("nothing followed")?;
            all.extend(hear(&mut out, 256, 60_000));
            let told = b.feedback.waiting().iter().count();
            Ok((all, told))
        };
        let (want, told) = run(&now, &[])?;
        for tracks in [&[][..], &[0], &[0, 1]] {
            let what = format!("{mode:?}, {tracks:?}");
            let (got, again) = run(&later, tracks)?;
            same(&what, &run(&now, tracks)?.0, &got);
            // What is played live goes over in a way of its own.
            let (from, to) = ((count - BLEND) as usize, count as usize);
            same(&what, &want[..from], &got[..from]);
            same(&what, &want[to..], &got[to..]);
            assert_eq!(told, again, "{mode:?}, {tracks:?}");
        }
    }
    Ok(())
}

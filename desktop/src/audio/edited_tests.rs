// SPDX-License-Identifier: GPL-3.0-or-later
//! Clips that are edited in the arrangement while they play. What is edited
//! goes over in a moment, and all else plays on to the bit.
use super::{reshape_tests::steepest, *};
use crate::session::{level::Level, Rate};

pub(super) const SONG: u64 = 192_000;
/// Blocks before the edit, and behind it.
const PARTS: usize = 20;
type Change = (&'static str, bool, fn(&mut Session) -> Result<()>);

/// Two held sounds, so that any seam would be heard.
pub(super) fn song(rate: Rate) -> Result<Session> {
    let mut s = Session {
        master: 1.,
        chosen: rate,
        ..Session::default()
    };
    for (name, hz) in [("One", 220.), ("Two", 331.)] {
        let mut t = session::create(name.into(), |w| {
            for i in 0..SONG {
                let turn = i as f64 * hz * std::f64::consts::TAU / RATE as f64;
                // Louder from one end to the other, so that no two places are
                // alike.
                let x = (turn.sin() * (0.2 + 0.2 * i as f64 / SONG as f64)) as f32;
                w.write_sample(x)?;
                w.write_sample(x * 0.5)?;
            }
            Ok(())
        })?;
        t.lane.volume = 1.;
        s.tracks.push(t);
    }
    Ok(s)
}
fn clips(s: &mut Session) -> &mut Vec<session::Clip> {
    &mut s.tracks[0].lane.clips
}
fn play(graph: &mut Graph, out: &mut Vec<f32>) -> Result<()> {
    let mut buf = [[0.; 2]; BLOCK];
    for _ in 0..PARTS {
        let n = graph.block(&mut buf)?;
        out.extend(buf[..n].iter().flatten());
    }
    Ok(())
}
fn from(s: &Session, at: u64) -> Result<Vec<f32>> {
    let mut out = vec![];
    play(&mut Graph::new(&s.at_own(), at, false)?, &mut out)?;
    Ok(out)
}
/// What is heard from the change on, with the steepest step around it.
fn across(a: &Session, b: &Session, at: u64) -> Result<(Vec<f32>, f32)> {
    let mut graph = Graph::new(&a.at_own(), at, false)?;
    let mut out = vec![];
    play(&mut graph, &mut out)?;
    let mut next = Graph::new(&b.at_own(), 0, false)?;
    next.adopt(&mut graph);
    let place = next.cursor.seek(graph.cursor.position());
    place.map_err(|_| anyhow!("Lost the place"))?;
    drop(graph);
    let seam = out.len();
    play(&mut next, &mut out)?;
    let step = steepest(&out[seam - 200..seam + 800]);
    Ok((out.split_off(seam), step))
}

/// Each with whether it is heard where the song is.
const CHANGES: [Change; 12] = [
    ("moved by half a turn", true, |s| {
        clips(s)[0].start += 109;
        Ok(())
    }),
    ("moved far", true, |s| {
        clips(s)[0].start += 30_000;
        Ok(())
    }),
    ("slipped", true, |s| {
        clips(s)[0].offset += 109;
        clips(s)[0].len -= 109;
        Ok(())
    }),
    ("muted", true, |s| {
        clips(s)[0].silent = true;
        Ok(())
    }),
    ("deleted", true, |s| {
        clips(s).clear();
        Ok(())
    }),
    ("doubled", true, |s| {
        let more = clips(s)[0].clone();
        clips(s).push(more);
        Ok(())
    }),
    ("turned down", true, |s| {
        clips(s)[0].level = Level { gain: 0.25, ..Level::default() };
        Ok(())
    }),
    ("cut short before the place", true, |s| {
        clips(s)[0].len = 50_000;
        Ok(())
    }),
    ("faded in over the place", true, |s| {
        clips(s)[0].fade_in = Some((0, 150_000));
        Ok(())
    }),
    ("cut short behind it", false, |s| {
        clips(s)[0].len = 150_000;
        Ok(())
    }),
    ("split somewhere else", false, |s| {
        let mut next = clips(s)[0].clone();
        clips(s)[0].len = 30_000;
        (next.start, next.offset, next.len) = (30_000, 30_000, SONG - 30_000);
        clips(s).push(next);
        Ok(())
    }),
    ("faded out at its end", false, |s| {
        clips(s)[0].fade_out = Some((180_000, SONG));
        Ok(())
    }),
];

#[test]
fn clips_are_edited_while_they_play_without_a_click() -> Result<()> {
    for hz in [RATE, 96_000, 44_100] {
        let rate = Rate::try_from(hz).map_err(|e| anyhow!(e))?;
        let a = song(rate)?;
        // Somewhere in the song, where neither sound is at zero.
        let at = rate.long(70_003);
        let still = across(&a, &a, at)?;
        let own = still.1;
        let blend = rate.long(session::launcher::BLEND) as usize * 2;
        let here = at + (PARTS * BLOCK) as u64;
        assert_eq!(still.0, from(&a, here)?, "Nothing changed");
        for (name, heard, edit) in CHANGES {
            let mut b = a.clone();
            edit(&mut b)?;
            let (out, step) = across(&a, &b, at)?;
            let whole = from(&b, here)?;
            assert!(step < own * 2., "{name} at {rate:?}: {} times as steep", step / own);
            // Behind the blend it is the new sound alone.
            assert!(out[blend..] == whole[blend..], "{name} at {rate:?}");
            assert_eq!(out != whole, heard, "{name} at {rate:?}");
            assert_eq!(still.0 != whole, heard, "{name} at {rate:?}");
        }
    }
    Ok(())
}
/// The sound under a clip may change as well, as where it is turned around.
#[test]
fn another_sound_under_a_clip_comes_without_a_click() -> Result<()> {
    let a = song(Rate::FILE)?;
    let mut b = a.clone();
    b.tracks[0].media = a.tracks[1].media.clone();
    let own = across(&a, &a, 70_003)?.1;
    let (out, step) = across(&a, &b, 70_003)?;
    assert!(step < own * 2., "{} times as steep", step / own);
    let whole = from(&b, 70_003 + (PARTS * BLOCK) as u64)?;
    assert!(out != whole && out[256..] == whole[256..]);
    Ok(())
}
/// A song that gets longer, or shorter ahead of the playhead, plays on with all
/// that sounds in it, and it is over where the new one is.
#[test]
fn a_song_gets_longer_and_shorter_without_a_start_anew() -> Result<()> {
    let mut s = song(Rate::FILE)?;
    s.tracks[1].lane.sound.modules = vec![sound::Module::new(sound::Kind::Reverb)];
    s.tracks[1].lane.sound.enabled = true;
    let mut long = s.clone();
    let mut clip = long.tracks[0].lane.clips[0].clone();
    clip.start = SONG;
    long.tracks[0].lane.clips.push(clip);
    let mut less = long.clone();
    less.tracks[0].lane.clips[1].len = SONG * 3 / 4;
    let (mut p, mut out) = Playback::silent(&s, 0, false)?;
    let mut heard = out.hear(SONG as usize / 2);
    // What goes on is the same in both until the old song would end.
    assert!(p.replace_graph(&long, false)?, "longer");
    heard.extend(out.hear(SONG as usize * 3 / 4));
    assert_eq!(p.position(), SONG * 5 / 4, "it counts on");
    // Too late for this one, as it ends here.
    assert!(!p.replace_graph(&s, false)?, "over already");
    assert!(p.replace_graph(&less, false)?, "shorter");
    heard.extend(out.hear(usize::MAX));
    let whole = tests::render(&less)?;
    let heard: Vec<f32> = heard.into_iter().flatten().collect();
    let off = heard.iter().zip(&whole).map(|(a, b)| (a - b).abs());
    assert!(off.fold(0., f32::max) < 1e-6);
    assert!(heard.len().abs_diff(whole.len()) <= 2 * BLOCK, "{} {}", heard.len(), whole.len());
    drop(out);
    p.stop()
}

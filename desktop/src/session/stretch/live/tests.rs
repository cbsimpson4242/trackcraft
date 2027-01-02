// SPDX-License-Identifier: GPL-3.0-or-later
//! What is played while it is written against what is written first.
use super::{
    super::kept_tests::{cases, mark, source},
    *,
};
use crate::{
    audio::device_tests::allocations,
    session::{elastic::Edit, Session},
};

/// A clip after some edits, written at once and written later.
fn both(s: &Session, mode: Mode, edits: &[Edit]) -> Result<(Session, Session)> {
    let (mut now, mut then) = (s.clone(), s.clone());
    for e in [&[Edit::Mode(mode)], edits].concat() {
        // A mode refuses what it has no use for.
        let Ok(done) = now.warped(0, 0, std::slice::from_ref(&e), &Progress::default()) else {
            continue;
        };
        now.adopt(done)?;
        // What an edit leaves as it was may still be unwritten itself.
        then.adopt(then.warped(0, 0, &[e], &Progress::later())?)?;
    }
    Ok((now, then))
}
/// The sound of the clip from a frame of it on, in blocks of these lengths.
pub(in crate::session::stretch) fn heard(
    s: &Session,
    (from, to): (u64, u64),
    blocks: &[usize],
    haste: &Haste,
) -> Result<Vec<f32>> {
    let c = &s.tracks[0].lane.clips[0];
    let mut reader = s.tracks[0].media.reader()?;
    reader.play_live(haste)?;
    let mut out = vec![0.; (to - from) as usize * 2];
    let mut rest = &mut out[..];
    let mut at = c.offset + from;
    for n in blocks.iter().cycle() {
        if rest.is_empty() {
            break;
        }
        let n = (n * 2).min(rest.len());
        let (block, more) = rest.split_at_mut(n);
        reader.read(at, block)?;
        at += n as u64 / 2;
        rest = more;
    }
    Ok(out)
}
fn written(s: &Session) -> Result<Vec<f32>> {
    let c = &s.tracks[0].lane.clips[0];
    s.tracks[0].media.samples(c.offset, c.len)
}
/// Modes that play live, with how many of the cases there is time for.
fn modes() -> impl Iterator<Item = (Mode, usize)> {
    let most = if cfg!(debug_assertions) {
        2
    } else {
        usize::MAX
    };
    let all = Mode::ALL.into_iter().filter(|m| *m != Mode::Mix);
    all.map(move |m| (m, most))
}
#[track_caller]
fn same(a: &[f32], b: &[f32], what: &str) {
    assert_eq!(a.len(), b.len(), "{what}");
    let other = a
        .iter()
        .zip(b)
        .position(|(x, y)| x.to_bits() != y.to_bits());
    if let Some(i) = other {
        panic!("{what}: frame {} is {} and not {}", i / 2, a[i], b[i]);
    }
}

#[test]
fn what_plays_live_is_what_would_be_written() -> Result<()> {
    let _hold = Hold::new();
    let source = source()?;
    let haste = Haste::default();
    for (mode, most) in modes() {
        for (i, edits) in cases().into_iter().enumerate().take(most) {
            let (now, then) = both(&source, mode, &edits)?;
            if mode == Mode::Raw && i == 4 {
                // Pitch alone is not for this mode, so there is nothing to do.
                assert!(!then.tracks[0].media.pending());
                continue;
            }
            assert!(then.tracks[0].media.pending(), "{mode:?}, case {i}");
            let want = written(&now)?;
            let len = want.len() as u64 / 2;
            let blocks: &[usize] = match i % 5 {
                0 => &[1_024],
                1 => &[256],
                2 => &[64],
                3 => &[16, 1],
                _ => &[333, 7, 1_024, 90, 1],
            };
            let got = heard(&then, (0, len), blocks, &haste)?;
            same(&got, &want, &format!("{mode:?}, case {i}"));
            assert!(then.tracks[0].media.pending(), "{mode:?}, case {i}");
            // From anywhere on.
            for from in [1, len / 3, len * 3 / 4] {
                let to = (from + 9_000).min(len);
                let got = heard(&then, (from, to), &[256], &haste)?;
                let want = &want[from as usize * 2..to as usize * 2];
                same(&got, want, &format!("{mode:?}, case {i} from {from}"));
            }
        }
    }
    Ok(())
}

#[test]
fn nothing_is_allocated_while_it_plays() -> Result<()> {
    let _hold = Hold::new();
    let source = source()?;
    let haste = Haste::default();
    haste.live(false);
    for mode in Mode::ALL {
        let (_, then) = both(&source, mode, &cases()[6])?;
        let c = &then.tracks[0].lane.clips[0];
        let mut reader = then.tracks[0].media.reader()?;
        reader.play_live(&haste)?;
        let mut block = [0f32; 512];
        let count = allocations(|| {
            for at in (0..c.len - 256).step_by(256) {
                reader.read(c.offset + at, &mut block).expect("readable");
                reader.expect(c.offset + at / 2, 9_000).expect("readable");
            }
        });
        assert_eq!(count, 0, "{mode:?}");
    }
    Ok(())
}

#[test]
fn it_is_written_by_and_by_and_then_known_for_good() -> Result<()> {
    let source = source()?;
    for mode in Mode::ALL {
        let (now, then) = both(&source, mode, &cases()[5])?;
        // Whoever reads it before that waits for what it asks for alone.
        assert_eq!(mark(&written(&then)?), mark(&written(&now)?), "{mode:?}");
        then.tracks[0].media.settle()?;
        assert!(!then.tracks[0].media.pending());
        assert_eq!(then.tracks[0].media.peaks, now.tracks[0].media.peaks);
        let store = |s: &Session| -> Result<Vec<u8>> {
            let mut out = vec![];
            s.tracks[0].media.store(&mut out)?;
            Ok(out)
        };
        assert!(store(&then)? == store(&now)?, "{mode:?}");
    }
    Ok(())
}

/// `cargo test --release what_a_live_block_takes -- --ignored --nocapture`
#[test]
#[ignore = "measures the speed alone"]
fn what_a_live_block_takes() -> Result<()> {
    use crate::audio::pace::worked;
    let _hold = Hold::new();
    let source = source()?;
    let haste = Haste::default();
    for (mode, k) in Mode::ALL
        .into_iter()
        .flat_map(|m| [0, 1, 3, 4, 6].map(|k| (m, k)))
    {
        let began = worked();
        let (_, then) = both(&source, mode, &cases()[k])?;
        let (_, again) = both(&source, mode, &cases()[k])?;
        let c = &then.tracks[0].lane.clips[0];
        let d = &again.tracks[0].lane.clips[0];
        let planned = worked() - began;
        let mut block = vec![0f32; 512];
        let mut times = vec![];
        for (s, c, live) in [(&then, c, false), (&again, d, true)] {
            let mut reader = s.tracks[0].media.reader()?;
            reader.play_live(&haste)?;
            haste.calm();
            let mut all = vec![];
            let stood = strained();
            for at in (0..c.len - 256).step_by(256) {
                let began = worked();
                reader.read(c.offset + at, &mut block)?;
                all.push((worked() - began).as_secs_f64() * 1e3);
                if live {
                    haste.live(false);
                }
            }
            let sum: f64 = all.iter().sum();
            all.sort_by(f64::total_cmp);
            let n = all.len();
            times.push(format!(
                "{:.0} x, usual {:.3}, 1 in 100 {:.2}, worst {:.2} ms, {} frames stood in for",
                n as f64 * 256. / 48. / sum,
                all[n / 2],
                all[n * 99 / 100],
                all[n - 1],
                strained() - stood
            ));
        }
        println!(
            "{mode:?} {k}: calm {}; live {}; planned {planned:?}",
            times[0], times[1]
        );
    }
    Ok(())
}

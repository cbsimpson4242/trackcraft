// SPDX-License-Identifier: GPL-3.0-or-later
//! Strum patterns and notes that come early, in whole songs: the same on any
//! number of threads, live and exported, and without taking memory.
use super::{
    device_tests::allocations,
    graph_tests::assert_same,
    rows_tests::{live_is_exported, with},
    *,
};
use session::notefx::{strokes, Device, Kind, Plan};

fn strums(bends: bool) -> Result<Session> {
    with(bends, |i, _| {
        let d = Device::new(Kind::Strum).strummed([2, 5, 8][i]);
        d.with(strokes::strum::START, [0, 1, 0][i])
    })
}
fn early(bends: bool) -> Result<Session> {
    with(bends, |i, _| {
        Device::new(Kind::Humanize)
            .with(0, 15)
            .with(4, [25, 60, 0][i])
            .with(3, i as i16)
    })
}

#[test]
fn a_pattern_plays_live_as_it_is_exported() -> Result<()> {
    for bends in [false, true] {
        let s = strums(bends)?;
        assert_same(&s, 5 + u64::from(bends), 60_000, 1)?;
        live_is_exported(&s, 77_777)?;
    }
    Ok(())
}
#[test]
fn early_notes_play_live_as_they_are_exported() -> Result<()> {
    for bends in [false, true] {
        let s = early(bends)?;
        assert_same(&s, 9 + u64::from(bends), 60_000, 1)?;
        live_is_exported(&s, 77_777)?;
    }
    Ok(())
}
#[test]
fn neither_takes_memory_while_it_runs() -> Result<()> {
    for s in [strums(false)?, early(false)?] {
        let sections: Arc<[session::Section]> = s.sections().into();
        for t in &s.tracks[..2] {
            let plan = Plan::always(&s, t, sections.clone())?;
            let part = &Plan::parts(&t.laid(), Rate::FILE)[0];
            let mut pass = plan.pass_over(part.span(0), part.flow(), part.rings());
            let mut count = 0;
            for block in 1..800u64 {
                let own = allocations(|| pass.advance(block * 256, |c| count += u64::from(c.on)));
                assert_eq!(own, 0, "block {block}");
            }
            assert!(count >= 2, "{count}");
        }
    }
    Ok(())
}

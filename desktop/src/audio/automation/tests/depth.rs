// SPDX-License-Identifier: GPL-3.0-or-later
//! What holds for every project with a new setting: it sounds the same on any
//! number of threads, live, in a file and after it was saved, and playing it
//! takes no memory.
use super::*;
use crate::audio::device_tests::allocations;

pub(super) fn everywhere(s: &Session, what: &str) -> Result<Vec<f32>> {
    let mix = render(s)?;
    same(&render(s)?, &mix);
    let heard = mix.iter().any(|x| x.abs() > 0.01);
    assert!(heard && mix.iter().all(|x| x.is_finite()), "{what}");
    assert!(crate::audio::graph_tests::assert_same(s, 5, 20_000, 1)?, "{what}");
    let dir = tempdir()?;
    let own = dir.path().join("a.tcs");
    s.save(&own, false)?;
    let back = Session::open(&own)?;
    // Nothing was edited, so its notes stay where they were.
    assert_eq!(s.tracks[0].lane, back.tracks[0].lane, "{what}");
    same(&render(&back)?, &mix);
    let mut g = Graph::new(s, 0, true)?;
    let mut buf = [[0.; 2]; BLOCK];
    for round in 0..150 {
        let count = allocations(|| {
            g.block(&mut buf).unwrap();
        });
        assert!(count == 0 || round < 3, "{what}: {count} in block {round}");
    }
    Ok(mix)
}

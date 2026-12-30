// SPDX-License-Identifier: GPL-3.0-or-later
//! Everything that a strip can show, for the tests of how large it is for a
//! finger and of how long a thousand strips take.
use super::super::{shell_tests::*, *};
use super::{knobs, picture_tests, tests, unfold};

/// The mixer once with each of its sections.
pub fn pages() -> Result<Vec<(String, Studio)>> {
    let mut lanes = tests::rowed()?;
    lanes.action(Action::Tab(Tab::Mixer))?;
    let mut tall = tests::mixing()?;
    key(&mut tall, "L")?;
    let mut pictures = picture_tests::mixing()?;
    key(&mut pictures, "I")?;
    let mut layers = unfold::tests::layered()?;
    let mut pads = unfold::tests::drums(true)?;
    for a in [&mut layers, &mut pads] {
        click(a, Strip(mixer::Part::Fold(0)))?;
        see(a);
        a.tick()?;
        see(a);
        assert!(a.mixer.strips[1].lane.inner(), "{}", a.status);
    }
    let all = [
        ("Strip lanes", lanes),
        ("Strip meters", tall),
        ("Strip pictures", pictures),
        ("Strip layers", layers),
        ("Strip pads", pads),
        ("Strip remotes", knobs::tests::knobs()?),
    ];
    let named = all.into_iter().map(|(name, mut a)| {
        see(&mut a);
        (name.to_string(), a)
    });
    Ok(named.collect())
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! Everything that a strip can show, for the tests of how large it is for a
//! finger and of how long a thousand strips take.
use super::super::{shell_tests::*, *};
use super::{knobs, picture_tests, tests, unfold};

/// Layers or pads that are unfolded.
fn unfolded(mut a: Studio) -> Result<Studio> {
    click(&mut a, Strip(mixer::Part::Fold(0)))?;
    see(&mut a);
    a.tick()?;
    see(&mut a);
    assert!(a.mixer.strips[1].lane.inner(), "{}", a.status);
    Ok(a)
}
/// The mixer once with each of its sections.
pub fn pages() -> Result<Vec<(String, Studio)>> {
    // Made one after the other: together they are too large for the stack.
    type Make = fn() -> Result<Studio>;
    let all: [(&str, Make); 6] = [
        ("Strip lanes", || {
            let mut a = tests::rowed()?;
            a.action(Action::Tab(Tab::Mixer))?;
            Ok(a)
        }),
        ("Strip meters", || {
            let mut a = tests::mixing()?;
            key(&mut a, "L")?;
            Ok(a)
        }),
        ("Strip pictures", || {
            let mut a = picture_tests::mixing()?;
            key(&mut a, "I")?;
            Ok(a)
        }),
        ("Strip layers", || unfolded(unfold::tests::layered()?)),
        ("Strip pads", || unfolded(unfold::tests::drums(true)?)),
        ("Strip remotes", knobs::tests::knobs),
    ];
    let mut made = Vec::with_capacity(all.len());
    for (name, make) in all {
        made.push((name.to_string(), make()?));
        see(&mut made.last_mut().unwrap().1);
    }
    Ok(made)
}

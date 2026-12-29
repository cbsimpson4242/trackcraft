// SPDX-License-Identifier: GPL-3.0-or-later
//! Rows of the registry for fingers and pens.
use super::{Run::Call, *};

#[rustfmt::skip]
pub(super) fn touch(r: &mut Rows) {
    r.section("Touch and pen", Context::Global, 0);
    r.add("go.touch", &[], "Go to touch and pen settings", "Sizes for fingers, knobs, the ring, the page with keys, and what a pen does", Call(Studio::open_touch));
    r.add("touch.mode", &[], "Next touch mode", "Larger rows and buttons: never, always, or after a finger was used", Call(|a| a.touch_mode_step(1)));
}

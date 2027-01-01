// SPDX-License-Identifier: GPL-3.0-or-later
//! Rows of the registry for fingers and pens.
use super::{Run::Call, *};
use crate::studio::touch::board::{KEYS, NO_KIT};

fn no_kit(a: &Studio) -> Option<&'static str> {
    a.pad_bank().is_none().then_some(NO_KIT)
}

#[rustfmt::skip]
pub(super) fn touch(r: &mut Rows) {
    r.section("Touch and pen", Context::Global, 0);
    r.add("go.touch", &[], "Go to touch and pen settings", "Sizes for fingers, knobs, the ring, the page with keys, and what a pen does", Call(Studio::open_touch));
    r.add("touch.mode", &[], "Next touch mode", "Larger rows and buttons: never, always, or after a finger was used", Call(|a| a.touch_mode_step(1)));
    r.add("touch.ring", &["Menu"], "Ring of actions", "Actions for what is under the pointer, or for what is selected", Call(Studio::ring_here));
    r.add("touch.keys", &[], "Modifier keys on screen", "Show or hide the strip with Shift, Ctrl, Alt and No snap in touch mode", Call(Studio::touch_keys));
    r.add("go.keys", &[], "Go to Keys page", "Keys and pads for ten fingers, with a bend and a timbre for every note", Run::Do(Tab(Page::Tools(KEYS))));
    r.add("keys.layout", &[], "Next layout of the Keys page", "Piano keys, pads in the key of the project, pads in fourths, or drum pads", Call(|a| a.board_step(1)));
    r.add("keys.bank-next", &[], "Next bank of pads", "Go to the next sixteen pads of the drum machine, on its page, for fingers and on controllers", Call(|a| a.pad_bank_step(1)))
        .when(no_kit);
    r.add("keys.bank-previous", &[], "Previous bank of pads", "Go to the sixteen pads before, on the page of the drum machine, for fingers and on controllers", Call(|a| a.pad_bank_step(-1)))
        .when(no_kit);
    r.add("keys.slides", &[], "Slides on the Keys page", "A finger bends its note and changes its timbre, or plays every key it comes to", Call(Studio::board_slides));
    r.add("keys.strike", &[], "Next velocity of touched keys", "By the place on a key, by pressure where the screen has it, or that of the letters", Call(|a| a.board_strike(1)));
}

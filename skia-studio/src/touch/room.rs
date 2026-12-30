// SPDX-License-Identifier: GPL-3.0-or-later
//! Whether things are drawn for fingers now. Only the thread that draws looks
//! at it, as with the colours in `theme.rs`, so that the few sizes that change
//! can be asked for wherever they count.
use std::cell::Cell;

/// Nine millimetres at 96 dots in an inch, which every control has at least.
pub const LEAST: f32 = 34.;

thread_local! {
    static ROOMY: Cell<bool> = const { Cell::new(false) };
}
pub fn set(on: bool) {
    ROOMY.with(|r| r.set(on));
}
pub fn on() -> bool {
    ROOMY.with(Cell::get)
}
/// How far around a place a press still means it: as far as the mouse has it,
/// or half of what a finger covers.
pub fn reach(plain: f32) -> f32 {
    or(plain, LEAST / 2.)
}
/// The usual size, or the one for fingers.
pub fn or(plain: f32, roomy: f32) -> f32 {
    match on() {
        true => roomy,
        false => plain,
    }
}

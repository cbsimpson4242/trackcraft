// SPDX-License-Identifier: GPL-3.0-or-later
//! What the pointer, the wheel and dropped files need on each display system.
use sdl2::keyboard::{Keycode, Mod};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

/// What a turn of the wheel or two fingers amounts to. SDL counts both whole
/// steps and their parts. Lists and values want steps; what scrolls smoothly
/// takes the parts as they come.
pub fn wheel(whole: (i32, i32), exact: (f32, f32), smooth: bool) -> Option<(f32, f32)> {
    let steps = (whole.0 as f32, whole.1 as f32);
    let by = match smooth && exact != (0., 0.) {
        true => {
            // Two fingers never go quite straight. A little to the side is
            // not meant, and would move or zoom what they pass over.
            let (x, y) = (exact.0.abs(), exact.1.abs());
            let on = |n: f32, other: f32| if n.abs() * 3. < other { 0. } else { n };
            (on(exact.0, y), on(exact.1, x))
        }
        false => steps,
    };
    (by != (0., 0.)).then_some(by)
}

/// What a key types that came before the display system was told that text is
/// wanted, which sends no text with it: whoever opens a field and types at once
/// is faster than a busy program. Letters, digits and the space. What stands on
/// a key beside those, only the display system knows.
pub fn early(key: Keycode, m: Mod) -> Option<String> {
    let other = Mod::LCTRLMOD | Mod::RCTRLMOD | Mod::LALTMOD | Mod::RALTMOD;
    let other = other | Mod::LGUIMOD | Mod::RGUIMOD | Mod::MODEMOD;
    let c = u32::try_from(key.into_i32()).ok().and_then(char::from_u32);
    let c = c.filter(|_| !m.intersects(other))?;
    let shift = m.intersects(Mod::LSHIFTMOD | Mod::RSHIFTMOD);
    match c {
        ' ' => Some(c.into()),
        _ if c.is_alphabetic() && shift != m.contains(Mod::CAPSMOD) => {
            Some(c.to_uppercase().collect())
        }
        _ if c.is_alphabetic() || c.is_ascii_digit() && !shift => Some(c.into()),
        _ => None,
    }
}

/// Holds the pointer in place while a knob is turned, so that no edge of the
/// screen ends the turn. It is seen again where it was.
#[derive(Debug, Default, PartialEq)]
pub struct Hold {
    /// Where the button went down, until the pointer moves.
    ready: Option<(f32, f32)>,
    /// Where it was, and where it would be by now.
    held: Option<[(f32, f32); 2]>,
}
impl Hold {
    /// The button went down on something that is turned.
    pub fn ready(&mut self, at: (f32, f32)) {
        self.ready = Some(at);
    }
    /// The pointer moved `by` and is `at`. Returns where the program should
    /// take it to be. `lock` hides and holds it, and says if that worked.
    pub fn moved(
        &mut self,
        at: (f32, f32),
        by: (f32, f32),
        lock: impl FnOnce() -> bool,
    ) -> (f32, f32) {
        if let Some(from) = self.ready.take() {
            if lock() {
                // This step still came from the free pointer.
                self.held = Some([from, at]);
                return at;
            }
        }
        match &mut self.held {
            Some([_, now]) => {
                *now = (now.0 + by.0, now.1 + by.1);
                *now
            }
            None => at,
        }
    }
    /// The button is up. Returns where the pointer was if it was held.
    pub fn end(&mut self) -> Option<(f32, f32)> {
        self.ready = None;
        self.held.take().map(|h| h[0])
    }
}

/// How long a dropped file waits for the pointer to come back.
const PATIENCE: Duration = Duration::from_millis(400);
/// Files that were let go where the system does not say where. While something
/// is dragged in, Wayland tells nobody about the pointer. It comes back right
/// after, and the files go where it is then.
#[derive(Default)]
pub struct Drops {
    files: Vec<PathBuf>,
    since: Option<Instant>,
}
impl Drops {
    pub fn add(&mut self, file: PathBuf, now: Instant) {
        self.files.push(file);
        self.since = Some(now);
    }
    pub fn waiting(&self) -> bool {
        !self.files.is_empty()
    }
    /// All of them, once the pointer is `back` or has kept them waiting.
    pub fn take(&mut self, back: bool, now: Instant) -> Vec<PathBuf> {
        let late = self.since.is_some_and(|s| now - s >= PATIENCE);
        match back || late {
            true => {
                self.since = None;
                std::mem::take(&mut self.files)
            }
            false => vec![],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_before_the_text_type_what_is_certain() {
        let none = Mod::empty();
        let (shift, caps) = (Mod::LSHIFTMOD, Mod::CAPSMOD);
        let says = |key, m| early(key, m).unwrap_or_default();
        assert_eq!(says(Keycode::D, none), "d");
        assert_eq!(says(Keycode::D, shift), "D");
        assert_eq!(says(Keycode::D, caps), "D");
        assert_eq!(says(Keycode::D, shift | caps), "d");
        assert_eq!(says(Keycode::SPACE, shift), " ");
        assert_eq!(says(Keycode::NUM_4, none), "4");
        for (key, m) in [
            (Keycode::NUM_4, shift),
            (Keycode::D, Mod::LCTRLMOD),
            (Keycode::D, Mod::RALTMOD),
            (Keycode::RETURN, none),
            (Keycode::BACKSPACE, none),
            (Keycode::DELETE, none),
            (Keycode::MINUS, none),
            (Keycode::F4, none),
            (Keycode::LEFT, none),
            (Keycode::KP_4, none),
        ] {
            assert_eq!(early(key, m), None, "{key:?} {m:?}");
        }
    }
    #[test]
    fn steps_stay_steps_and_smooth_pages_get_the_parts() {
        // A wheel with notches says the same twice.
        assert_eq!(wheel((0, 1), (0., 1.), true), Some((0., 1.)));
        assert_eq!(wheel((0, -1), (0., -1.), false), Some((0., -1.)));
        // Two fingers: parts of a step, and now and then a whole one.
        assert_eq!(wheel((0, 0), (0.1, 0.25), true), Some((0.1, 0.25)));
        assert_eq!(wheel((0, 0), (0.05, 0.25), true), Some((0., 0.25)));
        assert_eq!(wheel((0, 0), (-0.25, 0.05), true), Some((-0.25, 0.)));
        assert_eq!(wheel((0, 0), (0.1, 0.25), false), None);
        assert_eq!(wheel((0, 1), (0., 0.25), false), Some((0., 1.)));
        // An SDL that does not count parts.
        assert_eq!(wheel((2, 0), (0., 0.), true), Some((2., 0.)));
    }
    #[test]
    fn a_held_pointer_goes_on_past_the_edge_and_comes_back() {
        let mut h = Hold::default();
        // Nothing is turned: the pointer is where it is.
        assert_eq!(
            h.moved((5., 6.), (1., 1.), || panic!("not asked for")),
            (5., 6.)
        );
        assert_eq!(h.end(), None);
        h.ready((100., 20.));
        assert_eq!(h.moved((100., 18.), (0., -2.), || true), (100., 18.));
        for _ in 0..50 {
            h.moved((100., 18.), (0., -10.), || panic!("held already"));
        }
        assert_eq!(h.moved((0., 0.), (0., 0.), || true), (100., -482.));
        assert_eq!(h.end(), Some((100., 20.)));
        assert_eq!(h, Hold::default());
        // Where it cannot be held, the turn goes on as ever.
        h.ready((100., 20.));
        assert_eq!(h.moved((100., 10.), (0., -10.), || false), (100., 10.));
        assert_eq!(h.moved((100., 0.), (0., -10.), || true), (100., 0.));
        assert_eq!(h.end(), None);
        // A click that does not move holds nothing.
        h.ready((1., 1.));
        assert_eq!(h.end(), None);
    }
    #[test]
    fn dropped_files_wait_for_the_pointer_but_not_forever() {
        let (mut d, now) = (Drops::default(), Instant::now());
        d.add("/a.wav".into(), now);
        d.add("/b.wav".into(), now);
        assert!(d.waiting() && d.take(false, now).is_empty());
        assert_eq!(d.take(true, now).len(), 2);
        assert!(!d.waiting());
        d.add("/a.wav".into(), now);
        assert_eq!(d.take(false, now + PATIENCE).len(), 1);
        assert!(d.take(true, now).is_empty());
    }
}

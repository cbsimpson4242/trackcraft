// SPDX-License-Identifier: GPL-3.0-or-later
//! Whatever the pointer drags has a command that the palette finds. The test
//! pulls at a few of each kind of spot on every page and panel, and looks up
//! those that follow in the list below.
use super::{
    seen::shot,
    small::{every_panel, every_place},
    *,
};
use std::collections::BTreeMap;

/// What is dragged and which commands do the same.
const DRAGS: &[(&str, &[&str])] = &[];

#[derive(Default)]
struct Pulls {
    tried: BTreeMap<String, usize>,
    drags: BTreeMap<String, String>,
}
/// The window as it looks with the pointer out of it.
fn look(a: &mut Studio) -> Vec<u8> {
    let _ = a.tick();
    a.hover = None;
    let id = a.window_ids()[0];
    let image = shot(a, id);
    let map = image.pixmap();
    map.bytes().unwrap().to_vec()
}
impl Pulls {
    fn go(&mut self, a: &mut Studio, what: &str) -> Result<()> {
        look(a);
        let all: Vec<Hit> = a.hits.clone();
        for h in all {
            let kind: String = format!("{:?}", h.action).chars().filter(|c| !c.is_ascii_digit()).collect();
            let tried = self.tried.entry(kind.clone()).or_default();
            *tried += 1;
            if *tried > 2 || self.drags.contains_key(&kind) {
                continue;
            }
            let (x, y) = (h.x + h.w / 2., h.y + h.h / 2.);
            if a.press(x, y).is_err() {
                let _ = a.release();
                continue;
            }
            let before = look(a);
            let mut moved = false;
            for d in [8., 16., 24.] {
                let _ = a.motion(x + d, y + d * 0.75);
                moved |= look(a) != before;
            }
            let _ = a.release();
            if moved {
                self.drags.insert(kind, what.into());
            }
            look(a);
        }
        Ok(())
    }
}
#[test]
fn whatever_is_dragged_has_a_command() -> Result<()> {
    let mut all = Pulls::default();
    every_place(PROFILES[0], &mut |a, what| all.go(a, what))?;
    every_panel(PROFILES[0], &mut |a, what| all.go(a, what))?;
    let known: BTreeMap<_, _> = DRAGS.iter().copied().collect();
    let missing: Vec<_> = all.drags.iter().filter(|(k, _)| !known.contains_key(k.as_str())).collect();
    let text: Vec<_> = missing.iter().map(|(k, v)| format!("{k}: {v}")).collect();
    anyhow::ensure!(text.is_empty(), "{} are dragged and have no command here\n{}", text.len(), text.join("\n"));
    Ok(())
}

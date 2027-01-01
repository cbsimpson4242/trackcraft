// SPDX-License-Identifier: GPL-3.0-or-later
//! Devices in the loop of a delay, from the list and on the page of the delay.
use super::*;
use crate::audio::sound::{rounds, Spec, Unit};

fn delay(a: &Studio) -> &crate::audio::sound::Module {
    &a.now.session.tracks[0].lane.sound.modules[0]
}
fn set(a: &mut Studio, param: usize, v: f32) -> Result<()> {
    let m = delay(a);
    let param = auto::Param::Module {
        module: m.id,
        kind: m.kind,
        param: param as u8,
    };
    a.param_moved(Owner::Track(0), param, v)
}
fn page(a: &mut Studio) -> Result<Option<(String, bool)>> {
    for (w, h) in [(1440., 900.), (1160., 740.)] {
        draw(a, w, h)?;
    }
    let shown = a.viewer.shown.first().context("no page")?;
    Ok(shown.note.clone())
}

/// A receiver works in blocks, so it needs more of a round than an echo of two
/// milliseconds has. That is said on the page and below the window, once.
#[test]
fn a_delay_says_when_its_loop_needs_more_time() -> Result<()> {
    for kind in Sound::ALL.into_iter().filter(|k| rounds::loops(*k)) {
        let mut a = studio()?;
        a.nest_add(New::Module(kind), Where::Behind)?;
        let (row, id) = (chosen(&a), delay(&a).id);
        let specs = kind.specs();
        let named = |name: &str| specs.iter().position(|s| s.name == name);
        let time = |s: &Spec| s.unit == Unit::Ms && s.name.ends_with("ime");
        let times: Vec<usize> = (0..specs.len()).filter(|&i| time(&specs[i])).collect();
        assert!(!times.is_empty(), "{kind:?}");
        set(&mut a, named("Sync").context("no sync")?, 0.)?;
        for &i in &times {
            set(&mut a, i, specs[i].norm(2.))?;
        }
        a.nest_open()?;
        assert_eq!(page(&mut a)?, None, "{kind:?}");
        a.tree_go(row.way, Item::Chain(id, 0));
        let steps = a.undo.len();
        a.nest_add(New::Module(Sound::Receiver), Where::Behind)?;
        a.tick()?;
        assert_eq!(a.undo.len(), steps + 1, "{kind:?}");
        let title = delay(&a).title();
        assert!(a.status.starts_with(&title) && a.status.contains("every 5.4 ms"), "{}", a.status);
        a.tree_go(row.way, row.item);
        a.nest_open()?;
        let (text, wrong) = page(&mut a)?.context("nothing said")?;
        assert!(text.contains("5.4 ms") && wrong, "{kind:?} {text}");
        // Another edit has other things to say.
        a.status.clear();
        a.now.session.tracks[1].lane.pan = 0.5;
        set(&mut a, 0, 0.5)?;
        a.tick()?;
        assert!(!a.status.contains("5.4 ms"), "{}", a.status);
        // Long enough again.
        for i in times {
            set(&mut a, i, specs[i].norm(100.))?;
        }
        assert_eq!(page(&mut a)?, None, "{kind:?}");
    }
    Ok(())
}

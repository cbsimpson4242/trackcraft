// SPDX-License-Identifier: GPL-3.0-or-later
//! Devices in the loop of a delay or a reverb, from the list and on its page.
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
/// A reverb says how long a round is, and what its devices add where no line is
/// long enough for them. Nothing of it is a fault.
#[test]
fn a_reverb_says_how_long_its_rounds_are() -> Result<()> {
    for kind in Sound::ALL.into_iter().filter(|k| rounds::roams(*k)) {
        let mut a = studio()?;
        a.nest_add(New::Module(kind), Where::Behind)?;
        let (row, id) = (chosen(&a), delay(&a).id);
        a.nest_open()?;
        assert_eq!(page(&mut a)?, None, "{kind:?}");
        let [bare, none] = delay(&a).round(a.now.session.chosen).context("no loop")?;
        assert_eq!(none, 0.);
        // A filter takes no time, so a round is as long as before.
        let at = kind.slots().iter().position(|s| *s == "Loop").context("no place")?;
        a.tree_go(row.way, Item::Chain(id, at));
        let steps = a.undo.len();
        a.nest_add(New::Module(Sound::Lowpass), Where::Behind)?;
        a.tick()?;
        assert_eq!(a.undo.len(), steps + 1, "{kind:?}");
        assert!(!a.status.contains("goes round"), "{}", a.status);
        assert_eq!(delay(&a).chains[at].len(), 1, "{kind:?}");
        a.tree_go(row.way, row.item);
        a.nest_open()?;
        let said = format!("Its loop goes round every {bare:.0} ms");
        assert_eq!(page(&mut a)?, Some((said, false)), "{kind:?}");
        // The true-peak limiter looks ahead, and a receiver works in blocks. In
        // the smallest room no line is long enough for both.
        if let Some(size) = kind.specs().iter().position(|s| s.name == "Size") {
            set(&mut a, size, 0.)?;
        }
        a.tree_go(row.way, Item::Chain(id, at));
        for _ in 0..4 {
            a.nest_add(New::Module(Sound::TruePeak), Where::Behind)?;
            a.tree_go(row.way, Item::Chain(id, at));
        }
        a.nest_add(New::Module(Sound::Receiver), Where::Behind)?;
        a.tick()?;
        let [_, more] = delay(&a).round(a.now.session.chosen).context("no loop")?;
        assert!(more > 0.05, "{kind:?} {more}");
        let needs = format!("its loop need {more:.1} ms");
        assert!(a.status.ends_with(&needs), "{kind:?} {}", a.status);
        a.tree_go(row.way, row.item);
        a.nest_open()?;
        let (text, wrong) = page(&mut a)?.context("nothing said")?;
        assert!(text.ends_with(&format!(", {more:.1} ms of it for the devices inside")), "{text}");
        assert!(!wrong);
    }
    Ok(())
}

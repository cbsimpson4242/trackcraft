// SPDX-License-Identifier: GPL-3.0-or-later
//! How large everything is for a finger, on every page of a small window. A
//! size is what a finger can touch and still mean the control, which is more
//! than what is drawn where there is room beside it.
use super::*;
use crate::touch::room;
use super::super::{
    shell_tests::{look, wide},
    tools::tests::{in_audio, in_roll, HITS, SOUND},
};

fn finger((x, y): (f32, f32)) -> Contact {
    Contact::new(Id(1, 1), Kind::Finger, Phase::Down, (x, y), Duration::ZERO)
}
/// How far a finger can go from the middle of what is to be seen of a control,
/// to the sides and up and down, and that middle. None if it is hidden.
fn size(a: &Studio, h: &Hit) -> Option<((f32, f32), (f32, f32))> {
    // The middle may lie below something smaller.
    let places = [0.5, 0.2, 0.8, 0.35, 0.65, 0.05, 0.95];
    let mut best: Option<((f32, f32), (f32, f32))> = None;
    for fy in places {
        for fx in places {
            let (x, y) = (h.x + h.w * fx, h.y + h.h * fy);
            if a.hit(x, y).map(|t| t.action) != Some(h.action) {
                continue;
            }
            let s = reach(a, h.action, (x, y));
            let small = |s: (f32, f32)| s.0.min(s.1);
            if best.is_none_or(|b| small(s) > small(b.0)) {
                best = Some((s, (x, y)));
            }
            if small(s) >= room::LEAST {
                return best;
            }
        }
    }
    best
}
/// The same from one place that a finger touches.
fn reach(a: &Studio, action: Action, (x, y): (f32, f32)) -> (f32, f32) {
    let means = |x: f32, y: f32| a.touch_aim(&finger((x, y))).is_some_and(|t| t.0.action == action);
    let way = |dx: f32, dy: f32| {
        let on = (1..60).take_while(|k| means(x + dx * *k as f32, y + dy * *k as f32));
        on.count() as f32
    };
    (way(1., 0.) + way(-1., 0.) + 1., way(0., 1.) + way(0., -1.) + 1.)
}
/// How large it is in the glass that opens there.
fn enlarged(a: &mut Studio, h: &Hit, at: (f32, f32)) -> (f32, f32) {
    let g = a.glass_at(h, at);
    let there = |v: f32, from: f32, to: f32| to + (v - from) * g.wide;
    let p = (there(at.0, g.from.0, g.x), there(at.1, g.from.1, g.y));
    a.touch.glass = Some(g);
    let s = reach(a, h.action, p);
    a.touch.glass = None;
    s
}
/// Every page with something on it.
pub fn pages() -> Result<Vec<(String, Studio)>> {
    let mut all = vec![];
    let mut on = |name: &str, tab: Tab, mut a: Studio| -> Result<()> {
        a.action(Action::Tab(tab))?;
        all.push((name.into(), a));
        Ok(())
    };
    on("Devices", Tab::Devices, wide(6)?)?;
    on("Mixer", Tab::Mixer, wide(6)?)?;
    on("Notes", Tab::Notes, in_roll()?)?;
    on("Audio", Tab::Notes, in_audio(SOUND)?)?;
    on("Events", Tab::Notes, in_audio(HITS)?)?;
    for (n, name) in panels::PAGES.iter().enumerate() {
        on(name, Tab::Tools(n), in_roll()?)?;
    }
    let mut a = wide(12)?;
    a.layout_show(layout::Kind::Mix)?;
    on("Mix layout", Tab::Mixer, a)?;
    let mut a = wide(6)?;
    a.layout_show(layout::Kind::Mix)?;
    shell_tests::see(&mut a);
    shell_tests::click(&mut a, Strip(mixer::Part::AddSend(0)))?;
    on("Choices of a send", Tab::Mixer, a)?;
    let mut a = wide(6)?;
    a.slot_with_takes()?;
    a.slot_lanes_toggle()?;
    on("Takes of a slot", Tab::Tools(9), a)?;
    let mut a = wide(6)?;
    a.slots_with_automation()?;
    on("Automation in slots", Tab::Tools(9), a)?;
    let mut a = wide(6)?;
    a.playing.panel = true;
    on("Keys", Tab::Devices, a)?;
    all.extend(line_tests::pages()?);
    all.extend(line_tests::others()?);
    all.extend(strips::reach_tests::pages()?);
    Ok(all)
}

/// What a finger means directly, without the glass, wherever it is on show.
fn roomy(a: Action) -> bool {
    match a {
        Play | Stop | Loop | Record | Save | Export | Undo | Redo | Master => true,
        Snap | ZoomIn | ZoomOut | Fit | Split | Duplicate | Delete | Previous | Next => true,
        Mute(_) | Solo(_) | Volume(_) | Pan(_) | Tab(_) | Action::Resize => true,
        Action::Project(_) | Action::Pins(_) => true,
        // Rows of the stretch page are as high as there is room for all.
        Action::Command(c) | Action::Step(c) => !commands::registry().list[usize::from(c)].id.starts_with("stretch."),
        Action::Hand(_) | Action::Inspect(_) => true,
        Action::Arrange(p) => matches!(
            p,
            arrange::Part::Flags | arrange::Part::Fold(_) | arrange::Part::Takes(takes::Part::Arm(_))
        ),
        Strip(p) => {
            use mixer::Part as M;
            matches!(
                p,
                M::Mute(_) | M::Solo(_) | M::Cue(_) | M::Arm(_) | M::Volume(_) | M::Pan(_)
                    | M::Send(..) | M::AddSend(_) | M::Output(_) | M::Group(_) | M::Insert(..)
                    | M::Knob(..)
            )
        }
        Grid(launch::Part::Cell(..) | launch::Part::Rail(..) | launch::Part::Scene(_)) => true,
        _ => false,
    }
}
/// Nine millimetres are 34 units here. Places are tried in whole ones.
const ENOUGH: f32 = room::LEAST - 1.;

#[test]
fn everything_is_nine_millimetres_large_for_a_finger_in_a_small_window() -> Result<()> {
    let mut poor = vec![];
    for (name, mut a) in pages()? {
        a.prefs.set.fingers = settings::Fingers::On;
        a.touch_window(1160., 740.);
        look(&mut a, (1160, 740));
        look(&mut a, (1160, 740));
        let mut seen = vec![];
        for h in &a.hits.clone() {
            // The thin strip below the bars goes with them, and the ground of
            // the bar over lanes does what their names do.
            use strands::Part::Bar;
            let thin = match h.action {
                Action::Arrange(arrange::Part::Strand(Bar(_))) => true,
                a => a == Action::Arrange(arrange::Part::Time),
            };
            if thin || seen.contains(&h.action) {
                continue;
            }
            seen.push(h.action);
            let whole = h.x >= -0.1 && h.x + h.w <= 1160.1 && h.y >= -0.1 && h.y + h.h <= 740.1;
            if !whole {
                poor.push(format!("{name}: {h:?} lies outside"));
            }
            let Some((s, at)) = size(&a, h) else {
                // Below something else, as the ground of a clip with events is,
                // or below a list that is open.
                let (x, y) = (h.x + h.w / 2., h.y + h.h / 2.);
                let asked = a.desk.choices.is_some() && !matches!(h.action, Overlay(_));
                let list = asked || a.carried_desk().finder.is_some()
                    && a.hit(x, y).is_some_and(|t| matches!(t.action, Action::Carried(_)));
                // What a window or the help lies over is worked when that is
                // gone. Their own things and the keys for the other hand are not.
                let over = |a: Action| matches!(a, Curves(_) | Action::Tables(_) | Action::Help(_) | Library(_));
                let own = over(h.action) || matches!(h.action, Action::Touch(_));
                let below = !own && a.hit(x, y).is_some_and(|t| over(t.action));
                if !aim::ground(h.action) && !fades(h.action) && !list && !below {
                    poor.push(format!("{name}: {h:?} is covered"));
                }
                continue;
            };
            if s.0 >= ENOUGH && s.1 >= ENOUGH {
                continue;
            }
            // The last row in view may be cut off by its edge, and the lower
            // edge of the last lane by the panel below.
            use strands::Part::Edge;
            let panel = a.hits.iter().find(|h| h.action == Action::Resize);
            let last = panel.is_some_and(|p| p.y < h.y + h.h);
            let row = match h.action {
                Select(_) | Clip(..) | Left(..) | Right(..) => true,
                // The ground of a list shows between its rows and its edge.
                Overlay(crate::bridge::Spot::Panel) => true,
                Action::Arrange(arrange::Part::Strand(Edge(_))) => last,
                _ => false,
            };
            let g = enlarged(&mut a, h, at);
            if roomy(h.action) || !row && (g.0 < ENOUGH || g.1 < ENOUGH) {
                let what = format!("{:?} drawn {}x{}", h.action, h.w, h.h);
                poor.push(format!("{name}: {what} is {s:?}, enlarged {g:?}"));
            }
        }
    }
    assert!(poor.is_empty(), "{}\n{}", poor.len(), poor.join("\n"));
    Ok(())
}
fn fades(a: Action) -> bool {
    matches!(a, FadeIn(..) | FadeOut(..))
}
#[test]
fn sizes_for_fingers_are_drawn_well_in_every_theme_and_scale() -> Result<()> {
    let mut poor = vec![];
    for (name, mut a) in pages()? {
        let few = ["Devices", "Mixer", "Notes", "Audio", "Session", "Mix layout", "Keys"];
        let line = ["Automation", "Curves", "Settings", "Operators", "Stretch", "Relative", "Curve", "Pictures", "Help", "Sync", "Strip"];
        let line = line.iter().any(|w| name.starts_with(w));
        if !line && !few.contains(&name.as_str()) {
            continue;
        }
        use super::super::tools::tests::all_looks;
        a.touch_window(1160., 740.);
        look(&mut a, (1160, 740));
        // What is faint for the mouse as well is no matter of the sizes.
        let usual = all_looks(&mut a, "");
        a.prefs.set.fingers = settings::Fingers::On;
        look(&mut a, (1160, 740));
        let mut check = |a: &mut Studio, name: &str| {
            let new = all_looks(a, "").into_iter().filter(|p| !usual.contains(p));
            poor.extend(new.map(|p| format!("{name}{p}")));
        };
        check(&mut a, &name);
        // The glass draws the same once more, on whole pixels.
        let h = *a.hits.iter().rfind(|h| !aim::ground(h.action)).context("a control")?;
        a.touch.glass = Some(a.glass_at(&h, (h.x + h.w / 2., h.y + h.h / 2.)));
        check(&mut a, &format!("{name} in the glass"));
    }
    assert!(poor.is_empty(), "{}\n{}", poor.len(), poor.join("\n"));
    Ok(())
}

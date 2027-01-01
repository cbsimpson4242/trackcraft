// SPDX-License-Identifier: GPL-3.0-or-later
//! The list of devices worked with keys, lists and the pointer, and the pages
//! of containers drawn on a surface in memory.
use super::{
    edits::{New, Where},
    page::Knob,
    tree::{Family, Item, Row},
    *,
};
use crate::{
    audio::{
        automation::{self as auto, Owner},
        instruments,
        sound::{self, Kind as Sound, Patch},
    },
    paint,
    session::{
        notefx::{self, Kind as Note},
        rig::Kind as Rig,
    },
    workspace,
};
use skia_safe::surfaces;

#[path = "tests/loops.rs"]
mod loops;

fn draw(a: &mut Studio, w: f32, h: f32) -> Result<()> {
    a.tick()?;
    a.refresh_tools(h);
    let mut surface = surfaces::raster_n32_premul((w as i32, h as i32)).unwrap();
    let mut hits = vec![];
    workspace::draw(
        &mut paint::Draw {
            canvas: surface.canvas(),
            fonts: &paint::Fonts::new()?,
            hits: &mut hits,
            sx: 1.,
            sy: 1.,
        },
        &a.view(),
        w,
        h,
    );
    a.hits = hits;
    Ok(())
}
/// A studio with a track of notes and nothing on it, and its list open.
pub(super) fn studio() -> Result<Studio> {
    thread_local!(static DEMO: std::cell::RefCell<Option<Session>> = const { std::cell::RefCell::new(None) });
    let mut s = DEMO.with_borrow_mut(|demo| {
        if demo.is_none() {
            *demo = Some(super::super::demo()?);
        }
        anyhow::Ok(demo.clone().unwrap())
    })?;
    let t = &mut s.tracks[0];
    t.lane.chain.clear();
    t.lane.sound = Patch::default();
    if let Some(q) = &mut t.lane.sequence {
        q.fx = notefx::Chain::default();
    }
    let mut a = Studio::from_session(s, "Nested".into());
    a.now.track = 0;
    ensure!(a.now.session.tracks[0].sequence().is_ok());
    a.tree_enter()?;
    draw(&mut a, 1440., 900.)?;
    Ok(a)
}
fn press(a: &mut Studio, key: &str) -> Result<()> {
    let chord = keymap::Chord::parse(key).context("no such key")?;
    let held = |m| chord.mods & m != 0;
    a.modifiers(held(keymap::SHIFT), held(keymap::CTRL), held(keymap::ALT));
    let done = a.key(chord, false);
    a.modifiers(false, false, false);
    done.with_context(|| format!("{key} was refused"))
}
fn hit(a: &Studio, part: Part) -> Hit {
    let found = a.hits.iter().rev().find(|h| h.action == Action::Nest(part));
    *found.unwrap_or_else(|| panic!("no {part:?} on screen"))
}
fn middle(h: Hit) -> (f32, f32) {
    (h.x + h.w / 2., h.y + h.h / 2.)
}
/// Names with a step to the right for every level.
fn list(a: &Studio) -> Vec<String> {
    let line = |r: &Row| format!("{}{}", "  ".repeat(r.depth), r.name);
    a.tree().iter().map(line).collect()
}
fn chosen(a: &Studio) -> Row {
    a.chosen_device().expect("a chosen device")
}
fn pick(a: &mut Studio, name: &str) {
    let row = a.tree().into_iter().find(|r| r.name == name);
    let row = row.unwrap_or_else(|| panic!("no {name} in {:?}", list(a)));
    a.tree_go(row.way, row.item);
}
fn undo_all(a: &mut Studio, steps: usize) -> Result<()> {
    (0..steps).try_for_each(|_| a.action(Action::Undo))
}

#[test]
fn keys_build_walk_and_take_apart_a_tree() -> Result<()> {
    let mut a = studio()?;
    let before = a.now.session.clone();
    let start = list(&a);
    assert_eq!(start.len(), 1, "{start:?}");
    a.nest_add(New::Module(Sound::Eq), Where::Behind)?;
    a.nest_add(New::Module(Sound::DelayPlus), Where::Behind)?;
    a.nest_add(New::Module(Sound::Reverb), Where::Behind)?;
    let names: Vec<_> = a.tree().iter().map(|r| r.name.clone()).collect();
    let (eq, delay, reverb) = (&names[1], &names[2], &names[3]);
    assert_eq!(chosen(&a).name, *reverb);
    // Two neighbours become the contents of a container.
    press(&mut a, "Shift+Up")?;
    assert_eq!(a.chosen_devices().len(), 2);
    a.nest_add(New::Module(Sound::Chain), Where::Around)?;
    assert_eq!(
        list(&a)[1..],
        [
            eq.clone(),
            "Chain".into(),
            format!("  {delay}"),
            format!("  {reverb}")
        ]
    );
    // Into it and out again, first from the list, then from any page.
    press(&mut a, "Right")?;
    assert_eq!(chosen(&a).name, *delay);
    press(&mut a, "Left")?;
    assert_eq!(chosen(&a).name, "Chain");
    press(&mut a, "Left")?;
    assert_eq!(list(&a).len(), 3, "folded");
    press(&mut a, "Right")?;
    press(&mut a, "Ctrl+Alt+\\")?;
    assert_eq!(chosen(&a).name, *delay);
    press(&mut a, "Ctrl+Alt+Shift+\\")?;
    // Out of the container, into it, and along the chain.
    press(&mut a, "End")?;
    press(&mut a, "Alt+Left")?;
    assert_eq!(list(&a)[4], *reverb);
    press(&mut a, "Alt+Up")?;
    assert_eq!(list(&a)[2], *reverb);
    press(&mut a, "Alt+Right")?;
    assert_eq!(chosen(&a).depth, 1, "{:?}", list(&a));
    // Copy, paste and duplicate take everything inside along.
    pick(&mut a, "Chain");
    press(&mut a, "Ctrl+D")?;
    assert_eq!(list(&a).len(), 2 + 3 + 3);
    press(&mut a, "Ctrl+C")?;
    press(&mut a, "Ctrl+V")?;
    assert_eq!(list(&a).len(), 2 + 9);
    let ids: Vec<_> = {
        let p = &a.now.session.tracks[0].lane.sound;
        (0..p.len()).map(|i| p.module(i).unwrap().id).collect()
    };
    let unique: std::collections::HashSet<_> = ids.iter().collect();
    assert_eq!(
        unique.len(),
        ids.len(),
        "every device has an address of its own"
    );
    press(&mut a, "Ctrl+Shift+G")?;
    assert_eq!(list(&a).len(), 2 + 8);
    press(&mut a, "Shift+Enter")?;
    assert!(!chosen(&a).on);
    press(&mut a, "Delete")?;
    assert_eq!(list(&a).len(), 2 + 7);
    // All of it was single steps.
    let steps = a.history().1;
    undo_all(&mut a, steps)?;
    assert_eq!(a.now.session.tracks[0].lane, before.tracks[0].lane);
    press(&mut a, "Esc")?;
    assert!(!a.tree_ready());
    Ok(())
}

#[test]
fn everything_on_offer_can_be_added_drawn_and_undone() -> Result<()> {
    let mut a = studio()?;
    let clean = a.now.session.tracks[0].lane.clone();
    // Pads need a drum machine.
    a.nest_add(
        New::Instrument(Some(instruments::Kind::Drums)),
        Where::Instead,
    )?;
    let drums = a.now.session.tracks[0].lane.clone();
    a.nest_list(Where::Behind)?;
    let all = a.nest_entries(None);
    a.desk.palette = None;
    assert!(all.len() > 100, "{}", all.len());
    let mut done = 0;
    for (i, e) in all.iter().enumerate() {
        if e.category == "Plug-in" {
            // It asks for a file, and has a test of its own.
            continue;
        }
        a.nest.wants = Where::Behind;
        let depth = a.undo.len();
        let added = a.nest_run(i);
        if e.category == "Chain" {
            assert!(
                added.is_err() && e.why.is_some(),
                "no container is around yet"
            );
            continue;
        }
        if e.category == "Instrument" {
            assert!(
                added.is_err() && e.why.is_some(),
                "{} went somewhere",
                e.name
            );
            // In place of the one that plays.
            a.nest.wants = Where::Instead;
            a.nest_run(i)?;
        } else {
            added.with_context(|| e.name.clone())?;
            assert!(e.why.is_none(), "{}: {:?}", e.name, e.why);
        }
        done += 1;
        assert_eq!(a.undo.len(), depth + 1, "{} is one step", e.name);
        // Containers show themselves and their pages at every size.
        for (w, h) in [(1440., 900.), (1160., 740.)] {
            a.action(Action::Tab(Tab::Devices))?;
            draw(&mut a, w, h)?;
            if e.category.contains("ontainer") {
                a.nest_open()?;
                draw(&mut a, w, h)?;
                assert!(!a.panel.tools.is_empty(), "{} has a page", e.name);
            }
        }
        a.action(Action::Tab(Tab::Devices))?;
        a.action(Action::Undo)?;
        assert_eq!(a.now.session.tracks[0].lane, drums, "{}", e.name);
        a.nest.cursor = None;
    }
    assert!(done > 100);
    a.action(Action::Undo)?;
    assert_eq!(a.now.session.tracks[0].lane, clean);
    Ok(())
}

#[test]
fn an_instrument_container_has_layers_a_mixer_and_a_page() -> Result<()> {
    let mut a = studio()?;
    a.nest_add(New::Rig(Rig::Layers), Where::Around)?;
    assert_eq!(chosen(&a).item, Item::Rig);
    // Two more layers, one with an instrument of the collection.
    press(&mut a, "Ctrl+Alt+\\")?;
    a.nest_add(New::Layer, Where::Behind)?;
    a.nest_add(New::Instrument(Some(instruments::Kind::Fm)), Where::Behind)?;
    let count = |a: &Studio| {
        a.now.session.tracks[0]
            .lane
            .rig
            .as_ref()
            .map(|r| r.cells.len())
    };
    assert_eq!(count(&a), Some(3));
    let last = chosen(&a);
    assert_eq!(a.way(), last.chain());
    // An effect behind the chosen layer's instrument goes into that layer.
    a.nest_add(New::Module(Sound::Chorus), Where::Behind)?;
    assert_eq!(chosen(&a).way, last.chain());
    press(&mut a, "Ctrl+Alt+Shift+[")?;
    assert!(matches!(chosen(&a).item, Item::Cell(_)));
    assert_ne!(a.way(), last.chain());
    press(&mut a, "Ctrl+Alt+Shift+]")?;
    assert_eq!(a.way(), last.chain());

    press(&mut a, "Ctrl+Shift+Insert")?;
    draw(&mut a, 1440., 900.)?;
    assert!(a.container_open());
    assert_eq!(a.sheet(), Some(controls::Sheet::Container));
    let strips = a.strips();
    assert_eq!(strips.len(), 3);
    assert!(strips[2].chosen);
    // The level of the second layer, dragged down, is one step.
    let steps = a.undo.len();
    let h = hit(&a, Part::Strip(1, Knob::Level));
    let level = strips[1].level.clone().unwrap();
    let before = a.nest_value(&level);
    a.press(h.x + 4., h.y + h.h / 2.)?;
    a.motion(h.x + 4., h.y + h.h / 2. + 30.);
    a.motion(h.x + 4., h.y + h.h / 2. + 60.);
    a.release()?;
    assert!(a.nest_value(&level) < before - 0.1);
    assert_eq!(a.undo.len(), steps + 1);
    for (k, other) in [(Knob::Mute, Knob::Solo), (Knob::Solo, Knob::Mute)] {
        let (x, y) = middle(hit(&a, Part::Strip(0, k)));
        a.press(x, y)?;
        a.release()?;
        draw(&mut a, 1440., 900.)?;
        let s = &a.strips()[0];
        let muted = a.nest_value(s.mute.as_ref().unwrap()) >= 0.5;
        assert!(if k == Knob::Mute { muted } else { s.soloed }, "{other:?}");
    }
    // The curve of a layer's level is one of the track.
    assert!(auto::info(&a.now.session, Owner::Track(0), &level).is_some());
    let (x, y) = middle(hit(&a, Part::Strip(1, Knob::Level)));
    a.modifiers(false, false, true);
    a.press(x, y)?;
    a.modifiers(false, false, false);
    a.release()?;
    assert_eq!(a.tab, Tab::Tools(10), "Alt and a click show the curve");
    Ok(())
}

#[test]
fn a_pad_with_four_corners_is_dragged_in_one_step() -> Result<()> {
    let mut a = studio()?;
    a.nest_add(New::Rig(Rig::Corners), Where::Around)?;
    a.open_container()?;
    draw(&mut a, 1160., 740.)?;
    let h = hit(&a, Part::Pad);
    let steps = a.undo.len();
    a.press(h.x + h.w * 0.5, h.y + h.h * 0.5)?;
    a.motion(h.x + h.w * 0.6, h.y + h.h * 0.3);
    a.motion(h.x + h.w * 0.75, h.y + h.h * 0.25);
    a.release()?;
    let [x, y] = a.corners().unwrap();
    assert!(
        (a.nest_value(&x) - 0.75).abs() < 0.02,
        "{}",
        a.nest_value(&x)
    );
    assert!(
        (a.nest_value(&y) - 0.75).abs() < 0.02,
        "{}",
        a.nest_value(&y)
    );
    assert_eq!(a.undo.len(), steps + 1);
    a.action(Action::Undo)?;
    assert!((a.nest_value(&x) - 0.5).abs() < 0.02);
    Ok(())
}

#[test]
fn rows_are_dragged_between_levels() -> Result<()> {
    let mut a = studio()?;
    for k in [Sound::Eq, Sound::Layers, Sound::DelayPlus] {
        a.nest_add(New::Module(k), Where::Behind)?;
    }
    pick(&mut a, "Effect layers");
    a.nest_add(New::Module(Sound::Chorus), Where::Inside)?;
    let names = list(&a);
    assert_eq!(names.len(), 6, "{names:?}");
    let drag = |a: &mut Studio, from: usize, to: usize, share: f32| -> Result<()> {
        draw(a, 1440., 900.)?;
        let (f, t) = (hit(a, Part::Row(from)), hit(a, Part::Row(to)));
        let x = f.x + f.w - 40.;
        a.press(x, f.y + f.h / 2.)?;
        a.motion(x, f.y + f.h / 2. + 8.);
        a.motion(x, t.y + t.h * share);
        draw(a, 1440., 900.)?;
        a.release()
    };
    // The equalizer goes into the layer, which is the row after the container.
    let layer = names.iter().position(|n| n.starts_with("  Layer")).unwrap();
    drag(&mut a, 1, layer, 0.5)?;
    let now = list(&a);
    assert_eq!(now.len(), 6);
    assert!(
        now.iter()
            .any(|n| n.trim() == names[1] && n.starts_with("    ")),
        "{now:?}"
    );
    // And back out, before the container.
    let at = now.iter().position(|n| n.trim() == names[1]).unwrap();
    drag(&mut a, at, 1, 0.1)?;
    assert_eq!(list(&a), names);
    // A container does not go into itself.
    let before = a.now.session.clone();
    let i = names.iter().position(|n| n == "Effect layers").unwrap();
    drag(&mut a, i, i + 1, 0.5)?;
    assert_eq!(a.now.session.tracks[0].lane, before.tracks[0].lane);
    Ok(())
}

#[test]
fn a_device_moved_between_levels_keeps_its_curve_and_name() -> Result<()> {
    let mut a = studio()?;
    a.nest_add(New::Module(Sound::Eq), Where::Behind)?;
    a.nest_add(New::Rig(Rig::Layers), Where::Around)
        .unwrap_err();
    a.tree_go(Way::default(), Item::Instrument);
    a.nest_add(New::Rig(Rig::Layers), Where::Around)?;
    let eq = a
        .tree()
        .into_iter()
        .find(|r| r.item.family() == Family::Modules);
    let eq = eq.unwrap();
    let Item::Module(id) = eq.item else { panic!() };
    let p = Param::Module {
        module: id,
        kind: Sound::Eq,
        param: 0,
    };
    let track = Owner::Track(0);
    a.param_moved(track, p.clone().under(eq.way), 0.25)?;
    a.arrange_change("Curve", |s| {
        let point = |at, v| auto::Point::new(at, v, auto::Shape::Linear);
        let new = vec![point(0, 0.25), point(48_000, 0.75)];
        auto::store(s, track, &p.clone().under(eq.way), new)
    })?;
    a.tree_go(eq.way, eq.item);
    a.nest_name(eq.way, eq.item, "Warmth")?;
    let cell = a.now.session.tracks[0].lane.rig.as_ref().unwrap().cells[0].id;
    a.tree_go(Way::default(), Item::Cell(cell));
    // Wherever it goes, its curve goes along and its setting stays.
    pick(&mut a, "Warmth");
    let inside = chosen(&a).way == Way::new(&[cell]);
    if inside {
        a.nest_out()?;
    } else {
        a.nest_into()?;
    }
    let moved = chosen(&a);
    assert_eq!(moved.name, "Warmth");
    assert_ne!(moved.way, eq.way);
    let Item::Module(id) = moved.item else {
        panic!()
    };
    let p = Param::Module {
        module: id,
        kind: Sound::Eq,
        param: 0,
    };
    let points = auto::points(&a.now.session, track, &p.clone().under(moved.way));
    assert_eq!(points.map(|p| p.len()), Some(2));
    Ok(())
}
/// The list of containers opens only where there is one that takes what is
/// chosen, and then all of it can be used.
#[test]
fn whatever_offers_containers_goes_into_them() -> Result<()> {
    let mut a = studio()?;
    a.nest_add(New::Notes(Note::Layers), Where::Behind)?;
    a.nest_add(New::Notes(Note::Transpose), Where::Inside)?;
    a.tree_go(Way::default(), Item::Instrument);
    a.nest_add(New::Rig(Rig::Layers), Where::Around)?;
    a.nest_add(New::Module(Sound::Corners), Where::Behind)?;
    a.nest_add(New::Module(Sound::Layers), Where::Inside)?;
    a.nest_add(New::Module(Sound::Drive), Where::Inside)?;
    a.arrange_change("Patch", |s| {
        s.tracks[0].lane.modular = crate::audio::modular::Patch::preset(2);
        Ok(())
    })?;
    let rows = a.tree();
    assert!(rows.len() > 10, "{:?}", list(&a));
    let mut refused = vec![];
    for row in rows {
        a.tree_go(row.way, row.item);
        if let Err(e) = a.nest_list(Where::Around) {
            let i = commands::registry().find("tree.wrap").context("a command")?;
            let why = a.blocked_in(i, &[commands::Context::Tree]);
            assert_eq!(why, Some(format!("{e}").as_str()), "{}", row.name);
            refused.push(row.name);
            continue;
        }
        a.desk.palette = None;
        let offers = a.nest_offers();
        assert!(!offers.is_empty(), "nothing for {}", row.name);
        for new in offers {
            a.tree_go(row.way, row.item);
            let done = a.nest_add(new, Where::Around);
            done.with_context(|| format!("{} into {new:?}", row.name))?;
            undo_all(&mut a, 1)?;
        }
    }
    for name in ["Bottom left", "Top right", "Patch", "Layer 1"] {
        assert!(refused.iter().any(|r| r == name), "{name} of {refused:?}");
    }
    Ok(())
}
#[test]
fn note_effects_nest_like_the_rest() -> Result<()> {
    let mut a = studio()?;
    a.nest_add(New::Notes(Note::Selector), Where::Behind)?;
    a.nest_add(New::Layer, Where::Behind)?;
    a.nest_add(New::Notes(Note::Arpeggiator), Where::Inside)?;
    let row = chosen(&a);
    assert_eq!(row.item.family(), Family::Notes);
    assert_eq!(row.depth, 2, "{:?}", list(&a));
    a.nest_add(New::Notes(Note::Group), Where::Around)?;
    assert_eq!(chosen(&a).depth, 2);
    a.nest_open()?;
    draw(&mut a, 1440., 900.)?;
    assert_eq!(a.tab, Tab::Tools(3));
    a.nest_walk(Studio::tree_up)?;
    draw(&mut a, 1440., 900.)?;
    assert!(
        !a.strips().is_empty(),
        "the mixer of the layers is on the page"
    );
    a.nest_unwrap()?;
    assert!(
        a.now.session.tracks[0]
            .lane
            .sequence
            .as_ref()
            .unwrap()
            .fx
            .all()
            .len()
            >= 2
    );
    Ok(())
}

#[test]
fn containers_go_on_buses_too() -> Result<()> {
    let mut a = studio()?;
    let id = a.now.session.routing.add("Group")?;
    // The first change of a project puts its older notes into clips.
    let track = a.now.session.phrased()?.tracks[0].lane.clone();
    a.open_bus_device(id, 0)?;
    assert!(a.on_bus());
    // Nothing there yet, and nothing that a bus cannot have.
    assert!(a
        .nest_add(New::Module(Sound::Chain), Where::Around)
        .is_err());
    assert!(a.nest_add(New::Rig(Rig::Layers), Where::Behind).is_err());
    a.nest.wants = Where::Behind;
    let all = a.nest_entries(None);
    assert!(all
        .iter()
        .any(|e| e.name == "XY effect" || e.category == "Effect container"));
    assert!(all
        .iter()
        .all(|e| !e.category.contains("Note") && e.why.is_none()));
    a.nest_add(New::Module(Sound::Drive), Where::Behind)?;
    a.nest_add(New::Module(Sound::Echo), Where::Behind)?;
    let effects = |a: &Studio| a.now.session.routing.bus(id).unwrap().effects.clone();
    let two = effects(&a);
    assert_eq!(two.modules.len(), 2);
    assert_eq!(a.sound_at().1.unwrap().kind, Sound::Echo);
    a.nest_add(New::Module(Sound::Layers), Where::Around)?;
    assert_eq!(
        effects(&a).modules[1].chains[0][0].chains[0][0].kind,
        Sound::Echo
    );
    a.nest_add(New::Module(Sound::Gain), Where::Inside)?;
    assert_eq!(a.sound_at().1.unwrap().kind, Sound::Gain);
    assert_eq!(effects(&a).modules[1].chains[0].len(), 2);
    draw(&mut a, 1160., 740.)?;
    // Two layers cannot be one chain. From within the only one it can.
    assert!(a.nest_unwrap().is_err());
    a.action(Action::Undo)?;
    a.nest_unwrap()?;
    assert_eq!(effects(&a).modules, two.modules);
    a.nest_add(New::Module(Sound::Tone), Where::Instead)?;
    assert_eq!(effects(&a).modules.len(), 2);
    assert_eq!(a.now.session.tracks[0].lane, track);
    Ok(())
}

/// The equalizer of a container compares with other channels as well, by the
/// names and in the order that receivers have.
#[test]
fn an_equalizer_in_a_container_compares_with_what_receivers_take() -> Result<()> {
    let mut a = studio()?;
    let find = |a: &Studio, label: &str| {
        let at = a.panel.tools.iter().position(|t| t.label == label);
        at.unwrap_or_else(|| panic!("no {label}"))
    };
    // All that a control goes through until it is back at nothing. Where a
    // click opens a list, a right click goes through backwards.
    let names = |a: &mut Studio, label: &str, d: i32| -> Result<Vec<String>> {
        a.nest_open()?;
        a.refresh_tools(900.);
        let nothing = a.panel.tools[find(a, label)].value.clone();
        let mut all = vec![];
        loop {
            a.adjust(find(a, label), d)?;
            a.refresh_tools(900.);
            let now = a.panel.tools[find(a, label)].value.clone();
            if now == nothing {
                return Ok(all);
            }
            all.push(now);
        }
    };
    a.nest_add(New::Module(Sound::Layers), Where::Behind)?;
    a.nest_add(New::Module(Sound::Receiver), Where::Inside)?;
    assert_eq!(a.sound_at().1.unwrap().kind, Sound::Receiver);
    let takes = names(&mut a, "Takes from", -1)?;
    a.nest_add(New::Module(Sound::EqPlus), Where::Behind)?;
    assert_eq!(a.sound_at().1.unwrap().kind, Sound::EqPlus);
    let undo = a.undo.len();
    let mut compares = names(&mut a, "Reference", 1)?;
    let tracks = a.now.session.tracks.iter().skip(1);
    let tracks: Vec<_> = tracks.map(|t| t.lane.name.clone()).collect();
    assert_eq!(compares[..tracks.len()], tracks);
    // A bus without a device has nothing to show.
    let buses = &a.now.session.routing.buses;
    let empty = buses.iter().filter(|b| b.effects.is_empty());
    compares.extend(empty.map(|b| b.name.clone()));
    assert_eq!(compares.len(), takes.len());
    assert!(takes.iter().all(|t| compares.contains(t)));
    assert_eq!(a.undo.len(), undo, "comparing changes nothing");
    Ok(())
}

#[test]
fn a_receiver_is_told_what_to_take_on_its_page() -> Result<()> {
    use crate::audio::routing::Key;
    let mut a = studio()?;
    assert!(a.now.session.tracks.len() > 1);
    a.nest_add(New::Module(Sound::Receiver), Where::Behind)?;
    a.nest_open()?;
    a.refresh_tools(900.);
    let find = |a: &Studio, label: &str| {
        let at = a.panel.tools.iter().position(|t| t.label == label);
        at.unwrap_or_else(|| panic!("no {label}"))
    };
    let text = |a: &Studio, label: &str| a.panel.tools[find(a, label)].value.clone();
    let turn = |a: &mut Studio, label: &str, d: i32| -> Result<()> {
        let done = a.adjust(find(a, label), d);
        a.refresh_tools(900.);
        done
    };
    assert_eq!(text(&a, "Takes from"), "Nothing");
    assert!(turn(&mut a, "Taken", 1).is_err());
    let depth = a.undo.len();
    let name = a.now.session.tracks[1].lane.name.clone();
    let list = |a: &mut Studio, text: &str| -> Result<()> {
        turn(a, "Takes from", 1)?;
        a.type_text(text)?;
        a.key(keymap::Chord::parse("Enter").unwrap(), false)?;
        a.refresh_tools(900.);
        Ok(())
    };
    list(&mut a, &name)?;
    assert_eq!(a.undo.len(), depth + 1);
    assert_eq!(text(&a, "Takes from"), name);
    let tap = |a: &Studio| a.now.session.tracks[0].lane.sound.modules[0].tap.unwrap();
    assert_eq!(
        tap(&a).key,
        Key::Track(a.now.session.tracks[1].lane.routing.id)
    );
    for want in ["Before fader", "Before devices", "After fader"] {
        turn(&mut a, "Taken", 1)?;
        assert_eq!(text(&a, "Taken"), want);
    }
    turn(&mut a, "Taken", -1)?;
    assert!(tap(&a).first && !tap(&a).pre);
    // The other one cannot take this one in turn: that would be a circle.
    a.now.track = 1;
    a.now.session.tracks[1].lane.sound = Patch::default();
    a.nest_add(New::Module(Sound::Receiver), Where::Behind)?;
    a.nest_open()?;
    a.refresh_tools(900.);
    // The list says so, and going through without it leaves that one out.
    turn(&mut a, "Takes from", 1)?;
    let first = a.now.session.tracks[0].lane.name.clone();
    let rows = &a.desk.palette.as_ref().unwrap().rows;
    let row = rows.iter().find(|r| r.name == first).unwrap();
    assert_eq!(row.why, Some("This would feed back into itself"));
    a.toggle_palette()?;
    let others = a.now.session.tracks.len() + a.now.session.routing.buses.len();
    let mut said = false;
    for _ in 0..others {
        turn(&mut a, "Takes from", -1)?;
        said |= a.status.contains("feed back");
    }
    let own = a.now.session.tracks[0].lane.routing.id;
    let row = a.now.session.tracks[1].lane.sound.modules.last().unwrap();
    assert_ne!(row.tap.map(|t| t.key), Some(Key::Track(own)));
    assert!(said, "{}", a.status);
    draw(&mut a, 1160., 740.)?;
    // On any other device these two are the chains.
    a.nest_add(New::Module(Sound::Layers), Where::Behind)?;
    a.nest_open()?;
    a.refresh_tools(900.);
    find(&a, "Edit chain");
    Ok(())
}

#[test]
fn a_pad_of_the_drum_machine_gets_a_chain_in_the_pad_mixer() -> Result<()> {
    let mut a = studio()?;
    let drums = New::Instrument(Some(instruments::Kind::Drums));
    a.nest_add(drums, Where::Instead)?;
    let clean = a.now.session.tracks[0].lane.clone();
    a.open_instrument()?;
    a.refresh_tools(900.);
    let find = |a: &Studio, label: &str| {
        let at = a.panel.tools.iter().position(|t| t.label == label);
        at.unwrap_or_else(|| panic!("no {label}"))
    };
    let mut turns = 0;
    while !a.panel.tools.iter().any(|t| t.group == "Pad strip") {
        a.adjust(0, 1)?;
        a.refresh_tools(900.);
        turns += 1;
        assert!(turns < 40, "no pad mixer");
    }
    a.midi.inst.pad = 5;
    a.refresh_tools(900.);
    let chain = |a: &Studio| a.panel.tools[find(a, "Chain")].value.clone();
    assert_eq!(chain(&a), "Add");
    draw(&mut a, 1440., 900.)?;
    // From the control, and the next one from the key below the list.
    a.adjust(find(&a, "Chain"), 1)?;
    a.refresh_tools(900.);
    assert!(chain(&a).starts_with("Pad 6"), "{}", chain(&a));
    let pads = |a: &Studio| -> Vec<u8> {
        let rig = a.now.session.tracks[0].lane.rig.as_ref();
        rig.map_or(vec![], |r| r.cells.iter().filter_map(|c| c.pad).collect())
    };
    assert_eq!(pads(&a), [5]);
    assert_eq!(a.way(), Way::default(), "the mixer stays");
    a.midi.inst.pad = 2;
    draw(&mut a, 1160., 740.)?;
    let h = hit(&a, Part::PadAdd);
    let (x, y) = middle(h);
    a.press(x, y)?;
    a.release()?;
    assert_eq!(pads(&a), [5, 2]);
    let all = a.nest_entries(None);
    let at = all
        .iter()
        .position(|e| e.name == "Drive")
        .context("no drive")?;
    a.nest_run(at)?;
    a.desk.palette = None;
    let id = a.now.session.tracks[0].lane.rig.as_ref().unwrap().cells[1].id;
    assert_eq!(a.way(), Way::new(&[id]));
    assert_eq!(a.lane().unwrap().sound.modules[0].kind, Sound::Drive);
    // The strips list it, and a click on the row leads to the device.
    a.walk_to(Way::default());
    a.open_instrument()?;
    a.refresh_tools(900.);
    draw(&mut a, 1440., 900.)?;
    let rows = a.pad_rows(2);
    let depths: Vec<_> = rows.iter().map(|r| r.1.depth).collect();
    assert_eq!(depths, [0, 1, 1]);
    let (x, y) = middle(hit(&a, Part::Row(rows[2].0)));
    a.press(x, y)?;
    a.release()?;
    assert!(a.device_open());
    assert_eq!(a.sound_at().1.unwrap().kind, Sound::Drive);
    // Off again, one after the other, and the container goes with the last.
    a.walk_to(Way::default());
    a.pad_chain(-1)?;
    assert_eq!(pads(&a), [5]);
    assert!(a.pad_chain(-1).is_err(), "it has none any more");
    a.midi.inst.pad = 5;
    a.pad_chain(-1)?;
    let l = &a.now.session.tracks[0].lane;
    assert!(l.rig.is_none());
    assert_eq!(l.sequence, clean.sequence);
    Ok(())
}
/// "Effects" keeps the sound of the pad and asks for what comes behind it.
#[test]
fn a_pad_keeps_its_sound_when_it_gets_effects() -> Result<()> {
    let mut a = studio()?;
    a.now.session.tracks.truncate(1);
    // On an instrument without pads there is nothing to put them behind.
    let id = commands::index("nest.pad-effects");
    assert!(a.perform(id).is_err() || a.pad_cell(0).is_none());
    a.nest_add(
        New::Instrument(Some(instruments::Kind::Drums)),
        Where::Instead,
    )?;
    a.open_instrument()?;
    // The first note plays the third pad.
    let mut kit = a.now.session.tracks[0].sequence()?;
    let key = kit.notes.first().context("no notes")?.key;
    let mut pads = instruments::Patch::new(instruments::Kind::Drums);
    pads.dress(2, 5);
    pads.dress(3, 9);
    pads.set("kit.base", f32::from(key) - 2.);
    kit.play_with(pads);
    a.now.session.reinstrument(0, kit, vec![])?;
    let dir = tempfile::tempdir()?;
    let heard = |a: &Studio| -> Result<Vec<f32>> {
        let path = dir.path().join("mix.wav");
        let _ = std::fs::remove_file(&path);
        crate::audio::export(&a.now.session, &path)?;
        let all: Result<Vec<f32>, _> = hound::WavReader::open(&path)?.into_samples().collect();
        Ok(all?)
    };
    let before = heard(&a)?;
    let clean = a.now.session.clone();
    a.midi.inst.pad = 2;
    a.refresh_tools(900.);
    let mut turns = 0;
    let at = loop {
        let strip = a.panel.tools.iter().any(|t| t.group == "Pad strip");
        let own = |t: &crate::bridge::Tool| t.label == "Effects";
        match a.panel.tools.iter().position(own).filter(|_| strip) {
            Some(at) => break at,
            None => a.adjust(0, 1)?,
        }
        a.refresh_tools(900.);
        turns += 1;
        assert!(turns < 40, "no pad mixer");
    };
    a.adjust(at, 1)?;
    assert!(a.desk.palette.is_some(), "it asks for a device");
    let rig = a.now.session.tracks[0].lane.rig.as_ref();
    let rig = rig.context("no chain")?;
    assert_eq!((rig.cells.len(), rig.cells[0].pad), (1, Some(2)));
    let cell = rig.cells[0].id;
    // The same sound out of the chain, before anything is behind it.
    let same = heard(&a)?;
    assert_eq!(before.len(), same.len());
    let off = before.iter().zip(&same).map(|(a, b)| (a - b).abs());
    let off = off.fold(0f32, f32::max);
    assert!(off < 1e-4, "{off}");
    assert!(before.iter().any(|x| x.abs() > 0.01));
    let drive = a.nest_entries(None);
    let drive = drive.iter().position(|e| e.name == "Drive");
    a.nest_run(drive.context("no drive")?)?;
    a.desk.palette = None;
    assert_eq!(a.way(), Way::new(&[cell]));
    assert_eq!(a.lane().unwrap().sound.modules[0].kind, Sound::Drive);
    assert_ne!(heard(&a)?, same);
    // One step back for the device, and one for the chain.
    a.perform(commands::index("edit.undo"))?;
    a.perform(commands::index("edit.undo"))?;
    assert_eq!(a.now.session.tracks[0].lane, clean.tracks[0].lane);
    // An empty pad says so, and gets nothing.
    a.walk_to(Way::default());
    a.open_instrument()?;
    let kit = &a.now.session.tracks[0].lane.sequence;
    let kit = kit.as_ref().and_then(|q| q.patch.as_deref());
    let kit = kit.context("no kit")?;
    let empty = (0..64).find(|p| kit.pad_name(*p).is_none());
    a.midi.inst.pad = empty.context("no empty pad")?;
    let no = a.pad_effects().expect_err("it is empty");
    assert!(no.to_string().contains("no sound yet"), "{no}");
    assert!(a.now.session.tracks[0].lane.rig.is_none());
    Ok(())
}
/// Tracks play notes from a print of them where they can, and an edit of the
/// tree has to be in that at once.
#[test]
fn what_is_edited_is_heard_at_once() -> Result<()> {
    let mut a = studio()?;
    a.now.session.tracks.truncate(1);
    let dir = tempfile::tempdir()?;
    let heard = |a: &Studio| -> Result<Vec<f32>> {
        let path = dir.path().join("mix.wav");
        let _ = std::fs::remove_file(&path);
        crate::audio::export(&a.now.session, &path)?;
        let all: Result<Vec<f32>, _> = hound::WavReader::open(&path)?.into_samples().collect();
        Ok(all?)
    };
    let far = |a: &[f32], b: &[f32]| -> f32 {
        assert_eq!(a.len(), b.len());
        a.iter()
            .zip(b)
            .map(|(a, b)| (a - b).abs())
            .fold(0., f32::max)
    };
    let start = heard(&a)?;
    assert!(start.iter().any(|x| x.abs() > 0.01));
    // In a container it sounds as before.
    a.nest_add(New::Rig(Rig::Layers), Where::Around)?;
    let wrapped = heard(&a)?;
    assert!(far(&start, &wrapped) < 1e-3, "{}", far(&start, &wrapped));
    // Another layer comes in, and goes again.
    a.nest_add(New::Layer, Where::Behind)?;
    let more = heard(&a)?;
    assert!(far(&start, &more) > 0.01);
    a.nest_delete()?;
    assert!(far(&wrapped, &heard(&a)?) < 1e-6);
    // A note effect in the layer, an octave up.
    let cell = a
        .tree()
        .into_iter()
        .find(|r| matches!(r.item, Item::Cell(_)));
    let cell = cell.context("no layer")?;
    a.tree_go(cell.way, cell.item);
    a.nest_add(New::Notes(Note::Transpose), Where::Inside)?;
    let Item::Notes(effect) = chosen(&a).item else {
        anyhow::bail!("no note effect");
    };
    let own = auto::Param::Notes {
        effect,
        kind: Note::Transpose,
        param: 0,
    };
    let own = own.under(chosen(&a).way);
    let owner = Owner::Track(0);
    assert!(far(&wrapped, &heard(&a)?) < 1e-6);
    let up = auto::info(&a.now.session, owner, &own).context("no address")?;
    a.nest_step(own, 1, false)?;
    assert!(far(&start, &heard(&a)?) > 0.01, "{}", up.name);
    a.nest_delete()?;
    a.nest_unwrap()?;
    assert!(a.now.session.tracks[0].lane.rig.is_none());
    let back = heard(&a)?;
    assert!(far(&start, &back) < 1e-3, "{}", far(&start, &back));
    Ok(())
}

#[test]
fn what_goes_into_a_container_of_instruments_goes_into_its_first_layer() -> Result<()> {
    let mut a = studio()?;
    let refused = a.nest_add(New::Module(Sound::Chorus), Where::Inside);
    assert!(refused.is_err(), "an instrument alone holds nothing");
    assert!(a.now.session.tracks[0].lane.sound.is_empty());
    a.nest_add(New::Rig(Rig::Layers), Where::Around)?;
    let rig = chosen(&a);
    assert_eq!(rig.item, Item::Rig);
    let id = a.now.session.tracks[0].lane.rig.as_ref().unwrap().cells[0].id;
    a.nest_add(New::Module(Sound::Chorus), Where::Inside)?;
    assert_eq!(chosen(&a).way, rig.way.then(id));
    a.tree_go(rig.way, Item::Rig);
    a.nest_add(New::Notes(Note::Transpose), Where::Inside)?;
    assert_eq!(chosen(&a).way, rig.way.then(id));
    let l = &a.now.session.tracks[0].lane;
    assert!(l.sound.is_empty(), "nothing went outside the container");
    Ok(())
}

/// The row of cards starts no later than where its end is in view, also when
/// it had room for fewer before.
#[test]
fn every_card_in_view_has_its_picture() -> Result<()> {
    let mut a = studio()?;
    a.nest_add(New::Module(Sound::TwoWay), Where::Behind)?;
    draw(&mut a, 1440., 900.)?;
    pick(&mut a, "Low");
    a.nest_add(New::Module(Sound::Drive), Where::Inside)?;
    draw(&mut a, 1440., 900.)?;
    assert!(a.viewer.scroll > a.viewer.limit.get(), "no such case");
    draw(&mut a, 1440., 900.)?;
    let cards = a.hits.iter().filter_map(|h| match h.action {
        Action::Device(device::Part::Power(k)) => Some(k),
        _ => None,
    });
    let cards: Vec<_> = cards.collect();
    assert_eq!(cards.len(), 2);
    for k in cards {
        assert!(a.viewer.module(k).is_some(), "no picture on card {k}");
    }
    Ok(())
}

/// A device, a layer and a whole container are deactivated from the list, by
/// key and by a right click on the lamp, and undo is exact to the byte.
#[test]
fn parts_at_any_depth_are_deactivated_in_the_list() -> Result<()> {
    use crate::{audio::sound::Module, paint::audit};
    let dir = tempfile::tempdir()?;
    let bytes = |a: &Studio| -> Result<Vec<u8>> {
        let file = dir.path().join("a.tcs");
        a.now.session.save(&file, true)?;
        Ok(std::fs::read(file)?)
    };
    let mut a = studio()?;
    let named = |kind, name: &str| Module {
        name: name.into(),
        ..Module::new(kind)
    };
    let mut layers = named(Sound::Layers, "Both");
    layers.chains = vec![["Left one", "Right one"]
        .map(|name| Module {
            name: name.into(),
            ..Module::layer(vec![named(Sound::DelayPlus, &format!("{name} echo"))])
        })
        .to_vec()];
    let mut split = named(Sound::BandSplit, "Bands");
    split.chains[0] = vec![layers];
    split.chains[2] = vec![named(Sound::Eq, "Top")];
    let p = &mut a.now.session.tracks[0].lane.sound;
    p.enabled = true;
    p.insert(None, split)?;
    draw(&mut a, 1440., 900.)?;
    // Everything is open, so that the list has all of it.
    for _ in 0..4 {
        for r in a.tree() {
            a.tree_go(r.way, r.item);
            press(&mut a, "Right")?;
        }
    }
    let row = |a: &Studio, name: &str| {
        let all = a.tree();
        let found = all.iter().find(|r| r.name == name);
        found
            .unwrap_or_else(|| panic!("no {name} in {:?}", list(a)))
            .clone()
    };
    let whole = bytes(&a)?;
    let start = a.history().1;
    for name in ["Top", "Left one echo", "Right one", "Both", "Bands"] {
        pick(&mut a, name);
        press(&mut a, "Alt+Shift+J")?;
        assert!(row(&a, name).off, "{name}: {}", a.status);
        // The switch beside it is another one.
        assert!(row(&a, name).on);
        draw(&mut a, 1440., 900.)?;
    }
    assert_eq!(a.history().1, start + 5);
    // What is in them rests as well, and says so.
    assert!(row(&a, "Right one echo").rests && !row(&a, "Right one echo").off);
    audit::begin();
    draw(&mut a, 1440., 900.)?;
    let said = audit::end();
    assert!(said.iter().filter(|t| t.0 == "Deactivated").count() > 0);
    let p = &a.now.session.tracks[0].lane.sound.modules;
    let bands = &p.last().unwrap().chains;
    let both = &bands[0][0];
    assert!(both.off && both.chains[0][1].off && !both.chains[0][0].off);
    assert!(both.chains[0][0].chains[0][0].off && bands[2][0].off);
    undo_all(&mut a, 5)?;
    assert!(bytes(&a)? == whole, "undo left something behind");
    // Several rows at once are one step, and follow the first.
    pick(&mut a, "Left one");
    press(&mut a, "Alt+Shift+J")?;
    press(&mut a, "Left")?;
    press(&mut a, "Shift+Down")?;
    assert_eq!(a.chosen_devices().len(), 2);
    press(&mut a, "Alt+Shift+J")?;
    assert!(!row(&a, "Left one").off && !row(&a, "Right one").off);
    press(&mut a, "Alt+Shift+J")?;
    assert!(row(&a, "Left one").off && row(&a, "Right one").off);
    undo_all(&mut a, 3)?;
    assert!(bytes(&a)? == whole);
    // The lamp: a click is the switch, a right click deactivates.
    pick(&mut a, "Top");
    draw(&mut a, 1440., 900.)?;
    let at = a.tree().iter().position(|r| r.name == "Top").unwrap();
    let (x, y) = middle(hit(&a, Part::Power(at)));
    a.secondary(x, y)?;
    a.release()?;
    assert!(row(&a, "Top").off && row(&a, "Top").on, "{}", a.status);
    // A click on the lamp of a part that rests brings it back first.
    draw(&mut a, 1440., 900.)?;
    a.press(x, y)?;
    a.release()?;
    assert!(!row(&a, "Top").off && row(&a, "Top").on);
    undo_all(&mut a, 2)?;
    assert!(bytes(&a)? == whole);
    Ok(())
}
/// The same for the container of an instrument, one of its layers and a device
/// in there, on the page of the container and in the mixer.
#[test]
fn layers_of_an_instrument_are_deactivated_on_their_page() -> Result<()> {
    let mut a = studio()?;
    a.nest_add(New::Rig(Rig::Layers), Where::Behind)?;
    a.nest_add(New::Layer, Where::Behind)?;
    a.nest_add(New::Module(Sound::DelayPlus), Where::Behind)?;
    let way = chosen(&a).way;
    assert_eq!(way.path().len(), 1);
    let before = a.now.session.tracks[0].clone();
    let r = |a: &Studio| a.now.session.tracks[0].lane.rig.clone().unwrap();
    press(&mut a, "Alt+Shift+J")?;
    let last = |r: &session::rig::Rig| r.cells.last().unwrap().lane.sound.modules[0].off;
    assert!(last(&r(&a)));
    a.open_container()?;
    draw(&mut a, 1440., 900.)?;
    // The chosen layer, then the container itself.
    press(&mut a, "Alt+Shift+J")?;
    let one = r(&a);
    assert!(
        one.off || one.cells.iter().filter(|c| c.off).count() == 1,
        "{}",
        a.status
    );
    draw(&mut a, 1160., 740.)?;
    undo_all(&mut a, 2)?;
    assert!(a.now.session.tracks[0].lane == before.lane);
    Ok(())
}

/// Lanes of settings at any depth: opened from the card of a nested device,
/// heard where they are, at rest with their device, and gone along with it.
#[test]
fn settings_in_containers_have_lanes_like_any_other() -> Result<()> {
    let mut a = studio()?;
    let track = Owner::Track(0);
    a.tree_go(Way::default(), Item::Instrument);
    a.nest_add(New::Rig(Rig::Layers), Where::Around)?;
    let cell = a.now.session.tracks[0].lane.rig.as_ref().unwrap().cells[0].id;
    a.tree_go(Way::default(), Item::Cell(cell));
    a.nest_add(New::Module(Sound::Split), Where::Behind)?;
    let split = chosen(&a);
    let Item::Module(outer) = split.item else {
        panic!("no split: {:?}", list(&a))
    };
    a.tree_go(split.way, Item::Chain(outer, 0));
    a.nest_add(New::Module(Sound::Gain), Where::Behind)?;
    let deep = chosen(&a);
    let Item::Module(id) = deep.item else {
        panic!("no gain: {:?}", list(&a))
    };
    assert_ne!(id, outer);
    // Everything about the track that has a curve can have a lane.
    let all = auto::list(&a.now.session, track);
    let within = |p: &&Param| matches!(p, Param::Within { .. });
    let kinds: Vec<_> = all.iter().filter(within).collect();
    assert!(kinds.len() > 8, "{kinds:?}");
    for p in all.iter().filter(|p| !matches!(p, Param::Tempo)) {
        if auto::fixed(&a.now.session, track, p).is_some() {
            continue;
        }
        let before = a.now.session.clone();
        a.strand_show(track, p.clone())?;
        let shelf = a.now.session.shelf(track);
        assert!(shelf.rows.iter().any(|r| r.param == *p), "{p:?}");
        // The way back to it, from the lane.
        a.strand_device(track, p).with_context(|| format!("{p:?}"))?;
        a.now.session = before;
    }
    // From the page of the nested device its own setting is shown.
    let gain = Param::Module {
        module: id,
        kind: Sound::Gain,
        param: 0,
    };
    let deep_gain = gain.clone().under(deep.way);
    a.param_moved(track, deep_gain.clone(), 0.25)?;
    a.arrange.strands.touched = None;
    a.strand_device(track, &deep_gain)?;
    a.arrange.focus = false;
    draw(&mut a, 1440., 900.)?;
    // Its knob has the focus.
    let knob = (0..200).find(|i| {
        a.panel.focus = Some(*i);
        a.focused().is_some_and(|f| f.1 == deep_gain)
    });
    knob.context("no control for it on its page")?;
    a.perform(commands::index("lanes.show-setting"))
        .context(a.status.clone())?;
    a.panel.focus = None;
    let at = a.arrange.strands.at.clone().context("no lane")?;
    let own = Some((id, deep.way));
    let shown = match at.param.split() {
        (way, Param::Module { module, .. }) => Some((*module, way)),
        _ => None,
    };
    assert_eq!(shown, own, "{:?}", at.param);
    // A point is heard where the device is.
    a.arrange_change("Curve", |s| {
        let all = vec![
            auto::Point::new(0, 0., auto::Shape::Hold),
            auto::Point::new(48_000, 0.9, auto::Shape::Hold),
        ];
        auto::store(s, track, &deep_gain, all)
    })?;
    let dir = tempfile::tempdir()?;
    let heard = |s: &Session, name: &str| -> Result<Vec<u8>> {
        let path = dir.path().join(name);
        crate::audio::export(s, &path)?;
        Ok(std::fs::read(path)?)
    };
    let with = heard(&a.now.session, "with.wav")?;
    let mut deaf = a.now.session.clone();
    deaf.with_shelf(track, |f| f.deaf = true);
    assert!(heard(&deaf, "deaf.wav")? != with);
    // With its device, or anything around it, the lane rests and is kept.
    let rests = |a: &Studio| a.now.session.setting_rests(track, &deep_gain);
    assert!(!rests(&a));
    for (way, item) in [
        (deep.way, deep.item),
        (split.way, split.item),
        (Way::default(), Item::Cell(cell)),
        (Way::default(), Item::Rig),
    ] {
        a.item_rest(way, item, true)?;
        assert!(rests(&a), "{item:?}: {}", a.status);
        draw(&mut a, 1440., 900.)?;
        assert!(auto::points(&a.now.session, track, &deep_gain).is_some());
        // The strip of the track has nothing to do with it.
        assert!(!a.now.session.setting_rests(track, &Param::Volume));
        a.item_rest(way, item, false)?;
        assert!(!rests(&a), "{item:?}");
    }
    assert!(heard(&a.now.session, "again.wav")? == with);
    // Out of its container it takes curve and lane along.
    let steps = a.undo.len();
    a.tree_go(deep.way, deep.item);
    a.nest_out()?;
    let now = chosen(&a);
    let Item::Module(id) = now.item else { panic!() };
    let p = Param::Module {
        module: id,
        kind: Sound::Gain,
        param: 0,
    };
    let p = p.under(now.way);
    assert_eq!(auto::points(&a.now.session, track, &p).map(|p| p.len()), Some(2));
    let rows = &a.now.session.shelf(track).rows;
    assert!(rows.iter().any(|r| r.param == p), "{rows:?}");
    // A copy has the settings and no curve.
    a.nest_copy()?;
    a.nest_paste()?;
    let copy = chosen(&a);
    let Item::Module(new) = copy.item else { panic!() };
    assert_ne!(new, id);
    let p = Param::Module {
        module: new,
        kind: Sound::Gain,
        param: 0,
    };
    assert!(auto::points(&a.now.session, track, &p.under(copy.way)).is_none());
    let n = a.undo.len() - steps;
    undo_all(&mut a, n)?;
    assert!(heard(&a.now.session, "last.wav")? == with);
    Ok(())
}

/// One value goes to every layer: by the button, by the pointer and by name.
#[test]
fn a_value_goes_to_all_layers_in_one_step() -> Result<()> {
    let mut a = studio()?;
    let layer = |id: u16, kinds: &[Sound]| {
        let mut m = crate::audio::sound::Module::new(Sound::Layer);
        m.id = id;
        let all = kinds.iter().enumerate().map(|(i, k)| {
            let mut m = crate::audio::sound::Module::new(*k);
            m.id = id + 1 + i as u16;
            m
        });
        m.chains[0] = all.collect();
        m
    };
    let mut all = crate::audio::sound::Module::new(Sound::Layers);
    all.id = 1;
    all.chains[0] = vec![
        layer(10, &[Sound::Lowpass]),
        layer(20, &[Sound::Lowpass]),
        layer(30, &[Sound::Drive]),
        layer(40, &[Sound::Lowpass]),
    ];
    all.chains[0][2].name = "Rough".into();
    let t = &mut a.now.session.tracks[0];
    t.lane.sound = Patch {
        enabled: true,
        modules: vec![all],
        ..Patch::default()
    };
    a.now.session.check_whole()?;
    draw(&mut a, 1440., 900.)?;
    let run = commands::index("nest.value-layers");
    let why = |a: &Studio| a.blocked_in(run, &a.layers());
    // The control of a layer comes first here, then that of the filter in it.
    let row = a.tree().into_iter().find(|r| r.item == Item::Module(21));
    let row = row.context("no filter")?;
    a.nest_show(&row)?;
    draw(&mut a, 1440., 900.)?;
    let cutoff = |id| auto::Param::Module {
        module: id,
        kind: Sound::Lowpass,
        param: 1,
    };
    let track = Owner::Track(0);
    let knob = |a: &Studio| {
        let hits = a.hits.iter().rev();
        let mut mine = hits.filter(|h| a.parameter(h.action) == Some((track, cutoff(21))));
        mine.next().copied().map(middle).context("no cutoff on screen")
    };
    auto::write(&mut a.now.session, track, &cutoff(21), 0.35)?;
    let read = |a: &Studio, id| auto::read(&a.now.session, track, &cutoff(id));
    let old = [11, 41].map(|id| read(&a, id));
    let steps = a.undo.len();
    let (x, y) = knob(&a)?;
    a.modifiers(false, false, true);
    a.secondary(x, y)?;
    a.modifiers(false, false, false);
    assert_eq!([11, 41].map(|id| read(&a, id)), [read(&a, 21); 2]);
    assert_eq!(a.undo.len(), steps + 1);
    for part in ["in 2 more layers", "“Rough” has no such device"] {
        assert!(a.status.contains(part), "{}", a.status);
    }
    // Once more there is nothing to do.
    let (x, y) = knob(&a)?;
    a.modifiers(false, false, true);
    a.secondary(x, y)?;
    a.modifiers(false, false, false);
    assert_eq!(a.undo.len(), steps + 1);
    assert!(a.status.contains("already"), "{}", a.status);
    a.action(Action::Undo)?;
    assert_eq!([11, 41].map(|id| read(&a, id)), old);

    // The command and the button take the control that has the focus.
    while a.focused_parameter() != Some((track, cutoff(21))) {
        let before = a.panel.focus;
        a.perform(commands::index("focus.next"))?;
        ensure!(a.panel.focus != before, "no control can be reached");
    }
    assert_eq!(why(&a), None);
    a.perform(run)?;
    assert_eq!([11, 41].map(|id| read(&a, id)), [read(&a, 21); 2]);
    a.action(Action::Undo)?;
    assert_eq!([11, 41].map(|id| read(&a, id)), old);
    for (w, h) in [(1440., 900.), (1160., 740.)] {
        draw(&mut a, w, h)?;
        if a.tab != Tab::Devices {
            a.action(Action::Tab(Tab::Devices))?;
            draw(&mut a, w, h)?;
        }
        for b in panel::Button::ALL {
            let h = hit(&a, Part::Do(b));
            assert!(h.w > 20. && !b.about().is_empty());
        }
    }
    // Outside of all layers it says so.
    let t = &mut a.now.session.tracks[0];
    t.lane.sound.modules = vec![crate::audio::sound::Module::new(Sound::Lowpass)];
    t.lane.sound.modules[0].id = 21;
    draw(&mut a, 1440., 900.)?;
    let told = a.value_across(track, cutoff(21)).unwrap_err().to_string();
    assert!(told.contains("not in a layer"), "{told}");
    // Messages from outside cannot do it, as little as other edits of devices.
    assert!(!crate::studio::control::net::host::allowed("nest.value-layers"));
    Ok(())
}

/// The cards stand as the signal goes, which is the order of the list beside
/// them: an insert plays behind every device of the sound.
#[test]
fn cards_stand_in_the_order_of_the_signal() -> Result<()> {
    let mut a = Studio::new(None)?;
    let devices = &mut a.now.session.tracks[0].lane.sound;
    devices.enabled = true;
    devices.insert(None, sound::Module::new(Sound::Compressor))?;
    a.tidy();
    a.action(Action::Tab(Tab::Devices))?;
    a.tick()?;
    draw(&mut a, 1440., 900.)?;
    let left = |a: &Studio, what: Action| {
        let all = a.hits.iter().filter(|h| h.action == what);
        all.map(|h| h.x).reduce(f32::min).expect("its card")
    };
    let card = left(&a, Action::Device(device::Part::Open(0)));
    let inserts: Vec<f32> = (0..3).map(|i| left(&a, Action::ToggleFx(i))).collect();
    assert!(card < inserts[0] && inserts.is_sorted(), "{card} {inserts:?}");
    let rows = a.tree();
    let at = |f: fn(&Item) -> bool| rows.iter().position(|r| f(&r.item)).unwrap();
    assert!(at(|i| matches!(i, Item::Module(_))) < at(|i| matches!(i, Item::Insert(0))));
    Ok(())
}

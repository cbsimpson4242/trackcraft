// SPDX-License-Identifier: GPL-3.0-or-later
//! Cards on their way: along the row, into and out of what holds devices, to
//! other tracks and strips, as a move and as a copy, with what named them, and
//! with the reason where a place refuses them.
use super::{
    drag::Mark,
    edits::{New, Where},
    row_tests::{draw, middle, names, press},
    tests::studio,
    tree::Item,
    *,
};
use crate::{
    audio::{
        automation::{self as auto, Owner, Point, Shape},
        modulation::{self, Home},
        routing::Key as Source,
        sound::Kind as Sound,
    },
    session::{control, notefx::Kind as Note, rig::Kind as Rig},
};

const WIDE: (f32, f32) = (1440., 900.);

/// The middle of the title of a card, by its name.
fn title(a: &Studio, name: &str) -> (f32, f32) {
    let p = a.plan();
    let i = p.rows.iter().position(|r| r.name == name);
    let i = i.unwrap_or_else(|| panic!("no {name} in {:?}", names(a)));
    let action = match p.rows[i].item {
        Item::Module(id) => {
            let n = a.lane().unwrap().sound.index_of(id).unwrap();
            Action::Device(device::Part::Open(n))
        }
        _ => Action::Nest(Part::Card(i)),
    };
    let h = a.hits.iter().find(|h| h.action == action);
    let h = h.unwrap_or_else(|| panic!("no card {name}"));
    (h.x + h.w / 2., h.y + 14.)
}
/// The gap ahead of a card.
fn ahead(a: &Studio, name: &str) -> (f32, f32) {
    let p = a.plan();
    let item = p.rows.iter().find(|r| r.name == name).unwrap().item;
    let i = p.gaps.iter().position(|g| g.seat.right == Some(item)).unwrap();
    middle(a, Action::Nest(Part::Gap(i)))
}
/// The gap behind everything.
fn end(a: &Studio) -> (f32, f32) {
    middle(a, Action::Nest(Part::Gap(a.plan().gaps.len() - 1)))
}
fn drag(a: &mut Studio, from: (f32, f32), to: (f32, f32), copy: bool) -> Result<String> {
    a.press(from.0, from.1)?;
    a.modifiers(false, copy, false);
    a.motion(from.0 + 8., from.1);
    a.motion(to.0, to.1);
    let says = a.status.clone();
    draw(a, WIDE, "drag")?;
    a.release()?;
    a.modifiers(false, false, false);
    draw(a, WIDE, "dropped")?;
    Ok(says)
}
fn add(a: &mut Studio, kinds: &[Sound]) -> Result<()> {
    for k in kinds {
        a.nest_add(New::Module(*k), Where::Behind)?;
    }
    Ok(())
}
/// What the row holds without note effects and the instrument.
fn sounds(a: &Studio) -> Vec<String> {
    let all = a.now.session.tracks[a.now.track].lane.sound.modules.iter();
    all.map(|m| m.title()).collect()
}

#[test]
fn a_card_is_dragged_along_the_row_and_copied_in_one_step_each() -> Result<()> {
    let mut a = studio()?;
    add(&mut a, &[Sound::Eq, Sound::Drive, Sound::Gain])?;
    draw(&mut a, WIDE, "before")?;
    assert_eq!(sounds(&a), ["EQ", "Drive", "Gain"]);
    let (before, steps) = (a.now.session.clone(), a.history().1);
    let (from, to) = (title(&a, "Gain"), ahead(&a, "EQ"));
    let says = drag(&mut a, from, to, false)?;
    assert!(says.starts_with("Move Gain between Synth and EQ"), "{says}");
    assert_eq!(sounds(&a), ["Gain", "EQ", "Drive"]);
    assert_eq!(a.history().1, steps + 1);
    assert_eq!(a.chosen_device().unwrap().name, "Gain");
    assert!(!a.device_open(), "a card that was dragged opens no page");
    a.action(Action::Undo)?;
    assert!(a.now.session.tracks[0].lane == before.tracks[0].lane);
    // To where it is already nothing happens.
    draw(&mut a, WIDE, "before")?;
    let steps = a.history().1;
    let (from, to) = (title(&a, "Gain"), end(&a));
    drag(&mut a, from, to, false)?;
    assert_eq!((a.history().1, sounds(&a).len()), (steps, 3));
    // With Ctrl a copy goes there, and may stand beside the first.
    let (from, to) = (title(&a, "EQ"), end(&a));
    let says = drag(&mut a, from, to, true)?;
    assert!(says.starts_with("Copy EQ behind Gain"), "{says}");
    assert_eq!(sounds(&a), ["EQ", "Drive", "Gain", "EQ"]);
    assert_eq!(a.history().1, steps + 1);
    a.action(Action::Undo)?;
    assert!(a.now.session.tracks[0].lane == before.tracks[0].lane);
    // Esc leaves it where it was, and so does nothing below it.
    draw(&mut a, WIDE, "before")?;
    let (x, y) = title(&a, "Gain");
    a.press(x, y)?;
    let (to, _) = ahead(&a, "EQ");
    a.motion(to, y);
    assert!(a.carrying().is_some_and(|o| !o.copy));
    // Ctrl counts as well when it comes while the pointer rests.
    a.modifiers(false, true, false);
    a.carry_tick();
    assert!(a.carrying().is_some_and(|o| o.copy));
    a.modifiers(false, false, false);
    a.carry_tick();
    assert!(a.carrying().is_some_and(|o| !o.copy));
    press(&mut a, &["Esc"])?;
    assert!(a.nest.carry.is_none());
    a.release()?;
    assert_eq!(sounds(&a), ["EQ", "Drive", "Gain"]);
    // A click opens the page once the button is up.
    a.press(x, y)?;
    assert!(!a.device_open());
    a.release()?;
    assert!(a.device_open());
    Ok(())
}

#[test]
fn a_card_goes_into_containers_and_out_of_them_by_pointer_and_by_keys() -> Result<()> {
    for (kind, chain) in [
        (Sound::Chain, "Chain"),
        (Sound::Split, "Chain A"),
        (Sound::TwoWay, "Low"),
        (Sound::DelayPlus, "Feedback"),
        (Sound::Reverb, "Wet"),
    ] {
        let mut a = studio()?;
        add(&mut a, &[Sound::Gain, kind])?;
        let all = a.tree_whole(0);
        let holder = all.iter().find(|r| matches!(r.item, Item::Module(_)) && r.name != "Gain");
        let holder = holder.unwrap().clone();
        a.nest.folds.insert((0, Way::default(), holder.item), false);
        draw(&mut a, WIDE, "before")?;
        let before = a.now.session.clone();
        let within = |a: &Studio| {
            let m = &a.now.session.tracks[0].lane.sound.modules;
            let inner: Vec<Vec<Sound>> = m
                .iter()
                .find(|m| m.kind == kind)
                .map(|m| m.chains.iter().map(|c| c.iter().map(|m| m.kind).collect()).collect())
                .unwrap();
            (m.len(), inner.concat())
        };
        // Onto the card of the container.
        let chained = a.plan().rows.iter().find(|r| r.name == chain).map(|r| r.name.clone());
        let onto = chained.unwrap_or(holder.name.clone());
        let (from, mut to) = (title(&a, "Gain"), title(&a, &onto));
        to.1 += 30.;
        let says = drag(&mut a, from, to, false)?;
        assert!(says.contains(&format!("inside {onto}")), "{kind:?}: {says}");
        assert_eq!(within(&a), (1, vec![Sound::Gain]), "{kind:?}");
        // Out again, to the end of the row.
        let (from, to) = (title(&a, "Gain"), end(&a));
        drag(&mut a, from, to, false)?;
        assert_eq!(within(&a), (2, vec![]), "{kind:?}");
        a.action(Action::Undo)?;
        a.action(Action::Undo)?;
        assert!(a.now.session.tracks[0].lane == before.tracks[0].lane, "{kind:?}");
        // The same with keys.
        press(&mut a, &["Ctrl+Shift+1"])?;
        if !a.cards_ready() {
            press(&mut a, &["Ctrl+Shift+1"])?;
        }
        let gain = all.iter().find(|r| r.name == "Gain").unwrap().item;
        a.tree_go(Way::default(), gain);
        press(&mut a, &["Alt+Down"])?;
        assert_eq!(within(&a), (1, vec![Sound::Gain]), "{kind:?}");
        press(&mut a, &["Alt+Up"])?;
        assert_eq!(within(&a), (2, vec![]), "{kind:?}");
        press(&mut a, &["Alt+Left"])?;
        assert_eq!(a.now.session.tracks[0].lane.sound.modules[0].kind, Sound::Gain);
    }
    Ok(())
}

#[test]
fn a_place_that_refuses_a_card_says_why_while_it_is_above() -> Result<()> {
    let mut a = studio()?;
    add(&mut a, &[Sound::Chain, Sound::Gain])?;
    a.nest_add(New::Notes(Note::Chord), Where::Behind)?;
    draw(&mut a, WIDE, "before")?;
    let steps = a.history().1;
    let refused = |a: &mut Studio, name: &str, to: (f32, f32), copy: bool| -> Result<String> {
        let from = title(a, name);
        a.press(from.0, from.1)?;
        a.modifiers(false, copy, false);
        a.motion(from.0 + 8., from.1);
        a.motion(to.0, to.1);
        let over = a.carrying().context("nothing below")?.clone();
        draw(a, WIDE, "refused")?;
        a.release()?;
        a.modifiers(false, false, false);
        draw(a, WIDE, "before")?;
        let why = over.to.err().context("it would go there")?;
        assert_eq!(a.status, why, "the same is said once it was let go");
        Ok(why)
    };
    let to = end(&a);
    let why = refused(&mut a, "Multi-note", to, false)?;
    assert!(why.contains("ahead of the instrument"), "{why}");
    let to = ahead(&a, "Multi-note");
    let why = refused(&mut a, "Gain", to, false)?;
    assert!(why.contains("behind the instrument"), "{why}");
    let to = end(&a);
    let why = refused(&mut a, "Synth", to, false)?;
    assert!(why.contains("plays the notes here already"), "{why}");
    // A container into itself.
    let p = a.plan();
    let inner = p.gaps.iter().position(|g| g.depth == 1).unwrap();
    let to = middle(&a, Action::Nest(Part::Gap(inner)));
    let why = refused(&mut a, "Chain", to, false)?;
    assert!(why.contains("into itself"), "{why}");
    // A track that plays notes of its own needs no second instrument.
    let to = middle(&a, Action::Select(5));
    let why = refused(&mut a, "Synth", to, true)?;
    assert!(why.contains("plays the notes here already"), "{why}");
    assert_eq!(a.history().1, steps, "nothing has changed");
    Ok(())
}

/// A curve on a setting, a modulator that lives on the device, one beside it
/// that moves it, and a controller.
fn name_it(a: &mut Studio, p: &Param, home: Home) -> Result<()> {
    let s = &mut a.now.session;
    let track = Owner::Track(0);
    let points = [(0, 0.2), (90_000, 0.8)].map(|p| Point::new(p.0, p.1, Shape::Linear));
    auto::store(s, track, p, points.into())?;
    s.make_block(track, p, (24_000, 48_000))?;
    for home in [home, Home::Track] {
        let m = modulation::Modulator::new(modulation::Kind::Lfo, home);
        let k = modulation::all_mut_in(s, track, Way::default()).context("none")?.add(m)?;
        modulation::assign_in(s, track, Way::default(), k, 0, p, 0.2)?;
    }
    let id = s.track_id(0)?;
    let signal = control::Signal::Cc(20);
    let from = control::Source { port: String::new(), channel: None, signal };
    s.mappings.push(control::Mapping::new(from, control::Goal::Track(id, p.clone())));
    a.tidy();
    Ok(())
}
/// Curves, clips of curves, routes and mappings of a track that are about it.
fn named(a: &Studio, i: usize, of: &dyn Fn(&Param) -> bool) -> [usize; 4] {
    let mut s = a.now.session.clone();
    let id = s.track_id(i).unwrap();
    let l = &s.tracks[i].lane;
    let routes = l.modulation.list.iter().flat_map(|m| &m.routes);
    let mapped = s.mappings.iter().filter(|m| match &m.to {
        control::Goal::Track(t, p) => *t == id && of(p),
        _ => false,
    });
    [
        l.curves.iter().filter(|c| of(&c.param)).count(),
        s.shelf(Owner::Track(i)).clips.iter().filter(|c| of(&c.param)).count(),
        routes.filter(|r| of(&r.to)).count(),
        mapped.count(),
    ]
}

#[test]
fn a_card_takes_everything_that_names_it_to_another_track() -> Result<()> {
    let sound = |p: &Param| matches!(p, Param::Module { kind: Sound::Gain, .. });
    let notes = |p: &Param| matches!(p, Param::Notes { kind: Note::Echo, .. });
    for keys in [false, true] {
        for note in [false, true] {
            let mut a = studio()?;
            // The next track has notes as well.
            a.now.session.tracks.swap(1, 5);
            a.tidy();
            let (p, home, name) = match note {
                false => {
                    add(&mut a, &[Sound::Gain])?;
                    let id = a.now.session.tracks[0].lane.sound.modules[0].id;
                    let p = Param::Module { module: id, param: 0, kind: Sound::Gain };
                    (p, Home::Module(id), "Gain")
                }
                true => {
                    a.nest_add(New::Notes(Note::Echo), Where::Behind)?;
                    let Item::Notes(id) = a.chosen_device().unwrap().item else {
                        panic!("no note effect");
                    };
                    let p = Param::Notes { effect: id, param: 1, kind: Note::Echo };
                    (p, Home::Notes(id), "Note echo")
                }
            };
            let of: &dyn Fn(&Param) -> bool = if note { &notes } else { &sound };
            name_it(&mut a, &p, home)?;
            draw(&mut a, WIDE, "before")?;
            let was = named(&a, 0, of);
            assert_eq!(was, [1, 1, 2, 1], "{name}");
            let (before, steps) = (a.now.session.clone(), a.history().1);
            let to = 1;
            if keys {
                press(&mut a, &["Ctrl+Shift+1"])?;
                if !a.cards_ready() {
                    press(&mut a, &["Ctrl+Shift+1"])?;
                }
                press(&mut a, &["Alt+Shift+Down"])?;
            } else {
                let (from, to) = (title(&a, name), middle(&a, Action::Select(1)));
                let says = drag(&mut a, from, to, false)?;
                assert!(says.contains("to Bell Echo"), "{says}");
            }
            assert_eq!(named(&a, 0, of), [0; 4], "{name}");
            assert_eq!(named(&a, to, of), was, "{name}: {}", a.status);
            assert_eq!((a.now.track, a.history().1), (to, steps + 1));
            assert_eq!(a.chosen_device().unwrap().name, name);
            a.action(Action::Undo)?;
            assert!(a.now.session.tracks[0].lane == before.tracks[0].lane);
            assert!(a.now.session.tracks[to].lane == before.tracks[to].lane);
            assert!(a.now.session.mappings == before.mappings);
        }
    }
    Ok(())
}

#[test]
fn a_card_goes_to_a_strip_of_the_mixer_and_a_ring_is_refused() -> Result<()> {
    let mut a = studio()?;
    add(&mut a, &[Sound::Gain, Sound::CompPlus])?;
    let hall = a.now.session.routing.add("Hall")?;
    a.now.session.routing.buses[0].effects.enabled = true;
    let comp = &mut a.now.session.tracks[0].lane.sound.modules[1];
    let (i, outside) = comp.kind.key_setting().unwrap();
    comp.params[i] = outside;
    comp.tap =
        Some(crate::audio::plugins::Tap { key: Source::Bus(hall), pre: false, first: false });
    a.tidy();
    draw(&mut a, WIDE, "before")?;
    let (gain, comp) = (title(&a, "Gain"), title(&a, "Compressor"));
    let tab = middle(&a, Action::Tab(Tab::Mixer));
    // With the card held on its tab for a moment the mixer opens.
    let to_mixer = |a: &mut Studio, from: (f32, f32)| -> Result<()> {
        a.press(from.0, from.1)?;
        a.motion(from.0 + 8., from.1);
        a.motion(tab.0, tab.1);
        draw(a, WIDE, "waits")?;
        assert!(a.tab == Tab::Devices && a.carry_waits());
        a.carry_wait_over();
        draw(a, WIDE, "mixer")?;
        assert!(a.tab == Tab::Mixer);
        Ok(())
    };
    to_mixer(&mut a, gain)?;
    let n = a.mixer.strips.iter().position(|s| s.name == "Hall").unwrap() as u16;
    let strip = middle(&a, Action::Strip(mixer::Part::Select(n)));
    a.motion(strip.0, strip.1);
    let over = a.carrying().unwrap().clone();
    assert!(over.to.is_ok() && over.name == "to Hall", "{}: {:?}", over.name, over.to.err());
    draw(&mut a, WIDE, "strip")?;
    a.release()?;
    let bus = |a: &Studio| a.now.session.routing.buses[0].effects.modules.len();
    assert_eq!((bus(&a), sounds(&a)), (1, vec![Sound::CompPlus.name().to_string()]));
    a.action(Action::Undo)?;
    assert_eq!(bus(&a), 0);
    a.tab = Tab::Devices;
    draw(&mut a, WIDE, "before")?;
    // A bus that listens to itself would be a ring.
    to_mixer(&mut a, comp)?;
    a.motion(strip.0, strip.1);
    let over = a.carrying().unwrap().clone();
    assert!(matches!(over.mark, Mark::Area(_)));
    let why = over.to.expect_err("a ring");
    assert!(why.contains("Hall"), "{why}");
    a.release()?;
    assert_eq!((bus(&a), sounds(&a).len()), (0, 2));
    Ok(())
}

#[test]
fn layers_and_instruments_are_carried_where_they_can_stand() -> Result<()> {
    let mut a = studio()?;
    a.nest_add(New::Rig(Rig::Layers), Where::Around)?;
    a.nest_add(New::Layer, Where::Inside)?;
    a.tree_go(Way::default(), Item::Rig);
    draw(&mut a, WIDE, "layers")?;
    let cells = |a: &Studio| -> Vec<u16> {
        let r = a.now.session.tracks[0].lane.rig.as_ref().unwrap();
        r.cells.iter().map(|c| c.id).collect()
    };
    let was = cells(&a);
    assert_eq!(was.len(), 2);
    let p = a.plan();
    let card = |id: u16| p.rows.iter().position(|r| r.item == Item::Cell(id)).unwrap();
    let from = middle(&a, Action::Nest(Part::Card(card(was[1]))));
    let first = p.gaps.iter().position(|g| g.seat.right == Some(Item::Cell(was[0])));
    let to = middle(&a, Action::Nest(Part::Gap(first.unwrap())));
    drag(&mut a, from, to, false)?;
    assert_eq!(cells(&a), [was[1], was[0]]);
    let says = drag(&mut a, from, to, true)?;
    assert_eq!(cells(&a).len(), 3, "{says}: {}", a.status);
    // A sound device goes into a layer, and out of it behind the container.
    a.tree_go(Way::default(), Item::Rig);
    a.nest_add(New::Module(Sound::Gain), Where::Behind)?;
    draw(&mut a, WIDE, "layers")?;
    let p = a.plan();
    let id = cells(&a)[0];
    let i = p.rows.iter().position(|r| r.item == Item::Cell(id)).unwrap();
    let (from, to) = (title(&a, "Gain"), middle(&a, Action::Nest(Part::Card(i))));
    drag(&mut a, from, to, false)?;
    let l = &a.now.session.tracks[0].lane;
    assert!(l.sound.modules.is_empty(), "{}", a.status);
    assert_eq!(l.rig.as_ref().unwrap().cells[0].lane.sound.modules.len(), 1);
    Ok(())
}

/// Held on a track for a moment, the row of that track comes up, and the card
/// goes exactly where it is wanted there.
#[test]
fn a_card_goes_to_a_place_in_the_row_of_another_track() -> Result<()> {
    let mut a = studio()?;
    add(&mut a, &[Sound::Gain])?;
    let t = &mut a.now.session.tracks[5].lane;
    t.chain.clear();
    t.sound = Default::default();
    a.now.track = 5;
    a.tidy();
    add(&mut a, &[Sound::Eq, Sound::Drive])?;
    a.now.track = 0;
    a.tidy();
    for keep in [false, true] {
        draw(&mut a, WIDE, "before")?;
        let (x, y) = title(&a, "Gain");
        let (tx, ty) = middle(&a, Action::Select(5));
        a.press(x, y)?;
        a.motion(x + 8., y);
        a.motion(tx, ty);
        draw(&mut a, WIDE, "waits")?;
        a.carry_wait_over();
        draw(&mut a, WIDE, "other")?;
        assert_eq!(a.now.track, 5);
        let to = ahead(&a, "Drive");
        a.motion(to.0, to.1);
        if keep {
            press(&mut a, &["Esc"])?;
            a.release()?;
            assert_eq!(a.now.track, 0, "back to where it is from");
            assert_eq!(sounds(&a), ["Gain"]);
            continue;
        }
        draw(&mut a, WIDE, "other-over")?;
        a.release()?;
        assert_eq!(sounds(&a), ["EQ", "Gain", "Drive"]);
        assert!(a.now.session.tracks[0].lane.sound.modules.is_empty());
        a.action(Action::Undo)?;
        a.now.track = 0;
        a.tidy();
    }
    Ok(())
}

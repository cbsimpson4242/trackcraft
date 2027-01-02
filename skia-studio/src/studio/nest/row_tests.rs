// SPDX-License-Identifier: GPL-3.0-or-later
//! The row of devices: which gaps there are, what goes into each, and what it
//! says where nothing does.
use super::{
    edits::{New, Place, Where},
    row::{self, Gap, Plan, Seat},
    tests::studio,
    tree::Item,
    *,
};
use skia_safe::{surfaces, EncodedImageFormat};
use crate::{
    paint, workspace,
    audio::{
        automation::Owner,
        sound::{Kind as Sound, Module, MAX_MODULES},
    },
    session::{
        notefx::{Device as NoteDevice, Kind as Note},
        preset::{rack::Rack, Kind, Site},
        rig::Kind as Rig,
    },
};

/// Draw it, and keep the picture where `ROW_PICTURES` says.
pub(super) fn draw(a: &mut Studio, (w, h): (f32, f32), name: &str) -> Result<()> {
    a.tick()?;
    a.refresh_tools(h);
    let mut surface = surfaces::raster_n32_premul((w as i32, h as i32)).unwrap();
    let mut hits = vec![];
    let fonts = &paint::Fonts::new()?;
    let canvas = surface.canvas();
    let mut d = paint::Draw { canvas, fonts, hits: &mut hits, sx: 1., sy: 1. };
    workspace::draw(&mut d, &a.view(), w, h);
    a.hits = hits;
    if let Ok(to) = std::env::var("ROW_PICTURES") {
        let image = surface.image_snapshot();
        let data = image.encode(None, EncodedImageFormat::PNG, None);
        std::fs::write(format!("{to}/{name}.png"), data.unwrap().as_bytes())?;
    }
    Ok(())
}
pub(super) fn press(a: &mut Studio, keys: &[&str]) -> Result<()> {
    for key in keys {
        let chord = keymap::Chord::parse(key).context("no such key")?;
        let held = |m| chord.mods & m != 0;
        a.modifiers(held(keymap::SHIFT), held(keymap::CTRL), held(keymap::ALT));
        let done = a.key(chord, false);
        a.modifiers(false, false, false);
        done.with_context(|| format!("{key} was refused"))?;
    }
    Ok(())
}
pub(super) fn middle(a: &Studio, action: Action) -> (f32, f32) {
    let h = a.hits.iter().rev().find(|h| h.action == action);
    let h = h.unwrap_or_else(|| panic!("no {action:?} on screen"));
    (h.x + h.w / 2., h.y + h.h / 2.)
}

#[test]
fn the_row_is_walked_with_keys_and_its_gaps_open_the_browser() -> Result<()> {
    let mut a = studio()?;
    for kind in [Sound::Eq, Sound::Chain] {
        a.nest_add(New::Module(kind), Where::Behind)?;
    }
    a.nest_add(New::Module(Sound::Reverb), Where::Inside)?;
    a.nest_add(New::Notes(Note::Chord), Where::Behind)?;
    draw(&mut a, (1440., 900.), "row")?;
    draw(&mut a, (1160., 740.), "row-small")?;
    // From the list to the row with the same key, and along the cards.
    press(&mut a, &["Ctrl+Shift+1"])?;
    assert!(a.cards_ready() && !a.tree_ready());
    assert_eq!(a.layers()[0], commands::Context::Cards);
    press(&mut a, &["Home"])?;
    let at = |a: &Studio| a.chosen_device().unwrap().name;
    let all = a.plan().rows;
    for r in &all {
        assert_eq!(at(&a), r.name);
        press(&mut a, &["Right"])?;
    }
    assert_eq!(at(&a), all.last().unwrap().name, "it stays at the end");
    press(&mut a, &["Up"])?;
    assert_eq!(at(&a), "Chain");
    press(&mut a, &["Down"])?;
    assert_eq!(at(&a), all.last().unwrap().name);
    // A gap by keys: the browser knows it, and what fits.
    press(&mut a, &["Ctrl+Left"])?;
    let open = a.browser.seat.clone().expect("a gap");
    assert!(open.fits.contains(&Kind::Device) && !open.fits.contains(&Kind::Notes));
    assert_eq!(open.seat.right, all.last().map(|r| r.item));
    draw(&mut a, (1160., 740.), "row-browser")?;
    press(&mut a, &["Esc"])?;
    assert!(a.browser.seat.is_none() && a.cards_ready());
    // The same gap by the pointer, and the one ahead of everything.
    draw(&mut a, (1440., 900.), "row-keys")?;
    let gaps = a.plan().gaps;
    for i in [0, gaps.len() - 2] {
        let (x, y) = middle(&a, Action::Nest(Part::Gap(i)));
        a.press(x, y)?;
        a.release()?;
        assert_eq!(a.browser.seat.as_ref().map(|o| o.seat), Some(gaps[i].seat));
        press(&mut a, &["Esc"])?;
    }
    press(&mut a, &["Ctrl+Shift+1"])?;
    assert!(a.tree_ready(), "and back to the list");
    Ok(())
}
fn plan(a: &Studio) -> Plan {
    let t = &a.now.session.tracks[a.now.track];
    row::plan(t, (a.now.track, a.way()), &|_, _, _| true)
}
pub(super) fn module(kind: Sound) -> Rack {
    let mut r = Rack::default();
    r.sound.modules.push(Module::new(kind));
    r
}
fn note(kind: Note) -> Rack {
    let mut r = Rack::default();
    r.notes.0.push(NoteDevice::new(kind));
    r
}
pub(super) fn names(a: &Studio) -> Vec<String> {
    let p = plan(a);
    let own = p.rows.iter().skip(usize::from(p.lead));
    own.map(|r| format!("{}{}", "  ".repeat(r.depth), r.name)).collect()
}
/// Every gap with a place for what `of` picks.
fn gaps(a: &Studio, of: fn(&Gap) -> bool) -> Vec<Seat> {
    plan(a).gaps.iter().filter(|g| of(g)).map(|g| g.seat).collect()
}

#[test]
fn every_gap_puts_a_device_exactly_there_in_one_step() -> Result<()> {
    let mut a = studio()?;
    for kind in [Sound::Eq, Sound::TwoWay, Sound::DelayPlus, Sound::Chain, Sound::Split] {
        a.nest_add(New::Module(kind), Where::Behind)?;
    }
    a.nest_add(New::Notes(Note::Chord), Where::Behind)?;
    a.nest_add(New::Notes(Note::Selector), Where::Behind)?;
    a.nest_add(New::Layer, Where::Behind)?;
    let mut seen = [0; 2];
    for (n, rack) in [module(Sound::Gain), note(Note::Echo)].iter().enumerate() {
        let of: fn(&Gap) -> bool = match n {
            0 => |g| g.places.iter().any(|p| matches!(p, Place::Module(..))),
            _ => |g| g.places.iter().any(|p| matches!(p, Place::Notes(..))),
        };
        for seat in gaps(&a, of) {
            let before = a.now.session.clone();
            let (was, steps) = (names(&a), a.history().1);
            a.seat_put(rack, "It", seat)?;
            assert_eq!(a.history().1, steps + 1, "{seat:?}");
            let now = plan(&a);
            let new = now.rows.iter().find(|r| {
                let old = plan_of(&before, &a);
                !old.rows.iter().any(|o| o.item == r.item) && r.name == rack.names()[0]
            });
            let new = new.unwrap_or_else(|| panic!("{seat:?} in {:?}", names(&a)));
            let own = now.gaps.iter().find(|g| g.seat.right == Some(new.item));
            let own = own.expect("the gap ahead of it").seat;
            let next = now.gaps.iter().find(|g| g.seat.left == Some(new.item));
            let next = next.expect("the gap behind it").seat;
            let layered = own.home != seat.home;
            if !layered {
                assert_eq!((own.left, next.right), (seat.left, seat.right), "{:?}", names(&a));
            }
            // Between layers it gets one of its own, which is chosen then.
            let item = if layered { own.home } else { Some(new.item) };
            assert_eq!(a.nest.cursor.map(|c| c.1), item);
            seen[n] += 1;
            a.action(Action::Undo)?;
            assert!(a.now.session.tracks[0].lane == before.tracks[0].lane, "{seat:?}");
            assert_eq!(names(&a), was);
        }
    }
    assert!(seen[0] > 12 && seen[1] > 5, "{seen:?}");
    Ok(())
}
fn plan_of(s: &Session, a: &Studio) -> Plan {
    row::plan(&s.tracks[0], (0, a.way()), &|_, _, _| true)
}

#[test]
fn a_gap_takes_only_what_can_stand_there_and_says_why() -> Result<()> {
    let mut a = studio()?;
    a.nest_add(New::Module(Sound::Eq), Where::Behind)?;
    a.nest_add(New::Notes(Note::Chord), Where::Behind)?;
    let p = plan(&a);
    let (first, last) = (p.gaps.first().unwrap(), p.gaps.last().unwrap());
    assert_eq!(first.fits(), [Kind::Notes], "{first:?}");
    assert!(last.fits().contains(&Kind::Device));
    assert!(!last.fits().contains(&Kind::Notes));
    let (first, last) = (first.seat, last.seat);
    let why = |r: Result<()>| r.expect_err("refused").to_string();
    let before = a.now.session.clone();
    let put = |a: &mut Studio, rack: &Rack, seat| a.seat_put(rack, "It", seat).map(|_| ());
    let sound = why(put(&mut a, &module(Sound::Gain), first));
    assert!(sound.contains("behind the instrument"), "{sound}");
    let notes = why(put(&mut a, &note(Note::Echo), last));
    assert!(notes.contains("ahead of the instrument"), "{notes}");
    let asked = why(a.seat_takes(last, Some(Kind::Instrument)));
    assert!(asked.contains("plays the notes here already"), "{asked}");
    assert!(why(a.seat_takes(last, None)).contains("Only devices"));
    // Older inserts come last, so there is a place ahead of them and none behind.
    a.now.session.tracks[0].lane.chain = vec![crate::session::Device::new(crate::session::Fx::Filter)];
    let p = plan(&a);
    let (ahead, behind) = (&p.gaps[p.gaps.len() - 2], p.gaps.last().unwrap());
    assert!(ahead.why.is_none() && ahead.fits().contains(&Kind::Device));
    assert!(behind.why.as_ref().is_some_and(|w| w.contains("come last")));
    assert!(why(a.seat_open(behind.seat)).contains("come last"));
    a.now.session.tracks[0].lane.chain.clear();
    assert!(a.now.session.tracks[0].lane == before.tracks[0].lane);
    // A full chain says so wherever a sound device could go.
    let t = &mut a.now.session.tracks[0].lane.sound;
    while t.len() < MAX_MODULES {
        t.insert(None, Module::new(Sound::Gain))?;
    }
    a.tidy();
    let p = plan(&a);
    let full = p.gaps.last().unwrap();
    assert!(full.places.iter().all(|p| !matches!(p, Place::Module(..))));
    let text = full.why.clone().expect("a reason");
    assert!(text.contains("128"), "{text}");
    assert_eq!(why(a.seat_open(full.seat)), text);
    Ok(())
}

#[test]
fn a_gap_is_found_again_or_is_gone() -> Result<()> {
    let mut a = studio()?;
    a.nest_add(New::Module(Sound::Eq), Where::Behind)?;
    a.nest_add(New::Module(Sound::Drive), Where::Behind)?;
    let p = plan(&a);
    let seat = p.gaps[p.gaps.len() - 2].seat;
    assert!(seat.left.is_some() && seat.right.is_some());
    // One of its neighbours goes: the other one still says where it is.
    a.nest_delete()?;
    a.seat_put(&module(Sound::Gain), "Gain", seat)?;
    let kinds = |a: &Studio| -> Vec<Sound> {
        let all = &a.now.session.tracks[0].lane.sound.modules;
        all.iter().map(|m| m.kind).collect()
    };
    assert_eq!(kinds(&a), [Sound::Eq, Sound::Gain]);
    a.now.session.tracks[0].lane.sound.modules.clear();
    let lost = a.seat_put(&module(Sound::Gain), "Gain", seat);
    assert_eq!(lost.expect_err("refused").to_string(), row::LOST);
    Ok(())
}

#[test]
fn layers_of_instruments_have_gaps_too() -> Result<()> {
    let mut a = studio()?;
    a.nest_add(New::Rig(Rig::Layers), Where::Around)?;
    let p = plan(&a);
    let cells: Vec<_> = p
        .gaps
        .iter()
        .filter(|g| g.seat.home == Some(Item::Rig))
        .collect();
    assert_eq!(cells.len(), 2);
    assert!(cells[0].fits().contains(&Kind::Instrument));
    let (ahead, old) = (cells[0].seat, cells[0].seat.right);
    let site: Site = (Owner::Track(0), Way::default()).into();
    let keys = a.now.session.rack(site, crate::session::preset::rack::Which::Voice);
    // An effect alone makes no layer.
    let no = a.seat_put(&module(Sound::Gain), "Gain", ahead);
    assert!(no.expect_err("refused").to_string().contains("instrument"));
    let mut keys = match keys {
        Ok(r) => r,
        Err(_) => {
            let inner = Way::default().then(match old {
                Some(Item::Cell(id)) => id,
                _ => unreachable!(),
            });
            let site: Site = (Owner::Track(0), inner).into();
            a.now.session.rack(site, crate::session::preset::rack::Which::Voice)?
        }
    };
    keys.sound.modules.push(Module::new(Sound::Gain));
    let before = a.now.session.clone();
    a.seat_put(&keys, "Keys", ahead)?;
    let r = a.now.session.tracks[0].lane.rig.as_ref().unwrap();
    assert_eq!(r.cells.len(), 2);
    assert_eq!(Some(Item::Cell(r.cells[1].id)), old);
    let new = &r.cells[0].lane;
    assert_eq!(new.sound.modules.len(), 1);
    a.action(Action::Undo)?;
    assert!(a.now.session.tracks[0].lane == before.tracks[0].lane);
    // In the row of a layer the first card leads out of it.
    let Some(Item::Cell(id)) = old else { unreachable!() };
    a.tree_go(Way::default(), Item::Cell(id));
    let p = plan(&a);
    assert!(p.lead && p.rows[0].item == Item::Cell(id) && p.rows[0].way == Way::default());
    a.seat_put(&module(Sound::Gain), "Gain", p.gaps.last().unwrap().seat)?;
    let l = a.now.session.tracks[0].lane.within(Way::default().then(id).path());
    assert_eq!(l.unwrap().sound.modules.len(), 1);
    Ok(())
}

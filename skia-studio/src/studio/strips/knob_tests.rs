// SPDX-License-Identifier: GPL-3.0-or-later
//! Remote controls on strips: they are the ones that the program's knobs have.
use super::super::super::{shell_tests::*, *};
use super::super::tests::bytes;
use super::*;
use crate::{
    audio::{
        automation::{Point, Shape},
        routing::Bus,
        sound::{Kind, Module},
    },
    session::control::{Page, Slot},
    studio::mixer::{Key, Part},
};
use layout::Kind as Layout;

const LAST: usize = SLOTS - 1;

fn page(name: &str, all: &[(usize, Param)]) -> Page {
    let mut p = Page {
        name: name.into(),
        ..Default::default()
    };
    for (k, param) in all {
        p.slots[*k] = Some(Slot::new(param.clone()));
    }
    p
}
/// The first track has two devices and two pages of its own, the second one
/// device alone, and a bus one page.
pub fn knobs() -> Result<Studio> {
    let mut a = wide(3)?;
    let s = &mut a.now.session;
    for (i, all) in [(0, 2), (1, 1)] {
        let sound = &mut s.tracks[i].lane.sound;
        sound.enabled = true;
        for k in 0..all {
            sound.insert(None, Module::new(Kind::ALL[k]))?;
        }
    }
    let own = [
        page("Levels", &[(0, Param::Volume), (LAST, Param::Balance)]),
        page("Second", &[(1, Param::Balance)]),
    ];
    s.with_pages(Home::Track(0), |all| *all = own.to_vec());
    s.routing.buses.push(Bus {
        id: 4,
        name: "Hall".into(),
        ..Default::default()
    });
    s.with_pages(Home::Bus(4), |all| {
        *all = vec![page("Hall", &[(0, Param::Volume)])]
    });
    a.rebuild()?;
    a.layout_show(Layout::Mix)?;
    a.control.focus.level = Level::Strip;
    show(&mut a)?;
    key(&mut a, "Y")?;
    show(&mut a)?;
    a.undo.clear();
    Ok(a)
}
fn show(a: &mut Studio) -> Result<()> {
    see(a);
    a.tick()?;
    see(a);
    Ok(())
}
fn press(a: &mut Studio, part: Part) -> Result<()> {
    click(a, Strip(part))?;
    show(a)
}
fn head(a: &Studio, lane: Lane) -> (String, usize, usize) {
    let h = a.knobs_head(lane).unwrap();
    (h.name, h.at, h.count)
}
fn strip(a: &Studio, lane: Lane) -> u16 {
    let mut all = a.mixer.strips.iter();
    all.position(|s| s.lane == lane).unwrap() as u16
}

#[test]
fn the_selected_strip_has_the_knobs_of_the_program() -> Result<()> {
    let mut a = knobs()?;
    let first = Lane::Track(0);
    assert_eq!(head(&a, first).0, "Levels");
    for k in 0..SLOTS {
        let (own, program) = (a.strip_knob(first, k), a.remote(k));
        assert_eq!(own.is_some(), program.is_some(), "{k}");
        if let (Some(x), Some(y)) = (own, program) {
            assert_eq!((x.owner, x.param, x.name), (y.owner, y.param, y.name));
            assert_eq!((x.value, x.text), (y.value, y.text));
        }
    }
    // A page turned on the strip turns the knobs, and the other way round.
    press(&mut a, Part::Page(0, Leaf::On))?;
    assert_eq!(head(&a, first).0, "Second");
    assert_eq!(a.remote(1).unwrap().param, Param::Balance);
    a.perform(commands::index("remote.previous-page"))?;
    show(&mut a)?;
    assert_eq!(head(&a, first).0, "Levels");
    // The keys do the same as the arrows, and nothing of it is an edit.
    a.mixer.spot = Spot::Volume;
    key(&mut a, "Page Down")?;
    assert_eq!(
        (head(&a, first).0.as_str(), a.mixer.spot),
        ("Second", Spot::Page)
    );
    key(&mut a, "Page Up")?;
    assert_eq!(head(&a, first).0, "Levels");
    assert_eq!(steps(&a), 0);
    Ok(())
}
/// The name of the page lists all of them, and a double click goes on to where
/// they are set up. The arrows beside it never ask.
#[test]
fn the_name_of_the_page_lists_the_pages() -> Result<()> {
    let mut a = knobs()?;
    let first = Lane::Track(0);
    let name = Strip(Part::Page(0, Leaf::Name));
    click(&mut a, name)?;
    let c = a.desk.choices.as_ref().context("no list")?;
    let names: Vec<_> = c.rows.iter().map(|r| r.name.as_str()).collect();
    let now = c.now.context("none is marked")?;
    assert_eq!(names[now..][..2], ["Levels", "Second"], "{names:?}");
    go_on(&mut a)?;
    show(&mut a)?;
    assert_eq!(head(&a, first).0, "Second");
    press(&mut a, Part::Page(0, Leaf::Back))?;
    assert!(a.desk.choices.is_none());
    assert_eq!((head(&a, first).0.as_str(), steps(&a)), ("Levels", 0));
    let (x, y) = middle(find(&a, name));
    for n in 1..=2 {
        a.wave_clicks(n);
        a.press(x, y)?;
        a.release()?;
        see(&mut a);
    }
    assert!(a.desk.choices.is_none());
    assert_eq!(a.sheet(), Some(controls::Sheet::Remotes));
    Ok(())
}
#[test]
fn every_strip_keeps_its_page_and_hands_it_over() -> Result<()> {
    let mut a = knobs()?;
    let (first, second, hall) = (Lane::Track(0), Lane::Track(1), Lane::Bus(4));
    press(&mut a, Part::Page(0, Leaf::On))?;
    // Without pages of its own a track shows those of its first device.
    let (_, param) = a.knob_param(second, 0).unwrap();
    assert!(matches!(param, Param::Module { .. }), "{param:?}");
    assert_eq!(head(&a, hall), ("Hall".into(), 0, 1));
    let before = a.control.focus;
    let n = strip(&a, hall);
    a.mixer_select(n.into())?;
    show(&mut a)?;
    assert!(a.knobs_turn(1).is_err(), "there is no other");
    assert_eq!(a.control.focus, before, "the knobs stay with the track");
    // They go along with the selection and find their page again.
    a.mixer_select(1)?;
    show(&mut a)?;
    assert_eq!(a.now.track, 1);
    assert_eq!(a.remote(0).unwrap().param, param);
    assert_eq!(head(&a, first).0, "Second");
    a.mixer_select(0)?;
    show(&mut a)?;
    assert_eq!(a.remote(1).unwrap().param, Param::Balance);
    // A track that moves takes its page along.
    a.mixer_select(1)?;
    show(&mut a)?;
    let t = a.now.session.tracks.remove(0);
    a.now.session.tracks.insert(2, t);
    a.now.track = 0;
    a.rebuild()?;
    show(&mut a)?;
    show(&mut a)?;
    assert_eq!(head(&a, Lane::Track(2)).0, "Second");
    // While the section is hidden the knobs are as they always were.
    key(&mut a, "Y")?;
    show(&mut a)?;
    let at = a.control.focus;
    a.mixer_select(2)?;
    show(&mut a)?;
    assert_eq!((a.now.track, a.control.focus), (2, at));
    Ok(())
}
/// Dragged, stepped and put back, on the strip of a track that is played or
/// not, a knob is one step each, and sets what the fader sets.
#[test]
fn a_knob_on_a_strip_sets_its_setting() -> Result<()> {
    let mut a = knobs()?;
    let plain = bytes(&a);
    let volume = |a: &Studio| a.now.session.tracks[0].lane.volume;
    let was = volume(&a);
    let h = find(&a, Strip(Part::Knob(0, 0)));
    let from = middle(h);
    drag(&mut a, from, (from.0 + h.w / 4., from.1))?;
    show(&mut a)?;
    assert!(volume(&a) > was + 0.2, "{} {was}", volume(&a));
    assert_eq!((steps(&a), a.mixer.spot), (1, Spot::Knob(0)));
    let now = volume(&a);
    keys(&mut a, "Down")?;
    assert!(volume(&a) < now && steps(&a) == 2);
    keys(&mut a, "0")?;
    assert_eq!((volume(&a), steps(&a)), (1., 3));
    // The usual value of a setting of a device, by a right click.
    let param = |a: &Studio| a.now.session.tracks[1].lane.sound.modules[0].params[0];
    let usual = param(&a);
    let h = find(&a, Strip(Part::Knob(1, 0)));
    let from = middle(h);
    drag(&mut a, from, (from.0 + h.w / 3., from.1))?;
    show(&mut a)?;
    assert!(param(&a) != usual && steps(&a) == 4);
    let at = middle(find(&a, Strip(Part::Knob(1, 0))));
    a.secondary(at.0, at.1)?;
    assert!(
        (param(&a) - usual).abs() < 1e-4 * usual.abs().max(1.),
        "{} {usual}",
        param(&a)
    );
    for _ in 0..steps(&a) {
        a.action(Undo)?;
    }
    assert!(bytes(&a) == plain);
    Ok(())
}
/// A knob of a strip shows its curve and writes it as every other control.
#[test]
fn a_knob_on_a_strip_follows_its_curve() -> Result<()> {
    let mut a = knobs()?;
    assert!(a.strip_sign(Strip(Part::Knob(0, 0))).is_none());
    let points = [(0, 0.2), (96_000, 0.8)];
    let points = points.map(|p| Point::new(p.0, p.1, Shape::Linear));
    auto::store(
        &mut a.now.session,
        Owner::Track(0),
        &Param::Volume,
        points.to_vec(),
    )?;
    a.rebuild()?;
    show(&mut a)?;
    assert!(a.strip_sign(Strip(Part::Knob(0, 0))).is_some());
    Ok(())
}
#[test]
fn remote_controls_fit_and_have_names() -> Result<()> {
    let mut a = knobs()?;
    // Whichever has the focus is there, also where not all have room.
    for spot in [Spot::Page, Spot::Knob(0), Spot::Knob(LAST)] {
        a.mixer.spot = spot;
        everywhere(&mut a, |hits, _| {
            let knob = |h: &&Hit| matches!(h.action, Strip(Part::Knob(..) | Part::Page(..)));
            assert!(hits.iter().filter(knob).count() > 2, "{spot:?}");
        })?;
    }
    // The line below the last one goes on to the others.
    a.mixer.spot = Spot::Volume;
    let rest = |a: &Studio| {
        let mut all = a.hits.iter().filter_map(|h| match h.action {
            Strip(Part::Page(0, l @ Leaf::Rest(_))) => Some(l),
            _ => None,
        });
        all.next()
    };
    look(&mut a, (1160, 500));
    let l = rest(&a).context("all have room")?;
    let h = find(&a, Strip(Part::Page(0, l)));
    a.mixer_press(Part::Page(0, l), h, h.x, h.y)?;
    assert!(matches!(a.mixer.spot, Spot::Knob(k) if k > 0));
    look(&mut a, (1160, 500));
    assert!(rest(&a) != Some(l), "the next ones");
    // Hidden, nothing of them is left, and tall meters take their place.
    key(&mut a, "L")?;
    show(&mut a)?;
    assert!(a.layout.strips.tall && !a.layout.strips.knobs);
    key(&mut a, "Y")?;
    assert!(!a.layout.strips.tall && a.layout.strips.knobs);
    a.mixer_do(Key::Strip(1))?;
    Ok(())
}

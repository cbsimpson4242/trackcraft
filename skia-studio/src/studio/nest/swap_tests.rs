// SPDX-License-Identifier: GPL-3.0-or-later
//! Another device in the place of a card: what is told, asked and done.
use super::{
    edits::{New, Where},
    row_tests::{draw, middle, module, press},
    swap::Pending,
    tests::studio,
    tree::Item,
    *,
};
use crate::{
    audio::{
        automation::{self as auto, Owner, Point, Shape},
        sound::Kind as Sound,
    },
    session::preset::{rack::Which, Site},
};

const WIDE: (f32, f32) = (1440., 900.);

fn at(kind: Sound, module: u16, name: &str) -> Param {
    let i = kind.specs().iter().position(|s| s.name == name).unwrap();
    Param::Module { module, kind, param: i as u8 }
}
fn kinds(a: &Studio) -> Vec<Sound> {
    let all = a.now.session.tracks[0].lane.sound.modules.iter();
    all.map(|m| m.kind).collect()
}
fn pending(a: &Studio, kind: Sound) -> Pending {
    let id = a.now.session.tracks[0].lane.sound.modules[0].id;
    let site: Site = (Owner::Track(0), Way::default()).into();
    let mut p = Pending::new((site, Which::Module(id)), module(kind), kind.name().into());
    p.plain = true;
    p
}

impl Studio {
    /// The question, for the tests that draw everything.
    pub(in crate::studio) fn swap_for_test(&mut self) -> Result<()> {
        let id = self.now.session.tracks[0].lane.sound.modules[0].id;
        let p = at(Sound::Gain, id, "Gain");
        let line = [(0, 0.2), (90_000, 0.8)].map(|p| Point::new(p.0, p.1, Shape::Linear));
        auto::store(&mut self.now.session, Owner::Track(0), &p, line.into())?;
        self.tidy();
        let p = pending(self, Sound::Chorus);
        self.swap_ready(p)?;
        ensure!(self.desk.ask.is_some(), "no question: {}", self.status);
        Ok(())
    }
}

#[test]
fn what_is_lost_is_listed_and_asked_before_a_card_is_replaced() -> Result<()> {
    let mut a = studio()?;
    for k in [Sound::Drive, Sound::Gain] {
        a.nest_add(New::Module(k), Where::Behind)?;
    }
    let id = a.now.session.tracks[0].lane.sound.modules[0].id;
    let track = Owner::Track(0);
    let only = Sound::Drive.specs().iter().map(|s| s.name);
    let only = only.filter(|n| Sound::Chorus.specs().iter().all(|s| s.name != *n));
    let only = only.collect::<Vec<_>>()[0];
    for name in ["Mix", only] {
        let points = [(0, 0.2), (90_000, 0.8)].map(|p| Point::new(p.0, p.1, Shape::Linear));
        let p = at(Sound::Drive, id, name);
        auto::store(&mut a.now.session, track, &p, points.into())?;
    }
    a.tidy();
    draw(&mut a, WIDE, "before")?;
    let (before, steps) = (a.now.session.clone(), a.history().1);
    let p = pending(&a, Sound::Chorus);
    a.swap_ready(p)?;
    let ask = a.desk.ask.as_ref().expect("a question");
    assert_eq!(ask.title, "Replace Drive with Chorus?");
    let gone = format!("Lost: Automation curve of {only}");
    assert!(ask.lines.contains(&gone), "{:?}", ask.lines);
    assert!(ask.lines.contains(&"Kept: Automation curve of Mix".to_string()));
    draw(&mut a, WIDE, "swap")?;
    press(&mut a, &["Esc"])?;
    assert!(a.now.session.tracks[0].lane == before.tracks[0].lane && a.history().1 == steps);
    // Asked again, and answered.
    let p = pending(&a, Sound::Chorus);
    a.swap_ready(p)?;
    press(&mut a, &["Enter"])?;
    assert_eq!(kinds(&a), [Sound::Chorus, Sound::Gain], "{}", a.status);
    assert_eq!(a.history().1, steps + 1);
    assert_eq!(a.chosen_device().unwrap().item, Item::Module(id));
    let curves = &a.now.session.tracks[0].lane.curves;
    assert_eq!(curves.iter().map(|c| c.param.clone()).collect::<Vec<_>>(), [at(Sound::Chorus, id, "Mix")]);
    a.action(Action::Undo)?;
    assert!(a.now.session.tracks[0].lane == before.tracks[0].lane);
    Ok(())
}
#[test]
fn nothing_is_asked_where_nothing_is_lost() -> Result<()> {
    let mut a = studio()?;
    for k in [Sound::Drive, Sound::Gain] {
        a.nest_add(New::Module(k), Where::Behind)?;
    }
    let steps = a.history().1;
    let id = a.now.session.tracks[0].lane.sound.modules[0].id;
    auto::write(&mut a.now.session, Owner::Track(0), &at(Sound::Drive, id, "Mix"), 0.37)?;
    let p = pending(&a, Sound::Chorus);
    a.swap_ready(p)?;
    assert!(a.desk.ask.is_none());
    assert_eq!((kinds(&a), a.history().1), (vec![Sound::Chorus, Sound::Gain], steps + 1));
    assert!(a.status.contains("Chorus stands where Drive was"), "{}", a.status);
    assert!(a.status.contains("Takes over: Mix"), "{}", a.status);
    let mix = auto::read(&a.now.session, Owner::Track(0), &at(Sound::Chorus, id, "Mix"));
    assert!((mix.unwrap() - 0.37).abs() < 1e-5);
    Ok(())
}
#[test]
fn the_control_and_the_key_of_a_card_open_the_browser_for_its_place() -> Result<()> {
    let mut a = studio()?;
    for k in [Sound::Drive, Sound::Gain] {
        a.nest_add(New::Module(k), Where::Behind)?;
    }
    draw(&mut a, WIDE, "before")?;
    let card = a.plan().rows.iter().position(|r| r.name == "Drive").unwrap();
    let (x, y) = middle(&a, Action::Nest(Part::Tool(card, cards::Tool::Replace)));
    a.press(x, y)?;
    a.release()?;
    let goal = a.browser.goal.clone().expect("a goal");
    assert!(goal.asks && goal.name == "Drive", "{goal:?}");
    draw(&mut a, WIDE, "swap-browser")?;
    press(&mut a, &["Esc"])?;
    press(&mut a, &["Shift+Insert"])?;
    assert_eq!(a.browser.goal, Some(goal));
    Ok(())
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! Every control of a card by pointer and by key, one undo step each, and all
//! of it while the song plays.
use super::{
    cards::Tool as Knob,
    edits::{New, Where},
    row_tests::{draw, middle, press},
    tests::studio,
    tree::Item,
    *,
};
use crate::{
    audio::{row_tests::seam, sound::Kind as Sound},
    session::Session,
};

const WIDE: (f32, f32) = (1440., 900.);
/// As for clips and strips that are edited while they play.
const STEEP: f32 = 1.6;

/// A chain with a compressor in it between a saturator and a room.
fn made() -> Result<Studio> {
    let mut a = studio()?;
    for (kind, to) in [
        (Sound::Saturator, Where::Behind),
        (Sound::Chain, Where::Behind),
        (Sound::Compressor, Where::Inside),
    ] {
        a.nest_add(New::Module(kind), to)?;
    }
    go(&mut a, Sound::Chain);
    a.nest_add(New::Module(Sound::Reverb), Where::Behind)?;
    draw(&mut a, WIDE, "before")?;
    Ok(a)
}
fn on(a: &Studio, kind: Sound) -> Item {
    let p = &a.now.session.tracks[0].lane.sound;
    let all = (0..p.len()).filter_map(|i| p.module(i));
    Item::Module(all.into_iter().find(|m| m.kind == kind).unwrap().id)
}
fn go(a: &mut Studio, kind: Sound) {
    let item = on(a, kind);
    a.tree_go(Way::default(), item);
    (a.nest.focus, a.nest.cards) = (true, true);
}
fn kinds(a: &Studio) -> Vec<Sound> {
    let p = &a.now.session.tracks[0].lane.sound;
    (0..p.len()).filter_map(|i| p.module(i)).map(|m| m.kind).collect()
}
fn lane(a: &Studio) -> session::Lane {
    a.now.session.tracks[0].lane.clone()
}

#[test]
fn every_control_of_a_card_works_by_pointer_and_by_key() -> Result<()> {
    use Sound::*;
    let mut a = made()?;
    let whole = [Saturator, Chain, Compressor, Reverb];
    assert_eq!(kinds(&a), whole);
    let before = lane(&a);
    for by_key in [false, true] {
        let use_it = |a: &mut Studio, kind: Sound, tool: Knob, key: &str| -> Result<()> {
            a.device_scroll(-100);
            go(a, kind);
            draw(a, WIDE, "controls")?;
            if by_key {
                return press(a, &[key]);
            }
            // The switch and the title of a sound device are parts of its page.
            let card = a.plan().card(on(a, kind)).unwrap();
            let own = Action::Nest(Part::Tool(card, tool));
            let n = match on(a, kind) {
                Item::Module(id) => a.now.session.tracks[0].lane.sound.index_of(id).unwrap(),
                _ => unreachable!(),
            };
            let switch = Action::Device(device::Part::Power(n));
            let there = a.hits.iter().any(|h| h.action == own);
            let (x, y) = middle(a, if there { own } else { switch });
            a.press(x, y)?;
            a.release()
        };
        let steps = a.history().1;
        use_it(&mut a, Saturator, Knob::Remove, "Delete")?;
        assert_eq!(kinds(&a), whole[1..], "{}", a.status);
        assert_eq!(a.history().1, steps + 1);
        a.action(Action::Undo)?;
        assert!(lane(&a) == before);

        use_it(&mut a, Saturator, Knob::Twin, "Ctrl+D")?;
        assert_eq!(kinds(&a)[..3], [Saturator, Saturator, Chain], "{}", a.status);
        assert_eq!(a.history().1, steps + 1);
        a.action(Action::Undo)?;
        assert!(lane(&a) == before);

        use_it(&mut a, Saturator, Knob::Power, "Shift+Enter")?;
        assert!(!a.now.session.tracks[0].lane.sound.modules[0].on, "{}", a.status);
        assert_eq!(a.history().1, steps + 1);
        a.action(Action::Undo)?;
        assert!(lane(&a) == before);

        use_it(&mut a, Saturator, Knob::Name, "Ctrl+F2")?;
        a.type_text("Warm")?;
        press(&mut a, &["Enter"])?;
        assert_eq!(a.now.session.tracks[0].lane.sound.modules[0].name, "Warm");
        assert_eq!(a.history().1, steps + 1);
        a.action(Action::Undo)?;
        assert!(lane(&a) == before);

        // To fold a card changes nothing in the project, and comes back.
        for kind in [Chain, Saturator] {
            let count = a.plan().rows.len();
            let look = |a: &Studio| {
                let p = a.plan();
                let r = &p.rows[p.card(on(a, kind)).unwrap()];
                (p.rows.len() < count, a.slim(r))
            };
            use_it(&mut a, kind, Knob::Fold, "Ctrl+Up")?;
            assert_eq!(look(&a), (kind == Chain, kind != Chain), "{kind:?}: {}", a.status);
            use_it(&mut a, kind, Knob::Fold, "Ctrl+Up")?;
            assert_eq!(look(&a), (false, false), "{kind:?}");
        }
        assert_eq!(a.history().1, steps);
        assert!(lane(&a) == before);
    }
    Ok(())
}

type Move = (&'static str, fn(&mut Studio) -> Result<()>);
const MOVES: [Move; 12] = [
    ("removed", |a| {
        go(a, Sound::Saturator);
        press(a, &["Delete"])
    }),
    ("the container removed", |a| {
        go(a, Sound::Chain);
        press(a, &["Delete"])
    }),
    ("off", |a| {
        go(a, Sound::Reverb);
        press(a, &["Shift+Enter"])
    }),
    ("duplicated", |a| {
        go(a, Sound::Reverb);
        press(a, &["Ctrl+D"])
    }),
    ("to the right", |a| {
        go(a, Sound::Saturator);
        press(a, &["Alt+Right"])
    }),
    ("into the one beside it", |a| {
        go(a, Sound::Saturator);
        press(a, &["Alt+Down"])
    }),
    ("out of its container", |a| {
        go(a, Sound::Compressor);
        press(a, &["Alt+Up"])
    }),
    ("to the next track", |a| {
        go(a, Sound::Saturator);
        press(a, &["Alt+Shift+Down"])
    }),
    ("added in a gap", |a| {
        go(a, Sound::Chain);
        let seat = a.card_seat(Some(true))?;
        a.seat_put(&row_tests::module(Sound::Chorus), "Chorus", seat).map(|_| ())
    }),
    ("added inside", |a| {
        go(a, Sound::Chain);
        let seat = a.card_seat(None)?;
        a.seat_put(&row_tests::module(Sound::DeEsser), "De-esser", seat).map(|_| ())
    }),
    ("replaced", |a| swapped(a, Sound::Saturator, Sound::Clipper)),
    ("replaced by one that is late", |a| swapped(a, Sound::Reverb, Sound::DeEsser)),
];
fn swapped(a: &mut Studio, old: Sound, new: Sound) -> Result<()> {
    let Item::Module(id) = on(a, old) else { unreachable!() };
    let site = (crate::audio::automation::Owner::Track(0), Way::default()).into();
    let which = crate::session::preset::rack::Which::Module(id);
    let p = swap::Pending::new((site, which), row_tests::module(new), new.name().into());
    a.swap_ready(p)?;
    ensure!(a.desk.ask.is_none(), "something is lost");
    Ok(())
}

/// Each of them is one step that is not heard as a click, there and back.
#[test]
fn the_row_is_worked_while_the_song_plays_without_a_click() -> Result<()> {
    let mut a = made()?;
    let mut wrong = vec![];
    for (name, go) in MOVES {
        let (before, steps) = (a.now.session.clone(), a.history().1);
        go(&mut a).with_context(|| name)?;
        assert_eq!(a.history().1, steps + 1, "{name}: {}", a.status);
        let after: Session = a.now.session.clone();
        let step = seam(&before, &after, 24_576).with_context(|| name)?;
        if step > STEEP {
            wrong.push(format!("{name}: {step:.2} times as steep"));
        }
        a.action(Action::Undo)?;
        for (x, y) in a.now.session.tracks.iter().zip(&before.tracks) {
            assert!(x.lane == y.lane, "{name} is not undone");
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    Ok(())
}

/// Forty devices, and containers as deep as they go, cost a picture about as
/// much more as there are more cards in sight.
#[test]
fn a_long_row_is_drawn_quickly() -> Result<()> {
    use crate::audio::pace;
    let time = |a: &mut Studio| -> Result<f64> {
        draw(a, WIDE, "long")?;
        let mut best = f64::MAX;
        for _ in 0..5 {
            let from = pace::worked();
            draw(a, WIDE, "long")?;
            best = best.min((pace::worked() - from).as_secs_f64());
        }
        Ok(best)
    };
    let mut a = studio()?;
    for _ in 0..3 {
        a.nest_add(New::Module(Sound::Gain), Where::Behind)?;
    }
    let few = time(&mut a)?;
    let p = &mut a.now.session.tracks[0].lane.sound;
    for i in 0..40 {
        let kind = [Sound::Gain, Sound::Eq, Sound::Drive][i % 3];
        p.insert(None, crate::audio::sound::Module::new(kind))?;
    }
    let mut home = p.insert(None, crate::audio::sound::Module::new(Sound::Chain))?;
    for _ in 0..11 {
        home = p.nest(home, 0, crate::audio::sound::Module::new(Sound::Chain))?;
    }
    a.tidy();
    assert!(a.plan().rows.len() > 50);
    let many = time(&mut a)?;
    assert!(many < few * 3., "{:.1} ms after {:.1} ms", many * 1e3, few * 1e3);
    Ok(())
}

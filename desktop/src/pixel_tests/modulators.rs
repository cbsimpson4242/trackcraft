// SPDX-License-Identifier: GPL-3.0-or-later
//! The row of modulators and their page, drawn and used at every size.
use super::*;
use bridge::{Hit, Tab};
use studio::modulation::Part;

fn find(app: &Studio, action: Action) -> Hit {
    let found = app.hits.iter().rfind(|h| h.action == action);
    *found.unwrap_or_else(|| panic!("no {action:?}"))
}
fn click(app: &mut Studio, action: Action) -> Result<()> {
    let h = find(app, action);
    let (x, y) = (h.x + h.w / 2., h.y + h.h / 2.);
    // Nothing lies over it.
    assert_eq!(app.hit(x, y).map(|h| h.action), Some(action));
    app.press(x, y)?;
    app.release()
}
fn drag(app: &mut Studio, action: Action, dx: f32, dy: f32) -> Result<()> {
    let h = find(app, action);
    let (x, y) = (h.x + h.w / 2., h.y + h.h / 2.);
    app.press(x, y)?;
    app.motion(x + dx, y + dy);
    app.release()
}
fn differ(a: &skia_safe::Bitmap, b: &skia_safe::Bitmap, h: Hit, s: f32) -> usize {
    let mut n = 0;
    for y in (h.y * s) as i32..((h.y + h.h) * s) as i32 {
        for x in (h.x * s) as i32..((h.x + h.w) * s) as i32 {
            n += usize::from(a.get_color((x, y)) != b.get_color((x, y)));
        }
    }
    n
}

#[test]
fn modulators_draw_and_take_input_at_every_size() -> Result<()> {
    for (window, density) in [
        ((1440, 900), 1),
        ((1440, 900), 2),
        ((1160, 740), 1),
        ((860, 560), 1),
    ] {
        let mut app = Studio::new(None)?;
        let v = Viewport::new(window, (window.0 * density, window.1 * density));
        let inside = |app: &Studio| {
            for h in &app.hits {
                assert!(h.x >= -1. && h.x + h.w <= v.width + 1., "{h:?}");
                assert!(h.y >= 0. && h.y + h.h <= v.height + 1., "{h:?}");
            }
        };
        frame(&mut app, window, density)?;
        inside(&app);
        click(&mut app, Action::Sway(Part::Add))?;
        let calm = frame(&mut app, window, density)?;
        click(&mut app, Action::Sway(Part::Handle(1)))?;
        assert!(app.sway_chips()[0].assigning);
        // Every dial of the page says that it can be a target.
        let open = frame(&mut app, window, density)?;
        let dials = [Action::Amount(0), Action::Amount(1), Action::Feedback(2)];
        for a in dials {
            assert!(differ(&calm, &open, find(&app, a), v.sx) > 40, "{a:?}");
        }
        drag(&mut app, Action::Amount(0), 0., -62.)?;
        drag(&mut app, Action::Feedback(2), 0., 31.)?;
        let routes = |app: &Studio| -> Vec<f32> {
            let list = &app.view().session.tracks[0].lane.modulation.list;
            list[0].routes.iter().map(|r| r.amount).collect()
        };
        assert_eq!(routes(&app), [0.4, -0.2]);
        // The arc stays when the mode is left, and other dials are as before.
        app.key(Chord::of(K::ESCAPE, Mod::NOMOD), false)?;
        let done = frame(&mut app, window, density)?;
        assert!(differ(&calm, &done, find(&app, dials[0]), v.sx) > 40);
        assert_eq!(differ(&calm, &done, find(&app, dials[1]), v.sx), 0);

        // Its page has everything within reach.
        click(&mut app, Action::Sway(Part::Open))?;
        assert_eq!(app.view().tab, Tab::Tools(studio::modulation::PAGE));
        frame(&mut app, window, density)?;
        inside(&app);
        for i in 0..app.view().tools.len() {
            let h = find(&app, Action::Tool(i));
            assert!(h.w > 60. && h.h >= 9., "{h:?}");
        }
        click(&mut app, Action::Sway(Part::Switch(1)))?;
        frame(&mut app, window, density)?;
        drag(&mut app, Action::Sway(Part::Amount(2)), 31., 0.)?;
        assert_eq!(routes(&app), [0.4, 0.]);
        frame(&mut app, window, density)?;
        click(&mut app, Action::Sway(Part::Drop(1)))?;
        assert_eq!(routes(&app), [0.]);
        // Every kind has a picture and fits.
        for _ in 0..audio::modulation::Kind::ALL.len() {
            click(&mut app, Action::Sway(Part::Kind))?;
            studio::shell_tests::go_on(&mut app)?;
            frame(&mut app, window, density)?;
            inside(&app);
        }
        // More of them than fit: arrows appear, and the chosen one is in view.
        for _ in 0..14 {
            click(&mut app, Action::Sway(Part::Add))?;
            frame(&mut app, window, density)?;
            inside(&app);
        }
        let last = app.sway_chips().last().map(|c| c.id).unwrap_or(0);
        find(&app, Action::Sway(Part::Chip(last)));
        click(&mut app, Action::Sway(Part::Scroll(-1)))?;
        frame(&mut app, window, density)?;
        assert!(!app
            .hits
            .iter()
            .any(|h| h.action == Action::Sway(Part::Chip(1))));
        app.key(Chord::of(K::RIGHTBRACKET, Mod::NOMOD), false)?;
        frame(&mut app, window, density)?;
        find(&app, Action::Sway(Part::Chip(1)));
        // Faders of the mixer, the patch canvas and the other pages.
        for tab in [
            Tab::Mixer,
            Tab::Tools(3),
            Tab::Tools(5),
            Tab::Tools(6),
            Tab::Tools(11),
        ] {
            app.action(Action::Tab(tab))?;
            frame(&mut app, window, density)?;
            inside(&app);
            let row = find(&app, Action::Sway(Part::Home));
            assert!(row.y + row.h < v.height - 20.);
        }
        // Pages without devices keep their room.
        app.action(Action::Tab(Tab::Tools(0)))?;
        frame(&mut app, window, density)?;
        let any = |h: &Hit| matches!(h.action, Action::Sway(_));
        assert!(!app.hits.iter().any(any));
    }
    Ok(())
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! Every page of the sampler and the drums, drawn and used at every size.
use super::*;
use audio::instruments::{factory, Kind, Patch, Way, Zone};
use bridge::Hit;
use session::{bank, interchange::multisample};
use studio::{
    sampler::{Fader, Mark, Part, Side},
    InstrumentPage as Page,
};

fn find(app: &Studio, part: Part) -> Hit {
    let found = app.hits.iter().rfind(|h| h.action == Action::Sampler(part));
    *found.unwrap_or_else(|| panic!("no {part:?}"))
}
fn drag(app: &mut Studio, part: Part, dx: f32, dy: f32) -> Result<()> {
    let h = find(app, part);
    let (x, y) = (h.x + h.w / 2., h.y + h.h / 2.);
    assert_eq!(app.hit(x, y).map(|h| h.action), Some(Action::Sampler(part)));
    app.press(x, y)?;
    app.motion(x + dx, y + dy);
    app.release()
}
fn zones(app: &Studio) -> Vec<Zone> {
    app.view().instrument.unwrap().patch.zones.clone()
}
/// A sampler with two zones, one of them with a loop and cuts.
fn sampler(way: Way) -> Result<Studio> {
    let tone: Vec<f32> = (0..96_000)
        .map(|i| ((i / 2) as f32 * 0.05).sin() * (1. - (i % 24_000) as f32 / 24_000.))
        .collect();
    let mut p = Patch::new(Kind::Sampler);
    p.name = "Drawn".into();
    let mut a = Zone::new("Low one".into(), 0, 48_000, 48);
    (a.high, a.way, a.fades) = (59, way, [4, 6, 10, 20]);
    (a.repeat, a.fade) = (Some((12_000, 36_000)), 6_000);
    a.marks = vec![8_000, 24_000, 40_000];
    let mut b = Zone::new("High one".into(), 0, 48_000, 72);
    (b.low, b.soft) = (60, 40);
    p.zones = vec![a, b];
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("Drawn.tcsampler");
    multisample::write(&path, &p, &vec![bank::keep(&tone)?], &Default::default())?;
    let mut app = Studio::new(None)?;
    app.offer(&path)?;
    let count = app.view().session.tracks.len();
    for _ in 0..60_000 {
        app.tick()?;
        if app.view().session.tracks.len() > count {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    app.open_instrument()?;
    Ok(app)
}
/// Raise a control, which has to be on show first.
fn step(app: &mut Studio, control: usize) -> Result<()> {
    app.refresh_tools(740.);
    app.action(Action::Tool(control))
}
fn turn_to(app: &mut Studio, page: Page) -> Result<()> {
    for _ in 0..16 {
        if app.view().instrument.unwrap().page == page {
            return Ok(());
        }
        step(app, 0)?;
    }
    panic!("no {page:?}")
}
const SIZES: [((u32, u32), u32); 4] = [
    ((1440, 900), 1),
    ((1440, 900), 2),
    ((1160, 740), 1),
    ((860, 560), 1),
];
fn inside(app: &Studio, v: &Viewport) {
    for h in &app.hits {
        assert!(h.x >= -1. && h.x + h.w <= v.width + 1., "{h:?}");
        assert!(h.y >= 0. && h.y + h.h <= v.height + 1., "{h:?}");
    }
}

#[test]
fn sampler_pictures_draw_and_take_input_at_every_size() -> Result<()> {
    for (window, density) in SIZES {
        let v = Viewport::new(window, (window.0 * density, window.1 * density));
        let mut app = sampler(Way::Repitch)?;
        turn_to(&mut app, Page::Map)?;
        frame(&mut app, window, density)?;
        inside(&app, &v);
        let was = zones(&app);
        // An octave to the right, by the width that the map really has.
        let map = find(&app, Part::Map);
        drag(&mut app, Part::Edge(0, Side::High), map.w / 128. * 12., 0.)?;
        assert_eq!(zones(&app)[0].high, was[0].high + 12);
        frame(&mut app, window, density)?;
        drag(&mut app, Part::Edge(0, Side::Loud), 0., map.h / 127. * 30.)?;
        assert_eq!(zones(&app)[0].loud, 97);
        frame(&mut app, window, density)?;
        drag(&mut app, Part::Root(0), map.w / 128. * -5., 0.)?;
        assert_eq!(zones(&app)[0].root, 43);
        turn_to(&mut app, Page::Wave)?;
        frame(&mut app, window, density)?;
        inside(&app, &v);
        for mark in [
            Mark::Start,
            Mark::End,
            Mark::LoopStart,
            Mark::LoopEnd,
            Mark::Fade,
            Mark::Slice(1),
        ] {
            find(&app, Part::Mark(mark));
        }
        let wave = find(&app, Part::Wave);
        let before = zones(&app)[0].repeat.unwrap();
        // The label of a marker lies at the end of its line, clear of others.
        drag(&mut app, Part::Mark(Mark::LoopStart), wave.w / 10., 0.)?;
        let after = zones(&app)[0].repeat.unwrap();
        let moved = after.0 as i64 - before.0 as i64;
        assert!((moved - 4_800).abs() < 600, "{moved}");
        for _ in 0..4 {
            let (x, y) = (wave.x + wave.w / 2., wave.y + wave.h / 2.);
            app.wheel(x, y, 0., 1.)?;
        }
        let near = frame(&mut app, window, density)?;
        assert!(app.view().instrument.unwrap().sight.view.1 < 12_000);
        drag(&mut app, Part::Whole, 30., 0.)?;
        let far = frame(&mut app, window, density)?;
        let row = ((wave.y + wave.h / 2.) * v.sy) as i32;
        let span = (wave.x * v.sx) as i32..((wave.x + wave.w) * v.sx) as i32;
        let differs = span
            .filter(|x| (row - 20..row).any(|y| near.get_color((*x, y)) != far.get_color((*x, y))));
        assert!(differs.count() > 20, "it shows another part");
    }
    Ok(())
}

#[test]
fn every_page_of_samplers_and_drums_fits_at_every_size() -> Result<()> {
    for (window, density) in SIZES {
        let v = Viewport::new(window, (window.0 * density, window.1 * density));
        for way in Way::ALL {
            let mut app = sampler(way)?;
            for _ in 0..11 {
                frame(&mut app, window, density)?;
                inside(&app, &v);
                step(&mut app, 0)?;
            }
        }
        for (kind, pages) in [(Kind::Drums, 3), (Kind::Drum, 3)] {
            let mut app = sampler(Way::Repitch)?;
            // The drum voice comes before the sampler, and the kit after it.
            let d = if kind == Kind::Drum { -1 } else { 1 };
            app.refresh_tools(740.);
            while app.view().focus != Some(1) {
                app.action(Action::Focus(1))?;
            }
            app.action(Action::Activate(d))?;
            assert_eq!(app.view().instrument.unwrap().patch.kind, kind);
            if kind == Kind::Drums {
                // A kit of drum voices: its preset is on the page of pads.
                turn_to(&mut app, Page::Pads)?;
                step(&mut app, 2)?;
                step(&mut app, 2)?;
                let name = &app.view().instrument.unwrap().patch.name;
                assert_eq!(*name, factory(kind)[2].name);
            }
            for _ in 0..pages {
                frame(&mut app, window, density)?;
                inside(&app, &v);
                step(&mut app, 0)?;
            }
            if kind == Kind::Drums {
                turn_to(&mut app, Page::Mixer)?;
                frame(&mut app, window, density)?;
                let tall = find(&app, Part::Strip(3, Fader::Level)).h;
                assert!(tall > 40., "{tall}");
                for pad in 0..16 {
                    for f in [Fader::Name, Fader::Pan, Fader::Mute, Fader::Solo] {
                        let h = find(&app, Part::Strip(pad, f));
                        assert!(h.w > 10. && h.h > 10., "{f:?} {h:?}");
                    }
                }
            }
        }
    }
    Ok(())
}

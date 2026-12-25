// SPDX-License-Identifier: GPL-3.0-or-later
//! The device page and the row of devices, drawn on a surface in memory and
//! worked with pointer and keys, also while a simulated output plays.
use super::*;
use crate::{paint, workspace};
use skia_safe::surfaces;

/// Draw a whole frame and keep its hits, as the main loop does.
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
fn patch(kinds: &[Kind]) -> Patch {
    let mut p = Patch {
        enabled: true,
        ..Patch::default()
    };
    for kind in kinds {
        p.insert(None, Module::new(*kind)).unwrap();
    }
    p
}
fn studio(kinds: &[Kind]) -> Result<Studio> {
    let mut a = Studio::new(None)?;
    a.now.session.tracks[0].lane.sound = patch(kinds);
    a.open_device(0)?;
    draw(&mut a, 1440., 900.)?;
    Ok(a)
}
fn module(a: &Studio) -> &Module {
    let p = a.sound_patch().unwrap();
    p.module(a.sound.focus(p).module.unwrap()).unwrap()
}
fn find(a: &Studio, action: Action) -> Hit {
    let found = a.hits.iter().rev().find(|h| h.action == action);
    *found.unwrap_or_else(|| panic!("no {action:?} on screen"))
}
fn middle(h: Hit) -> (f32, f32) {
    (h.x + h.w / 2., h.y + h.h / 2.)
}
/// The control with a label.
fn labelled(a: &Studio, label: &str) -> usize {
    let found = a.panel.tools.iter().position(|t| t.label == label);
    found.unwrap_or_else(|| panic!("no control {label}"))
}

#[test]
fn every_device_draws_and_adjusts_at_every_size() -> Result<()> {
    // Making the demo song takes longer than all the rest.
    let mut a = studio(&[])?;
    for (w, h) in [(1440., 900.), (1160., 740.)] {
        for kind in Kind::ALL {
            a.now.session.tracks[0].lane.sound = patch(&[kind]);
            a.open_device(0)?;
            draw(&mut a, w, h)?;
            let sets = usize::from(picture::sets(module(&a)).is_some());
            let count = a.panel.tools.len();
            assert!(count > FIXED + sets, "{kind:?}");
            // Everything lies inside the window, large enough to be hit, and
            // no control covers another.
            let tools: Vec<Hit> = a
                .hits
                .iter()
                .filter(|h| matches!(h.action, Tool(_)))
                .copied()
                .collect();
            assert_eq!(tools.len(), count, "{kind:?}");
            for (i, t) in tools.iter().enumerate() {
                assert!(
                    t.x >= 0. && t.x + t.w <= w && t.y + t.h <= h,
                    "{kind:?} {i}"
                );
                assert!(t.w > 80. && t.h >= 14., "{kind:?} {i} {} {}", t.w, t.h);
                for u in &tools[..i] {
                    let apart = t.x >= u.x + u.w - 0.1
                        || u.x >= t.x + t.w - 0.1
                        || t.y >= u.y + u.h - 0.1
                        || u.y >= t.y + t.h - 0.1;
                    assert!(apart, "{kind:?} {i}");
                }
            }
            find(&a, Device(Part::Plot));
            for t in &a.panel.tools {
                assert!(t.label.chars().count() <= 16, "{}", t.label);
                assert!(t.value.chars().count() <= 20, "{} {}", t.label, t.value);
            }
            // Up and down by both buttons, and with the keys.
            for i in FIXED..count {
                for d in [1, -1, -1, 1] {
                    a.adjust(i, d)?;
                    assert!(a.sound_patch().unwrap().valid());
                    a.refresh_tools(h);
                }
            }
            a.panel.focus = Some(count - 1);
            let before = module(&a).params.clone();
            a.keyboard(Activate(1))?;
            assert_ne!(module(&a).params, before, "{kind:?}");
            draw(&mut a, w, h)?;
        }
    }
    // No device, and no track, still draw.
    let mut a = studio(&[])?;
    assert!(a.adjust(FIXED - 8, -1).is_err());
    a.adjust(labelled(&a, "Add or remove"), 1)?;
    assert_eq!(module(&a).kind, Kind::EqPlus);
    a.now.session.tracks.clear();
    a.now.track = 0;
    draw(&mut a, 1160., 740.)
}

#[test]
fn all_types_are_found_by_family_and_come_with_presets() -> Result<()> {
    let mut a = studio(&[Kind::Gain])?;
    let mut seen = vec![];
    for (name, kinds) in catalog::FAMILIES {
        while a.panel.tools[labelled(&a, "Family")].value != name {
            a.adjust(labelled(&a, "Family"), 1)?;
            a.refresh_tools(900.);
        }
        for _ in kinds {
            seen.push(module(&a).kind);
            let all = presets::list(module(&a).kind);
            for (preset, _) in all {
                a.adjust(labelled(&a, "Preset"), 1)?;
                a.refresh_tools(900.);
                assert_eq!(a.panel.tools[labelled(&a, "Preset")].value, *preset);
            }
            assert_eq!(
                a.adjust(labelled(&a, "Preset"), -1).is_ok(),
                !all.is_empty()
            );
            a.adjust(labelled(&a, "Type"), 1)?;
            a.refresh_tools(900.);
        }
    }
    assert!(Kind::ALL.iter().all(|k| seen.contains(k)));
    Ok(())
}

#[test]
fn bands_are_added_dragged_and_removed_on_the_graph() -> Result<()> {
    let mut a = studio(&[Kind::EqPlus])?;
    let steps = a.undo.len();
    let plot = find(&a, Device(Part::Plot));
    // A click on the graph: band one was the first that was off.
    let (x, y) = (plot.x + plot.w * 0.5, plot.y + plot.h * 0.25);
    a.press(x, y)?;
    a.release()?;
    let p = &module(&a).params;
    assert_eq!(p[eq::HEAD], 1.);
    assert!(
        (p[eq::HEAD + 1] / 632.5 - 1.).abs() < 0.02,
        "{}",
        p[eq::HEAD + 1]
    );
    assert!((p[eq::HEAD + 2] - 12.).abs() < 0.3);
    assert_eq!(a.undo.len(), steps + 1);
    draw(&mut a, 1440., 900.)?;
    // Drag it an octave up and six decibels down, as one step to undo.
    let (x, y) = middle(find(&a, Device(Part::Handle(0))));
    a.press(x, y)?;
    a.motion(x + plot.w * 0.05, y + plot.h * 0.06);
    a.motion(x + plot.w * 2f32.ln() / 1000f32.ln(), y + plot.h * 0.125);
    draw(&mut a, 1440., 900.)?;
    assert_eq!(a.viewer.grabbed(), Some(0));
    a.release()?;
    let p = &module(&a).params;
    assert!(
        (p[eq::HEAD + 1] / 1265. - 1.).abs() < 0.02,
        "{}",
        p[eq::HEAD + 1]
    );
    assert!((p[eq::HEAD + 2] - 6.).abs() < 0.3, "{}", p[eq::HEAD + 2]);
    assert_eq!(a.undo.len(), steps + 2);
    // Letting go without moving is no step at all.
    draw(&mut a, 1440., 900.)?;
    let (x, y) = middle(find(&a, Device(Part::Handle(0))));
    a.press(x, y)?;
    a.release()?;
    assert_eq!(a.undo.len(), steps + 2);
    // The same with keys: choose a band, move it, change its width.
    let mods = |a: &mut Studio, shift, ctrl| a.modifiers(shift, ctrl, false);
    mods(&mut a, false, true);
    a.keyboard(Next)?;
    a.keyboard(Next)?;
    mods(&mut a, false, false);
    assert_eq!(a.sound.set, 2);
    draw(&mut a, 1440., 900.)?;
    let at = eq::HEAD + 2 * eq::EACH;
    let before = module(&a).params.clone();
    a.keyboard(ScrollUp)?;
    draw(&mut a, 1440., 900.)?;
    a.keyboard(Next)?;
    draw(&mut a, 1440., 900.)?;
    a.keyboard(ZoomIn)?;
    let p = module(&a).params.clone();
    assert!((p[at + 2] - before[at + 2] - 0.5).abs() < 1e-4);
    assert!(p[at + 1] > before[at + 1] && p[at + 3] > before[at + 3]);
    assert!(a.status.contains("3 Freq"), "{}", a.status);
    draw(&mut a, 1440., 900.)?;
    mods(&mut a, true, false);
    a.keyboard(ScrollDown)?;
    assert!((p[at + 2] - module(&a).params[at + 2] - 0.1).abs() < 1e-4);
    mods(&mut a, false, false);
    // Transport and zoom keep their keys on every other page.
    a.action(Action::Tab(Tab::Mixer))?;
    let span = a.span;
    a.keyboard(ZoomIn)?;
    assert!(a.span < span);
    a.open_device(0)?;
    draw(&mut a, 1440., 900.)?;
    // Right click takes the band out, the wheel sets its width.
    let (x, y) = middle(find(&a, Device(Part::Handle(0))));
    let q = module(&a).params[eq::HEAD + 3];
    a.wheel(x, y, 0., 1.)?;
    assert!(module(&a).params[eq::HEAD + 3] > q);
    a.secondary(x, y)?;
    assert_eq!(module(&a).params[eq::HEAD], 0.);
    while a.undo.len() > steps {
        a.action(Undo)?;
    }
    assert_eq!(module(&a).params, Module::new(Kind::EqPlus).params);
    Ok(())
}

#[test]
fn other_graphs_have_points_to_drag_as_well() -> Result<()> {
    let mut a = studio(&[])?;
    for (kind, handle, param) in [
        (Kind::CompPlus, 0, 1),
        (Kind::Multiband, 1, 4),
        (Kind::FreqSplit, 2, 3),
        (Kind::Lowpass, 0, 1),
        (Kind::UpDown, 1, 3),
    ] {
        a.now.session.tracks[0].lane.sound = patch(&[kind]);
        a.open_device(0)?;
        draw(&mut a, 1440., 900.)?;
        let before = module(&a).params[param];
        let (x, y) = middle(find(&a, Device(Part::Handle(handle))));
        a.press(x, y)?;
        a.motion(x + 30., y);
        a.release()?;
        assert!(module(&a).params[param] > before, "{kind:?}");
        draw(&mut a, 1440., 900.)?;
        let moved = find(&a, Device(Part::Handle(handle)));
        assert!(
            (middle(moved).0 - x - 30.).abs() < 3.,
            "{kind:?} {}",
            middle(moved).0 - x
        );
        a.keyboard(Previous)?;
        assert!(a.sound_patch().unwrap().valid());
        a.secondary(middle(moved).0, middle(moved).1)?;
        assert_eq!(module(&a).params[param], before, "{kind:?}");
    }
    Ok(())
}

#[test]
fn the_row_scrolls_through_inserts_and_modules() -> Result<()> {
    let mut a = Studio::new(None)?;
    draw(&mut a, 1440., 900.)?;
    // Three devices still fit side by side, without buttons.
    let scroll = |a: &Studio, d| a.hits.iter().any(|h| h.action == Device(Part::Scroll(d)));
    assert!(!scroll(&a, 1) && a.hits.iter().any(|h| h.action == Amount(0)));
    let kinds: Vec<Kind> = Kind::ALL.into_iter().take(20).collect();
    a.now.session.tracks[0].lane.sound = patch(&kinds);
    let mut seen = vec![false; 20];
    draw(&mut a, 1160., 740.)?;
    assert!(scroll(&a, 1));
    let mut turns = 0;
    loop {
        for h in &a.hits {
            assert!(h.x + h.w <= 1160.1, "{:?}", h.action);
            if let Device(Part::Open(i)) = h.action {
                seen[i] = true;
            }
        }
        let first = a.viewer.scroll;
        match turns % 3 {
            0 => {
                let (x, y) = middle(find(&a, Device(Part::Scroll(1))));
                a.press(x, y)?;
                a.release()?;
            }
            1 => {
                let row = find(&a, Device(Part::Row));
                a.wheel(middle(row).0, middle(row).1, 0., -1.)?;
            }
            _ => {
                a.modifiers(true, false, false);
                a.keyboard(Next)?;
                a.modifiers(false, false, false);
            }
        }
        turns += 1;
        draw(&mut a, 1160., 740.)?;
        if a.viewer.scroll == first {
            break;
        }
        assert!(turns < 40);
    }
    assert!(seen.iter().all(|s| *s), "{seen:?}");
    // The last device lies wholly in view, and its power key works there.
    let power = find(&a, Device(Part::Power(19)));
    a.press(middle(power).0, middle(power).1)?;
    a.release()?;
    assert!(!a.sound_patch().unwrap().module(19).unwrap().on);
    let open = find(&a, Device(Part::Open(19)));
    a.press(open.x + open.w / 2., open.y + open.h / 2.)?;
    a.release()?;
    draw(&mut a, 1160., 740.)?;
    assert!(a.device_open() && a.sound.focus(a.sound_patch().unwrap()).module == Some(19));
    Ok(())
}

#[test]
fn devices_keep_their_own_slots() -> Result<()> {
    let home = tempfile::tempdir()?;
    let dir = home.path().join("Sounds");
    let mut e = Editor::default();
    let mut p = patch(&[Kind::Gain, Kind::CompPlus]);
    e.module = 1;
    let press = |e: &mut Editor, p: &mut Patch, i| edit(e, p, i, 1, false, &dir);
    press(&mut e, &mut p, 3)?;
    let kept = p.modules[1].clone();
    press(&mut e, &mut p, 9)?;
    // A slot in use is never overwritten.
    assert!(press(&mut e, &mut p, 9).is_err());
    p.modules[1].params[1] = -3.;
    e.module = 0;
    press(&mut e, &mut p, 10)?;
    assert_eq!(
        (p.modules[0].kind, &p.modules[0].params),
        (kept.kind, &kept.params)
    );
    assert_eq!((p.modules[0].id, p.modules[1].id), (0, 1));
    // A split comes back with what is inside, at addresses of its own.
    let mut p = patch(&[Kind::LoudSplit]);
    e.module = 0;
    press(&mut e, &mut p, 7)?;
    (e.module, e.slot) = (0, 1);
    press(&mut e, &mut p, 9)?;
    let mut q = patch(&[Kind::Gain, Kind::Gain]);
    e.module = 1;
    press(&mut e, &mut q, 10)?;
    assert!(q.valid() && q.modules[1].chains[0].len() == 1);
    // Whole sounds stay with the Library page.
    store(&dir, 5, &Patch::preset(0))?;
    e.slot = 5;
    e.module = 0;
    let before = q.clone();
    assert!(press(&mut e, &mut q, 10).is_err());
    assert_eq!(q, before);
    Ok(())
}

#[test]
fn an_audio_file_becomes_an_impulse_and_stays_with_the_project() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("small room.wav");
    let mut wav = hound::WavWriter::create(&path, session::spec())?;
    for i in 0..9_600 {
        let v = 0.4 * (-(i as f32) / 900.).exp() * if i % 3 == 0 { 1. } else { -0.6 };
        wav.write_sample(v)?;
        wav.write_sample(-v)?;
    }
    wav.finalize()?;
    // Dropped while a convolver is on the page.
    let mut a = studio(&[Kind::Gain, Kind::Convolver])?;
    let tracks = a.now.session.tracks.len();
    a.open_device(1)?;
    draw(&mut a, 1440., 900.)?;
    a.drop_file(&path)?;
    assert_eq!(a.now.session.tracks.len(), tracks);
    let file = module(&a).impulse.clone().unwrap();
    assert_eq!((file.name.as_str(), file.frames()), ("small room", 9_600));
    assert_eq!(module(&a).params[1] as usize, impulse::FILE);
    let saved = dir.path().join("room.tcs");
    a.now.session.save(&saved, false)?;
    let b = Session::open(&saved)?;
    let again = b.tracks[0].lane.sound.module(1).unwrap();
    assert_eq!(again.impulse.as_ref().unwrap().frames(), 9_600);
    // Chosen from the list that the control opens.
    draw(&mut a, 1440., 900.)?;
    a.adjust(labelled(&a, "Impulse file"), -1)?;
    assert!(module(&a).impulse.is_none());
    a.viewer.wanted = Some((Place::Track(0), module(&a).id));
    a.browse(dir.path().to_owned())?;
    a.refresh_tools(900.);
    let row = a
        .panel
        .tools
        .iter()
        .position(|t| t.label.contains("small room"));
    a.adjust(row.unwrap(), 1)?;
    assert!(module(&a).impulse.is_some() && a.device_open());
    // Anywhere else a file is a new track, as ever.
    a.open_device(0)?;
    a.drop_file(&path)?;
    assert_eq!(a.now.session.tracks.len(), tracks + 1);
    Ok(())
}

#[test]
fn edits_are_heard_at_once_and_the_graph_shows_the_signal() -> Result<()> {
    let mut a = studio(&[Kind::Tone, Kind::EqPlus])?;
    for t in &mut a.now.session.tracks[1..] {
        t.lane.mute = true;
    }
    a.now.session.tracks[0].lane.chain.clear();
    a.open_device(1)?;
    a.live.desk = Some(vec![]);
    a.action(Play)?;
    let mut out = a.live.desk.as_mut().unwrap().pop().unwrap();
    let mut run = |a: &mut Studio, blocks: usize| -> Result<f32> {
        let mut last = vec![];
        for _ in 0..blocks {
            last = out.play(512, Instant::now());
            a.tick()?;
        }
        Ok(last.iter().fold(0f32, |m, v| m.max(v.abs())))
    };
    let before = run(&mut a, 40)?;
    assert!(before > 0.02);
    // The tone stands out in the spectrum before and after the device.
    let shown = &a.viewer.shown[0];
    let s = shown.spectrum.as_ref().unwrap();
    for side in 0..2 {
        assert!(s.level(side, 980., 1020., false) > s.level(side, 3000., 9000., false) + 40.);
    }
    assert!(shown.peaks[0] > 0.1);
    draw(&mut a, 1440., 900.)?;
    let meters = std::ptr::from_ref(a.play.as_ref().unwrap().routing());
    // Turn the tone down with the fourth band, by the pointer.
    let (x, y) = middle(find(&a, Device(Part::Handle(3))));
    let plot = find(&a, Device(Part::Plot));
    a.press(x, y)?;
    a.motion(x, y + plot.h * 0.4);
    let during = run(&mut a, 30)?;
    assert!(during < before * 0.2, "{during} {before}");
    a.release()?;
    // Undo reaches the running sound as well, and nothing was built anew.
    a.action(Undo)?;
    let after = run(&mut a, 40)?;
    assert!((after / before - 1.).abs() < 0.02, "{after} {before}");
    let play = a.play.as_ref().unwrap();
    assert_eq!(std::ptr::from_ref(play.routing()), meters);
    // Another device needs a new graph, and shows itself there.
    a.adjust(labelled(&a, "Type"), 1)?;
    run(&mut a, 40)?;
    assert!(a.viewer.shown[0].peaks[1] > 0.05);
    a.action(Play)?;
    a.tick()?;
    assert_eq!(a.viewer.shown[0].peaks, [0.; 2]);
    Ok(())
}

#[test]
fn buses_have_the_same_pages_as_tracks() -> Result<()> {
    let mut a = studio(&[Kind::Gain])?;
    let bus = a.now.session.routing.add("Drum group")?;
    for t in &mut a.now.session.tracks {
        t.lane.routing.output = audio::routing::Output::Bus(bus);
    }
    a.adjust(labelled(&a, "Sound of"), 1)?;
    draw(&mut a, 1440., 900.)?;
    assert_eq!(a.panel.tools[labelled(&a, "Sound of")].value, "Drum group");
    a.adjust(labelled(&a, "Add or remove"), 1)?;
    draw(&mut a, 1440., 900.)?;
    // Points on the graph, undo and the running sound work on the bus.
    a.live.desk = Some(vec![]);
    a.action(Play)?;
    let mut out = a.live.desk.as_mut().unwrap().pop().unwrap();
    for _ in 0..20 {
        out.play(512, Instant::now());
        a.tick()?;
    }
    assert!(a.viewer.shown[0].peaks[1] > 0.01);
    let (x, y) = middle(find(&a, Device(Part::Handle(3))));
    a.press(x, y)?;
    a.motion(x, y - 40.);
    a.release()?;
    let effects = |a: &Studio| a.now.session.routing.buses[0].effects.clone();
    let at = eq::HEAD + 3 * eq::EACH + 2;
    assert!(effects(&a).modules[0].params[at] > 3.);
    assert_eq!(a.now.session.tracks[0].lane.sound, patch(&[Kind::Gain]));
    a.keyboard(ScrollUp)?;
    a.action(Undo)?;
    a.action(Undo)?;
    assert_eq!(effects(&a).modules[0].params[at], 0.);
    // The Devices tab is about the track, and so are the pages after it.
    a.action(Action::Tab(Tab::Devices))?;
    draw(&mut a, 1440., 900.)?;
    assert_eq!(a.viewer.shown[0].module.kind, Kind::Gain);
    let open = find(&a, Device(Part::Open(0)));
    a.press(open.x + open.w / 2., open.y + 60.)?;
    assert_eq!(a.sound_place(), Place::Track(0));
    // A bus that is taken away leaves the page with the track.
    draw(&mut a, 1440., 900.)?;
    a.adjust(3, 1)?;
    a.now.session.routing.buses.clear();
    draw(&mut a, 1440., 900.)?;
    assert_eq!(a.sound_place(), Place::Track(0));
    Ok(())
}
